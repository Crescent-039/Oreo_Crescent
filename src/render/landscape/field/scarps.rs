//! A cliff has one profile in the projected map, even when a shoulder, a
//! corner TMP and the extra pixels of its neighbour all cover the same ray.
//! R = near-facing wall, G = far rim, B = neighbourhood, A = height down
//! the wall, premultiplied by R. None of these values identify a physical
//! cell for simulation.
use super::{GROUND, GroundSample, ROCK, centre_step};

const FRONT: u8 = 1;
const RIM: u8 = 2;
const FOOT: u8 = 4;
const HIDDEN_FOOT: u8 = 8;
const MEMBER: u8 = 16;
// Profile 1 is free. Scenery starts at 2 and never paints a ROCK.
// Store this exception on the physical TMP, not in an interpolated mask.
const OUTCROP: u8 = ROCK | (1 << 3);

pub(super) struct Scarps {
    sides: Vec<u8>,
    pixels: Vec<u8>,
}

impl Scarps {
    pub(super) fn new(cells: &[GroundSample], width: usize) -> Option<Self> {
        let mut sides = vec![0; cells.len()];
        let natural = |s: GroundSample| s.mapped && !s.bridge && matches!(s.kind, GROUND | ROCK);
        let level = |s: GroundSample| 2 * i32::from(s.height) + centre_step(s.slope);
        for (i, &c) in cells.iter().enumerate() {
            if !natural(c) || !(c.kind == ROCK || c.cap) {
                continue;
            }
            // Test the four real edges. Two consecutive one-level steps
            // on a pass can differ by two levels on the diagonal.
            for j in [
                (i % width > 0).then(|| i - 1),
                (i % width + 1 < width).then_some(i + 1),
                i.checked_sub(width),
                Some(i + width),
            ]
            .into_iter()
            .flatten()
            {
                let Some(&n) = cells.get(j) else { continue };
                if !natural(n) || (n.kind == ROCK || n.cap) && i > j {
                    continue;
                }
                let step = level(c) - level(n);
                if step.abs() < 3 {
                    continue;
                }
                let (high, low) = if step > 0 { (i, j) } else { (j, i) };
                if high < low {
                    sides[high] |= FRONT;
                    sides[low] |= FOOT;
                } else {
                    sides[high] |= RIM;
                    sides[low] |= HIDDEN_FOOT;
                }
            }
        }
        sides.iter().any(|&s| s != 0).then(|| Self {
            sides,
            pixels: vec![0; cells.len() * 4],
        })
    }

    // Follow the same far-to-near walk as the material field. A receding
    // face folds behind the high ground. Keep only its exposed high rim.
    pub(super) fn sample(&mut self, i: usize, next: usize, dst: usize, a: i32, b: i32) {
        let span = a + b;
        let rim = |j: usize| i32::from(self.sides[j] & RIM != 0);
        let lip = (255 * (a * rim(i) + b * rim(next)) + span / 2) / span;
        // A true drop extends the two half-cells at the ends of the ray.
        // The outer samples remain soil, including ambiguous cap subtiles.
        // At a concave turn the high cell on this ray can have no
        // exposed edge of its own. The low cell in front has both.
        let wall = span >= 7 && (self.sides[i] & FRONT != 0 || self.sides[next] & FOOT != 0);
        let face = if wall { (a.min(b) * 64).min(255) } else { 0 };
        let toe = if wall {
            (255 * (b - 2) / (span - 4)).clamp(0, 255)
        } else {
            0
        };
        // Interpolation against bare ground must lower coverage without
        // making the base of the face a second, sunlit crest.
        let depth = (toe * face + 127) / 255;
        self.pixels[dst * 4..dst * 4 + 4].copy_from_slice(&[face as u8, lip as u8, 0, depth as u8]);
    }

    /// Follow contiguous rock and ramp-cap art, including corner subtiles.
    /// A flat rock separated by grass can project into the cliff apron.
    /// Never strip its authored shading just because the two appear close.
    fn protect_outcrops(&mut self, cells: &[GroundSample], w: usize, data: &mut [u8]) {
        let h = cells.len() / w;
        let rock = |c: GroundSample| c.mapped && !c.bridge && (c.kind == ROCK || c.cap);
        let mut pending = Vec::new();
        for (i, &cell) in cells.iter().enumerate() {
            if self.sides[i] == 0 || self.sides[i] & MEMBER != 0 || !rock(cell) {
                continue;
            }
            self.sides[i] |= MEMBER;
            pending.push(i);
            while let Some(p) = pending.pop() {
                let (x, y) = (p % w, p / w);
                for row in y.saturating_sub(1)..(y + 2).min(h) {
                    for col in x.saturating_sub(1)..(x + 2).min(w) {
                        let j = row * w + col;
                        if self.sides[j] & MEMBER == 0 && rock(cells[j]) {
                            self.sides[j] |= MEMBER;
                            pending.push(j);
                        }
                    }
                }
            }
        }
        for (i, c) in cells.iter().enumerate() {
            if c.kind == ROCK && self.sides[i] & MEMBER == 0 && data[i * 4 + 3] == ROCK {
                data[i * 4 + 3] = OUTCROP;
            }
        }
    }

