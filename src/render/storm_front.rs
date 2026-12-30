//! StormFront. A local weather pass working on the world attachment only.
//! Zero-cost when disabled. All resources are bounded, loaded once per device.
use super::gpu::GpuContext;
use crate::assets::asset_manager::AssetManager;
use wgpu::{TextureFormat, TextureUsages};

pub(crate) const CLOUDS: usize = 4;
pub(crate) const CONTACTS: usize = 12;
const SHADER: &str = include_str!("storm_front.wgsl");
const MAPS: [(&str, u32, u32); 3] = [
    ("StormVapor.png", 3840, 4096),
    ("StormArc.png", 3072, 3072),
    ("StormHit.png", 2048, 1536),
];

#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct Flash {
    /// Contact, age (negative for pending leaders), rotation seed.
    point: [f32; 4],
    /// Projected storm epicentre and per-cell offset in world pixels.
    origin: [f32; 4],
}

#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct Params {
    clip: [f32; 4],
    /// Pixel scale, simulation tick, linear attachment, loaded texture mask.
    clock: [f32; 4],
    usage: [u32; 4],
    skies: [[f32; 4]; CLOUDS],
    flashes: [Flash; CONTACTS],
}

pub(crate) struct StormView(Params);

impl StormView {
    pub(crate) fn new([x, y, w, h]: [u32; 4], zoom: f32, tick: u64) -> Self {
        use bytemuck::Zeroable;
        Self(Params {
            clip: [
                x as f32,
                y as f32,
                x.saturating_add(w) as f32,
                y.saturating_add(h) as f32,
            ],
            clock: [zoom, (tick % 1_048_576) as f32, 0., 0.],
            ..Params::zeroed()
        })
    }

    pub(crate) fn sky(&mut self, [x, y]: [f32; 2], age: f32, tail: f32) {
        if let Some(slot) = self.0.skies.get_mut(self.0.usage[0] as usize) {
            *slot = [x, y, age, tail];
            self.0.usage[0] += 1;
        }
    }
    pub(crate) fn flash(
        &mut self,
        [x, y]: [f32; 2],
        [cx, cy]: [f32; 2],
        [dx, dy]: [f32; 2],
        age: f32,
        seed: f32,
    ) {
        if let Some(slot) = self.0.flashes.get_mut(self.0.usage[1] as usize) {
            *slot = Flash {
                point: [x, y, age, seed],
                origin: [cx, cy, dx, dy],
            };
            self.0.usage[1] += 1;
        }
    }
}

pub(crate) struct StormRenderer {
    device: wgpu::Device,
    snapshot: wgpu::Texture,
    group: wgpu::BindGroup,
    pipeline: wgpu::RenderPipeline,
    params: wgpu::Buffer,
    encoded: TextureFormat,
    loaded: u32,
}

fn decode_map(bytes: &[u8], width: u32, height: u32) -> Option<image::RgbaImage> {
    use image::ImageFormat;
    let mut reader = image::ImageReader::with_format(std::io::Cursor::new(bytes), ImageFormat::Png);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(width);
    limits.max_image_height = Some(height);
    limits.max_alloc = Some(160 * 1024 * 1024);
    reader.limits(limits);
    let image = reader.decode().ok()?.into_rgba8();
    (image.dimensions() == (width, height)).then_some(image)
}

fn shader() -> String {
    [super::webgl::srgb_wgsl(), SHADER].concat()
}

