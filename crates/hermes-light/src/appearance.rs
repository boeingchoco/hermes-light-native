//! The appearance page of the settings: mode, theme, accent, text size, language.

use crate::i18n::{self, Language, t, ta, tab};
use crate::prefs::Env;
use crate::server::{Server, explain};
use crate::settings::{SIZES, choices, row, set_text_size, toggle};
use crate::theme::{self, Appearance, Place, Rgb, SWATCHES, Theme, Tokens, Wish};
use crate::ui::{Spinner, dot, follow_language, framed_button, icon, icon_button, visible_line};
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{Disableable as _, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use hermes_client::error::Error;
use hermes_client::marketplace::{self, Found};
use std::io::Read as _;
use std::path::PathBuf;
use std::time::Duration;

/// The pointer has to rest on a theme before the whole window changes.
const REST: Duration = Duration::from_millis(120);

/// A theme in the grid, with the colours of its picture.
struct Card {
    theme: Theme,
    tokens: Tokens,
    focus: FocusHandle,
    _focused: [Subscription; 2],
}

enum Market {
    Idle,
    Busy,
    Found(Vec<Found>),
}

pub struct AppearancePage {
    server: Entity<Server>,
    /// Filters the themes that are here, and is what the Marketplace is asked for.
    search: Entity<InputState>,
    accent: Entity<InputState>,
    font: Entity<InputState>,
    font_problem: Option<String>,
    cards: Vec<Card>,
    /// The mode the cards were made for.
    dark: bool,
    market: Market,
    /// The extensions that are on their way.
    installing: Vec<String>,
    problem: Option<String>,
    preview: Option<Task<()>>,
    /// The theme under the pointer or with the focus.
    resting: Option<String>,
    /// A search of the Marketplace. Dropping it cancels the request.
    asking: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl AppearancePage {
    pub fn new(server: Entity<Server>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(t("theme.search")));
        let own = theme::current(cx).picked_accent().filter(|accent| !is_swatch(*accent));
        let own = own.map(|accent| accent.to_string()).unwrap_or_default();
        let accent = cx.new(|cx| InputState::new(window, cx).placeholder("#RRGGBB").default_value(own));
        let font = theme::font(cx).to_owned();
        let font = cx.new(|cx| InputState::new(window, cx).placeholder(theme::FONT).default_value(font));
        let subscriptions = vec![
            cx.subscribe_in(&search, window, |this, _, event, window, cx| match event {
                InputEvent::PressEnter { .. } => this.ask_marketplace(window, cx),
                InputEvent::Change => {
                    this.problem = None;
                    this.market = Market::Idle;
                    this.asking = None;
                    cx.notify();
                }
                _ => {}
            }),
            cx.subscribe_in(&accent, window, |this, _, event, window, cx| {
                if let InputEvent::PressEnter { .. } = event {
                    this.set_custom_accent(window, cx);
                }
            }),
            cx.subscribe_in(&font, window, |this, field, event, window, cx| match event {
                InputEvent::PressEnter { .. } => {
                    this.set_font(field.read(cx).value().trim().to_owned(), window, cx);
                }
                InputEvent::Change => {
                    this.font_problem = None;
                    cx.notify();
                }
                _ => {}
            }),
            follow_language(&search, "theme.search", window, cx),
            // The dialog can close with the pointer on a theme.
            cx.on_release(|_, cx| theme::preview(None, cx)),
        ];
        Self {
            server,
            search,
            accent,
            font,
            font_problem: None,
            cards: Vec::new(),
            dark: false,
            market: Market::Idle,
            installing: Vec::new(),
            problem: None,
            preview: None,
            resting: None,
            asking: None,
            _subscriptions: subscriptions,
        }
    }

    // ---- themes ----

    /// The colours of a picture take some arithmetic, so they are only made when something changed.
    fn refresh_cards(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (themes, dark) = (theme::all(cx), theme::wants_dark(cx));
        if dark == self.dark && themes.iter().eq(self.cards.iter().map(|card| &card.theme)) {
            return;
        }
        self.dark = dark;
        let cards = themes.into_iter().map(|theme| {
            let focus = cx.focus_handle().tab_stop(true);
            let (shown, left) = (theme.clone(), theme.name.clone());
            let focused = [
                cx.on_focus(&focus, window, move |this, _, cx| this.rest_on(&shown, cx)),
                cx.on_blur(&focus, window, move |this, _, cx| this.leave(&left, cx)),
            ];
            Card { tokens: Tokens::of(&theme, dark), theme, focus, _focused: focused }
        });
        self.cards = cards.collect();
    }

    fn rest_on(&mut self, theme: &Theme, cx: &mut Context<Self>) {
        self.resting = Some(theme.name.clone());
        self.preview_soon(Some(theme.clone()), cx);
    }

    fn leave(&mut self, name: &str, cx: &mut Context<Self>) {
        // The next theme can have taken over before this one is left.
        if self.resting.as_deref() == Some(name) {
            self.resting = None;
            self.preview_soon(None, cx);
        }
    }

    fn preview_soon(&mut self, theme: Option<Theme>, cx: &mut Context<Self>) {
        self.preview = Some(cx.spawn(async move |_, cx| {
            cx.background_executor().timer(REST).await;
            cx.update(|cx| theme::preview(theme, cx));
        }));
    }

    fn pick(&mut self, name: &str, cx: &mut Context<Self>) {
        self.preview = None;
        theme::pick(name, cx);
    }

    fn remove(&mut self, name: &str, cx: &mut Context<Self>) {
        self.preview = None;
        theme::remove(name, cx);
    }

    /// Ends what [`Self::read`] or [`Self::install`] began. The settings can be closed by now.
    fn finish(this: &WeakEntity<Self>, theme: Result<Theme, String>, wish: &Wish, cx: &mut AsyncWindowContext) {
        let problem = theme.map(|theme| cx.update(|_, cx| theme::install(theme, wish, cx))).err();
        let seen = this.update(cx, |this, cx| {
            this.preview = None;
            this.problem = problem.clone();
            cx.notify();
        });
        if let (Err(_), Some(problem)) = (seen, problem) {
            warn(t("theme.title"), problem, cx);
        }
    }

    fn paste(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = cx.read_from_clipboard().and_then(|item| item.text());
        self.read(move || theme::from_text(&text?), theme::place(cx), window, cx);
    }

    /// Reads a theme beside the window: it can be a large one, or no theme at all.
    fn read(
        &mut self,
        theme: impl FnOnce() -> Option<Theme> + Send + 'static,
        place: Option<Place>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let wish = theme::wish(place, cx);
        let theme = cx.background_spawn(async move { theme() });
        cx.spawn_in(window, async move |this, cx| {
            let theme = theme.await.ok_or_else(|| t("theme.unreadable").into());
            Self::finish(&this, theme, &wish, cx);
        })
        .detach();
    }

    fn open_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t("theme.file").into()),
        });
        let place = theme::place(cx);
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = chosen.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            let _ = this.update_in(cx, |this, window, cx| this.read(|| read_file(path), place, window, cx));
        })
        .detach();
    }

    // ---- Marketplace ----

    /// Nothing leaves the computer while the user types, only when they ask for it.
    fn ask_marketplace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let words = self.search.read(cx).value().trim().to_owned();
        if marketplace::is_id(&words) {
            return self.install(words, window, cx);
        }
        self.problem = None;
        self.market = Market::Busy;
        let rt = Env::get(cx).rt.clone();
        self.asking = Some(cx.spawn(async move |this, cx| {
            let found = marketplace::search(&rt, &words).await;
            let _ = this.update(cx, |this, cx| {
                this.market = Market::Idle;
                match found {
                    Ok(found) if found.is_empty() => this.problem = Some(t("theme.none_found").into()),
                    Ok(found) => this.market = Market::Found(found),
                    Err(error) => this.problem = Some(refused(&error)),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// Goes on when the user types something else, looks for more themes, or closes the settings.
    fn install(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.installing.contains(&id) {
            return;
        }
        self.problem = None;
        self.installing.push(id.clone());
        let (rt, place) = (Env::get(cx).rt.clone(), theme::place(cx));
        let wish = theme::wish(place, cx);
        cx.spawn_in(window, async move |this, cx| {
            let package = marketplace::fetch(&rt, &id).await;
            let theme = cx.background_spawn(async move { package.map(|package| theme::from_package(&package)) }).await;
            let theme = match theme {
                Ok(Some(theme)) => Ok(theme),
                Ok(None) => Err(ta("theme.no_colors", &id)),
                Err(error) => Err(refused(&error)),
            };
            let _ = this.update_in(cx, |this, window, cx| {
                this.installing.retain(|other| *other != id);
                // The name of the theme can be another one than its id, and it would be hidden.
                if theme.is_ok() && this.search.read(cx).value().trim() == id {
                    this.search.update(cx, |search, cx| search.set_value("", window, cx));
                }
            });
            Self::finish(&this, theme, &wish, cx);
        })
        .detach();
        cx.notify();
    }

    // ---- accent ----

    fn set_custom_accent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.accent.read(cx).value().trim().to_owned();
        match Rgb::from_hex(&typed, Rgb([0; 3])) {
            Some(color) => {
                self.problem = None;
                theme::set_accent(Some(color), cx);
                self.accent.update(cx, |field, cx| field.set_value(color.to_string(), window, cx));
            }
            None => self.problem = Some(t("theme.not_hex").into()),
        }
        cx.notify();
    }

    fn set_swatch(&mut self, color: Option<Rgb>, window: &mut Window, cx: &mut Context<Self>) {
        self.problem = None;
        theme::set_accent(color, cx);
        self.accent.update(cx, |field, cx| field.set_value("", window, cx));
    }

    // ---- font ----

    fn set_font(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
        if !name.is_empty() && !theme::has_font(&name, cx) {
            self.font_problem = Some(t("font.missing").into());
            return cx.notify();
        }
        let Some(place) = theme::place(cx) else { return };
        let saved = self.server.update(cx, |server, cx| server.set_font(place, name, cx));
        cx.spawn_in(window, async move |this, cx| {
            let problem = saved.await.err().map(|error| explain(&error));
            let seen = this.update(cx, |this, cx| {
                this.font_problem = problem.clone();
                cx.notify();
            });
            if let (Err(_), Some(problem)) = (seen, problem) {
                warn(t("set.font"), problem, cx);
            }
        })
        .detach();
    }

    fn choose_font(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.font.update(cx, |field, cx| field.set_value(name.to_owned(), window, cx));
        self.set_font(name.to_owned(), window, cx);
    }

    // ---- drawing ----

    fn render_font(&self, tk: &Tokens, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (used, typed) = (theme::font(cx).to_owned(), self.font.read(cx).value().trim().to_owned());
        let names = if typed.is_empty() || typed == used { Vec::new() } else { theme::suggest_fonts(&typed, cx) };
        v_flex()
            .items_end()
            .gap_1p5()
            .child(h_flex().gap_2().child(div().w(rems(14.)).child(Input::new(&self.font).small())).when(
                !used.is_empty(),
                |d| {
                    d.child(
                        framed_button("font-reset", cx)
                            .label(t("font.reset"))
                            .on_click(cx.listener(|this, _, window, cx| this.choose_font("", window, cx))),
                    )
                },
            ))
            .when(!names.is_empty(), |d| {
                d.child(h_flex().flex_wrap().justify_end().gap_1().children(names.into_iter().enumerate().map(
                    |(ix, name)| {
                        framed_button(("font", ix), cx)
                            .xsmall()
                            .label(name.clone())
                            .on_click(cx.listener(move |this, _, window, cx| this.choose_font(&name, window, cx)))
                    },
                )))
            })
            .children(self.font_problem.clone().map(|text| div().text_size(rems(0.78)).text_color(tk.bad).child(text)))
    }

    fn render_accent(&self, tk: &Tokens, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (picked, own) = (theme::current(cx).picked_accent(), theme::plain(cx).palette(self.dark).primary);
        let swatches = SWATCHES.map(|(id, light, dark)| (id, Some(if self.dark { dark } else { light })));
        let all = [("own", None)].into_iter().chain(swatches);
        h_flex()
            .flex_wrap()
            .justify_end()
            .gap_1()
            .children(all.map(|(id, color)| {
                let shown: Hsla = color.unwrap_or(own).into();
                div()
                    .id(id)
                    .tab_index(0)
                    .focus_visible(|d| d.border_color(tk.text_soft))
                    .aria_label(name_of_accent(id))
                    .tooltip(move |window, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(name_of_accent(id)).build(window, cx)
                    })
                    .p(px(2.))
                    .rounded_full()
                    .border_2()
                    .border_color(if picked == color { tk.text } else { transparent_black() })
                    .cursor_pointer()
                    .child(div().size(rems(1.125)).rounded_full().bg(shown).border_1().border_color(tk.line_field))
                    .on_click(cx.listener(move |this, _, window, cx| this.set_swatch(color, window, cx)))
            }))
            .child(div().w(rems(6.5)).child(Input::new(&self.accent).small()))
    }

    fn render_card(&self, card: &Card, current: &str, tk: &Tokens, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (name, label) = (card.theme.name.clone(), SharedString::from(visible_line(&card.theme.label)));
        let (picked, removed, shown) = (name.clone(), name.clone(), card.theme.clone());
        let on = name == current;
        let own = theme::is_installed(&name, cx);
        let tip: SharedString = describe(&card.theme).into();
        v_flex()
            .id(SharedString::from(format!("theme-{name}")))
            .group("theme")
            .track_focus(&card.focus)
            .aria_label(label.clone())
            .relative()
            .rounded(px(8.))
            .border_2()
            .border_color(if on { tk.accent_text } else { transparent_black() })
            .focus_visible(|d| d.border_color(tk.text_soft))
            .p(px(3.))
            .gap_1()
            .cursor_pointer()
            .hover(|d| d.bg(tk.hover))
            .child(picture(&card.tokens))
            .child(
                h_flex()
                    .px_1()
                    .gap_1()
                    .text_size(rems(0.75))
                    .text_color(if on { tk.text } else { tk.text_soft })
                    .when(on, |d| d.font_weight(FontWeight::SEMIBOLD))
                    .child(div().flex_1().min_w_0().truncate().child(label))
                    .when(on, |d| d.child(icon(IconName::Check, 13.).text_color(tk.accent_text))),
            )
            .when(own, |d| {
                d.child(
                    div().absolute().top(px(5.)).right(px(5.)).rounded(px(5.)).bg(tk.menu).child(
                        icon_button(SharedString::from(format!("remove-{name}")), IconName::X, t("theme.remove"), cx)
                            .xsmall()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.remove(&removed, cx);
                            })),
                    ),
                )
            })
            .when(!tip.is_empty(), |d| {
                d.tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx))
            })
            .on_hover(cx.listener(move |this, over: &bool, _, cx| match over {
                true => this.rest_on(&shown, cx),
                false => this.leave(&shown.name, cx),
            }))
            .on_click(cx.listener(move |this, _, _, cx| this.pick(&picked, cx)))
    }

    fn render_found(&self, found: &Found, tk: &Tokens, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let mine = self.cards.iter().find(|card| card.theme.extension() == Some(&found.id));
        let name = mine.map(|card| card.theme.name.clone());
        let busy = self.installing.contains(&found.id);
        let id = found.id.clone();
        let label = if name.is_some() { t("theme.use") } else { t("theme.install") };
        h_flex()
            .min_h(px(40.))
            .gap_2()
            .text_size(rems(0.8125))
            .child(v_flex().flex_1().min_w_0().child(div().truncate().child(visible_line(&found.name))).child(
                div().truncate().text_size(rems(0.7)).text_color(tk.text_faint).child(tab(
                    "theme.installs",
                    visible_line(&found.publisher),
                    thousands(found.installs),
                )),
            ))
            .when(busy, |d| d.child(Spinner::new(14.)))
            .child(framed_button(SharedString::from(format!("get-{id}")), cx).label(label).disabled(busy).on_click(
                cx.listener(move |this, _, window, cx| match &name {
                    Some(name) => this.pick(name, cx),
                    None => this.install(id.clone(), window, cx),
                }),
            ))
    }

    fn render_themes(&self, room: f32, tk: &Tokens, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let current = theme::plain(cx).name;
        let words = self.search.read(cx).value().trim().to_lowercase();
        let fits = |card: &&Card| {
            let theme = &card.theme;
            words.is_empty() || theme.name.contains(&words) || theme.label.to_lowercase().contains(&words)
        };
        let cards: Vec<_> =
            self.cards.iter().filter(fits).map(|card| self.render_card(card, &current, tk, cx)).collect();
        let columns = (room / 9.).floor().clamp(2., 5.) as u16;
        let busy = matches!(self.market, Market::Busy);
        let ask = if marketplace::is_id(&words) { t("theme.install") } else { t("theme.ask") };
        v_flex()
            .gap_2()
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_2()
                    .child(div().flex_1().min_w(rems(12.)).child(
                        Input::new(&self.search).small().prefix(icon(IconName::Search, 14.).text_color(tk.text_faint)),
                    ))
                    .child(
                        framed_button("ask-marketplace", cx)
                            .label(ask)
                            .disabled(busy)
                            .on_click(cx.listener(|this, _, window, cx| this.ask_marketplace(window, cx))),
                    )
                    .when(busy || !self.installing.is_empty(), |d| d.child(Spinner::new(14.))),
            )
            .children(self.problem.clone().map(|problem| {
                h_flex().gap_2().text_size(rems(0.78)).text_color(tk.bad).child(dot(tk.bad)).child(problem)
            }))
            .when_some(
                match &self.market {
                    Market::Found(found) => Some(found),
                    _ => None,
                },
                |d, found| {
                    d.child(
                        v_flex()
                            .px_3()
                            .py_1()
                            .rounded(px(8.))
                            .bg(tk.fill)
                            .children(found.iter().map(|found| self.render_found(found, tk, cx))),
                    )
                },
            )
            .child(div().grid().grid_cols(columns).gap_2().children(cards))
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_2()
                    .child(
                        framed_button("paste-theme", cx)
                            .label(t("theme.paste"))
                            .on_click(cx.listener(|this, _, window, cx| this.paste(window, cx))),
                    )
                    .child(
                        framed_button("open-theme", cx)
                            .label(t("theme.file"))
                            .on_click(cx.listener(|this, _, window, cx| this.open_file(window, cx))),
                    ),
            )
            .child(div().text_size(rems(0.72)).text_color(tk.text_faint).child(t("theme.hint")))
    }
}

