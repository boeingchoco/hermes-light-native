//! The page about plugins: two lists, and everything about one plugin when it is opened from them.

use super::catalogue::{CATEGORIES, Filter};
use super::desktop;
use super::due::{Due, Wait};
use super::fields::FieldForm;
use super::install::{self, facts, line};
use super::listing::Load;
use super::soft_button;
use super::store::{PluginStore, Work};
use super::{cut, listed};
use crate::dialogs::{self, main_button};
use crate::i18n::{t, ta};
use crate::theme::{FONT_MONO, Tokens};
use crate::ui::{self, Spinner, dot, icon, icon_button, quiet_button, visible_line, visible_text};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use hermes_client::plugins::{Accepted, Entry, Link, Plugin, Source, Tier};
use std::ops::Range;

/// Height of a line of the catalogue, for the normal text size.
const ENTRY: f32 = 62.;
/// The most links to pictures of one entry.
const PICTURES: usize = 20;
/// Lines wider than this are hard to read.
const WIDEST: f32 = 860.;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Installed,
    Catalogue,
}

/// What fills the page in place of the list.
#[derive(Clone, PartialEq, Eq)]
enum Open {
    Plugin(String),
    Entry(String),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Show {
    All,
    On,
    Off,
    Updates,
}

impl Show {
    const EVERY: [(Show, &str); 4] = [
        (Show::All, "plug.show_all"),
        (Show::On, "plug.show_on"),
        (Show::Off, "plug.show_off"),
        (Show::Updates, "plug.show_updates"),
    ];

    fn fits(self, plugin: &Plugin) -> bool {
        match self {
            Show::All => true,
            Show::On => plugin.is_enabled(),
            Show::Off => !plugin.is_enabled(),
            Show::Updates => plugin.update.is_some(),
        }
    }
}

pub struct PluginPage {
    screens: Entity<crate::plugin_screens::Screens>,
    store: Entity<PluginStore>,
    tab: Tab,
    open: Option<Open>,
    show: Show,
    filter: Filter,
    /// The words for the installed plugins and for the catalogue.
    own_search: Entity<InputState>,
    search: Entity<InputState>,
    /// Entries of the catalogue on the screen, the best first.
    hits: Vec<usize>,
    /// The line that Enter opens.
    selected: usize,
    own_scroll: ScrollHandle,
    scroll: UniformListScrollHandle,
    detail_scroll: ScrollHandle,
    form: Option<Entity<FieldForm>>,
    focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl PluginPage {
    pub fn new(
        store: Entity<PluginStore>,
        screens: Entity<crate::plugin_screens::Screens>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let own_search = cx.new(|cx| InputState::new(window, cx).placeholder(t("plug.search_own")));
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(t("plug.search")));
        let subscriptions = vec![
            cx.observe(&screens, |_, _, cx| cx.notify()),
            cx.subscribe_in(&own_search, window, Self::on_search),
            cx.subscribe_in(&search, window, Self::on_search),
            cx.observe_in(&store, window, Self::on_store),
            ui::follow_language(&own_search, "plug.search_own", window, cx),
            ui::follow_language(&search, "plug.search", window, cx),
        ];
        store.update(cx, |store, cx| store.show(true, cx));
        Self {
            store,
            screens,
            tab: Tab::Installed,
            open: None,
            show: Show::All,
            filter: Filter::default(),
            own_search,
            search,
            hits: Vec::new(),
            selected: 0,
            own_scroll: ScrollHandle::new(),
            scroll: UniformListScrollHandle::new(),
            detail_scroll: ScrollHandle::new(),
            form: None,
            focus: cx.focus_handle(),
            _subscriptions: subscriptions,
        }
    }

    pub fn composing(&self, cx: &App) -> bool {
        self.own_search.read(cx).is_composing()
            || self.search.read(cx).is_composing()
            || self.form.as_ref().is_some_and(|form| form.read(cx).composing(cx))
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        match (&self.open, self.tab) {
            (Some(_), _) => self.focus.focus(window, cx),
            (None, Tab::Installed) => self.own_search.update(cx, |search, cx| search.focus(window, cx)),
            (None, Tab::Catalogue) => self.search.update(cx, |search, cx| search.focus(window, cx)),
        }
    }

    fn on_store(&mut self, _: Entity<PluginStore>, window: &mut Window, cx: &mut Context<Self>) {
        self.find(cx);
        if let Some(Open::Plugin(id)) = &self.open {
            match self.store.read(cx).plugin(id).cloned() {
                // The list came after the page was opened.
                Some(plugin) => match &self.form {
                    Some(form) if !plugin.fields.is_empty() => {
                        // Later: the form can be the one that changed the store.
                        let form = form.clone();
                        window.defer(cx, move |window, cx| {
                            form.update(cx, |form, cx| form.follow(&plugin, window, cx));
                        });
                    }
                    _ => self.form = self.make_form(&plugin, window, cx),
                },
                // Removed, or the agent is another one now.
                None => {
                    self.open = None;
                    self.form = None;
                }
            }
        }
        cx.notify();
    }

    fn on_search(&mut self, _: &Entity<InputState>, event: &InputEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            InputEvent::Change => {
                self.find(cx);
                self.selected = 0;
                self.scroll.scroll_to_item(0, ScrollStrategy::Top);
                cx.notify();
            }
            InputEvent::PressEnter { .. } => {
                if let Some(open) = self.at(self.selected, cx) {
                    self.open(open, window, cx);
                }
            }
            _ => {}
        }
    }

