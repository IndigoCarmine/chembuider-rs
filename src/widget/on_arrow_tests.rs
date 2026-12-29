//! What is placed over and under an arrow: by a drag, by a command and as conditions typed there; how
//! far off it is, and that it stays so.

use super::ChemStructEditor;
use super::layout::Ruler;
use super::on_arrow::NotPlaced;
use crate::molecule::on_arrow::DEFAULT_ARROW_GAP;
use crate::molecule::page::PageText;
use crate::molecule::reaction_cleanup::Bounds;
use crate::molecule::{
    ArrowKind, ArrowShape, ArrowSide, BondOrder, LayoutKind, Molecule, OnArrow, PageObject, PageShape, ShapeKind,
    SymbolKind, TextAlign,
};
use crate::testkit::{CANVAS, chord, run_frame, run_frame_with_modifiers};
use crate::widget::Tool;
use ArrowSide::{Above, Below};
use egui::Pos2;
use std::collections::HashSet;

/// A point in molecule units: a bond of 1.5 is 14.4 pt.
const PT: f32 = 1.5 / 14.4;
/// Give or take, in points.
const NEAR: f32 = 0.05;

struct Bench {
    ctx: egui::Context,
    e: ChemStructEditor,
    arrow: u32,
}

impl Bench {
    /// A chain, an arrow from `tail` to `head` and another chain.
    fn new(tail: [f32; 2], head: [f32; 2]) -> Self {
        let mut e = ChemStructEditor { tool: Tool::Select, zoom: 0.6, ..Default::default() };
        let u = [head[0] - tail[0], head[1] - tail[1]];
        let long = u[0].hypot(u[1]);
        let beside = |p: [f32; 2], by: f32| [p[0] + u[0] / long * by - 0.65, p[1] + u[1] / long * by];
        chain(&mut e.molecule, 2, beside(tail, -3.0));
        let arrow = e.molecule.add_arrow(tail, head, ArrowKind::Reaction);
        chain(&mut e.molecule, 2, beside(head, 3.0));
        let mut b = Self { ctx: egui::Context::default(), e, arrow };
        b.frame(vec![]);
        b
    }

    fn frame(&mut self, events: Vec<egui::Event>) {
        run_frame(&self.ctx, CANVAS, &mut self.e, events);
    }

    fn key(&mut self, spec: &str) {
        let (events, modifiers) = chord(spec);
        run_frame_with_modifiers(&self.ctx, CANVAS, &mut self.e, events, modifiers);
        self.frame(vec![]);
    }

    fn at(&self, p: [f32; 2]) -> Pos2 {
        self.e.mol_to_screen(p, CANVAS.center())
    }

    fn button(&mut self, pos: Pos2, pressed: bool) {
        let button = egui::PointerButton::Primary;
        self.frame(vec![egui::Event::PointerButton { pos, button, pressed, modifiers: Default::default() }]);
    }

    /// Press at `from` and move to `to`, both of the drawing, the button still down.
    fn pull(&mut self, from: [f32; 2], to: [f32; 2]) {
        let (from, to) = (self.at(from), self.at(to));
        self.frame(vec![egui::Event::PointerMoved(from)]);
        self.frame(vec![egui::Event::PointerMoved(from)]);
        self.button(from, true);
        for k in 1..=8 {
            self.frame(vec![egui::Event::PointerMoved(from + (to - from) * (k as f32 / 8.0))]);
        }
    }

    fn drag(&mut self, from: [f32; 2], to: [f32; 2]) {
        self.pull(from, to);
        let to = self.at(to);
        self.button(to, false);
        self.frame(vec![]);
    }

    fn shaft(&self) -> ([f32; 2], [f32; 2]) {
        let object = self.e.molecule.object_by_id(self.arrow).unwrap();
        let a = crate::molecule::on_arrow::straight(object).unwrap();
        (a.tail, a.head)
    }

    fn room(&self, id: u32) -> Bounds {
        let m = &self.e.molecule;
        let extents = Ruler::new(&self.e.config.style).measure(m);
        if m.atom_by_id(id).is_none() {
            return extents.objects[&id];
        }
        let own = m.structures().into_iter().find(|s| s.contains(&id)).unwrap();
        let points = own.iter().filter_map(|&a| m.atom_by_id(a)).map(|a| Bounds::new(a.pos, a.pos));
        points.chain(own.iter().filter_map(|a| extents.atoms.get(a).copied())).reduce(Bounds::union).unwrap()
    }

    /// The room of `id` as it is to the arrow: how far its middle is from the middle of the shaft along
    /// it, and from where to where it is out of it on `side`, all in points.
    fn stands(&self, id: u32, side: ArrowSide) -> [f32; 3] {
        let (tail, head) = self.shaft();
        let b = self.room(id);
        let long = (head[0] - tail[0]).hypot(head[1] - tail[1]);
        let u = [(head[0] - tail[0]) / long, (head[1] - tail[1]) / long];
        let mut n = [u[1], -u[0]];
        let up = if n[1].abs() > 1e-3 { n[1] < 0.0 } else { n[0] < 0.0 };
        if up != (side == Above) {
            n = n.map(|v| -v);
        }
        let from = |p: [f32; 2], n: [f32; 2]| {
            (p[0] - (tail[0] + head[0]) / 2.0) * n[0] + (p[1] - (tail[1] + head[1]) / 2.0) * n[1]
        };
        let corners = [b.min, [b.max[0], b.min[1]], b.max, [b.min[0], b.max[1]]].map(|c| from(c, n));
        let (lo, hi) = corners.iter().fold((f32::MAX, f32::MIN), |(lo, hi), v| (lo.min(*v), hi.max(*v)));
        [from(b.center(), u) / PT, lo / PT, hi / PT]
    }

    /// `ids` are on `side` one after the other, `gap` points clear.
    #[track_caller]
    fn assert_placed(&self, ids: &[u32], side: ArrowSide, gap: f32) {
        let mut from = 0.0;
        for &id in ids {
            let [along, lo, hi] = self.stands(id, side);
            assert!(along.abs() < NEAR, "{id}: in the middle, not {along} pt off it");
            assert!((lo - from - gap).abs() < NEAR, "{id}: {gap} pt from {from}, not {lo}");
            from = hi;
        }
        let on: Vec<u32> = self.on(side);
        assert_eq!(on.len(), ids.len());
    }

