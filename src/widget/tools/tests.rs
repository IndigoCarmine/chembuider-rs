//! The default behaviour and what each tool changes of it: the same keys in every tool, one undo
//! step per change and none for no change, drags that end cleanly when the tool changes, and the
//! keyboard and pointer reaching the canvas when other widgets have focus.

use super::Gesture;
use crate::molecule::{ArrowKind, BondOrder, BondStereo};
use crate::testkit::{CANVAS, chord, run_frame, run_frame_with_modifiers, run_ui};
use crate::widget::{ChemStructEditor, Tool, interact};

const ALL_TOOLS: [Tool; 6] =
    [Tool::Select, Tool::Bond, Tool::Eraser, Tool::Arrow(ArrowKind::Reaction), Tool::Text, Tool::Rotate3D];

fn mid() -> egui::Pos2 {
    CANVAS.center()
}

fn button(pos: egui::Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() }
}

fn frame(ctx: &egui::Context, editor: &mut ChemStructEditor, events: Vec<egui::Event>) {
    run_frame(ctx, CANVAS, editor, events);
}

/// Bring the pointer to `at`. Two frames: egui hit-tests against the widgets of the frame
/// before, and a new context has none.
fn point(ctx: &egui::Context, editor: &mut ChemStructEditor, at: egui::Pos2) {
    frame(ctx, editor, vec![egui::Event::PointerMoved(at)]);
    frame(ctx, editor, vec![egui::Event::PointerMoved(at)]);
}

/// Press `spec` (see [`chord`]) with the pointer resting where it is.
fn key(ctx: &egui::Context, editor: &mut ChemStructEditor, spec: &str) {
    let (events, modifiers) = chord(spec);
    run_frame_with_modifiers(ctx, CANVAS, editor, events, modifiers);
}

/// An editor with `tool` and a C–C bond: the first carbon at the canvas centre.
fn two_carbons(tool: Tool) -> (ChemStructEditor, u32, u32, u32) {
    let mut editor = ChemStructEditor { tool, ..Default::default() };
    let a = editor.molecule.add_atom("C".to_string(), [0.0, 0.0], 0);
    let b = editor.molecule.add_atom("C".to_string(), [1.5, 0.0], 0);
    let bond = editor.molecule.add_bond(a, b, BondOrder::Single);
    (editor, a, b, bond)
}

/// The midpoint of the bond between the two carbons on screen.
fn bond_mid(editor: &ChemStructEditor) -> egui::Pos2 {
    editor.mol_to_screen([0.75, 0.0], mid())
}

/// The drawing keys act the same whatever the tool: an element on the atom under the pointer,
/// one undo step, which undo takes back.
#[test]
fn an_atom_key_does_the_same_in_every_tool_and_is_one_undo_step() {
    for tool in ALL_TOOLS {
        let ctx = egui::Context::default();
        let (mut editor, a, _, _) = two_carbons(tool.clone());
        point(&ctx, &mut editor, mid());
        key(&ctx, &mut editor, "o");
        assert_eq!(editor.molecule.atom_by_id(a).unwrap().element, "O", "{tool}: `o` on the hovered atom");
        assert_eq!(editor.undo_stack.len(), 1, "{tool}: one undo step");
        assert!(editor.undo());
        assert_eq!(editor.molecule.atom_by_id(a).unwrap().element, "C", "{tool}: undo puts it back");
    }
}

/// A bond key on the hovered bond, in every tool.
#[test]
fn a_bond_key_does_the_same_in_every_tool() {
    for tool in ALL_TOOLS {
        let ctx = egui::Context::default();
        let (mut editor, _, _, bond) = two_carbons(tool.clone());
        let on_bond = bond_mid(&editor);
        point(&ctx, &mut editor, on_bond);
        assert_eq!(editor.hovered_bond, Some(bond), "{tool}");
        key(&ctx, &mut editor, "2");
        assert_eq!(editor.molecule.bond_by_id(bond).unwrap().order, BondOrder::Double, "{tool}: `2` on the bond");
        assert_eq!(editor.undo_stack.len(), 1, "{tool}");
    }
}

/// `t` opens the label box, Caps Lock on or not, as the backtick does, and its own letter is no
/// part of the label, even with the label typed in the same frame.
#[test]
fn t_opens_the_label_box() {
    for (k, own) in [("t", "t"), ("T", "T"), ("`", "`")] {
        let ctx = egui::Context::default();
        let (mut editor, a, _, _) = two_carbons(Tool::Bond);
        point(&ctx, &mut editor, mid());
        let mut events = chord(k).0;
        events.insert(1, egui::Event::Text(own.into()));
        events.extend(chord("o").0);
        events.push(egui::Event::Text("OMe".into()));
        frame(&ctx, &mut editor, events);
        for _ in 0..3 {
            frame(&ctx, &mut editor, Vec::new());
        }
        assert_eq!(editor.label_edit, Some((a, "OMe".to_string())), "{k}");
        key(&ctx, &mut editor, "Enter");
        frame(&ctx, &mut editor, Vec::new());
        assert_eq!(element(&editor, a), "OMe", "{k}");
    }
}

/// A `t` the user's own configuration gives a meaning keeps it; the backtick still opens the box.
#[test]
fn a_configured_t_comes_before_the_label_box() {
    let ctx = egui::Context::default();
    let (mut editor, _, _, _) = two_carbons(Tool::Bond);
    let own = serde_json::json!({ "key": "t", "chain": 3 });
    editor.config.atom_shortcuts.push(serde_json::from_value(own).unwrap());
    point(&ctx, &mut editor, mid());
    let before = editor.molecule.atoms.len();
    key(&ctx, &mut editor, "t");
    assert!(editor.label_edit.is_none());
    assert_eq!(editor.molecule.atoms.len(), before + 3);
    // On the end of the chain just drawn, where the keys go on from.
    let end = editor.molecule.atoms.last().unwrap().id;
    key(&ctx, &mut editor, "`");
    assert_eq!(editor.label_edit.as_ref().map(|(id, _)| *id), Some(end));
}

/// The shipped keys leave `t` to the label box.
#[test]
fn no_shipped_shortcut_takes_t() {
    let editor = ChemStructEditor::default();
    assert!(!["t", "T"].iter().any(|k| interact::is_configured_key(&editor, k)));
}

/// The backtick opens the label box, and `x` expands a label, in every tool.
#[test]
fn label_keys_work_in_every_tool() {
    for tool in ALL_TOOLS {
        let ctx = egui::Context::default();
        let (mut editor, a, _, _) = two_carbons(tool.clone());
        point(&ctx, &mut editor, mid());
        key(&ctx, &mut editor, "`");
        assert_eq!(editor.label_edit.as_ref().map(|(id, _)| *id), Some(a), "{tool}: the label box opens");
        editor.label_edit = None;

        editor.molecule.atom_by_id_mut(a).unwrap().element = "Ph".to_string();
        frame(&ctx, &mut editor, Vec::new());
        let before = editor.molecule.atoms.len();
        key(&ctx, &mut editor, "x");
        assert!(editor.molecule.atoms.len() > before, "{tool}: `x` expands Ph");
    }
}

/// An element key on empty canvas starts a new atom at the pointer, in every tool.
#[test]
fn an_element_key_places_an_atom_at_the_pointer_in_every_tool() {
    for tool in ALL_TOOLS {
        let ctx = egui::Context::default();
        let mut editor = ChemStructEditor { tool: tool.clone(), ..Default::default() };
        frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(mid() + egui::vec2(50.0, 0.0))]);
        key(&ctx, &mut editor, "O");
        assert_eq!(editor.molecule.atoms.len(), 1, "{tool}");
        assert_eq!(editor.molecule.atoms[0].element, "O", "{tool}");
    }
}

/// Delete takes the selection away whatever the tool, the Bond tool's lasso included.
#[test]
fn delete_removes_the_selection_in_every_tool() {
    for tool in ALL_TOOLS {
        let ctx = egui::Context::default();
        let (mut editor, a, b, _) = two_carbons(tool.clone());
        editor.selected_atoms.extend([a, b]);
        frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(CANVAS.min + egui::vec2(10.0, 10.0))]);
        key(&ctx, &mut editor, "Delete");
        assert!(editor.molecule.atoms.is_empty(), "{tool}: the selection is deleted");
        assert_eq!(editor.undo_stack.len(), 1, "{tool}: in one undo step");
    }
}

/// A click that changes nothing leaves no undo step behind.
#[test]
fn a_click_that_changes_nothing_leaves_no_undo_step() {
    for tool in [Tool::Select, Tool::Eraser] {
        let ctx = egui::Context::default();
        let (mut editor, _, _, _) = two_carbons(tool.clone());
        let empty = mid() + egui::vec2(0.0, 150.0);
        frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(empty)]);
        frame(&ctx, &mut editor, vec![button(empty, true)]);
        frame(&ctx, &mut editor, vec![button(empty, false)]);
        assert!(editor.undo_stack.is_empty(), "{tool}");
    }
    // The Bond tool on a page text: the default, a selection, which is no change to undo.
    let ctx = egui::Context::default();
    let mut editor = ChemStructEditor { tool: Tool::Text, ..Default::default() };
    editor.molecule.add_text([0.0, 0.0], "rt".to_string());
    frame(&ctx, &mut editor, Vec::new());
    editor.tool = Tool::Bond;
    let on_text = mid() + egui::vec2(8.0, 0.0);
    frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(on_text)]);
    assert!(editor.hovered_object.is_some(), "the pointer is on the text");
    frame(&ctx, &mut editor, vec![button(on_text, true)]);
    frame(&ctx, &mut editor, vec![button(on_text, false)]);
    assert!(editor.molecule.atoms.is_empty(), "no atom dropped on the text");
    assert!(editor.undo_stack.is_empty());
}

/// Moving an atom by dragging it (the default drag) is one undo step, in the tools that leave
/// the drag alone.
#[test]
fn dragging_an_atom_moves_it_in_one_undo_step() {
    for tool in [Tool::Select, Tool::Text] {
        let ctx = egui::Context::default();
        let (mut editor, a, _, _) = two_carbons(tool.clone());
        frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(mid())]);
        frame(&ctx, &mut editor, vec![button(mid(), true)]);
        for k in 1..=5 {
            frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(mid() + egui::vec2(0.0, 12.0 * k as f32))]);
        }
        frame(&ctx, &mut editor, vec![button(mid() + egui::vec2(0.0, 60.0), false)]);
        assert!(editor.molecule.atom_by_id(a).unwrap().pos[1] > 0.5, "{tool}: the atom moved");
        assert_eq!(editor.undo_stack.len(), 1, "{tool}: one step");
        assert!(editor.gesture().is_none(), "{tool}");
    }
}

/// Switching tools in the middle of a drag gives the drag up: what it moved goes back, and
/// nothing of it is left to steer the next tool.
#[test]
fn switching_tools_mid_drag_gives_the_drag_up() {
    for direct in [false, true] {
        let ctx = egui::Context::default();
        let (mut editor, a, _, _) = two_carbons(Tool::Select);
        frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(mid())]);
        frame(&ctx, &mut editor, vec![button(mid(), true)]);
        for k in 1..=4 {
            frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(mid() + egui::vec2(15.0 * k as f32, 0.0))]);
        }
        assert!(matches!(editor.gesture(), Some(Gesture::MoveAtom { .. })));
        if direct {
            // A host that writes the field: the next frame gives the drag up.
            editor.tool = Tool::Bond;
            frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(mid() + egui::vec2(70.0, 0.0))]);
        } else {
            editor.set_tool(Tool::Bond);
        }
        assert!(editor.gesture().is_none(), "direct={direct}: the drag is given up");
        assert_eq!(editor.molecule.atom_by_id(a).unwrap().pos, [0.0, 0.0], "direct={direct}: the atom is back");
        frame(&ctx, &mut editor, vec![button(mid() + egui::vec2(70.0, 0.0), false)]);
        assert!(editor.undo_stack.is_empty(), "direct={direct}: nothing to undo");
        assert_eq!(editor.molecule.bonds.len(), 1, "direct={direct}: the release draws nothing");
    }
}

