//! Private, bounded ambience bus. It shares the normal SFX master, focus,
//! movie and pause gates, but never evicts a voice or consumes a game RNG draw.
//! The presentation layer passes a listener mix. No renderer or world queries.
use super::{
    DecodedAudio, NonZero, Player, SfxChannel, SfxOutputGain, SfxPlayer, VOLUME_SCALE,
    decode_hud_voice, playback,
};
use rodio::{Source, mixer::Mixer};
use std::io::Read;
use std::path::Path;
use std::time::Duration;

#[derive(Default, Copy, Clone)]
pub(crate) struct WeatherMix {
    pub wind: f32,
    pub rain: f32,
    pub dust: f32,
    pub snow: f32,
    pub coast: f32,
    pub storm: f32,
    /// New only during the narrow thunder window following the flash.
    pub strike: Option<u32>,
    pub volume: f32,
}

const FILES: [&str; 6] = [
    "wind.wav",
    "rain.wav",
    "dust.wav",
    "snow.wav",
    "surf.wav",
    "thunder.wav",
];
const MAX_BYTES: u64 = 2 * 1024 * 1024;
const THUNDER: usize = FILES.len() - 1;

fn load(directory: Option<&Path>, name: &str) -> Option<DecodedAudio> {
    let packaged = std::env::current_exe().ok().and_then(|exe| {
        crate::util::platform_dir::packaged_resource_dir(exe.parent()?, "RenderAssets")
    });
    for root in directory
        .map(|d| d.join("RenderAssets"))
        .into_iter()
        .chain(packaged)
    {
        let path = root.join("Weather").join(name);
        let Ok(file) = std::fs::File::open(&path) else {
            continue;
        };
        let mut data = Vec::new();
        if file.take(MAX_BYTES + 1).read_to_end(&mut data).is_ok()
            && data.len() <= MAX_BYTES as usize
            && let Some(clip) = decode_hud_voice(name, &data)
            && clip.samples.len() >= 2
            && clip.samples.len() % 2 == 0
        {
            return Some(clip);
        }
        log::warn!(
            "Weather sound ignored (expected short 16-bit PCM): {}",
            path.display()
        );
    }
    log::warn!("Weather sound unavailable: {name}");
    None
}

/// Stream directly from the shared PCM without filling a second replay buffer.
struct Bed {
    clip: DecodedAudio,
    position: usize,
}
impl Iterator for Bed {
    type Item = f32;
    fn next(&mut self) -> Option<f32> {
        if self.position == self.clip.samples.len() {
            self.position = 0;
        }
        let value = *self.clip.samples.get(self.position)?;
        self.position += 1;
        Some(value)
    }
}
impl Source for Bed {
    fn current_span_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> NonZero<u16> {
        NonZero::new(self.clip.channels).unwrap()
    }
    fn sample_rate(&self) -> NonZero<u32> {
        NonZero::new(self.clip.sample_rate).unwrap()
    }
    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

#[derive(Default)]
pub(super) struct Ambience {
    clips: [Option<Option<DecodedAudio>>; FILES.len()],
    tracks: [Option<Player>; FILES.len()],
    gain: [f32; FILES.len()],
    last_ms: Option<u64>,
    last_strike: Option<u32>,
    duck: f32,
    level: f32,
}

impl Ambience {
    fn start(&mut self, i: usize, mixer: &Mixer, dir: Option<&Path>) {
        let Some(clip) = self.clips[i]
            .get_or_insert_with(|| load(dir, FILES[i]))
            .clone()
        else {
            return;
        };
        let player = Player::connect_new(mixer);
        player.set_volume(0.);
        if i == THUNDER {
            let channels = NonZero::new(clip.channels).unwrap();
            let rate = NonZero::new(clip.sample_rate).unwrap();
            player.append(playback::ClipSource::new(clip.samples, channels, rate));
        } else {
            player.append(Bed { clip, position: 0 });
        }
        if let Some(old) = self.tracks[i].replace(player) {
            old.stop();
        }
    }
    fn apply(&self, master: f32, paused: bool) {
        let bus = master * self.level * (1. - self.duck * 0.69);
        for (i, p) in self.tracks.iter().enumerate() {
            let Some(p) = p else {
                continue;
            };
            p.set_volume(bus * self.gain[i]);
            if paused || bus <= 0. {
                p.pause();
            } else {
                p.play();
            }
        }
    }
    fn stop(&mut self) {
        for p in self.tracks.iter_mut().filter_map(Option::take) {
            p.stop();
        }
        *self = Self::default();
    }
    fn update(
        &mut self,
        mixer: &Mixer,
        dir: Option<&Path>,
        mix: WeatherMix,
        now_ms: u64,
        master: f32,
        paused: bool,
        speaking: bool,
    ) {
        let dt = self
            .last_ms
            .replace(now_ms)
            .map_or(0.04, |last| now_ms.saturating_sub(last) as f32 * 0.001)
            .min(0.25);
        self.level = mix.volume.clamp(0., 1.);
        let strike = mix.strike.filter(|id| Some(*id) != self.last_strike);
        if let Some(id) = strike {
            self.last_strike = Some(id);
        }
        if master <= 0. || paused || self.level <= 0. {
            // No decoding or queuing strikes behind a mute. Resume quiet
            // ambience, not a stale thunderclap, when the user unmutes.
            if !paused && let Some(p) = self.tracks[THUNDER].take() {
                p.stop();
            }
            self.apply(master, paused);
            return;
        }
        let speech = if speaking { 1. } else { 0. };
        let rate = if speaking { 15. } else { 2.5 };
        self.duck += (speech - self.duck) * (1. - (-dt * rate).exp());
        let goals = [
            mix.wind.clamp(0., 1.6) * 0.32,
            mix.rain.clamp(0., 1.3) * 0.74,
            mix.dust.clamp(0., 1.) * 0.52,
            mix.snow.clamp(0., 1.4) * 0.42,
            mix.coast.clamp(0., 1.) * 0.36,
        ];
        for (i, target) in goals.into_iter().enumerate() {
            let f = if target > self.gain[i] { 2.7 } else { 1.6 };
            self.gain[i] += (target - self.gain[i]) * (1. - (-dt * f).exp());
            if self.gain[i] < 0.001 && target < 0.001 {
                self.gain[i] = 0.;
                if let Some(p) = self.tracks[i].take() {
                    p.stop();
                }
            } else if self.tracks[i].is_none() {
                self.start(i, mixer, dir);
            }
        }
        if strike.is_some() && mix.storm > 0.04 {
            self.gain[THUNDER] = mix.storm.clamp(0., 1.) * 0.86;
            self.start(THUNDER, mixer, dir);
        }
        self.apply(master, paused);
    }
}

impl SfxPlayer {
    fn weather_master(&self) -> f32 {
        let scales = self.output_scales();
        if !self.voc_enabled || scales.sound_volume <= 0. || scales.sound_master_linear <= 0 {
            return 0.;
        }
        SfxOutputGain::new(VOLUME_SCALE, SfxChannel::Sound).effective(scales)
    }

