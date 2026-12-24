//! The utility classes of the desktop app, family by family. Each comes to the declarations it stands for.
use super::{Scene, color::shade};

type Declaration = (&'static str, String);

/// What the classes declare, in the order in which it counts: wide forms before narrow ones, and a rule for a wide
/// window after the general one. `true` marks what only holds under the pointer.
pub fn declarations(classes: &str, scene: &Scene) -> Vec<(&'static str, String, bool)> {
    let mut all = Vec::new();
    for word in classes.split_ascii_whitespace().take(200) {
        let mut parts = super::parts::split(word, ':');
        let name = parts.pop().unwrap_or_default().trim_matches('!');
        let mut hover = false;
        let mut rank = 0;
        let holds = parts.iter().all(|variant| match *variant {
            "hover" => {
                hover = true;
                true
            }
            "dark" => scene.tk.dark,
            "light" => !scene.tk.dark,
            _ => match width(variant) {
                Some((least, below)) => {
                    rank = 1;
                    (scene.room.width >= least * scene.room.rem) != below
                }
                None => false,
            },
        });
        if holds {
            all.extend(
                utility(name).into_iter().flatten().map(|(key, value)| (rank * 8 + breadth(key), key, value, hover)),
            );
        }
    }
    all.sort_by_key(|(rank, ..)| *rank);
    all.into_iter().map(|(_, key, value, hover)| (key, value, hover)).collect()
}

fn width(variant: &str) -> Option<(f32, bool)> {
    let (name, below) = variant.strip_prefix("max-").map_or((variant, false), |name| (name, true));
    let least = match name {
        "sm" => 40.,
        "md" => 48.,
        "lg" => 64.,
        "xl" => 80.,
        "2xl" => 96.,
        _ => return None,
    };
    Some((least, below))
}

/// How much a property covers. `p-2` gives way to `px-3`, wherever it stands.
fn breadth(key: &str) -> u8 {
    match key {
        "padding" | "margin" | "inset" | "borderWidth" | "borderRadius" | "gap" | "overflow" | "fontSize" => 0,
        _ if key.ends_with("Inline") || key.ends_with("Block") => 1,
        _ => 2,
    }
}

/// `[13px]` and `(--name)`, with the hint of a kind taken off.
fn arbitrary(value: &str) -> Option<String> {
    if let Some(inner) = value.strip_prefix('[').and_then(|v| v.strip_suffix(']')) {
        let inner = ["length:", "color:", "percentage:"].iter().find_map(|k| inner.strip_prefix(k)).unwrap_or(inner);
        return Some(if inner.starts_with("--") { format!("var({inner})") } else { inner.replace('_', " ") });
    }
    let inner = value.strip_prefix('(')?.strip_suffix(')')?;
    let name = inner.rsplit_once(':').map_or(inner, |(_, name)| name);
    name.starts_with("--").then(|| format!("var({name})"))
}

/// A size on the scale of four pixels, a share, or a value of its own.
fn size(value: &str) -> Option<String> {
    if let Some(own) = arbitrary(value) {
        return Some(own);
    }
    if let Some((a, b)) = value.split_once('/') {
        let (a, b) = (a.parse::<f32>().ok()?, b.parse::<f32>().ok()?);
        return (b > 0.).then(|| format!("{}%", a / b * 100.));
    }
    Some(match value {
        "px" => "1px".into(),
        "full" => "100%".into(),
        "auto" | "min" | "max" | "fit" => "auto".into(),
        _ => format!("{}rem", value.parse::<f32>().ok().filter(|n| (0. ..=400.).contains(n))? / 4.),
    })
}
/// The sizes that only widths have.
fn wide(value: &str) -> Option<String> {
    let rem = match value {
        "3xs" => 16.,
        "2xs" => 18.,
        "xs" => 20.,
        "sm" => 24.,
        "md" => 28.,
        "lg" => 32.,
        "xl" => 36.,
        "2xl" => 42.,
        "3xl" => 48.,
        "4xl" => 56.,
        "5xl" => 64.,
        "6xl" => 72.,
        "7xl" => 80.,
        "prose" => return Some("65ch".into()),
        "none" => return Some("none".into()),
        "screen" => return Some("100vw".into()),
        _ => return size(value),
    };
    Some(format!("{rem}rem"))
}

/// A colour of the theme, of the palette or its own, with a share after a slash.
fn paint(value: &str) -> Option<String> {
    let slash = super::parts::split(value, '/');
    let (name, share) = (slash[0], slash.get(1));
    let base = match name {
        "transparent" | "white" | "black" => name.to_owned(),
        "current" | "inherit" => return None,
        _ => arbitrary(name).or_else(|| shade(name)).or_else(|| {
            name.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
                .then(|| format!("var(--{name})"))
        })?,
    };
    Some(match share {
        Some(share) => {
            let share = arbitrary(share).unwrap_or_else(|| (*share).into());
            let share = match share.trim_end_matches('%').parse::<f32>().ok()? {
                n if n < 1. && !share.ends_with('%') => n * 100.,
                n => n,
            };
            format!("color-mix(in srgb,{base} {share}%,transparent)")
        }
        None => base,
    })
}
fn is_measure(value: &str) -> bool {
    value.starts_with(|c: char| c.is_ascii_digit() || c == '.')
        || ["calc(", "clamp(", "min(", "max("].iter().any(|f| value.starts_with(f))
}

fn one(key: &'static str, value: impl Into<String>) -> Option<Vec<Declaration>> {
    Some(vec![(key, value.into())])
}
fn sized(key: &'static str, value: Option<String>, negative: bool) -> Option<Vec<Declaration>> {
    let value = value?;
    one(key, if negative { format!("calc({value} * -1)") } else { value })
}

pub fn utility(name: &str) -> Option<Vec<Declaration>> {
    if let Some(inner) = name.strip_prefix('[').and_then(|n| n.strip_suffix(']')) {
        // `[grid-template-columns:1fr_auto]`
        let (key, value) = inner.split_once(':')?;
        return one(property(key)?, value.replace('_', " "));
    }
    if let Some(found) = word(name) {
        return Some(found.iter().map(|(key, value)| (*key, (*value).to_owned())).collect());
    }
    let negative = name.starts_with('-');
    let name = name.trim_start_matches('-');
    // The longest family name that fits: `min-w-0` and not `min` with `w-0`.
    let bracket = name.find(['[', '(']).unwrap_or(name.len());
    let mut cut = name[..bracket].rfind('-')?;
    loop {
        if let Some(found) = family(&name[..cut], &name[cut + 1..], negative) {
            return Some(found);
        }
        cut = name[..cut].rfind('-')?;
    }
}

fn family(name: &str, value: &str, negative: bool) -> Option<Vec<Declaration>> {
    let key = match name {
        "p" => "padding",
        "px" => "paddingInline",
        "py" => "paddingBlock",
        "pt" => "paddingTop",
        "pr" | "pe" => "paddingRight",
        "pb" => "paddingBottom",
        "pl" | "ps" => "paddingLeft",
        "m" => "margin",
        "mx" => "marginInline",
        "my" => "marginBlock",
        "mt" => "marginTop",
        "mr" | "me" => "marginRight",
        "mb" => "marginBottom",
        "ml" | "ms" => "marginLeft",
        "gap" => "gap",
        "gap-x" => "columnGap",
        "gap-y" => "rowGap",
        "space-y" => "betweenRows",
        "space-x" => "betweenColumns",
        "inset" => "inset",
        "inset-x" => "insetInline",
        "inset-y" => "insetBlock",
        "top" => "top",
        "right" => "right",
        "bottom" => "bottom",
        "left" => "left",
        "basis" => "flexBasis",
        "w" => return sized("width", wide(value), false),
        "min-w" => return sized("minWidth", wide(value), false),
        "max-w" => return sized("maxWidth", wide(value), false),
        "h" | "min-h" | "max-h" => {
            let key = ["height", "minHeight", "maxHeight"][["h", "min-h", "max-h"].iter().position(|n| *n == name)?];
            return one(
                key,
                if value == "screen" {
                    "100vh".into()
                } else if value == "none" {
                    "none".into()
                } else {
                    size(value)?
                },
            );
        }
        "size" => {
            let value = size(value)?;
            return Some(vec![("width", value.clone()), ("height", value)]);
        }
        _ => return other(name, value),
    };
    sized(key, size(value), negative)
}

fn other(name: &str, value: &str) -> Option<Vec<Declaration>> {
    let own = arbitrary(value);
    let plain = || own.clone().unwrap_or_else(|| value.to_owned());
    match name {
        "text" => {
            let (size, leading) = match value.split_once('/').filter(|(name, _)| !name.contains(['(', '['])) {
                Some((size, leading)) => (size, Some(leading)),
                None => (value, None),
            };
            let step = match size {
                "xs" => Some((0.75, 1.33)),
                "sm" => Some((0.875, 1.43)),
                "base" => Some((1., 1.5)),
                "lg" => Some((1.125, 1.55)),
                "xl" => Some((1.25, 1.4)),
                "2xl" => Some((1.5, 1.33)),
                "3xl" => Some((1.875, 1.2)),
                "4xl" => Some((2.25, 1.11)),
                "5xl" => Some((3., 1.)),
                "6xl" => Some((3.75, 1.)),
                _ => None,
            };
            if let Some((size, high)) = step {
                let leading =
                    leading.and_then(|l| l.parse::<f32>().ok()).map_or(format!("{high}"), |n| format!("{}rem", n / 4.));
                return one("fontSize", format!("{size}rem/{leading}"));
            }
            match own {
                Some(own) if is_measure(&own) || own.contains("size") => one("fontSize", own),
                _ => one("color", paint(value)?),
            }
        }
        "bg" => match own {
            Some(own) if own.contains("gradient(") => one("background", own),
            _ => one("backgroundColor", paint(value)?),
        },
        "font" => {
            one(if own.as_deref().is_some_and(|v| v.contains("font")) { "fontFamily" } else { "fontWeight" }, plain())
        }
        "leading" => one(
            "lineHeight",
            match (own, value.parse::<f32>()) {
                (Some(own), _) => own,
                (None, Ok(n)) => format!("{}rem", n / 4.),
                _ => return None,
            },
        ),
        "border" => match own {
            Some(own) if is_measure(&own) => one("borderWidth", own),
            None if value.parse::<f32>().is_ok() => one("borderWidth", format!("{value}px")),
            _ => one("borderColor", paint(value)?),
        },
        "border-t" | "border-r" | "border-b" | "border-l" | "border-x" | "border-y" => {
            let sides: &[&str] = match &name[7..] {
                "t" => &["borderTopWidth"],
                "r" => &["borderRightWidth"],
                "b" => &["borderBottomWidth"],
                "l" => &["borderLeftWidth"],
                "x" => &["borderInlineWidth"],
                _ => &["borderBlockWidth"],
            };
            match value.parse::<f32>() {
                Ok(n) => one(sides[0], format!("{n}px")),
                Err(_) => one("borderColor", paint(value)?),
            }
        }
        "rounded" => one("borderRadius", radius(value)?),
        "rounded-t" | "rounded-b" | "rounded-l" | "rounded-r" | "rounded-tl" | "rounded-tr" | "rounded-bl"
        | "rounded-br" => {
            let corners: &[&str] = match &name[8..] {
                "t" => &["borderTopLeftRadius", "borderTopRightRadius"],
                "b" => &["borderBottomLeftRadius", "borderBottomRightRadius"],
                "l" => &["borderTopLeftRadius", "borderBottomLeftRadius"],
                "r" => &["borderTopRightRadius", "borderBottomRightRadius"],
                "tl" => &["borderTopLeftRadius"],
                "tr" => &["borderTopRightRadius"],
                "bl" => &["borderBottomLeftRadius"],
                _ => &["borderBottomRightRadius"],
            };
            let value = radius(value)?;
            Some(corners.iter().map(|corner| (*corner, value.clone())).collect())
        }
        "opacity" => one("opacity", own.or_else(|| Some(format!("{}%", value.parse::<f32>().ok()?)))?),
        "grid-cols" => one(
            "gridTemplateColumns",
            match own {
                Some(own) => own,
                None => format!("repeat({},minmax(0,1fr))", value.parse::<u16>().ok()?),
            },
        ),
        "col-span" => one("gridColumn", if value == "full" { "1 / -1".into() } else { format!("span {value}") }),
        "line-clamp" => one("lineClamp", if value == "none" { "100".into() } else { plain() }),
        "flex" => one("flex", plain()),
        "grow" | "flex-grow" => one("flexGrow", plain()),
        "shrink" | "flex-shrink" => one("flexShrink", plain()),
        "aspect" => one(
            "aspectRatio",
            match value {
                "square" => "1".into(),
                "video" => "16/9".into(),
                _ => plain(),
            },
        ),
        "cursor" => one("cursor", plain()),
        "shadow" => {
            let deep = match value {
                "xs" | "2xs" => "0 1px 2px",
                "sm" => "0 1px 3px",
                "md" => "0 3px 8px",
                "lg" | "nous" => "0 6px 18px",
                "xl" | "2xl" => "0 12px 32px",
                "none" => return one("boxShadow", "none"),
                _ => return own.and_then(|own| one("boxShadow", own)),
            };
            one("boxShadow", format!("{deep} rgb(0 0 0 / 14%)"))
        }
        "animate" => one("animation", value),
        "fill" | "stroke" => {
            let key = if name == "fill" { "fill" } else { "stroke" };
            match value {
                "none" => one(key, "none"),
                "current" => one(key, "currentColor"),
                _ if name == "stroke" && value.parse::<f32>().is_ok() => one("strokeWidth", value),
                _ => one(key, paint(value)?),
            }
        }
        _ => None,
    }
}

fn radius(value: &str) -> Option<String> {
    Some(match value {
        "none" => "0px".into(),
        "xs" => "0.125rem".into(),
        "sm" => "0.25rem".into(),
        "md" => "0.375rem".into(),
        "lg" => "0.5rem".into(),
        "xl" => "0.75rem".into(),
        "2xl" => "1rem".into(),
        "3xl" => "1.5rem".into(),
        "full" => "9999px".into(),
        _ => arbitrary(value)?,
    })
}

/// The property names that an arbitrary class may carry.
fn property(kebab: &str) -> Option<&'static str> {
    Some(match kebab {
        "grid-template-columns" => "gridTemplateColumns",
        "grid-column" => "gridColumn",
        "font-size" => "fontSize",
        "line-height" => "lineHeight",
        "color" => "color",
        "background" => "background",
        "width" => "width",
        "height" => "height",
        "max-width" => "maxWidth",
        "min-width" => "minWidth",
        "max-height" => "maxHeight",
        "padding" => "padding",
        "margin" => "margin",
        "border-color" => "borderColor",
        "opacity" => "opacity",
        _ => return None,
    })
}

