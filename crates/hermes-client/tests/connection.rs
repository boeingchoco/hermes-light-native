//! Races between the live socket, the event log and the UI, against a scripted gateway.
mod gateway;

use gateway::{Events, Gateway, Socket, cancel, done, event, log, question, snapshot};
use hermes_client::api::Opened;
use hermes_client::model::SessionKey;
use hermes_client::{Client, Result};
use serde_json::{Value, json};
use tokio::task::JoinHandle;

fn key(id: &str) -> SessionKey {
    SessionKey { profile: "work".into(), id: id.into() }
}

fn open(client: &Client, id: &str) -> JoinHandle<Result<Opened>> {
    let (client, key) = (client.clone(), key(id));
    tokio::spawn(async move { client.open(&key).await })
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
