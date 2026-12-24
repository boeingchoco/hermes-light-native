//! Menus, cards and dialogs of plugins. They lie over the window only after a click of the user, never over a
//! question of the app, and always carry the name of their owner and a way out.
use super::{
    draw::{self, Around, prop, scene},
    kept::Popup,
    *,
};
use crate::ui::icon_button;
use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, WindowExt as _, tooltip::Tooltip};

impl Screens {
    /// A popup in its place in the tree. The kind decides whether it hangs on its trigger or in the middle.
    pub(super) fn popup(
        &mut self,
        i: usize,
        n: &Node,
        around: Around,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // A dialog can have come up since the last look at the window.
        if self.own.is_some() || window.has_active_dialog(cx) {
            return Empty.into_any_element();
        }
        let raised = self.rows[i].kept.raised.contains_key(&n.id);
        let dialog = Popup::of(n) == Popup::Dialog;
        let tk = Tokens::get(cx);
        let id = n.id;
        let style = self.rows[i].kept.style(n, &scene(window, cx));
        let inner = Around::new(window, cx);
        let body = self.contents(i, n, &style, inner, window, cx);
        let owner = self.rows[i].item.name.clone();
        let title = draw::title(n);
        let head = h_flex()
            .gap_2()
            .text_size(rems(0.6875))
            .text_color(tk.text_faint)
            .child(div().flex_1().min_w_0().truncate().child(owner))
            .when(dialog || !raised, |d| {
                d.child(
                    icon_button(SharedString::from(format!("leave-{i}-{id}")), IconName::X, t("common.close"), cx)
                        .on_click(cx.listener(move |s, _, _, cx| s.leave(i, id, cx))),
                )
            });
        let size = window.viewport_size();
        let panel = v_flex()
            .id(SharedString::from(format!("popup-{i}-{id}")))
            .occlude()
            .aria_label(title)
            .bg(tk.menu)
            .text_color(tk.text)
            .text_size(rems(0.8125))
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(tk.line_menu)
            .max_w(size.width - px(16.));
        if !raised {
            // Nobody asked for it, so it stays where it was made instead of covering something.
            return panel.p_2().gap_1().max_w_full().child(head).child(body).into_any_element();
        }
        if dialog {
            let panel = panel
                .shadow_lg()
                .role(Role::Dialog)
                .w(rems(28.))
                .p_4()
                .gap_2()
                .child(head)
                .child(div().id("body").max_h(size.height - px(140.)).overflow_y_scroll().child(body))
                .on_mouse_down_out(cx.listener(move |s, _, _, cx| s.leave(i, id, cx)));
            let cover = div()
                .w(size.width)
                .h(size.height)
                .flex()
                .items_center()
                .justify_center()
                .p_2()
                .bg(tk.scrim)
                .occlude()
                .child(panel);
            let place = anchored().position(point(px(0.), px(0.))).position_mode(AnchoredPositionMode::Window);
            return deferred(place.child(cover)).with_priority(1).into_any_element();
        }
        let menu = Popup::of(n) == Popup::Menu;
        let anchor = around.anchor;
        let panel = panel
            .shadow_lg()
            .when(menu, |d| d.role(Role::Menu))
            .child(div().id("body").max_h(size.height * 0.7).overflow_y_scroll().child(body))
            .child(head.px_2().pb_1())
            .on_mouse_down_out(cx.listener(move |s, e: &MouseDownEvent, _, cx| {
                // The trigger closes its own popup. Doing it twice would open it again.
                let home = anchor.and_then(|id| s.rows[i].kept.anchors.get(&id));
                if !home.is_some_and(|bounds| bounds.contains(&e.position)) {
                    s.leave(i, id, cx)
                }
            }));
        let place = anchored().snap_to_window_with_margin(px(8.));
        if let Some(pointer) = self.rows[i].kept.pointer.filter(|_| menu) {
            let place = place.position(pointer).position_mode(AnchoredPositionMode::Window);
            return deferred(place.child(panel)).with_priority(1).into_any_element();
        }
        let (spot, place) = if around.up {
            (div().absolute().left_0().top_0().mt(px(-4.)), place.anchor(Anchor::BottomLeft))
        } else {
            (div().absolute().left_0().bottom_0().mb(px(-4.)), place)
        };
        spot.child(deferred(place.child(panel)).with_priority(1)).into_any_element()
    }

