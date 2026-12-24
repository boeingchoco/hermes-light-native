//! What the app knows of the plugins of the server, and every call that changes one. The calls belong to this
//! entity and not to the page or a dialog: an install can take minutes, and its outcome is told wherever the user
//! is by then.

use super::catalogue::Catalogue;
use super::install;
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
    Accepted, Activation, Checked, Finding, Install, Installed, Outcome, Plugin, Updated, UpdatedAll,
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

/// An enabled plugin that the running gateway could not load.
struct Due {
    name: String,
    missing: Vec<String>,
}

/// Names the note about a [`Due`].
struct DueNote;

pub struct PluginStore {
    server: Entity<Server>,
    pub profile: String,
    /// Those of `profile`.
    pub plugins: Load<Vec<Plugin>>,
    pub auto_update: Option<bool>,
    pub catalogue: Load<Rc<Catalogue>>,
    busy: HashMap<Slot, Work>,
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
            busy: HashMap::new(),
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
    pub fn set_online(&mut self, online: bool, cx: &mut Context<Self>) {
        if !online {
            self.dropped = true;
            return;
        }
        // The gateway may have started anew, and nobody knows which plugins still wait for that.
        if std::mem::take(&mut self.dropped) {
            self.due.clear();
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
        let on = |id: &str| listed.iter().any(|plugin| plugin.id() == id && plugin.is_enabled());
        self.due.retain(|(owner, id), _| owner != profile || on(id));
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
        let own = |plugin: &&Plugin| match &plugin.catalogue_name {
            Some(name) => name == entry,
            None => plugin.name == entry,
        };
        self.plugins.ready()?.iter().find(own)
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

    pub fn is_reading_catalogue(&self) -> bool {
        self.reading_catalogue.is_some()
    }

    fn slot(&self, id: &str) -> Slot {
        (self.profile.clone(), id.to_owned())
    }

    pub fn work(&self, id: &str) -> Option<Work> {
        self.busy.get(&self.slot(id)).copied()
    }

    /// Whether the plugin waits for a restart, and the packages that the gateway lacks until then.
    pub fn due(&self, id: &str) -> Option<&[String]> {
        self.due.get(&self.slot(id)).map(|due| due.missing.as_slice())
    }

    pub fn all_due(&self) -> Vec<&str> {
        self.due.iter().filter(|((owner, _), _)| *owner == self.profile).map(|(_, due)| due.name.as_str()).collect()
    }

    // ---- changes ----

    /// Runs one change and hands its outcome to `done`, for the agent it was asked for.
    fn run<T: 'static, F: Future<Output = Result<T, Error>> + 'static>(
        &mut self,
        slot: Slot,
        work: Work,
        window: &mut Window,
        cx: &mut Context<Self>,
        call: impl FnOnce(Client, String) -> F,
        done: impl FnOnce(&mut Self, String, Result<T, Error>, &mut Window, &mut Context<Self>) + 'static,
    ) {
        if self.busy.contains_key(&slot) {
            return;
        }
        self.busy.insert(slot.clone(), work);
        let call = call(self.client(cx), slot.0.clone());
        cx.spawn_in(window, async move |this, cx| {
            let result = call.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy.remove(&slot);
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
                    this.settle((profile, id), &name, on && done.restart_required, &done.activation, window, cx);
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
        restart: bool,
        activation: &Activation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let note = SharedString::from(format!("{}/{}", slot.0, slot.1));
        for (server, reason) in &activation.failed_servers {
            let text = tab("plug.server_failed", server, reason);
            window.push_notification(Notification::warning(brief(&text)).title(name.to_owned()), cx);
        }
        if let Some(error) = &activation.load_error {
            window.push_notification(Notification::warning(brief(error)).title(name.to_owned()), cx);
        }
        if !restart {
            self.due.remove(&slot);
            return window.remove_notification1::<DueNote>(note, cx);
        }
        let missing = activation.missing_dependencies.clone();
        let text = match missing.as_slice() {
            [] => t("plug.restart_needed").to_owned(),
            missing => ta("plug.restart_packages", missing.join(", ")),
        };
        let profile = slot.0.clone();
        self.due.insert(slot, Due { name: name.to_owned(), missing });
        // The page has a card about it.
        if self.shown {
            return;
        }
        let this = cx.entity().downgrade();
        let note = Notification::warning(text).title(name.to_owned()).id1::<DueNote>(note).autohide(false);
        let note = note.action(move |_, _, cx| {
            let (this, profile) = (this.clone(), profile.clone());
            quiet_button("restart", cx).label(t("plug.restart")).on_click(cx.listener(move |note, _, window, cx| {
                let _ = this.update(cx, |this, cx| this.ask_restart(profile.clone(), window, cx));
                note.dismiss(window, cx);
            }))
        });
        window.push_notification(note, cx);
    }

    /// Puts the secrets into the `.env` of the agent, then the values. `told` gets a text when it failed.
    #[allow(clippy::too_many_arguments)]
    pub fn save(
        &mut self,
        profile: &str,
        id: &str,
        secrets: Vec<(String, String)>,
        values: Map<String, Value>,
        window: &mut Window,
        cx: &mut Context<Self>,
        told: impl FnOnce(Option<String>, &mut Window, &mut App) + 'static,
    ) {
        let key = id.to_owned();
        let call = |client: Client, profile: String| async move {
            for (name, value) in &secrets {
                client.set_env(&profile, name, value).await?;
            }
            // Also without a value: the gateway tells the plugin, whose servers may need the secret.
            client.set_plugin_fields(&profile, &key, values).await
        };
        self.run(
            (profile.to_owned(), id.to_owned()),
            Work::Save,
            window,
            cx,
            call,
            move |this, profile, result, window, cx| {
                let failure = result.as_ref().err().map(said);
                // A secret can be saved although the values were refused.
                this.put(&profile, result.unwrap_or_default(), cx);
                told(failure, window, cx);
            },
        );
    }

    pub fn update(&mut self, plugin: &Plugin, accepted: Accepted, window: &mut Window, cx: &mut Context<Self>) {
        let (id, plugin) = (plugin.id().to_owned(), plugin.clone());
        let key = id.clone();
        let call =
            move |client: Client, profile: String| async move { client.update_plugin(&profile, &key, accepted).await };
        self.run(self.slot(&id), Work::Update, window, cx, call, move |this, profile, result, window, cx| {
            let name = plugin.name.clone();
            match result {
                Ok(Updated::Done { unchanged: true, .. }) => {
                    window.push_notification(Notification::info(t("plug.is_current")).title(name), cx);
                }
                Ok(Updated::Done { warnings, restart_required, activation, .. }) => {
                    let text = lines([t("plug.updated").to_owned()].into_iter().chain(warnings));
                    window.push_notification(Notification::success(text).title(name.clone()), cx);
                    this.settle((profile, id), &name, restart_required, &activation, window, cx);
                }
                Ok(Updated::NeedsConsent { added, .. }) => {
                    let text = format!("{}\n\n{}", t("plug.adds"), bullets(added));
                    let accepted = Accepted { additions: true, ..accepted };
                    return this.ask_update(plugin, text, Some(accepted), window, cx);
                }
                Ok(Updated::Blocked { can_accept, findings, text }) => {
                    let intro = t(if can_accept { "plug.scan_caution" } else { "plug.scan_danger" });
                    let found = if findings.is_empty() { brief(&text) } else { findings_text(&findings) };
                    let accepted = can_accept.then_some(Accepted { findings: true, ..accepted });
                    return this.ask_update(plugin, format!("{intro}\n\n{found}"), accepted, window, cx);
                }
                Err(error) => fail(&error, ta("plug.fail_update", name), window, cx),
            }
            this.reload(cx);
        });
    }

    /// Nothing changed yet. `accepted` is what a yes means; without it there is nothing to say yes to.
    fn ask_update(
        &mut self,
        plugin: Plugin,
        text: String,
        accepted: Option<Accepted>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (this, profile, name) = (cx.entity().downgrade(), self.profile.clone(), plugin.name.clone());
        let ask = move |window: &mut Window, cx: &mut App| {
            let Some(accepted) = accepted else {
                return dialogs::tell(ta("plug.not_updated", &plugin.name), text.clone(), window, cx);
            };
            let (this, profile, plugin) = (this.clone(), profile.clone(), plugin.clone());
            let title = ta("plug.ask_update", &plugin.name);
            let ok = if accepted.findings { "plug.update_anyway" } else { "plug.update" };
            dialogs::confirm(title, text.clone(), t(ok), accepted.findings, window, cx, move |window, cx| {
                let _ = this.update(cx, |this, cx| {
                    // Another agent may be in use since the question came up.
                    if this.profile == profile {
                        this.update(&plugin, accepted, window, cx);
                    }
                });
            });
        };
        if self.shown {
            return ask(window, cx);
        }
        // In a chat a dialog would take the keys away from what the user types.
        let ask = Rc::new(ask);
        let note = Notification::warning(t("plug.update_waits")).title(name).autohide(false).action(move |_, _, cx| {
            let ask = ask.clone();
            quiet_button("review", cx).label(t("plug.review")).on_click(cx.listener(move |note, _, window, cx| {
                note.dismiss(window, cx);
                ask(window, cx);
            }))
        });
        window.push_notification(note, cx);
    }

    pub fn remove(&mut self, profile: &str, plugin: &Plugin, window: &mut Window, cx: &mut Context<Self>) {
        let (id, name) = (plugin.id().to_owned(), plugin.name.clone());
        let key = id.clone();
        let call = move |client: Client, profile: String| async move { client.remove_plugin(&profile, &key).await };
        self.run(
            (profile.to_owned(), id.clone()),
            Work::Remove,
            window,
            cx,
            call,
            move |this, profile, result, window, cx| {
                match result {
                    Ok(()) => {
                        this.settle((profile, id), &name, false, &Activation::default(), window, cx);
                        window.push_notification(Notification::success(t("plug.removed")).title(name), cx);
                    }
                    Err(error) => fail(&error, ta("plug.fail_remove", name), window, cx),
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
        told: impl FnOnce(&Result<Installed, Error>, &mut Window, &mut App) -> bool + 'static,
    ) {
        let label = id.to_owned();
        let call = |client: Client, profile: String| async move { client.install_plugin(&profile, &install).await };
        self.run(
            (profile.to_owned(), id.to_owned()),
            Work::Install,
            window,
            cx,
            call,
            move |this, profile, result, window, cx| {
                let seen = told(&result, window, cx);
                match result {
                    Ok(done) => this.tell_installed(profile, done, seen, window, cx),
                    Err(error) if !seen => fail(&error, ta("plug.fail_install", label), window, cx),
                    Err(_) => {}
                }
                this.reload(cx);
            },
        );
    }

    fn tell_installed(
        &mut self,
        profile: String,
        done: Installed,
        seen: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let state = match (done.enabled, done.activation.next_chat) {
            (false, _) => t("plug.installed_off"),
            (true, true) => t("plug.installed_next_chat"),
            (true, false) => t("plug.installed"),
        };
        let text = lines([state.to_owned()].into_iter().chain(done.warnings));
        window.push_notification(Notification::success(text).title(done.name.clone()), cx);
        self.settle(
            (profile.clone(), done.name.clone()),
            &done.name,
            done.enabled && done.restart_required,
            &done.activation,
            window,
            cx,
        );
        if done.missing_env.is_empty() || seen {
            return;
        }
        let (this, name, missing) = (cx.entity().downgrade(), done.name, done.missing_env);
        let text = ta("plug.needs_values", missing.join(", "));
        let note = Notification::warning(text).title(name.clone()).autohide(false).action(move |_, _, cx| {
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
        cx.spawn_in(window, async move |this, cx| {
            let answer = client.update_all_plugins(&profile).await;
            let _ = this.update_in(cx, |this, window, cx| {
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
        let client = self.client(cx);
        cx.spawn_in(window, async move |this, cx| {
            let answer = client.restart_gateway(&profile).await;
            let _ = this.update_in(cx, |this, window, cx| {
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

/// The gateway goes on with what it was asked for, whether or not its answer arrives.
pub fn is_uncertain(error: &Error) -> bool {
    matches!(error.reason(), "connection_lost" | "timeout")
}

pub fn said(error: &Error) -> String {
    match error.reason() {
        "connection_lost" | "timeout" => t("plug.uncertain").into(),
        "source_moved" => t("plug.source_moved").into(),
        "restart_failed" => t("plug.restart_failed").into(),
        _ => explain(error),
    }
}

fn fail(error: &Error, title: impl Into<SharedString>, window: &mut Window, cx: &mut App) {
    let note = Notification::error(brief(&said(error))).title(title);
    window.push_notification(note.autohide(!is_uncertain(error)), cx);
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

fn bullets(texts: Vec<String>) -> String {
    lines(texts.into_iter().map(|text| format!("• {text}")))
}

fn findings_text(findings: &[Finding]) -> String {
    let line = |finding: &Finding| {
        format!("{} · {}:{} · {}", finding.severity, finding.file, finding.line, finding.description)
    };
    let mut all: Vec<_> = findings.iter().take(FINDINGS).map(line).collect();
    if findings.len() > FINDINGS {
        all.push(ta("plug.more", findings.len() - FINDINGS));
    }
    bullets(all)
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
    fn into_notification(self, title: &'static str) -> Notification {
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
}
