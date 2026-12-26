//! Content-only publication candidate. Select public facts explicitly.
//! Full diagnostic JSON contains machine paths, private goals and logs.
use super::*;
use std::io::Seek;

fn public(r: &Value) -> Value {
    let checks = r["checks"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|c| {
            let v = &c["result"];
            let mut item = json!({"kind":c["kind"],"case":c["case"],"state":c["state"]});
            match c["kind"].as_str() {
                Some("visual") => {
                    item["image"] = v["sha256"].clone();
                    item["frame"] = v["frame"].clone();
                    item["stateHash"] = v["stateHash"].clone();
                }
                Some("outcome") => item["outcome"] = v["report"]["result"].clone(),
                Some("network") => {
                    item["frames"] = v["frames"].clone();
                    item["stateHash"] = v["stateHash"].clone();
                }
                Some("performance") => {
                    item["samples"] = json!(
                        v["runs"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .map(|a| {
                                let cost = &a["cost"];
                                json!({"pictures":cost["pictures"],"ticks":cost["ticks"],
                        "presentP99Ms":cost["present_p99_ms"],"tickP99Ms":cost["tick_p99_ms"],
                        "peakWorkingSetMiB":cost["resources"]["peak_working_set_mib"],
                        "peakGpuLocalMiB":cost["resources"]["peak_gpu_local_mib"]})
                            })
                            .collect::<Vec<_>>()
                    );
                }
                _ => {}
            }
            item
        })
        .collect::<Vec<_>>();
    json!({"version":1,"receipt":r["receipt"],"id":r["id"],"revision":r["revision"],
        "policy":r["policy"],"grade":r["grade"],"engine":r["runtime"]["engine"],
        "studio":r["runtime"]["studio"],"gameData":r["runtime"]["gameData"]["sha256"],"support":r["runtime"]["resources"],"checks":checks})
}

fn verify(path: &Path, package: &str, proof: &[u8]) -> Result<()> {
    let mut zip = zip::ZipArchive::new(File::open(path)?)?;
    ensure!(
        zip.len() == 2,
        "expected a package and a verification record"
    );
    let mut raw = vec![];
    zip.by_name("Verification.json")?
        .take(CAP as u64 + 1)
        .read_to_end(&mut raw)?;
    ensure!(raw == proof, "verification record changed");
    let mut data = zip.by_name(&format!("{package}.oreopak"))?;
    ensure!(data.size() <= 540 << 20, "oversized package");
    let mut tmp =
        tempfile::NamedTempFile::new_in(path.parent().context("missing archive directory")?)?;
    std::io::copy(&mut data, &mut tmp)?;
    tmp.rewind()?;
    let id = pack::hash_file(tmp.as_file_mut())?;
    ensure!(
        id == package,
        "sealed bytes do not match the verified package"
    );
    Ok(())
}

pub(super) fn seal(s: &Service, p: &Value) -> Result<Value> {
    let ws = &s.ws;
    let key = field(p, "receipt")?;
    let img = transaction::snapshot(ws, field(p, "base")?)?;
    let r = current(s, key, &img)?;
    ensure!(
        r["complete"] == true,
        "a smoke pass does not prove playability. Require Quality.json, gameplay or player cases and a real won outcome"
    );
    let proof = serde_json::to_vec_pretty(&public(&r))?;
    let id = field(&r, "id")?;
    let dir = folder(&records::root(ws)?, "releases")?;
    let dest = dir.join(format!("{key}.zip"));
    let mut zip = zip::ZipWriter::new(tempfile::NamedTempFile::new_in(&dir)?);
    let method =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    zip.start_file("Verification.json", method)?;
    zip.write_all(&proof)?;
    zip.start_file(format!("{id}.oreopak"), method)?;
    std::io::copy(&mut File::open(pack::path(ws, id)?)?, &mut zip)?;
    let candidate = zip.finish()?;
    candidate.as_file().sync_all()?;
    verify(candidate.path(), id, &proof)?;
    let _lock = transaction::lock(ws)?;
    transaction::snapshot(ws, &img.revision())?;
    archive_check(ws, &r, &img)?;
    if dest.try_exists()? {
        ensure!(plain(&dest)?.is_file(), "invalid delivery destination");
        verify(&dest, id, &proof)?;
    } else {
        candidate.persist_noclobber(&dest).map_err(|e| e.error)?;
    }
    Ok(
        json!({"ok":true,"verified":true,"id":id,"revision":r["revision"],"receipt":key,
        "sha256":records::file_hash(&dest)?,"path":pretty(&dest),"bytes":plain(&dest)?.len(),"published":false}),
    )
}

fn archive_check(ws: &Workspace, report: &Value, img: &Image) -> Result<()> {
    let id = field(report, "id")?;
    ensure!(
        records::file_hash(&pack::path(ws, id)?)? == id,
        "package changed during sealing"
    );
    records::asset_inputs(ws, img, report["assets"].as_str())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shareable_record_does_not_copy_workstation_paths() {
        let r = json!({"runtime":{"config":"secret"},"goal":"secret","checks":[
            {"kind":"visual","result":{"screenshot":"secret","sha256":"image"}},
            {"kind":"players","result":{"goal":"secret"}}]});
        assert!(!public(&r).to_string().contains("secret"));
    }
}
