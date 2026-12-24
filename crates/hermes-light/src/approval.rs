//! What an approval card says. Everything the server tells about the request is on the card. What this version
//! does not know comes as raw text: nobody should allow something that the card was quiet about.

use crate::{
    i18n::{t, ta},
    rows::clip,
};
use hermes_client::model::Job;
use serde_json::{Map, Value};

type Fields = Map<String, Value>;

/// Unchanged lines that are shown on each side of a change.
const AROUND: usize = 2;

/// Bytes that make up a line of the card, more or less.
const LINE: usize = 120;

/// Fields for the answer, not for the reader, and those that have a place of their own on the card.
const NOT_FACTS: [&str; 24] = [
    "id",
    "request_id",
    "prompt_id",
    "session_id",
    "gateway_session_id",
    "profile",
    "execution_generation",
    "admission_id",
    "authority_epoch",
    "timeout_s",
    "created_at",
    "deadline_at",
    "remaining_s",
    "choices",
    "allow_session",
    "allow_permanent",
    "smart_denied",
    "pattern_key",
    "pattern_keys",
    "rule_proposal",
    "command",
    "description",
    "jobs",
    "type",
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Command,
    File,
    Folder,
    Site,
    Job,
    JobChange,
}

/// One line of the card.
#[derive(Debug, PartialEq)]
pub struct Fact {
    pub label: String,
    pub text: String,
    /// Something to look at twice.
    pub warn: bool,
}

pub fn kind(card: &Value) -> Kind {
    // An event names the kind of its card in `approval_kind`, a request of the server in `kind`.
    match card["approval_kind"].as_str().or_else(|| card["kind"].as_str()) {
        Some("access") => Kind::Folder,
        Some("network") => Kind::Site,
        Some("schedule") => Kind::Job,
        Some("schedule_edit") => Kind::JobChange,
        _ if card["edit"].is_object() => Kind::File,
        _ => Kind::Command,
    }
}

/// The lines of the card, those that say what happens to whom first.
pub fn facts(card: &Value) -> Vec<Fact> {
    let mut fields = card.as_object().cloned().unwrap_or_default();
    let known = ["approval", "command", "access", "network", "schedule", "schedule_edit"];
    fields.retain(|key, value| {
        let kind = key == "kind" || key == "approval_kind";
        !NOT_FACTS.contains(&key.as_str()) && !(kind && value.as_str().is_some_and(|name| known.contains(&name)))
    });
    let mut out = Vec::new();
    if let Some(path) = take(&mut fields, "path") {
        let text = match card["access"].as_str() {
            Some("read") => Some(ta("approval.read", &path)),
            Some("read_write") => Some(ta("approval.read_write", &path)),
            _ => None,
        };
        if text.is_some() {
            fields.remove("access");
        }
        out.push(fact(t("approval.folder"), text.unwrap_or(path)));
    }
    if let Some(host) = take(&mut fields, "host") {
        let label = take(&mut fields, "label").filter(|label| *label != host);
        out.push(fact(t("approval.site"), label.map_or(host.clone(), |label| format!("{label} ({host})"))));
    }
    if let Some(risk) = take(&mut fields, "risk") {
        out.push(warn(t("approval.risk"), risk));
    }
    effect(take_object(&mut fields, "effect"), &mut out);
    edit(take_object(&mut fields, "edit"), &mut out);
    place(&mut fields, &mut out);
    if let Some(why) = take(&mut fields, "why") {
        out.push(fact(t("approval.why"), why));
    }
    raw("", fields, &mut out);
    out
}

