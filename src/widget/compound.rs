//! Naming structures and placing their labels ([`crate::molecule::compound`]) in the editor.
//!
//! A name is typed into the text box under the structure ([`ChemStructEditor::name_structure`]), as any text on
//! the page is, and changed there. After each edit the compounds are brought up to date with it
//! ([`Molecule::update_compounds`]) as part of its undo step; one that would bond a label, or write over it,
//! is taken back whole, by whatever tool or key it was made. What there is to tell is left in
//! [`ChemStructEditor::compound_notices`].

use std::collections::HashSet;

use super::{ChemStructEditor, TextEditState};
use crate::molecule::compound::compound_name;
use crate::molecule::{CompoundNotice, Molecule, PageObject, TextAlign};
use crate::widget::rich_text::RichText;

/// How far a label placed by a command is from everything else at least, in molecule units.
const CLEAR: f32 = 2.0;

/// The drawing as its compounds were last brought up to date with it.
#[derive(Debug, Clone)]
pub(super) struct Seen {
    molecule: Molecule,
    /// [`ChemStructEditor::edits`] then.
    edits: u64,
}

impl ChemStructEditor {
    /// Bring the compounds up to date with what was edited since they were. Returns whether that changed the
    /// drawing. [`update_layouts`](Self::update_layouts) does this.
    pub(super) fn update_compounds(&mut self) -> bool {
        if self.molecule.compounds().is_empty() && self.seen.is_none() {
            return false;
        }
        let busy = self.gesture.is_some()
            || self.label_edit.is_some()
            || self.text_edit.is_some()
            || self.table_edit.is_some()
            || self.is_cleaning();
        if busy {
            return false;
        }
        let Some(seen) = self.seen.take() else {
            self.see_compounds();
            return false;
        };
        if seen.molecule == self.molecule {
            self.seen = Some(Seen { edits: self.edits, ..seen });
            return false;
        }
        if seen.edits == self.edits || self.undo_stack.is_empty() {
            self.see_compounds();
            return false;
        }
        let changed = match self.molecule.update_compounds(&seen.molecule) {
            Ok(notices) => {
                let changed = !notices.is_empty() || !self.molecule.compounds().is_empty();
                self.compound_notices.extend(notices);
                if self.undo_stack.back() == Some(&self.molecule) {
                    self.drop_step();
                }
                changed
            }
            Err(refused) => {
                self.compound_notices.push(refused);
                let steps = (self.edits - seen.edits) as usize;
                let back = self.undo_stack.iter().rev().take(steps).position(|before| *before == seen.molecule);
                self.molecule = seen.molecule;
                for _ in 0..back.map_or(0, |k| k + 1) {
                    self.drop_step();
                }
                let mol = &self.molecule;
                self.selected_atoms.retain(|a| mol.atom_by_id(*a).is_some());
                self.hotspot_atom = self.hotspot_atom.filter(|a| mol.atom_by_id(*a).is_some());
                self.hovered_atom = self.hovered_atom.filter(|a| mol.atom_by_id(*a).is_some());
                self.hovered_bond = self.hovered_bond.filter(|b| mol.bond_by_id(*b).is_some());
                true
            }
        };
        self.see_compounds();
        changed
    }

    /// Something that is another after every edit, undo and redo: for a host to tell whether what it said of the
    /// drawing is over.
    pub fn change_mark(&self) -> (u64, usize, usize) {
        (self.edits, self.undo_stack.len(), self.redo_stack.len())
    }

    /// Take the compounds as up to date.
    pub(super) fn see_compounds(&mut self) {
        let any = !self.molecule.compounds().is_empty();
        self.seen = any.then(|| Seen { molecule: self.molecule.clone(), edits: self.edits });
    }

