//! A finished assistant message can offer a plugin card. Keep the markdown
//! intact. Only a click releases the selected directive, never the paragraph.
use super::{draw::prop, *};
use serde_json::Value;

const EMPTY: &str = "chat.empty";
const DIRECTIVE: &str = "transcript.directives";

struct Directive<'a> {
    name: &'a str,
    source: &'a str,
    attrs: Value,
}

fn attrs(mut body: &str) -> Option<Value> {
    let mut result = json!({});
    while !body.trim().is_empty() {
        let (key, rest) = body.trim_start().split_once('=')?;
        if key.len() > 64
            || !key.starts_with(|c: char| c.is_ascii_alphabetic())
            || !key.bytes().all(|c| c.is_ascii_alphanumeric() || b"-_".contains(&c))
        {
            return None;
        }
        let quote = rest.chars().next().filter(|q| matches!(q, '\'' | '"'))?;
        let (value, rest) = rest[1..].split_once(quote)?;
        if !rest.is_empty() && !rest.starts_with(char::is_whitespace) {
            return None;
        }
        result[key.to_ascii_lowercase()] = json!(value);
        body = rest;
    }
    Some(result)
}

fn parse(markdown: &str) -> Vec<Directive<'_>> {
    let mut found = Vec::new();
    let mut fence = None;
    if markdown.len() > 65536 {
        return found;
    }
    for line in markdown.lines() {
        let trimmed = line.trim_start();
        if let Some(mark) = fence {
            if trimmed.starts_with(mark) {
                fence = None
            }
            continue;
        }
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            fence = Some(&trimmed[..3]);
            continue;
        }
        if line.starts_with("    ") || line.contains(['\t', '`']) {
            continue;
        }
        let mut rest = line;
        while let Some((before, after)) = rest.split_once("::") {
            let start = &rest[before.len()..];
            rest = after;
            if !before.is_empty() && !before.ends_with(char::is_whitespace) {
                continue;
            }
            let end =
                after.find(|c: char| !c.is_ascii_lowercase() && !c.is_ascii_digit() && c != '-').unwrap_or(after.len());
            let name = &after[..end];
            if end > 64 || !name.starts_with(|c: char| c.is_ascii_lowercase()) {
                continue;
            }
            rest = &after[end..];
            let fields = if let Some(body) = rest.strip_prefix('{') {
                let Some((body, tail)) = body.split_once('}') else { break };
                rest = tail;
                if body.len() > 2048 || body.contains('{') {
                    continue;
                }
                let Some(fields) = attrs(body) else { continue };
                fields
            } else {
                json!({})
            };
            if rest.starts_with(|c: char| !c.is_whitespace() && !".,!?;:)".contains(c)) {
                continue;
            }
            let source = &start[..start.len() - rest.len()];
            found.push(Directive { name, source, attrs: fields });
            if found.len() == 8 {
                return found;
            }
        }
    }
    found
}

impl Screens {
    /// Each worker has one transcript slot. Invalidate the ticket on a chat
    /// change so a late frame cannot paint in another transcript.
    pub(crate) fn transcript(
        &mut self,
        session: &str,
        empty: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut views = Vec::new();
        for i in 0..self.rows.len() {
            let row = &mut self.rows[i];
            let wanted = empty && row.surfaces().any(|n| prop(n, "area") == EMPTY);
            let ticket = wanted.then(|| format!("empty-{session}"));
            if row.slot.as_ref().is_some_and(|(old, id)| old != session || id.starts_with("empty-") != wanted) {
                match row.offer(Event::Slot { value: Value::Null }) {
                    true => row.slot = None,
                    false => row.behind = true,
                }
            }
            let Some(ticket) = ticket else { continue };
            if row.slot.is_none() {
                let slot = json!({"area":EMPTY,"ticket":ticket,"props":{"sessionId":session}});
                match row.offer(Event::Slot { value: slot }) {
                    true => row.slot = Some((session.into(), ticket.clone())),
                    false => row.behind = true,
                }
            }
            let Some(root) = row.root.clone() else { continue };
            for n in &root.children {
                if prop(n, "area") == EMPTY && prop(n, "ticket") == ticket && !n.children.is_empty() {
                    views.push(self.transcript_card(i, n, window, cx))
                }
            }
        }
        views
    }

