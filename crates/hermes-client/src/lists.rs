//! The lists of the gateway that a plugin's screen may read: chats, projects, agents, schedules. Each method has its
//! own parameters and its own fields in the answer, so nothing passes that is not named here. What is said in a chat
//! is not among them, and neither are the previews that quote it.
use crate::{Client, Error, Result};
use serde_json::{Map, Value, json};
use std::time::Duration;

const LIMIT: Duration = Duration::from_secs(10);
/// A plugin gets this many rows at most, whatever it asks for.
const MOST: usize = 500;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Param {
    Text,
    Flag,
    /// The highest number that is passed on.
    Count(u64),
    /// Known, but only its harmless value is taken.
    Never,
    Only(&'static str),
}

type Keep = fn(&Value, &str) -> Option<Value>;

struct Method {
    name: &'static str,
    params: &'static [(&'static str, Param)],
    needs: Option<&'static str>,
    /// Whether the gateway takes the profile for this one.
    scoped: bool,
    keep: Keep,
}

const SESSION: &[&str] = &[
    "id",
    "resolved_id",
    "session_key",
    "title",
    "source",
    "status",
    "current",
    "model",
    "started_at",
    "ended_at",
    "last_active",
    "message_count",
    "live_message_count",
    "tool_call_count",
    "input_tokens",
    "output_tokens",
    "is_active",
    "cwd",
    "git_branch",
    "git_repo_root",
    "project_id",
    "parent_session_id",
    "pinned",
    "unread",
    "archived",
    "actual_cost_usd",
    "estimated_cost_usd",
    "_lineage_root_id",
    "profile",
];

