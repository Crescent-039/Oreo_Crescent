//! A byte-preserving INI writer for a narrow set of mutable fields.
//! Do not feed a parsed source INI to the general map exporter: its defaults
//! lose extension columns, blank lines, comments, and raw overlay data.
use super::*;
use delta::Delta;
use std::ops::Range;
use vera20k_core::map::map_export::multiplayer_map_text;
use vera20k_core::util::{lcw, lzo};

const KNOWN: &[&str] = &[
    "Basic",
    "Map",
    "Header",
    "Preview",
    "PreviewPack",
    "IsoMapPack5",
    "OverlayPack",
    "OverlayDataPack",
    "Terrain",
    "Units",
    "Infantry",
    "Structures",
    "Aircraft",
    "Waypoints",
    "CellTags",
    "Smudge",
    "ForgeFootprints",
    vera20k_core::map::landscape::SECTION,
];

fn code(line: &[u8]) -> &[u8] {
    line.split(|&b| b == b';')
        .next()
        .unwrap_or_default()
        .trim_ascii()
}

fn key_value(line: &[u8]) -> Result<(&str, &[u8])> {
    let s = code(line);
    let i = s
        .iter()
        .position(|&v| v == b'=')
        .context("ambiguous map entry")?;
    let key = std::str::from_utf8(s[..i].trim_ascii()).context("non-ASCII entry key")?;
    ensure!(!key.is_empty() && key.is_ascii(), "ambiguous map entry");
    Ok((key, s[i + 1..].trim_ascii()))
}

fn parts(line: &[u8]) -> Result<(&str, &[u8])> {
    let (key, value) = key_value(line)?;
    ensure!(!value.is_empty(), "ambiguous map entry");
    Ok((key, value))
}

fn number_key(k: &str) -> Result<u32> {
    let n = k.parse::<u32>().context("non-numeric entry key")?;
    ensure!(n.to_string() == k, "non-canonical numeric key {k}");
    Ok(n)
}

pub(super) struct Source<'a> {
    bytes: &'a [u8],
    sections: BTreeMap<&'static str, Range<usize>>,
    nl: &'static str,
}

impl<'a> Source<'a> {
    pub(super) fn parse(bytes: &'a [u8]) -> Result<Self> {
        ensure!(
            bytes.len() <= MAX_BYTES
                && bytes.ends_with(b"\n")
                && !bytes.starts_with(b"\xef\xbb\xbf"),
            "region editing needs a newline-terminated, unwrapped map without BOM"
        );
        let mut ranges = BTreeMap::new();
        let mut current = None;
        let mut keys = BTreeSet::new();
        let mut surface_keys = BTreeSet::new();
        let mut offset = 0;
        let mut body = 0;
        let mut newline = None;
        for line in bytes.split_inclusive(|&c| c == b'\n') {
            let payload = line.strip_suffix(b"\n").context("unterminated INI line")?;
            let s = payload.strip_suffix(b"\r").unwrap_or(payload);
            ensure!(
                s.len() <= 510 && s.iter().all(|&c| c == b'\t' || c >= 32 && c != 127),
                "binary, wrapped or overlong INI line at byte {offset}"
            );
            newline.get_or_insert(if payload.len() == s.len() {
                "\n"
            } else {
                "\r\n"
            });
            let clean = code(s);
            if clean.starts_with(b"[") {
                if let Some(last) = current.take() {
                    ensure!(
                        ranges.insert(last, body..offset).is_none(),
                        "duplicate [{last}]"
                    );
                }
                let name = clean[1..]
                    .strip_suffix(b"]")
                    .context("unsupported inherited or malformed INI section")?;
                ensure!(
                    !name.contains(&b']') && !name.contains(&b'[') && !name.is_empty(),
                    "ambiguous section header"
                );
                for disallowed in [
                    "Digest",
                    "#include",
                    "$Include",
                    "OverlayTypes",
                    "TerrainTypes",
                    "TileSet",
                ] {
                    ensure!(
                        !name.eq_ignore_ascii_case(disallowed.as_bytes()),
                        "cannot faithfully revise [{disallowed}] maps"
                    );
                }
                current = KNOWN
                    .iter()
                    .copied()
                    .find(|k| name.eq_ignore_ascii_case(k.as_bytes()));
                if let Some(k) = current {
                    ensure!(k.as_bytes() == name, "non-canonical section name for [{k}]");
                }
                body = offset + line.len();
                keys.clear();
            } else if let Some(name) = current
                && !clean.is_empty()
            {
                // [Basic] is never rewritten and standard editors (such as
                // FinalAlert 2) emit empty metadata keys like `NextScenario=`.
                let (key, value) = if name == "Basic" {
                    key_value(s)
                } else {
                    parts(s)
                }
                .with_context(|| format!("[{name}] at byte {offset}"))?;
                // A map can have only one controlled surface section.
                // Avoid scanning all previous keys on malformed long sections.
                let unique = if name == vera20k_core::map::landscape::SECTION {
                    surface_keys.insert(key.to_ascii_lowercase())
                } else {
                    keys.insert(key)
                };
                ensure!(unique, "duplicate [{name}] key {key}");
                if name.ends_with("Pack") || name == "IsoMapPack5" {
                    number_key(key)?;
                    ensure!(
                        value.len() <= 127
                            && value
                                .iter()
                                .all(|c| c.is_ascii_alphanumeric() || b"+/=".contains(c)),
                        "unsupported packed line in [{name}]"
                    );
                }
                if matches!(
                    name,
                    "Terrain" | "Units" | "Structures" | "Aircraft" | "Infantry"
                ) {
                    number_key(key)?;
                }
            }
            offset += line.len();
        }
        if let Some(last) = current {
            ensure!(
                ranges.insert(last, body..offset).is_none(),
                "duplicate [{last}]"
            );
        }
        Ok(Self {
            bytes,
            sections: ranges,
            nl: newline.unwrap_or("\n"),
        })
    }