    pub(super) fn finish(
        mut self,
        cells: &[GroundSample],
        w: usize,
        data: &mut [u8],
    ) -> Option<Vec<u8>> {
        if !self.pixels.chunks_exact(4).any(|p| p[0] != 0 || p[1] != 0) {
            return None;
        }
        self.protect_outcrops(cells, w, data);
        // Fade the contribution of the TMP only around actual cliffs.
        // Include extended caps and the two approach cells. Isolated flat
        // rock art elsewhere on the same map keeps its authored shading.
        let h = self.sides.len() / w;
        self.sides.fill(0);
        for (i, p) in self.pixels.chunks_exact(4).enumerate() {
            if p[0] == 0 && p[1] == 0 {
                continue;
            }
            let (x, y) = (i % w, i / w);
            let l = x.saturating_sub(3);
            let r = (x + 4).min(w);
            for j in y.saturating_sub(3)..(y + 4).min(h) {
                self.sides[j * w + l..j * w + r].fill(255);
            }
        }
        for (p, flag) in self.pixels.chunks_exact_mut(4).zip(self.sides) {
            p[2] = flag;
        }
        Some(self.pixels)
    }
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::super::{GROUND, GroundSample, PRESERVE, ROAD, ROCK, SEA, SHORE, project};
    use super::OUTCROP;

    fn land(kind: u8, height: i16) -> GroundSample {
        GroundSample {
            kind,
            height,
            mapped: true,
            ..Default::default()
        }
    }
    fn profile(cells: &[GroundSample], width: usize) -> Option<Vec<u8>> {
        let mut bytes = vec![0; cells.len() * 12];
        for (i, c) in cells.iter().enumerate() {
            bytes[4 * i + 3] = c.material_kind();
        }
        let field = project(&mut bytes, cells, width);
        for (i, c) in cells.iter().enumerate() {
            assert_eq!(
                bytes[4 * i + 3] & 7,
                c.material_kind(),
                "classification changed at {i}"
            );
        }
        field
    }
    #[test]
    fn only_the_visible_face_between_landings_receives_vertical_strata() {
        let width = 19;
        for horizontal in [false, true] {
            for back in [false, true] {
                for base in [-2i16, 0, 2] {
                    let mut cells = vec![land(GROUND, base); width * width];
                    for (i, c) in cells.iter_mut().enumerate() {
                        let across = if horizontal { i / width } else { i % width };
                        if (across >= 10) == back {
                            c.height += 4;
                        }
                        if (9..=10).contains(&across) {
                            c.kind = ROCK;
                        }
                    }
                    let image = profile(&cells, width).unwrap();
                    let at = |v: i16| {
                        let j = (v - base / 2) as usize;
                        let pos = if horizontal {
                            j * width + 9
                        } else {
                            9 * width + j
                        };
                        &image[pos * 4..pos * 4 + 4]
                    };
                    if back {
                        assert_eq!(at(8)[1], 255);
                        for x in 4..15 {
                            assert_eq!(at(x)[0], 0);
                            assert_eq!(at(x)[1] > 0, x == 8);
                        }
                    } else {
                        assert!(at(8)[3] < at(9)[3]);
                        for x in 4..15 {
                            assert_eq!(at(x)[0] > 0, (8..10).contains(&x));
                            assert_eq!(at(x)[1], 0);
                        }
                    }
                    for x in 6..11 {
                        assert_eq!(at(x)[2], 255);
                    }
                    assert_eq!(at(14)[2], 0);
                }
            }
        }
    }

    #[test]
    fn zero_level_foreground_overwrites_a_depression_on_the_same_ray() {
        let w = 19;
        for ledge in [false, true] {
            let mut cells = vec![land(GROUND, 0); w * w];
            let plane = 4 * cells.len();
            let mut data = vec![0; 3 * plane];
            for (i, c) in cells.iter_mut().enumerate() {
                let x = i % w;
                if x < 10 {
                    c.height = -4;
                }
                if ledge && (9..=10).contains(&x) {
                    c.kind = ROCK;
                }
                data[4 * i] = (128 + c.height) as u8;
                data[4 * i + 3] = c.material_kind();
                data[plane + 4 * i] = x as u8;
                data[2 * plane + 4 * i] = (i / w) as u8;
            }
            let layer = project(&mut data, &cells, w);
            assert_eq!(layer.is_some(), ledge);
            for x in 10..=11 {
                let dst = 4 * (w * 9 + x);
                assert_eq!(data[dst], 128);
                assert_eq!(data[plane + dst], x as u8);
                assert_eq!(data[2 * plane + dst], 9);
                if let Some(profile) = &layer {
                    assert_eq!(profile[dst], 0);
                }
            }
        }
    }

