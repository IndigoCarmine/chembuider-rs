//! The structures of a reaction turned to lie alike: the product as the first reactant does, and
//! every further reactant as its part of the product then does. A reactant that is not found in the
//! product (a catalyst drawn first) is passed over: the first that is found is the one gone by.
//!
//! **What corresponds** is the largest connected part two structures have in common
//! ([`common_part`]), since a reactant is seldom whole in its product: a leaving group goes, a bond
//! changes its order. Hydrogens are left out, and an abbreviation (`Ph`, `OMe`) is an atom of its own kind.
//! The label of a compound ([`super::compound`]) is the structure it stands for, which is not turned.
//! No atom of a product is taken for two reactants.
//!
//! **How they are turned**: by the angle that brings the common part nearest to the one it is to lie
//! like, by least squares, about the structure's own middle ([`fit`]). Nothing is mirrored: what is
//! drawn as the mirror image, or in another shape, is told apart from what lies alike
//! ([`Laid::unlike`]). Only positions change.

use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};

use super::reaction_cleanup::{Bounds, Extents, across, caption_of, riding_on};
use super::reaction_table::{SIDE_REACH, TableColumns};
use super::{Molecule, OnArrow, PageObject, depict};

/// A part in common of fewer atoms than this turns nothing: two atoms fix a direction, but any two
/// structures have them.
const LEAST_ATOMS: usize = 3;
/// Atoms looked at in one search for a common part before it settles for the best found so far. Two
/// structures of 60 atoms take about a million.
const MOST_STEPS: usize = 6_000_000;
/// How far (radians) a structure may lie off and be left as it is: less than anyone sees.
const TINY: f32 = 1e-4;
/// How far apart (root mean square, a third of a bond) corresponding atoms are at most in structures
/// that lie alike: more than two drawings of one shape differ, less than a mirror image does.
const ALIKE: f32 = 0.5;
/// How many bonds from an atom its surroundings are compared to.
const REACH: usize = 4;

/// The heavy atoms of a structure and how they are bonded.
struct Graph {
    ids: Vec<u32>,
    pos: Vec<[f32; 2]>,
    /// By atom: its neighbours, with the bond's order and whether the bond is in a ring.
    next: Vec<Vec<(usize, i16, bool)>>,
    in_ring: Vec<bool>,
    /// By atom: a number for what it is, and for its surroundings one bond further out each.
    around: Vec<[u64; REACH + 1]>,
}

fn hash(value: impl Hash) -> u64 {
    let mut h = DefaultHasher::new();
    value.hash(&mut h);
    h.finish()
}

impl Graph {
    fn of(mol: &Molecule, atoms: &[u32]) -> Self {
        let own: HashSet<u32> = atoms.iter().copied().collect();
        let heavy = |a: &&super::Atom| {
            own.contains(&a.id) && !matches!(a.element.as_str(), "H" | "D" | "T") && !depict::is_folded_h(mol, a.id)
        };
        let atoms: Vec<&super::Atom> = mol.atoms.iter().filter(heavy).collect();
        let at: HashMap<u32, usize> = atoms.iter().enumerate().map(|(n, a)| (a.id, n)).collect();
        let bonds: Vec<(usize, usize, i16)> =
            mol.bonds.iter().filter_map(|b| Some((*at.get(&b.begin)?, *at.get(&b.end)?, b.order.valence()))).collect();
        let mut plain: Vec<Vec<usize>> = vec![Vec::new(); atoms.len()];
        for &(a, b, _) in &bonds {
            plain[a].push(b);
            plain[b].push(a);
        }
        let bridges = bridges(&plain);
        let mut next = vec![Vec::new(); atoms.len()];
        let mut in_ring = vec![false; atoms.len()];
        for &(a, b, order) in &bonds {
            let ring = !bridges.contains(&(a.min(b), a.max(b)));
            next[a].push((b, order, ring));
            next[b].push((a, order, ring));
            in_ring[a] |= ring;
            in_ring[b] |= ring;
        }
        let mut around: Vec<[u64; REACH + 1]> = atoms.iter().map(|a| [hash(a.element.as_str()); REACH + 1]).collect();
        for k in 1..=REACH {
            for i in 0..atoms.len() {
                let mut near: Vec<u64> = plain[i].iter().map(|&j| around[j][k - 1]).collect();
                near.sort_unstable();
                around[i][k] = hash((around[i][k - 1], near));
            }
        }
        Self {
            ids: atoms.iter().map(|a| a.id).collect(),
            pos: atoms.iter().map(|a| a.pos).collect(),
            next,
            in_ring,
            around,
        }
    }

    fn direction(&self, a: usize, b: usize) -> f32 {
        (self.pos[b][1] - self.pos[a][1]).atan2(self.pos[b][0] - self.pos[a][0])
    }
}

