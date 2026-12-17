//! The phone's on-screen keyboard: what it covers, what makes room for it and
//! what a touch does while it is up. Nothing is drawn of it but a plain box.
//! It is up while a field that names a keyboard has the focus. How tall it is
//! comes with the app's JSON, so this file knows no particular phone.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use surface_core::{AxisSize, Color, Node, Position, Surface, Widget};

use crate::session::{ActionReport, Session};

/// The keyboard a field brings up.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct KeyboardSpec {
    /// How much of the bottom of the screen it covers, in units.
    pub height: f32,
    #[serde(default, alias = "returnKey")]
    pub return_key: ReturnKey,
}

/// What the return key does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReturnKey {
    /// Puts the keyboard away.
    #[default]
    Done,
    /// Sends what was typed and stays.
    Submit,
    /// Starts a new line.
    Newline,
    /// A number pad has no such key.
    None,
}

/// What a touch in a scroll view does to a keyboard that is up. These are React
/// Native's `keyboardShouldPersistTaps`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Taps {
    /// It puts the keyboard away and does nothing else.
    #[default]
    Never,
    /// A control takes it, and only a touch beside one puts the keyboard away.
    Handled,
    /// The keyboard stays.
    Always,
}

/// How a view makes room, as React Native's `KeyboardAvoidingView` does.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AvoidSpec {
    pub by: Avoid,
    /// Room to leave above the keyboard besides.
    #[serde(default)]
    pub offset: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Avoid {
    /// Room at the bottom, in place of the view's own.
    Padding,
    /// A lower view.
    Height,
    /// The view stays and its one child moves up.
    Position,
}

/// What the nodes of one screen say about the keyboard, by node.
#[derive(Default)]
pub struct Rules {
    pub fields: BTreeMap<usize, KeyboardSpec>,
    pub taps: BTreeMap<usize, Taps>,
    pub hides_on_drag: Vec<usize>,
    pub avoids: BTreeMap<usize, AvoidSpec>,
    /// The box of the keyboard, while it is up.
    pub up: Option<usize>,
}

impl Rules {
    /// Puts the keyboard of the field with the focus on a screen that is laid
    /// out without one. Returns whether the screen has to be laid out again.
    pub(crate) fn raise(&mut self, surface: &mut Surface) -> Result<bool, String> {
        let keyboard = self
            .fields
            .iter()
            .find(|(&id, _)| surface.nodes[id].focused())
            .map(|(_, keyboard)| keyboard.height);
        let Some(height) = keyboard else {
            return Ok(false);
        };
        if !(height > 0.0 && height <= surface.height) {
            return Err("invalid keyboard height".into());
        }
        let top = surface.height - height;
        for (&id, avoid) in &self.avoids {
            if !avoid.offset.is_finite() {
                return Err("invalid keyboard offset".into());
            }
            let frame = surface.nodes[id].frame;
            let above = surface.nodes[id]
                .parent
                .map_or(0.0, |parent| surface.nodes[parent].frame.y);
            // React Native compares the view's place in its parent, not on the
            // screen, with the keyboard's. `offset` is there to make up for it.
            let covered = (frame.y - above + frame.h - (top - avoid.offset)).max(0.0);
            let child = surface.nodes[id].children.first().copied();
            let style = &mut surface.nodes[id].style;
            match avoid.by {
                Avoid::Padding => style.padding.bottom = covered,
                Avoid::Height if covered > 0.0 => {
                    style.height = AxisSize::Px((frame.h - covered).max(0.0));
                    style.flex_grow = 0.0;
                    style.flex_shrink = 0.0;
                    style.flex_basis = AxisSize::Auto;
                }
                Avoid::Height => {}
                Avoid::Position => {
                    if let Some(child) = child {
                        surface.nodes[child].style.inset.bottom = AxisSize::Px(covered);
                    }
                }
            }
        }
        let mut board = Node::new(Widget::View);
        board.label = "Keyboard".into();
        board.test_id = "system-keyboard".into();
        board.style.position = Position::Absolute;
        board.style.inset.left = AxisSize::Px(0.0);
        board.style.inset.right = AxisSize::Px(0.0);
        board.style.inset.bottom = AxisSize::Px(0.0);
        board.style.height = AxisSize::Px(height);
        board.style.z_index = i32::MAX;
        board.style.background = Some(Color::rgb(226, 227, 232));
        self.up = Some(surface.add(surface.root, board));
        Ok(true)
    }
}

