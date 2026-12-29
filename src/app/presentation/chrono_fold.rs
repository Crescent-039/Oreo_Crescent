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
    from: Anchor,
    to: [i32; 3],
    tick: u64,
    span: f32,
}

impl Transit {
    fn alive(self, now: u64) -> bool {
        now.saturating_sub(self.tick) <= self.span as u64 + 14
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
                // Never disclose another player's private targeting position.
                if player
                    .is_some_and(|name| name.eq_ignore_ascii_case(sim.interner().resolve(owner)))
                {
                    self.accept(source, destination, delay);
                }
            }
        }
        if !targeting {
            // A right-click, a revoked weapon or a change of target mode
            // retires just the preview. Committed arrivals play to completion.
            self.held = None;
        }
    }

    fn accept(&mut self, source: [i32; 3], destination: Option<[i32; 3]>, delay: i32) {
        let here = Anchor {
            xyz: source,
            since: self.now,
        };
        let Some(to) = destination else {
            self.held = Some(here);
            return;
        };
        let from = self.held.take().filter(|a| a.xyz == source).unwrap_or(here);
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
                screen(shot.from.xyz),
                screen(shot.to),
                self.now.saturating_sub(shot.tick) as f32,
                shot.tick.saturating_sub(shot.from.since) as f32,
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
    fn chrono_fold_clicks_keep_their_own_time_and_expire() {
        let mut fold = ChronoFold::default();
        let a = [516, 384, 0];
        let b = [2368, 640, 104];
        fold.now = 5;
        fold.accept(a, None, 25);
        fold.now = 22;
        fold.accept(a, Some(b), 25);
        assert!(fold.held.is_none());
        let first = fold.shots[0];
        assert_eq!(first.from.since, 5);
        assert_eq!(first.to, b);
        assert!(first.alive(52));
        assert!(!first.alive(63));
        for i in 0..20 {
            fold.now += 1;
            fold.accept(b, Some(a), i);
        }
        assert_eq!(fold.shots.len(), SLOTS - 1);
        assert_eq!(fold.shots.back().unwrap().tick, 42);
    }
}
