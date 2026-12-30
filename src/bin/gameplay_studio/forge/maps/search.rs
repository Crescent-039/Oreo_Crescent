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

fn candidate(
    spec: &mut Value,
    stock: &Catalog,
    limit: u16,
    adjustments: &mut Vec<Value>,
) -> Result<Value> {
    let s = recipe(spec)?;
    let minimum = s.constraints.min_base_cells.unwrap_or(0);
    if limit == 0 || minimum == 0 {
        return compile_with_stock(s, Some(stock)).map(|v| v.1);
    }
    let (bytes, report) = measure_with_stock(s, Some(stock))?;
    if report["ok"] == true {
        return Ok(report);
    }
    let map = MapFile::from_bytes(&bytes).context("reloading candidate")?;
    let grid = survey::Grid::from_map(&map, Some(stock))?;
    for (slot, base) in report["starts"]
        .as_array()
        .context("start surveys")?
        .iter()
        .enumerate()
    {
        let available = base["buildable"].as_u64().context("base room")?;
        if available >= u64::from(minimum) {
            continue;
        }
        let at: Point = serde_json::from_value(base["at"].clone())?;
        if let Some(next) = grid.more_space(at, limit) {
            adjustments.push(json!({"slot":slot,"from":at,"to":next,"buildableBefore":available,"required":minimum}));
            spec["starts"][slot] = json!(next);
        }
    }
    if adjustments.is_empty() {
        require_playable(&report)?;
    }
    compile_with_stock(recipe(spec)?, Some(stock)).map(|v| v.1)
}

#[cfg(test)]
#[test]
#[ignore = "needs stock digital game data via OREO_FORGE_TEST_DATA"]
fn adjusting_a_cramped_bank_is_opt_in_and_rechecks_the_full_recipe() -> Result<()> {
    let dir = std::path::PathBuf::from(std::env::var("OREO_FORGE_TEST_DATA")?);
    let mut spec = describe()["examples"]["emerald"].clone();
    let before = spec["constraints"].clone();
    spec["starts"][4][0] = json!(188);
    spec["starts"][5][0] = json!(428);
    let stock = Catalog::open(&dir, rmg::emit::theater_name(recipe(&spec)?.theater as i32))?;
    let mut changes = vec![];
    assert!(candidate(&mut spec, &stock, 0, &mut changes).is_err());
    assert!(changes.is_empty());
    let report = candidate(&mut spec, &stock, 4, &mut changes)?;
    assert_eq!(changes.len(), 2);
    assert_eq!(spec["constraints"], before);
    assert_eq!(report["ok"], true);
    assert_eq!(
        report["sha256"],
        compile_with_stock(recipe(&spec)?, Some(&stock))?.1["sha256"]
    );
    Ok(())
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
    let limit = number(p, "adjustStarts", 0, 12, 0)? as u16;
    ensure!(
        limit == 0
            || (initial.starts.is_some() && initial.constraints.min_base_cells.unwrap_or(0) > 0),
        "adjustStarts requires explicit starts and a positive minBaseCells"
    );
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
        let mut adjustments = Vec::new();
        match candidate(&mut spec, &stock, limit, &mut adjustments) {
            Ok(report) => {
                let rank = score(&report)?;
                tried.push(json!({
                    "seed":seed, "ok":true,"adjustments":adjustments, "score":rank, "sha256":report["sha256"],
                    "economy":report["economy"], "slopes":report["terrain"]["slopes"],
                    "scenery":report["scenery"]
                }));
                if best.as_ref().is_none_or(|v| rank < v.0) {
                    best = Some((rank, spec, report));
                }
            }
            Err(error) => {
                let message: String = format!("{error:#}").chars().take(500).collect();
                tried.push(
                    json!({"seed":seed, "ok":false, "adjustments":adjustments,"error":message}),
                );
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
