//! How the controls feel, written down: a script of input played frame by frame, and what it did
//! after each frame compared with a recorded trace.
//!
//! Every frame is compared, not only the end: a zoom that arrives at the same place by another
//! path feels different.
//!
//! Behind the feature `feel`, for a host's tests of its own views and of its own
//! input handling (turn it on under `[dev-dependencies]`).
//!
//! A trace file holds one section a script (`## name`), with a line for each frame whose state
//! differs from the one before (`12: zoom 1.0400 ...`). A file that does not exist is recorded
//! and the test fails, so that it gets looked at; one that exists is never written by a test.

use std::fmt::Write as _;

/// Numbers may differ by this much: the recorded ones are rounded, and `exp` is not the same to
/// the last bit on every OS.
const TOLERANCE: f64 = 2e-3;

/// What a script did: its name, and the state after each frame.
pub type Trace = (String, Vec<String>);

/// Compare `traces` with those recorded in `file` of the crate at `root` (its
/// `CARGO_MANIFEST_DIR`), all of them and in the same order.
///
/// # Panics
/// When they differ, or when there was no such file (it is recorded then).
pub fn check(root: &str, file: &str, traces: &[Trace]) {
    let path = std::path::Path::new(root).join(file);
    let Ok(recorded) = std::fs::read_to_string(&path) else {
        std::fs::write(&path, written(traces)).expect("record the trace");
        panic!("{file} did not exist and has been recorded: check it, then run the test again");
    };
    let recorded = read(&recorded);
    let names = |of: &[Trace]| of.iter().map(|(name, _)| name.clone()).collect::<Vec<_>>();
    assert_eq!(names(traces), names(&recorded), "the scripts in {file}");
    let mut wrong = String::new();
    for ((name, now), (_, before)) in traces.iter().zip(&recorded) {
        for frame in 0..now.len() {
            // A trace ends with the last change, and stays there.
            let was = before.get(frame).or(before.last()).map_or("", String::as_str);
            if !same(&now[frame], was) {
                let _ = writeln!(wrong, "{name}, frame {frame}:\n  was {was}\n  is  {}", now[frame]);
                break;
            }
        }
        if before.len() > now.len() {
            let _ = writeln!(wrong, "{name}: {} frames recorded, {} played", before.len(), now.len());
        }
    }
    assert!(wrong.is_empty(), "the controls no longer feel as {file} has them:\n{wrong}");
}

fn written(traces: &[Trace]) -> String {
    let mut out = String::new();
    for (name, frames) in traces {
        let _ = writeln!(out, "## {name}");
        let mut last = None;
        for (k, state) in frames.iter().enumerate() {
            if last != Some(state) {
                let _ = writeln!(out, "{k}: {state}");
                last = Some(state);
            }
        }
    }
    out
}

fn read(text: &str) -> Vec<Trace> {
    let mut traces: Vec<Trace> = Vec::new();
    for line in text.lines() {
        if let Some(name) = line.strip_prefix("## ") {
            traces.push((name.to_owned(), Vec::new()));
        } else if let Some((k, state)) = line.split_once(": ") {
            let (_, frames) = traces.last_mut().expect("a section before its frames");
            let k: usize = k.parse().expect("a frame number");
            let last = frames.last().cloned().unwrap_or_default();
            frames.resize(k, last);
            frames.push(state.to_owned());
        }
    }
    traces
}

/// Whether two states are the same, word by word, numbers within [`TOLERANCE`].
fn same(a: &str, b: &str) -> bool {
    let (a, b): (Vec<_>, Vec<_>) = (a.split(' ').collect(), b.split(' ').collect());
    a.len() == b.len()
        && a.iter().zip(&b).all(|(a, b)| match (a.parse::<f64>(), b.parse::<f64>()) {
            (Ok(a), Ok(b)) => (a - b).abs() <= TOLERANCE,
            _ => a == b,
        })
}

/// A script of input: the events of each frame.
#[derive(Clone, Default)]
pub struct Script {
    frames: Vec<Vec<egui::Event>>,
    held: egui::Modifiers,
    at: egui::Pos2,
}

impl Script {
    /// The pointer resting at `at`.
    pub fn at(at: egui::Pos2) -> Self {
        // Two frames: egui hit-tests against the widgets of the frame before.
        let over = vec![egui::Event::PointerMoved(at)];
        Self { frames: vec![over.clone(), over], held: egui::Modifiers::NONE, at }
    }

