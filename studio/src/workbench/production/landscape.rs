//! The desktop and agent use the same recipe, static checks, proposal hash
//! and project transaction. Never send a hand-edited INI to the backend.
use super::*;
mod details;
mod layouts;
use layouts::Layout;

const BIOMES: [(&str, &str, &str); 5] = [
    ("meadow", "草甸河谷", "黄绿草层、林地和裸露泥土"),
    ("tundra", "积雪苔原", "冷灰岩层、残雪和山坡露岩"),
    ("coast", "浅滩海岸", "浅色沙岸与潮湿的河口草地"),
    ("badlands", "风蚀荒原", "干燥黄土与红褐色碎石"),
    ("volcanic", "熔岩山地", "冷却玄武岩和不规则的熔岩裂隙"),
];
const WEATHER: [(&str, &str); 7] = [
    ("clear", "晴朗"),
    ("rain", "渐雨"),
    ("snow", "积雪"),
    ("seasons", "四季循环"),
    ("storm", "暴风雨"),
    ("blizzard", "暴风雪"),
    ("sandstorm", "沙尘暴"),
];

const SHAPES: [(&str, &str); 7] = [
    ("rolling", "丘陵"),
    ("ridges", "山脊"),
    ("mesas", "台地"),
    ("dunes", "沙丘"),
    ("caldera", "火山口"),
    ("fjord", "峡湾"),
    ("lagoon", "潟湖"),
];
const ROCKS: [(&str, &str); 5] = [
    ("", "随地表"),
    ("granite", "花岗岩"),
    ("sandstone", "砂岩"),
    ("glacier", "冰川"),
    ("basalt", "玄武岩"),
];

fn option_index(items: &[(&str, &str)], v: &Value) -> usize {
    items.iter().position(|item| item.0 == s(v)).unwrap_or(0)
}

#[derive(Default)]
pub(in super::super) struct Composer {
    draft: Value,
    name: String,
    map: String,
    expected: String,
    base: String,
    attempts: u64,
    params: bool,
    details: bool,
    editing: String,
    custom_trees: Option<u64>,
    custom_rocks: Option<u64>,
    paused_surface: Option<Value>,
    paused_river: Option<Value>,
    layout: Layout,
    shelved: std::collections::BTreeMap<Layout, Composer>,
    paused_snow_line: Option<Value>,
}

struct OptionRow {
    key: &'static str,
    label: &'static str,
    tip: &'static str,
    value: String,
    limits: Option<(i64, i64)>,
}

impl OptionRow {
    fn range(&self) -> Option<String> {
        self.limits.map(|(lo, hi)| format!("{lo} 至 {hi}"))
    }
}

impl Composer {
    fn authored(&self) -> bool {
        !self.existing() && self.draft["starts"].is_array()
    }

