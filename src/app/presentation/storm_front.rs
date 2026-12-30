//! Client-only history of actually seen weather and ground contacts. Nothing
//! here owns damage, simulated particles, visibility or random draws.
use crate::assets::asset_manager::AssetManager;
use crate::render::batch::CameraUniform;
use crate::render::gpu::GpuContext;
use crate::render::storm_front::{CLOUDS, CONTACTS, StormRenderer, StormView};
use crate::rules::ruleset::RuleSet;
use crate::sim::world::{SimSoundEvent, Simulation};

type Point = [i32; 3];
type Cell = (i16, i16);

const DISPERSE: u64 = 56;
const AFTERGLOW: u64 = 52;

#[derive(Clone, Copy)]
struct Front {
    key: Cell,
    center: Point,
    start: u64,
    seen: u64,
}

#[derive(Clone, Copy)]
struct Contact {
    key: Cell,
    ground: Point,
    sky: Point,
    offset: [f32; 2],
    start: u64,
    seed: u32,
    lead: Option<i32>,
}

#[derive(Default)]
pub(crate) struct StormFront {
    now: u64,
    clouds: Vec<Front>,
    bolts: Vec<Contact>,
    previous: Vec<Contact>,
    renderer: Option<StormRenderer>,
}

impl StormFront {
    fn begin(&mut self, tick: u64) {
        self.previous.clear();
        if tick < self.now {
            self.clouds.clear();
            self.bolts.clear();
        } else if tick - self.now <= 1 {
            self.previous
                .extend(self.bolts.iter().filter(|c| c.lead.is_some()).copied());
        }
        self.now = tick;
        self.clouds.retain(|f| tick - f.seen < DISPERSE);
        // Leaders are only the previous frame's prediction. A missing cloud
        // must not be allowed to finish as a fabricated contact.
        self.bolts
            .retain(|s| s.lead.is_none() && tick - s.start < AFTERGLOW);
    }

    fn cloud(&mut self, key: Cell, center: Point) {
        if let Some(f) = self
            .clouds
            .iter_mut()
            .find(|f| f.key == key && self.now - f.seen <= 1)
        {
            f.seen = self.now;
            f.center = center;
            return;
        }
        if self.clouds.len() >= CLOUDS {
            let Some(i) = self.clouds.iter().position(|f| f.seen < self.now) else {
                return;
            };
            self.clouds.remove(i);
        }
        self.clouds.push(Front {
            key,
            center,
            seen: self.now,
            start: self.now,
        });
    }

    fn contact(&mut self, key: Cell, ground: Point, lead: Option<i32>) {
        let sky = self
            .clouds
            .iter()
            .rev()
            .find(|c| c.key == key && c.seen == self.now)
            .map_or(ground, |c| c.center);
        let same = |c: &Contact| c.key == key && c.ground[..2] == ground[..2];
        if self.bolts.len() == CONTACTS {
            // Prioritize actual impacts over leads and old tails.
            if lead.is_some() {
                return;
            }
            let index = self
                .bolts
                .iter()
                .position(|c| c.lead.is_some())
                .unwrap_or(0);
            self.bolts.remove(index);
        }
        let expected = self
            .now
            .wrapping_add(lead.map_or(0, |frames| (frames + 1) as u64));
        let seed = (expected as u32).wrapping_mul(173)
            ^ (ground[0] as u32 >> 8).wrapping_mul(83)
            ^ (ground[1] as u32 >> 8).wrapping_mul(47);
        // Retain the placement through charge, impact and decay. The animation
        // frame need not advance every tick and the bridge may have vanished.
        let (seed, offset) = if let Some(index) = self.previous.iter().position(same) {
            let old = self.previous.swap_remove(index);
            (old.seed, old.offset)
        } else {
            let seed = seed % 4093;
            (seed, self.place_cell(sky, ground, seed))
        };
        self.bolts.push(Contact {
            key,
            ground,
            sky,
            offset,
            start: self.now,
            seed,
            lead,
        });
    }

