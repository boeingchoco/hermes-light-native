//! The way of a plugin to the server: where it comes from, what it holds and may do, and only then a button that
//! installs exactly that.

use super::desktop;
use super::page::tier_text;
use super::store::{Landed, PluginStore, is_uncertain, said};
use crate::dialogs::main_button;
use crate::i18n::{t, ta};
use crate::theme::{FONT_MONO, Tokens};
use crate::ui::{self, Spinner, icon, quiet_button};
use gpui_kit::assets::IconName;
use gpui_kit::component::dialog::DialogId;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable as _, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use hermes_client::Error;
use hermes_client::client::Client;
use hermes_client::plugins::{Entry, Inspection, Install, Origin, Tier};
use serde_json::Map;
use std::cell::Cell;
use std::rc::Rc;

enum Step {
    /// An address is still to be typed.
    Asking,
    /// The gateway reads the source. Nothing is installed.
    Reading,
    /// The user can decide.
    Ready(Inspection),
    Installing(Inspection),
    /// The answer got lost: another try could install twice.
    Unknown,
}

pub struct Review {
    store: Entity<PluginStore>,
    client: Client,
    profile: String,
    /// `None` for an address that the user types.
    entry: Option<Box<Entry>>,
    /// What was read, whatever the boxes say since.
    origin: Origin,
    address: Entity<InputState>,
    commit: Entity<InputState>,
    step: Step,
    error: Option<String>,
    /// The source changed after it was read, so it was read again.
    moved: bool,
    enable: bool,
    force: bool,
    dialog: Rc<Cell<Option<DialogId>>>,
    reading: Task<()>,
    _subscriptions: Vec<Subscription>,
}

/// Asks about an entry of the catalogue, or for an address.
pub fn open(store: Entity<PluginStore>, entry: Option<Entry>, window: &mut Window, cx: &mut App) {
    let title = match &entry {
        Some(entry) => ta("plug.install_title", entry.label()),
        None => t("plug.address_title").to_owned(),
    };
    let dialog = Rc::new(Cell::new(None));
    let review = cx.new(|cx| Review::new(store, entry, dialog.clone(), window, cx));
    let first = Cell::new(true);
    let id = window.open_dialog(cx, move |dialog, window, cx| {
        if first.replace(false) && review.read(cx).entry.is_none() {
            let address = review.read(cx).address.clone();
            address.update(cx, |address, cx| address.focus(window, cx));
        }
        // Enter reads an address. It never installs: that takes the button.
        let enter = review.downgrade();
        dialog.title(ui::heading(title.clone())).w(px(560.)).child(review.clone()).on_ok(move |_, window, cx| {
            let _ = enter.update(cx, |this, cx| this.read_address(window, cx));
            false
        })
    });
    dialog.set(Some(id));
}

impl Review {
    fn new(
        store: Entity<PluginStore>,
        entry: Option<Entry>,
        dialog: Rc<Cell<Option<DialogId>>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let address = cx.new(|cx| InputState::new(window, cx).placeholder(t("plug.address_hint")));
        let commit = cx.new(|cx| InputState::new(window, cx).placeholder(t("plug.commit_hint")));
        let subscriptions = [&address, &commit].map(|field| {
            cx.subscribe_in(field, window, |this: &mut Self, _, event, window, cx| match event {
                // What was read belongs to the address from before.
                InputEvent::Change if !matches!(this.step, Step::Installing(_)) => this.ask_again(cx),
                InputEvent::PressEnter { .. } => this.read_address(window, cx),
                _ => {}
            })
        });
        let mut this = Self {
            client: store.read(cx).client(cx),
            profile: store.read(cx).profile.clone(),
            store,
            origin: entry.as_ref().map_or(Origin::Git { source: String::new(), commit: None }, Entry::origin),
            entry: entry.map(Box::new),
            address,
            commit,
            step: Step::Asking,
            error: None,
            moved: false,
            enable: true,
            force: false,
            dialog,
            reading: Task::ready(()),
            _subscriptions: subscriptions.into(),
        };
        if this.entry.is_some() {
            this.read(cx);
        }
        this
    }

    fn ask_again(&mut self, cx: &mut Context<Self>) {
        self.step = Step::Asking;
        self.error = None;
        self.moved = false;
        self.reading = Task::ready(());
        cx.notify();
    }

