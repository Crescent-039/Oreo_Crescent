//! A clean page needs neither clocks nor strata. Only when marks with
//! different expiry overlap do we retain the individual contributions.
//! A transient hit must not clear a permanent scar or preserve an expiring one.
use super::damage::{Aging, FOREVER};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct Layer {
    pub ink: [u8; 4],
    pub film: [u8; 4],
    pub until: u32,
}

impl Layer {
    pub fn empty(self) -> bool {
        self.ink == [0; 4] && self.film == [0; 4]
    }

    pub fn timed(self) -> bool {
        (1..FOREVER - 1).contains(&self.until)
    }

    pub fn natural(self, permanent_map: bool) -> bool {
        self.until == FOREVER - 1 || (self.until == 0 && !permanent_map)
    }

    fn tread(self) -> bool {
        self.ink[0] != 0 && self.ink[1..] == [0; 3] && self.film == [0; 4]
    }

    // A rolling axle renews just its track. A replay of a previously mixed
    // layer uses the stored pressure so that cooling never deepens a tread.
    pub fn deposit(&mut self, add: Layer, rolling: bool) {
        let [tread, soot, rim, depth] = add.ink;
        let d = &mut self.ink;
        let old = d[0].saturating_sub(depth);
        d[0] = old.max(tread);
        if rolling {
            d[0] = d[0].saturating_add(((255 - u16::from(old)) * u16::from(tread) / 2048) as u8);
        } else if depth > 0 || rim > 0 {
            let combined = u16::from(depth) * u16::from(d[3]) / 1860;
            d[3] = d[3].max(depth).saturating_add(combined as u8);
            // Excavate the old lip and reject a new lip inside a deeper hole.
            // A single layer has already resolved its own rim.
            if d[2] == 0 && d[3] == depth && combined == 0 {
                d[2] = rim;
            } else {
                d[2] = (u16::from(d[2].max(rim)) * (255 - u16::from(d[3])) / 255) as u8;
            }
        }
        d[1] = d[1].max(soot);
        for (dst, src) in self.film.iter_mut().zip(add.film) {
            *dst = (*dst).max(src);
        }
        self.until = add.until;
    }

    pub fn aged(mut self, f: &Fade) -> Self {
        if self.timed() && self.until <= f.now {
            return Self::default();
        }
        if self.natural(f.permanent_map) {
            for (p, v) in self.ink.iter_mut().zip(f.base) {
                *p = p.saturating_sub(v);
            }
            self.film[0] = self.film[0].saturating_sub(f.base[1]);
            self.film[2] = self.film[2].saturating_sub(f.base[2]);
        }
        self.film[1] = self.film[1].saturating_sub(f.hot);
        self.film[3] = self.film[3].saturating_sub(f.exposed);
        if self.empty() { Self::default() } else { self }
    }
}

pub(super) struct Fade {
    now: u32,
    permanent_map: bool,
    base: [u8; 4],
    hot: u8,
    exposed: u8,
}

impl Fade {
    pub fn between(key: [u32; 2], last: u32, now: u32, wash: u32, permanent_map: bool) -> Self {
        let shift = u64::from(Aging::phase(key));
        let since = |p: u64| {
            ((u64::from(now) + shift) / p)
                .saturating_sub((u64::from(last) + shift) / p)
                .min(256) as u32
        };
        let steps = since(15);
        let cycles = since(45);
        Self {
            now,
            permanent_map,
            base: [15, 3, 3, 2].map(|v| ((v + wash) * cycles).min(255) as u8),
            hot: ((22 + 2 * wash) * steps).min(255) as u8,
            exposed: ((3 + wash) * steps).min(255) as u8,
        }
    }
}

/// Keep the ordinary case allocation-free. The rare pile at one texel has
/// a ceiling even under thousands of unique fuse times. Protect natural and
/// permanent layers, then keep the timed contributions that last longest.
pub(super) const MAX_LAYERS: usize = 12;
pub(super) type Piles = std::collections::BTreeMap<u16, Vec<Layer>>;

fn flatten(layers: &[Layer]) -> Layer {
    let Some((&base, rest)) = layers.split_first() else {
        return Layer::default();
    };
    let mut visible = base;
    for &layer in rest {
        visible.deposit(layer, false);
    }
    if layers.len() > 1 {
        visible.until = 0;
    }
    visible
}

pub(super) fn add(
    piles: &mut Piles,
    index: u16,
    mut old: Layer,
    add: Layer,
    rolling: bool,
) -> Layer {
    let same = |p: &Layer| p.until == add.until || (rolling && p.tread());
    if (old.empty() || same(&old)) && (piles.is_empty() || !piles.contains_key(&index)) {
        old.deposit(add, rolling);
        return old;
    }
    let group = piles.entry(index).or_insert_with(|| {
        // A new pile starts with two different lifetimes. Avoid growing
        // every one-element allocation during an overlapping barrage.
        let mut pair = Vec::with_capacity(2);
        pair.push(old);
        pair
    });
    let mut top = if let Some(i) = group.iter().position(same) {
        group.remove(i)
    } else {
        Layer::default()
    };
    top.deposit(add, rolling);
    if group.len() >= MAX_LAYERS {
        let (i, soon) = group
            .iter()
            .enumerate()
            .filter(|(_, p)| p.timed())
            .min_by_key(|(_, p)| p.until)
            .expect("at most two non-expiring ink types");
        if top.timed() && top.until <= soon.until {
            return flatten(group);
        }
        group.remove(i);
    }
    group.push(top);
    flatten(group)
}

#[derive(Default)]
pub(super) struct Timers {
    pub next: Option<u32>,
    pub heat: bool,
    pub natural: bool,
    pub override_used: bool,
}
impl Timers {
    pub fn include(&mut self, p: Layer, permanent: bool) {
        self.heat |= p.film[1] != 0 || p.film[3] != 0;
        self.natural |= p.natural(permanent) && !p.empty();
        if p.timed() {
            self.next = Some(self.next.map_or(p.until, |t| t.min(p.until)));
        }
    }
    pub fn update(&mut self, piles: &mut Piles, index: u16, old: Layer, f: &Fade) -> Layer {
        if !piles.is_empty()
            && let Some(group) = piles.get_mut(&index)
        {
            group.retain_mut(|layer| {
                *layer = layer.aged(f);
                self.include(*layer, f.permanent_map);
                !layer.empty()
            });
            let left = flatten(group);
            if group.len() <= 1 {
                piles.remove(&index);
            }
            self.override_used |= left.until != 0;
            return left;
        }
        let left = old.aged(f);
        self.include(left, f.permanent_map);
        self.override_used |= left.until != 0;
        left
    }
}
