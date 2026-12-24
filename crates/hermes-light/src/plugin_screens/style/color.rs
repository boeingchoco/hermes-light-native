//! Colours by name, by number and as mixtures. The names of the desktop app stand for the colours of this one.
use super::parts::{call, split, words};
use crate::theme::Tokens;
use gpui_kit::{Hsla, Rgba, hsla, rgb, rgba};

/// Some colours of the theme have one tone to write with and one to fill with.
#[derive(Clone, Copy, PartialEq)]
pub enum Tone {
    Ink,
    Fill,
}

/// The value of a variable of the desktop app, which has several names for most of them.
pub fn named(name: &str, tone: Tone, tk: &Tokens) -> Option<Hsla> {
    let name = name.trim().trim_start_matches("--");
    let name = ["color-", "dt-", "theme-"].iter().find_map(|p| name.strip_prefix(p)).unwrap_or(name);
    let ink = tone == Tone::Ink;
    let faded = |color: Hsla, by: f32| Hsla { a: color.a * by, ..color };
    let toned = |light: u32, dark: u32| rgb(if tk.dark { dark } else { light }).into();
    Some(match name {
        "foreground"
        | "ui-text-primary"
        | "ui-text"
        | "ui-base"
        | "card-foreground"
        | "popover-foreground"
        | "accent-foreground"
        | "secondary-foreground"
        | "ink" => tk.text,
        "ui-text-secondary" | "muted-foreground" => tk.text_soft2,
        "ui-text-tertiary" => tk.text_faint,
        "ui-text-quaternary" | "ui-text-disabled" => faded(tk.text_faint, 0.8),
        "background" | "ui-bg" | "ui-bg-editor" | "ui-surface-background" | "ui-chat-surface-background" => tk.chat,
        "ui-bg-chrome" => tk.canvas,
        "ui-bg-sidebar" | "sidebar" | "ui-sidebar-surface-background" => tk.sidebar,
        "ui-bg-elevated" | "ui-bg-card" | "card" | "ui-widget-surface-background" | "ui-bg-input" => tk.card,
        "popover" => tk.menu,
        "ui-bg-primary" => tk.fill_strong,
        "ui-bg-secondary" | "accent" | "muted" | "secondary" | "ui-inline-code-background" => tk.fill,
        "ui-bg-tertiary" => faded(tk.fill, 0.85),
        "ui-bg-quaternary" | "ui-bg-quinary" => faded(tk.fill, 0.7),
        "ui-row-hover-background" | "ui-control-hover-background" | "chrome-action-hover" | "ui-bg-hover" => tk.hover,
        "ui-row-active-background" | "ui-control-active-background" => tk.row_selected,
        "ui-stroke-primary" | "ui-stroke-secondary" | "ui-border" | "border" => tk.line,
        "ui-stroke-tertiary" => faded(tk.line, 0.75),
        "ui-stroke-quaternary" => faded(tk.line, 0.5),
        "input" => tk.line_field,
        "primary" | "ui-accent" | "ring" | "composer-ring" | "midground" if ink => tk.accent_text,
        "primary" | "ui-accent" | "ring" | "composer-ring" | "midground" => tk.accent,
        "primary-foreground" | "ui-accent-foreground" | "ui-text-on-accent" | "midground-foreground" => tk.accent_ink,
        "destructive" | "ui-red" | "ui-danger" | "ui-error" | "ui-text-danger" | "ui-diff-remove-foreground" if ink => {
            tk.bad
        }
        "destructive" | "ui-red" | "ui-danger" | "ui-error" => tk.bad_solid,
        "destructive-foreground" => rgb(0xffffff).into(),
        "ui-green" | "ui-success" | "success" | "ui-diff-add-foreground" | "ui-status-success" => tk.ok,
        "ui-yellow" | "ui-orange" | "ui-warning" | "warning" | "ui-status-warning" => tk.warn,
        "ui-blue" | "ui-info" => toned(0x1f62d0, 0x7aa7ff),
        "ui-cyan" => toned(0x0b7285, 0x66d9e8),
        "ui-purple" => toned(0x7340c9, 0xb794f6),
        "ui-magenta" | "ui-pink" => toned(0xb02a78, 0xf291c7),
        "ui-inline-code-foreground" => tk.code_text,
        _ => return None,
    })
}

