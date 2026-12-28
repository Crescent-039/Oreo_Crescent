//! Restrict a daylight-only building bin to the actual sweep of its columns.
//! Keep the full patch reach for explosions and the external light filter.
use super::{LightGrid, LivePlane, TILE};
const COS: f32 = 0.8660254;
// Match occlusion's ray and maximum penumbra in sunlight.wgsl.
const RISE: f32 = 245.;

impl LightGrid {
    pub(crate) fn cull_sun(&mut self, scene: &LivePlane, cast: [f32; 2]) {
        let travel = [cast[0] * RISE, (COS + 0.5 * cast[1]) * RISE];
        for (i, bin) in self.bins.iter_mut().enumerate() {
            if bin.is_empty() || bin.iter().any(|r| r[3] > 0.) {
                continue;
            }
            let x = self.origin[0] + (i % self.columns) as f32 * TILE;
            let y = self.origin[1] + (i / self.columns) as f32 * TILE;
            bin.retain(|&[bx, by, _, code]| {
                let Some(roof) = scene.roofs.get((-1. - code) as usize) else {
                    return true;
                };
                roof.sun_rect
                    .is_none_or(|bounds| touches(bounds, [x - bx, y - by], travel))
            });
        }
    }
}

// A projected hit is (x, y/2 - z*cos(30)) on the volume translated
// along the shadow travel vector. Use the two screen axes and the normal
// to that vector. This also handles receivers below the building base.
fn touches(rect: [f32; 4], bin: [f32; 2], delta: [f32; 2]) -> bool {
    let [left, top, right, bottom] = rect;
    let [x, y] = bin;
    let [dx, dy] = delta;
    if right + dx.max(0.) < x
        || left + dx.min(0.) > x + TILE
        || bottom + dy.max(0.) < y
        || top + dy.min(0.) > y + TILE
    {
        return false;
    }
    let half_x = right - left + TILE;
    let half_y = bottom - top + TILE;
    let gap_x = right + left - (x + x + TILE);
    let gap_y = bottom + top - (y + y + TILE);
    (gap_x * dy - gap_y * dx).abs() <= half_x * dy.abs() + half_y * dx.abs() + 0.1
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;
    #[test]
    fn both_sun_directions_preserve_full_projected_volume() {
        let rect = [-81., -173., 74., 46.];
        for dx in [-490., -110., 0., 100., 490.] {
            let d = [dx, 311.];
            for step in 0..=80 {
                let t = step as f32 / 80.;
                for x in [rect[0], rect[2]] {
                    for y in [rect[1], rect[3]] {
                        for pad in [0., 31., TILE] {
                            assert!(touches(rect, [x + dx * t - pad, y + d[1] * t - pad], d));
                        }
                    }
                }
            }
        }
        assert!(!touches(rect, [438., -160.], [490., 311.]));
        assert!(!touches(rect, [-350., 50.], [310., 287.]));
        assert!(touches(rect, [-210., 0.], [-310., 287.]));
    }
}
