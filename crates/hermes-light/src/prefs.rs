//! Settings of this app and small bits of state that survive a restart. Nothing here is secret.

use crate::i18n::Language;
use crate::outbox::Kept;
use crate::theme::{Appearance, Saved};
use gpui_kit::{App, Global};
use hermes_client::store::{patiently, replace};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    /// For profiles without a mode of their own.
    pub appearance: Appearance,
    #[serde(deserialize_with = "Saved::read")]
    pub themes: Saved,
    pub language: Language,
    /// Percent of the normal text size.
    pub text_size: u32,
    pub technical_tools: bool,
    pub sidebar_width: f32,
    pub sidebar_open: bool,
    pub notify: Notify,
    /// x, y, width, height, maximised.
    pub window: Option<(f32, f32, f32, f32, bool)>,
    /// The screen with that window. Its scaling is the unit of the position.
    pub screen: Option<String>,
    pub last_profile: HashMap<String, String>,
    pub last_chat: HashMap<String, String>,
    /// Unsent text by `connection/profile/chat`.
    pub drafts: HashMap<String, String>,
    /// Messages the server has not taken, by the same key.
    pub unsent: HashMap<String, Kept>,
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
            self.unsent.retain(|key, _| keep(key));
            self.themes.retain(keep);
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
            themes: Saved::default(),
            language: Language::System,
            text_size: 100,
            technical_tools: false,
            sidebar_width: 300.,
            sidebar_open: true,
            notify: Notify::default(),
            window: None,
            screen: None,
            last_profile: HashMap::new(),
            last_chat: HashMap::new(),
            drafts: HashMap::new(),
            removed: HashSet::new(),
            unsent: HashMap::new(),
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
    let written = std::fs::File::create(&temp).and_then(|mut file| {
        file.write_all(json)?;
        // A power cut must not leave the new name on an empty file.
        file.sync_all()
    });
    if let Err(error) = written.and_then(|()| replace(&temp, path)) {
        log::warn!("cannot save the settings: {error}");
    }
}

/// Nothing when the file is damaged.
fn read(dir: &Path) -> io::Result<Option<Prefs>> {
    match patiently(|| std::fs::read(dir.join("settings.json"))) {
        Ok(json) => Ok(serde_json::from_slice(&json).ok()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Some(Prefs::default())),
        Err(error) => Err(error),
    }
}

/// Settings that cannot be read fall back to the defaults.
pub fn load(dir: &Path) -> Prefs {
    read(dir).ok().flatten().unwrap_or_default()
}

/// The settings for the copy that will write them. Drafts and unsent messages are in the file, so a damaged one is kept
/// aside, and one that another program holds is an error: the defaults would take its place.
pub fn take(dir: &Path) -> io::Result<Prefs> {
    if let Some(prefs) = read(dir)? {
        return Ok(prefs);
    }
    log::warn!("the settings are damaged");
    let path = dir.join("settings.json");
    replace(&path, &path.with_extension("damaged"))?;
    Ok(Prefs::default())
}

/// `%APPDATA%\HermesLightNative`, or `$HERMES_LIGHT_DATA` when set.
pub fn data_dir() -> PathBuf {
    folder(|name| std::env::var_os(name))
}

fn folder(variable: impl Fn(&str) -> Option<OsString>) -> PathBuf {
    // An empty variable would put the files into whatever folder the app started in.
    let set = |name| variable(name).filter(|value| !value.is_empty()).map(PathBuf::from);
    if let Some(dir) = set("HERMES_LIGHT_DATA") {
        return dir;
    }
    let base = set("APPDATA")
        .or_else(|| set("XDG_CONFIG_HOME"))
        .or_else(|| std::env::home_dir().map(|h| h.join(".config")))
        .unwrap_or_else(std::env::temp_dir);
    base.join("HermesLightNative")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    #[test]
    fn a_removed_connection_leaves_nothing_behind() {
        let entries = |ids: &[&str], rest: &str| -> HashMap<String, String> {
            ids.iter().map(|id| (format!("{id}{rest}"), "x".to_owned())).collect()
        };
        let mut prefs = Prefs {
            last_profile: entries(&["home", "office"], ""),
            last_chat: entries(&["home", "office"], "/default"),
            drafts: entries(&["home", "office"], "/default/new"),
            unsent: ["home/default/new", "office/default/new"].map(|key| (key.to_owned(), Kept::default())).into(),
            ..Prefs::default()
        };
        prefs.forget("home");
        prefs.tidy();
        prefs.drafts.insert("home/default/new".into(), "handed over late".into());
        prefs.tidy();
        assert_eq!(prefs.last_profile, entries(&["office"], ""));
        assert_eq!(prefs.last_chat, entries(&["office"], "/default"));
        assert_eq!(prefs.drafts, entries(&["office"], "/default/new"));
        assert_eq!(prefs.unsent.keys().collect::<Vec<_>>(), ["office/default/new"]);
    }

    #[test]
    fn damaged_settings_are_kept_aside() {
        let dir = std::env::temp_dir().join(format!("hln-prefs-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        let names = || std::fs::read_dir(&dir).unwrap().flatten().map(|file| file.file_name()).collect::<Vec<_>>();
        let take = |dir: &Path| take(dir).unwrap();
        assert_eq!(take(&dir).text_size, 100);
        assert!(names().is_empty(), "missing settings are no damage");

        let json = serde_json::to_vec(&Prefs { text_size: 125, ..Prefs::default() }).unwrap();
        write(&dir.join("settings.json"), "tmp", &json);
        assert_eq!((take(&dir).text_size, names().len()), (125, 1));

        write(&dir.join("settings.json"), "tmp", &json[..json.len() / 2]);
        assert_eq!((load(&dir).text_size, names()), (100, vec!["settings.json".into()]));
        assert_eq!((take(&dir).text_size, names()), (100, vec!["settings.damaged".into()]));

        // Something that is there but cannot be read.
        std::fs::create_dir(dir.join("settings.json")).unwrap();
        assert!(super::take(&dir).is_err(), "the defaults must not take its place");
        assert!(dir.join("settings.json").is_dir());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_empty_variable_is_not_a_folder() {
        let folder = |set: &'static [(&str, &str)]| {
            folder(|name| set.iter().find(|(key, _)| *key == name).map(|(_, value)| value.into()))
        };
        assert_eq!(folder(&[("HERMES_LIGHT_DATA", "/data"), ("APPDATA", "/app")]), Path::new("/data"));
        assert_eq!(folder(&[("HERMES_LIGHT_DATA", ""), ("APPDATA", "/app")]), Path::new("/app/HermesLightNative"));
        assert_eq!(folder(&[("APPDATA", ""), ("XDG_CONFIG_HOME", "/xdg")]), Path::new("/xdg/HermesLightNative"));
    }
}
