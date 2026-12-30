//! The local, bounded part of a cutscene. No executable callbacks, paths,
//! camera transforms or playback times are sent back to the match.
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Stop,
    Movie,
    Guide,
    Radio,
    Focus,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Curve {
    Cut,
    Linear,
    In,
    Out,
    #[default]
    Smooth,
}

impl Curve {
    pub fn apply(self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        match self {
            Self::Cut => {
                if t < 1.0 {
                    0.0
                } else {
                    1.0
                }
            }
            Self::Linear => t,
            Self::In => t * t,
            Self::Out => t * (2.0 - t),
            Self::Smooth => t * t * (3.0 - 2.0 * t),
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Camera {
    pub at: u32,
    /// The map location is also the fallback if an actor disappears.
    pub waypoint: i32,
    #[serde(default)]
    pub follow: u64,
    #[serde(default)]
    pub x: i32,
    #[serde(default)]
    pub y: i32,
    #[serde(default = "hundred")]
    pub zoom: i32,
    /// Interpolate towards the zoom at entry, independent of the local profile.
    #[serde(default, rename = "playerZoom")]
    pub player_zoom: bool,
    #[serde(default)]
    pub curve: Curve,
}

fn hundred() -> i32 {
    100
}

/// Integers throughout so a track can be authored directly in game.json.
/// Omitted properties carry forward, including the shader's named controls.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Weather {
    pub at: u32,
    pub curve: Curve,
    pub bars: Option<i32>,
    pub fade: Option<i32>,
    pub ambient: Option<i32>,
    pub tint: Option<i32>,
    pub shake: Option<i32>,
    pub snow: Option<i32>,
    pub rain: Option<i32>,
    pub fog: Option<i32>,
    pub sand: Option<i32>,
    pub storm: Option<i32>,
    pub temperature: Option<i32>,
    pub wind: Option<i32>,
    pub speed: Option<i32>,
    pub size: Option<i32>,
    pub args: BTreeMap<String, i32>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Scene {
    pub mode: Mode,
    pub frames: u32,
    pub start: Option<u32>,
    pub camera: Vec<Camera>,
    pub weather: Vec<Weather>,
    /// File in the local RenderFilters library. Never inside a campaign.
    pub filter: String,
    /// Visible button used by the long-Escape shortcut.
    pub skip: String,
    /// Hand over the last framing instead of restoring the pre-scene camera.
    pub keep: bool,
}

fn ordered(times: impl Iterator<Item = u32>, frames: u32) -> bool {
    let mut last = None;
    for t in times {
        if t > frames || last.map_or(t != 0, |v| t <= v) {
            return false;
        }
        last = Some(t);
    }
    true
}

impl Scene {
    pub fn validate(&self) -> Result<(), String> {
        // One local target jump. It must not have a lifetime or alter another
        // plug-in's filter, zoom or story clock.
        if self.mode == Mode::Focus {
            return if self.frames == 0
                && self.start.is_none()
                && self.skip.is_empty()
                && !self.keep
                && self.weather.is_empty()
                && self.filter.is_empty()
                && matches!(self.camera.as_slice(), [k] if k.at==0 && k.waypoint>=0
                    && k.follow<=i64::MAX as u64 && k.x==0 && k.y==0 && k.zoom==100 && !k.player_zoom)
            {
                Ok(())
            } else {
                Err("focus requires one zero-time waypoint and an optional owned subject".into())
            };
        }
        if self.mode == Mode::Stop {
            return if self.camera.is_empty() && self.weather.is_empty() && self.filter.is_empty() {
                Ok(())
            } else {
                Err("tracks require a scene mode".into())
            };
        }
        if !(1..=5400).contains(&self.frames)
            || self.camera.len() > 64
            || self.weather.len() > 64
            || !ordered(self.camera.iter().map(|k| k.at), self.frames)
            || !ordered(self.weather.iter().map(|k| k.at), self.frames)
        {
            return Err(
                "scene needs 1..5400 frames, up to 64 increasing keys per track starting at zero"
                    .into(),
            );
        }
        if self.mode == Mode::Radio && !self.camera.is_empty() {
            return Err("radio scenes do not move the camera".into());
        }
        if !self.skip.is_empty() && (self.mode != Mode::Movie || !super::key(&self.skip)) {
            return Err("skip must name a movie button".into());
        }
        if self.camera.iter().any(|k| {
            k.waypoint < 0
                || k.follow > i64::MAX as u64
                || !(-4096..=4096).contains(&k.x)
                || !(-4096..=4096).contains(&k.y)
                || !(50..=400).contains(&k.zoom)
        }) {
            return Err("invalid scene waypoint, actor, offset or zoom".into());
        }
        let file = self.filter.as_str();
        if !file.is_empty()
            && !(file.len() <= 96
                && file.ends_with(".wgsl")
                && !file.starts_with('.')
                && !file.contains("..")
                && file
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)))
        {
            return Err("expected a local WGSL filter name".into());
        }
        let mut args = std::collections::BTreeSet::new();
        for k in &self.weather {
            for (name, v, min, max) in [
                ("ambient", k.ambient, 0, 200),
                ("tint", k.tint, -100, 100),
                ("fade", k.fade, -100, 100),
                ("bars", k.bars, 0, 220),
                ("shake", k.shake, 0, 32),
                ("snow", k.snow, 0, 200),
                ("rain", k.rain, 0, 200),
                ("fog", k.fog, 0, 100),
                ("sand", k.sand, 0, 100),
                ("storm", k.storm, 0, 100),
                ("temperature", k.temperature, -60, 60),
                ("speed", k.speed, 0, 300),
                ("size", k.size, 25, 200),
                ("wind", k.wind, -180, 180),
            ] {
                if v.is_some_and(|n| !(min..=max).contains(&n)) {
                    return Err(format!("scene {name} must be {min}..{max}"));
                }
            }
            if self.mode != Mode::Movie && k.bars.unwrap_or(0) != 0 {
                return Err("letterboxing requires movie mode".into());
            }
            for (id, n) in &k.args {
                args.insert(id.as_str());
                if file.is_empty() || !super::key(id) || !(0..=100).contains(n) || args.len() > 7 {
                    return Err("expected up to seven named filter parameters in 0..100".into());
                }
            }
        }
        Ok(())
    }
}

#[derive(Default, Clone, Copy, Debug)]
pub struct Lighting {
    pub bars: f32,
    pub fade: f32,
    pub ambient: f32,
    pub tint: f32,
    pub shake: f32,
    pub snow: Option<f32>,
    pub rain: Option<f32>,
    pub fog: Option<f32>,
    pub sand: Option<f32>,
    pub storm: Option<f32>,
    pub temperature: Option<f32>,
    pub wind: f32,
    pub speed: f32,
    pub size: f32,
}

pub fn mix(a: f32, b: f32, f: f32) -> f32 {
    a + (b - a) * f
}

/// The curve belongs to the destination. A repeated point is a hold.
fn span<T>(keys: &[T], t: f32, key: impl Fn(&T) -> (u32, Curve)) -> Option<(&T, &T, f32)> {
    let i = keys
        .partition_point(|k| key(k).0 as f32 <= t)
        .saturating_sub(1);
    let a = keys.get(i)?;
    let Some(b) = keys.get(i + 1) else {
        return Some((a, a, 0.0));
    };
    let start = key(a).0;
    let (end, curve) = key(b);
    Some((a, b, curve.apply((t - start as f32) / (end - start) as f32)))
}

impl Scene {
    /// Expand sparse keys once when a shot is accepted, never per pixel or draw.
    pub fn prepare(&mut self) {
        for i in 1..self.weather.len() {
            let (before, after) = self.weather.split_at_mut(i);
            let (a, b) = (&before[i - 1], &mut after[0]);
            b.bars = b.bars.or(a.bars);
            b.fade = b.fade.or(a.fade);
            b.ambient = b.ambient.or(a.ambient);
            b.tint = b.tint.or(a.tint);
            b.shake = b.shake.or(a.shake);
            b.snow = b.snow.or(a.snow);
            b.rain = b.rain.or(a.rain);
            b.fog = b.fog.or(a.fog);
            b.sand = b.sand.or(a.sand);
            b.storm = b.storm.or(a.storm);
            b.temperature = b.temperature.or(a.temperature);
            b.wind = b.wind.or(a.wind);
            b.speed = b.speed.or(a.speed);
            b.size = b.size.or(a.size);
            for (k, &v) in &a.args {
                b.args.entry(k.clone()).or_insert(v);
            }
        }
    }

