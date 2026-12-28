//! The Shape tool and what is done with shapes, arrows and texts on the page, driven through whole
//! headless frames.

use super::*;
use crate::molecule::{
    ArrowLine, ArrowShape, CurlyArrow, CurlyEnd, CurlyKind, OrbitalKind, PageShape, ShapeFill, ShapeKind, SymbolKind,
};

/// The 640x480 test screen; its center is molecule (0, 0) at the default view, 50 px a unit.
const SCREEN: egui::Rect = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(640.0, 480.0));

fn at(x: f32, y: f32) -> egui::Pos2 {
    SCREEN.center() + egui::vec2(x, y) * SCALE_FACTOR
}

const NONE: egui::Modifiers = egui::Modifiers::NONE;
const SHIFT: egui::Modifiers = egui::Modifiers { shift: true, ..NONE };

struct Driver {
    ctx: egui::Context,
    editor: ChemStructEditor,
    time: f64,
}

impl Driver {
    fn new(tool: Tool) -> Self {
        let mut d = Driver {
            ctx: egui::Context::default(),
            editor: ChemStructEditor { tool, ..Default::default() },
            time: 0.0,
        };
        d.frame(Vec::new(), NONE);
        d
    }

    fn frame(&mut self, events: Vec<egui::Event>, modifiers: egui::Modifiers) {
        self.time += 1.0 / 60.0;
        let events = std::iter::once(egui::Event::ModifiersChanged(modifiers)).chain(events).collect();
        let raw = egui::RawInput {
            screen_rect: Some(SCREEN),
            events,
            focused: true,
            time: Some(self.time),
            ..Default::default()
        };
        let editor = &mut self.editor;
        let _ = crate::testkit::run_ui(&self.ctx, raw, |ui| {
            editor.ui(ui);
        });
    }

    fn button(&mut self, pos: egui::Pos2, pressed: bool, modifiers: egui::Modifiers) {
        let button = egui::PointerButton::Primary;
        self.frame(vec![egui::Event::PointerButton { pos, button, pressed, modifiers }], modifiers);
    }

    fn click(&mut self, p: egui::Pos2) {
        // Well after any click before it.
        self.time += 1.0;
        self.frame(vec![egui::Event::PointerMoved(p)], NONE);
        self.button(p, true, NONE);
        self.button(p, false, NONE);
    }

    fn double_click(&mut self, p: egui::Pos2) {
        self.click(p);
        self.button(p, true, NONE);
        self.button(p, false, NONE);
    }

    fn drag(&mut self, from: egui::Pos2, to: egui::Pos2, modifiers: egui::Modifiers) {
        self.time += 1.0;
        self.frame(vec![egui::Event::PointerMoved(from)], modifiers);
        self.button(from, true, modifiers);
        for k in 1..=8 {
            self.frame(vec![egui::Event::PointerMoved(from + (to - from) * (k as f32 / 8.0))], modifiers);
        }
        self.button(to, false, modifiers);
    }

    fn shapes(&self) -> Vec<&PageShape> {
        self.editor.molecule.page_shapes().collect()
    }

    fn middle(&self, k: usize) -> [f32; 2] {
        let [a, b] = self.shapes()[k].bounds().unwrap();
        [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]
    }
}

fn near(a: [f32; 2], b: [f32; 2]) -> bool {
    (a[0] - b[0]).hypot(a[1] - b[1]) < 0.05
}

#[test]
fn a_drag_draws_a_shape_and_leaves_it_selected() {
    let mut d = Driver::new(Tool::Shape(ShapeKind::Arrow(ArrowShape::Resonance)));
    // Nearly level: it snaps, and with Shift it does not.
    d.drag(at(-3.0, 0.0), at(1.0, 0.1), NONE);
    let ends = |s: &PageShape| [s.handles()[0].at, s.handles()[1].at];
    let [tail, head] = ends(d.shapes()[0]);
    assert!(near(tail, [-3.0, 0.0]) && (head[1] - tail[1]).abs() < 0.01, "{tail:?} {head:?}");
    assert_eq!(d.editor.selected_shapes().count(), 1);
    assert!(d.editor.undo() && d.shapes().is_empty() && !d.editor.undo(), "one step");
    d.drag(at(-3.0, 0.0), at(1.0, 0.1), SHIFT);
    assert!(near(ends(d.shapes()[0])[1], [1.0, 0.1]));
    // A drag too short is no shape.
    d.editor.selected_objects.clear();
    d.drag(at(3.0, 3.0), at(3.2, 3.0), NONE);
    assert_eq!(d.shapes().len(), 1);

    let mut d = Driver::new(Tool::Shape(ShapeKind::Rectangle));
    d.drag(at(2.0, 1.0), at(-2.0, -2.0), NONE);
    assert!(near(d.middle(0), [0.0, -0.5]));
    d.drag(at(-5.0, 1.0), at(-3.0, 1.5), SHIFT);
    let [a, b] = d.shapes()[1].bounds().unwrap();
    assert!((b[0] - a[0] - (b[1] - a[1])).abs() < 0.01, "a square: {a:?} {b:?}");
}

