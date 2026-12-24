//! Text of a view: which elements flow in a line, and one run of text with its marks.
use super::{
    draw::{flag, prop},
    style::{Case, Style},
};
use crate::theme::Tokens;
use gpui_kit::{FontStyle, FontWeight, HighlightStyle, Hsla, StrikethroughStyle, UnderlineStyle, px};
use hermes_plugin_host::Node;
use std::{ops::Range, rc::Rc};

/// Elements that a browser puts side by side in a line.
pub(super) fn is_inline(n: &Node, style: &Style) -> bool {
    if let Some(inline) = style.inline {
        return inline;
    }
    if n.tag == "anchor" {
        // It stands for what is in it.
        return n.children.iter().all(|child| child.tag == "popover" || is_inline(child, &Style::default()));
    }
    style.base.position != Some(gpui_kit::Position::Absolute)
        && (is_word(&n.tag)
            || matches!(
                n.tag.as_str(),
                "#" | "Button"
                    | "button"
                    | "icon"
                    | "spinner"
                    | "input"
                    | "select"
                    | "switch"
                    | "img"
                    | "svg"
                    | "label"
                    | "progress"
                    | "meter"
                    | "br"
            ))
}
fn is_word(tag: &str) -> bool {
    matches!(
        tag,
        "span"
            | "a"
            | "b"
            | "strong"
            | "em"
            | "i"
            | "small"
            | "code"
            | "u"
            | "s"
            | "del"
            | "ins"
            | "mark"
            | "time"
            | "abbr"
            | "sub"
            | "sup"
            | "q"
            | "cite"
            | "kbd"
            | "samp"
            | "var"
            | "bdi"
            | "font"
            | "data"
            | "output"
    )
}

/// Whether the element is nothing but a piece of a text, without a box or an action of its own.
pub(super) fn is_text(n: &Node, style: &mut impl FnMut(&Node) -> Rc<Style>) -> bool {
    if matches!(n.tag.as_str(), "#" | "br") {
        return true;
    }
    if !is_word(&n.tag) || ["hover", "menu", "measure", "disabled"].iter().any(|key| flag(n, key)) {
        return false;
    }
    if !prop(n, "title").is_empty() || flag(n, "click") && n.tag != "a" {
        return false;
    }
    let look = style(n);
    let base = &look.base;
    let plain = matches!(look.inline, None | Some(true))
        && base.display.is_none_or(|d| d == gpui_kit::Display::Block)
        && look.hover.is_none()
        && base.padding == Default::default()
        && base.margin == Default::default()
        && base.border_widths == Default::default()
        && base.size == Default::default()
        && base.max_size == Default::default()
        && base.opacity.is_none()
        && base.overflow == Default::default()
        && base.text.font_size.is_none();
    plain && n.children.iter().all(|child| is_text(child, style))
}

/// The state of the text around an element, as far as it is passed on.
#[derive(Clone, Copy, Default)]
pub(super) struct Voice {
    pub case: Option<Case>,
    pub pre: bool,
}

#[derive(Default)]
pub(super) struct Run {
    pub text: String,
    pub marks: Vec<(Range<usize>, HighlightStyle)>,
    pub links: Vec<(Range<usize>, u32)>,
    /// Pieces in letters of one width.
    pub code: Vec<Range<usize>>,
}

impl Run {
    pub fn new(nodes: &[&Node], voice: Voice, tk: &Tokens, style: &mut impl FnMut(&Node) -> Rc<Style>) -> Self {
        let mut run = Self::default();
        for n in nodes {
            run.add(n, voice, HighlightStyle::default(), tk, style);
        }
        if !voice.pre {
            let kept = run.text.trim_end().len();
            run.text.truncate(kept);
            for (range, _) in &mut run.marks {
                range.end = range.end.min(kept);
            }
            run.marks.retain(|(range, _)| range.start < range.end);
            run.links.iter_mut().for_each(|(range, _)| range.end = range.end.min(kept));
            run.links.retain(|(range, _)| range.start < range.end);
            run.code.iter_mut().for_each(|range| range.end = range.end.min(kept));
            run.code.retain(|range| range.start < range.end);
        }
        run
    }

