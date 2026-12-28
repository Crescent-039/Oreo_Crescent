//! A physical, non-projected plane for roots and water. Do not interpolate
//! categorical land data across a cliff; only the direction vector is linear.
mod eddies;
use super::*;
use crate::map::landscape::Surface;
use std::collections::VecDeque;

// Geodesic distance to the outlet for each connected water body. A Euclidean
// direction would run up the inside of a bend and across islands.
fn drainage(cells: &[GroundSample], w: usize) -> Vec<[u8; 2]> {
    let n = cells.len();
    let mut travel = vec![u32::MAX; n];
    let mut q = VecDeque::new();
    let mut flow = vec![[128u8, 128]; n];
    let near = |i: usize| {
        [
            (i.wrapping_sub(1), -1, 0),
            (i + 1, 1, 0),
            (i.wrapping_sub(w), 0, -1),
            (i + w, 0, 1),
            (i.wrapping_sub(w + 1), -1, -1),
            (i.wrapping_sub(w - 1), 1, -1),
            (i + w - 1, -1, 1),
            (i + w + 1, 1, 1),
        ]
        .into_iter()
        .filter(move |&(j, _, _)| j < n && (i % w).abs_diff(j % w) <= 1 && cells[j].kind == SEA)
    };
    for i in (0..n).rev() {
        if cells[i].kind != SEA || travel[i] != u32::MAX {
            continue;
        }
        travel[i] = 0;
        q.push_back(i);
        while let Some(a) = q.pop_front() {
            for (j, _, _) in near(a) {
                if travel[j] == u32::MAX {
                    travel[j] = travel[a] + 1;
                    q.push_back(j);
                }
            }
        }
    }
    for i in 0..n {
        if cells[i].kind != SEA {
            continue;
        }
        let mut x = 0i32;
        let mut y = 0i32;
        for (j, dx, dy) in near(i) {
            let t = (travel[i] as i32 - travel[j] as i32).signum();
            x += t * dx;
            y += t * dy;
        }
        let len = (x as f32).hypot(y as f32).max(1.);
        flow[i] = [x, y].map(|v| (128. + v as f32 * 118. / len).round() as u8);
    }
    let mut previous = flow.clone();
    for _ in 0..4 {
        std::mem::swap(&mut flow, &mut previous);
        for (i, c) in cells.iter().enumerate() {
            if c.kind != SEA && c.kind != SHORE {
                continue;
            }
            let mut sum = previous[i].map(|v| u32::from(v) * 2);
            let mut count = 2;
            for (j, _, _) in near(i) {
                sum[0] += u32::from(previous[j][0]);
                sum[1] += u32::from(previous[j][1]);
                count += 1;
            }
            flow[i] = sum.map(|v| ((v + count / 2) / count) as u8);
        }
    }
    flow
}

// Expand this tiny exclusion by one tile. A tuft just landward of a
// deck can still project over its rail, especially in the presence of wind.
fn exclude_decks(cells: &[GroundSample], w: usize, i: usize) -> bool {
    let x = i % w;
    let y = i / w;
    (y.saturating_sub(1)..=(y + 1).min(cells.len() / w - 1)).any(|r| {
        cells[r * w + x.saturating_sub(1)..=r * w + (x + 1).min(w - 1)]
            .iter()
            .any(|c| c.bridge)
    })
}

