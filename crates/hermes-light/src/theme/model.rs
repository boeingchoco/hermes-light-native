//! A theme in the shape of the desktop app's `DesktopTheme`: what a plugin contributes, what is saved here, and what is
//! built in are the same JSON. Fonts, terminal colours and style sheets in it are ignored.

use super::color::{BLACK, Rgb, WHITE, hex};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Theme {
    /// Unique, and what the settings remember.
    pub name: String,
    pub label: String,
    #[serde(default)]
    pub description: String,
    /// The only palette of a dark theme that has no `dark`.
    #[serde(rename = "colors")]
    pub light: Colors,
    #[serde(rename = "darkColors", default, skip_serializing_if = "Option::is_none")]
    pub dark: Option<Colors>,
    /// The theme this is a copy of, with another accent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accent_of: Option<String>,
    /// The file on this computer it was read from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Colors {
    pub background: Rgb,
    pub foreground: Rgb,
    pub card: Rgb,
    pub card_foreground: Rgb,
    pub muted: Rgb,
    pub muted_foreground: Rgb,
    pub popover: Rgb,
    pub popover_foreground: Rgb,
    pub primary: Rgb,
    pub primary_foreground: Rgb,
    pub secondary: Rgb,
    pub secondary_foreground: Rgb,
    pub accent: Rgb,
    pub accent_foreground: Rgb,
    pub border: Rgb,
    pub input: Rgb,
    pub ring: Rgb,
    pub midground: Rgb,
    pub midground_foreground: Rgb,
    pub composer_ring: Rgb,
    pub destructive: Rgb,
    pub destructive_foreground: Rgb,
    pub sidebar_background: Rgb,
    pub sidebar_border: Rgb,
    pub user_bubble: Rgb,
    pub user_bubble_border: Rgb,
    /// The canvas behind all panels, where it does not follow from the background. Only built-in themes have it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub window: Option<Rgb>,
}

impl Colors {
    /// The palette that follows from three colours, mixed as the desktop app does for an imported theme.
    pub fn seeded(background: Rgb, foreground: Rgb, accent: Rgb, dark: bool) -> Self {
        let step = |on_dark: f64, on_light: f64| background.mix(foreground, if dark { on_dark } else { on_light });
        let soft = |on_dark: f64, on_light: f64| accent.mix(background, if dark { on_dark } else { on_light });
        let (card, popover, border) = (step(0.04, 0.025), step(0.08, 0.05), step(0.16, 0.14));
        let destructive = hex(0xe25563);
        Colors {
            background,
            foreground,
            card,
            card_foreground: foreground,
            muted: step(0.06, 0.04),
            muted_foreground: foreground.mix(background, 0.45),
            popover,
            popover_foreground: foreground,
            primary: accent,
            primary_foreground: accent.ink(),
            secondary: soft(0.72, 0.86),
            secondary_foreground: foreground,
            accent: soft(0.82, 0.88),
            accent_foreground: foreground,
            border,
            input: step(0.1, 0.06),
            ring: accent,
            midground: accent,
            midground_foreground: accent.ink(),
            composer_ring: accent,
            destructive,
            destructive_foreground: destructive.ink(),
            sidebar_background: step(0.02, 0.012),
            sidebar_border: border,
            user_bubble: card.mix(accent, if dark { 0.18 } else { 0.12 }),
            user_bubble_border: border,
            window: None,
        }
    }

    /// Whether to draw with dark or with light tints. The palette decides, not the mode: some themes stay dark, or
    /// bright, in both.
    pub fn is_dark(&self) -> bool {
        self.background.brightness() <= 0.5
    }
}

/// How the importers tell a dark background.
pub fn is_dark(background: Rgb) -> bool {
    background.brightness() < 0.4
}

