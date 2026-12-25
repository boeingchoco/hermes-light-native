//! Small building blocks shared by all views.

use crate::i18n::{Spoken, t, ta};
use crate::theme::Tokens;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use gpui_kit::component::input::InputState;
use gpui_kit::component::text::{TextView, TextViewState};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, Sizable as _, Size};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::time::Duration;
use url::Url;

gpui_kit::assets::icon_assets!(pub ExtraIcons, [
    MessageSquare, MessageSquarePlus, SquarePen, Search, Archive, Pin, PinOff, GitBranch, Pencil, Trash, Paperclip,
    FileText, Image, Terminal, Globe, Wrench, Lightbulb, ListTodo, Bot, ShieldAlert, KeyRound, Send, CircleStop,
    WifiOff, LogOut, Server, Zap, Keyboard, MessageCircleQuestionMark, CalendarClock, MessagesSquare, Gauge, Mail,
    X, ArrowUp, Square, Plus, RefreshCw, PanelLeft, Settings2, Ellipsis, Minimize2, ChevronDown, ChevronRight, Check,
    CircleAlert, CircleCheck, CircleX, Circle, LoaderCircle, Copy, Puzzle, ArrowLeft, AppWindow, ExternalLink, ShieldCheck,
    MessageSquareWarning, OctagonAlert
]);

/// Component icons first, then the ones above.
pub struct AppAssets;

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> Result<Option<std::borrow::Cow<'static, [u8]>>> {
        if let Some(bytes) = ExtraIcons.load(path)? {
            return Ok(Some(bytes));
        }
        match crate::plugin_screens::PluginIcons.load(path)? {
            Some(bytes) => Ok(Some(bytes)),
            None => gpui_kit::assets::Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut all = gpui_kit::assets::Assets.list(path)?;
        all.extend(ExtraIcons.list(path)?);
        all.extend(crate::plugin_screens::PluginIcons.list(path)?);
        Ok(all)
    }
}

pub fn icon(name: gpui_kit::assets::IconName, size: f32) -> Icon {
    Icon::new(name).with_size(Size::Size(px(size)))
}

/// The step all visible spinners show. It only runs while one of them is on the screen.
struct SpinClock {
    step: u8,
    _tick: Task<()>,
}

struct SharedClock(WeakEntity<SpinClock>);

impl Global for SharedClock {}

struct Spin {
    clock: Entity<SpinClock>,
    _seen: Subscription,
}

impl Spin {
    fn new(cx: &mut Context<Self>) -> Self {
        let clock = cx.try_global::<SharedClock>().and_then(|shared| shared.0.upgrade()).unwrap_or_else(|| {
            let clock = cx.new(|cx| SpinClock {
                step: 0,
                _tick: cx.spawn(async |this, cx| {
                    loop {
                        cx.background_executor().timer(Duration::from_millis(100)).await;
                        let next = this.update(cx, |this: &mut SpinClock, cx| {
                            this.step = (this.step + 1) % 8;
                            cx.notify();
                        });
                        if next.is_err() {
                            break;
                        }
                    }
                }),
            });
            cx.set_global(SharedClock(clock.downgrade()));
            clock
        });
        let seen = cx.observe(&clock, |_, _, cx| cx.notify());
        Self { clock, _seen: seen }
    }
}

/// Moves in eight steps, ten a second. A smooth one redraws the whole window at the refresh rate of
/// the screen, which costs more than everything else the app does while a chat runs.
#[derive(IntoElement)]
pub struct Spinner {
    size: f32,
    color: Option<Hsla>,
}

impl Spinner {
    pub fn new(size: f32) -> Self {
        Self { size, color: None }
    }

    pub fn color(mut self, color: Hsla) -> Self {
        self.color = Some(color);
        self
    }
}

impl RenderOnce for Spinner {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let turn = if cx.reduce_motion() {
            0.
        } else {
            let spin = window.use_keyed_state("spin", cx, |_, cx| Spin::new(cx));
            f32::from(spin.read(cx).clock.read(cx).step) / 8.
        };
        icon(IconName::Loader, self.size)
            .when_some(self.color, |d, color| d.text_color(color))
            .transform(Transformation::rotate(percentage(turn)))
    }
}

