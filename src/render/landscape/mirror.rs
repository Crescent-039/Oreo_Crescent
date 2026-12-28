//! Reflection history is intentionally one frame long. Read the existing
//! tactical composition and native depth into one reduced-size target, then
//! project it through the live tide/depth mask. No extra full-frame copy.
use super::{BatchRenderer, Landscape};
use std::sync::Mutex;
use wgpu::{BindGroup, Texture, TextureUsages as Usage, TextureView};

struct Sheet {
    color: Texture,
    depth: Texture,
    scale: u32,
    capture: BindGroup,
    reflect: BindGroup,
    view: TextureView,
}

#[derive(Default)]
pub(super) struct Mirror(Mutex<Option<Sheet>>);

impl Landscape {
    fn sheet(&self, color: &Texture, depth: &Texture, scale: u32) -> Sheet {
        let device = &self.device;
        let width = color.width().div_ceil(scale);
        let height = color.height().div_ceil(scale);
        let view = device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("Landscape reflection sheet"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: Usage::TEXTURE_BINDING | Usage::RENDER_ATTACHMENT,
                view_formats: &[],
            })
            .create_view(&Default::default());
        let readable = |texture: &Texture| {
            texture.create_view(&wgpu::TextureViewDescriptor {
                usage: Some(Usage::TEXTURE_BINDING),
                ..Default::default()
            })
        };
        let capture = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Visible scene and Z"),
            layout: &self.pipeline.record.get_bind_group_layout(3),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&readable(color)),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&readable(depth)),
                },
            ],
        });
        let reflect = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Water reflection input"),
            layout: &self.pipeline.reflect.get_bind_group_layout(3),
            entries: &[wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(&view),
            }],
        });
        log::info!(
            "Landscape mirror {width}x{height}, {} bytes",
            u64::from(width) * u64::from(height) * 4
        );
        Sheet {
            color: color.clone(),
            depth: depth.clone(),
            scale,
            capture,
            reflect,
            view,
        }
    }

    pub(crate) fn finish_world(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        color: &TextureView,
        depth: &TextureView,
        batch: &BatchRenderer,
        atlas: &BindGroup,
        tiles: (&wgpu::Buffer, u32),
        [x, y, w, h]: [u32; 4],
        wet: bool,
    ) {
        if w == 0 || h == 0 || tiles.1 == 0 || batch.camera_uniform()._pad > 0.5 {
            return;
        }
        let reflect = wet
            && self.style.reflections > 0
            && [color, depth]
                .iter()
                .all(|v| v.texture().usage().contains(Usage::TEXTURE_BINDING));
        let weather = super::atmosphere::active(&self.style);
        if !reflect && !weather {
            return;
        }
        let mut cached = self.mirror.0.lock().unwrap_or_else(|e| e.into_inner());
        let bind = |pass: &mut wgpu::RenderPass<'_>| {
            pass.set_bind_group(0, batch.camera_bind_group(), &[]);
            pass.set_bind_group(1, atlas, &[]);
            pass.set_bind_group(2, &self.bindings, &[]);
            pass.set_vertex_buffer(0, tiles.0.slice(..));
        };
        if reflect {
            let scale = if self.style.reflections >= 50 { 2 } else { 4 };
            let scene = color.texture();
            let z = depth.texture();
            if cached
                .as_ref()
                .is_none_or(|t| &t.color != scene || &t.depth != z || t.scale != scale)
            {
                *cached = Some(self.sheet(scene, z, scale));
            }
            let sheet = cached.as_ref().expect("constructed above");
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Landscape reflection rays"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &sheet.view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            let (l, t) = (x / scale, y / scale);
            pass.set_scissor_rect(
                l,
                t,
                (x + w).div_ceil(scale) - l,
                (y + h).div_ceil(scale) - t,
            );
            pass.set_pipeline(&self.pipeline.record);
            bind(&mut pass);
            pass.set_bind_group(3, &sheet.capture, &[]);
            pass.draw(0..3, 0..1);
        }
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Landscape atmosphere and reflection"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: color,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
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
        pass.set_scissor_rect(x, y, w, h);
        bind(&mut pass);
        if reflect && let Some(sheet) = cached.as_ref() {
            pass.set_pipeline(&self.pipeline.reflect);
            pass.set_bind_group(3, &sheet.reflect, &[]);
            pass.draw(0..6, 0..tiles.1);
        }
        if weather {
            pass.set_pipeline(&self.pipeline.sky);
            pass.draw(0..3, 0..1);
            if self.style.precipitation > 0
                || matches!(
                    self.style.weather,
                    super::Weather::Storm | super::Weather::Blizzard
                )
            {
                pass.set_pipeline(&self.pipeline.precipitation);
                pass.draw(0..3, 0..1);
            }
        }
    }
}
