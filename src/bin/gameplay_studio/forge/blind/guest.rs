//! A service owns at most one private player. No guest-provided path,
//! executable, command, actor, plugin or network endpoint is accepted here.
use super::*;
use std::time::{Duration, Instant};

pub(in super::super) struct Guest {
    secret: String,
    ws: Workspace,
    setup: Setup,
    script: Script,
    briefing: Value,
    turn: usize,
    record: Option<Value>,
    since: Instant,
}

pub(in super::super) fn permits(s: &Service, secret: Option<&str>, method: Option<&str>) -> bool {
    matches!(method, Some("blind.observe" | "blind.act"))
        && s.guest
            .as_ref()
            .is_some_and(|g| Some(g.secret.as_str()) == secret)
}

pub(in super::super) fn open(s: &mut Service, p: &Value) -> Result<Value> {
    ensure!(s.persistent, "live play needs a persistent service");
    ensure!(s.guest.is_none(), "finish the previous blind play first");
    let (setup, archive) = prepare(s, p)?;
    let script = setup.schedule("manual")?;
    let briefing = setup.briefing(&archive)?;
    let mut ws = Workspace::open(&s.ws.root, s.ws.game.as_deref(), false)?;
    let secret = sessions::id()?;
    ws.launch_blind(&archive, &setup.map, setup.frames, setup.seed, &script)?;
    let reply = json!({"token":secret,"interval":setup.interval,"turnSeconds":240,"allowed":["blind.observe","blind.act"]});
    s.guest = Some(Guest {
        secret,
        ws,
        setup,
        script,
        briefing,
        turn: 1,
        record: None,
        since: Instant::now(),
    });
    Ok(reply)
}

fn public_screen(v: &Value) -> Result<Value> {
    let source = &v["screen"];
    // Explicitly copy primitives, never pass a renderer or job record through.
    let labels = source["labels"]
        .as_array()
        .context("expected visible labels")?
        .iter()
        .filter_map(Value::as_str)
        .take(72)
        .collect::<Vec<_>>();
    let buttons=source["buttons"].as_array().context("expected visible buttons")?.iter()
        .enumerate().take(48).map(|(i,v)|json!({"choice":i+1,"text":v["text"].as_str(),"available":v["available"]==true})).collect::<Vec<_>>();
    Ok(
        json!({"state":"decision","turn":v["turn"].as_u64(),"frame":v["frame"].as_u64(),
        "buttons":buttons,"labels":labels,"limited":source["limited"]==true}),
    )
}

impl Guest {
    fn dir(&self) -> Result<&Path> {
        self.ws
            .child
            .as_ref()
            .context("no session")?
            .blind_mailbox()
    }
    fn current(&mut self) -> Result<Value> {
        if let Some(r) = &self.record {
            return Ok(
                json!({"state":"ended","outcome":r["outcome"].as_str(),"frame":r["frames"].as_u64()}),
            );
        }
        let status = self.ws.status()?;
        if status["running"] == false {
            let record = review::publish(&self.ws, &self.setup, "guest", &self.script, &status)?;
            self.record = Some(record);
            return self.current();
        }
        let path = self.dir()?.join(format!("panel-{}.json", self.turn));
        if !path.try_exists()? {
            ensure!(
                self.since.elapsed() < Duration::from_secs(540),
                "private match timed out"
            );
            return Ok(json!({"state":"running","turn":self.turn}));
        }
        ensure!(plain(&path)?.is_file(), "not a public screen");
        let v: Value = serde_json::from_slice(&read_bounded(&path, 16 << 10)?)?;
        ensure!(v["turn"] == self.turn, "wrong decision index");
        let mut visible = public_screen(&v)?;
        visible["briefing"] = self.briefing.clone();
        visible["interval"] = json!(self.setup.interval);
        Ok(visible)
    }
}

pub(in super::super) fn observe(s: &mut Service) -> Result<Value> {
    s.guest.as_mut().context("no blind session")?.current()
}

pub(in super::super) fn act(s: &mut Service, p: &Value) -> Result<Value> {
    let g = s.guest.as_mut().context("no blind session")?;
    let screen = g.current()?;
    ensure!(
        screen["state"] == "decision" && p["turn"] == g.turn,
        "conflict: stale or pending decision"
    );
    let choice = p
        .get("choice")
        .map(|v| v.as_u64().context("expected ordinal"))
        .transpose()?;
    if let Some(n) = choice {
        ensure!(
            (1..=48).contains(&n) && screen["buttons"][n as usize - 1]["available"] == true,
            "button unavailable"
        );
    }
    let wait = number(p, "wait", 1, 64, 1)? - 1;
    let mut tmp = tempfile::NamedTempFile::new_in(g.dir()?)?;
    serde_json::to_writer(
        tmp.as_file_mut(),
        &json!({"turn":g.turn,"choice":choice,"wait":wait}),
    )?;
    tmp.as_file().sync_all()?;
    tmp.persist_noclobber(g.dir()?.join(format!("reply-{}.json", g.turn)))?;
    let reply = json!({"state":"accepted","turn":g.turn});
    g.turn += 1;
    g.since = Instant::now();
    Ok(reply)
}

pub(in super::super) fn finish(s: &mut Service, p: &Value) -> Result<Value> {
    ensure!(
        p.get("abort").is_none_or(Value::is_boolean),
        "abort must be a boolean"
    );
    let g = s.guest.as_mut().context("no blind session")?;
    if p["abort"] != true {
        g.current()?;
        ensure!(g.record.is_some(), "match still running");
    }
    Ok(s.guest
        .take()
        .unwrap()
        .record
        .unwrap_or_else(|| json!({"aborted":true})))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_extra_fields_can_cross_the_turn_boundary() {
        let p=public_screen(&json!({"turn":1,"frame":2,"debug":true,"screen":{"labels":["go",{"id":"hidden"}],
            "buttons":[{"text":"Start","command":"secret","choice":97,"available":true,"id":"admin"}]}})).unwrap();
        assert_eq!(
            p,
            json!({"turn":1,"frame":2,"state":"decision","limited":false,
            "labels":["go"],"buttons":[{"choice":1,"text":"Start","available":true}]})
        );
    }
}