    fn transcript_card(&mut self, i: usize, n: &Node, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let tk = Tokens::get(cx);
        v_flex()
            .gap_1()
            .p_2()
            .bg(tk.panel)
            .rounded_md()
            .child(div().text_xs().text_color(tk.text_soft2).child(self.rows[i].item.name.clone()))
            .child(self.draw(i, n, window, cx))
            .into_any_element()
    }

    pub(crate) fn cards_for_answer(
        &mut self,
        session: &str,
        row_id: u64,
        markdown: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut views = Vec::new();
        if !markdown.contains("::") || !self.rows.iter().any(|r| r.surfaces().any(|n| prop(n, "area") == DIRECTIVE)) {
            return views;
        }
        for (ix, d) in parse(markdown).into_iter().enumerate() {
            let Some(i) = self
                .rows
                .iter()
                .position(|r| r.surfaces().any(|n| prop(n, "area") == DIRECTIVE && prop(n, "name") == d.name))
            else {
                continue;
            };
            let row = &self.rows[i];
            let ticket = hermes_plugin_host::hash(format!("{session}:{row_id}:{ix}:{}", d.source).as_bytes());
            let generation = row.generation;
            let open = row.slot.as_ref().is_some_and(|(_, id)| *id == ticket);
            let args = json!({"area":DIRECTIVE,"name":d.name,"ticket":ticket,"props":{"source":d.source,"attrs":d.attrs,"streaming":false,"sessionId":session}});
            let label = if open {
                t("common.close").to_owned()
            } else {
                ta("screen.directive", format!("::{} · {}", d.name, row.item.name))
            };
            let session = session.to_owned();
            let key = SharedString::from(format!("directive-{ticket}"));
            let root = row.root.clone();
            let node = root
                .as_ref()
                .and_then(|r| r.children.iter().find(|n| prop(n, "area") == DIRECTIVE && prop(n, "ticket") == ticket));
            views.push(
                quiet_button(key, cx)
                    .label(label)
                    .on_click(cx.listener(move |s, _, _, cx| {
                        if s.alive(i, generation) {
                            let row = &mut s.rows[i];
                            row.slot = (!open).then(|| (session.clone(), ticket.clone()));
                            row.send(Event::Slot { value: if open { Value::Null } else { args.clone() } });
                            cx.notify()
                        }
                    }))
                    .into_any_element(),
            );
            if open && let Some(n) = node {
                views.push(self.transcript_card(i, n, window, cx))
            }
        }
        views
    }
}
#[cfg(test)]
mod tests {
    use super::{json, parse};

    #[test]
    fn only_complete_directives_without_the_surrounding_prose() {
        let msg = "private words ::chart{X=\"123\" label='a title'} and ::small.\n\n```\n::hidden\n```";
        let values = parse(msg);
        assert_eq!(values.len(), 2);
        assert_eq!(values[0].name, "chart");
        assert_eq!(values[0].attrs, json!({"x":"123","label":"a title"}));
        assert_eq!(values[0].source, "::chart{X=\"123\" label='a title'}");
        assert_eq!(values[1].source, "::small");
        for bad in [
            "std::vector",
            "::a{",
            "::a{broken}",
            "::a{a='x' b}",
            "::Hello",
            "::a{key='{}'}",
            "`::abc`",
            "::a{__proto__='x'}",
            "    ::code",
            "::a_name",
        ] {
            assert!(parse(bad).is_empty(), "{bad}");
        }
        assert!(parse(&format!("::x{{a='{}'}}", "x".repeat(2049))).is_empty());
        assert_eq!(parse(&"::x ".repeat(100)).len(), 8);
    }
}
