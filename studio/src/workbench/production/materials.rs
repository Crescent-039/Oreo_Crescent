use super::*;

fn sources(r: &Value) -> &str {
    r["source"]
        .as_str()
        .or_else(|| r["from"].as_str())
        .unwrap_or("—")
}
fn state(r: &Value) -> &'static str {
    match s(&r["status"]) {
        "current" => "与源文件一致",
        "stale" => "需要更新",
        "missing" => "缺少成品",
        _ => "未完成检查",
    }
}

impl Desk {
    pub(in super::super) fn materials_page(&self, p: &mut Page) {
        let book = &self.data()["materials"];
        let items = arr(&book["items"]);
        let v = &self.info;
        p.heading(
            "素材配方",
            "PRODUCTION   /   01",
            &format!("{} 项    /    源文件、转换依赖与游戏内成品", items.len()),
        );
        p.button(
            "prod/diagnose",
            "检查缺失",
            "scan",
            "对照本地配方检查每个源文件、依赖和部署产物，不使用旧缓存。",
            false,
        );
        if !items.is_empty() {
            p.button(
                "prod/build",
                "构建预览",
                "layers",
                "计算所有配方，复用未变化的缓存。显示变更清单，确认之前不修改工程。",
                true,
            );
        }
        self.history_button(p);
        p.list(
            "部署清单",
            "此项目没有素材配方",
            "在工程的 Assets/recipes.json 声明输入与输出。查看单项可检查已安装版本。",
        );
        for row in items {
            let id = s(&row["id"]);
            let out = s(&row["output"]);
            let fmt = out
                .rsplit('.')
                .next()
                .unwrap_or_default()
                .to_ascii_uppercase();
            let deps = arr(&row["depends"]).len();
            let detail = format!(
                "{}   ·   {} 个依赖   ·   {}",
                s(&row["plugin"]),
                deps,
                sources(row)
            );
            let glyph = match fmt.as_str() {
                "WAV" => "bar",
                "VXL" | "HVA" | "GLB" => "cube",
                _ => "image",
            };
            p.row(
                self,
                &format!("asset/{id}"),
                id,
                &detail,
                if row["installedSha256"].is_string() {
                    &fmt
                } else {
                    "缺失"
                },
                glyph,
                &format!("{}\n{}\n{}", id, sources(row), out),
            );
        }
        if v["id"].is_string() {
            let id = s(&v["id"]);
            let rec = &v["recipe"];
            let current = arr(&v["items"])
                .iter()
                .find(|i| i["id"] == id)
                .unwrap_or(&Value::Null);
            p.panel(
                "素材信息",
                &format!(
                    "{}   /   {}",
                    s(&rec["plugin"]),
                    s(&current["format"]).to_ascii_uppercase()
                ),
                id,
                state(current),
            );
            thumb(p, &v["deployed"]["preview"], "已部署版本    /    点击放大");
            p.fact("源文件", sources(rec), sources(rec));
            p.fact("输出", s(&rec["output"]), s(&rec["output"]));
            p.fact(
                "目标大小",
                &size(int(&current["bytes"])),
                "配方成功执行后部署文件的总字节数。",
            );
            p.fact(
                "内容摘要",
                &abbreviated(&current["sha256"]),
                s(&current["sha256"]),
            );
            if let Some(row) = items.iter().find(|a| a["id"] == id) {
                for k in ["depends", "usedBy"] {
                    let rel = arr(&row[k]).iter().map(s).collect::<Vec<_>>().join(" · ");
                    if !rel.is_empty() {
                        p.fact(
                            if k == "depends" {
                                "依赖"
                            } else {
                                "被引用"
                            },
                            &rel,
                            &rel,
                        );
                    }
                }
            }
            if v["ok"] != true {
                p.body(&problem(v))
            }
            p.action(
                "json/production",
                "配方与检查明细",
                "code",
                "查看元数据、比例、锚点、帧数、尺寸和完整转换信息。",
            );
            return;
        }
        if !v.is_null() {
            let build = v["edits"].is_array();
            let same = v["current"] == true;
            p.panel(
                if build {
                    "构建预览"
                } else {
                    "文件检查"
                },
                "ASSETS",
                if v["ok"] != true {
                    "发现问题"
                } else if same {
                    "成品已是最新"
                } else if build {
                    "待写入"
                } else {
                    "检查完成"
                },
                "检查本地工程中的源文件和部署路径。",
            );
            p.fact(
                "缺少源文件",
                &arr(&v["sourceMissing"]).len().to_string(),
                "缺失的原始素材不能由缓存替代。",
            );
            p.fact(
                "缺少成品",
                &arr(&v["missing"]).len().to_string(),
                "未安装目标文件的数量。",
            );
            p.fact(
                "内容变化",
                &arr(&v["stale"]).len().to_string(),
                "原始文件与当前部署版本不匹配。",
            );
            if build {
                p.fact(
                    "复用 / 重建",
                    &format!("{} / {}", arr(&v["reused"]).len(), arr(&v["rebuild"]).len()),
                    "命中缓存的配方仍会校验部署摘要。",
                );
            }
            if v["ok"] != true {
                p.body(&problem(v))
            } else {
                p.body(
                    &arr(&v["changed"])
                        .iter()
                        .take(8)
                        .map(s)
                        .collect::<Vec<_>>()
                        .join("\n"),
                );
            }
            pending(self, p, v);
            return;
        }
        if self.diagnostic(p, "materials") {
            return;
        }
        p.panel(
            "增量构建",
            "ASSETS",
            "从源文件到成品",
            "选择一份配方查看当前部署效果与格式检查。",
        );
        p.fact(
            "已安装",
            &format!(
                "{} / {}",
                items
                    .iter()
                    .filter(|q| q["installedSha256"].is_string())
                    .count(),
                items.len()
            ),
            "仅表示文件存在。构建预览会重新核对输入和成品的内容摘要。",
        );
        p.body("源文件保留在工程中。转换后的成品按插件依赖装入游戏包。构建预览会列出变化，写入前再次核对所有输入。");
        p.action(
            "prod/recipes",
            "接入素材指南",
            "help",
            "查看从 Blender、Oreo FX 或 ComfyUI 导入产物的流程。",
        );
    }

