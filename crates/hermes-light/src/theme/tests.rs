//! `tests/fixtures/themes.json` holds what the functions of the desktop app v1.1.0 return for the same input. Both apps
//! have to make the same colours: a theme can be saved by one and compared with the other on the same screen.

use super::color::{BLACK, Rgb, hex};
use super::model::{Colors, Theme};
use super::registry::{Themes, built_in};
use super::saved::Saved;
use super::{Place, State, from_package, from_text, skin};
use hermes_client::marketplace::{MAX_FILE, Package};
use serde_json::{Value, json};
use std::sync::LazyLock;

static EXPECTED: LazyLock<Value> =
    LazyLock::new(|| serde_json::from_str(include_str!("../../tests/fixtures/themes.json")).unwrap());

fn all(key: &str) -> &'static [Value] {
    EXPECTED[key].as_array().unwrap()
}

/// The desktop app leaves some colours out. Then it does not matter what is here.
fn same_colors(mine: &Colors, theirs: &Value, what: &str) {
    let mine = serde_json::to_value(mine).unwrap();
    for (key, color) in theirs.as_object().unwrap() {
        assert_eq!(mine[key], Rgb::parse(color.as_str().unwrap(), BLACK).unwrap().to_string(), "{what}: {key}");
    }
}

fn same(mine: &Theme, theirs: &Value) {
    assert_eq!(json!([mine.name, mine.label]), json!([theirs["name"], theirs["label"]]));
    same_colors(&mine.palette(false), &theirs["colors"], &mine.name);
    same_colors(&mine.palette(true), theirs.get("darkColors").unwrap_or(&theirs["colors"]), &mine.name);
}

#[test]
fn a_dark_theme_gets_the_same_light_colours() {
    for case in all("light") {
        let theme = built_in(case["name"].as_str().unwrap()).unwrap();
        same_colors(&theme.palette(false), &case["colors"], &theme.name);
    }
}

#[test]
fn an_accent_moves_the_same_colours() {
    for case in all("accents") {
        let accent = Rgb::parse(case["accent"].as_str().unwrap(), BLACK).unwrap();
        let theme = built_in(case["name"].as_str().unwrap()).unwrap();
        let copy = theme.with_accent(accent);
        same_colors(&copy.palette(case["dark"] == true), &case["colors"], &copy.name);
        assert_eq!((copy.picked_accent(), copy.accent_of.as_deref()), (Some(accent), Some(theme.name.as_str())));
        assert_eq!(copy.label, format!("{} · {accent}", theme.label));
        assert_eq!(&theme.with_accent(theme.light.primary), theme, "its own accent is no copy");
    }
}

#[test]
fn a_file_of_vs_code_gives_the_same_theme() {
    for case in all("files") {
        same(&from_text(case["text"].as_str().unwrap()).unwrap(), &case["theme"]);
    }
    // The desktop app takes these for comments.
    let strings = r##"{"name": "a // b /* c */", "colors": {"editor.background": "#fff",}}"##;
    assert_eq!(from_text(strings).unwrap().label, "a // b /* c */");
    let long = |spaces| format!("{{{}\"colors\": {{\"editor.background\": \"#fff\"}}}}", " ".repeat(spaces));
    assert!(from_text(&long(1000)).is_some() && from_text(&long(MAX_FILE)).is_none());
    for junk in ["", "[]", "{", "{\"name\": \"x\"}", "{\"colors\": []}", "<html>", "\"colors\""] {
        assert!(from_text(junk).is_none(), "{junk:?}");
    }
}

#[test]
fn an_extension_becomes_one_theme() {
    let texts: Vec<String> = all("files").iter().rev().map(|case| case["text"].as_str().unwrap().into()).collect();
    let package = |themes| Package { id: "someone.paper-ink".into(), name: "Paper & Ink 2.0".into(), themes };
    let theme = from_package(&package(texts.clone())).unwrap();
    // The desktop app knows it by its display name, which others can have too.
    same(&Theme { name: "vsc-paper-ink-2-0".into(), ..theme.clone() }, &EXPECTED["extension"]);
    assert_eq!(theme.name, "vsc-someone.paper-ink");
    assert_eq!(theme.extension(), Some("someone.paper-ink"));
    let only_dark = from_package(&package(vec!["damaged".into(), texts[0].clone()])).unwrap();
    assert_eq!(only_dark.palette(false), only_dark.palette(true));
    assert!(from_package(&package(vec!["{}".into()])).is_none());
}