    fn on(&self, side: ArrowSide) -> Vec<u32> {
        let on = self.e.molecule.on_arrow(self.arrow).filter(|on| on.side == side);
        on.map(|on| *on.what.atoms.first().unwrap_or_else(|| &on.what.objects[0])).collect()
    }

    fn select(&mut self, ids: &[u32]) {
        let m = &self.e.molecule;
        let (atoms, objects): (Vec<u32>, Vec<u32>) = ids.iter().partition(|id| m.atom_by_id(**id).is_some());
        self.e.selected_atoms =
            m.structures().into_iter().filter(|s| s.iter().any(|a| atoms.contains(a))).flatten().collect();
        self.e.selected_objects = objects.into_iter().collect();
        self.e.selected_bonds = HashSet::new();
    }
}

fn chain(mol: &mut Molecule, n: usize, at: [f32; 2]) -> u32 {
    let ids: Vec<u32> =
        (0..n).map(|k| mol.add_atom("C".into(), [at[0] + 1.3 * k as f32, at[1] + 0.75 * (k % 2) as f32], 0)).collect();
    ids.windows(2).for_each(|w| _ = mol.add_bond(w[0], w[1], BondOrder::Single));
    ids[0]
}

fn text(mol: &mut Molecule, s: &str, pos: [f32; 2]) -> u32 {
    let align = TextAlign::Center;
    mol.push_object(PageObject::Text(PageText { id: 0, pos, text: s.into(), align, source: None, color: None }))
}

const LEVEL: [[f32; 2]; 2] = [[-2.5, 0.0], [2.5, 0.0]];

/// Let go over an arrow or under it, a text, a drawn label and a structure are put in its middle, 5 pt
/// clear of it, as one undo step; what is let go there next goes further out, or nearer in. Dragged
/// away they are off it.
#[test]
fn a_drag_places_things_on_an_arrow() {
    let mut b = Bench::new(LEVEL[0], LEVEL[1]);
    let et = text(&mut b.e.molecule, "EtOH", [1.0, -5.0]);
    let label = b.e.molecule.add_atom("NEt3".into(), [-4.0, 5.0], 0);
    let long = chain(&mut b.e.molecule, 5, [-2.0, 6.5]);
    b.frame(vec![]);
    let before = b.e.molecule.clone();

    let grab = b.room(et).center();
    b.pull(grab, [0.7, -1.2]);
    let shown = b.e.layout_drop_mark();
    let Some(crate::molecule::layout::DropMark::Slot(shown)) = shown else {
        panic!("where it goes is shown: {shown:?}")
    };
    let to = b.at([0.7, -1.2]);
    b.button(to, false);
    b.frame(vec![]);
    b.assert_placed(&[et], Above, DEFAULT_ARROW_GAP);
    let room = b.room(et);
    assert!((0..2).all(|k| (room.min[k] - shown.min[k]).abs() < 0.01 && (room.max[k] - shown.max[k]).abs() < 0.01));
    assert_eq!(b.e.undo_stack.len(), 1);
    assert!(b.e.undo());
    b.frame(vec![]);
    assert_eq!(b.e.molecule, before, "undone at one step");
    assert!(b.e.redo());
    b.frame(vec![]);
    b.assert_placed(&[et], Above, DEFAULT_ARROW_GAP);

    b.drag([-4.0, 5.0], [-0.5, 1.0]);
    b.assert_placed(&[label], Below, DEFAULT_ARROW_GAP);
    // The whole chain, held by an atom, above the text there.
    b.select(&[long]);
    b.drag([-2.0, 6.5], [-2.3, -2.4]);
    b.assert_placed(&[et, long], Above, DEFAULT_ARROW_GAP);
    // The text over the chain.
    let grab = b.room(et).center();
    b.e.selected_atoms.clear();
    b.drag(grab, [0.0, -3.4]);
    b.assert_placed(&[long, et], Above, DEFAULT_ARROW_GAP);
    b.assert_placed(&[label], Below, DEFAULT_ARROW_GAP);

    // From one side to the other, and away.
    let grab = b.room(et).center();
    b.drag(grab, [0.3, 2.4]);
    b.assert_placed(&[label, et], Below, DEFAULT_ARROW_GAP);
    let grab = b.room(label).center();
    b.drag(grab, [0.0, 6.5]);
    b.assert_placed(&[et], Below, DEFAULT_ARROW_GAP);
    assert!((b.room(label).center()[1] - 6.5).abs() < 0.1, "it is where it was let go");
}

/// Beside the ends of an arrow, or far over it, nothing is taken.
#[test]
fn what_is_beside_or_far_from_an_arrow_is_left_there() {
    for to in [[-3.2, -0.3], [3.2, 0.2], [0.0, -3.5], [0.0, 3.5]] {
        let mut b = Bench::new(LEVEL[0], LEVEL[1]);
        let et = text(&mut b.e.molecule, "EtOH", [0.0, -6.0]);
        b.frame(vec![]);
        let grab = b.room(et).center();
        b.pull(grab, to);
        assert_eq!(b.e.layout_drop_mark(), None, "{to:?}");
        let at = b.at(to);
        b.button(at, false);
        b.frame(vec![]);
        let c = b.room(et).center();
        assert!((c[0] - to[0]).abs() < 0.05 && (c[1] - to[1]).abs() < 0.05, "{to:?}: {c:?}");
        assert!(b.e.molecule.on_arrows.is_empty());
        // Passing by on the way is nothing either.
        b.drag(to, [0.5, -1.0]);
        assert_eq!(b.on(Above), [et]);
        b.pull(b.room(et).center(), [0.0, -5.0]);
        assert_eq!(b.e.layout_drop_mark(), None);
    }
}

/// What is on both sides of the arrow, moved together, is not put on it, though its middle is there.
#[test]
fn a_whole_reaction_moved_is_not_put_on_its_arrow() {
    let mut b = Bench::new(LEVEL[0], LEVEL[1]);
    b.e.selected_atoms = b.e.molecule.atoms.iter().map(|a| a.id).collect();
    let from = b.e.molecule.atoms[0].pos;
    b.drag(from, [from[0] + 0.3, from[1] - 1.0]);
    assert!(b.e.molecule.on_arrows.is_empty());
    assert_eq!(b.e.undo_stack.len(), 1);
}

