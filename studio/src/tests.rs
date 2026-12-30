use super::*;
use slint::platform::{
    Key, Platform, PointerEventButton, WindowAdapter, WindowEvent,
    software_renderer::{MinimalSoftwareWindow, RepaintBufferType},
};
use slint::{LogicalPosition, Model, PhysicalSize};

#[path = "../../src/bin/gameplay_studio/project.rs"]
mod project;

struct Headless;
impl Platform for Headless {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer))
    }
}

fn snapshot(window: &slint::Window, name: &str) -> Result<()> {
    slint::platform::update_timers_and_animations();
    let image = window.take_snapshot()?;
    if let Some(dir) = std::env::var_os("OREO_STUDIO_TEST_OUTPUT") {
        std::fs::write(
            std::path::Path::new(&dir).join(format!(
                "{name}-{}-{}.rgba",
                image.width(),
                image.height()
            )),
            image.as_bytes(),
        )
        .map_err(|err| anyhow::anyhow!("snapshot {name} into {dir:?}: {err}"))?;
    }
    Ok(())
}

fn pointer(window: &slint::Window, x: f32, y: f32, click: bool) {
    let position = LogicalPosition::new(x, y);
    let button = PointerEventButton::Left;
    window.dispatch_event(WindowEvent::PointerMoved { position });
    if click {
        window.dispatch_event(WindowEvent::PointerPressed { position, button });
        window.dispatch_event(WindowEvent::PointerReleased { position, button });
    }
}

fn key(window: &slint::Window, key: Key) {
    window.dispatch_event(WindowEvent::KeyPressed { text: key.into() });
    window.dispatch_event(WindowEvent::KeyReleased { text: key.into() });
    slint::platform::update_timers_and_animations();
}

