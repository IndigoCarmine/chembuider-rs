//! Frames as they are used: made, laid out again after every kind of edit in its undo step, moved,
//! and structures dragged in, out and about.

use crate::molecule::layout::DropMark;
use crate::molecule::page::{PageText, TextAlign};
use crate::molecule::{Align, BondOrder, GridMode, LayoutCell, LayoutFrame, LayoutKind, Molecule, PageObject, Spacing};
use crate::testkit::{CANVAS, chord, run_frame, run_frame_with_modifiers};
use crate::widget::interact::select_all;
use crate::widget::{ChemStructEditor, Tool};
use egui::Pos2;
use std::collections::HashSet;

fn mid() -> Pos2 {
    CANVAS.center()
}

/// A chain of `n` carbons from (x, y) to the right; their ids.
fn chain(mol: &mut Molecule, n: usize, x: f32, y: f32) -> Vec<u32> {
    let ids: Vec<u32> = (0..n)
        .map(|k| mol.add_atom("C".into(), [x + 1.3 * k as f32, y + if k % 2 == 0 { 0.0 } else { 0.75 }], 0))
        .collect();
    ids.windows(2).for_each(|w| _ = mol.add_bond(w[0], w[1], BondOrder::Single));
    ids
}

fn text(mol: &mut Molecule, s: &str, pos: [f32; 2]) -> u32 {
    let align = TextAlign::Center;
    mol.push_object(PageObject::Text(PageText { id: 0, pos, text: s.into(), align, source: None, color: None }))
}

struct Bench {
    ctx: egui::Context,
    editor: ChemStructEditor,
    /// The structures' atoms.
    s: Vec<Vec<u32>>,
}

impl Bench {
    /// Chains of these lengths, side by side with uneven room, in a row.
    fn row(lengths: &[usize]) -> Self {
        let mut b = Self::loose(lengths);
        select_all(&mut b.editor, mid());
        b.editor.add_layout(LayoutKind::Row).unwrap();
        b.frame(vec![]);
        b
    }

    fn loose(lengths: &[usize]) -> Self {
        let mut editor = ChemStructEditor { tool: Tool::Select, ..Default::default() };
        let mut x = -7.0;
        let s = lengths
            .iter()
            .enumerate()
            .map(|(k, &n)| {
                let ids = chain(&mut editor.molecule, n, x, -2.0 + 0.4 * k as f32);
                x += 1.3 * n as f32 + 0.5 + 0.7 * k as f32;
                ids
            })
            .collect();
        let mut b = Self { ctx: egui::Context::default(), editor, s };
        b.frame(vec![]);
        b
    }

    fn frame(&mut self, events: Vec<egui::Event>) {
        run_frame(&self.ctx, CANVAS, &mut self.editor, events);
    }

    fn key(&mut self, spec: &str) {
        let (events, modifiers) = chord(spec);
        run_frame_with_modifiers(&self.ctx, CANVAS, &mut self.editor, events, modifiers);
    }

    fn button(&mut self, pos: Pos2, pressed: bool) {
        let button = egui::PointerButton::Primary;
        self.frame(vec![egui::Event::PointerButton { pos, button, pressed, modifiers: Default::default() }]);
    }

    fn point(&mut self, at: Pos2) {
        self.frame(vec![egui::Event::PointerMoved(at)]);
        self.frame(vec![egui::Event::PointerMoved(at)]);
    }

    /// Press at `from` and move to `to`, the button still down.
    fn pull(&mut self, from: Pos2, to: Pos2) {
        self.point(from);
        self.button(from, true);
        for k in 1..=6 {
            self.frame(vec![egui::Event::PointerMoved(from + (to - from) * (k as f32 / 6.0))]);
        }
    }

    fn drag(&mut self, from: Pos2, to: Pos2) {
        self.pull(from, to);
        self.button(to, false);
        self.frame(vec![]);
    }

    fn at(&self, atom: u32) -> Pos2 {
        self.editor.mol_to_screen(self.pos(atom), mid())
    }

    fn pos(&self, atom: u32) -> [f32; 2] {
        self.editor.molecule.atom_by_id(atom).unwrap().pos
    }

    fn select(&mut self, structure: usize) {
        self.editor.selected_layout();
        self.editor.selected_atoms = self.s[structure].iter().copied().collect();
        self.editor.selected_bonds.clear();
        self.editor.selected_objects.clear();
    }

    fn layout(&self) -> &LayoutFrame {
        &self.editor.molecule.layouts[0]
    }

    /// The first atom of each cell, in order.
    fn order(&self) -> Vec<u32> {
        self.layout().cells.iter().map(|c| c.atoms[0]).collect()
    }

    /// The room between the structures next to each other in the row.
    fn gaps(&self) -> Vec<f32> {
        let xs = |c: &[u32]| {
            let xs: Vec<f32> = c.iter().map(|&a| self.pos(a)[0]).collect();
            (xs.iter().copied().fold(f32::INFINITY, f32::min), xs.iter().copied().fold(f32::NEG_INFINITY, f32::max))
        };
        self.layout().cells.windows(2).map(|w| xs(&w[1].atoms).0 - xs(&w[0].atoms).1).collect()
    }

    #[track_caller]
    fn assert_even(&self) {
        let gaps = self.gaps();
        assert!(gaps.iter().all(|g| (g - self.layout().gap).abs() < 0.01), "{gaps:?}");
    }

    /// One undo takes the drawing back to `before`, and one redo to what it is.
    #[track_caller]
    fn assert_one_step(&mut self, before: &Molecule) {
        let after = self.editor.molecule.clone();
        assert!(self.editor.undo());
        self.frame(vec![]);
        self.frame(vec![]);
        assert!(self.editor.molecule == *before, "one undo takes it back");
        assert!(!self.editor.redo_stack.is_empty(), "laying out does not clear the redo");
        assert!(self.editor.redo());
        self.frame(vec![]);
        assert!(self.editor.molecule == after, "one redo brings it again");
    }
}

#[test]
fn a_row_is_made_in_one_step_and_selected() {
    let mut b = Bench::loose(&[3, 2, 4]);
    let before = b.editor.molecule.clone();
    assert_eq!(b.editor.add_layout(LayoutKind::Row), None, "nothing selected");
    select_all(&mut b.editor, mid());
    let id = b.editor.add_layout(LayoutKind::Row).unwrap();
    assert_eq!(b.editor.selected_layout().map(|f| f.id), Some(id));
    b.frame(vec![]);
    b.assert_even();
    assert_eq!(b.editor.undo_stack.len(), 1);
    b.assert_one_step(&before);

    for kind in LayoutKind::ALL {
        b.editor.edit_layout(id, |f| f.kind = kind);
        for (x, y) in Spacing::ALL.into_iter().flat_map(|x| Spacing::ALL.map(|y| (x, y))) {
            for grid_mode in GridMode::ALL {
                let before = b.editor.molecule.clone();
                let changed = b.editor.edit_layout(id, |f| (f.spacing_x, f.spacing_y, f.grid_mode) = (x, y, grid_mode));
                let laid = b.editor.molecule.clone();
                assert_eq!(changed, laid != before);
                assert!(!b.editor.edit_layout(id, |_| ()));
                b.frame(vec![]);
                assert!(b.editor.molecule == laid, "already laid out");
            }
        }
    }
}

