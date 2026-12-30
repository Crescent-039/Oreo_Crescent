use super::*;
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{collections::BTreeSet, sync::Arc};

#[derive(Debug)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

#[derive(Debug)]
pub struct Book {
    pub manifest: Manifest,
    pub shaders: BTreeMap<String, Shader>,
    pub textures: BTreeMap<String, Image>,
    pub files: BTreeMap<String, usize>,
}

fn decode(data: &[u8], remaining: usize) -> Result<Image> {
    let mut decoder =
        png::Decoder::new_with_limits(std::io::Cursor::new(data), png::Limits { bytes: 96 << 20 });
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info()?;
    let (width, height) = reader.info().size();
    ensure!(
        (1..=4096).contains(&width)
            && (1..=4096).contains(&height)
            && (width * height) as usize <= remaining,
        "PNG dimensions or aggregate pixel budget exceeded"
    );
    ensure!(
        reader.info().animation_control.is_none(),
        "use a PNG atlas instead of APNG"
    );
    let mut raw = vec![
        0;
        reader
            .output_buffer_size()
            .context("invalid PNG output size")?
    ];
    let image = reader.next_frame(&mut raw)?;
    ensure!(
        image.bit_depth == png::BitDepth::Eight,
        "unsupported PNG bit depth"
    );
    use png::ColorType::*;
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    match image.color_type {
        Rgba => rgba = raw,
        Rgb => {
            for p in raw.chunks_exact(3) {
                rgba.extend([p[0], p[1], p[2], 255]);
            }
        }
        GrayscaleAlpha => {
            for p in raw.chunks_exact(2) {
                rgba.extend([p[0], p[0], p[0], p[1]]);
            }
        }
        Grayscale => {
            for c in raw {
                rgba.extend([c, c, c, 255]);
            }
        }
        Indexed => bail!("indexed PNG failed to expand"),
    }
    ensure!(
        rgba.len() == (width * height * 4) as usize,
        "malformed PNG data"
    );
    Ok(Image {
        width,
        height,
        rgba,
    })
}

fn asset(k: &str, ext: &str) -> Result<()> {
    let root = k.split('.').next().unwrap_or("").to_ascii_uppercase();
    ensure!(
        identifier(k)
            && k.to_ascii_lowercase().ends_with(ext)
            && !matches!(root.as_str(), "CON" | "AUX" | "PRN" | "NUL")
            && !(root.len() == 4
                && (root.starts_with("LPT") || root.starts_with("COM"))
                && root.as_bytes()[3].is_ascii_digit()),
        "expected a flat ASCII filename ending in {ext}, got {k}"
    );
    Ok(())
}

fn options(duration: Option<u32>, radius: Option<f32>, strength: Option<f32>) -> Result<()> {
    ensure!(
        duration.is_none_or(|n| (1..=MAX_DURATION).contains(&n)),
        "duration out of range"
    );
    ensure!(
        radius.is_none_or(|r| (0.01..=MAX_RADIUS).contains(&r)),
        "radius out of range"
    );
    ensure!(
        strength.is_none_or(|v| v.abs() <= 1024.0),
        "strength out of range"
    );
    Ok(())
}

impl Command {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.handle != 0 && self.fade <= 600,
            "invalid handle or fade"
        );
        ensure!(
            self.name.as_ref().is_none_or(|n| identifier(n))
                && (self.name.is_some() == matches!(self.op, Op::Spawn | Op::Signal)),
            "invalid effect name"
        );
        ensure!(
            self.params.len() <= 8
                && self
                    .params
                    .iter()
                    .all(|(k, v)| identifier(k) && v.abs() <= 65536.0),
            "invalid dynamic parameter"
        );
        for [x, y, z] in [self.position, self.destination].into_iter().flatten() {
            ensure!(
                (0..=262143).contains(&x)
                    && (0..=262143).contains(&y)
                    && (-65536..=65536).contains(&z),
                "invalid world point"
            );
        }
        ensure!(
            [
                self.position.is_some(),
                self.cell.is_some(),
                self.waypoint.is_some(),
                self.follow.is_some()
            ]
            .into_iter()
            .filter(|v| *v)
            .count()
                <= 1
                && !(self.destination.is_some() && self.target.is_some()),
            "ambiguous anchors"
        );
        options(self.duration, self.radius, self.strength)
    }
}

