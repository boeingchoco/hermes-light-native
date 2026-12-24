//! The workspace owns the workers and all callbacks. Dropping a row cancels
//! its receiver so the next owner cannot inherit an event or a late reply.
mod bridge;
mod composer;
mod policy;
mod surfaces;
mod transcript;
pub(crate) use bridge::{Action, Kind};
mod draw;
mod fields;
mod icons;
mod install;
mod kept;
mod media;
mod popups;
mod shapes;
mod style;
mod text;
mod values;
mod view;
pub(crate) use icons::PluginIcons;
pub(crate) use view::{Front, Own};

use crate::{
    dialogs,
    i18n::{self, t, ta},
    prefs::Env,
    server::Server,
    theme::Tokens,
    ui::{quiet_button, visible_line, visible_text},
};
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::{Sizable as _, h_flex, input::InputState, switch::Switch, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use hermes_client::{
    ConnState,
    screen::local::{self, Item, Store},
    store::desktop_home,
};
use hermes_plugin_host::{Cause, Event, Frame, Node, Worker};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::mpsc;

struct Row {
    generation: u64,
    slot: Option<(String, String)>,
    calls: HashMap<u32, Task<()>>,
    rate: policy::Rate,
    listens: Vec<String>,
    item: Item,
    stopped: bool,
    duplicate: bool,
    worker: Option<Worker>,
    task: Option<Task<()>>,
    root: Option<Rc<Node>>,
    missing: Vec<String>,
    errors: Vec<String>,
    page: Option<u32>,
    kept: kept::Kept,
    /// The look of the window and the state of the chat that the plugin knows of.
    told: (Value, Value),
    /// Some news did not fit into its queue.
    behind: bool,
    pictures: media::Pictures,
    store: Option<Store>,
    /// Its last values did not get to the disk.
    unsaved: bool,
    /// When it last wanted a place on the screen that nobody asked for.
    refused: Option<Instant>,
}

impl Row {
    fn new(item: Item, duplicate: bool) -> Self {
        Self {
            item,
            calls: HashMap::new(),
            rate: policy::Rate::default(),
            listens: Vec::new(),
            generation: 0,
            slot: None,
            duplicate,
            stopped: false,
            worker: None,
            task: None,
            root: None,
            missing: Vec::new(),
            errors: Vec::new(),
            page: None,
            kept: Default::default(),
            told: Default::default(),
            behind: false,
            pictures: Default::default(),
            store: None,
            unsaved: false,
            refused: None,
        }
    }
    fn stop(&mut self) {
        self.stopped = true;
        self.calls.clear();
        self.slot = None;
        self.listens.clear();
        self.worker = None;
        self.root = None;
        self.kept = Default::default();
    }
    fn send(&mut self, event: Event) {
        self.offer(event);
    }
    /// Whether the plugin will get the event. It does not when too much is waiting already, or when it is too large.
    fn offer(&mut self, event: Event) -> bool {
        let Some(worker) = &self.worker else { return false };
        let sent = worker.send(event);
        if sent.as_ref().is_err_and(|e| e.kind() == std::io::ErrorKind::BrokenPipe) {
            self.stop()
        }
        sent.is_ok()
    }
    fn surfaces(&self) -> impl Iterator<Item = &Node> {
        self.root.iter().flat_map(|root| root.children.iter()).filter(|n| n.tag == "surface")
    }
}

/// The user has opened a page of a plugin.
pub(crate) struct Opened;
impl EventEmitter<Opened> for Screens {}

/// How often the values of plugins are written at most.
const SAVE: Duration = Duration::from_millis(500);

pub struct Screens {
    next: u64,
    route: Option<policy::Open>,
    sheet: Option<policy::Open>,
    palette: Option<(Entity<InputState>, Subscription)>,
    rows: Vec<Row>,
    server: Entity<Server>,
    profile: String,
    front: Front,
    /// Sheets and popups of plugins wait while it is there.
    own: Option<Own>,
    /// The newest look of the window, which a plugin is launched with.
    seen: Value,
    loading: Option<Task<()>>,
    failed: bool,
    unsaved: Arc<values::Unsaved>,
    saving: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}
fn language() -> &'static str {
    if i18n::korean() { "ko" } else { "en" }
}
fn gateway(server: &Server) -> &'static str {
    match server.state {
        ConnState::Online { .. } => "open",
        ConnState::Connecting { .. } => "connecting",
        ConnState::Offline { .. } => "closed",
        _ => "error",
    }
}

