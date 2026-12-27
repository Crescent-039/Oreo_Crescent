//! Offline observations at the receiver boundaries. Read the values already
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