const METHODS: &[Method] = &[
    Method {
        name: "session.list",
        params: &[("limit", Param::Count(200)), ("title", Param::Text), ("include_hidden", Param::Never)],
        needs: None,
        scoped: true,
        keep: |body, _| Some(json!({"sessions": sessions(&body["sessions"])})),
    },
    Method {
        name: "session.active_list",
        params: &[("current_session_id", Param::Text)],
        needs: None,
        scoped: true,
        keep: |body, _| Some(json!({"sessions": sessions(&body["sessions"])})),
    },
    Method {
        name: "session.info",
        params: &[("session_id", Param::Text)],
        needs: Some("session_id"),
        scoped: false,
        // The gateway finds a chat of any agent here, so the answer has to say that it is one of this agent.
        keep: |body, profile| {
            (body["profile_name"] == profile).then(|| {
                let mut out = fields(
                    body,
                    &[
                        "source",
                        "model",
                        "provider",
                        "lazy",
                        "profile_name",
                        "cwd",
                        "reasoning_effort",
                        "service_tier",
                        "fast",
                        "title",
                        "archived",
                        "started_at",
                        "last_active_at",
                        "branch",
                        "context_length",
                        "tool_count",
                        "version",
                    ],
                );
                out["usage"] = numbers(&body["usage"]);
                out
            })
        },
    },
    Method {
        name: "session.usage",
        params: &[("session_id", Param::Text)],
        needs: Some("session_id"),
        scoped: false,
        // Gateways of today refuse this name, but tell the same numbers with the chat.
        keep: |body, profile| (body["profile_name"] == profile).then(|| numbers(&body["usage"])),
    },
    Method {
        name: "projects.list",
        params: &[],
        needs: None,
        scoped: true,
        keep: |body, _| {
            let project = |row: &Value| {
                let mut out = fields(
                    row,
                    &["id", "slug", "name", "description", "icon", "color", "primary_path", "archived", "created_at"],
                );
                out["folders"] = rows(&row["folders"], |f| fields(f, &["path", "label", "is_primary"]));
                out
            };
            Some(json!({"projects": rows(&body["projects"], project), "active_id": plain(&body["active_id"])}))
        },
    },
    Method {
        name: "projects.tree",
        params: &[
            ("preview_limit", Param::Count(20)),
            ("session_limit", Param::Count(200)),
            ("per_project_limit", Param::Count(50)),
        ],
        needs: None,
        scoped: true,
        keep: |body, _| {
            let lane = |row: &Value| {
                let mut out = fields(row, &["id", "label", "path", "isMain", "isKanban", "isGit", "sessionCount"]);
                out["sessions"] = sessions(&row["sessions"]);
                out
            };
            let repo = |row: &Value| {
                let mut out = fields(row, &["id", "label", "path", "sessionCount"]);
                out["groups"] = rows(&row["groups"], lane);
                out
            };
            let project = |row: &Value| {
                let mut out = fields(
                    row,
                    &[
                        "id",
                        "label",
                        "path",
                        "color",
                        "icon",
                        "isAuto",
                        "isNoProject",
                        "folders",
                        "sessionCount",
                        "lastActive",
                        "totalTokens",
                        "totalCostUsd",
                        "sessionIds",
                        "hasMore",
                    ],
                );
                out["repos"] = rows(&row["repos"], repo);
                out["previewSessions"] = sessions(&row["previewSessions"]);
                out
            };
            Some(json!({
                "projects": rows(&body["projects"], project), "active_id": plain(&body["active_id"]),
                "scoped_session_ids": plain(&body["scoped_session_ids"]),
            }))
        },
    },
    Method {
        name: "profiles.list",
        params: &[("include_sessions", Param::Never)],
        needs: None,
        scoped: false,
        keep: |body, _| {
            let known =
                ["name", "is_default", "model", "provider", "description", "display_name", "skill_count", "has_avatar"];
            Some(json!({"profiles": rows(&body["profiles"], |row| fields(row, &known))}))
        },
    },
    Method {
        name: "subagent.list",
        params: &[("session_id", Param::Text)],
        needs: Some("session_id"),
        scoped: true,
        keep: |body, _| {
            let agent = |row: &Value| {
                let mut out = fields(
                    row,
                    &[
                        "subagent_id",
                        "parent_id",
                        "depth",
                        "delegation_id",
                        "task_index",
                        "model",
                        "started_at",
                        "status",
                        "tool_count",
                        "last_tool",
                    ],
                );
                out["goal"] = headline(&row["goal"]);
                out
            };
            let failed = |row: &Value| {
                let mut out = fields(row, &["delegation_id", "task_index", "status", "dispatched_at", "completed_at"]);
                out["goal"] = headline(&row["goal"]);
                out
            };
            let finished = |row: &Value| fields(row, &["delegation_id", "task_index", "status"]);
            let mut kept = json!({"subagents": rows(&body["subagents"], agent), "delegations": rows(&body["delegations"], failed)});
            if body["outcomes"].is_array() {
                // From v1.1.1 on. The newest stand at the end.
                let all = body["outcomes"].as_array().map_or(&[][..], Vec::as_slice);
                kept["outcomes"] = all[all.len().saturating_sub(MOST)..].iter().map(finished).collect();
            }
            Some(kept)
        },
    },
    Method {
        name: "cron.manage",
        params: &[("action", Param::Only("list")), ("include_disabled", Param::Flag)],
        needs: Some("action"),
        scoped: true,
        keep: |body, _| {
            let known = [
                "job_id",
                "name",
                "skill",
                "skills",
                "model",
                "schedule",
                "repeat",
                "next_run_at",
                "last_run_at",
                "last_status",
                "enabled",
                "state",
                "paused_at",
            ];
            let job = |row: &Value| {
                let mut out = fields(row, &known);
                if is_nameless(row) {
                    out["name"] = plain(&row["job_id"]);
                }
                out
            };
            let jobs = rows(&body["jobs"], job);
            Some(json!({"success": true, "count": jobs.as_array().map_or(0, Vec::len), "jobs": jobs}))
        },
    },
];