#[test]
fn a_click_puts_one_of_the_usual_size() {
    for kind in [ShapeKind::Circle, ShapeKind::TlcPlate, ShapeKind::Orbital(OrbitalKind::S)] {
        let mut d = Driver::new(Tool::Shape(kind));
        d.click(at(1.0, 0.5));
        assert_eq!(d.shapes().len(), 1, "{kind:?}");
        assert!(near(d.middle(0), [1.0, 0.5]), "{kind:?}: {:?}", d.middle(0));
        // Quick clicks elsewhere put more, and one on the line of a shape selects it.
        d.click(at(-4.0, -1.0));
        assert_eq!(d.shapes().len(), 2, "{kind:?}");
    }
    let mut d = Driver::new(Tool::Shape(ShapeKind::Circle));
    d.click(at(0.0, 0.0));
    d.editor.selected_objects.clear();
    d.click(at(1.5, 0.0));
    assert_eq!((d.shapes().len(), d.editor.selected_shapes().count()), (1, 1));
}

/// A lone pair goes beside the atom clicked, away from its bonds, its hydrogens and the pairs it
/// has.
#[test]
fn symbols_go_beside_the_atom_clicked() {
    let mut d = Driver::new(Tool::Shape(ShapeKind::Symbol(SymbolKind::LonePair)));
    let m = &mut d.editor.molecule;
    let c = m.add_atom("C".into(), [-1.5, 0.0], 0);
    let o = m.add_atom("O".into(), [0.0, 0.0], 0);
    m.add_bond(c, o, BondOrder::Double);
    d.frame(Vec::new(), NONE);
    for _ in 0..3 {
        d.click(at(0.0, 0.0));
    }
    let places: Vec<[f32; 2]> = (0..3).map(|k| d.middle(k)).collect();
    assert!(near(places[0], [0.95, 0.0]), "opposite its bond: {places:?}");
    for (k, p) in places.iter().enumerate() {
        assert!((p[0].hypot(p[1]) - 0.95).abs() < 0.05, "{places:?}");
        for q in places[..k].iter().chain([&[-0.95, 0.0]]) {
            assert!((p[0] - q[0]).hypot(p[1] - q[1]) > 0.6, "{places:?}");
        }
    }
    // The dots lie square to the way out.
    let [a, b] = d.shapes()[0].bounds().unwrap();
    assert!(b[1] - a[1] > 1.5 * (b[0] - a[0]));
    // A dagger belongs to no atom: it goes where the click is.
    d.editor.set_tool(Tool::Shape(ShapeKind::Symbol(SymbolKind::Dagger)));
    d.click(at(0.0, 0.0));
    assert!(near(d.middle(3), [0.0, 0.0]));
}

#[test]
fn the_select_tool_moves_reshapes_and_deletes_a_shape() {
    let mut d = Driver::new(Tool::Shape(ShapeKind::Rectangle));
    d.drag(at(-2.0, -1.0), at(2.0, 1.0), NONE);
    d.editor.set_tool(Tool::Select);
    // By a corner.
    d.drag(at(2.0, 1.0), at(3.0, 2.0), NONE);
    assert!(near(d.middle(0), [0.5, 0.5]), "{:?}", d.middle(0));
    // Its inside is empty: a click there clears the selection, and a drag draws a lasso.
    d.click(at(0.5, 0.5));
    assert!(d.editor.selected_objects.is_empty());
    d.drag(at(0.5, 0.5), at(1.0, 1.0), NONE);
    assert!(near(d.middle(0), [0.5, 0.5]));
    // By its line.
    d.drag(at(0.5, -1.0), at(1.5, -1.0), NONE);
    assert!(near(d.middle(0), [1.5, 0.5]), "{:?}", d.middle(0));
    // Filled, it is moved by its inside too, but not where a bond is.
    d.click(at(1.5, -1.0));
    assert!(d.editor.set_selected_shape_fill(ShapeFill::Solid));
    d.editor.selected_objects.clear();
    let m = &mut d.editor.molecule;
    let a = m.add_atom("C".into(), [0.0, 0.0], 0);
    let b = m.add_atom("C".into(), [1.5, 0.0], 0);
    let bond = m.add_bond(a, b, BondOrder::Single);
    d.frame(Vec::new(), NONE);
    d.click(at(0.75, 0.0));
    assert!(d.editor.selected_bonds.contains(&bond) && d.editor.selected_objects.is_empty());
    d.click(at(2.5, 1.2));
    assert_eq!(d.editor.selected_shapes().count(), 1);
    // A lasso round it takes it; Delete deletes it.
    d.click(at(-5.5, -4.0));
    interact::select_all(&mut d.editor, SCREEN.center());
    assert_eq!(d.editor.selected_shapes().count(), 1);
    assert!(d.editor.delete_selection());
    assert!(d.shapes().is_empty());
    assert!(d.editor.undo());
    assert_eq!(d.shapes().len(), 1);
}

