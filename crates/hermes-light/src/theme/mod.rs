//! The look of the app: which theme and mode it has, and the colours that follow from them.
//!
//! A theme is chosen per connection and profile, as in the desktop app. Views read [`Tokens`]; everything that changes
//! the look ends in [`paint`].

mod accent;
mod code;
mod color;
mod command;
mod font;
mod model;
mod registry;
mod saved;
mod skin;
mod sync;
mod tokens;
mod vscode;

#[cfg(test)]
mod tests;

pub use accent::SWATCHES;
pub use color::Rgb;
pub use command::command;
pub use font::{suggest as suggest_fonts, with_fallback};
pub use model::Theme;
pub use saved::Saved;
pub use tokens::Tokens;
pub use vscode::{from_package, from_text};

use crate::prefs::Env;
use gpui_kit::component::{self, ThemeMode};
use gpui_kit::{App, Global, SharedString, WindowAppearance, px};
use registry::Themes;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};

pub const FONT: &str = "Pretendard";
/// Latin only. Korean titles use [`FONT`].
pub const FONT_DISPLAY: &str = "Oswald";
pub const FONT_MONO: &str = "JetBrains Mono";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Appearance {
    #[default]
    System,
    Light,
    Dark,
}

/// A profile of a saved connection. The look belongs to it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub connection: String,
    pub profile: String,
}

/// A theme that is on its way.
pub struct Wish {
    place: Option<Place>,
    turn: u64,
}

#[derive(Default)]
struct State {
    /// What is on the screen. Nothing before there is a connection.
    place: Option<Place>,
    /// By source.
    contributed: BTreeMap<String, Vec<Theme>>,
    /// Shown for a moment, in place of the chosen one.
    preview: Option<Theme>,
    /// Goes up with every theme that is chosen or asked for.
    turn: u64,
    /// What the servers said about their skins since the start, by connection and profile.
    heard: HashMap<String, sync::Heard>,
}

impl Global for State {}

impl State {
    /// `false` when nothing changed.
    fn contribute(&mut self, saved: &mut Saved, source: &str, themes: Vec<Theme>) -> bool {
        if self.contributed.get(source).map_or(&[][..], Vec::as_slice) == themes {
            return false;
        }
        match themes.is_empty() {
            true => drop(self.contributed.remove(source)),
            false => drop(self.contributed.insert(source.to_owned(), themes)),
        }
        saved.keep_contributed(&self.contributed);
        true
    }

    /// Takes in what a server said about the skin of a profile. Only a change (`changed`) of the profile on the screen
    /// takes the place of a pick. `false` when there was nothing new.
    fn hear(&mut self, saved: &mut Saved, place: &Place, skin: &Value, changed: bool) -> bool {
        let Some(report) = sync::Report::read(skin) else { return false };
        let here = self.place.as_ref() == Some(place);
        let apply = self.heard.entry(place.key()).or_default().hear(&report.name, changed && here);
        // Every connection repeats what is known already.
        let new = !saved.skins.get(&place.key()).cloned().unwrap_or_default().has(&report);
        if new {
            saved.skins.entry(place.key()).or_default().take(&report);
        }
        if apply {
            self.pick(saved, Some(place), registry::name_of(&report.name));
        }
        new || apply
    }

    fn on_ready(&mut self, saved: &mut Saved, connection: &str, payload: &Value) -> bool {
        let mut new = false;
        for (profile, skin) in sync::reported(payload, &saved.profiles_of(connection)) {
            new |= self.hear(saved, &Place { connection: connection.to_owned(), profile }, &skin, false);
        }
        new
    }

    fn on_skin(&mut self, saved: &mut Saved, connection: &str, profile: &str, payload: &Value) -> bool {
        let named = payload["profile"].as_str().map(str::trim).filter(|name| !name.is_empty());
        let profile = named.unwrap_or(profile).to_owned();
        self.hear(saved, &Place { connection: connection.to_owned(), profile }, payload, true)
    }

    fn wish(&mut self, place: Option<Place>) -> Wish {
        self.turn += 1;
        Wish { place, turn: self.turn }
    }

    fn install(&mut self, saved: &mut Saved, theme: Theme, wish: &Wish) {
        let name = saved.import(theme);
        if self.turn == wish.turn && self.place == wish.place {
            self.pick(saved, wish.place.as_ref(), &name);
        }
    }

    fn set_accent(&mut self, saved: &mut Saved, accent: Option<Rgb>) {
        let place = self.place.clone();
        let themes = Themes::new(saved, &self.contributed, place.as_ref());
        let plain = themes.plain();
        let mut theme = accent.map_or_else(|| plain.clone(), |accent| plain.with_accent(accent));
        if theme.accent_of.is_some() && theme.name != plain.name {
            if let Some(owner) = themes.owner(plain) {
                theme = theme.owned_by(owner);
            }
            saved.install(theme.clone());
        }
        self.pick(saved, place.as_ref(), &theme.name);
    }

    fn pick(&mut self, saved: &mut Saved, place: Option<&Place>, name: &str) {
        self.preview = None;
        self.turn += 1;
        saved.pick(place, name);
        saved.keep_contributed(&self.contributed);
        saved.drop_unused_accents();
    }
}

