//! Cards for what the agent waits for: approvals, questions, passwords.

use crate::{
    approval::{self, Kind},
    chat::{Chat, toast},
    dialogs::main_button,
    i18n::{t, ta, tab},
    rows::diff_colors,
    theme::{FONT_MONO, Tokens},
    ui::{follow_language, icon, quiet_button},
};
use gpui_kit::assets::IconName;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use hermes_client::model::{ApprovalChoice, Job, Prompt, PromptKind, Question, SessionKey};
use std::collections::HashSet;

/// Lines of a command and of a change to a file that are shown before the user asks for all of them.
const COMMAND_LINES: usize = 6;
const CHANGE_LINES: usize = 10;

/// What the user has entered so far for one prompt.
pub struct PromptUi {
    /// An answer is on its way.
    sending: bool,
    /// Per question: the chosen labels.
    chosen: Vec<Vec<String>>,
    /// Per question the free text field; for a secret the masked field.
    fields: Vec<Entity<InputState>>,
    /// Numbers of the jobs that the user does not want to allow.
    left_out: HashSet<i64>,
    /// A long command or change is shown to its end.
    whole: bool,
    scroll: ScrollHandle,
    _subscriptions: Vec<Subscription>,
}

impl Chat {
    /// Creates and drops the fields that belong to the open prompts.
    pub(crate) fn sync_prompts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let prompts = self.transcript.prompts();
        self.prompt_ui.retain(|id, _| prompts.iter().any(|p| p.id == *id));
        for prompt in prompts {
            let (count, masked) = match &prompt.kind {
                PromptKind::Clarify { questions } => (questions.len(), false),
                PromptKind::Secret { .. } => (1, true),
                _ => (0, false),
            };
            // The server can send the same request again with other questions.
            if self.prompt_ui.get(&prompt.id).is_some_and(|ui| ui.fields.len() == count) {
                continue;
            }
            let mut subscriptions = Vec::new();
            let fields = (0..count)
                .map(|n| {
                    let hint = if masked { t("connect.password") } else { t("clarify.placeholder") };
                    let field = cx.new(|cx| InputState::new(window, cx).placeholder(hint).masked(masked));
                    let hint = if masked { "connect.password" } else { "clarify.placeholder" };
                    subscriptions.push(follow_language(&field, hint, window, cx));
                    let id = prompt.id.clone();
                    subscriptions.push(cx.subscribe_in(
                        &field,
                        window,
                        move |this, _, event, window, cx| match event {
                            InputEvent::PressEnter { .. } => this.enter(&id, n, window, cx),
                            InputEvent::Change => cx.notify(),
                            _ => {}
                        },
                    ));
                    field
                })
                .collect();
            self.prompt_ui.insert(
                prompt.id.clone(),
                PromptUi {
                    sending: false,
                    chosen: vec![Vec::new(); count],
                    fields,
                    left_out: HashSet::new(),
                    whole: false,
                    scroll: ScrollHandle::new(),
                    _subscriptions: subscriptions,
                },
            );
        }
    }

    pub(crate) fn render_prompts(&self, tk: &Tokens, window: &Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let height = body_height(window.viewport_size().height, window.rem_size());
        self.transcript
            .prompts()
            .iter()
            .map(|prompt| {
                let body = match &prompt.kind {
                    PromptKind::Approval { .. } => self.render_approval(prompt, height, tk, cx).into_any_element(),
                    PromptKind::Clarify { questions } => {
                        self.render_questions(&prompt.id, questions, height, tk, cx).into_any_element()
                    }
                    PromptKind::Secret { title, detail } => {
                        self.render_secret(&prompt.id, title, detail, tk, cx).into_any_element()
                    }
                    PromptKind::Unsupported { title } => div().child(title.clone()).into_any_element(),
                };
                v_flex()
                    .id(SharedString::from(format!("prompt-{}", prompt.id)))
                    .p_4()
                    .gap_3()
                    .rounded(px(10.))
                    .border_1()
                    .border_color(tk.line_field)
                    .bg(tk.card)
                    .text_size(rems(0.875))
                    .child(body)
                    .into_any_element()
            })
            .collect()
    }

    fn render_approval(
        &self,
        prompt: &Prompt,
        height: Pixels,
        tk: &Tokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let (PromptKind::Approval { command, description, choices, jobs }, Some(ui)) =
            (&prompt.kind, self.prompt_ui.get(&prompt.id))
        else {
            return v_flex();
        };
        let command = command.trim_end();
        let card = prompt.raw.get("params").unwrap_or(&prompt.raw);
        let kind = approval::kind(card);
        let title = match kind {
            Kind::Command => t("approval.title"),
            Kind::File => t("approval.title_file"),
            Kind::Folder => t("approval.title_folder"),
            Kind::Site => t("approval.title_site"),
            Kind::Job if jobs.len() > 1 => t("approval.title_jobs"),
            Kind::Job => t("approval.title_job"),
            Kind::JobChange => t("approval.title_job_change"),
        };
        // The command of a card about jobs is only a name for the log of the server.
        let show_command = !command.is_empty() && !matches!(kind, Kind::Job | Kind::JobChange);
        let change = approval::change(card).unwrap_or_default();
        let (shown_command, shown_change) = match ui.whole {
            true => (command, change.as_str()),
            false => (approval::start(command, COMMAND_LINES), approval::start(&change, CHANGE_LINES)),
        };
        // A long text scrolls on its own, so that the facts below it stay in view.
        let code = |name: &'static str, size| {
            div()
                .id(name)
                .flex_none()
                .max_h(height * 0.5)
                .overflow_y_scroll()
                .p_3()
                .rounded(px(6.))
                .bg(tk.fill)
                .font_family(FONT_MONO)
                .text_size(rems(size))
                .line_height(relative(1.6))
        };
        let about = approval::without_jobs(description, jobs);
        let facts = approval::facts(card);
        let kept = self.kept(&prompt.id).count();
        let ticks = (!jobs.is_empty()).then(|| self.render_jobs(&prompt.id, jobs, kept, tk, cx));
        let show_all = |name: &'static str| {
            let id = prompt.id.clone();
            let show = cx.listener(move |this, _: &ClickEvent, _, cx| {
                if let Some(ui) = this.prompt_ui.get_mut(&id) {
                    ui.whole = true;
                    cx.notify();
                }
            });
            h_flex().child(quiet_button(name, cx).label(t("tool.show_all")).xsmall().on_click(show))
        };
        let blocked = ui.sending || (!jobs.is_empty() && kept == 0);
        let has = |choice| choices.contains(&choice);
        let click = |choice: ApprovalChoice| {
            let id = prompt.id.clone();
            cx.listener(move |this, _: &ClickEvent, window, cx| this.approve(&id, choice, window, cx))
        };
        let (deny, session, run) =
            (click(ApprovalChoice::Deny), click(ApprovalChoice::Session), click(ApprovalChoice::Once));
        let body = v_flex()
            .id("approval")
            .gap_3()
            .max_h(height)
            .overflow_y_scroll()
            .track_scroll(&ui.scroll)
            .when(show_command, |d| {
                d.child(code("command", 0.78).child(shown_command.to_owned()))
                    .when(shown_command.len() < command.len(), |d| d.child(show_all("whole-command")))
            })
            .when(!about.is_empty(), |d| {
                d.child(div().text_size(rems(0.8)).text_color(tk.text_soft).child(about.clone()))
            })
            .children(ticks)
            .when(!facts.is_empty(), |d| {
                d.child(v_flex().gap_1().text_size(rems(0.78)).children(facts.into_iter().map(|fact| {
                    h_flex()
                        .items_start()
                        .gap_3()
                        .child(div().flex_none().w(rems(7.)).text_color(tk.text_soft2).child(fact.label))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_color(if fact.warn { tk.warn } else { tk.text })
                                .child(fact.text),
                        )
                })))
            })
            .when(!shown_change.is_empty(), |d| {
                let lines = StyledText::new(shown_change.to_owned()).with_highlights(diff_colors(shown_change, tk));
                d.child(code("change", 0.72).text_color(tk.text_soft).child(lines))
                    .when(shown_change.len() < change.len(), |d| d.child(show_all("whole-change")))
            });
        v_flex()
            .gap_3()
            .child(
                h_flex()
                    .gap_2()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(icon(IconName::ShieldAlert, 17.).text_color(tk.warn))
                    .child(title),
            )
            .child(div().relative().child(body).vertical_scrollbar(&ui.scroll))
            .child(
                h_flex()
                    .flex_wrap()
                    .justify_end()
                    .gap_2()
                    .when(has(ApprovalChoice::Deny), |d| {
                        d.child(
                            quiet_button("deny", cx).label(t("approval.reject")).disabled(ui.sending).on_click(deny),
                        )
                    })
                    // Without "always" there is only one more answer, and it needs no menu.
                    .when(has(ApprovalChoice::Session) && !has(ApprovalChoice::Always), |d| {
                        d.child(
                            quiet_button("approve-session", cx)
                                .outline()
                                .label(t("approval.session"))
                                .disabled(blocked)
                                .on_click(session),
                        )
                    })
                    .when(has(ApprovalChoice::Always), |d| {
                        let (title, text) = approval::always(kind, command, description);
                        let (this, id, session) =
                            (cx.entity().downgrade(), prompt.id.clone(), has(ApprovalChoice::Session));
                        d.child(
                            quiet_button("approve-more", cx)
                                .outline()
                                .label(t("approval.always_menu"))
                                .dropdown_caret(true)
                                .disabled(blocked)
                                .dropdown_menu(move |menu, _, _| {
                                    let send = |choice| {
                                        let (this, id) = (this.clone(), id.clone());
                                        move |window: &mut Window, cx: &mut App| {
                                            let _ = this.update(cx, |this, cx| this.approve(&id, choice, window, cx));
                                        }
                                    };
                                    let (in_chat, always, text) =
                                        (send(ApprovalChoice::Session), send(ApprovalChoice::Always), text.clone());
                                    menu.when(session, |menu| {
                                        menu.item(
                                            PopupMenuItem::new(t("approval.session"))
                                                .on_click(move |_, window, cx| in_chat(window, cx)),
                                        )
                                    })
                                    .item(
                                        PopupMenuItem::new(t("approval.always_menu")).on_click(move |_, window, cx| {
                                            let ok = t("approval.always");
                                            let (text, always) = (text.clone(), always.clone());
                                            crate::dialogs::confirm(title, text, ok, false, window, cx, always);
                                        }),
                                    )
                                }),
                        )
                    })
                    .when(has(ApprovalChoice::Once), |d| {
                        let label = if kind == Kind::Command { t("approval.run") } else { t("approval.allow") };
                        d.child(main_button("approve", label, false).disabled(blocked).on_click(run))
                    }),
            )
    }

    /// The jobs of a card with a tick each. Only the ticked ones are allowed.
    fn render_jobs(
        &self,
        id: &str,
        jobs: &[Job],
        kept: usize,
        tk: &Tokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let ui = self.prompt_ui.get(id);
        let (sending, count) = (ui.is_some_and(|ui| ui.sending), jobs.len());
        v_flex()
            .gap_2()
            .children(jobs.iter().map(|job| {
                let (id, index) = (id.to_owned(), job.index);
                Checkbox::new(("job", index as usize))
                    .small()
                    .items_start()
                    .checked(ui.is_some_and(|ui| !ui.left_out.contains(&index)))
                    .disabled(sending)
                    .child(div().min_w_0().text_size(rems(0.8)).child(approval::job_text(job)))
                    .on_click(cx.listener(move |this, on: &bool, _, cx| {
                        if let Some(ui) = this.prompt_ui.get_mut(&id) {
                            if *on {
                                ui.left_out.remove(&index)
                            } else {
                                ui.left_out.insert(index)
                            };
                            cx.notify();
                        }
                    }))
            }))
            .child(div().text_size(rems(0.75)).text_color(if kept == 0 { tk.warn } else { tk.text_soft2 }).child(
                if kept == 0 { t("approval.jobs_none").to_owned() } else { tab("approval.jobs_kept", kept, count) },
            ))
    }

    /// Numbers of the ticked jobs of an approval card.
    fn kept(&self, id: &str) -> impl Iterator<Item = i64> {
        let jobs = match self.transcript.prompts().iter().find(|p| p.id == id).map(|p| &p.kind) {
            Some(PromptKind::Approval { jobs, .. }) => jobs.as_slice(),
            _ => &[],
        };
        let ui = self.prompt_ui.get(id);
        jobs.iter().map(|job| job.index).filter(move |index| !ui.is_some_and(|ui| ui.left_out.contains(index)))
    }

    fn approve(&mut self, id: &str, choice: ApprovalChoice, window: &mut Window, cx: &mut Context<Self>) {
        let kept: Vec<_> = self.kept(id).collect();
        let Some((key, prompt)) = self.start_answer(id, cx) else { return };
        let (client, id) = (self.server.read(cx).client.clone(), id.to_owned());
        cx.spawn_in(window, async move |this, cx| {
            let result = client.answer_approval(&key, &prompt, choice, &kept).await;
            let _ = this.update_in(cx, |this, window, cx| this.settled(&id, result.map(drop), window, cx));
        })
        .detach();
    }

    fn start_answer(&mut self, id: &str, cx: &mut Context<Self>) -> Option<(SessionKey, Prompt)> {
        let prompt = self.transcript.prompts().iter().find(|p| p.id == id)?.clone();
        let ui = self.prompt_ui.get_mut(id).filter(|ui| !ui.sending)?;
        ui.sending = true;
        cx.notify();
        Some((self.key.clone()?, prompt))
    }

    /// The card goes away with the server's own event. After an error it can be answered again.
    fn settled(
        &mut self,
        id: &str,
        result: Result<(), hermes_client::error::Error>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let secret =
            self.transcript.prompts().iter().any(|p| p.id == id && matches!(p.kind, PromptKind::Secret { .. }));
        match (result, self.prompt_ui.get_mut(id)) {
            // A password must not stay in the field until the server takes the card away.
            (Ok(()), Some(ui)) if secret => {
                for field in &ui.fields {
                    field.update(cx, |field, cx| field.set_value("", window, cx));
                }
            }
            (Ok(()), _) => {}
            (Err(error), ui) => {
                if let Some(ui) = ui {
                    ui.sending = false;
                }
                if error.reason() == "stale_generation" {
                    self.load(window, cx);
                } else {
                    toast(&error, t("approval.send_failed"), window, cx);
                }
            }
        }
        cx.notify();
    }

    fn render_questions(
        &self,
        id: &str,
        questions: &[Question],
        height: Pixels,
        tk: &Tokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let Some(ui) = self.prompt_ui.get(id) else { return v_flex() };
        let answered = self.answered(id, cx).into_iter().filter(|done| *done).count();
        let head = if questions.len() == 1 {
            t("clarify.one").to_owned()
        } else {
            tab("clarify.progress", answered, questions.len())
        };
        let (skip, send) = (id.to_owned(), id.to_owned());
        v_flex()
            .gap_4()
            .child(
                h_flex()
                    .gap_2()
                    .text_size(rems(0.75))
                    .text_color(tk.text_soft2)
                    .child(icon(IconName::MessageCircleQuestionMark, 15.).text_color(tk.accent_text))
                    .child(head),
            )
            .child(
                v_flex().id("questions").gap_4().max_h(height).overflow_y_scroll().track_scroll(&ui.scroll).children(
                    questions.iter().enumerate().map(|(n, question)| {
                        if let Some(answer) = &question.locked {
                            return render_locked(question, answer, tk);
                        }
                        let hint = if question.multiple { t("clarify.multi") } else { t("clarify.single") };
                        v_flex()
                            .gap_1p5()
                            .child(
                                h_flex()
                                    .items_start()
                                    .justify_between()
                                    .gap_3()
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child(question.text.clone()),
                                    )
                                    .when(!question.choices.is_empty(), |d| {
                                        d.child(
                                            div()
                                                .flex_none()
                                                .text_size(rems(0.7))
                                                .text_color(tk.text_faint)
                                                .child(hint),
                                        )
                                    }),
                            )
                            .children(question.choices.iter().enumerate().map(|(c, choice)| {
                                let on = ui.chosen[n].contains(choice);
                                let (label, note) = match choice.strip_suffix(" (Recommended)") {
                                    Some(label) => (label, Some(t("clarify.recommended"))),
                                    None => (choice.as_str(), None),
                                };
                                let (id, choice, multiple) = (id.to_owned(), choice.clone(), question.multiple);
                                h_flex()
                                    .id(("choice", n * 100 + c))
                                    .min_h(px(32.))
                                    .px_2()
                                    .py_1()
                                    .gap_2()
                                    .rounded(px(5.))
                                    .border_1()
                                    .border_color(if on { tk.row_selected_line } else { transparent_black() })
                                    .when(on, |d| d.bg(tk.row_selected))
                                    .hover(|d| d.bg(tk.fill_strong))
                                    .cursor_pointer()
                                    .child(
                                        div()
                                            .flex_none()
                                            .size(px(18.))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .rounded(px(4.))
                                            .bg(if on { tk.accent } else { tk.fill_strong })
                                            .text_color(if on { tk.accent_ink } else { tk.text_soft2 })
                                            .text_size(rems(0.65))
                                            .child(char::from(b'A' + (c % 26) as u8).to_string()),
                                    )
                                    .child(div().min_w_0().child(label.to_owned()))
                                    .children(
                                        note.map(|n| div().text_size(rems(0.75)).text_color(tk.text_faint).child(n)),
                                    )
                                    .on_click(
                                        cx.listener(move |this, _, _, cx| this.choose(&id, n, &choice, multiple, cx)),
                                    )
                            }))
                            .child(Input::new(&ui.fields[n]).small().disabled(ui.sending))
                    }),
                ),
            )
            .child(
                h_flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        quiet_button("skip", cx)
                            .label(t("clarify.skip"))
                            .disabled(ui.sending)
                            .on_click(cx.listener(move |this, _, window, cx| this.skip(&skip, window, cx))),
                    )
                    .child(
                        main_button("confirm-answers", t("clarify.confirm"), false)
                            .disabled(ui.sending || answered == 0)
                            .on_click(cx.listener(move |this, _, window, cx| this.answer(&send, window, cx))),
                    ),
            )
    }

    fn choose(&mut self, id: &str, question: usize, choice: &str, multiple: bool, cx: &mut Context<Self>) {
        if let Some(ui) = self.prompt_ui.get_mut(id).filter(|ui| !ui.sending) {
            let chosen = &mut ui.chosen[question];
            if let Some(at) = chosen.iter().position(|c| c == choice) {
                chosen.remove(at);
            } else {
                if !multiple {
                    chosen.clear();
                }
                chosen.push(choice.to_owned());
            }
            cx.notify();
        }
    }

    /// Typed text wins over a single choice and joins several choices.
    fn answer_of(&self, id: &str, question: usize, cx: &App) -> Vec<String> {
        let Some(ui) = self.prompt_ui.get(id) else { return Vec::new() };
        let typed = ui.fields[question].read(cx).value();
        let prompt = self.transcript.prompts().iter().find(|p| p.id == id);
        if prompt.is_some_and(|p| matches!(p.kind, PromptKind::Secret { .. })) {
            // A password may begin or end with a space.
            return if typed.is_empty() { Vec::new() } else { vec![typed.to_string()] };
        }
        let typed = typed.trim().to_owned();
        let multiple = self.transcript.prompts().iter().any(|p| {
            p.id == id && matches!(&p.kind, PromptKind::Clarify { questions } if questions.get(question).is_some_and(|q| q.multiple))
        });
        let mut answer = if multiple || typed.is_empty() { ui.chosen[question].clone() } else { Vec::new() };
        if !typed.is_empty() {
            answer.push(typed);
        }
        answer
    }

    /// Per question whether it has an answer, here or already on the server.
    fn answered(&self, id: &str, cx: &App) -> Vec<bool> {
        let count = self.prompt_ui.get(id).map_or(0, |ui| ui.fields.len());
        let questions = match self.transcript.prompts().iter().find(|p| p.id == id).map(|p| &p.kind) {
            Some(PromptKind::Clarify { questions }) => questions.as_slice(),
            _ => &[],
        };
        let locked = |n: usize| questions.get(n).is_some_and(|q| q.locked.is_some());
        (0..count).map(|n| locked(n) || !self.answer_of(id, n, cx).is_empty()).collect()
    }

    /// Enter in the field of question `n` goes to the next one without an answer. Only when there is none
    /// left it sends: an answer cannot be taken back, and the agent goes on with what it got.
    fn enter(&mut self, id: &str, n: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ui) = self.prompt_ui.get(id) else { return };
        // The composing syllable is not part of the text yet.
        if ui.fields[n].read(cx).is_composing() {
            return;
        }
        match next_open(&self.answered(id, cx), n) {
            Some(next) => {
                ui.scroll.scroll_to_item(next);
                ui.fields[next].clone().update(cx, |field, cx| field.focus(window, cx));
            }
            None => self.answer(id, window, cx),
        }
    }

    fn answer(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(prompt) = self.transcript.prompts().iter().find(|p| p.id == id) else { return };
        let secret = matches!(prompt.kind, PromptKind::Secret { .. });
        if !self.answered(id, cx).contains(&true) {
            return;
        }
        let count = self.prompt_ui.get(id).map_or(0, |ui| ui.fields.len());
        let answers: Vec<_> = (0..count).map(|n| self.answer_of(id, n, cx)).collect();
        let Some((key, prompt)) = self.start_answer(id, cx) else { return };
        let (client, id) = (self.server.read(cx).client.clone(), id.to_owned());
        cx.spawn_in(window, async move |this, cx| {
            let result = if secret {
                let value = answers.into_iter().flatten().next().unwrap_or_default();
                client.answer_secret(&prompt, &value).await.map(drop)
            } else {
                client.answer_clarify(&key, &prompt, answers).await.map(drop)
            };
            let _ = this.update_in(cx, |this, window, cx| this.settled(&id, result, window, cx));
        })
        .detach();
    }

    fn skip(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some((key, prompt)) = self.start_answer(id, cx) else { return };
        let (client, id) = (self.server.read(cx).client.clone(), id.to_owned());
        cx.spawn_in(window, async move |this, cx| {
            let result = match prompt.kind {
                PromptKind::Secret { .. } => client.answer_secret(&prompt, "").await.map(drop),
                _ => client.cancel_clarify(&key, &prompt).await.map(drop),
            };
            let _ = this.update_in(cx, |this, window, cx| this.settled(&id, result, window, cx));
        })
        .detach();
    }

    fn render_secret(
        &self,
        id: &str,
        title: &str,
        detail: &str,
        tk: &Tokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let Some(ui) = self.prompt_ui.get(id) else { return v_flex() };
        let (skip, send) = (id.to_owned(), id.to_owned());
        let empty = ui.fields[0].read(cx).value().is_empty();
        let sudo = self.transcript.prompts().iter().any(|p| p.id == id && p.raw["method"] == "sudo");
        let head = if sudo { t("secret.title").to_owned() } else { ta("secret.key", title) };
        v_flex()
            .gap_3()
            .child(
                h_flex()
                    .gap_2()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(icon(IconName::KeyRound, 17.).text_color(tk.warn))
                    .child(head),
            )
            .when(!detail.is_empty(), |d| {
                d.child(
                    div()
                        .text_size(rems(0.78))
                        .text_color(tk.text_soft)
                        .when(sudo, |d| d.font_family(FONT_MONO))
                        .child(detail.to_owned()),
                )
            })
            .child(Input::new(&ui.fields[0]).disabled(ui.sending))
            .child(
                h_flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        quiet_button("skip-secret", cx)
                            .label(t("clarify.skip"))
                            .disabled(ui.sending)
                            .on_click(cx.listener(move |this, _, window, cx| this.skip(&skip, window, cx))),
                    )
                    .child(
                        main_button("send-secret", t("secret.send"), false)
                            .disabled(ui.sending || empty)
                            .on_click(cx.listener(move |this, _, window, cx| this.answer(&send, window, cx))),
                    ),
            )
    }
}