    /// `modifiers` held from here on.
    pub fn hold(mut self, modifiers: egui::Modifiers) -> Self {
        self.held = modifiers;
        self.frames.push(vec![egui::Event::ModifiersChanged(modifiers)]);
        self
    }

    /// A frame with `events`.
    pub fn events(mut self, events: Vec<egui::Event>) -> Self {
        self.frames.push(events);
        self
    }

    /// `frames` frames without input.
    pub fn wait(mut self, frames: usize) -> Self {
        self.frames.extend(std::iter::repeat_n(Vec::new(), frames));
        self
    }

    /// One scroll event.
    pub fn wheel(
        self,
        source: egui::MouseWheelSource,
        unit: egui::MouseWheelUnit,
        phase: egui::TouchPhase,
        delta: egui::Vec2,
    ) -> Self {
        let modifiers = self.held;
        self.events(vec![egui::Event::MouseWheel { unit, delta, phase, source, modifiers }])
    }

    /// Fingers put down, moved by each of `steps`, and lifted.
    pub fn swipe(self, source: egui::MouseWheelSource, steps: &[egui::Vec2]) -> Self {
        use egui::{MouseWheelUnit::Point, TouchPhase, Vec2};
        let begun = self.wheel(source, Point, TouchPhase::Start, Vec2::ZERO);
        let moved = steps.iter().fold(begun, |s, &step| s.wheel(source, Point, TouchPhase::Move, step));
        moved.wheel(source, Point, TouchPhase::End, Vec2::ZERO)
    }

    /// `button` pressed, or let go, where the pointer is.
    pub fn button(self, button: egui::PointerButton, pressed: bool) -> Self {
        let (pos, modifiers) = (self.at, self.held);
        self.events(vec![egui::Event::PointerButton { pos, button, pressed, modifiers }])
    }

    /// `button` pressed and let go.
    pub fn click(self, button: egui::PointerButton) -> Self {
        self.button(button, true).button(button, false)
    }

    /// The pointer moved by `by`.
    pub fn go(mut self, by: egui::Vec2) -> Self {
        self.at += by;
        let at = self.at;
        self.events(vec![egui::Event::PointerMoved(at)])
    }

    /// Press `button`, move by each of `steps`, and let go.
    pub fn drag(self, button: egui::PointerButton, steps: &[egui::Vec2]) -> Self {
        steps.iter().fold(self.button(button, true), |s, &step| s.go(step)).button(button, false)
    }

    /// `key` pressed and let go.
    pub fn key(self, key: egui::Key) -> Self {
        let modifiers = self.held;
        let event = |pressed| egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers };
        self.events(vec![event(true), event(false)])
    }

    /// The raw input of each frame, at 60 frames a second.
    pub fn play(self, screen: egui::Rect) -> impl Iterator<Item = egui::RawInput> {
        self.frames.into_iter().enumerate().map(move |(k, events)| egui::RawInput {
            screen_rect: Some(screen),
            time: Some(k as f64 / 60.0),
            predicted_dt: 1.0 / 60.0,
            focused: true,
            events,
            ..Default::default()
        })
    }
}

