use super::*;
use crate::molecule::smiles::read;
use crate::molecule::{ArrowKind, BondOrder};
use crate::reaction::MolecularFormula;
use crate::testkit::{CANVAS, chord, run_frame, run_frame_with_modifiers};
use crate::widget::Tool;

struct Bench {
    ctx: egui::Context,
    e: ChemStructEditor,
}

impl Bench {
    /// Ethanol called 1, with its label apart from it.
    fn new() -> (Self, Vec<u32>, u32) {
        let mut b = Self { ctx: egui::Context::default(), e: ChemStructEditor::default() };
        let atoms = b.put("CCO", [-6.0, -4.0]);
        b.e.selected_atoms = [atoms[0]].into();
        assert!(b.e.name_structure(None));
        b.frame(vec![]);
        b.key("Enter");
        let id = b.e.molecule.compounds()[0].id;
        let label = b.e.place_label(id, Some([4.0, 3.0])).unwrap();
        b.e.selected_atoms.clear();
        b.e.hotspot_atom = None;
        b.frame(vec![]);
        assert_eq!(b.e.compound_notices, []);
        (b, atoms, label)
    }

    fn put(&mut self, smiles: &str, at: [f32; 2]) -> Vec<u32> {
        let drawn = read::parse_laid_out(smiles).unwrap().mol;
        let new = self.e.molecule.insert(&drawn, at);
        drawn.atoms.iter().map(|a| new.atoms[&a.id]).collect()
    }

    fn frame(&mut self, events: Vec<egui::Event>) {
        run_frame(&self.ctx, CANVAS, &mut self.e, events);
    }

    fn key(&mut self, spec: &str) {
        let (events, modifiers) = chord(spec);
        run_frame_with_modifiers(&self.ctx, CANVAS, &mut self.e, events, modifiers);
        self.frame(vec![]);
    }

    fn type_text(&mut self, text: &str) {
        self.frame(vec![egui::Event::Text(text.into())]);
    }

    fn at(&self, p: [f32; 2]) -> egui::Pos2 {
        self.e.mol_to_screen(p, CANVAS.center())
    }

    fn atom(&self, id: u32) -> egui::Pos2 {
        self.at(self.e.molecule.atom_by_id(id).unwrap().pos)
    }

    fn point(&mut self, at: egui::Pos2) {
        self.frame(vec![egui::Event::PointerMoved(at)]);
        self.frame(vec![egui::Event::PointerMoved(at)]);
    }

    fn button(&mut self, at: egui::Pos2, pressed: bool) {
        let button = egui::PointerButton::Primary;
        self.frame(vec![egui::Event::PointerButton { pos: at, button, pressed, modifiers: Default::default() }]);
    }

    fn drag(&mut self, from: egui::Pos2, to: egui::Pos2) {
        self.point(from);
        self.button(from, true);
        for k in 1..=12 {
            self.frame(vec![egui::Event::PointerMoved(from + (to - from) * (k as f32 / 12.0))]);
        }
        self.button(to, false);
        self.frame(vec![]);
    }

    fn click(&mut self, at: egui::Pos2) {
        self.point(at);
        self.button(at, true);
        self.button(at, false);
        self.frame(vec![]);
    }

    fn formula(&self, label: u32) -> String {
        MolecularFormula::of(&self.e.molecule.substructure(&[label])).plain()
    }
}

