//! The recommended map by itself: egui's events in, what they ask of a view out. No editor and
//! no drawing.
//!
//! A file for each device. `mouse.rs` and `keys.rs` are not to change when the trackpad is
//! tuned.

mod keys;
mod mouse;
mod trackpad;

use super::*;
use egui::{Event, Modifiers, MouseWheelSource, MouseWheelUnit, TouchPhase, Vec2, vec2};

const SOURCES: [MouseWheelSource; 2] = [MouseWheelSource::Wheel, MouseWheelSource::Unknown];
/// Ctrl, as egui has it where that is the command key.
const CTRL: Modifiers = Modifiers { ctrl: true, command: true, ..Modifiers::NONE };
const SCREEN: egui::Rect = egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(800.0, 600.0));

fn scrolls(unit: MouseWheelUnit, delta: Vec2, source: MouseWheelSource, modifiers: Modifiers) -> Event {
    Event::MouseWheel { unit, delta, phase: TouchPhase::Move, source, modifiers }
}

/// Fingers put down, moved by `delta`, and lifted: an event a frame.
fn swipe(delta: Vec2, source: MouseWheelSource, modifiers: Modifiers) -> Vec<Event> {
    let event = |phase, delta| Event::MouseWheel { unit: MouseWheelUnit::Point, delta, phase, source, modifiers };
    vec![event(TouchPhase::Start, Vec2::ZERO), event(TouchPhase::Move, delta), event(TouchPhase::End, Vec2::ZERO)]
}

/// What `read` makes of each frame, `events` coming one a frame, and then of 40 without any.
fn frames<T>(events: Vec<Event>, read: impl Fn(&egui::Context) -> T) -> Vec<T> {
    let ctx = egui::Context::default();
    let events = events.into_iter().map(Some).chain(std::iter::repeat_n(None, 40));
    events
        .enumerate()
        .map(|(k, event)| {
            let raw = egui::RawInput {
                screen_rect: Some(SCREEN),
                time: Some(k as f64 / 60.0),
                predicted_dt: 1.0 / 60.0,
                events: event.into_iter().collect(),
                ..Default::default()
            };
            let mut out = None;
            crate::testkit::run_ui(&ctx, raw, |ui| out = Some(read(ui.ctx())));
            out.expect("a frame")
        })
        .collect()
}

/// All that `events` ask of a view: how far it moves, and the factor it zooms by.
fn asked(events: Vec<Event>, view: View) -> (Vec2, f32) {
    total(frames(events, |ctx| Recommended.scroll(ctx, view)).into_iter().flatten())
}

/// The notches `events` turn something by, and all that they still ask of the view.
fn turned(events: Vec<Event>) -> (f32, (Vec2, f32)) {
    let (notches, actions): (Vec<_>, Vec<_>) = frames(events, |ctx| Recommended.turn(ctx)).into_iter().unzip();
    (notches.into_iter().sum(), total(actions.into_iter().flatten()))
}

fn total(actions: impl Iterator<Item = ViewAction>) -> (Vec2, f32) {
    actions.fold((Vec2::ZERO, 1.0), |(pan, zoom), action| match action {
        ViewAction::Pan(by) => (pan + by, zoom),
        ViewAction::Zoom(by) => (pan, zoom * by),
        ViewAction::Orbit(_) => panic!("not turned here"),
    })
}

#[track_caller]
fn assert_asked((pan, zoom): (Vec2, f32), (to_pan, to_zoom): (Vec2, f32)) {
    assert!((pan - to_pan).length() < 1e-2, "moved by {pan:?}, not {to_pan:?}");
    assert!((zoom / to_zoom - 1.0).abs() < 1e-3, "zoomed by {zoom}, not {to_zoom}");
}
