//! Desktop-only read model. Keep presentation data out of flow.status and
//! simulation recordings. Each window caches a single immutable thumbnail.
use super::*;

#[derive(Default)]
pub(super) struct Menu {
    last: Option<String>,
    cache: Option<(String, String, Value)>,
}

impl Menu {
    pub(super) fn run(&mut self, s: &mut Service, mut body: Value) -> Result<Value> {
        let overview = body["method"] == "overview";
        let player = s.ws.package.is_some();
        if !player && !overview {
            return request(s, &body);
        }
        let initial = self.last.is_none();
        if (overview || body["method"] == "flow.status")
            && body["params"]["slot"].as_str() == Some("")
        {
            let name = self
                .last
                .clone()
                .or_else(|| flow::saved_slot(&s.ws))
                .unwrap_or_else(|| "default".into());
            body["params"]["slot"] = Value::String(name);
        }
        let mut response = match request(s, &body) {
            Ok(v) => v,
            Err(e) if player && body["method"] == "flow.status" => {
                json!({"error":format!("{e:#}"),"slot":body["params"]["slot"]})
            }
            Err(e) => return Err(e),
        };
        let suggested = response["index"]["recommendation"]["id"]
            .as_str()
            .map(str::to_owned);
        let flow = if player {
            &mut response
        } else {
            &mut response["flow"]
        };
        if !flow.is_object() {
            return Ok(response);
        }
        let name = flow["slot"]
            .as_str()
            .or(body["params"]["slot"].as_str())
            .unwrap_or("default")
            .to_owned();
        flow["slot"] = json!(name);
        if flow["available"] == true
            && !initial
            && self.last.as_ref() != Some(&name)
            && let Err(err) = flow::remember_slot(&s.ws, &name)
        {
            flow["preferenceWarning"] = json!(format!("档位已切换，未能记住本次选择。{err}"));
        }
        self.last = Some(name);
        if !player && body["params"]["section"] != "play" {
            return Ok(response);
        }
        if (flow["available"] == true || flow["error"].is_string())
            && let Ok(mut entries) = flow::menu_entries(&s.ws)
        {
            flow["slots"] = entries["slots"].take();
        }
        if flow["running"] != true && flow["error"].is_null() {
            let focus = body["focus"]
                .as_str()
                .filter(|s| !s.is_empty())
                .or(suggested.as_deref());
            if let Some(value) = self.preview(s, flow, focus) {
                flow["briefingMap"] = value;
            }
        }
        Ok(response)
    }

    fn preview(&mut self, s: &Service, flow: &Value, focus: Option<&str>) -> Option<Value> {
        let (map, rev) = if flow["available"] == true {
            let stage = focus.or(flow["stage"].as_str())?;
            let selected = flow["stages"]
                .as_array()?
                .iter()
                .find(|v| v["id"] == stage && v["unlocked"] == true)?;
            (
                selected["map"].as_str()?.to_owned(),
                flow["projectRevision"].as_str()?.to_owned(),
            )
        } else {
            // map_bytes resolves only trusted inventory IDs. A selection
            // or a scenario can never be used as an arbitrary path.
            let id = focus?;
            if s.ws.package.is_some() {
                return None;
            }
            let bytes = s.ws.map_bytes(id).ok()?;
            let digest = sha256_hex(&bytes);
            return self.load(s, id, &digest, &bytes);
        };
        if let Some((old, version, pic)) = &self.cache
            && old == &map
            && version == &rev
        {
            return Some(pic.clone());
        }
        if let Some(pkg) = &s.ws.package {
            let id = focus.or(flow["stage"].as_str())?;
            let bytes = pkg.preview_map(&s.ws.root, id, &map).ok()?;
            self.load(s, &map, &rev, &bytes)
        } else {
            self.load(s, &map, &rev, &s.ws.map_bytes(&map).ok()?)
        }
    }

    fn load(&mut self, s: &Service, id: &str, rev: &str, bytes: &[u8]) -> Option<Value> {
        if let Some((old, version, pic)) = &self.cache
            && old == id
            && version == rev
        {
            return Some(pic.clone());
        }
        let mut value = maps::briefing(s, bytes).unwrap_or_else(|_| json!({}));
        value["map"] = json!(id);
        self.cache = Some((id.to_owned(), rev.to_owned(), value.clone()));
        Some(value)
    }
}
