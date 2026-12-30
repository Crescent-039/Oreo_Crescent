//! A fixed oblique light for authored tile art. This optional atlas plane
//! receives every primitive before the colour view rejects hidden surfaces.
//! R wood, G leaves, B leaf cohort times cover, A height times union.
use super::{SIDE, Seedling};

pub(in crate::render::landscape) fn enabled(s: &super::super::Surface) -> bool {
    s.keep_ground && s.sun_shadows == 0
}

impl Seedling {
    pub(super) fn cast(&mut self, x: i32, y: i32, z: f32, cover: f32, leaf: bool, cohort: f32) {
        // Invert BranchPoint::project, then intersect a light ray with
        // the horizontal plane. Keep both axes in world units until draw.
        let rise = (119 - y) as f32;
        let height = (0.888 * rise + 0.46 * z).max(0.);
        let forward = 0.888 * z - 0.46 * rise;
        let u = (43. + 0.875 * ((x - 64) as f32 + 0.45 * height)).round() as i32;
        let v = (79. + 0.875 * (forward - 0.29 * height)).round() as i32;
        if !(2..126).contains(&u) || !(2..126).contains(&v) {
            return;
        }
        let pixel = &mut self.footprint[v as usize * SIDE + u as usize];
        let alpha = (255. * cover.clamp(0., 1.)).round() as u8;
        let plane = usize::from(leaf);
        if alpha > pixel[plane] {
            pixel[plane] = alpha;
            if leaf {
                pixel[2] = (cohort.clamp(0., 1.) * f32::from(alpha)).round() as u8;
            }
        }
        // Individual rays may meet multiple stories of the same crown.
        let peak = (height * f32::from(alpha) / 128.).round() as u8;
        pixel[3] = pixel[3].max(peak).min(pixel[0].max(pixel[1]));
    }
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;
    #[test]
    fn hidden_crowns_contribute_without_changing_the_front_projection() {
        for i in 64..128 {
            let tree = Seedling::sprout(i, true);
            let front = Seedling::grow(i);
            assert!(front.footprint.is_empty());
            assert_eq!(tree.pixels, front.pixels);
            assert_eq!(tree.depth, front.depth);
            let mut wood = 0;
            let mut leaves = 0;
            for (j, &[w, l, c, h]) in tree.footprint.iter().enumerate() {
                assert!(c <= l && h <= w.max(l));
                if w.max(l) > 100 {
                    assert!(
                        (3..125).contains(&(j % SIDE)) && (3..125).contains(&(j / SIDE)),
                        "edge of tree {i} at {j}"
                    );
                }
                wood += usize::from(w > 95);
                leaves += usize::from(l > 95);
            }
            assert!(wood > 4 && leaves > 80, "empty cast from {i}");
            assert!(
                tree.footprint[79 * SIDE + 43][0] > 100,
                "floating trunk {i}"
            );
        }
    }
}