#[test]
fn a_name_is_typed_under_the_structure_in_one_step() {
    let mut b = Bench { ctx: egui::Context::default(), e: ChemStructEditor::default() };
    let atoms = b.put("CCO", [0.0, 0.0]);
    // The only structure is the one meant.
    assert!(b.e.name_structure(None));
    b.frame(vec![]);
    assert_eq!(b.e.text_edit.as_ref().unwrap().text, "1");
    // What is typed takes the place of the number.
    b.type_text("2a");
    b.key("Enter");
    assert_eq!(b.e.molecule.compounds()[0].name, "2a");
    let caption = b.e.molecule.object_by_id(b.e.molecule.compounds()[0].caption.unwrap()).unwrap().as_text().unwrap();
    assert!(caption.pos[1] > 1.0 && (caption.pos[0] - 1.3).abs() < 0.1, "{caption:?}");
    assert_eq!(b.e.undo_stack.len(), 1);
    // Asked for again it is changed, as text or by itself.
    assert!(b.e.name_structure(Some(atoms[1])));
    b.frame(vec![]);
    b.type_text("3");
    b.key("Enter");
    assert_eq!(b.e.molecule.compounds()[0].name, "3");
    b.e.undo();
    assert_eq!(b.e.molecule.compounds()[0].name, "2a");
    b.e.undo();
    assert!(b.e.molecule.compounds().is_empty() && b.e.molecule.objects.is_empty());
    b.e.redo();
    b.e.redo();
    assert_eq!(b.e.molecule.compounds()[0].name, "3");

    // Given up, there is none; and none that another has.
    let other = b.put("CN", [0.0, 8.0]);
    assert!(b.e.name_structure(Some(other[0])));
    b.frame(vec![]);
    assert_eq!(b.e.text_edit.as_ref().unwrap().text, "1", "the first free number");
    b.key("Escape");
    assert_eq!(b.e.molecule.compounds().len(), 1);
    for (typed, why) in [("3", CompoundNotice::NameTaken("3".into())), ("a, b", CompoundNotice::BadName("a, b".into()))]
    {
        assert!(b.e.name_structure(Some(other[0])));
        b.frame(vec![]);
        b.type_text(typed);
        b.key("Enter");
        assert_eq!(std::mem::take(&mut b.e.compound_notices), [why]);
        assert_eq!((b.e.molecule.compounds().len(), b.e.molecule.objects.len()), (1, 1));
    }
    // Of two structures it is not told which is meant.
    b.e.selected_atoms = [atoms[0], other[0]].into();
    assert!(!b.e.name_structure(Some(atoms[0])));
    assert_eq!(std::mem::take(&mut b.e.compound_notices), [CompoundNotice::NotOneStructure]);
}

#[test]
fn a_name_changed_in_its_text_is_changed_on_the_labels_too() {
    let (mut b, _, label) = Bench::new();
    let steps = b.e.undo_stack.len();
    let caption = b.e.molecule.compounds()[0].caption.unwrap();
    b.e.edit_text(caption);
    b.frame(vec![]);
    b.key("Ctrl+A");
    b.type_text("12b");
    b.key("Enter");
    assert_eq!(b.e.molecule.atom_by_id(label).unwrap().element, "12b");
    assert_eq!(b.e.undo_stack.len(), steps + 1);
    b.e.undo();
    assert_eq!(b.e.molecule.atom_by_id(label).unwrap().element, "1");
    assert_eq!(b.e.molecule.compounds()[0].name, "1");
}

