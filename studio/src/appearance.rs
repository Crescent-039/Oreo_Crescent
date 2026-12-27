//! Window preferences stay outside projects, package hashes and player slots.
use crate::{
    LaunchDisplay, Theme, model,
    resolution::{LaunchMode, LaunchSize},
};
use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

// Never store translated labels or palette colors in the preference file.
const THEMES: [&str; 4] = ["mono", "arctic", "amber", "mint"];

fn path(name: &str) -> Option<PathBuf> {
    let var = |key: &str| {
        std::env::var_os(key)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    let parent = if cfg!(windows) {
        var("LOCALAPPDATA")
    } else if cfg!(target_os = "macos") {
        var("HOME").map(|p| p.join("Library/Application Support"))
    } else {
        var("XDG_CONFIG_HOME").or_else(|| var("HOME").map(|p| p.join(".config")))
    }?;
    Some(parent.join("OreoStudio").join(name))
}

fn read_key(path: &Path) -> Option<String> {
    if !path.symlink_metadata().ok()?.is_file() {
        return None;
    }
    let mut key = String::new();
    fs::File::open(path)
        .ok()?
        .take(64)
        .read_to_string(&mut key)
        .ok()?;
    if key.len() >= 64 {
        return None;
    }
    Some(key.trim().to_owned())
}

fn write_key(path: &Path, name: &str) -> io::Result<()> {
    let parent = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    fs::create_dir_all(parent)?;
    match path.symlink_metadata() {
        Ok(meta) if !meta.is_file() => return Err(io::ErrorKind::InvalidInput.into()),
        Err(err) if err.kind() != io::ErrorKind::NotFound => return Err(err),
        _ => {}
    }
    // Multiple editor and player windows may be open. Replace a complete
    // preference on explicit confirmation only, never on window close.
    let mut f = tempfile::NamedTempFile::new_in(parent)?;
    writeln!(f, "{name}")?;
    f.flush()?;
    f.persist(path).map_err(|e| e.error)?;
    Ok(())
}

fn load(path: &Path) -> Option<i32> {
    let key = read_key(path)?;
    THEMES.iter().position(|&s| s == key).map(|i| i as i32)
}

fn save(path: &Path, index: i32) -> io::Result<()> {
    let name = THEMES
        .get(index as usize)
        .ok_or(io::ErrorKind::InvalidInput)?;
    write_key(path, name)
}

pub(super) fn install_resolution(display: LaunchDisplay<'_>) {
    bind_resolution(display, path("resolution.txt"));
}

pub(super) fn bind_resolution(display: LaunchDisplay<'_>, file: Option<PathBuf>) {
    let names = LaunchSize::CHOICES.map(|size| {
        let [w, h] = size.pixels();
        format!("{w}x{h}")
    });
    let default = LaunchSize::CHOICES
        .iter()
        .position(|&choice| choice == LaunchSize::default())
        .expect("default is a launch choice") as i32;
    // Legacy keys contain just the resolution. A complete preference is
    // replaced atomically so two windows cannot save a mixed pair.
    let (selected, mode) = file
        .as_deref()
        .and_then(read_key)
        .and_then(|key| {
            let (name, mode) = key.split_once(' ').unwrap_or((&key, "windowed"));
            let index = names.iter().position(|x| x == name)?;
            let mode = match mode {
                "windowed" => 0,
                "borderless" => 1,
                "exclusive" => 2,
                _ => return None,
            };
            Some((index as i32, mode))
        })
        .unwrap_or((default, 0));
    display.set_choices(model(
        names
            .iter()
            .map(|name| name.replace('x', " × ").into())
            .collect(),
    ));
    display.set_initial(default);
    display.set_selected(selected);
    display.set_mode(mode);
    display.set_temporary(false);
    display.on_persist(move |i, mode| {
        let Some(key) = names.get(i as usize) else {
            return false;
        };
        let key = match mode {
            0 => key.clone(),
            1 => format!("{key} borderless"),
            2 => format!("{key} exclusive"),
            _ => return false,
        };
        file.as_ref()
            .is_some_and(|path| write_key(path, &key).is_ok())
    });
}

/// The local presentation mode accompanies visible launches only.
pub(super) fn launch(display: LaunchDisplay<'_>, body: &mut serde_json::Value) {
    let mode = match display.get_mode() {
        1 => LaunchMode::Borderless,
        2 => LaunchMode::Exclusive,
        _ => LaunchMode::Windowed,
    };
    body["size"] = serde_json::json!(size(display));
    if !mode.windowed() {
        body["mode"] = serde_json::json!(mode);
    }
}

pub(super) fn size(display: LaunchDisplay<'_>) -> LaunchSize {
    LaunchSize::CHOICES
        .get(display.get_selected() as usize)
        .copied()
        .unwrap_or_default()
}

// These two bundled vector illustrations use only grayscale paint attributes.
// Recolor the stops as well as the strokes so the fade ends at the exact
// panel color, even on the light theme. Keep vector resolution for high DPI.
fn illustration(player: bool, panel: slint::Color, ink: slint::Color) -> slint::Image {
    let source = if player {
        include_str!("relay.svg")
    } else {
        include_str!("signal.svg")
    };
    let mut svg = String::with_capacity(source.len() + 256);
    for (i, s) in source.split('"').enumerate() {
        if i > 0 {
            svg.push('"');
        }
        let paint = match s.as_bytes() {
            b"white" => Some(255),
            [b'#', a, b, c] if a == b && b == c => {
                u8::from_str_radix(&s[1..2], 16).ok().map(|v| v * 17)
            }
            [b'#', _, _, _, _, _, _] if s[1..3] == s[3..5] && s[1..3] == s[5..7] => {
                u8::from_str_radix(&s[1..3], 16).ok()
            }
            _ => None,
        };
        if let Some(level) = paint {
            use std::fmt::Write as _;
            let t = level.saturating_sub(17) as u32;
            let mix = |a: u8, b: u8| ((238 - t) * u32::from(a) + t * u32::from(b) + 119) / 238;
            let _ = write!(
                svg,
                "#{:02x}{:02x}{:02x}",
                mix(panel.red(), ink.red()),
                mix(panel.green(), ink.green()),
                mix(panel.blue(), ink.blue())
            );
        } else {
            svg.push_str(s);
        }
    }
    slint::Image::load_from_svg_data(svg.as_bytes()).unwrap_or_default()
}

pub(super) fn install(theme: Theme<'_>) {
    bind(theme, path("appearance.txt"))
}

pub(super) fn bind(theme: Theme<'_>, file: Option<PathBuf>) {
    theme.on_illustration(illustration);
    theme.set_saved(file.as_deref().and_then(load).unwrap_or_default());
    theme.on_persist(move |i| file.as_ref().is_some_and(|p| save(p, i).is_ok()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preferences_are_explicit_atomic_and_local() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("中文 目录/appearance.txt");
        assert_eq!(load(&path), None);
        assert!(!path.parent().unwrap().exists());
        for i in [1, 3, 2, 0] {
            save(&path, i)?;
            assert_eq!(load(&path), Some(i));
            assert_eq!(fs::read_dir(path.parent().unwrap())?.count(), 1);
        }
        for i in [-1, 4, i32::MAX] {
            assert!(save(&path, i).is_err());
            assert_eq!(load(&path), Some(0));
        }
        for corrupt in [b"unknown".as_slice(), &[0xff], &[b' '; 80]] {
            fs::write(&path, corrupt)?;
            assert_eq!(load(&path), None);
        }
        assert!(save(temp.path(), 2).is_err());
        assert!(temp.path().is_dir());
        Ok(())
    }
}
