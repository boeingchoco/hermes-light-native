//! The desktop halves on this computer, what the user chose for them and what they store.
//! Discovery and choices never execute the module. The exact approved bytes
//! are checked a second time when the worker starts.
use super::{MAX_SOURCE, Pin};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
};
use uuid::Uuid;

/// Bytes of the JSON, as `storage` of the bundle counts them.
const QUOTA: usize = 128 << 10;
/// The full app and the gateway ship these. A download must not take their place or reach their server parts.
const BUNDLED: [&str; 4] = ["hermes-achievements", "hermes-bots", "kanban", "radio"];

#[derive(Clone)]
pub struct Item {
    /// The folder, which is also the id of the plugin.
    pub name: String,
    /// The catalogue entry it came from. Its name can be another one.
    pub entry: Option<String>,
    pub owned: bool,
    pub changed: bool,
    pub on: bool,
    pub digest: String,
    /// What the stored values belong to. Another project can take the name of one that was removed.
    values: Value,
    approval: String,
    app: PathBuf,
    folder: PathBuf,
}

fn safe_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 96
        && s.as_bytes()[0].is_ascii_alphanumeric()
        && !s.ends_with('.')
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))
        && !matches!(
            s.split('.').next().unwrap().to_ascii_uppercase().as_str(),
            "CON"
                | "PRN"
                | "AUX"
                | "NUL"
                | "COM1"
                | "COM2"
                | "COM3"
                | "COM4"
                | "COM5"
                | "COM6"
                | "COM7"
                | "COM8"
                | "COM9"
                | "LPT1"
                | "LPT2"
                | "LPT3"
                | "LPT4"
                | "LPT5"
                | "LPT6"
                | "LPT7"
                | "LPT8"
                | "LPT9"
        )
}

/// The name for a reviewed file: the `id` in it, because the plugin starts and reaches its server part only under that
/// one. A file that computes its id gets the name of the entry. `None` when nobody may install under it.
pub fn name_for(pin: &Pin, id: Option<&str>) -> Option<String> {
    let name = id.unwrap_or(&pin.name);
    (safe_name(name) && !BUNDLED.contains(&name.to_ascii_lowercase().as_str())).then(|| name.to_owned())
}

/// Whether a folder on this computer has this name. Windows does not tell `Radio` from `radio`.
pub fn is_taken(app: &Path, home: Option<&Path>, name: &str) -> bool {
    [Some(app), home].into_iter().flatten().any(|base| {
        let entries = fs::read_dir(base.join("desktop-plugins")).into_iter().flatten().flatten();
        entries.into_iter().any(|entry| entry.file_name().to_string_lossy().eq_ignore_ascii_case(name))
    })
}

fn hash(bytes: &[u8]) -> String {
    let digest = ring::digest::digest(&ring::digest::SHA256, bytes);
    digest.as_ref().iter().map(|byte| format!("{byte:02x}")).collect()
}

fn invalid() -> io::Error {
    io::ErrorKind::InvalidData.into()
}

fn plain(path: &Path) -> io::Result<fs::Metadata> {
    let meta = path.symlink_metadata()?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return Err(invalid());
        }
    }
    if meta.is_symlink() {
        return Err(invalid());
    }
    Ok(meta)
}
fn directory(path: &Path) -> io::Result<()> {
    if !plain(path)?.is_dir() {
        return Err(invalid());
    }
    Ok(())
}
fn create(path: &Path) -> io::Result<()> {
    if !path.exists() {
        fs::create_dir(path)?
    }
    directory(path)
}
fn read(path: &Path, max: usize) -> io::Result<String> {
    let meta = plain(path)?;
    if !meta.is_file() || meta.len() > max as u64 {
        return Err(invalid());
    }
    let mut text = String::new();
    fs::File::open(path)?.take(max as u64 + 1).read_to_string(&mut text)?;
    if text.len() != meta.len() as usize {
        return Err(invalid());
    }
    Ok(text)
}
fn code(folder: &Path) -> io::Result<String> {
    directory(folder.parent().ok_or_else(invalid)?)?;
    directory(folder)?;
    let source = read(&folder.join("plugin.js"), MAX_SOURCE)?;
    if source.is_empty() {
        return Err(invalid());
    }
    Ok(source)
}

#[derive(Serialize, Deserialize)]
struct Origin {
    pin: Pin,
    name: String,
    digest: String,
    installation: String,
}

/// Where an installed screen comes from, whatever its version. GitHub does not tell `Org/Project` from `org/project`.
fn origin_of(pin: &Pin) -> Value {
    let project = pin.repo.strip_prefix("https://github.com/").unwrap_or(&pin.repo);
    let project = project.strip_suffix(".git").unwrap_or(project).to_ascii_lowercase();
    json!([project, pin.subdir])
}

fn source_key(owned: bool, root: &Path, name: &str) -> String {
    hash(format!("{owned}:{}:{name}", root.to_string_lossy()).as_bytes())
}

