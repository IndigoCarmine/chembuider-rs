//! The conditions of a reaction, typed over and under its arrow without the Text tool.
//!
//! The backtick with the pointer over a straight arrow, or a double-click on one, opens the text box
//! above it ([`ChemStructEditor::edit_conditions_of`]); Tab goes on to the one below. What is
//! typed is an ordinary page text, centred on the arrow. Which text is an arrow's is read as
//! everywhere else ([`riding_on`]), or a little more freely ([`ChemStructEditor::text_beside`]): one
//! that is there already is opened instead of a second.

use super::layout::Ruler;
use super::{ChemStructEditor, TextEditState};
use crate::molecule::reaction_cleanup::{Bounds, REAGENT_REACH, across, riding_on};
use crate::molecule::{ArrowKind, ArrowLine, ArrowShape, Molecule, PageArrow, PageObject, TextAlign};

/// The clear space between an arrow and its conditions (molecule units; a bond is 1.5).
const CLEAR: f32 = 0.15;
/// How far off the shaft the middle of a text is at least to be over or under it, not on it.
const MIDDLE: f32 = 0.1;

/// Which conditions the open text box ([`ChemStructEditor::text_edit`]) is for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Conditions {
    arrow: u32,
    pub(super) side: Side,
    /// The box has been shown, and has the keyboard.
    pub(super) shown: bool,
}

/// A side of an arrow. Of one that runs straight up or down, `Above` is the left.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Side {
    Above,
    Below,
}

/// The straight arrow `object` is, as a plain one from its tail to its head: a reaction or
/// equilibrium arrow, or one of the other kinds (retrosynthesis, crossed out, …) but the arc.
fn straight(object: &PageObject) -> Option<PageArrow> {
    let arrow = match object {
        PageObject::Arrow(a) => a.clone(),
        PageObject::Shape(s) if s.arrow_shape().is_some_and(|shape| shape != ArrowShape::Arc) => {
            PageArrow { line: ArrowLine::default(), ..s.to_arrow(ArrowKind::Reaction)? }
        }
        _ => return None,
    };
    (direction(&arrow).is_some()).then_some(arrow)
}

/// The arrow's direction, as a unit vector.
fn direction(a: &PageArrow) -> Option<[f32; 2]> {
    let d = [a.head[0] - a.tail[0], a.head[1] - a.tail[1]];
    let length = d[0].hypot(d[1]);
    (length > 1e-6).then(|| d.map(|x| x / length))
}

/// The unit vector out of `arrow` towards `side`.
fn out(arrow: &PageArrow, side: Side) -> [f32; 2] {
    let [x, y] = direction(arrow).unwrap_or([1.0, 0.0]);
    let n = [y, -x];
    // Up the page, or to the left where it is neither.
    let up = if n[1].abs() > 1e-3 { n[1] < 0.0 } else { n[0] < 0.0 };
    if up == (side == Side::Above) { n } else { n.map(|v| -v) }
}

/// How far `arrow`'s text with the box `b` has its middle out on `side`; `None` where it is not one
/// of the arrow's there.
fn beside(arrow: &PageArrow, b: &Bounds, side: Side) -> Option<f32> {
    let to_side = out(arrow, side);
    let (along, _, _) = across(arrow, b)?;
    let length = (arrow.head[0] - arrow.tail[0]).hypot(arrow.head[1] - arrow.tail[1]);
    let from = [b.center()[0] - arrow.tail[0], b.center()[1] - arrow.tail[1]];
    let far = from[0] * to_side[0] + from[1] * to_side[1];
    // A line's box is higher than its letters, and one put close by hand may reach over the
    // shaft: it is the arrow's all the same if its middle is on this side.
    let close = far > MIDDLE && far <= REAGENT_REACH && (0.0..=length).contains(&along);
    (close || (far > 0.0 && riding_on(arrow, b).is_some())).then_some(far)
}

/// The space between the box `b` and the line from `p` to `q`, 0 where they meet.
fn gap(b: &Bounds, p: [f32; 2], q: [f32; 2]) -> f32 {
    // The part of the line that is within the box's sides, as fractions of it.
    let mut inside = (0.0_f32, 1.0_f32);
    for i in 0..2 {
        let d = q[i] - p[i];
        let (lo, hi) = (b.min[i] - p[i], b.max[i] - p[i]);
        if d.abs() > 1e-6 {
            inside = (inside.0.max((lo / d).min(hi / d)), inside.1.min((lo / d).max(hi / d)));
        } else if lo > 0.0 || hi < 0.0 {
            inside = (1.0, 0.0);
        }
    }
    if inside.0 <= inside.1 {
        return 0.0;
    }
    let to_box = |p: [f32; 2]| {
        let off = [0, 1].map(|i| (b.min[i] - p[i]).max(p[i] - b.max[i]).max(0.0));
        off[0].hypot(off[1])
    };
    let to_line = |c: [f32; 2]| {
        let d = [q[0] - p[0], q[1] - p[1]];
        let t = ((c[0] - p[0]) * d[0] + (c[1] - p[1]) * d[1]) / (d[0] * d[0] + d[1] * d[1]).max(1e-12);
        let t = t.clamp(0.0, 1.0);
        (c[0] - p[0] - t * d[0]).hypot(c[1] - p[1] - t * d[1])
    };
    let corners = [b.min, [b.max[0], b.min[1]], b.max, [b.min[0], b.max[1]]];
    corners.into_iter().map(to_line).fold(to_box(p).min(to_box(q)), f32::min)
}