    fn find(&mut self, cx: &App) {
        let query = self.search.read(cx).value();
        let catalogue = self.store.read(cx).catalogue.ready();
        self.hits = catalogue.map(|catalogue| catalogue.search(&query, self.filter)).unwrap_or_default();
    }

    /// The installed plugins that fit the words and the filter.
    fn own(&self, cx: &App) -> Vec<Plugin> {
        let query = self.own_search.read(cx).value().trim().to_lowercase();
        let fits = |plugin: &&Plugin| {
            let words = [&plugin.name, &plugin.description];
            self.show.fits(plugin) && words.into_iter().any(|text| text.to_lowercase().contains(&query))
        };
        let plugins = self.store.read(cx).list.rows.ready();
        plugins.into_iter().flatten().filter(fits).cloned().collect()
    }

    fn at(&self, ix: usize, cx: &App) -> Option<Open> {
        match self.tab {
            Tab::Installed => self.own(cx).get(ix).map(|plugin| Open::Plugin(plugin.id().to_owned())),
            Tab::Catalogue => {
                let catalogue = self.store.read(cx).catalogue.ready()?;
                Some(Open::Entry(catalogue.at(*self.hits.get(ix)?).name.clone()))
            }
        }
    }

    fn go(&mut self, tab: Tab, window: &mut Window, cx: &mut Context<Self>) {
        self.tab = tab;
        self.open = None;
        self.form = None;
        self.selected = 0;
        if tab == Tab::Catalogue {
            self.store.update(cx, |store, cx| store.need_catalogue(false, cx));
        }
        self.focus(window, cx);
        cx.notify();
    }

    fn open(&mut self, open: Open, window: &mut Window, cx: &mut Context<Self>) {
        self.form = match &open {
            Open::Plugin(id) => {
                let plugin = self.store.read(cx).plugin(id).cloned();
                plugin.and_then(|plugin| self.make_form(&plugin, window, cx))
            }
            Open::Entry(_) => None,
        };
        self.open = Some(open);
        self.detail_scroll.set_offset(Point::default());
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn make_form(&self, plugin: &Plugin, window: &mut Window, cx: &mut Context<Self>) -> Option<Entity<FieldForm>> {
        let store = self.store.clone();
        (!plugin.fields.is_empty()).then(|| cx.new(|cx| FieldForm::new(store, plugin, window, cx)))
    }

    fn back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.form = None;
        self.open = None;
        self.focus(window, cx);
        cx.notify();
    }