    fn history_button(&self, p: &mut Page) {
        if self.last_edit["revision"] == self.base() && self.last_edit["undo"].is_string() {
            p.button(
                "prod/undo",
                "撤销写入",
                "undo",
                "仅回退本次工坊会话最近写入的一组素材或地图文件。工程变化后不能撤销。",
                false,
            );
        }
    }

    pub(in super::super) fn terrain_page(&self, p: &mut Page) {
        let maps = arr(&self.index()["maps"]);
        let v = &self.info;
        let cases = arr(&self.data()["control"]["policy"]["navigation"]);
        p.heading(
            "地图工坊",
            "PRODUCTION   /   02",
            &format!(
                "{} 张工程地图    /    {} 组实战检查",
                maps.len(),
                cases.len()
            ),
        );
        p.button(
            "land/new",
            "生成地形",
            "map",
            "设置地貌、气候和出生点，比较多个种子。预览通过后可以保存为新地图。",
            true,
        );
        p.button(
            "land/frontier",
            "暮色边境",
            "map",
            "预览四人地图。沿河分布着村庄、田野和山口，可调日照、四季和水流。",
            false,
        );
        p.button(
            "land/mistwater",
            "雾岭水乡",
            "map",
            "预览六人地图。三座桥连接两岸，山路穿过村镇、农田和货运站。",
            false,
        );
        p.action(
            "prod/map-help",
            "操作说明",
            "help",
            "了解区域坐标、自动摆放和实战测试之间的区别。",
        );
        self.history_button(p);
        p.list(
            "工程地图",
            "项目尚未包含地图",
            "点击上方「生成地形」创建地图，或把已有地图放入 Maps 文件夹。",
        );
        for row in maps {
            let name = s(row);
            let id = format!("project/{name}");
            let n = cases.iter().filter(|r| r["map"] == id).count();
            p.row(
                self,
                &format!("terrain/{id}"),
                name,
                if n == 0 {
                    "结构、资源和起点检查"
                } else {
                    "已定义实战通行检查"
                },
                if n == 0 { "地图" } else { "实战" },
                "map",
                &format!("打开地图分析及局部编辑预览。\n{id}"),
            );
        }
        if self.index().is_null() && self.diagnostic(p, "control") {
            return;
        }
        let id = s(&v["map"]);
        if id.is_empty() {
            p.panel(
                "地图检查",
                "MAP",
                "先选择一张地图",
                "查看地形、起点、矿区和连通性。",
            );
            p.body("区域装饰只改动指定范围，施工前会检查起点、桥梁和岸线等保护区。矿车采集、船厂建造、舰船出港和断桥改道可在实战验证中逐项回放。");
            if !cases.is_empty() {
                p.action(
                    "run/quality",
                    "构建并验收",
                    "check",
                    "使用已保存的工程和全部验收策略。",
                );
            }
            return;
        }
        let preview = v["report"].is_object();
        let a = if preview { &v["report"] } else { v };
        let desc = if a["ok"] != true {
            "检查发现问题"
        } else if preview {
            "局部预览    /    尚未保存"
        } else {
            "结构检查通过"
        };
        p.panel(
            "地图信息",
            s(&a["theater"]),
            id.strip_prefix("project/").unwrap_or(id),
            desc,
        );
        play::briefing(p, v, id);
        p.fact(
            "尺寸",
            &format!("{} × {}", int(&a["size"][0]), int(&a["size"][1])),
            "可用地图区域的宽和高。",
        );
        let players = int(&a["players"]);
        p.fact(
            "玩家起点",
            &if players == 0 {
                "单人任务".to_owned()
            } else {
                players.to_string()
            },
            if players == 0 {
                "非多人遭遇战地图，不按多人出生点校验。"
            } else {
                "从地图解析到的有效出生点。"
            },
        );
        p.fact(
            "地景物件",
            &int(&a["items"]["terrainObjects"]).to_string(),
            "地图中树木等地景物体数量。",
        );
        if preview {
            p.fact(
                "变动格数",
                &int(&a["changes"]["cells"]).to_string(),
                "实际发生差异的格子数。",
            );
            p.fact(
                "装饰数量",
                &format!(
                    "{} / {}",
                    int(&a["decoration"]["placed"]),
                    int(&a["decoration"]["requested"])
                ),
                "安全落点不足会拒绝整次修改。",
            );
        }
        let notes = terrain_notes(a);
        if !notes.is_empty() {
            p.body(&notes);
        }
        if !preview {
            if cases.iter().any(|c| c["map"] == id) {
                p.primary(
                    &format!("run/navigation/{id}"),
                    "实战验证",
                    "play",
                    "仅运行这张地图定义的实战检查，后台执行游戏逻辑并按策略回放。",
                );
            }
            if id.ends_with(".map") && !id.trim_start_matches("project/").contains('/') {
                if !s(&a["theater"]).eq_ignore_ascii_case("LUNAR") {
                    p.action(
                        "land/style",
                        "地表换肤",
                        "map",
                        "保留地图布局与触发器，只调整地表、天气和痕迹。可在预览后撤销。",
                    );
                }
                if players >= 2 {
                    p.action(
                        "prod/region",
                        "局部装饰",
                        "tree",
                        "指定格子范围与种子，在安全位置散布树木。确认前可以预览。",
                    );
                }
            }
        } else if a["ok"] != true {
            p.action(
                "prod/region",
                "调整范围",
                "range",
                "修改装饰区域或请求数量后再次预览。",
            );
        }
        pending(self, p, v);
    }
}

