//! Shapes of a plugin as a new SVG. Nothing is taken over but known parts with checked numbers, colours and words, so
//! no address, script or entity ever gets to the reader. The rest is left out, as a browser does with what it does
//! not know.
use super::{
    draw::prop,
    kept::Kept,
    style::{Scene, Tone, color, num},
};
use gpui_kit::{Display, Hsla, Rgba};
use hermes_plugin_host::Node;
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashSet},
    fmt::Write,
};

/// Bytes of the whole text, and elements in it.
const LONGEST: usize = 128 * 1024;
const MOST: usize = 800;
/// A bigger picture is drawn smaller and stretched.
pub(super) const AREA: f32 = 360_000.;
/// Points of the longest side.
const SIDE: f32 = 4096.;

enum Kind {
    Number,
    Paint,
    Path,
    Numbers,
    Moves,
    Word(&'static [&'static str]),
}

/// The attributes that count, by their names in React.
fn attribute(name: &str) -> Option<(&'static str, Kind)> {
    use Kind::*;
    Some(match name {
        "x" => ("x", Number),
        "y" => ("y", Number),
        "x1" => ("x1", Number),
        "y1" => ("y1", Number),
        "x2" => ("x2", Number),
        "y2" => ("y2", Number),
        "cx" => ("cx", Number),
        "cy" => ("cy", Number),
        "rx" => ("rx", Number),
        "ry" => ("ry", Number),
        "r" => ("r", Number),
        "dx" => ("dx", Number),
        "dy" => ("dy", Number),
        "width" => ("width", Number),
        "height" => ("height", Number),
        "offset" => ("offset", Number),
        "opacity" => ("opacity", Number),
        "fillOpacity" => ("fill-opacity", Number),
        "strokeOpacity" => ("stroke-opacity", Number),
        "stopOpacity" => ("stop-opacity", Number),
        "strokeWidth" => ("stroke-width", Number),
        "strokeDashoffset" => ("stroke-dashoffset", Number),
        "fontSize" => ("font-size", Number),
        "fill" => ("fill", Paint),
        "stroke" => ("stroke", Paint),
        "stopColor" => ("stop-color", Paint),
        "d" => ("d", Path),
        "points" => ("points", Numbers),
        "strokeDasharray" => ("stroke-dasharray", Numbers),
        "transform" => ("transform", Moves),
        "strokeLinecap" => ("stroke-linecap", Word(&["butt", "round", "square"])),
        "strokeLinejoin" => ("stroke-linejoin", Word(&["bevel", "miter", "round"])),
        "fillRule" => ("fill-rule", Word(&["evenodd", "nonzero"])),
        "textAnchor" => ("text-anchor", Word(&["start", "middle", "end"])),
        "dominantBaseline" => ("dominant-baseline", Word(&["auto", "middle", "central", "hanging"])),
        "fontWeight" => ("font-weight", Word(&["normal", "bold", "300", "400", "500", "600", "700", "800"])),
        _ => return None,
    })
}

fn plain(value: &Value) -> Option<String> {
    value.as_str().map(|s| s.trim().to_owned()).or_else(|| Some(value.as_number()?.to_string()))
}
fn number(text: &str) -> Option<f32> {
    num(text.trim_end_matches("px").trim()).filter(|n| n.abs() <= 1e5)
}
/// A list of numbers, with the letters of a path between them when `path` is set.
fn numbers(text: &str, path: bool) -> Option<String> {
    let bytes = text.as_bytes();
    let mut at = 0;
    while at < bytes.len() {
        let c = bytes[at];
        if c.is_ascii_whitespace() || c == b',' || path && b"MmLlHhVvQqTtCcSsAaZz".contains(&c) {
            at += 1;
            continue;
        }
        let start = at;
        at += usize::from(matches!(c, b'+' | b'-'));
        let (mut dot, digits) = (false, at);
        while bytes
            .get(at)
            .is_some_and(|b| b.is_ascii_digit() || *b == b'.' && !std::mem::replace(&mut dot, *b == b'.'))
        {
            at += 1;
        }
        if at == digits {
            return None;
        }
        if matches!(bytes.get(at), Some(b'e' | b'E')) {
            let sign = usize::from(matches!(bytes.get(at + 1), Some(b'+' | b'-')));
            let first = at + 1 + sign;
            let last = first + bytes[first.min(bytes.len())..].iter().take_while(|b| b.is_ascii_digit()).count();
            at = if last > first { last } else { return None };
        }
        number(&text[start..at])?;
    }
    Some(text.split_ascii_whitespace().collect::<Vec<_>>().join(" "))
}
/// `rotate(-90 18 18) scale(2)`
fn moves(text: &str) -> Option<String> {
    let mut out = String::new();
    for part in text.split_inclusive(')') {
        let part = part.trim().trim_start_matches(',').trim_start();
        if part.is_empty() {
            continue;
        }
        let (name, inner) = part.strip_suffix(')')?.split_once('(')?;
        let name = ["translate", "rotate", "scale", "matrix", "skewX", "skewY"].iter().find(|n| **n == name.trim())?;
        let clean = inner.replace("deg", "").replace("px", "");
        write!(out, "{name}({}) ", numbers(&clean, false)?).ok()?;
    }
    Some(out)
}

