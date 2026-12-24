//! The message box: text, attachments, slash suggestions, model and effort, send and stop.

use crate::{
    i18n::{t, ta},
    ime,
    theme::Tokens,
    ui::{self, icon, icon_button, quiet_button},
};
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Enter, InputEvent, Textarea, TextareaState};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Disableable as _, Sizable as _, Size, WindowExt as _, notification::Notification};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use hermes_client::api::is_picture;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Client limit. Base64 over the socket delays every event behind it.
const MAX_FILE: u64 = 25 * 1024 * 1024;
/// The server refuses a message with more pictures.
const MAX_IMAGES: usize = 10;
/// A longer paste becomes a text file.
const LONG_PASTE: usize = 3000;

#[derive(Clone)]
pub struct LocalFile {
    pub name: String,
    pub mime: &'static str,
    pub bytes: Arc<Vec<u8>>,
}

impl LocalFile {
    pub fn is_image(&self) -> bool {
        is_picture(self.mime)
    }
}

#[derive(Clone)]
pub struct Command {
    pub name: String,
    pub description: String,
}

pub enum ComposerEvent {
    /// `queue`: the user asked to wait for the running turn (Ctrl+Enter).
    Submit {
        text: String,
        files: Vec<LocalFile>,
        queue: bool,
    },
    Stop,
    /// `press`: where the mouse went down, if it was the mouse.
    PickModel {
        press: Option<Point<Pixels>>,
    },
    Changed,
    /// Up in an empty box.
    Recall,
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub struct Status {
    pub running: bool,
    pub stopping: bool,
    /// An approval or a question is open: Escape must not stop the turn.
    pub waiting: bool,
    pub offline: bool,
    pub read_only: bool,
}

pub struct Composer {
    pub input: Entity<TextareaState>,
    ask: SharedString,
    files: Vec<LocalFile>,
    /// Files being read. The message waits for them.
    reading: usize,
    commands: Arc<Vec<Command>>,
    selected: usize,
    menu_dismissed: bool,
    status: Status,
    model: SharedString,
    model_id: SharedString,
    effort: Option<SharedString>,
    fast: bool,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<ComposerEvent> for Composer {}

impl Composer {
    pub fn new(ask: String, draft: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let ask = SharedString::from(ask);
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 14)
                .submit_on_enter(true)
                .placeholder(ask.clone())
                .default_value(draft)
        });
        let subscriptions = vec![cx.subscribe_in(&input, window, |this, _, event, window, cx| match event {
            InputEvent::PressEnter { shift: false, secondary } => this.enter(*secondary, window, cx),
            InputEvent::Change => {
                this.menu_dismissed = false;
                this.selected = 0;
                cx.emit(ComposerEvent::Changed);
                cx.notify();
            }
            _ => {}
        })];
        Self {
            input,
            ask,
            files: Vec::new(),
            reading: 0,
            commands: Arc::default(),
            selected: 0,
            menu_dismissed: false,
            status: Status::default(),
            model: SharedString::default(),
            model_id: SharedString::default(),
            effort: None,
            fast: false,
            _subscriptions: subscriptions,
        }
    }

    /// The hint in the empty box.
    pub fn set_ask(&mut self, ask: String, window: &mut Window, cx: &mut Context<Self>) {
        self.ask = ask.into();
        self.input.update(cx, |input, cx| input.set_placeholder(self.ask.clone(), window, cx));
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |input, cx| input.focus(window, cx));
    }

    pub fn text(&self, cx: &App) -> String {
        self.input.read(cx).value().to_string()
    }

    pub fn set_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        // Only its own composition. The user may be typing somewhere else when this text arrives.
        if self.input.read(cx).is_composing() {
            ime::cancel(window);
        }
        self.input.update(cx, |input, cx| {
            input.set_value(text.to_owned(), window, cx);
            input.set_selected_range(text.len()..text.len(), cx);
        });
        // The input reports only what was typed.
        cx.emit(ComposerEvent::Changed);
        cx.notify();
    }

    pub fn take_files(&mut self) -> Vec<LocalFile> {
        std::mem::take(&mut self.files)
    }

    pub fn put_files(&mut self, files: Vec<LocalFile>, cx: &mut Context<Self>) {
        self.files.splice(0..0, files);
        cx.notify();
    }

    pub fn has_files(&self) -> bool {
        !self.files.is_empty() || self.reading > 0
    }

    /// Puts a refused message back without losing what was typed since.
    pub fn restore(&mut self, text: &str, files: Vec<LocalFile>, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.text(cx);
        let joined = if typed.trim().is_empty() { text.to_owned() } else { format!("{text}\n{typed}") };
        self.files.splice(0..0, files);
        self.set_text(&joined, window, cx);
    }

    pub fn set_status(&mut self, status: Status, cx: &mut Context<Self>) {
        if self.status != status {
            self.status = status;
            cx.notify();
        }
    }

    pub fn set_model(&mut self, id: &str, effort: Option<&str>, fast: bool, cx: &mut Context<Self>) {
        if self.model_id != id || self.effort.as_deref() != effort || self.fast != fast {
            self.model = ui::model_name(id).into();
            self.model_id = id.to_owned().into();
            self.effort = effort.map(|e| e.to_owned().into());
            self.fast = fast;
            cx.notify();
        }
    }

    pub fn set_commands(&mut self, commands: Arc<Vec<Command>>, cx: &mut Context<Self>) {
        self.commands = commands;
        cx.notify();
    }

    /// Commands matching the typed `/word`, while it is the only word.
    fn suggestions(&self, cx: &App) -> Vec<Command> {
        let text = self.input.read(cx).value();
        if self.menu_dismissed || !text.starts_with('/') || text.contains(char::is_whitespace) {
            return Vec::new();
        }
        matching(&self.commands, &text.to_lowercase())
    }

    fn accept(&mut self, command: &Command, window: &mut Window, cx: &mut Context<Self>) {
        self.set_text(&format!("{} ", command.name), window, cx);
        self.focus(window, cx);
    }

    fn enter(&mut self, queue: bool, window: &mut Window, cx: &mut Context<Self>) {
        let menu = self.suggestions(cx);
        if let Some(command) = menu.get(self.selected) {
            let command = command.clone();
            self.accept(&command, window, cx);
            return;
        }
        self.submit(queue, window, cx);
    }

    fn submit(&mut self, queue: bool, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.text(cx);
        let empty = text.trim().is_empty() && self.files.is_empty();
        if empty || self.reading > 0 || self.status.offline || self.status.read_only {
            return;
        }
        let files = std::mem::take(&mut self.files);
        self.set_text("", window, cx);
        cx.emit(ComposerEvent::Submit { text: text.trim_end().to_owned(), files, queue });
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        let plain = !event.keystroke.modifiers.modified();
        let menu = self.suggestions(cx);
        if !plain || self.input.read(cx).is_composing() {
            return;
        }
        match key {
            "down" if !menu.is_empty() => self.selected = (self.selected + 1) % menu.len(),
            "up" if !menu.is_empty() => self.selected = (self.selected + menu.len() - 1) % menu.len(),
            "tab" if !menu.is_empty() => {
                let command = menu[self.selected.min(menu.len() - 1)].clone();
                self.accept(&command, window, cx);
            }
            "escape" if !menu.is_empty() => self.menu_dismissed = true,
            // Held since it closed a menu or a dialog, it does not mean the answer.
            "escape" if self.status.running && !self.status.waiting && !event.is_held => cx.emit(ComposerEvent::Stop),
            "up" if self.input.read(cx).value().is_empty() => cx.emit(ComposerEvent::Recall),
            _ => return,
        }
        window.prevent_default();
        cx.stop_propagation();
        cx.notify();
    }

    fn paste(&mut self, item: &ClipboardItem, window: &mut Window, cx: &mut Context<Self>) -> bool {
        // Excel and browsers put text and a picture on the clipboard together; the text wins. Files from
        // Explorer have no text of their own, and `item.text()` would answer with their paths.
        let own_text = item.entries().iter().any(|entry| matches!(entry, ClipboardEntry::String(_)));
        if let Some(text) = item.text().filter(|text| own_text && !text.is_empty()) {
            if text.chars().count() <= LONG_PASTE {
                return false;
            }
            let bytes = Arc::new(text.into_bytes());
            self.add(LocalFile { name: "pasted.txt".into(), mime: "text/plain", bytes }, window, cx);
            return true;
        }
        let mut taken = false;
        for entry in attachable(item.entries()) {
            match entry {
                ClipboardEntry::Image(image) => {
                    let (mime, extension) = match image.format {
                        ImageFormat::Jpeg => ("image/jpeg", "jpg"),
                        ImageFormat::Gif => ("image/gif", "gif"),
                        ImageFormat::Webp => ("image/webp", "webp"),
                        ImageFormat::Bmp => ("image/bmp", "bmp"),
                        ImageFormat::Svg => ("image/svg+xml", "svg"),
                        ImageFormat::Tiff => ("image/tiff", "tiff"),
                        _ => ("image/png", "png"),
                    };
                    let name = format!("pasted-image.{extension}");
                    let bytes = match image.format {
                        ImageFormat::Bmp => mend_bmp(image.bytes.clone()),
                        _ => image.bytes.clone(),
                    };
                    let file = LocalFile { name: name.clone(), mime, bytes: Arc::new(bytes) };
                    self.add_later(name, async move { Ok(Some(file)) }, window, cx);
                    taken = true;
                }
                ClipboardEntry::ExternalPaths(paths) => {
                    self.add_paths(paths.paths().to_vec(), window, cx);
                    taken = true;
                }
                ClipboardEntry::String(_) => {}
            }
        }
        taken
    }

    fn add(&mut self, file: LocalFile, window: &mut Window, cx: &mut Context<Self>) {
        if file.bytes.len() as u64 > MAX_FILE {
            window.push_notification(Notification::warning(ta("attach.too_big", &file.name)), cx);
        } else if file.is_image() && self.files.iter().filter(|file| file.is_image()).count() >= MAX_IMAGES {
            window.push_notification(Notification::warning(ta("attach.too_many", MAX_IMAGES)), cx);
        } else {
            self.files.push(file);
            cx.emit(ComposerEvent::Changed);
        }
        cx.notify();
    }

    pub fn add_paths(&mut self, paths: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        for path in paths {
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let file_name = name.clone();
            let read = async move {
                let meta = std::fs::metadata(&path)?;
                if !meta.is_file() {
                    return Err(std::io::ErrorKind::InvalidInput.into());
                }
                if meta.len() > MAX_FILE {
                    return Ok(None);
                }
                let bytes = Arc::new(std::fs::read(&path)?);
                Ok(Some(LocalFile { mime: mime_of(&file_name), name: file_name, bytes }))
            };
            self.add_later(name, read, window, cx);
        }
    }

    /// Adds a file once `read` is through. `None` means it is too large.
    fn add_later(
        &mut self,
        name: String,
        read: impl Future<Output = std::io::Result<Option<LocalFile>>> + Send + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.reading += 1;
        cx.notify();
        let svg = cx.svg_renderer();
        cx.spawn_in(window, async move |this, cx| {
            let read = async move { read.await.map(|file| file.map(|file| as_png(file, &svg))) };
            let read = cx.background_spawn(read).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.reading -= 1;
                match read {
                    Ok(Some(file)) => this.add(file, window, cx),
                    Ok(None) => window.push_notification(Notification::warning(ta("attach.too_big", &name)), cx),
                    Err(_) => window.push_notification(Notification::error(ta("attach.failed", &name)), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn choose_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(t("composer.attach").into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = chosen.await {
                let _ = this.update_in(cx, |this, window, cx| this.add_paths(paths, window, cx));
            }
        })
        .detach();
    }

    fn render_menu(&self, menu: &[Command], tk: &Tokens, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .absolute()
            .bottom_full()
            .left_0()
            .mb_2()
            .w(rems(30.))
            .max_w_full()
            .p_1()
            .rounded(px(8.))
            .bg(tk.menu)
            .border_1()
            .border_color(tk.line_menu)
            .shadow_lg()
            .occlude()
            .children(menu.iter().enumerate().map(|(ix, command)| {
                div()
                    .id(("slash", ix))
                    .flex()
                    .gap_3()
                    .px_2()
                    .py_1p5()
                    .rounded(px(4.))
                    .text_size(rems(0.8125))
                    .when(ix == self.selected, |d| d.bg(tk.fill_strong))
                    .hover(|d| d.bg(tk.fill_strong))
                    .child(div().flex_none().font_weight(FontWeight::SEMIBOLD).child(command.name.clone()))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(tk.text_soft2)
                            .child(command.description.clone()),
                    )
                    .on_click(cx.listener({
                        let command = command.clone();
                        move |this, _, window, cx| this.accept(&command, window, cx)
                    }))
            }))
    }

    fn render_files(&self, tk: &Tokens, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_wrap()
            .gap_2()
            .px_3()
            .pt_3()
            .children(self.files.iter().enumerate().map(|(ix, file)| {
                let name = if file.is_image() { IconName::Image } else { IconName::FileText };
                div()
                    .id(("file", ix))
                    .flex()
                    .items_center()
                    .gap_2()
                    .pl_2()
                    .pr_1()
                    .h(px(30.))
                    .max_w(rems(16.))
                    .rounded(px(6.))
                    .bg(tk.fill_strong)
                    .text_size(rems(0.75))
                    .child(icon(name, 14.).text_color(tk.text_soft2))
                    .child(div().min_w_0().truncate().child(file.name.clone()))
                    .child(icon_button(("remove-file", ix), IconName::X, t("common.delete"), cx).xsmall().on_click(
                        cx.listener(move |this, _, _, cx| {
                            if ix < this.files.len() {
                                this.files.remove(ix);
                                cx.notify();
                            }
                        }),
                    ))
            }))
            .when(self.reading > 0, |d| {
                d.child(div().h(px(30.)).flex().items_center().child(ui::Spinner::new(14.).color(tk.text_soft2)))
            })
    }

    fn render_send(&self, has_text: bool, tk: &Tokens, cx: &mut Context<Self>) -> impl IntoElement {
        let stop = self.status.running && !has_text;
        let (fill, tip) = if stop { (tk.cta, t("composer.stop")) } else { (tk.accent, t("composer.send")) };
        let enabled = if stop {
            !self.status.stopping
        } else {
            has_text && self.reading == 0 && !self.status.offline && !self.status.read_only
        };
        div()
            .id("send")
            .role(Role::Button)
            .aria_label(tip)
            .flex_none()
            .size(px(34.))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(if enabled { fill } else { tk.fill_strong })
            .map(|d| match stop {
                true => {
                    d.child(div().size(px(11.)).rounded(px(2.)).bg(if enabled { tk.cta_ink } else { tk.text_faint }))
                }
                false => {
                    d.child(icon(IconName::ArrowUp, 17.).text_color(if enabled { white() } else { tk.text_faint }))
                }
            })
            .tooltip(move |window, cx| Tooltip::new(tip).build(window, cx))
            .when(enabled, |d| {
                d.cursor_pointer().hover(|d| d.opacity(0.88)).on_click(cx.listener(move |this, _, window, cx| {
                    if stop {
                        cx.emit(ComposerEvent::Stop);
                    } else {
                        this.submit(false, window, cx);
                    }
                }))
            })
    }
}

impl Render for Composer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tk = Tokens::get(cx);
        let menu = self.suggestions(cx);
        self.selected = self.selected.min(menu.len().saturating_sub(1));
        let has_text = self.has_files() || !self.input.read(cx).value().trim().is_empty();
        let focused = self.input.read(cx).focus_handle(cx).contains_focused(window, cx);
        let paste = cx.entity().downgrade();
        div()
            .id("composer")
            .relative()
            .w_full()
            .rounded(px(12.))
            .bg(tk.composer)
            .border_1()
            .border_color(if focused { tk.line_field } else { tk.line })
            .capture_key_down(cx.listener(Self::key))
            .capture_action(cx.listener(|this, _: &Enter, window, cx| ime::settle(&this.input, window, cx)))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                this.add_paths(paths.paths().to_vec(), window, cx);
            }))
            .drag_over::<ExternalPaths>(move |style, _, _, _| style.border_color(tk.accent_text))
            .when(!menu.is_empty(), |d| d.child(self.render_menu(&menu, &tk, cx)))
            .when(self.has_files(), |d| d.child(self.render_files(&tk, cx)))
            .child(
                div()
                    .flex()
                    .items_end()
                    .gap_1()
                    .p(px(9.))
                    .child(
                        icon_button("attach", IconName::Plus, t("composer.attach"), cx)
                            .with_size(Size::Size(px(34.)))
                            .disabled(self.status.read_only)
                            .on_click(cx.listener(|this, _, window, cx| this.choose_files(window, cx))),
                    )
                    .child(
                        div().flex_1().min_w_0().min_h(px(34.)).py(px(4.)).child(
                            Textarea::new(&self.input)
                                .appearance(false)
                                .bordered(false)
                                .with_size(Size::Small)
                                .text_size(rems(0.9375))
                                .line_height(rems(1.375))
                                // Words that cannot be sent here any more can still be copied.
                                .disabled(self.status.read_only && !has_text)
                                .aria_label(self.ask.clone())
                                .on_paste(move |item, window, cx| {
                                    paste.update(cx, |this, cx| this.paste(item, window, cx)).unwrap_or(false)
                                }),
                        ),
                    )
                    .when(!self.model.is_empty(), |d| {
                        d.child(
                            quiet_button("model", cx)
                                .h(px(34.))
                                .tooltip(self.model_id.clone())
                                .on_click(cx.listener(|_, click, _, cx| {
                                    let press = match click {
                                        ClickEvent::Mouse(click) => Some(click.down.position),
                                        _ => None,
                                    };
                                    cx.emit(ComposerEvent::PickModel { press });
                                }))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1p5()
                                        .h(px(34.))
                                        .text_size(rems(0.8125))
                                        .when(self.fast, |d| d.child(icon(IconName::Zap, 13.)))
                                        .child(
                                            div()
                                                .max_w(rems(11.))
                                                .truncate()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(tk.text)
                                                .child(self.model.clone()),
                                        )
                                        .when_some(self.effort.clone(), |d, effort| {
                                            d.child(div().text_color(tk.text_soft2).child(ui::effort_name(&effort)))
                                        }),
                                ),
                        )
                    })
                    .child(self.render_send(has_text, &tk, cx)),
            )
    }
}

