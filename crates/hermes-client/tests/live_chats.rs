//! Everyday use against a real backend: lists, turns, edits, questions, uploads.
mod live;

use hermes_client::api::{Applied, NewSession, SidebarQuery, SlashResult, Submit, SubmitMode};
use hermes_client::model::{Prompt, PromptKind, Question, RowKind, SessionKey, Tasks, UserRow};
use hermes_client::transcript::Transcript;
use hermes_client::{ClientEvent, ConnState, Error, auth};
use live::{ask, assert_continuous, backend, connect, deltas, test};
use serde_json::json;
use std::collections::HashSet;

const TOKEN: &str = "HLN_LIVE";

#[test]
fn token_connect_and_lists() {
    let Some(backend) = backend(TOKEN) else {
        return;
    };
    test(async |rt| {
        let probe = auth::probe(&rt, &backend.endpoint()).await.unwrap();
        assert!(!probe.auth_required && probe.providers.is_empty());
        let credential = auth::sign_in_token(&rt, &backend.endpoint(), &backend.token).await.unwrap();
        let (version, same) = auth::test_connection(&rt, &backend.endpoint(), &credential).await.unwrap();
        assert_eq!((&version, &same), (&probe.version, &credential));

        let (client, mut events) = connect(&rt, backend.endpoint(), credential);
        assert_eq!(events.online().await, probe.version);
        assert!(matches!(client.state(), ConnState::Online { .. }));

        let key = ask(&client, "목록에 보일 대화").await;
        events.turn(&key).await;
        let profiles = client.profiles().await.unwrap();
        assert!(profiles.iter().any(|p| p.is_default && p.name == "default"));
        let sidebar = client.sidebar(SidebarQuery::new("default")).await.unwrap().unwrap();
        let rows = sidebar.recents.unwrap();
        assert_eq!(rows[0].id, key.id, "the newest chat comes first");
        assert_eq!(rows[0].label, "목록에 보일 대화");
        assert!(client.sidebar(SidebarQuery::new("default")).await.unwrap().is_none(), "unchanged");
        let force = SidebarQuery { force: true, ..SidebarQuery::new("default") };
        assert!(client.sidebar(force).await.unwrap().is_some());

        assert_eq!(client.session_row(&key).await.unwrap().unwrap(), rows[0]);
        let missing = SessionKey { id: "local-nope".into(), ..key.clone() };
        assert!(client.session_row(&missing).await.unwrap().is_none());
        assert!(!client.active_list("default").await.unwrap().contains_key(&key));
        let hits = client.search("default", "보일 대화").await.unwrap();
        assert!(hits.iter().any(|hit| hit.session.id == key.id && !hit.snippet.is_empty()));

        let models = client.models("default", false).await.unwrap();
        assert!(models.providers.iter().any(|p| p.models.iter().any(|m| m.id == models.model)));
        assert!(client.config("default", None, "reasoning").await.unwrap()["value"].is_string());
        let commands = client.slash_catalog("default").await.unwrap();
        assert!(commands.iter().any(|c| c.name == "/status" && c.on_server));
        assert!(commands.iter().any(|c| c.name == "/new" && !c.on_server));
        client.delete(&key).await.unwrap();
    });
}

#[test]
fn wrong_token() {
    let Some(backend) = backend(TOKEN) else {
        return;
    };
    test(async |rt| {
        let refused = auth::sign_in_token(&rt, &backend.endpoint(), "wrong").await.unwrap_err();
        assert_eq!(refused.reason(), "bad_credentials");
        let (client, mut events) = connect(&rt, backend.endpoint(), hermes_client::Credential::Token("wrong".into()));
        events.until(20, |e| matches!(e, ClientEvent::State(ConnState::SignInRequired)).then_some(())).await;
        assert_eq!(client.call("gateway.ping", json!({})).await.unwrap_err().reason(), "sign_in_required");
        assert_eq!(client.get("/api/profiles").await.unwrap_err().reason(), "sign_in_required");
    });
}

