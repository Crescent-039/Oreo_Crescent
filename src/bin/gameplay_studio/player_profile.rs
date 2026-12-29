//! Whitelisted installation settings, copied once per match. The lobby profile,
//! network identity, spawn files, developer tools and test flags stay outside.
use super::*;

const DISPLAY: &str = "Language GraphicsAPI VSync FrameLimit PerformanceStats Display Zoom OriginalShape SidebarColumns YROriginalStyle MouseWheelZoom InGameUiScale InGameTextScale TouchControls RightClickOrders LockCursor HealthBars HdRadar SmoothSidebar HighRefreshRateInBattle DetailedEvaText ConvenienceHelp CompactSuperTimers GroupedSuperTimers SuperweaponBuildingTimers MinimapBeacons ColorVisionMode Antialiasing HdArt HouseColorStrength ShiftQueue ShiftQueueCount CommanderFeedback MovieSubtitleOutline OreoVxl OreoWater OreoLighting OreoEffects OreoDx12Capture";
const OPTIONS: &str = "ScrollMethod ScrollRate AutoScroll DetailLevel SidebarCameoText UnitActionLines ShowHidden ToolTips";
type Settings = BTreeMap<(String, String), String>;

fn read(game: &Path, file: &str, hotkeys: &mut Vec<(String, i32)>) -> Result<Settings> {
    let mut values = BTreeMap::new();
    if !check_path(game, Path::new(file), true)? {
        return Ok(values);
    }
    let bytes = read_bounded(&game.join(file), 2 << 20)?;
    let mut section = String::new();
    for line in String::from_utf8_lossy(&bytes)
        .trim_start_matches('\u{feff}')
        .lines()
    {
        let line = line.split(';').next().unwrap_or_default().trim();
        if let Some(name) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            section = name.trim().to_ascii_lowercase();
            if section == "hotkey" {
                hotkeys.clear();
            }
        } else if let Some((key, value)) = line.split_once('=') {
            let value = value.trim();
            let key = key.trim();
            if section == "hotkey" {
                // HotkeyBindings compares registered names byte-for-byte and
                // resolves collisions in file order. Never fold or sort these.
                if !key.is_empty()
                    && key.len() <= 96
                    && key
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"_-.".contains(&c))
                    && let Ok(code) = value.parse::<i32>()
                {
                    hotkeys.push((key.to_owned(), code));
                }
                continue;
            }
            if value.len() <= 96
                && value.bytes().all(|v| v.is_ascii_graphic() || v == b' ')
                && !value.contains(['[', ']', '='])
            {
                values.insert(
                    (section.clone(), key.trim().to_ascii_lowercase()),
                    value.to_owned(),
                );
            }
        }
    }
    Ok(values)
}

fn get<'a>(values: &'a Settings, section: &str, key: &str) -> Option<&'a str> {
    values
        .get(&(section.to_ascii_lowercase(), key.to_ascii_lowercase()))
        .map(String::as_str)
}

fn flag(value: Option<&str>, fallback: bool) -> bool {
    match value.unwrap_or_default().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => true,
        "0" | "false" | "no" | "off" => false,
        _ => fallback,
    }
}

