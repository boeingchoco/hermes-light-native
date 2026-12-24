//! Another accent for a theme (`accents.ts` and `retint.ts` of the desktop app).

use super::color::{Oklch, Rgb, hex, hue_delta};
use super::model::{Colors, Theme};

/// Id and colour on a light and on a dark surface. The eighth swatch of the desktop app, its blue, means the accent that
/// the theme has by itself.
pub const SWATCHES: [(&str, Rgb, Rgb); 7] = [
    ("mono", hex(0x000000), hex(0xffffff)),
    ("green", hex(0x2ea043), hex(0x2ea043)),
    ("cyan", hex(0x00d5ff), hex(0x00d5ff)),
    ("violet", hex(0x8a2be2), hex(0x8a2be2)),
    ("pink", hex(0xe0218a), hex(0xe0218a)),
    ("red", hex(0xff073a), hex(0xff073a)),
    ("orange", hex(0xff6a00), hex(0xff6a00)),
];

const MARK: &str = "-accent-";

impl Theme {
    /// `self` with only the accent moved to `accent`, as a theme of its own: the profiles share the installed themes, so
    /// a colour of one must not change the look of another.
    pub fn with_accent(&self, accent: Rgb) -> Theme {
        if accent == self.light.primary {
            return self.clone();
        }
        Theme {
            name: format!("{}{MARK}{}", self.name, &accent.to_string()[1..]),
            label: format!("{} · {accent}", self.label),
            description: self.description.clone(),
            light: retint(&self.palette(false), accent),
            dark: Some(retint(&self.palette(true), accent)),
            accent_of: Some(self.name.clone()),
            file: None,
        }
    }

    /// For a copy of a skin: two profiles can each have a skin of that name, with other colours. `owner` is the one the
    /// skin belongs to.
    pub fn owned_by(mut self, owner: &str) -> Theme {
        if let Some((name, accent)) = self.name.rsplit_once(MARK) {
            self.name = format!("{name}@{owner}{MARK}{accent}");
        }
        self
    }

    /// The colour that was picked for this copy. Its palettes hold it only as far as it can be read there.
    pub fn picked_accent(&self) -> Option<Rgb> {
        self.accent_of.as_ref()?;
        Rgb::from_hex(self.name.rsplit_once(MARK)?.1, hex(0))
    }
}

/// Moves the accent of a palette and what is mixed from it. The neutral colours stay: with them every theme would turn
/// into one single tint.
fn retint(colors: &Colors, accent: Rgb) -> Colors {
    if accent == colors.primary {
        return *colors;
    }
    // Small labels are written in it.
    let seed = accent.ensure_oklch(colors.sidebar_background, 4.5);
    if seed == colors.primary {
        return *colors;
    }
    // A theme may use its accent in several shades. Each keeps its own.
    let moved = |slot: Rgb| {
        if slot == colors.primary {
            seed
        } else if belongs(slot, colors.primary) {
            Oklch { h: seed.oklch().h, ..slot.oklch() }.rgb()
        } else {
            slot
        }
    };
    Colors {
        primary: moved(colors.primary),
        ring: moved(colors.ring),
        midground: moved(colors.midground),
        composer_ring: moved(colors.composer_ring),
        accent: seed.mix_oklab(colors.background, 0.88),
        secondary: seed.mix_oklab(colors.background, 0.86),
        user_bubble: colors.card.mix_oklab(seed, 0.12),
        primary_foreground: seed.ink(),
        midground_foreground: seed.ink(),
        ..*colors
    }
}

/// Whether `slot` is a shade of the accent. The hue of a grey is noise, so a grey only belongs to a grey.
fn belongs(slot: Rgb, primary: Rgb) -> bool {
    const LEAST_CHROMA: f64 = 0.03;
    const WIDEST: f64 = 25.;
    let (slot, primary) = (slot.oklch(), primary.oklch());
    if slot.c < LEAST_CHROMA {
        return primary.c < LEAST_CHROMA;
    }
    hue_delta(primary.h, slot.h).abs() <= WIDEST
}
