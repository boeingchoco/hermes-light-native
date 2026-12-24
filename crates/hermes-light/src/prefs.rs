//! Settings of this app and small bits of state that survive a restart. Nothing here is secret.

use crate::{i18n::Language, theme::Appearance};
use gpui_kit::{App, Global};
use hermes_client::store::replace;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub appearance: Appearance,
    pub language: Language,
    /// Percent of the normal text size.
    pub text_size: u32,
    pub technical_tools: bool,
    pub sidebar_width: f32,
    pub sidebar_open: bool,
    pub notify: Notify,
    /// x, y, width, height, maximised.
    pub window: Option<(f32, f32, f32, f32, bool)>,
    pub last_profile: HashMap<String, String>,
    pub last_chat: HashMap<String, String>,
    /// Unsent text by `connection/profile/chat`.
    pub drafts: HashMap<String, String>,
    /// Connections removed since the start of the app.
    #[serde(skip)]
    removed: HashSet<String>,
}

impl Prefs {
    /// Drops what is kept for a connection. It also stays away: a chat hands over its draft when it closes, which
    /// can be after the removal.
    pub fn forget(&mut self, connection: &str) {
        self.removed.insert(connection.to_owned());
    }

    fn tidy(&mut self) {
        if !self.removed.is_empty() {
            let keep = |key: &str| !self.removed.contains(key.split('/').next().unwrap_or_default());
            for map in [&mut self.last_profile, &mut self.last_chat, &mut self.drafts] {
                map.retain(|key, _| keep(key));
            }
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Notify {
    pub enabled: bool,
    pub approval: bool,
    pub input: bool,
    pub done: bool,
    pub error: bool,
}

impl Default for Notify {
    fn default() -> Self {
        Self { enabled: true, approval: true, input: true, done: true, error: true }
    }
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            appearance: Appearance::System,
            language: Language::System,
            text_size: 100,
            technical_tools: false,
            sidebar_width: 300.,
            sidebar_open: true,
            notify: Notify::default(),
            window: None,
            last_profile: HashMap::new(),
            last_chat: HashMap::new(),
            drafts: HashMap::new(),
            removed: HashSet::new(),
        }
    }
}

/// Numbers the writes. Only the newest one may reach the file.
static NEWEST: AtomicU64 = AtomicU64::new(0);
static WRITING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Global handles every view needs.
pub struct Env {
    pub rt: tokio::runtime::Handle,
    pub dir: PathBuf,
    pub prefs: Prefs,
}

impl Global for Env {}

impl Env {
    pub fn get(cx: &App) -> &Env {
        cx.global::<Env>()
    }

    /// Edits the settings and writes them in the background.
    pub fn edit(cx: &mut App, f: impl FnOnce(&mut Prefs)) {
        let env = cx.global_mut::<Env>();
        f(&mut env.prefs);
        env.prefs.tidy();
        let (path, json) = (env.dir.join("settings.json"), serde_json::to_vec_pretty(&env.prefs));
        if let Ok(json) = json {
            let version = NEWEST.fetch_add(1, Ordering::Relaxed) + 1;
            env.rt.spawn(async move {
                let _guard = WRITING.lock().await;
                if version != NEWEST.load(Ordering::Relaxed) {
                    return; // A later edit writes everything.
                }
                let _ = tokio::task::spawn_blocking(move || write(&path, "tmp", &json)).await;
            });
        }
    }
}

/// Writes the settings at once: background work ends with the app.
pub fn save_now(cx: &App) {
    let env = Env::get(cx);
    if let Ok(json) = serde_json::to_vec_pretty(&env.prefs) {
        // An older write must not come after this one.
        NEWEST.fetch_add(1, Ordering::Relaxed);
        let _guard = WRITING.blocking_lock();
        write(&env.dir.join("settings.json"), "quit.tmp", &json);
    }
}

/// `temp` is the extension of the file until it is complete.
fn write(path: &Path, temp: &str, json: &[u8]) {
    let temp = path.with_extension(temp);
    if let Err(error) = std::fs::write(&temp, json).and_then(|()| replace(&temp, path)) {
        log::warn!("cannot save the settings: {error}");
    }
}

/// Damaged or missing settings fall back to the defaults.
pub fn load(dir: &Path) -> Prefs {
    std::fs::read(dir.join("settings.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// `%APPDATA%\HermesLightNative`, or `$HERMES_LIGHT_DATA` when set.
pub fn data_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("HERMES_LIGHT_DATA") {
        return dir.into();
    }
    let base = std::env::var_os("APPDATA")
        .or_else(|| std::env::var_os("XDG_CONFIG_HOME"))
        .map(PathBuf::from)
        .or_else(|| std::env::home_dir().map(|h| h.join(".config")))
        .unwrap_or_else(std::env::temp_dir);
    base.join("HermesLightNative")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_removed_connection_leaves_nothing_behind() {
        let entries = |ids: &[&str], rest: &str| -> HashMap<String, String> {
            ids.iter().map(|id| (format!("{id}{rest}"), "x".to_owned())).collect()
        };
        let mut prefs = Prefs {
            last_profile: entries(&["home", "office"], ""),
            last_chat: entries(&["home", "office"], "/default"),
            drafts: entries(&["home", "office"], "/default/new"),
            ..Prefs::default()
        };
        prefs.forget("home");
        prefs.tidy();
        prefs.drafts.insert("home/default/new".into(), "handed over late".into());
        prefs.tidy();
        assert_eq!(prefs.last_profile, entries(&["office"], ""));
        assert_eq!(prefs.last_chat, entries(&["office"], "/default"));
        assert_eq!(prefs.drafts, entries(&["office"], "/default/new"));
    }
}