    pub(super) fn body(&self, k: &str) -> &[u8] {
        self.sections
            .get(k)
            .map(|r| &self.bytes[r.clone()])
            .unwrap_or_default()
    }

    fn line(&self, out: &mut Vec<u8>, s: &str) {
        out.extend_from_slice(s.as_bytes());
        out.extend_from_slice(self.nl.as_bytes());
    }

    fn pack(&self, name: &str, bytes: &[u8]) -> Result<Vec<u8>> {
        ensure!(self.sections.contains_key(name), "missing [{name}]");
        let encoded = STANDARD.encode(bytes);
        let mut lines = encoded.as_bytes().chunks(70).enumerate();
        let mut out = vec![];
        for line in self.body(name).split_inclusive(|&b| b == b'\n') {
            if code(line).is_empty() {
                out.extend_from_slice(line);
                continue;
            }
            if let Some((i, v)) = lines.next() {
                self.line(&mut out, &format!("{}={}", i + 1, std::str::from_utf8(v)?));
            }
            if let Some(i) = line.iter().position(|&v| v == b';') {
                out.extend_from_slice(&line[i..]);
            }
        }
        for (i, v) in lines {
            self.line(&mut out, &format!("{}={}", i + 1, std::str::from_utf8(v)?));
        }
        Ok(out)
    }

    fn trees(&self, delta: &Delta) -> Result<Vec<u8>> {
        let mut edit = delta.trees.clone();
        let mut out = vec![];
        for line in self.body("Terrain").split_inclusive(|&c| c == b'\n') {
            if code(line).is_empty() {
                out.extend_from_slice(line);
                continue;
            }
            let key = number_key(parts(line)?.0)?;
            ensure!(key < 1_024_000, "unsupported [Terrain] coordinate");
            let p = [(key % 1000) as u16, (key / 1000) as u16];
            if let Some(change) = edit.remove(&p) {
                if let Some(name) = change {
                    self.line(&mut out, &format!("{key}={name}"));
                }
                if let Some(i) = line.iter().position(|&b| b == b';') {
                    out.extend_from_slice(&line[i..]);
                }
            } else {
                out.extend_from_slice(line);
            }
        }
        for ([x, y], name) in edit {
            ensure!(
                x < 1000 && y < 1024,
                "unencodable [Terrain] coordinate {x},{y}"
            );
            let name = name.context("missing [Terrain] row to remove")?;
            self.line(
                &mut out,
                &format!("{}={name}", u32::from(y) * 1000 + u32::from(x)),
            );
        }
        Ok(out)
    }

