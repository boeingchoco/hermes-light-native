//! The settings that a plugin declares, as a form. Everything is edited as text and becomes a value only when it is
//! saved, so half a number never fights with the box. A secret leaves here once, for the `.env` of the agent.

use super::install::line;
use super::soft_button;
use super::store::PluginStore;
use crate::dialogs::main_button;
use crate::i18n::{t, ta, tab};
use crate::theme::{FONT_MONO, Tokens};
use crate::ui::{Spinner, visible_line, visible_text};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use hermes_client::plugins::{Field, FieldKind, Plugin};
use serde_json::{Map, Value};

enum Control {
    Line(Entity<InputState>),
    Lines(Entity<TextareaState>),
    /// Its text: `true` and `false` for a switch.
    Pick(String),
}

struct Row {
    field: Field,
    control: Control,
    /// A typed secret was dropped, because it would go to another place now.
    dropped: bool,
    _typed: Option<Subscription>,
}

impl Row {
    /// `typed` is what the user has already changed it to.
    fn new(field: Field, typed: Option<String>, window: &mut Window, cx: &mut Context<FieldForm>) -> Row {
        let text = typed.unwrap_or_else(|| first_text(&field));
        let (control, typed) = match field.kind {
            FieldKind::Switch | FieldKind::Choice => (Control::Pick(text), None),
            FieldKind::Json => {
                let state = cx.new(|cx| TextareaState::new(window, cx).auto_grow(2, 12).default_value(text));
                let typed = cx.subscribe(&state, |this, _, event, cx| this.typed(event, cx));
                (Control::Lines(state), Some(typed))
            }
            FieldKind::Text | FieldKind::Number | FieldKind::Secret => {
                let state = cx.new(|cx| {
                    let state = InputState::new(window, cx).default_value(text);
                    let state = if field.kind == FieldKind::Secret { state.masked(true) } else { state };
                    if field.has_value { state.placeholder(t("plug.secret_kept")) } else { state }
                });
                let typed = cx.subscribe(&state, |this, _, event, cx| this.typed(event, cx));
                (Control::Line(state), Some(typed))
            }
        };
        Row { field, control, dropped: false, _typed: typed }
    }

    fn text(&self, cx: &App) -> String {
        match &self.control {
            Control::Line(state) => state.read(cx).value().to_string(),
            Control::Lines(state) => state.read(cx).value().to_string(),
            Control::Pick(text) => text.clone(),
        }
    }

    fn is_changed(&self, cx: &App) -> bool {
        self.text(cx) != first_text(&self.field)
    }
}

pub struct FieldForm {
    store: Entity<PluginStore>,
    /// The plugin and its agent.
    id: String,
    profile: String,
    rows: Vec<Row>,
    error: Option<String>,
    saving: bool,
}

impl FieldForm {
    pub(super) fn composing(&self, cx: &App) -> bool {
        self.rows.iter().any(|row| match &row.control {
            Control::Line(input) => input.read(cx).is_composing(),
            Control::Lines(input) => input.read(cx).is_composing(),
            Control::Pick(_) => false,
        })
    }

    pub fn new(store: Entity<PluginStore>, plugin: &Plugin, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let rows = plugin.fields.iter().map(|field| Row::new(field.clone(), None, window, cx)).collect();
        let profile = store.read(cx).profile.clone();
        Self { store, id: plugin.id().to_owned(), profile, rows, error: None, saving: false }
    }

    fn typed(&mut self, event: &InputEvent, cx: &mut Context<Self>) {
        if let InputEvent::Change = event {
            self.error = None;
            cx.notify();
        }
    }

    pub fn is_changed(&self, cx: &App) -> bool {
        self.rows.iter().any(|row| row.is_changed(cx))
    }

