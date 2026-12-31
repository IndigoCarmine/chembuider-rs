//! SMILES generation from a drawn [`Molecule`].
//!
//! [`to_smiles`] is **canonical**: it depends only on the chemical graph, never on atom ids or
//! order, so a test can pin the string exactly. The canonical form is *the lexicographically
//! smallest string over every depth-first traversal* (every root, every branch order), which is
//! relabelling-invariant by construction. It does not order atoms by
//! [`canonical_key`](super::canonical::canonical_key)'s colours: those use `DefaultHasher`,
//! which is not stable across Rust releases. `TRAVERSAL_BUDGET` caps the search.
//!
//! - **Kekulé, always** (`C1=CC=CC=C1`): the editor has no aromaticity flag, and guessing one
//!   wrong gives a string other software rejects.
//! - **Hydrogens on a heavy atom are folded** into its count, drawn or implied alike; H₂, a
//!   bridging H, a bare H or H⁺ stay atoms (`[H]`).
//! - **D and T are isotopes** (`[2H]`, `[3H]`) and are never folded.
//! - **Stereochemistry is dropped.** See [`to_smiles`].

use super::{BondOrder, Molecule};
use std::collections::{HashMap, HashSet};

/// How many complete traversals [`to_smiles`] enumerates per connected component before
/// settling for the best string found. Every rendering fixture stays under 20 000
/// (`no_fixture_comes_near_the_traversal_budget`).
const TRAVERSAL_BUDGET: usize = 200_000;

/// The canonical SMILES string for `mol`.
///
/// Empty for an empty molecule. Disconnected components are written smallest-string-first,
/// separated by `.`.
///
/// **Stereochemistry is not encoded.**  Wedges and E/Z geometry would have to be read from the
/// 2D coordinates, which [`cleanup`](super::cleanup) moves freely (it could flip a cis double
/// bond); stereo a clean-up can silently invert is worse than none. Enantiomers and E/Z
/// isomers give the same string.
///
/// The label of a compound is written as its structure.
pub fn to_smiles(mol: &Molecule) -> String {
    let mut mol = mol.resolve_compounds().molecule;
    // A label that stands for nothing is not what its name spells.
    if mol.atoms.iter().any(|a| a.compound.is_some()) {
        mol.to_mut().atoms.iter_mut().filter(|a| a.compound.is_some()).for_each(|a| a.element = "?".into());
    }
    generate(&mol).smiles
}

/// [`to_smiles`] plus the search statistics the tests assert on.
struct Generated {
    smiles: String,
    /// Largest number of complete traversals any single component needed.
    #[cfg_attr(not(test), allow(dead_code))]
    traversals: usize,
    /// Whether any component ran out of [`TRAVERSAL_BUDGET`].
    #[cfg_attr(not(test), allow(dead_code))]
    exhausted: bool,
}

fn generate(mol: &Molecule) -> Generated {
    let sk = Skeleton::build(mol);
    let mut search = Search::new(&sk);
    let mut parts: Vec<String> = Vec::new();
    let mut traversals = 0usize;
    let mut exhausted = false;

    for comp in sk.components() {
        search.traversals = 0;
        parts.push(search.component_smiles(&comp));
        traversals = traversals.max(search.traversals);
        exhausted |= search.exhausted;
    }

    // Sorting makes component order in `mol.atoms` unobservable.
    parts.sort();
    Generated { smiles: parts.join("."), traversals, exhausted }
}

// --- Element knowledge ---

/// Every real element symbol, so that a hand-typed atom label can be told apart from an
/// element. A label the periodic table does not contain ("Ph", "Xx", a group abbreviation)
/// has no SMILES spelling and is written as the wildcard `[*]`.
const ELEMENT_SYMBOLS: [&str; 118] = [
    "H", "He", "Li", "Be", "B", "C", "N", "O", "F", "Ne", "Na", "Mg", "Al", "Si", "P", "S", "Cl", "Ar", "K", "Ca",
    "Sc", "Ti", "V", "Cr", "Mn", "Fe", "Co", "Ni", "Cu", "Zn", "Ga", "Ge", "As", "Se", "Br", "Kr", "Rb", "Sr", "Y",
    "Zr", "Nb", "Mo", "Tc", "Ru", "Rh", "Pd", "Ag", "Cd", "In", "Sn", "Sb", "Te", "I", "Xe", "Cs", "Ba", "La", "Ce",
    "Pr", "Nd", "Pm", "Sm", "Eu", "Gd", "Tb", "Dy", "Ho", "Er", "Tm", "Yb", "Lu", "Hf", "Ta", "W", "Re", "Os", "Ir",
    "Pt", "Au", "Hg", "Tl", "Pb", "Bi", "Po", "At", "Rn", "Fr", "Ra", "Ac", "Th", "Pa", "U", "Np", "Pu", "Am", "Cm",
    "Bk", "Cf", "Es", "Fm", "Md", "No", "Lr", "Rf", "Db", "Sg", "Bh", "Hs", "Mt", "Ds", "Rg", "Cn", "Nh", "Fl", "Mc",
    "Lv", "Ts", "Og",
];

/// The SMILES "organic subset": the only elements that may be written without brackets, and
/// then only when their hydrogen count is exactly what a reader would infer.
const ORGANIC_SUBSET: [&str; 10] = ["B", "C", "N", "O", "P", "S", "F", "Cl", "Br", "I"];

/// A hydrogen in any of its isotopic spellings.
fn is_hydrogenic(element: &str) -> bool {
    matches!(element, "H" | "D" | "T")
}

/// Split a drawn element label into the (symbol, isotope) pair SMILES needs.
///
/// Deuterium and tritium arrive as the element labels `D` and `T`; they become `H` with an
/// isotope. A label that is no element becomes the wildcard `*`.
fn split_isotope(element: &str) -> (&str, Option<u16>) {
    match element {
        "D" => ("H", Some(2)),
        "T" => ("H", Some(3)),
        other if ELEMENT_SYMBOLS.contains(&other) => (other, None),
        _ => ("*", None),
    }
}