/// The height of the part of a card that scrolls. Its buttons must stay in a low window, also with large text.
fn body_height(window: Pixels, rem: Pixels) -> Pixels {
    (window - rem * 15.).min(rem * 26.).max(rem * 5.)
}

/// The next question without an answer after `from`, or from the start again.
fn next_open(answered: &[bool], from: usize) -> Option<usize> {
    (1..=answered.len()).map(|step| (from + step) % answered.len()).find(|n| !answered[*n])
}

/// A question that has its answer on the server. It is final: an answer from here would replace it.
fn render_locked(question: &Question, answer: &[String], tk: &Tokens) -> Div {
    let answer = match answer {
        [] => t("clarify.skipped").to_owned(),
        picks => picks.join(", "),
    };
    v_flex().gap_1p5().child(div().font_weight(FontWeight::SEMIBOLD).child(question.text.clone())).child(
        h_flex()
            .items_start()
            .gap_2()
            .text_color(tk.text_soft)
            .child(icon(IconName::Check, 14.).mt(px(3.)).flex_none().text_color(tk.ok))
            .child(div().flex_1().min_w_0().child(answer)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    // GPUI has a `test` of its own.
    use std::prelude::v1::test;

    #[test]
    fn the_buttons_of_a_card_stay_in_the_window() {
        assert_eq!(body_height(px(800.), px(16.)), px(416.));
        assert_eq!(body_height(px(440.), px(16.)), px(200.));
        assert_eq!(body_height(px(800.), px(28.)), px(380.));
        assert_eq!(body_height(px(360.), px(28.)), px(140.));
    }

    #[test]
    fn enter_goes_to_the_next_question_without_an_answer() {
        assert_eq!(next_open(&[true, false, false], 0), Some(1));
        assert_eq!(next_open(&[true, true, false], 0), Some(2), "the second one is answered already");
        assert_eq!(next_open(&[false, true, true], 2), Some(0));
        assert_eq!(next_open(&[true, true, false], 2), Some(2), "nothing is sent from an empty last field");
        assert_eq!(next_open(&[true, true, true], 1), None);
        assert_eq!(next_open(&[true], 0), None);
    }
}
