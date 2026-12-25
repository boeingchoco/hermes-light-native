//! Typed calls. Everything here only combines [`Client::call_within`] and the REST helpers, so it
//! runs on any executor.

use crate::client::{Client, USUAL};
use crate::error::{Error, Result};
use crate::model::{Activity, ApprovalChoice, Prompt, PromptKind, Question, SessionKey, SessionSummary};
use crate::rpc::{Command, with_profile};
use crate::wire::{
    INTERNAL, MESSAGING, applied, config_params, data_url, encode, integer, is_listed, is_request, list, merge, models,
    optional, plain, profile, required, rows, session_path, sidebar, slash_catalog, slash_result, strings,
    submit_params, summary, text, to_receipt, with_session,
};
use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use reqwest::Method;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::{Duration, Instant};
use url::form_urlencoded::Serializer;
use uuid::Uuid;

const PAGE: u32 = 120;
/// Uploads go through the live socket as base64 and would hold up the reply for too long.
const MAX_UPLOAD: usize = 25 << 20;
/// Of a picture that is shown without being asked for.
const MAX_PICTURE: usize = 64 << 20;
const MAX_TITLE: usize = 100;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Profile {
    pub name: String,
    pub label: String,
    pub is_default: bool,
    pub model: Option<String>,
    pub provider: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SidebarQuery {
    /// A profile name, or `all`.
    pub profile: String,
    /// 50, then 50 more for each "load more".
    pub recents_limit: u32,
    /// Answer with the list even when it did not change.
    pub force: bool,
}

impl SidebarQuery {
    pub fn new(profile: impl Into<String>) -> Self {
        SidebarQuery { profile: profile.into(), recents_limit: 50, force: false }
    }
}

/// `None` in a part means that the server could not read it: keep the old rows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sidebar {
    pub recents: Option<Vec<SessionSummary>>,
    pub messaging: Option<Vec<SessionSummary>>,
    pub cron: Option<Vec<SessionSummary>>,
    pub has_more: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SearchHit {
    pub session: SessionSummary,
    /// `>>>` and `<<<` surround the hit.
    pub snippet: String,
    /// Who wrote the message with the hit.
    pub role: Option<String>,
}

/// The answer of subscribing to a chat.
#[derive(Clone, Debug)]
pub struct Opened {
    /// May differ from the id that was asked for: adopt it.
    pub key: SessionKey,
    pub snapshot: Value,
    /// Events of the running turn so far; empty when nothing runs.
    pub replay: Vec<Value>,
    /// Session events up to this `seq` are contained in the snapshot and the replay.
    pub last_seq: u64,
}

/// The server takes these as pictures. Everything else is a file.
pub fn is_picture(mime: &str) -> bool {
    matches!(mime, "image/png" | "image/jpeg" | "image/gif" | "image/webp" | "image/heic" | "image/avif")
}

/// Parameters of a new chat. Keep them unchanged, `request_id` included, when trying again, also after a
/// restart of the app.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NewSession {
    pub request_id: String,
    pub profile: String,
    /// A folder on the server.
    pub cwd: Option<String>,
    pub model: Option<String>,
    pub provider: Option<String>,
    pub reasoning: Option<String>,
    /// `priority` is fast mode.
    pub service_tier: Option<String>,
    pub project_id: Option<String>,
}

impl NewSession {
    pub fn new(profile: impl Into<String>) -> Self {
        NewSession { request_id: Uuid::new_v4().to_string(), profile: profile.into(), ..Self::default() }
    }
}

