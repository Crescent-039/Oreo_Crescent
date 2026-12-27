//! Stream, verify and compare both records. No equality by prefix, no
//! trusting an agent-supplied "passed" boolean or accepting zero frames.
use super::*;
use std::io::{BufRead, BufReader};
const MAX_LINE: u64 = 4 << 20;

fn next(stream: &mut impl BufRead) -> Result<Option<Value>> {
    let mut bytes = vec![];
    let n = stream.take(MAX_LINE + 1).read_until(b'\n', &mut bytes)?;
    if n == 0 {
        return Ok(None);
    }
    ensure!(
        n as u64 <= MAX_LINE && bytes.ends_with(b"\n"),
        "truncated or oversized trace record"
    );
    Ok(Some(serde_json::from_slice(&bytes)?))
}

fn first(a: &Value, b: &Value, path: &str) -> Option<Value> {
    if a == b {
        return None;
    }
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            for k in x.keys().chain(y.keys()).collect::<BTreeSet<_>>() {
                if let Some(reason) = first(&a[k], &b[k], &format!("{path}/{k}")) {
                    return Some(reason);
                }
            }
        }
        (Value::Array(x), Value::Array(y)) => {
            for i in 0..x.len().max(y.len()) {
                if let Some(reason) = first(&a[i], &b[i], &format!("{path}/{i}")) {
                    return Some(reason);
                }
            }
        }
        _ => {}
    }
    let short = |v: &Value| v.to_string().chars().take(192).collect::<String>();
    Some(json!({"field":path,"host":short(a),"guest":short(b)}))
}

fn compare(
    mut left: impl BufRead,
    mut right: impl BufRead,
    expected: &str,
    wanted: u32,
) -> Result<Value> {
    let a = next(&mut left)?.context("empty host trace")?;
    let b = next(&mut right)?.context("empty guest trace")?;
    if let Some(diff) = first(&a, &b, "") {
        return Ok(json!({"ok":false,"status":"module_identity","firstDifference":diff}));
    }
    let modules = a["modules"].as_array().context("missing module list")?;
    ensure!(
        a["format"] == 1
            && (1..=2).contains(&modules.len())
            && modules
                .iter()
                .filter(|m| m["slot"] == "Mod")
                .map(|m| &m["sha256"])
                .eq([&json!(expected)]),
        "wrong compiled rules loaded in pair"
    );
    for m in modules {
        pack::valid_id(field(m, "sha256")?)?;
    }
    let mut hash = Sha256::new();
    let mut n = 0u64;
    let mut draws = 0u64;
    let mut events = 0u64;
    let mut peak = 0u64;
    loop {
        let a = next(&mut left)?;
        let b = next(&mut right)?;
        if a.is_none() && b.is_none() {
            break;
        }
        let (Some(a), Some(b)) = (a, b) else {
            bail!("unequal trace lengths at frame {n}");
        };
        ensure!(
            n <= u64::from(wanted) + 1200 && a["frame"] == n && b["frame"] == n,
            "missing or unordered pair trace at frame {n}"
        );
        if a != b {
            let mut diff = first(&a["slots"], &b["slots"], "/slots")
                .or_else(|| first(&a["digests"], &b["digests"], "/digests"))
                .or_else(|| first(&a, &b, ""))
                .unwrap_or_default();
            diff["frame"] = json!(n);
            return Ok(
                json!({"ok":false,"status":"different","compared":n,"firstDifference":diff,
                "checksum":[a["checksum"],b["checksum"]]}),
            );
        }
        let slots = a["slots"].as_array().context("missing trace slots")?;
        ensure!(
            slots.len() == modules.len() && a["digests"].is_array() && a["before"].is_u64(),
            "invalid sync probe record"
        );
        for (slot, module) in slots.iter().zip(modules) {
            let calls = &slot["calls"];
            if slot["disabled"] == true
                || slot["gameplay"]
                    .as_object()
                    .is_some_and(|m| m.keys().any(|k| k.ends_with(":disabled")))
            {
                return Ok(json!({"ok":false,"status":"suspended","compared":n,
                    "error":format!("rules suspended on frame {n}"),
                    "firstFailure":{"frame":n,"module":slot["slot"],"gameplay":slot["gameplay"]}}));
            }
            ensure!(
                slot["slot"] == module["slot"]
                    && slot["disabled"] == false
                    && slot["rng"].is_array()
                    && slot["pages"].is_array()
                    && slot["globals"].is_u64()
                    && calls["first_events"].is_array()
                    && calls["event_order"].is_u64()
                    && calls["random_order"].is_u64()
                    && slot["gameplay"]
                        .as_object()
                        .is_some_and(|m| m.keys().all(|key| !key.ends_with(":disabled"))),
                "invalid or suspended rules module on frame {n}"
            );
            peak = peak.max(number(slot, "ops", 0, u64::MAX, 0)?);
            draws = draws
                .checked_add(calls["draws"].as_u64().context("missing RNG count")?)
                .context("draw count overflow")?;
            events = events
                .checked_add(calls["events"].as_u64().context("missing event count")?)
                .context("event count overflow")?;
        }
        let crc = u32::try_from(a["checksum"].as_u64().context("missing frame checksum")?)?;
        hash.update(&crc.to_le_bytes());
        n += 1;
    }
    ensure!(
        n > u64::from(wanted),
        "trace ended early, wanted frame {wanted}"
    );
    Ok(
        json!({"ok":true,"status":"equal","first":0,"last":n-1,"frames":n,"stateHash":digest_hex(hash.finalize()),
        "modules":modules,"draws":draws,"events":events,"peakOps":peak}),
    )
}

pub(super) fn check(dirs: &[PathBuf; 2], id: &str, frames: u32) -> Result<Value> {
    let open = |dir: &Path| -> Result<_> {
        let path = dir.join("sync.jsonl");
        ensure!(plain(&path)?.len() <= 512 << 20, "trace too large");
        Ok(BufReader::new(File::open(path)?))
    };
    compare(open(&dirs[0])?, open(&dirs[1])?, id, frames)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn package_pair_finds_first_drift_and_rejects_missing_frame() -> Result<()> {
        let rules = "1".repeat(64);
        let header = json!({"format":1,"modules":[{"slot":"Mod","sha256":rules}]});
        let row = |frame: u32, events: u32| {
            json!({"frame":frame,"before":1,"checksum":12,"digests":[1],
            "slots":[{"slot":"Mod","disabled":false,"rng":[],"pages":[],"globals":42,"gameplay":{},
                "calls":{"draws":0,"random_order":0,"events":events,"event_order":0,"first_events":[]}}]})
        };
        let text = |f, n| format!("{header}\n{}\n{}\n", row(0, 0), row(f, n));
        let a = text(1, 2);
        let check = |b: &str| compare(a.as_bytes(), b.as_bytes(), &rules, 1);
        assert_eq!(check(&a)?["frames"], 2);
        let diff = check(&text(1, 3))?;
        assert_eq!(diff["firstDifference"]["frame"], 1);
        assert_eq!(diff["firstDifference"]["field"], "/slots/0/calls/events");
        assert!(check(&text(2, 2)).is_err());
        assert!(check(a.trim_end()).is_err());
        assert!(compare(a.as_bytes(), a.as_bytes(), &rules, 2).is_err());
        Ok(())
    }
}