    fn read_address(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.step, Step::Asking) || self.entry.is_some() {
            return;
        }
        let source = self.address.read(cx).value().trim().to_owned();
        let commit = Some(self.commit.read(cx).value().trim().to_lowercase()).filter(|commit| !commit.is_empty());
        if source.is_empty() {
            return;
        }
        if commit.as_ref().is_some_and(|commit| !is_commit(commit)) {
            self.error = Some(t("plug.commit_wrong").into());
            return cx.notify();
        }
        self.origin = Origin::Git { source, commit };
        self.read(cx);
    }

    fn read(&mut self, cx: &mut Context<Self>) {
        self.step = Step::Reading;
        self.error = None;
        let (client, profile, origin) = (self.client.clone(), self.profile.clone(), self.origin.clone());
        let entry = self.entry.as_deref().cloned();
        // The catalogue can be read again for it, which is several megabytes.
        let answer = cx.background_spawn(async move { read_source(&client, &profile, &origin, entry).await });
        self.reading = cx.spawn(async move |this, cx| {
            let answer = answer.await;
            let _ = this.update(cx, |this, cx| {
                match answer {
                    Ok((inspection, None)) => this.step = Step::Ready(inspection),
                    Ok((inspection, Some(entry))) => {
                        this.step = Step::Ready(inspection);
                        this.origin = entry.origin();
                        this.entry = Some(Box::new(entry));
                        this.store.update(cx, |store, cx| store.need_catalogue(true, cx));
                    }
                    Err(error) => {
                        this.step = Step::Asking;
                        // Nothing was changed, so this is not the text for a lost install.
                        this.error = Some(crate::server::explain(&error));
                    }
                }
                cx.notify();
            });
        });
        cx.notify();
    }

    fn install(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Step::Ready(reviewed) = &self.step else { return };
        let reviewed = reviewed.clone();
        let install =
            Install { origin: self.origin.clone(), reviewed: reviewed.clone(), enable: self.enable, force: self.force };
        let id = self.entry.as_ref().map_or(reviewed.name.clone(), |entry| entry.name.clone());
        self.step = Step::Installing(reviewed);
        self.error = None;
        self.moved = false;
        let (this, profile) = (cx.weak_entity(), self.profile.clone());
        self.store.update(cx, |store, cx| {
            // A closed dialog is gone, and the store tells the outcome itself.
            store.install(&profile, &id, install, window, cx, move |result, window, cx| {
                this.update(cx, |this, cx| this.finished(result, window, cx)).is_ok()
            });
        });
        cx.notify();
    }

    /// The store is in use while it calls this.
    fn finished(&mut self, result: &Result<Landed, Error>, window: &mut Window, cx: &mut Context<Self>) {
        let step = std::mem::replace(&mut self.step, Step::Unknown);
        match result {
            // The store tells why it is off.
            Ok(Landed::Off { .. }) => self.close(window, cx),
            Ok(Landed::Done(done)) => {
                self.close(window, cx);
                if !done.missing_env.is_empty() {
                    let (store, profile) = (self.store.clone(), self.profile.clone());
                    let (name, missing) = (done.name.clone(), done.missing_env.clone());
                    window.defer(cx, move |window, cx| ask_values(store, profile, name, missing, window, cx));
                }
            }
            Err(error) if error.reason() == "source_moved" => {
                self.read(cx);
                self.moved = true;
            }
            Err(error) => {
                self.error = Some(said(error));
                if let (false, Step::Installing(reviewed)) = (is_uncertain(error), step) {
                    self.step = Step::Ready(reviewed);
                }
            }
        }
        cx.notify();
    }

    fn close(&self, window: &mut Window, cx: &mut App) {
        if let Some(id) = self.dialog.get() {
            window.close_dialog_by_id(id, cx);
        }
    }

    // ---- drawing ----

    fn render_source(&self, tk: &Tokens, cx: &mut Context<Self>) -> Div {
        let agent = self.store.read(cx).agent(&self.profile, cx).map(|agent| note(ta("plug.for_agent", agent), tk));
        let Some(entry) = &self.entry else {
            let fixed = matches!(self.step, Step::Installing(_));
            return v_flex()
                .gap_2()
                .child(Input::new(&self.address).small().disabled(fixed))
                .child(Input::new(&self.commit).small().disabled(fixed))
                .child(note(t("plug.address_note"), tk))
                .children(agent);
        };
        v_flex()
            .gap_1()
            .child(div().font_family(FONT_MONO).text_size(rems(0.78)).child(entry.repo.clone()))
            .when(!entry.subdir.is_empty(), |d| d.child(note(ta("plug.folder", &entry.subdir), tk)))
            .children(agent)
    }

    fn render_review(&self, seen: &Inspection, tk: &Tokens, cx: &mut Context<Self>) -> Div {
        let mut out = v_flex().gap_4();
        let warn = |text: String| line(IconName::CircleAlert, tk.warn, text);
        let mut head = v_flex().gap_1p5().child(line(
            IconName::Check,
            tk.ok,
            ta("plug.read_at", seen.sha.chars().take(12).collect::<String>()),
        ));
        if self.moved {
            head = head.child(warn(t("plug.source_moved").into()));
        }
        head = head.child(match self.entry.as_ref().and_then(|entry| entry.tier) {
            Some(tier @ (Tier::Official | Tier::Verified)) => {
                line(IconName::ShieldCheck, tk.ok, tier_text(tier).into())
            }
            Some(Tier::Community) => warn(tier_text(Tier::Community).into()),
            None => warn(t("plug.unverified").into()),
        });
        head = head.children(seen.warnings.iter().cloned().map(warn));
        out = out.child(head);

        if !desktop::can_install(seen) {
            return out.child(warn(t("plug.desktop_only").into()));
        }
        let mut brings =
            section(t("plug.does"), tk).child(line(IconName::Server, tk.text_soft, t("plug.runs_there").into()));
        if seen.desktop_half {
            brings = brings.child(line(IconName::AppWindow, tk.text_soft, t("plug.desktop_not_shown").into()));
        }
        if let Some(entry) = &self.entry {
            brings = brings.children(facts(entry).into_iter().map(|text| line(IconName::Wrench, tk.text_soft, text)));
        }
        out = out.child(brings);

        let declared = seen.capabilities.as_ref().map(|all| all.declared.as_slice()).unwrap_or_default();
        out = out.child(if declared.is_empty() {
            section(t("plug.rights"), tk).child(note(t("plug.no_rights"), tk))
        } else {
            section(t("plug.rights"), tk).children(declared.iter().map(|(id, text)| {
                let text = if text.is_empty() { id.clone() } else { text.clone() };
                line(IconName::KeyRound, tk.warn, text)
            }))
        });
        if let Some(entry) = self.entry.as_ref().filter(|entry| !entry.known_issues.is_empty()) {
            out = out.child(section(t("plug.issues"), tk).children(entry.known_issues.iter().cloned().map(warn)));
        }
        out.child(self.render_choices(seen, cx))
    }

    fn render_choices(&self, seen: &Inspection, cx: &mut Context<Self>) -> Div {
        let toggle = |id: &'static str, label: &'static str, on: bool, set: fn(&mut Self, bool)| {
            h_flex()
                .justify_between()
                .gap_4()
                .text_size(rems(0.8438))
                .child(div().flex_1().min_w_0().child(label))
                .child(Switch::new(id).small().accessibility_label(label).checked(on).on_change(cx.listener(
                    move |this, on: &bool, _, cx| {
                        set(this, *on);
                        cx.notify();
                    },
                )))
        };
        let there = self.store.read(cx).plugin(&seen.name).is_some_and(|plugin| plugin.is_removable());
        v_flex()
            .gap_2()
            .child(toggle("enable", t("plug.enable_after"), self.enable, |this, on| this.enable = on))
            // The gateway trusts what the catalogue has checked. Elsewhere its scan can ask for caution.
            .when(there, |d| d.child(line(IconName::CircleAlert, Tokens::get(cx).warn, ta("plug.exists", &seen.name))))
            .when(self.entry.is_none() || there, |d| {
                d.child(toggle("force", t("plug.force"), self.force, |this, on| this.force = on))
            })
    }

    fn render_footer(&self, cx: &mut Context<Self>) -> Div {
        let row = h_flex().justify_end().gap_2().flex_wrap();
        let close = |label| {
            quiet_button("close-review", cx)
                .label(label)
                .on_click(cx.listener(|this, _, window, cx| this.close(window, cx)))
        };
        match &self.step {
            Step::Asking if self.entry.is_none() => row.child(close(t("common.cancel"))).child(
                main_button("read-source", t("plug.read"), false)
                    .disabled(self.address.read(cx).value().trim().is_empty())
                    .on_click(cx.listener(|this, _, window, cx| this.read_address(window, cx))),
            ),
            // Reading the entry failed.
            Step::Asking => row.child(close(t("common.close"))).child(
                main_button("read-source", t("common.retry"), false)
                    .on_click(cx.listener(|this, _, _, cx| this.read(cx))),
            ),
            Step::Reading => row.child(close(t("common.cancel"))),
            Step::Ready(seen) => row.child(close(t("common.cancel"))).when(desktop::can_install(seen), |d| {
                d.child(
                    main_button("install", t("plug.install"), false)
                        .on_click(cx.listener(|this, _, window, cx| this.install(window, cx))),
                )
            }),
            Step::Installing(_) => row.child(close(t("plug.background"))),
            Step::Unknown => row.child(close(t("common.close"))),
        }
    }
}

