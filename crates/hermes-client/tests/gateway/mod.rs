//! A gateway that only does what the test tells it. The test reads each request of the client and writes
//! each frame, so a race happens in every run and in the wanted order.
#![allow(dead_code)]

use futures::channel::mpsc::UnboundedReceiver;
use futures::{SinkExt as _, StreamExt as _};
use hermes_client::{Client, ClientEvent, ConnState, Credential, Endpoint};
use serde_json::{Value, json};
use std::fmt::Debug;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::runtime::Handle;
use tokio::sync::mpsc;
use tokio::time::timeout;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::protocol::CloseFrame;

/// Answers a REST request, given as `GET /path?query` and its body, with a status and a JSON body.
type Rest = Arc<dyn Fn(&str, Value) -> (u16, Value) + Send + Sync>;

pub struct Gateway {
    endpoint: Endpoint,
    sockets: mpsc::UnboundedReceiver<WebSocketStream<TcpStream>>,
}

impl Gateway {
    pub async fn start() -> Gateway {
        Gateway::with_rest(|_, _| (404, Value::Null)).await
    }

    pub async fn with_rest(rest: impl Fn(&str, Value) -> (u16, Value) + Send + Sync + 'static) -> Gateway {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = Endpoint::parse(&listener.local_addr().unwrap().to_string()).unwrap();
        let (dialled, sockets) = mpsc::unbounded_channel();
        let rest: Rest = Arc::new(rest);
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let (dialled, rest) = (dialled.clone(), rest.clone());
                tokio::spawn(async move {
                    let mut head = [0; 10];
                    while stream.peek(&mut head).await.unwrap() < head.len() {}
                    if head.starts_with(b"GET /api/w") {
                        let _ = dialled.send(tokio_tungstenite::accept_async(stream).await.unwrap());
                    } else {
                        serve(stream, rest).await;
                    }
                });
            }
        });
        Gateway { endpoint, sockets }
    }

    pub fn client(&self) -> (Client, Events) {
        let credential = Credential::Token("secret".into());
        let (client, events) = Client::connect(Handle::current(), self.endpoint.clone(), credential, |_| {});
        (client, Events(events))
    }

    /// The next connection of the client, before the first frame.
    pub async fn dialled(&mut self) -> Socket {
        Socket(soon("a dial", self.sockets.recv()).await.unwrap())
    }

    /// The next connection up to the `client.hello`.
    pub async fn greeted(&mut self) -> (Socket, Value) {
        let mut socket = self.dialled().await;
        let ready = json!({"session_authority": true, "resumed_handshake": true, "heartbeat": true});
        let event = json!({"type": "gateway.ready", "payload": ready});
        socket.send(json!({"jsonrpc": "2.0", "method": "event", "params": event})).await;
        let hello = socket.request("client.hello").await;
        (socket, hello)
    }

    /// The next connection with its handshake done and nothing replayed in it.
    pub async fn connected(&mut self) -> Socket {
        let (mut socket, hello) = self.greeted().await;
        socket.answer(&hello, json!({"per_session_replay": []})).await;
        socket
    }

    /// The client does not dial. Only for things that would happen at once.
    pub async fn left_alone(&mut self) {
        assert!(timeout(QUIET, self.sockets.recv()).await.is_err(), "the client dialled");
    }
}

async fn serve(stream: TcpStream, rest: Rest) {
    let mut stream = BufReader::new(stream);
    let (mut target, mut length) = (String::new(), 0);
    loop {
        let mut line = String::new();
        if stream.read_line(&mut line).await.unwrap() <= 2 {
            break;
        }
        if target.is_empty() {
            target = line.rsplit_once(' ').unwrap().0.to_owned();
        } else if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
            length = value.trim().parse().unwrap();
        }
    }
    let mut body = vec![0; length];
    stream.read_exact(&mut body).await.unwrap();
    let (status, body) = match (rest(&target, serde_json::from_slice(&body).unwrap_or_default()), target.as_str()) {
        // Before it dials, the client asks for a ticket. A gateway without a sign-in has none, but takes the token.
        ((404, _), "POST /api/auth/ws-ticket") => (401, Value::Null),
        ((404, _), "GET /api/auth/me") => (200, json!({})),
        (answer, _) => answer,
    };
    // The beginning of a file. The rest does not come: the connection ends, or it `hangs`.
    if let Some(part) = body["part"].as_str() {
        let length = body["length"].as_u64().unwrap_or(part.len() as u64 + 10);
        let answer = format!("HTTP/1.1 {status} X\r\nContent-Length: {length}\r\n\r\n{part}");
        let _ = stream.write_all(answer.as_bytes()).await;
        if body["hangs"] == true {
            std::future::pending::<()>().await;
        }
        return;
    }
    // A file of unknown size, for as long as the client reads.
    if body["endless"] == true {
        let _ = stream.write_all(format!("HTTP/1.1 {status} X\r\nConnection: close\r\n\r\n").as_bytes()).await;
        while stream.write_all(&[7; 1 << 16]).await.is_ok() {}
        return;
    }
    let body = body.to_string();
    let answer = format!("HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
    let _ = stream.write_all(answer.as_bytes()).await;
}

const QUIET: Duration = Duration::from_millis(300);

async fn soon<F: Future>(what: &str, wait: F) -> F::Output {
    timeout(Duration::from_secs(5), wait).await.unwrap_or_else(|_| panic!("{what} did not come"))
}

/// The server's end of the live socket. Dropping it cuts the connection.
pub struct Socket(WebSocketStream<TcpStream>);

impl Socket {
    pub async fn send(&mut self, frame: Value) {
        self.0.send(Message::text(frame.to_string())).await.unwrap();
    }