/// The commands, on slanted and upright arrows and arrows of other kinds: exactly the points asked for,
/// in the order they lie in.
#[test]
fn the_commands_place_a_stack_on_any_straight_arrow() {
    let sq = 3.0 / 2.0_f32.sqrt();
    let ways = [[3.0, 0.0], [-3.0, 0.0], [0.0, 3.0], [0.0, -3.0], [sq, sq], [sq, -sq], [-sq, sq], [2.9, 0.77]];
    for h in ways {
        for gap in [4.0, 5.0, 12.5] {
            let mut b = Bench::new(h.map(|v| -v), h);
            b.e.arrow_gap = gap;
            // One on either side of it.
            let (far, near) = ([-h[1], h[0]].map(|v| v * -2.0), [-h[1], h[0]].map(|v| v * 1.8));
            let (x, y) = (text(&mut b.e.molecule, "reflux, 12 h", far), chain(&mut b.e.molecule, 3, near));
            b.frame(vec![]);
            for side in [Above, Below] {
                b.select(&[x, y]);
                assert_eq!(b.e.place_on_arrow(side), Ok(2), "{h:?}");
                b.frame(vec![]);
                let on = b.on(side);
                assert_eq!(on.iter().collect::<HashSet<_>>(), [x, y].iter().collect(), "{h:?}");
                b.assert_placed(&on, side, gap);
            }
            assert_eq!(b.e.undo_stack.len(), 2, "{h:?}");
            assert!(b.e.is_on_arrow() && b.e.take_off_arrow());
            assert!(!b.e.is_on_arrow() && !b.e.take_off_arrow());
        }
    }

    for shape in ArrowShape::ALL.into_iter().filter(|s| *s != ArrowShape::Arc) {
        let mut b = Bench::new([-2.5, 4.0], [2.5, 4.0]);
        let arrow = PageShape::new(ShapeKind::Arrow(shape), [-2.5, 0.0], [2.5, 0.0], &b.e.molecule);
        b.arrow = b.e.molecule.push_object(PageObject::Shape(arrow));
        let x = text(&mut b.e.molecule, "heat", [0.0, -3.0]);
        b.select(&[x]);
        assert_eq!(b.e.place_on_arrow(Above), Err(NotPlaced::NoArrow), "one of two");
        b.select(&[x, b.arrow]);
        assert_eq!(b.e.place_on_arrow(Above), Ok(1), "{shape:?}");
        let ([along, lo, _], wide) = (b.stands(x, Above), b.stands(b.arrow, Above)[2]);
        let gap = DEFAULT_ARROW_GAP;
        let clear = (lo - gap).abs() < NEAR || (gap < wide + NEAR && (lo - wide - gap).abs() < 0.3);
        assert!(along.abs() < NEAR && clear && lo > wide - NEAR, "{shape:?}: {lo}, the arrow {wide}");
    }
}

/// A gap less than the head reaches out is counted from the head, for what is as long as to touch it.
#[test]
fn a_small_gap_keeps_clear_of_the_head() {
    let mut b = Bench::new(LEVEL[0], LEVEL[1]);
    b.e.arrow_gap = 2.0;
    let (short, long) = (text(&mut b.e.molecule, "x", [0.0, -3.0]), chain(&mut b.e.molecule, 5, [-2.6, 3.0]));
    b.select(&[short]);
    b.e.place_on_arrow(Above).unwrap();
    b.assert_placed(&[short], Above, 2.0);
    b.select(&[long]);
    b.e.place_on_arrow(Below).unwrap();
    let (lo, head) = (b.stands(long, Below)[1], b.stands(b.arrow, Below)[2]);
    assert!(head > 2.0 && (lo - head - 2.0).abs() < NEAR, "{lo}, head {head}");
}

/// They stay on the arrow that is moved, made longer, turned or put upright, as they change and as it
/// is cleaned up; and Escape in the middle of it puts all back.
#[test]
fn it_stays_so_whatever_changes() {
    let mut b = Bench::new(LEVEL[0], LEVEL[1]);
    let et = text(&mut b.e.molecule, "EtOH", [0.0, -5.0]);
    let x = chain(&mut b.e.molecule, 3, [-1.0, 5.0]);
    let sy = PageShape::new(ShapeKind::Symbol(SymbolKind::CirclePlus), [0.0, 7.0], [0.0, 7.0], &b.e.molecule);
    let sy = b.e.molecule.push_object(PageObject::Shape(sy));
    b.select(&[et]);
    b.e.place_on_arrow(Above).unwrap();
    b.select(&[x, sy]);
    b.e.place_on_arrow(Below).unwrap();
    b.frame(vec![]);
    let check = |b: &Bench, what: &str| {
        println!("{what}");
        b.assert_placed(&[et], Above, DEFAULT_ARROW_GAP);
        b.assert_placed(&[x, sy], Below, DEFAULT_ARROW_GAP);
    };
    check(&b, "placed");
    b.select(&[]);

    b.pull([-1.5, 0.0], [-1.0, -2.0]);
    check(&b, "along with the arrow");
    b.key("Escape");
    check(&b, "given up");
    assert_eq!(b.shaft().0, LEVEL[0]);
    let at = b.at([-1.0, -2.0]);
    b.button(at, false);
    b.drag([-1.5, 0.0], [-1.0, -2.0]);
    check(&b, "moved");

    for to in [[5.0, -2.0], [2.0, 2.0], [0.0, 4.0]] {
        b.select(&[b.arrow]);
        let head = b.shaft().1;
        b.pull(head, to);
        check(&b, "while its end is dragged");
        let at = b.at(to);
        b.button(at, false);
        b.frame(vec![]);
        check(&b, "its end dragged");
        assert_ne!(b.shaft().1, head);
    }

    b.e.push_undo();
    let Some(PageObject::Text(t)) = b.e.molecule.object_by_id_mut(et) else { panic!() };
    t.text = "EtOH\nreflux".into();
    b.frame(vec![]);
    check(&b, "a line more");
    b.e.push_undo();
    let atom = b.e.molecule.add_atom("Br".into(), [0.0, 9.0], 0);
    b.e.molecule.add_bond(x, atom, BondOrder::Single);
    b.frame(vec![]);
    check(&b, "an atom more");
    assert!(b.e.undo() && b.e.redo());
    b.frame(vec![]);
    check(&b, "undone and done");

    b.e.cleanup_reaction();
    b.frame(vec![]);
    check(&b, "cleaned up");
    let once = b.e.molecule.clone();
    b.e.cleanup_reaction();
    b.frame(vec![]);
    check(&b, "again");
    let moved = |a: &Molecule, b: &Molecule| {
        a.atoms
            .iter()
            .zip(&b.atoms)
            .any(|(a, b)| (a.pos[0] - b.pos[0]).abs() > 0.02 || (a.pos[1] - b.pos[1]).abs() > 0.02)
    };
    assert!(!moved(&once, &b.e.molecule), "once is enough");

    assert!(b.e.set_arrow_gap(9.0));
    b.assert_placed(&[et], Above, 9.0);
    b.assert_placed(&[x, sy], Below, 9.0);
    assert!(!b.e.set_arrow_gap(9.0) && b.e.undo());
    b.frame(vec![]);
    check(&b, "the gap undone");

    // What is deleted leaves its place; the arrow deleted leaves them where they are.
    b.select(&[x]);
    b.e.delete_selection();
    b.frame(vec![]);
    b.assert_placed(&[sy], Below, DEFAULT_ARROW_GAP);
    let was = b.room(et);
    b.select(&[b.arrow]);
    b.e.delete_selection();
    b.frame(vec![]);
    assert!(b.e.molecule.on_arrows.is_empty());
    assert_eq!(b.room(et), was);
}

