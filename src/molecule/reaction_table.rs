//! What a [`ReactionTable`] on the page shows: which structures are its columns, and the
//! stoichiometry computed for them.
//!
//! Columns are found from the drawing: structures before the arrow (and reagents over or under
//! it) are reactants, those after it products. After the reactants come the substances that the texts
//! over and under the arrow name ([`read_conditions`]); a table made before there were such columns
//! ([`ReactionTable::written`] is `None`) stays without them. The table stores only the entered values
//! ([`TableEntry`]), each tied to its structure by one atom, or to what is written by its name; the
//! numbers come from [`reaction::stoich`](crate::reaction::stoich), as in the reaction-scheme figure.

use std::collections::{HashMap, HashSet};

use super::Molecule;
use super::page::{ArrowKind, PageArrow, PageObject, PageText, ReactionTable, TableEntry, TextAlign, WrittenEntry};
use super::reaction_cleanup::{Bounds, caption_of, riding_on};
use crate::reaction::MolecularFormula;
use crate::reaction::conditions::{
    Amounts, Named, WrittenReagent, identity, is_list, plain_text, read_conditions_with,
};
use crate::reaction::edit::{CellRef, Field, ParseError, field_at, parse_value, set_field};
use crate::reaction::model::{Analysis, Mass, Product, Reactant};
use crate::reaction::table::{BlockKind, PRODUCT_ROWS, REACTANT_ROWS, TableBlock, product_cells, reactant_cells};

/// How far (molecule units) a structure may sit off the arrow's line and still be one of its
/// reactants or products: the line has to pass through the structure, give or take a bond.
pub(super) const SIDE_REACH: f32 = 1.5;
/// How far a reagent drawn over or under the arrow may be from its shaft.
const REAGENT_REACH: f32 = 3.0;
/// Gap between a reaction and a table inserted under it.
const INSERT_GAP: f32 = 1.5;
/// A caption's line spacing and the depth below its last baseline, in molecule units (of 10 pt text).
const CAPTION_LINE: f32 = 1.2;
const CAPTION_DESCENT: f32 = 0.2;
/// How high its letters are.
const CAPTION_ASCENT: f32 = 0.75;
/// How far a structure reaches past the middles of its atoms: half a letter's width and height.
const LABEL_REACH: [f32; 2] = [0.4, 0.4];

/// The structures a table's columns stand for, each as its atom ids (sorted), in column order.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TableColumns {
    pub reactants: Vec<Vec<u32>>,
    pub products: Vec<Vec<u32>>,
}

/// The connected structures of `mol`, each as its sorted atom ids, in the order of their
/// first atom.
pub fn structures(mol: &Molecule) -> Vec<Vec<u32>> {
    let mut adjacent: HashMap<u32, Vec<u32>> = HashMap::new();
    for b in &mol.bonds {
        adjacent.entry(b.begin).or_default().push(b.end);
        adjacent.entry(b.end).or_default().push(b.begin);
    }
    let mut seen: HashSet<u32> = HashSet::new();
    let mut out = Vec::new();
    for atom in &mol.atoms {
        if !seen.insert(atom.id) {
            continue;
        }
        let mut members = vec![atom.id];
        let mut queue = vec![atom.id];
        while let Some(a) = queue.pop() {
            for &n in adjacent.get(&a).into_iter().flatten() {
                if seen.insert(n) {
                    members.push(n);
                    queue.push(n);
                }
            }
        }
        members.sort_unstable();
        out.push(members);
    }
    out
}

/// The atom a column is tied to: the structure's first atom that is not a group's hydrogen.
fn anchor_of(mol: &Molecule, atoms: &[u32]) -> Option<u32> {
    atoms.iter().copied().find(|&id| mol.atom_by_id(id).is_some_and(|a| !a.group_h)).or_else(|| atoms.first().copied())
}

/// The structures of a reaction, by where they are.
#[derive(Default)]
struct Sides {
    before: Vec<Vec<u32>>,
    /// Over or under the arrow.
    on: Vec<Vec<u32>>,
    after: Vec<Vec<u32>>,
}

/// About the room a page text takes, in molecule units.
fn text_bounds(text: &PageText) -> Bounds {
    let width = super::cdx_page::text_width(text);
    let left = match text.align {
        TextAlign::Left => text.pos[0],
        TextAlign::Center => text.pos[0] - width / 2.0,
        TextAlign::Right => text.pos[0] - width,
    };
    let lines = text.text.split('\n').count() as f32;
    let bottom = text.pos[1] + (lines - 1.0) * CAPTION_LINE + CAPTION_DESCENT;
    Bounds { min: [left, text.pos[1] - CAPTION_ASCENT], max: [left + width, bottom] }
}

/// A structure measured in an arrow's frame: `t` along the arrow from its tail, `s` across it.
struct Placement {
    t_center: f32,
    s_min: f32,
    s_max: f32,
}

impl Placement {
    /// How far the structure is from the arrow's line (0 when the line crosses it).
    fn off_line(&self) -> f32 {
        if self.s_min <= 0.0 && self.s_max >= 0.0 { 0.0 } else { self.s_min.abs().min(self.s_max.abs()) }
    }
}

fn frame(arrow: &PageArrow) -> Option<([f32; 2], [f32; 2], f32)> {
    let d = [arrow.head[0] - arrow.tail[0], arrow.head[1] - arrow.tail[1]];
    let len = (d[0] * d[0] + d[1] * d[1]).sqrt();
    (len > 1e-6).then(|| ([d[0] / len, d[1] / len], [-d[1] / len, d[0] / len], len))
}

fn along(arrow: &PageArrow, u: [f32; 2], n: [f32; 2], p: [f32; 2]) -> (f32, f32) {
    let r = [p[0] - arrow.tail[0], p[1] - arrow.tail[1]];
    (r[0] * u[0] + r[1] * u[1], r[0] * n[0] + r[1] * n[1])
}

/// How far `arrow` is from the top edge of `table`, all those below it farther than any above; one may lie
/// `more` lower than others and be above it still.
fn table_distance(table: &ReactionTable, arrow: &PageArrow, more: f32) -> f32 {
    let at = table.pos;
    let mid = [(arrow.tail[0] + arrow.head[0]) / 2.0, (arrow.tail[1] + arrow.head[1]) / 2.0];
    // Arrows above the table come first; among them the closest.
    let below = if mid[1] <= at[1] + 1.0 + more { 0.0 } else { 1e6 };
    below + (mid[0] - at[0]).abs() * 0.25 + (mid[1] - at[1]).abs()
}

/// How far a structure is from an arrow's line.
pub(super) struct OffLine {
    /// Of its near side, positive on the side of `normal`; 0 where the line crosses it.
    pub(super) off: f32,
    pub(super) normal: [f32; 2],
    /// How far it may be to be read as part of the arrow's reaction ([`Molecule::reaction_sides`]).
    pub(super) reach: f32,
}

impl Molecule {
    /// How far the structure `atoms` is from the line of `arrow`. `None` for an arrow of no length.
    pub(super) fn off_line(&self, arrow: &PageArrow, atoms: &[u32]) -> Option<OffLine> {
        let (u, normal, len) = frame(arrow)?;
        let p = self.placement(arrow, u, normal, atoms);
        let off = if p.off_line() == 0.0 {
            0.0
        } else if p.s_min.abs() < p.s_max.abs() {
            p.s_min
        } else {
            p.s_max
        };
        let reach = if (0.0..=len).contains(&p.t_center) { REAGENT_REACH } else { SIDE_REACH };
        Some(OffLine { off, normal, reach })
    }

    fn placement(&self, arrow: &PageArrow, u: [f32; 2], n: [f32; 2], atoms: &[u32]) -> Placement {
        let (mut t_sum, mut s_min, mut s_max) = (0.0, f32::INFINITY, f32::NEG_INFINITY);
        for &id in atoms {
            let (t, across) = along(arrow, u, n, self.atom_by_id(id).map(|a| a.pos).unwrap_or_default());
            t_sum += t;
            s_min = s_min.min(across);
            s_max = s_max.max(across);
        }
        Placement { t_center: t_sum / atoms.len().max(1) as f32, s_min, s_max }
    }

    pub(super) fn arrows(&self) -> impl Iterator<Item = &PageArrow> {
        self.objects.iter().filter_map(PageObject::as_arrow)
    }

    /// The arrow whose reaction `table` describes: the one it names, else the arrow nearest to
    /// the table's top edge (a table sits under its reaction). `None` when there is no arrow, or the
    /// table's is known to be gone ([`ReactionTable::ARROW_GONE`]).
    pub fn reaction_table_arrow(&self, table: &ReactionTable) -> Option<&PageArrow> {
        if let Some(a) = table.arrow.and_then(|id| self.object_by_id(id)).and_then(PageObject::as_arrow) {
            return Some(a);
        }
        if table.arrow == Some(ReactionTable::ARROW_GONE) {
            return None;
        }
        let dist = |a: &PageArrow| table_distance(table, a, 0.0);
        self.arrows().min_by(|a, b| dist(a).total_cmp(&dist(b)))
    }

    /// Whether `own` is the arrow nearest to `table` whatever the rounding of a file does to their positions.
    pub(super) fn is_clearly_nearest(&self, table: &ReactionTable, own: &PageArrow) -> bool {
        const ROUNDING: f32 = 0.01;
        let far = table_distance(table, own, -ROUNDING) + ROUNDING;
        self.arrows().filter(|a| a.id != own.id).all(|a| table_distance(table, a, ROUNDING) > far)
    }