/// The four numbers of `viewBox`.
pub(super) fn view(n: &Node) -> Option<[f32; 4]> {
    let all = prop(n, "viewBox").split([',', ' ']).filter(|v| !v.is_empty()).map(number).collect::<Option<Vec<_>>>()?;
    // Below that a picture is all magnification.
    <[f32; 4]>::try_from(all).ok().filter(|[_, _, w, h]| w.min(*h) >= 1e-3)
}
/// How much wider than high a picture is, within what a window can show.
pub(super) fn ratio(n: &Node) -> Option<f32> {
    view(n).map(|[_, _, w, h]| (w / h).clamp(0.01, 100.))
}
/// The length of a side in points, given or worked out.
pub(super) fn fits(side: f32) -> Option<f32> {
    (side > 0. && side <= SIDE).then_some(side)
}
/// A width or height that does not depend on what is around it.
pub(super) fn side(n: &Node, key: &str) -> Option<f32> {
    n.props.get(key).and_then(plain).and_then(|v| number(&v)).and_then(fits)
}

struct Pen<'a> {
    kept: &'a mut Kept,
    scene: &'a Scene,
    /// The gradients that can be referred to.
    marks: HashSet<String>,
    left: usize,
    out: String,
}

/// Names go through a filter, because they stand between quotes.
fn mark(name: &str) -> String {
    name.chars().filter(|c| c.is_alphanumeric() || matches!(c, '-' | '_')).take(64).collect()
}
fn marks(n: &Node, out: &mut HashSet<String>) {
    if matches!(n.tag.as_str(), "linearGradient" | "radialGradient") {
        out.insert(mark(prop(n, "mark")));
    }
    n.children.iter().for_each(|child| marks(child, out));
}

/// The picture of an `svg` element in the size it is shown in.
pub(super) fn svg(
    kept: &mut Kept,
    scene: &Scene,
    n: &Node,
    ink: Hsla,
    family: &str,
    size: (f32, f32),
) -> Option<Vec<u8>> {
    let mut known = HashSet::new();
    marks(n, &mut known);
    let mut pen = Pen { kept, scene, marks: known, left: MOST, out: String::new() };
    let (width, height) = (size.0.clamp(1., SIDE), size.1.clamp(1., SIDE));
    let [x, y, w, h] = view(n).unwrap_or([0., 0., width, height]);
    let shrink = (AREA / (width * height)).sqrt().min(1.);
    let keep = if prop(n, "preserveAspectRatio") == "none" { " preserveAspectRatio=\"none\"" } else { "" };
    let family: String = family.chars().filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '-')).collect();
    write!(
        pen.out,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{}\" height=\"{}\" viewBox=\"{x} {y} {w} {h}\"{keep} \
         font-family=\"{family}, sans-serif\" font-size=\"13\"",
        width * shrink,
        height * shrink,
    )
    .ok()?;
    let mut own = pen.attributes(n, ink);
    // A browser would fill with black, which cannot be seen in a dark theme.
    if !own.contains_key("fill") {
        own.insert("fill", pen.paint("currentColor", ink)?);
    }
    for name in ["x", "y", "width", "height", "transform"] {
        own.remove(name);
    }
    pen.finish("svg", n, own, ink)?;
    Some(pen.out.into_bytes())
}

