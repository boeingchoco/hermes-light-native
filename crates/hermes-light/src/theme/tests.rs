//! `tests/fixtures/themes.json` holds what the functions of the desktop app v1.1.0 return for the same input. Both apps
//! have to make the same colours: a theme can be saved by one and compared with the other on the same screen.

use super::color::{BLACK, Rgb};
use super::model::{Colors, Theme};
use super::registry::built_in;
use super::{from_package, from_text, skin};
use hermes_client::marketplace::Package;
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
    for junk in ["", "[]", "{", "{\"name\": \"x\"}", "{\"colors\": []}", "<html>", "\"colors\""] {
        assert!(from_text(junk).is_none(), "{junk:?}");
    }
}

#[test]
fn an_extension_becomes_one_theme() {
    let texts: Vec<String> = all("files").iter().rev().map(|case| case["text"].as_str().unwrap().into()).collect();
    let package = |themes| Package { id: "someone.paper-ink".into(), name: "Paper & Ink 2.0".into(), themes };
    let theme = from_package(&package(texts.clone())).unwrap();
    same(&theme, &EXPECTED["extension"]);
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
