//! Races between the live socket, the event log and the UI, against a scripted gateway.
mod gateway;

use gateway::{Events, Gateway, Socket, cancel, cut_log, done, event, log, question, reason, snapshot};
use hermes_client::api::{NewSession, Opened, Submit};
use hermes_client::model::SessionKey;
use hermes_client::{Client, ConnState, Result};
use parking_lot::Mutex;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::task::JoinHandle;

fn key(id: &str) -> SessionKey {
    SessionKey { profile: "work".into(), id: id.into() }
}

fn open(client: &Client, id: &str) -> JoinHandle<Result<Opened>> {
    let (client, key) = (client.clone(), key(id));
    tokio::spawn(async move { client.open(&key).await })
}

fn create(client: &Client, new: &NewSession) -> JoinHandle<Result<Opened>> {
    let (client, new) = (client.clone(), new.clone());
    tokio::spawn(async move { client.create(new).await })
}

fn say_yes(client: &Client, id: &'static str) -> JoinHandle<Result<()>> {
    let client = client.clone();
    tokio::spawn(async move { client.answer_server_request(id, json!({"value": "yes"})).await })
}

/// Ends a call like a view that is gone.
async fn give_up<T>(call: JoinHandle<T>) {
    call.abort();
    settle().await;
}

/// Lets the client notice what was done just now.
async fn settle() {
    tokio::time::sleep(Duration::from_millis(50)).await;
}

/// So much time goes by at once.
async fn pass(time: Duration) {
    settle().await;
    tokio::time::pause();
    tokio::time::advance(time).await;
    tokio::time::resume();
}

/// Cuts the connection and waits until the client knows it.
async fn cut(socket: Socket, events: &mut Events) {
    drop(socket);
    events.until(|state| matches!(state, ConnState::Offline { .. })).await;
}

/// A client with the chat `chat` open after its event 5.
async fn chat_open(gateway: &mut Gateway) -> (Client, Events, Socket) {
    let (client, events) = gateway.client();
    let mut socket = gateway.connected().await;
    let opened = open(&client, "chat");
    let resume = socket.request("session.resume").await;
    socket.answer(&resume, snapshot("chat", 5)).await;
    assert_eq!(done(opened).await.unwrap().last_seq, 5);
    (client, events, socket)
}

fn with(mut answer: Value, field: &str, value: Value) -> Value {
    answer[field] = value;
    answer
}

#[tokio::test]
async fn an_open_chat_reports_its_events_in_order() {
    let mut gateway = Gateway::start().await;
    let (_client, mut events, mut socket) = chat_open(&mut gateway).await;
    for seq in [6, 7, 7] {
        socket.event(event("chat", seq)).await;
    }
    assert_eq!(events.chat().await, "chat 6");
    assert_eq!(events.chat().await, "chat 7");
    events.silent().await;
}

// ---- questions of the agent ----

#[tokio::test]
async fn a_question_that_was_settled_during_the_reconnect_stays_away() {
    let mut gateway = Gateway::start().await;
    let (_client, mut events, mut socket) = chat_open(&mut gateway).await;
    socket.ask("chat", "srq-1").await;
    assert_eq!(events.chat().await, "chat ?srq-1");
    drop(socket);

    let mut socket = gateway.connected().await;
    let resume = socket.request("session.resume").await;
    socket.answer(&resume, with(snapshot("chat", 6), "open_requests", json!([question("chat", "srq-1")]))).await;
    // Another device answers now.
    let since = socket.request("session.events.since").await;
    assert_eq!(since["params"]["last_seen"], 5);
    socket.answer(&since, log(vec![event("chat", 6), cancel("chat", 7, "srq-1")], 7)).await;
    assert_eq!(events.chat().await, "chat 6");
    assert_eq!(events.chat().await, "chat 7");
    events.silent().await;
}

#[tokio::test]
async fn a_question_is_not_shown_when_its_end_is_here_already() {
    let mut gateway = Gateway::start().await;
    let (_client, mut events, socket) = chat_open(&mut gateway).await;
    drop(socket);

    let mut socket = gateway.connected().await;
    let resume = socket.request("session.resume").await;
    socket.event(cancel("chat", 6, "srq-1")).await;
    let open = json!([question("chat", "srq-1"), question("chat", "srq-2")]);
    socket.answer(&resume, with(snapshot("chat", 5), "open_requests", open)).await;
    assert_eq!(events.chat().await, "chat ?srq-2");
    assert_eq!(events.chat().await, "chat 6");
    events.silent().await;
}