pub(super) fn extend(
    data: &mut Vec<u8>,
    cells: &[GroundSample],
    coast: &[u8],
    roads: &[u8],
    w: usize,
    style: &Surface,
) {
    let mut flow = (style.current != 0).then(|| drainage(cells, w));
    let eddies = flow
        .as_mut()
        .filter(|_| style.water_motion != 0)
        .map(|f| eddies::bend(cells, w, f, style));
    let n = cells.len();
    let greenery = style.forest != 0 || style.understory != 0;
    let mut strength = vec![0u8; n];
    let mut histogram = [0usize; 256];
    let mut sites = 0usize;
    if greenery {
        let seed = u32::from(style.seed);
        let noise = super::super::materials::noise;
        for (i, c) in cells.iter().enumerate() {
            if c.blocked
                || c.kind != GROUND
                || roads[i] <= 158
                || c.vegetation == 0
                || coast[i] < 166
                || c.bridge
            {
                continue;
            }
            let x = (i % w) as u32;
            let y = (i / w) as u32;
            // Rain shadows, moisture, elevation, and openings at several scales.
            let damp = 1.0 - (coast[i] - 128) as f32 / 127.;
            let v = 0.53 * noise(x, y, 32, seed ^ 5931)
                + 0.35 * noise(x, y, 8, seed ^ 0x3ad1)
                + 0.21 * noise(x, y, 4, seed ^ 0x12a7)
                + 0.14 * noise(x, y, 2, seed ^ 2241)
                + 0.18 * damp
                + (f32::from(c.vegetation) / 255. - 0.5) * 0.38
                + 0.021 * f32::from(c.height)
                - if c.slope != 0 { 0.08 } else { 0. };
            let rank = (124. + 125. * v).clamp(1., 255.) as u8;
            strength[i] = rank;
            sites += 1;
            histogram[rank as usize] += 1;
        }
    }
    // Percentile threshold makes Forest a coverage target rather than an
    // arbitrary noise cutoff. Open clearings and individual trees are sampled
    // later in the vertex stage, once per visible tile.
    let goal = sites * usize::from(style.forest) / 100;
    let mut total = 0usize;
    let mut boundary = 255;
    for i in (1..=255).rev() {
        total += histogram[i];
        boundary = i;
        if total >= goal {
            break;
        }
    }
    let mut count = 0;
    data.reserve(n * 4);
    for (i, c) in cells.iter().enumerate() {
        let rank = strength[i];
        let wooded = if rank > 0 && style.forest > 0 {
            let offset = i32::from(rank) - boundary as i32;
            if offset >= 0 {
                count += 1;
            }
            (128 + offset * 6).clamp(1, 255) as u8
        } else {
            0
        };
        let margins = matches!(c.kind, SHORE | GROUND) && coast[i] < 236;
        let habitat =
            if c.blocked || c.bridge || (greenery && margins && exclude_decks(cells, w, i)) {
                0
            } else if c.kind == SHORE {
                u8::from(roads[i] > 160 && coast[i] > 70)
            } else if c.kind == GROUND && c.vegetation == 0 {
                2
            } else if c.kind == GROUND && roads[i] > 156 {
                if coast[i] < 215 { 3 } else { 4 }
            } else {
                0
            };
        let wooded = if habitat == 1 && greenery {
            let x = (i % w) as u32;
            let y = (i / w) as u32;
            let patch = super::super::materials::noise(x, y, 4, u32::from(style.seed) ^ 0x729d);
            (136. + 164. * patch).clamp(1., 255.) as u8
        } else {
            wooded
        };
        let [dx, dy] = flow.as_ref().map_or([128, 128], |v| v[i]);
        let intensity = if c.kind == SEA {
            eddies.as_ref().map_or(0, |v| v[i])
        } else {
            wooded
        };
        data.extend_from_slice(&[intensity, habitat, dx, dy]);
    }
    log::info!(
        "Landscape ecology: {count}/{sites} woodland cells, target {}%, current {}",
        style.forest,
        style.current
    );
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;
    #[test]
    fn no_reeds_on_a_low_bridge_or_its_rail() {
        let mut cells = vec![
            GroundSample {
                kind: SHORE,
                ..Default::default()
            };
            25
        ];
        cells[10].bridge = true;
        let s = Surface {
            understory: 100,
            ..Default::default()
        };
        let mut data = vec![];
        extend(&mut data, &cells, &[128; 25], &[255; 25], 5, &s);
        for i in 0..25 {
            let empty = (1..=3).contains(&(i / 5)) && i % 5 < 2;
            assert_eq!(data[4 * i + 1], u8::from(!empty), "tile {i}");
        }
    }
    #[test]
    fn disconnected_water_moves_towards_separate_outlets() {
        let mut cells = vec![GroundSample::default(); 19 * 19];
        for y in 1..18 {
            cells[y * 19 + 1].kind = SEA;
            cells[y * 19 + 17].kind = SEA;
        }
        for x in 1..=9 {
            cells[17 * 19 + x].kind = SEA;
        }
        let flow = drainage(&cells, 19);
        assert!(flow[8 * 19 + 1][1] > 216 && flow[8 * 19 + 17][1] > 216);
        assert!(flow[17 * 19 + 6][0] > 200);
        assert_eq!(flow[8 * 19 + 9], [128, 128]);
    }
}
