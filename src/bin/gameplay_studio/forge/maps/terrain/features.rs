//! World-cell paths for tributaries, backwaters, passes and hiking trails.
//! One bounded raster is shared between the shoreline and elevation passes.
//! All geometry is fixed point: no platform-dependent float rounding in a map.
use super::*;

#[derive(Clone, Copy, Deserialize, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub(super) enum Kind {
    Tributary,
    Lake,
    Island,
    Ridge,
    Ravine,
    Trail,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Feature {
    kind: Kind,
    path: Vec<Point>,
    radius: u8,
}

#[derive(Default, Clone, Copy, Debug, PartialEq)]
pub(super) struct Influence {
    pub water: i8,
    pub relief: i16,
    pub trail: bool,
}

pub(super) struct Features {
    pub side: usize,
    pub data: Vec<Influence>,
    pub wet: bool,
}

fn sq_dist(x: i32, y: i32, a: [i32; 2], b: [i32; 2]) -> i64 {
    // Squared distance in sixteenths of a tile, including round caps.
    let [u, v] = [i64::from(b[0] - a[0]), i64::from(b[1] - a[1])];
    let dx = i64::from(x - a[0]);
    let dy = i64::from(y - a[1]);
    let d = (u * u + v * v).max(1);
    let t = (dx * u + dy * v).clamp(0, d);
    let rx = dx * 16 - u * t * 16 / d;
    let ry = dy * 16 - v * t * 16 / d;
    rx * rx + ry * ry
}

impl Features {
    pub(super) fn get(&self, x: i32, y: i32) -> Influence {
        if self.data.is_empty()
            || x < 0
            || y < 0
            || x as usize >= self.side
            || y as usize >= self.side
        {
            Influence::default()
        } else {
            self.data[y as usize * self.side + x as usize]
        }
    }

    pub(super) fn build(map: &MapFile, features: &[Feature], seed: u16) -> Result<Self> {
        let side = (map.header.width + map.header.height) as usize + 2;
        let mut result = Self {
            side,
            data: Vec::new(),
            wet: false,
        };
        if features.is_empty() {
            return Ok(result);
        }
        ensure!(features.len() <= 64, "at most 64 landform features");
        let bounds = PlayfieldBounds::from_map_header(&map.header);
        result.data = vec![Influence::default(); side * side];
        let mut budget = 16_000_000usize;
        for (index, f) in features.iter().enumerate() {
            let range = match f.kind {
                Kind::Trail => 1..=5,
                Kind::Tributary => 3..=24,
                Kind::Ridge | Kind::Ravine => 4..=72,
                Kind::Lake | Kind::Island => 5..=64,
            };
            let n = f.path.len();
            ensure!(
                (1..=64).contains(&n)
                    && range.contains(&f.radius)
                    && f.path
                        .iter()
                        .all(|&[x, y]| bounds.contains_geometry_packed(x.into(), y.into())),
                "landform.features[{index}]: expected 1..64 playable coordinates and radius {range:?}"
            );
            result.wet |= matches!(f.kind, Kind::Tributary | Kind::Lake);
            let r = i32::from(f.radius);
            let margin = r + r / 4 + 1;
            for k in 0..n.saturating_sub(1).max(1) {
                let a = f.path[k].map(i32::from);
                let b = f.path[(k + 1).min(n - 1)].map(i32::from);
                let low = |j: usize| (a[j].min(b[j]) - margin).max(1);
                let high = |j: usize| (a[j].max(b[j]) + margin).min(side as i32 - 2);
                let area = (high(0) - low(0) + 1) * (high(1) - low(1) + 1);
                budget = budget.checked_sub(area as usize).context(
                    "landform features exceed raster budget; subdivide long diagonal paths",
                )?;
                for y in low(1)..=high(1) {
                    for x in low(0)..=high(0) {
                        let d = sq_dist(x, y, a, b);
                        if d > i64::from((margin * 16).pow(2)) {
                            continue;
                        }
                        let wobble = relief::noise(x, y, 11, seed ^ 0x62ed)
                            + relief::noise(x, y, 5, seed ^ 0x7f55) / 3;
                        let radius = r * 16 + wobble * r / 386;
                        let max = i64::from(radius * radius);
                        if d > max {
                            continue;
                        }
                        let value = (1024 - 1024 * d / max) as i16;
                        let field = &mut result.data[y as usize * side + x as usize];
                        match f.kind {
                            Kind::Tributary | Kind::Lake if field.water >= 0 => field.water = 1,
                            Kind::Island => field.water = -1,
                            Kind::Ridge if field.relief >= 0 => {
                                field.relief = field.relief.max(value)
                            }
                            Kind::Ravine => field.relief = field.relief.min(-value),
                            Kind::Trail => field.trail = true,
                            _ => {}
                        }
                    }
                }
            }
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn segments_are_bounded_and_round() {
        assert_eq!(sq_dist(3, 6, [0, 0], [10, 0]), 36 * 256);
        assert_eq!(sq_dist(3, 6, [3, 2], [3, 2]), 16 * 256);
        assert_eq!(sq_dist(1, 1, [2, 2], [4, 4]), 512);
        assert_eq!(sq_dist(1017, 1017, [2, 2], [1023, 1023]), 0);
    }
}
