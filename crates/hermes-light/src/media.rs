//! Files that an answer names: pictures and chips in its text, and saving them. Saved files are never opened.

use crate::chat::{Chat, FileKey, Picture};
use crate::i18n::{t, ta};
use crate::server::explain;
use crate::theme::Tokens;
use crate::ui::{self, icon};
use gpui_kit::assets::IconName;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::text::{
    InlineElement, InlineRenderContext, MarkdownNode, MarkdownParseContext, MarkdownPlugin, markdown_ast,
};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{WindowExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use hermes_client::model::{AttachmentChip, RowId};
use hermes_client::transcript::media;
use std::path::PathBuf;

/// Room for a picture in an answer.
const WIDTH: f32 = 480.;
const HEIGHT: f32 = 360.;
/// Lists and quotes leave this much less room than the column has.
const INSET: f32 = 56.;

/// Draws the links that [`hermes_client::transcript::with_media`] puts in the place of files.
pub struct Files {
    pub chat: WeakEntity<Chat>,
    /// The answer.
    pub row: RowId,
}

impl MarkdownPlugin for Files {
    fn name(&self) -> &str {
        "file"
    }

    fn parse(&self, node: &markdown_ast::Node, _: &MarkdownParseContext<'_>) -> Option<MarkdownNode> {
        let markdown_ast::Node::Image(image) = node else { return None };
        let (chip, tag) = media(&image.url)?;
        let name = chip.name.clone();
        // The tag is what a copy of the selected text gets.
        Some(MarkdownNode::new(self.name().to_owned(), chip).text(tag.clone()).markdown(tag).accessibility_label(name))
    }

    /// Runs while the text is laid out, after the chat has built its rows.
    fn render_inline(
        &self,
        node: &MarkdownNode,
        context: &InlineRenderContext,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<InlineElement> {
        let chip = node.data::<AttachmentChip>()?;
        self.chat.update(cx, |chat, cx| chat.render_file(self.row, chip, context, window, cx)).ok()
    }
}

#[derive(PartialEq)]
enum Mark {
    None,
    Busy,
    Failed,
}

impl Chat {
    fn render_file(
        &mut self,
        row: RowId,
        chip: &AttachmentChip,
        context: &InlineRenderContext,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> InlineElement {
        let key = (Some(row), chip.reference.clone());
        let mut mark = Mark::None;
        if chip.image {
            if let Some(image) = self.image(Some(row), &chip.reference, window, cx) {
                return InlineElement::new(self.render_picture(image));
            }
            mark = match self.pictures.get(&key) {
                Some(Picture::Failed) => Mark::Failed,
                Some(Picture::Unknown) => Mark::None,
                _ => Mark::Busy,
            };
        }
        if self.saving.contains(&key) {
            mark = Mark::Busy;
        } else if self.unsaved.contains(&key) {
            mark = Mark::Failed;
        }
        let tk = Tokens::get(cx);
        let height = 26.;
        let name = chip.name.clone();
        let element = h_flex()
            .id("file")
            .gap_1p5()
            .px_2()
            .max_w(px(self.room()))
            .h(px(height))
            .rounded(px(6.))
            .bg(tk.fill_strong)
            .text_size(rems(0.78))
            .font_weight(FontWeight::NORMAL)
            .text_color(tk.text)
            .cursor_pointer()
            .hover(|d| d.bg(tk.hover))
            .child(match mark {
                Mark::Busy => ui::Spinner::new(14.).color(tk.text_soft2).into_any_element(),
                Mark::Failed => icon(IconName::CircleAlert, 14.).text_color(tk.bad).into_any_element(),
                Mark::None => icon(IconName::FileText, 14.).text_color(tk.text_soft2).into_any_element(),
            })
            .child(div().min_w_0().truncate().child(ui::visible_line(&chip.name)))
            // In a narrow column the sign alone says it, so that the name keeps its room.
            .when(mark == Mark::Failed && self.room() > 200., |d| {
                d.child(div().flex_none().text_color(tk.bad).text_size(rems(0.7)).child(t("file.failed")))
            })
            .tooltip(|window, cx| Tooltip::new(t("file.save")).build(window, cx))
            .on_click(cx.listener(move |this, _, window, cx| this.save(key.clone(), name.clone(), window, cx)));
        // Its middle is on the middle of the letters.
        InlineElement::new(element).with_baseline(px(height / 2.) + context.font_size() * 0.36)
    }

    fn render_picture(&self, image: std::sync::Arc<RenderImage>) -> impl IntoElement + use<> {
        let size = image.size(0);
        let (width, height) = (size.width.0 as f32, size.height.0 as f32);
        let scale = (self.room() / width.max(1.)).min(HEIGHT / height.max(1.)).min(1.);
        let full = image.clone();
        img(image)
            .id("picture")
            .w(px(width * scale))
            .h(px(height * scale))
            .my_1()
            .rounded(px(8.))
            .cursor_pointer()
            .on_click(move |_, window, cx| {
                let full = full.clone();
                // Later: the text around it takes the focus once the click is over, and Escape has to reach the dialog.
                window.defer(cx, move |window, cx| crate::dialogs::picture(full, window, cx));
            })
    }

    /// The text tells its objects nothing about the line they are in.
    fn room(&self) -> f32 {
        (self.column - INSET).clamp(120., WIDTH)
    }

    /// Called while a row is drawn. Its pictures get the new width in the next draw.
    pub(crate) fn set_column(&mut self, width: f32, cx: &mut Context<Self>) {
        if self.column != width {
            self.column = width;
            let this = cx.entity();
            cx.defer(move |cx| this.update(cx, |_, cx| cx.notify()));
        }
    }

    /// Asks where to, then saves the file there. The mark on its chip tells how it goes.
    fn save(&mut self, file: FileKey, name: String, window: &mut Window, cx: &mut Context<Self>) {
        if !self.saving.insert(file.clone()) {
            return;
        }
        let asked = cx.prompt_for_new_path(&downloads(), Some(&saved_name(&name)));
        let (client, profile, session) = (self.server.read(cx).client.clone(), self.profile.clone(), self.session());
        cx.spawn_in(window, async move |this, cx| {
            let target = asked.await;
            let done = match &target {
                Ok(Ok(Some(target))) => Some(client.download(&profile, session.as_deref(), &file.1, target).await),
                _ => None,
            };
            let _ = this.update_in(cx, |this, window, cx| {
                this.saving.remove(&file);
                match (done, target) {
                    (Some(Ok(())), _) => {
                        this.unsaved.remove(&file);
                        window.push_notification(Notification::success(ta("file.saved", ui::visible_line(&name))), cx);
                    }
                    (Some(Err(error)), _) => {
                        this.unsaved.insert(file);
                        let title = ta("file.not_saved", ui::visible_line(&name));
                        window.push_notification(Notification::error(explain(&error)).title(title), cx);
                    }
                    (None, Ok(Err(error))) => {
                        log::warn!("no dialog to save a file: {error}");
                        window.push_notification(Notification::error(t("file.no_dialog")), cx);
                    }
                    // Cancelled.
                    _ => {}
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

fn downloads() -> PathBuf {
    let home = std::env::home_dir().unwrap_or_default();
    Some(home.join("Downloads")).filter(|folder| folder.is_dir()).unwrap_or(home)
}

/// A name that Windows takes: it has some characters, endings and whole names of its own.
fn saved_name(name: &str) -> String {
    const DEVICES: [&str; 6] = ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"];
    // The others turn the direction of the text and can hide what kind of file it is.
    let forbidden = |c: char| {
        c.is_control() || r#"<>:"/\|?*"#.contains(c) || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    };
    let name = name.replace(forbidden, "_");
    let name = name.trim().trim_end_matches(['.', ' ']);
    let stem = name.split('.').next().unwrap_or_default().trim_end().to_uppercase();
    let numbered = |device| {
        let mut number = stem.strip_prefix(device).unwrap_or_default().chars();
        matches!((number.next(), number.next()), (Some('0'..='9' | '¹' | '²' | '³'), None))
    };
    if name.is_empty() {
        "file".into()
    } else if DEVICES.contains(&stem.as_str()) || numbered("COM") || numbered("LPT") {
        format!("_{name}")
    } else {
        name.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // GPUI has a `test` of its own.
    use std::prelude::v1::test;

    #[test]
    fn a_saved_file_has_a_name_that_windows_takes() {
        for (name, saved) in [
            ("반도체 3분기 (최종).pdf", "반도체 3분기 (최종).pdf"),
            ("a:b?.txt", "a_b_.txt"),
            (r#"<a>"b"|c*\d/e"#, "_a__b__c__d_e"),
            ("a\tb\u{7f}.txt", "a_b_.txt"),
            ("a\u{202e}fdp.exe", "a_fdp.exe"),
            ("report. . ", "report"),
            ("...", "file"),
            ("", "file"),
            (".env", ".env"),
            ("con", "_con"),
            ("NUL.txt", "_NUL.txt"),
            ("aux .tar.gz", "_aux .tar.gz"),
            ("Com1.log", "_Com1.log"),
            ("LPT²", "_LPT²"),
            ("COM10.log", "COM10.log"),
            ("console.log", "console.log"),
        ] {
            assert_eq!(saved_name(name), saved);
        }
    }
}
