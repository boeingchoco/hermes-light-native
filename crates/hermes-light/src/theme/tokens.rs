//! The colours views draw with, and how they follow from a theme.

use super::color::{BLACK, Rgb, WHITE, hex};
use super::model::{Colors, Theme};
use super::registry::PORTAL;
use gpui_kit::{App, Global, Hsla, rgb, rgba};

/// Colours of the design that gpui-component's palette has no name for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tokens {
    pub dark: bool,
    pub canvas: Hsla,
    pub sidebar: Hsla,
    pub panel: Hsla,
    pub chat: Hsla,
    pub line: Hsla,
    pub line_menu: Hsla,
    pub line_field: Hsla,
    pub text: Hsla,
    pub text_soft: Hsla,
    pub text_soft2: Hsla,
    pub text_faint: Hsla,
    pub hover: Hsla,
    pub fill: Hsla,
    pub fill_strong: Hsla,
    /// Fill with `accent_ink` on it.
    pub accent: Hsla,
    pub accent_hover: Hsla,
    pub accent_pressed: Hsla,
    pub accent_ink: Hsla,
    /// Text, lines and marks.
    pub accent_text: Hsla,
    pub row_selected: Hsla,
    pub row_selected_line: Hsla,
    pub code_text: Hsla,
    pub card: Hsla,
    pub tool_card: Hsla,
    pub menu: Hsla,
    pub composer: Hsla,
    pub cta: Hsla,
    pub cta_ink: Hsla,
    pub ok: Hsla,
    pub warn: Hsla,
    pub bad: Hsla,
    /// The callout "Important".
    pub magenta: Hsla,
    /// Fill with white on it.
    pub bad_solid: Hsla,
    pub error_fill: Hsla,
    pub error_line: Hsla,
    pub scrim: Hsla,
    pub table: Hsla,
    pub table_head: Hsla,
    pub selection: Hsla,
}

impl Global for Tokens {}

fn c(hex: u32) -> Hsla {
    rgb(hex).into()
}

fn ca(hex: u32) -> Hsla {
    rgba(hex).into()
}

impl From<Rgb> for Hsla {
    fn from(color: Rgb) -> Self {
        let [r, g, b] = color.0.map(u32::from);
        c(r << 16 | g << 8 | b)
    }
}

pub fn solid(color: Hsla) -> Rgb {
    let color = gpui_kit::Rgba::from(color);
    Rgb([color.r, color.g, color.b].map(|value| (value * 255.).round() as u8))
}

/// `color` as a tint of what lies under it.
fn glass(color: Rgb, alpha: f64) -> Hsla {
    Hsla { a: alpha as f32, ..color.into() }
}

impl Tokens {
    pub fn get(cx: &App) -> Tokens {
        *cx.global::<Tokens>()
    }

    /// The colours of `theme` for a mode.
    pub fn of(theme: &Theme, dark: bool) -> Tokens {
        let colors = theme.palette(dark);
        if !Self::is_drawn(theme) {
            return Self::derived(&colors);
        }
        let drawn = if colors.is_dark() { Self::dark() } else { Self::light() };
        match theme.picked_accent() {
            Some(accent) => drawn.with_accent(accent, &colors),
            None => drawn,
        }
    }

    #[cfg(test)]
    pub fn drawn(dark: bool) -> Tokens {
        if dark { Self::dark() } else { Self::light() }
    }

    /// The colours of the default theme are not made by a rule. With another accent they stay.
    pub fn is_drawn(theme: &Theme) -> bool {
        theme.accent_of.as_deref().unwrap_or(&theme.name) == PORTAL
    }

    fn light() -> Self {
        Self {
            dark: false,
            canvas: c(0xf2f2f2),
            sidebar: c(0xf2f2f2),
            panel: c(0xfdfdfd),
            chat: c(0xf4f4f4),
            line: ca(0x1414141a),
            line_menu: ca(0x15151524),
            line_field: ca(0x16161952),
            text: c(0x171719),
            text_soft: ca(0x161619cc),
            text_soft2: ca(0x181819b8),
            text_faint: ca(0x171719a3),
            hover: ca(0x1a1a1a0a),
            fill: ca(0x0000000a),
            fill_strong: ca(0x1414141a),
            accent: c(0x0000f2),
            accent_hover: c(0x0303d4),
            accent_pressed: c(0x0000c2),
            accent_ink: c(0xffffff),
            accent_text: c(0x0000f2),
            row_selected: ca(0x0000ef1f),
            row_selected_line: ca(0x0000f261),
            code_text: ca(0x141414e0),
            card: c(0xfbfbfb),
            tool_card: ca(0x0000000d),
            menu: c(0xffffff),
            composer: c(0xffffff),
            cta: ca(0x171718e6),
            cta_ink: c(0xffffff),
            ok: c(0x0f6d4a),
            warn: c(0x8a4b00),
            bad: c(0xa22a20),
            magenta: c(0x8a1a8f),
            bad_solid: c(0xa22a20),
            error_fill: ca(0xb3264014),
            error_line: ca(0xb4283c66),
            scrim: ca(0x00000033),
            table: c(0xffffff),
            table_head: ca(0xe8e8e859),
            selection: c(0x0000f2).opacity(0.28),
        }
    }