/// By every tool and key that bonds, merges or writes over: nothing is done, and it is said why.
#[test]
fn nothing_can_be_bonded_to_a_label_or_written_over_it() {
    let (mut b, atoms, label) = Bench::new();
    let whole = [CompoundNotice::LabelIsWhole("1".into())];
    let want = b.e.molecule.clone();
    let steps = b.e.undo_stack.clone();
    let check = |b: &mut Bench, what: &str| {
        assert_eq!(std::mem::take(&mut b.e.compound_notices), whole, "{what}");
        assert_eq!(b.e.molecule, want, "{what}");
        assert_eq!(b.e.undo_stack, steps, "{what}");
        b.e.hotspot_atom = None;
        b.e.hotspot_bond = None;
        b.point(egui::pos2(5.0, 5.0));
    };
    b.e.set_tool(Tool::Bond);
    let (at, oxygen, clear) = (b.atom(label), b.atom(atoms[2]), b.at([8.0, -6.0]));
    b.drag(oxygen, at);
    check(&mut b, "a bond drawn to it");
    b.drag(at, clear);
    check(&mut b, "a bond drawn from it");
    b.click(at);
    check(&mut b, "a click with the Bond tool");
    b.e.set_tool(Tool::Select);
    for key in
        ["a", "o", "n", "c", "1", "2", "3", "4", "5", "6", "7", "8", "9", "0", "p", "z", "l", "+", "-", "Shift+a", "A"]
    {
        b.point(at);
        b.key(key);
        // Some keys do nothing on an atom.
        if b.e.compound_notices.is_empty() {
            assert_eq!(b.e.molecule, want, "{key}");
            continue;
        }
        check(&mut b, key);
    }
    b.point(at);
    b.key("a");
    check(&mut b, "a ring put on it");
    // By a host.
    b.e.push_undo();
    b.e.molecule.add_bond(atoms[0], label, BondOrder::Single);
    b.e.update_layouts();
    check(&mut b, "a bond added by a host");
    // What is pasted on top of it is beside it.
    let copied = b.e.molecule.part(&atoms.iter().copied().collect(), &HashSet::new());
    b.e.last_mouse_mol = b.e.molecule.atom_by_id(label).unwrap().pos;
    b.e.paste_drawing(&copied);
    b.frame(vec![]);
    assert!(b.e.molecule.bonds_for_atom(label).is_empty() && b.e.molecule.compound_of_label(label).is_some());
    b.e.undo();
    // Dragged onto an atom it lies on it.
    b.e.selected_atoms.clear();
    b.drag(at, oxygen);
    assert_eq!((b.e.molecule.atoms.len(), b.e.molecule.bonds.len()), (want.atoms.len(), want.bonds.len()));
    assert!(b.e.molecule.compound_of_label(label).is_some());
    assert_eq!(b.e.compound_notices, []);
}

/// A chain grown from another atom ends on the atom that is where it goes: not on a label.
#[test]
fn a_chain_does_not_grow_into_a_label() {
    let (mut b, atoms, _) = Bench::new();
    let id = b.e.molecule.compounds()[0].id;
    // Where the next atom of a chain from the first carbon goes.
    let mut grown = b.e.molecule.clone();
    std::mem::swap(&mut b.e.molecule, &mut grown);
    b.e.molecule = grown.clone();
    b.point(b.atom(atoms[0]));
    b.key("1");
    let new = b.e.molecule.atoms.iter().find(|a| grown.atom_by_id(a.id).is_none()).expect("`1` grows a chain").pos;
    b.e.undo();
    let label = b.e.place_label(id, Some(new)).unwrap();
    b.e.selected_atoms.clear();
    b.frame(vec![]);
    let want = b.e.molecule.clone();
    b.point(b.atom(atoms[0]));
    b.key("1");
    assert!(b.e.molecule.bonds_for_atom(label).is_empty());
    assert_eq!(b.e.molecule, want);
    assert_eq!(b.e.compound_notices, [CompoundNotice::LabelIsWhole("1".into())]);
}

/// A name that is only typed is no label: `S` is sulfur.
#[test]
fn a_name_typed_in_the_label_box_is_no_label() {
    let (mut b, _, label) = Bench::new();
    let lone = b.e.molecule.add_atom("C".into(), [8.0, -6.0], 0);
    b.frame(vec![]);
    for (atom, typed) in [(lone, "1"), (label, "N")] {
        b.point(b.atom(atom));
        b.key("`");
        b.type_text(typed);
        b.key("Enter");
        let a = b.e.molecule.atom_by_id(atom).unwrap();
        assert_eq!((a.element.as_str(), a.compound), (typed, None));
    }
    assert_eq!(b.e.compound_notices, []);
}

/// `1` drawn, and the box over an arrow open in which `text` was typed.
fn typing(text: &str) -> Bench {
    let (mut b, ..) = Bench::new();
    b.e.molecule.add_arrow([-6.0, 5.5], [6.0, 5.5], ArrowKind::Reaction);
    b.frame(vec![]);
    b.point(b.at([0.0, 5.5]));
    b.key("`");
    b.frame(vec![]);
    b.type_text(text);
    assert_eq!(b.boxed(), text);
    b
}

