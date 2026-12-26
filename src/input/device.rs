//! Which device a scroll came from.

use egui::MouseWheelSource;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Device {
    Mouse,
    /// Fingers on a trackpad (or a Magic Mouse), and the momentum after them.
    Trackpad,
}

/// The device of a scroll with this `source` (`None`: the tail of one that is over).
///
/// Only macOS tells a trackpad from a wheel. What is not known to be a trackpad is a mouse: a
/// trackpad on Windows or Linux acts as a wheel does. Telling those apart belongs here; whole
/// notches must stay a mouse's (`tests/mouse.rs`).
pub(super) fn of(source: Option<MouseWheelSource>) -> Device {
    match source {
        Some(MouseWheelSource::Trackpad | MouseWheelSource::Momentum) => Device::Trackpad,
        _ => Device::Mouse,
    }
}