/// Strings, numbers and flat lists of them. An object under a known name would be something unknown.
fn plain(value: &Value) -> Value {
    match value {
        Value::Object(_) => Value::Null,
        Value::Array(all) => all.iter().filter(|v| !v.is_object() && !v.is_array()).take(5000).cloned().collect(),
        other => other.clone(),
    }
}
fn fields(row: &Value, known: &[&str]) -> Value {
    let kept: Map<_, _> = known.iter().filter_map(|key| Some(((*key).to_owned(), plain(row.get(*key)?)))).collect();
    Value::Object(kept)
}
fn rows(all: &Value, keep: impl Fn(&Value) -> Value) -> Value {
    all.as_array().into_iter().flatten().take(MOST).map(keep).collect()
}
fn sessions(all: &Value) -> Value {
    rows(all, |row| {
        let mut out = fields(row, SESSION);
        // The first words of the chat stand here. An empty text keeps `title || preview` working.
        out["preview"] = "".into();
        out
    })
}
fn numbers(body: &Value) -> Value {
    let kept = body.as_object().into_iter().flatten();
    let kept =
        kept.filter(|(key, value)| value.is_number() || value.is_boolean() || *key == "model" && value.is_string());
    Value::Object(kept.map(|(key, value)| (key.clone(), value.clone())).collect())
}
/// Enough of a task to tell it from another.
fn headline(value: &Value) -> Value {
    let text = value.as_str().unwrap_or_default().lines().next().unwrap_or_default();
    text.chars().take(120).collect::<String>().into()
}

/// Whether the gateway made up the name of a scheduled job: the first 50 characters of its prompt, or its script.
fn is_nameless(job: &Value) -> bool {
    let start = |key: &str| job[key].as_str().unwrap_or_default().trim().chars().take(50).collect::<String>();
    let name = job["name"].as_str().unwrap_or_default().trim();
    ["prompt_preview", "script"].iter().any(|key| !name.is_empty() && start(key).trim() == name)
}

/// A request that passed the check.
pub struct List {
    method: &'static Method,
    params: Value,
    profile: String,
}

impl List {
    /// `None` for a method, a parameter or a value that is not listed above.
    pub fn parse(profile: &str, name: &str, params: &Value) -> Option<Self> {
        let method = METHODS.iter().find(|m| m.name == name)?;
        let given = match params {
            Value::Null => &Map::new(),
            _ => params.as_object()?,
        };
        let mut out = Map::new();
        for (key, value) in given.iter().filter(|(_, value)| !value.is_null()) {
            if key == "profile" {
                if value != profile {
                    return None;
                }
                continue;
            }
            let (_, kind) = method.params.iter().find(|(name, _)| name == key)?;
            let value = match kind {
                Param::Text => {
                    let text = value.as_str()?;
                    if text.is_empty() || text.len() > 256 || text.chars().any(char::is_control) {
                        return None;
                    }
                    value.clone()
                }
                Param::Flag => value.as_bool()?.into(),
                Param::Count(most) => value.as_u64()?.clamp(1, *most).into(),
                Param::Never if value == false => continue,
                Param::Never => return None,
                Param::Only(word) => {
                    if value != word {
                        return None;
                    }
                    value.clone()
                }
            };
            out.insert(key.clone(), value);
        }
        if method.needs.is_some_and(|key| !out.contains_key(key)) {
            return None;
        }
        if method.scoped {
            out.insert("profile".into(), profile.into());
        }
        Some(Self { method, params: Value::Object(out), profile: profile.into() })
    }
}

impl Client {
    pub async fn plugin_list(&self, list: List) -> Result<Value> {
        let name = if list.method.name == "session.usage" { "session.info" } else { list.method.name };
        let body = self.call_within(name, list.params, LIMIT).await?;
        (list.method.keep)(&body, &list.profile).ok_or_else(|| Error::Protocol("not a chat of this agent".into()))
    }