    pub async fn close(mut self, code: u16, reason: &'static str) {
        let _ = self.0.close(Some(CloseFrame { code: code.into(), reason: reason.into() })).await;
    }

    /// The next frame of the client.
    pub async fn next(&mut self) -> Value {
        soon("a frame", self.read()).await
    }

    async fn read(&mut self) -> Value {
        loop {
            if let Message::Text(text) = self.0.next().await.unwrap().unwrap() {
                return serde_json::from_str(&text).unwrap();
            }
        }
    }

    /// The next frame, which has to be this request.
    #[track_caller]
    pub fn request(&mut self, method: &str) -> impl Future<Output = Value> {
        let at = std::panic::Location::caller();
        async move {
            let frame = self.next().await;
            assert_eq!(frame["method"], method, "{at}: {frame}");
            frame
        }
    }

    /// The client has nothing to say.
    pub async fn silent(&mut self) {
        if let Ok(frame) = timeout(QUIET, self.read()).await {
            panic!("unexpected: {frame}");
        }
    }

    pub async fn answer(&mut self, request: &Value, result: Value) {
        self.send(json!({"jsonrpc": "2.0", "id": request["id"], "result": result})).await;
    }

    pub async fn refuse(&mut self, request: &Value, reason: &str) {
        let error = json!({"code": 4001, "message": reason, "data": {"reason": reason}});
        self.send(json!({"jsonrpc": "2.0", "id": request["id"], "error": error})).await;
    }

    /// An event of a chat goes out.
    pub async fn event(&mut self, event: Value) {
        self.send(json!({"jsonrpc": "2.0", "method": "event", "params": event})).await;
    }

    /// The agent asks something.
    pub async fn ask(&mut self, chat: &str, id: &str) {
        let mut frame = question(chat, id);
        frame["jsonrpc"] = "2.0".into();
        self.send(frame).await;
    }
}

/// Event number `seq` of a chat, in the epoch `a` and its first turn.
pub fn event(chat: &str, seq: u64) -> Value {
    json!({"type": "message.delta", "session_id": chat, "replay_epoch": "a", "seq": seq, "execution_generation": 1,
        "payload": {"text": "."}})
}

/// The end of a question of the agent.
pub fn cancel(chat: &str, seq: u64, id: &str) -> Value {
    let mut event = event(chat, seq);
    event["type"] = "request.cancel".into();
    event["payload"] = json!({"id": id, "method": "clarify", "reason": "resolved"});
    event
}

pub fn question(chat: &str, id: &str) -> Value {
    json!({"id": id, "method": "clarify", "params": {"session_id": chat, "question": "?"}})
}

/// The answer to `session.resume` and `session.create`: an idle chat after event `seq` in the epoch `a`.
pub fn snapshot(chat: &str, seq: u64) -> Value {
    json!({"session_id": chat, "subscription_id": format!("sub-{chat}"), "replay_epoch": "a", "last_sequence": seq,
        "execution_generation": 1, "running": false, "open_requests": []})
}

/// The answer to `session.events.since`.
pub fn log(events: Vec<Value>, latest: u64) -> Value {
    json!({"events": events, "latest_seq": latest, "replay_epoch": "a", "snapshot_required": false,
        "open_requests": []})
}

/// The same answer when the server no longer has everything that was asked for.
pub fn cut_log(latest: u64) -> Value {
    json!({"events": [], "latest_seq": latest, "replay_epoch": "a", "snapshot_required": true, "open_requests": []})
}

/// What the client reports.
pub struct Events(UnboundedReceiver<ClientEvent>);

impl Events {
    pub async fn next(&mut self) -> ClientEvent {
        soon("an event", self.0.next()).await.unwrap()
    }

    pub async fn state(&mut self) -> ConnState {
        loop {
            if let ClientEvent::State(state) = self.next().await {
                return state;
            }
        }
    }

    /// The next state that was reported already.
    pub fn waiting_state(&mut self) -> Option<ConnState> {
        std::iter::from_fn(|| self.0.try_recv().ok()).find_map(|event| match event {
            ClientEvent::State(state) => Some(state),
            _ => None,
        })
    }

    /// Reads up to the first state that fits.
    pub async fn until(&mut self, wanted: impl Fn(&ConnState) -> bool) {
        while !wanted(&self.state().await) {}
    }

    /// The next report about a chat in short: `chat 5` is event 5, `chat ?id` a question, `chat resync` a resync.
    pub async fn chat(&mut self) -> String {
        loop {
            if let Some(short) = short(self.next().await) {
                return short;
            }
        }
    }

    /// Nothing more is reported about chats.
    pub async fn silent(&mut self) {
        let next = timeout(QUIET, self.chat()).await;
        assert!(next.is_err(), "unexpected: {}", next.unwrap());
    }
}

fn short(event: ClientEvent) -> Option<String> {
    match event {
        ClientEvent::Session { key, event } => Some(match event["seq"].as_u64() {
            Some(seq) => format!("{} {seq}", key.id),
            None => format!("{} {}", key.id, event["type"].as_str().unwrap_or_default()),
        }),
        ClientEvent::Resync { key, .. } => Some(format!("{} resync", key.id)),
        ClientEvent::ServerRequest { id, params, .. } => {
            Some(format!("{} ?{id}", params["session_id"].as_str().unwrap_or_default()))
        }
        _ => None,
    }
}

/// Waits for a call that a test started beside its script.
pub async fn done<T>(call: tokio::task::JoinHandle<T>) -> T {
    soon("the end of the call", call).await.unwrap()
}

/// The stable reason of a failure.
pub fn reason<T: Debug>(result: Result<T, hermes_client::Error>) -> String {
    result.unwrap_err().reason().to_owned()
}