/// Hydrogens a SMILES *reader* will add to a bare organic-subset atom carrying `bond_sum`
/// worth of bonds: the shortfall against the next standard valence at or above it.
///
/// These are the OpenSMILES default valences, not [`normal_valence`](super::normal_valence)
/// (an `S` with four bonds is a sulfoxide to a reader); where they differ, [`atom_token`]
/// brackets the atom with an explicit hydrogen count.
fn smiles_implicit_h(symbol: &str, bond_sum: i16) -> u32 {
    let valences: &[i16] = match symbol {
        "B" => &[3],
        "C" => &[4],
        "N" => &[3, 5],
        "O" => &[2],
        "P" => &[3, 5],
        "S" => &[2, 4, 6],
        "F" | "Cl" | "Br" | "I" => &[1],
        _ => return 0,
    };
    valences.iter().find(|&&v| v >= bond_sum).map(|&v| (v - bond_sum) as u32).unwrap_or(0)
}

/// One atom's SMILES spelling, brackets and all.
///
/// The bare form is used only when a reader would reconstruct the atom exactly: no isotope, no
/// charge, an organic-subset element, and the hydrogen count a reader infers from `bond_sum`.
fn atom_token(symbol: &str, isotope: Option<u16>, charge: i8, h: u32, bond_sum: i16) -> String {
    if isotope.is_none() && charge == 0 && ORGANIC_SUBSET.contains(&symbol) && smiles_implicit_h(symbol, bond_sum) == h
    {
        return symbol.to_string();
    }

    let mut s = String::from("[");
    if let Some(iso) = isotope {
        s.push_str(&iso.to_string());
    }
    s.push_str(symbol);
    match h {
        0 => {}
        1 => s.push('H'),
        n => {
            s.push('H');
            s.push_str(&n.to_string());
        }
    }
    match charge {
        0 => {}
        1 => s.push('+'),
        -1 => s.push('-'),
        c if c > 0 => {
            s.push('+');
            s.push_str(&c.to_string());
        }
        c => {
            s.push('-');
            s.push_str(&(-(c as i16)).to_string());
        }
    }
    s.push(']');
    s
}

fn bond_symbol(order: u8) -> &'static str {
    match order {
        2 => "=",
        3 => "#",
        4 => "$",
        _ => "",
    }
}

fn order_code(o: &BondOrder) -> u8 {
    match o {
        BondOrder::Single => 1,
        BondOrder::Double => 2,
        BondOrder::Triple => 3,
        BondOrder::Quadruple => 4,
    }
}

// --- The written graph ---

/// Which hydrogens [`to_smiles`] folds into a neighbour's hydrogen count instead of writing
/// as atoms of their own.
///
/// A hydrogen qualifies when it is uncharged with exactly one single bond to a non-hydrogen.
/// Hand-placed hydrogens count as well as [`group_h`](super::Atom::group_h) ones: a drawn and an
/// implied O–H are the same molecule.
fn folded_hydrogens(mol: &Molecule) -> HashSet<u32> {
    mol.atoms
        .iter()
        .filter(|a| {
            if a.element != "H" || a.charge != 0 {
                return false;
            }
            let bonds = mol.bonds_for_atom(a.id);
            let [b] = bonds[..] else { return false };
            if b.order != BondOrder::Single {
                return false;
            }
            let other = if b.begin == a.id { b.end } else { b.begin };
            mol.atom_by_id(other).is_some_and(|o| !is_hydrogenic(&o.element))
        })
        .map(|a| a.id)
        .collect()
}

/// The molecule as SMILES sees it: folded hydrogens gone, every remaining atom reduced to the
/// token that will be written for it.
struct Skeleton {
    token: Vec<String>,
    /// Hydrogen count folded onto each atom (explicit neighbours plus implicit valence fill).
    #[cfg_attr(not(test), allow(dead_code))]
    h: Vec<u32>,
    /// [`Molecule`] atom id of each entry, so tests can talk about the original atoms.
    #[cfg_attr(not(test), allow(dead_code))]
    ids: Vec<u32>,
    /// `(atom, atom, order code)`.
    bonds: Vec<(usize, usize, u8)>,
    /// Per atom, the indices into `bonds` it takes part in.
    adj: Vec<Vec<usize>>,
}

impl Skeleton {
    fn build(mol: &Molecule) -> Self {
        let folded = folded_hydrogens(mol);
        let kept: Vec<&super::Atom> = mol.atoms.iter().filter(|a| !folded.contains(&a.id)).collect();
        let index_of: HashMap<u32, usize> = kept.iter().enumerate().map(|(i, a)| (a.id, i)).collect();

        let mut bonds = Vec::new();
        let mut adj = vec![Vec::new(); kept.len()];
        for b in &mol.bonds {
            // A dative bond is not written: SMILES has no such bond, and a plain one would add
            // a bond to the donor. Metal and ligands become separate components.
            if b.stereo == super::BondStereo::Dative {
                continue;
            }
            // A bond onto a folded hydrogen is now part of an atom's hydrogen count, and one
            // referencing a missing atom is malformed; both are simply not written.
            let (Some(&i), Some(&j)) = (index_of.get(&b.begin), index_of.get(&b.end)) else {
                continue;
            };
            if i == j {
                continue;
            }
            let k = bonds.len();
            bonds.push((i, j, order_code(&b.order)));
            adj[i].push(k);
            adj[j].push(k);
        }

        let mut token = Vec::with_capacity(kept.len());
        let mut h = Vec::with_capacity(kept.len());
        for a in &kept {
            // Valence is spent on every bond the atom has, folded hydrogens included, or a drawn
            // O–H would get a second, implicit hydrogen.
            let bond_sum_all = mol.bond_order_sum(a.id);
            let folded_count = mol.neighbor_atom_ids(a.id).into_iter().filter(|n| folded.contains(n)).count() as u32;
            let bond_sum_written = bond_sum_all - folded_count as i16;

            let implicit = if is_hydrogenic(&a.element) {
                0
            } else {
                // The label's own rule for what a charge does to the valence, so the two agree.
                super::charged_valence(&a.element, a.charge).map(|v| (v - bond_sum_all).max(0) as u32).unwrap_or(0)
            };
            let total_h = folded_count + implicit;

            let (symbol, isotope) = split_isotope(&a.element);
            token.push(atom_token(symbol, isotope, a.charge, total_h, bond_sum_written));
            h.push(total_h);
        }

        Skeleton { token, h, ids: kept.iter().map(|a| a.id).collect(), bonds, adj }
    }

    fn len(&self) -> usize {
        self.token.len()
    }

    fn other(&self, bond: usize, from: usize) -> usize {
        let (i, j, _) = self.bonds[bond];
        if i == from { j } else { i }
    }

    fn order(&self, bond: usize) -> u8 {
        self.bonds[bond].2
    }