/// Saved and read, copied and pasted, they are on the arrow still. A drawing with nothing there says
/// nothing of it, and what a file says that does not hold is left out.
#[test]
fn it_is_saved_and_copied() {
    let mut b = Bench::new(LEVEL[0], LEVEL[1]);
    let plain = serde_json::to_string(&b.e.molecule).unwrap();
    assert!(!plain.contains("on_arrow"));
    let (et, x) = (text(&mut b.e.molecule, "EtOH", [0.0, -5.0]), chain(&mut b.e.molecule, 3, [-1.0, 5.0]));
    b.select(&[et]);
    b.e.place_on_arrow(Above).unwrap();
    b.select(&[x]);
    b.e.place_on_arrow(Below).unwrap();
    b.frame(vec![]);
    let saved = serde_json::to_string(&b.e.molecule).unwrap();
    let read: Molecule = serde_json::from_str(&saved).unwrap();
    assert_eq!(read.on_arrows, b.e.molecule.on_arrows);
    assert_eq!(serde_json::to_string(&read).unwrap(), saved);
    let arrow = b.arrow;
    b.e = ChemStructEditor { tool: Tool::Select, molecule: read, ..Default::default() };
    b.frame(vec![]);
    b.drag([-1.5, 0.0], [-1.0, -2.0]);
    b.assert_placed(&[et], Above, DEFAULT_ARROW_GAP);
    b.assert_placed(&[x], Below, DEFAULT_ARROW_GAP);

    let mut other = Molecule::default();
    other.add_atom("C".into(), [0.0; 2], 0);
    let new = other.insert(&b.e.molecule, [20.0, 0.0]);
    assert_eq!(other.on_arrows.len(), 2);
    assert_eq!(other.on_arrow(new.objects[&arrow]).count(), 2);
    assert_eq!(other.on_arrows[0].what.objects, [new.objects[&et]]);
    let alone = b.e.molecule.part(&HashSet::new(), &[et].into());
    assert!(alone.on_arrows.is_empty(), "without its arrow");

    let mut value: serde_json::Value = serde_json::from_str(&saved).unwrap();
    let on = value["on_arrows"].as_array_mut().unwrap();
    let good = on[0].clone();
    on.push(good.clone());
    on.push(serde_json::json!({"arrow": et, "side": "Above", "gap": 5.0, "what": {"atoms": [x]}}));
    on.push(serde_json::json!({"arrow": arrow, "side": "Beside", "gap": null, "what": 3}));
    on.push(serde_json::json!("no"));
    let read: Molecule = serde_json::from_value(value).unwrap();
    assert_eq!(read.on_arrows, b_on(&saved));
}

fn b_on(saved: &str) -> Vec<OnArrow> {
    serde_json::from_str::<Molecule>(saved).unwrap().on_arrows
}

/// In a frame what is on the arrow is no member of the row: it is in its middle, the row leaves room for
/// it, and the frame is round it.
#[test]
fn a_frame_makes_room_for_what_is_on_its_arrow() {
    let mut b = Bench::new([-1.0, 0.0], [1.0, 0.0]);
    let et = text(&mut b.e.molecule, "EtOH", [0.0, -6.0]);
    b.frame(vec![]);
    b.e.selected_atoms = b.e.molecule.atoms.iter().map(|a| a.id).collect();
    b.e.selected_objects = [b.arrow].into();
    let frame = b.e.add_layout(LayoutKind::Row).unwrap();
    b.frame(vec![]);
    b.select(&[]);
    let cells = b.e.molecule.layouts[0].cells.clone();
    let grab = b.room(et).center();
    let mid = |b: &Bench| [(b.shaft().0[0] + b.shaft().1[0]) / 2.0, b.shaft().0[1]];
    b.drag(grab, [mid(&b)[0] + 0.4, mid(&b)[1] - 1.1]);
    b.assert_placed(&[et], Above, DEFAULT_ARROW_GAP);
    assert_eq!(b.e.molecule.layouts[0].cells, cells, "it is not in the row");

    let wide = chain(&mut b.e.molecule, 7, [-4.0, 6.0]);
    b.e.push_undo();
    b.frame(vec![]);
    b.select(&[wide]);
    b.e.place_on_arrow(Below).unwrap();
    b.frame(vec![]);
    let check = |b: &Bench| {
        b.assert_placed(&[et], Above, DEFAULT_ARROW_GAP);
        b.assert_placed(&[wide], Below, DEFAULT_ARROW_GAP);
        let (first, last) = (b.room(cells[0].atoms[0]), b.room(cells[2].atoms[0]));
        let (own, gap) = (b.room(wide), b.e.molecule.layouts[0].gap);
        assert!((own.min[0] - first.max[0] - gap).abs() < 0.01 && (last.min[0] - own.max[0] - gap).abs() < 0.01);
        assert!((b.shaft().1[0] - b.shaft().0[0] - 2.0).abs() < 1e-3, "the arrow is as long as it was");
        let border = b.e.layout_rect(frame, CANVAS.center()).unwrap();
        for id in [et, wide] {
            let r = b.room(id);
            assert!(border.contains_rect(egui::Rect::from_two_pos(b.at(r.min), b.at(r.max))));
        }
    };
    check(&b);
    b.e.cleanup_reaction();
    b.frame(vec![]);
    check(&b);
    let once = b.e.molecule.clone();
    b.e.cleanup_reaction();
    b.frame(vec![]);
    check(&b);
    assert_eq!(b.e.molecule, once);
    b.e.align_reactions();
    b.frame(vec![]);
    check(&b);
    b.e.move_layout(frame, [1.0, 2.0]);
    check(&b);
}

