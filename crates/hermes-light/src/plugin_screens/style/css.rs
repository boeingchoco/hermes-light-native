//! One declaration of a style sheet, whichever way it came.
use super::parts::{Len, call, length, split, words};
use super::{Case, Columns, Scene, Style, Tone, Track, color};
use gpui_kit::{
    AbsoluteLength, AlignContent, AlignItems, BorderStyle, BoxShadow, CursorStyle, Display, Fill, FlexDirection,
    FlexWrap, FontStyle, FontWeight, Hsla, JustifyContent, Length, Overflow, Position, Styled, TextAlign,
    linear_color_stop, linear_gradient, point, px, relative, rems,
};

const EDGES: [&str; 4] = ["Top", "Right", "Bottom", "Left"];

/// A number without a unit is a number here and not a count of pixels.
pub fn is_plain(name: &str) -> bool {
    matches!(
        name,
        "opacity" | "flex" | "flexGrow" | "flexShrink" | "fontWeight" | "lineHeight" | "order" | "aspectRatio"
    ) || name.contains("LineClamp")
        || name.starts_with("gridColumn")
        || name.starts_with("gridRow")
}

/// The edges a name such as `paddingInline` or `marginTop` speaks of.
fn edges(rest: &str) -> Option<[bool; 4]> {
    Some(match rest {
        "" => [true; 4],
        "Inline" => [false, true, false, true],
        "Block" => [true, false, true, false],
        "InlineStart" => [false, false, false, true],
        "InlineEnd" => [false, true, false, false],
        "BlockStart" => [true, false, false, false],
        "BlockEnd" => [false, false, true, false],
        _ => {
            let at = EDGES.iter().position(|edge| *edge == rest)?;
            let mut out = [false; 4];
            out[at] = true;
            out
        }
    })
}
/// One to four values for four edges or corners.
fn four<T: Copy>(all: &[T]) -> Option<[T; 4]> {
    Some(match *all {
        [a] => [a; 4],
        [a, b] => [a, b, a, b],
        [a, b, c] => [a, b, c, b],
        [a, b, c, d] => [a, b, c, d],
        _ => return None,
    })
}

pub fn declare(out: &mut Style, name: &str, value: &str, scene: &Scene) {
    // Nothing here fails: a value that cannot be read leaves what was there before.
    let _ = apply(out, name, value.trim(), scene);
}