    fn components(&self) -> Vec<Vec<usize>> {
        let mut seen = vec![false; self.len()];
        let mut out = Vec::new();
        for start in 0..self.len() {
            if seen[start] {
                continue;
            }
            let mut stack = vec![start];
            let mut comp = Vec::new();
            seen[start] = true;
            while let Some(i) = stack.pop() {
                comp.push(i);
                for &b in &self.adj[i] {
                    let j = self.other(b, i);
                    if !seen[j] {
                        seen[j] = true;
                        stack.push(j);
                    }
                }
            }
            comp.sort_unstable();
            out.push(comp);
        }
        out
    }
}

// --- The search for the smallest string ---

/// How two candidate strings are compared, and therefore what "smallest" means.
///
/// Byte order with `(` sorted above everything else, i.e. "branch as late as possible": plain
/// byte order would give ethanol as `C(C)O` rather than `CCO`.
fn collate(s: &str) -> Vec<u8> {
    s.bytes().map(|b| if b == b'(' { 0xff } else { b }).collect()
}

/// Backtracking enumeration of every depth-first traversal of one component.
///
/// Both the depth-first stack and the backtracking are explicit (see [`Search::search`]). A
/// traversal is complete when the depth-first stack empties; its string is kept if smallest.
struct Search<'a> {
    sk: &'a Skeleton,
    visited: Vec<bool>,
    /// Per bond: already classified as a tree bond or a ring closure.
    used: Vec<bool>,
    stack: Vec<usize>,
    /// Per atom, the bonds descended through, in the order they will be written.
    children: Vec<Vec<usize>>,
    /// Per atom, the ring-closure bonds touching it, in discovery order.
    rings: Vec<Vec<usize>>,
    root: usize,
    /// Best string so far, with its [`collate`] key.
    best: Option<(Vec<u8>, String)>,
    traversals: usize,
    exhausted: bool,
}

/// One step of [`Search::search`] whose continuations are still being enumerated.
struct Step {
    /// The atom on top of the depth-first stack when the step began.
    i: usize,
    /// The ring closures the step classified, undone when it ends.
    closed: Vec<(usize, usize)>,
    /// `(bond, atom)` for every unvisited neighbour `i` can descend to, in the order they are
    /// tried. Empty when `i` is finished.
    candidates: Vec<(usize, usize)>,
    /// How many of `candidates` have been descended into; for a finished atom, whether it has
    /// been taken off the depth-first stack yet (0 or 1).
    taken: usize,
}

impl<'a> Search<'a> {
    fn new(sk: &'a Skeleton) -> Self {
        Search {
            sk,
            visited: vec![false; sk.len()],
            used: vec![false; sk.bonds.len()],
            stack: Vec::new(),
            children: vec![Vec::new(); sk.len()],
            rings: vec![Vec::new(); sk.len()],
            root: 0,
            best: None,
            traversals: 0,
            exhausted: false,
        }
    }

    fn component_smiles(&mut self, comp: &[usize]) -> String {
        self.best = None;

        // Smallest root tokens first, so `cannot_beat_best` prunes most other roots at once.
        let mut roots = comp.to_vec();
        roots.sort_by(|&a, &b| self.sk.token[a].cmp(&self.sk.token[b]).then(a.cmp(&b)));

        for r in roots {
            if self.cannot_beat_best(r) {
                continue;
            }
            self.root = r;
            self.visited[r] = true;
            self.stack.push(r);
            self.search();
            self.stack.pop();
            self.visited[r] = false;
        }
        self.best.take().map(|(_, s)| s).unwrap_or_default()
    }

    /// Whether every string rooted at `r` is bound to lose to the best one found so far.
    ///
    /// The string starts with `token[r]`, which contains no `(` and so is its own [`collate`]
    /// key.
    fn cannot_beat_best(&self, r: usize) -> bool {
        let Some((best, _)) = &self.best else { return false };
        let token = self.sk.token[r].as_bytes();
        let k = token.len().min(best.len());
        token[..k] > best[..k]
    }

    /// Enumerate every traversal that continues from the current depth-first stack.
    ///
    /// Each [`Step`] is one level of what would naturally be a recursion, kept on the heap: as
    /// call frames (about two per atom) they would overflow the stack on a few thousand atoms.
    fn search(&mut self) {
        let mut steps: Vec<Step> = Vec::new();
        // Whether the next step, nested inside the innermost one in `steps`, is due to begin.
        let mut descend = true;
        loop {
            if descend {
                descend = false;
                if let Some(step) = self.begin_step() {
                    steps.push(step);
                }
            }
            let Some(step) = steps.last_mut() else { return };
            let i = step.i;

            if step.candidates.is_empty() {
                if step.taken == 0 {
                    // `i` is finished: every one of its bonds is classified, so no later ring
                    // closure can appear on it and it is safe to leave the stack for good.
                    step.taken = 1;
                    self.stack.pop();
                    descend = true;
                    continue;
                }
                self.stack.push(i);
            } else {
                if step.taken > 0 {
                    let (b, j) = step.candidates[step.taken - 1];
                    self.stack.pop();
                    self.children[i].pop();
                    self.visited[j] = false;
                    self.used[b] = false;
                }
                if let Some(&(b, j)) = step.candidates.get(step.taken) {
                    step.taken += 1;
                    self.used[b] = true;
                    self.visited[j] = true;
                    self.children[i].push(b);
                    self.stack.push(j);
                    descend = true;
                    continue;
                }
            }

            for &(b, j) in step.closed.iter().rev() {
                self.rings[j].pop();
                self.rings[i].pop();
                self.used[b] = false;
            }
            steps.pop();
        }
    }

    /// Begin one step: stop if the budget is spent, record the traversal if the stack has
    /// emptied, and otherwise classify the ring closures on the atom on top of the stack and
    /// list the children it could descend to. `None` means the step is already over.
    fn begin_step(&mut self) -> Option<Step> {
        if self.traversals >= TRAVERSAL_BUDGET {
            self.exhausted = true;
            return None;
        }
        let Some(&i) = self.stack.last() else {
            self.traversals += 1;
            let s = self.render();
            let key = collate(&s);
            if self.best.as_ref().is_none_or(|(b, _)| key < *b) {
                self.best = Some((key, s));
            }
            return None;
        };

        let sk = self.sk;

        // Every unused bond from `i` to a visited atom closes a ring. Classified here, before
        // the child choices, so an atom's ring digits are known when it is written.
        let mut closed: Vec<(usize, usize)> = Vec::new();
        for &b in &sk.adj[i] {
            if self.used[b] {
                continue;
            }
            let j = sk.other(b, i);
            if self.visited[j] {
                self.used[b] = true;
                closed.push((b, j));
            }
        }
        for &(b, j) in &closed {
            self.rings[i].push(b);
            self.rings[j].push(b);
        }

        let candidates: Vec<(usize, usize)> = sk.adj[i]
            .iter()
            .filter_map(|&b| {
                let j = sk.other(b, i);
                (!self.used[b] && !self.visited[j]).then_some((b, j))
            })
            .collect();

        Some(Step { i, closed, candidates, taken: 0 })
    }

