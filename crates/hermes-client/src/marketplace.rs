//! Colour themes from the VS Code Marketplace. It is a service of Microsoft, outside of Hermes: it gets what was typed
//! into the search and nothing else, and only when the user asks. An extension is an archive with programs in it. Only
//! its theme files are read, in memory.

use crate::auth::on;
use crate::error::{Error, Result};
use crate::http::{system_tls, transport};
use crate::zip::Archive;
use reqwest::header::{ACCEPT, CONTENT_TYPE};
use reqwest::{RequestBuilder, Response};
use serde_json::{Value, json};
use std::time::Duration;
use tokio::runtime::Handle;

const QUERY: &str = "https://marketplace.visualstudio.com/_apis/public/gallery/extensionquery";
const PACKAGE: &str = "Microsoft.VisualStudio.Services.VSIXPackage";
const MAX_ANSWER: usize = 4 << 20;
const MAX_PACKAGE: usize = 40 << 20;
/// The largest theme file that is read. These limits are those of the desktop app.
pub const MAX_FILE: usize = 16 << 20;
const MAX_FILES: usize = 64;
const MAX_UNPACKED: usize = 64 << 20;
const MAX_FOUND: usize = 20;

#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    /// `publisher.extension`
    pub id: String,
    pub name: String,
    pub publisher: String,
    pub installs: u64,
}

/// The theme files of an extension.
#[derive(Clone, Debug, PartialEq)]
pub struct Package {
    pub id: String,
    pub name: String,
    pub themes: Vec<String>,
}

/// Whether `text` can be the id of an extension: `publisher.extension`.
pub fn is_id(text: &str) -> bool {
    let word =
        |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    text.len() <= 200 && text.split_once('.').is_some_and(|(publisher, name)| word(publisher) && word(name))
}

/// Extensions with colour themes, the most used first.
pub async fn search(rt: &Handle, words: &str) -> Result<Vec<Found>> {
    let mut criteria = vec![
        json!({"filterType": 8, "value": "Microsoft.VisualStudio.Code"}),
        json!({"filterType": 5, "value": "Themes"}),
        // Not the ones that were taken back.
        json!({"filterType": 12, "value": "4096"}),
    ];
    let words = words.trim();
    if !words.is_empty() {
        criteria.push(json!({"filterType": 10, "value": words}));
    }
    // More than are shown: icon themes are in the same category.
    let page = MAX_FOUND * 2;
    let filters = json!([{"criteria": criteria, "pageNumber": 1, "pageSize": page, "sortBy": 4, "sortOrder": 0}]);
    on(rt, async move { Ok(found(&query(filters, 772).await?)) }).await
}

/// Downloads an extension and takes its theme files out of it.
pub async fn fetch(rt: &Handle, id: &str) -> Result<Package> {
    let id = id.trim().to_owned();
    if !is_id(&id) {
        return Err(missing(&id));
    }
    on(rt, async move {
        let filters = json!([{"criteria": [{"filterType": 7, "value": id}], "pageNumber": 1, "pageSize": 1}]);
        let answer = query(filters, 914).await?;
        let extension = &answer["results"][0]["extensions"][0];
        let files = extension["versions"][0]["files"].as_array();
        let package = files.into_iter().flatten().find(|file| file["assetType"] == PACKAGE);
        let address = package.and_then(|file| file["source"].as_str()).ok_or_else(|| missing(&id))?;
        let bytes = body(client()?.get(address), MAX_PACKAGE).await?;
        // As the search spells it. The Marketplace also finds an id in other letters.
        let id = id_of(extension).unwrap_or(id);
        let name = short(&extension["displayName"]).unwrap_or_else(|| id.clone());
        // Unpacking takes a moment.
        let themes = tokio::task::spawn_blocking(move || themes_in(&bytes)).await.map_err(|_| Error::Cancelled)?;
        Ok(Package { id, name, themes: themes.unwrap_or_default() })
    })
    .await
}

fn missing(id: &str) -> Error {
    Error::Http { status: 404, reason: "no_extension".into(), message: format!("There is no extension \"{id}\".") }
}

async fn query(filters: Value, flags: u32) -> Result<Value> {
    let request = client()?
        .post(QUERY)
        .header(ACCEPT, "application/json;api-version=3.0-preview.1")
        .header(CONTENT_TYPE, "application/json")
        .body(json!({"filters": filters, "flags": flags}).to_string());
    serde_json::from_slice(&body(request, MAX_ANSWER).await?).map_err(|_| Error::Protocol("not JSON".into()))
}