fn apply(out: &mut Style, name: &str, value: &str, scene: &Scene) -> Option<()> {
    let room = scene.room;
    let len = |text: &str| length(text, room);
    let ink = |text: &str| color(text, Tone::Ink, &scene.tk);
    let number = || value.parse::<f32>().ok().filter(|n| n.is_finite());
    if let Some(rest) = name.strip_prefix("padding").or_else(|| name.strip_prefix("margin")) {
        return spacing(out, name.starts_with('p'), edges(rest)?, value, scene);
    }
    if let Some(rest) = name.strip_prefix("border") {
        return border(out, rest, value, scene);
    }
    let base = &mut out.base;
    match name {
        "fill" => out.shape.push(("fill", value.into())),
        "stroke" => out.shape.push(("stroke", value.into())),
        "strokeWidth" => out.shape.push(("strokeWidth", value.into())),
        "strokeDasharray" => out.shape.push(("strokeDasharray", value.into())),
        "strokeDashoffset" => out.shape.push(("strokeDashoffset", value.into())),
        "strokeLinecap" => out.shape.push(("strokeLinecap", value.into())),
        "display" => {
            base.display = Some(match value {
                "none" => Display::None,
                "flex" | "inline-flex" => Display::Flex,
                "grid" | "inline-grid" => Display::Grid,
                _ => Display::Block,
            });
            out.inline = Some(value.starts_with("inline"));
        }
        "visibility" if value == "hidden" => base.opacity = Some(0.),
        "flexDirection" => {
            base.flex_direction = Some(match value {
                "column" => FlexDirection::Column,
                "column-reverse" => FlexDirection::ColumnReverse,
                "row-reverse" => FlexDirection::RowReverse,
                _ => FlexDirection::Row,
            })
        }
        "flexWrap" => {
            base.flex_wrap = Some(match value {
                "wrap" => FlexWrap::Wrap,
                "wrap-reverse" => FlexWrap::WrapReverse,
                _ => FlexWrap::NoWrap,
            })
        }
        "flexFlow" => {
            for word in words(value) {
                apply(out, if word.contains("wrap") { "flexWrap" } else { "flexDirection" }, word, scene);
            }
        }
        "flex" => {
            let (grow, shrink, basis) = match value {
                "none" => (0., 0., Length::Auto),
                "auto" => (1., 1., Length::Auto),
                "initial" => (0., 1., Length::Auto),
                _ => {
                    let bits = words(value);
                    let plain = |at: usize| bits.get(at).and_then(|b| b.parse::<f32>().ok());
                    let basis = bits.iter().skip(1).find(|b| b.parse::<f32>().is_err() || **b == "0" && bits.len() > 2);
                    let basis = basis.map(|b| len(b)).filter(|l| *l != Some(Len::default()));
                    let basis = basis.map(|l| side(l, scene)).unwrap_or(relative(0.).into());
                    match (plain(0), bits.first()) {
                        (Some(grow), _) => (grow, plain(1).unwrap_or(1.), basis),
                        (None, Some(width)) => (1., 1., len(width)?.definite(room).into()),
                        _ => return None,
                    }
                }
            };
            base.flex_grow = Some(grow.clamp(0., 1000.));
            base.flex_shrink = Some(shrink.clamp(0., 1000.));
            base.flex_basis = Some(basis);
        }
        "flexGrow" => base.flex_grow = Some(number()?.clamp(0., 1000.)),
        "flexShrink" => base.flex_shrink = Some(number()?.clamp(0., 1000.)),
        "flexBasis" => base.flex_basis = Some(side(len(value), scene)),
        "alignItems" => base.align_items = Some(align(value)?),
        "alignSelf" => base.align_self = Some(align(value)?),
        "justifySelf" => base.align_self = Some(align(value)?),
        "alignContent" => base.align_content = Some(spread(value)?),
        "justifyContent" => base.justify_content = Some(spread(value)?),
        "placeItems" | "placeContent" => {
            let bits = words(value);
            let (down, across) = (*bits.first()?, *bits.last()?);
            base.align_items = align(down);
            base.justify_content = spread(across);
        }
        "gap" | "gridGap" | "rowGap" | "columnGap" => {
            let bits = words(value).into_iter().map(len).collect::<Option<Vec<_>>>()?;
            let (row, column) = (*bits.first()?, *bits.last()?);
            if row.is_negative() || column.is_negative() {
                return None;
            }
            if name != "columnGap" {
                base.gap.height = Some(row.definite(room));
            }
            if name != "rowGap" {
                base.gap.width = Some(column.definite(room));
            }
        }
        // Not a property of its own: the space between the children of a block, from `space-y-2`.
        "betweenRows" => out.between[1] = Some(len(value)?),
        "betweenColumns" => out.between[0] = Some(len(value)?),
        "width" | "inlineSize" => base.size.width = Some(extent(value, scene)?),
        "height" | "blockSize" => base.size.height = Some(extent(value, scene)?),
        "minWidth" => base.min_size.width = Some(extent(value, scene)?),
        "minHeight" => base.min_size.height = Some(extent(value, scene)?),
        "maxWidth" if value != "none" => base.max_size.width = Some(extent(value, scene)?),
        "maxHeight" if value != "none" => base.max_size.height = Some(extent(value, scene)?),
        "maxWidth" => base.max_size.width = None,
        "maxHeight" => base.max_size.height = None,
        "aspectRatio" => {
            let mut bits = value.trim_start_matches("auto").split('/').map(|n| n.trim().parse::<f32>().ok());
            let (w, h) = (bits.next()??, bits.next().unwrap_or(Some(1.))?);
            base.aspect_ratio = Some(w / h).filter(|r| r.is_finite() && (0.01..=100.).contains(r));
        }
        "gridTemplateColumns" => tracks(out, value, scene)?,
        "gridColumn" | "gridColumnEnd" => {
            out.span = Some(if value.contains("-1") {
                0
            } else {
                value.split_once("span")?.1.trim().split(' ').next()?.parse::<u16>().ok()?.clamp(1, 24)
            })
        }
        "color" => {
            let color = ink(value)?;
            base.text.color = Some(color);
            out.ink = Some(color);
        }
        "background" | "backgroundColor" | "backgroundImage" => base.background = Some(fill(value, scene)?),
        "opacity" => {
            let share = value.strip_suffix('%').and_then(|n| n.parse::<f32>().ok()).map(|n| n / 100.);
            base.opacity = Some(share.or_else(number)?.clamp(0., 1.))
        }
        "overflow" | "overflowX" | "overflowY" => {
            let bits = words(value);
            for (axis, word) in [(0, *bits.first()?), (1, *bits.last()?)] {
                if (axis == 0 && name == "overflowY") || (axis == 1 && name == "overflowX") {
                    continue;
                }
                out.scroll[axis] = matches!(word, "auto" | "scroll" | "overlay");
                let overflow = if word == "visible" { Overflow::Visible } else { Overflow::Hidden };
                if axis == 0 { base.overflow.x = Some(overflow) } else { base.overflow.y = Some(overflow) }
            }
        }
        "position" => {
            base.position = match value {
                "absolute" | "fixed" => Some(Position::Absolute),
                _ => Some(Position::Relative),
            }
        }
        "inset" | "insetInline" | "insetBlock" | "top" | "right" | "bottom" | "left" => {
            let which = match name {
                "inset" => [true; 4],
                "insetInline" => [false, true, false, true],
                "insetBlock" => [true, false, true, false],
                _ => edges(&format!("{}{}", name[..1].to_ascii_uppercase(), &name[1..]))?,
            };
            let all = words(value).into_iter().map(|w| Some(side(Some(len(w)?), scene))).collect::<Option<Vec<_>>>();
            let values = if value == "auto" { [Length::Auto; 4] } else { four(&all?)? };
            let edge = |at: usize, old: Option<Length>| if which[at] { Some(values[at]) } else { old };
            base.inset.top = edge(0, base.inset.top);
            base.inset.right = edge(1, base.inset.right);
            base.inset.bottom = edge(2, base.inset.bottom);
            base.inset.left = edge(3, base.inset.left);
        }
        "fontSize" => {
            // The class `text-sm` brings the height of its lines along.
            let (size, leading) = value.split_once('/').unwrap_or((value, ""));
            base.text.font_size = Some(text_size(size, scene)?);
            apply(out, "lineHeight", leading, scene);
        }
        "fontWeight" => base.text.font_weight = Some(weight(value)?),
        "fontStyle" => {
            base.text.font_style = Some(if value == "normal" { FontStyle::Normal } else { FontStyle::Italic })
        }
        "fontFamily" => out.mono = Some(is_mono(value)),
        "font" => {
            // `600 13px/1.4 var(--font-mono)`: what follows the size is the name.
            for word in words(value) {
                let (size, leading) = word.split_once('/').unwrap_or((word, ""));
                if let Some(size) = text_size(size, scene) {
                    out.base.text.font_size = Some(size);
                    apply(out, "lineHeight", leading, scene);
                } else if word == "italic" {
                    out.italic_text();
                } else if let Some(weight) = weight(word) {
                    out.base.text.font_weight = Some(weight);
                }
            }
            out.mono = Some(is_mono(value));
        }
        "lineHeight" => {
            base.text.line_height = Some(match number() {
                Some(n) => relative(n.clamp(0.8, 4.)),
                None if value == "normal" => relative(1.45),
                None => {
                    let l = len(value)?;
                    if l.share != 0. { relative(l.share.clamp(0.8, 4.)) } else { l.definite(room) }
                }
            })
        }
        "textAlign" => {
            base.text.text_align = Some(match value {
                "center" => TextAlign::Center,
                "right" | "end" => TextAlign::Right,
                _ => TextAlign::Left,
            })
        }
        "textDecoration" | "textDecorationLine" => {
            let style = std::mem::take(out);
            *out = match value {
                _ if value.contains("underline") => style.underline(),
                _ if value.contains("line-through") => style.line_through(),
                _ => style.text_decoration_none(),
            };
        }
        "textTransform" => {
            out.case = match value {
                "uppercase" => Some(Case::Upper),
                "lowercase" => Some(Case::Lower),
                "capitalize" => Some(Case::Title),
                _ => None,
            }
        }
        "textOverflow" if value == "ellipsis" => *out = std::mem::take(out).text_ellipsis(),
        "whiteSpace" => {
            out.pre = Some(value.starts_with("pre") || value == "break-spaces");
            let style = std::mem::take(out);
            *out =
                if matches!(value, "nowrap" | "pre") { style.whitespace_nowrap() } else { style.whitespace_normal() };
        }
        "WebkitLineClamp" | "lineClamp" => {
            *out = std::mem::take(out).line_clamp(value.parse::<usize>().ok()?.clamp(1, 100)).text_ellipsis()
        }
        "boxShadow" => base.box_shadow = Some(shadow(value, scene)?),
        "cursor" => {
            base.mouse_cursor = match value {
                "pointer" => Some(CursorStyle::PointingHand),
                "text" => Some(CursorStyle::IBeam),
                "not-allowed" => Some(CursorStyle::OperationNotAllowed),
                "grab" => Some(CursorStyle::OpenHand),
                "col-resize" | "ew-resize" => Some(CursorStyle::ResizeLeftRight),
                _ => Some(CursorStyle::Arrow),
            }
        }
        "animation" | "animationName" => out.spin = value.contains("spin") || value.contains("rotate"),
        _ => return None,
    }
    Some(())
}

