//! Placing things over and under an arrow ([`crate::molecule::on_arrow`]) in the editor: what a host's
//! commands do, and what a drag that lets something go by an arrow comes to.

use super::ChemStructEditor;
use super::conditions::Conditions;
use super::interact::ObjectDrag;
use super::layout::Ruler;
use super::tools::Gesture;
use crate::molecule::on_arrow::{ARROW_GAPS, drop_on, length, off, out, straight};
use crate::molecule::reaction_cleanup::{Bounds, Extents, across};
use crate::molecule::{ArrowSide, LayoutCell, Molecule, PageArrow, PageObject};
use std::collections::HashSet;

/// Why nothing was placed on an arrow.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotPlaced {
    /// Nothing is selected that can be.
    Nothing,
    /// There is no straight arrow, or it cannot be told which of several is meant.
    NoArrow,
}

impl ChemStructEditor {
    /// Whether something in the drawing is put where it belongs after every edit.
    pub(super) fn lays_out(&self) -> bool {
        !self.molecule.layouts.is_empty() || !self.molecule.on_arrows.is_empty()
    }

    /// Place the structures the selection touches (each with its captions) and the selected texts,
    /// symbols and shapes over or under an arrow: centred on its shaft,
    /// one further out than the other as they are now, after what is there. They stay so, however the
    /// arrow or they change, until they are dragged away or [taken off](Self::take_off_arrow). They are as
    /// far off it as what is on the drawing's arrows already ([`placed_arrow_gap`](Self::placed_arrow_gap)),
    /// else [`arrow_gap`](Self::arrow_gap). One undo step; none where they are there already.
    ///
    /// The arrow is the one selected, else the one they are on already, else as for
    /// [`edit_conditions_from_menu`](Self::edit_conditions_from_menu).
    pub fn place_on_arrow(&mut self, side: ArrowSide) -> Result<usize, NotPlaced> {
        let (atoms, objects) = self.selected_things();
        let mol = &self.molecule;
        let extents = Ruler::new(&self.config.style).measure(mol);
        let mut what: Vec<LayoutCell> = Vec::new();
        for structure in mol.structures().into_iter().filter(|s| s.iter().any(|a| atoms.contains(a))) {
            let on: Vec<LayoutCell> = mol.on_arrows.iter().flat_map(|on| mol.pieces(&on.what, &extents)).collect();
            let mut cells = mol.layouts.iter().flat_map(|f| &f.cells).chain(&on);
            let captions = match cells.find(|c| c.atoms.contains(&structure[0])) {
                Some(cell) => cell.objects.clone(),
                None => mol.captions_under(&structure, &extents),
            };
            what.push(LayoutCell { atoms: structure, objects: captions });
        }
        let held: HashSet<u32> = what.iter().flat_map(|c| c.objects.iter().copied()).collect();
        for o in mol.objects.iter().filter(|o| objects.contains(&o.id()) && !held.contains(&o.id())) {
            if mol.stands_alone(o) && straight(o).is_none() && o.as_table().is_none() {
                what.push(LayoutCell { atoms: Vec::new(), objects: vec![o.id()] });
            }
        }
        if what.is_empty() {
            return Err(NotPlaced::Nothing);
        }
        let chosen = mol.objects.iter().any(|o| objects.contains(&o.id()) && straight(o).is_some());
        let on: HashSet<u32> =
            mol.on_arrow_with(&atoms, &objects).into_iter().map(|k| mol.on_arrows[k].arrow).collect();
        let already = on.iter().next().copied().filter(|_| !chosen && on.len() == 1);
        let id = already.or_else(|| self.arrow_meant()).ok_or(NotPlaced::NoArrow)?;
        let arrow = mol.object_by_id(id).and_then(straight).ok_or(NotPlaced::NoArrow)?;

        let n = out(&arrow, side);
        let far = |c: &LayoutCell| off(&arrow, n, mol.cell_box(c, &extents).outer.center());
        what.sort_by(|a, b| far(a).total_cmp(&far(b)));
        let (count, gap) = (what.len(), self.gap_here());
        self.cancel_cleanup();
        let before = self.molecule.clone();
        self.molecule.put_on_arrow(id, side, gap, usize::MAX, what);
        self.lay_out_as_step(before);
        Ok(count)
    }