/// The backtick in a frame: the conditions are the arrow's and move with the row.
#[test]
fn conditions_typed_in_a_frame_are_its_arrows() {
    let mut b = Bench::new([-1.0, 0.0], [1.0, 0.0]);
    b.e.selected_atoms = b.e.molecule.atoms.iter().map(|a| a.id).collect();
    b.e.selected_objects = [b.arrow].into();
    b.e.add_layout(LayoutKind::Row).unwrap();
    b.frame(vec![]);
    b.select(&[b.arrow]);
    for (typed, close) in [("a long line of conditions", "Tab"), ("reflux", "Enter")] {
        if typed.starts_with('a') {
            b.key("`");
        }
        b.frame(vec![egui::Event::Text(typed.into())]);
        b.key(close);
    }
    let ids: Vec<u32> = b.e.molecule.objects.iter().filter(|o| o.as_text().is_some()).map(PageObject::id).collect();
    b.assert_placed(&ids[..1], Above, DEFAULT_ARROW_GAP);
    b.assert_placed(&ids[1..], Below, DEFAULT_ARROW_GAP);
    let own = b.room(ids[0]);
    for s in b.e.molecule.structures() {
        assert!(!b.room(s[0]).overlaps(&own));
    }
    assert_eq!(b.e.undo_stack.len(), 3);
}

/// What lies outside a frame is not put on the line of the frame's arrow by a clean-up.
#[test]
fn a_cleanup_puts_nothing_into_a_frame() {
    let mut b = Bench::new([-1.0, 0.0], [1.0, 0.0]);
    let et = text(&mut b.e.molecule, "EtOH", [2.0, -7.0]);
    let label = b.e.molecule.add_atom("NEt3".into(), [-2.0, -7.0], 0);
    let own = b.e.molecule.atoms.iter().map(|a| a.id).filter(|a| *a != label);
    b.e.selected_atoms = own.collect();
    b.e.selected_objects = [b.arrow].into();
    b.e.add_layout(LayoutKind::Row).unwrap();
    b.frame(vec![]);
    let was = [et, label].map(|id| b.room(id).center());
    for _ in 0..2 {
        b.e.cleanup_reaction();
        b.frame(vec![]);
        for (id, was) in [et, label].into_iter().zip(was) {
            let is = b.room(id).center();
            assert!((0..2).all(|k| (is[k] - was[k]).abs() < 0.01), "{was:?} {is:?}");
        }
    }
}

/// A reagent placed on an arrow is among its reactants however far out it is, and not among another's.
#[test]
fn a_reaction_has_what_is_on_its_arrow() {
    let mut b = Bench::new(LEVEL[0], LEVEL[1]);
    let (a, c) = (chain(&mut b.e.molecule, 6, [-3.0, -9.0]), text(&mut b.e.molecule, "1\n2\n3\n4\n5\n6", [0.0, -5.0]));
    b.select(&[c]);
    b.e.place_on_arrow(Above).unwrap();
    b.select(&[a]);
    b.e.place_on_arrow(Above).unwrap();
    assert!(b.stands(a, Above)[1] * PT > 3.0);
    let mol = &b.e.molecule;
    let sides = mol.reaction_sides(mol.object_by_id(b.arrow).and_then(PageObject::as_arrow));
    assert!(sides.reactants.len() == 2 && sides.reactants[1].contains(&a), "{sides:?}");
    assert_eq!(sides.products.len(), 1);
}

/// What lies over an arrow in a drawing that says nothing of it is not moved by an edit elsewhere, nor
/// by reading it.
#[test]
fn what_only_lies_there_is_left_alone() {
    let mut b = Bench::new(LEVEL[0], LEVEL[1]);
    let et = text(&mut b.e.molecule, "EtOH", [0.9, -0.7]);
    let was = b.room(et);
    b.frame(vec![]);
    b.e.push_undo();
    b.e.molecule.add_atom("O".into(), [6.0, 6.0], 0);
    b.frame(vec![]);
    let x = text(&mut b.e.molecule, "NEt_3", [0.0, 4.0]);
    b.select(&[x]);
    b.e.place_on_arrow(Above).unwrap();
    b.frame(vec![]);
    assert_eq!(b.room(et), was);
    assert!((b.stands(x, Above)[1] - b.stands(et, Above)[2] - DEFAULT_ARROW_GAP).abs() < NEAR, "beyond it");
}

impl Bench {
    /// The reaction in a frame, a row; its frame.
    fn framed(tail: [f32; 2], head: [f32; 2]) -> (Self, u32) {
        let mut b = Self::new(tail, head);
        b.e.selected_atoms = b.e.molecule.atoms.iter().map(|a| a.id).collect();
        b.e.selected_objects = [b.arrow].into();
        let frame = b.e.add_layout(LayoutKind::Row).unwrap();
        b.frame(vec![]);
        b.select(&[]);
        (b, frame)
    }

    /// Select `id` and place it on `side`.
    fn place(&mut self, id: u32, side: ArrowSide) {
        self.select(&[id]);
        assert_eq!(self.e.place_on_arrow(side), Ok(1));
        self.frame(vec![]);
        self.select(&[]);
    }

    /// The text that says `s`.
    fn says(&self, s: &str) -> u32 {
        let mut texts = self.e.molecule.objects.iter().filter(|o| o.as_text().is_some_and(|t| t.text == s));
        texts.next().unwrap().id()
    }

    fn pos(&self, atom: u32) -> [f32; 2] {
        self.e.molecule.atom_by_id(atom).unwrap().pos
    }

    /// Nothing of the drawing's structures and texts, nor the arrow, is over another.
    #[track_caller]
    fn assert_apart(&self) {
        let m = &self.e.molecule;
        let ids = m.structures().into_iter().map(|s| s[0]).chain(m.objects.iter().map(PageObject::id));
        let rooms: Vec<(u32, Bounds)> = ids.map(|id| (id, self.room(id))).collect();
        for (k, (a, room)) in rooms.iter().enumerate() {
            for (b, other) in &rooms[k + 1..] {
                assert!(!room.overlaps(other), "{a} {room:?}, {b} {other:?}");
            }
        }
    }
}

