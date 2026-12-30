//! Compounds: structures of the drawing that have a name ("1", "2a"), and the labels that stand for
//! them.
//!
//! A [`Compound`] is a named structure ([`Compound::source`]). An atom that refers to one
//! ([`Atom::compound`]) is its **label**: drawn as the name, and read as the structure wherever the
//! chemistry counts ([`Molecule::resolve_compounds`]). So is what is marked as one in a text
//! ([`SpanStyle::label`](crate::widget::rich_text::SpanStyle::label)), and nothing else in it, whatever it says. Nothing worked out from the structure is kept,
//! so a label follows an edit of its source at once.
//!
//! - **The source on the page is what counts.** [`Compound::snapshot`] is only for a compound without
//!   one: its structure was deleted, only its label was copied to another drawing, or the file says so.
//!   Such a label is *unlinked*.
//! - **A source is one structure and holds no label**, and a snapshot holds none either. A label is
//!   therefore never inside what it stands for, however a file has it, and resolving goes one level.
//! - **A label is bonded to nothing.** What would bond one is refused
//!   ([`Molecule::update_compounds`]).
//! - The name is the first line of the text under the structure ([`Compound::caption`]) while there is
//!   one, so that the text is where it is changed.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasher, Hash, Hasher};
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

use super::cdx::{MAX_READ_ATOMS, MAX_READ_BONDS};
use super::page::{PageObject, PageText};
use super::reaction_cleanup::Bounds;
use super::{Atom, CurlyEnd, Molecule};
use crate::reaction::MolecularFormula;
use crate::reaction::conditions::{Named, plain_text};
use crate::widget::rich_text::{RichText, has_labels};

/// The most characters a name has.
pub const MAX_COMPOUND_NAME: usize = 32;
/// The most atoms, and the most bonds, that all the labels of a drawing together are read as: a few
/// labels of a large structure in a small file would otherwise keep every reader busy.
const MOST_PUT_IN: usize = 10_000;
/// The most compounds a drawing is read with.
const MOST_COMPOUNDS: usize = 1000;
/// How far below its structure a new name is written, to its baseline, in molecule units.
const CAPTION_DROP: f32 = 1.4;
/// Two positions this near are one place, in molecule units: more than a file rounds them by.
const SAME_PLACE: f32 = 0.02;

/// A structure with a name.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Compound {
    pub id: u32,
    /// What tells the compound apart from any other, in whichever drawing or file it is.
    pub key: String,
    pub name: String,
    /// The text on the page that shows the name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub caption: Option<u32>,
    /// The atoms of its structure on the page, the first the one it is told by: cut in two, the
    /// piece with that atom is the compound. Empty for one that is not on the page.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub source: Vec<u32>,
    /// The structure of one that is not on the page.
    #[serde(skip_serializing_if = "Option::is_none", serialize_with = "write_snapshot")]
    pub snapshot: Option<Arc<Molecule>>,
    /// The texts whose labels of the name mean this one, where another compound has the same name.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub texts: Vec<u32>,
}

fn write_snapshot<S: Serializer>(snapshot: &Option<Arc<Molecule>>, s: S) -> Result<S::Ok, S::Error> {
    snapshot.as_deref().serialize(s)
}

/// What there is to tell of the compounds: why something was not done, or what became of a name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompoundNotice {
    /// A label was not changed as it would have been: it can be bonded to nothing, and has no
    /// element or charge.
    LabelIsWhole(String),
    /// The name is another compound's.
    NameTaken(String),
    /// That is no name (it is empty, too long, or a list).
    BadName(String),
    /// Not one structure was chosen to be named.
    NotOneStructure,
    /// A label cannot be given a name of its own.
    LabelOfLabel(String),
    /// What was put in brought a compound with a name that another structure has here: both are kept,
    /// and what was put in refers to its own.
    KeptApart(String),
    /// The labels that were put in are of a compound of this drawing, whose structure is not what it was
    /// where they came from: they stand for what it is here.
    Follows(String),
    /// Two named structures are one now, which has the name `kept`. The labels of `lost` stand for
    /// what it was.
    Joined { kept: String, lost: String },
    /// A text that was at an arrow is so wide now that it is no longer, and its substances are not in the reaction
    /// table.
    OffArrow,
    /// The labels there were of this name, whose structure was gone, stand for the structure that was
    /// given it.
    Relinked(String),
}

/// A drawing with each label replaced by the structure it stands for.
#[derive(Debug, Clone)]
pub struct Resolved<'a> {
    pub molecule: Cow<'a, Molecule>,
    /// The label each atom put in for one came from.
    pub owner: HashMap<u32, u32>,
}

impl Resolved<'_> {
    /// `atoms` of the drawing as those of [`molecule`](Self::molecule): a label as its structure.
    pub fn atoms_of(&self, atoms: &HashSet<u32>) -> HashSet<u32> {
        let put_in = self.owner.iter().filter(|(_, label)| atoms.contains(label)).map(|(&atom, _)| atom);
        atoms.iter().copied().filter(|&a| self.molecule.atom_by_id(a).is_some()).chain(put_in).collect()
    }
}

/// `text` as the name of a compound: its first line, without what stands in brackets after it
/// ("1 (85%)"). `None` when that is no name.
pub fn compound_name(text: &str) -> Option<String> {
    let line = text.lines().next().unwrap_or_default().trim();
    let name = [" (", " ["].iter().filter_map(|b| line.find(b)).min().map_or(line, |at| &line[..at]).trim();
    let fits = name.chars().count() <= MAX_COMPOUND_NAME && name.chars().any(char::is_alphanumeric);
    let lists = |c: char| c.is_control() || matches!(c, ',' | ';' | '、' | '，' | '；');
    (fits && !name.contains(lists)).then(|| name.to_owned())
}

fn caption_name(text: &PageText) -> Option<String> {
    compound_name(&plain_text(text))
}

/// `name` as the text of an atom's label.
fn label_of(name: &str) -> String {
    RichText::plain(name).to_compact_markup()
}

/// Whether the label `element` reads `name`, however it is set (bold, say).
fn reads(element: &str, name: &str) -> bool {
    element == name || RichText::parse(element).chars().eq(name.chars())
}