/// Classes that are a word of their own.
fn word(name: &str) -> Option<&'static [(&'static str, &'static str)]> {
    Some(match name {
        "flex" => &[("display", "flex")],
        "inline-flex" => &[("display", "inline-flex")],
        "grid" => &[("display", "grid")],
        "inline-grid" => &[("display", "inline-grid")],
        "block" => &[("display", "block")],
        "inline-block" => &[("display", "inline-block")],
        "inline" => &[("display", "inline")],
        "contents" => &[("display", "block")],
        "hidden" | "sr-only" => &[("display", "none")],
        "invisible" => &[("visibility", "hidden")],
        "flex-row" => &[("flexDirection", "row")],
        "flex-row-reverse" => &[("flexDirection", "row-reverse")],
        "flex-col" => &[("flexDirection", "column")],
        "flex-col-reverse" => &[("flexDirection", "column-reverse")],
        "flex-wrap" => &[("flexWrap", "wrap")],
        "flex-nowrap" => &[("flexWrap", "nowrap")],
        "grow" | "flex-grow" => &[("flexGrow", "1")],
        "shrink" | "flex-shrink" => &[("flexShrink", "1")],
        "items-start" => &[("alignItems", "start")],
        "items-center" => &[("alignItems", "center")],
        "items-end" => &[("alignItems", "end")],
        "items-baseline" => &[("alignItems", "baseline")],
        "items-stretch" => &[("alignItems", "stretch")],
        "self-start" => &[("alignSelf", "start")],
        "self-center" => &[("alignSelf", "center")],
        "self-end" => &[("alignSelf", "end")],
        "self-stretch" => &[("alignSelf", "stretch")],
        "self-baseline" => &[("alignSelf", "baseline")],
        "justify-start" => &[("justifyContent", "start")],
        "justify-center" => &[("justifyContent", "center")],
        "justify-end" => &[("justifyContent", "end")],
        "justify-between" => &[("justifyContent", "space-between")],
        "justify-around" => &[("justifyContent", "space-around")],
        "justify-evenly" => &[("justifyContent", "space-evenly")],
        "content-start" => &[("alignContent", "start")],
        "content-center" => &[("alignContent", "center")],
        "content-between" => &[("alignContent", "space-between")],
        "place-items-center" => &[("placeItems", "center")],
        "place-content-center" => &[("placeContent", "center")],
        "relative" => &[("position", "relative")],
        "absolute" | "fixed" => &[("position", "absolute")],
        "static" | "sticky" => &[("position", "static")],
        "border" => &[("borderWidth", "1px")],
        "border-t" => &[("borderTopWidth", "1px")],
        "border-r" => &[("borderRightWidth", "1px")],
        "border-b" => &[("borderBottomWidth", "1px")],
        "border-l" => &[("borderLeftWidth", "1px")],
        "border-x" => &[("borderInlineWidth", "1px")],
        "border-y" => &[("borderBlockWidth", "1px")],
        "border-dashed" | "border-dotted" => &[("borderStyle", "dashed")],
        "border-none" => &[("borderStyle", "none")],
        "rounded" => &[("borderRadius", "0.25rem")],
        "text-left" | "text-start" => &[("textAlign", "left")],
        "text-center" => &[("textAlign", "center")],
        "text-right" | "text-end" => &[("textAlign", "right")],
        "font-thin" | "font-extralight" | "font-light" => &[("fontWeight", "300")],
        "font-normal" => &[("fontWeight", "400")],
        "font-medium" => &[("fontWeight", "500")],
        "font-semibold" => &[("fontWeight", "600")],
        "font-bold" => &[("fontWeight", "700")],
        "font-extrabold" | "font-black" => &[("fontWeight", "800")],
        "font-mono" => &[("fontFamily", "monospace")],
        "font-sans" => &[("fontFamily", "sans-serif")],
        "italic" => &[("fontStyle", "italic")],
        "not-italic" => &[("fontStyle", "normal")],
        "underline" => &[("textDecoration", "underline")],
        "line-through" => &[("textDecoration", "line-through")],
        "no-underline" => &[("textDecoration", "none")],
        "uppercase" => &[("textTransform", "uppercase")],
        "lowercase" => &[("textTransform", "lowercase")],
        "capitalize" => &[("textTransform", "capitalize")],
        "normal-case" => &[("textTransform", "none")],
        "truncate" => &[("overflow", "hidden"), ("whiteSpace", "nowrap"), ("textOverflow", "ellipsis")],
        "text-ellipsis" => &[("textOverflow", "ellipsis")],
        "whitespace-normal" => &[("whiteSpace", "normal")],
        "whitespace-nowrap" | "text-nowrap" => &[("whiteSpace", "nowrap")],
        "whitespace-pre" => &[("whiteSpace", "pre")],
        "whitespace-pre-wrap" => &[("whiteSpace", "pre-wrap")],
        "whitespace-pre-line" => &[("whiteSpace", "pre-line")],
        "leading-none" => &[("lineHeight", "1")],
        "leading-tight" => &[("lineHeight", "1.25")],
        "leading-snug" => &[("lineHeight", "1.375")],
        "leading-normal" => &[("lineHeight", "1.5")],
        "leading-relaxed" => &[("lineHeight", "1.625")],
        "leading-loose" => &[("lineHeight", "2")],
        "overflow-hidden" | "overflow-clip" => &[("overflow", "hidden")],
        "overflow-visible" => &[("overflow", "visible")],
        "overflow-auto" | "overflow-scroll" => &[("overflow", "auto")],
        "overflow-x-auto" | "overflow-x-scroll" => &[("overflowX", "auto")],
        "overflow-y-auto" | "overflow-y-scroll" => &[("overflowY", "auto")],
        "overflow-x-hidden" => &[("overflowX", "hidden")],
        "overflow-y-hidden" => &[("overflowY", "hidden")],
        "shadow" => &[("boxShadow", "0 1px 3px rgb(0 0 0 / 14%)")],
        _ => return None,
    })
}