/// The drawing of `object` alone.
fn alone(object: PageObject) -> Molecule {
    let mut mol = Molecule::default();
    mol.objects.push(object);
    mol
}

impl Ruler<'_> {
    /// The box of `object` drawn alone, `None` where nothing of it shows.
    fn object_box(&mut self, object: PageObject) -> Option<Bounds> {
        let id = object.id();
        self.measure(&alone(object)).objects.remove(&id)
    }

    /// How far `object`, which is `arrow`, reaches out of its shaft's line, its head included.
    fn half_width(&mut self, object: &PageObject, arrow: &PageArrow) -> f32 {
        let mut level = object.clone();
        let [x, y] = direction(arrow).unwrap_or([1.0, 0.0]);
        match &mut level {
            PageObject::Arrow(a) => {
                let length = (a.head[0] - a.tail[0]).hypot(a.head[1] - a.tail[1]);
                a.head = [a.tail[0] + length, a.tail[1]];
            }
            PageObject::Shape(s) => s.rotate_about(arrow.tail, -y.atan2(x)),
            _ => return 0.0,
        }
        let middle = arrow.tail[1];
        self.object_box(level).map_or(0.0, |b| (middle - b.min[1]).max(b.max[1] - middle).max(0.0))
    }

    /// The box of a page text centred on `pos`.
    fn text_box(&mut self, pos: [f32; 2], text: &str) -> Option<Bounds> {
        let mut mol = Molecule::default();
        let id = mol.add_text(pos, text);
        if let Some(PageObject::Text(t)) = mol.object_by_id_mut(id) {
            t.align = TextAlign::Center;
        }
        self.measure(&mol).objects.remove(&id)
    }
}

impl ChemStructEditor {
    /// Whether object `id` is an arrow that conditions can be typed at.
    pub(crate) fn takes_conditions(&self, id: u32) -> bool {
        self.molecule.object_by_id(id).and_then(straight).is_some()
    }

    /// The arrow under the pointer that takes conditions, also where one of its texts, whose box
    /// is larger than its letters, lies over it.
    pub(crate) fn arrow_under_pointer(&self, center: egui::Pos2) -> Option<u32> {
        let at = self.hover_screen?;
        let screen = |p| self.mol_to_screen(p, center);
        let on = |o: &&PageObject| {
            straight(o).is_some_and(|a| {
                super::point_to_segment_dist(at, screen(a.tail), screen(a.head)) <= super::BOND_HIT_THRESHOLD_PX
            })
        };
        let hovered = self.hovered_object.filter(|&id| self.takes_conditions(id));
        hovered.or_else(|| self.molecule.objects.iter().rev().find(on).map(PageObject::id))
    }

    /// Open the text box for the conditions of the one arrow that is selected, above it, on the
    /// text there if it has one. False, opening nothing, unless exactly one straight arrow and
    /// nothing else is selected.
    pub fn edit_conditions(&mut self) -> bool {
        self.lone_arrow_for_conditions().is_some_and(|id| self.edit_conditions_of(id))
    }

    /// [`edit_conditions`](Self::edit_conditions) for a menu's command, which has no pointer to say
    /// which arrow is meant: the one straight arrow in the selection, whatever else is; with none
    /// there the one that the last undo step has drawn, else the only one on the page.
    pub fn edit_conditions_from_menu(&mut self) -> bool {
        let straight: Vec<u32> =
            self.molecule.objects.iter().map(PageObject::id).filter(|&id| self.takes_conditions(id)).collect();
        let only = |keep: &dyn Fn(&u32) -> bool| {
            let mut kept = straight.iter().copied().filter(keep);
            (kept.next(), kept.next())
        };
        let selected = |id: &u32| self.selected_objects.contains(id);
        let drawn = |id: &u32| self.undo_stack.back().is_some_and(|before| before.object_by_id(*id).is_none());
        let arrow = match only(&selected) {
            (Some(_), Some(_)) => None,
            (Some(id), None) => Some(id),
            _ => match only(&drawn) {
                (Some(id), None) => Some(id),
                _ => (straight.len() == 1).then(|| straight[0]),
            },
        };
        arrow.is_some_and(|id| self.edit_conditions_of(id))
    }

    /// The straight arrow that is all there is in the selection.
    pub(crate) fn lone_arrow_for_conditions(&self) -> Option<u32> {
        let mut objects = self.selected_objects.iter().copied();
        let (Some(id), None) = (objects.next(), objects.next()) else { return None };
        let alone = self.selected_atoms.is_empty() && self.selected_bonds.is_empty();
        (alone && self.takes_conditions(id)).then_some(id)
    }

    /// [`edit_conditions`](Self::edit_conditions), for arrow `id`.
    pub(crate) fn edit_conditions_of(&mut self, id: u32) -> bool {
        self.takes_conditions(id) && self.open_conditions(id, Side::Above)
    }

