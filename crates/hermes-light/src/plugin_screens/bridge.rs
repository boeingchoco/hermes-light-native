//! The doors of a plugin. The window knows which plugin asks and for which agent, the script cannot say.
use super::*;
use hermes_client::{
    Error, List,
    screen::{ReadMethod, Rest},
};
use hermes_plugin_host::Call;
use serde_json::Value;
use std::time::Instant;

/// The script waits with the fifth request until one of these has its answer.
const ACTIVE: usize = 4;

pub(crate) struct Action {
    pub row: usize,
    pub generation: u64,
    pub id: u32,
    pub name: String,
    pub kind: Kind,
}

pub(crate) enum Kind {
    Composer(composer::Request),
    /// It wanted to write something of which the user would not have seen all.
    Hidden,
    Notify(String),
    /// The script asks to open a page, and waits for the answer.
    External(String),
    /// The user has clicked a link in a text.
    Link(String),
    /// A stored chat of the agent in use.
    Open(String),
    New,
}

impl EventEmitter<Action> for Screens {}

/// Why there is no answer. `null` stands for a door that is closed for good and goes on the plugin's row. Everything
/// else is something the plugin can deal with.
fn refusal(error: &Error) -> Value {
    if matches!(error, Error::Rpc { reason, .. } if reason == "unknown_method") {
        return Value::Null;
    }
    let (status, detail) = match error {
        Error::Http { status, message, .. } => (*status, message.as_str()),
        Error::Rpc { message, .. } => (502, message.as_str()),
        Error::Timeout => (504, "no answer in time"),
        Error::Offline | Error::ConnectionLost | Error::Network(_) | Error::Starting => (503, "the server is away"),
        _ => (502, "the request failed"),
    };
    json!({"status": status, "detail": detail.chars().take(300).collect::<String>()})
}
fn busy() -> Value {
    json!({"status": 429, "detail": "too many requests at once"})
}
fn too_large() -> Value {
    json!({"status": 413, "detail": "the answer is too large"})
}

/// A request after its check, before it goes out.
enum Reading {
    Rest(String, Rest),
    Simple(ReadMethod),
    List(List),
    Sessions(u64),
}

impl Reading {
    fn parse(op: &str, args: &Value, profile: &str, connection: &str) -> Option<Self> {
        match op {
            "rest" => Some(Self::Rest(args["path"].as_str()?.into(), Rest::parse(args["options"].clone())?)),
            "sessions" => {
                let own = args["profile"].is_null() || policy::same_profile(profile, &args["profile"]);
                own.then(|| Self::Sessions(args["limit"].as_u64().unwrap_or(200)))
            }
            _ => {
                if op == "requestProfile" && !policy::same_route(connection, profile, &args["target"]) {
                    return None;
                }
                let (name, params) = (args["method"].as_str()?, &args["params"]);
                if params.as_object().is_some_and(|p| p.is_empty())
                    && let Some(method) = ReadMethod::parse(name)
                {
                    return Some(Self::Simple(method));
                }
                List::parse(profile, name, params).map(Self::List)
            }
        }
    }
}

impl Screens {
    pub(crate) fn alive(&self, i: usize, generation: u64) -> bool {
        self.rows.get(i).is_some_and(|r| r.worker.is_some() && !r.stopped && r.generation == generation)
    }

    pub(crate) fn respond(&mut self, i: usize, generation: u64, id: u32, answer: Option<Value>) {
        self.answer(i, generation, id, answer.ok_or(Value::Null))
    }
    fn answer(&mut self, i: usize, generation: u64, id: u32, answer: Result<Value, Value>) {
        if self.alive(i, generation) {
            self.rows[i].calls.remove(&id);
            let ok = answer.is_ok();
            let value = answer.unwrap_or_else(|why| why);
            if !self.rows[i].offer(Event::Reply { id, ok, value }) {
                self.rows[i].send(Event::Reply { id, ok: false, value: too_large() })
            }
        }
    }
    pub(crate) fn signal(&mut self, kind: &str) {
        if policy::event_allowed(kind) {
            for row in &mut self.rows {
                if row.listens.iter().any(|v| v == kind) {
                    row.send(Event::Signal { value: kind.into() })
                }
            }
        }
    }
    /// A link in a text of the plugin. Its words can name another place than its address, so the user sees the address
    /// first, as with a page that the script opens.
    pub(super) fn follow(&mut self, i: usize, url: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(address) = policy::external(url) else { return crate::ui::show_link(url, window, cx) };
        let Row { generation, item, .. } = &self.rows[i];
        let action =
            Action { row: i, id: 0, name: item.name.clone(), generation: *generation, kind: Kind::Link(address) };
        // Later: the clicked text takes the focus once the click is over, and the question needs it for its keys.
        cx.defer_in(window, move |_, _, cx| cx.emit(action));
    }
    pub(super) fn handle(&mut self, i: usize, call: Call, click: &mut Option<Instant>, cx: &mut Context<Self>) {
        let row = &mut self.rows[i];
        let generation = row.generation;
        let Call { id, op, args } = call;
        let name = row.item.name.clone();
        let action = |kind| Action { row: i, id, name: name.clone(), generation, kind };
        if row.calls.len() >= ACTIVE || row.calls.contains_key(&id) || !row.rate.accept(Instant::now()) {
            return self.answer(i, generation, id, Err(busy()));
        }
        let own = args["profile"].is_null() || policy::same_profile(&self.profile, &args["profile"]);
        match op.as_str() {
            "composer" if self.route.is_none() && policy::take_click(click) => {
                if let Some(request) = composer::Request::parse(&args) {
                    cx.emit(action(Kind::Composer(request)));
                    return;
                }
                if args["text"].as_str().is_some_and(|text| !policy::all_visible(&composer::lines(text))) {
                    cx.emit(action(Kind::Hidden));
                }
            }
            "openExternal" if policy::take_click(click) => {
                if let Some(url) = args["url"].as_str().and_then(policy::external) {
                    cx.emit(action(Kind::External(url)));
                    return;
                }
            }
            "writeClipboard" if policy::take_click(click) => {
                if let Some(text) = args["text"].as_str().and_then(policy::clipboard) {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                    self.respond(i, generation, id, Some(json!(true)));
                    return;
                }
            }
            "openSession" if own && policy::take_click(click) => {
                if let Some(chat) = args["id"].as_str().filter(|id| policy::is_session(id)) {
                    cx.emit(action(Kind::Open(chat.into())));
                    return;
                }
            }
            "newChat" if own && policy::take_click(click) => {
                cx.emit(action(Kind::New));
                return;
            }
            "theme" if policy::take_click(click) => {
                let name = args["name"].as_str().unwrap_or_default();
                if crate::theme::all(cx).iter().any(|theme| theme.name == name) {
                    crate::theme::pick(name, cx);
                    self.respond(i, generation, id, Some(json!(true)));
                    return;
                }
            }
            "mode" if policy::take_click(click) => {
                use crate::theme::Appearance::{Dark, Light, System};
                let mode = args["mode"].as_str();
                if let Some((_, mode)) = [("system", System), ("light", Light), ("dark", Dark)]
                    .into_iter()
                    .find(|(name, _)| Some(*name) == mode)
                {
                    crate::theme::set_mode(mode, cx);
                    self.respond(i, generation, id, Some(json!(true)));
                    return;
                }
            }
            "notify" => {
                if let Some(text) = args["text"].as_str().filter(|s| s.len() <= 1024) {
                    cx.emit(action(Kind::Notify(text.into())));
                    self.respond(i, generation, id, Some(json!(true)));
                    return;
                }
            }
            "rest" | "request" | "requestProfile" | "sessions" => {
                if let Some(reading) = Reading::parse(&op, &args, &self.profile, &self.server.read(cx).id) {
                    return self.read(i, id, reading, cx);
                }
            }
            _ => {}
        }
        self.respond(i, generation, id, None)
    }

