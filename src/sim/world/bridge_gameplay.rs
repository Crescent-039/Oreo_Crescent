//! Scripted, synchronous change to the ordinary 3-cell wooden spans written
//! by the map compiler. Use the live receivers for both changes. No second
//! source of truth in script memory, no raw overlay edits.
use super::*;
use crate::sim::bridge_state::{Axis, ordinary};
use crate::sim::world::bridge_orchestrator::BridgeDamageDrivers;

/// Native receivers centre on membership and walk the *whole* run during
/// repair. Reject malformed, crossed or adjacent spans before the first write.
fn admissible(at: impl Fn(CellCoord) -> Option<u8>, cell: CellCoord, repair: bool) -> bool {
    let Some(id) = at(cell) else { return false };
    if !matches!((id, repair), (74..=91, false) | (100 | 101, true)) {
        return false;
    }
    let axis = |id: u8| ordinary::axis(i32::from(id), Family::Low);
    let x_run = axis(id) == Some(Axis::NS);
    let sample = |along: i16, lane: i16| {
        let (dx, dy) = if x_run { (along, lane) } else { (lane, along) };
        at((cell.0.checked_add(dx)?, cell.1.checked_add(dy)?))
    };
    for sign in [-1, 1] {
        let mut distance = 0i16;
        loop {
            let n = sign * distance;
            let Some(mid) = sample(n, 0).filter(|&v| axis(v).is_some()) else {
                return false;
            };
            if axis(mid) != axis(id)
                || [-1, 1].iter().any(|&lane| sample(n, lane) != Some(mid))
                || [-2, 2]
                    .iter()
                    .any(|&lane| sample(n, lane).and_then(axis).is_some())
            {
                return false;
            }
            if (92..=99).contains(&mid) {
                // Each bank ends the run. Repair must not spill into the next bridge.
                if sample(n + sign, 0).and_then(axis).is_some() {
                    return false;
                }
                break;
            }
            if distance >= 511 {
                return false;
            }
            distance += 1;
        }
    }
    true
}

impl BridgeDamageDrivers<'_> {
    /// Apply both scripted changes through the same live publication and
    /// collapse receivers as ordinary damage. Consume this one operation's
    /// driver so that a prior collapse cannot count as this result.
    pub(crate) fn set_low_bridge(mut self, cell: CellCoord, repair: bool) -> Result<bool, String> {
        let (Some(terrain), Some(grid), Some(state)) = (
            self.sim.map.resolved_terrain.as_ref(),
            self.sim.map.overlay_grid.as_ref(),
            self.sim.map.bridge_state.as_ref(),
        ) else {
            return Ok(false);
        };
        if !repair && !state.is_destroyable() {
            return Ok(false);
        }
        let read = |(x, y): CellCoord| {
            let (x, y) = (u16::try_from(x).ok()?, u16::try_from(y).ok()?);
            terrain.cell(x, y)?;
            grid.cell(x, y).overlay_id
        };
        if !admissible(read, cell, repair) {
            return Ok(false);
        }
        if !repair {
            // One hit to crack an intact deck, one more to drop it. A previously
            // damaged deck may already collapse on the first hit.
            for _ in 0..2 {
                if self.apply_damage_to_cell(cell) {
                    break;
                }
            }
            return Ok(self.collapsed());
        }
        let mut live = self.publication();
        let mut host = LiveOrdinary {
            live: &mut live,
            changed: false,
        };
        ordinary_repair::repair(&mut host, cell, Family::Low)?;
        Ok(host.changed)
    }
}

#[cfg(all(test, tests_sim_world_a_b))]
mod tests {
    use super::*;

    #[test]
    fn validates_both_axes_and_all_three_lanes_before_mutation() {
        for (mid, broken, cap) in [(74, 100, 92), (83, 101, 96)] {
            let deck = |(x, y): CellCoord, z| {
                let (along, across) = if mid == 74 { (x, y) } else { (y, x) };
                if !(9..=11).contains(&across) {
                    return None;
                }
                match along {
                    7 => Some(cap + 2),
                    8..=12 => Some(z),
                    13 => Some(cap),
                    _ => None,
                }
            };
            let center = (10, 10);
            let edge = if mid == 74 { (10, 9) } else { (9, 10) };
            let other_edge = if mid == 74 { (12, 11) } else { (11, 12) };
            assert!(admissible(|p| deck(p, mid), center, false));
            assert!(admissible(|p| deck(p, broken), center, true));
            assert!(!admissible(|p| deck(p, mid), center, true));
            assert!(!admissible(|p| deck(p, broken), center, false));
            assert!(!admissible(|p| deck(p, mid), edge, false));
            assert!(!admissible(
                |p| deck(p, broken).filter(|_| p != other_edge),
                center,
                true
            ));
            assert!(!admissible(
                |p| deck(p, mid).filter(|&v| v != cap),
                center,
                false
            ));
        }
    }
}
