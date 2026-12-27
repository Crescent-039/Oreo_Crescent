use super::*;

pub(super) fn abbreviated(v: &Value) -> String {
    short(s(v))
}
pub(super) fn short(v: &str) -> String {
    v.chars().take(10).collect()
}
pub(super) fn compact(v: &str, n: usize) -> String {
    if v.chars().count() <= n {
        return v.into();
    }
    v.chars().take(n).collect::<String>() + "…"
}
pub(super) fn or<'a>(v: &'a Value, fallback: &'a str) -> &'a str {
    v.as_str().filter(|x| !x.is_empty()).unwrap_or(fallback)
}
pub(super) fn int(v: &Value) -> u64 {
    v.as_u64().unwrap_or_default()
}
pub(super) fn active(j: &Value) -> bool {
    matches!(
        s(&j["state"]),
        "working" | "waiting" | "queued" | "cancelling"
    )
}
pub(super) fn time_since(v: &Value) -> String {
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64;
    let secs = ms.saturating_sub(int(v)) / 1000;
    match secs {
        0..=59 => "刚刚".into(),
        60..=3599 => format!("{} 分钟前", secs / 60),
        3600..=86399 => format!("{} 小时前", secs / 3600),
        _ => format!("{} 天前", secs / 86400),
    }
}
pub(super) fn size(bytes: u64) -> String {
    if bytes >= 1 << 20 {
        format!("{:.2} MiB", bytes as f64 / 1048576.)
    } else if bytes >= 1024 {
        format!("{:.1} KiB", bytes as f64 / 1024.)
    } else {
        format!("{bytes} B")
    }
}
pub(super) fn status(j: &Value) -> &'static str {
    match s(&j["state"]) {
        "passed" => "通过",
        "working" => "运行中",
        "waiting" => "排队中",
        "cancelled" => "已取消",
        "cancelling" => "正在取消",
        "failed" => "失败",
        "interrupted" => "中断",
        "corrupt" => "记录受损",
        "queued" => "已提交",
        _ => "未运行",
    }
}
pub(super) fn method_label(id: &str) -> &str {
    match id {
        "project.check" => "项目校验",
        "project.verify" => "候选验证",
        "test.suite" => "逻辑回归",
        "test.parity" => "模拟与实机对照",
        "pack.build" => "构建成品包",
        "pack.verify" => "包完整性",
        "pack.inputs" => "成品包操作",
        "quality.run" => "交付验收",
        "provenance.capture" => "成品画面追踪",
        "repair.check" => "复现与修复检查",
        "blind.run" => "盲测试玩",
        "blind.control" => "已知路线对照",
        "blind.replay" => "逐步回放",
        "map.playability" => "地图实战",
        "pack.play" => "成品包实机检查",
        "acceptance.run" => "玩家操作",
        "acceptance.suite" => "玩家验收",
        "trial.run" => "场景实测",
        "trial.suite" => "实机场景",
        "sim.test" => "单项模拟",
        "sim.open" => "创建战场",
        "sim.step" => "推进模拟",
        "player.open" => "建立玩家视角",
        "player.step" => "执行指令",
        "project.index" => "读取项目",
        "" => "待处理",
        v => v,
    }
}
pub(super) fn job_name(j: &Value) -> &str {
    or(&j["label"], method_label(s(&j["method"])))
}
pub(super) fn label_id(id: &str) -> &str {
    match id {
        "widget" => "界面控件",
        "tag" => "标签",
        "ability" => "技能",
        "behavior" => "行为树",
        "behaviorNode" => "行为节点",
        "timeline" => "时间轴",
        "event" => "事件",
        "command" => "指令",
        "flow" => "战役",
        "map" => "地图",
        "asset" => "素材",
        "weapon" => "武器",
        "unit" => "单位",
        "warhead" => "弹头",
        "item" => "升级与装备",
        "stage" => "关卡",
        "difficulty" => "难度",
        "hotkey" => "快捷键",
        "scenario" => "测试场景",
        "acceptance" => "玩家验收",
        "plugin" => "插件",
        "role" => "插件文件",
        "effect" => "效果",
        "attribute" => "属性",
        "projectile" => "抛射体",
        "action" => "动作",
        v => v,
    }
}
pub(super) fn grade(row: &Value) -> String {
    if row["ok"] == false {
        "未通过".into()
    } else if row["total"].as_u64().is_some_and(|v| v > 0) {
        format!("{} / {}", int(&row["passed"]), row["total"])
    } else if row["ok"] == true {
        "通过".into()
    } else {
        "未运行".into()
    }
}

