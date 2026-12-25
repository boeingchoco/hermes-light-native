//! Settings of this app. Server settings belong to the server.

use crate::{
    actions::OpenPlugins,
    appearance::AppearancePage,
    dialogs,
    i18n::{t, ta},
    log_file,
    prefs::{Env, Prefs},
    server::Server,
    theme::{self, Tokens},
    ui::{self, dot, framed_button, quiet_button},
};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use hermes_client::auth::{self, Credential};
use hermes_client::client::ConnState;
use hermes_client::store::{Connection, Store};
use std::rc::Rc;
use std::sync::Arc;

pub const SIZES: [u32; 6] = [90, 100, 110, 125, 150, 175];

type Switcher = Rc<dyn Fn(Option<String>, &mut Window, &mut App)>;

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Appearance,
    Notifications,
    Plugins,
    Machines,
    About,
}

impl Page {
    const ALL: [Page; 5] = [Page::Appearance, Page::Notifications, Page::Plugins, Page::Machines, Page::About];

    fn title(self) -> &'static str {
        match self {
            Page::Appearance => t("set.appearance"),
            Page::Notifications => t("set.notif"),
            Page::Plugins => t("plug.title"),
            Page::Machines => t("set.connections"),
            Page::About => t("set.about"),
        }
    }
}

pub struct Settings {
    page: Page,
    appearance: Entity<AppearancePage>,
    store: Arc<Store>,
    connections: Vec<Connection>,
    current: String,
    server: Entity<Server>,
    screens: Entity<crate::plugin_screens::Screens>,
    switch: Switcher,
}

impl Settings {
    pub fn new(
        store: Arc<Store>,
        current: String,
        server: Entity<Server>,
        screens: Entity<crate::plugin_screens::Screens>,
        switch: impl Fn(Option<String>, &mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let appearance = cx.new(|cx| AppearancePage::new(server.clone(), window, cx));
        let (page, connections) = (Page::Appearance, store.list());
        Self { page, appearance, connections, store, current, server, screens, switch: Rc::new(switch) }
    }

    fn ask_remove(&self, connection: &Connection, window: &mut Window, cx: &mut Context<Self>) {
        let (this, id) = (cx.entity().downgrade(), connection.id.clone());
        let text = if has_own_login(connection) { t("set.remove_login") } else { t("set.remove_text") };
        let title = ta("set.remove_title", &connection.label);
        dialogs::confirm(title, text, t("set.remove_machine"), true, window, cx, move |window, cx| {
            let _ = this.update(cx, |this, cx| this.remove(&id, window, cx));
        });
    }

    fn remove(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        // Not the copy from when this view opened: the sign-in may have been renewed.
        let newest = self.store.list().into_iter().find(|c| c.id == id);
        if let Err(error) = self.store.remove(id) {
            window.push_notification(Notification::error(error.to_string()), cx);
            return;
        }
        if let Some(Connection { endpoint, credential, .. }) = newest.filter(has_own_login) {
            let rt = Env::get(cx).rt.clone();
            // Nobody waits for a server that may be gone.
            cx.background_spawn(async move { auth::sign_out(&rt, &endpoint, &credential).await }).detach();
        }
        Env::edit(cx, |prefs| prefs.forget(id));
        self.connections.retain(|c| c.id != id);
        if id == self.current {
            (self.switch.clone())(None, window, cx);
        }
        cx.notify();
    }
}

/// A login that can end on the server without signing out another app.
fn has_own_login(connection: &Connection) -> bool {
    matches!(connection.credential, Credential::Bearer { .. }) && !connection.shared
}

/// A row of choices with one filled.
pub fn choices<T: Copy + PartialEq + 'static>(
    id: &'static str,
    options: Vec<(T, SharedString)>,
    current: T,
    tk: &Tokens,
    pick: fn(T, &mut Window, &mut App),
) -> Div {
    let tk = *tk;
    let options = options.into_iter().enumerate().map(move |(ix, (value, label))| {
        let on = value == current;
        div()
            .id((id, ix))
            .tab_index(0)
            .focus_visible(|d| d.bg(tk.fill_strong))
            .px_2p5()
            .h(rems(1.625))
            .flex()
            .items_center()
            .rounded(px(5.))
            .cursor_pointer()
            .text_size(rems(0.78))
            .text_color(if on { tk.text } else { tk.text_soft2 })
            .when(on, |d| d.bg(tk.fill_strong).font_weight(FontWeight::SEMIBOLD))
            .child(label)
            .on_click(move |_, window, cx| {
                pick(value, window, cx);
                window.refresh();
            })
    });
    h_flex().flex_wrap().gap_0p5().p_0p5().rounded(px(7.)).bg(tk.fill).children(options)
}

