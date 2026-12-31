//! Bounded instanced quads. One scene copy per occupied refraction pass,
//! independent of particle count. No readback, compute or writable globals.
mod detail;
use super::{batch::CameraUniform, gpu::GpuContext, shroud_buffer::ShroudBuffer};
use anyhow::{Result, ensure};
use oreo_fx::{Blend, Book, MAX_INSTANCES, Stage};
use std::collections::BTreeMap;
use wgpu::{BindingResource, BindingType, BufferUsages, TextureFormat, TextureUsages};

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct Quad {
    pub area: [f32; 4],
    pub rotation: [f32; 4],
    pub ends: [f32; 4],
    pub time: [f32; 4],
    pub p: [f32; 4],
    pub q: [f32; 4],
    pub art: [f32; 4],
    pub identity: [f32; 4],
    pub extra: [f32; 4],
}

pub(crate) struct Draw {
    pub stage: Stage,
    pub phase: u8,
    pub order: i16,
    pub material: usize,
    pub quad: Quad,
}

#[derive(Default)]
pub(crate) struct Plan {
    pub draws: Vec<Draw>,
    pub owner_keys: BTreeMap<u64, u32>,
    pub replaced: std::collections::BTreeSet<u64>,
    pub owners: bool,
    pub terrain: bool,
    pub dropped: usize,
    pub capacity: usize,
    pub overdraw: usize,
    pub bounds: usize,
    pub no_subject: usize,
    pub markers: usize,
    pub flat_markers: usize,
    pub missing_markers: usize,
    pub no_pose: usize,
    pub reduced: usize,
    /// Count successful admissions by local identity. Fill once per cast.
    pub admissions: Vec<(u64, usize)>,
    pub culled: usize,
    pub degraded: usize,
    pub coverage: f32,
    pub passes: u32,
    pub copies: u32,
    pub underlay: bool,
    pub batches: u32,
}

impl Plan {
    pub fn sort(&mut self, book: &Book) {
        // Preserve authored order even when transparent layers overlap.
        self.draws.sort_by_key(|d| (d.stage, d.phase, d.order));
        let materials: Vec<_> = book.manifest.materials.values().collect();
        self.underlay = self.draws.iter().any(|d| {
            let m = materials[d.material];
            book.shaders[&m.shader].underlay
        });
        self.copies = u32::from(self.underlay);
        let mut prior = None;
        let mut copy = false;
        for d in &self.draws {
            let k = (d.stage, d.phase, d.material);
            if prior != Some(k) {
                self.batches += 1;
                if prior.is_none_or(|(s, p, _)| (s, p) != (d.stage, d.phase)) {
                    self.passes += 1;
                    copy = false;
                }
                if !copy && book.shaders[&materials[d.material].shader].scene {
                    self.copies += 1;
                    copy = true;
                }
                prior = Some(k);
            }
        }
    }
}