    /// The structures that `table` has entries for, in their order: its columns where it has no arrow to go by.
    pub(super) fn kept_columns(&self, table: &ReactionTable) -> TableColumns {
        let all = structures(self);
        let columns = |entries: &[TableEntry]| {
            let mut out: Vec<Vec<u32>> = Vec::new();
            for atom in entries.iter().filter_map(|e| e.atom) {
                let structure = all.iter().find(|s| s.binary_search(&atom).is_ok());
                out.extend(structure.filter(|s| !out.contains(s)).cloned());
            }
            out
        };
        TableColumns { reactants: columns(&table.reactants), products: columns(&table.products) }
    }

    /// The structures of the reaction that `table` is of, and its arrow.
    fn table_sides(&self, table: &ReactionTable) -> (Option<&PageArrow>, Sides) {
        if table.arrow == Some(ReactionTable::ARROW_GONE) {
            let TableColumns { reactants, products } = self.kept_columns(table);
            return (None, Sides { before: reactants, on: Vec::new(), after: products });
        }
        let arrow = self.reaction_table_arrow(table);
        (arrow, self.sides(arrow))
    }

    /// The substances that `entries` are of, where there is no arrow whose text says them.
    fn kept_reagents(&self, entries: &[WrittenEntry]) -> Vec<WrittenReagent> {
        let reagent = |e: &WrittenEntry| {
            let compound = self.compounds.iter().find(|c| Some(&c.key) == e.compound.as_ref());
            let named = compound.and_then(|c| {
                let formula = MolecularFormula::of(&*self.compound_structure(c.id)?);
                Some((0..e.name.chars().count(), Named { id: c.id, name: e.name.clone(), formula }))
            });
            let mut read = read_conditions_with(&e.name, named.as_slice()).into_iter();
            let one = read.next().filter(|one| one.name == e.name && read.next().is_none());
            let known = one.unwrap_or_else(|| WrittenReagent::unknown(e.name.clone()));
            WrittenReagent { amounts: Amounts::default(), compound: compound.map(|c| c.id), ..known }
        };
        entries.iter().map(reagent).collect()
    }

    /// Reactants (before the tail, or over/under the shaft) and products (after the head) of
    /// `arrow`, each side reaching only to the next arrow on the same line. What is placed on an arrow
    /// ([`OnArrow`](super::OnArrow)) is over or under that one, however far out, and of no other. With
    /// no arrow, every structure is a reactant.
    pub fn reaction_sides(&self, arrow: Option<&PageArrow>) -> TableColumns {
        let Sides { before: mut reactants, on, after: products } = self.sides(arrow);
        reactants.extend(on);
        TableColumns { reactants, products }
    }

    fn sides(&self, arrow: Option<&PageArrow>) -> Sides {
        let all = structures(self);
        let pos = |id: u32| self.atom_by_id(id).map(|a| a.pos).unwrap_or_default();
        let Some((arrow, (u, n, len))) = arrow.and_then(|a| Some((a, frame(a)?))) else {
            let mut reactants = all;
            let left = |s: &Vec<u32>| s.iter().map(|&id| pos(id)[0]).fold(f32::INFINITY, f32::min);
            reactants.sort_by(|a, b| left(a).total_cmp(&left(b)));
            return Sides { before: reactants, ..Sides::default() };
        };
        // Other arrows' midpoints in this arrow's frame: what blocks the view along the line.
        let others: Vec<(f32, f32)> = self
            .arrows()
            .filter(|a| a.id != arrow.id)
            .map(|a| along(arrow, u, n, [(a.tail[0] + a.head[0]) / 2.0, (a.tail[1] + a.head[1]) / 2.0]))
            .collect();
        let blocked = |from: f32, to: f32| {
            let (lo, hi) = (from.min(to), from.max(to));
            others.iter().any(|&(t, s)| t > lo && t < hi && s.abs() <= REAGENT_REACH)
        };
        let mut before: Vec<(f32, Vec<u32>)> = Vec::new();
        let mut over: Vec<(f32, Vec<u32>)> = Vec::new();
        let mut after: Vec<(f32, Vec<u32>)> = Vec::new();
        let placed: HashMap<u32, u32> =
            self.on_arrows.iter().flat_map(|on| on.what.atoms.iter().map(|&a| (a, on.arrow))).collect();
        for s in all {
            let p = self.placement(arrow, u, n, &s);
            if let Some(on) = placed.get(&s[0]) {
                if *on == arrow.id {
                    over.push((p.t_center, s));
                }
            } else if p.t_center < 0.0 {
                if p.off_line() <= SIDE_REACH && !blocked(p.t_center, 0.0) {
                    before.push((p.t_center, s));
                }
            } else if p.t_center > len {
                if p.off_line() <= SIDE_REACH && !blocked(len, p.t_center) {
                    after.push((p.t_center, s));
                }
            } else if p.off_line() <= REAGENT_REACH {
                over.push((p.t_center, s));
            }
        }
        let sorted = |mut v: Vec<(f32, Vec<u32>)>| {
            v.sort_by(|a, b| a.0.total_cmp(&b.0));
            v.into_iter().map(|(_, s)| s).collect::<Vec<_>>()
        };
        Sides { before: sorted(before), on: sorted(over), after: sorted(after) }
    }

    /// The substances the texts over and under `arrow` name, those above first. A text placed on an
    /// arrow is of that one and no other; one that only lies there is the arrow's as a structure is. The
    /// caption of a structure is neither; but between a structure over the arrow and the shaft a list of
    /// conditions ([`is_list`](crate::reaction::conditions::is_list)) is no caption.
    ///
    /// A label in them ([`super::compound`]) is read as the structure it stands for, as that is now.
    pub fn written_reagents(&self, arrow: &PageArrow) -> Vec<WrittenReagent> {
        let mut labels = Vec::new();
        let mut all = String::new();
        let mut from = 0;
        for text in self.texts_at(arrow) {
            let plain = plain_text(text);
            labels.extend(self.labels_in(text).into_iter().map(|(r, named)| (r.start + from..r.end + from, named)));
            from += plain.chars().count() + 1;
            all += &plain;
            all.push('\n');
        }
        read_conditions_with(all.trim_end_matches('\n'), &labels)
    }

    /// The texts over and under `arrow` that say what is there.
    fn texts_at(&self, arrow: &PageArrow) -> Vec<&PageText> {
        // What a structure is called is not said of an arrow it lies by.
        let captions: HashSet<u32> = self.compounds.iter().filter_map(|c| c.caption).collect();
        let on = |id: u32| self.on_arrows.iter().find(|on| on.what.objects.contains(&id));
        let mut structures: Option<Vec<(Bounds, Vec<u32>)>> = None;
        let mut texts: Vec<&PageText> = self
            .objects
            .iter()
            .filter_map(PageObject::as_text)
            .filter(|text| !text.is_blank() && !captions.contains(&text.id))
            .filter(|text| match on(text.id) {
                Some(on) => on.arrow == arrow.id && on.what.atoms.is_empty(),
                None => {
                    let own = text_bounds(text);
                    let Some(off) = riding_on(arrow, &own) else { return false };
                    // Between two rows it is of the arrow it is nearer to.
                    let nearer = |a: &PageArrow| riding_on(a, &own).is_some_and(|o| o.abs() < off.abs());
                    if self.arrows().any(nearer) {
                        return false;
                    }
                    let structures = structures.get_or_insert_with(|| {
                        let points = |s: Vec<u32>| s.into_iter().filter_map(|id| self.atom_by_id(id)).map(|a| a.pos);
                        let [dx, dy] = LABEL_REACH;
                        let room =
                            |b: Bounds| Bounds::new([b.min[0] - dx, b.min[1] - dy], [b.max[0] + dx, b.max[1] + dy]);
                        let bounds = |s: Vec<u32>| Some((room(Bounds::around(points(s.clone()))?), s));
                        self.structures().into_iter().filter_map(bounds).collect()
                    });
                    structures.iter().filter(|(bounds, _)| caption_of(bounds, &own)).all(|(bounds, atoms)| {
                        let further = riding_on(arrow, bounds).is_some_and(|s| s * off > 0.0 && s.abs() > off.abs());
                        further && {
                            let drawn = MolecularFormula::of(&self.substructure(atoms));
                            is_list(&plain_text(text), &drawn, &self.labels_in(text))
                        }
                    })
                }
            })
            .collect();
        texts.sort_by(|a, b| a.pos[1].total_cmp(&b.pos[1]).then(a.pos[0].total_cmp(&b.pos[0])));
        texts
    }

    /// All the texts at the arrows.
    pub(crate) fn arrow_texts(&self) -> Vec<&PageText> {
        self.arrows().flat_map(|a| self.texts_at(a)).collect()
    }

    pub fn reaction_table_columns(&self, table: &ReactionTable) -> TableColumns {
        let (_, Sides { before: mut reactants, on, after: products }) = self.table_sides(table);
        reactants.extend(on);
        TableColumns { reactants, products }
    }

    /// A copy of the atoms `atoms` and the bonds among them: one structure on its own, to take
    /// its formula from. A label is in it as one, with what it stands for.
    pub fn substructure(&self, atoms: &[u32]) -> Molecule {
        let keep: HashSet<u32> = atoms.iter().copied().collect();
        let mut m = Molecule::default();
        m.atoms = self.atoms.iter().filter(|a| keep.contains(&a.id)).cloned().collect();
        m.bonds = self.bonds.iter().filter(|b| keep.contains(&b.begin) && keep.contains(&b.end)).cloned().collect();
        m.compounds = self.compounds_labelled(&m.atoms);
        let ids = m.atoms.iter().map(|a| a.id).chain(m.bonds.iter().map(|b| b.id));
        m.next_id = ids.chain(m.compounds.iter().map(|c| c.id)).max().map_or(1, |x| x + 1);
        m
    }

