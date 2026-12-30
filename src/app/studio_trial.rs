//! Observer owned by one private, offline Studio match. The simulation has no
//! read path from the probe, its file system or GPU. Only the staged gameplay
//! harness publishes measurements; missing frames never count as success.
#[cfg(not(target_arch = "wasm32"))]
mod controls;
#[cfg(not(target_arch = "wasm32"))]
mod events;
mod visual;
use anyhow::{Context, Result, ensure};
#[cfg(not(target_arch = "wasm32"))]
pub(super) use controls::Action;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::{Seek, Write},
    path::PathBuf,
};
pub(crate) use visual::Visual;

#[derive(Default)]
pub(super) struct Recorder(Option<Run>);
struct Run {
    #[cfg(not(target_arch = "wasm32"))]
    player: Option<controls::Driver>,
    #[cfg(not(target_arch = "wasm32"))]
    events: events::Evidence,
    dir: PathBuf,
    output: File,
    // The app's normal Main stream is shared with asynchronous audio and UI.
    // Give offline picture tests their own tactical stream. This never seeds
    // the simulation, changes a match request or affects normal Studio play.
    tactical: Option<crate::sim::rng::MainRng>,
    prefix: Option<String>,
    // Package QA has no injected trial plugin. Its exact simulation frame
    // is the clock. Record a hash only on explicitly requested captures.
    package: bool,
    hashes: BTreeMap<u32, String>,
    captures: BTreeSet<u32>,
    visual: bool,
    pending: Option<Box<Visual>>,
    visual_remaining: usize,
    end: u32,
    last: Option<u32>,
    failed: usize,
    #[cfg(not(target_arch = "wasm32"))]
    dialogue: controls::dialogue::Trail,
}

/// Only a local environment flag may expand the normal twelve shots.
/// "1" means the entire short run. A later start skips long pre-rolls.
#[cfg(not(target_arch = "wasm32"))]
fn reel_start(value: &str, end: u32) -> Option<u32> {
    let first = value.parse::<u32>().ok()?;
    (first >= 1 && first <= end && end - first < 900).then_some(first)
}

impl Recorder {
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn begin(&mut self, dir: PathBuf, seed: u32) -> Result<()> {
        let path = dir.join("studio-probe.json");
        ensure!(path.metadata()?.len() <= 128 << 10, "invalid trial file");
        let data: serde_json::Value = serde_json::from_slice(&std::fs::read(&path)?)?;
        let end = data["frames"].as_u64().context("trial frames")?;
        ensure!(
            data["protocol"] == 1 && (1..=18000).contains(&end),
            "unknown trial protocol"
        );
        let prefix = data["plugin"].as_str().map(|s| format!("{s}:trial."));
        let package = data
            .get("package")
            .map(|v| v.as_bool().context("package must be boolean"))
            .transpose()?
            .unwrap_or(false);
        ensure!(
            !package || prefix.is_none(),
            "compiled capture cannot use injected measurements"
        );
        let mut captures = BTreeSet::new();
        for value in data["captures"].as_array().context("trial captures")? {
            let frame = value.as_u64().context("trial capture frame")?;
            ensure!(
                (prefix.is_some() || package)
                    && (1..=end).contains(&frame)
                    && captures.insert(frame as u32)
                    && captures.len() <= 12,
                "invalid trial capture"
            );
        }
        let visual = match data.get("visual") {
            Some(v) => v.as_bool().context("visual must be boolean")?,
            None => false,
        };
        ensure!(
            !visual || (1..=4).contains(&captures.len()),
            "expected 1..4 visual frames"
        );
        let mut player = controls::Driver::parse(&data, end as u32)?;
        // Only an explicit local operator can expand a short, scripted
        // 720p preview. The public probe and its 12-shot limit stay intact.
        if let Ok(flag) = std::env::var("OREO_STUDIO_REEL")
            && let Some(first) = reel_start(&flag, end as u32)
            && (prefix.is_some() || package)
            && player.is_some()
            && data["player"]["size"] == serde_json::json!([1280, 720])
            && !visual
            && !captures.is_empty()
            && captures.iter().all(|&k| k >= first)
            && data["blind"] != true
        {
            captures.extend(first..=end as u32);
        }
        if data["blind"] == true {
            ensure!(
                prefix.is_none() && !visual && !package && captures.is_empty(),
                "blind and authored diagnostic captures are separate"
            );
            player
                .as_mut()
                .context("expected blind driver")?
                .open_player_port(&dir)?;
        }
        self.0 = Some(Run {
            player,
            events: Default::default(),
            visual,
            pending: None,
            visual_remaining: 128 << 20,
            output: File::create_new(dir.join("studio-result.json"))?,
            dir,
            tactical: (!captures.is_empty()).then(|| crate::sim::rng::MainRng::new(seed.into())),
            prefix,
            package,
            hashes: Default::default(),
            captures,
            end: end as u32,
            last: None,
            failed: 0,
            dialogue: Default::default(),
        });
        Ok(())
    }

