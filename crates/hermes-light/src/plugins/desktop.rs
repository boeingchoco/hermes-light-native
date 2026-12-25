//! The half of a plugin that is a screen of a window (`plugin.js`). This version shows none of them. Whatever does
//! so later adds itself here: [`section`] is its place in the page of a plugin, [`rows`] the one in the list.

use crate::i18n::t;
use crate::theme::Tokens;
use gpui_kit::*;
use hermes_client::plugins::{Inspection, Plugin};

/// The part of a plugin's page about its desktop half. Nothing for a plugin without one.
pub fn section(plugin: &Plugin, _: &mut Window, cx: &mut App) -> Option<AnyElement> {
    plugin.desktop_half.then(|| {
        let tk = Tokens::get(cx);
        div().text_size(rems(0.8125)).text_color(tk.text_soft2).child(t("plug.desktop_not_shown")).into_any_element()
    })
}

/// Plugins that exist only on this computer, below those of the server. `words` is what the user searches for.
pub fn rows(_words: &str, _: &mut App) -> Vec<AnyElement> {
    Vec::new()
}

/// Whether the server has a use for what the source holds.
pub fn can_install(seen: &Inspection) -> bool {
    seen.agent_half
}
