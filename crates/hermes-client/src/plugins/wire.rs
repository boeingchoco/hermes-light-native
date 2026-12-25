//! Between the JSON of the gateway and the types of `plugins.rs`. Pure functions only.

use super::{
    Accepted, Activation, Capabilities, Checked, DesktopEntry, Entry, Field, FieldKind, Finding, Inspection, Install,
    Installed, Link, Lookup, Origin, Outcome, Plugin, PluginServer, Restart, Source, Status, Switched, Tier, Updated,
    UpdatedAll,
};
use crate::error::{Error, Result};
use crate::wire::{integer, list, merge, optional, required, strings, text};
use serde_json::{Value, json};
use std::ops::ControlFlow;
use url::form_urlencoded::Serializer;

const REFUSED: &str = "refused";
/// What the gateway makes of a plugin that declares no rights: the SHA-256 of nothing.
const NO_RIGHTS: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

pub(super) fn params(action: &str, profile: &str, extra: Value) -> Value {
    let mut params = json!({"action": action});
    if !profile.is_empty() {
        params["profile"] = profile.into();
    }
    merge(&mut params, &extra);
    params
}

pub(super) fn with_profile(path: &str, profile: &str, query: &[(&str, &str)]) -> String {
    let mut params = Serializer::new(String::new());
    params.extend_pairs(query);
    if !profile.is_empty() {
        params.append_pair("profile", profile);
    }
    match params.finish() {
        params if params.is_empty() => path.to_owned(),
        params => format!("{path}?{params}"),
    }
}

/// Refusals of plugin calls are sentences for the user ("'units' must be one of the declared choices"),
/// without a reason for code.
pub(super) fn spoken(error: Error) -> Error {
    match error {
        Error::Rpc { code: code @ (4017..=4021 | 5026), reason, data, .. }
            if reason == "internal_error" && data["text"].is_string() =>
        {
            Error::Rpc { code, reason: REFUSED.into(), message: text(&data["text"]), data: Value::Null }
        }
        error => error,
    }
}

/// A failure that an ordinary answer reports.
pub(super) fn error(reason: &str, message: &str) -> Error {
    Error::Rpc { code: 0, reason: reason.into(), message: message.into(), data: Value::Null }
}

/// `None` for a route that this gateway does not have. A missing file has a sentence of its own.
pub(super) fn offered(answer: Result<Value>) -> Result<Option<Value>> {
    match answer {
        Err(Error::Http { status: 404, message, .. }) if message == "Not Found" => Ok(None),
        answer => answer.map(Some),
    }
}

pub(super) fn plugins(answer: &Value) -> Vec<Plugin> {
    list(&answer["plugins"]).iter().filter_map(plugin).collect()
}

pub(super) fn plugin(row: &Value) -> Option<Plugin> {
    let update = (row["update_available"] == true).then(|| {
        optional(&row["catalog_version"])
            .or_else(|| optional(&row["catalog_sha"]).map(|sha| short(&sha)))
            .or_else(|| optional(&row["update_target"]).map(|target| short(&target)))
            .unwrap_or_default()
    });
    Some(Plugin {
        name: optional(&row["name"])?,
        key: optional(&row["key"]),
        version: text(&row["version"]),
        description: text(&row["description"]).trim().to_owned(),
        source: match row["source"].as_str() {
            Some("bundled") => Source::Bundled,
            Some("git") => Source::Git,
            Some("project") => Source::Project,
            Some("entrypoint") => Source::Package,
            _ => Source::User,
        },
        status: match row["status"].as_str() {
            Some("enabled") => Status::Enabled,
            Some("disabled") => Status::Disabled,
            _ => Status::Unused,
        },
        portable: row["portable"] == true,
        install_dir: text(&row["install_dir"]),
        desktop_half: row["has_desktop_half"] == true,
        fields: list(&row["settings_schema"]).iter().filter_map(field).collect(),
        servers: list(&row["servers"]).iter().filter_map(server).collect(),
        tools: strings(&row["tools"]),
        catalogue_name: optional(&row["catalog_name"]),
        tier: tier(&row["catalog_tier"]),
        installed_sha: optional(&row["installed_sha"]),
        // A copy from the catalogue names the commit of its entry here as well.
        pinned_sha: optional(&row["pinned_sha"]).filter(|_| row["catalog_name"].is_null()),
        update,
    })
}

