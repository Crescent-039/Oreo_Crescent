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

pub(super) fn edit(image: &mut Image, v: &Value) -> Result<()> {
    object(v, "op plugin spec shaders? expected?")?;
    let id = field(v, "plugin")?;
    for (name, bytes) in resources(&v["spec"], v.get("shaders"))? {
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
        for (name, bytes) in resources(spec, p.get("shaders"))? {
            image.put(name, bytes.into())?;
        }
    } else {
        ensure!(p.get("shaders").is_none(), "supply spec with shaders");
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
    let env = Envelope {
        origin: [0.0; 2],
        target,
        screen: [0.0; 2],
        radius: e.radius * 30.0,
        age: (tick % e.duration) as f32,
        duration: e.duration as f32,
        strength: e.strength,
        seed,
        params: e.values(&BTreeMap::new())?,
    };
    let mut active = 0;
    let mut samples = Vec::new();
    if e.cycles == 0 || tick / e.duration < e.cycles {
        for (layer, l) in e.layers.iter().enumerate() {
            for index in 0..l.count {
                if let Some(p) = oreo_fx::sample(
                    l,
                    &env,
                    Particle {
                        layer: layer as u32,
                        index,
                    },
                ) {
                    active += 1;
                    if samples.len() < 256 {
                        samples.push(json!({"layer":layer,"index":index,"material":l.material,
                           "center":p.center,"half":p.half,"opacity":p.opacity,"phase":p.phase,
                           "angle":p.angle,"strength":p.strength,"frame":p.frame,"params":p.params}));
                    }
                }
            }
        }
    }
    Ok(
        json!({"effect":key,"frame":tick,"active":active,"truncated":active>samples.len(),
        "space":"unzoomed projected pixels; synthetic endpoints","samples":samples}),
    )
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
