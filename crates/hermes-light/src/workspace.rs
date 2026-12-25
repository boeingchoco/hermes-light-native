//! The signed-in window: sidebar, open chat, and the pump that feeds server events to both.

use crate::actions::*;
use crate::chat::{Chat, ChatEvent, Unsent};
use crate::i18n::{t, ta, tab};
use crate::plugin_screens::{Opened, Own, Screens};
use crate::plugins::{PluginPage, PluginStore};
use crate::prefs::{Env, Notify, Prefs};
use crate::server::Server;
use crate::settings::{self, Settings};
use crate::sidebar::{Sidebar, SidebarEvent, key_of, label_of, one_line};
use crate::theme::{self, Place, Tokens};
use crate::ui::{self, icon_button, quiet_button};
use futures::StreamExt as _;
use futures::channel::mpsc::UnboundedReceiver;
use gpui_kit::assets::IconName;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{Sizable as _, TitleBar, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use hermes_client::api::Profile;
use hermes_client::auth::Credential;
use hermes_client::client::{Client, ClientEvent, ConnState};
use hermes_client::model::*;
use hermes_client::store::{Connection, Store};
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Chats kept in memory, beside those that run or hold something unsent.
const KEEP_CHATS: usize = 6;
/// Notes that Windows keeps in its notification centre for this app.
const KEEP_NOTES: usize = 40;
/// Old prompts are repeated right after the socket opens.
const QUIET: Duration = Duration::from_secs(4);

pub enum WorkspaceEvent {
    /// The server wants a new sign-in.
    SignIn,
    /// Go to another saved connection, or to the connect screen.
    Switch(Option<String>),
}

pub struct Workspace {
    screens: Entity<Screens>,
    server: Entity<Server>,
    sidebar: Entity<Sidebar>,
    chats: Vec<Entity<Chat>>,
    /// What this view hears of its `chats`.
    heard: HashMap<EntityId, Subscription>,
    active: Entity<Chat>,
    plugins: Entity<PluginStore>,
    /// Covers the active chat while it is open.
    page: Option<Entity<PluginPage>>,
    /// A page of a plugin covers the active chat.
    covered: bool,
    connection: Connection,
    store: Arc<Store>,
    quiet_until: Instant,
    /// Kind and chat of recent notifications, against doubles.
    notified: HashMap<(Kind, SessionKey), Instant>,
    notes: VecDeque<SharedString>,
    ready: bool,
    /// The title that Windows shows.
    window_title: String,
    focus: FocusHandle,
    _pump: Task<()>,
    _subscriptions: Vec<Subscription>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Kind {
    Approval,
    Input,
    Done,
    Error,
}

impl EventEmitter<WorkspaceEvent> for Workspace {}

/// Later: this may be the click on one of them.
fn drop_notes<const N: usize>(ids: [Option<String>; N], window: &mut Window, cx: &mut App) {
    window.defer(cx, move |window, cx| {
        for id in ids.into_iter().flatten() {
            window.remove_notification1::<Unsent>(SharedString::from(id), cx);
        }
    });
}

impl Workspace {
    pub fn new(
        connection: Connection,
        unsent: Vec<Unsent>,
        store: Arc<Store>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let env = Env::get(cx);
        let rt = env.rt.clone();
        let place = last_place(&connection, &env.prefs);
        let profile = place.profile.clone();
        let last_chat = env.prefs.last_chat.get(&chat_slot(&connection.id, &profile)).cloned();
        theme::go(Some(place), cx);
        let renewed = {
            let (store, id) = (store.clone(), connection.id.clone());
            let newest = parking_lot::Mutex::new(connection.credential.clone());
            move |credential: &Credential| {
                let old = std::mem::replace(&mut *newest.lock(), credential.clone());
                if let Err(error) = store.renew(&id, &old, credential) {
                    log::warn!("could not save the refreshed sign-in yet: {error}");
                }
            }
        };
        let (client, events) = Client::connect(rt, connection.endpoint.clone(), connection.credential.clone(), renewed);
        let server = cx.new(|_| Server::new(client, connection.id.clone(), connection.label.clone()));
        let screens = cx.new(|cx| Screens::new(server.clone(), profile.clone(), cx));
        let sidebar = cx.new(|cx| Sidebar::new(server.clone(), screens.clone(), profile.clone(), window, cx));
        let plugins = cx.new(|_| PluginStore::new(server.clone(), profile.clone()));
        let key = last_chat.map(|id| SessionKey { profile: profile.clone(), id });
        let active = cx.new(|cx| Chat::new(screens.clone(), server.clone(), profile, key.clone(), false, window, cx));
        sidebar.update(cx, |sidebar, cx| sidebar.set_active(key, cx));
        let subscriptions = vec![
            cx.subscribe_in(&screens, window, Self::on_plugin),
            cx.subscribe_in(&screens, window, Self::on_plugin_page),
            cx.observe_in(&screens, window, Self::on_screens),
            cx.subscribe_in(&sidebar, window, Self::on_sidebar),
            cx.observe_in(&server, window, |this, _, window, cx| {
                this.leave_lost_profile(window, cx);
                cx.notify();
            }),
            cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active() {
                    this.server.read(cx).client.nudge();
                }
            }),
        ];
        active.update(cx, |chat, cx| {
            chat.set_visible(true, window, cx);
            chat.focus(window, cx);
        });
        let mut this = Self {
            screens,
            server,
            sidebar,
            heard: HashMap::from([(active.entity_id(), cx.subscribe_in(&active, window, Self::on_chat))]),
            chats: vec![active.clone()],
            active,
            plugins,
            page: None,
            covered: false,
            connection,
            store,
            quiet_until: Instant::now() + QUIET,
            notified: HashMap::new(),
            notes: VecDeque::new(),
            ready: false,
            window_title: String::new(),
            focus: cx.focus_handle(),
            _pump: Self::pump(events, window, cx),
            _subscriptions: subscriptions,
        };
        for unsent in unsent {
            this.give_unsent(unsent, window, cx);
        }
        for unsent in crate::chat::left_behind(&this.connection.id, cx) {
            if !this.chats.iter().any(|chat| Some(chat.read(cx).request()) == unsent.request()) {
                this.give_unsent(unsent, window, cx);
            }
        }
        // Later: the first window takes notes only once it is complete.
        cx.defer_in(window, Self::tell_unsent);
        this
    }

    /// Nobody would miss a message that is still unsent in a chat that is not on the screen.
    fn tell_unsent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let hidden = self.chats.iter().filter(|chat| **chat != self.active && chat.read(cx).has_unsent());
        let (mut new, mut made) = (Vec::new(), crate::chat::with_unsent(&self.connection.id, cx));
        for chat in hidden {
            match &chat.read(cx).key {
                Some(key) if made.contains(key) => {}
                Some(key) => made.push(key.clone()),
                None => new.push(chat.clone()),
            }
        }
        made.retain(|key| self.active.read(cx).key.as_ref() != Some(key));
        for key in made {
            self.note(key.id.clone(), t("thread.unsent_elsewhere"), window, cx, move |this, window, cx| {
                this.use_profile(key.profile.clone(), window, cx);
                this.open(key.clone(), false, window, cx);
            });
        }
        for chat in new {
            self.note_new(&chat, t("thread.unsent_elsewhere"), window, cx);
        }
    }

    /// Leads to a chat that is not on the server yet and in no list.
    fn note_new(&self, chat: &Entity<Chat>, text: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        let (id, profile) = (chat.read(cx).request().to_owned(), chat.read(cx).profile.clone());
        let chat = chat.downgrade();
        self.note(id, text, window, cx, move |this, window, cx| {
            this.use_profile(profile.clone(), window, cx);
            let Some(chat) = chat.upgrade() else {
                // It had to make room. The next empty chat has its words.
                let chat = this.blank(&profile, window, cx);
                return this.show(chat, window, cx);
            };
            match chat.read(cx).key.clone() {
                // It was made in the meantime, and this view of it may be closed already.
                Some(key) => this.open(key, false, window, cx),
                None => this.show(chat, window, cx),
            }
        });
    }

    fn note(
        &self,
        id: String,
        text: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
        open: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let this = cx.entity().downgrade();
        let note = Notification::warning(text);
        let note = note.id1::<Unsent>(SharedString::from(id)).autohide(false);
        let note = note.on_click(move |_, window, cx| {
            let _ = this.update(cx, |this, cx| open(this, window, cx));
        });
        window.push_notification(note, cx);
    }

    pub fn take_unsent(&mut self, cx: &mut Context<Self>) -> Vec<Unsent> {
        self.chats.iter().filter_map(|chat| chat.update(cx, |chat, cx| chat.take_unsent(cx))).collect()
    }

    /// Keeps what was typed in the last moment.
    pub fn save_drafts(&mut self, cx: &mut Context<Self>) {
        for chat in &self.chats {
            chat.update(cx, |chat, cx| chat.flush_draft(cx));
        }
    }

    /// Closing the window now would lose files.
    pub fn needs_window(&self, cx: &App) -> bool {
        self.chats.iter().any(|chat| chat.read(cx).needs_window(cx))
    }

    fn give_unsent(&mut self, unsent: Unsent, window: &mut Window, cx: &mut Context<Self>) {
        let same = |chat: &&Entity<Chat>| {
            let chat = chat.read(cx);
            chat.key == unsent.key && chat.profile == unsent.profile && !chat.is_stranded()
        };
        let chat = self.chats.iter().find(same).cloned().unwrap_or_else(|| {
            let chat = self.make_chat(unsent.profile.clone(), unsent.key.clone(), false, window, cx);
            self.chats.insert(0, chat.clone());
            chat
        });
        chat.update(cx, |chat, cx| chat.give_unsent(unsent, window, cx));
    }

    fn make_chat(
        &mut self,
        profile: String,
        key: Option<SessionKey>,
        read_only: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<Chat> {
        let server = self.server.clone();
        let chat = cx.new(|cx| Chat::new(self.screens.clone(), server, profile, key, read_only, window, cx));
        self.heard.insert(chat.entity_id(), cx.subscribe_in(&chat, window, Self::on_chat));
        chat
    }

    pub fn wake(&self, cx: &App) {
        self.server.read(cx).client.nudge();
    }

    // ---- events ----

    /// Hands over everything that arrived since the last frame at once.
    fn pump(events: UnboundedReceiver<ClientEvent>, window: &mut Window, cx: &mut Context<Self>) -> Task<()> {
        let mut batches = events.ready_chunks(1024);
        cx.spawn_in(window, async move |this, cx| {
            while let Some(batch) = batches.next().await {
                let Ok(active) = this.update_in(cx, |this, window, cx| {
                    this.on_batch(batch, window, cx);
                    window.is_window_active()
                }) else {
                    break;
                };
                let pause = if active { 12 } else { 40 };
                cx.background_executor().timer(Duration::from_millis(pause)).await;
            }
        })
    }

    fn on_batch(&mut self, batch: Vec<ClientEvent>, window: &mut Window, cx: &mut Context<Self>) {
        let mut pending: Vec<(SessionKey, Vec<Value>)> = Vec::new();
        for event in batch {
            match event {
                // An open chat gets a copy of what the server tells everybody.
                ClientEvent::Session { key, event } if event["type"] == "skin.changed" => {
                    theme::on_skin(&self.connection.id, &key.profile, &event["payload"], cx);
                }
                ClientEvent::Session { key, event } => match pending.iter_mut().find(|(k, _)| *k == key) {
                    Some((_, events)) => events.push(event),
                    None => pending.push((key, vec![event])),
                },
                ClientEvent::ServerRequest { id, method, params } => {
                    let session = params["session_id"].as_str().unwrap_or_default().to_owned();
                    let chat = self.chats.iter().find(|c| c.read(cx).key.as_ref().is_some_and(|k| k.id == session));
                    if let Some(key) = chat.and_then(|c| c.read(cx).key.clone()) {
                        let event = json!({ "id": id, "method": method, "params": params });
                        match pending.iter_mut().find(|(k, _)| *k == key) {
                            Some((_, events)) => events.push(event),
                            None => pending.push((key, vec![event])),
                        }
                    }
                }
                other => {
                    // Keep the order between a session's events and what resets it.
                    self.deliver(&mut pending, window, cx);
                    self.on_event(other, window, cx);
                }
            }
        }
        self.deliver(&mut pending, window, cx);
    }

    fn deliver(&mut self, pending: &mut Vec<(SessionKey, Vec<Value>)>, window: &mut Window, cx: &mut Context<Self>) {
        for (key, events) in pending.drain(..) {
            let Some(chat) = self.chat(&key, cx) else { continue };
            if chat == self.active {
                self.screens.update(cx, |s, _| {
                    for event in &events {
                        if let Some(kind) = event["type"].as_str() {
                            s.signal(kind)
                        }
                    }
                });
            }
            for event in &events {
                self.notify_for(&key, &chat, event, window, cx);
            }
            // The server marks a chat unread after each turn, also one that was watched to its end.
            let ended = events.iter().any(|e| e["type"] == "message.complete" && !e["payload"]["status"].is_null());
            if ended && self.is_seen(&chat, cx) && window.is_window_active() {
                self.mark_read(key, cx);
            }
            chat.update(cx, |chat, cx| chat.on_events(events, window, cx));
            self.sync_activity(&chat, cx);
        }
        if self.covered {
            // The chat itself is not drawn, but what it waits for is shown above the page.
            cx.notify();
        }
    }

    fn on_event(&mut self, event: ClientEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            ClientEvent::State(state) => self.on_state(state, window, cx),
            ClientEvent::SessionsChanged(payload) => {
                self.screens.update(cx, |s, _| s.signal("sessions.changed"));
                self.sidebar.update(cx, |sidebar, cx| sidebar.on_changed(&payload, cx));
            }
            // At once: the events of the new id come right behind.
            ClientEvent::Renamed { key, id } => {
                if let Some(chat) = self.chat(&key, cx) {
                    chat.update(cx, |chat, cx| chat.adopt(SessionKey { id, ..key }, cx));
                }
            }
            // The cursor was lost: read everything again.
            ClientEvent::Resync { key, .. } => {
                if let Some(chat) = self.chat(&key, cx) {
                    chat.update(cx, |chat, cx| chat.load(window, cx));
                }
            }
            ClientEvent::CredentialChanged(credential) => self.connection.credential = credential,
            ClientEvent::Ready(greeting) => {
                theme::on_ready(&self.connection.id, &greeting, cx);
                self.plugins.update(cx, |plugins, cx| plugins.greeted(&greeting, window, cx));
            }
            ClientEvent::Global(params) if params["type"] == "skin.changed" => {
                let profile = self.sidebar.read(cx).profile.clone();
                theme::on_skin(&self.connection.id, &profile, &params["payload"], cx);
            }
            ClientEvent::Global(params)
                if matches!(
                    params["type"].as_str(),
                    Some("skills.changed" | "commands.changed" | "model_catalog.changed")
                ) =>
            {
                self.screens.update(cx, |s, _| s.signal(params["type"].as_str().unwrap_or_default()));
                let profile = self.sidebar.read(cx).profile.clone();
                self.server.update(cx, |server, cx| server.load_profile(&profile, false, cx));
            }
            _ => {}
        }
    }

    fn on_state(&mut self, state: ConnState, window: &mut Window, cx: &mut Context<Self>) {
        let online = matches!(state, ConnState::Online { .. });
        let sign_in = matches!(state, ConnState::SignInRequired);
        self.server.update(cx, |server, cx| server.set_state(state, cx));
        self.plugins.update(cx, |plugins, cx| plugins.set_online(online, cx));
        if online {
            for chat in self.chats.clone() {
                chat.update(cx, |chat, cx| chat.online(window, cx));
            }
            self.quiet_until = Instant::now() + QUIET;
            let profile = self.sidebar.read(cx).profile.clone();
            self.sidebar.update(cx, |sidebar, cx| sidebar.reload(true, Duration::ZERO, cx));
            let first = !std::mem::replace(&mut self.ready, true);
            self.server.update(cx, |server, cx| {
                server.load_profiles(cx);
                if first {
                    server.load_profile(&profile, false, cx);
                }
            });
        }
        if sign_in {
            cx.emit(WorkspaceEvent::SignIn);
        }
        cx.notify();
    }

    // ---- chats ----

    fn chat(&self, key: &SessionKey, cx: &App) -> Option<Entity<Chat>> {
        self.chats.iter().find(|c| c.read(cx).key.as_ref() == Some(key)).cloned()
    }

    /// Whether this chat has the centre, maybe under a page of a plugin.
    fn is_open(&self, chat: &Entity<Chat>) -> bool {
        self.page.is_none() && *chat == self.active
    }

    /// Whether the user sees this chat.
    fn is_seen(&self, chat: &Entity<Chat>, cx: &App) -> bool {
        self.is_open(chat) && !self.screens.read(cx).covers()
    }

    fn sync_activity(&self, chat: &Entity<Chat>, cx: &mut Context<Self>) {
        let chat = chat.read(cx);
        let Some(key) = chat.key.clone() else { return };
        let activity = match (chat.transcript.prompts().is_empty(), chat.running()) {
            (false, _) => Activity::Waiting,
            (_, true) => Activity::Running,
            _ => Activity::Idle,
        };
        self.sidebar.update(cx, |sidebar, cx| sidebar.set_activity(&key, activity, cx));
    }

    fn show(&mut self, chat: Entity<Chat>, window: &mut Window, cx: &mut Context<Self>) {
        self.close_page(cx);
        self.screens.update(cx, |s, _| s.back());
        self.chats.retain(|c| *c != chat);
        self.chats.push(chat.clone());
        let before = std::mem::replace(&mut self.active, chat.clone());
        if before != chat {
            before.update(cx, |before, cx| before.set_visible(false, window, cx));
        }
        chat.update(cx, |chat, cx| chat.set_visible(true, window, cx));
        self.forget_old(window, cx);
        let key = chat.read(cx).key.clone();
        let request = chat.read(cx).request().to_owned();
        drop_notes([Some(request), key.as_ref().map(|key| key.id.clone())], window, cx);
        // The next start could not tell that the chat is read-only.
        if !self.is_read_only(&chat, cx) {
            self.remember(key.clone(), cx);
        }
        self.sidebar.update(cx, |sidebar, cx| sidebar.set_active(key.clone(), cx));
        if let Some(key) = key {
            self.mark_read(key, cx);
        }
        chat.update(cx, |chat, cx| chat.focus(window, cx));
        cx.notify();
    }

    /// `false` when it was not open.
    fn close_page(&mut self, cx: &mut Context<Self>) -> bool {
        let open = self.page.take().is_some();
        if open {
            self.plugins.update(cx, |plugins, cx| plugins.show(false, cx));
            self.sidebar.update(cx, |sidebar, _| sidebar.plugins = false);
        }
        open
    }

    /// The user has opened a page of a plugin, maybe from the page about plugins, which lies above it.
    fn on_plugin_page(&mut self, _: &Entity<Screens>, _: &Opened, window: &mut Window, cx: &mut Context<Self>) {
        if self.close_page(cx) {
            self.active.update(cx, |chat, cx| chat.set_visible(true, window, cx));
            let key = self.active.read(cx).key.clone();
            self.sidebar.update(cx, |sidebar, cx| sidebar.set_active(key, cx));
            cx.notify();
        }
    }

    fn on_screens(&mut self, screens: Entity<Screens>, window: &mut Window, cx: &mut Context<Self>) {
        let covered = screens.read(cx).covers();
        let back = std::mem::replace(&mut self.covered, covered) && !covered;
        // A turn may have ended below the page.
        if back
            && self.is_open(&self.active)
            && window.is_window_active()
            && let Some(key) = self.active.read(cx).key.clone()
        {
            self.mark_read(key, cx);
        }
        if back && self.page.is_none() && self.focus.is_focused(window) {
            self.active.update(cx, |chat, cx| chat.focus(window, cx));
        }
        cx.notify();
    }

    fn open_plugins(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.screens.update(cx, |s, _| s.back());
        let page = self.page.clone().unwrap_or_else(|| {
            let plugins = self.plugins.clone();
            cx.new(|cx| PluginPage::new(plugins, self.screens.clone(), window, cx))
        });
        page.update(cx, |page, cx| page.focus(window, cx));
        self.page = Some(page);
        self.active.update(cx, |chat, cx| chat.set_visible(false, window, cx));
        self.sidebar.update(cx, |sidebar, cx| {
            sidebar.plugins = true;
            sidebar.set_active(None, cx);
            cx.notify();
        });
        cx.notify();
    }

    /// Back to the chat behind the page about plugins or that of one of them.
    fn leave_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.page.is_some() || self.screens.read(cx).covers() {
            self.show(self.active.clone(), window, cx);
        }
    }

    /// Reading a chat clears its mark for every device.
    fn mark_read(&self, key: SessionKey, cx: &mut Context<Self>) {
        let client = self.server.read(cx).client.clone();
        cx.background_spawn(async move {
            let _ = client.set_unread(&key, false).await;
        })
        .detach();
    }

    fn forget_old(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        while self.chats.len() > KEEP_CHATS {
            let idle = |c: &&Entity<Chat>| **c != self.active && !c.read(cx).must_stay(cx);
            let Some(old) = self.chats.iter().find(idle).cloned() else { return };
            self.drop_chat(&old, window, cx);
        }
    }

    fn drop_chat(&mut self, chat: &Entity<Chat>, window: &mut Window, cx: &mut Context<Self>) {
        self.chats.retain(|c| c != chat);
        if let Some(key) = chat.read(cx).key.clone() {
            self.server.read(cx).client.close(&key);
        }
        chat.update(cx, |chat, cx| chat.release(window, cx));
        self.heard.remove(&chat.entity_id());
    }

    /// The user did not ask for the end of this chat: what was written for it goes on in a new one.
    fn move_words(&mut self, lost: &Entity<Chat>, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some((words, unsent)) = lost.update(cx, |chat, cx| chat.take_words(window, cx)) else { return false };
        let chat = self.blank(&unsent.profile, window, cx);
        if !self.chats.contains(&chat) {
            self.chats.insert(0, chat.clone());
        }
        chat.update(cx, |chat, cx| {
            if !words.trim().is_empty() {
                chat.composer.update(cx, |composer, cx| composer.restore(&words, Vec::new(), window, cx));
            }
            chat.give_unsent(unsent, window, cx);
        });
        if *lost == self.active {
            self.show(chat, window, cx);
            window.push_notification(Notification::warning(t("thread.moved")).autohide(false), cx);
        } else {
            self.note_new(&chat, t("thread.moved"), window, cx);
        }
        true
    }

    /// Closes a deleted chat, with all that was written for it.
    fn forget(&mut self, key: &SessionKey, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(chat) = self.chat(key, cx) {
            if chat == self.active {
                self.new_chat(window, cx);
            }
            self.drop_chat(&chat, window, cx);
        }
        crate::chat::forget(&self.connection.id, key, cx);
        drop_notes([Some(key.id.clone())], window, cx);
    }

    /// An empty chat, with what is still in its message box. A new one is in no list until it is shown.
    fn blank(&mut self, profile: &str, window: &mut Window, cx: &mut Context<Self>) -> Entity<Chat> {
        let blank = |chat: &&Entity<Chat>| chat.read(cx).profile == profile && chat.read(cx).is_blank();
        let found = self.chats.iter().find(blank).cloned();
        found.unwrap_or_else(|| self.make_chat(profile.to_owned(), None, false, window, cx))
    }

    /// Chats of Telegram and similar apps and of scheduled runs.
    fn is_read_only(&self, chat: &Entity<Chat>, cx: &App) -> bool {
        let chat = chat.read(cx);
        let row = chat.key.as_ref().and_then(|key| self.sidebar.read(cx).find(key));
        chat.read_only || row.is_some_and(|row| row.slice != Slice::Recent)
    }

    fn remember(&self, key: Option<SessionKey>, cx: &mut Context<Self>) {
        let profile = key.as_ref().map_or(&self.sidebar.read(cx).profile, |key| &key.profile);
        let slot = chat_slot(&self.connection.id, profile);
        if Env::get(cx).prefs.last_chat.get(&slot) != key.as_ref().map(|k| &k.id) {
            Env::edit(cx, |prefs| {
                match key {
                    Some(key) => prefs.last_chat.insert(slot, key.id),
                    None => prefs.last_chat.remove(&slot),
                };
            });
        }
    }

    pub fn open(&mut self, key: SessionKey, read_only: bool, window: &mut Window, cx: &mut Context<Self>) {
        let chat = match self.chat(&key, cx) {
            Some(chat) => chat,
            None => self.make_chat(key.profile.clone(), Some(key), read_only, window, cx),
        };
        self.show(chat, window, cx);
    }

    pub fn new_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let profile = self.sidebar.read(cx).profile.clone();
        let mine = |c: &&Entity<Chat>| c.read(cx).profile == profile;
        // A new chat that failed is in no list. This is the way back to it, but from there an empty one comes
        // next: with several of them there would never be one.
        let stranded = self.chats.iter().filter(mine).find(|c| c.read(cx).is_stranded());
        let chat = stranded.filter(|_| !self.active.read(cx).is_stranded()).cloned();
        let chat = chat.unwrap_or_else(|| self.blank(&profile, window, cx));
        self.show(chat, window, cx);
    }

    /// Two views of one chat would share its events. The one on the screen stays, with the unsent words of both.
    /// `false` when there is only one.
    fn join(&mut self, adopted: &Entity<Chat>, key: &SessionKey, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let same = |chat: &&Entity<Chat>| *chat != adopted && chat.read(cx).key.as_ref() == Some(key);
        let Some(other) = self.chats.iter().find(same).cloned() else { return false };
        let (stays, goes) = if *adopted == self.active { (adopted, &other) } else { (&other, adopted) };
        // Not `drop_chat`: that would also end the events of the view that stays.
        self.chats.retain(|chat| chat != goes);
        let (unsent, typed) = goes.update(cx, |chat, cx| {
            let unsent = chat.take_unsent(cx);
            chat.release(window, cx);
            (unsent, chat.words(cx))
        });
        stays.update(cx, |chat, cx| {
            if !typed.trim().is_empty() {
                chat.composer.update(cx, |composer, cx| composer.restore(&typed, Vec::new(), window, cx));
            }
            if let Some(unsent) = unsent {
                chat.give_unsent(unsent, window, cx);
            }
            // The other view wrote its own words to the same place.
            chat.keep(cx);
            chat.load(window, cx);
        });
        true
    }

    fn on_chat(&mut self, chat: &Entity<Chat>, event: &ChatEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            ChatEvent::Adopted { key, draft } => {
                if !self.join(chat, key, window, cx)
                    && let Some(draft) = draft
                {
                    let composer = chat.read(cx).composer.clone();
                    composer.update(cx, |composer, cx| composer.restore(draft, Vec::new(), window, cx));
                }
                if *chat == self.active && !self.is_read_only(chat, cx) {
                    self.remember(Some(key.clone()), cx);
                }
                if self.is_open(chat) {
                    self.sidebar.update(cx, |sidebar, cx| sidebar.set_active(Some(key.clone()), cx));
                }
                self.sidebar.update(cx, |sidebar, cx| sidebar.reload(true, Duration::from_millis(400), cx));
            }
            ChatEvent::Open(key) => {
                self.sidebar.update(cx, |sidebar, cx| sidebar.reload(true, Duration::ZERO, cx));
                // The user may have gone to another chat while the server worked.
                if self.is_open(chat) {
                    self.open(key.clone(), false, window, cx);
                }
            }
            ChatEvent::Lost => {
                let key = chat.read(cx).key.clone();
                if let Some(key) = key.filter(|_| self.move_words(chat, window, cx)) {
                    self.forget(&key, window, cx);
                }
            }
            ChatEvent::New => self.new_chat(window, cx),
            ChatEvent::Header => {
                self.sync_activity(chat, cx);
                cx.notify();
            }
        }
    }

    fn on_sidebar(&mut self, _: &Entity<Sidebar>, event: &SidebarEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            SidebarEvent::Open(row) => self.open(key_of(row), row.slice != Slice::Recent, window, cx),
            SidebarEvent::New => self.new_chat(window, cx),
            SidebarEvent::Gone(key) => self.forget(key, window, cx),
            SidebarEvent::Lost(key) => {
                let moved = self.chat(key, cx).is_some_and(|chat| self.move_words(&chat, window, cx));
                // Without a view the next start tells about them.
                if moved || !crate::chat::with_unsent(&self.connection.id, cx).contains(key) {
                    self.forget(key, window, cx);
                }
            }
            // Its unsent words stay until the chat has to make room, in case it comes back.
            SidebarEvent::Archived(key) => {
                if self.chat(key, cx).is_some_and(|chat| chat == self.active) {
                    self.new_chat(window, cx);
                }
            }
            SidebarEvent::Profile(profile) => self.switch_profile(profile.clone(), window, cx),
            SidebarEvent::Plugins => self.open_plugins(window, cx),
            SidebarEvent::Settings => self.open_settings(window, cx),
        }
    }

    fn switch_profile(&mut self, profile: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.use_profile(profile, window, cx) {
            let on_page = self.page.is_some();
            self.new_chat(window, cx);
            // The page goes on with the plugins of the other agent.
            if on_page {
                self.open_plugins(window, cx);
            }
        }
    }

    /// `false` when it is in use already.
    fn use_profile(&mut self, profile: String, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.sidebar.read(cx).profile == profile {
            return false;
        }
        let id = self.connection.id.clone();
        let picked = profile.clone();
        Env::edit(cx, |prefs| {
            prefs.last_profile.insert(id, picked);
        });
        theme::go(Some(Place { connection: self.connection.id.clone(), profile: profile.clone() }), cx);
        self.server.update(cx, |server, cx| server.load_profile(&profile, false, cx));
        self.plugins.update(cx, |plugins, cx| plugins.set_profile(profile.clone(), cx));
        self.screens.update(cx, |screens, cx| screens.profile(profile.clone(), cx));
        self.sidebar.update(cx, |sidebar, cx| sidebar.set_profile(profile, window, cx));
        true
    }

    /// The agent in use can be deleted on the server. With one agent left there is no menu to pick another.
    fn leave_lost_profile(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(profile) = home(&self.server.read(cx).profiles, &self.sidebar.read(cx).profile) {
            self.switch_profile(profile, window, cx);
        }
    }

    fn on_plugin(
        &mut self,
        screens: &Entity<Screens>,
        action: &crate::plugin_screens::Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::plugin_screens::Kind;
        let (i, generation, id) = (action.row, action.generation, action.id);
        if !screens.read(cx).alive(i, generation) {
            return;
        }
        match &action.kind {
            Kind::Composer(request) => {
                let dialog = window.has_active_dialog(cx);
                let chat = self.active.read(cx);
                let key = chat.key.clone();
                let composer = chat.composer.clone();
                let allowed = self.page.is_none()
                    && !dialog
                    && !chat.read_only
                    && request.matches(key.as_ref().map(|k| k.id.as_str()))
                    && !composer.read(cx).input.read(cx).is_composing();
                if !allowed {
                    screens.update(cx, |s, _| s.respond(i, generation, id, Some(json!(false))));
                } else if let Some(text) = request.submit() {
                    let text = text.to_owned();
                    let workspace = cx.entity().downgrade();
                    let chat = self.active.downgrade();
                    let screens = screens.downgrade();
                    crate::dialogs::plugin_question(
                        ta("screen.submit", &action.name),
                        text.clone(),
                        Some(tab("screen.length", text.chars().count(), text.split('\n').count())),
                        t("composer.send"),
                        window,
                        cx,
                        move |yes, window, cx| {
                            let Some(screens) = screens.upgrade() else { return };
                            let send = yes
                                && screens.read(cx).alive(i, generation)
                                && workspace.upgrade().is_some_and(|ws| {
                                    let ws = ws.read(cx);
                                    ws.page.is_none() && ws.active.downgrade() == chat && ws.active.read(cx).key == key
                                })
                                && chat
                                    .update(cx, |chat, cx| chat.send_plugin(text.clone(), window, cx))
                                    .unwrap_or(false);
                            screens.update(cx, |s, _| s.respond(i, generation, id, Some(json!(send))));
                        },
                    );
                } else {
                    let applied = composer.update(cx, |c, cx| {
                        if let Some(text) = request.edit(&c.text(cx)) {
                            if text.len() > 65536 {
                                return false;
                            }
                            c.set_text(&text, window, cx);
                        }
                        c.focus(window, cx);
                        true
                    });
                    screens.update(cx, |s, _| s.respond(i, generation, id, Some(json!(applied))));
                }
            }
            Kind::Hidden => {
                window.push_notification(Notification::warning(ta("screen.hidden_text", &action.name)), cx);
            }
            Kind::Open(chat) => {
                let key = SessionKey { profile: self.sidebar.read(cx).profile.clone(), id: chat.clone() };
                let client = self.server.read(cx).client.clone();
                let screens = screens.downgrade();
                let known = self.sidebar.read(cx).find(&key).cloned();
                cx.spawn_in(window, async move |this, cx| {
                    // Only a chat that the list would show, and as it would open from there.
                    let row = match known {
                        Some(row) => Some(row),
                        None => client.session_row(&key).await.ok().flatten(),
                    };
                    let found = row.is_some();
                    let _ = this.update_in(cx, |this, window, cx| {
                        if let Some(row) = row
                            && screens.upgrade().is_some_and(|s| s.read(cx).alive(i, generation))
                            && this.sidebar.read(cx).profile == key.profile
                        {
                            this.open(key, row.slice != Slice::Recent, window, cx);
                        }
                        let _ = screens.update(cx, |s, _| s.respond(i, generation, id, Some(json!(found))));
                    });
                })
                .detach();
            }
            Kind::New => {
                self.new_chat(window, cx);
                screens.update(cx, |s, _| s.respond(i, generation, id, Some(json!(true))));
            }
            Kind::Notify(text) => {
                window
                    .push_notification(Notification::info(format!("{} · {}", action.name, ui::visible_text(text))), cx);
            }
            Kind::External(address) | Kind::Link(address) => {
                let waits = matches!(action.kind, Kind::External(_));
                let screens = screens.downgrade();
                let url = address.clone();
                crate::dialogs::plugin_question(
                    ta("screen.open_link", &action.name),
                    url.clone(),
                    None,
                    t("screen.open"),
                    window,
                    cx,
                    move |yes, _, cx| {
                        let _ = screens.update(cx, |s, cx| {
                            if yes && s.alive(i, generation) {
                                cx.open_url(&url)
                            }
                            if waits {
                                s.respond(i, generation, id, Some(json!(yes)));
                            }
                        });
                    },
                );
            }
        }
    }

    pub fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.entity().downgrade();
        let (store, current, server) = (self.store.clone(), self.connection.id.clone(), self.server.clone());
        let switch = move |id: Option<String>, window: &mut Window, cx: &mut App| {
            window.close_all_dialogs(cx);
            let _ = this.update(cx, |_, cx| cx.emit(WorkspaceEvent::Switch(id)));
        };
        let settings = cx.new(|cx| Settings::new(store, current, server, self.screens.clone(), switch, window, cx));
        settings::open(settings, window, cx);
    }

    // ---- notifications ----

    fn notify_for(
        &mut self,
        key: &SessionKey,
        chat: &Entity<Chat>,
        event: &Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let payload = &event["payload"];
        let kind = match (event["type"].as_str(), event["method"].as_str()) {
            (Some("approval.request"), _) => Kind::Approval,
            (Some("clarify.request"), _) | (_, Some("clarify" | "sudo" | "secret")) => Kind::Input,
            (Some("message.complete"), _) if payload["outcome"] == "completed" => Kind::Done,
            (Some("message.complete"), _) if payload["outcome"] == "failed" => Kind::Error,
            _ => return,
        };
        let read_only = self.is_read_only(chat, cx);
        let (focused, open) = (window.is_window_active(), self.is_seen(chat, cx));
        let now = Instant::now();
        if !calls(kind, &Env::get(cx).prefs.notify, read_only, focused, open) || now < self.quiet_until {
            return;
        }
        self.notified.retain(|_, at| now.duration_since(*at) < Duration::from_secs(1));
        if self.notified.insert((kind, key.clone()), now).is_some() {
            return;
        }
        let name: String = self.title(chat, cx).chars().take(80).collect();
        let text = |value: &Value| value.as_str().unwrap_or_default().trim().chars().take(200).collect::<String>();
        let (title, body) = match kind {
            Kind::Approval => {
                let command = text(&payload["command"]);
                (ta("os.approval", name), if command.is_empty() { text(&payload["description"]) } else { command })
            }
            Kind::Input => (ta("os.input", name), t("os.input_body").to_owned()),
            Kind::Done => {
                let answer = text(&payload["text"]);
                (name, if answer.is_empty() { t("os.done_body").to_owned() } else { answer })
            }
            Kind::Error => (format!("{}: {name}", t("os.error")), text(&payload["text"])),
        };
        let (this, key) = (cx.entity().downgrade(), key.clone());
        struct ChatNote;
        // One note per chat and kind: a new one takes the place of the old one in the notification centre.
        let id = SharedString::from(format!("{}/{}/{}", kind as u8, key.profile, key.id));
        self.notes.retain(|note| *note != id);
        self.notes.push_back(id.clone());
        // Windows refuses the new one while the app still holds an old one that the user has closed.
        window.remove_notification1::<ChatNote>(id.clone(), cx);
        if self.notes.len() > KEEP_NOTES
            && let Some(old) = self.notes.pop_front()
        {
            window.remove_notification1::<ChatNote>(old, cx);
        }
        let note = Notification::new().id1::<ChatNote>(id).title(title).message(body).system().on_click(
            move |_, window, cx| {
                window.activate_window();
                let _ = this.update(cx, |this, cx| {
                    this.use_profile(key.profile.clone(), window, cx);
                    this.open(key.clone(), read_only, window, cx);
                });
            },
        );
        window.push_notification(note, cx);
    }

    // ---- header ----

    fn title(&self, chat: &Entity<Chat>, cx: &App) -> SharedString {
        let chat = chat.read(cx);
        let Some(key) = &chat.key else { return t("list.new").into() };
        if let Some(row) = self.sidebar.read(cx).find(key).filter(|r| !r.label.is_empty()) {
            return label_of(row);
        }
        let first = chat.transcript.rows().iter().find_map(|r| match &r.kind {
            RowKind::User(user) => Some(user.text.clone()),
            _ => None,
        });
        let title = chat.transcript.info().title.clone().or(first);
        let title = title.map(|t| one_line(&t)).filter(|t| !t.is_empty());
        title.map_or(t("list.untitled").into(), Into::into)
    }

    /// What the plugins may know of the chat on the screen.
    fn front(&self, cx: &App) -> crate::plugin_screens::Front {
        let chat = self.active.read(cx);
        let info = chat.transcript.info();
        crate::plugin_screens::Front {
            profile: chat.profile.clone(),
            session: chat.key.as_ref().map(|key| key.id.clone()),
            busy: chat.running(),
            waiting: !chat.transcript.prompts().is_empty(),
            model: info.model.clone(),
            cwd: info.cwd.clone(),
            usage: chat.key.is_some().then(|| chat.transcript.usage().clone()),
        }
    }

    fn render_context(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let tk = Tokens::get(cx);
        let usage = self.active.read(cx).transcript.usage().clone();
        if usage.context_max == 0 || usage.context_used == 0 {
            return None;
        }
        let percent = (usage.context_used * 100 / usage.context_max).min(100);
        let line = tab("ctx.tokens", ui::tokens(usage.context_used), ui::tokens(usage.context_max));
        let chat = self.active.downgrade();
        Some(
            quiet_button("context", cx)
                .xsmall()
                .tooltip(t("ctx.title"))
                .child(
                    div()
                        .text_size(rems(0.72))
                        .text_color(if percent >= 80 { tk.warn } else { tk.text_faint })
                        .child(ta("ctx.full", percent)),
                )
                .dropdown_menu(move |menu, _, _| {
                    let chat = chat.clone();
                    menu.label(line.clone()).separator().item(
                        PopupMenuItem::new(t("ctx.compact")).icon(ui::icon(IconName::Minimize2, 15.)).on_click(
                            move |_, window, cx| {
                                let _ = chat.update(cx, |chat, cx| chat.ask_compress(window, cx));
                            },
                        ),
                    )
                }),
        )
    }

    fn render_header(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let tk = Tokens::get(cx);
        let route = self.screens.read(cx).title();
        let on_page = self.page.is_some() || route.is_some();
        let title = match (&self.page, route) {
            (Some(_), _) => t("plug.title").into(),
            (None, Some(title)) => title.into(),
            _ => self.title(&self.active, cx),
        };
        let window_title = format!("{title} · Hermes Light");
        // Windows tells the taskbar and screen readers about each call, also with the same title.
        if self.window_title != window_title {
            window.set_window_title(&window_title);
            self.window_title = window_title;
        }
        let open = Env::get(cx).prefs.sidebar_open;
        let row = self.active.read(cx).key.as_ref().filter(|_| !on_page).map(|key| {
            self.sidebar.read(cx).find(key).cloned().unwrap_or_else(|| SessionSummary {
                id: key.id.clone(),
                profile: key.profile.clone(),
                label: title.to_string(),
                has_title: self.active.read(cx).transcript.info().title.is_some(),
                ..Default::default()
            })
        });
        let sidebar = self.sidebar.downgrade();
        let left = if open { Env::get(cx).prefs.sidebar_width - 12. } else { 0. };
        TitleBar::new().h(px(44.)).bg(tk.canvas).border_b_0().child(
            h_flex()
                .flex_1()
                .min_w_0()
                .h_full()
                .child(
                    h_flex()
                        .flex_none()
                        .when(open, |d| d.w(px(left)))
                        .gap_2()
                        .child(
                            icon_button("toggle-sidebar", IconName::PanelLeft, t("list.title"), cx)
                                .on_click(cx.listener(|this, _, window, cx| this.toggle_sidebar(window, cx))),
                        )
                        .when(open, |d| {
                            d.child(
                                div().text_size(rems(0.8438)).font_weight(FontWeight::SEMIBOLD).child("Hermes Light"),
                            )
                        }),
                )
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_1()
                        .px_3()
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(rems(0.8438))
                                .font_weight(FontWeight::MEDIUM)
                                .child(title),
                        )
                        .when_some(row, |d, row| {
                            d.child(
                                icon_button("chat-menu", IconName::Ellipsis, t("row.more"), cx).xsmall().dropdown_menu(
                                    move |menu, _, _| Sidebar::chat_menu(sidebar.clone(), row.clone(), menu),
                                ),
                            )
                        })
                        .child(div().flex_1())
                        .children(self.render_context(cx).filter(|_| !on_page)),
                ),
        )
    }

    // ---- centre ----

    /// The page about plugins is above everything a plugin draws: there it is switched off.
    fn render_centre(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if let Some(page) = &self.page {
            return page.clone().into_any_element();
        }
        let Some(route) = self.screens.update(cx, |s, cx| s.center(window, cx)) else {
            return self.active.clone().into_any_element();
        };
        if self.active.read(cx).transcript.prompts().is_empty() {
            return route;
        }
        let tk = Tokens::get(cx);
        let waiting = h_flex()
            .flex_none()
            .gap_2()
            .px_4()
            .py_2()
            .border_b_1()
            .border_color(tk.line)
            .bg(tk.panel)
            .text_size(rems(0.8438))
            .child(ui::icon(IconName::ShieldAlert, 16.).text_color(tk.warn))
            .child(div().flex_1().min_w_0().child(t("screen.waiting")))
            .child(crate::dialogs::main_button("to-chat", t("screen.to_chat"), false).on_click(cx.listener(
                |this, _, window, cx| {
                    let chat = this.active.clone();
                    this.show(chat, window, cx);
                },
            )));
        v_flex().size_full().child(waiting).child(div().flex_1().min_h_0().child(route)).into_any_element()
    }

    // ---- shortcuts ----

    fn toggle_sidebar(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        Env::edit(cx, |prefs| prefs.sidebar_open = !prefs.sidebar_open);
        cx.notify();
    }

    fn step_chat(&mut self, step: isize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(row) = self.sidebar.read(cx).neighbour(step) {
            self.open(key_of(&row), row.slice != Slice::Recent, window, cx);
        }
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tk = Tokens::get(cx);
        let prefs = &Env::get(cx).prefs;
        let (open, width) = (prefs.sidebar_open, prefs.sidebar_width);
        // Shortcuts need a focused element. A closed menu or dialog can leave none.
        let lost = |focus: &FocusHandle, window: &mut Window, cx: &mut App| {
            !focus.contains_focused(window, cx) && !window.has_active_dialog(cx)
        };
        if lost(&self.focus, window, cx) {
            let (focus, active, page) = (self.focus.clone(), self.active.downgrade(), self.page.clone());
            let covered = self.covered;
            window.defer(cx, move |window, cx| {
                // A menu that opens with this frame has the focus and is only found once the frame is drawn.
                if lost(&focus, window, cx) {
                    if let Some(page) = page {
                        page.update(cx, |page, cx| page.focus(window, cx));
                    } else if covered {
                        // The message box is not drawn. Keys sent to it would reach nobody, not even the shortcuts.
                        focus.focus(window, cx);
                    } else {
                        let _ = active.update(cx, |chat, cx| chat.focus(window, cx));
                    }
                }
            });
        }
        let front = self.front(cx);
        let own = Own::of(self.page.is_some(), front.waiting, window.has_active_dialog(cx));
        self.screens.update(cx, |screens, cx| screens.sync(front, own, window, cx));
        v_flex()
            .size_full()
            .key_context("Workspace")
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, window, cx| {
                if window.has_active_dialog(cx) {
                    return;
                }
                let composing = this.active.read(cx).composer.read(cx).input.read(cx).is_composing()
                    || this.sidebar.read(cx).composing(cx)
                    || this.page.as_ref().is_some_and(|p| p.read(cx).composing(cx));
                this.screens.update(cx, |s, cx| s.shortcut(e, composing, window, cx));
            }))
            .track_focus(&self.focus)
            .bg(tk.canvas)
            .text_color(tk.text)
            .on_action(cx.listener(|this, _: &NewChat, window, cx| this.new_chat(window, cx)))
            .on_action(cx.listener(|this, _: &ToggleSidebar, window, cx| this.toggle_sidebar(window, cx)))
            .on_action(cx.listener(|this, _: &OpenSettings, window, cx| this.open_settings(window, cx)))
            .on_action(cx.listener(|this, _: &OpenPlugins, window, cx| this.open_plugins(window, cx)))
            .on_action(cx.listener(|this, _: &NextChat, window, cx| this.step_chat(1, window, cx)))
            .on_action(cx.listener(|this, _: &PreviousChat, window, cx| this.step_chat(-1, window, cx)))
            .on_action(cx.listener(|this, _: &FocusComposer, window, cx| {
                this.leave_page(window, cx);
                this.active.update(cx, |chat, cx| chat.focus(window, cx));
            }))
            .on_action(cx.listener(|this, _: &PickModel, window, cx| {
                this.leave_page(window, cx);
                this.active.update(cx, |chat, cx| chat.toggle_model_menu(window, cx));
            }))
            .on_action(cx.listener(|this, _: &SearchChats, window, cx| {
                if !Env::get(cx).prefs.sidebar_open {
                    this.toggle_sidebar(window, cx);
                }
                this.sidebar.update(cx, |sidebar, cx| sidebar.focus_search(window, cx));
            }))
            .child(self.render_header(window, cx))
            .children(self.screens.update(cx, |s, cx| s.strip("titleBar.", window, cx)))
            .child(
                h_flex()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .items_start()
                    .when(open, |d| {
                        d.child(
                            v_flex()
                                .flex_none()
                                .w(px(width))
                                .bg(tk.sidebar)
                                .h_full()
                                .child(div().min_h_0().flex_1().child(self.sidebar.clone())),
                        )
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .overflow_hidden()
                            .when(open, |d| d.rounded_tl(px(12.)).border_l_1())
                            .border_t_1()
                            .border_color(tk.line)
                            .bg(tk.chat)
                            .child(self.render_centre(window, cx)),
                    )
                    .children(self.screens.update(cx, |s, cx| s.side(window, cx))),
            )
            .children(self.screens.update(cx, |s, cx| s.strip("statusBar.", window, cx)))
    }
}