/// A frame copied, and cut, takes along what is on its arrow, typed and drawn, linked in the copy as it
/// was; the cut leaves nothing, and is one step.
#[test]
fn a_copied_frame_has_what_is_on_its_arrow() {
    let (mut b, frame) = Bench::framed([-1.0, 0.0], [1.0, 0.0]);
    b.select(&[b.arrow]);
    b.key("`");
    b.frame(vec![egui::Event::Text("EtOH, reflux".into())]);
    b.key("Enter");
    let et = b.says("EtOH, reflux");
    let x = chain(&mut b.e.molecule, 3, [-1.0, 6.0]);
    b.place(x, Below);
    let whole = b.e.molecule.clone();
    for cut in [false, true] {
        assert!(b.e.select_layout(frame));
        let steps = b.e.undo_stack.len();
        let copied = b.e.copy_to_string().unwrap();
        if cut {
            assert!(b.e.delete_copied());
            b.frame(vec![]);
            assert!(b.e.molecule.is_blank() && b.e.molecule.on_arrows.is_empty(), "{:?}", b.e.molecule);
            assert_eq!(b.e.undo_stack.len(), steps + 1);
            assert!(b.e.undo());
            b.frame(vec![]);
            assert_eq!(b.e.molecule, whole);
            assert!(b.e.redo());
            b.frame(vec![]);
        }
        let kept = b.e.molecule.objects.iter().map(PageObject::id).max().unwrap_or(0);
        assert!(b.e.paste_from_string(&copied));
        b.frame(vec![]);
        let m = &b.e.molecule;
        let copies = if cut { 1 } else { 2 };
        assert_eq!((m.structures().len(), m.objects.len()), (3 * copies, 2 * copies));
        assert_eq!((m.layouts.len(), m.on_arrows.len()), (copies, 2 * copies));
        let arrows = m.objects.iter().filter(|o| o.as_arrow().is_some()).map(PageObject::id);
        let was = b.arrow;
        b.arrow = arrows.max().unwrap();
        assert!(cut || b.arrow > kept);
        let (over, under) = (b.on(Above), b.on(Below));
        assert!(cut || (over[0] != et && under[0] != x));
        b.assert_placed(&over, Above, DEFAULT_ARROW_GAP);
        b.assert_placed(&under, Below, DEFAULT_ARROW_GAP);
        b.arrow = was;
        assert!(b.e.undo() && (!cut || b.e.undo()));
        b.frame(vec![]);
        assert_eq!(b.e.molecule, whole);
    }
}

/// A structure on the arrow cut in two: each half is dragged off, or taken off, by itself, the other then
/// in the middle.
#[test]
fn the_halves_of_a_structure_on_an_arrow_part() {
    for by_drag in [true, false] {
        for second in [false, true] {
            let mut b = Bench::new([-4.0, 0.0], [4.0, 0.0]);
            let first = chain(&mut b.e.molecule, 4, [-2.0, -5.0]);
            b.place(first, Above);
            let ids: Vec<u32> = (0..4).map(|k| first + k).collect();
            assert!(ids.iter().all(|&a| b.e.molecule.atom_by_id(a).is_some()));
            let middle = b.e.molecule.bond_between(ids[1], ids[2]).unwrap().id;
            b.e.selected_bonds = [middle].into();
            assert!(b.e.delete_selection());
            b.frame(vec![]);
            let (own, other) = if second { (ids[2], ids[0]) } else { (ids[0], ids[2]) };
            b.select(&[own]);
            let was = b.pos(own);
            if by_drag {
                b.drag(was, [was[0] + 0.5, was[1] - 5.0]);
                let is = b.pos(own);
                assert!((is[0] - was[0] - 0.5).abs() < 0.05 && (is[1] - was[1] + 5.0).abs() < 0.05, "{is:?}");
            } else {
                assert!(b.e.take_off_arrow());
                b.frame(vec![]);
                assert_eq!(b.pos(own), was, "it stays");
            }
            assert_eq!(b.on(Above).len(), 1);
            if by_drag {
                b.assert_placed(&[other], Above, DEFAULT_ARROW_GAP);
            } else {
                // In the middle, and clear of the half that lies there now.
                assert!(b.stands(other, Above)[0].abs() < NEAR && !b.room(other).overlaps(&b.room(own)));
            }
            assert_eq!(b.e.molecule.on_arrows[0].what.atoms.len(), 2);
            // Back on the arrow the half is one of two there.
            let from = b.pos(own);
            b.select(&[own]);
            b.drag(from, [b.pos(own)[0], -2.6]);
            assert_eq!(b.on(Above).len(), 2, "{by_drag} {second}");
        }
    }
}

/// The captions of a structure cut in two go with the half they are under.
#[test]
fn a_half_takes_its_own_caption() {
    let mut b = Bench::new([-4.0, 0.0], [4.0, 0.0]);
    let first = chain(&mut b.e.molecule, 4, [-2.0, 4.0]);
    let (left, right) = (text(&mut b.e.molecule, "1", [-1.4, 5.8]), text(&mut b.e.molecule, "2", [1.3, 5.8]));
    b.place(first, Below);
    assert_eq!(b.e.molecule.on_arrows[0].what.objects.len(), 2, "both are its captions");
    let middle = b.e.molecule.bond_between(first + 1, first + 2).unwrap().id;
    b.e.selected_bonds = [middle].into();
    b.e.delete_selection();
    b.frame(vec![]);
    let rel = |b: &Bench, t: u32, a: u32| {
        let (c, p) = (b.room(t).center(), b.pos(a));
        [c[0] - p[0], c[1] - p[1]]
    };
    let was = [rel(&b, left, first), rel(&b, right, first + 2)];
    b.select(&[first]);
    let from = b.pos(first);
    b.drag(from, [from[0], from[1] + 5.0]);
    for (is, was) in [rel(&b, left, first), rel(&b, right, first + 2)].into_iter().zip(was) {
        assert!((0..2).all(|k| (is[k] - was[k]).abs() < 0.01), "{is:?} {was:?}");
    }
    assert_eq!(b.e.molecule.on_arrows[0].what.objects, [right]);
}

