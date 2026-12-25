//! Saved connections of this app, and the read-only import from the Electron apps.

use crate::auth::Credential;
use crate::endpoint::{Endpoint, header};
use crate::error::{Error, Result};
use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Connection {
    pub id: String,
    pub label: String,
    pub endpoint: Endpoint,
    /// `None` when there is none or it cannot be opened on this PC: ask for the sign-in again.
    pub credential: Credential,
    /// The login came from another Hermes app on this PC, which goes on using it.
    pub shared: bool,
    /// The profile used last here.
    pub profile: Option<String>,
}

impl Connection {
    pub fn new(label: impl Into<String>, endpoint: Endpoint, credential: Credential) -> Self {
        let id = uuid::Uuid::new_v4().to_string();
        Connection { id, label: label.into(), endpoint, credential, shared: false, profile: None }
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct File {
    version: u32,
    last_used: Option<String>,
    connections: Vec<Saved>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    id: String,
    label: String,
    base: String,
    accept_invalid_certs: bool,
    shared: bool,
    profile: Option<String>,
    /// Base64 of the protected [`Secret`].
    secret: String,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Secret {
    credential: Credential,
    headers: Vec<(String, String)>,
}

fn seal(connection: &Connection) -> Result<Saved> {
    Ok(Saved {
        id: connection.id.clone(),
        label: connection.label.clone(),
        base: connection.endpoint.base.clone(),
        accept_invalid_certs: connection.endpoint.accept_invalid_certs,
        shared: connection.shared,
        profile: connection.profile.clone(),
        secret: seal_secret(&Secret {
            credential: connection.credential.clone(),
            headers: connection.endpoint.headers.clone(),
        })?,
    })
}

fn seal_secret(secret: &Secret) -> Result<String> {
    let secret = serde_json::to_vec(secret).map_err(|e| Error::Storage(e.to_string()))?;
    let secret = protect(&secret).ok_or_else(|| Error::Storage("Windows could not encrypt the sign-in".into()))?;
    Ok(BASE64_STANDARD.encode(secret))
}

/// Empty when it cannot be opened on this PC.
fn open_secret(saved: &Saved) -> Secret {
    let bytes = BASE64_STANDARD.decode(&saved.secret).ok().and_then(|bytes| unprotect(&bytes));
    bytes.and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default()
}

/// How long a renewed sign-in waits for its next chance to be written.
const LATER: Duration = if cfg!(test) { Duration::from_millis(50) } else { Duration::from_secs(20) };

pub struct Store {
    path: PathBuf,
    list: Mutex<List>,
}

struct List {
    file: File,
    /// A renewed sign-in is not on the disk yet.
    unsaved: bool,
}

impl Store {
    pub fn open(dir: impl Into<PathBuf>) -> Result<Store> {
        let dir = dir.into();
        fs::create_dir_all(&dir).map_err(failed)?;
        let path = dir.join("connections.json");
        let file = match patiently(|| fs::read(&path)) {
            Ok(bytes) => serde_json::from_slice(&bytes).or_else(|_| {
                // Keep a damaged file for a look at it, and start again.
                fs::rename(&path, path.with_extension("damaged")).map_err(failed)?;
                Ok(File::default())
            })?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => File::default(),
            Err(error) => return Err(failed(error)),
        };
        Ok(Store { path, list: Mutex::new(List { file, unsaved: false }) })
    }

    pub fn list(&self) -> Vec<Connection> {
        self.list.lock().file.connections.iter().filter_map(open_saved).collect()
    }

    /// Adds the connection, or replaces the one with the same id.
    pub fn save(&self, connection: &Connection) -> Result<()> {
        let saved = seal(connection)?;
        self.edit(|file| match file.connections.iter_mut().find(|c| c.id == saved.id) {
            Some(old) => *old = saved,
            None => file.connections.push(saved),
        })
    }

    /// Puts the sign-in `new` in the place of `old`, which it was renewed from. A connection that was removed or
    /// signed in again in the meantime stays as it is.
    ///
    /// The server may not take `old` again, so this change counts at once. While the file cannot be written, a
    /// thread keeps trying.
    pub fn renew(self: &Arc<Self>, id: &str, old: &Credential, new: &Credential) -> Result<()> {
        let mut list = self.list.lock();
        let Some(saved) = list.file.connections.iter_mut().find(|c| c.id == id) else { return Ok(()) };
        let secret = open_secret(saved);
        if secret.credential != *old {
            return Ok(());
        }
        saved.secret = seal_secret(&Secret { credential: new.clone(), ..secret })?;
        let written = self.write(&list.file);
        if written.is_err() && !std::mem::replace(&mut list.unsaved, true) {
            self.write_later();
        }
        written
    }

    fn write_later(self: &Arc<Self>) {
        let store = Arc::downgrade(self);
        std::thread::spawn(move || {
            loop {
                std::thread::sleep(LATER);
                let Some(store) = store.upgrade() else { return };
                let mut list = store.list.lock();
                // Another change may have written everything.
                if !list.unsaved || store.write(&list.file).is_ok() {
                    list.unsaved = false;
                    return;
                }
            }
        });
    }

    /// Before the app ends: a renewed sign-in that still waits gets its last chance.
    pub fn flush(&self) {
        let mut list = self.list.lock();
        if list.unsaved {
            match self.write(&list.file) {
                Ok(()) => list.unsaved = false,
                Err(error) => log::warn!("the refreshed sign-in is lost: {error}"),
            }
        }
    }

    pub fn remove(&self, id: &str) -> Result<()> {
        self.edit(|file| {
            file.connections.retain(|c| c.id != id);
            file.last_used.take_if(|last| last == id);
        })
    }

    pub fn last_used(&self) -> Option<String> {
        self.list.lock().file.last_used.clone()
    }

    pub fn set_last_used(&self, id: &str) -> Result<()> {
        self.edit(|file| file.last_used = Some(id.to_owned()))
    }

    /// Changes the list on disk first, so memory never claims something that was not saved.
    fn edit(&self, change: impl FnOnce(&mut File)) -> Result<()> {
        let mut list = self.list.lock();
        let mut next = list.file.clone();
        change(&mut next);
        next.version = 1;
        self.write(&next)?;
        *list = List { file: next, unsaved: false };
        Ok(())
    }

    fn write(&self, file: &File) -> Result<()> {
        let json = serde_json::to_vec_pretty(file).map_err(|e| Error::Storage(e.to_string()))?;
        write_private(&self.path, &json).map_err(failed)
    }
}

fn failed(error: io::Error) -> Error {
    Error::Storage(error.to_string())
}

/// Puts the finished file `temp` in the place of `path`.
pub fn replace(temp: &Path, path: &Path) -> io::Result<()> {
    patiently(|| fs::rename(temp, path))
}

/// Tries for half a second. A virus scanner or a backup opens a file right after it was written, and until it is
/// done Windows refuses to write or replace it.
pub fn patiently<T>(mut work: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    let mut pauses = [10, 30, 60, 100, 300].into_iter();
    loop {
        let result = work();
        match (&result, pauses.next()) {
            (Err(error), Some(pause)) if is_held(error) => std::thread::sleep(Duration::from_millis(pause)),
            _ => return result,
        }
    }
}

/// ERROR_ACCESS_DENIED, ERROR_SHARING_VIOLATION and ERROR_LOCK_VIOLATION. Elsewhere the numbers mean something else.
fn is_held(error: &io::Error) -> bool {
    cfg!(any(windows, test)) && matches!(error.raw_os_error(), Some(5 | 32 | 33))
}

fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let temp = path.with_extension("tmp");
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = patiently(|| options.open(&temp))?;
    // The mode above is for a new file. One that a crash left behind keeps its own.
    #[cfg(unix)]
    file.set_permissions(std::os::unix::fs::PermissionsExt::from_mode(0o600))?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    replace(&temp, path)
}

fn open_saved(saved: &Saved) -> Option<Connection> {
    let mut endpoint = Endpoint::parse(&saved.base).ok()?;
    endpoint.accept_invalid_certs = saved.accept_invalid_certs;
    let secret = open_secret(saved);
    Some(Connection {
        id: saved.id.clone(),
        label: saved.label.clone(),
        endpoint: Endpoint { headers: secret.headers, ..endpoint },
        credential: secret.credential,
        shared: saved.shared,
        profile: saved.profile.clone(),
    })
}

#[cfg(windows)]
use dpapi::{protect, unprotect};

/// Other systems rely on the file mode.
#[cfg(not(windows))]
fn protect(data: &[u8]) -> Option<Vec<u8>> {
    Some(data.to_vec())
}

#[cfg(not(windows))]
fn unprotect(data: &[u8]) -> Option<Vec<u8>> {
    Some(data.to_vec())
}

/// Data only the current Windows user can open.
#[cfg(windows)]
mod dpapi {
    #![allow(unsafe_code)]
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    };

    pub fn protect(data: &[u8]) -> Option<Vec<u8>> {
        let (input, mut output) = (blob(data)?, EMPTY);
        // SAFETY: both blobs outlive the call, the optional arguments are null, `input` is only read.
        let ok =
            unsafe { CryptProtectData(&input, null(), null(), null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut output) };
        take(ok, output)
    }

    pub fn unprotect(data: &[u8]) -> Option<Vec<u8>> {
        let (input, mut output) = (blob(data)?, EMPTY);
        // SAFETY: as in `protect`.
        let ok = unsafe {
            CryptUnprotectData(&input, null_mut(), null(), null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut output)
        };
        take(ok, output)
    }

    const EMPTY: CRYPT_INTEGER_BLOB = CRYPT_INTEGER_BLOB { cbData: 0, pbData: null_mut() };

    fn blob(data: &[u8]) -> Option<CRYPT_INTEGER_BLOB> {
        Some(CRYPT_INTEGER_BLOB { cbData: data.len().try_into().ok()?, pbData: data.as_ptr().cast_mut() })
    }

    fn take(ok: i32, output: CRYPT_INTEGER_BLOB) -> Option<Vec<u8>> {
        if ok == 0 || output.pbData.is_null() {
            return None;
        }
        // SAFETY: on success Windows filled `output` with a LocalAlloc buffer of that length, which is ours to free.
        unsafe {
            let data = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
            LocalFree(output.pbData.cast());
            Some(data)
        }
    }
}

/// Remote connections saved by "Hermes" and "Hermes Light" (Electron), the preferred one first.
/// Only reads. `appdata` is `%APPDATA%`.
pub fn importable(appdata: &Path) -> Vec<Connection> {
    import_from(&hermes_roots(appdata), appdata)
}

fn import_from(roots: &[PathBuf], appdata: &Path) -> Vec<Connection> {
    let users: Vec<PathBuf> = ["HermesLight", "Hermes Light", "Hermes"].iter().map(|name| appdata.join(name)).collect();
    let keys: Vec<Vec<u8>> = users.iter().filter_map(|dir| safe_storage_key(dir)).collect();
    let open = |envelope: &Value| open_envelope(envelope, &keys);

    for root in roots {
        if let Some(list) = read_json(&root.join("gateway-connections.json")) {
            let tokens = read_json(&root.join("gateway-connection-tokens.json")).unwrap_or_default();
            return import_list(&list, &tokens, &open);
        }
    }
    for dir in &users {
        // Here a login is an envelope around JSON, by address.
        let mut tokens = serde_json::json!({"unbound": {}});
        for (base, envelope) in
            read_json(&dir.join("native-oauth-tokens.json")).iter().flat_map(Value::as_object).flatten()
        {
            if let Some(login) = open(envelope).and_then(|json| serde_json::from_str::<Value>(&json).ok()) {
                tokens["unbound"][base] = login;
            }
        }
        let found = match (read_json(&dir.join("connections.json")), read_json(&dir.join("connection.json"))) {
            (Some(list), _) => import_list(&list, &tokens, &open),
            (None, Some(old)) if old["mode"] == "remote" => {
                import_row(&old["remote"], &tokens, &open).into_iter().collect()
            }
            _ => Vec::new(),
        };
        if !found.is_empty() {
            return found;
        }
    }
    Vec::new()
}

type Opener<'a> = &'a dyn Fn(&Value) -> Option<String>;

fn import_list(list: &Value, tokens: &Value, open: Opener) -> Vec<Connection> {
    let preferred = if list["launchMode"] == "last-used" { &list["lastUsed"] } else { &list["primary"] };
    let rows = list["connections"].as_array().map_or(&[][..], Vec::as_slice);
    let mut rows: Vec<&Value> = rows.iter().filter(|row| row["kind"] == "remote").collect();
    rows.sort_by_key(|row| preferred.is_null() || row["id"] != *preferred);
    rows.into_iter().filter_map(|row| import_row(row, tokens, open)).collect()
}

fn import_row(row: &Value, tokens: &Value, open: Opener) -> Option<Connection> {
    let mut endpoint = Endpoint::parse(row["url"].as_str()?).ok()?;
    let headers = row["headers"].as_object().into_iter().flatten();
    // One that cannot be sent must not cost the others.
    endpoint.headers = headers.filter_map(|(name, value)| header(name, &open(value)?).ok()).collect();
    let credential = if row["authMode"] == "oauth" {
        // A connection may name another server by now than the one that gave out its login.
        let issued_here = |login: &&Value| {
            let issuer = login["baseUrl"].as_str().and_then(|url| Endpoint::parse(url).ok());
            issuer.is_some_and(|issuer| issuer.base == endpoint.base)
        };
        match row["id"].as_str().and_then(|id| tokens["tokens"].get(id)) {
            Some(login) => Some(login).filter(issued_here).and_then(import_login),
            None => tokens["unbound"].get(&endpoint.base).and_then(import_login),
        }
    } else {
        open(&row["token"]).filter(|token| !token.is_empty()).map(Credential::Token)
    };
    let label = row["label"].as_str().filter(|label| !label.is_empty()).unwrap_or(endpoint.host()).to_owned();
    Some(Connection { shared: true, ..Connection::new(label, endpoint, credential.unwrap_or_default()) })
}

/// Only `basic` logins may be shared. Other providers rotate the refresh token, and two apps with
/// the same one would sign each other out.
fn import_login(login: &Value) -> Option<Credential> {
    let field = |name: &str| login[name].as_str().map(str::to_owned);
    (login["provider"] == "basic").then_some(())?;
    Some(Credential::Bearer {
        access: field("accessToken")?,
        refresh: field("refreshToken")?,
        provider: "basic".into(),
        expires_at: login["expiresAt"].as_i64().unwrap_or_default(),
        user: field("userId").unwrap_or_default(),
        login_id: field("loginId"),
    })
}

fn read_json(path: &Path) -> Option<Value> {
    let text = fs::read_to_string(path).ok()?;
    serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()
}

fn open_envelope(envelope: &Value, keys: &[Vec<u8>]) -> Option<String> {
    let value = envelope["value"].as_str()?;
    match envelope["encoding"].as_str() {
        None | Some("plain") => Some(value.to_owned()),
        Some("safeStorage") => {
            let sealed = BASE64_STANDARD.decode(value).ok()?;
            keys.iter().find_map(|key| open_safe_storage(&sealed, key))
        }
        Some(_) => None,
    }
}

/// Chromium's format: `v10`, 12 bytes nonce, AES-256-GCM ciphertext with its tag.
fn open_safe_storage(sealed: &[u8], key: &[u8]) -> Option<String> {
    use ring::aead;
    let (nonce, sealed) = sealed.strip_prefix(b"v10")?.split_at_checked(aead::NONCE_LEN)?;
    let key = aead::LessSafeKey::new(aead::UnboundKey::new(&aead::AES_256_GCM, key).ok()?);
    let nonce = aead::Nonce::try_assume_unique_for_key(nonce).ok()?;
    let mut buffer = sealed.to_vec();
    let plain = key.open_in_place(nonce, aead::Aad::empty(), &mut buffer).ok()?;
    String::from_utf8(plain.to_vec()).ok()
}

/// The key Electron keeps, wrapped by DPAPI, in `Local State` of its data folder.
fn safe_storage_key(user_data: &Path) -> Option<Vec<u8>> {
    let state = read_json(&user_data.join("Local State"))?;
    let wrapped = BASE64_STANDARD.decode(state["os_crypt"]["encrypted_key"].as_str()?).ok()?;
    unprotect(wrapped.strip_prefix(b"DPAPI")?)
}

/// Where the data folder of a Hermes installation can be. Newer Electron versions keep the shared list in it.
fn hermes_roots(appdata: &Path) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    #[cfg(windows)]
    {
        if let Some(home) = chosen_home() {
            return vec![home];
        }
        roots.extend(std::env::var_os("LOCALAPPDATA").map(|local| PathBuf::from(local).join("hermes")));
        roots.extend(std::env::var_os("USERPROFILE").map(|user| PathBuf::from(user).join(".hermes")));
    }
    roots.extend(appdata.parent().map(|data| data.join("Local").join("hermes")));
    roots
}