fn approval_key(source: &str, installation: &str) -> String {
    hash(format!("{source}:{installation}").as_bytes())
}

/// `name` comes from [`name_for`].
pub fn install(app: &Path, pin: &Pin, name: &str, body: &str, enabled: bool) -> io::Result<()> {
    if !safe_name(name) || pin.urls().is_none() || body.is_empty() || body.len() > MAX_SOURCE {
        return Err(invalid());
    }
    let root = app.join("desktop-plugins");
    create(&root)?;
    let target = root.join(name);
    if target.try_exists()? {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    let installation = Uuid::new_v4().to_string();
    let stage = root.join(format!(".install-{installation}"));
    fs::create_dir(&stage)?;
    let origin = Origin { pin: pin.clone(), name: name.to_owned(), digest: hash(body.as_bytes()), installation };
    fs::write(stage.join("plugin.js"), body)?;
    fs::write(stage.join("origin.json"), serde_json::to_vec(&origin)?)?;
    // Publish one complete directory. An origin copied in from elsewhere
    // carries no authority. The decision lives in our separate data store.
    let approval = approval_key(&source_key(true, &root, name), &origin.installation);
    Store::new(app, &approval).set(&json!({"digest":origin.digest,"on":enabled}))?;
    fs::rename(stage, target)
}

pub fn discover(app: &Path, home: Option<&Path>) -> Vec<Item> {
    let mut out = Vec::new();
    for (owned, base) in [(true, Some(app)), (false, home)] {
        let Some(base) = base else { continue };
        let root = base.join("desktop-plugins");
        if directory(&root).is_err() {
            continue;
        }
        let Ok(entries) = fs::read_dir(&root) else { continue };
        for entry in entries.flatten() {
            let Ok(name) = entry.file_name().into_string() else { continue };
            if !safe_name(&name) {
                continue;
            }
            let folder = entry.path();
            let Ok(src) = code(&folder) else { continue };
            let digest = hash(src.as_bytes());
            let key = source_key(owned, &root, &name);
            let origin = owned
                .then(|| read(&folder.join("origin.json"), 4096).ok())
                .flatten()
                .and_then(|s| serde_json::from_str::<Origin>(&s).ok())
                .filter(|o| o.name == name);
            let approval = origin.as_ref().map_or_else(|| key.clone(), |o| approval_key(&key, &o.installation));
            let values = if owned { json!([key, origin.as_ref().map(|o| origin_of(&o.pin))]) } else { json!(key) };
            let entry = origin.map(|o| o.pin.name);
            let choice = Store::new(app, &approval).get();
            let changed = choice.get("digest").is_some() && choice["digest"] != digest;
            let on = choice["digest"] == digest && choice["on"] == true;
            out.push(Item { name, entry, owned, folder, digest, values, approval, app: app.to_owned(), on, changed });
        }
    }
    out.sort_by(|a, b| (!a.owned, &a.name).cmp(&(!b.owned, &b.name)));
    out
}

impl Item {
    /// By its own name or that of its catalogue entry.
    pub fn is_called(&self, name: &str) -> bool {
        self.name == name || self.entry.as_deref() == Some(name)
    }
    pub fn choose(&self, on: bool) -> io::Result<()> {
        Store::new(&self.app, &self.approval).set(&json!({"digest":self.digest,"on":on}))
    }
    pub fn source(&self) -> io::Result<String> {
        if !self.on {
            return Err(invalid());
        }
        let text = code(&self.folder)?;
        if hash(text.as_bytes()) != self.digest {
            return Err(invalid());
        }
        Ok(text)
    }
    pub fn store(&self, connection: &str, profile: &str) -> Store {
        Store::new(&self.app, &hash(json!([self.values, connection, profile]).to_string().as_bytes()))
    }
    pub fn remove(&self) -> io::Result<()> {
        if !self.owned {
            return Err(invalid());
        }
        let root = self.app.join("desktop-plugins");
        directory(&root)?;
        directory(&self.folder)?;
        self.choose(false)?;
        fs::rename(&self.folder, root.join(format!(".removed-{}", Uuid::new_v4())))
    }
}

#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Store(PathBuf);
impl Store {
    fn new(app: &Path, key: &str) -> Self {
        Self(app.join("plugin-data").join(format!("{key}.json")))
    }
    pub fn get(&self) -> Value {
        if directory(self.0.parent().unwrap()).is_ok()
            && let Ok(data) = read(&self.0, QUOTA)
            && let Ok(value) = serde_json::from_str(&data)
        {
            return value;
        }
        json!({})
    }
    pub fn set(&self, value: &Value) -> io::Result<()> {
        let bytes = serde_json::to_vec(value)?;
        if !value.is_object() || bytes.len() > QUOTA {
            return Err(invalid());
        }
        let dir = self.0.parent().unwrap();
        create(dir)?;
        let stage = dir.join(Uuid::new_v4().to_string());
        fs::File::create_new(&stage)?.write_all(&bytes)?;
        fs::rename(stage, &self.0)
    }
}
#[cfg(test)]
mod tests;
