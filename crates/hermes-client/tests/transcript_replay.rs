use hermes_client::model::*;
use hermes_client::transcript::{Transcript, media, with_media};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::Path,
};

#[derive(Default)]
struct Shadow {
    transcript: Transcript,
    rows: Vec<Row>,
}

fn buffer(kind: &mut RowKind) -> &mut String {
    match kind {
        RowKind::Reasoning { text, .. } | RowKind::Text { markdown: text, .. } => text,
        _ => panic!("Append targeted a non-text row"),
    }
}

impl Shadow {
    fn check(&mut self, changes: &[Change]) {
        let after = self.transcript.rows();
        for change in changes {
            match *change {
                Change::Reset => self.rows = after.to_vec(),
                Change::Remove { index, count } => {
                    self.rows.drain(index..index + count);
                }
                Change::Update { index } => {
                    assert_eq!(self.rows[index].id, after[index].id);
                    self.rows[index] = after[index].clone();
                }
                Change::Insert { index, count } => {
                    let mut inserted = after[index..index + count].to_vec();
                    // Insert creates an empty streaming row. The same batch
                    // carries the first chunk in its own Append.
                    for c in changes {
                        if let Change::Append { index: i, .. } = c
                            && (index..index + count).contains(i)
                        {
                            buffer(&mut inserted[*i - index].kind).clear();
                        }
                    }
                    self.rows.splice(index..index, inserted);
                }
                Change::Append { index, ref text } => buffer(&mut self.rows[index].kind).push_str(text),
            }
        }
        assert_eq!(self.rows, after);
        assert_eq!(self.rows.iter().map(|r| r.id).collect::<HashSet<_>>().len(), after.len());
    }
    fn apply(&mut self, e: &Value) -> Vec<Change> {
        let changes = self.transcript.apply(e);
        if matches!(e["type"].as_str(), Some("message.delta" | "reasoning.delta")) && !changes.is_empty() {
            assert!(matches!(
                changes.as_slice(),
                [Change::Append { .. }] | [Change::Insert { count: 1, .. }, Change::Append { .. }]
            ));
        }
        self.check(&changes);
        changes
    }
    fn load(&mut self, rows: Vec<Value>, snapshot: &Value, replay: &[Value]) {
        let changes = self.transcript.load(rows, snapshot, replay);
        assert_eq!(changes, [Change::Reset]);
        self.check(&changes);
    }
    fn reconcile(&mut self, rows: Vec<Value>) -> Vec<Change> {
        let changes = self.transcript.reconcile(rows.clone());
        self.check(&changes);
        let again = self.transcript.reconcile(rows);
        assert!(again.is_empty(), "second reconcile: {again:?}");
        self.check(&again);
        changes
    }
    fn texts(&self) -> Vec<&str> {
        self.rows
            .iter()
            .filter_map(|r| match &r.kind {
                RowKind::Text { markdown, .. } => Some(markdown.as_str()),
                _ => None,
            })
            .collect()
    }
    fn tools(&self) -> Vec<&ToolRow> {
        self.rows
            .iter()
            .filter_map(|r| match &r.kind {
                RowKind::Tool(t) => Some(t.as_ref()),
                _ => None,
            })
            .collect()
    }
}

fn fixture(name: &str) -> Vec<Value> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(format!("{name}.jsonl"));
    fs::read_to_string(path).unwrap().lines().map(|line| serde_json::from_str(line).unwrap()).collect()
}

fn page(name: &str, line: usize) -> Vec<Value> {
    fixture(name)[line - 1]["body"]["messages"].as_array().unwrap().clone()
}

fn event(line: &Value) -> Option<&Value> {
    if line["dir"] != "in" {
        return None;
    }
    let frame = &line["frame"];
    match frame["method"].as_str()? {
        "event" => Some(&frame["params"]),
        _ => Some(frame),
    }
}

fn replay(name: &str) -> Shadow {
    let mut s = Shadow::default();
    for e in fixture(name).iter().filter_map(event) {
        s.apply(e);
    }
    s
}

#[test]
fn every_fixture_reproduces_rows_after_every_event() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|ext| ext != "jsonl") {
            continue;
        }
        let name = path.file_stem().unwrap().to_str().unwrap();
        let mut sessions = HashMap::<(String, String), Shadow>::new();
        for line in fixture(name) {
            if let Some(messages) = line["body"]["messages"].as_array() {
                let mut s = Shadow::default();
                s.load(messages.clone(), &Value::Null, &[]);
                assert!(s.reconcile(messages.clone()).is_empty());
            }
            let frame = &line["frame"];
            let result = &frame["result"];
            let conn = line["conn"].as_str().unwrap_or_default();
            let mut feed = |e: &Value| {
                let sid = e["session_id"].as_str().or_else(|| e["params"]["session_id"].as_str()).unwrap_or_default();
                sessions.entry((conn.into(), sid.into())).or_default().apply(e);
            };
            if let Some(e) = event(&line) {
                feed(e);
            }
            if let Some(events) = result["events"].as_array() {
                for e in events {
                    feed(e);
                }
            }
            if let Some(snapshot) = result["session_id"].as_str()
                && result["running"].is_boolean()
            {
                sessions.entry((conn.into(), snapshot.into())).or_default().load(vec![], result, &[]);
            }
        }
    }
}

#[test]
fn stored_tools_and_page_boundaries() {
    let mut s = Shadow::default();
    s.load(page("transcript-basic", 2), &Value::Null, &[]);
    let tools = s.tools();
    assert_eq!(tools.len(), 8);
    assert!(matches!(&tools[0].detail,ToolDetail::Terminal{output,..} if output.contains("done")));
    assert!(matches!(&tools[1].detail,ToolDetail::Code{text,..} if text.starts_with("# notes\nline two")));
    assert!(matches!(&tools[2].detail,ToolDetail::Todos(t) if t.len()==3));
    assert_eq!(tools[2].name, "todo_list");
    assert!(matches!(&tools[3].detail,ToolDetail::Code{text,..} if text.contains("world")));
    assert!(matches!(&tools[4].detail,ToolDetail::Diff(d) if d.contains("+세계")));
    assert!(matches!(&tools[5].detail,ToolDetail::Text(t) if t.contains("notes.md:2")));
    assert_eq!(tools[6].status, ToolStatus::Ok);
    assert_eq!(tools[7].status, ToolStatus::Neutral);
    assert!(tools.iter().all(|t| !t.summary.is_empty() && !t.summary.contains('\n')));
    let mut paged = Shadow::default();
    for i in 1..=5 {
        let changes = paged.transcript.prepend(page("transcript-page-split", i));
        paged.check(&changes);
    }
    assert_eq!(paged.rows.len(), s.rows.len());
    for (a, b) in paged.rows.iter().zip(&s.rows) {
        assert_eq!(a.kind, b.kind);
        assert_eq!(a.stored_id, b.stored_id);
    }
}

#[test]
fn stored_kinds_and_attachments() {
    let mut s = Shadow::default();
    s.load(page("transcript-kinds", 4), &Value::Null, &[]);
    assert!(matches!(&s.rows[0].kind,RowKind::User(u) if u.attachments[0].reference.starts_with("data:image")));
    assert!(matches!(&s.rows[1].kind, RowKind::Reasoning { .. }));
    assert!(matches!(&s.tools()[0].detail,ToolDetail::Code{text,..} if text=="x"));
    assert!(matches!(&s.tools()[1].detail,ToolDetail::Text(text) if text.contains("HBM4")));
    assert!(matches!(&s.tools()[2].detail,ToolDetail::Terminal{output,..} if output=="고아 결과"));
    assert_eq!(s.texts(), ["결과야", "파트로 된 답"]);
    s.load(page("transcript-special", 4), &Value::Null, &[]);
    assert!(matches!(&s.rows[0].kind,RowKind::User(u) if u.attachments[0].image && u.text=="이 그림을 봐줘"));
    assert!(
        matches!(&s.rows[2].kind,RowKind::User(u) if u.attachments[0].name=="notes.md" && u.text=="파일을 요약해줘")
    );
    s.load(page("transcript-special", 1), &Value::Null, &[]);
    assert!(matches!(&s.tools()[0].detail,ToolDetail::Text(text) if text.contains("B안")));
    s.load(page("transcript-special", 5), &Value::Null, &[]);
    assert!(matches!(&s.tools()[0].detail,ToolDetail::Text(text) if text.contains("deleg_")));
    assert!(s.rows.iter().any(|r| matches!(&r.kind,RowKind::Notice{body:Some(s),..} if !s.contains("BATCH COMPLETE"))));
    s.load(page("transcript-special", 2), &Value::Null, &[]);
    assert!(s.rows.iter().any(|r| r.kind == RowKind::Stopped));
    s.load(page("transcript-steer", 1), &Value::Null, &[]);
    assert!(s.rows.iter().any(|r| matches!(&r.kind,RowKind::User(u) if u.steer && !u.text.contains("OUT-OF-BAND"))));
    s.load(page("transcript-compacted", 1), &Value::Null, &[]);
    assert_eq!(s.rows.len(), 14);
    assert_eq!(s.rows[3].stored_id, Some(820));
    s.load(page("transcript-basic", 4), &Value::Null, &[]);
    assert!(matches!(&s.rows[1].kind,RowKind::Error(e) if !e.retryable && e.message.contains("401")));
}

#[test]
fn live_turns() {
    let s = replay("turn-tools-2");
    assert_eq!(s.texts(), ["도구를 실행할게.", "도구를 실행할게.", "도구 실행이 끝났어."]);
    assert_eq!(s.tools().len(), 2);
    assert_eq!(s.transcript.usage().input, 3600);
    assert!(!s.transcript.running());
    assert_eq!(s.transcript.info().model.as_deref(), Some("mock-model"));
    let s = replay("turn-think");
    let reasoning = fixture("turn-think")
        .iter()
        .filter_map(event)
        .find(|e| e["type"] == "message.complete")
        .unwrap()["payload"]["reasoning"]
        .clone();
    assert!(matches!(&s.rows[1].kind,RowKind::Reasoning{text,streaming:false} if reasoning==*text));
    assert_eq!(s.rows.len(), 3);
    assert!(matches!(&replay("turn-fail").rows[1].kind,RowKind::Error(e) if !e.retryable && e.provider.is_some()));
    assert_eq!(replay("turn-slow-steer").texts().len(), 2);
    assert_eq!(replay("turn-slow-queue").texts().len(), 2);
    assert!(replay("turn-slow-interrupt").rows.iter().any(|r| r.kind == RowKind::Stopped));
    assert_eq!(replay("tool-todo").transcript.todos()[0].status, "completed");
    assert!(
        replay("subagent")
            .rows
            .iter()
            .any(|r| matches!(&r.kind,RowKind::Notice{title,..} if title.contains("Subagent")))
    );
}