    /// Up and down go through the list while the words are being typed.
    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let search = if self.tab == Tab::Installed { &self.own_search } else { &self.search };
        if self.open.is_some() || !search.focus_handle(cx).is_focused(window) || event.keystroke.modifiers.modified() {
            return;
        }
        let count = if self.tab == Tab::Installed { self.own(cx).len() } else { self.hits.len() };
        let step = match event.keystroke.key.as_str() {
            "down" => 1,
            "up" => -1,
            "pagedown" => 8,
            "pageup" => -8,
            _ => return,
        };
        self.selected = self.selected.saturating_add_signed(step).min(count.saturating_sub(1));
        match self.tab {
            Tab::Installed => self.own_scroll.scroll_to_item(self.selected),
            Tab::Catalogue => self.scroll.scroll_to_item(self.selected, ScrollStrategy::Center),
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn ask_remove(&self, plugin: &Plugin, window: &mut Window, cx: &mut Context<Self>) {
        let (store, plugin, profile) = (self.store.downgrade(), plugin.clone(), self.store.read(cx).profile.clone());
        let title = ta("plug.remove_title", visible_line(&plugin.name));
        let text = t(if plugin.desktop_half { "plug.remove_text_desktop" } else { "plug.remove_text" });
        let text = self.store.read(cx).for_agent(&profile, text, cx);
        dialogs::confirm(title, text, t("plug.remove"), true, window, cx, move |window, cx| {
            let _ = store.update(cx, |store, cx| store.remove(&profile, &plugin, window, cx));
        });
    }

    // ---- the frame ----

    fn render_top(&self, tk: &Tokens, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let store = self.store.read(cx);
        let counts = [
            (Tab::Installed, "plug.installed_tab", store.list.rows.ready().map(Vec::len)),
            (Tab::Catalogue, "plug.catalogue_tab", store.catalogue.ready().map(|catalogue| catalogue.len())),
        ];
        let tabs = counts.map(|(tab, label, count)| {
            let on = self.tab == tab;
            let count = count.map(|count| div().text_color(tk.text_faint).child(count.to_string()));
            quiet_button(label, cx)
                .aria_selected(on)
                .accessibility_label(t(label))
                .when(on, |button| button.bg(tk.fill_strong).text_color(tk.text))
                .child(h_flex().gap_1p5().child(t(label)).children(count))
                .on_click(cx.listener(move |this, _, window, cx| this.go(tab, window, cx)))
        });
        h_flex().flex_wrap().gap_2().children(tabs).child(div().flex_1()).child(
            soft_button("from-address", cx)
                .icon(icon(IconName::GitBranch, 14.))
                .label(t("plug.from_address"))
                .on_click(cx.listener(|this, _, window, cx| install::open(this.store.clone(), None, window, cx))),
        )
    }

    /// What the running gateway still lacks, with the way to it.
    fn render_due(&self, tk: &Tokens, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let store = self.store.read(cx);
        let restarting = store.restarting;
        type Kind = fn(&Due) -> bool;
        let kinds: [(&str, Kind); 3] = [
            ("plug.due", |due| due.gateway == Some(Wait::Start)),
            ("plug.due_off", |due| due.gateway == Some(Wait::Stop)),
            ("plug.due_backend", |due| due.backend),
        ];
        let due = kinds.into_iter().filter_map(|(id, fits)| {
            let names: Vec<_> = store.all_due().filter(|due| fits(due)).map(|due| visible_line(&due.name)).collect();
            (!names.is_empty()).then(|| ta(id, names.join(", ")))
        });
        let gateway = store.all_due().any(|due| due.gateway.is_some());
        let backend = store.all_due().any(|due| due.backend).then(|| t("plug.backend_how").to_owned());
        let text = if restarting {
            t("plug.restarting").to_owned()
        } else {
            due.chain(backend).collect::<Vec<_>>().join("\n")
        };
        if text.is_empty() {
            return None;
        }
        Some(
            h_flex()
                .flex_wrap()
                .gap_3()
                .p_3()
                .rounded(px(8.))
                .border_1()
                .border_color(tk.line)
                .bg(tk.card)
                .child(if restarting {
                    Spinner::new(15.).into_any_element()
                } else {
                    icon(IconName::CircleAlert, 15.).text_color(tk.warn).into_any_element()
                })
                .child(div().flex_1().min_w(px(150.)).text_size(rems(0.8125)).child(text))
                .when(!restarting && gateway, |d| {
                    // It can have happened on the server, which this app does not see.
                    d.child(quiet_button("was-restarted", cx).label(t("plug.was_restarted")).on_click(cx.listener(
                        |this, _, window, cx| {
                            this.store.update(cx, |store, cx| {
                                store.gateway_restarted(vec![store.profile.clone()], window, cx);
                            });
                        },
                    )))
                    .child(soft_button("restart-gateway", cx).label(t("plug.restart")).on_click(
                        cx.listener(|this, _, window, cx| {
                            this.store.update(cx, |store, cx| store.ask_restart(store.profile.clone(), window, cx));
                        }),
                    ))
                }),
        )
    }

    /// The list on the screen is older than it should be.
    fn render_old(&self, tk: &Tokens, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let error = self.store.read(cx).list.old.as_ref()?;
        let text = line(IconName::CircleAlert, tk.warn, ta("plug.not_refreshed", visible_line(error)));
        Some(h_flex().gap_3().child(div().flex_1().min_w_0().child(text)).child(
            soft_button("refresh", cx).label(t("common.retry")).on_click(cx.listener(|this, _, _, cx| {
                this.store.update(cx, |store, cx| store.reload(cx));
            })),
        ))
    }

    // ---- the installed plugins ----

    fn render_own_tools(&self, tk: &Tokens, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let store = self.store.read(cx);
        let updates = store.list.rows.ready().into_iter().flatten().filter(|plugin| plugin.update.is_some()).count();
        let busy = store.checking || store.updating_all;
        let auto = store.auto_update;
        let this = cx.entity().downgrade();
        let (now, label) = Show::EVERY.into_iter().find(|(show, _)| *show == self.show).unwrap_or(Show::EVERY[0]);
        let choose = move |menu: PopupMenu, _: &mut Window, _: &mut Context<PopupMenu>| {
            Show::EVERY.into_iter().fold(menu, |menu, (show, label)| {
                let this = this.clone();
                menu.item(PopupMenuItem::new(t(label)).checked(show == now).on_click(move |_, _, cx| {
                    let _ = this.update(cx, |this, cx| {
                        this.show = show;
                        this.selected = 0;
                        cx.notify();
                    });
                }))
            })
        };
        v_flex()
            .gap_2()
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_2()
                    .child(div().flex_1().min_w(px(150.)).child(self.search_box(&self.own_search, tk)))
                    .child(
                        soft_button("rescan", cx)
                            .label(t("screen.scan"))
                            .on_click(cx.listener(|this, _, _, cx| this.screens.update(cx, |s, cx| s.reload(cx)))),
                    )
                    .when(self.screens.read(cx).has_commands(), |d| {
                        d.child(
                            soft_button("commands", cx).label(t("screen.commands")).tooltip("Ctrl Shift J").on_click(
                                cx.listener(|this, _, w, cx| this.screens.update(cx, |s, cx| s.commands(w, cx))),
                            ),
                        )
                    })
                    .child(soft_button("show", cx).label(t(label)).dropdown_caret(true).dropdown_menu(choose))
                    .child(
                        icon_button("check", IconName::RefreshCw, t("plug.check"), cx)
                            .loading(store.checking)
                            .disabled(busy)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.store.update(cx, |store, cx| store.check(window, cx));
                            })),
                    ),
            )
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_3()
                    .min_h(px(28.))
                    .text_size(rems(0.8125))
                    .text_color(tk.text_soft)
                    .when_some(auto, |d, on| {
                        d.child(
                            h_flex()
                                .max_w_full()
                                .gap_2()
                                .child(
                                    Switch::new("auto-update")
                                        .small()
                                        .accessibility_label(t("plug.auto_update"))
                                        .checked(on)
                                        .disabled(store.switching_auto)
                                        .on_change(cx.listener(|this, on: &bool, window, cx| {
                                            let on = *on;
                                            this.store.update(cx, |store, cx| store.set_auto_update(on, window, cx));
                                        })),
                                )
                                .child(div().min_w_0().child(t("plug.auto_update"))),
                        )
                    })
                    .child(div().flex_1())
                    .when(updates > 0 || store.updating_all, |d| {
                        d.child(
                            main_button("update-all", ta("plug.update_count", updates), false)
                                .loading(store.updating_all)
                                .disabled(busy)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.store.update(cx, |store, cx| store.update_all(window, cx));
                                })),
                        )
                    }),
            )
    }

    fn search_box(&self, search: &Entity<InputState>, tk: &Tokens) -> Input {
        Input::new(search).small().cleanable(true).prefix(icon(IconName::Search, 14.).text_color(tk.text_faint))
    }

    fn render_own(&self, tk: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let words = self.own_search.read(cx).value();
        let installed = self.store.read(cx).list.rows.ready().cloned().unwrap_or_default();
        let here = desktop::rows(&self.screens, &installed, &words, cx);
        match &self.store.read(cx).list.rows {
            Load::Waiting if here.is_empty() => return waiting(tk).into_any_element(),
            Load::Waiting => {}
            Load::Failed(error) => {
                let error = error.clone();
                return v_flex()
                    .id("local-only")
                    .overflow_y_scroll()
                    .gap_2()
                    .children(here)
                    .child(failed(error, tk, cx, |this, cx| this.store.update(cx, |store, cx| store.reload(cx))))
                    .into_any_element();
            }
            Load::Ready(_) => {}
        }
        let plugins = self.own(cx);
        if plugins.is_empty() && here.is_empty() {
            let none = self.store.read(cx).list.rows.ready().is_some_and(Vec::is_empty);
            return empty(t(if none { "plug.none" } else { "plug.no_hits" }), tk).into_any_element();
        }
        let rows: Vec<_> =
            plugins.iter().enumerate().map(|(ix, plugin)| self.render_plugin(ix, plugin, tk, cx)).collect();
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .child(
                v_flex()
                    .id("own")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.own_scroll)
                    .gap_2()
                    .children(here)
                    .children(rows),
            )
            .vertical_scrollbar(&self.own_scroll)
            .into_any_element()
    }

    fn render_plugin(
        &self,
        ix: usize,
        plugin: &Plugin,
        tk: &Tokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let id = plugin.id().to_owned();
        h_flex()
            .id(("plugin", ix))
            .flex_none()
            .flex_wrap()
            .items_start()
            .gap_3()
            .p_3()
            .rounded(px(8.))
            .border_1()
            .border_color(if ix == self.selected { tk.row_selected_line } else { tk.line })
            .bg(tk.card)
            .cursor_pointer()
            .hover(|d| d.bg(tk.fill))
            .tab_index(0)
            .focus_visible(|d| d.border_color(tk.accent_text))
            .child(
                v_flex()
                    .flex_1()
                    .min_w(px(130.))
                    .gap_1()
                    .child(render_name(plugin, tk))
                    .when(!plugin.description.is_empty(), |d| {
                        d.child(
                            div()
                                .line_clamp(2)
                                .text_ellipsis()
                                .text_size(rems(0.8125))
                                .text_color(tk.text_soft2)
                                .child(visible_line(&plugin.description)),
                        )
                    })
                    .children(self.render_state(plugin, tk, cx)),
            )
            .child(
                h_flex()
                    .flex_none()
                    .gap_2()
                    .children(self.render_update(ix, plugin, cx))
                    .child(self.render_switch(ix, plugin, cx)),
            )
            .on_click(cx.listener(move |this, _, window, cx| this.open(Open::Plugin(id.clone()), window, cx)))
    }

    /// Only what deserves a look: a restart that is due, and servers that do not run.
    fn render_state(&self, plugin: &Plugin, tk: &Tokens, cx: &App) -> Vec<Div> {
        let mut out = Vec::new();
        if let Some(due) = self.store.read(cx).due(plugin.id()) {
            out.push(line(IconName::CircleAlert, tk.warn, due.text()));
        }
        let servers = plugin.servers.iter().filter(|server| plugin.is_enabled() && server.link != Link::Connected);
        out.extend(servers.map(|server| server_line(server, tk)));
        out
    }

    fn render_switch(&self, ix: usize, plugin: &Plugin, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let work = self.store.read(cx).work(plugin.id());
        let fixed = plugin.key.is_none() || work.is_some();
        let on = plugin.is_enabled();
        let plugin = plugin.clone();
        h_flex()
            .id(("switch", ix))
            .h(px(28.))
            .gap_2()
            // A click beside the small switch is not one on the row behind it.
            .on_click(|_, _, cx| cx.stop_propagation())
            .when(work.is_some_and(|work| work != Work::Update), |d| d.child(Spinner::new(14.)))
            .child(
                Switch::new(("on", ix))
                    .small()
                    .accessibility_label(visible_line(&plugin.name))
                    .checked(on)
                    .disabled(fixed)
                    .on_change(cx.listener(move |this, on: &bool, window, cx| {
                        let on = *on;
                        this.store.update(cx, |store, cx| store.switch(&plugin, on, window, cx));
                    })),
            )
    }

    fn render_update(&self, ix: usize, plugin: &Plugin, cx: &mut Context<Self>) -> Option<Button> {
        let store = self.store.read(cx);
        let target = plugin.update.as_ref()?;
        let label =
            if target.is_empty() { t("plug.update").to_owned() } else { ta("plug.update_to", visible_line(target)) };
        let work = store.work(plugin.id());
        let busy = work.is_some() || store.updating_all;
        let plugin = plugin.clone();
        Some(soft_button(("update", ix), cx).label(label).loading(work == Some(Work::Update)).disabled(busy).on_click(
            cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.store.update(cx, |store, cx| {
                    store.update(&store.profile.clone(), &plugin, Accepted::default(), window, cx);
                });
            }),
        ))
    }

    // ---- the catalogue ----

    fn render_catalogue_tools(&self, tk: &Tokens, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let shelf = self.filter.category.and_then(|id| CATEGORIES.iter().find(|(category, _)| *category == id));
        let shelf = shelf.map_or(t("plug.all_categories"), |(_, label)| t(label));
        let tier = self.filter.tier.map_or(t("plug.all_tiers"), tier_name);
        let set = |this: &WeakEntity<Self>, change: fn(&mut Filter, Filter), to: Filter| {
            let this = this.clone();
            move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                let _ = this.update(cx, |this, cx| {
                    change(&mut this.filter, to);
                    this.selected = 0;
                    this.find(cx);
                    this.scroll.scroll_to_item(0, ScrollStrategy::Top);
                    cx.notify();
                });
            }
        };
        let (this, now) = (cx.entity().downgrade(), self.filter);
        let shelves = move |menu: PopupMenu, _: &mut Window, _: &mut Context<PopupMenu>| {
            let all = [(None, "plug.all_categories")].into_iter();
            let all = all.chain(CATEGORIES.map(|(id, label)| (Some(id), label)));
            all.fold(menu, |menu, (category, label)| {
                let to = Filter { category, ..Filter::default() };
                let pick = set(&this, |filter, to| filter.category = to.category, to);
                menu.item(PopupMenuItem::new(t(label)).checked(now.category == category).on_click(pick))
            })
        };
        let this = cx.entity().downgrade();
        let tiers = move |menu: PopupMenu, _: &mut Window, _: &mut Context<PopupMenu>| {
            [None, Some(Tier::Official), Some(Tier::Verified), Some(Tier::Community)].into_iter().fold(
                menu,
                |menu, tier| {
                    let to = Filter { tier, ..Filter::default() };
                    let pick = set(&this, |filter, to| filter.tier = to.tier, to);
                    let label = tier.map_or(t("plug.all_tiers"), tier_name);
                    menu.item(PopupMenuItem::new(label).checked(now.tier == tier).on_click(pick))
                },
            )
        };
        h_flex()
            .flex_wrap()
            .gap_2()
            .child(div().flex_1().min_w(px(150.)).child(self.search_box(&self.search, tk)))
            .child(soft_button("shelf", cx).label(shelf).dropdown_caret(true).dropdown_menu(shelves))
            .child(soft_button("tier", cx).label(tier).dropdown_caret(true).dropdown_menu(tiers))
            .child(
                icon_button("again", IconName::RefreshCw, t("plug.reload_catalogue"), cx)
                    .loading(self.store.read(cx).is_reading_catalogue())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.store.update(cx, |store, cx| store.need_catalogue(true, cx));
                    })),
            )
    }

    fn render_catalogue(&self, tk: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        match &self.store.read(cx).catalogue {
            Load::Waiting => return waiting(tk).into_any_element(),
            Load::Failed(error) => {
                let error = error.clone();
                return failed(error, tk, cx, |this, cx| {
                    this.store.update(cx, |store, cx| store.need_catalogue(true, cx));
                })
                .into_any_element();
            }
            Load::Ready(_) if self.hits.is_empty() => return empty(t("plug.no_hits"), tk).into_any_element(),
            Load::Ready(_) => {}
        }
        let draw = cx.processor(|this, range: Range<usize>, _, cx| {
            let tk = Tokens::get(cx);
            range.filter_map(|ix| this.render_entry(ix, &tk, cx)).collect()
        });
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .child(uniform_list("catalogue", self.hits.len(), draw).track_scroll(&self.scroll).size_full())
            .vertical_scrollbar(&self.scroll)
            .into_any_element()
    }

    fn render_entry(&self, ix: usize, tk: &Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        let store = self.store.read(cx);
        let entry = store.catalogue.ready()?.at(*self.hits.get(ix)?);
        let (name, faint) = (entry.name.clone(), tk.text_faint);
        let state = match (store.work(&entry.name), store.installed(&entry.name)) {
            (Some(Work::Install), _) => Some(t("plug.installing")),
            (_, Some(plugin)) if plugin.update.is_some() => Some(t("plug.has_update")),
            (_, Some(_)) => Some(t("plug.is_installed")),
            _ => None,
        };
        let row = h_flex()
            .id(("entry", ix))
            .h(rems((ENTRY - 4.) / 16.))
            .px_3()
            .gap_3()
            .rounded(px(6.))
            .cursor_pointer()
            .when(ix == self.selected, |d| d.bg(tk.fill))
            .hover(|d| d.bg(tk.fill_strong))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(
                        h_flex()
                            .gap_2()
                            .overflow_hidden()
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(rems(0.875))
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(visible_line(entry.label())),
                            )
                            // Two entries can have the same title, but never the same name.
                            .when(entry.name != entry.label(), |d| {
                                let name = visible_line(&entry.name);
                                d.child(div().min_w_0().truncate().text_size(rems(0.75)).text_color(faint).child(name))
                            })
                            .children(entry.tier.map(|tier| tier_badge(tier, tk))),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(rems(0.8))
                            .text_color(tk.text_soft2)
                            .child(visible_line(&entry.description)),
                    ),
            )
            .children(state.map(|state| div().flex_none().text_size(rems(0.75)).text_color(tk.ok).child(state)))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.selected = ix;
                this.open(Open::Entry(name.clone()), window, cx);
            }));
        Some(div().h(rems(ENTRY / 16.)).pr_2().child(row).into_any_element())
    }

    // ---- one plugin ----

    fn render_detail(&self, open: &Open, tk: &Tokens, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let store = self.store.clone();
        let store = store.read(cx);
        let content = match open {
            Open::Plugin(id) => store.plugin(id).cloned().map(|plugin| self.render_own_detail(&plugin, tk, window, cx)),
            Open::Entry(name) => {
                let entry = store.catalogue.ready().and_then(|catalogue| catalogue.find(name)).cloned();
                entry.map(|entry| self.render_entry_detail(&entry, tk, cx))
            }
        };
        let back = if self.tab == Tab::Installed { t("plug.installed_tab") } else { t("plug.catalogue_tab") };
        v_flex()
            .flex_1()
            .min_h_0()
            .gap_3()
            .child(
                h_flex().child(
                    quiet_button("back", cx)
                        .icon(icon(IconName::ArrowLeft, 14.))
                        .label(back)
                        .on_click(cx.listener(|this, _, window, cx| this.back(window, cx))),
                ),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .id("detail")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.detail_scroll)
                            .child(v_flex().gap_5().pb_6().pr_3().children(content.into_iter().flatten())),
                    )
                    .vertical_scrollbar(&self.detail_scroll),
            )
            .into_any_element()
    }

    fn render_own_detail(
        &self,
        plugin: &Plugin,
        tk: &Tokens,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let busy = self.store.read(cx).work(plugin.id()).is_some();
        let mut out = Vec::new();
        let mut head = v_flex().gap_2().child(render_name(plugin, tk).text_size(rems(1.05)));
        if !plugin.description.is_empty() {
            head = head.child(paragraph(&plugin.description, tk));
        }
        out.push(head.into_any_element());

        let removed = plugin.clone();
        let label = t(if plugin.is_enabled() { "plug.is_on" } else { "plug.is_off" });
        out.push(
            h_flex()
                .flex_wrap()
                .gap_3()
                .child(self.render_switch(0, plugin, cx))
                .child(div().text_size(rems(0.8438)).child(label))
                .children(self.render_update(0, plugin, cx))
                .child(div().flex_1())
                .when(plugin.is_removable(), |d| {
                    d.child(
                        quiet_button("remove", cx)
                            .icon(icon(IconName::Trash, 14.))
                            .label(t("plug.remove"))
                            .text_color(if busy { tk.text_faint } else { tk.bad })
                            .disabled(busy)
                            .on_click(cx.listener(move |this, _, window, cx| this.ask_remove(&removed, window, cx))),
                    )
                })
                .into_any_element(),
        );
        let state = self.render_state(plugin, tk, cx);
        if !state.is_empty() {
            out.push(v_flex().gap_1p5().children(state).into_any_element());
        }
        if let Some(half) = desktop::section(&self.screens, plugin, window, cx) {
            out.push(part(t("plug.desktop_title"), tk).child(half).into_any_element());
        }
        if let Some(form) = &self.form {
            out.push(part(t("plug.settings"), tk).child(form.clone()).into_any_element());
        }
        let connected = plugin.servers.iter().filter(|server| server.link == Link::Connected);
        let connected: Vec<_> = connected.map(|server| server_line(server, tk)).collect();
        if !connected.is_empty() {
            out.push(part(t("plug.servers"), tk).children(connected).into_any_element());
        }
        if !plugin.tools.is_empty() {
            out.push(part(t("plug.tools_title"), tk).child(mono(listed(&plugin.tools), tk)).into_any_element());
        }
        out.push(self.render_origin(plugin, tk, cx).into_any_element());
        out
    }

    fn render_origin(&self, plugin: &Plugin, tk: &Tokens, cx: &mut Context<Self>) -> Div {
        let mut out = part(t("plug.origin"), tk).child(soft(source_name(plugin), tk));
        if let Some(sha) = &plugin.pinned_sha {
            out = out.child(soft(ta("plug.pinned", short(sha)), tk));
        } else if let Some(sha) = &plugin.installed_sha {
            out = out.child(soft(ta("plug.at_commit", short(sha)), tk));
        }
        if !plugin.install_dir.is_empty() {
            out = out.child(mono(visible_line(&plugin.install_dir), tk));
        }
        let Some(name) = plugin.catalogue_name.clone() else { return out };
        out.child(h_flex().child(soft_button("see-entry", cx).label(t("plug.see_entry")).on_click(cx.listener(
            move |this, _, window, cx| {
                this.go(Tab::Catalogue, window, cx);
                this.open(Open::Entry(name.clone()), window, cx);
            },
        ))))
    }

    fn render_entry_detail(&self, entry: &Entry, tk: &Tokens, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut out = Vec::new();
        let shelf = CATEGORIES.iter().find(|(id, _)| *id == entry.category).map(|(_, label)| t(label));
        let facts_line = [
            (entry.name != entry.label()).then(|| visible_line(&entry.name)),
            (!entry.version.is_empty()).then(|| visible_line(&entry.version)),
            (!entry.maintainer.is_empty()).then(|| ta("plug.by", visible_line(&entry.maintainer))),
            shelf.map(str::to_owned),
        ];
        out.push(
            v_flex()
                .gap_2()
                .child(
                    h_flex()
                        .flex_wrap()
                        .gap_2()
                        .child(ui::heading(visible_line(entry.label())))
                        .children(entry.tier.map(|tier| tier_badge(tier, tk))),
                )
                .child(soft(facts_line.into_iter().flatten().collect::<Vec<_>>().join(" · "), tk))
                .children(entry.tier.map(|tier| soft(tier_text(tier), tk)))
                .into_any_element(),
        );
        out.push(self.render_entry_buttons(entry, tk, cx).into_any_element());
        out.push(paragraph(&entry.description, tk).into_any_element());
        if !entry.known_issues.is_empty() {
            let issues = cut(&entry.known_issues, visible_text)
                .into_iter()
                .map(|text| line(IconName::CircleAlert, tk.warn, text));
            out.push(part(t("plug.issues"), tk).children(issues).into_any_element());
        }
        let facts = facts(entry);
        if !facts.is_empty() {
            out.push(part(t("plug.facts"), tk).children(facts.into_iter().map(|f| soft(f, tk))).into_any_element());
        }
        let links = links(entry);
        let links = links.into_iter().enumerate().map(|(ix, (label, url))| {
            soft_button(("link", ix), cx)
                .icon(icon(IconName::ExternalLink, 13.))
                .label(label)
                .tooltip(SharedString::from(visible_line(&url)))
                .on_click(move |_, window, cx| ui::open_link(&url, window, cx))
        });
        out.push(part(t("plug.links"), tk).child(h_flex().flex_wrap().gap_2().children(links)).into_any_element());
        out
    }

    fn render_entry_buttons(&self, entry: &Entry, tk: &Tokens, cx: &mut Context<Self>) -> Div {
        let store = self.store.read(cx);
        let pin = desktop::pin(entry);
        let row =
            h_flex().flex_wrap().gap_2().when(pin.urls().is_some() && !self.screens.read(cx).has(&entry.name), |row| {
                row.child(soft_button("screen-install", cx).label(t("screen.install")).on_click(
                    cx.listener(move |this, _, w, cx| this.screens.update(cx, |s, cx| s.review(pin.clone(), w, cx))),
                ))
            });
        if store.work(&entry.name) == Some(Work::Install) {
            return row.child(Spinner::new(14.)).child(soft(t("plug.installing"), tk));
        }
        if let Some(plugin) = store.installed(&entry.name).cloned() {
            let see = self.render_see(plugin.id().to_owned(), cx);
            let done = line(IconName::Check, tk.ok, t("plug.is_installed").into());
            return row.child(div().child(done)).child(see).children(self.render_update(0, &plugin, cx));
        }
        // Without the list nobody knows whether it is there already.
        let ready = store.list.rows.ready().is_some();
        let namesake = store.namesake(&entry.name).map(|plugin| plugin.id().to_owned());
        let picked = entry.clone();
        let install =
            row.child(main_button("install-entry", t("plug.review_install"), false).disabled(!ready).on_click(
                cx.listener(move |this, _, window, cx| {
                    install::open(this.store.clone(), Some(picked.clone()), window, cx);
                }),
            ));
        let Some(id) = namesake else { return install };
        let note = line(IconName::CircleAlert, tk.warn, t("plug.namesake").into());
        v_flex().gap_2().child(note).child(install.child(self.render_see(id, cx)))
    }

    fn render_see(&self, id: String, cx: &mut Context<Self>) -> Button {
        soft_button("see-own", cx).label(t("plug.see_own")).on_click(cx.listener(move |this, _, window, cx| {
            this.go(Tab::Installed, window, cx);
            this.open(Open::Plugin(id.clone()), window, cx);
        }))
    }
}