#[test]
fn a_skin_of_the_server_gives_the_same_theme() {
    for case in all("skins") {
        same(&skin::to_theme(&case["skin"]).unwrap(), &case["theme"]);
    }
}

#[test]
fn a_theme_is_read_in_the_shape_of_the_desktop_app() {
    let written = json!({
        "name": "mine", "label": "Mine",
        "colors": {"background": "#101010", "foreground": "rgb(240, 240, 240)", "primary": "#f0a", "ring": 7},
        "typography": {"fontSans": "Inter"}, "customCSS": "a {}", "terminal": {"red": "#f00"},
    });
    let theme: Theme = serde_json::from_value(written.clone()).unwrap();
    assert_eq!(theme.light.foreground, Rgb([240; 3]));
    assert_eq!(theme.light.ring, theme.light.primary, "what is missing or no colour follows from the others");
    assert_eq!(serde_json::from_value::<Theme>(serde_json::to_value(&theme).unwrap()).unwrap(), theme);
    let mut broken = written;
    broken["colors"]["primary"] = json!("pink");
    assert!(serde_json::from_value::<Theme>(broken).is_err());
}

fn at(profile: &str) -> Place {
    Place { connection: "home".into(), profile: profile.into() }
}

fn skin_of(name: &str) -> Value {
    json!({"name": name, "colors": {"background": "#101020", "ui_accent": "#ff33aa", "banner_text": "#eeeeee"}})
}

/// The look of the profile on the screen.
fn look(state: &State, saved: &Saved) -> String {
    Themes::new(saved, &state.contributed, state.place.as_ref()).chosen().name.clone()
}

#[test]
fn a_skin_of_the_server_takes_the_place_of_a_pick_only_when_it_changes() {
    let (mut state, mut saved) = (State { place: Some(at("work")), ..State::default() }, Saved::default());
    let greeting = |name: &str| json!({"skin": skin_of(name), "skin_profile": "work"});
    assert!(state.on_ready(&mut saved, "home", &greeting("neon")));
    assert_eq!(look(&state, &saved), "neon", "nothing was picked yet");
    assert!(!state.on_ready(&mut saved, "home", &greeting("neon")), "nothing new");

    state.pick(&mut saved, Some(&at("work")), "ember");
    state.on_ready(&mut saved, "home", &greeting("forest"));
    assert_eq!(look(&state, &saved), "ember", "a connection never replaces a pick");
    assert!(state.on_skin(&mut saved, "home", "work", &skin_of("neon")));
    assert_eq!(look(&state, &saved), "neon");
    state.pick(&mut saved, Some(&at("work")), "ember");
    assert!(!state.on_skin(&mut saved, "home", "work", &skin_of("neon")), "told twice");
    assert_eq!(look(&state, &saved), "ember");
    assert!(state.on_skin(&mut saved, "home", "work", &json!({"name": "default"})));
    assert_eq!(look(&state, &saved), "portal");
    assert!(!state.on_skin(&mut saved, "home", "work", &json!({"colors": {}})));
}

#[test]
fn a_skin_of_a_profile_that_is_not_on_the_screen_changes_nothing_there() {
    let (mut state, mut saved) = (State { place: Some(at("default")), ..State::default() }, Saved::default());
    state.pick(&mut saved, Some(&at("play")), "slate");
    state.pick(&mut saved, Some(&at("default")), "ember");
    let mut told = skin_of("neon");
    told["profile"] = json!(" play ");
    assert!(state.on_skin(&mut saved, "home", "default", &told), "it is kept for later");
    assert_eq!(look(&state, &saved), "ember");
    state.place = Some(at("play"));
    assert_eq!(look(&state, &saved), "slate", "nobody saw the change, so the pick stays");
    assert!(state.on_skin(&mut saved, "home", "default", &told), "now it is a change of what is on the screen");
    assert_eq!(look(&state, &saved), "neon");
    state.place = Some(Place { connection: "away".into(), profile: "play".into() });
    let before = look(&state, &saved);
    state.on_skin(&mut saved, "home", "default", &skin_of("forest"));
    assert_eq!(look(&state, &saved), before, "another server");
}

