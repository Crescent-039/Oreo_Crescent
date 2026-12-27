//! Read-only offline probes. All text is borrowed for this callback only.
//! No observer is installed in the ordinary match or network lanes.
use super::ObservedEvent;

pub trait FrameObserver {
    fn event(&mut self, event: ObservedEvent);
    fn damage(&mut self, _phase: ObservedDamage<'_>) {}
}

// Existing event-only callers don't need to allocate a second sink.
impl<F: FnMut(ObservedEvent)> FrameObserver for F {
    fn event(&mut self, event: ObservedEvent) {
        self(event);
    }
}

/// Stages surrounding the *actual* health write. These are callbacks from
/// the receiver, not extra module events. A blocked receiver may have no
/// decision and no write, a heal has no TakeDamage decision, and a positive
/// decision may be capped at the target's remaining health.
#[derive(Clone, Copy, Debug)]
pub enum ObservedDamage<'a> {
    Detonated(ObservedDetonation<'a>),
    Received(ReceivedDamage<'a>),
    Decided {
        target: u64,
        before_scripts: i32,
        script_answer: Option<i32>,
        before_cap: i32,
    },
    Written {
        target: u64,
        health: i32,
        overkill_percent: Option<i64>,
    },
}

/// Snapshotted after the incoming gates, before the object HP transaction.
/// Names of the source/target are read while both can still be resolved.
/// Verses describes the target's bound armor, not necessarily the factor
/// applied (ignore defenses, relative damage and immunity can bypass it).
#[derive(Clone, Copy, Debug, serde::Serialize)]
#[serde(tag = "kind", rename = "damage", rename_all = "camelCase")]
pub struct ReceivedDamage<'a> {
    #[serde(rename = "receiverTick")]
    pub tick: u64,
    #[serde(rename = "receiverBinaryFrame")]
    pub binary_frame: u32,
    #[serde(rename = "subject")]
    pub target: u64,
    pub target_type: Option<&'a str>,
    #[serde(rename = "other")]
    pub attacker: Option<u64>,
    pub attacker_type: Option<&'a str>,
    pub cell: [u16; 2],
    pub warhead: Option<&'a str>,
    pub armor: Option<&'a str>,
    pub armor_slot: Option<usize>,
    #[serde(rename = "versesForArmor")]
    pub verses: Option<f64>,
    pub distance_leptons: i32,
    pub ignore_defenses: bool,
    pub entry_packet: i32,
    pub before_shield: i32,
    pub shield_remainder: Option<i32>,
    pub incoming_answer: Option<i32>,
    pub after_incoming: i32,
    pub unkillable: bool,
    pub receiver_input: i32,
    pub readiness: Option<i32>,
    pub invulnerable: bool,
    pub psychedelic: Option<i32>,
    pub admitted: bool,
    pub kernel: i32,
    #[serde(rename = "healthBefore")]
    pub health: i32,
}

/// Direct evidence from the detonating projectile. Its installed weapon may
/// differ from the firer's current slot and may be absent. The requested
/// target is not necessarily one of the area-damage recipients.
#[derive(Clone, Copy, Debug, serde::Serialize)]
#[serde(tag = "kind", rename = "detonation", rename_all = "camelCase")]
pub struct ObservedDetonation<'a> {
    pub projectile: u64,
    pub subject: Option<u64>,
    pub other: Option<u64>,
    pub cell: [u16; 2],
    pub impact: [i32; 3],
    pub weapon: Option<&'a str>,
    pub projectile_type: Option<&'a str>,
    pub warhead: Option<&'a str>,
    pub weapon_damage: Option<i32>,
    pub base_damage: i32,
    pub area_damage: i32,
}
