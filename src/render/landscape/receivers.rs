//! Submit visible terrain and botanical surfaces directly into the
//! existing normal buffer. No additional scene copy or full-screen image.
use super::{BatchRenderer, Landscape};

#[derive(Clone, Copy)]
pub(crate) struct Receivers<'a> {
    pub surface: &'a Landscape,
    pub atlas: &'a wgpu::BindGroup,
    pub tiles: (&'a wgpu::Buffer, u32),
}

impl Receivers<'_> {
    pub(crate) fn paint(self, pass: &mut wgpu::RenderPass<'_>, batch: &BatchRenderer) {
        if self.surface.style.relief == 0 || batch.camera_uniform()._pad > 0.5 || self.tiles.1 == 0
        {
            return;
        }
        pass.set_bind_group(1, self.atlas, &[]);
        pass.set_bind_group(2, &self.surface.bindings, &[]);
        pass.set_vertex_buffer(0, self.tiles.0.slice(..));
        let count = if self.surface.cover.is_some() { 3 } else { 1 };
        for pipeline in &self.surface.pipeline.receivers[..count] {
            pass.set_pipeline(pipeline);
            pass.draw(0..6, 0..self.tiles.1);
        }
    }
}