/// Whether `key` is one that [`Keys`] could have made.
fn is_key(key: &str) -> bool {
    (8..=64).contains(&key.len()) && key.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// Makes keys no compound has.
#[derive(Default)]
struct Keys {
    /// Of the drawing, mixed in for where there is no other chance to be had (wasm).
    drawing: Option<u64>,
}

impl Keys {
    fn make(&mut self, of: &Molecule) -> String {
        static MADE: AtomicU64 = AtomicU64::new(0);
        let hasher = || std::collections::hash_map::RandomState::new().build_hasher();
        let drawing = *self.drawing.get_or_insert_with(|| {
            let mut h = hasher();
            for a in &of.atoms {
                (a.id, &a.element, a.pos.map(f32::to_bits)).hash(&mut h);
            }
            h.finish()
        });
        let half = |salt: u8| {
            let mut h = hasher();
            (salt, MADE.fetch_add(1, Ordering::Relaxed), drawing).hash(&mut h);
            h.finish()
        };
        format!("{:016x}{:016x}", half(0), half(1))
    }
}

/// Whether two structures are drawn the same, wherever they are: the same atoms in the same places
/// with the same bonds. One drawn another way is not told to be the same, as only the drawing says
/// what its wedges mean.
fn same_drawing(a: &Molecule, b: &Molecule) -> bool {
    if a.atoms.len() != b.atoms.len() || a.bonds.len() != b.bonds.len() {
        return false;
    }
    let (from, to) = (middle_of(&a.atoms), middle_of(&b.atoms));
    let cell = |v: f32| (v / SAME_PLACE).round() as i64;
    let mut at: HashMap<(i64, i64), Vec<&Atom>> = HashMap::new();
    for q in &b.atoms {
        at.entry((cell(q.pos[0] - to[0]), cell(q.pos[1] - to[1]))).or_default().push(q);
    }
    let mut same: HashMap<u32, u32> = HashMap::new();
    let mut used: HashSet<u32> = HashSet::new();
    for p in &a.atoms {
        let [x, y] = [p.pos[0] - from[0], p.pos[1] - from[1]];
        let near = (-1..=1).flat_map(|i| (-1..=1).map(move |j| (i, j)));
        let found = near.filter_map(|(i, j)| at.get(&(cell(x) + i, cell(y) + j))).flatten().find(|q| {
            !used.contains(&q.id)
                && (&q.element, q.charge) == (&p.element, p.charge)
                && (q.pos[0] - to[0] - x).hypot(q.pos[1] - to[1] - y) <= SAME_PLACE
                && a.chemdraw.same_node(p.id, &b.chemdraw, q.id)
        });
        let Some(q) = found else { return false };
        used.insert(q.id);
        same.insert(p.id, q.id);
    }
    let bonds: HashMap<(u32, u32), _> = b.bonds.iter().map(|b| ((b.begin, b.end), (&b.order, &b.stereo))).collect();
    a.bonds.iter().all(|bond| {
        let (Some(&p), Some(&q)) = (same.get(&bond.begin), same.get(&bond.end)) else { return false };
        bonds.get(&(p, q)).or_else(|| bonds.get(&(q, p)).filter(|_| bond.stereo == super::BondStereo::None))
            == Some(&(&bond.order, &bond.stereo))
    })
}

fn middle_of(atoms: &[Atom]) -> [f32; 2] {
    let n = atoms.len().max(1) as f32;
    [0, 1].map(|k| atoms.iter().map(|a| a.pos[k]).sum::<f32>() / n)
}

/// The middle of the lower edge of what `points` cover.
fn foot(points: impl Iterator<Item = [f32; 2]>) -> Option<[f32; 2]> {
    Bounds::around(points).map(|b| [(b.min[0] + b.max[0]) * 0.5, b.max[1]])
}

/// What a ChemDraw document says of a compound.
pub(super) enum Found {
    /// A structure with a name, by one of its atoms, and the text bound to it.
    Source { atom: u32, key: String, name: String, caption: Option<u32> },
    /// A label: the key and the name it is tagged with, what it reads, and the structure inside it.
    Label { atom: u32, tag: Option<(String, String)>, text: Option<String>, inside: Option<Arc<Molecule>> },
    /// A text with labels of one, with the structure if that is nowhere else.
    Text { text: u32, key: String, name: String, runs: Runs, inside: Option<Arc<Molecule>> },
}

/// Where in a text of a ChemDraw document the labels of one name are.
pub(super) struct Runs {
    /// The first character of each.
    pub at: Vec<usize>,
    /// What the text said then.
    pub was: Arc<str>,
}

impl Runs {
    /// Where the labels `name` are in `now`, where that is certain: the text is the same, or what stands
    /// between two commas is, and there is one such only.
    fn found(&self, name: &str, now: &str) -> Vec<Range<usize>> {
        let label: Vec<char> = name.chars().collect();
        let (was, is): (Vec<char>, Vec<char>) = (self.was.chars().collect(), now.chars().collect());
        let (then, there) = (items(&was), items(&is));
        // Where each item is, of those there are once.
        fn once<'a>(all: &[(usize, &'a [char])]) -> HashMap<&'a [char], Option<usize>> {
            let mut out = HashMap::new();
            for (at, item) in all {
                out.entry(*item).and_modify(|place| *place = None).or_insert(Some(*at));
            }
            out
        }
        let (once_then, once_there) = (once(&then), once(&there));
        let same = was == is;
        let place = |at: usize| {
            let end = at.checked_add(label.len())?;
            if was.get(at..end)? != label {
                return None;
            }
            if same {
                return Some(at..end);
            }
            let (from, item) = then[..then.partition_point(|(from, _)| *from <= at)].last()?;
            if end > from + item.len() || once_then.get(item)?.is_none() {
                return None;
            }
            let from = (*once_there.get(item)?)? + (at - from);
            Some(from..from + label.len())
        };
        self.at.iter().filter_map(|&at| place(at)).collect()
    }
}

/// What stands between the commas, semicolons and line breaks of `text`, without the spaces around it, and where.
fn items(text: &[char]) -> Vec<(usize, &[char])> {
    let mut out = Vec::new();
    let mut at = 0;
    for item in text.split(|c| ",;\n".contains(*c)) {
        let from = item.iter().take_while(|c| c.is_whitespace()).count();
        let end = item.len() - item[from..].iter().rev().take_while(|c| c.is_whitespace()).count();
        out.push((at + from, &item[from..end]));
        at += item.len() + 1;
    }
    out
}

impl Molecule {
    pub fn compounds(&self) -> &[Compound] {
        &self.compounds
    }

    pub fn compound_by_id(&self, id: u32) -> Option<&Compound> {
        self.compounds.iter().find(|c| c.id == id)
    }

    /// The compound `name` means: of several of that name (files put together can have them), the first
    /// whose structure is on the page.
    pub fn compound_named(&self, name: &str) -> Option<&Compound> {
        let named = || self.compounds.iter().filter(|c| c.name == name);
        named().find(|c| self.is_linked(c)).or_else(|| named().next())
    }

    /// The compound that a label `name` in text `text` is of: where several have the name the one the text is
    /// [said](Compound::texts) to mean, or else [the first](Self::compound_named).
    pub fn compound_in(&self, text: u32, name: &str) -> Option<&Compound> {
        let own = self.compounds.iter().find(|c| c.name == name && c.texts.contains(&text));
        own.or_else(|| self.compound_named(name))
    }

    /// The labels in `text`: where each is in its characters, and the structure it stands for.
    pub(crate) fn labels_in(&self, text: &PageText) -> Vec<(Range<usize>, Named)> {
        if self.compounds.is_empty() {
            return Vec::new();
        }
        let mut of: HashMap<String, Option<Named>> = HashMap::new();
        let mut named = |name: &str| {
            let of = of.entry(name.to_owned()).or_insert_with(|| {
                let c = self.compound_in(text.id, name)?;
                let formula = MolecularFormula::of(&*self.compound_structure(c.id)?);
                Some(Named { id: c.id, name: c.name.clone(), formula })
            });
            of.clone()
        };
        text.labels().into_iter().filter_map(|(range, name)| Some((range, named(&name)?))).collect()
    }

