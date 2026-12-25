//! The font of a profile (`chat-font.ts` of the desktop app). The server keeps it, as `desktop.font_family`, so every
//! computer of the user has it, but not every computer has the font.

use super::FONT;
use gpui_kit::{App, Font, FontFallbacks, SharedString, font};

/// The names in a CSS font list.
fn names(list: &str) -> Vec<String> {
    let (mut names, mut quote) = (vec![String::new()], None);
    for c in list.chars() {
        match (c, quote) {
            ('"' | '\'', None) => quote = Some(c),
            (c, Some(open)) if c == open => quote = None,
            (',', None) => names.push(String::new()),
            (c, _) => names.last_mut().expect("there is always one").push(c),
        }
    }
    names.into_iter().map(|name| name.trim().to_owned()).filter(|name| !name.is_empty()).collect()
}

/// The first font of the list that this computer has, by its own name.
pub fn installed(list: &str, cx: &App) -> Option<SharedString> {
    let names = names(list);
    if names.is_empty() {
        return None;
    }
    let (system, known) = (cx.text_system(), cx.text_system().all_font_names());
    // A font can have a second name in another language, which the list does not have.
    let none = system.resolve_font(&font("no font has this name"));
    names.into_iter().find_map(|name| {
        let listed = known.iter().find(|known| known.to_lowercase() == name.to_lowercase()).cloned();
        listed.or_else(|| Some(name).filter(|name| system.resolve_font(&font(name.clone())) != none)).map(Into::into)
    })
}

/// Fonts whose names hold `text`, those that start with it first.
pub fn suggest(text: &str, cx: &App) -> Vec<String> {
    const MOST: usize = 6;
    let text = text.trim().to_lowercase();
    let mut found = cx.text_system().all_font_names();
    // Names with a dot or an @ are parts of the system.
    found.retain(|name| !name.starts_with(['.', '@']) && name.to_lowercase().contains(&text));
    found.sort_by_key(|name| !name.to_lowercase().starts_with(&text));
    found.truncate(MOST);
    found
}

/// For the root of a window. What a font of the user has no letters for, such as Korean, comes from the one of the app.
pub fn with_fallback(family: SharedString) -> Font {
    let fallbacks = (family != FONT).then(|| FontFallbacks::from_fonts(vec![FONT.into()]));
    Font { fallbacks, ..font(family) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_font_list_is_read_as_css_does() {
        assert_eq!(names("OpenDyslexic"), ["OpenDyslexic"]);
        assert_eq!(
            names(" 'IBM Plex Sans', \"A, B\" ,Inter, sans-serif,"),
            ["IBM Plex Sans", "A, B", "Inter", "sans-serif"]
        );
        assert!(names(" , '' ").is_empty());
    }
}
