use super::{array, field, parse};
use crate::model::{AttachmentChip, ErrorRow, RowKind, UserRow};
use serde_json::Value;

pub(super) fn content(value: &Value, chips: &mut Vec<AttachmentChip>) -> String {
    if let Some(s) = value.as_str() {
        return s.into();
    }
    let mut lines = Vec::new();
    for part in array(value) {
        if let Some(text) = field(part, "text") {
            lines.push(text);
        } else if let Some(url) =
            field(&part["image_url"], "url").or_else(|| field(part, "image_url")).or_else(|| field(part, "url"))
        {
            chip(chips, url, url, true);
        }
    }
    lines.join("\n")
}

pub(super) const QUOTES: [char; 3] = ['`', '"', '\''];

/// Splits `"a name"rest`. The server and other clients put quotes around a path with spaces or brackets.
fn unquote(value: &str) -> Option<(&str, &str)> {
    let quote = value.chars().next().filter(|c| QUOTES.contains(c))?;
    value[1..].split_once(quote).filter(|(path, _)| !path.is_empty())
}

fn quote(path: &str) -> String {
    let special = |c: char| c.is_whitespace() || "()[]{}<>".contains(c) || QUOTES.contains(&c);
    match QUOTES.iter().find(|quote| !path.contains(**quote)) {
        Some(quote) if path.contains(special) => format!("{quote}{path}{quote}"),
        _ => path.into(),
    }
}

/// The path in what follows `@file:`, or `None` when the line goes on with other words.
fn file_path(value: &str) -> Option<&str> {
    let (path, rest) = unquote(value).unwrap_or((value, ""));
    let lines = |c: char| c.is_ascii_digit() || matches!(c, ':' | '-');
    let whole = if value.starts_with(QUOTES) { rest.chars().all(lines) } else { !value.contains(char::is_whitespace) };
    whole.then_some(path)
}

/// The last part of a path, as the user knows it.
pub(super) fn file_name(path: &str) -> &str {
    let mut name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    // The server puts `dashboard_<date>_<time>_<id>_` before the name at each upload.
    while let Some(rest) = name.strip_prefix("dashboard_") {
        match rest.splitn(4, '_').nth(3) {
            Some(rest) if !rest.is_empty() => name = rest,
            _ => break,
        }
    }
    name
}

fn chip(chips: &mut Vec<AttachmentChip>, path: &str, reference: &str, image: bool) {
    if path.is_empty() || chips.iter().any(|c| c.reference == reference) {
        return;
    }
    let name = if path.starts_with("data:") { "image" } else { file_name(path) };
    chips.push(AttachmentChip { name: name.into(), reference: reference.into(), image });
}

pub(super) fn user(text: &str, id: Option<&str>, mut chips: Vec<AttachmentChip>, steer: bool) -> UserRow {
    let mut lines = Vec::new();
    for line in text.lines() {
        let s = line.trim();
        if s.starts_with("--- Attached Context ---") || s.starts_with("--- Context Warnings ---") {
            break;
        }
        if s.starts_with("[OUT-OF-BAND USER MESSAGE") || s == "[/OUT-OF-BAND USER MESSAGE]" {
            continue;
        }
        let bare = |value| unquote(str::trim(value)).map_or(value.trim(), |(path, _)| path);
        if let Some(path) = s.strip_prefix("@image:").map(bare) {
            chip(&mut chips, path, path, true);
        } else if let Some(path) = s.strip_prefix("MEDIA:").map(bare) {
            let image = matches!(
                path.rsplit('.').next().map(str::to_ascii_lowercase).as_deref(),
                Some("png" | "jpg" | "jpeg" | "gif" | "webp" | "avif" | "heic")
            );
            chip(&mut chips, path, &if image { path.into() } else { quote(path) }, image);
        } else if lines.is_empty()
            && let Some(value) = s.strip_prefix("@file:")
            && let Some(path) = file_path(value)
        {
            chip(&mut chips, path, value, false);
        } else if !lines.is_empty() || !s.is_empty() {
            lines.push(line);
        }
    }
    UserRow {
        text: lines.join("\n").trim_end().into(),
        attachments: chips,
        steer,
        submission_id: id.map(str::to_owned),
        ..UserRow::default()
    }
}

pub(super) fn reasoning(row: &Value) -> String {
    ["display_reasoning", "reasoning", "reasoning_content"]
        .into_iter()
        .find_map(|k| field(row, k))
        .map(str::to_owned)
        .unwrap_or_else(|| content(&parse(&row["reasoning_details"]), &mut Vec::new()))
}

pub(super) fn error(message: &str, meta: &Value) -> RowKind {
    let surface = &meta["error_surface"];
    let mut parts = Vec::new();
    if let Some(error) = field(meta, "error")
        && error != message
    {
        parts.push(error);
    }
    if !message.is_empty() {
        parts.push(message);
    }
    RowKind::Error(ErrorRow {
        message: parts.join("\n\n"),
        provider: field(surface, "provider").map(str::to_owned),
        model: field(surface, "model").map(str::to_owned),
        retryable: surface["retryable"] == true,
    })
}

/// What the subagents answered, without the words the server puts before it for the model. The mark says how
/// a task ended. Text of an unknown form is shown whole.
fn delegation_result(body: &str) -> &str {
    const HEADS: [(&str, &str); 5] = [
        ("--- ✓ TASK ", ") ---\n"),
        ("--- ✗ TASK ", ") ---\n"),
        ("--- ⚠ TASK ", ") ---\n"),
        ("--- RESULT ---", "\n"),
        ("--- ERROR ---", "\n"),
    ];
    let first = HEADS.iter().filter_map(|(head, end)| Some((body.find(head)?, end))).min();
    first.and_then(|(at, end)| body[at..].split_once(*end)).map_or(body, |(_, result)| result)
}

pub(super) fn notice(kind: &str, body: &str, meta: &Value) -> Option<RowKind> {
    let default = match kind {
        "failed_turn" => return Some(error(body, meta)),
        "process_complete" => "Background process finished",
        "async_delegation_complete" => "Subagent task completed",
        "model_switch" => "Model changed",
        "personality_switch" => "Personality changed",
        "auto_continue" => "Resumed interrupted turn",
        "content_refused" => field(&meta["content_refused"], "notice").unwrap_or("Content refused"),
        "plugin_card" => body,
        _ => return None,
    };
    let title = field(meta, "display_text").unwrap_or(default);
    let body = match kind {
        "async_delegation_complete" => delegation_result(body),
        _ => body,
    }
    .trim();
    Some(RowKind::Notice { title: title.into(), body: (!body.is_empty() && body != title).then(|| body.into()) })
}
