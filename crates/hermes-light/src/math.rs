//! Draws the formulas of answers. RaTeX says where each glyph belongs, and the outlines of its fonts become an SVG that
//! GPUI draws in the colour of the text, sharp at every size.

use crate::chat::Chat;
use crate::theme::FONT_MONO;
use crate::{PRETENDARD, PRETENDARD_BOLD};
use gpui_kit::component::text::{
    InlineElement, InlineRenderContext, MarkdownExtensions, MarkdownNode, MarkdownParseContext, MarkdownPlugin,
    markdown_ast::Node,
};
use gpui_kit::*;
use hermes_client::transcript::formula;
use parking_lot::Mutex;
use ratex_font::FontId as Face;
use ratex_layout::{LayoutOptions, layout, to_display_list, validate_layout};
use ratex_types::color::Color;
use ratex_types::display_item::DisplayItem;
use ratex_types::math_style::MathStyle;
use ratex_types::path_command::PathCommand;
use std::borrow::Cow;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::{Arc, LazyLock};

/// Letters of these fonts are smaller than those of the text around them. KaTeX uses the same number.
const SCALE: f32 = 1.21;
/// Units of an SVG per em.
const UNITS: f64 = 100.;
/// Room around the ink in em: some glyphs reach over their box.
const ROOM: f64 = 0.06;
/// Longer, larger and fuller formulas stay text. Drawing one of them would hold up the window.
const MOST_BYTES: usize = 4096;
const MOST_GLYPHS: usize = 2000;
/// GPUI draws nothing sharp that is wider.
const WIDEST: f64 = 150.;
const TALLEST: f64 = 60.;
/// Square em of all layers together. Each has the size of the formula.
const MOST_AREA: f64 = 5000.;
/// Lists and quotes leave this much less room than the column has.
const INSET: f32 = 56.;
/// Formulas that are kept, also those that cannot be drawn.
const KEEP: usize = 1000;

/// Lengths are in em.
#[derive(Debug)]
pub struct Drawing {
    width: f32,
    above: f32,
    below: f32,
    layers: Vec<Layer>,
}

#[derive(Debug)]
struct Layer {
    /// `None`: that of the text.
    color: Option<Hsla>,
    key: SharedString,
    svg: Vec<u8>,
}

/// The formula, unless RaTeX does not know something in it, a glyph is missing or it is too large.
pub fn drawing(tex: &str, own: bool) -> Option<Arc<Drawing>> {
    type Known = HashMap<(String, bool), Option<Arc<Drawing>>>;
    static KNOWN: LazyLock<Mutex<Known>> = LazyLock::new(Default::default);
    if tex.len() > MOST_BYTES {
        return None;
    }
    let key = (tex.to_owned(), own);
    if let Some(known) = KNOWN.lock().get(&key) {
        return known.clone();
    }
    let new = draw(tex, own).map(Arc::new);
    let mut known = KNOWN.lock();
    if known.len() >= KEEP {
        known.clear();
    }
    known.entry(key).or_insert(new).clone()
}