    /// Start tracking resolved image bytes at the first atlas upload, before
    /// the first scheduled GPU frame. Never enabled in an ordinary session.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn visual_active(&self) -> bool {
        self.0.as_ref().is_some_and(|run| run.visual)
    }

    /// Active only during rendering of one requested diagnostic frame.
    pub(super) fn visual(&mut self) -> Option<&mut Visual> {
        self.0.as_mut()?.pending.as_deref_mut()
    }

    pub(super) fn finish_visual(
        &mut self,
        tick: u32,
        device: &wgpu::Device,
        submission: wgpu::SubmissionIndex,
    ) -> Result<()> {
        if let Some(run) = self.0.as_mut()
            && let Some(probe) = run.pending.take()
        {
            #[cfg(not(target_arch = "wasm32"))]
            let probe = {
                let mut probe = probe;
                // Input dispatch runs after observe and before presentation.
                if let Some(player) = run.player.as_ref() {
                    probe.runtime["inputs"] = events::controls(&player.receipt());
                }
                probe
            };
            probe.finish(
                &run.dir,
                tick,
                device,
                submission,
                &mut run.visual_remaining,
            )?;
        }
        Ok(())
    }

    pub(super) fn tactical_draws(&self) -> Option<crate::sim::rng::MainRngDraws> {
        Some(self.0.as_ref()?.tactical.as_ref()?.draws())
    }

    pub(super) fn needs_single_step(&self) -> bool {
        self.0.as_ref().is_some_and(|r| {
            #[cfg(not(target_arch = "wasm32"))]
            if r.player.is_some() {
                return true;
            }
            !r.captures.is_empty()
        })
    }

    #[cfg(target_arch = "wasm32")]
    pub(super) fn observe(
        &mut self,
        _runtime: Option<&crate::sim::runtime::SimRuntime>,
        _frame: u32,
    ) -> Result<Option<u32>> {
        Ok(None)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn observe(
        &mut self,
        runtime: Option<&crate::sim::runtime::SimRuntime>,
        frame: u32,
    ) -> Result<Option<u32>> {
        let Some(run) = &mut self.0 else {
            return Ok(None);
        };
        run.pending = None;
        let Some(rt) = runtime else { return Ok(None) };
        let sim = &rt.simulation;
        let Some(view) = sim.ext_modules().gameplay_view() else {
            return Ok(None);
        };
        // External progress was polled before the pass. It may be one frame
        // behind this committed world, depending on intervening redraws.
        // Authored probes own their timeline. Inputs, replay and packaged
        // captures without a probe instead follow the committed tick.
        let tick = match &run.prefix {
            None => u32::try_from(sim.session().tick()).context("trial tick overflow")?,
            Some(prefix) => view
                .get(0, &format!("{prefix}frame"))
                .and_then(|n| u32::try_from(n).ok())
                .unwrap_or(0),
        };
        let wanted = run.captures.contains(&tick).then_some(tick);
        let changed = run.dialogue.observe(
            tick,
            view.get(0, "story.radio:page"),
            view.get(0, "story.radio:serial"),
        );
        if let Some(player) = &mut run.player {
            player.tick = tick;
            player.observe_dialogue(&run.dialogue);
            if player.turn_due(tick) {
                player.record_units(sim, tick);
            }
        }
        if run.visual && wanted.is_some() {
            run.pending = Some(Box::default());
        }
        let disabled = view
            .fields(-1)
            .filter(|(k, _)| k.ends_with(":disabled"))
            .count();
        if !changed
            && disabled == run.failed
            && !run.player.as_ref().is_some_and(|d| d.due())
            && (run.last == Some(tick)
                || (run.last.is_some() && wanted.is_none() && tick % 30 != 0 && tick != run.end))
        {
            return Ok(wanted);
        }
        let metrics: BTreeMap<_, _> = view
            .fields(-1)
            .filter(|(key, _)| !key.contains(":cmd.") && !key.contains(":duration."))
            .collect();
        let faults: BTreeMap<_, _> = view.faults().collect();
        let mut samples = BTreeMap::new();
        if let Some(prefix) = &run.prefix {
            for (name, value) in view.fields(0) {
                if let Some(k) = name.strip_prefix(prefix) {
                    samples.insert(k, value);
                }
            }
        }
        if disabled > run.failed {
            log::error!(target:"gameplay","Gameplay plugin suspended at frame {frame}: {faults:?}");
        }
        let rng = sim.rng_views();
        let mut data = serde_json::json!({"protocol":1,"tick":tick,"engineFrame":frame,"samples":samples,
            "scenarioCursor":[rng.scenario.index_a,rng.scenario.index_b],"binaryFrame":sim.session().binary_frame(),
            "profile":metrics,"disabled":disabled,"faults":faults,
            "trace":view.trace().rev().take(20).collect::<Vec<_>>()});
        if !run.dialogue.empty() {
            data["dialogue"] = run.dialogue.value();
        }
        if run.package && !run.captures.is_empty() && wanted.is_some() {
            run.hashes
                .entry(tick)
                .or_insert_with(|| format!("{:016x}", sim.state_hash()));
        }
        if !run.hashes.is_empty() {
            data["captureHashes"] = serde_json::to_value(&run.hashes)?;
        }
        if let Some(player) = &run.player {
            data["player"] = player.receipt();
        }
        if let Some(frame_probe) = run.pending.as_deref_mut() {
            let hash = run
                .hashes
                .get(&tick)
                .cloned()
                .unwrap_or_else(|| format!("{:016x}", sim.state_hash()));
            frame_probe.runtime = run.events.report();
            frame_probe.clock = serde_json::json!({
                "capture": tick, "basis": if run.package {"simulation-tick"} else {"scenario-probe"},
                "externalProgress": frame, "simulationTick":sim.session().tick(),
                "binaryFrame":sim.session().binary_frame(), "visit":frame_probe.runtime["lastVisit"],
                "stateHash":hash, "rulesHash":format!("{:016x}",rt.resources.rules.source_ini_hash())
            });
            frame_probe.runtime["published"] =
                serde_json::json!(view.fields(0).take(256).collect::<BTreeMap<_, _>>());
            frame_probe.runtime["publishedLimited"] =
                serde_json::json!(view.fields(0).nth(256).is_some());
            frame_probe.runtime["sdkNewestFirst"] = data["trace"].clone();
            frame_probe.runtime["traceWrites"] = serde_json::json!(view.trace_writes());
            frame_probe.runtime["inputs"] = serde_json::json!([]);
        }
        let bytes = serde_json::to_vec(&data)?;
        ensure!(bytes.len() <= 1 << 20, "trial observation exceeded 1 MiB");
        run.output.rewind()?;
        run.output.write_all(&bytes)?;
        run.output.set_len(bytes.len() as u64)?;
        run.output.flush()?;
        run.last = Some(tick);
        run.failed = disabled;
        Ok(wanted)
    }

    pub(super) fn complete(
        &mut self,
        tick: u32,
        width: u32,
        height: u32,
        pixels: &[u8],
    ) -> Result<()> {
        use image::ImageEncoder;
        let run = self.0.as_mut().context("inactive Studio trial")?;
        ensure!(
            run.captures.contains(&tick)
                && pixels.len() as u64 == u64::from(width) * u64::from(height) * 4,
            "invalid Studio readback"
        );
        let mut rgba = pixels.to_vec();
        for pixel in rgba.chunks_exact_mut(4) {
            pixel.swap(0, 2);
            pixel[3] = 255;
        }
        let file = File::create_new(run.dir.join(format!("frame-{tick:04}.png")))?;
        image::codecs::png::PngEncoder::new(file).write_image(
            &rgba,
            width,
            height,
            image::ExtendedColorType::Rgba8,
        )?;
        run.captures.remove(&tick);
        log::info!(target:"gameplay","Studio captured frame {tick} at {width}x{height}");
        Ok(())
    }
}