impl Bench {
    fn boxed(&self) -> String {
        self.e.text_edit.as_ref().expect("the box is open").text.clone()
    }

    /// Select the characters `range` of the markup.
    fn select(&mut self, range: std::ops::Range<usize>) {
        let edit = self.e.text_edit.as_mut().unwrap();
        (edit.selection, edit.pending_selection) = (Some(range.clone()), Some(range));
        self.frame(vec![]);
    }

    fn mark(&mut self, on: bool) {
        self.e.apply_text_format(FormatChange::Label(on));
        self.frame(vec![]);
    }

    fn written(&self) -> Vec<(String, bool)> {
        let arrow = self.e.molecule.objects.iter().find_map(PageObject::as_arrow).unwrap();
        self.e.molecule.written_reagents(arrow).into_iter().map(|w| (w.name, w.compound.is_some())).collect()
    }
}

#[test]
fn a_name_is_marked_as_a_label_like_bold() {
    let mut b = typing("1 (1.2 eq), K2CO3");
    assert!(!b.e.can_mark_label() && b.e.can_insert_label(), "nothing is selected");
    b.select(0..3);
    assert!(!b.e.can_mark_label(), "`1 (` is no name");
    b.mark(true);
    assert_eq!(b.boxed(), "1 (1.2 eq), K2CO3");
    // With the space behind it, as a double-click may take.
    b.select(0..2);
    assert!(b.e.can_mark_label());
    b.mark(true);
    assert_eq!(b.boxed(), "{#:1} (1.2 eq), K2CO3");
    assert!(b.e.text_format().style.label.is_some());
    b.mark(false);
    assert_eq!(b.boxed(), "1 (1.2 eq), K2CO3");
    b.mark(true);
    // Bold over all of it goes through it, and leaves it.
    b.select(0..b.boxed().chars().count());
    b.e.apply_text_format(FormatChange::Bold(true));
    assert_eq!(b.boxed(), "**{#:1} (1.2 eq), K2CO3**");
    b.e.apply_text_format(FormatChange::Bold(false));
    b.e.new_text_style = SpanStyle::default();
    let steps = b.e.undo_stack.len();
    b.key("Enter");
    assert_eq!(b.e.undo_stack.len(), steps + 1, "one step");
    assert_eq!(b.written(), [("1".into(), true), ("K2CO3".into(), false)]);
    b.e.undo();
    assert!(b.written().is_empty());
    b.e.redo();
    // Whole texts, with no box open.
    let text = b.e.molecule.add_text([20.0, 20.0], "1");
    b.e.selected_objects = [text].into();
    assert!(b.e.can_mark_label());
    assert!(b.e.apply_text_format(FormatChange::Label(true)));
    assert_eq!(b.e.molecule.object_by_id(text).unwrap().as_text().unwrap().text, "{#:1}");
}

#[test]
fn typed_text_is_no_label_however_it_is_typed() {
    for typed in ["1", "{#:1}", "1 (1 eq)"] {
        let mut b = typing("");
        for c in typed.chars() {
            b.type_text(&c.to_string());
        }
        b.key("Enter");
        assert!(b.written().iter().all(|(_, label)| !label), "{typed}: {:?}", b.written());
    }
}

