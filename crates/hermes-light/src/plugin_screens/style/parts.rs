//! Taking values apart: words, arguments and lengths.
use gpui_kit::{AbsoluteLength, DefiniteLength, px, rems};

/// The longest value that is taken apart, and how deep the brackets in it may stand in each other.
const LONGEST: usize = 512;
const DEEPEST: usize = 8;

/// Whether a value is short and flat enough for the readers of lengths and colours, which call themselves for what
/// stands in brackets. The worker keeps to less, but a frame is only as good as the one who sent it.
pub fn is_tame(text: &str) -> bool {
    let mut depth = 0usize;
    text.len() <= LONGEST
        && text.bytes().all(|b| {
            match b {
                b'(' | b'[' => depth += 1,
                b')' | b']' => depth = depth.saturating_sub(1),
                _ => {}
            }
            depth <= DEEPEST
        })
}

/// `NaN` and `infinity` are numbers for Rust, and no size for a layout.
pub fn num(text: &str) -> Option<f32> {
    text.parse().ok().filter(|n: &f32| n.is_finite())
}

/// Parts between `by` that are not inside brackets.
pub fn split(text: &str, by: char) -> Vec<&str> {
    let (mut out, mut depth, mut start) = (Vec::new(), 0, 0);
    for (at, c) in text.char_indices() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            _ if c == by && depth == 0 => {
                out.push(&text[start..at]);
                start = at + c.len_utf8();
            }
            _ => {}
        }
    }
    out.push(&text[start..]);
    out
}
pub fn words(text: &str) -> Vec<&str> {
    split(text, ' ').into_iter().map(str::trim).filter(|w| !w.is_empty()).collect()
}
/// `name(inside)`, when that is all there is.
pub fn call(text: &str) -> Option<(&str, &str)> {
    let (name, rest) = text.trim().split_once('(')?;
    let inner = rest.strip_suffix(')')?;
    let mut depth = 0;
    for c in inner.chars() {
        depth += match c {
            '(' => 1,
            ')' => -1,
            _ => 0,
        };
        if depth < 0 {
            return None;
        }
    }
    Some((name.trim(), inner))
}

/// What relative lengths refer to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Room {
    pub width: f32,
    pub height: f32,
    pub rem: f32,
}

/// A sum of the three kinds of length that the layout knows.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Len {
    pub px: f32,
    pub rem: f32,
    pub share: f32,
}

impl Len {
    fn new(px: f32, rem: f32, share: f32) -> Option<Self> {
        let fits = |v: f32, max: f32| v.is_finite() && v.abs() <= max;
        (fits(px, 10000.) && fits(rem, 640.) && fits(share, 10.)).then_some(Self { px, rem, share })
    }
    fn times(self, by: f32) -> Option<Self> {
        Self::new(self.px * by, self.rem * by, self.share * by)
    }
    fn plus(self, other: Self) -> Option<Self> {
        Self::new(self.px + other.px, self.rem + other.rem, self.share + other.share)
    }
    pub fn pixels(self, room: Room) -> f32 {
        self.px + self.rem * room.rem
    }
    pub fn is_negative(self) -> bool {
        self.px < 0. || self.rem < 0. || self.share < 0.
    }
    /// The layout has no sums. A share wins over the rest, as in `calc(100% - 2rem)`.
    pub fn definite(self, room: Room) -> DefiniteLength {
        if self.share != 0. { DefiniteLength::Fraction(self.share) } else { self.absolute(room).into() }
    }
    pub fn absolute(self, room: Room) -> AbsoluteLength {
        if self.px == 0. { rems(self.rem).into() } else { px(self.pixels(room)).into() }
    }
}

