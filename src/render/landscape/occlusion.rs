//! Optical coverage for standing vegetation. Only the player-visible canopy
//! reaches this attachment. Native terrain, trunks, structures and full
//! shroud keep their ordinary clipping and the original actor draw order.
use super::{BatchRenderer, Landscape};
use crate::render::batch::{
    SPRITE_INSTANCE_ATTRIBUTES, SpriteInstance, VOXEL_SPRITE_SHADER, ZSPRITE_SHADER,
};
use crate::render::tactical_shader;
use std::sync::Mutex;
use wgpu::{BindGroup, Device, RenderPipeline, TextureView};

pub(super) const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R16Uint;

struct Mask {
    view: TextureView,
    group: BindGroup,
}

/// A frame-local handle. No mask binding escapes to air, top, UI or another map.
pub(crate) struct Foliage {
    receivers: [RenderPipeline; 2],
    mask: BindGroup,
}

pub(super) struct Canopies {
    receivers: [RenderPipeline; 2],
    layout: wgpu::BindGroupLayout,
    cached: Mutex<Option<Mask>>,
}

// Use the actual SHP and voxel source readers. Only the final opacity changes.
// There is no colour replay, copy of the world depth, or per-tree draw.
fn receiver(
    device: &Device,
    batch: &BatchRenderer,
    mask: &wgpu::BindGroupLayout,
    voxel: bool,
) -> RenderPipeline {
    let (body, pixel, atlas, material) = if voxel {
        (
            tactical_shader::world_source(VOXEL_SPRITE_SHADER),
            "clip_position",
            batch.unit_atlas_bind_group_layout(),
            batch.voxel_palette_bind_group_layout(),
        )
    } else {
        (
            tactical_shader::sprite_source(ZSPRITE_SHADER),
            "position",
            batch.texture_bind_group_layout(),
            batch.zshape_bind_group_layout(),
        )
    };
    let code = format!(
        "{body}\n{}\n{}\n@fragment fn fs_visible(i:VertexOutput)->FragOutput {{
            return through_leaves(read_sprite(i),i.{pixel}.xy,i.fx_flags);
        }}",
        include_str!("occlusion/reference.wgsl"),
        include_str!("occlusion/transmission.wgsl")
    );
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Ground actor under foliage"),
        source: wgpu::ShaderSource::Wgsl(crate::render::webgl::camera_source(device, code).into()),
    });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("Native actor and foliage"),
        bind_group_layouts: &[
            Some(batch.camera_bind_group_layout()),
            Some(atlas),
            Some(material),
            Some(mask),
        ],
        immediate_size: 0,
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("Ground actor with partial foliage coverage"),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_main"),
            compilation_options: Default::default(),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<SpriteInstance>() as u64,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &SPRITE_INSTANCE_ATTRIBUTES,
            })],
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs_visible"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: batch.target_format(),
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: Default::default(),
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: Some(false),
            depth_compare: Some(wgpu::CompareFunction::Less),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}

impl Canopies {
    pub(super) fn new(device: &Device, batch: &BatchRenderer) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Leaf depth and opacity"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Uint,
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            }],
        });
        Self {
            receivers: [false, true].map(|v| receiver(device, batch, &layout, v)),
            layout,
            cached: Mutex::default(),
        }
    }

    fn mask(&self, device: &Device, size: wgpu::Extent3d) -> Mask {
        let view = device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("Visible leaves (4-bit opacity, 12-bit local height)"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&Default::default());
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Visible leaf mask"),
            layout: &self.layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&view),
            }],
        });
        Mask { view, group }
    }

    /// Draw just the leaves after static bases. Their depth is tested against
    /// solid pixels, so a nearer wall also rules out a see-through silhouette.
    pub(super) fn paint(
        &self,
        device: &Device,
        encoder: &mut wgpu::CommandEncoder,
        targets: [&TextureView; 2],
        viewport: [u32; 4],
        draw: impl FnOnce(&mut wgpu::RenderPass<'_>),
    ) -> Foliage {
        let [color, depth] = targets;
        let size = color.texture().size();
        let mut cached = self.cached.lock().unwrap_or_else(|e| e.into_inner());
        if cached
            .as_ref()
            .is_none_or(|m| m.view.texture().size() != size)
        {
            *cached = Some(self.mask(device, size));
        }
        let mask = cached.as_ref().unwrap();
        let attachment = |view, load| {
            Some(wgpu::RenderPassColorAttachment {
                view,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load,
                    store: wgpu::StoreOp::Store,
                },
            })
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Leaves in front of solid terrain and buildings"),
            color_attachments: &[
                attachment(color, wgpu::LoadOp::Load),
                attachment(&mask.view, wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)),
            ],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        });
        let [x, y, w, h] = viewport;
        pass.set_scissor_rect(x, y, w, h);
        draw(&mut pass);
        Foliage {
            receivers: self.receivers.clone(),
            mask: mask.group.clone(),
        }
    }
}

impl Landscape {
    pub(crate) fn draw_foliage(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        targets: [&TextureView; 2],
        viewport: [u32; 4],
        batch: &BatchRenderer,
        atlas: &BindGroup,
        tiles: (&wgpu::Buffer, u32),
    ) -> Option<Foliage> {
        let canopy = self.leaves.as_ref()?;
        if batch.camera_uniform()._pad > 0.5 || tiles.1 == 0 {
            return None;
        }
        Some(
            canopy.paint(&self.device, encoder, targets, viewport, |pass| {
                pass.set_pipeline(&self.pipeline.foliage);
                pass.set_bind_group(0, batch.camera_bind_group(), &[]);
                pass.set_bind_group(1, atlas, &[]);
                pass.set_bind_group(2, &self.bindings, &[]);
                pass.set_vertex_buffer(0, tiles.0.slice(..));
                pass.draw(0..6, 0..tiles.1);
            }),
        )
    }
}

impl Foliage {
    pub(crate) fn draw(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        voxel: bool,
        groups: [&BindGroup; 3],
        buffer: &wgpu::Buffer,
        range: std::ops::Range<u32>,
    ) {
        pass.set_pipeline(&self.receivers[usize::from(voxel)]);
        for (i, group) in groups.into_iter().enumerate() {
            pass.set_bind_group(i as u32, group, &[]);
        }
        pass.set_bind_group(3, &self.mask, &[]);
        pass.set_vertex_buffer(0, buffer.slice(..));
        pass.draw(0..6, range);
    }
}
