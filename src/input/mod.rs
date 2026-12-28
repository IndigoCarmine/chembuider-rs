//! What the user asks of a view, apart from the device and the keys they ask it with.
//!
//! ```text
//! egui's input ──▶ InputMap ──▶ ViewAction, Held, Command ──▶ the views
//! ```
//!
//! [`InputMap`] is the interface: the editor ([`ChemStructEditor::show_with`]) and a host's own
//! views read the mouse, the trackpad and the shortcuts through it alone, and only say what
//! they do with the answer. [`Recommended`] is the way from egui's input to it that the editor
//! uses by itself ([`ChemStructEditor::show`]). A host that wants one thing otherwise writes an
//! `InputMap` with that one method: the others default to the recommended ones.
//!
//! The recommended map keeps the devices apart, so that one can be tuned without the other:
//!
//! | file | what it has |
//! |---|---|
//! | `device.rs` | which device a scroll came from |
//! | `mouse.rs` | the wheel and the buttons |
//! | `trackpad.rs` | swipes and pinches |
//! | `keys.rs` | modifiers, shortcuts and the drawing keys |
//!
//! The text boxes and menus are egui's widgets, and take their keys from egui.
//!
//! [`ChemStructEditor::show`]: crate::ChemStructEditor::show
//! [`ChemStructEditor::show_with`]: crate::ChemStructEditor::show_with

mod device;
pub(crate) mod keys;
mod mouse;
mod trackpad;

#[cfg(test)]
mod tests;

use crate::widget::Tool;

/// A change of what a view shows. The view does those of a frame one after the other.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ViewAction {
    /// Move what is shown by this many points on the screen.
    Pan(egui::Vec2),
    /// Show it larger by this factor (below 1 smaller), about the pointer where the view can.
    Zoom(f32),
    /// Turn what is shown as a drag of this many points would. Asked of a [`View::Space`] alone.
    Orbit(egui::Vec2),
}

/// The two kinds of view, where one gesture does not do the same in both.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    /// A flat page: it moves sideways too with a wheel.
    Page,
    /// A model in space seen through a camera.
    Space,
}

/// What the modifier keys held make of a click, a drag or a step. Which one wins when several
/// are held is up to the view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Held {
    /// Select: a drag draws a rectangle, a click adds to the selection.
    pub select: bool,
    /// Move the selection, or leave the steps of what is dragged.
    pub shift: bool,
    /// Turn the selection.
    pub turn: bool,
}

impl Held {
    /// Whether a drag moves or turns what is selected.
    pub fn moves_or_turns(self) -> bool {
        self.shift || self.turn
    }

    /// The size of the steps that something is turned by.
    pub fn step(self) -> Step {
        if self.shift {
            Step::Fine
        } else if self.select {
            Step::Coarse
        } else {
            Step::Normal
        }
    }
}

/// The size of a step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Fine,
    Normal,
    Coarse,
}

/// What the editor does at a shortcut. (Copy, cut and paste come from the system's clipboard
/// events.)
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    /// Show the whole drawing.
    Fit,
    Undo,
    Redo,
    SelectAll,
    /// Ask for the angle to turn the selection by.
    AskAngle,
    /// Flip the selection over the bond that leaves it.
    Flip,
    Tool(Tool),
    /// Start a clean-up, or stop the one running.
    CleanUp,
    /// Clean up the reaction scheme around its arrows.
    CleanUpReaction,
}

/// A key for the drawing's own keys ([`Config`](crate::Config)).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DrawingKey {
    /// As the configuration names it: the character typed (`"o"`, `"O"`, `"#"`), or the key
    /// (`"ArrowUp"`, `"Delete"`).
    pub key: String,
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
}

/// The way from egui's input to what is asked of a view. Every method defaults to the
/// [`Recommended`] one.
pub trait InputMap {
    /// What this frame's scrolls and pinches ask of a view with the pointer on it.
    fn scroll(&self, ctx: &egui::Context, view: View) -> Vec<ViewAction> {
        let (source, delta, pinch) = ctx.input(|i| (i.scroll_source(), i.smooth_scroll_delta, i.zoom_delta()));
        let mut actions = match device::of(source) {
            device::Device::Mouse => mouse::scroll(delta, view),
            device::Device::Trackpad => match view {
                View::Page => trackpad::swipe(delta),
                View::Space => ctx.input(|i| trackpad::swipe_in_space(delta, &i.raw.events, i.modifiers)),
            },
        };
        // egui gives a pinch and a scroll with Ctrl (Cmd on macOS) as one factor.
        actions.extend(zoom(pinch));
        actions
    }