    // Minimize overlap in isometric space, without moving a single ground
    // contact. Placement is in world pixels so camera zoom and pan cannot
    // dislodge a cell. There are at most CONTACTS other candidates.
    fn place_cell(&self, center: Point, ground: Point, seed: u32) -> [f32; 2] {
        let project = |[x, y, z]: Point| crate::util::lepton::absolute_leptons_to_screen(x, y, z);
        let (x, y) = project(ground);
        let rel = y - project(center).1;
        let nominal = 202. + (rel * 0.385).trunc() + (seed % 21) as f32 - 10.;
        let lean = ((seed / 7) % 41) as f32 - 20.;
        let mut other = [[0.; 3]; CONTACTS];
        let mut count = 0;
        for c in &self.bolts {
            let age = if let Some(lead) = c.lead {
                -(lead + 1) as f32
            } else {
                (self.now - c.start) as f32
            };
            if age >= 27. {
                continue;
            }
            let (u, v) = project(c.ground);
            other[count] = [
                u - x + c.offset[0],
                v - y + c.offset[1],
                ((27. - age) / 23.).min(1.),
            ];
            count += 1;
        }
        let mut best = [0., -202.];
        let mut cost = f32::INFINITY;
        for lift in [0., -29., 29., -57., 57.] {
            for drift in [0., -24., 24., -51., 51., -76., 76.] {
                let dx = (lean + drift).clamp(-78., 78.);
                let h = (nominal + lift)
                    .clamp(112., 287.)
                    .min((rel + 266.).max(112.));
                let mut score = (dx / 80.).powi(2) + ((h - nominal) / 63.).powi(2);
                for &[u, v, opacity] in &other[..count] {
                    let d = ((dx - u) / 151.).powi(2) + ((-h - v) / 94.).powi(2);
                    score += (1.38 - d).max(0.).powi(2) * 8.6 * opacity;
                }
                if score < cost {
                    cost = score;
                    best = [dx, -h];
                }
            }
        }
        best
    }

    pub(crate) fn observe(
        &mut self,
        sim: &Simulation,
        rules: &RuleSet,
        events: &[SimSoundEvent],
        player: Option<&str>,
        full_visibility: bool,
    ) {
        self.begin(sim.session().tick());
        let viewer = player.and_then(|name| sim.interner().get(name));
        // Match the battlefield's visibility test. With fog off, the game
        // draws explored ground even outside units' current sight radii.
        let sight_only = sim.effective_fog_of_war(viewer);
        let visible = |[x, y, _]: Point| {
            if full_visibility {
                return true;
            }
            let Some(viewer) = viewer else {
                return false;
            };
            let (Ok(rx), Ok(ry)) = (u16::try_from(x >> 8), u16::try_from(y >> 8)) else {
                return false;
            };
            sim.fog()
                .shows_objects_to(viewer, rx, ry, sight_only, sim.resolved_terrain())
        };
        crate::sim::superweapon::lightning_storm::visit_storm_front(sim, rules, |key, at, lead| {
            if visible(at) {
                if lead.is_some() {
                    self.contact(key, at, lead);
                } else {
                    self.cloud(key, at);
                }
            }
        });
        for e in events {
            if let SimSoundEvent::StormFrontStrike { origin, at } = *e
                && visible(at)
            {
                self.contact(origin, at, None);
                log::info!("StormFront contact tick={} world={at:?}", self.now);
            }
        }
    }

