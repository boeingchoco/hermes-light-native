use super::*;
use gpui_kit::component::{
    Disableable as _,
    input::{Input, InputEvent},
};
use serde_json::Value;

pub(super) fn prop<'a>(n: &'a Node, key: &str) -> &'a str {
    n.props.get(key).and_then(Value::as_str).unwrap_or_default()
}
fn flag(n: &Node, key: &str) -> bool {
    n.props.get(key).is_some_and(|v| v == true)
}
pub(super) fn contains(n: &Node, id: u32) -> bool {
    n.id == id || n.children.iter().any(|c| contains(c, id))
}
fn text(n: &Node) -> String {
    if n.tag == "icon" {
        return match prop(n, "title") {
            "Pin" => "◆",
            "Play" => "▶",
            "Pause" => "Ⅱ",
            "Volume2" => "◖",
            "VolumeX" => "×",
            "ExternalLink" => "↗",
            "Check" => "✓",
            "X" => "×",
            "RefreshCw" => "↻",
            _ => "",
        }
        .into();
    }
    let mut out = prop(n, "text").to_owned();
    for child in &n.children {
        out.push_str(&text(child))
    }
    out
}
fn pixels(n: &Node, name: &str) -> Option<f32> {
    let v = n.props.get("style")?.get(name)?;
    let px = v.as_f64().map(|v| v as f32).or_else(|| v.as_str()?.trim_end_matches("px").parse().ok())?;
    px.is_finite().then_some(px.clamp(0., 48.))
}
fn horizontal(n: &Node) -> bool {
    let classes = prop(n, "className");
    let has = |k| classes.split_ascii_whitespace().any(|s| s == k);
    if has("flex-col") || n.props.get("style").is_some_and(|v| v["flexDirection"] == "column") {
        return false;
    }
    matches!(n.tag.as_str(), "row" | "span" | "tr" | "label")
        || has("flex")
        || has("inline-flex")
        || has("hermes-radio-row")
        || has("hermes-radio-volume")
        || n.props.get("style").is_some_and(|v| v["display"] == "flex")
        || has("hermes-radio-bar") && !n.children.iter().any(|c| c.tag == "popover")
}
fn style(n: &Node, tk: &Tokens) -> Div {
    let class = prop(n, "className");
    let mut d = if horizontal(n) { h_flex() } else { v_flex() };
    let gap = pixels(n, "gap").unwrap_or(if n.tag == "span" { 2. } else { 5. });
    d = d
        .min_w_0()
        .gap(px(gap))
        .when(matches!(n.tag.as_str(), "h1" | "h2" | "h3" | "strong" | "b"), |d| d.font_weight(FontWeight::SEMIBOLD))
        .when(n.tag == "p", |d| d.text_color(tk.text_soft2));
    if let Some(size) = pixels(n, "fontSize") {
        d = d.text_size(px(size.max(10.)))
    }
    if let Some(pad) = pixels(n, "padding") {
        d = d.p(px(pad))
    }
    if let Some(radius) = pixels(n, "borderRadius") {
        d = d.rounded(px(radius))
    }
    let color = n.props.get("style").and_then(|v| v["color"].as_str()).unwrap_or(class);
    if color.contains("--ui-text-tertiary") {
        d = d.text_color(tk.text_faint)
    }
    if color.contains("--ui-text-secondary") {
        d = d.text_color(tk.text_soft2)
    }
    if color.contains("--ui-accent") {
        d = d.text_color(tk.accent_text)
    }
    if color.contains("--ui-red") {
        d = d.text_color(tk.bad)
    }
    if class.contains("hermes-radio-row") {
        d = d.justify_between().border_b_1().border_color(tk.line)
    }
    d
}

