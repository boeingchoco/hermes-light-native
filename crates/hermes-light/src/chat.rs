//! One open chat: its transcript, the message box and everything that happens between them.

use crate::composer::{Command, Composer, ComposerEvent, LocalFile, Status};
use crate::i18n::{Spoken, t, ta};
use crate::math::drawing;
use crate::model_menu::{ModelMenu, ModelMenuEvent, Pick};
use crate::outbox::{self, Kept, Message, Mode, Outgoing, Refused, not_sent, refused};
use crate::prefs::Env;
use crate::prompts::PromptUi;
use crate::rows::Group;
use crate::server::{Server, explain, is_fast, text as text_of};
use crate::theme::{self, Tokens};
use crate::ui::{self, icon, icon_button, quiet_button};
use base64::Engine as _;
use futures::channel::oneshot;
use futures::future::{FutureExt as _, Shared};
use gpui_kit::assets::IconName;
use gpui_kit::component::message_scroller::{MessageScroller, MessageScrollerState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::text::TextViewState;
use gpui_kit::component::{Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use hermes_client::api::{Applied, Attachment, NewSession, Opened, Page, SlashCommand, SlashResult, Submit};
use hermes_client::client::{Client, ConnState};
use hermes_client::error::Error;
use hermes_client::model::*;
use hermes_client::transcript::{Transcript, with_math, with_media};
use serde_json::{Value, json};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Parsed answers kept for scrolling back without a new parse.
const KEEP_PARSED: usize = 80;
/// Rows before the first one on screen that start loading older messages.
const LOAD_AHEAD: usize = 10;
/// Pictures are decoded to at most this many pixels a side.
const PICTURE: u32 = 1400;

pub enum ChatEvent {
    /// The first message created the session, or the server continues this chat under another id. `draft` was
    /// written for that id before, in another view or an earlier run.
    Adopted { key: SessionKey, draft: Option<String> },
    /// Show this chat, for example a fresh branch.
    Open(SessionKey),
    /// The server does not have this chat any more.
    Lost,
    /// `/new`
    New,
    /// Title, model or usage changed: the header repaints.
    Header,
}

#[derive(PartialEq)]
enum Phase {
    /// No session yet. The first message creates it.
    New,
    Loading,
    Ready,
    Failed(String),
}

struct Parsed {
    state: Entity<TextViewState>,
    /// Tells whether the text is another one: its length, and whether it still grows.
    seen: (usize, bool),
    used: u64,
}

pub(crate) enum Picture {
    Loading,
    /// The number is the last draw that used it.
    Ready(Arc<RenderImage>, u64),
    /// The file did not come.
    Failed,
    /// It is no picture this app knows, or a very large one.
    Unknown,
}

/// A file by its path. One of an answer has its row too: the agent writes the same path again with other content.
pub(crate) type FileKey = (Option<RowId>, String);

/// Decoded pictures kept per chat, up to 8 MB each. Older ones load again when they come into view. More are kept only
/// while all of them are drawn.
const KEEP_PICTURES: usize = 24;
/// Pictures of a chat that are on their way at the same time.
const LOAD_PICTURES: usize = 4;

/// What a chat holds that is nowhere else. Survives a new sign-in and a visit to another server.
pub struct Unsent {
    pub key: Option<SessionKey>,
    pub profile: String,
    creating: Option<NewSession>,
    files: Vec<LocalFile>,
    outbox: Vec<Outgoing>,
}

impl Unsent {
    /// The settings keep the words, but not the files.
    pub fn needs_window(&self) -> bool {
        !self.files.is_empty() || self.outbox.iter().any(Outgoing::needs_window)
    }

    /// Names the chat that the server has not made yet.
    pub fn request(&self) -> Option<&str> {
        self.creating.as_ref().map(|new| new.request_id.as_str())
    }
}

/// New chats of an earlier run that did not get to the server with their first message.
pub fn left_behind(server: &str, cx: &App) -> Vec<Unsent> {
    let of_server = format!("{server}/");
    let unsent = Env::get(cx).prefs.unsent.iter().filter(|(slot, _)| slot.starts_with(&of_server));
    unsent
        .filter_map(|(_, kept)| {
            let creating = kept.create.clone()?;
            let profile = creating.profile.clone();
            let outbox = kept.clone().outbox();
            Some(Unsent { key: None, profile, creating: Some(creating), files: Vec::new(), outbox })
        })
        .collect()
}

/// Chats on the server that hold messages which did not get there.
pub fn with_unsent(server: &str, cx: &App) -> Vec<SessionKey> {
    let of_server = format!("{server}/");
    let unsent = Env::get(cx).prefs.unsent.iter().filter(|(_, kept)| kept.create.is_none());
    unsent
        .filter_map(|(slot, _)| {
            let (profile, id) = slot.strip_prefix(&of_server)?.split_once('/')?;
            Some(SessionKey { profile: profile.into(), id: id.into() })
        })
        .collect()
}

/// The chat was deleted, and what was written for it goes with it.
pub fn forget(server: &str, key: &SessionKey, cx: &mut App) {
    let slot = slot(server, &key.profile, &key.id);
    let prefs = &Env::get(cx).prefs;
    if prefs.drafts.contains_key(&slot) || prefs.unsent.contains_key(&slot) {
        Env::edit(cx, |prefs| {
            prefs.drafts.remove(&slot);
            prefs.unsent.remove(&slot);
        });
    }
}

async fn bytes_of(client: &Client, profile: &str, reference: &str) -> Result<Vec<u8>, Error> {
    match reference.strip_prefix("data:").and_then(|data| data.split_once(";base64,")) {
        Some((_, body)) => {
            base64::prelude::BASE64_STANDARD.decode(body.trim()).map_err(|error| Error::Invalid(error.to_string()))
        }
        None => client.file(profile, reference).await,
    }
}

/// The attachment behind a drawn chip, to send it once more.
pub async fn again(client: &Client, key: &SessionKey, chip: &AttachmentChip) -> Result<Attachment, Error> {
    let path = &chip.reference;
    if !chip.image {
        let mime = "application/octet-stream".into();
        return Ok(Attachment { name: chip.name.clone(), mime, image: false, reference: format!("@file:{path}") });
    }
    // The server moves a picture out of its upload folder and takes it from nowhere else.
    let bytes = bytes_of(client, &key.profile, path).await?;
    let mime = image::guess_format(&bytes).map_or("image/png", |kind| kind.to_mime_type());
    client.upload(key, &chip.name, mime, bytes).await
}

/// Attachments of a sent message as the message box takes them: pictures as files, the rest as lines.
async fn as_typed(client: &Client, profile: &str, chips: &[AttachmentChip]) -> Result<(Vec<LocalFile>, String), Error> {
    let (mut files, mut lines) = (Vec::new(), String::new());
    for chip in chips {
        if !chip.image {
            lines.push_str(&format!("@file:{}\n", chip.reference));
            continue;
        }
        let bytes = bytes_of(client, profile, &chip.reference).await?;
        let mime = image::guess_format(&bytes).map_or("image/png", |kind| kind.to_mime_type());
        files.push(LocalFile { name: chip.name.clone(), mime, bytes: Arc::new(bytes) });
    }
    Ok((files, lines))
}

/// What came in during a load and is not part of its snapshot yet. The first `before` events arrived
/// before the snapshot did.
fn still_news(held: Vec<Value>, opened: &Opened, before: usize) -> Vec<Value> {
    let cancelled = |id: &str| held.iter().any(|e| e["type"] == "request.cancel" && e["payload"]["id"] == id);
    let open = opened.snapshot["open_requests"].as_array();
    let is_open = |id: &str| open.is_none_or(|open| open.iter().any(|request| request["id"] == id));
    let epoch = &opened.snapshot["replay_epoch"];
    let keep: Vec<bool> = held
        .iter()
        .enumerate()
        .map(|(n, event)| match event["id"].as_str().filter(|_| event["method"].is_string()) {
            // Requests have no number.
            Some(id) => !cancelled(id) && (n >= before || is_open(id)),
            None => {
                let ours = event["replay_epoch"].is_null() || event["replay_epoch"] == *epoch;
                ours && event["seq"].as_u64().is_none_or(|seq| seq > opened.last_seq)
            }
        })
        .collect();
    held.into_iter().zip(keep).filter_map(|(event, keep)| keep.then_some(event)).collect()
}

/// A choice that is shown before the server has confirmed it, or before there is a session.
struct Choice<T> {
    shown: Option<T>,
    /// The newest one the server said yes to. A refusal of a later one goes back to it.
    accepted: Option<T>,
    number: u64,
}

impl<T> Default for Choice<T> {
    fn default() -> Self {
        Self { shown: None, accepted: None, number: 0 }
    }
}

impl<T: Clone> Choice<T> {
    /// The number tells the answer to this choice from the answers to others.
    fn choose(&mut self, value: T) -> u64 {
        self.shown = Some(value);
        self.number += 1;
        self.number
    }

    /// `false` when something else was chosen since: then the refusal is no news to the user.
    fn refuse(&mut self, number: u64) -> bool {
        let newest = self.number == number;
        if newest {
            self.shown = self.accepted.clone();
        }
        newest
    }

    /// The server told what it uses.
    fn settle(&mut self) {
        (self.shown, self.accepted) = (None, None);
    }
}

#[derive(Default)]
struct Picks {
    /// Model and provider.
    model: Choice<(String, String)>,
    effort: Choice<String>,
    /// Only until the server has answered. Then [`Chat::fast`] tells.
    fast: Option<bool>,
}

type Making = Shared<Task<Result<SessionKey, Error>>>;

#[derive(Clone, Copy, PartialEq)]
struct Span {
    start: usize,
    len: usize,
    key: RowId,
}

pub struct Chat {
    pub(crate) screens: Entity<crate::plugin_screens::Screens>,
    pub key: Option<SessionKey>,
    pub profile: String,
    pub(crate) read_only: bool,
    /// Belongs to a messaging app or a schedule, so it is never written to here.
    foreign: bool,
    pub(crate) server: Entity<Server>,
    pub(crate) transcript: Transcript,
    pub(crate) composer: Entity<Composer>,
    pub(crate) open_rows: HashSet<RowId>,
    pub(crate) full_rows: HashSet<RowId>,
    pub(crate) tool_started: HashMap<RowId, Instant>,
    pub(crate) prompt_ui: HashMap<String, PromptUi>,
    scroller: Entity<MessageScrollerState>,
    phase: Phase,
    load_id: u64,
    /// Names the newest read of the stored rows. An older answer must not replace what came after it.
    read_id: u64,
    loading: bool,
    /// The last load failed: try again when the server is back.
    stale: bool,
    /// Events that arrived while the chat was loading.
    held: Vec<Value>,
    older: Option<String>,
    loading_older: bool,
    /// After a failure older messages wait until then.
    older_after: Option<Instant>,
    creating: NewSession,
    /// The server may have seen `creating`, so it stays as it is until there is an answer.
    asked_to_create: bool,
    /// The request for the session that is on its way. Everything that needs a session waits for the same one.
    making: Option<Making>,
    /// Edits that took something away and have not put its replacement in place yet.
    rewinding: usize,
    /// On the screen, as opposed to kept in memory.
    visible: bool,
    /// Model, provider, token and text of a question that waits for this chat to be on the screen.
    asking: Option<(String, String, String, String)>,
    focus: FocusHandle,
    picks: Picks,
    parsed: HashMap<RowId, Parsed>,
    dirty: HashSet<RowId>,
    tick: u64,
    open_groups: HashSet<RowId>,
    groups: Vec<Span>,
    pub(crate) pictures: HashMap<FileKey, Picture>,
    /// Counts the draws.
    picture_tick: u64,
    /// Files of answers that are on their way to this computer, and those that did not get there.
    pub(crate) saving: HashSet<FileKey>,
    pub(crate) unsaved: HashSet<FileKey>,
    /// The width of an answer in pixels.
    pub(crate) column: f32,
    /// In the order they were sent.
    outbox: Vec<Outgoing>,
    /// Words that are neither in the box nor in the outbox while the server works on them: a slash command, an edit.
    held_words: Vec<String>,
    /// Ends when the message sent last has its answer. The next one waits for it.
    last_sent: Option<oneshot::Receiver<()>>,
    /// Where the settings keep the draft and the outbox of this chat.
    kept_at: String,
    stopping: bool,
    /// What Enter does while an answer runs: `interrupt`, `steer` or `queue`.
    busy_mode: String,
    fast: bool,
    note: Option<Entity<TextViewState>>,
    menu: Option<(Entity<ModelMenu>, Subscription)>,
    /// Where the mouse press was that closed the menu. The click it belongs to must not open it again.
    menu_closed: Option<Point<Pixels>>,
    turn_started: Option<Instant>,
    ticker: Option<Task<()>>,
    draft_task: Option<Task<()>>,
    commands_shown: Arc<Vec<SlashCommand>>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<ChatEvent> for Chat {}

impl Chat {
    pub fn new(
        screens: Entity<crate::plugin_screens::Screens>,
        server: Entity<Server>,
        profile: String,
        key: Option<SessionKey>,
        read_only: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let kept_at = slot(&server.read(cx).id, &profile, key.as_ref().map_or(NEW, |key| &key.id));
        let prefs = &Env::get(cx).prefs;
        let draft = prefs.drafts.get(&kept_at).cloned().unwrap_or_default();
        let outbox = prefs.unsent.get(&kept_at).cloned().unwrap_or_default().outbox();
        let agent = server.read(cx).agent_name(&profile);
        let composer = cx.new(|cx| Composer::new(ta("composer.ask", agent), draft, window, cx));
        let scroller = cx.new(|cx| MessageScrollerState::new(1, cx));
        let subscriptions = vec![
            cx.subscribe_in(&composer, window, Self::on_composer),
            cx.observe(&screens, |this, _, cx| {
                if this.visible {
                    cx.notify()
                }
            }),
            cx.observe(&server, |this, _, cx| this.sync_composer(cx)),
            cx.observe_global_in::<Spoken>(window, |this, window, cx| {
                let ask = ta("composer.ask", this.server.read(cx).agent_name(&this.profile));
                this.composer.update(cx, |composer, cx| composer.set_ask(ask, window, cx));
            }),
            cx.on_release(|this, cx| this.flush_draft(cx)),
        ];
        let mut this = Self {
            screens,
            phase: if key.is_some() { Phase::Loading } else { Phase::New },
            key,
            creating: NewSession::new(profile.clone()),
            profile,
            read_only,
            foreign: read_only,
            server,
            transcript: Transcript::new(),
            composer,
            open_rows: HashSet::new(),
            full_rows: HashSet::new(),
            tool_started: HashMap::new(),
            prompt_ui: HashMap::new(),
            scroller,
            load_id: 0,
            read_id: 0,
            loading: false,
            stale: false,
            held: Vec::new(),
            older: None,
            loading_older: false,
            older_after: None,
            asked_to_create: false,
            making: None,
            rewinding: 0,
            visible: false,
            asking: None,
            focus: cx.focus_handle(),
            picks: Picks::default(),
            parsed: HashMap::new(),
            dirty: HashSet::new(),
            tick: 0,
            open_groups: HashSet::new(),
            groups: Vec::new(),
            pictures: HashMap::new(),
            picture_tick: 0,
            saving: HashSet::new(),
            unsaved: HashSet::new(),
            column: 0.,
            outbox,
            held_words: Vec::new(),
            last_sent: None,
            kept_at,
            stopping: false,
            busy_mode: "interrupt".into(),
            fast: false,
            note: None,
            menu: None,
            menu_closed: None,
            turn_started: None,
            ticker: None,
            draft_task: None,
            commands_shown: Arc::default(),
            _subscriptions: subscriptions,
        };
        this.sync_composer(cx);
        if this.key.is_some() {
            this.load(window, cx);
        }
        this
    }

    fn client(&self, cx: &App) -> Client {
        self.server.read(cx).client.clone()
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        match &self.menu {
            Some((menu, _)) => menu.update(cx, |menu, cx| menu.focus(window, cx)),
            // Without a message box the shortcuts still need something that has the focus.
            None if self.read_only => self.focus.focus(window, cx),
            None => self.composer.update(cx, |composer, cx| composer.focus(window, cx)),
        }
    }

    /// The chat came on the screen or left it.
    pub fn set_visible(&mut self, visible: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.visible = visible;
        if visible && let Some((model, provider, token, message)) = self.asking.take() {
            self.confirm_model(model, provider, token, message, window, cx);
        }
    }

    /// Nothing was sent and nothing is on its way.
    pub fn is_blank(&self) -> bool {
        self.key.is_none() && self.transcript.rows().is_empty()
    }

    /// A new chat the server never made. No list shows it.
    pub fn is_stranded(&self) -> bool {
        self.key.is_none() && self.outbox.iter().any(|outgoing| outgoing.failed.is_some())
    }

    pub fn running(&self) -> bool {
        self.transcript.running()
    }

    // ---- loading ----

    pub fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.read_all(false, window, cx);
    }

    fn read_all(&mut self, again: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(key) = self.key.clone() else { return };
        self.load_id += 1;
        self.read_id += 1;
        // `held` stays: what an unfinished load kept back is still news.
        self.loading = true;
        if self.transcript.rows().is_empty() {
            self.phase = Phase::Loading;
        }
        let (load_id, client, profile) = (self.load_id, self.client(cx), self.profile.clone());
        cx.spawn_in(window, async move |this, cx| {
            // One after the other: a page read before the snapshot can miss the end of a turn that the
            // snapshot no longer mentions.
            let opened = client.open(&key).await;
            let key = opened.as_ref().map_or(key, |opened| opened.key.clone());
            let before = this.update(cx, |this, _| this.held.len()).unwrap_or_default();
            let page = client.messages(&key, None).await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.load_id == load_id {
                    this.loaded(page, opened, before, again, window, cx);
                }
            });
            let busy = client.config(&profile, Some(&key), "busy").await;
            let fast = client.config(&profile, Some(&key), "fast").await;
            let _ = this.update(cx, |this, cx| {
                if let Some(mode) = busy.ok().and_then(|v| text_of(&v["value"])) {
                    this.busy_mode = mode;
                }
                if let Ok(value) = fast {
                    this.fast = is_fast(&value["value"]);
                }
                this.sync_composer(cx);
            });
        })
        .detach();
        cx.notify();
    }

    fn loaded(
        &mut self,
        page: Result<Page, Error>,
        opened: Result<Opened, Error>,
        before: usize,
        again: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.loading = false;
        self.stale = false;
        let mut held = std::mem::take(&mut self.held);
        if let Ok(opened) = &opened {
            held = still_news(held, opened, before);
        }
        match (page, opened) {
            (Err(error), opened) => {
                self.stale = true;
                // The turn, its questions and the queue are known even without the old messages.
                if let Ok(opened) = &opened {
                    if self.key.as_ref() != Some(&opened.key) {
                        self.adopt(opened.key.clone(), cx);
                    }
                    let changes = self.transcript.refresh(&opened.snapshot);
                    self.apply_changes(changes, cx);
                }
                let line = explain(opened.as_ref().err().unwrap_or(&error));
                if !self.transcript.rows().is_empty() {
                    self.phase = Phase::Ready;
                } else {
                    self.phase = Phase::Failed(line);
                    // The server also says so about a chat that it has but cannot open. That one can be read.
                    if !error.is_transient() && opened.is_err_and(|error| error.reason() == "not_found") {
                        cx.emit(ChatEvent::Lost);
                    }
                }
                if error.is_transient() {
                    self.try_again_later(window, cx);
                }
            }
            (Ok(page), Ok(mut opened)) => {
                let ended = |e: &Value| e["type"] == "message.complete" && !e["payload"]["status"].is_null();
                if !again && opened.snapshot["running"] == true && held.iter().any(ended) {
                    // The page may already hold the answer that the snapshot still calls running, and the
                    // answer would be drawn twice.
                    self.held = held;
                    return self.read_all(true, window, cx);
                }
                self.older = page.next;
                // The page is newer than the snapshot. Together with the log these events are not drawn a
                // second time when their rows are stored already.
                opened.replay.extend(held.iter().filter(|event| event["seq"].is_u64()).cloned());
                // An earlier refusal is over.
                self.read_only = self.foreign;
                self.show(page.rows, opened, cx);
                self.redraw_unsent(cx);
            }
            (Ok(page), Err(error)) => {
                self.older = page.next;
                // Chats of other apps can be read even when they cannot be opened for writing.
                self.read_only |= !error.is_transient();
                // Only a clear no is for good. After anything else another load may open it.
                self.stale = !is_refusal(&error);
                if error.is_transient() {
                    self.try_again_later(window, cx);
                }
                let changes = self.transcript.load(page.rows, &Value::Null, &[]);
                self.phase = Phase::Ready;
                self.apply_changes(changes, cx);
                self.redraw_unsent(cx);
            }
        }
        self.on_events(held, window, cx);
        self.look_up_tasks(cx);
    }

    /// Asks which tasks still run or wait. Events do not tell it of all.
    fn look_up_tasks(&mut self, cx: &mut Context<Self>) {
        let open = self.transcript.open_tasks();
        let ask = !self.stale && !self.loading && !open.is_empty();
        let Some(key) = self.key.clone().filter(|_| ask) else { return };
        let (client, read_id) = (self.client(cx), self.read_id);
        cx.spawn(async move |this, cx| {
            // Without an answer the card just does not say it.
            let Ok(answer) = client.subagents(&key).await else { return };
            let _ = this.update(cx, |this, cx| {
                if this.read_id != read_id {
                    return this.look_up_tasks(cx); // It is older than what is loaded now.
                }
                this.transcript.list_tasks(open, &answer);
                cx.notify();
            });
        })
        .detach();
    }

    fn show(&mut self, rows: Vec<Value>, opened: Opened, cx: &mut Context<Self>) {
        if self.key.as_ref() != Some(&opened.key) {
            self.adopt(opened.key.clone(), cx);
        }
        let changes = self.transcript.load(rows, &opened.snapshot, &opened.replay);
        self.phase = Phase::Ready;
        self.apply_changes(changes, cx);
        self.forget_failed(cx);
    }

    fn try_again_later(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(10)).await;
            let _ = this.update_in(cx, |this, window, cx| {
                // Without a connection `online` does it.
                if this.server.read(cx).online() {
                    this.online(window, cx);
                }
            });
        })
        .detach();
    }

    /// A load only knows what the server has. Messages that did not get there are drawn again. Call it
    /// right after a load: before it, their own rows look like rows of the server.
    fn redraw_unsent(&mut self, cx: &mut Context<Self>) {
        self.settle_outbox(cx);
        let drawn = |id: &str| {
            let user = |r: &Row| matches!(&r.kind, RowKind::User(u) if u.holds(id));
            self.transcript.rows().iter().any(user)
        };
        let missing: Vec<_> = self.outbox.iter().filter(|outgoing| !drawn(&outgoing.message.id)).cloned().collect();
        for outgoing in missing {
            self.draw_sending(&outgoing, cx);
            if let Some(line) = outgoing.failed {
                let changes = self.transcript.local_failed(&outgoing.message.id, line);
                self.apply_changes(changes, cx);
            }
        }
    }

    /// Sometimes the answer of the server gets lost and not the message. Then there is nothing to send again.
    fn settle_outbox(&mut self, cx: &mut Context<Self>) {
        let before = self.outbox.len();
        let transcript = &self.transcript;
        let mut stored = Vec::new();
        self.outbox.retain(|Outgoing { message, failed, .. }| {
            if message.mode.corrects() {
                let arrived = transcript.has_steer(&message.text, message.mark);
                stored.extend(arrived.then(|| message.id.clone()));
                return !arrived;
            }
            failed.is_none() || !transcript.delivered(&message.id)
        });
        for id in stored {
            // Its stored row is on the screen.
            let changes = self.transcript.local_remove(&id);
            self.apply_changes(changes, cx);
        }
        if self.outbox.len() < before {
            self.keep(cx);
        }
    }

    fn outgoing(&mut self, id: &str) -> Option<&mut Outgoing> {
        self.outbox.iter_mut().find(|outgoing| outgoing.message.id == id)
    }

    /// The server has it, or the user took it back.
    fn forget_sent(&mut self, id: &str, cx: &mut Context<Self>) {
        self.outbox.retain(|outgoing| outgoing.message.id != id);
        self.keep(cx);
    }

    /// The message stays on the screen with its buttons, under this line.
    fn fail(&mut self, id: &str, line: String, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(outgoing) = self.outgoing(id) {
            outgoing.failed = Some(line.clone());
        }
        let changes = self.transcript.local_failed(id, &line);
        self.apply_changes(changes, cx);
        // Some of its files may be on the server now.
        self.keep(cx);
        // On the screen the message itself says it, and a note would cover its buttons.
        if !self.visible {
            window.push_notification(Notification::error(line), cx);
        }
    }

    /// The connection is back.
    pub fn online(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.forget_failed(cx);
        if self.stale && !self.loading {
            self.load(window, cx);
        }
    }

    /// Closing this chat now would lose something that exists nowhere else.
    pub fn must_stay(&self, cx: &App) -> bool {
        let words = !self.outbox.is_empty() || !self.held_words.is_empty();
        self.running() || self.rewinding > 0 || words || self.composer.read(cx).has_files()
    }

    pub fn has_unsent(&self) -> bool {
        !self.outbox.is_empty()
    }

    /// Hands over all that was written for this chat and is not on the server, for a new chat.
    pub fn take_words(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<(String, Unsent)> {
        let words = self.words(cx);
        self.held_words.clear();
        let files = self.composer.update(cx, |composer, cx| {
            composer.set_text("", window, cx);
            composer.take_files()
        });
        let outbox: Vec<_> = std::mem::take(&mut self.outbox).into_iter().map(Outgoing::moved).collect();
        if words.trim().is_empty() && files.is_empty() && outbox.is_empty() {
            return None;
        }
        Some((words, Unsent { key: None, profile: self.profile.clone(), creating: None, files, outbox }))
    }

    /// Closing the window now would lose files. Words are in the settings.
    pub fn needs_window(&self, cx: &App) -> bool {
        self.composer.read(cx).has_files() || self.outbox.iter().any(Outgoing::needs_window)
    }

    /// Hands over what would be lost with this view.
    pub fn take_unsent(&mut self, cx: &mut Context<Self>) -> Option<Unsent> {
        self.flush_draft(cx);
        let files = self.composer.update(cx, |composer, _| composer.take_files());
        let mut outbox = std::mem::take(&mut self.outbox);
        if files.is_empty() && outbox.is_empty() {
            return None;
        }
        for outgoing in &mut outbox {
            // Its request goes on without this view.
            outgoing.failed.get_or_insert_with(|| t("thread.maybe_sent").to_owned());
        }
        let creating = self.key.is_none().then(|| self.creating.clone());
        Some(Unsent { key: self.key.clone(), profile: self.profile.clone(), creating, files, outbox })
    }

    pub fn give_unsent(&mut self, unsent: Unsent, window: &mut Window, cx: &mut Context<Self>) {
        self.composer.update(cx, |composer, cx| composer.put_files(unsent.files, cx));
        if let Some(creating) = unsent.creating.filter(|_| !unsent.outbox.is_empty()) {
            self.kept_at = slot(&self.server.read(cx).id, &self.profile, &creating.request_id);
            self.creating = creating;
            self.asked_to_create = true;
            // What was typed after the message is kept beside it.
            let draft = Env::get(cx).prefs.drafts.get(&self.kept_at).cloned().unwrap_or_default();
            self.composer.update(cx, |composer, cx| composer.set_text(&draft, window, cx));
        }
        outbox::merge(&mut self.outbox, unsent.outbox);
        self.keep(cx);
        // An existing chat draws them after its load.
        if self.key.is_none() {
            self.redraw_unsent(cx);
        }
    }

    /// Names the request that makes this chat.
    pub fn request(&self) -> &str {
        &self.creating.request_id
    }

    /// The chat has this id from now on: it is made, or the server goes on with it under another one.
    pub fn adopt(&mut self, key: SessionKey, cx: &mut Context<Self>) {
        let there = slot(&self.server.read(cx).id, &self.profile, &key.id);
        let prefs = &Env::get(cx).prefs;
        let draft = prefs.drafts.get(&there).cloned();
        let kept = prefs.unsent.get(&there).cloned().unwrap_or_default().outbox();
        let ours = std::mem::replace(&mut self.outbox, kept);
        outbox::merge(&mut self.outbox, ours);
        self.key = Some(key.clone());
        self.keep(cx);
        cx.emit(ChatEvent::Adopted { key, draft });
    }

    fn load_older(&mut self, cx: &mut Context<Self>) {
        let (Some(key), Some(before), false) = (self.key.clone(), self.older.clone(), self.loading_older) else {
            return;
        };
        if self.older_after.is_some_and(|at| Instant::now() < at) {
            return;
        }
        self.loading_older = true;
        let (client, load_id) = (self.client(cx), self.load_id);
        cx.spawn(async move |this, cx| {
            let page = client.messages(&key, Some(&before)).await;
            let _ = this.update(cx, |this, cx| {
                this.loading_older = false;
                // Something was taken back since, or everything was read again.
                if this.load_id != load_id || this.older.as_ref() != Some(&before) {
                    return;
                }
                match page {
                    Ok(page) => {
                        this.older = page.next;
                        let changes = this.transcript.prepend(page.rows);
                        this.apply_changes(changes, cx);
                        this.look_up_tasks(cx);
                    }
                    // The rows that ask for more are drawn again at once.
                    Err(_) => this.older_after = Some(Instant::now() + Duration::from_secs(10)),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Stored rows replace the streamed ones after a turn ended.
    fn reconcile(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(key) = self.key.clone() else { return };
        self.read_id += 1;
        let (client, read_id) = (self.client(cx), self.read_id);
        cx.spawn_in(window, async move |this, cx| {
            let mut page = client.messages(&key, None).await;
            // A turn of many steps is longer than a page. Read back until the known rows.
            for _ in 0..20 {
                let Ok(Page { rows, next: Some(before), .. }) = &page else { break };
                let known = this.update(cx, |this, _| this.read_id != read_id || this.transcript.overlaps(rows));
                if known.unwrap_or(true) {
                    break;
                }
                let older = client.messages(&key, Some(before)).await;
                page = page.and_then(|page| {
                    let mut all = older?;
                    all.rows.extend(page.rows);
                    Ok(all)
                });
            }
            let _ = this.update_in(cx, |this, window, cx| {
                if this.read_id != read_id || this.transcript.running() {
                    return;
                }
                match page {
                    Ok(page) => {
                        if this.transcript.is_fresh() {
                            this.older = page.next;
                        } else if !this.transcript.overlaps(&page.rows) {
                            return this.load(window, cx);
                        }
                        let changes = this.transcript.reconcile(page.rows);
                        this.apply_changes(changes, cx);
                        this.settle_outbox(cx);
                        this.look_up_tasks(cx);
                    }
                    Err(error) => {
                        this.stale = true;
                        if error.is_transient() {
                            this.try_again_later(window, cx);
                        }
                    }
                }
            });
        })
        .detach();
    }

    // ---- events ----

    pub fn on_events(&mut self, events: Vec<Value>, window: &mut Window, cx: &mut Context<Self>) {
        if self.loading {
            self.held.extend(events);
            return;
        }
        let mut ended = false;
        for event in &events {
            let changes = self.transcript.apply(event);
            self.apply_changes(changes, cx);
            let payload = &event["payload"];
            match event["type"].as_str().unwrap_or_default() {
                "message.start" => {
                    self.turn_started = Some(Instant::now());
                    self.stopping = false;
                    // What is on its way is older than this turn.
                    self.read_id += 1;
                }
                "message.complete" if !payload["status"].is_null() => ended = true,
                "session.info" => {
                    if payload["model"].is_string() {
                        self.picks.model.settle();
                        self.picks.effort.settle();
                    }
                    // Comes without the model when nothing else changed.
                    if let Some(fast) = payload["fast"].as_bool() {
                        self.fast = fast;
                    }
                }
                // Deleted, or no longer ours: what is on the screen can still be read.
                "session.gone" => {
                    self.read_only = true;
                    window.push_notification(Notification::warning(t("fail.not_found")), cx);
                    if payload["reason"] == "not_found" {
                        cx.emit(ChatEvent::Lost);
                    }
                }
                "session.updated" if payload["status"] == "confirmation_required" => {
                    self.confirm_from_event(payload, window, cx);
                }
                _ => {}
            }
        }
        self.after_events(ended, window, cx);
    }

    fn after_events(&mut self, ended: bool, window: &mut Window, cx: &mut Context<Self>) {
        if ended {
            self.stopping = false;
            self.turn_started = None;
            self.reconcile(window, cx);
        }
        self.settle_outbox(cx);
        if self.running() {
            self.turn_started.get_or_insert_with(Instant::now);
            self.start_ticker(cx);
        } else {
            self.ticker = None;
        }
        self.sync_prompts(window, cx);
        self.sync_composer(cx);
        cx.emit(ChatEvent::Header);
        cx.notify();
    }

    /// Repaints once a second while something runs, for the elapsed time.
    fn start_ticker(&mut self, cx: &mut Context<Self>) {
        if self.ticker.is_none() {
            self.ticker = Some(cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(Duration::from_secs(1)).await;
                    if this.update(cx, |_, cx| cx.notify()).is_err() {
                        break;
                    }
                }
            }));
        }
    }

    fn apply_changes(&mut self, changes: Vec<Change>, cx: &mut Context<Self>) {
        if changes.is_empty() {
            return;
        }
        let mut moved = false;
        self.scroller.update(cx, |list, cx| {
            for change in &changes {
                match change {
                    Change::Reset => {
                        moved = true;
                        list.reset(self.transcript.rows().len() + 1, cx);
                    }
                    Change::Insert { index, count } => {
                        moved = true;
                        list.splice(*index..*index, *count, cx);
                    }
                    Change::Remove { index, count } => {
                        moved = true;
                        list.splice(*index..index + count, 0, cx);
                    }
                    Change::Update { index } | Change::Append { index, .. } => {
                        list.remeasure_items(*index..index + 1, cx);
                    }
                }
            }
        });
        let rows = self.transcript.rows();
        for change in &changes {
            match change {
                Change::Reset => self.dirty.extend(self.parsed.keys().copied()),
                Change::Update { index } => self.dirty.extend(rows.get(*index).map(|r| r.id)),
                Change::Insert { index, count } => {
                    for row in rows.iter().skip(*index).take(*count) {
                        if matches!(&row.kind, RowKind::Tool(tool) if tool.status == ToolStatus::Running) {
                            self.tool_started.entry(row.id).or_insert_with(Instant::now);
                        }
                    }
                }
                _ => {}
            }
        }
        if moved || changes.iter().any(|c| matches!(c, Change::Update { .. })) {
            self.regroup(cx);
        }
        cx.notify();
    }

    // ---- folded steps ----

    /// Finds runs of tool and reasoning rows. A run that is still growing stays open.
    pub(crate) fn regroup(&mut self, cx: &mut Context<Self>) {
        let rows = self.transcript.rows();
        let step = |row: &Row| matches!(row.kind, RowKind::Tool(_) | RowKind::Reasoning { .. });
        let mut groups = Vec::new();
        let mut at = 0;
        while at < rows.len() {
            let start = at;
            while at < rows.len() && step(&rows[at]) {
                at += 1;
            }
            let live = self.transcript.running() && at == rows.len();
            if at - start >= 2 && !live {
                groups.push(Span { start, len: at - start, key: rows[start].id });
            }
            at = at.max(start + 1);
        }
        if groups == self.groups {
            return;
        }
        let known: HashMap<RowId, usize> = self.groups.iter().map(|g| (g.key, g.len)).collect();
        let changed: Vec<_> =
            groups.iter().filter(|g| known.get(&g.key) != Some(&g.len)).map(|g| g.start..g.start + g.len).collect();
        let gone = self.groups.iter().any(|old| !groups.iter().any(|g| g.key == old.key));
        self.groups = groups;
        self.scroller.update(cx, |list, cx| {
            if gone {
                list.remeasure(cx);
            }
            for range in changed {
                list.remeasure_items(range, cx);
            }
        });
    }

    pub(crate) fn group_at(&self, ix: usize) -> Option<Group> {
        let at = self.groups.partition_point(|g| g.start + g.len <= ix);
        let span = self.groups.get(at).filter(|g| g.start <= ix)?;
        let mut group = Group {
            start: span.start,
            len: span.len,
            key: span.key,
            open: self.open_groups.contains(&span.key),
            tools: 0,
            failed: 0,
            seconds: 0.,
        };
        if span.start == ix {
            for row in &self.transcript.rows()[span.start..span.start + span.len] {
                if let RowKind::Tool(tool) = &row.kind {
                    group.tools += 1;
                    group.failed += (tool.status == ToolStatus::Error) as usize;
                    group.seconds += tool.duration_s.unwrap_or_default();
                }
            }
        }
        Some(group)
    }

    pub(crate) fn toggle_group(&mut self, key: RowId, cx: &mut Context<Self>) {
        flip(&mut self.open_groups, key);
        if let Some(span) = self.groups.iter().find(|g| g.key == key).copied() {
            self.scroller.update(cx, |list, cx| list.remeasure_items(span.start..span.start + span.len, cx));
        }
        cx.notify();
    }

    /// Called while a row is drawn. Its formulas get the new width in the next draw.
    pub(crate) fn set_column(&mut self, width: f32, cx: &mut Context<Self>) {
        if self.column != width {
            self.column = width;
            let this = cx.entity();
            cx.defer(move |cx| this.update(cx, |_, cx| cx.notify()));
        }
    }

    pub(crate) fn toggle(&mut self, id: RowId, cx: &mut Context<Self>) {
        flip(&mut self.open_rows, id);
        self.remeasure(id, cx);
    }

    fn remeasure(&mut self, id: RowId, cx: &mut Context<Self>) {
        if let Some(ix) = self.transcript.rows().iter().position(|r| r.id == id) {
            self.scroller.update(cx, |list, cx| list.remeasure_items(ix..ix + 1, cx));
        }
        cx.notify();
    }

    /// The whole output of a tool. The server sends long ones cut.
    pub(crate) fn show_all(&mut self, id: RowId, window: &mut Window, cx: &mut Context<Self>) {
        self.full_rows.insert(id);
        self.remeasure(id, cx);
        let cut = self.transcript.rows().iter().find(|r| r.id == id).and_then(|r| match &r.kind {
            RowKind::Tool(tool) => tool.truncated_row,
            _ => None,
        });
        let (Some(row), Some(key)) = (cut, self.key.clone()) else { return };
        let client = self.client(cx);
        cx.spawn_in(window, async move |this, cx| {
            let full = client.message(&key, row).await;
            let _ = this.update_in(cx, |this, window, cx| match full {
                Ok(full) => {
                    let changes = this.transcript.fill_row(&full);
                    this.apply_changes(changes, cx);
                    this.remeasure(id, cx);
                }
                Err(error) => toast(&error, t("err.load_chat"), window, cx),
            });
        })
        .detach();
    }

    // ---- what rows need while they are drawn ----

    pub(crate) fn on_row_visible(&mut self, ix: usize, _: &mut Window, cx: &mut Context<Self>) {
        if ix < LOAD_AHEAD && self.older.is_some() && !self.loading_older {
            let this = cx.entity();
            cx.defer(move |cx| this.update(cx, |this, cx| this.load_older(cx)));
        }
    }

    pub(crate) fn markdown_state(&mut self, id: RowId, text: &str, cx: &mut Context<Self>) -> Entity<TextViewState> {
        self.parsed_state(id, (text.len(), false), || text.into(), cx)
    }

    /// An answer with its files and formulas. Looking for them takes a while in a long one, so it is only done when the
    /// text is new.
    pub(crate) fn answer_state(
        &mut self,
        id: RowId,
        text: &str,
        streaming: bool,
        cx: &mut Context<Self>,
    ) -> Entity<TextViewState> {
        fn formulas(text: &str, streaming: bool) -> Cow<'_, str> {
            with_math(text, streaming, &mut |tex, own| drawing(tex, own).is_some())
        }
        let shown = || match with_media(text, streaming) {
            Cow::Borrowed(text) => formulas(text, streaming),
            Cow::Owned(text) => formulas(&text, streaming).into_owned().into(),
        };
        self.parsed_state(id, (text.len(), streaming), shown, cx)
    }

    fn parsed_state<'a>(
        &mut self,
        id: RowId,
        seen: (usize, bool),
        text: impl FnOnce() -> Cow<'a, str>,
        cx: &mut Context<Self>,
    ) -> Entity<TextViewState> {
        self.tick += 1;
        let tick = self.tick;
        let dirty = self.dirty.remove(&id);
        if let Some(parsed) = self.parsed.get_mut(&id) {
            parsed.used = tick;
            if parsed.seen != seen || dirty {
                parsed.seen = seen;
                parsed.state.update(cx, |state, cx| state.set_text(&text(), cx));
            }
            return parsed.state.clone();
        }
        if self.parsed.len() >= KEEP_PARSED * 2 {
            let mut used: Vec<_> = self.parsed.values().map(|p| p.used).collect();
            used.sort_unstable();
            let oldest = used[used.len() - KEEP_PARSED];
            self.parsed.retain(|_, p| p.used >= oldest);
        }
        let state = cx.new(|cx| TextViewState::markdown(&text(), cx));
        self.parsed.insert(id, Parsed { state: state.clone(), seen, used: tick });
        state
    }

    /// The user's own words, shown exactly as typed.
    pub(crate) fn plain_text(&mut self, id: RowId, text: &str, cx: &mut Context<Self>) -> Entity<TextViewState> {
        if let Some(parsed) = self.parsed.get_mut(&id)
            && !self.dirty.contains(&id)
        {
            self.tick += 1;
            parsed.used = self.tick;
            return parsed.state.clone();
        }
        self.markdown_state(id, &escape_markdown(text), cx)
    }

    pub(crate) fn is_last_of_turn(&self, ix: usize) -> bool {
        let rest = &self.transcript.rows()[ix + 1..];
        let aside = |row: &Row| match &row.kind {
            RowKind::Notice { .. } | RowKind::Error(_) | RowKind::Stopped => true,
            // Nobody knows whether it became a part of the turn.
            RowKind::User(user) => user.steer && matches!(user.delivery, Delivery::Failed(_)),
            _ => false,
        };
        match rest.iter().find(|row| !aside(row)) {
            Some(next) => matches!(&next.kind, RowKind::User(user) if !user.steer),
            None => !self.transcript.running(),
        }
    }

    /// Everything the agent said in the turn that ends at `ix`.
    pub(crate) fn answer_text(&self, ix: usize) -> String {
        let rows = &self.transcript.rows()[..=ix];
        let start = rows.iter().rposition(|r| matches!(r.kind, RowKind::User(_))).map_or(0, |at| at + 1);
        let parts: Vec<_> = rows[start..]
            .iter()
            .filter_map(|r| match &r.kind {
                RowKind::Text { markdown, .. } => Some(without_edges(markdown)),
                _ => None,
            })
            .collect();
        parts.join("\n\n")
    }

    /// A decoded picture, or `None` while it loads or waits for others. `row` is that of an answer.
    pub(crate) fn image(
        &mut self,
        row: Option<RowId>,
        reference: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Arc<RenderImage>> {
        let file = (row, reference.to_owned());
        match self.pictures.get_mut(&file) {
            Some(Picture::Ready(image, used)) => {
                *used = self.picture_tick;
                return Some(image.clone());
            }
            Some(_) => return None,
            None => {}
        }
        let loading = self.pictures.values().filter(|picture| matches!(picture, Picture::Loading));
        if loading.count() >= LOAD_PICTURES {
            // The next draw asks again. There is one as soon as a picture is here.
            return None;
        }
        self.drop_old_pictures(window, cx);
        self.pictures.insert(file.clone(), Picture::Loading);
        let (client, profile) = (self.client(cx), self.profile.clone());
        let session = row.and_then(|_| self.session());
        cx.spawn(async move |this, cx| {
            let source = file.1.clone();
            let read = async move {
                let bytes = match source.starts_with("data:") {
                    true => bytes_of(&client, &profile, &source).await.map(Some),
                    false => client.picture(&profile, session.as_deref(), &source).await,
                };
                bytes.ok().map(|bytes| decode(&bytes?))
            };
            let picture = cx.background_spawn(read).await;
            let _ = this.update(cx, |this, cx| {
                this.keep_picture(file, picture);
                // The row grew, wherever it is.
                this.scroller.update(cx, |list, cx| list.remeasure(cx));
                cx.notify();
            });
        })
        .detach();
        None
    }

    /// The stored id of this chat, once it has one.
    pub(crate) fn session(&self) -> Option<String> {
        self.key.as_ref().map(|key| key.id.clone())
    }

    /// `None` when the file did not come, `Some(None)` when it cannot be shown.
    fn keep_picture(&mut self, file: FileKey, image: Option<Option<Arc<RenderImage>>>) {
        let picture = match image {
            Some(Some(image)) => Picture::Ready(image, self.picture_tick),
            Some(None) => Picture::Unknown,
            None => Picture::Failed,
        };
        self.pictures.insert(file, picture);
    }

    /// What did not come is asked for once more, as the server may have it now or be back.
    fn forget_failed(&mut self, cx: &mut Context<Self>) {
        self.pictures.retain(|_, picture| !matches!(picture, Picture::Failed));
        self.unsaved.clear();
        cx.notify();
    }

    fn drop_old_pictures(&mut self, window: &mut Window, cx: &mut App) {
        // Pictures sent from here are drawn from the server once the message is stored there.
        let chips = self.transcript.rows().iter().filter_map(|row| match &row.kind {
            RowKind::User(user) => Some(&user.attachments),
            _ => None,
        });
        let drawn: HashSet<&String> = chips.flatten().map(|chip| &chip.reference).collect();
        let done = |(_, name): &&FileKey| name.starts_with("local:") && !drawn.contains(name);
        let done: Vec<FileKey> = self.pictures.keys().filter(done).cloned().collect();
        for name in done {
            if let Some(Picture::Ready(image, _)) = self.pictures.remove(&name) {
                cx.drop_image(image, Some(window));
            }
        }
        loop {
            let ready = self.pictures.iter().filter_map(|(file, picture)| match picture {
                // The only copy of a picture that is not on the server yet.
                Picture::Ready(_, used) if !file.1.starts_with("local:") => Some((*used, file)),
                _ => None,
            });
            let (count, oldest) = ready.fold((0, None), |(count, oldest): (usize, Option<(u64, &FileKey)>), next| {
                (count + 1, Some(oldest.map_or(next, |old| old.min(next))))
            });
            // One of the last draw would be asked for again at once, and push out the next one.
            let unseen = |used: u64| used + 1 < self.picture_tick;
            let Some((_, name)) = oldest.filter(|(used, _)| count >= KEEP_PICTURES && unseen(*used)) else { return };
            let name = name.clone();
            if let Some(Picture::Ready(image, _)) = self.pictures.remove(&name) {
                cx.drop_image(image, Some(window));
            }
        }
    }

    /// Frees picture memory of a chat that leaves the screen for good.
    pub fn release(&mut self, window: &mut Window, cx: &mut App) {
        for (_, picture) in self.pictures.drain() {
            if let Picture::Ready(image, _) = picture {
                cx.drop_image(image, Some(window));
            }
        }
    }

    // ---- sending ----

    fn on_composer(
        &mut self,
        _: &Entity<Composer>,
        event: &ComposerEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            ComposerEvent::Submit { text, files, queue } => {
                self.submit(text.clone(), files.clone(), *queue, window, cx);
            }
            ComposerEvent::Stop => self.stop(window, cx),
            ComposerEvent::PickModel { press } => {
                // The press of this click closed the menu a moment ago.
                if self.menu_closed.take().is_none_or(|at| Some(at) != *press) {
                    self.toggle_model_menu(window, cx);
                }
            }
            ComposerEvent::Changed => self.save_draft(cx),
            ComposerEvent::Recall => self.recall(window, cx),
        }
    }

    /// An approved plugin sends exactly the displayed message. Never take the
    /// editor contents, run a local command or interrupt a running turn.
    pub(crate) fn send_plugin(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.read_only || !self.visible || self.loading || !self.transcript.prompts().is_empty() {
            return false;
        }
        let mode = if self.running() { Mode::Queue } else { Mode::Now };
        self.send(Outgoing::text(text, mode), window, cx);
        true
    }

    fn submit(
        &mut self,
        text: String,
        files: Vec<LocalFile>,
        queue: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.note = None;
        if files.is_empty() && self.slash(&text, window, cx) {
            return;
        }
        let waiting = !self.transcript.prompts().is_empty();
        // During a load the server may be a turn ahead of the screen, so nothing is aimed at "the" turn.
        let aim = self.running() && !queue && !waiting && !self.loading;
        if aim && files.is_empty() && self.busy_mode != "queue" {
            let mode = if self.busy_mode == "steer" { Mode::Steer } else { Mode::Redirect };
            self.send(Outgoing::text(text, mode), window, cx);
            return;
        }
        let mode = match self.running() {
            false => Mode::Now,
            true if queue || waiting || self.busy_mode != "interrupt" => Mode::Queue,
            true => Mode::Interrupt,
        };
        let mut outgoing = Outgoing::text(text, mode);
        outgoing.files = files;
        self.send(outgoing, window, cx);
    }

    fn send(&mut self, mut outgoing: Outgoing, window: &mut Window, cx: &mut Context<Self>) {
        let message = &mut outgoing.message;
        let pictures = outgoing.files.iter().any(LocalFile::is_image) || message.stored.iter().any(|chip| chip.image);
        if message.text.trim().is_empty() && pictures {
            // Kept in the message: sending it again must send the same words.
            message.text = t("composer.image_only").to_owned();
        }
        let on_its_way = |other: &Outgoing| other.failed.is_none() && !other.message.mode.corrects();
        match message.mode {
            Mode::Interrupt => message.interrupts = self.running_admission(),
            // The answer to the one before it will be running by then.
            Mode::Now if self.outbox.iter().any(on_its_way) => message.mode = Mode::Queue,
            Mode::Steer | Mode::Redirect => message.mark = self.transcript.mark(&message.text),
            _ => {}
        }
        let id = message.id.clone();
        self.outbox.push(outgoing);
        self.deliver(&id, window, cx);
        self.focus(window, cx);
    }

    /// Sends again under the same id, so the server cannot take it twice.
    pub(crate) fn resend(&mut self, submission: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(message) = self.failed(submission).map(|outgoing| outgoing.message) else { return };
        if !message.lost.is_empty() {
            // Without its files it is not the same message.
            self.take_back(submission, window, cx);
        } else if message.mode.corrects() && !self.running() {
            self.send_as_prompt(submission, window, cx);
        } else {
            self.deliver(submission, window, cx);
        }
    }

    fn failed(&self, id: &str) -> Option<Outgoing> {
        self.outbox.iter().find(|outgoing| outgoing.message.id == id && outgoing.failed.is_some()).cloned()
    }

    /// Gives a message that could not be sent back to the message box.
    pub(crate) fn take_back(&mut self, submission: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Outgoing { message, files: local, .. }) = self.failed(submission) else { return };
        let (client, profile, id) = (self.client(cx), self.profile.clone(), submission.to_owned());
        cx.spawn_in(window, async move |this, cx| {
            let stored = message.stored.clone();
            let typed = cx.background_spawn(async move {
                let (mut files, mut lines, mut missing) = (Vec::new(), String::new(), Vec::new());
                for chip in stored {
                    match as_typed(&client, &profile, std::slice::from_ref(&chip)).await {
                        Ok((file, line)) => {
                            files.extend(file);
                            lines.push_str(&line);
                        }
                        // A picture goes with the chat that had it. The words do not have to.
                        Err(Error::Http { status: 404, .. }) => missing.push(chip.name),
                        Err(error) => return Err(error),
                    }
                }
                Ok((files, lines, missing))
            });
            let typed = typed.await;
            let _ = this.update_in(cx, |this, window, cx| match typed {
                Ok((mut files, lines, missing)) if this.failed(&id).is_some() => {
                    if !missing.is_empty() {
                        let line = ta("thread.files_lost", missing.join(", "));
                        window.push_notification(Notification::warning(line), cx);
                    }
                    let changes = this.transcript.local_remove(&id);
                    this.apply_changes(changes, cx);
                    files.extend(local);
                    let text = lines + message.shown();
                    this.composer.update(cx, |c, cx| c.restore(&text, files, window, cx));
                    this.forget_sent(&id, cx);
                    this.focus(window, cx);
                }
                Ok(_) => {}
                Err(error) => toast(&error, t("error.title"), window, cx),
            });
        })
        .detach();
    }

    /// Sends a message of the outbox, for the first time or again.
    fn deliver(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(outgoing) = self.outgoing(id) else { return };
        outgoing.failed = None;
        let outgoing = outgoing.clone();
        self.draw_sending(&outgoing, cx);
        self.scroller.update(cx, |list, cx| list.scroll_to_end(cx));
        if outgoing.message.mode.corrects() {
            self.deliver_correction(outgoing.message, window, cx);
        } else {
            self.deliver_prompt(outgoing, window, cx);
        }
        // Not later: a new chat that is opened now must not show these words again.
        self.keep(cx);
    }

    fn deliver_prompt(&mut self, outgoing: Outgoing, window: &mut Window, cx: &mut Context<Self>) {
        let message = &outgoing.message;
        let id = message.id.clone();
        let mut submit = Submit {
            text: message.text.clone(),
            submission_id: id.clone(),
            attachments: Vec::new(),
            mode: message.submit_mode(),
            goal_resume: message.goal.clone(),
        };
        let client = self.client(cx);
        let ensure = self.ensure_session(window, cx);
        // In the order they were typed, however long the files of one take.
        let (done, sent) = oneshot::channel::<()>();
        let before = self.last_sent.replace(sent);
        cx.spawn_in(window, async move |this, cx| {
            let sent = async {
                let key = ensure.await?;
                if let Some(before) = before {
                    let _ = before.await;
                }
                // Encoding a large file takes long enough to stop the window.
                let (uploader, to) = (client.clone(), key.clone());
                let upload = cx.background_spawn(async move { outgoing.upload(&uploader, &to).await });
                submit.attachments = upload.await?;
                client.submit(&key, submit).await
            };
            let result: Result<_, Error> = sent.await;
            drop(done);
            let _ = this.update_in(cx, |this, window, cx| match result {
                Ok(_) => this.forget_sent(&id, cx),
                // Only the answer was lost.
                Err(_) if this.transcript.delivered(&id) => this.forget_sent(&id, cx),
                Err(error) => {
                    if error.reason() == "session_busy"
                        && let Some(outgoing) = this.outgoing(&id)
                    {
                        // Refused for good under this kind. Next time it waits for its turn.
                        outgoing.message.mode = Mode::Queue;
                    }
                    this.fail(&id, not_sent(&error), window, cx);
                }
            });
        })
        .detach();
    }

    /// Text typed while an answer runs changes that answer. The server cannot tell a second try from new words,
    /// so that is up to the user.
    fn deliver_correction(&mut self, message: Message, window: &mut Window, cx: &mut Context<Self>) {
        let Some(key) = self.key.clone() else { return };
        let client = self.client(cx);
        cx.spawn_in(window, async move |this, cx| {
            let Message { id, text, mode, .. } = message;
            let result = match mode {
                Mode::Steer => client.steer(&key, &text).await,
                _ => client.redirect(&key, &text).await,
            };
            let _ = this.update_in(cx, |this, window, cx| {
                if this.outgoing(&id).is_none() {
                    return; // Its stored row came first.
                }
                let error = match result {
                    Ok(stored) => {
                        let changes = this.transcript.local_steered(&id, stored);
                        this.apply_changes(changes, cx);
                        return this.forget_sent(&id, cx);
                    }
                    Err(error) => error,
                };
                match refused(&error) {
                    Refused::TooLate => this.send_as_prompt(&id, window, cx),
                    Refused::Unknown => this.fail(&id, t("thread.maybe_sent").to_owned(), window, cx),
                    Refused::NotSent => this.fail(&id, not_sent(&error), window, cx),
                }
            });
        })
        .detach();
    }

    /// The answer that these words were for is over: an ordinary message then.
    fn send_as_prompt(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let mode = if self.running() { Mode::Queue } else { Mode::Now };
        let Some(outgoing) = self.outgoing(id) else { return };
        outgoing.message.mode = mode;
        let changes = self.transcript.local_remove(id);
        self.apply_changes(changes, cx);
        self.deliver(id, window, cx);
    }

    fn draw_sending(&mut self, outgoing: &Outgoing, cx: &mut Context<Self>) {
        let Outgoing { message, files, .. } = outgoing;
        if message.mode.corrects() {
            let changes = self.transcript.local_steer(&message.id, &message.text);
            self.apply_changes(changes, cx);
            return;
        }
        let chips = files.iter().enumerate().map(|(n, file)| AttachmentChip {
            name: file.name.clone(),
            image: file.is_image(),
            // Two pasted pictures have the same name.
            reference: format!("local:{}:{n}", message.id),
        });
        let chips = message.stored.iter().cloned().chain(chips).collect::<Vec<_>>();
        for (chip, file) in chips[message.stored.len()..].iter().zip(files) {
            let picture = (None, chip.reference.clone());
            if chip.image && !self.pictures.contains_key(&picture) {
                self.pictures.insert(picture.clone(), Picture::Loading);
                let (name, bytes) = (picture, file.bytes.clone());
                cx.spawn(async move |this, cx| {
                    let picture = cx.background_spawn(async move { Some(decode(&bytes)) }).await;
                    let _ = this.update(cx, |this, cx| {
                        this.keep_picture(name, picture);
                        this.scroller.update(cx, |list, cx| list.remeasure(cx));
                        cx.notify();
                    });
                })
                .detach();
            }
        }
        let changes = self.transcript.local_send(&message.id, message.shown(), chips);
        self.apply_changes(changes, cx);
        cx.notify();
    }

    /// The session of this chat, created on first use.
    fn ensure_session(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Making {
        if let Some(key) = self.key.clone() {
            return Task::ready(Ok(key)).shared();
        }
        if let Some(making) = &self.making {
            return making.clone();
        }
        let again = std::mem::replace(&mut self.asked_to_create, true);
        if !again {
            (self.creating.model, self.creating.provider) = self.picks.model.shown.clone().unzip();
            self.creating.reasoning = self.picks.effort.shown.clone();
            self.creating.service_tier = self.picks.fast.map(tier);
        }
        let (client, new) = (self.client(cx), self.creating.clone());
        let task = cx.spawn_in(window, async move |this, cx| {
            let opened = match client.create(new.clone()).await {
                Ok(opened) => opened,
                Err(error) => {
                    let _ = this.update(cx, |this, _| {
                        this.making = None;
                        // A clear no: the next try is a new request.
                        if !error.is_transient() && this.creating == new {
                            this.creating = NewSession::new(this.profile.clone());
                            this.asked_to_create = false;
                        }
                    });
                    return Err(error);
                }
            };
            let key = opened.key.clone();
            let _ = this.update_in(cx, |this, window, cx| {
                this.making = None;
                if this.key.is_some() {
                    return;
                }
                this.transcript.load(Vec::new(), &opened.snapshot, &opened.replay);
                this.phase = Phase::Ready;
                this.adopt(key, cx);
                this.apply_changes(vec![Change::Reset], cx);
                // Loading cleared the bubbles of the messages that wait for this session.
                this.redraw_unsent(cx);
                this.late_picks(&new, window, cx);
                this.sync_composer(cx);
                // An earlier try may have made the chat, and its first turn may be over already.
                if again {
                    this.load(window, cx);
                }
            });
            Ok(opened.key)
        });
        let making = task.shared();
        self.making = Some(making.clone());
        making
    }

    /// Choices made after the first try to create the session, which had to go on unchanged.
    fn late_picks(&mut self, made: &NewSession, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((model, provider)) = self.picks.model.shown.clone()
            && (Some(&model), Some(&provider)) != (made.model.as_ref(), made.provider.as_ref())
        {
            self.set_model(model, provider, None, window, cx);
        }
        if let Some(effort) = self.picks.effort.shown.clone().filter(|effort| Some(effort) != made.reasoning.as_ref()) {
            self.set_effort(effort, window, cx);
        }
        match self.picks.fast {
            Some(fast) if Some(tier(fast)) != made.service_tier => self.set_fast(fast, window, cx),
            Some(fast) => (self.fast, self.picks.fast) = (fast, None),
            None => {}
        }
    }

    pub fn stop(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(key) = self.key.clone().filter(|_| self.running() && !self.stopping) else { return };
        self.stopping = true;
        self.transcript.set_stopping(true);
        self.sync_composer(cx);
        let client = self.client(cx);
        cx.spawn_in(window, async move |this, cx| {
            let result = client.interrupt(&key, true).await;
            let _ = this.update_in(cx, |this, window, cx| {
                if let Err(error) = result {
                    this.stopping = false;
                    this.transcript.set_stopping(false);
                    this.sync_composer(cx);
                    if this.running() {
                        toast(&error, t("err.stop_failed"), window, cx);
                    }
                }
            });
        })
        .detach();
    }

    fn running_admission(&self) -> Option<String> {
        let started = |row: &&Value| row["status"] == "started" && row["steering"] != true;
        self.transcript.info().pending.iter().find(started).and_then(|row| text_of(&row["admission_id"]))
    }

    fn recall(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let last = self.transcript.rows().iter().rev().find_map(|r| match &r.kind {
            RowKind::User(user) if !user.steer => Some(user.text.clone()),
            _ => None,
        });
        if let Some(text) = last {
            self.composer.update(cx, |composer, cx| composer.set_text(&text, window, cx));
        }
    }

    // ---- slash commands ----

    /// `true` when the text was a command and is dealt with.
    fn slash(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let trimmed = text.trim();
        let (name, rest) = trimmed.split_once(char::is_whitespace).unwrap_or((trimmed, ""));
        let rest = rest.trim().to_owned();
        if !name.starts_with('/') || name.len() < 2 || name[1..].contains('/') {
            return false;
        }
        let catalog = self.server.read(cx).commands.get(&self.profile).cloned().unwrap_or_default();
        let name = name.to_lowercase();
        let known = catalog.iter().find(|c| c.name == name || c.aliases.contains(&name));
        let name = known.map_or(name, |c| c.name.clone());
        match name.as_str() {
            "/new" | "/clear" => cx.emit(ChatEvent::New),
            "/model" => self.toggle_model_menu(window, cx),
            "/undo" => self.undo(window, cx),
            "/retry" => self.regenerate(window, cx),
            "/compress" | "/compact" => self.ask_compress(window, cx),
            "/branch" => self.branch(None, window, cx),
            "/stop" => self.stop(window, cx),
            "/skin" => {
                let said = theme::command(&rest, cx);
                self.show_note(&said, cx);
            }
            "/queue" if !rest.is_empty() => {
                let mode = if self.running() { Mode::Queue } else { Mode::Now };
                self.send(Outgoing::text(rest, mode), window, cx);
            }
            // Whatever Enter does during an answer: this command says it.
            "/steer" if !rest.is_empty() && self.running() => {
                self.send(Outgoing::text(rest, Mode::Steer), window, cx);
            }
            _ => self.run_slash(trimmed.to_owned(), 0, window, cx),
        }
        self.save_draft(cx);
        true
    }

    fn run_slash(&mut self, command: String, depth: u8, window: &mut Window, cx: &mut Context<Self>) {
        self.hold(&command, cx);
        let client = self.client(cx);
        let ensure = self.ensure_session(window, cx);
        cx.spawn_in(window, async move |this, cx| {
            let result = async { client.slash_exec(&ensure.await?, &command).await }.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.let_go(&command);
                this.on_slash(command, depth, result, window, cx);
                this.keep(cx);
            });
        })
        .detach();
    }

    fn on_slash(
        &mut self,
        command: String,
        depth: u8,
        result: Result<SlashResult, Error>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(SlashResult::Output(output)) => self.show_note(&output, cx),
            Ok(SlashResult::Submit { text, display, notice, goal_resume }) => {
                if let Some(notice) = notice {
                    window.push_notification(Notification::info(notice), cx);
                }
                let mode = if self.running() { Mode::Queue } else { Mode::Now };
                let mut outgoing = Outgoing::text(text, mode);
                outgoing.message.display = Some(display).filter(|display| !display.is_empty());
                outgoing.message.goal = goal_resume;
                self.send(outgoing, window, cx);
            }
            Ok(SlashResult::Prefill(text)) => {
                self.composer.update(cx, |c, cx| c.restore(&text, Vec::new(), window, cx));
            }
            Ok(SlashResult::Alias(target)) if depth < 3 => {
                if !self.slash(&target, window, cx) {
                    self.run_slash(target, depth + 1, window, cx);
                }
            }
            Ok(SlashResult::Alias(_)) => {}
            Err(error) => {
                self.composer.update(cx, |c, cx| c.restore(&command, Vec::new(), window, cx));
                if error.reason() == "unsupported_command" {
                    window.push_notification(Notification::warning(t("slash.none")), cx);
                } else {
                    toast(&error, t("error.title"), window, cx);
                }
            }
        }
    }

    fn show_note(&mut self, output: &str, cx: &mut Context<Self>) {
        let output = strip_ansi(output);
        self.note = Some(cx.new(|cx| TextViewState::markdown(&keep_lines(output.trim()), cx)));
        cx.notify();
    }

    // ---- edits ----

    fn last_user(&self) -> Option<(i64, UserRow)> {
        let (id, user) = self.transcript.rows().iter().rev().find_map(|r| match &r.kind {
            RowKind::User(user) if !user.steer => Some((r.id, user)),
            _ => None,
        })?;
        Some((self.transcript.stored_id(id)?, user.clone()))
    }

    /// Takes back everything from the user message `row` on. `known` are the user rows that were there
    /// when the user decided it: the server refuses if it has a newer one. `words` are what the user gets back or sends
    /// afterwards. `then` is told whether the server took the messages back.
    fn rewind(
        &mut self,
        row: i64,
        known: HashSet<i64>,
        words: String,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, bool, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let Some(key) = self.key.clone().filter(|_| self.rewinding == 0) else { return then(self, false, window, cx) };
        self.hold(&words, cx);
        let then = move |this: &mut Self, done: bool, window: &mut Window, cx: &mut Context<Self>| {
            this.let_go(&words);
            then(this, done, window, cx);
            this.keep(cx);
        };
        self.read_id += 1;
        self.rewinding += 1;
        let (client, read_id) = (self.client(cx), self.read_id);
        cx.spawn_in(window, async move |this, cx| {
            if let Err(error) = client.rewind(&key, row, &known).await {
                let _ = this.update_in(cx, |this, window, cx| {
                    this.rewinding -= 1;
                    then(this, false, window, cx);
                    toast(&error, t("error.title"), window, cx);
                    if error.reason() == "revision_conflict" {
                        this.load(window, cx);
                    }
                });
                return;
            }
            let page = client.messages(&key, None).await;
            let _ = this.update_in(cx, |this, window, cx| {
                match page {
                    Ok(page) if this.read_id == read_id => {
                        this.older = page.next;
                        let snapshot = this.snapshot();
                        let changes = this.transcript.load(page.rows, &snapshot, &[]);
                        this.apply_changes(changes, cx);
                        this.redraw_unsent(cx);
                        this.look_up_tasks(cx);
                        then(this, true, window, cx);
                    }
                    // The rows are gone on the server, so what replaces them must go on in any case.
                    _ => {
                        then(this, true, window, cx);
                        this.load(window, cx);
                    }
                }
                this.rewinding -= 1;
            });
        })
        .detach();
    }

    /// What `Transcript::load` needs to keep the header of an idle chat.
    fn snapshot(&self) -> Value {
        let info = self.transcript.info();
        json!({ "running": false, "execution_generation": info.execution_generation, "info": {
            "model": info.model, "provider": info.provider, "reasoning_effort": info.reasoning_effort,
            "title": info.title, "cwd": info.cwd,
        }})
    }

    /// A new message in place of one that had these attachments.
    fn send_with(&mut self, text: String, stored: Vec<AttachmentChip>, window: &mut Window, cx: &mut Context<Self>) {
        let mut outgoing = Outgoing::text(text, Mode::Now);
        outgoing.message.stored = stored;
        self.send(outgoing, window, cx);
    }

    /// Takes the last message back into the message box, with its attachments.
    fn undo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((row, user)) = self.last_user() else { return };
        let (client, profile, known) = (self.client(cx), self.profile.clone(), self.transcript.user_rows());
        cx.spawn_in(window, async move |this, cx| {
            let chips = user.attachments;
            let typed = cx.background_spawn(async move { as_typed(&client, &profile, &chips).await }).await;
            let _ = this.update_in(cx, |this, window, cx| match typed {
                Ok((files, lines)) => {
                    let text = lines + &user.text;
                    this.rewind(row, known, text.clone(), window, cx, move |this, done, window, cx| {
                        if done {
                            this.composer.update(cx, |c, cx| c.restore(&text, files, window, cx));
                        }
                    });
                }
                // Nothing is taken back yet.
                Err(error) => toast(&error, t("error.title"), window, cx),
            });
        })
        .detach();
    }

    pub(crate) fn regenerate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.running() {
            return;
        }
        if let Some((row, UserRow { text, attachments: stored, .. })) = self.last_user() {
            let known = self.transcript.user_rows();
            self.rewind(row, known, text.clone(), window, cx, move |this, done, window, cx| {
                if done {
                    this.send_with(text, stored, window, cx);
                }
            });
        } else {
            // The server did not store the failed turn, so there is nothing to take back.
            let last = self.transcript.rows().iter().rev().find_map(|row| match &row.kind {
                RowKind::User(user) if !user.steer => Some((row.id, user.clone())),
                _ => None,
            });
            if let Some((id, user)) = last
                && self.transcript.is_unsaved(id)
            {
                if user.attachments.is_empty() {
                    self.send(Outgoing::text(user.text, Mode::Now), window, cx);
                    return;
                }
                // The files went with the first try, and nobody kept them.
                self.composer.update(cx, |composer, cx| {
                    if !composer.text(cx).starts_with(&user.text) {
                        composer.restore(&user.text, Vec::new(), window, cx);
                    }
                });
                window.push_notification(Notification::warning(t("attach.again")), cx);
            }
        }
    }

    pub(crate) fn edit_message(&mut self, row: i64, user: UserRow, window: &mut Window, cx: &mut Context<Self>) {
        if self.running() {
            window.push_notification(Notification::warning(t("ctx.compact_busy")), cx);
            return;
        }
        let (this, known) = (cx.entity().downgrade(), self.transcript.user_rows());
        crate::dialogs::edit_text(
            t("edit.title"),
            t("edit.desc"),
            &user.text,
            true,
            window,
            cx,
            move |text, window, cx| {
                let (stored, known) = (user.attachments.clone(), known.clone());
                let _ = this.update(cx, |this, cx| {
                    this.rewind(row, known, text.clone(), window, cx, move |this, done, window, cx| {
                        if done {
                            this.send_with(text, stored, window, cx);
                        } else {
                            // The old message stays as it was. The new words go to the message box.
                            this.composer.update(cx, |c, cx| c.restore(&text, Vec::new(), window, cx));
                        }
                    });
                });
            },
        );
    }

    pub fn branch(&mut self, through: Option<i64>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(key) = self.key.clone() else { return };
        let client = self.client(cx);
        cx.spawn_in(window, async move |this, cx| {
            let result = client.branch(&key, through).await;
            let _ = this.update_in(cx, |_, window, cx| match result {
                Ok(key) => cx.emit(ChatEvent::Open(key)),
                Err(error) => toast(&error, t("error.title"), window, cx),
            });
        })
        .detach();
    }

    pub fn ask_compress(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.running() || self.key.is_none() {
            window.push_notification(Notification::warning(t("ctx.compact_busy")), cx);
            return;
        }
        let this = cx.entity().downgrade();
        crate::dialogs::confirm(
            t("ctx.compact"),
            t("ctx.compact_ask"),
            t("ctx.compact"),
            false,
            window,
            cx,
            move |window, cx| {
                let _ = this.update(cx, |this, cx| this.compress(window, cx));
            },
        );
    }

    fn compress(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(key) = self.key.clone() else { return };
        let client = self.client(cx);
        window.push_notification(Notification::info(t("ctx.compacting")), cx);
        cx.spawn_in(window, async move |this, cx| {
            let result = client.compress(&key).await;
            let _ = this.update_in(cx, |this, window, cx| match result {
                Ok(summary) => {
                    let line = text_of(&summary["token_line"]).or_else(|| text_of(&summary["headline"]));
                    let note = Notification::success(line.unwrap_or_else(|| t("thread.compact_done").into()));
                    window.push_notification(note, cx);
                    this.load(window, cx);
                }
                Err(error) => toast(&error, t("error.title"), window, cx),
            });
        })
        .detach();
    }

    // ---- model, effort, fast ----

    /// Model, provider, effort and fast mode as shown in the message box.
    fn model(&self, cx: &App) -> (Option<String>, Option<String>, Option<String>, bool) {
        let info = self.transcript.info();
        let defaults = self.server.read(cx).defaults.get(&self.profile).cloned().unwrap_or_default();
        let fresh = self.key.is_none();
        let (model, provider) = match &self.picks.model.shown {
            Some((model, provider)) => (Some(model.clone()), Some(provider.clone())),
            None if fresh => (defaults.model, defaults.provider),
            None => (info.model.clone().or(defaults.model), info.provider.clone().or(defaults.provider)),
        };
        let effort = self.picks.effort.shown.clone().or_else(|| info.reasoning_effort.clone()).or(defaults.effort);
        let fast = self.picks.fast.unwrap_or(if fresh { defaults.fast } else { self.fast });
        (model, provider, effort, fast)
    }

    pub fn toggle_model_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.menu.take().is_some() || self.read_only {
            cx.notify();
            return;
        }
        let (model, provider, effort, fast) = self.model(cx);
        let pick = Pick { model, provider, effort, fast };
        let (server, profile) = (self.server.clone(), self.profile.clone());
        let menu = cx.new(|cx| ModelMenu::new(server, profile, pick, window, cx));
        let subscription = cx.subscribe_in(&menu, window, |this, _, event, window, cx| match event {
            ModelMenuEvent::Model { model, provider } => {
                this.set_model(model.clone(), provider.clone(), None, window, cx);
            }
            ModelMenuEvent::Effort(effort) => this.set_effort(effort.clone(), window, cx),
            ModelMenuEvent::Fast(fast) => this.set_fast(*fast, window, cx),
            ModelMenuEvent::Dismiss { press } => {
                this.menu = None;
                this.menu_closed = *press;
                this.focus(window, cx);
                cx.notify();
            }
        });
        self.menu = Some((menu, subscription));
        cx.notify();
    }

    fn set_model(
        &mut self,
        model: String,
        provider: String,
        confirm: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let choice = self.picks.model.choose((model.clone(), provider.clone()));
        self.sync_composer(cx);
        let Some(key) = self.key.clone() else { return };
        let client = self.client(cx);
        cx.spawn_in(window, async move |this, cx| {
            let result = client.set_model(&key, &model, &provider, confirm.as_deref()).await;
            let _ = this.update_in(cx, |this, window, cx| {
                match result {
                    Ok(Applied::Confirm { token, message }) => {
                        if this.picks.model.refuse(choice) {
                            this.confirm_model(model, provider, token, message, window, cx);
                        }
                    }
                    Ok(applied) => {
                        if applied == Applied::NextTurn {
                            let text = ta("model.deferred", ui::model_name(&model));
                            window.push_notification(Notification::info(text), cx);
                        }
                        this.picks.model.accepted = Some((model, provider));
                    }
                    Err(error) => {
                        if this.picks.model.refuse(choice) {
                            toast(&error, t("model.failed"), window, cx);
                        }
                    }
                }
                this.sync_composer(cx);
            });
        })
        .detach();
    }

    fn confirm_model(
        &mut self,
        model: String,
        provider: String,
        token: String,
        message: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.visible {
            self.asking = Some((model, provider, token, message));
            return;
        }
        let this = cx.entity().downgrade();
        let title = ta("model.confirm", ui::model_name(&model));
        crate::dialogs::confirm(title, message, t("model.confirm_yes"), false, window, cx, move |window, cx| {
            let _ = this.update(cx, |this, cx| {
                this.set_model(model.clone(), provider.clone(), Some(token.clone()), window, cx);
            });
        });
    }

    /// A pick made during a turn asks for its confirmation when the turn ends.
    fn confirm_from_event(&mut self, payload: &Value, window: &mut Window, cx: &mut Context<Self>) {
        self.picks.model.settle();
        let model = text_of(&payload["target_model"]).or_else(|| text_of(&payload["payload"]["model"]));
        let provider = text_of(&payload["target_provider"]).or_else(|| text_of(&payload["payload"]["provider"]));
        if let (Some(model), Some(provider), Some(token)) = (model, provider, text_of(&payload["confirm"])) {
            let message = text_of(&payload["confirm_message"]).unwrap_or_default();
            self.confirm_model(model, provider, token, message, window, cx);
        }
    }

    fn set_effort(&mut self, effort: String, window: &mut Window, cx: &mut Context<Self>) {
        let choice = self.picks.effort.choose(effort.clone());
        self.sync_composer(cx);
        let Some(key) = self.key.clone() else { return };
        let client = self.client(cx);
        cx.spawn_in(window, async move |this, cx| {
            let result = client.set_reasoning(&key, &effort).await;
            let _ = this.update_in(cx, |this, window, cx| {
                match result {
                    Ok(applied) => {
                        if applied == Applied::NextTurn {
                            let text = ta("model.deferred", ui::effort_name(&effort));
                            window.push_notification(Notification::info(text), cx);
                        }
                        this.picks.effort.accepted = Some(effort);
                    }
                    Err(error) => {
                        if this.picks.effort.refuse(choice) {
                            toast(&error, t("effort.failed"), window, cx);
                        }
                    }
                }
                this.sync_composer(cx);
            });
        })
        .detach();
    }

    fn set_fast(&mut self, fast: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.picks.fast = Some(fast);
        self.sync_composer(cx);
        let Some(key) = self.key.clone() else { return };
        let (client, profile) = (self.client(cx), self.profile.clone());
        cx.spawn_in(window, async move |this, cx| {
            let value = json!(if fast { "fast" } else { "normal" });
            let result = client.set_config(&profile, Some(&key), "fast", value).await;
            let _ = this.update_in(cx, |this, window, cx| {
                match result {
                    Ok(_) => this.fast = fast,
                    Err(error) => toast(&error, t("speed.failed"), window, cx),
                }
                if this.picks.fast == Some(fast) {
                    this.picks.fast = None;
                }
                this.sync_composer(cx);
            });
        })
        .detach();
    }

    // ---- queue ----

    fn queued(&self) -> Vec<&Value> {
        let pending = self.transcript.info().pending.iter();
        pending
            .filter(|row| row["automation"] != true && row["steering"] != true && row["display_kind"] != "hidden")
            .filter(|row| matches!(row["status"].as_str(), Some("queued" | "unknown")))
            .collect()
    }

    fn queue_call<F, T>(&mut self, call: F, window: &mut Window, cx: &mut Context<Self>)
    where
        F: Future<Output = Result<T, Error>> + 'static,
        T: 'static,
    {
        cx.spawn_in(window, async move |this, cx| {
            if let Err(error) = call.await {
                let _ = this.update_in(cx, |_, window, cx| toast(&error, t("error.title"), window, cx));
            }
        })
        .detach();
    }

    /// The waiting message stays as it is until the new text is sent.
    fn edit_queued(&mut self, admission: String, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(key) = self.key.clone() else { return };
        let this = cx.entity().downgrade();
        crate::dialogs::edit_text(t("composer.queue_edit"), "", text, true, window, cx, move |text, window, cx| {
            let (key, admission) = (key.clone(), admission.clone());
            let _ = this.update(cx, |this, cx| {
                let client = this.client(cx);
                this.hold(&text, cx);
                cx.spawn_in(window, async move |this, cx| {
                    let submission = uuid::Uuid::new_v4().to_string();
                    let result = client.replace_queued(&key, &admission, &submission, &text).await;
                    let _ = this.update_in(cx, |this, window, cx| {
                        this.let_go(&text);
                        if let Err(error) = result {
                            // It started in the meantime. The new words go to the message box.
                            this.composer.update(cx, |c, cx| c.restore(&text, Vec::new(), window, cx));
                            toast(&error, t("error.title"), window, cx);
                        }
                        this.keep(cx);
                    });
                })
                .detach();
            });
        });
    }

    fn cancel_queued(&mut self, admission: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(key) = self.key.clone() else { return };
        let client = self.client(cx);
        self.queue_call(async move { client.cancel_queued(&key, &admission).await }, window, cx);
    }

    // ---- composer state, drafts ----

    pub fn sync_composer(&mut self, cx: &mut Context<Self>) {
        let (model, _, effort, fast) = self.model(cx);
        let server = self.server.read(cx);
        let status = Status {
            running: self.running(),
            stopping: self.stopping,
            waiting: !self.transcript.prompts().is_empty(),
            offline: !server.online(),
            read_only: self.read_only,
        };
        let commands = server.commands.get(&self.profile).cloned().unwrap_or_default();
        self.composer.update(cx, |composer, cx| {
            composer.set_status(status, cx);
            composer.set_model(model.as_deref().unwrap_or_default(), effort.as_deref(), fast, cx);
            if !Arc::ptr_eq(&commands, &self.commands_shown) {
                self.commands_shown = commands.clone();
                let commands = commands.iter().filter(|c| c.on_server || LOCAL_COMMANDS.contains(&c.name.as_str()));
                let commands = commands.map(|c| Command { name: c.name.clone(), description: c.description.clone() });
                composer.set_commands(Arc::new(commands.collect()), cx);
            }
        });
    }

    fn save_draft(&mut self, cx: &mut Context<Self>) {
        self.draft_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(600)).await;
            let _ = this.update(cx, |this, cx| this.flush_draft(cx));
        }));
    }

    /// Writes a draft that still waits for its pause in typing.
    pub fn flush_draft(&mut self, cx: &mut App) {
        if self.draft_task.is_some() {
            self.keep(cx);
        }
    }

    /// A new chat has a place of its own only while messages of it are on their way.
    fn slot(&self, cx: &App) -> String {
        let id = match &self.key {
            Some(key) => &key.id,
            None if self.outbox.is_empty() => NEW,
            None => &self.creating.request_id,
        };
        slot(&self.server.read(cx).id, &self.profile, id)
    }

    /// Keeps words that wait for the server where a restart finds them.
    fn hold(&mut self, words: &str, cx: &mut Context<Self>) {
        self.held_words.push(words.to_owned());
        self.keep(cx);
    }

    /// They have another place now. Call [`Self::keep`] when they are there.
    fn let_go(&mut self, words: &str) {
        if let Some(ix) = self.held_words.iter().position(|held| held == words) {
            self.held_words.remove(ix);
        }
    }

    /// What is in the box, after the words that wait for the server.
    pub fn words(&self, cx: &App) -> String {
        let typed = self.composer.read(cx).text(cx);
        self.held_words.iter().rev().fold(typed, |rest, words| match rest.is_empty() {
            true => words.clone(),
            false => format!("{words}\n{rest}"),
        })
    }

    /// Writes down what exists only here: the words in the box and the messages the server has not taken.
    pub fn keep(&mut self, cx: &mut App) {
        self.draft_task = None;
        let text = Some(self.words(cx)).filter(|text| !text.trim().is_empty());
        let create = self.key.is_none().then_some(&self.creating);
        let kept = Some(Kept::new(create, &self.outbox)).filter(|kept| !kept.is_empty());
        let now = self.slot(cx);
        let before = std::mem::replace(&mut self.kept_at, now.clone());
        let prefs = &Env::get(cx).prefs;
        if before == now && prefs.drafts.get(&now) == text.as_ref() && prefs.unsent.get(&now) == kept.as_ref() {
            return;
        }
        Env::edit(cx, |prefs| {
            prefs.drafts.remove(&before);
            prefs.unsent.remove(&before);
            match text {
                Some(text) => prefs.drafts.insert(now.clone(), text),
                None => prefs.drafts.remove(&now),
            };
            match kept {
                Some(kept) => prefs.unsent.insert(now, kept),
                None => prefs.unsent.remove(&now),
            };
        });
    }

    // ---- drawing ----

    fn render_transcript(&mut self, tk: &Tokens, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let this = cx.entity().downgrade();
        let ink = tk.text;
        MessageScroller::new("transcript", self.scroller.clone(), move |ix, window, cx| {
            this.update(cx, |this, cx| {
                if ix < this.transcript.rows().len() { this.render_row(ix, window, cx) } else { this.render_tail(cx) }
            })
            .unwrap_or_else(|_| Empty.into_any_element())
        })
        .with_row_style(StyleRefinement::default().p_0())
        .with_list_style(StyleRefinement::default().p_0())
        .with_jump_button_label(t("thread.jump"))
        .with_bottom_fade(tk.chat)
        .text_color(ink)
    }

    /// The line under the last row while the agent works.
    fn render_tail(&mut self, cx: &mut Context<Self>) -> AnyElement {
        if !self.running() {
            return div().h(px(12.)).into_any_element();
        }
        let tk = Tokens::get(cx);
        let (model, ..) = self.model(cx);
        let idle = !self.transcript.rows().iter().rev().take(8).any(|r| match &r.kind {
            RowKind::Text { streaming, .. } | RowKind::Reasoning { streaming, .. } => *streaming,
            RowKind::Tool(tool) => tool.status == ToolStatus::Running,
            _ => false,
        });
        let elapsed = self.turn_started.map(|at| at.elapsed().as_secs_f64()).unwrap_or_default();
        let waiting = !self.transcript.prompts().is_empty();
        let label = if self.stopping {
            t("composer.stop").to_owned()
        } else if waiting {
            t("row.needs_input").to_owned()
        } else if idle && elapsed > 20. {
            t("thread.waiting_slow").to_owned()
        } else if idle {
            ta("thread.waiting_model", ui::model_name(model.as_deref().unwrap_or("Hermes")))
        } else {
            t("row.working").to_owned()
        };
        h_flex()
            .w_full()
            .justify_center()
            .child(
                h_flex()
                    .w_full()
                    .max_w(rems(58.))
                    .px_4()
                    .h(px(44.))
                    .gap_2()
                    .text_size(rems(0.8))
                    .text_color(tk.text_soft2)
                    .child(if waiting {
                        ui::dot(tk.warn).into_any_element()
                    } else {
                        ui::Spinner::new(14.).color(tk.accent_text).into_any_element()
                    })
                    .child(label)
                    .when(elapsed >= 1., |d| d.child(div().text_color(tk.text_faint).child(ui::duration(elapsed)))),
            )
            .into_any_element()
    }

    fn render_landing(&self, tk: &Tokens) -> impl IntoElement + use<> {
        v_flex()
            .items_center()
            .gap_2()
            .pb_8()
            .child(ui::title(t("composer.landing_title"), 40.))
            .child(div().text_size(rems(0.875)).text_color(tk.text_soft2).child(t("composer.landing_sub")))
    }

    fn render_note(
        &self,
        state: Entity<TextViewState>,
        tk: &Tokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        div()
            .relative()
            .rounded(px(8.))
            .border_1()
            .border_color(tk.line)
            .bg(tk.card)
            .child(
                div()
                    .id("note")
                    .max_h(rems(20.))
                    .overflow_y_scroll()
                    .p_3()
                    .pr_8()
                    .text_size(rems(0.8125))
                    .line_height(relative(1.6))
                    .child(ui::text_view(&state).style(crate::rows::text_style(tk))),
            )
            .child(div().absolute().top_1().right_1().child(
                icon_button("close-note", IconName::X, t("common.close"), cx).xsmall().on_click(cx.listener(
                    |this, _, _, cx| {
                        this.note = None;
                        cx.notify();
                    },
                )),
            ))
    }

    fn render_queue(&self, tk: &Tokens, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let held = self.transcript.info().queue_held;
        let rows: Vec<_> = self.queued().into_iter().cloned().collect();
        if rows.is_empty() {
            return None;
        }
        let head = ta(if held { "composer.queued_paused" } else { "composer.queued" }, rows.len());
        let key = self.key.clone()?;
        let client = self.client(cx);
        Some(
            v_flex()
                .rounded(px(8.))
                .border_1()
                .border_color(tk.line)
                .bg(tk.card)
                .p_1()
                .text_size(rems(0.8))
                .child(h_flex().px_2().h(px(26.)).justify_between().text_color(tk.text_soft2).child(head).when(
                    held,
                    |d| {
                        let (client, key) = (client.clone(), key.clone());
                        d.child(quiet_button("resume-queue", cx).xsmall().label(t("composer.queue_resume")).on_click(
                            cx.listener(move |this, _, window, cx| {
                                let (client, key) = (client.clone(), key.clone());
                                this.queue_call(async move { client.resume_queue(&key).await }, window, cx);
                            }),
                        ))
                    },
                ))
                .children(rows.into_iter().enumerate().map(|(ix, row)| {
                    let text = text_of(&row["text"]).unwrap_or_default();
                    let admission = text_of(&row["admission_id"]).unwrap_or_default();
                    let lost = row["status"] == "unknown";
                    let generation = row["execution_generation"].as_i64().unwrap_or_default();
                    let can = |what: &str| row["controls"].as_array().is_some_and(|c| c.iter().any(|c| c == what));
                    let (steerable, editable) = (can("steer"), can("replace"));
                    let line = if lost { t("queue.lost").to_owned() } else { text.replace('\n', " ") };
                    h_flex()
                        .px_2()
                        .h(px(30.))
                        .gap_2()
                        .rounded(px(4.))
                        .hover(|d| d.bg(tk.hover))
                        .child(div().flex_1().min_w_0().truncate().when(lost, |d| d.text_color(tk.warn)).child(line))
                        .when(steerable && self.running(), |d| {
                            let (client, key, admission) = (client.clone(), key.clone(), admission.clone());
                            d.child(quiet_button(("queue-now", ix), cx).xsmall().label(t("queue.now")).on_click(
                                cx.listener(move |this, _, window, cx| {
                                    let (client, key, admission) = (client.clone(), key.clone(), admission.clone());
                                    this.queue_call(
                                        async move { client.steer_queued(&key, &admission).await },
                                        window,
                                        cx,
                                    );
                                }),
                            ))
                        })
                        .when(!lost && editable, |d| {
                            let (edited, text) = (admission.clone(), text.clone());
                            d.child(
                                icon_button(("queue-edit", ix), IconName::Pencil, t("composer.queue_edit"), cx)
                                    .xsmall()
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.edit_queued(edited.clone(), &text, window, cx);
                                    })),
                            )
                        })
                        .child({
                            let (client, key) = (client.clone(), key.clone());
                            let tip = if lost { t("queue.discard") } else { t("queue.cancel") };
                            icon_button(("queue-remove", ix), IconName::X, tip, cx).xsmall().on_click(cx.listener(
                                move |this, _, window, cx| {
                                    if lost {
                                        let (client, key, admission) = (client.clone(), key.clone(), admission.clone());
                                        this.queue_call(
                                            async move { client.discard_lost(&key, &admission, generation).await },
                                            window,
                                            cx,
                                        );
                                    } else {
                                        this.cancel_queued(admission.clone(), window, cx);
                                    }
                                },
                            ))
                        })
                })),
        )
    }

    /// Shown while the server is away. Reading and typing go on.
    fn render_offline(&self, tk: &Tokens, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let server = self.server.read(cx);
        if !server.unreachable {
            return None;
        }
        let connecting = matches!(server.state, ConnState::Connecting { .. });
        let detail = match server.client.last_error() {
            Some(error) if matches!(error.reason(), "starting" | "tls" | "incompatible" | "proxy_sign_in") => {
                explain(&error)
            }
            _ => t("conn.paused").to_owned(),
        };
        let text = if connecting { t("conn.connecting").to_owned() } else { ta("conn.unreachable", &server.label) };
        Some(
            h_flex()
                .px_3()
                .h(px(32.))
                .gap_2()
                .rounded(px(8.))
                .bg(tk.fill)
                .text_size(rems(0.78))
                .text_color(if connecting { tk.text_soft2 } else { tk.bad })
                .child(icon(IconName::WifiOff, 14.))
                .child(div().flex_none().child(text))
                .child(div().flex_1().min_w_0().truncate().text_color(tk.text_faint).child(detail))
                .child(quiet_button("reconnect", cx).xsmall().label(t("common.retry")).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.server.read(cx).client.reconnect_now();
                    },
                ))),
        )
    }

    /// The older messages of this chat could not be read, but there is something to show.
    fn render_stale(&self, tk: &Tokens, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        if !self.stale || self.loading || self.phase != Phase::Ready || !self.server.read(cx).online() {
            return None;
        }
        Some(
            h_flex()
                .px_3()
                .h(px(32.))
                .gap_2()
                .rounded(px(8.))
                .bg(tk.fill)
                .text_size(rems(0.78))
                .text_color(tk.text_soft2)
                .child(icon(IconName::CircleAlert, 14.))
                .child(div().flex_1().min_w_0().truncate().child(t("err.load_chat")))
                .child(
                    quiet_button("reload", cx)
                        .xsmall()
                        .label(t("common.retry"))
                        .on_click(cx.listener(|this, _, window, cx| this.load(window, cx))),
                ),
        )
    }

    /// The task the agent is on, from its own list.
    fn render_todo(&self, tk: &Tokens) -> Option<impl IntoElement + use<>> {
        let todos = self.transcript.todos();
        if !self.running() || todos.is_empty() {
            return None;
        }
        let done = todos.iter().filter(|t| t.status == "completed").count();
        let now = todos.iter().find(|t| t.status == "in_progress").map(|t| t.content.clone()).unwrap_or_default();
        Some(
            h_flex()
                .px_3()
                .gap_2()
                .text_size(rems(0.75))
                .text_color(tk.text_soft2)
                .child(icon(IconName::ListTodo, 14.))
                .child(div().flex_none().child(format!("{done}/{}", todos.len())))
                .child(div().min_w_0().truncate().child(now)),
        )
    }
}

