//! Native fields. The plugin holds their value, the window holds the caret and the text in composition.
use super::{draw::prop, *};
use gpui_kit::component::input::{Enter, Input, InputEvent, Textarea, TextareaState};
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState};
use hermes_plugin_host::Key;
use serde_json::Value;

/// A plugin cannot fill the window's memory with fields.
const MOST: usize = 96;

enum State {
    Line(Entity<InputState>),
    Area(Entity<TextareaState>),
    Range(Entity<SliderState>),
}
pub(super) struct Field {
    state: State,
    /// The text that both sides know of, and how many edits led to it.
    text: String,
    seq: u32,
    /// Edits go to the plugin's handler as they come, so its answer to an old one must not undo a newer one.
    keys: bool,
    _seen: Subscription,
}

impl Field {
    pub fn is_composing(&self, cx: &App) -> bool {
        match &self.state {
            State::Line(state) => state.read(cx).is_composing(),
            State::Area(state) => state.read(cx).is_composing(),
            State::Range(_) => false,
        }
    }
    /// What the plugin wants to stand here, as an answer to the last edit or on its own.
    fn follow(&mut self, value: &str, seq: u32, window: &mut Window, cx: &mut App) {
        if !takes(&self.text, self.seq, value, seq) || self.is_composing(cx) {
            return;
        }
        value.clone_into(&mut self.text);
        match &self.state {
            State::Line(state) => state.update(cx, |s, cx| s.set_value(value.to_owned(), window, cx)),
            State::Area(state) => state.update(cx, |s, cx| s.set_value(value.to_owned(), window, cx)),
            State::Range(state) => {
                let value = value.parse::<f32>().unwrap_or_default();
                state.update(cx, |s, cx| s.set_value(value, window, cx))
            }
        }
    }
    /// Before Enter hands the text on, or the last syllable would stay behind in the field.
    fn settle(&self, window: &mut Window, cx: &mut App) {
        match &self.state {
            State::Line(state) => crate::ime::settle(state, window, cx),
            State::Area(state) => crate::ime::settle(state, window, cx),
            State::Range(_) => {}
        }
    }
    fn focus(&self, window: &mut Window, cx: &mut App) {
        match &self.state {
            State::Line(state) => state.update(cx, |s, cx| s.focus(window, cx)),
            State::Area(state) => state.update(cx, |s, cx| s.focus(window, cx)),
            State::Range(_) => {}
        }
    }
}

/// An answer to an older edit than the last one says nothing about the text that stands there now.
fn takes(text: &str, edits: u32, value: &str, seq: u32) -> bool {
    seq == edits && value != text
}

impl Screens {
    fn edited(&mut self, i: usize, id: u32, text: String) {
        let Some(field) = self.rows[i].kept.fields.get_mut(&id).filter(|field| field.text != text) else { return };
        field.text.clone_from(&text);
        field.seq += 1;
        let seq = field.seq;
        self.rows[i].kept.escaped = None;
        self.rows[i].send(Event::Change { id, value: Value::String(text), seq });
    }
    fn key(&mut self, i: usize, id: u32, key: &'static str, mods: Modifiers) {
        let value = Key { key, shift_key: mods.shift, ctrl_key: mods.control, alt_key: mods.alt };
        self.rows[i].send(Event::Key { id, value });
    }

    fn heard(&mut self, i: usize, id: u32, text: String, event: &InputEvent, mods: Modifiers) {
        match event {
            InputEvent::Change => self.edited(i, id, text),
            InputEvent::PressEnter { shift, .. } if self.rows[i].kept.fields.get(&id).is_some_and(|f| f.keys) => {
                self.key(i, id, "Enter", Modifiers { shift: *shift, ..mods })
            }
            InputEvent::Focus => {
                self.rows[i].kept.escaped = None;
                self.rows[i].send(Event::Focus { id, value: true })
            }
            InputEvent::Blur => self.rows[i].send(Event::Focus { id, value: false }),
            _ => {}
        }
    }

