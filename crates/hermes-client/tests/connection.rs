//! Races between the live socket, the event log and the UI, against a scripted gateway.
mod gateway;

use gateway::{Events, Gateway, Socket, done, event, snapshot};
use hermes_client::api::Opened;
use hermes_client::model::SessionKey;
use hermes_client::{Client, Result};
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
