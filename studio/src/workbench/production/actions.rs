use super::*;

fn region(text: &str) -> Result<[u32; 6]> {
    let parts = text
        .split(|c: char| c.is_whitespace() || matches!(c, ',' | '，' | '、'))
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>();
    ensure!(
        parts.len() == 6,
        "请输入六个整数，依次为 X、Y、宽、高、数量和种子。"
    );
    let mut out = [0u32; 6];
    for (v, s) in out.iter_mut().zip(parts) {
        *v = s.parse().context("坐标和参数应为非负整数")?;
    }
    let [_, _, w, h, count, seed] = out;
    ensure!(
        w > 0 && h > 0 && w.saturating_mul(h) <= 65536,
        "区域尺寸应为正且总面积不超过 65536 格。"
    );
    ensure!(
        (1..=512).contains(&count) && seed <= 65535,
        "树木为 1 至 512 棵，种子为 0 至 65535。"
    );
    Ok(out)
}
impl Desk {
    pub(in super::super) fn production_select(&mut self, w: &Editor, key: &str) -> Result<()> {
        let (kind, id) = key.split_once('/').context("无效条目")?;
        if kind == "biome" {
            return self.select_biome(w, id);
        }
        if matches!(kind, "line" | "gate") {
            self.selected = key.into();
            w.invoke_desk_side();
            return Ok(());
        }
        self.select(key, w);
        match kind {
            "proof" => self.call("production.report", json!({"receipt":id})),
            "goal" => self.call("director.context", json!({"id":id})),
            "asset" => self.call("production.asset", json!({"id":id})),
            "terrain" => self.call("production.map", json!({"id":id,"base":self.base()})),
            _ => bail!("请重新选择当前列表中的条目。"),
        }
    }

    pub(in super::super) fn quality_steps(&self) -> Result<Vec<Value>> {
        let control = &self.data()["control"];
        ensure!(
            control["revision"] == self.base(),
            "验收配置无法读取或工程已变化，请刷新。"
        );
        let mut args = json!({"id":"$build"});
        if control["needBaseline"] == true && !control["policy"]["baseline"].is_string() {
            ensure!(
                !self.proof_base.is_empty(),
                "本项目的验收策略要求与基准比较，请先选择一份通过的验收报告作为比较起点。"
            );
            args["baseline"] = json!(self.proof_base);
        }
        Ok(vec![
            json!({"method":"pack.build"}),
            json!({"method":"quality.run","params":args}),
        ])
    }
}

impl Studio {
    pub(in super::super) fn production_action(&mut self, w: &Editor, action: &str) -> Result<()> {
        let (op, arg) = action.split_once('/').unwrap_or((action, ""));
        let d = &mut self.desk;
        match op{
            "reset"|"pin"=>{
                if op=="pin"{
                    d.proof_base=d.info["receipt"].as_str().context("请先选择一份验收记录。")?.into();
                    w.set_feedback("已标记比较起点，打开另一份报告即可比较。".into());
                }
                d.select("",w);
                d.reload=true;
                w.invoke_desk_first();
            }
            "unpin"=>d.proof_base.clear(),
            "open"=>{
                d.navigate("production","quality",w);
                d.production_select(w,&format!("proof/{arg}"))?;
            }
            "summary"=>{d.selected.clear();w.invoke_desk_side();}
            "verify"=>d.call("quality.check",json!({"receipt":d.info["receipt"]}))?,
            "diff"=>d.call("quality.compare",json!({"before":d.proof_base,"after":d.info["receipt"]}))?,
            "seal"=>d.call("quality.seal",json!({"base":d.base(),"receipt":d.info["receipt"]}))?,
            "context"=>d.call("director.context",json!({"id":d.info["id"]}))?,
            "brief"=>{let body=s(&d.info["brief"]).to_owned();self.message(w,"交接简报",&body);}
            "build"=>{
                d.select("",w);
                d.call("production.build",json!({"base":d.base()}))?;
                w.set_feedback("正在核对依赖和增量构建结果".into());
            }
            "diagnose"=>{
                d.select("",w);
                d.call("asset.diagnose",json!({}))?;
            }
            "region"=>{
                ensure!(d.info["base"]==d.base() && d.info["map"].is_string(),"地图已变化，请重新选择。");
                let old=&d.info["report"];
                let values=if let [x,y,width,height]=arr(&old["region"]){
                    format!("{x} {y} {width} {height} {} {}",old["decoration"]["requested"],old["seed"])
                }else{String::new()};
                self.modal(w,"text","prod-region","预览区域装饰","依次输入左上角 X、Y、宽度、高度、树木数量和种子，用空格分隔。示例 50 76 17 17 8 321","生成预览",vec![]);
                w.set_answer(values.into());
            }
            "undo"=>{
                ensure!(d.last_edit["revision"]==d.base(),"只能撤销本次会话中未被后续编辑覆盖的版本。");
                self.modal(w,"message","prod-undo","撤销上一次写入","将恢复上一次写入之前的素材或地图。磁盘文件有变化时自动停止。","撤销写入",vec![]);
            }
            "apply"=>{
                ensure!(d.info["base"]==d.base() && d.info["candidate"].is_string(),"项目版本已变化，请重新预览。");
                let files=arr(&d.info["files"]).iter().take(18).map(|f|s(&f["path"])).collect::<Vec<_>>().join("\n");
                let prompt=format!("将检查并写入 {} 个文件。仅更新已预览的工程内容，完成后可撤销。\n\n{}",arr(&d.info["files"]).len(),files);
                self.modal(w,"message","prod-apply","确认工程改动",&prompt,"检查并写入",vec![]);
            }
            "agents"=>self.message(w,"接入 AI 协作","1  使用本机工坊服务的 director.create 将目标和验收条件拆为任务。\n2  每位成员用自己的身份领取任务并提交候选。可随时用 director.context 接续进展。\n3  合并检查冲突，运行验收。独立复核后才执行写入。\n\n工坊仅展示协作状态。请勿把密钥粘贴到留言或简报。参阅 docs/zh-CN/forge-director.md。"),
            "recipes"=>self.message(w,"接入素材","1  Blender、Oreo FX 或 ComfyUI 在本地导出成品，放入工程的 Assets 源文件目录。\n2  用 tools.forge_assets 整理输入，并在 Assets/recipes.json 指定输出位置及转换规则。\n3  点击构建预览，核对依赖和变化清单，再确认写入。参阅 docs/zh-CN/forge-assets.md。"),
            "map-help"=>self.message(w,"地图验证","点击「生成地形」选择风格、设置参数并比较种子。选中已有地图后，用「地表换肤」更新材质和天气。两种操作都会先预览。\n\n选择工程地图查看静态报告。局部装饰使用游戏地图格坐标，自动避开保护区。只有 Maps 根目录的 .map 支持直接写回。\n\n在 Quality.json 的 navigation 中定义实际指令。选中已配置的地图后点实战验证即可单独运行，无需每次构建整个项目。参阅 docs/zh-CN/forge-cartography.md。"),
            _=>bail!("请选择当前页面提供的操作。")
        }
        Ok(())
    }