#[tokio::test]
async fn opening_a_chat_gives_the_newest_questions() {
    let mut gateway = Gateway::start().await;
    let (client, _events) = gateway.client();
    let mut socket = gateway.connected().await;
    let opened = open(&client, "chat");
    let resume = socket.request("session.resume").await;
    let running = with(snapshot("chat", 5), "running", json!(true));
    socket.answer(&resume, with(running, "open_requests", json!([question("chat", "srq-1")]))).await;
    let since = socket.request("session.events.since").await;
    let end = log(vec![event("chat", 5), cancel("chat", 6, "srq-1")], 6);
    socket.answer(&since, with(end, "open_requests", json!([question("chat", "srq-2")]))).await;
    let opened = done(opened).await.unwrap();
    assert_eq!(opened.snapshot["open_requests"], json!([question("chat", "srq-2")]));
    assert_eq!(opened.last_seq, 6);
}

#[tokio::test]
async fn an_answer_waits_until_its_chat_is_subscribed_again() {
    let mut gateway = Gateway::start().await;
    let (client, mut events, mut socket) = chat_open(&mut gateway).await;
    socket.ask("chat", "srq-1").await;
    assert_eq!(events.chat().await, "chat ?srq-1");
    let lost = say_yes(&client, "srq-1");
    assert_eq!(socket.next().await["id"], "srq-1");
    cut(socket, &mut events).await;
    let again = say_yes(&client, "srq-1");

    // The server drops an answer from a socket that is not subscribed, and says nothing.
    let mut socket = gateway.connected().await;
    let resume = socket.request("session.resume").await;
    socket.silent().await;
    socket.answer(&resume, with(snapshot("chat", 5), "open_requests", json!([question("chat", "srq-1")]))).await;
    assert_eq!(reason(done(lost).await), "connection_lost");
    assert_eq!(events.chat().await, "chat ?srq-1");
    assert_eq!(socket.next().await["result"]["value"], "yes");
    socket.event(cancel("chat", 6, "srq-1")).await;
    done(again).await.unwrap();
}

#[tokio::test]
async fn an_answer_that_comes_too_late_is_done() {
    let mut gateway = Gateway::start().await;
    let (client, mut events, mut socket) = chat_open(&mut gateway).await;
    socket.ask("chat", "srq-1").await;
    assert_eq!(events.chat().await, "chat ?srq-1");
    cut(socket, &mut events).await;
    let late = say_yes(&client, "srq-1");

    let mut socket = gateway.connected().await;
    let resume = socket.request("session.resume").await;
    socket.answer(&resume, snapshot("chat", 6)).await;
    let since = socket.request("session.events.since").await;
    socket.answer(&since, log(vec![cancel("chat", 6, "srq-1")], 6)).await;
    done(late).await.unwrap();
    socket.silent().await;
}

// ---- the event log ----

#[tokio::test]
async fn live_events_survive_a_log_that_was_cut() {
    let mut gateway = Gateway::start().await;
    let (client, mut events) = gateway.client();
    let mut socket = gateway.connected().await;
    let opened = open(&client, "chat");
    let resume = socket.request("session.resume").await;
    socket.answer(&resume, with(snapshot("chat", 1000), "running", json!(true))).await;
    socket.event(event("chat", 1001)).await;
    socket.event(event("chat", 1002)).await;
    for last_seen in [500, 875, 969, 993] {
        let since = socket.request("session.events.since").await;
        assert_eq!(since["params"]["last_seen"], last_seen);
        socket.answer(&since, cut_log(1002)).await;
    }
    assert_eq!(done(opened).await.unwrap().last_seq, 1000);
    assert_eq!(events.chat().await, "chat 1001");
    assert_eq!(events.chat().await, "chat 1002");
}

#[tokio::test]
async fn a_fast_answer_is_read_from_the_oldest_event_there_is() {
    let mut gateway = Gateway::start().await;
    let (client, _events) = gateway.client();
    let mut socket = gateway.connected().await;
    let opened = open(&client, "chat");
    let resume = socket.request("session.resume").await;
    socket.answer(&resume, with(snapshot("chat", 1000), "running", json!(true))).await;
    let since = socket.request("session.events.since").await;
    assert_eq!(since["params"]["last_seen"], 500);
    // 30 events later the server has forgotten everything up to 518.
    socket.answer(&since, cut_log(1030)).await;
    let since = socket.request("session.events.since").await;
    let last_seen = since["params"]["last_seen"].as_u64().unwrap();
    assert!((519..600).contains(&last_seen), "{last_seen}");
    let events = (last_seen + 1..=1040).map(|seq| event("chat", seq)).collect();
    socket.answer(&since, log(events, 1040)).await;
    let opened = done(opened).await.unwrap();
    assert_eq!((opened.last_seq, opened.replay[0]["seq"].as_u64()), (1040, Some(last_seen + 1)));
}