fn draw(tex: &str, own: bool) -> Option<Drawing> {
    if has_comment(tex) {
        return None;
    }
    let style = if own { MathStyle::Display } else { MathStyle::Text };
    let formula = layout(&ratex_parser::parse(tex).ok()?, &LayoutOptions { style, ..Default::default() });
    validate_layout(&formula).ok()?;
    let list = to_display_list(&formula);
    let fits = |length: f64, most: f64| (0. ..=most).contains(&length);
    if list.items.is_empty()
        || list.items.len() > MOST_GLYPHS
        || !(fits(list.width, WIDEST) && fits(list.height, TALLEST) && fits(list.depth, TALLEST))
        || !fits(list.height + list.depth, TALLEST)
    {
        return None;
    }
    let ground = list.items.iter().any(|item| matches!(item, DisplayItem::Rect { .. }));
    let mut layers: Vec<(Option<Color>, String)> = Vec::new();
    for (item, own_color) in list.items.iter().zip(own_colors(&list.items)) {
        let (color, shape) = shape(item)?;
        let color = own_color.then_some(color);
        // Nothing lies over anything else unless there is a coloured ground, so the order matters only then.
        let known = layers.iter().rposition(|(known, _)| *known == color);
        match known.filter(|ix| !ground || ix + 1 == layers.len()) {
            Some(ix) => layers[ix].1.push_str(&shape),
            None => layers.push((color, shape)),
        }
    }
    let width = list.width + 2. * ROOM;
    let height = list.height + list.depth + 2. * ROOM;
    if width * height * layers.len() as f64 > MOST_AREA {
        return None;
    }
    let (w, h) = (width * UNITS, height * UNITS);
    let layers = layers.into_iter().enumerate().map(|(ix, (color, shapes))| Layer {
        color: color.map(|color| Rgba { r: color.r, g: color.g, b: color.b, a: color.a }.into()),
        key: format!("formula/{ix}/{own}/{tex}").into(),
        svg: format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w:.2}\" height=\"{h:.2}\" \
             viewBox=\"0 0 {w:.2} {h:.2}\" preserveAspectRatio=\"none\">{shapes}</svg>"
        )
        .into_bytes(),
    });
    let (above, below) = (list.height + ROOM, list.depth + ROOM);
    Some(Drawing { width: width as f32, above: above as f32, below: below as f32, layers: layers.collect() })
}

/// TeX leaves out what is behind a bare `%`. Agents mean the sign itself, and nothing may be missing without a trace.
fn has_comment(tex: &str) -> bool {
    let mut chars = tex.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => drop(chars.next()),
            '%' => return true,
            _ => {}
        }
    }
    false
}

/// Which of the items are drawn in their own colour. Black stands for that of the text, but not on a coloured ground.
fn own_colors(items: &[DisplayItem]) -> Vec<bool> {
    let parts = |item: &DisplayItem| match item {
        DisplayItem::GlyphPath { x, y, color, .. }
        | DisplayItem::Line { x, y, color, .. }
        | DisplayItem::Rect { x, y, color, .. }
        | DisplayItem::Path { x, y, color, .. } => (*x, *y, *color),
    };
    let mut own = items.iter().map(|item| parts(item).2 != Color::BLACK).collect::<Vec<_>>();
    for (ix, ground) in items.iter().enumerate() {
        let DisplayItem::Rect { x, y, width, height, color } = ground else { continue };
        let on_it = (ix + 1..items.len()).filter(|other| {
            let (left, top, _) = parts(&items[*other]);
            (*x..=x + width).contains(&left) && (*y..=y + height).contains(&top)
        });
        let on_it = on_it.collect::<Vec<_>>();
        if *color != Color::BLACK || on_it.iter().any(|other| parts(&items[*other]).2 != *color) {
            own[ix] = true;
            on_it.into_iter().for_each(|other| own[other] = true);
        }
    }
    own
}

