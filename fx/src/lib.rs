//! Offline and client-side contract for BattleFX. No simulation, disk or GPU access.
//! The host owns all file resolution and GPU bindings.
mod motion;
mod shader;
mod validate;
pub use motion::{Envelope, Particle, Sample, directed_frame, playhead, recorded_path, sample};
use serde::{Deserialize, Serialize};
pub use shader::{Shader, compile};
use std::collections::BTreeMap;
pub use validate::{
    Book, Image, Page, capabilities, load, load_at_quality, load_for_play, parse, receipt,
};

pub const MANIFEST: &str = "BattleFX.json";
pub const VERSION: &str = "oreo.fx/1";
pub const MAX_DOCUMENT: usize = 256 * 1024;
pub const MAX_SHADER: usize = 16 * 1024;
pub const MAX_TEXTURE: usize = 16 << 20;
pub const MAX_PIXELS: usize = 24 << 20;
pub const MAX_PAGE_PIXELS: usize = 4 << 20;
pub const MAX_DETAIL_PIXELS: usize = 96 << 20;
pub const MAX_DETAIL_PAGES: usize = 96;
pub const MAX_RESIDENT_PAGES: usize = 4;
pub const MAX_PNG_BYTES: usize = 120 << 20;
pub const MAX_HISTORY: u32 = 64;
pub const MAX_LIVE: usize = 512;
pub const MAX_INSTANCES: usize = 4096;
pub const MAX_PHASES: u8 = 4;
pub const MAX_RADIUS: f32 = 64.0;
pub const MAX_DURATION: u32 = 54_000;

pub fn identifier(s: &str) -> bool {
    (1..=64).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        && !s.starts_with('.')
        && !s.contains("..")
        && !s.ends_with('.')
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Manifest {
    pub schema: String,
    pub materials: BTreeMap<String, Material>,
    pub effects: BTreeMap<String, Effect>,
    #[serde(default)]
    pub bindings: Vec<Binding>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, Default, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "camelCase")]
