//! Standalone menu for a compiled campaign. Only flow messages cross this
//! boundary. Reuse Studio's mission and equipment projection, never its editor.
use super::*;

struct Menu<H> {
    desk: Desk,
    host: H,
    request: Option<String>,
    poll_at: Instant,
}

impl<H: FnMut(Value) -> Result<Value>> Menu<H> {
    fn draw(&self, w: &CampaignWindow) {
        let mut p = Page::default();
        let flow = self.desk.flow();
        if flow.is_null() {
            p.heading(
                "读取战役中",
                "OREO   /   CAMPAIGN",
                "正在检查本机档案与关卡",
            );
        } else {
            self.desk.play_page(&mut p);
        }
        let slot = if self.desk.slot.is_empty() {
            "档位一"
        } else {
            super::play::slot_title(&self.desk.slot)
        };
        let cleared = int(&flow["cleared"]);
        let total = arr(&flow["stages"]).len();
        w.set_profile(format!("{slot}     /     {cleared} 关已完成").into());
        w.set_progress(cleared as f32 / total.max(1) as f32);
        w.set_busy(self.request.is_some());
        w.set_work(p.for_player());
    }
    fn send(&mut self, w: &CampaignWindow, method: &str, params: Value) -> Result<()> {
        ensure!(self.request.is_none(), "上个操作尚未完成");
        let answer = (self.host)(json!({"method":method,"params":params,
            "focus":self.desk.focused_stage()}))?;
        ensure!(answer["queued"] == true, "无法读取战役状态");
        self.request = Some(method.into());
        w.set_busy(true);
        if method == "flow.start" {
            w.set_message("正在以当前难度和装备进入关卡…".into());
        }
        Ok(())
    }
    fn refresh(&mut self, w: &CampaignWindow) -> Result<()> {
        self.send(w, "flow.status", json!({"slot":self.desk.slot}))
    }
    fn act(&mut self, w: &CampaignWindow, cmd: &str, key: &str) -> Result<()> {
        if self.request.is_some() {
            return Ok(());
        }
        match cmd {
            "sub" => {
                let changed = !self.desk.focused_stage().is_empty();
                self.desk.sub = key.into();
                self.desk.selected.clear();
                w.invoke_reset_list();
                w.invoke_reset_panel();
                if changed || key == "profile" {
                    self.draw(w);
                    return self.refresh(w);
                }
            }
            "select" => {
                self.desk.selected = key.into();
                w.invoke_reset_panel();
                if !self.desk.focused_stage().is_empty() {
                    self.draw(w);
                    return self.refresh(w);
                }
            }
            "do" if key == "section/play" => return self.act(w, "sub", "stages"),
            "do" if key == "refresh" => return self.refresh(w),
            "do" if key.starts_with("slot/") => {
                self.desk.slot = key[5..].into();
                self.desk.overview = Value::Null;
                self.desk.selected.clear();
                self.desk.sub.clear();
                w.invoke_reset_list();
                self.draw(w);
                return self.refresh(w);
            }
            "do" if key.starts_with("flow/") => {
                let (action, id) = key[5..].split_once('/').unwrap_or((&key[5..], ""));
                let flow = self.desk.flow();
                ensure!(
                    flow["running"] != true && flow["version"].is_string(),
                    "请等待当前对局结束"
                );
                let mut p = json!({"slot":self.desk.slot,"version":flow["version"]});
                if action == "start" {
                    ensure!(flow["canPlay"] == true, "无法启动当前关卡");
                    p["size"] = json!(appearance::size(w.global::<LaunchDisplay>()));
                    return self.send(w, "flow.start", p);
                }
                p["action"] = json!(action);
                if !id.is_empty() {
                    p["id"] = json!(id);
                }
                if matches!(action, "next" | "select") {
                    self.desk.sub.clear();
                    self.desk.selected.clear();
                    w.invoke_reset_list();
                }
                return self.send(w, "flow.change", p);
            }
            _ => return Ok(()),
        }
        self.draw(w);
        Ok(())
    }
    fn poll(&mut self, w: &CampaignWindow) -> Result<()> {
        if self.request.is_none() {
            if self.desk.flow()["running"] == true && Instant::now() >= self.poll_at {
                self.refresh(w)?;
            }
            return Ok(());
        }
        let out = (self.host)(Value::Null)?;
        if out.is_null() {
            return Ok(());
        }
        let method = self.request.take().context("缺少战役返回信息")?;
        w.set_busy(false);
        if let Some(error) = out["error"].as_str() {
            if method == "flow.status" {
                self.desk.overview = json!({"flow":{"error":error}});
                self.desk.selected.clear();
                self.draw(w);
            } else {
                self.refresh(w)?;
            }
            bail!("{error}")
        }
        let v = &out["value"];
        if let Some(slot) = v["slot"].as_str() {
            self.desk.slot = slot.into();
        }
        let before = self.desk.flow();
        let done = before["running"] == true && v["running"] != true;
        let same = before == v;
        if done {
            self.desk.sub.clear();
            self.desk.selected.clear();
            w.invoke_reset_list();
        }
        self.poll_at = Instant::now() + Duration::from_millis(600);
        if !same {
            self.desk.overview = json!({"flow":v});
            self.draw(w);
        }
        let msg = if v["error"].is_string() {
            "当前进度读取失败，可以选择其他档位".to_owned()
        } else if let Some(warning) = v["preferenceWarning"].as_str() {
            warning.to_owned()
        } else if v["running"] == true {
            "任务进行中    ·    战斗结束后自动结算，关闭此菜单不会丢失战报".to_owned()
        } else if done {
            format!(
                "{}    ·    +{} 补给",
                s(&v["last"]["reason"]),
                int(&v["last"]["reward"])
            )
        } else if method == "flow.change" {
            "档位已更新    ·    进度保存在本机".into()
        } else {
            or(
                &v["subtitle"],
                "已载入本机档案    ·    只有首次通关可领取奖励",
            )
            .into()
        };
        w.set_message(msg.into());
        Ok(())
    }
}

pub fn play_campaign(host: impl FnMut(Value) -> Result<Value> + 'static) -> Result<()> {
    let (w, _poll) = create_campaign(host)?;
    crate::appearance::install(w.global::<crate::Theme>());
    appearance::install_resolution(w.global::<LaunchDisplay>());
    w.run()?;
    Ok(())
}

pub(crate) fn create_campaign(
    host: impl FnMut(Value) -> Result<Value> + 'static,
) -> Result<(CampaignWindow, slint::Timer)> {
    let w = CampaignWindow::new()?;
    let mut desk = Desk::new();
    desk.page = "play".into();
    let mut menu = Menu {
        desk,
        host,
        request: None,
        poll_at: Instant::now(),
    };
    menu.draw(&w);
    menu.refresh(&w)?;
    let state = Rc::new(RefCell::new(menu));
    let weak = w.as_weak();
    let ui = state.clone();
    w.on_action(move |cmd, key| {
        if let Some(w) = weak.upgrade()
            && let Ok(mut m) = ui.try_borrow_mut()
            && let Err(e) = m.act(&w, &cmd, &key)
        {
            w.set_message(format!("{e:#}").into());
        }
    });
    let poll = slint::Timer::default();
    let weak = w.as_weak();
    poll.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(115),
        move || {
            if let Some(w) = weak.upgrade()
                && let Ok(mut m) = state.try_borrow_mut()
                && let Err(e) = m.poll(&w)
            {
                w.set_message(format!("{e:#}").into());
            }
        },
    );
    Ok((w, poll))
}