    fn render(&self) -> String {
        // Where each atom falls in the written order. Ring digits are sorted by it, so their
        // order on a fusion carbon depends on the traversal, not on `Molecule::bonds`.
        let pos = self.number();

        // The tree is walked through an explicit stack (it can be as deep as the component is
        // large), each atom's work pushed in reverse so it pops in writing order; the last
        // child is written unbranched.
        let mut out = String::new();
        let mut open: HashMap<usize, u8> = HashMap::new();
        let mut free = [true; 100];
        let mut todo = vec![Write::Atom(self.root)];
        while let Some(w) = todo.pop() {
            match w {
                Write::Text(t) => out.push_str(t),
                Write::Atom(i) => {
                    self.write_atom(i, &pos, &mut out, &mut open, &mut free);
                    let kids = &self.children[i];
                    for (k, &b) in kids.iter().enumerate().rev() {
                        let last = k + 1 == kids.len();
                        if !last {
                            todo.push(Write::Text(")"));
                        }
                        todo.push(Write::Atom(self.sk.other(b, i)));
                        todo.push(Write::Text(bond_symbol(self.sk.order(b))));
                        if !last {
                            todo.push(Write::Text("("));
                        }
                    }
                }
            }
        }
        out
    }

    /// Each atom's position in depth-first preorder, children in the order they are written.
    fn number(&self) -> Vec<usize> {
        let mut pos = vec![usize::MAX; self.sk.len()];
        let mut next = 0usize;
        let mut todo = vec![self.root];
        while let Some(i) = todo.pop() {
            pos[i] = next;
            next += 1;
            todo.extend(self.children[i].iter().rev().map(|&b| self.sk.other(b, i)));
        }
        pos
    }

    /// An atom's token followed by its ring-closure digits.
    fn write_atom(
        &self,
        i: usize,
        pos: &[usize],
        out: &mut String,
        open: &mut HashMap<usize, u8>,
        free: &mut [bool; 100],
    ) {
        out.push_str(&self.sk.token[i]);

        let mut rings = self.rings[i].clone();
        rings.sort_by_key(|&b| pos[self.sk.other(b, i)]);
        for &b in &rings {
            match open.remove(&b) {
                // Second time this ring bond is seen: repeat its number and hand it back. The
                // bond symbol was written at the opening end, so it is not repeated here.
                Some(n) => {
                    free[n as usize] = true;
                    push_ring_number(out, n);
                }
                None => {
                    let n = (1u8..100).find(|&k| free[k as usize]).unwrap_or(1);
                    free[n as usize] = false;
                    open.insert(b, n);
                    out.push_str(bond_symbol(self.sk.order(b)));
                    push_ring_number(out, n);
                }
            }
        }
    }
}

/// One pending piece of [`Search::render`]'s output.
enum Write {
    /// An atom, its ring digits and then everything below it in the tree.
    Atom(usize),
    /// A bond symbol or a branch parenthesis.
    Text(&'static str),
}

/// Ring-closure numbers past 9 need the `%nn` escape, single digits must not use it.
fn push_ring_number(out: &mut String, n: u8) {
    if n < 10 {
        out.push((b'0' + n) as char);
    } else {
        out.push('%');
        out.push_str(&n.to_string());
    }
}

/// Reading a SMILES string back into a [`Molecule`].
pub mod read;

pub use read::{Chirality, DirectedBond, Direction, Parsed, SmilesError, parse, parse_laid_out};

// --- Tests ---

/// A second, deliberately independent reader, kept so the tests check [`to_smiles`] against the
/// specification rather than against [`read`], which shares this module's valence rules.
#[cfg(test)]
pub(crate) mod parser;

#[cfg(test)]
mod tests {
    use super::parser::parse;
    use super::*;
    use crate::molecule::canonical::is_isomorphic;
    use crate::molecule::{BondOrder, BondStereo};
    use crate::testkit::all_fixtures;
    use std::collections::BTreeMap;

    // ── helpers ────────────────────────────────────────────────────────────────

    fn mol(atoms: &[(&str, i8)], bonds: &[(usize, usize, BondOrder)]) -> Molecule {
        let mut m = Molecule::default();
        let ids: Vec<u32> =
            atoms.iter().enumerate().map(|(k, (e, q))| m.add_atom((*e).to_string(), [k as f32, 0.0], *q)).collect();
        for (i, j, o) in bonds {
            m.add_bond(ids[*i], ids[*j], o.clone());
        }
        m
    }

    /// `mol` with the hydrogens [`to_smiles`] folds actually removed, which is the molecule a
    /// SMILES string can possibly describe.
    fn without_folded_hydrogens(m: &Molecule) -> Molecule {
        let mut out = m.clone();
        for h in folded_hydrogens(m) {
            out.remove_atom(h);
        }
        out
    }

    /// Molecular formula as the *model* counts it: every atom that exists, plus the hydrogens
    /// only valence implies. Folded hydrogens are already atoms, so they are not added twice.
    fn model_formula(m: &Molecule) -> BTreeMap<String, u32> {
        let sk = Skeleton::build(m);
        let folded = folded_hydrogens(m);
        let mut f: BTreeMap<String, u32> = BTreeMap::new();
        for a in &m.atoms {
            *f.entry(a.element.clone()).or_default() += 1;
        }
        for (k, &id) in sk.ids.iter().enumerate() {
            let folded_here = m.neighbor_atom_ids(id).into_iter().filter(|n| folded.contains(n)).count() as u32;
            *f.entry("H".to_string()).or_default() += sk.h[k] - folded_here;
        }
        f.retain(|_, v| *v > 0);
        f
    }

