//! Swipes and pinches. Tuning the trackpad changes these, and `mouse.rs` not.

use super::*;
use egui::MouseWheelSource::{Momentum, Trackpad, Unknown};

#[test]
fn a_swipe_and_its_momentum_move_the_view_with_the_fingers() {
    for source in [Trackpad, Momentum] {
        for view in [View::Page, View::Space] {
            for delta in [vec2(12.0, 0.0), vec2(0.0, -7.0), vec2(-30.0, 20.0)] {
                assert_asked(asked(swipe(delta, source, Modifiers::NONE), view), (delta, 1.0));
            }
        }
    }
}

/// All of it in the frame it comes in: nothing is smoothed.
#[test]
fn a_swipe_is_not_delayed() {
    let delta = vec2(30.0, -40.0);
    let frames = frames(swipe(delta, Trackpad, Modifiers::NONE), |ctx| Recommended.scroll(ctx, View::Page));
    assert_eq!(frames[1], [ViewAction::Pan(delta)]);
    assert!(frames.iter().skip(2).all(Vec::is_empty), "{frames:?}");
}

#[test]
fn with_ctrl_a_swipe_zooms() {
    let zoomed = asked(swipe(vec2(0.0, 40.0), Trackpad, CTRL), View::Page);
    assert_asked(zoomed, (Vec2::ZERO, 1.221_403));
}

#[test]
fn a_pinch_zooms_by_itself_also_where_scrolls_turn_something() {
    let pinch = || vec![Event::Zoom(1.25), Event::Zoom(0.9)];
    assert_asked(asked(pinch(), View::Page), (Vec2::ZERO, 1.125));
    let (notches, view) = turned(pinch());
    assert_eq!(notches, 0.0);
    assert_asked(view, (Vec2::ZERO, 1.125));
}

#[test]
fn a_swipe_turns_and_its_momentum_does_not() {
    for (source, notches) in [(Trackpad, 0.5), (Unknown, 0.5), (Momentum, 0.0)] {
        for modifiers in [Modifiers::NONE, CTRL] {
            let (turned, view) = turned(swipe(vec2(5.0, 20.0), source, modifiers));
            assert_eq!(turned, notches, "{source:?}");
            assert_asked(view, (Vec2::ZERO, 1.0));
        }
    }
}

/// Where the system does not tell a trackpad (Windows, Linux) a swipe does as a wheel does.
#[test]
fn a_swipe_of_an_unknown_source_zooms_as_a_wheel() {
    let zoom = (20.0_f32 * 0.002).exp();
    assert_asked(asked(swipe(vec2(5.0, 20.0), Unknown, Modifiers::NONE), View::Page), (Vec2::ZERO, zoom));
    let part = scrolls(MouseWheelUnit::Line, vec2(0.0, 0.1), Unknown, Modifiers::NONE);
    assert_asked(asked(vec![part; 5], View::Page), (Vec2::ZERO, zoom));
}

/// A pinch that is not a number (macOS may give one), or that is none but for rounding, leaves
/// every view as it is.
#[test]
fn a_pinch_that_is_none_does_nothing() {
    for factor in [f32::NAN, 1.0, 1.0 + f32::EPSILON, 1.0 - f32::EPSILON] {
        let pinch = || vec![Event::Zoom(factor)];
        for view in [View::Page, View::Space] {
            let actions = frames(pinch(), |ctx| Recommended.scroll(ctx, view));
            assert!(actions.iter().all(Vec::is_empty), "{factor} {view:?}: {actions:?}");
        }
        let turns = frames(pinch(), |ctx| Recommended.turn(ctx));
        assert!(turns.iter().all(|turn| *turn == (0.0, Vec::new())), "{factor}: {turns:?}");
    }
}