    fn read(&mut self, i: usize, id: u32, reading: Reading, cx: &mut Context<Self>) {
        let client = self.server.read(cx).client.clone();
        let profile = self.profile.clone();
        let row = &mut self.rows[i];
        let (generation, name) = (row.generation, row.item.name.clone());
        let task = cx.spawn(async move |this, cx| {
            let result = match reading {
                Reading::Rest(path, request) => client.plugin_rest(&name, &profile, &path, request).await,
                Reading::Simple(method) => client.plugin_read(&profile, method).await,
                Reading::List(list) => client.plugin_list(list).await,
                Reading::Sessions(limit) => client.plugin_sessions(&profile, limit).await,
            };
            let answer = match result {
                Ok(value) if value.to_string().len() > 512 << 10 => {
                    Err(json!({"status": 413, "detail": "the answer is too large"}))
                }
                Ok(value) => Ok(value),
                Err(error) => Err(refusal(&error)),
            };
            let _ = this.update(cx, |s, _| s.answer(i, generation, id, answer));
        });
        row.calls.insert(id, task);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    #[test]
    fn a_profile_route_must_name_the_active_connection_and_agent() {
        let route = json!({"connectionId":"c1","mode":"remote","primary":true,"profile":"work","targetProfile":"work"});
        let accepts = |target: Value| {
            let args = json!({"target":target,"method":"session.list","params":{}});
            matches!(Reading::parse("requestProfile", &args, "work", "c1"), Some(Reading::List(_)))
        };
        assert!(accepts(route.clone()));
        for field in ["connectionId", "profile", "targetProfile"] {
            let mut other = route.clone();
            other[field] = "elsewhere".into();
            assert!(!accepts(other.clone()));
            other.as_object_mut().unwrap().remove(field);
            assert!(!accepts(other));
        }
    }

    #[test]
    fn a_request_is_checked_before_it_goes_out() {
        let args =
            |method: &str, params: Value| json!({"method": method, "params": params, "target": {"profile": "work"}});
        for op in ["request", "requestProfile"] {
            assert!(matches!(Reading::parse(op, &args("ping", json!({})), "work", "c1"), Some(Reading::Simple(_))));
            assert!(matches!(
                Reading::parse(op, &args("session.list", json!({"limit": 5})), "work", "c1"),
                Some(Reading::List(_))
            ));
            assert!(Reading::parse(op, &args("session.history", json!({"session_id": "a"})), "work", "c1").is_none());
            assert!(Reading::parse(op, &args("session.list", json!({"profile": "home"})), "work", "c1").is_none());
        }
        assert!(Reading::parse("requestProfile", &args("ping", json!({})), "home", "c1").is_none(), "another agent");
        assert!(matches!(
            Reading::parse("sessions", &json!({"profile": "work", "limit": 9}), "work", "c1"),
            Some(Reading::Sessions(9))
        ));
        assert!(Reading::parse("sessions", &json!({"profile": "home"}), "work", "c1").is_none());
        assert!(Reading::parse("rest", &json!({"path": "/x", "options": {"method": "TRACE"}}), "work", "c1").is_none());
    }

    #[test]
    fn the_plugin_learns_why_a_request_failed() {
        let http = Error::Http { status: 404, reason: "x".into(), message: "no such row".into() };
        assert_eq!(refusal(&http), json!({"status": 404, "detail": "no such row"}));
        assert_eq!(refusal(&Error::Offline)["status"], 503);
        assert_eq!(refusal(&Error::Timeout)["status"], 504);
        assert_eq!(busy()["status"], 429);
    }
}