fn layer(l: &Layer, m: &Manifest, nparams: usize) -> Result<()> {
    let mat = m.materials.get(&l.material).context("unknown material")?;
    if let Some(fallback) = &l.fallback {
        ensure!(
            m.materials
                .get(fallback)
                .is_some_and(|f| f.stage == mat.stage && f.pass == mat.pass),
            "fallback material must use the same stage and pass"
        );
    }
    ensure!(
        l.mask == Mask::None || mat.stage != Stage::Ground,
        "object masks require body or world stage"
    );
    ensure!(
        l.min_quality <= 2 && (1..=1024).contains(&l.count),
        "invalid count or quality"
    );
    let span = l.span.unwrap_or(1.0 - l.start - l.stagger);
    ensure!(
        l.start >= 0.0 && l.stagger >= 0.0 && span > 0.0 && l.start + span + l.stagger <= 1.000001,
        "layer start + span + stagger must fit one cycle"
    );
    ensure!(
        (0.0..=1.0).contains(&l.scatter)
            && (0.0..=32.0).contains(&l.spread)
            && l.size.iter().all(|s| (0.0001..=32.0).contains(s))
            && [l.angle, l.spin, l.arc]
                .into_iter()
                .chain(l.drift)
                .chain(l.offset)
                .all(|x| x.abs() <= 65536.0),
        "invalid layer geometry"
    );
    for (key, keys) in &l.tracks {
        ensure!(
            matches!(
                key.as_str(),
                "size"
                    | "width"
                    | "height"
                    | "opacity"
                    | "strength"
                    | "angle"
                    | "x"
                    | "y"
                    | "progress"
                    | "spread"
                    | "frame"
            ) || (key.len() == 2
                && key
                    .strip_prefix('p')
                    .and_then(|s| s.parse::<usize>().ok())
                    .is_some_and(|i| i < nparams)),
            "unknown track {key}"
        );
        ensure!(
            (1..=32).contains(&keys.len())
                && keys
                    .iter()
                    .all(|[t, v]| (0.0..=1.0).contains(t) && v.abs() <= 65536.0)
                && keys.windows(2).all(|k| k[0][0] < k[1][0]),
            "track {key} needs strictly increasing keys in [0,1]"
        );
    }
    Ok(())
}

fn check(m: &Manifest) -> Result<()> {
    ensure!(m.schema == VERSION, "expected {VERSION}");
    ensure!(
        (1..=48).contains(&m.materials.len())
            && (1..=128).contains(&m.effects.len())
            && m.bindings.len() <= 256,
        "invalid number of materials, effects or bindings"
    );
    let mut names = BTreeMap::new();
    for (id, mat) in &m.materials {
        ensure!(
            identifier(id) && mat.pass < MAX_PHASES,
            "invalid material or pass {id}"
        );
        asset(&mat.shader, ".fx.wgsl")?;
        if let Some(path) = &mat.texture {
            asset(path, ".png")?;
        }
        for path in std::iter::once(&mat.shader).chain(&mat.texture) {
            ensure!(
                names
                    .insert(path.to_ascii_lowercase(), path)
                    .is_none_or(|old| old == path),
                "ambiguous spelling {path}"
            );
        }
        ensure!(
            mat.atlas.iter().all(|v| (1..=256).contains(v))
                && (1..=mat.atlas[0] * mat.atlas[1]).contains(&mat.frames())
                && (mat.texture.is_some() || mat.atlas == [1, 1]),
            "invalid atlas for {id}"
        );
    }
    for (id, e) in &m.effects {
        ensure!(
            identifier(id) && (1..=32).contains(&e.layers.len()) && e.cycles <= 10000,
            "invalid effect {id}"
        );
        options(Some(e.duration), Some(e.radius), Some(e.strength))
            .with_context(|| format!("effect {id}"))?;
        let mut args = BTreeSet::new();
        ensure!(
            e.parameters.len() <= 8
                && e.parameters.iter().all(|p| identifier(&p.name)
                    && args.insert(&p.name)
                    && p.value.abs() <= 65536.0),
            "invalid parameters in {id}"
        );
        for (i, l) in e.layers.iter().enumerate() {
            layer(l, m, e.parameters.len()).with_context(|| format!("{id}.layers[{i}]"))?;
        }
        ensure!(
            e.layers.iter().map(|l| l.count as usize).sum::<usize>() <= MAX_INSTANCES,
            "{id} exceeds the instance limit"
        );
    }
    for (i, b) in m.bindings.iter().enumerate() {
        let e = m
            .effects
            .get(&b.effect)
            .with_context(|| format!("bindings[{i}]: unknown effect {}", b.effect))?;
        ensure!(
            b.delay <= MAX_DURATION && b.name.as_ref().is_none_or(|n| identifier(n)),
            "invalid binding {i}"
        );
        ensure!(
            b.cell.is_none() || b.waypoint.is_none(),
            "ambiguous start anchor {i}"
        );
        ensure!(
            b.event == Event::Start || (b.cell.is_none() && b.waypoint.is_none()),
            "only start accepts a cell or waypoint"
        );
        ensure!(
            b.event != Event::Start
                || b.cell.is_some()
                || b.waypoint.is_some()
                || e.layers.iter().all(|l| l.anchor == Anchor::Screen),
            "start needs cell, waypoint or screen layers"
        );
        ensure!(
            e.cycles != 0
                || matches!(
                    b.event,
                    Event::Start | Event::Preview | Event::Shield | Event::Projectile
                ),
            "binding {i}: unbounded lifetime needs a persistent anchor"
        );
        options(b.duration, b.radius, b.strength).with_context(|| format!("bindings[{i}]"))?;
        e.values(&b.params)
            .with_context(|| format!("bindings[{i}]"))?;
    }
    Ok(())
}