/// The bonds that are in no ring, each by its lower end first. Without recursion: a chain can be as
/// long as a molecule.
fn bridges(next: &[Vec<usize>]) -> HashSet<(usize, usize)> {
    let n = next.len();
    let (mut seen, mut low) = (vec![usize::MAX; n], vec![usize::MAX; n]);
    let mut out = HashSet::new();
    let mut time = 0;
    for root in 0..n {
        if seen[root] != usize::MAX {
            continue;
        }
        // An atom, where it was come from, and which of its neighbours is to be looked at.
        let mut stack = vec![(root, usize::MAX, 0)];
        while let Some((at, from, k)) = stack.pop() {
            if k == 0 {
                (seen[at], low[at]) = (time, time);
                time += 1;
            }
            match next[at].get(k) {
                Some(&to) => {
                    stack.push((at, from, k + 1));
                    if seen[to] == usize::MAX {
                        stack.push((to, at, 0));
                    } else if to != from {
                        low[at] = low[at].min(seen[to]);
                    }
                }
                None if from != usize::MAX => {
                    low[from] = low[from].min(low[at]);
                    if low[at] > seen[from] {
                        out.insert((at.min(from), at.max(from)));
                    }
                }
                None => {}
            }
        }
    }
    out
}

/// How atoms at a fork are told apart as a common part grows.
#[derive(Clone, Copy)]
enum Fork {
    /// By their surroundings, and those alike by the way they lie, seen as drawn or in a mirror.
    Alike { mirrored: bool },
    /// By the way they lie first.
    Lying,
}

/// Atoms of one structure, by their places in its graph, with those of another.
type Pairs = Vec<(usize, usize)>;

/// The largest connected part that `a` and `b`, but for its atoms `taken`, have in common, whatever
/// the orders of the bonds. Of several as large the one with more bonds, then more of them alike and more atoms joined alike,
/// then the one that lies nearest to alike, then the one with the smallest turn: always the same one.
fn common_part(a: &Graph, b: &Graph, taken: &HashSet<u32>) -> Option<Pairs> {
    let free: Vec<bool> = b.ids.iter().map(|id| !taken.contains(id)).collect();
    let alike = |i: usize, j: usize| (0..=REACH).take_while(|&k| a.around[i][k] == b.around[j][k]).count();
    // It grows from a bond, laid on each bond of the other between atoms of the same kinds.
    let ends = |g: &Graph| -> Vec<[usize; 2]> {
        g.next.iter().enumerate().flat_map(|(i, near)| near.iter().map(move |n| [i, n.0])).collect()
    };
    let mut seeds = Vec::new();
    let there: Vec<[usize; 2]> = ends(b).into_iter().filter(|j| free[j[0]] && free[j[1]]).collect();
    for i in ends(a).into_iter().filter(|i| i[0] < i[1]) {
        for &j in &there {
            let same = [alike(i[0], j[0]), alike(i[1], j[1])];
            if !same.contains(&0) {
                seeds.push((std::cmp::Reverse(same[0] + same[1]), i, j));
            }
        }
    }
    seeds.sort_unstable();

    let mut best: Option<(Pairs, Rank)> = None;
    let mut steps = 0;
    'seeds: for (_, on_a, on_b) in seeds {
        for fork in [Fork::Alike { mirrored: false }, Fork::Alike { mirrored: true }, Fork::Lying] {
            let pairs = grow(a, b, &free, on_a, on_b, fork, &mut steps);
            let rank = Rank::of(a, b, &pairs);
            if best.as_ref().is_none_or(|(_, least)| rank.beats(least)) {
                best = Some((pairs, rank));
            }
            if steps > MOST_STEPS {
                break 'seeds;
            }
        }
    }
    best.map(|(pairs, _)| pairs)
}