    fn entities(
        &self,
        section: &str,
        mut moves: BTreeMap<(String, Point), Point>,
        extra: &[String],
    ) -> Result<Vec<u8>> {
        let mut max = None;
        let mut out = vec![];
        for line in self.body(section).split_inclusive(|&c| c == b'\n') {
            if code(line).is_empty() {
                out.extend_from_slice(line);
                continue;
            }
            let (key, row) = parts(line)?;
            let id = number_key(key)?;
            max = Some(max.map_or(id, |n: u32| n.max(id)));
            if !moves.is_empty() {
                let fields = row.split(|&b| b == b',').take(6).collect::<Vec<_>>();
                ensure!(
                    fields.len() == 6 && fields.iter().all(|v| !v.trim_ascii().is_empty()),
                    "ambiguous [{section}] object row {key}"
                );
                let name = std::str::from_utf8(fields[1].trim_ascii())?.to_owned();
                let coord = |i: usize| -> Result<u16> {
                    Ok(std::str::from_utf8(fields[i].trim_ascii())?.parse()?)
                };
                if let Some([x, y]) = moves.remove(&(name, [coord(3)?, coord(4)?])) {
                    let mut commas = line
                        .iter()
                        .enumerate()
                        .filter_map(|(i, &c)| (c == b',').then_some(i));
                    let start = commas.nth(2).context("missing object X")? + 1;
                    let end = commas.nth(1).context("missing object Y")?;
                    out.extend_from_slice(&line[..start]);
                    out.extend_from_slice(format!("{x},{y}").as_bytes());
                    out.extend_from_slice(&line[end..]);
                    continue;
                }
            }
            out.extend_from_slice(line);
        }
        ensure!(
            moves.is_empty(),
            "unable to locate original [{section}] rows"
        );
        for row in extra {
            let key = max.map(|v| v.saturating_add(1)).unwrap_or(0);
            ensure!(key < 1_000_000, "no safe row number left in [{section}]");
            self.line(&mut out, &format!("{key}={row}"));
            max = Some(key);
        }
        Ok(out)
    }

    /// The only bytes a style edit replaces are this section's settings.
    /// Keep comments and reject unknown settings rather than discarding them.
    pub(super) fn surface(&self, surface: Option<&Surface>, resume: bool) -> Result<Vec<u8>> {
        use vera20k_core::map::landscape::{SECTION, Scenery, Tree};
        let mut body = Vec::new();
        let mut switched = false;
        for line in self.body(SECTION).split_inclusive(|&v| v == b'\n') {
            if code(line).is_empty() {
                body.extend_from_slice(line);
                continue;
            }
            let (key, _) = parts(line)?;
            ensure!(
                matches!(
                    key.to_ascii_lowercase().as_str(),
                    "enabled"
                        | "biome"
                        | "seed"
                        | "strength"
                        | "scale"
                        | "variation"
                        | "geology"
                        | "rockstyle"
                        | "snowline"
                        | "lavaflow"
                        | "gravel"
                        | "snow"
                        | "moisture"
                        | "weather"
                        | "period"
                        | "tracks"
                        | "scars"
                        | "keepground"
                        | "basedds"
                        | "soildds"
                        | "rockdds"
                        | "snowdds"
                        | "forest"
                        | "understory"
                        | "wind"
                        | "gusts"
                        | "clouds"
                        | "reflections"
                        | "life"
                        | "wear"
                        | "precipitation"
                        | "current"
                        | "daycycle"
                        | "seasonoffset"
                        | "relief"
                        | "ecology"
                        | "erosion"
                        | "craters"
                        | "retention"
                        | "weathering"
                        | "shoredetail"
                        | "slopecontrast"
                        | "sunshadows"
                        | "airdepth"
                        | "watermotion"
                        | "contactfx"
                        | "detailbudget"
                        | "croprows"
                        | "dayoffset"
                ) || Scenery::key(key)
                    || Tree::key(key),
                "cannot safely replace unknown [{SECTION}] key {key}"
            );
            if surface.is_none() || resume {
                // Toggling a style must not replace its materials, custom
                // spelling, line endings, comments or any of its parameters.
                if key.eq_ignore_ascii_case("Enabled") {
                    let (_, value) = parts(line)?;
                    let eq = line
                        .iter()
                        .position(|&b| b == b'=')
                        .context("Enabled value")?;
                    let at = line.len() - line[eq + 1..].trim_ascii_start().len();
                    body.extend_from_slice(&line[..at]);
                    body.extend_from_slice(if resume { b"yes" } else { b"no" });
                    body.extend_from_slice(&line[at + value.len()..]);
                    switched = true;
                } else {
                    body.extend_from_slice(line);
                }
                continue;
            }
            if let Some(i) = line.iter().position(|&b| b == b';') {
                body.extend_from_slice(&line[i..]);
            }
        }
        if resume {
            if !switched {
                self.line(&mut body, "Enabled=yes");
            }
        } else if let Some(s) = surface {
            let text = s.section().map_err(|e| anyhow!("surface: {e}"))?;
            for line in text.lines().skip(1) {
                self.line(&mut body, line);
            }
        } else if !switched {
            // Missing section or Enabled key already means off.
            return Ok(self.bytes.to_vec());
        }
        self.splice(&BTreeMap::from([(SECTION, body)]))
    }