pub fn row(label: &'static str, control: impl IntoElement) -> Div {
    let label = div().flex_none().max_w_full().child(label);
    let row = h_flex().flex_wrap().min_h(px(38.)).py_1().justify_between().gap_x_4().gap_y_1();
    row.text_size(rems(0.8438)).child(label).child(control)
}

pub fn toggle(id: &'static str, on: bool, set: fn(&mut Prefs, bool)) -> Switch {
    Switch::new(id).small().checked(on).on_change(move |on: &bool, window, cx| {
        Env::edit(cx, |prefs| set(prefs, *on));
        window.refresh();
    })
}

/// The list of pages is beside the page, or above it in a narrow window or with large text.
fn is_narrow(window: &Window) -> bool {
    width(window) < f32::from(window.rem_size()) * 36.
}

/// Of the dialog, without its padding.
fn width(window: &Window) -> f32 {
    (f32::from(window.viewport_size().width) - 64.).min(WIDTH - 32.)
}

/// The width of a page.
pub fn room(window: &Window) -> f32 {
    let list = if is_narrow(window) { 0. } else { f32::from(window.rem_size()) * LIST };
    width(window) - list
}

const WIDTH: f32 = 780.;
/// Width of the list of pages, with the gap after it.
const LIST: f32 = 11.;

/// Opens the settings in a dialog.
pub fn open(settings: Entity<Settings>, window: &mut Window, cx: &mut App) {
    window.open_dialog(cx, move |dialog, _, _| {
        // Enter belongs to the fields. It must not close the dialog.
        dialog.title(ui::heading(t("set.title"))).w(px(WIDTH)).on_ok(|_, _, _| false).child(settings.clone())
    });
}

pub fn set_text_size(percent: u32, cx: &mut App) {
    Env::edit(cx, |prefs| prefs.text_size = percent);
    theme::paint(cx);
}

/// One step larger or smaller.
pub fn step_text_size(up: bool, cx: &mut App) {
    let now = Env::get(cx).prefs.text_size;
    let next = if up { SIZES.into_iter().find(|s| *s > now) } else { SIZES.into_iter().rev().find(|s| *s < now) };
    if let Some(next) = next {
        set_text_size(next, cx);
    }
}