/// The common part that the bond `on_a` laid on `on_b` grows to.
fn grow(
    a: &Graph,
    b: &Graph,
    free: &[bool],
    on_a: [usize; 2],
    on_b: [usize; 2],
    fork: Fork,
    steps: &mut usize,
) -> Pairs {
    let turn = b.direction(on_b[0], on_b[1]) - a.direction(on_a[0], on_a[1]);
    let mirror = a.direction(on_a[0], on_a[1]) + b.direction(on_b[0], on_b[1]);
    let mut pairs: Pairs = vec![(on_a[0], on_b[0]), (on_a[1], on_b[1])];
    let (mut used_a, mut used_b) = (vec![false; a.ids.len()], vec![false; b.ids.len()]);
    for &(i, j) in &pairs {
        (used_a[i], used_b[j]) = (true, true);
    }
    let mut at = 0;
    while at < pairs.len() {
        let (i, j) = pairs[at];
        at += 1;
        let mut ways: Vec<(u32, u32, usize, usize)> = Vec::new();
        for &(i2, ..) in a.next[i].iter().filter(|n| !used_a[n.0]) {
            for &(j2, ..) in b.next[j].iter().filter(|n| free[n.0] && !used_b[n.0]) {
                *steps += 1;
                if a.around[i2][0] != b.around[j2][0] {
                    continue;
                }
                let depth = (1..=REACH).take_while(|&k| a.around[i2][k] == b.around[j2][k]).count();
                let strange = (REACH - depth) as u32 + if a.in_ring[i2] == b.in_ring[j2] { 0 } else { 8 };
                let meant = match fork {
                    Fork::Alike { mirrored: true } => mirror - a.direction(i, i2),
                    _ => a.direction(i, i2) + turn,
                };
                let off = (b.direction(j, j2) - meant).rem_euclid(std::f32::consts::TAU);
                // In degrees, so that what is drawn a hair off counts the same.
                let off = off.min(std::f32::consts::TAU - off).to_degrees().round() as u32;
                ways.push(match fork {
                    Fork::Alike { .. } => (strange, off, i2, j2),
                    Fork::Lying => (off / 20, strange, i2, j2),
                });
            }
        }
        ways.sort_unstable();
        for (_, _, i2, j2) in ways {
            if !used_a[i2] && !used_b[j2] {
                (used_a[i2], used_b[j2]) = (true, true);
                pairs.push((i2, j2));
            }
        }
    }
    *steps += pairs.len();
    pairs
}

/// How good a common part is.
struct Rank {
    atoms: usize,
    bonds: usize,
    /// Bonds outside rings of the same order: tells the C=O of an acid from its C–OH. In a ring the
    /// double bonds may be drawn either way round.
    orders: usize,
    /// Atoms with as many neighbours in both: where a leaving group was is where the new bond is, or
    /// a ring would be laid with any of its corners there.
    forks: usize,
    fit: Fit,
}

impl Rank {
    fn of(a: &Graph, b: &Graph, pairs: &Pairs) -> Self {
        let to: HashMap<usize, usize> = pairs.iter().copied().collect();
        let (mut bonds, mut orders) = (0, 0);
        for &(i, j) in pairs {
            for &(i2, order, ring) in a.next[i].iter().filter(|n| n.0 > i) {
                let Some(there) = to.get(&i2).and_then(|&j2| b.next[j].iter().find(|n| n.0 == j2)) else { continue };
                bonds += 1;
                orders += usize::from(!ring && !there.2 && there.1 == order);
            }
        }
        let places: Vec<_> = pairs.iter().map(|&(i, j)| (b.pos[j], a.pos[i])).collect();
        let forks = pairs.iter().filter(|&&(i, j)| a.next[i].len() == b.next[j].len()).count();
        Self { atoms: pairs.len(), bonds, orders, forks, fit: fit(&places) }
    }

    fn beats(&self, other: &Self) -> bool {
        let size = |r: &Self| (r.atoms, r.bonds, r.orders, r.forks);
        // Tenths of a unit, as a drawing's own unevenness is not to decide.
        let rough = |r: &Self| (r.fit.after * 10.0).round() as i64;
        size(self)
            .cmp(&size(other))
            .then(rough(other).cmp(&rough(self)))
            .then_with(|| {
                if (self.fit.angle.abs() - other.fit.angle.abs()).abs() < 1e-3 {
                    std::cmp::Ordering::Equal
                } else {
                    other.fit.angle.abs().total_cmp(&self.fit.angle.abs())
                }
            })
            .is_gt()
    }
}

/// The turn that brings points nearest to others, both about their own middles.
#[derive(Clone, Copy)]
struct Fit {
    angle: f32,
    /// How far they are apart on the average (root mean square), as they are and after the turn.
    before: f32,
    after: f32,
}

/// Where an atom is, and where the one it corresponds to is.
type Places = ([f32; 2], [f32; 2]);

/// The [`Fit`] of the first of each pair to the second.
fn fit(pairs: &[Places]) -> Fit {
    let n = pairs.len().max(1) as f64;
    let middle =
        |of: fn(&Places) -> [f32; 2]| [0, 1].map(|k| pairs.iter().map(|p| f64::from(of(p)[k])).sum::<f64>() / n);
    let (from, to) = (middle(|p| p.0), middle(|p| p.1));
    let (mut dot, mut cross, mut squares) = (0.0, 0.0, 0.0);
    for (p, q) in pairs {
        let p = [f64::from(p[0]) - from[0], f64::from(p[1]) - from[1]];
        let q = [f64::from(q[0]) - to[0], f64::from(q[1]) - to[1]];
        dot += p[0] * q[0] + p[1] * q[1];
        cross += p[0] * q[1] - p[1] * q[0];
        squares += p[0] * p[0] + p[1] * p[1] + q[0] * q[0] + q[1] * q[1];
    }
    let apart = |along: f64| ((squares - 2.0 * along).max(0.0) / n).sqrt() as f32;
    Fit { angle: cross.atan2(dot) as f32, before: apart(dot), after: apart(dot.hypot(cross)) }
}

