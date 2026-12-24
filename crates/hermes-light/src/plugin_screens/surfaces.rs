//! The large surfaces: pages in the middle, panes at the side, entries of the sidebar, and the list of commands.
use super::{
    draw::{Around, flag, prop},
    icons::glyph,
    policy::Open,
    style::Style,
    *,
};
use crate::ui::{icon, icon_button};
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    input::{Input, InputEvent},
    tooltip::Tooltip,
};

/// What the list of commands holds.
const COMMANDS: [&str; 4] = ["palette", "panes", "routes", "keybinds"];
/// Below this width a pane lies over the chat instead of beside it.
const NARROW: f32 = 56.;

const SECOND: Duration = Duration::from_secs(1);

impl Screens {
    /// Looks for the page and the sheet that a plugin wants on the screen. `asked`: this answers the user. A page takes
    /// the place of what is in the middle, a sheet can lie over it.
    pub(super) fn update_selection(&mut self, i: usize, asked: bool, cx: &mut Context<Self>) {
        let mut route = None;
        let mut sheet = None;
        for n in self.rows[i].surfaces().filter(|n| flag(n, "selected")) {
            match prop(n, "area") {
                "routes" => route = Some(n.id),
                "panes" | "workspace" => sheet = Some(n.id),
                _ => {}
            }
        }
        let before = (self.route, self.sheet);
        let (route, no_route) = policy::place(self.route, i, route, asked);
        let (sheet, no_sheet) = policy::place(self.sheet, i, sheet, asked && self.own.is_none());
        (self.route, self.sheet) = (route, sheet);
        // A plugin that opens its page again whenever it hears of its end must not keep the window busy with it.
        let row = &mut self.rows[i];
        let refused = no_route.or(no_sheet).is_some_and(|open| open.row == i);
        let quiet = refused && row.refused.is_some_and(|at| at.elapsed() < SECOND);
        if refused && !quiet {
            row.refused = Some(Instant::now());
        }
        for (open, area) in [(no_route, "routes"), (no_sheet, "panes")] {
            if let Some(open) = open.filter(|open| open.row != i || !quiet) {
                self.tell_closed(open, area)
            }
        }
        if self.route != before.0 && self.route.is_some() && asked {
            cx.emit(Opened)
        }
    }
    /// A page of a plugin covers the chat.
    pub(crate) fn covers(&self) -> bool {
        self.route.is_some()
    }
    fn tell_closed(&mut self, open: Open, area: &str) {
        if let Some(row) = self.rows.get_mut(open.row) {
            row.send(Event::Close { value: area.into() })
        }
    }
    pub(crate) fn back(&mut self) {
        if let Some(open) = self.route.take() {
            self.tell_closed(open, "routes")
        }
    }
    /// `false` when there was none.
    fn dismiss(&mut self) -> bool {
        let Some(open) = self.sheet.take() else { return false };
        self.tell_closed(open, "panes");
        true
    }
    pub(crate) fn commands(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.own == Some(Own::Question) {
            return;
        }
        let field = cx.new(|cx| InputState::new(window, cx).placeholder(t("screen.search")));
        let sub = cx.subscribe(&field, |_, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify()
            }
        });
        field.update(cx, |f, cx| f.focus(window, cx));
        self.palette = Some((field, sub));
        cx.notify();
    }
    fn entry(&self, i: usize, n: &Node, cx: &Context<Self>) -> AnyElement {
        let id = n.id;
        let pane = prop(n, "area") == "panes";
        let tk = Tokens::get(cx);
        h_flex()
            .id(SharedString::from(format!("jump-{i}-{id}")))
            .role(Role::Button)
            .min_h(px(30.))
            .px_2()
            .gap_2()
            .rounded(px(6.))
            .cursor_pointer()
            .hover(move |d| d.bg(tk.hover))
            .child(div().min_w_0().truncate().child(prop(n, "title").to_owned()))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(rems(0.75))
                    .text_color(tk.text_faint)
                    .child(self.rows[i].item.name.clone()),
            )
            .on_click(cx.listener(move |s, _, _, cx| {
                s.palette = None;
                // The user goes from the page about plugins to the pane.
                if pane && s.own == Some(Own::Plugins) {
                    s.own = None;
                    cx.emit(Opened);
                }
                s.rows[i].send(Event::Click { id, count: 1 });
                cx.notify()
            }))
            .into_any_element()
    }

    /// The entries of the plugins for the sidebar. They look like the row "Plugins" and stand below it.
    pub(crate) fn nav(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let tk = Tokens::get(cx);
        let mut entries = Vec::new();
        for (i, row) in self.rows.iter().enumerate() {
            for n in row.surfaces().filter(|n| prop(n, "area") == "sidebar.nav") {
                let id = n.id;
                let title = SharedString::from(prop(n, "title").to_owned());
                let owner = SharedString::from(row.item.name.clone());
                let shape = glyph(prop(n, "icon")).unwrap_or(IconName::Puzzle);
                let open = flag(n, "selected") && self.route.is_some_and(|open| open.row == i);
                entries.push(
                    h_flex()
                        .id(SharedString::from(format!("nav-{i}-{id}")))
                        .role(Role::Button)
                        .aria_label(format!("{title}, {owner}"))
                        .aria_selected(open)
                        .flex_none()
                        .h(px(32.))
                        .px_2p5()
                        .gap_2()
                        .rounded(px(6.))
                        .when(open, |d| d.bg(tk.row_selected))
                        .hover(|d| d.bg(tk.fill_strong))
                        .cursor_pointer()
                        .text_size(rems(0.8438))
                        .child(icon(shape, 15.).text_color(tk.text_soft2))
                        .child(div().flex_1().min_w_0().truncate().child(title))
                        .tooltip(move |window, cx| Tooltip::new(owner.clone()).build(window, cx))
                        .on_click(cx.listener(move |s, _, _, cx| {
                            s.rows[i].send(Event::Click { id, count: 1 });
                            cx.notify()
                        })),
                )
            }
        }
        // A plugin that adds many entries must not push the chats away.
        let list = v_flex().id("plugin-nav").max_h(px(164.)).overflow_y_scroll().children(entries);
        (self.rows.iter().any(|r| r.surfaces().any(|n| prop(n, "area") == "sidebar.nav")))
            .then(|| list.into_any_element())
    }

    /// Whether there is anything for the list of commands.
    pub(crate) fn has_commands(&self) -> bool {
        self.rows.iter().any(|r| r.surfaces().any(|n| COMMANDS.contains(&prop(n, "area"))))
    }

    pub(crate) fn shortcut(&mut self, e: &KeyDownEvent, composing: bool, window: &mut Window, cx: &mut Context<Self>) {
        let mods = e.keystroke.modifiers;
        let key = &e.keystroke.key;
        if composing || mods.platform || e.is_held || e.prefer_character_input || self.fields_composing(cx) {
            return;
        }
        if key == "j" && mods.control && mods.shift && !mods.alt {
            self.commands(window, cx);
            cx.stop_propagation();
            return;
        }
        if key == "escape" {
            // What is not drawn is not what the user means.
            let shown = !self.held();
            if self.palette.take().is_none() && !(shown && (self.leave_last(cx) || self.dismiss())) {
                self.back()
            }
            cx.notify();
            return;
        }
        if key.len() != 1 {
            return;
        }
        let Some(letter) = policy::shortcut(key.as_bytes()[0] as char, mods.control, mods.alt, mods.shift, composing)
        else {
            return;
        };
        for row in &mut self.rows {
            let hit = row
                .surfaces()
                .find(|n| {
                    prop(n, "area") == "keybinds"
                        && n.props.get("defaults").and_then(serde_json::Value::as_array).is_some_and(|keys| {
                            keys.iter().filter_map(|k| k.as_str()).any(|k| policy::chord(k) == Some(letter))
                        })
                })
                .map(|n| n.id);
            if let Some(id) = hit {
                row.send(Event::Activate { id });
                cx.stop_propagation();
                return;
            }
        }
    }
    fn fields_composing(&self, cx: &App) -> bool {
        self.palette.as_ref().is_some_and(|(f, _)| f.read(cx).is_composing())
            || self.rows.iter().any(|r| r.kept.fields.values().any(|f| f.is_composing(cx)))
    }
    /// The title of a surface, with its owner in faint letters behind it.
    fn header(&self, title: String, owner: String, sheet: bool, cx: &Context<Self>) -> Div {
        let tk = Tokens::get(cx);
        h_flex()
            .flex_none()
            .gap_2()
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_2()
                    .items_baseline()
                    .child(div().min_w_0().truncate().font_weight(FontWeight::SEMIBOLD).child(title.clone()))
                    .when(!owner.eq_ignore_ascii_case(&title), |d| {
                        d.child(div().min_w_0().truncate().text_size(rems(0.75)).text_color(tk.text_faint).child(owner))
                    }),
            )
            .child(
                icon_button(if sheet { "close-sheet" } else { "close-route" }, IconName::X, t("common.close"), cx)
                    .on_click(cx.listener(move |s, _, _, cx| {
                        if !sheet {
                            s.back()
                        } else if s.palette.take().is_none() {
                            s.dismiss();
                        }
                        cx.notify()
                    })),
            )
    }

    /// The inside of a surface with its title and its owner. It is as high as its place, so a page that fills it can
    /// scroll in parts of its own, and a longer one scrolls as a whole.
    fn page(
        &mut self,
        open: Open,
        edge: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<(String, String, AnyElement)> {
        let row = self.rows.get(open.row)?;
        let root = row.root.clone()?;
        let owner = row.item.name.clone();
        let n = root.children.iter().find(|n| n.id == open.node)?;
        let title = Some(prop(n, "title")).filter(|s| !s.is_empty()).unwrap_or(&owner).to_owned();
        let around = Around::new(window, cx);
        let mut style = Style::default().size_full().px(rems(edge)).pb(rems(edge));
        style.scroll = [false, true];
        let view = self.contents(open.row, n, &style, around, window, cx);
        Some((title, owner, view))
    }

    /// The title of the page in the middle.
    pub(crate) fn title(&self) -> Option<String> {
        let open = self.route?;
        let n = self.rows.get(open.row)?.surfaces().find(|n| n.id == open.node)?;
        Some(prop(n, "title").to_owned())
    }

    pub(crate) fn center(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (title, owner, view) = self.page(self.route?, 1., window, cx)?;
        Some(
            v_flex()
                .size_full()
                .text_size(rems(0.8125))
                .child(self.header(title, owner, false, cx).px_4().pt_3().pb_2())
                .child(div().flex_1().min_h_0().child(view))
                .into_any_element(),
        )
    }

    /// The sheet of a plugin or the list of commands. The list is one of the app, and the page about plugins has a
    /// button for it, but a question comes first.
    pub(crate) fn side(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.own == Some(Own::Question) || self.held() && self.palette.is_none() {
            return None;
        }
        let tk = Tokens::get(cx);
        let narrow = window.viewport_size().width < rems(NARROW).to_pixels(window.rem_size());
        let pane =
            v_flex().flex_none().h_full().bg(tk.panel).border_l_1().border_color(tk.line).text_size(rems(0.8125)).map(
                |d| match narrow {
                    true => d.absolute().top_0().right_0().w(rems(24.)).max_w_full().occlude().shadow_lg(),
                    false => d.w(rems(22.)).max_w(relative(0.48)),
                },
            );
        let list = v_flex().id("sheet-body").flex_1().min_h_0().overflow_y_scroll().px_3().pb_3();
        if let Some((field, _)) = &self.palette {
            let query = field.read(cx).value().to_lowercase();
            let mut items = Vec::new();
            for (i, row) in self.rows.iter().enumerate() {
                for n in row.surfaces().filter(|n| COMMANDS.contains(&prop(n, "area"))) {
                    let haystack = format!("{} {} {:?}", row.item.name, prop(n, "title"), n.props.get("keywords"));
                    if haystack.to_lowercase().contains(&query) {
                        items.push(self.entry(i, n, cx))
                    }
                }
            }
            let title = t("screen.commands").to_owned();
            return Some(
                pane.child(self.header(title.clone(), title, true, cx).px_3().py_2())
                    .child(div().px_3().pb_2().child(Input::new(field)))
                    .child(
                        list.when(items.is_empty(), |d| {
                            d.child(div().px_2().text_color(tk.text_faint).child(t("screen.no_commands")))
                        })
                        .children(items),
                    )
                    .into_any_element(),
            );
        }
        let (title, owner, view) = self.page(self.sheet?, 0.75, window, cx)?;
        Some(
            pane.child(self.header(title, owner, true, cx).px_3().py_2())
                .child(div().flex_1().min_h_0().child(view))
                .into_any_element(),
        )
    }
}
