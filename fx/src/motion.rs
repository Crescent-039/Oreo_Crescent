//! Sampling in unzoomed, projected battlefield pixels. All clocks are committed
//! match ticks. Particle positions are stateless, including when off screen.
use super::{Anchor, Curve, Layer, Motion};

#[derive(Clone, Copy, Debug)]
pub struct Envelope {
    pub origin: [f32; 2],
    pub target: [f32; 2],
    pub screen: [f32; 2],
    pub radius: f32,
    pub age: f32,
    pub duration: f32,
    pub strength: f32,
    pub seed: u32,
    pub params: [f32; 8],
}
#[derive(Clone, Copy, Debug)]
pub struct Particle {
    pub index: u32,
    pub layer: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    pub center: [f32; 2],
    pub half: [f32; 2],
    pub angle: f32,
    pub phase: f32,
    pub seed: f32,
    pub opacity: f32,
    pub strength: f32,
    pub params: [f32; 8],
    pub frame: f32,
}

pub fn interpolate(keys: &[[f32; 2]], curve: Curve, at: f32) -> f32 {
    let Some(&[start, first]) = keys.first() else {
        return 0.0;
    };
    if at <= start {
        return first;
    }
    for pair in keys.windows(2) {
        let [[a, x], [b, y]] = [pair[0], pair[1]];
        if at < b {
            let t = (at - a) / (b - a);
            let u = match curve {
                Curve::Hold => 0.0,
                Curve::Linear => t,
                Curve::Smooth => t * t * (3.0 - 2.0 * t),
            };
            return x + (y - x) * u;
        }
    }
    keys.last().unwrap()[1]
}

// Each stream is private to one visual instance. Never call the rules RNG.
fn random(mut x: u32) -> f32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846ca68b);
    ((x ^ (x >> 16)) >> 8) as f32 / 16777216.0
}

/// Normalized atlas position. The integer part of position * frames
/// is the displayed tile. All offsets are evaluated in authored ticks.
pub fn playhead(l: &Layer, e: &Envelope, s: &Sample, frames: u32) -> f32 {
    let Some(p) = l.playback else { return s.frame };
    let span = l.span.unwrap_or(1. - l.start - l.stagger);
    let age = s.phase * e.duration * span;
    let length = p
        .length
        .unwrap_or_else(|| frames.saturating_sub(p.first))
        .max(1) as f32;
    let mut at = age * (p.fps / p.ticks_per_second);
    if (at - at.round()).abs() < 0.0001 {
        at = at.round();
    }
    at = if p.repeat {
        at.rem_euclid(length)
    } else {
        at.min(length - 1.)
    };
    // A clip never samples the following clip in a packed sheet.
    (p.first as f32 + at.min(length - 1.)) / frames.max(1) as f32
}

/// Direction-major sheets. Each facing owns a whole clip. Sampling is
/// clamped to that clip even for smooth atlas interpolation at its end.
pub fn directed_frame(l: &Layer, env: &Envelope, s: &Sample, frames: u32, facing: u16) -> f32 {
    let Some(mount) = l.socket.as_ref() else {
        return playhead(l, env, s, frames);
    };
    let Some(n) = mount.directions else {
        return playhead(l, env, s, frames);
    };
    let stride = frames / n;
    let turn = facing.wrapping_sub(u16::from(mount.first_facing) << 8);
    let turn = if mount.reverse {
        turn.wrapping_neg()
    } else {
        turn
    };
    let group = ((u32::from(turn) * n + 32768) >> 16) % n;
    let frame = playhead(l, env, s, stride) * stride as f32;
    ((group * stride) as f32 + frame.clamp(0., (stride - 1) as f32)) / frames as f32
}

/// Get endpoints for a stamp or for one connected segment of a ribbon.
/// Sampling never advances the recorded track. "ago" is in ticks.
pub fn recorded_path(
    l: &Layer,
    e: &Envelope,
    index: u32,
    mut ago: impl FnMut(f32) -> Option<[f32; 2]>,
) -> Option<Envelope> {
    let Some(duration) = l.history else {
        return Some(*e);
    };
    let beam = l.motion == Motion::Beam;
    let slots = if beam {
        l.count
    } else {
        l.count.saturating_sub(1)
    }
    .max(1);
    let t = |i: u32| duration as f32 * i as f32 / slots as f32;
    let a = ago(t(index))?;
    let b = if beam { ago(t(index + 1))? } else { a };
    if beam && (a[0] - b[0]).hypot(a[1] - b[1]) < 0.01 {
        return None;
    }
    Some(Envelope {
        origin: a,
        target: b,
        ..*e
    })
}

