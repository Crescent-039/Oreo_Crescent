//! Visible ground cache keys. A distant patrol can keep painting without
//! invalidating a held camera. Remember even a retired page's last change.
use super::{History, PAGE, RES};
use crate::render::batch::CameraUniform;

// Four sparse pages per axis per revision block. At the largest map this
// costs 32 KiB. Query cost follows the viewport, not the number of vehicles.
const SIDE: u32 = 4;
const CELLS: f32 = (SIDE * PAGE / RES) as f32;

pub(in crate::render::landscape) struct Revisions {
    grid: [u32; 2],
    touched: Vec<u64>,
    latest: u64,
    global: u64,
}

impl Revisions {
    pub(in crate::render::landscape) fn new(h: &History) -> Self {
        let grid = h.size.map(|n| n.div_ceil(PAGE * SIDE));
        Self {
            grid,
            touched: vec![0; (grid[0] * grid[1]) as usize],
            latest: 1,
            global: 1,
        }
    }

    pub(in crate::render::landscape) fn mark(&mut self, h: &History, weather: bool) {
        if weather {
            self.latest += 1;
            self.global = self.latest;
        } else if !h.dirty.is_empty() || !h.film_dirty.is_empty() {
            self.latest += 1;
            for &[x, y] in h.dirty.iter().chain(&h.film_dirty) {
                let i = (y / SIDE) * self.grid[0] + x / SIDE;
                self.touched[i as usize] = self.latest;
            }
        }
    }

    pub(in crate::render::landscape) fn visible(&self, camera: CameraUniform) -> u64 {
        self.area(camera.camera_pos, camera.screen_size, camera.zoom)
    }

    fn area(&self, [x, y]: [f32; 2], [width, height]: [f32; 2], zoom: f32) -> u64 {
        if self.latest == self.global || zoom <= 0. || !zoom.is_finite() {
            return self.latest;
        }
        let (w, h) = (width / zoom, height / zoom);
        // Invert the shader's XY projection. The tile elevation is a
        // signed byte, the steepest ramp adds one to each footprint axis.
        // Leave two more cells for rounding and the normal filter kernel.
        let lower = (y / 30. - 66.).floor();
        let upper = ((y + h) / 30. + 67.).ceil();
        let col = x / 60.;
        let far = (x + w) / 60.;
        let index = |n: f32, limit: u32| ((n / CELLS).max(0.) as u32).min(limit);
        let x0 = index(lower + col, self.grid[0]);
        let x1 = index(upper + far + CELLS, self.grid[0]);
        let y0 = index(lower - far, self.grid[1]);
        let y1 = index(upper - col + CELLS, self.grid[1]);
        let mut version = self.global;
        for j in y0..y1 {
            for i in x0..x1 {
                let at = self.touched[(j * self.grid[0] + i) as usize];
                if at <= version {
                    continue;
                }
                // Reject the corners of the bounding box in isometric space.
                let dx = (i as f32 - j as f32) * CELLS * 30.;
                let dy = (i + j) as f32 * CELLS * 15.;
                if dx + (CELLS + 2.) * 30. < x
                    || dx - (CELLS + 2.) * 30. > x + w
                    || dy + (2. * CELLS + 132.) * 15. < y
                    || dy - 134. * 15. > y + h
                {
                    continue;
                }
                version = at;
                if at == self.latest {
                    return at;
                }
            }
        }
        version
    }
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;
    #[test]
    fn camera_reuses_distant_changes_and_invalidates_retired_or_weathered_regions() {
        let mut h = History::new([1024; 2]);
        let mut cache = Revisions::new(&h);
        let at = |cache: &Revisions, x: f32, y: f32| {
            cache.area(
                [(x - y) * 30. - 960., (x + y) * 15. - 540.],
                [1920., 1080.],
                1.,
            )
        };
        h.dirty.push([85, 92]);
        cache.mark(&h, false);
        assert_eq!(at(&cache, 340., 368.), 2);
        assert_eq!(at(&cache, 911., 530.), 1);
        h.dirty.clear();
        h.film_dirty.push([228, 132]);
        cache.mark(&h, false);
        assert_eq!(at(&cache, 340., 368.), 2);
        assert_eq!(at(&cache, 911., 530.), 3);
        h.film_dirty.clear();
        h.dirty.push([85, 92]);
        cache.mark(&h, false);
        assert_eq!(at(&cache, 340., 368.), 4);
        cache.mark(&h, true);
        assert_eq!(at(&cache, 911., 530.), 5);
    }
    #[test]
    fn viewport_includes_all_legal_grade_and_filter_offsets() {
        let mut h = History::new([1024; 2]);
        let mut cache = Revisions::new(&h);
        for page in [[0, 0], [4, 5], [253, 240], [255, 255], [96, 89]] {
            h.dirty.clear();
            h.dirty.push(page);
            cache.mark(&h, false);
            for z in [-128., -12., 0., 5., 28., 127.] {
                for zoom in [0.25, 1., 2., 4.] {
                    for [u, v] in [[-0.18, 0.], [0., -0.18], [4.18, 4.], [4., 4.18]] {
                        let [a, b] = page.map(|n| n as f32 * 4.);
                        let x = 30. * (a + u - b - v);
                        let y = 15. * (a + u + b + v + 1. - z);
                        for camera in [
                            [x, y],
                            [x - 3840. / zoom, y - 2160. / zoom],
                            [x, y - 2160. / zoom],
                            [x - 3840. / zoom, y],
                        ] {
                            assert_eq!(cache.area(camera, [3840., 2160.], zoom), cache.latest);
                        }
                    }
                }
            }
        }
    }
}