pub(super) fn checked(answer: &Value) -> Checked {
    let unknown = |row: &Value| {
        // A folder that was put there by hand has no source to look at.
        let by_hand = matches!(row["class"].as_str(), Some("manual" | "self-cloned"));
        let broken = optional(&row["needs_fixing"]);
        let silent = (row["update_available"].is_null() && !by_hand).then(|| text(&row["reason"]));
        Some((optional(&row["name"])?, broken.or(silent)?))
    };
    Checked { plugins: plugins(answer), unknown: list(&answer["check_results"]).iter().filter_map(unknown).collect() }
}

/// What one look at a restart means: how it went, or what to say if this was the last look.
pub(super) fn restarted(answer: Result<Value>) -> ControlFlow<Result<()>, Result<()>> {
    match answer.map(|answer| answer["exit_code"].as_i64()) {
        Ok(Some(0)) => ControlFlow::Break(Ok(())),
        Ok(Some(_)) => ControlFlow::Break(Err(error("restart_failed", "The gateway did not restart."))),
        // It still runs, or a new process answers that does not know of the restart. An earlier answer proves
        // nothing: it can come from the old process, before it went away.
        Ok(None) => ControlFlow::Continue(Ok(())),
        Err(_) => ControlFlow::Continue(Err(error("restart_silent", "The gateway does not answer after its restart."))),
    }
}

/// A commit as people write it. A version stays as it is.
pub(super) fn short(target: &str) -> String {
    let is_commit = target.len() == 40 && target.bytes().all(|byte| byte.is_ascii_hexdigit());
    if is_commit { target[..8].to_owned() } else { target.to_owned() }
}

fn tier(value: &Value) -> Option<Tier> {
    match value.as_str()? {
        "official" => Some(Tier::Official),
        "verified" => Some(Tier::Verified),
        "community" => Some(Tier::Community),
        _ => None,
    }
}

fn field(row: &Value) -> Option<Field> {
    let key = optional(&row["key"])?;
    let kind = match row["type"].as_str() {
        Some("number") => FieldKind::Number,
        Some("boolean") => FieldKind::Switch,
        Some("enum") => FieldKind::Choice,
        Some("secret") => FieldKind::Secret,
        Some("json") => FieldKind::Json,
        _ => FieldKind::Text,
    };
    Some(Field {
        kind,
        label: optional(&row["label"]).unwrap_or_else(|| key.clone()),
        key,
        description: text(&row["description"]),
        required: row["required"] == true,
        // The gateway sends none for a secret. Should one ever do so, it goes no further than this.
        value: if kind == FieldKind::Secret { Value::Null } else { row["value"].clone() },
        choices: strings(&row["choices"]),
        env: optional(&row["env"]),
        has_value: row["has_value"] == true,
    })
}

fn server(row: &Value) -> Option<PluginServer> {
    Some(PluginServer {
        name: optional(&row["name"])?,
        link: match row["state"].as_str() {
            Some("connected") => Link::Connected,
            Some("version_too_old" | "missing_app" | "unsupported_gpu") => Link::Impossible,
            _ => Link::Other,
        },
        sentence: text(&row["sentence"]),
    })
}

fn activation(value: &Value) -> Activation {
    let servers = list(&value["live_now"]["mcp_servers"]).iter().filter(|server| server["connected"] == false);
    Activation {
        next_chat: value["deferred"].as_object().is_some_and(|kinds| !kinds.is_empty()),
        failed_servers: servers.map(|server| (text(&server["name"]), text(&server["error"]))).collect(),
        missing_dependencies: strings(&value["missing_dependencies"]),
        load_error: optional(&value["load_error"]),
    }
}