impl Style {
    fn italic_text(&mut self) {
        self.base.text.font_style = Some(FontStyle::Italic);
    }
}

fn is_mono(value: &str) -> bool {
    let value = value.to_ascii_lowercase();
    ["mono", "consolas", "courier", "menlo"].iter().any(|name| value.contains(name))
}

fn side(len: Option<Len>, scene: &Scene) -> Length {
    len.map_or(Length::Auto, |l| l.definite(scene.room).into())
}
/// A width or height. The words for the size of the content all come to `auto`.
fn extent(value: &str, scene: &Scene) -> Option<Length> {
    if matches!(value, "auto" | "max-content" | "min-content" | "fit-content" | "initial" | "none") {
        return Some(Length::Auto);
    }
    length(value, scene.room).filter(|l| !l.is_negative()).map(|l| l.definite(scene.room).into())
}

fn spacing(out: &mut Style, padding: bool, which: [bool; 4], value: &str, scene: &Scene) -> Option<()> {
    let read = |word: &str| match word {
        "auto" if !padding => Some(None),
        _ => length(word, scene.room).filter(|l| !padding || !l.is_negative()).map(Some),
    };
    let values = four(&words(value).into_iter().map(read).collect::<Option<Vec<_>>>()?)?;
    // Two values of `paddingInline` are its start and its end.
    let values =
        if which == [false, true, false, true] { [values[0], values[1], values[0], values[0]] } else { values };
    for at in 0..4 {
        if !which[at] {
            continue;
        }
        if padding {
            let value = values[at].map(|l| l.definite(scene.room));
            let all = &mut out.base.padding;
            *[&mut all.top, &mut all.right, &mut all.bottom, &mut all.left][at] = value;
        } else {
            let all = &mut out.base.margin;
            *[&mut all.top, &mut all.right, &mut all.bottom, &mut all.left][at] = Some(side(values[at], scene));
        }
    }
    Some(())
}