/// A drawing opened as it is, its frame not laid out: nothing moves, before an edit nor by one
/// undone.
#[test]
fn a_file_opened_is_left_as_it_is() {
    let mut b = Bench::row(&[3, 2]);
    let mut file = b.editor.molecule.clone();
    file.atoms.iter_mut().for_each(|a| a.pos[0] *= 1.7);
    b.editor = ChemStructEditor { molecule: file.clone(), ..Default::default() };
    b.frame(vec![]);
    b.frame(vec![]);
    assert!(b.editor.molecule == file);
    assert!(b.editor.undo_stack.is_empty());

    // The next edit lays it out.
    let atom = b.s[0][0];
    b.point(b.at(atom));
    b.key("o");
    b.assert_even_ish();
    b.assert_one_step(&file);
}

impl Bench {
    /// Laid out, whatever labels there are.
    #[track_caller]
    fn assert_even_ish(&self) {
        let gaps = self.gaps();
        assert!(gaps.iter().all(|g| (*g - self.layout().gap).abs() < 0.8), "{gaps:?}");
    }
}

#[test]
fn drawing_onto_a_structure_moves_the_next_ones_in_the_same_step() {
    let mut b = Bench::row(&[2, 2, 2]);
    let id = b.layout().id;
    // Room for the bond: at a bond's length it would end on the next structure.
    b.editor.edit_layout(id, |f| f.gap = 3.0);
    let before = b.editor.molecule.clone();
    let end = b.s[0][1];
    b.point(b.at(end));
    b.key("1");
    assert!(b.editor.molecule.atoms.len() > before.atoms.len(), "the key drew a bond");
    b.frame(vec![]);
    assert_eq!(b.layout().cells[0].atoms.len(), 3);
    b.assert_even();
    b.assert_one_step(&before);
}

#[test]
fn deleting_a_structure_closes_the_row() {
    let mut b = Bench::row(&[2, 3, 2]);
    let before = b.editor.molecule.clone();
    b.select(1);
    b.key("Delete");
    b.frame(vec![]);
    assert_eq!(b.order(), [b.s[0][0], b.s[2][0]]);
    b.assert_even();
    b.assert_one_step(&before);
}

/// What a host does between two frames: its own undo step, and the layout with it.
#[test]
fn a_hosts_edit_is_laid_out_in_its_step() {
    let mut b = Bench::row(&[2, 2, 2]);
    let before = b.editor.molecule.clone();
    b.editor.push_undo();
    let last = b.s[0][1];
    b.editor.molecule.atom_by_id_mut(last).unwrap().pos[0] += 2.0;
    b.frame(vec![]);
    b.assert_even();
    assert_eq!(b.editor.undo_stack.len(), 2, "the frame made, and this");
    b.assert_one_step(&before);
}

#[test]
fn dragged_within_the_row_a_structure_changes_places() {
    let mut b = Bench::row(&[3, 3, 3]);
    let before = b.editor.molecule.clone();
    let [first, second, third] = [0, 1, 2].map(|k| b.s[k][0]);
    b.select(0);
    let from = b.at(b.s[0][1]);
    let to = from + (b.at(second) - b.at(first)) + egui::vec2(35.0, 0.0);
    b.pull(from, to);
    assert!(b.editor.layout_drop_mark().is_some(), "the place is shown");
    b.button(to, false);
    b.frame(vec![]);
    assert_eq!(b.order(), [second, first, third]);
    b.assert_even();
    b.assert_one_step(&before);
}

/// Let go where it was, it is as if nothing happened: not even an undo step.
#[test]
fn a_structure_dragged_back_to_its_place_is_no_step() {
    let mut b = Bench::row(&[3, 3, 3]);
    let before = b.editor.molecule.clone();
    b.select(1);
    let from = b.at(b.s[1][1]);
    b.drag(from, from + egui::vec2(9.0, 6.0));
    assert!(b.editor.molecule == before);
    assert_eq!(b.editor.undo_stack.len(), 1);
}

#[test]
fn a_structure_is_dragged_out_and_in_again() {
    let mut b = Bench::row(&[3, 3, 3]);
    let before = b.editor.molecule.clone();
    let [first, second, third] = [0, 1, 2].map(|k| b.s[k][0]);
    b.select(1);
    let from = b.at(b.s[1][1]);
    b.drag(from, from + egui::vec2(0.0, 150.0));
    assert_eq!(b.order(), [first, third]);
    b.assert_even();
    b.assert_one_step(&before);

    // In front of the first: over the frame's left edge.
    let out = b.editor.molecule.clone();
    b.select(1);
    let from = b.at(b.s[1][1]);
    let to = b.at(first) + egui::vec2(0.0, 5.0);
    b.drag(from, to);
    assert_eq!(b.order(), [second, first, third]);
    b.assert_even();
    b.assert_one_step(&out);
}

#[test]
fn escape_gives_a_drag_up() {
    let mut b = Bench::row(&[3, 3, 3]);
    let before = b.editor.molecule.clone();
    b.select(0);
    let from = b.at(b.s[0][1]);
    b.pull(from, from + egui::vec2(0.0, 150.0));
    b.key("Escape");
    assert!(b.editor.molecule == before);
    b.button(from, false);
    b.frame(vec![]);
    assert!(b.editor.molecule == before);
    assert_eq!(b.editor.undo_stack.len(), 1);

    let edge = b.editor.layout_rect(b.layout().id, mid()).unwrap().left_center();
    b.pull(edge, edge + egui::vec2(40.0, 30.0));
    assert!(b.editor.molecule != before, "moved by its border");
    b.key("Escape");
    assert!(b.editor.molecule == before);
}