/// Bonded to a reactant or a product, what was on the arrow is part of that: it leaves the arrow and
/// nothing moves. Atoms drawn onto it, and two on the arrow bonded, stay there.
#[test]
fn bonded_to_a_reactant_it_leaves_the_arrow() {
    for product in [false, true] {
        let mut b = Bench::new(LEVEL[0], LEVEL[1]);
        let far = b.e.molecule.atoms.iter().map(|a| a.id).collect::<Vec<_>>()[if product { 2 } else { 1 }];
        let et = text(&mut b.e.molecule, "EtOH", [0.0, -5.0]);
        let x = chain(&mut b.e.molecule, 3, [-1.0, -7.0]);
        b.place(x, Above);
        b.place(et, Below);
        // Drawn on the canvas with the Bond tool, from atom to atom.
        let was: Vec<_> = b.e.molecule.atoms.iter().map(|a| (a.id, a.pos)).collect();
        b.e.tool = Tool::Bond;
        let from = b.pos(if product { x + 2 } else { x });
        b.drag(from, b.pos(far));
        assert_eq!(b.e.molecule.structures().len(), 2, "bonded");
        let is: Vec<_> = b.e.molecule.atoms.iter().map(|a| (a.id, a.pos)).collect();
        assert_eq!(is, was, "nothing jumps");
        assert_eq!((b.on(Above), b.on(Below)), (vec![], vec![et]));
        assert!(b.e.undo());
        b.frame(vec![]);
        assert_eq!(b.on(Above), [x]);
    }
    let mut b = Bench::new(LEVEL[0], LEVEL[1]);
    let (x, y) = (chain(&mut b.e.molecule, 2, [-1.0, -7.0]), chain(&mut b.e.molecule, 2, [-1.0, -4.0]));
    b.select(&[x, y]);
    b.e.place_on_arrow(Above).unwrap();
    b.e.push_undo();
    b.e.molecule.add_bond(x, y, BondOrder::Single);
    b.frame(vec![]);
    assert_eq!(b.on(Above).len(), 1, "one structure, on it still");
}

/// The caption of a structure on the arrow, moved by itself, goes back: neither is moved, and there is no
/// step to undo.
#[test]
fn the_caption_alone_goes_back_under_its_structure() {
    for side in [Above, Below] {
        let mut b = Bench::new(LEVEL[0], LEVEL[1]);
        let x = chain(&mut b.e.molecule, 3, [-1.0, 5.0]);
        let one = text(&mut b.e.molecule, "1", [0.6, 6.8]);
        b.place(x, side);
        assert_eq!(b.e.molecule.on_arrows[0].what.objects, [one]);
        let (was, steps) = (b.e.molecule.clone(), b.e.undo_stack.len());
        for by in [[3.0, 4.0], [0.4, 0.2], [-0.5, -6.0]] {
            let from = b.room(one).center();
            b.drag(from, [from[0] + by[0], from[1] + by[1]]);
            assert_eq!(b.e.molecule, was, "{side:?} {by:?}");
            assert_eq!(b.e.undo_stack.len(), steps);
        }
        b.select(&[one]);
        b.key("Shift+ArrowDown");
        assert_eq!(b.e.molecule, was, "{side:?} pushed");
    }
}

/// A box drawn round what is on the arrow is not on it, however it is moved there; a "+" is not either.
#[test]
fn a_box_round_what_is_there_and_a_plus_are_not_put_on_an_arrow() {
    for kind in [ShapeKind::Rectangle, ShapeKind::Ellipse] {
        let mut b = Bench::new(LEVEL[0], LEVEL[1]);
        let et = text(&mut b.e.molecule, "EtOH", [0.0, -5.0]);
        b.place(et, Above);
        let was = b.room(et);
        let room = |by: f32| ([was.min[0] - by, was.min[1] - by], [was.max[0] + by, was.max[1] + by]);
        let (from, to) = room(0.6);
        let shape = PageShape::new(kind, from, to, &b.e.molecule);
        let shape = b.e.molecule.push_object(PageObject::Shape(shape));
        b.frame(vec![]);
        b.select(&[]);
        let grab = [from[0] + (to[0] - from[0]) * (0.5 - 0.125_f32.sqrt()), from[1] + (to[1] - from[1]) * 0.1464];
        let grab = if kind == ShapeKind::Ellipse { grab } else { [grab[0], from[1]] };
        b.drag(grab, [grab[0] + 0.4, grab[1] - 0.2]);
        assert_eq!(b.room(et), was, "{kind:?}");
        assert_eq!(b.on(Above), [et]);
        assert!(b.room(shape).center()[0] > was.center()[0] + 0.1, "{kind:?}: it was moved");
        // The text with the box round it, dragged on together, is no stack of two.
        b.select(&[shape, et]);
        let c = b.room(et).center();
        b.drag(c, [c[0] + 0.2, c[1] - 0.1]);
        assert!(!b.on(Above).contains(&shape), "{kind:?}");
        let (inner, outer) = (b.room(et), b.room(shape));
        assert!((0..2).all(|k| outer.min[k] < inner.min[k] && outer.max[k] > inner.max[k]), "{kind:?}");
    }

    let mut b = Bench::new(LEVEL[0], LEVEL[1]);
    let plus = text(&mut b.e.molecule, "+", [0.0, -5.0]);
    b.frame(vec![]);
    let grab = b.room(plus).center();
    b.pull(grab, [0.3, -0.9]);
    assert_eq!(b.e.layout_drop_mark(), None);
    let at = b.at([0.3, -0.9]);
    b.button(at, false);
    b.frame(vec![]);
    let c = b.room(plus).center();
    assert!(b.e.molecule.on_arrows.is_empty() && (c[0] - 0.3).abs() < 0.05 && (c[1] + 0.9).abs() < 0.05);
    b.place(plus, Above);
    b.assert_placed(&[plus], Above, DEFAULT_ARROW_GAP);
}