/// The commands that begin with `typed`, then those that only contain it.
fn matching(commands: &[Command], typed: &str) -> Vec<Command> {
    let word = typed.trim_start_matches('/');
    let bare = |command: &Command| command.name.trim_start_matches('/').to_lowercase();
    let mut hits: Vec<_> = commands.iter().filter(|c| bare(c).starts_with(word)).cloned().collect();
    hits.extend(commands.iter().filter(|c| !bare(c).starts_with(word) && bare(c).contains(word)).cloned());
    hits.truncate(8);
    // A fully typed command needs no menu.
    if hits.len() == 1 && bare(&hits[0]) == word { Vec::new() } else { hits }
}

/// What of the clipboard to attach. Some apps offer a picture as a file and as pixels at once. The file has
/// its name and its own format, unless it is gone already.
fn attachable(entries: &[ClipboardEntry]) -> Vec<&ClipboardEntry> {
    let is_picture = |path: &PathBuf| mime_of(&path.to_string_lossy()).starts_with("image/") && path.is_file();
    let file = entries.iter().any(|entry| match entry {
        ClipboardEntry::ExternalPaths(paths) => paths.paths().iter().any(is_picture),
        _ => false,
    });
    let pixels = entries.iter().any(|entry| matches!(entry, ClipboardEntry::Image(_)));
    let gone = |paths: &[PathBuf]| paths.iter().all(|path: &PathBuf| !Path::is_file(path));
    let wanted = |entry: &&ClipboardEntry| match entry {
        ClipboardEntry::Image(_) => !file,
        ClipboardEntry::ExternalPaths(paths) => !(pixels && gone(paths.paths())),
        ClipboardEntry::String(_) => false,
    };
    entries.iter().filter(wanted).collect()
}

