//! Presentation-only reads. Never intern a new name for art, use the rules
//! RNG, write to the map, or return stale coordinates for a hidden object.
use super::{InternedId, RuleSet, Simulation, object_seen_by};
use crate::sim::movement::ground_pose::object_get_coords;
use crate::sim::superweapon::invulnerability::is_invulnerable;

#[derive(Clone, Copy, Debug)]
pub struct VisualAnchor {
    pub position: [i32; 3],
    pub generation: i32,
    pub protected: bool,
    pub departing: bool,
    pub projectile: bool,
}

impl crate::sim::game_entity::GameEntity {
    /// A departure can still be drawn. Other uses of the shared warped-out
    /// bit (temporal erasure or building shift) never opt in.
    pub fn fx_departing(&self) -> bool {
        self.chrono_warp().is_some_and(|w| w.is_departing())
            && self.temporal.chain_head().is_none()
            && !self.ares_chronoshifting()
    }
}

impl Simulation {
    pub fn fx_cell(&self, [x, y]: [u16; 2]) -> Option<[i32; 3]> {
        self.resolved_terrain()?.cell(x, y)?;
        Some(crate::sim::superweapon::deck_coords(
            self.resolved_terrain(),
            (x, y),
        ))
    }

    pub fn fx_visible(&self, position: [i32; 3], viewer: Option<InternedId>, all: bool) -> bool {
        let [x, y, _] = position;
        let (Ok(x), Ok(y)) = (u16::try_from(x >> 8), u16::try_from(y >> 8)) else {
            return false;
        };
        if self
            .resolved_terrain()
            .is_none_or(|t| t.cell(x, y).is_none())
        {
            return false;
        }
        all || viewer.is_some_and(|who| {
            self.session.is_observer_house(who)
                || self.fog.shows_objects_to(
                    who,
                    x,
                    y,
                    self.session.game_options().fog_of_war,
                    self.resolved_terrain(),
                )
        })
    }

    pub fn fx_anchor(
        &self,
        rules: &RuleSet,
        id: u64,
        viewer: Option<InternedId>,
        all: bool,
    ) -> Option<VisualAnchor> {
        if let Some(e) = self.substrate.entities.get(id) {
            let departing = e.fx_departing();
            if !e.lifecycle.object_alive()
                || e.lifecycle.in_limbo()
                || (e.is_warped_out() && !departing)
            {
                return None;
            }
            if !all {
                let who = viewer?;
                if !self.session.is_observer_house(who)
                    && (!object_seen_by(
                        &self.interner,
                        &self.session,
                        &self.fog,
                        &self.house_alliances,
                        self.resolved_terrain(),
                        rules,
                        e,
                        who,
                    ) || e.is_disguised_to(
                        who,
                        Some(&self.fog),
                        Some(&self.house_alliances),
                        &self.interner,
                    ))
                {
                    return None;
                }
            }
            let a = object_get_coords(e, self.resolved_terrain());
            return Some(VisualAnchor {
                position: [a.x, a.y, a.z],
                generation: e.native_unique_id(),
                protected: is_invulnerable(e.invulnerability.as_ref(), self.session.binary_frame()),
                departing,
                projectile: false,
            });
        }
        let p = self.projectiles.get(id)?;
        let a = p.position();
        let position = [a.x, a.y, a.z];
        if !p.in_logic_vector() || !self.fx_visible(position, viewer, all) {
            return None;
        }
        Some(VisualAnchor {
            position,
            generation: p.native_unique_id(),
            protected: false,
            departing: false,
            projectile: true,
        })
    }
}
