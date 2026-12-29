//! Reflection history is intentionally one frame long. Read the existing
//! tactical composition and native depth into one reduced-size target, then
//! project it through the live tide/depth mask. No extra full-frame copy.
mod fleet;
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
    fleet: Option<fleet::Fleet>,
}

#[derive(Default)]
pub(super) struct Mirror {
    cached: Mutex<Option<Sheet>>,
    pub(super) anchors: Vec<(f32, f32)>,
}

fn readable(color: &TextureView, depth: &TextureView) -> bool {
    [color, depth]
        .iter()
        .all(|v| v.texture().usage().contains(Usage::TEXTURE_BINDING))
}

impl Landscape {
    fn scale(&self) -> u32 {
        if self.style.reflections >= 50 && self.style.detail_budget.min(self.applied_cap) >= 43 {
            2
        } else {
            4
        }
    }
    fn target(&self, color: &Texture, scale: u32, label: &str) -> TextureView {
        let device = &self.device;
        let width = color.width().div_ceil(scale);
        let height = color.height().div_ceil(scale);
        device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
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
            .create_view(&Default::default())
    }

    fn sheet(&self, color: &Texture, depth: &Texture, scale: u32) -> Sheet {
        let device = &self.device;
        let view = self.target(color, scale, "Landscape reflection sheet");
        let width = view.texture().width();
        let height = view.texture().height();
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
            fleet: None,
        }
    }

    fn ensure_sheet<'a>(
        &self,
        cached: &'a mut Option<Sheet>,
        color: &TextureView,
        depth: &TextureView,
    ) -> &'a mut Sheet {
        let scale = self.scale();
        let scene = color.texture();
        let z = depth.texture();
        if cached
            .as_ref()
            .is_none_or(|t| &t.color != scene || &t.depth != z || t.scale != scale)
        {
            *cached = Some(self.sheet(scene, z, scale));
        }
        cached.as_mut().expect("constructed above")
    }

    pub(crate) fn hull_windows(
        &self,
        batch: &BatchRenderer,
        color: &TextureView,
        depth: &TextureView,
        viewport: [u32; 4],
    ) -> Vec<[u32; 4]> {
        if self.mirror.anchors.is_empty() || !readable(color, depth) {
            return Vec::new();
        }
        let cam = batch.camera_uniform();
        fleet::windows(
            &self.mirror.anchors,
            cam.camera_pos,
            cam.zoom,
            viewport,
            self.scale(),
        )
    }

    pub(crate) fn capture_hulls(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        color: &TextureView,
        depth: &TextureView,
        batch: &BatchRenderer,
        atlas: &BindGroup,
        tiles: (&wgpu::Buffer, u32),
        windows: &[[u32; 4]],
    ) {
        let mut cached = self.mirror.cached.lock().unwrap_or_else(|e| e.into_inner());
        let sheet = self.ensure_sheet(&mut cached, color, depth);
        if sheet.fleet.is_none() {
            sheet.fleet = Some(fleet::Fleet::new(self, sheet));
        }
        let fleet = sheet.fleet.as_ref().expect("allocated above");
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Visible water backdrop"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &fleet.view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&self.pipeline.plate);
        pass.set_bind_group(0, batch.camera_bind_group(), &[]);
        pass.set_bind_group(1, atlas, &[]);
        pass.set_bind_group(2, &self.bindings, &[]);
        pass.set_bind_group(3, &fleet.ground, &[]);
        pass.set_vertex_buffer(0, tiles.0.slice(..));
        fleet::draw(&mut pass, windows);
    }

    pub(crate) fn finish_world(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        timing: &crate::render::gpu_timer::GpuTimer,
        color: &TextureView,
        depth: &TextureView,
        batch: &BatchRenderer,
        atlas: &BindGroup,
        tiles: (&wgpu::Buffer, u32),
        [x, y, w, h]: [u32; 4],
        wet: bool,
        hull_windows: &[[u32; 4]],
    ) {
        if w == 0 || h == 0 || tiles.1 == 0 || batch.camera_uniform()._pad > 0.5 {
            return;
        }
        let reflect = wet && self.style.reflections > 0 && readable(color, depth);
        if !reflect && !self.passes.light && !self.passes.precipitation {
            return;
        }
        // This region includes reflection rays and their composite. Do not
        // mark an empty region on a clear, dry frame with no sky work.
        timing.phase(encoder, crate::render::gpu_timer::Phase::Air);
        let mut cached = self.mirror.cached.lock().unwrap_or_else(|e| e.into_inner());
        let bind = |pass: &mut wgpu::RenderPass<'_>| {
            pass.set_bind_group(0, batch.camera_bind_group(), &[]);
            pass.set_bind_group(1, atlas, &[]);
            pass.set_bind_group(2, &self.bindings, &[]);
            pass.set_vertex_buffer(0, tiles.0.slice(..));
        };
        if reflect {
            let sheet = self.ensure_sheet(&mut cached, color, depth);
            let scale = sheet.scale;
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
            if !hull_windows.is_empty()
                && let Some(fleet) = &sheet.fleet
            {
                pass.set_pipeline(&self.pipeline.hull);
                pass.set_bind_group(3, &fleet.composite, &[]);
                fleet::draw(&mut pass, hull_windows);
            }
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
        if self.passes.light {
            pass.set_pipeline(&self.pipeline.sky);
            pass.draw(0..3, 0..1);
        }
        if self.passes.precipitation {
            pass.set_pipeline(&self.pipeline.precipitation);
            pass.draw(0..3, 0..1);
        }
    }
}
