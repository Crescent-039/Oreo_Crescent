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
mod relief;
pub(super) use relief::Relief;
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
    Wheels(u64, [i32; 2], f32, bool),
    Downwash(u64, [i32; 2], f32, f32),
    Wake(u64, [i32; 2], i32),
    Blast(u64, [i32; 2]),
    Splash(u64, [i32; 3]),
    Fire(u64, [i32; 2]),
}

struct Page {
    data: Box<[u8; BYTES]>,
    changed: bool,
    // Base-plane alpha above the minimum depth in pit_fill. Change the
    // residency flag at transitions only. Never scan quiet pages per draw.
    deep_samples: u16,
}

impl Page {
    fn blank() -> Self {
        Self {
            data: Box::new([0; BYTES]),
            changed: false,
            deep_samples: 0,
        }
    }
    fn write(&mut self, off: usize, rgba: [u8; 4], k: [u32; 2], dirty: &mut Vec<[u32; 2]>) {
        self.deep_samples += u16::from(rgba[3] > 15);
        self.deep_samples -= u16::from(self.data[off + 3] > 15);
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
    // Committed axle positions can arrive before the next draw. Settle
    // due deposits first, so rolling cannot revive an expired tread.
    pub(super) fn advance_tracks(
        &mut self,
        frame: u32,
        style: &Surface,
        air: Option<crate::render::climate::Sample>,
    ) {
        self.retention = style.retention;
        if self.due.first().is_some_and(|(at, _)| *at <= frame) {
            self.decay(
                frame,
                super::weathering_step(style, super::climate(style, frame), air),
            );
        }
        self.begin_axles(frame);
    }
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
        let page = self.pages.entry(key).or_insert_with(Page::blank);
        // Model the same natural-ink schedule as real tracks.
        let clock = self.clocks.entry(key).or_default();
        clock.natural = true;
        clock.schedule(self.frame, key, &mut self.due);
        let offset = (((y % PAGE) * PAGE + x % PAGE) * 4) as usize;
        let mut color = page.rgba(offset);
        for (p, v) in color.iter_mut().zip(ink) {
            *p = (*p).max(v);
        }
        if color != page.rgba(offset) {
            page.write(offset, color, key, &mut self.dirty);
        }
    }

    #[cfg(all(test, tests_render_a_r))]
    pub(super) fn capture(
        &mut self,
        frame: u32,
        style: &Surface,
        wash: u32,
        contacts: impl Iterator<Item = Contact>,
    ) {
        self.capture_live(frame, style, wash, contacts, None, |_| false);
    }

    pub(super) fn capture_live(
        &mut self,
        frame: u32,
        style: &Surface,
        wash: u32,
        contacts: impl Iterator<Item = Contact>,
        terrain: Option<Relief<'_>>,
        alive: impl Fn(u64) -> bool,
    ) {
        self.retention = style.retention;
        self.decay(frame, wash);
        self.frame = frame;
        self.next.clear();
        self.budget = MAX_STAMPS;
        self.begin_axles(frame);
        self.shells.trim(frame);
        for c in contacts.take(MAX_DRAWN) {
            match c {
                Contact::Wheels(id, coord, _, tyre) if style.tracks && !style.keep_ground => {
                    self.axle_profile(id, coord, 1.0, tyre);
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
                        self.queue(Brush::fallback(id, coord, fire), frame);
                    }
                }
                _ => {}
            }
        }
        // Also spread large groups of pure art contacts over draws.
        self.paint_pending(wash, terrain);
        // A camera pan, invisibility or fog can hide a still-running
        // animation. Keep only identities already admitted to this view.
        // Hidden positions, types and commands are never consulted.
        for &id in &self.effects {
            if self.next.len() >= MAX_DRAWN {
                break;
            }
            if !self.next.contains(&id) && alive(id) {
                self.next.insert(id);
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
    fn tile_art_ignores_tracks_but_keeps_impacts_for_scorched_wood() {
        let mut marks = History::new([64, 64]);
        let style = Surface {
            keep_ground: true,
            tracks: true,
            scars: true,
            ..Surface::default()
        };
        for frame in 0..8 {
            let wheel = Contact::Wheels(1, [4000 + 32 * frame as i32, 240], 0., false);
            marks.capture(frame, &style, 0, std::iter::once(wheel));
        }
        assert!(marks.pages.is_empty());
        let blast = Contact::Blast(2, [2048, 2048]);
        marks.capture(8, &style, 0, std::iter::once(blast));
        assert_eq!(marks.counts, [0, 1, 0]);
    }

    #[test]
    fn page_budget_and_viewer_gaps() {
        let mut m = History::new([64, 64]);
        let s = Surface::default();
        let car = |x| Contact::Wheels(1, [x, 240], 0., false);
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