#[test]
fn skin_and_font_of_a_profile() {
    let Some(backend) = backend(TOKEN) else {
        return;
    };
    test(async |rt| {
        let (client, mut events) = connect(&rt, backend.endpoint(), backend.credential());
        let ready = |event| if let ClientEvent::Ready(greeting) = event { Some(greeting) } else { None };
        assert!(events.until(20, ready).await["skin"].is_object());
        events.online().await;

        // A neighbour that the user has set, next to the font in the file.
        let config = format!("{}/api/config?profile=default", backend.url);
        let neighbour = json!({"config": {"desktop": {"repo_scan_exclude_paths": ["/tmp/none"]}}});
        let request = reqwest::Client::builder().no_proxy().build().unwrap().put(config);
        let request = request.header("X-Hermes-Session-Token", &backend.token).body(neighbour.to_string());
        let sent = rt.spawn(request.header("content-type", "application/json").send()).await.unwrap().unwrap();
        assert!(sent.status().is_success());

        let config = async || {
            let mut config = client.get("/api/config?include_defaults=false&profile=default").await.unwrap();
            let font = config["desktop"].as_object_mut().unwrap().remove("font_family");
            (config, font)
        };
        let (before, none) = config().await;
        assert_eq!((&before["desktop"]["repo_scan_exclude_paths"][0], none), (&json!("/tmp/none"), None));
        for font in ["'IBM Plex Sans', Inter", ""] {
            client.set_font("default", font).await.unwrap();
            assert_eq!(client.font("default").await.unwrap(), font);
            assert_eq!(config().await.0, before, "nothing else changes");
        }
    });
}

#[test]
fn a_turn_from_submit_to_history() {
    let Some(backend) = backend(TOKEN) else {
        return;
    };
    test(async |rt| {
        let (client, mut events) = connect(&rt, backend.endpoint(), backend.credential());
        let new = NewSession::new("default");
        let opened = client.create(new.clone()).await.unwrap();
        assert_eq!(opened.snapshot["running"], false);
        assert_eq!(client.create(new).await.unwrap().key, opened.key, "the same request gives the same chat");
        let key = opened.key;

        let submit = Submit::new("LONG 한글과 English 🙂");
        let receipt = client.submit(&key, submit.clone()).await.unwrap();
        let turn = events.turn(&key).await;
        assert_continuous(&turn, opened.last_seq);
        let end = turn.last().unwrap();
        assert_eq!(end["payload"]["outcome"], "completed");
        assert_eq!(deltas(&turn).trim_end(), end["payload"]["text"].as_str().unwrap().trim_end());

        // Sending the same message again answers with the same admission and runs nothing.
        assert_eq!(client.submit(&key, submit.clone()).await.unwrap().admission_id, receipt.admission_id);
        let other = Submit { text: "something else".into(), ..submit.clone() };
        assert_eq!(client.submit(&key, other).await.unwrap_err().reason(), "admission_conflict");
        assert_eq!(client.submit(&key, Submit::new("  ")).await.unwrap_err().reason(), "invalid");

        let page = client.messages(&key, None).await.unwrap();
        let roles: Vec<_> = page.rows.iter().map(|row| row["role"].as_str().unwrap()).collect();
        assert_eq!((roles, page.next), (vec!["user", "assistant"], None));
        assert_eq!(page.rows[0]["display_metadata"]["submission_id"], submit.submission_id);
        let row = client.message(&key, page.rows[1]["id"].as_i64().unwrap()).await.unwrap();
        assert_eq!(row["content"], page.rows[1]["content"]);

        // A second client opens the existing chat.
        let (other, mut other_events) = connect(&rt, backend.endpoint(), backend.credential());
        let again = other.open(&key).await.unwrap();
        assert_eq!((again.snapshot["running"].as_bool(), again.replay.len()), (Some(false), 0));
        client.submit(&key, Submit::new("둘째 질문")).await.unwrap();
        assert_continuous(&other_events.turn(&key).await, again.last_seq);
        let missing = SessionKey { id: "local-nope".into(), ..key.clone() };
        assert_eq!(other.open(&missing).await.unwrap_err().reason(), "not_found");

        // Without a subscription the server refuses.
        client.close(&key);
        assert_eq!(client.submit(&key, Submit::new("x")).await.unwrap_err().reason(), "permission_denied");
        other.delete(&key).await.unwrap();
    });
}