/// Keeps the hint of a field in the language of the app.
pub fn follow_language<V: 'static>(
    field: &Entity<InputState>,
    hint: &'static str,
    window: &Window,
    cx: &mut Context<V>,
) -> Subscription {
    let field = field.clone();
    cx.observe_global_in::<Spoken>(window, move |_, window, cx| {
        field.update(cx, |field, cx| field.set_placeholder(t(hint), window, cx));
    })
}

/// Square icon button without a frame.
pub fn icon_button(id: impl Into<ElementId>, name: gpui_kit::assets::IconName, tip: &'static str, cx: &App) -> Button {
    let t = Tokens::get(cx);
    Button::new(id)
        .icon(icon(name, 16.))
        .tooltip(tip)
        .custom(
            ButtonCustomVariant::new(cx)
                .color(transparent_black())
                .foreground(t.text_soft2)
                .hover(t.fill_strong)
                .active(t.fill_strong),
        )
        .small()
}

/// Text button that only shows a fill on hover.
pub fn quiet_button(id: impl Into<ElementId>, cx: &App) -> Button {
    let t = Tokens::get(cx);
    Button::new(id)
        .custom(
            ButtonCustomVariant::new(cx)
                .color(transparent_black())
                .foreground(t.text_soft)
                .hover(t.fill_strong)
                .active(t.fill_strong),
        )
        .small()
}

/// A text button with a frame, for places where nothing else shows that it is one.
pub fn framed_button(id: impl Into<ElementId>, cx: &App) -> Button {
    quiet_button(id, cx).border_1().border_color(Tokens::get(cx).line_field)
}

pub fn dot(color: Hsla) -> Div {
    div().flex_none().size(px(6.)).rounded_full().bg(color)
}

/// Text of the agent or the server. Its links open through [`open_link`] and show their address under the pointer.
pub fn text_view(state: &Entity<TextViewState>) -> TextView {
    TextView::new(state)
        .selectable(true)
        .on_link_click(|url, event, window, cx| {
            if event.standard_click() || event.is_middle_click() {
                open_link(url, window, cx);
            }
        })
        .link_tooltip(|url, window, cx| {
            Tooltip::new(SharedString::from(visible_link(url))).max_w(rems(34.)).build(window, cx)
        })
}

/// Opens a web page in the browser. For any other link it shows the address and offers to copy it.
pub fn open_link(url: &str, window: &mut Window, cx: &mut App) {
    match web_address(url) {
        Some(address) => cx.open_url(&address),
        None => show_link(url, window, cx),
    }
}

/// What a link says that does not open.
pub fn show_link(url: &str, window: &mut Window, cx: &mut App) {
    let address = url.to_owned();
    // Later: the clicked text takes the focus once the click is over, and the dialog needs it for its keys.
    window.defer(cx, move |window, cx| {
        let body = ta("link.body", visible_link(&address));
        crate::dialogs::confirm(t("link.title"), body, t("link.copy"), false, window, cx, move |_, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(address.clone()))
        });
    });
}

/// The address a browser would go to, or `None` for what this app does not open. Text from a web page can end up in an
/// answer, and Windows starts a program for a link to one, or signs in to the server that a file link names. A user
/// name in front of the host only serves to make another server look like a known one.
fn web_address(link: &str) -> Option<String> {
    let url = Url::parse(link).ok()?;
    let web = matches!(url.scheme(), "http" | "https") && url.username().is_empty() && url.password().is_none();
    web.then(|| url.into())
}

/// Text from elsewhere, such as a name in a catalogue, for one line on the screen. What has no shape, or turns the
/// direction of the text, is spelled out, so that nobody can make a text look like another one. A gap is one space.
///
/// Only for showing: what goes back to a server has to stay as it came.
pub fn visible_line(text: &str) -> String {
    const LONGEST: usize = 300;
    // This runs for every frame, whatever the length of the text.
    let end = text.char_indices().nth(LONGEST * 8).map_or(text.len(), |(at, _)| at);
    let line: Vec<&str> = text[..end].split_whitespace().collect();
    let mut line = spell_out(&line.join(" "), LONGEST, true);
    if end < text.len() && !line.ends_with('…') {
        line.push('…');
    }
    line
}

