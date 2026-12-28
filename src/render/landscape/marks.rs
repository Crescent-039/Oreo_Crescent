//! Viewer-local ink. Committed hit facts and admitted art share sparse world pages.
//! CPU pages are allocated on first contact. Decay is in simulation time.
use std::collections::{BTreeMap, HashMap, HashSet};

use crate::map::landscape::Surface;

pub(super) const RES: u32 = 8;
// Four map cells per page. The shader uses the same 32-pixel address split.
pub(super) const PAGE: u32 = 32;
mod atlas;
mod damage;
mod footprints;
mod revision;
mod strata;
use damage::{Aging, Shells};
pub(crate) use damage::{Brush, ImpactStyle};
pub(super) use revision::Revisions;
mod wakes;
pub(super) use atlas::Atlas;
pub(super) use wakes::Wakes;
const BYTES: usize = (PAGE * PAGE * 4) as usize;
const MAX_DRAWN: usize = 8192;
const MAX_STAMPS: usize = 8192;

#[derive(Clone, Copy)]
pub(crate) enum Contact {
    Wheels(u64, [i32; 2]),
    Wake(u64, [i32; 2], i32),
    Blast(u64, [i32; 2]),
    Splash(u64, [i32; 3]),
    Fire(u64, [i32; 2]),
}

struct Page {
    data: Box<[u8; BYTES]>,
    changed: bool,
}

impl Page {
    fn blank() -> Self {
        Self {
            data: Box::new([0; BYTES]),
            changed: false,
        }
    }
    fn write(&mut self, off: usize, rgba: [u8; 4], k: [u32; 2], dirty: &mut Vec<[u32; 2]>) {
        self.data[off..off + 4].copy_from_slice(&rgba);
        if !self.changed {
            self.changed = true;
            dirty.push(k);
        }
    }
    fn rgba(&self, off: usize) -> [u8; 4] {
        self.data[off..off + 4].try_into().unwrap()
    }
}

#[derive(Default)]
pub(super) struct History {
    size: [u32; 2],
    due: std::collections::BTreeSet<(u32, [u32; 2])>,
    frame: u32,
    retention: i32,
    // Only damaged pages need these. Water and bare tire tracks share the
    // smaller base atlas. Debris has independent allocations and dirty runs.
    finish: BTreeMap<[u32; 2], Page>,
    film_dirty: Vec<[u32; 2]>,
    clocks: BTreeMap<[u32; 2], Aging>,
    shells: Shells,
    last_axles: Option<u32>,
    pages: BTreeMap<[u32; 2], Page>,
    dirty: Vec<[u32; 2]>,
    limit: usize,
    // Shadow caches contain only the last *visible* sweep. A teleport,
    // emergence from the fog or re-entry into the view cannot draw a line.
    vehicles: HashMap<u64, ([f32; 2], [f32; 2])>,
    current: HashMap<u64, ([f32; 2], [f32; 2])>,
    effects: HashSet<u64>,
    masked: HashSet<u64>,
    next: HashSet<u64>,
    budget: usize,
    pub(super) counts: [u64; 3],
}

impl History {
    pub(super) fn page_count(&self) -> usize {
        self.pages.len()
    }

    pub(super) fn new(cells: [u32; 2]) -> Self {
        Self {
            limit: usize::MAX,
            size: cells.map(|n| (n * RES).div_ceil(PAGE) * PAGE),
            ..Default::default()
        }
    }

    #[cfg(all(test, tests_render_a_r))]
    fn pixel(&mut self, x: i32, y: i32, ink: [u8; 4]) {
        if x < 0 || y < 0 || x as u32 >= self.size[0] || y as u32 >= self.size[1] || ink == [0; 4] {
            return;
        }
        let (x, y) = (x as u32, y as u32);
        let key = [x / PAGE, y / PAGE];
        if self.pages.len() >= self.limit && !self.pages.contains_key(&key) {
            return;
        }
        let page = self.pages.entry(key).or_insert_with(|| Page {
            data: Box::new([0; BYTES]),
            changed: false,
        });
        // Model the same natural-ink schedule as real tracks.
        let clock = self.clocks.entry(key).or_default();
        clock.natural = true;
        clock.schedule(self.frame, key, &mut self.due);
        let offset = (((y % PAGE) * PAGE + x % PAGE) * 4) as usize;
        for (p, v) in page.data[offset..offset + 4].iter_mut().zip(ink) {
            if *p < v {
                *p = v;
                if !page.changed {
                    page.changed = true;
                    self.dirty.push(key);
                }
            }
        }
    }

    pub(super) fn capture(
        &mut self,
        frame: u32,
        style: &Surface,
        wash: u32,
        contacts: impl Iterator<Item = Contact>,
    ) {
        self.retention = style.retention;
        self.decay(frame, wash);
        self.frame = frame;
        self.next.clear();
        self.budget = MAX_STAMPS;
        self.begin_axles(frame);
        self.shells.trim(frame);
        self.paint_pending(wash);
        for c in contacts.take(MAX_DRAWN) {
            match c {
                Contact::Wheels(id, coord) if style.tracks => {
                    self.axle(id, coord, 1.0);
                }
                Contact::Blast(id, coord) | Contact::Fire(id, coord) if style.scars => {
                    let fire = matches!(c, Contact::Fire(..));
                    if !self.next.insert(id) {
                        continue;
                    }
                    if self.masked.contains(&id) || self.covered_by_shot(coord) {
                        // A matching flame can outlive the spatial grace period.
                        self.masked.insert(id);
                    } else if !self.effects.contains(&id) || (fire && frame % 45 == 0) {
                        self.stamp(Brush::fallback(id, coord, fire), frame, wash);
                    }
                }
                _ => {}
            }
        }
        self.masked.retain(|id| self.next.contains(id));
        std::mem::swap(&mut self.effects, &mut self.next);
    }
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;
    #[test]
    fn page_budget_and_viewer_gaps() {
        let mut m = History::new([64, 64]);
        let s = Surface::default();
        let car = |x| Contact::Wheels(1, [x, 240]);
        m.capture(1, &s, 0, [car(640)].into_iter());
        m.capture(2, &s, 0, std::iter::empty());
        m.capture(3, &s, 0, [car(700)].into_iter());
        m.capture(4, &s, 0, [car(4000)].into_iter());
        assert!(m.pages.is_empty());
        m.capture(5, &s, 0, [car(4032)].into_iter());
        assert_eq!(m.counts, [1, 0, 0]);
        assert!(!m.pages.is_empty() && m.pages.len() <= 4);
        let blast = Contact::Blast(9, [2048, 2048]);
        m.capture(6, &s, 0, [blast, blast].into_iter());
        m.capture(7, &s, 0, [blast].into_iter());
        assert_eq!(m.counts, [1, 1, 0]);
        m.capture(12000, &s, 6, std::iter::empty());
        assert!(m.pages.values().all(|p| p.data.iter().all(|v| *v == 0)));
    }
}
