//! Visual ship trails. Transport an expanding crest from each actual
//! passage, not from the ship's current heading. A turn leaves a curved V.
//! Keep only recent visible observations and reuse the sparse page pool.
use super::{Atlas, BYTES, History, PAGE, Page, RES};
use std::collections::{HashMap, HashSet, VecDeque};

const LIFETIME: u32 = 72;
const MAX_POINTS: usize = 4096;
const MAX_PAGES: usize = 1024;

struct Point {
    pos: [f32; 2],
    normal: [f32; 2],
    strength: f32,
    frame: u32,
    tip: bool,
}

pub(in crate::render::landscape) struct Wakes {
    last: HashMap<u64, [f32; 2]>,
    seen: HashMap<u64, [f32; 2]>,
    points: VecDeque<Point>,
    previous: Option<u32>,
    image: History,
    // Once a stock ring is replaced, keep it hidden to the end of the
    // same animation. Its lifetime can exceed the visible foam's.
    replaced: HashSet<u64>,
}

impl Wakes {
    pub(in crate::render::landscape) fn new(cells: [u32; 2]) -> Self {
        Self {
            last: HashMap::new(),
            seen: HashMap::new(),
            points: VecDeque::new(),
            previous: None,
            image: History::new(cells),
            replaced: HashSet::new(),
        }
    }

    pub(in crate::render::landscape) fn atlas(&mut self, device: &wgpu::Device) -> Atlas {
        let atlas = Atlas::new(device, &mut self.image);
        self.image.limit = self.image.limit.min(MAX_PAGES);
        atlas
    }

    pub(in crate::render::landscape) fn begin(&mut self, frame: u32) {
        if let Some(last) = self.previous {
            if frame < last {
                self.points.clear();
                self.replaced.clear();
            }
            if frame.saturating_sub(last) > 5 || frame < last {
                self.last.clear();
            }
        }
        self.seen.clear();
        while self
            .points
            .front()
            .is_some_and(|p| frame - p.frame >= LIFETIME)
        {
            self.points.pop_front();
        }
    }

    pub(in crate::render::landscape) fn add(&mut self, id: u64, xy: [i32; 2], frame: u32) {
        let pos = xy.map(|v| v as f32 * (RES as f32 / 256.0));
        if self.seen.insert(id, pos).is_some() {
            return;
        }
        let Some(&old) = self.last.get(&id) else {
            return;
        };
        let span = frame.saturating_sub(self.previous.unwrap_or(frame)).max(1) as f32;
        let [dx, dy] = [pos[0] - old[0], pos[1] - old[1]];
        let distance = dx.hypot(dy);
        // A parked unit, a teleport or a reappearance has no swept segment.
        if !(0.04..=10.0).contains(&distance) || distance > 4.5 * span {
            return;
        }
        let samples = (distance / 1.25).ceil() as u32;
        let speed = (distance / span).min(1.35);
        let strength = (speed * 0.90).sqrt().min(1.0);
        for k in 1..=samples {
            if self.points.len() >= MAX_POINTS {
                self.points.pop_front();
            }
            let t = k as f32 / samples as f32;
            self.points.push_back(Point {
                pos: [old[0] + t * dx, old[1] + t * dy],
                normal: [-dy / distance, dx / distance],
                strength,
                frame,
                tip: k == samples,
            });
        }
    }

    // Locomotor rings may become visible after the hull has moved on.
    // Match the full painted propeller corridor, including recent turns.
    // The caller excludes sinking and debris by animation provenance.
    pub(in crate::render::landscape) fn covers(&self, xy: [i32; 2]) -> bool {
        if xy.iter().any(|v| *v < 0) {
            return false;
        }
        let [x, y] = xy.map(|v| v as u32 / (256 / RES));
        let k = [x / PAGE, y / PAGE];
        self.image.pages.get(&k).is_some_and(|page| {
            let offset = ((y % PAGE) * PAGE + x % PAGE) as usize * 4;
            page.data[offset + 2] > 1
        })
    }

    pub(in crate::render::landscape) fn active(&mut self, live: impl Fn(u64) -> bool) -> bool {
        self.replaced.retain(|id| live(*id));
        !self.image.pages.is_empty() || !self.replaced.is_empty()
    }