impl Render for AppearancePage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.refresh_cards(window, cx);
        let tk = Tokens::get(cx);
        let prefs = &Env::get(cx).prefs;
        let (size, language, technical) = (prefs.text_size, prefs.language, prefs.technical_tools);
        let modes = vec![
            (Appearance::System, t("set.mode_auto").into()),
            (Appearance::Light, t("set.mode_light").into()),
            (Appearance::Dark, t("set.mode_dark").into()),
        ];
        let languages = vec![
            (Language::System, t("set.lang_auto").into()),
            (Language::Korean, "한국어".into()),
            (Language::English, "English".into()),
        ];
        let sizes = SIZES.map(|s| (s, SharedString::from(format!("{s}%")))).to_vec();
        let room = crate::settings::room(window) / f32::from(window.rem_size());
        v_flex()
            .gap_1()
            .child(row(
                t("set.mode"),
                choices("mode", modes, theme::mode(cx), &tk, |mode, _, cx| theme::set_mode(mode, cx)),
            ))
            .child(row(t("theme.accent"), self.render_accent(&tk, cx)))
            .child(div().pt_2().pb_1().text_size(rems(0.8438)).child(t("theme.title")))
            .child(self.render_themes(room, &tk, cx))
            .child(div().h_3())
            .child(row(t("set.text_size"), choices("size", sizes, size, &tk, |size, _, cx| set_text_size(size, cx))))
            .child(row(t("set.font"), self.render_font(&tk, cx)))
            .child(row(
                t("set.language"),
                choices("language", languages, language, &tk, |language, _, cx| {
                    Env::edit(cx, |prefs| prefs.language = language);
                    i18n::change_language(language, cx);
                }),
            ))
            .child(row(t("set.tool_view"), toggle("technical", technical, |prefs, on| prefs.technical_tools = on)))
    }
}

