//! The skins that a server has for its profiles (`backend-sync.ts` of the desktop app). A skin can be made or changed by
//! Hermes itself in a chat, so a change there has to come on the screen here.

use super::model::Theme;
use super::{registry, skin};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// A server that makes up skins without end must not fill the settings.
const MOST: usize = 24;

/// What the server says about the skin of a profile.
pub struct Report {
    pub name: String,
    /// Nothing for a name that this app has a theme of its own for.
    theme: Option<Theme>,
}

impl Report {
    pub fn read(value: &Value) -> Option<Report> {
        let name = skin::name_of(value)?;
        let own = registry::is_retired(name) || registry::built_in(name).is_some();
        let theme = if own { None } else { Some(skin::to_theme(value)?) };
        Some(Report { name: name.to_owned(), theme })
    }
}

/// The skins of one profile that are known here.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Skins {
    /// The one in use. Nothing for the stock skin.
    pub current: Option<String>,
    #[serde(deserialize_with = "super::saved::readable")]
    pub themes: Vec<Theme>,
}

impl Skins {
    fn current_after(report: &Report) -> Option<&str> {
        Some(report.name.as_str()).filter(|name| !registry::is_retired(name))
    }

    pub fn has(&self, report: &Report) -> bool {
        self.current.as_deref() == Self::current_after(report)
            && report.theme.as_ref().is_none_or(|theme| self.themes.contains(theme))
    }

    pub fn take(&mut self, report: &Report) {
        self.current = Self::current_after(report).map(str::to_owned);
        if let Some(theme) = &report.theme {
            self.themes.retain(|known| known.name != theme.name);
            self.themes.push(theme.clone());
            let extra = self.themes.len().saturating_sub(MOST);
            self.themes.drain(..extra);
        }
    }
}

/// The last skin a profile was heard to have, and whether it was applied.
#[derive(Default)]
pub struct Heard(Option<(String, bool)>);

impl Heard {
    /// Whether to change to the skin now. What a server tells when it is connected is not a change (`changed`), and
    /// the same change can be told several times: the user may have picked another theme in between.
    pub fn hear(&mut self, name: &str, changed: bool) -> bool {
        let applied = self.0.as_ref().is_some_and(|(last, applied)| last == name && *applied);
        self.0 = Some((name.to_owned(), applied || changed));
        changed && !applied
    }
}

/// Profile and skin of everything in the greeting of a server. A server with several profiles lists all of them that do
/// not have the stock skin, so the others in `known` have it now.
pub fn reported(greeting: &Value, known: &[String]) -> Vec<(String, Value)> {
    let own = greeting["skin_profile"].as_str().map(str::trim).filter(|name| !name.is_empty()).unwrap_or("default");
    let mut all = vec![(own.to_owned(), greeting["skin"].clone())];
    if let Some(others) = greeting["profile_skins"].as_object() {
        all.extend(others.iter().map(|(profile, skin)| (profile.clone(), skin.clone())));
        for profile in known {
            if !all.iter().any(|(reported, _)| reported == profile) {
                all.push((profile.clone(), json!({"name": "default"})));
            }
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(name: &str, background: &str) -> Report {
        let colors = json!({"background": background, "ui_accent": "#ff33aa", "banner_text": "#eeeeee"});
        Report::read(&json!({"name": name, "colors": colors})).unwrap()
    }

    #[test]
    fn only_a_real_change_is_applied() {
        let mut heard = Heard::default();
        assert!(!heard.hear("neon", false), "a connect never changes the look");
        assert!(heard.hear("neon", true), "the change was missed, or the server repeats it on purpose");
        assert!(!heard.hear("neon", true), "told twice");
        assert!(heard.hear("forest", true));
        assert!(!heard.hear("forest", false), "connected again");
        assert!(!heard.hear("forest", true), "a pick of the user in between stays");
        assert!(heard.hear("default", true));
    }

    #[test]
    fn a_skin_with_the_name_of_a_theme_does_not_replace_it() {
        let mut skins = Skins::default();
        assert!(skins.has(&report("default", "#101020")), "the stock skin is nothing to save");
        skins.take(&report("mono", "#101020"));
        assert_eq!((skins.current.as_deref(), skins.themes.len()), (Some("mono"), 0));
        skins.take(&report("neon", "#101020"));
        assert!(skins.has(&report("neon", "#101020")) && !skins.has(&report("neon", "#202020")));
        skins.take(&report("neon", "#202020"));
        assert_eq!(skins.themes.len(), 1);
        skins.take(&report("default", "#101020"));
        assert_eq!((skins.current.as_deref(), skins.themes.len()), (None, 1), "it can be used again");
        for n in 0..100 {
            skins.take(&report(&format!("skin{n}"), "#101020"));
        }
        assert_eq!((skins.themes.len(), skins.current.as_deref()), (MOST, Some("skin99")));
    }

    #[test]
    fn unusable_reports_are_ignored() {
        for junk in [json!(null), json!({}), json!({"name": " "}), json!({"name": "neon"}), json!({"colors": {}})] {
            assert!(Report::read(&junk).is_none(), "{junk}");
        }
        assert_eq!(Report::read(&json!({"name": " mono "})).unwrap().name, "mono");
    }

    #[test]
    fn a_greeting_speaks_for_all_profiles() {
        let known = ["default", "work", "play"].map(str::to_owned);
        let names = |greeting: Value| -> Vec<(String, String)> {
            let all = reported(&greeting, &known).into_iter();
            all.map(|(profile, skin)| (profile, skin["name"].as_str().unwrap_or_default().to_owned())).collect()
        };
        let pair = |profile: &str, name: &str| (profile.to_owned(), name.to_owned());
        assert_eq!(names(json!({"skin": {"name": "neon"}})), [pair("default", "neon")]);
        let greeting = json!({
            "skin": {"name": "neon"}, "skin_profile": "work", "profile_skins": {"play": {"name": "mono"}},
        });
        assert_eq!(names(greeting), [pair("work", "neon"), pair("play", "mono"), pair("default", "default")]);
    }
}
