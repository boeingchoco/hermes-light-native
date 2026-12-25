//! Colour maths of the desktop app: `apps/shared/src/color.ts` and `apps/desktop/src/themes/color.ts`. Each step rounds
//! to eight bits as there, so that both apps make the same colours.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Rgb(pub [u8; 3]);

pub const BLACK: Rgb = Rgb([0; 3]);
pub const WHITE: Rgb = Rgb([255; 3]);
/// The dark one of the two inks the desktop app writes with.
const INK: Rgb = Rgb([0x16; 3]);

/// `0xrrggbb`
pub const fn hex(value: u32) -> Rgb {
    Rgb([(value >> 16) as u8, (value >> 8) as u8, value as u8])
}

impl fmt::Display for Rgb {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [r, g, b] = self.0;
        write!(f, "#{r:02x}{g:02x}{b:02x}")
    }
}

impl fmt::Debug for Rgb {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl Serialize for Rgb {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Rgb {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Rgb::parse(&text, BLACK).ok_or_else(|| serde::de::Error::custom("not a colour"))
    }
}

/// Rounds half up, as `Math.round` does.
fn channel(value: f64) -> u8 {
    (value + 0.5).floor().clamp(0., 255.) as u8
}

impl Rgb {
    /// `rgb`, `rgba`, `rrggbb` or `rrggbbaa`, with or without `#`. What is see-through lies over `backdrop`.
    pub fn from_hex(text: &str, backdrop: Rgb) -> Option<Rgb> {
        let text = text.trim();
        let digits = text.strip_prefix('#').unwrap_or(text).as_bytes();
        // Before they are collected: a file can have millions of them.
        if digits.len() > 8 {
            return None;
        }
        let digits: Vec<u32> = digits.iter().map(|digit| char::from(*digit).to_digit(16)).collect::<Option<_>>()?;
        let bytes: Vec<u8> = match digits.len() {
            3 | 4 => digits.iter().map(|digit| (digit * 17) as u8).collect(),
            6 | 8 => digits.as_chunks::<2>().0.iter().map(|[high, low]| (high * 16 + low) as u8).collect(),
            _ => return None,
        };
        let color = Rgb([bytes[0], bytes[1], bytes[2]]);
        Some(bytes.get(3).map_or(color, |alpha| backdrop.mix(color, f64::from(*alpha) / 255.)))
    }

    /// [`Rgb::from_hex`] and `rgb(1, 2, 3)`.
    pub fn parse(text: &str, backdrop: Rgb) -> Option<Rgb> {
        let text = text.trim();
        if text.len() > 64 {
            return None;
        }
        let Some(inner) = text.strip_prefix("rgba(").or(text.strip_prefix("rgb(")) else {
            return Rgb::from_hex(text, backdrop);
        };
        let mut numbers = inner.strip_suffix(')')?.split([',', ' ', '/']).filter(|part| !part.is_empty());
        let mut next = || numbers.next()?.parse::<f64>().ok();
        let color = Rgb([channel(next()?), channel(next()?), channel(next()?)]);
        Some(next().map_or(color, |alpha| backdrop.mix(color, alpha.clamp(0., 1.))))
    }

    /// This colour with `amount` (0 to 1) of `other` in it.
    pub fn mix(self, other: Rgb, amount: f64) -> Rgb {
        let one = |n: usize| {
            let (a, b) = (f64::from(self.0[n]), f64::from(other.0[n]));
            channel(a + (b - a) * amount)
        };
        Rgb([one(0), one(1), one(2)])
    }

    /// A rough brightness from 0 to 1: enough to tell a light surface from a dark one.
    pub fn brightness(self) -> f64 {
        let [r, g, b] = self.0.map(|value| f64::from(value) / 255.);
        0.2126 * r + 0.7152 * g + 0.0722 * b
    }

    /// Relative luminance of the WCAG.
    fn luminance(self) -> f64 {
        let [r, g, b] = self.0.map(|value| {
            let value = f64::from(value) / 255.;
            if value <= 0.03928 { value / 12.92 } else { ((value + 0.055) / 1.055).powf(2.4) }
        });
        0.2126 * r + 0.7152 * g + 0.0722 * b
    }