impl Render for Review {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tk = Tokens::get(cx);
        let busy = |text| {
            h_flex().gap_2().text_size(rems(0.8438)).text_color(tk.text_soft).child(Spinner::new(14.)).child(text)
        };
        let error = self.error.clone().map(|error| report("review-error", error, &tk));
        // Never below the fold: the button that failed is right under it.
        let room = dialog_room(window) - if error.is_some() { px(110.) } else { px(0.) };
        let body = match &self.step {
            Step::Reading => Some(busy(t("plug.reading"))),
            Step::Installing(_) => Some(busy(t("plug.installing_note"))),
            Step::Ready(seen) => Some(self.render_review(seen, &tk, cx)),
            Step::Asking | Step::Unknown => None,
        };
        v_flex()
            .gap_4()
            .text_color(tk.text)
            .child(
                v_flex()
                    .id("review")
                    .max_h(room.max(px(120.)))
                    .overflow_y_scroll()
                    .gap_4()
                    .child(self.render_source(&tk, cx))
                    .children(body),
            )
            .children(error)
            .child(self.render_footer(cx))
    }
}

/// What the source of an entry or an address holds, and the entry as it is now if it was another one. The gateway
/// always reads the newest entry, while the list here can be an hour old: what that says about the plugin, and
/// where it comes from, holds only for the commit it names.
async fn read_source(
    client: &Client,
    profile: &str,
    origin: &Origin,
    entry: Option<Entry>,
) -> Result<(Inspection, Option<Entry>), Error> {
    let seen = client.inspect_plugin(profile, origin).await?;
    match entry {
        Some(entry) if !describes(&entry, &entry.name, &seen) => {
            let now = client.plugin_catalogue().await?.into_iter().find(|now| describes(now, &entry.name, &seen));
            now.map(|now| (seen, Some(now))).ok_or_else(|| Error::Invalid(t("plug.entry_changed").into()))
        }
        _ => Ok((seen, None)),
    }
}

