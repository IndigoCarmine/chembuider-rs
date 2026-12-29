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