/// What is typed beside a label is not of it, and what is changed in one makes it text.
#[test]
fn a_label_is_one_as_long_as_it_says_the_name() {
    let marked = || {
        let mut b = typing("1, NaH");
        b.select(0..1);
        b.mark(true);
        assert_eq!(b.boxed(), "{#:1}, NaH");
        b
    };
    for (cursor, typed, want) in [
        (0, "2", "2{#:1}, NaH"),
        (3, "2", "2{#:1}, NaH"),
        (4, "2", "{#:1}2, NaH"),
        (5, "a", "{#:1}a, NaH"),
        (5, " (1 eq)", "{#:1} (1 eq), NaH"),
        (5, " {#:1}", "{#:1} {#:1}, NaH"),
    ] {
        let mut b = marked();
        b.select(cursor..cursor);
        b.type_text(typed);
        assert_eq!(b.boxed(), want, "{typed:?} at {cursor}");
        // And the next goes behind that.
        b.frame(vec![]);
        b.type_text("z");
        assert_eq!(
            b.boxed().find('z'),
            want.find(typed).map(|at| at + typed.len()),
            "{typed:?} at {cursor}: {}",
            b.boxed()
        );
    }
    let mut b = marked();
    b.select(4..4);
    b.key("Backspace");
    assert_eq!(b.boxed().trim_start_matches("{#:}"), ", NaH");
    // Over the name another, and it is text.
    let mut b = marked();
    b.select(3..4);
    b.type_text("7");
    assert_eq!(b.boxed(), "7, NaH");
    // With the cursor behind a label the button takes it off.
    let mut b = marked();
    b.select(4..4);
    assert!(b.e.text_format().style.label.is_some());
    b.mark(false);
    assert_eq!(b.boxed(), "1, NaH");
}

#[test]
fn a_label_is_put_in_from_the_list() {
    let mut b = typing("aldehyde, NaH");
    let id = b.e.molecule.compounds()[0].id;
    b.select(0..8);
    assert!(!b.e.can_mark_label());
    assert!(b.e.insert_label(id));
    b.frame(vec![]);
    assert_eq!(b.boxed(), "{#:1}, NaH");
    b.type_text(" (1 eq)");
    assert_eq!(b.boxed(), "{#:1} (1 eq), NaH");
    b.key("Enter");
    assert_eq!(b.written(), [("1".into(), true), ("NaH".into(), false)]);
    // Not into the name of a structure.
    let caption = b.e.molecule.compounds()[0].caption.unwrap();
    b.e.edit_text(caption);
    b.frame(vec![]);
    assert!(!b.e.can_insert_label() && !b.e.insert_label(id));
    b.select(0..1);
    b.mark(true);
    assert_eq!(b.boxed(), "1");
}

/// With the box closed and the text selected, too, it goes on and off.
#[test]
fn a_selected_text_is_made_a_label_and_text_again() {
    let mut b = typing("");
    b.key("Escape");
    let text = b.e.molecule.add_text([20.0, 20.0], "1");
    b.e.selected_objects = [text].into();
    let says = |b: &Bench| b.e.molecule.object_by_id(text).unwrap().as_text().unwrap().text.clone();
    for _ in 0..2 {
        assert!(b.e.text_format().style.label.is_none());
        assert!(b.e.apply_text_format(FormatChange::Label(true)));
        assert_eq!((says(&b).as_str(), b.e.text_format().style.label.is_some()), ("{#:1}", true));
        assert!(b.e.apply_text_format(FormatChange::Label(false)));
        assert_eq!(says(&b), "1");
    }
}

/// Labels side by side are each one: never the label of what they say together.
#[test]
fn labels_side_by_side_are_each_one() {
    let mut b = typing("{#:1} is");
    let id = b.e.molecule.compounds()[0].id;
    for (at, name) in [([12.0, -4.0], "2"), ([12.0, -10.0], "12")] {
        let atoms = b.put("CC", at);
        b.e.molecule.name_compound(atoms[0], name, None).unwrap();
    }
    let two = b.e.molecule.compounds()[1].id;
    b.e.text_edit.as_mut().unwrap().text.clear();
    b.select(0..0);
    assert!(b.e.insert_label(id) && b.e.insert_label(two) && b.e.insert_label(id));
    b.frame(vec![]);
    assert_eq!(b.boxed(), "{#:1}{#:2}{#:1}");
    // Between two, and with the comma between two deleted.
    b.select(5..5);
    assert!(b.e.insert_label(id));
    assert_eq!(b.boxed(), "{#:1}{#:1}{#:2}{#:1}");
    let edit = b.e.text_edit.as_mut().unwrap();
    edit.text = "{#:1},{#:2}".into();
    b.select(6..6);
    b.key("Backspace");
    assert_eq!(b.boxed(), "{#:1}{#:2}");
    b.key("Enter");
    let both = [("1".to_owned(), true), ("2".to_owned(), true)];
    assert_eq!(b.written(), both);
    use crate::molecule::cdx::{molecule_to_cdxml, read_cdxml};
    b.e.molecule = read_cdxml(&molecule_to_cdxml(&b.e.molecule)).unwrap().molecule;
    assert_eq!(b.written(), both);
    let text = b.e.molecule.objects.iter().filter_map(PageObject::as_text).next_back().unwrap();
    assert_eq!(text.text, "{#:1}{#:2}");
}