    #[test]
    fn a_half_texel_foot_is_not_blended_with_zero_height() {
        let w = 17;
        let mut cells = vec![land(GROUND, 1); w * w];
        for (i, c) in cells.iter_mut().enumerate() {
            if i % w < 10 {
                *c = land(ROCK, 5);
            }
        }
        let field = profile(&cells, w).unwrap();
        let sample = |x: usize| &field[4 * (w * 8 + x)..4 * (w * 8 + x) + 4];
        let lip = sample(7);
        let toe = sample(9);
        assert_eq!(lip, [128, 0, 255, 0]);
        assert_eq!(toe, [128, 0, 255, 128]);
        assert_eq!(sample(8), [255, 0, 255, 127]);
    }

    #[test]
    fn two_walls_join_over_one_shared_foot() {
        let mut cells = vec![land(GROUND, 4); 17 * 17];
        for (i, c) in cells.iter_mut().enumerate() {
            if i % 17 >= 9 && i / 17 >= 9 {
                *c = land(ROCK, 0);
            }
        }
        let data = profile(&cells, 17).unwrap();
        // The diagonal from (8,8) to (9,9) passes between the two
        // orthogonal faces. Both interior texels need full coverage.
        for i in [6, 7, 8, 9] {
            assert_eq!(
                data[(i * 17 + i) * 4],
                if (7..=8).contains(&i) { 255 } else { 0 }
            );
        }
    }

    #[test]
    fn disconnected_flat_art_keeps_its_own_material_inside_the_apron() {
        let w = 18;
        let mut cells = vec![land(GROUND, 0); w * w];
        for (i, c) in cells.iter_mut().enumerate() {
            if i % w < 10 {
                c.height = 4;
            }
            if (9..=10).contains(&(i % w)) {
                c.kind = ROCK;
            }
        }
        // x11 is grass between the wall and x12. The other outcrop
        // touches a corner cap of the original cliff cluster.
        cells[4 * w + 12].kind = ROCK;
        cells[5 * w + 12].kind = ROCK;
        cells[11 * w + 11].cap = true;
        cells[12 * w + 12].kind = ROCK;
        let mut data = vec![0; cells.len() * 12];
        for (i, c) in cells.iter().enumerate() {
            data[i * 4 + 3] = c.material_kind();
        }
        let plane = project(&mut data, &cells, w).unwrap();
        let tag = |x: usize, y: usize| data[4 * (y * w + x) + 3];
        assert_eq!(plane[(4 * w + 12) * 4 + 2], 255);
        assert_eq!(tag(12, 4), OUTCROP);
        assert_eq!(tag(12, 5), OUTCROP);
        assert_eq!(tag(11, 4), GROUND);
        assert_eq!(tag(12, 12), ROCK);
        assert_eq!(tag(10, 4), ROCK);
    }

    #[test]
    fn tilted_rock_fixups_one_cell_behind_a_ledge_keep_the_hillside_material() {
        let w = 20;
        let mut cells = vec![land(GROUND, 0); w * w];
        for (i, c) in cells.iter_mut().enumerate() {
            let x = i % w;
            // Waterfall cross-section: tilted Rock, grass, high lip, toe.
            if x == 8 {
                c.kind = ROCK;
                c.rough = 255;
                c.slope = [3, 4, 11][(i / w) % 3];
            }
            if (10..=12).contains(&x) {
                c.kind = ROCK;
                c.height = if x == 12 { 0 } else { 4 };
            }
        }
        let plane = profile(&cells, w).unwrap();
        for y in 4..16 {
            let i = y * w + 8;
            assert_eq!(plane[4 * i + 2], 255);
            assert_eq!(cells[i].material_kind(), GROUND);
            assert_eq!(cells[i].kind, ROCK);
            assert_eq!(cells[i].rough, 255);
            let mut cap = cells[i];
            cap.cap = true;
            assert_eq!(cap.material_kind(), ROCK);
        }
        for slope in 17..=20 {
            let mut shelf = land(ROCK, 0);
            shelf.slope = slope;
            assert_eq!(shelf.material_kind(), ROCK);
        }
        for kind in [PRESERVE, SHORE, SEA, ROAD] {
            let mut tilted = land(kind, 1);
            tilted.slope = 3;
            assert_eq!(tilted.material_kind(), kind);
        }
    }

    #[test]
    fn ordinary_steps_and_protected_banks_are_not_cliff_faces() {
        let mut cells = vec![land(GROUND, 0); 12 * 10];
        for (i, c) in cells.iter_mut().enumerate() {
            c.cap = true;
            c.kind = ROCK;
            c.height = (i % 12 + i / 12) as i16;
        }
        assert!(profile(&cells, 12).is_none());
        for kind in [PRESERVE, SEA, SHORE, ROAD, GROUND] {
            for (i, c) in cells.iter_mut().enumerate() {
                *c = if i % 12 < 6 {
                    land(ROCK, 4)
                } else {
                    land(kind, 0)
                };
                c.bridge = kind == GROUND && i % 12 >= 6;
            }
            assert!(profile(&cells, 12).is_none());
        }
        // Last column and next row's first column are not adjacent.
        cells.fill(GroundSample::default());
        cells[59] = land(ROCK, 8);
        cells[60] = land(GROUND, 0);
        assert!(profile(&cells, 12).is_none());
    }
}