/// Changes the state and what is saved of it together, and draws the result. `change` tells whether there is one.
fn change(cx: &mut App, change: impl FnOnce(&mut State, &mut Saved) -> bool) {
    let mut saved = Env::get(cx).prefs.themes.clone();
    if change(cx.global_mut::<State>(), &mut saved) {
        Env::edit(cx, |prefs| prefs.themes = saved);
        paint(cx);
    }
}

/// Before the first window: its first frame has the colours of the profile that comes on the screen.
pub fn start(place: Option<Place>, cx: &mut App) {
    // The plugins that brought them are read later.
    let contributed = Env::get(cx).prefs.themes.contributed.clone();
    cx.set_global(State { place, contributed, ..State::default() });
    paint(cx);
}

/// Another profile comes on the screen, or the connect screen, which has no profile.
pub fn go(place: Option<Place>, cx: &mut App) {
    let state = cx.global_mut::<State>();
    if state.place != place {
        state.place = place;
        state.preview = None;
        paint(cx);
    }
}

pub fn place(cx: &App) -> Option<Place> {
    cx.global::<State>().place.clone()
}

fn themes(cx: &App) -> Themes<'_> {
    let state = cx.global::<State>();
    Themes::new(&Env::get(cx).prefs.themes, &state.contributed, state.place.as_ref())
}

/// Every theme that can be chosen, in the order of the desktop app.
pub fn all(cx: &App) -> Vec<Theme> {
    themes(cx).list().into_iter().cloned().collect()
}

/// The chosen theme, also during a preview.
pub fn current(cx: &App) -> Theme {
    themes(cx).chosen().clone()
}

/// The current theme with the accent it has by itself.
pub fn plain(cx: &App) -> Theme {
    themes(cx).plain().clone()
}

pub fn mode(cx: &App) -> Appearance {
    Env::get(cx).prefs.mode(cx.global::<State>().place.as_ref())
}

/// Whether the current mode asks for dark colours. A theme can still be a light one.
pub fn wants_dark(cx: &App) -> bool {
    match mode(cx) {
        Appearance::Light => false,
        Appearance::Dark => true,
        Appearance::System => {
            matches!(cx.window_appearance(), WindowAppearance::Dark | WindowAppearance::VibrantDark)
        }
    }
}

pub fn is_installed(name: &str, cx: &App) -> bool {
    Env::get(cx).prefs.themes.installed.iter().any(|theme| theme.name == name)
}

pub fn pick(name: &str, cx: &mut App) {
    let place = place(cx);
    change(cx, |state, saved| {
        state.pick(saved, place.as_ref(), name);
        true
    });
}

pub fn set_mode(mode: Appearance, cx: &mut App) {
    let place = place(cx);
    cx.global_mut::<State>().preview = None;
    Env::edit(cx, |prefs| prefs.set_mode(place.as_ref(), mode));
    paint(cx);
}

/// From dark to light and back.
pub fn toggle_mode(cx: &mut App) {
    set_mode(if wants_dark(cx) { Appearance::Light } else { Appearance::Dark }, cx);
}

/// Another accent for the current theme. `None` is the one it has by itself.
pub fn set_accent(accent: Option<Rgb>, cx: &mut App) {
    change(cx, |state, saved| {
        state.set_accent(saved, accent);
        true
    });
}

/// The user asked for a theme that takes a while to come. `place` is where they were when they did.
pub fn wish(place: Option<Place>, cx: &mut App) -> Wish {
    cx.global_mut::<State>().wish(place)
}

/// Saves a theme of the user, and changes to it if that is still their last wish.
pub fn install(theme: Theme, wish: &Wish, cx: &mut App) {
    change(cx, |state, saved| {
        state.install(saved, theme, wish);
        true
    });
}

/// Who had it gets the default, or what the server has for the profile.
pub fn remove(name: &str, cx: &mut App) {
    cx.global_mut::<State>().preview = None;
    Env::edit(cx, |prefs| prefs.themes.remove(name));
    paint(cx);
}

/// Shows a theme without saving it. `None` goes back to the chosen one.
pub fn preview(theme: Option<Theme>, cx: &mut App) {
    if cx.global::<State>().preview != theme {
        cx.global_mut::<State>().preview = theme;
        paint(cx);
    }
}

/// `themes` take the place of everything that `source` contributed before. A plugin is a source; without themes it is
/// forgotten. Built-in themes and the installed ones of the user come first when a name is taken.
///
/// The one in use is also saved, so that the next start has its colours before the plugins are read. A source that is
/// gone by then has to be called with an empty list.
pub fn contribute(source: &str, themes: Vec<Theme>, cx: &mut App) {
    change(cx, |state, saved| state.contribute(saved, source, themes));
}

/// The server told which skins its profiles have, right after a connection was made. That never overrides a pick.
pub fn on_ready(connection: &str, payload: &Value, cx: &mut App) {
    change(cx, |state, saved| state.on_ready(saved, connection, payload));
}