    pub fn framing(&self, t: f32) -> Option<(&Camera, &Camera, f32)> {
        span(&self.camera, t, |k| (k.at, k.curve))
    }

    pub fn parameter(&self, t: f32, name: &str, base: f32) -> f32 {
        let Some((a, b, f)) = span(&self.weather, t, |k| (k.at, k.curve)) else {
            return base;
        };
        let fraction = |v: &Weather| v.args.get(name).map_or(base, |&n| n as f32 * 0.01);
        mix(fraction(a), fraction(b), f)
    }

    pub fn lighting(&self, t: f32) -> Lighting {
        let neutral = Weather::default();
        let (a, b, f) =
            span(&self.weather, t, |k| (k.at, k.curve)).unwrap_or((&neutral, &neutral, 0.0));
        let tween = |v: Option<i32>, w: Option<i32>, default| {
            mix(v.unwrap_or(default) as f32, w.unwrap_or(default) as f32, f)
        };
        Lighting {
            bars: tween(a.bars, b.bars, 0) * 0.001,
            fade: tween(a.fade, b.fade, 0) * 0.01,
            ambient: tween(a.ambient, b.ambient, 100) * 0.01,
            tint: tween(a.tint, b.tint, 0) * 0.01,
            shake: tween(a.shake, b.shake, 0),
            snow: a.snow.or(b.snow).map(|_| tween(a.snow, b.snow, 0) * 0.01),
            rain: a.rain.or(b.rain).map(|_| tween(a.rain, b.rain, 0) * 0.01),
            fog: a.fog.or(b.fog).map(|_| tween(a.fog, b.fog, 0) * 0.01),
            sand: a.sand.or(b.sand).map(|_| tween(a.sand, b.sand, 0) * 0.01),
            storm: a.storm.or(b.storm).map(|_| tween(a.storm, b.storm, 0) * 0.01),
            temperature: a.temperature.or(b.temperature).map(|_| tween(a.temperature, b.temperature, 14)),
            wind: tween(a.wind, b.wind, 0),
            speed: tween(a.speed, b.speed, 100) * 0.01,
            size: tween(a.size, b.size, 100) * 0.01,
        }
    }
}

#[cfg(all(test, tests_sim_c_g, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn scene_weather_keys_carry_interpolate_and_validate() {
        let mut s: Scene = serde_json::from_value(json!({
            "mode":"movie","frames":180,
            "weather":[{"at":0,"rain":0,"fog":25,"temperature":-6},
                {"at":60,"rain":120,"storm":80,"temperature":14}]
        })).unwrap();
        s.prepare();
        assert_eq!(s.lighting(80.).fog,Some(0.25));
        assert!((s.lighting(30.).rain.unwrap()-0.6).abs()<0.001);
        assert_eq!(s.lighting(30.).temperature,Some(4.));
        s.weather[1].sand=Some(101);
        assert!(s.validate().is_err());
    }

    #[test]
    fn gameplay_sdk_scene_carries_sparse_channels_and_holds_between_cuts() {
        let mut s: Scene = serde_json::from_value(json!({
            "mode":"movie", "frames":120, "filter":"polar-signal.wgsl",
            "camera":[{"at":0,"waypoint":4},{"at":20,"waypoint":7,"curve":"cut"},
                      {"at":60,"waypoint":5,"curve":"in","follow":7}],
            "weather":[{"at":0,"ambient":60,"args":{"veil":75},"snow":140},
                       {"at":20,"bars":120,"ambient":100},
                       {"at":60,"args":{"veil":25},"fade":-100,"curve":"linear"}]
        }))
        .unwrap();
        s.validate().unwrap();
        s.prepare();
        assert_eq!(s.framing(19.99).unwrap().2, 0.);
        assert_eq!(s.framing(20.).unwrap().0.waypoint, 7);
        assert_eq!(s.framing(40.).unwrap().2, 0.25);
        assert_eq!(s.framing(118.).unwrap().0.follow, 7);
        assert!((s.lighting(10.).ambient - 0.8).abs() < 0.001);
        assert_eq!(s.lighting(40.).fade, -0.5);
        assert_eq!(s.lighting(100.).snow, Some(1.4));
        assert!((s.lighting(100.).bars - 0.12).abs() < 0.001);
        assert_eq!(s.parameter(40., "veil", 0.), 0.5);
        assert_eq!(s.parameter(95., "unset", 0.9), 0.9);
        assert_eq!(Scene::default().lighting(0.).ambient, 1.);
        assert!(Scene::default().lighting(0.).snow.is_none());
    }

    #[test]
    fn gameplay_sdk_focus_is_a_jump_without_a_timeline_or_visual_effects() {
        let source = json!({"mode":"focus","camera":[{"at":0,"waypoint":0,"follow":525}]});
        let valid =
            |value| serde_json::from_value::<Scene>(value).is_ok_and(|s| s.validate().is_ok());
        assert!(valid(source.clone()));
        for patch in [
            json!({"frames":10}),
            json!({"filter":"snow.wgsl"}),
            json!({"camera":[]}),
            json!({"weather":[{"at":0,"fade":99}]}),
            json!({"start":50}),
            json!({"camera":[{"at":0,"waypoint":-2}]}),
            json!({"camera":[{"at":0,"waypoint":2,"zoom":90}]}),
            json!({"camera":[{"at":0,"waypoint":2},{"at":1,"waypoint":5}]}),
        ] {
            let mut v = source.clone();
            v.as_object_mut()
                .unwrap()
                .extend(patch.as_object().unwrap().clone());
            assert!(!valid(v));
        }
    }

    #[test]
    fn gameplay_sdk_scene_denies_paths_unsorted_limits_and_radio_camera() {
        for bad in [
            json!({"filter":"../local.wgsl"}),
            json!({"filter":"C:\\bad.wgsl"}),
            json!({"filter":"sub/file.wgsl"}),
            json!({"filter":"payload.bin"}),
            json!({"frames":5401}),
            json!({"frames":0}),
            json!({"skip":"bad/button"}),
            json!({"camera":[{"at":0,"waypoint":1,"zoom":49}]}),
            json!({"camera":[{"at":1,"waypoint":1}]}),
            json!({"camera":[{"at":0,"waypoint":1},{"at":0,"waypoint":1}]}),
            json!({"weather":[{"at":0},{"at":11}]}),
            json!({"weather":[{"at":0,"fade":-101}]}),
            json!({"weather":[{"at":0,"args":{"veil":55}}]}),
            json!({"mode":"guide","weather":[{"at":0,"bars":60}]}),
            json!({"mode":"radio","camera":[{"at":0,"waypoint":1}]}),
        ] {
            let mut fixture = json!({"mode":"movie","frames":10});
            fixture
                .as_object_mut()
                .unwrap()
                .extend(bad.as_object().unwrap().clone());
            assert!(
                serde_json::from_value::<Scene>(fixture.clone())
                    .unwrap()
                    .validate()
                    .is_err(),
                "{fixture}"
            );
        }
        assert!(
            serde_json::from_value::<Scene>(json!({"mode":"movie","frames":20,"path":"foo"}))
                .is_err()
        );
    }
}