impl Render for Chat {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.picture_tick += 1;
        let tk = Tokens::get(cx);
        let landing = self.phase == Phase::New && self.transcript.rows().is_empty();
        let session = self.key.as_ref().map_or("new", |k| k.id.as_str());
        let empty = landing || (self.phase == Phase::Ready && self.transcript.rows().is_empty());
        let cards = self.screens.update(cx, |s, cx| s.transcript(session, empty, window, cx));
        let body = match &self.phase {
            Phase::Loading => v_flex()
                .flex_1()
                .items_center()
                .justify_center()
                .child(ui::Spinner::new(20.).color(tk.text_faint))
                .into_any_element(),
            Phase::Failed(reason) => v_flex()
                .flex_1()
                .items_center()
                .justify_center()
                .gap_3()
                .child(div().font_weight(FontWeight::SEMIBOLD).child(t("err.load_chat")))
                .child(
                    div()
                        .max_w(rems(30.))
                        .text_center()
                        .text_size(rems(0.8125))
                        .text_color(tk.text_soft2)
                        .child(reason.clone()),
                )
                .child(
                    quiet_button("reload", cx)
                        .outline()
                        .label(t("common.retry"))
                        .on_click(cx.listener(|this, _, window, cx| this.load(window, cx))),
                )
                .into_any_element(),
            _ if landing => div().into_any_element(),
            _ => div().flex_1().min_h_0().child(self.render_transcript(&tk, cx)).into_any_element(),
        };
        let prompts = self.render_prompts(&tk, window, cx);
        let note = self.note.clone().map(|state| self.render_note(state, &tk, cx));
        let queue = self.render_queue(&tk, cx);
        let todo = self.render_todo(&tk);
        let offline = self.render_offline(&tk, cx).map(IntoElement::into_any_element);
        let offline = offline.or_else(|| self.render_stale(&tk, cx).map(IntoElement::into_any_element));
        v_flex()
            .id("chat")
            .track_focus(&self.focus)
            .size_full()
            .min_h_0()
            .bg(tk.chat)
            .when(landing, |d| d.justify_center())
            .when(landing && cards.is_empty(), |d| d.child(self.render_landing(&tk)))
            .when(!cards.is_empty(), |d| {
                d.child(
                    v_flex()
                        .id("empty-cards")
                        .max_h(rems(12.))
                        .overflow_y_scroll()
                        .items_center()
                        .gap_2()
                        .pb_4()
                        .children(cards),
                )
            })
            .child(body)
            .child(
                h_flex().flex_none().w_full().justify_center().child(
                    v_flex()
                        .relative()
                        .w_full()
                        .max_w(rems(if landing { 44. } else { 58. }))
                        .px_4()
                        .pb(px(14.))
                        .when(landing, |d| d.pb(px(120.)))
                        .gap_2()
                        .children(prompts)
                        .children(note)
                        .children(queue)
                        .children(todo)
                        .children(offline)
                        .when(self.read_only, |d| {
                            d.child(
                                h_flex()
                                    .justify_center()
                                    .py_2()
                                    .text_size(rems(0.8))
                                    .text_color(tk.text_soft2)
                                    .child(t("thread.read_only")),
                            )
                        })
                        .when(!self.read_only, |d| {
                            d.children(self.screens.update(cx, |s, cx| s.strip("composer.top", window, cx)))
                                .child(self.composer.clone())
                                .children(self.screens.update(cx, |s, cx| s.strip("composer.bottom", window, cx)))
                        })
                        .when_some(self.menu.as_ref().map(|m| m.0.clone()), |d, menu| {
                            d.child(
                                deferred(div().absolute().right_4().bottom(px(76.)).occlude().child(menu))
                                    .with_priority(1),
                            )
                        }),
                ),
            )
    }
}