/// Copied, a label is its name for any other program; put into a text here, it is the label.
#[test]
fn a_copied_label_is_plain_text_elsewhere() {
    let mut b = typing("1, H_2O");
    b.select(0..1);
    b.mark(true);
    let end = b.boxed().chars().count();
    b.select(0..end);
    let raw = egui::RawInput {
        screen_rect: Some(CANVAS),
        events: vec![egui::Event::Copy],
        focused: true,
        ..Default::default()
    };
    let output = crate::testkit::run_ui(&b.ctx, raw, |ui| _ = b.e.ui(ui));
    let copied = output.platform_output.commands.iter().find_map(|c| match c {
        egui::OutputCommand::CopyText(text) => Some(text.clone()),
        _ => None,
    });
    assert_eq!(copied.as_deref(), Some("1, H_2O"));
    b.select(end..end);
    b.frame(vec![egui::Event::Paste("1, H_2O".into())]);
    assert_eq!(b.boxed(), "{#:1}, H_2O{#:1}, H_2O");
    // What was copied elsewhere is only text.
    b.frame(vec![egui::Event::Paste(" 1".into())]);
    assert_eq!(b.boxed(), "{#:1}, H_2O{#:1}, H_2O 1");
}

/// A label in a text shows on the screen alone: the drawing is drawn, exported and measured as without.
#[test]
fn a_label_in_a_text_is_in_no_picture() {
    let mut b = typing("1 (1.2 eq)");
    b.select(0..1);
    b.mark(true);
    b.key("Enter");
    let marked = b.e.molecule.clone();
    let mut plain = marked.clone();
    for o in &mut plain.objects {
        if let PageObject::Text(t) = o {
            t.text = t.text.replace("{#:1}", "1");
        }
    }
    assert_ne!(marked, plain);
    let svg =
        |m: &Molecule| crate::molecule::svg::molecule_to_svg_with(m, &Default::default(), &Default::default()).unwrap();
    assert_eq!(svg(&marked), svg(&plain));
    // Pointed at, it tells which structure it is of.
    let text = marked.objects.iter().rev().find_map(PageObject::as_text).unwrap().id;
    b.e.hovered_object = Some(text);
    assert_eq!(b.e.pointed_source().len(), 3);
}

/// A text typed so long that it is no more at its arrow is told of, where a table showed what it says.
#[test]
fn a_text_that_leaves_its_arrow_is_told() {
    let mut b = typing("NaH");
    b.key("Enter");
    let text = b.e.molecule.objects.iter().rev().find_map(PageObject::as_text).unwrap().id;
    b.e.molecule.on_arrows.clear();
    if let Some(PageObject::Text(t)) = b.e.molecule.object_by_id_mut(text) {
        (t.align, t.pos[0]) = (TextAlign::Left, -1.0);
    }
    b.frame(vec![]);
    let table = crate::molecule::reaction_table::new_table(&b.e.molecule, None).unwrap();
    b.e.molecule.push_object(PageObject::Table(table));
    assert_eq!(b.written().len(), 1);
    b.e.edit_text(text);
    b.frame(vec![]);
    let end = b.boxed().len();
    b.select(end..end);
    b.type_text(", K2CO3, 1,4-dioxane, 80 °C, overnight");
    b.key("Enter");
    assert_eq!(b.e.compound_notices, [CompoundNotice::OffArrow]);
}