    fn open_conditions(&mut self, arrow: u32, side: Side) -> bool {
        match self.text_beside(arrow, side) {
            Some(text) => _ = self.edit_text(text),
            None => {
                let Some(pos) = self.conditions_place(arrow, side, "") else { return false };
                self.text_edit = Some(TextEditState { align: TextAlign::Center, ..TextEditState::new(pos) });
            }
        }
        self.conditions = Some(Conditions { arrow, side, shown: false });
        true
    }

    /// The text that is arrow `id`'s on `side`, the nearest of several.
    fn text_beside(&self, id: u32, side: Side) -> Option<u32> {
        let arrow = self.molecule.object_by_id(id).and_then(straight)?;
        let boxes = Ruler::new(&self.config.style).measure(&self.molecule).objects;
        let texts = self.molecule.objects.iter().filter(|o| o.as_text().is_some());
        let own = texts.filter_map(|o| {
            let b = boxes.get(&o.id())?;
            let far = beside(&arrow, b, side)?;
            (self.arrow_of_text(b) == Some(id)).then_some((o.id(), far))
        });
        own.min_by(|a, b| a.1.total_cmp(&b.1)).map(|(id, _)| id)
    }

    /// The arrow that a text with the box `b` is of: of those it is beside, the nearest.
    fn arrow_of_text(&self, b: &Bounds) -> Option<u32> {
        let arrows = self.molecule.objects.iter().filter_map(|o| Some((o.id(), straight(o)?)));
        let near = arrows.filter_map(|(id, a)| {
            let far = beside(&a, b, Side::Above).or_else(|| beside(&a, b, Side::Below))?;
            Some((id, gap(b, a.tail, a.head), far))
        });
        near.min_by(|a, b| a.1.total_cmp(&b.1).then(a.2.total_cmp(&b.2))).map(|(id, ..)| id)
    }

    /// Where a text `markup`, centred, is anchored to be the conditions of `arrow` on `side`: its
    /// middle beside the middle of the shaft and all of it clear of the arrow. So over a level
    /// arrow it grows upward and under it downward; beside a steep one it moves aside by its width.
    /// Off a structure drawn there it is further out, if it is still the arrow's there.
    fn conditions_place(&self, arrow: u32, side: Side, markup: &str) -> Option<[f32; 2]> {
        let object = self.molecule.object_by_id(arrow)?;
        let shaft = straight(object)?;
        let mut ruler = Ruler::new(&self.config.style);
        // An empty box is as high as a letter.
        let text = if markup.trim().is_empty() { "X" } else { markup };
        let b = ruler.text_box([0.0; 2], text)?;
        let n = out(&shaft, side);
        let reach = (n[0].abs() * b.width() + n[1].abs() * (b.max[1] - b.min[1])) * 0.5;
        let off = ruler.half_width(object, &shaft) + CLEAR + reach;
        let at = |off: f32| [0, 1].map(|i| (shaft.tail[i] + shaft.head[i]) * 0.5 + n[i] * off - b.center()[i]);
        let near = self.structures_near(&shaft, REAGENT_REACH + b.width());
        let labels = ruler.measure(&near).atoms;
        let clear = |off: &f32| {
            let b = b.translate(at(*off));
            let atom = |id| near.atom_by_id(id).map(|a| a.pos);
            let hits = |p, q| gap(&b, p, q) < CLEAR;
            !(labels.values().any(|l| b.overlaps(l))
                || near.atoms.iter().any(|a| hits(a.pos, a.pos))
                || near.bonds.iter().any(|b| atom(b.begin).zip(atom(b.end)).is_some_and(|(p, q)| hits(p, q))))
        };
        // Its near side as far as a text's of the arrow may be.
        let further = (0..).map(|k| off + 0.1 * k as f32).take_while(|off| off - reach <= REAGENT_REACH);
        let free = further.filter(clear).find(|off| self.arrow_of_text(&b.translate(at(*off))) == Some(arrow));
        Some(at(free.unwrap_or(off)))
    }

    /// The structures with an atom as near as `reach` to `arrow`.
    fn structures_near(&self, arrow: &PageArrow, reach: f32) -> Molecule {
        let near = |id: &u32| {
            let at = self.molecule.atom_by_id(*id).map(|a| a.pos);
            at.is_some_and(|p| gap(&Bounds::new(p, p), arrow.tail, arrow.head) <= reach)
        };
        let near = self.molecule.structures().into_iter().filter(|s| s.iter().any(near));
        self.molecule.substructure(&near.flatten().collect::<Vec<_>>())
    }

    /// Put the text box of new conditions where the text typed so far would go.
    pub(super) fn follow_conditions(&mut self) {
        let Some(Conditions { arrow, side, .. }) = self.conditions else { return };
        let Some(edit) = self.text_edit.as_ref().filter(|e| e.id.is_none()) else { return };
        let markup = self.styled_new_text(edit.text.trim_end());
        if let Some(pos) = self.conditions_place(arrow, side, &markup)
            && let Some(edit) = self.text_edit.as_mut()
        {
            edit.pos = pos;
        }
    }