    fn dark() -> Self {
        Self {
            dark: true,
            canvas: c(0x06060a),
            sidebar: c(0x06060a),
            panel: c(0x11111c),
            chat: c(0x0d0d19),
            line: ca(0xebebeb1a),
            line_menu: ca(0xf1f1f124),
            line_field: ca(0xf2f2f23d),
            text: c(0xf2f2f2),
            text_soft: ca(0xf1f1f1b3),
            text_soft2: ca(0xf2f2f2a3),
            text_faint: ca(0xf2f2f299),
            hover: ca(0xffffff0a),
            fill: ca(0xebebeb0d),
            fill_strong: ca(0xebebeb1a),
            accent: c(0x0000f2),
            accent_hover: c(0x2222f2),
            accent_pressed: c(0x0000c2),
            accent_ink: c(0xffffff),
            accent_text: c(0x8585ff),
            row_selected: c(0x1f202c),
            row_selected_line: ca(0xf2f2f229),
            code_text: ca(0xffffffe0),
            card: c(0x191925),
            tool_card: ca(0x1b1b39aa),
            menu: c(0x202033),
            composer: c(0x17172f),
            cta: ca(0xf2f2f2e6),
            cta_ink: c(0x17172f),
            ok: ca(0x00f27a99),
            warn: c(0xf2c230),
            bad: c(0xff7373),
            magenta: c(0xe58bf5),
            bad_solid: c(0xa22a20),
            error_fill: ca(0xf299a614),
            error_line: ca(0xf0949e66),
            scrim: ca(0x00000080),
            table: c(0x202033),
            table_head: ca(0x1d1d2059),
            selection: c(0x8585ff).opacity(0.28),
        }
    }

    /// The hand-drawn colours with another accent.
    fn with_accent(self, accent: Rgb, colors: &Colors) -> Self {
        // A black accent would be lost on the dark ground.
        let accent = if accent.contrast(colors.background) < 1.5 { colors.primary } else { accent };
        let fill = Fill::new(accent, WHITE, colors.foreground);
        let selected = if self.dark {
            self
        } else {
            Self { row_selected: glass(accent, 0.12), row_selected_line: glass(accent, 0.38), ..self }
        };
        let grounds = [self.canvas, self.panel, self.chat, self.card, self.menu].map(solid);
        let grounds = [grounds, grounds.map(|ground| ground.mix(colors.foreground, 0.05))].concat();
        let mark = accent_text(colors.primary, &grounds, if self.dark { WHITE } else { BLACK });
        Self {
            accent: fill.color.into(),
            accent_hover: fill.hover.into(),
            accent_pressed: fill.pressed.into(),
            accent_ink: fill.ink.into(),
            accent_text: mark.into(),
            selection: selection(mark, colors.foreground, colors.background),
            ..selected
        }
    }

