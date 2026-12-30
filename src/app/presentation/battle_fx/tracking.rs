//! Observation is entirely local. A track contains only previously visible
//! samples. Nothing is extrapolated through shroud or across a teleport.
use super::*;
use std::collections::VecDeque;

pub(super) type ObjectKey = (u64, i32, usize);

#[derive(Default)]
pub(super) struct Observations {
    pub active: BTreeSet<ObjectKey>,
    // Only matched visible types are retained, for two-tick locomotion hysteresis.
    movement: BTreeMap<u64, (i32, Point, Option<u64>)>,
}

const MAX_TRACKED: usize = MAX_LIVE * 8;
fn continuous(a: Point, b: Point) -> bool {
    a.iter().zip(b).all(|(&x, y)| x.abs_diff(y) <= 1536)
}

impl BattleFx {
    pub(super) fn observe_objects(&mut self, book: &Book, view: &View<'_>) {
        let sim = view.sim;
        let names = sim.interner();
        let mut watches = BTreeMap::new();
        let mut departures = Vec::new();
        for (index, b) in book.manifest.bindings.iter().enumerate() {
            if b.event != Event::Object {
                continue;
            }
            if let Some(name) = &b.name {
                if let Some(id) = names.get(name) {
                    watches.entry(id).or_insert_with(Vec::new).push((index, b));
                }
            } else if b.when.as_ref().is_some_and(|w| w.departing == Some(true)) {
                departures.push((index, b));
            }
        }
        let now = self.now;
        let mut next = Observations::default();
        let mut entered = Vec::new();
        let mut room = MAX_TRACKED;
        'objects: for (id, entity) in sim.entities().iter_sorted() {
            let matches = watches.get(&entity.type_ref());
            if matches.is_none() && (departures.is_empty() || !entity.fx_departing()) {
                continue;
            }
            if room == 0 {
                self.dropped += 1;
                break;
            }
            let Some(a) = sim.fx_anchor(view.rules, id, view.viewer, view.all) else {
                continue;
            };
            if matches.is_none() && !a.departing {
                continue;
            }
            let Some(kind) = names.object_type(entity.type_ref(), view.rules) else {
                continue;
            };
            let at = a.position;
            let recent =
                self.observations
                    .movement
                    .get(&id)
                    .and_then(|&(generation, prev, last)| {
                        if generation != a.generation || !continuous(prev, at) {
                            None
                        } else if at != prev {
                            Some(now)
                        } else {
                            last
                        }
                    });
            let moving = recent.is_some_and(|t| now.saturating_sub(t) < 2);
            next.movement.insert(id, (a.generation, at, recent));
            let health =
                (entity.health.current() as f32 / kind.strength.max(1) as f32).clamp(0., 1.);
            let pin = Pin {
                xyz: at,
                headings: view.headings(id, at),
                object: Some(Follow {
                    id,
                    generation: a.generation,
                    projectile: false,
                }),
            };
            let others = if a.departing { &departures[..] } else { &[] };
            for &(index, b) in matches.into_iter().flatten().chain(others) {
                if room == 0 {
                    self.dropped += 1;
                    break 'objects;
                }
                room -= 1;
                if b.when
                    .as_ref()
                    .is_some_and(|w| !w.matches(health, moving, a.protected, a.departing))
                {
                    continue;
                }
                let key = (id, a.generation, index);
                next.active.insert(key);
                if !self.observations.active.contains(&key) {
                    entered.push((key, b, pin));
                }
            }
        }
        self.casts.retain_mut(|c| {
            c.object_key.is_none_or(|key| next.active.contains(&key))
                || c.lost(now, &book.manifest.effects[&c.name])
        });
        self.observations = next;
        // Prefer high-priority entrants and stable IDs under load. Limit work
        // before creating any instances, including for malformed busy maps.
        entered.sort_by_key(|(key, b, _)| {
            (
                std::cmp::Reverse(book.manifest.effects[&b.effect].priority),
                *key,
            )
        });
        self.dropped += entered.len().saturating_sub(MAX_LIVE) as u64;
        for (key, b, pin) in entered.into_iter().take(MAX_LIVE) {
            let prior = self.next;
            self.bind(book, b, pin, Some(pin), key.0 as u32 ^ now as u32, None);
            if prior != self.next
                && let Some(c) = self.casts.last_mut()
            {
                c.object_key = Some(key);
            }
        }
    }
}

#[derive(Default, Clone)]
pub(super) struct Trail {
    tick: Option<u64>,
    points: VecDeque<[Point; 2]>,
}

impl Trail {
    pub fn len(&self) -> usize {
        self.points.len()
    }
    pub fn push(&mut self, now: u64, keep: u32, origin: Point, target: Point) {
        // Refreshing a HUD handle during a paused tick replaces the last
        // point. A gap starts a new strand rather than connecting hidden cells.
        if self.tick == Some(now) {
            self.points.pop_back();
        } else if self.tick.is_some_and(|t| now != t.saturating_add(1)) {
            self.points.clear();
        }
        self.tick = Some(now);
        if self
            .points
            .back()
            .is_some_and(|p| !continuous(p[0], origin) || !continuous(p[1], target))
        {
            self.points.clear();
        }
        self.points.push_back([origin, target]);
        while self.points.len() > keep.min(oreo_fx::MAX_HISTORY) as usize + 1 {
            self.points.pop_front();
        }
    }

    pub fn position(&self, ago: f32, follow: bool) -> Option<Point> {
        let side = usize::from(follow);
        let last = self.points.len().checked_sub(1)?;
        if !(0.0..=last as f32).contains(&ago) {
            return None;
        }
        let i = last - ago.floor() as usize;
        let a = self.points[i][side];
        let b = self.points[i.saturating_sub(1)][side];
        Some(std::array::from_fn(|j| {
            a[j] + ((b[j] - a[j]) as f32 * ago.fract()).round() as i32
        }))
    }
}

#[cfg(all(test, tests_app_presentation))]
mod tests {
    use super::*;
    #[test]
    fn battle_fx_track_cuts_during_warp_pause_and_lost_visibility() {
        let mut path = Trail::default();
        path.push(1, 64, [0; 3], [121; 3]);
        path.push(2, 64, [32; 3], [209; 3]);
        path.push(2, 64, [50; 3], [249; 3]);
        assert_eq!(path.len(), 2);
        assert_eq!(path.position(0.5, false), Some([25; 3]));
        assert_eq!(path.position(0.5, true), Some([185; 3]));
        path.push(4, 64, [77; 3], [308; 3]);
        assert!(path.position(1., false).is_none());
        path.push(5, 64, [3400; 3], [308; 3]);
        assert!(path.position(0.5, false).is_none());
        for t in 6..180 {
            path.push(t, 500, [3400; 3], [308; 3]);
        }
        assert_eq!(path.len(), 65);
    }
}