/// Escape during a drag gives it up the same way.
#[test]
fn escape_mid_drag_puts_the_atom_back() {
    let ctx = egui::Context::default();
    let (mut editor, a, _, _) = two_carbons(Tool::Select);
    frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(mid())]);
    frame(&ctx, &mut editor, vec![button(mid(), true)]);
    for k in 1..=4 {
        frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(mid() + egui::vec2(15.0 * k as f32, 0.0))]);
    }
    key(&ctx, &mut editor, "Escape");
    assert!(editor.gesture().is_none());
    assert_eq!(editor.molecule.atom_by_id(a).unwrap().pos, [0.0, 0.0]);
    assert!(editor.undo_stack.is_empty());
}

/// Undo and redo called during a drag (a host's button) give it up first: the step they put away
/// has the drawing from before the drag, and with no step to go to the drag is all that goes.
#[test]
fn undo_and_redo_mid_drag_give_the_drag_up() {
    let ctx = egui::Context::default();
    let (mut editor, a, _, _) = two_carbons(Tool::Select);
    let drag = |editor: &mut ChemStructEditor| {
        point(&ctx, editor, mid());
        frame(&ctx, editor, vec![button(mid(), true)]);
        for k in 1..=4 {
            frame(&ctx, editor, vec![egui::Event::PointerMoved(mid() + egui::vec2(15.0 * k as f32, 0.0))]);
        }
        assert!(matches!(editor.gesture(), Some(Gesture::MoveAtom { .. })));
    };
    let release = |editor: &mut ChemStructEditor| {
        assert!(editor.gesture().is_none());
        frame(&ctx, editor, vec![button(mid() + egui::vec2(60.0, 0.0), false)]);
        frame(&ctx, editor, vec![]);
    };
    let carbon = editor.molecule.clone();
    editor.push_undo();
    editor.molecule.atom_by_id_mut(a).unwrap().element = "N".into();
    let nitrogen = editor.molecule.clone();

    // A redo with nothing to redo.
    drag(&mut editor);
    assert!(editor.redo(), "the drawing changed back");
    release(&mut editor);
    assert!(editor.molecule == nitrogen);
    assert_eq!((editor.undo_stack.len(), editor.redo_stack.len()), (1, 0));

    drag(&mut editor);
    assert!(editor.undo());
    release(&mut editor);
    assert!(editor.molecule == carbon);
    assert!(editor.undo_stack.is_empty());
    assert!(editor.redo_stack.back() == Some(&nitrogen), "not half dragged");

    // An undo with nothing to undo.
    drag(&mut editor);
    assert!(editor.undo(), "the drawing changed back");
    release(&mut editor);
    assert!(editor.molecule == carbon);
    assert_eq!((editor.undo_stack.len(), editor.redo_stack.len()), (0, 1), "the redo is still there");
    assert!(!editor.undo());

    drag(&mut editor);
    assert!(editor.redo());
    release(&mut editor);
    assert!(editor.molecule == nitrogen);
    assert!(editor.undo_stack.back() == Some(&carbon), "not half dragged");
}

/// Tab keeps egui's keyboard focus on the canvas, so the canvas still takes keys and clicks.
#[test]
fn tab_does_not_lock_the_canvas() {
    let ctx = egui::Context::default();
    let mut editor = ChemStructEditor::default();
    let frame = |editor: &mut ChemStructEditor, events: Vec<egui::Event>| {
        let raw = egui::RawInput { screen_rect: Some(CANVAS), events, focused: true, ..Default::default() };
        let _ = run_ui(&ctx, raw, |ui| {
            let _ = ui.button("a host button");
            editor.ui(ui);
        });
    };
    let press = |key| {
        vec![
            egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() },
            egui::Event::Key { key, physical_key: None, pressed: false, repeat: false, modifiers: Default::default() },
        ]
    };
    frame(&mut editor, Vec::new());
    frame(&mut editor, press(egui::Key::Tab));
    frame(&mut editor, press(egui::Key::Tab));
    frame(&mut editor, press(egui::Key::C));
    assert_eq!(editor.molecule.atoms.len(), 1, "a key after Tab still draws");

    let at = CANVAS.center() + egui::vec2(0.0, 120.0);
    frame(&mut editor, vec![egui::Event::PointerMoved(at)]);
    frame(&mut editor, vec![button(at, true)]);
    frame(&mut editor, vec![button(at, false)]);
    assert_eq!(editor.molecule.atoms.len(), 2, "a click after Tab still draws");
}

/// A host's text field keeps the keys, but a click on the canvas still draws, and takes the
/// keyboard from the field for the keys after it.
#[test]
fn a_host_text_field_keeps_the_keys_but_not_the_pointer() {
    let ctx = egui::Context::default();
    let mut editor = ChemStructEditor::default();
    let text = std::cell::RefCell::new(String::new());
    let field = egui::Id::unique("host_field");
    let frame = |editor: &mut ChemStructEditor, events: Vec<egui::Event>, focus: bool| {
        let raw = egui::RawInput { screen_rect: Some(CANVAS), events, focused: true, ..Default::default() };
        let _ = run_ui(&ctx, raw, |ui| {
            let response = ui.add(egui::TextEdit::singleline(&mut *text.borrow_mut()).id(field));
            if focus {
                response.request_focus();
            }
            editor.ui(ui);
        });
    };
    frame(&mut editor, Vec::new(), true);
    let typed = vec![
        egui::Event::Key {
            key: egui::Key::C,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Default::default(),
        },
        egui::Event::Text("c".to_string()),
    ];
    frame(&mut editor, typed, false);
    assert!(editor.molecule.atoms.is_empty(), "typing in the field draws nothing");
    assert_eq!(*text.borrow(), "c");

    let at = CANVAS.center() + egui::vec2(0.0, 120.0);
    frame(&mut editor, vec![egui::Event::PointerMoved(at)], false);
    frame(&mut editor, vec![button(at, true)], false);
    frame(&mut editor, vec![button(at, false)], false);
    assert_eq!(editor.molecule.atoms.len(), 1, "the click draws");
    assert!(!ctx.text_edit_focused(), "the click took the keyboard from the field");
}

/// A ring with an N in it, drawn as a user would (click, `6`, `n` on the first atom), with the
/// pointer resting on the N. `n` leaves the N wearing a group H, on the outside of the ring.
fn ring_with_nh() -> (egui::Context, ChemStructEditor, u32) {
    let ctx = egui::Context::default();
    let mut editor = ChemStructEditor { tool: Tool::Bond, ..Default::default() };
    point(&ctx, &mut editor, mid());
    frame(&ctx, &mut editor, vec![button(mid(), true)]);
    frame(&ctx, &mut editor, vec![button(mid(), false)]);
    let n = editor.molecule.atoms[0].id;
    key(&ctx, &mut editor, "6");
    // Off and on again: the ring has taken the keys on to another of its atoms.
    point(&ctx, &mut editor, mid() + egui::vec2(20.0, 0.0));
    point(&ctx, &mut editor, mid());
    key(&ctx, &mut editor, "n");
    assert_eq!(editor.molecule.atom_by_id(n).unwrap().element, "N");
    (ctx, editor, n)
}

/// The direction of the bond from `from` to its neighbour that is not in `ring`, in degrees.
fn substituent_angle(editor: &ChemStructEditor, from: u32, ring: &[u32]) -> f32 {
    let at = editor.molecule.atom_by_id(from).unwrap().pos;
    let out = editor.molecule.neighbor_atom_ids(from).into_iter().find(|id| !ring.contains(id)).expect("a substituent");
    let to = editor.molecule.atom_by_id(out).unwrap().pos;
    (to[1] - at[1]).atan2(to[0] - at[0]).to_degrees()
}

/// What grows out of a ring N–H takes the H's place, straight out of the ring, by a key or by a
/// click.
#[test]
fn a_bond_out_of_a_ring_nh_takes_the_place_of_the_h() {
    for how in ["key 1", "click"] {
        let (ctx, mut editor, n) = ring_with_nh();
        let h = editor
            .molecule
            .neighbor_atom_ids(n)
            .into_iter()
            .find(|&id| editor.molecule.atom_by_id(id).unwrap().element == "H")
            .expect("the group H");
        let ring: Vec<u32> = editor.molecule.atoms.iter().map(|a| a.id).filter(|&id| id != h).collect();
        let outward = substituent_angle(&editor, n, &ring);
        if how == "click" {
            // Of the chosen element already, so the click grows a bond.
            editor.current_element = "N".to_string();
            frame(&ctx, &mut editor, vec![button(mid(), true)]);
            frame(&ctx, &mut editor, vec![button(mid(), false)]);
        } else {
            key(&ctx, &mut editor, "1");
        }
        assert!(editor.molecule.atom_by_id(h).is_none(), "{how}: the H gave way");
        let angle = substituent_angle(&editor, n, &ring);
        let off = ((angle - outward + 540.0) % 360.0 - 180.0).abs();
        assert!(off < 1.0, "{how}: the new bond at {angle:.0}°, the H was at {outward:.0}°");
        assert_eq!(editor.molecule.neighbor_atom_ids(n).len(), 3, "{how}: N keeps three bonds");
    }
}

// ── The Bond tool on an atom of another element ──────────────────────────────

fn click(ctx: &egui::Context, editor: &mut ChemStructEditor, at: egui::Pos2) {
    point(ctx, editor, at);
    frame(ctx, editor, vec![button(at, true)]);
    frame(ctx, editor, vec![button(at, false)]);
}

/// The Bond tool with `element` chosen, over the first atom (at the canvas centre) of a ring.
fn ring_and_element(element: &str) -> (egui::Context, ChemStructEditor, u32) {
    let ctx = egui::Context::default();
    let mut editor = ChemStructEditor { tool: Tool::Bond, ..Default::default() };
    let first = editor.molecule.add_atom("C".to_string(), [0.0, 0.0], 0);
    editor.molecule.insert_fragment(&crate::molecule::fragment::Fragment::benzene(), first, 0.0, false);
    editor.current_element = element.to_string();
    (ctx, editor, first)
}

fn element(editor: &ChemStructEditor, id: u32) -> &str {
    &editor.molecule.atom_by_id(id).unwrap().element
}

/// A click makes the atom the chosen element, whatever bond is chosen, and its bonds stay; one
/// undo takes that back. Only the atom clicked changes, though others are selected.
#[test]
fn a_bond_tool_click_makes_an_atom_the_chosen_element() {
    for stereo in [BondStereo::None, BondStereo::WedgeUp, BondStereo::Dative] {
        let (ctx, mut editor, first) = ring_and_element("N");
        editor.current_bond_stereo = stereo.clone();
        editor.current_bond_order = BondOrder::Double;
        editor.selected_atoms.extend(editor.molecule.atoms.iter().map(|a| a.id).take(3).collect::<Vec<_>>());
        let bonds = format!("{:?}", editor.molecule.bonds);
        click(&ctx, &mut editor, mid());
        assert_eq!(element(&editor, first), "N", "{stereo:?}");
        assert_eq!(editor.molecule.atoms.iter().filter(|a| a.element == "C").count(), 5, "{stereo:?}: the one clicked");
        assert_eq!(format!("{:?}", editor.molecule.bonds), bonds, "{stereo:?}");
        assert_eq!(editor.hotspot_atom, Some(first), "{stereo:?}");
        assert_eq!(editor.undo_stack.len(), 1, "{stereo:?}");
        assert!(editor.undo());
        assert_eq!(element(&editor, first), "C", "{stereo:?}");
    }
}

/// An atom of the chosen element is grown from; so of two quick clicks on another one the first
/// replaces and the second grows, a step each.
#[test]
fn a_bond_tool_click_on_the_same_element_grows_a_bond() {
    let (ctx, mut editor, first) = ring_and_element("N");
    double_click(&ctx, &mut editor, mid());
    assert_eq!(element(&editor, first), "N");
    assert_eq!(editor.molecule.atoms.len(), 7);
    assert_eq!(editor.molecule.atoms.iter().filter(|a| a.element == "N").count(), 2, "an N on the N");
    assert_eq!(editor.undo_stack.len(), 2);
}