/// The names that a script can ask `getComputedStyle` for.
pub const NAMES: [&str; 30] = [
    "--foreground",
    "--background",
    "--card",
    "--popover",
    "--border",
    "--primary",
    "--primary-foreground",
    "--muted",
    "--muted-foreground",
    "--accent",
    "--destructive",
    "--ui-accent",
    "--ui-text-primary",
    "--ui-text-secondary",
    "--ui-text-tertiary",
    "--ui-text-quaternary",
    "--ui-stroke-primary",
    "--ui-stroke-secondary",
    "--ui-stroke-tertiary",
    "--ui-bg-elevated",
    "--ui-bg-editor",
    "--ui-bg-chrome",
    "--ui-bg-secondary",
    "--ui-bg-tertiary",
    "--ui-red",
    "--ui-green",
    "--ui-yellow",
    "--ui-orange",
    "--ui-blue",
    "--ui-purple",
];

/// Any colour a style can name. `None` leaves what was there.
pub fn color(text: &str, tone: Tone, tk: &Tokens) -> Option<Hsla> {
    nested(text, tone, tk, 0)
}

fn nested(text: &str, tone: Tone, tk: &Tokens, depth: usize) -> Option<Hsla> {
    let text = text.trim();
    if depth > 6 || text.is_empty() {
        return None;
    }
    if let Some(hex) = text.strip_prefix('#') {
        return from_hex(hex);
    }
    let Some((name, inner)) = call(text) else {
        return match text {
            "transparent" => Some(hsla(0., 0., 0., 0.)),
            _ => word(text),
        };
    };
    match name {
        "var" => {
            let mut parts = split(inner, ',').into_iter();
            let known = named(parts.next()?, tone, tk);
            known.or_else(|| nested(parts.next()?, tone, tk, depth + 1))
        }
        "rgb" | "rgba" => {
            let [r, g, b, a] = numbers(inner, [255., 255., 255., 1.])?;
            Some(Rgba { r: unit(r / 255.), g: unit(g / 255.), b: unit(b / 255.), a: unit(a) }.into())
        }
        "hsl" | "hsla" => {
            let [h, s, l, a] = numbers(inner, [1., 1., 1., 1.])?;
            Some(hsla((h / 360.).rem_euclid(1.), unit(s), unit(l), unit(a)))
        }
        "oklch" => {
            let [l, c, h, a] = numbers(inner, [1., 0.4, 1., 1.])?;
            Some(oklch(l, c, h, a))
        }
        "color-mix" => {
            let mut parts = split(inner, ',').into_iter();
            parts.next().filter(|space| space.trim().starts_with("in "))?;
            let (a, b) = (parts.next()?, parts.next()?);
            let read = |part: &str| {
                let bits = words(part);
                let share = bits.iter().find_map(|w| w.strip_suffix('%')?.parse::<f32>().ok());
                let ink = bits.iter().filter(|w| !w.ends_with('%')).copied().collect::<Vec<_>>().join(" ");
                Some((nested(&ink, tone, tk, depth + 1)?, share.map(|s| unit(s / 100.))))
            };
            let ((a, of_a), (b, of_b)) = (read(a)?, read(b)?);
            let share = match (of_a, of_b) {
                (Some(a), Some(b)) if a + b > 0. => a / (a + b),
                (Some(a), _) => a,
                (_, Some(b)) => 1. - b,
                _ => 0.5,
            };
            Some(mix(a, b, share))
        }
        "light-dark" => nested(split(inner, ',').get(tk.dark as usize)?, tone, tk, depth + 1),
        _ => None,
    }
}

fn unit(value: f32) -> f32 {
    if value.is_finite() { value.clamp(0., 1.) } else { 0. }
}

/// Three or four numbers. A percentage is a share of `whole`, except for the lightness and the like in 0 to 1.
fn numbers(inner: &str, whole: [f32; 4]) -> Option<[f32; 4]> {
    let mut out = [0., 0., 0., 1.];
    let clean = inner.replace([',', '/'], " ");
    let mut bits = clean.split_ascii_whitespace();
    for (at, slot) in out.iter_mut().enumerate() {
        let Some(bit) = bits.next() else { return (at == 3).then_some(out) };
        *slot = match bit.strip_suffix('%') {
            Some(share) => share.parse::<f32>().ok()? / 100. * whole[at],
            None if bit == "none" => 0.,
            None => bit.trim_end_matches("deg").parse().ok()?,
        };
        if !slot.is_finite() {
            return None;
        }
    }
    bits.next().is_none().then_some(out)
}