    pub(in crate::render::landscape) fn replace_ring(&mut self, id: u64, xy: [i32; 2]) -> bool {
        if self.replaced.contains(&id) {
            return true;
        }
        if self.covers(xy) && self.replaced.len() < MAX_POINTS {
            self.replaced.insert(id);
            return true;
        }
        false
    }

    fn rasterize(&mut self, frame: u32) {
        self.previous = Some(frame);
        std::mem::swap(&mut self.last, &mut self.seen);
        for (&key, page) in &mut self.image.pages {
            if !page.changed {
                page.changed = true;
                self.image.dirty.push(key);
            }
            page.data.fill(0);
        }
        for point in self.points.iter().rev() {
            let age = (frame - point.frame) as f32;
            let fade = 1.0 - age / LIFETIME as f32;
            let energy = point.strength * fade * fade;
            if energy < 0.012 {
                continue;
            }
            let half = 3.0 + (0.10 + 0.12 * point.strength) * age;
            let side = |r: f32| {
                [
                    point.pos[0] + point.normal[0] * r,
                    point.pos[1] + point.normal[1] * r,
                ]
            };
            let bow = (1.0 - age / 10.0).max(0.0);
            // A narrow curling bow wave curves ahead of the hull, then
            // splits and joins the spreading side crests. Emit only at
            // the newest sample of each visible ship.
            if age == 0.0 && point.tip {
                let [nx, ny] = point.normal;
                for n in -5..=5 {
                    let a = n as f32 * 0.2;
                    let ahead = 8.1 * (1.0 - a * a);
                    let [x, y] = side(3.82 * a);
                    Self::dot(
                        &mut self.image,
                        [x + ny * ahead, y - nx * ahead],
                        1.58,
                        [energy, 0., 0., 0.],
                    );
                }
            }
            for dir in [-1.0, 1.0] {
                Self::dot(
                    &mut self.image,
                    side(dir * half),
                    2.15 + age * 0.025,
                    [energy, 0., energy * bow, 0.],
                );
                Self::dot(
                    &mut self.image,
                    side(dir * (half - 1.85)),
                    1.81,
                    [0., energy, 0., 0.],
                );
                if age > 6.0 {
                    Self::dot(
                        &mut self.image,
                        side(dir * (half * 0.62)),
                        1.55,
                        [energy * 0.43, 0., 0., 0.],
                    );
                }
            }
            Self::dot(
                &mut self.image,
                point.pos,
                3.4 + 0.028 * age,
                [0., 0., energy * 0.96, bow],
            );
        }
    }

    pub(in crate::render::landscape) fn flush(
        &mut self,
        atlas: &mut Atlas,
        queue: &wgpu::Queue,
        frame: u32,
    ) -> bool {
        self.rasterize(frame);
        atlas.flush(&mut self.image, queue, frame).1
    }

