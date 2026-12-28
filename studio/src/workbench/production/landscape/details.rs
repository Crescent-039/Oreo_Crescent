//! Detail presets only change the seven visual controls. Keep the full
//! surface object so that layer names, climate and visibility switches survive.
use super::*;
use std::sync::LazyLock;

static PRESETS: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../examples/forge/surface-details.json"
    ))
    .expect("embedded surface presets")
});

const STYLES: [(&str, &str, &str); 4] = [
    (
        "balanced",
        "自然均衡",
        "恢复七项默认值。每种痕迹按自身时长消退。",
    ),
    (
        "wetlands",
        "繁茂湿地",
        "突出岸边植被、浅滩和积水。痕迹保留 900 帧。",
    ),
    (
        "battlefield",
        "战场遗迹",
        "加深弹坑与坡面风化，痕迹整局保留。",
    ),
    (
        "subtle",
        "清淡地表",
        "减弱地表纹理与明暗，痕迹保留 300 帧。",
    ),
];

const FIELDS: [(&str, &str, &str); 7] = [
    (
        "/surface/relief",
        "地表凹凸",
        "调整材质细节的受光明暗，保留原有地形高度。",
    ),
    (
        "/surface/ecology",
        "林下与岸滩",
        "调整林下、岸边和草石的局部细节。实体树木与岩石数量不变。",
    ),
    (
        "/surface/erosion",
        "坡面风化",
        "调整陡坡与悬崖上的风化纹理。生成地图的侵蚀次数单独设置。",
    ),
    (
        "/surface/shoreDetail",
        "浅滩折射",
        "调整浅水区与水底折射细节。水面倒影单独设置。",
    ),
    (
        "/surface/weathering",
        "天气磨损",
        "调整天气引起的积水与磨损，降水强度和初始湿度单独设置。",
    ),
    (
        "/surface/craters",
        "弹坑深浅",
        "调整弹坑的视觉深度。请同时开启「弹坑与焦痕」。",
    ),
    (
        "/surface/retention",
        "痕迹保留帧数",
        "-1 整局保留，0 按各类痕迹的默认时长，1 至 216000 指定逻辑帧数。",
    ),
];

impl OptionRow {
    pub(super) fn is_detail(&self) -> bool {
        matches!(self.key, "/surface/tracks" | "/surface/scars")
            || FIELDS.iter().any(|(k, _, _)| self.key == *k)
    }
}

impl Composer {
    fn detail_value(&self, field: &str) -> i64 {
        self.draft["surface"][field]
            .as_i64()
            .unwrap_or_else(|| PRESETS["balanced"][field].as_i64().expect("detail default"))
    }

    fn detail_label(&self) -> &'static str {
        STYLES
            .iter()
            .find(|(id, _, _)| {
                FIELDS.iter().all(|(path, _, _)| {
                    let field = &path["/surface/".len()..];
                    PRESETS[*id][field] == self.detail_value(field)
                })
            })
            .map_or("自定义", |v| v.1)
    }

    pub(super) fn apply_detail_preset(&mut self, id: &str) -> Result<()> {
        ensure!(self.draft["surface"].is_object(), "请先选择地表风格。");
        let settings = PRESETS[id].as_object().context("未知的地表细节预设。")?;
        for (key, value) in settings {
            self.draft["surface"][key.as_str()] = value.clone();
        }
        Ok(())
    }

    pub(super) fn detail_options(&self) -> Vec<OptionRow> {
        FIELDS
            .into_iter()
            .map(|(key, label, tip)| {
                let field = &key["/surface/".len()..];
                OptionRow {
                    key,
                    label,
                    tip,
                    value: self.detail_value(field).to_string(),
                    limits: Some(if field == "retention" {
                        (-1, 216000)
                    } else {
                        (0, 100)
                    }),
                }
            })
            .collect()
    }

    pub(super) fn detail_presets(&self, d: &Desk, p: &mut Page) {
        p.list("地表细节与痕迹", "暂无预设", "请先选择地表风格。");
        let label = self.detail_label();
        for (id, title, desc) in STYLES {
            p.row(
                d,
                &format!("land/preset/{id}"),
                title,
                desc,
                if title == label { "已选" } else { "套用" },
                "layers",
                "只更新下方七项数值，保留天气、DDS 和车辆轨迹、弹坑与焦痕开关。",
            );
        }
    }

    pub(super) fn detail_summary(&self, p: &mut Page) {
        if !self.draft["surface"].is_object() {
            return;
        }
        if !self.details {
            p.fact_action(
                "land/details",
                "地表细节",
                self.detail_label(),
                "点击套用预设或逐项调整。",
            );
            return;
        }
        p.fact(
            "细节预设",
            self.detail_label(),
            "调整数值后自动识别匹配的预设。",
        );
        let s = &self.draft["surface"];
        let lifetime = if s["tracks"] == false && s["scars"] == false {
            "痕迹已关闭".to_owned()
        } else {
            match self.detail_value("retention") {
                -1 => "整局".to_owned(),
                0 => "分类默认".to_owned(),
                n => format!("{n} 帧"),
            }
        };
        p.fact("痕迹保留", &lifetime, "保留时间只对开启的痕迹生效。");
    }
}
