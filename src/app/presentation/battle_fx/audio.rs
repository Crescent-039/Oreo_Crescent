//! Optional one-shots on the same committed clock as a visible effect.
//! The audio registry, mix, listener falloff and player volume remain native.
use super::*;
use crate::audio::events::{GameSoundEvent, SoundEventQueue, SoundSource};
use crate::rules::ruleset::SoundName;

#[derive(Default)]
pub(super) struct Cues {
    last: Option<u64>,
    until: BTreeMap<String, u64>,
    pub sent: u64,
    pub limited: u64,
    pub silent: bool,
}

impl Cues {
    fn accept(&mut self, name: &str, now: u64, cooldown: u32) -> bool {
        let key = name.to_ascii_lowercase();
        if self.until.get(&key).is_some_and(|&end| now < end) {
            self.limited += 1;
            return false;
        }
        self.until
            .insert(key, now.saturating_add(u64::from(cooldown.max(1))));
        self.sent += 1;
        true
    }
}

impl BattleFx {
    /// Called only from committed client ticks, after native audio requests.
    pub(crate) fn sounds(
        &mut self,
        sim: &Simulation,
        player: Option<&str>,
        all: bool,
        queue: &mut SoundEventQueue,
    ) {
        let Some(book) = &self.book else { return };
        let now = self.now;
        if self.audio.silent || self.failed || self.audio.last.replace(now) == Some(now) {
            return;
        }
        self.audio.until.retain(|_, end| *end > now);
        let viewer = player.and_then(|name| sim.interner().get(name));
        let mut active = Vec::new();
        for c in &self.casts {
            if c.start > now || c.stop.is_some() || c.strength <= 0. {
                continue;
            }
            let e = &book.manifest.effects[&c.name];
            let age = now - c.start;
            for cue in &e.sounds {
                if age != u64::from(cue.at) {
                    continue;
                }
                // Screen cues still obey the original event's visibility gate.
                // A purely screen-bound HUD action doesn't have a world pin.
                let anchor = match cue.anchor {
                    oreo_fx::Anchor::Screen => None,
                    oreo_fx::Anchor::Target => {
                        let Some(to) = c.target else { continue };
                        Some(to)
                    }
                    oreo_fx::Anchor::Origin => Some(c.origin),
                };
                let source = if let Some(pin) = anchor {
                    if !sim.fx_visible(pin.xyz, viewer, all) {
                        continue;
                    }
                    let [x, y, z] = pin.xyz;
                    Some(SoundSource::new(
                        crate::util::lepton::absolute_leptons_to_screen(x, y, z),
                        ((x >> 8) as u16, (y >> 8) as u16),
                    ))
                } else {
                    None
                };
                active.push((e.priority, c.serial, cue, source));
            }
        }
        active.sort_by_key(|(priority, serial, _, _)| (std::cmp::Reverse(*priority), *serial));
        let mut room = 8;
        for (_, serial, cue, source) in active {
            if room == 0 {
                self.audio.limited += 1;
                continue;
            }
            if !self.audio.accept(&cue.sound, now, cue.cooldown) {
                continue;
            }
            room -= 1;
            if self.trace {
                log::info!("BattleFX cue={} tick={} cast={}", cue.sound, now, serial);
            }
            queue.push(GameSoundEvent::VocAt {
                sound_id: SoundName::Unlisted(cue.sound.as_str().into()),
                source,
            });
        }
    }
}

#[cfg(all(test, tests_app_presentation))]
mod tests {
    use super::*;
    #[test]
    fn battle_fx_sounds_deduplicate_by_id_and_respect_local_time() {
        let mut audio = Cues::default();
        assert!(audio.accept("Foot", 8, 3));
        assert!(!audio.accept("FOOT", 8, 0));
        assert!(audio.accept("Arc", 8, 0));
        assert!(!audio.accept("arc", 8, 0));
        assert!(!audio.accept("foot", 10, 2));
        assert!(audio.accept("Foot", 11, 0));
        assert_eq!((audio.sent, audio.limited), (3, 3));
    }
}