    fn create(d: &Desk, existing: bool) -> Result<Self> {
        ensure!(!d.base().is_empty(), "等待项目索引完成后再试。");
        let mut draft: Value = serde_json::from_str(include_str!(
            "../../../../examples/forge/maps/watershed.json"
        ))?;
        draft["surface"]["weather"] = json!("clear");
        let mut c = Self {
            attempts: 3,
            draft,
            base: d.base().into(),
            ..Self::default()
        };
        if existing {
            ensure!(d.info["base"] == d.base(), "地图已变化，请重新选择。");
            c.map = s(&d.info["map"]).into();
            c.expected = s(&d.info["sha256"]).into();
            c.name = c
                .map
                .strip_prefix("project/")
                .and_then(|v| v.strip_suffix(".map"))
                .context("需要工程根目录的 .map 地图。")?
                .to_owned();
            ensure!(
                !c.name.contains('/') && !c.expected.is_empty(),
                "只支持 Maps 根目录中的地图。"
            );
            let active = d.info["surface"].is_object();
            if active {
                c.draft["surface"] = d.info["surface"].clone();
            } else if d.info["pausedSurface"].is_object() {
                c.draft["surface"] = d.info["pausedSurface"].clone();
            }
            c.draft["seed"] = json!(int(&c.draft["surface"]["seed"]));
            if !active {
                c.choose("off")?;
            }
        } else {
            let maps = arr(&d.index()["maps"]);
            c.name = (1..=maps.len() + 1)
                .map(|n| format!("Watershed{n:02}"))
                .find(|k| {
                    !maps
                        .iter()
                        .any(|m| s(m).eq_ignore_ascii_case(&format!("{k}.map")))
                })
                .context("请手动指定新文件名。")?;
        }
        Ok(c)
    }
    fn existing(&self) -> bool {
        !self.map.is_empty()
    }
    fn style(&self) -> &str {
        s(&self.draft["surface"]["biome"])
    }
    fn weather(&self) -> &str {
        s(&self.draft["surface"]["weather"])
    }
    fn key(&self) -> String {
        format!("biome/{}", self.style())
    }
    fn request(&self, base: &str) -> Result<Value> {
        ensure!(self.base == base, "项目已变化，请返回列表重新选择。");
        if self.existing() {
            return Ok(
                json!({"base":base,"map":self.map,"expected":self.expected,"surface":self.draft["surface"]}),
            );
        }
        let mut spec = self.draft.clone();
        if !self.authored() {
            spec["name"] = json!(self.name);
        }
        spec["constraints"]["minRoutes"] =
            json!(if int(&spec["landform"]["river"]["bridges"]) == 1 {
                1
            } else {
                2
            });
        Ok(json!({"base":base,"name":self.name,"spec":spec,"attempts":self.attempts}))
    }
    fn choose(&mut self, key: &str) -> Result<()> {
        if key == "off" {
            ensure!(self.existing(), "请选择已有地图。");
            if self.draft["surface"].is_object() {
                self.paused_surface = Some(self.draft["surface"].take());
            }
            return Ok(());
        }
        ensure!(BIOMES.iter().any(|(id, _, _)| key == *id), "未知风格。");
        if self.draft["surface"].is_null() {
            let mut surface = self
                .paused_surface
                .take()
                .unwrap_or_else(|| json!({"weather":"clear","gravel":22}));
            surface["seed"] = self.draft["seed"].clone();
            self.draft["surface"] = surface;
        }
        self.draft["surface"]["biome"] = json!(key);
        if !self.existing() {
            // Districts and massifs rely on temperate tiles even under snow.
            let snow_tiles = key == "tundra"
                && arr(&self.draft["districts"]).is_empty()
                && !arr(&self.draft["terrain"])
                    .iter()
                    .any(|t| t["kind"] == "massif");
            self.draft["theater"] = json!(if snow_tiles { "SNOW" } else { "TEMPERATE" });
            // A second click previews this style again. Never revert
            // explicitly edited densities or snow coverage on that click.
            self.draft["landform"]["rocks"] = json!(if snow_tiles {
                0
            } else {
                self.custom_rocks.unwrap_or(48)
            });
            self.draft["landform"]["trees"] = json!(self.custom_trees.unwrap_or(match key {
                "volcanic" => 0,
                "badlands" => 32,
                "tundra" => 112,
                _ => 240,
            }));
        }
        Ok(())
    }
    fn rows(&self) -> Vec<OptionRow> {
        let spec = &self.draft;
        let mut rows = vec![];
        let mut add = |key, label, value: String, tip, limits| {
            rows.push(OptionRow {
                key,
                label,
                tip,
                value,
                limits,
            })
        };
        if !self.existing() {
            add(
                "name",
                "文件名",
                self.name.clone(),
                "输入不带扩展名的新文件名，工坊会检查重名。",
                None,
            );
            add(
                "shape",
                "地貌轮廓",
                SHAPES[option_index(&SHAPES, &spec["landform"]["shape"])]
                    .1
                    .into(),
                "切换丘陵、山脊、台地、沙丘、火山口、峡湾和潟湖。桥梁设为 0 时潟湖保留湖盆。",
                None,
            );
            add(
                "attempts",
                "候选数",
                self.attempts.to_string(),
                "先测试指定种子，再比较后续种子。设为 1 即固定种子。",
                Some((1, 8)),
            );
            add(
                "/players",
                "玩家数",
                spec["players"].to_string(),
                "等距安排出生区，有河道时交替安排在两岸。",
                Some((2, 8)),
            );
            let side = if spec["landform"]["river"].is_object() {
                96
            } else {
                64
            };
            add(
                "/size/0",
                "地图宽度",
                spec["size"][0].to_string(),
                "地图内部宽度。较大的地图更容易放下多个高台。",
                Some((
                    side,
                    i64::from(vera20k_core::map::rmg::MapGeometry::MAX_INTERIOR),
                )),
            );
            add(
                "/size/1",
                "地图高度",
                spec["size"][1].to_string(),
                "地图内部高度，以游戏格为单位。",
                Some((
                    side,
                    i64::from(vera20k_core::map::rmg::MapGeometry::MAX_INTERIOR),
                )),
            );
        }
        add(
            "/seed",
            "起始种子",
            spec["seed"].to_string(),
            "同一套数据、配方和种子可以重建同一地图。",
            Some((0, 65535)),
        );
        if !self.existing() {
            for (k, label, min, max, tip) in [
                (
                    "/landform/height",
                    "地貌高度",
                    0,
                    8,
                    "最高自然起伏。设为 0 保留平原和独立高台。",
                ),
                (
                    "/landform/wavelength",
                    "地貌尺度",
                    12,
                    80,
                    "数值越大，山脊越宽，开阔地越多。",
                ),
                (
                    "/landform/erosion",
                    "侵蚀次数",
                    0,
                    24,
                    "让水流沿坡带走泥沙，堆积在低处。",
                ),
                (
                    "/landform/cliffs",
                    "悬崖高台",
                    0,
                    8,
                    "每处高台保留两条相对的坡道。",
                ),
                (
                    "/landform/baseRadius",
                    "基地半径",
                    8,
                    16,
                    "保护基地周围的平地，按格计。",
                ),
                (
                    "/landform/trees",
                    "实体树木上限",
                    0,
                    512,
                    "会影响游戏通行。程序化林地由地表的森林覆盖控制。",
                ),
                (
                    "/landform/spacing",
                    "布景间距",
                    1,
                    8,
                    "树木和岩石间的最小格距。",
                ),
            ] {
                add(
                    k,
                    label,
                    spec.pointer(k).unwrap_or(&Value::Null).to_string(),
                    tip,
                    Some((min, max)),
                );
            }
            if spec["theater"] == "TEMPERATE" {
                add(
                    "/landform/rocks",
                    "岩石上限",
                    spec["landform"]["rocks"].to_string(),
                    "温带地图中的实体岩石，与材质碎石分开控制。",
                    Some((0, 256)),
                );
            }
            let river = &spec["landform"]["river"];
            add(
                "bridges",
                "跨河桥梁",
                int(&river["bridges"]).to_string(),
                "设为 0 不生成河道。每座桥都使用真实可通行的桥面。",
                Some((0, 3)),
            );
            if river.is_object() {
                add(
                    "/landform/river/width",
                    "河道宽度",
                    river["width"].to_string(),
                    "河道目标宽度，桥头附近自动拉直。",
                    Some((5, 16)),
                );
                add(
                    "/landform/river/bend",
                    "河流弯幅",
                    river["bend"].to_string(),
                    "控制中心线最大偏移，以格为单位。",
                    Some((0, 36)),
                );
                add(
                    "/landform/river/approach",
                    "引道长度",
                    river["approach"].as_u64().unwrap_or(11).to_string(),
                    "从目标岸线延伸至陆地的铺装道路长度，单位为格。",
                    Some((6, 96)),
                );
            }
        }
        if !spec["surface"].is_null() {
            let surface = &spec["surface"];
            let custom = surface["layers"]
                .as_object()
                .is_some_and(|layers| layers.values().any(Value::is_string));
            let geology = surface["geology"].as_u64().unwrap_or_else(|| {
                if custom || surface["variation"].as_u64() == Some(0) {
                    0
                } else {
                    100
                }
            });
            add(
                "/surface/geology",
                "地貌细节",
                geology.to_string(),
                "控制岩层、坡面、崖脚碎石和近岸细节的强度。0 恢复原有地表。",
                Some((0, 100)),
            );
            if geology > 0 {
                add(
                    "rockStyle",
                    "岩壁材质",
                    ROCKS[option_index(&ROCKS, &surface["rockStyle"])].1.into(),
                    "点击依次切换自动、花岗岩、砂岩、冰川和玄武岩。",
                    None,
                );
                if self.style() == "volcanic" {
                    add(
                        "/surface/lavaFlow",
                        "熔岩溢流",
                        surface["lavaFlow"].as_u64().unwrap_or(100).to_string(),
                        "控制崖壁和盆地里的流动熔岩。0 只保留静态地裂。",
                        Some((0, 100)),
                    );
                }
                let line = surface["snowLine"].as_u64();
                add(
                    "snowLine",
                    "高山积雪",
                    if line.is_some() { "开" } else { "关" }.into(),
                    "沿山脊增加随高度变化的积雪。启用后可调整雪线高度。",
                    None,
                );
                if let Some(z) = line {
                    add(
                        "/surface/snowLine",
                        "雪线高度",
                        z.to_string(),
                        "以地图的高度等级计。向阳面和沟谷会产生局部变化。",
                        Some((0, 14)),
                    );
                }
            }
            let w = WEATHER
                .iter()
                .find(|(id, _)| *id == self.weather())
                .map_or("晴朗", |v| v.1);
            add(
                "weather",
                "天气",
                w.into(),
                "依次切换晴朗、降雨、积雪、四季、暴风雨、暴风雪与沙尘暴。极端天气会增强树木摆动。",
                None,
            );
            for (k, label, min, max, default, tip) in [
                (
                    "/surface/period",
                    "天气周期",
                    240,
                    216000,
                    5400,
                    "雨雪达到峰值或完成一轮四季需要的模拟帧数。",
                ),
                (
                    "/surface/strength",
                    "混合强度",
                    0,
                    100,
                    100,
                    "程序地表所占百分比。0 使用地图原画。",
                ),
                (
                    "/surface/scale",
                    "纹理尺寸",
                    20,
                    400,
                    100,
                    "百分比。50 表示草叶和石粒缩到原来的一半。",
                ),
                (
                    "/surface/variation",
                    "随机变化",
                    0,
                    100,
                    65,
                    "控制各材质边缘扰动和远距离色块变化。",
                ),
                (
                    "/surface/gravel",
                    "碎石密度",
                    0,
                    100,
                    30,
                    "地表细小石粒的相对密度，不影响通行。",
                ),
                (
                    "/surface/moisture",
                    "初始湿度",
                    0,
                    100,
                    35,
                    "湿润土壤会变暗，雨季在洼地积水。",
                ),
                (
                    "/surface/snow",
                    "积雪覆盖",
                    0,
                    100,
                    if self.style() == "tundra" { 74 } else { 0 },
                    "起始积雪量，地形坡度会影响局部覆盖。",
                ),
                (
                    "/surface/seasonOffset",
                    "起始季节",
                    0,
                    3,
                    0,
                    "0 夏、1 秋、2 冬、3 春。配合四季循环设置起始季节。",
                ),
                (
                    "/surface/forest",
                    "林地比例",
                    0,
                    100,
                    0,
                    "可生长区域中林地的目标百分比。树木只参与绘制，启动区自动留空。",
                ),
                (
                    "/surface/understory",
                    "草灌密度",
                    0,
                    100,
                    0,
                    "控制灌木、草丛、花朵与岸边芦苇的数量，拉远镜头后简化细节。",
                ),
                (
                    "/surface/wind",
                    "常态风力",
                    0,
                    100,
                    0,
                    "持续风力会带动枝梢、波纹和云层。",
                ),
                (
                    "/surface/gusts",
                    "阵风峰值",
                    0,
                    100,
                    0,
                    "阵风沿林带移动。暴风雨和暴风雪会自动增强风力。",
                ),
                (
                    "/surface/precipitation",
                    "雨雪强度",
                    0,
                    100,
                    0,
                    "季节性降水及渐雨、积雪时的可见雨丝和雪花，极端天气下自动增强。",
                ),
                (
                    "/surface/clouds",
                    "云影浓度",
                    0,
                    100,
                    0,
                    "控制随风移动的云影。0 为关闭，极端天气保留云层。",
                ),
                (
                    "/surface/dayCycle",
                    "昼夜周期",
                    0,
                    216000,
                    0,
                    "一昼夜需要 240 至 216000 帧。设为 0 时，光照停在起始时刻。",
                ),
                (
                    "/surface/dayOffset",
                    "起始日照",
                    0,
                    100,
                    0,
                    "0 为正午，25 为日落，50 为午夜，75 为日出。昼夜周期设为 0 时锁定在选定时刻。",
                ),
                (
                    "/surface/cropRows",
                    "田垄覆盖",
                    0,
                    100,
                    0,
                    "在长宽各至少 5 格、平坦方整的绿色 LAT 地块描画田垄。春季返青，夏季成穗，秋季留茬，冬季覆雪。0 保留草地，不影响寻路或资源。",
                ),
                (
                    "/surface/wear",
                    "道路磨损",
                    0,
                    100,
                    0,
                    "加强裸石、路肩碎砾和道路的破损，保留可通行区和标线。",
                ),
                (
                    "/surface/reflections",
                    "水面倒影",
                    0,
                    100,
                    0,
                    "0 关闭，1 至 49 为四分之一边长，50 以上为半分辨率，数值越大倒影越明显。",
                ),
                (
                    "/surface/life",
                    "水下生态",
                    0,
                    100,
                    0,
                    "增加水草、鱼群和大型水生生物掠影。",
                ),
            ] {
                let v = spec.pointer(k).and_then(Value::as_u64).unwrap_or(default);
                add(k, label, v.to_string(), tip, Some((min, max)));
            }
            add(
                "/surface/current",
                "水流方向与速度",
                spec["surface"]["current"].as_i64().unwrap_or(0).to_string(),
                "取值 -100 至 100。正数顺流，负数逆流，0 仅保留风浪。",
                Some((-100, 100)),
            );
            for (k, label, tip) in [
                (
                    "/surface/tracks",
                    "车辆轨迹",
                    "点击切换可见地面车辆的双轮痕迹。",
                ),
                (
                    "/surface/scars",
                    "弹坑与焦痕",
                    "点击切换地面爆炸和火焰留下的痕迹。弹坑深浅单独控制。",
                ),
            ] {
                add(
                    k,
                    label,
                    if spec.pointer(k) == Some(&Value::Bool(false)) {
                        "关"
                    } else {
                        "开"
                    }
                    .into(),
                    tip,
                    None,
                );
            }
        }
        if spec["surface"].is_object() {
            rows.extend(self.detail_options());
        }
        if self.authored() {
            rows.retain(|r| !matches!(r.key, "/players" | "/size/0" | "/size/1" | "bridges"));
        }
        rows
    }
    fn update(&mut self, key: &str, input: &str) -> Result<()> {
        let row = self
            .rows()
            .into_iter()
            .find(|v| v.key == key)
            .context("参数已失效。")?;
        let input = input.trim();
        if let Some((lo, hi)) = row.limits {
            let n = input
                .parse::<i64>()
                .ok()
                .filter(|n| (lo..=hi).contains(n))
                .with_context(|| format!("{}需要 {lo} 到 {hi} 的整数。", row.label))?;
            if let Some(field) = key.strip_prefix("/surface/") {
                ensure!(
                    field != "dayCycle" || n == 0 || n >= 240,
                    "昼夜周期至少 240 帧，设为 0 可关闭。"
                );
                self.draft["surface"][field] = json!(n);
                return Ok(());
            }
            let n = u64::try_from(n).context("地图参数不能为负数。")?;
            match key {
                "attempts" => self.attempts = n,
                "/landform/trees" => {
                    self.custom_trees = Some(n);
                    self.draft["landform"]["trees"] = json!(n);
                }
                "/landform/rocks" => {
                    self.custom_rocks = Some(n);
                    self.draft["landform"]["rocks"] = json!(n);
                }
                "bridges" => {
                    ensure!(
                        n == 0
                            || self.draft["size"]
                                .as_array()
                                .is_some_and(|v| v.iter().all(|side| int(side) >= 96)),
                        "生成河道需要地图宽高都达到 96 格。"
                    );
                    let river = &mut self.draft["landform"]["river"];
                    if n == 0 {
                        if river.is_object() {
                            self.paused_river = Some(river.take());
                        }
                    } else {
                        if river.is_null() {
                            *river = self
                                .paused_river
                                .take()
                                .unwrap_or_else(|| json!({"width":9,"bend":9}));
                        }
                        river["bridges"] = json!(n);
                    }
                }
                "/seed" => {
                    self.draft["seed"] = json!(n);
                    if self.existing() && self.draft["surface"].is_object() {
                        self.draft["surface"]["seed"] = json!(n);
                    }
                }
                _ => {
                    let (parent, k) = key.rsplit_once('/').context("参数错误。")?;
                    if let Some(v) = self.draft.pointer_mut(key) {
                        *v = json!(n);
                    } else {
                        self.draft.pointer_mut(parent).context("参数不可用。")?[k] = json!(n);
                    }
                }
            }
        } else if key == "name" {
            ensure!(
                !input.is_empty()
                    && input.len() <= 56
                    && !input.contains(['/', '\\', ':', '.'])
                    && !input.chars().any(char::is_control),
                "请输入有效文件名，不带扩展名。"
            );
            self.name = input.to_owned();
        } else if key == "shape" {
            let next = (option_index(&SHAPES, &self.draft["landform"]["shape"]) + 1) % SHAPES.len();
            self.draft["landform"]["shape"] = json!(SHAPES[next].0);
        } else if key == "rockStyle" {
            let surface = &mut self.draft["surface"];
            let next = (option_index(&ROCKS, &surface["rockStyle"]) + 1) % ROCKS.len();
            if next == 0 {
                surface
                    .as_object_mut()
                    .context("请选择地表。")?
                    .remove("rockStyle");
            } else {
                surface["rockStyle"] = json!(ROCKS[next].0);
            }
        } else if key == "snowLine" {
            let surface = self.draft["surface"]
                .as_object_mut()
                .context("请选择地表。")?;
            if let Some(value) = surface.remove("snowLine") {
                self.paused_snow_line = Some(value);
            } else {
                surface.insert(
                    "snowLine".into(),
                    self.paused_snow_line.take().unwrap_or_else(|| json!(4)),
                );
            }
        } else if key == "weather" {
            let ix = WEATHER
                .iter()
                .position(|v| v.0 == self.weather())
                .unwrap_or(0);
            self.draft["surface"]["weather"] = json!(WEATHER[(ix + 1) % WEATHER.len()].0);
        } else {
            self.draft["surface"][key.rsplit('/').next().context("参数错误。")?] =
                json!(row.value == "关");
        }
        Ok(())
    }
}

