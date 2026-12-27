//! Only the host provides these post-game criteria. A control must have sent
//! the branch action and later observed its distinct on-screen acknowledgement.
//! Switching headlights or performing another unrelated operation cannot
//! establish another route. Ambiguous records stay unclassified.
use super::*;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Branch {
    name: String,
    command: String,
    arg: i64,
    widget: String,
    text: String,
}

pub(super) fn parse(p: &Value) -> Result<Vec<Branch>> {
    let Some(items) = p.get("alternatives") else {
        return Ok(Vec::new());
    };
    let list = items.as_array().context("expected alternative routes")?;
    ensure!(
        (2..=12).contains(&list.len()),
        "specify 2..12 alternative routes"
    );
    let mut names = BTreeSet::new();
    let mut actions = BTreeSet::new();
    let mut labels = BTreeSet::new();
    let mut result = vec![];
    for entry in list {
        let b: Branch = serde_json::from_value(entry.clone())?;
        ensure!(
            [&b.name, &b.command, &b.widget, &b.text]
                .iter()
                .all(|v| !v.trim().is_empty()
                    && v.len() <= 512
                    && !v.chars().any(char::is_control)),
            "invalid route label"
        );
        ensure!(
            names.insert(b.name.clone())
                && actions.insert((b.command.clone(), b.arg))
                && labels.insert((b.widget.clone(), b.text.clone())),
            "duplicate route, action or confirmation"
        );
        result.push(b);
    }
    Ok(result)
}

pub(super) fn confirmed<'a>(
    declarations: &'a [Branch],
    plugin: &str,
    rows: &[Value],
) -> Option<&'a str> {
    let mut selected: Option<(&Branch, u64)> = None;
    let mut confirmed = false;
    for row in rows {
        if row["passed"] != true {
            return None;
        }
        let frame = row["frame"].as_u64()?;
        for sent in row["sent"].as_array().into_iter().flatten() {
            if let Some(action) = declarations.iter().find(|branch| {
                sent["plugin"] == plugin
                    && sent["command"] == branch.command
                    && sent["arg"] == branch.arg
            }) {
                if let Some((prior, _)) = selected
                    && prior.name != action.name
                {
                    return None;
                }
                selected = Some((action, frame));
            }
        }
        let hit = &row["hit"];
        if let Some((branch, chosen)) = selected
            && frame > chosen
            && row["op"] == "check"
            && hit["plugin"] == plugin
            && hit["id"] == branch.widget
            && hit["interactive"] == false
            && hit["obscured"] == false
            && hit["caption"] == branch.text
        {
            confirmed = true;
        }
    }
    selected
        .filter(|_| confirmed)
        .map(|(branch, _)| branch.name.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn definitions() -> Value {
        json!({"alternatives":[{"name":"bridge","command":"choose","arg":1,"widget":"sign","text":"Repaired"},
            {"name":"pass","command":"choose","arg":2,"widget":"sign","text":"Mountain road"}]})
    }
    fn action(command: &str, arg: i64) -> Value {
        json!({"passed":true,"frame":10,"op":"click","sent":[{"command":command,"plugin":"p","arg":arg}]})
    }
    fn confirmation(text: &str) -> Value {
        json!({"passed":true,"frame":16,"op":"check","hit":{"plugin":"p","id":"sign",
          "caption":text,"interactive":false,"obscured":false}})
    }
    #[test]
    fn losses_count_decisions_and_their_observed_state_not_action_variations() -> Result<()> {
        let branches = parse(&definitions())?;
        let one = action("choose", 1);
        let two = action("choose", 2);
        let lit = action("light", 1);
        let sign = confirmation("Repaired");
        let pass = confirmation("Mountain road");
        let a = confirmed(&branches, "p", &[one.clone(), sign.clone()]);
        let b = confirmed(&branches, "p", &[one.clone(), lit.clone(), sign.clone()]);
        let c = confirmed(&branches, "p", &[lit, two.clone(), pass.clone()]);
        assert_eq!(a, Some("bridge"));
        assert_eq!(a, b);
        assert_eq!(c, Some("pass"));
        assert_eq!(
            confirmed(&branches, "p", &[one.clone(), two, pass.clone()]),
            None
        );
        assert_eq!(confirmed(&branches, "p", &[one.clone(), pass]), None);
        assert_eq!(confirmed(&branches, "p", &[one.clone()]), None);
        assert_eq!(
            confirmed(&branches, "other", &[one.clone(), sign.clone()]),
            None
        );
        for (field, value) in [
            ("obscured", json!(true)),
            ("interactive", json!(true)),
            ("plugin", json!("wrong")),
        ] {
            let mut hidden = sign.clone();
            hidden["hit"][field] = value;
            assert!(confirmed(&branches, "p", &[one.clone(), hidden]).is_none());
        }
        Ok(())
    }
    #[test]
    fn repeated_checks_cannot_count_twice() {
        let mut same = definitions();
        same["alternatives"][1]["text"] = json!("Repaired");
        assert!(parse(&same).is_err());
        let mut same = definitions();
        same["alternatives"][1]["arg"] = json!(1);
        assert!(parse(&same).is_err());
    }
}
