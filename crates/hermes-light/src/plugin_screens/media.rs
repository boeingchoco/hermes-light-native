//! Pictures in the page of a plugin. An image loader never gets a path, an address or a document of a plugin: it
//! gets the bytes of a checked PNG or JPEG, or the SVG that `shapes` has written.
use super::{
    Row, Screens,
    draw::prop,
    shapes,
    style::{Scene, num},
};
use gpui_kit::{App, AppContext as _, Context, Hsla, Image, ImageFormat, RenderImage, Task};
use hermes_plugin_host::Node;
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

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
    points: f32,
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
    /// In points, for the limit on all pictures of a plugin.
    area: f32,
}

impl Pictures {
    /// Drops the pictures of elements that are gone.
    pub(super) fn trim(&mut self, alive: &HashSet<u32>, cx: &mut App) {
        for (_, shown) in self.0.extract_if(|id, _| !alive.contains(id)) {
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

/// Of all pictures of one plugin, in points. One of them takes 16 bytes.
const AREA: f32 = 1_500_000.;

/// What there is to show of a picture.
pub(super) enum Stage {
    Ready(Arc<RenderImage>),
    /// It is being decoded for the first time.
    Soon,
    Broken,
    /// The plugin shows too many of them.
    Large,
}

impl Screens {
    /// A picture is decoded beside the window's thread, one at a time per element. Until then the one before stays.
    fn picture(&mut self, i: usize, id: u32, source: Image, area: f32, cx: &mut Context<Self>) -> Stage {
        let key = source.id();
        let all = &mut self.rows[i].pictures.0;
        let others: f32 = all.iter().filter(|(other, _)| **other != id).map(|(_, shown)| shown.area).sum();
        if others + area > AREA {
            return Stage::Large;
        }
        let shown = all.entry(id).or_default();
        shown.area = area;
        if shown.made_of == Some(key) && shown.image.is_none() {
            return Stage::Broken;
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
        shown.image.clone().map_or(Stage::Soon, Stage::Ready)
    }

    /// An `img` of the plugin, in the size its data has.
    pub(super) fn raster(&mut self, i: usize, n: &Node, cx: &mut Context<Self>) -> (Stage, f32, f32) {
        let Some(pic) = raster(n) else { return (Stage::Broken, 0., 0.) };
        // A point of the window has four of a picture that `shapes` wrote.
        let stage = self.picture(i, n.id, Image::from_bytes(pic.format, pic.bytes), pic.points / 4., cx);
        (stage, pic.width, pic.height)
    }

    /// The shapes of an `svg` for a place of this size.
    pub(super) fn shapes(
        &mut self,
        i: usize,
        n: &Node,
        scene: &Scene,
        ink: Hsla,
        size: (f32, f32),
        cx: &mut Context<Self>,
    ) -> Stage {
        let family = gpui_kit::component::Theme::global(cx).font_family.clone();
        match shapes::svg(&mut self.rows[i].kept, scene, n, ink, &family, size) {
            Some(xml) => {
                let area = (size.0 * size.1).min(shapes::AREA);
                self.picture(i, n.id, Image::from_bytes(ImageFormat::Svg, xml), area, cx)
            }
            None => Stage::Large,
        }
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
    let points = w * h;
    let scale = (384. / w).min(240. / h).min(1.);
    let width = dimension(n, "width", w * scale, 384.);
    let height = dimension(n, "height", h * width / w, 240.);
    Some(Picture { bytes, width, height, format, points })
}

fn dimension(n: &Node, key: &str, default: f32, max: f32) -> f32 {
    n.props
        .get(key)
        .or_else(|| n.props.get("style")?.get(key))
        .and_then(|v| v.as_f64().map(|v| v as f32).or_else(|| num(v.as_str()?.trim_end_matches("px"))))
        .filter(|v| v.is_finite())
        .unwrap_or(default)
        .clamp(1., max)
}

#[cfg(test)]
mod tests {
    use super::{raster, trim};
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use hermes_plugin_host::Node;
    use std::io::Cursor;

    #[test]
    fn a_frame_has_one_shared_picture_budget() {
        let mut root = Node { id: 1, tag: "root".into(), look: None, children: vec![], props: Default::default() };
        for _ in 0..50 {
            root.children.push(Node {
                id: 1,
                tag: "svg".into(),
                look: None,
                children: vec![],
                props: Default::default(),
            })
        }
        trim(&mut root, &mut 12);
        assert_eq!(root.children.iter().filter(|n| n.tag == "svg").count(), 12);
    }

    #[test]
    fn only_bounded_embedded_pictures_of_the_declared_type() {
        let picture = |src: String| {
            let mut props = serde_json::Map::new();
            props.insert("src".into(), src.into());
            raster(&Node { id: 1, tag: "img".into(), look: None, children: vec![], props })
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
