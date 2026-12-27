//! Collect marks after draw admission. Draw order alone is insufficient:
//! an enemy can be drawn behind opaque shroud, or an explosion above ground.
use crate::app::match_runtime::sim_host::SimHost;
use crate::app::presentation::instances;
use crate::map::entities::EntityCategory;
use crate::render::landscape::Contact;
use crate::rules::locomotor_type::LocomotorKind;
use crate::sim::movement::ground_pose::position_world_xy;

// Allow wheel/impact offsets on sloped ground. Compare to the actual
// local floor, so a high plateau still receives ground impacts.
fn touches_ground(z: i32, floor: i32) -> bool {
    z.abs_diff(floor) <= 48
}

// Intact and damaged low spans and their ramps share ground height.
// Use the live overlay identity, so fallen spans no longer mask the shore.
fn deck(overlay: Option<u8>) -> bool {
    matches!(overlay, Some(74..=99 | 205..=230 | 122..=125 | 233..=236))
}

fn rolls(kind: Option<LocomotorKind>) -> bool {
    matches!(kind, Some(LocomotorKind::Drive | LocomotorKind::Mech))
}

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
                || !rolls(e.locomotor.as_ref().map(|m| m.active_kind()))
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
        if deck(sim.overlay_grid().and_then(|g| g.cell(rx, ry).overlay_id)) {
            return None;
        }
        let floor =
            crate::util::lepton::ground_height_leptons(cell.level, cell.slope_type, x, y).ok()?;
        touches_ground(z, floor).then_some(contact)
    });
    surface.update(queue, sim.session().binary_frame(), contacts);
}

#[cfg(all(test, tests_app_presentation_render))]
mod tests {
    use super::*;

    #[test]
    fn live_spans_filter_all_contacts_and_only_ground_movers_leave_tracks() {
        for id in [74, 88, 99, 122, 125, 205, 224, 230, 233, 236] {
            assert!(deck(Some(id)));
        }
        for id in [24, 73, 100, 101, 204, 231, 232, 237] {
            assert!(!deck(Some(id)));
        }
        assert!(!deck(None));
        assert!(rolls(Some(LocomotorKind::Drive)));
        for kind in [
            LocomotorKind::Hover,
            LocomotorKind::Ship,
            LocomotorKind::Jumpjet,
        ] {
            assert!(!rolls(Some(kind)));
        }
    }

    #[test]
    fn accept_offsets_but_reject_airbursts_and_below_surface_effects() {
        for floor in [-104, 0, 416, 832] {
            for dh in [-48, 0, 48] {
                assert!(touches_ground(floor + dh, floor));
            }
            for dh in [-104, -49, 49, 104, 512] {
                assert!(!touches_ground(floor + dh, floor));
            }
        }
    }
}