    /// Ends a popup. A plugin that keeps it open all the same has it back in its own view.
    pub(super) fn leave(&mut self, i: usize, id: u32, cx: &mut Context<Self>) {
        let Some(row) = self.rows.get_mut(i) else { return };
        row.kept.raised.remove(&id);
        row.send(Event::Leave { id });
        cx.notify();
    }

    /// A dialog would come back over whatever the user does next, so it ends when the app needs the window. Menus and
    /// cards only wait.
    pub(super) fn leave_dialogs(&mut self, cx: &mut Context<Self>) {
        if !self.held() {
            return;
        }
        for i in 0..self.rows.len() {
            let all = self.rows[i].kept.raised.iter();
            let dialogs: Vec<_> = all.filter(|(_, kind)| **kind == Popup::Dialog).map(|(id, _)| *id).collect();
            for id in dialogs {
                self.leave(i, id, cx)
            }
        }
    }

    /// Escape closes the popup that came last.
    pub(super) fn leave_last(&mut self, cx: &mut Context<Self>) -> bool {
        let open = self.rows.iter().enumerate().find_map(|(i, row)| Some((i, *row.kept.raised.keys().max()?)));
        let Some((i, id)) = open else { return false };
        self.leave(i, id, cx);
        true
    }

    /// A row of small things of the plugins: at the edge of the window, or around the message box.
    pub(crate) fn strip(
        &mut self,
        prefix: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let tk = Tokens::get(cx);
        let calm = !prefix.starts_with("composer");
        let mut around = Around::new(window, cx);
        around.up = prefix.starts_with("status");
        around.strip = calm;
        let mut items = Vec::new();
        // The two ends of an edge, or the one place at the message box.
        for end in if calm { &["left", "center", "right"][..] } else { &[""] } {
            let area = format!("{prefix}{end}");
            let before = items.len();
            for i in 0..self.rows.len() {
                let row = &self.rows[i];
                let Some(root) = row.root.clone() else { continue };
                let name = SharedString::from(row.item.name.clone());
                let quiet = self.own.is_some() || row.kept.raised.is_empty();
                for n in root.children.iter().filter(|n| prop(n, "area") == area && !n.children.is_empty()) {
                    let view = self.contents(i, n, &Default::default(), around, window, cx);
                    let tip = name.clone();
                    let item = h_flex()
                        .id(SharedString::from(format!("strip-{i}-{}", n.id)))
                        .aria_label(name.clone())
                        .min_w_0()
                        .gap_2();
                    items.push(if calm {
                        // One quiet line: the name is under the pointer.
                        item.flex_none()
                            .when(*end != "left" && items.len() == before, |d| d.ml_auto())
                            .max_w(rems(24.))
                            .h_full()
                            .overflow_hidden()
                            // It would lie over the popup that hangs here.
                            .when(quiet, |d| d.tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx)))
                            .child(view)
                    } else {
                        let name =
                            div().flex_none().text_size(rems(0.6875)).text_color(tk.text_faint).child(name.clone());
                        item.max_w_full().items_start().child(name).child(view)
                    });
                }
            }
        }
        if items.is_empty() {
            return None;
        }
        let strip = h_flex().id(prefix).flex_none().w_full().px_3().gap_3().text_size(rems(0.75));
        Some(if calm {
            strip
                .h(rems(1.75))
                .overflow_x_scroll()
                .bg(tk.canvas)
                .text_color(tk.text_soft2)
                .when(prefix.starts_with("status"), |d| d.border_t_1())
                .when(!prefix.starts_with("status"), |d| d.border_b_1())
                .border_color(tk.line)
                .children(items)
                .into_any_element()
        } else {
            strip
                .max_h(rems(14.))
                .overflow_y_scroll()
                .flex_wrap()
                .items_start()
                .py_1()
                .children(items)
                .into_any_element()
        })
    }
}

/// What a plugin did not get and what broke in it, for its row on the page of the plugins.
pub(super) fn remarks(row: &Row) -> Vec<String> {
    let mut all = Vec::new();
    if row.missing.iter().any(|name| matches!(name.as_str(), "AudioContext" | "webkitAudioContext" | "audio" | "video"))
    {
        all.push(t("screen.silent").to_owned());
    }
    if !row.missing.is_empty() {
        all.push(ta("screen.denied", visible_text(&row.missing.join(", "))));
    }
    if !row.errors.is_empty() {
        all.push(ta("screen.faults", visible_text(&row.errors.join("\n"))));
    }
    all
}