#[test]
fn desktop_resolution_picker() -> Result<()> {
    slint::platform::set_platform(Box::new(Headless)).unwrap();
    let base = tempfile::tempdir()?;
    let pref = base.path().join("settings/resolution.txt");
    let root = base.path().join("Mods/Preview");
    project::create_project(&root)?;
    let mut project = project::Workspace::open(&root, None, false)?.dispatch("/api/open", b"{}")?;
    project["playable"] = json!(true);
    let flow = json!({
        "slot":"second","available":true,"version":"revision","canPlay":true,
        "title":"断桥撤离","playLabel":"进入关卡","stage":"intro",
        "stages":[{"id":"intro","title":"任务简报","map":"project/intro.map","unlocked":true}]
    });
    // Intercept all launches before the process boundary. No client or real
    // campaign profile is involved in a software-rendered input test.
    let sent = Rc::new(RefCell::new(Value::Null));
    let record = sent.clone();
    let overview = json!({"value":{"flow":flow}});
    let (editor, _editor_poll) = create(move |op, value| match op {
        "open" => Ok(project.clone()),
        "maps" => Ok(json!({"maps":["project/intro.map"]})),
        "play" => {
            *record.borrow_mut() = value;
            Ok(json!({"started":true}))
        }
        "status" => Ok(json!({"running":true})),
        "workbench" if value.is_null() => Ok(overview.clone()),
        "workbench" => {
            if value["method"] == "flow.start" {
                *record.borrow_mut() = value["params"].clone();
            }
            Ok(json!({"queued":true}))
        }
        _ => bail!("unexpected editor call {op}"),
    })?;
    let window = editor.window();
    let size = || appearance::size(editor.global::<LaunchDisplay>()).pixels();
    appearance::bind(editor.global::<Theme>(), None);
    appearance::bind_resolution(editor.global::<LaunchDisplay>(), Some(pref.clone()));
    window.set_size(PhysicalSize::new(1080, 680));
    editor.show()?;
    editor.invoke_desk_click("do".into(), "refresh".into());
    snapshot(window, "resolution-narrow")?;
    assert_eq!(size(), [1920, 1080]);
    assert!(!pref.exists());
    pointer(window, 840., 33., true);
    snapshot(window, "resolution-list")?;
    assert!(editor.global::<LaunchDisplay>().get_opened());
    pointer(window, 820., 149., true);
    assert_eq!(size(), [1280, 720]);
    editor.invoke_desk_click("do".into(), "flow/start".into());
    assert_eq!(
        *sent.borrow(),
        json!({"version":"revision","slot":"second","size":[1280,720]})
    );
    key(window, Key::F5);
    assert!(editor.get_map_list());
    pointer(window, 690., 92., true);
    snapshot(window, "resolution-maps")?;
    assert!(editor.global::<LaunchDisplay>().get_opened());
    key(window, Key::DownArrow);
    key(window, Key::DownArrow);
    key(window, Key::Return);
    assert_eq!(size(), [1600, 900]);
    assert_eq!(editor.get_dialog(), "list");
    key(window, Key::Return);
    assert_eq!(sent.borrow()["map"], "project/intro.map");
    assert_eq!(sent.borrow()["size"], json!([1600, 900]));
    assert_eq!(std::fs::read_to_string(&pref)?.trim(), "1600x900");
    assert!(!editor.get_dirty());
    editor.hide()?;

    let record = sent.clone();
    let (player, _player_poll) = workbench::create_campaign(move |body| {
        if body.is_null() {
            return Ok(json!({"value":flow}));
        }
        *record.borrow_mut() = body;
        Ok(json!({"queued":true}))
    })?;
    let window = player.window();
    appearance::bind(player.global::<Theme>(), None);
    appearance::bind_resolution(player.global::<LaunchDisplay>(), Some(pref.clone()));
    let selected = || appearance::size(player.global::<LaunchDisplay>()).pixels();
    assert_eq!(selected(), [1600, 900]);
    assert_eq!(sent.borrow()["method"], "flow.status");
    assert!(sent.borrow()["params"].get("size").is_none());
    window.set_size(PhysicalSize::new(990, 650));
    player.show()?;
    std::thread::sleep(Duration::from_millis(140));
    snapshot(window, "resolution-campaign")?;
    assert!(!player.get_busy());
    pointer(window, 660., 29., true);
    snapshot(window, "resolution-campaign-list")?;
    key(window, Key::UpArrow);
    key(window, Key::Escape);
    assert_eq!(selected(), [1600, 900]);
    assert!(!player.global::<LaunchDisplay>().get_opened());
    player.global::<Theme>().invoke_apply(3);
    pointer(window, 660., 29., true);
    snapshot(window, "resolution-campaign-light")?;
    pointer(window, 650., 320., true);
    assert_eq!(selected(), [2560, 1440]);
    pointer(window, 110., 195., true);
    assert_eq!(sent.borrow()["method"], "flow.start");
    assert_eq!(sent.borrow()["params"]["size"], json!([2560, 1440]));
    assert_eq!(
        size(),
        [1600, 900],
        "another window changed our pending size"
    );
    assert_eq!(std::fs::read_to_string(&pref)?.trim(), "2560x1440");
    let display = player.global::<LaunchDisplay>();
    display.invoke_present(2);
    display.invoke_apply(7);
    assert_eq!(selected(), [3840, 2160]);
    assert_eq!(std::fs::read_to_string(&pref)?.trim(), "3840x2160 exclusive");
    appearance::bind_resolution(player.global::<LaunchDisplay>(), Some(pref.clone()));
    assert_eq!(player.global::<LaunchDisplay>().get_mode(), 2);
    let mut request = json!({});
    appearance::launch(player.global::<LaunchDisplay>(), &mut request);
    assert_eq!(request, json!({"size":[3840,2160],"mode":"exclusive"}));
    assert_eq!(editor.global::<LaunchDisplay>().get_mode(), 0);
    std::fs::write(&pref, "invalid")?;
    appearance::bind_resolution(player.global::<LaunchDisplay>(), Some(pref));
    assert_eq!(selected(), [1920, 1080]);
    appearance::bind_resolution(player.global::<LaunchDisplay>(), None);
    player.global::<LaunchDisplay>().invoke_apply(1);
    assert!(player.global::<LaunchDisplay>().get_temporary());
    assert_eq!(selected(), [1280, 720]);
    player.hide()?;
    Ok(())
}

