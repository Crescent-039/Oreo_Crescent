//! The same bounded compiler is used in the player, on staged edits and
//! after unpacking the actual archive. Nothing is installed in RenderFilters.
use super::{content::Image, *};
use oreo_fx::{Book, Envelope, MANIFEST, Particle};

fn read(image: &Image) -> Result<Option<Book>> {
    let Some((_, data)) = image
        .files
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(MANIFEST))
    else {
        return Ok(None);
    };
    oreo_fx::load(data, |file, max| {
        let mut hits = image
            .files
            .iter()
            .filter(|(key, _)| key.eq_ignore_ascii_case(file));
        let (_, bytes) = hits
            .next()
            .with_context(|| format!("missing {file} in game.json files"))?;
        ensure!(
            hits.next().is_none() && bytes.len() <= max,
            "ambiguous or oversized {file}"
        );
        Ok(bytes.clone())
    })
    .map(Some)
}
pub(super) fn check(image: &Image) -> Result<Option<Value>> {
    let Some(book) = read(image)? else {
        return Ok(None);
    };
    let mut report = oreo_fx::receipt(&book);
    for (name, bytes) in &image.files {
        if book.files.keys().any(|f| f.eq_ignore_ascii_case(name)) {
            report["sha256"][name] = json!(sha256_hex(bytes));
        }
    }
    Ok(Some(report))
}

pub(super) fn describe() -> Value {
    let mut v = oreo_fx::capabilities();
    v["edit"] = json!({"op":"fx","plugin":"example","spec":{"schema":oreo_fx::VERSION,
        "materials":{"lens":{"shader":"lens.fx.wgsl"}},
        "effects":{"pulse":{"radius":5,"duration":32,"layers":[{"material":"lens"}]}},
        "bindings":[{"event":"launch","effect":"pulse"}]},
        "shaders":{"lens.fx.wgsl":"fn shade(f: Fx) -> vec4f { let w = fx_ring(length(f.local),f.phase,0.09); return vec4f(fx_scene(f.pixel - f.local*w*8.0).rgb,w); }"}});
    v["atlases"] = json!({"input":"Ordered PNG files or APNG clips under Assets/. Set frames and atlas on the matching material. Divisor 1..8.",
        "example":[{"output":"cloud.png","sources":["Cloud/FX_000.png","Cloud/FX_001.png"],"divisor":2}]});
    v["replace"] = json!(
        "Supply expected as a filename to previous SHA-256 map for each replaced resource. Use a project transaction."
    );
    v
}

fn resources(spec: &Value, shaders: Option<&Value>) -> Result<Vec<(String, Vec<u8>)>> {
    let mut data = Vec::new();
    let raw = serde_json::to_vec_pretty(spec)?;
    ensure!(raw.len() <= oreo_fx::MAX_DOCUMENT, "oversized {MANIFEST}");
    data.push((MANIFEST.to_owned(), raw));
    if let Some(files) = shaders {
        let files = files.as_object().context("shaders must be an object")?;
        ensure!(files.len() <= 48, "too many shaders");
        for (name, text) in files {
            ensure!(
                oreo_fx::identifier(name) && name.to_ascii_lowercase().ends_with(".fx.wgsl"),
                "expected NAME.fx.wgsl"
            );
            let text = text.as_str().context("shader source must be text")?;
            ensure!(text.len() <= oreo_fx::MAX_SHADER, "oversized shader");
            ensure!(
                spec["materials"]
                    .as_object()
                    .is_some_and(|m| m.values().any(|v| v["shader"] == name.as_str())),
                "{name} is not referenced by this manifest"
            );
            data.push((name.clone(), text.as_bytes().to_vec()));
        }
    }
    Ok(data)
}

pub(super) fn edit(ws: &Workspace, image: &mut Image, v: &Value) -> Result<()> {
    object(v, "op plugin spec shaders? expected? atlases?")?;
    let id = field(v, "plugin")?;
    let mut files = resources(&v["spec"], v.get("shaders"))?;
    files.extend(assets::sheets::render(ws, v)?);
    for (name, bytes) in files {
        let old = v
            .get("expected")
            .and_then(|m| m.get(&name))
            .map(|value| value.as_str().context("expected prior SHA-256"))
            .transpose()?;
        image.import(id, &name, bytes, old)?;
    }
    Ok(())
}

