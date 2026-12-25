//! Desktop files live on this computer, separately from the gateway inventory.
use crate::{i18n::t, plugin_screens::Screens, theme::Tokens};
use gpui_kit::component::v_flex;
use gpui_kit::*;
use hermes_client::{
    plugins::{Entry, Inspection, Plugin},
    screen::{Pin, local::Item},
};

fn matches(plugin: &Plugin, item: &Item) -> bool {
    item.is_called(&plugin.name) || plugin.catalogue_name.as_deref().is_some_and(|name| item.is_called(name))
}

pub fn section(screens: &Entity<Screens>, plugin: &Plugin, _: &mut Window, cx: &mut App) -> Option<AnyElement> {
    screens.update(cx, |s, cx| {
        let rows = s.cards(|item| matches(plugin, item), cx);
        if !rows.is_empty() {
            return Some(v_flex().gap_2().children(rows).into_any_element());
        }
        if !plugin.desktop_half {
            return None;
        }
        let name = plugin.catalogue_name.clone().unwrap_or_else(|| plugin.name.clone());
        Some(
            v_flex()
                .gap_2()
                .text_size(rems(0.8125))
                .text_color(Tokens::get(cx).text_soft2)
                .child(t("plug.desktop_available"))
                .child(
                    super::soft_button("lookup-screen", cx)
                        .label(t("screen.install"))
                        .on_click(cx.listener(move |s, _, w, cx| s.lookup(name.clone(), w, cx))),
                )
                .into_any_element(),
        )
    })
}

pub fn rows(screens: &Entity<Screens>, plugins: &[Plugin], words: &str, cx: &mut App) -> Vec<AnyElement> {
    let query = words.trim().to_lowercase();
    screens.update(cx, |s, cx| {
        s.cards(|item| item.name.to_lowercase().contains(&query) && !plugins.iter().any(|p| matches(p, item)), cx)
    })
}

/// Installation by the gateway is only for agent code. The catalogue has
/// a separate button for the local half, including desktop-only entries.
pub fn can_install(seen: &Inspection) -> bool {
    seen.agent_half
}

pub fn pin(entry: &Entry) -> Pin {
    Pin { name: entry.name.clone(), repo: entry.repo.clone(), sha: entry.sha.clone(), subdir: entry.subdir.clone() }
}