/// Background, foreground and primary have to be there. For the rest there is a colour that fits.
impl<'de> Deserialize<'de> for Colors {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let map = Map::<String, Value>::deserialize(deserializer)?;
        let read = |key: &str, backdrop: Rgb| Rgb::parse(map.get(key)?.as_str()?, backdrop);
        let needed = |key: &'static str| serde::de::Error::missing_field(key);
        let background = read("background", BLACK).ok_or_else(|| needed("background"))?;
        let take = |key: &str| read(key, background);
        let foreground = take("foreground").ok_or_else(|| needed("foreground"))?;
        let primary = take("primary").ok_or_else(|| needed("primary"))?;
        let or = |key: &str, other: Rgb| take(key).unwrap_or(other);
        let seeded = Colors::seeded(background, foreground, primary, is_dark(background));
        let ring = or("ring", primary);
        let midground = or("midground", ring);
        let border = or("border", seeded.border);
        let destructive = or("destructive", seeded.destructive);
        let popover = or("popover", seeded.popover);
        Ok(Colors {
            background,
            foreground,
            card: or("card", seeded.card),
            card_foreground: or("cardForeground", foreground),
            muted: or("muted", seeded.muted),
            muted_foreground: or("mutedForeground", seeded.muted_foreground),
            popover,
            popover_foreground: or("popoverForeground", foreground),
            primary,
            primary_foreground: or("primaryForeground", seeded.primary_foreground),
            secondary: or("secondary", seeded.secondary),
            secondary_foreground: or("secondaryForeground", foreground),
            accent: or("accent", seeded.accent),
            accent_foreground: or("accentForeground", foreground),
            border,
            input: or("input", seeded.input),
            ring,
            midground,
            midground_foreground: or("midgroundForeground", midground.ink()),
            composer_ring: or("composerRing", midground),
            destructive,
            destructive_foreground: or("destructiveForeground", destructive.ink()),
            sidebar_background: or("sidebarBackground", background),
            sidebar_border: or("sidebarBorder", border),
            user_bubble: or("userBubble", popover),
            user_bubble_border: or("userBubbleBorder", border),
            window: take("window"),
        })
    }
}

impl Theme {
    /// Whether it was made from a skin of a server.
    pub fn is_skin(&self) -> bool {
        self.description == super::skin::ABOUT
    }

    /// A theme with one look for both modes.
    pub fn single(name: String, label: String, description: String, colors: Colors) -> Self {
        Theme { name, label, description, light: colors, dark: Some(colors), accent_of: None, file: None }
    }

    /// The colours for a mode. A theme that is dark only gets a light palette made of its accent.
    pub fn palette(&self, dark: bool) -> Colors {
        match self.dark {
            Some(colors) if dark => colors,
            None if !dark => self.lightened(),
            _ => self.light,
        }
    }

    fn lightened(&self) -> Colors {
        let (accent, midground) = (self.light.ring, self.light.midground);
        let soft = WHITE.mix(accent, 0.1);
        let border = hex(0xececef).mix(accent, 0.14);
        let ink = hex(0x161616);
        let soft_ink = hex(0x2a2a2a).mix(accent, 0.34);
        Colors {
            background: WHITE,
            foreground: ink,
            card: WHITE,
            card_foreground: ink,
            muted: WHITE.mix(accent, 0.06),
            muted_foreground: hex(0x6b6b70).mix(accent, 0.16),
            popover: WHITE,
            popover_foreground: ink,
            primary: accent,
            primary_foreground: accent.ink(),
            secondary: soft,
            secondary_foreground: soft_ink,
            accent: soft,
            accent_foreground: soft_ink,
            border,
            input: hex(0xe2e2e6).mix(accent, 0.18),
            ring: accent,
            midground,
            midground_foreground: midground.ink(),
            composer_ring: midground,
            destructive: hex(0xb94a3a),
            destructive_foreground: WHITE,
            sidebar_background: hex(0xfafafa).mix(accent, 0.05),
            sidebar_border: border,
            user_bubble: soft,
            user_bubble_border: border,
            window: None,
        }
    }
}