    /// Rebuild `m` with its atoms added in the order given by `perm`, and every bond stored
    /// end-swapped, so no atom id, index or endpoint order survives.
    fn rebuild(m: &Molecule, perm: &[usize]) -> Molecule {
        let mut out = Molecule::default();
        let mut id_map = HashMap::new();
        for &k in perm {
            let a = &m.atoms[k];
            let new = out.add_atom(a.element.clone(), [a.pos[1], a.pos[0]], a.charge);
            if a.element == "H" {
                out.atom_by_id_mut(new).expect("just added").group_h = a.group_h;
            }
            id_map.insert(a.id, new);
        }
        for b in m.bonds.iter().rev() {
            let nb = out.add_bond(id_map[&b.end], id_map[&b.begin], b.order.clone());
            if let Some(bond) = out.bond_by_id_mut(nb) {
                bond.stereo = b.stereo.clone();
            }
        }
        out
    }

    /// A deterministic shuffle — a plain LCG, so a failure is reproducible from its seed.
    fn shuffled_indices(n: usize, seed: u64) -> Vec<usize> {
        let mut v: Vec<usize> = (0..n).collect();
        let mut state = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        for i in (1..n).rev() {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let j = (state >> 33) as usize % (i + 1);
            v.swap(i, j);
        }
        v
    }

    // ── the round trip ─────────────────────────────────────────────────────────

    /// Every fixture written as SMILES and read back by an independent parser has the same
    /// skeleton, the same formula (implicit hydrogens are not atoms, so isomorphism alone would
    /// miss them) and writes back to the same string.
    #[test]
    fn every_fixture_survives_a_round_trip_through_a_parser() {
        let fixtures = all_fixtures();
        assert_eq!(fixtures.len(), 125, "expected 125 fixtures on disk");

        for (name, m) in &fixtures {
            let s = to_smiles(m);
            let (parsed, _) = parse(&s);

            assert!(
                is_isomorphic(&parsed, &without_folded_hydrogens(m)),
                "{name}: {s} did not read back as the same structure",
            );
            assert_eq!(
                parser::formula(&s),
                model_formula(m),
                "{name}: {s} does not carry the same hydrogens the editor counts",
            );
            assert_eq!(to_smiles(&parsed), s, "{name}: {s} is not a fixed point");
        }
    }

    /// The whole point of a canonical form: the string is a property of the molecule, not of
    /// the ids it happens to carry or the order it was built in.
    #[test]
    fn smiles_does_not_depend_on_how_the_molecule_was_built() {
        for (name, m) in all_fixtures() {
            let want = to_smiles(&m);
            let n = m.atoms.len();

            let reversed: Vec<usize> = (0..n).rev().collect();
            assert_eq!(to_smiles(&rebuild(&m, &reversed)), want, "{name}: reversed order");

            for seed in [1u64, 7, 2024, 99991] {
                let perm = shuffled_indices(n, seed);
                assert_eq!(to_smiles(&rebuild(&m, &perm)), want, "{name}: shuffled with seed {seed}",);
            }
        }
    }

    /// The search must stay a long way inside its budget, or the "smallest string over every
    /// traversal" definition quietly degrades into "smallest of the first 200 000".
    #[test]
    fn no_fixture_comes_near_the_traversal_budget() {
        let mut worst = (0usize, String::new());
        for (name, m) in all_fixtures() {
            let g = generate(&m);
            assert!(!g.exhausted, "{name} exhausted the traversal budget");
            if g.traversals > worst.0 {
                worst = (g.traversals, name);
            }
        }
        assert!(
            worst.0 < TRAVERSAL_BUDGET / 10,
            "{} needed {} traversals, uncomfortably close to the {TRAVERSAL_BUDGET} budget",
            worst.1,
            worst.0,
        );
    }

    // ── hydrogens ──────────────────────────────────────────────────────────────

    /// For every bonded or charged atom of every fixture, the SMILES hydrogen count is the label's
    /// ([`displayed_h_count`](crate::molecule::depict::displayed_h_count)).
    #[test]
    fn implicit_hydrogen_matches_the_drawn_label() {
        use crate::molecule::depict::displayed_h_count;
        for (name, m) in all_fixtures() {
            let sk = Skeleton::build(&m);
            for (k, &id) in sk.ids.iter().enumerate() {
                let atom = m.atom_by_id(id).expect("id came from the molecule");
                if atom.charge == 0 && m.bonds_for_atom(id).is_empty() {
                    continue; // see `a_neutral_lone_atom_still_gets_its_hydrogens`
                }
                assert_eq!(
                    sk.h[k],
                    displayed_h_count(&m, id) as u32,
                    "{name}: atom {id} ({}) disagrees with its label",
                    atom.element,
                );
            }
        }
    }

    /// A hydrogen drawn as its own vertex and one only implied give the same string.
    #[test]
    fn drawn_hydrogens_fold_into_their_neighbours_count() {
        use crate::molecule::depict::{displayed_h_count, is_folded_h};

        // Ethanol, written CCO, with the hydroxyl hydrogen drawn by hand.
        let implied = mol(&[("C", 0), ("C", 0), ("O", 0)], &[(0, 1, BondOrder::Single), (1, 2, BondOrder::Single)]);
        let mut drawn = implied.clone();
        let h = drawn.add_atom("H".to_string(), [3.0, 0.0], 0);
        drawn.add_bond(drawn.atoms[2].id, h, BondOrder::Single);

        assert_eq!(to_smiles(&implied), "CCO");
        assert_eq!(to_smiles(&drawn), "CCO", "a drawn O–H is still an alcohol");

        // The label shows nothing on that oxygen — the hydrogen has a vertex of its own — yet
        // the SMILES has to carry it, and the difference is exactly the unfolded hydrogen.
        let o = drawn.atoms[2].id;
        assert_eq!(displayed_h_count(&drawn, o), 0);
        assert!(!is_folded_h(&drawn, h), "a hand-placed hydrogen is drawn, not folded");
        let sk = Skeleton::build(&drawn);
        let k = sk.ids.iter().position(|&i| i == o).expect("the oxygen is written");
        assert_eq!(sk.h[k], 1);
    }

    /// Hydrogens that are not somebody's substituent stay atoms, because a count cannot say
    /// where they are.
    #[test]
    fn hydrogens_that_are_not_substituents_stay_atoms() {
        let h2 = mol(&[("H", 0), ("H", 0)], &[(0, 1, BondOrder::Single)]);
        assert_eq!(to_smiles(&h2), "[H][H]");

        let lone = mol(&[("H", 0)], &[]);
        assert_eq!(to_smiles(&lone), "[H]", "a bare hydrogen never gains hydrogens of its own");

        let proton = mol(&[("H", 1)], &[]);
        assert_eq!(to_smiles(&proton), "[H+]");

        // A bridging hydrogen has two bonds, so no single neighbour can claim it.
        let bridge = mol(&[("B", 0), ("H", 0), ("B", 0)], &[(0, 1, BondOrder::Single), (1, 2, BondOrder::Single)]);
        assert_eq!(to_smiles(&bridge), "B[H]B");
    }

