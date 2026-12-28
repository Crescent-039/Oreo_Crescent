//! Follow the local terrain under a brush. The screen projection can show
//! two very different elevations over the same mark. Keep the original
//! levels, before the visual control field is resampled into screen space.
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::terrain_rules::LandType;

#[derive(Clone, Copy)]
struct Grade {
    floor: i8,
    rise: u8,
}

const BLOCKED: Grade = Grade {
    floor: 0,
    rise: u8::MAX,
};

impl Grade {
    fn meets(self, other: Self) -> bool {
        let a = i16::from(self.floor);
        let b = i16::from(other.floor);
        self.rise != u8::MAX
            && other.rise != u8::MAX
            && a <= b + i16::from(other.rise)
            && b <= a + i16::from(self.rise)
    }
}

pub(super) struct Relief {
    width: usize,
    cells: Box<[Grade]>,
}

impl Relief {
    pub(super) fn new(terrain: &ResolvedTerrainGrid) -> Self {
        let width = usize::from(terrain.width());
        let mut cells = vec![BLOCKED; width * usize::from(terrain.height())];
        for c in terrain.iter() {
            if c.land_type != LandType::Water.as_index() {
                let at = usize::from(c.ry) * width + usize::from(c.rx);
                cells[at] = Grade {
                    floor: c.level as i8,
                    rise: match c.slope_type {
                        0 => 0,
                        13..=16 => 2,
                        _ => 1,
                    },
                };
            }
        }
        Self {
            width,
            cells: cells.into_boxed_slice(),
        }
    }

    fn grade(&self, [x, y]: [i32; 2]) -> Grade {
        if x < 0 || y < 0 || x as usize >= self.width {
            return BLOCKED;
        }
        self.cells
            .get(y as usize * self.width + x as usize)
            .copied()
            .unwrap_or(BLOCKED)
    }

    // A small straight segment in map cells. Diagonal transitions require
    // at least one connected shoulder, otherwise a point contact at the
    // corner of two ledges could carry a blast across a channel.
    pub(super) fn reaches(&self, origin: [i32; 2], target: [i32; 2]) -> bool {
        let [x, y] = origin;
        let [a, b] = target;
        let steps = (a - x).abs().max((b - y).abs());
        let mut prev = origin;
        let mut old = self.grade(prev);
        if old.rise == u8::MAX {
            return false;
        }
        for i in 1..=steps {
            let sample = |p, q| (p * (steps - i) + q * i + steps / 2) / steps;
            let next = [sample(x, a), sample(y, b)];
            let current = self.grade(next);
            if !old.meets(current) {
                return false;
            }
            if prev[0] != next[0] && prev[1] != next[1] {
                let joins = |middle| old.meets(middle) && middle.meets(current);
                if !joins(self.grade([prev[0], next[1]])) && !joins(self.grade([next[0], prev[1]]))
                {
                    return false;
                }
            }
            prev = next;
            old = current;
        }
        true
    }
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;
    use crate::render::landscape::marks::{Brush, History, ImpactStyle};
    use crate::rules::terrain_impact::ImpactKind;

    #[test]
    fn brush_stops_at_cliff_and_channel_but_follows_a_two_level_ramp() {
        let ground = Grade { floor: -1, rise: 0 };
        let upper = Grade { floor: 1, rise: 0 };
        let ramp = Grade { floor: -1, rise: 2 };
        let mut cliff = Relief {
            width: 7,
            cells: vec![ground; 49].into_boxed_slice(),
        };
        for row in cliff.cells.chunks_exact_mut(7) {
            row[4..].fill(upper);
        }
        cliff.cells[7 * 5 + 3] = ramp;
        cliff.cells[7 * 3 + 1] = BLOCKED;
        assert!(cliff.reaches([2, 5], [6, 5]));
        assert!(!cliff.reaches([3, 2], [4, 2]));
        assert!(!cliff.reaches([2, 3], [0, 3]));
        assert!(cliff.reaches([2, 2], [0, 2]));
        cliff.cells[7 * 4 + 2] = BLOCKED;
        assert!(!cliff.reaches([2, 3], [1, 4]));
        let mut h = History::new([7, 7]);
        h.relief = Some(cliff);
        let mut style =
            ImpactStyle::for_weapon(ImpactKind::Bomb, 200, 1., Default::default()).unwrap();
        style.radius = 4.;
        h.stamp(
            Brush {
                id: 1,
                xy: [640, 896],
                style,
            },
            0,
            0,
        );
        let depth = |x: u32, y: u32| {
            let ix = x * 8 + 4;
            let iy = y * 8 + 4;
            h.pages.get(&[ix / 32, iy / 32]).map_or(0, |page| {
                page.rgba(((iy % 32) * 32 + ix % 32) as usize * 4)[3]
            })
        };
        assert!(depth(2, 3) > 0 && depth(2, 2) > 0);
        assert_eq!(depth(4, 3), 0);
        assert_eq!(depth(0, 3), 0);
    }
}
