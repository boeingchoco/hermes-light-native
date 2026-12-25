//! Themes of VS Code (`vscode.ts` and `install.ts` of the desktop app).

use super::color::{BLACK, Rgb, hex};
use super::model::{Colors, Theme, is_dark};
use hermes_client::marketplace::{MAX_FILE, Package};
use serde_json::{Map, Value};

/// What the description of a theme from the Marketplace starts with. The id of the extension follows.
const FROM: &str = "VS Code · ";

/// No built-in theme has a name like this.
const PREFIX: &str = "vsc-";

/// One file, for both modes. It takes as much work as it is long, so not on the thread of the window.
pub fn from_text(text: &str) -> Option<Theme> {
    if text.len() > MAX_FILE {
        return None;
    }
    let raw = parse(text)?;
    let (colors, _) = convert(&raw)?;
    let label = raw["name"].as_str().map(str::trim).filter(|name| !name.is_empty()).unwrap_or("VS Code Theme");
    let label: String = label.chars().take(60).collect();
    Some(Theme::single(slug(&label), label, "VS Code".into(), colors))
}

/// All themes of an extension as one: its first light one for the light mode, its first dark one for the dark mode. With
/// one kind only, that is used for both.
pub fn from_package(package: &Package) -> Option<Theme> {
    let variants: Vec<_> = package.themes.iter().filter_map(|text| convert(&parse(text)?)).collect();
    let first = variants.first()?.0;
    let of = |wanted: bool| variants.iter().find(|(_, dark)| *dark == wanted).map_or(first, |(colors, _)| *colors);
    Some(Theme {
        // Extensions can share a display name, but not an id.
        name: format!("{PREFIX}{}", package.id.to_lowercase()),
        label: package.name.clone(),
        description: format!("{FROM}{}", package.id),
        light: of(false),
        dark: Some(of(true)),
        accent_of: None,
        file: None,
    })
}

impl Theme {
    /// The extension this theme was made from.
    pub fn extension(&self) -> Option<&str> {
        self.description.strip_prefix(FROM)
    }
}

fn slug(name: &str) -> String {
    let words = name.to_lowercase();
    let words = words.split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty());
    let slug: String = words.collect::<Vec<_>>().join("-").chars().take(48).collect();
    format!("{PREFIX}{}", if slug.is_empty() { "theme" } else { &slug })
}

fn parse(text: &str) -> Option<Value> {
    serde_json::from_str(&plain_json(text)).ok().filter(Value::is_object)
}

/// Theme files have comments and commas before a closing bracket.
fn plain_json(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.trim_start_matches('\u{feff}').chars().peekable();
    while let Some(c) = chars.next() {
        match (c, chars.peek()) {
            ('"', _) => {
                out.push(c);
                while let Some(c) = chars.next() {
                    out.push(c);
                    match c {
                        '\\' => out.extend(chars.next()),
                        '"' => break,
                        _ => {}
                    }
                }
            }
            ('/', Some('/')) => while chars.next_if(|c| *c != '\n').is_some() {},
            ('/', Some('*')) => {
                chars.next();
                let mut last = ' ';
                for c in chars.by_ref() {
                    if (last, c) == ('*', '/') {
                        break;
                    }
                    last = c;
                }
            }
            (']' | '}', _) => {
                let kept = out.trim_end().trim_end_matches(',').len();
                out.truncate(kept);
                out.push(c);
            }
            _ => out.push(c),
        }
    }
    out
}

/// The palette, and whether the theme is a dark one. A theme has hundreds of colours. A few of them carry the look, and
/// the others follow from these.
fn convert(raw: &Value) -> Option<(Colors, bool)> {
    let map = raw["colors"].as_object()?;
    let background = pick(map, &["editor.background", "editorPane.background", "editorGroup.background"], BLACK);
    let kind = raw["type"].as_str().unwrap_or_default().to_lowercase();
    let dark = match kind.as_str() {
        kind if kind.contains("light") => false,
        kind if kind.contains("dark") || kind == "hc" || kind == "hc-black" => true,
        _ => background.is_none_or(is_dark),
    };
    let background = background.unwrap_or(hex(if dark { 0x1e1e1e } else { 0xffffff }));
    let take = |keys: &[&str], other: Rgb| pick(map, keys, background).unwrap_or(other);
    let foreground = take(&["editor.foreground", "foreground"], hex(if dark { 0xd4d4d4 } else { 0x1f1f1f }));
    let accent = take(
        &[
            "button.background",
            "textLink.activeForeground",
            "textLink.foreground",
            "activityBarBadge.background",
            "badge.background",
            "progressBar.background",
            "pickerGroup.foreground",
            "list.highlightForeground",
            "editorLink.activeForeground",
            // Later than the others: many themes have a grey here.
            "focusBorder",
            "tab.activeBorder",
            "statusBarItem.remoteBackground",
        ],
        foreground.mix(background, 0.55),
    );
    let sidebar = background.mix(foreground, if dark { 0.02 } else { 0.012 });
    let sidebar = take(&["sideBar.background", "activityBar.background"], sidebar);
    let mut colors = Colors::seeded(background, foreground, accent.ensure(sidebar, 4.5), dark);
    colors.sidebar_background = sidebar;
    let elevated = [
        "editorWidget.background",
        "dropdown.background",
        "menu.background",
        "quickInput.background",
        "editorSuggestWidget.background",
    ];
    colors.popover = take(&elevated, colors.popover);
    let card = ["sideBarSectionHeader.background", "tab.inactiveBackground", "editorGroupHeader.tabsBackground"];
    colors.card = take(&card, colors.card);
    colors.user_bubble = colors.card.mix(colors.primary, if dark { 0.18 } else { 0.12 });
    let border =
        ["panel.border", "editorGroup.border", "sideBar.border", "contrastBorder", "widget.border", "input.border"];
    colors.border = take(&border, colors.border);
    (colors.sidebar_border, colors.user_bubble_border) = (colors.border, colors.border);
    colors.input = take(&["input.background", "dropdown.background", "quickInput.background"], colors.input);
    let muted =
        ["descriptionForeground", "editorLineNumber.foreground", "tab.inactiveForeground", "disabledForeground"];
    colors.muted_foreground = take(&muted, colors.muted_foreground);
    let error = [
        "editorError.foreground",
        "errorForeground",
        "editorOverviewRuler.errorForeground",
        "notificationsErrorIcon.foreground",
    ];
    colors.destructive = take(&error, colors.destructive);
    colors.destructive_foreground = colors.destructive.ink();
    Some((colors, dark))
}

fn pick(map: &Map<String, Value>, keys: &[&str], backdrop: Rgb) -> Option<Rgb> {
    keys.iter().find_map(|key| Rgb::from_hex(map.get(*key)?.as_str()?, backdrop))
}