/// Fast mode as the server calls it for a new chat.
fn tier(fast: bool) -> String {
    if fast { "priority" } else { "normal" }.to_owned()
}

/// Commands this app carries out itself.
const LOCAL_COMMANDS: [&str; 12] = [
    "/new",
    "/clear",
    "/model",
    "/undo",
    "/retry",
    "/compress",
    "/compact",
    "/branch",
    "/steer",
    "/queue",
    "/stop",
    "/skin",
];

pub fn toast(error: &Error, title: &'static str, window: &mut Window, cx: &mut App) {
    window.push_notification(Notification::error(explain(error)).title(title), cx);
}

fn flip<T: std::hash::Hash + Eq + Copy>(set: &mut HashSet<T>, item: T) {
    if !set.remove(&item) {
        set.insert(item);
    }
}

/// The place of the chats that have nothing on their way yet.
const NEW: &str = "new";

/// Names a chat in the settings.
fn slot(server: &str, profile: &str, id: &str) -> String {
    format!("{server}/{profile}/{id}")
}

/// The server will not let this app write there, however often it asks.
fn is_refusal(error: &Error) -> bool {
    matches!(error.reason(), "session_read_only" | "not_found" | "permission_denied" | "profile_mismatch")
}

fn decode(bytes: &[u8]) -> Option<Arc<RenderImage>> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(256 * 1024 * 1024);
    reader.limits(limits);
    let mut picture = reader.decode().ok()?;
    if picture.width().max(picture.height()) > PICTURE {
        picture = picture.thumbnail(PICTURE, PICTURE);
    }
    let mut pixels = picture.into_rgba8();
    // GPUI wants BGRA.
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    Some(Arc::new(RenderImage::new(smallvec::smallvec![image::Frame::new(pixels)])))
}

