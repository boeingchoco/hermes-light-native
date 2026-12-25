use super::*;
use gpui_kit::{
    AbsoluteLength, AlignContent, AlignItems, DefiniteLength, Display, FlexDirection, FontWeight, Length, Position, px,
    relative, rems, rgb,
};
use serde_json::json;
use std::prelude::v1::test;

const SCENE: Room = Room { width: 1024., height: 768., rem: 16. };
fn scene() -> Scene {
    Scene { room: SCENE, tk: Tokens::drawn(false) }
}
fn read(class: &str, style: Value) -> Style {
    let look = Look { class: class.into(), style: style.as_object().unwrap().clone(), hover: Default::default() };
    Style::read(&look, &scene())
}
fn classes(class: &str) -> Style {
    read(class, json!({}))
}
fn css(style: Value) -> Style {
    read("", style)
}
fn rem(n: f32) -> DefiniteLength {
    rems(n).into()
}

#[test]
fn classes_and_declarations_come_to_the_same() {
    for (class, style) in [
        (
            "flex flex-col items-center justify-between gap-2",
            json!({"display":"flex","flexDirection":"column","alignItems":"center","justifyContent":"space-between","gap":"0.5rem"}),
        ),
        ("p-3", json!({"padding":"0.75rem"})),
        ("px-1.5 py-0.5", json!({"padding":"0.125rem 0.375rem"})),
        ("mt-1 -ml-px mx-auto", json!({"marginTop":"4px","margin":"0.25rem auto 0 auto"})),
        ("w-1/2 max-w-md min-w-0 h-7", json!({"width":"50%","maxWidth":"28rem","minWidth":0,"height":"1.75rem"})),
        ("grid grid-cols-3", json!({"display":"grid","gridTemplateColumns":"repeat(3, 1fr)"})),
        ("grid-cols-[64px_1fr_auto]", json!({"gridTemplateColumns":"64px minmax(0,1fr) auto"})),
        (
            "text-[0.6875rem] font-semibold text-center uppercase",
            json!({"fontSize":"11px","fontWeight":600,"textAlign":"center","textTransform":"uppercase"}),
        ),
        (
            "text-(--ui-text-tertiary) bg-(--ui-bg-elevated)",
            json!({"color":"var(--ui-text-tertiary)","background":"var(--ui-bg-elevated)"}),
        ),
        (
            "border border-(--ui-stroke-secondary) rounded-md",
            json!({"border":"1px solid var(--ui-stroke-secondary)","borderRadius":"0.375rem"}),
        ),
        ("border-b border-dashed", json!({"borderBottom":"1px dashed"})),
        ("truncate", json!({"overflow":"hidden","textOverflow":"ellipsis","whiteSpace":"nowrap"})),
        ("overflow-y-auto opacity-60", json!({"overflowY":"auto","opacity":0.6})),
        ("bg-foreground/5", json!({"backgroundColor":"color-mix(in srgb, var(--foreground) 5%, transparent)"})),
        ("flex-1 shrink-0", json!({"flex":"1 0 0%"})),
        (
            "whitespace-pre-wrap leading-relaxed font-mono",
            json!({"whiteSpace":"pre-wrap","lineHeight":1.625,"fontFamily":"ui-monospace, Menlo"}),
        ),
        (
            "line-clamp-2 italic underline",
            json!({"WebkitLineClamp":2,"fontStyle":"italic","textDecoration":"underline"}),
        ),
        ("absolute inset-0 top-2", json!({"position":"absolute","inset":0,"top":"0.5rem"})),
        ("size-3.5 [grid-column:1/-1]", json!({"width":"0.875rem","height":"0.875rem","gridColumn":"1 / -1"})),
    ] {
        let (a, b) = (classes(class), css(style));
        if class.starts_with("mt-1") {
            assert_eq!(a.base.margin.top, Some(rems(0.25).into()));
            assert_eq!(b.base.margin.right, Some(Length::Auto));
            continue;
        }
        assert_eq!(a, b, "{class}");
        assert_ne!(a, Style::default(), "{class}");
    }
}