/// The colour and the SVG of one item. `None`: it has a glyph that no font of the app has, or lies far off.
fn shape(item: &DisplayItem) -> Option<(Color, String)> {
    let near = |x: f64, y: f64| x.abs() <= WIDEST && y.abs() <= WIDEST;
    let units = |em: f64| (em + ROOM) * UNITS;
    let rect = |x: f64, y: f64, width: f64, height: f64| {
        let (width, height) = (width * UNITS, height * UNITS);
        format!("<rect x=\"{:.2}\" y=\"{:.2}\" width=\"{width:.2}\" height=\"{height:.2}\"/>", units(x), units(y))
    };
    match item {
        DisplayItem::GlyphPath { x, y, scale, font, char_code, color } if near(*x, *y) => {
            let outline = glyph(font, *char_code, *x, *y, *scale)?;
            Some((*color, format!("<path d=\"{outline}\"/>")))
        }
        DisplayItem::Line { x, y, width, thickness, color, dashed: false } if near(*x, *y) => {
            Some((*color, rect(*x, y - thickness / 2., *width, *thickness)))
        }
        DisplayItem::Line { x, y, width, thickness, color, .. } if near(*x, *y) => {
            let (from, to, thick) = (units(*x), units(x + width), thickness * UNITS);
            let path = format!("M{from:.2} {0:.2}H{to:.2}", units(*y));
            let look = format!("stroke=\"#000\" stroke-width=\"{thick:.2}\" stroke-dasharray=\"{0} {0}\"", 0.2 * UNITS);
            Some((*color, format!("<path d=\"{path}\" {look}/>")))
        }
        DisplayItem::Rect { x, y, width, height, color } if near(*x, *y) => {
            Some((*color, rect(*x, *y, *width, *height)))
        }
        DisplayItem::Path { x, y, commands, fill, color } if near(*x, *y) => {
            let mut path = String::new();
            let mut add = |letter: char, points: &[(f64, f64)]| {
                path.push(letter);
                for (dx, dy) in points {
                    let _ = write!(path, "{:.2} {:.2} ", units(x + dx), units(y + dy));
                }
            };
            for command in commands {
                match *command {
                    PathCommand::MoveTo { x, y } => add('M', &[(x, y)]),
                    PathCommand::LineTo { x, y } => add('L', &[(x, y)]),
                    PathCommand::QuadTo { x1, y1, x, y } => add('Q', &[(x1, y1), (x, y)]),
                    PathCommand::CubicTo { x1, y1, x2, y2, x, y } => add('C', &[(x1, y1), (x2, y2), (x, y)]),
                    PathCommand::Close => add('Z', &[]),
                }
            }
            let look = if *fill { "" } else { " fill=\"none\" stroke=\"#000\" stroke-width=\"4\"" };
            Some((*color, format!("<path d=\"{path}\"{look}/>")))
        }
        _ => None,
    }
}

/// The outline of a glyph with its origin at a place given in em.
fn glyph(font: &str, code: u32, x: f64, y: f64, scale: f64) -> Option<String> {
    let char = ratex_font::katex_ttf_glyph_char(Face::parse(font)?, code);
    let own = ratex_katex_fonts::ttf_bytes(&format!("KaTeX_{font}.ttf"));
    let text = if font.contains("Bold") { PRETENDARD_BOLD } else { PRETENDARD };
    for (bytes, is_text) in own.map(|own| (own, false)).into_iter().chain([(Cow::Borrowed(text), true)]) {
        let face = ttf_parser::Face::parse(&bytes, 0).ok()?;
        let Some(id) = face.glyph_index(char) else { continue };
        let em = f64::from(face.units_per_em());
        // RaTeX knows no widths of Hangul and the like. It leaves one em for each.
        let wide = is_text && u32::from(char) >= 0x1100;
        let spare = if wide { 1. - f64::from(face.glyph_hor_advance(id)?) / em } else { 0. };
        let x = (x + ROOM + spare.max(0.) / 2. * scale) * UNITS;
        let mut pen = Pen { path: String::new(), x, y: (y + ROOM) * UNITS, scale: scale * UNITS / em };
        face.outline_glyph(id, &mut pen);
        return Some(pen.path);
    }
    None
}

struct Pen {
    path: String,
    x: f64,
    y: f64,
    scale: f64,
}

impl Pen {
    fn add(&mut self, letter: char, points: &[(f32, f32)]) {
        self.path.push(letter);
        for (x, y) in points {
            let (x, y) = (self.x + f64::from(*x) * self.scale, self.y - f64::from(*y) * self.scale);
            let _ = write!(self.path, "{x:.2} {y:.2} ");
        }
    }
}

impl ttf_parser::OutlineBuilder for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.add('M', &[(x, y)]);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.add('L', &[(x, y)]);
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.add('Q', &[(x1, y1), (x, y)]);
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.add('C', &[(x1, y1), (x2, y2), (x, y)]);
    }
    fn close(&mut self) {
        self.path.push('Z');
    }
}

