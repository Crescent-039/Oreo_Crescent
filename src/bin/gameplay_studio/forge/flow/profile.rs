//! Persistent progress belongs to the coordinator. The game receives a fresh
//! projection of the loadout and can only produce a normal single-match report.
use super::*;
use definition::{Campaign, Item, Kind, Stage, Stats};
use serde::Serialize;

#[derive(Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum Screen {
    Menu,
    Tutorial,
    Briefing,
    Battle,
    Result,
    Complete,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Profile {
    schema: u8,
    campaign: String,
    season: u16,
    slot: String,
    sequence: u64,
    screen: Screen,
    pub stage: String,
    difficulty: String,
    // Record actual prices and rewards. An author's later balance change
    // must never retroactively give or take credits.
    #[serde(default, skip_serializing_if = "story::Timeline::empty")]
    timeline: story::Timeline,
    completed: BTreeMap<String, u32>,
    owned: BTreeMap<String, u32>,
    equipped: Option<String>,
    active: Option<Attempt>,
    last: Option<Receipt>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Attempt {
    ticket: String,
    revision: String,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Receipt {
    ticket: String,
    revision: String,
    stage: String,
    difficulty: String,
    outcome: Outcome,
    frames: u64,
    reward: u32,
    first_clear: bool,
    reason: String,
}

#[derive(Serialize, Deserialize, Copy, Clone, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(super) enum Outcome {
    Won,
    Lost,
    Quit,
    Draw,
    Failed,
    Interrupted,
}

pub(super) struct ResultData {
    pub outcome: Outcome,
    pub frames: u64,
    pub story: Vec<i32>,
    pub reason: String,
}

impl Profile {
    pub fn new(c: &Campaign, slot: &str) -> Self {
        Self {
            schema: 1,
            campaign: c.id.clone(),
            season: c.season,
            slot: slot.into(),
            sequence: 0,
            screen: Screen::Menu,
            stage: c.stages[0].id.clone(),
            difficulty: c.difficulties[0].id.clone(),
            timeline: Default::default(),
            completed: BTreeMap::new(),
            owned: BTreeMap::new(),
            equipped: None,
            active: None,
            last: None,
        }
    }
    pub(super) fn summary(&self, c: &Campaign) -> Result<Value> {
        Ok(
            json!({"slot":self.slot,"empty":self.sequence==0,"stage":self.stage,
            "title":c.stage(&self.stage)?.title,"difficulty":c.difficulty(&self.difficulty)?.title,
            "cleared":self.completed.len(),"total":c.stages.len(),"credits":self.credits()?,
            "running":self.running(),"last":self.last.as_ref().map(|r| r.outcome)}),
        )
    }

    pub fn version(&self, revision: &str) -> Result<String> {
        Ok(content::digest([
            revision.as_bytes(),
            &serde_json::to_vec(self)?,
        ]))
    }
    pub fn running(&self) -> bool {
        self.active.is_some()
    }
    pub(super) fn replace_with(&mut self, mut target: Self) -> Result<()> {
        target.sequence = self.sequence;
        target.advance()?;
        *self = target;
        Ok(())
    }
    fn credits(&self) -> Result<u32> {
        let income: u64 = self.completed.values().copied().map(u64::from).sum();
        let total: u64 = self.owned.values().copied().map(u64::from).sum();
        ensure!(
            total <= income && income <= 128_000_000,
            "invalid flow ledger"
        );
        Ok((income - total) as u32)
    }
    fn finished(&self, c: &Campaign) -> bool {
        self.completed.len() == c.stages.len()
            || c.stages
                .iter()
                .any(|s| s.finale && self.completed.contains_key(&s.id))
    }
    fn unlocked(&self, c: &Campaign, s: &Stage) -> bool {
        s.requires
            .as_ref()
            .is_some_and(|deps| deps.iter().all(|k| self.completed.contains_key(k)))
            && (self.completed.contains_key(&s.id)
                || (!self.finished(c)
                    && (s.when.is_empty()
                        || self
                            .timeline
                            .values(c, None)
                            .is_ok_and(|v| story::matches(&s.when, &v)))))
    }
    fn prerequisites(&self, i: &Item) -> bool {
        i.requires.iter().all(|k| self.completed.contains_key(k))
            && i.needs.iter().all(|k| self.owned.contains_key(k))
    }
    fn next<'c>(&self, c: &'c Campaign) -> Option<&'c Stage> {
        c.stages
            .iter()
            .find(|s| self.unlocked(c, s) && !self.completed.contains_key(&s.id))
    }
    fn can_retry(&self) -> bool {
        self.last
            .as_ref()
            .is_some_and(|r| r.stage == self.stage && r.outcome != Outcome::Won)
    }
    fn valid_gear(&self, c: &Campaign, id: &str) -> Result<()> {
        ensure!(
            c.item(id)?.kind == Kind::Gear && self.owned.contains_key(id),
            "gear not owned: {id}"
        );
        Ok(())
    }
    pub fn validate(&self, c: &Campaign, slot: &str) -> Result<()> {
        ensure!(
            self.schema == 1
                && self.campaign == c.id
                && self.season == c.season
                && self.slot == slot,
            "flow profile belongs to another campaign or slot"
        );
        ensure!(
            (self.screen == Screen::Battle) == self.running(),
            "invalid flow session"
        );
        self.timeline.validate(c, &self.completed)?;
        ensure!(self.unlocked(c, c.stage(&self.stage)?), "locked stage");
        c.difficulty(&self.difficulty)?;
        for (id, reward) in &self.completed {
            ensure!(
                *reward <= 1_000_000 && self.unlocked(c, c.stage(id)?),
                "invalid clear {id}"
            );
        }
        for id in self.owned.keys() {
            ensure!(self.prerequisites(c.item(id)?), "ineligible item {id}");
        }
        if let Some(id) = &self.equipped {
            self.valid_gear(c, id)?;
        }
        self.credits()?;
        Ok(())
    }
    fn active_item(&self, i: &Item) -> bool {
        match i.kind {
            Kind::Upgrade => self.owned.contains_key(&i.id),
            Kind::Gear => self.equipped.as_ref() == Some(&i.id),
        }
    }
    fn stats(&self, c: &Campaign) -> Result<Stats> {
        let mut totals = c.stage(&self.stage)?.stats.clone();
        let additional = std::iter::once(&c.difficulty(&self.difficulty)?.stats).chain(
            c.items
                .iter()
                .filter(|i| self.active_item(i))
                .map(|i| &i.stats),
        );
        for stats in additional {
            for (k, v) in stats {
                // At most 66 bounded terms can contribute to each stat.
                *totals.entry(k.clone()).or_default() += v;
            }
        }
        Ok(totals)
    }
    pub fn context(&self, c: &Campaign) -> Result<Value> {
        let flags = |map: &BTreeMap<String, u32>| {
            map.keys()
                .cloned()
                .map(|id| (id, true))
                .collect::<BTreeMap<_, _>>()
        };
        let mut value = json!({
           "campaign":c.id,"season":c.season,"stage":self.stage,"difficulty":self.difficulty,
           "tutorial":c.stage(&self.stage)?.tutorial,"level":1+self.completed.len(),
           "credits":self.credits()?,"completed":flags(&self.completed),"owned":flags(&self.owned),"stats":self.stats(c)?,
           "replay":self.completed.contains_key(&self.stage)
        });
        if !c.story.variables.is_empty() {
            value["story"] = json!(self.timeline.values(c, Some(&self.stage))?);
        }
        // The plugin SDK forbids null. Missing gear is simply absent.
        if let Some(id) = &self.equipped {
            value["equipped"] = json!(id);
        }
        Ok(value)
    }

    fn show(&mut self, s: &Stage) {
        self.stage = s.id.clone();
        self.screen = if s.tutorial {
            Screen::Tutorial
        } else {
            Screen::Briefing
        };
    }
    pub fn change(&mut self, c: &Campaign, p: &Value) -> Result<()> {
        ensure!(!self.running(), "conflict: flow battle active");
        let action = field(p, "action")?;
        let id = if matches!(action, "select" | "difficulty" | "buy" | "equip") {
            field(p, "id")?
        } else {
            ensure!(p.get("id").is_none(), "action {action} takes no id");
            ""
        };
        match action {
            "select" => {
                let stage = c.stage(id)?;
                ensure!(self.unlocked(c, stage), "stage locked: {id}");
                self.show(stage);
            }
            "difficulty" => self.difficulty = c.difficulty(id)?.id.clone(),
            "buy" => {
                let item = c.item(id)?;
                ensure!(!self.owned.contains_key(id), "already owned: {id}");
                ensure!(self.prerequisites(item), "item locked: {id}");
                ensure!(self.credits()? >= item.cost, "insufficient credits");
                self.owned.insert(id.into(), item.cost);
            }
            "equip" => {
                self.valid_gear(c, id)?;
                self.equipped = Some(id.into());
            }
            "unequip" => self.equipped = None,
            "menu" => self.screen = Screen::Menu,
            "continue" => self.show(c.stage(&self.stage)?),
            "next" => {
                ensure!(
                    self.completed.contains_key(&self.stage),
                    "finish this stage first"
                );
                let stage = self.next(c).context("campaign complete")?;
                self.show(stage);
            }
            "retry" => {
                ensure!(self.can_retry(), "no retry available");
                self.show(c.stage(&self.stage)?);
            }
            _ => bail!("unknown campaign action: {action}"),
        }
        self.advance()
    }
    fn advance(&mut self) -> Result<()> {
        self.sequence = self
            .sequence
            .checked_add(1)
            .context("profile sequence exhausted")?;
        Ok(())
    }
    pub fn begin(&mut self, revision: &str) -> Result<String> {
        ensure!(!self.running(), "conflict: flow battle active");
        let mut random = [0; 32];
        getrandom::fill(&mut random).map_err(|_| anyhow!("unable to allocate match ID"))?;
        let ticket = digest_hex(random);
        self.active = Some(Attempt {
            ticket: ticket.clone(),
            revision: revision.to_owned(),
        });
        self.screen = Screen::Battle;
        self.advance()?;
        Ok(ticket)
    }

    /// Only a receipt for the in-flight ticket can settle this attempt.
    pub fn finish(&mut self, c: &Campaign, ticket: &str, result: ResultData) -> Result<()> {
        let stage = c.stage(&self.stage)?;
        let active = self.active.as_ref().context("flow has no active battle")?;
        ensure!(active.ticket == ticket, "conflict: wrong flow ticket");
        let first_clear =
            result.outcome == Outcome::Won && !self.completed.contains_key(&self.stage);
        let reward = if first_clear { stage.reward } else { 0 };
        if first_clear {
            self.timeline.record(c, &self.stage, result.story)?;
            self.completed.insert(self.stage.clone(), reward);
        }
        self.last = Some(Receipt {
            ticket: ticket.to_owned(),
            revision: active.revision.clone(),
            stage: self.stage.clone(),
            difficulty: self.difficulty.clone(),
            outcome: result.outcome,
            frames: result.frames,
            reward,
            first_clear,
            reason: result.reason.chars().take(512).collect(),
        });
        self.active = None;
        self.screen = if result.outcome == Outcome::Won && self.finished(c) {
            Screen::Complete
        } else {
            Screen::Result
        };
        self.advance()
    }
    /// A crash after launching may leave a game running. Without its process
    /// handle we cannot verify the exit code, so it is never granted a reward.
    pub fn interrupted(&mut self, c: &Campaign) -> Result<()> {
        if let Some(a) = &self.active {
            let ticket = a.ticket.clone();
            self.finish(
                c,
                &ticket,
                ResultData {
                    story: Vec::new(),
                    outcome: Outcome::Interrupted,
                    frames: 0,
                    reason: "上次试玩中断，未结算奖励。可以重试。".to_owned(),
                },
            )?;
        }
        Ok(())
    }
    pub fn response(&self, c: &Campaign, revision: &str, playable: bool) -> Result<Value> {
        let credits = self.credits()?;
        let story = self.timeline.values(c, None)?;
        let ending = if self.finished(c) {
            c.story
                .endings
                .iter()
                .find(|e| story::matches(&e.when, &story))
        } else {
            None
        };
        let stages=c.stages.iter().filter(|s| !s.hidden || self.unlocked(c,s)).map(|s|json!({
            "id":s.id,"title":s.title,"objective":s.objective,"briefing":s.briefing,"map":s.map,
            "volume":s.volume,"finale":s.finale,"when":s.when,"tutorial":s.tutorial,"reward":s.reward,"requires":s.requires,"unlocked":self.unlocked(c,s),
            "completed":self.completed.contains_key(&s.id),"stats":s.stats
        })).collect::<Vec<_>>();
        let difficulties = c
            .difficulties
            .iter()
            .map(|d| {
                json!({
                    "id":d.id,"title":d.title,"description":d.description,"stats":d.stats
                })
            })
            .collect::<Vec<_>>();
        let items=c.items.iter().map(|i|{
            let owned=self.owned.contains_key(&i.id);
            let unlocked=self.prerequisites(i);
            json!({"id":i.id,"title":i.title,"description":i.description,
            "kind":i.kind,"cost":i.cost,"owned":owned,"equipped":self.equipped.as_ref()==Some(&i.id),
            "active":self.active_item(i),"stats":i.stats,"unlocked":unlocked,
            "requires":i.requires,"needs":i.needs,
            "canBuy":!self.running() && unlocked && !owned && credits>=i.cost})
        }).collect::<Vec<_>>();
        let label: &str = if self.running() {
            "任务进行中"
        } else if !playable {
            "未配置试玩程序"
        } else if self.can_retry() {
            &c.menu.retry
        } else if self.completed.contains_key(&self.stage) {
            &c.menu.replay
        } else if c.stage(&self.stage)?.tutorial {
            &c.menu.tutorial
        } else {
            &c.menu.start
        };
        let next = self
            .next(c)
            .filter(|_| self.completed.contains_key(&self.stage));
        Ok(json!({
            "available":true,"version":self.version(revision)?,"projectRevision":revision,
            "id":c.id,"season":c.season,"title":c.title,"subtitle":c.subtitle,"slot":self.slot,
            "screen":self.screen,"running":self.running(),"active":self.active,
            "stage":self.stage,"difficulty":self.difficulty,"stages":stages,"difficulties":difficulties,
            "items":items,"level":1+self.completed.len(),"credits":credits,"stats":self.stats(c)?,
            "last":self.last,"cleared":self.completed.len(),"finished":self.finished(c),
            "story":story,"storyVariables":c.story.variables,"ending":ending,
            "next":next.map(|s|&s.id),"canAdvance":!self.running() && next.is_some(),
            "canRetry":!self.running() && self.can_retry(),"canPlay":playable && !self.running(),
            "playLabel":label
        }))
    }
    pub fn playing_revision(&self) -> Option<&str> {
        self.active.as_ref().map(|a| a.revision.as_str())
    }
}