impl Desk {
    pub(in super::super) fn terrain_editor(&self, p: &mut Page) {
        let c = &self.composer;
        let existing = c.existing();
        p.heading(
            if existing {
                "地表换肤"
            } else if c.authored() {
                s(&c.draft["name"])
            } else {
                "生成地形"
            },
            "LANDSCAPE   /   24",
            &format!("Maps/{}.map", c.name),
        );
        if !c.details && c.draft["surface"].is_object() {
            p.button(
                "land/details",
                "地表细节",
                "layers",
                "调整坡面、日照、空气、水流、接触效果和细节预算。",
                false,
            );
        }
        p.button(
            "land/back",
            "地图列表",
            "list",
            "保留已写入的文件，放弃当前预览。",
            false,
        );
        p.button(
            "land/options",
            if c.details && c.params {
                "返回参数"
            } else if c.params || c.details {
                "地表风格"
            } else {
                "调整参数"
            },
            "range",
            "切换风格和参数，保留尚未写入的调整。",
            c.params || c.details,
        );
        if !existing {
            p.button(
                "land/layout",
                if c.authored() {
                    "自由布局"
                } else {
                    "翡翠河谷"
                },
                "map",
                "切换后可以继续调整之前的草稿。每套布局独立保留。",
                c.authored(),
            );
        }
        if c.details {
            c.detail_presets(self, p);
        } else if c.params {
            p.list("点击参数调整", "无可用参数", "请先选一种地表。");
        }
        if c.params || c.details {
            for v in c.rows().into_iter().filter(|v| !c.details || v.is_detail()) {
                let desc = if let Some(range) = v.range() {
                    format!("{range}    ·    {}", v.tip)
                } else {
                    v.tip.to_string()
                };
                p.row(
                    self,
                    &format!("land/edit/{}", v.key),
                    v.label,
                    &desc,
                    &v.value,
                    "range",
                    v.tip,
                );
            }
        } else {
            p.list(
                if existing {
                    "选择地表风格"
                } else {
                    "布局与地表风格"
                },
                "选择风格",
                "选定一种地表后生成预览。",
            );
            if !existing {
                c.other_examples(self, p);
            }
            for (id, title, desc) in BIOMES {
                p.row(
                    self,
                    &format!("biome/{id}"),
                    title,
                    desc,
                    if c.style() == id { "已选" } else { "预览" },
                    "map",
                    desc,
                );
            }
            if existing {
                p.row(
                    self,
                    "biome/off",
                    "关闭程序地表",
                    "保留地图布局和其他内容",
                    "关闭",
                    "undo",
                    "仅关闭此地图的 OreoTerrain 渲染。",
                );
            }
        }

        let v = &self.info;
        let report = &v["report"];
        let preview = v["candidate"].is_string() && v["ok"] == true;
        let name = BIOMES
            .iter()
            .find(|e| c.style() == e.0)
            .map_or("原地表", |v| v.1);
        let title = if c.authored() && !existing {
            format!("{} · {name}", s(&c.draft["name"]))
        } else {
            format!("地表 · {name}")
        };
        p.panel(
            "地形预览",
            if existing { "SURFACE" } else { "TERRAIN" },
            &title,
            if preview {
                "检查通过    ·    未写入"
            } else if report["unchanged"] == true {
                "地表设置相同    ·    无需写入"
            } else if v["ok"] == false {
                "检查未通过    ·    未写入"
            } else if existing {
                "保留全部地形与单位"
            } else {
                "地形和布景将一同生成"
            },
        );
        if preview {
            let single_player = existing && int(&report["players"]) == 0;
            play::briefing(p, v, s(&v["map"]));
            p.ui.image_title = if single_player {
                "地形示意    ·    点击放大"
            } else {
                "地形与起点示意    ·    点击放大"
            }
            .into();
            if existing {
                p.fact(
                    "改动范围",
                    "仅地表设置",
                    "地形、单位、任务和触发器原样保留。",
                );
            } else {
                let passed = arr(&v["attempts"])
                    .iter()
                    .filter(|v| v["ok"] == true)
                    .count();
                if c.authored() {
                    p.fact(
                        "地图布局",
                        &format!(
                            "{} 人 · {} × {}",
                            int(&report["players"]),
                            int(&report["size"][0]),
                            int(&report["size"][1])
                        ),
                        "固定起点、桥梁和地形。切换地表风格会保留布局。",
                    );
                }
                if !c.authored() || c.attempts > 1 {
                    p.fact(
                        "可用候选",
                        &format!("{} / {}", passed, c.attempts),
                        "符合地图约束的种子数量，展开明细可查看排序。",
                    );
                }
                if c.layout == Layout::Mistwater {
                    p.fact(
                        "山地与聚落",
                        &format!(
                            "{} 级 · {} 处",
                            int(&report["terrain"]["maxLevel"]),
                            arr(&c.draft["districts"]).len()
                        ),
                        "最高地面等级及聚落数。三层台地连接谷地，聚落包括村镇、农场与货场。",
                    );
                }
                p.fact(
                    "选中种子",
                    &int(&report["seed"]).to_string(),
                    "将此种子填入起始种子，候选数改为 1 可以复现。",
                );
                p.fact(
                    "程序化林地",
                    &format!("目标 {}%", int(&report["surface"]["forest"])),
                    "可生长区域中的目标林地比例。会避让桥面、道路和起点，随季节和天气变化，单位可穿行。",
                );
                p.fact(
                    "实体树 / 岩石",
                    &format!(
                        "{} / {}",
                        int(&report["scenery"]["trees"]["placed"]),
                        int(&report["scenery"]["rocks"]["placed"])
                    ),
                    "写入地图、影响通行的实体数量。已避开起点、道路和重要通路。",
                );
            }
            if !existing || int(&report["players"]) > 0 {
                p.fact(
                    "矿量差",
                    &int(&report["economy"]["oreSpread"]).to_string(),
                    "各起点附近可达矿量的最大差值。",
                );
                p.fact(
                    "可建面积下限",
                    &int(&report["economy"]["buildableMin"]).to_string(),
                    "各出生点周围可建造格数的最小值。",
                );
            }
            p.fact(
                "高差 / 斜坡格",
                &format!(
                    "{} / {}",
                    int(&report["terrain"]["maxLevel"]),
                    int(&report["terrain"]["slopes"])
                ),
                "查看最高地面等级和坡面数量。",
            );
            c.detail_summary(p);
            p.body(if single_player {
                "示意图显示布局。保存后可在游戏内查看实际材质、车辙和季节效果。"
            } else {
                "示意图显示布局。写入后按 F5 试玩，查看坡面、浅滩、天气和战斗痕迹。"
            });
            pending(self, p, v);
            return;
        }
        if !existing {
            p.fact_action(
                "land/edit/name",
                "文件名",
                &c.name,
                "点击输入新的文件名，不包含扩展名。",
            );
            if c.authored() {
                p.fact(
                    s(&c.draft["name"]),
                    &format!(
                        "{} 人 · {} × {}",
                        int(&c.draft["players"]),
                        int(&c.draft["size"][0]),
                        int(&c.draft["size"][1])
                    ),
                    "起点、桥梁和通行路线已固定。切换到自由布局可调整尺寸和人数。",
                );
            } else {
                p.fact_action(
                    "land/edit//players",
                    "玩家",
                    &int(&c.draft["players"]).to_string(),
                    "点击设置玩家数量。",
                );
            }
            p.fact_action(
                "land/edit/attempts",
                "候选数",
                &c.attempts.to_string(),
                "设为 1 只生成当前种子。",
            );
        }
        if !c.style().is_empty() {
            c.detail_summary(p);
            p.fact_action(
                "land/edit//seed",
                "起始种子",
                &int(&c.draft["seed"]).to_string(),
                "点击输入 0 至 65535 的整数。",
            );
            let weather = WEATHER
                .iter()
                .find(|v| v.0 == c.weather())
                .map_or("晴朗", |v| v.1);
            p.fact_action(
                "land/edit/weather",
                "天气",
                weather,
                "点击切换。调整参数中可设置周期和湿度。",
            );
        }
        if report["unchanged"] == true {
            p.body("这张地图已经使用相同的地表设置，无需写入。可选择其他风格或调整参数。");
        } else if v["ok"] == false {
            let cause = arr(&v["attempts"])
                .iter()
                .find_map(|v| v["error"].as_str())
                .or_else(|| report["issues"][0].as_str())
                .unwrap_or("检查未通过，请调整配方。");
            let hint = if existing {
                "请检查地图和地表设置。"
            } else if c.authored() {
                "可尝试减少高台或更换种子。"
            } else {
                "可尝试增加尺寸、减少高台或更换种子。"
            };
            p.body(&format!("{hint}\n\n{}", compact(cause, 300)));
            p.action(
                "json/production",
                "查看明细",
                "code",
                "查看每个候选被排除的原因。",
            );
        } else if existing {
            p.body("只更新这张地图的地表设置。更换风格会保留已指定的 DDS 素材和天气。实际水面由游戏水体效果控制。");
        } else {
            p.body("点击左侧风格生成预览，或先调整参数。工坊会比较可行种子的矿量、建造空间和路线。确认写入前不会改动工程。");
        }
        p.primary(
            "land/preview",
            if existing {
                "预览地表方案"
            } else if c.attempts == 1 {
                "生成预览"
            } else {
                "生成并比较"
            },
            "map",
            if existing {
                "预览地表设置，保留原有地图布局和任务。"
            } else {
                "使用游戏实际地形数据，重新读取地图检查起点与通路。"
            },
        );
    }
    fn mark_dirty(&mut self, w: &Editor) {
        let key = self.composer.key();
        self.select(if key == "biome/" { "biome/off" } else { &key }, w);
    }
    pub(in super::super) fn select_biome(&mut self, w: &Editor, id: &str) -> Result<()> {
        self.composer.choose(id)?;
        self.mark_dirty(w);
        self.preview_terrain(w)
    }
    fn preview_terrain(&mut self, w: &Editor) -> Result<()> {
        let args = self.composer.request(self.base())?;
        self.call("production.landscape", args)?;
        let status = if self.composer.existing() {
            "正在读取地图并预览地表设置"
        } else {
            "正在生成地图并核对起点、矿区和通路"
        };
        w.set_feedback(status.into());
        Ok(())
    }
}