/// `None` for words such as `auto` and for everything unknown.
pub fn length(text: &str, room: Room) -> Option<Len> {
    let text = text.trim();
    if let Some((name, inner)) = call(text) {
        let args = || split(inner, ',').into_iter().map(|part| length(part, room)).collect::<Option<Vec<_>>>();
        // A share of an unknown size is taken as the bigger one.
        let size = |l: &Len| if l.share != 0. { l.share * room.width } else { l.pixels(room) };
        let pick =
            |all: Vec<Len>, sign: f32| all.into_iter().min_by(|a, b| (sign * size(a)).total_cmp(&(sign * size(b))));
        return match name {
            "calc" => sum(inner, room),
            "min" => pick(args()?, 1.),
            "max" => pick(args()?, -1.),
            "clamp" => {
                let [low, middle, high] = args()?.try_into().ok()?;
                pick(vec![low, pick(vec![middle, high], 1.)?], -1.)
            }
            "var" => {
                let mut parts = split(inner, ',').into_iter();
                let known = match parts.next()?.trim() {
                    "--radius" | "--radius-lg" | "--portal-radius-card" => Len::new(0., 0.5, 0.),
                    "--radius-md" | "--portal-radius-chip" => Len::new(0., 0.375, 0.),
                    "--radius-sm" => Len::new(0., 0.25, 0.),
                    "--radius-xl" => Len::new(0., 0.75, 0.),
                    "--spacing" => Len::new(0., 0.25, 0.),
                    "--conversation-text-font-size" => Len::new(0., 0.875, 0.),
                    "--conversation-caption-font-size" | "--conversation-tool-font-size" => Len::new(0., 0.75, 0.),
                    _ => None,
                };
                known.or_else(|| length(parts.next()?, room))
            }
            _ => None,
        };
    }
    let at = text.find(|c: char| c.is_ascii_alphabetic() || c == '%').unwrap_or(text.len());
    let n = num(&text[..at])?;
    match &text[at..] {
        "px" => Len::new(n, 0., 0.),
        "" if n == 0. => Len::new(0., 0., 0.),
        "rem" => Len::new(0., n, 0.),
        // The size of the text around it is not known here. Most text of plugins has 13 px.
        "em" => Len::new(0., n * 0.8125, 0.),
        "ch" | "ex" => Len::new(0., n * 0.45, 0.),
        "%" | "cqw" | "cqi" => Len::new(0., 0., n / 100.),
        "vw" | "dvw" | "svw" | "lvw" => Len::new(n / 100. * room.width, 0., 0.),
        "vh" | "dvh" | "svh" | "lvh" => Len::new(n / 100. * room.height, 0., 0.),
        "pt" => Len::new(n * 4. / 3., 0., 0.),
        _ => None,
    }
}

/// Sums, differences and multiples, which is what `calc` is used for.
fn sum(text: &str, room: Room) -> Option<Len> {
    let mut total = Len::default();
    let mut sign = 1.;
    for word in products(text) {
        match word.as_str() {
            "+" => sign = 1.,
            "-" => sign = -1.,
            _ => total = total.plus(product(&word, room)?.times(sign)?)?,
        }
    }
    Some(total)
}
/// Terms and the signs between them. `a * b` stays one term.
fn products(text: &str) -> Vec<String> {
    let spaced = text.replace('*', " * ").replace('/', " / ");
    let mut out: Vec<String> = Vec::new();
    let mut join = false;
    for word in words(&spaced) {
        match (word, out.last_mut()) {
            ("*" | "/", Some(last)) => {
                last.push_str(word);
                join = true;
            }
            (_, Some(last)) if join => {
                last.push_str(word);
                join = false;
            }
            _ => out.push(word.into()),
        }
    }
    out
}
fn product(term: &str, room: Room) -> Option<Len> {
    let mut value: Option<Len> = None;
    let mut factor = 1.;
    for (at, part) in split(term, '*').into_iter().enumerate() {
        for (n, bit) in split(part, '/').into_iter().enumerate() {
            let number = num(bit.trim());
            match number {
                Some(by) if n > 0 => factor /= by,
                Some(by) if at > 0 || term.contains(['*', '/']) => factor *= by,
                _ if value.is_none() && n == 0 => {
                    let inner = bit.trim().strip_prefix('(').and_then(|b| b.strip_suffix(')'));
                    value = Some(match inner {
                        Some(inner) => sum(inner, room)?,
                        None => length(bit, room)?,
                    })
                }
                _ => return None,
            }
        }
    }
    value?.times(factor)
}