/// One page of stored rows in chat order.
#[derive(Clone, Debug, Default)]
pub struct Page {
    pub rows: Vec<Value>,
    /// Cursor of the page before this one.
    pub next: Option<String>,
    pub session_id: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Submit {
    pub text: String,
    /// Names this message for good: use the same one, with the same content, to try again.
    pub submission_id: String,
    pub attachments: Vec<Attachment>,
    pub mode: SubmitMode,
    /// From [`SlashResult::Submit`].
    pub goal_resume: Option<Value>,
}

impl Submit {
    pub fn new(text: impl Into<String>) -> Self {
        Submit { text: text.into(), submission_id: Uuid::new_v4().to_string(), ..Self::default() }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum SubmitMode {
    #[default]
    Now,
    /// After the running turn.
    Queue,
    /// Stop this running admission, then run the new prompt.
    Interrupt { admission_id: String },
}

/// What the server made of a prompt.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Receipt {
    pub admission_id: String,
    /// `queued`, `started`, `terminal`, or `unknown` for a turn that was lost.
    pub status: String,
    pub outcome: Option<String>,
    pub generation: Option<i64>,
}

/// An uploaded file, ready to be sent with a prompt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attachment {
    pub name: String,
    pub mime: String,
    pub image: bool,
    /// Path on the server for an image, `@file:…` for anything else.
    pub reference: String,
}

/// When a new model or effort takes effect.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Applied {
    Now,
    /// A turn is running: it applies from the next message.
    NextTurn,
    /// Nothing changed yet. Show the message, then call again with the token.
    Confirm {
        token: String,
        message: String,
    },
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Models {
    /// The default of the profile.
    pub model: String,
    pub provider: String,
    pub providers: Vec<ModelProvider>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ModelProvider {
    /// Send this as the provider.
    pub slug: String,
    pub name: String,
    pub aliases: Vec<String>,
    pub models: Vec<Model>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Model {
    pub id: String,
    /// `None` when the server does not know.
    pub reasoning: Option<bool>,
    pub fast: Option<bool>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SlashCommand {
    /// With the slash.
    pub name: String,
    pub description: String,
    pub aliases: Vec<String>,
    /// Known first arguments.
    pub options: Vec<String>,
    pub takes_text: bool,
    pub skill: bool,
    /// [`Client::slash_exec`] can run it. The client has to do the others itself.
    pub on_server: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SlashResult {
    /// Show it as a local note. Markdown, may hold ANSI colours.
    Output(String),
    /// Submit `text` and show `display` in the bubble.
    Submit { text: String, display: String, notice: Option<String>, goal_resume: Option<Value> },
    /// Put it in the composer.
    Prefill(String),
    /// Run this command instead.
    Alias(String),
}

impl Client {
    // ---- lists ----

    pub async fn profiles(&self) -> Result<Vec<Profile>> {
        let body = self.get("/api/profiles").await?;
        let profiles: Vec<Profile> = list(&body["profiles"]).iter().filter_map(profile).collect();
        // Another profile's list changes are only reported after asking for its projects once.
        let others = profiles.iter().filter(|p| !p.is_default).map(|p| p.name.clone()).collect();
        self.tell(Command::Watch { profiles: others });
        Ok(profiles)
    }

    /// The chat list, or `None` when it is the same as in the last answer to the same query.
    pub async fn sidebar(&self, query: SidebarQuery) -> Result<Option<Sidebar>> {
        let params = Serializer::new(String::new())
            .append_pair("recents_profile", &query.profile)
            .append_pair("recents_limit", &query.recents_limit.to_string())
            .append_pair("recents_exclude", &format!("cron,{INTERNAL},{MESSAGING}"))
            .append_pair("cron_limit", "50")
            .append_pair("messaging_limit", "100")
            .append_pair("messaging_exclude", &format!("cron,cli,codex,desktop,gateway,gui,local,tui,{INTERNAL}"))
            .finish();
        let path = format!("/api/profiles/sessions/sidebar?{params}");
        let known = self.0.sidebar.lock().clone().filter(|(last, _)| *last == path && !query.force);
        let Some((body, etag)) = self.get_changed(&path, known.map(|(_, etag)| etag)).await? else {
            return Ok(None);
        };
        *self.0.sidebar.lock() = etag.map(|etag| (path, etag));
        Ok(Some(sidebar(&body)))
    }

    /// One row after a change; `None` when it no longer belongs in the chat list.
    pub async fn session_row(&self, key: &SessionKey) -> Result<Option<SessionSummary>> {
        match self.get(&session_path(key, "", &[])).await {
            Ok(row) => Ok(is_listed(&row).then(|| summary(&row, Some(&key.profile)))),
            Err(Error::Http { status: 404, .. }) => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub async fn archived(&self, profile: &str) -> Result<Vec<SessionSummary>> {
        let profile = encode(profile);
        let path =
            format!("/api/profiles/sessions?limit=500&min_messages=0&archived=only&order=recent&profile={profile}");
        Ok(rows(&self.get(&path).await?).unwrap_or_default())
    }

    /// Chats that run or wait. A chat that is missing here is idle.
    pub async fn active_list(&self, profile: &str) -> Result<HashMap<SessionKey, Activity>> {
        let body = self.call("session.active_list", json!({"profile": profile})).await?;
        let state = |row: &Value| {
            let activity = match row["status"].as_str()? {
                // "starting" is not listed: a chat stopped before its agent was ready keeps that
                // state for good, and a real start turns into "working" within a second.
                "working" => Activity::Running,
                "waiting" => Activity::Waiting,
                _ => return None,
            };
            Some((SessionKey { profile: profile.to_owned(), id: text(&row["id"]) }, activity))
        };
        Ok(list(&body["sessions"]).iter().filter_map(state).collect())
    }

    pub async fn search(&self, profile: &str, q: &str) -> Result<Vec<SearchHit>> {
        if q.trim().is_empty() {
            return Ok(Vec::new());
        }
        let body =
            self.get(&format!("/api/sessions/search?q={}&profile={}", encode(q.trim()), encode(profile))).await?;
        let hit = |row: &Value| SearchHit {
            session: summary(row, Some(profile)),
            snippet: text(&row["snippet"]),
            role: optional(&row["role"]),
        };
        Ok(list(&body["results"]).iter().map(hit).collect())
    }

    // ---- chats ----

    pub async fn create(&self, new: NewSession) -> Result<Opened> {
        let mut params = json!({"source": "gui", "request_id": new.request_id, "profile": new.profile});
        let optional = [
            ("cwd", new.cwd),
            ("model", new.model),
            ("provider", new.provider),
            ("reasoning", new.reasoning),
            ("service_tier", new.service_tier),
            ("project_id", new.project_id),
        ];
        for (name, value) in optional {
            if let Some(value) = value {
                params[name] = value.into();
            }
        }
        let profile = new.profile;
        // The request id makes a repeat harmless.
        self.repeat(Duration::from_secs(60), |left| {
            let (profile, params) = (profile.clone(), params.clone());
            self.ask(left, |reply| Command::Create { profile, params, reply })
        })
        .await
    }

    /// Subscribes to a chat. Its events follow as [`crate::client::ClientEvent::Session`].
    pub async fn open(&self, key: &SessionKey) -> Result<Opened> {
        self.ask(USUAL, |reply| Command::Open { key: key.clone(), reply }).await
    }

    /// Stops the events of a chat. A running turn goes on.
    pub fn close(&self, key: &SessionKey) {
        self.tell(Command::Close { id: key.id.clone() });
    }

    /// The newest page of stored rows, or the one before a cursor.
    pub async fn messages(&self, key: &SessionKey, before: Option<&str>) -> Result<Page> {
        let limit = PAGE.to_string();
        let mut query = vec![
            ("limit", limit.as_str()),
            ("order", "latest"),
            ("include_compacted", "true"),
            ("tool_preview_chars", "2048"),
        ];
        query.extend(before.map(|cursor| ("before_cursor", cursor)));
        let path = session_path(key, "/messages", &query);
        let mut body = self.rest(Method::GET, &path, None, Duration::from_secs(60)).await?;
        let rows = match body["messages"].take() {
            Value::Array(rows) => rows,
            _ => return Err(Error::Protocol("a page without messages".into())),
        };
        let paging = &body["pagination"];
        let next = if paging["has_more"] == true { optional(&paging["next_cursor"]) } else { None };
        Ok(Page { rows, next, session_id: text(&body["session_id"]) })
    }

    /// One stored row in full length.
    pub async fn message(&self, key: &SessionKey, row_id: i64) -> Result<Value> {
        Ok(self.get(&session_path(key, &format!("/messages/{row_id}"), &[])).await?["message"].take())
    }

    // ---- turns ----

    /// Sends a prompt. Repeating it with the same `submission_id` never runs it twice.
    pub async fn submit(&self, key: &SessionKey, submit: Submit) -> Result<Receipt> {
        let params = with_profile(submit_params(&submit)?, key);
        let params = with_session(params, key);
        let started = Instant::now();
        let mut resubscribed = false;
        loop {
            match self.persistent("prompt.submit", params.clone(), Duration::from_secs(60)).await {
                Ok(receipt) => return Ok(to_receipt(&receipt)),
                Err(Error::Rpc { reason, data, .. })
                    if reason == "permission_denied" && data["field"] == "subscription" && !resubscribed =>
                {
                    resubscribed = true;
                    self.tell(Command::Resubscribe { id: key.id.clone() });
                }
                Err(error) if error.reason() == "session_busy" && started.elapsed() < Duration::from_secs(6) => {
                    self.pause(Duration::from_millis(150)).await;
                }
                Err(error) => return Err(error),
            }
        }
    }

    /// Asks the running turn to stop; it ends with its `message.complete`. With `hold_queue` the
    /// waiting prompts stay until [`Client::resume_queue`].
    pub async fn interrupt(&self, key: &SessionKey, hold_queue: bool) -> Result<()> {
        self.control("session.interrupt", key, json!({"hold_queue": hold_queue})).await.map(drop)
    }

    /// Adds a remark to the running turn at its next step. Gives the id its stored row will have, which only a
    /// gateway from v1.1.1 on names.
    pub async fn steer(&self, key: &SessionKey, text: &str) -> Result<Option<String>> {
        self.redirected("session.steer", key, text).await
    }

    /// Cuts the running answer short and continues with this remark. The answer is that of [`Client::steer`].
    pub async fn redirect(&self, key: &SessionKey, text: &str) -> Result<Option<String>> {
        self.redirected("session.redirect", key, text).await
    }

    async fn redirected(&self, method: &str, key: &SessionKey, text: &str) -> Result<Option<String>> {
        let result = self.control(method, key, json!({"text": text})).await?;
        if result["status"] == "rejected" {
            return Err(Error::Rpc {
                code: 4001,
                reason: "stale_generation".into(),
                message: "The reply already ended.".into(),
                data: result,
            });
        }
        Ok(result["submission_id"].as_str().filter(|id| !id.is_empty()).map(str::to_owned))
    }

    /// A call that must name the turn it means, so it can never hit a later one.
    async fn control(&self, method: &str, key: &SessionKey, mut params: Value) -> Result<Value> {
        params["execution_generation"] = self.0.shared.generation(&key.id).into();
        self.session_call(method, key, params).await
    }

    /// The subagents of this chat that run or wait, for [`Transcript::list_tasks`].
    ///
    /// [`Transcript::list_tasks`]: crate::transcript::Transcript::list_tasks
    pub async fn subagents(&self, key: &SessionKey) -> Result<Value> {
        self.session_call("subagent.list", key, json!({})).await
    }

    pub async fn cancel_queued(&self, key: &SessionKey, admission_id: &str) -> Result<Receipt> {
        self.queue_call("prompt.cancel", key, json!({"admission_id": admission_id})).await
    }

    /// Replaces a waiting prompt. The new one goes to the end of the queue.
    pub async fn replace_queued(
        &self,
        key: &SessionKey,
        admission_id: &str,
        submission_id: &str,
        text: &str,
    ) -> Result<Receipt> {
        let params = json!({"admission_id": admission_id, "submission_id": submission_id, "text": text});
        // A second try with this submission id gets the same answer.
        let params = with_session(with_profile(params, key), key);
        Ok(to_receipt(&self.persistent("prompt.replace_queued", params, USUAL * 2).await?))
    }

    /// Hands a waiting prompt to the running turn.
    pub async fn steer_queued(&self, key: &SessionKey, admission_id: &str) -> Result<Receipt> {
        self.queue_call("prompt.steer_queued", key, json!({"admission_id": admission_id})).await
    }

    pub async fn resume_queue(&self, key: &SessionKey) -> Result<()> {
        self.session_call("prompt.resume_queue", key, json!({})).await.map(drop)
    }

    /// Gives up a turn the gateway lost (`status` is `unknown`), so the queue behind it goes on.
    pub async fn discard_lost(&self, key: &SessionKey, admission_id: &str, generation: i64) -> Result<Receipt> {
        let params = json!({"admission_id": admission_id, "execution_generation": generation});
        self.queue_call("prompt.resolve_unknown", key, params).await
    }

    async fn queue_call(&self, method: &str, key: &SessionKey, params: Value) -> Result<Receipt> {
        Ok(to_receipt(&self.session_call(method, key, params).await?))
    }

    async fn session_call(&self, method: &str, key: &SessionKey, params: Value) -> Result<Value> {
        self.call(method, with_session(with_profile(params, key), key)).await
    }

    /// Stores a file on the server so that a prompt can name it. The chat must be open.
    pub async fn upload(&self, key: &SessionKey, name: &str, mime: &str, bytes: Vec<u8>) -> Result<Attachment> {
        if bytes.len() > MAX_UPLOAD {
            return Err(Error::Invalid("The file is larger than 25 MB.".into()));
        }
        let limit = Duration::from_secs(300);
        let mime = if mime.is_empty() { "application/octet-stream" } else { mime };
        let data_url = format!("data:{mime};base64,{}", BASE64_STANDARD.encode(bytes));
        if is_picture(mime) {
            let path = format!("/api/chat/image-upload?profile={}", encode(&key.profile));
            let body = json!({"data_url": data_url, "filename": name});
            let stored = self.rest(Method::POST, &path, Some(body), limit).await?;
            let mime = optional(&stored["mime_type"]).unwrap_or_else(|| mime.to_owned());
            return Ok(Attachment { name: name.to_owned(), mime, image: true, reference: required(&stored, "path")? });
        }
        let params = with_session(with_profile(json!({"name": name, "data_url": data_url}), key), key);
        let stored = self.call_within("file.attach", params, limit).await?;
        let name = optional(&stored["name"]).unwrap_or_else(|| name.to_owned());
        Ok(Attachment { name, mime: mime.to_owned(), image: false, reference: required(&stored, "ref_text")? })
    }

    /// The bytes of a file on the server, such as the picture behind an `@image:` path.
    pub async fn file(&self, profile: &str, path: &str) -> Result<Vec<u8>> {
        match self.get_bytes(&file_path("download", profile, None, path)).await {
            Err(Error::Http { status: 403, .. }) => self.locked_file(profile, None, path).await,
            done => done,
        }
    }

    /// A picture to show without being asked. `None` when it is too large for that.
    ///
    /// An agent in a container has paths of its own, which only mean something together with its stored `session`.
    /// The server refuses a session that the profile does not have.
    pub async fn picture(&self, profile: &str, session: Option<&str>, path: &str) -> Result<Option<Vec<u8>>> {
        match self.get_bytes_up_to(MAX_PICTURE, &file_path("download", profile, session, path)).await {
            Err(Error::Http { status: 403, .. }) => self.locked_file(profile, session, path).await.map(Some),
            done => done,
        }
    }

    /// Saves a file of the server on this computer, whatever its size. After a failure `target` is as it was.
    /// `session` as for [`Client::picture`].
    pub async fn download(&self, profile: &str, session: Option<&str>, path: &str, target: &Path) -> Result<()> {
        match self.get_file(&file_path("download", profile, session, path), target).await {
            Err(Error::Http { status: 403, .. }) => {
                let bytes = self.locked_file(profile, session, path).await?;
                self.write_file(bytes, target).await
            }
            done => done,
        }
    }

    /// A server that only gives out files below one folder still gives out pasted pictures this way.
    async fn locked_file(&self, profile: &str, session: Option<&str>, path: &str) -> Result<Vec<u8>> {
        let path = file_path("read-data-url", profile, session, path);
        data_url(&self.rest(Method::GET, &path, None, Duration::from_secs(120)).await?)
    }

    // ---- prompts ----

    /// `kept` holds the numbers of the jobs that are allowed, for a card that lists several.
    pub async fn answer_approval(
        &self,
        key: &SessionKey,
        prompt: &Prompt,
        choice: ApprovalChoice,
        kept: &[i64],
    ) -> Result<()> {
        let answer = approval_answer(prompt, choice, kept);
        if is_request(prompt) {
            return self.answer_server_request(&prompt.id, answer).await;
        }
        self.answer_event("approval.respond", key, prompt, answer).await
    }

    /// `answers` holds the picked labels or the typed text per question, in order. A question without one
    /// counts as skipped, unless another device has answered it.
    pub async fn answer_clarify(&self, key: &SessionKey, prompt: &Prompt, answers: Vec<Vec<String>>) -> Result<()> {
        let PromptKind::Clarify { questions } = &prompt.kind else {
            return Err(Error::Invalid("This is not a question.".into()));
        };
        let answers = given_answers(questions, answers);
        if is_request(prompt) {
            return self.answer_server_request(&prompt.id, json!({"answers": answers, "outcome": "submitted"})).await;
        }
        let answer = answers.into_iter().next().map_or_else(|| "".into(), |(_, answer)| answer);
        self.answer_event("clarify.respond", key, prompt, json!({"answer": answer})).await
    }

    /// Closes a question without any answer.
    pub async fn cancel_clarify(&self, key: &SessionKey, prompt: &Prompt) -> Result<()> {
        if is_request(prompt) {
            return self.answer_server_request(&prompt.id, json!({})).await;
        }
        self.answer_event("clarify.respond", key, prompt, json!({"answer": ""})).await
    }

    /// The password or key the agent asked for; an empty value skips.
    pub async fn answer_secret(&self, prompt: &Prompt, value: &str) -> Result<()> {
        self.answer_server_request(&prompt.id, json!({"value": value})).await
    }

    /// Answers a [`crate::client::ClientEvent::ServerRequest`]. The end comes as a `request.cancel` event.
    pub async fn answer_server_request(&self, id: &str, result: Value) -> Result<()> {
        self.ask(USUAL, |reply| Command::Answer { id: id.to_owned(), result, reply }).await
    }

    async fn answer_event(&self, method: &str, key: &SessionKey, prompt: &Prompt, mut params: Value) -> Result<()> {
        // The number in the prompt, not the current one: the answer must not reach a later turn.
        let generation = [&prompt.raw["execution_generation"], &prompt.raw["payload"]["execution_generation"]];
        let generation = generation.into_iter().find_map(Value::as_i64);
        params["execution_generation"] = generation.unwrap_or_else(|| self.0.shared.generation(&key.id)).into();
        params["prompt_id"] = prompt.id.clone().into();
        // `already_resolved` (another device was faster) is a success too.
        self.persistent(method, with_session(with_profile(params, key), key), USUAL).await.map(drop)
    }

    // ---- edits ----

    pub async fn rename(&self, key: &SessionKey, title: &str) -> Result<()> {
        let title = title.trim();
        if title.chars().count() > MAX_TITLE {
            return Err(Error::Invalid("The name is longer than 100 characters.".into()));
        }
        match self.patch_row(key, json!({"title": title})).await {
            // The server does not say more than that.
            Err(Error::Http { status, reason, .. }) if reason == "request_failed" => {
                Err(Error::Http { status, reason, message: "This name is already in use or not allowed.".into() })
            }
            other => other,
        }
    }

    pub async fn set_pinned(&self, key: &SessionKey, pinned: bool) -> Result<()> {
        self.patch_row(key, json!({"pinned": pinned})).await
    }

    pub async fn set_archived(&self, key: &SessionKey, archived: bool) -> Result<()> {
        let edit = if archived { json!({"archived": true, "pinned": false}) } else { json!({"archived": false}) };
        self.patch_row(key, edit).await
    }

    pub async fn set_unread(&self, key: &SessionKey, unread: bool) -> Result<()> {
        self.patch_row(key, json!({"unread": unread})).await
    }

    /// Fails with `session_busy` while a turn runs. The answer names all that went: a chat that was compressed or
    /// reset has an id for each of its parts.
    pub async fn delete(&self, key: &SessionKey) -> Result<Vec<SessionKey>> {
        let mut gone = vec![key.clone()];
        match self.edit(key, Edit::Delete).await {
            Ok(done) => {
                let others = strings(&done["deleted_ids"]).into_iter().filter(|id| *id != key.id);
                gone.extend(others.map(|id| SessionKey { profile: key.profile.clone(), id }));
                Ok(gone)
            }
            // It may be gone already. The server says the same about a chat that it has but cannot load.
            Err(error) if error.reason() == "not_found" => match self.fences(key).await {
                Err(now) if now.reason() == "not_found" => Ok(gone),
                _ => Err(error),
            },
            Err(error) => Err(error),
        }
    }

    async fn patch_row(&self, key: &SessionKey, fields: Value) -> Result<()> {
        self.edit(key, Edit::Patch(fields)).await.map(drop)
    }

    /// Copies a chat, up to and including a stored row or as a whole. Open the result next.
    pub async fn branch(&self, key: &SessionKey, through_row: Option<i64>) -> Result<SessionKey> {
        let payload = through_row.map_or_else(|| json!({}), |row| json!({"through_message_id": row}));
        let result = self.mutate(key, "branch", payload, USUAL * 2).await?;
        Ok(SessionKey { profile: key.profile.clone(), id: required(&result, "branched_session_id")? })
    }

    /// Removes a user row and everything after it, and returns that row. Undo, retry and edit start here.
    /// `known` holds the user rows this was decided on: with a newer one on the server nothing is
    /// removed, and the answer is `revision_conflict`.
    pub async fn rewind(&self, key: &SessionKey, row_id: i64, known: &HashSet<i64>) -> Result<Value> {
        let turn = self.0.edits.lock().entry(key.id.clone()).or_default().clone();
        let _one_at_a_time = turn.lock().await;
        let payload = json!({"target_message_id": row_id});
        let edit = Edit::Mutate { operation: "rewind", payload, limit: USUAL * 2 };
        let mut tries = 0;
        loop {
            tries += 1;
            // First the fences, then the look: whatever comes later breaks the fences.
            let fences = self.fences(key).await?;
            let rows = self.messages(key, None).await?.rows;
            let mut users = rows.iter().filter(|row| row["role"] == "user").filter_map(|row| row["id"].as_i64());
            if users.any(|id| !known.contains(&id)) {
                return Err(Error::http(409, &json!({"detail": "revision_conflict"})));
            }
            match self.try_edit(key, &edit, fences).await {
                // A new title or a read mark is enough for that.
                Err(error) if matches!(error.reason(), "revision_conflict" | "stale_generation") && tries < 3 => {}
                done => return Ok(done?["target_message"].take()),
            }
        }
    }

    /// Shortens the context with a summary. Takes as long as a model call.
    pub async fn compress(&self, key: &SessionKey) -> Result<Value> {
        Ok(self.mutate(key, "compress", json!({}), Duration::from_secs(600)).await?["summary"].take())
    }

    /// `confirm` is the token of an earlier [`Applied::Confirm`].
    pub async fn set_model(
        &self,
        key: &SessionKey,
        model: &str,
        provider: &str,
        confirm: Option<&str>,
    ) -> Result<Applied> {
        let mut payload = json!({"model": model, "provider": provider});
        if let Some(token) = confirm {
            payload["confirm"] = token.into();
        }
        Ok(applied(&self.mutate(key, "model", payload, USUAL * 2).await?))
    }

    pub async fn set_reasoning(&self, key: &SessionKey, effort: &str) -> Result<Applied> {
        Ok(applied(&self.mutate(key, "reasoning", json!({"effort": effort}), USUAL * 2).await?))
    }

    async fn mutate(
        &self,
        key: &SessionKey,
        operation: &'static str,
        payload: Value,
        limit: Duration,
    ) -> Result<Value> {
        self.edit(key, Edit::Mutate { operation, payload, limit }).await
    }

    /// Makes one edit with fresh fences, and once more when somebody else was faster.
    async fn edit(&self, key: &SessionKey, edit: Edit) -> Result<Value> {
        let turn = self.0.edits.lock().entry(key.id.clone()).or_default().clone();
        let _one_at_a_time = turn.lock().await;
        let conflict = match self.try_edit(key, &edit, self.fences(key).await?).await {
            Err(error) if matches!(error.reason(), "revision_conflict" | "stale_generation") => error,
            done => return done,
        };
        let fences = match &conflict {
            Error::Rpc { data, .. } if data["revision"].is_i64() => {
                Fences { revision: integer(&data["revision"]), generation: data["execution_generation"].as_i64() }
            }
            _ => self.fences(key).await?,
        };
        self.try_edit(key, &edit, fences).await
    }

    /// The request id stays the same while only the answer gets lost, so nothing happens twice.
    async fn try_edit(&self, key: &SessionKey, edit: &Edit, fences: Fences) -> Result<Value> {
        let mut params = json!({"request_id": Uuid::new_v4().to_string(), "expected_revision": fences.revision});
        if let Some(generation) = fences.generation {
            params["expected_generation"] = generation.into();
        }
        let (method, path, body) = match edit {
            Edit::Mutate { operation, payload, limit } => {
                params["operation"] = (*operation).into();
                params["payload"] = payload.clone();
                let params = with_session(with_profile(params, key), key);
                return self.persistent("session.mutate", params, *limit).await;
            }
            Edit::Patch(fields) => {
                merge(&mut params, fields);
                let nameless = SessionKey { profile: String::new(), id: key.id.clone() };
                (Method::PATCH, session_path(&nameless, "", &[]), Some(with_profile(params, key)))
            }
            Edit::Delete => {
                let texts: Vec<_> = params.as_object().into_iter().flatten().map(|(k, v)| (k, plain(v))).collect();
                let query: Vec<_> = texts.iter().map(|(name, value)| (name.as_str(), value.as_str())).collect();
                (Method::DELETE, session_path(key, "", &query), None)
            }
        };
        self.repeat(USUAL * 2, |left| self.rest(method.clone(), &path, body.clone(), left.min(USUAL))).await
    }

    async fn fences(&self, key: &SessionKey) -> Result<Fences> {
        let path = session_path(key, "/mutation-snapshot", &[]);
        let now = self.repeat(USUAL, |left| self.rest(Method::GET, &path, None, left)).await?;
        if now["exists"] == false {
            return Err(Error::http(404, &json!({"detail": "not_found"})));
        }
        Ok(Fences { revision: integer(&now["runtime_revision"]), generation: now["runtime_generation"].as_i64() })
    }

    /// A call the server recognises by the id in its parameters: after a lost connection it is sent
    /// again as it is, instead of leaving open whether it happened.
    async fn persistent(&self, method: &str, params: Value, limit: Duration) -> Result<Value> {
        self.repeat(limit, |left| self.call_within(method, params.clone(), left)).await
    }

    /// Repeats a request while only its answer is lost, or while the server cannot take it at the moment.
    async fn repeat<T, F: Future<Output = Result<T>>>(
        &self,
        limit: Duration,
        mut send: impl FnMut(Duration) -> F,
    ) -> Result<T> {
        let end = Instant::now() + limit;
        let mut tries = 0;
        loop {
            tries += 1;
            let error = match send(end.saturating_duration_since(Instant::now())).await {
                Err(error) => error,
                done => return done,
            };
            match pause_after(&error, tries) {
                Some(pause) if Instant::now() + pause < end => self.pause(pause).await,
                _ => return Err(error),
            }
        }
    }

    // ---- settings and commands ----

    pub async fn models(&self, profile: &str, refresh: bool) -> Result<Models> {
        let mut params = json!({"explicit_only": true, "profile": profile});
        if refresh {
            params["refresh"] = true.into();
        }
        Ok(models(&self.call_within("model.options", params, USUAL * 2).await?))
    }

    /// `reasoning`, `fast`, `busy`, `approvals.mode` …; the answer has at least a `value`.
    pub async fn config(&self, profile: &str, session: Option<&SessionKey>, key: &str) -> Result<Value> {
        self.call("config.get", config_params(profile, session, key)).await
    }

    pub async fn set_config(
        &self,
        profile: &str,
        session: Option<&SessionKey>,
        key: &str,
        value: Value,
    ) -> Result<Value> {
        let mut params = config_params(profile, session, key);
        params["value"] = value;
        self.call("config.set", params).await
    }

    /// The font that the user chose for a profile: a name or a CSS list, empty for the one of the app.
    pub async fn font(&self, profile: &str) -> Result<String> {
        // `config.get` does not know it.
        let config = self.get(&format!("/api/config?include_defaults=false&profile={}", encode(profile))).await?;
        Ok(config["desktop"]["font_family"].as_str().unwrap_or_default().trim().to_owned())
    }

    pub async fn set_font(&self, profile: &str, font: &str) -> Result<()> {
        // The server merges this into its file. Nothing else in there changes.
        let body = json!({"config": {"desktop": {"font_family": font}}});
        self.rest(Method::PUT, &format!("/api/config?profile={}", encode(profile)), Some(body), USUAL).await?;
        Ok(())
    }

    pub async fn slash_catalog(&self, profile: &str) -> Result<Vec<SlashCommand>> {
        Ok(slash_catalog(&self.call("commands.catalog", json!({"profile": profile})).await?))
    }

    /// Runs a typed command such as `/status`. `unsupported_command` means the client has to do it.
    pub async fn slash_exec(&self, key: &SessionKey, command: &str) -> Result<SlashResult> {
        let params = with_session(with_profile(json!({"command": command}), key), key);
        let result = self.call_within("slash.exec", params, Duration::from_secs(120)).await?;
        Ok(slash_result(&result))
    }
}

/// The numbers an edit quotes so that it never overwrites somebody else's.
struct Fences {
    revision: i64,
    generation: Option<i64>,
}

enum Edit {
    Patch(Value),
    Delete,
    /// Everything the REST side cannot do.
    Mutate {
        operation: &'static str,
        payload: Value,
        limit: Duration,
    },
}

/// How long to wait before a request is sent again that failed `tries` times. `None` gives up.
fn pause_after(error: &Error, tries: u32) -> Option<Duration> {
    match error {
        _ if tries >= 5 => None,
        // The next try waits for the connection by itself.
        Error::ConnectionLost => Some(Duration::ZERO),
        // REST has nothing to wait for, so without a pause all tries would be over at once.
        error => {
            let again = matches!(error, Error::Network(_) | Error::Timeout) || error.is_for_now();
            again.then(|| Duration::from_millis(150 << tries))
        }
    }
}

/// What to reload after a `sessions.changed`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ListChange {
    pub refresh_all: bool,
    pub changed: Vec<SessionKey>,
    pub deleted: Vec<SessionKey>,
}

/// Follows the numbered change notices of the chat lists. Start a new one after every reconnect.
#[derive(Clone, Debug, Default)]
pub struct ListWatch {
    /// Identity of the sending process and its last broadcast.
    broadcast: String,
    seqs: HashMap<String, u64>,
}

impl ListWatch {
    pub fn digest(&mut self, payload: &Value) -> ListChange {
        let mut change = ListChange::default();
        let broadcast = payload["broadcast_id"].as_str().unwrap_or_default();
        if !broadcast.is_empty() && broadcast == self.broadcast {
            return change; // Sent twice.
        }
        let sender = |id: &str| id.split(':').next().unwrap_or_default().to_owned();
        if !self.broadcast.is_empty() && sender(broadcast) != sender(&self.broadcast) {
            self.seqs.clear();
            change.refresh_all = true;
        }
        self.broadcast = broadcast.to_owned();
        let changes = list(&payload["changes"]);
        change.refresh_all |= changes.is_empty();
        for entry in changes {
            let profile = text(&entry["profile"]);
            let seq = entry["seq"].as_u64().unwrap_or_default();
            let before = self.seqs.insert(profile.clone(), seq);
            change.refresh_all |= entry["full_refresh"] == true || before.is_some_and(|before| seq != before + 1);
            let keys = |ids: &Value| -> Vec<SessionKey> {
                strings(ids).into_iter().map(|id| SessionKey { profile: profile.clone(), id }).collect()
            };
            change.changed.extend(keys(&entry["session_ids"]));
            change.deleted.extend(keys(&entry["deleted_ids"]));
        }
        change
    }
}

fn approval_answer(prompt: &Prompt, choice: ApprovalChoice, kept: &[i64]) -> Value {
    let mut answer = json!({"choice": match choice {
        ApprovalChoice::Once => "once",
        ApprovalChoice::Session => "session",
        ApprovalChoice::Always => "always",
        ApprovalChoice::Deny => "deny",
    }});
    // The server takes the numbers only with a yes to a card that lists jobs, and then it wants them.
    let lists_jobs = matches!(&prompt.kind, PromptKind::Approval { jobs, .. } if !jobs.is_empty());
    if lists_jobs && choice != ApprovalChoice::Deny {
        answer["include"] = json!(kept);
    }
    answer
}

/// The answers by question. What the user left alone is not in it: an empty answer would take the place of
/// one that another device gave meanwhile, and nobody tells this client about those.
fn given_answers(questions: &[Question], answers: Vec<Vec<String>>) -> Map<String, Value> {
    let given = questions.iter().zip(answers).filter(|(q, picked)| q.locked.is_none() && !picked.is_empty());
    let one = |(question, picked): (&Question, Vec<String>)| {
        // The server reads several picks from a JSON text. A real array would count as skipped.
        let answer = if question.multiple { json!(picked).to_string() } else { picked.into_iter().next()? };
        Some((question.id.clone(), answer.into()))
    };
    given.filter_map(one).collect()
}

fn file_path(call: &str, profile: &str, session: Option<&str>, path: &str) -> String {
    let session = session.map(|id| format!("&session_id={}", encode(id))).unwrap_or_default();
    format!("/api/fs/{call}?path={}&profile={}{session}", encode(path), encode(profile))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Job;

    fn key(id: &str) -> SessionKey {
        SessionKey { profile: "work".into(), id: id.into() }
    }

    #[test]
    fn list_notices_say_what_to_reload() {
        let notice = |seq: u64, broadcast: &str| {
            json!({"broadcast_id":broadcast,"changes":[
            {"profile":"work","seq":seq,"full_refresh":false,"session_ids":["a"],"deleted_ids":["b"]}]})
        };
        let mut watch = ListWatch::default();
        let first = watch.digest(&notice(7, "p1:1"));
        assert_eq!(first, ListChange { refresh_all: false, changed: vec![key("a")], deleted: vec![key("b")] });
        assert_eq!(watch.digest(&notice(7, "p1:1")), ListChange::default(), "repeated");
        assert!(!watch.digest(&notice(8, "p1:2")).refresh_all);
        assert!(watch.digest(&notice(10, "p1:3")).refresh_all, "one was missed");
        assert!(watch.digest(&notice(1, "p2:1")).refresh_all, "another process");
        assert!(!watch.digest(&notice(2, "p2:2")).refresh_all);
        assert!(watch.digest(&json!({})).refresh_all);
    }

    #[test]
    fn only_the_ticked_jobs_are_allowed() {
        let job = |index| Job { index, name: String::new(), summary: String::new() };
        let card = |jobs| Prompt {
            id: "p1".into(),
            kind: PromptKind::Approval { command: String::new(), description: String::new(), choices: vec![], jobs },
            raw: Value::Null,
        };
        let several = card(vec![job(1), job(2), job(3)]);
        let answer = approval_answer(&several, ApprovalChoice::Once, &[1, 3]);
        assert_eq!(answer, json!({"choice": "once", "include": [1, 3]}));
        assert_eq!(approval_answer(&several, ApprovalChoice::Deny, &[1, 3]), json!({"choice": "deny"}));
        assert_eq!(approval_answer(&card(vec![]), ApprovalChoice::Always, &[]), json!({"choice": "always"}));
    }

    #[test]
    fn untouched_and_locked_questions_are_not_answered() {
        let question = |id: &str, multiple, locked: Option<&str>| Question {
            id: id.into(),
            text: String::new(),
            choices: vec![],
            multiple,
            locked: locked.map(|answer| vec![answer.into()]),
        };
        let questions = [
            question("q0", false, None),
            question("q1", true, None),
            question("q2", false, None),
            question("q3", false, Some("전에 한 답")),
        ];
        let answers = [&["Rust"][..], &["밝게", "시스템"], &[], &["다른 답"]];
        let answers = answers.map(|picks| picks.iter().map(|pick| pick.to_string()).collect()).to_vec();
        let given = Value::Object(given_answers(&questions, answers));
        assert_eq!(given, json!({"q0": "Rust", "q1": "[\"밝게\",\"시스템\"]"}));
    }

    #[test]
    fn a_request_is_repeated_when_that_can_help() {
        let pauses = |error: Error| (1..=6).map(|tries| pause_after(&error, tries)).collect::<Vec<_>>();
        let growing = [Some(300), Some(600), Some(1200), Some(2400), None, None];
        let growing = growing.map(|pause| pause.map(Duration::from_millis));
        assert_eq!(pauses(Error::Network("refused".into())), growing);
        assert_eq!(pauses(Error::http(503, &json!({"detail": "owner_unreachable"}))), growing);
        assert_eq!(
            pauses(Error::ConnectionLost)[..5],
            [Some(Duration::ZERO); 4].into_iter().chain([None]).collect::<Vec<_>>()
        );
        assert_eq!(pauses(Error::http(409, &json!({"detail": "revision_conflict"}))), [None; 6]);
    }

    /// The UI spawns these on other executors.
    #[test]
    fn futures_can_move_between_threads() {
        fn sendable<T: Send>(_: impl Fn(&'static Client, &'static SessionKey, &'static Prompt) -> T) {}
        sendable(|c, k, _| c.rename(k, "x"));
        sendable(|c, k, _| c.delete(k));
        sendable(|c, k, _| c.compress(k));
        sendable(|c, k, _| c.submit(k, Submit::default()));
        sendable(|c, _, _| c.create(NewSession::default()));
        sendable(|c, k, _| c.open(k));
        sendable(|c, _, _| c.sidebar(SidebarQuery::new("all")));
        sendable(|c, k, p| c.answer_clarify(k, p, Vec::new()));
        sendable(|c, k, _| c.upload(k, "a", "b", Vec::new()));
    }
}
