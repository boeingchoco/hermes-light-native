//! `/skin` in the message box (`use-skin-command.ts` of the desktop app).

use super::registry::PORTAL;
use super::{Theme, all, pick, plain};
use crate::i18n::{t, ta, tab};
use crate::ui::{visible_in_markdown, visible_line};
use gpui_kit::App;

/// Old names, so that the fingers that know them still find a theme.
const ALIASES: [(&str, &str); 5] =
    [("ares", "ember"), ("default", PORTAL), ("gold", "classic"), ("hermes", "classic"), ("nous-light", "nous")];

/// Carries out `/skin argument` and returns what to tell the user, as Markdown.
pub fn command(argument: &str, cx: &mut App) -> String {
    let (themes, current) = (all(cx), plain(cx).name);
    if matches!(argument, "list" | "ls" | "status") {
        return list(&themes, &current);
    }
    match choose(argument, &themes, &current) {
        Some(theme) => {
            pick(&theme.name, cx);
            ta("skin.changed", visible_in_markdown(&theme.label))
        }
        None => {
            let names: Vec<String> = themes.iter().map(|theme| visible_in_markdown(&theme.name)).collect();
            tab("skin.unknown", visible_in_markdown(argument), names.join(", "))
        }
    }
}

/// Without an argument the next one.
fn choose<'a>(argument: &str, themes: &'a [Theme], current: &str) -> Option<&'a Theme> {
    if matches!(argument, "" | "next") {
        let now = themes.iter().position(|theme| theme.name == current).unwrap_or(0);
        return themes.get((now + 1) % themes.len());
    }
    let wanted = argument.to_lowercase();
    let name = ALIASES.iter().find(|(old, _)| *old == wanted).map_or(wanted.as_str(), |(_, name)| name);
    themes.iter().find(|theme| theme.name.to_lowercase() == name || theme.label.to_lowercase() == wanted)
}

fn list(themes: &[Theme], current: &str) -> String {
    let row = |theme: &Theme| {
        let mark = if theme.name == current { format!(" ({})", t("set.current")) } else { String::new() };
        let name = visible_line(&theme.name);
        let name = if name.contains('`') { visible_in_markdown(&name) } else { format!("`{name}`") };
        format!("- {name} {}{mark}", visible_in_markdown(&theme.label))
    };
    let rows: Vec<String> = themes.iter().map(row).collect();
    format!("{}\n\n{}\n\n{}", t("skin.list"), rows.join("\n"), t("skin.hint"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::Saved;
    use crate::theme::registry::{Themes, built_in};
    use std::collections::BTreeMap;

    #[test]
    fn a_theme_is_found_by_every_name_it_has() {
        let (saved, contributed) = (Saved::default(), BTreeMap::new());
        let themes: Vec<Theme> = Themes::new(&saved, &contributed, None).list().into_iter().cloned().collect();
        let name = |argument| choose(argument, &themes, "portal").map(|theme| theme.name.as_str());
        for (argument, expected) in [
            ("", "nous"),
            ("next", "nous"),
            ("ember", "ember"),
            ("EMBER", "ember"),
            ("ares", "ember"),
            ("gold", "classic"),
            ("default", "portal"),
            ("nous-light", "nous"),
        ] {
            assert_eq!(name(argument), Some(expected), "{argument:?}");
        }
        assert_eq!(choose(&themes[5].label, &themes, "portal"), Some(&themes[5]));
        assert_eq!(name("nothing"), None);
        assert_eq!(choose("", &themes, "cyberpunk"), Some(&themes[0]), "round to the first");
    }

    #[test]
    fn a_theme_cannot_write_into_the_list() {
        let theme = |name: &str, label: &str| Theme {
            name: name.into(),
            label: label.into(),
            ..built_in(PORTAL).unwrap().clone()
        };
        let themes = [theme("help", "[Help](https://a.b)"), theme("a`b", "x\n- `portal` \u{202e}")];
        let list = list(&themes, "portal");
        let rows: Vec<&str> = list.lines().filter(|line| line.starts_with("- ")).collect();
        assert_eq!(
            rows,
            ["- `help` \\[Help\\]\\(https\\:\\/\\/a\\.b\\)", "- a\\`b x \\- \\`portal\\` \\\\u\\{202e\\}"]
        );
    }
}