fn border(out: &mut Style, rest: &str, value: &str, scene: &Scene) -> Option<()> {
    if rest.ends_with("Radius") {
        let read = |word: &str| length(word, scene.room).filter(|l| !l.is_negative()).map(|l| l.absolute(scene.room));
        // A share of the size, as in `50%`, means round here.
        let round = |word: &&str| word.ends_with('%');
        let all = words(value.split('/').next()?);
        let values = if all.iter().any(round) && !value.starts_with("0%") {
            [AbsoluteLength::from(px(9999.)); 4]
        } else {
            four(&all.into_iter().map(read).collect::<Option<Vec<_>>>()?)?
        };
        let which = match rest.trim_end_matches("Radius") {
            "" => [true; 4],
            "TopLeft" => [true, false, false, false],
            "TopRight" => [false, true, false, false],
            "BottomRight" => [false, false, true, false],
            "BottomLeft" => [false, false, false, true],
            _ => return None,
        };
        let all = &mut out.base.corner_radii;
        let slots = [&mut all.top_left, &mut all.top_right, &mut all.bottom_right, &mut all.bottom_left];
        for (at, slot) in slots.into_iter().enumerate().filter(|(at, _)| which[*at]) {
            *slot = Some(values[at]);
        }
        return Some(());
    }
    let (edge, part) = ["Width", "Style", "Color"]
        .iter()
        .find_map(|part| Some((rest.strip_suffix(part)?, *part)))
        .unwrap_or((rest, ""));
    let which = edges(edge)?;
    let mut widths = None;
    let mut style = None;
    let mut ink = None;
    match part {
        "Width" => {
            let read = |w: &str| length(w, scene.room).filter(|l| !l.is_negative()).map(|l| l.absolute(scene.room));
            widths = Some(four(&words(value).into_iter().map(read).collect::<Option<Vec<_>>>()?)?);
        }
        "Style" => style = Some(value),
        "Color" => ink = color(value, Tone::Ink, &scene.tk),
        _ => {
            let mut width = AbsoluteLength::from(px(0.));
            for word in words(value) {
                if let Some(l) = length(word, scene.room) {
                    width = l.absolute(scene.room);
                } else if matches!(word, "none" | "hidden" | "solid" | "dashed" | "dotted" | "double") {
                    style = Some(word);
                    if !matches!(word, "none" | "hidden") && width == px(0.).into() {
                        width = px(1.).into();
                    }
                } else {
                    ink = color(word, Tone::Ink, &scene.tk);
                }
            }
            widths = Some([width; 4]);
        }
    }
    if matches!(style, Some("none" | "hidden")) {
        widths = Some([px(0.).into(); 4]);
    }
    if let Some(widths) = widths {
        let all = &mut out.base.border_widths;
        let slots = [&mut all.top, &mut all.right, &mut all.bottom, &mut all.left];
        for (at, slot) in slots.into_iter().enumerate().filter(|(at, _)| which[*at]) {
            *slot = Some(widths[at]);
        }
    }
    if let Some("dashed" | "dotted") = style {
        out.base.border_style = Some(BorderStyle::Dashed);
    }
    // The layout has one colour for all edges.
    if ink.is_some() {
        out.base.border_color = ink;
    }
    Some(())
}