    fn open_field(&mut self, i: usize, n: &Node, window: &mut Window, cx: &mut Context<Self>) -> Field {
        let id = n.id;
        let (text, hint) = (prop(n, "value").to_owned(), prop(n, "placeholder").to_owned());
        let keys = draw::flag(n, "keys");
        let (state, seen) = if n.tag == "textarea" {
            let rows = n.props.get("rows").and_then(Value::as_u64).unwrap_or(2).clamp(1, 20) as usize;
            let state = cx.new(|cx| {
                let state = TextareaState::new(window, cx).auto_grow(rows, rows.max(12)).placeholder(hint);
                state.submit_on_enter(keys).default_value(text.clone())
            });
            let seen = cx.subscribe_in(&state, window, move |s, state, event: &InputEvent, window, cx| {
                let text = state.read(cx).value().to_string();
                s.heard(i, id, text, event, window.modifiers());
            });
            (State::Area(state), seen)
        } else if prop(n, "type") == "range" {
            let number = |key: &str, or: f32| {
                let value =
                    n.props.get(key).and_then(|v| v.as_f64().map(|v| v as f32).or_else(|| v.as_str()?.parse().ok()));
                value.filter(|v| v.is_finite()).unwrap_or(or)
            };
            let (min, max) = (number("min", 0.), number("max", 100.));
            let max = if max > min { max } else { min + 1. };
            let step = number("step", 1.).clamp((max - min) / 10000., max - min);
            let value = number("value", (min + max) / 2.).clamp(min, max);
            let state = cx.new(|_| SliderState::new().min(min).max(max).step(step).default_value(value));
            let seen = cx.subscribe(&state, move |s, _, event: &SliderEvent, _| {
                if let SliderEvent::Change(value) = event {
                    s.edited(i, id, value.end().to_string())
                }
            });
            (State::Range(state), seen)
        } else {
            let state = cx.new(|cx| InputState::new(window, cx).placeholder(hint).default_value(text.clone()));
            let seen = cx.subscribe_in(&state, window, move |s, state, event: &InputEvent, window, cx| {
                let text = state.read(cx).value().to_string();
                s.heard(i, id, text, event, window.modifiers());
            });
            (State::Line(state), seen)
        };
        let seq = n.props.get("seq").and_then(Value::as_u64).unwrap_or_default() as u32;
        Field { state, text, seq, keys, _seen: seen }
    }

    pub(super) fn field(&mut self, i: usize, n: &Node, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let id = n.id;
        if !self.rows[i].kept.fields.contains_key(&id) {
            if self.rows[i].kept.fields.len() >= MOST {
                return div().child(t("screen.limit")).into_any_element();
            }
            let field = self.open_field(i, n, window, cx);
            self.rows[i].kept.fields.insert(id, field);
        }
        let kept = &mut self.rows[i].kept;
        let field = kept.fields.get_mut(&id).unwrap();
        let seq = n.props.get("seq").and_then(Value::as_u64).unwrap_or_default() as u32;
        let value = match n.props.get("value") {
            Some(Value::Number(n)) => n.to_string(),
            _ => prop(n, "value").to_owned(),
        };
        field.follow(&value, seq, window, cx);
        // Only an answer to the user may take the keyboard, and each wish for it counts once.
        let wish = n.props.get("focus").and_then(Value::as_u64);
        if wish.is_some() && wish != kept.focused {
            kept.focused = wish;
            if kept.cause != Cause::Nothing {
                field.focus(window, cx);
            }
        }
        if let State::Area(state) = &field.state
            && let Some(at) = kept.breaks.iter().position(|b| *b == id)
        {
            kept.breaks.remove(at);
            state.update(cx, |s, cx| s.insert("\n", window, cx));
        }
        let off = draw::flag(n, "disabled");
        let label = SharedString::from(prop(n, "label").to_owned());
        let view = match &field.state {
            State::Line(state) => Input::new(state).small().disabled(off).into_any_element(),
            State::Area(state) => Textarea::new(state).disabled(off).into_any_element(),
            State::Range(state) => Slider::new(state).disabled(off).accessibility_label(label).into_any_element(),
        };
        let keys = field.keys;
        div()
            .w_full()
            .min_w(rems(if n.tag == "input" { 5. } else { 9. }))
            .when(keys, |d| {
                // The field itself uses these keys, so they are heard on their way to it.
                d.capture_key_down(cx.listener(move |s, e: &KeyDownEvent, _, cx| {
                    let key = match e.keystroke.key.as_str() {
                        "escape" => "Escape",
                        "up" => "ArrowUp",
                        "down" => "ArrowDown",
                        "tab" => "Tab",
                        _ => return,
                    };
                    let kept = &mut s.rows[i].kept;
                    if !kept.fields.get(&id).is_some_and(|f| !f.is_composing(cx)) {
                        return;
                    }
                    if key == "Escape" && kept.raised.is_empty() && kept.escaped.replace(id) != Some(id) {
                        // The first one is for the field, the next one leads out of the page.
                        cx.stop_propagation()
                    }
                    s.key(i, id, key, e.keystroke.modifiers)
                }))
            })
            .capture_action(cx.listener(move |s, _: &Enter, window, cx| {
                if let Some(field) = s.rows[i].kept.fields.get(&id) {
                    field.settle(window, cx)
                }
            }))
            .child(view)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::takes;

    #[test]
    fn the_plugin_may_empty_a_field_but_not_undo_what_was_typed_since() {
        assert!(takes("sent", 3, "", 3), "cleared after sending");
        assert!(!takes("sent", 3, "sent", 3), "nothing new");
        assert!(!takes("hello", 5, "hell", 4), "an answer to the letter before");
        assert!(takes("hello", 5, "HELLO", 5), "the plugin writes it its own way");
    }
}
