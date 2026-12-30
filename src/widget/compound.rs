//! Naming structures and placing their labels ([`crate::molecule::compound`]) in the editor.
//!
//! A name is typed into the text box under the structure ([`ChemStructEditor::name_structure`]), as any text on
//! the page is, and changed there. After each edit the compounds are brought up to date with it
//! ([`Molecule::update_compounds`]) as part of its undo step; one that would bond a label, or write over it,
//! is taken back whole, by whatever tool or key it was made. What there is to tell is left in
//! [`ChemStructEditor::compound_notices`].
//!
//! In a text a label is a style of its characters ([`FormatChange::Label`]), put on and off like bold. Text that is
//! only typed is none, whatever it says. A label is one as long as it says the name: what is typed beside it is
//! not of it, and once anything in it is changed it is text again.

use std::collections::HashSet;
use std::ops::Range;

use super::{ChemStructEditor, TextEditState};
use crate::molecule::compound::compound_name;
use crate::molecule::{CompoundNotice, Molecule, PageObject, TextAlign};
use crate::widget::rich_text::{NEW_LABEL, RichText, Script, SpanStyle, has_labels};
use crate::widget::text_format::{FormatChange, apply_to, markup_of, markup_range, text_range};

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

    /// The structures on the page that the labels under the pointer stand for: an atom, or those in a text.
    pub(crate) fn pointed_source(&self) -> HashSet<u32> {
        if self.molecule.compounds().is_empty() {
            return HashSet::new();
        }
        let of_atom = self.hovered_atom.and_then(|a| self.molecule.compound_of_label(a)).map(|c| c.id);
        let text = self.hovered_object.and_then(|id| self.molecule.object_by_id(id)).and_then(PageObject::as_text);
        let of_text = text.map(|t| self.molecule.compounds_named(t)).unwrap_or_default();
        let all = of_atom.into_iter().chain(of_text).filter_map(|id| self.molecule.compound_by_id(id));
        all.flat_map(|c| self.molecule.compound_source(c)).collect()
    }

    // --- Labels in texts ---

    /// Whether the open text box can have labels in it: not the name of a structure, nor what stands beside a
    /// bracket.
    fn box_takes_labels(&self) -> bool {
        self.text_edit.as_ref().is_some_and(|edit| {
            let own = |id: u32| {
                self.molecule.object_by_id(id).is_some_and(|o| o.as_text().is_some())
                    && !self.molecule.compounds().iter().any(|c| c.caption == Some(id))
            };
            edit.names.is_none() && edit.id.is_none_or(own)
        })
    }

    /// Whether [`insert_label`](Self::insert_label) has a text to put one into.
    pub fn can_insert_label(&self) -> bool {
        self.box_takes_labels() && !self.molecule.compounds().is_empty()
    }

    /// Whether what is selected is the name of a structure, and [`FormatChange::Label`] can make it its label: the
    /// selection in the text box, or with none open the whole of every selected text.
    pub fn can_mark_label(&self) -> bool {
        let is_name = |text: &str| self.molecule.compound_named(text).is_some();
        if self.text_edit.is_some() {
            return self.box_takes_labels() && self.selected_in_box().is_some_and(|(_, text)| is_name(&text));
        }
        let mut texts = self.whole_texts().peekable();
        let caption = |id: u32| self.molecule.compounds().iter().any(|c| c.caption == Some(id));
        texts.peek().is_some() && texts.all(|(id, text)| is_name(&text) && !caption(id))
    }

    /// The selected texts, and what each says.
    fn whole_texts(&self) -> impl Iterator<Item = (u32, String)> {
        let texts = self.molecule.objects.iter().filter_map(PageObject::as_text);
        texts.filter(|t| self.selected_objects.contains(&t.id)).map(|t| (t.id, t.rich().chars().collect()))
    }

    /// What is selected in the text box, without the spaces around it: where it is in the characters of the text,
    /// and what it says.
    fn selected_in_box(&self) -> Option<(Range<usize>, String)> {
        let edit = self.text_edit.as_ref()?;
        let (rich, map) = RichText::parse_mapped(&edit.text);
        let range = text_range(&map, edit.selection.clone()?);
        let chars: Vec<char> = rich.chars().skip(range.start).take(range.len()).collect();
        let from = chars.iter().take_while(|c| c.is_whitespace()).count();
        let behind = chars[from..].iter().rev().take_while(|c| c.is_whitespace()).count();
        let range = range.start + from..range.end - behind;
        (!range.is_empty()).then(|| (range.clone(), rich.part(range).chars().collect()))
    }

    /// Have the selection be a label or, off, text: in the text box the label the cursor is behind, too.
    pub(super) fn mark_label(&mut self, on: bool) -> bool {
        if on && !self.can_mark_label() {
            return false;
        }
        let Some(edit) = &self.text_edit else {
            let mut texts: Vec<(u32, String)> = Vec::new();
            for t in self.molecule.objects.iter().filter_map(PageObject::as_text) {
                if self.selected_objects.contains(&t.id) {
                    let rich = t.rich();
                    let text = markup_of(&apply_to(&rich, 0..rich.char_count(), FormatChange::Label(on)));
                    texts.extend((text != t.text).then_some((t.id, text)));
                }
            }
            if texts.is_empty() {
                return false;
            }
            self.push_undo();
            for (id, text) in texts {
                if let Some(PageObject::Text(t)) = self.molecule.object_by_id_mut(id) {
                    t.text = text;
                }
            }
            return true;
        };
        let (rich, map) = RichText::parse_mapped(&edit.text);
        let selected = self.selected_in_box().map(|(range, _)| range);
        let cursor = edit.selection.clone().map_or(0, |s| text_range(&map, s).end);
        let range = selected.clone().or_else(|| {
            let mut labels = rich.labels().into_iter().map(|(range, _)| range);
            labels.find(|range| range.contains(&cursor) || range.end == cursor)
        });
        let Some(range) = range else { return false };
        let out = self.with_whole_labels(apply_to(&rich, range, FormatChange::Label(on)));
        self.write_in_box(&out, selected.unwrap_or(cursor..cursor));
        false
    }

    /// Put a label of compound `id` into the text box, over what is selected or where the cursor is, and the cursor
    /// behind it.
    pub fn insert_label(&mut self, id: u32) -> bool {
        let Some(name) = self.molecule.compound_by_id(id).map(|c| c.name.clone()) else { return false };
        let Some(edit) = self.text_edit.as_ref().filter(|_| self.box_takes_labels()) else { return false };
        let (rich, map) = RichText::parse_mapped(&edit.text);
        let end = rich.char_count();
        let at = edit.selection.clone().map_or(end..end, |s| text_range(&map, s));
        let at = self.selected_in_box().map_or(at.end..at.end, |(range, _)| range);
        let near = at.start.saturating_sub(usize::from(at.is_empty()));
        let style = rich.styles_in(near..near + 1).first().copied().unwrap_or_default();
        let style = SpanStyle { label: Some(NEW_LABEL), script: Script::Normal, ..style };
        let style = if style.is_symbol() { SpanStyle { font: None, ..style } } else { style };
        let behind = at.start + name.chars().count();
        let parts = rich.part(0..at.start).span(name, style);
        let out = rich.part(at.end..end).spans.into_iter().fold(parts, |out, s| out.span(s.text, s.style));
        self.write_in_box(&out, behind..behind);
        true
    }

    /// `rich` with nothing marked but what is the name of a structure.
    fn with_whole_labels(&self, rich: RichText) -> RichText {
        let takes = self.box_takes_labels();
        let labels = rich.labels().into_iter();
        let gone = labels.filter(|(_, name)| !takes || self.molecule.compound_named(name).is_none());
        rich.with_labels(&gone.map(|(range, _)| (range, None)).collect::<Vec<_>>())
    }

    /// Have the text box hold `rich`, with the characters `selected` selected.
    fn write_in_box(&mut self, rich: &RichText, selected: Range<usize>) {
        let Some(edit) = &mut self.text_edit else { return };
        let text = markup_of(rich);
        let (_, map) = RichText::parse_mapped(&text);
        let mut at = markup_range(&map, text.chars().count(), selected);
        if at.is_empty() {
            // Out of the groups that close there: what is typed next is not in them.
            at.end += text.chars().skip(at.end).take_while(|c| *c == '}').count();
            at.start = at.end;
        }
        edit.text = text;
        edit.selection = Some(at.clone());
        edit.pending_selection = Some(at);
    }

    /// After the text box changed `before` into the current text: what was typed in or beside a label is not of
    /// it, and what no longer says the name is no label. Pasted labels are.
    pub(super) fn typed_by_labels(&mut self, before: &str) {
        // Beside a bracket it is text.
        let bracket = |id: u32| matches!(self.molecule.object_by_id(id), Some(PageObject::Bracket(_)));
        let edit = self.text_edit.as_ref().filter(|e| has_labels(&e.text) && !e.id.is_some_and(bracket));
        let Some(edit) = edit else { return };
        let (old, new): (Vec<char>, Vec<char>) = (before.chars().collect(), edit.text.chars().collect());
        let prefix = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
        let suffix = old[prefix..].iter().rev().zip(new[prefix..].iter().rev()).take_while(|(a, b)| a == b).count();
        let inserted: String = new[prefix..new.len() - suffix].iter().collect();
        let (rich, map) = RichText::parse_mapped(&edit.text);
        let range = text_range(&map, prefix..new.len() - suffix);
        let mut out = rich.clone();
        if !range.is_empty() && !has_labels(&inserted) {
            out = apply_to(&out, range, FormatChange::Label(false));
        }
        let out = self.with_whole_labels(out);
        if out != rich {
            let cursor = edit.selection.clone().map_or(0, |s| text_range(&map, s).end);
            self.write_in_box(&out, cursor..cursor);
        }
    }

    /// What is copied from the text box is its text for other programs, without what marks the labels in it. Put into a
    /// text again ([`paste_labels`]) they are there.
    pub(super) fn copy_labels(&mut self, ctx: &egui::Context) {
        ctx.output_mut(|o| {
            for command in &mut o.commands {
                let egui::OutputCommand::CopyText(text) = command else { continue };
                self.copied_labels = has_labels(text).then(|| {
                    let marked = std::mem::take(text);
                    *text = markup_of(&RichText::parse_mapped(&marked).0.unmarked());
                    (text.clone(), marked)
                });
            }
        });
    }

    /// Tell of a text that was one of an arrow's and is none now that it is another, where a table shows what is
    /// there.
    pub(super) fn tell_off_arrow(&mut self, text: u32, was_at_arrow: bool) {
        let shown = |o: &PageObject| o.as_table().is_some_and(|t| t.written.is_some());
        if was_at_arrow && !self.is_at_arrow(text) && self.molecule.objects.iter().any(shown) {
            self.compound_notices.push(CompoundNotice::OffArrow);
        }
    }

    pub(super) fn is_at_arrow(&self, text: u32) -> bool {
        self.molecule.arrow_texts().iter().any(|t| t.id == text)
    }
}

