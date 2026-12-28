//! Presentation-only history. Never serialize device resources or viewport
//! caches. Pages are deterministic, bounded and compressed independently.
use super::{Aging, Brush, History, Layer, MAX_PENDING, PAGE, PIXELS, Page, Timers};
use crate::render::landscape::interactions::InitialDecals;
use crate::sim::smudge_grid::SmudgeCell;
use crate::util::lcw;
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD_NO_PAD as BASE64};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Serialize, Deserialize)]
struct Saved {
    v: u8,
    size: [u32; 2],
    frame: u32,
    pages: Vec<Record>,
    pending: Vec<(Brush, u32)>,
    noted: Vec<([i32; 2], u32)>,
    animations: Vec<(u64, bool)>,
    decals: Vec<([u16; 2], SmudgeCell)>,
}
#[derive(Serialize, Deserialize)]
struct Record {
    key: [u32; 2],
    ink: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    extra: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    expires: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    mixed: Vec<(u16, Vec<Layer>)>,
    last: Option<u32>,
}

fn encode(data: &[u8]) -> String {
    BASE64.encode(lcw::compress_chunks(data, 4096))
}
fn decode(text: &str) -> Result<Box<[u8; PIXELS * 4]>> {
    ensure!(text.len() < 8192, "oversized surface page");
    let bytes = BASE64.decode(text)?;
    let decoded = lcw::decompress_chunks(&bytes, PIXELS * 4)?;
    decoded
        .into_boxed_slice()
        .try_into()
        .map_err(|_| anyhow::anyhow!("bad surface page"))
}

fn picture(p: &str) -> Result<Page> {
    let data = decode(p)?;
    let deep_samples = data.chunks_exact(4).filter(|v| v[3] > 15).count() as u16;
    Ok(Page {
        data,
        deep_samples,
        changed: true,
    })
}

impl History {
    pub(in crate::render::landscape) fn archive(&self, decals: &InitialDecals) -> Option<String> {
        let mut animations: Vec<_> = self
            .effects
            .iter()
            .map(|&id| (id, self.masked.contains(&id)))
            .collect();
        animations.sort_unstable();
        let decals = decals
            .get()
            .into_iter()
            .flat_map(|d| d.iter())
            .map(|(k, v)| (*k, *v))
            .collect();
        let pages = self
            .pages
            .iter()
            .filter_map(|(&key, page)| {
                let film = self.finish.get(&key);
                if film.is_none() && page.data.iter().all(|&v| v == 0) {
                    return None;
                }
                let clock = self.clocks.get(&key);
                let expires = clock.and_then(|a| a.deadlines.as_ref()).map(|d| {
                    let mut bytes = Vec::with_capacity(PIXELS * 4);
                    for value in d.iter() {
                        bytes.extend_from_slice(&value.to_le_bytes());
                    }
                    encode(&bytes)
                });
                Some(Record {
                    key,
                    ink: encode(page.data.as_slice()),
                    extra: film.map(|q| encode(q.data.as_slice())),
                    expires,
                    last: clock.and_then(|c| c.last),
                    mixed: clock
                        .map(|a| {
                            a.piles
                                .iter()
                                .map(|(&idx, group)| (idx, group.clone()))
                                .collect()
                        })
                        .unwrap_or_default(),
                })
            })
            .collect();
        let mut noted: Vec<_> = self.shells.latest.iter().map(|(k, v)| (*k, *v)).collect();
        noted.sort_unstable_by_key(|&(p, f)| (f, p));
        let state = Saved {
            v: 1,
            size: self.size,
            frame: self.frame,
            pages,
            pending: self.shells.pending.iter().copied().collect(),
            noted,
            animations,
            decals,
        };
        serde_json::to_string(&state)
            .map_err(|e| log::warn!("Surface snapshot skipped: {e}"))
            .ok()
    }