/// The caption of a structure goes where it goes, selected or not.
#[test]
fn a_caption_goes_with_its_structure() {
    let mut b = Bench::loose(&[3, 3]);
    let p = b.pos(b.s[0][1]);
    let t = text(&mut b.editor.molecule, "ab", [p[0], p[1] + 1.1]);
    b.select(0);
    b.editor.selected_atoms.extend(b.s[1].clone());
    b.editor.add_layout(LayoutKind::Row).unwrap();
    b.frame(vec![]);
    assert_eq!(b.layout().cells[0].objects, [t]);
    let off = |b: &Bench| {
        let (t, a) = (b.editor.molecule.object_by_id(t).unwrap().as_text().unwrap().pos, b.pos(b.s[0][1]));
        [t[0] - a[0], t[1] - a[1]]
    };
    let was = off(&b);
    b.select(0);
    let from = b.at(b.s[0][1]);
    b.drag(from, from + egui::vec2(0.0, 150.0));
    assert_eq!(b.layout().cells.len(), 1);
    let now = off(&b);
    assert!((was[0] - now[0]).abs() < 1e-3 && (was[1] - now[1]).abs() < 1e-3, "{was:?} {now:?}");
    let atom = b.s[0][0];
    // And in again, though it is in no frame now.
    b.select(0);
    let from = b.at(b.s[0][1]);
    b.drag(from, b.at(b.s[1][2]) + egui::vec2(8.0, 0.0));
    let cell = b.layout().cells.iter().find(|c| c.atoms.contains(&atom)).expect("in again");
    assert_eq!(cell.objects, [t]);
}

/// A text put under a structure is its caption from then on.
#[test]
fn a_text_put_under_a_structure_is_its_caption() {
    let mut b = Bench::row(&[3, 3]);
    b.editor.push_undo();
    let p = b.pos(b.s[1][1]);
    let t = text(&mut b.editor.molecule, "ab", [p[0], p[1] + 1.1]);
    b.frame(vec![]);
    assert_eq!(b.layout().cells[1].objects, [t]);
}

#[test]
fn the_border_selects_and_moves_the_frame() {
    let mut b = Bench::row(&[3, 3]);
    let before = b.editor.molecule.clone();
    let id = b.layout().id;
    b.select(0);
    assert!(b.editor.selected_layout().is_none(), "something else is selected");
    let edge = b.editor.layout_rect(id, mid()).unwrap().left_center();
    b.point(edge);
    assert_eq!(b.editor.hovered_layout, Some(id));
    b.button(edge, true);
    b.button(edge, false);
    assert_eq!(b.editor.selected_layout().map(|f| f.id), Some(id));
    assert_eq!(b.editor.take_clicked_layout(), Some(id));
    assert_eq!(b.editor.take_clicked_layout(), None);
    assert!(b.editor.selected_atoms.is_empty() && b.editor.molecule == before);
    assert_eq!(b.editor.undo_stack.len(), 1);

    let copied = b.editor.copied_part().unwrap();
    assert_eq!((copied.atoms.len(), copied.layouts.len()), (6, 1));

    b.drag(edge, edge + egui::vec2(60.0, 45.0));
    let (was, is) = (before.layouts[0].pos, b.layout().pos);
    assert!(is[0] > was[0] + 0.5 && is[1] > was[1] + 0.5);
    b.assert_even();
    b.assert_one_step(&before);

    b.editor.select_layout(id);
    let here = b.editor.molecule.clone();
    b.key("Delete");
    assert!(b.editor.molecule.layouts.is_empty(), "released");
    assert_eq!(b.editor.molecule.atoms, here.atoms, "what was in it stays");
    b.assert_one_step(&here);
}

#[test]
fn a_frame_is_cut_whole() {
    let mut b = Bench::row(&[3, 3]);
    let before = b.editor.molecule.clone();
    assert!(b.editor.delete_copied());
    b.frame(vec![]);
    assert!(b.editor.molecule.atoms.is_empty() && b.editor.molecule.layouts.is_empty());
    b.assert_one_step(&before);
}

/// A value dragged by a host: each made again from the drawing before the step, laid out, and one
/// step in the end. The frame of one structure too, whose layout moves all that is in it.
#[test]
fn a_step_made_again_is_laid_out_from_its_start() {
    for lengths in [&[2, 2, 2][..], &[2][..]] {
        let mut b = Bench::row(lengths);
        let before = b.editor.molecule.clone();
        let atom = b.s[0][0];
        let set = |b: &mut Bench, x: f32| {
            b.editor.push_undo();
            b.editor.molecule.atom_by_id_mut(atom).unwrap().pos[0] -= x;
            b.editor.update_layouts();
        };
        set(&mut b, 0.5);
        for x in [1.0, 2.0, 0.7] {
            assert!(b.editor.restart_step());
            assert!(b.editor.molecule == before);
            set(&mut b, x);
            b.frame(vec![]);
            assert_eq!(b.layout().pos, before.layouts[0].pos);
            b.assert_even();
        }
        assert_eq!(b.editor.undo_stack.len(), 2);
        b.assert_one_step(&before);
    }
}

/// An atom under the border is taken before the border.
#[test]
fn what_is_drawn_wins_over_the_border() {
    let mut b = Bench::row(&[3, 3]);
    let id = b.layout().id;
    let edge = b.editor.layout_rect(id, mid()).unwrap().left_center();
    assert_eq!(b.editor.layout_border_at(edge, mid()), Some(id));
    let at = b.editor.screen_to_mol(edge, mid());
    let atom = b.editor.molecule.add_atom("C".into(), at, 0);
    b.frame(vec![]);
    assert_eq!(b.editor.layout_border_at(edge, mid()), None);
    b.point(edge);
    b.button(edge, true);
    b.button(edge, false);
    assert!(b.editor.selected_atoms.contains(&atom));
}

/// Everything selected and dragged: the frame goes along.
#[test]
fn dragged_with_all_that_is_in_it_the_frame_moves() {
    let mut b = Bench::row(&[3, 3]);
    let before = b.editor.molecule.clone();
    select_all(&mut b.editor, mid());
    let from = b.at(b.s[0][1]);
    b.drag(from, from + egui::vec2(30.0, 90.0));
    assert_eq!(b.layout().cells.len(), 2);
    let d = b.pos(b.s[0][0])[1] - before.atom_by_id(b.s[0][0]).unwrap().pos[1];
    assert!(d > 1.0, "{d}");
    assert!((b.layout().pos[1] - before.layouts[0].pos[1] - d).abs() < 1e-3);
    b.assert_one_step(&before);
}

/// The centroid of the picture follows the ink.
#[test]
fn a_heavier_side_draws_the_visual_centroid() {
    let mut mol = Molecule::default();
    let ids = chain(&mut mol, 3, 0.0, 0.0);
    let cell = crate::molecule::LayoutCell { atoms: ids.clone(), objects: vec![] };
    let editor = ChemStructEditor::default();
    let ink = |mol: &Molecule| {
        let mut ruler = super::Ruler::new(&editor.config.style);
        super::InkCache::default().centroids(&mut ruler, mol, std::slice::from_ref(&cell))[0].unwrap()
    };
    let even = ink(&mol);
    assert!((even[0] - 1.3).abs() < 0.02, "the middle: {even:?}");
    let mut far = mol.clone();
    far.atoms.iter_mut().for_each(|a| a.pos = [a.pos[0] + 41.3, a.pos[1] - 17.7]);
    let moved = ink(&far);
    assert!((moved[0] - even[0] - 41.3).abs() < 0.02 && (moved[1] - even[1] + 17.7).abs() < 0.02, "{moved:?}");
    mol.atom_by_id_mut(ids[2]).unwrap().element = "Br".into();
    assert!(ink(&mol)[0] > even[0] + 0.1, "a label weighs");
    mol.atom_by_id_mut(ids[2]).unwrap().element = "C".into();
    let bond = mol.bonds[0].id;
    mol.bond_by_id_mut(bond).unwrap().color = Some([255, 230, 0, 255]);
    assert!(ink(&mol)[0] > even[0] + 0.1, "a light bond weighs less");
}