impl Render for PluginPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tk = Tokens::get(cx);
        let body = match &self.open {
            Some(open) => self.render_detail(&open.clone(), &tk, window, cx),
            None => {
                let (tools, list) = match self.tab {
                    Tab::Installed => (self.render_own_tools(&tk, cx).into_any_element(), self.render_own(&tk, cx)),
                    Tab::Catalogue => {
                        (self.render_catalogue_tools(&tk, cx).into_any_element(), self.render_catalogue(&tk, cx))
                    }
                };
                v_flex().flex_1().min_h_0().gap_3().child(tools).child(list).into_any_element()
            }
        };
        v_flex()
            .id("plugins")
            .size_full()
            .track_focus(&self.focus)
            .items_center()
            .capture_key_down(cx.listener(Self::key))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" && this.open.is_some() {
                    this.back(window, cx);
                    cx.stop_propagation();
                }
            }))
            .child(
                v_flex()
                    .size_full()
                    .max_w(px(WIDEST))
                    .px_4()
                    .pt_4()
                    .gap_3()
                    .when(self.open.is_none(), |d| d.child(self.render_top(&tk, cx)))
                    .children(self.render_due(&tk, cx))
                    .children(self.render_old(&tk, cx))
                    .child(body),
            )
    }
}

/// The name with its version and where it comes from.
fn render_name(plugin: &Plugin, tk: &Tokens) -> Div {
    let version = (!plugin.version.is_empty()).then(|| visible_line(&plugin.version));
    h_flex()
        .flex_wrap()
        .gap_2()
        .text_size(rems(0.875))
        .child(div().font_weight(FontWeight::MEDIUM).child(visible_line(&plugin.name)))
        .children(version.map(|version| div().text_size(rems(0.75)).text_color(tk.text_faint).child(version)))
        .map(|d| match (plugin.tier, plugin.source) {
            (Some(tier), _) => d.child(tier_badge(tier, tk)),
            (None, Source::Bundled) => d.child(badge(t("plug.from_hermes"), tk.text_soft2, tk)),
            (None, _) => d.child(badge(t("plug.from_elsewhere"), tk.warn, tk)),
        })
        .when(plugin.pinned_sha.is_some(), |d| d.child(badge(t("plug.pinned_badge"), tk.text_soft2, tk)))
}