    /// The structure a column is of: the atoms `atoms` with the brackets on them, which say how often what is in
    /// them counts.
    fn column_structure(&self, atoms: &[u32]) -> Molecule {
        let mut m = self.substructure(atoms);
        let on_it = |b: &super::Bracket| !b.atoms.is_empty() && b.atoms.iter().all(|a| atoms.contains(a));
        let brackets: Vec<PageObject> =
            self.brackets().filter(|b| on_it(b)).cloned().map(PageObject::Bracket).collect();
        m.next_id = brackets.iter().map(|b| b.id() + 1).fold(m.next_id, u32::max);
        m.objects = brackets;
        m
    }
}

/// `entries` matched to `structures`: each structure takes the entry tied to one of its atoms,
/// else the next entry tied to none (read from a file), else a blank one; every entry comes
/// back tied to its structure's anchor atom. Entries whose structure is gone are dropped.
pub fn match_entries(mol: &Molecule, entries: &[TableEntry], structures: &[Vec<u32>]) -> Vec<TableEntry> {
    let mut used = vec![false; entries.len()];
    let mut out: Vec<Option<TableEntry>> = vec![None; structures.len()];
    for (k, s) in structures.iter().enumerate() {
        if let Some(i) = entries
            .iter()
            .enumerate()
            .position(|(i, e)| !used[i] && e.atom.is_some_and(|a| s.binary_search(&a).is_ok()))
        {
            used[i] = true;
            out[k] = Some(entries[i].clone());
        }
    }
    let mut free = entries.iter().enumerate().filter(|(_, e)| e.atom.is_none()).map(|(i, _)| i);
    for (k, s) in structures.iter().enumerate() {
        let mut entry = match out[k].take() {
            Some(e) => e,
            None => free.find(|&i| !used[i]).map(|i| entries[i].clone()).unwrap_or_default(),
        };
        entry.atom = anchor_of(mol, s);
        out[k] = Some(entry);
    }
    out.into_iter().map(|e| e.expect("filled above")).collect()
}

/// For each of the substances written, which of `entries` is its own: a compound of the drawing has those with its
/// key (`keys`, for each of `written`), and any other substance those of its name, whichever of its names that
/// is. Of several it is the one of which the text said the same; where that does not tell, none is, rather
/// than another's.
fn own_entries(entries: &[WrittenEntry], written: &[WrittenReagent], keys: &[Option<String>]) -> Vec<Option<usize>> {
    let mut own = vec![None; written.len()];
    let mut used = vec![false; entries.len()];
    let keyed = |k: usize| keys[k].is_some() && entries.iter().any(|e| e.compound == keys[k]);
    let keyed: Vec<bool> = (0..written.len()).map(keyed).collect();
    let same = |e: &WrittenEntry, k: usize| match (&e.compound, keyed[k]) {
        // One typed before the compound had its name goes by that, as long as there is no other.
        (None, false) => identity(&e.name) == identity(&written[k].name),
        (Some(key), true) => Some(key) == keys[k].as_ref(),
        _ => false,
    };
    for (k, w) in written.iter().enumerate() {
        let exact = (0..entries.len()).find(|&i| !used[i] && same(&entries[i], k) && entries[i].said == w.amounts);
        if let Some(i) = exact {
            used[i] = true;
            own[k] = Some(i);
        }
    }
    for k in 0..written.len() {
        if own[k].is_some() {
            continue;
        }
        let left: Vec<usize> = (0..entries.len()).filter(|&i| !used[i] && same(&entries[i], k)).collect();
        let alike = |o: usize| keys[o] == keys[k] && (keys[k].is_some() || same_name(&written[o], &written[k]));
        let others = (0..written.len()).filter(|&o| own[o].is_none() && alike(o)).count();
        // Those of a file that does not tell are in the order of the text.
        let untold = left.iter().all(|&i| entries[i].said == Amounts::default());
        if let [first, rest @ ..] = &left[..]
            && ((rest.is_empty() && others == 1) || untold)
        {
            used[*first] = true;
            own[k] = Some(*first);
        }
    }
    own
}

fn same_name(a: &WrittenReagent, b: &WrittenReagent) -> bool {
    identity(&a.name) == identity(&b.name)
}

/// What was typed for each of the substances written, whose compounds have the keys `keys`.
fn match_written(entries: &[WrittenEntry], written: &[WrittenReagent], keys: &[Option<String>]) -> Vec<TableEntry> {
    let entry = |i: Option<usize>| i.map(|i| entries[i].entry.clone()).unwrap_or_default();
    own_entries(entries, written, keys).into_iter().map(entry).collect()
}

/// What was typed for each of the substances written, by its name or its key.
fn written_entries(written: &[WrittenReagent], keys: &[Option<String>], entries: &[TableEntry]) -> Vec<WrittenEntry> {
    let entry = |((w, key), e): ((&WrittenReagent, &Option<String>), &TableEntry)| WrittenEntry {
        name: w.name.clone(),
        entry: e.clone(),
        said: w.amounts,
        compound: key.clone(),
    };
    written.iter().zip(keys).zip(entries).map(entry).collect()
}

impl Molecule {
    /// The key of the compound that each of `written` is.
    pub(super) fn written_keys(&self, written: &[WrittenReagent]) -> Vec<Option<String>> {
        let key = |w: &WrittenReagent| Some(self.compound_by_id(w.compound?)?.key.clone());
        written.iter().map(key).collect()
    }

    /// Have the values typed for a compound of the drawing be its own by its key, those that go by its name still:
    /// before that is another.
    pub(super) fn tie_written_entries(&mut self) {
        if self.compounds.is_empty() {
            return;
        }
        let untied = |e: &WrittenEntry| e.compound.is_none();
        for i in 0..self.objects.len() {
            let PageObject::Table(table) = &self.objects[i] else { continue };
            let Some(entries) = table.written.as_ref().filter(|e| e.iter().any(untied)) else { continue };
            let written = self.reaction_table_arrow(table).map(|a| self.written_reagents(a)).unwrap_or_default();
            let keys = self.written_keys(&written);
            let own = own_entries(entries, &written, &keys);
            let ties: Vec<(usize, String)> =
                own.into_iter().zip(keys).filter_map(|(i, key)| Some((i?, key?))).collect();
            let PageObject::Table(table) = &mut self.objects[i] else { continue };
            for (k, key) in ties {
                table.written.iter_mut().flatten().skip(k).take(1).for_each(|e| e.compound = Some(key.clone()));
            }
        }
    }

    /// Call compound `id`, which is `old` still, `new` wherever a text has a label of it. A text at an arrow that
    /// grows so far that it would be no more keeps its middle.
    pub(super) fn rename_in_texts(&mut self, id: u32, new: &str) {
        let mut texts: Vec<(u32, Vec<_>)> = Vec::new();
        for t in self.objects.iter().filter_map(PageObject::as_text) {
            let own = |name: &str| self.compound_in(t.id, name).is_some_and(|c| c.id == id);
            let ranges: Vec<_> = t.labels().into_iter().filter(|(_, name)| own(name)).map(|(range, _)| range).collect();
            if !ranges.is_empty() {
                texts.push((t.id, ranges));
            }
        }
        if texts.is_empty() {
            return;
        }
        let at_arrows = |m: &Self| m.arrow_texts().iter().map(|t| t.id).collect::<HashSet<u32>>();
        let before = at_arrows(self);
        let mut grown: Vec<(u32, f32)> = Vec::new();
        for (text, ranges) in texts {
            let Some(PageObject::Text(t)) = self.object_by_id_mut(text) else { continue };
            let was = super::cdx_page::text_width(t);
            t.relabel(&ranges.into_iter().map(|range| (range, new.to_owned())).collect::<Vec<_>>());
            let by = super::cdx_page::text_width(t) - was;
            grown.push((
                text,
                match t.align {
                    TextAlign::Left => -by / 2.0,
                    TextAlign::Center => 0.0,
                    TextAlign::Right => by / 2.0,
                },
            ));
        }
        let after = at_arrows(self);
        for (text, by) in grown.into_iter().filter(|(id, _)| before.contains(id) && !after.contains(id)) {
            if let Some(PageObject::Text(t)) = self.object_by_id_mut(text) {
                t.pos[0] += by;
            }
        }
    }
}

/// The names of the values [`written_tag`] says were typed.
const TYPED: [&str; 5] = ["eq", "mass", "weight", "molarity", "volume"];

/// Before the key of a compound of the drawing, among the values that were typed.
const KEY: &str = "key=";

/// What the grid of a file says of the column of `name`: the name, and behind a tab which of its values were
/// typed and are not the text's, and the key of the compound of the drawing that it is.
pub(super) fn written_tag(name: &str, entry: &TableEntry, key: Option<&str>) -> String {
    let values = [entry.equivalents, entry.sample_mass, entry.percent_weight, entry.molarity, entry.volume];
    let typed = TYPED.into_iter().zip(values).filter(|(_, v)| v.is_some()).map(|(name, _)| name.to_string());
    let typed: Vec<String> = typed.chain(key.map(|key| format!("{KEY}{key}"))).collect();
    format!("{name}\t{}", typed.join(","))
}