    fn splice(&self, updates: &BTreeMap<&'static str, Vec<u8>>) -> Result<Vec<u8>> {
        let mut out = Vec::with_capacity(self.bytes.len());
        let mut spans = updates
            .iter()
            .filter_map(|(k, body)| self.sections.get(k).map(|r| (r, body)))
            .collect::<Vec<_>>();
        spans.sort_unstable_by_key(|(r, _)| r.start);
        let mut pos = 0;
        for (r, body) in spans {
            ensure!(r.start >= pos, "overlapping map section ranges");
            out.extend_from_slice(&self.bytes[pos..r.start]);
            out.extend_from_slice(body);
            pos = r.end;
        }
        out.extend_from_slice(&self.bytes[pos..]);
        for (name, body) in updates {
            if !self.sections.contains_key(name) {
                self.line(&mut out, &format!("[{name}]"));
                out.extend_from_slice(body);
            }
        }
        ensure!(out.len() <= MAX_BYTES, "revised map exceeds 8 MiB");
        Ok(out)
    }
}

fn unpack(map: &MapFile, name: &str, limit: usize, iso: bool) -> Result<Vec<u8>> {
    let s = map
        .ini
        .section(name)
        .with_context(|| format!("missing [{name}]"))?;
    let data = STANDARD
        .decode(s.read_packed_text())
        .with_context(|| format!("malformed [{name}]"))?;
    let mut cursor = 0usize;
    let mut total = 0usize;
    while cursor < data.len() {
        let h = data
            .get(cursor..cursor + 4)
            .context("incomplete compressed frame")?;
        let src = usize::from(u16::from_le_bytes([h[0], h[1]]));
        let dst = usize::from(u16::from_le_bytes([h[2], h[3]]));
        cursor += 4 + src;
        total += dst;
        ensure!(
            src > 0 && dst > 0 && dst <= 8192 && cursor <= data.len() && total <= limit,
            "unsupported frame, trailing bytes or oversized [{name}]"
        );
    }
    let body = if iso {
        lzo::decompress_chunks(&data, limit).map_err(|e| anyhow!("invalid [{name}]: {e}"))?
    } else {
        lcw::decompress_chunks(&data, limit).map_err(|e| anyhow!("invalid [{name}]: {e}"))?
    };
    ensure!(total == body.len(), "short frame in [{name}]");
    Ok(body)
}

