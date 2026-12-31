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
    pub pages: BTreeMap<String, Page>,
    pub detail_fallbacks: Vec<String>,
    pub files: BTreeMap<String, usize>,
}

/// Compressed on the client. Only the renderer's worker expands a requested page.
#[derive(Clone, Debug)]
pub struct Page {
    pub width: u32,
    pub height: u32,
    data: Arc<[u8]>,
}
impl Page {
    pub fn decode(&self) -> Result<Image> {
        decode(&self.data, MAX_PAGE_PIXELS)
    }
    pub fn bytes(&self) -> usize {
        self.data.len()
    }
}

fn reader(data: &[u8], remaining: usize) -> Result<png::Reader<std::io::Cursor<&[u8]>>> {
    let mut decoder =
        png::Decoder::new_with_limits(std::io::Cursor::new(data), png::Limits { bytes: 96 << 20 });
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let reader = decoder.read_info()?;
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
    Ok(reader)
}

fn decode(data: &[u8], remaining: usize) -> Result<Image> {
    let mut reader = reader(data, remaining)?;
    let (width, height) = reader.info().size();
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
    if let Some(ticks) = l.history {
        ensure!(
            (1..=MAX_HISTORY).contains(&ticks)
                && l.count <= 128
                && !l.fit_screen
                && matches!(l.motion, Motion::Beam | Motion::Static)
                && l.anchor != Anchor::Screen,
            "history requires 1..64 ticks, at most 128 stamps or beam segments, and a world anchor"
        );
    }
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
    let mut groups = 1;
    if let Some(s) = &l.socket {
        ensure!(
            l.anchor != Anchor::Screen && l.history.is_none(),
            "sockets need world anchors without history"
        );
        ensure!(
            s.flh.iter().all(|v| v.unsigned_abs() <= 8192),
            "invalid FLH"
        );
        ensure!(
            !s.required || s.node.is_some(),
            "required needs a GLB node name"
        );
        if let Some(node) = &s.node {
            ensure!(
                !node.trim().is_empty() && node.len() <= 128 && !node.chars().any(char::is_control),
                "invalid GLB node name"
            );
        }
        if let Some(n) = s.directions {
            ensure!(
                matches!(n, 8 | 16 | 32) && !s.orient,
                "choose orient or 8, 16 or 32 baked directions"
            );
            ensure!(
                std::iter::once(mat)
                    .chain(l.fallback.iter().map(|k| &m.materials[k]))
                    .all(|m| m.frames() % n == 0 && m.detail.is_none()),
                "direction clips require non-paged atlases and must divide each atlas evenly"
            );
            groups = n;
        } else {
            ensure!(
                s.first_facing == 0 && !s.reverse,
                "direction order requires directions"
            );
        }
    }
    if let Some(p) = l.playback {
        ensure!(
            (0.001..=1000.).contains(&p.fps) && (0.001..=1000.).contains(&p.ticks_per_second),
            "playback needs positive fps and ticksPerSecond up to 1000"
        );
        ensure!(
            !l.tracks.contains_key("frame"),
            "choose playback or a frame track"
        );
        for item in std::iter::once(mat).chain(l.fallback.iter().map(|k| &m.materials[k])) {
            ensure!(
                item.texture.is_some()
                    && p.first < item.frames() / groups
                    && p.length
                        .is_none_or(|n| n > 0 && n <= item.frames() / groups - p.first),
                "playback range exceeds material or fallback atlas"
            );
        }
    }
    ensure!(
        !l.fit_screen || (l.anchor == Anchor::Screen && l.motion == Motion::Static),
        "fitScreen requires a static screen anchor"
    );
    ensure!(
        (0.0..=1.0).contains(&l.variation)
            && (0.0..=1.0).contains(&l.bounce)
            && (0.0..=4096.).contains(&l.turbulence)
            && l.sector[0].abs() <= 65536.
            && l.sector[1].abs() <= 360.
            && l.acceleration.iter().all(|v| v.abs() <= 65536.),
        "invalid particle controls"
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
    let resident: BTreeSet<_> = m
        .materials
        .values()
        .flat_map(|m| m.texture.iter().chain(&m.auxiliary))
        .collect();
    let mut pages = BTreeSet::new();
    for (id, mat) in &m.materials {
        ensure!(
            identifier(id) && mat.pass < MAX_PHASES,
            "invalid material or pass {id}"
        );
        asset(&mat.shader, ".fx.wgsl")?;
        ensure!(
            mat.auxiliary.is_none() || mat.texture.is_some(),
            "auxiliary needs a color texture"
        );
        for path in mat.texture.iter().chain(&mat.auxiliary) {
            asset(path, ".png")?;
        }
        for path in std::iter::once(&mat.shader)
            .chain(&mat.texture)
            .chain(&mat.auxiliary)
            .chain(mat.detail.iter().flat_map(|d| &d.pages))
        {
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
        if let Some(d) = &mat.detail {
            ensure!(
                mat.texture.is_some()
                    && mat.auxiliary.is_none()
                    && mat.frames() >= 2
                    && d.atlas.iter().all(|v| (1..=256).contains(v))
                    && d.atlas != [1, 1]
                    && (1..=4).contains(&d.rate),
                "detail for {id} needs >=2 base frames, >=2 tiles, rate 1..4 and no auxiliary"
            );
            let expected = ((mat.frames() - 1) * d.rate).div_ceil(d.atlas[0] * d.atlas[1] - 1);
            ensure!(
                d.pages.len() == expected as usize && d.pages.len() <= MAX_DETAIL_PAGES,
                "detail for {id} needs {expected} overlapping pages, limit {MAX_DETAIL_PAGES}"
            );
            let mut seen = BTreeSet::new();
            for path in &d.pages {
                asset(path, ".png")?;
                ensure!(
                    seen.insert(path) && !resident.contains(path),
                    "duplicate or resident detail page {path}"
                );
                pages.insert(path);
            }
            ensure!(pages.len() <= MAX_DETAIL_PAGES, "too many detail pages");
        }
    }
    for (id, e) in &m.effects {
        ensure!(
            identifier(id) && (1..=32).contains(&e.layers.len()) && e.cycles <= 10000,
            "invalid effect {id}"
        );
        options(Some(e.duration), Some(e.radius), Some(e.strength))
            .with_context(|| format!("effect {id}"))?;
        ensure!(
            e.sounds.len() <= 8
                && e.sounds
                    .iter()
                    .all(|s| identifier(&s.sound) && s.at < e.duration && s.cooldown <= 3600),
            "invalid sounds in {id}: use up to 8 registered sound IDs, at within the first cycle, cooldown up to 3600 ticks"
        );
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
                    Event::Start
                        | Event::Preview
                        | Event::Shield
                        | Event::Projectile
                        | Event::Object
                        | Event::Animation
                ),
            "binding {i}: unbounded lifetime needs a persistent anchor"
        );
        ensure!(
            b.event != Event::Animation || b.name.is_some(),
            "animation binding {i} requires an exact standalone animation name"
        );
        ensure!(
            !b.replace_native
                || (b.event == Event::Animation
                    && e.layers.iter().any(|l| l.anchor == Anchor::Origin
                        && l.mask == Mask::None
                        && m.materials[&l.material].stage != Stage::Ground)),
            "replaceNative needs an animation binding and an unmasked origin layer in body or world"
        );
        ensure!(
            b.event != Event::Object
                || b.name.is_some()
                || b.when.as_ref().is_some_and(|w| w.departing == Some(true)),
            "object binding {i} needs an exact type unless when.departing is true"
        );
        if let Some(state) = &b.when {
            ensure!(
                b.event == Event::Object,
                "binding {i}: when needs event object"
            );
            ensure!(
                state
                    .health
                    .is_none_or(|[a, b]| a >= 0. && a <= b && b <= 1.),
                "invalid health range in binding {i}"
            );
        }
        options(b.duration, b.radius, b.strength).with_context(|| format!("bindings[{i}]"))?;
        e.values(&b.params)
            .with_context(|| format!("bindings[{i}]"))?;
    }
    Ok(())
}