    /// The plugin as the gateway has it now. An update can bring other fields, and another window other values.
    /// What the user has typed stays where it still fits.
    pub fn follow(&mut self, plugin: &Plugin, window: &mut Window, cx: &mut Context<Self>) {
        let before: Vec<_> = self.rows.iter().map(|row| &row.field).collect();
        if self.saving || before == plugin.fields.iter().collect::<Vec<_>>() {
            return;
        }
        let typed: Vec<_> = self.rows.iter().map(|row| (row.field.clone(), row.text(cx))).collect();
        let told: Vec<_> = self.rows.iter().filter(|row| row.dropped).map(|row| row.field.key.clone()).collect();
        let row = |field: &Field| {
            let dropped = is_dropped(&typed, field) || told.contains(&field.key);
            Row { dropped, ..Row::new(field.clone(), kept(&typed, field), window, cx) }
        };
        self.rows = plugin.fields.iter().map(row).collect();
        cx.notify();
    }

    /// Saving, or anything else happens to the plugin.
    fn is_busy(&self, cx: &App) -> bool {
        self.saving || self.store.read(cx).work_of(&self.profile, &self.id).is_some()
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_busy(cx) {
            return;
        }
        let texts: Vec<_> = self.rows.iter().map(|row| (&row.field, row.text(cx))).collect();
        let (secrets, values) = match changes(&texts) {
            Ok(changes) => changes,
            Err(error) => {
                self.error = Some(error);
                return cx.notify();
            }
        };
        self.saving = true;
        self.error = None;
        let (this, profile, id) = (cx.entity().downgrade(), self.profile.clone(), self.id.clone());
        self.store.update(cx, |store, cx| {
            store.save(&profile, &id, secrets, values, window, cx, move |failure, window, cx| {
                let Some(this) = this.upgrade() else { return false };
                // Later: the store is in use until then.
                window.defer(cx, move |window, cx| this.update(cx, |this, cx| this.saved(failure, window, cx)));
                true
            });
        });
        cx.notify();
    }

    fn saved(&mut self, failure: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.saving = false;
        self.error = failure;
        if self.error.is_none() {
            let fields = self.store.read(cx).plugin(&self.id).map(|plugin| plugin.fields.clone());
            // New boxes, so that no secret stays behind in an old one.
            let fields = fields.unwrap_or_else(|| self.rows.iter().map(|row| row.field.clone()).collect());
            self.rows = fields.into_iter().map(|field| Row::new(field, None, window, cx)).collect();
        }
        cx.notify();
    }

    fn render_row(&self, ix: usize, tk: &Tokens, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let row = &self.rows[ix];
        let field = &row.field;
        let label = h_flex()
            .flex_1()
            .min_w_0()
            .flex_wrap()
            .gap_2()
            .text_size(rems(0.8438))
            .child(title(field))
            .when(field.required, |d| {
                d.child(div().text_size(rems(0.72)).text_color(tk.text_faint).child(t("plug.required")))
            });
        let note = match (&field.kind, &field.env) {
            (FieldKind::Secret, Some(env)) => {
                sentences(&visible_text(&field.description), &ta("plug.secret_place", visible_line(env)))
            }
            _ => visible_text(&field.description),
        };
        let below = match &row.control {
            Control::Line(state) => Some(Input::new(state).small().disabled(self.saving).into_any_element()),
            Control::Lines(state) => Some(
                div()
                    .font_family(FONT_MONO)
                    .child(Textarea::new(state).small().disabled(self.saving))
                    .into_any_element(),
            ),
            Control::Pick(_) => None,
        };
        let beside = match &row.control {
            Control::Pick(on) if field.kind == FieldKind::Switch => Some(
                Switch::new(("field", ix))
                    .small()
                    .accessibility_label(title(field))
                    .checked(on == "true")
                    .disabled(self.saving)
                    .on_change(cx.listener(move |this, on: &bool, _, cx| this.pick(ix, on.to_string(), cx)))
                    .into_any_element(),
            ),
            Control::Pick(now) => Some(self.render_choices(ix, now, cx).into_any_element()),
            _ => None,
        };
        v_flex()
            .gap_1p5()
            .child(h_flex().gap_4().child(label).children(beside))
            .when(!note.is_empty(), |d| d.child(div().text_size(rems(0.78)).text_color(tk.text_soft2).child(note)))
            .when(row.dropped && !row.is_changed(cx), |d| {
                d.child(line(IconName::CircleAlert, tk.warn, t("plug.secret_dropped").into()))
            })
            .children(below)
    }

