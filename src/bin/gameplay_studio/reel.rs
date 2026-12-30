//! Explicit local recordings of a private Studio trial. The map, plug-in
//! and JSON request never choose an output directory or increase a quota.
use super::*;

const SIZE: [u32; 2] = [1280, 720];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in super::super) struct Reel {
    pub(super) first: u32,
    last: u32,
}

impl Reel {
    // Match the engine's private OREO_STUDIO_REEL window. Remember the
    // approved interval for collection rather than reading the flag again.
    fn window(flag: &str, last: u32) -> Option<Self> {
        let first = flag.parse::<u32>().ok()?;
        (first > 0 && first <= last && last - first < 900).then_some(Self { first, last })
    }

    pub(super) fn scenario(plan: &Trial) -> Option<Self> {
        let flag = std::env::var("OREO_STUDIO_REEL").ok()?;
        Self::authored(&flag, plan)
    }

    fn authored(flag: &str, plan: &Trial) -> Option<Self> {
        let window = Self::window(flag, plan.frames)?;
        (!plan.visual
            && plan.player.as_ref()?.size == SIZE
            && !plan.captures.is_empty()
            && plan.captures.iter().all(|&tick| tick >= window.first))
        .then_some(window)
    }

    pub(super) fn configure(
        self,
        probe: &mut Value,
        count: u32,
        player: Option<&Script>,
    ) -> Result<()> {
        let player = player.context("a compiled reel needs a scripted player")?;
        ensure!(
            count == self.last + 2
                && probe["plugin"].is_null()
                && probe["visual"] == false
                && probe["blind"] != true
                && player.size == SIZE
                && player
                    .inputs
                    .iter()
                    .all(|e| e.turn.is_none() && e.dialogue.is_none()),
            "a compiled reel requires a private 1280x720 scripted trial"
        );
        // Two trailing ticks are reserved for the final readback. They can
        // neither be requested as input steps nor appear in the sequence.
        player.validate(self.last)?;
        probe["package"] = json!(true);
        probe["frames"] = json!(self.last);
        probe["captures"] = json!([self.last]);
        Ok(())
    }

    pub(in super::super) fn collect(
        self,
        task: &forge::jobs::Task,
        source: &Path,
        output: &Path,
        compiled: Option<(&str, &Value)>,
    ) -> Result<Value> {
        let folder = output.join("Frames");
        fs::create_dir(&folder)?;
        let mut index = Vec::new();
        let mut bytes = 0u64;
        let count = self.last - self.first + 1;
        if let Some((_, hashes)) = compiled {
            ensure!(
                hashes
                    .as_object()
                    .is_some_and(|m| m.len() == count as usize),
                "incomplete compiled reel clock"
            );
        }
        for tick in self.first..=self.last {
            task.check_cancel()?;
            let name = format!("frame-{tick:04}.png");
            let png = read_bounded(&source.join(&name), 4 << 20)?;
            let info = forge::visual::presented(&png)?;
            ensure!(
                info["width"] == SIZE[0] && info["height"] == SIZE[1],
                "unexpected reel dimensions at tick {tick}"
            );
            // The receiver owns both folders. Only publish complete PNGs
            // after checking the header against the fixed recording size.
            image::load_from_memory_with_format(&png, image::ImageFormat::Png)
                .with_context(|| format!("invalid reel frame {tick}"))?;
            let mut row = json!({"tick":tick,"file":name,"sha256":info["sha256"]});
            if let Some((_, hashes)) = compiled {
                let hash = &hashes[tick.to_string()];
                ensure!(
                    hash.as_str()
                        .is_some_and(|s| s.len() == 16 && s.bytes().all(|b| b.is_ascii_hexdigit())),
                    "missing simulation hash at tick {tick}"
                );
                row["stateHash"] = hash.clone();
            }
            bytes += png.len() as u64;
            put_file(&folder, Path::new(&name), &png)?;
            index.push(row);
        }
        let mut summary = json!({
            "first":self.first,"last":self.last,"count":count,"size":SIZE,"bytes":bytes,
            "clock":if compiled.is_some() {"simulation-tick"} else {"scenario-probe"},
            "directory":pretty(&folder),"manifest":pretty(&output.join("reel.json"))
        });
        if let Some((package, _)) = compiled {
            summary["package"] = json!(package);
        }
        let mut manifest = summary.clone();
        manifest["frames"] = Value::Array(index);
        put_file(
            output,
            Path::new("reel.json"),
            &serde_json::to_vec_pretty(&manifest)?,
        )?;
        Ok(summary)
    }
}

