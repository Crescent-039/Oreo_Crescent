//! Integer height field used only by the map compiler. The template compiler
//! consumes shared corner heights, not independent centre samples.
use super::landform::Landform;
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

fn sample(x: i32, y: i32, w: i32, seed: u16) -> i32 {
    let u = x + noise(x, y, w, seed ^ 0x1bd5) * w / 3000;
    let v = y + noise(x, y, w, seed ^ 0xba21) * w / 3000;
    // Three octaves and a broad valley floor.
    let roll = (6 * noise(u, v, w, seed)
        + 3 * noise(u, v, w / 2, seed ^ 0x93c1)
        + noise(u, v, w / 4, seed ^ 0x2365))
        / 10;
    (roll + 345).clamp(0, UNIT)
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
fn limit(field: &mut [u8], w: usize) {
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