/// A structure turned to lie like its counterpart, and the atoms that correspond.
struct Match {
    /// Pairs of the structure's atom and the other's.
    pairs: Vec<(u32, u32)>,
}

/// The reactant a product is laid like, the product, and what the two have in common.
struct Reference {
    reactant: usize,
    product: usize,
    /// Pairs of the reactant's atom and the product's.
    found: Match,
    /// Where the reactant and the products were when it was found.
    places: Vec<[f32; 2]>,
}

/// What came of laying structures alike.
#[derive(Debug, Default)]
pub(crate) struct Laid {
    /// The structures laid by another, turned or found to lie so, as far as a turn can do it.
    pub(crate) structures: Vec<Vec<u32>>,
    /// How many of them do not lie alike for all that: drawn as the mirror image, or in another shape.
    pub(crate) unlike: usize,
}

impl Laid {
    fn add(&mut self, structure: &[u32], alike: bool) {
        self.structures.push(structure.to_vec());
        self.unlike += usize::from(!alike);
    }
}

impl Molecule {
    /// What `structure` and `like` have in common, but for the atoms `taken` of `like` and enough to
    /// go by: three atoms, and half of the smaller of the two.
    fn shared(&self, structure: &[u32], like: &[u32], taken: &HashSet<u32>) -> Option<Match> {
        let (a, b) = (Graph::of(self, structure), Graph::of(self, like));
        let pairs = common_part(&a, &b, taken)?;
        let left = b.ids.iter().filter(|id| !taken.contains(id)).count();
        let enough = pairs.len() >= LEAST_ATOMS && 2 * pairs.len() >= a.ids.len().min(left);
        enough.then(|| Match { pairs: pairs.into_iter().map(|(i, j)| (a.ids[i], b.ids[j])).collect() })
    }

    /// Turn `structure` so that its atoms `pairs.0` lie as `pairs.1` do. A turn that would hardly
    /// make them more alike, as where one is the mirror image of the other, is not made. Returns
    /// whether they lie alike then.
    fn turn_like(
        &mut self,
        structure: &[u32],
        pairs: impl Iterator<Item = (u32, u32)>,
        extents: Option<&Extents>,
    ) -> bool {
        let at = |id: u32| self.atom_by_id(id).map(|a| a.pos);
        let places: Vec<_> = pairs.filter_map(|(a, b)| Some((at(a)?, at(b)?))).collect();
        let fit = fit(&places);
        let agrees = fit.after < 0.25 || fit.after < 0.7 * fit.before;
        if fit.angle.abs() < TINY || !agrees {
            return fit.before <= ALIKE;
        }
        let (along, captions) = match extents {
            Some(extents) => (self.turns_with(structure), self.captions(structure, extents)),
            None => (Vec::new(), Vec::new()),
        };
        let foot = self.foot(structure);
        if let Some(pivot) = self.turn_atoms(structure, fit.angle) {
            self.turn_objects(&along, pivot, fit.angle);
            // A caption stays as far below.
            let down = self.foot(structure) - foot;
            for o in self.objects.iter_mut().filter(|o| captions.contains(&o.id())) {
                o.translate([0.0, down]);
            }
        }
        fit.after <= ALIKE
    }

    /// How far down the page a structure reaches.
    fn foot(&self, structure: &[u32]) -> f32 {
        structure.iter().filter_map(|&id| self.atom_by_id(id)).map(|a| a.pos[1]).fold(f32::NEG_INFINITY, f32::max)
    }

    /// The texts right under a structure.
    fn captions(&self, structure: &[u32], extents: &Extents) -> Vec<u32> {
        let own: HashSet<u32> = structure.iter().copied().collect();
        let atoms = self.atoms.iter().filter(|a| own.contains(&a.id));
        let labels = structure.iter().filter_map(|id| extents.atoms.get(id).copied());
        let Some(room) = atoms.map(|a| Bounds::new(a.pos, a.pos)).chain(labels).reduce(Bounds::union) else {
            return Vec::new();
        };
        let texts = self.objects.iter().filter(|o| matches!(o, PageObject::Text(t) if t.text.trim() != "+"));
        let under = texts.filter(|o| extents.objects.get(&o.id()).is_some_and(|t| caption_of(&room, t)));
        under.map(PageObject::id).collect()
    }

