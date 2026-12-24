//! What the window keeps for the elements of one plugin from one picture to the next.
use super::{
    draw::prop,
    fields::Field,
    style::{Room, Scene, Style},
};
use crate::theme::Tokens;
use gpui_kit::{Bounds, Entity, Pixels, Point, ScrollHandle, component::text::TextViewState, point, px};
use hermes_plugin_host::{Cause, Frame, Look, Node, Size};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
};

/// What a popup of a plugin is. A dialog takes the whole window, the others hang on what they belong to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Popup {
    Dialog,
    Menu,
    Card,
}

impl Popup {
    pub fn of(n: &Node) -> Self {
        match prop(n, "kind") {
            "dialog" => Self::Dialog,
            "menu" => Self::Menu,
            _ => Self::Card,
        }
    }
}

/// How far a part of a page is scrolled, and the last wish of the plugin that was heard.
#[derive(Default)]
pub(super) struct Scroll {
    pub handle: ScrollHandle,
    heard: u64,
}

impl Scroll {
    /// A plugin that follows its newest line does so until the user scrolls up, and again from the end on.
    pub fn follow(&mut self, wish: &Value) {
        let Some(n) = wish["n"].as_u64().filter(|n| *n != self.heard) else { return };
        let first = std::mem::replace(&mut self.heard, n) == 0;
        let (at, end) = (self.handle.offset(), self.handle.max_offset());
        match wish["to"].as_f64() {
            Some(top) => self.handle.set_offset(point(at.x, px(-top.clamp(0., 1e6) as f32))),
            None if first || at.y <= px(24.) - end.y => self.handle.scroll_to_bottom(),
            None => {}
        }
    }
}

#[derive(Default)]
pub(super) struct Kept {
    looks: Vec<Look>,
    styles: Vec<Option<Rc<Style>>>,
    read_for: Option<(Room, Tokens)>,
    pub fields: HashMap<u32, Field>,
    pub texts: HashMap<u32, (Entity<TextViewState>, String)>,
    pub sizes: HashMap<u32, Size>,
    pub anchors: HashMap<u32, Bounds<Pixels>>,
    /// The size that the layout gave to a picture made of shapes.
    pub places: HashMap<u32, (f32, f32)>,
    pub scrolls: HashMap<u32, Scroll>,
    /// The last wish of each element to be scrolled into view.
    pub revealed: HashMap<u32, u64>,
    /// Where a right click has asked for a menu.
    pub pointer: Option<Point<Pixels>>,
    /// Popups that a click of the user brought up, and as what. Only those lie over the rest of the window.
    pub raised: HashMap<u32, Popup>,
    /// The last wish of the plugin for the keyboard that was heard.
    pub focused: Option<u64>,
    /// What the picture at hand answers. One that comes by itself must not move the keyboard.
    pub cause: Cause,
    /// The field that Escape was pressed in and nothing typed since.
    pub escaped: Option<u32>,
    /// Text areas in which Enter was left to the window.
    pub breaks: Vec<u32>,
}

impl Kept {
    /// Takes what comes with a picture and forgets the elements that are gone. Returns those that are there, and the
    /// popups that the user asked for in vain, because the window is not `free` for them.
    pub fn take(&mut self, tree: &Node, frame: &mut Frame, free: bool) -> (HashSet<u32>, Vec<u32>) {
        fn walk(n: &Node, ids: &mut HashSet<u32>, popups: &mut HashMap<u32, Popup>) {
            ids.insert(n.id);
            if n.tag == "popover" {
                popups.insert(n.id, Popup::of(n));
            }
            n.children.iter().for_each(|child| walk(child, ids, popups));
        }
        let (mut ids, mut popups) = (HashSet::new(), HashMap::new());
        walk(tree, &mut ids, &mut popups);
        self.looks = std::mem::take(&mut frame.looks);
        self.read_for = None;
        self.cause = frame.cause;
        self.fields.retain(|id, _| ids.contains(id));
        self.texts.retain(|id, _| ids.contains(id));
        self.sizes.retain(|id, _| ids.contains(id));
        self.anchors.retain(|id, _| ids.contains(id));
        self.places.retain(|id, _| ids.contains(id));
        self.scrolls.retain(|id, _| ids.contains(id));
        self.revealed.retain(|id, _| ids.contains(id));
        // A menu that has become a dialog is not what the user asked for.
        self.raised.retain(|id, kind| popups.get(id) == Some(kind));
        // A right click brings up a menu, but nothing that stands in the middle of the window.
        let may = |kind| self.cause == Cause::Choice || self.cause == Cause::Menu && kind == Popup::Menu;
        popups.retain(|id, kind| may(*kind) && !self.raised.contains_key(id));
        let mut refused = Vec::new();
        if free {
            self.raised.extend(popups);
        } else {
            refused.extend(popups.into_keys());
        }
        (ids, refused)
    }

