//! A part of a drawing as a drawing of its own, and one drawing put into another: what copy and
//! paste are made of. Both carry everything a [`Molecule`] says of its atoms, bonds and page
//! objects, and how the ChemDraw document they were read from draws them.

use super::curly::{self, CurlyEnd};
use super::page::{PageObject, ReactionTable};
use super::{Atom, Bond, CompoundNotice, LayoutCell, LayoutFrame, Molecule, OnArrow, cdx_look};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// What [`Molecule::insert`] added, but for the layout frames.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Inserted {
    /// The new atoms, by their ids in the drawing they came from.
    pub atoms: HashMap<u32, u32>,
    /// The new page objects, in the same way.
    pub objects: HashMap<u32, u32>,
    /// What there is to tell of the compounds it brought.
    pub notices: Vec<CompoundNotice>,
}

impl Molecule {
    /// The part of the drawing made of `atoms`, with the bonds, ring fills, brackets and curly
    /// arrows that stand on them alone, and the page objects `objects`. Ids stay as they are. A
    /// part of a structure keeps the shadow the structure casts. A layout frame is in the part with
    /// everything it lays out, and what is on an arrow stays on it when both are in the part. A label
    /// takes along what it stands for.
    pub fn part(&self, atoms: &HashSet<u32>, objects: &HashSet<u32>) -> Molecule {
        let mut part = self.clone();
        part.shapes = None;
        let shadows: HashMap<u32, super::Shadow> = self
            .structure_shadows()
            .into_iter()
            .flat_map(|(ids, shadow)| ids.into_iter().map(move |a| (a, shadow)))
            .collect();
        part.atoms.retain(|a| atoms.contains(&a.id));
        for a in &mut part.atoms {
            a.shadow = shadows.get(&a.id).copied();
        }
        let atoms: HashSet<u32> = part.atoms.iter().map(|a| a.id).collect();
        part.bonds.retain(|b| atoms.contains(&b.begin) && atoms.contains(&b.end));
        part.ring_fills.retain(|f| f.atoms.iter().all(|a| atoms.contains(a)));
        part.press_leftovers.retain(|a| atoms.contains(a));
        part.objects.retain(|o| match o {
            PageObject::Bracket(b) => !b.atoms.is_empty() && b.atoms.iter().all(|a| atoms.contains(a)),
            PageObject::Curly(c) => {
                let on = c.atoms(self);
                on.iter().all(|a| atoms.contains(a)) && (!on.is_empty() || objects.contains(&c.id))
            }
            _ => objects.contains(&o.id()),
        });
        let kept: HashSet<u32> = part.objects.iter().map(PageObject::id).collect();
        for o in &mut part.objects {
            if let PageObject::Table(t) = o {
                t.arrow = t.arrow.filter(|a| kept.contains(a) || *a == ReactionTable::ARROW_GONE);
                for e in t.reactants.iter_mut().chain(&mut t.products) {
                    e.atom = e.atom.filter(|a| atoms.contains(a));
                }
            }
        }
        part.layouts.retain(|f| {
            let mut cells = f.cells.iter();
            cells.all(|c| c.atoms.iter().all(|a| atoms.contains(a)) && c.objects.iter().all(|o| kept.contains(o)))
        });
        part.on_arrows.retain(|on| {
            let what = &on.what;
            let whole = what.atoms.iter().all(|a| atoms.contains(a)) && what.objects.iter().all(|o| kept.contains(o));
            kept.contains(&on.arrow) && whole
        });
        part.compounds = self.compounds_in(&part.atoms, &kept);
        let bonds: HashSet<u32> = part.bonds.iter().map(|b| b.id).collect();
        part.chemdraw.retain(&atoms, &bonds);
        if let Some(look) = &mut part.look {
            let look = Arc::make_mut(&mut look.0);
            look.retain(&atoms, &bonds);
            look.retain_objects(&kept);
        }
        part
    }

