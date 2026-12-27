//! Collect marks after draw admission. Draw order alone is insufficient:
//! an enemy can be drawn behind opaque shroud, or an explosion above ground.
use crate::app::match_runtime::sim_host::SimHost;
use crate::app::presentation::instances;
use crate::map::entities::EntityCategory;
use crate::render::landscape::Contact;
use crate::sim::movement::ground_pose::position_world_xy;

pub(super) fn update(
    surface: &mut crate::render::landscape::Landscape,
    host: &SimHost,
    local: Option<&str>,
    unrestricted: bool,
    objects: &super::draw_plan_lowering::PlannedObjects,
    queue: &wgpu::Queue,
) {
    let (Some(rt), Some(frame)) = (host.presentation(), host.frame()) else {
        return;
    };
    let sim = &rt.simulation;
    let Some(terrain) = sim.resolved_terrain() else {
        return;
    };
    let viewer = local.and_then(|v| sim.interner().get(v));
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