    /// The structure that is meant for a name: that of the selection, else of `atom`, else the one the
    /// keyboard is on, else the only one there is. By its first atom.
    fn structure_meant(&self, atom: Option<u32>) -> Option<u32> {
        let mol = &self.molecule;
        let selected = self.selection_atom_ids();
        let first = selected.first().copied().or(atom).or(self.hotspot_atom).filter(|&a| mol.atom_by_id(a).is_some());
        let Some(first) = first else {
            let structures = mol.structures();
            return (structures.len() == 1).then(|| structures[0][0]);
        };
        let whole: HashSet<u32> = mol.connected_atoms(first).into_iter().collect();
        selected.iter().all(|a| whole.contains(a)).then_some(first)
    }

    /// Whether [`name_structure`](Self::name_structure) has one structure to name.
    pub fn can_name_structure(&self, atom: Option<u32>) -> bool {
        self.structure_meant(atom).is_some_and(|a| self.molecule.compound_of_label(a).is_none())
    }

    /// The labels that a command for `atom` is for: those selected, else that one, else the one the keyboard
    /// is on.
    pub fn labels_meant(&self, atom: Option<u32>) -> Vec<u32> {
        let is_label = |a: &u32| self.molecule.compound_of_label(*a).is_some();
        let selected: Vec<u32> = self.selection_atom_ids().into_iter().filter(is_label).collect();
        if !selected.is_empty() {
            return selected;
        }
        atom.or(self.hotspot_atom).filter(is_label).into_iter().collect()
    }

    /// Open the text box for the name of the selected structure (or that of `atom`, or the only one), under it:
    /// the next free number, to be kept or typed over, or the name it has. False, with the reason in
    /// [`compound_notices`](Self::compound_notices), when there is not one structure to name.
    pub fn name_structure(&mut self, atom: Option<u32>) -> bool {
        let Some(atom) = self.structure_meant(atom) else {
            self.compound_notices.push(CompoundNotice::NotOneStructure);
            return false;
        };
        if let Some(label) = self.molecule.compound_of_label(atom) {
            self.compound_notices.push(CompoundNotice::LabelOfLabel(label.name.clone()));
            return false;
        }
        let named = self.molecule.compound_with(atom).map(|c| (c.caption, c.name.clone()));
        if let Some((Some(caption), _)) = named {
            self.edit_text(caption);
        } else {
            let name = named.map_or_else(|| self.molecule.next_compound_name(), |(_, name)| name);
            self.conditions = None;
            self.text_edit = Some(TextEditState {
                align: TextAlign::Center,
                text: RichText::plain(name).to_compact_markup(),
                names: Some(atom),
                ..TextEditState::new(self.molecule.caption_place(atom))
            });
        }
        if let Some(edit) = &mut self.text_edit {
            edit.pending_selection = Some(0..edit.text.lines().next().unwrap_or_default().chars().count());
        }
        true
    }

    /// Give the structure of atom `atom` the name typed into the box `edit`, whose text is `markup`, as one undo
    /// step. False, with the reason told, when it is no name for it.
    pub(super) fn commit_name(&mut self, atom: u32, edit: &TextEditState, markup: &str) -> bool {
        let plain: Vec<String> = markup.split('\n').map(|l| RichText::parse(l).chars().collect()).collect();
        let plain = plain.join("\n");
        let name = compound_name(&plain).ok_or(CompoundNotice::BadName(plain));
        let name = name.and_then(|name| self.molecule.can_name(atom, &name).map(|()| name));
        let name = match name {
            Ok(name) => name,
            Err(refused) => {
                self.compound_notices.push(refused);
                return false;
            }
        };
        self.push_undo();
        let id = self.molecule.add_text(edit.pos, self.styled_new_text(markup));
        if let Some(PageObject::Text(t)) = self.molecule.object_by_id_mut(id) {
            t.align = edit.align;
        }
        if let Ok((_, Some(notice))) = self.molecule.name_compound(atom, &name, Some(id)) {
            self.compound_notices.push(notice);
        }
        // What was done is what it is to be: nothing of it is to be told again.
        if self.seen.is_none() {
            self.see_compounds();
        }
        true
    }