    /// The [`part`](Self::part) of each of `cells` as a drawing by itself, away from where it is
    /// on the page: its structure alone (without the captions), or the page objects in it when it
    /// has none. With each, the point of the page its origin is at (its first atom). Two of them
    /// are equal, but for the rounding of positions, when they look the same.
    pub(crate) fn cells_alone(&self, cells: &[LayoutCell]) -> Vec<(Molecule, [f32; 2])> {
        // Everything is dealt out once, as `part` goes through all of the drawing it is given.
        let mut of: HashMap<u32, usize> = HashMap::new();
        for (k, cell) in cells.iter().enumerate() {
            let own = if cell.atoms.is_empty() { &cell.objects } else { &cell.atoms };
            of.extend(own.iter().map(|&id| (id, k)));
        }
        let all = |ids: &[u32]| {
            let first = of.get(ids.first()?)?;
            ids.iter().all(|id| of.get(id) == Some(first)).then_some(*first)
        };
        let mut alone: Vec<Molecule> = cells
            .iter()
            .map(|_| Molecule {
                chemdraw: self.chemdraw.clone(),
                look: self.look.clone(),
                compounds: self.compounds.clone(),
                ..Default::default()
            })
            .collect();
        for a in &self.atoms {
            if let Some(&k) = of.get(&a.id) {
                alone[k].atoms.push(a.clone());
            }
        }
        for b in &self.bonds {
            if let Some(k) = all(&[b.begin, b.end]) {
                alone[k].bonds.push(b.clone());
            }
        }
        for f in &self.ring_fills {
            if let Some(k) = all(&f.atoms) {
                alone[k].ring_fills.push(f.clone());
            }
        }
        for o in &self.objects {
            let cell = match o {
                PageObject::Bracket(b) => all(&b.atoms),
                PageObject::Curly(c) if !c.atoms(self).is_empty() => all(&c.atoms(self)),
                _ => of.get(&o.id()).copied(),
            };
            if let Some(k) = cell {
                alone[k].objects.push(o.clone());
            }
        }
        alone
            .into_iter()
            .map(|dealt| {
                let atoms = dealt.atoms.iter().map(|a| a.id).collect();
                let mut part = dealt.part(&atoms, &dealt.objects.iter().map(PageObject::id).collect());
                if let Some(look) = &mut part.look
                    && !(look.brackets.is_empty() && look.placed.is_empty())
                {
                    // Where the document had its brackets on the page.
                    let look = Arc::make_mut(&mut look.0);
                    look.brackets.clear();
                    look.placed.clear();
                }
                let first = part.atoms.first().map(|a| a.pos);
                let origin = first.or_else(|| part.objects.iter().find_map(|o| o.key_points().first().copied()));
                let [x, y] = origin.unwrap_or_default();
                for a in &mut part.atoms {
                    a.pos = [a.pos[0] - x, a.pos[1] - y];
                }
                part.objects.iter_mut().for_each(|o| o.translate([-x, -y]));
                (part, [x, y])
            })
            .collect()
    }

