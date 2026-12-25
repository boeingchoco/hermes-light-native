//! A plugin from its review to its removal, on a real gateway. It comes from a git repository that the test
//! makes beside the throwaway home, and does nothing.
mod live;

use hermes_client::plugins::{Accepted, FieldKind, Install, Origin, Plugin, Source, Updated};
use hermes_client::screen::ReadMethod;
use hermes_client::{Client, ConnState, List};
use live::{Backend, ask, backend, connect, pause, test};
use serde_json::{Map, Value, json};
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

/// The server reads its settings, changes them and writes them back. Of two changes at the same time one is lost.
static SETTINGS: std::sync::Mutex<()> = std::sync::Mutex::new(());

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
    let _alone = SETTINGS.lock();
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
        let updated = client.update_plugin("", &plugin, &Accepted::default()).await.unwrap();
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
    let _alone = SETTINGS.lock();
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

/// The gateway knows every list that a plugin may ask for, and nothing said in a chat comes along.
#[test]
fn the_lists_for_a_screen() {
    let Some(backend) = backend("HLN_LIVE") else {
        return;
    };
    test(async |rt| {
        let (client, mut events) = connect(&rt, backend.endpoint(), backend.credential());
        events.online().await;
        let key = ask(&client, "SECRET words").await;
        events.turn(&key).await;
        let project = json!({"name": "Garden", "folders": [backend.home]});
        client.call("projects.create", project).await.unwrap();
        let job = json!({"action": "add", "name": "Water", "schedule": "every 9h", "prompt": "SECRET prompt"});
        client.call("cron.manage", job).await.unwrap();
        let nameless =
            json!({"action": "add", "schedule": "every 9h", "prompt": "SECRET prompt of a job without a name"});
        client.call("cron.manage", nameless).await.unwrap();

        let read = async |name: &str, params: Value| {
            let list = List::parse("default", name, &params).unwrap();
            let answer = client.plugin_list(list).await.unwrap_or_else(|e| panic!("{name}: {e:?}"));
            assert!(!answer.to_string().contains("SECRET"), "{name}: {answer}");
            answer
        };
        let of_chat = json!({"session_id": key.id});
        for name in ["session.list", "session.active_list"] {
            let chats = read(name, Value::Null).await;
            assert!(chats["sessions"].as_array().unwrap().iter().any(|row| row["id"] == key.id), "{name}: {chats}");
        }
        let info = read("session.info", of_chat.clone()).await;
        assert_eq!(info["usage"], read("session.usage", of_chat.clone()).await);
        assert!(info["usage"]["total"].as_u64() > Some(0) && info["model"] == "mock-model", "{info}");
        assert_eq!(read("projects.list", Value::Null).await["projects"][0]["name"], "Garden");
        let limits = json!({"preview_limit": 3, "session_limit": 50, "per_project_limit": 5});
        let tree = read("projects.tree", limits).await;
        assert!(tree["projects"].as_array().unwrap().iter().any(|row| row["label"] == "Garden"), "{tree}");
        assert_eq!(read("profiles.list", Value::Null).await["profiles"][0]["name"], "default");
        assert_eq!(read("subagent.list", of_chat.clone()).await["subagents"], json!([]));
        let jobs = read("cron.manage", json!({"action": "list", "include_disabled": true})).await;
        assert!(jobs["jobs"].as_array().unwrap().iter().any(|job| job["name"] == "Water"), "{jobs}");
        assert!(jobs["jobs"].as_array().unwrap().iter().any(|job| job["name"] == job["job_id"]), "{jobs}");
        for name in ["session.info", "session.usage"] {
            let other = List::parse("somebody", name, &of_chat).unwrap();
            assert!(client.plugin_list(other).await.is_err(), "{name} of another agent");
        }
        for (method, sign) in [(ReadMethod::Ping, "pong"), (ReadMethod::Heartbeat, "ok"), (ReadMethod::Models, "model")]
        {
            let answer = client.plugin_read("default", method).await.unwrap();
            assert!(answer[sign] == true || answer[sign] == "mock-model", "{sign}: {answer}");
        }
        let stored = client.plugin_sessions("default", 5).await.unwrap();
        assert!(!stored.to_string().contains("SECRET") && stored["total"].as_u64() > Some(0), "{stored}");
        client.delete(&key).await.unwrap();
    });
}
