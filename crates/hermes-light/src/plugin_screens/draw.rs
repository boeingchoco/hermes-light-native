//! Draws the elements of a plugin with those of the window. A look decides over the layout, the tag only over
//! what a browser would do by itself. Every action goes back as an event about a number.
use super::{
    icons, media, shapes,
    style::{Columns, Room, Scene, Style, Tone, Track, color, num},
    text::{Run, Voice, is_inline, is_text, widest_word, width, words},
    *,
};
use crate::{
    theme::FONT_MONO,
    ui::{self, Spinner, icon},
};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonCustomVariant};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::text::TextViewState;
use gpui_kit::component::{Disableable as _, Icon, Size as Scale, checkbox::Checkbox, radio::Radio, tooltip::Tooltip};
use hermes_plugin_host::Size;
use serde_json::Value;

pub(super) fn prop<'a>(n: &'a Node, key: &str) -> &'a str {
    n.props.get(key).and_then(Value::as_str).unwrap_or_default()
}
/// The title of a surface for a place that belongs to the window.
pub(super) fn title(n: &Node) -> String {
    ui::visible_line(prop(n, "title"))
}
pub(super) fn flag(n: &Node, key: &str) -> bool {
    n.props.get(key).is_some_and(|v| v == true)
}
fn number(n: &Node, key: &str) -> Option<f32> {
    let value = n.props.get(key)?;
    let value = value.as_f64().map(|v| v as f32).or_else(|| num(value.as_str()?))?;
    value.is_finite().then_some(value)
}

/// How the children of an element are laid out.
#[derive(Clone, Copy, PartialEq)]
enum Flow {
    Block,
    Row,
    Column,
    Grid,
}

/// What an element inherits, as far as the layout does not hand it on by itself.
#[derive(Clone, Copy)]
pub(super) struct Around {
    scene: Scene,
    parent: Flow,
    voice: Voice,
    ink: Hsla,
    /// Size of the letters in rem.
    size: f32,
    align: Option<TextAlign>,
    /// The element that the popups in it hang on.
    pub anchor: Option<u32>,
    /// The next element around it that scrolls.
    scroller: Option<u32>,
    /// Stands in the narrow strip at an edge of the window.
    pub strip: bool,
    /// Popups open upwards, because the strip is at the lower edge.
    pub up: bool,
}

pub(super) fn scene(window: &Window, cx: &App) -> Scene {
    let size = window.viewport_size();
    let room = Room { width: size.width.into(), height: size.height.into(), rem: window.rem_size().into() };
    Scene { room, tk: Tokens::get(cx) }
}

impl Around {
    pub fn new(window: &Window, cx: &App) -> Self {
        let scene = scene(window, cx);
        let voice = Voice::default();
        Self {
            scene,
            parent: Flow::Block,
            voice,
            ink: scene.tk.text,
            size: 0.8125,
            align: None,
            anchor: None,
            scroller: None,
            strip: false,
            up: false,
        }
    }
    fn within(mut self, n: &Node, style: &Style, flow: Flow) -> Self {
        let pre = style.pre.unwrap_or(self.voice.pre || n.tag == "pre");
        self.voice = Voice { case: style.case.or(self.voice.case), pre };
        self.ink = style.ink.unwrap_or(self.ink);
        self.align = style.base.text.text_align.or(self.align);
        if let Some(AbsoluteLength::Rems(size)) = style.base.text.font_size {
            self.size = size.0;
        }
        self.parent = flow;
        if n.tag == "anchor" {
            self.anchor = Some(n.id);
        }
        if style.scroll != [false; 2] {
            self.scroller = Some(n.id);
        }
        self
    }
}

