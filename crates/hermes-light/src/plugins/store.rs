//! What the app knows of the plugins of the server, and every call that changes one. The calls belong to this
//! entity and not to the page or a dialog: an install can take minutes, and its outcome is told wherever the user
//! is by then.

use super::catalogue::Catalogue;
use super::install;
use super::page::short;
use crate::dialogs;
use crate::i18n::{t, ta, tab};
use crate::server::{Server, explain};
use crate::sidebar::profile_label;
use crate::ui::quiet_button;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::*;
use hermes_client::Error;
use hermes_client::client::Client;
use hermes_client::plugins::{
    Accepted, Activation, Checked, Finding, Install, Installed, Outcome, Plugin, Status, Switched, Updated, UpdatedAll,
};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;
use std::time::Duration;

/// The gateway looks for new entries every few hours.
const CATALOGUE_AGE: Duration = Duration::from_secs(3600);
const FINDINGS: usize = 8;

#[derive(Default)]
pub enum Load<T> {
    #[default]
    Waiting,
    Ready(T),
    Failed(String),
}

impl<T> Load<T> {
    pub fn ready(&self) -> Option<&T> {
        match self {
            Load::Ready(value) => Some(value),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Work {
    Switch,
    Save,
    Update,
    Remove,
    Install,
}

/// An agent, and one of its plugins or the source of an install.
type Slot = (String, String);

/// The changes that run now. A plugin takes one at a time.
#[derive(Default)]
struct Running(HashMap<Slot, Work>);

impl Running {
    /// Fails with what to tell the caller while another change of the plugin runs.
    fn start(&mut self, slot: &Slot, work: Work) -> Result<(), Error> {
        if self.0.contains_key(slot) {
            return Err(Error::Invalid(t("plug.busy").into()));
        }
        self.0.insert(slot.clone(), work);
        Ok(())
    }
}

/// What a restart of the gateway would do with a plugin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wait {
    /// Load it: the running gateway could not.
    Start,
    /// End it: a gateway cannot unload what it once loaded.
    Stop,
}

pub struct Due {
    name: String,
    pub wait: Wait,
    /// Packages that the gateway lacks until then.
    pub missing: Vec<String>,
}

impl Due {
    /// Whether it still holds for the plugin as the list has it now.
    fn holds(&self, plugin: Option<&Plugin>) -> bool {
        plugin.is_some_and(Plugin::is_enabled) == (self.wait == Wait::Start)
    }
}

/// Notes with a button, which works only as long as the store is there.
struct DueNote;
struct AskNote;
struct ValuesNote;

/// To be called when the connection of the store is left.
pub fn forget_notes(window: &mut Window, cx: &mut App) {
    window.remove_notification::<DueNote>(cx);
    window.remove_notification::<AskNote>(cx);
    window.remove_notification::<ValuesNote>(cx);
}

/// An update that changed nothing yet, because the user has to decide.
#[derive(Debug, PartialEq)]
struct Question {
    /// The agent whose copy it is, whichever is in use when the answer comes.
    profile: String,
    plugin: Plugin,
    text: String,
    /// What a yes means. Without it there is nothing to say yes to.
    accepted: Option<Accepted>,
}

/// `before` is what the user has agreed to by now.
fn question(profile: &str, plugin: &Plugin, before: &Accepted, answer: &Updated) -> Option<Question> {
    let sha = match answer {
        Updated::Done { .. } => return None,
        Updated::NeedsConsent { sha, .. } | Updated::Blocked { sha, .. } => sha.clone(),
    };
    let is_same = before.sha == sha;
    // What was agreed to for one commit says nothing about the next.
    let agreed = Accepted { sha: sha.clone(), ..if is_same { before.clone() } else { Accepted::default() } };
    let mut text = Vec::new();
    if before.is_any() && !is_same {
        text.push(t("plug.newer").to_owned());
    }
    let mut accepted = match answer {
        Updated::Blocked { can_accept, findings, text: report, .. } => {
            text.push(t(if *can_accept { "plug.scan_caution" } else { "plug.scan_danger" }).into());
            text.push(if findings.is_empty() { brief(report) } else { findings_text(findings) });
            can_accept.then_some(Accepted { findings: true, ..agreed })
        }
        Updated::NeedsConsent { added, .. } => {
            text.extend([t("plug.adds").into(), bullets(added)]);
            Some(Accepted { additions: true, ..agreed })
        }
        Updated::Done { .. } => None,
    };
    if let Some(sha) = &sha {
        text.push(ta("plug.at_commit", short(sha)));
    } else if plugin.catalogue_name.is_some() && accepted.is_some() {
        // Nobody could tell later whether a yes was meant for that version.
        accepted = None;
        text.push(t("plug.commit_unknown").into());
    }
    Some(Question { profile: profile.to_owned(), plugin: plugin.clone(), text: text.join("\n\n"), accepted })
}

/// How an install ended that the gateway did not undo.
pub enum Landed {
    Done(Installed),
    /// The files are there, and the gateway refused to switch the plugin on.
    Off {
        name: String,
        why: Error,
    },
}

/// Whether an install that failed left the plugin behind. `known` is whether it was there before.
fn left_off(known: Option<bool>, now: &[Plugin], name: &str) -> bool {
    known == Some(false) && now.iter().any(|plugin| plugin.name == name && !plugin.is_enabled())
}

trait Answer {
    /// Nothing is left to decide.
    fn is_final(&self) -> bool {
        true
    }

    /// Something that the user has to know about a change that was made.
    fn remark(&self) -> Option<String> {
        None
    }

    /// What to tell of a failure away from where the user made the change.
    fn blame(error: &Error) -> String {
        brief(&said(error))
    }
}

impl Answer for () {}
impl Answer for Switched {}
impl Answer for Landed {
    fn remark(&self) -> Option<String> {
        match self {
            Landed::Done(done) => done.instead.as_ref().map(|source| ta("plug.other_source", source)),
            Landed::Off { .. } => None,
        }
    }
}
/// The answer to new settings. The gateway can quote a value that it refuses, which is not for a note.
impl Answer for Option<Plugin> {
    fn blame(error: &Error) -> String {
        if is_uncertain(error) { said(error) } else { t("plug.save_failed").into() }
    }
}
impl Answer for Updated {
    fn is_final(&self) -> bool {
        matches!(self, Updated::Done { .. })
    }

    fn remark(&self) -> Option<String> {
        match self {
            Updated::Done { instead, .. } => instead.as_ref().map(|sha| ta("plug.other_commit", short(sha))),
            _ => None,
        }
    }
}

/// What to tell when the user has gone to another server before the answer came.
fn left_behind<T: Answer>(server: &str, result: &Result<T, Error>) -> Told {
    match result {
        Ok(answer) if answer.is_final() => match answer.remark() {
            Some(remark) => Told::Trouble(tab("plug.on_server", server, remark)),
            None => Told::Fine(ta("plug.left_done", server)),
        },
        Ok(_) => Told::Trouble(ta("plug.left_waits", server)),
        Err(error) => Told::Trouble(tab("plug.on_server", server, T::blame(error))),
    }
}

/// Hands an answer to the store, or to `gone` when the user has left its server.
fn land<T>(
    this: &WeakEntity<PluginStore>,
    cx: &mut AsyncWindowContext,
    answer: T,
    gone: impl FnOnce(T) -> Notification,
    here: impl FnOnce(&mut PluginStore, T, &mut Window, &mut Context<PluginStore>),
) {
    let _ = match this.upgrade() {
        Some(this) => this.update_in(cx, |this, window, cx| here(this, answer, window, cx)),
        None => cx.update(|window, cx| window.push_notification(gone(answer), cx)),
    };
}

pub struct PluginStore {
    server: Entity<Server>,
    pub profile: String,
    /// Those of `profile`.
    pub plugins: Load<Vec<Plugin>>,
    pub auto_update: Option<bool>,
    pub catalogue: Load<Rc<Catalogue>>,
    running: Running,
    due: BTreeMap<Slot, Due>,
    /// Looking for updates, or running them all.
    pub checking: bool,
    pub updating_all: bool,
    pub restarting: bool,
    /// The page is on the screen.
    shown: bool,
    /// The connection was away since the last answer.
    dropped: bool,
    reading: Task<()>,
    reading_catalogue: Option<Task<()>>,
}

impl PluginStore {
    pub fn new(server: Entity<Server>, profile: String) -> Self {
        Self {
            server,
            profile,
            plugins: Load::Waiting,
            auto_update: None,
            catalogue: Load::Waiting,
            running: Running::default(),
            due: BTreeMap::new(),
            checking: false,
            updating_all: false,
            restarting: false,
            shown: false,
            dropped: false,
            reading: Task::ready(()),
            reading_catalogue: None,
        }
    }

    pub fn client(&self, cx: &App) -> Client {
        self.server.read(cx).client.clone()
    }

    /// The name of an agent, when there are several.
    pub fn agent(&self, profile: &str, cx: &App) -> Option<String> {
        (self.server.read(cx).profiles.len() > 1).then(|| self.name_of(profile, cx))
    }

    /// A question whose yes changes something for one of several agents names it.
    pub fn for_agent(&self, profile: &str, text: &str, cx: &App) -> String {
        match self.agent(profile, cx) {
            Some(agent) => format!("{}\n\n{text}", ta("plug.for_agent", agent)),
            None => text.to_owned(),
        }
    }

    /// As the menu with the agents has it.
    fn name_of(&self, profile: &str, cx: &App) -> String {
        let profiles = &self.server.read(cx).profiles;
        profiles.iter().find(|known| known.name == profile).map_or_else(|| profile.to_owned(), profile_label)
    }

    // ---- what is there ----

    pub fn show(&mut self, shown: bool, cx: &mut Context<Self>) {
        self.shown = shown;
        if shown {
            self.reload(cx);
        }
    }

    pub fn set_profile(&mut self, profile: String, cx: &mut Context<Self>) {
        if self.profile == profile {
            return;
        }
        self.profile = profile;
        self.plugins = Load::Waiting;
        self.auto_update = None;
        self.reading = Task::ready(());
        if self.shown {
            self.reload(cx);
        }
        cx.notify();
    }

    /// The connection came or went.
    pub fn set_online(&mut self, online: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !online {
            self.dropped = true;
            return;
        }
        // The gateway may have started anew, and nobody knows which plugins still wait for that.
        if std::mem::take(&mut self.dropped) {
            self.due.clear();
            window.remove_notification::<DueNote>(cx);
        }
        if self.shown {
            self.reload(cx);
        }
        cx.notify();
    }

    /// Keeps what is on the screen until the answer is here.
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let (client, profile) = (self.client(cx), self.profile.clone());
        self.reading = cx.spawn(async move |this, cx| {
            let (plugins, auto) = futures::join!(client.plugins(&profile), client.plugin_auto_update(&profile));
            let _ = this.update(cx, |this, cx| {
                match plugins {
                    Ok(plugins) => this.set_plugins(plugins),
                    Err(error) if this.plugins.ready().is_none() => this.plugins = Load::Failed(explain(&error)),
                    Err(_) => {}
                }
                this.auto_update = auto.ok().or(this.auto_update);
                cx.notify();
            });
        });
        cx.notify();
    }

    fn set_plugins(&mut self, plugins: Vec<Plugin>) {
        let (profile, listed) = (&self.profile, &plugins);
        self.due.retain(|(owner, id), due| owner != profile || due.holds(listed.iter().find(|p| p.id() == id)));
        self.plugins = Load::Ready(plugins.into_iter().filter(Plugin::is_listed).collect());
    }

    /// The row as the gateway has it now.
    fn put(&mut self, profile: &str, plugin: Option<Plugin>, cx: &mut Context<Self>) {
        let Load::Ready(plugins) = &mut self.plugins else { return };
        if self.profile != profile {
            return;
        }
        match plugin.and_then(|new| Some((plugins.iter_mut().find(|old| old.id() == new.id())?, new))) {
            Some((old, new)) => *old = new,
            None => self.reload(cx),
        }
    }

    pub fn plugin(&self, id: &str) -> Option<&Plugin> {
        self.plugins.ready()?.iter().find(|plugin| plugin.id() == id)
    }

    /// The copy that was installed from this entry of the catalogue.
    pub fn installed(&self, entry: &str) -> Option<&Plugin> {
        self.plugins.ready()?.iter().find(|plugin| is_from(plugin, entry))
    }

    /// Another plugin that has the name of this entry.
    pub fn namesake(&self, entry: &str) -> Option<&Plugin> {
        self.plugins.ready()?.iter().find(|plugin| plugin.name == entry && !is_from(plugin, entry))
    }

    pub fn need_catalogue(&mut self, again: bool, cx: &mut Context<Self>) {
        let fresh = self.catalogue.ready().is_some_and(|catalogue| catalogue.loaded.elapsed() < CATALOGUE_AGE);
        if self.reading_catalogue.is_some() || (fresh && !again) {
            return;
        }
        if self.catalogue.ready().is_none() {
            self.catalogue = Load::Waiting;
        }
        let client = self.client(cx);
        // Several megabytes: reading and sorting them would hold up the window.
        let read = cx.background_spawn(async move { client.plugin_catalogue().await.map(Catalogue::new) });
        self.reading_catalogue = Some(cx.spawn(async move |this, cx| {
            let answer = read.await;
            let _ = this.update(cx, |this, cx| {
                this.reading_catalogue = None;
                match answer {
                    Ok(catalogue) => this.catalogue = Load::Ready(Rc::new(catalogue)),
                    Err(error) if this.catalogue.ready().is_none() => {
                        this.catalogue = Load::Failed(explain(&error));
                    }
                    Err(error) => log::warn!("the catalogue was not read again: {}", error.reason()),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// A review has read it anew.
    pub fn set_catalogue(&mut self, catalogue: Catalogue, cx: &mut Context<Self>) {
        self.reading_catalogue = None;
        self.catalogue = Load::Ready(Rc::new(catalogue));
        cx.notify();
    }

    pub fn is_reading_catalogue(&self) -> bool {
        self.reading_catalogue.is_some()
    }

    fn slot(&self, id: &str) -> Slot {
        (self.profile.clone(), id.to_owned())
    }

    pub fn work(&self, id: &str) -> Option<Work> {
        self.work_of(&self.profile, id)
    }

    pub fn work_of(&self, profile: &str, id: &str) -> Option<Work> {
        self.running.0.get(&(profile.to_owned(), id.to_owned())).copied()
    }

    /// Whether the plugin waits for a restart.
    pub fn due(&self, id: &str) -> Option<&Due> {
        self.due.get(&self.slot(id))
    }

    pub fn all_due(&self, wait: Wait) -> Vec<&str> {
        let own = self.due.iter().filter(|((owner, _), due)| *owner == self.profile && due.wait == wait);
        own.map(|(_, due)| due.name.as_str()).collect()
    }

    /// The title of a note. It can stay while the user goes on to another agent.
    fn titled(&self, profile: &str, name: &str, cx: &App) -> String {
        match self.agent(profile, cx) {
            Some(agent) => format!("{name} · {agent}"),
            None => name.to_owned(),
        }
    }

    // ---- changes ----

    /// Runs one change and hands its outcome to `done`, for the agent it was asked for.
    fn run<T: Answer + 'static, F: Future<Output = Result<T, Error>> + 'static>(
        &mut self,
        slot: Slot,
        work: Work,
        window: &mut Window,
        cx: &mut Context<Self>,
        call: impl FnOnce(Client, String) -> F,
        done: impl FnOnce(&mut Self, String, Result<T, Error>, &mut Window, &mut Context<Self>) + 'static,
    ) {
        if let Err(refused) = self.running.start(&slot, work) {
            // Later, as an answer comes: the caller is in use until then.
            return cx.defer_in(window, move |this, window, cx| done(this, slot.0, Err(refused), window, cx));
        }
        let call = call(self.client(cx), slot.0.clone());
        let (server, title) = (self.server.read(cx).label.clone(), self.titled(&slot.0, &slot.1, cx));
        cx.spawn_in(window, async move |this, cx| {
            let result = call.await;
            let gone = |result| left_behind(&server, &result).into_notification(title);
            land(&this, cx, result, gone, |this, result, window, cx| {
                this.running.0.remove(&slot);
                if result.as_ref().is_err_and(is_uncertain) && this.profile == slot.0 {
                    this.reload(cx);
                }
                done(this, slot.0, result, window, cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub fn switch(&mut self, plugin: &Plugin, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        // A bare name can stand for several plugins.
        let Some(key) = plugin.key.clone() else { return };
        let (id, name) = (key.clone(), plugin.name.clone());
        let call = move |client: Client, profile: String| async move { client.switch_plugin(&profile, &key, on).await };
        self.run(
            self.slot(&id),
            Work::Switch,
            window,
            cx,
            call,
            move |this, profile, result, window, cx| match result {
                Ok(done) => {
                    this.put(&profile, done.plugin, cx);
                    let wait = done.restart_required.then_some(if on { Wait::Start } else { Wait::Stop });
                    this.settle((profile, id), &name, wait, &done.activation, window, cx);
                }
                Err(error) => fail(&error, ta("plug.fail_switch", name), window, cx),
            },
        );
    }

    /// Notes whether the plugin waits for a restart, and tells what did not start.
    fn settle(
        &mut self,
        slot: Slot,
        name: &str,
        wait: Option<Wait>,
        activation: &Activation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (note, title) = (note_id(&slot), self.titled(&slot.0, name, cx));
        for (server, reason) in &activation.failed_servers {
            let text = tab("plug.server_failed", server, reason);
            window.push_notification(Notification::warning(brief(&text)).title(title.clone()), cx);
        }
        if let Some(error) = &activation.load_error {
            window.push_notification(Notification::warning(brief(error)).title(title.clone()), cx);
        }
        let Some(wait) = wait else {
            self.due.remove(&slot);
            return window.remove_notification1::<DueNote>(note, cx);
        };
        let missing = activation.missing_dependencies.clone();
        let due = Due { name: name.to_owned(), wait, missing };
        let (this, profile, text) = (cx.entity().downgrade(), slot.0.clone(), due_text(&due));
        self.due.insert(slot, due);
        // The page has a card about it.
        if self.shown && self.profile == profile {
            return;
        }
        let kind = if wait == Wait::Start { Notification::warning(text) } else { Notification::info(text) };
        let note = kind.title(title).id1::<DueNote>(note).autohide(wait == Wait::Stop).action(move |_, _, cx| {
            let (this, profile) = (this.clone(), profile.clone());
            quiet_button("restart", cx).label(t("plug.restart")).on_click(cx.listener(move |note, _, window, cx| {
                let _ = this.update(cx, |this, cx| this.ask_restart(profile.clone(), window, cx));
                note.dismiss(window, cx);
            }))
        });
        window.push_notification(note, cx);
    }

    /// Puts the secrets into the `.env` of the agent, then the values. `told` gets a text when it failed, and says
    /// whether the user sees it there. If not, a note tells.
    #[allow(clippy::too_many_arguments)]
    pub fn save(
        &mut self,
        profile: &str,
        id: &str,
        secrets: Vec<(String, String)>,
        values: Map<String, Value>,
        window: &mut Window,
        cx: &mut Context<Self>,
        told: impl FnOnce(Option<String>, &mut Window, &mut App) -> bool + 'static,
    ) {
        let (key, target) = (id.to_owned(), id.to_owned());
        let call = |client: Client, profile: String| async move {
            for (name, value) in &secrets {
                client.set_env(&profile, name, value).await?;
            }
            // Also without a value: the gateway tells the plugin, whose servers may need the secret.
            client.set_plugin_fields(&profile, &target, values).await
        };
        self.run(
            (profile.to_owned(), id.to_owned()),
            Work::Save,
            window,
            cx,
            call,
            move |this, profile, result, window, cx| {
                let failure = result.as_ref().err().map(said);
                let blame = result.as_ref().err().map(<Option<Plugin>>::blame);
                let name = this.plugin(&key).filter(|_| this.profile == profile).map_or(&key, |plugin| &plugin.name);
                let title = ta("plug.fail_save", this.titled(&profile, name, cx));
                // A secret can be saved although the values were refused.
                this.put(&profile, result.unwrap_or_default(), cx);
                if !told(failure, window, cx)
                    && let Some(text) = blame
                {
                    window.push_notification(Notification::error(text).title(title).autohide(false), cx);
                }
            },
        );
    }

    pub fn update(
        &mut self,
        profile: &str,
        plugin: &Plugin,
        accepted: Accepted,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (slot, plugin) = ((profile.to_owned(), plugin.id().to_owned()), plugin.clone());
        window.remove_notification1::<AskNote>(note_id(&slot), cx);
        let (target, agreed) = (plugin.clone(), accepted.clone());
        let call = move |client: Client, profile: String| async move {
            client.update_plugin(&profile, &target, &agreed).await
        };
        self.run(slot, Work::Update, window, cx, call, move |this, profile, result, window, cx| {
            let title = this.titled(&profile, &plugin.name, cx);
            if let Some(question) =
                result.as_ref().ok().and_then(|answer| question(&profile, &plugin, &accepted, answer))
            {
                return this.ask_update(question, window, cx);
            }
            if let Some(remark) = result.as_ref().ok().and_then(Updated::remark) {
                window.push_notification(Notification::warning(remark).title(title.clone()).autohide(false), cx);
            }
            match result {
                Ok(Updated::Done { unchanged: true, .. }) => {
                    window.push_notification(Notification::info(t("plug.is_current")).title(title), cx);
                }
                Ok(Updated::Done { warnings, restart_required, activation, .. }) => {
                    let text = lines([t("plug.updated").to_owned()].into_iter().chain(warnings));
                    window.push_notification(Notification::success(text).title(title), cx);
                    let wait = restart_required.then_some(Wait::Start);
                    let slot = (profile, plugin.id().to_owned());
                    this.settle(slot, &plugin.name, wait, &activation, window, cx);
                }
                // Those were questions.
                Ok(_) => {}
                Err(error) => fail(&error, ta("plug.fail_update", title), window, cx),
            }
            this.reload(cx);
        });
    }

    fn ask_update(&mut self, question: Question, window: &mut Window, cx: &mut Context<Self>) {
        let slot = (question.profile.clone(), question.plugin.id().to_owned());
        let title = self.titled(&question.profile, &question.plugin.name, cx);
        let text = self.for_agent(&question.profile, &question.text, cx);
        let (this, question) = (cx.entity().downgrade(), Rc::new(question));
        let ask = move |window: &mut Window, cx: &mut App| {
            let Some(accepted) = question.accepted.clone() else {
                return dialogs::tell(ta("plug.not_updated", &question.plugin.name), text.clone(), window, cx);
            };
            let (this, question) = (this.clone(), question.clone());
            let title = ta("plug.ask_update", &question.plugin.name);
            let ok = if accepted.findings { "plug.update_anyway" } else { "plug.update" };
            dialogs::confirm(title, text.clone(), t(ok), accepted.findings, window, cx, move |window, cx| {
                let _ = this.update(cx, |this, cx| {
                    this.update(&question.profile, &question.plugin, accepted.clone(), window, cx);
                });
            });
        };
        if self.shown {
            return ask(window, cx);
        }
        // In a chat a dialog would take the keys away from what the user types.
        let ask = Rc::new(ask);
        let note = Notification::warning(t("plug.update_waits")).title(title).id1::<AskNote>(note_id(&slot));
        let note = note.autohide(false).action(move |_, _, cx| {
            let ask = ask.clone();
            quiet_button("review", cx).label(t("plug.review")).on_click(cx.listener(move |note, _, window, cx| {
                note.dismiss(window, cx);
                ask(window, cx);
            }))
        });
        window.push_notification(note, cx);
    }

    pub fn remove(&mut self, profile: &str, plugin: &Plugin, window: &mut Window, cx: &mut Context<Self>) {
        let (id, name, on) = (plugin.id().to_owned(), plugin.name.clone(), plugin.is_enabled());
        let key = id.clone();
        let call = move |client: Client, profile: String| async move { client.remove_plugin(&profile, &key).await };
        self.run(
            (profile.to_owned(), id.clone()),
            Work::Remove,
            window,
            cx,
            call,
            move |this, profile, result, window, cx| {
                let title = this.titled(&profile, &name, cx);
                match result {
                    Ok(()) => {
                        window.push_notification(Notification::success(t("plug.removed")).title(title), cx);
                        // The gateway deletes the files and goes on with what it has loaded.
                        let slot = (profile, id);
                        let runs = on || this.due.get(&slot).is_some_and(|due| due.wait == Wait::Stop);
                        this.settle(slot, &name, runs.then_some(Wait::Stop), &Activation::default(), window, cx);
                    }
                    Err(error) => fail(&error, ta("plug.fail_remove", title), window, cx),
                }
                this.reload(cx);
            },
        );
    }

    /// `told` hears of the outcome and says whether the user sees it there. If not, a note tells.
    pub fn install(
        &mut self,
        profile: &str,
        id: &str,
        install: Install,
        window: &mut Window,
        cx: &mut Context<Self>,
        told: impl FnOnce(&Result<Landed, Error>, &mut Window, &mut App) -> bool + 'static,
    ) {
        let (label, name) = (id.to_owned(), install.reviewed.name.clone());
        let own = self.plugins.ready().filter(|_| self.profile == profile);
        let known = own.map(|plugins| plugins.iter().any(|plugin| plugin.name == name));
        let call = move |client: Client, profile: String| async move {
            let why = match client.install_plugin(&profile, &install).await {
                Ok(done) => return Ok(Landed::Done(done)),
                Err(error) if error.reason() == "refused" => error,
                Err(error) => return Err(error),
            };
            let now = client.plugins(&profile).await.unwrap_or_default();
            if left_off(known, &now, &name) { Ok(Landed::Off { name, why }) } else { Err(why) }
        };
        let slot = (profile.to_owned(), id.to_owned());
        self.run(slot, Work::Install, window, cx, call, move |this, profile, result, window, cx| {
            let seen = told(&result, window, cx);
            if let Some(remark) = result.as_ref().ok().and_then(Landed::remark) {
                let title = this.titled(&profile, &label, cx);
                window.push_notification(Notification::warning(remark).title(title).autohide(false), cx);
            }
            match result {
                Ok(Landed::Done(done)) => this.tell_installed(profile, done, seen, window, cx),
                Ok(Landed::Off { name, why }) => {
                    let title = ta("plug.placed_off", this.titled(&profile, &name, cx));
                    let note = Notification::warning(brief(&said(&why))).title(title);
                    window.push_notification(note.autohide(false), cx);
                }
                Err(error) if !seen => {
                    fail(&error, ta("plug.fail_install", this.titled(&profile, &label, cx)), window, cx);
                }
                Err(_) => {}
            }
            this.reload(cx);
        });
    }

    fn tell_installed(
        &mut self,
        profile: String,
        done: Installed,
        seen: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let title = self.titled(&profile, &done.name, cx);
        let text = lines([installed_text(&done).to_owned()].into_iter().chain(done.warnings));
        window.push_notification(Notification::success(text).title(title.clone()), cx);
        let slot = (profile.clone(), done.name.clone());
        let id = note_id(&slot);
        let wait = (done.enabled && done.restart_required).then_some(Wait::Start);
        self.settle(slot, &done.name, wait, &done.activation, window, cx);
        if done.missing_env.is_empty() || seen {
            return;
        }
        let (this, name, missing) = (cx.entity().downgrade(), done.name, done.missing_env);
        let text = ta("plug.needs_values", missing.join(", "));
        let note = Notification::warning(text).title(title).id1::<ValuesNote>(id).autohide(false);
        let note = note.action(move |_, _, cx| {
            let (this, profile, name, missing) = (this.clone(), profile.clone(), name.clone(), missing.clone());
            quiet_button("values", cx).label(t("plug.enter_values")).on_click(cx.listener(
                move |note, _, window, cx| {
                    note.dismiss(window, cx);
                    if let Some(this) = this.upgrade() {
                        install::ask_values(this, profile.clone(), name.clone(), missing.clone(), window, cx);
                    }
                },
            ))
        });
        window.push_notification(note, cx);
    }

    /// Reads the sources of all plugins again.
    pub fn check(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.checking, true) {
            return;
        }
        let (client, profile) = (self.client(cx), self.profile.clone());
        cx.spawn_in(window, async move |this, cx| {
            let answer = client.check_plugins(&profile).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.checking = false;
                match answer {
                    Ok(checked) if this.profile == profile => {
                        if let Some(note) = found(&checked).filter(|_| this.shown) {
                            window.push_notification(note.into_notification(t("plug.check")), cx);
                        }
                        this.set_plugins(checked.plugins);
                    }
                    Ok(_) => {}
                    Err(error) => fail(&error, t("plug.fail_check"), window, cx),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub fn update_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.updating_all, true) {
            return;
        }
        let (client, profile) = (self.client(cx), self.profile.clone());
        let server = self.server.read(cx).label.clone();
        cx.spawn_in(window, async move |this, cx| {
            let answer = client.update_all_plugins(&profile).await;
            let gone = |answer: Result<UpdatedAll, Error>| {
                let told = answer.map_or_else(|error| Told::Trouble(brief(&said(&error))), |all| all_done(&all));
                told.on(&server).into_notification(t("plug.update_all"))
            };
            land(&this, cx, answer, gone, |this, answer, window, cx| {
                this.updating_all = false;
                match answer {
                    Ok(all) => {
                        window.push_notification(all_done(&all).into_notification(t("plug.update_all")), cx);
                    }
                    Err(error) => fail(&error, t("plug.update_all"), window, cx),
                }
                this.reload(cx);
            });
        })
        .detach();
        cx.notify();
    }

    pub fn set_auto_update(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        let before = self.auto_update.replace(on);
        let (client, profile) = (self.client(cx), self.profile.clone());
        cx.spawn_in(window, async move |this, cx| {
            let answer = client.set_plugin_auto_update(&profile, on).await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.profile == profile {
                    this.auto_update = answer.as_ref().ok().copied().or(before);
                }
                if let Err(error) = answer {
                    fail(&error, t("plug.auto_update"), window, cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Asks first, and names everyone whose turns would stop.
    pub fn ask_restart(&mut self, profile: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.restarting {
            return;
        }
        let client = self.client(cx);
        cx.spawn_in(window, async move |this, cx| {
            let answer = client.gateway_shared_with(&profile).await;
            let _ = this.update_in(cx, |this, window, cx| {
                let shared = match answer {
                    Ok(shared) => shared,
                    Err(error) => return fail(&error, t("plug.restart"), window, cx),
                };
                let (title, text) = if shared.len() < 2 {
                    (t("plug.restart_title"), this.for_agent(&profile, t("plug.restart_text"), cx))
                } else {
                    let names: Vec<_> = shared.iter().map(|name| this.name_of(name, cx)).collect();
                    (t("plug.restart_shared_title"), ta("plug.restart_shared_text", names.join(", ")))
                };
                let this = cx.entity().downgrade();
                dialogs::confirm(title, text, t("plug.restart"), true, window, cx, move |window, cx| {
                    let (profile, shared) = (profile.clone(), shared.clone());
                    let _ = this.update(cx, |this, cx| this.restart(profile, shared, window, cx));
                });
            });
        })
        .detach();
    }

    fn restart(&mut self, profile: String, shared: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.restarting, true) {
            return;
        }
        let (client, server) = (self.client(cx), self.server.read(cx).label.clone());
        cx.spawn_in(window, async move |this, cx| {
            let answer = client.restart_gateway(&profile).await;
            let gone = |answer| left_behind(&server, &answer).into_notification(t("plug.restart"));
            land(&this, cx, answer, gone, |this, answer, window, cx| {
                this.restarting = false;
                match answer {
                    Ok(()) => {
                        this.due.retain(|(owner, _), _| *owner != profile && !shared.contains(owner));
                        window.remove_notification::<DueNote>(cx);
                        window.push_notification(Notification::success(t("plug.restarted")), cx);
                        this.reload(cx);
                    }
                    Err(error) => fail(&error, t("plug.restart"), window, cx),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

fn note_id(slot: &Slot) -> SharedString {
    format!("{}/{}", slot.0, slot.1).into()
}

/// A plugin can carry the name of an entry and have come from somewhere else.
fn is_from(plugin: &Plugin, entry: &str) -> bool {
    plugin.catalogue_name.as_deref() == Some(entry)
}

/// What a restart is needed for.
pub fn due_text(due: &Due) -> String {
    match (due.wait, due.missing.as_slice()) {
        (Wait::Stop, _) => t("plug.still_runs").into(),
        (Wait::Start, []) => t("plug.restart_needed").into(),
        (Wait::Start, missing) => ta("plug.restart_packages", missing.join(", ")),
    }
}

/// Promises nothing that another note takes back: what is missing or did not start is told there.
fn installed_text(done: &Installed) -> &'static str {
    let live = &done.activation;
    if done.status.is_some_and(|status| status != Status::Enabled) {
        t("plug.installed_off")
    } else if !done.enabled {
        // A copy that was on before stays on, whatever the switch said.
        t("plug.installed_plain")
    } else if live.load_error.is_some() {
        t("plug.installed_broken")
    } else if done.restart_required || !done.missing_env.is_empty() || !live.failed_servers.is_empty() {
        t("plug.installed_plain")
    } else if live.next_chat {
        t("plug.installed_next_chat")
    } else {
        t("plug.installed")
    }
}

/// The gateway goes on with what it was asked for, whether or not its answer arrives.
pub fn is_uncertain(error: &Error) -> bool {
    matches!(error.reason(), "connection_lost" | "timeout")
}

pub fn said(error: &Error) -> String {
    match error.reason() {
        "connection_lost" | "timeout" => t("plug.uncertain").into(),
        "source_moved" => t("plug.source_moved").into(),
        "restart_failed" => t("plug.restart_failed").into(),
        "restart_silent" => t("plug.restart_silent").into(),
        _ => explain(error),
    }
}

fn fail(error: &Error, title: impl Into<SharedString>, window: &mut Window, cx: &mut App) {
    let stays = is_uncertain(error) || matches!(error.reason(), "restart_failed" | "restart_silent");
    let note = Notification::error(brief(&said(error))).title(title);
    window.push_notification(note.autohide(!stays), cx);
}

/// The first paragraph. The report of a scan would fill the window.
fn brief(text: &str) -> String {
    const LONGEST: usize = 300;
    let first = text.split("\n\n").next().unwrap_or_default();
    let mut out: String = first.chars().take(LONGEST).collect();
    if out.len() < first.len() {
        out.push('…');
    }
    out
}

fn lines(texts: impl Iterator<Item = String>) -> String {
    texts.collect::<Vec<_>>().join("\n")
}

fn bullets(texts: &[String]) -> String {
    lines(texts.iter().map(|text| format!("• {text}")))
}

fn findings_text(findings: &[Finding]) -> String {
    let line = |finding: &Finding| {
        format!("{} · {}:{} · {}", finding.severity, finding.file, finding.line, finding.description)
    };
    let mut all: Vec<_> = findings.iter().take(FINDINGS).map(line).collect();
    if findings.len() > FINDINGS {
        all.push(ta("plug.more", findings.len() - FINDINGS));
    }
    bullets(&all)
}

/// What became of each plugin, without those that had nothing to do.
/// What to tell about several plugins at once.
#[derive(Debug, PartialEq)]
enum Told {
    Fine(String),
    /// Nothing went wrong, but not all of them took part. It stays until the user has seen it.
    Partly(String),
    /// Something is left for the user to do.
    Trouble(String),
}

impl Told {
    /// For a user who has gone to another server by now.
    fn on(self, server: &str) -> Told {
        let text = |text| tab("plug.on_server", server, text);
        match self {
            Told::Fine(said) => Told::Fine(text(said)),
            Told::Partly(said) => Told::Partly(text(said)),
            Told::Trouble(said) => Told::Trouble(text(said)),
        }
    }

    fn into_notification(self, title: impl Into<SharedString>) -> Notification {
        let (note, stays) = match self {
            Told::Fine(text) => (Notification::success(text), false),
            Told::Partly(text) => (Notification::info(text), true),
            Told::Trouble(text) => (Notification::warning(text), true),
        };
        note.title(title).autohide(!stays)
    }
}

fn all_done(all: &UpdatedAll) -> Told {
    let left = |(_, outcome, _): &(String, Outcome, String)| matches!(outcome, Outcome::Failed | Outcome::NeedsReview);
    match summary(all) {
        text if all.results.iter().any(left) => Told::Trouble(text),
        text if !all.skipped.is_empty() => Told::Partly(text),
        text => Told::Fine(text),
    }
}

/// What a look for updates has to say. Nothing when the list shows it.
fn found(checked: &Checked) -> Option<Told> {
    if !checked.unknown.is_empty() {
        let each = checked.unknown.iter().map(|(name, reason)| tab("plug.not_checked", name, brief(reason)));
        return Some(Told::Trouble(lines(each)));
    }
    let current = checked.plugins.iter().filter(|plugin| plugin.is_listed()).all(|plugin| plugin.update.is_none());
    current.then(|| Told::Fine(t("plug.all_current").into()))
}

fn summary(all: &UpdatedAll) -> String {
    let with = |wanted: Outcome| {
        let names = all.results.iter().filter(move |(_, outcome, _)| *outcome == wanted);
        names.map(|(name, ..)| name.as_str()).collect::<Vec<_>>().join(", ")
    };
    let mut out = Vec::new();
    for (outcome, id) in [(Outcome::Updated, "plug.all_updated"), (Outcome::NeedsReview, "plug.all_review")] {
        let names = with(outcome);
        if !names.is_empty() {
            out.push(ta(id, names));
        }
    }
    let failed = all.results.iter().filter(|(_, outcome, _)| *outcome == Outcome::Failed);
    out.extend(failed.map(|(name, _, detail)| tab("plug.all_failed", name, brief(detail))));
    out.extend(all.skipped.iter().map(|(name, reason)| tab("plug.all_skipped", name, brief(reason))));
    if out.is_empty() { t("plug.all_current").into() } else { out.join("\n") }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    #[test]
    fn long_reports_are_cut() {
        assert_eq!(brief("Blocked.\n\nScan: a, b"), "Blocked.");
        assert_eq!(brief(&"가".repeat(400)).chars().count(), 301);
    }

    #[test]
    fn a_summary_names_what_the_user_has_to_do() {
        crate::i18n::set_language(crate::i18n::Language::English);
        let result = |name: &str, outcome, detail: &str| (name.to_owned(), outcome, detail.to_owned());
        let all = UpdatedAll {
            results: vec![
                result("a", Outcome::Updated, ""),
                result("b", Outcome::Updated, ""),
                result("c", Outcome::NeedsReview, "adds tools"),
                result("d", Outcome::Failed, "no network\n\nlog"),
                result("e", Outcome::Current, ""),
            ],
            ..UpdatedAll::default()
        };
        assert_eq!(summary(&all), "Updated: a, b\nWaiting for your answer: c\nd was not updated: no network");
        assert_eq!(summary(&UpdatedAll::default()), "All plugins are up to date.");
    }

    #[test]
    fn a_plugin_that_waits_for_an_answer_is_not_a_success() {
        let all = |outcome| UpdatedAll {
            results: vec![("a".into(), Outcome::Updated, String::new()), ("b".into(), outcome, String::new())],
            ..UpdatedAll::default()
        };
        assert!(matches!(all_done(&all(Outcome::NeedsReview)), Told::Trouble(_)));
        assert!(matches!(all_done(&all(Outcome::Failed)), Told::Trouble(_)));
        assert!(matches!(all_done(&all(Outcome::Current)), Told::Fine(_)));
        let skipped = UpdatedAll { skipped: vec![("c".into(), "ls-remote failed".into())], ..all(Outcome::Current) };
        assert!(matches!(all_done(&skipped), Told::Partly(text) if text.contains("ls-remote failed")));
    }

    #[test]
    fn plugins_nobody_could_look_at_are_not_up_to_date() {
        crate::i18n::set_language(crate::i18n::Language::English);
        let mut checked = Checked { plugins: vec![Plugin { name: "a".into(), ..Plugin::default() }], unknown: vec![] };
        assert_eq!(found(&checked), Some(Told::Fine("All plugins are up to date.".into())));
        checked.unknown.push(("a".into(), "ls-remote failed: no route".into()));
        assert_eq!(found(&checked), Some(Told::Trouble("a could not be checked: ls-remote failed: no route".into())));
        // The list shows the button.
        checked = Checked { plugins: vec![Plugin { update: Some("2".into()), ..Plugin::default() }], unknown: vec![] };
        assert_eq!(found(&checked), None);
    }

    #[test]
    fn many_findings_are_counted() {
        let finding = Finding {
            severity: "high".into(),
            category: "execution".into(),
            file: "a.py".into(),
            line: 3,
            description: "runs a shell".into(),
        };
        let text = findings_text(&vec![finding; 10]);
        assert_eq!(text.lines().count(), 9);
        assert!(text.starts_with("• high · a.py:3 · runs a shell"));
    }

    #[test]
    fn a_question_belongs_to_the_agent_that_was_updated() {
        let plugin = Plugin { name: "a".into(), ..Plugin::default() };
        let more = Updated::NeedsConsent { sha: None, added: vec!["tools: x".into()] };
        let asked = question("work", &plugin, &Accepted::default(), &more).unwrap();
        assert_eq!((asked.profile.as_str(), &asked.plugin), ("work", &plugin));
        // A yes to what is added is none to a scan, and the other way round.
        let first = Accepted { additions: true, ..Accepted::default() };
        assert_eq!(asked.accepted, Some(first.clone()));
        let blocked = |can_accept| Updated::Blocked { sha: None, can_accept, findings: vec![], text: "eval".into() };
        let asked = question("work", &plugin, &first, &blocked(true)).unwrap();
        assert_eq!(asked.accepted, Some(Accepted { additions: true, findings: true, sha: None }));
        assert_eq!(question("work", &plugin, &first, &blocked(false)).unwrap().accepted, None);
        let done = Updated::Done {
            unchanged: false,
            warnings: vec![],
            restart_required: false,
            activation: Activation::default(),
            instead: None,
        };
        assert_eq!(question("work", &plugin, &first, &done), None);
        // An answer that finds its server left behind says so, too.
        assert!(matches!(left_behind("Home", &Ok(more)), Told::Trouble(_)));
        assert!(matches!(left_behind("Home", &Ok(done)), Told::Fine(_)));
        let landed = Landed::Done(Installed { instead: Some("a/b @ 1".into()), ..Installed::default() });
        assert!(matches!(left_behind("Home", &Ok(landed)), Told::Trouble(text) if text.contains("a/b @ 1")));
    }

    #[test]
    fn a_yes_belongs_to_the_commit_of_its_question() {
        crate::i18n::set_language(crate::i18n::Language::English);
        let plugin = Plugin { name: "a".into(), catalogue_name: Some("a".into()), ..Plugin::default() };
        let blocked = |sha: Option<&str>| Updated::Blocked {
            sha: sha.map(str::to_owned),
            can_accept: true,
            findings: vec![],
            text: "eval".into(),
        };
        let added = |sha: &str| Updated::NeedsConsent { sha: Some(sha.into()), added: vec!["tools: x".into()] };
        let asked = question("", &plugin, &Accepted::default(), &blocked(Some("1111111111111111"))).unwrap();
        assert!(asked.text.contains("Commit 11111111") && !asked.text.contains("newer version"));
        let yes = asked.accepted.unwrap();
        assert_eq!(yes.sha.as_deref(), Some("1111111111111111"));
        // The same commit asks for something more: both are agreed to then.
        let more = question("", &plugin, &yes, &added("1111111111111111")).unwrap().accepted.unwrap();
        assert!(more.additions && more.findings);
        // Another commit: the first yes is gone, and the user reads why.
        let asked = question("", &plugin, &yes, &added("2222222222222222")).unwrap();
        assert!(asked.text.starts_with("There is a newer version"));
        let other = asked.accepted.unwrap();
        assert!(other.additions && !other.findings && other.sha.as_deref() == Some("2222222222222222"));
        // Without a commit there is nothing to agree to.
        assert_eq!(question("", &plugin, &Accepted::default(), &blocked(None)).unwrap().accepted, None);
    }

    #[test]
    fn a_note_about_settings_holds_no_value() {
        crate::i18n::set_language(crate::i18n::Language::English);
        let refused = Error::Invalid("days: 'my value' is no number".into());
        assert!(!<Option<Plugin>>::blame(&refused).contains("my value"));
        let gone = left_behind("Home", &Err::<Option<Plugin>, _>(refused));
        assert!(matches!(gone, Told::Trouble(text) if text.contains("Home") && !text.contains("my value")));
    }

    #[test]
    fn a_name_alone_does_not_make_an_entry_installed() {
        let plugin = |from: Option<&str>| Plugin {
            name: "a".into(),
            catalogue_name: from.map(str::to_owned),
            ..Plugin::default()
        };
        assert!(is_from(&plugin(Some("a")), "a"));
        assert!(!is_from(&plugin(None), "a") && !is_from(&plugin(Some("b")), "a"));
    }

    #[test]
    fn a_busy_plugin_refuses_and_says_so() {
        crate::i18n::set_language(crate::i18n::Language::English);
        let (mut running, slot) = (Running::default(), |agent: &str| (agent.to_owned(), "a".to_owned()));
        running.start(&slot("work"), Work::Update).unwrap();
        let refused = running.start(&slot("work"), Work::Save).unwrap_err();
        assert!(said(&refused).starts_with("Another change to this plugin"));
        // The first change is still the one that runs, and the copy of another agent is free.
        assert_eq!(running.0[&slot("work")], Work::Update);
        running.start(&slot("home"), Work::Save).unwrap();
        running.0.remove(&slot("work"));
        running.start(&slot("work"), Work::Save).unwrap();
    }

    #[test]
    fn what_is_switched_off_runs_until_a_restart() {
        let due = |wait| Due { name: "a".into(), wait, missing: vec![] };
        let on = Plugin { status: Status::Enabled, ..Plugin::default() };
        let off = Plugin::default();
        assert!(due(Wait::Stop).holds(Some(&off)) && !due(Wait::Stop).holds(Some(&on)));
        assert!(due(Wait::Start).holds(Some(&on)) && !due(Wait::Start).holds(Some(&off)));
        // Uninstalled: its files are gone, its code is not.
        assert!(due(Wait::Stop).holds(None) && !due(Wait::Start).holds(None));
    }

    #[test]
    fn a_refused_install_can_have_left_the_plugin() {
        let there = [Plugin { name: "a".into(), ..Plugin::default() }];
        assert!(left_off(Some(false), &there, "a"));
        assert!(!left_off(Some(false), &[], "a"));
        // It was there before, or nobody knows.
        assert!(!left_off(Some(true), &there, "a") && !left_off(None, &there, "a"));
    }

    #[test]
    fn only_a_plugin_that_works_is_ready() {
        crate::i18n::set_language(crate::i18n::Language::English);
        let done = Installed { enabled: true, ..Installed::default() };
        assert_eq!(installed_text(&done), "Installed and ready.");
        // The switch was off. What the plugin is now, only the list knows.
        let quiet = |status| Installed { status, ..Installed::default() };
        assert_eq!(installed_text(&quiet(None)), "Installed.");
        assert_eq!(installed_text(&quiet(Some(Status::Enabled))), "Installed.");
        assert_eq!(installed_text(&quiet(Some(Status::Disabled))), "Installed, and switched off.");
        for waits in [
            Installed { restart_required: true, ..done.clone() },
            Installed { missing_env: vec!["KEY".into()], ..done.clone() },
        ] {
            assert_eq!(installed_text(&waits), "Installed.");
        }
        let activation = Activation { load_error: Some("no".into()), ..Activation::default() };
        assert_eq!(installed_text(&Installed { activation, ..done }), "Installed, but it could not be loaded.");
    }
}
