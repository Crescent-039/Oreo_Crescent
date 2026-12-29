//! Per-match visuals for the two-click Chronosphere. Only an accepted launch
//! creates a pulse. The body material follows the individual locomotor instead.
use crate::assets::asset_manager::AssetManager;
use crate::render::batch::CameraUniform;
use crate::render::chrono_fold::{FoldRenderer, FoldView, SLOTS};
use crate::render::gpu::GpuContext;
use crate::sim::world::{SimSoundEvent, Simulation};

#[derive(Clone, Copy)]
struct Anchor {
    xyz: [i32; 3],
    since: u64,
}

#[derive(Clone, Copy)]
struct Transit {
    from: Option<Anchor>,
    to: Option<[i32; 3]>,
    tick: u64,
    span: f32,
}

impl Transit {
    fn alive(self, now: u64) -> bool {
        // Match reconstruction() in chrono_fold.wgsl. Its tail scales with
        // ChronoDelay, while the launch flash has a fixed duration.
        let end = (5.2 + 1.18 * self.span).max(19.0).ceil() as u64;
        now.saturating_sub(self.tick) <= end
    }
}

#[derive(Default)]
pub(crate) struct ChronoFold {
    now: u64,
    held: Option<Anchor>,
    shots: std::collections::VecDeque<Transit>,
    renderer: Option<FoldRenderer>,
}

impl ChronoFold {
    pub(crate) fn observe(
        &mut self,
        sim: &Simulation,
        events: &[SimSoundEvent],
        player: Option<&str>,
        targeting: bool,
        delay: i32,
        full_visibility: bool,
    ) {
        let now = sim.session().tick();
        self.now = now;
        self.shots.retain(|shot| shot.alive(now));
        for event in events {
            if let SimSoundEvent::ChronoFold {
                owner,
                source,
                destination,
            } = *event
            {
                let local = player
                    .is_some_and(|name| name.eq_ignore_ascii_case(sim.interner().resolve(owner)));
                self.accept(source, destination, delay, local, |[x, y, _]| {
                    if full_visibility {
                        return true;
                    }
                    let Some(viewer) = player.and_then(|name| sim.interner().get(name)) else {
                        return false;
                    };
                    if sim.session().is_observer_house(viewer) {
                        return true;
                    }
                    let (Ok(rx), Ok(ry)) = (u16::try_from(x >> 8), u16::try_from(y >> 8)) else {
                        return false;
                    };
                    sim.fog()
                        .shows_objects_to(viewer, rx, ry, true, sim.resolved_terrain())
                });
            }
        }
        if !targeting {
            // A right-click, a revoked weapon or a change of target mode
            // retires just the preview. Committed arrivals play to completion.
            self.held = None;
        }
    }

