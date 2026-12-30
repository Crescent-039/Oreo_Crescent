//! Submit visible terrain and botanical surfaces directly into the
//! existing normal buffer. No additional scene copy or full-screen image.
use super::{BatchRenderer, Landscape};

#[derive(Clone, Copy)]
pub(crate) struct Receivers<'a> {
    pub surface: &'a Landscape,
    pub atlas: &'a wgpu::BindGroup,
    pub tiles: (&'a wgpu::Buffer, u32),
    pub foliage_only: bool,
}

impl Receivers<'_> {
    pub(crate) fn paint(self, pass: &mut wgpu::RenderPass<'_>, batch: &BatchRenderer) {
        // Visible crowns must mask solar silhouettes even on maps
        // without soil relief. Reuse the packed normal pass for both.
        let count = if self.surface.has_woodland(batch) {
            3
        } else {
            1
        };
        let first = usize::from(
            self.foliage_only || !self.surface.paints_ground() || self.surface.style.relief == 0,
        );
        if first >= count || batch.camera_uniform()._pad > 0.5 || self.tiles.1 == 0 {
            return;
        }
        pass.set_bind_group(1, self.atlas, &[]);
        pass.set_bind_group(2, &self.surface.bindings, &[]);
        pass.set_vertex_buffer(0, self.tiles.0.slice(..));
        for pipeline in &self.surface.pipeline.receivers[first..count] {
            pass.set_pipeline(pipeline);
            pass.draw(0..6, 0..self.tiles.1);
        }
    }
}
