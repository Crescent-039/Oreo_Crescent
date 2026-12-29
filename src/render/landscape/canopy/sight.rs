//! Project the resting canopy once at load time. A gust or the shedding of
//! leaves must never make a tree disappear and reappear beside a ramp.
use super::{PLANE, SIDE, SIZE};
use crate::map::landscape::Tree;

// Screen width of each 128 px garden stamp at 100%. Also used by planted().
pub(in crate::render::landscape) const SPANS: [u8; 16] = [
    128, 128, 128, 128, 128, 128, 128, 128, 128, 134, 128, 86, 113, 113, 113, 105,
];

pub(in crate::render::landscape) fn span(tree: &Tree) -> f32 {
    let slot = usize::from(tree.habitat() - Tree::HABITAT_START);
    f32::from(SPANS[slot / 4]) * f32::from(tree.scale) * 0.01
}

/// One bit per solid texel, from the very same park page as the GPU.
/// Temporary (128 KiB), only needed on maps with named trees and ramp cues.
#[derive(Default)]
pub(in crate::render::landscape) struct Outlines(Vec<[u128; SIDE]>);

impl Outlines {
    /// Maximum extents including the inner 30 x 15 px of a pass.
    pub(in crate::render::landscape) fn window(tree: &Tree) -> (i32, i32) {
        let pixels = span(tree);
        (
            (pixels / 60. + 0.5).ceil() as i32,
            (pixels / 7.5 + 1.).ceil() as i32,
        )
    }

    #[cfg(all(test, tests_render_a_r))]
    pub(in crate::render::landscape) fn sample() -> Self {
        Self::from_page(&super::page(64, &mut []))
    }

    pub(super) fn from_page(page: &[u8]) -> Self {
        let pitch = SIZE as usize;
        let mut shapes = vec![[0u128; SIDE]; 64];
        for (slot, shape) in shapes.iter_mut().enumerate() {
            let origin = (slot / 8 * pitch + slot % 8) * SIDE;
            for (y, row) in shape.iter_mut().enumerate() {
                for x in 0..SIDE {
                    let i = (origin + y * pitch + x) * 4 + 3;
                    if page[i].max(page[i + PLANE * 4]) >= 115 {
                        *row |= 1 << x;
                    }
                }
            }
        }
        Self(shapes)
    }

    // The lane core is the central 30 x 15 rectangle in a 60 x 30 tile.
    // dx is in 30 px columns, rise in 7.5 px half-levels above the foot.
    pub(in crate::render::landscape) fn covers(&self, tree: &Tree, dx: i32, rise: i32) -> bool {
        let slot = usize::from(tree.habitat() - Tree::HABITAT_START);
        let Some(shape) = self.0.get(slot) else {
            return false;
        };
        let unit = SIDE as f32 / span(tree);
        let clip = |mid: f32, radius: f32| {
            let lo = (mid - radius).floor().clamp(0., SIDE as f32) as usize;
            let hi = (mid + radius).ceil().clamp(0., SIDE as f32) as usize;
            lo..hi
        };
        let x = clip(64. + dx as f32 * 30. * unit, 15. * unit);
        let y = clip(119. - rise as f32 * 7.5 * unit, 7.5 * unit);
        if x.is_empty() || y.is_empty() {
            return false;
        }
        let window = (u128::MAX << x.start) & (u128::MAX >> (SIDE - x.end));
        shape[y].iter().any(|row| row & window != 0)
    }
}
