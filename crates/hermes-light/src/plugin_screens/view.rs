//! What the window tells the plugins about itself: how it looks, which chat is open and what the server does.
use super::{draw::colours, *};
use crate::theme;
use serde_json::Value;

/// The chat in front, as far as a plugin may know of it.
#[derive(Clone, Default, PartialEq)]
pub(crate) struct Front {
    pub session: Option<String>,
    pub busy: bool,
    pub waiting: bool,
    pub model: Option<String>,
    pub cwd: Option<String>,
    pub usage: Option<hermes_client::model::Usage>,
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
        let themes: Vec<_> = theme::all(cx)
            .iter()
            .take(200)
            .map(|theme| json!({"name": theme.name, "label": theme.label, "description": theme.description}))
            .collect();
        json!({
            "width": f32::from(size.width).round(), "height": f32::from(size.height).round(),
            "scale": window.scale_factor(), "dark": tk.dark, "language": language(), "platform": platform(),
            "words": words(), "colors": colours(&tk), "theme": current.name, "label": current.label, "mode": mode,
            "themes": themes,
        })
    }

    fn facts(&self, cx: &App) -> Value {
        let front = &self.front;
        let connection = &self.server.read(cx).id;
        let owner = front.session.is_some().then(|| json!({"connectionId": connection, "profile": self.profile}));
        let usage = front.usage.as_ref().map(|usage| {
            json!({
                "context_used": usage.context_used, "context_max": usage.context_max, "input": usage.input,
                "output": usage.output, "total": usage.input + usage.output, "cost_usd": usage.cost_usd,
                "context_percent": (usage.context_used * 100).checked_div(usage.context_max),
            })
        });
        json!({
            "gateway": gateway(self.server.read(cx)), "profile": self.profile, "gatewayProfile": self.profile,
            "connectionId": connection, "activeSessionId": front.session, "focusedSessionId": front.session,
            "focusedStoredSessionId": front.session, "focusedSessionOwner": owner,
            "focusedSessionProfile": front.session.is_some().then_some(&self.profile), "busy": front.busy,
            "awaitingResponse": front.waiting, "model": front.model, "cwd": front.cwd, "focusedUsage": usage,
        })
    }

    /// Called with every frame of the window. Sends what changed since the last one.
    pub(crate) fn sync(&mut self, front: Front, window: &Window, cx: &mut Context<Self>) {
        self.front = front;
        if self.rows.is_empty() && !self.seen.0.is_null() {
            return;
        }
        let (look, facts) = (self.look(window, cx), self.facts(cx));
        self.seen = (look.clone(), facts.clone());
        for row in self.rows.iter_mut().filter(|row| row.worker.is_some()) {
            for event in news(&mut row.told, &look, &facts) {
                row.send(event);
            }
        }
    }
}

/// What a plugin has not heard yet. `told` starts with what it was launched with, so a change that came while its
/// process was still starting is told with the first frame after it.
fn news(told: &mut (Value, Value), look: &Value, facts: &Value) -> Vec<Event> {
    let mut all = Vec::new();
    if let Some(value) = changes(&told.0, look) {
        all.push(Event::View { value });
        told.0.clone_from(look);
    }
    if let Some(value) = changes(&told.1, facts) {
        all.push(Event::State { value });
        told.1.clone_from(facts);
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
    fn a_server_that_answers_while_a_plugin_starts_is_told_once() {
        let look = json!({"language": "en"});
        let launched = json!({"gateway": "connecting", "profile": "default"});
        let mut told = (look.clone(), launched);
        let now = json!({"gateway": "open", "profile": "default"});
        let first = news(&mut told, &look, &now);
        assert!(matches!(&first[..], [Event::State { value }] if *value == json!({"gateway": "open"})), "{first:?}");
        assert!(news(&mut told, &look, &now).is_empty());
        let korean = json!({"language": "ko"});
        assert!(matches!(&news(&mut told, &korean, &now)[..], [Event::View { .. }]));
    }
}
