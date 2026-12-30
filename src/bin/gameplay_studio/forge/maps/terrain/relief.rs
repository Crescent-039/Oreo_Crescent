//! Integer height field used only by the map compiler. The template compiler
//! consumes shared corner heights, not independent centre samples.
use super::landform::{Landform, Shape};
const UNIT: i32 = 1024;

pub(super) fn key(x: i32, y: i32, seed: u16) -> u32 {
    let mut n = (x as u32).wrapping_mul(0x9e37_79b9)
        ^ (y as u32).wrapping_mul(0x94d0_49bb)
        ^ (seed as u32).wrapping_mul(0x85eb_ca6b);
    n = (n ^ (n >> 16)).wrapping_mul(0x7feb_352d);
    n = (n ^ (n >> 15)).wrapping_mul(0x846c_a68b);
    n ^ (n >> 16)
}

/// Fixed-point smooth noise. Euclidean remainder keeps a warped origin continuous.
pub(super) fn noise(x: i32, y: i32, span: i32, seed: u16) -> i32 {
    let a = x.div_euclid(span);
    let b = y.div_euclid(span);
    let smooth = |v: i32| {
        let t = v.rem_euclid(span) * UNIT / span;
        (t * t / UNIT) * (3 * UNIT - 2 * t) / UNIT
    };
    let (tx, ty) = (smooth(x), smooth(y));
    let val = |x, y| (key(x, y, seed) >> 21) as i32 - UNIT;
    let lerp = |a: i32, b: i32, t: i32| a + (b - a) * t / UNIT;
    let band = |y| lerp(val(a, y), val(a + 1, y), tx);
    lerp(band(b), band(b + 1), ty)
}

/// Two warped contours, offset from one another to open up deep and
/// shallow channels. Leave a rock island on maps large enough for a second
/// complete set of shore templates. The normal water pass resolves the edge.
pub(super) fn lagoon(x: i32, y: i32, r: i32, seed: u16) -> bool {
    if x.abs().max(y.abs()) > 2 * r {
        return false;
    }
    let n = |div: i32, id: u16| noise(x, y, (r / div).max(6), seed ^ id);
    let skew = if seed & 1 != 0 { 1 } else { -1 };
    let u = x + y * skew / 5 + (n(1, 0x3c2a) + n(2, 0x41e1) / 3) * r / 3800;
    let v = y - x * skew / 6 + (n(1, 0xde3b) + n(2, 0x1739) / 3) * r / 3600;
    let b = r + (n(1, 0x8e43) + n(3, 0x54fa) / 3) * r / 3950;
    let outer = u * u * 3 / 4 + v * v * 5 / 4 < b * b;
    // A sheltered backwater on the far side of a recurved spit.
    let cove = (u + r * 3 / 4).pow(2) + (v - r * skew / 2).pow(2) < (r / 2).pow(2);
    let headland = (u - r * 7 / 8).pow(2) + (v + r * skew * 3 / 5).pow(2) < (r * 7 / 16).pow(2);
    let island = r >= 28
        && (u - r / 9).pow(2) + (v + r * skew / 10).pow(2)
            < (r * 33 / 100 + n(2, 0x3dd0) * r / 9600).pow(2);
    (outer || cove) && !headland && !island
}