#[test]
fn opening_a_chat_in_the_middle_of_its_turn() {
    let Some(backend) = backend(TOKEN) else {
        return;
    };
    test(async |rt| {
        let (client, mut first) = connect(&rt, backend.endpoint(), backend.credential());
        let key = ask(&client, "안녕").await;
        client.submit(&key, Submit { mode: SubmitMode::Queue, ..Submit::new("SLOW") }).await.unwrap();
        // A slow computer needs a while between the two turns.
        first.turn(&key).await;
        first
            .until(60, |event| match event {
                ClientEvent::Session { event, .. } => (event["type"] == "message.delta").then_some(()),
                _ => None,
            })
            .await;

        let (other, mut events) = connect(&rt, backend.endpoint(), backend.credential());
        let opened = other.open(&key).await.unwrap();
        assert_eq!(opened.snapshot["running"], true);
        assert_eq!(opened.replay[0]["type"], "message.start", "the earlier turn is left out");
        let first = opened.replay[0]["seq"].as_u64().unwrap();
        let mut all = opened.replay.clone();
        all.extend(events.turn(&key).await);
        assert_continuous(&all, first - 1);
        let end = all.last().unwrap()["payload"]["text"].as_str().unwrap();
        assert_eq!(deltas(&all).trim_end(), end.trim_end());
        other.delete(&key).await.unwrap();
    });
}

#[test]
fn stop_steer_and_queue() {
    let Some(backend) = backend(TOKEN) else {
        return;
    };
    test(async |rt| {
        let (client, mut events) = connect(&rt, backend.endpoint(), backend.credential());
        let key = ask(&client, "SLOW 첫째").await;
        let started = |event: ClientEvent| match event {
            ClientEvent::Session { event, .. } if event["type"] == "message.delta" => Some(event),
            _ => None,
        };
        let running = events.until(20, started).await["admission_id"].as_str().unwrap().to_owned();
        assert!(client.active_list("default").await.unwrap().contains_key(&key));
        assert_eq!(client.delete(&key).await.unwrap_err().reason(), "session_busy");
        let steered = client.steer(&key, "짧게").await.unwrap();
        // A gateway from v1.1.1 on names the words. `has_steer` tells them from a prompt by the form of that id.
        assert!(steered.is_none_or(|id| id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit())));

        let queue = |text: &str| Submit { mode: SubmitMode::Queue, ..Submit::new(text) };
        let waiting = client.submit(&key, queue("둘째")).await.unwrap();
        let next =
            client.replace_queued(&key, &waiting.admission_id, &uuid::Uuid::new_v4().to_string(), "고친 둘째").await;
        let next = next.unwrap();
        assert_eq!(client.cancel_queued(&key, &next.admission_id).await.unwrap().outcome.as_deref(), Some("cancelled"));
        client.submit(&key, queue("셋째")).await.unwrap();

        client.interrupt(&key, true).await.unwrap();
        let end = events.turn(&key).await.pop().unwrap();
        assert_eq!((&end["payload"]["outcome"], &end["admission_id"]), (&json!("cancelled"), &json!(running)));
        assert_eq!(client.steer(&key, "zu spät").await.unwrap_err().reason(), "stale_generation");
        client.resume_queue(&key).await.unwrap();
        assert_eq!(events.turn(&key).await.pop().unwrap()["payload"]["outcome"], "completed");

        // "Send now" cancels the running turn and runs next.
        client.submit(&key, Submit::new("SLOW 넷째")).await.unwrap();
        let admission_id = events.until(20, started).await["admission_id"].as_str().unwrap().to_owned();
        client
            .submit(&key, Submit { mode: SubmitMode::Interrupt { admission_id }, ..Submit::new("지금") })
            .await
            .unwrap();
        assert_eq!(events.turn(&key).await.pop().unwrap()["payload"]["outcome"], "cancelled");
        assert_eq!(events.turn(&key).await.pop().unwrap()["payload"]["outcome"], "completed");
        client.delete(&key).await.unwrap();
    });
}