#[test]
fn remote_answers_and_restore() {
    for name in ["approval-once", "clarify-event-choice", "clarify-batch-lock", "prompt-secret", "prompt-sudo-skipped"]
    {
        let mut s = Shadow::default();
        let mut opened = false;
        let mut settled = false;
        for e in fixture(name).iter().filter_map(event) {
            s.apply(e);
            if let Some(card) = s.transcript.prompts().first() {
                opened = true;
                match &card.kind {
                    PromptKind::Approval { choices, .. } => assert_eq!(choices.len(), 4),
                    PromptKind::Clarify { questions } => assert!(!questions.is_empty()),
                    PromptKind::Secret { title, .. } => assert!(!title.is_empty()),
                    _ => panic!(),
                }
            }
            if matches!(e["type"].as_str(), Some("approval.settled" | "clarify.settled" | "request.cancel")) {
                assert!(s.transcript.prompts().is_empty());
                settled = true;
            }
        }
        assert!(opened && settled, "{name}");
    }
    for name in ["approval-restore-two-clients", "clarify-batch-lock"] {
        let lines = fixture(name);
        let snapshot = lines
            .iter()
            .map(|v| &v["frame"]["result"])
            .find(|r| r["prompts"][0].is_object() || r["open_requests"][0].is_object())
            .unwrap();
        let mut s = Shadow::default();
        s.load(vec![], snapshot, &[]);
        assert_eq!(s.transcript.prompts().len(), 1);
    }
}

#[test]
fn answers_that_are_locked_come_with_the_question() {
    let locked = |answers: Value| {
        let questions =
            json!([{"qid": "q0", "question": "언어는?"}, {"qid": "q1", "question": "테마는?", "multi_select": true}]);
        let params = json!({"questions": questions, "answers": answers});
        let mut s = Shadow::default();
        s.load(
            vec![],
            &json!({"running": true, "open_requests": [{"id": "srq-1", "method": "clarify", "params": params}]}),
            &[],
        );
        let PromptKind::Clarify { questions } = &s.transcript.prompts()[0].kind else { panic!() };
        questions.iter().map(|q| q.locked.clone()).collect::<Vec<_>>()
    };
    let picks = |picks: &[&str]| Some(picks.iter().map(|pick| pick.to_string()).collect::<Vec<_>>());
    assert_eq!(locked(Value::Null), [None, None]);
    let several = json!({"q0": "[1]", "q1": "[\"밝게\", \"시스템\"]"});
    assert_eq!(locked(several), [picks(&["[1]"]), picks(&["밝게", "시스템"])]);
    assert_eq!(locked(json!({"q0": null, "q1": "직접 쓴 답"})), [picks(&[]), picks(&["직접 쓴 답"])]);
}

#[test]
fn a_password_request_without_a_command_has_a_card() {
    let mut s = Shadow::default();
    s.apply(&json!({"id": "srq-1", "method": "sudo", "params": {"session_id": "s", "command": ""}}));
    let detail = s.transcript.prompts().iter().map(|p| match &p.kind {
        PromptKind::Secret { detail, .. } => detail.as_str(),
        other => panic!("{other:?}"),
    });
    assert_eq!(detail.collect::<Vec<_>>(), [""]);
}

#[test]
fn attach_midturn_and_replayed_overlap() {
    let lines = fixture("session-attach-midturn");
    let snapshot = lines.iter().map(|v| &v["frame"]["result"]).find(|r| r["running"] == true).unwrap();
    let replay = lines.iter().find_map(|v| v["frame"]["result"]["events"].as_array()).unwrap();
    let mut s = Shadow::default();
    s.load(vec![], snapshot, replay);
    assert_eq!(s.texts().len(), 1);
    assert!(!s.texts()[0].starts_with('…'));
    for e in replay {
        assert!(s.apply(e).is_empty());
    }
}

fn e(kind: &str, p: Value) -> Value {
    json!({"type":kind,"payload":p})
}
#[test]
fn utf16_gap_overlap_segments_and_completion() {
    let mut s = Shadow::default();
    s.apply(&e("message.start", json!({"turn_id":"a"})));
    for (offset, text) in [(0, "a😄"), (1, "😄x"), (2, "😄"), (0, "a"), (6, "z")] {
        s.apply(&e("message.delta", json!({"segment":0,"offset":offset,"text":text})));
    }
    assert_eq!(s.texts(), ["a😄x…z"]);
    s.apply(&e("message.complete", json!({"outcome":"completed","text":"a😄xyz!"})));
    assert_eq!(s.texts(), ["a😄xyz!"]);
    assert!(s.apply(&e("message.delta", json!({"text":"late"}))).is_empty());
}

#[test]
fn large_transcript_and_reconcile() {
    let mut s = Shadow::default();
    s.load((1..=10000).map(|i| json!({"role":"assistant","id":i,"content":"text"})).collect(), &Value::Null, &[]);
    let changes = s.transcript.local_send("abc", "question", vec![]);
    s.check(&changes);
    s.apply(&e(
        "session.info",
        json!({"running":true,"pending":[{"input_id":"abc","status":"started","text":"question"}]}),
    ));
    s.apply(&e("message.start", json!({"turn_id":"a"})));
    for chunk in ["first", "second", "third"] {
        let changes = s.apply(&e("message.delta", json!({"text":chunk})));
        assert_eq!(changes.last(), Some(&Change::Append { index: 10001, text: chunk.into() }));
    }
    s.apply(&e("message.complete", json!({"outcome":"completed","text":"firstsecondthird"})));
    let newest = vec![
        json!({"role":"user","display_metadata":{"submission_id":"abc"},"content":"question","id":10001,"message_uid":"u"}),
        json!({"role":"assistant","content":"firstsecondthird","timestamp":42,"id":10002,"message_uid":"a"}),
    ];
    let before = s.rows.clone();
    assert!(s.reconcile(newest.clone()).is_empty());
    assert_eq!(before, s.rows);
    let mut revised = newest;
    revised[1]["content"] = json!("replacement");
    assert_eq!(s.reconcile(revised), [Change::Update { index: 10001 }]);
    assert_eq!(s.rows[10001].id, before[10001].id);
}

#[test]
fn shuffled_duplicate_malformed_and_extreme_inputs() {
    let mut seed = 7701u64;
    let mut next = || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        seed as usize
    };
    let mut events: Vec<_> = fixture("turn-tools-2").iter().filter_map(event).cloned().collect();
    for v in [Value::Null, json!(false), json!(-1), json!(u64::MAX), json!(["x"]), json!({"text":1})] {
        events.push(e("message.delta", json!({"text":"😄X","offset":v,"segment":v})));
        events.push(e("message.delta", json!({"text":"test","offset":v})));
        events.push(e("message.interim", json!({"text":"","segment":v})));
        events.push(e("tool.complete", v.clone()));
        events.push(e("anything", v));
    }
    for event in &mut events {
        if let Some(o) = event.as_object_mut() {
            o.remove("seq");
        }
    }
    let mut s = Shadow::default();
    for round in 0..50 {
        s.load(vec![], &Value::Null, &[]);
        for i in 0..events.len() {
            let j = next() % events.len();
            events.swap(i, j);
        }
        for event in &events {
            s.apply(event);
            if next() % 3 == 0 {
                s.apply(event);
            }
        }
        let mut rows = page("transcript-basic", 2);
        for i in 0..rows.len() {
            let j = next() % rows.len();
            rows.swap(i, j);
        }
        rows.push(rows[0].clone());
        rows.push(json!({"role":"assistant","tool_calls":[null,1,{}],"id":round+1000}));
        s.reconcile(rows);
    }
}

#[test]
fn tool_reconcile_keeps_streamed_ids_and_only_inserts_new_commentary() {
    let mut s = Shadow::default();
    s.apply(&e("message.start", json!({"turn_id":"first"})));
    s.apply(&e("message.delta", json!({"text":"looking"})));
    s.apply(&e("tool.start", json!({"tool_id":"c","name":"terminal","context":"pwd","args":{"command":"pwd"}})));
    s.apply(&e(
        "tool.complete",
        json!({"tool_id":"c","result":"{\"output\":\"/tmp\",\"exit_code\":0}","duration_s":0.1}),
    ));
    s.apply(&e("message.delta", json!({"text":"done","segment":1,"offset":0})));
    s.apply(&e("message.complete", json!({"text":"done","outcome":"completed"})));
    let answer = s.rows[2].id;
    let mut rows = vec![
        json!({"role":"assistant","id":1,"message_uid":"a","content":"looking","tool_calls":[{"id":"c","function":{"name":"terminal","arguments":"{\"command\":\"pwd\"}"}}]}),
        json!({"role":"tool","tool_call_id":"c","id":2,"message_uid":"b","content":{"output":"/tmp","exit_code":0}}),
        json!({"role":"assistant","content":"done","id":3,"message_uid":"c"}),
    ];
    assert!(s.reconcile(rows.clone()).is_empty());
    assert_eq!(s.transcript.stored_id(s.rows[1].id), Some(2));
    rows[2]["id"] = json!(71);
    assert!(s.reconcile(rows.clone()).is_empty());
    assert_eq!(s.transcript.stored_id(answer), Some(71));
    rows[2]["display_reasoning"] = json!("checking");
    assert_eq!(s.reconcile(rows), [Change::Insert { index: 2, count: 1 }]);
    assert_eq!(s.rows[3].id, answer);
}

