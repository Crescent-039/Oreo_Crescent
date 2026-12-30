use super::*;
use crate::app::renderer_state::RendererState;
use crate::render::{
    batch::CameraUniform,
    battle_fx::{Draw, Quad},
    shroud_buffer::ShroudBuffer,
    tile_atlas::TileAtlas,
};
use oreo_fx::{Blend, Envelope, MAX_INSTANCES, Mask, Particle, Stage};
use serde_json::{Value, json};

impl BattleFx {
    pub fn tracks_owners(&self) -> bool {
        self.book.as_ref().is_some_and(|b| {
            !self.failed
                && self.casts.iter().any(|c| {
                    b.manifest.effects[&c.name].layers.iter().any(|l| {
                        l.mask != Mask::None
                            || b.shaders[&b.manifest.materials[&l.material].shader].owners
                            || l.fallback
                                .as_ref()
                                .is_some_and(|m| b.shaders[&b.manifest.materials[m].shader].owners)
                    })
                })
        }) || self.pending.is_some()
    }

    pub fn coverage_keys(&self) -> Option<&BTreeMap<u64, u32>> {
        self.plan.owners.then_some(&self.plan.owner_keys)
    }
    pub fn coverage_failed(&self) {
        let n = self.missing_coverage.get().saturating_add(1);
        self.missing_coverage.set(n);
        if n.is_power_of_two() {
            log::warn!("BattleFX omitted object materials: no matching coverage ({n})");
        }
    }

    fn build_plan(&self, book: &Book, camera: CameraUniform, [x, y, w, h]: [u32; 4]) -> Plan {
        let mut plan = Plan::default();
        if self.casts.is_empty() || w == 0 || h == 0 || camera.zoom <= 0.0 {
            return plan;
        }
        let tier = self.quality.min(2) as usize;
        let cap = [512, 1536, MAX_INSTANCES][tier];
        let mut work = [2048usize, 6144, 16384][tier];
        let mut budget = [2.5, 5.5, 10.0][tier];
        let zoom = camera.zoom;
        let project = |[x, y, z]: Point| {
            let (x, y) = crate::util::lepton::absolute_leptons_to_screen(x, y, z);
            [x - camera.camera_pos[0], y - camera.camera_pos[1]]
        };
        let mut order: Vec<_> = self
            .casts
            .iter()
            .filter(|c| c.start <= self.now && c.alpha(self.now) > 0.0)
            .collect();
        order.sort_by_key(|c| {
            std::cmp::Reverse((book.manifest.effects[&c.name].priority, c.serial))
        });
        let lookup = &book.manifest.materials;
        let materials: BTreeMap<_, _> = lookup
            .iter()
            .enumerate()
            .map(|(i, (k, m))| (k, (i, m)))
            .collect();
        for c in order {
            let origin = project(c.origin.xyz);
            let target = project(c.target.unwrap_or(c.origin).xyz);
            let e = &book.manifest.effects[&c.name];
            let env = Envelope {
                origin,
                target,
                screen: [
                    (x as f32 + w as f32 * 0.5) / zoom,
                    (y as f32 + h as f32 * 0.5) / zoom,
                ],
                radius: c.radius * 30.0,
                age: ((self.now - c.start) % u64::from(c.duration)) as f32,
                duration: c.duration as f32,
                strength: c.strength,
                params: c.parameters,
                seed: c.seed,
            };
            for (layer, l) in e.layers.iter().enumerate() {
                let key = if l.min_quality > self.quality {
                    plan.degraded += l.count as usize;
                    let Some(k) = &l.fallback else {
                        continue;
                    };
                    k
                } else {
                    &l.material
                };
                let (material, m) = materials[key];
                let shader = &book.shaders[&m.shader];
                let uses_owners = shader.owners || l.mask != Mask::None;
                let owner = if uses_owners && let Some(id) = c.subject() {
                    let next = plan.owner_keys.len() as u32 + 2;
                    *plan.owner_keys.entry(id).or_insert(next)
                } else {
                    0
                };
                if owner == 0 && l.mask == Mask::Target {
                    continue;
                }
                for index in 0..l.count {
                    if work == 0 || plan.draws.len() >= cap {
                        plan.dropped += (l.count - index) as usize;
                        break;
                    }
                    work -= 1;
                    let Some(s) = oreo_fx::sample(
                        l,
                        &env,
                        Particle {
                            index,
                            layer: layer as u32,
                        },
                    ) else {
                        continue;
                    };
                    let [cx, cy] = s.center.map(|v| v * zoom);
                    let [rx, ry] = s.half.map(|v| v * zoom);
                    if rx > 65536.0 || ry > 65536.0 || cx.abs() > 1e7 || cy.abs() > 1e7 {
                        plan.dropped += 1;
                        continue;
                    }
                    let (sn, cs) = s.angle.sin_cos();
                    let dx = cs.abs() * rx + sn.abs() * ry;
                    let dy = sn.abs() * rx + cs.abs() * ry;
                    let width = (cx + dx).min((x + w) as f32) - (cx - dx).max(x as f32);
                    let height = (cy + dy).min((y + h) as f32) - (cy - dy).max(y as f32);
                    if width <= 0.0 || height <= 0.0 {
                        plan.culled += 1;
                        continue;
                    }
                    let visible = (width * height).min(4.0 * rx * ry) / (w as f32 * h as f32);
                    let cost = visible * (shader.cost as f32 / 1200.0).clamp(1.0, 4.0);
                    if cost > budget && !plan.draws.is_empty() {
                        plan.dropped += 1;
                        continue;
                    }
                    budget -= cost;
                    plan.coverage += visible;
                    plan.owners |= uses_owners;
                    plan.terrain |= shader.terrain;
                    let mask = match l.mask {
                        Mask::None => 0,
                        Mask::Object => 1,
                        Mask::Ground => 2,
                        Mask::Target => 3,
                    };
                    let flags = mask + if m.blend == Blend::Multiply { 4 } else { 0 };
                    plan.draws.push(Draw {
                        material,
                        stage: m.stage,
                        phase: m.pass,
                        quad: Quad {
                            area: [cx, cy, rx, ry],
                            rotation: [cs, sn, s.seed, s.opacity * c.alpha(self.now)],
                            ends: [
                                origin[0] * zoom,
                                origin[1] * zoom,
                                target[0] * zoom,
                                target[1] * zoom,
                            ],
                            time: [env.age, env.duration, s.phase, s.strength],
                            p: s.params[..4].try_into().unwrap(),
                            q: s.params[4..].try_into().unwrap(),
                            art: [
                                m.atlas[0] as f32,
                                m.atlas[1] as f32,
                                m.frames() as f32,
                                s.frame,
                            ],
                            identity: [index as f32, l.count as f32, owner as f32, flags as f32],
                            extra: [s.angle, c.origin.xyz[2] as f32],
                        },
                    });
                }
            }
        }
        plan.sort(book);
        plan
    }