/// Whether an event of a chat becomes a notification. While the user is in the app, only a question of a chat that is
/// not the `open` one does.
fn calls(kind: Kind, prefs: &Notify, read_only: bool, focused: bool, open: bool) -> bool {
    let wanted = match kind {
        Kind::Approval => prefs.approval,
        Kind::Input => prefs.input,
        Kind::Done => prefs.done,
        Kind::Error => prefs.error,
    };
    let question = matches!(kind, Kind::Approval | Kind::Input);
    // The app that a read-only chat belongs to tells about its answers. Here they would be one more note for each
    // scheduled run. A question waits, and it can be answered here too.
    prefs.enabled && wanted && (question || !read_only) && (!focused || (question && !open))
}

/// Where to go when the server no longer has the `current` profile. An empty list only means that it is not loaded.
fn home(profiles: &[Profile], current: &str) -> Option<String> {
    if profiles.iter().any(|profile| profile.name == current) {
        return None;
    }
    profiles.iter().find(|profile| profile.is_default).or(profiles.first()).map(|profile| profile.name.clone())
}

/// The profile that was open last.
pub fn last_place(connection: &Connection, prefs: &Prefs) -> Place {
    let profile = prefs.last_profile.get(&connection.id).cloned().unwrap_or_else(|| "default".into());
    Place { connection: connection.id.clone(), profile }
}