    /// What the style sheets of the desktop app make of the colours of a theme (`[data-custom-skin]`). They leave it to
    /// the theme that text can be read. Here a text goes towards white or black until it can.
    fn derived(colors: &Colors) -> Self {
        let pole = pole(colors);
        let dark = pole == WHITE;
        let by = |on_dark: f64, on_light: f64| if dark { on_dark } else { on_light };
        let one = |on_dark: u32, on_light: u32| hex(if dark { on_dark } else { on_light });
        // An imported theme can have a grey ground, or light panels on a dark one. Such a surface moves until there is a
        // text colour for it.
        let ground = |color: Rgb, to: Rgb| {
            let mut steps = (0..20).map(|step| color.mix(to, f64::from(step) * 0.05));
            steps.find(|color| carries(*color, pole)).unwrap_or(to)
        };
        let chat = ground(colors.background, if dark { BLACK } else { WHITE });
        let window = chat.mix(one(0x0d0d0e, 0xf3f3f3), by(0.26, 0.08));
        let canvas = ground(colors.window.unwrap_or(window), chat);
        let sidebar = ground(colors.sidebar_background, chat);
        let card = ground(chat.mix(colors.foreground, 0.04), chat);
        let menu = ground(one(0x161618, 0xfcfcfc).mix(colors.popover, by(0.46, 0.28)), chat);
        let muted = ground(colors.muted, chat);
        let (error, error_fill) = (one(0xf299a6, 0xb32640), 0.08);

        // Where text lies: on each ground, on a fill there, and on a second one in that, such as code in a bubble.
        let grounds = [chat, canvas, sidebar, card, menu];
        let readable = |color: Rgb, on: &[Rgb]| color.toward(pole, on, 4.5, 0.05);
        let stacked = grounds.map(|ground| ground.mix(pole, STACKED));
        let text = readable(colors.foreground, &[grounds, stacked].concat());
        let filled = grounds.map(|ground| ground.mix(text, 0.05));
        let grounds = [&grounds[..], &filled, &[chat.mix(error, error_fill), card.mix(muted, 0.35)]].concat();
        let faded = |alpha: f64, min: f64| {
            let mut steps = (0..20).map(|step| alpha + f64::from(step) * 0.05).take_while(|alpha| *alpha < 1.);
            let clear = |alpha: &f64| grounds.iter().all(|ground| ground.mix(text, *alpha).contrast(*ground) >= min);
            glass(text, steps.find(clear).unwrap_or(1.))
        };
        let accent = accent_text(colors.primary, &grounds, pole);
        // An item of a menu that destroys something has a tint of its own colour under the pointer.
        let red = readable(one(0xff7373, 0xa22a20), &grounds);
        let mut reds = (0..20).map(|step| red.mix(pole, f64::from(step) * 0.05));
        let bad = reds.find(|red| red.contrast(menu.mix(*red, 0.12)) >= 4.5).unwrap_or(pole);
        let fill = Fill::new(colors.primary, colors.primary_foreground, text);
        let button = chat.mix(text, 0.9);
        Self {
            dark,
            canvas: canvas.into(),
            sidebar: sidebar.into(),
            panel: card.into(),
            chat: chat.into(),
            line: glass(text, 0.1),
            line_menu: glass(text, 0.14),
            line_field: glass(text, by(0.24, 0.32)),
            text: text.into(),
            text_soft: faded(by(0.7, 0.8), 4.5),
            text_soft2: faded(by(0.64, 0.72), 4.5),
            text_faint: faded(by(0.6, 0.64), 3.),
            hover: glass(text, 0.04),
            fill: glass(text, by(0.05, 0.04)),
            fill_strong: glass(text, 0.1),
            accent: fill.color.into(),
            accent_hover: fill.hover.into(),
            accent_pressed: fill.pressed.into(),
            accent_ink: fill.ink.into(),
            accent_text: accent.into(),
            row_selected: glass(text, 0.1),
            row_selected_line: glass(text, by(0.18, 0.26)),
            code_text: readable(chat.mix(one(0xffffff, 0x141414), 0.88), &stacked).into(),
            card: card.into(),
            tool_card: glass(text, 0.04),
            menu: menu.into(),
            composer: menu.into(),
            cta: glass(text, 0.9),
            cta_ink: [menu, WHITE].into_iter().find(|ink| ink.contrast(button) >= 4.5).unwrap_or(BLACK).into(),
            ok: readable(one(0x4fd69b, 0x0f6d4a), &grounds).into(),
            warn: readable(one(0xf2c230, 0x8a4b00), &grounds).into(),
            bad: bad.into(),
            magenta: readable(one(0xe58bf5, 0x8a1a8f), &grounds).into(),
            bad_solid: c(0xa22a20),
            error_fill: glass(error, error_fill),
            error_line: glass(one(0xf0949e, 0xb4283c), 0.4),
            scrim: ca(if dark { 0x00000080 } else { 0x00000033 }),
            table: card.into(),
            table_head: glass(muted, 0.35),
            selection: selection(accent, text, chat),
        }
    }
}

/// White or black: where a text colour goes to be read in a theme. That is the side its own text is on, if there are
/// colours for this ground there.
fn pole(colors: &Colors) -> Rgb {
    let ground = colors.background;
    let own = if colors.foreground.brightness() > ground.brightness() { [WHITE, BLACK] } else { [BLACK, WHITE] };
    own.into_iter().find(|pole| carries(ground, *pole)).unwrap_or(own[0])
}