/// The default element is no exception: carbon over a nitrogen makes it carbon.
#[test]
fn a_bond_tool_click_with_carbon_chosen_makes_a_nitrogen_carbon() {
    let (ctx, mut editor, first) = ring_and_element("C");
    let nitrogen = editor.molecule.atom_by_id_mut(first).unwrap();
    (nitrogen.element, nitrogen.charge) = ("N".to_string(), 1);
    click(&ctx, &mut editor, mid());
    let atom = editor.molecule.atom_by_id(first).unwrap();
    assert_eq!((atom.element.as_str(), atom.charge), ("C", 0), "the charge goes, as with an element key");
    assert_eq!(editor.molecule.atoms.len(), 6);
}

/// An OH is an O, with O chosen; to another element, a hydrogen in its label goes along where
/// there is room, and goes where there is none.
#[test]
fn a_bond_tool_click_treats_the_hydrogens_as_part_of_the_label() {
    for (chosen, atoms, hydrogens) in [("O", 3, 0), ("N", 3, 1), ("Br", 2, 0)] {
        let ctx = egui::Context::default();
        let (mut editor, a, b, _) = two_carbons(Tool::Bond);
        point(&ctx, &mut editor, mid());
        key(&ctx, &mut editor, "o");
        assert_eq!(editor.molecule.atoms.len(), 3, "C, O and its H");
        editor.current_element = chosen.to_string();
        click(&ctx, &mut editor, mid());
        assert_eq!(element(&editor, a), chosen);
        assert_eq!(editor.molecule.atoms.len(), atoms, "{chosen}");
        assert_eq!(editor.molecule.atoms.iter().filter(|a| a.element == "H").count(), hydrogens, "{chosen}");
        let grown = editor.molecule.neighbor_atom_ids(a).into_iter().any(|n| n != b && element(&editor, n) == "O");
        assert_eq!(grown, chosen == "O", "{chosen}: only an O grows a bond");
    }
}

/// A label is no element, so any element is written over it.
#[test]
fn a_bond_tool_click_writes_over_a_label() {
    for label in ["NO_2", "Ph", "OMe"] {
        let ctx = egui::Context::default();
        let (mut editor, a, _, _) = two_carbons(Tool::Bond);
        editor.molecule.atom_by_id_mut(a).unwrap().element = label.to_string();
        click(&ctx, &mut editor, mid());
        assert_eq!((element(&editor, a), editor.molecule.atoms.len()), ("C", 2), "{label}");
    }
}

/// A drag from an atom hangs the chosen element on it, whatever the atom is.
#[test]
fn a_bond_tool_drag_from_another_element_still_draws_a_bond() {
    let (ctx, mut editor, first) = ring_and_element("O");
    let out = egui::Vec2::angled(editor.best_new_bond_angle(first));
    stroke(&ctx, &mut editor, mid(), mid() + out * 80.0, 5);
    assert_eq!(element(&editor, first), "C");
    let hung = editor.molecule.neighbor_atom_ids(first).into_iter().filter(|&id| element(&editor, id) == "O");
    assert_eq!(hung.count(), 1);
}

// ── The second attachment position: keys typed one after the other ───────────

/// The drawing after `keys`, one frame each, with the pointer at rest on the first atom of a
/// benzene, and that atom. `Tool` is of no matter.
fn typed_on_ring(keys: &[&str]) -> (egui::Context, ChemStructEditor, u32) {
    let (ctx, mut editor, first) = ring_and_element("C");
    point(&ctx, &mut editor, mid());
    for k in keys {
        key(&ctx, &mut editor, k);
    }
    (ctx, editor, first)
}

fn typed_smiles(editor: &ChemStructEditor) -> String {
    crate::molecule::smiles::to_smiles(&editor.molecule)
}

/// The atoms bonded to `id` that are not on the benzene, by element.
fn hung_on(editor: &ChemStructEditor, id: u32) -> Vec<(u32, String)> {
    let ring: Vec<u32> = editor.molecule.atoms.iter().take(6).map(|a| a.id).collect();
    let near = editor.molecule.neighbor_atom_ids(id).into_iter().filter(|n| !ring.contains(n));
    near.map(|n| (n, element(editor, n).to_string())).collect()
}

/// `1` `q` with the pointer still is a methoxy group on the ring: the `q` is on the new atom.
#[test]
fn keys_build_on_what_the_last_one_drew() {
    let (_, editor, first) = typed_on_ring(&["1", "q"]);
    assert_eq!(element(&editor, first), "C");
    let [(oxygen, o)] = &hung_on(&editor, first)[..] else { panic!("one substituent") };
    assert_eq!(o, "O");
    let methyl: Vec<_> = hung_on(&editor, *oxygen);
    assert_eq!(methyl.iter().map(|m| m.1.as_str()).collect::<Vec<_>>(), ["C"]);
    assert_eq!(editor.molecule.atoms.len(), 8);
    assert_eq!(editor.hovered_atom, Some(*oxygen), "the one marked is the one the next key acts on");
    assert_eq!(editor.undo_stack.len(), 2);
}

/// Chains go on from their ends, and `1` `1` is a longer chain, not two branches.
#[test]
fn chain_keys_go_on_from_the_end() {
    for (keys, n) in [(&["Z", "z"][..], 6), (&["1", "1"], 2), (&["e", "e"], 2), (&["1", "Z"], 5)] {
        let (_, editor, first) = typed_on_ring(keys);
        let mut from = first;
        let mut seen = 0;
        while let [(next, _)] = hung_on(&editor, from).into_iter().filter(|(n, _)| *n > from).collect::<Vec<_>>()[..] {
            from = next;
            seen += 1;
        }
        assert_eq!((seen, editor.molecule.atoms.len()), (n, 6 + n), "{keys:?}");
        assert_eq!(editor.hovered_atom, Some(from), "{keys:?}");
    }
}

/// A label is written on the new atom, and the `x` after it expands that.
#[test]
fn the_label_box_and_x_follow() {
    let (ctx, mut editor, first) = typed_on_ring(&["1", "`"]);
    let [(new, _)] = hung_on(&editor, first)[..] else { panic!("one substituent") };
    assert_eq!(editor.label_edit.as_ref().map(|(id, _)| *id), Some(new));
    frame(&ctx, &mut editor, vec![egui::Event::Text("Et".into())]);
    key(&ctx, &mut editor, "Enter");
    frame(&ctx, &mut editor, Vec::new());
    assert_eq!((element(&editor, new), element(&editor, first)), ("Et", "C"));
    key(&ctx, &mut editor, "x");
    assert_eq!((element(&editor, new), editor.molecule.atoms.len()), ("C", 8));
}

/// What has no second position leaves the target where it was: `2` twice on a sulfur is a sulfone.
#[test]
fn a_terminal_group_leaves_the_target() {
    let ctx = egui::Context::default();
    let mut editor = ChemStructEditor::default();
    let s = editor.molecule.add_atom("S".to_string(), [0.0, 0.0], 0);
    let c = editor.molecule.add_atom("C".to_string(), [-1.5, 0.0], 0);
    editor.molecule.add_bond(c, s, BondOrder::Single);
    point(&ctx, &mut editor, mid());
    key(&ctx, &mut editor, "2");
    key(&ctx, &mut editor, "2");
    let oxygens = editor.molecule.neighbor_atom_ids(s).into_iter().filter(|&n| element(&editor, n) == "O");
    assert_eq!(oxygens.count(), 2);
    assert_eq!(editor.hovered_atom, Some(s));
}

/// A tremble of the hand is no move; a real one gives the pointer its say again, and so do the
/// keys and clicks that aim.
#[test]
fn the_pointer_takes_the_target_back_when_it_moves() {
    let (ctx, mut editor, first) = typed_on_ring(&["1"]);
    let [(new, _)] = hung_on(&editor, first)[..] else { panic!("one substituent") };
    for by in [egui::vec2(3.0, 0.0), egui::vec2(-2.0, 5.0), egui::vec2(0.0, -5.9)] {
        frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(mid() + by)]);
        assert_eq!(editor.hovered_atom, Some(new), "{by}");
    }
    frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(mid() + egui::vec2(7.0, 0.0))]);
    assert_eq!(editor.hovered_atom, Some(first));
    frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(mid())]);
    assert_eq!(editor.hovered_atom, Some(first), "and it does not go back");

    for aim in ["Space", "Tab", "Escape", "ArrowLeft"] {
        let (ctx, mut editor, first) = typed_on_ring(&["1", aim, "o"]);
        frame(&ctx, &mut editor, Vec::new());
        assert_eq!(element(&editor, first), "O", "{aim}: the atom under the pointer");
    }
    let (ctx, mut editor, first) = typed_on_ring(&["1"]);
    frame(&ctx, &mut editor, vec![button(mid(), true)]);
    assert_eq!(editor.hovered_atom, Some(first), "a press");
}

/// Keys that come in one frame act as those in many, also with the pointer moving on after them.
#[test]
fn keys_of_one_frame_build_on_as_well() {
    let (ctx, mut editor, _) = ring_and_element("C");
    point(&ctx, &mut editor, mid());
    let away = mid() + egui::vec2(0.0, 200.0);
    let mut events = Vec::new();
    for k in ["1", "q"] {
        events.extend(chord(k).0);
    }
    events.push(egui::Event::PointerMoved(away));
    frame(&ctx, &mut editor, events);
    let (_, slowly, _) = typed_on_ring(&["1", "q"]);
    assert_eq!(typed_smiles(&editor), typed_smiles(&slowly));
    assert_eq!(editor.hovered_atom, None);

    let (ctx, mut editor, _) = typed_on_ring(&["1"]);
    let mut events = chord("q").0;
    events.push(egui::Event::PointerMoved(away));
    frame(&ctx, &mut editor, events);
    assert_eq!(typed_smiles(&editor), typed_smiles(&slowly), "the move came after the q");
}

/// Undo takes back one key, and the next acts where that one did.
#[test]
fn undo_aims_where_the_key_undone_was_aimed() {
    let (ctx, mut editor, first) = typed_on_ring(&["1", "q", "Ctrl+Z"]);
    let [(new, _)] = hung_on(&editor, first)[..] else { panic!("one substituent") };
    key(&ctx, &mut editor, "o");
    assert_eq!((element(&editor, new), element(&editor, first)), ("O", "C"));

    let (ctx, mut editor, first) = typed_on_ring(&["1", "Ctrl+Z"]);
    assert_eq!(editor.molecule.atoms.len(), 6);
    key(&ctx, &mut editor, "o");
    assert_eq!(element(&editor, first), "O");
}

/// A ring key pressed again goes on as it does from the keyboard alone.
#[test]
fn a_ring_key_repeats_with_the_pointer_still() {
    for k in ["a", "6", "5"] {
        let mut drawn = Vec::new();
        for pointer in [true, false] {
            let ctx = egui::Context::default();
            let mut editor = ChemStructEditor::default();
            let first = editor.molecule.add_atom("C".to_string(), [0.0, 0.0], 0);
            if pointer {
                point(&ctx, &mut editor, mid());
            } else {
                editor.hotspot_atom = Some(first);
                frame(&ctx, &mut editor, Vec::new());
            }
            for _ in 0..4 {
                key(&ctx, &mut editor, k);
            }
            drawn.push(editor.molecule.clone());
        }
        assert_eq!(drawn[0], drawn[1], "{k}");
        assert!(drawn[0].atoms.len() > 12, "{k}: {} atoms", drawn[0].atoms.len());
    }
}