/// What a call to a connected app does.
fn effect(mut effect: Fields, out: &mut Vec<Fact>) {
    let action = effect.get("action").and_then(Value::as_str).unwrap_or_default().to_owned();
    let to = match action.as_str() {
        "send" => t("approval.sends_to"),
        "draft" => t("approval.draft_for"),
        "delete" => t("approval.deletes_in"),
        _ => return raw("effect.", effect, out),
    };
    effect.remove("action");
    out.push(match take_list(&mut effect, "recipients").unwrap_or_default() {
        list if list.is_empty() => warn(to, t("approval.recipients_unread")),
        list => fact(to, list.join(", ")),
    });
    let account = take(&mut effect, "account").unwrap_or_else(|| t("approval.account_unknown").to_owned());
    out.push(fact(t("approval.acts_as"), account));
    let unread = take_list(&mut effect, "unreadable").unwrap_or_default();
    if !unread.is_empty() {
        out.push(warn(t("approval.unread"), unread.join(", ")));
    }
    if action == "draft" {
        out.push(fact(t("approval.result"), t("approval.draft_only")));
    }
    out.push(match effect.remove("reversible") {
        Some(Value::Bool(true)) => fact(t("approval.undo"), t("approval.undo_yes")),
        Some(Value::Bool(false)) => warn(t("approval.undo"), t("approval.undo_no")),
        _ => fact(t("approval.undo"), t("approval.undo_unknown")),
    });
    raw("effect.", effect, out);
}

/// The files of a change. The change itself comes from [`change`].
fn edit(mut edit: Fields, out: &mut Vec<Fact>) {
    let path = take(&mut edit, "path");
    let paths = take_list(&mut edit, "paths").filter(|paths| !paths.is_empty());
    if let Some(paths) = paths.or_else(|| path.map(|path| vec![path])) {
        out.push(fact(t("approval.files"), paths.join("\n")));
    }
    let mut arguments = take_object(&mut edit, "arguments");
    if edit.get("new_text").is_some_and(Value::is_string) {
        // The change says all of this.
        edit.retain(|key, _| !["tool_name", "old_text", "new_text"].contains(&key.as_str()));
        arguments
            .retain(|key, _| !["path", "content", "old_string", "new_string", "patch", "mode"].contains(&key.as_str()));
    }
    raw("edit.", edit, out);
    raw("edit.arguments.", arguments, out);
}

/// The machine a command runs on and what it can reach there.
fn place(fields: &mut Fields, out: &mut Vec<Fact>) {
    let runs_on = take(fields, "runs_on");
    let mut limits = take_object(fields, "boundary");
    let (mut files, mut network) = (take_object(&mut limits, "mounts"), take_object(&mut limits, "network"));
    // The name of the machine says it already.
    if matches!(limits.get("host").and_then(Value::as_str), Some("tool_host" | "device")) {
        limits.remove("host");
    }
    let mut lines = Vec::new();
    match take(&mut limits, "availability").as_deref() {
        Some("verified") => lines.push(fact(t("approval.status"), t("approval.status_ok"))),
        Some("configured") => lines.push(fact(t("approval.status"), t("approval.status_set"))),
        Some("unavailable") => out.push(warn(t("approval.status"), t("approval.status_off"))),
        Some("unknown") => lines.push(fact(t("approval.status"), t("approval.unknown"))),
        Some(other) => out.push(fact(t("approval.status"), other)),
        None => {}
    }
    if let Some(scope) = take(&mut files, "scope") {
        let list = take_list(&mut files, "paths");
        let text = match scope.as_str() {
            "host" => t("approval.files_host").to_owned(),
            "device" => t("approval.files_device").to_owned(),
            "listed" if list.as_ref().is_some_and(Vec::is_empty) => t("approval.files_none").to_owned(),
            "listed" if list.is_some() => list.unwrap_or_default().join(", "),
            "listed" | "unknown" => t("approval.unknown").to_owned(),
            other => other.to_owned(),
        };
        let mut text = sourced(text, &mut files);
        let host_access = files.remove("host_access") == Some(Value::Bool(true));
        if host_access {
            text = ta("approval.host_access", text);
        }
        lines.push(Fact { label: t("approval.files").to_owned(), text, warn: host_access });
    }
    if let Some(policy) = take(&mut network, "policy") {
        let text = match policy.as_str() {
            "unrestricted" => t("approval.network_free"),
            "on" => t("approval.network_on"),
            "off" => t("approval.network_off"),
            "unknown" => t("approval.unknown"),
            other => other,
        };
        lines.push(fact(t("approval.network"), sourced(text.to_owned(), &mut network)));
    }
    let local = runs_on.as_deref() == Some("local");
    if let Some(name) = runs_on {
        let text = match name.as_str() {
            "local" => t("approval.on_agent"),
            "device" => t("approval.on_device"),
            "ssh" => t("approval.on_ssh"),
            "docker" => t("approval.on_docker"),
            "modal" | "managed_modal" | "daytona" | "vercel_sandbox" => t("approval.on_cloud"),
            other => other,
        };
        out.push(Fact { label: t("approval.runs_on").to_owned(), text: text.to_owned(), warn: name == "device" });
    }
    // Without a sandbox there is nothing more to say about the limits.
    if !local {
        out.append(&mut lines);
    }
    raw("boundary.", limits, out);
    raw("boundary.mounts.", files, out);
    raw("boundary.network.", network, out);
}