    /// The first of `reactants` that is found in a product, and the product that has most in common
    /// with it, the first of equal ones.
    fn reference(&self, reactants: &[Vec<u32>], products: &[Vec<u32>]) -> Option<Reference> {
        let none = HashSet::new();
        reactants.iter().enumerate().find_map(|(reactant, r)| {
            let shared = products.iter().enumerate().filter_map(|(n, p)| Some((n, self.shared(r, p, &none)?)));
            let (product, found) = shared.min_by_key(|(n, m)| (std::cmp::Reverse(m.pairs.len()), *n))?;
            Some(Reference { reactant, product, found, places: self.places(r, products) })
        })
    }

    /// Where the atoms of `structure` and `others` are.
    fn places(&self, structure: &[u32], others: &[Vec<u32>]) -> Vec<[f32; 2]> {
        let atoms = structure.iter().chain(others.iter().flatten());
        atoms.filter_map(|&id| self.atom_by_id(id)).map(|a| a.pos).collect()
    }

    /// Turn the structures of one reaction to lie alike (see the [module docs](self)): the product
    /// that has most in common with the first reactant that is found in one, as that lies, then the
    /// other reactants as their parts of it do, and the other products as the reactant they have most
    /// in common with. That first reactant is not turned, nor is any structure with an atom in
    /// `fixed`; one that shares too little with the others is left as it is.
    ///
    /// With `extents`, the drawing as measured, what is on a structure turns along, and the texts under
    /// one stay as far below it. Returns the
    /// structures that are laid by another now, turned or found to lie so.
    pub fn align_reaction(
        &mut self,
        reactants: &[Vec<u32>],
        products: &[Vec<u32>],
        fixed: &HashSet<u32>,
        extents: Option<&Extents>,
    ) -> Vec<Vec<u32>> {
        let Some(reference) = self.reference(reactants, products) else { return Vec::new() };
        self.lay_by(reference, reactants, products, fixed, extents, &mut |_, _| {}).structures
    }

    /// [`align_reaction`](Self::align_reaction) by `reference`. `settle` is given the reactants that are
    /// laid by nothing, before another product is laid by one of them.
    fn lay_by(
        &mut self,
        reference: Reference,
        reactants: &[Vec<u32>],
        products: &[Vec<u32>],
        fixed: &HashSet<u32>,
        extents: Option<&Extents>,
        settle: &mut impl FnMut(&mut Molecule, &[u32]),
    ) -> Laid {
        let mut laid = Laid::default();
        let is_fixed = |s: &[u32]| s.iter().any(|a| fixed.contains(a));
        let none = HashSet::new();
        let Reference { reactant: first, product: main, found: by_first, .. } = reference;
        let product = &products[main];
        if !is_fixed(product) {
            let alike = self.turn_like(product, by_first.pairs.iter().map(|&(r, p)| (p, r)), extents);
            laid.add(product, alike);
        }
        let mut taken: HashSet<u32> = by_first.pairs.iter().map(|p| p.1).collect();
        // Those before it are in no product.
        for reactant in &reactants[first + 1..] {
            let Some(found) = self.shared(reactant, product, &taken) else { continue };
            taken.extend(found.pairs.iter().map(|p| p.1));
            if !is_fixed(reactant) {
                let alike = self.turn_like(reactant, found.pairs.iter().copied(), extents);
                laid.add(reactant, alike);
            }
        }
        if products.len() > 1 {
            for (_, r) in reactants.iter().enumerate().filter(|(n, r)| *n != first && !is_fixed(r)) {
                if !laid.structures.contains(r) {
                    settle(self, r);
                }
            }
        }
        for (n, other) in products.iter().enumerate() {
            if n == main || is_fixed(other) {
                continue;
            }
            let shared: Vec<Match> = reactants.iter().filter_map(|r| self.shared(other, r, &none)).collect();
            // The first of the largest.
            let most = shared.iter().map(|m| m.pairs.len()).max();
            if let Some(found) = shared.into_iter().find(|m| Some(m.pairs.len()) == most) {
                let alike = self.turn_like(other, found.pairs.iter().copied(), extents);
                laid.add(other, alike);
            }
        }
        laid
    }

    /// [`align_reaction`](Self::align_reaction) for the reactions of `arrows` (reaction and
    /// equilibrium arrows; what is after the head is the product), step by step: what one step has
    /// turned, or gone by, the next leaves.
    ///
    /// `settle` is given the reactant that each chain of steps goes by before anything is laid like it.
    pub(crate) fn align_reactions(
        &mut self,
        arrows: &[u32],
        extents: Option<&Extents>,
        mut settle: impl FnMut(&mut Molecule, &[u32]),
    ) -> Laid {
        let resolved = self.resolve_compounds();
        if resolved.owner.is_empty() {
            return self.align_steps(arrows, extents, HashSet::new(), settle);
        }
        // A label is gone by as the structure it stands for, and is not turned itself.
        let put_in: HashSet<u32> = resolved.owner.keys().copied().collect();
        let mut whole = resolved.molecule.into_owned();
        let laid = whole.align_steps(arrows, extents, put_in.clone(), |mol, structure| {
            if !structure.iter().any(|a| put_in.contains(a)) {
                settle(mol, structure);
            }
        });
        let is: HashMap<u32, &super::Atom> = whole.atoms.iter().map(|a| (a.id, a)).collect();
        for a in &mut self.atoms {
            if let Some(now) = is.get(&a.id) {
                a.clone_from(now);
            }
        }
        for (o, now) in self.objects.iter_mut().zip(whole.objects) {
            if matches!(o, PageObject::Text(_) | PageObject::Arrow(_) | PageObject::Shape(_) | PageObject::Curly(_)) {
                *o = now;
            }
        }
        laid
    }