#[test]
fn the_parts_reach_the_layout() {
    let style = classes("inline-flex flex-wrap items-baseline px-2 pr-1 w-full h-px text-sm leading-4 font-medium");
    assert_eq!(style.base.display, Some(Display::Flex));
    assert_eq!(style.inline, Some(true));
    assert_eq!(style.base.align_items, Some(AlignItems::Baseline));
    assert_eq!((style.base.padding.left, style.base.padding.right), (Some(rem(0.5)), Some(rem(0.25))));
    assert_eq!(style.base.size.width, Some(relative(1.).into()));
    assert_eq!(style.base.size.height, Some(px(1.).into()));
    assert_eq!(style.base.text.font_size, Some(AbsoluteLength::from(rems(0.875))));
    assert_eq!(style.base.text.line_height, Some(rem(1.)));
    assert_eq!(style.base.text.font_weight, Some(FontWeight::MEDIUM));
    let style = css(json!({"flexFlow":"column wrap","placeItems":"center","margin":"-4px auto","display":"none"}));
    assert_eq!(style.base.flex_direction, Some(FlexDirection::Column));
    assert_eq!(
        (style.base.align_items, style.base.justify_content),
        (Some(AlignItems::Center), Some(AlignContent::Center))
    );
    assert_eq!(style.base.margin.top, Some(px(-4.).into()));
    assert_eq!(style.base.margin.left, Some(Length::Auto));
    assert_eq!(style.base.display, Some(Display::None));
    assert_eq!(classes("fixed inset-0").base.position, Some(Position::Absolute));
    assert_eq!(classes("space-y-2").between[1], css(json!({"betweenRows":"0.5rem"})).between[1]);
}

#[test]
fn narrow_forms_win_over_wide_ones_and_the_window_decides() {
    assert_eq!(classes("pt-1 p-4"), classes("p-4 pt-1"));
    assert_eq!(classes("md:grid-cols-2 grid-cols-1").columns, Some(Columns::Equal(2)));
    assert_eq!(classes("xl:grid-cols-4 grid-cols-1").columns, Some(Columns::Equal(1)));
    assert_eq!(classes("max-md:hidden dark:hidden focus:hidden group-hover:hidden data-[x]:hidden"), Style::default());
    let style = classes("hover:bg-(--chrome-action-hover) hover:text-foreground");
    let hover = style.hover.unwrap();
    assert_eq!(hover.background, Some(scene().tk.hover.into()));
    assert_eq!(hover.text.color, Some(scene().tk.text));
    assert_eq!(style.base.background, None);
}

#[test]
fn a_grid_knows_its_columns() {
    let of = |template: &str| css(json!({"gridTemplateColumns": template}));
    assert_eq!(of("1fr 1fr").columns, Some(Columns::Equal(2)));
    let style = of("auto minmax(0, 2fr) 1fr minmax(80px,auto)");
    assert_eq!(style.columns, None);
    assert!(
        matches!(style.tracks[..], [Track::Fit, Track::Share(a), Track::Share(b), Track::Fixed(_)] if a == 2. && b == 1.)
    );
    assert!(matches!(of("repeat(auto-fit, minmax(min(100%, 220px), 1fr))").columns, Some(Columns::Fill(_))));
    assert!(matches!(of("repeat(auto-fill, minmax(16rem, 1fr))").columns, Some(Columns::Fill(w)) if w.rem == 16.));
    for bad in ["", "none", "repeat(0,1fr)", "subgrid", "[a] 1fr", "NaNfr"] {
        assert_eq!(of(bad), Style::default(), "{bad}");
    }
    assert_eq!(classes("col-span-2").span, Some(2));
    assert_eq!(classes("col-span-full").span, Some(0));
}

#[test]
fn colours_come_from_the_theme_or_from_numbers() {
    let tk = scene().tk;
    let ink = |text: &str| color(text, Tone::Ink, &tk);
    assert_eq!(ink("var(--ui-text-primary)"), Some(tk.text));
    assert_eq!(ink("var(--dt-destructive)"), Some(tk.bad));
    assert_eq!(color("var(--primary)", Tone::Fill, &tk), Some(tk.accent));
    assert_eq!(ink("var(--mine, #0a0b0c)"), Some(rgb(0x0a0b0c).into()));
    assert_eq!(ink("var(--mine,var(--ui-red))"), Some(tk.bad));
    for (text, hex) in [
        ("#f80", 0xff8800),
        ("rgb(255, 136, 0)", 0xff8800),
        ("rgb(100% 0% 0% / 1)", 0xff0000),
        ("hsl(120deg 100% 50%)", 0x00ff00),
        ("color-mix(in srgb, white 50%, black)", 0x808080),
        ("oklch(1 0 0)", 0xffffff),
        ("tomato", 0xff6347),
    ] {
        let (is, want) = (gpui_kit::Rgba::from(ink(text).unwrap()), rgb(hex));
        let far = (is.r - want.r).abs().max((is.g - want.g).abs()).max((is.b - want.b).abs());
        assert!(far < 0.01, "{text}: {is:?}");
    }
    let red = ink("color-mix(in srgb, #ff0000 10%, transparent)").unwrap();
    assert!((red.a - 0.1).abs() < 0.001 && red.s == 1.);
    for bad in
        ["", "var(--unknown)", "rgb(1,2)", "#12", "url(x)", "rgb(NaN,0,0)", "color-mix(red,blue)", "currentColor"]
    {
        assert_eq!(ink(bad), None, "{bad}");
    }
    assert!(classes("text-amber-400 bg-red-500/10 border-transparent").base.border_color.is_some());
    assert_eq!(classes("text-current bg-nowhere"), Style::default());
}

