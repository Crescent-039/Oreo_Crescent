//! Registration, typed consumers, package bytes and GPU/UI submissions are
//! separate facts. In particular, a "files" list is not a render reference.
use super::*;
use targets::Slot;
use vera20k_core::sim::gameplay_sdk::presentation::Hud;

struct Checked {
    archive: pack::Build,
    huds: Vec<Hud>,
}

impl Checked {
    fn load(ws: &Workspace, id: &str) -> Result<Self> {
        let archive = pack::decode(&pack::path(ws, id)?, Some(id))?;
        let payload = &archive.image.files;
        let game = compiled::decode_game(&payload[compiled::GAME]).map_err(anyhow::Error::msg)?;
        let huds = compiled::decode_hud(&payload[compiled::HUD], &game.plugins)
            .map_err(anyhow::Error::msg)?;
        Ok(Self { archive, huds })
    }
    fn hash(&self, file: &str) -> Option<&str> {
        let key = resource_key(&self.archive.image, file)?;
        self.archive.descriptor["files"][key]["sha256"].as_str()
    }
}

#[derive(Default)]
struct Links {
    consumers: BTreeMap<String, Vec<Value>>,
    possible: BTreeMap<String, Vec<Value>>,
}

impl Links {
    fn collect(g: &Graph) -> Self {
        let mut out = Self::default();
        for (path, value) in &g.definitions {
            if path.contains("/@layout/")
                && let Some(file) = value["image"].as_str().filter(|s| !s.is_empty())
            {
                let table = if value["kind"].as_str().is_some_and(targets::widget_kind) {
                    &mut out.consumers
                } else {
                    &mut out.possible
                };
                table
                    .entry(file.to_ascii_lowercase())
                    .or_default()
                    .push(json!({"target":path,"path":"/image","kind":value["kind"]}));
            }
            if let Some(section) = path.strip_prefix("rulesmd.ini/")
                && let Some(file) = targets::model_for(g, section)
            {
                out.consumers
                    .entry(file.to_ascii_lowercase())
                    .or_default()
                    .push(json!({"target":path,"path":"/Image","kind":"unit-art"}));
                if let Some((stem, ext)) = file.rsplit_once('.')
                    && ext.eq_ignore_ascii_case("vxl")
                {
                    out.consumers
                        .entry(format!("{stem}.hva").to_ascii_lowercase())
                        .or_default()
                        .push(
                            json!({"target":path,"path":"/Image","kind":"unit-pose","body":file}),
                        );
                }
            }
            if path.starts_with("artmd.ini/")
                && let Some(file) = value["Model"].as_str()
            {
                out.possible
                    .entry(file.to_ascii_lowercase())
                    .or_default()
                    .push(json!({"target":path,"path":"/Model","kind":"art-slot"}));
            }
            if path.contains("/timelines/") {
                for (i, key) in value["keys"].as_array().into_iter().flatten().enumerate() {
                    if let Some(asset) = key["asset"].as_str() {
                        // These are type references. Do not pretend a matching
                        // stem is the same as the selected physical file.
                        out.possible.entry(asset.to_ascii_lowercase()).or_default()
                            .push(json!({"target":path,"path":format!("/keys/{i}/asset"),"kind":"type-name"}));
                    }
                }
            }
        }
        out
    }
}

fn draw_status(hud: &Value, draw: Option<&Value>, hash: Option<&str>, file: &str) -> Option<bool> {
    if hud["imageProbe"] != true {
        return None;
    }
    let Some(row) = draw else { return Some(false) };
    if row["submitted"] == false {
        return Some(false);
    }
    let observed = row["sha256"].as_str()?;
    Some(
        row["submitted"] == true
            && row["file"].as_str()?.eq_ignore_ascii_case(file)
            && row["resolved"].as_str()?.eq_ignore_ascii_case(file)
            && observed == hash?,
    )
}

fn comparison(same: Option<bool>) -> &'static str {
    match same {
        Some(true) => "identical",
        Some(false) => "different",
        None => "unavailable",
    }
}

// UI.set can change the button's command after the initial HUD was decoded.
// The image receipt alone does not include that frame's interaction target.
fn frame_command(hud: &Value, plugin: &str, widget: &str, command: &str) -> Option<bool> {
    let hit = hud["hits"]
        .as_array()?
        .iter()
        .find(|row| row["plugin"] == plugin && row["id"] == widget)?;
    Some(hit["kind"].as_str()? == "Button" && hit["command"].as_str()? == command)
}