    /// Put a label of compound `id` at `at`, or where there is room in view, and select it, as one undo
    /// step. Its atom.
    pub fn place_label(&mut self, id: u32, at: Option<[f32; 2]>) -> Option<u32> {
        self.molecule.compound_by_id(id)?;
        let at = match at {
            Some(at) => self.beside_atoms(at),
            None => self.room_in_view(),
        };
        self.cancel_cleanup();
        self.push_undo();
        let label = self.molecule.add_compound_label(id, at)?;
        self.selected_atoms = [label].into();
        self.selected_bonds.clear();
        self.selected_objects.clear();
        self.hotspot_atom = Some(label);
        self.hotspot_bond = None;
        Some(label)
    }

    /// `at`, or as near to its right as is on no atom.
    fn beside_atoms(&self, mut at: [f32; 2]) -> [f32; 2] {
        let on = |at: [f32; 2]| self.molecule.find_atom_near(at, CLEAR * 0.5).is_some();
        while on(at) {
            at[0] += CLEAR * 0.5;
        }
        at
    }

    /// The middle of the view, or as near to its right as nothing is in the way.
    fn room_in_view(&self) -> [f32; 2] {
        let middle = self.canvas.map(|c| c.center()).unwrap_or_default();
        let mut at = self.screen_to_mol(middle, middle);
        let atoms = self.molecule.atoms.iter().map(|a| a.pos);
        let taken: Vec<[f32; 2]> = atoms.chain(self.molecule.objects.iter().flat_map(|o| o.key_points())).collect();
        while taken.iter().any(|p| (p[0] - at[0]).hypot(p[1] - at[1]) < CLEAR) {
            at[0] += CLEAR;
        }
        at
    }

    /// Put the structures that `labels` stand for in their places, for good, as one undo step. False when
    /// none of them is a label.
    pub fn labels_to_structures(&mut self, labels: &[u32]) -> bool {
        let can = |&&a: &&u32| self.molecule.compound_of_label(a).is_some();
        let labels: Vec<u32> = labels.iter().filter(can).copied().collect();
        if labels.is_empty() {
            return false;
        }
        self.cancel_cleanup();
        self.push_undo();
        labels.into_iter().for_each(|label| _ = self.expand_compound(label));
        true
    }

    /// Put the structure that atom `label` stands for in its place. What pointed at the label points at that.
    pub(crate) fn expand_compound(&mut self, label: u32) -> bool {
        let Some(atoms) = self.molecule.expand_compound_label(label) else { return false };
        if self.selected_atoms.remove(&label) {
            self.selected_atoms.extend(&atoms);
        }
        for at in [&mut self.hotspot_atom, &mut self.hovered_atom] {
            if *at == Some(label) {
                *at = atoms.first().copied();
            }
        }
        true
    }

    /// Make atom `atom` the label of the compound that `typed` is the name of. `None` when it is no name here: it is
    /// written as any label, and so is one that also reads as something else on an atom that can be no label.
    /// False when it was refused: the atom is bonded, or in that very structure.
    pub(crate) fn write_compound_label(&mut self, atom: u32, typed: &str) -> Option<bool> {
        if self.molecule.compounds().is_empty() {
            return None;
        }
        let plain: String = RichText::parse(typed).chars().collect();
        let (id, name) = self.molecule.compound_named(&plain).map(|c| (c.id, c.name.clone()))?;
        if self.molecule.make_compound_label(atom, id) {
            return Some(true);
        }
        let reads = crate::molecule::elements::element_of_label(&plain).is_some()
            || crate::label_chain::resolve_label(&self.config, &plain).is_some()
            || crate::reaction::MolecularFormula::of_label(&plain).is_ok();
        if reads {
            return None;
        }
        let own = self.molecule.compound_with(atom).is_some_and(|c| c.id == id);
        self.compound_notices.push(if own {
            CompoundNotice::InItself(name)
        } else {
            CompoundNotice::LabelIsWhole(name)
        });
        Some(false)
    }

    /// The structure on the page that the label under the pointer stands for.
    pub(crate) fn pointed_source(&self) -> HashSet<u32> {
        let compound = self.hovered_atom.and_then(|a| self.molecule.compound_of_label(a));
        compound.map(|c| self.molecule.compound_source(c).into_iter().collect()).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests;