#[test]
fn x_puts_the_structure_in_the_place_of_its_label() {
    let (mut b, atoms, label) = Bench::new();
    let steps = b.e.undo_stack.len();
    b.point(b.atom(label));
    b.key("x");
    assert_eq!((b.e.molecule.atoms.len(), b.e.undo_stack.len()), (2 * atoms.len(), steps + 1));
    assert!(b.e.molecule.atoms.iter().all(|a| a.compound.is_none()));
    // The structure can be changed now, and is its own.
    let copy = b.e.molecule.atoms.last().unwrap().id;
    assert!(b.e.molecule.compound_with(copy).is_none());
    b.e.undo();
    assert!(b.e.molecule.compound_of_label(label).is_some());
    b.e.selected_atoms = [label].into();
    assert!(b.e.labels_to_structures(&[label]));
    assert_eq!(b.e.selected_atoms.len(), atoms.len());
}

/// The eraser takes atom after atom: the label keeps what there was before the drag.
#[test]
fn a_structure_erased_in_one_drag_is_remembered_whole() {
    let (mut b, atoms, label) = Bench::new();
    b.e.set_tool(Tool::Eraser);
    let (from, to) = (b.at([-7.0, -3.9]), b.at([-2.0, -3.9]));
    b.drag(from, to);
    if atoms.iter().any(|&a| b.e.molecule.atom_by_id(a).is_some()) {
        let (from, to) = (b.at([-7.0, -3.2]), b.at([-2.0, -3.2]));
        b.drag(from, to);
    }
    assert!(atoms.iter().any(|&a| b.e.molecule.atom_by_id(a).is_none()));
    // In one drag over all of it.
    let (mut b, atoms, _) = Bench::new();
    let before = b.e.molecule.clone();
    b.e.push_undo();
    atoms.iter().for_each(|&a| b.e.molecule.remove_atom(a));
    b.frame(vec![]);
    assert_eq!(b.formula(label), "C2H6O");
    assert!(!b.e.molecule.is_linked(&b.e.molecule.compounds()[0]));
    b.e.undo();
    assert_eq!(b.e.molecule, before);
    b.frame(vec![]);
    assert!(b.e.molecule.is_linked(&b.e.molecule.compounds()[0]));
}

#[test]
fn a_name_goes_with_its_structure() {
    let (mut b, atoms, _) = Bench::new();
    b.e.set_tool(Tool::Select);
    b.e.selected_atoms = atoms.iter().copied().collect();
    let caption = b.e.molecule.compounds()[0].caption.unwrap();
    let at = |b: &Bench| b.e.molecule.object_by_id(caption).unwrap().as_text().unwrap().pos;
    let (was, steps) = (at(&b), b.e.undo_stack.len());
    let from = b.atom(atoms[1]);
    b.drag(from, from + egui::vec2(0.0, -60.0));
    let moved = b.e.molecule.atom_by_id(atoms[1]).unwrap().pos;
    assert!((at(&b)[1] - was[1]) < -0.5, "{:?} {was:?} {moved:?}", at(&b));
    assert_eq!(b.e.undo_stack.len(), steps + 1, "in the same step");
    b.e.undo();
    assert_eq!(at(&b), was);
}

#[test]
fn copy_and_paste_carry_a_label() {
    let (mut b, _, label) = Bench::new();
    b.e.selected_atoms = [label].into();
    let text = b.e.copy_to_string().unwrap();
    // Into the same drawing: of the same structure.
    assert!(b.e.paste_from_string(&text));
    b.frame(vec![]);
    let new = *b.e.selected_atoms.iter().next().unwrap();
    assert_ne!(new, label);
    assert_eq!((b.formula(new).as_str(), b.e.molecule.compounds().len()), ("C2H6O", 1));
    // Into another, where 1 is something else.
    let mut other = Bench { ctx: egui::Context::default(), e: ChemStructEditor::default() };
    let theirs = other.put("CCN", [0.0, 0.0]);
    other.e.name_structure(None);
    other.frame(vec![]);
    other.key("Enter");
    assert!(other.e.paste_from_string(&text));
    other.frame(vec![]);
    let new = *other.e.selected_atoms.iter().next().unwrap();
    assert_eq!(other.formula(new), "C2H6O");
    assert_eq!(other.e.compound_notices, [CompoundNotice::KeptApart("1".into())]);
    assert!(other.e.molecule.compound_with(theirs[0]).is_some());
    other.e.undo();
    other.frame(vec![]);
    assert_eq!(other.e.molecule.compounds().len(), 1);
}