pub(super) fn validate(s: &Service, p: &Value) -> Result<Value> {
    let mut image = Image::read(&s.ws)?;
    if let Some(spec) = p.get("spec") {
        let mut files = resources(spec, p.get("shaders"))?;
        files.extend(assets::sheets::render(&s.ws, p)?);
        for (name, bytes) in files {
            image.put(name, bytes.into())?;
        }
    } else {
        ensure!(
            p.get("shaders").is_none() && p.get("atlases").is_none(),
            "supply spec with shaders or atlases"
        );
    }
    check(&image)?.context("no BattleFX.json is declared")
}

/// Sample the actual runtime curves without launch, visibility or GPU work.
pub(super) fn sample(s: &Service, p: &Value) -> Result<Value> {
    let image = Image::read(&s.ws)?;
    let book = read(&image)?.context("missing BattleFX.json")?;
    let key = field(p, "effect")?;
    let e = book.manifest.effects.get(key).context("unknown effect")?;
    let tick = number(p, "frame", 0, oreo_fx::MAX_DURATION.into(), 0)? as u32;
    let seed = number(p, "seed", 0, u32::MAX.into(), 1)? as u32;
    let target = if let Some(t) = p.get("target") {
        serde_json::from_value::<[f32; 2]>(t.clone())?
    } else {
        [120.0, -30.0]
    };
    let fraction = number(p, "subframe", 0, 999, 0)? as f32 / 1000.;
    let viewport = if let Some(v) = p.get("viewport") {
        serde_json::from_value::<[u16; 2]>(v.clone())?
    } else {
        [1024, 768]
    };
    ensure!(viewport.iter().all(|v| *v > 0), "empty viewport");
    let env = Envelope {
        origin: [0.0; 2],
        target,
        screen: [0.0; 2],
        radius: e.radius * 30.0,
        age: (tick % e.duration) as f32 + fraction,
        duration: e.duration as f32,
        strength: e.strength,
        seed,
        params: e.values(&BTreeMap::new())?,
    };
    let mut active = 0;
    let path = if let Some(raw) = p.get("path") {
        let coords = serde_json::from_value::<Vec<[f32; 2]>>(raw.clone())?;
        ensure!(
            (1..=65).contains(&coords.len()) && coords.iter().flatten().all(|x| x.abs() <= 1e6),
            "expected up to 65 finite path points"
        );
        Some(coords)
    } else {
        None
    };
    let facing = number(p, "facing", 0, 255, 0)? as u16;
    let mut needs_models = Vec::new();
    let mut samples = Vec::new();
    if e.cycles == 0 || tick / e.duration < e.cycles {
        for (layer, l) in e.layers.iter().enumerate() {
            let mut env = env;
            let mut rotation = 0.;
            if let Some(mount) = &l.socket {
                if mount.node.is_some() {
                    needs_models.push(layer);
                }
                if mount.required {
                    continue;
                }
                let (shift, angle) =
                    vera20k_core::util::flh_transform::flat_marker(facing << 8, mount.flh);
                let point = if l.anchor == oreo_fx::Anchor::Target {
                    &mut env.target
                } else {
                    &mut env.origin
                };
                for i in 0..2 {
                    point[i] += shift[i];
                }
                if mount.orient {
                    rotation = angle;
                }
            }
            for index in 0..l.count {
                let segment = oreo_fx::recorded_path(l, &env, index, |ago| {
                    if let Some(path) = &path {
                        if ago > path.len().saturating_sub(1) as f32 {
                            return None;
                        }
                        let a = path[ago.floor() as usize];
                        let b = path[ago.ceil() as usize];
                        Some(std::array::from_fn(|i| a[i] + (b[i] - a[i]) * ago.fract()))
                    } else {
                        (ago <= tick as f32).then(|| [-ago * 5., -ago * 1.5])
                    }
                });
                let Some(segment) = segment else {
                    continue;
                };
                if let Some(p) = oreo_fx::sample(
                    l,
                    &segment,
                    Particle {
                        layer: layer as u32,
                        index,
                    },
                ) {
                    active += 1;
                    if samples.len() < 256 {
                        let frames = book.manifest.materials[&l.material].frames();
                        let cursor = oreo_fx::directed_frame(l, &env, &p, frames, facing << 8);
                        let half = if l.fit_screen {
                            [
                                p.half[0] * viewport[0] as f32 * 0.5,
                                p.half[1] * viewport[1] as f32 * 0.5,
                            ]
                        } else {
                            p.half
                        };
                        samples.push(json!({"layer":layer,"order":l.order,"index":index,"material":l.material,
                           "center":p.center,"half":half,"opacity":p.opacity,"phase":p.phase,
                           "angle":p.angle+rotation,"strength":p.strength,"frame":cursor,"tile":((cursor*frames as f32+0.0001) as u32).min(frames-1),"params":p.params}));
                    }
                }
            }
        }
    }
    Ok(
        json!({"effect":key,"frame":tick,"subframe":fraction,"viewport":viewport,"active":active,"truncated":active>samples.len(),
        "glbLayersRequireTrial":needs_models,"facing":facing,
        "space":"unzoomed projected pixels; fallback FLH without live GLB; history reads path newest first, default is a synthetic trajectory","pathPoints":path.as_ref().map_or(0,Vec::len),"samples":samples}),
    )
}

