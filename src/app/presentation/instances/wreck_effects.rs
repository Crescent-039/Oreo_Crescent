//! Cosmetic impact particles. All movement is a function of the kill tick and
//! stable ID; no random numbers, spawns, damage or map writes in the simulation.
use super::{Pose, SpriteInstance, Vec3};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::render::native_z::{ZGradient, pack_z_gradient};
use crate::render::wreck_particle::Shape;
use crate::rules::terrain_rules::LandType;
use std::collections::VecDeque;

const MAX_MOTES: usize = 1536;
#[derive(Default, Clone, Copy)]
pub(crate) struct Air {
    pub wind: [f32; 2],
    pub snow: f32,
    pub wet: f32,
    pub dust: f32,
}

#[derive(Default, Clone, Copy)]
pub(crate) struct Site {
    xyz: [i32; 3],
    bridge: bool,
    pub cell: [u16; 2],
    pub xy: [f32; 2],
    pub height: f32,
    pub water: bool,
    pub crashing: bool,
    pub sinking: bool,
    ice: bool,
}

impl Site {
    pub(crate) fn capture(xyz: [i32; 3], bridge: bool, crashing: bool, sinking: bool) -> Self {
        Self {
            xyz,
            bridge,
            crashing,
            sinking,
            ..Default::default()
        }
    }

    pub(super) fn resolve(&mut self, terrain: Option<&ResolvedTerrainGrid>) {
        let Self {
            xyz: xyz @ [x, y, z],
            bridge,
            crashing,
            sinking,
            ..
        } = *self;
        let rx = x.div_euclid(256).clamp(0, u16::MAX as i32) as u16;
        let ry = y.div_euclid(256).clamp(0, u16::MAX as i32) as u16;
        let cell = terrain.and_then(|t| t.cell(rx, ry));
        let floor = cell
            .and_then(|c| {
                crate::util::lepton::ground_height_leptons(c.level, c.slope_type, x, y).ok()
            })
            .unwrap_or(z)
            .saturating_add(if bridge {
                crate::util::lepton::BRIDGE_DECK_HEIGHT_LEPTONS
            } else {
                0
            });
        let project = |alt| crate::util::lepton::absolute_leptons_to_screen(x, y, alt).1;
        *self = Self {
            xyz,
            bridge,
            cell: [rx, ry],
            xy: [x as f32 / 256., y as f32 / 256.],
            height: (project(floor) - project(z)).clamp(0., 512.),
            water: !bridge && cell.is_some_and(|c| c.land_type == LandType::Water.as_index()),
            ice: !bridge && cell.is_some_and(|c| c.land_type == LandType::Ice.as_index()),
            crashing,
            sinking,
        };
    }

    fn tint(self, air: Air) -> [f32; 3] {
        if self.water {
            [0.49, 0.80, 0.96]
        } else if self.ice || air.snow > 0.21 {
            [0.80, 0.89, 0.97]
        } else if air.wet > 0.36 {
            [0.20, 0.135, 0.084]
        } else if air.dust > 0.28 {
            [0.78, 0.51, 0.225]
        } else {
            [0.55, 0.365, 0.20]
        }
    }
}

pub(super) fn drift(p: &Pose, t: f32, air: Air, airborne: bool, followed: bool) -> Vec3 {
    // A live crash already moves with the aircraft. Do not integrate it twice.
    if airborne {
        return Vec3::ZERO;
    }
    let u = (t / 0.72).min(1.);
    let momentum = if followed {
        0.
    } else {
        u * (2. - u) * if p.site.water { 1.5 } else { 4.5 }
    };
    let fall = if followed { 0. } else { p.site.height * u * u };
    Vec3::new(
        p.velocity[0] * momentum + air.wind[0] * u * 2.,
        -fall - p.velocity[1] * momentum - air.wind[1] * u,
        0.,
    )
}

fn mote(
    out: &mut Vec<SpriteInstance>,
    p: &Pose,
    shape: Shape,
    pos: [f32; 2],
    size: [f32; 2],
    color: [f32; 3],
    alpha: f32,
    angle: f32,
) {
    if out.len() >= MAX_MOTES || alpha < 0.015 {
        return;
    }
    let (uv_origin, uv_size) = shape.uv();
    out.push(SpriteInstance {
        position: [pos[0] - size[0] * 0.5, pos[1] - size[1] * 0.5],
        size,
        uv_origin,
        uv_size,
        depth: p.base.depth,
        tint: color,
        alpha: alpha.min(1.) * p.base.alpha,
        rotation: [angle, pos[0], pos[1]],
        z_adjust: p.base.z_adjust + (pos[1] - p.origin[1]).min(0.) - 2.,
        z_gradient: pack_z_gradient(ZGradient::Flat, false),
        ..Default::default()
    });
}