/// Of the columns a file's grid says are of what is written at the arrow
/// ([`ReactionTable::written`]), take what the text says itself: that was not typed. A column is never taken
/// for one of those by what it shows. Their names are as [`written_tag`] wrote them.
pub(crate) fn adopt_written(mol: &mut Molecule) {
    for i in 0..mol.objects.len() {
        let PageObject::Table(table) = &mol.objects[i] else { continue };
        let Some(entries) = &table.written else { continue };
        let written = mol.reaction_table_arrow(table).map(|a| mol.written_reagents(a)).unwrap_or_default();
        let mut entries = entries.clone();
        let keys = mol.written_keys(&written);
        let mut used = vec![false; written.len()];
        for WrittenEntry { name, entry, said: told, compound } in &mut entries {
            entry.formula = None;
            entry.fragment = None;
            let typed: Option<Vec<String>> =
                name.split_once('\t').map(|(_, t)| t.split(',').map(String::from).collect());
            if let Some((own, _)) = name.split_once('\t') {
                *name = own.to_string();
            }
            *compound = typed.iter().flatten().find_map(|t| t.strip_prefix(KEY)).map(String::from);
            let own = |(k, w): (usize, &WrittenReagent)| {
                !used[k]
                    && match compound {
                        Some(key) => keys[k].as_ref() == Some(key),
                        None => identity(&w.name) == identity(name),
                    }
            };
            let Some(k) = written.iter().enumerate().position(own) else { continue };
            used[k] = true;
            let said = written[k].amounts;
            *told = said;
            for (what, (value, said)) in TYPED.into_iter().zip([
                (&mut entry.equivalents, said.equivalents),
                (&mut entry.sample_mass, said.sample_mass),
                (&mut entry.percent_weight, said.percent_weight),
                (&mut entry.molarity, said.molarity),
                (&mut entry.volume, said.volume),
            ]) {
                if typed.as_ref().is_some_and(|typed| typed.iter().any(|t| t == what)) {
                    continue;
                }
                let near = |a: f64, b: f64| (a - b).abs() <= 1e-9 * a.abs().max(b.abs());
                *value = value.filter(|v| !said.is_some_and(|s| near(*v, s)));
            }
        }
        let PageObject::Table(table) = &mut mol.objects[i] else { continue };
        table.written = Some(entries);
    }
}

/// What the text says of a substance, but for what `typed` contradicts: another mass, volume or number of
/// equivalents than the one that was typed says how much there is.
fn beside_typed(said: Amounts, typed: &TableEntry) -> Amounts {
    let mut said = said;
    if typed.equivalents.is_some() || typed.sample_mass.is_some() {
        said.sample_mass = None;
        said.volume = None;
    }
    if typed.volume.is_some() {
        said.sample_mass = None;
    }
    let measured = typed.volume.is_some() && (said.molarity.or(typed.molarity).or(typed.density)).is_some();
    if typed.sample_mass.is_some() || measured {
        said.equivalents = None;
    }
    said
}

/// A column of the analysis with the values of `e`.
fn reactant(molecule: Molecule, e: &TableEntry) -> Reactant {
    Reactant {
        limiting: e.limiting,
        equivalents: e.equivalents,
        sample_mass: e.sample_mass.map(Mass::grams),
        percent_weight: e.percent_weight,
        molarity: e.molarity,
        density: e.density,
        volume: e.volume,
        ..Reactant::new(molecule)
    }
}

/// A table resolved against the drawing: its columns' structures and entries, and the
/// stoichiometry they make.
#[derive(Debug, Clone)]
pub struct TableState {
    pub columns: TableColumns,
    /// The substances written over and under the arrow: the reactant columns after those of
    /// [`columns`](Self::columns).
    pub written: Vec<WrittenReagent>,
    /// What was typed, for each reactant column.
    pub reactants: Vec<TableEntry>,
    pub products: Vec<TableEntry>,
    /// What was typed and, for what is written, what the text says where nothing was.
    pub analysis: Analysis,
}

impl TableState {
    pub fn of(mol: &Molecule, table: &ReactionTable) -> Self {
        let (arrow, Sides { before, on, after }) = mol.table_sides(table);
        let main = before.len();
        let columns = TableColumns { reactants: before.into_iter().chain(on).collect(), products: after };
        let mut reactants = match_entries(mol, &table.reactants, &columns.reactants);
        let products = match_entries(mol, &table.products, &columns.products);
        let mut analysis = Analysis::new();
        for (k, (atoms, e)) in columns.reactants.iter().zip(&reactants).enumerate() {
            let mut r = reactant(mol.column_structure(atoms), e);
            r.reagent = table.written.is_some() && k >= main;
            analysis.add_reactant(r);
        }
        let written = match (&table.written, arrow) {
            (Some(_), Some(arrow)) => mol.written_reagents(arrow),
            (Some(entries), None) if table.arrow == Some(ReactionTable::ARROW_GONE) => mol.kept_reagents(entries),
            _ => Vec::new(),
        };
        let keys = mol.written_keys(&written);
        let typed = match_written(table.written.as_deref().unwrap_or_default(), &written, &keys);
        for (w, e) in written.iter().zip(&typed) {
            let mut r = reactant(Molecule::default(), e);
            r.name = Some(w.name.clone());
            r.text_formula = Some(w.formula.clone().unwrap_or_default());
            r.reagent = true;
            // What is typed goes before what is written.
            let said = beside_typed(w.amounts, e);
            r.equivalents = r.equivalents.or(said.equivalents);
            r.sample_mass = r.sample_mass.or(said.sample_mass.map(Mass::grams));
            r.percent_weight = r.percent_weight.or(said.percent_weight);
            r.molarity = r.molarity.or(said.molarity);
            r.volume = r.volume.or(said.volume);
            r.unclear_content = w.unclear && e.percent_weight.is_none() && e.molarity.is_none();
            analysis.add_reactant(r);
        }
        reactants.extend(typed);
        for (atoms, e) in columns.products.iter().zip(&products) {
            let mut p = Product::new(mol.column_structure(atoms));
            p.equivalents = e.equivalents;
            p.percent_completion = e.percent_completion;
            p.measured_mass = e.measured_mass.map(Mass::grams);
            p.purity = e.purity;
            analysis.add_product(p);
        }
        Self { columns, written, reactants, products, analysis }
    }

    /// The two blocks of cells, *Reactants* then *Products* — both always, as ChemDraw draws
    /// them, even with no column under one.
    pub fn blocks(&self) -> [TableBlock; 2] {
        let result = self.analysis.compute();
        [
            TableBlock {
                kind: BlockKind::Reactants,
                title: "Reactants".into(),
                row_labels: REACTANT_ROWS.iter().map(|s| s.to_string()).collect(),
                columns: result.reactants.iter().map(reactant_cells).collect(),
            },
            TableBlock {
                kind: BlockKind::Products,
                title: "Products".into(),
                row_labels: PRODUCT_ROWS.iter().map(|s| s.to_string()).collect(),
                columns: result.products.iter().map(product_cells).collect(),
            },
        ]
    }

    /// The quantities each reactant column shows as entered, typed or written.
    pub(crate) fn shown_entries(&self) -> Vec<TableEntry> {
        let entry = |r: &Reactant| TableEntry {
            limiting: r.limiting,
            equivalents: r.equivalents,
            sample_mass: r.sample_mass.map(Mass::as_grams),
            percent_weight: r.percent_weight,
            molarity: r.molarity,
            density: r.density,
            volume: r.volume,
            ..TableEntry::default()
        };
        self.analysis.reactants.iter().map(entry).collect()
    }

    /// The entries as they stand after `cell` of the analysis was edited.
    fn entries_from_analysis(&mut self, cell: CellRef) {
        let structures = self.columns.reactants.len();
        for (k, (e, r)) in self.reactants.iter_mut().zip(&self.analysis.reactants).enumerate() {
            e.limiting = r.limiting;
            // Of what is written only the value typed is an entry: the others still go by the text.
            let field = |row: Field| {
                k < structures || (cell.block == BlockKind::Reactants && cell.column == k && cell.field() == Some(row))
            };
            let put = |to: &mut Option<f64>, row: Field, value: Option<f64>| {
                if field(row) {
                    *to = value;
                }
            };
            put(&mut e.equivalents, Field::Equivalents, r.equivalents);
            put(&mut e.sample_mass, Field::SampleMass, r.sample_mass.map(Mass::as_grams));
            put(&mut e.percent_weight, Field::PercentWeight, r.percent_weight);
            put(&mut e.molarity, Field::Molarity, r.molarity);
            put(&mut e.density, Field::Density, r.density);
            put(&mut e.volume, Field::Volume, r.volume);
        }
        for (e, p) in self.products.iter_mut().zip(&self.analysis.products) {
            e.equivalents = p.equivalents;
            e.percent_completion = p.percent_completion;
            e.measured_mass = p.measured_mass.map(Mass::as_grams);
            e.purity = p.purity;
        }
    }

    /// Each column's formula as plain text (`C13H12OS`), reactants then products; of a written reagent
    /// with none, its name.
    pub fn formulas(&self) -> (Vec<String>, Vec<String>) {
        let formula = |r: &Reactant| {
            let formula = r.formula();
            let name = r.name.clone().filter(|_| r.reagent && r.text_formula.is_some() && formula.is_empty());
            name.unwrap_or_else(|| formula.plain())
        };
        (
            self.analysis.reactants.iter().map(formula).collect(),
            self.analysis.products.iter().map(|p| crate::reaction::MolecularFormula::of(&p.molecule).plain()).collect(),
        )
    }
}

/// What a double-click on a table cell does.
#[derive(Debug, Clone, PartialEq)]
pub enum CellAction {
    /// The cell shows a computed value: nothing to edit.
    ReadOnly,
    /// `Limiting?`: toggled in place.
    Toggle,
    /// A typed value; the edit box starts with this text (the entered value, or empty).
    Type(String),
}

