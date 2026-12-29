//! The coordinator owns the timeline. The rules may only report the current
//! values of declared, bounded variables, never a profile or an ending ID.
use super::*;
use serde::Serialize;

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(untagged)]
pub(super) enum Scalar {
    Flag(bool),
    Number(i32),
}
impl Scalar {
    fn raw(self) -> i32 {
        match self {
            Self::Flag(b) => i32::from(b),
            Self::Number(n) => n,
        }
    }
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Variable {
    title: String,
    default: Scalar,
    min: Option<i32>,
    max: Option<i32>,
}
impl Variable {
    fn decode(&self, v: i32) -> Result<Scalar> {
        match self.default {
            Scalar::Flag(_) => {
                ensure!(
                    self.min.is_none() && self.max.is_none() && matches!(v, 0 | 1),
                    "expected boolean story flag"
                );
                Ok(Scalar::Flag(v == 1))
            }
            Scalar::Number(_) => {
                let lo = self.min.unwrap_or(-1_000_000);
                let hi = self.max.unwrap_or(1_000_000);
                ensure!(
                    lo >= -1_000_000 && hi <= 1_000_000 && (lo..=hi).contains(&v),
                    "story value {v} outside {lo}..{hi}"
                );
                Ok(Scalar::Number(v))
            }
        }
    }
}

#[derive(Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum Compare {
    #[default]
    Eq,
    Ne,
    Ge,
    Gt,
    Le,
    Lt,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Condition {
    key: String,
    #[serde(default)]
    op: Compare,
    value: Scalar,
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Ending {
    id: String,
    pub title: String,
    #[serde(default)]
    pub when: Vec<Condition>,
}
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Spec {
    pub variables: BTreeMap<String, Variable>,
    pub endings: Vec<Ending>,
}
pub(super) type Values = BTreeMap<String, Scalar>;

pub(super) fn matches(conditions: &[Condition], state: &Values) -> bool {
    conditions.iter().all(|c| {
        let Some(x) = state.get(&c.key) else {
            return false;
        };
        let (a, b) = (x.raw(), c.value.raw());
        match c.op {
            Compare::Eq => a == b,
            Compare::Ne => a != b,
            Compare::Ge => a >= b,
            Compare::Gt => a > b,
            Compare::Le => a <= b,
            Compare::Lt => a < b,
        }
    })
}

impl Spec {
    pub fn check(&self) -> Result<()> {
        ensure!(
            self.variables.len() <= 64 && self.endings.len() <= 32,
            "flow.story supports 64 variables and 32 endings"
        );
        for (key, var) in &self.variables {
            ensure!(
                key.len() <= 32
                    && key.starts_with(|c: char| c.is_ascii_alphabetic())
                    && key.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_'),
                "invalid story key {key}"
            );
            definition::text(&var.title, 64, true)?;
            var.decode(var.default.raw())
                .with_context(|| format!("story variable {key}"))?;
        }
        let mut seen = BTreeSet::new();
        for (i, e) in self.endings.iter().enumerate() {
            definition::identifier(&e.id)?;
            definition::text(&e.title, 80, true)?;
            ensure!(seen.insert(&e.id), "duplicate story ending {}", e.id);
            ensure!(
                e.when.is_empty() == (i + 1 == self.endings.len()),
                "only the last story ending must be unconditional"
            );
            self.conditions(&e.when)
                .with_context(|| format!("ending {}", e.id))?;
        }
        Ok(())
    }
    pub fn conditions(&self, rows: &[Condition]) -> Result<()> {
        ensure!(rows.len() <= 64, "too many story conditions");
        for c in rows {
            let v = self
                .variables
                .get(&c.key)
                .with_context(|| format!("undeclared story key {}", c.key))?;
            ensure!(
                matches!((v.default,c.value), (Scalar::Flag(_),Scalar::Flag(_)) if matches!(c.op, Compare::Eq | Compare::Ne))
                    || matches!((v.default, c.value), (Scalar::Number(_), Scalar::Number(_))),
                "story condition type mismatch for {}",
                c.key
            );
            v.decode(c.value.raw())
                .with_context(|| format!("condition {}", c.key))?;
        }
        Ok(())
    }
    pub fn defaults(&self) -> Values {
        self.variables
            .iter()
            .map(|(k, v)| (k.clone(), v.default))
            .collect()
    }
    fn decode(&self, row: &[i32]) -> Result<Values> {
        ensure!(
            row.len() == self.variables.len(),
            "story row length changed"
        );
        self.variables
            .iter()
            .zip(row)
            .map(|((k, v), n)| {
                Ok((
                    k.clone(),
                    v.decode(*n)
                        .with_context(|| format!("invalid story value for {k}"))?,
                ))
            })
            .collect()
    }
    pub fn reported(&self, plugin: &str, fields: &Value) -> Result<Vec<i32>> {
        if self.variables.is_empty() {
            return Ok(Vec::new());
        }
        let prefix = format!("{plugin}:story.");
        let report = fields
            .as_object()
            .context("未收到剧情变量，请检查 Campaign 初始化和游戏版本")?;
        let owner = report.keys().filter(|k| k.starts_with(&prefix));
        ensure!(
            owner.count() == self.variables.len(),
            "剧情变量数量与 flow.json 不符"
        );
        self.variables
            .iter()
            .map(|(k, v)| {
                let n = report
                    .get(&format!("{prefix}{k}"))
                    .and_then(Value::as_i64)
                    .and_then(|n| i32::try_from(n).ok())
                    .with_context(|| format!("剧情变量缺失 {k}"))?;
                v.decode(n).with_context(|| format!("剧情变量越界 {k}"))?;
                Ok(n)
            })
            .collect()
    }
}

// Compact rows are indexed by the sorted declaration names. Even 128 clears
// of 64 variables with long names fit in the existing 256 KiB slot.
#[derive(Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Timeline {
    keys: Vec<String>,
    initial: Vec<i32>,
    clears: Vec<(String, Vec<i32>)>,
}
impl Timeline {
    pub fn empty(&self) -> bool {
        self.keys.is_empty()
    }
    pub fn validate(&self, c: &Campaign, completed: &BTreeMap<String, u32>) -> Result<()> {
        if self.empty() {
            ensure!(
                self.clears.is_empty()
                    && self.initial.is_empty()
                    && (c.story.variables.is_empty() || completed.is_empty()),
                "story layout changed, start a new season"
            );
            return Ok(());
        }
        ensure!(
            self.keys.iter().eq(c.story.variables.keys()) && completed.len() == self.clears.len(),
            "story keys changed, start a new season"
        );
        let mut state = c.story.decode(&self.initial)?;
        let mut seen = BTreeSet::new();
        for (i, (id, values)) in self.clears.iter().enumerate() {
            let stage = c.stage(id)?;
            ensure!(
                completed.contains_key(id)
                    && seen.insert(id)
                    && stage.requires.iter().flatten().all(|r| seen.contains(r))
                    && matches(&stage.when, &state)
                    && (!stage.finale || i + 1 == self.clears.len()),
                "invalid story history at {id}"
            );
            state = c.story.decode(values)?;
        }
        Ok(())
    }
    pub fn record(&mut self, c: &Campaign, stage: &str, row: Vec<i32>) -> Result<()> {
        c.story.decode(&row)?;
        if row.is_empty() {
            return Ok(());
        }
        if self.empty() {
            self.keys = c.story.variables.keys().cloned().collect();
            self.initial = c
                .story
                .variables
                .values()
                .map(|v| v.default.raw())
                .collect();
        }
        self.clears.push((stage.to_owned(), row));
        Ok(())
    }
    pub fn values(&self, c: &Campaign, before: Option<&str>) -> Result<Values> {
        if self.empty() {
            return Ok(c.story.defaults());
        }
        let last = self
            .clears
            .iter()
            .take_while(|(id, _)| Some(id.as_str()) != before)
            .last();
        c.story
            .decode(last.map(|(_, r)| r).unwrap_or(&self.initial))
    }
}