#[test]
fn numbers_are_bounded_and_nonsense_is_left_out() {
    for style in [
        json!({"width":"1e9px"}),
        json!({"width":"-4px"}),
        json!({"padding":"-1px"}),
        json!({"padding":"1px 2px 3px 4px 5px"}),
        json!({"fontWeight":"9000"}),
        json!({"color":"expression(1)"}),
        json!({"gap":"NaNpx"}),
        json!({"height":"calc(1px / 0)"}),
        json!({"background":"url(https://example.org/x.png)"}),
        json!({"display":true,"width":{"a":1}}),
        json!({"nowhere":"1px"}),
    ] {
        assert_eq!(css(style.clone()), Style::default(), "{style}");
    }
    let size = |text: &str| parts::length(text, SCENE).map(|l| (l.px, l.rem, l.share));
    assert_eq!(size("min(420px, 92vw)"), Some((420., 0., 0.)));
    assert_eq!(size("clamp(1rem, 50vw, 20rem)"), Some((0., 20., 0.)));
    assert_eq!(size("calc(100% - 2rem)"), Some((0., -2., 1.)));
    assert_eq!(size("calc(var(--spacing) * 3)"), Some((0., 0.75, 0.)));
    assert_eq!(size("calc(100vh - 120px)"), Some((648., 0., 0.)));
    // Too small to read, and far too big.
    assert_eq!(css(json!({"fontSize":"3px"})).base.text.font_size, Some(rems(0.625).into()));
    assert_eq!(css(json!({"fontSize":"900px"})).base.text.font_size, Some(rems(6.).into()));
    assert_eq!(css(json!({"opacity":7})).base.opacity, Some(1.));
    let long = "p-1 ".repeat(5000);
    assert_eq!(classes(&long), classes("p-1"));
}

#[test]
fn a_number_is_finite_in_every_place() {
    for style in [
        json!({"flex":"NaN 1 0px"}),
        json!({"flex":"infinity"}),
        json!({"flexGrow":"inf"}),
        json!({"opacity":"NaN%"}),
        json!({"opacity":"-infinity"}),
        json!({"aspectRatio":"NaN / 1"}),
        json!({"fontWeight":"NaN"}),
        json!({"lineHeight":"NaN"}),
        json!({"gridTemplateColumns":"NaNfr 1fr"}),
        json!({"width":"calc(1px * NaN)"}),
        json!({"color":"hsl(NaN 50% 50%)"}),
    ] {
        assert_eq!(css(style.clone()), Style::default(), "{style}");
    }
    assert_eq!(css(json!({"flex":"1 inf 0px"})).base.flex_shrink, Some(1.));
    for class in ["opacity-NaN", "leading-inf", "border-NaN", "w-NaN/2", "w-1/inf", "p-inf"] {
        assert_eq!(classes(class).base, StyleRefinement::default(), "{class}");
    }
}

#[test]
fn a_value_that_is_too_long_or_too_deep_is_left_out() {
    let nest = |open: &str, inner: &str, close: &str, deep: usize| open.repeat(deep) + inner + &close.repeat(deep);
    assert_eq!(parts::length(&nest("min(9px,", "4px", ")", 8), SCENE).map(|l| l.px), Some(4.));
    // Without a limit a thousand of them already end the process.
    for deep in [9, 10_000] {
        for (open, inner, close) in [
            ("min(", "4px", ")"),
            ("calc(", "4px", ")"),
            ("(", "4px", ")"),
            ("var(--x,", "4px", ")"),
            ("var(--x,", "red", ")"),
            ("color-mix(in srgb,red,", "red", ")"),
            ("minmax(", "4px", ")"),
            ("[", "4px", "]"),
        ] {
            let value = nest(open, inner, close, deep);
            for name in ["width", "padding", "color", "background", "border", "boxShadow", "gridTemplateColumns"] {
                assert_eq!(css(json!({name: value})), Style::default(), "{name} {open} {deep}");
            }
            assert_eq!(classes(&format!("w-[{value}] text-[{value}] {value}")), Style::default(), "{open} {deep}");
        }
        assert_eq!(color(&nest("light-dark(red,", "red", ")", deep), Tone::Ink, &scene().tk), None);
    }
    assert_eq!(css(json!({"width": format!("calc(4px{})", " + 1px".repeat(100))})), Style::default());
    assert_eq!(css(json!({"color": format!("rgb(1,2,3{})", " ".repeat(600))})), Style::default());
}
