//! What the window tells the plugins about itself: how it looks, which chat is open and what the server does.
use super::{draw::colours, *};
use crate::theme;
use serde_json::Value;

/// How many themes a plugin hears of, and how long a name or a label may be, in bytes.
const MOST: usize = 200;
const LONG: usize = 200;

/// The chat in front, as far as a plugin may know of it.
#[derive(Clone, Default, PartialEq)]
pub(crate) struct Front {
    /// The agent whose chat it is.
    pub profile: String,
    pub session: Option<String>,
    pub busy: bool,
    pub waiting: bool,
    pub model: Option<String>,
    pub cwd: Option<String>,
    pub usage: Option<hermes_client::model::Usage>,
}

/// What of the app has the window. Plugins lay nothing over it, whatever the user clicks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Own {
    /// The page on which plugins are switched off.
    Plugins,
    /// An approval or another question in the chat.
    Question,
    /// It stands above the whole window, so only popups, which are drawn last, could cover it.
    Dialog,
}

impl Own {
    pub(crate) fn of(plugins: bool, question: bool, dialog: bool) -> Option<Self> {
        [(plugins, Self::Plugins), (question, Self::Question), (dialog, Self::Dialog)]
            .into_iter()
            .find_map(|(open, own)| open.then_some(own))
    }
}

/// The words that the parts of the SDK show by themselves.
fn words() -> Value {
    json!({
        "copy": t("common.copy"), "copied": t("common.copied"), "copyFailed": t("screen.copy_failed"),
        "failed": t("screen.failed_short"), "cancel": t("common.cancel"), "confirm": t("screen.confirm"),
        "working": t("screen.working"), "loading": t("screen.loading"), "actions": t("row.more"),
        "close": t("common.close"), "save": t("common.save"),
    })
}

/// The themes to choose from, by their names. Everything of the window goes into the start of every plugin, which has a
/// limit, so nothing in here may grow with what other plugins bring. The field for the description stays, because
/// scripts treat it as a text.
fn listed(themes: &[theme::Theme]) -> Vec<Value> {
    let known = themes.iter().filter(|theme| theme.name.len() <= LONG);
    known.take(MOST).map(|theme| json!({"name": theme.name, "label": cut(&theme.label), "description": ""})).collect()
}

fn platform() -> &'static str {
    if cfg!(windows) { "win32" } else { "linux" }
}

impl Screens {
    /// The look of the window. A plugin hears of a change, not of every frame.
    fn look(&self, window: &Window, cx: &App) -> Value {
        let tk = Tokens::get(cx);
        let size = window.viewport_size();
        let current = theme::current(cx);
        let mode = match theme::mode(cx) {
            theme::Appearance::System => "system",
            theme::Appearance::Light => "light",
            theme::Appearance::Dark => "dark",
        };
        json!({
            "width": f32::from(size.width).round(), "height": f32::from(size.height).round(),
            "scale": window.scale_factor(), "dark": tk.dark, "language": language(), "platform": platform(),
            "words": words(), "colors": colours(&tk), "theme": current.name, "label": cut(&current.label), "mode": mode,
            "themes": listed(&theme::all(cx)),
        })
    }

    /// Whether something of the app must be seen that a plugin could cover. A dialog is safe from sheets.
    pub(super) fn held(&self) -> bool {
        matches!(self.own, Some(Own::Plugins | Own::Question))
    }

    pub(super) fn facts(&self, cx: &App) -> Value {
        let server = self.server.read(cx);
        facts(&self.front, gateway(server), &server.id, &self.profile)
    }

    /// Called with every frame of the window. Sends what changed since the last one.
    pub(crate) fn sync(&mut self, front: Front, own: Option<Own>, window: &Window, cx: &mut Context<Self>) {
        self.front = front;
        self.own = own;
        self.leave_dialogs(cx);
        if self.rows.is_empty() && !self.seen.is_null() {
            return;
        }
        let (look, facts) = (self.look(window, cx), self.facts(cx));
        self.seen = look.clone();
        for row in self.rows.iter_mut().filter(|row| row.worker.is_some()) {
            let mut told = std::mem::take(&mut row.told);
            row.behind = !news(&mut told, &look, &facts, |event| row.offer(event));
            row.told = told;
        }
    }
}

/// What `host.state` shows. The chat in front counts only for a plugin of the same agent: after a change of the agent
/// the plugins of the new one start before the window has its chat.
fn facts(front: &Front, gateway: &str, connection: &str, profile: &str) -> Value {
    let none = Front::default();
    let front = if front.profile == profile { front } else { &none };
    let owner = front.session.is_some().then(|| json!({"connectionId": connection, "profile": profile}));
    let usage = front.usage.as_ref().map(|usage| {
        json!({
            "context_used": usage.context_used, "context_max": usage.context_max, "input": usage.input,
            "output": usage.output, "total": usage.input + usage.output, "cost_usd": usage.cost_usd,
            "context_percent": (usage.context_used * 100).checked_div(usage.context_max),
        })
    });
    json!({
        "gateway": gateway, "profile": profile, "gatewayProfile": profile, "connectionId": connection,
        "activeSessionId": front.session, "focusedSessionId": front.session, "focusedStoredSessionId": front.session,
        "focusedSessionOwner": owner, "focusedSessionProfile": front.session.is_some().then_some(profile),
        "busy": front.busy, "awaitingResponse": front.waiting, "model": front.model, "cwd": front.cwd,
        "focusedUsage": usage,
    })
}