/// No picture shows a frame.
#[test]
fn pictures_have_no_frames() {
    let b = Bench::row(&[3, 3]);
    let with = &b.editor.molecule;
    let mut without = with.clone();
    without.layouts.clear();
    let style = &b.editor.config.style;
    let svg = |m: &Molecule| crate::molecule::svg::molecule_to_svg_with(m, style, &Default::default());
    assert_eq!(format!("{:?}", svg(with)), format!("{:?}", svg(&without)));
    let cdxml = crate::molecule::cdx::molecule_to_cdxml;
    assert_eq!(format!("{:?}", cdxml(with)), format!("{:?}", cdxml(&without)));
}

/// In a column, the structures are lined up as the frame says.
#[test]
fn a_column_is_lined_up() {
    let mut b = Bench::row(&[2, 5, 3]);
    let id = b.layout().id;
    b.editor.edit_layout(id, |f| (f.kind, f.align_x) = (LayoutKind::Column, Align::Start));
    let lefts: HashSet<i32> = b.s.iter().map(|s| (b.pos(s[0])[0] * 100.0).round() as i32).collect();
    assert_eq!(lefts.len(), 1, "{lefts:?}");
    let ys: Vec<f32> = b.s.iter().map(|s| b.pos(s[0])[1]).collect();
    assert!(ys[0] < ys[1] && ys[1] < ys[2]);
}

impl Bench {
    /// A row of these chains, each with a caption under it; the captions.
    fn captioned(lengths: &[usize]) -> (Self, Vec<u32>) {
        let mut b = Self::loose(lengths);
        let captions = (0..lengths.len())
            .map(|k| {
                let p = b.pos(b.s[k][1]);
                text(&mut b.editor.molecule, &format!("{k}a"), [p[0], p[1] + 1.1])
            })
            .collect();
        select_all(&mut b.editor, mid());
        b.editor.add_layout(LayoutKind::Row).unwrap();
        b.frame(vec![]);
        assert!(b.layout().cells.iter().all(|c| c.objects.len() == 1), "each has its caption");
        (b, captions)
    }

    fn text_pos(&self, id: u32) -> [f32; 2] {
        self.editor.molecule.object_by_id(id).unwrap().as_text().unwrap().pos
    }

    /// Where caption `t` is from the middle of the foot of structure `s`.
    fn hangs(&self, t: u32, s: usize) -> [f32; 2] {
        let ps: Vec<[f32; 2]> = self.s[s].iter().map(|&a| self.pos(a)).collect();
        let span = |k: usize| {
            ps.iter().map(|p| p[k]).fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), v| (lo.min(v), hi.max(v)))
        };
        let ((left, right), (_, foot)) = (span(0), span(1));
        let t = self.text_pos(t);
        [t[0] - (left + right) * 0.5, t[1] - foot]
    }
}

#[track_caller]
fn assert_near(a: [f32; 2], b: [f32; 2]) {
    assert!((a[0] - b[0]).abs() < 2e-3 && (a[1] - b[1]).abs() < 2e-3, "{a:?} {b:?}");
}

/// Pushed by the arrow keys, a structure goes back to its place with its caption still under it,
/// however often: nothing has changed, and there is nothing to undo.
#[test]
fn pushed_by_the_arrow_keys_a_structure_keeps_its_caption() {
    for key in ["Shift+ArrowRight", "Shift+ArrowLeft", "Shift+ArrowUp", "Shift+ArrowDown"] {
        let (mut b, _) = Bench::captioned(&[3, 2, 4]);
        let (before, steps) = (b.editor.molecule.clone(), b.editor.undo_stack.len());
        b.select(1);
        for _ in 0..5 {
            b.key(key);
            b.frame(vec![]);
            assert!(b.editor.molecule == before, "{key}");
        }
        assert_eq!(b.editor.undo_stack.len(), steps, "{key}");
    }
}

/// All the structures of a frame pushed, though not their captions: the frame goes along whole.
#[test]
fn pushed_with_all_its_structures_the_frame_moves() {
    let (mut b, captions) = Bench::captioned(&[3, 2]);
    let before = b.editor.molecule.clone();
    let hung = [b.hangs(captions[0], 0), b.hangs(captions[1], 1)];
    b.editor.selected_layout();
    b.editor.selected_atoms = b.s.concat().into_iter().collect();
    b.editor.selected_objects.clear();
    b.key("Shift+ArrowDown");
    b.frame(vec![]);
    let d = b.pos(b.s[0][0])[1] - before.atom_by_id(b.s[0][0]).unwrap().pos[1];
    assert!(d > 1.0, "{d}");
    assert!((b.layout().pos[1] - before.layouts[0].pos[1] - d).abs() < 1e-3);
    for k in [0, 1] {
        assert_near(b.hangs(captions[k], k), hung[k]);
    }
    b.assert_one_step(&before);
}

/// Turned, a structure has its caption under its foot as before, and turned all the way round it
/// is as it was.
#[test]
fn turned_a_structure_keeps_its_caption_under_it() {
    let (mut b, captions) = Bench::captioned(&[3, 5, 2]);
    let start = b.editor.molecule.clone();
    let hung = b.hangs(captions[1], 1);
    for _ in 0..3 {
        for quarter in 1..=4 {
            let before = b.editor.molecule.clone();
            b.select(1);
            assert!(b.editor.rotate_selection_by(90.0));
            b.frame(vec![]);
            assert_near(b.hangs(captions[1], 1), hung);
            if quarter == 1 {
                b.assert_one_step(&before);
            }
        }
    }
    for (a, was) in b.editor.molecule.atoms.iter().zip(&start.atoms) {
        assert_near(a.pos, was.pos);
    }
    for t in captions {
        assert_near(b.text_pos(t), start.object_by_id(t).unwrap().as_text().unwrap().pos);
    }
}

/// Atoms drawn onto a structure and deleted again leave its caption where it was under the rest.
#[test]
fn a_caption_does_not_drift_as_atoms_come_and_go() {
    let (mut b, captions) = Bench::captioned(&[3, 3]);
    let last = b.s[1][2];
    let off = |b: &Bench| [0, 1].map(|k| b.text_pos(captions[1])[k] - b.pos(b.s[1][1])[k]);
    let was = off(&b);
    for _ in 0..4 {
        b.editor.push_undo();
        let p = b.pos(last);
        let new = b.editor.molecule.add_atom("C".into(), [p[0] + 0.8, p[1] + 1.3], 0);
        b.editor.molecule.add_bond(last, new, BondOrder::Single);
        b.frame(vec![]);
        assert_near(off(&b), was);
        b.editor.push_undo();
        b.editor.molecule.remove_atom(new);
        b.frame(vec![]);
        assert_near(off(&b), was);
    }
}

