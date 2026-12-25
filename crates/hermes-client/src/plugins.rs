//! The plugins of a profile and the catalogue they come from: what a gateway answers to `plugins.manage`,
//! and the typed calls for it.
//!
//! An install or an update can take minutes. The server runs it beside the socket, so nothing else waits for
//! it, and it goes on when the answer is lost. No such call is repeated here: after [`Error::ConnectionLost`]
//! or [`Error::Timeout`] read the list again to see what happened.

mod wire;

use crate::client::{Client, ConnState, USUAL};
use crate::error::{Error, Result};
use reqwest::Method;
use serde_json::{Map, Value, json};
use std::ops::ControlFlow;
use std::time::Duration;

/// Where the code of a plugin comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Source {
    /// Part of Hermes.
    Bundled,
    /// A folder in the plugins folder of the profile, without a known origin.
    #[default]
    User,
    Git,
    /// From the folder the agent works in.
    Project,
    /// From a Python package.
    Package,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Status {
    Enabled,
    Disabled,
    /// Installed and never switched on.
    #[default]
    Unused,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Tier {
    Official,
    Verified,
    Community,
}

/// How a server that belongs to a plugin stands. `Other` has a sentence that says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Link {
    Connected,
    /// It cannot work here until something is installed or replaced.
    Impossible,
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginServer {
    pub name: String,
    pub link: Link,
    pub sentence: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldKind {
    Text,
    Number,
    Switch,
    Choice,
    Secret,
    /// A list or an object.
    Json,
}

/// One entry of a plugin's `config_schema`.
#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    pub key: String,
    pub kind: FieldKind,
    pub label: String,
    pub description: String,
    pub required: bool,
    /// What applies now: the saved value or the default. Never the value of a secret.
    pub value: Value,
    pub choices: Vec<String>,
    /// The variable in the `.env` of the profile that holds a secret, and whether it is set.
    pub env: Option<String>,
    pub has_value: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plugin {
    /// The name the gateway knows it by, such as `image_gen/fal`. Switching needs it.
    pub key: Option<String>,
    pub name: String,
    pub version: String,
    pub description: String,
    pub source: Source,
    pub status: Status,
    /// Made of skills and servers only, without code for Hermes.
    pub portable: bool,
    /// The folder on the gateway's machine.
    pub install_dir: String,
    /// It also has a `plugin.js` for a window.
    pub desktop_half: bool,
    pub fields: Vec<Field>,
    pub servers: Vec<PluginServer>,
    pub tools: Vec<String>,
    pub catalogue_name: Option<String>,
    pub tier: Option<Tier>,
    pub installed_sha: Option<String>,
    /// The user chose this commit of a plugin from outside the catalogue; it is never updated.
    pub pinned_sha: Option<String>,
    /// A newer version, by its label or its commit. Empty when only its existence is known.
    pub update: Option<String>,
}

/// Bundled plugins that are switched like installed ones. The rest is set up elsewhere.
const MANAGEABLE: [&str; 2] = ["disk-cleanup", "security-guidance"];
const ELSEWHERE: [&str; 3] = ["dashboard_auth/", "model-providers/", "platforms/"];

impl Plugin {
    pub fn id(&self) -> &str {
        self.key.as_deref().unwrap_or(&self.name)
    }

    pub fn is_enabled(&self) -> bool {
        self.status == Status::Enabled
    }

    /// Whether it belongs in a list for the user, by the rule of the desktop app.
    pub fn is_listed(&self) -> bool {
        if self.source == Source::Bundled {
            return MANAGEABLE.contains(&self.id());
        }
        !self.key.as_ref().is_some_and(|key| ELSEWHERE.iter().any(|prefix| key.starts_with(prefix)))
    }

    pub fn is_removable(&self) -> bool {
        matches!(self.source, Source::User | Source::Git)
    }
}

/// What has to start anew before a change counts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Restart {
    /// The process that serves the messaging apps; see [`Client::restart_gateway`].
    pub gateway: bool,
    /// The process that this client talks to. A restart of the gateway does not restart it.
    pub backend: bool,
}

impl Restart {
    pub fn is_due(self) -> bool {
        self.gateway || self.backend
    }
}

/// What a plugin brought to the running gateway, and what still waits.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Activation {
    /// Tools and prompts that open chats do not get. New chats do.
    pub next_chat: bool,
    /// Servers that did not start, with the reason.
    pub failed_servers: Vec<(String, String)>,
    /// Python packages the running gateway cannot load before a restart.
    pub missing_dependencies: Vec<String>,
    pub load_error: Option<String>,
}

/// The answer to switching a plugin.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Switched {
    pub unchanged: bool,
    pub restart: Restart,
    pub activation: Activation,
    /// The row as it is now.
    pub plugin: Option<Plugin>,
}