impl Drawing {
    fn element(self: &Arc<Self>, em: f32, ink: Hsla) -> impl IntoElement + use<> {
        let drawing = self.clone();
        let paint = move |bounds, (), window: &mut Window, cx: &mut App| {
            for layer in &drawing.layers {
                let (key, color) = (layer.key.clone(), layer.color.unwrap_or(ink));
                if let Err(error) = window.paint_svg(bounds, key, Some(&layer.svg), Default::default(), color, cx) {
                    log::warn!("cannot draw a formula: {error}");
                }
            }
        };
        canvas(|_, _, _| (), paint).flex_none().w(px(self.width * em)).h(px((self.above + self.below) * em))
    }
}

/// A formula of an answer. `source` is what the agent wrote, also for a copy of the selected text.
struct Formula {
    drawing: Option<Arc<Drawing>>,
    source: SharedString,
}

fn node(name: &str, tex: &str, own: bool, source: String) -> MarkdownNode {
    let formula = Formula { drawing: drawing(tex, own), source: source.clone().into() };
    MarkdownNode::new(name.to_owned(), formula)
        .text(source.clone())
        .markdown(source)
        .accessibility_label(tex.trim().to_owned())
}

/// Formulas in a line of text. The others are prices and the like, see [`hermes_client::transcript::with_math`].
struct InLine(WeakEntity<Chat>);

impl MarkdownPlugin for InLine {
    fn name(&self) -> &str {
        "formula"
    }

    fn parse(&self, node: &Node, _: &MarkdownParseContext<'_>) -> Option<MarkdownNode> {
        let Node::InlineMath(math) = node else { return None };
        let (tex, own) = formula(&math.value)?;
        let mark = if own { "$$" } else { "$" };
        Some(self::node(self.name(), &tex, own, format!("{mark}{tex}{mark}")))
    }

    fn render_inline(
        &self,
        node: &MarkdownNode,
        context: &InlineRenderContext,
        _: &mut Window,
        cx: &mut App,
    ) -> Option<InlineElement> {
        let drawing = node.data::<Formula>()?.drawing.as_ref()?;
        let em = f32::from(context.font_size()) * SCALE;
        let element = drawing.element(em, context.text_style().color);
        // A line cannot break inside of it, so a long one moves sideways.
        let column = self.0.read_with(cx, |chat, _| chat.column).unwrap_or_default();
        let room = px((column - INSET).max(120.));
        let place = node.source_range().map_or(0, |range| range.start);
        let element = if column > 0. && px(drawing.width * em) > room {
            sideways(place, element).w(room).into_any_element()
        } else {
            element.into_any_element()
        };
        Some(InlineElement::new(element).with_baseline(px(drawing.above * em)))
    }
}

/// Moves what is too wide under the pointer, and leaves up and down to the chat. `place`: where it is in the answer.
fn sideways(place: usize, element: impl IntoElement) -> Stateful<Div> {
    div().id(("formula", place)).flex().overflow_x_scroll().restrict_scroll_to_axis().child(element)
}

/// Whether the parser found all of a formula on its own. The end of the answer ends one too, and words behind the first
/// signs are not in its value.
fn is_whole(written: &str, meta: Option<&str>) -> bool {
    let last = written.trim_end().lines().skip(1).last().unwrap_or_default().trim_start_matches([' ', '\t', '>']);
    last.len() > 1 && last.bytes().all(|b| b == b'$') && meta.is_none_or(|meta| meta.trim().is_empty())
}

/// Formulas on their own.
struct Own;

impl MarkdownPlugin for Own {
    fn is_block(&self) -> bool {
        true
    }

    fn name(&self) -> &str {
        "formula-block"
    }