/// The free end of a curly arrow from a structure is moved back with it, as the caption is.
#[test]
fn the_free_end_of_a_curly_arrow_keeps_its_place() {
    use crate::molecule::{CurlyArrow, CurlyEnd};
    let mut b = Bench::row(&[3, 3]);
    let p = b.pos(b.s[1][0]);
    let (from, to) = (CurlyEnd::Atom(b.s[1][0]), CurlyEnd::Point([p[0], p[1] - 1.5]));
    b.editor.push_undo();
    b.editor.molecule.push_object(PageObject::Curly(CurlyArrow::new(from, to, Default::default())));
    b.frame(vec![]);
    let before = b.editor.molecule.clone();
    b.select(1);
    b.key("Shift+ArrowRight");
    b.frame(vec![]);
    assert!(b.editor.molecule == before);
}

/// A curly arrow free on the page has a cell of its own until an end of it is put on an atom.
#[test]
fn a_curly_arrow_put_on_an_atom_leaves_its_cell() {
    use crate::molecule::{CurlyArrow, CurlyEnd};
    let mut b = Bench::loose(&[3, 3]);
    let points = [[6.0, -1.0], [7.0, -2.0]].map(CurlyEnd::Point);
    let curly = CurlyArrow::new(points[0], points[1], Default::default());
    let id = b.editor.molecule.push_object(PageObject::Curly(curly));
    select_all(&mut b.editor, mid());
    b.editor.selected_objects.insert(id);
    b.editor.add_layout(LayoutKind::Row).unwrap();
    b.frame(vec![]);
    assert_eq!(b.layout().cells.len(), 3);

    b.editor.push_undo();
    let atom = b.s[1][2];
    if let Some(PageObject::Curly(c)) = b.editor.molecule.object_by_id_mut(id) {
        c.from = CurlyEnd::Atom(atom);
    }
    b.frame(vec![]);
    assert_eq!(b.layout().cells.len(), 2);
    let laid = b.editor.molecule.clone();
    for _ in 0..3 {
        // An edit that moves nothing.
        b.editor.push_undo();
        b.editor.molecule.name.push('.');
        b.frame(vec![]);
        for (a, was) in b.editor.molecule.atoms.iter().zip(&laid.atoms) {
            assert_near(a.pos, was.pos);
        }
    }
}

/// What a drag or a key does that the frames undo leaves the whole history as it was: the redo,
/// and the oldest of the steps when there are as many as are kept.
#[test]
fn a_change_undone_by_the_frame_leaves_the_history() {
    let mut b = Bench::row(&[3, 3, 3]);
    for k in 0..60 {
        b.editor.push_undo();
        b.editor.molecule.name = format!("{k}");
        b.frame(vec![]);
    }
    assert_eq!(b.editor.undo_stack.len(), 50, "as many as are kept");
    let all = (b.editor.undo_stack.clone(), b.editor.redo_stack.clone());
    for undone in [0, 2] {
        (0..undone).for_each(|_| assert!(b.editor.undo()));
        b.frame(vec![]);
        let (undo, redo) = (b.editor.undo_stack.clone(), b.editor.redo_stack.clone());
        assert_eq!(redo.len(), undone);
        b.select(1);
        let from = b.at(b.s[1][1]);
        b.drag(from, from + egui::vec2(9.0, 6.0));
        assert!(b.editor.undo_stack == undo && b.editor.redo_stack == redo, "dragged");
        b.select(1);
        for _ in 0..3 {
            b.key("Shift+ArrowLeft");
            b.frame(vec![]);
            assert!(b.editor.undo_stack == undo && b.editor.redo_stack == redo, "pushed");
        }
    }
    assert!(b.editor.redo() && b.editor.redo());
    assert_eq!(b.editor.undo_stack.len(), all.0.len());

    // A change that stays is a step like any other: it clears the redo.
    assert!(b.editor.undo());
    b.frame(vec![]);
    b.editor.push_undo();
    b.editor.molecule.name = "new".into();
    b.frame(vec![]);
    assert!(b.editor.redo_stack.is_empty());
}

/// Undo and redo leave the frame selected as long as it is there.
#[test]
fn a_selected_frame_stays_selected_over_undo() {
    let mut b = Bench::row(&[3, 3]);
    let id = b.layout().id;
    let selected = |b: &Bench| b.editor.selected_layout().map(|f| f.id);
    b.editor.edit_layout(id, |f| f.gap = 4.0);
    assert!(b.editor.undo());
    assert_eq!(selected(&b), Some(id));
    b.frame(vec![]);
    assert!(b.editor.redo());
    assert_eq!(selected(&b), Some(id));
    assert!(b.editor.undo() && b.editor.undo());
    assert_eq!(selected(&b), None, "not made yet");
    assert!(b.editor.redo());
    assert_eq!(selected(&b), None);

    b.editor.edit_layout(id, |f| f.gap = 4.0);
    b.select(0);
    assert!(b.editor.undo());
    assert_eq!(selected(&b), None, "the structure was selected, not the frame");
}

