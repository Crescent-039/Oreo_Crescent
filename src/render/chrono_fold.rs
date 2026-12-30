//! Optional, local Chronosphere lens and column pass. It reads only this
//! draw's world surface, never the previous frame or screen-space chrome.
use super::gpu::GpuContext;
use crate::assets::asset_manager::AssetManager;
use wgpu::{TextureFormat, TextureUsages};

pub(crate) const SLOTS: usize = 5;
const ATLAS_SIDE: u32 = 2048;
const SHADER: &str = include_str!("chrono_fold.wgsl");

#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct Pulse {
    endpoints: [f32; 4],
    // Age, preselection age, arrival duration, visible endpoint bits.
    clock: [f32; 4],
}

#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct Params {
    clip: [f32; 4],
    // World zoom, active slot count, linear attachment, atlas present.
    meta: [f32; 4],
    pulses: [Pulse; SLOTS],
}

pub(crate) struct FoldView {
    params: Params,
    bounds: [f32; 4],
}

impl FoldView {
    pub(crate) fn new([x, y, w, h]: [u32; 4], zoom: f32) -> Self {
        use bytemuck::Zeroable;
        let clip = [x as f32, y as f32, (x + w) as f32, (y + h) as f32];
        Self {
            params: Params {
                clip,
                meta: [zoom, 0.0, 0.0, 0.0],
                ..Params::zeroed()
            },
            bounds: [clip[2], clip[3], clip[0], clip[1]],
        }
    }

    fn include(&mut self, [x, y]: [f32; 2], column: bool) {
        let r = 208.0 * self.params.meta[0];
        let top = if column { self.params.clip[1] } else { y - r };
        let [left, up, right, bottom] = self.params.clip;
        if x + r <= left || x - r >= right || y + r <= up || top >= bottom {
            return;
        }
        self.bounds[0] = self.bounds[0].min((x - r).floor().max(left));
        self.bounds[1] = self.bounds[1].min(top.floor().max(up));
        self.bounds[2] = self.bounds[2].max((x + r).ceil().min(right));
        self.bounds[3] = self.bounds[3].max((y + r).ceil().min(bottom));
    }

    fn add(&mut self, a: [f32; 2], b: [f32; 2], clock: [f32; 4]) {
        let i = self.params.meta[1] as usize;
        if let Some(slot) = self.params.pulses.get_mut(i) {
            *slot = Pulse {
                endpoints: [a[0], a[1], b[0], b[1]],
                clock,
            };
            self.params.meta[1] += 1.0;
        }
    }

    pub(crate) fn hold(&mut self, center: [f32; 2], age: f32) {
        self.include(center, false);
        self.add(center, center, [age, 0.0, 0.0, 0.0]);
    }

    pub(crate) fn pair(
        &mut self,
        src: Option<[f32; 2]>,
        dst: Option<[f32; 2]>,
        age: f32,
        pre: f32,
        span: f32,
    ) {
        let mut ends = 0u32;
        if let Some(pos) = src
            && age <= 19.0
        {
            ends |= 1;
            self.include(pos, age <= 11.0);
        }
        if let Some(pos) = dst {
            ends |= 2;
            self.include(pos, age <= 15.0);
        }
        if ends != 0 {
            self.add(
                src.unwrap_or_default(),
                dst.unwrap_or_default(),
                [age, pre, span, ends as f32],
            );
        }
    }

    // A stationary field should not need a whole-screen copy on a 4K map.
    // Leave space for each lens's displaced RGB taps, plus bilinear filtering.
    // The shader clamps its reads to this same region, never stale pixels.
    fn snapshot_bounds(&self) -> [u32; 4] {
        let [x, y, right, bottom] = self.bounds;
        let [left, top, limit_x, limit_y] = self.params.clip;
        let pad = (80.0 * self.params.meta[0] * self.params.meta[1]).ceil() + 2.0;
        [
            (x - pad).max(left) as u32,
            (y - pad).max(top) as u32,
            (right + pad).min(limit_x) as u32,
            (bottom + pad).min(limit_y) as u32,
        ]
    }
}

pub(crate) struct FoldRenderer {
    device: wgpu::Device,
    snapshot: wgpu::Texture,
    group: wgpu::BindGroup,
    pipeline: wgpu::RenderPipeline,
    params: wgpu::Buffer,
    encoded: TextureFormat,
    has_atlas: bool,
}

fn load_atlas(bytes: &[u8]) -> Option<image::RgbaImage> {
    // 64 RGBA tiles. Limit the decoder before it allocates any map-supplied image.
    let mut reader =
        image::ImageReader::with_format(std::io::Cursor::new(bytes), image::ImageFormat::Png);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(ATLAS_SIDE);
    limits.max_image_height = Some(ATLAS_SIDE);
    reader.limits(limits);
    let image = reader.decode().ok()?.into_rgba8();
    (image.dimensions() == (ATLAS_SIDE, ATLAS_SIDE)).then_some(image)
}

