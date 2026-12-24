//! Never give an image loader a plugin-controlled path, URL or XML document.
//! Build a fresh SVG from a small set of shapes, attributes and paint values.
use super::draw::{contains, prop};
use super::{Row, Screens};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Image, ImageFormat, IntoElement, RenderImage, Rgba, Styled, Task, div,
    img, px,
};
use hermes_plugin_host::Node;
use std::{collections::HashMap, fmt::Write, sync::Arc};

pub(super) fn trim(node: &mut Node, left: &mut usize) {
    if matches!(node.tag.as_str(), "svg" | "img") {
        if *left == 0 {
            node.props.insert("title".into(), node.tag.clone().into());
            node.tag = "unavailable".to_owned();
            node.children.clear();
            return;
        }
        *left -= 1;
    }
    for child in &mut node.children {
        trim(child, left)
    }
}

struct Picture {
    bytes: Vec<u8>,
    format: ImageFormat,
    width: f32,
    height: f32,
}

/// The decoded pictures of one plugin, by element. GPUI keeps each picture it has drawn until it is told to drop it,
/// and a live chart is a new one with every frame.
#[derive(Default)]
pub(super) struct Pictures(HashMap<u32, Shown>);

#[derive(Default)]
struct Shown {
    /// The bytes that `image` was made of. Without an image they were no picture.
    made_of: Option<u64>,
    image: Option<Arc<RenderImage>>,
    work: Option<Task<()>>,
}

impl Pictures {
    /// Drops the pictures of elements that are gone.
    pub(super) fn trim(&mut self, root: &Node, cx: &mut App) {
        for (_, shown) in self.0.extract_if(|id, _| !contains(root, *id)) {
            drop_image(shown.image, cx);
        }
    }

    pub(super) fn clear(&mut self, cx: &mut App) {
        for (_, shown) in self.0.drain() {
            drop_image(shown.image, cx);
        }
    }
}

fn drop_image(image: Option<Arc<RenderImage>>, cx: &mut App) {
    if let Some(image) = image {
        cx.drop_image(image, None);
    }
}

impl Screens {
    /// A picture is decoded beside the window's thread, one at a time per element. Until then the one before stays.
    pub(super) fn picture(&mut self, i: usize, n: &Node, ink: Rgba, cx: &mut Context<Self>) -> Option<AnyElement> {
        let pic = match n.tag.as_str() {
            "svg" => svg(n, u32::from(ink) >> 8)?,
            "img" => raster(n)?,
            _ => return None,
        };
        let (id, source) = (n.id, Image::from_bytes(pic.format, pic.bytes));
        let key = source.id();
        let shown = self.rows[i].pictures.0.entry(id).or_default();
        if shown.made_of == Some(key) && shown.image.is_none() {
            return None;
        }
        if shown.made_of != Some(key) && shown.work.is_none() {
            let svg = cx.svg_renderer();
            let decode = cx.background_spawn(async move { source.to_image_data(svg).ok() });
            // The row owns the task, so it still exists when the picture is ready.
            shown.work = Some(cx.spawn(async move |this, cx| {
                let image = decode.await;
                let _ = this.update(cx, |s, cx| {
                    let Row { pictures, .. } = &mut s.rows[i];
                    let shown = pictures.0.entry(id).or_default();
                    shown.work = None;
                    shown.made_of = Some(key);
                    drop_image(std::mem::replace(&mut shown.image, image), cx);
                    cx.notify();
                });
            }));
        }
        let (width, height) = (px(pic.width), px(pic.height));
        Some(match shown.image.clone() {
            Some(image) => img(image).w(width).h(height).into_any_element(),
            None => div().w(width).h(height).into_any_element(),
        })
    }
}