/// A bound model, resolver identity and submitted page can corroborate
/// each other. None is a HUD atlas-upload receipt or proof of visibility.
fn model_rows(sample: &Value, name: &str, expected: Option<&str>) -> Vec<Value> {
    let mut items = vec![];
    for owner in sample["owners"].as_array().into_iter().flatten() {
        let material = &owner["material"];
        let body = &material["resolvedAtProbe"];
        let animation = &material["animation"];
        let matches = |entry: &Value| {
            entry["file"]
                .as_str()
                .is_some_and(|f| f.eq_ignore_ascii_case(name))
        };
        let (slot, file) = if matches(body) {
            ("body", body)
        } else if matches(animation) {
            ("animation", animation)
        } else {
            continue;
        };
        let page = match material["catalog"].as_str() {
            Some("vxl") => owner["voxelPage"] == true,
            Some("glb") => owner["modelPage"] == true,
            _ => false,
        };
        items.push(
            json!({"display":owner["display"],"type":owner["type"],"slot":slot,
            "modelType":material["modelType"],"catalog":material["catalog"],"pageSubmitted":page,
            "lookup":file,"lookupMatches":expected.zip(file["sha256"].as_str()).map(|(a,b)|a==b),
            "ownerPixels":owner["coverage"]["pixels"]}),
        );
        if items.len() == 32 {
            break;
        }
    }
    items
}

fn catalog_receipt(rows: &[Value]) -> bool {
    rows.iter().any(|row| {
        row["pageSubmitted"] == true
            && row["lookupMatches"] == true
            && row["lookup"]["modSupplies"] == true
    })
}

fn paired_pose<'a>(image: &'a Image, file: &str) -> Option<(&'a str, String)> {
    let (stem, ext) = file.rsplit_once('.')?;
    if !ext.eq_ignore_ascii_case("vxl") {
        return None;
    }
    let expected = format!("{stem}.hva");
    image.files.iter().find_map(|(name, data)| {
        name.eq_ignore_ascii_case(&expected)
            .then(|| (name.as_str(), sha256_hex(data)))
    })
}

fn binding(
    s: &Service,
    image: &Image,
    g: &Graph,
    file: &str,
    target: &Value,
    build: Option<&Checked>,
    sample: &Value,
) -> Result<Value> {
    let slot = Slot::resolve(image, g, target)?;
    let status = slot.status(image, g, file)?;
    let hash = image.files.get(file).map(|b| sha256_hex(b));
    let actual = slot.current(g);
    let hud = &sample["hud"];
    let draw = slot.draw(hud);
    let drawn = matches!(slot, Slot::Widget { .. })
        .then(|| draw_status(hud, draw, hash.as_deref(), file))
        .flatten();
    let mut result = json!({"target":target,"expected":file,"actual":actual,"matched":status=="matched",
        "status":status,"drawn":drawn,"submission":draw,"packageMatched":null,"packageDrawn":null});
    let companion = paired_pose(image, file);
    let requires_pose = file.to_ascii_lowercase().ends_with(".vxl");
    if matches!(slot, Slot::Unit { .. }) {
        let mut evidence = model_rows(sample, file, hash.as_deref());
        evidence.retain(|r| {
            r["type"]
                .as_str()
                .zip(target["section"].as_str())
                .is_some_and(|(a, b)| a.eq_ignore_ascii_case(b))
        });
        result["modelEvidence"] = json!(evidence);
        if requires_pose {
            let validation = image.files.get(file).map(|bytes| {
                let details = assets::inspect_binding(file, bytes)?;
                let (stem, _) = file.rsplit_once('.').context("missing file suffix")?;
                slot.verify_pose(image, stem, &details)
            });
            let error = validation.and_then(Result::err).map(|e| e.to_string());
            result["companion"] = json!({
                "file":companion.as_ref().map(|v| v.0),
                "packageFile":build.and_then(|b|companion.as_ref()
                    .and_then(|(name,_)|resource_key(&b.archive.image,name))),
                "sha256":companion.as_ref().map(|v| &v.1),
                "valid":companion.is_some() && error.is_none(), "error":error,
                "packageSameBytes":build.map(|b|companion.as_ref()
                    .is_some_and(|(name,sha)|b.hash(name)==Some(sha.as_str())))
            });
            if status == "matched" && result["companion"]["valid"] != true {
                result["matched"] = json!(false);
                result["status"] = json!(if companion.is_none() {
                    "missing-companion"
                } else {
                    "invalid-companion"
                });
            }
        }
    }
    if let Some(checked) = build {
        result["packageFile"] = json!(resource_key(&checked.archive.image, file));
        if let Slot::Widget {
            skill: Some(skill),
            widget,
            ..
        } = &slot
        {
            // The package's HUD contains the command, but no ability ID.
            // Only an identical compiled rules record lets us use the
            // snapshot's typed ability -> command declaration as evidence.
            let same = pack::same_gameplay(s, image, &checked.archive.image).ok();
            result["skill"] = json!({
                "ability":skill.ability, "command":skill.command, "widget":widget,
                "packageGameplay":comparison(same)
            });
            if same != Some(true) {
                result["packageActual"] = Value::Null;
                return Ok(result);
            }
        }
        let in_archive = slot.packed(&checked.huds, &checked.archive.image, file)?;
        let verified = hash
            .as_deref()
            .is_some_and(|sha| Some(sha) == checked.hash(file));
        result["packageActual"] = json!(in_archive);
        result["packageMatched"] = json!(
            verified
                && (!requires_pose
                    || (result["companion"]["valid"] == true
                        && result["companion"]["packageSameBytes"] == true))
                && in_archive
                    .as_deref()
                    .is_some_and(|n| n.eq_ignore_ascii_case(file))
        );
        if sample["package"] == checked.archive.descriptor["id"] && sample["compiled"] == true {
            let mut submitted = drawn.map(|yes| yes && result["packageMatched"] == true);
            if submitted == Some(true)
                && let Slot::Widget {
                    plugin,
                    widget,
                    skill: Some(skill),
                } = &slot
            {
                submitted = frame_command(hud, plugin, widget, &skill.command);
                result["skill"]["frameCommand"] = json!(comparison(submitted));
            }
            result["packageDrawn"] = json!(submitted);
        }
    }
    Ok(result)
}

