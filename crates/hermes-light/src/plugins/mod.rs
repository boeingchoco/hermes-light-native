//! The plugins of the server: what is installed, the catalogue, and the dialogs that change something.
//!
//! [`PluginStore`] knows and does everything and lives as long as the connection. [`PluginPage`] draws it, and can
//! be closed at any time.

mod catalogue;
mod desktop;
mod due;
mod fields;
mod install;
mod listing;
mod page;
mod store;

use crate::i18n::ta;
use crate::theme::Tokens;
use crate::ui::quiet_button;
use gpui_kit::component::button::Button;
use gpui_kit::{App, ElementId, Styled as _};

pub use page::PluginPage;
pub use store::{PluginStore, forget_notes};

/// The entries of a list for the screen. Lists from outside can have any length, and what is left out is counted.
fn cut(all: &[String]) -> Vec<String> {
    const LONGEST: usize = 40;
    let mut out: Vec<_> = all.iter().take(LONGEST).cloned().collect();
    if all.len() > LONGEST {
        out.push(ta("plug.more", all.len() - LONGEST));
    }
    out
}

/// A button on a page or a card, where a quiet one would look like text.
fn soft_button(id: impl Into<ElementId>, cx: &App) -> Button {
    quiet_button(id, cx).bg(Tokens::get(cx).fill)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    #[test]
    fn a_long_list_says_how_much_is_missing() {
        crate::i18n::set_language(crate::i18n::Language::English);
        let list = |count: usize| cut(&vec!["water".to_owned(); count]);
        assert_eq!(list(40).len(), 40);
        assert_eq!((list(100_000).len(), list(100_000).last().unwrap().as_str()), (41, "and 99960 more"));
    }
}