impl Settings {
    fn render_pages(&self, narrow: bool, tk: &Tokens, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let pages = Page::ALL.into_iter().enumerate().map(|(ix, page)| {
            let on = page == self.page;
            div()
                .id(("page", ix))
                .tab_index(0)
                .focus_visible(|d| d.bg(tk.fill_strong))
                .px_2p5()
                .py_1p5()
                .rounded(px(6.))
                .cursor_pointer()
                .text_size(rems(0.8125))
                .text_color(if on { tk.text } else { tk.text_soft })
                .map(|d| {
                    if on { d.bg(tk.fill_strong).font_weight(FontWeight::MEDIUM) } else { d.hover(|d| d.bg(tk.hover)) }
                })
                .child(page.title())
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.page = page;
                    cx.notify();
                }))
        });
        div()
            .flex()
            .flex_none()
            .gap_0p5()
            .map(|d| if narrow { d.flex_wrap() } else { d.flex_col().w(rems(LIST - 1.)) })
            .children(pages)
    }

    fn render_notifications(&self, tk: &Tokens, cx: &mut Context<Self>) -> Div {
        let notify = Env::get(cx).prefs.notify.clone();
        let page = v_flex().gap_0p5();
        let page =
            page.child(row(t("set.notif_enable"), toggle("notify", notify.enabled, |p, on| p.notify.enabled = on)));
        if !notify.enabled {
            return page;
        }
        page.child(row(t("set.notif_approval"), toggle("n-approval", notify.approval, |p, on| p.notify.approval = on)))
            .child(row(t("set.notif_input"), toggle("n-input", notify.input, |p, on| p.notify.input = on)))
            .child(row(t("set.notif_done"), toggle("n-done", notify.done, |p, on| p.notify.done = on)))
            .child(row(t("set.notif_error"), toggle("n-error", notify.error, |p, on| p.notify.error = on)))
            .child(
                h_flex()
                    .flex_wrap()
                    .justify_between()
                    .gap_4()
                    .child(div().text_size(rems(0.75)).text_color(tk.text_faint).child(t("set.notif_hint")))
                    .child(framed_button("test-note", cx).label(t("set.notif_test")).on_click(|_, window, cx| {
                        struct Test;
                        let note = Notification::new().id::<Test>().title("Hermes Light");
                        let note = note.message(t("os.done")).system();
                        // Windows refuses it while the app still holds the last one, closed by the user.
                        window.remove_notification::<Test>(cx);
                        window.push_notification(note, cx);
                    })),
            )
    }

    fn render_plugins(&self, cx: &mut Context<Self>) -> Div {
        v_flex()
            .child(row(
                t("plug.title"),
                framed_button("plugins", cx).label(t("plug.see_own")).on_click(|_, window, cx| {
                    window.close_all_dialogs(cx);
                    // Later: the page behind the dialog has the keys again by then, and with them the action.
                    window.defer(cx, |window, cx| window.dispatch_action(Box::new(OpenPlugins), cx));
                }),
            ))
            .child(self.screens.clone())
    }

    fn render_machines(&self, tk: &Tokens, cx: &mut Context<Self>) -> Div {
        v_flex()
            .gap_0p5()
            .children(self.connections.clone().into_iter().enumerate().map(|(ix, connection)| {
                let current = connection.id == self.current;
                let open = connection.id.clone();
                h_flex()
                    .min_h(px(40.))
                    .gap_2()
                    .text_size(rems(0.8438))
                    .child(dot(if current { tk.ok } else { tk.text_faint }))
                    .child(
                        v_flex().flex_1().min_w_0().child(div().truncate().child(connection.label.clone())).child(
                            div()
                                .truncate()
                                .text_size(rems(0.7))
                                .text_color(tk.text_faint)
                                .child(connection.endpoint.host().to_owned()),
                        ),
                    )
                    .when(current, |d| {
                        d.child(div().text_size(rems(0.75)).text_color(tk.text_faint).child(t("set.current")))
                    })
                    .when(!current, |d| {
                        d.child(quiet_button(("switch", ix), cx).label(t("set.switch")).on_click(cx.listener(
                            move |this, _, window, cx| (this.switch.clone())(Some(open.clone()), window, cx),
                        )))
                    })
                    .child(
                        quiet_button(("remove", ix), cx)
                            .label(t("set.remove_machine"))
                            .on_click(cx.listener(move |this, _, window, cx| this.ask_remove(&connection, window, cx))),
                    )
            }))
            .child(
                h_flex().pt_1().child(
                    framed_button("add-machine", cx)
                        .label(t("set.add_machine"))
                        .on_click(cx.listener(|this, _, window, cx| (this.switch.clone())(None, window, cx))),
                ),
            )
    }

    fn render_about(&self, tk: &Tokens, cx: &mut Context<Self>) -> Div {
        let version = match &self.server.read(cx).state {
            ConnState::Online { version } => Some(ta("set.server_version", version)),
            _ => None,
        };
        v_flex()
            .gap_0p5()
            .child(row(
                "Hermes Light Native",
                div().text_color(tk.text_soft2).child(ta("set.version", env!("CARGO_PKG_VERSION"))),
            ))
            .children(version.map(|v| div().text_size(rems(0.78)).text_color(tk.text_soft2).child(v)))
            .child(div().py_1().text_size(rems(0.72)).text_color(tk.text_faint).child(t("set.licences")))
            .child(h_flex().child(framed_button("logs", cx).label(t("set.log")).on_click(|_, _, cx| {
                // Not `reveal_path` for the file: Explorer opens nothing when it does not exist.
                cx.open_with_system(&log_file::folder(&Env::get(cx).dir));
            })))
    }
}

impl Render for Settings {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tk = Tokens::get(cx);
        let narrow = is_narrow(window);
        let page = match self.page {
            Page::Appearance => self.appearance.clone().into_any_element(),
            Page::Notifications => self.render_notifications(&tk, cx).into_any_element(),
            Page::Plugins => self.render_plugins(cx).into_any_element(),
            Page::Machines => self.render_machines(&tk, cx).into_any_element(),
            Page::About => self.render_about(&tk, cx).into_any_element(),
        };
        // The same height for every page, as far as the window has it.
        let height = rems(36.).to_pixels(window.rem_size()).min(window.viewport_size().height - px(140.));
        div()
            .flex()
            .gap_4()
            .h(height)
            .when(narrow, |d| d.flex_col().gap_2())
            .text_color(tk.text)
            .child(self.render_pages(narrow, &tk, cx))
            .child(
                div()
                    .id(("settings", self.page as usize))
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .overflow_y_scroll()
                    .pr_2()
                    .child(page),
            )
    }
}
