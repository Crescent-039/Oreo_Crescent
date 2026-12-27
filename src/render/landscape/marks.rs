//! Local, unsaved surface history. Only visible draw records enter this collector.
//! CPU pages are allocated on first contact. Decay is in simulation time.
use std::collections::{BTreeMap, HashMap, HashSet};

use crate::map::landscape::Surface;

pub(super) const RES: u32 = 8;
const PAGE: u32 = 32;
const BYTES: usize = (PAGE * PAGE * 4) as usize;
const MAX_DRAWN: usize = 8192;
const MAX_STAMPS: usize = 8192;

#[derive(Clone, Copy)]
pub(crate) enum Contact {
    Wheels(u64, [i32; 2]),
    Blast(u64, [i32; 2]),
    Fire(u64, [i32; 2]),
}

struct Page {
    data: Box<[u8; BYTES]>,
    changed: bool,
}

#[derive(Default)]
pub(super) struct History {
    size: [u32; 2],
    last_decay: Option<u32>,
    pages: BTreeMap<[u32; 2], Page>,
    // Shadow caches contain only the last *visible* sweep. A teleport,
    // emergence from the fog or re-entry into the view cannot draw a line.
    vehicles: HashMap<u64, [f32; 2]>,
    current: HashMap<u64, [f32; 2]>,
    effects: HashSet<u64>,
    next: HashSet<u64>,
    budget: usize,
    pub(super) counts: [u64; 3],
}

impl History {
    pub(super) fn new(cells: [u32; 2]) -> Self {
        Self {
            size: cells.map(|n| (n * RES).div_ceil(PAGE) * PAGE),
            ..Default::default()
        }
    }

    pub(super) fn extent(&self) -> wgpu::Extent3d {
        wgpu::Extent3d {
            width: self.size[0],
            height: self.size[1],
            depth_or_array_layers: 1,
        }
    }

    fn pixel(&mut self, x: i32, y: i32, ink: [u8; 4]) {
        if x < 0 || y < 0 || x as u32 >= self.size[0] || y as u32 >= self.size[1] || ink == [0; 4] {
            return;
        }
        let (x, y) = (x as u32, y as u32);
        let page = self
            .pages
            .entry([x / PAGE, y / PAGE])
            .or_insert_with(|| Page {
                data: Box::new([0; BYTES]),
                changed: true,
            });
        let offset = (((y % PAGE) * PAGE + x % PAGE) * 4) as usize;
        for (p, v) in page.data[offset..offset + 4].iter_mut().zip(ink) {
            if *p < v {
                *p = v;
                page.changed = true;
            }
        }
    }

    fn blast(&mut self, [x, y]: [f32; 2], fire: bool) {
        if self.budget < 20 {
            return;
        }
        self.budget -= 20;
        let r = if fire { 3.6 } else { 6.4 };
        for j in -8..=8 {
            for i in -8..=8 {
                let (u, v) = (x.floor() as i32 + i, y.floor() as i32 + j);
                let d = ((u as f32 + 0.5 - x).hypot(v as f32 + 0.5 - y)) / r;
                let grit = ((u * 37 ^ v * 17 ^ (u * v)) & 15) as f32 / 15.0;
                let f = d * (0.90 + grit * 0.2);
                let burn = ((1.10 - f) * 260.0).clamp(0.0, 222.0);
                let (rim, pit) = if fire {
                    (0, 0)
                } else {
                    let light = if (j + i) > 0 { 1.0 } else { 0.36 };
                    (
                        ((1.0 - (f - 0.66).abs() * 6.4) * 219.0 * light) as u8,
                        ((0.63 - f) * 640.0) as u8,
                    )
                };
                self.pixel(u, v, [0, burn as u8, rim, pit]);
            }
        }
        self.counts[if fire { 2 } else { 1 }] += 1;
    }

    fn tread(&mut self, a: [f32; 2], b: [f32; 2]) {
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let d = dx.hypot(dy);
        if !(0.025..=10.0).contains(&d) {
            return;
        }
        let steps = (d * 1.4).ceil() as usize;
        if self.budget < steps {
            return;
        }
        self.budget -= steps;
        for k in 0..=steps {
            let t = k as f32 / steps as f32;
            for side in [-1.6, 1.6] {
                let x = a[0] + t * dx - dy * side / d - 0.5;
                let y = a[1] + t * dy + dx * side / d - 0.5;
                let (u, v) = (x.floor() as i32, y.floor() as i32);
                for i in u..=u + 1 {
                    for j in v..=v + 1 {
                        let q = (x - i as f32).hypot(y - j as f32);
                        self.pixel(i, j, [((1.04 - q) * 250.0) as u8, 0, 0, 0]);
                    }
                }
            }
        }
        self.counts[0] += 1;
    }

    fn decay(&mut self, frame: u32, wash: u32) {
        let then = *self.last_decay.get_or_insert(frame);
        let steps = frame.saturating_sub(then) / 45;
        if steps == 0 {
            return;
        }
        self.last_decay = Some(then + steps * 45);
        let fading = [15, 3, 3, 2].map(|v| ((v + wash) * steps.min(256)).min(255) as u8);
        for page in self.pages.values_mut() {
            for rgba in page.data.chunks_exact_mut(4) {
                for (v, f) in rgba.iter_mut().zip(fading) {
                    *v = v.saturating_sub(f);
                }
            }
            page.changed = true;
        }
    }

    pub(super) fn capture(
        &mut self,
        frame: u32,
        style: &Surface,
        wash: u32,
        contacts: impl Iterator<Item = Contact>,
    ) {
        self.decay(frame, wash);
        self.current.clear();
        self.next.clear();
        self.budget = MAX_STAMPS;
        let at = |coord: [i32; 2]| coord.map(|v| v as f32 * (RES as f32 / 256.0));
        for c in contacts.take(MAX_DRAWN) {
            match c {
                Contact::Wheels(id, coord) if style.tracks => {
                    let b = at(coord);
                    if self.current.insert(id, b).is_none()
                        && let Some(&a) = self.vehicles.get(&id)
                    {
                        self.tread(a, b);
                    }
                }
                Contact::Blast(id, coord) | Contact::Fire(id, coord) if style.scars => {
                    let fire = matches!(c, Contact::Fire(..));
                    if self.next.insert(id)
                        && (!self.effects.contains(&id) || (fire && frame % 45 == 0))
                    {
                        self.blast(at(coord), fire);
                    }
                }
                _ => {}
            }
        }
        std::mem::swap(&mut self.vehicles, &mut self.current);
        std::mem::swap(&mut self.effects, &mut self.next);
    }

    pub(super) fn flush(&mut self, queue: &wgpu::Queue, tex: &wgpu::Texture) -> u32 {
        let mut count = 0;
        self.pages.retain(|&[x, y], p| {
            if !p.changed {
                return true;
            }
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: tex,
                    mip_level: 0,
                    origin: wgpu::Origin3d {
                        x: x * PAGE,
                        y: y * PAGE,
                        z: 0,
                    },
                    aspect: wgpu::TextureAspect::All,
                },
                p.data.as_slice(),
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(PAGE * 4),
                    rows_per_image: None,
                },
                wgpu::Extent3d {
                    width: PAGE,
                    height: PAGE,
                    depth_or_array_layers: 1,
                },
            );
            p.changed = false;
            count += 1;
            p.data.iter().any(|v| *v != 0)
        });
        count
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