#[test]
fn local_retry_queue_cancel_and_interrupt() {
    let mut s = Shadow::default();
    let changes = s.transcript.local_send("a", "first", vec![]);
    s.check(&changes);
    let changes = s.transcript.local_failed("a", "offline");
    s.check(&changes);
    assert!(matches!(&s.rows[0].kind,RowKind::User(u) if matches!(u.delivery,Delivery::Failed(_))));
    let changes = s.transcript.local_send("a", "first", vec![]);
    s.check(&changes);
    s.apply(
        &json!({"type":"message.start","execution_generation":4,"admission_id":"running","payload":{"turn_id":"a"}}),
    );
    s.apply(&e(
        "session.info",
        json!({"running":true,"pending":[
            {"status":"started","admission_id":"running","input_id":"a","text":"first"},
            {"status":"queued","admission_id":"next","input_id":"b","text":"second"},
            {"status":"queued","automation":true,"input_id":"auto","text":"hidden"}
        ]}),
    ));
    assert_eq!(s.rows.len(), 2);
    s.apply(&e("message.complete", json!({"outcome":"cancelled","admission_id":"next"})));
    assert_eq!(s.rows.len(), 1);
    s.apply(&e("message.complete", json!({"outcome":"completed","admission_id":"wrong","text":"oops"})));
    assert!(s.transcript.running());
    s.apply(&e("message.interim", json!({"segment":0,"already_streamed":false,"text":"working"})));
    s.apply(&e("tool.start", json!({"name":"terminal","tool_id":"x","args":{"command":"pwd"}})));
    s.transcript.set_stopping(true);
    assert!(s.apply(&e("message.delta", json!({"text":"late"}))).is_empty());
    s.apply(&e(
        "message.complete",
        json!({"status":"interrupted","outcome":"cancelled","admission_id":"running","text":""}),
    ));
    assert_eq!(s.tools()[0].status, ToolStatus::Neutral);
    assert_eq!(s.rows.last().unwrap().kind, RowKind::Stopped);
    assert_eq!(s.texts(), ["working"]);
    let q = replay("queue-edit-cancel-hold");
    assert!(matches!(q.rows[2].kind, RowKind::Stopped));
    assert!(matches!(&q.rows[3].kind,RowKind::User(u) if u.delivery==Delivery::Sent));
}

#[test]
fn hidden_data_repeated_tools_and_partial_inventory() {
    let mut s = Shadow::default();
    let rows = vec![
        json!({"role":"assistant","content":"no","display_metadata":"{\"model_only\":true}"}),
        json!({"role":"user","display_kind":"hidden","content":"no"}),
        json!({"role":"user","content":"@file:folder/a.txt\n\nask\nMEDIA:/a.png\n--- Context Warnings ---\nno"}),
        json!({"role":"assistant","reasoning_details":"[{\"text\":\"once\"}]","tool_calls":[
            {"id":"x","function":{"name":"terminal"}},{"id":"x","function":{"name":"terminal"}},{"function":{"name":"memory"}}]}),
        json!({"role":"tool","tool_call_id":"x","content":{"exit_code":1,"output":""}}),
        json!({"role":"tool","tool_call_id":"x","content":"raw text"}),
        json!({"role":"tool","tool_name":"memory","content":{"error":"failed"}}),
        json!({"role":"assistant","finish_reason":"interrupted"}),
    ];
    s.load(rows,&json!({"info":{"title":"title","model":"model","usage":{"context_max":6000}},"todo_state":{"revision":5,"todos":[{"content":"todo"}]}}),&[]);
    assert!(matches!(&s.rows[0].kind,RowKind::User(u) if u.attachments.len()==2 && u.text=="ask"));
    assert!(matches!(&s.rows[1].kind,RowKind::Reasoning{text,..} if text=="once"));
    assert_eq!(s.tools()[0].status, ToolStatus::Neutral);
    assert_eq!(s.tools()[1].detail, ToolDetail::Text("raw text".into()));
    assert_eq!(s.tools()[2].status, ToolStatus::Warning);
    assert_eq!(s.rows[5].kind, RowKind::Stopped);
    s.apply(&e("session.info", json!({"running":true,"execution_generation":9})));
    s.apply(&e("session.info", json!({"provider":"custom","execution_generation":1})));
    s.apply(&e("session.usage", json!({"usage":{"context_used":10,"cost_usd":0.2}})));
    s.apply(&e("todo.updated", json!({"revision":4,"todos":[]})));
    assert_eq!(s.transcript.info().execution_generation, 9);
    assert!(s.transcript.running());
    assert_eq!(s.transcript.info().model.as_deref(), Some("model"));
    assert_eq!(s.transcript.usage().context_max, 6000);
    assert_eq!(s.transcript.usage().cost_usd, Some(0.2));
    assert_eq!(s.transcript.todos().len(), 1);
}

#[test]
fn a_hidden_answer_still_tells_that_it_was_stopped() {
    let mut s = Shadow::default();
    let hidden = |finish| json!({"role":"assistant","content":"","display_kind":"hidden","finish_reason":finish});
    s.load(vec![json!({"role":"user","content":"ask"}), hidden("interrupted")], &json!({}), &[]);
    assert_eq!(s.rows.last().unwrap().kind, RowKind::Stopped);
    s.load(vec![json!({"role":"user","content":"ask"}), hidden("stop")], &json!({}), &[]);
    assert!(matches!(s.rows.last().unwrap().kind, RowKind::User(_)));
}

#[test]
fn stale_and_overlapping_replay_after_attach() {
    let mut s = Shadow::default();
    s.load(
        vec![],
        &json!({"running":true,"execution_generation":2,"replay_epoch":"x","last_sequence":8}),
        &[
            json!({"type":"message.start","seq":1,"execution_generation":1,"payload":{"turn_id":"old"}}),
            json!({"type":"message.delta","seq":2,"execution_generation":1,"payload":{"text":"old"}}),
            json!({"type":"message.start","seq":7,"execution_generation":2,"payload":{"turn_id":"new"}}),
            json!({"type":"message.delta","seq":8,"execution_generation":2,"payload":{"text":"new"}}),
        ],
    );
    assert_eq!(s.texts(), ["new"]);
    assert!(
        s.apply(&json!({"type":"message.delta","seq":8,"replay_epoch":"x","payload":{"text":"duplicate"}})).is_empty()
    );
    let changes = s.transcript.prepend(vec![json!({"role":"system","id":1,"content":"older"})]);
    s.check(&changes);
    s.apply(&e("message.delta", json!({"offset":3,"text":"!"})));
    s.apply(&e("session.info", json!({"running":false})));
    s.apply(&e("message.complete", json!({"status":"complete","text":"new!!","reasoning":"thought"})));
    assert_eq!(s.texts(), ["new!!"]);
    assert!(matches!(&s.rows[1].kind,RowKind::Reasoning{text,..} if text=="thought"));
}

#[test]
fn expand_a_cut_result_and_keep_it_across_refresh() {
    let rows = page("transcript-preview", 1);
    let full = &fixture("transcript-preview")[1]["body"];
    let mut s = Shadow::default();
    s.load(rows.clone(), &Value::Null, &[]);
    assert_eq!(s.tools()[0].truncated_row, Some(845));
    let changes = s.transcript.fill_row(full);
    assert!(matches!(changes.as_slice(), [Change::Update { .. }]));
    s.check(&changes);
    assert_eq!(s.tools()[0].truncated_row, None);
    assert!(matches!(&s.tools()[0].detail,ToolDetail::Terminal{output,..} if output.len()>10000));
    assert!(s.reconcile(rows).is_empty());
}

#[test]
fn restore_pending_and_settle_only_the_target_prompt() {
    let mut s = Shadow::default();
    s.load(
        vec![],
        &json!({"running":true,"pending":[
        {"input_id":"a","text":"one","status":"started","admission_id":"a"},
        {"input_id":"b","text":"two","status":"queued","admission_id":"b"}
    ],"prompts":[{"kind":"clarify","prompt_id":"q","question":"which?"}],
    "open_requests":[{"method":"secret","id":"s","params":{"env_var":"TOKEN","value":"discard"}}]}),
        &[],
    );
    assert_eq!(s.transcript.prompts().len(), 2);
    assert!(s.transcript.prompts()[1].raw["params"].get("value").is_none());
    s.apply(&e("request.cancel", json!({"id":"s"})));
    assert_eq!(s.transcript.prompts()[0].id, "q");
    s.apply(&e("clarify.settled", json!({"prompt_id":"q"})));
    assert!(s.transcript.prompts().is_empty());
    s.apply(&e("tool.start", json!({"tool_id":"c","name":"terminal"})));
    s.apply(&e("session.info", json!({"running":false,"pending":[]})));
    assert_eq!(s.tools()[0].status, ToolStatus::Warning);
    s.apply(&e("message.complete", json!({"outcome":"cancelled","status":"interrupted","admission_id":"a"})));
    assert_eq!(s.tools()[0].status, ToolStatus::Neutral);
}

#[test]
fn late_reasoning_and_steer_are_single_rows() {
    let mut s = Shadow::default();
    s.apply(&e("message.start", json!({"turn_id":"one"})));
    s.apply(&e("message.delta", json!({"text":"before"})));
    let changes = s.transcript.local_steer("s", "change");
    s.check(&changes);
    let changes = s.transcript.local_steered("s", None);
    s.check(&changes);
    s.apply(&e("message.interim", json!({"already_streamed":true,"text":"","segment":0})));
    s.apply(&e("message.delta", json!({"text":"after","segment":1,"offset":0})));
    s.apply(&e("message.complete", json!({"status":"complete","text":"after","reasoning":"think"})));
    assert_eq!(s.texts(), ["before", "after"]);
    assert!(matches!(&s.rows[1].kind,RowKind::User(u) if u.steer));
    assert!(matches!(&s.rows[2].kind,RowKind::Reasoning{text,..} if text=="think"));
}