pub(crate) fn badge(text: &'static str, color: Hsla, tk: &Tokens) -> Div {
    div().flex_none().px_1p5().rounded(px(4.)).bg(tk.fill_strong).text_size(rems(0.7)).text_color(color).child(text)
}

fn tier_badge(tier: Tier, tk: &Tokens) -> Div {
    let color = match tier {
        Tier::Official => tk.accent_text,
        Tier::Verified => tk.ok,
        Tier::Community => tk.text_soft2,
    };
    badge(tier_name(tier), color, tk)
}

fn tier_name(tier: Tier) -> &'static str {
    match tier {
        Tier::Official => t("plug.official"),
        Tier::Verified => t("plug.verified"),
        Tier::Community => t("plug.community"),
    }
}

pub fn tier_text(tier: Tier) -> &'static str {
    match tier {
        Tier::Official => t("plug.official_text"),
        Tier::Verified => t("plug.verified_text"),
        Tier::Community => t("plug.community_text"),
    }
}

fn source_name(plugin: &Plugin) -> String {
    match (&plugin.catalogue_name, plugin.source) {
        (Some(name), _) => ta("plug.source_catalogue", visible_line(name)),
        (None, Source::Bundled) => t("plug.source_bundled").into(),
        (None, Source::Git) => t("plug.source_git").into(),
        (None, Source::User) => t("plug.source_user").into(),
        (None, Source::Project) => t("plug.source_project").into(),
        (None, Source::Package) => t("plug.source_package").into(),
    }
}