#[tokio::test]
async fn a_log_that_started_over_needs_a_new_snapshot() {
    let mut gateway = Gateway::start().await;
    let (client, _events) = gateway.client();
    let mut socket = gateway.connected().await;
    let opened = open(&client, "chat");
    let resume = socket.request("session.resume").await;
    socket.answer(&resume, with(snapshot("chat", 5), "running", json!(true))).await;
    let since = socket.request("session.events.since").await;
    socket.answer(&since, with(cut_log(2), "replay_epoch", json!("b"))).await;
    let resume = socket.request("session.resume").await;
    socket.answer(&resume, with(snapshot("chat", 2), "replay_epoch", json!("b"))).await;
    assert_eq!(done(opened).await.unwrap().last_seq, 2);
}

#[tokio::test]
async fn events_of_a_log_that_ended_do_not_ask_for_ever() {
    let mut gateway = Gateway::start().await;
    let (_client, mut events, mut socket) = chat_open(&mut gateway).await;
    // A gap, and then the server starts a new log.
    socket.event(event("chat", 9)).await;
    let resume = socket.request("session.resume").await;
    socket.answer(&resume, with(snapshot("chat", 2), "replay_epoch", json!("b"))).await;
    assert_eq!(events.chat().await, "chat resync");
    socket.silent().await;
}

#[tokio::test]
async fn an_event_with_the_number_zero_is_no_accident() {
    let mut gateway = Gateway::start().await;
    let (_client, mut events, socket) = chat_open(&mut gateway).await;
    drop(socket);
    let mut socket = gateway.connected().await;
    let resume = socket.request("session.resume").await;
    socket.event(event("chat", 0)).await;
    socket.event(event("chat", 6)).await;
    socket.answer(&resume, snapshot("chat", 5)).await;
    assert_eq!(events.chat().await, "chat 6");
}

// ---- a chat that goes on under a new id ----

#[tokio::test]
async fn what_waits_for_a_chat_follows_it_to_its_new_id() {
    let mut gateway = Gateway::start().await;
    let (client, mut events, mut socket) = chat_open(&mut gateway).await;
    socket.ask("chat", "srq-1").await;
    assert_eq!(events.chat().await, "chat ?srq-1");
    let sent = say_yes(&client, "srq-1");
    assert_eq!(socket.next().await["id"], "srq-1");
    drop(socket);

    let mut socket = gateway.connected().await;
    let resume = socket.request("session.resume").await;
    let tip = open(&client, "tip");
    socket.request("session.resume").await;
    let usage = {
        let client = client.clone();
        tokio::spawn(async move { client.call("session.usage", json!({"session_id": "chat"})).await })
    };
    socket.event(event("tip", 43)).await;
    socket.event(event("chat", 42)).await;
    socket.ask("chat", "srq-2").await;
    settle().await;
    socket.answer(&resume, snapshot("tip", 41)).await;

    assert_eq!(done(tip).await.unwrap().key, key("tip"));
    done(sent).await.unwrap();
    assert_eq!(events.chat().await, "tip ?srq-2");
    assert_eq!(events.chat().await, "tip 42");
    assert_eq!(events.chat().await, "tip 43");
    let call = socket.request("session.usage").await;
    assert_eq!(call["params"]["session_id"], "tip");
    socket.answer(&call, json!({})).await;
    done(usage).await.unwrap();
}

#[tokio::test]
async fn a_chat_that_was_closed_too_early_is_left_under_its_new_id() {
    let mut gateway = Gateway::start().await;
    let (client, _events) = gateway.client();
    let mut socket = gateway.connected().await;
    let opened = open(&client, "chat");
    let resume = socket.request("session.resume").await;
    client.close(&key("chat"));
    settle().await;
    socket.answer(&resume, snapshot("tip", 5)).await;
    let detach = socket.request("session.detach").await;
    let expected = json!({"session_id": "tip", "subscription_id": "sub-tip", "profile": "work"});
    assert_eq!(detach["params"], expected);
    assert!(done(opened).await.is_err());

    // The same connection has one subscription for each chat, so an open one must not be ended.
    let tip = open(&client, "tip");
    let resume = socket.request("session.resume").await;
    socket.answer(&resume, snapshot("tip", 5)).await;
    done(tip).await.unwrap();
    let _again = open(&client, "chat");
    let resume = socket.request("session.resume").await;
    client.close(&key("chat"));
    settle().await;
    socket.answer(&resume, snapshot("tip", 5)).await;
    socket.silent().await;
}

// ---- callers that give up ----

#[tokio::test]
async fn a_chat_nobody_waits_for_is_left_again() {
    let mut gateway = Gateway::start().await;
    let (client, mut events) = gateway.client();
    let mut socket = gateway.connected().await;
    // Before the snapshot.
    let opened = open(&client, "chat");
    let resume = socket.request("session.resume").await;
    give_up(opened).await;
    socket.answer(&resume, snapshot("chat", 5)).await;
    let detach = socket.request("session.detach").await;
    let expected = json!({"session_id": "chat", "subscription_id": "sub-chat", "profile": "work"});
    assert_eq!(detach["params"], expected);

    // While the log is read.
    let opened = open(&client, "chat");
    let resume = socket.request("session.resume").await;
    socket.answer(&resume, with(snapshot("chat", 5), "running", json!(true))).await;
    let since = socket.request("session.events.since").await;
    give_up(opened).await;
    socket.answer(&since, log(vec![event("chat", 5)], 5)).await;
    assert_eq!(socket.request("session.detach").await["params"], expected);
    socket.event(event("chat", 6)).await;
    events.silent().await;
}