/// One child of the layout: an element, a text, or a line of both.
enum Part<'a> {
    One(&'a Node),
    Text(Vec<&'a Node>),
    Line(Vec<&'a Node>),
}

fn flow(n: &Node, style: &Style) -> Flow {
    match style.base.display {
        Some(Display::Flex)
            if matches!(style.base.flex_direction, Some(FlexDirection::Column | FlexDirection::ColumnReverse)) =>
        {
            Flow::Column
        }
        Some(Display::Flex) => Flow::Row,
        Some(Display::Grid) => Flow::Grid,
        Some(_) => Flow::Block,
        None if n.tag == "tr" || n.tag == "summary" => Flow::Row,
        None => Flow::Block,
    }
}

impl Screens {
    /// An element with all that is in it, on its own.
    pub(super) fn draw(&mut self, i: usize, n: &Node, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let around = Around::new(window, cx);
        self.element(i, n, around, window, cx)
    }

    /// The inside of a surface or a popup.
    pub(super) fn contents(
        &mut self,
        i: usize,
        n: &Node,
        style: &Style,
        around: Around,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.container(i, n, style, around, window, cx)
    }

    fn parts<'a>(&mut self, i: usize, n: &'a Node, flow: Flow, scene: &Scene) -> Vec<Part<'a>> {
        let kept = &mut self.rows[i].kept;
        let mut parts: Vec<Part> = Vec::new();
        let mut line: Vec<&Node> = Vec::new();
        let blank = |n: &&Node| n.tag == "#" && prop(n, "text").trim().is_empty();
        let end = |line: &mut Vec<&'a Node>, parts: &mut Vec<Part<'a>>, kept: &mut kept::Kept| {
            let run = std::mem::take(line);
            if run.iter().all(blank) {
                return;
            }
            let plain = run.iter().all(|n| is_text(n, &mut |n| kept.style(n, scene)));
            parts.push(if plain { Part::Text(run) } else { Part::Line(run) });
        };
        for child in &n.children {
            // Only text joins the text next to it in a row, a grid or a column.
            let joins =
                if flow == Flow::Block { is_inline(child, &kept.style(child, scene)) } else { child.tag == "#" };
            if joins {
                line.push(child);
            } else {
                end(&mut line, &mut parts, kept);
                parts.push(Part::One(child));
            }
        }
        end(&mut line, &mut parts, kept);
        parts
    }

    /// The children of an element, one by one, for a container that lays them out itself.
    fn children(
        &mut self,
        i: usize,
        n: &Node,
        style: &Style,
        around: Around,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let flow = flow(n, style);
        let around = around.within(n, style, flow);
        let [across, down] = style.between.map(|l| l.map(|l| l.definite(around.scene.room)));
        let parts = self.parts(i, n, flow, &around.scene);
        let mut out = Vec::with_capacity(parts.len());
        for part in parts {
            let first = out.is_empty();
            let view = match part {
                Part::One(child) => self.element(i, child, around, window, cx),
                Part::Text(nodes) => self.text(i, &nodes, around, cx),
                Part::Line(nodes) => self.line(i, &nodes, around, window, cx),
            };
            // The space of `space-y-2` is a margin of all children but the first.
            let gap = if flow == Flow::Row { across.map(|gap| div().ml(gap)) } else { down.map(|gap| div().mt(gap)) };
            out.push(match gap.filter(|_| !first) {
                Some(d) => d.min_w_0().child(view).into_any_element(),
                None => view,
            });
        }
        out
    }

    fn text(&mut self, i: usize, nodes: &[&Node], around: Around, cx: &mut Context<Self>) -> AnyElement {
        let kept = &mut self.rows[i].kept;
        let run = Run::new(nodes, around.voice, &around.scene.tk, &mut |n| kept.style(n, &around.scene));
        let room = (widest_word(&run.text) * around.size).min(9.);
        let key = SharedString::from(format!("text-{i}-{}", nodes[0].id));
        let mono = run.code.into_iter().map(|range| (range, SharedString::from(FONT_MONO)));
        let text = StyledText::new(run.text).with_highlights(run.marks).with_font_family_overrides(mono);
        let view = if run.links.is_empty() {
            text.into_any_element()
        } else {
            let (ranges, ids): (Vec<_>, Vec<_>) = run.links.into_iter().unzip();
            let this = cx.entity().downgrade();
            InteractiveText::new(key, text)
                .on_click(ranges, move |at, _, cx| {
                    let _ = this.update(cx, |s, _| s.rows[i].send(Event::Click { id: ids[at], count: 1 }));
                })
                .into_any_element()
        };
        match around.parent {
            // A row must not squeeze a text below its longest word, and may squeeze it down to that.
            Flow::Row => div().min_w(rems(room)).child(view).into_any_element(),
            Flow::Column | Flow::Grid => div().min_w_0().max_w_full().child(view).into_any_element(),
            Flow::Block => view,
        }
    }

    /// Text next to buttons, icons and boxes, which wraps piece by piece.
    fn line(
        &mut self,
        i: usize,
        nodes: &[&Node],
        around: Around,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let spaced =
            nodes.iter().any(|n| n.tag == "#" && prop(n, "text").starts_with(' ') || prop(n, "text").ends_with(' '));
        let inner = Around { parent: Flow::Row, ..around };
        let mut line = div().flex().flex_wrap().items_center().min_w_0().max_w_full();
        line = match around.align {
            Some(TextAlign::Center) => line.justify_center(),
            Some(TextAlign::Right) => line.justify_end(),
            _ => line,
        };
        if spaced {
            line = line.gap_x_1()
        }
        let mut words: Vec<&Node> = Vec::new();
        for n in nodes {
            let plain = is_text(n, &mut |n| self.rows[i].kept.style(n, &around.scene));
            if plain {
                words.push(n);
                continue;
            }
            if !words.is_empty() {
                line = line.child(self.text(i, &std::mem::take(&mut words), inner, cx));
            }
            line = line.child(self.element(i, n, inner, window, cx));
        }
        if !words.is_empty() {
            line = line.child(self.text(i, &words, inner, cx));
        }
        line.into_any_element()
    }

    fn element(
        &mut self,
        i: usize,
        n: &Node,
        around: Around,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let style = self.rows[i].kept.style(n, &around.scene);
        let tk = around.scene.tk;
        if style.base.display == Some(Display::None) {
            return Empty.into_any_element();
        }
        let note = |text: String| div().text_size(rems(0.75)).text_color(tk.text_faint).child(text).into_any_element();
        match n.tag.as_str() {
            "#" => return self.text(i, &[n], around, cx),
            "br" => return Empty.into_any_element(),
            "Button" => return self.button(i, n, &style, around, window, cx),
            "input" if matches!(prop(n, "type"), "checkbox" | "radio") => return self.toggle(i, n, cx),
            "input" if prop(n, "type") == "hidden" => return Empty.into_any_element(),
            "input" if prop(n, "type") == "file" => return note(ta("screen.missing", "file")),
            "input" if prop(n, "type") == "password" => return note(ta("screen.missing", "password")),
            "input" if matches!(prop(n, "type"), "submit" | "button" | "reset") => {
                return self.button(i, n, &style, around, window, cx);
            }
            "input" | "SearchField" | "textarea" => {
                let field = self.field(i, n, window, cx);
                let mut frame = div().relative().w_full().child(field).children(self.watch(i, n, cx));
                // The field looks like one of this app. Its place and width are the plugin's affair.
                let (base, own) = (frame.style(), &style.base);
                (base.margin, base.flex_grow, base.flex_shrink) = (own.margin.clone(), own.flex_grow, own.flex_shrink);
                (base.max_size.width, base.min_size.width) = (own.max_size.width, own.min_size.width);
                (base.size.width, base.flex_basis) = (own.size.width.or(base.size.width), own.flex_basis);
                return frame.into_any_element();
            }
            "switch" => {
                let id = n.id;
                let label = prop(n, "label").to_owned();
                return Switch::new((SharedString::from(format!("switch-{i}")), id as usize))
                    .small()
                    .label(words(n))
                    .checked(flag(n, "selected"))
                    .disabled(flag(n, "disabled"))
                    .when(!label.is_empty(), |s| s.accessibility_label(label))
                    .on_change(cx.listener(move |s, _: &bool, _, _| s.rows[i].send(Event::Click { id, count: 1 })))
                    .into_any_element();
            }
            "select" => return self.select(i, n, &style, cx),
            "icon" => return drawing(n, &style, &around).unwrap_or_else(|| Empty.into_any_element()),
            "spinner" => {
                let size = number(n, "size").unwrap_or(16.).clamp(8., 48.);
                return Spinner::new(size).color(style.ink.unwrap_or(tk.text_soft2)).into_any_element();
            }
            "markdown" => return self.markdown(i, n, cx),
            "popover" => return self.popup(i, n, around, window, cx),
            "progress" | "meter" => {
                let share = number(n, "value").unwrap_or(0.) / number(n, "max").filter(|m| *m > 0.).unwrap_or(1.);
                let bar = div().h_full().w(relative(share.clamp(0., 1.))).rounded_full().bg(tk.accent);
                let mut frame = div().w(rems(10.)).max_w_full().h(px(6.)).rounded_full().bg(tk.fill_strong).child(bar);
                frame.style().refine(&style.base);
                return frame.overflow_hidden().into_any_element();
            }
            "svg" => return self.vector(i, n, &style, &around, cx),
            "img" => {
                let (stage, width, height) = self.raster(i, n, cx);
                let mut frame = div().flex_none().w(px(width)).h(px(height));
                frame.style().refine(&style.base);
                return match stage {
                    media::Stage::Ready(image) => frame.child(img(image).size_full()).into_any_element(),
                    media::Stage::Soon => frame.into_any_element(),
                    media::Stage::Large => note(t("screen.large").to_owned()),
                    media::Stage::Broken if !prop(n, "alt").is_empty() => note(prop(n, "alt").to_owned()),
                    media::Stage::Broken => note(ta("screen.missing", "img")),
                };
            }
            "audio" | "video" | "canvas" | "iframe" | "embed" | "object" => return note(ta("screen.missing", &n.tag)),
            "unavailable" => return note(ta("screen.missing", prop(n, "title"))),
            "cut" => return note(t("screen.large").to_owned()),
            "fault" => {
                let id = n.id;
                let retry = cx.listener(move |s, _: &ClickEvent, _, _| s.rows[i].send(Event::Click { id, count: 1 }));
                let why = ui::visible_text(prop(n, "title"));
                let label = ta("screen.fault", &self.rows[i].item.name);
                if around.strip {
                    // One word in the strip. The rest is under the pointer, and a click tries again.
                    return h_flex()
                        .id(SharedString::from(format!("again-{i}-{id}")))
                        .aria_label(label)
                        .gap_1()
                        .cursor_pointer()
                        .text_color(tk.bad)
                        .child(icon(IconName::CircleAlert, 12.))
                        .child(self.rows[i].item.name.clone())
                        .tooltip(move |window, cx| Tooltip::new(why.clone()).build(window, cx))
                        .on_click(retry)
                        .into_any_element();
                }
                return v_flex()
                    .gap_1()
                    .p_2()
                    .rounded_md()
                    .bg(tk.error_fill)
                    .text_size(rems(0.75))
                    .child(div().text_color(tk.bad).child(label))
                    .child(div().text_color(tk.text_soft2).child(why))
                    .child(
                        h_flex().child(
                            quiet_button(SharedString::from(format!("again-{i}-{id}")), cx)
                                .label(t("screen.again"))
                                .on_click(retry),
                        ),
                    )
                    .into_any_element();
            }
            _ => {}
        }
        self.container(i, n, &style, around, window, cx)
    }

    fn container(
        &mut self,
        i: usize,
        n: &Node,
        style: &Style,
        around: Around,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let tk = around.scene.tk;
        let tag = n.tag.as_str();
        let bare = n.look.is_none();
        let flow = flow(n, style);
        let mut d = div();
        match tag {
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" if bare => d = d.font_weight(FontWeight::SEMIBOLD),
            "b" | "strong" | "th" => d = d.font_weight(FontWeight::SEMIBOLD),
            "em" | "i" | "cite" => d = d.italic(),
            "small" => d = d.text_size(rems(around.size * 0.85)),
            "code" | "kbd" | "samp" | "pre" => d = d.font_family(FONT_MONO),
            "hr" => d = d.h(px(1.)).my_2().bg(tk.line),
            "blockquote" if bare => d = d.pl_3().border_l_2().border_color(tk.line),
            "summary" => d = d.items_center().gap_1(),
            // What stands in a button is in its middle, in both directions.
            "button" if flow == Flow::Block => d = d.flex().flex_col().justify_center().text_center(),
            _ => {}
        }
        if tag == "button" && bare {
            d = d.px_2().py_1().rounded_md().bg(tk.fill).hover(move |s| s.bg(tk.fill_strong));
        }
        if let Some(mono) = style.mono {
            d = d.font_family(if mono {
                FONT_MONO.into()
            } else {
                gpui_kit::component::ActiveTheme::theme(&**cx).font_family.clone()
            });
        }
        match flow {
            Flow::Block => {}
            Flow::Row => d = d.flex().flex_row(),
            Flow::Column => d = d.flex().flex_col(),
            Flow::Grid => {}
        }
        if style.base.border_widths != Default::default() {
            d = d.border_color(tk.line);
        }
        let own = &style.base;
        // A text is as narrow as the row it is in allows, unless the plugin says otherwise.
        if around.parent != Flow::Block && own.min_size.width.is_none() && own.flex_shrink != Some(0.) {
            d = d.min_w_0();
        }
        if around.parent == Flow::Column && own.max_size.width.is_none() {
            d = d.max_w_full();
        }
        if own.position.is_none() {
            d = d.relative();
        }
        let inline = is_inline(n, style) && around.parent == Flow::Block;
        if inline {
            d = d.max_w_full();
        }
        let mut refined = own.clone();
        if tag == "anchor"
            && let Some(child) = n.children.iter().find(|child| child.tag != "popover")
        {
            // It has no box in a browser, so the element in it decides over the place in the row.
            let base = &self.rows[i].kept.style(child, &around.scene).base;
            (refined.flex_grow, refined.flex_shrink, refined.flex_basis) =
                (base.flex_grow, base.flex_shrink, base.flex_basis);
            refined.align_self = base.align_self;
            refined.size.width = base.size.width.filter(|w| matches!(w, Length::Definite(DefiniteLength::Fraction(_))));
        }
        // A grid is drawn by hand below. A button keeps its middle unless it has a layout of its own.
        if flow == Flow::Grid || tag == "button" && flow == Flow::Block {
            refined.display = None;
        }
        if let Some(span) = style.span.filter(|_| around.parent == Flow::Grid) {
            d = if span == 0 { d.col_span_full() } else { d.col_span(span) };
        }
        let inner = around.within(n, style, flow);
        if let Some(room) = least_width(&words(n), own, inner.size, around.scene.room.rem) {
            d = d.min_w(rems(room));
        }
        d = match (tag, flow) {
            ("table", _) => d.children(self.table(i, n, inner, window, cx)),
            (_, Flow::Grid) => self.grid(i, n, d, style, around, window, cx),
            _ => {
                let around = Around { align: d.style().text.text_align.or(around.align), ..around };
                d.children(self.children(i, n, style, around, window, cx))
            }
        };
        d.style().refine(&refined);
        if tag == "summary" {
            d = d.child(icon(IconName::ChevronDown, 12.).text_color(tk.text_faint));
        }
        let d = d.children(self.reveal(i, n, around.scroller));
        self.wire(i, n, style, d, window, cx)
    }

    /// Scrolls the part of the page around an element until it can be seen, once for each time the plugin asks.
    fn reveal(&mut self, i: usize, n: &Node, scroller: Option<u32>) -> Option<AnyElement> {
        let wish = n.props.get("reveal")?.as_u64()?;
        let kept = &mut self.rows[i].kept;
        let handle = kept.scrolls.get(&scroller?)?.handle.clone();
        if kept.revealed.insert(n.id, wish) == Some(wish) {
            return None;
        }
        let show = move |bounds: Bounds<Pixels>, window: &mut Window, _: &mut App| {
            let (view, mut at) = (handle.bounds(), handle.offset());
            let (above, below) = (view.top() - bounds.top(), bounds.bottom() - view.bottom());
            if above > px(0.) {
                at.y += above
            } else if below > px(0.) {
                at.y -= below
            } else {
                return;
            }
            handle.set_offset(at);
            window.on_next_frame(|window, _| window.refresh());
        };
        Some(canvas(show, |_, _, _, _| {}).absolute().inset_0().into_any_element())
    }

    /// Tells the plugin the box of an element it asks for, and remembers where popups hang.
    fn watch(&self, i: usize, n: &Node, cx: &Context<Self>) -> Option<AnyElement> {
        let (id, anchor, size_only) = (n.id, n.tag == "anchor", prop(n, "measure") == "size");
        if !(anchor || size_only || flag(n, "measure")) {
            return None;
        }
        let this = cx.entity().downgrade();
        let tell = move |bounds, _: &mut Window, cx: &mut App| {
            let _ = this.update(cx, |s, _| s.measured(i, id, anchor, size_only, bounds));
        };
        Some(canvas(tell, |_, _, _, _| {}).absolute().inset_0().into_any_element())
    }

    /// Adds what the element does: click, hover, tooltip, scrolling and measuring.
    fn wire(
        &mut self,
        i: usize,
        n: &Node,
        style: &Style,
        mut d: Div,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = n.id;
        let tk = Tokens::get(cx);
        d = d.children(self.watch(i, n, cx));
        let off = flag(n, "disabled");
        if off {
            d = d.opacity(0.5);
        }
        if let Some(hover) = style.hover.clone().filter(|_| !off) {
            d = d.hover(move |mut base| {
                base.refine(&hover);
                base
            });
        }
        let [sideways, down] = style.scroll;
        let click = flag(n, "click") && !off;
        let tip = prop(n, "title").to_owned();
        let label = prop(n, "label").to_owned();
        if !(click || sideways || down || !tip.is_empty() || !label.is_empty() || flag(n, "hover") || flag(n, "menu")) {
            return d.into_any_element();
        }
        let mut d = d.id(SharedString::from(format!("screen-{i}-{id}")));
        if sideways {
            d = d.overflow_x_scroll();
        }
        if down {
            d = d.overflow_y_scroll();
        }
        if sideways || down {
            let scroll = self.rows[i].kept.scrolls.entry(id).or_default();
            if let Some(wish) = n.props.get("scroll") {
                scroll.follow(wish);
            }
            let handle = scroll.handle.clone();
            // As in a browser: what is around it scrolls only when this one is at its end.
            d = d.track_scroll(&scroll.handle).on_scroll(move |e, window, cx| {
                let by = e.delta.pixel_delta(window.line_height());
                let (at, end) = (handle.offset(), handle.max_offset());
                let moves =
                    |by: Pixels, at: Pixels, end: Pixels| by > px(0.) && at < px(0.) || by < px(0.) && at > -end;
                if moves(by.y, at.y, end.y) || moves(by.x, at.x, end.x) {
                    cx.stop_propagation()
                }
            });
        }
        if !label.is_empty() {
            d = d.aria_label(label);
        }
        if !tip.is_empty() && !matches!(n.tag.as_str(), "surface" | "popover") {
            d = d.tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx));
        }
        if flag(n, "pressed") {
            d = d.aria_selected(true);
        }
        if click {
            d = d.role(if n.tag == "a" { Role::Link } else { Role::Button }).cursor_pointer().on_click(cx.listener(
                move |s, e: &ClickEvent, _, cx| {
                    // The plugin's side hands the click on to the elements around this one.
                    cx.stop_propagation();
                    s.rows[i].kept.pointer = None;
                    s.rows[i].send(Event::Click { id, count: e.click_count() });
                },
            ));
            if matches!(n.tag.as_str(), "button" | "a" | "summary") {
                d = d.tab_index(0).focus_visible(move |s| s.border_color(tk.accent_text));
            }
        }
        if flag(n, "hover") {
            d = d.on_hover(cx.listener(move |s, on: &bool, _, _| s.rows[i].send(Event::Hover { id, value: *on })));
        }
        if flag(n, "menu") {
            d = d.on_mouse_down(
                MouseButton::Right,
                cx.listener(move |s, e: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    s.rows[i].kept.pointer = Some(e.position);
                    s.rows[i].send(Event::Menu { id });
                }),
            );
        }
        d.into_any_element()
    }

    /// The shapes of an `svg`, drawn for the size that the layout gives them.
    fn vector(&mut self, i: usize, n: &Node, style: &Style, around: &Around, cx: &mut Context<Self>) -> AnyElement {
        let id = n.id;
        let ink = style.ink.unwrap_or(around.ink);
        let (mut width, mut height) = (shapes::side(n, "width"), shapes::side(n, "height"));
        let wide = n.props.contains_key("width") || style.base.size.width.is_some();
        let high = n.props.contains_key("height") || style.base.size.height.is_some();
        let ratio = shapes::ratio(n);
        match (width, height, ratio) {
            (Some(w), None, Some(ratio)) if !high => height = shapes::fits(w / ratio),
            (None, Some(h), Some(ratio)) if !wide => width = shapes::fits(h * ratio),
            _ => {}
        }
        let mut frame = div().relative().flex_none().w_full();
        if let Some(width) = width {
            frame = frame.w(px(width));
        }
        match height {
            Some(height) => frame = frame.h(px(height)),
            None if !high => frame.style().aspect_ratio = Some(ratio.unwrap_or(2.)),
            None => {}
        }
        frame.style().refine(&style.base);
        if matches!(style.base.size.width, Some(Length::Definite(_)))
            && style.base.size.height.is_none()
            && height.is_none()
        {
            frame.style().aspect_ratio = Some(ratio.unwrap_or(2.));
        }
        let rem = around.scene.room.rem;
        let fixed = |l: Option<Length>| match l {
            Some(Length::Definite(DefiniteLength::Absolute(l))) => Some(f32::from(l.to_pixels(px(rem)))),
            _ => None,
        };
        // What the layout made of it the last time is better than any guess.
        let size = self.rows[i].kept.places.get(&id).copied().unwrap_or_else(|| {
            let guess = shapes::view(n).map_or((300., 150.), |[_, _, w, h]| (w, h));
            let base = frame.style().size.clone();
            (fixed(base.width).unwrap_or(guess.0), fixed(base.height).unwrap_or(guess.1))
        });
        let this = cx.entity().downgrade();
        let watch = canvas(
            move |bounds, _, cx| {
                let size = (f32::from(bounds.size.width).round(), f32::from(bounds.size.height).round());
                let _ = this.update(cx, |s, cx| {
                    if let Some(row) = s.rows.get_mut(i)
                        && row.kept.places.insert(id, size) != Some(size)
                    {
                        cx.notify()
                    }
                });
            },
            |_, _, _, _| {},
        );
        let label = prop(n, "label").to_owned();
        let frame = frame
            .children(self.watch(i, n, cx))
            .id(SharedString::from(format!("shapes-{i}-{id}")))
            .child(watch.absolute().inset_0())
            .when(!label.is_empty(), |d| d.role(Role::Image).aria_label(label));
        match self.shapes(i, n, &around.scene, ink, size, cx) {
            media::Stage::Ready(image) => {
                frame.child(img(image).size_full().object_fit(ObjectFit::Fill)).into_any_element()
            }
            media::Stage::Soon => frame.into_any_element(),
            media::Stage::Broken | media::Stage::Large => {
                div().text_xs().text_color(around.scene.tk.text_faint).child(t("screen.large")).into_any_element()
            }
        }
    }

    fn measured(&mut self, i: usize, id: u32, anchor: bool, size_only: bool, bounds: Bounds<Pixels>) {
        let Some(row) = self.rows.get_mut(i) else { return };
        if anchor {
            row.kept.anchors.insert(id, bounds);
            return;
        }
        let whole = |v: Pixels| f32::from(v).round();
        let size = Size {
            x: whole(bounds.origin.x),
            y: whole(bounds.origin.y),
            width: whole(bounds.size.width),
            height: whole(bounds.size.height),
        };
        let told = row.kept.sizes.get(&id).copied();
        let same = told.is_some_and(|old| size_only && (old.width, old.height) == (size.width, size.height));
        if same || told == Some(size) {
            return;
        }
        if row.offer(Event::Size { id, value: size }) {
            row.kept.sizes.insert(id, size);
        } else {
            // The box is measured again with the next frame of the window.
            row.behind = true;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn grid(
        &mut self,
        i: usize,
        n: &Node,
        d: Div,
        style: &Style,
        around: Around,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let cells = self.children(i, n, style, around, window, cx);
        match style.columns {
            Some(Columns::Equal(count)) => return d.grid().grid_cols(count).children(cells),
            Some(Columns::Fill(least)) => {
                // As many as fit. The last line stretches, which is the one difference to a grid.
                let least = least.definite(around.scene.room);
                let cell = |view| div().flex_grow(1.).flex_basis(least).min_w_0().max_w_full().child(view);
                return d.flex().flex_row().flex_wrap().children(cells.into_iter().map(cell));
            }
            None if style.tracks.is_empty() => return d.flex().flex_col().children(cells),
            None => {}
        }
        let tracks = &style.tracks;
        // A column of the size of its content has the same width in every line.
        let parts = self.parts(i, n, Flow::Grid, &around.scene);
        let mut widths = vec![0f32; tracks.len()];
        for (at, part) in parts.iter().enumerate() {
            let column = at % tracks.len();
            if tracks[column] == Track::Fit {
                let wide = match part {
                    Part::One(n) => self.wide(i, n, &around),
                    Part::Text(all) | Part::Line(all) => all.iter().map(|n| self.wide(i, n, &around)).sum(),
                };
                widths[column] = widths[column].max(wide);
            }
        }
        let gap = style.base.gap.clone();
        let mut lines = Vec::new();
        let mut cells = cells.into_iter().peekable();
        while cells.peek().is_some() {
            let line =
                tracks.iter().zip(&widths).zip(cells.by_ref().take(tracks.len())).map(|((track, wide), cell)| {
                    let d = div().flex().flex_col().min_w_0();
                    let d = match track {
                        Track::Share(share) => d.flex_grow(*share).flex_basis(relative(0.)).flex_shrink_1(),
                        Track::Fixed(len) => d.flex_none().w(len.definite(around.scene.room)),
                        Track::Fit => d.flex_none().w(rems(wide.min(24.))),
                    };
                    match style.base.align_items {
                        Some(AlignItems::Center) => d.justify_center(),
                        Some(AlignItems::End | AlignItems::FlexEnd) => d.justify_end(),
                        _ => d,
                    }
                    .child(cell)
                });
            let mut row = div().flex().flex_row().w_full().children(line.collect::<Vec<_>>());
            row.style().gap.width = gap.width;
            lines.push(row);
        }
        let mut d = d.flex().flex_col();
        d.style().align_items = None;
        d.children(lines)
    }

    /// About how wide an element would like to be, in rem.
    fn wide(&mut self, i: usize, n: &Node, around: &Around) -> f32 {
        if n.tag == "#" {
            return width(prop(n, "text").trim()) * around.size;
        }
        let style = self.rows[i].kept.style(n, &around.scene);
        let flow = flow(n, &style);
        let around = around.within(n, &style, flow);
        let rem = around.scene.room.rem;
        if let Some(width) = in_rem(style.base.size.width, rem) {
            return width;
        }
        let edge = |l: Option<DefiniteLength>| in_rem(l.map(Into::into), rem).unwrap_or(0.);
        let pad = edge(style.base.padding.left) + edge(style.base.padding.right);
        let own = match n.tag.as_str() {
            "icon" | "spinner" | "svg" | "img" => number(n, "size").unwrap_or(16.) / rem,
            "Button" => 1.5,
            "switch" => 2.25,
            "input" | "select" | "textarea" if !matches!(prop(n, "type"), "checkbox" | "radio") => 10.,
            "input" => 1.25,
            _ => 0.,
        };
        let inner: Vec<f32> = n.children.iter().map(|child| self.wide(i, child, &around)).collect();
        let along = matches!(flow, Flow::Row) || n.children.iter().all(|c| is_inline(c, &Style::default()));
        let gap = edge(style.base.gap.width) * inner.len().saturating_sub(1) as f32;
        let inner = if along { inner.iter().sum::<f32>() + gap } else { inner.iter().copied().fold(0., f32::max) };
        own + pad + inner + if n.tag == "Button" { 0. } else { 0.1 }
    }

    /// Rows of cells whose columns share the width by what is in them.
    fn table(
        &mut self,
        i: usize,
        n: &Node,
        around: Around,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        fn rows<'a>(n: &'a Node, head: bool, out: &mut Vec<(bool, &'a Node)>) {
            for child in &n.children {
                match child.tag.as_str() {
                    "tr" => out.push((head, child)),
                    "thead" | "tbody" | "tfoot" => rows(child, child.tag == "thead", out),
                    _ => {}
                }
            }
        }
        let span = |cell: &Node| number(cell, "colSpan").map_or(1, |n| (n as usize).clamp(1, 24));
        let mut all = Vec::new();
        rows(n, false, &mut all);
        let mut widths: Vec<f32> = Vec::new();
        for (_, row) in all.iter().take(200) {
            let mut at = 0;
            for cell in row.children.iter().take(24) {
                let end = at + span(cell);
                if widths.len() < end {
                    widths.resize(end, 2.);
                }
                if end == at + 1 {
                    widths[at] = widths[at].max(self.wide(i, cell, &around)).min(20.);
                }
                at = end;
            }
        }
        let mut views = Vec::new();
        for (head, row) in all {
            let style = self.rows[i].kept.style(row, &around.scene);
            let inner = around.within(row, &style, Flow::Row);
            let mut line = div().flex().flex_row().w_full().items_center();
            if head {
                line = line.text_color(around.scene.tk.text_soft2);
            }
            let mut at = 0;
            for cell in &row.children {
                let end = at + span(cell);
                let wide = widths.get(at..end).map_or(4., |all| all.iter().sum());
                at = end;
                let look = self.rows[i].kept.style(cell, &around.scene);
                let bare = look.base.padding == Default::default();
                let view = self.container(i, cell, &look, inner, window, cx);
                let slot = div().flex_grow(wide).flex_basis(rems(wide)).flex_shrink_1().min_w_0();
                line = line.child(slot.when(bare, |d| d.pr_3().py_1()).child(view));
            }
            line.style().refine(&StyleRefinement { display: None, ..style.base.clone() });
            views.push(self.wire(i, row, &style, line, window, cx));
        }
        views
    }

    fn button(
        &mut self,
        i: usize,
        n: &Node,
        style: &Style,
        around: Around,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = n.id;
        let tk = around.scene.tk;
        let pressed = flag(n, "pressed");
        let white = Hsla::from(rgb(0xffffff));
        // The fill at rest, the letters, the frame, and what lies under the pointer.
        let (fill, ink, framed, over) = match prop(n, "variant") {
            _ if pressed => (Some(tk.fill_strong), tk.text, false, tk.fill_strong),
            "" | "default" | "primary" => (Some(tk.accent), tk.accent_ink, false, tk.accent_hover),
            "destructive" => (Some(tk.bad_solid), white, false, tk.bad_solid),
            "destructiveOutline" => (None, tk.bad, true, tk.error_fill),
            "outline" => (None, tk.text_soft, true, tk.fill_strong),
            "secondary" | "chip" | "soft" => (Some(tk.fill), tk.text, false, tk.fill_strong),
            "link" => (None, tk.accent_text, false, transparent_black()),
            "text" | "textStrong" => (None, tk.text_soft, false, transparent_black()),
            _ => (None, tk.text_soft, false, tk.fill_strong),
        };
        let off = flag(n, "disabled");
        let (fill, ink) = if off { (fill.map(|_| tk.fill), tk.text_faint) } else { (fill, ink) };
        let size = prop(n, "size");
        let square = size.starts_with("icon");
        let letters = match size {
            "xs" | "inline" | "icon-xs" | "micro" => 0.6875,
            _ if around.strip => 0.75,
            "lg" => 0.875,
            _ => 0.8125,
        };
        let inner = Around { ink, parent: Flow::Row, size: letters, ..around };
        let look = ButtonCustomVariant::new(cx).color(transparent_black()).foreground(ink).hover(over).active(over);
        let mut content = self.children(i, n, &row_of(style), inner, window, cx);
        if content.is_empty() && !prop(n, "value").is_empty() {
            content.push(div().child(prop(n, "value").to_owned()).into_any_element());
        }
        let name = [prop(n, "label"), prop(n, "title")].into_iter().find(|s| !s.is_empty()).map(str::to_owned);
        let name = name.unwrap_or_else(|| words(n));
        let own_size = style.base.text.font_size.unwrap_or(rems(letters).into());
        let mut button = Button::new(SharedString::from(format!("screen-{i}-{id}")))
            .custom(look)
            .when_some(fill, |b, fill| b.bg(fill))
            .with_size(match size {
                "xs" | "inline" | "icon-xs" | "micro" => Scale::XSmall,
                "lg" => Scale::Medium,
                _ => Scale::Small,
            })
            .disabled(off)
            .when(!name.is_empty(), |b| b.accessibility_label(name))
            .when(!prop(n, "title").is_empty(), |b| b.tooltip(prop(n, "title").to_owned()))
            .when(framed, |b| b.border_1().border_color(tk.line_field))
            .when(square, |b| b.compact())
            // The button has letters of its own size, so this goes on what is in it.
            .child(h_flex().gap_1p5().min_w_0().justify_center().text_size(own_size).children(content))
            .on_click(cx.listener(move |s, e: &ClickEvent, _, cx| {
                cx.stop_propagation();
                s.rows[i].send(Event::Click { id, count: e.click_count() })
            }));
        // Place, size and text are the plugin's. The colours too, where it names some.
        let mut own = StyleRefinement { display: None, gap: Default::default(), ..style.base.clone() };
        let Some(watch) = self.watch(i, n, cx) else {
            button.style().refine(&own);
            return button.into_any_element();
        };
        // The box around it has the place of the button, so its bounds are those that the plugin asks for.
        let mut frame = div().relative().flex().flex_none();
        let place = StyleRefinement {
            position: own.position.take(),
            inset: std::mem::take(&mut own.inset),
            margin: std::mem::take(&mut own.margin),
            size: std::mem::take(&mut own.size),
            min_size: std::mem::take(&mut own.min_size),
            max_size: std::mem::take(&mut own.max_size),
            align_self: own.align_self.take(),
            flex_grow: own.flex_grow.take(),
            flex_shrink: own.flex_shrink.take(),
            flex_basis: own.flex_basis.take(),
            ..Default::default()
        };
        frame.style().refine(&place);
        button.style().refine(&own);
        let high = frame.style().size.height.is_some();
        frame.child(button.flex_grow(1.).min_w_0().when(high, |b| b.h_full())).child(watch).into_any_element()
    }

    fn toggle(&mut self, i: usize, n: &Node, cx: &mut Context<Self>) -> AnyElement {
        let id = n.id;
        let key = (SharedString::from(format!("check-{i}")), id as usize);
        let change = cx.listener(move |s, on: &bool, _, _| {
            let value = Value::Bool(*on);
            s.rows[i].send(Event::Pick { id, value })
        });
        let (on, off, label) = (flag(n, "selected"), flag(n, "disabled"), prop(n, "label").to_owned());
        if prop(n, "type") == "radio" {
            return Radio::new(key)
                .checked(on)
                .disabled(off)
                .accessibility_label(label)
                .on_change(change)
                .into_any_element();
        }
        Checkbox::new(key).checked(on).disabled(off).accessibility_label(label).on_change(change).into_any_element()
    }

    fn select(&mut self, i: usize, n: &Node, style: &Style, cx: &mut Context<Self>) -> AnyElement {
        let id = n.id;
        let now = prop(n, "value").to_owned();
        let text = |v: &Value, key: &str| v[key].as_str().unwrap_or_default().to_owned();
        let all = n.props.get("options").and_then(Value::as_array).into_iter().flatten();
        let options: Vec<_> = all.map(|o| (text(o, "value"), text(o, "label"), o["disabled"] == true)).collect();
        let label = options.iter().find(|(value, ..)| *value == now).map(|(_, label, _)| label.clone());
        let label = label.unwrap_or_else(|| prop(n, "placeholder").to_owned());
        let this = cx.entity().downgrade();
        let name = prop(n, "label").to_owned();
        let mut frame = div().relative().flex_none().max_w_full().children(self.watch(i, n, cx));
        frame.style().refine(&StyleRefinement { display: None, padding: Default::default(), ..style.base.clone() });
        let button = ui::framed_button(SharedString::from(format!("select-{i}-{id}")), cx)
            .label(if label.is_empty() { "…".into() } else { label })
            .when(!name.is_empty(), |b| b.accessibility_label(name))
            .dropdown_caret(true)
            .disabled(flag(n, "disabled") || self.held());
        if self.held() {
            // Without its list. One that is open goes away with this.
            return frame.child(button).into_any_element();
        }
        let button = button.dropdown_menu(move |menu, _, _| {
            options.iter().fold(menu.scrollable(true), |menu, (value, label, off)| {
                let (this, value) = (this.clone(), value.clone());
                let item = PopupMenuItem::new(label.clone()).checked(value == now).disabled(*off);
                menu.item(item.on_click(move |_, _, cx| {
                    let value = Value::String(value.clone());
                    let _ = this.update(cx, |s, _| s.rows[i].send(Event::Pick { id, value }));
                }))
            })
        });
        frame.child(button).into_any_element()
    }

    /// Markdown of a plugin. Pictures become links, because loading one would tell its server that somebody looks.
    fn markdown(&mut self, i: usize, n: &Node, cx: &mut Context<Self>) -> AnyElement {
        let text = without_pictures(prop(n, "text"));
        let texts = &mut self.rows[i].kept.texts;
        let (state, known) =
            texts.entry(n.id).or_insert_with(|| (cx.new(|cx| TextViewState::markdown(&text, cx)), text.clone()));
        if *known != text {
            state.update(cx, |state, cx| state.set_text(&text, cx));
            *known = text;
        }
        let this = cx.entity().downgrade();
        let text = ui::text_view(state).on_link_click(move |url, event, window, cx| {
            if event.standard_click() || event.is_middle_click() {
                let _ = this.update(cx, |s, cx| s.follow(i, url, window, cx));
            }
        });
        div().w_full().min_w_0().child(text).into_any_element()
    }
}

fn in_rem(length: Option<Length>, rem: f32) -> Option<f32> {
    match length {
        Some(Length::Definite(DefiniteLength::Absolute(l))) => Some(f32::from(l.to_pixels(px(rem))) / rem),
        _ => None,
    }
}

/// In rem: a mark at a corner keeps its longest word whole, however small the box is that it stands in. A browser lets
/// it stand out there. What has a width, or both sides, has that.
fn least_width(text: &str, style: &StyleRefinement, size: f32, rem: f32) -> Option<f32> {
    let set = |side: Option<Length>| matches!(side, Some(Length::Definite(_)));
    let free = style.size.width.is_none() && !(set(style.inset.left) && set(style.inset.right));
    if style.position != Some(Position::Absolute) || !free || style.min_size.width.is_some() {
        return None;
    }
    let edge = |l: Option<DefiniteLength>| in_rem(l.map(Into::into), rem).unwrap_or(0.);
    Some((widest_word(text) * size).min(9.) + edge(style.padding.left) + edge(style.padding.right))
}

fn row_of(style: &Style) -> Style {
    let mut row = Style { inline: None, ..style.clone() };
    row.base.display = Some(Display::Flex);
    row
}

fn without_pictures(text: &str) -> String {
    let text = text.replace("![", "[");
    let mut out = String::with_capacity(text.len());
    for (at, c) in text.char_indices() {
        let tag = c == '<' && text[at + 1..].starts_with(|c: char| c.is_ascii_alphabetic() || c == '/');
        // An address in angle brackets stays what it is, all other tags are shown as text.
        if tag && !text[at + 1..].starts_with("http") { out.push_str("&lt;") } else { out.push(c) }
    }
    out
}

/// The drawing for the name of an icon.
fn drawing(n: &Node, style: &Style, around: &Around) -> Option<AnyElement> {
    let glyph = icons::glyph(prop(n, "name"));
    let rem = around.scene.room.rem;
    let given = n.props.get("size").and_then(|v| {
        v.as_f64().map(|v| v as f32).or_else(|| {
            let text = v.as_str()?;
            let number = |end: &str| num(text.strip_suffix(end)?);
            number("px")
                .or(number("rem").map(|n| n * rem))
                .or(number("em").map(|n| n * around.size * rem))
                .or(num(text))
        })
    });
    let size = given.filter(|v| v.is_finite()).unwrap_or(14.).clamp(6., 128.);
    let Some(glyph) = glyph else { return Some(div().flex_none().size(px(size)).into_any_element()) };
    if flag(n, "spin") || style.spin || prop(n, "name").contains("loading") {
        return Some(Spinner::new(size).color(style.ink.unwrap_or(around.ink)).into_any_element());
    }
    let mut view: Icon = icon(glyph, size).flex_none();
    if let Some(ink) = style.ink {
        view = view.text_color(ink);
    }
    let mut frame = div().flex_none().child(view);
    frame.style().refine(&StyleRefinement { size: Default::default(), ..style.base.clone() });
    Some(frame.into_any_element())
}

/// The colours a script may ask for, as text.
pub(super) fn colours(tk: &Tokens) -> Value {
    let hex = |name: &str| {
        let c = Rgba::from(color(&format!("var({name})"), Tone::Ink, tk)?);
        Some(Value::String(format!("rgba({}, {}, {}, {:.3})", part(c.r), part(c.g), part(c.b), c.a)))
    };
    fn part(v: f32) -> u8 {
        (v * 255.).round() as u8
    }
    style::NAMES.iter().filter_map(|name| Some(((*name).to_owned(), hex(name)?))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    #[test]
    fn markdown_cannot_fetch_a_picture() {
        let text =
            without_pictures("a ![x](https://e.test/p.png) <img src=\"https://e.test/q\"> 1 < 2 <https://e.test> </b>");
        assert_eq!(
            text,
            "a [x](https://e.test/p.png) &lt;img src=\"https://e.test/q\"> 1 < 2 <https://e.test> &lt;/b>"
        );
    }

    #[test]
    fn a_mark_at_a_corner_keeps_its_words_whole() {
        let mark = || div().absolute().right_1();
        let least = |mut d: Div| least_width("in the corner", d.style(), 0.75, 16.);
        let bare = least(mark()).unwrap();
        assert!((2. ..3.).contains(&bare), "{bare}: six letters of 12 px");
        assert_eq!(least(mark().px(px(16.))), Some(bare + 2.));
        for other in [mark().left_0(), mark().w(px(20.)), mark().min_w_0(), div().relative().right_1(), div()] {
            assert_eq!(least(other), None);
        }
    }

    #[test]
    fn the_script_sees_the_colours_of_the_theme() {
        let tk = Tokens::drawn(true);
        let all = colours(&tk);
        assert_eq!(all.as_object().unwrap().len(), style::NAMES.len(), "{all}");
        assert_eq!(all["--foreground"], "rgba(242, 242, 242, 1.000)");
    }
}