    /// Reads each look once per picture, theme and size of the window.
    pub fn style(&mut self, n: &Node, scene: &Scene) -> Rc<Style> {
        let key = Some((scene.room, scene.tk));
        if self.read_for != key {
            self.read_for = key;
            self.styles = vec![None; self.looks.len()];
        }
        match n.look.and_then(|at| Some((self.looks.get(at)?, self.styles.get_mut(at)?))) {
            Some((look, known)) => known.get_or_insert_with(|| Rc::new(Style::read(look, scene))).clone(),
            None => Rc::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hermes_plugin_host::Event;
    use serde_json::json;
    use std::prelude::v1::test;

    #[test]
    fn only_what_the_user_asked_for_lies_over_the_window() {
        let popup = |id: u32, kind: &str| json!({"id": id, "tag": "popover", "kind": kind});
        let all = [popup(2, "dialog"), popup(3, "menu"), popup(4, "popover")];
        let tree: Node = serde_json::from_value(json!({"id": 1, "tag": "root", "children": all})).unwrap();
        let after = |kept: &mut Kept, event: Event| {
            let mut frame = Frame::default();
            frame.cause = event.cause();
            kept.take(&tree, &mut frame, true);
            let mut raised: Vec<_> = kept.raised.keys().copied().collect();
            raised.sort();
            raised
        };
        let key = |key| Event::Key {
            id: 9,
            value: hermes_plugin_host::Key { key, shift_key: false, ctrl_key: false, alt_key: false },
        };
        let size = Size { x: 0., y: 0., width: 1., height: 1. };
        for event in [
            Event::Tick,
            Event::Hover { id: 9, value: true },
            Event::Focus { id: 9, value: true },
            Event::Size { id: 9, value: size },
            Event::Change { id: 9, value: "a".into(), seq: 1 },
            Event::Reply { id: 9, ok: true, value: Value::Null },
            Event::Leave { id: 9 },
            Event::State { value: Value::Null },
            key(" "),
            key("Escape"),
        ] {
            let name = format!("{event:?}");
            assert!(after(&mut Kept::default(), event).is_empty(), "{name}");
        }
        assert_eq!(after(&mut Kept::default(), Event::Menu { id: 9 }), [3]);
        for event in [
            Event::Click { id: 9, count: 1 },
            Event::Activate { id: 9 },
            Event::Pick { id: 9, value: true.into() },
            key("Enter"),
        ] {
            let mut kept = Kept::default();
            assert_eq!(after(&mut kept, event), [2, 3, 4]);
            assert_eq!(after(&mut kept, Event::Tick), [2, 3, 4], "what is up stays up");
        }
    }

    #[test]
    fn nothing_new_comes_up_while_the_app_has_the_window() {
        let popup = |id: u32, kind: &str| json!({"id": id, "tag": "popover", "kind": kind});
        let take = |kept: &mut Kept, all: &[Value], event: Event, free: bool| {
            let tree: Node = serde_json::from_value(json!({"id": 1, "tag": "root", "children": all})).unwrap();
            let mut frame = Frame::default();
            frame.cause = event.cause();
            kept.take(&tree, &mut frame, free).1
        };
        let click = || Event::Click { id: 9, count: 1 };
        let mut kept = Kept::default();
        assert!(take(&mut kept, &[popup(2, "popover")], click(), true).is_empty());
        let both = [popup(2, "popover"), popup(3, "dialog")];
        assert_eq!(take(&mut kept, &both, click(), false), [3], "the plugin hears that it is not there");
        assert_eq!(kept.raised, [(2, Popup::Card)].into(), "what was up may come back");
        assert!(take(&mut kept, &both, Event::Tick, false).is_empty(), "it hears it once");
        assert!(take(&mut kept, &both, Event::Tick, true).is_empty());
        assert_eq!(kept.raised, [(2, Popup::Card)].into(), "and nothing comes up late");
    }

    #[test]
    fn a_menu_that_becomes_a_dialog_needs_another_click() {
        let mut kept = Kept::default();
        let mut raised = |kind: &str, event: Event| {
            let popup = json!({"id": 2, "tag": "popover", "kind": kind});
            let tree: Node = serde_json::from_value(json!({"id": 1, "tag": "root", "children": [popup]})).unwrap();
            let mut frame = Frame::default();
            frame.cause = event.cause();
            kept.take(&tree, &mut frame, true);
            kept.raised.get(&2).copied()
        };
        assert_eq!(raised("menu", Event::Menu { id: 9 }), Some(Popup::Menu));
        assert_eq!(raised("menu", Event::Tick), Some(Popup::Menu));
        assert_eq!(raised("dialog", Event::Tick), None);
        assert_eq!(raised("menu", Event::Tick), None, "nor does it come back by itself");
        assert_eq!(raised("dialog", Event::Menu { id: 9 }), None);
        assert_eq!(raised("dialog", Event::Click { id: 9, count: 1 }), Some(Popup::Dialog));
        assert_eq!(raised("popover", Event::Tick), None);
    }
}