/// Not the client of the gateway: that one sends the extra headers of the connection.
fn client() -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .user_agent("HermesLightNative")
        .https_only(true)
        .redirect(reqwest::redirect::Policy::limited(5))
        .connect_timeout(Duration::from_secs(10))
        .read_timeout(Duration::from_secs(20))
        .timeout(Duration::from_secs(180))
        .use_preconfigured_tls(system_tls()?)
        .build()
        .map_err(transport)
}

async fn body(request: RequestBuilder, limit: usize) -> Result<Vec<u8>> {
    let mut response: Response = request.send().await.map_err(transport)?;
    if !response.status().is_success() {
        return Err(Error::http(response.status().as_u16(), &Value::Null));
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(transport)? {
        if bytes.len() + chunk.len() > limit {
            return Err(Error::Protocol("it is too large".into()));
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

fn found(answer: &Value) -> Vec<Found> {
    let extensions = answer["results"][0]["extensions"].as_array();
    let found = extensions.into_iter().flatten().filter(|extension| !has_icons(extension)).filter_map(|extension| {
        let id = id_of(extension)?;
        let mut counts = extension["statistics"].as_array().into_iter().flatten();
        let installs =
            counts.find(|count| count["statisticName"] == "install").and_then(|count| count["value"].as_f64());
        let publisher = &extension["publisher"];
        Some(Found {
            name: short(&extension["displayName"]).unwrap_or_else(|| id.clone()),
            publisher: short(&publisher["displayName"]).or_else(|| short(&publisher["publisherName"]))?,
            installs: installs.unwrap_or_default() as u64,
            id,
        })
    });
    found.take(MAX_FOUND).collect()
}

fn id_of(extension: &Value) -> Option<String> {
    let publisher = extension["publisher"]["publisherName"].as_str()?;
    Some(format!("{publisher}.{}", extension["extensionName"].as_str()?)).filter(|id| is_id(id))
}

fn short(text: &Value) -> Option<String> {
    let text: String = text.as_str()?.trim().chars().filter(|c| !c.is_control()).take(80).collect();
    (!text.is_empty()).then_some(text)
}

/// The Marketplace has no category for colour themes alone.
fn has_icons(extension: &Value) -> bool {
    let tags = extension["tags"].as_array().into_iter().flatten().filter_map(Value::as_str);
    if tags.into_iter().any(|tag| matches!(tag.to_lowercase().as_str(), "icon-theme" | "product-icon-theme")) {
        return true;
    }
    let text = |key: &str| extension[key].as_str().unwrap_or_default().to_lowercase();
    let text = format!("{} {}", text("displayName"), text("shortDescription"));
    ["icon theme", "file icon", "product icon", "icon pack", "fileicons"].iter().any(|words| text.contains(words))
}

/// The theme files that the extension names, as text. `None` when it is no extension.
fn themes_in(package: &[u8]) -> Option<Vec<String>> {
    let archive = Archive::open(package)?;
    let manifest = archive.read("extension/package.json", MAX_FILE)?;
    let mut room = MAX_UNPACKED - manifest.len();
    let manifest: Value = serde_json::from_slice(&manifest).ok()?;
    let listed = manifest["contributes"]["themes"].as_array().into_iter().flatten();
    let mut paths: Vec<String> = Vec::new();
    for path in listed.filter_map(|theme| theme["path"].as_str()) {
        let path = format!("extension/{}", path.strip_prefix("./").unwrap_or(path).trim_start_matches('/'));
        if paths.len() < MAX_FILES && archive.has(&path) && !paths.contains(&path) {
            paths.push(path);
        }
    }
    let mut themes = Vec::new();
    for path in paths {
        let limit = MAX_FILE.min(room);
        let content = archive.read(&path, limit);
        // Nobody knows how much work a damaged file was.
        room -= content.as_ref().map_or(limit, Vec::len);
        themes.extend(content.and_then(|content| String::from_utf8(content).ok()));
        if room == 0 {
            break;
        }
    }
    Some(themes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::zip::tests::{lie_about_size, pack};

    fn manifest(paths: &[&str]) -> Vec<u8> {
        let themes: Vec<_> = paths.iter().map(|path| json!({"label": "x", "uiTheme": "vs", "path": path})).collect();
        json!({"name": "x", "contributes": {"themes": themes}}).to_string().into_bytes()
    }

    #[test]
    fn only_the_named_theme_files_are_read() {
        let manifest = manifest(&["./themes/a.json", "/themes/b.json", "themes/gone.json", "../../outside.json"]);
        let zip = pack(&[
            ("extension/package.json", &manifest, 8),
            ("extension/themes/a.json", b"A", 8),
            ("extension/themes/b.json", b"B", 0),
            ("extension/main.js", b"never read", 8),
            ("outside.json", b"never read", 0),
        ]);
        assert_eq!(themes_in(&zip).unwrap(), ["A", "B"]);
        assert_eq!(themes_in(&pack(&[("package.json", b"{}", 0)])), None);
        assert_eq!(themes_in(b"<html>"), None);
        assert_eq!(themes_in(&pack(&[("extension/package.json", b"{}", 0)])).unwrap().len(), 0);
    }

    #[test]
    fn sizes_and_counts_are_bounded() {
        let large = vec![b' '; MAX_FILE + 1];
        let zip = pack(&[
            ("extension/package.json", &manifest(&["a.json", "b.json"]), 8),
            ("extension/a.json", &large, 8),
            ("extension/b.json", b"B", 0),
        ]);
        assert_eq!(themes_in(&zip).unwrap(), ["B"]);

        let names: Vec<String> = (0..500).map(|n| format!("{n}.json")).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        // Every name leads to a file with this content.
        let extension = |names: &[&str], content: &[u8]| {
            let paths: Vec<String> = names.iter().map(|name| format!("extension/{name}")).collect();
            let manifest = manifest(names);
            let mut files = vec![("extension/package.json", &manifest[..], 8)];
            files.extend(paths.iter().map(|path| (path.as_str(), content, 8)));
            pack(&files)
        };
        let full = vec![b' '; MAX_FILE];
        let total: usize = themes_in(&extension(&names[..10], &full)).unwrap().iter().map(String::len).sum();
        assert!((MAX_UNPACKED - MAX_FILE..=MAX_UNPACKED).contains(&total), "{total}");
        assert_eq!(themes_in(&extension(&names, b"{}")).unwrap().len(), MAX_FILES);
        assert_eq!(themes_in(&extension(&["a.json"; 500], b"{}")).unwrap().len(), 1, "one file, read once");
    }

    /// Work that ends in an error is work too.
    #[test]
    fn damaged_files_use_up_the_room() {
        let paths: Vec<String> = (0..20).map(|n| format!("{n}.json")).collect();
        let names: Vec<&str> = paths.iter().map(String::as_str).chain(["good.json"]).collect();
        let manifest = manifest(&names);
        let paths: Vec<String> = paths.iter().map(|path| format!("extension/{path}")).collect();
        let mut files = vec![("extension/package.json", &manifest[..], 8)];
        files.extend(paths.iter().map(|path| (path.as_str(), &b"0123456789"[..], 0)));
        files.push(("extension/good.json", b"good", 0));
        let mut zip = pack(&files);
        for path in &paths[..2] {
            lie_about_size(&mut zip, path, 3);
        }
        assert_eq!(themes_in(&zip).unwrap().last().unwrap(), "good");
        for path in &paths[2..] {
            lie_about_size(&mut zip, path, 3);
        }
        assert_eq!(themes_in(&zip).unwrap(), Vec::<String>::new());
    }

    #[test]
    fn the_search_leaves_out_icon_themes_and_odd_ids() {
        let extension = |name: &str, shown: &str, tags: &[&str]| {
            json!({
                "publisher": {"publisherName": "someone", "displayName": "Some One"}, "extensionName": name,
                "displayName": shown, "tags": tags, "statistics": [{"statisticName": "install", "value": 1234.0}],
            })
        };
        let answer = json!({"results": [{"extensions": [
            extension("theme-dracula", "Dracula", &["theme"]),
            extension("material-icons", "Material Icon Theme", &[]),
            extension("symbols", "Symbols", &["icon-theme"]),
            extension("../x", "Odd", &[]),
        ]}]});
        let expected = Found {
            id: "someone.theme-dracula".into(),
            name: "Dracula".into(),
            publisher: "Some One".into(),
            installs: 1234,
        };
        assert_eq!(found(&answer), [expected]);
        assert!(found(&json!({"results": []})).is_empty());
    }

    #[test]
    fn an_id_has_two_plain_words() {
        for id in ["dracula-theme.theme-dracula", "GitHub.github-vscode-theme", "a.b_c"] {
            assert!(is_id(id), "{id}");
        }
        for text in ["", "dracula", "a.", ".b", "a.b.c", "a b.c", "a/b.c", "https://a.b", "가.나"] {
            assert!(!is_id(text), "{text}");
        }
    }
}