fn mix(a: Hsla, b: Hsla, share: f32) -> Hsla {
    let (a, b) = (Rgba::from(a), Rgba::from(b));
    let alpha = a.a * share + b.a * (1. - share);
    if alpha <= 0. {
        return hsla(0., 0., 0., 0.);
    }
    let of = |x: f32, y: f32| unit((x * a.a * share + y * b.a * (1. - share)) / alpha);
    Rgba { r: of(a.r, b.r), g: of(a.g, b.g), b: of(a.b, b.b), a: unit(alpha) }.into()
}

fn oklch(l: f32, c: f32, h: f32, alpha: f32) -> Hsla {
    let (sin, cos) = h.to_radians().sin_cos();
    let (a, b) = (c * cos, c * sin);
    let cube = |x: f32| x * x * x;
    let x = cube(l + 0.396_337_78 * a + 0.215_803_76 * b);
    let y = cube(l - 0.105_561_346 * a - 0.063_854_17 * b);
    let z = cube(l - 0.089_484_18 * a - 1.291_485_5 * b);
    let tone = |v: f32| unit(if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1. / 2.4) - 0.055 });
    Rgba {
        r: tone(4.076_741_7 * x - 3.307_711_6 * y + 0.230_969_94 * z),
        g: tone(-1.268_438 * x + 2.609_757_4 * y - 0.341_319_4 * z),
        b: tone(-0.004_196_086 * x - 0.703_418_6 * y + 1.707_614_7 * z),
        a: unit(alpha),
    }
    .into()
}

fn from_hex(hex: &str) -> Option<Hsla> {
    let wide: String = match hex.len() {
        3 | 4 => hex.chars().flat_map(|c| [c, c]).collect(),
        6 | 8 => hex.into(),
        _ => return None,
    };
    let value = u32::from_str_radix(&wide, 16).ok()?;
    Some(if wide.len() == 6 { rgb(value).into() } else { rgba(value).into() })
}

fn word(name: &str) -> Option<Hsla> {
    let hex = match name.to_ascii_lowercase().as_str() {
        "white" => 0xffffff,
        "black" => 0x000000,
        "red" => 0xff0000,
        "green" => 0x008000,
        "lime" => 0x00ff00,
        "blue" => 0x0000ff,
        "yellow" => 0xffff00,
        "orange" => 0xffa500,
        "purple" => 0x800080,
        "pink" => 0xffc0cb,
        "gray" | "grey" => 0x808080,
        "silver" => 0xc0c0c0,
        "cyan" | "aqua" => 0x00ffff,
        "magenta" | "fuchsia" => 0xff00ff,
        "teal" => 0x008080,
        "navy" => 0x000080,
        "gold" => 0xffd700,
        "tomato" => 0xff6347,
        "crimson" => 0xdc143c,
        "whitesmoke" => 0xf5f5f5,
        _ => return None,
    };
    Some(rgb(hex).into())
}

/// `amber-400` and its kind. The table has the tone 500 of each family, the others are mixed from it.
pub fn shade(name: &str) -> Option<String> {
    let (family, tone) = name.rsplit_once('-')?;
    let base = match family {
        "slate" => "#62748e",
        "gray" => "#6a7282",
        "zinc" => "#71717b",
        "neutral" => "#737373",
        "stone" => "#79716b",
        "red" => "#fb2c36",
        "orange" => "#ff6900",
        "amber" => "#fe9a00",
        "yellow" => "#f0b100",
        "lime" => "#7ccf00",
        "green" => "#00c950",
        "emerald" => "#00bc7d",
        "teal" => "#00bba7",
        "cyan" => "#00b8db",
        "sky" => "#00a6f4",
        "blue" => "#2b7fff",
        "indigo" => "#615fff",
        "violet" => "#8e51ff",
        "purple" => "#ad46ff",
        "fuchsia" => "#e12afb",
        "pink" => "#f6339a",
        "rose" => "#ff2056",
        _ => return None,
    };
    let (share, other) = match tone {
        "50" => (6, "white"),
        "100" => (14, "white"),
        "200" => (30, "white"),
        "300" => (52, "white"),
        "400" => (78, "white"),
        "500" => return Some(base.into()),
        "600" => (84, "black"),
        "700" => (68, "black"),
        "800" => (54, "black"),
        "900" => (44, "black"),
        "950" => (26, "black"),
        _ => return None,
    };
    Some(format!("color-mix(in srgb,{base} {share}%,{other})"))
}
