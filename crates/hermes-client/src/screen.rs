//! A local desktop half is a separate download. Never use the gateway client,
//! its credentials or its certificate exceptions for the public repository.
use crate::{Error, Result, http};
use serde::{Deserialize, Serialize};
use std::time::Duration;

pub mod local;

pub const MAX_SOURCE: usize = 16 << 20;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Pin {
    pub name: String,
    pub repo: String,
    pub sha: String,
    pub subdir: String,
}

impl Pin {
    pub fn urls(&self) -> Option<[String; 2]> {
        let project = self.repo.strip_prefix("https://github.com/").unwrap_or(&self.repo);
        let project = project.strip_suffix(".git").unwrap_or(project);
        let valid = |s: &str| {
            !s.is_empty()
                && s.len() <= 128
                && !matches!(s, "." | "..")
                && s.bytes().all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
        };
        if project.split('/').count() != 2
            || !project.split('/').all(valid)
            || self.sha.len() != 40
            || !self.sha.bytes().all(|b| b.is_ascii_hexdigit())
            || self.subdir.len() > 512
            || (!self.subdir.is_empty() && !self.subdir.split('/').all(valid))
        {
            return None;
        }
        let folder = if self.subdir.is_empty() { String::new() } else { format!("{}/", self.subdir) };
        Some(
            ["plugin.js", "desktop/plugin.js"]
                .map(|file| format!("https://raw.githubusercontent.com/{project}/{}/{folder}{file}", self.sha)),
        )
    }

    pub async fn download(&self) -> Result<String> {
        let invalid = || Error::Protocol("invalid desktop plugin".into());
        let urls = self.urls().ok_or_else(invalid)?;
        let client = reqwest::Client::builder()
            .use_preconfigured_tls(http::system_tls()?)
            .https_only(true)
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(20))
            .build()
            .map_err(http::transport)?;
        for url in urls {
            let response = http::send(client.get(url)).await?;
            if response.status() == reqwest::StatusCode::NOT_FOUND {
                continue;
            }
            if response.status() != reqwest::StatusCode::OK
                || response.headers().contains_key(reqwest::header::CONTENT_RANGE)
            {
                return Err(invalid());
            }
            let bytes = bounded(response, MAX_SOURCE).await?;
            if bytes.is_empty() {
                return Err(invalid());
            }
            return String::from_utf8(bytes).map_err(|_| invalid());
        }
        Err(invalid())
    }
}

pub(crate) async fn bounded(mut response: reqwest::Response, limit: usize) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(http::transport)? {
        if chunk.len() > limit - bytes.len() {
            return Err(Error::Protocol("plugin response too large".into()));
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

use crate::Client;
use reqwest::Method;
use serde_json::{Value, json};

fn path_for(owner: &str, profile: &str, path: &str) -> Option<String> {
    let segment = |s: &str| {
        !s.is_empty()
            && !matches!(s, "." | "..")
            && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.~".contains(&b))
    };
    if !segment(owner)
        || path.len() > 4096
        || profile.is_empty()
        || path.contains(['#', '\\'])
        || path.chars().any(char::is_control)
    {
        return None;
    }
    let (route, query) = path.split_once('?').unwrap_or((path, ""));
    let route = route.strip_prefix('/').unwrap_or(route);
    if !route.is_empty() && !route.strip_suffix('/').unwrap_or(route).split('/').all(segment) {
        return None;
    }
    let mut params = url::form_urlencoded::Serializer::new(String::new());
    for (key, value) in url::form_urlencoded::parse(query.as_bytes()) {
        if !segment(&key)
            || matches!(
                key.to_ascii_lowercase().as_str(),
                "profile" | "token" | "ticket" | "internal" | "display_ticket" | "attach"
            )
        {
            return None;
        }
        params.append_pair(&key, &value);
    }
    params.append_pair("profile", profile);
    Some(format!("/api/plugins/{owner}/{route}?{}", params.finish()))
}

pub struct Rest {
    method: Method,
    body: Option<Value>,
    timeout: Duration,
}
impl Rest {
    pub fn parse(options: Value) -> Option<Self> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields, rename_all = "camelCase")]
        struct Options {
            method: Option<String>,
            body: Option<Value>,
            timeout_ms: Option<u64>,
        }
        let o: Options = serde_json::from_value(options).ok()?;
        let method = match o.method.as_deref().unwrap_or("GET") {
            "GET" if o.body.is_none() => Method::GET,
            "POST" => Method::POST,
            "DELETE" => Method::DELETE,
            "PUT" => Method::PUT,
            "PATCH" => Method::PATCH,
            _ => return None,
        };
        if o.body.as_ref().is_some_and(|b| b.get("profile").is_some() || b.to_string().len() > 65536) {
            return None;
        }
        Some(Self {
            method,
            body: o.body,
            timeout: Duration::from_millis(o.timeout_ms.unwrap_or(10000).clamp(100, 10000)),
        })
    }
}

fn redact(value: &mut Value) {
    match value {
        Value::Object(fields) => fields.retain(|key, v| {
            let name = key.to_ascii_lowercase().replace(['-', '_'], "");
            if [
                "password",
                "token",
                "secret",
                "credential",
                "authorization",
                "cookie",
                "apikey",
                "headers",
                "privatekey",
            ]
            .iter()
            .any(|s| name.contains(s))
            {
                return false;
            }
            redact(v);
            true
        }),
        Value::Array(items) => items.iter_mut().for_each(redact),
        _ => {}
    }
}

pub enum ReadMethod {
    Ping,
    Heartbeat,
    Models,
}
impl ReadMethod {
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "ping" => Some(Self::Ping),
            "gateway.ping" => Some(Self::Heartbeat),
            "model.options" => Some(Self::Models),
            _ => None,
        }
    }
}