fn encode_cells(map: &MapFile) -> Vec<u8> {
    let mut buf = Vec::with_capacity(map.cells.len() * 11);
    for c in &map.cells {
        buf.extend_from_slice(&c.rx.to_le_bytes());
        buf.extend_from_slice(&c.ry.to_le_bytes());
        buf.extend_from_slice(&c.tile_index.to_le_bytes());
        buf.extend_from_slice(&[c.sub_tile, c.z, c.legacy_ice_byte]);
    }
    buf
}

pub(super) fn admit(bytes: &[u8], map: &MapFile, surface_only: bool) -> Result<()> {
    Source::parse(bytes)?;
    ensure!(
        map.basic.new_ini_format == Some(4) && (surface_only || is_multiplayer_map(map)),
        if surface_only {
            "surface edits require an unwrapped NewINIFormat=4 map"
        } else {
            "local edits require an unwrapped NewINIFormat=4 multiplayer map"
        }
    );
    // Tile and entity coordinates are separate. Limit the only new radix-1000
    // writes (trees) at their encoder, rather than rejecting the entire map.
    let side = vera20k_core::map::landscape::MAX_GRID_SIDE;
    ensure!(
        u64::from(map.header.width) + u64::from(map.header.height) <= u64::from(side)
            && map.cells.len() == map.iso_map_pack_lookups.len(),
        "unsupported grid width or non-canonical tile coordinate"
    );
    ensure!(
        map.cells.len() <= 524_288
            && map.overlays.len() <= 262_144
            && map.terrain_objects.len() <= 65536
            && map.entities.len() <= 32768,
        "map exceeds regional editing budget"
    );
    if !surface_only {
        for e in map
            .entities
            .iter()
            .filter(|e| e.category == EntityCategory::Structure)
        {
            ensure!(
                map.ini
                    .section(&e.type_id)
                    .is_none_or(|s| !s.is_present("Image") && !s.is_present("Foundation")),
                "map overrides the footprint of {}",
                e.type_id
            );
        }
    }
    Ok(())
}

type Updates = BTreeMap<&'static str, Vec<u8>>;

fn terrain(
    source: &Source<'_>,
    a: &MapFile,
    b: &MapFile,
    delta: &Delta,
    updates: &mut Updates,
) -> Result<()> {
    let old = encode_cells(a);
    let data = unpack(a, "IsoMapPack5", old.len() + 11, true)?;
    let padding = data
        .strip_prefix(old.as_slice())
        .context("non-canonical or reordered IsoMapPack5 records")?;
    ensure!(
        padding.iter().all(|&v| v == 0),
        "unknown trailing map payload"
    );
    if delta.tiles() {
        let mut cells = encode_cells(b);
        cells.extend_from_slice(padding);
        updates.insert(
            "IsoMapPack5",
            source.pack("IsoMapPack5", &lzo::compress_chunks(&cells, 8192))?,
        );
    }
    if !delta.trees.is_empty() {
        updates.insert("Terrain", source.trees(delta)?);
    }
    Ok(())
}

// The game also reads OverlayDataPack at cells with no overlay. Rebuilding
// that plane from OverlayEntry would erase unrelated density/mission bytes.
fn overlays(
    source: &Source<'_>,
    map: &MapFile,
    delta: &Delta,
    updates: &mut Updates,
) -> Result<Option<(String, String)>> {
    let side = usize::from(map.header.cell_grid().side());
    let area = side * side;
    if map.ini.section("OverlayPack").is_none() && map.ini.section("OverlayDataPack").is_none() {
        ensure!(
            delta.overlays.is_empty(),
            "editing overlays requires complete OverlayPack and OverlayDataPack"
        );
        return Ok(None);
    }
    let mut ids = unpack(map, "OverlayPack", area, false)?;
    let mut values = unpack(map, "OverlayDataPack", area, false)?;
    ensure!(
        ids.len() == area && values.len() == area,
        "refusing partial overlay planes"
    );
    ensure!(
        ids.iter().filter(|&&v| v != 255).count() == map.overlays.len()
            && map.overlays.iter().all(|o| {
                let i = usize::from(o.ry) * side + usize::from(o.rx);
                ids[i] == o.overlay_id && values[i] == o.frame
            }),
        "parsed overlay planes disagree with physical data"
    );
    for (&[x, y], value) in &delta.overlays {
        ensure!(
            usize::from(x) < side && usize::from(y) < side,
            "overlay outside grid"
        );
        let i = usize::from(y) * side + usize::from(x);
        (ids[i], values[i]) = value.unwrap_or((255, 0));
    }
    if !delta.overlays.is_empty() {
        for (name, body) in [("OverlayPack", &ids), ("OverlayDataPack", &values)] {
            updates.insert(name, source.pack(name, &lcw::compress_chunks(body, 8192))?);
        }
    }
    Ok(Some((sha256_hex(&ids), sha256_hex(&values))))
}

