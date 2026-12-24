//! What the settings keep of the look.

use super::model::Theme;
use super::registry::BUILT_IN;
use super::sync::Skins;
use super::{Appearance, Place};
use crate::prefs::Prefs;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};

/// Picks are kept by profile. Behind that is one for profiles of the connection without a pick, under its id, and one
/// for connections without one, under an empty key. A pick also goes to these two: a profile that is new to the user
/// starts with the look they chose last.
///
/// In the desktop app (`profilePref` in `context.tsx`) the default profile has the slot of the connection, so a pick in
/// another profile changes it too. Here it has one of its own.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Saved {
    #[serde(deserialize_with = "readable_map")]
    picks: HashMap<String, String>,
    #[serde(deserialize_with = "readable_map")]
    modes: HashMap<String, Appearance>,
    #[serde(deserialize_with = "readable")]
    pub installed: Vec<Theme>,
    /// By connection and profile. Kept, so that the first frame after a start has the right colours.
    #[serde(deserialize_with = "readable_map")]
    pub skins: BTreeMap<String, Skins>,
    /// The themes of plugins that are in use, by plugin, for the same reason.
    #[serde(deserialize_with = "readable_lists")]
    pub contributed: BTreeMap<String, Vec<Theme>>,
    /// What the servers have as the font of a profile, by connection and profile.
    #[serde(deserialize_with = "readable_map")]
    pub fonts: HashMap<String, String>,
}

/// Drafts and unsent messages are in the same file. So what cannot be read here, such as a theme of a later version, is
/// left out and does not make the file a damaged one.
pub fn readable<'de, D: Deserializer<'de>, T: DeserializeOwned>(from: D) -> Result<Vec<T>, D::Error> {
    let all = Value::deserialize(from)?;
    Ok(all.as_array().into_iter().flatten().filter_map(|value| T::deserialize(value).ok()).collect())
}

fn readable_map<'de, D, T, M>(from: D) -> Result<M, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned,
    M: FromIterator<(String, T)>,
{
    let all = Value::deserialize(from)?;
    let all = all.as_object().into_iter().flatten();
    Ok(all.filter_map(|(key, value)| Some((key.clone(), T::deserialize(value).ok()?))).collect())
}

fn readable_lists<'de, D: Deserializer<'de>>(from: D) -> Result<BTreeMap<String, Vec<Theme>>, D::Error> {
    #[derive(Deserialize)]
    struct List(#[serde(deserialize_with = "readable")] Vec<Theme>);
    let lists: Vec<(String, List)> = readable_map(from)?;
    Ok(lists.into_iter().map(|(key, list)| (key, list.0)).filter(|(_, themes)| !themes.is_empty()).collect())
}

impl Saved {
    pub fn read<'de, D: Deserializer<'de>>(from: D) -> Result<Saved, D::Error> {
        Ok(Saved::deserialize(Value::deserialize(from)?).unwrap_or_default())
    }
}

impl Place {
    pub fn key(&self) -> String {
        format!("{}/{}", self.connection, self.profile)
    }
}

fn slots(place: Option<&Place>) -> Vec<String> {
    let own = place.map(Place::key);
    let connection = place.map(|place| place.connection.clone());
    own.into_iter().chain(connection).chain([String::new()]).collect()
}

fn look_up<'a, T>(map: &'a HashMap<String, T>, place: Option<&Place>) -> Option<&'a T> {
    slots(place).iter().find_map(|slot| map.get(slot))
}

impl Saved {
    pub fn picked(&self, place: Option<&Place>) -> Option<&str> {
        look_up(&self.picks, place).map(String::as_str)
    }

    pub fn pick(&mut self, place: Option<&Place>, name: &str) {
        self.picks.extend(slots(place).into_iter().map(|slot| (slot, name.to_owned())));
    }

    /// Saves a theme that the user brought, and tells the name it has here. What comes again from the same extension or
    /// file takes the place of what came before. Another theme that is called the same gets a number.
    pub fn import(&mut self, mut theme: Theme) -> String {
        let known = self.installed.iter().find(|known| known.accent_of.is_none() && comes_again(known, &theme));
        // The picks know it by its name.
        let own = known.map(|known| known.name.clone());
        theme.file = theme.file.or_else(|| known?.file.clone());
        let others = || BUILT_IN.iter().chain(&self.installed).filter(|other| Some(&other.name) != own.as_ref());
        if theme.extension().is_none() {
            let taken = |label: &str| others().any(|other| other.label.to_lowercase() == label.to_lowercase());
            theme.label = free(&theme.label, " ", taken);
        }
        theme.name =
            own.clone().unwrap_or_else(|| free(&theme.name, "-", |name| others().any(|other| other.name == name)));
        let name = theme.name.clone();
        self.install(theme);
        name
    }