/// Says so when a fact was read from the settings and not checked.
fn sourced(text: String, fields: &mut Fields) -> String {
    match take(fields, "source").as_deref() {
        Some("configured") => ta("approval.from_settings", text),
        _ => text,
    }
}

/// The change to a file: `-` and `+` in front of the lines.
pub fn change(card: &Value) -> Option<String> {
    let edit = &card["edit"];
    let new = edit["new_text"].as_str()?;
    // A patch for several places comes as it is, marks included.
    if edit["arguments"]["patch"] == new {
        return Some(new.to_owned());
    }
    // No old text: a new file, or one that the server cannot read from here.
    let old = edit["old_text"].as_str().map_or(Vec::new(), |old| old.split('\n').collect());
    let new: Vec<_> = new.split('\n').collect();
    let head = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    let tail = old[head..].iter().rev().zip(new[head..].iter().rev()).take_while(|(a, b)| a == b).count();
    let end = old.len() - tail;
    let marked = |mark: char, lines: &[&str]| lines.iter().map(|line| format!("{mark}{line}")).collect::<Vec<_>>();
    let around = [&old[head.saturating_sub(AROUND)..head], &old[end..old.len().min(end + AROUND)]];
    let changed = [marked('-', &old[head..end]), marked('+', &new[head..new.len() - tail])].concat();
    Some([marked(' ', around[0]), changed, marked(' ', around[1])].concat().join("\n"))
}

/// The first lines of a long text. A line may be long too.
pub fn start(text: &str, lines: usize) -> &str {
    let end = text.match_indices('\n').nth(lines - 1).map_or(text.len(), |(at, _)| at);
    clip(&text[..end], lines * LINE)
}

/// The description without the jobs, which have rows of their own.
pub fn without_jobs(description: &str, jobs: &[Job]) -> String {
    let line = |job: &Job| format!("\n{}. {}", job.index, job.summary);
    jobs.iter().fold(description.to_owned(), |text, job| text.replacen(&line(job), "", 1))
}

/// The summary names the job already, as the server writes it today.
pub fn job_text(job: &Job) -> String {
    match job.summary.contains(&job.name) {
        true => job.summary.clone(),
        false => format!("{}: {}", job.name, job.summary),
    }
}

/// Title and text of the question before something is allowed for good.
pub fn always(kind: Kind, command: &str, description: &str) -> (&'static str, String) {
    match kind {
        Kind::Folder => (t("approval.always_folder"), t("approval.always_folder_desc").to_owned()),
        Kind::Site => (t("approval.always_site"), t("approval.always_site_desc").to_owned()),
        Kind::Job | Kind::JobChange => (t("approval.always_jobs"), t("approval.always_jobs_desc").to_owned()),
        Kind::Command | Kind::File => {
            let text = match description.trim() {
                "" => ta("approval.always_desc_plain", command),
                pattern => ta("approval.always_desc", pattern),
            };
            (t("approval.always_title"), text)
        }
    }
}

fn fact(label: impl Into<String>, text: impl Into<String>) -> Fact {
    Fact { label: label.into(), text: text.into(), warn: false }
}

fn warn(label: impl Into<String>, text: impl Into<String>) -> Fact {
    Fact { warn: true, ..fact(label, text) }
}

/// What is left of the fields, as it came.
fn raw(prefix: &str, fields: Fields, out: &mut Vec<Fact>) {
    for (key, value) in fields {
        let text = match value {
            Value::Null => continue,
            Value::String(text) => text,
            other => other.to_string(),
        };
        out.push(fact(format!("{prefix}{key}"), text));
    }
}

