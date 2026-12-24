use super::policy;
use serde_json::Value;

/// With the line ends of the editor.
pub(super) fn lines(text: &str) -> String {
    text.replace("\r\n", "\n")
}

pub(crate) struct Request {
    target: Option<String>,
    verb: String,
    text: String,
    mode: String,
}

impl Request {
    pub(super) fn parse(args: &Value) -> Option<Self> {
        let verb = args["verb"].as_str()?;
        let target = match args.get("target")? {
            Value::Null => None,
            v => Some(v.as_str()?.to_owned()),
        };
        let mode = args["mode"].as_str().unwrap_or("block");
        let text = if verb == "focus" { String::new() } else { lines(args["text"].as_str()?) };
        if text.len() > 65536 || !policy::all_visible(&text) {
            return None;
        }
        match verb {
            "submit" if text.len() <= 4096 && !text.trim().is_empty() && !text.trim_start().starts_with('/') => {}
            "focus" | "setDraft" => {}
            "insertText" if !text.trim().is_empty() && matches!(mode, "block" | "inline" | "prefix") => {}
            _ => return None,
        }
        Some(Self { target, verb: verb.into(), text, mode: mode.into() })
    }

    pub(crate) fn matches(&self, active: Option<&str>) -> bool {
        match self.target.as_deref() {
            None => true,
            Some("new") => active.is_none(),
            Some(id) => Some(id) == active,
        }
    }

    pub(crate) fn submit(&self) -> Option<&str> {
        (self.verb == "submit").then_some(self.text.as_str())
    }

    pub(crate) fn edit(&self, draft: &str) -> Option<String> {
        let value = self.text.trim();
        match self.verb.as_str() {
            "setDraft" => Some(self.text.clone()),
            "insertText" => Some(match self.mode.as_str() {
                "prefix" => format!("{value} {}", draft.trim_start()).trim_end().to_owned(),
                "inline" if draft.trim_end().is_empty() => value.to_owned(),
                "inline" => format!("{} {value}", draft.trim_end()),
                _ => {
                    let sep = if draft.is_empty() || draft.ends_with('\n') { "" } else { "\n\n" };
                    format!("{draft}{sep}{value}")
                }
            }),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn composer_is_write_only_and_must_match_the_visible_chat() {
        let make = |verb: &str, text: &str| json!({"verb":verb,"target":"new","text":text});
        for args in [
            make("getDraft", ""),
            make("insertText", " "),
            make("submit", ""),
            make("submit", "/clear"),
            make("submit", "a\u{202e}"),
            make("submit", "a\u{e0061}"),
            make("setDraft", "a\u{e0061}"),
            make("insertText", &format!("a{}b", "\n".repeat(60))),
            make("setDraft", &"x".repeat(65537)),
            json!({"verb":"focus","target":false}),
        ] {
            assert!(Request::parse(&args).is_none());
        }
        let new = Request::parse(&make("setDraft", "")).unwrap();
        assert!(new.matches(None));
        assert!(!new.matches(Some("other")));
        let active = Request::parse(&json!({"verb":"focus","target":null})).unwrap();
        assert!(active.matches(Some("other")));
        let exact = Request::parse(&json!({"verb":"submit","target":"id","text":"hello"})).unwrap();
        assert!(!exact.matches(None));
        assert!(exact.matches(Some("id")));
        assert!(!exact.matches(Some("other")));
    }

    #[test]
    fn insert_modes_preserve_the_draft() {
        for (mode, expected) in [("inline", "one two"), ("prefix", "two one"), ("block", "one\n\ntwo")] {
            let req = Request::parse(&json!({"verb":"insertText","target":null,"mode":mode,"text":" two "})).unwrap();
            assert_eq!(req.edit("one").as_deref(), Some(expected));
        }
    }
}
