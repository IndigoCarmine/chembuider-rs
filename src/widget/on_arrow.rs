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
    /// [`arrow_gap`](Self::arrow_gap) clear of it, one further out than the other as they are now, after
    /// what is there. They stay so, however the arrow or they change, until they are dragged away or
    /// [taken off](Self::take_off_arrow). One undo step.
    ///
    /// The arrow is the one selected, else the one they are on already, else as for
    /// [`edit_conditions_from_menu`](Self::edit_conditions_from_menu).
    pub fn place_on_arrow(&mut self, side: ArrowSide) -> Result<usize, NotPlaced> {
        let (atoms, objects) = self.selected_things();
        let mol = &self.molecule;
        let extents = Ruler::new(&self.config.style).measure(mol);
        let mut what: Vec<LayoutCell> = Vec::new();
        for structure in mol.structures().into_iter().filter(|s| s.iter().any(|a| atoms.contains(a))) {
            let on = mol.on_arrows.iter().map(|on| &on.what);
            let mut cells = mol.layouts.iter().flat_map(|f| &f.cells).chain(on);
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
        let count = what.len();
        self.cancel_cleanup();
        let before = self.molecule.clone();
        self.molecule.put_on_arrow(id, side, self.arrow_gap, usize::MAX, what);
        self.lay_out_as_step(before);
        Ok(count)
    }

    /// Have what is selected, or with an arrow selected all that is on it, be placed on no arrow any more.
    /// It stays where it is. One undo step; false when nothing of it is on one.
    pub fn take_off_arrow(&mut self) -> bool {
        let (mut atoms, mut objects) = self.selected_things();
        for on in self.molecule.on_arrows.iter().filter(|on| self.selected_objects.contains(&on.arrow)) {
            atoms.extend(&on.what.atoms);
            objects.extend(&on.what.objects);
        }
        for k in self.molecule.on_arrow_with(&atoms, &objects) {
            atoms.extend(&self.molecule.on_arrows[k].what.atoms);
            objects.extend(&self.molecule.on_arrows[k].what.objects);
        }
        let mut without = self.molecule.clone();
        without.take_off_arrows(&atoms, &objects);
        if without == self.molecule {
            return false;
        }
        self.cancel_cleanup();
        let before = std::mem::replace(&mut self.molecule, without);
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

    fn lay_out_as_step(&mut self, before: Molecule) {
        self.lay_out(&HashSet::new());
        self.record_layout_step(before);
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
        self.molecule.put_on_arrow(of.arrow, of.side, self.arrow_gap, usize::MAX, vec![what]);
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
        // A box or a bracket put round the arrow is not on it.
        let round = |a: &PageArrow| {
            shapes && [a.tail, a.head].iter().all(|p| (0..2).all(|k| (b.min[k]..=b.max[k]).contains(&p[k])))
        };
        let place = |o: &PageObject| {
            let arrow = straight(o).filter(|a| !round(a))?;
            let own = |c: &LayoutCell| {
                c.atoms.iter().any(|a| atoms.contains(a)) || c.objects.iter().any(|o| objects.contains(o))
            };
            let there: Vec<(ArrowSide, Bounds)> = (mol.on_arrow(o.id()))
                .filter(|on| !own(&on.what))
                .map(|on| (on.side, mol.cell_box(&on.what, extents).outer))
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
        then.put_on_arrow(arrow, side, editor.arrow_gap, at, units.iter().map(|(c, _)| c.clone()).collect());
        let mut ruler = Ruler::new(&editor.config.style);
        then.place_on_arrows(&mut |mol| ruler.measure(mol));
        let extents = ruler.measure(&then.part(&atoms, &objects));
        let room = units.iter().map(|(c, _)| then.cell_box(c, &extents).outer).reduce(Bounds::union)?;
        Some(Self { arrow, side, at, room })
    }
}
