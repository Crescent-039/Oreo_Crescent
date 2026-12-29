//! GLB debris follows admitted, visible model poses. No source mesh or simulation state is mutated.
use crate::app::presentation::render::draw_plan_lowering::{
    ObjectPieceInstance, ObjectTexture, PlannedObjects,
};
use crate::render::batch::SpriteInstance;
use crate::render::model_draw::{ModelFrame, ModelPose, ModelShard};
use crate::render::native_z::{ZGradient, pack_z_gradient};
use crate::render::tactical_draw_plan::{
    BlitPolicy, ObjectDraw, RenderZPolicy, SpriteEncoding, TacticalLayer,
};
use crate::render::terrain_draw::TerrainPiece;
use crate::rules::overkill::VehicleBreakup;
use glam::{Quat, Vec3};
use std::collections::BTreeMap;

#[path = "wreck_effects.rs"]
mod effects;
pub(crate) use effects::{Air, Site};

#[derive(Clone, Copy)]
pub(crate) struct Shadow {
    pub anchor: [f32; 2],
    pub z_adjust: f32,
    pub distant: bool,
}

pub(crate) struct Pose {
    pub glb: Box<ModelPose>,
    pub shadow: Option<Shadow>,
    pub site: Site,
    pub velocity: [f32; 2],
    pub tick: u32,
    pub origin: [f32; 2],
    pub base: SpriteInstance,
}

const DURATION: u32 = 36;
const MAX_ACTIVE: usize = 64;

#[derive(Default)]
pub(crate) struct Shatters {
    recent: BTreeMap<u64, Pose>,
    entries: BTreeMap<u64, Entry>,
}

struct Entry {
    /// Crashing aircraft and foundering ships are still simulation-owned.
    /// Follow only admitted, visible poses, and never respawn a sunken hull.
    followed: bool,
    passive: bool,
    start_t: f32,
    peak: f32,
    terminal: bool,
    shards: Option<Vec<ModelShard>>,
    trail: effects::Trail,
    tick: u32,
    mode: VehicleBreakup,
    pose: Pose,
}