/// The user or Hermes itself changed the skin of a profile. `profile` is for a server that does not say which one.
pub fn on_skin(connection: &str, profile: &str, payload: &Value, cx: &mut App) {
    change(cx, |state, saved| state.on_skin(saved, connection, profile, payload));
}

/// The font that the user chose for the profile on the screen, as it was written.
pub fn font(cx: &App) -> &str {
    let place = cx.global::<State>().place.as_ref();
    place.and_then(|place| Env::get(cx).prefs.themes.fonts.get(&place.key())).map_or("", String::as_str)
}

pub fn has_font(name: &str, cx: &App) -> bool {
    font::installed(name, cx).is_some()
}

/// The server told which font a profile has. An empty one is the font of the app.
pub fn set_font(place: &Place, font: String, cx: &mut App) {
    let key = place.key();
    if Env::get(cx).prefs.themes.fonts.get(&key).map_or("", String::as_str) == font {
        return;
    }
    Env::edit(cx, |prefs| match font.is_empty() {
        true => drop(prefs.themes.fonts.remove(&key)),
        false => drop(prefs.themes.fonts.insert(key, font)),
    });
    paint(cx);
}

/// Puts the look of the current profile on the screen, in one frame.
pub fn paint(cx: &mut App) {
    let dark = wants_dark(cx);
    let preview = cx.global::<State>().preview.as_ref();
    let theme = preview.unwrap_or_else(|| themes(cx).chosen());
    let (tokens, drawn) = (Tokens::of(theme, dark), Tokens::is_drawn(theme));
    let family = font::installed(self::font(cx), cx).unwrap_or(FONT.into());
    apply(&tokens, family, Env::get(cx).prefs.text_size, cx);
    if !drawn {
        let theme = component::Theme::global_mut(cx);
        theme.highlight_theme = code::readable(theme.highlight_theme.clone(), &tokens);
        // The two greys that the drawn theme leaves to gpui-component would stand out in a coloured one.
        theme.colors.secondary_foreground = tokens.text_soft2;
        theme.colors.switch = tokens.fill_strong;
        theme.tokens = (&theme.colors).into();
    }
    // Hands it on to the parts of gpui-component that keep a copy.
    component::Theme::sync_base(cx);
    cx.refresh_windows();
}

/// Hands the colours to gpui-component. `percent` scales every text size and rem-based length.
fn apply(t: &Tokens, family: SharedString, percent: u32, cx: &mut App) {
    cx.set_global(*t);
    component::Theme::change(if t.dark { ThemeMode::Dark } else { ThemeMode::Light }, None, cx);
    let scale = percent as f32 / 100.;
    let theme = component::Theme::global_mut(cx);
    theme.font_family = family;
    theme.mono_font_family = FONT_MONO.into();
    theme.font_size = px(16. * scale);
    theme.mono_font_size = px(12. * scale);
    theme.radius = px(6.);
    theme.radius_lg = px(10.);
    color_components(t, &mut theme.colors);
    // Buttons and dialogs read this second copy of the palette.
    theme.tokens = (&theme.colors).into();
}

fn color_components(t: &Tokens, k: &mut component::ThemeColor) {
    k.background = t.chat;
    k.foreground = t.text;
    k.border = t.line;
    k.input = t.line_field;
    k.ring = t.accent_text;
    k.muted = t.fill;
    k.muted_foreground = t.text_soft2;
    k.accent = t.fill_strong;
    k.accent_foreground = t.text;
    k.primary = t.accent;
    k.primary_hover = t.accent_hover;
    k.primary_active = t.accent_pressed;
    k.primary_foreground = t.accent_ink;
    k.button_primary = k.primary;
    k.button_primary_hover = k.primary_hover;
    k.button_primary_active = k.primary_active;
    k.button_primary_foreground = k.primary_foreground;
    // Text in a menu, the mark of a note, and what lies under the cross that closes the window.
    k.danger = t.bad;
    k.danger_foreground = tokens::solid(t.bad).ink().into();
    let red = tokens::solid(t.bad_solid);
    k.button_danger = red.into();
    k.button_danger_hover = red.mix(color::WHITE, 0.12).into();
    k.button_danger_active = red.mix(color::BLACK, 0.18).into();
    k.button_danger_foreground = gpui_kit::white();
    k.link = t.accent_text;
    k.link_hover = t.accent_text;
    k.link_active = t.accent_text;
    k.popover = t.menu;
    k.popover_foreground = t.text;
    k.selection = t.selection;
    k.caret = t.text;
    k.table_head = t.table_head;
    k.table_head_foreground = t.text_soft;
    k.table_hover = t.hover;
    k.success = t.ok;
    k.warning = t.warn;
    k.title_bar = t.chat;
    k.title_bar_border = t.line;
    k.overlay = t.scrim;
    k.scrollbar_thumb = t.fill_strong;
    k.scrollbar_thumb_hover = t.line_field;
}

/// Every built-in theme in both modes.
#[cfg(test)]
pub fn built_in_tokens() -> Vec<(String, Tokens)> {
    let both = |theme: &Theme| [false, true].map(|dark| (format!("{} {dark}", theme.name), Tokens::of(theme, dark)));
    registry::BUILT_IN.iter().flat_map(both).collect()
}
