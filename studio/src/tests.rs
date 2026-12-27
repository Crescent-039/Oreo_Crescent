use super::*;
use slint::platform::{
    Platform, PointerEventButton, WindowAdapter, WindowEvent,
    software_renderer::{MinimalSoftwareWindow, RepaintBufferType},
};
use slint::{LogicalPosition, Model, PhysicalSize};

#[path = "../../src/bin/gameplay_studio/project.rs"]
mod project;

struct Headless(Rc<MinimalSoftwareWindow>);
impl Platform for Headless {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(self.0.clone())
    }
}

#[test]
fn desktop_editor() -> Result<()> {
    let adapter = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Headless(adapter.clone()))).unwrap();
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
    adapter.set_size(PhysicalSize::new(1410, 874));
    w.show()?;
    let snap = |name: &str| -> Result<()> {
        slint::platform::update_timers_and_animations();
        let image = w.window().take_snapshot()?;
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
    };
    let mouse = |x: f32, y: f32, click: bool| {
        let position = LogicalPosition::new(x, y);
        let button = PointerEventButton::Left;
        w.window()
            .dispatch_event(WindowEvent::PointerMoved { position });
        if click {
            w.window()
                .dispatch_event(WindowEvent::PointerPressed { position, button });
            w.window()
                .dispatch_event(WindowEvent::PointerReleased { position, button });
        }
    };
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