fn text_size(value: &str, scene: &Scene) -> Option<AbsoluteLength> {
    let size = match value {
        "xx-small" => 0.5625,
        "x-small" => 0.625,
        "small" | "smaller" => 0.8125,
        "medium" => 1.,
        "large" | "larger" => 1.125,
        "x-large" => 1.5,
        "xx-large" => 2.,
        _ => {
            let len = length(value, scene.room)?;
            let share = len.share * 0.8125;
            if share != 0. { share } else { len.pixels(scene.room) / scene.room.rem }
        }
    };
    // Letters that nobody can read help nobody. The sizes follow the text size of the app.
    Some(rems(size.clamp(0.625, 6.)).into())
}

fn weight(value: &str) -> Option<FontWeight> {
    Some(match value {
        "normal" => FontWeight::NORMAL,
        "bold" | "bolder" => FontWeight::BOLD,
        "lighter" => FontWeight::LIGHT,
        _ => FontWeight(value.parse::<f32>().ok().filter(|w| (100. ..=900.).contains(w))?),
    })
}

fn align(value: &str) -> Option<AlignItems> {
    Some(match value.trim_start_matches("safe ") {
        "center" => AlignItems::Center,
        "start" | "flex-start" | "left" | "self-start" => AlignItems::FlexStart,
        "end" | "flex-end" | "right" | "self-end" => AlignItems::FlexEnd,
        "baseline" | "first baseline" => AlignItems::Baseline,
        "stretch" | "normal" => AlignItems::Stretch,
        _ => return None,
    })
}
fn spread(value: &str) -> Option<JustifyContent> {
    Some(match value.trim_start_matches("safe ") {
        "center" => AlignContent::Center,
        "start" | "flex-start" | "left" | "normal" => AlignContent::FlexStart,
        "end" | "flex-end" | "right" => AlignContent::FlexEnd,
        "stretch" => AlignContent::Stretch,
        "space-between" => AlignContent::SpaceBetween,
        "space-around" => AlignContent::SpaceAround,
        "space-evenly" => AlignContent::SpaceEvenly,
        _ => return None,
    })
}