#[test]
fn words_for_a_turn_and_messages_of_another_device_are_one_row_each() {
    let Some(backend) = backend(TOKEN) else {
        return;
    };
    test(async |rt| {
        let users = |transcript: &Transcript| -> Vec<UserRow> {
            let user = |kind: &RowKind| if let RowKind::User(user) = kind { Some(user.clone()) } else { None };
            transcript.rows().iter().filter_map(|row| user(&row.kind)).collect()
        };
        let (client, mut events) = connect(&rt, backend.endpoint(), backend.credential());
        let opened = client.create(NewSession::new("default")).await.unwrap();
        let key = opened.key;
        let mut here = Transcript::new();
        here.load(vec![], &opened.snapshot, &opened.replay);
        let (other, mut others) = connect(&rt, backend.endpoint(), backend.credential());
        let mut there = Transcript::new();
        let opened = other.open(&key).await.unwrap();
        there.load(vec![], &opened.snapshot, &opened.replay);

        let file = client.upload(&key, "메모.txt", "text/plain", "파일 내용".into()).await.unwrap();
        let submit = Submit { attachments: vec![file], ..Submit::new("SLOW 첫째") };
        here.local_send(&submit.submission_id, &submit.text, vec![]);
        client.submit(&key, submit).await.unwrap();
        loop {
            let ClientEvent::Session { event, .. } = events.next(20).await else { continue };
            here.apply(&event);
            if event["type"] == "message.delta" {
                break;
            }
        }
        let mark = here.mark("짧게 해 줘");
        here.local_steer("local", "짧게 해 줘");
        let stored = client.redirect(&key, "짧게 해 줘").await.unwrap();
        here.local_steered("local", stored);
        for event in events.turn(&key).await {
            here.apply(&event);
        }
        for event in others.turn(&key).await {
            there.apply(&event);
            // The words of another device come with the stored rows, its message with the start of the turn.
            let first = users(&there);
            assert!(first.len() <= 1 && first.iter().all(|user| user.text == "SLOW 첫째"), "{first:?}");
        }
        assert_eq!(users(&there).len(), 1);

        let rows = client.messages(&key, None).await.unwrap().rows;
        for transcript in [&mut here, &mut there] {
            transcript.reconcile(rows.clone());
            let shown = users(transcript);
            let texts: Vec<_> = shown.iter().map(|user| user.text.as_str()).collect();
            assert_eq!(texts, ["SLOW 첫째", "짧게 해 줘"]);
            assert_eq!(shown[0].attachments.len(), 1);
        }
        assert!(here.has_steer("짧게 해 줘", mark));
        client.delete(&key).await.unwrap();
    });
}