    /// Restore transactionally. Start with a clean set of upload flags even
    /// if the old GPU had already seen all pages before the reset.
    pub(in crate::render::landscape) fn recover(
        &mut self,
        data: &str,
        cells: [u32; 2],
        decals: &InitialDecals,
    ) -> Result<()> {
        let src: Saved = serde_json::from_str(data)?;
        ensure!(
            src.v == 1 && src.size == self.size,
            "wrong surface version or size"
        );
        let mut h = Self::new(cells);
        h.limit = self.limit;
        h.frame = src.frame;
        h.retention = self.retention;
        let [w, b] = h.size.map(|n| n / PAGE);
        ensure!(
            src.pages.len() <= h.limit.min((w * b) as usize),
            "too many restored surface pages"
        );
        ensure!(
            src.noted.len() <= MAX_PENDING
                && src.pending.len() <= MAX_PENDING
                && src.animations.len() <= MAX_PENDING,
            "too many transient surface records"
        );
        for r in src.pages {
            let key = r.key;
            ensure!(
                key[0] < w && key[1] < b && !h.pages.contains_key(&key),
                "invalid surface key"
            );
            let page = picture(&r.ink)?;
            let extra = r.extra.as_deref().map(picture).transpose()?;
            let mut age = Aging {
                last: r.last.map(|t| t.min(h.frame)),
                ..Default::default()
            };
            if let Some(text) = r.expires {
                let bytes = decode(&text)?;
                let mut deadlines = Box::new([0u32; PIXELS]);
                for (slot, a) in deadlines.iter_mut().zip(bytes.chunks_exact(4)) {
                    *slot = u32::from_le_bytes(a.try_into().unwrap());
                }
                age.deadlines = Some(deadlines);
            }
            for (id, stack) in r.mixed {
                ensure!(
                    usize::from(id) < PIXELS
                        && (2..=super::strata::MAX_LAYERS).contains(&stack.len())
                        && !age.piles.contains_key(&id)
                        && stack.iter().all(|v| !v.empty())
                        && stack.iter().filter(|v| !v.timed()).count() <= 2,
                    "invalid surface overlap"
                );
                age.piles.insert(id, stack);
            }
            let mut timers = Timers::default();
            for i in 0..PIXELS {
                if let Some(stack) = age.piles.get(&(i as u16)) {
                    for layer in stack {
                        timers.include(*layer, h.retention < 0);
                    }
                } else {
                    let layer = Layer {
                        ink: page.rgba(i * 4),
                        film: extra.as_ref().map_or([0; 4], |e| e.rgba(i * 4)),
                        until: age.deadlines.as_ref().map_or(0, |d| d[i]),
                    };
                    if !layer.empty() {
                        timers.include(layer, h.retention < 0);
                    }
                }
            }
            age.thermal = timers.heat;
            age.natural = timers.natural;
            age.next = timers.next;
            age.schedule(h.frame, key, &mut h.due);
            if age.scheduled.is_some() || age.deadlines.is_some() || !age.piles.is_empty() {
                h.clocks.insert(key, age);
            }
            h.dirty.push(key);
            h.pages.insert(key, page);
            if let Some(film) = extra {
                h.finish.insert(key, film);
                h.film_dirty.push(key);
            }
        }
        let fits = |p: [i32; 2], unit: u32| {
            p.into_iter()
                .zip(cells)
                .all(|(c, n)| c >= 0 && (c as u32) < n * unit)
        };
        ensure!(
            src.decals.len() <= cells[0] as usize * cells[1] as usize,
            "too many authored surface decals"
        );
        for (brush, born) in src.pending {
            let t = brush.style;
            ensure!(
                fits(brush.xy, 256)
                    && (0.05..=8.).contains(&t.radius)
                    && t.lifetime.is_none_or(|v| (-1..=216000).contains(&v))
                    && [t.depth, t.rim, t.soot, t.force, t.debris, t.heat, t.glaze]
                        .iter()
                        .all(|v| (0.0..=1.).contains(v)),
                "invalid pending surface mark"
            );
            h.queue(brush, born);
        }
        for (k, f) in src.noted {
            ensure!(fits(k, 2), "invalid remembered surface cell");
            h.shells.latest.insert(k, f);
            h.shells.expiry.push_back((k, f));
        }
        for (id, masked) in src.animations {
            h.effects.insert(id);
            if masked {
                h.masked.insert(id);
            }
        }
        let mut art = BTreeMap::new();
        for (k, v) in src.decals {
            ensure!(fits(k.map(i32::from), 1), "invalid authored decal");
            ensure!(
                art.insert(k, v).is_none(),
                "duplicate authored surface decal"
            );
        }
        decals
            .set(art)
            .ok()
            .context("authored surface already initialized")?;
        *self = h;
        Ok(())
    }
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::super::ImpactStyle;
    use super::*;
    use crate::map::landscape::Surface;
    use crate::rules::terrain_impact::{ImpactKind, TerrainImpact};

    fn shell(kind: ImpactKind, ttl: i32) -> Brush {
        Brush {
            id: 441,
            xy: [3984, 4200],
            style: ImpactStyle::for_weapon(
                kind,
                160,
                0.6,
                TerrainImpact {
                    lifetime: Some(ttl),
                    ..Default::default()
                },
            )
            .unwrap(),
        }
    }