impl StormRenderer {
    pub(crate) fn new(
        gpu: &GpuContext,
        target: &wgpu::Texture,
        assets: Option<&AssetManager>,
    ) -> Self {
        let device = gpu.device();
        let format = target.format();
        let encoded = super::webgl::encoded_format(device, format);
        let snapshot = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("StormFront battlefield"),
            size: target.size(),
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: TextureUsages::COPY_DST | TextureUsages::TEXTURE_BINDING,
            view_formats: super::webgl::view_formats(device, &[encoded]),
        });
        let world = snapshot.create_view(&wgpu::TextureViewDescriptor {
            format: Some(encoded),
            ..Default::default()
        });
        let mut loaded = 0u32;
        let mut load = |(name, w, h): (&str, u32, u32), bit: u32| {
            let max_size = device.limits().max_texture_dimension_2d;
            let data = assets
                .filter(|_| w <= max_size && h <= max_size)
                .and_then(|m| m.get_shared(name))
                .and_then(|blob| decode_map(&blob, w, h));
            if data.is_some() {
                loaded |= bit;
            } else {
                log::warn!("StormFront: missing or unsupported {name}, using built-in shading");
            }
            let data = data.unwrap_or_else(|| image::RgbaImage::new(1, 1));
            let atlas = device.create_texture(&wgpu::TextureDescriptor {
                label: Some(name),
                size: wgpu::Extent3d {
                    width: data.width(),
                    height: data.height(),
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: TextureFormat::Rgba8Unorm,
                usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
                view_formats: &[],
            });
            gpu.queue().write_texture(
                atlas.as_image_copy(),
                data.as_raw(),
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(data.width() * 4),
                    rows_per_image: None,
                },
                atlas.size(),
            );
            atlas.create_view(&Default::default())
        };
        let sky = load(MAPS[0], 1);
        let arcs = load(MAPS[1], 2);
        let impact = load(MAPS[2], 4);
        log::info!("StormFront atlas mask {loaded}/7");
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Storm bilinear samples"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let params = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Storm visible weather"),
            size: std::mem::size_of::<Params>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("StormFront sky"),
            source: wgpu::ShaderSource::Wgsl(shader().into()),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("StormFront layers"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vertex"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fragment"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: encoded,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("StormFront resources"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&world),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: params.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&sky),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(&arcs),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(&impact),
                },
            ],
        });
        Self {
            device: device.clone(),
            snapshot,
            group,
            pipeline,
            params,
            encoded,
            loaded,
        }
    }

    pub(crate) fn matches(&self, gpu: &GpuContext, target: &wgpu::Texture) -> bool {
        &self.device == gpu.device()
            && self.snapshot.size() == target.size()
            && self.snapshot.format() == target.format()
    }

    pub(crate) fn draw(
        &self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::Texture,
        mut view: StormView,
    ) {
        let [left, top, right, bottom] = view.0.clip.map(|v| v as u32);
        let max_x = right.min(target.width());
        let max_y = bottom.min(target.height());
        if left >= max_x || top >= max_y {
            return;
        }
        view.0.clip = [left, top, max_x, max_y].map(|v| v as f32);
        let origin = wgpu::Origin3d {
            x: left,
            y: top,
            z: 0,
        };
        let mut from = target.as_image_copy();
        from.origin = origin;
        let mut to = self.snapshot.as_image_copy();
        to.origin = origin;
        encoder.copy_texture_to_texture(
            from,
            to,
            wgpu::Extent3d {
                width: max_x - left,
                height: max_y - top,
                depth_or_array_layers: 1,
            },
        );
        view.0.clock[2] =
            u8::from(self.encoded.is_srgb() || self.encoded == TextureFormat::Rgba16Float) as f32;
        view.0.clock[3] = self.loaded as f32;
        let zoom = view.0.clock[0];
        view.0.flashes[..view.0.usage[1] as usize].sort_by(|a, b| {
            (a.point[1] + a.origin[3] * zoom).total_cmp(&(b.point[1] + b.origin[3] * zoom))
        });
        gpu.queue()
            .write_buffer(&self.params, 0, bytemuck::bytes_of(&view.0));
        let output = target.create_view(&wgpu::TextureViewDescriptor {
            format: Some(self.encoded),
            ..Default::default()
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("StormFront cinematic weather"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &output,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_scissor_rect(left, top, max_x - left, max_y - top);
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.group, &[]);
        pass.draw(0..3, 0..1);
    }
}

#[cfg(all(test, tests_render_s_z))]
mod tests {
    use super::*;
    #[test]
    fn storm_front_shader_and_slot_layout() {
        let module = naga::front::wgsl::parse_str(&shader()).unwrap();
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .unwrap();
        let mut v = StormView::new([8, 1, 1600, 960], 1.25, 903);
        for i in 0..64 {
            v.sky([33., 500.], i as f32, 0.1);
            v.flash([12., 99.], [55., 88.], [0., -156.], 2., i as f32);
        }
        assert_eq!(v.0.usage, [CLOUDS as u32, CONTACTS as u32, 0, 0]);
        assert_eq!(std::mem::size_of::<Params>(), 496);
        assert_eq!(v.0.clip, [8., 1., 1608., 961.]);
        assert!(decode_map(&[1, 2, 3], 3072, 3072).is_none());
    }
}