impl Pen<'_> {
    fn paint(&self, text: &str, ink: Hsla) -> Option<String> {
        let text = text.trim();
        if let Some(name) = text.strip_prefix("url(") {
            let name = mark(name);
            return Some(if self.marks.contains(&name) { format!("url(#{name})") } else { "none".into() });
        }
        let found = match text {
            "none" => return Some("none".into()),
            "currentColor" | "currentcolor" => ink,
            // Lines and small marks need the tone that can be seen on the background, like letters.
            _ => color(text, Tone::Ink, &self.scene.tk)?,
        };
        let Rgba { r, g, b, a } = found.into();
        let byte = |v: f32| (v * 255.).round() as u8;
        Some(format!("rgba({},{},{},{a:.3})", byte(r), byte(g), byte(b)))
    }

    /// What a node declares, that of its look before that of its attributes.
    fn attributes(&mut self, n: &Node, ink: Hsla) -> BTreeMap<&'static str, String> {
        let style = self.kept.style(n, self.scene);
        let own = n.props.iter().filter_map(|(name, value)| Some((name.as_str(), plain(value)?)));
        let look = style.shape.iter().map(|(name, value)| (*name, value.clone()));
        let mut out = BTreeMap::new();
        for (name, value) in own.chain(look) {
            let Some((key, kind)) = attribute(name) else { continue };
            let checked = match kind {
                Kind::Number => match value.strip_suffix('%') {
                    Some(share) => number(share).map(|n| format!("{n}%")),
                    None => number(&value).map(|n| n.to_string()),
                },
                Kind::Paint => self.paint(&value, ink),
                Kind::Path => numbers(&value, true),
                Kind::Numbers => numbers(&value, false),
                Kind::Moves => moves(&value),
                Kind::Word(all) => all.contains(&value.as_str()).then_some(value),
            };
            if let Some(value) = checked {
                out.insert(key, value);
            }
        }
        if let Some(opacity) = style.base.opacity {
            out.insert("opacity", opacity.to_string());
        }
        out
    }

    fn finish(&mut self, tag: &str, n: &Node, own: BTreeMap<&'static str, String>, ink: Hsla) -> Option<()> {
        for (key, value) in own {
            write!(self.out, " {key}=\"{value}\"").ok()?;
        }
        self.out.push('>');
        for child in &n.children {
            self.shape(child, tag, ink)?;
        }
        write!(self.out, "</{tag}>").ok()
    }

    /// `None` when the whole picture is too big.
    fn shape(&mut self, n: &Node, parent: &str, ink: Hsla) -> Option<()> {
        self.left = self.left.checked_sub(1)?;
        if self.out.len() > LONGEST {
            return None;
        }
        let tag = n.tag.as_str();
        let words = matches!(parent, "text" | "tspan");
        match tag {
            "#" if words => {
                for c in prop(n, "text").chars().filter(|c| !c.is_control()) {
                    match c {
                        '<' => self.out.push_str("&lt;"),
                        '>' => self.out.push_str("&gt;"),
                        '&' => self.out.push_str("&amp;"),
                        _ => self.out.push(c),
                    }
                }
                return Some(());
            }
            "tspan" if words => {}
            "stop" if parent.ends_with("Gradient") => {}
            "g" | "line" | "rect" | "circle" | "ellipse" | "polygon" | "polyline" | "path" | "text" | "defs"
            | "linearGradient" | "radialGradient"
                if !words => {}
            _ => return Some(()),
        }
        let style = self.kept.style(n, self.scene);
        if style.base.display == Some(Display::None) {
            return Some(());
        }
        let ink = style.ink.unwrap_or(ink);
        write!(self.out, "<{tag}").ok()?;
        if tag.ends_with("Gradient") {
            write!(self.out, " id=\"{}\"", mark(prop(n, "mark"))).ok()?;
        }
        let own = self.attributes(n, ink);
        self.finish(tag, n, own, ink)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugin_screens::style::Room;
    use crate::theme::Tokens;
    use serde_json::json;

    fn node(value: Value) -> Node {
        serde_json::from_value(value).unwrap()
    }
    fn drawn(value: Value) -> String {
        let scene = Scene { room: Room { width: 1000., height: 800., rem: 16. }, tk: Tokens::drawn(false) };
        let ink = Rgba { r: 1., g: 0., b: 0., a: 1. }.into();
        String::from_utf8(svg(&mut Kept::default(), &scene, &node(value), ink, "Inter\"><x", (80., 40.)).unwrap())
            .unwrap()
    }

    #[test]
    fn a_picture_is_written_anew_from_shapes() {
        let xml = drawn(
            json!({"id":1,"tag":"svg","viewBox":"0 0 40 20","stroke":"currentColor","onload":"x","children":[
                {"id":2,"tag":"defs","children":[{"id":3,"tag":"linearGradient","mark":"a b","children":[
                    {"id":4,"tag":"stop","offset":"50%","stopColor":"#0f0"}]}]},
                {"id":5,"tag":"path","d":"M2 8 L4 3e-1a1 1 0 01 1-.5.5z","fill":"url(#ab)","href":"file:///bad"},
                {"id":6,"tag":"circle","r":"15","strokeDasharray":"66 94","transform":"rotate(-90 18 18)","fill":"none"},
                {"id":7,"tag":"text","x":1,"children":[{"id":8,"tag":"#","text":"1 < 2 & \"so\""}]}
            ]}),
        );
        for part in [
            "width=\"80\" height=\"40\" viewBox=\"0 0 40 20\"",
            "stroke=\"rgba(255,0,0,1.000)\"",
            "<linearGradient id=\"ab\"><stop offset=\"50%\" stop-color=\"rgba(0,255,0,1.000)\">",
            "d=\"M2 8 L4 3e-1a1 1 0 01 1-.5.5z\" fill=\"url(#ab)\"",
            "stroke-dasharray=\"66 94\" transform=\"rotate(-90 18 18) \"",
            "1 &lt; 2 &amp; \"so\"</text>",
        ] {
            assert!(xml.contains(part), "{part} in {xml}");
        }
        for part in ["href", "file:", "onload", "<x"] {
            assert!(!xml.contains(part), "{part} in {xml}");
        }
    }

    #[test]
    fn what_cannot_be_read_is_left_out_and_the_rest_drawn() {
        for bad in [
            json!({"id":2,"tag":"path","d":"M0 0\" onload=\"alert()"}),
            json!({"id":2,"tag":"rect","fill":"url(http://x)"}),
            json!({"id":2,"tag":"image","href":"file:///x"}),
            json!({"id":2,"tag":"script","children":[{"id":4,"tag":"#","text":"alert()"}]}),
            json!({"id":2,"tag":"foreignObject"}),
            json!({"id":2,"tag":"circle","r":"NaN","cx":"1e99"}),
            json!({"id":2,"tag":"g","transform":"url(x) rotate(1)"}),
            json!({"id":2,"tag":"svg","children":[]}),
            json!({"id":2,"tag":"#","text":"loose"}),
        ] {
            let xml = drawn(json!({"id":1,"tag":"svg","children":[bad, {"id":3,"tag":"circle","r":4}]}));
            assert!(xml.contains("<circle r=\"4\"></circle></svg>"), "{xml}");
            for part in
                ["http://x", "alert", "file", "NaN", "inf", "1e99", "script", "image", "foreign", "loose", "url("]
            {
                assert!(!xml.contains(part), "{part} in {xml}");
            }
        }
    }

    #[test]
    fn a_side_that_follows_from_the_other_is_a_length_too() {
        let picture = |view: &str| node(json!({"id":1,"tag":"svg","viewBox":view}));
        assert_eq!(ratio(&picture("0 0 300 100")), Some(3.));
        assert_eq!(ratio(&picture("0 0 0.001 100000")), Some(0.01));
        for bad in ["0 0 1e-38 100", "0 0 100 1e-38", "0 0 0 1", "0 0 NaN 1", "0 0 inf 1", "0 0 1e9 1", "0 0 1"] {
            assert_eq!(ratio(&picture(bad)), None, "{bad}");
        }
        assert_eq!(fits(100. / 0.01), None, "longer than any window");
        assert_eq!([fits(f32::NAN), fits(f32::INFINITY), fits(0.), fits(12.)], [None, None, None, Some(12.)]);
    }

    #[test]
    fn numbers_of_a_path_are_read_one_by_one() {
        for good in ["", "1,2 -3.5", "1e5", "-.5-.5", "1.5.5", "2E+3"] {
            assert!(numbers(good, false).is_some(), "{good}");
        }
        for bad in ["M1", "1e", "--1", ".", "1e99", "1;2", "\u{661}", "1e-", "+"] {
            assert!(numbers(bad, false).is_none(), "{bad}");
        }
    }

    #[test]
    fn a_picture_has_a_size_and_a_number_of_parts() {
        let many = |count: usize| {
            let children = (0..count).map(|i| json!({"id":i + 2,"tag":"circle","r":1})).collect::<Vec<_>>();
            let root = node(json!({"id":1,"tag":"svg","children":children}));
            let scene = Scene { room: Room { width: 1000., height: 800., rem: 16. }, tk: Tokens::drawn(true) };
            svg(&mut Kept::default(), &scene, &root, scene.tk.text, "Inter", (4000., 4000.))
        };
        assert!(many(MOST + 1).is_none());
        let xml = String::from_utf8(many(10).unwrap()).unwrap();
        assert!(xml.contains("width=\"600\" height=\"600\" viewBox=\"0 0 4000 4000\""), "{xml}");
    }
}
