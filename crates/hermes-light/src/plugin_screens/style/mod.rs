//! What the classes and style sheets of a plugin mean for the native window. Both end in the same typed
//! result. What is unknown is left out, numbers are bounded, and the colours are those of the app's theme.
mod classes;
mod color;
mod css;
mod parts;
#[cfg(test)]
mod tests;

pub use color::{NAMES, Tone, color};
pub use parts::{Room, num};

use crate::theme::Tokens;
use gpui_kit::{Hsla, StyleRefinement, Styled};
use hermes_plugin_host::Look;
use serde_json::Value;

/// How many classes and how many declarations of one look count.
const MOST: usize = 200;

/// What a style refers to: the size of the window and the colours in use.
#[derive(Clone, Copy)]
pub struct Scene {
    pub room: Room,
    pub tk: Tokens,
}

/// A column of a grid.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Track {
    /// A share of what the others leave.
    Share(f32),
    Fixed(parts::Len),
    /// As wide as its widest cell.
    Fit,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Columns {
    /// As many as fit, each at least this wide.
    Fill(parts::Len),
    Equal(u16),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Case {
    Upper,
    Lower,
    Title,
}

/// Everything the layout understands is in `base`. The rest is for the code that draws.
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Style {
    pub base: StyleRefinement,
    pub hover: Option<Box<StyleRefinement>>,
    pub columns: Option<Columns>,
    pub tracks: Vec<Track>,
    /// Number of columns that a cell takes. 0 is the whole row.
    pub span: Option<u16>,
    /// Between the children of a block, across and down.
    pub between: [Option<parts::Len>; 2],
    pub scroll: [bool; 2],
    pub mono: Option<bool>,
    pub case: Option<Case>,
    /// Line breaks and spaces of the text count.
    pub pre: Option<bool>,
    /// Stands in a line of text.
    pub inline: Option<bool>,
    pub spin: bool,
    /// The colour of a letter, for icons and shapes that are drawn from it.
    pub ink: Option<Hsla>,
    /// What only counts for the shapes of a picture, as it was written.
    pub shape: Vec<(&'static str, String)>,
}

impl Styled for Style {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.base
    }
}

impl Style {
    pub fn read(look: &Look, scene: &Scene) -> Self {
        let mut style = Self::default();
        let mut hover = Self::default();
        for (name, value, over) in classes::declarations(&look.class, scene) {
            css::declare(if over { &mut hover } else { &mut style }, name, &value, scene);
        }
        for (target, given) in [(&mut style, &look.style), (&mut hover, &look.hover)] {
            // The map is sorted, so a short form comes before its parts, except for this one.
            let first = given.get_key_value("gap");
            let all = first.into_iter().chain(given.iter().filter(|(name, _)| *name != "gap"));
            for (name, value) in all.take(MOST) {
                let text = match value {
                    Value::String(text) => text.trim().trim_end_matches("!important").trim_end().to_owned(),
                    Value::Number(n) if css::is_plain(name) => n.to_string(),
                    Value::Number(n) => format!("{n}px"),
                    _ => continue,
                };
                css::declare(target, name, &text, scene);
            }
        }
        if hover.base != StyleRefinement::default() {
            style.hover = Some(Box::new(hover.base));
        }
        style
    }
}