#[test]
fn a_double_click_adds_a_knot_or_a_spot() {
    let mut d = Driver::new(Tool::Shape(ShapeKind::TlcPlate));
    d.click(at(0.0, 0.0));
    d.editor.set_tool(Tool::Select);
    d.click(at(-5.5, 4.0));
    let spots = |d: &Driver| d.shapes()[0].handles().len() - 4;
    assert_eq!(spots(&d), 3);
    d.double_click(at(0.0, 1.5));
    assert_eq!((spots(&d), d.editor.selected_shapes().count()), (4, 1));
    // On a spot of the selected plate it takes that away.
    d.double_click(at(0.0, 1.5));
    assert_eq!(spots(&d), 3);
    let mut d = Driver::new(Tool::Shape(ShapeKind::Curve));
    d.drag(at(-3.0, 0.0), at(3.0, 0.0), NONE);
    d.editor.set_tool(Tool::Select);
    let on = d.shapes()[0].handles().len();
    d.double_click(at(0.0, 0.0));
    assert_eq!(d.shapes()[0].handles().len(), on + 3, "a knot and its two control points");
}

#[test]
fn the_lines_of_arrows_of_every_kind_are_set_together() {
    let mut e = ChemStructEditor::default();
    let page = Molecule::default();
    let m = &mut e.molecule;
    let ids = [
        m.add_arrow([0.0, 0.0], [3.0, 0.0], ArrowKind::Reaction),
        m.add_curly_arrow(CurlyArrow::new(CurlyEnd::Point([0.0, 1.0]), CurlyEnd::Point([3.0, 1.0]), CurlyKind::Pair)),
        m.push_object(PageObject::Shape(PageShape::new(ShapeKind::Rectangle, [0.0, 2.0], [3.0, 3.0], &page))),
        m.add_text([0.0, 5.0], "a"),
    ];
    assert!(!e.set_selected_lines(Some(true), None), "nothing is selected");
    e.selected_objects = ids.into_iter().collect();
    assert!(e.set_selected_lines(Some(true), None) && e.set_selected_lines(None, Some(true)));
    assert_eq!(e.selected_lines().collect::<Vec<_>>(), [ArrowLine { dashed: true, bold: true }; 3]);
    assert!(!e.set_selected_lines(Some(true), Some(true)), "no step for nothing");
    assert!(e.undo());
    e.selected_objects = ids.into_iter().collect();
    assert_eq!(e.selected_lines().collect::<Vec<_>>(), [ArrowLine { dashed: true, bold: false }; 3]);
}

#[test]
fn an_arrow_is_made_another_where_it_is() {
    let mut e = ChemStructEditor::default();
    let id = e.molecule.add_arrow([0.0, 0.0], [3.0, 1.0], ArrowKind::Reaction);
    e.selected_objects = [id].into_iter().collect();
    for to in [
        AnyArrow::Shape(ArrowShape::Crossed),
        AnyArrow::Shape(ArrowShape::Hollow),
        AnyArrow::Page(ArrowKind::Equilibrium),
        AnyArrow::Page(ArrowKind::Reaction),
    ] {
        assert!(e.set_selected_arrows(to) && !e.set_selected_arrows(to));
        assert_eq!(e.selected_arrows().collect::<Vec<_>>(), [to], "still selected, by the same id");
        let points = e.molecule.object_by_id(id).unwrap().key_points();
        assert!(near(points[0], [0.0, 0.0]) && near(points[1], [3.0, 1.0]), "{points:?}");
    }
}

