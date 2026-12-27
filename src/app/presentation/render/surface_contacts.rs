//! Collect marks after draw admission. Draw order alone is insufficient:
//! an enemy can be drawn behind opaque shroud, or an explosion above ground.
use crate::app::match_runtime::state::MatchState;
use crate::app::presentation::instances;
use crate::map::entities::EntityCategory;
use crate::render::landscape::Contact;
use crate::sim::movement::ground_pose::position_world_xy;

pub(super) fn update(
    state: &mut MatchState,
    objects: &super::draw_plan_lowering::PlannedObjects,
    queue: &wgpu::Queue,
) {
    let local = crate::app::input::commands::preferred_local_owner_name(state);
    let Some(surface) = state
        .match_presentation
        .tile_atlas
        .as_mut()
        .and_then(|a| a.landscape.as_mut())
    else {
        return;
    };
    let (Some(rt), Some(frame)) = (state.sim_runtime.presentation(), state.sim_runtime.frame())
    else {
        return;
    };
    let sim = &rt.simulation;
    let Some(terrain) = sim.resolved_terrain() else {
        return;
    };
    let viewer = local.as_deref().and_then(|v| sim.interner().get(v));
    let unrestricted = state.sandbox_full_visibility;
    let contacts = objects.iter().filter_map(|plan| {
        let id = plan.parent.id;
        let (x, y, z, contact) = if let Some([x, y, z]) = plan.effect_anchor {
            let effect = if plan.impact.is_some() {
                Contact::Blast(id, [x, y])
            } else if plan.burns_ground {
                Contact::Fire(id, [x, y])
            } else {
                return None;
            };
            (x, y, z, effect)
        } else {
            let e = frame.object(id)?;
            if e.category() != EntityCategory::Unit
                || e.on_bridge()
                || e.on_carryall
                || e.seen.translucent_fog_concealed
                || e.seen.visual_character == 5
                || !e.is_object_alive()
                || e.is_warped_out()
                || e.is_falling_down()
            {
                return None;
            }
            let [x, y] = position_world_xy(&e.position);
            (x, y, e.place.world_z_leptons, Contact::Wheels(id, [x, y]))
        };
        let (rx, ry) = (
            u16::try_from(x.div_euclid(256)).ok()?,
            u16::try_from(y.div_euclid(256)).ok()?,
        );
        // Always require current sight, even if remembered terrain is visible.
        if !unrestricted
            && (viewer.is_none()
                || instances::translucent_fog_conceals_cell(
                    viewer,
                    Some(sim.fog()),
                    rx,
                    ry,
                    true,
                    Some(terrain),
                ))
        {
            return None;
        }
        let cell = terrain.cell(rx, ry)?;
        let floor =
            crate::util::lepton::ground_height_leptons(cell.level, cell.slope_type, x, y).ok()?;
        (z.abs_diff(floor) <= 48).then_some(contact)
    });
    surface.update(queue, sim.session().binary_frame(), contacts);
}