/// The wheel and the buttons of a mouse, as every view is tested with them, from a pointer
/// resting at `at`.
pub fn mouse_scripts(at: egui::Pos2) -> Vec<(String, Script)> {
    use egui::{Modifiers, MouseWheelSource as Source, MouseWheelUnit as Unit, PointerButton, TouchPhase, vec2};
    let ctrl = Modifiers::CTRL | Modifiers::COMMAND;
    let mut scripts = Vec::new();
    let mut add = |name: String, script: Script| scripts.push((name, script.wait(20)));

    // `Wheel` is what a Mac says of a mouse. Windows and Linux do not say (`Unknown`), and Wayland
    // may give a wheel in points, with a start but no end.
    for source in [Source::Wheel, Source::Unknown] {
        for (held, modifiers) in [("", Modifiers::NONE), ("ctrl ", ctrl), ("shift ", Modifiers::SHIFT)] {
            let notch = |s: Script, y| s.wheel(source, Unit::Line, TouchPhase::Move, vec2(0.0, y));
            let begun = Script::at(at).hold(modifiers);
            add(format!("{held}{source:?} one notch up"), notch(begun.clone(), 1.0));
            add(format!("{held}{source:?} one notch down"), notch(begun.clone(), -1.0));
            let quick = [1.0, 1.0, 2.0, 1.0].into_iter().fold(begun, |s, y| notch(s, y).wait(1));
            add(format!("{held}{source:?} quick notches"), notch(quick, -1.0));
        }
        let tilt = Script::at(at).wheel(source, Unit::Line, TouchPhase::Move, vec2(1.0, 0.0));
        add(format!("{source:?} tilted"), tilt);
        let page = Script::at(at).wheel(source, Unit::Page, TouchPhase::Move, vec2(0.0, 0.2));
        add(format!("{source:?} by the page"), page);
    }
    for phase in [TouchPhase::Start, TouchPhase::Move] {
        let notch = |s: Script| s.wheel(Source::Unknown, Unit::Point, TouchPhase::Move, vec2(0.0, 40.0)).wait(3);
        let first = Script::at(at).wheel(Source::Unknown, Unit::Point, phase, egui::Vec2::ZERO);
        add(format!("Unknown notches in points after {phase:?}"), notch(notch(first)));
    }

    let steps = [vec2(3.0, 1.0), vec2(9.0, -4.0), vec2(20.0, 12.0), vec2(-6.0, 15.0)];
    for button in [PointerButton::Primary, PointerButton::Secondary, PointerButton::Middle] {
        for (held, modifiers) in
            [("", Modifiers::NONE), ("ctrl ", ctrl), ("shift ", Modifiers::SHIFT), ("alt ", Modifiers::ALT)]
        {
            let begun = Script::at(at).hold(modifiers);
            add(format!("{held}{button:?} drag"), begun.clone().drag(button, &steps));
            add(format!("{held}{button:?} click"), begun.click(button));
        }
        add(format!("{button:?} shaky click"), Script::at(at).drag(button, &[vec2(2.0, 1.0), vec2(-1.0, 1.0)]));
        add(format!("{button:?} double click"), Script::at(at).click(button).click(button));
        let long = Script::at(at).button(button, true).go(vec2(600.0, 0.0)).go(vec2(-30.0, 10.0));
        add(format!("{button:?} drag off the view"), long.button(button, false));
    }
    scripts
}

/// Swipes and pinches on a trackpad, as every view is tested with them.
pub fn trackpad_scripts(at: egui::Pos2) -> Vec<(String, Script)> {
    use egui::{Event, Modifiers, MouseWheelSource as Source, MouseWheelUnit as Unit, TouchPhase, vec2};
    let ctrl = Modifiers::CTRL | Modifiers::COMMAND;
    let mut scripts = Vec::new();
    let mut add = |name: String, script: Script| scripts.push((name, script.wait(20)));
    let steps = [vec2(1.0, -2.0), vec2(6.0, -14.0), vec2(15.0, -30.0), vec2(-4.0, 3.0)];
    for (held, modifiers) in [("", Modifiers::NONE), ("ctrl ", ctrl), ("shift ", Modifiers::SHIFT)] {
        let begun = Script::at(at).hold(modifiers);
        // A Mac.
        add(format!("{held}swipe"), begun.clone().swipe(Source::Trackpad, &steps));
        let thrown = begun.clone().swipe(Source::Trackpad, &steps[..3]);
        add(format!("{held}swipe with momentum"), thrown.swipe(Source::Momentum, &[steps[2], steps[1], steps[0]]));
        // Windows and X11: a wheel by parts of a notch. Wayland: points, begun and ended.
        let parts = steps
            .iter()
            .fold(begun.clone(), |s, &step| s.wheel(Source::Unknown, Unit::Line, TouchPhase::Move, step / 40.0));
        add(format!("{held}swipe as parts of a notch"), parts);
        add(format!("{held}swipe of an unknown source"), begun.clone().swipe(Source::Unknown, &steps));
        let pinch = [1.02, 1.1, 0.97].into_iter().fold(begun, |s, by| s.events(vec![Event::Zoom(by)]));
        add(format!("{held}pinch"), pinch);
    }
    let both = Script::at(at)
        .wheel(Source::Trackpad, Unit::Point, TouchPhase::Start, egui::Vec2::ZERO)
        .events(vec![
            Event::Zoom(1.1),
            Event::MouseWheel {
                unit: Unit::Point,
                delta: vec2(5.0, 7.0),
                phase: TouchPhase::Move,
                source: Source::Trackpad,
                modifiers: Modifiers::NONE,
            },
        ])
        .wheel(Source::Trackpad, Unit::Point, TouchPhase::End, egui::Vec2::ZERO);
    add("swipe and pinch in one frame".to_owned(), both);
    scripts
}
