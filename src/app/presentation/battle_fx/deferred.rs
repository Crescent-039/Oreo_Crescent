//! A committed simulation frame can arrive in several client handoffs.
//! Only presentation waits for the tail. Audio, selection and replay keep
//! their original delivery points and never see this copy.
use crate::sim::world::{SimFireEvent, SimFrameOutput, SimSoundEvent};

#[derive(Default)]
pub(super) struct DeferredVisuals {
    notices: Vec<SimSoundEvent>,
    shots: Vec<SimFireEvent>,
}

impl super::BattleFx {
    /// Called once for each handoff, including movie/outcome early returns.
    /// Impacts already stay with the simulation until commit.
    pub(crate) fn collect_visuals(
        &mut self,
        resuming: bool,
        interrupted: bool,
        frame: &mut SimFrameOutput,
    ) -> Option<Vec<SimSoundEvent>> {
        self.deferred_visuals.collect(
            resuming,
            frame.tick.frame_committed,
            // A network interruption retains its continuation even when
            // the output is no longer marked as waiting for peer credit.
            interrupted
                || frame.network_waiting
                || frame.outcome_waiting
                || frame.trigger_movie_waiting
                || frame.network_failure.is_some(),
            &frame.sound_events,
            &mut frame.fire_events,
        )
    }
}

impl DeferredVisuals {
    fn collect(
        &mut self,
        resuming: bool,
        committed: bool,
        suspended: bool,
        notices: &[SimSoundEvent],
        shots: &mut Vec<SimFireEvent>,
    ) -> Option<Vec<SimSoundEvent>> {
        if !resuming || !(committed || suspended) {
            // A stop, abort or new frame cannot inherit unfinished effects.
            self.notices.clear();
            self.shots.clear();
        }
        if committed {
            prepend(&mut self.shots, shots);
            if self.notices.is_empty() {
                // Common case. The caller borrows the original slice.
                return None;
            }
            self.notices.extend_from_slice(notices);
            return Some(std::mem::take(&mut self.notices));
        }
        if suspended {
            // Keep ordinals intact. They are used to seed the effects.
            self.notices.extend_from_slice(notices);
            self.shots.append(shots);
        }
        None
    }
}

fn prepend<T>(prefix: &mut Vec<T>, tail: &mut Vec<T>) {
    if !prefix.is_empty() {
        prefix.append(tail);
        std::mem::swap(prefix, tail);
    }
}

#[cfg(all(test, tests_app_presentation))]
mod tests {
    use super::*;
    use SimSoundEvent::BattleContact;

    fn contact(n: i32) -> SimSoundEvent {
        BattleContact { at: [n, 0, 0] }
    }

    #[test]
    fn handoffs_retain_visual_facts_once_in_original_order() {
        let mut p = DeferredVisuals::default();
        let mut fires = Vec::new();
        let delivery = [contact(7), contact(8)];
        assert!(
            p.collect(false, false, true, &delivery, &mut fires)
                .is_none()
        );
        assert!(p.collect(true, false, true, &[], &mut fires).is_none());
        assert!(
            p.collect(true, false, true, &[contact(9)], &mut fires)
                .is_none()
        );
        let events = p
            .collect(true, true, false, &[contact(10)], &mut fires)
            .unwrap();
        assert!(matches!(&delivery[0], BattleContact { at: [7, 0, 0] }));
        assert_eq!(events.len(), 4);
        for (n, event) in (7..=10).zip(events) {
            assert!(matches!(event,BattleContact{at} if at[0]==n));
        }
        assert!(p.collect(true, true, false, &[], &mut fires).is_none());
        assert!(
            p.collect(false, true, false, &[contact(11)], &mut fires)
                .is_none()
        );
    }

    #[test]
    fn terminal_and_fresh_frames_abandon_suspended_presentation() {
        for terminal in [false, true] {
            let mut p = DeferredVisuals::default();
            let mut fires = Vec::new();
            assert!(
                p.collect(false, false, true, &[contact(5)], &mut fires)
                    .is_none()
            );
            if terminal {
                assert!(p.collect(true, false, false, &[], &mut fires).is_none());
            }
            assert!(
                p.collect(terminal, true, false, &[contact(6)], &mut fires)
                    .is_none()
            );
        }
    }

    #[test]
    fn shots_are_transferred_without_duplication() {
        let mut prefix = vec![17u8, 18];
        let mut tail = vec![20u8];
        prepend(&mut prefix, &mut tail);
        prepend(&mut prefix, &mut tail);
        assert!(prefix.is_empty());
        assert_eq!(tail, [17, 18, 20]);
    }
}