    /// A neutral lone atom gets its hydrogens in SMILES, although its label shows none
    /// ([`displayed_h_count`](crate::molecule::depict::displayed_h_count)): the one place the two
    /// counts differ, on purpose.
    #[test]
    fn a_neutral_lone_atom_still_gets_its_hydrogens() {
        use crate::molecule::depict::displayed_h_count;
        for el in ["C", "N", "O"] {
            let m = mol(&[(el, 0)], &[]);
            assert_eq!(displayed_h_count(&m, m.atoms[0].id), 0, "the label shows a bare {el}");
            assert_eq!(to_smiles(&m), el, "which SMILES reads as methane, ammonia, water");
        }
    }

    // ── spelling ───────────────────────────────────────────────────────────────

    #[test]
    fn charges_are_written_in_brackets() {
        assert_eq!(to_smiles(&mol(&[("O", -1), ("C", 0)], &[(0, 1, BondOrder::Single)])), "C[O-]");
        assert_eq!(to_smiles(&mol(&[("N", 1)], &[])), "[NH4+]");
        assert_eq!(to_smiles(&mol(&[("Fe", 2)], &[])), "[Fe+2]", "past ±1 the number is spelled");
        assert_eq!(to_smiles(&mol(&[("S", -2)], &[])), "[S-2]");
    }

    /// A charged atom carries the hydrogens of the ion it is, whichever way the charge moves
    /// its valence: up for an onium N or O, down for a carbocation or a carbanion, up for a
    /// borate. Alone and with one bond, matching the label on the bonded one.
    #[test]
    fn charged_atoms_carry_the_hydrogens_of_their_ion() {
        for (el, charge, lone, bonded) in [
            ("C", 1, "[CH3+]", "C[CH2+]"),
            ("C", -1, "[CH3-]", "C[CH2-]"),
            ("N", 1, "[NH4+]", "C[NH3+]"),
            ("O", 1, "[OH3+]", "C[OH2+]"),
            ("B", -1, "[BH4-]", "C[BH3-]"),
            ("Si", 1, "[SiH3+]", "C[SiH2+]"),
        ] {
            assert_eq!(to_smiles(&mol(&[(el, charge)], &[])), lone, "{el}{charge:+} alone");
            let m = mol(&[("C", 0), (el, charge)], &[(0, 1, BondOrder::Single)]);
            assert_eq!(to_smiles(&m), bonded, "{el}{charge:+} on a methyl");
            let id = m.atoms[1].id;
            let sk = Skeleton::build(&m);
            let k = sk.ids.iter().position(|&i| i == id).expect("the ion is written");
            assert_eq!(
                sk.h[k],
                crate::molecule::depict::displayed_h_count(&m, id) as u32,
                "{el}{charge:+}: SMILES and the label agree",
            );
        }
    }

    /// Deuterium is a label in this editor and an isotope in SMILES, and it must never be
    /// folded away — `[2H]` on a carbon is a labelling experiment, `C` is not.
    #[test]
    fn deuterium_is_written_as_an_isotope() {
        let cd = mol(&[("C", 0), ("D", 0)], &[(0, 1, BondOrder::Single)]);
        assert_eq!(to_smiles(&cd), "C[2H]", "deuterium stays an atom");

        let ch = mol(&[("C", 0), ("H", 0)], &[(0, 1, BondOrder::Single)]);
        assert_eq!(to_smiles(&ch), "C", "an ordinary hydrogen does not");

        assert_eq!(to_smiles(&mol(&[("C", 0), ("T", 0)], &[(0, 1, BondOrder::Single)])), "C[3H]",);

        // CD₃ is CD₃, not CH₃: the deuteriums neither fold nor turn into hydrogen count.
        let cd3 = mol(
            &[("C", 0), ("D", 0), ("D", 0), ("D", 0)],
            &[(0, 1, BondOrder::Single), (0, 2, BondOrder::Single), (0, 3, BondOrder::Single)],
        );
        assert_eq!(to_smiles(&cd3), "C([2H])([2H])[2H]");
    }

    /// Outside the organic subset there are no implicit hydrogens to infer, so the atom has to
    /// spell out both itself and its hydrogens.
    #[test]
    fn elements_outside_the_organic_subset_are_bracketed() {
        let sih3 = mol(&[("C", 0), ("Si", 0)], &[(0, 1, BondOrder::Single)]);
        assert_eq!(to_smiles(&sih3), "C[SiH3]");

        assert_eq!(to_smiles(&mol(&[("Li", 0)], &[])), "[Li]", "no valence, so no hydrogens");
        assert_eq!(
            to_smiles(&mol(&[("C", 0), ("Mg", 0), ("Br", 0)], &[(0, 1, BondOrder::Single), (1, 2, BondOrder::Single)])),
            "Br[Mg]C",
        );
    }

    /// A label the periodic table does not contain has no SMILES spelling. The wildcard is the
    /// honest answer; inventing `[Xx]` would produce a string no reader can accept.
    #[test]
    fn an_unknown_label_becomes_a_wildcard() {
        let m = mol(&[("C", 0), ("Xx", 0)], &[(0, 1, BondOrder::Single)]);
        assert_eq!(to_smiles(&m), "C[*]");
    }

    /// The organic subset is only usable when a reader would infer the same hydrogen count, and
    /// the two valence tables disagree often enough for this to matter: sulfur.
    #[test]
    fn brackets_appear_wherever_inference_would_get_it_wrong() {
        // Sulfoxide: our S has valence 2 and so no hydrogens at four bond-orders, and SMILES
        // agrees (its next valence up is 4). Bare `S` is safe.
        let dmso = mol(
            &[("C", 0), ("S", 0), ("O", 0), ("C", 0)],
            &[(0, 1, BondOrder::Single), (1, 2, BondOrder::Double), (1, 3, BondOrder::Single)],
        );
        assert_eq!(to_smiles(&dmso), "CS(=O)C");

        // A sulfanyl radical has three bond-orders, where SMILES would read a bare `S` as SH.
        let radical = mol(&[("C", 0), ("S", 0), ("O", 0)], &[(0, 1, BondOrder::Single), (1, 2, BondOrder::Double)]);
        assert_eq!(to_smiles(&radical), "C[S]=O", "bare `S` here would grow a hydrogen");

        // Thiol: one bond, one hydrogen, and both tables agree.
        let thiol = mol(&[("C", 0), ("S", 0)], &[(0, 1, BondOrder::Single)]);
        assert_eq!(to_smiles(&thiol), "CS");
    }