#[derive(Default)]
pub(super) struct Page {
    pub ui: WorkView,
    buttons: Vec<Item>,
    actions: Vec<Item>,
    tabs: Vec<Item>,
    facts: Vec<Item>,
    pub rows: Vec<WorkRow>,
}
impl Page {
    pub fn heading(&mut self, name: &str, tag: &str, caption: &str) {
        self.ui.heading = name.into();
        self.ui.caption = tag.into();
        self.ui.intro = caption.into();
    }
    pub fn list(&mut self, title: &str, empty: &str, help: &str) {
        self.ui.list_title = title.into();
        self.ui.empty = empty.into();
        self.ui.hint = help.into();
    }
    pub fn panel(&mut self, name: &str, id: &str, label: &str, sub: &str) {
        self.ui.side_title = name.into();
        self.ui.label = id.into();
        self.ui.side_heading = label.into();
        self.ui.side_sub = sub.into();
    }
    pub fn body(&mut self, detail: &str) {
        self.ui.body = detail.into();
    }
    pub fn fact(&mut self, label: &str, value: &str, tip: &str) {
        self.fact_action("", label, value, tip);
    }
    pub fn fact_action(&mut self, k: &str, title: &str, value: &str, tip: &str) {
        self.facts.push(Item {
            sub: value.into(),
            ..item(k, title, "", tip)
        });
    }
    pub fn primary(&mut self, k: &str, title: &str, glyph: &str, tip: &str) {
        self.actions.push(Item {
            active: true,
            ..item(k, title, glyph, tip)
        });
    }
    pub fn action(&mut self, k: &str, title: &str, glyph: &str, tip: &str) {
        self.actions.push(item(k, title, glyph, tip));
    }
    pub fn button(&mut self, k: &str, title: &str, glyph: &str, tip: &str, active: bool) {
        self.buttons.push(Item {
            active,
            ..item(k, title, glyph, tip)
        });
    }
    pub fn tab(&mut self, k: &str, label: &str, tip: &str, choice: &str) {
        self.tabs.push(Item {
            active: choice == k,
            ..item(k, label, "", tip)
        });
    }
    pub fn row(
        &mut self,
        d: &Desk,
        k: &str,
        title: &str,
        detail: &str,
        tag: &str,
        glyph: &str,
        tip: &str,
    ) {
        self.rows.push(WorkRow {
            key: k.into(),
            title: title.into(),
            detail: detail.into(),
            tag: tag.into(),
            glyph: glyph.into(),
            tip: if tip.is_empty() {
                title.into()
            } else {
                tip.into()
            },
            active: d.selected == k,
            progress: -1,
        });
    }
    pub fn for_player(mut self) -> WorkView {
        self.ui.section = "player".into();
        self.buttons
            .retain(|b| b.key.starts_with("flow/") || b.key == "section/play");
        self.actions.retain(|b| {
            b.key.starts_with("flow/") || b.key.starts_with("slot/") || b.key == "refresh"
        });
        self.finish()
    }
    pub fn finish(mut self) -> WorkView {
        self.ui.actions = model(self.actions);
        self.ui.buttons = model(self.buttons);
        self.ui.facts = model(self.facts);
        self.ui.tabs = model(self.tabs);
        self.ui.rows = model(self.rows);
        self.ui
    }
}