    pub(crate) fn set_weather(&mut self, dir: Option<&Path>, mix: Option<WeatherMix>) {
        let Some(mix) = mix else {
            if self.ambience.last_ms.is_some() {
                self.ambience.stop();
            }
            return;
        };
        let master = self.weather_master();
        let paused = self.streams_paused() || self.movie_sounds_suspended;
        let speaking =
            self.eva_stream_busy() || self.hud_voice.as_ref().is_some_and(|v| !v.player.empty());
        self.ambience.update(
            self._device.mixer(),
            dir,
            mix,
            self.now_ms,
            master,
            paused,
            speaking,
        );
    }

    pub(super) fn apply_weather(&self) {
        if self.ambience.last_ms.is_some() {
            self.ambience.apply(
                self.weather_master(),
                self.streams_paused() || self.movie_sounds_suspended,
            );
        }
    }
    pub(super) fn stop_weather(&mut self) {
        self.ambience.stop();
    }
}

#[cfg(all(test, tests_audio))]
mod tests {
    use super::*;
    fn dir() -> &'static Path {
        Path::new(env!("CARGO_MANIFEST_DIR"))
    }
    #[test]
    fn six_assets_decode_and_five_loop_without_dropping_the_seam() {
        for name in FILES {
            let clip = load(Some(dir()), name).unwrap();
            assert_eq!(clip.channels, 2);
            assert_eq!(clip.sample_rate, 24000);
            assert!(clip.samples.len() >= 5 * 48000);
            assert!(clip.samples.iter().all(|v| v.is_finite() && v.abs() < 0.9));
            let n = clip.samples.len();
            if name != "thunder.wav" {
                let mut bed = Bed {
                    clip: clip.clone(),
                    position: n - 1,
                };
                let last = bed.next().unwrap();
                assert_eq!(last, clip.samples[n - 1]);
                assert_eq!(bed.next(), Some(clip.samples[0]));
                assert!((last - clip.samples[0]).abs() < 0.06);
            }
        }
    }
    #[test]
    fn null_sink_handles_mute_pause_ducking_thunder_and_teardown() {
        let (mixer, mut pull) =
            rodio::mixer::mixer(NonZero::new(2).unwrap(), NonZero::new(24000).unwrap());
        mixer.add(rodio::source::Zero::new(
            NonZero::new(2).unwrap(),
            NonZero::new(24000).unwrap(),
        ));
        let mut audio = Ambience::default();
        let mut mix = WeatherMix {
            rain: 1.,
            wind: 0.6,
            dust: 0.8,
            snow: 0.9,
            coast: 0.75,
            storm: 1.,
            volume: 0.55,
            strike: Some(4),
        };
        let run = |a: &mut Ambience, v, ms, vol, pause, talk| {
            a.update(&mixer, Some(dir()), v, ms, vol, pause, talk)
        };
        run(&mut audio, mix, 0, 0., false, false);
        assert!(audio.clips.iter().all(Option::is_none));
        run(&mut audio, mix, 100, 1., false, false);
        assert!(audio.tracks[..THUNDER].iter().all(Option::is_some));
        assert!(audio.tracks[THUNDER].is_none());
        let data = pull.by_ref().take(48000).collect::<Vec<_>>();
        assert!(data.iter().any(|v| v.abs() > 0.002));
        assert!(data.iter().all(|v| v.is_finite() && v.abs() < 1.));
        mix.strike = Some(5);
        run(&mut audio, mix, 500, 1., false, true);
        assert!(audio.tracks[THUNDER].is_some());
        assert!(audio.duck > 0.85);
        run(&mut audio, mix, 600, 1., true, false);
        assert!(audio.tracks.iter().flatten().all(|p| p.is_paused()));
        run(&mut audio, mix, 800, 1., false, false);
        assert!(audio.tracks.iter().flatten().all(|p| !p.is_paused()));
        run(&mut audio, mix, 1000, 0., false, false);
        assert!(audio.tracks[THUNDER].is_none());
        assert!(pull.by_ref().skip(6000).take(6000).all(|v| v == 0.));
        audio.stop();
        assert!(audio.tracks.iter().all(Option::is_none));
        assert!(audio.clips.iter().all(Option::is_none));
    }
}
