//! Production views share the existing Slint inspector. A selection is an
//! object or receipt ID, not a command, path or mutable source buffer.
use super::*;
mod actions;
mod diagnostics;
mod materials;
mod landscape;
pub(super) use landscape::Composer;
mod quality;
mod team;

fn thumb(p: &mut Page, path: &Value, caption: &str) {
    if let Some(path) = path.as_str()
        && let Ok(image) = slint::Image::load_from_path(Path::new(path))
    {
        p.ui.image = image;
        p.ui.image_title = caption.into();
        p.ui.has_image = true;
    }
}

fn pending(d: &Desk, p: &mut Page, v: &Value) {
    if v["candidate"].is_string() && v["edits"].is_array() && v["ok"] == true {
        p.fact(
            "涉及文件",
            &format!("{} 项", arr(&v["files"]).len()),
            "已检查候选内容。查看明细可核对每个文件的新旧摘要。",
        );
        p.fact(
            "计划版本",
            &abbreviated(&v["candidate"]),
            s(&v["candidate"]),
        );
        if v["base"] == d.base() {
            p.primary(
                "prod/apply",
                "检查并写入",
                "save",
                "仅写入刚才预览的改动。如项目已有验收用例，必须先全部通过。将保留撤销记录。",
            );
            p.action(
                "prod/reset",
                "放弃预览",
                "undo",
                "返回原始项目，缓存中的产物仍可复用。",
            );
        } else {
            p.body("磁盘上的工程版本已变化，请重新生成预览。");
            p.primary("prod/reset", "返回列表", "list", "放弃这份过期的计划。");
        }
    }
    if !v.is_null() {
        p.action(
            "json/production",
            "查看明细",
            "code",
            "查看配方、输入摘要、检查结果和变更清单。",
        );
    }
}

impl Desk {
    pub(super) fn production_page(&self, p: &mut Page) {
        let sub = self.production_section();
        for (key, name, tip) in [
            (
                "assets",
                "素材配方",
                "查看素材的源文件、转换规则、依赖和游戏内成品，预览增量构建。",
            ),
            (
                "maps",
                "地形与地图",
                "生成地形、替换地表、检查工程地图和实战通行。",
            ),
            (
                "quality",
                "交付验收",
                "对同一个成品包运行逻辑、输入、画面、性能和完整对局检查，核对证据或封装。",
            ),
            (
                "team",
                "AI 协作",
                "查看目标拆分、正在处理的任务、复核结论和下次会话可用的交接简报。",
            ),
        ] {
            p.tab(key, name, tip, sub);
        }
        match sub {
            "assets" => self.materials_page(p),
            "maps" if self.selected.starts_with("biome/") => self.terrain_editor(p),
            "maps" => self.terrain_page(p),
            "team" => self.team_page(p),
            _ => self.quality_page(p),
        }
    }

    pub(in super::super) fn production_section(&self) -> &str {
        match self.sub.as_str() {
            "assets" | "maps" | "team" => &self.sub,
            _ => "quality",
        }
    }

    fn diagnostic(&self, p: &mut Page, field: &str) -> bool {
        if let Some(reason) = self.data()[field]["error"].as_str() {
            p.panel(
                "检查结果",
                "CHECK",
                "暂时无法读取",
                "先查看原因，再重新检查。",
            );
            p.body(&compact(reason, 520));
            p.primary(
                "refresh",
                "重新读取",
                "refresh",
                "刷新已保存的工程和生产记录。",
            );
            if field == "materials" {
                p.action(
                    "prod/diagnose",
                    "排查丢失文件",
                    "scan",
                    "直接对照磁盘和配方，定位源文件或产物缺失。",
                );
            }
            return true;
        }
        false
    }
}

fn problem(v: &Value) -> String {
    if let Some(msg) = v["error"].as_str() {
        return compact(msg, 260);
    }
    for name in ["diagnostics", "issues"] {
        if let Some(row) = arr(&v[name]).first() {
            return compact(
                row["message"]
                    .as_str()
                    .or_else(|| row.as_str())
                    .unwrap_or("请检查源文件与配方数据。"),
                220,
            );
        }
    }
    "请查看明细中的错误与诊断。".to_string()
}