    /// Close the conditions box, keeping what was typed, and open the one on the other side for a
    /// Tab above the arrow or a Shift+Tab (`back`) below it. Returns whether the drawing changed.
    pub(super) fn next_conditions(&mut self, back: bool) -> bool {
        let conditions = self.conditions;
        let changed = self.commit_text_edit();
        match conditions {
            Some(Conditions { arrow, side: Side::Above, .. }) if !back => _ = self.open_conditions(arrow, Side::Below),
            Some(Conditions { arrow, side: Side::Below, .. }) if back => _ = self.open_conditions(arrow, Side::Above),
            _ => {}
        }
        changed
    }

    /// The conditions `id`, edited, back at the distance from their arrow that they had when they
    /// were `was`: with a line more, those over it reach further up, not into it.
    pub(super) fn keep_off_arrow(&mut self, conditions: Conditions, id: u32, was: &PageObject) {
        let Some(shaft) = self.molecule.object_by_id(conditions.arrow).and_then(straight) else { return };
        let Some(now) = self.molecule.object_by_id(id).cloned() else { return };
        let mut ruler = Ruler::new(&self.config.style);
        let n = out(&shaft, conditions.side);
        let mut near = |object: &PageObject| {
            let b = ruler.object_box(object.clone())?;
            let (_, lo, hi) = across(&shaft, &b)?;
            // `across` measures along the other normal for one of the two sides.
            let [x, y] = direction(&shaft)?;
            Some(if n[0] * -y + n[1] * x > 0.0 { lo } else { -hi })
        };
        if let (Some(before), Some(after)) = (near(was), near(&now))
            && let Some(text) = self.molecule.object_by_id_mut(id)
        {
            text.translate(n.map(|v| v * (before - after)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::molecule::BondOrder;
    use crate::molecule::ShapeKind;
    use crate::testkit::{CANVAS, chord, run_frame, run_frame_with_modifiers};
    use crate::widget::Tool;

    fn frame(ctx: &egui::Context, editor: &mut ChemStructEditor, events: Vec<egui::Event>) {
        run_frame(ctx, CANVAS, editor, events);
    }

    fn point(ctx: &egui::Context, editor: &mut ChemStructEditor, at: [f32; 2]) {
        let at = editor.mol_to_screen(at, CANVAS.center());
        frame(ctx, editor, vec![egui::Event::PointerMoved(at)]);
        frame(ctx, editor, vec![egui::Event::PointerMoved(at)]);
    }

    fn key(ctx: &egui::Context, editor: &mut ChemStructEditor, spec: &str) {
        let (events, modifiers) = chord(spec);
        run_frame_with_modifiers(ctx, CANVAS, editor, events, modifiers);
        // A box that opened is laid out.
        frame(ctx, editor, Vec::new());
    }

    fn write(ctx: &egui::Context, editor: &mut ChemStructEditor, text: &str) {
        frame(ctx, editor, vec![egui::Event::Text(text.to_string())]);
    }

    /// An editor with `tool` and an arrow from `tail` to `head`, the pointer over its middle.
    fn over_arrow(tool: Tool, tail: [f32; 2], head: [f32; 2]) -> (egui::Context, ChemStructEditor, u32) {
        let ctx = egui::Context::default();
        let mut editor = ChemStructEditor { tool, ..Default::default() };
        let arrow = editor.molecule.add_arrow(tail, head, ArrowKind::Reaction);
        point(&ctx, &mut editor, [(tail[0] + head[0]) / 2.0, (tail[1] + head[1]) / 2.0]);
        (ctx, editor, arrow)
    }

    fn texts(editor: &ChemStructEditor) -> Vec<String> {
        editor.molecule.objects.iter().filter_map(PageObject::as_text).map(|t| t.text.clone()).collect()
    }

    fn boxes(editor: &ChemStructEditor) -> Vec<Bounds> {
        let measured = Ruler::new(&editor.config.style).measure(&editor.molecule).objects;
        let texts = editor.molecule.objects.iter().filter(|o| o.as_text().is_some());
        texts.map(|o| measured[&o.id()]).collect()
    }

    /// The backtick over the arrow, Tab between, Tab at the end: a text over it and one under it,
    /// centred, clear of it, a step each, in any tool, which stays.
    #[test]
    fn conditions_go_over_and_under_the_arrow() {
        for tool in [Tool::Select, Tool::Bond, Tool::Eraser, Tool::Arrow(ArrowKind::Reaction), Tool::Text] {
            let (ctx, mut editor, arrow) = over_arrow(tool.clone(), [-2.0, 0.0], [3.0, 0.0]);
            key(&ctx, &mut editor, "`");
            assert!(editor.text_edit.is_some(), "{tool}: the box is open");
            write(&ctx, &mut editor, "Pd(PPh_3)_4");
            key(&ctx, &mut editor, "Tab");
            assert_eq!(texts(&editor), ["Pd(PPh_3)_4"], "{tool}");
            assert!(editor.text_edit.as_ref().is_some_and(|e| e.text.is_empty()), "{tool}: the one below");
            write(&ctx, &mut editor, "dioxane");
            assert_eq!(editor.text_edit.as_ref().unwrap().text, "dioxane", "{tool}: it has the keyboard");
            key(&ctx, &mut editor, "Tab");
            assert!(editor.text_edit.is_none(), "{tool}: closed");
            assert_eq!(texts(&editor), ["Pd(PPh_3)_4", "dioxane"], "{tool}");
            assert_eq!(editor.tool, tool);
            assert_eq!(editor.undo_stack.len(), 2, "{tool}");

            let [above, below] = boxes(&editor)[..] else { panic!("{tool}: two boxes") };
            for b in [above, below] {
                assert!((b.center()[0] - 0.5).abs() < 1e-3, "{tool}: centred: {b:?}");
            }
            assert!(above.max[1] < -CLEAR && above.max[1] > -1.0, "{tool}: {above:?}");
            assert!(below.min[1] > CLEAR && below.min[1] < 1.0, "{tool}: {below:?}");
            let Some(PageObject::Arrow(a)) = editor.molecule.object_by_id(arrow) else { panic!("the arrow") };
            assert!(riding_on(a, &above).is_some_and(|near| near < 0.0), "{tool}: read as the arrow's");
            assert!(riding_on(a, &below).is_some_and(|near| near > 0.0), "{tool}: read as the arrow's");
            assert!(editor.undo());
            assert_eq!(texts(&editor), ["Pd(PPh_3)_4"], "{tool}");
        }
    }

    /// More lines over the arrow reach further up, more under it further down.
    #[test]
    fn lines_grow_away_from_the_arrow() {
        let (ctx, mut editor, _) = over_arrow(Tool::Bond, [-2.0, 0.0], [2.0, 0.0]);
        key(&ctx, &mut editor, "`");
        write(&ctx, &mut editor, "a");
        key(&ctx, &mut editor, "Shift+Enter");
        write(&ctx, &mut editor, "b");
        key(&ctx, &mut editor, "Tab");
        write(&ctx, &mut editor, "c");
        key(&ctx, &mut editor, "Shift+Enter");
        write(&ctx, &mut editor, "d");
        key(&ctx, &mut editor, "Enter");
        assert_eq!(texts(&editor), ["a\nb", "c\nd"]);
        let two = boxes(&editor);
        assert!(two[0].max[1] < 0.0 && two[1].min[1] > 0.0, "{two:?}");
        assert!((two[0].max[1] + two[1].min[1]).abs() < 0.2, "about as near on both sides: {two:?}");

        // Opened again, and a line more: it stays as near.
        key(&ctx, &mut editor, "`");
        assert_eq!(editor.text_edit.as_ref().unwrap().text, "a\nb");
        editor.text_edit.as_mut().unwrap().text = "a\nb\ne".to_string();
        key(&ctx, &mut editor, "Enter");
        assert_eq!(texts(&editor), ["a\nb\ne", "c\nd"]);
        let three = boxes(&editor)[0];
        assert!((three.max[1] - two[0].max[1]).abs() < 1e-3, "{three:?}, {two:?}");
        assert!(three.min[1] < two[0].min[1] - 0.2);
    }

    /// The texts an arrow has are opened again, none is added, and Shift+Tab goes back up.
    #[test]
    fn conditions_that_are_there_are_edited() {
        let (ctx, mut editor, _) = over_arrow(Tool::Select, [-2.0, 0.0], [2.0, 0.0]);
        editor.molecule.add_text([-1.0, -0.4], "over");
        editor.molecule.add_text([-1.0, 0.9], "under");
        let as_drawn = editor.molecule.clone();
        key(&ctx, &mut editor, "`");
        assert_eq!(editor.text_edit.as_ref().unwrap().text, "over");
        key(&ctx, &mut editor, "Tab");
        assert_eq!(editor.text_edit.as_ref().unwrap().text, "under");
        key(&ctx, &mut editor, "Shift+Tab");
        assert_eq!(editor.text_edit.as_ref().unwrap().text, "over");
        write(&ctx, &mut editor, "!");
        key(&ctx, &mut editor, "Escape");
        assert_eq!(editor.molecule, as_drawn, "nothing typed, and the last given up");
        assert!(editor.undo_stack.is_empty());
        key(&ctx, &mut editor, "`");
        write(&ctx, &mut editor, "!");
        key(&ctx, &mut editor, "Enter");
        assert_eq!(texts(&editor), ["over!", "under"]);
        assert_eq!(editor.undo_stack.len(), 1);
    }

    #[test]
    fn nothing_typed_leaves_nothing() {
        for close in [&["Tab", "Tab"][..], &["Enter"], &["Escape"], &["Tab", "Escape"], &["Shift+Tab"]] {
            let (ctx, mut editor, _) = over_arrow(Tool::Bond, [-2.0, 0.0], [2.0, 0.0]);
            key(&ctx, &mut editor, "`");
            for k in close {
                assert!(editor.text_edit.is_some());
                key(&ctx, &mut editor, k);
            }
            assert!(editor.text_edit.is_none(), "{close:?}");
            assert!(texts(&editor).is_empty() && editor.undo_stack.is_empty(), "{close:?}");
        }
        // Escape gives up only the box that is open; a click elsewhere keeps what is typed.
        let (ctx, mut editor, _) = over_arrow(Tool::Bond, [-2.0, 0.0], [2.0, 0.0]);
        key(&ctx, &mut editor, "`");
        write(&ctx, &mut editor, "kept");
        key(&ctx, &mut editor, "Tab");
        write(&ctx, &mut editor, "lost");
        key(&ctx, &mut editor, "Escape");
        assert_eq!(texts(&editor), ["kept"]);
        key(&ctx, &mut editor, "`");
        key(&ctx, &mut editor, "Tab");
        write(&ctx, &mut editor, "clicked");
        let pos = CANVAS.min + egui::vec2(20.0, 20.0);
        for pressed in [true, false] {
            let button = egui::PointerButton::Primary;
            let press = egui::Event::PointerButton { pos, button, pressed, modifiers: Default::default() };
            frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(pos), press]);
        }
        assert_eq!(texts(&editor), ["kept", "clicked"]);
        assert!(editor.molecule.atoms.is_empty(), "the click is spent on that");
    }

    /// All of it typed in one frame, as a macro or a slow computer has it.
    #[test]
    fn keys_of_one_frame_go_to_the_box_they_are_for() {
        let (ctx, mut editor, _) = over_arrow(Tool::Bond, [-2.0, 0.0], [2.0, 0.0]);
        let mut events = chord("`").0;
        events.insert(1, egui::Event::Text("`".into()));
        for (text, k) in [("over", "Tab"), ("under", "Enter")] {
            // A letter is a key and its text.
            events.extend(chord("o").0);
            events.push(egui::Event::Text(text.into()));
            events.extend(chord(k).0);
        }
        frame(&ctx, &mut editor, events);
        for _ in 0..6 {
            frame(&ctx, &mut editor, Vec::new());
        }
        assert_eq!(texts(&editor), ["over", "under"]);
        assert!(editor.text_edit.is_none());
    }

    /// An atom under the pointer has the key, and one the keyboard is on too, but for a pointer
    /// over the arrow. With the arrow selected alone the key needs no pointer.
    #[test]
    fn atoms_come_first() {
        let (ctx, mut editor, arrow) = over_arrow(Tool::Select, [-2.0, 0.0], [2.0, 0.0]);
        let atom = editor.molecule.add_atom("C".to_string(), [0.0, 0.0], 0);
        key(&ctx, &mut editor, "`");
        assert!(editor.label_edit.is_some() && editor.text_edit.is_none(), "an atom on the arrow");
        editor.label_edit = None;

        editor.molecule.atom_by_id_mut(atom).unwrap().pos = [0.0, 4.0];
        editor.hotspot_atom = Some(atom);
        frame(&ctx, &mut editor, Vec::new());
        key(&ctx, &mut editor, "`");
        assert!(editor.text_edit.is_some(), "the pointer is on the arrow");
        editor.text_edit = None;

        editor.selected_objects.insert(arrow);
        point(&ctx, &mut editor, [-4.0, -4.0]);
        key(&ctx, &mut editor, "`");
        assert!(editor.label_edit.is_some() && editor.text_edit.is_none(), "the hotspot");
        editor.label_edit = None;
        editor.hotspot_atom = None;
        frame(&ctx, &mut editor, Vec::new());
        key(&ctx, &mut editor, "`");
        assert!(editor.text_edit.is_some(), "the selected arrow");
        editor.text_edit = None;
        editor.selected_atoms.insert(atom);
        assert!(!editor.edit_conditions(), "not alone");
    }

    /// A menu's command is for the arrow selected, just drawn, or alone on the page, and for none where
    /// it cannot tell.
    #[test]
    fn the_menu_finds_the_arrow_meant() {
        let mut editor = ChemStructEditor { tool: Tool::Select, ..Default::default() };
        assert!(!editor.edit_conditions_from_menu(), "no arrow");
        let mut opened = |change: &mut dyn FnMut(&mut ChemStructEditor)| {
            change(&mut editor);
            let opened = editor.edit_conditions_from_menu();
            assert_eq!(opened, editor.text_edit.take().is_some());
            opened.then(|| editor.conditions.take().unwrap().arrow)
        };
        let arrow = |e: &mut ChemStructEditor, y: f32| e.molecule.add_arrow([0.0, y], [5.0, y], ArrowKind::Reaction);
        let mut ids = [0; 3];
        assert_eq!(opened(&mut |e| ids[0] = arrow(e, 0.0)), Some(ids[0]), "the only one");
        assert_eq!(opened(&mut |e| ids[1] = arrow(e, 5.0)), None, "one of two");
        let drawn = opened(&mut |e| {
            e.push_undo();
            ids[2] = arrow(e, 10.0);
        });
        assert_eq!(drawn, Some(ids[2]), "just drawn");
        assert_eq!(opened(&mut |e| _ = e.selected_objects.insert(ids[1])), Some(ids[1]), "selected");
        let with_atom = opened(&mut |e| {
            let atom = e.molecule.add_atom("C".to_string(), [0.0, 20.0], 0);
            e.selected_atoms.insert(atom);
        });
        assert_eq!(with_atom, Some(ids[1]), "whatever else is");
        assert_eq!(opened(&mut |e| _ = e.selected_objects.insert(ids[0])), None, "one of two selected");
        let later = opened(&mut |e| {
            e.selected_objects.clear();
            e.push_undo();
            e.molecule.atoms[0].charge = 1;
        });
        assert_eq!(later, None, "something else was done since");
    }

    /// A slanted or upright arrow has them beside its middle, all of them clear of its line.
    #[test]
    fn conditions_keep_clear_of_a_steep_arrow() {
        for (head, above) in [
            ([3.0, 3.0], [1.0, -1.0]),
            ([3.0, -3.0], [-1.0, -1.0]),
            ([0.0, 4.0], [-1.0, 0.0]),
            ([0.0, -4.0], [-1.0, 0.0]),
        ] {
            let (ctx, mut editor, arrow) = over_arrow(Tool::Bond, [0.0, 0.0], head);
            key(&ctx, &mut editor, "`");
            write(&ctx, &mut editor, "a long condition");
            key(&ctx, &mut editor, "Tab");
            write(&ctx, &mut editor, "another\none");
            key(&ctx, &mut editor, "Enter");
            let Some(PageObject::Arrow(a)) = editor.molecule.object_by_id(arrow) else { panic!("the arrow") };
            for (n, b) in boxes(&editor).into_iter().enumerate() {
                let near = riding_on(a, &b).unwrap_or_else(|| panic!("{head:?}: {b:?} is not the arrow's"));
                assert!(near.abs() > CLEAR, "{head:?}: {b:?}");
                let from = [b.center()[0] - head[0] / 2.0, b.center()[1] - head[1] / 2.0];
                let along = from[0] * above[0] + from[1] * above[1];
                assert_eq!(along > 0.0, n == 0, "{head:?}: the first above or at the left");
            }
        }
    }

    /// Of arrows drawn close together each has its own texts: those nearest to it, on both sides.
    #[test]
    fn a_text_is_of_the_nearest_arrow() {
        for (d, along) in [([0.0, 2.5], [6.0, 0.0]), ([2.5, 0.0], [0.0, 6.0]), ([-1.8, 1.8], [4.0, 4.0])] {
            for later_first in [false, true] {
                let ctx = egui::Context::default();
                let mut editor = ChemStructEditor { tool: Tool::Select, ..Default::default() };
                let mut arrows = [0, 1, 2].map(|k| [d[0] * k as f32, d[1] * k as f32]);
                if later_first {
                    arrows.reverse();
                }
                for t in arrows {
                    let head = [t[0] + along[0], t[1] + along[1]];
                    editor.molecule.add_arrow(t, head, ArrowKind::Reaction);
                }
                let mut typed = Vec::new();
                // Each has a text above and one below before the next, each of which must be a new one.
                for round in 0..2 {
                    for (n, t) in arrows.into_iter().enumerate() {
                        point(&ctx, &mut editor, [t[0] + along[0] / 2.0, t[1] + along[1] / 2.0]);
                        key(&ctx, &mut editor, "`");
                        for side in ["o", "u"] {
                            let what = format!("{d:?}, {later_first}, arrow {n}, {side}, round {round}");
                            let open = editor.text_edit.as_ref().unwrap_or_else(|| panic!("{what}: a box"));
                            let name = format!("{side}{n}");
                            assert_eq!(open.text, if round == 0 { "" } else { name.as_str() }, "{what}");
                            if round == 0 {
                                write(&ctx, &mut editor, &name);
                                typed.push(name);
                            }
                            key(&ctx, &mut editor, "Tab");
                        }
                    }
                }
                assert_eq!(texts(&editor), typed);
            }
        }
    }

    /// Over an arrow with a small structure there, a new text goes beyond that, in the middle still,
    /// and is opened again; where that is further than an arrow's texts are, it is where it was.
    #[test]
    fn new_conditions_keep_clear_of_a_structure() {
        for (elements, side) in [(&["O"][..], -1.0), (&["N", "C"], -1.0), (&["C", "O", "C"], 1.0), (&["Et_3N"], 1.0)] {
            let (ctx, mut editor, _) = over_arrow(Tool::Select, [-3.0, 0.0], [3.0, 0.0]);
            let mut last = None;
            for (k, element) in elements.iter().enumerate() {
                let x = (k as f32 - (elements.len() - 1) as f32 / 2.0) * 1.3;
                let atom = editor.molecule.add_atom(element.to_string(), [x, side * (0.8 + 0.75 * (k % 2) as f32)], 0);
                if let Some(last) = last.replace(atom) {
                    editor.molecule.add_bond(last, atom, BondOrder::Single);
                }
            }
            key(&ctx, &mut editor, "`");
            if side > 0.0 {
                key(&ctx, &mut editor, "Tab");
            }
            for typed in ["r", "eflux"] {
                write(&ctx, &mut editor, typed);
            }
            key(&ctx, &mut editor, "Enter");
            let [b] = boxes(&editor)[..] else { panic!("{elements:?}: one text") };
            assert!(b.center()[0].abs() < 1e-3, "{elements:?}: {b:?}");
            let labels = Ruler::new(&editor.config.style).measure(&editor.molecule).atoms;
            assert!(labels.values().all(|l| !l.overlaps(&b)), "{elements:?}: {b:?} over {labels:?}");
            for a in &editor.molecule.atoms {
                assert!(gap(&b, a.pos, a.pos) > 0.0 && a.pos[1].abs() < b.center()[1].abs(), "{elements:?}: {b:?}");
            }
            key(&ctx, &mut editor, "`");
            if side > 0.0 {
                key(&ctx, &mut editor, "Tab");
            }
            assert_eq!(editor.text_edit.as_ref().unwrap().text, "reflux", "{elements:?}");
        }

        let (ctx, mut editor, _) = over_arrow(Tool::Select, [-3.0, 0.0], [3.0, 0.0]);
        let mut place = |atoms: &[[f32; 2]]| {
            for &at in atoms {
                editor.molecule.add_atom("C".to_string(), at, 0);
            }
            key(&ctx, &mut editor, "`");
            write(&ctx, &mut editor, "heat");
            key(&ctx, &mut editor, "Enter");
            let b = boxes(&editor)[0];
            assert!(editor.undo());
            b
        };
        let free = place(&[]);
        assert_eq!(place(&[[0.0, -6.0], [2.9, -0.7]]), free, "nothing there in the way");
        assert_eq!(place(&[0.6, 1.2, 1.8, 2.4, 3.0, 3.6].map(|y| [0.0, -y])), free, "no room in reach");
    }

    /// Every straight arrow takes them, an arc, a curly arrow or a line does not; a double-click
    /// opens the box as well.
    #[test]
    fn which_arrows_take_conditions() {
        let ctx = egui::Context::default();
        let mut editor = ChemStructEditor { tool: Tool::Select, ..Default::default() };
        let mol = Molecule::default();
        for shape in ArrowShape::ALL {
            let shape_at = PageShapeAt::new(&mut editor, ShapeKind::Arrow(shape), &mol);
            assert_eq!(editor.edit_conditions_of(shape_at), shape != ArrowShape::Arc, "{shape:?}");
            editor.text_edit = None;
        }
        let line = PageShapeAt::new(&mut editor, ShapeKind::Line, &mol);
        assert!(!editor.edit_conditions_of(line));

        editor.molecule.objects.clear();
        editor.molecule.add_arrow([-2.0, 0.0], [2.0, 0.0], ArrowKind::Equilibrium);
        point(&ctx, &mut editor, [0.0, 0.0]);
        let pos = CANVAS.center();
        for pressed in [true, false, true, false] {
            let button = egui::PointerButton::Primary;
            frame(
                &ctx,
                &mut editor,
                vec![egui::Event::PointerButton { pos, button, pressed, modifiers: Default::default() }],
            );
        }
        assert!(editor.text_edit.is_some());
    }

    struct PageShapeAt;
    impl PageShapeAt {
        #[allow(clippy::new_ret_no_self)]
        fn new(editor: &mut ChemStructEditor, kind: ShapeKind, mol: &Molecule) -> u32 {
            let shape = crate::molecule::PageShape::new(kind, [-2.0, 0.0], [2.0, 0.0], mol);
            editor.molecule.push_object(PageObject::Shape(shape))
        }
    }

    /// They are page texts like any other: the reaction's own clean-up takes them for the arrow's,
    /// and CDXML brings them back centred where they are.
    #[test]
    fn conditions_are_ordinary_texts() {
        let (ctx, mut editor, _) = over_arrow(Tool::Bond, [3.0, 0.0], [8.0, 0.0]);
        for x in [0.0, 11.0] {
            let a = editor.molecule.add_atom("C".to_string(), [x, 1.0], 0);
            let b = editor.molecule.add_atom("O".to_string(), [x + 1.5, 1.0], 0);
            editor.molecule.add_bond(a, b, BondOrder::Single);
        }
        key(&ctx, &mut editor, "`");
        write(&ctx, &mut editor, "H_2O");
        key(&ctx, &mut editor, "Tab");
        write(&ctx, &mut editor, "25 °C");
        key(&ctx, &mut editor, "Enter");
        let before = boxes(&editor);
        assert!(editor.cleanup_reaction());
        assert_eq!(boxes(&editor), before, "they stay with their arrow");

        let cdxml = crate::molecule::cdx::molecule_to_cdxml(&editor.molecule);
        let back = crate::molecule::cdx::read_cdxml(&cdxml).expect("CDXML").molecule;
        let place = |m: &Molecule| -> Vec<_> {
            m.objects.iter().filter_map(PageObject::as_text).map(|t| (t.text.clone(), t.align, t.pos)).collect()
        };
        let shift = {
            let (a, b) = (editor.molecule.atoms[0].pos, back.atoms[0].pos);
            [b[0] - a[0], b[1] - a[1]]
        };
        for (was, is) in place(&editor.molecule).iter().zip(place(&back)) {
            assert_eq!((&was.0, was.1), (&is.0, is.1));
            for i in 0..2 {
                assert!((is.2[i] - was.2[i] - shift[i]).abs() < 0.02, "{was:?}, {is:?}, {shift:?}");
            }
        }
    }
}