pub(super) fn inherit(game: &Path, dir: &Path) -> Result<LaunchMode> {
    let mut hotkeys = Vec::new();
    let mut values = read(game, "RA2MD.ini", &mut hotkeys)?;
    let speed = get(&values, "Options", "GameSpeed")
        .and_then(|v| v.parse::<u8>().ok())
        .filter(|v| (1..=5).contains(v))
        .unwrap_or(2);
    values.extend(read(game, "VERA.INI", &mut hotkeys)?);
    let vera = |key: &str| get(&values, "VERA", key);
    let volume = |key: &str, default: f32| {
        get(&values, "Audio", key)
            .and_then(|s| s.parse::<f32>().ok())
            .filter(|v| v.is_finite())
            .unwrap_or(default)
            .clamp(0., 1.)
    };
    let sound = volume("SoundVolume", 0.7);
    let voice = volume("VoiceVolume", 0.7);
    let score = volume("ScoreVolume", volume("MusicVolume", 0.4));
    let yes = |v: bool| if v { "yes" } else { "no" };
    let music = yes(flag(get(&values, "Audio", "InGameMusic"), true));
    let fullscreen = flag(vera("FullScreen"), false);
    let exclusive = fullscreen && flag(vera("ExclusiveFullscreen"), false);
    let mode = if exclusive {
        LaunchMode::Exclusive
    } else if fullscreen {
        LaunchMode::Borderless
    } else {
        LaunchMode::Windowed
    };
    let size = vera("GameResolution")
        .and_then(|s| s.split_once(['x', 'X']))
        .and_then(|(w, h)| Some((w.parse::<u32>().ok()?, h.parse::<u32>().ok()?)))
        .filter(|(w, h)| (640..=7680).contains(w) && (480..=4320).contains(h));
    let res = size
        .map(|(w, h)| format!("{w}x{h}"))
        .unwrap_or_else(|| "auto".into());
    let mut profile = format!(
        "[Intro]\nPlay=no\n[Audio]\nSoundVolume={sound}\nVoiceVolume={voice}\nScoreVolume={score}\nMusicVolume={score}\nInGameMusic={music}\n"
    );
    let mut add = |section: &str, keys: &str| {
        for key in keys.split_whitespace() {
            if let Some(value) = get(&values, section, key) {
                profile.push_str(&format!("{key}={value}\n"));
            }
        }
    };
    add("Audio", "IsScoreRepeat IsScoreShuffle SoundLatency");
    profile.push_str(&format!(
        "[Video]\nWindowed={}\nFullScreen={}\n",
        yes(!fullscreen),
        yes(fullscreen)
    ));
    if let Some((w, h)) = size {
        profile.push_str(&format!("ScreenWidth={w}\nScreenHeight={h}\n"));
    }
    profile.push_str(&format!("[Options]\nGameSpeed={speed}\n"));
    for (section, keys) in [("Options", OPTIONS), ("VERA", DISPLAY)] {
        if section == "VERA" {
            profile.push_str(&format!(
                "[VERA]\nGameResolution={res}\nFullScreen={}\nExclusiveFullscreen={}\n",
                yes(fullscreen),
                yes(exclusive)
            ));
        }
        for key in keys.split_whitespace() {
            if let Some(value) = get(&values, section, key) {
                profile.push_str(&format!("{key}={value}\n"));
            }
        }
    }
    // [Hotkey] is a complete map, not a set of overrides on the retail
    // archive. Do not create an empty section when the player uses defaults.
    if !hotkeys.is_empty() {
        profile.push_str("[Hotkey]\n");
        for (key, code) in hotkeys {
            profile.push_str(&format!("{key}={code}\n"));
        }
    }
    for file in ["VERA.INI", "RA2MD.ini"] {
        put_file(dir, Path::new(file), profile.as_bytes())?;
    }
    let preset = Path::new("oreo-render-preset.json");
    if check_path(game, preset, true)? {
        let bytes = read_bounded(&game.join(preset), 4 << 20)?;
        put_file(dir, preset, &bytes)?;
    }
    let spawn = dir.join("spawn.ini");
    let original = fs::read_to_string(&spawn)?;
    ensure!(
        original == studio_session::offline(true) || original == studio_session::offline(false),
        "unexpected campaign recipe"
    );
    replace_file(
        &spawn,
        studio_session::player_recipe(original == studio_session::offline(true), speed).as_bytes(),
    )?;
    Ok(mode)
}

#[cfg(test)]
#[test]
fn gameplay_studio_player_inherits_preferences_without_lobby_or_authoring_data() -> Result<()> {
    let game = tempfile::tempdir()?;
    let root = game.path();
    fs::write(
        root.join("RA2MD.ini"),
        "[Options]\nGameSpeed=5\n[Audio]\nVoiceVolume=0.01\nScoreVolume=0.21\n",
    )?;
    let ini = "\u{feff}[VERA]\nGameResolution=1366x768\nFullScreen=yes\nExclusiveFullscreen=yes\nGraphicsAPI=dx12\nVSync=no\nAntialiasing=2\nFrameLimit=165\nOreoVxl=mesh\nSkirmishCheats=yes\n[Audio]\nSoundVolume=0.4\nVoiceVolume=0.63\nInGameMusic=yes\n[Network]\nNetID=private\n";
    let ini = format!("{ini}[Hotkey]\nStopObject=88\nScreenCapture=123\ninjected]=1\n");
    fs::write(root.join("VERA.INI"), &ini)?;
    fs::write(root.join("oreo-render-preset.json"), "{}")?;
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path();
    fs::write(dir.join("spawn.ini"), studio_session::offline(false))?;
    assert_eq!(inherit(root, dir)?, LaunchMode::Exclusive);
    let data = fs::read_to_string(dir.join("VERA.INI"))?;
    assert_eq!(data, fs::read_to_string(dir.join("RA2MD.ini"))?);
    for expected in [
        "GraphicsAPI=dx12",
        "FrameLimit=165",
        "VSync=no",
        "OreoVxl=mesh",
        "SoundVolume=0.4",
        "VoiceVolume=0.63",
        "ScoreVolume=0.21",
        "InGameMusic=yes",
        "Antialiasing=2",
        "ScreenWidth=1366",
        "ScreenHeight=768",
        "ExclusiveFullscreen=yes",
    ] {
        assert!(data.contains(expected), "{expected}");
    }
    assert!(!data.contains("NetID") && !data.contains("Cheats") && !data.contains("injected"));
    assert!(data.contains("[Hotkey]\nStopObject=88\nScreenCapture=123\n"));
    assert_eq!(
        fs::read_to_string(dir.join("spawn.ini"))?,
        studio_session::player_recipe(false, 5)
    );
    assert_eq!(fs::read_to_string(root.join("VERA.INI"))?, ini);
    assert_eq!(
        fs::read_to_string(dir.join("oreo-render-preset.json"))?,
        "{}"
    );
    Ok(())
}
