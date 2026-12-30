//! Conservative world-pixel bounds of vs_falls, built once per map.
//! Ledges share an instance buffer. An offscreen river costs no water
//! draw, yet a raised feeder can remain in view long after its pool exits.
use super::super::field::Ledge;
use super::CameraUniform;

pub(super) struct LedgeBounds {
    min: [f32; 2],
    max: [f32; 2],
}

impl LedgeBounds {
    pub(super) fn project([x, y, half, axis, level, drop, head, tail, setback]: Ledge) -> Self {
        let cx = 30. * (x - y);
        let cy = 15. * (x + y + 1. - level);
        // The basin is wider than the spray and the feeder. Allow a further
        // half cell for the velocity-aligned particles at maximum discharge.
        let side = half + 3.75;
        let back = setback + head.max(1.6);
        let front = tail.max(1.6);
        let high = (drop * 1.08 + 0.5).max(2.5);
        let (left, right) = if axis > 0.5 {
            (back, front)
        } else {
            (front, back)
        };
        Self {
            min: [cx - 30. * (side + left), cy - 15. * (side + back + high)],
            max: [cx + 30. * (side + right), cy + 15. * (side + front + 0.5)],
        }
    }

    pub(super) fn overlaps(&self, camera: CameraUniform) -> bool {
        let [x, y] = camera.camera_pos;
        let [w, h] = camera.screen_size;
        self.max[0] > x
            && self.max[1] > y
            && (self.min[0] - x) * camera.zoom < w
            && (self.min[1] - y) * camera.zoom < h
    }
}

#[cfg(all(test, tests_render_a_r))]
#[test]
fn both_recessed_springs_remain_visible_after_the_pool_leaves_the_tile_halo() {
    use crate::render::terrain_draw_gpu_tests::camera;
    let mut view = camera([64, 64]);
    view.zoom = 2.;
    for axis in [0., 1.] {
        // The receiving pool is at (0, 1500). The spring at height six
        // is over 240 world pixels above it, out of the 120 px tile halo.
        let bounds = LedgeBounds::project([50.5, 50.5, 1., axis, 2., 6., 2.87, 2., 6.51]);
        let dir = 1. - 2. * axis;
        view.camera_pos = [dir * 281.4 - 16., 1246.];
        assert!(bounds.overlaps(view));
        view.camera_pos = [dir * 540., 1246.];
        assert!(!bounds.overlaps(view));
        view.camera_pos = [0., 1490.];
        assert!(bounds.overlaps(view));
        view.camera_pos = [0., 1100.];
        assert!(!bounds.overlaps(view));
        view.zoom = 0.25;
        assert!(bounds.overlaps(view));
        view.zoom = 2.;
    }
}
