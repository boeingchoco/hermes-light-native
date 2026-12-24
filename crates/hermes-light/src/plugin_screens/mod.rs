//! The workspace owns the workers and all callbacks. Dropping a row cancels
//! its receiver so the next owner cannot inherit an event or a late reply.
mod bridge;
mod policy;
mod surfaces;
pub(crate) use bridge::{Action, Kind};
mod draw;
mod install;
mod source;

use crate::{
    dialogs,
    i18n::{self, t, ta},
    prefs::Env,
    server::Server,
    theme::Tokens,
    ui::quiet_button,
};
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::{Sizable as _, h_flex, input::InputState, switch::Switch, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use hermes_client::ConnState;
use hermes_plugin_host::{Event, Frame, Node, Worker};
use serde_json::json;
use source::Item;
use std::{collections::HashMap, path::PathBuf, rc::Rc};
use tokio::sync::mpsc;

struct Row {
    generation: u64,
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
    page: Option<u32>,
    fields: HashMap<u32, (Entity<InputState>, Subscription)>,
}

impl Row {
    fn new(item: Item, duplicate: bool) -> Self {
        Self {
            item,
            calls: HashMap::new(),
            rate: policy::Rate::default(),
            listens: Vec::new(),
            generation: 0,
            duplicate,
            stopped: false,
            worker: None,
            task: None,
            root: None,
            missing: Vec::new(),
            page: None,
            fields: HashMap::new(),
        }
    }
    fn stop(&mut self) {
        self.stopped = true;
        self.calls.clear();
        self.listens.clear();
        self.worker = None;
        self.root = None;
        self.fields.clear();
    }
    fn send(&mut self, event: Event) {
        if let Some(worker) = &self.worker
            && worker.send(event).is_err_and(|e| e.kind() == std::io::ErrorKind::BrokenPipe)
        {
            self.stop()
        }
    }
    fn surfaces(&self) -> impl Iterator<Item = &Node> {
        self.root.iter().flat_map(|root| root.children.iter()).filter(|n| n.tag == "surface")
    }
}

pub struct Screens {
    next: u64,
    route: Option<surfaces::Open>,
    sheet: Option<surfaces::Open>,
    palette: Option<(Entity<InputState>, Subscription)>,
    rows: Vec<Row>,
    server: Entity<Server>,
    profile: String,
    gateway: &'static str,
    loading: Option<Task<()>>,
    failed: bool,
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

impl Screens {
    pub(crate) fn new(server: Entity<Server>, profile: String, cx: &mut Context<Self>) -> Self {
        let subs = vec![
            cx.observe(&server, |this, server, cx| {
                let next = gateway(server.read(cx));
                if this.gateway != next {
                    this.gateway = next;
                    for row in &mut this.rows {
                        row.send(Event::Gateway { value: next.into() })
                    }
                    cx.notify();
                }
            }),
            cx.observe_global::<i18n::Spoken>(|this, cx| {
                for row in &mut this.rows {
                    row.send(Event::Language { value: language().into() })
                }
                cx.notify();
            }),
        ];
        let mut this = Self {
            next: 0,
            route: None,
            sheet: None,
            palette: None,
            rows: Vec::new(),
            gateway: gateway(server.read(cx)),
            server,
            profile,
            loading: None,
            failed: false,
            _subscriptions: subs,
        };
        this.reload(cx);
        this
    }
    pub(crate) fn profile(&mut self, profile: String, cx: &mut Context<Self>) {
        self.profile = profile;
        self.reload(cx);
    }
    fn reload(&mut self, cx: &mut Context<Self>) {
        self.rows.clear();
        self.route = None;
        self.sheet = None;
        self.palette = None;
        self.failed = false;
        let app = Env::get(cx).dir.clone();
        let scan = Env::get(cx).rt.spawn_blocking(move || {
            let home = std::env::var_os("HERMES_HOME")
                .filter(|s| !s.is_empty())
                .map(PathBuf::from)
                .or_else(|| std::env::home_dir().map(|path| path.join(".hermes")));
            source::discover(&app, home.as_deref())
        });
        self.loading = Some(cx.spawn(async move |this, cx| {
            let items = scan.await.unwrap_or_default();
            let _ = this.update(cx, |this, cx| {
                let mut names = std::collections::HashSet::new();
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
        let row = &mut self.rows[i];
        let item = row.item.clone();
        if row.duplicate || !item.on {
            return;
        }
        self.next += 1;
        row.generation = self.next;
        row.stopped = false;
        row.missing.clear();
        let store = item.store(&self.server.read(cx).id, &self.profile);
        let profile = self.profile.clone();
        let gateway = self.gateway;
        let (tx, mut rx) = mpsc::channel(8);
        let launch = Env::get(cx).rt.spawn_blocking(move || {
            let config =
                json!({"id":item.name,"profile":profile,"gateway":gateway,"language":language(),"values":store.get()});
            let worker = Worker::launch(&std::env::current_exe().ok()?, item.source().ok()?, config, move |frame| {
                tx.try_send(frame).is_ok()
            })
            .ok()?;
            Some((worker, store))
        });
        row.task = Some(cx.spawn(async move |this, cx| {
            if let Ok(Some((worker, store))) = launch.await {
                if this.update(cx, |s, _| s.rows[i].worker = Some(worker)).is_err() {
                    return;
                }
                while let Some(mut frame) = rx.recv().await {
                    if let Some(values) = frame.storage.take()
                        && store.set(&values).is_err()
                    {
                        break;
                    }
                    if this.update(cx, |s, cx| s.receive(i, frame, cx)).is_err() {
                        return;
                    }
                }
            }
            let _ = this.update(cx, |s, cx| {
                s.rows[i].stop();
                cx.notify()
            });
        }));
        cx.notify();
    }
    fn receive(&mut self, i: usize, frame: Frame, cx: &mut Context<Self>) {
        let row = &mut self.rows[i];
        if row.stopped {
            return;
        }
        row.listens = frame.listens;
        if row.missing != frame.missing {
            row.missing = frame.missing;
            cx.notify()
        }
        if let Some(root) = frame.tree {
            row.fields.retain(|id, _| draw::contains(&root, *id));
            row.root = Some(Rc::new(root));
            self.update_selection(i);
            cx.notify();
        }
        let mut click = frame.click;
        for call in frame.calls {
            self.handle(i, call, &mut click, cx)
        }
    }
    fn choose(&mut self, i: usize, on: bool, cx: &mut Context<Self>) {
        let row = &mut self.rows[i];
        if !on {
            row.stop();
            row.task = None;
        }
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
    fn card(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let tk = Tokens::get(cx);
        let row = &self.rows[i];
        let source = if row.item.owned { t("screen.local") } else { t("screen.desktop") };
        let actions = h_flex()
            .gap_2()
            .child(div().flex_1().truncate().child(row.item.name.clone()))
            .child(div().text_xs().text_color(tk.text_soft2).child(source))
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
        let mut card = v_flex().p_2().gap_2().border_1().border_color(tk.line).rounded_md().child(actions);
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
            return card.child(
                h_flex().gap_3().child(t("screen.stopped")).child(
                    quiet_button(("restart-screen", i), cx)
                        .label(t("screen.restart"))
                        .on_click(cx.listener(move |s, _, _, cx| s.start(i, cx))),
                ),
            );
        }
        if row.item.name == "radio" {
            card = card.child(t("screen.silent"))
        }
        if !row.missing.is_empty() {
            card =
                card.child(div().text_color(tk.text_soft2).text_xs().child(ta("screen.denied", row.missing.join(", "))))
        }
        let pages: Vec<_> = row.surfaces().filter(|n| draw::prop(n, "area") == "settings.plugins").collect();
        let active = pages.iter().find(|n| Some(n.id) == row.page).or_else(|| pages.first());
        if let Some(active) = active {
            let id = active.id;
            card = card.child(h_flex().gap_1().flex_wrap().children(pages.iter().map(|n| {
                let page = n.id;
                quiet_button(("screen-page", i * 100000 + page as usize), cx)
                    .label(draw::prop(n, "title").to_owned())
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
        let tk = Tokens::get(cx);
        v_flex()
            .gap_2()
            .text_size(rems(0.84))
            .child(
                h_flex().justify_between().text_color(tk.text_faint).child(t("screen.title")).child(
                    quiet_button("scan-screens", cx)
                        .label(t("screen.scan"))
                        .on_click(cx.listener(|s, _, _, cx| s.reload(cx))),
                ),
            )
            .when(self.failed, |d| d.child(div().text_color(tk.bad).child(t("screen.failed"))))
            .when(self.rows.is_empty(), |d| d.child(div().text_color(tk.text_soft2).child(t("screen.empty"))))
            .children((0..self.rows.len()).map(|i| self.card(i, window, cx)))
    }
}