/// GPUI puts a file header before the bitmap of the Windows clipboard. It counts three colour masks after
/// the info header, but the newer, longer info headers have the masks inside.
fn mend_bmp(mut bytes: Vec<u8>) -> Vec<u8> {
    const FILE_HEADER: u32 = 14;
    const OLD_INFO_HEADER: u32 = 40;
    const MASKS: u32 = 12;
    const BITFIELDS: u32 = 3;
    let number = |at: usize| bytes.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    if let (Some(pixels), Some(header), Some(BITFIELDS)) = (number(10), number(14), number(30))
        && header > OLD_INFO_HEADER
        && pixels.checked_sub(header) == Some(FILE_HEADER + MASKS)
    {
        bytes[10..14].copy_from_slice(&(pixels - MASKS).to_le_bytes());
    }
    bytes
}

/// Windows puts screenshots on the clipboard as BMP, which no model provider takes. What cannot be turned
/// into a PNG goes along as a plain file.
fn as_png(file: LocalFile, svg: &SvgRenderer) -> LocalFile {
    let picture = match file.mime {
        "image/bmp" | "image/tiff" => image::load_from_memory(&file.bytes).ok(),
        "image/svg+xml" => drawn(&file.bytes, svg),
        _ => return file,
    };
    let mut png = std::io::Cursor::new(Vec::new());
    match picture.map(|picture| picture.write_to(&mut png, image::ImageFormat::Png)) {
        Some(Ok(())) => {
            let stem = file.name.rsplit_once('.').map_or(file.name.as_str(), |(stem, _)| stem);
            LocalFile { name: format!("{stem}.png"), mime: "image/png", bytes: Arc::new(png.into_inner()) }
        }
        _ => file,
    }
}

