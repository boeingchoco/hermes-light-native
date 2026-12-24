//! A plugin from its review to its removal, on a real gateway. It comes from a git repository that the test
//! makes beside the throwaway home, and does nothing.
mod live;

use hermes_client::plugins::{Accepted, FieldKind, Install, Origin, Plugin, Source, Updated};
use hermes_client::{Client, ConnState};
use live::{Backend, backend, connect, pause, test};
use serde_json::{Map, json};
use std::path::{Path, PathBuf};
use std::process::Command;

const MANIFEST: &str = r#"
name: weather-notes
version: 1.0.0
description: Does nothing.
capabilities: [llm.side_question]
requires_env: [WEATHER_NOTES_KEY]
config_schema:
  units: {type: string, choices: [metric, imperial], default: metric}
  days: {type: integer, default: 3}
  secret_key: {type: secret}
"#;

struct Repository(PathBuf);

impl Repository {
    fn new(backend: &Backend, name: &str) -> Repository {
        let folder = backend.home.parent().unwrap().join(name);
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(folder.join("desktop")).unwrap();
        let repository = Repository(folder);
        repository.git(&["init", "-q"]);
        repository.write("__init__.py", "def register(ctx):\n    pass\n");
        repository.write("desktop/plugin.js", "export default { id: 'weather-notes', register() {} }\n");
        repository.commit(MANIFEST);
        repository
    }

    fn write(&self, name: &str, text: &str) {
        std::fs::write(self.0.join(name), text).unwrap();
    }

    fn commit(&self, manifest: &str) {
        self.write("plugin.yaml", manifest);
        self.git(&["add", "-A"]);
        self.git(&["-c", "user.name=Test", "-c", "user.email=test@example.org", "commit", "-qm", "change"]);
    }

    fn git(&self, args: &[&str]) {
        assert!(Command::new("git").arg("-C").arg(&self.0).args(args).status().unwrap().success());
    }

    fn origin(&self) -> Origin {
        Origin::Git { source: address(&self.0), commit: None }
    }
}

fn address(folder: &Path) -> String {
    format!("file://{}", folder.display())
}

async fn row(client: &Client, name: &str) -> Option<Plugin> {
    client.plugins("").await.unwrap().into_iter().find(|plugin| plugin.name == name)
}