/// A label on an arrow is put in its place as a structure is, and expanded stays there.
#[test]
fn a_label_goes_on_an_arrow() {
    let (mut b, _, label) = Bench::new();
    b.e.push_undo();
    let arrow = b.e.molecule.add_arrow([0.0, 6.0], [8.0, 6.0], ArrowKind::Reaction);
    b.e.selected_atoms = [label].into();
    b.e.selected_objects = [arrow].into();
    b.e.place_on_arrow(crate::molecule::ArrowSide::Above).unwrap();
    b.frame(vec![]);
    let at = b.e.molecule.atom_by_id(label).unwrap().pos;
    assert!((at[0] - 4.0).abs() < 0.5 && at[1] < 6.0, "{at:?}");
    let sides = b.e.molecule.reaction_sides(b.e.molecule.object_by_id(arrow).unwrap().as_arrow());
    assert_eq!(sides.reactants, [vec![label]]);
    assert!(b.e.labels_to_structures(&[label]));
    b.frame(vec![]);
    assert_eq!(b.e.molecule.on_arrow(arrow).next().unwrap().what.atoms.len(), 3);
}

/// 40 names, labels, arrows with texts and tables, or as many structures in the place of the labels.
fn crowded(names: bool) -> Bench {
    let mut b = Bench { ctx: egui::Context::default(), e: ChemStructEditor::default() };
    for k in 0..40 {
        let y = k as f32 * 12.0;
        let atoms = b.put("CC(=O)Nc1ccccc1", [-30.0, y]);
        if names {
            let place = b.e.molecule.caption_place(atoms[0]);
            let name = format!("{}", k + 1);
            let caption = b.e.molecule.add_text(place, name.clone());
            let (id, _) = b.e.molecule.name_compound(atoms[0], &name, Some(caption)).unwrap();
            b.e.molecule.add_compound_label(id, [-8.0, y]).unwrap();
        } else {
            b.put("CC(=O)Nc1ccccc1", [-8.0, y]);
        }
        let arrow = b.e.molecule.add_arrow([0.0, y], [10.0, y], ArrowKind::Reaction);
        b.e.molecule.add_text([0.5, y - 0.6], format!("{{#:{}}} (1.2 eq), K2CO3", (k + 7) % 40 + 1));
        b.put("CC=O", [14.0, y]);
        let table = crate::molecule::reaction_table::new_table(&b.e.molecule, Some(arrow)).unwrap();
        b.e.molecule.push_object(PageObject::Table(table));
    }
    b
}

/// A table asks for the structures of its own names alone: not of all there are.
#[test]
fn a_frame_looks_up_few_structures() {
    use crate::molecule::compound::tests::STRUCTURES;
    let mut b = crowded(true);
    (0..5).for_each(|_| b.frame(vec![]));
    STRUCTURES.set(0);
    b.frame(vec![]);
    let looked_up = STRUCTURES.get();
    assert!((40..=40 * 8).contains(&looked_up), "{looked_up}");
}

/// What a frame costs in which nothing happens, with 40 names, labels, arrows and tables, and with as many
/// structures in their place: `cargo test --release --lib idle_frames -- --ignored --nocapture`.
#[test]
#[ignore = "it measures"]
fn idle_frames() {
    let of = |names: bool| {
        let mut b = crowded(names);
        (0..5).for_each(|_| b.frame(vec![]));
        let start = std::time::Instant::now();
        (0..20).for_each(|_| b.frame(vec![]));
        start.elapsed() / 20
    };
    eprintln!("with names {:?}, without {:?}", of(true), of(false));
}