fn entities(
    source: &Source<'_>,
    a: &MapFile,
    b: &MapFile,
    stock: Option<&Catalog>,
    updates: &mut Updates,
) -> Result<()> {
    // Export only the new rows through the production encoder. It must never
    // regenerate a source row whose optional columns it does not model.
    let added = &b.entities[a.entities.len()..];
    let canonical = if added.is_empty() {
        String::new()
    } else {
        let mut blank = rmg::emit::empty_map_file(&RmgOptions::default(), 32, 32);
        blank.entities = added.to_vec();
        multiplayer_map_text(&blank, "Objects", 2, 2, None, None)
    };
    for (name, category) in [
        ("Structures", EntityCategory::Structure),
        ("Infantry", EntityCategory::Infantry),
        ("Units", EntityCategory::Unit),
        ("Aircraft", EntityCategory::Aircraft),
    ] {
        let mut moves = BTreeMap::new();
        for (prev, next) in a.entities.iter().zip(&b.entities) {
            let from = [prev.cell_x, prev.cell_y];
            let to = [next.cell_x, next.cell_y];
            if prev.category == category && from != to {
                ensure!(
                    moves.insert((prev.type_id.clone(), from), to).is_none(),
                    "ambiguous relocation"
                );
            }
        }
        let mut extra = Vec::new();
        if let Some((_, section)) = canonical.split_once(&format!("[{name}]\n")) {
            for row in section.lines().take_while(|v| !v.is_empty()) {
                extra.push(
                    row.split_once('=')
                        .context("native map object columns")?
                        .1
                        .to_owned(),
                );
            }
        }
        ensure!(
            extra.len() == added.iter().filter(|e| e.category == category).count(),
            "object encoder mismatch"
        );
        if !moves.is_empty() || !extra.is_empty() {
            updates.insert(name, source.entities(name, moves, &extra)?);
        }
    }
    let mut metadata = BTreeMap::new();
    for e in added
        .iter()
        .filter(|e| e.category == EntityCategory::Structure)
    {
        if catalog::entry(&a.ini, "ForgeFootprints", &e.type_id).is_none() {
            metadata.insert(e.type_id.as_str(), layout::entity_rect(e, &a.ini, stock));
        }
    }
    if !metadata.is_empty() {
        let mut body = source.body("ForgeFootprints").to_owned();
        for (name, [w, h]) in metadata {
            source.line(&mut body, &format!("{name}={w}x{h}"));
        }
        updates.insert("ForgeFootprints", body);
    }
    Ok(())
}

/// Lobby blocks begin with ordinary LZO literal runs. Some generated
/// maps intentionally use the old colours with this newer encoding.
/// Keep those two choices independent when refreshing a verified preview.
fn uses_lobby_blocks(map: &MapFile) -> bool {
    let Some(section) = map.ini.section("PreviewPack") else {
        return false;
    };
    let Ok(data) = STANDARD.decode(section.read_packed_text()) else {
        return false;
    };
    let mut rest = data.as_slice();
    while !rest.is_empty() {
        let [lo, hi, _, _, tag, ..] = rest else {
            return false;
        };
        let len = usize::from(u16::from_le_bytes([*lo, *hi]));
        if *tag > 15 || len == 0 || len + 4 > rest.len() {
            return false;
        }
        rest = &rest[len + 4..];
    }
    !data.is_empty()
}

