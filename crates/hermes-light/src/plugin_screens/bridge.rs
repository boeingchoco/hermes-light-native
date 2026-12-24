use super::*;
use hermes_client::screen::{ReadMethod, Rest};
use hermes_plugin_host::Call;
use serde_json::Value;
use std::time::Instant;

pub(crate) struct Action {
    pub row: usize,
    pub generation: u64,
    pub id: u32,
    pub name: String,
    pub kind: Kind,
}

pub(crate) enum Kind {
    Composer(composer::Request),
    /// It wanted to write something of which the user would not have seen all.
    Hidden,
    Notify(String),
    External(String),
}

impl EventEmitter<Action> for Screens {}

impl Screens {
    pub(crate) fn alive(&self, i: usize, generation: u64) -> bool {
        self.rows.get(i).is_some_and(|r| r.worker.is_some() && !r.stopped && r.generation == generation)
    }

    pub(crate) fn respond(&mut self, i: usize, generation: u64, id: u32, answer: Option<Value>) {
        if self.alive(i, generation) {
            self.rows[i].calls.remove(&id);
            self.rows[i].send(Event::Reply { id, ok: answer.is_some(), value: answer.unwrap_or_default() })
        }
    }
    pub(crate) fn signal(&mut self, kind: &str) {
        if policy::event_allowed(kind) {
            for row in &mut self.rows {
                if row.listens.iter().any(|v| v == kind) {
                    row.send(Event::Signal { value: kind.into() })
                }
            }
        }
    }
    pub(super) fn handle(&mut self, i: usize, call: Call, click: &mut Option<Instant>, cx: &mut Context<Self>) {
        let row = &mut self.rows[i];
        let generation = row.generation;
        let Call { id, op, args } = call;
        let name = row.item.name.clone();
        let action = |kind| Action { row: i, id, name: name.clone(), generation, kind };
        if row.calls.len() >= 4 || row.calls.contains_key(&id) || !row.rate.accept(Instant::now()) {
            self.respond(i, generation, id, None);
            return;
        }
        match op.as_str() {
            "composer" if self.route.is_none() && policy::take_click(click) => {
                if let Some(request) = composer::Request::parse(&args) {
                    cx.emit(action(Kind::Composer(request)));
                    return;
                }
                if args["text"].as_str().is_some_and(|text| !policy::all_visible(&composer::lines(text))) {
                    cx.emit(action(Kind::Hidden));
                }
            }
            "openExternal" if policy::take_click(click) => {
                if let Some(url) = args["url"].as_str().and_then(policy::external) {
                    cx.emit(action(Kind::External(url)));
                    return;
                }
            }
            "writeClipboard" if policy::take_click(click) => {
                if let Some(text) = args["text"].as_str().and_then(policy::clipboard) {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                    self.respond(i, generation, id, Some(json!(true)));
                    return;
                }
            }
            "notify" => {
                if let Some(text) = args["text"].as_str().filter(|s| s.len() <= 1024) {
                    cx.emit(action(Kind::Notify(text.into())));
                    self.respond(i, generation, id, Some(json!(true)));
                    return;
                }
            }
            "rest" | "request" | "requestProfile" => {
                let client = self.server.read(cx).client.clone();
                let profile = self.profile.clone();
                let task = cx.spawn(async move |this, cx| {
                    let result = async {
                        if op == "rest" {
                            let request = Rest::parse(args["options"].clone())?;
                            client.plugin_rest(&name, &profile, args["path"].as_str()?, request).await.ok()
                        } else {
                            if op == "requestProfile" && !policy::same_profile(&profile, &args["target"]) {
                                return None;
                            }
                            if !args["params"].as_object()?.is_empty() {
                                return None;
                            }
                            let method = ReadMethod::parse(args["method"].as_str()?)?;
                            client.plugin_read(&profile, method).await.ok()
                        }
                    }
                    .await
                    .filter(|value| value.to_string().len() <= 256 << 10);
                    let _ = this.update(cx, |s, _| s.respond(i, generation, id, result));
                });
                row.calls.insert(id, task);
                return;
            }
            _ => {}
        }
        self.respond(i, generation, id, None)
    }
}