/// A picture is drawn again when anything about it is different, and not for being elsewhere: with
/// a cache in use, every centroid is what it is without one.
#[test]
fn a_changed_picture_is_drawn_again() {
    use crate::config::StyleConfig;
    use crate::molecule::{BondStereo, LayoutCell, RingFill};
    let mut mol = Molecule::default();
    let ids = chain(&mut mol, 5, 0.0, 0.0);
    mol.add_bond(ids[4], ids[2], BondOrder::Single);
    mol.atom_by_id_mut(ids[4]).unwrap().element = "N".into();
    let cells = [LayoutCell { atoms: ids.clone(), objects: vec![] }];
    let mut style = StyleConfig::default();
    let mut cache = super::InkCache::default();
    let mut last = None;
    let mut look = |mol: &Molecule, style: &StyleConfig, redrawn: bool, what: &str| {
        let kept = cache.cells.values().next().map(|(m, _)| m.clone());
        let at = cache.centroids(&mut super::Ruler::new(style), mol, &cells)[0].unwrap();
        let fresh = super::InkCache::default().centroids(&mut super::Ruler::new(style), mol, &cells)[0].unwrap();
        assert!((at[0] - fresh[0]).abs() < 1e-3 && (at[1] - fresh[1]).abs() < 1e-3, "{what}: {at:?}, not {fresh:?}");
        assert_eq!(cache.cells.len(), 1);
        if redrawn {
            assert!(last.is_none_or(|was| was != at), "{what} moves it");
        } else {
            assert!(kept == cache.cells.values().next().map(|(m, _)| m.clone()), "{what}: not drawn again");
        }
        last = Some(at);
    };
    look(&mol, &style, true, "first");
    look(&mol, &style, false, "the same");
    for d in [[3.7, -9.1], [212.3, 77.7], [-250.0, 0.3]] {
        mol.atoms.iter_mut().for_each(|a| a.pos = [a.pos[0] + d[0], a.pos[1] + d[1]]);
        look(&mol, &style, false, "moved");
    }
    let bond = mol.bonds[0].id;
    mol.bond_by_id_mut(bond).unwrap().color = Some([250, 220, 0, 255]);
    look(&mol, &style, true, "a bond's colour");
    mol.bond_by_id_mut(bond).unwrap().width = Some(0.4);
    look(&mol, &style, true, "a bond's width");
    mol.bond_by_id_mut(bond).unwrap().stereo = BondStereo::WedgeUp;
    look(&mol, &style, true, "a wedge");
    mol.atom_by_id_mut(ids[4]).unwrap().color = Some([255, 200, 200, 255]);
    look(&mol, &style, true, "a label's colour");
    mol.atom_by_id_mut(ids[4]).unwrap().label_style.bold = true;
    look(&mol, &style, true, "a label's face");
    mol.ring_fills.push(RingFill { atoms: ids[2..5].to_vec(), color: [0, 0, 255, 255] });
    look(&mol, &style, true, "a ring fill");
    mol.ring_fills[0].color = [200, 200, 255, 255];
    look(&mol, &style, true, "its colour");
    mol.atom_by_id_mut(ids[0]).unwrap().pos[0] -= 0.01;
    look(&mol, &style, true, "an atom moved a little");
    style.bond_width *= 2.0;
    look(&mol, &style, true, "the style's bond width");
    style.label_size *= 1.5;
    look(&mol, &style, true, "the style's label size");
}

/// There is a picture a cell and no more, and none when the frame is gone.
#[test]
fn pictures_of_cells_that_are_gone_are_forgotten() {
    let mut b = Bench::row(&[3, 4, 3]);
    let id = b.layout().id;
    b.editor.edit_layout(id, |f| f.spacing_x = Spacing::Visual);
    assert_eq!(b.editor.ink.cells.len(), 3);
    for k in 0..4 {
        b.editor.edit_layout(id, |f| f.gap = 3.0 + k as f32);
        assert_eq!(b.editor.ink.cells.len(), 3);
    }
    b.select(1);
    assert!(b.editor.delete_selection());
    b.frame(vec![]);
    assert_eq!(b.editor.ink.cells.len(), 2);
    b.editor.remove_layout(id);
    b.frame(vec![]);
    assert!(b.editor.ink.cells.is_empty());
}

/// With a frame selected, what is given to the selected structures goes to those in it, not to
/// every structure as with nothing selected.
#[test]
fn a_selected_frame_is_formatted_alone() {
    let mut b = Bench::loose(&[3, 3, 3]);
    b.select(0);
    b.editor.selected_atoms.extend(b.s[1].clone());
    let id = b.editor.add_layout(LayoutKind::Row).unwrap();
    assert_eq!(b.editor.selected_layout().map(|f| f.id), Some(id));
    let inside: HashSet<u32> = b.s[..2].concat().into_iter().collect();
    assert_eq!(b.editor.styled_atoms(), inside);
    assert!(b.editor.set_shadow(Some(Default::default())));
    assert!(b.editor.molecule.atoms.iter().all(|a| a.shadow.is_some() == inside.contains(&a.id)));
}

/// Three reactions, one to a row: two reactants, an arrow and the product, each a chain.
const REACTIONS: &str = "ABaP/CDbQ/EFcR";

impl Bench {
    /// A grid of twelve chains of two or three atoms, by rows as [`REACTIONS`] has them, and one
    /// more chain, X, that is in no frame.
    fn grid(mode: GridMode) -> Self {
        let mut editor = ChemStructEditor { tool: Tool::Select, ..Default::default() };
        let s: Vec<Vec<u32>> = (0..12)
            .map(|k| {
                chain(
                    &mut editor.molecule,
                    2 + usize::from(k % 5 == 1),
                    -7.0 + 3.6 * (k % 4) as f32,
                    -4.0 + 2.0 * (k / 4) as f32,
                )
            })
            .collect();
        let mut b = Self { ctx: egui::Context::default(), editor, s };
        select_all(&mut b.editor, mid());
        let id = b.editor.add_layout(LayoutKind::Grid).unwrap();
        b.editor.edit_layout(id, |f| (f.columns, f.grid_mode, f.gap) = (4, mode, 1.0));
        let x = chain(&mut b.editor.molecule, 2, -6.0, 5.5);
        b.s.push(x);
        b.editor.undo_stack.clear();
        b.frame(vec![]);
        b.frame(vec![]);
        assert_eq!(b.rows(), REACTIONS);
        b
    }

    fn name(&self, atom: u32) -> char {
        let k = self.s.iter().position(|s| s.contains(&atom)).unwrap();
        "ABaPCDbQEFcRX".chars().nth(k).unwrap()
    }

    /// The grid's rows, a point for a blank slot.
    fn rows(&self) -> String {
        let name = |c: &LayoutCell| c.atoms.first().map_or('.', |&a| self.name(a));
        let row = |r: &[LayoutCell]| r.iter().map(name).collect::<String>().trim_end_matches('.').to_owned();
        self.layout().cells.chunks(self.layout().columns as usize).map(row).collect::<Vec<_>>().join("/")
    }

    /// Where chain `c` is on the screen.
    fn spot(&self, c: char) -> egui::Rect {
        let of = "ABaPCDbQEFcRX".find(c).unwrap();
        egui::Rect::from_points(&self.s[of].iter().map(|&a| self.at(a)).collect::<Vec<_>>())
    }

    /// Drag chain `c`, all of it, so that the pointer is let go at `to`.
    fn drop_at(&mut self, c: char, to: Pos2) {
        let of = "ABaPCDbQEFcRX".find(c).unwrap();
        self.select(of);
        let from = self.at(self.s[of][0]);
        self.drag(from, to);
    }

    /// Nothing overlaps, and laying out anew moves nothing.
    #[track_caller]
    fn assert_settled(&mut self) {
        let is = self.editor.molecule.clone();
        self.editor.edit_layout(is.layouts[0].id, |_| ());
        assert!(self.editor.molecule == is, "it was laid out");
        let rects: Vec<egui::Rect> =
            is.layouts[0].cells.iter().filter(|c| !c.is_empty()).map(|c| self.spot(self.name(c.atoms[0]))).collect();
        for (k, a) in rects.iter().enumerate() {
            assert!(rects[k + 1..].iter().all(|b| !a.intersects(*b)));
        }
    }
}