/// The window in small: sidebar, an answer, a message of the user, a button.
fn picture(t: &Tokens) -> impl IntoElement + use<> {
    let bar = |width: f32, color: Hsla| div().h(px(3.)).w(relative(width)).rounded_full().bg(color);
    h_flex()
        .h(rems(3.6))
        .w_full()
        .overflow_hidden()
        .rounded(px(5.))
        .border_1()
        .border_color(t.line_field)
        .bg(t.chat)
        .child(
            v_flex()
                .w(relative(0.3))
                .h_full()
                .p(px(5.))
                .gap(px(5.))
                .bg(t.sidebar)
                .border_r_1()
                .border_color(t.line)
                .child(bar(0.9, t.text_soft))
                .child(bar(0.6, t.text_faint))
                .child(bar(0.75, t.text_faint)),
        )
        .child(
            v_flex()
                .flex_1()
                .h_full()
                .p(px(6.))
                .gap(px(5.))
                .child(
                    h_flex()
                        .w_full()
                        .justify_end()
                        .child(div().h(px(9.)).w(relative(0.5)).rounded(px(3.)).bg(t.fill_strong)),
                )
                .child(bar(0.9, t.text))
                .child(bar(0.65, t.text))
                .child(div().flex_1())
                .child(
                    h_flex()
                        .w_full()
                        .h(px(12.))
                        .px(px(2.))
                        .rounded(px(4.))
                        .bg(t.composer)
                        .border_1()
                        .border_color(t.line_field)
                        .justify_end()
                        .child(div().h(px(6.)).w(px(14.)).rounded(px(2.)).bg(t.accent)),
                ),
        )
}

