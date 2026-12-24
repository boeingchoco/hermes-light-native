use serde_json::{Value, json};
use std::time::{Duration, Instant};
use url::Url;

#[derive(Default)]
pub(super) struct Rate {
    start: Option<Instant>,
    count: u32,
}
impl Rate {
    pub(super) fn accept(&mut self, now: Instant) -> bool {
        if self.start.is_none_or(|start| now.duration_since(start) >= Duration::from_secs(1)) {
            self.start = Some(now);
            self.count = 0;
        }
        if self.count >= 12 {
            return false;
        }
        self.count += 1;
        true
    }
}
pub(super) fn take_click(click: &mut Option<Instant>) -> bool {
    click.take().is_some_and(|at| at.elapsed() < Duration::from_secs(1))
}
pub(super) fn external(target: &str) -> Option<String> {
    if target.len() > 2048
        || target.chars().any(|c| c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
    {
        return None;
    }
    let url = Url::parse(target).ok()?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host().is_none()
        || url.password().is_some()
        || !url.username().is_empty()
    {
        return None;
    }
    Some(url.into())
}
pub(super) fn clipboard(text: &str) -> Option<String> {
    (text.len() <= 65536 && !text.contains('\0')).then(|| text.to_owned())
}
pub(super) fn event_allowed(kind: &str) -> bool {
    matches!(
        kind,
        "message.start"
            | "message.complete"
            | "tool.start"
            | "tool.complete"
            | "sessions.changed"
            | "skills.changed"
            | "commands.changed"
            | "model_catalog.changed"
    )
}
pub(super) fn same_profile(profile: &str, target: &Value) -> bool {
    target == profile || target == &json!({"profile":profile})
}

// Reserve a narrow chord family for extension actions, outside app and editor shortcuts.
pub(super) fn chord(combo: &str) -> Option<char> {
    let lower = combo.to_ascii_lowercase();
    let key = lower.strip_prefix("ctrl+alt+").or_else(|| lower.strip_prefix("mod+alt+"))?;
    let c = key.chars().next()?;
    (key.len() == 1 && c.is_ascii_lowercase()).then_some(c)
}
pub(super) fn shortcut(key: char, ctrl: bool, alt: bool, shift: bool, composing: bool) -> Option<char> {
    (ctrl && alt && !shift && !composing && key.is_ascii_alphabetic()).then_some(key.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn gestures_expire_and_only_web_addresses_open() {
        for url in [
            "javascript:alert(1)",
            "file:///local",
            "mailto:test",
            "http://a@b/",
            "https://x/\n",
            "https://x/a\u{202e}",
        ] {
            assert!(external(url).is_none());
        }
        assert_eq!(external("https://example.org/path?a=1").unwrap(), "https://example.org/path?a=1");
        assert!(!take_click(&mut None));
        assert!(!take_click(&mut Some(Instant::now() - Duration::from_secs(2))));
        let mut click = Some(Instant::now());
        assert!(take_click(&mut click));
        assert!(!take_click(&mut click));
        assert!(clipboard(&"a".repeat(65537)).is_none());
    }

    #[test]
    fn event_delivery_is_closed_and_has_no_payload() {
        for kind in ["*", "approval", "secret", "message.delta", "reasoning.delta", "unknown"] {
            assert!(!event_allowed(kind))
        }
        assert!(event_allowed("message.complete"));
        assert!(event_allowed("sessions.changed"));
    }

    #[test]
    fn rate_and_profile_are_bound_by_the_window() {
        let now = Instant::now();
        let mut rate = Rate::default();
        for _ in 0..12 {
            assert!(rate.accept(now))
        }
        assert!(!rate.accept(now));
        assert!(rate.accept(now + Duration::from_secs(2)));
        assert!(!same_profile("p", &json!({"profile":"q"})));
        assert!(!same_profile("p", &json!({"profile":"p","connectionId":"other"})));
        assert!(same_profile("p", &json!("p")));
    }

    #[test]
    fn plugin_keys_never_take_a_core_binding_or_a_composition() {
        for value in
            ["ctrl+n", "mod+k", "ctrl+shift+p", "ctrl+,", "shift+alt+t", "ctrl+shift+m", "ctrl+c", "enter", "a"]
        {
            assert!(chord(value).is_none());
        }
        assert_eq!(chord("mod+alt+n"), Some('n'));
        assert!(shortcut('n', true, true, false, true).is_none());
        assert_eq!(shortcut('n', true, true, false, false), Some('n'));
    }
}