    /// [`align_reactions`](Self::align_reactions) of a drawing without labels, `fixed` being left as it is.
    fn align_steps(
        &mut self,
        arrows: &[u32],
        extents: Option<&Extents>,
        mut fixed: HashSet<u32>,
        mut settle: impl FnMut(&mut Molecule, &[u32]),
    ) -> Laid {
        let sides = |id: &u32| {
            let sides = self.reaction_sides(Some(self.object_by_id(*id)?.as_arrow()?));
            let reference = self.reference(&sides.reactants, &sides.products);
            (!sides.reactants.is_empty() && !sides.products.is_empty()).then_some((sides, reference))
        };
        let mut steps: Vec<_> = arrows.iter().filter_map(sides).collect();
        let mut laid = Laid::default();
        /// The reactant a step goes by.
        fn first((sides, reference): &(TableColumns, Option<Reference>)) -> &Vec<u32> {
            &sides.reactants[reference.as_ref().map_or(0, |r| r.reactant)]
        }
        while !steps.is_empty() {
            // One whose first reactant no other step still to come makes.
            let made = |s: &Vec<u32>| steps.iter().any(|(step, _)| step.products.contains(s));
            let n = steps.iter().position(|step| !made(first(step))).unwrap_or(0);
            let step = steps.remove(n);
            let first = first(&step);
            if !first.iter().any(|a| fixed.contains(a)) {
                settle(self, first);
                fixed.extend(first);
            }
            let (TableColumns { reactants, products }, Some(mut reference)) = step else { continue };
            // Of atoms that could be either of two, those that lie nearer: as they lie now.
            if reference.places != self.places(&reactants[reference.reactant], &products) {
                match self.reference(&reactants[reference.reactant..], &products) {
                    Some(now) => reference = Reference { reactant: reference.reactant + now.reactant, ..now },
                    None => continue,
                }
            }
            let done = self.lay_by(reference, &reactants, &products, &fixed, extents, &mut settle);
            fixed.extend(done.structures.iter().flatten());
            laid.structures.extend(done.structures);
            laid.unlike += done.unlike;
        }
        laid
    }

    /// Lay the structures of the reactions of `arrows` alike ([`align_reactions`](Self::align_reactions))
    /// and then move apart what has come to overlap, along the arrow and no more than it takes: the
    /// arrow stays, and what is beyond gives way. Each stays near enough to the arrow's line to be read
    /// as part of its reaction. `None` when no arrow has structures on both sides.
    pub(crate) fn align_and_part(
        &mut self,
        arrows: &[u32],
        mut measure: impl FnMut(&Molecule) -> Extents,
    ) -> Option<Laid> {
        let has_both = |id: &&u32| {
            self.object_by_id(**id).and_then(PageObject::as_arrow).is_some_and(|a| {
                let sides = self.reaction_sides(Some(a));
                !sides.reactants.is_empty() && !sides.products.is_empty()
            })
        };
        let arrows: Vec<u32> = arrows.iter().filter(has_both).copied().collect();
        if arrows.is_empty() {
            return None;
        }
        let was = self.clone();
        let before = measure(self);
        let blocks = self.blocks(&before);
        let laid = self.align_reactions(&arrows, Some(&before), |_, _| {});
        for (s, d) in self.back_on_line(&arrows, &was) {
            match blocks.iter().find(|b| b.arrow.is_none() && b.atoms.contains(&s[0])) {
                Some(block) => self.move_block(block, d),
                None => self.translate_atoms(&s, d),
            }
        }
        let after = measure(self);
        // What was turned, by its block; a structure over an arrow is kept off it.
        let mut stirred = vec![false; blocks.len()];
        for (block, stirred) in blocks.iter().zip(&mut stirred) {
            let moved = |id: &u32| self.atom_by_id(*id).map(|a| a.pos) != was.atom_by_id(*id).map(|a| a.pos);
            *stirred = block.atoms.iter().any(moved);
        }
        for (block, _) in blocks.iter().zip(&stirred).filter(|(_, stirred)| **stirred) {
            self.keep_off_arrow(block, &after);
        }
        self.place_on_arrows(&mut measure);
        let after = measure(self);
        let mut rooms: Vec<Option<Bounds>> = blocks.iter().map(|b| self.room(b, &after)).collect();
        for arrow in &arrows {
            let Some(anchor) = blocks.iter().position(|b| b.objects.contains(arrow)) else { continue };
            for way in [1.0, -1.0] {
                self.push_apart(&blocks, &mut rooms, &mut stirred, anchor, way);
            }
        }
        Some(laid)
    }