#[test]
fn a_plugin_replaces_its_themes_and_can_take_them_back() {
    let theme = |name: &str| skin::to_theme(&skin_of(name)).unwrap();
    let (mut state, mut saved) = (State::default(), Saved::default());
    assert!(state.contribute(&mut saved, "a", vec![theme("one"), theme("two")]));
    assert!(state.contribute(&mut saved, "b", vec![theme("three")]));
    assert!(saved.contributed.is_empty(), "only what is in use is saved");
    state.pick(&mut saved, None, "two");
    assert_eq!(saved.contributed, [("a".to_owned(), vec![theme("two")])].into());
    assert!(!state.contribute(&mut saved, "a", vec![theme("one"), theme("two")]), "the same again");

    assert!(state.contribute(&mut saved, "a", vec![theme("one")]));
    assert_eq!((look(&state, &saved).as_str(), saved.contributed.len()), ("portal", 0));
    assert!(state.contribute(&mut saved, "a", vec![theme("two")]));
    assert_eq!(look(&state, &saved), "two", "the pick is still there when the theme comes back");
    assert!(state.contribute(&mut saved, "a", Vec::new()));
    assert_eq!((look(&state, &saved).as_str(), state.contributed.len()), ("portal", 1));
    assert!(!state.contribute(&mut saved, "a", Vec::new()));
}

#[test]
fn two_skins_of_one_name_keep_their_own_colours_with_an_accent() {
    let (mut state, mut saved) = (State::default(), Saved::default());
    let look = |state: &State, saved: &Saved| {
        let theme = Themes::new(saved, &state.contributed, state.place.as_ref()).chosen().clone();
        (theme.light.background, theme.picked_accent())
    };
    let grounds = [("work", "#101020"), ("play", "#300000")];
    for (profile, background) in grounds {
        let mut skin = skin_of("neon");
        skin["colors"]["background"] = json!(background);
        state.place = Some(at(profile));
        state.on_ready(&mut saved, "home", &json!({"skin": skin, "skin_profile": profile}));
        state.pick(&mut saved, Some(&at(profile)), "neon");
        state.set_accent(&mut saved, Some(hex(0x2ea043)));
    }
    for (profile, background) in grounds {
        state.place = Some(at(profile));
        assert_eq!(look(&state, &saved), (Rgb::parse(background, BLACK).unwrap(), Some(hex(0x2ea043))), "{profile}");
    }
    state.set_accent(&mut saved, None);
    assert_eq!(look(&state, &saved), (hex(0x300000), None));
}

#[test]
fn a_late_theme_does_not_replace_a_later_choice() {
    let theme =
        |name: &str| from_text(&format!(r##"{{"name": "{name}", "colors": {{"editor.background": "#fff"}}}}"##));
    let theme = |name: &str| theme(name).unwrap();
    let (mut state, mut saved) = (State { place: Some(at("work")), ..State::default() }, Saved::default());
    let here = || Some(at("work"));
    let first = state.wish(here());
    state.install(&mut saved, theme("first"), &first);
    assert_eq!(look(&state, &saved), "vsc-first");

    let ground = Rgb([1; 3]);
    let mut namesake = theme("first");
    namesake.light.background = ground;
    let wish = state.wish(here());
    state.install(&mut saved, namesake, &wish);
    assert_eq!(look(&state, &saved), "vsc-first-2", "another theme with that name");

    let late = state.wish(here());
    state.pick(&mut saved, here().as_ref(), "ember");
    state.install(&mut saved, theme("late"), &late);
    assert_eq!((look(&state, &saved).as_str(), saved.installed.len()), ("ember", 3), "it is there, but not chosen");

    let (slow, quick) = (state.wish(here()), state.wish(here()));
    state.install(&mut saved, theme("quick"), &quick);
    state.install(&mut saved, theme("slow"), &slow);
    assert_eq!(look(&state, &saved), "vsc-quick", "asked for later");

    let left = state.wish(here());
    state.place = Some(at("play"));
    state.pick(&mut saved, Some(&at("play")), "noir");
    let play = state.wish(Some(at("work")));
    for wish in [left, play] {
        state.install(&mut saved, theme("elsewhere"), &wish);
        assert_eq!(look(&state, &saved), "noir", "asked for in another profile");
        assert_eq!(saved.picked(Some(&at("work"))), Some("vsc-quick"));
    }
}
