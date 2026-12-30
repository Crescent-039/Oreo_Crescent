//! A cell's aspect and wind shadow are stable for the whole match. Do not
//! depend on the camera, the current season, or simulation randomness.
use super::super::super::materials::noise;
use super::GroundSample;

#[derive(Default, Clone, Copy)]
pub(super) struct Site {
    pub rank: u8,
    pub needles: u8,
    pub exposure: u8,
}

pub(super) fn classify(
    cells: &[GroundSample],
    w: usize,
    i: usize,
    coast: u8,
    seed: u32,
    ecology: f32,
) -> Site {
    let c = cells[i];
    let (x, y) = ((i % w) as u32, (i / w) as u32);
    let h = f32::from(c.height);
    let damp = 1. - f32::from(coast.saturating_sub(128)) / 127.;
    let original = 0.53 * noise(x, y, 32, seed ^ 5931)
        + 0.35 * noise(x, y, 8, seed ^ 0x3ad1)
        + 0.21 * noise(x, y, 4, seed ^ 0x12a7)
        + 0.14 * noise(x, y, 2, seed ^ 2241)
        + 0.18 * damp
        + (f32::from(c.vegetation) / 255. - 0.5) * 0.38
        + 0.021 * h
        - if c.slope != 0 { 0.08 } else { 0. };
    let mut rank = original;
    let mut needles = 0.5;
    let mut exposure = 0.5;
    if ecology > 0. {
        let sample = |dx: i32, dy: i32| {
            let u = x as i32 + dx;
            let v = y as i32 + dy;
            if u < 0 || v < 0 || u >= w as i32 || v as usize >= cells.len() / w {
                return h;
            }
            let q = cells[v as usize * w + u as usize];
            if q.kind == 0 { h } else { f32::from(q.height) }
        };
        // The dominant gust crosses the isometric map from west to east.
        let upwind = sample(-3, 3) * 0.62 + sample(-6, 6) * 0.38;
        let facing =
            ((sample(0, -4) + sample(-4, 0) - sample(0, 4) - sample(4, 0)) * 0.095).clamp(-1., 1.);
        let basin = ((sample(0, -3) + sample(-3, 0) + sample(3, 0) + sample(0, 3)) * 0.25 - h)
            .clamp(-3., 3.);
        let shelter = (upwind - h).clamp(-4., 4.);
        let patch = noise(x, y, 16, seed ^ 0x9cdb);
        let hummock = noise(x, y, 8, seed ^ 0x19bd);
        let moisture =
            (0.46 + damp * 0.81 + basin * 0.095 - facing * 0.23 + patch * 0.25).clamp(0., 1.);
        // Warp the longer grove bands without introducing a visible block grid.
        let u = (x + 32).saturating_add_signed((patch * 9.) as i32);
        let v = (y + 32).saturating_add_signed((hummock * 6.) as i32);
        let grove = noise(u, v, 16, seed ^ 0x4f36);
        rank += ecology * (0.33 * grove + 0.17 * (moisture - 0.5) + 0.036 * shelter - 0.012 * h);
        needles = (0.39 + h * 0.085 + grove * 0.29 - 0.48 * moisture - facing * 0.13
            + hummock * 0.14)
            .clamp(0.025, 0.995);
        exposure =
            (0.48 + 0.028 * h - 0.16 * shelter + 0.069 * facing - 0.051 * basin).clamp(0.04, 1.);
    }
    Site {
        rank: (124. + 125. * rank).clamp(1., 255.) as u8,
        needles: (needles * 255.).round() as u8,
        exposure: (exposure * 255.).round() as u8,
    }
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::super::GROUND;
    use super::*;
    #[test]
    fn ridges_favour_pines_and_break_the_wind_in_their_lee() {
        let mut c = vec![
            GroundSample {
                kind: GROUND,
                vegetation: 200,
                ..Default::default()
            };
            17 * 17
        ];
        let center = 8 * 17 + 8;
        let site = |c: &[GroundSample]| classify(c, 17, center, 253, 55, 1.);
        let plain = site(&c);
        c[center].height = 8;
        let ridge = site(&c);
        assert!(ridge.needles > plain.needles && ridge.exposure > plain.exposure);
        c[center].height = 0;
        for k in [3, 6] {
            c[center + 16 * k].height = 7;
        }
        let lee = site(&c);
        assert!(lee.exposure < plain.exposure && lee.rank >= plain.rank);
        assert_eq!(lee.rank, site(&c).rank);
    }
}