#[test]
fn shapes_go_in_front_and_behind() {
    let mut e = ChemStructEditor::default();
    let page = Molecule::default();
    let ids: Vec<u32> = (0..3)
        .map(|_| {
            let s = PageShape::new(ShapeKind::Circle, [0.0; 2], [2.0; 2], &page);
            e.molecule.push_object(PageObject::Shape(s))
        })
        .collect();
    e.selected_objects = [ids[0]].into_iter().collect();
    let order = |e: &ChemStructEditor| e.molecule.page_shapes().map(|s| (s.id, s.is_over())).collect::<Vec<_>>();
    assert!(e.stack_selected_shapes(true) && !e.stack_selected_shapes(true));
    assert_eq!(order(&e), [(ids[1], false), (ids[2], false), (ids[0], true)]);
    e.selected_objects = [ids[2]].into_iter().collect();
    assert!(e.stack_selected_shapes(false));
    assert_eq!(order(&e), [(ids[2], false), (ids[1], false), (ids[0], true)]);
    assert!(e.undo() && e.undo());
    assert_eq!(order(&e), ids.iter().map(|id| (*id, false)).collect::<Vec<_>>());
}

#[test]
fn a_shape_is_coloured_as_the_bonds_are() {
    let mut e = ChemStructEditor::default();
    let s = PageShape::new(ShapeKind::Circle, [0.0; 2], [2.0; 2], &e.molecule);
    let id = e.molecule.push_object(PageObject::Shape(s));
    let red = Some([255, 0, 0, 255]);
    assert!(!e.set_selected_bond_color(red));
    e.selected_objects = [id].into_iter().collect();
    assert!(e.set_selected_bond_color(red) && !e.set_selected_bond_color(red));
    assert_eq!(e.selected_shapes().next().unwrap().color(), [255, 0, 0, 255]);
    assert!(e.set_selected_bond_color(None));
    assert_eq!(e.selected_shapes().next().unwrap().color(), [0, 0, 0, 255]);
}

/// Copied and pasted, and cut out as a part, a shape comes along.
#[test]
fn a_shape_is_copied() {
    let mut e = ChemStructEditor::default();
    let s = PageShape::new(ShapeKind::Orbital(OrbitalKind::P), [0.0; 2], [0.0, -1.5], &e.molecule);
    let id = e.molecule.push_object(PageObject::Shape(s));
    e.selected_objects = [id].into_iter().collect();
    let text = e.copy_to_string().unwrap();
    assert!(e.paste_from_string(&text));
    assert_eq!(e.molecule.page_shapes().count(), 2);
    let mut other = ChemStructEditor::default();
    assert!(other.paste_from_string(&text));
    assert_eq!(other.molecule.page_shapes().count(), 1);
}

/// A text keeps its place when its alignment changes.
#[test]
fn texts_are_aligned_where_they_stand() {
    let mut d = Driver::new(Tool::Select);
    let id = d.editor.molecule.add_text([-2.0, 0.0], "a long line\nb");
    d.frame(Vec::new(), NONE);
    let rect = |d: &Driver| d.editor.last_object_rects[&id];
    let was = rect(&d);
    d.editor.selected_objects = [id].into_iter().collect();
    for align in [TextAlign::Center, TextAlign::Right, TextAlign::Left] {
        assert!(d.editor.set_text_align(align) && !d.editor.set_text_align(align));
        assert_eq!(d.editor.text_align(), align);
        d.frame(Vec::new(), NONE);
        let now = rect(&d);
        assert!((now.left() - was.left()).abs() < 1.0 && (now.right() - was.right()).abs() < 1.0, "{align:?}");
    }
    assert!(near(d.editor.molecule.object_by_id(id).unwrap().key_points()[0], [-2.0, 0.0]));

    // New texts from then on, and the one being typed.
    d.editor.selected_objects.clear();
    assert!(!d.editor.set_text_align(TextAlign::Center));
    d.editor.set_tool(Tool::Text);
    d.click(at(2.0, 2.0));
    assert_eq!(d.editor.text_edit.as_ref().unwrap().align, TextAlign::Center);
    d.editor.set_text_align(TextAlign::Right);
    d.editor.text_edit.as_mut().unwrap().text = "x".into();
    d.frame(Vec::new(), NONE);
    assert!(d.editor.commit_text_edit());
    let new = d.editor.molecule.objects.last().unwrap().as_text().unwrap();
    assert_eq!(new.align, TextAlign::Right);
    assert!((new.pos[0] - 2.0).abs() < 0.01, "anchored where the click was");
    // An edited text whose alignment alone changed is changed.
    d.editor.edit_text(id);
    d.editor.set_text_align(TextAlign::Center);
    assert!(d.editor.commit_text_edit());
    let text = d.editor.molecule.object_by_id(id).unwrap().as_text().unwrap();
    assert!(text.align == TextAlign::Center && text.pos[0] > -1.5);
}