/// Feather the outside of a protected base, never raising a buildable
/// corner. Square exclusions alone create conspicuous, perfectly straight
/// ramps. Use the distance to the square, with broad spurs on its approach.
pub(super) fn foothills(field: &mut [u8], w: usize, center: [u16; 2], radius: u8, seed: u16) {
    let [cx, cy] = center.map(i32::from);
    let edge = i32::from(radius) * 2 + 1;
    let reach = i32::from(radius) + 20;
    for y in (cy - reach).max(0)..=(cy + reach).min(w as i32 - 1) {
        for x in (cx - reach).max(0)..=(cx + reach).min(w as i32 - 1) {
            let h = &mut field[y as usize * w + x as usize];
            if *h == 0 {
                continue;
            }
            let dx = ((2 * (x - cx) - 1).abs() - edge).max(0);
            let dy = ((2 * (y - cy) - 1).abs() - edge).max(0);
            let d = (dx * dx + dy * dy).isqrt();
            let apron =
                22 + noise(x, y, 15, seed ^ 0x9714) / 110 + noise(x, y, 7, seed ^ 0x3915) / 250;
            let k = (d * UNIT / apron).clamp(0, UNIT);
            let smooth = k * k / UNIT * (3 * UNIT - 2 * k) / UNIT;
            *h = ((i32::from(*h) * smooth + UNIT / 2) / UNIT) as u8;
        }
    }
}

fn sample(x: i32, y: i32, w: i32, seed: u16, shape: Shape, center: i32) -> i32 {
    let u = x + noise(x, y, w, seed ^ 0x1bd5) * w / 3000;
    let v = y + noise(x, y, w, seed ^ 0xba21) * w / 3000;
    // Three octaves and a broad valley floor.
    let roll = (6 * noise(u, v, w, seed)
        + 3 * noise(u, v, w / 2, seed ^ 0x93c1)
        + noise(u, v, w / 4, seed ^ 0x2365))
        / 10;
    let shaped = match shape {
        Shape::Rolling => roll + 345,
        Shape::Lagoon => {
            // Low benches divided by ridges running along the coast.
            let shelf = noise(u, v, w + 9, seed ^ 0x614a);
            let spine = noise(u + v / 3, v, w / 2 + 2, seed ^ 0x441c).abs();
            252 + shelf * 2 / 3 + roll / 2 + (394 - spine).max(0)
        }
        // Two scales of folded strata. The wide warp keeps the crest
        // continuous as the smaller spurs branch off into the valleys.
        Shape::Ridges => {
            let a = noise(u + v / 3, v / 2, w, seed ^ 0xe884).abs();
            let b = noise(u * 2 - v / 3, v, w, seed ^ 0x237e).abs();
            970 - a * 5 / 4 - b / 2 + roll / 2
        }
        Shape::Mesas => {
            // Broad flat benches with a steeper cap rock lip.
            let mass = roll + noise(u, v, w * 2, seed ^ 0x01a3) / 3;
            (mass + 360).clamp(0, 310) + (mass - 45).clamp(0, 145) * 4 + (mass - 290).max(0) / 3
        }
        Shape::Dunes => {
            // One steep slip face and a long windward side, broken up by
            // unevenly spaced crests. No trigonometry or platform RNG.
            let phase = (x * UNIT + y * 394) / w + noise(x, y, w * 2, seed ^ 0x704b) / 2 + roll / 3;
            let p = phase.rem_euclid(UNIT);
            let ridge = (p * 4 / 3).min((UNIT - p) * 4);
            ridge * (840 + roll / 3) / UNIT + roll / 5
        }
        Shape::Caldera => {
            let a = x - center;
            let b = y - center + 1;
            let radius = ((a * a + b * b) * 256).isqrt();
            let d = radius * 64 / w + noise(u, v, w / 2, seed ^ 0x1e5c) / 7;
            // A steep inner rim and a broad broken outer skirt.
            let rim = (d - 600).max(0) * 3;
            rim.min(1024 - (d - 940).max(0)).max(0) + roll / 3
        }
        Shape::Fjord => {
            // Preserve a flat glacial trough beside the channel. Tributary
            // cuts get shallower as they approach the valley floor.
            let offset = noise(0, y, 25, seed ^ 0x5c67) * 8 / UNIT;
            let wall = ((x - center - offset).abs() * UNIT / w - 164).clamp(0, 490);
            let notch = noise(u / 2, v * 2, w, seed ^ 0x34bf).abs();
            (wall * (2270 - notch) / UNIT) + roll / 2
        }
    };
    shaped.clamp(0, UNIT)
}