fn recipes(
    service: &mut Service,
    image: &Image,
    id: Option<&str>,
    file: Option<&str>,
) -> Result<Value> {
    let base = image.revision();
    let list = assets::run(service, "list", &json!({}))?;
    ensure!(
        list["base"] == base,
        "conflict: project changed during asset query"
    );
    let requested = id.or_else(|| {
        list["items"]
            .as_array()?
            .iter()
            .find(|row| file.is_some_and(|s| row["output"] == s))?["id"]
            .as_str()
    });
    if let Some(recipe) = requested {
        ensure!(
            list["items"]
                .as_array()
                .is_some_and(|v| v.iter().any(|r| r["id"] == recipe)),
            "unknown asset recipe"
        );
        let details = assets::run(service, "inspect", &json!({"id":recipe}))?;
        ensure!(
            details["base"] == base,
            "conflict: project changed during recipe inspection"
        );
        return Ok(details);
    }
    Ok(list)
}

pub(super) fn query(s: &mut Service, p: &Value) -> Result<Value> {
    let id = p.get("id").map(|_| field(p, "id")).transpose()?;
    let filter = p
        .get("file")
        .map(|_| content::name(field(p, "file")?))
        .transpose()?;
    ensure!(id.is_none() || filter.is_none(), "choose recipe id or file");
    ensure!(
        p.get("trial").is_some() == p.get("frame").is_some(),
        "trial and frame are a pair"
    );
    let image = Image::read(&s.ws)?;
    let filter = filter.map(|name| resource_key(&image, name).unwrap_or(name));
    let recipe = recipes(s, &image, id, filter)?;
    let file = if id.is_some() {
        Some(content::name(field(&recipe["recipe"], "output")?)?)
    } else {
        filter
    };
    let pack = p
        .get("package")
        .map(|_| Checked::load(&s.ws, field(p, "package")?))
        .transpose()?;
    let sample = if let Some(trial) = p.get("trial") {
        frame(s, &json!({"trial":trial,"frame":p["frame"]}))?
    } else {
        Value::Null
    };
    if let Some(pkg) = &pack
        && sample["package"].is_string()
    {
        ensure!(
            sample["package"] == pkg.archive.descriptor["id"],
            "capture belongs to a different package"
        );
    }
    let graph = Graph::new(&image)?;
    let links = Links::collect(&graph);
    let registered = targets::registration(&image)?;
    let target = if let Some(t) = p.get("target") {
        binding(
            s,
            &image,
            &graph,
            file.context("target requires file or id")?,
            t,
            pack.as_ref(),
            &sample,
        )?
    } else {
        Value::Null
    };
    let names = if let Some(k) = file {
        if image.files.contains_key(k) {
            ensure!(
                content::role_kind(&image, k) == "resource",
                "file is not a resource"
            );
        }
        vec![k]
    } else {
        image
            .files
            .keys()
            .filter(|k| !k.contains('/') && content::role_kind(&image, k) == "resource")
            .map(String::as_str)
            .collect()
    };
    let limit = number(p, "limit", 1, 256, 128)? as usize;
    let mut items = Vec::new();
    for &name in names.iter().take(limit) {
        let installed = image.files.get(name).map(|b| sha256_hex(b));
        let sha = pack.as_ref().and_then(|b| b.hash(name));
        let registry = registered.get(name);
        let lookup = name.to_ascii_lowercase();
        let stem = lookup.rsplit_once('.').map(|(stem, _)| stem);
        let refs = links
            .consumers
            .get(&lookup)
            .map(Vec::as_slice)
            .unwrap_or_default();
        let hints = links
            .possible
            .get(&lookup)
            .into_iter()
            .chain(stem.and_then(|s| links.possible.get(s)))
            .flatten()
            .take(16)
            .collect::<Vec<_>>();
        let uploaded = sample["hud"]["images"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|i| {
                i["file"]
                    .as_str()
                    .is_some_and(|k| k.eq_ignore_ascii_case(name))
            })
            .take(32)
            .collect::<Vec<_>>();
        let source = recipe["items"]
            .as_array()
            .and_then(|a| a.iter().find(|r| r["output"] == name));
        let models = model_rows(&sample, name, installed.as_deref());
        let status = if installed.is_none() {
            "missing-file"
        } else if !refs.is_empty() {
            "bound"
        } else if catalog_receipt(&models) {
            "runtime-catalog"
        } else if !hints.is_empty() {
            "unresolved"
        } else {
            "unbound"
        };
        items.push(json!({"file":name,"status":status,"sha256":installed,"registered":registry.is_some(),
            "plugins":registry,"references":refs.iter().take(32).collect::<Vec<_>>(),
            "referenceCount":refs.len(),"hints":hints,"recipe":source,"packageSha256":sha,
            "packageFile":pack.as_ref().and_then(|b|resource_key(&b.archive.image,name)),
            "packed":pack.as_ref().map(|_|sha.is_some()),"packageSameBytes":pack.as_ref().map(|_|sha.is_some() && installed.as_deref()==sha),
            "modelEvidence":models,"submissions":uploaded}));
    }
    Ok(
        json!({"base":image.revision(),"files":items,"total":names.len(),"limited":names.len()>limit,
        "requestedFile":p.get("file"),"binding":target,"package":p.get("package"),"trial":p.get("trial"),"frame":p.get("frame"),
        "capturePackage":sample["package"],"recipe":recipe.get("recipe"),"recipeDiagnostics":recipe.get("diagnostics"),
        "scope":"Project declarations and typed slots. Unbound means no recognized authored consumer. Lua, archive fallbacks, skin swaps and logical effect names can select other files. Package match verifies slot and bytes. Skills require an identical compiled gameplay record to verify the ability and command. Model evidence pairs the loaded body catalog with a resolver lookup and page kind, not the uploaded pixels. Drawn verifies an atlas upload and submitted HUD node, not final pixel visibility."}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provenance_skill_package_requires_the_same_ability_even_when_the_button_was_drawn()
    -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().join("Mods/Beacon");
        create_project(&root)?;
        let data = |ability: &str, command: &str| {
            json!({"files":["beacon.dds"],"tags":["Lit"],
                "effects":{"Charge":{"kind":"tag","tags":["Lit"],"duration":12}},
                "abilities":{(ability):{"command":command,"effects":["Charge"]}}})
        };
        let path = "Plugins/Main/game.json";
        fs::write(root.join(path), data("OldPulse", "lamp").to_string())?;
        fs::write(
            root.join("Plugins/Main/ui.json"),
            json!([
                {"kind":"button","w":64,"h":24,"command":"lamp","id":"lamp","image":"beacon.dds"},
                {"kind":"button","w":64,"h":24,"command":"other","id":"spare","image":"beacon.dds"}
            ])
            .to_string(),
        )?;
        fs::write(root.join("beacon.dds"), b"same icon")?;
        let mut s = Service::new(Workspace::open(&root, None, false)?, None);
        let original = Image::read(&s.ws)?;
        let built = s.call("pack.build", &json!({"base":original.revision()}))?;
        let package = Checked::load(&s.ws, field(&built, "id")?)?;
        let sample = json!({"package":built["id"],"compiled":true,
            "hud":{"imageProbe":true,
                "hits":[{"plugin":"user.main","id":"lamp","kind":"Button","command":"lamp"}],
                "images":[{"plugin":"user.main","widget":"lamp",
                "file":"beacon.dds","resolved":"beacon.dds","submitted":true,
                "sha256":sha256_hex(b"same icon")}]}
        });
        let inspect_at = |image: &Image, target: &Value, frame: &Value| {
            binding(
                &s,
                image,
                &Graph::new(image)?,
                "beacon.dds",
                target,
                Some(&package),
                frame,
            )
        };
        let inspect = |image: &Image, target: &Value| inspect_at(image, target, &sample);
        let mut skill = json!({"kind":"skill","plugin":"user.main","ability":"OldPulse"});
        let valid = inspect(&original, &skill)?;
        assert_eq!(valid["matched"], true);
        assert_eq!(valid["packageMatched"], true);
        assert_eq!(valid["packageDrawn"], true);
        assert_eq!(valid["skill"]["packageGameplay"], "identical");
        assert_eq!(valid["skill"]["frameCommand"], "identical");

        let mut changed = sample.clone();
        changed["hud"]["hits"][0]["command"] = json!("other");
        let rerouted = inspect_at(&original, &skill, &changed)?;
        assert_eq!(rerouted["drawn"], true);
        assert_eq!(rerouted["packageMatched"], true);
        assert_eq!(rerouted["packageDrawn"], false);
        assert_eq!(rerouted["skill"]["frameCommand"], "different");
        changed["hud"]["hits"] = json!([]);
        let missing = inspect_at(&original, &skill, &changed)?;
        assert_eq!(missing["packageDrawn"], Value::Null);
        assert_eq!(missing["skill"]["frameCommand"], "unavailable");

        let mut invalid = original.clone();
        invalid.put("rules.lua".into(), vec![0xff].into())?;
        let unknown = inspect(&invalid, &skill)?;
        assert_eq!(unknown["skill"]["packageGameplay"], "unavailable");
        assert_eq!(unknown["packageMatched"], Value::Null);
        assert_eq!(unknown["packageDrawn"], Value::Null);

        // The cached build, command, HUD, DDS and frame are still the old ones.
        let mut renamed = original.clone();
        renamed.write_json(path.into(), &data("Pulse", "lamp"))?;
        skill["ability"] = json!("Pulse");
        for explicit in [false, true] {
            if explicit {
                skill["widget"] = json!("lamp");
            }
            let stale = inspect(&renamed, &skill)?;
            assert_eq!(stale["matched"], true);
            assert_eq!(stale["drawn"], true);
            assert_eq!(stale["skill"]["packageGameplay"], "different");
            for key in ["packageActual", "packageMatched", "packageDrawn"] {
                assert_eq!(stale.get(key), Some(&Value::Null), "{stale}");
            }
        }
        let ui = inspect(
            &renamed,
            &json!({"kind":"ui","plugin":"user.main","widget":"lamp"}),
        )?;
        assert_eq!(ui["packageDrawn"], true);

        // Same ability ID, different command. The old button must not
        // establish the new binding even if explicitly requested.
        renamed.write_json(path.into(), &data("OldPulse", "other"))?;
        skill["ability"] = json!("OldPulse");
        let wrong = inspect(&renamed, &skill)?;
        assert_eq!(wrong["status"], "missing-target");
        assert!(wrong["packageMatched"] != true);
        assert!(wrong["packageDrawn"] != true);

        // A HUD-only change keeps the game record identical, so compare
        // the actual packaged button and command independently.
        let mut moved = original.clone();
        moved.write_json(
            "Plugins/Main/ui.json".into(),
            &json!([
                {"kind":"button","w":64,"h":24,"command":"lamp","id":"spare","image":"beacon.dds"}
            ]),
        )?;
        skill["widget"] = json!("spare");
        let moved = inspect(&moved, &skill)?;
        assert_eq!(moved["matched"], true);
        assert_eq!(moved["skill"]["packageGameplay"], "identical");
        assert_eq!(moved["packageMatched"], false);
        assert_eq!(moved["packageDrawn"], false);
        Ok(())
    }

    #[test]
    fn provenance_skill_requires_a_nested_ability_declaration() -> Result<()> {
        let mut image = Image::default();
        image.edit(&json!({"op":"plugin","id":"lab","folder":"Arc",
            "data":{"abilities/Pulse":{"command":"lamp"}},
            "layout":[{"kind":"button","id":"lamp","command":"lamp","image":"a.dds"}]}))?;
        let target = json!({"kind":"skill","plugin":"lab","ability":"Pulse"});
        assert!(matches!(
            Slot::resolve(&image, &Graph::new(&image)?, &target)?,
            Slot::Missing
        ));
        Ok(())
    }

    #[test]
    fn provenance_key_keeps_case_and_never_strips_a_directory() {
        let mut image = Image::default();
        image
            .files
            .insert("Name.Ui.DDS".to_string(), Default::default());
        image
            .files
            .insert("nested/test.dds".to_string(), Default::default());
        assert_eq!(resource_key(&image, "name.ui.dds"), Some("Name.Ui.DDS"));
        assert_eq!(resource_key(&image, "test.dds"), None);
        assert_eq!(
            resource_key(&image, "NESTED/TEST.DDS"),
            Some("nested/test.dds")
        );
    }

    #[test]
    fn provenance_model_receipt_needs_matching_bytes_and_submitted_page() {
        let mut sample = json!({"owners":[{"voxelPage":true,"material":{"catalog":"vxl",
            "resolvedAtProbe":{"file":"MTNK.VXL","sha256":"abc","modSupplies":true}}}]});
        let rows = |s: &Value, expected| model_rows(s, "mtnk.vxl", expected);
        assert!(catalog_receipt(&rows(&sample, Some("abc"))));
        assert!(!catalog_receipt(&rows(&sample, Some("other"))));
        assert!(!catalog_receipt(&rows(&sample, None)));
        sample["owners"][0]["voxelPage"] = json!(false);
        assert!(!catalog_receipt(&rows(&sample, Some("abc"))));
        sample["owners"][0]["voxelPage"] = json!(true);
        sample["owners"][0]["material"]["resolvedAtProbe"]["modSupplies"] = json!(false);
        assert!(!catalog_receipt(&rows(&sample, Some("abc"))));
    }

    #[test]
    fn provenance_missing_draw_evidence_is_not_a_negative_observation() {
        assert_eq!(draw_status(&Value::Null, None, None, "a.dds"), None);
        let hud = json!({"imageProbe":true});
        assert_eq!(draw_status(&hud, None, Some("ok"), "a.dds"), Some(false));
        let row = json!({"submitted":true,"file":"a.dds","resolved":"a.dds","sha256":"ok"});
        assert_eq!(
            draw_status(&hud, Some(&row), Some("ok"), "a.dds"),
            Some(true)
        );
        assert_eq!(
            draw_status(&hud, Some(&row), Some("other"), "a.dds"),
            Some(false)
        );
    }

    #[test]
    fn provenance_file_registration_is_not_a_consumer() {
        let mut g = Graph::default();
        g.link("a.dds".into(), "lab/files", "");
        g.link("a.dds".into(), "@image/a.dds", "");
        assert!(Links::collect(&g).consumers.is_empty());
        g.definitions.insert(
            "lab/@layout/lamp".into(),
            json!({"kind":"button","image":"a.dds"}),
        );
        assert_eq!(Links::collect(&g).consumers["a.dds"].len(), 1);
        g.definitions.insert(
            "rulesmd.ini/APOC".into(),
            json!({"Image":"MTNK","Strength":"300"}),
        );
        g.definitions
            .insert("artmd.ini/MTNK".into(), json!({"Voxel":true}));
        let index = Links::collect(&g);
        assert_eq!(index.consumers["mtnk.hva"][0]["kind"], "unit-pose");
        assert_eq!(index.consumers["mtnk.vxl"][0]["target"], "rulesmd.ini/APOC");
    }
}
