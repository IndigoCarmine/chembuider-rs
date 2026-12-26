//! The modifiers, the shortcuts and the drawing keys.

use super::*;
use egui::Key;

const SHIFT: Modifiers = Modifiers::SHIFT;
const ALT: Modifiers = Modifiers::ALT;
/// macOS's Cmd, and its Ctrl, which there is not the command key.
const CMD: Modifiers = Modifiers { mac_cmd: true, command: true, ..Modifiers::NONE };
const MAC_CTRL: Modifiers = Modifiers::CTRL;

#[test]
fn what_the_modifiers_mean() {
    let held = |m| Recommended.held(m);
    assert_eq!(held(Modifiers::NONE), Held::default());
    assert_eq!(held(CTRL), Held { select: true, ..Default::default() });
    assert_eq!(held(CMD), Held { select: true, ..Default::default() });
    assert_eq!(held(MAC_CTRL), Held::default());
    assert_eq!(held(SHIFT), Held { shift: true, ..Default::default() });
    assert_eq!(held(ALT), Held { turn: true, ..Default::default() });
    let steps = [Modifiers::NONE, ALT, SHIFT, CTRL, CTRL | SHIFT].map(|m| held(m).step());
    assert_eq!(steps, [Step::Normal, Step::Normal, Step::Fine, Step::Coarse, Step::Fine]);
}

/// Every shortcut, with every modifier: no key gives a command but these.
#[test]
fn the_editor_s_shortcuts() {
    let command = |key, m| Recommended.command(key, m);
    let tool = |tool: Tool| [tool.clone(), tool.clone(), tool].map(|t| Some(Command::Tool(t)));
    for key in Key::ALL {
        for m in [Modifiers::NONE, SHIFT, ALT, SHIFT | ALT] {
            assert_eq!(command(*key, m), None, "{key:?} {m:?}");
        }
        for ctrl in [CTRL, CMD, MAC_CTRL] {
            // With Ctrl alone, with Shift as well, and with Alt as well.
            let expected = match key {
                Key::Num0 => [Some(Command::Fit), Some(Command::Fit), Some(Command::Fit)],
                Key::Num1 => tool(Tool::Select),
                Key::Num2 => tool(Tool::Bond),
                Key::Num3 => tool(Tool::Eraser),
                Key::Num4 => tool(Tool::Rotate3D),
                Key::A => [(ctrl != MAC_CTRL).then_some(Command::SelectAll), None, None],
                Key::F => [None, Some(Command::Flip), None],
                Key::K => [Some(Command::CleanUp), Some(Command::CleanUpReaction), Some(Command::CleanUp)],
                Key::R => [Some(Command::AskAngle), None, None],
                Key::Y => [Some(Command::Redo), Some(Command::Redo), Some(Command::Redo)],
                Key::Z => [Some(Command::Undo), Some(Command::Redo), Some(Command::Undo)],
                _ => [None, None, None],
            };
            for (m, expected) in [ctrl, ctrl | SHIFT, ctrl | ALT].into_iter().zip(expected) {
                assert_eq!(command(*key, m), expected, "{key:?} {m:?}");
            }
        }
    }
}

#[test]
fn the_drawing_keys() {
    let drawing = |key, m| Recommended.drawing_key(key, m).map(|k| (k.key, k.shift, k.ctrl, k.alt));
    let key = |name: &str, shift, ctrl, alt| Some((name.to_owned(), shift, ctrl, alt));
    assert_eq!(drawing(Key::O, Modifiers::NONE), key("o", false, false, false));
    assert_eq!(drawing(Key::O, SHIFT), key("O", true, false, false));
    assert_eq!(drawing(Key::Num3, SHIFT), key("#", true, false, false));
    assert_eq!(drawing(Key::O, ALT), key("o", false, false, true));
    assert_eq!(drawing(Key::O, CTRL), key("o", false, true, false));
    assert_eq!(drawing(Key::O, CMD), None, "a menu's");
    assert_eq!(drawing(Key::ArrowUp, CMD), key("ArrowUp", false, true, false), "as Ctrl");
    assert_eq!(drawing(Key::Backspace, CMD), key("Backspace", false, false, false));
    assert_eq!(drawing(Key::F5, Modifiers::NONE), None);
}

/// A command is judged by the modifiers at the press, not at the end of the frame.
#[test]
fn a_command_is_read_with_the_modifiers_of_its_press() {
    let press = Event::Key { key: Key::Z, physical_key: None, pressed: true, repeat: false, modifiers: CTRL };
    let mut release = press.clone();
    if let Event::Key { pressed, .. } = &mut release {
        *pressed = false;
    }
    assert_eq!(command_of(&Recommended, &press), Some(Command::Undo));
    assert_eq!(command_of(&Recommended, &release), None);
    let seen = frames(vec![press], |ctx| ctx.input(|i| (given(&Recommended, i, &Command::Undo), i.modifiers.ctrl)));
    assert_eq!(seen[0], (true, false));
    assert_eq!(seen[1], (false, false));
}

/// A host may have one thing its own way: the rest stays as recommended.
#[test]
fn a_map_changes_only_what_it_says() {
    struct Still;
    impl InputMap for Still {
        fn scroll(&self, _: &egui::Context, _: View) -> Vec<ViewAction> {
            Vec::new()
        }
    }
    let map: &dyn InputMap = &Still;
    assert_eq!(map.command(Key::Z, CTRL), Some(Command::Undo));
    assert_eq!(map.held(ALT), Recommended.held(ALT));
}
