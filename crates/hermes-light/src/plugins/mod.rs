//! The plugins of the server: what is installed, the catalogue, and the dialogs that change something.
//!
//! [`PluginStore`] knows and does everything and lives as long as the connection. [`PluginPage`] draws it, and can
//! be closed at any time.

mod catalogue;
pub(crate) mod desktop;
mod fields;
mod install;
mod page;
mod store;

use crate::theme::Tokens;
use crate::ui::quiet_button;
use gpui_kit::component::button::Button;
use gpui_kit::{App, ElementId, Styled as _};

pub use page::PluginPage;
pub(crate) use page::badge;
pub use store::{PluginStore, forget_notes};

/// A button on a page or a card, where a quiet one would look like text.
fn soft_button(id: impl Into<ElementId>, cx: &App) -> Button {
    quiet_button(id, cx).bg(Tokens::get(cx).fill)
}