/// Markdown that shows `text` letter by letter. Links stay links.
fn escape_markdown(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + text.len() / 8);
    for (n, line) in text.lines().enumerate() {
        if n > 0 {
            out.push_str("\\\n");
        }
        let body = line.trim_start_matches([' ', '\t']);
        for c in line[..line.len() - body.len()].chars() {
            out.push_str(if c == '\t' { "\u{a0}\u{a0}\u{a0}\u{a0}" } else { "\u{a0}" });
        }
        if body.is_empty() {
            out.push('\u{a0}');
        }
        for (n, word) in body.split(' ').enumerate() {
            if n > 0 {
                out.push(' ');
            }
            let link = word.starts_with("http://") || word.starts_with("https://");
            if link && !word.contains(['<', '>', '*', '\\', '`']) {
                out.push_str(&format!("<{word}>"));
                continue;
            }
            for c in word.chars() {
                if c.is_ascii_punctuation() {
                    out.push('\\');
                }
                out.push(c);
            }
        }
    }
    out
}

/// Commands print one fact per line. Markdown would join those lines into a paragraph.
fn keep_lines(text: &str) -> String {
    let mut code = false;
    let mut out = String::with_capacity(text.len() + 64);
    for line in text.lines() {
        code ^= line.trim_start().starts_with("```");
        out.push_str(line);
        out.push_str(if code || line.trim().is_empty() || line.starts_with('|') { "\n" } else { "  \n" });
    }
    out
}