    fn render_choices(&self, ix: usize, now: &str, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (this, choices, now) = (cx.entity().downgrade(), self.rows[ix].field.choices.clone(), now.to_owned());
        let button =
            soft_button(("field", ix), cx).label(visible_line(&now)).dropdown_caret(true).disabled(self.saving);
        button.dropdown_menu(move |menu, _, _| {
            choices.iter().fold(menu.scrollable(true), |menu, choice| {
                let (this, choice) = (this.clone(), choice.clone());
                menu.item(PopupMenuItem::new(visible_line(&choice)).checked(choice == now).on_click(move |_, _, cx| {
                    let _ = this.update(cx, |this, cx| this.pick(ix, choice.clone(), cx));
                }))
            })
        })
    }

    fn pick(&mut self, ix: usize, text: String, cx: &mut Context<Self>) {
        self.rows[ix].control = Control::Pick(text);
        self.error = None;
        cx.notify();
    }
}

impl Render for FieldForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tk = Tokens::get(cx);
        let save: Button = main_button("save-fields", t("common.save"), false);
        v_flex()
            .gap_4()
            .children((0..self.rows.len()).map(|ix| self.render_row(ix, &tk, cx)).collect::<Vec<_>>())
            .children(
                self.error.clone().map(|e| div().text_size(rems(0.8125)).text_color(tk.bad).child(visible_text(&e))),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        save.disabled(self.is_busy(cx) || !self.is_changed(cx))
                            .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
                    )
                    .when(self.saving, |d| d.child(Spinner::new(14.))),
            )
    }
}

/// What the form shows before the user touches it.
fn first_text(field: &Field) -> String {
    match (field.kind, &field.value) {
        (FieldKind::Secret, _) => String::new(),
        (FieldKind::Switch, value) => (*value == true).to_string(),
        (FieldKind::Choice, Value::Null) => field.choices.first().cloned().unwrap_or_default(),
        (_, Value::Null) => String::new(),
        (FieldKind::Json, value) => serde_json::to_string_pretty(value).unwrap_or_default(),
        (_, Value::String(text)) => text.clone(),
        (_, value) => value.to_string(),
    }
}

/// What the user typed into a field, if it is still one of the same kind and with that choice. A secret is meant
/// for one variable and never goes to another.
fn kept(typed: &[(Field, String)], now: &Field) -> Option<String> {
    let is_same = |field: &Field| (&field.key, field.kind, &field.env) == (&now.key, now.kind, &now.env);
    let (field, text) = typed.iter().find(|(field, _)| is_same(field))?;
    let fits = now.kind != FieldKind::Choice || now.choices.contains(text);
    (fits && *text != first_text(field)).then(|| text.clone())
}

/// Whether the user typed a secret that this field does not take over.
fn is_dropped(typed: &[(Field, String)], now: &Field) -> bool {
    let secret =
        |(field, text): &(Field, String)| field.key == now.key && field.kind == FieldKind::Secret && !text.is_empty();
    typed.iter().any(secret) && kept(typed, now).is_none()
}

/// Secrets by their variable and values by their key, only what the user changed. Fails with a text to show.
#[allow(clippy::type_complexity)]
fn changes(texts: &[(&Field, String)]) -> Result<(Vec<(String, String)>, Map<String, Value>), String> {
    let (mut secrets, mut values) = (Vec::new(), Map::new());
    for (field, text) in texts {
        if *text == first_text(field) {
            continue;
        }
        match (field.kind, &field.env) {
            (FieldKind::Secret, Some(env)) => secrets.push((env.clone(), text.clone())),
            (FieldKind::Secret, None) => {}
            _ => drop(values.insert(field.key.clone(), value(field, text)?)),
        }
    }
    Ok((secrets, values))
}