fn chat_slot(connection: &str, profile: &str) -> String {
    format!("{connection}/{profile}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    #[test]
    fn a_deleted_agent_is_left() {
        let profile = |name: &str| Profile {
            name: name.into(),
            label: String::new(),
            is_default: name == "default",
            model: None,
            provider: None,
        };
        let home = |names: &[&str], current| home(&names.iter().map(|name| profile(name)).collect::<Vec<_>>(), current);
        assert_eq!(home(&["work", "default"], "work"), None);
        assert_eq!(home(&["work", "default"], "gone"), Some("default".into()));
        assert_eq!(home(&["work"], "default"), Some("work".into()), "a server that serves one agent only");
        assert_eq!(home(&[], "work"), None, "not loaded yet");
    }

    #[test]
    fn chats_of_other_apps_only_ask() {
        let all = Notify::default();
        for kind in [Kind::Approval, Kind::Input, Kind::Done, Kind::Error] {
            let question = matches!(kind, Kind::Approval | Kind::Input);
            assert!(calls(kind, &all, false, false, true));
            assert_eq!(calls(kind, &all, true, false, true), question, "a chat of another app");
            assert!(!calls(kind, &all, false, true, true), "the user looks at it");
            assert!(!calls(kind, &Notify { enabled: false, ..all.clone() }, false, false, false));
        }
        assert!(calls(Kind::Approval, &all, false, true, false));
        assert!(!calls(Kind::Done, &all, false, true, false));
        assert!(!calls(Kind::Done, &Notify { done: false, ..all }, false, false, true));
    }
}