pub(super) fn write(
    bytes: &[u8],
    a: &MapFile,
    b: &MapFile,
    grids: (&survey::Grid, &survey::Grid),
    starts: &[Point],
    delta: &Delta,
    stock: Option<&Catalog>,
) -> Result<(Vec<u8>, MapFile, Value)> {
    let source = Source::parse(bytes)?;
    let mut updates = Updates::new();
    terrain(&source, a, b, delta, &mut updates)?;
    let planes = overlays(&source, a, delta, &mut updates)?;
    entities(&source, a, b, stock, &mut updates)?;
    // Recognize both Studio palettes by matching every embedded pixel.
    // A manually painted map preview must survive a regional edit.
    let (mut old_preview, old_bounds) = grids.0.preview(starts, false, None)?;
    let mut style = None;
    if a.preview.decoded.as_ref().is_some_and(|img| img.rgba != old_preview.rgba)
        && let Ok(Some(s)) = Surface::configured(&a.ini)
        && s.geology_strength() > 0
    {
        old_preview = grids.0.preview(starts, false, Some(&s))?.0;
        style = Some(s);
    }
    let standard = a.preview.decoded.as_ref().is_some_and(|img| {
        img.width == old_preview.width
            && img.height == old_preview.height
            && img.rgba == old_preview.rgba
    }) && preview_source_bounds_from_verified_source(&a.ini).as_ref()
        == Some(&old_bounds);
    let mut preview = if a.preview.decoded.is_some() {
        "retained-custom"
    } else {
        "retained-unavailable"
    };
    let mut new_rgba = None;
    if standard {
        let (after, header) = grids.1.preview(starts, false, style.as_ref())?;
        ensure!(header == old_bounds, "preview projection changed");
        preview = "unchanged";
        if old_preview.rgba != after.rgba {
            let rgb = after
                .rgba
                .chunks_exact(4)
                .flat_map(|rgba| rgba[..3].iter().copied())
                .collect::<Vec<_>>();
            let pack = if style.is_some() || uses_lobby_blocks(a) {
                lzo::compress_lobby_preview(&rgb)
            } else {
                lzo::compress_chunks(&rgb, 8192)
            };
            updates.insert("PreviewPack", source.pack("PreviewPack", &pack)?);
            new_rgba = Some(after.rgba);
            preview = "updated";
        }
    }
    let bytes = source.splice(&updates)?;
    let decoded = MapFile::from_bytes(&bytes).context("reloading revised map")?;
    if let Some(expected) = new_rgba {
        ensure!(
            decoded
                .preview
                .decoded
                .as_ref()
                .is_some_and(|img| img.rgba == expected),
            "preview pixels changed during compression"
        );
    } else {
        ensure!(decoded.preview == a.preview, "custom preview changed");
    }
    // All other sections are raw slices of the original file. Re-read their
    // native lookup winners too, guarding against an ambiguous section/key.
    for name in a.ini.section_names() {
        if !updates.contains_key(name) {
            ensure!(
                a.ini.section(name) == decoded.ini.section(name),
                "lookup changed in [{name}]"
            );
        }
    }
    if let Some((expected_ids, expected_values)) = &planes {
        let side = usize::from(a.header.cell_grid().side());
        for (name, digest) in [
            ("OverlayPack", expected_ids),
            ("OverlayDataPack", expected_values),
        ] {
            ensure!(
                sha256_hex(&unpack(&decoded, name, side * side, false)?) == *digest,
                "physical [{name}] did not round-trip"
            );
        }
    }
    let report = json!({"sections":updates.keys().collect::<Vec<_>>(),"preview":preview,
        "unrelatedSections":"retained as original byte slices","overlayPlanesVerified":planes.is_some(),
        "startsUnchanged":a.waypoints==decoded.waypoints,"terrainRecords":a.cells.len()});
    Ok((bytes, decoded, report))
}