    /// Put `other` into this drawing, moved by `delta`, under new ids. An empty drawing without
    /// shapes takes on how the ChemDraw document `other` came from draws; one with something in
    /// it stays as it is drawn, and what is put in is drawn like it: what is on its arrows too has the
    /// gap of what is on the arrows here.
    pub fn insert(&mut self, other: &Molecule, delta: [f32; 2]) -> Inserted {
        let empty = self.draws_nothing();
        let moved = |p: [f32; 2]| [p[0] + delta[0], p[1] + delta[1]];
        let mut atoms = HashMap::with_capacity(other.atoms.len());
        for a in &other.atoms {
            let id = self.alloc_id();
            atoms.insert(a.id, id);
            self.atoms.push(Atom { id, pos: moved(a.pos), ..a.clone() });
        }
        let mut bonds = HashMap::with_capacity(other.bonds.len());
        for b in &other.bonds {
            let (Some(&begin), Some(&end)) = (atoms.get(&b.begin), atoms.get(&b.end)) else { continue };
            if begin == end {
                continue;
            }
            let id = self.alloc_id();
            bonds.insert(b.id, id);
            self.bonds.push(Bond { id, begin, end, ..b.clone() });
        }
        for f in &other.ring_fills {
            if let Some(ring) = f.atoms.iter().map(|a| atoms.get(a).copied()).collect::<Option<Vec<u32>>>() {
                self.ring_fills.push(super::RingFill { atoms: ring, color: f.color });
            }
        }

        // Arrows first, so the tables that name one can be pointed at its new id.
        let mut objects = HashMap::with_capacity(other.objects.len());
        let (arrows, others): (Vec<_>, Vec<_>) = other.objects.iter().partition(|o| o.as_arrow().is_some());
        for object in arrows.into_iter().chain(others) {
            // Where a curly arrow is drawn, before it moves: what its ends fall back on.
            let path = object.as_curly().and_then(|c| curly::geometry(other, c));
            let old = object.id();
            let mut object = object.clone();
            object.translate(delta);
            // The ids it had in its ChemDraw document mean nothing here.
            match &mut object {
                PageObject::Arrow(a) => a.source = None,
                PageObject::Text(t) => t.source = None,
                PageObject::Table(t) => {
                    t.source = None;
                    t.arrow = t.arrow.and_then(|id| match id {
                        ReactionTable::ARROW_GONE => Some(id),
                        id => objects.get(&id).copied(),
                    });
                    for e in t.reactants.iter_mut().chain(&mut t.products) {
                        e.atom = e.atom.and_then(|id| atoms.get(&id).copied());
                        e.fragment = None;
                    }
                }
                PageObject::Shape(s) => s.source = None,
                PageObject::Bracket(b) => {
                    b.source = None;
                    b.atoms = b.atoms.iter().filter_map(|id| atoms.get(id).copied()).collect();
                    if b.atoms.is_empty() {
                        continue;
                    }
                }
                PageObject::Curly(c) => {
                    c.source = None;
                    let atom = |id: u32| atoms.get(&id).copied();
                    let end = |e: CurlyEnd, at: Option<[f32; 2]>| {
                        let on = match e {
                            CurlyEnd::Atom(a) => atom(a).map(CurlyEnd::Atom),
                            CurlyEnd::Bond { bond, onto } => {
                                bonds.get(&bond).zip(atom(onto)).map(|(&bond, onto)| CurlyEnd::Bond { bond, onto })
                            }
                            CurlyEnd::Between(a, b) => atom(a).zip(atom(b)).map(|(a, b)| CurlyEnd::Between(a, b)),
                            CurlyEnd::Point(p) => Some(CurlyEnd::Point(p)),
                        };
                        on.unwrap_or_else(|| CurlyEnd::Point(moved(at.unwrap_or_default())))
                    };
                    c.from = end(c.from, path.as_ref().map(|p| p.tail));
                    c.to = end(c.to, path.as_ref().map(|p| p.head));
                }
            }
            objects.insert(old, self.push_object(object));
        }

        let of = |ids: &[u32], new: &HashMap<u32, u32>| ids.iter().filter_map(|id| new.get(id).copied()).collect();
        // All that is on this drawing's arrows is as far off them.
        let gap = self.placed_gap();
        for on in &other.on_arrows {
            let what = LayoutCell { atoms: of(&on.what.atoms, &atoms), objects: of(&on.what.objects, &objects) };
            if let Some(&arrow) = objects.get(&on.arrow)
                && !what.is_empty()
            {
                self.on_arrows.push(OnArrow { arrow, what, gap: gap.unwrap_or(on.gap), ..on.clone() });
            }
        }
        for frame in &other.layouts {
            let cells = frame
                .cells
                .iter()
                .map(|c| LayoutCell { atoms: of(&c.atoms, &atoms), objects: of(&c.objects, &objects) });
            let cells: Vec<LayoutCell> = cells.collect();
            if cells.iter().any(|c| !c.is_empty()) {
                let id = self.alloc_id();
                self.layouts.push(LayoutFrame { id, pos: moved(frame.pos), cells, ..frame.clone() });
            }
        }

        self.chemdraw.merge(&other.chemdraw, &atoms, &bonds);
        if let Some(from) = &other.look
            && (empty || self.look.is_some())
        {
            let ids = cdx_look::NewIds { atoms: &atoms, bonds: &bonds, objects: &objects };
            let look = self.look.get_or_insert_with(|| cdx_look::Shared(Arc::new(from.settings())));
            Arc::make_mut(&mut look.0).merge(from, &ids, delta.map(f64::from));
        }
        let notices = self.insert_compounds(other, &atoms, &objects);
        Inserted { atoms, objects, notices }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::molecule::{ArrowKind, BondOrder, BracketUsage, LineStyle};

    /// Two carbons and an O in brackets with a wide wavy bond, a ring apart from them, an arrow.
    fn drawing() -> (Molecule, [u32; 3], u32) {
        let mut m = Molecule::default();
        let a = m.add_atom("C".into(), [50.0, 40.0], 0);
        let b = m.add_atom("C".into(), [51.5, 40.0], 0);
        let o = m.add_atom("O".into(), [53.0, 40.0], 0);
        let wavy = m.add_bond(a, b, BondOrder::Single);
        m.add_bond(b, o, BondOrder::Double);
        let bond = m.bond_by_id_mut(wavy).unwrap();
        bond.width = Some(2.0);
        bond.line_style = LineStyle::Chalk;
        m.add_bracket(&[a, b].into(), BracketUsage::default()).unwrap();
        let ring: Vec<u32> = [[60.0, 40.0], [61.5, 40.0], [60.7, 41.3]].map(|p| m.add_atom("C".into(), p, 0)).to_vec();
        for k in 0..3 {
            m.add_bond(ring[k], ring[(k + 1) % 3], BondOrder::Single);
        }
        m.set_ring_fill(ring, [9, 8, 7, 255]);
        let arrow = m.add_arrow([55.0, 40.0], [58.0, 40.0], ArrowKind::Reaction);
        (m, [a, b, o], arrow)
    }

    #[test]
    fn a_part_is_what_was_chosen_and_what_stands_on_it() {
        let (m, [a, b, o], arrow) = drawing();
        let part = m.part(&[a, b, o].into(), &HashSet::new());
        assert_eq!((part.atoms.len(), part.bonds.len(), part.ring_fills.len()), (3, 2, 0));
        assert_eq!(part.brackets().count(), 1, "the brackets round two of them, and not the arrow");
        assert_eq!(part.objects.len(), 1);
        let part = m.part(&[a, o].into(), &[arrow].into());
        assert_eq!((part.atoms.len(), part.bonds.len(), part.objects.len()), (2, 0, 1));
        assert_eq!(part.objects[0].id(), arrow, "no brackets without all they enclose");
    }

    #[test]
    fn a_cell_alone_is_its_part_wherever_it_is() {
        let (m, ..) = drawing();
        let cells: Vec<LayoutCell> =
            m.structures().into_iter().map(|atoms| LayoutCell { atoms, objects: Vec::new() }).collect();
        let alone = m.cells_alone(&cells);
        for (cell, (alone, at)) in cells.iter().zip(&alone) {
            let part = m.part(&cell.atoms.iter().copied().collect(), &HashSet::new());
            assert_eq!(alone.atoms.len(), part.atoms.len());
            for (a, p) in alone.atoms.iter().zip(&part.atoms) {
                assert_eq!(*a, Atom { pos: [p.pos[0] - at[0], p.pos[1] - at[1]], ..p.clone() });
            }
            assert_eq!((&alone.bonds, &alone.ring_fills), (&part.bonds, &part.ring_fills));
            assert_eq!(alone.objects.len(), part.objects.len());
        }
        let mut far = m.clone();
        far.atoms.iter_mut().for_each(|a| a.pos = [a.pos[0] + 64.0, a.pos[1] - 32.0]);
        for ((a, _), (b, _)) in far.cells_alone(&cells).iter().zip(&alone) {
            let near = |p: &Atom, q: &Atom| (p.pos[0] - q.pos[0]).hypot(p.pos[1] - q.pos[1]) < 1e-4;
            assert!(a.atoms.iter().zip(&b.atoms).all(|(p, q)| near(p, q)));
        }
    }

    #[test]
    fn inserting_loses_nothing() {
        let (m, ..) = drawing();
        let mut into = Molecule::default();
        for _ in 0..20 {
            into.add_atom("N".into(), [0.0, 0.0], 0);
        }
        let before = into.clone();
        let new = into.insert(&m, [-50.0, -40.0]);
        assert_eq!((new.atoms.len(), new.objects.len()), (6, 2));
        // The part made of what was put in, moved back under its old ids, is the original.
        let mut back = Molecule::default();
        let part = into.part(&new.atoms.values().copied().collect(), &new.objects.values().copied().collect());
        back.insert(&part, [50.0, 40.0]);
        let mut same = Molecule::default();
        same.insert(&m, [0.0, 0.0]);
        assert_eq!(back.atoms.len(), same.atoms.len());
        for (x, y) in back.bonds.iter().zip(&same.bonds) {
            assert_eq!(x, y);
        }
        assert_eq!(back.ring_fills, same.ring_fills);
        assert_eq!(back.objects, same.objects);
        assert_eq!(into.atoms[..20], before.atoms[..], "what was there is untouched");
    }
}