    fn add(
        &mut self,
        n: &Node,
        voice: Voice,
        mark: HighlightStyle,
        tk: &Tokens,
        style: &mut impl FnMut(&Node) -> Rc<Style>,
    ) {
        let start = self.text.len();
        match n.tag.as_str() {
            "br" => return self.text.push('\n'),
            "#" => {
                self.push(prop(n, "text"), voice);
                if mark != HighlightStyle::default() && start < self.text.len() {
                    self.marks.push((start..self.text.len(), mark));
                }
                return;
            }
            _ => {}
        }
        let look = style(n);
        let mark = marked(n, &look, mark, tk);
        let voice = Voice { case: look.case.or(voice.case), pre: look.pre.unwrap_or(voice.pre) };
        for child in &n.children {
            self.add(child, voice, mark, tk, style);
        }
        if look.mono.unwrap_or(matches!(n.tag.as_str(), "code" | "kbd" | "samp")) && start < self.text.len() {
            self.code.push(start..self.text.len());
        }
        if flag(n, "click") && start < self.text.len() {
            self.links.push((start..self.text.len(), n.id));
        }
    }

    fn push(&mut self, text: &str, voice: Voice) {
        let cased = match voice.case {
            Some(Case::Upper) => text.to_uppercase(),
            Some(Case::Lower) => text.to_lowercase(),
            Some(Case::Title) => {
                let mut start = true;
                text.chars()
                    .flat_map(|c| {
                        let up = std::mem::replace(&mut start, c.is_whitespace());
                        if up && !c.is_whitespace() { c.to_uppercase().collect::<Vec<_>>() } else { vec![c] }
                    })
                    .collect()
            }
            None => text.to_owned(),
        };
        if voice.pre {
            return self.text.push_str(&cased.replace('\t', "    "));
        }
        // Space and line breaks in the source are one space, and none at the start of a line.
        for c in cased.chars() {
            if !c.is_whitespace() || c == '\u{a0}' {
                self.text.push(c);
            } else if !self.text.is_empty() && !self.text.ends_with([' ', '\n']) {
                self.text.push(' ');
            }
        }
    }
}

fn marked(n: &Node, look: &Style, mut mark: HighlightStyle, tk: &Tokens) -> HighlightStyle {
    let line = |color: Option<Hsla>| UnderlineStyle { thickness: px(1.), color, wavy: false };
    match n.tag.as_str() {
        "b" | "strong" => mark.font_weight = Some(FontWeight::SEMIBOLD),
        "em" | "i" | "cite" | "var" => mark.font_style = Some(FontStyle::Italic),
        "code" | "kbd" | "samp" => (mark.color, mark.background_color) = (Some(tk.code_text), Some(tk.fill)),
        "mark" => mark.background_color = Some(tk.selection),
        "u" | "ins" => mark.underline = Some(line(None)),
        "s" | "del" => mark.strikethrough = Some(StrikethroughStyle { thickness: px(1.), color: None }),
        "a" if n.look.is_none() => (mark.color, mark.underline) = (Some(tk.accent_text), Some(line(None))),
        _ => {}
    }
    let text = &look.base.text;
    mark.color = text.color.or(mark.color);
    mark.font_weight = text.font_weight.or(mark.font_weight);
    mark.font_style = text.font_style.or(mark.font_style);
    if let Some(fill) = look.base.background.as_ref().and_then(|fill| fill.color()).and_then(|fill| fill.as_solid()) {
        mark.background_color = Some(fill);
    }
    if let Some(under) = &text.underline {
        mark.underline = Some(*under);
    }
    if let Some(through) = &text.strikethrough {
        mark.strikethrough = Some(*through);
    }
    mark
}

