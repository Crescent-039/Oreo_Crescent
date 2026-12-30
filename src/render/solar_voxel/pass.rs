use super::{CameraUniform, Hull, Part, Pose};
use crate::render::gpu::GpuContext;
use wgpu::util::DeviceExt;
use wgpu::{Buffer, Device, RenderPipeline};

pub(super) struct Buffers {
    points: Buffer,
    indices: Buffer,
}
impl Buffers {
    fn upload(device: &Device, hull: Hull) -> Self {
        let init = |label, usage, contents| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                usage,
                contents,
            })
        };
        Self {
            points: init(
                "Solar VXL lattice",
                wgpu::BufferUsages::VERTEX,
                bytemuck::cast_slice(&hull.vertices),
            ),
            indices: init(
                "Solar VXL hull",
                wgpu::BufferUsages::INDEX,
                bytemuck::cast_slice(&hull.indices),
            ),
        }
    }
}

pub(super) struct Pass {
    pipeline: RenderPipeline,
    stream: Option<Buffer>,
    scratch: Vec<Pose>,
}

const SHADER: &str = r#"
@vertex
fn vs(@location(0) voxel:vec4u,@location(1) a:vec4f,@location(2) b:vec4f)->@builtin(position) vec4f{
    let q=vec4f(vec3f(voxel.xyz),1.);
    return vec4f(dot(q,a),dot(q,b),0.5,1.);
}
@fragment
fn fs()->@location(0) f32{return 1.;}
"#;
impl Pass {
    pub(super) fn new(device: &Device) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Articulated solar silhouettes"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Terrain sun: silhouettes"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[
                    Some(wgpu::VertexBufferLayout {
                        array_stride: 4,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &wgpu::vertex_attr_array![0=>Uint8x4],
                    }),
                    Some(wgpu::VertexBufferLayout {
                        array_stride: size_of::<Pose>() as u64,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &wgpu::vertex_attr_array![1=>Float32x4,2=>Float32x4],
                    }),
                ],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::R8Unorm,
                    blend: None,
                    write_mask: wgpu::ColorWrites::RED,
                })],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        Self {
            pipeline,
            stream: None,
            scratch: Vec::new(),
        }
    }
    pub(super) fn paint(
        &mut self,
        parts: &mut [Part],
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        camera: CameraUniform,
        mask: &wgpu::TextureView,
    ) {
        let device = gpu.device();
        self.scratch.clear();
        let [width, height] = camera.screen_size;
        let scale = [2. * camera.zoom / width, -2. * camera.zoom / height];
        let offset = super::raster_offset(camera.zoom);
        let origin = [-1. + 2. * offset / width, 1. - 2. * offset / height];
        for part in parts.iter_mut().filter(|v| !v.poses.is_empty()) {
            if let Some(hull) = part.faces.take() {
                part.buffers = Some(Buffers::upload(device, hull));
            }
            for placement in &part.poses {
                let mut pose = placement.at_camera(camera.camera_pos);
                for axis in 0..2 {
                    let row = &mut pose[axis];
                    for v in &mut *row {
                        *v *= scale[axis];
                    }
                    row[3] += origin[axis];
                }
                self.scratch.push(pose);
            }
        }
        if self.scratch.is_empty() {
            return;
        }
        let data = bytemuck::cast_slice(&self.scratch);
        if self
            .stream
            .as_ref()
            .is_none_or(|b| b.size() < data.len() as u64)
        {
            self.stream = Some(device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Solar section poses"),
                size: data.len().next_power_of_two().max(4096) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
        }
        let stream = self.stream.as_ref().unwrap();
        gpu.queue().write_buffer(stream, 0, data);
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("VXL silhouette union"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: mask,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            occlusion_query_set: None,
            timestamp_writes: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_vertex_buffer(1, stream.slice(..));
        let mut start = 0;
        for part in parts.iter().filter(|v| !v.poses.is_empty()) {
            let buffers = part.buffers.as_ref().unwrap();
            pass.set_vertex_buffer(0, buffers.points.slice(..));
            pass.set_index_buffer(buffers.indices.slice(..), wgpu::IndexFormat::Uint32);
            let end = start + part.poses.len() as u32;
            pass.draw_indexed(0..part.index_count as u32, 0, start..end);
            start = end;
        }
    }
}

#[cfg(all(test, tests_render_s_z))]
#[test]
fn silhouette_vertex_and_fragment_validate() {
    let module = naga::front::wgsl::parse_str(SHADER).unwrap();
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::empty(),
    )
    .validate(&module)
    .unwrap();
}
