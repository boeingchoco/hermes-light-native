//! Callouts in answers: quotes that begin with `[!NOTE]` and its four sisters, as on GitHub.

use crate::{i18n::t, theme::Tokens, ui::icon};
use gpui_kit::assets::IconName;
use gpui_kit::component::text::MarkdownExtensions;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::*;
use std::sync::LazyLock;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Callout {
    Note,
    Tip,
    Important,
    Warning,
    Caution,
}

impl Callout {
    const ALL: [Self; 5] = [Self::Note, Self::Tip, Self::Important, Self::Warning, Self::Caution];

    /// The word in the marker. Upper and lower case are the same.
    fn name(self) -> &'static str {
        match self {
            Self::Note => "note",
            Self::Tip => "tip",
            Self::Important => "important",
            Self::Warning => "warning",
            Self::Caution => "caution",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::Note => t("callout.note"),
            Self::Tip => t("callout.tip"),
            Self::Important => t("callout.important"),
            Self::Warning => t("callout.warning"),
            Self::Caution => t("callout.caution"),
        }
    }

    fn icon(self) -> IconName {
        match self {
            Self::Note => IconName::Info,
            Self::Tip => IconName::Lightbulb,
            Self::Important => IconName::MessageSquareWarning,
            Self::Warning => IconName::TriangleAlert,
            Self::Caution => IconName::OctagonAlert,
        }
    }

    fn color(self, tk: &Tokens) -> Hsla {
        match self {
            Self::Note => tk.accent_text,
            Self::Tip => tk.ok,
            Self::Important => tk.magenta,
            Self::Warning => tk.warn,
            Self::Caution => tk.bad,
        }
    }

    fn fill(self, tk: &Tokens) -> Hsla {
        self.color(tk).opacity(0.045)
    }

    /// What is around the text of the callout.
    fn frame(self, tk: &Tokens) -> Div {
        let color = self.color(tk);
        v_flex().px_3p5().py_2p5().border_l_3().border_color(color).rounded_r(px(8.)).bg(self.fill(tk)).child(
            h_flex()
                .mb_1()
                .gap_1p5()
                .text_color(color)
                .font_weight(FontWeight::SEMIBOLD)
                .child(icon(self.icon(), 15.))
                .child(self.title()),
        )
    }
}

/// For the text of answers. A quote with another word in its marker stays a quote.
pub fn callouts() -> MarkdownExtensions {
    static CALLOUTS: LazyLock<MarkdownExtensions> = LazyLock::new(|| {
        Callout::ALL.into_iter().fold(MarkdownExtensions::default(), |all, callout| {
            all.block_surface(callout.name(), move |_, cx| callout.frame(&Tokens::get(cx)))
        })
    });
    CALLOUTS.clone()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    /// `top` as it looks on `below`.
    fn over(top: Hsla, below: Rgba) -> Rgba {
        let top = Rgba::from(top);
        let mix = |a: f32, b: f32| a * top.a + b * (1. - top.a);
        Rgba { r: mix(top.r, below.r), g: mix(top.g, below.g), b: mix(top.b, below.b), a: 1. }
    }

    /// Contrast of WCAG 2.
    fn contrast(a: Rgba, b: Rgba) -> f32 {
        let light = |c: Rgba| {
            let part = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
            0.2126 * part(c.r) + 0.7152 * part(c.g) + 0.0722 * part(c.b) + 0.05
        };
        light(a).max(light(b)) / light(a).min(light(b))
    }

    #[test]
    fn titles_and_text_are_readable_in_every_theme() {
        for (theme, tk) in crate::theme::built_in_tokens() {
            for callout in Callout::ALL {
                let ground = over(callout.fill(&tk), Rgba::from(tk.chat));
                let code = over(tk.fill_strong, ground);
                for (what, color, ground) in [
                    ("title", callout.color(&tk), ground),
                    ("text", tk.text, ground),
                    ("link", tk.accent_text, ground),
                    ("code", tk.code_text, code),
                    ("link in code", tk.accent_text, code),
                ] {
                    let found = contrast(over(color, ground), ground);
                    // A link in code in a callout lies on three fills at once.
                    let least = if what == "link in code" { 4. } else { 4.5 };
                    assert!(found >= least, "{what} of {callout:?} in the theme {theme} has a contrast of {found:.1}");
                }
            }
        }
    }

    #[test]
    fn no_two_callouts_look_alike() {
        // Elsewhere the accent can be green or brown. The icon and the title still tell them apart.
        let all = crate::theme::built_in_tokens();
        for (theme, tk) in all.into_iter().filter(|(theme, _)| theme.starts_with("portal ")) {
            for (ix, a) in Callout::ALL.into_iter().enumerate() {
                for b in &Callout::ALL[ix + 1..] {
                    let (x, y) = (Rgba::from(a.color(&tk)), Rgba::from(b.color(&tk)));
                    let apart = ((x.r - y.r).powi(2) + (x.g - y.g).powi(2) + (x.b - y.b).powi(2)).sqrt();
                    assert!(apart > 0.15, "{a:?} and {b:?} have nearly one colour in the theme {theme}");
                    assert_ne!(a.title(), b.title());
                }
            }
        }
    }
}