    /// The compounds that `text` has labels of, each once.
    pub fn compounds_named(&self, text: &PageText) -> Vec<u32> {
        let mut told = HashSet::new();
        let names = text.labels().into_iter().map(|(_, name)| name).filter(|name| told.insert(name.clone()));
        names.filter_map(|name| self.compound_in(text.id, &name)).map(|c| c.id).collect()
    }

    /// The compound that atom `label` is the label of.
    pub fn compound_of_label(&self, label: u32) -> Option<&Compound> {
        self.compound_by_id(self.atom_by_id(label)?.compound?)
    }

    /// The compound whose structure atom `atom` is in.
    pub fn compound_with(&self, atom: u32) -> Option<&Compound> {
        if self.compounds.is_empty() {
            return None;
        }
        let structure: HashSet<u32> = self.connected_atoms(atom).into_iter().collect();
        self.compounds.iter().find(|c| self.told_by(c).is_some_and(|a| structure.contains(&a)))
    }

    /// How many names of the file the drawing was read from were not read, being too many: their labels are
    /// ordinary text now.
    pub fn names_left_out(&self) -> usize {
        self.names_left_out
    }

    /// How many labels in texts of the file the drawing was read from were not found again, as another program had
    /// changed the text: they are ordinary text now.
    pub fn labels_lost(&self) -> usize {
        self.labels_lost
    }

    /// Whether any atom is a label.
    pub fn has_labels(&self) -> bool {
        !self.compounds.is_empty() && self.atoms.iter().any(|a| a.compound.is_some())
    }

    /// Whether the structure of `compound` is on the page.
    pub fn is_linked(&self, compound: &Compound) -> bool {
        self.told_by(compound).is_some()
    }

    /// The first atom of its source that is still there.
    fn told_by(&self, compound: &Compound) -> Option<u32> {
        compound.source.iter().copied().find(|&a| self.atom_by_id(a).is_some_and(|a| a.compound.is_none()))
    }

    /// The atoms of `compound`'s structure on the page as it is now; none for an unlinked one.
    pub fn compound_source(&self, compound: &Compound) -> Vec<u32> {
        let Some(first) = self.told_by(compound) else { return Vec::new() };
        let mut rest = self.connected_atoms(first);
        rest.retain(|&a| a != first);
        rest.sort_unstable();
        std::iter::once(first).chain(rest).collect()
    }

    /// The structure of compound `id`: what is on the page now, or what was last there.
    pub fn compound_structure(&self, id: u32) -> Option<Arc<Molecule>> {
        #[cfg(test)]
        tests::STRUCTURES.with(|n| n.set(n.get() + 1));
        let compound = self.compound_by_id(id)?;
        let source = self.compound_source(compound);
        if source.is_empty() { compound.snapshot.clone() } else { Some(Arc::new(self.structure_alone(&source))) }
    }

    /// The structure that atom `label` stands for; an empty drawing when it stands for none.
    pub fn structure_of(&self, label: u32) -> Molecule {
        let compound = self.compound_of_label(label).map(|c| c.id);
        compound.and_then(|id| self.compound_structure(id)).map(Arc::unwrap_or_clone).unwrap_or_default()
    }

    /// The structure made of `atoms` with all that is chemistry about it: its brackets and what is
    /// kept of its ChemDraw document (isotopes, radicals) too.
    fn structure_alone(&self, atoms: &[u32]) -> Molecule {
        let keep: HashSet<u32> = atoms.iter().copied().collect();
        let mut m = Molecule {
            atoms: self.atoms.iter().filter(|a| keep.contains(&a.id)).cloned().collect(),
            bonds: self.bonds.iter().filter(|b| keep.contains(&b.begin) && keep.contains(&b.end)).cloned().collect(),
            ring_fills: self.ring_fills.iter().filter(|f| f.atoms.iter().all(|a| keep.contains(a))).cloned().collect(),
            chemdraw: self.chemdraw.clone(),
            ..Molecule::default()
        };
        let on_it = |b: &&PageObject| {
            b.as_bracket().is_some_and(|b| !b.atoms.is_empty() && b.atoms.iter().all(|a| keep.contains(a)))
        };
        m.objects = self.objects.iter().filter(on_it).cloned().collect();
        m.chemdraw.retain(&keep, &m.bonds.iter().map(|b| b.id).collect());
        let ids = m.atoms.iter().map(|a| a.id).chain(m.bonds.iter().map(|b| b.id));
        m.next_id = ids.chain(m.objects.iter().map(PageObject::id)).max().map_or(1, |id| id + 1);
        m
    }