impl Client {
    /// Keep a plugin on this connection. Even an HTTP 401 from a plugin
    /// handler can follow a write, so there is no automatic second attempt.
    pub async fn plugin_rest(&self, owner: &str, profile: &str, path: &str, request: Rest) -> Result<Value> {
        let path = path_for(owner, profile, path).ok_or_else(|| Error::Protocol("invalid plugin path".into()))?;
        let keeper = self.0.keeper.clone()?;
        crate::auth::on(&self.0.rt, async move {
            let work = async {
                let response = keeper
                    .send_once(|http| {
                        let req = http.request(request.method, &path).timeout(request.timeout);
                        if let Some(body) = request.body { http::json_body(req, &body) } else { req }
                    })
                    .await?;
                if !response.status().is_success() {
                    return Err(Error::Protocol("plugin request failed".into()));
                }
                let data = bounded(response, 256 << 10).await?;
                if data.is_empty() {
                    return Ok(Value::Null);
                }
                let mut value =
                    serde_json::from_slice(&data).map_err(|_| Error::Protocol("invalid plugin response".into()))?;
                redact(&mut value);
                Ok(value)
            };
            tokio::time::timeout(request.timeout, work).await.map_err(|_| Error::Timeout)?
        })
        .await
    }

    pub async fn plugin_read(&self, profile: &str, method: ReadMethod) -> Result<Value> {
        let timeout = Duration::from_secs(10);
        match method {
            ReadMethod::Ping => Ok(json!({"pong":self.call_within("ping",json!({}),timeout).await?["pong"]==true})),
            ReadMethod::Heartbeat => {
                Ok(json!({"ok":self.call_within("gateway.ping",json!({}),timeout).await?["ok"]==true}))
            }
            ReadMethod::Models => {
                let raw =
                    self.call_within("model.options", json!({"profile":profile,"explicit_only":true}), timeout).await?;
                let models = crate::wire::models(&raw);
                let providers:Vec<_>=models.providers.into_iter().map(|p|json!({"slug":p.slug,"name":p.name,"models":p.models.into_iter().map(|m|m.id).collect::<Vec<_>>()})).collect();
                Ok(json!({"model":models.model,"provider":models.provider,"providers":providers}))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pin_accepts_only_a_github_project_and_full_commit() {
        let mut pin = Pin {
            name: "sample".into(),
            repo: "https://github.com/org/project".into(),
            sha: "1".repeat(40),
            subdir: "packages/one".into(),
        };
        assert_eq!(
            pin.urls().unwrap(),
            ["plugin.js", "desktop/plugin.js"]
                .map(|tail| format!("https://raw.githubusercontent.com/org/project/{}/packages/one/{tail}", pin.sha))
        );
        for value in [
            "https://github.com@evil.test/o/p",
            "http://github.com/o/p",
            "o/p?secret",
            "o/../p",
            "/o/p",
            "o/%2e",
            "https://other.test/o/p",
        ] {
            pin.repo = value.into();
            assert!(pin.urls().is_none());
        }
        pin.repo = "o/p".into();
        for value in ["..", "a/../b", "../p", "/path", "dir\\name", "a//p", "o/%2e", "p?x"] {
            pin.subdir = value.into();
            assert!(pin.urls().is_none());
        }
        pin.subdir.clear();
        assert!(pin.urls().is_some());
        for value in ["main", "abcd", &"g".repeat(40), &"0".repeat(41)] {
            pin.sha = value.into();
            assert!(pin.urls().is_none());
        }
    }
}

#[cfg(test)]
mod access_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_gateway_and_profile_are_not_plugin_parameters() {
        for bad in [
            "//evil.test/x",
            "http://evil.test/o",
            "../outside",
            "/a/../b",
            "/one//two",
            "/a/./b",
            "/a%2f..",
            "/%252e%252e",
            "/a\\b",
            "/a#x",
            "?profile=b",
            "?pr%6ffile=b",
            "?token=x",
            "?ticket=x",
            "?internal=x",
            "?attach=x",
            "?display_ticket=x",
            "/p\nx",
        ] {
            assert!(path_for("demo", "one", bad).is_none(), "{bad}");
        }
        for bad in ["", "..", "a/b", "x?y", "a%2fb"] {
            assert!(path_for(bad, "one", "/test").is_none())
        }
        assert_eq!(
            path_for("demo", "one two", "folder/test?q=space%20here").unwrap(),
            "/api/plugins/demo/folder/test?q=space+here&profile=one+two"
        );
        assert_eq!(path_for("demo", "one", "/").unwrap(), "/api/plugins/demo/?profile=one");
    }

    #[test]
    fn only_bounded_json_and_the_typed_methods_are_available() {
        for name in [
            "cli.exec",
            "session.delete",
            "approval.respond",
            "config.set",
            "config.get",
            "session.history",
            "prompt.submit",
            "model.save_key",
            "session.create",
            "other",
        ] {
            assert!(ReadMethod::parse(name).is_none());
        }
        assert!(ReadMethod::parse("ping").is_some());
        assert!(ReadMethod::parse("model.options").is_some());
        for data in [
            json!({"headers":{}}),
            json!({"method":"TRACE"}),
            json!({"method":"POST","body":{"profile":"wrong"}}),
            json!({"method":"POST","body":"x".repeat(65537)}),
        ] {
            assert!(Rest::parse(data).is_none());
        }
        assert!(Rest::parse(json!({"method":"POST","body":{"hello":true}})).is_some());
        let mut body = json!({"ok":true,"data":[{"access_token":"private","headers":["private"],"text":"fine","password":"private"}]});
        redact(&mut body);
        assert!(!body.to_string().contains("private"));
        assert_eq!(body["data"][0]["text"], "fine");
    }
}
