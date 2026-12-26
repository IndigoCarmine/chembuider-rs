//! How the canvas answers the mouse, the trackpad and the keyboard, frame by frame, against the
//! traces recorded in `feel/` (see [`crate::feel`]).
//!
//! `feel/mouse.txt` and `feel/keys.txt` are not to change when the trackpad is tuned: only
//! `feel/trackpad.txt` is. To record a trace anew, delete its file and run the tests twice.

use crate::feel::{Script, Trace, check, mouse_scripts, trackpad_scripts};
use crate::molecule::BondOrder;
use crate::testkit::{CANVAS, run_ui};
use crate::widget::{ChemStructEditor, Tool};

/// Two carbons, bonded, the second of them selected; the view a little moved and zoomed.
fn editor(tool: Tool) -> ChemStructEditor {
    let mut editor = ChemStructEditor { zoom: 1.3, pan: egui::vec2(25.0, -15.0), tool, ..Default::default() };
    let a = editor.molecule.add_atom("C".to_owned(), [0.0, 0.0], 0);
    let b = editor.molecule.add_atom("C".to_owned(), [1.5, 0.0], 0);
    editor.molecule.add_bond(a, b, BondOrder::Single);
    editor.selected_atoms.insert(b);
    editor
}

/// Play `script` to `editor`, and what the frames leave behind.
fn play(name: String, mut editor: ChemStructEditor, script: Script) -> Trace {
    let ctx = egui::Context::default();
    let mut states = Vec::new();
    for raw in script.play(CANVAS) {
        let mut menu = false;
        let _ = run_ui(&ctx, raw, |ui| menu |= editor.show(ui).response.secondary_clicked());
        states.push(state(&editor, menu));
    }
    (name, states)
}

fn state(e: &ChemStructEditor, menu: bool) -> String {
    let mut out = format!("pan {:.4} {:.4} zoom {:.4} tool {}", e.pan.x, e.pan.y, e.zoom, e.tool);
    for atom in &e.molecule.atoms {
        let selected = if e.selected_atoms.contains(&atom.id) { "*" } else { "" };
        out += &format!(" {}{selected} {:.4} {:.4}", atom.element, atom.pos[0], atom.pos[1]);
    }
    out += &format!(" bonds {} undo {}", e.molecule.bonds.len(), e.undo_stack.len());
    if e.gesture().is_some() {
        out += " gesture";
    }
    if menu {
        out += " menu";
    }
    if e.rotate_edit.is_some() {
        out += " angle-box";
    }
    if e.is_cleaning() {
        out += " cleaning";
    }
    out
}

/// Where the pointer rests: on the first carbon, or on empty canvas away from the centre.
fn places() -> [(&'static str, egui::Pos2); 2] {
    let on_atom = editor(Tool::Select).mol_to_screen([0.0, 0.0], CANVAS.center());
    [("on an atom", on_atom), ("on empty canvas", CANVAS.min + egui::vec2(150.0, 420.0))]
}

fn traces(scripts: fn(egui::Pos2) -> Vec<(String, Script)>) -> Vec<Trace> {
    let mut traces = Vec::new();
    for (place, at) in places() {
        for (name, script) in scripts(at) {
            traces.push(play(format!("{name}, {place}"), editor(Tool::Select), script));
        }
    }
    traces
}

#[test]
fn the_mouse_feels_as_recorded() {
    let mut traces = traces(mouse_scripts);
    // What a plain drag and a click do is the tool's; what the modifiers and the other buttons
    // do is not.
    let [(_, on_atom), _] = places();
    for tool in [Tool::Bond, Tool::Arrow(crate::molecule::ArrowKind::Reaction), Tool::Rotate3D] {
        for (name, script) in mouse_scripts(on_atom).into_iter().filter(|(name, _)| name.ends_with("drag")) {
            traces.push(play(format!("{name}, {tool} tool"), editor(tool.clone()), script));
        }
    }
    check(env!("CARGO_MANIFEST_DIR"), "src/widget/feel/mouse.txt", &traces);
}

#[test]
fn the_trackpad_feels_as_recorded() {
    check(env!("CARGO_MANIFEST_DIR"), "src/widget/feel/trackpad.txt", &traces(trackpad_scripts));
}

#[test]
fn the_keys_do_as_recorded() {
    use egui::{Key, Modifiers};
    let ctrl = Modifiers::CTRL | Modifiers::COMMAND;
    // macOS: Cmd, and Ctrl, which there is not the command key.
    let cmd = Modifiers::MAC_CMD | Modifiers::COMMAND;
    let shift = Modifiers::SHIFT;
    let held = [
        ("", Modifiers::NONE),
        ("shift ", shift),
        ("alt ", Modifiers::ALT),
        ("ctrl ", ctrl),
        ("ctrl shift ", ctrl | shift),
        ("ctrl alt ", ctrl | Modifiers::ALT),
        ("cmd ", cmd),
        ("cmd shift ", cmd | shift),
        ("mac ctrl ", Modifiers::CTRL),
    ];
    let keys = [
        Key::Num0,
        Key::Num1,
        Key::Num2,
        Key::Num3,
        Key::Num4,
        Key::A,
        Key::F,
        Key::N,
        Key::R,
        Key::Y,
        Key::Z,
        Key::Escape,
        Key::Delete,
        Key::ArrowRight,
    ];
    let [(_, on_atom), _] = places();
    let mut traces = Vec::new();
    for (name, modifiers) in held {
        for key in keys {
            // Something to undo and to redo. All carbons in a chain: with no label drawn, the
            // fit does not hang on the fonts of the machine.
            let mut editor = editor(Tool::Bond);
            let mut selected = editor.selected_atoms.clone();
            let mut end = editor.molecule.atoms[1].id;
            for (x, y) in [(3.0, 1.0), (4.5, 1.0)] {
                editor.push_undo();
                let next = editor.molecule.add_atom("C".to_owned(), [x, y], 0);
                editor.molecule.add_bond(end, next, BondOrder::Single);
                end = next;
                if selected.len() < 2 {
                    selected.insert(next);
                }
            }
            editor.undo();
            editor.selected_atoms = selected;
            let script = Script::at(on_atom).hold(modifiers).key(key).wait(2);
            traces.push(play(format!("{name}{key:?}"), editor, script));
        }
    }
    check(env!("CARGO_MANIFEST_DIR"), "src/widget/feel/keys.txt", &traces);
}

/// macOS may give a pinch that is not a number: the canvas stays, and takes the next one.
#[test]
fn a_pinch_that_is_not_a_number_does_not_lose_the_view() {
    let [(_, at), _] = places();
    let pinch = |s: Script, by| s.events(vec![egui::Event::Zoom(by)]).wait(1);
    let (_, bad) = play(String::new(), editor(Tool::Select), pinch(Script::at(at), f32::NAN));
    assert_eq!(bad.first(), bad.last());
    let after = pinch(pinch(Script::at(at), f32::NAN), 1.5);
    let (_, after) = play(String::new(), editor(Tool::Select), after);
    assert!(after.last().unwrap().contains("zoom 1.9500"), "{after:?}");
}