/// Recover the source even if a material currently fails validation. Never
/// disclose a file unless the project's manifest declares it as a shader.
pub(super) fn inspect(s: &Service, p: &Value) -> Result<Value> {
    let image = Image::read(&s.ws)?;
    let mut v = json!({"revision":image.revision(),"plugins":image.roles.keys().collect::<Vec<_>>(),
        "spec":null,"expected":{}});
    let Some((key, raw)) = image
        .files
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(MANIFEST))
    else {
        ensure!(p.get("shader").is_none(), "no BattleFX manifest");
        return Ok(v);
    };
    v["expected"][key] = json!(sha256_hex(raw));
    ensure!(raw.len() <= oreo_fx::MAX_DOCUMENT, "oversized manifest");
    let spec: Value = match serde_json::from_slice(raw) {
        Ok(v) => v,
        Err(e) => {
            v["diagnostic"] = json!(e.to_string());
            v["source"] = json!(String::from_utf8_lossy(raw));
            return Ok(v);
        }
    };
    let requested = p
        .get("shader")
        .map(|x| x.as_str().context("shader must be a string"))
        .transpose()?;
    let mut missing = std::collections::BTreeSet::new();
    for mat in spec["materials"]
        .as_object()
        .into_iter()
        .flat_map(|obj| obj.values())
    {
        for kind in ["shader", "texture", "auxiliary"] {
            let Some(name) = mat[kind].as_str() else {
                continue;
            };
            let ext = if kind == "shader" { ".fx.wgsl" } else { ".png" };
            if !oreo_fx::identifier(name) || !name.to_ascii_lowercase().ends_with(ext) {
                continue;
            }
            let Some((path, bytes)) = image
                .files
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(name))
            else {
                missing.insert(name);
                continue;
            };
            if v["expected"].get(path).is_none() {
                v["expected"][path] = json!(sha256_hex(bytes));
            }
            if kind == "shader" && requested == Some(name) {
                ensure!(bytes.len() <= oreo_fx::MAX_SHADER, "oversized shader");
                v["shader"] = json!({"file":path,"source":std::str::from_utf8(bytes)?});
            }
        }
    }
    ensure!(
        requested.is_none() || v.get("shader").is_some(),
        "shader is not declared or is missing"
    );
    v["missing"] = json!(missing);
    v["spec"] = spec;
    Ok(v)
}

