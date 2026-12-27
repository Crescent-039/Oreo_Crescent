//! An authoring lens over four *project* files. This addresses physical
//! declarations, never merged retail defaults. Preserve bytes outside the
//! selected key, including ANSI comments, blank lines, casing and CRLF.
//! The simulation remains the only authority for effective game values.
use super::*;
use content::Image;
use std::ops::Range;
mod fields;
mod links;
pub(super) use fields::schema;
pub(in super::super) use links::Directory;

const MAX_SECTIONS: usize = 8192;
const MAX_KEYS: usize = 196_608;
const MAX_LINE: usize = 511;

pub(in super::super) fn managed(file: &str) -> bool {
    matches!(file, "mod.ini" | "rulesmd.ini" | "artmd.ini" | "aimd.ini")
}
fn token(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.trim() == s
        && s != "+"
        && s.bytes()
            .all(|c| (b' '..=b'~').contains(&c) && !b"[];/\\=~".contains(&c))
}
#[derive(Debug)]
struct Entry {
    line: usize,
    row: Range<usize>,
    value: Range<usize>,
}
#[derive(Default, Debug)]
struct Section {
    line: usize,
    header: Range<usize>,
    append: usize,
    keys: BTreeMap<String, Entry>,
    issue: Option<String>,
}
impl Section {
    fn flag(&mut self, line: usize, issue: &str) {
        self.issue
            .get_or_insert_with(|| format!("line {line}: {issue}"));
    }
    fn values(&self, raw: &[u8], file: &str) -> Value {
        Value::Object(
            self.keys
                .iter()
                .map(|(key, e)| {
                    let text = String::from_utf8_lossy(&raw[e.value.clone()]);
                    (key.clone(), fields::read(file, key, &text))
                })
                .collect(),
        )
    }
}
// Spans refer to slices of the original source. A malformed or duplicate
// declaration never silently resolves to the first occurrence.
#[derive(Default)]
struct Document {
    sections: BTreeMap<String, Section>,
    notices: Vec<(usize, &'static str)>,
    unsafe_eof: bool,
}
fn bytes_name(bytes: &[u8]) -> Option<&str> {
    std::str::from_utf8(bytes).ok().filter(|s| token(s))
}
fn parse(raw: &[u8]) -> Result<Document> {
    let mut doc = Document::default();
    let mut cursor = 0;
    let mut current = None;
    let mut section_names = BTreeMap::new();
    let mut field_names = BTreeSet::new();
    let mut count = 0usize;
    for (i, physical) in raw.split_inclusive(|c| *c == b'\n').enumerate() {
        let line = i + 1;
        let row = cursor..cursor + physical.len();
        cursor = row.end;
        let raw_line = physical.strip_suffix(b"\n").unwrap_or(physical);
        let raw_line = raw_line.strip_suffix(b"\r").unwrap_or(raw_line);
        let body = if i == 0 {
            raw_line
                .strip_prefix(&[0xef, 0xbb, 0xbf])
                .unwrap_or(raw_line)
        } else {
            raw_line
        };
        let text = body
            .split(|b| *b == b';')
            .next()
            .unwrap_or_default()
            .trim_ascii();
        if text.is_empty() {
            continue;
        }
        let end = physical.ends_with(b"\n");
        if !end {
            doc.unsafe_eof = true
        }
        let risk = if !end {
            Some("missing final LF, a fresh game INI may ignore this entry")
        } else if body.contains(&b'\r') || body.contains(&0) {
            Some("control bytes in declaration")
        } else if raw_line.len() > MAX_LINE {
            Some("line exceeds the game's 511-byte payload")
        } else {
            None
        };
        if text.starts_with(b"[") {
            current = None;
            field_names.clear();
            let Some(name) = text.strip_suffix(b"]").and_then(|s| bytes_name(&s[1..])) else {
                if doc.notices.len() < 64 {
                    doc.notices
                        .push((line, "unsupported section header or include"));
                }
                continue;
            };
            let alias = section_names.insert(name.to_ascii_lowercase(), name);
            if let Some(other) = alias
                && other != name
                && let Some(decl) = doc.sections.get_mut(other)
            {
                decl.flag(line, "section differs only by case");
            }
            let part = doc.sections.entry(name.to_owned()).or_default();
            if part.line != 0 {
                part.flag(line, "duplicate section");
                continue;
            }
            if alias.is_some() {
                part.flag(line, "section differs only by case");
            }
            part.line = line;
            part.append = row.end;
            part.header = row;
            if body.len() != raw_line.len() {
                part.flag(line, "UTF-8 BOM before the first header");
            }
            if let Some(msg) = risk {
                part.flag(line, msg);
            }
            current = Some(name);
            ensure!(
                doc.sections.len() <= MAX_SECTIONS,
                "more than {MAX_SECTIONS} INI sections"
            );
            continue;
        }
        let Some(section) = current.and_then(|n| doc.sections.get_mut(n)) else {
            continue;
        };
        if let Some(msg) = risk {
            section.flag(line, msg);
        }
        let Some(assign) = text.iter().position(|b| *b == b'=') else {
            section.flag(line, "unrecognized declaration");
            continue;
        };
        let Some(key) = bytes_name(text[..assign].trim_ascii()) else {
            section.flag(line, "non-addressable key");
            continue;
        };
        if !field_names.insert(key.to_ascii_lowercase()) {
            section.flag(line, "duplicate key");
            continue;
        }
        count += 1;
        ensure!(count <= MAX_KEYS, "more than {MAX_KEYS} INI entries");
        // Compute offsets from the exact byte slices, even when the same
        // text occurs in the key, comment or a different field.
        let rhs = &text[assign + 1..];
        let start = row.start + raw_line.len() - body.len()
            + (body.len() - body.trim_ascii_start().len())
            + assign
            + 1
            + (rhs.len() - rhs.trim_ascii_start().len());
        let value = start..start + rhs.trim_ascii().len();
        ensure!(value.end <= row.end, "invalid INI span at line {line}");
        section.append = row.end;
        section
            .keys
            .insert(key.to_owned(), Entry { line, row, value });
    }
    Ok(doc)
}
fn row(file: &str, key: &str, v: &Value, eol: &str) -> Result<String> {
    ensure!(token(key), "invalid INI key");
    let text = format!("{key}={}", fields::write(file, key, v)?);
    ensure!(text.len() <= MAX_LINE, "INI line exceeds {MAX_LINE} bytes");
    Ok(text + eol)
}
fn ending(raw: &[u8]) -> &'static str {
    if raw
        .iter()
        .position(|v| *v == b'\n')
        .is_some_and(|i| i > 0 && raw[i - 1] == b'\r')
    {
        "\r\n"
    } else {
        "\n"
    }
}
fn matches(value: &Value, expected: &Value) -> bool {
    value == expected || value.as_f64().is_some_and(|a| expected.as_f64() == Some(a))
}
fn update(file: &str, name: &str, raw: &[u8], v: &Value) -> Result<Vec<u8>> {
    object(v, "op target path? expected? value?")?;
    ensure!(token(name), "invalid section name");
    let op = field(v, "op")?;
    ensure!(
        matches!(op, "create" | "set" | "remove"),
        "INI sections support create, set or remove"
    );
    ensure!(
        op != "create" || v.get("expected").is_none(),
        "create checks absence"
    );
    ensure!(
        (op == "remove") == v.get("value").is_none(),
        "pass a value only for create or set"
    );
    let source = parse(raw)?;
    let eol = ending(raw);
    let mut out = raw.to_vec();
    if op == "create" && v.get("path").is_none() {
        ensure!(
            !source.sections.keys().any(|s| s.eq_ignore_ascii_case(name)),
            "conflict: section {name} already exists or differs only by case"
        );
        ensure!(
            !source.unsafe_eof,
            "add a final LF before appending a section"
        );
        let entries = v["value"]
            .as_object()
            .context("use a key/value object for a new section")?;
        ensure!(
            !entries.is_empty() && entries.len() <= 4096,
            "expected 1..4096 keys in a new section"
        );
        if !out.is_empty() && !out.ends_with(b"\n") {
            out.extend(eol.as_bytes());
        }
        out.extend(format!("[{name}]{eol}").as_bytes());
        let mut seen = BTreeSet::new();
        for (key, value) in entries {
            ensure!(seen.insert(key.to_ascii_lowercase()), "ambiguous key {key}");
            out.extend(row(file, key, value, eol)?.as_bytes());
        }
        return Ok(out);
    }
    let section = source
        .sections
        .get(name)
        .with_context(|| format!("unknown section [{name}] (case sensitive)"))?;
    if let Some(problem) = &section.issue {
        bail!("cannot safely edit [{name}] in {file}: {problem}");
    }
    if v.get("path").is_none() {
        ensure!(op == "remove", "set a single INI field using path /Key");
        ensure!(
            section
                .keys
                .values()
                .all(|e| std::str::from_utf8(&raw[e.value.clone()]).is_ok()),
            "section contains a non-UTF-8 field; a lossy preview cannot authorize removal"
        );
        ensure!(
            v.get("expected") == Some(&section.values(raw, file)),
            "conflict: whole section removal requires the complete current value as expected"
        );
        // Keep comments and whitespace unrelated to the section fields.
        let mut spans = section
            .keys
            .values()
            .map(|entry| entry.row.clone())
            .collect::<Vec<_>>();
        spans.sort_by_key(|r| r.start);
        let mut start = section.header.end;
        let mut kept = Vec::new();
        kept.extend(&raw[..section.header.start]);
        for span in spans {
            kept.extend(&raw[start..span.start]);
            start = span.end;
        }
        kept.extend(&raw[start..]);
        return Ok(kept);
    }
    let key = field(v, "path")?
        .strip_prefix('/')
        .filter(|s| token(s))
        .context("use /Key")?;
    if op == "create" {
        ensure!(
            !section.keys.keys().any(|s| s.eq_ignore_ascii_case(key)),
            "conflict: key {key} already exists or differs only by case"
        );
        let addition = row(file, key, &v["value"], eol)?;
        out.splice(section.append..section.append, addition.bytes());
    } else {
        let entry = section
            .keys
            .get(key)
            .with_context(|| format!("unknown key {key} (case sensitive)"))?;
        let old = std::str::from_utf8(&raw[entry.value.clone()])
            .context("selected value is not UTF-8, use an explicit source edit")?;
        if let Some(expected) = v.get("expected") {
            ensure!(
                matches(&fields::read(file, key, old), expected),
                "conflict: expected value changed at [{name}] {key} (line {})",
                entry.line
            );
        }
        if op == "remove" {
            out.drain(entry.row.clone());
        } else {
            let new = fields::write(file, key, &v["value"])?;
            let row = &raw[entry.row.clone()];
            let line = row.strip_suffix(b"\n").unwrap_or(row);
            let prior = line.strip_suffix(b"\r").unwrap_or(line).len();
            ensure!(
                prior.saturating_sub(entry.value.len()) + new.len() <= MAX_LINE,
                "INI line exceeds {MAX_LINE} bytes"
            );
            out.splice(entry.value.clone(), new.bytes());
        }
    }
    Ok(out)
}
pub(in super::super) fn edit(
    image: &mut Image,
    file: &str,
    section: &str,
    v: &Value,
) -> Result<()> {
    ensure!(
        managed(file) && !image.roles.contains_key(file),
        "ambiguous INI file"
    );
    let raw = image.files.get(file).map(AsRef::as_ref).unwrap_or_default();
    let next = update(file, section, raw, v)?;
    ensure!(next.len() <= 8 << 20, "INI exceeds 8 MiB");
    image.put(file.into(), next.into())
}
