use super::draw::{flag, prop};
use super::*;
use gpui_kit::component::input::{Input, InputEvent};

fn popover(n: &Node) -> Option<&Node> {
    if n.tag == "popover" { Some(n) } else { n.children.iter().find_map(popover) }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Open {
    row: usize,
    node: u32,
}
impl Screens {
    pub(super) fn update_selection(&mut self, i: usize) {
        let mut route = None;
        let mut sheet = None;
        for n in self.rows[i].surfaces() {
            let item = Some(Open { row: i, node: n.id });
            match prop(n, "area") {
                "routes" if flag(n, "selected") => route = item,
                "panes" | "workspace" if flag(n, "selected") => sheet = item,
                _ => {
                    if let Some(pop) = popover(n) {
                        sheet = Some(Open { row: i, node: pop.id })
                    }
                }
            }
        }
        if let Some(new) = route {
            if self.route.is_some_and(|old| old.row != i) {
                self.back()
            }
            self.route = Some(new);
        } else if self.route.is_some_and(|old| old.row == i) {
            self.route = None
        }
        if let Some(new) = sheet {
            if self.sheet.is_some_and(|old| old.row != i) {
                self.dismiss()
            }
            self.sheet = Some(new);
        } else if self.sheet.is_some_and(|old| old.row == i) {
            self.sheet = None
        }
    }
    pub(crate) fn back(&mut self) {
        if let Some(open) = self.route.take()
            && let Some(row) = self.rows.get_mut(open.row)
        {
            row.send(Event::Close { value: "routes".into() })
        }
    }
    fn dismiss(&mut self) {
        if let Some(open) = self.sheet.take()
            && let Some(row) = self.rows.get_mut(open.row)
        {
            if row.surfaces().any(|n| popover(n).is_some_and(|pop| pop.id == open.node)) {
                row.send(Event::Activate { id: open.node });
            } else {
                row.send(Event::Close { value: "panes".into() })
            }
        }
    }
    pub(crate) fn commands(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
        let label = format!("{}  ·  {}", self.rows[i].item.name, prop(n, "title"));
        let key = SharedString::from(format!("jump-{i}-{id}"));
        let tk = Tokens::get(cx);
        div()
            .id(key)
            .text_size(rems(0.82))
            .py_1()
            .px_2()
            .rounded_md()
            .cursor_pointer()
            .hover(move |d| d.bg(tk.hover))
            .truncate()
            .child(label)
            .on_click(cx.listener(move |s, _, _, cx| {
                s.palette = None;
                s.rows[i].send(Event::Click { id });
                cx.notify()
            }))
            .into_any_element()
    }
    pub(crate) fn nav(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let mut entries = Vec::new();
        for (i, row) in self.rows.iter().enumerate() {
            for n in row.surfaces().filter(|n| prop(n, "area") == "sidebar.nav") {
                entries.push(self.entry(i, n, cx))
            }
        }
        if entries.is_empty()
            && !self
                .rows
                .iter()
                .any(|r| r.surfaces().any(|n| matches!(prop(n, "area"), "palette" | "panes" | "routes" | "keybinds")))
        {
            return None;
        }
        Some(
            v_flex()
                .id("plugin-nav")
                .max_h(rems(10.))
                .overflow_y_scroll()
                .p_2()
                .gap_1()
                .child(
                    quiet_button("commands", cx)
                        .label(t("screen.commands"))
                        .on_click(cx.listener(|s, _, w, cx| s.commands(w, cx))),
                )
                .children(entries)
                .into_any_element(),
        )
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
            if self.palette.take().is_none() {
                if self.sheet.is_some() { self.dismiss() } else { self.back() }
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
            || self.rows.iter().any(|r| r.fields.values().any(|(f, _)| f.read(cx).is_composing()))
    }
    fn header(&self, label: String, sheet: bool, cx: &Context<Self>) -> Div {
        h_flex()
            .justify_between()
            .gap_2()
            .child(div().flex_1().truncate().font_weight(FontWeight::SEMIBOLD).child(label))
            .child(
                quiet_button(if sheet { "close-sheet" } else { "close-route" }, cx).label(t("common.close")).on_click(
                    cx.listener(move |s, _, _, cx| {
                        if sheet {
                            if s.palette.take().is_none() {
                                s.dismiss()
                            }
                        } else {
                            s.back()
                        }
                        cx.notify()
                    }),
                ),
            )
    }
    pub(crate) fn center(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let open = self.route?;
        let row = self.rows.get(open.row)?;
        let root = row.root.clone()?;
        let n = root.children.iter().find(|n| n.id == open.node)?;
        let label = format!("{}  ·  {}", row.item.name, prop(n, "title"));
        Some(
            v_flex()
                .size_full()
                .p_4()
                .gap_3()
                .child(self.header(label, false, cx))
                .child(
                    div()
                        .id("plugin-route")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .child(self.draw(open.row, n, window, cx)),
                )
                .into_any_element(),
        )
    }
    pub(crate) fn side(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let tk = Tokens::get(cx);
        let pane = v_flex()
            .flex_none()
            .w(px(356.))
            .max_w(relative(0.48))
            .h_full()
            .p_3()
            .gap_3()
            .bg(tk.panel)
            .border_l_1()
            .border_color(tk.line)
            .text_size(rems(0.83));
        let list = v_flex().id("sheet-body").flex_1().min_h_0().overflow_y_scroll().gap_1();
        if let Some((field, _)) = &self.palette {
            let query = field.read(cx).value().to_lowercase();
            let mut items = Vec::new();
            for (i, row) in self.rows.iter().enumerate() {
                for n in
                    row.surfaces().filter(|n| matches!(prop(n, "area"), "palette" | "panes" | "routes" | "keybinds"))
                {
                    let haystack = format!("{} {} {:?}", row.item.name, prop(n, "title"), n.props.get("keywords"));
                    if haystack.to_lowercase().contains(&query) {
                        items.push(self.entry(i, n, cx))
                    }
                }
            }
            return Some(
                pane.child(self.header(t("screen.commands").to_owned(), true, cx))
                    .child(Input::new(field))
                    .child(list.children(items))
                    .into_any_element(),
            );
        }
        let open = self.sheet?;
        let row = self.rows.get(open.row)?;
        let root = row.root.clone()?;
        let n = root
            .children
            .iter()
            .find(|n| n.id == open.node)
            .or_else(|| root.children.iter().filter_map(popover).find(|n| n.id == open.node))?;
        let title = match prop(n, "title") {
            "" => row.item.name.to_string(),
            name => format!("{}  ·  {}", row.item.name, name),
        };
        let mut pane = pane.child(self.header(title, true, cx));
        if row.item.name == "radio" {
            pane = pane.child(div().text_color(tk.warn).child(t("screen.silent")))
        }
        Some(
            pane.child(list.children(n.children.iter().map(|child| self.draw(open.row, child, window, cx))))
                .into_any_element(),
        )
    }
}