fn raster(n: &Node) -> Option<Picture> {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use std::io::Cursor;
    let src = prop(n, "src");
    if src.len() > 128 * 1024 {
        return None;
    }
    let (mime, body) = src.split_once(',')?;
    let (kind, format) = match mime {
        "data:image/png;base64" => (image::ImageFormat::Png, ImageFormat::Png),
        "data:image/jpeg;base64" => (image::ImageFormat::Jpeg, ImageFormat::Jpeg),
        _ => return None,
    };
    let bytes = STANDARD.decode(body).ok()?;
    if image::guess_format(&bytes).ok()? != kind {
        return None;
    }
    let mut reader = image::ImageReader::with_format(Cursor::new(&bytes), kind);
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(8 << 20);
    limits.max_image_width = Some(1024);
    limits.max_image_height = Some(1024);
    reader.limits(limits);
    let (w, h) = reader.into_dimensions().ok()?;
    if !(1..=1024).contains(&w) || !(1..=1024).contains(&h) || w * h > 512 * 512 {
        return None;
    }
    let (w, h) = (w as f32, h as f32);
    let scale = (384. / w).min(240. / h).min(1.);
    let width = dimension(n, "width", w * scale, 384.);
    let height = dimension(n, "height", h * width / w, 240.);
    Some(Picture { bytes, width, height, format })
}

fn dimension(n: &Node, key: &str, default: f32, max: f32) -> f32 {
    n.props
        .get(key)
        .or_else(|| n.props.get("style")?.get(key))
        .and_then(|v| v.as_f64().map(|v| v as f32).or_else(|| v.as_str()?.trim_end_matches("px").parse().ok()))
        .filter(|v| v.is_finite())
        .unwrap_or(default)
        .clamp(1., max)
}

fn scalar(v: &str) -> Option<f32> {
    v.parse::<f32>().ok().filter(|n| n.abs() <= 8192.)
}

fn paint(v: &str, ink: u32) -> Option<String> {
    match v {
        "none" | "transparent" | "white" | "black" | "red" | "green" | "blue" => Some(v.to_owned()),
        "currentColor" => Some(format!("#{ink:06x}")),
        _ => {
            let hex = v.strip_prefix('#')?;
            (matches!(hex.len(), 3 | 4 | 6 | 8) && hex.bytes().all(|b| b.is_ascii_hexdigit())).then(|| v.to_owned())
        }
    }
}

fn shape(n: &Node, xml: &mut String, ink: u32, left: &mut usize) -> Option<()> {
    *left = left.checked_sub(1)?;
    let tag = n.tag.as_str();
    if !matches!(tag, "g" | "line" | "rect" | "circle" | "ellipse" | "polygon" | "polyline" | "path" | "svg") {
        return None;
    }
    if tag != "svg" {
        write!(xml, "<{tag}").ok()?;
    }
    for (key, value) in &n.props {
        let attr = match key.as_str() {
            "width" | "height" if tag == "svg" => continue,
            "x" | "y" | "x1" | "x2" | "y1" | "y2" | "cx" | "cy" | "rx" | "ry" | "r" | "width" | "height"
            | "opacity" | "fill" | "stroke" | "d" | "points" => key,
            "strokeWidth" => "stroke-width",
            _ => continue,
        };
        let raw = if let Some(s) = value.as_str() { s.to_owned() } else { value.as_number()?.to_string() };
        let text = match attr {
            "stroke" | "fill" => paint(&raw, ink)?,
            "d" | "points" => {
                if raw.len() > 4096 || !raw.bytes().all(|b| b"0123456789.,-+ MmLlHhVvQqTtCcSsAaZz".contains(&b)) {
                    return None;
                }
                for number in raw.split(|c: char| !c.is_ascii_digit() && c != '.').filter(|v| !v.is_empty()) {
                    scalar(number)?;
                }
                raw
            }
            _ => scalar(&raw)?.to_string(),
        };
        write!(xml, " {attr}=\"{text}\"").ok()?;
    }
    if xml.len() > 16384 {
        return None;
    }
    xml.push('>');
    for child in &n.children {
        if child.tag == "svg" {
            return None;
        }
        shape(child, xml, ink, left)?;
    }
    write!(xml, "</{tag}>").ok()
}