/// A text that is not longer than a name.
fn cut(text: &str) -> &str {
    &text[..text.floor_char_boundary(LONG)]
}

/// Tells a plugin what it has not heard yet, and whether it now knows everything. `told` starts with what it was launched
/// with, so a change that came while its process was still starting is told with the first frame after it. A change that
/// `offer` does not take stays news.
fn news(told: &mut (Value, Value), look: &Value, facts: &Value, mut offer: impl FnMut(Event) -> bool) -> bool {
    let mut all = true;
    if let Some(value) = changes(&told.0, look) {
        if offer(Event::View { value }) { told.0.clone_from(look) } else { all = false }
    }
    if let Some(value) = changes(&told.1, facts) {
        if offer(Event::State { value }) { told.1.clone_from(facts) } else { all = false }
    }
    all
}

/// The fields that are new or different.
fn changes(old: &Value, new: &Value) -> Option<Value> {
    let fields = new.as_object()?.iter().filter(|(key, value)| old.get(key.as_str()) != Some(value));
    let fields: serde_json::Map<_, _> = fields.map(|(key, value)| (key.clone(), value.clone())).collect();
    (!fields.is_empty()).then_some(Value::Object(fields))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    #[test]
    fn only_what_changed_is_told() {
        let old = json!({"a": 1, "b": [1, 2], "c": null});
        assert_eq!(changes(&old, &old), None);
        assert_eq!(changes(&old, &json!({"a": 2, "b": [1, 2], "c": null, "d": 0.5})), Some(json!({"a": 2, "d": 0.5})));
        assert_eq!(changes(&Value::Null, &old), Some(old));
    }

    #[test]
    fn what_the_app_needs_comes_before_the_plugins() {
        assert_eq!(Own::of(false, false, false), None);
        assert_eq!(Own::of(true, true, true), Some(Own::Plugins), "the question is below that page");
        assert_eq!(Own::of(false, true, true), Some(Own::Question));
        assert_eq!(Own::of(false, false, true), Some(Own::Dialog));
    }

    #[test]
    fn the_chat_of_one_agent_is_nothing_for_another() {
        let front = Front {
            profile: "home".into(),
            session: Some("SECRET".into()),
            busy: true,
            waiting: true,
            model: Some("SECRET".into()),
            cwd: Some("/SECRET".into()),
            usage: Some(Default::default()),
        };
        let own = facts(&front, "open", "server", "home");
        assert_eq!((&own["activeSessionId"], &own["busy"]), (&json!("SECRET"), &json!(true)));
        let other = facts(&front, "open", "server", "work");
        assert_eq!(other, facts(&Front::default(), "open", "server", "work"));
        assert!(!other.to_string().contains("SECRET"), "{other}");
        assert_eq!((&other["profile"], &other["busy"], &other["cwd"]), (&json!("work"), &json!(false), &Value::Null));
    }

    #[test]
    fn other_plugins_cannot_keep_one_from_starting() {
        let own: Vec<theme::Theme> = serde_json::from_str(include_str!("../../../../assets/themes.json")).unwrap();
        let theme = |n: usize| {
            let mut theme = own[0].clone();
            // Six bytes of JSON for each of these.
            let odd = "\u{1}".repeat(LONG);
            (theme.name, theme.label) = (format!("{n:04}{}", &odd[4..]), odd.repeat(9));
            theme.description = "a".repeat(9000);
            theme
        };
        let all: Vec<_> = (0..250).map(theme).collect();
        let list = listed(&all);
        assert_eq!(list.len(), MOST);
        assert_eq!((list[7]["name"].as_str(), list[7]["description"].as_str()), (Some(all[7].name.as_str()), Some("")));
        // With 128 KiB of stored values it stays below the limit of 1 MiB for one message.
        assert!(json!(list).to_string().len() < 700 << 10);
        assert_eq!((cut("가".repeat(100).as_str()).len(), cut("short")), (198, "short"));
    }

    #[test]
    fn a_server_that_answers_while_a_plugin_starts_is_told_once() {
        let look = json!({"language": "en"});
        let launched = json!({"gateway": "connecting", "profile": "default"});
        let mut told = (look.clone(), launched);
        let now = json!({"gateway": "open", "profile": "default"});
        let mut tell = |look: &Value, facts: &Value, room: bool| {
            let mut events = Vec::new();
            let all = news(&mut told, look, facts, |event| {
                events.push(serde_json::to_value(event).unwrap());
                room
            });
            (all, events)
        };
        let open = json!({"kind": "state", "value": {"gateway": "open"}});
        assert_eq!(tell(&look, &now, false), (false, vec![open.clone()]), "no room");
        assert_eq!(tell(&look, &now, true), (true, vec![open]));
        assert_eq!(tell(&look, &now, true), (true, vec![]));
        let korean = json!({"kind": "view", "value": {"language": "ko"}});
        assert_eq!(tell(&json!({"language": "ko"}), &now, true), (true, vec![korean]));
    }
}
