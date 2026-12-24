//! Which themes there are and which one a profile has (`presets.ts`, `user-themes.ts` and `context.tsx` of the desktop
//! app).

use super::model::Theme;
use super::saved::Saved;
use super::{Place, sync::Skins};
use std::collections::BTreeMap;
use std::sync::LazyLock;

/// The theme of a new installation.
pub const PORTAL: &str = "portal";
/// Names that stand for the default. The stock skin of a server is one of them.
const RETIRED: [&str; 3] = ["default", "gold", "nous-light"];

/// Made by `tools/themes.mjs` from the sources of the desktop app.
pub static BUILT_IN: LazyLock<Vec<Theme>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../../assets/themes.json")).expect("themes.json is valid")
});

pub fn built_in(name: &str) -> Option<&'static Theme> {
    BUILT_IN.iter().find(|theme| theme.name == name)
}

pub fn is_retired(name: &str) -> bool {
    RETIRED.contains(&name)
}

/// The name of the theme that `name` stands for.
pub fn name_of(name: &str) -> &str {
    if is_retired(name) { PORTAL } else { name }
}

/// The themes of all sources, seen from one profile. The same name can come from several of them: built-in themes win,
/// then the installed ones of the user, then skins of servers, then plugins.
pub struct Themes<'a> {
    saved: &'a Saved,
    contributed: &'a BTreeMap<String, Vec<Theme>>,
    place: Option<&'a Place>,
}

impl<'a> Themes<'a> {
    pub fn new(saved: &'a Saved, contributed: &'a BTreeMap<String, Vec<Theme>>, place: Option<&'a Place>) -> Self {
        Themes { saved, contributed, place }
    }

