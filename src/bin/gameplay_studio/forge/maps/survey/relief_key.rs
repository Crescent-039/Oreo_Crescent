//! A cartographic key for the two-pixels-per-cell preview. Use physical
//! shore distance, slope aspect and snow levels from the actual map. No
//! lighting device, material file or screenshot is needed by the compiler.
use super::*;
use vera20k_core::map::landscape::{Biome, RockStyle};

fn mix(a: [i32; 3], b: [i32; 3], n: i32) -> [i32; 3] {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * n.clamp(0, 100) / 100)
}

impl Grid {
    pub(super) fn shaded_color(&self, i: usize, c: Cell, s: &Surface) -> [u8; 3] {
        if c.deck || c.ore != 0 || c.item.is_some() || c.land == LandType::Road {
            return self.color(c);
        }
        let [x, y] = self.xy(i).map(i32::from);
        let at = |dx: i32, dy: i32| {
            let (u, v) = (x + dx, y + dy);
            if u < 0 || v < 0 || u >= self.side as i32 || v >= self.side as i32 {
                return c;
            }
            let p = self.cells[v as usize * self.side + u as usize];
            if p.inside { p } else { c }
        };
        let z = i32::from(c.z);
        let wet = c.land == LandType::Water;
        let rock = matches!(c.land, LandType::Rock | LandType::Wall);
        let coast = c.land == LandType::Beach;
        let snow = if s.biome == Biome::Tundra { 74 } else { 0 };
        let frost = i32::from(s.snow.unwrap_or(snow))
            .max(
                s.snow_line
                    .map_or(0, |line| 45 + (z - i32::from(line)) * 43),
            )
            .clamp(0, 100);
        let heights = |a: i32, b: i32| i32::from(at(a, b).z);
        let facing = 9 * (heights(1, 0) - heights(-1, 0))
            + 4 * (heights(0, 1) - heights(0, -1))
            + 4 * (heights(2, 0) - heights(-2, 0));
        let shadow = (1..=5)
            .map(|dx| (heights(-dx, 0) - z) * 9 - 4 * dx)
            .max()
            .unwrap_or(0)
            .clamp(0, 39);
        let (ground, sand, sea, shallows) = match s.biome {
            Biome::Tundra => (
                [103, 119, 130],
                [132, 153, 167],
                [19, 46, 76],
                [93, 165, 185],
            ),
            Biome::Meadow => ([95, 119, 58], [191, 177, 126], [26, 71, 95], [73, 142, 138]),
            Biome::Badlands => (
                [190, 124, 69],
                [238, 185, 111],
                [38, 76, 89],
                [108, 163, 141],
            ),
            Biome::Coast => ([91, 121, 66], [233, 193, 116], [12, 53, 81], [55, 178, 168]),
            Biome::Volcanic => ([67, 55, 60], [112, 81, 73], [29, 39, 56], [106, 80, 76]),
        };
        let cliff = match s.rock() {
            RockStyle::Granite => [83, 82, 76],
            RockStyle::Sandstone => [137, 72, 46],
            RockStyle::Basalt => [39, 34, 40],
            RockStyle::Glacier => [82, 146, 175],
        };
        let point = if wet {
            // Support from several directions gives an even shelf. A single
            // impassable reef must not cast four bright rays across deep sea.
            let mut shelf = [
                (1, 0),
                (1, 1),
                (0, 1),
                (-1, 1),
                (-1, 0),
                (-1, -1),
                (0, -1),
                (1, -1),
            ]
            .map(|(dx, dy)| {
                let step = if dx == 0 || dy == 0 { 10 } else { 14 };
                let d = (1..=6).find(|&d| {
                    let q = at(dx * d, dy * d);
                    !q.deck
                        && q.land != LandType::Water
                        && (q.land == LandType::Beach || q.walk || q.z > 0)
                });
                d.map_or(0, |d| (72 - d * step).max(0))
            });
            shelf.sort_unstable();
            let shallow = (shelf[7] + shelf[6] + shelf[5]) * 100 / 178;
            let foam = mix(
                shallows,
                [191, 217, 229],
                frost * (shallow - 69).max(0) / 31,
            );
            mix(sea, foam, shallow)
        } else {
            let hard = if rock {
                100
            } else if c.land == LandType::Rough {
                26
            } else if c.slope != 0 {
                27
            } else {
                0
            };
            let mut bed = if coast {
                sand
            } else {
                mix(ground, cliff, hard)
            };
            if s.vent_strength() != 0 && !rock && !coast {
                let low = (1..=4)
                    .map(|d| {
                        heights(-d, 0)
                            .max(heights(0, -d))
                            .max(heights(d, 0))
                            .max(heights(0, d))
                            - z
                    })
                    .max()
                    .unwrap_or(0);
                if low >= 3 {
                    let lift = if low >= 4 { 85 } else { 52 };
                    bed = mix(
                        bed,
                        [245, 99, 40],
                        lift * i32::from(s.vent_strength()) / 100,
                    );
                }
            }
            let snow = mix(
                bed,
                [193, 211, 226],
                if rock {
                    frost / 3
                } else if s.vent_strength() != 0 {
                    frost * 4 / 5
                } else {
                    frost
                },
            );
            let light = (facing.clamp(-35, 33) - shadow + z.min(12) * 4).clamp(-56, 45);
            snow.map(|v| v + light)
        };
        mix(
            self.color(c).map(i32::from),
            point,
            i32::from(s.geology_strength()) * i32::from(s.strength) / 100,
        )
        .map(|n| n.clamp(0, 255) as u8)
    }
}