fn value(field: &Field, text: &str) -> Result<Value, String> {
    let wrong = |id| tab("plug.field_wrong", title(field), t(id));
    match field.kind {
        FieldKind::Switch => Ok((text == "true").into()),
        FieldKind::Number => number(text.trim()).ok_or_else(|| wrong("plug.want_number")),
        FieldKind::Json => {
            let json = serde_json::from_str(text).ok();
            json.filter(|json: &Value| json.is_array() || json.is_object()).ok_or_else(|| wrong("plug.want_json"))
        }
        FieldKind::Text | FieldKind::Choice | FieldKind::Secret => Ok(text.into()),
    }
}

/// A whole number stays one: the gateway checks for it.
fn number(text: &str) -> Option<Value> {
    if let Ok(whole) = text.parse::<i64>() {
        return Some(whole.into());
    }
    let number = text.parse::<f64>().ok().filter(|number| number.is_finite())?;
    let whole = number.fract() == 0. && number.abs() < 1e15;
    Some(if whole { (number as i64).into() } else { number.into() })
}

/// The label that the plugin gives. The gateway sends the key when there is none, which becomes words here:
/// `maps_api_key` is "Maps API key".
fn title(field: &Field) -> String {
    let label = field.label.trim();
    if !label.is_empty() && label != field.key {
        return visible_line(label);
    }
    // `webhookURL` has its words apart as well.
    let mut key = String::new();
    for letter in visible_line(&field.key).chars() {
        if letter.is_uppercase() && key.ends_with(|before: char| before.is_lowercase() || before.is_numeric()) {
            key.push(' ');
        }
        key.push(letter);
    }
    let mut words = Vec::new();
    for word in key.split(['_', '-', '.', '/', ' ']).filter(|word| !word.is_empty()) {
        let lower = word.to_lowercase();
        words.push(match lower.as_str() {
            "ai" | "api" | "css" | "dns" | "html" | "http" | "https" | "id" | "ip" | "json" | "llm" | "mcp" | "sql"
            | "ssh" | "ssl" | "tls" | "tts" | "ui" | "uri" | "url" | "xml" => lower.to_uppercase(),
            _ if words.is_empty() => capital(&lower),
            _ => lower,
        });
    }
    words.join(" ")
}

fn capital(word: &str) -> String {
    let mut letters = word.chars();
    letters.next().map(|first| first.to_uppercase().chain(letters).collect()).unwrap_or_default()
}