    /// From 1 to 21. Text needs 4.5.
    pub fn contrast(self, other: Rgb) -> f64 {
        let (a, b) = (self.luminance(), other.luminance());
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    /// Black or white, whichever is easier to read on this colour.
    pub fn ink(self) -> Rgb {
        if self.contrast(INK) > self.contrast(WHITE) { INK } else { WHITE }
    }

    /// White on a dark surface, black on a light one: where a colour has to go to be read there.
    fn pole(self) -> Rgb {
        if self.luminance() < 0.5 { WHITE } else { BLACK }
    }

    /// Goes towards white or black in steps of 0.2 until it can be read on `surface`.
    pub fn ensure(self, surface: Rgb, min: f64) -> Rgb {
        self.toward(surface.pole(), &[surface], min, 0.2)
    }

    /// Goes towards `pole` until it can be read on all of `surfaces`, or is there.
    pub fn toward(self, pole: Rgb, surfaces: &[Rgb], min: f64, step: f64) -> Rgb {
        let readable = |color: Rgb| surfaces.iter().all(|surface| color.contrast(*surface) >= min);
        let (mut color, mut amount) = (self, step);
        // Adding up, not multiplying: it gives the same numbers as the desktop app.
        while !readable(color) && amount <= 1.0001 {
            color = self.mix(pole, amount.min(1.));
            amount += step;
        }
        color
    }

    fn oklab(self) -> [f64; 3] {
        let [r, g, b] = self.0.map(|value| {
            let value = f64::from(value) / 255.;
            if value <= 0.04045 { value / 12.92 } else { ((value + 0.055) / 1.055).powf(2.4) }
        });
        let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
        let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
        let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();
        [
            0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s,
            1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s,
            0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s,
        ]
    }

    pub fn oklch(self) -> Oklch {
        Oklch::from_oklab(self.oklab())
    }

    /// [`Rgb::mix`] in a space where the hue stays: a blue on its way to white does not turn violet.
    pub fn mix_oklab(self, other: Rgb, amount: f64) -> Rgb {
        let (a, b) = (self.oklab(), other.oklab());
        let one = |n: usize| a[n] + (b[n] - a[n]) * amount;
        Oklch::from_oklab([one(0), one(1), one(2)]).rgb()
    }

    /// [`Rgb::ensure`] that changes the lightness only, so that the colour stays itself.
    pub fn ensure_oklch(self, surface: Rgb, min: f64) -> Rgb {
        self.lighten_on(&[surface], min, surface.luminance() < 0.5)
    }

    /// Gets lighter, or darker, until it can be read on all of `surfaces`, or as far as that goes.
    pub fn lighten_on(self, surfaces: &[Rgb], min: f64, lighter: bool) -> Rgb {
        let readable = |color: Rgb| surfaces.iter().all(|surface| color.contrast(*surface) >= min);
        let (start, mut best) = (self.oklch(), self);
        for step in 1..=40 {
            let l = start.l + f64::from(step) * if lighter { 0.02 } else { -0.02 };
            if readable(best) || l <= 0. || l >= 1. {
                break;
            }
            best = Oklch { l, ..start }.rgb();
        }
        best
    }
}

/// Lightness (0 to 1), chroma (0 to about 0.37) and hue (0 to 360) as the eye sees them.
#[derive(Clone, Copy, Debug)]
pub struct Oklch {
    pub l: f64,
    pub c: f64,
    pub h: f64,
}

impl Oklch {
    fn from_oklab([l, a, b]: [f64; 3]) -> Self {
        Oklch { l, c: a.hypot(b), h: (b.atan2(a).to_degrees() + 360.) % 360. }
    }

    /// Linear sRGB, which can lie outside of what a screen shows.
    fn linear(self) -> [f64; 3] {
        let (sin, cos) = self.h.to_radians().sin_cos();
        let (a, b) = (self.c * cos, self.c * sin);
        let l = (self.l + 0.3963377774 * a + 0.2158037573 * b).powi(3);
        let m = (self.l - 0.1055613458 * a - 0.0638541728 * b).powi(3);
        let s = (self.l - 0.0894841775 * a - 1.291485548 * b).powi(3);
        [
            4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
            -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
            -0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s,
        ]
    }