    #[allow(clippy::too_many_arguments)]
    pub fn prepare(
        &mut self,
        renderer: &RendererState,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::Texture,
        viewport: [u32; 4],
        shroud: Option<&ShroudBuffer>,
        atlas: Option<&TileAtlas>,
        light: [f32; 3],
    ) {
        if self.book.is_none() {
            return;
        }
        self.plan = Plan::default();
        let gpu = &renderer.gpu;
        if let Some(next) = self.pending.take() {
            match Renderer::new(gpu, target.format(), &next) {
                Ok(r) => {
                    self.renderer = Some(r);
                    self.activate(next);
                }
                Err(e) => self.warn(&format!("hot reload kept last working program: {e:#}")),
            }
        }
        if self.failed {
            return;
        }
        let book = self.book.as_ref().unwrap();
        if self
            .renderer
            .as_ref()
            .is_none_or(|r| !r.matches(gpu, target.format()))
        {
            match Renderer::new(gpu, target.format(), book) {
                Ok(r) => self.renderer = Some(r),
                Err(e) => {
                    self.failed = true;
                    self.warn(&format!("device: {e:#}"));
                    return;
                }
            }
        }
        let camera = renderer.batch_renderer.camera_uniform();
        self.plan = self.build_plan(book, camera, viewport);
        if self.plan.draws.is_empty() {
            return;
        }
        let renderer_fx = self.renderer.as_mut().unwrap();
        #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
        let material = {
            self.terrain = None;
            if self.plan.terrain
                && let Some(atlas) = atlas
                && let Some(tiles) = renderer.instance_pool.get("terrain")
            {
                let water = renderer_fx.terrain(gpu);
                if water
                    .encode(
                        gpu.device(),
                        encoder,
                        target.size(),
                        viewport,
                        &renderer.batch_renderer,
                        atlas,
                        tiles,
                        renderer.instance_pool.generation("terrain"),
                        shroud.map_or(0, |s| s.generation()),
                        0.5,
                    )
                    .is_some()
                {
                    self.terrain = water.visual_mask().cloned();
                }
            }
            self.terrain.is_some()
        };
        #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
        let material = false;
        renderer_fx.upload(
            gpu,
            target,
            &self.plan,
            camera,
            viewport,
            self.now,
            [light[0], light[1], light[2], self.quality as f32],
            material,
        );
        if self.trace {
            log::info!(
                "BattleFX frame tick={} live={} drawn={} culled={} passes={} copies={} batches={} dropped={} degraded={} coverage={:.3}",
                self.now,
                self.casts.len(),
                self.plan.draws.len(),
                self.plan.culled,
                self.plan.passes,
                self.plan.copies,
                self.plan.batches,
                self.plan.dropped,
                self.plan.degraded,
                self.plan.coverage
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::Texture,
        depth: &wgpu::TextureView,
        viewport: [u32; 4],
        stage: Stage,
        shroud: Option<&ShroudBuffer>,
        owners: Option<&wgpu::TextureView>,
    ) {
        let Some(renderer) = &self.renderer else {
            return;
        };
        if self.plan.draws.is_empty() {
            return;
        }
        #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
        let terrain = self.terrain.as_ref();
        #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
        let terrain = None;
        renderer.draw(
            encoder, target, depth, viewport, stage, &self.plan, shroud, owners, terrain,
        );
    }

    pub fn diagnostic(&self) -> Value {
        let p = &self.plan;
        json!({"schema":oreo_fx::VERSION,"revision":self.revision,"quality":self.quality,
            "enabled":self.book.is_some()&&!self.failed,"tick":self.now,"active":self.casts.len(),
            "drawn":p.draws.len(),"culled":p.culled,"dropped":p.dropped,"degraded":p.degraded,
            "rejected":self.rejected,"castDrops":self.dropped,"coverage":p.coverage,
            "missingCoverage":self.missing_coverage.get(),"passes":p.passes,"copies":p.copies,"batches":p.batches,
            "effects":self.casts.iter().take(64).map(|c|json!({"id":c.serial,"name":c.name,
                "event":c.event,"start":c.start,"duration":c.duration})).collect::<Vec<_>>()})
    }
}

#[cfg(all(test, tests_app_presentation))]
mod tests {
    use super::*;
    use bytemuck::Zeroable;
    fn book() -> Book {
        let doc = json!({
            "schema":oreo_fx::VERSION,
            "materials":{"wave":{"shader":"a.fx.wgsl"},"lens":{"shader":"a.fx.wgsl","pass":1}},
            "effects":{
                "effect":{"duration":64,"layers":[
                    {"material":"wave","count":153,"size":[0.06,0.06],"motion":"fly","arc":35},
                    {"material":"lens","size":[0.5,0.5]}
                ]},
                "minor":{"priority":10,"layers":[{"material":"wave","count":1024,"size":[0.02,0.02]}]}
            },"bindings":[{"event":"launch","effect":"effect"},{"event":"strike","effect":"minor"}]
        });
        oreo_fx::load(&serde_json::to_vec(&doc).unwrap(), |_, _| {
            Ok(b"fn shade(f:Fx)->vec4f{return fx_scene(f.pixel);}"
                .as_slice()
                .into())
        })
        .unwrap()
    }
    fn camera() -> CameraUniform {
        let mut camera = CameraUniform::zeroed();
        camera.zoom = 1.0;
        let (x, y) = crate::util::lepton::absolute_leptons_to_screen(5000, 5000, 0);
        camera.camera_pos = [x - 320.0, y - 200.0];
        camera
    }
    #[test]
    fn battle_fx_copies_per_phase_and_preserves_critical_casts() {
        let b = book();
        let mut fx = BattleFx {
            quality: 2,
            ..Default::default()
        };
        let origin = Pin::at([5000, 5000, 0]);
        fx.bind(
            &b,
            &b.manifest.bindings[0],
            origin,
            Some(Pin::at([5600, 5500, 0])),
            71,
            None,
        );
        fx.now = 24;
        let p = fx.build_plan(&b, camera(), [0, 0, 640, 400]);
        assert_eq!(
            (p.draws.len(), p.batches, p.copies, p.passes),
            (154, 2, 2, 2)
        );
        let mut cam = camera();
        cam.camera_pos[0] += 1200.0;
        assert_eq!(fx.build_plan(&b, cam, [0, 0, 640, 400]).culled, 154);
        fx.quality = 0;
        fx.bind(&b, &b.manifest.bindings[1], origin, None, 72, None);
        let p = fx.build_plan(&b, camera(), [0, 0, 640, 400]);
        assert_eq!(p.draws.len(), 512);
        assert_eq!(p.dropped, 666);
        assert_eq!(p.passes, 2);
    }
    #[test]
    fn battle_fx_lifetime_does_not_advance_with_draws() {
        let b = book();
        let mut fx = BattleFx::default();
        fx.bind(
            &b,
            &b.manifest.bindings[0],
            Pin::at([5000, 5000, 0]),
            None,
            15,
            Some((7, 1)),
        );
        fx.casts[0].stop = Some((25, 8));
        assert_eq!(fx.casts[0].alpha(29), 0.5);
        assert_eq!(fx.casts[0].alpha(34), 0.0);
        fx.now = 26;
        let first = fx.build_plan(&b, camera(), [0, 0, 640, 400]);
        let again = fx.build_plan(&b, camera(), [0, 0, 640, 400]);
        assert_eq!(first.draws[1].quad, again.draws[1].quad);
    }
}