#[derive(Clone, Copy)]
struct Settings {
    spread: f32,
    lift: f32,
    duration: u32,
    age: u32,
}
impl Pose {
    fn inherit_motion(&mut self, old: &Self) {
        let elapsed = self.tick.wrapping_sub(old.tick);
        if elapsed == 0 {
            self.velocity = old.velocity;
        } else if elapsed <= 6 {
            for axis in 0..2 {
                let speed = (self.origin[axis] - old.origin[axis]) / elapsed as f32;
                self.velocity[axis] = ((speed + old.velocity[axis]) * 0.5).clamp(-6., 6.);
            }
        }
    }
}
impl Entry {
    fn new(tick: u32, pose: Pose, mode: VehicleBreakup, passive: bool) -> Self {
        Self {
            tick,
            pose,
            mode,
            passive,
            start_t: 0.,
            peak: 0.,
            followed: false,
            terminal: false,
            shards: None,
            trail: Default::default(),
        }
    }
}
impl Shatters {
    pub(crate) fn kill(&mut self, id: u64, tick: u32, mode: VehicleBreakup) {
        if self.entries.len() >= MAX_ACTIVE || self.entries.contains_key(&id) {
            return;
        }
        if let Some(pose) = self.recent.remove(&id)
            && tick.saturating_sub(pose.tick) <= 6
        {
            self.entries.insert(id, Entry::new(tick, pose, mode, false));
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw(
        &mut self,
        now: u32,
        models: &mut ModelFrame,
        plan: &mut PlannedObjects,
        frame: &crate::app::presentation::frame::PresentationFrame,
        terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
        visible: impl Fn([u16; 2]) -> bool,
        weather: impl Fn([f32; 2]) -> Air,
        fx: &mut Vec<SpriteInstance>,
    ) {
        for (id, mut pose) in plan.glb_poses.drain(..) {
            if let Some(entry) = self.entries.get_mut(&id) {
                if pose.site.crashing || pose.site.sinking {
                    pose.inherit_motion(&entry.pose);
                    entry.pose = pose;
                }
                continue;
            }
            if let Some(old) = self.recent.get(&id) {
                pose.inherit_motion(old);
            }
            if (pose.site.crashing || pose.site.sinking) && self.entries.len() < MAX_ACTIVE {
                // Low overkill: keep the engine's falling/sinking animation intact.
                self.recent.remove(&id);
                self.entries
                    .insert(id, Entry::new(now, pose, VehicleBreakup::Sections, true));
            } else {
                self.recent.insert(id, pose);
            }
        }
        self.recent.retain(|_, p| now.wrapping_sub(p.tick) <= 6);
        self.entries.retain(|id, e| {
            if now < e.tick {
                return false;
            }
            if frame.contains(*id) {
                e.followed = true;
                return !e.terminal && now.saturating_sub(e.pose.tick) <= 6;
            }
            if !e.terminal {
                if e.followed {
                    if now.saturating_sub(e.pose.tick) > 6 {
                        return false;
                    }
                    e.tick = now;
                    if e.pose.site.sinking {
                        e.passive = true;
                    }
                }
                e.terminal = true;
            }
            now - e.tick < DURATION
        });
        let mut next = u64::MAX;
        let mut model_budget = 144usize;
        let mut primitive_budget = 4096usize;
        let mut shadow_budget = 48usize;
        let mut draws = 0;
        for (&id, entry) in &mut self.entries {
            entry.pose.site.resolve(terrain);
            let site = entry.pose.site;
            let age = now.saturating_sub(entry.tick);
            if !visible(site.cell) || (!entry.terminal && entry.pose.tick != now) {
                entry.trail = Default::default();
                continue;
            }
            let air = weather(site.xy);
            let airborne = !entry.terminal;
            let impact_delay = if !entry.followed && site.height > 5. {
                25
            } else {
                0
            };
            let replacing = airborne
                && site.crashing
                && !site.sinking
                && entry.mode == VehicleBreakup::Hybrid
                && age >= 2;
            if airborne {
                entry.peak = entry.peak.max(site.height);
                entry.trail.follow(now, id, &entry.pose, air, fx);
                if super::layer_check() && [0, 2, 18].contains(&age) {
                    eprintln!(
                        "OreoModelBreakTrail id={id} age={age} sinking={} height={:.1} water={} wet={:.2} snow={:.2} dust={:.2}",
                        site.sinking, site.height, site.water, air.wet, air.snow, air.dust
                    );
                }
                if !replacing {
                    continue;
                }
            } else if age >= impact_delay {
                effects::impact(id, &entry.pose, age - impact_delay, air, fx);
            }
            if entry.passive {
                continue;
            }
            let t = if airborne {
                // Crashes can last far longer than a fixed blast animation. Keep
                // separation moving with descent and reserve the last arc for impact.
                let launch = 1. - (-(age.saturating_sub(2) as f32) / 13.).exp();
                let descent = if entry.peak > 1. {
                    (1. - site.height / entry.peak).clamp(0., 1.)
                } else {
                    0.
                };
                entry.start_t = entry.start_t.max(0.42 * launch + 0.28 * descent);
                entry.start_t
            } else {
                entry.start_t + (1. - entry.start_t) * age as f32 / (DURATION - 1) as f32
            };
            let opts = Settings {
                age,
                duration: DURATION,
                spread: if entry.mode == VehicleBreakup::Sections {
                    40.
                } else if site.water {
                    55.
                } else {
                    68.
                },
                lift: if airborne || entry.start_t > 0. {
                    16.
                } else if site.water {
                    32.
                } else {
                    42.
                },
            };
            let alpha = entry.pose.base.alpha
                * if site.water && !airborne {
                    ((0.78 - t) * 9.).clamp(0., 1.)
                } else {
                    ((1. - t) * 4.).clamp(0., 1.)
                };
            if alpha <= 0. {
                continue;
            }
            let shift_base = effects::drift(&entry.pose, t, air, airborne, entry.followed);
            let pose = &entry.pose.glb;
            let hybrid = entry.mode == VehicleBreakup::Hybrid;
            let shards = entry
                .shards
                .get_or_insert_with(|| models.fracture(pose, hybrid));
            let cost = shards.iter().map(|s| s.cost(pose)).sum::<usize>();
            if shards.is_empty() || shards.len() > model_budget || cost > primitive_budget {
                continue;
            }
            primitive_budget -= cost;
            model_budget -= shards.len();
            let mut bodies = Vec::with_capacity(shards.len());
            let mut parts = Vec::new();
            let mut span = [f32::INFINITY, f32::NEG_INFINITY];
            let seat = if airborne {
                0.
            } else {
                let u = ((t - 0.38) / 0.34).clamp(0., 1.);
                u * u * (3. - 2. * u)
            };
            let mut projecting = Vec::new();
            for (i, shard) in shards.iter().enumerate() {
                let moving = hybrid || shard.gun;
                let (mut shift, rotation) = if moving {
                    let (axis, spin, travel) = launch(if hybrid { i } else { 0 }, id);
                    motion(axis, spin, travel, t, opts)
                } else {
                    (Vec3::ZERO, Quat::IDENTITY)
                };
                let rise = (shift.y + 0.5 * shift.z).max(0.);
                if moving && seat > 0. {
                    shift.y += seat * shard.seat(rotation);
                }
                let Some(im) = models.fragment(pose, shard, rotation, false) else {
                    continue;
                };
                let [x, y, w, h] = im.rect;
                let left = entry.pose.origin[0] + shift.x + shift_base.x + x as f32;
                let top = entry.pose.origin[1] - shift.y - shift_base.y + y as f32;
                span[0] = span[0].min(left);
                span[1] = span[1].max(left + w as f32);
                // Use the unit depth walk. A ground-flat walk can fight the
                // terrain on alternating rows or disappear beneath it entirely.
                bodies.push(ObjectPieceInstance {
                    target: ObjectTexture::ShpPage(im.page),
                    render_z: RenderZPolicy::ReadOnly,
                    instance: SpriteInstance {
                        position: [left, top],
                        size: [w as f32, h as f32],
                        uv_origin: im.uv_origin,
                        uv_size: im.uv_size,
                        alpha,
                        z_adjust: entry.pose.base.z_adjust - rise - 2.,
                        z_gradient: pack_z_gradient(ZGradient::Vertical, false),
                        zshape_origin: [0.; 2],
                        ..entry.pose.base
                    },
                });
                if !site.water && shadow_budget > 0 && entry.pose.shadow.is_some() {
                    projecting.push((shard, rotation, shift, rise));
                }
            }
            if bodies.is_empty() || (replacing && bodies.len() != shards.len()) {
                continue;
            }
            // Drop optional shadows before dropping geometry. Stencil only
            // models which actually cast shadows before their destruction.
            if let Some(s) = entry.pose.shadow {
                let scale = if s.distant { 0.5 } else { 1. };
                let drop = if entry.followed {
                    0.
                } else {
                    site.height * (t / 0.72).min(1.).powi(2)
                };
                for (shard, rotation, shift, rise) in projecting {
                    let n = shard.cost(pose);
                    if shadow_budget == 0 || n > primitive_budget {
                        break;
                    }
                    let Some(im) = models.fragment(pose, shard, rotation, true) else {
                        continue;
                    };
                    let [x, y, w, h] = im.rect;
                    parts.push(ObjectPieceInstance {
                        target: ObjectTexture::SpriteAtlasEdit(im.page, TerrainPiece::Shadow),
                        render_z: RenderZPolicy::ReadOnly,
                        instance: SpriteInstance {
                            position: [
                                s.anchor[0]
                                    + shift_base.x
                                    + shift.x
                                    + rise * 0.10
                                    + scale * x as f32,
                                s.anchor[1] - shift_base.y - drop
                                    + shift.z * 0.5
                                    + scale * y as f32,
                            ],
                            size: [scale * w as f32, scale * h as f32],
                            uv_origin: im.uv_origin,
                            uv_size: im.uv_size,
                            alpha: alpha * (1. - (rise / 112.).min(0.58)),
                            tint: crate::map::lighting::DEFAULT_TINT,
                            depth: entry.pose.base.depth,
                            z_adjust: s.z_adjust,
                            z_gradient: pack_z_gradient(ZGradient::Vertical, false),
                            ..Default::default()
                        },
                    });
                    shadow_budget -= 1;
                    primitive_budget -= n;
                }
            }
            let projected = parts.len();
            parts.append(&mut bodies);
            draws += 1;
            if replacing {
                plan.replace_crashing_body(id);
            }
            if super::layer_check()
                && [0, 1, 2, opts.duration / 2, opts.duration - 2].contains(&opts.age)
            {
                eprintln!(
                    "OreoModelBreakDraw id={id} age={} chunks={} shadows={projected} width={} alpha={:?} mode={:?} airborne={airborne} water={}",
                    opts.age,
                    parts.len() - projected,
                    span[1] - span[0],
                    parts.get(projected).map(|p| p.instance.alpha),
                    entry.mode,
                    site.water
                );
            }
            while plan.iter().any(|o| o.parent.id == next) {
                next -= 1;
            }
            plan.object(
                ObjectDraw {
                    id: next,
                    layer: TacticalLayer(2),
                    display_order: u64::MAX / 2 + (u64::MAX - next),
                    policy: BlitPolicy::z_read(SpriteEncoding::Plain),
                },
                parts,
            );
            next -= 1;
        }
        if super::layer_check() && draws > 1 {
            eprintln!(
                "OreoModelBurst tick={now} draws={draws} model_parts={} motes={}",
                144 - model_budget,
                fx.len()
            );
        }
    }
}

fn launch(i: usize, seed: u64) -> (Vec3, f32, Vec3) {
    // Consecutive vehicle IDs should not produce parallel debris arcs.
    let phase = (seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 40) as f32 / 16777216.;
    let angle = i as f32 * 2.399963 + phase * std::f32::consts::TAU;
    let (sin, cos) = angle.sin_cos();
    let axis = Vec3::new(cos, sin, (angle * 2.).sin()).normalize();
    let reach = 0.55 + 0.45 * (angle * 1.3).cos().abs();

    (
        axis,
        6. + 8. * sin.abs(),
        Vec3::new(cos * reach, sin * reach, 0.65 + 0.35 * cos.abs()),
    )
}

fn motion(axis: Vec3, spin: f32, travel: Vec3, t: f32, opts: Settings) -> (Vec3, Quat) {
    if spin == 0. {
        return (Vec3::ZERO, Quat::IDENTITY);
    }
    let ground = travel * opts.spread * (t * (2. - t));
    let flight = if t < 0.72 {
        t / 0.72
    } else {
        (t - 0.72) / 0.28
    };
    let height =
        opts.lift * travel.z * 4. * flight * (1. - flight) * if t < 0.72 { 1. } else { 0.15 };
    let shift = Vec3::new(ground.x, height - ground.y * 0.5, ground.y);
    let spin = Quat::from_axis_angle(axis, spin * t * (1.5 - 0.5 * t));
    (shift, spin)
}
