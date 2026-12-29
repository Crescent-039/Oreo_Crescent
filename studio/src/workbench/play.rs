use super::*;

const SLOTS: [(&str, &str); 3] = [
    ("default", "档位一"),
    ("second", "档位二"),
    ("third", "档位三"),
];

pub(super) fn slot_title(name: &str) -> &str {
    SLOTS
        .iter()
        .find(|(id, _)| *id == name)
        .map(|(_, title)| *title)
        .unwrap_or(name)
}

fn slot<'a>(flow: &'a Value, id: &str) -> &'a Value {
    arr(&flow["slots"])
        .iter()
        .find(|p| p["slot"] == id)
        .unwrap_or(&Value::Null)
}

fn slot_info(row: &Value) -> (String, &'static str) {
    if row["error"].is_string() {
        return ("无法读取，原始文件已保留".into(), "需检查");
    }
    if row["empty"] == true {
        return ("尚未开始，可从第一关进入".into(), "新进度");
    }
    if !row.is_object() {
        return ("切换后读取此档位".into(), "预备");
    }
    let tag = if row["running"] == true {
        "进行中"
    } else if row["cleared"] == row["total"] {
        "已通关"
    } else {
        "可继续"
    };
    (
        format!(
            "{}    ·    {}    ·    {}/{} 关    ·    {} 补给",
            s(&row["title"]),
            s(&row["difficulty"]),
            int(&row["cleared"]),
            int(&row["total"]),
            int(&row["credits"])
        ),
        tag,
    )
}

pub(super) fn briefing(p: &mut Page, flow: &Value, id: &str) {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use slint::{Image, Rgb8Pixel, SharedPixelBuffer};
    let v = &flow["briefingMap"];
    if v["map"] != id {
        return;
    }
    let (width, height) = (int(&v["width"]), int(&v["height"]));
    if !(1..=640).contains(&width) || !(1..=320).contains(&height) {
        return;
    }
    let Ok(gray) = STANDARD.decode(s(&v["gray"])) else {
        return;
    };
    if gray.len() != (width * height) as usize {
        return;
    }
    let mut pixels = SharedPixelBuffer::<Rgb8Pixel>::new(width as u32, height as u32);
    for (p, tone) in pixels.make_mut_bytes().chunks_exact_mut(3).zip(gray) {
        p.fill(tone)
    }
    p.ui.image = Image::from_rgb8(pixels);
    p.ui.has_image = true;
    let theater = match s(&v["theater"]) {
        "TEMPERATE" => "温带",
        "SNOW" => "雪地",
        "URBAN" => "城市",
        "NEWURBAN" => "新城市",
        "DESERT" => "沙漠",
        "LUNAR" => "月面",
        s => s,
    };
    p.ui.image_title = format!(
        "{}    /    {} × {}{}",
        theater,
        int(&v["mapWidth"]),
        int(&v["mapHeight"]),
        if v["start"] == true {
            "    /    ◇ 起点"
        } else {
            ""
        }
    )
    .into();
}