/// The renderer opens every file that a drawing names. Such a name can mean another computer, and Windows
/// signs in there with the account of the user.
fn stands_alone(svg: &[u8]) -> bool {
    let Ok(svg) = std::str::from_utf8(svg) else { return false };
    let inside = |rest: &str| {
        let value = rest.trim_start().strip_prefix('=').map(str::trim_start).unwrap_or_default();
        ["\"#", "'#", "\"data:", "'data:"].iter().any(|start| value.starts_with(start))
    };
    // An entity can hold such a name in pieces.
    !svg.contains("<!ENTITY") && svg.split("href").skip(1).all(inside)
}

fn drawn(bytes: &[u8], svg: &SvgRenderer) -> Option<image::DynamicImage> {
    if !stands_alone(bytes) {
        return None;
    }
    let drawn = svg.render_single_frame(bytes, 1.).ok()?;
    let (size, mut pixels) = (drawn.size(0), drawn.as_bytes(0)?.to_vec());
    // GPUI has BGRA.
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    image::RgbaImage::from_raw(size.width.0 as u32, size.height.0 as u32, pixels).map(Into::into)
}

fn mime_of(name: &str) -> &'static str {
    let extension = name.rsplit('.').next().unwrap_or_default().to_ascii_lowercase();
    match extension.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "tif" | "tiff" => "image/tiff",
        "heic" => "image/heic",
        "avif" => "image/avif",
        "pdf" => "application/pdf",
        "json" => "application/json",
        "csv" => "text/csv",
        "md" => "text/markdown",
        "txt" | "log" => "text/plain",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "zip" => "application/zip",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // GPUI has a `test` of its own.
    use std::prelude::v1::test;

    /// Two pixels, red and half see-through blue, as an app puts them on the clipboard with a header of
    /// version 5, behind the file header that GPUI adds.
    fn pasted_v5() -> Vec<u8> {
        let mut info = vec![0; 124];
        let mut put = |at: usize, value: u32| info[at..at + 4].copy_from_slice(&value.to_le_bytes());
        put(0, 124);
        put(4, 2);
        put(8, 1);
        put(12, 1 | 32 << 16);
        put(16, 3);
        put(20, 8);
        for (at, mask) in [(40, 0x00ff_0000), (44, 0x0000_ff00), (48, 0x0000_00ff), (52, 0xff00_0000)] {
            put(at, mask);
        }
        let mut file = b"BM".to_vec();
        file.extend((14 + 124 + 8u32).to_le_bytes());
        file.extend([0; 4]);
        file.extend((14 + 124 + 12u32).to_le_bytes());
        file.extend(info);
        file.extend([0, 0, 255, 255, 255, 0, 0, 128]);
        file
    }

    fn svg() -> SvgRenderer {
        SvgRenderer::new(Arc::new(()))
    }

    fn file(name: &str, mime: &'static str, bytes: &[u8]) -> LocalFile {
        LocalFile { name: name.into(), mime, bytes: Arc::new(bytes.to_vec()) }
    }

    #[test]
    fn a_pasted_bitmap_with_a_long_header_keeps_its_pixels() {
        let png = as_png(file("pasted-image.bmp", "image/bmp", &mend_bmp(pasted_v5())), &svg());
        assert_eq!((png.name.as_str(), png.mime), ("pasted-image.png", "image/png"));
        let pixels = image::load_from_memory(&png.bytes).unwrap().into_rgba8().into_raw();
        assert_eq!(pixels, [255, 0, 0, 255, 0, 0, 255, 128]);
        // A file header that is right stays.
        let mended = mend_bmp(pasted_v5());
        assert_eq!(mend_bmp(mended.clone()), mended);
        assert_eq!(mend_bmp(b"BM".to_vec()), b"BM");
    }

    #[test]
    fn a_picture_the_server_does_not_take_becomes_png_or_a_plain_file() {
        let drawing = br#"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="2"><rect width="4" height="2" fill="red"/></svg>"#;
        let png = as_png(file("a.svg", "image/svg+xml", drawing), &svg());
        assert_eq!((png.name.as_str(), png.is_image()), ("a.png", true));
        assert_eq!(image::load_from_memory(&png.bytes).unwrap().into_rgba8().get_pixel(0, 0).0, [255, 0, 0, 255]);

        let mut tiff = std::io::Cursor::new(Vec::new());
        image::RgbImage::new(3, 2).write_to(&mut tiff, image::ImageFormat::Tiff).unwrap();
        assert!(as_png(file("scan.tif", mime_of("scan.tif"), &tiff.into_inner()), &svg()).is_image());

        for mime in ["image/bmp", "image/tiff", "image/svg+xml"] {
            let broken = as_png(file("broken.bin", mime, b"no picture"), &svg());
            assert_eq!((broken.name.as_str(), broken.is_image()), ("broken.bin", false));
        }
        assert!(as_png(file("a.jpg", "image/jpeg", b"as it is"), &svg()).is_image());
    }

    #[test]
    fn a_drawing_that_names_a_file_is_not_drawn() {
        let is_drawn = |start: &str, body: &str| {
            let names = r#"xmlns="http://www.w3.org/2000/svg" xmlns:x="http://www.w3.org/1999/xlink""#;
            let drawing = format!(r#"{start}<svg {names} width="4" height="2">{body}</svg>"#);
            as_png(file("a.svg", "image/svg+xml", drawing.as_bytes()), &svg()).is_image()
        };
        assert!(!is_drawn("", r#"<image href="\\\\server\\share\\a.png"/>"#));
        assert!(!is_drawn("", r#"<image x:href = '/home/a.png'/>"#));
        assert!(!is_drawn(r##"<!DOCTYPE svg [<!ENTITY i "<image hr&#101;f='/home/a.png'/>">]>"##, "&i;"));
        assert!(is_drawn("", r##"<rect id="r" width="4" height="2"/><use x:href="#r"/><image href="data:,"/>"##));
    }

    #[test]
    fn a_picture_with_its_own_file_is_attached_once() {
        let here = Path::new(env!("CARGO_MANIFEST_DIR"));
        let pixels = || ClipboardEntry::Image(Image::from_bytes(ImageFormat::Bmp, vec![1]));
        let paths = |paths: &[PathBuf]| ClipboardEntry::ExternalPaths(ExternalPaths(paths.to_vec().into()));
        let kinds = |entries: &[ClipboardEntry]| -> Vec<&str> {
            let kind = |entry: &&ClipboardEntry| match entry {
                ClipboardEntry::Image(_) => "pixels",
                ClipboardEntry::ExternalPaths(_) => "file",
                ClipboardEntry::String(_) => "text",
            };
            attachable(entries).iter().map(kind).collect()
        };
        let picture = std::env::temp_dir().join(format!("hln-{}.png", uuid::Uuid::new_v4()));
        std::fs::write(&picture, b"png").unwrap();
        assert_eq!(kinds(&[pixels(), paths(std::slice::from_ref(&picture))]), ["file"]);
        std::fs::remove_file(&picture).unwrap();
        assert_eq!(kinds(&[pixels(), paths(&[picture])]), ["pixels"], "the file is gone already");
        // A document and a picture are two things.
        assert_eq!(kinds(&[pixels(), paths(&[here.join("Cargo.toml")])]), ["pixels", "file"]);
        assert_eq!(kinds(&[paths(&[here.join("gone.txt")])]), ["file"], "so that the user is told");
    }

    #[test]
    fn commands_match_by_the_typed_word() {
        let command = |name: &str| Command { name: name.into(), description: String::new() };
        let commands = ["/model", "/remodel", "/한글", "", "모델"].map(command);
        let names = |typed: &str| matching(&commands, typed).into_iter().map(|c| c.name).collect::<Vec<_>>();
        assert_eq!(names("/mod"), ["/model", "/remodel"]);
        assert_eq!(names("/한"), ["/한글"]);
        assert_eq!(names("/모"), ["모델"]);
        assert!(names("/한글").is_empty(), "typed in full");
        assert_eq!(names("/").len(), 5);
    }
}