/// Whether text can be read on `ground`, with its fills, when it goes all the way to `pole`.
fn carries(ground: Rgb, pole: Rgb) -> bool {
    pole.contrast(ground.mix(pole, STACKED)) >= 4.5
}

/// How much text colour the strongest fill in another fill holds.
const STACKED: f64 = 0.15;

/// The accent as a text colour. It keeps its hue as long as it can, so that a link still looks like one.
fn accent_text(accent: Rgb, grounds: &[Rgb], pole: Rgb) -> Rgb {
    accent.lighten_on(grounds, 4.5, pole == WHITE).toward(pole, grounds, 4.5, 0.05)
}

/// The mark on selected text. It gets weaker where the text would be hard to read on it, but never too weak to be seen.
fn selection(accent: Rgb, text: Rgb, ground: Rgb) -> Hsla {
    let steps = [0.28, 0.24, 0.2, 0.16];
    let clear = |alpha: &f64| text.contrast(ground.mix(accent, *alpha)) >= 4.5;
    glass(accent, steps.into_iter().find(clear).unwrap_or(0.16))
}

/// A button in the accent.
struct Fill {
    color: Rgb,
    hover: Rgb,
    pressed: Rgb,
    ink: Rgb,
}

impl Fill {
    /// `ink` if it can be read there, or else black or white. `text` is what the button leans to under the pointer.
    fn new(color: Rgb, ink: Rgb, text: Rgb) -> Self {
        let ink = if ink.contrast(color) >= 4.5 { ink } else { color.ink() };
        // In the middle of the scale neither black nor white is enough.
        let away = if ink.brightness() > 0.5 { BLACK } else { WHITE };
        let color = color.toward(away, &[ink], 4.5, 0.05);
        let clear = |color: &Rgb| ink.contrast(*color) >= 4.5;
        let hover = Some(color.mix(text, 0.14)).filter(clear).unwrap_or(color.mix(away, 0.14));
        let pressed = Some(color.mix(BLACK, 0.2)).filter(clear).unwrap_or(color.mix(away, 0.2));
        Fill { color, hover, pressed, ink }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::accent::SWATCHES;
    use crate::theme::registry::BUILT_IN;
    use gpui_kit::component::ThemeColor;
    use std::prelude::v1::test;

    /// What is seen when `color` lies over `ground`.
    fn over(ground: Rgb, color: Hsla) -> Rgb {
        ground.mix(solid(color), f64::from(color.a))
    }

    /// Everything that cannot be read well enough, with the contrast it has.
    fn flaws(t: &Tokens) -> Vec<(&'static str, &'static str, f64)> {
        let plain = [
            ("canvas", solid(t.canvas)),
            ("sidebar", solid(t.sidebar)),
            ("chat", solid(t.chat)),
            ("card", solid(t.card)),
            ("panel", solid(t.panel)),
            ("menu", solid(t.menu)),
            ("composer", solid(t.composer)),
        ];
        let (chat, sidebar, menu) = (solid(t.chat), solid(t.sidebar), solid(t.menu));
        let bubble = over(chat, t.fill);
        let filled = [
            ("bubble", bubble),
            ("tool card", over(chat, t.tool_card)),
            ("error", over(chat, t.error_fill)),
            ("table", solid(t.table)),
            ("table head", over(solid(t.table), t.table_head)),
        ];
        let hovered = [("menu hover", over(menu, t.hover)), ("row hover", over(sidebar, t.hover))];
        let strong = [
            ("selected row", over(sidebar, t.row_selected)),
            ("code in a bubble", over(bubble, t.fill_strong)),
            ("menu choice", over(menu, t.fill_strong)),
            ("code", over(chat, t.fill_strong)),
        ];
        let mut found = Vec::new();
        let mut check = |what, on: &[(&'static str, Rgb)], color: Hsla, min: f64| {
            for (name, ground) in on {
                let contrast = over(*ground, color).contrast(*ground);
                // Eight bits are too few for the last digit.
                if contrast < min - 0.02 {
                    found.push((what, *name, contrast));
                }
            }
        };
        let calm: Vec<_> = plain.into_iter().chain(filled).collect();
        let quiet: Vec<_> = calm.iter().copied().chain(hovered).collect();
        let all: Vec<_> = quiet.iter().copied().chain(strong).collect();
        check("text", &all, t.text, 4.5);
        check("code", &all, t.code_text, 4.5);
        check("link", &calm, t.accent_text, 4.5);
        check("accent mark", &all, t.accent_text, 3.);
        check("soft", &quiet, t.text_soft, 4.5);
        check("soft2", &quiet, t.text_soft2, 4.5);
        for (what, color) in [("ok", t.ok), ("warn", t.warn), ("bad", t.bad)] {
            check(what, &calm, color, 4.5);
        }
        check("faint", &quiet, t.text_faint, 3.);
        let accent =
            [("accent", solid(t.accent)), ("hover", solid(t.accent_hover)), ("pressed", solid(t.accent_pressed))];
        check("ink", &accent, t.accent_ink, 4.5);
        check("cta", &[("cta", over(chat, t.cta))], t.cta_ink, 4.5);
        // gpui-component draws these from its own palette.
        let mut k = *if t.dark { ThemeColor::dark() } else { ThemeColor::light() };
        crate::theme::color_components(t, &mut k);
        let menu = solid(k.popover);
        let tinted = over(menu, Hsla { a: k.danger.a * 0.12, ..k.danger });
        check("delete", &[("menu", menu), ("menu under the pointer", tinted)], k.danger, 4.5);
        let button = |fill| over(menu, fill);
        let remove = [
            ("button", button(k.button_danger)),
            ("button under the pointer", button(k.button_danger_hover)),
            ("pressed button", button(k.button_danger_active)),
        ];
        check("remove", &remove, k.button_danger_foreground, 4.5);
        let close = [("under the pointer", solid(k.danger)), ("pressed", solid(k.danger_active))];
        check("close the window", &close, k.danger_foreground, 3.);
        check(
            "selected text",
            &[("selection", over(chat, t.selection))],
            t.text,
            if t.selection.a > 0.17 { 4.5 } else { 3.8 },
        );
        found
    }

    #[test]
    fn text_can_be_read_in_every_built_in_theme() {
        let mut bad = Vec::new();
        for theme in BUILT_IN.iter() {
            for dark in [false, true] {
                let tokens = Tokens::of(theme, dark);
                assert_eq!(tokens.dark, theme.palette(dark).is_dark());
                let found = flaws(&tokens);
                if !found.is_empty() {
                    bad.push(format!("{} {dark}: {found:.2?}", theme.name));
                }
            }
        }
        assert!(bad.is_empty(), "{}", bad.join("\n"));
    }

    #[test]
    fn text_can_be_read_with_every_accent() {
        let mut bad = Vec::new();
        for theme in BUILT_IN.iter() {
            for (id, light, dark) in SWATCHES {
                for (mode, accent) in [(false, light), (true, dark), (false, dark), (true, light)] {
                    let found = flaws(&Tokens::of(&theme.with_accent(accent), mode));
                    if !found.is_empty() {
                        bad.push(format!("{} {id} {accent} {mode}: {found:.2?}", theme.name));
                    }
                }
            }
        }
        assert!(bad.is_empty(), "{}", bad.join("\n"));
    }

    /// Any three colours can come from an imported theme or from a server.
    #[test]
    fn text_can_be_read_in_odd_themes() {
        let some = [0x000000, 0xffffff, 0x808080, 0xff0000, 0x00ff00, 0x0000ff, 0xffff00, 0x002b36, 0xfdf6e3].map(hex);
        for background in some {
            for foreground in some {
                for accent in some {
                    for dark in [false, true] {
                        let mut colors = Colors::seeded(background, foreground, accent, dark);
                        (colors.sidebar_background, colors.popover) = (accent, foreground);
                        let found = flaws(&Tokens::derived(&colors));
                        assert!(found.is_empty(), "{background} {foreground} {accent} {dark}: {found:.2?}");
                    }
                }
            }
        }
    }

    #[test]
    fn the_default_theme_keeps_its_drawn_colours() {
        let portal = &BUILT_IN[0];
        assert_eq!((Tokens::of(portal, false), Tokens::of(portal, true)), (Tokens::light(), Tokens::dark()));
        let green = Tokens::of(&portal.with_accent(hex(0x2ea043)), true);
        assert_eq!(green.accent, hex(0x2ea043).into());
        assert_eq!(
            (green.chat, green.text, green.row_selected),
            (Tokens::dark().chat, Tokens::dark().text, Tokens::dark().row_selected)
        );
    }
}