    #[test]
    fn restored_surface_keeps_deadlines_pending_work_and_authored_decals() {
        let size = [64; 2];
        let art = InitialDecals::from(BTreeMap::from([(
            [11, 17],
            SmudgeCell {
                type_id: Some(3),
                frame_offset: 1,
            },
        )]));
        let mut a = History::new(size);
        let surface = Surface::default();
        a.note_shot([4096, 4096], 15);
        a.queue(shell(ImpactKind::Artillery, -1), 15);
        a.queue(shell(ImpactKind::Bomb, 90), 16);
        a.capture(
            20,
            &surface,
            3,
            std::iter::once(super::super::super::Contact::Fire(7, [4096, 4096])),
        );
        a.queue(shell(ImpactKind::Laser, 60), 21);
        let text = a.archive(&art).unwrap();
        let mut b = History::new(size);
        let loaded = InitialDecals::new();
        b.recover(&text, size, &loaded).unwrap();
        assert_eq!(b.pages.len(), b.dirty.len());
        assert_eq!(b.finish.len(), b.film_dirty.len());
        assert_eq!(art.get(), loaded.get());
        assert_eq!(b.archive(&loaded).unwrap(), text);
        for f in [22, 39, 80, 81, 105, 106, 600, 10001] {
            for h in [&mut a, &mut b] {
                h.capture(f, &surface, 0, std::iter::empty());
            }
            assert_eq!(a.archive(&art), b.archive(&loaded));
        }
        let mut bad = History::new(size);
        let mut payload: Saved = serde_json::from_str(&text).unwrap();
        payload.pages.last_mut().unwrap().ink = "AA".to_owned();
        let disabled = InitialDecals::new();
        assert!(
            bad.recover(&serde_json::to_string(&payload).unwrap(), size, &disabled)
                .is_err()
        );
        assert!(bad.pages.is_empty() && disabled.get().is_none());
        let mut invalid: Saved = serde_json::from_str(&text).unwrap();
        let forged = Layer {
            ink: [0, 0, 75, 6],
            film: [0; 4],
            until: 0,
        };
        invalid.pages[0].mixed = vec![(0, vec![forged; super::super::strata::MAX_LAYERS])];
        assert!(
            bad.recover(&serde_json::to_string(&invalid).unwrap(), size, &disabled)
                .is_err()
        );
        assert!(bad.pages.is_empty() && disabled.get().is_none());
        let mut smaller = History::new([50; 2]);
        assert!(smaller.recover(&text, [50, 50], &disabled).is_err());
    }

    /// An opt-in integration check for snapshots from a real local game.
    /// The supplied single-player fixture must contain a visible crater.
    #[test]
    #[ignore = "requires OREO_TERRAIN_TRIAL_SAVE from a current battle and a GPU"]
    fn current_game_craters_admit_and_rebuild_both_gpu_planes() {
        use crate::render::landscape::{marks::Atlas, restored};
        use crate::render::terrain_draw_gpu_tests::Gpu;
        use crate::sim::snapshot::GameSnapshot;

        let file = std::env::var_os("OREO_TERRAIN_TRIAL_SAVE").expect("fresh local battle");
        let bytes = std::fs::read(file).unwrap();
        let mut state = GameSnapshot::load_with_resources(&bytes).unwrap();
        let owner = state.take_scenario_resources().unwrap();
        let (w, h) = owner.terrain().dimensions();
        let size = [u32::from(w), u32::from(h)];
        let map = owner.map();
        let input = restored(map.landscape(), map.ground_cover(), map.battlefield()).unwrap();
        let raw = input.battlefield.unwrap();
        let gpu = Gpu::new();
        let mut marks = History::new(size);
        marks.retention(input.recipe.retention);
        let decals = InitialDecals::new();
        let mut atlas = Atlas::new(&gpu.device, &mut marks);
        marks.recover(&raw, size, &decals).unwrap();
        assert!(!marks.pages.is_empty() && !marks.finish.is_empty());
        let frame = marks.frame;
        assert_eq!(marks.dirty.len(), marks.pages.len());
        assert_eq!(marks.film_dirty.len(), marks.finish.len());
        assert!(atlas.flush(&mut marks, &gpu.queue, frame).0 > 0);
        assert!(atlas.has_basins());
        assert_eq!(atlas.flush(&mut marks, &gpu.queue, frame), (0, false));
        let next = marks.archive(&decals).unwrap();
        assert!(
            next.as_str() == raw.as_ref(),
            "restored pages changed at the same tick"
        );
        eprintln!(
            "Restored {w} x {h} at {frame}, {} base pages, {} detail pages, {} bytes of local history, {} vegetation records",
            marks.pages.len(),
            marks.finish.len(),
            raw.len(),
            input.cover.len()
        );
    }

    #[test]
    fn cold_ink_round_trips_at_the_far_corner_without_allocating_other_pages() {
        let size = [1024; 2];
        let mut a = History::new(size);
        a.retention = -1;
        a.touch(8191, 8191, [101, 0, 0, 0], [0; 4], 0, true);
        let text = a.archive(&InitialDecals::new()).unwrap();
        assert!(text.len() < 512);
        let mut b = History::new(size);
        b.retention = -1;
        b.recover(&text, size, &InitialDecals::new()).unwrap();
        assert!(b.due.is_empty() && b.clocks.is_empty());
        assert_eq!(b.pages.len(), 1);
        assert_eq!(b.pages[&[255, 255]].data, a.pages[&[255, 255]].data);
    }
}
