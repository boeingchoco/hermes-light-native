//! The calls for plugins against a scripted gateway: what goes out, and what happens to a lost answer.
mod gateway;

use gateway::{Gateway, done, reason};
use hermes_client::plugins::{Accepted, Entry, Inspection, Install, Origin, Plugin, Updated};
use hermes_client::{Client, ConnState, Error};
use serde_json::{Map, Value, json};
use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use tokio::task::JoinHandle;

fn start<T: Send + 'static, F: Future<Output = T> + Send + 'static>(
    client: &Client,
    call: impl FnOnce(Client) -> F,
) -> JoinHandle<T> {
    tokio::spawn(call(client.clone()))
}

fn review() -> Inspection {
    Inspection { sha: "a".repeat(40), ..Inspection::default() }
}

#[tokio::test]
async fn calls_name_their_profile_and_only_known_fields() {
    let mut gateway = Gateway::start().await;
    let (client, mut events) = gateway.client();
    let mut socket = gateway.connected().await;
    events.until(|state| matches!(state, ConnState::Online { .. })).await;

    let list = start(&client, |client| async move { client.plugins("work").await });
    let request = socket.request("plugins.manage").await;
    assert_eq!(request["params"], json!({"action": "list", "profile": "work"}));
    socket.answer(&request, json!({"plugins": [{"name": "a"}, {}]})).await;
    assert_eq!(done(list).await.unwrap().len(), 1);

    // No profile is the one the gateway was started with.
    let switch = start(&client, |client| async move { client.switch_plugin("", "a", true).await });
    let request = socket.request("plugins.manage").await;
    assert_eq!(request["params"], json!({"action": "toggle", "key": "a", "enable": true}));
    socket.answer(&request, json!({"ok": true, "restart_required": true})).await;
    assert!(done(switch).await.unwrap().restart_required);

    let install = Install {
        origin: Origin::Git { source: "a/b".into(), commit: None },
        reviewed: review(),
        enable: false,
        force: false,
    };
    let install = start(&client, |client| async move { client.install_plugin("work", &install).await });
    let request = socket.request("plugins.manage").await;
    // The review found no rights. Should the install find some, it has to stop.
    let nothing = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
    let wanted = json!({"action": "install", "profile": "work", "identifier": "a/b", "enable": false, "force": false,
        "inspected_sha": "a".repeat(40), "capability_consent": {"sha": "a".repeat(40), "hash": nothing}});
    assert_eq!(request["params"], wanted);
    socket.refuse(&request, "source_moved").await;
    assert_eq!(reason(done(install).await), "source_moved");

    let plugin = Plugin { name: "a".into(), ..Plugin::default() };
    let update =
        start(&client, |client| async move { client.update_plugin("work", &plugin, &Accepted::default()).await });
    let request = socket.request("plugins.manage").await;
    assert_eq!(
        (&request["params"]["accept_capabilities"], &request["params"]["force"]),
        (&json!(false), &json!(false))
    );
    socket.answer(&request, json!({"ok": false, "consent_required": true, "delta_lines": ["tools: x"]})).await;
    assert!(matches!(done(update).await.unwrap(), Updated::NeedsConsent { added, .. } if added == ["tools: x"]));

    let save = start(&client, |client| async move { client.set_plugin_fields("", "a", Map::new()).await });
    let request = socket.request("plugins.manage").await;
    assert_eq!(request["params"], json!({"action": "settings", "key": "a", "values": {}}));
    let refusal = json!({"code": 4021, "message": "'days' must be a number"});
    socket.send(json!({"jsonrpc": "2.0", "id": request["id"], "error": refusal})).await;
    let error = done(save).await.unwrap_err();
    assert_eq!((error.reason(), error.to_string().as_str()), ("refused", "'days' must be a number"));
}

#[tokio::test]
async fn an_unreviewed_source_is_not_sent() {
    let mut gateway = Gateway::start().await;
    let (client, mut events) = gateway.client();
    let mut socket = gateway.connected().await;
    events.until(|state| matches!(state, ConnState::Online { .. })).await;
    let entry = Entry { name: "a".into(), ..Entry::default() };
    let install = Install {
        origin: Origin::Catalogue(Box::new(entry)),
        reviewed: Inspection::default(),
        enable: true,
        force: true,
    };
    assert!(matches!(client.install_plugin("", &install).await, Err(Error::Invalid(_))));
    socket.silent().await;
}

/// An entry for one of several plugins of a repository.
fn entry(folder: &str, commit: char) -> Entry {
    let sha = commit.to_string().repeat(40);
    Entry {
        name: "garden".into(),
        repo: "https://example.org/all".into(),
        subdir: folder.into(),
        sha,
        ..Entry::default()
    }
}

fn found(entry: &Entry) -> Value {
    json!({"status": "found", "entry": {"name": entry.name, "repo": entry.repo, "sha": entry.sha, "subdir": entry.subdir}})
}