    /// The drawing with every label replaced by the structure it stands for, its middle where the label
    /// is. This is what is to be read of a drawing's chemistry; a drawing without labels is given back
    /// as it is. A label that stands for nothing, or that is bonded, stays: it is of no known element.
    ///
    /// Labels beyond [`MOST_PUT_IN`] atoms stay too.
    pub fn resolve_compounds(&self) -> Resolved<'_> {
        self.resolve_compounds_from(0)
    }

    /// [`resolve_compounds`](Self::resolve_compounds), with ids of at least `first` for what is put in, so
    /// that they are the same however many ids were given in the drawing before.
    pub fn resolve_compounds_from(&self, first: u32) -> Resolved<'_> {
        if !self.has_labels() {
            return Resolved { molecule: Cow::Borrowed(self), owner: HashMap::new() };
        }
        let mut out = self.clone();
        out.next_id = out.next_id.max(first);
        let (mut atoms, mut bonds) = (0, 0);
        let mut owner = HashMap::new();
        let mut structures: HashMap<u32, Option<Arc<Molecule>>> = HashMap::new();
        let bonded: HashSet<u32> = self.bonds.iter().flat_map(|b| [b.begin, b.end]).collect();
        for label in self.atoms.iter().filter(|a| a.compound.is_some() && !bonded.contains(&a.id)) {
            let Some(id) = label.compound else { continue };
            let structure = structures.entry(id).or_insert_with(|| self.compound_structure(id));
            if let Some(structure) = structure
                && atoms + structure.atoms.len() <= MOST_PUT_IN
                && bonds + structure.bonds.len() <= MOST_PUT_IN
            {
                (atoms, bonds) = (atoms + structure.atoms.len(), bonds + structure.bonds.len());
                let put_in = out.put_in_for(label, structure);
                owner.extend(put_in.into_iter().map(|a| (a, label.id)));
            }
        }
        let gone: HashSet<u32> = owner.values().copied().collect();
        out.atoms.retain(|a| !gone.contains(&a.id));
        Resolved { molecule: Cow::Owned(out), owner }
    }

    fn is_bonded(&self, atom: u32) -> bool {
        self.bonds.iter().any(|b| b.begin == atom || b.end == atom)
    }

    /// Put `structure` in where `label` is, and in its place in all that names it (what it is on an arrow
    /// with, its cell of a layout frame, its brackets, its column of a table): the new atoms. The
    /// label itself is still there.
    fn put_in_for(&mut self, label: &Atom, structure: &Molecule) -> Vec<u32> {
        if structure.atoms.is_empty() {
            return Vec::new();
        }
        let middle = middle_of(&structure.atoms);
        let new = self.insert(structure, [label.pos[0] - middle[0], label.pos[1] - middle[1]]);
        let atoms: Vec<u32> = structure.atoms.iter().filter_map(|a| new.atoms.get(&a.id).copied()).collect();
        let first = atoms[0];
        let put = |ids: &mut Vec<u32>| {
            if let Some(at) = ids.iter().position(|&a| a == label.id) {
                ids.splice(at..=at, atoms.iter().copied());
            }
        };
        self.on_arrows.iter_mut().for_each(|on| put(&mut on.what.atoms));
        self.layouts.iter_mut().flat_map(|f| &mut f.cells).for_each(|c| put(&mut c.atoms));
        for o in &mut self.objects {
            match o {
                PageObject::Bracket(b) => put(&mut b.atoms),
                PageObject::Table(t) => {
                    let entries = t.reactants.iter_mut().chain(&mut t.products);
                    entries.filter(|e| e.atom == Some(label.id)).for_each(|e| e.atom = Some(first));
                }
                PageObject::Curly(c) => {
                    for end in [&mut c.from, &mut c.to] {
                        if *end == CurlyEnd::Atom(label.id) {
                            *end = CurlyEnd::Point(label.pos);
                        }
                    }
                }
                _ => {}
            }
        }
        atoms
    }

    /// Put the structure that atom `label` stands for in its place, for good: what comes of it is no
    /// longer the compound's. Its atoms; `None` when it is no label, or stands for nothing.
    pub fn expand_compound_label(&mut self, label: u32) -> Option<Vec<u32>> {
        let atom = self.atom_by_id(label)?.clone();
        let structure = self.compound_structure(atom.compound?)?;
        if self.is_bonded(label) {
            return None;
        }
        let atoms = self.put_in_for(&atom, &structure);
        if atoms.is_empty() {
            return None;
        }
        self.remove_atom(label);
        Some(atoms)
    }

    /// Have the unlinked compound of key `key` stand for `structure` from now on: for a file whose labels were
    /// changed inside, beside a copy of the drawing that was not. False when there is none.
    pub fn set_last_structure(&mut self, key: &str, structure: Arc<Molecule>) -> bool {
        let at = self.compounds.iter().position(|c| c.key == key && !self.is_linked(c));
        match (at, only_a_structure(structure)) {
            (Some(at), Some(structure)) => {
                self.compounds[at].snapshot = Some(structure);
                true
            }
            _ => false,
        }
    }

    /// The compounds that the labels among the atoms stand for, by themselves: what a part of this
    /// drawing takes with it when their structures are not in the part.
    pub(super) fn compounds_labelled(&self, atoms: &[Atom]) -> Vec<Compound> {
        self.alone(atoms.iter().filter_map(|a| a.compound).collect())
    }

    /// The compounds `used` without their place on the page.
    fn alone(&self, used: HashSet<u32>) -> Vec<Compound> {
        let used = self.compounds.iter().filter(|c| used.contains(&c.id));
        used.map(|c| Compound {
            caption: None,
            source: Vec::new(),
            snapshot: self.compound_structure(c.id),
            texts: Vec::new(),
            ..c.clone()
        })
        .collect()
    }

    /// Of the compounds, those that are in a part of the drawing with the atoms `atoms` and the objects
    /// `objects`: the ones that are there whole, and those with a label there, in a text too.
    pub(super) fn compounds_in(&self, atoms: &[Atom], objects: &HashSet<u32>) -> Vec<Compound> {
        if self.compounds.is_empty() {
            return Vec::new();
        }
        let there: HashSet<u32> = atoms.iter().map(|a| a.id).collect();
        let texts = self.objects.iter().filter_map(PageObject::as_text).filter(|t| objects.contains(&t.id));
        let named: Vec<(u32, u32)> =
            texts.flat_map(|t| self.compounds_named(t).into_iter().map(|c| (c, t.id))).collect();
        let used = atoms.iter().filter_map(|a| a.compound).chain(named.iter().map(|n| n.0));
        let mut labelled = self.alone(used.collect());
        let mut own = Vec::new();
        for c in &self.compounds {
            let source = self.compound_source(c);
            if !source.is_empty() && source.iter().all(|a| there.contains(a)) {
                let caption = c.caption.filter(|o| objects.contains(o));
                own.push(Compound { caption, source, snapshot: None, texts: Vec::new(), ..c.clone() });
            } else if let Some(at) = labelled.iter().position(|l| l.id == c.id) {
                own.push(labelled.swap_remove(at));
            }
        }
        for c in &mut own {
            c.texts = named.iter().filter(|(id, _)| *id == c.id).map(|(_, text)| *text).collect();
        }
        own
    }

    /// A number no compound and no text has yet for a name.
    pub fn next_compound_name(&self) -> String {
        let texts = self.objects.iter().filter_map(PageObject::as_text).filter_map(caption_name);
        let number = |name: String| {
            let digits: String = name.chars().take_while(char::is_ascii_digit).collect();
            digits.parse::<u32>().ok()
        };
        let used: HashSet<u32> =
            self.compounds.iter().map(|c| c.name.clone()).chain(texts).filter_map(number).collect();
        (1..).find(|n| !used.contains(n)).unwrap_or(1).to_string()
    }

    /// Where the name of the structure that `atom` is in goes: under its middle.
    pub(crate) fn caption_place(&self, atom: u32) -> [f32; 2] {
        let atoms = self.connected_atoms(atom);
        let at = foot(atoms.iter().filter_map(|&a| self.atom_by_id(a)).map(|a| a.pos)).unwrap_or_default();
        [at[0], at[1] + CAPTION_DROP]
    }

    /// Whether the structure that `atom` is in can be given the name `name`: it is no label, has no name
    /// yet, and the name is one, and no other structure's.
    pub fn can_name(&self, atom: u32, name: &str) -> Result<(), CompoundNotice> {
        if self.atom_by_id(atom).is_none() {
            return Err(CompoundNotice::NotOneStructure);
        }
        if let Some(c) = self.compound_of_label(atom) {
            return Err(CompoundNotice::LabelOfLabel(c.name.clone()));
        }
        if compound_name(name).as_deref() != Some(name) {
            return Err(CompoundNotice::BadName(name.to_owned()));
        }
        let own = self.compound_with(atom).map(|c| c.id);
        let taken = |c: &Compound| c.name == name && Some(c.id) != own && (own.is_some() || self.is_linked(c));
        match self.compounds.iter().any(taken) {
            true => Err(CompoundNotice::NameTaken(name.to_owned())),
            false => Ok(()),
        }
    }

    /// Give the structure that `atom` is in the name `name`, shown by the text `caption`: the compound's
    /// id. A name whose structure is gone goes on as this one's, and its labels stand for this
    /// ([`CompoundNotice::Relinked`]).
    pub fn name_compound(
        &mut self,
        atom: u32,
        name: &str,
        caption: Option<u32>,
    ) -> Result<(u32, Option<CompoundNotice>), CompoundNotice> {
        self.can_name(atom, name)?;
        if let Some(id) = self.compound_with(atom).map(|c| c.id) {
            self.rename(id, name);
            if let Some(c) = self.compounds.iter_mut().find(|c| c.id == id) {
                c.caption = caption.or(c.caption);
            }
            return Ok((id, None));
        }
        let first = self.connected_atoms(atom).into_iter().min().unwrap_or(atom);
        if let Some(c) = self.compounds.iter_mut().find(|c| c.name == name) {
            (c.source, c.caption, c.snapshot) = (vec![first], caption, None);
            let c = c.clone();
            let source = self.compound_source(&c);
            self.compounds.iter_mut().filter(|o| o.id == c.id).for_each(|o| o.source = source.clone());
            let in_text = |t: &PageText| self.compounds_named(t).contains(&c.id);
            let labelled = self.atoms.iter().any(|a| a.compound == Some(c.id))
                || self.objects.iter().filter_map(PageObject::as_text).any(in_text);
            return Ok((c.id, labelled.then(|| CompoundNotice::Relinked(name.to_owned()))));
        }
        let id = self.alloc_id();
        let key = Keys::default().make(self);
        let mut compound =
            Compound { id, key, name: name.to_owned(), caption, source: vec![first], snapshot: None, texts: vec![] };
        compound.source = self.compound_source(&compound);
        self.compounds.push(compound);
        self.tie_written_entries();
        Ok((id, None))
    }

    /// Have compound `id` be called `name`, by all its labels.
    fn rename(&mut self, id: u32, name: &str) {
        if self.compound_by_id(id).is_none_or(|c| c.name == name) {
            return;
        }
        self.tie_written_entries();
        self.rename_in_texts(id, name);
        let Some(c) = self.compounds.iter_mut().find(|c| c.id == id) else { return };
        c.name = name.to_owned();
        for a in self.atoms.iter_mut().filter(|a| a.compound == Some(id)) {
            a.element = label_of(name);
        }
    }

    /// Put a label of compound `id` at `at`; the new atom.
    pub fn add_compound_label(&mut self, id: u32, at: [f32; 2]) -> Option<u32> {
        let label = label_of(&self.compound_by_id(id)?.name);
        let atom = self.add_atom(label, at, 0);
        self.atoms.last_mut()?.compound = Some(id);
        Some(atom)
    }

    /// Bring the compounds up to date with what was drawn since `before`: their structures and names, and
    /// the labels of what was renamed. What was done is refused as a whole when it changed a label into
    /// something that is none (bonded it, charged it).
    ///
    /// - A structure cut in two is the compound by the piece with its first atom.
    /// - One that is gone, or has become part of another compound's, is as it was `before` from now on, and
    ///   the text that was its name goes.
    /// - A text that no longer reads a name of its own is put back as it was.
    pub fn update_compounds(&mut self, before: &Molecule) -> Result<Vec<CompoundNotice>, CompoundNotice> {
        let mut notices = Vec::new();
        if self.compounds.is_empty() {
            return Ok(notices);
        }
        self.labels_whole()?;
        self.tie_written_entries();
        let gone_from = |c: &Compound| before.compounds.iter().find(|b| b.id == c.id);

        // The structures, each of one compound.
        let mut compounds = std::mem::take(&mut self.compounds);
        let mut owner: HashMap<u32, usize> = HashMap::new();
        let mut names_gone: Vec<(u32, String)> = Vec::new();
        for k in 0..compounds.len() {
            let source = self.compound_source(&compounds[k]);
            if source.is_empty() && compounds[k].source.is_empty() {
                continue;
            }
            let taken = source.first().and_then(|a| owner.get(a)).copied();
            if source.is_empty() || taken.is_some() {
                let last = gone_from(&compounds[k]).and_then(|b| before.compound_structure(b.id));
                let c = &mut compounds[k];
                c.snapshot = last.or_else(|| c.snapshot.take());
                // The name under it goes with it, but for a text that says more.
                names_gone.extend(c.caption.map(|text| (text, c.name.clone())));
                (c.source, c.caption) = (Vec::new(), None);
                if let Some(by) = taken {
                    let (kept, lost) = (compounds[by].name.clone(), compounds[k].name.clone());
                    notices.push(CompoundNotice::Joined { kept, lost });
                }
            } else {
                owner.extend(source.iter().map(|&a| (a, k)));
                (compounds[k].source, compounds[k].snapshot) = (source, None);
            }
        }
        self.compounds = compounds;
        for (id, name) in names_gone {
            let is_name = |t: &PageText| plain_text(t).trim() == name;
            if self.object_by_id(id).and_then(PageObject::as_text).is_some_and(is_name) {
                self.remove_object(id);
            }
        }

        self.captions_with_sources(before);
        notices.extend(self.read_captions(before));
        self.drop_unused_compounds();
        self.unmark_no_labels();
        Ok(notices)
    }

    /// Whether every label is one still. One written over with something else is told by its text.
    fn labels_whole(&self) -> Result<(), CompoundNotice> {
        let labels: HashMap<u32, &Compound> =
            self.atoms.iter().filter_map(|a| Some((a.id, self.compound_by_id(a.compound?)?))).collect();
        let refused = |c: &Compound| Err(CompoundNotice::LabelIsWhole(c.name.clone()));
        if labels.is_empty() {
            return Ok(());
        }
        if let Some(c) = self.bonds.iter().find_map(|b| labels.get(&b.begin).or_else(|| labels.get(&b.end))) {
            return refused(c);
        }
        for a in &self.atoms {
            if let Some(c) = labels.get(&a.id)
                && (a.charge != 0 || !reads(&a.element, &c.name))
            {
                return refused(c);
            }
        }
        Ok(())
    }

    /// Have the names go with the structures that were moved without them. Those in layout frames and on
    /// arrows are placed with them.
    fn captions_with_sources(&mut self, before: &Molecule) {
        let was: HashMap<u32, [f32; 2]> = before.atoms.iter().map(|a| (a.id, a.pos)).collect();
        let is: HashMap<u32, [f32; 2]> = self.atoms.iter().map(|a| (a.id, a.pos)).collect();
        let cells = self.layouts.iter().flat_map(|f| &f.cells).chain(self.on_arrows.iter().map(|on| &on.what));
        let placed: HashSet<u32> = cells.flat_map(|c| c.objects.iter().copied()).collect();
        let mut moves: Vec<(u32, [f32; 2])> = Vec::new();
        for c in &self.compounds {
            let Some(caption) = c.caption.filter(|o| !placed.contains(o)) else { continue };
            let both = || c.source.iter().filter_map(|a| Some((*was.get(a)?, *is.get(a)?)));
            if let Some((from, to)) = foot(both().map(|p| p.0)).zip(foot(both().map(|p| p.1)))
                && from != to
            {
                moves.push((caption, [to[0] - from[0], to[1] - from[1]]));
            }
        }
        for (caption, by) in moves {
            let at = |m: &Molecule| m.object_by_id(caption).and_then(PageObject::as_text).map(|t| t.pos);
            if at(before).is_some() && at(before) == at(self) {
                self.objects.iter_mut().filter(|o| o.id() == caption).for_each(|o| o.translate(by));
            }
        }
    }

    /// Have the compounds be called what the texts under them say.
    fn read_captions(&mut self, before: &Molecule) -> Vec<CompoundNotice> {
        let mut notices = Vec::new();
        for k in 0..self.compounds.len() {
            let Compound { id, name, caption: Some(caption), .. } = self.compounds[k].clone() else { continue };
            let Some(text) = self.object_by_id(caption).and_then(PageObject::as_text) else {
                self.compounds[k].caption = None;
                continue;
            };
            let refused = match caption_name(text) {
                Some(new) if new == name => continue,
                Some(new) if self.compounds.iter().any(|c| c.id != id && c.name == new) => {
                    CompoundNotice::NameTaken(new)
                }
                Some(new) => {
                    self.rename(id, &new);
                    continue;
                }
                None => CompoundNotice::BadName(plain_text(text)),
            };
            notices.push(refused);
            let old = before.object_by_id(caption).and_then(PageObject::as_text).map(|t| t.text.clone());
            let old = old.filter(|t| {
                caption_name(&PageText { text: t.clone(), ..text.clone() }).as_deref() == Some(name.as_str())
            });
            if let Some(PageObject::Text(t)) = self.object_by_id_mut(caption) {
                t.text = old.unwrap_or_else(|| label_of(&name));
            }
        }
        notices
    }

    /// Forget the compounds that nothing says any more: no text under a structure, and no label.
    fn drop_unused_compounds(&mut self) {
        let texts = self.objects.iter().filter_map(PageObject::as_text).flat_map(|t| self.compounds_named(t));
        let labelled: HashSet<u32> = self.atoms.iter().filter_map(|a| a.compound).chain(texts).collect();
        self.compounds.retain(|c| c.caption.is_some() || labelled.contains(&c.id));
    }

    /// Have what is marked as a label in a text, and is the name of nothing, be ordinary text.
    fn unmark_no_labels(&mut self) {
        let names: HashSet<String> = self.compounds.iter().map(|c| c.name.clone()).collect();
        for o in &mut self.objects {
            if let PageObject::Text(t) = o {
                t.unlabel(|name| names.contains(name));
            }
        }
    }

    /// Read no more names than [`MOST_COMPOUNDS`], and keep how many there were beyond that.
    pub(super) fn limit_compounds(&mut self) {
        self.names_left_out = self.compounds.len().saturating_sub(MOST_COMPOUNDS);
        self.compounds.truncate(MOST_COMPOUNDS);
    }

    /// Drop what does not hold of the compounds, and of the labels: for what is saved, and what is read,
    /// which can say anything.
    pub(super) fn check_compounds(&mut self) {
        if self.compounds.is_empty() {
            self.atoms.iter_mut().for_each(|a| a.compound = None);
            self.unmark_no_labels();
            return;
        }
        let mut new_keys = Keys::default();
        let mut compounds = std::mem::take(&mut self.compounds);
        let texts: HashSet<u32> =
            self.objects.iter().filter_map(PageObject::as_text).filter(|t| !t.is_blank()).map(|t| t.id).collect();
        let bonded: HashSet<u32> = self.bonds.iter().flat_map(|b| [b.begin, b.end]).collect();
        let mut named: HashMap<u32, &str> = HashMap::new();
        compounds.iter().rev().for_each(|c| _ = named.insert(c.id, &c.name));
        for a in self.atoms.iter_mut().filter(|a| a.compound.is_some()) {
            let holds = |name: &&&str| a.charge == 0 && !bonded.contains(&a.id) && reads(&a.element, name);
            a.compound = a.compound.filter(|id| named.get(id).filter(holds).is_some());
        }
        let labels: HashSet<u32> = self.atoms.iter().filter(|a| a.compound.is_some()).map(|a| a.id).collect();
        let mut structure: HashMap<u32, usize> = HashMap::new();
        for (k, atoms) in self.structures().into_iter().enumerate() {
            structure.extend(atoms.into_iter().map(|a| (a, k)));
        }
        let (mut ids, mut keys) = (HashSet::new(), HashSet::new());
        let (mut captions, mut sources) = (HashSet::new(), HashSet::new());
        compounds.retain_mut(|c| {
            if !ids.insert(c.id) || compound_name(&c.name).as_deref() != Some(c.name.as_str()) {
                return false;
            }
            if !is_key(&c.key) || !keys.insert(c.key.clone()) {
                c.key = new_keys.make(self);
                keys.insert(c.key.clone());
            }
            c.caption = c.caption.filter(|t| texts.contains(t) && captions.insert(*t));
            c.texts.retain(|t| texts.contains(t));
            c.source.retain(|a| structure.contains_key(a) && !labels.contains(a));
            let of = c.source.first().map(|a| structure[a]);
            c.source.retain(|a| structure.get(a).copied() == of);
            if of.is_some_and(|k| !sources.insert(k)) {
                c.source.clear();
            }
            if c.source.is_empty() {
                (c.caption, c.snapshot) = (None, c.snapshot.take().and_then(only_a_structure));
            } else {
                c.snapshot = None;
            }
            !c.source.is_empty() || c.snapshot.is_some()
        });
        let left: HashSet<u32> = compounds.iter().map(|c| c.id).collect();
        self.atoms.iter_mut().for_each(|a| a.compound = a.compound.filter(|id| left.contains(id)));
        self.compounds = compounds;
        self.unmark_no_labels();
    }

    /// Make compounds of what was `found` of them in a ChemDraw document this drawing was read from, the
    /// structures first.
    pub(super) fn adopt_compounds(&mut self, found: Vec<Found>) {
        // Where each is among those adopted.
        let mut by_key: HashMap<String, usize> = HashMap::new();
        let mut by_name: HashMap<String, Vec<usize>> = HashMap::new();
        let mut new_keys = Keys::default();
        let mut compounds: Vec<Compound> = Vec::new();
        // What each stands for, to compare what is inside the labels with.
        let mut structures: Vec<Option<Arc<Molecule>>> = Vec::new();
        let mut structure: HashMap<u32, usize> = HashMap::new();
        for (k, atoms) in self.structures().into_iter().enumerate() {
            structure.extend(atoms.into_iter().map(|a| (a, k)));
        }
        let bonded: HashSet<u32> = self.bonds.iter().flat_map(|b| [b.begin, b.end]).collect();
        let place: HashMap<u32, usize> = self.atoms.iter().enumerate().map(|(k, a)| (a.id, k)).collect();
        let reads: HashMap<u32, String> = self
            .objects
            .iter()
            .filter_map(PageObject::as_text)
            .filter_map(|t| Some((t.id, caption_name(t)?)))
            .collect();
        // What an arrow is read by is of the arrow, however near a structure it is.
        let of_arrows: HashSet<u32> =
            self.arrow_texts().iter().map(|t| t.id).chain(self.all_on_arrows().1.iter().copied()).collect();
        let mut named: HashSet<usize> = HashSet::new();
        let mut captions: HashSet<u32> = HashSet::new();
        let mut marks: HashMap<u32, Vec<(Range<usize>, String)>> = HashMap::new();
        for found in found {
            match found {
                Found::Source { atom, key, name, caption } => {
                    let Some(&own) = structure.get(&atom) else { continue };
                    if by_key.contains_key(&key) || !named.insert(own) {
                        continue;
                    }
                    let free = |t: &u32| reads.contains_key(t) && !captions.contains(t);
                    let caption = caption.filter(free).or_else(|| {
                        let near = |t: &u32| free(t) && !of_arrows.contains(t) && reads[t] == name;
                        self.name_under(atom, near)
                    });
                    captions.extend(caption);
                    let now = caption.map_or_else(|| name.clone(), |t| reads[&t].clone());
                    let id = self.alloc_id();
                    let key_now = if is_key(&key) { key.clone() } else { new_keys.make(self) };
                    let mut c = Compound {
                        id,
                        key: key_now,
                        name: now,
                        caption,
                        source: vec![atom],
                        snapshot: None,
                        texts: vec![],
                    };
                    c.source = self.compound_source(&c);
                    by_key.insert(key, compounds.len());
                    by_name.entry(c.name.clone()).or_default().push(compounds.len());
                    structures.push(None);
                    compounds.push(c);
                }
                Found::Label { atom, tag, text, inside } => {
                    let Some(&k) = place.get(&atom) else { continue };
                    if bonded.contains(&atom) || structure.get(&atom).is_some_and(|s| named.contains(s)) {
                        continue;
                    }
                    // What was typed over it in ChemDraw is another label.
                    let tag = tag.filter(|(_, name)| text.as_ref().is_none_or(|text| text == name));
                    let of_key = tag.as_ref().and_then(|(key, _)| by_key.get(key)).copied();
                    let mut same = |at: usize| {
                        let c = &compounds[at];
                        let there = structures[at].get_or_insert_with(|| match &c.snapshot {
                            Some(last) => last.clone(),
                            None => Arc::new(self.structure_alone(&c.source)),
                        });
                        inside.as_ref().is_some_and(|inside| Arc::ptr_eq(there, inside) || same_drawing(there, inside))
                    };
                    let known = match of_key {
                        Some(at) if !compounds[at].source.is_empty() || same(at) => Some(at),
                        _ => text
                            .as_ref()
                            .and_then(|t| by_name.get(t))
                            .and_then(|all| all.iter().copied().find(|&at| same(at))),
                    };
                    let name = text.or_else(|| Some(tag.as_ref()?.1.clone()));
                    let at = match (known, inside, name) {
                        (Some(at), ..) => at,
                        (None, Some(inside), Some(name)) => {
                            let key = tag.map(|(key, _)| key).filter(|k| is_key(k) && !by_key.contains_key(k));
                            let key = key.unwrap_or_else(|| new_keys.make(self));
                            let id = self.alloc_id();
                            by_key.insert(key.clone(), compounds.len());
                            by_name.entry(name.clone()).or_default().push(compounds.len());
                            structures.push(None);
                            let snapshot = Some(inside);
                            compounds.push(Compound {
                                id,
                                key,
                                name,
                                caption: None,
                                source: vec![],
                                snapshot,
                                texts: vec![],
                            });
                            compounds.len() - 1
                        }
                        _ => continue,
                    };
                    let a = &mut self.atoms[k];
                    (a.element, a.charge, a.compound) = (label_of(&compounds[at].name), 0, Some(compounds[at].id));
                }
                Found::Text { text, key, name, runs, inside } => {
                    let Some(t) = self.object_by_id(text).and_then(PageObject::as_text) else { continue };
                    let places = runs.found(&name, &t.rich().chars().collect::<String>());
                    self.labels_lost += runs.at.len() - places.len();
                    if places.is_empty() {
                        continue;
                    }
                    let at = match (by_key.get(&key).copied(), inside) {
                        (Some(at), _) => at,
                        (None, Some(inside)) if compound_name(&name).as_deref() == Some(name.as_str()) => {
                            let id = self.alloc_id();
                            by_key.insert(key.clone(), compounds.len());
                            by_name.entry(name.clone()).or_default().push(compounds.len());
                            structures.push(None);
                            let key = if is_key(&key) { key } else { new_keys.make(self) };
                            let snapshot = Some(inside);
                            compounds.push(Compound {
                                id,
                                key,
                                name,
                                caption: None,
                                source: vec![],
                                snapshot,
                                texts: vec![],
                            });
                            compounds.len() - 1
                        }
                        _ => continue,
                    };
                    let own = compounds[at].name.clone();
                    marks.entry(text).or_default().extend(places.into_iter().map(|place| (place, own.clone())));
                    // Said only where the name alone does not tell.
                    let several = by_name.get(&compounds[at].name).is_some_and(|all| all.len() > 1);
                    if several && !compounds[at].texts.contains(&text) {
                        compounds[at].texts.push(text);
                    }
                }
            }
        }
        self.compounds = compounds;
        for (text, mut labels) in marks {
            labels.sort_by_key(|(range, _)| range.start);
            labels.dedup_by(|b, a| b.0.start < a.0.end);
            if let Some(PageObject::Text(t)) = self.object_by_id_mut(text) {
                t.relabel(&labels);
            }
        }
        self.limit_compounds();
        self.check_compounds();
    }

    /// The text right under the structure that `atom` is in, of those that are `free` for its name.
    fn name_under(&self, atom: u32, free: impl Fn(&u32) -> bool) -> Option<u32> {
        let at = self.caption_place(atom);
        let texts = self.objects.iter().filter_map(PageObject::as_text).filter(|t| free(&t.id));
        let near = texts.map(|t| ((t.pos[0] - at[0]).hypot(t.pos[1] - at[1]), t.id));
        near.filter(|(far, _)| *far <= 2.0 * CAPTION_DROP).min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, id)| id)
    }

    /// Take in the compounds of `other`, whose atoms and objects were put in as `atoms` and `objects`
    /// says: each as the one it already is here, or as one more.
    pub(super) fn insert_compounds(
        &mut self,
        other: &Molecule,
        atoms: &HashMap<u32, u32>,
        objects: &HashMap<u32, u32>,
    ) -> Vec<CompoundNotice> {
        let mut notices = Vec::new();
        // Nothing that is no label there is one here.
        let theirs = other.objects.iter().filter_map(PageObject::as_text).filter(|t| has_labels(&t.text));
        for t in theirs {
            if let Some(PageObject::Text(own)) = objects.get(&t.id).and_then(|&id| self.object_by_id_mut(id)) {
                own.unlabel(|name| other.compound_in(t.id, name).is_some());
            }
        }
        if other.compounds.is_empty() {
            if other.atoms.iter().all(|a| a.compound.is_none()) {
                return notices;
            }
            // Nothing it brings is a label of what is here.
            for a in self.atoms.iter_mut().filter(|a| a.compound.is_some()) {
                if atoms.values().any(|&new| new == a.id) {
                    a.compound = None;
                }
            }
            return notices;
        }
        let mut new_keys = Keys::default();
        let mut is: HashMap<u32, u32> = HashMap::new();
        // What the texts here mean stays so when another of the name comes.
        let said: Vec<(u32, u32)> = self
            .objects
            .iter()
            .filter_map(PageObject::as_text)
            .filter(|t| !objects.values().any(|new| *new == t.id))
            .flat_map(|t| self.compounds_named(t).into_iter().map(|c| (c, t.id)))
            .collect();
        for c in &other.compounds {
            let texts: Vec<u32> = c.texts.iter().filter_map(|t| objects.get(t).copied()).collect();
            let source: Vec<u32> = other.compound_source(c).iter().filter_map(|a| atoms.get(a).copied()).collect();
            let caption = c.caption.and_then(|o| objects.get(&o).copied());
            let theirs = || other.compound_structure(c.id);
            let same = |own: &Compound, mol: &Molecule| {
                mol.compound_structure(own.id).zip(theirs()).is_some_and(|(a, b)| same_drawing(&a, &b))
            };
            let by_key = self.compounds.iter().find(|own| own.key == c.key);
            // One whose structure is gone keeps what it was last: an older copy is another compound.
            let here = by_key.filter(|own| self.is_linked(own) || same(own, self));
            let here = here.or_else(|| self.compounds.iter().find(|own| own.name == c.name && same(own, self)));
            let labelled = other.atoms.iter().any(|a| a.compound == Some(c.id)) || !texts.is_empty();
            if labelled && here.is_some_and(|own| self.is_linked(own) && !same(own, self)) {
                notices.push(CompoundNotice::Follows(c.name.clone()));
            }
            if let Some(own) = here.map(|own| own.id) {
                is.insert(c.id, own);
                // Its structure is back.
                let linked = self.compound_by_id(own).is_some_and(|own| self.is_linked(own));
                if !linked && !source.is_empty() {
                    let own = self.compounds.iter_mut().find(|o| o.id == own).expect("found above");
                    (own.source, own.caption, own.snapshot) = (source, caption, None);
                }
                continue;
            }
            let key = if by_key.is_some() { new_keys.make(other) } else { c.key.clone() };
            let mut apart = false;
            for own in self.compounds.iter_mut().filter(|own| own.name == c.name) {
                own.texts.extend(said.iter().filter(|(id, _)| *id == own.id).map(|(_, text)| *text));
                own.texts.sort_unstable();
                own.texts.dedup();
                apart = true;
            }
            if apart {
                notices.push(CompoundNotice::KeptApart(c.name.clone()));
            }
            let snapshot = if source.is_empty() { theirs() } else { None };
            let id = self.alloc_id();
            is.insert(c.id, id);
            self.compounds.push(Compound { id, key, name: c.name.clone(), caption, source, snapshot, texts });
        }
        // What was typed for them in a table that came along is of the one each is here.
        let keys: HashMap<&str, String> = other
            .compounds
            .iter()
            .filter_map(|c| Some((c.key.as_str(), self.compound_by_id(*is.get(&c.id)?)?.key.clone())))
            .collect();
        let put_in: HashSet<u32> = objects.values().copied().collect();
        for o in self.objects.iter_mut().filter(|o| put_in.contains(&o.id())) {
            let PageObject::Table(table) = o else { continue };
            for entry in table.written.iter_mut().flatten() {
                if let Some(key) = entry.compound.as_deref().and_then(|key| keys.get(key)) {
                    entry.compound = Some(key.clone());
                }
            }
        }
        let new: HashSet<u32> = atoms.values().copied().collect();
        for a in self.atoms.iter_mut().filter(|a| new.contains(&a.id)) {
            a.compound = a.compound.and_then(|id| is.get(&id).copied());
        }
        // So are the labels in the texts, called what it is called here.
        for t in other.objects.iter().filter_map(PageObject::as_text).filter(|t| has_labels(&t.text)) {
            let mut labels = Vec::new();
            for (range, name) in t.labels() {
                let own = other.compound_in(t.id, &name).and_then(|c| self.compound_by_id(*is.get(&c.id)?));
                labels.extend(own.map(|own| (range, own.name.clone(), own.id)));
            }
            let Some(&text) = objects.get(&t.id) else { continue };
            for id in labels.iter().map(|l| l.2).collect::<HashSet<u32>>() {
                let Some(name) = self.compound_by_id(id).map(|c| c.name.clone()) else { continue };
                let several = self.compounds.iter().filter(|c| c.name == name).count() > 1;
                if let Some(own) = self.compounds.iter_mut().find(|c| c.id == id)
                    && several
                    && !own.texts.contains(&text)
                {
                    own.texts.push(text);
                }
            }
            if let Some(PageObject::Text(own)) = self.object_by_id_mut(text) {
                own.relabel(&labels.into_iter().map(|(range, name, _)| (range, name)).collect::<Vec<_>>());
            }
        }
        // One that was renamed since the copy is called what it is called here.
        for id in is.into_values().collect::<HashSet<u32>>() {
            let Some(name) = self.compound_by_id(id).map(|c| c.name.clone()) else { continue };
            for a in self.atoms.iter_mut().filter(|a| a.compound == Some(id) && !reads(&a.element, &name)) {
                a.element = label_of(&name);
            }
        }
        notices
    }
}