    /// The stored chats of the agent, for `host.listPersistedSessions`.
    pub async fn plugin_sessions(&self, profile: &str, limit: u64) -> Result<Value> {
        // This endpoint reads every profile for either spelling, even for an agent named "all".
        if matches!(profile.trim(), "" | "all") {
            return Err(Error::Protocol("expected one agent".into()));
        }
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("limit", &limit.min(MOST as u64).to_string())
            .append_pair("offset", "0")
            .append_pair("min_messages", "0")
            .append_pair("archived", "exclude")
            .append_pair("order", "created")
            .append_pair("profile", profile)
            .finish();
        let body = self.get(&format!("/api/profiles/sessions?{query}")).await?;
        if !body["sessions"].as_array().is_some_and(|rows| rows.iter().all(|row| row["profile"] == profile))
            || body["profile_totals"].as_object().is_some_and(|counts| counts.keys().any(|name| name != profile))
        {
            return Err(Error::Protocol("not a list of this agent's chats".into()));
        }
        let mut out = fields(&body, &["limit", "offset", "total"]);
        out["sessions"] = sessions(&body["sessions"]);
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sent(name: &str, params: Value) -> Option<Value> {
        List::parse("work", name, &params).map(|list| list.params)
    }

    #[test]
    fn only_reading_methods_with_known_parameters() {
        assert_eq!(sent("session.list", json!({"limit": 20})), Some(json!({"limit": 20, "profile": "work"})));
        assert_eq!(sent("session.list", Value::Null), Some(json!({"profile": "work"})));
        assert_eq!(
            sent("session.list", json!({"limit": 9999, "profile": "work"})),
            Some(json!({"limit": 200, "profile": "work"}))
        );
        assert_eq!(sent("session.info", json!({"session_id": "a"})), Some(json!({"session_id": "a"})));
        assert_eq!(
            sent("cron.manage", json!({"action": "list", "include_disabled": true})),
            Some(json!({"action": "list", "include_disabled": true, "profile": "work"}))
        );
        for (name, params) in [
            ("session.list", json!({"profile": "home"})),
            ("session.list", json!({"include_hidden": true})),
            ("session.list", json!({"limit": "20"})),
            ("session.list", json!({"offset": 3})),
            ("session.list", json!([])),
            ("session.info", json!({})),
            ("session.info", json!({"session_id": "a\nb"})),
            ("session.usage", json!({"session_id": 3})),
            ("profiles.list", json!({"include_sessions": true})),
            ("cron.manage", json!({})),
            ("cron.manage", json!({"action": "remove", "name": "x"})),
            ("cron.manage", json!({"action": "list", "prompt": "x"})),
            ("projects.tree", json!({"pinned_ids": ["a"]})),
            ("session.history", json!({"session_id": "a"})),
            ("session.transcript", json!({"session_id": "a"})),
            ("session.delete", json!({"session_id": "a"})),
            ("session.create", json!({})),
            ("projects.create", json!({})),
            ("approval.pending", json!({})),
            ("config.get", json!({})),
            ("cli.exec", json!({})),
            ("prompt.submit", json!({})),
        ] {
            assert_eq!(sent(name, params.clone()), None, "{name} {params}");
        }
    }

    #[test]
    fn an_answer_holds_the_named_fields_and_nothing_that_was_said() {
        let keep = |name: &str, body: Value| (METHODS.iter().find(|m| m.name == name).unwrap().keep)(&body, "work");
        let chat = json!({
            "id": "a", "title": "Plan", "preview": "SECRET words", "message_count": 3, "source": "gui", "unread": true,
            "last_message": "SECRET", "messages": [{"text": "SECRET"}], "model": {"SECRET": 1}, "system_prompt": "SECRET",
        });
        let clean = json!({"id": "a", "title": "Plan", "preview": "", "message_count": 3, "source": "gui", "unread": true, "model": null});
        for name in ["session.list", "session.active_list"] {
            assert_eq!(keep(name, json!({"sessions": [chat], "token": "SECRET"})), Some(json!({"sessions": [clean]})));
        }
        let tree = json!({"projects": [{"id": "p", "label": "App", "folders": ["/x"], "secret": "SECRET", "previewSessions": [chat],
            "repos": [{"id": "r", "groups": [{"id": "g", "label": "main", "sessions": [chat], "env": "SECRET"}]}]}], "active_id": "p"});
        let tree = keep("projects.tree", tree).unwrap();
        assert_eq!(tree["projects"][0]["repos"][0]["groups"][0]["sessions"][0], clean);
        assert_eq!(tree["projects"][0]["folders"], json!(["/x"]));
        let info = json!({"profile_name": "work", "model": "m", "system_prompt": "SECRET", "launch_request": {"a": "SECRET"},
            "credential_hint": "SECRET", "usage": {"input": 4, "model": "m", "note": "SECRET"}});
        let info = keep("session.info", info).unwrap();
        assert_eq!((&info["model"], &info["usage"]), (&json!("m"), &json!({"input": 4, "model": "m"})));
        let cron = json!({"jobs": [{"job_id": "j", "name": "Report", "prompt_preview": "SECRET", "deliver": "chat:SECRET", "script": "SECRET", "schedule": "daily"}]});
        let cron = keep("cron.manage", cron).unwrap();
        assert_eq!(cron["jobs"], json!([{"job_id": "j", "name": "Report", "schedule": "daily"}]));
        let named = |name: &str, prompt: &str, script: &str| {
            let job = json!({"job_id": "j", "name": name, "prompt_preview": prompt, "script": script});
            keep("cron.manage", json!({"jobs": [job]})).unwrap()["jobs"][0]["name"].clone()
        };
        let long = "가나다라마바사아자차".repeat(11);
        let cut = |n: usize| long.chars().take(n).collect::<String>();
        assert_eq!(named("SECRET task", "SECRET task", ""), "j", "a short prompt is its own name");
        assert_eq!(named(&cut(50), &(cut(100) + "..."), ""), "j");
        assert_eq!(named("SECRET", " SECRET\n", ""), "j");
        assert_eq!(named("SECRET.sh", "", "SECRET.sh"), "j");
        assert_eq!(named("Water", "Water the plants", ""), "Water", "somebody has written this one");
        assert_eq!((named("Report", "", ""), named("", "", "")), (json!("Report"), json!("")));
        let agents = json!({"subagents": [{"subagent_id": "s", "goal": format!("Look\nSECRET{}", "x".repeat(500))}]});
        let agents = keep("subagent.list", agents).unwrap();
        assert_eq!(agents["subagents"][0]["goal"], "Look");
        assert!(agents.get("outcomes").is_none(), "a gateway before v1.1.1 has none");
        let ended = json!({"delegation_id": "d", "task_index": 1, "status": "completed", "summary": "SECRET"});
        let waits = json!({"subagent_id": "s", "task_index": 2, "started_at": null, "status": "queued"});
        let agents = keep("subagent.list", json!({"subagents": [waits], "outcomes": [ended]})).unwrap();
        assert_eq!(agents["outcomes"], json!([{"delegation_id": "d", "task_index": 1, "status": "completed"}]));
        assert_eq!(
            (&agents["subagents"][0]["task_index"], &agents["subagents"][0]["status"]),
            (&json!(2), &json!("queued"))
        );
        let profiles = keep(
            "profiles.list",
            json!({"profiles": [{"name": "work", "path": "/home/SECRET", "ui_meta": {"a": "SECRET"}}]}),
        );
        for body in [tree, info, cron, agents, profiles.unwrap()] {
            assert!(!body.to_string().contains("SECRET"), "{body}");
        }
        assert_eq!(
            keep("session.info", json!({"profile_name": "home", "model": "m"})),
            None,
            "a chat of another agent"
        );
        let many = json!({"sessions": vec![chat; 900]});
        assert_eq!(keep("session.list", many).unwrap()["sessions"].as_array().unwrap().len(), MOST);
    }
}