/// The atom marked after a ring key is the one the next key acts on, whichever that is: the ring key
/// again, another ring key, or an atom key. On every atom of several structures, each ring key after
/// each.
#[test]
fn a_ring_key_marks_the_atom_the_next_key_acts_on() {
    const RINGS: [&str; 7] = ["a", "v", "4", "5", "6", "7", "8"];
    let mut wrong = Vec::new();
    let mut moved_on = 0;
    for base in [&[][..], &["a"], &["7", "5"]] {
        let drawn = {
            let (ctx, mut editor) = (egui::Context::default(), ChemStructEditor::default());
            editor.hotspot_atom = Some(editor.molecule.add_atom("C".to_string(), [0.0, 0.0], 0));
            frame(&ctx, &mut editor, Vec::new());
            base.iter().for_each(|k| key(&ctx, &mut editor, k));
            editor.molecule
        };
        // Two of a benzene's atoms are all there are.
        for on in drawn.atoms.iter().take(if base == ["a"] { 2 } else { usize::MAX }) {
            for first in RINGS {
                for second in RINGS {
                    let ctx = egui::Context::default();
                    let mut editor = ChemStructEditor { molecule: drawn.clone(), ..Default::default() };
                    let at = editor.mol_to_screen(on.pos, mid());
                    point(&ctx, &mut editor, at);
                    assert_eq!(editor.hovered_atom, Some(on.id));
                    for (n, k) in [first, first, second].into_iter().enumerate() {
                        let what = format!("{base:?}, atom {}, {first} {first} {second}: press {}", on.id, n + 1);
                        let marked = editor.hovered_atom.expect("an atom is marked");
                        let before = editor.molecule.clone();
                        key(&ctx, &mut editor, k);
                        // The same key on the marked atom alone, as pointed at or as gone on to.
                        let here = [interact::Aim::User, interact::Aim::Repeat].map(|aim| {
                            let mut alone = ChemStructEditor { molecule: before.clone(), ..Default::default() };
                            let target = alone.keyboard_target();
                            interact::press_on_atom(&mut alone, marked, k, target, aim);
                            alone.molecule
                        });
                        if !here.contains(&editor.molecule) {
                            wrong.push(what.clone());
                            break;
                        }
                        let mark = editor.hovered_atom.expect("an atom is marked");
                        moved_on += usize::from(mark != marked);
                        if editor.ring_repeat.is_some() {
                            assert_eq!(editor.hotspot_atom, Some(mark), "{what}: the arrows go from there too");
                        }
                        // Any other key: a carbon hangs on it, a charge is on it.
                        let mut alone = ChemStructEditor { molecule: editor.molecule.clone(), ..Default::default() };
                        let target = alone.keyboard_target();
                        interact::press_on_atom(&mut alone, mark, "+", target, interact::Aim::User);
                        key(&ctx, &mut editor, "+");
                        assert_eq!(editor.molecule, alone.molecule, "{what}, +");
                        key(&ctx, &mut editor, "Ctrl+Z");
                    }
                }
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "{} are drawn away from the marked atom, as {:?}",
        wrong.len(),
        &wrong[..3.min(wrong.len())]
    );
    assert!(moved_on > 300, "{moved_on}");
}

/// With several atoms selected a key acts on all of them again, as it did.
#[test]
fn keys_on_a_selection_stay_on_it() {
    let (ctx, mut editor, first) = ring_and_element("C");
    let ring: Vec<u32> = editor.molecule.atoms.iter().map(|a| a.id).collect();
    editor.selected_atoms.extend([ring[0], ring[2]]);
    point(&ctx, &mut editor, mid());
    key(&ctx, &mut editor, "1");
    assert_eq!(editor.molecule.atoms.len(), 8);
    assert_eq!(editor.hovered_atom, Some(first));
}

/// A fragment of the user's own goes on from the atom it says; with none, or one it has not, the
/// keys stay where they were.
#[test]
fn a_users_fragment_says_where_the_keys_go_on() {
    for (index, on) in [(None, None), (Some(1), Some(1)), (Some(2), Some(2)), (Some(9), None)] {
        let (ctx, mut editor, first) = ring_and_element("C");
        let mut own = editor.config.fragments.iter().find(|f| f.name == "Pr").unwrap().clone();
        own.next_attach_idx = index;
        *editor.config.fragments.iter_mut().find(|f| f.name == "Et").unwrap() =
            crate::config::FragmentDef { name: "Et".to_string(), ..own };
        point(&ctx, &mut editor, mid());
        key(&ctx, &mut editor, "e");
        let drawn: Vec<u32> =
            std::iter::once(first).chain(editor.molecule.atoms.iter().skip(6).map(|a| a.id)).collect();
        assert_eq!(editor.hovered_atom, Some(drawn[on.unwrap_or(0)]), "{index:?}");
        if let Some(on) = on {
            assert_eq!(editor.hotspot_atom, Some(drawn[on]), "{index:?}");
        }
    }
}

// ── The 3D rotation tool ─────────────────────────────────────────────────────

/// A bent three-carbon chain (the first carbon at the canvas centre) and a lone carbon far off.
fn bent_chain() -> (ChemStructEditor, [u32; 3], u32) {
    let mut editor = ChemStructEditor { tool: Tool::Rotate3D, ..Default::default() };
    let a = editor.molecule.add_atom("C".to_string(), [0.0, 0.0], 0);
    let b = editor.molecule.add_atom("C".to_string(), [1.3, 0.75], 0);
    let c = editor.molecule.add_atom("C".to_string(), [2.6, 0.0], 0);
    editor.molecule.add_bond(a, b, BondOrder::Single);
    editor.molecule.add_bond(b, c, BondOrder::Single);
    let lone = editor.molecule.add_atom("C".to_string(), [-8.0, -6.0], 0);
    (editor, [a, b, c], lone)
}

/// Press at the canvas centre and drag by `by` in five moves, without releasing.
fn drag_from_mid(ctx: &egui::Context, editor: &mut ChemStructEditor, by: egui::Vec2) {
    frame(ctx, editor, vec![egui::Event::PointerMoved(mid())]);
    frame(ctx, editor, vec![button(mid(), true)]);
    for k in 1..=5 {
        frame(ctx, editor, vec![egui::Event::PointerMoved(mid() + by * (k as f32 / 5.0))]);
    }
}

fn length_3d(editor: &ChemStructEditor, a: u32, b: u32) -> f32 {
    let p = editor.molecule.points_3d(&[a, b]);
    let (p, q) = (p[0].1, p[1].1);
    ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2) + (p[2] - q[2]).powi(2)).sqrt()
}

/// A drag from an atom turns its structure in space about its centroid, live, as one undo step;
/// bond lengths in space are kept and a structure not dragged stays flat.
#[test]
fn the_3d_tool_turns_the_structure_dragged_in_one_undo_step() {
    let ctx = egui::Context::default();
    let (mut editor, [a, b, c], lone) = bent_chain();
    let before = editor.molecule.clone();
    let lengths = [length_3d(&editor, a, b), length_3d(&editor, b, c)];
    drag_from_mid(&ctx, &mut editor, egui::vec2(120.0, 0.0));
    assert!(matches!(editor.gesture(), Some(Gesture::Rotate3D(_))));
    // Live: the drawing follows the drag before the release.
    assert_ne!(editor.molecule, before);
    frame(&ctx, &mut editor, vec![button(mid() + egui::vec2(120.0, 0.0), false)]);
    assert!(editor.gesture().is_none());
    assert_eq!(editor.undo_stack.len(), 1, "one undo step");
    for id in [a, b, c] {
        assert!(editor.molecule.atom_by_id(id).unwrap().z.is_some(), "each atom has its depth");
    }
    assert_eq!(editor.molecule.atom_by_id(lone).unwrap(), before.atom_by_id(lone).unwrap());
    let now = [length_3d(&editor, a, b), length_3d(&editor, b, c)];
    for (l0, l1) in lengths.iter().zip(now) {
        assert!((l0 - l1).abs() < 1e-4, "{l0} → {l1}");
    }
    // A horizontal drag turns about the vertical axis: y stays, x shrinks towards the centre.
    let width = |m: &crate::molecule::Molecule| m.atom_by_id(c).unwrap().pos[0] - m.atom_by_id(a).unwrap().pos[0];
    assert!(width(&editor.molecule) < width(&before) - 0.1);
    for id in [a, b, c] {
        assert!((editor.molecule.atom_by_id(id).unwrap().pos[1] - before.atom_by_id(id).unwrap().pos[1]).abs() < 1e-4);
    }
    assert!(editor.undo());
    assert_eq!(editor.molecule, before);
}

/// Escape during a 3D turn puts the structure back and leaves no undo step.
#[test]
fn escape_mid_3d_turn_puts_it_back() {
    let ctx = egui::Context::default();
    let (mut editor, _, _) = bent_chain();
    let before = editor.molecule.clone();
    drag_from_mid(&ctx, &mut editor, egui::vec2(40.0, 70.0));
    assert_ne!(editor.molecule, before);
    key(&ctx, &mut editor, "Escape");
    assert!(editor.gesture().is_none());
    assert_eq!(editor.molecule, before);
    assert!(editor.undo_stack.is_empty());
}

/// With a selection, the selection turns, whatever the drag starts on.
#[test]
fn the_3d_tool_turns_the_selection() {
    let ctx = egui::Context::default();
    let (mut editor, [a, b, c], lone) = bent_chain();
    editor.selected_atoms = [b, c].into_iter().collect();
    let before = editor.molecule.clone();
    drag_from_mid(&ctx, &mut editor, egui::vec2(0.0, 90.0));
    frame(&ctx, &mut editor, vec![button(mid() + egui::vec2(0.0, 90.0), false)]);
    assert_eq!(editor.molecule.atom_by_id(a).unwrap(), before.atom_by_id(a).unwrap());
    assert_eq!(editor.molecule.atom_by_id(lone).unwrap(), before.atom_by_id(lone).unwrap());
    let (b0, b1) = (before.atom_by_id(b).unwrap(), editor.molecule.atom_by_id(b).unwrap());
    assert!((b0.pos[0] - b1.pos[0]).abs() < 1e-4, "a vertical drag turns about the horizontal axis");
    assert_ne!(b0.pos, b1.pos);
    assert!(b1.z.is_some());
    assert_eq!(editor.undo_stack.len(), 1);
}

// ── Escape ───────────────────────────────────────────────────────────────────

/// Every tool, the curly arrow's included.
const EVERY_TOOL: [Tool; 7] = [
    Tool::Select,
    Tool::Bond,
    Tool::Eraser,
    Tool::Arrow(ArrowKind::Reaction),
    Tool::Text,
    Tool::CurlyArrow(crate::molecule::CurlyKind::Pair),
    Tool::Rotate3D,
];

/// [`two_carbons`] with an arrow below them, and everything selected: both atoms, the bond on
/// its own and the arrow.
fn all_selected(tool: Tool) -> ChemStructEditor {
    let (mut editor, a, b, bond) = two_carbons(tool);
    let arrow = editor.molecule.add_arrow([0.0, 4.0], [2.0, 4.0], ArrowKind::Reaction);
    editor.selected_atoms.extend([a, b]);
    editor.selected_bonds.insert(bond);
    editor.selected_objects.insert(arrow);
    editor
}

fn nothing_selected(editor: &ChemStructEditor) -> bool {
    editor.selected_atoms.is_empty() && editor.selected_bonds.is_empty() && editor.selected_objects.is_empty()
}

fn all_still_selected(editor: &ChemStructEditor) -> bool {
    editor.selected_atoms.len() == 2 && editor.selected_bonds.len() == 1 && editor.selected_objects.len() == 1
}

/// Escape clears the selection in every tool, wherever the pointer is, without changing the
/// drawing or leaving an undo step.
#[test]
fn escape_clears_the_selection_in_every_tool() {
    let empty = mid() + egui::vec2(-200.0, -150.0);
    for tool in EVERY_TOOL {
        for (case, pointer) in [("on an atom", Some(mid())), ("on empty canvas", Some(empty)), ("no pointer", None)] {
            let ctx = egui::Context::default();
            let mut editor = all_selected(tool.clone());
            if let Some(at) = pointer {
                point(&ctx, &mut editor, at);
            }
            let before = editor.molecule.clone();
            key(&ctx, &mut editor, "Escape");
            assert!(nothing_selected(&editor), "{tool}, {case}: Escape clears the selection");
            assert_eq!(editor.molecule, before, "{tool}, {case}");
            assert!(editor.undo_stack.is_empty(), "{tool}, {case}");
        }

        // A press on the canvas gives it egui's keyboard focus, which keeps Escape for it.
        let ctx = egui::Context::default();
        let mut editor = ChemStructEditor { tool: tool.clone(), ..Default::default() };
        point(&ctx, &mut editor, empty);
        frame(&ctx, &mut editor, vec![button(empty, true)]);
        frame(&ctx, &mut editor, vec![button(empty, false)]);
        // What the click did with the tool (an atom, an arrow, a text box) is not the point.
        editor.text_edit = None;
        editor.hotspot_atom = None;
        frame(&ctx, &mut editor, Vec::new());
        let selected = all_selected(tool.clone());
        editor.molecule = selected.molecule;
        editor.selected_atoms = selected.selected_atoms;
        editor.selected_bonds = selected.selected_bonds;
        editor.selected_objects = selected.selected_objects;
        key(&ctx, &mut editor, "Escape");
        assert!(nothing_selected(&editor), "{tool}, focused canvas: Escape clears the selection");
    }
}