/// Two sentences in one line, each with its end.
fn sentences(first: &str, second: &str) -> String {
    let first = first.trim();
    match first.chars().last() {
        None => second.to_owned(),
        Some('.' | '!' | '?' | ':' | '…') => format!("{first} {second}"),
        Some(_) => format!("{first}. {second}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::prelude::v1::test;

    fn field(key: &str, kind: FieldKind, value: Value) -> Field {
        Field {
            key: key.into(),
            kind,
            label: key.into(),
            description: String::new(),
            required: false,
            value,
            choices: vec!["a".into(), "b".into()],
            env: (kind == FieldKind::Secret).then(|| "MY_KEY".into()),
            has_value: false,
        }
    }

    #[test]
    fn an_update_keeps_what_was_typed_where_it_fits() {
        let days = field("days", FieldKind::Number, json!(3));
        let units = field("units", FieldKind::Choice, json!("a"));
        let typed = [(days.clone(), "5".to_owned()), (units.clone(), "b".to_owned())];
        // The default changed, and the user's number stays.
        assert_eq!(kept(&typed, &Field { value: json!(7), ..days.clone() }).as_deref(), Some("5"));
        assert_eq!(kept(&typed, &field("days", FieldKind::Text, json!("3"))), None);
        assert_eq!(kept(&typed, &units).as_deref(), Some("b"));
        assert_eq!(kept(&typed, &Field { choices: vec!["a".into(), "c".into()], ..units }), None);
        // Untouched: the new value shows.
        assert_eq!(kept(&[(days.clone(), "3".into())], &Field { value: json!(7), ..days }), None);
        assert_eq!(kept(&typed, &field("new", FieldKind::Text, json!(""))), None);
    }

    #[test]
    fn a_typed_secret_stays_with_its_variable() {
        let key = field("key", FieldKind::Secret, Value::Null);
        let typed = [(key.clone(), "s3cret".to_owned())];
        assert_eq!(kept(&typed, &Field { has_value: true, ..key.clone() }).as_deref(), Some("s3cret"));
        assert!(!is_dropped(&typed, &key));
        let elsewhere = Field { env: Some("OTHER_KEY".into()), ..key.clone() };
        assert_eq!(kept(&typed, &elsewhere), None);
        assert!(is_dropped(&typed, &elsewhere) && is_dropped(&typed, &field("key", FieldKind::Text, json!(""))));
        // Nothing was typed, so nothing is missing.
        assert!(!is_dropped(&[(key, String::new())], &elsewhere));
    }

    #[test]
    fn only_changed_values_are_sent_and_with_their_type() {
        let fields = [
            field("days", FieldKind::Number, json!(3)),
            field("ratio", FieldKind::Number, json!(0.5)),
            field("loud", FieldKind::Switch, json!(false)),
            field("units", FieldKind::Choice, Value::Null),
            field("places", FieldKind::Json, json!([])),
            field("greeting", FieldKind::Text, Value::Null),
            field("my_key", FieldKind::Secret, Value::Null),
        ];
        let same: Vec<_> = fields.iter().map(|field| (field, first_text(field))).collect();
        assert_eq!(changes(&same).unwrap(), (vec![], Map::new()));

        let typed = ["5.0", "0.25", "true", "b", "[\"x\"]", "", "s3"].map(str::to_owned);
        let (secrets, values) = changes(&fields.iter().zip(typed).collect::<Vec<_>>()).unwrap();
        assert_eq!(secrets, [("MY_KEY".into(), "s3".into())]);
        assert_eq!(
            Value::Object(values),
            json!({"days": 5, "ratio": 0.25, "loud": true, "units": "b", "places": ["x"]})
        );
    }

    #[test]
    fn half_a_value_is_not_sent() {
        let days = field("days", FieldKind::Number, json!(3));
        for text in ["", "five", "1e999", "nan"] {
            assert!(changes(&[(&days, text.into())]).is_err(), "{text}");
        }
        let places = field("places", FieldKind::Json, json!([]));
        for text in ["", "[", "3", "null"] {
            assert!(changes(&[(&places, text.into())]).is_err(), "{text}");
        }
    }

    #[test]
    fn keys_become_words() {
        let named = |key: &str| title(&field(key, FieldKind::Text, Value::Null));
        assert_eq!(named("daily_budget"), "Daily budget");
        assert_eq!(named("maps_api_key"), "Maps API key");
        assert_eq!(named("webhook_url"), "Webhook URL");
        assert_eq!(named("webhookURL"), "Webhook URL");
        let labelled = Field { label: "Loud mode".into(), ..field("loud", FieldKind::Switch, Value::Null) };
        assert_eq!(title(&labelled), "Loud mode");
        assert_eq!(named("été"), "Été");
        let turned = Field { label: "Key\u{202e}yek".into(), ..field("key", FieldKind::Text, Value::Null) };
        assert_eq!(title(&turned), "Key\\u{202e}yek");
    }

    #[test]
    fn a_note_follows_the_description() {
        assert_eq!(sentences("Second key", "Kept."), "Second key. Kept.");
        assert_eq!(sentences("Really?", "Kept."), "Really? Kept.");
        assert_eq!(sentences(" ", "Kept."), "Kept.");
    }
}