    /// Takes the place of an installed theme with the same name.
    pub fn install(&mut self, theme: Theme) {
        match self.installed.iter_mut().find(|known| known.name == theme.name) {
            Some(known) => *known = theme,
            None => self.installed.push(theme),
        }
    }

    /// With its copies that have another accent.
    pub fn remove(&mut self, name: &str) {
        let is_it = |theme: &Theme| theme.name == name || theme.accent_of.as_deref() == Some(name);
        let (gone, kept) = std::mem::take(&mut self.installed).into_iter().partition(is_it);
        self.installed = kept;
        let gone: Vec<Theme> = gone;
        self.picks.retain(|_, pick| gone.iter().all(|theme| theme.name != *pick));
    }

    /// Each accent that was tried has made a copy.
    pub fn drop_unused_accents(&mut self) {
        let picks = &self.picks;
        self.installed.retain(|theme| theme.accent_of.is_none() || picks.values().any(|pick| *pick == theme.name));
    }

    pub fn keep_contributed(&mut self, all: &BTreeMap<String, Vec<Theme>>) {
        let copies = self.installed.iter().filter_map(|theme| theme.accent_of.as_ref());
        let used: Vec<&String> = self.picks.values().chain(copies).collect();
        let used = all.iter().map(|(source, themes)| {
            let themes = themes.iter().filter(|theme| used.contains(&&theme.name)).cloned().collect();
            (source.clone(), themes)
        });
        self.contributed = used.filter(|(_, themes): &(_, Vec<Theme>)| !themes.is_empty()).collect();
    }

    pub fn profiles_of(&self, connection: &str) -> Vec<String> {
        let profile = |key: &String| Some(key.strip_prefix(connection)?.strip_prefix('/')?.to_owned());
        self.skins.keys().filter_map(profile).collect()
    }

    /// `keep` gets the keys, which start with the id of a connection.
    pub fn retain(&mut self, keep: impl Fn(&str) -> bool) {
        self.picks.retain(|key, _| keep(key));
        self.modes.retain(|key, _| keep(key));
        self.skins.retain(|key, _| keep(key));
        self.fonts.retain(|key, _| keep(key));
    }
}

/// `text`, or the first of `text 2`, `text 3` … that is not taken.
fn free(text: &str, gap: &str, taken: impl Fn(&str) -> bool) -> String {
    let numbered = (2..).map(|n| format!("{text}{gap}{n}"));
    std::iter::once(text.to_owned()).chain(numbered).find(|text| !taken(text)).expect("the numbers do not end")
}

/// Whether `theme` is `known` again: from the same extension or file, or the same in every colour.
fn comes_again(known: &Theme, theme: &Theme) -> bool {
    match (known.extension(), theme.extension()) {
        (Some(known), Some(id)) => known.eq_ignore_ascii_case(id),
        (None, None) => {
            let number = known.label.strip_prefix(&theme.label);
            let same_label =
                number.is_some_and(|number| number.is_empty() || number.trim_start().parse::<u32>().is_ok());
            known.file.is_some() && known.file == theme.file
                || same_label && (known.light, known.dark) == (theme.light, theme.dark)
        }
        _ => false,
    }
}

/// The mode was one setting for the whole app before. It is the last slot now.
impl Prefs {
    pub fn mode(&self, place: Option<&Place>) -> Appearance {
        look_up(&self.themes.modes, place).copied().unwrap_or(self.appearance)
    }