fn describes(entry: &Entry, name: &str, seen: &Inspection) -> bool {
    entry.name == name && entry.sha.eq_ignore_ascii_case(&seen.sha)
}

/// How tall the text of a dialog may get before it scrolls.
fn dialog_room(window: &Window) -> Pixels {
    (window.viewport_size().height - px(260.)).max(px(140.))
}

fn is_commit(text: &str) -> bool {
    text.len() == 40 && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// What the catalogue says that an entry brings and needs.
pub fn facts(entry: &Entry) -> Vec<String> {
    let lists = [
        ("plug.tools", &entry.tools),
        ("plug.hooks", &entry.hooks),
        ("plug.middleware", &entry.middleware),
        ("plug.env", &entry.requires_env),
        ("plug.platforms", &entry.platforms),
    ];
    let mut out: Vec<_> =
        lists.into_iter().filter(|(_, all)| !all.is_empty()).map(|(id, all)| ta(id, all.join(", "))).collect();
    if !entry.requires_hermes.is_empty() {
        out.push(ta("plug.requires", &entry.requires_hermes));
    }
    out
}

fn section(title: &'static str, tk: &Tokens) -> Div {
    v_flex().gap_1p5().child(div().text_size(rems(0.75)).text_color(tk.text_faint).child(title))
}

fn note(text: impl Into<SharedString>, tk: &Tokens) -> Div {
    div().text_size(rems(0.78)).text_color(tk.text_soft2).child(text.into())
}

/// One fact with its mark.
pub fn line(mark: IconName, color: Hsla, text: String) -> Div {
    h_flex()
        .items_start()
        .gap_2()
        .text_size(rems(0.8125))
        // As tall as the first line of the text.
        .child(h_flex().flex_none().h(rems(1.31)).child(icon(mark, 14.).text_color(color)))
        .child(div().flex_1().min_w_0().child(text))
}

/// A failure in full, such as the report of a scan.
fn report(id: &'static str, text: String, tk: &Tokens) -> impl IntoElement + use<> {
    div()
        .id(id)
        .max_h(rems(9.))
        .overflow_y_scroll()
        .p_3()
        .rounded(px(6.))
        .border_1()
        .border_color(tk.error_line)
        .bg(tk.error_fill)
        .text_size(rems(0.78))
        .child(text)
}

/// Asks for the variables that a plugin needs. Each goes to the `.env` of the agent and stays nowhere here.
pub fn ask_values(
    store: Entity<PluginStore>,
    profile: String,
    plugin: String,
    names: Vec<String>,
    window: &mut Window,
    cx: &mut App,
) {
    let title = ta("plug.values_title", &plugin);
    let dialog = Rc::new(Cell::new(None));
    let values = cx.new(|cx| Values {
        store,
        profile,
        plugin,
        rows: names.into_iter().map(|name| (name, cx.new(|cx| InputState::new(window, cx).masked(true)))).collect(),
        saving: false,
        error: None,
        dialog: dialog.clone(),
    });
    let first = Cell::new(true);
    let id = window.open_dialog(cx, move |dialog, window, cx| {
        if first.replace(false)
            && let Some((_, field)) = values.read(cx).rows.first().cloned()
        {
            field.update(cx, |field, cx| field.focus(window, cx));
        }
        let enter = values.downgrade();
        dialog.title(ui::heading(title.clone())).w(px(480.)).child(values.clone()).on_ok(move |_, window, cx| {
            let _ = enter.update(cx, |this, cx| this.save(window, cx));
            false
        })
    });
    dialog.set(Some(id));
}

struct Values {
    store: Entity<PluginStore>,
    profile: String,
    plugin: String,
    rows: Vec<(String, Entity<InputState>)>,
    saving: bool,
    error: Option<String>,
    dialog: Rc<Cell<Option<DialogId>>>,
}

impl Values {
    /// Saving, or anything else happens to the plugin.
    fn is_busy(&self, cx: &App) -> bool {
        self.saving || self.store.read(cx).work_of(&self.profile, &self.plugin).is_some()
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.rows.iter().map(|(name, field)| (name.clone(), field.read(cx).value().trim().to_owned()));
        let typed: Vec<_> = typed.filter(|(_, value)| !value.is_empty()).collect();
        if self.is_busy(cx) || typed.is_empty() {
            return;
        }
        self.saving = true;
        self.error = None;
        let this = cx.weak_entity();
        self.store.update(cx, |store, cx| {
            store.save(&self.profile, &self.plugin, typed, Map::new(), window, cx, move |failure, window, cx| {
                let _ = this.update(cx, |this, cx| {
                    this.saving = false;
                    this.error = failure;
                    if let (None, Some(id)) = (&this.error, this.dialog.get()) {
                        window.close_dialog_by_id(id, cx);
                    }
                    cx.notify();
                });
            });
        });
        cx.notify();
    }
}

impl Render for Values {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tk = Tokens::get(cx);
        v_flex()
            .gap_4()
            .text_color(tk.text)
            .child(
                v_flex()
                    .id("values")
                    .max_h(dialog_room(window))
                    .overflow_y_scroll()
                    .gap_3()
                    .child(note(t("plug.values_note"), &tk))
                    .children(self.rows.iter().map(|(name, field)| {
                        v_flex()
                            .gap_1()
                            .child(div().font_family(FONT_MONO).text_size(rems(0.78)).child(name.clone()))
                            .child(Input::new(field).small().mask_toggle().disabled(self.saving))
                    })),
            )
            .children(self.error.clone().map(|error| report("values-error", error, &tk)))
            .child(
                h_flex()
                    .justify_end()
                    .gap_2()
                    .when(self.saving, |d| d.child(Spinner::new(14.)))
                    .child(
                        quiet_button("later", cx)
                            .label(t("plug.later"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        main_button("save-values", t("common.save"), false)
                            .disabled(self.is_busy(cx))
                            .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    #[test]
    fn only_a_whole_commit_is_one() {
        assert!(is_commit(&"a1".repeat(20)));
        assert!(!is_commit("a1b2c3d") && !is_commit("main") && !is_commit(&"g1".repeat(20)));
    }

    #[test]
    fn an_entry_describes_only_the_commit_it_names() {
        let entry = Entry { name: "a".into(), sha: "ab".repeat(20), ..Entry::default() };
        let seen = |sha: String| Inspection { sha, ..Inspection::default() };
        assert!(describes(&entry, "a", &seen("AB".repeat(20))));
        assert!(!describes(&entry, "a", &seen("cd".repeat(20))) && !describes(&entry, "b", &seen("ab".repeat(20))));
    }

    #[test]
    fn an_entry_says_what_it_needs() {
        crate::i18n::set_language(crate::i18n::Language::English);
        assert!(facts(&Entry::default()).is_empty());
        let entry =
            Entry { tools: vec!["water".into(), "sow".into()], requires_hermes: ">=1.0.0".into(), ..Entry::default() };
        assert_eq!(facts(&entry), ["Tools: water, sow", "Needs Hermes >=1.0.0"]);
    }
}