/// X dropped at each end of the grid, from a little outside, and between any two of its cells or
/// rows: the other lines are as they were, in one undo step.
#[test]
fn dropped_into_a_grid_no_other_line_moves() {
    use GridMode::{Both, Columns, Rows};
    for mode in GridMode::ALL {
        let start = Bench::grid(mode);
        let frame = start.editor.layout_rect(start.layout().id, mid()).unwrap();
        let mean = |a: f32, b: f32| (a + b) * 0.5;
        let [a, b, p, d, q, e, r] = ['A', 'B', 'P', 'D', 'Q', 'E', 'R'].map(|c| start.spot(c));
        let out = 14.0;
        let mut cases = vec![
            // Outside each corner and side.
            (Pos2::new(frame.left() - out, d.center().y), ["ABaP/XCDbQ/EFcR", ".ABaP/XCDbQ/.EFcR"]),
            (Pos2::new(frame.right() + out, d.center().y), ["ABaP/CDbQX/EFcR", "ABaP/CDbQX/EFcR"]),
            (Pos2::new(frame.right() + out, p.center().y), ["ABaPX/CDbQ/EFcR", "ABaPX/CDbQ/EFcR"]),
            (Pos2::new(p.center().x, frame.top() - out), ["...X/ABaP/CDbQ/EFcR", "ABaX/CDbP/EFcQ/...R"]),
            (Pos2::new(a.center().x, frame.top() - out), ["X/ABaP/CDbQ/EFcR", "XBaP/ADbQ/CFcR/E"]),
            (Pos2::new(a.center().x, frame.bottom() + out), ["ABaP/CDbQ/EFcR/X", "ABaP/CDbQ/EFcR/X"]),
            (Pos2::new(r.center().x, frame.bottom() + out), ["ABaP/CDbQ/EFcR/...X", "ABaP/CDbQ/EFcR/...X"]),
        ];
        if mode != Columns {
            // Between two cells of a row.
            cases.push((Pos2::new(mean(a.right(), b.left()), a.center().y), ["AXBaP/CDbQ/EFcR", ""]));
            cases.push((Pos2::new(mean(d.right(), start.spot('b').left()), d.center().y), ["ABaP/CDXbQ/EFcR", ""]));
            // Between two rows.
            cases.push((Pos2::new(d.center().x, mean(b.bottom(), d.top())), ["ABaP/.X/CDbQ/EFcR", ""]));
        } else {
            // Between two cells of a column, and two columns.
            cases.push((Pos2::new(d.center().x, mean(b.bottom(), d.top())), ["", "ABaP/CXbQ/EDcR/.F"]));
            cases.push((Pos2::new(q.center().x, mean(q.bottom(), r.top())), ["", "ABaP/CDbQ/EFcX/...R"]));
            cases.push((Pos2::new(mean(a.right(), b.left()), e.center().y), ["", "A.BaP/C.DbQ/EXFcR"]));
        }
        for (to, want) in cases {
            let want = match mode {
                Rows | Both => want[0],
                Columns => want[1],
            };
            let mut b = Bench::grid(mode);
            let before = b.editor.molecule.clone();
            b.drop_at('X', to);
            assert_eq!(b.rows(), want, "{mode:?} at {to:?}");
            assert_eq!(b.layout().columns as usize, want.split('/').map(str::len).max().unwrap(), "{mode:?} {want}");
            assert_eq!(b.editor.undo_stack.len(), 1);
            b.assert_settled();
            b.assert_one_step(&before);
        }
    }
}

/// The mark shows which it will be: across the row, along the whole grid, or round the blank slot.
#[test]
fn the_mark_shows_what_a_drop_in_a_grid_does() {
    let mut b = Bench::grid(GridMode::Both);
    b.select(5);
    b.key("Delete");
    b.frame(vec![]);
    assert_eq!(b.rows(), "ABaP/C.bQ/EFcR");
    b.select(12);
    let from = b.spot('X').left_top();
    let (a, c) = (b.spot('A'), b.spot('C'));
    let frame = b.editor.layout_rect(b.layout().id, mid()).unwrap();
    let mark = |b: &mut Bench, to: Pos2| {
        b.frame(vec![egui::Event::PointerMoved(to)]);
        b.editor.layout_drop_mark()
    };
    b.pull(from, from + egui::vec2(10.0, 0.0));
    assert_eq!(mark(&mut b, from + egui::vec2(10.0, 0.0)), None);
    let Some(DropMark::Line([p, q])) = mark(&mut b, Pos2::new(frame.right() + 10.0, a.center().y)) else { panic!() };
    assert!(p[0] == q[0] && (q[1] - p[1]) < 2.5);
    let between = Pos2::new(c.center().x, (a.bottom() + c.top()) * 0.5);
    let Some(DropMark::Line([p, q])) = mark(&mut b, between) else { panic!() };
    assert!(p[1] == q[1] && q[0] - p[0] > 8.0);
    let blank = Pos2::new(b.spot('B').center().x, c.center().y);
    let Some(DropMark::Slot(slot)) = mark(&mut b, blank) else { panic!() };
    assert!(slot.min[0] < slot.max[0]);
    let others: Vec<[f32; 2]> = b.s[..12].iter().enumerate().filter(|s| s.0 != 5).map(|s| b.pos(s.1[0])).collect();
    b.button(blank, false);
    b.frame(vec![]);
    assert_eq!(b.rows(), "ABaP/CXbQ/EFcR");
    for (k, was) in (0..12).filter(|&k| k != 5).zip(others) {
        assert_near(b.pos(b.s[k][0]), was);
    }
}

#[test]
fn taken_out_of_a_grid_and_moved_within_it() {
    for mode in GridMode::ALL {
        let both = mode == GridMode::Both;
        // Dragged out, and deleted: a blank, or its line closed up.
        let without_d = match mode {
            GridMode::Both => "ABaP/C.bQ/EFcR",
            GridMode::Rows => "ABaP/CbQ/EFcR",
            GridMode::Columns => "ABaP/CFbQ/E.cR",
        };
        let mut b = Bench::grid(mode);
        let before = b.editor.molecule.clone();
        b.drop_at('D', Pos2::new(CANVAS.right() - 40.0, CANVAS.bottom() - 40.0));
        assert_eq!(b.rows(), without_d, "{mode:?}");
        b.assert_settled();
        b.assert_one_step(&before);
        let mut b = Bench::grid(mode);
        b.select(5);
        b.key("Delete");
        b.frame(vec![]);
        assert_eq!(b.rows(), without_d, "{mode:?}");
        b.assert_settled();
        b.assert_one_step(&before);
        if both {
            assert!((b.spot('F').center().x - b.spot('B').center().x).abs() < 20.0, "in register");
        }

        // To the right end of the first row.
        let mut b = Bench::grid(mode);
        let frame = b.editor.layout_rect(b.layout().id, mid()).unwrap();
        b.drop_at('D', Pos2::new(frame.right() + 14.0, b.spot('A').center().y));
        let want = match mode {
            GridMode::Both => "ABaPD/C.bQ/EFcR",
            GridMode::Rows => "ABaPD/CbQ/EFcR",
            GridMode::Columns => "ABaPD/CFbQ/E.cR",
        };
        assert_eq!(b.rows(), want, "{mode:?}");
        b.assert_settled();
        b.assert_one_step(&before);

        // A little within its place, and not at all.
        let mut b = Bench::grid(mode);
        for c in ['A', 'D', 'R'] {
            for (x, y) in [(9.0, 5.0), (-12.0, -12.0), (3.0, 13.0), (13.0, -3.0)] {
                let from = b.at(b.s["ABaPCDbQEFcRX".find(c).unwrap()][0]);
                b.drop_at(c, from + egui::vec2(x, y));
                assert!(b.editor.molecule == before, "{mode:?} {c} by {x}, {y}");
            }
        }
        assert!(b.editor.undo_stack.is_empty());
    }
}