    fn dot(image: &mut History, [x, y]: [f32; 2], r: f32, ink: [f32; 4]) {
        // A brush is smaller than a page. Look up each of the at most
        // four affected tiles once instead of searching the tree per texel.
        let lo = [(x - r) as u32, (y - r) as u32];
        let hi = [
            ((x + r) as u32 + 1).min(image.size[0]),
            ((y + r) as u32 + 1).min(image.size[1]),
        ];
        let inv = 1. / (r * r);
        let gain = ink.map(|v| v * 255.);
        for py in lo[1] / PAGE..hi[1].div_ceil(PAGE) {
            for px in lo[0] / PAGE..hi[0].div_ceil(PAGE) {
                let key = [px, py];
                if image.pages.len() >= image.limit && !image.pages.contains_key(&key) {
                    continue;
                }
                let page = image.pages.entry(key).or_insert_with(|| Page {
                    data: Box::new([0; BYTES]),
                    changed: false,
                });
                if !page.changed {
                    page.changed = true;
                    image.dirty.push(key);
                }
                let left = lo[0].max(px * PAGE);
                let right = hi[0].min((px + 1) * PAGE);
                if right <= left {
                    continue;
                }
                for j in lo[1].max(py * PAGE)..hi[1].min((py + 1) * PAGE) {
                    let dy = j as f32 + 0.5 - y;
                    let start = (((j % PAGE) * PAGE + left % PAGE) * 4) as usize;
                    let end = start + ((right - left) * 4) as usize;
                    for (i, pixel) in page.data[start..end]
                        .as_chunks_mut::<4>()
                        .0
                        .iter_mut()
                        .enumerate()
                    {
                        let dx = (left as usize + i) as f32 + 0.5 - x;
                        let f = 1. - (dx * dx + dy * dy) * inv;
                        if f > 0. {
                            for (c, g) in pixel.iter_mut().zip(gain) {
                                *c = (*c).max((g * f * f) as u8);
                            }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;

    #[test]
    fn page_brush_clips_the_world_and_matches_a_reference_across_four_pages() {
        let mut fast = History::new([8; 2]);
        let mut reference = History::new([8; 2]);
        for pos in [
            [31.9, 31.25],
            [0., 0.],
            [62.3, 63.5],
            [-5., 50.],
            [66.1, 19.],
        ] {
            let ink = [1., 0.4, 0.8, 0.];
            let r = 2.75;
            Wakes::dot(&mut fast, pos, r, ink);
            for j in 0..64 {
                for i in 0..64 {
                    let dx = i as f32 + 0.5 - pos[0];
                    let dy = j as f32 + 0.5 - pos[1];
                    let f = 1. - (dx * dx + dy * dy) * (1. / (r * r));
                    if f > 0. {
                        reference.pixel(i, j, ink.map(|v| (255. * v * f * f) as u8));
                    }
                }
            }
        }
        assert_eq!(fast.dirty.len(), 4);
        for (key, page) in &reference.pages {
            assert!(fast.pages[key].data == page.data);
        }
    }

    #[test]
    fn stock_wake_replacement_stays_on_the_drawn_path() {
        let mut w = Wakes::new([96; 2]);
        let p = 24 * 256;
        w.begin(8);
        w.add(7, [p, p], 8);
        w.rasterize(8);
        assert!(!w.active(|_| true));
        w.begin(9);
        w.add(7, [p + 40, p], 9);
        w.rasterize(9);
        assert!(w.active(|_| true));
        assert!(w.covers([p + 40, p]));
        assert!(!w.covers([p + 40, p + 180]));
        assert!(!w.covers([-1, p]));
        assert!(w.replace_ring(19, [p + 40, p]));
        assert!(!w.replace_ring(20, [p + 40, p + 180]));
        w.begin(19);
        w.rasterize(19);
        assert!(!w.points.is_empty());
        assert!(w.replace_ring(19, [p + 40, p]));
        assert!(w.replace_ring(22, [p + 40, p]));
        w.begin(100);
        w.rasterize(100);
        assert!(w.replace_ring(19, [p + 40, p]));
        assert!(!w.replace_ring(21, [p + 40, p]));
        w.active(|_| false);
        assert!(!w.replace_ring(19, [p + 40, p]));
        w.begin(0);
        w.rasterize(0);
        assert!(!w.covers([p + 40, p]));
    }

    #[test]
    fn a_visible_curve_advects_then_expires_without_bridging_gaps() {
        let mut wakes = Wakes::new([1024; 2]);
        let mut tick = |t, p| {
            wakes.begin(t);
            if let Some(p) = p {
                wakes.add(1, p, t);
            }
            wakes.rasterize(t);
            wakes.points.len()
        };
        let origin = 512 * 256;
        assert_eq!(tick(0, Some([origin, origin])), 0);
        assert_eq!(tick(1, Some([origin, origin])), 0);
        assert_eq!(tick(2, Some([origin + 32, origin])), 1);
        assert_eq!(tick(3, Some([origin + 32, origin + 32])), 2);
        assert_eq!(tick(4, None), 2);
        assert_eq!(tick(5, Some([origin + 64, origin + 32])), 2);
        assert_eq!(tick(6, Some([origin + 1000, origin + 32])), 2);
        assert_eq!(tick(7, Some([origin + 1032, origin + 32])), 3);
        assert_eq!(tick(23, Some([origin + 1064, origin + 32])), 3);
        assert_eq!(tick(79, None), 0);
        assert!(!wakes.covers([origin + 32, origin]));
        assert!(!wakes.image.pages.is_empty());
        assert!(
            wakes
                .image
                .pages
                .values()
                .all(|p| p.data.iter().all(|&v| v == 0))
        );
    }
}
