//! The wheel. These numbers are how a mouse feels: they stay when the trackpad is tuned.

use super::*;

/// The zoom of a notch: 40 points of scrolling at 0.002 a point.
const NOTCH: f32 = 1.083_287;
/// The same with Ctrl, which egui makes a zoom of itself (a factor of e for 200 points).
const CTRL_NOTCH: f32 = 1.221_403;

fn notch(y: f32, source: MouseWheelSource, modifiers: Modifiers) -> Vec<Event> {
    vec![scrolls(MouseWheelUnit::Line, vec2(0.0, y), source, modifiers)]
}

#[test]
fn a_notch_zooms_by_the_same_factor_in_every_view() {
    for source in SOURCES {
        for view in [View::Page, View::Space] {
            for alt in [Modifiers::NONE, Modifiers::ALT] {
                assert_asked(asked(notch(1.0, source, alt), view), (Vec2::ZERO, NOTCH));
                assert_asked(asked(notch(-1.0, source, alt), view), (Vec2::ZERO, 1.0 / NOTCH));
                assert_asked(asked(notch(3.0, source, alt), view), (Vec2::ZERO, NOTCH.powi(3)));
            }
            assert_asked(asked(notch(1.0, source, CTRL), view), (Vec2::ZERO, CTRL_NOTCH));
        }
    }
}

/// The zoom of one notch is spread over frames, more in the first ones: each of them.
#[test]
fn a_notch_eases_out() {
    for source in SOURCES {
        let zooms: Vec<f32> = frames(notch(1.0, source, Modifiers::NONE), |ctx| Recommended.scroll(ctx, View::Page))
            .into_iter()
            .map_while(|actions| match actions[..] {
                [ViewAction::Zoom(by)] => Some(by),
                [] => None,
                _ => panic!("{actions:?}"),
            })
            .collect();
        let expected = [1.02582, 1.01752, 1.01190, 1.00810, 1.00551, 1.00375, 1.00255, 1.00174, 1.00118, 1.00081];
        assert!(zooms.len() > expected.len(), "{zooms:?}");
        for (zoom, expected) in zooms.iter().zip(expected) {
            assert!((zoom - expected).abs() < 2e-4, "{source:?}: {zooms:?}");
        }
    }
}

#[test]
fn shift_or_a_tilt_moves_a_page_sideways_and_nothing_in_space() {
    for source in SOURCES {
        let tilt = vec![scrolls(MouseWheelUnit::Line, vec2(1.0, 0.0), source, Modifiers::NONE)];
        for events in [notch(1.0, source, Modifiers::SHIFT), tilt] {
            assert_asked(asked(events.clone(), View::Page), (vec2(40.0, 0.0), 1.0));
            assert_asked(asked(events, View::Space), (Vec2::ZERO, 1.0));
        }
    }
}

#[test]
fn a_notch_turns_by_one_whatever_is_held() {
    for source in SOURCES {
        for modifiers in [Modifiers::NONE, Modifiers::SHIFT, CTRL] {
            for y in [1.0, -2.0] {
                let (notches, view) = turned(notch(y, source, modifiers));
                assert_eq!(notches, y, "{source:?} {modifiers:?}");
                assert_asked(view, (Vec2::ZERO, 1.0));
            }
        }
        let points = vec![scrolls(MouseWheelUnit::Point, vec2(0.0, 40.0), source, Modifiers::NONE)];
        assert_eq!(turned(points).0, 1.0, "a notch in points");
    }
}

/// Whole notches of a source the system does not tell (Windows, Linux) are a mouse's, by lines
/// or by points, however a trackpad comes to be recognised there.
#[test]
fn whole_notches_of_an_unknown_source_are_a_mouse_s() {
    let unknown = MouseWheelSource::Unknown;
    for notches in [1.0, -1.0, 2.0, 5.0] {
        for (unit, size) in [(MouseWheelUnit::Line, 1.0), (MouseWheelUnit::Point, 40.0)] {
            let event = scrolls(unit, vec2(0.0, notches * size), unknown, Modifiers::NONE);
            assert_asked(asked(vec![event; 3], View::Page), (Vec2::ZERO, NOTCH.powf(3.0 * notches)));
        }
    }
}