    /// How far to move the structures of the reactions of `arrows` that a turn has taken so far off the
    /// arrow's line, since `was`, that they are not read as part of it any more: across the line, to
    /// where their near side was.
    pub(crate) fn back_on_line(&self, arrows: &[u32], was: &Molecule) -> Vec<(Vec<u32>, [f32; 2])> {
        let mut moves: Vec<(Vec<u32>, [f32; 2])> = Vec::new();
        // What is placed on an arrow goes where that says.
        let (placed, _) = self.all_on_arrows();
        for arrow in arrows.iter().filter_map(|&id| self.object_by_id(id)?.as_arrow()) {
            let sides = was.reaction_sides(Some(arrow));
            for s in sides.reactants.into_iter().chain(sides.products) {
                if moves.iter().any(|m| m.0 == s) || placed.contains(&s[0]) {
                    continue;
                }
                let (Some(then), Some(now)) = (was.off_line(arrow, &s), self.off_line(arrow, &s)) else { continue };
                // Not to the very edge.
                let most = then.reach - 0.1;
                if now.off.abs() > most.max(then.off.abs()) {
                    let by = now.off.signum() * (now.off.abs() - then.off.abs().min(most));
                    moves.push((s, now.normal.map(|n| -n * by)));
                }
            }
        }
        moves
    }

    /// What moves as one: an arrow with what is on it, a structure with its captions, a text.
    fn blocks(&self, extents: &Extents) -> Vec<Block> {
        let mut structures = self.structures();
        let mut texts: Vec<u32> = self.objects.iter().filter(|o| o.as_text().is_some()).map(PageObject::id).collect();
        let mut blocks = Vec::new();
        let what =
            |on: &OnArrow| on.what.atoms.iter().chain(&on.what.objects).map(|&id| (id, on.arrow)).collect::<Vec<_>>();
        let placed: HashMap<u32, u32> = self.on_arrows.iter().flat_map(what).collect();
        for arrow in self.objects.iter().filter_map(PageObject::as_arrow) {
            let mut block = Block { atoms: Vec::new(), objects: vec![arrow.id], arrow: Some(arrow.clone()) };
            structures.retain(|s| {
                let alone = Block { atoms: s.clone(), objects: Vec::new(), arrow: None };
                let rides = match placed.get(&s[0]) {
                    Some(on) => *on == arrow.id,
                    None => self.room(&alone, extents).is_some_and(|b| riding_on(arrow, &b).is_some()),
                };
                if rides {
                    block.atoms.extend(s);
                }
                !rides
            });
            texts.retain(|t| {
                let rides = match placed.get(t) {
                    Some(on) => *on == arrow.id,
                    None => extents.objects.get(t).is_some_and(|b| riding_on(arrow, b).is_some()),
                };
                if rides {
                    block.objects.push(*t);
                }
                !rides
            });
            blocks.push(block);
        }
        for s in structures {
            let mut objects = self.captions(&s, extents);
            objects.retain(|t| texts.contains(t));
            texts.retain(|t| !objects.contains(t));
            objects.extend(self.turns_with(&s));
            blocks.push(Block { atoms: s, objects, arrow: None });
        }
        blocks.extend(texts.into_iter().map(|t| Block { atoms: Vec::new(), objects: vec![t], arrow: None }));
        blocks
    }

    /// The room a block takes.
    fn room(&self, block: &Block, extents: &Extents) -> Option<Bounds> {
        let atoms = block.atoms.iter().filter_map(|&id| self.atom_by_id(id)).map(|a| Bounds::new(a.pos, a.pos));
        let labels = block.atoms.iter().filter_map(|id| extents.atoms.get(id).copied());
        let objects = block.objects.iter().filter_map(|id| extents.objects.get(id).copied());
        atoms.chain(labels).chain(objects).reduce(Bounds::union)
    }