fn result(v: &Value) -> &'static str {
    match s(&v["outcome"]) {
        "won" => "胜利",
        "lost" => "战败",
        "quit" => "已退出",
        "draw" => "平局",
        "interrupted" => "上次中断",
        "failed" => "启动失败",
        _ => "未完成",
    }
}
fn title<'a>(v: &'a Value, id: &'a str) -> &'a str {
    arr(v)
        .iter()
        .find(|q| q["id"] == id)
        .map_or(id, |q| or(&q["title"], id))
}
fn needs(v: &Value, field: &str, source: &Value) -> String {
    arr(&v[field])
        .iter()
        .map(|r| title(source, s(r)))
        .collect::<Vec<_>>()
        .join("、")
}
fn stats(v: &Value) -> String {
    v["stats"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(k, val)| {
            let label = match k.as_str() {
                "capacity" => "稳定度",
                "strain" => "干扰",
                "rate" => "传输速度",
                "repair" => "修复量",
                "goal" => "传输目标",
                "sector" => "区域",
                x => x,
            };
            format!("{label}  {val}")
        })
        .collect::<Vec<_>>()
        .join("   /   ")
}
impl Desk {
    pub(super) fn play_page(&self, p: &mut Page) {
        let flow = self.flow();
        if let Some(error) = flow["error"].as_str() {
            p.heading(
                "进度读取失败",
                "CAMPAIGN",
                "可以打开其他档位，原有记录会保留。",
            );
            p.panel(
                "需要处理",
                "PROGRESS",
                "无法载入当前进度",
                "请检查当前档位和战役定义。",
            );
            p.body(&compact(error, 512));
            p.list("本机档位", "请选择档位", "不同档位的进度分别保存。");
            for (id, title) in SLOTS {
                let (summary, tag) = slot_info(slot(flow, id));
                p.row(
                    self,
                    id,
                    title,
                    &summary,
                    if self.slot == id { "当前档位" } else { tag },
                    "save",
                    "切换档位不会覆盖已有进度。",
                );
                if self.slot != id && self.selected == id {
                    p.primary(
                        &format!("slot/{id}"),
                        "切换至此档位",
                        "save",
                        "保留现有文件，尝试读取其他档位。",
                    );
                }
            }
            return;
        }
        if flow["available"] != true {
            p.heading(
                "选图试玩",
                "PLAY",
                "选择地图进入独立的单机对局。可使用当前项目的地图或内置示例。",
            );
            p.button(
                "play",
                "选图试玩",
                "play",
                "选择地图后立即进入对局，此入口不写入战役进度。",
                true,
            );
            p.list(
                "快捷选图",
                "没有可用的地图",
                "按 F5 打开完整地图列表，检查游戏配置和工程地图目录。",
            );
            let recommended = &self.index()["recommendation"];
            let maps = arr(&self.index()["playMaps"]);
            let pick =
                if self.selected.is_empty() || !maps.iter().any(|v| v == self.selected.as_str()) {
                    s(&recommended["id"])
                } else {
                    &self.selected
                };
            for map in maps {
                let id = s(map);
                let (prefix, name) = id.split_once('/').unwrap_or(("", id));
                let primary = recommended["id"] == id;
                p.row(
                    self,
                    id,
                    name,
                    map_origin(prefix),
                    if primary { "推荐" } else { "" },
                    "map",
                    if primary {
                        "项目使用了此图。选择后可以预览地形和起点。"
                    } else {
                        "其他地图可能缺少脚本要求的单位。点选后可预览。"
                    },
                );
                if let Some(row) = p.rows.last_mut() {
                    row.active = id == pick
                }
            }
            p.panel(
                "地图试玩",
                "SINGLE MATCH",
                if pick.is_empty() {
                    "独立对局"
                } else {
                    pick.rsplit('/').next().unwrap_or(pick)
                },
                if !pick.is_empty() && recommended["id"] == pick {
                    "项目推荐。目标与单位配置请参照本项目的玩法说明。"
                } else {
                    "按 F5 查找全部地图。其他地图可能缺少任务单位。"
                },
            );
            if !pick.is_empty() {
                briefing(p, flow, pick);
                if recommended["id"] == pick {
                    p.fact(
                        "推荐来源",
                        s(&recommended["source"]).rsplit('/').next().unwrap_or(""),
                        s(&recommended["source"]),
                    );
                }
                p.body(pick);
                p.primary(
                    &format!("map/{pick}"),
                    "试玩此图",
                    "play",
                    "使用已保存的玩法直接启动本地图，不更改联机配置。",
                );
            } else {
                p.primary("play", "选择地图", "map", "列出项目、游戏和内置示例地图。");
            }
            p.action(
                "projects",
                "切换项目",
                "folder",
                "在同级文件夹中查找战役示例 SignalRun。",
            );
            return;
        }
        let running = flow["running"] == true;
        let tab = if self.sub.is_empty() {
            "stages"
        } else {
            &self.sub
        };
        let stage = s(&flow["stage"]);
        let difficulty = s(&flow["difficulty"]);
        let current = title(&flow["difficulties"], difficulty);
        let subtitle = if running {
            "战役正在运行，对局结束后自动刷新进度。".into()
        } else {
            format!(
                "等级 {}     /     {} 补给     /     {}难度     /     已通关 {} 关",
                int(&flow["level"]),
                int(&flow["credits"]),
                current,
                int(&flow["cleared"])
            )
        };
        p.heading(s(&flow["title"]), "CAMPAIGN", &subtitle);
        p.button(
            "play",
            "独立试玩",
            "map",
            "先选一张地图，再进入不结算奖励的独立对局。",
            false,
        );
        // The primary action must always target the stage in the briefing.
        // Never silently start the previous stage from a preview or slot picker.
        let preview = !self.selected.is_empty() && self.selected != stage;
        let can_select = arr(&flow["stages"])
            .iter()
            .any(|v| v["id"] == self.selected && v["unlocked"] == true);
        if tab != "stages" || (preview && !can_select) {
            p.button(
                "section/play",
                "返回当前关卡",
                "right",
                "回到当前档位的任务简报，不启动对局。",
                true,
            );
        } else if preview && !running {
            p.button(
                &format!("flow/select/{}", self.selected),
                "选为当前关卡",
                "check",
                "切换到右侧简报中的关卡，再点击开始。",
                true,
            );
        } else if flow["canAdvance"] == true && !running {
            p.button(
                "flow/next",
                "下一关",
                "right",
                "切换至下一张已解锁地图，阅读作战目标后再进入。",
                true,
            );
        } else if flow["canPlay"] == true {
            p.button(
                "flow/start",
                s(&flow["playLabel"]),
                "play",
                "进入当前关卡，游戏结束后在这里查看结算。",
                true,
            );
        }
        p.tab(
            "stages",
            "关卡选择",
            "查看任务目标、教学说明和已解锁地图。",
            tab,
        );
        p.tab(
            "difficulty",
            "难度",
            "切换本档位的挑战参数，下次进入关卡生效。",
            tab,
        );
        p.tab(
            "gear",
            "补给与装备",
            "使用首通获得的补给购买被动升级，装备或卸下主动装备。",
            tab,
        );
        p.tab(
            "profile",
            "进度档案",
            "切换本地档位，查看上一次对局的结算。",
            tab,
        );
        let last = &flow["last"];
        match tab {
            "difficulty" => {
                p.list("难度设置", "暂无设置", "检查 flow.json 中的难度列表。");
                for o in arr(&flow["difficulties"]) {
                    let id = s(&o["id"]);
                    p.row(
                        self,
                        id,
                        s(&o["title"]),
                        s(&o["description"]),
                        if id == difficulty { "使用中" } else { "" },
                        "shield",
                        s(&o["description"]),
                    );
                    let selected = id
                        == if self.selected.is_empty() {
                            difficulty
                        } else {
                            self.selected.as_str()
                        };
                    if let Some(row) = p.rows.last_mut() {
                        row.active = selected;
                    }
                    if selected {
                        p.panel(
                            "难度详情",
                            "CHALLENGE",
                            s(&o["title"]),
                            s(&o["description"]),
                        );
                        p.fact("当前难度", current, "不同档位的难度独立保存。");
                        p.body(&stats(o));
                        if !running && id != difficulty {
                            p.primary(
                                &format!("flow/difficulty/{id}"),
                                "应用难度",
                                "check",
                                "该难度仅影响此档位今后的对局。",
                            );
                        }
                    }
                }
                p.action(
                    "json/flow",
                    "查看参数与进度",
                    "code",
                    "显示当前关卡、难度、已购买装备与各项生效值。",
                );
            }
            "gear" => {
                p.list(
                    &format!("补给站    /    可用 {} 补给", int(&flow["credits"])),
                    "没有可用商品",
                    "此战役未定义装备或升级。",
                );
                for o in arr(&flow["items"]) {
                    let gear = o["kind"] == "gear";
                    let id = s(&o["id"]);
                    let price = format!("{} 补给", o["cost"]);
                    let label = if o["equipped"] == true {
                        "已装备"
                    } else if o["owned"] == true {
                        if gear { "已拥有" } else { "已生效" }
                    } else if o["unlocked"] != true {
                        "待解锁"
                    } else {
                        &price
                    };
                    p.row(
                        self,
                        id,
                        s(&o["title"]),
                        s(&o["description"]),
                        label,
                        if gear { "cube" } else { "up" },
                        s(&o["description"]),
                    );
                    if id == self.selected {
                        p.panel(
                            "补给详情",
                            if gear { "EQUIPMENT" } else { "UPGRADE" },
                            s(&o["title"]),
                            s(&o["description"]),
                        );
                        p.fact(
                            "价格",
                            &price,
                            "购买后会扣除此档位的补给。升级自动生效，装备需选择穿戴。",
                        );
                        p.fact("状态", label, "装备只能同时使用一件，升级为被动效果。");
                        let mut body = stats(o);
                        for (key, tip, pool) in [
                            ("requires", "解锁关卡", "stages"),
                            ("needs", "需要拥有", "items"),
                        ] {
                            if !arr(&o[key]).is_empty() {
                                body += &format!("\n\n{tip}\n{}", needs(o, key, &flow[pool]));
                            }
                        }
                        if o["owned"] != true
                            && o["unlocked"] == true
                            && o["canBuy"] != true
                            && !running
                        {
                            body += "\n\n补给不足，可先完成其他关卡。";
                        }
                        p.body(&body);
                        if !running {
                            if o["canBuy"] == true {
                                p.primary(
                                    &format!("flow/buy/{id}"),
                                    &format!("购买   /   {price}"),
                                    "plus",
                                    "确认购买此物品并从当前档位扣除标注的补给。",
                                );
                            } else if o["owned"] == true && gear {
                                if o["equipped"] == true {
                                    p.action(
                                        "flow/unequip",
                                        "卸下装备",
                                        "minus",
                                        "下次对局不再使用此装备。",
                                    );
                                } else {
                                    p.primary(
                                        &format!("flow/equip/{id}"),
                                        "换上此装备",
                                        "check",
                                        "替换装备栏当前物品。已有的升级继续生效。",
                                    );
                                }
                            }
                        }
                    }
                }
                if self.selected.is_empty() {
                    p.panel(
                        "当前配置",
                        "LOADOUT",
                        "升级与装备",
                        "升级购买后自动生效。已拥有的装备可以随时切换，一次只能使用一件。",
                    );
                    let selected = arr(&flow["items"])
                        .iter()
                        .filter(|i| i["active"] == true)
                        .map(|i| s(&i["title"]))
                        .collect::<Vec<_>>();
                    p.fact(
                        "可用补给",
                        &int(&flow["credits"]).to_string(),
                        "补给来自首次通关，同一关卡只发放一次。",
                    );
                    p.body(&format!(
                        "已生效\n{}\n\n{}",
                        if selected.is_empty() {
                            "暂无".into()
                        } else {
                            selected.join(" · ")
                        },
                        stats(flow)
                    ));
                }
            }
            "profile" => {
                p.list("本机档位", "暂无进度", "选择空档位可从教学开始。");
                for (id, name) in SLOTS {
                    let current = id == self.slot;
                    let (summary, tag) = slot_info(slot(flow, id));
                    p.row(
                        self,
                        id,
                        name,
                        &summary,
                        if current { "正在使用" } else { tag },
                        "save",
                        "分别保存难度、通关记录、补给与装备。再次打开时会沿用上次选择的档位。",
                    );
                    if let Some(row) = p.rows.last_mut() {
                        row.active = id
                            == if self.selected.is_empty() {
                                self.slot.as_str()
                            } else {
                                self.selected.as_str()
                            };
                    }
                }
                if self.selected.is_empty() || self.slot == self.selected {
                    p.panel(
                        "当前档案",
                        "PROGRESS",
                        if flow["finished"] == true {
                            flow["ending"]["title"].as_str().unwrap_or("已通关")
                        } else {
                            title(&flow["stages"], stage)
                        },
                        s(&flow["subtitle"]),
                    );
                    p.fact(
                        "进度",
                        &format!("{} / {}", flow["cleared"], arr(&flow["stages"]).len()),
                        "已首通关卡数。",
                    );
                    if let Some(rows) = flow["story"].as_object() {
                        for (name, v) in rows {
                            let value = match v.as_bool() {
                                Some(true) => "是".into(),
                                Some(false) => "否".into(),
                                None => v.to_string(),
                            };
                            p.fact(
                                s(&flow["storyVariables"][name]["title"]),
                                &value,
                                "剧情进度仅在首次胜利时更新。",
                            );
                        }
                    }
                    if last.is_object() {
                        p.fact("上次结果", result(last), s(&last["reason"]));
                        p.fact(
                            "获得补给",
                            &format!("+{}", last["reward"]),
                            "只在首次通关发放。",
                        );
                        p.body(&format!(
                            "{}    /    {} 帧\n{}",
                            title(&flow["stages"], s(&last["stage"])),
                            int(&last["frames"]),
                            s(&last["reason"])
                        ));
                    }
                    p.action(
                        "json/flow",
                        "查看完整进度",
                        "file",
                        "显示当前档案的只读信息。",
                    );
                } else {
                    let selected = slot(flow, &self.selected);
                    if selected["error"].is_string() {
                        p.panel(
                            "档案状态",
                            "LOCAL SLOT",
                            "此档位无法读取",
                            "当前档案保持不变，受损文件已保留。",
                        );
                        p.body(s(&selected["error"]));
                        return;
                    }
                    p.panel(
                        "切换档案",
                        "LOCAL SLOT",
                        "切换本地档位",
                        &slot_info(selected).0,
                    );
                    if !running {
                        p.primary(
                            &format!("slot/{}", self.selected),
                            "切换至此档位",
                            "swap",
                            "避免多个档位的对局与奖励相互影响。",
                        );
                    }
                }
            }
            _ => {
                let focused = if self.selected.is_empty() {
                    stage
                } else {
                    &self.selected
                };
                p.list(
                    if flow["finished"] == true {
                        "任务序列    /    战役完成"
                    } else {
                        "任务序列"
                    },
                    "没有关卡",
                    "请检查战役定义。",
                );
                for (i, o) in arr(&flow["stages"]).iter().enumerate() {
                    let id = s(&o["id"]);
                    let status = if o["unlocked"] != true {
                        "待解锁"
                    } else if id == stage && running {
                        "作战中"
                    } else if id == stage {
                        "当前关卡"
                    } else if o["completed"] == true {
                        "已通关"
                    } else {
                        "已解锁"
                    };
                    let title_text = format!(
                        "{:02}    {}{}{}",
                        i + 1,
                        o["volume"]
                            .as_str()
                            .filter(|s| !s.is_empty())
                            .map(|v| format!("{v} · "))
                            .unwrap_or_default(),
                        s(&o["title"]),
                        if o["tutorial"] == true {
                            "   ·   教学"
                        } else {
                            ""
                        }
                    );
                    p.row(
                        self,
                        id,
                        &title_text,
                        s(&o["objective"]),
                        status,
                        if o["completed"] == true {
                            "check"
                        } else if o["unlocked"] == true {
                            "navigate"
                        } else {
                            "shield"
                        },
                        s(&o["briefing"]),
                    );
                    if let Some(row) = p.rows.last_mut() {
                        row.active = id == focused;
                    }
                    if id != focused {
                        continue;
                    }
                    p.panel(
                        "作战简报",
                        &format!("MISSION   /   {:02}", i + 1),
                        s(&o["title"]),
                        s(&o["objective"]),
                    );
                    if o["unlocked"] == true {
                        briefing(p, flow, s(&o["map"]));
                    }
                    p.fact(
                        "地图",
                        s(&o["map"]).rsplit('/').next().unwrap_or(""),
                        s(&o["map"]),
                    );
                    p.fact(
                        "首通奖励",
                        &if o["completed"] == true {
                            "已领取".into()
                        } else {
                            format!("{} 补给", int(&o["reward"]))
                        },
                        "首次胜利自动领取，相同关卡重试不会重复获得。",
                    );
                    let mut body = s(&o["briefing"]).to_owned();
                    if let Some(ending) = flow["ending"]["title"].as_str() {
                        body = format!("战役结局  ·  {ending}\n\n{body}");
                    }
                    if o["completed"] == true
                        && flow["story"].as_object().is_some_and(|m| !m.is_empty())
                    {
                        body += "\n\n重玩将还原首次出战前的剧情，保留当前战役进度。";
                    }
                    if last["stage"] == id && !running {
                        p.ui.settlement = format!(
                            "上局{}    /    {} 帧    /    +{} 补给",
                            result(last),
                            int(&last["frames"]),
                            int(&last["reward"])
                        )
                        .into();
                        if matches!(s(&last["outcome"]), "lost" | "failed" | "interrupted") {
                            body = format!("{}\n\n{body}", s(&last["reason"]));
                        }
                    }
                    if o["unlocked"] != true {
                        if !arr(&o["requires"]).is_empty() {
                            body +=
                                &format!("\n\n需要通关\n{}", needs(o, "requires", &flow["stages"]));
                        }
                        for rule in arr(&o["when"]) {
                            let key = s(&rule["key"]);
                            let op = match s(&rule["op"]) {
                                "ne" => "≠",
                                "ge" => "≥",
                                "le" => "≤",
                                "gt" => ">",
                                "lt" => "<",
                                _ => "=",
                            };
                            let value = match rule["value"].as_bool() {
                                Some(true) => "是".into(),
                                Some(false) => "否".into(),
                                None => rule["value"].to_string(),
                            };
                            body += &format!(
                                "\n{} {op} {value}",
                                s(&flow["storyVariables"][key]["title"])
                            );
                        }
                    }
                    p.body(&body);
                    if !running && o["unlocked"] == true {
                        if id == stage {
                            if flow["canPlay"] == true {
                                p.primary(
                                    "flow/start",
                                    s(&flow["playLabel"]),
                                    "play",
                                    "进入本关，自动读取档位和难度，结束后验证结果再发放奖励。",
                                );
                            }
                            if flow["canAdvance"] == true {
                                p.action(
                                    "flow/next",
                                    "选择下一关",
                                    "right",
                                    "切换至下一张已解锁的地图，保留当前档案。",
                                );
                            }
                        } else {
                            p.primary(
                                &format!("flow/select/{id}"),
                                "选为当前关卡",
                                "check",
                                "更换当前地图和任务目标，准备好再开始对局。",
                            );
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
#[test]
fn briefing_action_targets_only_the_visible_mission() {
    use slint::Model;
    let mut desk = Desk::new();
    desk.page = "play".into();
    desk.slot = "default".into();
    desk.overview = json!({"flow":{
        "available":true, "stage":"a","canPlay":true,"playLabel":"Start",
        "stages":[{"id":"a","map":"project/a.map","unlocked":true},
                  {"id":"b","map":"project/b.map","unlocked":true},
                  {"id":"c","map":"project/c.map","unlocked":false}],
        "last":{"stage":"a","outcome":"won","frames":240,"reward":100}
    }});
    let view = |desk: &Desk| {
        let mut page = Page::default();
        desk.play_page(&mut page);
        page.for_player()
    };
    let key = |v: &WorkView| {
        assert_eq!(v.buttons.row_count(), 1);
        v.buttons.row_data(0).unwrap().key.to_string()
    };
    let first = view(&desk);
    assert_eq!(key(&first), "flow/start");
    assert!(first.settlement.contains("240") && first.settlement.contains("+100"));
    desk.selected = "b".into();
    let other = view(&desk);
    assert_eq!(key(&other), "flow/select/b");
    assert!(other.settlement.is_empty());
    assert_eq!(other.actions.row_data(0).unwrap().key, "flow/select/b");
    desk.selected = "c".into();
    let locked = view(&desk);
    assert_eq!(key(&locked), "section/play");
    assert_eq!(locked.actions.row_count(), 0);
    desk.sub = "profile".into();
    desk.selected = "second".into();
    assert_eq!(key(&view(&desk)), "section/play");
}