    pub fn set_mode(&mut self, place: Option<&Place>, mode: Appearance) {
        self.appearance = mode;
        let slots = slots(place).into_iter().filter(|slot| !slot.is_empty());
        self.themes.modes.extend(slots.map(|slot| (slot, mode)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::color::hex;
    use crate::theme::model::Colors;

    fn at(connection: &str, profile: &str) -> Place {
        Place { connection: connection.into(), profile: profile.into() }
    }

    fn theme(name: &str) -> Theme {
        let colors = Colors::seeded(hex(0x101020), hex(0xeeeeee), hex(0xff33aa), true);
        Theme::single(name.into(), name.into(), String::new(), colors)
    }

    #[test]
    fn a_profile_has_its_own_look_or_inherits_one() {
        let (home, work) = (at("home", "default"), at("home", "work"));
        let mut saved = Saved::default();
        assert_eq!(saved.picked(Some(&work)), None);
        saved.pick(Some(&home), "ember");
        assert_eq!(saved.picked(Some(&work)), Some("ember"), "the default profile is the fallback of the others");
        saved.pick(Some(&work), "noir");
        saved.pick(Some(&home), "mono");
        assert_eq!((saved.picked(Some(&work)), saved.picked(Some(&home))), (Some("noir"), Some("mono")));
        assert_eq!(saved.picked(Some(&at("home", "new"))), Some("mono"));
        assert_eq!(saved.picked(Some(&at("away", "work"))), Some("mono"), "another connection has none yet");
        assert_eq!(saved.picked(None), Some("mono"), "the connect screen");
        saved.pick(Some(&at("away", "work")), "slate");
        assert_eq!((saved.picked(Some(&work)), saved.picked(Some(&home))), (Some("noir"), Some("mono")));
        assert_eq!(saved.picked(Some(&at("home", "new"))), Some("mono"));
        assert_eq!(
            saved.picked(Some(&at("away", "default"))),
            Some("slate"),
            "a profile nobody themed gets the last pick"
        );
    }

    #[test]
    fn the_look_of_the_default_profile_is_its_own() {
        let (home, work, new) = (at("home", "default"), at("home", "work"), at("home", "new"));
        let mut prefs = Prefs::default();
        prefs.themes.pick(Some(&home), "ember");
        prefs.set_mode(Some(&home), Appearance::Light);
        prefs.themes.pick(Some(&work), "noir");
        prefs.set_mode(Some(&work), Appearance::Dark);
        let look = |place| (prefs.themes.picked(Some(place)), prefs.mode(Some(place)));
        assert_eq!(look(&home), (Some("ember"), Appearance::Light));
        assert_eq!(look(&work), (Some("noir"), Appearance::Dark));
        assert_eq!(look(&new), (Some("noir"), Appearance::Dark), "without a choice it has the last one");

        // From before it had a place of its own.
        let old = r#"{"picks": {"home": "ember", "home/work": "noir", "": "noir"}}"#;
        let old: Saved = serde_json::from_str(old).unwrap();
        assert_eq!([old.picked(Some(&home)), old.picked(Some(&work))], [Some("ember"), Some("noir")]);
    }

    #[test]
    fn the_mode_follows_the_same_rules() {
        let mut prefs: Prefs = serde_json::from_str(r#"{"appearance": "light"}"#).unwrap();
        let (home, work) = (at("home", "default"), at("home", "work"));
        assert_eq!(prefs.mode(Some(&work)), Appearance::Light, "from before the modes of profiles");
        prefs.set_mode(Some(&work), Appearance::Dark);
        prefs.set_mode(Some(&home), Appearance::System);
        assert_eq!((prefs.mode(Some(&work)), prefs.mode(Some(&home))), (Appearance::Dark, Appearance::System));
        assert_eq!((prefs.mode(None), prefs.mode(Some(&at("away", "x")))), (Appearance::System, Appearance::System));
    }

    #[test]
    fn a_theme_only_takes_the_place_of_itself() {
        let text = |name: &str, ground: &str| {
            let text = format!(r##"{{"name": "{name}", "colors": {{"editor.background": "{ground}"}}}}"##);
            crate::theme::from_text(&text).unwrap()
        };
        let mut saved = Saved::default();
        let spring = saved.import(text("봄", "#fff0f5"));
        assert_ne!(spring, saved.import(text("밤", "#101020")));
        assert_eq!(saved.import(text("봄", "#fff0f5")), spring, "the same again");
        assert_eq!(saved.installed.len(), 2);

        // Another theme of the same name, and that one once more.
        let other = saved.import(text("봄", "#ffffff"));
        assert_ne!(other, spring);
        assert_eq!(saved.installed.last().unwrap().label, "봄 2");
        assert_eq!((saved.import(text("봄", "#ffffff")), saved.installed.len()), (other, 3));
        saved.import(text("Nous", "#ffffff"));
        assert_eq!(saved.installed.last().unwrap().label, "Nous 2", "there is a built-in one");

        // A file that was changed.
        let file = |ground: &str| Theme { file: Some("C:/a.json".into()), ..text("Mine", ground) };
        let mine = saved.import(file("#fafafa"));
        let count = saved.installed.len();
        assert_eq!((saved.import(file("#f0f0f0")), saved.installed.len()), (mine, count));
        assert_eq!(saved.installed.last().unwrap().light.background, hex(0xf0f0f0));
        assert_eq!(saved.installed.last().unwrap().label, "Mine");
    }

    #[test]
    fn an_extension_is_known_by_its_id() {
        let package = |id: &str, ground: &str| {
            let themes = vec![format!(r##"{{"colors": {{"editor.background": "{ground}"}}}}"##)];
            let package = hermes_client::marketplace::Package { id: id.into(), name: "Night".into(), themes };
            crate::theme::from_package(&package).unwrap()
        };
        let mut saved = Saved::default();
        // From a build that knew it by its display name.
        saved.install(Theme { name: "vsc-night".into(), ..package("One.night", "#101010") });
        assert_eq!(saved.import(package("one.night", "#202020")), "vsc-night");
        assert_eq!((saved.installed.len(), saved.installed[0].light.background), (1, hex(0x202020)));
        let two = saved.import(package("Two.night", "#303030"));
        assert_eq!((two.as_str(), saved.installed.len()), ("vsc-two.night", 2));
        assert_eq!(saved.import(package("Two.night", "#404040")), two);
        assert_eq!(saved.installed.len(), 2);
    }

    #[test]
    fn what_nobody_uses_is_dropped() {
        let (home, work) = (at("home", "default"), at("home", "work"));
        let mut saved = Saved::default();
        saved.install(theme("mine"));
        let copy = |accent: u32| theme("mine").with_accent(hex(accent));
        for (place, accent) in [(&work, 0x2ea043), (&home, 0xff6a00), (&home, 0x8a2be2)] {
            saved.install(copy(accent));
            saved.pick(Some(place), &copy(accent).name);
        }
        saved.drop_unused_accents();
        let names = |saved: &Saved| saved.installed.iter().map(|theme| theme.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(&saved), ["mine", "mine-accent-2ea043", "mine-accent-8a2be2"]);

        let all = [("a".to_owned(), vec![theme("one"), theme("two")]), ("b".to_owned(), vec![theme("three")])].into();
        saved.pick(Some(&home), "two");
        saved.keep_contributed(&all);
        assert_eq!(saved.contributed, [("a".to_owned(), vec![theme("two")])].into());

        saved.remove("mine");
        assert!(names(&saved).is_empty());
        assert_eq!(saved.picked(Some(&work)), Some("two"), "its own pick is gone, and it inherits again");
    }

    #[test]
    fn what_cannot_be_read_costs_nothing_else() {
        let good = serde_json::to_value(theme("mine")).unwrap();
        let bad = serde_json::json!({"name": "broken", "label": "Broken", "colors": {"background": "pink"}});
        let skins = |themes| serde_json::json!({"current": "mine", "themes": themes});
        let json = serde_json::json!({
            "drafts": {"home/default/new": "half a sentence"},
            "themes": {
                "picks": {"home": "mine", "away": 7},
                "modes": {"home": "dark", "away": "sepia"},
                "installed": [bad, good, 3],
                "skins": {"home/default": skins(vec![bad.clone(), good.clone()]), "away/default": "x"},
                "contributed": {"a": [bad, good], "b": {}},
                "fonts": null,
            },
        });
        let prefs: Prefs = serde_json::from_value(json).unwrap();
        assert_eq!(prefs.drafts.len(), 1);
        let themes = &prefs.themes;
        let one = vec![theme("mine")];
        assert_eq!((&themes.installed, themes.picked(Some(&at("home", "x")))), (&one, Some("mine")));
        assert_eq!((themes.skins["home/default"].themes.clone(), themes.skins.len()), (one.clone(), 1));
        assert_eq!((themes.contributed["a"].clone(), themes.contributed.len()), (one, 1));
        assert_eq!(prefs.mode(Some(&at("home", "default"))), Appearance::Dark);
        let prefs: Prefs = serde_json::from_str(r#"{"text_size": 125, "themes": 1}"#).unwrap();
        assert_eq!(prefs.text_size, 125);
    }

    #[test]
    fn the_settings_survive_a_restart() {
        let mut saved = Saved::default();
        saved.install(theme("mine").with_accent(hex(0x2ea043)));
        saved.pick(Some(&at("home", "work")), "mine-accent-2ea043");
        let again: Saved = serde_json::from_str(&serde_json::to_string(&saved).unwrap()).unwrap();
        assert_eq!(again.installed, saved.installed);
        assert_eq!(again.picked(None), Some("mine-accent-2ea043"));
    }
}