pub fn load(data: &[u8], mut read: impl FnMut(&str, usize) -> Result<Arc<[u8]>>) -> Result<Book> {
    ensure!(
        data.len() <= MAX_DOCUMENT,
        "{MANIFEST} exceeds {MAX_DOCUMENT} bytes"
    );
    let m: Manifest =
        serde_json::from_slice(data.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(data))
            .context(MANIFEST)?;
    check(&m)?;
    let mut shaders = BTreeMap::new();
    let mut textures = BTreeMap::new();
    let mut files = BTreeMap::from([(MANIFEST.to_owned(), data.len())]);
    let mut remaining = MAX_PIXELS;
    for (key, mat) in &m.materials {
        if !shaders.contains_key(&mat.shader) {
            let file = &mat.shader;
            let bytes = read(file, MAX_SHADER).with_context(|| file.clone())?;
            let body = std::str::from_utf8(&bytes)?.trim_start_matches('\u{feff}');
            let shader = compile(body).with_context(|| file.clone())?;
            files.insert(file.clone(), bytes.len());
            shaders.insert(file.clone(), shader);
        }
        ensure!(
            mat.stage != Stage::Ground || !shaders[&mat.shader].owners,
            "ground material {key} reads object coverage"
        );
        if let Some(path) = &mat.texture {
            if !textures.contains_key(path) {
                let bytes = read(path, MAX_TEXTURE).with_context(|| path.clone())?;
                ensure!(bytes.len() <= MAX_TEXTURE, "oversized {path}");
                let image = decode(&bytes, remaining).with_context(|| path.clone())?;
                remaining -= (image.width * image.height) as usize;
                files.insert(path.clone(), bytes.len());
                textures.insert(path.clone(), image);
            }
            let image = &textures[path];
            ensure!(
                image.width % mat.atlas[0] == 0 && image.height % mat.atlas[1] == 0,
                "{path} is not divisible by its atlas grid"
            );
        }
    }
    Ok(Book {
        manifest: m,
        shaders,
        textures,
        files,
    })
}

pub fn capabilities() -> Value {
    json!({
        "schema":VERSION,"manifest":MANIFEST,"scope":"client-presentation",
        "stages":["ground","body","world"],"blend":["alpha","add","multiply"],"masks":["none","ground","object","target"],
        "events":["start","launch","detonate","fire","weapon","wreck","preview","depart","arrive","strike","shield","transport","projectile","signal"],
        "motion":["static","burst","orbit","fly","beam","trail"],
        "handles":["FX.spawn","FX.update","FX.stop","FX.signal"],
        "shade":"fn shade(f: Fx) -> vec4f", "art":"flat .fx.wgsl functions and PNG atlases",
        "inputs":["fx_scene","fx_visibility","fx_depth","fx_soft","fx_object","fx_target","fx_terrain",
            "fx_world","fx_image","fx_frame","fx_volume","fx_hash","fx_noise","fx_ring"],
        "limits":{"casts":MAX_LIVE,"instances":MAX_INSTANCES,"passesPerStage":MAX_PHASES,
            "shaders":48,"layers":32,"parameters":8,"keys":32,"duration":MAX_DURATION,"radius":MAX_RADIUS,
            "documentBytes":MAX_DOCUMENT,"shaderBytes":MAX_SHADER,"textureBytes":MAX_TEXTURE,"texturePixels":MAX_PIXELS},
        "approximate":["volume-by-sliced-atlas","projected-sprite-coverage","projected-anchor-offset"],
        "requiresEngine":["custom-simulation-rules-outside-SDK","compute-and-storage","offline-fluid-solver","per-bone-surface-sampling"]
    })
}

pub fn receipt(book: &Book) -> Value {
    let effects: BTreeMap<_,_>=book.manifest.effects.iter().map(|(name,e)|{
        (name,json!({"instances":e.layers.iter().map(|l|l.count).sum::<u32>(),
            "duration":e.duration,"cycles":e.cycles,"priority":e.priority,"parameters":e.parameters}))
    }).collect();
    let shaders: BTreeMap<_, _> = book
        .shaders
        .iter()
        .map(|(name, s)| {
            (
                name,
                json!({
                    "scene":s.scene,"terrain":s.terrain,"objectCoverage":s.owners,"cost":s.cost
                }),
            )
        })
        .collect();
    json!({"ok":true,"schema":VERSION,"files":book.files,"materials":book.manifest.materials,
        "textureBytes":book.textures.values().map(|i|i.rgba.len()).sum::<usize>(),
        "effects":effects,"bindings":book.manifest.bindings,"shaders":shaders,
        "validation":"WGSL and assets; GPU playback requires a field trial"})
}