    #[test]
    fn disconnected_components_are_dot_separated_and_sorted() {
        let mut m = mol(&[("O", 0), ("C", 0)], &[(0, 1, BondOrder::Single)]);
        let na = m.add_atom("Na".to_string(), [9.0, 9.0], 1);
        let _ = na;
        assert_eq!(to_smiles(&m), "CO.[Na+]");

        // Component order in `mol.atoms` must not show through.
        let flipped = rebuild(&m, &[2, 1, 0]);
        assert_eq!(to_smiles(&flipped), "CO.[Na+]");
    }

    #[test]
    fn an_empty_molecule_has_an_empty_smiles() {
        assert_eq!(to_smiles(&Molecule::default()), "");
    }

    /// Ring-closure numbers are reused once closed, and past nine open at once use `%nn`
    /// (K₈ opens eleven).
    #[test]
    fn ring_closure_numbers_are_recycled_and_survive_going_past_nine() {
        let n = 8;
        let mut m = Molecule::default();
        let ids: Vec<u32> = (0..n).map(|k| m.add_atom("C".to_string(), [k as f32, 0.0], 0)).collect();
        for i in 0..n {
            for j in (i + 1)..n {
                m.add_bond(ids[i], ids[j], BondOrder::Single);
            }
        }

        let s = to_smiles(&m);
        assert!(s.contains("%1"), "eleven simultaneous rings must use the %nn escape: {s}");
        let (parsed, _) = parse(&s);
        assert!(is_isomorphic(&parsed, &m), "{s} did not read back as K8");
        assert_eq!(to_smiles(&parsed), s);

        // Recycling: cubane-shaped or not, a molecule with many *sequential* rings must keep
        // reusing the low numbers rather than counting upwards forever.
        let mut chain = Molecule::default();
        let mut prev: Option<[u32; 2]> = None;
        for k in 0..12 {
            let a = chain.add_atom("C".to_string(), [k as f32, 0.0], 0);
            let b = chain.add_atom("C".to_string(), [k as f32, 1.0], 0);
            let c = chain.add_atom("C".to_string(), [k as f32, 2.0], 0);
            chain.add_bond(a, b, BondOrder::Single);
            chain.add_bond(b, c, BondOrder::Single);
            chain.add_bond(c, a, BondOrder::Single);
            if let Some([_, pc]) = prev {
                chain.add_bond(pc, a, BondOrder::Single);
            }
            prev = Some([a, c]);
        }
        let s = to_smiles(&chain);
        assert!(!s.contains('%'), "twelve rings that never overlap need one digit: {s}");
        let (parsed, _) = parse(&s);
        assert!(is_isomorphic(&parsed, &chain));
    }

    /// Stereochemistry is not encoded, and this pins that as a decision rather than an
    /// oversight: a wedge changes the drawing and `canonical.rs`' idea of identity, but not the
    /// SMILES. If stereo is ever implemented, this test is the one that should fail first.
    #[test]
    fn wedges_do_not_reach_the_smiles() {
        let plain = mol(
            &[("C", 0), ("C", 0), ("O", 0), ("N", 0)],
            &[(0, 1, BondOrder::Single), (1, 2, BondOrder::Single), (1, 3, BondOrder::Single)],
        );
        let mut wedged = plain.clone();
        wedged.bonds[1].stereo = BondStereo::WedgeUp;
        let mut hashed = plain.clone();
        hashed.bonds[1].stereo = BondStereo::WedgeDown;

        assert!(!is_isomorphic(&plain, &wedged), "the model does distinguish them");
        assert_eq!(to_smiles(&plain), to_smiles(&wedged), "but the SMILES does not");
        assert_eq!(to_smiles(&wedged), to_smiles(&hashed));
    }

    /// Not an assertion: `cargo test --lib smiles::tests::dump -- --ignored --nocapture` prints
    /// every fixture's SMILES.
    #[test]
    #[ignore]
    fn dump() {
        for (name, m) in all_fixtures() {
            let g = generate(&m);
            println!("{name:24} {:>7} traversals  {}", g.traversals, g.smiles);
        }
    }

    // ── characterization ───────────────────────────────────────────────────────

    /// A deterministic pseudo-random structure: a random forest of up to two dozen atoms with a
    /// few extra bonds closing rings, mixed elements, charges, bond orders, drawn and isotopic
    /// hydrogens, unknown labels and stereo marks. Same LCG as [`shuffled_indices`], so a case
    /// is reproducible from its seed alone.
    fn random_molecule(seed: u64) -> Molecule {
        let mut state = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        let mut rand = move |n: u64| {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (state >> 33) % n
        };
        const ELEMENTS: [&str; 20] =
            ["C", "C", "C", "C", "C", "C", "N", "N", "O", "O", "S", "P", "F", "Cl", "Br", "Si", "B", "H", "D", "Xx"];
        const STEREO: [BondStereo; 6] = [
            BondStereo::None,
            BondStereo::WedgeUp,
            BondStereo::WedgeDown,
            BondStereo::Bold,
            BondStereo::Dashed,
            BondStereo::Wavy,
        ];

        let mut m = Molecule::default();
        let n = 1 + rand(24) as usize;
        let ids: Vec<u32> = (0..n)
            .map(|k| {
                let element = ELEMENTS[rand(ELEMENTS.len() as u64) as usize].to_string();
                let charge = match rand(20) {
                    0 => 1,
                    1 => -1,
                    2 => 2,
                    _ => 0,
                };
                let id = m.add_atom(element, [k as f32, 0.0], charge);
                if rand(2) == 0 {
                    m.atom_by_id_mut(id).expect("just added").group_h = true;
                }
                id
            })
            .collect();
        let mut pairs: Vec<(usize, usize)> = Vec::new();
        for k in 1..n {
            if rand(12) != 0 {
                pairs.push((k, rand(k as u64) as usize));
            }
        }
        for _ in 0..rand(5) {
            pairs.push((rand(n as u64) as usize, rand(n as u64) as usize));
        }
        for (i, j) in pairs {
            if i == j {
                continue;
            }
            let order = match rand(10) {
                0..=6 => BondOrder::Single,
                7 | 8 => BondOrder::Double,
                _ => BondOrder::Triple,
            };
            let b = m.add_bond(ids[i], ids[j], order);
            if let Some(bond) = m.bond_by_id_mut(b) {
                bond.stereo = STEREO[rand(STEREO.len() as u64) as usize].clone();
            }
        }
        m
    }