/// The one data folder that the full desktop app uses, by the rules of its `data-paths.mjs`. Its plugins are in there.
pub fn desktop_home() -> Option<PathBuf> {
    if let Some(home) = chosen_home() {
        return Some(home);
    }
    let user = std::env::home_dir()?;
    let local = std::env::var_os("LOCALAPPDATA").filter(|_| cfg!(windows)).map(PathBuf::from);
    Some(default_home(&user, cfg!(windows).then(|| local.unwrap_or_else(|| user.join("AppData").join("Local")))))
}

/// `local` is `%LOCALAPPDATA%`, on Windows only. Old installations there still have `.hermes`.
fn default_home(user: &Path, local: Option<PathBuf>) -> PathBuf {
    let old = user.join(".hermes");
    match local.map(|local| local.join("hermes")) {
        Some(home) if home.is_dir() || !old.is_dir() => home,
        _ => old,
    }
}

/// `HERMES_HOME`, when the user has set it.
fn chosen_home() -> Option<PathBuf> {
    let home = std::env::var("HERMES_HOME").ok();
    #[cfg(windows)]
    let home = home.or_else(|| {
        // Explorer hands a variable that was set after the logon only to programs it starts later.
        let text = windows_registry::CURRENT_USER.open("Environment").ok()?.get_string("HERMES_HOME").ok()?;
        Some(expand(&text, |name| std::env::var(name).ok()))
    });
    home.filter(|home| !home.trim().is_empty()).map(|home| root_of(PathBuf::from(home)))
}