impl Studio {
    pub(in super::super) fn landscape_action(&mut self, w: &Editor, action: &str) -> Result<()> {
        let (k, arg) = action.split_once('/').unwrap_or((action, ""));
        let d = &mut self.desk;
        match k {
            "new" | "style" => {
                d.composer = Composer::create(d, k == "style")?;
                d.mark_dirty(w);
                w.invoke_desk_first();
            }
            "back" => {
                d.select("", w);
                w.invoke_desk_first();
            }
            "options" => {
                if d.composer.details {
                    d.composer.details = false;
                } else {
                    d.composer.params = !d.composer.params;
                }
                w.invoke_desk_first();
            }
            "details" => {
                ensure!(
                    d.composer.draft["surface"].is_object(),
                    "请先选择地表风格。"
                );
                d.composer.details = true;
                w.invoke_desk_first();
            }
            "preset" => {
                d.composer.apply_detail_preset(arg)?;
                d.mark_dirty(w);
                w.set_feedback("已更新地表细节。请重新预览，确认后再写入。".into());
            }
            "layout" | "dusk" | "valley" | "frontier" | "mist" | "mistwater" => {
                if matches!(k, "frontier" | "mistwater") {
                    d.composer = Composer::create(d, false)?;
                }
                match k {
                    "layout" => Composer::switch_layout(d)?,
                    "valley" => Composer::switch_to(d, Layout::Valley)?,
                    "mist" | "mistwater" => Composer::switch_to(d, Layout::Mistwater)?,
                    _ => Composer::switch_to(d, Layout::Frontier)?,
                }
                d.mark_dirty(w);
                w.invoke_desk_first();
                d.preview_terrain(w)?;
            }
            "preview" => d.preview_terrain(w)?,
            "edit" => {
                let row = d
                    .composer
                    .rows()
                    .into_iter()
                    .find(|v| v.key == arg)
                    .context("请选择参数。")?;
                if row.limits.is_some() || arg == "name" {
                    d.composer.editing = arg.into();
                    let range = row
                        .range()
                        .map_or_else(String::new, |range| format!("\n\n范围    {range}"));
                    self.modal(
                        w,
                        "text",
                        "terrain-value",
                        row.label,
                        &format!("{}{range}", row.tip),
                        "确认",
                        vec![],
                    );
                    w.set_answer(row.value.into());
                } else {
                    d.composer.update(arg, "")?;
                    d.mark_dirty(w);
                }
            }
            _ => bail!("请先选择地图或风格。"),
        }
        Ok(())
    }