    /// Move the structures over or under a block's arrow off it, where they reach into it now.
    fn keep_off_arrow(&mut self, block: &Block, after: &Extents) {
        let Some(arrow) = &block.arrow else { return };
        let own: HashSet<u32> = block.atoms.iter().copied().collect();
        for s in self.structures().into_iter().filter(|s| own.contains(&s[0])) {
            let alone = Block { atoms: s.clone(), objects: Vec::new(), arrow: None };
            let Some(now) = self.room(&alone, after) else { continue };
            let Some((_, lo, hi)) = across(arrow, &now) else { continue };
            // Half a unit is clear of the arrow's head.
            let least = 0.5;
            let short = if lo + hi >= 0.0 { least - lo } else { -(hi + least) };
            if (lo + hi >= 0.0) == (short > 0.0) {
                let d = [arrow.head[0] - arrow.tail[0], arrow.head[1] - arrow.tail[1]];
                let length = d[0].hypot(d[1]);
                self.translate_atoms(&s, [-d[1] / length * short, d[0] / length * short]);
            }
        }
    }

    fn move_block(&mut self, block: &Block, d: [f32; 2]) {
        self.translate_atoms(&block.atoms, d);
        for o in self.objects.iter_mut().filter(|o| block.objects.contains(&o.id())) {
            o.translate(d);
        }
    }

    /// Move the blocks beyond the head (`way` 1) or the tail (−1) of the arrow of `anchor` off each
    /// other where one that is `stirred` has come to overlap another, or to lie alongside the arrow:
    /// away along the arrow's line, so that they stay on it, nearest first; one moved can push the next.
    fn push_apart(
        &mut self,
        blocks: &[Block],
        rooms: &mut [Option<Bounds>],
        stirred: &mut [bool],
        anchor: usize,
        way: f32,
    ) {
        /// The clear space left between two.
        const GAP: f32 = 0.4;
        let (Some(start), Some(arrow)) = (rooms[anchor], &blocks[anchor].arrow) else { return };
        let d = [arrow.head[0] - arrow.tail[0], arrow.head[1] - arrow.tail[1]];
        let length = d[0].hypot(d[1]);
        if length < 1e-6 {
            return;
        }
        let u = d.map(|d| d / length * way);
        // The side of a box that comes first on the way, or last.
        let end = |b: &Bounds, k: usize, last: bool| if (u[k] > 0.0) == last { b.max[k] } else { b.min[k] };
        let near = |b: &Bounds| end(b, 0, false) * u[0] + end(b, 1, false) * u[1];
        let (from, middle) = (start.center(), |b: &Bounds| b.center());
        let beyond = |b: &Bounds| (middle(b)[0] - from[0]) * u[0] + (middle(b)[1] - from[1]) * u[1] > 0.0;
        // The way runs more along the page's one axis; clear on the other two may be as close as they are.
        let (main, cross) = if u[0].abs() >= u[1].abs() { (0, 1) } else { (1, 0) };
        // What is read as part of the reaction is not to lie alongside the arrow either.
        let mut beside = start;
        beside.min[cross] = beside.min[cross].min(arrow.tail[cross].min(arrow.head[cross]) - SIDE_REACH);
        beside.max[cross] = beside.max[cross].max(arrow.tail[cross].max(arrow.head[cross]) + SIDE_REACH);
        let mut order: Vec<usize> =
            (0..blocks.len()).filter(|&n| n != anchor && rooms[n].as_ref().is_some_and(beyond)).collect();
        order.sort_by(|&a, &b| near(&rooms[a].unwrap()).total_cmp(&near(&rooms[b].unwrap())));
        let mut placed = vec![anchor];
        for n in order {
            let room = rooms[n].unwrap();
            let mut by = 0.0_f32;
            // One that is pushed off the last can come to lie on another placed before.
            for _ in 0..=placed.len() {
                let was = by;
                for &p in &placed {
                    if !(stirred[n] || stirred[p] || by > 0.0) {
                        continue;
                    }
                    let other = if p == anchor { beside } else { rooms[p].unwrap() };
                    let now = room.translate(u.map(|u| u * by));
                    let level = now.min[cross] < other.max[cross] && other.min[cross] < now.max[cross];
                    // How far to go to be past the other on an axis, with the space between.
                    let past = |k: usize, gap: f32| {
                        let short = (end(&other, k, true) - end(&now, k, false)) * u[k].signum() + gap;
                        (short, if u[k].abs() > 1e-3 { short / u[k].abs() } else { f32::INFINITY })
                    };
                    let (short, along) = past(main, GAP);
                    // Only what overlaps, or all but touches.
                    if level && short > if by > 0.0 { 1e-3 } else { GAP / 2.0 } {
                        by += along.min(past(cross, GAP).1);
                    }
                }
                if by == was {
                    break;
                }
            }
            let mut room = room;
            if by > 0.0 {
                let d = u.map(|u| u * by);
                self.move_block(&blocks[n], d);
                room = room.translate(d);
                stirred[n] = true;
            }
            rooms[n] = Some(room);
            placed.push(n);
        }
    }
}

/// See [`Molecule::blocks`].
struct Block {
    atoms: Vec<u32>,
    objects: Vec<u32>,
    arrow: Option<super::PageArrow>,
}
