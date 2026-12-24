//! A local desktop half is a separate download. Never use the gateway client,
//! its credentials or its certificate exceptions for the public repository.
use crate::{Error, Result, http};
use serde::{Deserialize, Serialize};
use std::time::Duration;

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
            let bytes = bounded(response, 16 << 20).await?;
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