/// What editing `cell` of `table` means; see [`CellAction`].
pub fn cell_action(mol: &Molecule, table: &ReactionTable, cell: CellRef) -> CellAction {
    match field_at(cell.block, cell.row) {
        None => CellAction::ReadOnly,
        Some(Field::Limiting) => CellAction::Toggle,
        Some(_) => {
            let state = TableState::of(mol, table);
            let exists = match cell.block {
                BlockKind::Reactants => cell.column < state.reactants.len(),
                BlockKind::Products => cell.column < state.products.len(),
            };
            if exists {
                CellAction::Type(crate::reaction::edit::field_text(&state.analysis, cell))
            } else {
                CellAction::ReadOnly
            }
        }
    }
}

/// `table` with `cell` set to the typed `text` (empty clears the entry), or toggled when it
/// is `Limiting?`. The entries come back tied to the structures they stand for now. `Ok(None)`
/// when the cell is not an entry.
pub fn edit_cell(
    mol: &Molecule,
    table: &ReactionTable,
    cell: CellRef,
    text: &str,
) -> Result<Option<ReactionTable>, ParseError> {
    let Some(field) = field_at(cell.block, cell.row) else { return Ok(None) };
    let mut state = TableState::of(mol, table);
    match field {
        Field::Limiting => {
            if cell.block != BlockKind::Reactants || cell.column >= state.reactants.len() {
                return Ok(None);
            }
            let now = state.analysis.limiting();
            state.analysis.set_limiting(if now == Some(cell.column) { None } else { Some(cell.column) });
        }
        _ => {
            let value = parse_value(field.unit(), text)?;
            if !set_field(&mut state.analysis, cell, value) {
                return Ok(None);
            }
        }
    }
    state.entries_from_analysis(cell);
    let typed = state.reactants.split_off(state.columns.reactants.len());
    let written = table.written.as_ref().map(|old| {
        let keys = mol.written_keys(&state.written);
        let mut entries = written_entries(&state.written, &keys, &typed);
        // What was typed for a substance that is not in the text now is there again when it is.
        let own = own_entries(old, &state.written, &keys);
        let gone = old.iter().enumerate().filter(|(i, e)| !own.contains(&Some(*i)) && e.entry != TableEntry::default());
        entries.extend(gone.map(|(_, e)| {
            let mut e = e.clone();
            e.entry.limiting &= field != Field::Limiting;
            e
        }));
        entries
    });
    Ok(Some(ReactionTable { reactants: state.reactants, products: state.products, written, ..table.clone() }))
}

