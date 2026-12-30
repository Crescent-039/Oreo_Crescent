//! Round a visibility frontier across cells, once when the plane changes.
//! Only *fully covered* neighbours contribute. The actual SHP samples set
//! an upper bound in the shader, so the filter cannot reveal hidden terrain.
use super::{CellBlits, FULL_SHROUD_FRAME, NEUTRAL, NO_FRAME, TRANSPARENT};

/// The farthest cell centre used by any of the four corners is three
/// cell steps along each axis. The lattice advances 30 x 15 per step.
pub(super) const PAD: [i32; 2] = [180, 90];

/// Only use the regular diamond stencil with standard frame semantics.
/// Unknown/custom templates retain their own coverage.
pub(super) fn floor(frames: &[Vec<u8>], canvas: [u32; 2]) -> Option<u8> {
    if canvas != [60, 30] || frames.len() < 47 {
        return None;
    }
    let dark = frames[15][15 * 60 + 30];
    (dark < NEUTRAL
        && frames[0][15 * 60 + 30] == NEUTRAL
        && frames[15].iter().zip(&frames[0]).all(|(&off, &on)| {
            (off == TRANSPARENT && on == TRANSPARENT) || (off == dark && on == NEUTRAL)
        }))
    .then_some(dark)
}

/// Two independent 16-bit lanes (shroud and regrowing fog).
/// The second word caches a top vertex shared by four diamonds.
#[derive(Clone, Copy, Default)]
struct Sample {
    covered: u32,
    vertex: Option<[u8; 2]>,
}

#[derive(Default)]
pub(super) struct Field {
    samples: Vec<Sample>,
    stride: usize,
}

impl Field {
    fn index(&self, [x, y]: [i32; 2]) -> usize {
        let col = x.div_euclid(30) + 9;
        let row = y.div_euclid(15) + 9;
        row as usize * self.stride + col as usize
    }

    /// A 6x6 separable footprint [2 3 4 4 3 2] centred on a tile vertex.
    /// Sample in map space. In screen space the result is twice as wide
    /// as tall, including across isometric row parity and negative origins.
    fn vertex(&mut self, i: usize) -> [u8; 2] {
        if let Some(value) = self.samples[i].vertex {
            return value;
        }
        let x = self.stride + 1;
        let y = self.stride - 1;
        let quad = |xs: [usize; 3], ys: [usize; 3]| {
            let line = |r: usize| {
                let [a, b, c] = xs.map(|s| self.samples[r + s].covered);
                4 * a + 3 * b + 2 * c
            };
            let [a, b, c] = ys.map(line);
            4 * a + 3 * b + 2 * c
        };
        let left = [2 * x, x, 0];
        let right = [3 * x, 4 * x, 5 * x];
        let base = i - 3 * x;
        let north = [base - y, base - 2 * y, base - 3 * y];
        let south = [base, base + y, base + 2 * y];
        let sums = [
            quad(left, north),
            quad(right, north),
            quad(left, south),
            quad(right, south),
        ];
        let shade = [0, 16].map(|shift| {
            let counts = sums.map(|v| (v >> shift) & 0xffff);
            // Keep a narrow sight pocket or corridor legible. If even the
            // least covered quadrant loses its outer row and column
            // (9² - 7² = 32), leave the authored profile alone. Keep
            // the full kernel on convex tips with an open quadrant.
            let least = counts.into_iter().min().unwrap();
            let weight = 32u32.saturating_sub(least).min(16);
            let sum = counts.into_iter().sum::<u32>();
            // Four quadrants of total weight 9², scaled to UNORM8.
            const DENOMINATOR: u32 = 4 * 81 * 16;
            ((sum * weight * 255 + DENOMINATOR / 2) / DENOMINATOR) as u8
        });
        self.samples[i].vertex = Some(shade);
        shade
    }