/// Built-in themes are described in the language of the app.
/// For what went wrong after the settings were closed.
fn warn(title: &'static str, text: String, cx: &mut AsyncWindowContext) {
    let _ = cx.update(|window, cx| window.push_notification(Notification::warning(text).title(title), cx));
}

fn describe(theme: &Theme) -> String {
    if theme.is_skin() {
        return t("theme.about.skin").into();
    }
    i18n::find(&format!("theme.about.{}", theme.name)).map_or_else(|| visible_line(&theme.description), str::to_owned)
}

fn is_swatch(color: Rgb) -> bool {
    SWATCHES.iter().any(|(_, light, dark)| color == *light || color == *dark)
}

fn name_of_accent(id: &'static str) -> &'static str {
    match id {
        "mono" => t("accent.mono"),
        "green" => t("accent.green"),
        "cyan" => t("accent.cyan"),
        "violet" => t("accent.violet"),
        "pink" => t("accent.pink"),
        "red" => t("accent.red"),
        "orange" => t("accent.orange"),
        _ => t("accent.own"),
    }
}

fn refused(error: &Error) -> String {
    match error {
        Error::Http { status: 404, .. } => t("theme.no_extension").into(),
        Error::Network(_) | Error::Timeout | Error::Http { .. } => t("theme.unreachable").into(),
        _ => explain(error),
    }
}

fn read_file(path: PathBuf) -> Option<Theme> {
    let mut text = String::new();
    let file = std::fs::File::open(&path).ok()?;
    // One byte more than a theme may have tells that it is too long.
    file.take(marketplace::MAX_FILE as u64 + 1).read_to_string(&mut text).ok()?;
    Some(Theme { file: Some(path.to_string_lossy().into_owned()), ..theme::from_text(&text)? })
}

/// 1,234,567
fn thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (ix, digit) in digits.chars().enumerate() {
        if ix > 0 && (digits.len() - ix).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    #[test]
    fn large_numbers_can_be_read() {
        let all = [0, 999, 1_000, 65_432, 1_234_567].map(thousands);
        assert_eq!(all, ["0", "999", "1,000", "65,432", "1,234,567"]);
    }
}
