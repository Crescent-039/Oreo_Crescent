//! A map may opt into projected sunlight even without an editor filter.
//! The author-selected live-light filter always has first refusal.
use super::{Effects, GpuContext};

#[derive(Default)]
pub(super) struct Sunlight {
    pub(super) current: Option<[f32; 4]>,
    pub(super) pipeline: Option<wgpu::RenderPipeline>,
    rejected: bool,
    pub(super) silhouettes: bool,
}

impl Effects {
    pub(crate) fn project_ground_units(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        batch: &crate::render::batch::BatchRenderer,
        size: wgpu::Extent3d,
        atlas: Option<&crate::render::unit_atlas::UnitAtlas>,
    ) {
        self.sunlight.silhouettes = false;
        if self.sunlight.current.is_none() {
            return;
        }
        let Some(atlas) = atlas else {
            return;
        };
        let mut casters = atlas.projected_shadows();
        if !casters.any() {
            return;
        }
        let mask = self.live.shadow_mask(gpu.device(), size);
        casters.paint(gpu, encoder, batch.camera_uniform(), mask);
        self.sunlight.silhouettes = true;
    }

    pub(crate) fn map_sun(&self) -> Option<[f32; 4]> {
        self.sunlight.current
    }
    pub(crate) fn solar_lighting(&self) -> bool {
        self.live_lighting() || self.sunlight.current.is_some()
    }

    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    pub(crate) fn prepare_sun(&mut self, gpu: &GpuContext, parameters: Option<[f32; 4]>) {
        self.sunlight.current = None;
        self.sunlight.silhouettes = false;
        let Some(params) = parameters else { return };
        if self.live_lighting() || self.sunlight.rejected || !self.live.ensure_loaded(gpu) {
            return;
        }
        if self.sunlight.pipeline.is_none() {
            let blend = wgpu::BlendState {
                color: wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::Dst,
                    dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                    operation: wgpu::BlendOperation::Add,
                },
                alpha: wgpu::BlendComponent::REPLACE,
            };
            let source = concat!(
                include_str!("../reshade_filter.wgsl"),
                "\n",
                include_str!("../column_trace.wgsl"),
                "\n",
                include_str!("sunlight.wgsl")
            );
            match super::make_pipeline(
                gpu.device(),
                gpu.surface_format(),
                &self.custom_layout,
                &self.custom_vertex,
                source,
                "map_light",
                Some(blend),
            ) {
                Ok(pipeline) => {
                    self.sunlight.pipeline = Some(pipeline);
                    log::info!(
                        "Landscape sunlight: using external building volumes and posed normals"
                    );
                }
                Err(e) => {
                    self.sunlight.rejected = true;
                    log::warn!("Landscape sunlight unavailable, retaining authored shadows: {e:#}");
                    return;
                }
            }
        }
        self.sunlight.current = Some(params);
    }
}