/// Taken off the arrow of a frame, or left by the arrow that is deleted, things are ordinary members of
/// the row, on the arrow's reactant side: nothing is over anything.
#[test]
fn off_the_arrow_of_a_frame_it_is_in_the_row() {
    for back in [false, true] {
        for deleted in [false, true] {
            let (tail, head) = if back { ([1.0, 0.0], [-1.0, 0.0]) } else { ([-1.0, 0.0], [1.0, 0.0]) };
            let (mut b, _) = Bench::framed(tail, head);
            let et = text(&mut b.e.molecule, "EtOH", [0.0, -6.0]);
            let wide = chain(&mut b.e.molecule, 7, [-4.0, 6.0]);
            let one = text(&mut b.e.molecule, "1", [0.0, 7.8]);
            b.place(wide, Above);
            b.place(et, Below);
            let (before, steps) = (b.e.molecule.clone(), b.e.undo_stack.len());
            b.select(&[b.arrow]);
            assert!(if deleted { b.e.delete_selection() } else { b.e.take_off_arrow() });
            b.frame(vec![]);
            assert!(b.e.molecule.on_arrows.is_empty());
            assert_eq!(b.e.undo_stack.len(), steps + 1);
            let cells = &b.e.molecule.layouts[0].cells;
            assert_eq!(cells.len(), if deleted { 4 } else { 5 });
            let at = |id: u32| cells.iter().position(|c| c.atoms.contains(&id) || c.objects.contains(&id)).unwrap();
            assert_eq!(at(one), at(wide), "with its caption");
            if !deleted {
                let (own, arrow) = (at(wide).min(at(et)), at(b.arrow));
                assert_eq!(own, if back { arrow + 1 } else { arrow - 2 }, "before the tail");
            }
            b.assert_apart();
            assert!(b.e.undo());
            b.frame(vec![]);
            assert_eq!(b.e.molecule, before);
        }
    }
    // One of two: the other stays on the arrow.
    let (mut b, _) = Bench::framed([-1.0, 0.0], [1.0, 0.0]);
    let (et, x) = (text(&mut b.e.molecule, "EtOH", [0.0, -6.0]), chain(&mut b.e.molecule, 5, [-4.0, 6.0]));
    b.place(et, Above);
    b.place(x, Above);
    b.select(&[et]);
    assert!(b.e.take_off_arrow());
    b.frame(vec![]);
    b.assert_placed(&[x], Above, DEFAULT_ARROW_GAP);
    assert_eq!(b.e.molecule.layouts[0].cells.len(), 4);
    b.assert_apart();
}

/// Placed where it is already, by the command or by a drag a little off and back, is no step.
#[test]
fn placing_it_where_it_is_is_no_step() {
    let mut b = Bench::new(LEVEL[0], LEVEL[1]);
    let (et, x) = (text(&mut b.e.molecule, "EtOH", [0.0, -6.0]), chain(&mut b.e.molecule, 3, [-4.0, 6.0]));
    b.place(et, Above);
    b.place(x, Below);
    let (was, steps) = (b.e.molecule.clone(), b.e.undo_stack.len());
    for (id, side) in [(et, Above), (x, Below)] {
        b.place(id, side);
        assert_eq!((&b.e.molecule, b.e.undo_stack.len()), (&was, steps), "{side:?}");
        b.select(&[id]);
        let grab = if id == et { b.room(id).center() } else { b.pos(id) };
        b.drag(grab, [grab[0] + 0.3, grab[1] + 0.2]);
        assert_eq!((&b.e.molecule, b.e.undo_stack.len()), (&was, steps), "{side:?} dragged");
    }
    // The inner of two goes out over the other: that is one.
    let second = text(&mut b.e.molecule, "reflux", [0.0, -6.0]);
    b.place(second, Above);
    let steps = b.e.undo_stack.len();
    b.place(et, Above);
    b.assert_placed(&[second, et], Above, DEFAULT_ARROW_GAP);
    assert_eq!(b.e.undo_stack.len(), steps + 1);
}

/// Damage in what a file says is on its arrows costs no more than that.
#[test]
fn damage_on_an_arrow_does_not_lose_the_drawing() {
    let mut b = Bench::new(LEVEL[0], LEVEL[1]);
    let et = text(&mut b.e.molecule, "EtOH", [0.0, -5.0]);
    b.place(et, Above);
    let saved = serde_json::to_value(&b.e.molecule).unwrap();
    let read = |on: serde_json::Value| {
        let mut value = saved.clone();
        value["on_arrows"] = on;
        serde_json::from_value::<Molecule>(value).expect("the drawing").on_arrows
    };
    use serde_json::json;
    for on in [json!(null), json!(3), json!("x"), json!({}), json!([null, 3, [], {}])] {
        assert_eq!(read(on.clone()), [], "{on}");
    }
    let what = json!({"objects": [et, "no", -1]});
    for gap in [json!({}), json!({"gap": null}), json!({"gap": "wide"})] {
        let mut on = gap;
        on["arrow"] = json!(b.arrow);
        on["what"] = what.clone();
        let read = read(json!([on]));
        assert_eq!((read.len(), read[0].gap, read[0].side), (1, DEFAULT_ARROW_GAP, Above));
        assert_eq!(read[0].what.objects, [et]);
    }
}

/// A drawing keeps one gap: what is placed next, by the menu, by a drag, typed or pasted, has that of what
/// is on its arrows, whatever the setting has become meanwhile; and that is what is said of it.
#[test]
fn a_drawing_keeps_its_own_gap() {
    let mut b = Bench::new(LEVEL[0], LEVEL[1]);
    let [one, two] = ["EtOH", "heat"].map(|s| text(&mut b.e.molecule, s, [0.0, -6.0]));
    assert_eq!(b.e.placed_arrow_gap(), None);
    b.e.arrow_gap = 8.0;
    b.place(one, Above);
    let was = b.e.molecule.clone();
    b.e.arrow_gap = 3.0;
    b.frame(vec![]);
    assert_eq!((&b.e.molecule, b.e.placed_arrow_gap()), (&was, Some(8.0)), "the setting alone changes nothing");
    b.place(two, Below);
    b.assert_placed(&[two], Below, 8.0);
    // The only one there from one side to the other.
    b.select(&[one]);
    b.e.delete_selection();
    b.frame(vec![]);
    let grab = b.room(two).center();
    b.drag(grab, [0.2, -1.0]);
    b.assert_placed(&[two], Above, 8.0);
    b.select(&[b.arrow]);
    b.key("`");
    b.key("Tab");
    b.frame(vec![egui::Event::Text("reflux".into())]);
    b.key("Enter");
    b.assert_placed(&[b.says("reflux")], Below, 8.0);

    let copied = b.e.molecule.clone();
    let mut other = Bench::new(LEVEL[0], LEVEL[1]);
    let x = text(&mut other.e.molecule, "x", [0.0, -6.0]);
    other.place(x, Above);
    assert!(other.e.paste_drawing(&copied));
    other.frame(vec![]);
    assert!(other.e.molecule.on_arrows.len() == 3 && other.e.molecule.on_arrows.iter().all(|on| on.gap == 5.0));
    assert!(other.e.set_arrow_gap(6.0));
    assert_eq!(other.e.placed_arrow_gap(), Some(6.0));
}