impl Screens {
    pub(crate) fn strip(
        &mut self,
        prefix: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let tk = Tokens::get(cx);
        let mut items = Vec::new();
        for i in 0..self.rows.len() {
            let row = &self.rows[i];
            let Some(root) = row.root.clone() else { continue };
            let name = row.item.name.clone();
            for n in &root.children {
                if !prop(n, "area").starts_with(prefix) || n.children.is_empty() {
                    continue;
                }
                let view = self.draw(i, n, window, cx);
                let label = div().text_xs().text_color(tk.text_soft2).child(name.clone());
                items.push(h_flex().items_start().gap_2().max_w(px(520.)).child(label).child(view))
            }
        }
        if items.is_empty() {
            return None;
        }
        Some(
            h_flex()
                .id(prefix)
                .flex_none()
                .items_start()
                .max_h(rems(21.))
                .overflow_y_scroll()
                .flex_wrap()
                .bg(tk.panel)
                .border_t_1()
                .border_color(tk.line)
                .text_size(rems(0.8))
                .px_3()
                .py_1()
                .gap_3()
                .children(items)
                .into_any_element(),
        )
    }
    pub(super) fn draw(&mut self, i: usize, n: &Node, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let id = n.id;
        let key = SharedString::from(format!("screen-{i}-{id}"));
        let class = prop(n, "className");
        let tk = Tokens::get(cx);
        let tag = n.tag.as_str();
        let click = move |s: &mut Self, _: &ClickEvent, _: &mut Window, cx: &mut Context<Self>| {
            s.rows[i].send(Event::Click { id });
            cx.notify()
        };
        if class == "hermes-radio-waveform" || tag == "style" || tag == "script" {
            return div().into_any_element();
        }
        if tag == "input" && prop(n, "type") == "range" {
            return div()
                .child(format!("{}%", n.props.get("value").and_then(Value::as_u64).unwrap_or_default()))
                .into_any_element();
        }
        if matches!(tag, "input" | "SearchField" | "textarea") && prop(n, "type") != "checkbox" {
            if prop(n, "type") == "password" {
                return div().child(ta("screen.missing", "password")).into_any_element();
            }
            let fields = &mut self.rows[i].fields;
            if !fields.contains_key(&id) && fields.len() >= 64 {
                return div().child(t("screen.limit")).into_any_element();
            }
            let (input, _) = fields.entry(id).or_insert_with(|| {
                let field = cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder(prop(n, "placeholder").to_owned())
                        .default_value(prop(n, "value").to_owned())
                });
                let sub = cx.subscribe(&field, move |s, field, event, cx| {
                    if matches!(event, InputEvent::Change) {
                        let value = field.read(cx).value().to_string();
                        s.rows[i].send(Event::Change { id, value: Value::String(value) });
                    }
                });
                (field, sub)
            });
            return div().w_full().child(Input::new(input).disabled(flag(n, "disabled"))).into_any_element();
        }
        if tag == "switch" || tag == "input" {
            let checked = flag(n, "selected") || flag(n, "checked");
            let toggle = Switch::new(key).label(text(n)).checked(checked).disabled(flag(n, "disabled"));
            if tag == "input" {
                return toggle
                    .on_change(cx.listener(move |s, on: &bool, _, _| {
                        s.rows[i].send(Event::Change { id, value: Value::Bool(*on) })
                    }))
                    .into_any_element();
            }
            return toggle
                .on_change(cx.listener(move |s, _: &bool, _, _| s.rows[i].send(Event::Click { id })))
                .into_any_element();
        }
        if tag == "button" {
            let mut label = text(n);
            if class == "hermes-radio-row-main" {
                return div().py_1().child(label.trim_start_matches('▶').to_owned()).into_any_element();
            }
            if label.is_empty() {
                label = prop(n, "aria-label").to_owned()
            }
            let playback = self.rows[i].item.name == "radio"
                && class.contains("hermes-radio-action")
                && !class.contains("hermes-radio-pin")
                && label != "↗";
            let mut button = quiet_button(key, cx).label(label).disabled(flag(n, "disabled") || playback);
            if flag(n, "selected") || flag(n, "aria-pressed") {
                button = button.primary()
            }
            return button.on_click(cx.listener(click)).into_any_element();
        }
        if tag == "popover" {
            let mut panel =
                v_flex().w(px(355.)).p_2().gap_2().rounded_md().bg(tk.menu).border_1().border_color(tk.line).child(
                    h_flex()
                        .justify_between()
                        .child(self.rows[i].item.name.clone())
                        .child(quiet_button(key, cx).label(t("common.close")).on_click(cx.listener(click))),
                );
            if self.rows[i].item.name == "radio" {
                panel = panel.child(div().text_color(tk.warn).child(t("screen.silent")))
            }
            return panel.children(n.children.iter().map(|child| self.draw(i, child, window, cx))).into_any_element();
        }
        if tag == "unavailable" || matches!(tag, "audio" | "video" | "canvas" | "iframe" | "svg" | "img") {
            return div()
                .text_color(tk.text_faint)
                .text_xs()
                .child(ta("screen.missing", if tag == "unavailable" { prop(n, "title") } else { tag }))
                .into_any_element();
        }
        let d = style(n, &tk);
        let d = if matches!(tag, "#" | "icon") {
            d.child(text(n))
        } else {
            d.children(n.children.iter().map(|child| self.draw(i, child, window, cx)))
        };
        if flag(n, "click") {
            d.id(key).cursor_pointer().on_click(cx.listener(click)).into_any_element()
        } else {
            d.into_any_element()
        }
    }
}