    /// As [`scroll`](Self::scroll), for a view in which scrolling turns something by steps: how
    /// many notches it is turned by, and what is still asked of the view.
    ///
    /// Notches are read as they come, not smoothed: a turn by steps would lose the tail of each
    /// notch once the app stops repainting.
    fn turn(&self, ctx: &egui::Context) -> (f32, Vec<ViewAction>) {
        let points_per_line = ctx.options(|o| o.input_options.line_scroll_speed).max(f32::EPSILON);
        ctx.input(|i| {
            let notches = i.raw.events.iter().filter_map(|event| match event {
                egui::Event::MouseWheel { unit, delta, source, .. } => {
                    let notches = match unit {
                        egui::MouseWheelUnit::Line => delta.y,
                        egui::MouseWheelUnit::Point => delta.y / points_per_line,
                        egui::MouseWheelUnit::Page => delta.y * 20.0,
                    };
                    match device::of(Some(*source)) {
                        device::Device::Mouse => Some(mouse::turn(notches)),
                        device::Device::Trackpad => trackpad::turn(notches, *source),
                    }
                }
                _ => None,
            });
            (notches.sum(), zoom(trackpad::pinch(&i.raw.events)).into_iter().collect())
        })
    }

    /// How far a drag with a button moves a view this frame. The left button's drags are not
    /// asked about: they are the view's.
    fn drag_pan(&self, response: &egui::Response, view: View) -> Option<egui::Vec2> {
        mouse::drag_pan(response, view)
    }

    /// What `modifiers` make of a click, a drag or a step.
    fn held(&self, modifiers: egui::Modifiers) -> Held {
        keys::held(modifiers)
    }

    /// The editor's command that `key` gives with `modifiers`. Called while egui's input is
    /// being read: it must not ask the [`egui::Context`] for anything.
    fn command(&self, key: egui::Key, modifiers: egui::Modifiers) -> Option<Command> {
        keys::command(key, modifiers)
    }

    /// The drawing key that `key` is with `modifiers`, or `None` for one that is not the
    /// drawing's.
    fn drawing_key(&self, key: egui::Key, modifiers: egui::Modifiers) -> Option<DrawingKey> {
        keys::drawing_key(key, modifiers)
    }
}

/// The recommended map: the one the editor uses by itself.
#[derive(Debug, Clone, Copy, Default)]
pub struct Recommended;

impl InputMap for Recommended {}

/// A zoom by `factor`, unless that is none.
///
/// Nor is there one by a factor that is not a number, which macOS may give for a pinch (winit's
/// `PinchGesture`): what a view shows would be lost to it.
fn zoom(factor: f32) -> Option<ViewAction> {
    ((factor - 1.0).abs() > f32::EPSILON).then_some(ViewAction::Zoom(factor))
}

/// What is held at the end of the frame.
pub fn held(map: &dyn InputMap, ui: &egui::Ui) -> Held {
    map.held(ui.input(|i| i.modifiers))
}

/// The command `event` gives, if it is a key going down that gives one.
///
/// Judged by the modifiers the event carries, not by [`egui::InputState::modifiers`], which is
/// the state at the *end* of the frame: a quick Ctrl+Z whose Ctrl comes up in the same frame
/// would read as a plain `z`.
pub fn command_of(map: &dyn InputMap, event: &egui::Event) -> Option<Command> {
    match event {
        egui::Event::Key { key, pressed: true, modifiers, .. } => map.command(*key, *modifiers),
        _ => None,
    }
}

/// Whether `command` was given this frame.
pub fn given(map: &dyn InputMap, input: &egui::InputState, command: &Command) -> bool {
    input.events.iter().any(|event| command_of(map, event).as_ref() == Some(command))
}