#[tokio::test]
async fn an_entry_is_read_and_installed_as_it_was_shown() {
    let mut gateway = Gateway::start().await;
    let (client, mut events) = gateway.client();
    let mut socket = gateway.connected().await;
    events.until(|state| matches!(state, ConnState::Online { .. })).await;
    let shown = entry("garden", 'a');
    let origin = Origin::Catalogue(Box::new(shown.clone()));

    let read = start(&client, {
        let origin = origin.clone();
        |client| async move { client.inspect_plugin("", &origin).await }
    });
    let request = socket.request("plugins.manage").await;
    let wanted = json!({"action": "inspect", "identifier": "https://example.org/all#garden", "ref": shown.sha});
    assert_eq!(request["params"], wanted);
    socket.answer(&request, json!({"ok": true, "agent": true, "agent_name": "garden", "sha": "b".repeat(40)})).await;
    // The pin is a tag, and this is its commit.
    let reviewed = done(read).await.unwrap();
    let install = Install { origin, reviewed, enable: true, force: false };

    // Another folder at the same commit is another plugin.
    let call = |install: Install| start(&client, |client| async move { client.install_plugin("", &install).await });
    let refused = call(install.clone());
    let request = socket.request("plugins.catalog.lookup").await;
    socket.answer(&request, found(&entry("weeds", 'a'))).await;
    assert_eq!(reason(done(refused).await), "source_moved");
    socket.silent().await;

    // The entry stays the same up to the install, and the gateway may still resolve its name to something else.
    let cases = [
        ('b', entry("garden", 'a'), None),
        ('c', entry("garden", 'a'), Some("https://example.org/all#garden @ cccccccc")),
        ('b', entry("weeds", 'a'), Some("https://example.org/all#weeds @ aaaaaaaa")),
    ];
    for (commit, after, instead) in cases {
        let installed = call(install.clone());
        let request = socket.request("plugins.catalog.lookup").await;
        socket.answer(&request, found(&shown)).await;
        let request = socket.request("plugins.manage").await;
        assert_eq!(
            (&request["params"]["action"], &request["params"]["catalog_name"]),
            (&json!("install"), &json!("garden"))
        );
        assert_eq!(request["params"]["inspected_sha"], "b".repeat(40));
        socket.answer(&request, json!({"ok": true, "plugin_name": "garden", "enabled": true})).await;
        let request = socket.request("plugins.manage").await;
        let row = json!({"name": "garden", "catalog_name": "garden", "installed_sha": commit.to_string().repeat(40)});
        socket.answer(&request, json!({"plugins": [row]})).await;
        let request = socket.request("plugins.catalog.lookup").await;
        socket.answer(&request, found(&after)).await;
        let installed = done(installed).await.unwrap();
        assert_eq!((installed.status.is_some(), installed.instead.as_deref()), (true, instead));
    }
}

#[tokio::test]
async fn a_yes_to_an_update_holds_for_one_commit() {
    let mut gateway = Gateway::start().await;
    let (client, mut events) = gateway.client();
    let mut socket = gateway.connected().await;
    events.until(|state| matches!(state, ConnState::Online { .. })).await;
    let plugin = Plugin { name: "garden".into(), catalogue_name: Some("garden".into()), ..Plugin::default() };
    let yes = Accepted { additions: true, findings: false, sha: Some("a".repeat(40)) };
    let call = |yes: Accepted| {
        let plugin = plugin.clone();
        start(&client, |client| async move { client.update_plugin("work", &plugin, &yes).await })
    };

    // The catalogue has gone on to the next commit: the gateway is asked anew, without the yes.
    let update = call(yes.clone());
    let request = socket.request("plugins.catalog.lookup").await;
    socket.answer(&request, found(&entry("", 'b'))).await;
    let request = socket.request("plugins.manage").await;
    assert_eq!(request["params"]["accept_capabilities"], false);
    let more = json!({"ok": false, "consent_required": true, "sha": "b".repeat(40), "delta_lines": ["hooks: x"]});
    socket.answer(&request, more).await;
    let wanted = Updated::NeedsConsent { sha: Some("b".repeat(40)), added: vec!["hooks: x".into()] };
    assert_eq!(done(update).await.unwrap(), wanted);

    // The same commit. What the gateway took in the end is told when it is another one.
    for (commit, instead) in [('a', None), ('b', Some("b".repeat(40)))] {
        let update = call(yes.clone());
        let request = socket.request("plugins.catalog.lookup").await;
        socket.answer(&request, found(&entry("", 'a'))).await;
        let request = socket.request("plugins.manage").await;
        assert_eq!(request["params"]["accept_capabilities"], true);
        socket.answer(&request, json!({"ok": true, "sha": commit.to_string().repeat(40)})).await;
        assert!(matches!(done(update).await.unwrap(), Updated::Done { instead: other, .. } if other == instead));
    }

    // Without an answer about the entry nobody knows what the yes would be for.
    let update = call(yes);
    let request = socket.request("plugins.catalog.lookup").await;
    socket.answer(&request, json!({"status": "unavailable"})).await;
    let request = socket.request("plugins.manage").await;
    assert_eq!(request["params"]["accept_capabilities"], false);
    socket.answer(&request, json!({"ok": true, "unchanged": true})).await;
    done(update).await.unwrap();
}