    pub(in super::super) fn production_confirm(&mut self, id: &str, text: &str) -> Result<()> {
        let d = &mut self.desk;
        ensure!(
            self.base == self.project && !self.running,
            "请先保存草稿并结束当前试玩。"
        );
        match id{
            "prod-region"=>{
                let [x,y,w,h,n,seed]=region(text)?;
                d.call("production.decorate",json!({"base":d.info["base"],"map":d.info["map"],"region":[x,y,w,h],"style":"scatter","count":n,"seed":seed}))
            }
            "prod-apply"=>d.call("production.publish",json!({"base":d.info["base"],"edits":d.info["edits"],"candidate":d.info["candidate"]})),
            "prod-undo"=>d.call("project.undo",json!({"base":d.last_edit["revision"],"undo":d.last_edit["undo"]})),
            _=>bail!("请重新打开操作。")
        }
    }

    pub(in super::super) fn production_result(
        &mut self,
        w: &Editor,
        q: &Request,
        v: &Value,
        fresh: bool,
    ) {
        let d = &mut self.desk;
        match q.method.as_str() {
            "production.publish" if v["saved"] != true => {
                let text = compact(&pretty(v), 2400);
                self.message(w, "检查未通过，未写入工程", &text);
            }
            "production.publish" | "project.undo" => {
                let undo = q.method == "project.undo";
                d.last_edit = if undo {
                    Value::Null
                } else {
                    v["transaction"].clone()
                };
                d.reload = true;
                if fresh {
                    d.select("", w);
                }
                let clean = self.project == self.base && !self.typing && w.get_desk();
                let next = &v["document"];
                if clean
                    && next["revision"].is_string()
                    && next["revision"] != self.base["revision"]
                {
                    self.base = next.clone();
                    self.project = next.clone();
                    self.undo.clear();
                    self.redo.clear();
                    self.reset();
                }
                w.set_feedback(
                    if undo {
                        "已恢复写入前的项目"
                    } else {
                        "已写入工程    ·    可在素材或地图页撤销"
                    }
                    .into(),
                );
            }
            "quality.seal" => {
                self.message(
                    w,
                    "已通过复核并生成本地 ZIP",
                    &format!(
                        "{}\n\n{}\n\nSHA-256\n{}",
                        s(&v["path"]),
                        size(int(&v["bytes"])),
                        s(&v["sha256"])
                    ),
                );
            }
            "quality.check" if fresh => {
                d.info["rechecked"] = json!(true);
                w.set_feedback(
                    "通过复核    ·    运行环境、原始输入、成品包和留存证据均一致".into(),
                );
            }
            _ if fresh => {
                d.info = v.clone();
                if q.method == "quality.compare" {
                    d.selected.clear();
                    w.invoke_desk_first();
                }
                if matches!(q.method.as_str(), "production.build" | "production.decorate" | "production.landscape") {
                    w.set_feedback(
                        if v["ok"] == true {
                            "预览完成    ·    尚未修改项目"
                        } else {
                            "未通过检查    ·    已保留原项目"
                        }
                        .into(),
                    );
                }
                w.invoke_desk_side();
            }
            _ => {}
        }
    }
}

#[test]
fn decoration_input_requires_complete_bounded_integers() {
    assert_eq!(
        region("50，76,17 17 8 321").unwrap(),
        [50, 76, 17, 17, 8, 321]
    );
    for s in [
        "50 76",
        "1 0 0 0 2 4",
        "1 1 2 2 5 65536",
        "50 76 500 500 5 1",
        "0 3 4 5 1024 3",
        "-3 0 1 1 1 0",
    ] {
        assert!(region(s).is_err());
    }
}