fn server_line(server: &hermes_client::plugins::PluginServer, tk: &Tokens) -> Div {
    let color = match server.link {
        Link::Connected => tk.ok,
        Link::Impossible => tk.bad,
        Link::Other => tk.warn,
    };
    let name = visible_line(&server.name);
    let text = match (server.sentence.as_str(), server.link) {
        ("", Link::Connected) => name,
        ("", _) => ta("plug.server_away", name),
        (sentence, _) => format!("{name}: {}", visible_text(sentence)),
    };
    h_flex()
        .items_start()
        .gap_2()
        .text_size(rems(0.78))
        .text_color(tk.text_soft)
        .child(h_flex().flex_none().h(rems(1.26)).child(dot(color)))
        .child(div().flex_1().min_w_0().child(text))
}

/// Where to read more. The app itself loads nothing from there.
fn links(entry: &Entry) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if entry.repo.starts_with("https://github.com/") {
        let folder = if entry.subdir.is_empty() { String::new() } else { format!("/{}", entry.subdir) };
        let repo = entry.repo.trim_end_matches('/').trim_end_matches(".git");
        out.push((t("plug.link_code").into(), format!("{repo}/tree/{}{folder}", entry.sha)));
    } else if !entry.repo.is_empty() {
        out.push((t("plug.link_code").into(), entry.repo.clone()));
    }
    if !entry.docs_url.is_empty() {
        out.push((t("plug.link_docs").into(), entry.docs_url.clone()));
    }
    let pictures = entry.screenshots.iter().take(PICTURES).enumerate();
    out.extend(pictures.map(|(ix, url)| (ta("plug.link_picture", ix + 1), url.clone())));
    out
}