impl Session {
    /// Where the keyboard starts, from the top of the screen, while it is up.
    pub(crate) fn keyboard_top(&self) -> Option<f32> {
        let id = self.keyboard.up?;
        Some(self.surface.nodes[id].frame.y)
    }

    /// Which field the keyboard writes to, and what its return key does.
    fn keyboard_field(&self) -> Option<(usize, ReturnKey)> {
        self.keyboard.up?;
        let fields = &self.keyboard.fields;
        let (&id, spec) = fields
            .iter()
            .find(|(&id, _)| self.surface.nodes[id].focused())?;
        Some((id, spec.return_key))
    }

    pub(crate) fn keyboard_json(&self) -> Value {
        match (self.keyboard_top(), self.keyboard_field()) {
            (Some(top), Some((_, return_key))) => {
                json!({"y": top, "h": self.device.height - top, "return": return_key})
            }
            _ => Value::Null,
        }
    }

    fn hide_keyboard(&mut self, detail: &str) -> ActionReport {
        self.focused.clear();
        match self.rebuild(false) {
            Ok(()) => self.ok(detail),
            Err(err) => self.error("BUILD_FAILED", &err),
        }
    }

    /// What a touch on `hit` does instead of reaching `owner`, the control
    /// there, when the keyboard is up and a scroll view around it says so.
    pub(crate) fn touch_hides_keyboard(
        &mut self,
        hit: usize,
        owner: Option<usize>,
    ) -> Option<ActionReport> {
        self.keyboard.up?;
        let is_field =
            |id: usize| matches!(self.surface.nodes[id].widget, Widget::TextField { .. });
        if owner.is_some_and(is_field) {
            return None; // the focus moves from one field to the other
        }
        let mut at = Some(hit);
        while let Some(id) = at {
            let taps = matches!(self.surface.nodes[id].widget, Widget::Scroll)
                .then(|| self.keyboard.taps.get(&id).copied().unwrap_or_default());
            match taps {
                Some(Taps::Never) => {
                    return Some(self.hide_keyboard(if owner.is_some() {
                        "this touch only hid the keyboard, as on the phone; tap again"
                    } else {
                        "hid the keyboard"
                    }));
                }
                Some(Taps::Handled) if owner.is_none() => {
                    return Some(self.hide_keyboard("hid the keyboard"));
                }
                _ => at = self.surface.nodes[id].parent,
            }
        }
        None
    }

    pub(crate) fn drag_hides_keyboard(&mut self, scroll: usize) {
        if self.keyboard.up.is_some() && self.keyboard.hides_on_drag.contains(&scroll) {
            self.hide_keyboard("");
        }
    }

    pub(crate) fn press_return(&mut self) -> ActionReport {
        let Some((id, key)) = self.keyboard_field() else {
            return self.error("NO_FOCUS", "no keyboard is up");
        };
        self.touch(id, None);
        match key {
            ReturnKey::Done => self.hide_keyboard("return hid the keyboard"),
            ReturnKey::Submit => self.ok("return pressed"),
            ReturnKey::Newline => {
                let Widget::TextField { value, .. } = &self.surface.nodes[id].widget else {
                    return self.fail("no field has the focus");
                };
                let text = format!("{value}\n");
                self.write(text)
            }
            ReturnKey::None => self.error("NOT_ACTIONABLE", "this keyboard has no return key"),
        }
    }
}