fn shader() -> String {
    [super::webgl::srgb_wgsl(), SHADER].concat()
}

impl FoldRenderer {
    pub(crate) fn new(
        gpu: &GpuContext,
        target: &wgpu::Texture,
        assets: Option<&AssetManager>,
    ) -> Self {
        let device = gpu.device();
        let format = target.format();
        let encoded = super::webgl::encoded_format(device, format);
        let snapshot = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Fold battlefield copy"),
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
        let atlas = assets
            .and_then(|m| m.get_shared("ChronoFold.png"))
            .and_then(|bytes| load_atlas(&bytes));
        let has_atlas = atlas.is_some();
        if has_atlas {
            log::info!("ChronoFold loaded the 64-frame Workbench atlas");
        } else {
            log::warn!("ChronoFold.png missing or invalid, using the procedural lens alone");
        }
        let data = atlas.unwrap_or_else(|| image::RgbaImage::new(1, 1));
        let atlas = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Workbench chrono ribbons"),
            size: wgpu::Extent3d {
                width: data.width(),
                height: data.height(),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: TextureFormat::Rgba8Unorm,
            usage: TextureUsages::COPY_DST | TextureUsages::TEXTURE_BINDING,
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
        let art = atlas.create_view(&Default::default());
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Fold bilinear samples"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let params = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Fold on-screen endpoints"),
            size: std::mem::size_of::<Params>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("ChronoFold lens"),
            source: wgpu::ShaderSource::Wgsl(shader().into()),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("ChronoFold layered refraction"),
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
            label: Some("ChronoFold resources"),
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
                    resource: wgpu::BindingResource::TextureView(&art),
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
            has_atlas,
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
        mut view: FoldView,
    ) {
        let [x, y, right, bottom] = view.bounds.map(|v| v as u32);
        if x >= right || y >= bottom {
            return;
        }
        let [left, top, max_x, max_y] = view.snapshot_bounds();
        view.params.clip = [left, top, max_x, max_y].map(|v| v as f32);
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
        view.params.meta[2] =
            u8::from(self.encoded.is_srgb() || self.encoded == TextureFormat::Rgba16Float) as f32;
        view.params.meta[3] = u8::from(self.has_atlas) as f32;
        gpu.queue()
            .write_buffer(&self.params, 0, bytemuck::bytes_of(&view.params));
        let output = target.create_view(&wgpu::TextureViewDescriptor {
            format: Some(self.encoded),
            ..Default::default()
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("ChronoFold world pass"),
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
        pass.set_scissor_rect(x, y, right - x, bottom - y);
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.group, &[]);
        pass.draw(0..3, 0..1);
    }
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;
    #[test]
    fn snapshot_tracks_lens_and_only_exposes_the_visible_flash() {
        let mut view = FoldView::new([12, 28, 3600, 2100], 1.25);
        view.hold([1200.0, 900.0], 13.0);
        assert_eq!(view.snapshot_bounds(), [838, 538, 1562, 1262]);
        let mut pair = FoldView::new([12, 28, 3600, 2100], 1.25);
        pair.pair(None, Some([1900.0, 600.0]), 5.0, 30.0, 36.0);
        assert_eq!(pair.params.pulses[0].clock[3], 2.0);
        assert_eq!(pair.bounds, [1640.0, 28.0, 2160.0, 860.0]);
        assert_eq!(pair.snapshot_bounds()[1], 28);
        pair.pair(Some([90.0, 340.0]), None, 1.0, 30.0, 36.0);
        assert_eq!(pair.params.pulses[1].clock[3], 1.0);
        assert_eq!(pair.snapshot_bounds()[0], 12);
        pair.pair(Some([0.0; 2]), None, 20.0, 0.0, 36.0);
        assert_eq!(pair.params.meta[1], 2.0);
    }

    #[test]
    fn chrono_fold_shader_is_valid_and_the_effect_is_clipped() {
        let module = naga::front::wgsl::parse_str(&shader()).unwrap();
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .unwrap();
        let mut v = FoldView::new([0, 20, 1000, 650], 1.25);
        v.hold([-300.0, 330.0], 7.0);
        assert!(v.bounds[0] > v.bounds[2]);
        v.pair(Some([20.0, 400.0]), Some([990.0, 410.0]), 4.0, 30.0, 25.0);
        assert_eq!(v.bounds, [0.0, 20.0, 1000.0, 670.0]);
        assert!(load_atlas(&[1, 2, 3]).is_none());
    }
}