#[test]
#[ignore = "needs stock digital game data via OREO_FORGE_TEST_DATA"]
fn desktop_emerald_valley() -> Result<()> {
    slint::platform::set_platform(Box::new(Headless)).unwrap();
    let data = std::env::var_os("OREO_FORGE_TEST_DATA").context("missing stock data")?;
    let base = tempfile::tempdir()?;
    let root = base.path().join("Mods/Watershed");
    project::create_project(&root)?;
    let mut ws = project::Workspace::open(&root, None, false)?;
    let desk = project::forge::desktop::Desktop::open(&ws, Some(data.into()))?;
    let (w, _poll) = create(move |op, v| {
        if op == "workbench" {
            desk.dispatch(v)
        } else {
            ws.dispatch(&format!("/api/{op}"), &serde_json::to_vec(&v)?)
        }
    })?;
    let window = w.window();
    window.set_size(PhysicalSize::new(1366, 810));
    w.show()?;
    let wait = |ready: fn(&WorkView) -> bool| {
        let start = std::time::Instant::now();
        while start.elapsed().as_secs() < 45 {
            slint::platform::update_timers_and_animations();
            if ready(&w.get_work()) {
                return;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        panic!(
            "timeout at {} ({}, {})",
            w.get_work().heading,
            w.get_feedback(),
            w.get_dialog_title()
        );
    };
    let act = |op: &str, id: &str| w.invoke_desk_click(op.into(), id.into());
    wait(|p| p.revision.len() == 10 && p.revision.bytes().all(|v| v.is_ascii_hexdigit()));
    act("page", "production");
    wait(|p| p.section == "production" && p.tabs.row_count() == 4);
    act("sub", "maps");
    wait(|p| p.buttons.iter().any(|b| b.key == "land/new"));
    assert!(
        w.get_work()
            .buttons
            .iter()
            .any(|b| b.key == "land/frontier")
    );
    snapshot(window, "dusk-project")?;
    assert!(
        w.get_work()
            .buttons
            .iter()
            .any(|b| b.key == "land/mistwater")
    );
    window.set_size(PhysicalSize::new(1080, 680));
    snapshot(window, "mistwater-project")?;
    // Hit the rightmost map shortcut at the minimum editor width.
    pointer(window, 702., 120., true);
    wait(|p| {
        p.heading == "雾岭水乡" && p.has_image && p.actions.iter().any(|a| a.key == "prod/apply")
    });
    assert_eq!(w.get_work().caption, "LANDSCAPE   /   24");
    assert!(w.get_work().rows.iter().any(|r| r.key == "land/valley"));
    assert!(!w.get_work().rows.iter().any(|r| r.key == "land/mist"));
    assert_eq!(w.get_work().side_heading, "雾岭水乡 · 草甸河谷");
    snapshot(window, "mistwater-narrow")?;
    window.set_size(PhysicalSize::new(1366, 810));
    snapshot(window, "mistwater-preview")?;
    act("select", "biome/tundra");
    wait(|p| {
        p.side_heading == "雾岭水乡 · 积雪苔原"
            && p.has_image
            && p.actions.iter().any(|a| a.key == "prod/apply")
    });
    assert!(!root.join("Maps/Mistwater.map").exists());
    act("do", "land/back");
    wait(|p| p.buttons.iter().any(|b| b.key == "land/frontier"));
    act("do", "land/frontier");
    wait(|p| {
        p.heading == "暮色边境" && p.has_image && p.actions.iter().any(|b| b.key == "prod/apply")
    });
    let frontier = root.join("Maps/DuskFrontier.map");
    assert!(!frontier.exists());
    snapshot(window, "dusk-preview")?;
    act("do", "land/details");
    wait(|p| {
        p.rows
            .iter()
            .any(|r| r.key == "land/edit//surface/slopeContrast" && r.tag == "100")
    });
    snapshot(window, "dusk-details")?;
    act("select", "land/edit//surface/dayOffset");
    assert_eq!(w.get_dialog_title(), "起始日照");
    w.invoke_action("confirm".into(), "75".into());
    wait(|p| {
        p.rows
            .iter()
            .any(|r| r.key == "land/edit//surface/dayOffset" && r.tag == "75")
    });
    assert!(!w.get_work().actions.iter().any(|a| a.key == "prod/apply"));
    window.dispatch_event(WindowEvent::PointerScrolled {
        position: LogicalPosition::new(440., 435.),
        delta_x: 0.,
        delta_y: -660.,
    });
    snapshot(window, "dusk-light")?;
    act("select", "land/edit//surface/contactFx");
    assert_eq!(w.get_dialog_title(), "接触扬尘");
    w.invoke_action("confirm".into(), "61".into());
    act("do", "land/preview");
    wait(|p| {
        p.heading == "暮色边境" && p.has_image && p.actions.iter().any(|b| b.key == "prod/apply")
    });
    assert!(!frontier.exists());
    act("do", "land/options");
    act("do", "land/layout");
    wait(|p| p.heading == "生成地形" && p.has_image && p.rows.iter().any(|r| r.key == "land/dusk"));
    assert!(w.get_work().rows.iter().any(|r| r.key == "land/mist"));
    act("select", "land/mist");
    wait(|p| p.heading == "雾岭水乡" && p.has_image);
    assert!(w.get_work().rows.iter().any(|r| r.key == "land/dusk"));
    act("select", "land/dusk");
    wait(|p| p.heading == "暮色边境" && p.has_image);
    act("do", "land/details");
    assert!(
        w.get_work()
            .rows
            .iter()
            .any(|r| r.key == "land/edit//surface/contactFx" && r.tag == "61")
    );
    assert!(!frontier.exists());
    act("do", "land/back");
    wait(|p| p.buttons.iter().any(|b| b.key == "land/new"));
    act("do", "land/new");
    wait(|p| p.buttons.iter().any(|b| b.key == "land/layout"));
    snapshot(window, "emerald-new")?;
    act("do", "land/layout");
    wait(|p| p.has_image && p.actions.iter().any(|b| b.key == "prod/apply"));
    let target = root.join("Maps/EmeraldValley.map");
    assert!(!target.exists());
    assert!(
        w.get_work()
            .facts
            .iter()
            .any(|f| f.title == "程序化林地" && f.sub == "目标 30%")
    );
    snapshot(window, "emerald-preview")?;
    // Exercise the actual hit areas, including the last numeric row below
    // the fold. A new preset invalidates the old write approval immediately.
    pointer(window, 570., 128., true);
    assert!(
        w.get_work()
            .rows
            .iter()
            .any(|r| r.key == "land/preset/battlefield")
    );
    snapshot(window, "emerald-details")?;
    pointer(window, 440., 435., true);
    assert!(
        w.get_work()
            .rows
            .iter()
            .any(|r| r.key == "land/edit//surface/retention" && r.tag == "-1")
    );
    assert!(!w.get_work().actions.iter().any(|a| a.key == "prod/apply"));
    snapshot(window, "emerald-battlefield")?;
    window.dispatch_event(WindowEvent::PointerScrolled {
        position: LogicalPosition::new(440., 435.),
        delta_x: 0.,
        delta_y: -1500.,
    });
    snapshot(window, "emerald-detail-scroll")?;
    pointer(window, 440., 719., true);
    assert_eq!(w.get_dialog_title(), "痕迹保留帧数");
    w.invoke_action("confirm".into(), "1200".into());
    assert!(
        w.get_work()
            .rows
            .iter()
            .any(|r| r.key == "land/edit//surface/retention" && r.tag == "1200")
    );
    assert!(!target.exists());
    // Return to styles, then open the full parameter list.
    act("do", "land/options");
    act("do", "land/options");
    wait(|p| {
        p.rows
            .iter()
            .any(|r| r.key == "land/edit//surface/forest" && r.tag == "30")
    });
    snapshot(window, "emerald-controls")?;
    window.set_size(PhysicalSize::new(1040, 680));
    snapshot(window, "emerald-narrow")?;
    act("select", "land/edit//surface/forest");
    assert!(!w.get_dialog_title().is_empty());
    w.invoke_action("confirm".into(), "35".into());
    wait(|p| {
        p.rows
            .iter()
            .any(|r| r.key == "land/edit//surface/forest" && r.tag == "35")
    });
    assert!(!w.get_work().actions.iter().any(|a| a.key == "prod/apply"));
    assert!(w.get_work().actions.iter().any(|a| a.key == "land/preview"));
    act("do", "land/preview");
    wait(|p| {
        p.facts
            .iter()
            .any(|f| f.title == "程序化林地" && f.sub == "目标 35%")
    });
    assert!(!target.exists());
    act("do", "prod/apply");
    assert_eq!(w.get_dialog_title(), "确认工程改动");
    w.invoke_action("confirm".into(), "".into());
    let start = std::time::Instant::now();
    while !target.is_file() && start.elapsed().as_secs() < 45 {
        slint::platform::update_timers_and_animations();
        std::thread::sleep(Duration::from_millis(25));
    }
    let map = std::fs::read(&target)?;
    let raw = String::from_utf8_lossy(&map);
    assert!(raw.contains("Forest=35") && raw.contains("Weather=Seasons"));
    assert!(raw.contains("Retention=1200") && raw.contains("Craters=100"));
    assert!(raw.contains("ShoreDetail=52") && raw.contains("Erosion=96"));
    w.hide()?;
    Ok(())
}

#[test]
fn desktop_editor() -> Result<()> {
    slint::platform::set_platform(Box::new(Headless)).unwrap();
    let base = tempfile::tempdir()?;
    let root = base.path().join("Mods/MyMode");
    project::create_project(&root)?;
    let programs = root.join("Scenarios");
    std::fs::create_dir(&programs)?;
    std::fs::write(
        programs.join("case.json"),
        serde_json::to_vec(&project::Workspace::trial_format()["example"])?,
    )?;
    for (file, title) in [
        ("arc", "连锁电弧与资源扣费"),
        ("channel", "持续修复与自然结束"),
        ("controller", "自动索敌与释放条件"),
        ("interrupt", "干扰中断与恢复"),
    ] {
        let mut t = project::Workspace::trial_format()["example"].clone();
        t["title"] = json!(title);
        std::fs::write(
            programs.join(format!("{file}.json")),
            serde_json::to_vec(&t)?,
        )?;
    }
    let game = base.path().join("game.stub");
    // The list test only opens the modal. A dummy file can never start a match.
    std::fs::write(&game, b"studio fixture")?;
    std::fs::create_dir(base.path().join("Maps"))?;
    std::fs::write(base.path().join("Maps/Alpine.map"), b"unrelated map")?;
    let mut ws = project::Workspace::open(&root, Some(&game), false)?;
    let list = ws.dispatch("/api/scenarios", b"{}")?;
    assert_eq!(list[0]["name"], "arc.json");
    assert_eq!(list[0]["title"], "连锁电弧与资源扣费");
    assert_eq!(list[1]["title"], "case.json");
    assert!(list[0]["detail"].as_str().unwrap().contains("30 帧"));
    let desk = project::forge::desktop::Desktop::open(&ws, None)?;
    let (w, _poll) = create(move |op, v| {
        if op == "workbench" {
            desk.dispatch(v)
        } else {
            ws.dispatch(&format!("/api/{op}"), &serde_json::to_vec(&v)?)
        }
    })?;
    let adapter = w.window();
    appearance::bind_resolution(w.global::<LaunchDisplay>(), None);
    adapter.set_size(PhysicalSize::new(1410, 874));
    w.show()?;
    let snap = |name: &str| snapshot(adapter, name);
    let mouse = |x: f32, y: f32, click: bool| pointer(adapter, x, y, click);
    let act = |op: &str, arg: &str| w.invoke_action(op.into(), arg.into());
    assert!(w.get_desk());
    let wait_desk = |expect: fn(&WorkView) -> bool| {
        for _ in 0..100 {
            slint::platform::update_timers_and_animations();
            if expect(&w.get_work()) {
                return;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        panic!(
            "workbench timed out at {} ({})",
            w.get_work().section,
            w.get_feedback()
        );
    };
    // The loading placeholder is non-empty. Wait for the project digest
    // before comparing the revision across theme changes.
    wait_desk(|v| v.revision.len() == 10 && v.revision.bytes().all(|b| b.is_ascii_hexdigit()));
    assert_eq!(w.get_work().nav.row_count(), 10);
    // Actual footer, hover, cancel and selection events in a private profile.
    let pref = base.path().join("settings/appearance.txt");
    let theme = w.global::<Theme>();
    appearance::bind(w.global::<Theme>(), Some(pref.clone()));
    let before = w.get_work().revision;
    assert_eq!(theme.get_choices().row_count(), 4);
    assert_eq!(theme.get_saved(), 0);
    mouse(1320., 856., true);
    snap("theme-list")?;
    assert!(theme.get_opened());
    mouse(1230., 627., false);
    snap("theme-peek")?;
    assert_eq!(theme.get_current(), 1);
    mouse(540., 230., false);
    slint::platform::update_timers_and_animations();
    assert_eq!(theme.get_current(), 1);
    assert!(!pref.exists());
    mouse(320., 121., true);
    snap("theme-dismissed")?;
    assert!(!theme.get_opened());
    assert_eq!(theme.get_current(), 0);
    assert!(!pref.exists());
    for i in [1, 2, 3, 0] {
        mouse(1320., 856., true);
        slint::platform::update_timers_and_animations();
        mouse(1230., 559. + 64. * i as f32, true);
        snap(&format!("theme-{i}"))?;
        assert_eq!(theme.get_saved(), i);
        let p = theme.get_paint();
        for player in [false, true] {
            let art = theme.invoke_illustration(player, p.panel, p.accent);
            assert_eq!(art.size().width, 412);
        }
        // Critical label, button and selection combinations must stay
        // readable when adjusting a palette.
        fn luminance(c: slint::Color) -> f64 {
            let linear = |v: u8| {
                let v = f64::from(v) / 255.;
                if v <= 0.04045 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            };
            linear(c.red()) * 0.2126 + linear(c.green()) * 0.7152 + linear(c.blue()) * 0.0722
        }
        for (fg, bg) in [
            (p.muted, p.selected),
            (p.accent, p.selected),
            (p.dim, p.panel),
            (p.on_accent, p.down),
            (p.on_secondary, p.accent),
            (p.text, p.pressed),
            (p.heading, p.canvas),
        ] {
            let (a, b) = (luminance(fg), luminance(bg));
            assert!(
                (a.max(b) + 0.05) / (a.min(b) + 0.05) >= 4.5,
                "theme {i} lost contrast for {fg:?} on {bg:?}"
            );
        }
        assert!(!theme.get_opened());
        assert!(!theme.get_temporary());
        assert_eq!(w.get_work().revision, before);
        assert!(!w.get_dirty());
    }
    assert_eq!(std::fs::read_to_string(&pref)?.trim(), "mono");
    mouse(93., 193., true);
    wait_desk(|v| v.section == "research" && v.tabs.row_count() == 4);
    for tab in ["traces", "repairs", "blind", "plans"] {
        w.invoke_desk_click("sub".into(), tab.into());
        assert!(w.get_work().tabs.iter().any(|t| t.active && t.key == tab));
        snap(&format!("research-{tab}"))?;
    }
    w.invoke_desk_click("page".into(), "production".into());
    wait_desk(|v| v.section == "production" && v.tabs.row_count() == 4);
    snap("desk-production")?;
    for tab in ["assets", "maps", "team", "quality"] {
        w.invoke_desk_click("sub".into(), tab.into());
        assert!(
            w.get_work()
                .tabs
                .iter()
                .any(|item| item.active && item.key == tab)
        );
    }
    w.invoke_desk_click("page".into(), "home".into());
    w.invoke_desk_click("do".into(), "refresh".into());
    for _ in 0..100 {
        slint::platform::update_timers_and_animations();
        if w.get_feedback().starts_with("已刷新当前页面") {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    assert!(
        w.get_feedback().starts_with("已刷新当前页面"),
        "{}",
        w.get_feedback()
    );
    snap("workbench")?;
    w.invoke_desk_click("page".into(), "play".into());
    wait_desk(|v| {
        v.section == "play" && v.rows.row_count() > 0 && v.rows.row_data(0).unwrap().active
    });
    assert_eq!(
        w.get_work().rows.row_data(0).unwrap().key,
        "sample/breakwater.map"
    );
    assert_eq!(
        w.get_work().actions.row_data(0).unwrap().key,
        "map/sample/breakwater.map"
    );
    act("play", "");
    assert_eq!(w.get_dialog_title(), "选择地图，直接试玩");
    let selected = w.get_options().row_data(0).unwrap();
    assert_eq!(selected.key, "sample/breakwater.map");
    assert!(selected.sub.starts_with("推荐"));
    act("search", "Alpine");
    assert_eq!(w.get_options().row_count(), 1);
    assert_eq!(w.get_options().row_data(0).unwrap().key, "game/Alpine.map");
    act("cancel", "");
    mouse(93., 337., true);
    wait_desk(|v| v.section == "tests" && v.rows.row_count() == 5);
    snap("workbench-tests")?;
    // Changing section while a request is active must invalidate its details.
    w.invoke_desk_click("page".into(), "catalog".into());
    w.invoke_desk_click("page".into(), "handoff".into());
    wait_desk(|v| v.section == "handoff" && !v.searching);
    w.invoke_desk_click("page".into(), "catalog".into());
    wait_desk(|v| v.section == "catalog" && v.rows.row_count() > 0);
    adapter.set_size(PhysicalSize::new(1080, 680));
    snap("workbench-small")?;
    mouse(85., 136., true);
    wait_desk(|v| v.section == "home");
    adapter.set_size(PhysicalSize::new(1410, 874));
    snap("workbench-restored")?;
    mouse(480., 34., true);
    assert!(!w.get_desk());
    snap("tree")?;
    assert_eq!(w.get_tiles().row_count(), 5);
    mouse(130., 303., false);
    slint::platform::update_timers_and_animations();
    assert!(!w.get_show_tip());
    std::thread::sleep(Duration::from_millis(490));
    snap("hover")?;
    assert!(w.get_show_tip(), "Hover should reveal contextual help");
    mouse(450., 160., false);
    slint::platform::update_timers_and_animations();
    assert!(!w.get_show_tip());
    mouse(36., 171., true);
    snap("timeline")?;
    assert_eq!(w.get_tab(), 1);
    act("item", "anim");
    assert!(w.get_dirty());
    let draft = w.get_source();
    theme.invoke_apply(3);
    snap("light-draft")?;
    assert!(w.get_dirty());
    assert_eq!(w.get_source(), draft);
    assert_eq!(w.get_tab(), 1);
    act("undo", "");
    theme.invoke_apply(0);
    assert!(!w.get_dirty());
    for (i, key) in ["tree", "timeline", "hud", "rules", "code", "maps"]
        .iter()
        .enumerate()
        .skip(2)
    {
        act("tab", &i.to_string());
        snap(key)?;
    }
    act("scenarios", "");
    assert_eq!(
        w.get_dialog_title(),
        "选择自动测试场景",
        "{}",
        w.get_prompt()
    );
    assert_eq!(w.get_options().row_count(), 6);
    assert_eq!(w.get_options().row_data(0).unwrap().key, "*");
    snap("scenarios")?;
    act("search", "干扰");
    assert_eq!(w.get_options().row_count(), 1);
    assert_eq!(w.get_options().row_data(0).unwrap().key, "interrupt.json");
    act("cancel", "");
    adapter.set_size(PhysicalSize::new(1100, 690));
    snap("maps_small")?;
    adapter.set_size(PhysicalSize::new(1410, 874));
    act("tab", "2");
    act("resolution", "");
    act("pick", "1280 720 168 32");
    assert!(w.get_preview());
    assert_eq!((w.get_span_x(), w.get_span_y()), (1112., 688.));
    assert!(!w.get_dirty());
    act("tab", "0");
    act("newdoc", "");
    act("confirm", "alt");
    assert_eq!(w.get_doc().split_whitespace().next(), Some("alt"));
    act("undo", "");
    assert!(!w.get_dirty());
    act("item", "wait");
    assert_eq!(w.get_tiles().row_count(), 6);
    w.invoke_set_field("id".into(), "new_wait".into());
    act("commit", "");
    act("check", "");
    assert_eq!(w.get_dialog_title(), "校验通过", "{}", w.get_prompt());
    act("cancel", "");
    act("copy", "");
    assert_eq!(w.get_tiles().row_count(), 7);
    act("undo", "");
    assert_eq!(w.get_tiles().row_count(), 6);
    act("save", "");
    assert!(!w.get_dirty());
    act("export", "");
    assert_eq!(w.get_dialog_title(), "已导出玩法包");
    act("cancel", "");
    act("plugins", "");
    snap("dialog")?;
    act("cancel", "");
    adapter.set_size(PhysicalSize::new(1100, 690));
    snap("small")?;
    w.hide()?;
    Ok(())
}

#[test]
fn gameplay_studio_trial_detail_names_the_first_failed_operation() {
    let mut r = json!({"preview":{"report":{"reason":""}},
        "actions":[{"passed":false,"action":{"frame":10,"op":"cast","actor":"pilot","name":"Foo"},"actual":false,"reason":"charges"}],
        "assertions":[{"passed":false,"assertion":{"frame":12,"metric":"component","actor":"pilot","name":"Core","field":"used","op":"eq","value":1},"actual":0}]});
    assert!(trial_detail(&r).contains("charges"));
    r["actions"][0]["passed"] = json!(true);
    assert!(trial_detail(&r).contains("pilot.component.Core.used"));
    r["assertions"][0]["passed"] = json!(true);
    r["captures"] = json!([{"frame":77,"captured":false}]);
    assert!(trial_detail(&r).contains("77"));
}