#[tokio::test]
async fn a_failed_open_leaves_nothing_behind() {
    let mut gateway = Gateway::start().await;
    let (client, mut events) = gateway.client();
    let mut socket = gateway.connected().await;
    let opened = open(&client, "chat");
    let resume = socket.request("session.resume").await;
    socket.answer(&resume, with(snapshot("chat", 5), "running", json!(true))).await;
    let since = socket.request("session.events.since").await;
    socket.refuse(&since, "storage_unavailable").await;
    assert_eq!(reason(done(opened).await), "storage_unavailable");
    socket.request("session.detach").await;
    events.silent().await;
}

#[tokio::test]
async fn a_chat_that_was_opened_too_slowly_is_left_again() {
    let mut gateway = Gateway::start().await;
    let (client, _events) = gateway.client();
    let mut socket = gateway.connected().await;
    let opened = open(&client, "chat");
    let resume = socket.request("session.resume").await;
    pass(Duration::from_secs(31)).await;
    assert_eq!(reason(done(opened).await), "timeout");
    // It was quiet for a long time, so the client asks whether anybody is there.
    let ping = socket.request("gateway.ping").await;
    socket.answer(&ping, json!({})).await;
    socket.answer(&resume, snapshot("chat", 5)).await;
    let detach = socket.request("session.detach").await;
    assert_eq!(detach["params"]["subscription_id"], "sub-chat");
}

#[tokio::test]
async fn a_failed_reload_is_made_up_for() {
    let mut gateway = Gateway::start().await;
    let (client, mut events, mut socket) = chat_open(&mut gateway).await;
    let reload = open(&client, "chat");
    let resume = socket.request("session.resume").await;
    socket.event(event("chat", 6)).await;
    socket.refuse(&resume, "internal_error").await;
    assert_eq!(reason(done(reload).await), "internal_error");
    let resume = socket.request("session.resume").await;
    socket.answer(&resume, snapshot("chat", 6)).await;
    // The view shows what it could read without the chat. The event may be in there.
    assert_eq!(events.chat().await, "chat resync");
    events.silent().await;
}

#[tokio::test]
async fn an_open_chat_goes_on_when_a_reload_is_given_up() {
    let mut gateway = Gateway::start().await;
    let (client, mut events, mut socket) = chat_open(&mut gateway).await;
    // Before the snapshot.
    let reload = open(&client, "chat");
    let resume = socket.request("session.resume").await;
    give_up(reload).await;
    socket.answer(&resume, snapshot("chat", 6)).await;
    let since = socket.request("session.events.since").await;
    assert_eq!(since["params"]["last_seen"], 5);
    socket.answer(&since, log(vec![event("chat", 6)], 6)).await;
    assert_eq!(events.chat().await, "chat 6");

    // While the log is read.
    let reload = open(&client, "chat");
    let resume = socket.request("session.resume").await;
    socket.answer(&resume, with(snapshot("chat", 7), "running", json!(true))).await;
    let since = socket.request("session.events.since").await;
    give_up(reload).await;
    socket.event(event("chat", 8)).await;
    socket.answer(&since, log(vec![event("chat", 7)], 7)).await;
    let resume = socket.request("session.resume").await;
    socket.answer(&resume, with(snapshot("chat", 8), "running", json!(true))).await;
    let since = socket.request("session.events.since").await;
    assert_eq!(since["params"]["last_seen"], 6);
    socket.answer(&since, log(vec![event("chat", 7), event("chat", 8)], 8)).await;
    assert_eq!(events.chat().await, "chat 7");
    assert_eq!(events.chat().await, "chat 8");
    events.silent().await;
}

#[tokio::test]
async fn an_open_chat_is_not_disturbed_under_an_old_id() {
    let mut gateway = Gateway::start().await;
    let (client, mut events, mut socket) = chat_open(&mut gateway).await;
    let running = |seq| with(snapshot("chat", seq), "running", json!(true));
    // Before the snapshot.
    let old = open(&client, "old");
    let resume = socket.request("session.resume").await;
    give_up(old).await;
    socket.answer(&resume, running(5)).await;
    socket.silent().await;
    socket.event(event("chat", 6)).await;
    assert_eq!(events.chat().await, "chat 6");

    // While the log is read. The view of the chat has missed what is in there.
    let old = open(&client, "old");
    let resume = socket.request("session.resume").await;
    socket.answer(&resume, running(6)).await;
    let since = socket.request("session.events.since").await;
    give_up(old).await;
    socket.event(event("chat", 7)).await;
    socket.answer(&since, log(vec![event("chat", 7)], 7)).await;
    assert_eq!(events.chat().await, "chat resync");
    events.silent().await;
}