impl Workspace {
    /// Called only by a local pack.play after the package and map passed
    /// the standard checks. Reuse the compiled QA runner without injecting
    /// any measurement plug-in or collecting hidden visual debugging data.
    pub(in super::super) fn record_package(
        &mut self,
        id: &str,
        archive: &forge::Package,
        map: &str,
        frames: u32,
        player: Option<&Script>,
        flag: &str,
    ) -> Result<Value> {
        let window = Reel::window(flag, frames)
            .context("OREO_STUDIO_REEL must start a window of 1..900 ticks ending at frames")?;
        let seed = scenario::default_seed();
        let (mut result, tmp) = self.measure_package(
            archive,
            map,
            seed,
            frames + 2,
            player,
            Measurement::Reel(window),
        )?;
        result["id"] = json!(id);
        if result["ok"] != true {
            return Ok(result);
        }
        let artifacts = tempfile::Builder::new()
            .prefix("Reel-")
            .tempdir_in(self.output()?)?;
        let output = artifacts.path();
        let hashes = &result["probe"]["captureHashes"];
        let reel = window.collect(&self.task, tmp.path(), output, Some((id, hashes)))?;
        result["reel"] = reel;
        result["reportFile"] = json!(pretty(&output.join("report.json")));
        let mut report = result.clone();
        report["settings"] = json!({"map":map,"seed":seed,"frames":frames,"player":player});
        put_file(
            output,
            Path::new("report.json"),
            &serde_json::to_vec_pretty(&report)?,
        )?;
        let _ = artifacts.keep();
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn player() -> Script {
        serde_json::from_value(json!({
            "plugin":"camera","size":SIZE,"inputs":[{"frame":1,"op":"move","point":[12,34]}]
        }))
        .unwrap()
    }

    #[test]
    fn studio_reel_source_windows_preserve_authored_shots() -> Result<()> {
        let mut plan = Trial::parse(&serde_json::to_vec(&json!({
            "version":1,"plugin":"lab","map":"sample/breakwater.map","frames":1180,
            "captures":[281,1180],"actors":{"unit":{"owner":"human","type":"MTNK","at":[30,30]}},
            "assertions":[{"frame":3,"actor":"unit","metric":"health","op":"gt","value":0}]
        }))?)?;
        assert_eq!(Reel::authored("281", &plan), None);
        plan.player = Some(player());
        assert_eq!(
            Reel::authored("281", &plan),
            Some(Reel {
                first: 281,
                last: 1180
            })
        );
        for invalid in ["0", "280", "282", "1181", "-1", "4294967295"] {
            assert_eq!(Reel::authored(invalid, &plan), None);
        }
        plan.visual = true;
        assert_eq!(Reel::authored("281", &plan), None);
        plan.visual = false;
        plan.frames = 900;
        plan.captures = vec![1, 900];
        assert!(Reel::authored("1", &plan).is_some());
        plan.captures.clear();
        assert_eq!(Reel::authored("1", &plan), None);
        Ok(())
    }

    #[test]
    fn studio_reel_compiled_probe_reserves_final_readback() -> Result<()> {
        let window = Reel::window("85", 90).unwrap();
        let mut script = player();
        let probe = json!({"frames":92,"plugin":null,"player":script,"visual":false,"captures":[]});
        let mut accepted = probe.clone();
        window.configure(&mut accepted, 92, Some(&script))?;
        assert_eq!(accepted["package"], true);
        assert!(accepted["plugin"].is_null());
        assert_eq!(accepted["frames"], 90);
        assert_eq!(accepted["captures"], json!([90]));
        assert!(window.configure(&mut probe.clone(), 92, None).is_err());
        assert!(
            window
                .configure(&mut probe.clone(), 90, Some(&script))
                .is_err()
        );
        for (k, v) in [
            ("plugin", json!("inject")),
            ("visual", json!(true)),
            ("blind", json!(true)),
        ] {
            let mut bad = probe.clone();
            bad[k] = v;
            assert!(window.configure(&mut bad, 92, Some(&script)).is_err());
        }
        script.size = [1920, 1080];
        assert!(
            window
                .configure(&mut probe.clone(), 92, Some(&script))
                .is_err()
        );
        script.size = SIZE;
        script.inputs[0].frame = 90;
        assert!(
            window
                .configure(&mut probe.clone(), 92, Some(&script))
                .is_err()
        );
        Ok(())
    }

    #[test]
    fn studio_reel_collector_requires_every_frame_and_package_hash() -> Result<()> {
        let window = Reel::window("99", 100).unwrap();
        let source = tempfile::tempdir()?;
        let task = forge::jobs::Task::default();
        let mut payload = std::io::Cursor::new(Vec::new());
        image::DynamicImage::new_rgba8(1280, 720)
            .write_to(&mut payload, image::ImageFormat::Png)?;
        let png = payload.into_inner();
        let hashes = json!({"99":"0000000000abcdef","100":"0011223344556677"});
        let collect = |hashes: Option<&Value>| -> Result<(tempfile::TempDir, Value)> {
            let temp = tempfile::tempdir()?;
            let meta = window.collect(
                &task,
                source.path(),
                temp.path(),
                hashes.map(|v| ("package", v)),
            )?;
            Ok((temp, meta))
        };
        fs::write(source.path().join("frame-0099.png"), &png)?;
        assert!(collect(Some(&hashes)).is_err());
        let second = source.path().join("frame-0100.png");
        fs::write(&second, &png[..33])?;
        assert!(collect(Some(&hashes)).is_err());
        fs::write(&second, &png)?;
        assert!(collect(Some(&json!({"99":"0000000000abcdef"}))).is_err());
        assert!(collect(Some(&json!({"99":"bad","100":"0011223344556677"}))).is_err());
        let (temp, summary) = collect(Some(&hashes))?;
        assert_eq!(summary["count"], 2);
        assert_eq!(summary["clock"], "simulation-tick");
        assert_eq!(fs::read(temp.path().join("Frames/frame-0100.png"))?, png);
        let index: Value = serde_json::from_slice(&fs::read(temp.path().join("reel.json"))?)?;
        assert_eq!(index["frames"][0]["stateHash"], hashes["99"]);
        assert_eq!(index["frames"][1]["tick"], 100);
        assert_eq!(collect(None)?.1["clock"], "scenario-probe");
        Ok(())
    }
}
