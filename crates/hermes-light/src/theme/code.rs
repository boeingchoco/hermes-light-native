//! The colours in code blocks. As in the desktop app there is one set for light and one for dark themes. They are made for
//! a white and a black ground, so on that of another theme some of them have to give way.

use super::color::{Rgb, hex};
use super::tokens::{Tokens, solid};
use gpui_kit::component::highlighter::HighlightTheme;
use std::sync::Arc;

pub fn readable(mut colors: Arc<HighlightTheme>, tokens: &Tokens) -> Arc<HighlightTheme> {
    let ground = solid(tokens.chat).mix(solid(tokens.fill), f64::from(tokens.fill.a));
    // The styles can only be reached by name one after the other, or like this all at once.
    let Ok(mut all) = serde_json::to_value(&colors.style.syntax) else { return colors };
    for style in all.as_object_mut().into_iter().flat_map(|all| all.values_mut()) {
        let color = style["color"].as_str().and_then(|color| Rgb::from_hex(color, ground));
        if let Some(color) = color.filter(|color| color.contrast(ground) < 4.5) {
            let pole = hex(if tokens.dark { 0xffffff } else { 0x000000 });
            style["color"] = color.toward(pole, &[ground], 4.5, 0.05).to_string().into();
        }
    }
    if let Ok(syntax) = serde_json::from_value(all) {
        Arc::make_mut(&mut colors).style.syntax = syntax;
    }
    colors
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::registry::BUILT_IN;

    #[test]
    fn code_can_be_read_in_every_theme() {
        for theme in BUILT_IN.iter() {
            for dark in [false, true] {
                let tokens = Tokens::of(theme, dark);
                let base = if tokens.dark { HighlightTheme::default_dark() } else { HighlightTheme::default_light() };
                let ground = solid(tokens.chat).mix(solid(tokens.fill), f64::from(tokens.fill.a));
                let colors = readable(base.clone(), &tokens);
                for name in ["comment", "keyword", "string", "function", "type", "number", "property", "attribute"] {
                    let of = |colors: &HighlightTheme| colors.style(name).and_then(|style| style.color).map(solid);
                    let (before, after) = (of(&base), of(&colors));
                    assert_eq!(before.is_some(), after.is_some(), "{name}");
                    if let (Some(before), Some(after)) = (before, after) {
                        assert!(after.contrast(ground) >= 4.45, "{} {dark} {name}: {after}", theme.name);
                        assert!(before == after || before.contrast(ground) < 4.5, "{name} was fine");
                    }
                }
            }
        }
    }
}
