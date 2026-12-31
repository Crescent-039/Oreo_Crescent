//! Synchronous voxel and SHP debris emission for warhead impacts.

use super::*;

/// Bullet469D06..469EBA: one budget, then the typed VoxelAnim arm or the
/// MetallicDebris SHP fallback. Both finish constructors synchronously before
/// the outer cluster successor. Stock Smashing/TRexWH use the empty-list arm;
/// an authored Smashing TIRE list uses the same typed selector as Techno deaths.
pub(super) fn emit_warhead_debris(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut crate::sim::intern::StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut crate::sim::rng::SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    receiver_fixture: &ReceiverFixture,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    houses: &mut Houses,
    effect_anims: &EffectAnims,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    detonation: &ProjectileDetonation,
    warhead: &WarheadType,
    out: &mut CombatEmit,
) {
    use crate::sim::voxel_anim::{
        ShpDebrisSource, debris_budget, throw_shp_debris, throw_typed_debris,
    };

    let budget = debris_budget(warhead.min_debris, warhead.max_debris, &mut *rng);
    if budget <= 0 {
        return;
    }
    let mut host = WarheadDebrisHost {
        object_placement_scope_depth,
        substrate: &mut *substrate,
        interner: &mut *interner,
        terrain_objects: &mut *terrain_objects,
        ore_growth_config,
        ore_growth_state: &mut *ore_growth_state,
        session,
        rng: &mut *rng,
        native_unique_ids_slot: &mut *native_unique_ids_slot,
        lifecycle_test_events: &mut *lifecycle_test_events,
        receiver_fixture,
        sounds: &mut *sounds,
        projectiles: &mut *projectiles,
        waves: &mut *waves,
        houses: &mut *houses,
        effect_anims,
        resolved_terrain: &mut *resolved_terrain,
        shared_cell_dummy,
        overlay_grid: &mut *overlay_grid,
        smudge_grid_slot: &mut *smudge_grid_slot,
        dirty_cells: &mut *dirty_cells,
        alpha_shapes: &mut *alpha_shapes,
        rules,
        detonation: *detonation,
        anims: &mut out.effects.explosion_effects,
        voxels: &mut out.effects.voxel_debris,
    };
    let result = if warhead.debris_types.is_empty() {
        throw_shp_debris(
            budget,
            ShpDebrisSource::RulesMetallicDebris,
            rules.general.metallic_debris.len(),
            &mut host,
        )
    } else {
        let types = rules.warhead_debris_types(warhead);
        throw_typed_debris(budget, &types, &warhead.debris_maximums, None, &mut host).map(|_| ())
    };
    if let Err(error) = result {
        // Preserve earlier synchronous births on unsupported authored launch
        // arithmetic, as the existing Techno debris entry does.
        log::debug!("warhead debris stopped outside verified numeric domain: {error}");
    }
}

struct WarheadDebrisHost<'w, 'r> {
    object_placement_scope_depth: u32,
    substrate: &'w mut ObjectSubstrate,
    interner: &'w mut crate::sim::intern::StringInterner,
    terrain_objects: &'w mut TerrainObjectStore,
    ore_growth_config: &'w OreGrowthConfig,
    ore_growth_state: &'w mut OreGrowthState,
    session: &'w ScenarioSession,
    rng: &'w mut crate::sim::rng::SimRng,
    native_unique_ids_slot: &'w mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &'w mut LifecycleTestEvents,
    receiver_fixture: &'w ReceiverFixture,
    sounds: &'w mut FrameChannel<crate::sim::world::SimSoundEvent>,
    projectiles: &'w mut ProjectileStore,
    waves: &'w mut WaveStore,
    houses: &'w mut Houses,
    effect_anims: &'w EffectAnims,
    resolved_terrain: &'w mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &'w SharedCellDummy,
    overlay_grid: &'w mut Option<OverlayGrid>,
    smudge_grid_slot: &'w mut Option<SmudgeGrid>,
    dirty_cells: &'w mut DirtyCells,
    alpha_shapes: &'w mut AlphaShapes,
    rules: &'r RuleSet,
    detonation: ProjectileDetonation,
    anims: &'w mut Vec<ExplosionEffect>,
    voxels: &'w mut Vec<crate::sim::voxel_anim::VoxelDebrisSpawn>,
}

impl crate::sim::voxel_anim::ShpDebrisHost for WarheadDebrisHost<'_, '_> {
    fn rng(&mut self) -> &mut SimRng {
        &mut *self.rng
    }

    fn construct_anim(
        &mut self,
        source: crate::sim::voxel_anim::ShpDebrisSource,
        index: usize,
    ) -> Result<(), crate::util::native_x87::NativeX87Error> {
        debug_assert_eq!(
            source,
            crate::sim::voxel_anim::ShpDebrisSource::RulesMetallicDebris
        );
        //469E50 reads live GetCoords per piece, independently of the
        // impact argument and Inviso-scattered explosion placement.
        let location = bullet_location(&*self.projectiles, &self.detonation).0;
        let coord = crate::sim::anim_class::AnimWorldCoord {
            x: location.x,
            y: location.y,
            z: location.z.wrapping_add(20),
        };
        emit_debris_anim(
            self.object_placement_scope_depth,
            &mut *self.substrate,
            &mut *self.interner,
            &mut *self.terrain_objects,
            self.ore_growth_config,
            &mut *self.ore_growth_state,
            self.session,
            &mut *self.rng,
            &mut *self.native_unique_ids_slot,
            &mut *self.lifecycle_test_events,
            self.receiver_fixture,
            &mut *self.sounds,
            &mut *self.projectiles,
            &mut *self.waves,
            &mut *self.houses,
            self.effect_anims,
            &mut *self.resolved_terrain,
            self.shared_cell_dummy,
            &mut *self.overlay_grid,
            &mut *self.smudge_grid_slot,
            &mut *self.dirty_cells,
            &mut *self.alpha_shapes,
            self.rules,
            self.rules
                .general
                .metallic_debris
                .get(index)
                .map(String::as_str),
            coord,
            self.anims,
        )
    }
}

impl crate::sim::voxel_anim::VoxelDebrisHost for WarheadDebrisHost<'_, '_> {
    fn voxel_origin(&self) -> glam::IVec3 {
        // 469DC3..469DCF queries the live Bullet per constructor. Unlike
        // SHP469E50 it adds no 20; VoxelAnim74950C owns its own 10-lepton lift.
        let coord = bullet_location(&*self.projectiles, &self.detonation).0;
        glam::IVec3::new(coord.x, coord.y, coord.z)
    }

    fn construct_voxel(
        &mut self,
        type_id: crate::rules::voxel_anim_type::VoxelAnimTypeId,
        owner_house: Option<InternedId>,
        origin: glam::IVec3,
    ) -> Result<(), crate::util::native_x87::NativeX87Error> {
        let admit_inline = callbacks_enabled(self.receiver_fixture);
        emit_debris_voxel(
            &mut *self.substrate,
            &*self.interner,
            &mut *self.terrain_objects,
            &mut *self.rng,
            &mut *self.native_unique_ids_slot,
            &mut *self.lifecycle_test_events,
            &mut *self.projectiles,
            &mut *self.waves,
            &*self.resolved_terrain,
            self.smudge_grid_slot.as_ref(),
            &mut *self.alpha_shapes,
            type_id,
            self.rules.voxel_anim_type(type_id),
            owner_house,
            origin,
            admit_inline,
            self.voxels,
            self.rules,
        )
    }
}