/// A busy window holds back the next turn of a plugin. Frames are neither lost nor piled up.
fn hand_over(to: mpsc::Sender<Frame>) -> impl FnMut(Frame) -> bool {
    move |frame| to.blocking_send(frame).is_ok()
}

/// The themes that a plugin brings. They are kept with the settings, so none of their texts may be long.
fn themes(root: &Node) -> Vec<crate::theme::Theme> {
    let all = root.children.iter().filter_map(|n| n.props.get("theme")).take(32);
    let all = all.filter_map(|data| serde_json::from_value::<crate::theme::Theme>(data.clone()).ok());
    let fits = |theme: &crate::theme::Theme| {
        !theme.name.is_empty() && theme.name.len() <= 96 && theme.label.len() <= 128 && !theme.is_skin()
    };
    let mut all: Vec<_> = all.filter(fits).collect();
    for theme in &mut all {
        if let Some((end, _)) = theme.description.char_indices().nth(200) {
            theme.description = theme.description[..end].to_owned();
        }
    }
    all
}

impl Screens {
    pub(crate) fn new(server: Entity<Server>, profile: String, cx: &mut Context<Self>) -> Self {
        let subs = vec![
            cx.on_release(|s, cx| {
                s.clear(cx);
                s.unsaved.write();
            }),
            cx.on_app_quit(|s, _| {
                s.unsaved.write();
                std::future::ready(())
            }),
            // The next frame of the window tells the plugins, see `sync`.
            cx.observe(&server, |_, _, cx| cx.notify()),
            cx.observe_global::<i18n::Spoken>(|_, cx| cx.notify()),
        ];
        let mut this = Self {
            next: 0,
            route: None,
            sheet: None,
            palette: None,
            rows: Vec::new(),
            front: Front::default(),
            own: None,
            seen: Default::default(),
            server,
            profile,
            loading: None,
            failed: false,
            unsaved: Default::default(),
            saving: None,
            _subscriptions: subs,
        };
        this.reload(cx);
        this
    }
    pub(crate) fn profile(&mut self, profile: String, cx: &mut Context<Self>) {
        self.profile = profile;
        self.reload(cx);
    }
    fn clear(&mut self, cx: &mut App) {
        for mut row in self.rows.drain(..) {
            row.pictures.clear(cx);
            if !row.duplicate {
                crate::theme::contribute(&row.item.name, vec![], cx)
            }
        }
    }
    /// The plugin has ended. Nothing of it stays on the screen.
    fn halt(&mut self, i: usize, cx: &mut Context<Self>) {
        let row = &mut self.rows[i];
        row.stop();
        row.pictures.clear(cx);
        crate::theme::contribute(&row.item.name, vec![], cx);
        self.route.take_if(|open| open.row == i);
        self.sheet.take_if(|open| open.row == i);
        cx.notify()
    }
    pub(crate) fn reload(&mut self, cx: &mut Context<Self>) {
        self.clear(cx);
        self.route = None;
        self.sheet = None;
        self.palette = None;
        self.failed = false;
        let app = Env::get(cx).dir.clone();
        let scan = Env::get(cx).rt.spawn_blocking(move || local::discover(&app, desktop_home().as_deref()));
        self.loading = Some(cx.spawn(async move |this, cx| {
            let items = scan.await.unwrap_or_default();
            let _ = this.update(cx, |this, cx| {
                let mut names = std::collections::HashSet::new();
                let previous: Vec<_> = Env::get(cx).prefs.themes.contributed.keys().cloned().collect();
                for name in previous {
                    if !items.iter().any(|item| item.on && item.name == name) {
                        crate::theme::contribute(&name, vec![], cx)
                    }
                }
                for item in items {
                    let duplicate = !names.insert(item.name.clone());
                    let run = item.on && !duplicate;
                    this.rows.push(Row::new(item, duplicate));
                    if run {
                        this.start(this.rows.len() - 1, cx)
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn start(&mut self, i: usize, cx: &mut Context<Self>) {
        let item = self.rows[i].item.clone();
        if self.rows[i].duplicate || !item.on {
            return;
        }
        let (view, state) = (self.seen.clone(), self.facts(cx));
        let row = &mut self.rows[i];
        self.next += 1;
        row.generation = self.next;
        row.stopped = false;
        row.missing.clear();
        row.errors.clear();
        row.told = (view.clone(), state.clone());
        let store = item.store(&self.server.read(cx).id, &self.profile);
        row.store = Some(store.clone());
        row.unsaved = false;
        let values = self.unsaved.newest(&store);
        let (tx, mut rx) = mpsc::channel(1);
        let owner = tx.clone();
        let launch = Env::get(cx).rt.spawn_blocking(move || {
            let values = values.unwrap_or_else(|| store.get());
            let config = json!({"id":item.name,"values":values,"view":view,"state":state});
            Worker::launch_from(
                &std::env::current_exe().ok()?,
                // It may have waited for a place while another scan took over.
                || if owner.is_closed() { Err(std::io::ErrorKind::Interrupted.into()) } else { item.source() },
                config,
                hand_over(tx),
            )
            .ok()
        });
        row.task = Some(cx.spawn(async move |this, cx| {
            if let Ok(Some(worker)) = launch.await {
                let shown = this.update(cx, |s, cx| {
                    s.rows[i].worker = Some(worker);
                    cx.notify()
                });
                if shown.is_err() {
                    return;
                }
                while let Some(frame) = rx.recv().await {
                    if this.update(cx, |s, cx| s.receive(i, frame, cx)).is_err() {
                        return;
                    }
                }
            }
            let _ = this.update(cx, |s, cx| s.halt(i, cx));
        }));
        cx.notify();
    }
    /// Writes away from the window's thread, and only the newest values of a plugin that stores all the time.
    fn save(&mut self, cx: &mut Context<Self>) {
        if self.saving.is_some() {
            return;
        }
        let (rt, unsaved) = (Env::get(cx).rt.clone(), self.unsaved.clone());
        self.saving = Some(cx.spawn(async move |this, cx| {
            loop {
                let unsaved = unsaved.clone();
                let results = rt.spawn_blocking(move || unsaved.write()).await.unwrap_or_default();
                let told = this.update(cx, |s, cx| {
                    for (store, saved) in results {
                        for row in s.rows.iter_mut().filter(|row| row.store.as_ref() == Some(&store)) {
                            row.unsaved = !saved;
                            cx.notify();
                        }
                    }
                });
                if told.is_err() {
                    return;
                }
                cx.background_executor().timer(SAVE).await;
                let more = this.update(cx, |s, _| {
                    let more = !s.unsaved.is_empty();
                    if !more {
                        s.saving = None;
                    }
                    more
                });
                if !more.unwrap_or(false) {
                    return;
                }
            }
        }));
    }
    fn receive(&mut self, i: usize, mut frame: Frame, cx: &mut Context<Self>) {
        let row = &mut self.rows[i];
        if row.stopped {
            return;
        }
        if let Some((store, values)) = row.store.clone().zip(frame.storage.take()) {
            self.unsaved.put(store, values);
            self.save(cx);
        }
        let row = &mut self.rows[i];
        row.listens = std::mem::take(&mut frame.listens);
        if row.missing != frame.missing || row.errors != frame.errors || !frame.defaults.is_empty() {
            row.missing = std::mem::take(&mut frame.missing);
            row.errors = std::mem::take(&mut frame.errors);
            row.kept.breaks = std::mem::take(&mut frame.defaults);
            cx.notify()
        }
        let drawn = frame.tree.is_some();
        if let Some(mut root) = frame.tree.take() {
            media::trim(&mut root, &mut 200);
            let (alive, refused) = row.kept.take(&root, &mut frame, self.own.is_none());
            row.pictures.trim(&alive, cx);
            crate::theme::contribute(&row.item.name, themes(&root), cx);
            row.root = Some(Rc::new(root));
            for id in refused {
                row.send(Event::Leave { id });
            }
            cx.notify();
        }
        let asked = frame.cause == Cause::Choice;
        if drawn || asked {
            self.update_selection(i, asked, cx);
        }
        let mut click = frame.click;
        for call in frame.calls {
            self.handle(i, call, &mut click, cx)
        }
        if self.rows[i].behind {
            // There is room again. The next frame of the window tells what is missing.
            cx.notify()
        }
    }
    fn choose(&mut self, i: usize, on: bool, cx: &mut Context<Self>) {
        if !on {
            self.halt(i, cx);
            self.rows[i].task = None;
        }
        let row = &mut self.rows[i];
        if row.item.choose(on).is_err() {
            self.failed = true;
            cx.notify();
            return;
        }
        row.item.on = on;
        row.item.changed = false;
        if on {
            self.start(i, cx)
        }
        cx.notify()
    }
    fn consent(&self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.entity().downgrade();
        let item = self.rows[i].item.clone();
        dialogs::confirm(
            ta("screen.allow", &item.name),
            ta("screen.trust", &item.digest),
            t("screen.enable"),
            false,
            window,
            cx,
            move |_, cx| {
                let _ = this.update(cx, |s, cx| {
                    if s.rows.get(i).is_some_and(|r| {
                        r.item.digest == item.digest && r.item.name == item.name && r.item.owned == item.owned
                    }) {
                        s.choose(i, true, cx)
                    }
                });
            },
        )
    }
    fn remove(&self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.entity().downgrade();
        let item = self.rows[i].item.clone();
        dialogs::confirm(
            ta("screen.remove_title", &item.name),
            t("screen.remove_note"),
            t("screen.remove"),
            true,
            window,
            cx,
            move |_, cx| {
                let _ = this.update(cx, |s, cx| {
                    if item.remove().is_ok() {
                        s.reload(cx)
                    } else {
                        s.failed = true;
                        cx.notify()
                    }
                });
            },
        )
    }
    pub(crate) fn has(&self, entry: &str) -> bool {
        self.rows.iter().any(|r| r.item.owned && r.item.is_called(entry))
    }
    pub(crate) fn cards(&self, show: impl Fn(&Item) -> bool, cx: &Context<Self>) -> Vec<AnyElement> {
        let mut cards: Vec<_> = self
            .rows
            .iter()
            .enumerate()
            .filter(|(_, row)| show(&row.item))
            .map(|(i, _)| self.card(i, cx).into_any_element())
            .collect();
        if self.failed {
            cards.push(div().text_color(Tokens::get(cx).bad).child(t("screen.failed")).into_any_element())
        }
        cards
    }
    fn card(&self, i: usize, cx: &Context<Self>) -> Div {
        let tk = Tokens::get(cx);
        let row = &self.rows[i];
        let source = if row.item.owned { t("screen.local") } else { t("screen.desktop") };
        // Like the rows of the agent's plugins on the same page.
        let name = h_flex()
            .flex_1()
            .min_w(px(130.))
            .flex_wrap()
            .gap_2()
            .text_size(rems(0.875))
            .child(div().min_w_0().truncate().font_weight(FontWeight::MEDIUM).child(row.item.name.clone()))
            .child(crate::plugins::badge(source, tk.text_soft2, &tk));
        let actions = h_flex()
            .gap_2()
            .child(name)
            .when(row.item.owned, |d| {
                d.child(
                    quiet_button(("remove-screen", i), cx)
                        .label(t("screen.remove"))
                        .on_click(cx.listener(move |s, _, w, cx| s.remove(i, w, cx))),
                )
            })
            .when(!row.duplicate, |d| {
                d.child(Switch::new(("enable-screen", i)).small().checked(row.item.on).on_change(cx.listener(
                    move |s, on: &bool, w, cx| if *on { s.consent(i, w, cx) } else { s.choose(i, false, cx) },
                )))
            });
        let mut card = v_flex().p_3().gap_1p5().rounded(px(8.)).border_1().border_color(tk.line).bg(tk.card);
        card = card.text_size(rems(0.8125)).child(actions);
        if row.duplicate {
            return card.child(t("screen.duplicate"));
        }
        if row.item.changed {
            return card.child(t("screen.changed"));
        }
        if !row.item.on {
            return card;
        }
        if row.stopped {
            // The last frame of a plugin that ended says why.
            let why = row.errors.last().map(|why| visible_text(why)).unwrap_or_default();
            let why = div().text_xs().text_color(tk.text_soft2).child(why);
            return card
                .child(
                    h_flex().flex_wrap().gap_3().child(t("screen.stopped")).child(
                        quiet_button(("restart-screen", i), cx)
                            .label(t("screen.restart"))
                            .on_click(cx.listener(move |s, _, _, cx| s.start(i, cx))),
                    ),
                )
                .child(why);
        }
        if row.unsaved {
            card = card.child(div().text_color(tk.warn).text_xs().child(t("screen.unsaved")))
        }
        for remark in popups::remarks(row) {
            card = card.child(div().text_color(tk.text_soft2).text_xs().child(remark))
        }
        card
    }
    fn settings(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let row = &self.rows[i];
        let mut card =
            v_flex().gap_2().py_3().child(div().font_weight(FontWeight::SEMIBOLD).child(row.item.name.clone()));
        let pages: Vec<_> = row.surfaces().filter(|n| draw::prop(n, "area") == "settings.plugins").collect();
        let active = pages.iter().find(|n| Some(n.id) == row.page).or_else(|| pages.first());
        if let Some(active) = active {
            let id = active.id;
            card = card.child(h_flex().gap_1().flex_wrap().children(pages.iter().map(|n| {
                let page = n.id;
                quiet_button(("screen-page", i * 100000 + page as usize), cx)
                    .label(draw::title(n))
                    .when(page == id, |b| b.primary())
                    .on_click(cx.listener(move |s, _, _, cx| {
                        s.rows[i].page = Some(page);
                        cx.notify()
                    }))
            })));
            let root = row.root.clone().unwrap();
            if let Some(page) = root.children.iter().find(|n| n.id == id) {
                card = card.child(self.draw(i, page, window, cx))
            }
        }
        card
    }
}

impl Render for Screens {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pages: Vec<_> = self
            .rows
            .iter()
            .enumerate()
            .filter(|(_, row)| row.surfaces().any(|n| draw::prop(n, "area") == "settings.plugins"))
            .map(|(i, _)| i)
            .collect();
        v_flex().gap_2().text_size(rems(0.84)).children(pages.into_iter().map(|i| self.settings(i, window, cx)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    fn frame(value: serde_json::Value) -> Frame {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn a_theme_of_a_plugin_has_short_texts() {
        let own: Vec<Value> = serde_json::from_str(include_str!("../../../../assets/themes.json")).unwrap();
        let theme = |name: &str, about: String| {
            let theme = json!({"name": name, "label": name, "description": about, "colors": own[0]["colors"]});
            json!({"id": 2, "tag": "surface", "area": "themes", "theme": theme})
        };
        let all =
            json!([theme("a", "가".repeat(400_000)), theme("b", "short".into()), theme(&"c".repeat(97), "".into())]);
        let root: Node = serde_json::from_value(json!({"id": 1, "tag": "root", "children": all})).unwrap();
        let about: Vec<_> = themes(&root).into_iter().map(|theme| theme.description).collect();
        assert_eq!(about, ["가".repeat(200), "short".into()]);
    }

    #[test]
    fn a_window_that_stalls_gets_every_frame_afterwards() {
        let (tx, mut rx) = mpsc::channel(1);
        let worker = std::thread::spawn(move || {
            let mut deliver = hand_over(tx);
            (0..40).all(|n| deliver(frame(json!({"listens":[n.to_string()]}))))
        });
        std::thread::sleep(Duration::from_millis(200));
        for n in 0..40 {
            assert_eq!(rx.blocking_recv().unwrap().listens, [n.to_string()]);
        }
        assert!(worker.join().unwrap());
        assert!(rx.blocking_recv().is_none());
        // The plugin was switched off while the worker waited.
        let (tx, rx) = mpsc::channel(1);
        let mut deliver = hand_over(tx);
        assert!(deliver(frame(json!({}))));
        drop(rx);
        assert!(!deliver(frame(json!({}))));
    }
}
