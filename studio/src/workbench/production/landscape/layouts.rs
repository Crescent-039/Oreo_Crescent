//! Each layout keeps its own draft. A pending project edit belongs to one draft.
use super::*;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Layout {
    #[default]
    Free,
    Valley,
    Frontier,
    Mistwater,
}

impl Composer {
    pub(super) fn switch_layout(d: &mut Desk) -> Result<()> {
        let layout = if d.composer.authored() {
            Layout::Free
        } else {
            Layout::Valley
        };
        Self::switch_to(d, layout)
    }

    pub(super) fn switch_to(d: &mut Desk, layout: Layout) -> Result<()> {
        ensure!(!d.composer.existing(), "已有地图仅支持更换地表。");
        ensure!(d.composer.base == d.base(), "项目已变化，请重新载入地图。");
        if d.composer.layout == layout {
            return Ok(());
        }
        let mut next = if let Some(draft) = d.composer.shelved.remove(&layout) {
            draft
        } else {
            let (stem, text) = match layout {
                Layout::Free => anyhow::bail!("找不到自由布局草稿。"),
                Layout::Valley => (
                    "EmeraldValley",
                    include_str!("../../../../../examples/forge/maps/emerald.json"),
                ),
                Layout::Frontier => (
                    "DuskFrontier",
                    include_str!("../../../../../examples/forge/maps/dusk.json"),
                ),
                Layout::Mistwater => (
                    "Mistwater",
                    include_str!("../../../../../examples/forge/maps/mistwater.json"),
                ),
            };
            let draft: Value = serde_json::from_str(text)?;
            let maps = arr(&d.index()["maps"]);
            let name = (0..=maps.len())
                .map(|n| {
                    if n == 0 {
                        stem.to_owned()
                    } else {
                        format!("{stem}{n:02}")
                    }
                })
                .find(|name| {
                    !maps
                        .iter()
                        .any(|m| s(m).eq_ignore_ascii_case(&format!("{name}.map")))
                })
                .context("请指定新文件名。")?;
            Self {
                custom_trees: draft["landform"]["trees"].as_u64(),
                custom_rocks: draft["landform"]["rocks"].as_u64(),
                attempts: 1,
                draft,
                name,
                layout,
                base: d.base().into(),
                ..Self::default()
            }
        };
        let mut old = std::mem::take(&mut d.composer);
        next.shelved = std::mem::take(&mut old.shelved);
        next.shelved.insert(old.layout, old);
        d.composer = next;
        Ok(())
    }
    pub(super) fn other_examples(&self, desk: &Desk, p: &mut Page) {
        // The toolbar already offers Valley from Free, or a return to Free.
        if matches!(self.layout, Layout::Frontier | Layout::Mistwater) {
            p.row(
                desk,
                "land/valley",
                "翡翠河谷",
                "6 人  ·  300 × 300  ·  港口、支流与林地",
                "切换布局",
                "map",
                "保留当前编辑，预览六人布局。切换后仍需确认才会写入工程。",
            );
        }
        if self.layout != Layout::Frontier {
            p.row(
                desk,
                "land/dusk",
                "暮色边境",
                "4 人  ·  240 × 240  ·  田野、山口与三座桥",
                "切换布局",
                "map",
                "傍晚开局，四季循环。两岸各有一座村镇和一片高地。保留其他地图的未写入调整。",
            );
        }
        if self.layout != Layout::Mistwater {
            p.row(
                desk,
                "land/mist",
                "雾岭水乡",
                "6 人  ·  300 × 300  ·  山口、村镇与瀑布",
                "切换布局",
                "map",
                "从晨雾中的河谷出发，沿山路穿过村镇和农田。切换后保留当前草稿。",
            );
        }
    }
}
