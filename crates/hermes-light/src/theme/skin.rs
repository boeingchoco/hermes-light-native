//! A skin of the server (`skin.ts` of the desktop app). It is made for terminals, so only a few of its colours are used,
//! and it has one look for both modes. Its style sheet needs a browser engine and is ignored.

use super::color::{BLACK, Rgb, hex};
use super::model::{Colors, Theme, is_dark};
use serde_json::Value;

/// The description of every skin, as in the desktop app. The settings show it in the language of the user.
pub const ABOUT: &str = "Hermes skin";

/// `None` for a skin without a name or without colours.
pub fn to_theme(skin: &Value) -> Option<Theme> {
    let name = name_of(skin)?;
    let map = skin["colors"].as_object()?;
    let pick =
        |keys: &[&str], backdrop: Rgb| keys.iter().find_map(|key| Rgb::from_hex(map.get(*key)?.as_str()?, backdrop));
    let background = pick(&["background", "status_bar_bg"], BLACK);
    let text = pick(&["ui_text", "banner_text", "status_bar_text"], background.unwrap_or(BLACK));
    // Light text is made for a dark terminal.
    let for_dark = || text.is_some_and(|text| text.brightness() > 0.5);
    let background = background.unwrap_or_else(|| hex(if for_dark() { 0x141414 } else { 0xf7f7f8 }));
    let dark = is_dark(background);
    let foreground = text.unwrap_or(hex(if dark { 0xe6e6e6 } else { 0x161616 }));
    let accent = pick(&["ui_accent", "banner_accent", "banner_title"], background);
    let accent = accent.unwrap_or(foreground.mix(background, 0.55));
    let sidebar = background.mix(foreground, if dark { 0.02 } else { 0.012 });
    let mut colors = Colors::seeded(background, foreground, accent.ensure(sidebar, 4.5), dark);
    colors.border = pick(&["ui_border", "banner_border"], background).unwrap_or(colors.border);
    (colors.sidebar_border, colors.user_bubble_border) = (colors.border, colors.border);
    colors.muted_foreground = pick(&["banner_dim", "session_border"], background).unwrap_or(colors.muted_foreground);
    colors.input = pick(&["completion_menu_bg"], background).unwrap_or(colors.input);
    colors.destructive = pick(&["ui_error"], background).unwrap_or(colors.destructive);
    colors.destructive_foreground = colors.destructive.ink();
    colors.user_bubble = background.mix(colors.primary, if dark { 0.18 } else { 0.12 });
    let mut letters = name.chars();
    let label = letters.next().into_iter().flat_map(char::to_uppercase).chain(letters).collect();
    Some(Theme::single(name.to_owned(), label, ABOUT.into(), colors))
}

pub fn name_of(skin: &Value) -> Option<&str> {
    skin["name"].as_str().map(str::trim).filter(|name| !name.is_empty())
}