    pub(crate) fn draw(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::Texture,
        assets: Option<&AssetManager>,
        camera: CameraUniform,
        tactical: [u32; 4],
    ) {
        if self.now == 0
            || tactical[2] == 0
            || tactical[3] == 0
            || (self.clouds.is_empty() && self.bolts.is_empty())
        {
            return;
        }
        if self
            .renderer
            .as_ref()
            .is_none_or(|r| !r.matches(gpu, target))
        {
            self.renderer = Some(StormRenderer::new(gpu, target, assets));
        }
        let screen = |[x, y, z]: Point| {
            let (x, y) = crate::util::lepton::absolute_leptons_to_screen(x, y, z);
            [
                (x - camera.camera_pos[0]) * camera.zoom,
                (y - camera.camera_pos[1]) * camera.zoom,
            ]
        };
        let mut view = StormView::new(tactical, camera.zoom, self.now);
        for f in &self.clouds {
            let age = (self.now - f.start) as f32;
            let tail = (self.now - f.seen) as f32 / DISPERSE as f32;
            view.sky(screen(f.center), age, tail);
        }
        for c in &self.bolts {
            let age = c
                .lead
                .map_or((self.now - c.start) as f32, |stage| -(stage + 1) as f32);
            view.flash(
                screen(c.ground),
                screen(c.sky),
                c.offset,
                age,
                c.seed as f32,
            );
        }
        if let Some(renderer) = self.renderer.as_ref() {
            renderer.draw(gpu, encoder, target, view);
        }
    }
}

#[cfg(all(test, tests_app_presentation))]
mod tests {
    use super::*;
    const KEY: Cell = (10, 11);
    const CENTER: Point = [2688, 2944, 0];
    #[test]
    fn storm_front_keeps_clouds_separate_and_holds_them_until_contact() {
        let mut s = StormFront::default();
        s.begin(10);
        s.cloud(KEY, CENTER);
        s.contact(KEY, CENTER, Some(29));
        let neighbor = [2688 + 256, 2944, 0];
        s.contact(KEY, neighbor, Some(17));
        let (first, second) = (s.bolts[0], s.bolts[1]);
        assert_ne!(first.offset, second.offset);
        s.begin(11);
        s.cloud(KEY, CENTER);
        s.contact(KEY, neighbor, Some(16));
        s.contact(KEY, CENTER, Some(29));
        assert_eq!(s.bolts[0].offset, second.offset);
        assert_eq!(s.bolts[1].seed, first.seed);
        s.begin(12);
        s.cloud(KEY, CENTER);
        s.contact(KEY, neighbor, None);
        assert_eq!(s.bolts.len(), 1);
        assert_eq!(s.bolts[0].offset, second.offset);
        assert_eq!(s.bolts[0].seed, second.seed);
        assert_eq!(s.bolts[0].ground, neighbor);
    }
    #[test]
    fn storm_front_leader_is_not_an_impact_and_one_tick_lead_keeps_shape() {
        let mut s = StormFront::default();
        s.begin(10);
        s.cloud(KEY, CENTER);
        s.contact(KEY, CENTER, Some(0));
        let seed = s.bolts[0].seed;
        s.begin(11);
        assert!(s.bolts.is_empty());
        s.cloud(KEY, CENTER);
        s.contact(KEY, CENTER, None);
        assert_eq!(s.bolts[0].seed, seed);
        assert_eq!(s.clouds[0].start, 10);
        s.begin(11 + AFTERGLOW);
        assert!(s.bolts.is_empty());
        assert_eq!(s.clouds.len(), 1);
        s.begin(11 + DISPERSE);
        assert!(s.clouds.is_empty());
    }
    #[test]
    fn storm_front_uses_only_a_seen_center_and_bounds_burst_history() {
        let mut s = StormFront::default();
        s.begin(142);
        for i in 0..(CONTACTS + 5) {
            s.contact(KEY, [i as i32, 7000, 0], None);
        }
        assert_eq!(s.bolts.len(), CONTACTS);
        for c in &s.bolts {
            assert_eq!(c.ground, c.sky);
        }
        let oldest = s.bolts[0].ground;
        s.contact(KEY, CENTER, Some(0));
        assert_eq!(s.bolts[0].ground, oldest);
        s.begin(1);
        assert!(s.bolts.is_empty());
    }
}