/// The colour of the labels in a text that is pointed at or edited. On the screen alone.
pub(super) const LABEL_COLOR: egui::Color32 = egui::Color32::from_rgb(20, 130, 90);

/// Have what this frame pastes be `marked`, what was copied from a text box, where it says `plain`.
pub(super) fn paste_labels(ctx: &egui::Context, plain: &str, marked: &str) {
    ctx.input_mut(|i| {
        for event in &mut i.events {
            if let egui::Event::Paste(text) = event
                && text.replace('\r', "") == plain
            {
                marked.clone_into(text);
            }
        }
    });
}

/// Lays out the markup of a text box, `size` pixels high, with its labels on a ground of their own.
pub(super) fn box_layouter(
    size: f32,
) -> impl FnMut(&egui::Ui, &dyn egui::TextBuffer, f32) -> std::sync::Arc<egui::Galley> {
    move |ui, text, width| {
        let markup = text.as_str();
        let font_id = egui::FontId::new(size, super::fonts::drawing_family());
        let plain = egui::TextFormat { font_id, color: ui.visuals().text_color(), ..Default::default() };
        let on = egui::TextFormat { background: LABEL_COLOR.gamma_multiply(0.25), ..plain.clone() };
        let mut job = egui::text::LayoutJob::default();
        job.wrap.max_width = width;
        let mut at = 0;
        for line in markup.split_inclusive('\n') {
            let (rich, map) = RichText::parse_mapped(line);
            let bytes: Vec<usize> = line.char_indices().map(|(k, _)| k).chain([line.len()]).collect();
            let mut from = 0;
            for (range, _) in rich.labels() {
                let (start, end) = (bytes[map[range.start]], bytes[map[range.end - 1] + 1]);
                job.append(&markup[at + from..at + start], 0.0, plain.clone());
                job.append(&markup[at + start..at + end], 0.0, on.clone());
                from = end;
            }
            job.append(&markup[at + from..at + line.len()], 0.0, plain.clone());
            at += line.len();
        }
        ui.fonts_mut(|f| f.layout_job(job))
    }
}

#[cfg(test)]
mod tests;