pub fn sample(l: &Layer, e: &Envelope, p: Particle) -> Option<Sample> {
    let index = p.index as f32;
    let tick = e.age / e.duration;
    let span = l.span.unwrap_or(1.0 - l.start - l.stagger);
    let offset = l.stagger * index / (l.count - 1).max(1) as f32;
    let u = (tick - l.start - offset) / span;
    if !(0.0..1.0).contains(&u) {
        return None;
    }
    let hash = e.seed
        ^ l.stream.unwrap_or(p.layer).wrapping_mul(0x9e3779b9)
        ^ p.index.wrapping_mul(0x53634265);
    let seed = random(hash ^ 0xbeef04d7);
    let density = random(hash ^ 0x88a23ce5);
    let turn = random(hash ^ 0xdcf51645);
    let mut params = e.params;
    let (mut scale, mut alpha, mut strength, mut progress) = (1.0, 1.0, e.strength, u);
    let mut frame = u;
    let mut size = l.size;
    let mut pixels = l.offset;
    let mut radius = l.spread * e.radius;
    let mut angle = l.angle + l.spin * u;
    for (name, keys) in &l.tracks {
        let v = interpolate(keys, l.curve, u);
        match name.as_str() {
            "size" => scale = v,
            "width" => size[0] *= v,
            "height" => size[1] *= v,
            "opacity" => alpha = v,
            "strength" => strength *= v,
            "angle" => angle += v,
            "x" => pixels[0] += v,
            "y" => pixels[1] += v,
            "progress" => progress = v,
            "spread" => radius = e.radius * v,
            "frame" => frame = v,
            key => {
                if let Some(i) = key.strip_prefix('p').and_then(|s| s.parse::<usize>().ok())
                    && let Some(value) = params.get_mut(i)
                {
                    *value = v;
                }
            }
        }
    }
    if alpha <= 0.0 || scale <= 0.0 {
        return None;
    }
    let size_noise = 1.0 + l.variation * (seed - 0.5);
    let mut half = size.map(|v| {
        v * if l.fit_screen {
            scale
        } else {
            e.radius * scale * size_noise
        }
    });
    let mut center = match l.anchor {
        Anchor::Origin => e.origin,
        Anchor::Target => e.target,
        Anchor::Screen => e.screen,
    };
    let [heading, sweep] = l.sector;
    let slot = if sweep.abs() >= 360.0 {
        index / l.count as f32
    } else if l.count == 1 {
        0.5
    } else {
        index / (l.count - 1) as f32
    };
    let position = slot + (turn - 0.5) * l.scatter;
    let mut theta = (heading
        + sweep
            * if sweep.abs() >= 360. {
                position
            } else {
                position.clamp(0., 1.)
            })
    .to_radians();
    if l.motion == Motion::Orbit {
        theta += angle.to_radians();
    }
    let (s, c) = theta.sin_cos();
    let r = radius * (1.0 - l.scatter * (1.0 - density.sqrt()));
    let delta = [c * r, s * r * 0.5];
    let dx = e.target[0] - e.origin[0];
    let dy = e.target[1] - e.origin[1];
    match l.motion {
        Motion::Fly | Motion::Trail => {
            let t = if l.motion == Motion::Trail {
                (1.0 - index / (l.count - 1).max(1) as f32) * progress
            } else {
                progress
            };
            for i in 0..2 {
                center[i] = (e.origin[i] + delta[i]) * (1.0 - t) + e.target[i] * t;
            }
            if l.align {
                angle += (dy - delta[1]).atan2(dx - delta[0]).to_degrees();
            }
        }
        Motion::Beam => {
            center = [
                (e.origin[0] + e.target[0]) * 0.5,
                (e.origin[1] + e.target[1]) * 0.5,
            ];
            half[0] = (dx.hypot(dy) * 0.5 + l.spread * e.radius) * size[0] * scale;
            angle += dy.atan2(dx).to_degrees();
        }
        _ => {
            let factor = if l.motion == Motion::Burst {
                progress
            } else {
                1.0
            };
            for i in 0..2 {
                center[i] += delta[i] * factor;
            }
            if l.align {
                angle += (s * 0.5).atan2(c).to_degrees();
            }
        }
    }
    for i in 0..2 {
        center[i] += pixels[i] + l.drift[i] * progress;
    }
    // A bounded lateral perturbation. The endpoint envelope is exactly
    // zero on take-off and arrival, so attached fragments converge.
    let curve = 4.0 * progress * (1.0 - progress);
    if l.turbulence > 0. {
        let swirl = std::f32::consts::TAU * (turn + u * (1.25 + density));
        let (sw, cw) = swirl.sin_cos();
        let amount = l.turbulence * (4. * u * (1. - u));
        center[0] += sw * amount;
        center[1] += cw * amount * 0.64;
    }
    for i in 0..2 {
        center[i] += 0.5 * l.acceleration[i] * progress * progress;
    }
    let rise = if l.bounce > 0. && (0.0..=1.0).contains(&progress) {
        let t = progress * (1. + l.bounce);
        if t > 1.0 {
            let j = (t - 1.) / l.bounce;
            4. * j * (1. - j) * l.bounce * l.bounce
        } else {
            4. * t * (1. - t)
        }
    } else {
        curve
    };
    center[1] -= l.arc * rise * (1. + l.variation * (turn - 0.5));
    if half.iter().any(|v| *v <= 0.0 || !v.is_finite()) {
        return None;
    }
    Some(Sample {
        center,
        half,
        angle: angle.to_radians(),
        phase: u,
        seed,
        opacity: alpha.clamp(0.0, 1.0),
        strength,
        params,
        frame: frame.clamp(0.0, 1.0),
    })
}