    /// `n` carbons, bonded `i`–`i+1`, and back to the first when `ring`.
    fn carbon_path(n: usize, ring: bool) -> Molecule {
        let mut bonds: Vec<(usize, usize, BondOrder)> = (1..n).map(|k| (k - 1, k, BondOrder::Single)).collect();
        if ring && n > 2 {
            bonds.push((n - 1, 0, BondOrder::Single));
        }
        mol(&vec![("C", 0); n], &bonds)
    }

    /// Every structure whose output [`output_is_pinned`] holds fixed.
    fn characterization_cases() -> Vec<(String, Molecule)> {
        let mut cases: Vec<(String, Molecule)> =
            all_fixtures().into_iter().map(|(name, m)| (format!("fixture:{name}"), m)).collect();
        for n in [1, 2, 3, 5, 8, 13, 40, 200] {
            cases.push((format!("chain:{n}"), carbon_path(n, false)));
        }
        for n in [3, 4, 5, 6, 7, 12, 30, 100] {
            cases.push((format!("ring:{n}"), carbon_path(n, true)));
        }
        for k in 0..=4 {
            let atoms = [("N", 0), ("C", 0), ("O", 0), ("Cl", 0), ("C", 0)];
            let bonds: Vec<_> = (1..=k).map(|j| (0, j, BondOrder::Single)).collect();
            cases.push((format!("star:{k}"), mol(&atoms[..=k], &bonds)));
        }
        // Complete graphs: every DFS is a Hamiltonian path, so K_n costs n! traversals, and K7
        // and K8 keep more than nine rings open at once. Where the budget cuts the search off
        // is pinned by `random:81`, which runs out of it.
        for n in 4..=8 {
            let bonds: Vec<_> = (0..n).flat_map(|i| ((i + 1)..n).map(move |j| (i, j, BondOrder::Single))).collect();
            cases.push((format!("complete:{n}"), mol(&vec![("C", 0); n], &bonds)));
        }
        for seed in 0..150u64 {
            cases.push((format!("random:{seed}"), random_molecule(seed)));
        }
        cases
    }

    fn characterization_line(name: &str, m: &Molecule) -> String {
        let g = generate(m);
        format!("{name}\t{}\t{}\t{}", g.traversals, g.exhausted, g.smiles)
    }

    /// How many tests [`output_is_pinned`] is split across, so the cases run in parallel.
    const CHARACTERIZATION_SHARES: usize = 4;

    /// The exact output, traversal count and budget flag for every characterization case.
    /// Regenerate with `cargo test --lib smiles::tests::dump_characterization -- --ignored
    /// --nocapture` only when the canonical form is meant to change.
    ///
    /// Checks the cases whose index is `share` modulo [`CHARACTERIZATION_SHARES`].
    fn output_is_pinned(share: usize) {
        let expected = include_str!("smiles/characterization.txt");
        let cases = characterization_cases();
        let want: Vec<&str> = expected.lines().collect();
        assert_eq!(want.len(), cases.len(), "characterization.txt is out of step with the cases");
        for ((name, m), want) in cases.iter().zip(want).skip(share).step_by(CHARACTERIZATION_SHARES) {
            assert_eq!(characterization_line(name, m), want, "{name}");
        }
    }

    #[test]
    fn output_is_pinned_across_many_structures_share_0() {
        output_is_pinned(0);
    }

    #[test]
    fn output_is_pinned_across_many_structures_share_1() {
        output_is_pinned(1);
    }

    #[test]
    fn output_is_pinned_across_many_structures_share_2() {
        output_is_pinned(2);
    }

    #[test]
    fn output_is_pinned_across_many_structures_share_3() {
        output_is_pinned(3);
    }

    /// [`to_smiles`] runs on the UI thread, where a stack overflow aborts and loses unsaved
    /// drawings, so structure depth must not become call depth. 256 KiB is a quarter of the
    /// smallest desktop main-thread stack (Windows, 1 MiB).
    #[test]
    fn a_long_chain_or_ring_does_not_exhaust_a_small_stack() {
        const N: usize = 1000;
        for ring in [false, true] {
            let m = carbon_path(N, ring);
            let s = std::thread::Builder::new()
                .stack_size(256 * 1024)
                .spawn(move || to_smiles(&m))
                .expect("spawn a thread with a small stack")
                .join()
                .expect("to_smiles panicked");

            let want = if ring { format!("C1{}C1", "C".repeat(N - 2)) } else { "C".repeat(N) };
            assert_eq!(s, want, "ring: {ring}");
            let (parsed, _) = parse(&s);
            assert_eq!(parsed.atoms.len(), N, "ring: {ring}");
            assert_eq!(parsed.bonds.len(), if ring { N } else { N - 1 }, "ring: {ring}");
        }
    }

    #[test]
    #[ignore]
    fn dump_characterization() {
        for (name, m) in characterization_cases() {
            println!("{}", characterization_line(&name, &m));
        }
    }

    /// Representative structures, pinned exactly. Kekulé aromatics, a charge, a salt, a
    /// hypervalent sulfur and a fused bicycle — the strings a reader can check against any
    /// toolkit.
    #[test]
    fn representative_structures_have_their_expected_strings() {
        let cases = [
            ("benzene", "C1=CC=CC=C1"),
            ("pyridine", "C1=CC=CC=N1"),
            ("phenol", "C1=CC=CC=C1O"),
            ("naphthalene", "C12=CC=CC=C1C=CC=C2"),
            ("caffeine", "C12=C(C(=O)N(C)C(=O)N1C)N(C)C=N2"),
            ("acetic_acid", "CC(=O)O"),
            ("acetate", "CC(=O)[O-]"),
            ("ammonium_acetate", "CC(=O)[O-].[NH4+]"),
            ("sulfate", "O=S(=O)([O-])[O-]"),
            ("nitrobenzene", "C1=CC=CC=C1[N+](=O)[O-]"),
            ("tms_ether", "CCO[Si](C)(C)C"),
            ("glucose_ring", "C1(CO)C(C(C(C(O)O1)O)O)O"),
            ("tetramethylammonium", "C[N+](C)(C)C"),
            ("carbon_tetrachloride", "ClC(Cl)(Cl)Cl"),
        ];
        for (name, want) in cases {
            let m = crate::testkit::load_fixture(name);
            assert_eq!(to_smiles(&m), want, "{name}");
        }
    }
}