#[tokio::test]
async fn a_lost_install_is_not_sent_again() {
    let mut gateway = Gateway::start().await;
    let (client, mut events) = gateway.client();
    let mut socket = gateway.connected().await;
    events.until(|state| matches!(state, ConnState::Online { .. })).await;

    let install = Install {
        origin: Origin::Git { source: "a/b".into(), commit: None },
        reviewed: review(),
        enable: true,
        force: false,
    };
    let call = start(&client, {
        let install = install.clone();
        |client| async move { client.install_plugin("work", &install).await }
    });
    socket.request("plugins.manage").await;
    drop(socket);
    assert_eq!(reason(done(call).await), "connection_lost");

    // While the gateway is away nothing is kept for later either.
    events.until(|state| matches!(state, ConnState::Offline { .. })).await;
    assert_eq!(reason(client.install_plugin("work", &install).await), "offline");
    client.reconnect_now();
    let mut socket = gateway.connected().await;
    events.until(|state| matches!(state, ConnState::Online { .. })).await;
    socket.silent().await;
}

#[tokio::test]
async fn secrets_go_to_the_profile_and_old_gateways_have_no_desktop_half() {
    let mut gateway = Gateway::with_rest(|target, body| match target {
        "PUT /api/env?profile=work" if body == json!({"key": "GARDEN_KEY", "value": "s"}) => (200, json!({"ok": true})),
        "PUT /api/env" => (409, json!({"detail": "This setting is managed."})),
        "GET /api/status?profile=work" => (200, json!({"gateway_shared_with": ["default", "work"]})),
        "GET /api/status" => (200, json!({"gateway_shared_with": null})),
        "GET /api/desktop-plugins/read?path=%2Fsrv%2Fa%2Fplugin.js" => (200, json!({"text": "export default 1"})),
        "GET /api/desktop-plugins/list?path=%2Fsrv" => (404, json!({"detail": "Not a desktop plugin folder"})),
        _ => (404, json!({"detail": "Not Found"})),
    })
    .await;
    let (client, _events) = gateway.client();
    let _socket = gateway.connected().await;
    client.set_env("work", "GARDEN_KEY", "s").await.unwrap();
    assert_eq!(client.set_env("", "GARDEN_KEY", "s").await.unwrap_err().to_string(), "This setting is managed.");
    // Each agent can have a gateway of its own.
    assert_eq!(client.gateway_shared_with("work").await.unwrap(), ["default", "work"]);
    assert!(client.gateway_shared_with("").await.unwrap().is_empty());
    assert_eq!(client.read_desktop_plugin("/srv/a/plugin.js").await.unwrap().unwrap(), "export default 1");
    assert_eq!(client.desktop_plugins_root().await.unwrap(), None);
    assert_eq!(reason(client.desktop_plugins_in("/srv").await), "http_404");
}

/// A gateway whose answers about a restart are `answers`, then the last one again.
async fn restarting(answers: Vec<(u16, Value)>) -> (Gateway, Arc<AtomicUsize>) {
    let sent = Arc::new(AtomicUsize::new(0));
    let (posts, polls) = (sent.clone(), AtomicUsize::new(0));
    let gateway = Gateway::with_rest(move |target, _| match target {
        "POST /api/gateway/restart?profile=work" => {
            posts.fetch_add(1, Ordering::SeqCst);
            (200, json!({"ok": true}))
        }
        "GET /api/actions/gateway-restart/status?lines=1&profile=work" => {
            let poll = polls.fetch_add(1, Ordering::SeqCst);
            answers[poll.min(answers.len() - 1)].clone()
        }
        _ => (404, Value::Null),
    });
    (gateway.await, sent)
}

#[tokio::test]
async fn a_restart_is_asked_for_once_and_waited_for() {
    let away = (503, Value::Null);
    let answers = vec![away.clone(), (200, json!({"running": true})), (200, json!({"running": false, "exit_code": 0}))];
    let (gateway, sent) = restarting(answers).await;
    let (client, _events) = gateway.client();
    client.restart_gateway("work").await.unwrap();
    assert_eq!(sent.load(Ordering::SeqCst), 1);

    let (gateway, _) = restarting(vec![(200, json!({"running": false, "exit_code": 1}))]).await;
    let (client, _events) = gateway.client();
    assert_eq!(reason(client.restart_gateway("work").await), "restart_failed");
}