#[tokio::test]
async fn a_message_still_goes_out_when_the_open_before_it_is_given_up() {
    let mut gateway = Gateway::start().await;
    let (client, mut events) = gateway.client();
    let mut socket = gateway.connected().await;
    let opened = open(&client, "chat");
    let resume = socket.request("session.resume").await;
    let call = {
        let client = client.clone();
        tokio::spawn(async move { client.call("prompt.submit", json!({"session_id": "chat"})).await })
    };
    give_up(opened).await;
    socket.answer(&resume, snapshot("chat", 5)).await;
    let submit = socket.request("prompt.submit").await;
    socket.answer(&submit, json!({})).await;
    done(call).await.unwrap();
    socket.event(event("chat", 6)).await;
    assert_eq!(events.chat().await, "chat 6");
}

#[tokio::test]
async fn a_new_chat_nobody_waits_for_is_left_again() {
    let mut gateway = Gateway::start().await;
    let (client, mut events) = gateway.client();
    let mut socket = gateway.connected().await;
    let new = NewSession::new("work");
    let created = create(&client, &new);
    let first = socket.request("session.create").await;
    give_up(created).await;
    // The second try gets the same chat, and with it the same subscription.
    let created = create(&client, &new);
    let second = socket.request("session.create").await;
    assert_eq!(first["params"], second["params"]);
    socket.answer(&first, snapshot("chat", 0)).await;
    socket.silent().await;
    give_up(created).await;
    socket.answer(&second, snapshot("chat", 0)).await;
    let detach = socket.request("session.detach").await;
    let expected = json!({"session_id": "chat", "subscription_id": "sub-chat", "profile": "work"});
    assert_eq!(detach["params"], expected);
    socket.event(event("chat", 1)).await;
    events.silent().await;
}

#[tokio::test]
async fn a_repeated_create_does_not_reset_the_chat() {
    let mut gateway = Gateway::start().await;
    let (client, mut events) = gateway.client();
    let mut socket = gateway.connected().await;
    let new = NewSession::new("work");
    let (first, second) = (create(&client, &new), create(&client, &new));
    let requests = [socket.request("session.create").await, socket.request("session.create").await];
    socket.answer(&requests[0], snapshot("chat", 0)).await;
    socket.event(event("chat", 1)).await;
    socket.event(event("chat", 2)).await;
    socket.answer(&requests[1], snapshot("chat", 0)).await;
    socket.event(event("chat", 3)).await;
    assert_eq!(done(first).await.unwrap().key, key("chat"));
    assert_eq!(done(second).await.unwrap().key, key("chat"));
    for seq in 1..=3 {
        assert_eq!(events.chat().await, format!("chat {seq}"));
    }
    socket.silent().await;
}

// ---- connecting again ----

#[tokio::test]
async fn coming_back_to_the_window_does_not_hurry_a_starting_gateway() {
    let mut gateway = Gateway::start().await;
    let (client, mut events) = gateway.client();
    gateway.dialled().await.close(4513, "gateway_unavailable: gateway_starting:deadline").await;
    events.until(|state| matches!(state, ConnState::Offline { .. })).await;
    client.nudge();
    client.nudge();
    gateway.left_alone().await;
    // The user can.
    client.reconnect_now();
    gateway.connected().await;
    events.until(|state| matches!(state, ConnState::Online { .. })).await;
}

#[tokio::test]
async fn coming_back_to_the_window_does_not_dial_for_a_user_who_is_signed_out() {
    let mut gateway = Gateway::start().await;
    let (client, mut events) = gateway.client();
    gateway.dialled().await.close(4401, "Signed out").await;
    events.until(|state| *state == ConnState::SignInRequired).await;
    client.nudge();
    gateway.left_alone().await;
    client.reconnect_now();
    gateway.dialled().await;
}

#[tokio::test]
async fn coming_back_to_the_window_ends_an_ordinary_wait() {
    let mut gateway = Gateway::start().await;
    let (client, mut events) = gateway.client();
    loop {
        drop(gateway.dialled().await);
        let until = loop {
            if let ConnState::Offline { retry_at, .. } = events.state().await {
                break retry_at.unwrap();
            }
        };
        // The waits are random. This one is long enough to be cut short.
        if until > Instant::now() + Duration::from_millis(500) {
            break;
        }
    }
    let nudged = Instant::now();
    client.nudge();
    let mut socket = gateway.connected().await;
    assert!(nudged.elapsed() < Duration::from_millis(500));

    // A live connection has to prove itself.
    events.until(|state| matches!(state, ConnState::Online { .. })).await;
    client.nudge();
    socket.request("gateway.ping").await;
}