    fn is_shown(self) -> bool {
        self.linear().iter().all(|value| (-0.001..=1.001).contains(value))
    }

    /// The colour with as much of its chroma as a screen can show. Cutting off the channels would change the hue.
    pub fn rgb(self) -> Rgb {
        let mut color = self;
        if !self.is_shown() {
            let (mut low, mut high) = (0., self.c);
            for _ in 0..24 {
                let c = (low + high) / 2.;
                if (Oklch { c, ..self }).is_shown() { low = c } else { high = c }
            }
            color.c = low;
        }
        Rgb(color.linear().map(|value| {
            channel(255. * if value <= 0.0031308 { value * 12.92 } else { 1.055 * value.powf(1. / 2.4) - 0.055 })
        }))
    }
}

/// The way from one hue to the other, -180 to 180.
pub fn hue_delta(from: f64, to: f64) -> f64 {
    (to - from + 540.) % 360. - 180.
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> Rgb {
        Rgb::parse(text, BLACK).unwrap()
    }

    #[test]
    fn colours_are_read_in_every_form() {
        assert_eq!(at("#1a2b3c"), hex(0x1a2b3c));
        assert_eq!(at(" 1A2B3C "), hex(0x1a2b3c));
        assert_eq!(at("#abc"), hex(0xaabbcc));
        assert_eq!(at("rgb(220,255,220)"), hex(0xdcffdc));
        assert_eq!(at("rgb(10 20 30)"), hex(0x0a141e));
        assert_eq!(Rgb::parse("rgba(0, 0, 0, 0.5)", WHITE), Some(hex(0x808080)));
        assert_eq!(Rgb::from_hex("#bd93f900", hex(0x282a36)), Some(hex(0x282a36)));
        assert_eq!(Rgb::from_hex("#0008", WHITE), Some(hex(0x777777)));
        for junk in ["", "#", "#12345", "ansi256(245)", "red", "#gggggg", "rgb(1,2)", "#한글", "rgb(1,2,3", "#+1+2+3"]
        {
            assert_eq!(Rgb::parse(junk, BLACK), None, "{junk:?}");
        }
        assert_eq!(serde_json::to_string(&hex(0x0a0b0c)).unwrap(), "\"#0a0b0c\"");
    }

    #[test]
    fn mixing_and_contrast_give_the_numbers_of_the_desktop_app() {
        assert_eq!(BLACK.mix(WHITE, 0.5), hex(0x808080));
        assert_eq!(at("#ff0000").mix(at("#0000ff"), 1.), at("#0000ff"));
        assert!((BLACK.contrast(WHITE) - 21.).abs() < 0.01);
        assert_eq!(at("#cba6f7").ensure(WHITE, 7.), at("#514263"));
        assert_eq!(at("#3a3a5c").toward(WHITE, &[at("#101014")], 4.5, 0.05), at("#7f7f95"));
        assert_eq!(at("#3d2f13").ensure(WHITE, 3.9), at("#3d2f13"), "it can be read already");
        for (color, surface, min) in
            [("#fff8dc", "#ffffff", 3.9), ("#4f9e5e", "#ffffff", 4.5), ("#0053fd", "#161616", 4.5)]
        {
            assert!(at(color).ensure(at(surface), min).contrast(at(surface)) >= min);
            assert!(at(color).ensure_oklch(at(surface), min).contrast(at(surface)) >= min);
        }
    }

    #[test]
    fn the_ink_is_the_one_that_measures_better() {
        for color in ["#4f9e5e", "#cba6f7", "#ffffff", "#101014", "#0000f2"].map(at) {
            assert!(color.contrast(color.ink()) >= color.contrast(INK).max(color.contrast(WHITE)));
        }
        assert_eq!(at("#4f9e5e").ink(), INK, "brightness alone would say white");
    }

    #[test]
    fn a_colour_survives_the_way_through_oklch() {
        for color in ["#0053fd", "#2ea043", "#ffffff", "#000000", "#f2f200", "#808080"].map(at) {
            assert_eq!(color.oklch().rgb(), color);
        }
        assert_eq!(hue_delta(350., 10.), 20.);
        assert_eq!(hue_delta(10., 350.), -20.);
    }
}