struct Material {
    pipeline: wgpu::RenderPipeline,
    art: wgpu::BindGroup,
    scene: bool,
    owners: bool,
}
struct Canvas {
    snapshot: wgpu::Texture,
    read: wgpu::TextureView,
}
impl Canvas {
    fn capture(&self, encoder: &mut wgpu::CommandEncoder, target: &wgpu::Texture, rect: [u32; 4]) {
        let [x, y, width, height] = rect;
        if width == 0
            || height == 0
            || x.saturating_add(width) > target.width()
            || y.saturating_add(height) > target.height()
            || target.size() != self.snapshot.size()
        {
            return;
        }
        let origin = wgpu::Origin3d { x, y, z: 0 };
        let mut from = target.as_image_copy();
        let mut to = self.snapshot.as_image_copy();
        from.origin = origin;
        to.origin = origin;
        encoder.copy_texture_to_texture(
            from,
            to,
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
    }
}

pub(crate) struct Renderer {
    device: wgpu::Device,
    format: TextureFormat,
    encoded: TextureFormat,
    layout: wgpu::BindGroupLayout,
    materials: Vec<Material>,
    stream: Option<detail::Stream>,
    sampler: wgpu::Sampler,
    canvas: Option<Canvas>,
    underlay: Option<Canvas>,
    frame: wgpu::Buffer,
    quads: wgpu::Buffer,
    empty_mask: wgpu::TextureView,
    dry: wgpu::TextureView,
    neutral: (wgpu::TextureView, wgpu::Buffer),
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    water: Option<super::reshade_water::WaterMask>,
}

fn sampled(ty: wgpu::TextureSampleType) -> BindingType {
    BindingType::Texture {
        sample_type: ty,
        view_dimension: wgpu::TextureViewDimension::D2,
        multisampled: false,
    }
}
fn layout(device: &wgpu::Device, slots: &[BindingType]) -> wgpu::BindGroupLayout {
    let entries = slots
        .iter()
        .copied()
        .enumerate()
        .map(|(i, ty)| wgpu::BindGroupLayoutEntry {
            binding: i as u32,
            visibility: if matches!(ty, BindingType::Buffer { .. }) {
                wgpu::ShaderStages::VERTEX_FRAGMENT
            } else {
                wgpu::ShaderStages::FRAGMENT
            },
            ty,
            count: None,
        })
        .collect::<Vec<_>>();
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("BattleFX bindings"),
        entries: &entries,
    })
}
fn bind(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    values: &[BindingResource<'_>],
) -> wgpu::BindGroup {
    let entries = values
        .iter()
        .cloned()
        .enumerate()
        .map(|(i, resource)| wgpu::BindGroupEntry {
            binding: i as u32,
            resource,
        })
        .collect::<Vec<_>>();
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("BattleFX sources"),
        layout,
        entries: &entries,
    })
}
fn blank(
    device: &wgpu::Device,
    format: TextureFormat,
    width: u32,
    height: u32,
) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("BattleFX image"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
            view_formats: &[],
        })
        .create_view(&Default::default())
}

fn blend(mode: Blend) -> wgpu::BlendState {
    use wgpu::BlendFactor::{Dst, One, OneMinusSrcAlpha, SrcAlpha, Zero};
    let (src_factor, dst_factor) = match mode {
        Blend::Alpha => (SrcAlpha, OneMinusSrcAlpha),
        Blend::Add => (SrcAlpha, One),
        Blend::Multiply => (Dst, Zero),
    };
    wgpu::BlendState {
        color: wgpu::BlendComponent {
            src_factor,
            dst_factor,
            operation: wgpu::BlendOperation::Add,
        },
        alpha: wgpu::BlendComponent::OVER,
    }
}

/// Capture allocation errors where the resource is created. Keep the normal
/// draw path free of error scopes, polling and CPU/GPU synchronization.
fn allocate<T>(device: &wgpu::Device, area: &str, make: impl FnOnce() -> T) -> Result<T> {
    let memory = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
    let internal = device.push_error_scope(wgpu::ErrorFilter::Internal);
    let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let outcome = make();
    let errors = [validation, internal, memory].map(|scope| super::gpu::block_on(scope.pop()));
    if let Some(e) = errors.into_iter().flatten().next() {
        anyhow::bail!("BattleFX {area}: {e}");
    }
    Ok(outcome)
}

impl Renderer {
    pub fn matches(&self, gpu: &GpuContext, format: TextureFormat) -> bool {
        &self.device == gpu.device() && self.format == format
    }

    pub fn new(gpu: &GpuContext, format: TextureFormat, book: &Book) -> Result<Self> {
        let device = gpu.device();
        ensure!(
            !super::gpu::webgl_fallback(device),
            "BattleFX requires a native backend"
        );
        allocate(device, "pipeline", || Self::build(gpu, format, book))?
    }