    pub fn find(&self, name: &str) -> Option<&'a Theme> {
        let named = |theme: &&'a Theme| theme.name == name;
        built_in(name)
            .or_else(|| self.saved.installed.iter().find(named))
            .or_else(|| self.skins().find(named))
            .or_else(|| self.contributed.values().flatten().find(named))
    }

    /// Built-in, contributed, of servers, installed. A copy with another accent is not listed: it is a way to use the
    /// theme it was made from.
    pub fn list(&self) -> Vec<&'a Theme> {
        let others = self.contributed.values().flatten().chain(self.skins()).chain(&self.saved.installed);
        let mut list: Vec<&Theme> = BUILT_IN.iter().collect();
        for theme in others {
            let wins = self.find(&theme.name).is_some_and(|winner| std::ptr::eq(winner, theme));
            if wins && std::ptr::eq(self.plain_of(theme), theme) {
                list.push(theme);
            }
        }
        list
    }

    /// Two profiles can each have a skin of the same name. The own one comes first, then those of the same server.
    fn skins(&self) -> impl Iterator<Item = &'a Theme> {
        let (own, server) = match self.place {
            Some(place) => (place.key(), format!("{}/", place.connection)),
            None => (String::new(), "/".into()),
        };
        let rank = move |key: &str| if key == own { 0 } else { 2 - usize::from(key.starts_with(&server)) };
        let mut all: Vec<(&String, &Skins)> = self.saved.skins.iter().collect();
        all.sort_by_key(|(key, _)| rank(key));
        all.into_iter().flat_map(|(_, skins)| &skins.themes)
    }

    /// Connection and profile of a skin of a server.
    pub fn owner(&self, theme: &Theme) -> Option<&'a str> {
        let has = |skins: &Skins| skins.themes.iter().any(|skin| std::ptr::eq(skin, theme));
        self.saved.skins.iter().find(|(_, skins)| has(skins)).map(|(owner, _)| owner.as_str())
    }

    /// A pick of the user, or else the skin the server has for the profile, or else the default. A pick that cannot be
    /// found stays saved: its plugin or its server may come back.
    pub fn chosen(&self) -> &'a Theme {
        let skin = || self.saved.skins.get(&self.place?.key())?.current.as_deref();
        let name = self.saved.picked(self.place).or_else(skin).map(name_of);
        name.and_then(|name| self.find(name)).or_else(|| built_in(PORTAL)).expect("the default theme is built in")
    }

    /// The chosen theme, with the accent it has by itself.
    pub fn plain(&self) -> &'a Theme {
        self.plain_of(self.chosen())
    }

    fn plain_of(&self, theme: &'a Theme) -> &'a Theme {
        theme.accent_of.as_deref().and_then(|name| self.find(name)).unwrap_or(theme)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::color::hex;
    use crate::theme::model::Colors;

    fn theme(name: &str, background: u32) -> Theme {
        let colors = Colors::seeded(hex(background), hex(0xeeeeee), hex(0xff33aa), true);
        Theme::single(name.into(), name.to_uppercase(), String::new(), colors)
    }

    fn at(profile: &str) -> Place {
        Place { connection: "home".into(), profile: profile.into() }
    }

    fn names(themes: &Themes) -> Vec<String> {
        themes.list().iter().skip(BUILT_IN.len()).map(|theme| theme.name.clone()).collect()
    }

    #[test]
    fn the_built_in_themes_are_those_of_the_desktop_app() {
        let names: Vec<&str> = BUILT_IN.iter().map(|theme| theme.name.as_str()).collect();
        let expected = [
            "portal",
            "nous",
            "github",
            "catppuccin",
            "everforest",
            "solarized",
            "nous-alt",
            "classic",
            "midnight",
            "ember",
            "mono",
            "noir",
            "slate",
            "cyberpunk",
        ];
        assert_eq!(names, expected);
        assert_eq!(built_in("noir").unwrap().palette(false).background, hex(0xfafafa));
        assert_eq!(built_in("noir").unwrap().palette(true).background, hex(0x09090b));
        assert!(built_in("default").is_none());
    }

    #[test]
    fn a_name_is_taken_by_the_first_source() {
        let mut saved = Saved::default();
        saved.install(theme("mine", 1));
        saved.install(theme("both", 1));
        saved
            .skins
            .insert("home/default".into(), Skins { current: None, themes: vec![theme("both", 2), theme("neon", 2)] });
        let contributed = [("plugin".to_owned(), vec![theme("mono", 3), theme("neon", 3), theme("extra", 3)])].into();
        let themes = Themes::new(&saved, &contributed, None);
        assert_eq!(names(&themes), ["extra", "neon", "mine", "both"]);
        let ground = |name: &str| themes.find(name).unwrap().light.background;
        assert_eq!([ground("both"), ground("neon"), ground("extra")], [1, 2, 3].map(hex));
        assert_ne!(ground("mono"), hex(3), "a built-in theme cannot be replaced");
    }

    #[test]
    fn each_profile_sees_its_own_copy_of_a_skin() {
        let mut saved = Saved::default();
        let places = [("away/default", 4), ("home/default", 1), ("home/work", 2)];
        for (key, background) in places {
            saved.skins.insert(key.into(), Skins { current: None, themes: vec![theme("neon", background)] });
        }
        let contributed = BTreeMap::new();
        for (place, background) in [(at("work"), 2), (at("default"), 1), (at("other"), 1)] {
            let themes = Themes::new(&saved, &contributed, Some(&place));
            assert_eq!(themes.find("neon").unwrap().light.background, hex(background), "{place:?}");
            assert_eq!(names(&themes), ["neon"]);
        }
    }

    #[test]
    fn a_pick_comes_before_the_skin_of_the_server() {
        let place = at("default");
        let mut saved = Saved::default();
        saved.skins.insert(place.key(), Skins { current: Some("neon".into()), themes: vec![theme("neon", 1)] });
        let contributed = BTreeMap::new();
        let chosen =
            |saved: &Saved, place: Option<&Place>| Themes::new(saved, &contributed, place).chosen().name.clone();
        assert_eq!(chosen(&saved, Some(&place)), "neon");
        assert_eq!(chosen(&saved, Some(&at("work"))), PORTAL);
        assert_eq!(chosen(&saved, None), PORTAL);
        saved.pick(Some(&place), "ember");
        assert_eq!(chosen(&saved, Some(&place)), "ember");
        saved.pick(Some(&place), "gone");
        assert_eq!(chosen(&saved, Some(&place)), PORTAL);
        saved.pick(Some(&place), "gold");
        assert_eq!(chosen(&saved, Some(&place)), PORTAL);
    }

    #[test]
    fn a_copy_with_another_accent_is_not_a_theme_of_its_own() {
        let ember = built_in("ember").unwrap();
        let mut saved = Saved::default();
        saved.install(ember.with_accent(hex(0x2ea043)));
        saved.pick(None, "ember-accent-2ea043");
        let contributed = BTreeMap::new();
        let themes = Themes::new(&saved, &contributed, None);
        assert_eq!((themes.chosen().name.as_str(), themes.plain().name.as_str()), ("ember-accent-2ea043", "ember"));
        assert!(names(&themes).is_empty());
        // Its theme is gone, but not the copy.
        saved.installed[0].accent_of = Some("gone".into());
        assert_eq!(names(&Themes::new(&saved, &contributed, None)), ["ember-accent-2ea043"]);
    }
}