/// [`visible_line`] for text that can have several lines.
pub fn visible_text(text: &str) -> String {
    const LONGEST: usize = 8000;
    let text = text.trim();
    // As in `visible_line`: one line can hold megabytes.
    let text = text.char_indices().nth(LONGEST * 8).map_or(text, |(end, _)| &text[..end]);
    let mut left = LONGEST;
    let mut lines = Vec::new();
    for line in text.lines() {
        if left == 0 {
            lines.push("…".to_owned());
            break;
        }
        let line = spell_out(&line.replace('\t', " "), left, true);
        left = left.saturating_sub(line.chars().count().max(1));
        lines.push(line);
    }
    lines.join("\n")
}

/// [`visible_line`] for a place that reads Markdown. Nothing in it becomes a link or a format.
pub fn visible_in_markdown(text: &str) -> String {
    let mut out = String::new();
    for c in visible_line(text).chars() {
        if c.is_ascii_punctuation() {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// The address letter by letter, without the exceptions that a language needs.
fn visible_link(link: &str) -> String {
    spell_out(link, 600, false)
}

/// Cuts at `longest` characters. `words` keeps what emoji and some scripts are joined with.
fn spell_out(text: &str, longest: usize, words: bool) -> String {
    let mut out = String::new();
    let mut before = None;
    let mut chars = text.chars().peekable();
    for _ in 0..longest {
        let Some(c) = chars.next() else { return out };
        if is_hidden(c) && !(words && belongs_between(before, c, chars.peek().copied())) {
            out.extend(c.escape_unicode());
        } else if c.is_control() {
            out.extend(c.escape_default());
        } else {
            out.push(c);
        }
        before = Some(c);
    }
    if chars.peek().is_some() {
        out.push('…');
    }
    out
}

/// Characters that nobody sees, and those that change the order of the ones around them.
fn is_hidden(c: char) -> bool {
    matches!(c,
        '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}' | '\u{180b}'..='\u{180f}'
        | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{2800}' | '\u{3164}'
        | '\u{fe00}'..='\u{fe0f}' | '\u{feff}' | '\u{ffa0}' | '\u{fff9}'..='\u{fffb}' | '\u{1d173}'..='\u{1d17a}'
        | '\u{e0000}'..='\u{e0fff}')
}

/// Whether a hidden character is a part of the text around it: the joiner in an emoji or in Persian and Indic words, or
/// the mark that chooses the form of an emoji or a Chinese character.
fn belongs_between(before: Option<char>, c: char, after: Option<char>) -> bool {
    let emoji = |c: char| {
        matches!(c, '\u{a9}' | '\u{ae}' | '\u{203c}'..='\u{2049}' | '\u{2122}'..='\u{2bff}' | '\u{3030}'..='\u{303d}'
            | '\u{3297}' | '\u{3299}' | '\u{fe0f}' | '\u{1f000}'..='\u{1faff}')
            && c != '\u{2800}'
    };
    let joined = |c: char| {
        matches!(c, '\u{620}'..='\u{8ff}' | '\u{900}'..='\u{dff}' | '\u{1000}'..='\u{109f}' | '\u{1780}'..='\u{17b3}'
            | '\u{17b6}'..='\u{17ff}' | '\u{1820}'..='\u{18af}' | '\u{fb50}'..='\u{fdff}' | '\u{fe70}'..='\u{fefc}')
    };
    let ideograph =
        |c: char| matches!(c, '\u{3400}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{20000}'..='\u{3ffff}');
    let Some(before) = before else { return false };
    match c {
        '\u{200c}' => joined(before) && after.is_some_and(joined),
        '\u{200d}' => {
            emoji(before) && after.is_some_and(|c| emoji(c) && c != '\u{fe0f}')
                || joined(before) && after.is_none_or(joined)
        }
        '\u{fe0e}' | '\u{fe0f}' => {
            before != '\u{fe0f}' && emoji(before)
                || matches!(before, '0'..='9' | '#' | '*') && after == Some('\u{20e3}')
        }
        '\u{fe00}'..='\u{fe02}' | '\u{e0100}'..='\u{e01ef}' => ideograph(before),
        _ => false,
    }
}

/// One key of a shortcut hint.
pub fn key_hint(key: &'static str, t: &Tokens) -> Div {
    div()
        .px_1p5()
        .rounded(px(3.))
        .bg(t.fill)
        .font_family(crate::theme::FONT_MONO)
        .text_size(rems(0.7))
        .text_color(t.text_faint)
        .child(key)
}

/// A page or dialog title. Oswald has no Hangul, so Korean uses the interface font.
pub fn title(text: &'static str, size: f32) -> Div {
    div()
        .text_size(rems(size / 16.))
        .line_height(relative(1.2))
        .map(|d| {
            if text.is_ascii() {
                d.font_family(crate::theme::FONT_DISPLAY)
            } else {
                d.font_weight(FontWeight::SEMIBOLD).text_size(rems(size * 0.82 / 16.))
            }
        })
        .child(text)
}

/// Title of a dialog or a card.
pub fn heading(text: impl Into<SharedString>) -> Div {
    div().text_size(rems(1.05)).font_weight(FontWeight::SEMIBOLD).child(text.into())
}

pub fn now() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0., |d| d.as_secs_f64())
}

/// "8s", "3m 12s".
pub fn duration(seconds: f64) -> String {
    let s = seconds.round().max(0.) as u64;
    let korean = crate::i18n::korean();
    match (s, korean) {
        (0..60, true) => format!("{s}초"),
        (0..60, false) => format!("{s}s"),
        (_, true) => format!("{}분 {}초", s / 60, s % 60),
        (_, false) => format!("{}m {}s", s / 60, s % 60),
    }
}

/// 999, 1.2k, 64k, 1.5M
pub fn tokens(n: u64) -> String {
    let short = |v: f64, unit: &str| format!("{v:.1}{unit}").replace(".0", "");
    match n {
        0..1_000 => n.to_string(),
        1_000..1_000_000 => short(n as f64 / 1e3, "k"),
        _ => short(n as f64 / 1e6, "M"),
    }
}

/// The name shown for a model id (rules of the desktop app).
pub fn model_name(id: &str) -> String {
    let base = id.rsplit('/').next().unwrap_or(id);
    if let Some(rest) = base.strip_prefix("gpt-") {
        return format!("GPT-{rest}");
    }
    let base = base.strip_prefix("claude-").unwrap_or(base);
    let mut out = String::new();
    let mut previous = "";
    for part in base.split('-').filter(|p| !p.is_empty()) {
        let number = |s: &str| !s.is_empty() && s.len() <= 2 && s.bytes().all(|b| b.is_ascii_digit());
        if number(part) && number(previous) {
            out.push('.');
        } else if !out.is_empty() {
            out.push(' ');
        }
        match part {
            "deepseek" => out.push_str("DeepSeek"),
            "glm" => out.push_str("GLM"),
            "minimax" => out.push_str("MiniMax"),
            "openai" => out.push_str("OpenAI"),
            "ernie" => out.push_str("ERNIE"),
            "mimo" => out.push_str("MiMo"),
            _ => {
                let mut chars = part.chars();
                out.extend(chars.next().map(|c| c.to_ascii_uppercase()));
                out.push_str(chars.as_str());
            }
        }
        previous = part;
    }
    out
}

pub fn effort_name(effort: &str) -> &'static str {
    match effort {
        "none" => t("effort.none"),
        "minimal" => t("effort.minimal"),
        "low" => t("effort.low"),
        "high" => t("effort.high"),
        "xhigh" => t("effort.xhigh"),
        "max" => t("effort.max"),
        "ultra" => t("effort.ultra"),
        _ => t("effort.medium"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    #[test]
    fn names_and_numbers() {
        assert_eq!(model_name("claude-opus-5-6"), "Opus 5.6");
        assert_eq!(model_name("openai/gpt-5.5"), "GPT-5.5");
        assert_eq!(model_name("mock-model"), "Mock Model");
        assert_eq!(model_name("mock-model-2"), "Mock Model 2");
        assert_eq!(tokens(999), "999");
        assert_eq!(tokens(1200), "1.2k");
        assert_eq!(tokens(64000), "64k");
        assert_eq!(tokens(1_500_000), "1.5M");
    }

    #[test]
    fn only_web_pages_open() {
        let opens = |link: &str| web_address(link);
        assert_eq!(opens("https://example.com/a?b=1&c=2").as_deref(), Some("https://example.com/a?b=1&c=2"));
        assert_eq!(opens("HTTP://Example.com").as_deref(), Some("http://example.com/"));
        assert_eq!(opens(" \u{1}https://example.com/\n").as_deref(), Some("https://example.com/"));
        // Nothing may reach the command line of the browser unquoted.
        assert_eq!(opens("https://example.com/\" --x").as_deref(), Some("https://example.com/%22%20--x"));
        for link in [
            "",
            "file:///C:/Windows/System32/calc.exe",
            "FILE://server/share/x.exe",
            " file://server/share",
            "\tfi\nle://server/share",
            "\\\\server\\share\\x.exe",
            "//server/share",
            "C:\\Windows\\System32\\calc.exe",
            "ms-msdt:/id",
            "search-ms:query=x",
            "java\nscript:alert(1)",
            "data:text/html,x",
            "mailto:a@b.c",
            "docs/readme.md",
            "#part",
            "www.example.com",
            "https://",
            "https://www.google.com@evil.example/login",
            "https://user:pass@evil.example",
            "http:\\\\www.google.com@evil.example",
        ] {
            assert_eq!(opens(link), None, "{link:?}");
        }
    }

    #[test]
    fn an_address_hides_nothing() {
        assert_eq!(visible_link("https://www.google.com@evil.example/"), "https://www.google.com@evil.example/");
        assert_eq!(visible_link("https://a.b/\u{202e}gnp.exe"), "https://a.b/\\u{202e}gnp.exe");
        assert_eq!(visible_link(" \tfile:x"), " \\tfile:x");
        assert_eq!(visible_link("https://ko.wikipedia.org/wiki/한국"), "https://ko.wikipedia.org/wiki/한국");
        assert_eq!(visible_link(&"x".repeat(5000)).chars().count(), 601);
    }

    #[test]
    fn a_name_from_elsewhere_hides_nothing() {
        for (name, shown) in [
            ("safe\u{202e}gpj.exe", "safe\\u{202e}gpj.exe"),
            ("Git\u{200b}Hub", "Git\\u{200b}Hub"),
            ("pay\u{200d}pal", "pay\\u{200d}pal"),
            ("\u{200f}Name\u{2067}", "\\u{200f}Name\\u{2067}"),
            ("Name\u{fe0f}", "Name\\u{fe0f}"),
            ("1\u{fe0f}", "1\\u{fe0f}"),
            ("\u{3164}", "\\u{3164}"),
            ("a\u{e0041}\u{e007f}", "a\\u{e0041}\\u{e007f}"),
            ("bell\u{7}\u{1b}[31m", "bell\\u{7}\\u{1b}[31m"),
            (" two\r\nlines,\t\ta\u{2028}gap      and more ", "two lines, a gap and more"),
        ] {
            assert_eq!(visible_line(name), shown);
        }
        assert_eq!(visible_line(&"긴 이름 ".repeat(1000)).chars().count(), 301);
        assert_eq!(visible_line(&"x".repeat(5000)).chars().count(), 301);
        assert_eq!((visible_line(&" ".repeat(50)), visible_line(&" ".repeat(5000))), ("".into(), "…".into()));
    }

    #[test]
    fn languages_and_emoji_stay_as_they_are() {
        for text in [
            "한국어 플러그인, 日本語の「名前」、简体中文",
            "עברית و العربية",
            "می\u{200c}خواهم",
            "क्\u{200d}ष",
            "👩\u{200d}💻 🏳\u{fe0f}\u{200d}🌈 👩🏽\u{200d}🚀 ❤\u{fe0f}\u{200d}🔥 👨\u{200d}👩\u{200d}👧",
            "1\u{fe0f}\u{20e3} ©\u{fe0f} 🇰🇷",
            "葛\u{e0100}城",
            "naïve cafe\u{301} — “quoted”",
        ] {
            assert_eq!(visible_line(text), text);
            assert_eq!(visible_text(text), text);
        }
    }

    #[test]
    fn a_longer_text_keeps_its_lines() {
        assert_eq!(visible_text("\none\r\n\ttwo\n\nthree\u{202e}\n"), "one\n two\n\nthree\\u{202e}");
        let long = visible_text(&"line\n".repeat(100_000));
        assert!(long.ends_with("\n…") && long.len() < 20_000);
        assert!(visible_text(&"\n x".repeat(100_000)).len() < 40_000);
    }

    #[test]
    fn a_name_is_no_markdown() {
        assert_eq!(visible_in_markdown("[Help](https://a.b)"), "\\[Help\\]\\(https\\:\\/\\/a\\.b\\)");
        assert_eq!(visible_in_markdown("`x`\n# 봄 *1*"), "\\`x\\` \\# 봄 \\*1\\*");
    }
}