/// Takes a text out of the fields. Anything else stays and is shown as it came.
fn take(fields: &mut Fields, key: &str) -> Option<String> {
    let text = fields.get(key)?.as_str()?.trim().to_owned();
    fields.remove(key);
    Some(text).filter(|text| !text.is_empty())
}

fn take_list(fields: &mut Fields, key: &str) -> Option<Vec<String>> {
    let items = fields.get(key)?.as_array()?.iter();
    let list = items.map(|item| item.as_str().map(str::to_owned)).collect::<Option<Vec<_>>>()?;
    fields.remove(key);
    Some(list)
}

fn take_object(fields: &mut Fields, key: &str) -> Fields {
    if !fields.get(key).is_some_and(Value::is_object) {
        return Fields::new();
    }
    match fields.remove(key) {
        Some(Value::Object(object)) => object,
        _ => Fields::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn lines(card: Value) -> Vec<(String, String, bool)> {
        facts(&card).into_iter().map(|fact| (fact.label, fact.text, fact.warn)).collect()
    }

    fn line(label: &str, text: &str, warn: bool) -> (String, String, bool) {
        (label.to_owned(), text.to_owned(), warn)
    }

    #[test]
    fn a_call_to_an_app_says_to_whom_and_as_whom() {
        let effect = json!({"action": "send", "recipients": ["a@example.com", "b@example.com"],
            "account": "me@example.com", "reversible": false, "unreadable": ["attachments"]});
        let card = json!({"kind": "approval", "prompt_id": "p1", "command": "gmail", "description": "Send an email",
            "choices": ["once", "deny"], "execution_generation": 1, "effect": effect});
        assert_eq!(
            lines(card),
            [
                line(t("approval.sends_to"), "a@example.com, b@example.com", false),
                line(t("approval.acts_as"), "me@example.com", false),
                line(t("approval.unread"), "attachments", true),
                line(t("approval.undo"), t("approval.undo_no"), true),
            ]
        );
        let effect = json!({"action": "delete", "recipients": [], "account": null, "reversible": null});
        assert_eq!(
            lines(json!({"effect": effect})),
            [
                line(t("approval.deletes_in"), t("approval.recipients_unread"), true),
                line(t("approval.acts_as"), t("approval.account_unknown"), false),
                line(t("approval.undo"), t("approval.undo_unknown"), false),
            ]
        );
    }

    #[test]
    fn a_folder_and_a_website_are_named() {
        let folder =
            json!({"kind": "access", "path": "/home/me/Documents", "access": "read_write", "risk": "Has tax files"});
        assert_eq!(kind(&folder), Kind::Folder);
        assert_eq!(
            lines(folder),
            [
                line(t("approval.folder"), &ta("approval.read_write", "/home/me/Documents"), false),
                line(t("approval.risk"), "Has tax files", true),
            ]
        );
        let site =
            json!({"approval_kind": "network", "kind": "approval", "host": "api.example.com", "label": "Example"});
        assert_eq!(kind(&site), Kind::Site);
        assert_eq!(lines(site), [line(t("approval.site"), "Example (api.example.com)", false)]);
    }

    #[test]
    fn a_command_says_where_it_runs() {
        let boundary = |availability| {
            json!({"host": "tool_host", "availability": availability,
                "mounts": {"scope": "host", "source": "configured"},
                "network": {"policy": "unrestricted", "source": "configured"}})
        };
        let local = json!({"runs_on": "local", "boundary": boundary("verified"), "why": "Manual approvals"});
        assert_eq!(
            lines(local),
            [
                line(t("approval.runs_on"), t("approval.on_agent"), false),
                line(t("approval.why"), "Manual approvals", false),
            ]
        );
        let docker = json!({"host": "tool_host", "availability": "configured",
            "mounts": {"scope": "listed", "source": "configured", "paths": ["/workspace"], "host_access": true},
            "network": {"policy": "off", "source": "configured"}});
        let files = ta("approval.host_access", ta("approval.from_settings", "/workspace"));
        assert_eq!(
            lines(json!({"runs_on": "docker", "boundary": docker})),
            [
                line(t("approval.runs_on"), t("approval.on_docker"), false),
                line(t("approval.status"), t("approval.status_set"), false),
                line(t("approval.files"), &files, true),
                line(t("approval.network"), &ta("approval.from_settings", t("approval.network_off")), false),
            ]
        );
        let gone = lines(json!({"runs_on": "device", "boundary": boundary("unavailable")}));
        assert_eq!(gone[0], line(t("approval.status"), t("approval.status_off"), true));
        assert_eq!(gone[1], line(t("approval.runs_on"), t("approval.on_device"), true));
    }

    #[test]
    fn what_is_not_known_is_shown_as_it_came() {
        let card = json!({"approval_kind": "payment", "command": "", "amount": 12, "shop": "Example", "note": null,
            "runs_on": "podman", "effect": {"action": "archive", "recipients": ["a"]}, "boundary": {"gpu": true}});
        let lines = lines(card);
        for expected in [
            line("approval_kind", "payment", false),
            line("amount", "12", false),
            line("shop", "Example", false),
            line(t("approval.runs_on"), "podman", false),
            line("effect.action", "archive", false),
            line("effect.recipients", "[\"a\"]", false),
            line("boundary.gpu", "true", false),
        ] {
            assert!(lines.contains(&expected), "{expected:?} is not in {lines:?}");
        }
        assert_eq!(lines.len(), 7);
    }

    #[test]
    fn a_change_to_a_file_is_shown() {
        let card = |old: Value, new: &str, arguments: Value| {
            json!({"edit": {"tool_name": "write_file", "path": "/a.txt", "paths": [], "old_text": old, "new_text": new,
                "arguments": arguments}})
        };
        let edit =
            card(json!("1\n2\n3\n4\n5\n6\n"), "1\n2\n3\nfour\n5\n6\n", json!({"replace_all": true, "path": "a"}));
        assert_eq!(kind(&edit), Kind::File);
        assert_eq!(change(&edit).unwrap(), " 2\n 3\n-4\n+four\n 5\n 6");
        assert_eq!(
            lines(edit),
            [line(t("approval.files"), "/a.txt", false), line("edit.arguments.replace_all", "true", false)]
        );
        assert_eq!(change(&card(Value::Null, "a\nb", json!({}))).unwrap(), "+a\n+b");
        assert_eq!(change(&card(json!("a\na"), "a", json!({}))).unwrap(), " a\n-a");
        let patch = "*** Update File: a\n-x\n+y";
        assert_eq!(change(&card(json!("x"), patch, json!({"patch": patch}))).unwrap(), patch);
        assert_eq!(change(&json!({"command": "ls"})), None);
    }

    #[test]
    fn a_long_text_is_cut_at_a_line() {
        assert_eq!(start("a\nb\nc", 2), "a\nb");
        assert_eq!(start("a\nb", 2), "a\nb");
        assert_eq!(start(&"가".repeat(200), 2), "가".repeat(80));
    }

    #[test]
    fn jobs_are_not_listed_twice() {
        let job = |index, name: &str, summary: &str| Job { index, name: name.into(), summary: summary.into() };
        let jobs = [job(1, "News", "\"News\" (daily): Sum up"), job(2, "Backup", "\"Backup\" (weekly): Copy")];
        let description =
            "Schedule these 2 jobs:\n1. \"News\" (daily): Sum up\n2. \"Backup\" (weekly): Copy\nWhy: you asked";
        assert_eq!(without_jobs(description, &jobs), "Schedule these 2 jobs:\nWhy: you asked");
        assert_eq!(job_text(&jobs[0]), "\"News\" (daily): Sum up");
        assert_eq!(job_text(&job(3, "News", "every day")), "News: every day");
    }

    #[test]
    fn allowing_for_good_names_what_is_allowed() {
        assert_eq!(always(Kind::Command, "rm x", "delete").1, ta("approval.always_desc", "delete"));
        let (title, text) = always(Kind::Command, "rm x", " ");
        assert_eq!(title, t("approval.always_title"));
        assert!(text.ends_with("\n\nrm x"));
        assert_eq!(always(Kind::Job, "<cronjob_manage>", "x").0, t("approval.always_jobs"));
    }
}