/// In a last row with blanks after its cells, what is dragged goes into the slot that is shown.
#[test]
fn moved_onto_a_blank_after_the_last_cell_of_a_grid() {
    let cases = [('F', 'c', "E.F"), ('F', 'R', "E..F"), ('E', 'c', ".FE"), ('E', 'R', ".F.E")];
    for (what, column, want) in cases {
        let mut b = Bench::grid(GridMode::Both);
        // The columns of the third and fourth, by the row above.
        let to = |b: &Bench| {
            let above = if column == 'c' { 'b' } else { 'Q' };
            Pos2::new(b.spot(above).center().x, b.spot('E').center().y)
        };
        b.editor.selected_atoms = [10, 11].iter().flat_map(|&k| b.s[k].clone()).collect();
        b.key("Delete");
        b.frame(vec![]);
        assert_eq!(b.rows(), "ABaP/CDbQ/EF");
        let before = b.editor.molecule.clone();
        let of = "ABaPCDbQEFcRX".find(what).unwrap();
        b.select(of);
        let (from, to) = (b.at(b.s[of][0]), to(&b));
        b.pull(from, to);
        let Some(DropMark::Slot(slot)) = b.editor.layout_drop_mark() else { panic!("{what} to {column}") };
        b.button(to, false);
        b.frame(vec![]);
        assert_eq!(b.rows(), format!("ABaP/CDbQ/{want}"), "{what} to {column}");
        let x = b.spot(what).center().x;
        let shown = [slot.min, slot.max].map(|p| b.editor.mol_to_screen(p, mid()).x);
        assert!((shown[0] - 1.0..=shown[1] + 1.0).contains(&x), "{x} in {shown:?}");
        b.assert_settled();
        b.assert_one_step(&before);
    }
}

/// Undo and redo during a drag give it up: what it had done so far is in no step.
#[test]
fn undone_or_redone_in_mid_drag_a_grid_is_as_it_was() {
    let mut b = Bench::grid(GridMode::Both);
    let first = b.editor.molecule.clone();
    b.select(12);
    b.key("Delete");
    b.frame(vec![]);
    let second = b.editor.molecule.clone();
    let pull = |b: &mut Bench| {
        b.select(5);
        let from = b.at(b.s[5][0]);
        b.pull(from, from + egui::vec2(120.0, 60.0));
        from
    };
    let from = pull(&mut b);
    assert!(b.editor.undo());
    b.button(from, false);
    b.frame(vec![]);
    assert!(b.editor.molecule == first);
    assert!(b.editor.redo_stack.back() == Some(&second), "the drag is in no step");
    let from = pull(&mut b);
    assert!(b.editor.redo());
    b.button(from, false);
    b.frame(vec![]);
    assert!(b.editor.molecule == second);
    assert!(b.editor.undo_stack.back() == Some(&first), "the drag is in no step");
}

/// A structure cut in two: the new piece is after it in its line, and no other line moves.
#[test]
fn a_structure_of_a_grid_cut_in_two() {
    for mode in GridMode::ALL {
        let mut b = Bench::grid(mode);
        let before = b.editor.molecule.clone();
        // B is three atoms: without the middle one, two.
        b.editor.selected_atoms = [b.s[1][1]].into();
        b.key("Delete");
        b.frame(vec![]);
        let want = if mode == GridMode::Columns { "ABaP/CBbQ/EDcR/.F" } else { "ABBaP/CDbQ/EFcR" };
        assert_eq!(b.rows(), want, "{mode:?}");
        b.assert_one_step(&before);
    }
}

/// What the panel does to a grid with blank slots, saved and opened, and copied.
#[test]
fn a_grid_with_blanks_is_set_saved_and_copied() {
    let mut b = Bench::grid(GridMode::Both);
    let id = b.layout().id;
    b.drop_at('X', Pos2::new(b.spot('P').center().x, b.editor.layout_rect(id, mid()).unwrap().bottom() + 14.0));
    assert_eq!(b.rows(), "ABaP/CDbQ/EFcR/...X");
    let with_blanks = b.editor.molecule.clone();

    let json = serde_json::to_string(&with_blanks).unwrap();
    assert!(serde_json::from_str::<Molecule>(&json).unwrap() == with_blanks);
    let all: HashSet<u32> = with_blanks.atoms.iter().map(|a| a.id).collect();
    let mut pasted = Molecule::default();
    pasted.insert(&with_blanks.part(&all, &HashSet::new()), [3.0, 0.0]);
    let slots = |m: &Molecule| m.layouts[0].cells.iter().map(|c| c.atoms.len()).collect::<Vec<_>>();
    assert_eq!((slots(&pasted), pasted.layouts[0].columns), (slots(&with_blanks), 4));

    for mode in [GridMode::Rows, GridMode::Columns, GridMode::Both] {
        b.editor.edit_layout(id, |f| f.grid_mode = mode);
        assert_eq!(b.rows(), "ABaP/CDbQ/EFcR/...X", "{mode:?}");
        b.assert_settled();
    }
    // Laid out three times over, but for rounding as it was.
    let with_blanks = b.editor.molecule.clone();
    b.editor.edit_layout(id, |f| f.columns = 5);
    assert_eq!(b.rows(), "ABaPC/DbQEF/cRX");
    b.assert_one_step(&with_blanks);
    assert!(b.editor.undo());
    b.editor.edit_layout(id, |f| f.kind = LayoutKind::Row);
    assert!(b.layout().cells.iter().all(|c| !c.is_empty()));
    assert_eq!(b.order().iter().map(|&a| b.name(a)).collect::<String>(), "ABaPCDbQEFcRX");
    b.assert_one_step(&with_blanks);
    b.editor.edit_layout(id, |f| f.kind = LayoutKind::Grid);
    assert_eq!(b.rows(), "ABaP/CDbQ/EFcR/X", "wrapped at its columns");
}