fn part(title: &'static str, tk: &Tokens) -> Div {
    v_flex().gap_2().child(
        div().text_size(rems(0.75)).text_color(tk.text_faint).pb_1().border_b_1().border_color(tk.line).child(title),
    )
}

fn soft(text: impl Into<SharedString>, tk: &Tokens) -> Div {
    div().text_size(rems(0.8125)).text_color(tk.text_soft2).child(text.into())
}

fn mono(text: String, tk: &Tokens) -> Div {
    div().font_family(FONT_MONO).text_size(rems(0.75)).text_color(tk.text_soft2).child(text)
}

fn paragraph(text: &str, tk: &Tokens) -> Div {
    div().text_size(rems(0.875)).line_height(relative(1.55)).text_color(tk.text_soft).child(visible_text(text))
}

fn waiting(tk: &Tokens) -> Div {
    h_flex().gap_2().py_6().justify_center().text_color(tk.text_soft2).child(Spinner::new(14.)).child(t("list.loading"))
}

fn empty(text: &'static str, tk: &Tokens) -> Div {
    div().py_6().text_center().text_size(rems(0.875)).text_color(tk.text_soft2).child(text)
}

fn failed(
    error: String,
    tk: &Tokens,
    cx: &mut Context<PluginPage>,
    again: fn(&mut PluginPage, &mut Context<PluginPage>),
) -> Div {
    v_flex()
        .py_6()
        .gap_3()
        .items_center()
        .text_size(rems(0.875))
        .text_color(tk.text_soft2)
        .child(div().text_center().child(visible_text(&error)))
        .child(
            soft_button("read-again", cx)
                .label(t("common.retry"))
                .on_click(cx.listener(move |this, _, _, cx| again(this, cx))),
        )
}

pub fn short(sha: &str) -> String {
    visible_line(&sha.chars().take(8).collect::<String>())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    #[test]
    fn links_lead_to_the_commit_that_would_be_installed() {
        let entry = Entry {
            repo: "https://github.com/example/garden.git".into(),
            sha: "2".repeat(40),
            subdir: "plugin".into(),
            screenshots: vec!["https://example.org/a.png".into()],
            ..Entry::default()
        };
        let links = links(&entry);
        assert_eq!(links[0].1, format!("https://github.com/example/garden/tree/{}/plugin", "2".repeat(40)));
        assert_eq!(links.len(), 2);
    }

    #[test]
    fn a_filter_shows_what_it_says() {
        use hermes_client::plugins::Status;
        let on = Plugin { status: Status::Enabled, update: Some(String::new()), ..Plugin::default() };
        let unused = Plugin::default();
        assert!(Show::On.fits(&on) && Show::Updates.fits(&on) && !Show::Off.fits(&on));
        assert!(Show::Off.fits(&unused) && Show::All.fits(&unused) && !Show::Updates.fits(&unused));
    }
}