/// Escape first gives up a drag in progress (putting back what it moved) and keeps the
/// selection; the next Escape clears the selection.
#[test]
fn escape_gives_up_a_drag_before_it_clears_the_selection() {
    for tool in EVERY_TOOL {
        for (case, from) in [("from empty canvas", mid() + egui::vec2(-200.0, -150.0)), ("from an atom", mid())] {
            let ctx = egui::Context::default();
            let mut editor = all_selected(tool.clone());
            let before = editor.molecule.clone();
            point(&ctx, &mut editor, from);
            frame(&ctx, &mut editor, vec![button(from, true)]);
            for k in 1..=5 {
                frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(from + egui::vec2(20.0, 15.0) * k as f32)]);
            }
            assert!(editor.gesture().is_some(), "{tool}, {case}: a drag is in progress");
            key(&ctx, &mut editor, "Escape");
            assert!(editor.gesture().is_none(), "{tool}, {case}: the first Escape gives the drag up");
            assert_eq!(editor.molecule, before, "{tool}, {case}: and puts back what it moved");
            assert!(all_still_selected(&editor), "{tool}, {case}: the selection stays");
            frame(&ctx, &mut editor, vec![button(from + egui::vec2(100.0, 75.0), false)]);
            assert!(all_still_selected(&editor), "{tool}, {case}: the release after it does nothing");
            assert_eq!(editor.molecule, before, "{tool}, {case}");
            key(&ctx, &mut editor, "Escape");
            assert!(nothing_selected(&editor), "{tool}, {case}: the second Escape clears the selection");
            assert!(editor.undo_stack.is_empty(), "{tool}, {case}");
        }
    }
}

/// Escape in the label box, a text box or the angle box closes the box and keeps the selection.
#[test]
fn escape_closes_a_box_before_it_clears_the_selection() {
    for tool in EVERY_TOOL {
        for which in ["label", "text", "angle"] {
            let ctx = egui::Context::default();
            let mut editor = all_selected(tool.clone());
            point(&ctx, &mut editor, mid());
            match which {
                "label" => key(&ctx, &mut editor, "`"),
                "text" => {
                    editor.text_edit = Some(crate::widget::TextEditState::new([0.0, -4.0]));
                    frame(&ctx, &mut editor, Vec::new());
                }
                _ => key(&ctx, &mut editor, "Ctrl+R"),
            }
            frame(&ctx, &mut editor, Vec::new());
            let open =
                |e: &ChemStructEditor| e.label_edit.is_some() || e.text_edit.is_some() || e.rotate_edit.is_some();
            assert!(open(&editor), "{tool}, {which}: the box is open");
            key(&ctx, &mut editor, "Escape");
            assert!(!open(&editor), "{tool}, {which}: Escape closes the box");
            assert!(all_still_selected(&editor), "{tool}, {which}: and keeps the selection");
            key(&ctx, &mut editor, "Escape");
            assert!(nothing_selected(&editor), "{tool}, {which}: the next Escape clears it");
        }
    }
}

// ── Right-button drag: pan ───────────────────────────────────────────────────

fn right_button(pos: egui::Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton { pos, button: egui::PointerButton::Secondary, pressed, modifiers: Default::default() }
}

/// One frame of the editor with a context menu on the canvas, as a host attaches its bond menu
/// (`EditorResponse::response.context_menu`). Returns whether the menu is open.
fn host_frame(ctx: &egui::Context, editor: &mut ChemStructEditor, events: Vec<egui::Event>) -> bool {
    let raw = egui::RawInput { screen_rect: Some(CANVAS), events, focused: true, ..Default::default() };
    let mut open = false;
    let _ = run_ui(ctx, raw, |ui| {
        let response = editor.show(ui).response;
        let _ = response.context_menu(|ui| {
            ui.label("bond menu");
        });
        open = response.context_menu_opened();
    });
    open
}

/// A right-button drag past egui's drag threshold pans the view in every tool, from wherever it
/// starts; it is not a click (no context menu) and changes nothing else.
#[test]
fn a_right_drag_pans_in_every_tool_and_opens_no_menu() {
    for tool in EVERY_TOOL {
        let ctx = egui::Context::default();
        let (mut editor, a, _, bond) = two_carbons(tool.clone());
        editor.selected_atoms.insert(a);
        let before = editor.molecule.clone();
        let from = bond_mid(&editor);
        let mut menu = host_frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(from)]);
        menu |= host_frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(from)]);
        assert_eq!(editor.hovered_bond, Some(bond), "{tool}");
        menu |= host_frame(&ctx, &mut editor, vec![right_button(from, true)]);
        // Within the click distance: not a drag yet.
        menu |= host_frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(from + egui::vec2(3.0, 0.0))]);
        assert_eq!(editor.pan, egui::Vec2::ZERO, "{tool}: a shake within the click distance does not pan");
        let mut at = from + egui::vec2(3.0, 0.0);
        for _ in 0..5 {
            at += egui::vec2(20.0, 10.0);
            menu |= host_frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(at)]);
        }
        menu |= host_frame(&ctx, &mut editor, vec![right_button(at, false)]);
        menu |= host_frame(&ctx, &mut editor, Vec::new());

        // The view follows the pointer from where the drag was recognised.
        assert_eq!(editor.pan, egui::vec2(100.0, 50.0), "{tool}: the view pans with the drag");
        assert!(!menu, "{tool}: a right drag opens no context menu");
        assert_eq!(editor.context_bond(), None, "{tool}: and keeps no bond for one");
        assert_eq!(editor.selected_atoms, [a].into_iter().collect(), "{tool}: the selection stays");
        assert!(editor.selected_bonds.is_empty() && editor.selected_objects.is_empty(), "{tool}");
        assert_eq!(editor.molecule, before, "{tool}: nothing drawn or moved");
        assert!(editor.undo_stack.is_empty(), "{tool}");
        assert!(editor.gesture().is_none(), "{tool}");
        assert!(editor.text_edit.is_none(), "{tool}");
    }
}

/// A right click that shakes a little (within egui's click distance) is still a click: the host's
/// context menu opens for the bond under it, and the view stays.
#[test]
fn a_shaky_right_click_still_opens_the_context_menu() {
    for tool in EVERY_TOOL {
        let ctx = egui::Context::default();
        let (mut editor, _, _, bond) = two_carbons(tool.clone());
        let at = bond_mid(&editor);
        host_frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(at)]);
        host_frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(at)]);
        host_frame(&ctx, &mut editor, vec![right_button(at, true)]);
        host_frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(at + egui::vec2(2.0, 2.0))]);
        let menu = host_frame(&ctx, &mut editor, vec![right_button(at + egui::vec2(2.0, 2.0), false)]);
        assert!(menu, "{tool}: the context menu opens");
        assert_eq!(editor.context_bond(), Some(bond), "{tool}: for the bond under the click");
        assert_eq!(editor.pan, egui::Vec2::ZERO, "{tool}: the view stays");
    }
}

// ── Double-click on empty canvas: fit ────────────────────────────────────────

/// A double-click at `at`, the pointer brought there first.
fn double_click(ctx: &egui::Context, editor: &mut ChemStructEditor, at: egui::Pos2) {
    point(ctx, editor, at);
    for _ in 0..2 {
        frame(ctx, editor, vec![button(at, true)]);
        frame(ctx, editor, vec![button(at, false)]);
    }
}

/// The view (zoom, pan) that `Ctrl+0` gives `editor` on the test canvas; the view is left as
/// it was.
fn fitted_view(ctx: &egui::Context, editor: &mut ChemStructEditor) -> (f32, egui::Vec2) {
    let kept = (editor.zoom, editor.pan);
    key(ctx, editor, "Ctrl+0");
    let fitted = (editor.zoom, editor.pan);
    (editor.zoom, editor.pan) = kept;
    fitted
}

/// [`two_carbons`] scrolled and zoomed so the drawing is small and off to a side: what a fit
/// changes.
fn off_view(tool: Tool) -> ChemStructEditor {
    let (mut editor, ..) = two_carbons(tool);
    editor.zoom = 0.4;
    editor.pan = egui::vec2(-250.0, 180.0);
    editor
}

/// A double-click on empty canvas fits the whole drawing to the view, as Ctrl+0 does, in every
/// tool whose click there draws nothing. It changes nothing in the drawing.
#[test]
fn a_double_click_on_empty_canvas_fits_the_drawing() {
    for tool in [Tool::Select, Tool::Eraser, Tool::CurlyArrow(crate::molecule::CurlyKind::Pair), Tool::Rotate3D] {
        let ctx = egui::Context::default();
        let mut editor = off_view(tool.clone());
        frame(&ctx, &mut editor, Vec::new());
        let fitted = fitted_view(&ctx, &mut editor);
        let before = (editor.zoom, editor.pan);
        assert_ne!(before, fitted, "{tool}: the drawing starts off the fitted view");
        let molecule = editor.molecule.clone();

        double_click(&ctx, &mut editor, CANVAS.min + egui::vec2(40.0, 40.0));
        frame(&ctx, &mut editor, Vec::new());
        assert_eq!((editor.zoom, editor.pan), fitted, "{tool}: the double-click fits the drawing");
        assert_eq!(editor.molecule, molecule, "{tool}: and changes nothing in it");
        assert!(editor.undo_stack.is_empty(), "{tool}");
    }
}

/// Where a double-click means something else (an atom, a text, the selected arrow's end, a tool
/// that draws on empty canvas), the view stays.
#[test]
fn a_double_click_elsewhere_or_in_a_drawing_tool_keeps_the_view() {
    let corner = CANVAS.min + egui::vec2(40.0, 40.0);
    let check = |tool: Tool, setup: &dyn Fn(&mut ChemStructEditor) -> egui::Pos2, what: &str| {
        let ctx = egui::Context::default();
        let mut editor = off_view(tool.clone());
        let at = setup(&mut editor);
        frame(&ctx, &mut editor, Vec::new());
        let before = (editor.zoom, editor.pan);
        double_click(&ctx, &mut editor, at);
        frame(&ctx, &mut editor, Vec::new());
        assert_eq!((editor.zoom, editor.pan), before, "{tool}, {what}: the view stays");
        editor
    };

    let on_atom = |e: &mut ChemStructEditor| e.mol_to_screen([0.0, 0.0], mid());
    let editor = check(Tool::Select, &on_atom, "on an atom");
    assert_eq!(editor.selected_atoms.len(), 2, "the molecule is selected");

    let on_text = |e: &mut ChemStructEditor| {
        e.molecule.add_text([0.0, 3.0], "rt".to_string());
        e.mol_to_screen([0.0, 3.0], mid()) + egui::vec2(3.0, 0.0)
    };
    let editor = check(Tool::Select, &on_text, "on a text");
    assert!(editor.text_edit.is_some(), "the text is edited");

    let on_arrow_end = |e: &mut ChemStructEditor| {
        let id = e.molecule.add_arrow([0.0, 3.0], [3.0, 3.0], ArrowKind::Reaction);
        e.selected_objects.insert(id);
        e.mol_to_screen([3.0, 3.0], mid()) + egui::vec2(4.0, 0.0)
    };
    check(Tool::Select, &on_arrow_end, "on the selected arrow's end");

    let empty = |_: &mut ChemStructEditor| corner;
    let editor = check(Tool::Bond, &empty, "on empty canvas");
    assert_eq!((editor.molecule.atoms.len(), editor.molecule.bonds.len()), (4, 2), "an atom and a bond from it");
    let editor = check(Tool::Arrow(ArrowKind::Reaction), &empty, "on empty canvas");
    assert_eq!(editor.molecule.objects.len(), 2, "two arrows");
    let editor = check(Tool::Text, &empty, "on empty canvas");
    assert!(editor.text_edit.is_some(), "a text box is open");
}