#[test]
fn a_plugin_from_review_to_removal() {
    let Some(backend) = backend("HLN_LIVE") else {
        return;
    };
    test(async |rt| {
        let (client, mut events) = connect(&rt, backend.endpoint(), backend.credential());
        events.online().await;
        let repository = Repository::new(&backend, "weather-notes");
        let origin = repository.origin();

        let old = client.inspect_plugin("", &origin).await.unwrap();
        assert!(old.agent_half && old.desktop_half && old.insecure);
        assert_eq!(old.capabilities.as_ref().unwrap().declared[0].0, "llm.side_question");
        let mut install = Install { origin: origin.clone(), reviewed: old, enable: true, force: false };

        // Someone pushes while the user reads: what they agreed to is no longer what is there.
        repository.commit(&MANIFEST.replace("1.0.0", "1.1.0"));
        assert_eq!(client.install_plugin("", &install).await.unwrap_err().reason(), "source_moved");
        assert!(row(&client, "weather-notes").await.is_none());

        install.reviewed = client.inspect_plugin("", &origin).await.unwrap();
        let installed = client.install_plugin("", &install).await.unwrap();
        assert_eq!((installed.name.as_str(), installed.enabled), ("weather-notes", true));
        assert_eq!(installed.missing_env, ["WEATHER_NOTES_KEY"]);
        let again = client.install_plugin("", &install).await.unwrap_err();
        assert!(again.reason() == "refused" && again.to_string().contains("already exists"), "{again:?}");

        let plugin = row(&client, "weather-notes").await.unwrap();
        assert_eq!((plugin.version.as_str(), plugin.source), ("1.1.0", Source::Git));
        assert!(plugin.is_enabled() && plugin.is_listed() && plugin.is_removable() && plugin.desktop_half);
        let kinds: Vec<_> = plugin.fields.iter().map(|field| field.kind).collect();
        assert_eq!(kinds, [FieldKind::Choice, FieldKind::Number, FieldKind::Secret]);
        assert!(!plugin.fields[2].has_value);

        let off = client.switch_plugin("", plugin.id(), false).await.unwrap();
        assert!(!off.unchanged && !off.plugin.unwrap().is_enabled());
        assert!(client.switch_plugin("", plugin.id(), true).await.unwrap().plugin.unwrap().is_enabled());

        client.set_env("", plugin.fields[2].env.as_ref().unwrap(), "not-a-secret").await.unwrap();
        let values = Map::from_iter([("units".to_owned(), json!("imperial"))]);
        let saved = client.set_plugin_fields("", plugin.id(), values).await.unwrap().unwrap();
        assert_eq!(saved.fields[0].value, "imperial");
        assert!(saved.fields[2].has_value && saved.fields[2].value.is_null());
        let wrong = Map::from_iter([("days".to_owned(), json!("many"))]);
        assert_eq!(client.set_plugin_fields("", plugin.id(), wrong).await.unwrap_err().reason(), "refused");

        repository.commit(&MANIFEST.replace("1.0.0", "1.2.0"));
        let checked = client.check_plugins("").await.unwrap();
        assert!(checked.plugins.iter().any(|plugin| plugin.name == "weather-notes" && plugin.update.is_some()));
        let updated = client.update_plugin("", plugin.id(), Accepted::default()).await.unwrap();
        assert!(matches!(updated, Updated::Done { unchanged: false, .. }), "{updated:?}");
        let plugin = row(&client, "weather-notes").await.unwrap();
        assert_eq!((plugin.version.as_str(), &plugin.fields[0].value), ("1.2.0", &json!("imperial")));

        client.remove_plugin("", plugin.id()).await.unwrap();
        assert!(row(&client, "weather-notes").await.is_none());
        assert_eq!(client.remove_plugin("", plugin.id()).await.unwrap_err().reason(), "refused");
    });
}

#[test]
fn a_slow_source_holds_nothing_up() {
    let Some(backend) = backend("HLN_LIVE") else {
        return;
    };
    test(async |rt| {
        let (client, mut events) = connect(&rt, backend.endpoint(), backend.credential());
        events.online().await;
        // It takes connections and never says a word.
        let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let source = format!("http://{}/slow.git", silent.local_addr().unwrap());
        let slow = rt.spawn({
            let client = client.clone();
            async move { client.inspect_plugin("", &Origin::Git { source, commit: None }).await }
        });
        pause(&rt, 12_000).await;
        assert!(!slow.is_finished());
        client.plugins("").await.unwrap();
        assert!(matches!(client.state(), ConnState::Online { .. }));
        drop(silent);
        assert_eq!(slow.await.unwrap().unwrap_err().reason(), "refused");
    });
}

#[test]
fn the_catalogue_and_the_routes_for_windows() {
    let Some(backend) = backend("HLN_LIVE") else {
        return;
    };
    test(async |rt| {
        let (client, mut events) = connect(&rt, backend.endpoint(), backend.credential());
        events.online().await;
        let entries = client.plugin_catalogue().await.unwrap();
        assert!(entries.len() > 100 && entries.iter().all(|entry| entry.sha.len() == 40 && entry.tier.is_some()));

        let on = client.plugin_auto_update("").await.unwrap();
        assert_eq!(client.set_plugin_auto_update("", !on).await.unwrap(), !on);
        assert_eq!(client.set_plugin_auto_update("", on).await.unwrap(), on);
        assert!(client.gateway_shared_with("").await.unwrap().is_empty());
        // `hermes serve` has no plugins for a window.
        assert_eq!(client.desktop_plugins_root().await.unwrap(), None);
    });
}