#[test]
fn words_for_the_running_turn_are_found_again_among_the_stored_rows() {
    let words = "중간에 방향을 바꿔줘";
    let stored = page("transcript-steer", 1);
    let mut s = Shadow::default();
    s.load(stored[..1].to_vec(), &json!({"running": true}), &[]);
    let mark = s.transcript.mark(words);
    let changes = s.transcript.local_steer("s", words);
    s.check(&changes);
    let delivery = |s: &Shadow| match &s.rows.last().unwrap().kind {
        RowKind::User(user) if user.steer => user.delivery.clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!(delivery(&s), Delivery::Sending, "on the screen before the server answers");
    assert!(!s.transcript.has_steer(words, mark));

    // The answer got lost. Whether the words did too is in the stored rows.
    let changes = s.transcript.local_failed("s", "maybe");
    s.check(&changes);
    assert_eq!(delivery(&s), Delivery::Failed("maybe".into()));
    s.load(stored.clone(), &Value::Null, &[]);
    assert!(s.transcript.has_steer(words, mark));
    assert!(s.transcript.has_steer(&format!(" \n  {words} "), mark), "the server drops the space around the words");
    assert!(!s.transcript.has_steer("바꿔줘", mark), "part of a line is not the same message");
    assert!(!s.transcript.has_steer(words, s.transcript.mark(words)), "an older remark is not this one");
}

#[test]
fn the_same_words_twice_need_two_stored_rows() {
    let row = |id: i64, text: &str| json!({"id": id, "role": "user", "content": text, "display_kind": "steer"});
    let mut s = Shadow::default();
    s.load(vec![], &json!({"running": true}), &[]);
    let first = s.transcript.mark("더 짧게");
    let changes = s.transcript.local_steer("a", "더 짧게");
    s.check(&changes);
    let second = s.transcript.mark("더 짧게");
    s.load(vec![row(5, "더 짧게")], &Value::Null, &[]);
    assert!(s.transcript.has_steer("더 짧게", first));
    assert!(!s.transcript.has_steer("더 짧게", second));
    // The server joins remarks that wait for the same step.
    s.load(vec![row(5, "더 짧게\n더 짧게")], &Value::Null, &[]);
    assert!(s.transcript.has_steer("더 짧게", second));
}

#[test]
fn a_prompt_with_the_same_words_is_not_a_remark() {
    let row = |id: i64, meta: Value| json!({"id": id, "role": "user", "content": "계속", "display_metadata": meta});
    let mut s = Shadow::default();
    s.load(vec![], &json!({"running": true}), &[]);
    let mark = s.transcript.mark("계속");
    s.load(vec![row(5, json!({"submission_id": "p"}))], &Value::Null, &[]);
    assert!(!s.transcript.has_steer("계속", mark));
    // The server stores a redirect like a prompt, but without an id.
    s.load(vec![row(6, Value::Null)], &Value::Null, &[]);
    assert!(s.transcript.has_steer("계속", mark));
    // From v1.1.1 on it has one of its own. Prompts of the command line have such ids too, so what stands before counts.
    let own = json!({"submission_id": "0d9f0f0a6a534a0c8a5e0f3f1a6f1c11"});
    let answer = |reason: Value| json!({"id": 5, "role": "assistant", "content": "답", "finish_reason": reason});
    s.load(vec![answer(Value::Null), row(6, own.clone())], &Value::Null, &[]);
    assert!(s.transcript.has_steer("계속", mark));
    for before in [vec![answer(json!("stop"))], vec![]] {
        s.load(Vec::from_iter(before.into_iter().chain([row(6, own.clone())])), &Value::Null, &[]);
        assert!(!s.transcript.has_steer("계속", mark), "in doubt the words stay on the screen");
    }
    s.load(
        vec![answer(Value::Null), row(6, json!({"submission_id": "0d9f0f0a-6a53-4a0c-8a5e-0f3f1a6f1c11"}))],
        &Value::Null,
        &[],
    );
    assert!(!s.transcript.has_steer("계속", mark), "a prompt after an answer that was stopped");
}

fn users(s: &Shadow) -> Vec<(&str, Delivery)> {
    s.rows
        .iter()
        .filter_map(|r| match &r.kind {
            RowKind::User(user) => Some((user.text.as_str(), user.delivery.clone())),
            _ => None,
        })
        .collect()
}

#[test]
fn a_remark_that_the_server_names_is_one_row() {
    let named = "0d9f0f0a6a534a0c8a5e0f3f1a6f1c11";
    let mut s = Shadow::default();
    s.apply(&e("message.start", json!({"turn_id": "t"})));
    let changes = s.transcript.local_steer("a", "더  짧게");
    s.check(&changes);
    let changes = s.transcript.local_steered("a", Some(named.into()));
    s.check(&changes);
    let id = s.rows[0].id;
    s.apply(&e("message.complete", json!({"status": "error", "outcome": "failed", "text": "끊김"})));
    // The turn failed, so what is on the screen stays. The words are stored a little differently.
    let meta = json!({"submission_id": named});
    let row = json!({"id": 5, "role": "user", "content": "더 짧게", "display_kind": "steer", "display_metadata": meta});
    let changes = s.transcript.reconcile(vec![row]);
    s.check(&changes);
    assert_eq!(users(&s), [("더 짧게", Delivery::Sent)]);
    assert_eq!(s.rows[0].id, id);
}

#[test]
fn messages_that_the_server_joins_are_one_row() {
    let row = |id: i64, text: &str, ids: &[&str]| {
        let meta = json!({"submission_id": ids[0], "submission_ids": ids});
        json!({"id": id, "role": "user", "content": text, "display_metadata": meta})
    };
    let waits = |id: &str, status: &str| json!({"admission_id": id, "input_id": id, "status": status, "text": id});
    let both = |status: &str| json!({"running": true, "pending": [waits("p1", status), waits("p2", status)]});
    let stored = || row(5, "p1\n\np2", &["p1", "p2"]);
    let one = [("p1\n\np2", Delivery::Sent)];

    // Their turn fails: what the server did not store stays, and only that.
    let mut s = Shadow::default();
    for id in ["p1", "p2"] {
        let changes = s.transcript.local_send(id, id, vec![]);
        s.check(&changes);
    }
    s.apply(&e("session.info", both("started")));
    s.apply(&e("message.start", json!({"turn_id": "t", "user_submission_id": "p1", "user_prompt_deferred": true})));
    s.apply(&e("message.complete", json!({"status": "error", "outcome": "failed", "text": "끊김"})));
    assert_eq!(users(&s).len(), 2);
    let changes = s.transcript.reconcile(vec![stored()]);
    s.check(&changes);
    assert_eq!(users(&s), one);
    assert!(s.rows.iter().any(|r| matches!(&r.kind, RowKind::Error(_))));
    s.load(vec![stored()], &Value::Null, &[]);
    assert_eq!(users(&s), one, "nor does it come back later");

    // Opened while the turn runs: the list names both, one row has them.
    let mut s = Shadow::default();
    s.load(vec![stored()], &json!({"running": true, "info": both("started")}), &[]);
    assert_eq!(users(&s), one);
    // The answer to the second one got lost. It is there.
    assert!(s.transcript.delivered("p2") && !s.transcript.delivered("p3"));
}

#[test]
fn a_redirect_does_not_begin_a_turn() {
    let meta = |id: &str| json!({"submission_id": id});
    let call = json!([{"id": "c", "function": {"name": "terminal", "arguments": "{}"}}]);
    let rows = vec![
        json!({"id": 1, "role": "user", "content": "해 줘", "display_metadata": meta("p")}),
        json!({"id": 2, "role": "assistant", "content": "먼저 볼게", "tool_calls": call, "finish_reason": "tool_calls"}),
        json!({"id": 3, "role": "tool", "tool_call_id": "c", "content": "{}"}),
        json!({"id": 4, "role": "assistant", "content": "길게 쓰"}),
        json!({"id": 5, "role": "user", "content": "짧게", "display_metadata": meta("0d9f0f0a6a534a0c8a5e0f3f1a6f1c11")}),
    ];
    let event = |seq: u64, kind: &str, payload: Value| json!({"type": kind, "seq": seq, "payload": payload});
    let log = |start: Value| {
        [
            event(1, "message.start", start),
            event(2, "message.interim", json!({"text": "먼저 볼게", "segment": 0, "already_streamed": true})),
            event(3, "tool.start", json!({"tool_id": "c", "name": "terminal"})),
            event(4, "tool.complete", json!({"tool_id": "c", "name": "terminal", "result": "{}"})),
        ]
    };
    let info = json!({"pending": [{"admission_id": "a", "input_id": "p", "status": "started", "text": "해 줘"}]});
    // A gateway from v1.1.1 on names the prompt in the start of the turn, an older one only in its list.
    for (start, info) in [
        (json!({"turn_id": "t", "user_submission_id": "p", "user_text": "해 줘"}), json!({})),
        (json!({"turn_id": "t"}), info),
    ] {
        let mut s = Shadow::default();
        s.load(rows.clone(), &json!({"running": true, "last_sequence": 4, "info": info}), &log(start));
        assert_eq!((s.tools().len(), s.texts()), (1, vec!["먼저 볼게", "길게 쓰"]));
        assert_eq!(users(&s).len(), 2);
    }
}

#[test]
fn a_message_of_another_client_is_there_when_its_turn_starts() {
    let start = |more: Value| {
        let mut p = json!({"turn_id": "t", "user_submission_id": "p"});
        p.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        json!({"type": "message.start", "seq": 5, "payload": p})
    };
    let user = |s: &Shadow| match &s.rows[..] {
        [Row { kind: RowKind::User(user), .. }] => user.clone(),
        other => panic!("{other:?}"),
    };
    let refs = json!(["@image:/srv/media/그림 1.png", "@file:`/srv/my file.pdf`"]);
    let sent = start(json!({"user_text": "이거 봐줘\n둘째 줄", "user_attachment_refs": refs}));
    let mut s = Shadow::default();
    s.apply(&sent);
    let shown = user(&s);
    assert_eq!((shown.text.as_str(), shown.delivery.clone()), ("이거 봐줘\n둘째 줄", Delivery::Sent));
    let chips: Vec<_> = shown.attachments.iter().map(|chip| (chip.name.as_str(), chip.image)).collect();
    assert_eq!(chips, [("그림 1.png", true), ("my file.pdf", false)]);

    // The list of waiting messages came first. It does not have the attachments.
    let mut s = Shadow::default();
    s.apply(&e(
        "session.info",
        json!({"pending": [{"admission_id": "a", "input_id": "p", "status": "started", "text": "이거 봐줘\n둘째 줄"}]}),
    ));
    s.apply(&sent);
    assert_eq!(user(&s), shown);
    // A skill stands there as the whole text that the model gets.
    let mut s = Shadow::default();
    s.apply(&e("session.info", json!({"pending": [{"admission_id": "a", "input_id": "p", "status": "started", "text": "# Skill\n아주 긴 글"}]})));
    s.apply(&start(json!({"user_text": "/skill 인자"})));
    assert_eq!(user(&s).text, "/skill 인자");

    // Our own message, one that is stored already, and one that the server keeps to itself.
    let mut s = Shadow::default();
    let changes = s.transcript.local_send("p", "내 말", vec![]);
    s.check(&changes);
    s.apply(&start(json!({"user_text": "내 말"})));
    assert_eq!(user(&s).text, "내 말");
    let mut s = Shadow::default();
    let stored = json!({"id": 1, "role": "user", "content": "같은 말"});
    s.load(vec![stored], &json!({"running": true}), &[start(json!({"user_text": "같은 말"}))]);
    assert_eq!(user(&s).text, "같은 말");
    let mut s = Shadow::default();
    s.apply(&start(json!({"user_text": "묶음", "user_prompt_deferred": true})));
    assert!(s.rows.is_empty());
}

#[test]
fn the_tasks_of_a_delegation_are_counted_until_all_are_done() {
    let ids = json!(["one", "two", "three"]);
    let result = json!({"status": "dispatched", "count": 3, "delegation_id": "d", "subagent_ids": ids}).to_string();
    let tasks = |s: &Shadow| s.transcript.tasks(s.tools()[0]).map(|t| [t.all, t.done, t.running, t.waiting]);
    let event = |kind: &str, id: &str, more: Value| {
        let mut p = json!({"subagent_id": id, "delegation_id": "d"});
        p.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        e(&format!("subagent.{kind}"), p)
    };
    let mut s = Shadow::default();
    s.apply(&e("message.start", json!({"turn_id": "t"})));
    s.apply(&e("tool.start", json!({"tool_id": "c", "name": "delegate_task"})));
    for id in ["one", "two", "three"] {
        s.apply(&event("spawn_requested", id, json!({"status": "queued"})));
    }
    assert_eq!(tasks(&s), None, "the call has not named them yet");
    s.apply(&event("start", "one", json!({"status": "running"})));
    s.apply(&event("start", "two", json!({})));
    s.apply(&e("tool.complete", json!({"tool_id": "c", "name": "delegate_task", "result": result})));
    assert_eq!(tasks(&s), Some([3, 0, 2, 1]));
    s.apply(&event("complete", "one", json!({"status": "completed"})));
    s.apply(&event("progress", "one", json!({})));
    s.apply(&event("complete", "three", json!({"status": "interrupted"})));
    assert_eq!(tasks(&s), Some([3, 2, 1, 0]));
    assert_eq!(s.transcript.open_tasks(), ["two"]);

    // Opened again: only the server knows. A task that it does not list any more is done.
    let call = json!({"id": 1, "role": "assistant", "tool_calls": [{"id": "c", "function": {"name": "delegate_task", "arguments": "{\"tasks\":[{\"goal\":\"하나\"},{\"goal\":\"둘\"},{\"goal\":\"셋\"}]}"}}]});
    let answer = json!({"id": 2, "role": "tool", "tool_call_id": "c", "content": result});
    s.load(vec![call, answer], &json!({"running": false}), &[]);
    assert_eq!(tasks(&s), None);
    assert_eq!(s.tools()[0].summary, "3 tasks: 하나 | 둘 | 셋");
    let asked = s.transcript.open_tasks();
    assert_eq!(asked, ["one", "two", "three"]);
    s.apply(&event("complete", "two", json!({})));
    let list = |rows: Value| json!({"subagents": rows});
    s.transcript.list_tasks(
        asked,
        &list(json!([
            {"subagent_id": "two", "status": "running", "started_at": 5.0},
            {"subagent_id": "three", "status": "queued", "started_at": null},
        ])),
    );
    assert_eq!(tasks(&s), Some([3, 2, 0, 1]));
    // A chat of Telegram gets no events about them. At the end of a turn the app asks again.
    let asked = s.transcript.open_tasks();
    assert_eq!(asked, ["three"]);
    s.transcript.list_tasks(asked.clone(), &list(json!([{"subagent_id": "three", "status": "running"}])));
    assert_eq!(tasks(&s), Some([3, 2, 1, 0]));
    s.transcript.list_tasks(asked, &list(json!([])));
    assert_eq!((tasks(&s), s.transcript.open_tasks().len()), (Some([3, 3, 0, 0]), 0));
    // One that began after the question is not over.
    let call = json!({"tool_id": "n", "name": "delegate_task"});
    s.apply(&e("message.start", json!({"turn_id": "u"})));
    s.apply(&e("tool.start", call.clone()));
    let result = json!({"subagent_ids": ["four", "five"]}).to_string();
    s.apply(&e("tool.complete", json!({"tool_id": "n", "name": "delegate_task", "result": result})));
    s.transcript.list_tasks(vec![], &list(json!([])));
    assert_eq!(s.transcript.tasks(s.tools()[1]), None);
}

#[test]
fn a_queued_message_moves_below_the_turn_it_waited_for() {
    let info = |running: bool, status: &str| {
        e(
            "session.info",
            json!({"running": running, "pending": [
            {"admission_id": "a2", "input_id": "s2", "status": status, "text": "next", "automation": false}]}),
        )
    };
    let mut s = Shadow::default();
    s.apply(&e("message.start", json!({"turn_id": "t1"})));
    s.apply(&e("message.delta", json!({"text": "one", "turn_id": "t1", "segment": 0, "offset": 0})));
    s.apply(&info(true, "queued"));
    s.apply(&e("tool.start", json!({"tool_id": "c1", "name": "terminal", "args": {"command": "ls"}})));
    s.apply(&info(true, "started"));
    assert!(
        matches!(&s.rows.last().unwrap().kind, RowKind::User(u) if u.text == "next" && u.delivery == Delivery::Sent)
    );
    assert_eq!(s.rows.len(), 3);

    // The turn went on before the server said that the message waits.
    let mut s = Shadow::default();
    s.apply(&e("message.start", json!({"turn_id": "t1"})));
    let changes = s.transcript.local_send("s2", "next", vec![]);
    s.check(&changes);
    s.apply(&e("tool.start", json!({"tool_id": "c1", "name": "terminal", "args": {"command": "ls"}})));
    s.apply(&info(true, "queued"));
    assert!(matches!(&s.rows[0].kind, RowKind::User(_)));
    s.apply(&info(true, "started"));
    assert!(matches!(&s.rows[1].kind, RowKind::User(u) if u.delivery == Delivery::Sent));
}

#[test]
fn waiting_messages_stay_below_the_turn_that_runs() {
    let waiting = |first: &str| {
        let row = |id: &str, status: &str| json!({"admission_id": id, "input_id": id, "status": status, "text": id});
        e("session.info", json!({"running": true, "pending": [row("one", first), row("two", "queued")]}))
    };
    let mut s = Shadow::default();
    let words = |s: &Shadow| -> Vec<String> {
        let word = |r: &Row| match &r.kind {
            RowKind::User(u) => u.text.clone(),
            RowKind::Text { markdown, .. } => format!("({markdown})"),
            other => format!("{:?}", std::mem::discriminant(other)),
        };
        s.rows.iter().map(word).collect()
    };
    s.apply(&e("message.start", json!({"turn_id": "t"})));
    s.apply(&waiting("queued"));
    s.apply(&e("message.delta", json!({"text": "답"})));
    let changes = s.transcript.local_steer("s", "방향");
    s.check(&changes);
    let changes = s.transcript.local_steered("s", None);
    s.check(&changes);
    s.apply(&e("message.interim", json!({"text": "답", "already_streamed": true, "segment": 0})));
    s.apply(&e("message.delta", json!({"text": "이어서", "segment": 1, "offset": 0})));
    assert_eq!(words(&s), ["(답)", "방향", "(이어서)", "one", "two"]);
    s.apply(&e("message.complete", json!({"status": "complete", "outcome": "completed", "text": "이어서"})));
    s.apply(&waiting("started"));
    s.apply(&e("message.start", json!({"turn_id": "u"})));
    s.apply(&e("message.delta", json!({"text": "둘째 답"})));
    assert_eq!(words(&s), ["(답)", "방향", "(이어서)", "one", "(둘째 답)", "two"]);

    // Another device steers the turn while a message waits here.
    let row = |id: &str, steer: bool| json!({"admission_id": id, "input_id": id, "status": "queued", "steering": steer, "text": id});
    s.apply(&e("session.info", json!({"pending": [row("two", false), row("steer", true)]})));
    s.apply(&e("tool.start", json!({"tool_id": "c", "name": "terminal"})));
    s.apply(&e("message.delta", json!({"text": "셋째 답"})));
    assert_eq!(words(&s)[5..], ["steer", &words(&s)[6], "(셋째 답)", "two"]);

    // The title of the running turn is stored and drawn. A message that waits below it does not hide that.
    let notice = json!({"id": 1, "role": "user", "display_kind": "process_complete", "content": "", "display_metadata": {"display_text": "빌드 끝"}});
    let snapshot = json!({"running": true, "last_sequence": 1, "info": {"pending": [row("two", false)]}});
    let start = json!({"type": "message.start", "seq": 1, "payload": {"turn_id": "v", "display_text": "빌드 끝"}});
    let mut s = Shadow::default();
    s.load(vec![notice], &snapshot, &[start]);
    assert_eq!(s.rows.len(), 2, "{:?}", s.rows);
}

#[test]
fn a_repeated_final_answer_is_one_row() {
    let turn = |steps: &[Value], complete: Value| {
        let mut s = Shadow::default();
        s.apply(&e("message.start", json!({"turn_id": "t"})));
        for step in steps {
            s.apply(step);
        }
        let mut end = json!({"status": "complete", "outcome": "completed"});
        end.as_object_mut().unwrap().extend(complete.as_object().unwrap().clone());
        s.apply(&e("message.complete", end));
        s.texts().iter().map(|text| text.to_string()).collect::<Vec<_>>()
    };
    let said = e("message.delta", json!({"text": "저장했어", "segment": 0, "offset": 0}));
    let sealed = e("message.interim", json!({"text": "저장했어", "already_streamed": true, "segment": 0}));
    let tool = e("tool.start", json!({"tool_id": "c", "name": "memory"}));
    let before_tool = [said.clone(), sealed.clone(), tool.clone()];

    let reused = json!({"text": "저장했어", "response_reused": true, "response_previewed": true});
    assert_eq!(turn(&before_tool, reused), ["저장했어"]);
    // Without the mark the agent has said it twice.
    assert_eq!(turn(&before_tool, json!({"text": "저장했어"})), ["저장했어", "저장했어"]);
    // Shown as a step and then taken as the final answer, with other words.
    let previewed = json!({"text": "정리해서 저장했어", "response_previewed": true});
    assert_eq!(turn(&[said.clone(), sealed.clone()], previewed.clone()), ["정리해서 저장했어"]);
    assert_eq!(turn(&before_tool, previewed), ["저장했어", "정리해서 저장했어"]);
    // A plugin has rewritten the streamed text.
    let transformed = json!({"text": "메모로 저장했어", "response_transformed": true});
    assert_eq!(turn(&[said, sealed], transformed.clone()), ["메모로 저장했어"]);
    let streamed = e("message.delta", json!({"text": "[이름]에게 저장했어"}));
    assert_eq!(turn(&[streamed], transformed), ["메모로 저장했어"]);
}

#[test]
fn several_picks_of_one_question_are_all_shown() {
    let responses = json!([
        {"question": "테마는?", "status": "answered", "user_response": ["밝게", "시스템"]},
        {"question": "언어는?", "status": "answered", "user_response": "Rust"},
        {"question": "더 있어?", "status": "skipped", "user_response": null},
    ]);
    let mut s = Shadow::default();
    s.apply(&e("message.start", json!({"turn_id": "t"})));
    let result = json!({"responses": responses, "outcome": "submitted"}).to_string();
    s.apply(&e("tool.complete", json!({"tool_id": "c", "name": "clarify", "result": result})));
    assert_eq!(
        s.tools()[0].detail,
        ToolDetail::Text("테마는?\n밝게, 시스템\n\n언어는?\nRust\n\n더 있어?\nskipped".into())
    );
}

#[test]
fn a_subagent_that_failed_shows_what_it_left() {
    let body = |tail: &str| {
        let content = format!("[ASYNC DELEGATION BATCH COMPLETE — d1]\nFor the model.\n\n{tail}");
        let mut s = Shadow::default();
        let title = json!({"display_text": "Subagent Task Failed"});
        let row = json!({"id": 1, "role": "user", "display_kind": "async_delegation_complete", "content": content, "display_metadata": title});
        s.load(vec![row], &Value::Null, &[]);
        let RowKind::Notice { body, .. } = &s.rows[0].kind else { panic!("{:?}", s.rows) };
        body.clone().unwrap_or_default()
    };
    assert_eq!(body("--- ✓ TASK 1/1: 인사  (status=completed) ---\n안녕"), "안녕");
    let failed = "--- ✗ TASK 1/2: 조사 --- 둘  (status=failed, 3s) ---\n(failed: 끊김)\nPartial output:\n절반";
    assert_eq!(body(failed), "(failed: 끊김)\nPartial output:\n절반");
    let done = "\n\n--- ✓ TASK 2/2: 정리  (status=completed) ---\n끝";
    assert!(body(&format!("{failed}{done}")).starts_with("(failed: 끊김)"), "the first task must not be left out");
    assert_eq!(body("--- ⚠ TASK 1/1: 긴 일  (status=completed, TRUNCATED) ---\n중간까지"), "중간까지");
    assert_eq!(body("--- ERROR ---\nThe batch did not complete"), "The batch did not complete");
    assert!(body("Task: 조사\nStatus: failed").ends_with("Status: failed"));
}

#[test]
fn attachments_of_other_clients_keep_their_whole_names() {
    let user = |content: &str| {
        let mut s = Shadow::default();
        s.load(vec![json!({"id": 1, "role": "user", "content": content})], &Value::Null, &[]);
        let RowKind::User(user) = &s.rows[0].kind else { panic!("{:?}", s.rows) };
        user.clone()
    };
    let chip =
        |name: &str, reference: &str, image| AttachmentChip { name: name.into(), reference: reference.into(), image };

    // The path of a picture is asked for as it is.
    let row = user("이거 봐\n@image:`/srv/Screenshot (1).png`");
    assert_eq!(row.attachments, [chip("Screenshot (1).png", "/srv/Screenshot (1).png", true)]);
    assert_eq!(row.text, "이거 봐");
    let old = user("@image:C:\\Users\\John Doe\\photo.png");
    assert_eq!(old.attachments[0].name, "photo.png");

    // A file is named to the server again, so it keeps the quotes.
    let row = user("@file:`up/최종 보고서 (1).pdf`\n@file:\"b`c.md\":3-9\n@file:notes.md\n\n요약해 줘");
    let files = [
        chip("최종 보고서 (1).pdf", "`up/최종 보고서 (1).pdf`", false),
        chip("b`c.md", "\"b`c.md\":3-9", false),
        chip("notes.md", "notes.md", false),
    ];
    assert_eq!(row.attachments, files);
    assert_eq!(row.text, "요약해 줘");
    let voice = user("들어 봐\nMEDIA:/srv/voice note.ogg");
    assert_eq!(voice.attachments, [chip("voice note.ogg", "`/srv/voice note.ogg`", false)]);

    // A file named in a sentence is not an attachment.
    let row = user("@file:src/main.rs 이 파일 설명해 줘");
    assert_eq!(row.text, "@file:src/main.rs 이 파일 설명해 줘");
    assert!(row.attachments.is_empty());
}

#[test]
fn an_approval_without_a_command_shows_its_description() {
    let mut s = Shadow::default();
    s.apply(&e(
        "approval.request",
        json!({"kind": "access", "prompt_id": "p1", "description": "Read ~/Documents",
        "choices": ["once", "deny"], "execution_generation": 1}),
    ));
    assert!(matches!(&s.transcript.prompts()[0].kind,
        PromptKind::Approval { command, description, choices, .. } if command.is_empty() && description == "Read ~/Documents" && choices.len() == 2));
}

#[test]
fn an_approval_for_several_jobs_lists_them() {
    let mut s = Shadow::default();
    let jobs = json!([{"index": 1, "name": "아침 브리핑", "summary": "\"아침 브리핑\" (every day at 08:00): 뉴스 요약"},
        {"index": 2, "name": "백업", "summary": "\"백업\" (every Monday): 폴더 백업"}]);
    let card = json!({"kind": "approval", "approval_kind": "schedule", "prompt_id": "p1", "command": "<cronjob_manage>",
        "description": "Schedule these 2 jobs:", "jobs": jobs, "choices": ["once", "deny"], "execution_generation": 1});
    s.apply(&e("approval.request", card));
    let PromptKind::Approval { jobs, .. } = &s.transcript.prompts()[0].kind else { panic!() };
    assert_eq!(
        jobs.iter().map(|job| (job.index, job.name.as_str())).collect::<Vec<_>>(),
        [(1, "아침 브리핑"), (2, "백업")]
    );
    assert!(jobs[1].summary.ends_with("폴더 백업"));
}

#[test]
fn steps_that_are_stored_already_are_not_drawn_again() {
    let lines = fixture("approval-restore-two-clients");
    let at = lines.iter().position(|l| l["frame"]["result"]["messages"][1].is_object()).unwrap();
    let snapshot = &lines[at]["frame"]["result"];
    let mut stored = snapshot["messages"].as_array().unwrap().clone();
    for row in &mut stored {
        row["id"] = row["row_id"].clone();
    }
    let log: Vec<Value> = lines[..at].iter().filter(|l| l["conn"] != "second").filter_map(event).cloned().collect();
    for from in [0, log.iter().position(|e| e["type"] == "message.delta").unwrap() + 1] {
        let mut s = Shadow::default();
        s.load(stored.clone(), snapshot, &log[from..]);
        assert_eq!(s.texts(), ["도구를 실행할게."]);
        assert_eq!(s.tools().len(), 1);
        assert_eq!(s.tools()[0].status, ToolStatus::Running);
        assert_eq!(s.transcript.prompts().len(), 1);
        for e in lines[at..].iter().filter(|l| l["conn"] != "second").filter_map(event) {
            s.apply(e);
        }
        assert!(!s.transcript.running());
        assert_eq!(s.tools().len(), 1, "the stored call gets its result");
        assert_ne!(s.tools()[0].status, ToolStatus::Running);
        assert_eq!(s.texts().len(), 2, "{:?}", s.texts());
    }
}

#[test]
fn an_answer_that_is_stored_before_its_turn_ends_is_drawn_once() {
    let call = json!([{"id": "c1", "function": {"name": "cronjob_manage", "arguments": "{}"}}]);
    let stored = vec![
        json!({"id": 1, "role": "user", "content": "매일 알려 줘"}),
        json!({"id": 2, "role": "assistant", "content": "", "tool_calls": call}),
        json!({"id": 3, "role": "tool", "tool_call_id": "c1", "content": "ok"}),
        json!({"id": 4, "role": "assistant", "content": "예약할게.\n"}),
    ];
    let mut log = vec![
        e("message.start", json!({"turn_id": "t"})),
        e("tool.start", json!({"tool_id": "c1", "name": "cronjob_manage"})),
        e("tool.complete", json!({"tool_id": "c1", "result": "ok"})),
        e("reasoning.delta", json!({"text": "다 됐다"})),
        e("message.delta", json!({"segment": 0, "offset": 0, "text": "예약"})),
        e("message.delta", json!({"segment": 0, "offset": 2, "text": "할게."})),
        e("approval.request", json!({"prompt_id": "p1", "approval_kind": "schedule", "choices": ["once", "deny"]})),
    ];
    for (seq, e) in (1..).zip(&mut log) {
        e["seq"] = json!(seq);
    }
    let snapshot = json!({"running": true, "last_sequence": log.len()});
    let mut end = e("message.complete", json!({"status": "complete", "text": "예약할게.", "reasoning": "다 됐다"}));
    end["seq"] = json!(log.len() + 1);
    // From the start of the turn, and from the middle of the answer. The server repeats the last reasoning of
    // the turn at its end, also when it belongs to an earlier step.
    for (from, thought) in [(0, 3), (0, 1), (5, 3)] {
        let mut stored = stored.clone();
        stored[thought]["reasoning"] = json!("다 됐다");
        let mut s = Shadow::default();
        s.load(stored.clone(), &snapshot, &log[from..]);
        assert_eq!(s.texts().len(), 1, "{:?}", s.texts());
        assert_eq!(s.transcript.prompts().len(), 1);
        let count = s.rows.len();
        s.apply(&end);
        assert_eq!(s.rows.len(), count, "{:?}", s.rows);
    }

    // The same words before the answer is stored are still news.
    let mut s = Shadow::default();
    s.load(stored[..3].to_vec(), &snapshot, &log);
    assert_eq!(s.texts(), ["예약할게."]);
}

#[test]
fn steps_that_say_the_same_words_are_told_apart() {
    let call = |id: &str| json!([{"id": id, "function": {"name": "terminal", "arguments": "{\"command\":\"ls\"}"}}]);
    let step = |n: i64| {
        let id = format!("c{n}");
        [
            json!({"id": n * 2, "role": "assistant", "content": "다시 볼게", "tool_calls": call(&id)}),
            json!({"id": n * 2 + 1, "role": "tool", "tool_call_id": id, "content": "ok"}),
        ]
    };
    let user = json!({"id": 1, "role": "user", "content": "확인해 줘"});
    let tool = |id: &str| {
        [
            e("tool.start", json!({"tool_id": id, "name": "terminal"})),
            e("tool.complete", json!({"tool_id": id, "result": "ok"})),
        ]
    };
    let delta = |segment: u64, offset: u64, text: &str| {
        e("message.delta", json!({"segment": segment, "offset": offset, "text": text}))
    };
    let interim =
        |segment: u64| e("message.interim", json!({"text": "다시 볼게", "already_streamed": true, "segment": segment}));
    let start = e("message.start", json!({"turn_id": "t"}));
    let load = |stored: &[Value], log: Vec<Value>| {
        let mut s = Shadow::default();
        let rows = [std::slice::from_ref(&user), stored].concat();
        let log: Vec<_> = (1..)
            .zip(log)
            .map(|(seq, mut e)| {
                e["seq"] = json!(seq);
                e
            })
            .collect();
        s.load(rows, &json!({"running": true, "last_sequence": log.len()}), &log);
        s
    };

    // The second step runs and is not stored yet.
    let log = [
        vec![start.clone(), delta(0, 0, "다시 볼게"), interim(0)],
        tool("c1").to_vec(),
        vec![delta(1, 0, "다시 볼게"), interim(1)],
        tool("c2")[..1].to_vec(),
    ];
    let s = load(&step(1), log.concat());
    assert_eq!(s.texts(), ["다시 볼게", "다시 볼게"]);
    assert_eq!(s.tools().len(), 2);

    // The server seals the same words only once, so the third step goes on in the segment of the second.
    let log = [
        vec![start, delta(0, 0, "다시 볼게"), interim(0)],
        tool("c1").to_vec(),
        vec![delta(1, 0, "다시 볼게")],
        tool("c2").to_vec(),
        vec![delta(1, 5, "끝")],
    ];
    let s = load(&[step(1), step(2)].concat(), log.concat());
    assert_eq!(s.texts(), ["다시 볼게", "다시 볼게", "끝"]);
}

#[test]
fn what_the_server_could_not_store_stays_in_its_place() {
    let user = |id: i64, submission: &str, text: &str| json!({"id": id, "role": "user", "content": text, "display_metadata": {"submission_id": submission}});
    let first = vec![user(1, "a", "첫 질문"), json!({"id": 2, "role": "assistant", "content": "첫 답"})];
    let mut s = Shadow::default();
    s.load(first.clone(), &json!({"last_sequence": 1}), &[]);
    let ask = |s: &mut Shadow, seq: u64, id: &str, complete: Value| {
        let changes = s.transcript.local_send(id, format!("질문 {id}"), vec![]);
        s.check(&changes);
        let pending = json!([{"admission_id": id, "input_id": id, "status": "started", "text": format!("질문 {id}")}]);
        s.apply(&json!({"type": "session.info", "seq": seq, "payload": {"pending": pending, "running": true}}));
        s.apply(&json!({"type": "message.start", "seq": seq + 1, "admission_id": id, "payload": {"turn_id": id}}));
        s.apply(&json!({"type": "message.delta", "seq": seq + 2, "payload": {"text": format!("답 {id}")}}));
        s.apply(&json!({"type": "message.complete", "seq": seq + 3, "payload": complete}));
    };
    let words = |s: &Shadow| -> Vec<String> {
        let word = |r: &Row| match &r.kind {
            RowKind::User(u) => u.text.clone(),
            RowKind::Text { markdown, .. } => markdown.clone(),
            RowKind::Notice { title, .. } => format!("({title})"),
            RowKind::Error(e) => format!("!{}", e.message),
            other => format!("{other:?}"),
        };
        s.rows.iter().map(word).collect()
    };

    // The disk was full: only the event has the answer.
    let full = json!({"status": "complete", "outcome": "completed", "text": "답 b", "warning": "디스크가 가득 찼어요",
                      "unsaved": "disk_full"});
    ask(&mut s, 2, "b", full);
    let kept = ["첫 질문", "첫 답", "질문 b", "답 b", "(디스크가 가득 찼어요)"];
    assert_eq!(words(&s), kept);
    s.reconcile(first.clone());
    assert_eq!(words(&s), kept);

    // Too long for the model: nothing of it is stored, not even the question.
    ask(&mut s, 10, "c", json!({"status": "error", "outcome": "failed", "text": "너무 길어요"}));
    s.reconcile(first.clone());
    let kept = [&kept[..], &["질문 c", "답 c", "!너무 길어요"]].concat();
    assert_eq!(words(&s), kept);

    // The next turn works and comes after them.
    ask(&mut s, 20, "d", json!({"status": "complete", "outcome": "completed", "text": "답 d"}));
    let stored =
        [first.clone(), vec![user(3, "d", "질문 d"), json!({"id": 4, "role": "assistant", "content": "답 d"})]];
    s.reconcile(stored.concat());
    assert_eq!(words(&s), [&kept[..], &["질문 d", "답 d"]].concat());

    // Reading everything again keeps them, a rewind to before their place does not.
    s.load(stored.concat(), &Value::Null, &[]);
    assert_eq!(words(&s), [&kept[..], &["질문 d", "답 d"]].concat());
    s.load(vec![], &Value::Null, &[]);
    assert!(s.rows.is_empty());
}

#[test]
fn an_answer_the_server_could_not_store_stays_even_in_a_new_chat() {
    // The store was locked at the end: the question and the step are stored, the answer is not.
    let mut s = Shadow::default();
    s.apply(&e("message.start", json!({"turn_id": "t"})));
    s.apply(&e("message.interim", json!({"text": "볼게", "already_streamed": false, "segment": 0})));
    s.apply(&e("tool.start", json!({"tool_id": "c", "name": "terminal", "args": {"command": "ls"}})));
    s.apply(&e("tool.complete", json!({"tool_id": "c", "result": "{\"output\":\"a\",\"exit_code\":0}"})));
    s.apply(&e("message.delta", json!({"text": "다 봤어", "segment": 1, "offset": 0})));
    let end = json!({"status": "complete", "outcome": "completed", "text": "다 봤어", "unsaved": "locked", "warning": "저장 못 함"});
    s.apply(&e("message.complete", end));
    let call = json!([{"id": "c", "function": {"name": "terminal", "arguments": "{\"command\":\"ls\"}"}}]);
    s.reconcile(vec![
        json!({"id": 1, "role": "assistant", "content": "볼게", "display_commentary": ["먼저"], "tool_calls": call}),
        json!({"id": 2, "role": "tool", "tool_call_id": "c", "content": "{\"output\":\"a\",\"exit_code\":0}"}),
    ]);
    assert_eq!(s.texts(), ["먼저", "볼게", "다 봤어"], "stored commentary must not take the place of the answer");
    assert!(matches!(&s.rows.last().unwrap().kind, RowKind::Notice { title, .. } if title == "저장 못 함"));

    // Nothing at all is stored: the message can be sent again from what is on the screen.
    let mut s = Shadow::default();
    let changes = s.transcript.local_send("a", "질문", vec![]);
    s.check(&changes);
    s.apply(&e(
        "session.info",
        json!({"running": true, "pending": [{"input_id": "a", "status": "started", "text": "질문"}]}),
    ));
    s.apply(&e("message.start", json!({"turn_id": "t"})));
    s.apply(&e("message.complete", json!({"status": "error", "outcome": "failed", "text": "실패"})));
    assert!(s.reconcile(vec![]).is_empty());
    assert!(s.transcript.is_unsaved(s.rows[0].id));
    let before = s.rows.clone();
    s.load(vec![], &Value::Null, &[]);
    assert_eq!(s.rows, before);
}

#[test]
fn rows_that_are_stored_later_are_not_drawn_twice() {
    let user = |id: i64, submission: &str| json!({"id": id, "role": "user", "content": "질문", "display_metadata": {"submission_id": submission}});
    let answer = |id: i64, text: &str| json!({"id": id, "role": "assistant", "content": text});
    let ask = |s: &mut Shadow, id: &str, complete: Value| {
        let changes = s.transcript.local_send(id, "질문", vec![]);
        s.check(&changes);
        let pending = json!([{"admission_id": id, "input_id": id, "status": "started", "text": "질문"}]);
        s.apply(&e("session.info", json!({"pending": pending, "running": true})));
        s.apply(&e("message.start", json!({"turn_id": id})));
        s.apply(&e("message.complete", complete));
    };
    let words = |s: &Shadow| -> Vec<String> {
        let word = |r: &Row| match &r.kind {
            RowKind::User(u) => u.submission_id.clone().unwrap(),
            RowKind::Text { markdown, .. } => markdown.clone(),
            RowKind::Notice { title, .. } => format!("({title})"),
            other => format!("{other:?}"),
        };
        s.rows.iter().map(word).collect()
    };
    let unsaved = json!({"status": "complete", "text": "첫 답", "unsaved": "locked", "warning": "저장 못 함"});
    let saved = json!({"status": "complete", "text": "둘째 답"});

    // The question was stored at the start of its turn, or nothing of the turn was.
    for first in [vec![user(1, "a")], vec![]] {
        let mut s = Shadow::default();
        ask(&mut s, "a", unsaved.clone());
        s.reconcile(first);
        assert_eq!(words(&s), ["a", "첫 답", "(저장 못 함)"]);
        // The next turn is stored, and the server writes the rest of the first one with it.
        ask(&mut s, "b", saved.clone());
        let all = vec![user(1, "a"), answer(2, "첫 답\n"), user(3, "b"), answer(4, "둘째 답")];
        s.reconcile(all.clone());
        let once = ["a", "첫 답\n", "(저장 못 함)", "b", "둘째 답"];
        assert_eq!(words(&s), once);
        s.load(all, &Value::Null, &[]);
        assert_eq!(words(&s), once);
    }

    // The next turn is stored without the first one. The same question is another message.
    let mut s = Shadow::default();
    ask(&mut s, "a", unsaved);
    s.reconcile(vec![]);
    ask(&mut s, "b", saved);
    s.reconcile(vec![user(3, "b"), answer(4, "둘째 답")]);
    assert_eq!(words(&s), ["a", "첫 답", "(저장 못 함)", "b", "둘째 답"]);
}

#[test]
fn an_answer_that_is_not_stored_outlives_a_load_without_a_reconcile() {
    let row = |id: i64, role: &str, text: &str| json!({"id": id, "role": role, "content": text});
    let first = vec![row(1, "user", "첫 질문"), row(2, "assistant", "첫 답")];
    let turn = |s: &mut Shadow, persisted: Value| {
        let changes = s.transcript.local_send("b", "질문", vec![]);
        s.check(&changes);
        let pending = json!([{"admission_id": "b", "input_id": "b", "status": "started", "text": "질문"}]);
        s.apply(&json!({"type": "session.info", "seq": 1, "payload": {"pending": pending, "running": true}}));
        s.apply(&json!({"type": "message.start", "seq": 2, "payload": {"turn_id": "b"}}));
        let end = json!({"status": "complete", "text": "답", "unsaved": "locked", "warning": "저장 못 함", "persisted_turn": persisted});
        s.apply(&json!({"type": "message.complete", "seq": 3, "payload": end}));
        s.apply(&json!({"type": "btw.complete", "seq": 4, "payload": {"question": "몇 시야?", "text": "세 시"}}));
    };
    let persisted = json!({"submission_id": "b", "complete": true, "user_row_id": 3});
    let mut question = row(3, "user", "질문");
    question["display_metadata"] = json!({"submission_id": "b"});
    let stored = [first.clone(), vec![question]].concat();

    // The rows could not be read after the turn, so everything is loaded again. The log of the server still
    // has the last turn and what came after it.
    let mut s = Shadow::default();
    s.load(first.clone(), &Value::Null, &[]);
    turn(&mut s, persisted.clone());
    let before: Vec<_> = s.rows.iter().map(|r| r.kind.clone()).collect();
    assert_eq!(before.len(), 6);
    let log = [
        json!({"type": "message.start", "seq": 2, "payload": {"turn_id": "b"}}),
        json!({"type": "message.complete", "seq": 3, "payload": {"status": "complete", "text": "답"}}),
        json!({"type": "btw.complete", "seq": 4, "payload": {"question": "몇 시야?", "text": "세 시"}}),
    ];
    s.load(stored.clone(), &json!({"running": false, "last_sequence": 4}), &log);
    assert_eq!(s.rows.iter().map(|r| r.kind.clone()).collect::<Vec<_>>(), before);
    assert!(s.reconcile(stored).is_empty());

    // A question was taken back: what followed it goes with it.
    let mut s = Shadow::default();
    s.load(first.clone(), &Value::Null, &[]);
    turn(&mut s, persisted);
    s.load(first, &Value::Null, &[]);
    assert_eq!(s.rows.len(), 2);
    let mut s = Shadow::default();
    s.apply(&e("message.start", json!({"turn_id": "a"})));
    s.apply(&e("message.complete", json!({"status": "complete", "text": "첫 답"})));
    s.reconcile(vec![row(2, "assistant", "첫 답")]);
    turn(&mut s, Value::Null);
    s.load(vec![], &Value::Null, &[]);
    assert_eq!(s.rows.len(), 0, "{:?}", s.rows);

    // The same error again is news.
    let mut s = Shadow::default();
    for seq in 1..3 {
        s.apply(&json!({"type": "error", "seq": seq, "payload": {"message": "끊김"}}));
        s.load(vec![], &json!({"last_sequence": seq}), &[]);
        assert_eq!(s.rows.len(), seq);
    }
}

#[test]
fn a_stored_notice_does_not_take_the_place_of_a_side_answer() {
    let mut s = Shadow::default();
    s.load(vec![json!({"id": 1, "role": "user", "content": "시작"})], &Value::Null, &[]);
    s.apply(&e("btw.complete", json!({"question": "몇 시야?", "text": "세 시"})));
    s.apply(&e("message.start", json!({"turn_id": "t"})));
    s.apply(&e("message.complete", json!({"status": "complete", "outcome": "completed", "text": "끝"})));
    s.reconcile(vec![
        json!({"id": 1, "role": "user", "content": "시작"}),
        json!({"id": 2, "role": "user", "display_kind": "model_switch", "content": "", "display_metadata": {"display_text": "모델 변경"}}),
        json!({"id": 3, "role": "assistant", "content": "끝"}),
    ]);
    let notices = s.rows.iter().filter_map(|r| match &r.kind {
        RowKind::Notice { title, .. } => Some(title.as_str()),
        _ => None,
    });
    let notices: HashSet<_> = notices.collect();
    assert_eq!(notices, HashSet::from(["몇 시야?", "모델 변경"]));
}

#[test]
fn a_page_after_a_very_long_turn_does_not_reach_the_known_rows() {
    let row =
        |id: i64| json!({"id": id, "role": if id == 1 { "user" } else { "assistant" }, "content": format!("{id}")});
    let mut s = Shadow::default();
    assert!(s.transcript.is_fresh());
    s.load((1..=3).map(row).collect(), &Value::Null, &[]);
    assert!(s.transcript.overlaps(&(3..=9).map(row).collect::<Vec<_>>()));
    assert!(!s.transcript.overlaps(&(5..=9).map(row).collect::<Vec<_>>()));
    assert_eq!(s.transcript.user_rows(), HashSet::from([1]));
}

#[test]
fn a_message_is_delivered_or_can_be_taken_back() {
    let mut s = Shadow::default();
    let changes = s.transcript.local_send("a", "하나", vec![]);
    s.check(&changes);
    assert!(!s.transcript.delivered("a"));
    let changes = s.transcript.local_failed("a", "끊김");
    s.check(&changes);
    let pending = json!([{"admission_id": "x", "input_id": "a", "status": "queued", "text": "하나"}]);
    s.apply(&json!({"type": "session.info", "seq": 1, "payload": {"pending": pending}}));
    assert!(s.transcript.delivered("a"), "the server has it although the answer to the request was lost");
    assert!(s.transcript.local_remove("a").is_empty());
    let changes = s.transcript.local_send("b", "둘", vec![]);
    s.check(&changes);
    let changes = s.transcript.local_remove("b");
    s.check(&changes);
    assert_eq!(s.rows.len(), 1);
}

/// The window draws an answer from its markdown and whether it still grows.
#[test]
fn an_answer_with_files_looks_the_same_live_and_loaded() {
    let answer = "앞 글\nMEDIA:/tmp/그림 1.png\n뒤 글\n\n- MEDIA:`/tmp/표 (최종).xlsx`\n\n```\nMEDIA:/tmp/a.png\n```\n끝 MEDIA:/tmp/b.pdf";
    let drawn = |s: &Shadow| -> Vec<String> {
        let rows = s.rows.iter().filter_map(|row| match &row.kind {
            RowKind::Text { markdown, streaming } => Some(with_media(markdown, *streaming).into_owned()),
            _ => None,
        });
        rows.collect()
    };
    let mut live = Shadow::default();
    live.apply(&e("message.start", json!({})));
    let mut offset = 0;
    let mut asked = HashSet::new();
    for c in answer.chars() {
        live.apply(&e("message.delta", json!({"segment": 0, "offset": offset, "text": c})));
        offset += c.len_utf16();
        asked.extend(addresses(&drawn(&live)[0]));
    }
    live.apply(&e("message.complete", json!({"outcome": "completed", "text": answer})));
    assert_eq!(live.texts(), [answer], "the copy button takes the words of the agent");

    let mut loaded = Shadow::default();
    loaded.load(
        vec![
            json!({"id": 1, "role": "user", "content": "?"}),
            json!({"id": 2, "role": "assistant", "content": answer}),
        ],
        &Value::Null,
        &[],
    );
    assert_eq!(drawn(&live), drawn(&loaded));
    let files = addresses(&drawn(&loaded)[0]);
    assert_eq!(files, ["/tmp/그림 1.png", "/tmp/표 (최종).xlsx", "/tmp/b.pdf"]);
    // The last line had no end before the answer had one.
    assert_eq!(asked, HashSet::from([files[0].clone(), files[1].clone()]), "half a path was asked for");
}

fn addresses(markdown: &str) -> Vec<String> {
    let links = markdown.split("![](").skip(1).map(|link| link.split(')').next().unwrap());
    links.map(|address| media(address).unwrap().0.reference).collect()
}