/// What an install is asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Origin {
    /// The entry as the user saw it. The gateway takes only its name, and the catalogue can change.
    Catalogue(Box<Entry>),
    /// A git address or `owner/repo`, and the commit when the user names one.
    Git { source: String, commit: Option<String> },
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Capabilities {
    /// The id and what it allows, in the order the plugin declares them.
    pub declared: Vec<(String, String)>,
    /// Names the set: a consent holds only for it.
    pub hash: String,
}

/// What a source holds. Nothing was installed or run for it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Inspection {
    pub name: String,
    pub agent_half: bool,
    pub desktop_half: bool,
    /// The commit that was read. An install is held to it.
    pub sha: String,
    pub warnings: Vec<String>,
    /// The address is not encrypted or is a folder of the gateway's machine.
    pub insecure: bool,
    pub capabilities: Option<Capabilities>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Install {
    pub origin: Origin,
    /// What the user saw and agreed to. Without it nothing is sent.
    pub reviewed: Inspection,
    pub enable: bool,
    /// Replaces an installed copy, and accepts a scan that asks for caution.
    pub force: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Installed {
    pub name: String,
    pub enabled: bool,
    pub warnings: Vec<String>,
    /// Variables the plugin needs and that are not set.
    pub missing_env: Vec<String>,
    pub known_issues: Vec<String>,
    pub restart: Restart,
    pub activation: Activation,
    /// What it is after the install, when the gateway could be asked for it. A copy that was on stays on.
    pub status: Option<Status>,
    /// What the gateway names as the source, when that is not what was reviewed.
    pub instead: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    pub severity: String,
    pub category: String,
    pub file: String,
    pub line: i64,
    pub description: String,
}

/// The answer to an update. Everything but `Done` changed nothing.
#[derive(Clone, Debug, PartialEq)]
pub enum Updated {
    Done {
        unchanged: bool,
        warnings: Vec<String>,
        restart: Restart,
        activation: Activation,
        /// The commit it is at now, when the user agreed to another one.
        instead: Option<String>,
    },
    /// The new version may do more. Each line names what is added.
    NeedsConsent { sha: Option<String>, added: Vec<String> },
    /// The scan found something. Only a scan that asks for caution can be accepted.
    Blocked {
        /// `None` for a plugin from outside the catalogue: the gateway does not say what it read.
        sha: Option<String>,
        can_accept: bool,
        findings: Vec<Finding>,
        text: String,
    },
}

/// What the user agreed to for one update.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Accepted {
    pub additions: bool,
    pub findings: bool,
    /// The commit that the question named.
    pub sha: Option<String>,
}

impl Accepted {
    pub fn is_any(&self) -> bool {
        self.additions || self.findings
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Updated,
    Current,
    /// Nothing changed: its own update asks the user.
    NeedsReview,
    Failed,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UpdatedAll {
    /// The plugin, how it went, and a text for a failure.
    pub results: Vec<(String, Outcome, String)>,
    pub skipped: Vec<(String, String)>,
    pub current: i64,
}

/// The answer to a look for updates.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Checked {
    pub plugins: Vec<Plugin>,
    /// Plugins that may have an update nobody could look for, and why.
    pub unknown: Vec<(String, String)>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub title: String,
    pub description: String,
    pub maintainer: String,
    pub tier: Option<Tier>,
    pub category: String,
    pub version: String,
    pub repo: String,
    pub sha: String,
    pub subdir: String,
    pub docs_url: String,
    pub requires_hermes: String,
    pub platforms: Vec<String>,
    pub screenshots: Vec<String>,
    pub known_issues: Vec<String>,
    pub tools: Vec<String>,
    pub hooks: Vec<String>,
    pub middleware: Vec<String>,
    pub requires_env: Vec<String>,
}

impl Entry {
    pub fn label(&self) -> &str {
        if self.title.is_empty() { &self.name } else { &self.title }
    }

    /// The repository, with `#folder` when the plugin is not at its top.
    pub fn source(&self) -> String {
        if self.subdir.is_empty() { self.repo.clone() } else { format!("{}#{}", self.repo, self.subdir) }
    }

    /// Whether both lead to the same code. One repository can hold many plugins at the same commit.
    pub fn is_same_code(&self, other: &Entry) -> bool {
        self.name == other.name && self.source() == other.source() && self.sha.eq_ignore_ascii_case(&other.sha)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Lookup {
    Found(Box<Entry>),
    Unknown,
    /// The gateway cannot reach the catalogue now.
    Unavailable,
}

/// One thing in the folder of plugins for a window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DesktopEntry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
}

/// The gateway clones, scans and installs packages; its own limit for one step of git is five minutes.
const LONG: Duration = Duration::from_secs(600);
const LIST: Duration = Duration::from_secs(60);
const RESTART_POLLS: u32 = 18;
const RESTART_PAUSE: Duration = Duration::from_millis(1200);

impl Client {
    pub async fn plugins(&self, profile: &str) -> Result<Vec<Plugin>> {
        let answer = self.manage("list", profile, json!({}), LIST).await?;
        Ok(wire::plugins(&answer))
    }