    fn parse(&self, node: &Node, cx: &MarkdownParseContext<'_>) -> Option<MarkdownNode> {
        match node {
            Node::Math(math) => {
                let whole = is_whole(cx.node_source(node).unwrap_or_default(), math.meta.as_deref());
                let source = format!("$${}\n{}", math.meta.as_deref().unwrap_or_default(), math.value);
                Some(if whole {
                    self::node(self.name(), &math.value, true, source + "\n$$")
                } else {
                    let formula = Formula { drawing: None, source: source.clone().into() };
                    MarkdownNode::new(self.name().to_owned(), formula).text(source.clone()).markdown(source)
                })
            }
            Node::Paragraph(paragraph) => {
                let [Node::InlineMath(math)] = &paragraph.children[..] else { return None };
                let (tex, _) = formula(&math.value).filter(|(_, own)| *own)?;
                Some(self::node(self.name(), &tex, true, format!("$${tex}$$")))
            }
            _ => None,
        }
    }

    fn render(&self, node: &MarkdownNode, window: &mut Window, _: &mut App) -> impl IntoElement {
        let Some(formula) = node.data::<Formula>() else { return Empty.into_any_element() };
        let Some(drawing) = &formula.drawing else {
            return div()
                .py_1()
                .font_family(FONT_MONO)
                .text_size(rems(0.78))
                .child(formula.source.clone())
                .into_any_element();
        };
        let style = window.text_style();
        let em = f32::from(style.font_size.to_pixels(window.rem_size())) * SCALE;
        let place = node.source_range().map_or(0, |range| range.start);
        sideways(place, div().flex_none().mx_auto().child(drawing.element(em, style.color)))
            .w_full()
            .py_1p5()
            .into_any_element()
    }
}