#[test]
fn empty_overlay_cells_keep_their_hidden_payload_after_repacking() -> Result<()> {
    let (bytes, _) = generate(&json!({
        "version":1,"name":"Keep payload","players":2,"size":[48,48],
        "starts":[[36,49],[74,49]],"homeOre":false,
        "deposits":[{"at":[54,58],"radius":2,"density":4}]
    }))?;
    let map = MapFile::from_bytes(&bytes)?;
    let side = usize::from(map.header.cell_grid().side());
    let area = side * side;
    let index = 45 * side + 47;
    assert_eq!(unpack(&map, "OverlayPack", area, false)?[index], 255);
    let mut plane = unpack(&map, "OverlayDataPack", area, false)?;
    plane[index] = 197;
    let original = Source::parse(&bytes)?;
    let body = original.pack("OverlayDataPack", &lcw::compress_chunks(&plane, 8192))?;
    let modified = original.splice(&BTreeMap::from([("OverlayDataPack", body)]))?;
    let mut image = content::Image::default();
    image.put("Maps/Keep.map".into(), modified.into())?;
    let result = produce(
        &image,
        None,
        &json!({"map":"project/Keep.map"}),
        None,
        "patch",
        &json!({"region":[50,54,9,9],"changes":{"removeOre":[[51,55,7,7]]}}),
    )?;
    assert_eq!(result.report["ok"], true);
    let loaded = MapFile::from_bytes(&result.bytes)?;
    assert!(loaded.overlays.is_empty());
    assert_eq!(unpack(&loaded, "OverlayDataPack", area, false)?[index], 197);
    Ok(())
}

#[test]
fn editing_plain_colours_preserves_the_source_preview_encoding() -> Result<()> {
    for lobby in [false, true] {
        let mut spec = json!({
            "version":1,"name":"Plain","players":2,"size":[48,48],
            "starts":[[36,49],[74,49]],"homeOre":false
        });
        if lobby {
            spec["surface"] = json!({"biome":"meadow","geology":0});
        }
        let (bytes, _) = generate(&spec)?;
        assert_eq!(uses_lobby_blocks(&MapFile::from_bytes(&bytes)?), lobby);
        let mut image = content::Image::default();
        image.put("Maps/Plain.map".into(), bytes.into())?;
        let result = produce(
            &image,
            None,
            &json!({"map":"project/Plain.map"}),
            None,
            "patch",
            &json!({"region":[48,53,13,13],"changes":{
                "objects":[{"kind":"tree","type":"TREE03","at":[50,54]}]}}),
        )?;
        assert_eq!(result.report["preservation"]["preview"], "updated");
        let edited = MapFile::from_bytes(&result.bytes)?;
        assert_eq!(uses_lobby_blocks(&edited), lobby);
        assert!(edited.preview.decoded.is_some());
    }
    Ok(())
}

#[test]
#[ignore = "needs stock digital game data via OREO_FORGE_TEST_DATA"]
fn a_shaped_map_without_a_surface_keeps_its_lobby_thumbnail_after_an_edit() -> Result<()> {
    let dir = std::path::PathBuf::from(std::env::var("OREO_FORGE_TEST_DATA")?);
    let mut spec: Value = serde_json::from_str(super::super::WATERSHED)?;
    spec.as_object_mut().context("watershed recipe")?.remove("surface");
    spec["size"] = json!([140, 142]);
    spec["landform"]["shape"] = json!("ridges");
    spec["landform"]["height"] = json!(2);
    spec["landform"]["rocks"] = json!(0);
    spec["landform"]["trees"] = json!(60);
    let (bytes, _) = generate_with_data(&spec, Some(&dir))?;
    let map = MapFile::from_bytes(&bytes)?;
    assert!(uses_lobby_blocks(&map));
    let tree = map
        .terrain_objects
        .iter()
        .find(|o| layout::standard_tree(&o.name))
        .context("no scenery")?;
    let rect = [tree.rx, tree.ry, 1, 1];
    let mut image = content::Image::default();
    image.put("Maps/Ridge.map".into(), bytes.into())?;
    let result = produce(
        &image,
        Some(&dir),
        &json!({"map":"project/Ridge.map"}),
        None,
        "patch",
        &json!({"region":rect,"changes":{"removeTrees":[rect]}}),
    )?;
    assert_eq!(result.report["preservation"]["preview"], "updated");
    let edited = MapFile::from_bytes(&result.bytes)?;
    assert!(uses_lobby_blocks(&edited));
    assert!(edited.preview.decoded.is_some());
    Ok(())
}
