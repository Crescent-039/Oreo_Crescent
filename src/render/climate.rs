//! One presentation forecast. CPU consumers, terrain materials and atmospheric
//! filters all sample the same packed state. The timeline uses game ticks,
//! including for soil history and lightning; panning cannot restart the weather.
use crate::map::climate::{Kind, MAX_ZONES, Plan, Profile};
use crate::map::landscape::{Biome, Surface, Weather};
use crate::sim::gameplay_sdk::scene::Lighting;
use bytemuck::{Pod, Zeroable};
use serde::{Deserialize, Serialize};

#[derive(Default, Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Mode {
    #[default]
    Map,
    Off,
    Clear,
    Rain,
    Storm,
    Snow,
    Blizzard,
    Fog,
    Sand,
    Cycle,
}
impl Mode {
    pub const ALL: [Self; 10] = [
        Self::Map,
        Self::Off,
        Self::Clear,
        Self::Rain,
        Self::Storm,
        Self::Snow,
        Self::Blizzard,
        Self::Fog,
        Self::Sand,
        Self::Cycle,
    ];
    pub fn label(self, zh: bool) -> &'static str {
        let (cn, en) = match self {
            Self::Map => ("跟随地图", "Map"),
            Self::Off => ("关闭", "Off"),
            Self::Clear => ("晴朗", "Clear"),
            Self::Rain => ("降雨", "Rain"),
            Self::Storm => ("雷雨", "Storm"),
            Self::Snow => ("降雪", "Snow"),
            Self::Blizzard => ("暴风雪", "Blizzard"),
            Self::Fog => ("浓雾", "Fog"),
            Self::Sand => ("沙尘暴", "Sandstorm"),
            Self::Cycle => ("自动轮换", "Cycle"),
        };
        if zh { cn } else { en }
    }
    fn kind(self) -> Kind {
        match self {
            Self::Map | Self::Off | Self::Clear => Kind::Clear,
            Self::Rain => Kind::Rain,
            Self::Storm => Kind::Storm,
            Self::Snow => Kind::Snow,
            Self::Blizzard => Kind::Blizzard,
            Self::Fog => Kind::Fog,
            Self::Sand => Kind::Sand,
            Self::Cycle => Kind::Cycle,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Controls {
    pub mode: Mode,
    pub strength: f32,
    pub temperature: f32,
    pub angle: f32,
    pub speed: f32,
    pub period: f32,
    pub deposits: f32,
    pub volume: f32,
    pub flashes: f32,
}
impl Default for Controls {
    fn default() -> Self {
        Self {
            mode: Mode::Map,
            strength: 85.,
            temperature: 14.,
            angle: 20.,
            speed: 55.,
            period: 160.,
            deposits: 100.,
            volume: 55.,
            flashes: 60.,
        }
    }
}
impl Controls {
    pub const RANGES: [[f32; 2]; 8] = [
        [0., 100.],
        [-60., 60.],
        [-180., 180.],
        [0., 200.],
        [12., 900.],
        [0., 200.],
        [0., 100.],
        [0., 100.],
    ];
    pub fn values(&self) -> [f32; 8] {
        [
            self.strength,
            self.temperature,
            self.angle,
            self.speed,
            self.period,
            self.deposits,
            self.volume,
            self.flashes,
        ]
    }
    pub fn choose(&mut self, mode: Mode) {
        if self.mode != mode {
            self.mode = mode;
            self.temperature = mode.kind().temperature() as f32;
        }
    }
    pub fn set(&mut self, i: usize, v: f32) {
        let Some([min, max]) = Self::RANGES.get(i).copied() else {
            return;
        };
        let target = match i {
            0 => &mut self.strength,
            1 => &mut self.temperature,
            2 => &mut self.angle,
            3 => &mut self.speed,
            4 => &mut self.period,
            5 => &mut self.deposits,
            6 => &mut self.volume,
            _ => &mut self.flashes,
        };
        *target = if v.is_finite() {
            v.round().clamp(min, max)
        } else {
            Self::default().values()[i]
        };
    }
    pub fn checked(mut self) -> Self {
        for (i, v) in self.values().into_iter().enumerate() {
            self.set(i, v);
        }
        self
    }
    fn deposit_seconds(self, frames: u32) -> f32 {
        frames as f32 / 15. * self.deposits * 0.01
    }
    // Older terrain maps key their surface curves to the calendar. Adjust
    // progress inside each season without advancing the rest of the world.
    fn terrain_tick(self, surface: &Surface, tick: u32) -> u32 {
        if self.deposits == 0. {
            return 0;
        }
        if self.deposits == 100. {
            return tick;
        }
        let speed = f64::from(self.deposits) / 100.;
        if surface.weather != Weather::Seasons {
            return (f64::from(tick) * speed).round() as u32;
        }
        let period = surface.period.max(1);
        let phase = f64::from(tick % period) * 4. / f64::from(period);
        let t = phase.fract();
        let progress = t * speed / (1. - t + t * speed);
        ((phase.floor() + progress) * f64::from(period) * 0.25).round() as u32
    }
    fn profile(self) -> Profile {
        Profile {
            kind: self.mode.kind(),
            strength: self.strength as u8,
            temperature: self.temperature as i16,
            wind: self.angle as i16,
            speed: self.speed as u16,
        }
    }
}

// Every uniform member starts on a vec4 boundary. climate_field.wgsl uses
// the same layout both standalone (group 3) and after the terrain constants.
#[repr(C)]
#[derive(Default, Clone, Copy, Debug, PartialEq, Zeroable, Pod)]
pub(crate) struct Sample {
    pub fall: [f32; 4],   // rain, snow, mist, sand
    pub sky: [f32; 4],    // wind x/y, cloud shadow, thunderstorm
    pub soil: [f32; 4],   // retained water, snowpack, deposited dust, Celsius
    pub motion: [f32; 4], // horizontal drift, vertical drift, flash, air weight
}
#[repr(C)]
#[derive(Default, Clone, Copy, Debug, PartialEq, Zeroable, Pod)]
pub(crate) struct District {
    pub bounds: [f32; 4],
    // Surface history outlasts the timed weather front. Temperature follows
    // the instantaneous front instead. Unstarted zones cannot overwrite it.
    pub coverage: [f32; 4],
    pub air: Sample,
}
#[repr(C)]
#[derive(Default, Clone, Copy, Debug, PartialEq, Zeroable, Pod)]
pub(crate) struct Field {
    pub clock: [f32; 4], // time, region count, particle detail (zero disables), active
    pub style: [f32; 4], // flake size, visibility, speed, melt seconds
    pub color: [f32; 4], // snow saturation, hue, brightness, storm flash setting
    pub base: Sample,
    pub zones: [District; MAX_ZONES],
}

fn smooth(t: f32) -> f32 {
    let f = t.clamp(0., 1.);
    f * f * (3. - 2. * f)
}
fn blend(a: f32, b: f32, f: f32) -> f32 {
    a + (b - a) * f
}
fn mix(a: [f32; 4], b: [f32; 4], t: f32) -> [f32; 4] {
    std::array::from_fn(|i| blend(a[i], b[i], t))
}

impl Sample {
    fn lerp(self, other: Self, t: f32) -> Self {
        Self {
            fall: mix(self.fall, other.fall, t),
            sky: mix(self.sky, other.sky, t),
            soil: mix(self.soil, other.soil, t),
            motion: mix(self.motion, other.motion, t),
        }
    }
    fn from(p: Profile) -> Self {
        let (sn, cs) = (p.wind as f32).to_radians().sin_cos();
        let amount = f32::from(p.strength) * 0.01;
        let temp = f32::from(p.temperature);
        let (mut rain, mut snow, fog, dust, cloud, storm, gust) = match p.kind {
            Kind::Clear | Kind::Cycle => (0., 0., 0., 0., 0.08, 0., 0.25),
            Kind::Rain => (1., 0., 0.12, 0., 0.65, 0., 0.86),
            Kind::Storm => (1.25, 0., 0.24, 0., 1., 1., 1.22),
            Kind::Snow => (0., 1., 0.13, 0., 0.54, 0., 0.62),
            Kind::Blizzard => (0., 1.65, 0.56, 0., 0.84, 0., 1.68),
            Kind::Sand => (0., 0., 0.04, 1., 0.72, 0., 1.44),
            Kind::Fog => (0., 0., 1., 0., 0.17, 0., 0.27),
        };
        let precip = rain + snow;
        if precip > 0. {
            let liquid = smooth((temp + 2.) / 5.);
            rain = precip * liquid;
            snow = precip * (1. - liquid);
        }
        let v = p.speed as f32 * 0.01 * gust;
        Self {
            fall: [rain * amount, snow * amount, fog * amount, dust * amount],
            sky: [sn * v, cs * v, cloud * amount, storm * amount],
            soil: [0., 0., 0., temp],
            motion: [0., 0., 0., 1.],
        }
    }
    pub fn wind(self) -> f32 {
        self.sky[0].hypot(self.sky[1])
    }
}

impl Field {
    pub fn active(&self) -> bool {
        self.clock[3] > 0.5
    }
    pub fn count(&self) -> usize {
        (self.clock[1] as usize).min(MAX_ZONES)
    }
    pub fn sample(&self, xy: [f32; 2]) -> Sample {
        let mut a = self.base;
        for zone in &self.zones[..self.count()] {
            let [x, y, r, feather] = zone.bounds;
            let d = (x - xy[0]).hypot(y - xy[1]);
            let w = smooth((r - d) / feather.max(0.001));
            let local = zone.air;
            let soil =
                std::array::from_fn(|i| blend(a.soil[i], local.soil[i], w * zone.coverage[i]));
            a = a.lerp(local, w * local.motion[3]);
            a.soil = soil;
        }
        a
    }
    /// Only the GPU copy moves between two simulation ticks. Never accumulate
    /// this interpolant into saves, ground history or subsequent frames.
    pub fn at_fraction(mut self, fraction: f32) -> Self {
        let dt = fraction.clamp(0., 1.) / 15.;
        self.clock[0] += dt;
        let n = self.count();
        for s in
            std::iter::once(&mut self.base).chain(self.zones[..n].iter_mut().map(|z| &mut z.air))
        {
            for i in 0..2 {
                s.motion[i] += dt * s.sky[i];
            }
        }
        self
    }
    /// Terrain caches care only about quantized deposits and boundaries.
    pub fn ground(self) -> Self {
        if !self.active() {
            return Self::default();
        }
        // Temperature and its coverage only affect the live atmosphere.
        let deposits = |[wet, snow, dust, _]: [f32; 4]| {
            [wet, snow, dust, 0.].map(|v| (v * 100.).round() * 0.01)
        };
        let convert = |a: Sample| Sample {
            soil: deposits(a.soil),
            motion: [0., 0., 0., 1.],
            ..Default::default()
        };
        let mut out = Self {
            clock: [0., self.clock[1], 1., 1.],
            base: convert(self.base),
            ..Default::default()
        };
        for i in 0..self.count() {
            out.zones[i] = District {
                bounds: self.zones[i].bounds,
                coverage: deposits(self.zones[i].coverage),
                air: convert(self.zones[i].air),
            };
        }
        out
    }
}

fn hash(mut v: u32) -> u32 {
    v ^= v >> 16;
    v = v.wrapping_mul(0x7feb352d);
    v ^= v >> 15;
    v = v.wrapping_mul(0x846ca68b);
    v ^ (v >> 16)
}
// One strike per bounded interval, a finite single flash and delayed thunder.
// No dependence on screen time or viewer position.
fn strike(tick: u32, seed: u32) -> (u32, u32) {
    let cycle = tick / 247;
    let start = (cycle * 247).saturating_add(23 + hash(cycle ^ seed) % 125);
    (cycle, tick.wrapping_sub(start))
}

fn cycle_profile(p: &Plan, i: u32) -> Sample {
    let n = hash(p.seed ^ i);
    let kind = [
        Kind::Clear,
        Kind::Rain,
        Kind::Storm,
        Kind::Fog,
        Kind::Snow,
        if n % 3 == 0 {
            Kind::Snow
        } else {
            Kind::Blizzard
        },
        Kind::Sand,
    ][i as usize];
    let mut s = p.base;
    s.kind = kind;
    s.temperature = (kind.temperature() + p.base.temperature - 14).clamp(-60, 60);
    s.strength = (u32::from(s.strength) * (82 + n % 19) / 100) as u8;
    s.wind = (i32::from(s.wind) + (n % 47) as i32 - 23).clamp(-180, 180) as i16;
    Sample::from(s)
}

fn cycle_fade(p: &Plan) -> f32 {
    (p.transition as f32 * 7. / p.period as f32).clamp(0., 0.85)
}

fn timetable(p: &Plan, tick: u32) -> Sample {
    if !p.enabled {
        return Sample::default();
    }
    let phase = if p.repeat {
        tick % p.period
    } else {
        tick.min(p.period)
    };
    if p.base.kind == Kind::Cycle {
        let len = 7u32;
        let u = phase as f32 * len as f32 / p.period as f32;
        let i = (u.floor() as u32).min(len - 1);
        let at = |i: u32| cycle_profile(p, i);
        let b = if i == len - 1 && !p.repeat {
            i
        } else {
            (i + 1) % len
        };
        let fade = cycle_fade(p);
        if fade == 0. {
            return at(i);
        }
        return at(i).lerp(at(b), smooth((u - i as f32 - 1. + fade) / fade));
    }
    let index = p.steps.partition_point(|&(start, _)| start <= phase);
    let entry = |i: usize| if i == 0 { (0, p.base) } else { p.steps[i - 1] };
    let (start, profile) = entry(index);
    let a = Sample::from(profile);
    if p.steps.is_empty() || (index == p.steps.len() && !p.repeat) {
        return a;
    }
    let (end, next) = p.steps.get(index).copied().unwrap_or((p.period, p.base));
    let transition = (end - start).min(p.transition);
    if transition == 0 || phase < end - transition {
        a
    } else {
        a.lerp(
            Sample::from(next),
            smooth(1. - (end - phase) as f32 / transition as f32),
        )
    }
}

// Integrate each smoothstep analytically. Multiplying the *current* wind by
// match time would make the whole sky race backwards as a front turns.
fn wind_path(p: &Plan, tick: u32, legacy: Option<&Surface>) -> [f32; 2] {
    let seconds = tick as f32 / 15.;
    let seasons = legacy.filter(|s| s.weather == Weather::Seasons);
    if seasons.is_none() && p.base.kind != Kind::Cycle && p.steps.is_empty() {
        let a = legacy
            .and_then(|s| terrain_profile(s, 0))
            .unwrap_or_else(|| Sample::from(p.base));
        return [seconds * a.sky[0], seconds * a.sky[1]];
    }
    let period = seasons.map_or(p.period, |s| s.period);
    let loops = seasons.is_some() || p.repeat;
    let full = if loops { tick / period } else { 0 };
    let elapsed = if loops {
        tick % period
    } else {
        tick.min(period)
    } as f32;
    let mut path = [0., 0.];
    let mut segment = |start: f32, end: f32, fade: f32, a: Sample, b: Sample| {
        let length = end - start;
        let dt = (elapsed - start).clamp(0., length);
        let x = if fade > 0. {
            ((dt - length + fade) / fade).clamp(0., 1.)
        } else {
            0.
        };
        let ab = fade * (0.5 * full as f32 + x * x * x * (1. - 0.5 * x));
        let aa = length * full as f32 + dt - ab;
        for i in 0..2 {
            path[i] += (a.sky[i] * aa + b.sky[i] * ab) / 15.;
        }
    };
    if let Some(s) = seasons {
        let len = period as f32 / 4.;
        for i in 0..4 {
            let at = |j: u32| terrain_profile(s, period * j / 4).unwrap_or_default();
            segment(i as f32 * len, (i + 1) as f32 * len, len, at(i), at(i + 1));
        }
    } else if p.base.kind == Kind::Cycle {
        let len = period as f32 / 7.;
        for i in 0..7 {
            let j = if !loops && i == 6 { i } else { (i + 1) % 7 };
            segment(
                i as f32 * len,
                (i + 1) as f32 * len,
                cycle_fade(p) * len,
                cycle_profile(p, i),
                cycle_profile(p, j),
            );
        }
    } else {
        let (mut t, mut a) = (0, Sample::from(p.base));
        for (end, next) in p.steps.iter().copied() {
            let b = Sample::from(next);
            segment(
                t as f32,
                end as f32,
                (end - t).min(p.transition) as f32,
                a,
                b,
            );
            (t, a) = (end, b);
        }
        let b = if loops { Sample::from(p.base) } else { a };
        segment(
            t as f32,
            period as f32,
            (period - t).min(p.transition) as f32,
            a,
            b,
        );
    }
    if !loops && tick > period {
        let last = timetable(p, period);
        for i in 0..2 {
            path[i] += last.sky[i] * (tick - period) as f32 / 15.;
        }
    }
    path
}
fn zone_level(window: Option<[u32; 3]>, tick: u32, p: &Plan) -> f32 {
    let Some([start, end, fade]) = window else {
        return 1.;
    };
    let t = if p.repeat { tick % p.period } else { tick };
    if t < start || t >= end {
        return 0.;
    }
    if fade == 0 {
        return 1.;
    }
    smooth((t - start).min(end - t) as f32 / fade as f32)
}

#[derive(Default, Clone, Copy, Debug)]
struct Ground {
    wet: f32,
    snow: f32,
    dust: f32,
}
impl Ground {
    fn start(s: Option<&Surface>) -> Self {
        let Some(s) = s else { return Self::default() };
        Self {
            wet: s.moisture as f32 * 0.01,
            snow: s
                .snow
                .unwrap_or(if s.biome == Biome::Tundra { 74 } else { 0 }) as f32
                * 0.01,
            dust: 0.,
        }
    }
    /// First-order wetting, melt runoff, evaporation, dry deposition and wash.
    fn step(&mut self, w: Sample, seconds: f32) {
        let [rain, snow, fog, dust] = w.fall;
        let t = w.soil[3];
        let warmth = ((t + 1.) / 16.).clamp(0., 2.);
        let melt =
            (self.snow * (1. - (-seconds * (0.035 * warmth + rain * 0.056)).exp())).min(self.snow);
        self.snow -= melt;
        self.snow += (1. - self.snow) * (1. - (-0.049 * snow * seconds).exp());
        self.wet = (self.wet + 0.76 * melt).min(1.);
        self.wet += (1. - self.wet) * (1. - (-(rain * 0.11 + fog * 0.002) * seconds).exp());
        self.wet *=
            (-seconds * (0.005 + 0.022 * warmth + 0.045 * dust) * (1. - rain.clamp(0., 1.))).exp();
        self.dust += (1. - self.dust) * (1. - (-0.052 * dust * seconds).exp());
        self.dust *= (-seconds * (0.005 + rain * 0.20 + snow * 0.06)).exp();
    }
    fn store(self, air: &mut Sample) {
        air.soil[..3].copy_from_slice(&[self.wet, self.snow, self.dust]);
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Cue {
    pub light: Lighting,
    pub elapsed: u32,
    pub duration: u32,
    pub cinematic: bool,
}
impl Cue {
    fn atmosphere(self) -> bool {
        let l = self.light;
        l.snow
            .or(l.rain)
            .or(l.fog)
            .or(l.storm)
            .or(l.sand)
            .or(l.temperature)
            .is_some()
    }
    fn apply(self, a: &mut Sample, controls: Controls) {
        let l = self.light;
        let mut b = *a;
        let amount = smooth((self.duration.saturating_sub(self.elapsed) as f32 / 12.).min(1.));
        let rain = l.rain.unwrap_or_else(|| l.storm.unwrap_or(0.));
        let snow = l.snow.unwrap_or(0.);
        if l.rain.or(l.snow).or(l.sand).or(l.storm).or(l.fog).is_some() {
            b.fall = [rain, snow, l.fog.unwrap_or(0.), l.sand.unwrap_or(0.)];
            b.sky[3] = l.storm.unwrap_or(0.);
            b.sky[2] = (rain * 0.6 + snow * 0.42 + b.fall[3] * 0.45 + b.sky[3] * 0.4).clamp(0., 1.);
            let (sn, cs) = l.wind.to_radians().sin_cos();
            b.sky[0] = sn * l.speed;
            b.sky[1] = cs * l.speed;
            for i in 0..2 {
                b.motion[i] = a.motion[i] + (b.sky[i] - a.sky[i]) * self.elapsed as f32 / 15.;
            }
        }
        let temp = l.temperature.unwrap_or(if snow > rain { -7. } else { 14. });
        b.soil[3] = temp;
        if l.temperature.is_some() {
            let total = b.fall[0] + b.fall[1];
            let liquid = smooth((temp + 2.) / 5.);
            b.fall[0] = total * liquid;
            b.fall[1] = total * (1. - liquid);
        }
        // A shot may be paused or skipped. Restore from elapsed scene time,
        // without polluting the persistent map recipe or a user's tuning.
        let mut g = Ground {
            wet: a.soil[0],
            snow: a.soil[1],
            dust: a.soil[2],
        };
        g.step(b, controls.deposit_seconds(self.elapsed));
        g.store(&mut b);
        *a = a.lerp(b, amount);
    }
}

fn terrain_profile(s: &Surface, tick: u32) -> Option<Sample> {
    // Wind integration uses this profile at every seasonal boundary. Computing
    // the precipitation front is only necessary for the current instant.
    let fixed = |kind| {
        let mut profile = Profile::new(kind);
        let wind = u16::from(s.wind);
        profile.speed = match kind {
            Kind::Storm | Kind::Blizzard | Kind::Sand => wind.max(profile.speed),
            _ => wind,
        };
        Sample::from(profile)
    };
    match s.weather {
        Weather::Clear => None,
        Weather::Rain => Some(fixed(Kind::Rain)),
        Weather::Snow => Some(fixed(Kind::Snow)),
        Weather::Storm => Some(fixed(Kind::Storm)),
        Weather::Blizzard => Some(fixed(Kind::Blizzard)),
        Weather::Sandstorm => Some(fixed(Kind::Sand)),
        Weather::Seasons => {
            let v = super::landscape::terrain_phase(s, tick);
            let i = (v as usize).min(3);
            let kinds = [Kind::Clear, Kind::Rain, Kind::Snow, Kind::Rain, Kind::Clear];
            Some(fixed(kinds[i]).lerp(fixed(kinds[i + 1]), smooth(v - i as f32)))
        }
    }
}

fn from_terrain(s: &Surface, tick: u32) -> Option<Sample> {
    let mut air = terrain_profile(s, tick)?;
    if matches!(s.weather, Weather::Rain | Weather::Snow | Weather::Seasons) {
        let [rain, snow] = super::landscape::terrain_precipitation(s, tick);
        air.fall = [rain, snow, rain * 0.12 + snow * 0.13, 0.];
        air.sky[2] = f32::from(s.clouds) / 100.;
    }
    Some(air)
}

#[derive(Default)]
pub(crate) struct Climate {
    plan: Option<Plan>,
    field: Field,
    tick: u32,
    seed: u32,
    attempted: bool,
    terrain_muted: bool,
    previous: Option<(u32, Controls, f32)>,
}

impl Climate {
    pub fn new(plan: Option<Plan>) -> Self {
        Self {
            terrain_muted: plan.as_ref().is_some_and(|p| !p.enabled),
            plan,
            ..Self::default()
        }
    }
    pub fn plan(&self) -> Option<&Plan> {
        self.plan.as_ref()
    }
    pub(crate) fn field(&self) -> &Field {
        &self.field
    }

    // Some(default) suppresses built-in precipitation when weather is explicitly
    // off. None leaves maps without a weather renderer their terrain fallback.
    pub(super) fn terrain_air(&self) -> Option<Sample> {
        (self.terrain_muted || self.field.active()).then_some(self.field.base)
    }

    pub(crate) fn strike_phase(&self) -> (u32, u32) {
        strike(self.tick, self.seed)
    }

    /// A map can request weather after an initially empty frame. An unsuccessful
    /// setup must never trigger a shader reload every subsequent frame.
    pub(crate) fn begin_effects_setup(&mut self, surface: Option<&Surface>) -> bool {
        if self.attempted || !self.requested(surface) {
            return false;
        }
        self.attempted = true;
        true
    }

    fn requested(&self, surface: Option<&Surface>) -> bool {
        self.plan.as_ref().map_or_else(
            || surface.is_some_and(|s| s.weather != Weather::Clear),
            |p| p.enabled,
        )
    }

    pub fn update(
        &mut self,
        tick: u32,
        surface: Option<&Surface>,
        controls: Controls,
        detail: f32,
        scene: Option<Cue>,
    ) {
        let c = controls.checked();
        let key = (tick, c, detail);
        if scene.is_none() && self.previous == Some(key) {
            return;
        }
        self.previous = scene.is_none().then_some(key);
        self.field = Field::default();
        let cue = scene.filter(|c| c.atmosphere());
        self.terrain_muted = detail <= 0.
            || c.mode == Mode::Off
            || (c.mode == Mode::Map && self.plan.as_ref().is_some_and(|p| !p.enabled));
        if detail <= 0.
            || c.mode == Mode::Off
            || (cue.is_none() && c.mode == Mode::Map && !self.requested(surface))
        {
            return;
        }
        let mut manual = Plan::new(c.mode.kind());
        manual.period = (c.period * 15.) as u32;
        manual.transition = (manual.period / 15).clamp(10, 160);
        manual.base = c.profile();
        let source = self
            .plan
            .as_ref()
            .filter(|p| p.enabled && c.mode == Mode::Map);
        let legacy = source.is_none() && c.mode == Mode::Map && self.requested(surface);
        let p = source.unwrap_or(&manual);
        let time = tick.saturating_add(cue.filter(|s| s.cinematic).map_or(0, |s| s.elapsed));
        self.tick = time;
        self.seed = p.seed;
        let (_, age) = strike(time, p.seed);
        let flash = if age > 9 {
            0.
        } else {
            (-0.43 * age as f32).exp()
        };
        let mut field = Field {
            clock: [time as f32 / 15., p.zones.len() as f32, detail, 1.],
            style: [1., 1., 1., 0.5],
            color: [1., 0., 1., c.flashes * 0.01],
            ..Default::default()
        };
        field.base = if legacy {
            let s = surface.unwrap();
            let w = super::landscape::climate(s, c.terrain_tick(s, tick));
            let mut a = from_terrain(s, tick).unwrap_or_default();
            a.soil[0] = w.wet as f32 * 0.01;
            a.soil[1] = w.snow as f32 * 0.01;
            a
        } else {
            timetable(p, tick)
        };
        field.base.motion[..2].copy_from_slice(&wind_path(p, time, surface.filter(|_| legacy)));
        field.base.motion[2] = flash;
        for (i, z) in p.zones.iter().enumerate() {
            let mut air = Sample::from(z.climate);
            air.motion[0] = air.sky[0] * field.clock[0];
            air.motion[1] = air.sky[1] * field.clock[0];
            air.motion[2] = flash;
            air.motion[3] = zone_level(z.window, tick, p);
            field.zones[i] = District {
                bounds: [
                    z.center[0] as f32 + 0.5,
                    z.center[1] as f32 + 0.5,
                    z.radius as f32,
                    z.feather as f32,
                ],
                coverage: [air.motion[3]; 4],
                air,
            };
        }
        // The terrain palette has its own seasonal wetness and snow curves.
        // Sand has no such curve. Reuse the same bounded deposition model as
        // an explicit sand front, including the rate and pause controls.
        if !legacy || surface.is_some_and(|s| s.weather == Weather::Sandstorm) {
            let mut ground = [Ground::start(surface); MAX_ZONES + 1];
            // A bounded two-minute history, independent of time spent looking at
            // any cell. Integrate shorter intervals at both ends of the window.
            let mut start = tick.saturating_sub(1800);
            while start < tick {
                let end = start.saturating_add(30 - start % 30).min(tick);
                let dt = c.deposit_seconds(end - start);
                let sample_at = start + (end - start) / 2;
                let a = if legacy {
                    field.base
                } else {
                    timetable(p, sample_at)
                };
                ground[0].step(a, dt);
                for (i, z) in p.zones.iter().enumerate() {
                    // Keep deposits after the front recedes, blending back to
                    // the live background over the final 20 s of retained time.
                    let recent = zone_level(z.window, sample_at, p)
                        * smooth((1800 - (tick - sample_at)) as f32 / 300.);
                    for channel in &mut field.zones[i].coverage[..3] {
                        *channel = channel.max(recent);
                    }
                    let mut local = a;
                    for (j, layer) in p.zones[..=i].iter().enumerate() {
                        let [x, y, r, f] = field.zones[j].bounds;
                        let d = (x - z.center[0] as f32 - 0.5).hypot(y - z.center[1] as f32 - 0.5);
                        let weight =
                            smooth((r - d) / f.max(0.001)) * zone_level(layer.window, sample_at, p);
                        local = local.lerp(field.zones[j].air, weight);
                    }
                    ground[i + 1].step(local, dt);
                }
                start = end;
            }
            ground[0].store(&mut field.base);
            for i in 0..p.zones.len() {
                ground[i + 1].store(&mut field.zones[i].air);
            }
        }
        if let Some(scene) = cue {
            scene.apply(&mut field.base, c);
            field.style[0] = scene.light.size;
            field.style[2] = scene.light.speed;
            for z in &mut field.zones[..p.zones.len()] {
                scene.apply(&mut z.air, c);
            }
        }
        self.field = field;
    }
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;
    fn world(lines: &str) -> Climate {
        Climate::new(Plan::parse(&IniFile::from_str(&format!("[OreoWeather]\n{lines}\n"))).unwrap())
    }
    #[test]
    fn weather_setup_waits_for_a_request_and_only_runs_once_per_map() {
        let rainy = Surface {
            weather: Weather::Rain,
            ..Default::default()
        };
        let mut climate = Climate::new(None);
        assert!(!climate.begin_effects_setup(None));
        assert!(climate.begin_effects_setup(Some(&rainy)));
        assert!(!climate.begin_effects_setup(Some(&rainy)));
        let mut next = world("Mode=Rain");
        assert!(next.begin_effects_setup(None));
        assert!(!next.begin_effects_setup(None));
    }

    #[test]
    fn terrain_precipitation_and_clouds_do_not_change_soil_or_explicit_weather() {
        for weather in [Weather::Rain, Weather::Snow, Weather::Seasons] {
            for season_offset in 0..4 {
                let sample = |precipitation| {
                    let s = Surface {
                        weather,
                        season_offset,
                        precipitation,
                        clouds: precipitation,
                        wind: 0,
                        period: 1440,
                        ..Default::default()
                    };
                    let mut env = Climate::default();
                    env.update(0, Some(&s), Controls::default(), 1., None);
                    env.field.base
                };
                let dry = sample(0);
                let light = sample(35);
                let full = sample(100);
                assert_eq!(dry.fall, [0.; 4]);
                assert_eq!(dry.sky, [0.; 4]);
                assert_eq!(light.sky[2], 0.35);
                assert_eq!(dry.soil, full.soil);
                assert_eq!(light.soil, full.soil);
                let snow =
                    weather == Weather::Snow || (weather == Weather::Seasons && season_offset == 2);
                let channel = usize::from(snow);
                assert!(full.fall[channel] > 0.);
                assert_eq!(full.fall[1 - channel], 0.);
                assert!((light.fall[channel] - 0.35 * full.fall[channel]).abs() < 1e-6);
            }
        }
        let dry = Surface {
            weather: Weather::Snow,
            precipitation: 0,
            ..Default::default()
        };
        let mut plan = world("Mode=Rain");
        plan.update(0, Some(&dry), Controls::default(), 1., None);
        assert!(plan.field.base.fall[0] > 0.);
        let manual = Controls {
            mode: Mode::Snow,
            temperature: -10.,
            ..Default::default()
        };
        plan.update(0, Some(&dry), manual, 1., None);
        assert!(plan.field.base.fall[1] > 0.);
        assert_eq!(plan.field.base.fall[0], 0.);
    }

    #[test]
    fn terrain_extremes_and_initial_season_drive_the_same_climate() {
        let mut s = Surface {
            weather: Weather::Seasons,
            period: 1440,
            season_offset: 2,
            precipitation: 100,
            ..Default::default()
        };
        assert!(from_terrain(&s, 0).unwrap().fall[1] > 0.);
        s.precipitation = 0;
        for (weather, channel) in [
            (Weather::Storm, 0),
            (Weather::Blizzard, 1),
            (Weather::Sandstorm, 3),
        ] {
            s.weather = weather;
            assert!(from_terrain(&s, 0).unwrap().fall[channel] > 0.);
        }
    }

    #[test]
    fn wind_turns_preserve_path_continuity_even_after_many_loops() {
        let mut weather = world("Mode=Rain\nWind=-70\nPeriod=1200\nStep1=600,Snow,95,-6,90,90");
        let c = Controls::default();
        for tick in [599, 600, 1199, 1200, 240508, 240509, 240599, 240600] {
            weather.update(tick, None, c, 1., None);
            let a = weather.field.base;
            weather.update(tick + 1, None, c, 1., None);
            let b = weather.field.base;
            for i in 0..2 {
                assert!(
                    ((b.motion[i] - a.motion[i]) * 15. - (a.sky[i] + b.sky[i]) * 0.5).abs() < 0.025
                );
            }
        }
    }
    #[test]
    fn inactive_regions_cannot_paint_over_other_weather_or_change_temperature() {
        let mut env = world(
            "Mode=Clear\nPeriod=3000\nLoop=no\nZone1=Gate,20,20,10,1,Rain,100,15,0,50\nZone2=Late,25,20,12,3,Snow,100,-20,20,50,401,920,20",
        );
        for t in [400, 700, 925, 2950] {
            env.update(t, None, Default::default(), 1., None);
            let f = env.field;
            let fringe = f.sample([32.5, 20.5]);
            let center = f.sample([25.5, 20.5]);
            if t == 400 || t == 2950 {
                assert_eq!(fringe.soil, f.base.soil);
                assert!(center.soil[0] > 0.85);
            }
            if t == 700 || t == 925 {
                assert!(center.soil[1] > 0.50);
            }
            assert_eq!(center.soil[3], if t == 700 { -20. } else { 15. });
            let interpolated = f.at_fraction(0.75);
            assert_eq!(f.ground(), interpolated.ground());
            assert!(interpolated.clock[0] > f.clock[0]);
            assert_ne!(interpolated.zones[1].air.motion, f.zones[1].air.motion);
            assert_eq!(f.at_fraction(0.), f);
        }
    }
    #[test]
    fn one_map_time_drives_overlapping_fronts_ground_and_audio() {
        let spec = "Mode=Rain\nPeriod=900\nSeed=5\nTransition=40\nStep1=520,Clear,85,15,0,28\nZone1=Ridge,40,60,22,6,Snow,95,-12,-50,80\nZone2=Yard,40,60,8,3,Clear,80,12,0,0,120,700,40";
        let mut a = world(spec);
        let mut b = world(spec);
        for t in 0..=450 {
            a.update(t, None, Default::default(), 1., None);
        }
        b.update(450, None, Default::default(), 1., None);
        assert_eq!(a.field, b.field, "direct load == all frames");
        let at = |x| a.field.sample([x, 60.5]);
        assert_eq!(at(40.5).fall, [0.; 4]);
        assert!(at(52.5).fall[1] > 0.9 && at(52.5).soil[1] > 0.55);
        assert!(at(70.).fall[0] > 0.8 && at(70.).soil[0] > 0.7);
        assert!(at(59.5).fall[1] > 0.3 && at(59.5).fall[0] > 0.3);
        let wet = at(70.).soil[0];
        a.update(521, None, Default::default(), 1., None);
        assert_eq!(a.field.base.fall[0], 0.);
        assert!(a.field.base.soil[0] > 0.5, "still wet after rain stops");
        a.update(750, None, Default::default(), 1., None);
        assert!(a.field.base.soil[0] < wet);
        assert!(a.field.sample([40.5, 60.5]).fall[1] > 0.9);
    }
    #[test]
    fn scene_and_regions_scale_surface_time_without_slowing_the_weather() {
        let mut env = world("Mode=Clear\nZone1=Base,10,10,6,3,Fog,100,12,20,55");
        let surface = Surface {
            moisture: 23,
            snow: Some(18),
            ..Default::default()
        };
        for channel in [0, 1, 2] {
            let cue = Cue {
                light: Lighting {
                    rain: (channel == 0).then_some(1.),
                    snow: (channel == 1).then_some(1.),
                    sand: (channel == 2).then_some(1.),
                    speed: 1.,
                    size: 1.,
                    ..Default::default()
                },
                elapsed: 150,
                duration: 300,
                cinematic: true,
            };
            let mut previous = -1.;
            for deposits in [0., 50., 100., 200.] {
                let controls = Controls {
                    deposits,
                    ..Default::default()
                };
                env.update(0, Some(&surface), controls, 1., Some(cue));
                let field = env.field;
                let mut initial = Ground::start(Some(&surface));
                initial.step(field.base, 10. * deposits / 100.);
                let expected = [initial.wet, initial.snow, initial.dust];
                for air in [field.base, field.zones[0].air] {
                    assert_eq!(air.fall[[0, 1, 3][channel]], 1.);
                    for (actual, target) in air.soil.into_iter().zip(expected) {
                        assert!((actual - target).abs() < 1e-6);
                    }
                }
                assert!(field.base.soil[channel] > previous);
                previous = field.base.soil[channel];
                assert_eq!(field.clock[0], 10.);
            }
        }
    }
    #[test]
    fn scene_override_does_not_change_the_map_and_off_disables_everything() {
        let mut a = world("Mode=Storm\nZone1=Base,10,10,6,3,Fog,100,12,20,55");
        let c = Controls::default();
        a.update(160, None, c, 1., None);
        let raw = a.field;
        let cue = Cue {
            light: Lighting {
                snow: Some(1.),
                size: 1.,
                speed: 1.,
                ..Default::default()
            },
            elapsed: 28,
            duration: 300,
            cinematic: true,
        };
        a.update(160, None, c, 1., Some(cue));
        assert_eq!(a.field.sample([10., 10.]).fall, [0., 1., 0., 0.]);
        a.update(160, None, c, 1., None);
        assert_eq!(raw, a.field);
        a.update(160, None, c, 0., None);
        assert!(!a.field.active());
        a.update(
            160,
            None,
            Controls {
                mode: Mode::Off,
                ..c
            },
            1.,
            Some(cue),
        );
        assert!(!a.field.active());
    }
    #[test]
    fn terrain_sandstorm_deposits_follow_the_same_rate_as_an_explicit_sand_front() {
        let s = Surface {
            weather: Weather::Sandstorm,
            ..Default::default()
        };
        let mut weather = Climate::default();
        let mut explicit = world("Mode=Sand");
        for deposits in [0., 35., 100., 200.] {
            let c = Controls {
                deposits,
                ..Default::default()
            };
            weather.update(420, Some(&s), c, 1., None);
            explicit.update(420, Some(&s), c, 1., None);
            let sample = weather.field.base;
            assert!(sample.fall[3] > 0.);
            assert_eq!(sample.soil, explicit.field.base.soil);
            assert_eq!(sample.soil[2] > 0., deposits > 0.);
        }
    }

    #[test]
    fn terrain_rate_changes_only_the_ground_and_keeps_the_season_boundaries() {
        for weather in [Weather::Rain, Weather::Snow, Weather::Seasons] {
            let surface = Surface {
                moisture: 35,
                precipitation: 100,
                snow: Some(23),
                weather,
                period: 1200,
                ..Default::default()
            };
            let mut env = Climate::default();
            let mut sample = |tick, deposits| {
                let c = Controls {
                    deposits,
                    ..Default::default()
                };
                env.update(tick, Some(&surface), c, 1., None);
                env.field.base
            };
            let start = sample(0, 100.);
            let paused = sample(450, 0.);
            assert_eq!(&paused.soil[..3], &start.soil[..3]);
            let slow = sample(450, 50.);
            let normal = sample(450, 100.);
            let fast = sample(450, 200.);
            for air in [paused, slow, fast] {
                assert_eq!(air.fall, normal.fall);
                assert_eq!(air.motion, normal.motion);
            }
            assert_ne!(slow.soil, normal.soil);
            assert_ne!(fast.soil, normal.soil);
            if weather == Weather::Seasons {
                for tick in [300, 600, 900, 1200] {
                    assert_eq!(sample(tick, 50.).soil, sample(tick, 200.).soil);
                }
            }
        }
    }
    #[test]
    fn terrain_cache_ignores_temperature_but_tracks_deposits_and_extent() {
        let mut env = world("Mode=Clear\nZone1=Base,10,10,6,3,Fog,100,12,20,55");
        env.update(17, None, Controls::default(), 1., None);
        let mut field = env.field;
        let before = field.ground();
        field.base.soil[3] = -17.;
        field.zones[0].air.soil[3] = 31.;
        field.zones[0].coverage[3] = 0.;
        assert_eq!(before, field.ground());
        assert_eq!(field.base.soil[3], -17.);
        field.zones[0].coverage[1] = 0.42;
        assert_ne!(before, field.ground());
        field = env.field;
        field.base.soil[2] += 0.1;
        assert_ne!(before, field.ground());
    }
    #[test]
    fn high_ticks_duplicates_and_invalid_tuner_values_are_bounded() {
        let mut a = Climate::default();
        a.update(15, None, Default::default(), 1., None);
        assert!(!a.field.active());
        for mode in Mode::ALL {
            let c = Controls {
                mode,
                speed: f32::NAN,
                period: 0.,
                temperature: 99.,
                ..Default::default()
            };
            a.update(u32::MAX, None, c, 1., None);
            assert!(
                bytemuck::cast_slice::<_, f32>(&[a.field])
                    .iter()
                    .all(|v| v.is_finite())
            );
        }
    }
}