impl Desk {
    pub(super) fn busy(&self) -> bool {
        int(&self.overview["jobs"]["active"]) > 0 || self.flow()["running"] == true
    }
    pub(super) fn page_view(&self, project: &Value) -> Page {
        let mut p = Page::default();
        let mut choices = vec![];
        for (k, title, g, tip) in [
            (
                "home",
                "项目总览",
                "grid",
                "查看项目版本、已运行的验收、最近任务和下一步操作。",
            ),
            (
                "research",
                "研发验证",
                "search",
                "按要求检查进度，追到游戏使用的资源，查看修复队列与首次玩家的回放。",
            ),
            (
                "jobs",
                "后台任务",
                "list",
                "查看本地工作进度、失败项、实机截图，取消任务或使用原参数重试。",
            ),
            (
                "play",
                "试玩与战役",
                "play",
                "从关卡、难度和装备进入实际对局，或通过 F5 选图单独试玩。",
            ),
            (
                "tests",
                "测试中心",
                "check",
                "将脚本逻辑检查与鼠标、按键和状态变化分别验证。",
            ),
            (
                "catalog",
                "内容索引",
                "link",
                "按技能、按键、单位或控件的稳定 ID 查询字段、依赖和关联用例。",
            ),
            (
                "diff",
                "版本对比",
                "swap",
                "选择两个本地成品包，比较文件、规则、外观和联机输入。也可查看修改记录。",
            ),
            (
                "builds",
                "构建产物",
                "cube",
                "按已保存版本制作独立的 .oreopak，校验内容、试玩编译结果或解包。",
            ),
            (
                "handoff",
                "开发记录",
                "file",
                "查看 AI 与开发者的交接记录，留下结论和下一步行动。",
            ),
            (
                "production",
                "制作与验收",
                "layers",
                "预览素材和地图变更、实测交付版本、核对协作进展和交接简报。",
            ),
        ] {
            let mut it = item(k, title, g, tip);
            it.active = k == self.page;
            if k == "jobs" && int(&self.overview["jobs"]["active"]) > 0 {
                it.sub = int(&self.overview["jobs"]["active"]).to_string().into();
            }
            choices.push(it);
        }
        p.ui.nav = model(choices);
        p.ui.section = self.page.as_str().into();
        p.ui.revision = if self.base().is_empty() {
            "—".into()
        } else {
            short(self.base()).into()
        };
        match self.page.as_str() {
            "jobs" => self.task_page(&mut p),
            "tests" => self.tests_page(&mut p),
            "play" => self.play_page(&mut p),
            "catalog" => self.catalog_page(&mut p),
            "builds" | "diff" => self.builds_page(&mut p),
            "handoff" => self.notes_page(&mut p),
            "production" => self.production_page(&mut p),
            "research" => self.research_page(&mut p),
            _ => self.home_page(&mut p, project),
        }
        let source = match self.page.as_str() {
            "jobs" => "jobs",
            "catalog" => "content",
            "research" => "lab",
            "play" => "flow",
            "builds" | "diff" => "packs",
            "handoff" => "notes",
            _ => "",
        };
        if self.page == "play" && self.flow()["error"].is_string() {
            return p;
        }
        if let Some(err) = self.overview[source]["error"].as_str().or_else(|| {
            self.overview["indexError"].as_str().filter(|_| {
                matches!(self.page.as_str(), "home" | "tests" | "catalog")
                    || (self.page == "research" && self.overview["lab"].is_null())
            })
        }) {
            p.actions.clear();
            p.facts.clear();
            p.panel(
                "需要处理",
                "CHECK",
                "无法读取此部分",
                "其他工作区仍可使用。",
            );
            p.body(&compact(err, 600));
            p.primary(
                "refresh",
                "重新读取",
                "refresh",
                "在修复文件后重新加载此部分。",
            );
            p.action("editor", "检查源码", "code", "返回编辑器定位插件和源码。");
        }
        p
    }
}