#[test]
fn the_tasks_of_a_delegation_end() {
    let Some(backend) = backend(TOKEN) else {
        return;
    };
    test(async |rt| {
        let (client, mut events) = connect(&rt, backend.endpoint(), backend.credential());
        let tasks: Vec<_> = (1..=4).map(|n| json!({"goal": format!("{n}번째 친구에게 짧은 인사말을 쓴다")})).collect();
        let key = ask(&client, &format!("CALL(delegate_task)[{}]", json!({"tasks": tasks}))).await;
        let mut chat = Transcript::new();
        let tasks = |chat: &Transcript| {
            let tool = |kind: &RowKind| if let RowKind::Tool(tool) = kind { chat.tasks(tool) } else { None };
            chat.rows().iter().find_map(|row| tool(&row.kind))
        };
        let all_done = Tasks { all: 4, done: 4, running: 0, waiting: 0 };
        while tasks(&chat) != Some(all_done) {
            let ClientEvent::Session { event, .. } = events.next(30).await else { continue };
            chat.apply(&event);
            if event["type"] == "tool.complete"
                && event["payload"]["result"].as_str().unwrap().contains("Too many tasks")
            {
                return; // Before v1.1.1 no task waits for another.
            }
            if let Some(now) = tasks(&chat) {
                assert!(now.running <= 2 && now.done + now.running + now.waiting == 4, "{now:?}");
            }
        }

        // Opened later, the server tells which ones are not over yet.
        let rows = client.messages(&key, None).await.unwrap().rows;
        chat.load(rows, &json!({}), &[]);
        let open = chat.open_tasks();
        assert_eq!((tasks(&chat), open.len()), (None, 4));
        chat.list_tasks(open, &client.subagents(&key).await.unwrap());
        assert_eq!(tasks(&chat), Some(all_done));
    });
}

#[test]
fn edits() {
    let Some(backend) = backend(TOKEN) else {
        return;
    };
    test(async |rt| {
        let (client, mut events) = connect(&rt, backend.endpoint(), backend.credential());
        let key = ask(&client, "첫 질문").await;
        events.turn(&key).await;
        client.submit(&key, Submit::new("둘째 질문")).await.unwrap();
        events.turn(&key).await;

        let title = format!("이름 {}", uuid::Uuid::new_v4());
        // Two edits at once must not trip over each other's revision.
        let (renamed, pinned) = futures::join!(client.rename(&key, &title), client.set_pinned(&key, true));
        renamed.unwrap();
        pinned.unwrap();
        client.set_unread(&key, true).await.unwrap();
        let row = client.session_row(&key).await.unwrap().unwrap();
        assert_eq!((row.label, row.has_title, row.pinned, row.unread), (title.clone(), true, true, true));
        assert_eq!(client.rename(&key, &"가".repeat(101)).await.unwrap_err().reason(), "invalid");

        let rows = client.messages(&key, None).await.unwrap().rows;
        let branch = client.branch(&key, rows[1]["id"].as_i64()).await.unwrap();
        assert_ne!(branch, key);
        assert_eq!(client.rename(&branch, &title).await.unwrap_err().reason(), "request_failed", "a name is unique");
        client.open(&branch).await.unwrap();
        assert_eq!(client.messages(&branch, None).await.unwrap().rows.len(), 2);

        let (target, mut known) = (rows[2]["id"].as_i64().unwrap(), HashSet::from([rows[0]["id"].as_i64().unwrap()]));
        assert_eq!(client.rewind(&key, target, &known).await.unwrap_err().reason(), "revision_conflict");
        assert_eq!(client.messages(&key, None).await.unwrap().rows.len(), 4, "a message we do not know stays");
        known.insert(target);
        let removed = client.rewind(&key, target, &known).await.unwrap();
        assert_eq!(removed["content"], "둘째 질문");
        assert_eq!(client.messages(&key, None).await.unwrap().rows.len(), 2);
        assert_eq!(client.set_reasoning(&key, "high").await.unwrap(), Applied::Now);
        assert_eq!(client.set_reasoning(&key, "bogus").await.unwrap_err().reason(), "invalid_params");
        // This server asks before a chat with context changes its model.
        let applied = client.set_model(&key, "mock-model-2", "custom:mock", None).await.unwrap();
        if let Applied::Confirm { token, message } = applied {
            assert!(!message.is_empty());
            let applied = client.set_model(&key, "mock-model-2", "custom:mock", Some(&token)).await.unwrap();
            assert_eq!(applied, Applied::Now);
        }
        client.compress(&key).await.unwrap();
        match client.slash_exec(&key, "/status").await.unwrap() {
            SlashResult::Output(text) => assert!(!text.is_empty()),
            other => panic!("{other:?}"),
        }
        assert_eq!(client.slash_exec(&key, "/nope").await.unwrap_err().reason(), "unsupported_command");

        client.set_archived(&branch, true).await.unwrap();
        assert!(client.session_row(&branch).await.unwrap().is_none());
        assert!(client.archived("default").await.unwrap().iter().any(|row| row.id == branch.id));
        for key in [&branch, &key] {
            client.delete(key).await.unwrap();
        }
        assert_eq!(client.set_pinned(&key, true).await.unwrap_err().reason(), "not_found");
    });
}