/// The template of a grid. Equal columns go to the layout, all others are kept for the code that draws.
fn tracks(out: &mut Style, value: &str, scene: &Scene) -> Option<()> {
    let one = |word: &str| -> Option<Track> {
        let word = match call(word) {
            Some(("minmax", inner)) => {
                let parts = split(inner, ',');
                let high = parts.get(1)?.trim();
                // `minmax(120px, auto)` starts with its lower bound.
                if matches!(high, "auto" | "max-content" | "min-content") { parts[0].trim() } else { high }
            }
            Some(("fit-content", _)) => "auto",
            _ => word,
        };
        if let Some(share) = word.strip_suffix("fr") {
            return share.parse::<f32>().ok().filter(|n| (0.01..=100.).contains(n)).map(Track::Share);
        }
        match length(word, scene.room) {
            Some(l) if l.share != 0. => Some(Track::Share(l.share.clamp(0.01, 10.) * 10.)),
            Some(l) => Some(Track::Fixed(l)),
            None => matches!(word, "auto" | "max-content" | "min-content").then_some(Track::Fit),
        }
    };
    let mut all = Vec::new();
    for word in words(value) {
        let Some(("repeat", inner)) = call(word) else {
            all.push(one(word)?);
            continue;
        };
        let (count, body) = inner.split_once(',')?;
        if let Ok(count) = count.trim().parse::<usize>() {
            let body = words(body).into_iter().map(one).collect::<Option<Vec<_>>>()?;
            for _ in 0..count.min(24) {
                all.extend(&body);
            }
        } else {
            let least = split(call(body)?.1, ',').first().and_then(|low| length(low, scene.room))?;
            out.columns = Some(Columns::Fill(least));
            out.tracks.clear();
            return Some(());
        }
    }
    if all.is_empty() || all.len() > 48 {
        return None;
    }
    let equal = all.iter().all(|t| matches!(t, Track::Share(_)) && *t == all[0]);
    out.columns = equal.then_some(Columns::Equal(all.len() as u16));
    out.tracks = if equal { Vec::new() } else { all };
    Some(())
}

fn fill(value: &str, scene: &Scene) -> Option<Fill> {
    // Of several layers the last one is the ground.
    let layer = split(value, ',').pop()?.trim();
    let paint = |text: &str| color(text, Tone::Fill, &scene.tk);
    if value == "none" {
        return Some(gpui_kit::transparent_black().into());
    }
    if let Some((name, inner)) = call(value).filter(|(name, _)| name.ends_with("gradient")) {
        let mut parts = split(inner, ',');
        let angle = match parts.first()?.trim() {
            "to right" => Some(90.),
            "to left" => Some(270.),
            "to top" => Some(0.),
            "to bottom" => Some(180.),
            "to bottom right" | "to right bottom" => Some(135.),
            "to top right" | "to right top" => Some(45.),
            first => first.strip_suffix("deg").and_then(|n| n.parse::<f32>().ok()),
        };
        if angle.is_some() {
            parts.remove(0);
        }
        let stops: Vec<Hsla> = parts.iter().filter_map(|part| paint(words(part).first()?)).collect();
        let (first, last) = (*stops.first()?, *stops.last()?);
        if name != "linear-gradient" {
            return Some(last.into());
        }
        let angle = angle.unwrap_or(180.).rem_euclid(360.);
        return Some(linear_gradient(angle, linear_color_stop(first, 0.), linear_color_stop(last, 1.)).into());
    }
    let ink = paint(value).or_else(|| paint(layer)).or_else(|| words(layer).into_iter().find_map(paint))?;
    Some(ink.into())
}

fn shadow(value: &str, scene: &Scene) -> Option<Vec<BoxShadow>> {
    if value == "none" {
        return Some(Vec::new());
    }
    let one = |layer: &str| {
        let bits = words(layer);
        if bits.contains(&"inset") {
            return None;
        }
        let sizes: Vec<f32> = bits.iter().filter_map(|b| Some(length(b, scene.room)?.pixels(scene.room))).collect();
        let ink = bits.iter().filter(|b| length(b, scene.room).is_none()).find_map(|b| color(b, Tone::Fill, &scene.tk));
        let at = |n: usize| px(sizes.get(n).copied().unwrap_or(0.).clamp(-64., 64.));
        (sizes.len() >= 2).then(|| BoxShadow {
            color: ink.unwrap_or(scene.tk.scrim),
            offset: point(at(0), at(1)),
            blur_radius: at(2).max(px(0.)),
            spread_radius: at(3),
            inset: false,
        })
    };
    Some(split(value, ',').into_iter().take(4).filter_map(one).collect())
}