/// `HERMES_HOME` can point to a profile. What all of them share lies above.
fn root_of(home: PathBuf) -> PathBuf {
    let profiles =
        home.parent().filter(|dir| dir.file_name().is_some_and(|name| name.eq_ignore_ascii_case("profiles")));
    profiles.and_then(Path::parent).map(Path::to_path_buf).unwrap_or(home)
}

/// Fills in the `%NAME%` parts of a registry text. Names that `get` does not know stay as they are.
#[cfg(any(windows, test))]
fn expand(text: &str, get: impl Fn(&str) -> Option<String>) -> String {
    let (mut done, mut rest) = (String::new(), text);
    while let Some((before, after)) = rest.split_once('%') {
        done += before;
        match after.split_once('%').and_then(|(name, after)| Some((get(name)?, after))) {
            Some((value, after)) => {
                done += &value;
                rest = after;
            }
            None => {
                done.push('%');
                rest = after;
            }
        }
    }
    done + rest
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// An own folder below the system's temporary one, removed at the end.
    struct Folder(PathBuf);

    impl Folder {
        fn new() -> Folder {
            let path = std::env::temp_dir().join(format!("hermes-client-{}", uuid::Uuid::new_v4()));
            fs::create_dir_all(&path).unwrap();
            Folder(path)
        }

        fn write(&self, path: &str, content: &Value) {
            let path = self.0.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, format!("\u{feff}{content}")).unwrap();
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn login() -> Credential {
        Credential::Bearer {
            access: "AT".into(),
            refresh: "RT".into(),
            provider: "basic".into(),
            expires_at: 1_798_094_483,
            user: "tester".into(),
            login_id: None,
        }
    }

    #[test]
    fn round_trip() {
        let folder = Folder::new();
        let store = Store::open(&folder.0).unwrap();
        assert!(store.list().is_empty());
        let headers = vec![("CF-Access-Client-Secret".to_owned(), "sec".to_owned())];
        let mut endpoint = Endpoint::parse("https://hln.test:18773/hermes").unwrap().with_headers(headers).unwrap();
        endpoint.accept_invalid_certs = true;
        let mut first = Connection::new("Home", endpoint, login());
        first.profile = Some("work".into());
        first.shared = true;
        let second =
            Connection::new("Office", Endpoint::parse("office:9119").unwrap(), Credential::Token("tok".into()));
        store.save(&first).unwrap();
        store.save(&second).unwrap();
        store.set_last_used(&second.id).unwrap();
        first.label = "Home server".into();
        store.save(&first).unwrap();

        let again = Arc::new(Store::open(&folder.0).unwrap());
        assert_eq!(again.list(), [first.clone(), second.clone()]);
        assert_eq!(again.last_used(), Some(second.id.clone()));
        again.remove(&second.id).unwrap();
        assert_eq!((again.list().len(), again.last_used()), (1, None));
        again.renew(&second.id, &second.credential, &login()).unwrap();
        assert_eq!(again.list().len(), 1, "a renewed sign-in does not bring a removed server back");
        let old = std::mem::replace(&mut first.credential, Credential::Token("new".into()));
        again.renew(&first.id, &old, &first.credential).unwrap();
        assert_eq!(again.list(), [first.clone()]);

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = fs::metadata(folder.0.join("connections.json")).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        #[cfg(windows)]
        {
            let file = fs::read(folder.0.join("connections.json")).unwrap();
            let saved: File = serde_json::from_slice(&file).unwrap();
            let sealed = BASE64_STANDARD.decode(&saved.connections[0].secret).unwrap();
            assert!(!sealed.windows(6).any(|part| part == b"tester"));
        }
    }

    #[test]
    fn a_late_renewal_does_not_undo_a_new_sign_in() {
        let folder = Folder::new();
        let store = Arc::new(Store::open(&folder.0).unwrap());
        let mut server = Connection::new("Home", Endpoint::parse("home:9119").unwrap(), login());
        store.save(&server).unwrap();
        server.credential = Credential::Token("signed in again".into());
        server.endpoint = server.endpoint.with_headers(vec![("X-Proxy".into(), "new secret".into())]).unwrap();
        store.save(&server).unwrap();
        store.renew(&server.id, &login(), &Credential::Token("renewed too late".into())).unwrap();
        assert_eq!(store.list(), [server]);
    }

    #[test]
    fn a_renewed_sign_in_is_written_as_soon_as_possible() {
        let folder = Folder::new();
        let store = Arc::new(Store::open(&folder.0).unwrap());
        let mut server = Connection::new("Home", Endpoint::parse("home:9119").unwrap(), login());
        store.save(&server).unwrap();
        let on_disk = || Store::open(&folder.0).unwrap().list().remove(0).credential;

        // A folder of that name keeps the file from being written.
        fs::create_dir(folder.0.join("connections.tmp")).unwrap();
        let (second, third) = (Credential::Token("second".into()), Credential::Token("third".into()));
        assert!(store.renew(&server.id, &login(), &second).is_err());
        assert!(store.renew(&server.id, &second, &third).is_err());
        server.credential = third.clone();
        assert_eq!(store.list(), [server.clone()], "the app goes on with the newest one");
        assert_eq!(on_disk(), login());

        fs::remove_dir(folder.0.join("connections.tmp")).unwrap();
        store.flush();
        assert_eq!(on_disk(), third, "the app may end now");

        fs::create_dir(folder.0.join("connections.tmp")).unwrap();
        assert!(store.renew(&server.id, &third, &second).is_err());
        fs::remove_dir(folder.0.join("connections.tmp")).unwrap();
        let end = std::time::Instant::now() + Duration::from_secs(10);
        while on_disk() != second {
            assert!(std::time::Instant::now() < end, "it was never written");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn a_file_held_by_another_program_is_written_a_moment_later() {
        let attempts = |code: i32, held: u32| {
            let mut count = 0;
            let result = patiently(|| {
                count += 1;
                if count <= held { Err(io::Error::from_raw_os_error(code)) } else { Ok(()) }
            });
            (count, result.is_ok())
        };
        assert_eq!(attempts(32, 2), (3, true));
        assert_eq!(attempts(5, 99), (6, false), "it does not wait for ever");
        assert_eq!(attempts(112, 99), (1, false), "waiting does not help against a full disk");
    }

    #[cfg(unix)]
    #[test]
    fn a_leftover_file_does_not_open_the_secrets_to_others() {
        use std::os::unix::fs::PermissionsExt as _;
        let folder = Folder::new();
        let (temp, path) = (folder.0.join("connections.tmp"), folder.0.join("connections.json"));
        fs::write(&temp, "half a file").unwrap();
        fs::set_permissions(&temp, fs::Permissions::from_mode(0o644)).unwrap();
        write_private(&path, b"{}").unwrap();
        assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
    }

    #[test]
    fn a_damaged_file_is_kept_aside() {
        let folder = Folder::new();
        fs::write(folder.0.join("connections.json"), "{ not json").unwrap();
        assert!(Store::open(&folder.0).unwrap().list().is_empty());
        assert_eq!(fs::read_to_string(folder.0.join("connections.damaged")).unwrap(), "{ not json");
    }

    #[test]
    fn a_secret_that_cannot_be_opened_asks_for_the_sign_in() {
        let saved = Saved { id: "1".into(), base: "http://host:1".into(), secret: "AAAA".into(), ..Saved::default() };
        assert_eq!(open_saved(&saved).unwrap().credential, Credential::None);
    }

    fn seal(plain: &str, key: &[u8; 32]) -> String {
        use ring::aead;
        let nonce = [7; 12];
        let sealing = aead::LessSafeKey::new(aead::UnboundKey::new(&aead::AES_256_GCM, key).unwrap());
        let mut data = plain.as_bytes().to_vec();
        sealing
            .seal_in_place_append_tag(aead::Nonce::assume_unique_for_key(nonce), aead::Aad::empty(), &mut data)
            .unwrap();
        BASE64_STANDARD.encode([b"v10".as_slice(), &nonce, &data].concat())
    }

    #[test]
    fn safe_storage_values_open_with_the_right_key_only() {
        let key = [3; 32];
        let envelope = json!({"encoding":"safeStorage","value":seal("한글 token", &key)});
        assert_eq!(BASE64_STANDARD.decode(seal("a", &key)).unwrap().len(), 32); // as recorded from Electron
        assert_eq!(open_envelope(&envelope, &[vec![9; 32], key.to_vec()]), Some("한글 token".into()));
        assert_eq!(open_envelope(&envelope, &[vec![9; 32]]), None);
        for broken in ["", "!!", "djEw", "djEwAAAA"] {
            assert_eq!(open_envelope(&json!({"encoding":"safeStorage","value":broken}), &[key.to_vec()]), None);
        }
    }

    #[test]
    fn imports_the_shared_list() {
        let folder = Folder::new();
        folder.write("Local/hermes/gateway-connections.json", &json!({
            "version":2,"primary":"behind-access","launchMode":"primary","lastUsed":"home-server","connections":[
                {"id":"local","kind":"local","label":"This device"},
                {"id":"home-server","kind":"remote","label":"Home server","url":"http://192.168.0.5:9119","authMode":"token",
                 "token":{"encoding":"plain","value":"tok"}},
                {"id":"sso","kind":"remote","label":"","url":"https://sso.example/","authMode":"oauth"},
                {"id":"behind-access","kind":"remote","label":"Behind Access","url":"https://hln.test:18773/hermes","authMode":"oauth",
                 "headers":{"CF-Access-Client-Id":{"value":"id.access"},"Host":{"value":"other"},"no name":{"value":"x"}}}]}));
        folder.write("Local/hermes/gateway-connection-tokens.json", &json!({
            "tokens":{"behind-access":{"accessToken":"AT","refreshToken":"RT","expiresAt":1798094483,"provider":"basic","userId":"tester",
                "baseUrl":"HTTPS://hln.test:18773/hermes/"}},
            "unbound":{"https://sso.example":{"accessToken":"A","refreshToken":"R","provider":"nous"}}}));
        let found = importable(&folder.0.join("Roaming"));
        let labels: Vec<_> = found.iter().map(|c| c.label.as_str()).collect();
        assert_eq!(labels, ["Behind Access", "Home server", "sso.example"]);
        assert_eq!((&found[0].credential, found[0].shared), (&login(), true));
        assert_eq!(found[0].endpoint.headers, [("CF-Access-Client-Id".to_owned(), "id.access".to_owned())]);
        assert_eq!(found[1].credential, Credential::Token("tok".into()));
        assert_eq!(found[2].credential, Credential::None); // a rotating login is not shared
    }

    #[test]
    fn a_login_stays_with_the_server_that_gave_it_out() {
        let row = json!({"id":"moved","kind":"remote","url":"https://new.example","authMode":"oauth"});
        let import = |login: Value| {
            let tokens = json!({"tokens":{"moved":login},"unbound":{"https://new.example":{"accessToken":"A","refreshToken":"R","provider":"basic"}}});
            import_row(&row, &tokens, &|_| None).unwrap().credential
        };
        let login = json!({"accessToken":"AT","refreshToken":"RT","provider":"basic"});
        assert_eq!(import(login.clone()), Credential::None, "the server is not known");
        for (issuer, fits) in
            [("https://old.example", false), ("http://new.example", false), ("https://new.example/", true)]
        {
            let mut login = login.clone();
            login["baseUrl"] = issuer.into();
            assert_eq!(import(login) != Credential::None, fits, "{issuer}");
        }
    }

    #[cfg(not(windows))] // `unprotect` is the identity here, so a test can wrap the key itself
    #[test]
    fn imports_an_old_encrypted_file() {
        let (folder, key) = (Folder::new(), [5; 32]);
        let wrapped = BASE64_STANDARD.encode([b"DPAPI".as_slice(), &key].concat());
        folder.write("Roaming/HermesLight/Local State", &json!({"os_crypt":{"encrypted_key":wrapped}}));
        folder.write("Roaming/HermesLight/connection.json", &json!({"mode":"remote","profiles":{},"remote":{
            "url":"https://old.example:9119","authMode":"token","token":{"encoding":"safeStorage","value":seal("old token", &key)}}}));
        let found = importable(&folder.0.join("Roaming"));
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].label.as_str(), &found[0].credential),
            ("old.example:9119", &Credential::Token("old token".into()))
        );

        folder.write("Roaming/HermesLight/Local State", &json!({}));
        assert_eq!(importable(&folder.0.join("Roaming"))[0].credential, Credential::None);
    }

    /// Real Electron output. DPAPI opens it only for the Windows user who made it, so the file is given
    /// by hand: `HLN_ELECTRON_SAMPLE` names spec/fixtures/connection-safestorage-wine.json.
    #[cfg(windows)]
    #[test]
    fn opens_values_recorded_from_electron() {
        let Ok(path) = std::env::var("HLN_ELECTRON_SAMPLE") else {
            return;
        };
        let sample = read_json(Path::new(&path)).unwrap();
        let folder = Folder::new();
        folder.write("Roaming/HermesLight/Local State", &sample["Local State"]);
        let key = safe_storage_key(&folder.0.join("Roaming/HermesLight")).unwrap();
        for sample in sample["electron"]["samples"].as_array().unwrap() {
            let envelope = json!({"encoding":"safeStorage","value":sample["b64"]});
            assert_eq!(open_envelope(&envelope, std::slice::from_ref(&key)).as_deref(), sample["plain"].as_str());
        }
    }

    #[test]
    fn an_empty_hermes_folder_does_not_end_the_search() {
        let folder = Folder::new();
        let list = json!({"connections":[{"id":"a","kind":"remote","url":"https://home.example"}]});
        folder.write(".hermes/gateway-connections.json", &list);
        fs::create_dir_all(folder.0.join("Local/hermes")).unwrap();
        let roots = [folder.0.join("Local/hermes"), folder.0.join(".hermes")];
        assert_eq!(import_from(&roots, &folder.0.join("Roaming"))[0].label, "home.example");
    }

    #[test]
    fn the_folder_of_the_full_app_is_found_like_the_app_does_it() {
        for (home, root) in [
            ("/data/hermes", "/data/hermes"),
            ("/data/hermes/profiles/work", "/data/hermes"),
            ("/data/hermes/Profiles/work/", "/data/hermes"),
            ("/data/hermes/profiles", "/data/hermes/profiles"),
            ("profiles", "profiles"),
        ] {
            assert_eq!(root_of(home.into()), Path::new(root), "{home}");
        }
        let folder = Folder::new();
        let (user, local) = (folder.0.join("user"), folder.0.join("local"));
        assert_eq!(default_home(&user, None), user.join(".hermes"));
        assert_eq!(default_home(&user, Some(local.clone())), local.join("hermes"), "a new installation on Windows");
        fs::create_dir_all(user.join(".hermes")).unwrap();
        assert_eq!(default_home(&user, Some(local.clone())), user.join(".hermes"), "an old one");
        fs::create_dir_all(local.join("hermes")).unwrap();
        assert_eq!(default_home(&user, Some(local.clone())), local.join("hermes"));
    }

    #[test]
    fn registry_texts_are_filled_in() {
        let get = |name: &str| (name == "USERPROFILE").then(|| r"C:\Users\me".to_owned());
        for (text, expected) in [
            (r"%USERPROFILE%\.hermes", r"C:\Users\me\.hermes"),
            (r"D:\hermes", r"D:\hermes"),
            (r"%NOPE%\x\%USERPROFILE%", r"%NOPE%\x\C:\Users\me"),
            ("100% of %USERPROFILE%", r"100% of C:\Users\me"),
        ] {
            assert_eq!(expand(text, get), expected);
        }
    }

    #[test]
    fn nothing_to_import() {
        assert!(importable(Path::new("/nonexistent/Roaming")).is_empty());
    }
}