fn restart(answer: &Value) -> Restart {
    let named = strings(&answer["activation"]["missing_in"]);
    let lacks = |process: &str| named.iter().any(|name| name == process);
    // The gateway names no process when it could not be reached, or has to forget a plugin.
    let gateway = named.is_empty() || lacks("gateway") || answer["gateway_reloaded"] == false;
    Restart { gateway: answer["restart_required"] == true && gateway, backend: lacks("backend") }
}

pub(super) fn switched(answer: &Value) -> Switched {
    Switched {
        unchanged: answer["unchanged"] == true,
        restart: restart(answer),
        activation: activation(&answer["activation"]),
        plugin: plugin(&answer["plugin"]),
    }
}

pub(super) fn source(origin: &Origin) -> Value {
    match origin {
        Origin::Catalogue(entry) => json!({"identifier": entry.source(), "ref": entry.sha}),
        Origin::Git { source, commit: None } => json!({"identifier": source}),
        Origin::Git { source, commit: Some(commit) } => json!({"identifier": source, "ref": commit}),
    }
}

pub(super) fn inspection(answer: &Value) -> Result<Inspection> {
    if answer["ok"] != true {
        let message = optional(&answer["error"]).unwrap_or_else(|| "The source cannot be read.".into());
        return Err(error(REFUSED, &message));
    }
    let capabilities = &answer["capabilities"];
    let allows = |id: String| {
        let text = text(&capabilities["descriptions"][&id]);
        (id, text)
    };
    Ok(Inspection {
        name: optional(&answer["agent_name"]).or_else(|| optional(&answer["desktop_name"])).unwrap_or_default(),
        agent_half: answer["agent"] == true,
        desktop_half: answer["desktop"] == true,
        sha: required(answer, "sha")?,
        warnings: strings(&answer["warnings"]),
        insecure: answer["insecure"] == true,
        capabilities: optional(&capabilities["hash"]).map(|hash| Capabilities {
            declared: strings(&capabilities["declared"]).into_iter().map(allows).collect(),
            hash,
        }),
    })
}

pub(super) fn install(install: &Install) -> Result<Value> {
    let reviewed = &install.reviewed;
    if reviewed.sha.is_empty() {
        return Err(Error::Invalid("The source was not reviewed.".into()));
    }
    let mut params = match &install.origin {
        Origin::Catalogue(entry) => json!({"identifier": entry.source(), "catalog_name": entry.name}),
        origin => source(origin),
    };
    merge(&mut params, &json!({"enable": install.enable, "force": install.force}));
    // A commit named by the user is one the source cannot move away from.
    if params["ref"].is_null() {
        params["inspected_sha"] = reviewed.sha.clone().into();
    }
    // Also when the review found none: it reads less than the install does, which then has to stop.
    let hash = reviewed.capabilities.as_ref().map_or(NO_RIGHTS, |capabilities| &capabilities.hash);
    params["capability_consent"] = json!({"sha": reviewed.sha, "hash": hash});
    Ok(params)
}

/// The source that the gateway names after an install, if it is not the reviewed one. `after` is the entry as it
/// was found then.
pub(super) fn instead(entry: &Entry, reviewed: &Inspection, now: Option<&Plugin>, after: &Lookup) -> Option<String> {
    let at = |source: &str, sha: &str| Some(format!("{source} @ {}", short(sha)));
    // A pin can name a tag, and the commit has another number then.
    let known = |sha: &str| [&reviewed.sha, &entry.sha].into_iter().any(|own| own.eq_ignore_ascii_case(sha));
    match (now.and_then(|row| row.installed_sha.as_deref()), after) {
        (Some(sha), _) if !known(sha) => at(&entry.source(), sha),
        (_, Lookup::Found(after)) if !after.is_same_code(entry) => at(&after.source(), &after.sha),
        _ => None,
    }
}

pub(super) fn installed(answer: &Value) -> Installed {
    Installed {
        name: text(&answer["plugin_name"]),
        enabled: answer["enabled"] == true,
        warnings: strings(&answer["warnings"]),
        missing_env: strings(&answer["missing_env"]),
        known_issues: strings(&answer["known_issues"]),
        restart: restart(answer),
        activation: activation(&answer["activation"]),
        status: None,
        instead: None,
    }
}