    pub(in super::super) fn terrain_confirm(&mut self, w: &Editor, text: &str) -> Result<()> {
        let d = &mut self.desk;
        let key = d.composer.editing.clone();
        d.composer.update(&key, text)?;
        d.mark_dirty(w);
        d.composer.editing.clear();
        // A text confirmation has no background query to repaint the page.
        // Drop the previous approval immediately, including its write action.
        self.draw_desk(w);
        w.set_feedback("参数已更新，请重新生成预览。".into());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn maps() -> Desk {
        let mut d = Desk::new();
        d.overview = json!({"index":{"revision":"rev1","maps":["watershed01.map","Alps.map"]}});
        d
    }
    #[test]
    fn composer_bounds_and_stale_requests() {
        let d = maps();
        let mut c = Composer::create(&d, false).unwrap();
        assert_eq!(c.name, "Watershed02");
        assert!(c.request("old").is_err());
        assert!(c.update("name", "..\\A").is_err());
        assert!(c.update("/landform/erosion", "999").is_err());
        c.update("bridges", "0").unwrap();
        c.update("/surface/scale", "40").unwrap();
        c.update("/seed", "0").unwrap();
        c.update("weather", "").unwrap();
        c.choose("tundra").unwrap();
        let r = c.request("rev1").unwrap();
        assert_eq!(r["spec"]["landform"]["rocks"], 0);
        assert_eq!(r["spec"]["theater"], "SNOW");
        assert!(r["spec"]["landform"]["river"].is_null());
        assert_eq!(r["spec"]["surface"]["weather"], "rain");
        assert_eq!(r["spec"]["surface"]["scale"], 40);
        c.update("bridges", "1").unwrap();
        assert_eq!(
            c.request("rev1").unwrap()["spec"]["constraints"]["minRoutes"],
            1
        );
    }

    #[test]
    fn emerald_is_an_editable_copy_with_fixed_geography() {
        let mut d = maps();
        d.composer = Composer::create(&d, false).unwrap();
        d.composer.update("/players", "5").unwrap();
        Composer::switch_layout(&mut d).unwrap();
        let c = &mut d.composer;
        let args = c.request("rev1").unwrap();
        let spec: Value =
            serde_json::from_str(include_str!("../../../../examples/forge/maps/emerald.json"))
                .unwrap();
        assert_eq!(args["name"], "EmeraldValley");
        assert_eq!(args["attempts"], 1);
        assert_eq!(args["spec"], spec);
        for key in ["/players", "/size/1", "bridges"] {
            assert!(c.update(key, "2").is_err());
        }
        c.update("/surface/current", "-65").unwrap();
        c.update("/surface/forest", "40").unwrap();
        assert!(c.update("/surface/current", "-101").is_err());
        assert!(c.update("/surface/dayCycle", "29").is_err());
        c.choose("meadow").unwrap();
        c.update("weather", "").unwrap();
        Composer::switch_layout(&mut d).unwrap();
        assert_eq!(d.composer.draft["players"], 5);
        Composer::switch_layout(&mut d).unwrap();
        let spec = &d.composer.draft;
        assert_eq!(spec["surface"]["weather"], "storm");
        assert_eq!(spec["surface"]["current"], -65);
        assert_eq!(spec["surface"]["forest"], 40);
        assert_eq!(spec["landform"]["trees"], 0);
    }

    #[test]
    fn dusk_keeps_three_separate_drafts_and_authored_fields() {
        let mut d = maps();
        d.composer = Composer::create(&d, false).unwrap();
        d.composer.update("/players", "5").unwrap();
        Composer::switch_to(&mut d, Layout::Frontier).unwrap();
        let req = d.composer.request("rev1").unwrap();
        assert_eq!(req["name"], "DuskFrontier");
        let authored: Value =
            serde_json::from_str(include_str!("../../../../examples/forge/maps/dusk.json"))
                .unwrap();
        assert_eq!(req["spec"], authored);
        assert_eq!(req["attempts"], 1);
        assert!(d.composer.update("/size/1", "160").is_err());
        d.composer.update("/surface/cropRows", "69").unwrap();
        d.composer.update("/surface/dayOffset", "73").unwrap();
        d.composer.apply_detail_preset("wetlands").unwrap();
        assert_eq!(d.composer.draft["surface"]["cropRows"], 69);
        assert_eq!(d.composer.draft["surface"]["dayOffset"], 73);
        d.composer.update("/surface/slopeContrast", "13").unwrap();
        Composer::switch_to(&mut d, Layout::Valley).unwrap();
        d.composer.update("/surface/sunShadows", "44").unwrap();
        for _ in 0..3 {
            Composer::switch_to(&mut d, Layout::Frontier).unwrap();
            assert_eq!(d.composer.draft["surface"]["slopeContrast"], 13);
            assert_eq!(d.composer.shelved.len(), 2);
            Composer::switch_layout(&mut d).unwrap();
            assert_eq!(d.composer.draft["players"], 5);
            Composer::switch_layout(&mut d).unwrap();
            assert_eq!(d.composer.draft["surface"]["sunShadows"], 44);
        }
    }

    #[test]
    fn mistwater_keeps_four_drafts_and_temperate_tiles_under_snow() -> Result<()> {
        let mut d = maps();
        d.overview["index"]["maps"] = json!(["mistwater.map", "MISTWATER01.map"]);
        d.composer = Composer::create(&d, false)?;
        d.composer.update("/players", "5")?;
        Composer::switch_to(&mut d, Layout::Mistwater)?;
        let spec: Value = serde_json::from_str(include_str!(
            "../../../../examples/forge/maps/mistwater.json"
        ))?;
        let req = d.composer.request("rev1")?;
        assert_eq!(req["name"], "Mistwater02");
        assert_eq!(req["attempts"], 1);
        assert_eq!(req["spec"], spec);
        for field in ["/players", "/size/0", "/size/1", "bridges"] {
            assert!(d.composer.update(field, "4").is_err());
        }
        d.composer.update("/landform/rocks", "62")?;
        d.composer.update("/surface/waterMotion", "71")?;
        d.composer.choose("tundra")?;
        let snow = d.composer.request("rev1")?;
        assert_eq!(snow["spec"]["theater"], "TEMPERATE");
        assert_eq!(snow["spec"]["landform"]["rocks"], 62);
        assert_eq!(snow["spec"]["surface"]["biome"], "tundra");
        for key in ["terrain", "starts", "districts", "constraints"] {
            assert_eq!(snow["spec"][key], spec[key]);
        }
        Composer::switch_to(&mut d, Layout::Frontier)?;
        d.composer.update("/surface/waterMotion", "39")?;
        Composer::switch_to(&mut d, Layout::Valley)?;
        d.composer.update("/surface/waterMotion", "40")?;
        Composer::switch_layout(&mut d)?;
        assert_eq!(d.composer.draft["players"], 5);
        Composer::switch_to(&mut d, Layout::Mistwater)?;
        assert_eq!(d.composer.shelved.len(), 3);
        assert_eq!(d.composer.request("rev1")?, snow);
        Composer::switch_to(&mut d, Layout::Valley)?;
        assert_eq!(d.composer.draft["surface"]["waterMotion"], 40);
        Composer::switch_to(&mut d, Layout::Frontier)?;
        assert_eq!(d.composer.draft["surface"]["waterMotion"], 39);
        Ok(())
    }

    #[test]
    fn campaign_preview_keeps_details_without_multiplayer_hints() -> Result<()> {
        use slint::Model;
        let mut d = maps();
        d.info = json!({"map":"project/Alps.map","base":"rev1","sha256":"old",
            "surface":{"biome":"meadow","seed":77}});
        d.composer = Composer::create(&d, true)?;
        assert!(Composer::switch_to(&mut d, Layout::Mistwater).is_err());
        d.info = json!({"ok":true,"candidate":"draft","report":{"players":0}});
        let mut page = Page::default();
        d.terrain_editor(&mut page);
        let view = page.finish();
        assert!(!view.image_title.contains("起点") && !view.body.contains("F5"));
        assert!(view.facts.iter().any(|row| row.key == "land/details"));
        assert!(
            !view
                .facts
                .iter()
                .any(|row| row.title == "矿量差" || row.title == "可建面积下限")
        );
        assert!(!view.rows.iter().any(|row| row.key.starts_with("land/")));
        Ok(())
    }

    #[test]
    fn landform_controls_cycle_and_preserve_the_authors_settings() {
        let d = maps();
        let mut c = Composer::create(&d, false).unwrap();
        for (id, _) in SHAPES.iter().cycle().skip(1).take(SHAPES.len()) {
            c.update("shape", "").unwrap();
            assert_eq!(s(&c.draft["landform"]["shape"]), *id);
        }
        c.update("snowLine", "").unwrap();
        c.update("/surface/snowLine", "3").unwrap();
        c.update("snowLine", "").unwrap();
        assert!(c.update("/surface/snowLine", "1").is_err());
        c.update("snowLine", "").unwrap();
        c.update("rockStyle", "").unwrap();
        c.choose("volcanic").unwrap();
        c.update("/surface/lavaFlow", "76").unwrap();
        c.update("/surface/geology", "0").unwrap();
        assert!(c.update("rockStyle", "").is_err());
        c.update("/surface/geology", "100").unwrap();
        let report = c.request("rev1").unwrap();
        let layer = &report["spec"]["surface"];
        assert_eq!(layer["rockStyle"], "granite");
        assert_eq!(layer["lavaFlow"], 76);
        assert_eq!(layer["snowLine"], 3);
        for _ in 1..ROCKS.len() {
            c.update("rockStyle", "").unwrap();
        }
        assert!(c.draft["surface"].get("rockStyle").is_none());
    }

    #[test]
    fn preview_and_preset_changes_keep_explicit_choices() {
        let d = maps();
        let mut c = Composer::create(&d, false).unwrap();
        c.update("/landform/trees", "11").unwrap();
        c.update("/landform/rocks", "16").unwrap();
        c.update("/surface/snow", "22").unwrap();
        c.update("/landform/river/bend", "5").unwrap();
        c.update("bridges", "0").unwrap();
        c.update("/size/0", "64").unwrap();
        assert!(c.update("bridges", "2").is_err());
        c.update("/size/0", "108").unwrap();
        c.update("bridges", "2").unwrap();
        c.choose("tundra").unwrap();
        assert_eq!(c.draft["landform"]["rocks"], 0);
        c.choose("meadow").unwrap();
        c.choose("meadow").unwrap();
        assert_eq!(c.draft["landform"]["trees"], 11);
        assert_eq!(c.draft["landform"]["rocks"], 16);
        assert_eq!(c.draft["surface"]["snow"], 22);
        assert_eq!(c.draft["landform"]["river"]["bend"], 5);
    }

    #[test]
    fn detail_shortcuts_keep_map_layout_and_custom_inputs() {
        use slint::Model;
        let mut d = maps();
        d.composer = Composer::create(&d, false).unwrap();
        let mut page = Page::default();
        d.terrain_editor(&mut page);
        let view = page.finish();
        assert!(
            view.buttons
                .iter()
                .any(|b| b.key.as_str() == "land/details")
        );
        d.composer.details = true;
        let mut page = Page::default();
        d.terrain_editor(&mut page);
        let keys: Vec<_> = page.rows.iter().map(|row| row.key.as_str()).collect();
        assert_eq!(
            &keys[..4],
            &[
                "land/preset/balanced",
                "land/preset/wetlands",
                "land/preset/battlefield",
                "land/preset/subtle"
            ]
        );
        let preset: Value = serde_json::from_str(include_str!(
            "../../../../examples/forge/surface-details.json"
        ))
        .unwrap();
        let fields = preset["balanced"].as_object().unwrap();
        assert_eq!(fields.len(), 13);
        let independent = ["tracks", "scars", "dayOffset", "cropRows"];
        assert_eq!(keys.len(), 4 + fields.len() + independent.len());
        for k in fields.keys().map(String::as_str).chain(independent) {
            let path = format!("land/edit//surface/{k}");
            assert_eq!(
                keys.iter().filter(|p| **p == path.as_str()).count(),
                1,
                "{k}"
            );
        }
        let c = &mut d.composer;
        let initial = c.draft["landform"].clone();
        c.update("/surface/tracks", "").unwrap();
        c.update("/surface/scars", "").unwrap();
        c.update("/surface/dayOffset", "59").unwrap();
        c.update("/surface/cropRows", "73").unwrap();
        c.apply_detail_preset(keys[2].strip_prefix("land/preset/").unwrap())
            .unwrap();
        let request = c.request("rev1").unwrap();
        assert_eq!(request["spec"]["surface"]["retention"], -1);
        assert_eq!(request["spec"]["surface"]["tracks"], false);
        assert_eq!(request["spec"]["surface"]["scars"], false);
        assert_eq!(request["spec"]["surface"]["dayOffset"], 59);
        assert_eq!(request["spec"]["surface"]["cropRows"], 73);
        for k in fields.keys() {
            assert_eq!(
                request["spec"]["surface"][k], preset["battlefield"][k],
                "{k}"
            );
        }
        assert_eq!(request["spec"]["landform"], initial);
        for key in [
            "relief",
            "ecology",
            "erosion",
            "craters",
            "weathering",
            "shoreDetail",
            "slopeContrast",
            "sunShadows",
            "airDepth",
            "waterMotion",
            "contactFx",
            "detailBudget",
            "cropRows",
            "dayOffset",
        ] {
            let path = format!("/surface/{key}");
            c.update(&path, "100").unwrap();
            c.update(&path, "0").unwrap();
            assert!(c.update(&path, "-1").is_err());
            assert!(c.update(&path, "101").is_err());
            assert_eq!(c.draft["surface"][key], 0);
        }
        for n in [-1, 0, 1, 216000] {
            c.update("/surface/retention", &n.to_string()).unwrap();
            assert_eq!(c.draft["surface"]["retention"], n);
        }
        for bad in ["", "-2", "216001", "3.5", "整局"] {
            assert!(c.update("/surface/retention", bad).is_err());
        }
        assert!(c.apply_detail_preset("unknown").is_err());
        c.choose("coast").unwrap();
        assert_eq!(c.draft["surface"]["retention"], 216000);
        assert_eq!(c.draft["surface"]["erosion"], 0);
        assert_eq!(c.draft["landform"]["erosion"], initial["erosion"]);
    }

    #[test]
    fn previously_disabled_map_retains_layers_and_climate_after_reopening() {
        let mut d = maps();
        let layer = json!({"layers":{"rock":"ridge.dds"},"weather":"rain","biome":"coast","seed":333,"scale":80,
            "ecology":22,"erosion":0,"shoreDetail":51,"retention":-1,"tracks":false,"scars":false});
        d.info =
            json!({"map":"project/Shore.map","base":"rev1","sha256":"old","pausedSurface":layer});
        let mut c = Composer::create(&d, true).unwrap();
        assert!(c.request("rev1").unwrap()["surface"].is_null());
        assert!(c.apply_detail_preset("wetlands").is_err());
        assert!(c.update("/surface/retention", "400").is_err());
        c.choose("coast").unwrap();
        assert_eq!(c.request("rev1").unwrap()["surface"], layer);
        c.apply_detail_preset("wetlands").unwrap();
        let updated = c.request("rev1").unwrap();
        for key in [
            "layers", "weather", "biome", "seed", "scale", "tracks", "scars",
        ] {
            assert_eq!(updated["surface"][key], layer[key]);
        }
        assert_eq!(updated["surface"]["retention"], 900);
        c.choose("off").unwrap();
        c.choose("coast").unwrap();
        assert_eq!(c.request("rev1").unwrap(), updated);
    }

    #[test]
    fn resurfacing_cannot_submit_a_map_recipe() {
        let mut d = maps();
        d.info = json!({"map":"project/Alps.map","base":"rev1","sha256":"old",
            "surface":{"layers":{"base":"a.dds"},"weather":"snow","biome":"tundra","seed":785}});
        let mut c = Composer::create(&d, true).unwrap();
        c.choose("coast").unwrap();
        let r = c.request("rev1").unwrap();
        assert_eq!(r["surface"]["layers"]["base"], "a.dds");
        assert_eq!(r["surface"]["seed"], 785);
        assert!(r.get("spec").is_none());
        assert!(c.update("/landform/height", "2").is_err());
        assert!(c.update("shape", "").is_err());
        assert!(c.update("rockStyle", "").is_err());
        assert_eq!(
            c.rows()
                .iter()
                .find(|r| r.key == "/surface/geology")
                .unwrap()
                .value,
            "0"
        );
        c.choose("off").unwrap();
        c.choose("coast").unwrap();
        assert_eq!(c.request("rev1").unwrap(), r);
        c.choose("off").unwrap();
        assert_eq!(
            c.request("rev1").unwrap(),
            json!({"map":"project/Alps.map","base":"rev1","expected":"old","surface":null})
        );
    }
}
