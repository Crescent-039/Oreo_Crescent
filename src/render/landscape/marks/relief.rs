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

// Read the committed eight-byte ground projection. Copying the initial
// field here would leave collapsed cliffs and thawed ice out of date.
#[derive(Clone, Copy)]
pub(in crate::render::landscape) struct Relief<'a>(
    pub(in crate::render::landscape) &'a ResolvedTerrainGrid,
);

impl Relief<'_> {
    fn grade(&self, [x, y]: [i32; 2]) -> Grade {
        let (Ok(x), Ok(y)) = (u16::try_from(x), u16::try_from(y)) else {
            return BLOCKED;
        };
        let Some(index) = self.0.index(x, y) else {
            return BLOCKED;
        };
        let c = self.0.hot_cell(index);
        if c.land_type == LandType::Water.as_index() {
            return BLOCKED;
        }
        Grade {
            floor: c.level as i8,
            rise: match c.slope_type {
                0 => 0,
                13..=16 => 2,
                _ => 1,
            },
        }
    }

    pub(in crate::render::landscape) fn reached(self, at: [i32; 2], x: u16, y: u16) -> bool {
        self.reaches(at.map(|v| v.div_euclid(256)), [i32::from(x), i32::from(y)])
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
        let mut terrain = crate::map::resolved_terrain::test_flat_ground_grid(7);
        for y in 0..7 {
            for x in 0..7 {
                let cell = terrain.cell_mut_for_test(x, y).unwrap();
                cell.level = if x < 4 { u8::MAX } else { 1 };
            }
        }
        terrain.cell_mut_for_test(3, 5).unwrap().slope_type = 13;
        terrain.cell_mut_for_test(1, 3).unwrap().land_type = LandType::Water.as_index();
        terrain.cell_mut_for_test(2, 4).unwrap().land_type = LandType::Water.as_index();
        terrain.refresh_hot_cells();
        let cliff = Relief(&terrain);
        assert!(cliff.reaches([2, 5], [6, 5]));
        assert!(!cliff.reaches([3, 2], [4, 2]));
        assert!(!cliff.reaches([2, 3], [0, 3]));
        assert!(cliff.reaches([2, 2], [0, 2]));
        assert!(!cliff.reaches([2, 3], [1, 4]));
        let mut h = History::new([7, 7]);
        let mut style =
            ImpactStyle::for_weapon(ImpactKind::Bomb, 200, 1., Default::default()).unwrap();
        style.radius = 4.;
        let hit = Brush {
            id: 1,
            xy: [640, 896],
            style,
        };
        h.stamp(hit, 0, 0, Some(cliff));
        let depth = |h: &History, x: u32, y: u32| {
            let ix = x * 8 + 4;
            let iy = y * 8 + 4;
            h.pages.get(&[ix / 32, iy / 32]).map_or(0, |page| {
                page.rgba(((iy % 32) * 32 + ix % 32) as usize * 4)[3]
            })
        };
        assert!(depth(&h, 2, 3) > 0 && depth(&h, 2, 2) > 0);
        assert_eq!(depth(&h, 4, 3), 0);
        assert_eq!(depth(&h, 0, 3), 0);
        // Collapse an intervening shoulder, without rebuilding the history.
        terrain.cell_mut_for_test(3, 3).unwrap().slope_type = 15;
        terrain.refresh_hot_cells();
        let open = Relief(&terrain);
        assert!(open.reached(hit.xy, 4, 3));
        h.stamp(hit, 1, 0, Some(open));
        assert!(depth(&h, 4, 3) > 0);
        assert_eq!(depth(&h, 0, 3), 0);
    }
}