// ── Shift+drag: move the selection ───────────────────────────────────────────

/// Drag from `from` by `by` in five moves with `modifiers` held, then release. Returns the
/// gesture in progress before the release.
fn drag_with(
    ctx: &egui::Context,
    editor: &mut ChemStructEditor,
    from: egui::Pos2,
    by: egui::Vec2,
    modifiers: egui::Modifiers,
) -> Option<Gesture> {
    let press =
        |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers };
    run_frame_with_modifiers(ctx, CANVAS, editor, vec![egui::Event::PointerMoved(from)], modifiers);
    run_frame_with_modifiers(ctx, CANVAS, editor, vec![egui::Event::PointerMoved(from)], modifiers);
    run_frame_with_modifiers(ctx, CANVAS, editor, vec![press(from, true)], modifiers);
    for k in 1..=5 {
        let p = from + by * (k as f32 / 5.0);
        run_frame_with_modifiers(ctx, CANVAS, editor, vec![egui::Event::PointerMoved(p)], modifiers);
    }
    let gesture = editor.gesture().cloned();
    run_frame_with_modifiers(ctx, CANVAS, editor, vec![press(from + by, false)], modifiers);
    gesture
}

/// [`two_carbons`] with both carbons and an arrow selected, and an unselected carbon below.
/// Returns the editor and the unselected carbon.
fn selection_and_a_bystander(tool: Tool) -> (ChemStructEditor, u32) {
    let (mut editor, a, b, _) = two_carbons(tool);
    let arrow = editor.molecule.add_arrow([0.0, -3.0], [2.0, -3.0], ArrowKind::Reaction);
    let bystander = editor.molecule.add_atom("C".to_string(), [0.0, 4.0], 0);
    editor.selected_atoms.extend([a, b]);
    editor.selected_objects.insert(arrow);
    (editor, bystander)
}

/// How far each atom and page object moved from `before`, by id.
fn moves(before: &crate::molecule::Molecule, after: &crate::molecule::Molecule) -> Vec<(u32, [f32; 2])> {
    let mut out: Vec<(u32, [f32; 2])> = before
        .atoms
        .iter()
        .map(|a| {
            let now = after.atom_by_id(a.id).unwrap().pos;
            (a.id, [now[0] - a.pos[0], now[1] - a.pos[1]])
        })
        .collect();
    for o in &before.objects {
        let (p, q) = (o.key_points()[0], after.object_by_id(o.id()).unwrap().key_points()[0]);
        out.push((o.id(), [q[0] - p[0], q[1] - p[1]]));
    }
    out
}

/// Shift+drag moves the whole selection by the drag as one undo step, from wherever it starts, in
/// every tool but Arrow and Curly arrow. What is not selected stays.
#[test]
fn shift_drag_moves_the_selection_from_anywhere_in_every_tool() {
    for tool in [Tool::Select, Tool::Bond, Tool::Eraser, Tool::Text, Tool::Rotate3D] {
        for start in ["empty canvas", "an unselected atom", "a bond"] {
            let ctx = egui::Context::default();
            let (mut editor, bystander) = selection_and_a_bystander(tool.clone());
            let from = match start {
                "empty canvas" => mid() + egui::vec2(-200.0, 100.0),
                "an unselected atom" => editor.mol_to_screen([0.0, 4.0], mid()),
                _ => bond_mid(&editor),
            };
            let before = editor.molecule.clone();
            let gesture = drag_with(&ctx, &mut editor, from, egui::vec2(100.0, 50.0), egui::Modifiers::SHIFT);
            let what = format!("{tool}, from {start}");
            assert_eq!(gesture, Some(Gesture::MoveSelection), "{what}");
            for (id, d) in moves(&before, &editor.molecule) {
                if id == bystander {
                    assert_eq!(d, [0.0, 0.0], "{what}: the unselected atom stays");
                } else {
                    assert!(d[0] > 1.5 && (d[1] - d[0] / 2.0).abs() < 0.2, "{what}: {id} moved by {d:?}");
                }
            }
            let ds: Vec<[f32; 2]> =
                moves(&before, &editor.molecule).into_iter().filter(|(id, _)| *id != bystander).map(|m| m.1).collect();
            let same = |p: [f32; 2], q: [f32; 2]| (p[0] - q[0]).abs() < 1e-4 && (p[1] - q[1]).abs() < 1e-4;
            assert!(ds.windows(2).all(|w| same(w[0], w[1])), "{what}: all by the same amount: {ds:?}");
            assert_eq!(editor.molecule.atoms.len(), before.atoms.len(), "{what}: nothing drawn");
            assert_eq!(editor.molecule.bonds.len(), before.bonds.len(), "{what}");
            assert_eq!((editor.selected_atoms.len(), editor.selected_objects.len()), (2, 1), "{what}: same selection");
            assert_eq!(editor.undo_stack.len(), 1, "{what}: one undo step");
            assert!(editor.undo());
            assert_eq!(editor.molecule, before, "{what}: undo puts it back");
        }
    }
}

/// A page object alone selected is moved by a Shift+drag as well.
#[test]
fn shift_drag_moves_a_selected_object_alone() {
    let ctx = egui::Context::default();
    let (mut editor, ..) = two_carbons(Tool::Select);
    let arrow = editor.molecule.add_arrow([0.0, -3.0], [2.0, -3.0], ArrowKind::Reaction);
    editor.selected_objects.insert(arrow);
    let before = editor.molecule.clone();
    drag_with(&ctx, &mut editor, mid() + egui::vec2(-200.0, 100.0), egui::vec2(0.0, 60.0), egui::Modifiers::SHIFT);
    let moved: Vec<_> = moves(&before, &editor.molecule).into_iter().filter(|(_, d)| *d != [0.0, 0.0]).collect();
    assert_eq!(moved.len(), 1, "{moved:?}");
    assert_eq!(moved[0].0, arrow);
}

/// Where Shift has its own meaning in a drag it keeps it (Arrow, Curly arrow, rotation handle,
/// selected arrow end); Ctrl and Alt win over Shift; with nothing selected Shift+drag is a drag.
#[test]
fn shift_drag_keeps_its_own_meaning_where_it_has_one() {
    let empty = mid() + egui::vec2(-200.0, 100.0);
    let by = egui::vec2(100.0, 50.0);
    let shift = egui::Modifiers::SHIFT;

    for tool in [Tool::Arrow(ArrowKind::Reaction), Tool::CurlyArrow(crate::molecule::CurlyKind::Pair)] {
        let ctx = egui::Context::default();
        let (mut editor, _) = selection_and_a_bystander(tool.clone());
        let objects = editor.molecule.objects.len();
        let gesture = drag_with(&ctx, &mut editor, empty, by, shift);
        assert!(matches!(gesture, Some(Gesture::Object(_))), "{tool}: draws ({gesture:?})");
        assert_eq!(editor.molecule.objects.len(), objects + 1, "{tool}: one more arrow");
    }

    // The rotation handle (two atoms selected): a free turn.
    let ctx = egui::Context::default();
    let (mut editor, _) = selection_and_a_bystander(Tool::Select);
    frame(&ctx, &mut editor, Vec::new());
    let handle = crate::widget::interact::rotation_handle(&editor, mid()).expect("a handle");
    let gesture = drag_with(&ctx, &mut editor, handle, egui::vec2(60.0, 40.0), shift);
    assert!(matches!(gesture, Some(Gesture::Rotate(_))), "the handle turns ({gesture:?})");

    // The end of the lone selected arrow: Shift frees its direction.
    let ctx = egui::Context::default();
    let (mut editor, ..) = two_carbons(Tool::Select);
    let arrow = editor.molecule.add_arrow([0.0, -3.0], [2.0, -3.0], ArrowKind::Reaction);
    editor.selected_objects.insert(arrow);
    let head = editor.mol_to_screen([2.0, -3.0], mid());
    let gesture = drag_with(&ctx, &mut editor, head, egui::vec2(13.0, 31.0), shift);
    assert!(
        matches!(gesture, Some(Gesture::Object(crate::widget::interact::ObjectDrag::ArrowEnd { .. }))),
        "{gesture:?}"
    );

    // A handle of the lone selected curly arrow: Shift puts its head between two atoms.
    let ctx = egui::Context::default();
    let (mut editor, a, b, _) = two_carbons(Tool::Select);
    let c = editor.molecule.add_atom("C".to_string(), [0.0, 3.0], 0);
    let curly = crate::molecule::CurlyArrow::new(
        crate::molecule::CurlyEnd::Bond { bond: editor.molecule.bond_between(a, b).unwrap().id, onto: b },
        crate::molecule::CurlyEnd::Atom(c),
        crate::molecule::CurlyKind::Pair,
    );
    let id = editor.molecule.add_curly_arrow(curly);
    editor.selected_objects.insert(id);
    let (_, handles) = crate::widget::interact::curly_handles(&editor).expect("handles");
    let head = editor.mol_to_screen(handles.head, mid());
    let gesture = drag_with(&ctx, &mut editor, head, egui::vec2(30.0, 30.0), shift);
    assert!(
        matches!(
            gesture,
            Some(Gesture::Object(
                crate::widget::interact::ObjectDrag::CurlyRepoint { .. }
                    | crate::widget::interact::ObjectDrag::CurlyPoint { .. }
            ))
        ),
        "{gesture:?}"
    );

    // Ctrl and Alt win over Shift.
    for (modifiers, what) in [(egui::Modifiers::COMMAND | shift, "Ctrl"), (egui::Modifiers::ALT | shift, "Alt")] {
        let ctx = egui::Context::default();
        let (mut editor, _) = selection_and_a_bystander(Tool::Select);
        let gesture = drag_with(&ctx, &mut editor, empty, by, modifiers);
        let won = match what {
            "Ctrl" => matches!(gesture, Some(Gesture::Band { .. })),
            _ => matches!(gesture, Some(Gesture::Rotate(_))),
        };
        assert!(won, "{what}+Shift: {gesture:?}");
    }

    // Nothing selected: a lasso from empty canvas, a move from an atom.
    let ctx = egui::Context::default();
    let (mut editor, a, ..) = two_carbons(Tool::Select);
    let gesture = drag_with(&ctx, &mut editor, empty, by, shift);
    assert!(matches!(gesture, Some(Gesture::Lasso { .. })), "{gesture:?}");
    let gesture = drag_with(&ctx, &mut editor, mid(), by, shift);
    assert_eq!(gesture, Some(Gesture::MoveAtom { atom: a }));
}

// --- Bond keys that also name an element ---

/// Over a bond every bond key acts on the bond, those that also name an element (`w` NH₂, `h` H,
/// `b` Br, `B` BH₂, `d` D, `9` N₃) included: no atom is put on top of it. One undo step each.
#[test]
fn over_a_bond_an_element_key_with_a_bond_shortcut_acts_on_the_bond() {
    for tool in ALL_TOOLS {
        for (k, stereo) in [
            ("w", BondStereo::WedgeUp),
            ("h", BondStereo::WedgeDown),
            ("b", BondStereo::Bold),
            ("B", BondStereo::Bold),
            ("d", BondStereo::Dashed),
        ] {
            let ctx = egui::Context::default();
            let (mut editor, _, _, bond) = two_carbons(tool.clone());
            let on_bond = bond_mid(&editor);
            point(&ctx, &mut editor, on_bond);
            key(&ctx, &mut editor, k);
            assert_eq!(editor.molecule.atoms.len(), 2, "{tool}: `{k}` places no atom");
            assert_eq!(editor.molecule.bond_by_id(bond).unwrap().stereo, stereo, "{tool}: `{k}`");
            assert_eq!(editor.undo_stack.len(), 1, "{tool}: `{k}`");
            key(&ctx, &mut editor, k);
            assert_eq!(editor.molecule.bond_by_id(bond).unwrap().stereo, BondStereo::None, "{tool}: `{k}` again");
        }
        let ctx = egui::Context::default();
        let (mut editor, ..) = two_carbons(tool.clone());
        let on_bond = bond_mid(&editor);
        point(&ctx, &mut editor, on_bond);
        key(&ctx, &mut editor, "9");
        assert_eq!((editor.molecule.atoms.len(), editor.molecule.bonds.len()), (9, 9), "{tool}: a nine-membered ring");
    }
}

