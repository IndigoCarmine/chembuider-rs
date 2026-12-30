//! A drawing with its labels expanded, for what is counted of it: what Expand puts in the place of each
//! label ([`expansion`](super::expansion)) with the bonds the label has, and so on for the labels that
//! brings in. Only what is bonded to what matters, so nothing is laid out, and the drawing itself is not
//! touched.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use super::Unexpanded;
use crate::molecule::elements::{GROUP_LABELS, element_of_label};
use crate::molecule::fragment::Fragment;
use crate::molecule::{BondStereo, Molecule};
use crate::reaction::{atomic_weight, is_metal, is_parsable};

/// The most atoms put in for the labels of a drawing: a fragment may hold others that hold others, each
/// more than once.
const MOST_PUT_IN: usize = 100_000;

/// What a label is where its bonds come to so many.
pub(crate) type Expansion = Arc<Result<Fragment, Unexpanded>>;

/// A drawing with its labels expanded.
pub(crate) struct Expanded<'a> {
    pub molecule: Cow<'a, Molecule>,
    /// The label of the drawing an atom was put in for. (The attachment atom keeps the label's id.)
    owner: HashMap<u32, u32>,
    /// The labels left that cannot be expanded to the end: they hold themselves, or too much.
    pub endless: HashSet<u32>,
}

impl Expanded<'_> {
    /// The atom of the drawing that `atom` is, or is put in for.
    pub fn in_drawing(&self, atom: u32) -> u32 {
        self.owner.get(&atom).copied().unwrap_or(atom)
    }
}

/// Whether an atom so labelled is no atom of its own: not an element, nor deuterium.
pub(crate) fn is_label(element: &str) -> bool {
    // (Asked of every atom: the usual ones are done with at once.)
    let weighed = atomic_weight(element).is_some();
    if weighed { GROUP_LABELS.contains(&element) } else { element_of_label(element).is_none() }
}

/// Whether what is labelled so is bonded by a metal: one, or a label that begins with one (`PdL2`).
pub(crate) fn begins_with_metal(label: &str) -> bool {
    if label.len() == 1 {
        return is_metal(label);
    }
    if !is_parsable(label) {
        return false;
    }
    let plain = super::condensed::plain(label);
    let mut chars = plain.chars().skip_while(|c| "([{".contains(*c));
    let Some(first) = chars.next() else { return false };
    let second = chars.next().filter(char::is_ascii_lowercase);
    let symbol: String = std::iter::once(first).chain(second).collect();
    // `Pr` is propyl.
    symbol != "Pr" && is_metal(&symbol)
}

/// What the bonds of an atom come to, and those of them to metals.
#[derive(Clone, Copy, Default, Debug)]
pub(crate) struct Bonds {
    pub valence: i16,
    pub to_metal: i16,
}

/// `mol` with every label expanded that can be; `expansion` is [`super::expansion`], or what it said before.
///
/// A label with no bonds stays (what it means alone is what it says), and one that bridges a metal and
/// something else: the metal takes nothing of its hydrogens. So does one that `is_whole` with its charge and
/// what its bonds come to.
pub(crate) fn expanded<'a>(
    mol: &'a Molecule,
    expansion: impl Fn(&str, i16) -> Expansion,
    is_whole: impl Fn(&str, i8, i16) -> bool,
) -> Expanded<'a> {
    let mut out = Expanded { molecule: Cow::Borrowed(mol), owner: HashMap::new(), endless: HashSet::new() };
    let labels = mol.atoms.iter().filter(|a| a.compound.is_none() && is_label(&a.element));
    let labels: HashSet<u32> = labels.map(|a| a.id).collect();
    if labels.is_empty() {
        return out;
    }
    let mut bonds = bonds_of(mol, &labels);

    /// The labels an atom came out of, the innermost first.
    struct Within {
        label: String,
        outer: Option<Rc<Within>>,
    }
    let mut at: HashMap<u32, usize> = HashMap::new();
    for (i, a) in mol.atoms.iter().enumerate() {
        at.entry(a.id).or_insert(i);
    }
    let mut todo: Vec<(u32, Option<Rc<Within>>)> =
        mol.atoms.iter().rev().filter(|a| labels.contains(&a.id)).map(|a| (a.id, None)).collect();
    let mut with_h: Vec<u32> = Vec::new();
    let mut put_in = 0;
    while let Some((id, within)) = todo.pop() {
        let own = bonds.get(&id).copied().unwrap_or_default();
        if own.valence == 0 || (own.to_metal > 0 && own.valence > 1) {
            continue;
        }
        let atom = &out.molecule.atoms[at[&id]];
        if is_whole(&atom.element, atom.charge, own.valence) {
            continue;
        }
        let label = atom.element.clone();
        let expansion = expansion(&label, own.valence);
        let Ok(frag) = &*expansion else { continue };
        let mut outer = within.as_ref();
        while let Some(w) = outer.filter(|w| w.label != label) {
            outer = w.outer.as_ref();
        }
        put_in += frag.atoms.len();
        if outer.is_some() || put_in > MOST_PUT_IN {
            out.endless.insert(id);
            continue;
        }
        let owner = out.in_drawing(id);
        let mol = out.molecule.to_mut();
        let root = &frag.atoms[frag.attach_idx];
        let atom = &mut mol.atoms[at[&id]];
        (atom.element, atom.charge) = (root.element.clone(), root.charge);
        let ids: Vec<u32> = (frag.atoms.iter().enumerate())
            .map(|(i, a)| {
                if i == frag.attach_idx {
                    return id;
                }
                let new = mol.add_fragment_atom(a.element.clone(), [0.0; 2], a.charge);
                at.insert(new, mol.atoms.len() - 1);
                new
            })
            .collect();
        for b in &frag.bonds {
            let [begin, end] = [ids[b.begin], ids[b.end]];
            mol.push_bond(begin, end, b.order.clone(), BondStereo::None);
            for (one, other) in [(begin, b.end), (end, b.begin)] {
                let of = bonds.entry(one).or_default();
                of.valence += b.order.valence();
                if begins_with_metal(&frag.atoms[other].element) {
                    of.to_metal += b.order.valence();
                }
                if one == id && frag.atoms[other].element == "H" {
                    with_h.push(id);
                }
            }
        }
        let within = Rc::new(Within { label, outer: within });
        for (&new, a) in ids.iter().zip(&frag.atoms) {
            if new != id {
                out.owner.insert(new, owner);
            }
            if is_label(&a.element) {
                todo.push((new, Some(within.clone())));
            }
        }
    }
    // As the command does: a hydrogen of the group for each bond too many.
    for id in with_h {
        out.molecule.to_mut().consume_excess_group_h(id);
    }
    out
}

/// The bonds of the atoms `of` of `mol`.
pub(crate) fn bonds_of(mol: &Molecule, of: &HashSet<u32>) -> HashMap<u32, Bonds> {
    let mut bonds: HashMap<u32, Bonds> = HashMap::new();
    let mut metals: Option<HashSet<u32>> = None;
    for b in &mol.bonds {
        for (one, other) in [(b.begin, b.end), (b.end, b.begin)] {
            if !of.contains(&one) {
                continue;
            }
            let metals = metals.get_or_insert_with(|| {
                mol.atoms.iter().filter(|a| begins_with_metal(&a.element)).map(|a| a.id).collect()
            });
            let own = bonds.entry(one).or_default();
            own.valence += b.valence();
            if metals.contains(&other) {
                own.to_metal += b.valence();
            }
        }
    }
    bonds
}
