//! A part of a drawing as a drawing of its own, and one drawing put into another: what copy and
//! paste are made of. Both carry everything a [`Molecule`] says of its atoms, bonds and page
//! objects, and how the ChemDraw document they were read from draws them.

use super::curly::{self, CurlyEnd};
use super::page::PageObject;
use super::{Atom, Bond, LayoutCell, LayoutFrame, Molecule, cdx_look};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// What [`Molecule::insert`] added, but for the layout frames.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Inserted {
    /// The new atoms, by their ids in the drawing they came from.
    pub atoms: HashMap<u32, u32>,
    /// The new page objects, in the same way.
    pub objects: HashMap<u32, u32>,
}

impl Molecule {
    /// The part of the drawing made of `atoms`, with the bonds, ring fills, brackets and curly
    /// arrows that stand on them alone, and the page objects `objects`. Ids stay as they are. A
    /// part of a structure keeps the shadow the structure casts. A layout frame is in the part with
    /// everything it lays out. The shapes on a ChemDraw page cannot be chosen and are in no part.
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
                t.arrow = t.arrow.filter(|a| kept.contains(a));
                for e in t.reactants.iter_mut().chain(&mut t.products) {
                    e.atom = e.atom.filter(|a| atoms.contains(a));
                }
            }
        }
        part.layouts.retain(|f| {
            let mut cells = f.cells.iter();
            cells.all(|c| c.atoms.iter().all(|a| atoms.contains(a)) && c.objects.iter().all(|o| kept.contains(o)))
        });
        let bonds: HashSet<u32> = part.bonds.iter().map(|b| b.id).collect();
        part.chemdraw.retain(&atoms, &bonds);
        if let Some(look) = &mut part.look {
            let look = Arc::make_mut(&mut look.0);
            look.retain(&atoms, &bonds);
            look.retain_objects(&kept);
        }
        part
    }

    /// Put `other` into this drawing, moved by `delta`, under new ids. An empty drawing without
    /// shapes takes on how the ChemDraw document `other` came from draws; one with something in
    /// it stays as it is drawn, and what is put in is drawn like it.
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
                    t.arrow = t.arrow.and_then(|id| objects.get(&id).copied());
                    for e in t.reactants.iter_mut().chain(&mut t.products) {
                        e.atom = e.atom.and_then(|id| atoms.get(&id).copied());
                        e.fragment = None;
                    }
                }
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

        for frame in &other.layouts {
            let of = |ids: &[u32], new: &HashMap<u32, u32>| ids.iter().filter_map(|id| new.get(id).copied()).collect();
            let cells = frame
                .cells
                .iter()
                .map(|c| LayoutCell { atoms: of(&c.atoms, &atoms), objects: of(&c.objects, &objects) });
            let cells: Vec<LayoutCell> = cells.filter(|c| !c.is_empty()).collect();
            if !cells.is_empty() {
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
        Inserted { atoms, objects }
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
