//! What the settings keep of the look.

use super::model::Theme;
use super::sync::Skins;
use super::{Appearance, Place};
use crate::prefs::Prefs;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};

/// Picks are kept as the desktop app does it (`profilePref` in `context.tsx`). A profile has its own one. The default
/// profile of a connection has the one of the connection, which is also for its profiles without one, and an empty key
/// is for connections without one. A pick also goes to the slots behind its own: a profile that is new to the user
/// starts with the look they chose last.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Saved {
    picks: HashMap<String, String>,
    modes: HashMap<String, Appearance>,
    pub installed: Vec<Theme>,
    /// By connection and profile. Kept, so that the first frame after a start has the right colours.
    pub skins: BTreeMap<String, Skins>,
    /// The themes of plugins that are in use, by plugin, for the same reason.
    pub contributed: BTreeMap<String, Vec<Theme>>,
    /// What the servers have as the font of a profile, by connection and profile.
    pub fonts: HashMap<String, String>,
}

impl Place {
    pub fn key(&self) -> String {
        format!("{}/{}", self.connection, self.profile)
    }
}

fn slots(place: Option<&Place>) -> Vec<String> {
    let own = place.filter(|place| place.profile != "default").map(Place::key);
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
    fn the_settings_survive_a_restart() {
        let mut saved = Saved::default();
        saved.install(theme("mine").with_accent(hex(0x2ea043)));
        saved.pick(Some(&at("home", "work")), "mine-accent-2ea043");
        let again: Saved = serde_json::from_str(&serde_json::to_string(&saved).unwrap()).unwrap();
        assert_eq!(again.installed, saved.installed);
        assert_eq!(again.picked(None), Some("mine-accent-2ea043"));
    }
}