    /// Have what is selected, or with an arrow selected all that is on it, be placed on no arrow any more.
    /// It stays where it is; what was on an arrow in a layout frame is a member of the frame from then on,
    /// next to the arrow's tail, as it would be in the way there. Of a structure cut in two, that is the
    /// half that is selected. One undo step; false when nothing of it is on one.
    pub fn take_off_arrow(&mut self) -> bool {
        let (atoms, objects) = self.selected_things();
        let mol = &self.molecule;
        let extents = Ruler::new(&self.config.style).measure(mol);
        let mut off: Vec<(u32, Vec<LayoutCell>)> = Vec::new();
        for on in &mol.on_arrows {
            let mut pieces = mol.pieces(&on.what, &extents);
            pieces.retain(|c| {
                self.selected_objects.contains(&on.arrow)
                    || c.atoms.iter().any(|a| atoms.contains(a))
                    || c.objects.iter().any(|o| objects.contains(o))
            });
            match off.iter_mut().find(|(arrow, _)| *arrow == on.arrow) {
                Some((_, all)) => all.extend(pieces),
                None => off.push((on.arrow, pieces)),
            }
        }
        off.retain(|(_, pieces)| !pieces.is_empty());
        if off.is_empty() {
            return false;
        }
        self.cancel_cleanup();
        let before = self.molecule.clone();
        for (arrow, pieces) in off {
            let atoms = pieces.iter().flat_map(|c| c.atoms.iter().copied()).collect();
            let objects = pieces.iter().flat_map(|c| c.objects.iter().copied()).collect();
            self.molecule.take_off_arrows(&atoms, &objects);
            self.molecule.put_beside_in_layout(arrow, pieces);
        }
        self.lay_out_as_step(before);
        true
    }

    /// Whether [`take_off_arrow`](Self::take_off_arrow) has anything to do.
    pub fn is_on_arrow(&self) -> bool {
        if self.molecule.on_arrows.is_empty() {
            return false;
        }
        let (atoms, objects) = self.selected_things();
        self.molecule.on_arrows.iter().any(|on| self.selected_objects.contains(&on.arrow))
            || !self.molecule.on_arrow_with(&atoms, &objects).is_empty()
    }

    /// The gap of what is on the arrows of this drawing (of the one placed last, should they differ), in
    /// points; `None` with nothing there.
    pub fn placed_arrow_gap(&self) -> Option<f32> {
        self.molecule.placed_gap()
    }

    /// The gap that what is placed next has: that of what is on the arrows of this drawing, so that they
    /// are alike, else [`arrow_gap`](Self::arrow_gap).
    pub(super) fn gap_here(&self) -> f32 {
        self.placed_arrow_gap().unwrap_or(self.arrow_gap)
    }

    /// Set [`arrow_gap`](Self::arrow_gap), for what is on the arrows of this drawing too: one undo step if
    /// that changes any. Returns whether it did.
    pub fn set_arrow_gap(&mut self, points: f32) -> bool {
        if !points.is_finite() {
            return false;
        }
        self.arrow_gap = points.clamp(*ARROW_GAPS.start(), *ARROW_GAPS.end());
        if self.molecule.on_arrows.iter().all(|on| on.gap == self.arrow_gap) {
            return false;
        }
        self.cancel_cleanup();
        let before = self.molecule.clone();
        self.molecule.on_arrows.iter_mut().for_each(|on| on.gap = self.arrow_gap);
        self.lay_out_as_step(before);
        true
    }

    /// Lay out what was changed since `before`, as an undo step if anything is changed then.
    fn lay_out_as_step(&mut self, before: Molecule) {
        self.lay_out(&HashSet::new());
        self.settle_near(&before);
        if self.molecule != before {
            self.record_layout_step(before);
        }
    }

    /// The atoms and page objects selected; of brackets and bonds, their atoms.
    fn selected_things(&self) -> (HashSet<u32>, HashSet<u32>) {
        let mut atoms: HashSet<u32> = self.selection_atom_ids().into_iter().collect();
        let brackets = self.molecule.brackets().filter(|b| self.selected_objects.contains(&b.id));
        atoms.extend(brackets.flat_map(|b| b.atoms.iter().copied()));
        (atoms, self.selected_objects.clone())
    }

    /// The new text `id` is the conditions `of` an arrow: it is placed there.
    pub(super) fn put_conditions(&mut self, of: Conditions, id: u32) {
        let what = LayoutCell { objects: vec![id], ..Default::default() };
        self.molecule.put_on_arrow(of.arrow, of.side, self.gap_here(), usize::MAX, vec![what]);
        self.unplaced = true;
    }

    /// Have what is on the arrow whose end is being dragged go along. Returns whether anything moved.
    pub(super) fn follow_arrow_end(&mut self) -> bool {
        let id = match self.gesture() {
            Some(Gesture::Object(ObjectDrag::ArrowEnd { id, .. } | ObjectDrag::ShapeHandle { id, .. })) => *id,
            _ => return false,
        };
        if self.molecule.on_arrow(id).next().is_none() {
            return false;
        }
        let mut ruler = Ruler::new(&self.config.style);
        self.molecule.place_on_arrows(&mut |mol| ruler.measure(mol))
    }
}

/// Where something being dragged would go on an arrow.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct ArrowDrop {
    pub(super) arrow: u32,
    pub(super) side: ArrowSide,
    /// After how many of those there.
    pub(super) at: usize,
    /// The room it will have.
    pub(super) room: Bounds,
}

