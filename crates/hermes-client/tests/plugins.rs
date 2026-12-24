//! The calls for plugins against a scripted gateway: what goes out, and what happens to a lost answer.
mod gateway;

use gateway::{Gateway, done, reason};
use hermes_client::plugins::{Accepted, Entry, Inspection, Install, Origin, Updated};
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
    let wanted = json!({"action": "install", "profile": "work", "identifier": "a/b", "enable": false, "force": false,
        "inspected_sha": "a".repeat(40)});
    assert_eq!(request["params"], wanted);
    socket.refuse(&request, "source_moved").await;
    assert_eq!(reason(done(install).await), "source_moved");

    let update = start(&client, |client| async move { client.update_plugin("work", "a", Accepted::default()).await });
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
    let install = Install { origin: entry.origin(), reviewed: Inspection::default(), enable: true, force: true };
    assert!(matches!(client.install_plugin("", &install).await, Err(Error::Invalid(_))));
    socket.silent().await;
}

#[tokio::test]
async fn a_lost_install_is_not_sent_again() {
    let mut gateway = Gateway::start().await;
    let (client, mut events) = gateway.client();
    let mut socket = gateway.connected().await;
    events.until(|state| matches!(state, ConnState::Online { .. })).await;

    let install = Install { origin: Entry::default().origin(), reviewed: review(), enable: true, force: false };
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