#[tokio::test]
async fn the_end_of_the_login_is_reported_once() {
    let gateway = Gateway::with_rest(|_, _| (401, json!({"detail": "Unauthorized"}))).await;
    let (client, mut events) = gateway.client();
    let (first, second) = tokio::join!(client.get("/api/profiles"), client.get("/api/profiles"));
    assert_eq!((reason(first), reason(second)), ("sign_in_required".into(), "sign_in_required".into()));
    settle().await;
    let mut ends = 0;
    while let Some(state) = events.waiting_state() {
        ends += usize::from(state == ConnState::SignInRequired);
    }
    assert_eq!(ends, 1);
}

// ---- a server that does not simply answer ----

#[tokio::test]
async fn an_edit_is_repeated_while_the_gateway_is_away() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let gateway = Gateway::with_rest({
        let seen = seen.clone();
        move |request, body| {
            if request.contains("/api/auth/") {
                return (404, Value::Null);
            }
            let edits = request.starts_with("PATCH ");
            let mut seen = seen.lock();
            seen.push((edits, body["request_id"].clone()));
            match seen.iter().filter(|(patch, _)| *patch == edits).count() {
                1 => (503, json!({"detail": "owner_unreachable"})),
                _ if edits => (200, json!({"ok": true})),
                _ => (200, json!({"exists": true, "runtime_revision": 1, "runtime_generation": 1})),
            }
        }
    })
    .await;
    // Only the edit asks: the live socket is not answered.
    let (client, _events) = gateway.client();
    client.set_unread(&key("chat"), true).await.unwrap();
    let edits: Vec<_> = seen.lock().iter().filter(|(edits, _)| *edits).map(|(_, id)| id.clone()).collect();
    assert_eq!(edits.len(), 2);
    assert!(edits[0].is_string() && edits[0] == edits[1], "{edits:?}");
}

#[tokio::test]
async fn only_a_chat_that_is_gone_counts_as_deleted() {
    let gateway = Gateway::with_rest(|request, _| match request {
        _ if request.contains("/api/auth/") => (404, Value::Null),
        _ if request.starts_with("DELETE ") && request.contains("/tip") => {
            (200, json!({"deleted_ids": ["first", "tip"]}))
        }
        _ if request.starts_with("DELETE ") => (404, json!({"detail": "not_found"})),
        _ => (200, json!({"exists": !request.contains("gone"), "runtime_revision": 1, "runtime_generation": 1})),
    })
    .await;
    let (client, _events) = gateway.client();
    assert_eq!(client.delete(&key("tip")).await.unwrap(), [key("tip"), key("first")], "with its older parts");
    assert_eq!(client.delete(&key("gone")).await.unwrap(), [key("gone")]);
    assert_eq!(reason(client.delete(&key("cannot-load")).await), "not_found");
}

#[tokio::test]
async fn a_message_is_repeated_while_the_gateway_restarts() {
    let mut gateway = Gateway::start().await;
    let (client, _events, mut socket) = chat_open(&mut gateway).await;
    let sent = tokio::spawn(async move { client.submit(&key("chat"), Submit::new("hello")).await });
    let first = socket.request("prompt.submit").await;
    socket.refuse(&first, "runtime_draining").await;
    let second = socket.request("prompt.submit").await;
    assert_eq!(first["params"], second["params"]);
    socket.answer(&second, json!({"admission_id": "a-1", "status": "queued"})).await;
    assert_eq!(done(sent).await.unwrap().admission_id, "a-1");
}

#[tokio::test]
async fn a_change_of_a_waiting_message_is_repeated_after_a_reconnect() {
    let mut gateway = Gateway::start().await;
    let (client, mut events, mut socket) = chat_open(&mut gateway).await;
    let sent = tokio::spawn(async move { client.replace_queued(&key("chat"), "a-1", "s-2", "better words").await });
    let first = socket.request("prompt.replace_queued").await;
    cut(socket, &mut events).await;

    let mut socket = gateway.connected().await;
    let resume = socket.request("session.resume").await;
    socket.answer(&resume, snapshot("chat", 5)).await;
    let second = socket.request("prompt.replace_queued").await;
    assert_eq!(first["params"], second["params"], "the server knows it by its submission id");
    socket.answer(&second, json!({"admission_id": "a-2", "status": "queued"})).await;
    assert_eq!(done(sent).await.unwrap().admission_id, "a-2");
}

#[tokio::test]
async fn a_pasted_picture_is_read_from_a_server_that_locks_its_files() {
    let gateway = Gateway::with_rest(|request, _| match request {
        "GET /api/fs/read-data-url?path=%2Fcache%2Fa%2Epng&profile=work" => {
            (200, json!({"dataUrl": "data:image/png;base64,AQID"}))
        }
        _ if request.contains("etc") => (403, json!({"detail": "Path is outside the managed read boundary"})),
        _ if request.starts_with("GET /api/fs/download?path=%2Fcache") => (403, json!({"detail": "Path is outside"})),
        _ => (404, json!({"detail": "File not found"})),
    })
    .await;
    let (client, _events) = gateway.client();
    assert_eq!(client.file("work", "/cache/a.png").await.unwrap(), [1, 2, 3]);
    assert_eq!(reason(client.file("work", "/etc/passwd").await), "http_403");
    assert_eq!(reason(client.file("work", "/tmp/gone.png").await), "http_404");
}

