//! Authoring-space constraints. Engine art declarations remain explicit
//! project edits. Event markers here do not silently write gameplay Lua.
use super::*;

fn position(v: &Value, dim: usize, field: &str) -> Result<Vec<f64>> {
    let vector = v
        .as_array()
        .with_context(|| format!("meta.{field} requires {dim} coordinates"))?;
    ensure!(
        vector.len() == dim,
        "meta.{field} requires {dim} coordinates"
    );
    vector
        .iter()
        .map(|n| {
            n.as_f64()
                .filter(|n| n.is_finite() && n.abs() <= 1_000_000.0)
                .with_context(|| format!("invalid meta.{field} coordinate"))
        })
        .collect()
}

fn check_event(event: &Value, meta: &Value, details: &Value) -> Result<()> {
    content::ident(field(event, "name")?)?;
    let frames = if let Some(clip) = event.get("clip") {
        let name = clip.as_str().context("expected clip name")?;
        let clips = details["clips"].as_array().context("clip requires a GLB")?;
        let mut matches = clips.iter().filter(|c| c["name"] == name);
        let clip = matches
            .next()
            .with_context(|| format!("unknown clip {name}"))?;
        ensure!(matches.next().is_none(), "ambiguous clip {name}");
        &clip["frames"]
    } else {
        &details["frames"]
    };
    let count = frames.as_u64().context("asset has no animation timeline")?;
    ensure!(
        event["frame"].as_u64().is_some_and(|n| n < count),
        "frame outside 0..{count}"
    );
    if event.get("muzzle").is_some() {
        let muzzle = field(event, "muzzle")?;
        ensure!(
            meta["muzzles"].get(muzzle).is_some(),
            "unknown muzzle {muzzle}"
        );
    }
    Ok(())
}