/// For the text of answers.
pub fn formulas(others: MarkdownExtensions, chat: WeakEntity<Chat>) -> MarkdownExtensions {
    others.plugin(InLine(chat)).plugin(Own)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    #[test]
    fn what_agents_write_is_drawn() {
        for tex in [
            "E = mc^2",
            "\\frac{1}{\\sqrt{x}}",
            "\\sum_{i=1}^{n} i = \\frac{n(n+1)}{2}",
            "\\int_0^\\infty e^{-x^2}\\,dx",
            "\\begin{pmatrix}1&2\\\\3&4\\end{pmatrix}",
            "f(x)=\\begin{cases}x&x>0\\\\0&x\\le0\\end{cases}",
            "\\begin{aligned}a&=b+c\\\\&=d\\end{aligned}",
            "\\text{가격} = 5, \\textbf{굵게}",
            "수익률 = \\frac{이익}{매출} \\times 100\\%",
            "\\mathbb{R}, \\mathcal{L}, \\mathbf{v}, \\mathrm{d}x, \\hat{\\beta}",
            "\\operatorname*{argmax}_{\\theta} \\log p(\\theta)",
            "\\$100 \\times 1.05 = \\$105",
            "\\left( \\frac{\\partial f}{\\partial x} \\right)_{x_0}",
            "\\underbrace{a+b}_{\\text{합}} \\boxed{x}",
        ] {
            for own in [false, true] {
                let drawing = drawing(tex, own).unwrap_or_else(|| panic!("{tex} is not drawn"));
                assert!(drawing.width > 0.5 && drawing.above > 0.4 && drawing.below > 0., "{tex}: {drawing:?}");
                assert!(drawing.layers.iter().all(|layer| layer.svg.len() > 100), "{tex}");
            }
        }
    }

    #[test]
    fn what_cannot_be_drawn_is_refused() {
        let long = "x+".repeat(3000) + "x";
        let deep = "{".repeat(20_000) + &"}".repeat(20_000);
        for tex in [
            "",
            "\\,",
            "\\unknown{x}",
            "\\frac{1}{",
            "x}",
            "\\def\\a{\\a\\a}\\a",
            "\\includegraphics{/etc/passwd}",
            "\\rule{99999em}{1em}",
            "\\rule{250em}{250em}",
            "\\rule{100em}{58em}",
            "\\rule{1em}{100em}",
            // The rest of the line would be missing.
            "50%",
            "a % b\n+ c",
            "x \\\\% y",
            "\\hspace{99999em}x",
            // No font of the app has it.
            "\\text{\u{12000}}",
            "x = 😀",
            &long,
            &deep,
        ] {
            assert!(drawing(tex, true).is_none(), "{}", &tex[..tex.len().min(40)]);
        }
    }

    #[test]
    fn the_baseline_is_that_of_the_letters() {
        let [x, y, fraction] = ["x", "y", "\\frac{1}{2}"].map(|tex| drawing(tex, false).unwrap());
        // Around the ink is a little room, the same on every side.
        let room = x.below;
        assert!(room > 0. && room < 0.1, "x stands on the line: {x:?}");
        assert!((x.above - room - 0.43).abs() < 0.01, "{x:?}");
        assert!(y.below > room + 0.15 && (y.above - x.above).abs() < 0.01, "y hangs below the line: {y:?}");
        assert!(fraction.above > x.above && fraction.below > y.below, "{fraction:?}");
    }

    #[test]
    fn a_formula_has_the_colour_of_the_text() {
        let colors = |tex| drawing(tex, false).unwrap().layers.iter().map(|layer| layer.color).collect::<Vec<_>>();
        assert_eq!(colors("x+y"), [None]);
        assert_eq!(colors("\\textcolor{black}{x}+y"), [None], "black would not show in the dark theme");
        let red = Some(Hsla::from(rgb(0xff0000)));
        assert_eq!(colors("\\textcolor{red}{x}+y"), [red, None]);
    }

    #[test]
    fn what_is_on_a_coloured_ground_stays_readable_in_the_dark_theme() {
        let colors = |tex| drawing(tex, false).unwrap().layers.iter().map(|layer| layer.color).collect::<Vec<_>>();
        let (black, white) = (Some(Hsla::from(rgb(0))), Some(Hsla::from(rgb(0xffffff))));
        assert_eq!(colors("\\colorbox{white}{x}"), [white, black]);
        assert_eq!(colors("a+\\colorbox{white}{x}+b"), [None, white, black, None]);
        assert_eq!(colors("\\colorbox{black}{\\textcolor{white}{x}}"), [black, white]);
        assert_eq!(colors("\\rule{1em}{1em}+x"), [None]);
    }

    #[test]
    fn many_colours_do_not_make_a_formula_too_large() {
        let tall = |colours: usize| {
            let item = |ix| format!("\\textcolor{{#0000{ix:02x}}}{{\\rule{{30em}}{{1em}}}}");
            (1..=colours).map(item).collect::<Vec<_>>().join("\\\\")
        };
        let array = |colours| format!("\\begin{{matrix}}{}\\end{{matrix}}", tall(colours));
        assert!(drawing(&array(5), true).is_some());
        assert!(drawing(&array(25), true).is_none());
    }

    #[test]
    fn a_formula_on_its_own_is_only_drawn_as_a_whole() {
        for (written, meta, whole) in [
            ("$$\nx\n$$", None, true),
            ("$$\nx\n  $$\n", None, true),
            ("> $$\n> x\n> $$", None, true),
            ("$$\nx", None, false),
            ("$$\nx\n$", None, false),
            // The parser keeps what is behind the first signs for itself.
            ("$$x =\n\n1\n$$", Some("x ="), false),
        ] {
            assert_eq!(is_whole(written, meta), whole, "{written:?}");
        }
    }

    #[test]
    fn a_formula_is_only_made_once() {
        let (a, b) = (drawing("x_{once}", false).unwrap(), drawing("x_{once}", false).unwrap());
        assert!(Arc::ptr_eq(&a, &b));
        assert!(!Arc::ptr_eq(&a, &drawing("x_{once}", true).unwrap()));
        assert_ne!(a.layers[0].key, drawing("x_{twice}", false).unwrap().layers[0].key);
    }
}