fn svg(n: &Node, ink: u32) -> Option<Picture> {
    if n.tag != "svg" {
        return None;
    }
    let width = dimension(n, "width", 24., 384.);
    let height = dimension(n, "height", 24., 240.);
    let mut xml = format!("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width}\" height=\"{height}\"");
    let view = prop(n, "viewBox");
    if !view.is_empty() {
        let mut nums = view.split(|c: char| c == ',' || c.is_ascii_whitespace()).filter(|v| !v.is_empty());
        let mut next = || scalar(nums.next()?);
        let (x, y, w, h) = (next()?, next()?, next()?, next()?);
        if w < 1. || h < 1. || nums.next().is_some() {
            return None;
        }
        write!(xml, " viewBox=\"{x} {y} {w} {h}\"").ok()?;
    }
    if !n.props.contains_key("fill") {
        write!(xml, " fill=\"#{ink:06x}\"").ok()?;
    }
    shape(n, &mut xml, ink, &mut 128)?;
    Some(Picture { bytes: xml.into_bytes(), width, height, format: ImageFormat::Svg })
}

#[cfg(test)]
mod tests {
    use super::{svg, trim};
    use hermes_plugin_host::Node;
    use serde_json::{Value, json};

    fn node(tag: &str, props: Value) -> Node {
        let mut node = Node { id: 1, tag: tag.into(), children: vec![], props: Default::default() };
        node.props = props.as_object().unwrap().clone();
        node
    }

    #[test]
    fn svg_is_rebuilt_from_shapes_and_bounded_numbers() {
        let mut root =
            node("svg", json!({"viewBox":"0 0 40 20","height":40,"width":80,"stroke":"currentColor","onload":"x"}));
        root.children.push(node("path", json!({"d":"M2 8 L4 3","fill":"#ab3","href":"file:///bad"})));
        let image = svg(&root, 0x765432).unwrap();
        assert_eq!((image.width, image.height), (80., 40.));
        let xml = String::from_utf8(image.bytes).unwrap();
        for forbidden in ["href", "file:", "onload"] {
            assert!(!xml.contains(forbidden))
        }
        assert!(xml.contains("#765432"));
        assert!(xml.contains("M2 8 L4 3"));
        for child in [
            node("path", json!({"d":"M0 0\" onload=\"alert()"})),
            node("rect", json!({"fill":"url(http://x)"})),
            node("image", json!({})),
            node("script", json!({})),
            node("foreignObject", json!({})),
            node("circle", json!({"r":"NaN"})),
            node("path", json!({"d":"M1e100 0"})),
        ] {
            root.children = vec![child];
            assert!(svg(&root, 0).is_none())
        }
    }

    #[test]
    fn a_frame_has_one_shared_picture_budget() {
        let mut root = node("root", json!({}));
        for _ in 0..50 {
            root.children.push(node("svg", json!({})))
        }
        trim(&mut root, &mut 12);
        assert_eq!(root.children.iter().filter(|n| n.tag == "svg").count(), 12);
    }
}

#[cfg(test)]
mod image_tests {
    use super::raster;
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use hermes_plugin_host::Node;
    use std::io::Cursor;

    #[test]
    fn only_bounded_embedded_pictures_of_the_declared_type() {
        let picture = |src: String| {
            let mut props = serde_json::Map::new();
            props.insert("src".into(), src.into());
            raster(&Node { id: 1, tag: "img".into(), children: vec![], props })
        };
        for url in [
            "file:///etc/hosts",
            "https://example.org/a",
            "data:image/svg+xml;base64,AA==",
            "data:image/png;base64,notvalid",
            "../picture.png",
        ] {
            assert!(picture(url.to_owned()).is_none());
        }
        for (mime, fmt) in [("png", image::ImageFormat::Png), ("jpeg", image::ImageFormat::Jpeg)] {
            let encode = |w| {
                let mut out = Cursor::new(Vec::new());
                image::RgbImage::new(w, 4).write_to(&mut out, fmt).unwrap();
                STANDARD.encode(out.into_inner())
            };
            let data = encode(6);
            let pic = picture(format!("data:image/{mime};base64,{data}")).unwrap();
            assert_eq!((pic.width, pic.height), (6., 4.));
            let wrong = if mime == "png" { "jpeg" } else { "png" };
            assert!(picture(format!("data:image/{wrong};base64,{data}")).is_none());
            assert!(picture(format!("data:image/{mime};base64,{}", encode(2048))).is_none());
            assert!(picture(format!("data:image/{mime};base64,{data}{}", "A".repeat(200000))).is_none());
        }
    }
}