/// The text of an element and all that is in it, for labels.
pub(super) fn words(n: &Node) -> String {
    let mut out = prop(n, if n.tag == "markdown" { "" } else { "text" }).to_owned();
    for child in &n.children {
        let inner = words(child);
        if !out.is_empty() && !inner.is_empty() && !out.ends_with(' ') && child.tag != "#" {
            out.push(' ');
        }
        out.push_str(&inner);
    }
    out
}

/// About how wide a text is, in the size of its letters.
pub(super) fn width(text: &str) -> f32 {
    let one = |c: char| match c {
        'i' | 'j' | 'l' | '.' | ',' | ':' | ';' | '\'' | '|' | '!' | ' ' => 0.3,
        'm' | 'w' | 'M' | 'W' | '@' => 0.85,
        'A'..='Z' => 0.67,
        c if c.is_ascii() => 0.55,
        c if ('\u{1100}'..'\u{ffff}').contains(&c) || c > '\u{ffff}' => 1.,
        _ => 0.6,
    };
    text.lines().map(|line| line.chars().map(one).sum()).fold(0., f32::max)
}
/// The widest piece that cannot be broken. Hangul and Han break anywhere.
pub(super) fn widest_word(text: &str) -> f32 {
    text.split(|c: char| c.is_whitespace() || c == '-' || c > '\u{10ff}').map(width).fold(0., f32::max)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};
    use std::prelude::v1::test;

    fn node(value: Value) -> Node {
        serde_json::from_value(value).unwrap()
    }
    fn run(children: Value, voice: Voice) -> Run {
        let n = node(json!({"id":1,"tag":"p","children":children}));
        let tk = Tokens::drawn(false);
        let nodes: Vec<_> = n.children.iter().collect();
        assert!(nodes.iter().all(|n| is_text(n, &mut |_| Rc::default())));
        Run::new(&nodes, voice, &tk, &mut |_| Rc::default())
    }

    #[test]
    fn pieces_of_a_sentence_become_one_run_with_marks() {
        let run = run(
            json!([
                {"id":2,"tag":"#","text":"  Hello\n   "},
                {"id":3,"tag":"b","children":[{"id":4,"tag":"#","text":"한국어 "},{"id":5,"tag":"i","children":[{"id":6,"tag":"#","text":" text"}]}]},
                {"id":7,"tag":"#","text":" and a "},
                {"id":8,"tag":"a","click":true,"children":[{"id":9,"tag":"#","text":"link "}]}
            ]),
            Voice::default(),
        );
        assert_eq!(run.text, "Hello 한국어 text and a link");
        let marked: Vec<_> = run.marks.iter().map(|(range, _)| &run.text[range.clone()]).collect();
        assert_eq!(marked, ["한국어 ", "text", "link"]);
        assert_eq!(run.marks[1].1.font_style, Some(FontStyle::Italic));
        assert_eq!(run.marks[1].1.font_weight, Some(FontWeight::SEMIBOLD));
        assert_eq!((&run.text[run.links[0].0.clone()], run.links[0].1), ("link", 8));
    }

    #[test]
    fn spaces_count_only_where_they_were_meant() {
        let text = json!([{"id":2,"tag":"#","text":" a\n\tb "},{"id":3,"tag":"br"},{"id":4,"tag":"#","text":" c d"}]);
        assert_eq!(run(text.clone(), Voice::default()).text, "a b \nc d");
        assert_eq!(run(text.clone(), Voice { pre: true, ..Default::default() }).text, " a\n    b \n c d");
        assert_eq!(run(text, Voice { case: Some(Case::Title), pre: false }).text, "A B \nC D");
        assert!(widest_word("한국어 문장 word") < 3.);
        assert_eq!(
            words(&node(
                json!({"id":1,"tag":"Button","children":[{"id":2,"tag":"icon"},{"id":3,"tag":"#","text":"Save"}]})
            )),
            "Save"
        );
    }
}
