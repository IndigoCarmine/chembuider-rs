//! Swipes and pinches on a trackpad.

use super::ViewAction;
use egui::MouseWheelSource;

/// Two fingers move what is shown with them, and so does the momentum after them.
pub(super) fn swipe(delta: egui::Vec2) -> Vec<ViewAction> {
    if delta == egui::Vec2::ZERO { Vec::new() } else { vec![ViewAction::Pan(delta)] }
}

/// In space, a swipe with Shift turns the model instead, both ways: egui's own `delta` is
/// sideways alone with Shift, so the way the fingers went is read from the `events`.
///
/// Shift counts where the fingers move, so a swipe may go from moving to turning. The momentum
/// goes on with what the fingers did last only as long as Shift is held.
pub(super) fn swipe_in_space(delta: egui::Vec2, events: &[egui::Event], held: egui::Modifiers) -> Vec<ViewAction> {
    if !held.shift || held.command {
        return swipe(delta);
    }
    let fingers = events.iter().filter_map(|event| match event {
        egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta,
            phase: egui::TouchPhase::Move,
            source: MouseWheelSource::Trackpad | MouseWheelSource::Momentum,
            modifiers,
        } if modifiers.shift && !modifiers.command => Some(*delta),
        _ => None,
    });
    let turned = fingers.fold(egui::Vec2::ZERO, |sum, delta| sum + delta);
    if turned == egui::Vec2::ZERO { Vec::new() } else { vec![ViewAction::Orbit(turned)] }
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