/// `target` is the commit that the catalogue named just before.
pub(super) fn updated(answer: &Value, target: Option<String>, accepted: &Accepted) -> Result<Updated> {
    let sha = optional(&answer["sha"]);
    if answer["ok"] == true {
        return Ok(Updated::Done {
            unchanged: answer["unchanged"] == true,
            warnings: strings(&answer["warnings"]),
            restart: restart(answer),
            activation: activation(&answer["activation"]),
            instead: sha.filter(|sha| accepted.is_any() && accepted.sha.as_ref().is_some_and(|agreed| agreed != sha)),
        });
    }
    if answer["consent_required"] == true {
        return Ok(Updated::NeedsConsent { sha, added: strings(&answer["delta_lines"]) });
    }
    if answer["scan_blocked"] == true {
        let mut findings: Vec<_> = list(&answer["scan_findings"]).iter().map(finding).collect();
        findings.sort_by_key(|finding| weight(&finding.severity));
        return Ok(Updated::Blocked {
            sha: target,
            can_accept: answer["scan_verdict"] == "caution",
            findings,
            text: text(&answer["error"]),
        });
    }
    Err(Error::Protocol("an update without an outcome".into()))
}

fn finding(row: &Value) -> Finding {
    Finding {
        severity: text(&row["severity"]),
        category: text(&row["category"]),
        file: text(&row["file"]),
        line: integer(&row["line"]),
        description: text(&row["description"]),
    }
}

/// The worst first.
fn weight(severity: &str) -> usize {
    let known = ["critical", "high", "medium", "low"];
    known.iter().position(|known| severity.eq_ignore_ascii_case(known)).unwrap_or(known.len())
}

pub(super) fn updated_all(answer: &Value) -> UpdatedAll {
    let result = |row: &Value| {
        let outcome = match row["status"].as_str() {
            Some("updated") => Outcome::Updated,
            Some("current") => Outcome::Current,
            Some("needs_review") => Outcome::NeedsReview,
            _ => Outcome::Failed,
        };
        (text(&row["name"]), outcome, text(&row["detail"]))
    };
    UpdatedAll {
        results: list(&answer["results"]).iter().map(result).collect(),
        skipped: list(&answer["skipped"]).iter().map(|row| (text(&row["name"]), text(&row["reason"]))).collect(),
        current: integer(&answer["current"]),
    }
}

pub(super) fn catalogue(answer: &Value) -> Vec<Entry> {
    list(&answer["entries"]).iter().filter_map(entry).collect()
}

fn entry(row: &Value) -> Option<Entry> {
    let capabilities = &row["capabilities"];
    Some(Entry {
        name: optional(&row["name"])?,
        title: text(&row["title"]),
        description: text(&row["description"]).trim().to_owned(),
        maintainer: text(&row["maintainer"]),
        tier: tier(&row["tier"]),
        category: text(&row["category"]),
        version: text(&row["version"]),
        repo: text(&row["repo"]),
        sha: text(&row["sha"]),
        subdir: text(&row["subdir"]),
        docs_url: text(&row["docs_url"]),
        requires_hermes: text(&row["requires_hermes"]),
        platforms: strings(&row["platforms"]),
        screenshots: strings(&row["screenshots"]),
        known_issues: strings(&row["known_issues"]),
        tools: strings(&capabilities["provides_tools"]),
        hooks: strings(&capabilities["provides_hooks"]),
        middleware: strings(&capabilities["provides_middleware"]),
        requires_env: strings(&capabilities["requires_env"]),
    })
}

pub(super) fn lookup(answer: &Value) -> Result<Lookup> {
    match answer["status"].as_str() {
        Some("found") => entry(&answer["entry"])
            .map(|entry| Lookup::Found(Box::new(entry)))
            .ok_or_else(|| Error::Protocol("a plugin without a name".into())),
        Some("unknown" | "invalid_name") => Ok(Lookup::Unknown),
        Some("unavailable") => Ok(Lookup::Unavailable),
        _ => Err(Error::Protocol("a catalogue answer without a status".into())),
    }
}

