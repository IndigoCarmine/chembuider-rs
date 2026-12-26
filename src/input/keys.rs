//! The modifiers, the editor's shortcuts and the drawing keys.

use super::{Command, DrawingKey, Held};
use crate::widget::Tool;

/// Ctrl (Cmd on macOS) selects, Shift moves and Alt turns.
pub(super) fn held(modifiers: egui::Modifiers) -> Held {
    Held { select: modifiers.command, shift: modifiers.shift, turn: modifiers.alt }
}

/// The shortcuts go by Ctrl, and on macOS by Cmd as well; but for `A`, which macOS has with Cmd
/// alone.
pub(super) fn command(key: egui::Key, m: egui::Modifiers) -> Option<Command> {
    use egui::Key;
    if !(m.ctrl || m.command) {
        return None;
    }
    Some(match key {
        Key::Num0 => Command::Fit,
        Key::Num1 => Command::Tool(Tool::Select),
        Key::Num2 => Command::Tool(Tool::Bond),
        Key::Num3 => Command::Tool(Tool::Eraser),
        Key::Num4 => Command::Tool(Tool::Rotate3D),
        Key::A if m.command && !m.shift && !m.alt => Command::SelectAll,
        Key::F if m.shift && !m.alt => Command::Flip,
        Key::K if m.shift => Command::CleanUpReaction,
        Key::K => Command::CleanUp,
        Key::R if !m.shift && !m.alt => Command::AskAngle,
        Key::Y => Command::Redo,
        Key::Z if m.shift => Command::Redo,
        Key::Z => Command::Undo,
        _ => return None,
    })
}

/// Every key that [`key_to_str`] names is one.
///
/// A character typed with macOS's Cmd is left out: it is a menu shortcut, the editor's or the
/// host's, never the letter that draws (Cmd+A must not fuse the benzene ring of `a`).
pub(super) fn drawing_key(key: egui::Key, modifiers: egui::Modifiers) -> Option<DrawingKey> {
    use egui::Key;
    let name = key_to_str(key, modifiers.shift)?;
    if modifiers.mac_cmd && name.chars().count() == 1 {
        return None;
    }
    // Cmd with an arrow moves the selection, as Ctrl does (which macOS keeps for itself);
    // Cmd+Backspace stays a plain Backspace.
    let arrow = matches!(key, Key::ArrowLeft | Key::ArrowRight | Key::ArrowUp | Key::ArrowDown);
    Some(DrawingKey {
        key: name,
        shift: modifiers.shift,
        ctrl: modifiers.ctrl || (modifiers.mac_cmd && arrow),
        alt: modifiers.alt,
    })
}

/// The name of `key` (see [`DrawingKey::key`]), if it is one the drawing takes.
pub(crate) fn key_to_str(key: egui::Key, shift: bool) -> Option<String> {
    use egui::Key::*;
    let s: &str = match key {
        A => {
            if shift {
                "A"
            } else {
                "a"
            }
        }
        B => {
            if shift {
                "B"
            } else {
                "b"
            }
        }
        C => {
            if shift {
                "C"
            } else {
                "c"
            }
        }
        D => {
            if shift {
                "D"
            } else {
                "d"
            }
        }
        E => {
            if shift {
                "E"
            } else {
                "e"
            }
        }
        F => {
            if shift {
                "F"
            } else {
                "f"
            }
        }
        G => {
            if shift {
                "G"
            } else {
                "g"
            }
        }
        H => {
            if shift {
                "H"
            } else {
                "h"
            }
        }
        I => {
            if shift {
                "I"
            } else {
                "i"
            }
        }
        J => {
            if shift {
                "J"
            } else {
                "j"
            }
        }
        K => {
            if shift {
                "K"
            } else {
                "k"
            }
        }
        L => {
            if shift {
                "L"
            } else {
                "l"
            }
        }
        M => {
            if shift {
                "M"
            } else {
                "m"
            }
        }
        N => {
            if shift {
                "N"
            } else {
                "n"
            }
        }
        O => {
            if shift {
                "O"
            } else {
                "o"
            }
        }
        P => {
            if shift {
                "P"
            } else {
                "p"
            }
        }
        Q => {
            if shift {
                "Q"
            } else {
                "q"
            }
        }
        R => {
            if shift {
                "R"
            } else {
                "r"
            }
        }
        S => {
            if shift {
                "S"
            } else {
                "s"
            }
        }
        T => {
            if shift {
                "T"
            } else {
                "t"
            }
        }
        U => {
            if shift {
                "U"
            } else {
                "u"
            }
        }
        V => {
            if shift {
                "V"
            } else {
                "v"
            }
        }
        W => {
            if shift {
                "W"
            } else {
                "w"
            }
        }
        X => {
            if shift {
                "X"
            } else {
                "x"
            }
        }
        Y => {
            if shift {
                "Y"
            } else {
                "y"
            }
        }
        Z => {
            if shift {
                "Z"
            } else {
                "z"
            }
        }
        Num0 => {
            if shift {
                ")"
            } else {
                "0"
            }
        }
        Num1 => {
            if shift {
                "!"
            } else {
                "1"
            }
        }
        Num2 => {
            if shift {
                "@"
            } else {
                "2"
            }
        }
        Num3 => {
            if shift {
                "#"
            } else {
                "3"
            }
        }
        Num4 => {
            if shift {
                "$"
            } else {
                "4"
            }
        }
        Num5 => {
            if shift {
                "%"
            } else {
                "5"
            }
        }
        Num6 => {
            if shift {
                "^"
            } else {
                "6"
            }
        }
        Num7 => {
            if shift {
                "&"
            } else {
                "7"
            }
        }
        Num8 => {
            if shift {
                "*"
            } else {
                "8"
            }
        }
        Num9 => {
            if shift {
                "("
            } else {
                "9"
            }
        }
        Plus => "+",
        Minus => {
            if shift {
                "_"
            } else {
                "-"
            }
        }
        Equals => {
            if shift {
                "+"
            } else {
                "="
            }
        }
        Backtick => "`",
        ArrowRight => "ArrowRight",
        ArrowLeft => "ArrowLeft",
        ArrowUp => "ArrowUp",
        ArrowDown => "ArrowDown",
        Enter => "Enter",
        Space => "Space",
        Tab => "Tab",
        Delete => "Delete",
        Backspace => "Backspace",
        Escape => "Escape",
        _ => return None,
    };
    Some(s.to_string())
}