pub(super) fn profile(s: &Service, p: &Value) -> Result<Value> {
    let image = Image::read(&s.ws)?;
    let book = read(&image)?.context("no BattleFX manifest")?;
    let key = field(p, "effect")?;
    let e = book.manifest.effects.get(key).context("unknown effect")?;
    let copies = number(p, "copies", 1, oreo_fx::MAX_LIVE as u64, 1)? as usize;
    let quality = number(p, "quality", 0, 2, 2)? as usize;
    let cap = [512, 1536, oreo_fx::MAX_INSTANCES][quality];
    // Exact interval sweep for the authored particle windows of one cycle.
    // Do not loop over a possibly very long duration or every identical cast.
    let mut changes = BTreeMap::<u32, i64>::new();
    let mut phases = std::collections::BTreeSet::new();
    let mut reads = std::collections::BTreeSet::new();
    let (mut candidates, mut omitted, mut coverage, mut terrain) = (0usize, 0usize, false, false);
    for l in &e.layers {
        let id = if usize::from(l.min_quality) <= quality {
            &l.material
        } else if let Some(ref k) = l.fallback {
            k
        } else {
            omitted += l.count as usize;
            continue;
        };
        let m = &book.manifest.materials[id];
        let shader = &book.shaders[&m.shader];
        let stage = (m.stage, m.pass);
        phases.insert(stage);
        if shader.scene {
            reads.insert(stage);
        }
        coverage |= shader.owners || l.mask != oreo_fx::Mask::None;
        terrain |= shader.terrain;
        candidates += l.count as usize;
        let span = l.span.unwrap_or(1. - l.start - l.stagger);
        for i in 0..l.count {
            let offset = l.stagger * i as f32 / (l.count - 1).max(1) as f32;
            let at = |t: f32| (t * e.duration as f32).ceil().clamp(0., e.duration as f32) as u32;
            let first = at(l.start + offset);
            let end = at(l.start + offset + span);
            *changes.entry(first).or_default() += 1;
            *changes.entry(end).or_default() -= 1;
        }
    }
    let (mut now, mut peak, mut first) = (0i64, 0i64, 0u32);
    for (t, d) in changes {
        now += d;
        if now > peak {
            peak = now;
            first = t;
        }
    }
    let count = peak as usize * copies;
    let visits = candidates * copies;
    let max_visits = [2048, 6144, 16384][quality];
    Ok(
        json!({"effect":key,"quality":quality,"copies":copies,"cycleTicks":e.duration,
        "peakWindows":count,"firstPeak":first,"cap":cap,"overInstanceBudget":count>cap,
        "visits":visits,"visitLimit":max_visits,"overVisitBudget":visits>max_visits,
        "disabledByQuality":omitted*copies,"phaseUpperBound":phases.len(),"sceneCopyUpperBound":reads.len(),
        "unitMask":coverage,"terrainMask":terrain,
        "packageTextureBytes":book.textures.values().map(|t|t.rgba.len()).sum::<usize>(),
        "basis":"Estimated active integer tick windows. Ignores transparency, pixel cost, occlusion and camera. Use a field trial for measured coverage."}),
    )
}

pub(super) fn recheck(ws: &Workspace, image: &Image, edits: &Value) -> Result<()> {
    for e in edits
        .as_array()
        .into_iter()
        .flatten()
        .filter(|v| v["op"] == "fx" && v.get("atlases").is_some())
    {
        for (key, bytes) in assets::sheets::render(ws, e)? {
            ensure!(
                image
                    .files
                    .get(&key)
                    .is_some_and(|s| s.as_ref() == bytes.as_slice()),
                "conflict: source frames for {key} changed before commit"
            );
        }
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fx_contract_example_and_broken_package() {
        let edit = &describe()["edit"];
        let mut image = Image::default();
        for (k, data) in resources(&edit["spec"], edit.get("shaders")).unwrap() {
            image.put(k, data.into()).unwrap();
        }
        assert_eq!(
            check(&image).unwrap().unwrap()["effects"]["pulse"]["instances"],
            1
        );
        image.files.remove("lens.fx.wgsl");
        assert!(check(&image).is_err());
        image.files.remove(MANIFEST);
        assert!(check(&image).unwrap().is_none());
    }
}