pub enum Stage {
    Ground,
    Body,
    #[default]
    World,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Blend {
    #[default]
    Alpha,
    Add,
    Multiply,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Material {
    pub shader: String,
    #[serde(default)]
    pub stage: Stage,
    #[serde(default)]
    pub pass: u8,
    #[serde(default)]
    pub blend: Blend,
    #[serde(default)]
    pub texture: Option<String>,
    /// Optional paired normal, density, displacement or lighting planes.
    /// Uses the same atlas grid as the color input.
    #[serde(default)]
    pub auxiliary: Option<String>,
    /// Optional higher resolution image sequence for fx_smooth_image.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<Detail>,
    #[serde(default = "tile")]
    pub atlas: [u32; 2],
    #[serde(default)]
    pub frames: Option<u32>,
}
impl Material {
    pub fn frames(&self) -> u32 {
        self.frames
            .unwrap_or_else(|| self.atlas[0].saturating_mul(self.atlas[1]))
    }
}

/// Each page repeats its last frame in the next page's first tile.
/// Rate is the number of intervals per original frame interval.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Detail {
    pub pages: Vec<String>,
    pub atlas: [u32; 2],
    pub rate: u32,
}
impl Detail {
    /// Input is normalized using the base atlas, including its final hold.
    /// This is also the offline compiler's reference for page boundaries.
    pub fn address(&self, normalized: f32, frames: u32) -> (usize, f32) {
        let stride = self.atlas[0]
            .saturating_mul(self.atlas[1])
            .saturating_sub(1)
            .max(1);
        let at = (normalized * frames as f32).clamp(0., frames.saturating_sub(1) as f32)
            * self.rate as f32;
        let page = ((at as u32 / stride) as usize).min(self.pages.len().saturating_sub(1));
        (page, at - page as f32 * stride as f32)
    }
}

fn tile() -> [u32; 2] {
    [1, 1]
}
fn one() -> f32 {
    1.0
}
fn single() -> u32 {
    1
}
fn size() -> [f32; 2] {
    [1.0; 2]
}
fn radius() -> f32 {
    3.0
}
fn default_duration() -> u32 {
    45
}
fn intensity() -> u8 {
    100
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Lost {
    #[default]
    Stop,
    Fade,
    Detach,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Effect {
    #[serde(default = "default_duration")]
    pub duration: u32,
    #[serde(default = "radius")]
    pub radius: f32,
    #[serde(default = "one")]
    pub strength: f32,
    #[serde(default = "single")]
    pub cycles: u32,
    #[serde(default = "intensity")]
    pub priority: u8,
    #[serde(default)]
    pub parameters: Vec<Parameter>,
    #[serde(default)]
    pub on_lost: Lost,
    #[serde(default)]
    pub sounds: Vec<SoundCue>,
    pub layers: Vec<Layer>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Parameter {
    pub name: String,
    #[serde(default)]
    pub value: f32,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Motion {
    #[default]
    Static,
    Burst,
    Orbit,
    Fly,
    Beam,
    Trail,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Mask {
    #[default]
    None,
    Object,
    Ground,
    Target,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Curve {
    Hold,
    Linear,
    #[default]
    Smooth,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Anchor {
    #[default]
    Origin,
    Target,
    Screen,
}

/// Source time is separate from the logical clock. This is a frame range
/// within one material, not a second animation timer.
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Playback {
    pub fps: f32,
    pub ticks_per_second: f32,
    #[serde(default)]
    pub first: u32,
    #[serde(default)]
    pub length: Option<u32>,
    #[serde(default)]
    pub repeat: bool,
}

fn sector() -> [f32; 2] {
    [0., 360.]
}

/// An optional client-side one-shot, relative to the first effect cycle.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct SoundCue {
    pub sound: String,
    #[serde(default)]
    pub at: u32,
    #[serde(default)]
    pub cooldown: u32,
    #[serde(default)]
    pub anchor: Anchor,
}

#[derive(Clone, Copy, Default, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Sensitivity {
    #[default]
    None,
    Flash,
    Shake,
    Distortion,
}

/// Resolve one marker on the anchor. A named GLB node wins over the
/// flat FLH fallback. Local +Z is the forward vector of a GLB marker.
#[derive(Clone, Copy, Default, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Pivot {
    #[default]
    Body,
    Turret,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Socket {
    #[serde(default)]
    pub node: Option<String>,
    #[serde(default)]
    pub required: bool,
    #[serde(default)]
    pub pivot: Pivot,
    #[serde(default)]
    pub flh: [i32; 3],
    #[serde(default)]
    pub orient: bool,
    #[serde(default)]
    pub directions: Option<u32>,
    #[serde(default)]
    pub first_facing: u8,
    #[serde(default)]
    pub reverse: bool,
}

/// Start, span and stagger are fractions of one cycle. Offset and arc are
/// unzoomed screen pixels. Size and spread are measured in effect radii.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Layer {
    pub material: String,
    #[serde(default)]
    pub socket: Option<Socket>,
    #[serde(default)]
    pub sensitivity: Sensitivity,
    /// Resource priority is on the effect. Order only affects paint order.
    #[serde(default)]
    pub order: i16,
    #[serde(default)]
    pub playback: Option<Playback>,
    #[serde(default)]
    pub fit_screen: bool,
    /// Two layers with the same stream and number of particles can
    /// pair the emissive and translucent portions of a single spray.
    #[serde(default)]
    pub stream: Option<u32>,
    /// Sample prior visible positions, measured in committed match ticks.
    /// A static layer leaves discrete stamps, a beam joins consecutive ones.
    #[serde(default)]
    pub history: Option<u32>,
    #[serde(default = "sector")]
    pub sector: [f32; 2],
    #[serde(default)]
    pub variation: f32,
    #[serde(default)]
    pub turbulence: f32,
    #[serde(default)]
    pub acceleration: [f32; 2],
    #[serde(default)]
    pub bounce: f32,
    #[serde(default)]
    pub anchor: Anchor,
    #[serde(default)]
    pub mask: Mask,
    #[serde(default)]
    pub motion: Motion,
    #[serde(default = "single")]
    pub count: u32,
    #[serde(default)]
    pub start: f32,
    #[serde(default)]
    pub span: Option<f32>,
    #[serde(default)]
    pub stagger: f32,
    #[serde(default)]
    pub scatter: f32,
    #[serde(default)]
    pub spread: f32,
    #[serde(default)]
    pub angle: f32,
    #[serde(default)]
    pub spin: f32,
    #[serde(default)]
    pub align: bool,
    #[serde(default)]
    pub arc: f32,
    #[serde(default)]
    pub drift: [f32; 2],
    #[serde(default)]
    pub offset: [f32; 2],
    #[serde(default = "size")]
    pub size: [f32; 2],
    #[serde(default)]
    pub min_quality: u8,
    #[serde(default)]
    pub fallback: Option<String>,
    #[serde(default)]
    pub curve: Curve,
    #[serde(default)]
    pub tracks: BTreeMap<String, Vec<[f32; 2]>>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Event {
    Start,
    Launch,
    Detonate,
    Fire,
    Weapon,
    Wreck,
    Preview,
    Depart,
    Arrive,
    Strike,
    Shield,
    Transport,
    Projectile,
    Animation,
    Object,
    Signal,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ObjectState {
    /// Inclusive health fraction, for example [0, 0.35].
    #[serde(default)]
    pub health: Option<[f32; 2]>,
    #[serde(default)]
    pub moving: Option<bool>,
    #[serde(default)]
    pub protected: Option<bool>,
    /// Visible entities in the departure phase of a teleport.
    #[serde(default)]
    pub departing: Option<bool>,
}
impl ObjectState {
    pub fn matches(&self, health: f32, moving: bool, protected: bool, departing: bool) -> bool {
        self.health.is_none_or(|[a, b]| (a..=b).contains(&health))
            && self.moving.is_none_or(|v| moving == v)
            && self.protected.is_none_or(|v| protected == v)
            && self.departing.is_none_or(|v| departing == v)
    }
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Binding {
    pub event: Event,
    #[serde(default)]
    pub when: Option<ObjectState>,
    pub effect: String,
    /// Hide this visible standalone native animation only while its exact
    /// replacement has a drawable quad in the current frame.
    #[serde(default)]
    pub replace_native: bool,
    /// Exact section, type or signal. A missing name accepts any.
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub delay: u32,
    #[serde(default)]
    pub cell: Option<[u16; 2]>,
    #[serde(default)]
    pub waypoint: Option<u16>,
    #[serde(default)]
    pub radius: Option<f32>,
    #[serde(default)]
    pub duration: Option<u32>,
    #[serde(default)]
    pub strength: Option<f32>,
    #[serde(default)]
    pub params: BTreeMap<String, f32>,
    #[serde(default)]
    pub seed: Option<u32>,
}

/// Client-only Lua commands. Handles are private to one HUD and never
/// become simulation identifiers or a source of synchronized state.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Op {
    Spawn,
    Update,
    Stop,
    Signal,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Command {
    pub op: Op,
    pub handle: u32,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub position: Option<[i32; 3]>,
    #[serde(default)]
    pub cell: Option<[u16; 2]>,
    #[serde(default)]
    pub waypoint: Option<u16>,
    #[serde(default)]
    pub destination: Option<[i32; 3]>,
    #[serde(default)]
    pub follow: Option<u64>,
    #[serde(default)]
    pub target: Option<u64>,
    #[serde(default)]
    pub seed: Option<u32>,
    #[serde(default)]
    pub duration: Option<u32>,
    #[serde(default)]
    pub radius: Option<f32>,
    #[serde(default)]
    pub strength: Option<f32>,
    #[serde(default)]
    pub params: BTreeMap<String, f32>,
    #[serde(default)]
    pub fade: u32,
}

/// Numeric defaults with the package's parameter order, resolved once per cast.
impl Effect {
    pub fn values(&self, params: &BTreeMap<String, f32>) -> anyhow::Result<[f32; 8]> {
        let mut out = [0.0; 8];
        anyhow::ensure!(
            params
                .keys()
                .all(|k| self.parameters.iter().any(|p| &p.name == k)),
            "unknown effect parameter"
        );
        for (v, spec) in out.iter_mut().zip(&self.parameters) {
            *v = *params.get(&spec.name).unwrap_or(&spec.value);
            anyhow::ensure!(v.abs() <= 65536.0, "parameter out of range");
        }
        Ok(out)
    }
}
#[cfg(test)]
mod tests;
