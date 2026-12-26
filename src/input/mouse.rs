//! The wheel and the buttons of a mouse. Not to change when the trackpad is tuned: that is
//! `trackpad.rs`.

use super::{View, ViewAction};
use egui::PointerButton;

/// How much a point of scrolling zooms, as the exponent of the factor.
///
/// egui spreads one notch over several frames, so the factor must scale with the scroll: a
/// fixed factor for each frame that scrolls would compound into a multi-fold jump.
const ZOOM_PER_POINT: f32 = 0.002;

/// A wheel zooms. Held with Shift, or tilted, it moves a page sideways.
pub(super) fn scroll(delta: egui::Vec2, view: View) -> Vec<ViewAction> {
    if delta.y != 0.0 {
        vec![ViewAction::Zoom((delta.y * ZOOM_PER_POINT).exp())]
    } else if delta.x != 0.0 && view == View::Page {
        vec![ViewAction::Pan(egui::vec2(delta.x, 0.0))]
    } else {
        Vec::new()
    }
}

/// The notches something is turned by for `notches` of the wheel.
pub(super) fn turn(notches: f32) -> f32 {
    notches
}

/// The right and the middle button move the view. The right one only once egui has decided that
/// it is a drag: a shaky right click is still a click, which opens a menu. On a page the middle
/// one does so at once.
pub(super) fn drag_pan(response: &egui::Response, view: View) -> Option<egui::Vec2> {
    let right = response.dragged_by(PointerButton::Secondary);
    match view {
        View::Page => {
            let (middle, delta) = response.ctx.input(|i| (i.pointer.middle_down(), i.pointer.delta()));
            (middle || right).then_some(delta)
        }
        View::Space => (right || response.dragged_by(PointerButton::Middle)).then(|| response.drag_delta()),
    }
}