/// Without empty lines around it. The first line keeps its indentation, which can make it code.
fn without_edges(text: &str) -> &str {
    let text = text.trim_end();
    let words = text.len() - text.trim_start().len();
    &text[text[..words].rfind('\n').map_or(0, |end| end + 1)..]
}

/// Drops terminal colour codes.
fn strip_ansi(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' && chars.next_if_eq(&'[').is_some() {
            for c in chars.by_ref() {
                if c.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    // GPUI has a `test` of its own.
    use std::prelude::v1::test;

    #[test]
    fn typed_text_stays_literal() {
        assert_eq!(escape_markdown("a*b*"), "a\\*b\\*");
        assert_eq!(escape_markdown("한 줄\n둘째"), "한 줄\\\n둘째");
        assert_eq!(escape_markdown("see https://a.b/c_d_e"), "see <https://a.b/c_d_e>");
        assert_eq!(escape_markdown("  x"), "\u{a0}\u{a0}x");
        assert_eq!(strip_ansi("\u{1b}[31mred\u{1b}[0m"), "red");
    }

    #[test]
    fn a_copy_keeps_the_indentation_of_the_first_line() {
        assert_eq!(without_edges("\n  \n    let a = 1;\n    b\n\n"), "    let a = 1;\n    b");
        assert_eq!(without_edges("a\n\nb  "), "a\n\nb");
        assert_eq!(without_edges("\r\n\ta"), "\ta");
        assert_eq!(without_edges(" \n "), "");
    }

    #[test]
    fn a_refused_choice_goes_back_to_the_last_one_that_was_taken() {
        let mut choice = Choice::default();
        let first = choice.choose("a");
        let second = choice.choose("b");
        assert!(!choice.refuse(first), "b was chosen since, so nobody asks about a");
        assert_eq!(choice.shown, Some("b"));
        choice.accepted = Some("a");
        assert!(choice.refuse(second));
        assert_eq!(choice.shown, Some("a"));

        // The server told its own state while the answer was on its way.
        let third = choice.choose("c");
        choice.settle();
        assert!(choice.refuse(third));
        assert_eq!(choice.shown, None);
    }

    #[test]
    fn only_a_clear_no_closes_a_chat_for_writing() {
        let rpc =
            |reason: &str| Error::Rpc { code: 4000, reason: reason.into(), message: String::new(), data: Value::Null };
        assert!(is_refusal(&rpc("session_read_only")) && is_refusal(&rpc("not_found")));
        for error in [Error::Cancelled, Error::Protocol(String::new()), Error::Timeout, rpc("internal_error")] {
            assert!(!is_refusal(&error), "{error:?}");
        }
    }
}