    fn accept(
        &mut self,
        source: [i32; 3],
        destination: Option<[i32; 3]>,
        delay: i32,
        local: bool,
        sees: impl Fn([i32; 3]) -> bool,
    ) {
        let here = Anchor {
            xyz: source,
            since: self.now,
        };
        let Some(target) = destination else {
            // The private targeting step is never sent to spectators.
            if local {
                self.held = Some(here);
            }
            return;
        };
        // Treat the committed flashes like separate sights on the battlefield.
        // Never retain an unseen endpoint or consume a different caster's preview.
        let from = if local {
            Some(self.held.take().filter(|a| a.xyz == source).unwrap_or(here))
        } else {
            sees(source).then_some(here)
        };
        let to = (local || sees(target)).then_some(target);
        if from.is_none() && to.is_none() {
            return;
        }
        if self.shots.len() == SLOTS - 1 {
            self.shots.pop_front();
        }
        self.shots.push_back(Transit {
            from,
            to,
            tick: self.now,
            span: delay.clamp(8, 120) as f32,
        });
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
        // Warm the pipeline during the first field draw of an opted-in
        // session so that the first click and the short flash do not stall.
        if self.now == 0 || tactical[2] == 0 || tactical[3] == 0 {
            return;
        }
        if self
            .renderer
            .as_ref()
            .is_none_or(|r| !r.matches(gpu, target))
        {
            self.renderer = Some(FoldRenderer::new(gpu, target, assets));
        }
        if self.held.is_none() && self.shots.is_empty() {
            return;
        }
        let screen = |[x, y, z]: [i32; 3]| {
            let (x, y) = crate::util::lepton::absolute_leptons_to_screen(x, y, z);
            [
                (x - camera.camera_pos[0]) * camera.zoom,
                (y - camera.camera_pos[1]) * camera.zoom,
            ]
        };
        let mut view = FoldView::new(tactical, camera.zoom);
        for shot in &self.shots {
            view.pair(
                shot.from.map(|a| screen(a.xyz)),
                shot.to.map(screen),
                self.now.saturating_sub(shot.tick) as f32,
                shot.from
                    .map_or(0.0, |a| shot.tick.saturating_sub(a.since) as f32),
                shot.span,
            );
        }
        if let Some(anchor) = self.held {
            view.hold(
                screen(anchor.xyz),
                self.now.saturating_sub(anchor.since) as f32,
            );
        }
        if let Some(renderer) = &self.renderer {
            renderer.draw(gpu, encoder, target, view);
        }
    }
}

#[cfg(all(test, tests_app_presentation))]
mod tests {
    use super::*;

    #[test]
    fn private_previews_survive_foreign_casts_and_unseen_ends_are_absent() {
        let mut fold = ChronoFold::default();
        let a = [128, 128, 0];
        let b = [896, 128, 0];
        let c = [384, 640, 0];
        fold.accept(a, None, 36, true, |_| false);
        fold.accept(b, None, 36, false, |_| true);
        assert_eq!(fold.held.unwrap().xyz, a);
        fold.accept(b, Some(c), 36, false, |_| false);
        assert!(fold.shots.is_empty());
        fold.accept(b, Some(c), 36, false, |p| p == b);
        fold.accept(b, Some(c), 36, false, |p| p == c);
        fold.accept(b, Some(c), 36, false, |_| true);
        assert_eq!(fold.shots[0].from.unwrap().xyz, b);
        assert!(fold.shots[0].to.is_none());
        assert!(fold.shots[1].from.is_none());
        assert_eq!(fold.shots[1].to, Some(c));
        assert_eq!(fold.shots[2].from.unwrap().xyz, b);
        assert_eq!(fold.shots[2].to, Some(c));
        assert_eq!(fold.held.unwrap().xyz, a);
    }

    #[test]
    fn chrono_fold_retains_both_short_flashes_and_long_decay() {
        for (span, last) in [(8, 19), (36, 48), (120, 147)] {
            let mut fold = ChronoFold::default();
            fold.accept([0; 3], Some([256; 3]), span, true, |_| false);
            let shot = fold.shots[0];
            assert!(shot.alive(last));
            assert!(!shot.alive(last + 1));
        }
    }

    #[test]
    fn chrono_fold_clicks_keep_their_own_time_and_expire() {
        let mut fold = ChronoFold::default();
        let a = [516, 384, 0];
        let b = [2368, 640, 104];
        fold.now = 5;
        fold.accept(a, None, 25, true, |_| false);
        fold.now = 22;
        fold.accept(a, Some(b), 25, true, |_| false);
        assert!(fold.held.is_none());
        let first = fold.shots[0];
        assert_eq!(first.from.unwrap().since, 5);
        assert_eq!(first.to, Some(b));
        assert!(first.alive(52));
        assert!(!first.alive(63));
        for i in 0..20 {
            fold.now += 1;
            fold.accept(b, Some(a), i, true, |_| false);
        }
        assert_eq!(fold.shots.len(), SLOTS - 1);
        assert_eq!(fold.shots.back().unwrap().tick, 42);
    }
}