    fn build(gpu: &GpuContext, format: TextureFormat, book: &Book) -> Result<Self> {
        let device = gpu.device();
        let encoded = super::webgl::encoded_format(device, format);
        let color = sampled(wgpu::TextureSampleType::Float { filterable: true });
        let uniform = BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        };
        let scene_layout = layout(
            device,
            &[
                uniform,
                color,
                BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                sampled(wgpu::TextureSampleType::Depth),
                sampled(wgpu::TextureSampleType::Uint),
                sampled(wgpu::TextureSampleType::Float { filterable: false }),
                uniform,
                color,
                color,
            ],
        );
        let art_layout = layout(device, &[color, color]);
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("BattleFX material ABI"),
            bind_group_layouts: &[Some(&scene_layout), Some(&art_layout)],
            immediate_size: 0,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("BattleFX bilinear"),
            min_filter: wgpu::FilterMode::Linear,
            mag_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let white = blank(device, TextureFormat::Rgba8Unorm, 1, 1);
        gpu.queue().write_texture(
            white.texture().as_image_copy(),
            &[255; 4],
            wgpu::TexelCopyBufferLayout::default(),
            white.texture().size(),
        );
        let mut art = BTreeMap::new();
        for (path, image) in &book.textures {
            let limit = device.limits().max_texture_dimension_2d;
            ensure!(
                image.width <= limit && image.height <= limit,
                "{path} exceeds GPU texture limit"
            );
            let view = blank(device, TextureFormat::Rgba8Unorm, image.width, image.height);
            gpu.queue().write_texture(
                view.texture().as_image_copy(),
                &image.rgba,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(4 * image.width),
                    rows_per_image: None,
                },
                view.texture().size(),
            );
            art.insert(path, view);
        }
        let mut materials = Vec::new();
        let mut pipelines = BTreeMap::<(&str, u8), wgpu::RenderPipeline>::new();
        for (name, mat) in &book.manifest.materials {
            let shader = &book.shaders[&mat.shader];
            let pipeline=pipelines.entry((&mat.shader,mat.blend as u8)).or_insert_with(||{
                let module=device.create_shader_module(wgpu::ShaderModuleDescriptor{
                    label:Some(&mat.shader),source:wgpu::ShaderSource::Wgsl(shader.source.as_str().into())});
                device.create_render_pipeline(&wgpu::RenderPipelineDescriptor{
                    label:Some(name),layout:Some(&pipeline_layout),
                    vertex:wgpu::VertexState{
                        module:&module,entry_point:Some("pr_vertex"),
                        buffers:&[Some(wgpu::VertexBufferLayout{
                            array_stride:size_of::<Quad>() as u64,step_mode:wgpu::VertexStepMode::Instance,
                            attributes:&wgpu::vertex_attr_array![0=>Float32x4,1=>Float32x4,2=>Float32x4,3=>Float32x4,4=>Float32x4,5=>Float32x4,6=>Float32x4,7=>Float32x4,8=>Float32x4],
                        })],compilation_options:Default::default(),
                    },
                    fragment:Some(wgpu::FragmentState{
                        module:&module,entry_point:Some("pr_fragment"),compilation_options:Default::default(),
                        targets:&[Some(wgpu::ColorTargetState{
                            format:encoded,blend:Some(blend(mat.blend)),write_mask:wgpu::ColorWrites::RED|wgpu::ColorWrites::GREEN|wgpu::ColorWrites::BLUE,
                        })],
                    }),
                    primitive:Default::default(),depth_stencil:None,multisample:Default::default(),multiview_mask:None,cache:None
                })
            });
            let texture = mat
                .texture
                .as_ref()
                .and_then(|p| art.get(p))
                .unwrap_or(&white);
            let auxiliary = mat
                .auxiliary
                .as_ref()
                .and_then(|p| art.get(p))
                .unwrap_or(&white);
            materials.push(Material {
                pipeline: pipeline.clone(),
                art: bind(
                    device,
                    &art_layout,
                    &[
                        BindingResource::TextureView(texture),
                        BindingResource::TextureView(auxiliary),
                    ],
                ),
                scene: shader.scene,
                owners: shader.owners,
            });
        }
        let buffer = |size, usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("BattleFX frame data"),
                size,
                usage: usage | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        Ok(Self {
            device: device.clone(),
            format,
            encoded,
            layout: scene_layout,
            stream: detail::Stream::create(book, &art_layout, &art),
            materials,
            sampler,
            canvas: None,
            underlay: None,
            frame: buffer(64, BufferUsages::UNIFORM),
            quads: buffer(
                (MAX_INSTANCES * size_of::<Quad>()) as u64,
                BufferUsages::VERTEX,
            ),
            empty_mask: blank(device, TextureFormat::R32Uint, 1, 1),
            dry: blank(device, TextureFormat::Rgba8Unorm, 1, 1),
            neutral: super::shroud_buffer::neutral_gpu_source(device, gpu.queue()),
            #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
            water: None,
        })
    }

    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    pub fn terrain(&mut self, gpu: &GpuContext) -> &mut super::reshade_water::WaterMask {
        self.water
            .get_or_insert_with(|| super::reshade_water::WaterMask::new(gpu))
    }

    pub fn page(&mut self, gpu: &GpuContext, plan: &mut Plan, quality: u8) {
        if let Some(s) = &mut self.stream {
            s.prepare(gpu, plan, quality);
        }
    }
    pub fn page_stats(&self) -> Option<serde_json::Value> {
        self.stream.as_ref().map(|s| s.stats())
    }

    /// Allocate copies *before* replacing any native drawing. A failed
    /// reservation leaves the native animation in the parent instance list.
    pub fn reserve(&mut self, plan: &Plan, (width, height): (u32, u32)) -> Result<()> {
        let size = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let resized = |c: &Canvas| c.snapshot.size() != size;
        let make_canvas = |label| {
            allocate(&self.device, label, || {
                let snapshot = self.device.create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size,
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: self.format,
                    usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
                    view_formats: super::webgl::view_formats(&self.device, &[self.encoded]),
                });
                let read = snapshot.create_view(&wgpu::TextureViewDescriptor {
                    format: Some(self.encoded),
                    ..Default::default()
                });
                Canvas { snapshot, read }
            })
        };
        if plan.copies > u32::from(plan.underlay) && self.canvas.as_ref().is_none_or(resized) {
            self.canvas = Some(make_canvas("battlefield snapshot")?);
        }
        if plan.underlay && self.underlay.as_ref().is_none_or(resized) {
            self.underlay = Some(make_canvas("ground before objects")?);
        }
        Ok(())
    }

    pub fn snapshot_bytes(&self) -> u64 {
        let stride = if self.format == TextureFormat::Rgba16Float {
            8
        } else {
            4
        };
        self.canvas
            .iter()
            .chain(&self.underlay)
            .map(|c| u64::from(c.snapshot.width()) * u64::from(c.snapshot.height()) * stride)
            .sum()
    }

    pub fn upload(
        &mut self,
        gpu: &GpuContext,
        target: &wgpu::Texture,
        plan: &Plan,
        camera: CameraUniform,
        viewport: [u32; 4],
        tick: f32,
        light: [f32; 4],
        terrain: bool,
    ) {
        if plan.draws.is_empty() {
            return;
        }
        let size = target.size();
        let [x, y, w, h] = viewport;
        let srgb = self.encoded.is_srgb() || self.encoded == TextureFormat::Rgba16Float;
        let constants = [
            [
                size.width as f32,
                size.height as f32,
                tick,
                u8::from(srgb) as f32,
            ],
            [x as f32, y as f32, (x + w) as f32, (y + h) as f32],
            [
                camera.camera_pos[0],
                camera.camera_pos[1],
                camera.zoom,
                u8::from(terrain) as f32,
            ],
            light,
        ];
        let instances: Vec<_> = plan.draws.iter().map(|d| d.quad).collect();
        gpu.queue()
            .write_buffer(&self.frame, 0, bytemuck::cast_slice(&constants));
        gpu.queue()
            .write_buffer(&self.quads, 0, bytemuck::cast_slice(&instances));
    }

    pub fn remember_ground(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::Texture,
        viewport: [u32; 4],
    ) {
        if let Some(canvas) = &self.underlay {
            canvas.capture(encoder, target, viewport);
        }
    }

    pub fn draw(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::Texture,
        depth: &wgpu::TextureView,
        viewport: [u32; 4],
        stage: Stage,
        plan: &Plan,
        shroud: Option<&ShroudBuffer>,
        owners: Option<&wgpu::TextureView>,
        terrain: Option<&wgpu::TextureView>,
    ) {
        let [x, y, w, h] = viewport;
        if w == 0
            || h == 0
            || x + w > target.width()
            || y + h > target.height()
            || !plan.draws.iter().any(|d| d.stage == stage)
        {
            return;
        }
        let view = target.create_view(&wgpu::TextureViewDescriptor {
            format: Some(self.encoded),
            ..Default::default()
        });
        let (fog, params) = shroud
            .map(ShroudBuffer::gpu_source)
            .unwrap_or((&self.neutral.0, &self.neutral.1));
        let sample = self.canvas.as_ref().map_or(&self.dry, |c| &c.read);
        let group = bind(
            &self.device,
            &self.layout,
            &[
                self.frame.as_entire_binding(),
                BindingResource::TextureView(sample),
                BindingResource::Sampler(&self.sampler),
                BindingResource::TextureView(depth),
                BindingResource::TextureView(owners.unwrap_or(&self.empty_mask)),
                BindingResource::TextureView(fog),
                params.as_entire_binding(),
                BindingResource::TextureView(terrain.unwrap_or(&self.dry)),
                BindingResource::TextureView(self.underlay.as_ref().map_or(&self.dry, |c| &c.read)),
            ],
        );
        let mut index = plan.draws.partition_point(|d| d.stage < stage);
        while index < plan.draws.len() && plan.draws[index].stage == stage {
            let phase = plan.draws[index].phase;
            let count = plan.draws[index..]
                .iter()
                .take_while(|d| d.stage == stage && d.phase == phase)
                .count();
            let end = index + count;
            if plan.draws[index..end]
                .iter()
                .any(|d| self.materials[d.material].scene)
            {
                let Some(canvas) = &self.canvas else { return };
                canvas.capture(encoder, target, viewport);
            }
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("BattleFX composite"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                ..Default::default()
            });
            pass.set_scissor_rect(x, y, w, h);
            pass.set_bind_group(0, &group, &[]);
            pass.set_vertex_buffer(0, self.quads.slice(..));
            while index < end {
                let key = plan.draws[index].material;
                let m = &self.materials[key];
                let needs_mask = |d: &Draw| m.owners || (d.quad.identity[3] as u32 & 3) != 0;
                if owners.is_none() && needs_mask(&plan.draws[index]) {
                    index += 1;
                    continue;
                }
                let page = |i| self.stream.as_ref().and_then(|s| s.choice(i));
                let selected = page(index);
                let n = plan.draws[index..end]
                    .iter()
                    .enumerate()
                    .take_while(|(offset, d)| {
                        d.material == key
                            && (owners.is_some() || !needs_mask(d))
                            && page(index + offset) == selected
                    })
                    .count();
                pass.set_pipeline(&m.pipeline);
                let art = self
                    .stream
                    .as_ref()
                    .and_then(|s| s.binding(index))
                    .unwrap_or(&m.art);
                pass.set_bind_group(1, art, &[]);
                pass.draw(0..6, index as u32..(index + n) as u32);
                index += n;
            }
        }
    }
}