fn neighbors(i: usize, w: usize) -> [usize; 8] {
    [
        i - 1,
        i + 1,
        i - w,
        i + w,
        i - w - 1,
        i + w + 1,
        i - w + 1,
        i + w - 1,
    ]
}

/// Simultaneous talus transport and downhill water/sediment transport.
/// All transfers use the previous step; a row traversal cannot steer a river.
fn erode(height: &mut [i32], w: usize, n: u8) {
    if n == 0 {
        return;
    }
    let mut water = vec![0i32; height.len()];
    let mut sediment = vec![0i32; height.len()];
    let mut next_water = water.clone();
    let mut next_sediment = sediment.clone();
    let mut delta = water.clone();
    for _ in 0..n {
        next_water.fill(0);
        next_sediment.fill(0);
        delta.fill(0);
        for i in w + 1..height.len() - w - 1 {
            if i % w == 0 || i % w == w - 1 || height[i] <= 0 {
                continue;
            }
            let [first, rest @ ..] = neighbors(i, w);
            let mut j = first;
            for k in rest {
                if height[k] < height[j] {
                    j = k
                }
            }
            let drop = height[i] - height[j];
            if drop <= 8 {
                delta[i] += sediment[i];
                continue;
            }
            let flow = (water[i] + 16).min(8192);
            let creep = (drop - 230).max(0) / 6;
            let capacity = (flow * drop / 1536).min(160);
            let cut = ((capacity - sediment[i]) / 3)
                .max(-sediment[i])
                .min((height[i] - creep).max(0));
            delta[i] -= creep + cut;
            delta[j] += creep;
            next_water[j] += flow * 3 / 4;
            next_sediment[j] += sediment[i] + cut;
        }
        for (h, d) in height.iter_mut().zip(&delta) {
            *h = (*h + d).clamp(0, 12 * UNIT)
        }
        std::mem::swap(&mut water, &mut next_water);
        std::mem::swap(&mut sediment, &mut next_sediment);
    }
    for (h, s) in height.iter_mut().zip(sediment) {
        *h += s;
    }
}

/// Distance transform in the max norm. Diagonals also rise at most one
/// level, so all sixteen corner patterns have an actual theater template.
pub(super) fn limit(field: &mut [u8], w: usize) {
    for _ in 0..2 {
        for i in w + 1..field.len() - w - 1 {
            if i % w == 0 || i % w == w - 1 {
                continue;
            }
            let bound = [
                field[i - 1],
                field[i - w - 1],
                field[i - w],
                field[i - w + 1],
            ]
            .into_iter()
            .min()
            .unwrap_or(0);
            field[i] = field[i].min(bound.saturating_add(1));
        }
        field.reverse();
    }
}

#[cfg(test)]
fn field(w: usize, open: &[bool], plan: &Landform, seed: u16) -> Vec<u8> {
    sculpt(w, open, plan, seed, &[])
}

pub(super) fn sculpt(
    w: usize,
    open: &[bool],
    plan: &Landform,
    seed: u16,
    shapes: &[super::features::Influence],
) -> Vec<u8> {
    let mut f = vec![0; w * w];
    if plan.height == 0 {
        return f;
    }
    let mut raw: Vec<i32> = (0..w * w)
        .map(|i| {
            let base = sample(
                (i % w) as i32,
                (i / w) as i32,
                i32::from(plan.wavelength),
                seed,
                plan.shape,
                w as i32 / 2 - 1,
            );
            let delta = shapes.get(i).map_or(0, |p| i32::from(p.relief));
            let profile = if delta > 0 {
                base + (UNIT - base) * delta / UNIT
            } else {
                (base + delta).max(0)
            };
            profile * i32::from(plan.height)
        })
        .collect();
    erode(&mut raw, w, plan.erosion);
    for y in 1..w - 1 {
        for x in 1..w - 1 {
            let i = y * w + x;
            if [i, i - 1, i - w, i - w - 1].into_iter().all(|j| open[j]) {
                f[i] = ((raw[i] + UNIT / 2) / UNIT).clamp(0, i32::from(plan.height)) as u8;
            }
        }
    }
    limit(&mut f, w);
    f
}

