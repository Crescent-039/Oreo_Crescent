//! Broken timber shares the existing plant atlas. The green attribute
//! (leaf cohort) has no meaning for bark. Its upper and lower halves give
//! 32 pairs of light and coverage masks without another texture or sampler.
use super::{AREA, BranchPoint, PLANE, SIDE, SIZE, Seedling};

type Pt = BranchPoint;

fn wood(v: &mut Seedling, a: Pt, b: Pt, from: f32, to: f32, tone: f32) {
    v.limb(a, b, from, to, false, [tone, 0., 0.]);
}

/// The exposed end is uneven. Teeth at the split follow the grain.
fn splinter(v: &mut Seedling, cut: Pt, r: f32, sign: f32) {
    let flank = cut.0 - 0.67 * r;
    let h = cut.2 + 0.42 * r * sign;
    let rim = BranchPoint(flank, 0.4, h);
    let end = BranchPoint(cut.0 + 0.76 * r, 0.5, h - sign);
    wood(v, rim, end, 0.33 * r, 0.27 * r, 1.35);
    for i in 0..3 {
        let x = flank + r * 0.61 * i as f32;
        let tooth = BranchPoint(
            x + v.random.range(-1.6, 1.6),
            1.,
            h + sign * v.random.range(1.1, 4.8),
        );
        let shade = if i == 1 { 0.55 } else { 1.15 };
        wood(v, BranchPoint(x, 0.9, h), tooth, r * 0.28, 0.27, shade);
    }
}

fn branch(v: &mut Seedling, root: Pt, side: f32, pine: bool) {
    let reach = v.random.range(11., if pine { 23. } else { 29. });
    let length = v.random.range(if pine { -9. } else { 0. }, 17.);
    let fork = BranchPoint(root.0 + side * reach * 0.53, -0.9, root.2 + length * 0.32);
    let tip = BranchPoint(root.0 + side * reach, -1., root.2 + length);
    let r = v.random.range(1.2, 2.2);
    wood(v, root, fork, r, r * 0.78, 0.48);
    wood(v, fork, tip, r * 0.83, 0.4, 0.57);
    if v.random.sample() < 0.7 {
        let twig = BranchPoint(
            fork.0 + side * v.random.range(1., 8.),
            -0.4,
            fork.2 + v.random.range(7., 18.),
        );
        wood(v, fork, twig, r * 0.67, 0.42, 0.41);
    }
}

/// Work in trunk space. The vertex shader sets the final orientation and
/// keeps the first break at the tree's original root.
fn timber(index: usize) -> Seedling {
    let mut v = Seedling::new(239 + index as u32);
    let pine = index >= 16;
    let top = if pine {
        v.random.range(108., 119.)
    } else {
        v.random.range(93., 108.)
    };
    let first = top * v.random.range(0.19, 0.33);
    let second = top * v.random.range(0.60, 0.71);
    let sign = if v.random.sample() < 0.5 { -1. } else { 1. };
    let sections = [
        (0., first, 0., 4.9),
        (first + 13., second, sign * v.random.range(4., 13.), 4.1),
        (second + 11., top, -sign * v.random.range(3., 16.), 2.5),
    ];
    for (j, (start, stop, x, r)) in sections.into_iter().enumerate() {
        let base = BranchPoint(x, 0., start);
        let tip = BranchPoint(x + v.random.range(-1., 1.) * (3. + 4. * j as f32), 0., stop);
        let mid = BranchPoint(
            (base.0 + tip.0) * 0.5 + v.random.range(-2., 2.),
            0.,
            (start + stop) * 0.5,
        );
        let side = if j == 1 { sign } else { -sign };
        branch(&mut v, mid, side, pine);
        if j > 0 {
            branch(&mut v, tip, -side, pine);
        }
        if j == 2 || (j == 1 && pine) {
            branch(&mut v, base, -side, pine);
        }
        let cut_radius = r * if j == 2 { 0.38 } else { 0.76 };
        wood(&mut v, base, mid, r, r * 0.87, 0.54);
        wood(&mut v, mid, tip, r * 0.91, cut_radius, 0.61);
        if j > 0 {
            splinter(&mut v, base, r, -1.);
        }
        if j < 2 {
            splinter(&mut v, tip, cut_radius, 1.);
        }
    }
    // Detached knots and snapped twigs travel farther than the heavy wood.
    for k in 0..7 {
        let side = if k % 2 == 0 { 1. } else { -1. };
        let a = BranchPoint(
            side * v.random.range(16., 41.),
            -1.,
            v.random.range(9., top - 7.),
        );
        let b = BranchPoint(
            a.0 + v.random.range(-9., 9.),
            0.,
            a.2 + v.random.range(3., 14.),
        );
        let r = v.random.range(0.86, 1.75);
        let tone = if k % 3 == 0 { 1.08 } else { 0.48 };
        wood(&mut v, a, b, r, 0.45, tone);
    }
    v
}

pub(super) fn pack(bark: &mut [u8]) {
    debug_assert_eq!(bark.len(), PLANE * 4);
    for tile in 0..32 {
        let v = timber(tile);
        let start = tile / 8 * SIDE * SIZE as usize + tile % 8 * SIDE;
        for (i, p) in v.pixels[..AREA].iter().enumerate() {
            let at = start + (i / SIDE) * SIZE as usize + i % SIDE;
            bark[4 * at + 1] = p[0];
            bark[4 * (at + PLANE / 2) + 1] = p[3];
        }
    }
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;

    #[test]
    fn fragments_are_leafless_nonempty_and_preserve_the_standing_bark() {
        let mut atlas = vec![17; PLANE * 4];
        pack(&mut atlas);
        assert!(atlas.chunks_exact(4).all(|p| [p[0], p[2], p[3]] == [17; 3]));
        for tile in 0..32 {
            let v = timber(tile);
            assert!(v.pixels[AREA..].iter().all(|p| p[3] == 0));
            assert!(v.pixels[..AREA].iter().filter(|p| p[3] > 96).count() > 400);
            assert!(v.pixels[..AREA].iter().any(|p| p[0] > 225));
            assert!(v.pixels[119 * SIDE + 64][3] > 150);
            let start = tile / 8 * SIDE * SIZE as usize + tile % 8 * SIDE;
            for (i, p) in v.pixels[..AREA].iter().enumerate() {
                let at = start + i / SIDE * SIZE as usize + i % SIDE;
                assert_eq!(atlas[4 * at + 1], p[0]);
                assert_eq!(atlas[4 * (at + PLANE / 2) + 1], p[3]);
                assert!(p[0] <= p[3]);
            }
        }
    }
}
