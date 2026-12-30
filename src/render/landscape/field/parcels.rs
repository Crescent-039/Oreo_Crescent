//! Flat green LAT can also occur naturally. Accept only a compact, nearly
//! rectangular plot, never an arbitrary part of a meadow on a slope.
//! The same scratch queue is reused for each 4-connected component.
use super::GroundSample;

pub(super) const CANDIDATE: u8 = 1;
const ACROSS_X: u8 = 218;
const ACROSS_Y: u8 = 255;

pub(super) fn prepare(cells: &mut [GroundSample], width: usize) -> usize {
    if width == 0 {
        return 0;
    }
    let mut queue = Vec::<usize>::new();
    let mut occupied = 0;
    for i in 0..cells.len() {
        if cells[i].parcel != CANDIDATE {
            continue;
        }
        let h = cells[i].height;
        let (mut l, mut t) = (i % width, i / width);
        let (mut r, mut b) = (l, t);
        cells[i].parcel = 0;
        queue.clear();
        queue.push(i);
        let mut cursor = 0;
        while cursor < queue.len() {
            let pos = queue[cursor];
            cursor += 1;
            let (x, y) = (pos % width, pos / width);
            l = l.min(x);
            t = t.min(y);
            r = r.max(x);
            b = b.max(y);
            for next in [
                pos.wrapping_sub(1),
                pos + 1,
                pos.wrapping_sub(width),
                pos + width,
            ] {
                let Some(c) = cells.get_mut(next) else {
                    continue;
                };
                if c.parcel == CANDIDATE
                    && c.height == h
                    && (next % width).abs_diff(x) + (next / width).abs_diff(y) == 1
                {
                    c.parcel = 0;
                    queue.push(next);
                }
            }
        }
        let (w, d) = (r - l + 1, b - t + 1);
        if w.min(d) < 5 || queue.len() * 100 < w * d * 93 {
            continue;
        }
        let code = if w > d { ACROSS_X } else { ACROSS_Y };
        for &i in &queue {
            cells[i].parcel = code;
            cells[i].blocked = true;
        }
        occupied += queue.len();
        log::debug!("Landscape parcel: {l},{t} {w}x{d} {}", queue.len());
    }
    occupied
}

#[cfg(all(test, tests_render_a_r))]
#[test]
fn parcels_do_not_join_across_levels_or_claim_wild_green_blends() {
    let mut cells = vec![GroundSample::default(); 48 * 18];
    for (x, y, w, h) in [
        (0, 0, 8, 7),
        (8, 0, 5, 9),
        (15, 2, 6, 4),
        (28, 2, 8, 8),
        (38, 1, 10, 8),
    ] {
        for v in y..y + h {
            for u in x..x + w {
                cells[v * 48 + u].parcel = CANDIDATE;
            }
        }
    }
    for i in 0..9 {
        for j in 8..13 {
            cells[48 * i + j].height = 1;
        }
    }
    for y in 2..6 {
        for x in 28..32 {
            cells[48 * y + x].parcel = 0;
        }
    }
    assert_eq!(prepare(&mut cells, 48), 56 + 45 + 80);
    assert_eq!(cells[0].parcel, ACROSS_X);
    assert_eq!(cells[8].parcel, ACROSS_Y);
    assert_eq!(cells[2 * 48 + 16].parcel, 0);
    assert_eq!(cells[8 * 48 + 33].parcel, 0);
    assert_eq!(cells[48 + 47].parcel, ACROSS_X);
    assert!(cells[0].blocked && !cells[8 * 48 + 33].blocked);
}