#[cfg(all(test, tests_app, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    fn probe(captures: &[u32], seed: u32) -> Result<(tempfile::TempDir, Recorder)> {
        let dir = tempfile::tempdir()?;
        let text =
            serde_json::json!({"protocol":1, "frames":9, "plugin":"test", "captures":captures});
        std::fs::write(dir.path().join("studio-probe.json"), text.to_string())?;
        let mut record = Recorder::default();
        record.begin(dir.path().to_owned(), seed)?;
        Ok((dir, record))
    }

    #[test]
    fn gameplay_studio_reels_keep_a_bounded_window() {
        assert_eq!(reel_start("1", 900), Some(1));
        assert_eq!(reel_start("1", 901), None);
        assert_eq!(reel_start("281", 1180), Some(281));
        for v in ["0", "-1", "18001", "full", "4294967295"] {
            assert_eq!(reel_start(v, 18000), None);
        }
    }

    #[test]
    fn gameplay_studio_compiled_capture_has_exactly_one_clock() -> Result<()> {
        for (compiled, plugin, valid) in [
            (false, None, false),
            (true, Some("source"), false),
            (true, None, true),
        ] {
            let temp = tempfile::tempdir()?;
            let v = serde_json::json!({"protocol":1,"frames":32,"captures":[12],
                "package":compiled,"plugin":plugin,"visual":true});
            std::fs::write(temp.path().join("studio-probe.json"), v.to_string())?;
            let mut recorder = Recorder::default();
            assert_eq!(recorder.begin(temp.path().to_owned(), 7).is_ok(), valid);
            if valid {
                assert!(recorder.needs_single_step());
                assert!(recorder.tactical_draws().is_some());
            }
        }
        Ok(())
    }

    #[test]
    fn gameplay_studio_tactical_stream_is_local_to_picture_tests() -> Result<()> {
        assert!(Recorder::default().tactical_draws().is_none());
        let (_plain_dir, plain) = probe(&[], 15)?;
        assert!(plain.tactical_draws().is_none() && !plain.needs_single_step());
        let (_a_dir, a) = probe(&[2, 3], 15)?;
        let (_b_dir, b) = probe(&[2, 3], 15)?;
        let (_c_dir, c) = probe(&[2, 3], 16)?;
        let draws = |record: &Recorder| {
            (0..32)
                .map(|_| record.tactical_draws().unwrap().next_u32())
                .collect::<Vec<_>>()
        };
        let first = draws(&a);
        let second = draws(&a);
        assert_ne!(first, second);
        assert_eq!(first, draws(&b));
        assert_eq!(second, draws(&b));
        assert_ne!(first, draws(&c));
        Ok(())
    }

    #[test]
    fn gameplay_studio_only_completes_requested_gpu_frames_once() -> Result<()> {
        for bad in [&[0][..], &[10], &[2, 2]] {
            assert!(probe(bad, 1).is_err());
        }
        let (dir, mut rec) = probe(&[2, 3], 7)?;
        assert!(rec.needs_single_step());
        assert!(rec.complete(1, 1, 1, &[1, 2, 3, 4]).is_err());
        assert!(rec.complete(2, 1, 1, &[1, 2, 3]).is_err());
        rec.complete(2, 1, 1, &[1, 2, 3, 4])?;
        assert!(rec.complete(2, 1, 1, &[5, 6, 7, 8]).is_err());
        assert!(rec.needs_single_step());
        rec.complete(3, 1, 1, &[5, 6, 7, 8])?;
        assert!(!rec.needs_single_step());
        for (n, expected) in [(2, [3, 2, 1, 255]), (3, [7, 6, 5, 255])] {
            let file = dir.path().join(format!("frame-{n:04}.png"));
            assert_eq!(image::open(file)?.to_rgba8().get_pixel(0, 0).0, expected);
        }
        Ok(())
    }
}