/// A new table for the reaction of `arrow` (else the first reaction arrow, else every
/// structure), placed a bond length below the reaction and its captions. The first reactant is
/// limiting, as in ChemDraw, but nothing over or under the arrow is. `None` when there is no structure to tabulate.
pub fn new_table(mol: &Molecule, arrow: Option<u32>) -> Option<ReactionTable> {
    let arrow = arrow
        .and_then(|id| mol.object_by_id(id))
        .and_then(PageObject::as_arrow)
        .or_else(|| mol.arrows().find(|a| a.kind == ArrowKind::Reaction))
        .or_else(|| mol.arrows().next());
    let Sides { before, on, after } = mol.sides(arrow);
    let main = before.len();
    let columns = TableColumns { reactants: before.into_iter().chain(on).collect(), products: after };
    if columns.reactants.is_empty() && columns.products.is_empty() {
        return None;
    }
    let mut points: Vec<[f32; 2]> = columns
        .reactants
        .iter()
        .chain(&columns.products)
        .flatten()
        .filter_map(|&id| mol.atom_by_id(id).map(|a| a.pos))
        .collect();
    if let Some(a) = arrow {
        points.extend([a.tail, a.head]);
    }
    let left = points.iter().map(|p| p[0]).fold(f32::INFINITY, f32::min);
    let right = points.iter().map(|p| p[0]).fold(f32::NEG_INFINITY, f32::max);
    let top = points.iter().map(|p| p[1]).fold(f32::INFINITY, f32::min);
    let mut bottom = points.iter().map(|p| p[1]).fold(f32::NEG_INFINITY, f32::max);
    // Captions just under the structures (compound numbers, conditions) stay above the table.
    for t in mol.objects.iter().filter_map(PageObject::as_text) {
        let [x, y] = t.pos;
        if x >= left - 1.0 && x <= right + 1.0 && y >= top && y <= bottom + 2.0 * INSERT_GAP {
            let lines = t.text.split('\n').count() as f32;
            bottom = bottom.max(y + (lines - 1.0) * CAPTION_LINE + CAPTION_DESCENT);
        }
    }
    let mut reactants = match_entries(mol, &[], &columns.reactants);
    if main > 0 {
        reactants[0].limiting = true;
    }
    let written = arrow.map(|a| mol.written_reagents(a)).unwrap_or_default();
    let blank = vec![TableEntry::default(); written.len()];
    let products = match_entries(mol, &[], &columns.products);
    Some(ReactionTable {
        id: 0,
        pos: [left, bottom + INSERT_GAP],
        arrow: arrow.map(|a| a.id),
        reactants,
        products,
        written: Some(written_entries(&written, &mol.written_keys(&written), &blank)),
        source: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::molecule::BondOrder;

    /// A chain of `n` carbons starting at `at`, going right.
    fn chain(m: &mut Molecule, at: [f32; 2], n: usize) -> Vec<u32> {
        let ids: Vec<u32> = (0..n).map(|i| m.add_atom("C".into(), [at[0] + 1.3 * i as f32, at[1]], 0)).collect();
        for w in ids.windows(2) {
            m.add_bond(w[0], w[1], BondOrder::Single);
        }
        ids
    }

    /// Ethane + propane → butane, with methane over the arrow.
    fn scheme() -> (Molecule, u32) {
        let mut m = Molecule::default();
        chain(&mut m, [0.0, 0.0], 2);
        chain(&mut m, [3.0, 0.0], 3);
        chain(&mut m, [9.0, -1.0], 1);
        let arrow = m.add_arrow([7.0, 0.0], [11.0, 0.0], ArrowKind::Reaction);
        chain(&mut m, [13.0, 0.0], 4);
        (m, arrow)
    }

    #[test]
    fn sides_follow_the_arrow() {
        let (m, arrow) = scheme();
        let cols = m.reaction_sides(m.object_by_id(arrow).and_then(PageObject::as_arrow));
        let sizes = |v: &Vec<Vec<u32>>| v.iter().map(Vec::len).collect::<Vec<_>>();
        assert_eq!(sizes(&cols.reactants), [2, 3, 1], "left to right, then the reagent over the arrow");
        assert_eq!(sizes(&cols.products), [4]);
    }

    #[test]
    fn a_second_arrow_splits_the_scheme() {
        let mut m = Molecule::default();
        chain(&mut m, [0.0, 0.0], 2);
        let a1 = m.add_arrow([3.0, 0.0], [6.0, 0.0], ArrowKind::Reaction);
        chain(&mut m, [7.0, 0.0], 3);
        let a2 = m.add_arrow([11.0, 0.0], [14.0, 0.0], ArrowKind::Reaction);
        chain(&mut m, [15.0, 0.0], 4);
        let sizes = |id: u32| {
            let c = m.reaction_sides(m.object_by_id(id).and_then(PageObject::as_arrow));
            (c.reactants.iter().map(Vec::len).collect::<Vec<_>>(), c.products.iter().map(Vec::len).collect::<Vec<_>>())
        };
        assert_eq!(sizes(a1), (vec![2], vec![3]));
        assert_eq!(sizes(a2), (vec![3], vec![4]));
    }

    #[test]
    fn a_new_table_sits_under_its_reaction_and_computes() {
        let (mut m, arrow) = scheme();
        let mut table = new_table(&m, None).unwrap();
        assert_eq!(table.arrow, Some(arrow));
        assert!(table.pos[1] > 0.0 && table.pos[0] <= 0.0);
        assert!(table.reactants[0].limiting);
        // 1 g of ethane, 1.5 eq of propane: 33.26 mmol and 49.88 mmol.
        table = edit_cell(&m, &table, CellRef::new(BlockKind::Reactants, 0, 4), "1 g").unwrap().unwrap();
        table = edit_cell(&m, &table, CellRef::new(BlockKind::Reactants, 1, 3), "1.5").unwrap().unwrap();
        let state = TableState::of(&m, &table);
        let [r, p] = state.blocks();
        let flat = |c: &crate::reaction::Cell| c.plain();
        assert_eq!(flat(&r.columns[0][0]), "C2H6");
        assert_eq!(flat(&r.columns[0][9]), "33.26mmol");
        assert_eq!(flat(&r.columns[1][9]), "49.88mmol");
        assert_eq!(flat(&p.columns[0][5]), "33.26mmol", "expected moles of butane");
        assert!(edit_cell(&m, &table, CellRef::new(BlockKind::Reactants, 1, 3), "abc").is_err());
        assert_eq!(edit_cell(&m, &table, CellRef::new(BlockKind::Reactants, 1, 9), "1").unwrap(), None, "computed");
        // The entries stay with their structures when a structure is added in front.
        let id = m.push_object(PageObject::Table(table.clone()));
        chain(&mut m, [-4.0, 0.0], 5);
        let PageObject::Table(t) = m.object_by_id(id).unwrap().clone() else { unreachable!() };
        let state = TableState::of(&m, &t);
        assert_eq!(state.reactants.len(), 4);
        assert_eq!(state.reactants[0], TableEntry { atom: state.reactants[0].atom, ..TableEntry::default() });
        assert_eq!(state.reactants[2].equivalents, Some(1.5), "propane is the third column now");
        // Toggling the limiting reagent moves it.
        let t = edit_cell(&m, &t, CellRef::new(BlockKind::Reactants, 0, 2), "").unwrap().unwrap();
        assert!(t.reactants[0].limiting && !t.reactants[1].limiting);
    }

    /// An `NaH` label over the arrow gets a real formula and MW, so equivalents give a mass.
    #[test]
    fn a_reagent_label_over_the_arrow_has_a_weight() {
        let mut m = Molecule::default();
        chain(&mut m, [0.0, 0.0], 2);
        m.add_atom("NaH".into(), [9.0, -1.0], 0);
        m.add_arrow([7.0, 0.0], [11.0, 0.0], ArrowKind::Reaction);
        chain(&mut m, [13.0, 0.0], 4);
        let mut table = new_table(&m, None).unwrap();
        table = edit_cell(&m, &table, CellRef::new(BlockKind::Reactants, 0, 4), "1 g").unwrap().unwrap();
        table = edit_cell(&m, &table, CellRef::new(BlockKind::Reactants, 1, 3), "1.2").unwrap().unwrap();
        let [r, _] = TableState::of(&m, &table).blocks();
        let flat = |c: &crate::reaction::Cell| c.plain();
        assert_eq!(flat(&r.columns[1][0]), "HNa");
        assert_eq!(flat(&r.columns[1][1]), "24.00");
        assert_eq!(flat(&r.columns[1][9]), "39.91mmol", "1.2 eq of 33.26 mmol");
        assert_eq!(flat(&r.columns[1][10]), "957.69mg");
    }

    #[test]
    fn a_new_table_goes_under_the_captions_too() {
        let (mut m, _) = scheme();
        let without = new_table(&m, None).unwrap().pos[1];
        m.add_text([0.5, 1.0], "(1)");
        let with = new_table(&m, None).unwrap().pos[1];
        assert!(with > without && with >= 1.0 + INSERT_GAP, "{without} → {with}");
        // A text far away does not push it down.
        m.add_text([0.0, 30.0], "far");
        assert_eq!(new_table(&m, None).unwrap().pos[1], with);
    }

    #[test]
    fn no_structures_no_table() {
        assert!(new_table(&Molecule::default(), None).is_none());
    }

    use crate::molecule::{ArrowSide, LayoutCell, OnArrow};

    /// Row `row` of the reactants, cell for cell.
    fn row(m: &Molecule, t: &ReactionTable, row: usize) -> Vec<String> {
        TableState::of(m, t).blocks()[0].columns.iter().map(|c| c[row].plain()).collect()
    }
    const FORMULA: usize = 0;
    const MW: usize = 1;
    const LIMITING: usize = 2;
    const EQ: usize = 3;
    const SAMPLE: usize = 4;
    const VOLUME: usize = 8;
    const MOLES: usize = 9;

    fn cell(column: usize, row: usize) -> CellRef {
        CellRef::new(BlockKind::Reactants, column, row)
    }

    fn put(m: &mut Molecule, arrow: u32, side: ArrowSide, text: &str) -> u32 {
        let y = if side == ArrowSide::Above { -40.0 } else { 40.0 };
        let id = m.add_text([9.0, y], text);
        let what = LayoutCell { atoms: Vec::new(), objects: vec![id] };
        m.on_arrows.push(OnArrow { arrow, side, what, ..OnArrow::default() });
        id
    }

    fn write(m: &mut Molecule, id: u32, text: &str) {
        let Some(PageObject::Text(t)) = m.object_by_id_mut(id) else { unreachable!() };
        t.text = text.into();
    }

    #[test]
    fn what_is_written_on_the_arrow_is_in_the_table() {
        let (mut m, arrow) = scheme();
        put(&mut m, arrow, ArrowSide::Below, "Foo (0.1 eq), reflux, 2 h");
        put(&mut m, arrow, ArrowSide::Above, "K_2CO_3 (2.0 eq), Pd(PPh_3)_4\nEtOH (5 mL)");
        let mut t = new_table(&m, Some(arrow)).unwrap();
        // The drawn ones first, the methane over the arrow last of them; then above, then below.
        assert_eq!(row(&m, &t, FORMULA), ["C2H6", "C3H8", "C", "CK2O3", "C72H60P4Pd", "C2H6O", "Foo"]);
        assert_eq!(row(&m, &t, MW)[3..], ["138.20", "1155.59", "46.07", ""]);
        assert_eq!(row(&m, &t, LIMITING), ["Yes", "No", "No", "No", "No", "No", "No"]);
        assert_eq!(row(&m, &t, EQ)[3..], ["2.00", "", "", "0.10"]);
        assert_eq!(row(&m, &t, VOLUME)[5], "5.00mL");
        // 1 g of ethane; a solvent without equivalents is not one equivalent.
        t = edit_cell(&m, &t, cell(0, SAMPLE), "1 g").unwrap().unwrap();
        assert_eq!(row(&m, &t, MOLES), ["33.26mmol", "33.26mmol", "33.26mmol", "66.51mmol", "", "", "3.33mmol"]);
        assert_eq!(row(&m, &t, SAMPLE)[3..], ["9.19g", "", "", ""]);
        let written = t.written.as_ref().unwrap();
        assert!(written.iter().all(|w| w.entry == TableEntry::default()), "nothing was typed: {written:?}");
        // The products, and what the reaction is for everything else, are as they were.
        let state = TableState::of(&m, &t);
        assert_eq!(state.blocks()[1].columns[0][5].plain(), "33.26mmol");
        assert_eq!(state.columns, m.reaction_sides(m.object_by_id(arrow).and_then(PageObject::as_arrow)));
    }

    #[test]
    fn what_is_typed_stays_with_its_substance() {
        let (mut m, arrow) = scheme();
        let text = put(&mut m, arrow, ArrowSide::Above, "K2CO3 (2 eq), EtOH, reflux");
        let mut t = new_table(&m, Some(arrow)).unwrap();
        t = edit_cell(&m, &t, cell(3, EQ), "3").unwrap().unwrap();
        t = edit_cell(&m, &t, cell(4, VOLUME), "7 mL").unwrap().unwrap();
        // Typed goes before written, and passes through a change of the text, of its order, of the name.
        assert_eq!(row(&m, &t, EQ)[3], "3.00");
        write(&mut m, text, "NaH (1.5 eq); ethanol\nK2CO3 (4 eq)");
        assert_eq!(row(&m, &t, FORMULA)[3..], ["HNa", "C2H6O", "CK2O3"]);
        assert_eq!(row(&m, &t, EQ)[3..], ["1.50", "", "3.00"]);
        assert_eq!(row(&m, &t, VOLUME)[3..], ["", "7.00mL", ""]);
        // One value typed does not make the others of the column typed: they go by the text still.
        t = edit_cell(&m, &t, cell(3, SAMPLE), "1 g").unwrap().unwrap();
        write(&mut m, text, "NaH (60%), EtOH, K2CO3");
        assert_eq!(row(&m, &t, 5)[3], "60.00%");
        write(&mut m, text, "NaH (55%), EtOH, K2CO3");
        assert_eq!(row(&m, &t, 5)[3], "55.00%");
        // Emptied, the cell is the text's again.
        write(&mut m, text, "K2CO3 (4 eq)");
        t = edit_cell(&m, &t, cell(3, EQ), "").unwrap().unwrap();
        assert_eq!(row(&m, &t, EQ)[3], "4.00");
        // The same value as the text's, typed, is typed.
        t = edit_cell(&m, &t, cell(3, EQ), "4").unwrap().unwrap();
        write(&mut m, text, "K2CO3 (5 eq)");
        assert_eq!(row(&m, &t, EQ)[3], "4.00");
        // Off the arrow it is no column.
        m.on_arrows.clear();
        assert_eq!(row(&m, &t, FORMULA), ["C2H6", "C3H8", "C"]);
    }

    #[test]
    fn nothing_on_the_arrow_is_limiting_until_it_is_said_to_be() {
        let mut m = Molecule::default();
        chain(&mut m, [9.0, -1.0], 1);
        let arrow = m.add_arrow([7.0, 0.0], [11.0, 0.0], ArrowKind::Reaction);
        chain(&mut m, [13.0, 0.0], 4);
        put(&mut m, arrow, ArrowSide::Above, "NaH (1 g)");
        let mut t = new_table(&m, Some(arrow)).unwrap();
        assert_eq!(row(&m, &t, LIMITING), ["No", "No"]);
        t = edit_cell(&m, &t, cell(0, SAMPLE), "1 g").unwrap().unwrap();
        assert_eq!(row(&m, &t, LIMITING), ["No", "No"]);
        // A reactant drawn later, weighed out, is.
        chain(&mut m, [0.0, 0.0], 2);
        t = edit_cell(&m, &t, cell(0, SAMPLE), "1 g").unwrap().unwrap();
        assert_eq!(row(&m, &t, LIMITING), ["Yes", "No", "No"]);
        t = edit_cell(&m, &t, cell(2, LIMITING), "").unwrap().unwrap();
        assert_eq!(row(&m, &t, LIMITING), ["No", "No", "Yes"]);
        assert_eq!(row(&m, &t, EQ)[2], "1.00");
    }

    #[test]
    fn a_table_of_before_stays_as_it_was() {
        let (mut m, arrow) = scheme();
        put(&mut m, arrow, ArrowSide::Above, "K2CO3, EtOH");
        let mut t = new_table(&m, Some(arrow)).unwrap();
        t.written = None;
        let json = serde_json::to_string(&t).unwrap();
        assert!(!json.contains("written"), "{json}");
        let read: ReactionTable = serde_json::from_str(&json).unwrap();
        assert_eq!(read, t);
        assert_eq!(row(&m, &read, FORMULA), ["C2H6", "C3H8", "C"]);
        // Edited, it is still.
        let edited = edit_cell(&m, &read, cell(2, SAMPLE), "1 g").unwrap().unwrap();
        assert_eq!(edited.written, None);
        assert_eq!(row(&m, &edited, FORMULA).len(), 3);
    }

    /// Texts that only lie there: the arrow's as a structure is, but for a caption, one of another
    /// arrow, and one on the shaft or far off.
    #[test]
    fn a_text_that_lies_over_the_arrow_counts_and_a_caption_does_not() {
        let (mut m, arrow) = scheme();
        let of = |m: &Molecule, id: u32| {
            let arrow = m.object_by_id(id).and_then(PageObject::as_arrow).unwrap();
            m.written_reagents(arrow).into_iter().map(|w| w.name).collect::<Vec<_>>()
        };
        m.add_text([7.5, 1.0], "NaH, DMF");
        m.add_text([0.0, 1.0], "KOH");
        m.add_text([8.7, 9.0], "LiOH");
        assert_eq!(of(&m, arrow), ["NaH", "DMF"]);
        // A second row close below takes what is nearer to it.
        let second = m.add_arrow([7.0, 3.5], [11.0, 3.5], ArrowKind::Reaction);
        m.add_text([7.5, 3.0], "MeI");
        assert_eq!(of(&m, arrow), ["NaH", "DMF"]);
        assert_eq!(of(&m, second), ["MeI"]);
        // Under a structure that is under the arrow: its number.
        let (mut m, arrow) = scheme();
        chain(&mut m, [9.0, 2.0], 1);
        m.add_text([8.5, 3.2], "3a");
        assert_eq!(of(&m, arrow), [""; 0]);
    }

    /// Between a reagent drawn over the arrow and the shaft stand its name, its number or the conditions.
    #[test]
    fn a_list_under_what_is_drawn_over_the_arrow_is_no_caption() {
        let read = |text: &str| {
            let (mut m, arrow) = scheme();
            chain(&mut m, [8.4, -3.3], 2);
            m.atoms.retain(|a| a.pos != [9.0, -1.0]);
            let id = m.add_text([9.0, -1.9], text);
            if let Some(PageObject::Text(t)) = m.object_by_id_mut(id) {
                t.align = TextAlign::Center;
            }
            let arrow = m.object_by_id(arrow).and_then(PageObject::as_arrow).unwrap();
            m.written_reagents(arrow).into_iter().map(|w| w.name).collect::<Vec<_>>()
        };
        assert_eq!(read("K2CO3, DMF, 80 °C"), ["K2CO3", "DMF"]);
        assert_eq!(read("K2CO3, 80 °C"), ["K2CO3"]);
        assert_eq!(read("NaH\nDMF"), ["NaH", "DMF"]);
        for caption in [
            "2a",
            "2a (1.2 eq)",
            "2a, 95%",
            "NaH",
            "NaH (1.2 eq)",
            "NaH, 1.2 eq",
            "ethane, DMF",
            "C2H6, THF, rt",
            "80 °C, 2 h",
        ] {
            assert_eq!(read(caption), [""; 0], "{caption}");
        }
    }

    /// The caption of a structure placed on the arrow is not a condition.
    #[test]
    fn the_caption_of_what_is_placed_is_not_read() {
        let (mut m, arrow) = scheme();
        let methane = m.atoms[5].id;
        let caption = m.add_text([9.0, -0.5], "cat. A");
        let what = LayoutCell { atoms: vec![methane], objects: vec![caption] };
        m.on_arrows.push(OnArrow { arrow, what, ..OnArrow::default() });
        let t = new_table(&m, Some(arrow)).unwrap();
        assert_eq!(row(&m, &t, FORMULA), ["C2H6", "C3H8", "C"]);
    }

    /// Through JSON as it is; through a plain ChemDraw file by the marks of its columns.
    #[test]
    fn it_goes_through_files() {
        use crate::molecule::cdx::{molecule_to_cdx_document, molecule_to_cdxml, read_cdx, read_cdxml};
        let (mut m, arrow) = scheme();
        m.add_text([6.5, 1.0], "K2CO3 (2 eq)\nFooCat, EtOH");
        let mut t = new_table(&m, Some(arrow)).unwrap();
        t = edit_cell(&m, &t, cell(3, EQ), "3").unwrap().unwrap();
        t = edit_cell(&m, &t, cell(5, VOLUME), "7 mL").unwrap().unwrap();
        let shown = TableState::of(&m, &t).blocks().map(|b| b.columns);
        m.push_object(PageObject::Table(t.clone()));
        let table = |m: &Molecule| m.objects.iter().find_map(PageObject::as_table).unwrap().clone();

        let json: Molecule = serde_json::from_str(&serde_json::to_string(&m).unwrap()).unwrap();
        assert_eq!(table(&json).written, t.written);
        let cdx = molecule_to_cdx_document(&m);
        for read in [read_cdx(&cdx).unwrap(), read_cdxml(&molecule_to_cdxml(&m)).unwrap()] {
            let again = table(&read.molecule);
            assert_eq!(again.written, t.written);
            assert_eq!(TableState::of(&read.molecule, &again).blocks().map(|b| b.columns), shown);
        }
        // Old: no columns of it, and none come from the file.
        let old = m.objects.iter_mut().find_map(|o| if let PageObject::Table(t) = o { Some(t) } else { None });
        old.unwrap().written = None;
        assert_eq!(table(&read_cdx(&molecule_to_cdx_document(&m)).unwrap().molecule).written, None);
    }

    /// A column of a file is of what is written only if the file says so: not because its formula is that of
    /// something written, or its structure is not to be found.
    #[test]
    fn a_table_of_a_file_keeps_its_columns() {
        use crate::molecule::cdx::{molecule_to_cdx_document, read_cdx};
        use crate::molecule::cdx_codec::{self, CdxObject};
        let written_doc = |m: &Molecule| cdx_codec::parse(&molecule_to_cdx_document(m)).unwrap();
        let read_doc = |doc: &CdxObject| read_cdx(&cdx_codec::write(doc)).unwrap().molecule;
        use crate::molecule::cdx_table::{OBJ_SG_COMPONENT, OBJ_STOICHIOMETRY_GRID};
        const REFERENCE: u16 = 0x1208;
        fn components(o: &mut CdxObject, change: &dyn Fn(&mut CdxObject)) {
            if o.tag == OBJ_SG_COMPONENT {
                change(o);
            }
            o.children.iter_mut().for_each(|c| components(c, change));
        }
        let table = |m: &Molecule| m.objects.iter().find_map(PageObject::as_table).unwrap().clone();

        // K2CO3 drawn and written, in a table of before, with a value typed for the one drawn.
        let mut m = Molecule::default();
        chain(&mut m, [0.0, 0.0], 2);
        m.add_atom("K2CO3".into(), [9.0, -1.5], 0);
        let arrow = m.add_arrow([7.0, 0.0], [11.0, 0.0], ArrowKind::Reaction);
        chain(&mut m, [13.0, 0.0], 4);
        m.add_text([5.5, 1.0], "K2CO3 (5 eq), DMF");
        let mut t = new_table(&m, Some(arrow)).unwrap();
        t = edit_cell(&m, &t, cell(1, EQ), "2").unwrap().unwrap();
        let both = t.clone();
        t.written = None;
        let mut old = m.clone();
        old.push_object(PageObject::Table(t));
        let lost = |o: &mut CdxObject| o.props.retain(|(tag, _)| *tag != REFERENCE);
        for change in [&(|_: &mut CdxObject| {}) as &dyn Fn(&mut CdxObject), &lost] {
            let mut doc = written_doc(&old);
            components(&mut doc, change);
            let read = read_doc(&doc);
            let t = table(&read);
            assert_eq!(t.written, None);
            assert_eq!(row(&read, &t, FORMULA), ["C2H6", "CK2O3"]);
            assert_eq!(row(&read, &t, EQ), ["1.00", "2.00"]);
        }
        // Its structure deleted, the column is gone and not the text's.
        let mut gone = old.clone();
        let label = gone.atoms.iter().find(|a| a.element == "K2CO3").unwrap().id;
        let mut doc = written_doc(&gone);
        gone.atoms.retain(|a| a.id != label);
        fn grid(o: &mut CdxObject) -> Option<&mut CdxObject> {
            if o.tag == OBJ_STOICHIOMETRY_GRID { Some(o) } else { o.children.iter_mut().find_map(grid) }
        }
        let mut doc_without = written_doc(&gone);
        *grid(&mut doc_without).unwrap() = grid(&mut doc).unwrap().clone();
        assert_eq!(table(&read_doc(&doc_without)).written, None);

        // In a table with both, each keeps its own, with the links lost, too.
        let mut new = m.clone();
        let t = edit_cell(&m, &both, cell(3, VOLUME), "7 mL").unwrap().unwrap();
        new.push_object(PageObject::Table(t.clone()));
        let mut doc = written_doc(&new);
        components(&mut doc, &lost);
        let read = read_doc(&doc);
        assert_eq!(table(&read).written, t.written);
        assert_eq!(row(&read, &table(&read), EQ), ["1.00", "2.00", "5.00", ""]);
        // Another program took the marks away: a table without what is written, the drawn ones as they were.
        let mut doc = written_doc(&new);
        components(&mut doc, &|o| o.children.retain(|c| c.tag != 0x8011));
        let read = read_doc(&doc);
        assert_eq!(table(&read).written, None);
        assert_eq!(row(&read, &table(&read), EQ), ["1.00", "2.00"]);
    }

    /// The scheme with `text` over its arrow, its table with 1 g of ethane, and the column of the first
    /// substance of the text.
    fn written(text: &str) -> (Molecule, ReactionTable, u32) {
        let (mut m, arrow) = scheme();
        let id = put(&mut m, arrow, ArrowSide::Above, text);
        let t = new_table(&m, Some(arrow)).unwrap();
        let t = edit_cell(&m, &t, cell(0, SAMPLE), "1 g").unwrap().unwrap();
        (m, t, id)
    }

    fn typed(m: &Molecule, t: &ReactionTable, column: usize, row: usize, text: &str) -> ReactionTable {
        edit_cell(m, t, cell(column, row), text).unwrap().unwrap()
    }

    /// The columns of the text, row by row.
    fn of_text(m: &Molecule, t: &ReactionTable, what: usize) -> Vec<String> {
        row(m, t, what)[3..].to_vec()
    }

    /// 1 g of ethane is 33.26 mmol.
    #[test]
    fn what_is_typed_outdoes_what_the_text_says() {
        // The text weighs out 276 mg: not of 5 equivalents.
        let (m, t, _) = written("K2CO3 (276 mg)");
        assert_eq!(of_text(&m, &t, MOLES), ["2.00mmol"]);
        let t = typed(&m, &t, 3, EQ, "5");
        assert_eq!([EQ, SAMPLE, MOLES].map(|r| of_text(&m, &t, r).concat()), ["5.00", "22.98g", "166.28mmol"]);
        // And the text's again when it is taken away.
        let t = typed(&m, &t, 3, EQ, "");
        assert_eq!(of_text(&m, &t, SAMPLE), ["276.00mg"]);

        let (m, t, _) = written("NaOH (1 M, 5 mL)");
        assert_eq!(of_text(&m, &t, MOLES), ["5.00mmol"]);
        let t = typed(&m, &t, 3, EQ, "3");
        assert_eq!([EQ, VOLUME, MOLES].map(|r| of_text(&m, &t, r).concat()), ["3.00", "99.77mL", "99.77mmol"]);

        let (m, t, _) = written("TiCl4 (1 M in DCM, 1.1 mL, 1.1 eq)");
        let t = typed(&m, &t, 3, EQ, "3");
        assert_eq!([EQ, VOLUME, MOLES].map(|r| of_text(&m, &t, r).concat()), ["3.00", "99.77mL", "99.77mmol"]);

        let (m, t, _) = written("NaOH (80 mg, 1 M)");
        let t = typed(&m, &t, 3, VOLUME, "7 mL");
        assert_eq!([VOLUME, MOLES].map(|r| of_text(&m, &t, r).concat()), ["7.00mL", "7.00mmol"]);

        let (m, t, _) = written("K2CO3 (2 eq)");
        let t = typed(&m, &t, 3, SAMPLE, "276 mg");
        assert_eq!([EQ, MOLES].map(|r| of_text(&m, &t, r).concat()), ["0.06", "2.00mmol"]);
    }

    #[test]
    fn a_solution_in_the_solvent_of_the_reaction() {
        let (m, t, _) = written("nBuLi (2.5 M in hexanes, 1.1 eq) in THF (5 mL)");
        assert_eq!(of_text(&m, &t, EQ), ["1.10", ""]);
        // 36.58 mmol.
        assert_eq!(of_text(&m, &t, VOLUME), ["14.63mL", "5.00mL"]);
        let (m, t, _) = written("5 mol% Pd, 10 mol% PPh3");
        assert_eq!(of_text(&m, &t, SAMPLE), ["", "872.27mg"]);
    }

    #[test]
    fn no_mass_follows_from_a_content_that_is_not_clear() {
        const WEIGHT: usize = 5;
        const MASS: usize = 10;
        for text in ["mCPBA (≤77%, 1.2 eq)", "mCPBA (70–75%, 1.2 eq)", "NaOMe (25%, 1.2 eq)", "conc. HCl (1.2 eq)"]
        {
            let (m, t, _) = written(text);
            let shown = [EQ, MOLES, SAMPLE, MASS, WEIGHT, VOLUME].map(|r| of_text(&m, &t, r).concat());
            assert_eq!(shown, ["1.20", "39.91mmol", "", "", "", ""], "{text}");
        }
        // Weighed out, it is not known how much of it is there.
        let (m, t, _) = written("mCPBA (≤77%, 200 mg)");
        assert_eq!([SAMPLE, MOLES, EQ].map(|r| of_text(&m, &t, r).concat()), ["200.00mg", "", ""]);
        // Until the content is typed.
        let t = typed(&m, &t, 3, WEIGHT, "75");
        assert_eq!(of_text(&m, &t, MOLES), ["869.24µmol"]);
        let (m, t, _) = written("mCPBA (77%, 1.2 eq)");
        assert_eq!(of_text(&m, &t, SAMPLE), ["8.94g"]);
        // A concentration of the reaction is no amount of its solvent.
        let (m, t, _) = written("PhCF3 (2.0 mL, 0.1 M)");
        assert_eq!([EQ, MOLES, VOLUME].map(|r| of_text(&m, &t, r).concat()), ["", "", "2.00mL"]);
    }

    #[test]
    fn what_is_typed_is_not_lost_or_moved() {
        // The name half deleted, another cell typed, the name there again.
        let (mut m, mut t, text) = written("K2CO3, DMF");
        t = typed(&m, &t, 3, SAMPLE, "300 mg");
        write(&mut m, text, "K2CO, DMF");
        t = typed(&m, &t, 4, VOLUME, "5 mL");
        assert_eq!(of_text(&m, &t, SAMPLE), ["", ""]);
        write(&mut m, text, "K2CO3, DMF");
        assert_eq!(of_text(&m, &t, SAMPLE), ["300.00mg", ""]);
        assert_eq!(of_text(&m, &t, VOLUME), ["", "5.00mL"]);

        // Two of one name: each keeps its own, in whatever order they stand.
        let (mut m, mut t, text) = written("NaOH (1 eq), NaOH (2 eq)");
        t = typed(&m, &t, 3, VOLUME, "7 mL");
        assert_eq!(of_text(&m, &t, VOLUME), ["7.00mL", ""]);
        write(&mut m, text, "NaOH (2 eq), NaOH (1 eq)");
        assert_eq!(of_text(&m, &t, VOLUME), ["", "7.00mL"]);
        // One changed: it is the one that is left.
        write(&mut m, text, "NaOH (2 eq), NaOH (1.5 eq)");
        assert_eq!(of_text(&m, &t, VOLUME), ["", "7.00mL"]);
        // Both: nobody knows.
        write(&mut m, text, "NaOH (3 eq), NaOH (4 eq)");
        assert_eq!(of_text(&m, &t, VOLUME), ["", ""]);
        let t = typed(&m, &t, 0, SAMPLE, "2 g");
        write(&mut m, text, "NaOH (1 eq), NaOH (2 eq)");
        assert_eq!(of_text(&m, &t, VOLUME), ["7.00mL", ""]);
    }

    /// Typed as the text has it, and read from a ChemDraw file, it is typed still.
    #[test]
    fn a_file_tells_what_was_typed() {
        use crate::molecule::cdx::{merge_into_cdx, molecule_to_cdx_document, molecule_to_cdxml, read_cdx, read_cdxml};
        let (mut m, arrow) = scheme();
        m.add_text([5.5, 1.0], "NaOH (2 eq), DMF");
        let t = new_table(&m, Some(arrow)).unwrap();
        let before = m.clone();
        let t = typed(&m, &t, 3, EQ, "2");
        m.push_object(PageObject::Table(t));
        let again = |mut m: Molecule| {
            for o in &mut m.objects {
                if let PageObject::Text(t) = o {
                    t.text = "NaOH (3 eq), DMF".into();
                }
            }
            let t = m.objects.iter().find_map(PageObject::as_table).unwrap().clone();
            of_text(&m, &t, EQ)
        };
        let cdx = molecule_to_cdx_document(&m);
        for read in [read_cdx(&cdx).unwrap(), read_cdxml(&molecule_to_cdxml(&m)).unwrap()] {
            assert_eq!(again(read.molecule), ["2.00", ""]);
        }
        // Typed into a file that has the same number of the text already.
        let mut old = before;
        old.push_object(PageObject::Table(new_table(&old, Some(arrow)).unwrap()));
        let file = molecule_to_cdx_document(&old);
        let mut read = read_cdx(&file).unwrap().molecule;
        assert_eq!(again(read.clone()), ["3.00", ""]);
        let table = read.objects.iter().find_map(PageObject::as_table).unwrap().clone();
        let table = typed(&read, &table, 3, EQ, "2");
        *read.objects.iter_mut().find(|o| o.as_table().is_some()).unwrap() = PageObject::Table(table);
        assert_eq!(again(read_cdx(&merge_into_cdx(&file, &read)).unwrap().molecule), ["2.00", ""]);
    }

    /// Copied with the reaction, it is the table of the copy.
    #[test]
    fn it_is_copied() {
        let (mut m, arrow) = scheme();
        let text = put(&mut m, arrow, ArrowSide::Above, "K2CO3, EtOH");
        let mut t = new_table(&m, Some(arrow)).unwrap();
        t = edit_cell(&m, &t, cell(3, EQ), "3").unwrap().unwrap();
        m.push_object(PageObject::Table(t));
        let mut all = Molecule::default();
        all.insert(&m, [0.0, 0.0]);
        let copy = all.objects.iter().find_map(PageObject::as_table).unwrap();
        assert_eq!(row(&all, copy, EQ)[3..], ["3.00", ""]);
        assert!(all.object_by_id(text).is_some());
    }
}