/// A key with no bond shortcut still places its atom over a bond, and the bond keys that name an
/// element still act as such on an atom and on empty canvas.
#[test]
fn element_keys_elsewhere_are_as_before() {
    let ctx = egui::Context::default();
    let (mut editor, a, _, bond) = two_carbons(Tool::Select);
    let on_bond = bond_mid(&editor);
    point(&ctx, &mut editor, on_bond);
    key(&ctx, &mut editor, "O");
    assert_eq!(editor.molecule.atoms.len(), 3, "`O` over a bond");

    let (mut editor, ..) = two_carbons(Tool::Select);
    point(&ctx, &mut editor, mid() + egui::vec2(0.0, 120.0));
    key(&ctx, &mut editor, "w");
    assert_eq!(editor.molecule.atoms.last().unwrap().element, "N", "`w` on empty canvas");
    point(&ctx, &mut editor, mid());
    key(&ctx, &mut editor, "b");
    assert_eq!(editor.molecule.atom_by_id(a).unwrap().element, "Br", "`b` on an atom");
    assert_eq!(editor.molecule.bond_by_id(bond).unwrap().stereo, BondStereo::None);
}

/// A wedge made by key starts at the atom nearer the pointer, as one made by a click does. The
/// keyboard's bond target, with no pointer to go by, keeps the bond's own direction.
#[test]
fn a_wedge_by_key_is_narrow_at_the_atom_nearer_the_pointer() {
    for (k, x, from_begin) in [("w", 0.45, true), ("w", 1.05, false), ("W", 0.45, true), ("W", 1.05, false)] {
        let ctx = egui::Context::default();
        let (mut editor, a, b, bond) = two_carbons(Tool::Select);
        let at = editor.mol_to_screen([x, 0.0], mid());
        point(&ctx, &mut editor, at);
        assert_eq!(editor.hovered_bond, Some(bond));
        key(&ctx, &mut editor, k);
        let wedge = editor.molecule.bond_by_id(bond).unwrap();
        assert_eq!((wedge.begin, wedge.end), if from_begin { (a, b) } else { (b, a) }, "`{k}` at {x}");
    }
    let (mut editor, a, _, bond) = two_carbons(Tool::Select);
    editor.hotspot_bond = Some(bond);
    editor.hotspot_atom = Some(a);
    crate::testkit::kbd_frame(&egui::Context::default(), &mut editor, "w");
    let wedge = editor.molecule.bond_by_id(bond).unwrap();
    assert_eq!((wedge.stereo.clone(), wedge.begin), (BondStereo::WedgeUp, a));
}

// --- Keys on several selected atoms ---

/// A benzene ring (atoms 0–5 of the answer) with a carbon on every other corner (6–8), those three
/// selected.
fn three_methyls() -> (ChemStructEditor, Vec<u32>) {
    let mut editor = ChemStructEditor::default();
    let at = |r: f32, k: usize| {
        let turn = std::f32::consts::FRAC_PI_3 * k as f32;
        [r * turn.cos(), r * turn.sin()]
    };
    let mut ids: Vec<u32> = (0..6).map(|k| editor.molecule.add_atom("C".to_string(), at(1.5, k), 0)).collect();
    for k in 0..6 {
        let order = if k % 2 == 0 { BondOrder::Double } else { BondOrder::Single };
        editor.molecule.add_bond(ids[k], ids[(k + 1) % 6], order);
    }
    for k in [0, 2, 4] {
        let methyl = editor.molecule.add_atom("C".to_string(), at(3.0, k), 0);
        editor.molecule.add_bond(ids[k], methyl, BondOrder::Single);
        ids.push(methyl);
    }
    editor.selected_atoms = ids[6..].iter().copied().collect();
    (editor, ids)
}

/// Bring the pointer onto atom `id`.
fn point_at_atom(ctx: &egui::Context, editor: &mut ChemStructEditor, id: u32) {
    let at = editor.mol_to_screen(editor.molecule.atom_by_id(id).unwrap().pos, mid());
    point(ctx, editor, at);
    assert_eq!(editor.hovered_atom, Some(id));
}

fn elements(editor: &ChemStructEditor, ids: &[u32]) -> Vec<String> {
    ids.iter().map(|id| editor.molecule.atom_by_id(*id).unwrap().element.clone()).collect()
}

/// Open the label box, type `text` and press Enter.
fn relabel(ctx: &egui::Context, editor: &mut ChemStructEditor, text: &str) {
    key(ctx, editor, "`");
    frame(ctx, editor, Vec::new());
    frame(ctx, editor, vec![egui::Event::Text(text.to_string())]);
    key(ctx, editor, "Enter");
}

/// An element, group, charge or substituent key on one of several selected atoms goes to all of
/// them as one undo step, and they stay selected for the next key.
#[test]
fn a_key_on_one_of_the_selected_atoms_acts_on_all_of_them() {
    let ctx = egui::Context::default();
    let (mut editor, ids) = three_methyls();
    let (ring, methyls) = ids.split_at(6);
    let selected = editor.selected_atoms.clone();
    point_at_atom(&ctx, &mut editor, methyls[1]);
    key(&ctx, &mut editor, "n");
    assert_eq!(elements(&editor, methyls), ["N"; 3]);
    assert_eq!(elements(&editor, ring), ["C"; 6]);
    assert_eq!(editor.molecule.atoms.len(), 9 + 3, "the group's hydrogen on each");
    key(&ctx, &mut editor, "+");
    assert!(methyls.iter().all(|id| editor.molecule.atom_by_id(*id).unwrap().charge == 1));
    assert_eq!(editor.selected_atoms, selected);
    assert_eq!(editor.undo_stack.len(), 2, "one step a key");
    assert!(editor.undo() && editor.undo());
    assert_eq!(elements(&editor, methyls), ["C"; 3]);
    assert_eq!(editor.molecule.atoms.len(), 9);

    // Undo clears the selection, as ever.
    editor.selected_atoms = selected;
    key(&ctx, &mut editor, "1");
    assert_eq!(editor.molecule.atoms.len(), 12, "a carbon on each");
}

/// The same from the hotspot with no pointer, which stays among the selected atoms.
#[test]
fn a_key_on_a_selected_hotspot_acts_on_all_and_leaves_it_there() {
    let ctx = egui::Context::default();
    let (mut editor, ids) = three_methyls();
    editor.hotspot_atom = Some(ids[7]);
    crate::testkit::kbd_frame(&ctx, &mut editor, "O");
    assert_eq!(elements(&editor, &ids[6..]), ["O"; 3]);
    crate::testkit::kbd_frame(&ctx, &mut editor, "e");
    assert_eq!(editor.molecule.atoms.len(), 12, "Et is the atom and one carbon more");
    assert_eq!(editor.hotspot_atom, Some(ids[7]));
}

/// On an atom that is not selected, and with one atom or none selected, a key acts on its one atom.
#[test]
fn a_key_elsewhere_than_the_selection_acts_on_one_atom() {
    let ctx = egui::Context::default();
    let (mut editor, ids) = three_methyls();
    editor.selected_atoms.remove(&ids[8]);
    point_at_atom(&ctx, &mut editor, ids[8]);
    key(&ctx, &mut editor, "O");
    assert_eq!(elements(&editor, &ids[6..]), ["C", "C", "O"]);
    editor.selected_atoms = [ids[7]].into();
    point_at_atom(&ctx, &mut editor, ids[7]);
    key(&ctx, &mut editor, "S");
    assert_eq!(elements(&editor, &ids[6..]), ["C", "Si", "O"]);
}

/// Over empty canvas a selection changes nothing for a letter key: an element key places an atom,
/// another does nothing.
#[test]
fn a_letter_over_empty_canvas_leaves_the_selection_alone() {
    let ctx = egui::Context::default();
    let (mut editor, ids) = three_methyls();
    point(&ctx, &mut editor, mid());
    assert_eq!(editor.hovered_atom, None);
    key(&ctx, &mut editor, "e");
    assert_eq!((editor.molecule.atoms.len(), editor.undo_stack.len()), (9, 0));
    key(&ctx, &mut editor, "O");
    assert_eq!(editor.molecule.atoms.len(), 10);
    assert_eq!(elements(&editor, &ids[6..]), ["C"; 3]);
}

/// A molecule selected whole (a paste, a double-click, Ctrl+A) is not a set of atoms to write
/// over: a key on one of its atoms, and the label box, are for that atom.
#[test]
fn a_key_on_a_molecule_selected_whole_acts_on_one_atom() {
    let ctx = egui::Context::default();
    let (mut editor, ids) = three_methyls();
    let apart = editor.molecule.add_atom("C".to_string(), [0.0, 5.0], 0);
    editor.selected_atoms = ids.iter().copied().chain([apart]).collect();
    point_at_atom(&ctx, &mut editor, ids[6]);
    key(&ctx, &mut editor, "O");
    relabel(&ctx, &mut editor, "OMe");
    assert_eq!(elements(&editor, &ids[6..]), ["OMe", "C", "C"]);
    assert_eq!(elements(&editor, &ids[..6]), ["C"; 6]);
    assert_eq!(elements(&editor, &[apart]), ["C"]);
}

/// Rings go on every selected atom where they stand apart. Where they would run into each other
/// or the drawing, the key draws the one ring it draws with nothing selected.
#[test]
fn ring_keys_act_on_all_only_where_the_rings_stand_apart() {
    let ctx = egui::Context::default();
    let (mut editor, ids) = three_methyls();
    point_at_atom(&ctx, &mut editor, ids[6]);
    key(&ctx, &mut editor, "a");
    assert_eq!(editor.molecule.atoms.len(), 9 + 3 * 5, "three phenyls");
    assert_eq!(editor.undo_stack.len(), 1);

    for k in ["a", "6", "7"] {
        let press = |selected: &[usize]| {
            let ctx = egui::Context::default();
            let (mut editor, ids) = three_methyls();
            // A second methyl beside the first, bent towards it.
            let p = editor.molecule.atom_by_id(ids[6]).unwrap().pos;
            let near = editor.molecule.add_atom("C".to_string(), [p[0] - 0.2, p[1] + 1.3], 0);
            editor.molecule.add_bond(ids[1], near, BondOrder::Single);
            let of = |i: &usize| if *i == 9 { near } else { ids[*i] };
            editor.selected_atoms = selected.iter().map(of).collect();
            point_at_atom(&ctx, &mut editor, ids[6]);
            key(&ctx, &mut editor, k);
            assert_eq!(editor.undo_stack.len(), 1, "`{k}`");
            editor.molecule
        };
        let (alone, both) = (press(&[]), press(&[6, 9]));
        assert!(both == alone, "`{k}`: the rings would overlap");
    }
    // Two corners of the ring itself, bonded to each other.
    let press = |selected: bool| {
        let ctx = egui::Context::default();
        let (mut editor, ids) = three_methyls();
        editor.selected_atoms = if selected { [ids[0], ids[1]].into() } else { Default::default() };
        point_at_atom(&ctx, &mut editor, ids[1]);
        key(&ctx, &mut editor, "a");
        editor.molecule
    };
    assert!(press(true) == press(false));
}