    pub(super) fn apply(&mut self, blits: &mut Vec<CellBlits>, [w, h]: [i32; 2]) {
        let overlaps = |b: &CellBlits, [px, py]: [i32; 2]| {
            let [x, y] = b.origin;
            x > -60 - px && y > -30 - py && x < w + px && y < h + py
        };
        let in_view = |b: &CellBlits| overlaps(b, [0; 2]);
        if !blits.iter().any(|b| b.frames.contains(&FULL_SHROUD_FRAME)) {
            blits.retain(|b| in_view(b) && b.frames != [NO_FRAME; 2]);
            return;
        }
        self.stride = (w / 30 + 20) as usize;
        self.samples.clear();
        self.samples
            .resize(self.stride * (h / 15 + 20) as usize, Sample::default());
        // A caller may supply a larger patch than the allocated halo.
        // Do not let its negative columns wrap into an unrelated row.
        for b in blits.iter().filter(|b| overlaps(b, PAD)) {
            let i = self.index(b.origin);
            let [ground, fog] = b.frames.map(|v| u32::from(v == FULL_SHROUD_FRAME));
            self.samples[i].covered = ground | (fog << 16);
        }
        blits.retain_mut(|b| {
            if !in_view(b) {
                return false;
            }
            if b.frames[0] != FULL_SHROUD_FRAME
                || !matches!(b.frames[1], FULL_SHROUD_FRAME | NO_FRAME)
            {
                let i = self.index(b.origin);
                let corners = [
                    i,
                    i + self.stride + 1,
                    i + self.stride - 1,
                    i + 2 * self.stride,
                ]
                .map(|j| self.vertex(j));
                for channel in 0..2 {
                    if b.frames[channel] == FULL_SHROUD_FRAME
                        || (channel == 1 && b.frames[channel] == NO_FRAME)
                    {
                        continue;
                    }
                    let shade = corners.map(|p| p[channel]);
                    if shade.iter().any(|&s| s > 45) {
                        b.shade[channel] = u32::from_le_bytes(shade);
                        if b.frames[channel] == NO_FRAME {
                            b.frames[channel] = 0;
                        }
                    }
                }
            }
            b.frames != [NO_FRAME; 2]
        });
    }
}

#[cfg(all(test, tests_render_s_z))]
mod tests {
    use super::*;

    #[test]
    fn far_offscreen_blits_cannot_alias_the_visible_plane() {
        let mut field = Field::default();
        let mut blits = vec![CellBlits {
            origin: [-59, -29],
            frames: [0; 2],
            shade: [0; 2],
        }];
        for origin in [
            [i32::MIN, 0],
            [0, i32::MAX],
            [-300, 45],
            [0, -180],
            [900, 30],
            [30, 900],
        ] {
            blits.push(CellBlits {
                origin,
                frames: [FULL_SHROUD_FRAME; 2],
                shade: [0; 2],
            });
        }
        field.apply(&mut blits, [60, 30]);
        assert_eq!(blits.len(), 1);
        assert_eq!(blits[0].shade, [0; 2]);
        assert!(field.samples.iter().all(|sample| sample.covered == 0));
    }

    #[test]
    fn two_channels_at_an_open_front_and_a_tiny_pocket() {
        let mut field = Field::default();
        let mut blits = Vec::new();
        for y in -8i32..=8 {
            for x in -8i32..=8 {
                let bank = if x < 0 { FULL_SHROUD_FRAME } else { 0 };
                let pocket = if x.abs().max(y.abs()) <= 1 {
                    0
                } else {
                    FULL_SHROUD_FRAME
                };
                blits.push(CellBlits {
                    origin: [180 + 30 * (x - y), 120 + 15 * (x + y)],
                    frames: [bank, pocket],
                    shade: [0; 2],
                });
            }
        }
        field.apply(&mut blits, [420, 270]);
        let center = blits.iter().find(|b| b.origin == [180, 120]).unwrap();
        let [nw, ne, sw, se] = center.shade[0].to_le_bytes();
        assert_eq!(nw, sw);
        assert_eq!(ne, se);
        assert!(nw > ne);
        assert_eq!(center.shade[1], 0);
        let mut empty = vec![CellBlits {
            origin: [0, 0],
            frames: [NO_FRAME; 2],
            shade: [0; 2],
        }];
        field.apply(&mut empty, [1, 1]);
        assert!(empty.is_empty());
    }
}
