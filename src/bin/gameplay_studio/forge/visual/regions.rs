//! Inspect the settled layers themselves. Do not infer occlusion from bright
//! RGB values or normalize two owner-index planes separately.
use super::*;

fn owner(cap: &Capture, index: u32, filter: Option<&str>) -> Result<bool> {
    if index == 0 {
        return Ok(false);
    }
    let record = cap.meta["owners"]
        .get(index as usize - 1)
        .context("bad object mask index")?;
    Ok(filter.is_none_or(|s| {
        ["display", "type", "kind"].iter().any(|k| {
            record[*k]
                .as_str()
                .is_some_and(|v| v.eq_ignore_ascii_case(s))
        })
    }))
}

pub(in super::super) fn measure(root: &Path, review: &Value, spec: &Value) -> Result<Value> {
    let target = field(review, "trial")?;
    let frame = number(review, "frame", 1, 3600, 0)? as u32;
    let cap = Capture::open(root, target, frame)?;
    // A substituted report + its internally consistent image files must
    // not become a usable baseline for an earlier content-addressed receipt.
    let bytes = read_bounded(&cap.dir.join("report.json"), 8 << 20)?;
    ensure!(
        review["reportSha256"] == sha256_hex(&bytes),
        "capture receipt changed"
    );
    let layer = field(spec, "layer")?;
    let metric = field(spec, "metric")?;
    let img = cap.layer(layer)?;
    let area = if spec["rect"].is_null() {
        json!({})
    } else {
        json!({"rect":spec["rect"]})
    };
    let [x, y, w, h] = rect(&area, img.dimensions())?;
    let mask = if metric == "covered" {
        let body = cap.native("bodies")?;
        ensure!(
            body.dimensions() == img.dimensions(),
            "body and front mask extents differ"
        );
        Some(body)
    } else {
        None
    };
    let colors = if matches!(metric, "meanLuma" | "contrast" | "lit") {
        Some(preview(&cap, layer, &img, None)?)
    } else {
        None
    };
    let filter = spec["owner"].as_str();
    let mut pixels = 0;
    let mut sum = 0u64;
    let mut low = 255u32;
    let mut high = 0u32;
    let mut first = None;
    let mut body_pixels = 0;
    for j in y..y + h {
        for i in x..x + w {
            let v = img.get_pixel(i, j).0;
            let keep = if let Some(c) = &colors {
                let [r, g, b, _] = c.get_pixel(i, j).0.map(u32::from);
                let luminance = (54 * r + 183 * g + 19 * b + 128) >> 8;
                sum += u64::from(luminance);
                low = low.min(luminance);
                high = high.max(luminance);
                luminance > 0
            } else if let Some(body) = &mask {
                let rear = object_index(body.get_pixel(i, j).0);
                let front = object_index(v);
                let selected = owner(&cap, rear, filter)?;
                body_pixels += u32::from(selected);
                selected && front != rear && owner(&cap, front, None)?
            } else {
                match layer {
                    "objects" | "bodies" | "shadows" => owner(&cap, object_index(v), filter)?,
                    "depth" => {
                        img.as_luma16().context("expected Z16")?.get_pixel(i, j).0[0] != 65535
                    }
                    "surface" => v[0] != 0,
                    "receiver" => v[3] != 0,
                    _ => bail!("unknown coverage layer"),
                }
            };
            if keep {
                first.get_or_insert([i, j]);
                pixels += 1u32;
            }
        }
    }
    let count = u64::from(w) * u64::from(h);
    let observed = match metric {
        "contrast" => high - low,
        // Include black pixels. Averaging only the lit subset would let
        // a dark scene with a single highlight pass a daytime assertion.
        "meanLuma" => ((sum + count / 2) / count) as u32,
        _ => pixels,
    };
    let ok = spec["min"]
        .as_u64()
        .is_none_or(|v| u64::from(observed) >= v)
        && spec["max"]
            .as_u64()
            .is_none_or(|v| u64::from(observed) <= v)
        && (mask.is_none() || body_pixels > 0);
    Ok(
        json!({"ok":ok,"observed":observed,"first":first,"pixels":w*h,"rect":[x,y,w,h],
        "eligibleBodies":mask.is_some().then_some(body_pixels),"spec":spec}),
    )
}

/// Verify both trial manifests *and* the specific layers in the comparison.
pub(in super::super) fn delta(root: &Path, a: &Value, b: &Value, spec: &Value) -> Result<Value> {
    for target in [a, b] {
        let dir = folder(root, field(target, "trial")?)?;
        let raw = read_bounded(&dir.join("report.json"), 8 << 20)?;
        ensure!(
            target["reportSha256"] == sha256_hex(&raw),
            "baseline trial changed"
        );
    }
    let mut args = json!({"trial":b["trial"],"frame":b["frame"],"other":a["trial"],"otherFrame":a["frame"],
        "layer":spec["layer"],"tolerance":spec["tolerance"]});
    if !spec["rect"].is_null() {
        args["rect"] = spec["rect"].clone();
    }
    let mut result = compare(root, &args)?;
    let pixels = result["pixels"]
        .as_u64()
        .context("missing comparison scope")?;
    let changed = result["changed"]
        .as_u64()
        .context("missing changed pixels")?;
    result["withinBudget"] = json!(
        spec["maxChangedPermille"]
            .as_u64()
            .is_none_or(|max| changed * 1000 <= pixels * max)
    );
    Ok(result)
}

pub(in super::super) fn verify_trial(root: &Path, review: &Value, id: &str) -> Result<()> {
    let target = field(review, "trial")?;
    let frame = number(review, "frame", 1, 3600, 0)? as u32;
    let cap = Capture::open(root, target, frame)?;
    let raw = read_bounded(&cap.dir.join("report.json"), 8 << 20)?;
    let report: Value = serde_json::from_slice(&raw)?;
    ensure!(
        review["reportSha256"] == sha256_hex(&raw)
            && report["package"] == id
            && report["stateHash"] == review["stateHash"]
            && cap.screen["sha256"] == review["sha256"],
        "trial is not bound to this package"
    );
    cap.native("final")?;
    for (name, _) in LAYERS {
        if !cap.meta["layers"][*name].is_null() {
            cap.native(name)?;
        }
    }
    Ok(())
}

pub(in super::super) fn thumbnail(root: &Path, review: &Value) -> Result<String> {
    let target = field(review, "trial")?;
    let frame = number(review, "frame", 1, 3600, 0)? as u32;
    let cap = Capture::open(root, target, frame)?;
    ensure!(
        cap.screen["sha256"] == review["sha256"],
        "mismatched screen digest"
    );
    cap.native("final")?;
    Ok(pretty(&cap.dir.join(path_name(frame, "final"))))
}