/// The label box writes over every selected atom in one undo step, says beforehand how many that
/// is, and `x` then expands them all.
#[test]
fn a_label_typed_on_a_selected_atom_goes_to_all_of_them() {
    let ctx = egui::Context::default();
    let (mut editor, ids) = three_methyls();
    point_at_atom(&ctx, &mut editor, ids[8]);
    key(&ctx, &mut editor, "o");
    key(&ctx, &mut editor, "`");
    let raw = |events| egui::RawInput { screen_rect: Some(CANVAS), events, ..Default::default() };
    run_ui(&ctx, raw(vec![]), |ui| {
        editor.ui(ui);
    });
    let shown = run_ui(&ctx, raw(vec![egui::Event::Text("OC12H25".into())]), |ui| {
        editor.ui(ui);
    });
    let texts: Vec<String> = shown
        .shapes
        .iter()
        .filter_map(|s| if let egui::Shape::Text(t) = &s.shape { Some(t.galley.text().to_string()) } else { None })
        .collect();
    assert!(texts.iter().any(|t| t == "Applies to 3 atoms"), "{texts:?}");
    key(&ctx, &mut editor, "Enter");
    assert_eq!(elements(&editor, &ids[6..]), ["OC_{12}H_{25}"; 3]);
    assert_eq!(editor.selected_atoms.len(), 3);
    assert_eq!(editor.molecule.atoms.len(), 9, "the hydrogens of OH are part of what was typed over");
    assert_eq!(editor.undo_stack.len(), 2);

    key(&ctx, &mut editor, "x");
    assert_eq!(editor.molecule.atoms.len(), 9 + 36, "`x` expands all three");
    assert_eq!(editor.undo_stack.len(), 3);
    assert!(editor.undo() && editor.undo());
    assert_eq!(elements(&editor, &ids[6..]), ["O"; 3], "one undo takes the labels back");
}

/// With atoms selected and none aimed at, the label box opens on the one nearest the pointer, for
/// all of them; with one atom selected it stays shut.
#[test]
fn the_label_box_opens_for_a_selection_with_no_atom_aimed_at() {
    let ctx = egui::Context::default();
    let (mut editor, ids) = three_methyls();
    let beside = editor.mol_to_screen([4.5, 0.0], mid());
    point(&ctx, &mut editor, beside);
    assert_eq!((editor.hovered_atom, editor.hotspot_atom), (None, None));
    key(&ctx, &mut editor, "`");
    assert_eq!(editor.label_edit.as_ref().map(|(id, _)| *id), Some(ids[6]));
    editor.label_edit = None;
    relabel(&ctx, &mut editor, "OMe");
    assert_eq!(elements(&editor, &ids[6..]), ["OMe"; 3]);

    editor.selected_atoms = [ids[6]].into();
    key(&ctx, &mut editor, "`");
    assert!(editor.label_edit.is_none());
}

/// Escape writes nothing, and a click away from a box nothing was typed into does not spread the
/// one atom's label over the others.
#[test]
fn a_label_box_left_untouched_changes_nothing() {
    let ctx = egui::Context::default();
    let (mut editor, ids) = three_methyls();
    editor.molecule.atom_by_id_mut(ids[6]).unwrap().element = "Cl".to_string();
    point_at_atom(&ctx, &mut editor, ids[6]);
    key(&ctx, &mut editor, "`");
    frame(&ctx, &mut editor, Vec::new());
    let away = mid() + egui::vec2(0.0, 150.0);
    frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(away), button(away, true)]);
    frame(&ctx, &mut editor, vec![button(away, false)]);
    frame(&ctx, &mut editor, Vec::new());
    assert!(editor.label_edit.is_none());
    assert_eq!(elements(&editor, &ids[6..]), ["Cl", "C", "C"]);
    assert_eq!(editor.undo_stack.len(), 0);

    point_at_atom(&ctx, &mut editor, ids[6]);
    key(&ctx, &mut editor, "`");
    frame(&ctx, &mut editor, vec![egui::Event::Text("Br".into())]);
    key(&ctx, &mut editor, "Escape");
    assert_eq!(elements(&editor, &ids[6..]), ["Cl", "C", "C"]);
}

// --- The eraser's stroke ---

/// Press at `from`, move to `to` in `moves` frames and let go.
fn stroke(ctx: &egui::Context, editor: &mut ChemStructEditor, from: egui::Pos2, to: egui::Pos2, moves: u32) {
    point(ctx, editor, from);
    frame(ctx, editor, vec![button(from, true)]);
    for k in 1..=moves {
        frame(ctx, editor, vec![egui::Event::PointerMoved(from.lerp(to, k as f32 / moves as f32))]);
    }
    frame(ctx, editor, vec![button(to, false)]);
}

/// An eraser and a chain of six carbons, zigzag from the left of the canvas centre.
fn chain_to_rub() -> ChemStructEditor {
    let mut editor = ChemStructEditor { tool: Tool::Eraser, ..Default::default() };
    let atoms: Vec<u32> = (0..6)
        .map(|k| editor.molecule.add_atom("C".to_string(), [k as f32 * 1.3 - 3.25, (k % 2) as f32 * 0.75], 0))
        .collect();
    for w in atoms.windows(2) {
        editor.molecule.add_bond(w[0], w[1], BondOrder::Single);
    }
    editor
}

/// A drag of the eraser takes what it passes over, however quick, from an atom or from empty
/// canvas; what is left stays where it was, and one undo brings all of it back.
#[test]
fn an_eraser_drag_erases_what_it_passes_over() {
    for (moves, from_atom) in [(1, true), (12, true), (1, false), (12, false)] {
        let ctx = egui::Context::default();
        let mut editor = chain_to_rub();
        let before = editor.molecule.clone();
        let screen = |e: &ChemStructEditor, k: usize| e.mol_to_screen(before.atoms[k].pos, mid());
        let start = screen(&editor, 0);
        let from = if from_atom { start } else { start - egui::vec2(40.0, 0.0) };
        let to = screen(&editor, 2);
        stroke(&ctx, &mut editor, from, to, moves);
        let left: Vec<_> = editor.molecule.atoms.iter().map(|a| (a.id, a.pos)).collect();
        let expected: Vec<_> = before.atoms[3..].iter().map(|a| (a.id, a.pos)).collect();
        assert_eq!(left, expected, "{moves} moves");
        assert_eq!(editor.undo_stack.len(), 1);
        assert!(editor.undo());
        assert_eq!(editor.molecule, before);
    }
}

/// Rubbing out a bond takes a carbon that hung on it alone, but not a labelled atom.
#[test]
fn rubbing_out_a_bond_takes_the_bare_carbon_at_its_end() {
    for (element, left) in [("C", 0), ("O", 1)] {
        let ctx = egui::Context::default();
        let (mut editor, _, b, _) = two_carbons(Tool::Eraser);
        editor.molecule.atom_by_id_mut(b).unwrap().element = element.to_string();
        let on = bond_mid(&editor);
        stroke(&ctx, &mut editor, on - egui::vec2(0.0, 40.0), on + egui::vec2(0.0, 40.0), 4);
        assert_eq!(editor.molecule.atoms.len(), left, "{element}");
    }
}

/// Escape in mid-stroke brings back what it took, and a stroke over nothing is no undo step.
#[test]
fn an_eraser_drag_can_be_given_up() {
    let ctx = egui::Context::default();
    let mut editor = chain_to_rub();
    let before = editor.molecule.clone();
    let from = editor.mol_to_screen(before.atoms[0].pos, mid());
    let to = editor.mol_to_screen(before.atoms[3].pos, mid());
    point(&ctx, &mut editor, from);
    frame(&ctx, &mut editor, vec![button(from, true)]);
    frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(to)]);
    assert_eq!(editor.molecule.atoms.len(), 2);
    key(&ctx, &mut editor, "Escape");
    frame(&ctx, &mut editor, vec![button(to, false)]);
    assert_eq!(editor.molecule, before);
    let far = mid() + egui::vec2(0.0, 150.0);
    stroke(&ctx, &mut editor, far, far + egui::vec2(60.0, 0.0), 3);
    assert_eq!((editor.molecule == before, editor.undo_stack.len()), (true, 0));
}

// --- A click that closes something ---

/// A frame with a menu (a popup of the host's) shown before the canvas, or after it.
fn frame_with_menu(ctx: &egui::Context, editor: &mut ChemStructEditor, events: Vec<egui::Event>, before: bool) {
    let raw = egui::RawInput { screen_rect: Some(CANVAS), events, ..Default::default() };
    run_ui(ctx, raw, |ui| {
        let menu = |ui: &mut egui::Ui| {
            let id = egui::Id::unique("a menu");
            let anchor = egui::Rect::from_min_size(egui::pos2(5.0, 5.0), egui::vec2(20.0, 20.0));
            egui::Popup::new(id, ui.ctx().clone(), anchor, ui.layer_id())
                .open_memory(None)
                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                .show(|ui| ui.label("item"));
        };
        if before {
            menu(ui);
        }
        editor.show(ui);
        if !before {
            menu(ui);
        }
    });
}

/// The click on the canvas that closes a menu does nothing else there; the next one draws. So
/// too for a drag.
#[test]
fn the_click_that_closes_a_menu_draws_nothing() {
    for before in [true, false] {
        for drag in [false, true] {
            let what = format!("menu before the canvas: {before}, drag: {drag}");
            let ctx = egui::Context::default();
            let (mut editor, a, _, _) = two_carbons(Tool::Bond);
            let drawing = editor.molecule.clone();
            let at = if drag { mid() } else { mid() + egui::vec2(-80.0, 90.0) };
            let end = if drag { at + egui::vec2(0.0, 90.0) } else { at };
            let f = |editor: &mut ChemStructEditor, events| frame_with_menu(&ctx, editor, events, before);
            for _ in 0..2 {
                f(&mut editor, vec![egui::Event::PointerMoved(at)]);
            }
            egui::Popup::open_id(&ctx, egui::Id::unique("a menu"));
            f(&mut editor, vec![]);
            f(&mut editor, vec![]);
            assert!(egui::Popup::is_any_open(&ctx), "{what}");
            let click = |editor: &mut ChemStructEditor| {
                f(editor, vec![button(at, true)]);
                f(editor, vec![egui::Event::PointerMoved(end)]);
                f(editor, vec![button(end, false)]);
                f(editor, vec![]);
            };
            click(&mut editor);
            assert!(editor.molecule == drawing, "{what}: nothing drawn, atom {a} not moved");
            if drag {
                egui::Popup::close_all(&ctx);
                click(&mut editor);
            } else {
                assert!(!egui::Popup::is_any_open(&ctx), "{what}: closed");
                click(&mut editor);
            }
            assert!(editor.molecule != drawing, "{what}: the next one draws");
        }
    }
}

/// The click that closes the box of a text does nothing else, whatever the tool.
#[test]
fn the_click_that_closes_a_text_box_does_nothing_else() {
    for tool in ALL_TOOLS {
        let ctx = egui::Context::default();
        let (mut editor, a, _, _) = two_carbons(tool.clone());
        let id = editor.molecule.add_text([-2.0, -2.0], "hv");
        editor.selected_atoms = [a].into();
        frame(&ctx, &mut editor, vec![]);
        editor.edit_text(id);
        frame(&ctx, &mut editor, vec![]);
        frame(&ctx, &mut editor, vec![]);
        let drawing = editor.molecule.clone();
        let at = mid() + egui::vec2(60.0, 100.0);
        point(&ctx, &mut editor, at);
        assert!(editor.text_edit.is_some(), "{tool}");
        frame(&ctx, &mut editor, vec![button(at, true)]);
        frame(&ctx, &mut editor, vec![button(at, false)]);
        frame(&ctx, &mut editor, vec![]);
        assert!(editor.text_edit.is_none(), "{tool}: closed, and no other opened");
        assert!(editor.molecule == drawing, "{tool}: nothing drawn");
        assert_eq!(editor.selected_atoms, [a].into(), "{tool}: the selection stays");
    }
}

/// The label box is as wide as its text, at any zoom.
#[test]
fn the_label_box_shows_all_that_is_typed() {
    for zoom in [1.0, 2.0] {
        let ctx = egui::Context::default();
        let (mut editor, _, _, _) = two_carbons(Tool::Bond);
        editor.zoom *= zoom;
        point(&ctx, &mut editor, mid());
        key(&ctx, &mut editor, "`");
        frame(&ctx, &mut editor, vec![]);
        frame(&ctx, &mut editor, vec![egui::Event::Text("OC12H25".to_string())]);
        frame(&ctx, &mut editor, vec![]);
        let size = editor.config.style.label_size * editor.zoom;
        let font = egui::FontId::new(size, crate::widget::fonts::drawing_family());
        let text = ctx.fonts_mut(|f| f.layout_no_wrap("OC12H25".into(), font, egui::Color32::BLACK)).size().x;
        let area = ctx.memory(|m| m.area_rect(egui::Id::unique("label_edit_area"))).unwrap();
        assert!(area.width() >= text, "{} for {text}", area.width());
    }
}