/// An empty folder that is deleted again.
struct Folder(std::path::PathBuf);

impl Folder {
    fn new() -> Folder {
        let path = std::env::temp_dir().join(format!("hermes-client-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&path).unwrap();
        Folder(path)
    }

    /// The names in it and what the files hold.
    fn files(&self) -> Vec<(String, String)> {
        let entries = std::fs::read_dir(&self.0).unwrap().map(|entry| entry.unwrap());
        let read = |entry: std::fs::DirEntry| {
            (entry.file_name().into_string().unwrap(), std::fs::read_to_string(entry.path()).unwrap())
        };
        entries.map(read).collect()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn file(name: &str, text: &str) -> (String, String) {
    (name.into(), text.into())
}

#[tokio::test]
async fn a_download_replaces_a_file_only_when_it_is_whole() {
    let gateway = Gateway::with_rest(|request, _| match request {
        "GET /api/fs/download?path=%2Fa%20%EA%B0%80%2Epdf&profile=work" => (200, json!("whole")),
        "GET /api/fs/download?path=%2Fcut&profile=work" => (200, json!({"part": "half"})),
        "GET /api/fs/download?path=%2Flocked&profile=work" => (403, json!({"detail": "Path is outside"})),
        "GET /api/fs/read-data-url?path=%2Flocked&profile=work" => {
            (200, json!({"dataUrl": "data:image/png;base64,YWJj"}))
        }
        _ => (404, json!({"detail": "File not found"})),
    })
    .await;
    let (client, _events) = gateway.client();
    let folder = Folder::new();
    let target = folder.0.join("차트 1.pdf");
    std::fs::write(&target, "old").unwrap();

    assert_eq!(reason(client.download("work", None, "/gone", &target).await), "http_404");
    assert_eq!(folder.files(), [file("차트 1.pdf", "old")]);
    assert_eq!(reason(client.download("work", None, "/cut", &target).await), "unreachable");
    assert_eq!(folder.files(), [file("차트 1.pdf", "old")], "nothing of the half file is left");

    client.download("work", None, "/a 가.pdf", &target).await.unwrap();
    assert_eq!(folder.files(), [file("차트 1.pdf", "\"whole\"")]);
    client.download("work", None, "/locked", &target).await.unwrap();
    assert_eq!(folder.files(), [file("차트 1.pdf", "abc")]);

    let nowhere = folder.0.join("no folder").join("a.pdf");
    assert_eq!(reason(client.download("work", None, "/a 가.pdf", &nowhere).await), "disk");
}

#[tokio::test]
async fn only_an_answer_with_the_whole_file_counts() {
    let gateway = Gateway::with_rest(|request, _| match request {
        _ if request.contains("%2Fnothing") => (204, Value::Null),
        _ => (206, json!("a part")),
    })
    .await;
    let (client, _events) = gateway.client();
    let folder = Folder::new();
    let target = folder.0.join("a.pdf");
    std::fs::write(&target, "old").unwrap();
    for path in ["/nothing", "/part"] {
        assert_eq!(reason(client.download("work", None, path, &target).await), "protocol");
        assert_eq!(folder.files(), [file("a.pdf", "old")]);
        assert_eq!(reason(client.picture("work", None, path).await), "protocol");
    }
}

#[tokio::test]
async fn a_file_of_an_answer_is_read_where_its_chat_runs() {
    let gateway = Gateway::with_rest(|request, _| match request {
        "GET /api/fs/download?path=%2Fworkspace%2Fa%2Epng&profile=work&session_id=s%201" => (200, json!("own")),
        "GET /api/fs/download?path=%2Fworkspace%2Fa%2Epng&profile=work" => (200, json!("shared")),
        "GET /api/fs/download?path=%2Flocked&profile=work&session_id=s%201" => (403, json!({"detail": "locked"})),
        "GET /api/fs/read-data-url?path=%2Flocked&profile=work&session_id=s%201" => {
            (200, json!({"dataUrl": "data:image/png;base64,YWJj"}))
        }
        _ => (404, json!({"detail": "File not found"})),
    })
    .await;
    let (client, _events) = gateway.client();
    let folder = Folder::new();
    let target = folder.0.join("a.png");
    for (session, path, text) in [
        (Some("s 1"), "/workspace/a.png", "\"own\""),
        (None, "/workspace/a.png", "\"shared\""),
        (Some("s 1"), "/locked", "abc"),
    ] {
        client.download("work", session, path, &target).await.unwrap();
        assert_eq!(folder.files(), [file("a.png", text)]);
        assert_eq!(client.picture("work", session, path).await.unwrap().unwrap(), text.as_bytes());
    }
}

#[tokio::test]
async fn a_picture_that_is_too_large_is_not_read() {
    let gateway = Gateway::with_rest(|request, _| match request {
        _ if request.contains("%2Fknown") => (200, json!({"part": "x", "length": 2_000_000_000u64, "hangs": true})),
        _ => (200, json!({"endless": true})),
    })
    .await;
    let (client, _events) = gateway.client();
    for path in ["/known.png", "/endless.png"] {
        let read = tokio::time::timeout(Duration::from_secs(30), client.picture("work", None, path));
        assert_eq!(read.await.expect("it stops by itself").unwrap(), None);
    }
}

#[tokio::test]
async fn a_download_that_stands_still_ends() {
    let gateway = Gateway::with_rest(|_, _| (200, json!({"part": "half", "hangs": true}))).await;
    let (client, _events) = gateway.client();
    let folder = Folder::new();
    let target = folder.0.join("a.pdf");
    let load = tokio::spawn({
        let (client, target) = (client.clone(), target.clone());
        async move { client.download("work", None, "/a.pdf", &target).await }
    });
    pass(Duration::from_secs(50)).await;
    assert!(!load.is_finished());
    assert_eq!(folder.files().len(), 1, "it grows under another name");
    assert!(!target.exists());
    pass(Duration::from_secs(20)).await;
    assert_eq!(reason(done(load).await), "timeout");
    assert_eq!(folder.files(), []);

    // So does a refusal.
    let refusing = Gateway::with_rest(|_, _| (500, json!({"part": "{", "hangs": true}))).await;
    let (refused, _events) = refusing.client();
    let load = tokio::spawn({
        let target = target.clone();
        async move { refused.download("work", None, "/a.pdf", &target).await }
    });
    pass(Duration::from_secs(70)).await;
    assert_eq!(reason(done(load).await), "timeout");

    let load = tokio::spawn(async move { client.download("work", None, "/a.pdf", &target).await });
    settle().await;
    give_up(load).await;
    assert_eq!(folder.files(), []);
}

#[tokio::test]
async fn a_plugin_only_gets_stored_chats_and_totals_of_its_agent() {
    let gateway = Gateway::with_rest(|request, _| {
        let mut body = json!({"sessions": [{"profile": "work", "id": "a"}], "total": 2, "profile_totals":{"work":2}});
        if request.ends_with("profile=mixed") {
            body["sessions"] = json!([{"profile":"mixed"}, {"profile":"home"}]);
            body["profile_totals"] = json!({"mixed":2});
        } else if request.ends_with("profile=unknown") {
            body["sessions"] = json!([{"id":"b"}]);
            body["profile_totals"] = json!({"unknown":2});
        } else if request.ends_with("profile=home") {
            body["sessions"] = json!([]);
        } else if !request.ends_with("profile=work") {
            body = json!({"sessions":[], "total":0, "profile_totals":{}});
        }
        (200, body)
    })
    .await;
    let (client, _events) = gateway.client();
    for profile in ["all", "", " ", "mixed", "unknown", "home"] {
        assert!(client.plugin_sessions(profile, 5).await.is_err(), "{profile}");
    }
    let own = client.plugin_sessions("work", 5).await.unwrap();
    assert_eq!(own["sessions"][0]["id"], "a");
    assert_eq!(own["total"], 2);
}

#[tokio::test]
async fn plugin_writes_are_sent_once_and_responses_are_limited() {
    use hermes_client::screen::Rest;
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    let count = Arc::new(AtomicUsize::new(0));
    let calls = count.clone();
    let gateway = Gateway::with_rest(move |request, body| match request {
        "POST /api/plugins/demo/check?q=1&profile=test" => {
            calls.fetch_add(1, Ordering::SeqCst);
            assert_eq!(body["key"], 2);
            (401, json!({}))
        }
        "GET /api/plugins/demo/large?profile=test" => (200, json!({"text":"x".repeat(300000)})),
        "GET /api/plugins/demo/read?profile=test" => (200, json!({"input_tokens":42,"data":[{"token":3}]})),
        _ => (404, json!({})),
    })
    .await;
    let (client, _events) = gateway.client();
    let post = Rest::parse(json!({"method":"POST","body":{"key":2}})).unwrap();
    assert!(client.plugin_rest("demo", "test", "/check?q=1", post).await.is_err());
    assert_eq!(count.load(Ordering::SeqCst), 1);
    let get = || Rest::parse(json!({})).unwrap();
    assert!(client.plugin_rest("demo", "test", "large", get()).await.is_err());
    assert_eq!(
        client.plugin_rest("demo", "test", "read", get()).await.unwrap(),
        json!({"input_tokens":42,"data":[{"token":3}]})
    );
}