impl ArrowDrop {
    /// Where `units`, being dragged, each with its box now, go if they are let go by one of the arrows:
    /// each has to be over or under it. `last` is where they went a moment ago. `extents` has the boxes on
    /// the page.
    pub(super) fn find(
        editor: &ChemStructEditor,
        units: &[(LayoutCell, Bounds)],
        extents: &Extents,
        last: Option<&ArrowDrop>,
    ) -> Option<Self> {
        let mol = &editor.molecule;
        let b = units.iter().map(|(_, b)| *b).reduce(Bounds::union)?;
        let objects: HashSet<u32> = units.iter().flat_map(|(c, _)| c.objects.iter().copied()).collect();
        let atoms: HashSet<u32> = units.iter().flat_map(|(c, _)| c.atoms.iter().copied()).collect();
        let dragged = || mol.objects.iter().filter(|o| objects.contains(&o.id()));
        if dragged().any(|o| straight(o).is_some() || o.as_table().is_some()) {
            return None;
        }
        let shapes = atoms.is_empty() && dragged().all(|o| o.as_shape().is_some());
        // A "+" belongs between the structures.
        if atoms.is_empty() && dragged().all(|o| o.as_text().is_some_and(|t| t.text.trim() == "+")) {
            return None;
        }
        // Nor is a box put round what is on an arrow, or dragged with what is in it, a thing on the arrow.
        let encloses = |outer: &Bounds, inner: &Bounds| {
            // A text's box is higher than its letters, which the box is drawn round.
            let slack = (inner.max[1] - inner.min[1]).min(inner.max[0] - inner.min[0]) * 0.25;
            (0..2).all(|k| outer.min[k] <= inner.min[k] + slack && outer.max[k] >= inner.max[k] - slack)
                && (0..2).any(|k| outer.max[k] - outer.min[k] > inner.max[k] - inner.min[k])
        };
        let is_shape = |c: &LayoutCell| {
            c.atoms.is_empty() && c.objects.iter().all(|o| mol.object_by_id(*o).is_some_and(|o| o.as_shape().is_some()))
        };
        let others = |k: usize| units.iter().enumerate().filter(move |(j, _)| *j != k).map(|(_, (_, b))| *b);
        let placed: Vec<Bounds> = (mol.on_arrows.iter().map(|on| &on.what))
            .filter(|c| !c.atoms.iter().any(|a| atoms.contains(a)) && !c.objects.iter().any(|o| objects.contains(o)))
            .map(|c| mol.cell_box(c, extents).outer)
            .collect();
        let round_a_thing = |(k, (c, b)): (usize, &(LayoutCell, Bounds))| {
            is_shape(c) && placed.iter().copied().chain(others(k)).any(|inner| encloses(b, &inner))
        };
        if units.iter().enumerate().any(round_a_thing) {
            return None;
        }
        // A box or a bracket put round the arrow is not on it.
        let round = |a: &PageArrow| {
            shapes && [a.tail, a.head].iter().all(|p| (0..2).all(|k| (b.min[k]..=b.max[k]).contains(&p[k])))
        };
        let place = |o: &PageObject| {
            let arrow = straight(o).filter(|a| !round(a))?;
            let staying = |c: &LayoutCell| LayoutCell {
                atoms: c.atoms.iter().copied().filter(|a| !atoms.contains(a)).collect(),
                objects: c.objects.iter().copied().filter(|o| !objects.contains(o)).collect(),
            };
            let there: Vec<(ArrowSide, Bounds)> = (mol.on_arrow(o.id()))
                .map(|on| (on.side, staying(&on.what)))
                .filter(|(_, what)| !what.is_empty())
                .map(|(side, what)| (side, mol.cell_box(&what, extents).outer))
                .collect();
            let (side, at) = drop_on(&arrow, &there, &b)?;
            let beside = |b: &Bounds| across(&arrow, b).is_some_and(|(t, ..)| (0.0..=length(&arrow)).contains(&t));
            if !units.iter().all(|(_, b)| beside(b)) {
                return None;
            }
            // Of two arrows, the one whose middle is nearer.
            let (along, _, _) = across(&arrow, &b)?;
            let away = (along - length(&arrow) * 0.5).hypot(off(&arrow, out(&arrow, side), b.center()));
            Some((away, o.id(), side, at))
        };
        let (_, arrow, side, at) = mol.objects.iter().filter_map(place).min_by(|a, b| a.0.total_cmp(&b.0))?;
        if let Some(last) = last.filter(|l| (l.arrow, l.side, l.at) == (arrow, side, at)) {
            return Some(last.clone());
        }
        // As it will be.
        let mut then = mol.clone();
        then.put_on_arrow(arrow, side, editor.gap_here(), at, units.iter().map(|(c, _)| c.clone()).collect());
        let mut ruler = Ruler::new(&editor.config.style);
        then.place_on_arrows(&mut |mol| ruler.measure(mol));
        let extents = ruler.measure(&then.part(&atoms, &objects));
        let room = units.iter().map(|(c, _)| then.cell_box(c, &extents).outer).reduce(Bounds::union)?;
        Some(Self { arrow, side, at, room })
    }
}
