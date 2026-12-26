//! Swipes and pinches on a trackpad.

use super::ViewAction;
use egui::MouseWheelSource;

/// Two fingers move what is shown with them, and so does the momentum after them.
pub(super) fn swipe(delta: egui::Vec2) -> Vec<ViewAction> {
    if delta == egui::Vec2::ZERO { Vec::new() } else { vec![ViewAction::Pan(delta)] }
}

/// The notches something is turned by for a swipe as long as `notches` of a wheel. The momentum
/// does not count: what is turned stops when the fingers do.
pub(super) fn turn(notches: f32, source: MouseWheelSource) -> Option<f32> {
    (source != MouseWheelSource::Momentum).then_some(notches)
}

/// This frame's pinch alone as a zoom factor, without the zoom egui makes of a scroll with Ctrl
/// (Cmd on macOS).
pub(super) fn pinch(events: &[egui::Event]) -> f32 {
    let zooms = events.iter().filter_map(|event| match event {
        egui::Event::Zoom(factor) => Some(*factor),
        _ => None,
    });
    zooms.product()
}