pub(super) fn cell(field: &[u8], w: usize, i: usize) -> (u8, u8) {
    let h = [field[i], field[i + 1], field[i + w + 1], field[i + w]];
    let z = h[0].min(h[1]).min(h[2]).min(h[3]);
    let mask = h
        .into_iter()
        .enumerate()
        .fold(0, |m, (bit, v)| m | ((v > z) as usize) << bit);
    (z, super::SLOPES[mask])
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn gradual_aprons_leave_the_whole_base_flat() {
        let w = 96;
        let mut grid = vec![8u8; w * w];
        foothills(&mut grid, w, [44, 46], 13, 579);
        limit(&mut grid, w);
        for x in 31..=57 {
            for y in 33..=59 {
                assert_eq!(cell(&grid, w, y * w + x), (0, 0));
            }
        }
        assert!(grid[46 * w + 60] < 3);
        assert_eq!(grid[46 * w + 80], 8);
    }

    #[test]
    fn profiles_are_distinct_repeatable_and_respect_bridge_exclusions() {
        let w = 132;
        let allowed = (0..w * w)
            .map(|i| i % w > 1 && i % w < w - 2 && i / w > 1 && i / w < w - 2 && i / w != 75)
            .collect::<Vec<_>>();
        let mut results = std::collections::BTreeSet::new();
        for shape in [
            Shape::Rolling,
            Shape::Ridges,
            Shape::Mesas,
            Shape::Dunes,
            Shape::Caldera,
            Shape::Fjord,
            Shape::Lagoon,
        ] {
            let cfg = Landform {
                height: 8,
                shape,
                ..Landform::default()
            };
            let heights = field(w, &allowed, &cfg, 3050);
            assert_eq!(heights, field(w, &allowed, &cfg, 3050));
            assert_ne!(heights, field(w, &allowed, &cfg, 3085));
            assert!(heights.iter().any(|v| *v >= 5), "{shape:?}");
            for i in w + 1..w * (w - 2) - 1 {
                if i % w == 0 || i % w == w - 1 {
                    continue;
                }
                assert!(
                    neighbors(i, w)
                        .iter()
                        .all(|&j| heights[i].abs_diff(heights[j]) <= 1)
                );
                if !allowed[i] {
                    assert_eq!(cell(&heights, w, i), (0, 0));
                }
            }
            if shape == Shape::Caldera {
                assert_eq!(heights[65 * w + 65], 0);
            }
            assert!(results.insert(heights));
        }
    }

    #[test]
    fn corner_continuity_survives_erosion_and_exclusions() {
        let w = 103usize;
        let allowed = (0..w * w)
            .map(|i| i % w > 1 && i % w < w - 2 && i / w > 1 && i / w < w - 2 && i % w != 43)
            .collect::<Vec<_>>();
        let mut cfg = Landform::default();
        cfg.height = 7;
        let a = field(w, &allowed, &cfg, 2145);
        assert_eq!(a, field(w, &allowed, &cfg, 2145));
        assert_ne!(a, field(w, &allowed, &cfg, 2146));
        cfg.erosion = 0;
        assert_ne!(a, field(w, &allowed, &cfg, 2145));
        for i in w + 1..w * (w - 2) - 1 {
            if i % w == 0 || i % w == w - 1 {
                continue;
            }
            assert!(neighbors(i, w).iter().all(|&j| a[i].abs_diff(a[j]) <= 1));
            if !allowed[i] {
                assert_eq!(cell(&a, w, i), (0, 0));
            }
        }
    }
}