/// `snapshot` as one: the atoms of a structure and what stands on them. `None` when nothing is left, or
/// it is larger than a file may be.
fn only_a_structure(snapshot: Arc<Molecule>) -> Option<Arc<Molecule>> {
    if snapshot.atoms.is_empty() || snapshot.atoms.len() > MAX_READ_ATOMS || snapshot.bonds.len() > MAX_READ_BONDS {
        return None;
    }
    let plain = snapshot.compounds.is_empty()
        && snapshot.on_arrows.is_empty()
        && snapshot.layouts.is_empty()
        && snapshot.look.is_none()
        && snapshot.objects.iter().all(|o| o.as_bracket().is_some())
        && snapshot.atoms.iter().all(|a| a.compound.is_none());
    if plain {
        return Some(snapshot);
    }
    let mut m = Arc::unwrap_or_clone(snapshot);
    m.compounds.clear();
    let all: Vec<u32> = m.atoms.iter().map(|a| a.id).collect();
    let mut m = m.structure_alone(&all);
    m.atoms.iter_mut().for_each(|a| a.compound = None);
    Some(Arc::new(m))
}

/// Read the compounds of a saved drawing one by one: one that does not read is left out, and the drawing
/// opens.
pub(super) fn read_compounds<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<Compound>, D::Error> {
    let compound = |v: &Value| {
        let text = |key: &str| v.get(key).and_then(Value::as_str).map(str::to_owned);
        let id = |v: &Value| v.as_u64().and_then(|id| u32::try_from(id).ok());
        Some(Compound {
            id: v.get("id").and_then(id)?,
            key: text("key").unwrap_or_default(),
            name: text("name")?,
            caption: v.get("caption").and_then(id),
            source: v.get("source").and_then(Value::as_array).into_iter().flatten().filter_map(id).collect(),
            texts: v.get("texts").and_then(Value::as_array).into_iter().flatten().filter_map(id).collect(),
            snapshot: v.get("snapshot").and_then(|s| Molecule::deserialize(s).ok()).map(Arc::new),
        })
    };
    let all = Value::deserialize(from)?;
    Ok(all.as_array().into_iter().flatten().filter_map(compound).collect())
}

#[cfg(test)]
pub(crate) mod tests;
