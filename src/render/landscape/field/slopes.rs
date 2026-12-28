//! Anti-alias triangle pairs *before* foreshortening. Downhill/uphill
//! TMPs can alternate each half level. Their centre heights are correct,
//! but point sampling their curvature aliases into a checkerboard.
//! Filter only the three signed channels, never gameplay IDs or banks.
pub(super) fn antialias(surface: &mut [u8], shape: &mut [u8], width: usize) {
    let count = surface.len() / 4;
    if width == 0 || count == 0 {
        return;
    }
    let rows = count / width;
    // Reuse one scratch row/column so there is no new full-size texture.
    let mut line = vec![[0u8; 3]; width.max(rows)];
    for (step, len, lines, delta) in [(1, width, rows, width), (width, rows, width, 1)] {
        for k in 0..lines {
            let start = k * delta;
            for (j, slot) in line[..len].iter_mut().enumerate() {
                let i = (start + j * step) * 4;
                *slot = [surface[i + 1], shape[i], shape[i + 3]];
            }
            for j in 0..len {
                let i = (start + j * step) * 4;
                let prev = line[j.saturating_sub(1)];
                let next = line[(j + 1).min(len - 1)];
                let filter = |slot: usize| {
                    let sum = u16::from(prev[slot])
                        + 2 * u16::from(line[j][slot])
                        + u16::from(next[slot]);
                    ((sum + 2) >> 2) as u8
                };
                surface[i + 1] = filter(0);
                shape[i] = filter(1);
                // The second derivative amplifies alternating triangle
                // pairs. A wider binomial here suppresses diagonal ribs
                // while leaving the first derivatives of a short rise sharp.
                // Mirror the two border taps so a tilted plane does not
                // pick up a bright outline one cell inside the map.
                let bend = |n: usize| {
                    let k = n.abs_diff(2);
                    let hi = len - 1;
                    u16::from(line[hi.saturating_sub(hi.abs_diff(k))][2])
                };
                let sum =
                    bend(j) + 4 * bend(j + 1) + 6 * bend(j + 2) + 4 * bend(j + 3) + bend(j + 4);
                shape[i + 3] = ((sum + 8) >> 4) as u8;
            }
        }
    }
}

#[cfg(all(test, tests_render_a_r))]
#[test]
fn tilted_plane_does_not_repeat_a_crest_at_each_cell() {
    let mut surface = vec![31u8; 4 * 8 * 7];
    let mut shape = vec![93u8; surface.len()];
    for i in 0..56 {
        let high = (i + i / 8) % 2 == 0;
        surface[4 * i + 1] = if high { 176 } else { 144 };
        shape[4 * i] = if high { 111 } else { 145 };
        shape[4 * i + 3] = if high { 200 } else { 56 };
    }
    antialias(&mut surface, &mut shape, 8);
    for y in 1..6 {
        for x in 1..7 {
            let i = 4 * (8 * y + x);
            assert_eq!(&surface[i..i + 4], &[31, 160, 31, 31]);
            assert_eq!(&shape[i..i + 4], &[128, 93, 93, 128]);
        }
    }
}

#[cfg(all(test, tests_render_a_r))]
#[test]
fn narrow_contours_keep_their_grade_without_a_double_edge() {
    for height in [1, 2, 9] {
        let mut surface = vec![128; 4 * height * 9];
        let mut shape = surface.clone();
        for y in 0..height {
            let mid = (y * 9 + 4) * 4;
            shape[mid + 3] = 224;
            surface[mid + 1] = 224;
        }
        antialias(&mut surface, &mut shape, 9);
        for y in 0..height {
            let line =
                |v: &[u8], k: usize| (0..9).map(|i| v[(9 * y + i) * 4 + k]).collect::<Vec<_>>();
            assert_eq!(
                line(&surface, 1),
                [128, 128, 128, 152, 176, 152, 128, 128, 128]
            );
            assert_eq!(
                line(&shape, 3),
                [128, 128, 134, 152, 164, 152, 134, 128, 128]
            );
        }
    }
}