    /// Looks for updates of every installed plugin and answers with the list as it is then.
    pub async fn check_plugins(&self, profile: &str) -> Result<Checked> {
        Ok(wire::checked(&self.manage("check", profile, json!({}), LONG).await?))
    }

    /// Not to be repeated: a second time it says that nothing changed, and not that a restart is due.
    pub async fn switch_plugin(&self, profile: &str, key: &str, enable: bool) -> Result<Switched> {
        let answer = self.change("toggle", profile, json!({"key": key, "enable": enable}), LONG).await?;
        Ok(wire::switched(&answer))
    }

    /// Reads a source without installing or running anything. Safe to repeat. Of an entry it reads the
    /// repository, folder and commit given here, not what the gateway finds under the name.
    pub async fn inspect_plugin(&self, profile: &str, origin: &Origin) -> Result<Inspection> {
        let answer = self.manage("inspect", profile, wire::source(origin), LONG).await?;
        wire::inspection(&answer)
    }

    /// Installs exactly the commit of the review. When the source moved on since, or its capabilities are
    /// others, the gateway refuses with the reason `source_moved` and nothing changes. Every other refusal is
    /// `refused` with a sentence, and not each of them left nothing behind: a plugin that cannot be switched
    /// on stays installed.
    pub async fn install_plugin(&self, profile: &str, install: &Install) -> Result<Installed> {
        let params = wire::install(install)?;
        if let Origin::Catalogue(entry) = &install.origin
            && !matches!(self.find_plugin(&entry.name).await?, Lookup::Found(now) if now.is_same_code(entry))
        {
            return Err(wire::error("source_moved", "The entry in the catalogue changed."));
        }
        let mut installed = wire::installed(&self.change("install", profile, params, LONG).await?);
        let rows = self.plugins(profile).await.unwrap_or_default();
        let row = rows.into_iter().find(|row| row.name == installed.name);
        installed.status = row.as_ref().map(|row| row.status);
        // The gateway resolves the name once more, after the look above.
        if let Origin::Catalogue(entry) = &install.origin {
            let entry_now = self.find_plugin(&entry.name).await.unwrap_or(Lookup::Unavailable);
            installed.instead = wire::instead(entry, &install.reviewed, row.as_ref(), &entry_now);
        }
        Ok(installed)
    }

    /// A yes holds only for the commit that the question named. When the catalogue has another one by now, the
    /// gateway is asked again without the yes, and answers with a new question.
    pub async fn update_plugin(&self, profile: &str, plugin: &Plugin, accepted: &Accepted) -> Result<Updated> {
        let target = match &plugin.catalogue_name {
            Some(name) => match self.find_plugin(name).await {
                Ok(Lookup::Found(entry)) => Some(entry.sha),
                _ => None,
            },
            None => None,
        };
        let moved = plugin.catalogue_name.is_some() && (target.is_none() || accepted.sha != target);
        let accepted = if moved { Accepted::default() } else { accepted.clone() };
        let params =
            json!({"name": plugin.id(), "accept_capabilities": accepted.additions, "force": accepted.findings});
        wire::updated(&self.change("update", profile, params, LONG).await?, target, &accepted)
    }

    /// Runs every update that needs no answer of the user.
    pub async fn update_all_plugins(&self, profile: &str) -> Result<UpdatedAll> {
        Ok(wire::updated_all(&self.change("update_all", profile, json!({}), LONG).await?))
    }

    pub async fn remove_plugin(&self, profile: &str, id: &str) -> Result<()> {
        self.change("remove", profile, json!({"name": id}), LONG).await.map(drop)
    }

    /// Only the changed values. A secret goes to [`Client::set_env`] first; an empty map after it makes the
    /// gateway tell the plugin.
    pub async fn set_plugin_fields(
        &self,
        profile: &str,
        key: &str,
        values: Map<String, Value>,
    ) -> Result<Option<Plugin>> {
        let answer = self.change("settings", profile, json!({"key": key, "values": values}), LIST).await?;
        Ok(wire::plugin(&answer["plugin"]))
    }

    /// Whether the gateway updates the plugins of the profile by itself.
    pub async fn plugin_auto_update(&self, profile: &str) -> Result<bool> {
        Ok(self.manage("auto_update", profile, json!({}), USUAL).await?["auto_apply"] == true)
    }

    pub async fn set_plugin_auto_update(&self, profile: &str, on: bool) -> Result<bool> {
        Ok(self.change("auto_update", profile, json!({"enable": on}), USUAL).await?["auto_apply"] == true)
    }