#[derive(Default)]
pub(super) struct Trail(VecDeque<(u32, [f32; 2])>);
impl Trail {
    pub(super) fn follow(
        &mut self,
        now: u32,
        id: u64,
        p: &Pose,
        air: Air,
        out: &mut Vec<SpriteInstance>,
    ) {
        if self.0.back().is_none_or(|last| last.0 != now) {
            if self.0.len() >= 18 {
                self.0.pop_front();
            }
            self.0.push_back((now, p.origin));
        }
        let sinking = p.site.sinking;
        for &(birth, [x, y]) in &self.0 {
            let age = now.wrapping_sub(birth);
            if age >= 18 {
                continue;
            }
            let f = age as f32 / 18.;
            let phase = ((birth ^ id as u32) % 499) as f32 * 1.192;
            let (s, c) = phase.sin_cos();
            if sinking {
                if birth % 6 == 0 {
                    let diameter = 21. + f * 49.;
                    mote(
                        out,
                        p,
                        Shape::Ripple,
                        [x + c * 5., y + 2.],
                        [diameter, diameter * 0.46],
                        [0.67, 0.87, 0.98],
                        0.52 * (1. - f),
                        0.,
                    );
                }
                mote(
                    out,
                    p,
                    Shape::Spark,
                    [x + c * (14. + 11. * f), y + s * (6. + 5. * f)],
                    [6. + 5. * f, 2.],
                    [0.59, 0.84, 0.97],
                    0.56 * (1. - f),
                    s * 0.3,
                );
            } else {
                let pos = [
                    x + (s * 6. + air.wind[0] * 24.) * f,
                    y - 3. - 25. * f + air.wind[1] * 12. * f,
                ];
                let r = 6. + f * 16.;
                mote(
                    out,
                    p,
                    Shape::Puff,
                    pos,
                    [r * 1.35, r * 1.53],
                    [0.057, 0.045, 0.041],
                    0.4 * (1. - f),
                    phase,
                );
                if age < 7 {
                    mote(
                        out,
                        p,
                        Shape::Flame,
                        [pos[0] + s * 2., pos[1] - 3.],
                        [9., 15. - f * 19.],
                        [1., 0.76 - f * 1.8, 0.042],
                        (1. - f * 2.5) * (1. - air.wet * 0.25),
                        0.6 * c,
                    );
                }
            }
        }
    }
}

pub(super) fn impact(id: u64, p: &Pose, age: u32, air: Air, out: &mut Vec<SpriteInstance>) {
    if age >= 32 || out.len() >= MAX_MOTES {
        return;
    }
    let surface = p.site;
    let wet = surface.water;
    let color = surface.tint(air);
    let base = drift(p, 0.72, air, false, surface.crashing || surface.sinking);
    let x = p.origin[0] + base.x;
    let y = p.origin[1] - base.y;
    let seed = (id.wrapping_mul(0x9e3779b97f4a7c15) >> 40) as f32 / 16777216.;
    let f = age as f32 / 32.;
    for i in 0..20 {
        let phase = i as f32 * 2.399963 + seed * std::f32::consts::TAU;
        let (s, c) = phase.sin_cos();
        let jet = i % 3 != 0;
        let t = (f * if jet { 1.55 + c.abs() * 0.85 } else { 1. }).min(1.);
        if t >= 1. {
            continue;
        }
        let distance = (t * (2. - t)) * (9. + 23. * (phase * 1.91).cos().abs());
        let x = x + c * distance + air.wind[0] * t * 12.;
        let y = y + s * distance * 0.48 + air.wind[1] * t * 6.;
        if jet {
            let lift = if wet {
                22.
            } else if air.wet > 0.36 {
                9.
            } else {
                14.
            };
            let up = lift * (1. + s.abs()) * 4. * t * (1. - t);
            let spark = !wet && i % 2 == 0;
            let tint = if spark {
                [1., 0.74 - 0.55 * t, 0.06]
            } else {
                color
            };
            mote(
                out,
                p,
                Shape::Spark,
                [x, y - up],
                if spark { [1.4, 4.] } else { [2.8, 5.6] },
                tint,
                (1. - t) * (if spark { 1. - 0.5 * air.wet } else { 0.78 }),
                c * (1. + t * 2.),
            );
        } else if wet {
            mote(
                out,
                p,
                Shape::Spark,
                [x, y],
                [6. + 10. * t, 2.6],
                color,
                0.69 * (1. - t),
                s * 0.3,
            );
        } else {
            let r = 7. + 20. * t;
            let dusty = surface.ice || air.snow > 0.21;
            mote(
                out,
                p,
                Shape::Puff,
                [x, y - 3. - t * 13.],
                [r * 1.3, r],
                color,
                (1. - t) * (if dusty { 0.46 } else { 0.32 - 0.12 * air.wet }),
                s,
            );
            if !dusty {
                mote(
                    out,
                    p,
                    Shape::Puff,
                    [x, y - 5. - t * 22.],
                    [r, r * 1.2],
                    [0.056, 0.046, 0.044],
                    0.24 * (1. - t),
                    phase,
                );
            }
        }
    }
    if wet {
        let radius = 12. + 85. * (1. - (1. - f) * (1. - f));
        mote(
            out,
            p,
            Shape::Ripple,
            [x, y],
            [radius, radius * 0.48],
            color,
            0.87 * (1. - f),
            0.,
        );
    }
}

#[cfg(all(test, tests_app_presentation_instances))]
mod tests {
    use super::*;
    #[test]
    fn water_ice_and_saturated_ground_respond_differently() {
        let dry = Site::default();
        let snow = Air {
            snow: 0.7,
            ..Default::default()
        };
        let water = Site { water: true, ..dry };
        let mud = Air {
            wet: 1.,
            ..Default::default()
        };
        assert_eq!(water.tint(snow), water.tint(mud));
        assert_ne!(water.tint(snow), dry.tint(snow));
        assert_ne!(dry.tint(mud), dry.tint(snow));
        assert_ne!(dry.tint(mud), dry.tint(Air::default()));
    }
}