#[test]
fn questions_and_uploads() {
    let Some(backend) = backend(TOKEN) else {
        return;
    };
    test(async |rt| {
        let (client, mut events) = connect(&rt, backend.endpoint(), backend.credential());
        let call = json!({"questions": [
            {"question": "언어는?", "choices": ["Rust", "Python"]},
            {"question": "테마는?", "choices": ["밝게", "어둡게", "시스템"], "multi_select": true},
            {"question": "자유롭게"}]});
        let key = ask(&client, &format!("CALL(clarify)[{call}]")).await;
        let (id, params) = events
            .until(20, |event| match event {
                ClientEvent::ServerRequest { id, method, params } if method == "clarify" => Some((id, params)),
                _ => None,
            })
            .await;
        // A second device finds the open question in its snapshot.
        let (other, _other_events) = connect(&rt, backend.endpoint(), backend.credential());
        assert_eq!(other.open(&key).await.unwrap().snapshot["open_requests"][0]["id"], id);

        let question = |id: &str, multiple| Question {
            id: id.into(),
            text: String::new(),
            choices: vec![],
            multiple,
            locked: None,
        };
        let questions = vec![question("q0", false), question("q1", true), question("q2", false)];
        let prompt = Prompt { id, kind: PromptKind::Clarify { questions }, raw: params };
        let answers = vec![vec!["Rust".into()], vec!["밝게".into(), "시스템".into()], vec![]];
        client.answer_clarify(&key, &prompt, answers).await.unwrap();
        let turn = events.turn(&key).await;
        assert!(turn.iter().any(|e| e["type"] == "request.cancel" && e["payload"]["id"] == prompt.id));
        let tool = turn.iter().find(|e| e["type"] == "tool.complete").unwrap()["payload"]["result"].as_str().unwrap();
        for part in ["Rust", "밝게", "시스템"] {
            assert!(tool.contains(part), "{tool}");
        }

        // 1 x 1 pixel.
        let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";
        let png = base64::Engine::decode(&base64::prelude::BASE64_STANDARD, png).unwrap();
        let image = client.upload(&key, "그림.png", "image/png", png.clone()).await.unwrap();
        let file = client.upload(&key, "메모.txt", "text/plain", "파일 내용".into()).await.unwrap();
        assert!(image.image && !file.image);
        assert_eq!(client.file("default", &image.reference).await.unwrap(), png);
        let submit = Submit { attachments: vec![image, file], ..Submit::new("둘 다 봐 줘") };
        client.submit(&key, submit).await.unwrap();
        assert_eq!(events.turn(&key).await.pop().unwrap()["payload"]["outcome"], "completed");
        let rows = client.messages(&key, None).await.unwrap().rows;
        let stored = rows.iter().rev().find(|row| row["role"] == "user").unwrap()["content"].to_string();
        assert!(stored.contains("@image:") && stored.contains("@file:") && stored.contains("파일 내용"), "{stored}");
        let too_big = client.upload(&key, "x", "text/plain", vec![0; (25 << 20) + 1]).await;
        assert!(matches!(too_big, Err(Error::Invalid(_))));
        client.delete(&key).await.unwrap();
    });
}
