//! Presentation and offline observations at the receiver boundaries. Read the values already
//! resolved for this hit. Never replay a rule, script, or health transition.
use super::{
    EntityDamageEvent, EntityStore, FrameEffects, ProjectileDetonation, ProjectileTarget,
    RAD_NO_ATTACKER, ResolvedReceiveDamage, RuleSet, ScenarioSession, StringInterner,
};
use crate::sim::world::{ObservedDamage, ObservedDetonation, ReceivedDamage};

pub(super) struct Inputs<'a> {
    pub entities: &'a EntityStore,
    pub names: &'a StringInterner,
    pub session: &'a ScenarioSession,
    pub entry_packet: i32,
    pub shield_remainder: Option<i32>,
    pub incoming_answer: Option<i32>,
    pub post_shield_input: i32,
    pub unkillable_clamp: bool,
    pub receiver_input: i32,
}

// Keep the observation scratch space out of the nested commit_entity frame.
#[inline(never)]
pub(super) fn received(
    effects: &mut FrameEffects<'_>,
    rules: &RuleSet,
    event: &EntityDamageEvent,
    outcome: Option<&ResolvedReceiveDamage>,
    input: Inputs<'_>,
) {
    let Some(resolved) = outcome else { return };
    let target_id = event.target_id;
    let attacker_id = event.attacker_id;
    let Some(target) = input.entities.get(target_id) else {
        return;
    };
    let names = input.names;
    let target_type = names.object_type(target.type_ref(), rules);
    let attacker = (attacker_id != RAD_NO_ATTACKER).then_some(attacker_id);
    let verses = names
        .warhead_type(event.warhead_ref, rules)
        .zip(target_type)
        .map(|(wh, ty)| f64::from_bits(wh.interaction(ty.armor_id()).multiplier().bits()));
    let observed = ReceivedDamage {
        tick: input.session.tick(),
        binary_frame: input.session.binary_frame(),
        target: target_id,
        target_type: names.try_resolve(target.type_ref()),
        attacker,
        attacker_type: attacker
            .and_then(|id| input.entities.get(id))
            .and_then(|unit| names.try_resolve(unit.type_ref())),
        cell: [target.position.rx(), target.position.ry()],
        warhead: names.try_resolve(event.warhead_ref),
        armor: target_type.map(|ty| ty.armor.as_str()),
        armor_slot: target_type.map(|ty| ty.armor_id().index()),
        verses,
        distance_leptons: event.distance_leptons,
        ignore_defenses: event.receiver_flags.ignore_defenses,
        entry_packet: input.entry_packet,
        before_shield: event.damage,
        shield_remainder: input.shield_remainder,
        incoming_answer: input.incoming_answer,
        after_incoming: input.post_shield_input,
        unkillable: input.unkillable_clamp,
        receiver_input: input.receiver_input,
        readiness: resolved.outcome.readiness_damage,
        invulnerable: resolved.outcome.invulnerability_impact_damage.is_some(),
        psychedelic: resolved.outcome.psychedelic_value,
        admitted: resolved.outcome.apply_object_damage,
        kernel: resolved.outcome.hp_delta,
        health: target.health.current(),
    };
    effects.observe_damage(ObservedDamage::Received(observed));
}

#[inline(never)]
pub(super) fn detonated(
    names: &StringInterner,
    effects: &mut FrameEffects<'_>,
    rules: &RuleSet,
    detonation: &ProjectileDetonation,
    cell: [u16; 2],
) {
    let payload = &detonation.payload;
    let weapon = payload.installed_weapon();
    let p = detonation.impact;
    let observation = ObservedDetonation {
        projectile: detonation.projectile_id,
        subject: match detonation.target {
            ProjectileTarget::Entity(id) | ProjectileTarget::Terrain(id) => Some(id),
            _ => None,
        },
        other: (detonation.source_id != 0).then_some(detonation.source_id),
        cell,
        impact: [p.x, p.y, p.z],
        weapon: weapon.and_then(|id| names.try_resolve(id)),
        projectile_type: payload
            .projectile_type()
            .and_then(|id| names.try_resolve(id)),
        warhead: names.try_resolve(payload.warhead),
        weapon_damage: weapon
            .and_then(|id| names.weapon_type(id, rules))
            .map(|w| w.damage),
        base_damage: payload.base_damage,
        area_damage: payload.area_damage(),
    };
    effects.observe_damage(ObservedDamage::Detonated(observation));
}

/// Capture the last usable ground position before death retires the target.
/// The VXL event also applies to aerial vehicles and transports.
pub(super) fn destroyed(
    target: Option<&crate::sim::game_entity::GameEntity>,
    category: super::EntityCategory,
    ground: Option<&super::ResolvedTerrainGrid>,
    tick: u32,
    breakup: Option<crate::rules::overkill::VehicleBreakup>,
    impacts: &mut crate::sim::world::FrameChannel<crate::sim::world::SurfaceImpact>,
    events: &mut crate::sim::world::FrameChannel<crate::sim::world::LifecycleOutput>,
) {
    use super::EntityCategory;
    let Some(e) = target else { return };
    let id = e.stable_id();
    if matches!(category, EntityCategory::Unit | EntityCategory::Structure)
        && !e.in_limbo()
        && !e.on_bridge()
        && !e.is_on_carryall()
        && e.active_tube().is_none()
        && !e.is_warped_out()
        && !e.sinking.is_active()
    {
        let p = crate::sim::movement::ground_pose::object_location(e, ground);
        impacts.emit(crate::sim::world::SurfaceImpact::Wreck {
            id,
            at: [p.x, p.y, p.z],
            kind: e.type_ref(),
            foundation: (category == EntityCategory::Structure)
                .then(|| [e.position.rx(), e.position.ry()]),
        });
    }
    // The damage receiver resolves VXL vehicles and declared GLB models
    // once, independently of eligibility for a wreck on the ground.
    if let Some(mode) = breakup {
        events.emit(crate::sim::world::LifecycleOutput::VoxelVehicleKilled { id, tick, mode });
    }
}

/// A scripted observation is optional. Ground presentation consumes the
/// committed hit even without a gameplay observer, and never replays it.
pub(super) fn impact(
    names: &StringInterner,
    impacts: &mut crate::sim::world::FrameChannel<crate::sim::world::SurfaceImpact>,
    effects: &mut FrameEffects<'_>,
    rules: &RuleSet,
    detonation: &ProjectileDetonation,
    cell: [u16; 2],
) {
    let p = detonation.impact;
    impacts.emit(crate::sim::world::SurfaceImpact::Detonation {
        id: detonation.projectile_id,
        at: [p.x, p.y, p.z],
        weapon: detonation.payload.installed_weapon(),
        warhead: detonation.payload.warhead,
        damage: detonation.payload.base_damage,
    });
    if effects.observing_events() {
        detonated(names, effects, rules, detonation, cell);
    }
}
