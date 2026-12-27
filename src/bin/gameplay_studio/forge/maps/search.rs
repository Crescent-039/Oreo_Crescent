//! Deterministic, read-only map search. Rank only round-tripped, playable
//! candidates and return the winning v1 recipe, not an opaque map blob.
use super::*;

type Score = (u64, u64, u64, u64, u64);

fn score(report: &Value) -> Result<Score> {
    let economy = &report["economy"];
    let n = |v: &Value| v.as_u64().context("incomplete terrain survey");
    let mut disconnected = 0;
    let mut shortest = u64::MAX;
    let mut longest = 0;
    for pair in report["routes"].as_array().context("missing routes")? {
        if let Some(steps) = pair["lengths"][0].as_u64() {
            shortest = shortest.min(steps);
            longest = longest.max(steps);
        } else {
            disconnected += 1;
        }
    }
    let mut deficit = 0;
    let mut access = Vec::new();
    for p in report["starts"].as_array().context("missing starts")? {
        if let Some(steps) = p["nearestOre"].as_u64() {
            access.push(steps);
        } else {
            deficit += 1;
        }
    }
    access.sort_unstable();
    let distance = access.last().copied().unwrap_or(0) - access.first().copied().unwrap_or(0);
    Ok((
        disconnected,
        deficit,
        n(&economy["oreSpread"])?,
        n(&economy["buildableMax"])? - n(&economy["buildableMin"])? + distance,
        longest.saturating_sub(shortest),
    ))
}

pub(in super::super) fn search(ws: &Workspace, data: Option<&Path>, p: &Value) -> Result<Value> {
    let image = content::Image::read(ws)?;
    let base = image.revision();
    ensure!(
        p.get("base").is_none() || field(p, "base")? == base,
        "conflict: changed project"
    );
    let name = content::name(field(p, "name")?)?;
    let map = format!("project/{name}.map");
    let path = format!("Maps/{name}.map");
    ensure!(
        !image
            .files
            .keys()
            .any(|key| key.eq_ignore_ascii_case(&path)),
        "choose a new map name"
    );
    let attempts = number(p, "attempts", 1, 8, 3)?;
    let initial = recipe(&p["spec"])?;
    ensure!(
        initial.landform.is_some(),
        "map.search requires a v1 landform recipe"
    );
    let dir = resolve_terrain(ws, data)?.context("map.search requires --data")?;
    let stock = Catalog::open(&dir, rmg::emit::theater_name(initial.theater as i32))?;
    let mut best: Option<(Score, Value, Value)> = None;
    let mut tried = Vec::new();
    for k in 0..attempts {
        // The odd stride visits every u16 exactly once if continued.
        let seed = initial.seed.wrapping_add((k as u16).wrapping_mul(40503));
        let mut spec = p["spec"].clone();
        spec["seed"] = json!(seed);
        match compile_with_stock(recipe(&spec)?, Some(&stock)) {
            Ok((_, report)) => {
                let rank = score(&report)?;
                tried.push(json!({
                    "seed":seed, "ok":true, "score":rank, "sha256":report["sha256"],
                    "economy":report["economy"], "slopes":report["terrain"]["slopes"],
                    "scenery":report["scenery"]
                }));
                if best.as_ref().is_none_or(|v| rank < v.0) {
                    best = Some((rank, spec, report));
                }
            }
            Err(error) => {
                let message: String = format!("{error:#}").chars().take(500).collect();
                tried.push(json!({"seed":seed, "ok":false, "error":message}));
            }
        }
    }
    transaction::snapshot(ws, &base)?;
    let mut result = json!({"ok":best.is_some(),"saved":false,"base":base,"map":map,"attempts":tried,
        "rankBy":["disconnectedPairs","startsWithoutOre","oreSpread","buildablePlusOreDistanceSpread","routeLengthSpread"]});
    if let Some((rank, spec, report)) = best {
        result["score"] = json!(rank);
        result["sha256"] = report["sha256"].clone();
        result["edit"] = json!({"op":"map","name":name,"spec":spec});
        result["report"] = report;
    }
    ensure!(
        serde_json::to_vec(&result)?.len() + 4096 < transport::LIMIT_BYTES as usize,
        "map response too large"
    );
    Ok(result)
}