pub(super) fn check(
    r: &Recipe,
    details: &mut Value,
    prior: &BTreeMap<String, Item>,
) -> Result<Vec<&'static str>> {
    let meta = &r.meta;
    let mut warnings = vec![];
    let format = ext(&r.output);
    let raster = matches!(format.as_str(), "shp" | "dds" | "png" | "webp" | "pcx");
    let dim = if raster { 2 } else { 3 };
    if let Some(id) = &r.hva {
        let anim = &prior[id].details;
        let model = details["sections"]
            .as_array()
            .context("missing voxel sections")?;
        let names = anim["sections"]
            .as_array()
            .context("missing animation sections")?;
        ensure!(
            model.len() == names.len(),
            "VXL and {id} section counts differ"
        );
        for (i, (a, b)) in model.iter().zip(names).enumerate() {
            ensure!(
                a.as_str()
                    .is_some_and(|a| b.as_str().is_some_and(|b| a.eq_ignore_ascii_case(b))),
                "VXL and {id} section {i} names differ: {a} versus {b}"
            );
        }
        details["frames"] = anim["frames"].clone();
        details["hva"] = json!(id);
    }
    if let Some(expected) = meta.get("frames") {
        ensure!(
            expected.is_u64() && expected == &details["frames"],
            "meta.frames expected {expected}, decoded {}",
            details["frames"]
        );
    }
    if let Some(size) = meta.get("size") {
        ensure!(
            raster && size == &details["size"],
            "meta.size expected {size}, decoded {}",
            details["size"]
        );
    }
    if meta.get("fps").is_some() {
        ensure!(
            details["frames"].is_u64(),
            "meta.fps requires animation frames"
        );
        number(meta, "fps", 1, 300, 30)?;
    }
    if matches!(format.as_str(), "wav" | "pal") {
        ensure!(
            meta.as_object().is_some_and(|m| m.is_empty()),
            "{format} does not accept geometry or animation metadata"
        );
    }
    if let Some(value) = meta.get("scale") {
        ensure!(
            value.as_f64().is_some_and(|s| s > 0.0 && s <= 1024.0),
            "meta.scale must be in (0, 1024]"
        );
    }
    if let Some(v) = meta.get("anchor") {
        let pos = position(v, dim, "anchor")?;
        if raster {
            for (index, x) in pos.iter().enumerate() {
                ensure!(
                    *x >= 0.0 && *x <= details["size"][index].as_f64().context("missing size")?,
                    "meta.anchor outside the canvas"
                );
            }
        }
    }
    if let Some(muzzles) = meta.get("muzzles") {
        let muzzles = muzzles
            .as_object()
            .context("meta.muzzles must map names to coordinates")?;
        ensure!(muzzles.len() <= 32, "at most 32 muzzle markers");
        let mut locations = BTreeMap::new();
        let origin = if let Some(a) = meta.get("anchor") {
            position(a, dim, "anchor")?
        } else {
            vec![0.; dim]
        };
        let scale = meta["scale"].as_f64().unwrap_or(1.);
        for (name, coords) in muzzles {
            content::ident(name)?;
            let pos = position(coords, dim, "muzzles")?;
            let delta = pos
                .iter()
                .zip(&origin)
                .map(|(x, o)| (x - o) * scale)
                .collect::<Vec<_>>();
            locations.insert(name, delta);
        }
        details["muzzleOffsets"] = json!(locations);
    }
    if let Some(events) = meta.get("events") {
        let mut timeline = vec![];
        for (i, item) in events
            .as_array()
            .context("expected meta.events array")?
            .iter()
            .enumerate()
        {
            check_event(item, meta, details).with_context(|| format!("meta.events/{i}"))?;
            let mut marker = item.clone();
            if let Some(id) = item["asset"].as_str() {
                marker["output"] = json!(prior[id].output);
            }
            if let Some(id) = item["muzzle"].as_str() {
                marker["offset"] = details["muzzleOffsets"][id].clone();
            }
            if let (Some(fps), Some(frame)) = (meta["fps"].as_u64(), item["frame"].as_u64()) {
                marker["timeMs"] = json!(frame * 1000 / fps);
            }
            timeline.push(marker);
        }
        details["events"] = json!(timeline);
    }
    if let Some(id) = meta["palette"].as_str() {
        ensure!(
            matches!(format.as_str(), "vxl" | "shp") && ext(&prior[id].output) == "pal",
            "meta.palette requires PAL for SHP/VXL"
        );
    }
    if let Some(mode) = meta["teamColor"].as_str() {
        let indexed = details["indexedTeamPixels"].as_u64().unwrap_or(0);
        match mode {
            "none" => ensure!(
                indexed == 0,
                "meta.teamColor=none but {indexed} pixels use palette indices 16..31"
            ),
            "indexed" => ensure!(
                indexed > 0,
                "meta.teamColor=indexed requires VXL/SHP with palette indices 16..31"
            ),
            id => {
                ensure!(
                    matches!(format.as_str(), "glb" | "png" | "dds" | "webp"),
                    "team mask requires GLB or picture"
                );
                let mask = &prior[id];
                let ext = ext(&mask.output);
                let (stem, _) = r
                    .output
                    .rsplit_once('.')
                    .context("missing output extension")?;
                ensure!(
                    matches!(ext.as_str(), "png" | "webp" | "dds")
                        && mask
                            .output
                            .eq_ignore_ascii_case(&format!("{stem}.mask.{ext}")),
                    "meta.teamColor expects {stem}.mask.png or .webp/.dds"
                );
                ensure!(
                    mask.details["maskRedPixels"].as_u64().unwrap_or(0) > 0,
                    "mask has no red channel values >=128"
                );
                if raster {
                    ensure!(
                        mask.details["size"] == details["size"]
                            && mask.details["frames"] == details["frames"],
                        "team mask must match picture size and frame count"
                    );
                } else {
                    ensure!(
                        mask.details["frames"] == 1 && details["noUv"] == 0,
                        "GLB team mask requires one frame and textured UVs"
                    );
                }
            }
        }
    }
    if let Some(v) = meta.get("pictureSize") {
        ensure!(
            matches!(format.as_str(), "png" | "webp" | "dds"),
            "meta.pictureSize needs a picture"
        );
        let size: [u32; 2] =
            serde_json::from_value(v.clone()).context("meta.pictureSize expects [width,height]")?;
        let canvas: [u32; 2] = serde_json::from_value(details["size"].clone())?;
        ensure!(
            size.iter().all(|v| (1..=4096).contains(v))
                && canvas[0].is_multiple_of(size[0])
                && canvas[1].is_multiple_of(size[1])
                && canvas[0] / size[0] == canvas[1] / size[1],
            "meta.pictureSize must be 1..4096 with a common whole-number pixel scale"
        );
        details["art"] = json!({"Picture":r.output,"PictureSize":size});
        details["pixelsPerGamePixel"] = json!(canvas[0] / size[0]);
    }
    if meta.get("modelSize").is_some() {
        ensure!(
            format == "glb" && details["body"]["length"].as_f64().is_some_and(|n| n > 0.0),
            "meta.modelSize requires a GLB body node with positive +Z length"
        );
        let size = number(meta, "modelSize", 1, 1536, 256)?;
        details["art"] = json!({"Model":r.output,"ModelSize":size});
    }
    if format == "glb" && !details["body"]["length"].as_f64().is_some_and(|n| n > 0.0) {
        warnings.push("GLB has no usable body node for Model=");
    }
    if details["invalidNormals"].as_u64().is_some_and(|v| v > 0) {
        warnings.push("invalid VXL normal indices or lighting mode");
    }
    if details["over6Bits"].as_u64().is_some_and(|v| v > 0) {
        warnings.push("PAL component exceeds 6 bits");
    }
    if details["peak"] == 0 {
        warnings.push("silent WAV");
    }
    if details["visiblePixels"] == 0 {
        warnings.push("all frames are transparent");
    }
    Ok(warnings)
}
