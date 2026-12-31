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
    pub fn has_stage(&self, stage: Stage) -> bool {
        if stage == Stage::Ground && self.plan.underlay {
            return true;
        }
        self.plan.draws.iter().any(|d| d.stage == stage)
    }
    pub fn tracks_models(&self) -> bool {
        self.pending.is_some()
            || (!self.failed
                && self.book.as_ref().is_some_and(|b| {
                    self.casts.iter().any(|c| {
                        b.manifest.effects[&c.name]
                            .layers
                            .iter()
                            .any(|l| l.socket.as_ref().is_some_and(|m| m.node.is_some()))
                    })
                }))
    }
    pub fn tracks_owners(&self) -> bool {
        self.pending.is_some()
            || self.book.as_ref().is_some_and(|book| {
                !self.failed
                    && self.casts.iter().any(|c| {
                        book.manifest.effects[&c.name].layers.iter().any(|l| {
                            let needs_owner = |key: &str| {
                                book.shaders[&book.manifest.materials[key].shader].owners
                            };
                            l.mask != Mask::None
                                || needs_owner(&l.material)
                                || l.fallback.as_deref().is_some_and(needs_owner)
                        })
                    })
            })
    }
    pub fn coverage_keys(&self) -> Option<&BTreeMap<u64, u32>> {
        self.plan.owners.then_some(&self.plan.owner_keys)
    }
    // Pieces borrow the presentation's atlases for the duration of the draw.
    // Lend the cache to the pass before it borrows those atlases.
    pub(in crate::app::presentation) fn take_coverage(&mut self) -> Option<Coverage> {
        self.plan
            .owners
            .then(|| self.coverage.take().unwrap_or_default())
    }
    pub(in crate::app::presentation) fn finish_coverage(&mut self, cache: Coverage, drawn: bool) {
        self.coverage = Some(cache);
        if drawn {
            return;
        }
        let n = self.missing_coverage.saturating_add(1);
        self.missing_coverage = n;
        if n.is_power_of_two() {
            log::warn!("BattleFX omitted object materials: no matching coverage ({n})");
        }
    }

    fn build_plan(
        &self,
        book: &Book,
        camera: CameraUniform,
        [x, y, w, h]: [u32; 4],
        fraction: f32,
        offset: impl Fn(u64) -> [f32; 2],
        // Outer None is no accepted pose. Inner None means that the drawn
        // model lacks a unique marker on its active parts.
        mut marker: impl FnMut(u64, &str) -> Option<Option<([f32; 2], f32)>>,
    ) -> Plan {
        let mut plan = Plan::default();
        if self.casts.is_empty() || w == 0 || h == 0 || camera.zoom <= 0.0 {
            return plan;
        }
        let tier = self.quality.min(2) as usize;
        let cap = [512, 1536, MAX_INSTANCES][tier];
        let mut work = [2048usize, 6144, 16384][tier];
        let mut budget = [2.5, 5.5, 10.0][tier];
        let zoom = camera.zoom;
        let project = |pin: Pin| {
            let [x, y, z] = pin.xyz;
            let delta = pin
                .object
                .filter(|o| !o.projectile)
                .map_or([0.; 2], |o| offset(o.id));
            let (x, y) = crate::util::lepton::absolute_leptons_to_screen(x, y, z);
            [
                x - camera.camera_pos[0] + delta[0],
                y - camera.camera_pos[1] + delta[1],
            ]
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
            let before = plan.draws.len();
            let origin = project(c.origin);
            let target = project(c.target.unwrap_or(c.origin));
            let e = &book.manifest.effects[&c.name];
            let env = Envelope {
                origin,
                target,
                screen: [
                    (x as f32 + w as f32 * 0.5) / zoom,
                    (y as f32 + h as f32 * 0.5) / zoom,
                ],
                radius: c.radius * 30.0,
                age: ((self.now - c.start) % u64::from(c.duration)) as f32 + fraction,
                duration: c.duration as f32,
                strength: c.strength,
                params: c.parameters,
                seed: c.seed,
            };
            for (layer, l) in e.layers.iter().enumerate() {
                let gain = self.gain(l.sensitivity);
                if gain < 1. {
                    plan.reduced += 1;
                }
                if gain <= 0. {
                    continue;
                }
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
                    plan.no_subject += l.count as usize;
                    continue;
                }
                let mut env = env;
                let (mut facing, mut rotation) = (0, 0.);
                if let Some(mount) = &l.socket {
                    let (pin, end) = if l.anchor == oreo_fx::Anchor::Target {
                        (c.target.unwrap_or(c.origin), &mut env.target)
                    } else {
                        (c.origin, &mut env.origin)
                    };
                    facing = pin.headings[usize::from(mount.pivot == oreo_fx::Pivot::Turret)];
                    let resolved = mount
                        .node
                        .as_deref()
                        .and_then(|name| marker(pin.object?.id, name));
                    if mount.node.is_some() {
                        match resolved {
                            None => plan.no_pose += 1,
                            Some(None) => plan.missing_markers += 1,
                            _ => {}
                        }
                    }
                    let angle = if let Some(Some((point, angle))) = resolved {
                        *end = [
                            point[0] - camera.camera_pos[0],
                            point[1] - camera.camera_pos[1],
                        ];
                        plan.markers += 1;
                        angle
                    } else if mount.required {
                        continue;
                    } else {
                        let (shift, axis) =
                            crate::util::flh_transform::flat_marker(facing, mount.flh);
                        end[0] += shift[0];
                        end[1] += shift[1];
                        plan.flat_markers += 1;
                        axis[1].atan2(axis[0])
                    };
                    if mount.orient {
                        rotation = angle;
                    }
                }
                for index in 0..l.count {
                    if work == 0 || plan.draws.len() >= cap {
                        plan.capacity += (l.count - index) as usize;
                        plan.dropped += (l.count - index) as usize;
                        break;
                    }
                    work -= 1;
                    let Some(segment) = oreo_fx::recorded_path(l, &env, index, |ago| {
                        let follow = l.anchor == oreo_fx::Anchor::Target;
                        if ago == 0. {
                            return Some(if follow { target } else { origin });
                        }
                        c.track.position(ago, follow).map(|p| project(Pin::at(p)))
                    }) else {
                        continue;
                    };
                    let Some(mut s) = oreo_fx::sample(
                        l,
                        &segment,
                        Particle {
                            index,
                            layer: layer as u32,
                        },
                    ) else {
                        continue;
                    };
                    s.angle += rotation;
                    let [cx, cy] = s.center.map(|v| v * zoom);
                    let [rx, ry] = if l.fit_screen {
                        [s.half[0] * w as f32 * 0.5, s.half[1] * h as f32 * 0.5]
                    } else {
                        s.half.map(|v| v * zoom)
                    };
                    if rx > 65536.0 || ry > 65536.0 || cx.abs() > 1e7 || cy.abs() > 1e7 {
                        plan.dropped += 1;
                        plan.bounds += 1;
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
                        plan.overdraw += 1;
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
                    if let Some(native) = c.animation
                        && native.replace
                        && l.anchor == oreo_fx::Anchor::Origin
                        // Object coverage is built after native admission and
                        // can fail. Never let a dependent layer act as the
                        // only replacement for an independent animation.
                        && !uses_owners
                        && m.stage != Stage::Ground
                        && s.strength > 0.
                    {
                        plan.replaced.insert(native.id);
                    }
                    plan.draws.push(Draw {
                        material,
                        stage: m.stage,
                        phase: m.pass,
                        order: l.order,
                        quad: Quad {
                            area: [cx, cy, rx, ry],
                            rotation: [cs, sn, s.seed, s.opacity * c.alpha(self.now) * gain],
                            ends: [
                                segment.origin[0] * zoom,
                                segment.origin[1] * zoom,
                                segment.target[0] * zoom,
                                segment.target[1] * zoom,
                            ],
                            time: [env.age, env.duration, s.phase, s.strength],
                            p: s.params[..4].try_into().unwrap(),
                            q: s.params[4..].try_into().unwrap(),
                            art: [
                                m.atlas[0] as f32,
                                m.atlas[1] as f32,
                                m.frames() as f32,
                                oreo_fx::directed_frame(l, &env, &s, m.frames(), facing),
                            ],
                            identity: [index as f32, l.count as f32, owner as f32, flags as f32],
                            extra: [s.angle, c.origin.xyz[2] as f32, 0., 0.],
                        },
                    });
                }
            }
            plan.admissions.push((c.serial, plan.draws.len() - before));
        }
        plan.sort(book);
        plan
    }

    pub fn replacements(&self) -> &std::collections::BTreeSet<u64> {
        &self.plan.replaced
    }
    /// Plan before the native display list is lowered. Replacement requires
    /// a functioning renderer and a non-culled draw at the current quality.
    pub fn plan_world(
        &mut self,
        renderer: &RendererState,
        composition: (u32, u32),
        viewport: [u32; 4],
        motion: &crate::app::presentation::unit_motion::UnitMotion,
        poses: &[(u64, crate::app::presentation::instances::glb_shatter::Pose)],
    ) {
        if self.book.is_none() {
            return;
        }
        self.plan = Plan::default();
        let gpu = &renderer.gpu;
        if self.adaptive {
            self.quality = match gpu.timer().landscape_cap(false) {
                0..=36 => 0,
                37..=72 => 1,
                _ => 2,
            };
        }
        if let Some(next) = self.pending.take() {
            match Renderer::new(gpu, gpu.surface_format(), &next) {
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
            .is_none_or(|r| !r.matches(gpu, gpu.surface_format()))
        {
            match Renderer::new(gpu, gpu.surface_format(), book) {
                Ok(r) => self.renderer = Some(r),
                Err(e) => {
                    self.failed = true;
                    self.warn(&format!("device: {e:#}"));
                    return;
                }
            }
        }
        let camera = renderer.batch_renderer.camera_uniform();
        // The presentation clock may run at a higher refresh rate. Never
        // extrapolate into a not-yet-committed event or advance simulation.
        let fraction = motion.draw_fraction().clamp(0., 0.999);
        // Resolve nodes only on a visible, accepted GLB, once per (unit, name).
        // Never query a concealed entity or force a model to load.
        let mut visible = BTreeMap::new();
        if self.tracks_models() {
            visible.extend(poses.iter().map(|(id, pose)| (*id, pose)));
        }
        let mut cache = BTreeMap::new();
        self.plan = self.build_plan(
            book,
            camera,
            viewport,
            fraction,
            |id| motion.offset(id),
            |id, name| {
                let pose = visible.get(&id)?;
                let key = (id, name.to_owned());
                if let Some(result) = cache.get(&key) {
                    return Some(*result);
                }
                if cache.len() >= 512 {
                    return None;
                }
                let result = renderer
                    .unit_frame
                    .models()
                    .borrow_mut()
                    .unit_marker(&pose.glb, name)
                    .map(|(diff, angle)| {
                        ([pose.origin[0] + diff[0], pose.origin[1] + diff[1]], angle)
                    });
                cache.insert(key, result);
                Some(result)
            },
        );
        if let Some(renderer) = self.renderer.as_mut() {
            if let Err(e) = renderer.reserve(&self.plan, composition) {
                self.plan = Plan::default();
                self.renderer = None;
                self.failed = true;
                self.warn(&format!("frame allocation, retaining native draws: {e:#}"));
                return;
            }
            renderer.page(gpu, &mut self.plan, self.quality);
        }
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
        fraction: f32,
    ) {
        let gpu = &renderer.gpu;
        let camera = renderer.batch_renderer.camera_uniform();
        let fraction = fraction.clamp(0., 0.999);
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
            self.now as f32 + fraction,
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
        // Ground dispatch is unconditional even in scenes with only Body FX.
        if stage == Stage::Ground && self.plan.underlay {
            renderer.remember_ground(encoder, target, viewport);
        }
    }

    pub fn diagnostic(&self) -> Value {
        let p = &self.plan;
        let counts: BTreeMap<_, _> = p.admissions.iter().copied().collect();
        let mut groups = BTreeMap::new();
        // Start groups at zero, so a misspelled expected name is distinct
        // from a declared effect that correctly ended before this capture.
        if let Some(book) = &self.book {
            for name in book.manifest.effects.keys() {
                groups.insert(name.as_str(), [0usize; 5]);
            }
        }
        for c in &self.casts {
            let g = groups.entry(c.name.as_str()).or_default();
            g[0] += 1;
            g[1] += usize::from(c.start <= self.now);
            g[2] += counts.get(&c.serial).copied().unwrap_or(0);
            g[3] += usize::from(c.stop.is_some());
            g[4] += c.track.len();
        }
        let by_effect=groups.into_iter().map(|(name,[active,playing,drawn,stopping,history])|
            (name,json!({"active":active,"playing":playing,"drawn":drawn,"stopping":stopping,"historySamples":history}))).collect::<BTreeMap<_,_>>();
        let effects=self.casts.iter().take(64).map(|c|json!({"id":c.serial,"name":c.name,
                "event":c.event,"start":c.start,"duration":c.duration,"subject":c.subject(),
                "stopping":c.stop.is_some(),"history":c.track.len(),"drawn":counts.get(&c.serial).copied().unwrap_or(0)})).collect::<Vec<_>>();
        json!({"schema":oreo_fx::VERSION,"revision":self.revision,"quality":self.quality,
            "enabled":self.book.is_some()&&!self.failed,"tick":self.now,"active":self.casts.len(),
            "drawn":p.draws.len(),"nativeReplacements":p.replaced.len(),"culled":p.culled,"dropped":p.dropped,"degraded":p.degraded,
            "rejected":self.rejected,"castDrops":self.dropped,"coverage":p.coverage,
            "missingCoverage":self.missing_coverage,"passes":p.passes,"copies":p.copies,"underlay":p.underlay,"batches":p.batches,
            "tracked":self.observations.active.len(),
            "detail":self.renderer.as_ref().and_then(|r|r.page_stats()),
            "snapshotBytes":self.renderer.as_ref().map_or(0,|r|r.snapshot_bytes()),
            "detailFallbacks":self.book.as_ref().map_or(0,|b|b.detail_fallbacks.len()),
            "glbMarkers":p.markers,"flatMarkers":p.flat_markers,"missingMarkers":p.missing_markers,"unavailablePoses":p.no_pose,
            "audioCues":self.audio.sent,"limitedCues":self.audio.limited,"reducedLayers":p.reduced,
            "historySamples":self.casts.iter().map(|c|c.track.len()).sum::<usize>(),
            "adaptive":self.adaptive,"byEffect":by_effect,"truncated":self.casts.len()>64,
            "limits":{"workOrInstances":p.capacity,"coverage":p.overdraw,"bounds":p.bounds,"noSubject":p.no_subject},
            "effects":effects})
    }
}

#[cfg(all(test, tests_app_presentation))]
mod tests {
    use super::*;
    use bytemuck::Zeroable;
    #[test]
    fn watcher_recovers_when_only_a_new_dependency_is_repaired() {
        let raw = br#"{"schema":"oreo.fx/1","materials":{"m":{"shader":"new.fx.wgsl"}},
                     "effects":{"glow":{"layers":[{"material":"m"}]}}}"#;
        let mut stamp = String::from("previous");
        let bad: &[u8] = b"fn shade(";
        let good: &[u8] = b"fn shade(f:Fx)->vec4f{return vec4f(1.);}";
        assert!(watched(raw, &mut stamp, |_, _| Ok(bad.into())).is_err());
        assert!(
            watched(raw, &mut stamp, |_, _| Ok(bad.into()))
                .unwrap()
                .is_none()
        );
        assert!(
            watched(raw, &mut stamp, |name, _| {
                assert_eq!(name, "new.fx.wgsl");
                Ok(good.into())
            })
            .unwrap()
            .is_some()
        );
        assert!(
            watched(raw, &mut stamp, |_, _| Ok(good.into()))
                .unwrap()
                .is_none()
        );
    }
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
    fn only_an_admitted_draw_can_replace_a_native_animation() {
        let mut b = book();
        let mut fx = BattleFx {
            quality: 2,
            ..Default::default()
        };
        fx.bind(
            &b,
            &b.manifest.bindings[0],
            Pin::at([5000, 5000, 0]),
            None,
            8,
            None,
        );
        let id = 1u64 << 56;
        fx.casts[0].animation = Some(Native {
            id,
            generation: 17,
            kind: InternedId::default(),
            replace: true,
        });
        for l in &mut b.manifest.effects.get_mut("effect").unwrap().layers {
            l.min_quality = 1;
        }
        let plan = |fx: &BattleFx, cam| {
            fx.build_plan(&b, cam, [0, 0, 640, 400], 0.5, |_| [0.; 2], |_, _| None)
        };
        assert!(plan(&fx, camera()).replaced.contains(&id));
        let mut cam = camera();
        cam.camera_pos[0] += 2048.;
        assert!(plan(&fx, cam).replaced.is_empty());
        fx.quality = 0;
        assert!(plan(&fx, camera()).replaced.is_empty());

        // An unmasked shader can still read object coverage itself.
        fx.quality = 2;
        b.shaders.get_mut("a.fx.wgsl").unwrap().owners = true;
        let draw = fx.build_plan(
            &b,
            camera(),
            [0, 0, 640, 400],
            0.5,
            |_| [0.; 2],
            |_, _| None,
        );
        assert!(draw.owners && !draw.draws.is_empty());
        assert!(draw.replaced.is_empty());
    }

    #[test]
    fn battle_fx_retains_coverage_after_a_failed_pass_and_skips_unused_frames() {
        let mut fx = BattleFx::default();
        assert!(fx.take_coverage().is_none());
        fx.plan.owners = true;
        let cache = fx.take_coverage().unwrap();
        fx.finish_coverage(cache, false);
        assert_eq!(fx.missing_coverage, 1);
        fx.plan.owners = false;
        assert!(fx.take_coverage().is_none());
        assert!(fx.coverage.is_some());
        fx.plan.owners = true;
        let cache = fx.take_coverage().unwrap();
        assert!(fx.coverage.is_none());
        fx.finish_coverage(cache, true);
        assert!(fx.coverage.is_some());
        assert_eq!(fx.missing_coverage, 1);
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
        let p = fx.build_plan(&b, camera(), [0, 0, 640, 400], 0., |_| [0.; 2], |_, _| None);
        assert_eq!(
            (p.draws.len(), p.batches, p.copies, p.passes),
            (154, 2, 2, 2)
        );
        let mut cam = camera();
        cam.camera_pos[0] += 1200.0;
        assert_eq!(
            fx.build_plan(&b, cam, [0, 0, 640, 400], 0., |_| [0.; 2], |_, _| None)
                .culled,
            154
        );
        fx.quality = 0;
        fx.bind(&b, &b.manifest.bindings[1], origin, None, 72, None);
        let p = fx.build_plan(&b, camera(), [0, 0, 640, 400], 0., |_| [0.; 2], |_, _| None);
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
        let first = fx.build_plan(&b, camera(), [0, 0, 640, 400], 0., |_| [0.; 2], |_, _| None);
        let again = fx.build_plan(&b, camera(), [0, 0, 640, 400], 0., |_| [0.; 2], |_, _| None);
        assert_eq!(first.draws[1].quad, again.draws[1].quad);
    }
}