/// Validate paths and all references before performing I/O. An offline
/// watcher can fingerprint the *candidate* dependency list, even while
/// its new shader is incomplete.
pub fn parse(data: &[u8]) -> Result<Manifest> {
    ensure!(
        data.len() <= MAX_DOCUMENT,
        "{MANIFEST} exceeds {MAX_DOCUMENT} bytes"
    );
    let m: Manifest =
        serde_json::from_slice(data.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(data))
            .context(MANIFEST)?;
    check(&m)?;
    Ok(m)
}

pub fn load(data: &[u8], mut read: impl FnMut(&str, usize) -> Result<Arc<[u8]>>) -> Result<Book> {
    load_internal(data, &mut read, true, true)
}

/// Playback may omit enhancement pages. Required textures and shaders and all
/// names, grids, binding combinations and document limits remain mandatory.
/// A high-quality read records the first failure for each affected clip.
pub fn load_for_play(
    data: &[u8],
    read: impl FnMut(&str, usize) -> Result<Arc<[u8]>>,
) -> Result<Book> {
    load_at_quality(data, true, read)
}
pub fn load_at_quality(
    data: &[u8],
    detail: bool,
    mut read: impl FnMut(&str, usize) -> Result<Arc<[u8]>>,
) -> Result<Book> {
    load_internal(data, &mut read, false, detail)
}
fn load_internal(
    data: &[u8],
    read: &mut impl FnMut(&str, usize) -> Result<Arc<[u8]>>,
    full: bool,
    detail: bool,
) -> Result<Book> {
    let mut m = parse(data)?;
    let mut detail_fallbacks = Vec::new();
    let mut pages: BTreeMap<String, Page> = BTreeMap::new();
    let mut detail_pixels = MAX_DETAIL_PIXELS;
    let mut encoded = MAX_PNG_BYTES;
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
        ensure!(
            mat.stage != Stage::Ground || !shaders[&mat.shader].underlay,
            "ground material {key} cannot read its own unfinished underlay"
        );
        for path in mat.texture.iter().chain(&mat.auxiliary) {
            if !textures.contains_key(path) {
                let cap = encoded.min(MAX_TEXTURE);
                let bytes = read(path, cap).with_context(|| path.clone())?;
                ensure!(
                    bytes.len() <= cap,
                    "oversized {path} or PNG budget exceeded"
                );
                encoded -= bytes.len();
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
        if mat.detail.is_some() {
            let shader = &shaders[&mat.shader];
            ensure!(
                shader.smooth && !shader.auxiliary,
                "detail material {key} must use fx_smooth_image and cannot use auxiliary samplers"
            );
        }
    }
    // Load every required atlas before spending any of the encoded budget on
    // optional material. Each unique detail file is read at most once, even
    // across several clips sharing a broken page. Never refund a failed read.
    let mut unreadable = BTreeSet::new();
    let mut retained = BTreeSet::new();
    for (key, mat) in &mut m.materials {
        if !detail {
            mat.detail = None;
            continue;
        }
        let Some(d) = &mat.detail else { continue };
        let result = (|| -> Result<()> {
            let mut dimensions = None;
            for path in &d.pages {
                if !pages.contains_key(path) {
                    ensure!(!unreadable.contains(path), "unavailable detail page {path}");
                    unreadable.insert(path.clone());
                    let cap = encoded.min(MAX_TEXTURE);
                    let bytes = read(path, cap).with_context(|| path.clone())?;
                    ensure!(
                        bytes.len() <= cap,
                        "oversized {path} or PNG budget exceeded"
                    );
                    encoded -= bytes.len();
                    let (width, height) = reader(&bytes, detail_pixels.min(MAX_PAGE_PIXELS))
                        .with_context(|| path.clone())?
                        .info()
                        .size();
                    detail_pixels -= (width * height) as usize;
                    files.insert(path.clone(), bytes.len());
                    let page = Page {
                        width,
                        height,
                        data: bytes,
                    };
                    if full {
                        page.decode().with_context(|| path.clone())?;
                    }
                    pages.insert(path.clone(), page);
                    unreadable.remove(path);
                }
                let p = &pages[path];
                ensure!(
                    p.width % d.atlas[0] == 0
                        && p.height % d.atlas[1] == 0
                        && dimensions
                            .replace([p.width, p.height])
                            .is_none_or(|size| size == [p.width, p.height]),
                    "detail pages for {key} must have identical dimensions divisible by their grid: {path}"
                );
            }
            Ok(())
        })();
        match result {
            Ok(()) => retained.extend(d.pages.iter().cloned()),
            Err(error) if full => return Err(error),
            Err(error) => {
                detail_fallbacks.push(format!("{key}: {error:#}"));
                mat.detail = None;
            }
        }
    }
    pages.retain(|name, _| retained.contains(name));
    Ok(Book {
        pages,
        detail_fallbacks,
        manifest: m,
        shaders,
        textures,
        files,
    })
}

pub fn capabilities() -> Value {
    let wgsl = include_str!("frame.wgsl");
    let fields = wgsl
        .split_once("struct Fx {")
        .and_then(|(_, tail)| tail.split_once('}'))
        .map(|(fields, _)| fields.trim())
        .unwrap_or_default();
    let helpers: Vec<_> = wgsl
        .lines()
        .filter(|l| l.starts_with("fn fx_"))
        .map(|l| l.trim_end_matches(" {"))
        .collect();
    json!({
        "schema":VERSION,"manifest":MANIFEST,"scope":"client-presentation",
        "abi":{"fields":fields,"helpers":helpers,
            "units":"tick and age in match ticks plus draw fraction. phase and frame in [0,1]. pixel, origin, destination, halfSize, center in output pixels. world in projected world pixels. angle in radians. altitude in leptons.",
            "color":"straight alpha display RGB. Do not premultiply. fx_terrain returns water,elevation,coverage. fx_scene samples the battlefield snapshot at the beginning of this pass.",
            "source":"Only bounded functions. Use Fx and the listed fx_ helpers. No attributes, loops, globals, storage, direct textures, external reads, raw GPU commands or callbacks into simulation."},
        "authoring":{
            "bindings":"event, effect, optional exact name, radius in cells, delay and duration in ticks, seed, strength, params. start accepts cell or waypoint. object requires an exact type name, with optional when.health [min,max] in [0,1], when.moving, when.protected and when.departing. Only departing=true may omit the type, to cover units entering a teleport. Triggers on entry, follows while visible and matching. animation requires a name. replaceNative only affects the matching visible standalone animation.",
            "effects":"duration, cycles (0 persistent), priority (admission only), radius, strength, onLost stop|fade|detach, parameters [{name,value}], layers",
            "socket":{"scope":"layer, origin or target without history. Optional GLB node on a visible unit/aircraft, exact case. If missing use flh or skip when required. orient follows projected +Z or pivot. directions 8/16/32, consecutive equal clips per facing; firstFacing 0..255 then clockwise unless reverse. Choose orient or directions.","example":{"node":"Exhaust.L","required":false,"pivot":"body","flh":[-80,32,50],"orient":true}},
            "sounds":{"scope":"effect. Up to eight one-shots by registered Voc ID. First cycle only. Same ID shares cooldown. Eight requests per committed tick. Never use raw file paths.","example":[{"at":3,"anchor":"target","sound":"TankMove","cooldown":6}]},
            "sensitivity":"optional layer tag flash, shake or distortion. Multiply opacity by OREO_FX_FLASH, OREO_FX_SHAKE, OREO_FX_DISTORTION (0..1). OREO_FX_AUDIO=0 silences package cues.",
            "layers":"material, order, socket, sensitivity, anchor origin|target|screen, fitScreen, mask, motion, count, history (1..64 ticks for stamps or beam segments), stream, sector [heading,sweep] in degrees, variation, turbulence, drift, acceleration, bounce, scatter, spread, angle, spin, align, arc, size, offset, start, span, stagger, curve, tracks, playback, minQuality, fallback",
            "tracks":"smooth|linear|hold, [[time,value],...] strictly increasing times in [0,1]. Channels size width height opacity strength angle x y progress spread frame and p0..p7 (declare parameters first). Angles in degrees. Offset, arc, drift, acceleration and turbulence in unzoomed pixels.",
            "playback":{"fps":30,"ticksPerSecond":15,"first":0,"length":16,"repeat":true},
            "examples":"examples/gameplay/BattleFX",
            "independentValidation":"Use a matching Oreo build, a field probe and visually check the styled scene. A passed compiler is not a GPU result."
        },
        "direct":["paged-detail-atlas","visible-departure-state","battlefield-refraction","visible-ground-underlay","heat-shimmer","depth-fade","target-outline","ground-projection","sprite-replacement","screen-tint","animated-atlas","paired-channel-atlas","fixed-step-volume-projection","particle-arc","recorded-path","object-state","client-side-HUD-control","ordered-multipass","terrain-wave-front","unit-glb-node","flat-mount","facing-clips","audio-one-shots","sensitivity-controls"],
        "runtime":{"scope":"Desktop Oreo with BattleFX v1. GPU, visibility, enabled terrain and available assets are checked during play.",
            "quality":["low","medium","high","auto","off"],"adaptive":"auto follows the existing OREO_TERRAIN_TARGET_MS GPU budget on procedural maps when supported; otherwise high. OREO_TERRAIN_PROFILE=1 reports BattleFX phase time.","watch":"opt-in offline only","probes":"geometry.battleFX contains active, dropped, degraded, replacements, masks and vegetation counters."},
        "stages":["ground","body","world"],"blend":["alpha","add","multiply"],"masks":["none","ground","object","target"],
        "events":["start","launch","detonate","fire","weapon","wreck","preview","depart","arrive","strike","shield","transport","projectile","animation","object","signal"],
        "motion":["static","burst","orbit","fly","beam","trail"],
        "handles":["FX.spawn","FX.update","FX.stop","FX.signal"],
        "detail":{"format":"material.detail = {atlas:[cols,rows], rate:1..4, pages:[flat PNG names]}. Base texture with >=2 frames required. Each page advances cols*rows-1 tiles, repeating the join. Required pages = ceil((frames-1)*rate/(cols*rows-1)). Only fx_smooth_image, no auxiliary or directional clips. High quality only. Fixed low/medium skip pages. Optional page failures use the base atlas during playback. Place retiming in tracks/frame or playback, as high-resolution sampling uses the instance playhead, not an edited Fx.frame. Never waits for a page to draw.","maxPages":MAX_DETAIL_PAGES,"maxPagePixels":MAX_PAGE_PIXELS,"maxTotalPixels":MAX_DETAIL_PIXELS,"residentPages":MAX_RESIDENT_PAGES,"allPngBytes":MAX_PNG_BYTES},
        "shade":"fn shade(f: Fx) -> vec4f", "art":"flat .fx.wgsl functions and PNG atlases. texture and optional auxiliary use the same grid. fx_integrate samples density from alpha, accumulated front-to-back at 8 steps.",
        "inputs":["fx_scene","fx_underlay","fx_visibility","fx_depth","fx_soft","fx_object","fx_target","fx_terrain",
            "fx_world","fx_image","fx_smooth_image","fx_aux","fx_aux_frame","fx_integrate","fx_frame","fx_volume","fx_hash","fx_noise","fx_ring"],
        "limits":{"casts":MAX_LIVE,"instances":MAX_INSTANCES,"passesPerStage":MAX_PHASES,
            "shaders":48,"layers":32,"parameters":8,"keys":32,"duration":MAX_DURATION,"radius":MAX_RADIUS,
            "documentBytes":MAX_DOCUMENT,"shaderBytes":MAX_SHADER,"textureBytes":MAX_TEXTURE,"texturePixels":MAX_PIXELS},
        "approximate":["volume-by-sliced-atlas","projected-sprite-coverage","projected-anchor-offset"],
        "requiresEngine":["custom-simulation-rules-outside-SDK","compute-and-storage","live-3d-fluid-solver","per-bone-surface-sampling","custom-simulation-collision"]
    })
}

pub fn receipt(book: &Book) -> Value {
    let effects: BTreeMap<_,_>=book.manifest.effects.iter().map(|(name,e)|{
        (name,json!({"instances":e.layers.iter().map(|l|l.count).sum::<u32>(),
            "duration":e.duration,"cycles":e.cycles,"priority":e.priority,"parameters":e.parameters,"sounds":e.sounds}))
    }).collect();
    let shaders: BTreeMap<_, _> = book
        .shaders
        .iter()
        .map(|(name, s)| {
            (
                name,
                json!({
                    "scene":s.scene,"underlay":s.underlay,"terrain":s.terrain,"objectCoverage":s.owners,"cost":s.cost
                }),
            )
        })
        .collect();
    json!({"ok":true,"schema":VERSION,"files":book.files,"materials":book.manifest.materials,
        "textureBytes":book.textures.values().map(|i|i.rgba.len()).sum::<usize>(),
        "detailPages":book.pages.len(),
        "detailFallbacks":&book.detail_fallbacks,
        "detailEncodedBytes":book.pages.values().map(Page::bytes).sum::<usize>(),
        "detailPixels":book.pages.values().map(|p|(p.width*p.height) as usize).sum::<usize>(),
        "detailGpuLimitBytes":MAX_RESIDENT_PAGES * MAX_PAGE_PIXELS * 4,
        "effects":effects,"bindings":book.manifest.bindings,"shaders":shaders,
        "validation":"WGSL and assets; GPU playback requires a field trial"})
}