    /// The whole catalogue, several megabytes. It is the same for all profiles.
    pub async fn plugin_catalogue(&self) -> Result<Vec<Entry>> {
        // The gateway itself takes 16 MiB from the catalogue, and the entries grow on their way here.
        const LARGEST: usize = 48 << 20;
        let path = "/api/dashboard/plugins/catalog";
        Ok(wire::catalogue(&self.get_within(path, LARGEST, Duration::from_secs(120)).await?))
    }

    pub async fn find_plugin(&self, name: &str) -> Result<Lookup> {
        wire::lookup(&self.call_within("plugins.catalog.lookup", json!({"name": name}), LIST).await?)
    }

    /// Puts a variable into the `.env` of the profile. The value is not kept or logged here.
    pub async fn set_env(&self, profile: &str, key: &str, value: &str) -> Result<()> {
        let path = wire::with_profile("/api/env", profile, &[]);
        self.rest(Method::PUT, &path, Some(json!({"key": key, "value": value})), USUAL).await.map(drop)
    }

    /// The agents that share the gateway of `profile`. A restart stops the running turns of them all. Empty
    /// when it is not shared.
    pub async fn gateway_shared_with(&self, profile: &str) -> Result<Vec<String>> {
        let status = self.get(&wire::with_profile("/api/status", profile, &[])).await?;
        Ok(crate::wire::strings(&status["gateway_shared_with"]))
    }

    /// Stops the running turns, starts the gateway anew and waits until it is back. Fails with the reason
    /// `restart_failed`, or `restart_silent` when nothing answers in the end. Only for a wish of the user, and
    /// never sent twice.
    pub async fn restart_gateway(&self, profile: &str) -> Result<()> {
        self.rest(Method::POST, &wire::with_profile("/api/gateway/restart", profile, &[]), None, USUAL).await?;
        let status = wire::with_profile("/api/actions/gateway-restart/status", profile, &[("lines", "1")]);
        let mut last = Err(Error::Offline);
        for _ in 0..RESTART_POLLS {
            self.pause(RESTART_PAUSE).await;
            last = match wire::restarted(self.get(&status).await) {
                ControlFlow::Break(outcome) => return outcome,
                ControlFlow::Continue(so_far) => so_far,
            };
        }
        last
    }

    // ---- The half of a plugin that belongs to a window ----
    //
    // Only `hermes webapp` offers these routes, for a window in the browser. `hermes serve` and the dashboard
    // do not know them, which is `None` here.

    /// The folder with the plugins for a window, after the gateway put the halves of its packages there.
    pub async fn desktop_plugins_root(&self) -> Result<Option<String>> {
        let answer = wire::offered(self.get("/api/desktop-plugins/root").await)?;
        Ok(answer.map(|answer| crate::wire::text(&answer["root"])))
    }

    /// The content of the root or of one plugin folder in it.
    pub async fn desktop_plugins_in(&self, folder: &str) -> Result<Option<Vec<DesktopEntry>>> {
        let answer = self.get(&wire::with_profile("/api/desktop-plugins/list", "", &[("path", folder)])).await;
        Ok(wire::offered(answer)?.map(|answer| wire::desktop_entries(&answer)))
    }

    /// The text of a `plugin.js` or `plugin.json`.
    pub async fn read_desktop_plugin(&self, path: &str) -> Result<Option<String>> {
        let answer = self.get(&wire::with_profile("/api/desktop-plugins/read", "", &[("path", path)])).await;
        Ok(wire::offered(answer)?.map(|answer| crate::wire::text(&answer["text"])))
    }

    /// Copies the halves again after an install, an update or a removal. Answers with the packages it
    /// refused.
    pub async fn reconcile_desktop_plugins(&self) -> Result<Option<Value>> {
        wire::offered(self.rest(Method::POST, "/api/desktop-plugins/reconcile", None, LIST).await)
    }

    /// Takes the half from the package that `profile` has installed.
    pub async fn adopt_desktop_plugin(&self, profile: &str, name: &str) -> Result<Option<Value>> {
        let body = json!({"name": name, "profile": profile});
        wire::offered(self.rest(Method::POST, "/api/desktop-plugins/adopt", Some(body), LIST).await)
    }

    /// One `plugins.manage` call that only reads.
    async fn manage(&self, action: &str, profile: &str, params: Value, limit: Duration) -> Result<Value> {
        let answer = self.call_within("plugins.manage", wire::params(action, profile, params), limit).await;
        answer.map_err(wire::spoken)
    }

    /// One that changes something. It is not kept for later: the user would no longer expect it.
    async fn change(&self, action: &str, profile: &str, params: Value, limit: Duration) -> Result<Value> {
        if !matches!(self.state(), ConnState::Online { .. }) {
            return Err(Error::Offline);
        }
        self.manage(action, profile, params, limit).await
    }
}