pub(super) fn desktop_entries(answer: &Value) -> Vec<DesktopEntry> {
    let entry = |row: &Value| DesktopEntry {
        name: text(&row["name"]),
        path: text(&row["path"]),
        is_dir: row["isDirectory"] == true,
    };
    list(&answer["entries"]).iter().map(entry).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Answers of a gateway of version 1.1.0. Names, addresses and the parts that need a real catalogue
    /// entry are made up.
    fn recorded(name: &str) -> Value {
        let all: Value = serde_json::from_str(include_str!("../../tests/fixtures/plugins.json")).unwrap();
        all[name].clone()
    }

    fn answer(name: &str) -> Value {
        recorded(name)["result"].clone()
    }

    fn refusal(name: &str) -> Error {
        spoken(Error::rpc(&recorded(name)["error"]))
    }

    #[test]
    fn the_list_is_read_as_the_desktop_app_shows_it() {
        let rows = plugins(&answer("list"));
        let listed: Vec<_> = rows.iter().filter(|row| row.is_listed()).map(|row| row.name.as_str()).collect();
        assert_eq!(listed, ["disk-cleanup", "garden-helper", "weather-notes"]);

        let garden = &rows[2];
        assert_eq!((garden.source, garden.tier), (Source::User, Some(Tier::Verified)));
        assert_eq!(garden.description, "Waters the plants.");
        assert_eq!(garden.update.as_deref(), Some("1.2.0"));
        assert_eq!(garden.pinned_sha, None);
        let links: Vec<_> = garden.servers.iter().map(|server| server.link).collect();
        assert_eq!(links, [Link::Connected, Link::Other, Link::Impossible]);

        let weather = &rows[3];
        assert!(weather.is_enabled() && weather.is_removable() && weather.desktop_half);
        assert_eq!(weather.source, Source::Git);
        assert_eq!(weather.update, None);
        assert!(!rows[1].is_removable());
    }

    #[test]
    fn a_new_commit_is_an_update_with_a_short_name() {
        assert_eq!(plugins(&answer("check"))[0].update.as_deref(), Some("6d550298"));
        assert_eq!(short("2026.11"), "2026.11");
    }

    #[test]
    fn settings_have_their_kinds_and_a_secret_no_value() {
        let rows = plugins(&answer("list"));
        let fields = &rows[3].fields;
        let kinds: Vec<_> = fields.iter().map(|field| field.kind).collect();
        use FieldKind::*;
        assert_eq!(kinds, [Choice, Number, Switch, Text, Json, Secret]);
        assert_eq!((&fields[0].value, &fields[1].value), (&json!("imperial"), &json!(5)));
        assert_eq!(fields[0].choices, ["metric", "imperial"]);
        assert_eq!(fields[2].label, "Loud mode");
        assert!(fields[3].required && fields[3].value.is_null());
        assert_eq!(fields[5].env.as_deref(), Some("WEATHER_NOTES_API_KEY"));

        let leak = field(&json!({"key": "k", "type": "secret", "value": "hidden", "has_value": true})).unwrap();
        assert!(leak.has_value && leak.value.is_null());
    }

    #[test]
    fn switching_says_what_waits_for_a_restart() {
        let off = switched(&answer("disable"));
        assert!(off.restart.gateway && !off.restart.backend && !off.unchanged);
        assert_eq!(off.plugin.unwrap().status, Status::Disabled);

        let on = switched(&answer("server_failed"));
        assert_eq!(on.activation.missing_dependencies, ["plantlib"]);
        assert_eq!(on.activation.failed_servers, [("shed".into(), "connection refused".into())]);
        assert!(!on.activation.next_chat);
    }

    #[test]
    fn an_answer_says_which_process_has_to_start_anew() {
        let due = |reloaded: bool, missing_in: &[&str]| {
            let required = !reloaded || !missing_in.is_empty();
            let activation = json!({"missing_in": missing_in});
            let answer = json!({"restart_required": required, "gateway_reloaded": reloaded, "activation": activation});
            let restart = restart(&answer);
            (restart.gateway, restart.backend)
        };
        assert_eq!(due(true, &[]), (false, false));
        assert_eq!(due(false, &[]), (true, false));
        assert_eq!(due(true, &["gateway"]), (true, false));
        // A restart of the gateway would stop its turns and change nothing.
        assert_eq!(due(true, &["backend"]), (false, true));
        assert_eq!(due(false, &["backend"]), (true, true));
        assert_eq!(due(true, &["gateway", "backend"]), (true, true));
    }

    #[test]
    fn an_inspection_names_what_the_plugin_may_do() {
        let seen = inspection(&answer("inspect")).unwrap();
        assert_eq!((seen.name.as_str(), seen.agent_half, seen.desktop_half), ("weather-notes", true, true));
        assert!(seen.insecure && seen.sha.starts_with("00be7b13"));
        let capabilities = seen.capabilities.unwrap();
        assert_eq!(capabilities.declared[0].0, "llm.side_question");
        assert!(capabilities.declared[0].1.starts_with("Ask your agent a short question"));

        let unreadable = inspection(&answer("unreadable")).unwrap_err();
        assert_eq!(unreadable.reason(), "refused");
        assert!(unreadable.to_string().starts_with("Could not download the plugin"));
    }

    #[test]
    fn an_install_is_held_to_the_review() {
        let reviewed = inspection(&answer("inspect")).unwrap();
        let git = |commit: Option<&str>| Origin::Git { source: "a/b".into(), commit: commit.map(str::to_owned) };
        let asked = |origin, reviewed| install(&Install { origin, reviewed, enable: true, force: false });
        let open = asked(git(None), reviewed.clone()).unwrap();
        assert_eq!(open["inspected_sha"], reviewed.sha);
        assert_eq!(open["capability_consent"]["sha"], reviewed.sha);

        let pinned = asked(git(Some("4")), reviewed.clone()).unwrap();
        assert!(pinned["ref"] == "4" && pinned["inspected_sha"].is_null());

        let entry = catalogue(&recorded("catalogue")).swap_remove(0);
        let listed = asked(Origin::Catalogue(Box::new(entry)), reviewed).unwrap();
        assert_eq!(listed["identifier"], "https://github.com/example/garden-helper#plugin");
        assert_eq!(listed["catalog_name"], "garden-helper");

        assert_eq!(asked(git(None), Inspection::default()).unwrap_err().reason(), "invalid");
    }

    #[test]
    fn an_install_reports_what_is_missing() {
        let done = installed(&answer("install"));
        assert!(done.enabled && !done.restart.is_due() && done.activation.next_chat);
        assert_eq!(done.missing_env, ["WEATHER_NOTES_KEY"]);
        assert_eq!(done.warnings.len(), 2);
    }

    #[test]
    fn refusals_keep_the_sentence_of_the_gateway() {
        assert_eq!(refusal("settings_refused").to_string(), "'units' must be one of the declared choices");
        assert_eq!(refusal("exists").reason(), "refused");
        assert_eq!(refusal("moved").reason(), "source_moved");
        // Everything else stays what it is to all calls.
        let crash = spoken(Error::rpc(&json!({"code": -32603, "message": "internal error"})));
        assert_eq!(crash.reason(), "internal_error");
    }

    #[test]
    fn an_update_asks_before_it_adds_anything() {
        let current = updated(&answer("update_current"), None, &Accepted::default()).unwrap();
        assert!(matches!(current, Updated::Done { unchanged: true, .. }));

        let consent = updated(&answer("update_consent"), None, &Accepted::default()).unwrap();
        let Updated::NeedsConsent { added, .. } = consent else { panic!() };
        assert_eq!(added, ["tools: water_all", "requires auth: garden"]);

        let blocked = answer("update_blocked");
        let refused = updated(&blocked, None, &Accepted::default()).unwrap();
        let Updated::Blocked { can_accept, findings, text, .. } = refused else { panic!() };
        assert!(!can_accept && text.starts_with("Security scan blocked"));
        let order: Vec<_> = findings.iter().map(|finding| finding.severity.as_str()).collect();
        assert_eq!(order, ["critical", "high", "high", "medium"]);

        let mut caution = blocked;
        caution["scan_verdict"] = "caution".into();
        assert!(matches!(
            updated(&caution, None, &Accepted::default()).unwrap(),
            Updated::Blocked { can_accept: true, .. }
        ));
        assert!(updated(&json!({"ok": false}), None, &Accepted::default()).is_err());
    }

    #[test]
    fn updating_all_names_what_needs_the_user() {
        let all = updated_all(&answer("update_all"));
        assert_eq!((all.results[0].1, all.current), (Outcome::NeedsReview, 4));
    }

    #[test]
    fn the_catalogue_is_read() {
        let entries = catalogue(&recorded("catalogue"));
        assert_eq!((entries[0].label(), entries[1].label()), ("Garden helper", "weather-notes"));
        assert_eq!(entries[0].requires_env, ["GARDEN_KEY"]);
        assert_eq!(entries[0].tier, Some(Tier::Verified));

        let found = json!({"status": "found", "entry": {"name": "a", "repo": "r", "sha": "s", "tier": "official"}});
        assert!(matches!(lookup(&found), Ok(Lookup::Found(entry)) if entry.tier == Some(Tier::Official)));
        assert_eq!(lookup(&json!({"status": "invalid_name"})).unwrap(), Lookup::Unknown);
        assert!(lookup(&Value::Null).is_err());
    }

    #[test]
    fn only_a_missing_route_is_not_offered() {
        let missing = |detail: &str| offered(Err(Error::http(404, &json!({"detail": detail}))));
        assert_eq!(missing("Not Found").unwrap(), None);
        assert!(missing("Not a desktop plugin file").is_err());
    }

    #[test]
    fn a_source_out_of_reach_is_not_up_to_date() {
        let row = |name: &str, class: &str, update: Value, reason: &str| json!({"name": name, "class": class, "update_available": update, "needs_fixing": null, "reason": reason});
        let mut answer = json!({"plugins": [{"name": "a"}], "check_results": [
            row("a", "git", Value::Null, "ls-remote failed: no route"),
            row("b", "git", json!(false), "pinned @ 0123"),
            row("c", "git", json!(true), ""),
            // Nobody expects updates of a folder that was copied there by hand.
            row("d", "manual", Value::Null, "no provenance; not auto-updatable"),
            row("e", "catalog", json!(false), ""),
        ]});
        answer["check_results"][4]["needs_fixing"] = "the tag points elsewhere".into();
        let checked = checked(&answer);
        assert_eq!(checked.plugins.len(), 1);
        let unknown = [("a", "ls-remote failed: no route"), ("e", "the tag points elsewhere")];
        assert_eq!(checked.unknown, unknown.map(|(name, reason)| (name.into(), reason.into())));
    }

    #[test]
    fn only_the_last_look_proves_a_restart() {
        let look = |answers: Vec<Result<Value>>| {
            let mut last = Err(Error::Offline);
            for answer in answers {
                match restarted(answer) {
                    ControlFlow::Break(outcome) => return outcome,
                    ControlFlow::Continue(so_far) => last = so_far,
                }
            }
            last
        };
        let away = || Err(Error::Offline);
        let answer = |running: bool, code: Value| Ok(json!({"running": running, "exit_code": code}));
        let silent = look(vec![answer(true, Value::Null), away(), away()]);
        assert_eq!(silent.unwrap_err().reason(), "restart_silent");
        assert!(look(vec![away(), answer(false, Value::Null)]).is_ok());
        assert!(look(vec![away(), answer(false, json!(0)), away()]).is_ok());
        assert_eq!(
            look(vec![answer(true, Value::Null), answer(false, json!(1))]).unwrap_err().reason(),
            "restart_failed"
        );
    }
}