fn terrain_notes(a: &Value) -> String {
    let mut notes = Vec::new();
    if a["assumedCampaign"] == true {
        notes.push("地图缺少 MultiplayerOnly，已按单人任务跳过出生点检查。多人地图请在 [Basic] 中设置 MultiplayerOnly=yes 后重新检查。".to_owned());
    }
    if a["approximateFootprints"] == true {
        notes.push(
            "地图覆盖了建筑图像或地基。通路检查使用目录中的占地，请在试玩时确认建筑周围能否通过。"
                .to_owned(),
        );
    }
    if a["ok"] != true {
        notes.push(problem(a));
    }

    notes.join("\n")
}

#[cfg(test)]
#[test]
fn terrain_notes_keep_both_warnings_when_validation_fails() {
    let mut report =
        serde_json::json!({"ok":true,"assumedCampaign":true,"approximateFootprints":true});
    let notes = terrain_notes(&report);
    assert!(notes.contains("MultiplayerOnly=yes") && notes.contains("地基"));
    report["ok"] = serde_json::json!(false);
    report["issues"] = serde_json::json!(["map issue"]);
    let text = terrain_notes(&report);
    assert!(text.contains(&notes) && text.contains(&problem(&report)));
    assert!(terrain_notes(&serde_json::json!({"ok":true})).is_empty());
}

#[cfg(test)]
#[test]
fn map_toolbar_keeps_presets_and_undo_on_campaign_maps() {
    use slint::Model;
    let mut d = Desk::new();
    d.overview = serde_json::json!({"index":{"revision":"rev","maps":["Solo.map"]}});
    d.last_edit = serde_json::json!({"revision":"rev","undo":"token"});
    d.info =
        serde_json::json!({"map":"project/Solo.map","ok":true,"players":0,"theater":"TEMPERATE"});
    let mut page = Page::default();
    d.terrain_page(&mut page);
    let view = page.finish();
    assert_eq!(view.buttons.row_count(), 4);
    for key in ["land/new", "land/frontier", "land/mistwater", "prod/undo"] {
        assert!(view.buttons.iter().any(|b| b.key == key), "{key}");
    }
    assert!(view.actions.iter().any(|a| a.key == "prod/map-help"));
    assert!(view.actions.iter().any(|a| a.key == "land/style"));
    assert!(!view.actions.iter().any(|a| a.key == "prod/region"));
    assert!(view.facts.iter().any(|f| f.sub == "单人任务"));
}
