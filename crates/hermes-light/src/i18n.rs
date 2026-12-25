//! Korean and English texts from `assets/strings.json`: `{id: [english, korean]}`.

use gpui_kit::{App, Global};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    #[default]
    System,
    Korean,
    English,
}

static KOREAN: AtomicBool = AtomicBool::new(false);
static TEXTS: LazyLock<HashMap<String, [String; 2]>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../assets/strings.json")).expect("strings.json is valid")
});

pub fn set_language(language: Language) {
    let korean = match language {
        Language::Korean => true,
        Language::English => false,
        Language::System => sys_locale::get_locale().is_some_and(|l| l.to_ascii_lowercase().starts_with("ko")),
    };
    KOREAN.store(korean, Ordering::Relaxed);
}

/// Changes with the language. Views that keep a text, instead of asking for it in each frame, watch it.
pub struct Spoken;

impl Global for Spoken {}

/// Switches everything on the screen to another language.
pub fn change_language(language: Language, cx: &mut App) {
    set_language(language);
    cx.set_global(Spoken);
    cx.refresh_windows();
}

pub fn korean() -> bool {
    KOREAN.load(Ordering::Relaxed)
}

/// The text for `id` in the current language. An unknown id shows itself.
pub fn t(id: &'static str) -> &'static str {
    match TEXTS.get(id) {
        Some(pair) => &pair[korean() as usize],
        None => {
            debug_assert!(false, "missing text {id}");
            id
        }
    }
}

/// [`t`] for an id that may have no text.
pub fn find(id: &str) -> Option<&'static str> {
    TEXTS.get(id).map(|pair| pair[korean() as usize].as_str())
}

/// [`t`] with `{A}` replaced.
pub fn ta(id: &'static str, a: impl std::fmt::Display) -> String {
    t(id).replace("{A}", &a.to_string())
}

/// [`t`] with `{A}` and `{B}` replaced.
pub fn tab(id: &'static str, a: impl std::fmt::Display, b: impl std::fmt::Display) -> String {
    ta(id, a).replace("{B}", &b.to_string())
}

/// "now", "4m", "2h", "3d" and their Korean forms.
pub fn age(seconds: f64) -> String {
    let s = seconds.max(0.) as u64;
    match s {
        0..60 => t("age.now").into(),
        60..3600 => format!("{}{}", s / 60, t("age.min")),
        3600..86400 => format!("{}{}", s / 3600, t("age.hour")),
        _ => format!("{}{}", s / 86400, t("age.day")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The files in `dir` and below it.
    fn sources(dir: &std::path::Path) -> Vec<String> {
        let paths = std::fs::read_dir(dir).unwrap().map(|entry| entry.unwrap().path());
        paths
            .flat_map(|path| if path.is_dir() { sources(&path) } else { vec![std::fs::read_to_string(path).unwrap()] })
            .collect()
    }

    /// Every `t("…")` in the sources has a text in both languages. The plugins also keep ids in tables.
    #[test]
    fn all_ids_exist() {
        let mut seen = 0;
        for source in sources(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src")) {
            for call in ["t(\"", "ta(\"", "tab(\"", "\"plug."] {
                for (at, _) in source.match_indices(call) {
                    if source[..at].ends_with(|c: char| c.is_alphanumeric() || c == '_') {
                        continue;
                    }
                    let start = at + call.find('"').unwrap() + 1;
                    let id = source[start..].split('"').next().unwrap();
                    // Not a text, or the pattern above.
                    if !id.contains('.') || id.ends_with('.') {
                        continue;
                    }
                    let texts = TEXTS.get(id).unwrap_or_else(|| panic!("no text for {id}"));
                    assert!(texts.iter().all(|t| !t.is_empty()), "empty text for {id}");
                    seen += 1;
                }
            }
        }
        assert!(seen > 20);
    }
}
