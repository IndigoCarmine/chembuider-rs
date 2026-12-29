//! One bond of a structure made exactly level or upright by turning the whole structure.
//!
//! A clean-up computes a layout with no thought for how it lies on the page. Which bond is to be
//! straight is chosen from the drawing as it was before ([`plan_turns`]), and what is computed is
//! then turned as a rigid whole, by the smaller way round, about the structure's middle
//! ([`Turn::apply`]).

use std::collections::HashSet;
use std::f32::consts::{FRAC_PI_2, PI};

use serde::{Deserialize, Serialize};

use super::reaction_cleanup::Bounds;
use super::{Molecule, PageObject, depict};

/// Which bond of each structure a clean-up makes straight.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum Straighten {
    /// The one that stood nearest to upright becomes upright.
    Upright,
    /// None: the structure stays as it is computed.
    Off,
    /// The one that lay nearest to level becomes level. What a later version saves and this one does
    /// not know reads as this too.
    // Last, as `#[serde(other)]` requires.
    #[default]
    #[serde(other)]
    Level,
}

/// The way a straight bond runs.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Way {
    Level,
    Upright,
}

/// Bonds this near to equally straight (radians, a hundredth of a degree) are taken for equally so,
/// and the one drawn first is chosen: less than anyone sees, more than coordinates are rounded by,
/// so that a structure cleaned up already keeps its bond.
const TIE: f32 = 2e-4;

/// How a structure is to be turned: so that `bond` runs `way`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Turn {
    atoms: Vec<u32>,
    bond: [u32; 2],
    way: Way,
}

/// The angle of the bond from `a` to `b`, `None` when they are at one place or not there.
fn direction(mol: &Molecule, [a, b]: [u32; 2]) -> Option<f32> {
    let (p, q) = (mol.atom_by_id(a)?.pos, mol.atom_by_id(b)?.pos);
    let d = [q[0] - p[0], q[1] - p[1]];
    (d[0].hypot(d[1]) > 1e-4).then(|| d[1].atan2(d[0]))
}

/// The smallest turn that makes a line at `angle` run `way`: at most a quarter, either way round.
fn turn_to(angle: f32, way: Way) -> f32 {
    let meant = match way {
        Way::Level => 0.0,
        Way::Upright => FRAC_PI_2,
    };
    let off = angle - meant;
    (off / PI).round() * PI - off
}

/// How each of `structures` of `mol`, the drawing before it is cleaned up, is to be turned after.
pub(crate) fn plan_turns(mol: &Molecule, structures: &[Vec<u32>], straighten: Straighten) -> Vec<Turn> {
    let way = match straighten {
        Straighten::Level => Way::Level,
        Straighten::Upright => Way::Upright,
        Straighten::Off => return Vec::new(),
    };
    let hidden: HashSet<u32> =
        mol.atoms.iter().filter(|a| a.group_h && depict::is_folded_h(mol, a.id)).map(|a| a.id).collect();
    let turn = |atoms: &Vec<u32>| {
        let own: HashSet<u32> = atoms.iter().copied().collect();
        let drawn = mol.bonds.iter().map(|b| [b.begin, b.end]).filter(|b| {
            own.contains(&b[0]) && own.contains(&b[1]) && !hidden.contains(&b[0]) && !hidden.contains(&b[1])
        });
        let off: Vec<([u32; 2], f32)> =
            drawn.filter_map(|b| Some((b, turn_to(direction(mol, b)?, way).abs()))).collect();
        let least = off.iter().map(|b| b.1).fold(f32::INFINITY, f32::min);
        let bond = off.into_iter().find(|b| b.1 <= least + TIE)?.0;
        Some(Turn { atoms: atoms.clone(), bond, way })
    };
    structures.iter().filter_map(turn).collect()
}

/// How the structure that bond `bond` of `mol` is in is to be turned: that bond level or upright,
/// whichever it is nearer to now.
pub(crate) fn plan_turn_of_bond(mol: &Molecule, bond: u32) -> Option<Turn> {
    let b = mol.bond_by_id(bond)?;
    let ends = [b.begin, b.end];
    let angle = direction(mol, ends)?;
    let level = turn_to(angle, Way::Level).abs() <= turn_to(angle, Way::Upright).abs() + TIE;
    Some(Turn { atoms: mol.connected_atoms(b.begin), bond: ends, way: if level { Way::Level } else { Way::Upright } })
}

impl Turn {
    /// Whether it is for the structure `atoms`.
    pub(crate) fn is_of(&self, atoms: &[u32]) -> bool {
        atoms.contains(&self.bond[0])
    }

    pub(crate) fn atoms(&self) -> &[u32] {
        &self.atoms
    }

    /// Turn the structure's atoms in `mol`. Returns the turn made: about where, and by how much.
    pub(crate) fn apply(&self, mol: &mut Molecule) -> Option<([f32; 2], f32)> {
        let angle = turn_to(direction(mol, self.bond)?, self.way);
        let pivot = mol.turn_atoms(&self.atoms, angle)?;
        Some((pivot, angle))
    }
}

impl Molecule {
    /// Turn `atoms` by `angle` (clockwise on the page) about their middle, which is returned. Only
    /// positions change: a wedge keeps its narrow end, and a bracket, a ring's fill and a curly
    /// arrow stand where the atoms are.
    pub(crate) fn turn_atoms(&mut self, atoms: &[u32], angle: f32) -> Option<[f32; 2]> {
        let own: HashSet<u32> = atoms.iter().copied().collect();
        let places: Vec<[f32; 2]> = self.atoms.iter().filter(|a| own.contains(&a.id)).map(|a| a.pos).collect();
        if places.is_empty() {
            return None;
        }
        let pivot = [0, 1].map(|k| places.iter().map(|p| p[k]).sum::<f32>() / places.len() as f32);
        if angle != 0.0 {
            let (sin, cos) = angle.sin_cos();
            for atom in self.atoms.iter_mut().filter(|a| own.contains(&a.id)) {
                let (dx, dy) = (atom.pos[0] - pivot[0], atom.pos[1] - pivot[1]);
                atom.pos = [pivot[0] + dx * cos - dy * sin, pivot[1] + dx * sin + dy * cos];
            }
        }
        Some(pivot)
    }

    /// The page objects that turn with the structure `atoms` besides those that stand on its atoms
    /// anyway: the curly arrows on it alone (for ends drawn free) and the symbols and orbitals
    /// beside it.
    pub(crate) fn turns_with(&self, atoms: &[u32]) -> Vec<u32> {
        /// How far outside its atoms a lone pair or an orbital may be.
        const BESIDE: f32 = 1.5;
        let own: HashSet<u32> = atoms.iter().copied().collect();
        let Some(room) = Bounds::around(self.atoms.iter().filter(|a| own.contains(&a.id)).map(|a| a.pos)) else {
            return Vec::new();
        };
        let near = |p: &[f32; 2]| (0..2).all(|k| p[k] >= room.min[k] - BESIDE && p[k] <= room.max[k] + BESIDE);
        let turns = |o: &&PageObject| match o {
            PageObject::Curly(c) => {
                let on = c.atoms(self);
                !on.is_empty() && on.iter().all(|a| own.contains(a))
            }
            PageObject::Shape(s) => s.is_symbol_or_orbital() && s.key_points().iter().all(near),
            _ => false,
        };
        self.objects.iter().filter(turns).map(PageObject::id).collect()
    }

    /// Turn page objects `ids` by `angle` about `pivot`.
    pub(crate) fn turn_objects(&mut self, ids: &[u32], pivot: [f32; 2], angle: f32) {
        for o in self.objects.iter_mut().filter(|o| ids.contains(&o.id())) {
            o.rotate_about(pivot, angle);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::molecule::BondOrder;
    use crate::molecule::fragment::Fragment;

    fn degrees(mol: &Molecule, bond: [u32; 2]) -> f32 {
        direction(mol, bond).unwrap().to_degrees()
    }

    #[test]
    fn a_turn_is_the_smaller_way_round() {
        for (angle, level, upright) in
            [(0.0, 0.0, 90.0), (30.0, -30.0, 60.0), (-100.0, -80.0, 10.0), (170.0, 10.0, -80.0)]
        {
            let turn = |way| turn_to(f32::to_radians(angle), way).to_degrees();
            assert!((turn(Way::Level) - level).abs() < 1e-3, "{angle}: {}", turn(Way::Level));
            assert!((turn(Way::Upright).abs() - f32::abs(upright)).abs() < 1e-3, "{angle}: {}", turn(Way::Upright));
        }
    }

    /// The bond is chosen in the drawing before, and made straight in the one after, though another
    /// is nearer to level there.
    #[test]
    fn the_bond_is_the_one_from_before() {
        let mut mol = Molecule::default();
        let ids: Vec<u32> = [[0.0, 0.0], [1.5, 0.3], [2.0, 1.7]].map(|p| mol.add_atom("C".into(), p, 0)).to_vec();
        mol.add_bond(ids[1], ids[2], BondOrder::Single);
        mol.add_bond(ids[0], ids[1], BondOrder::Single);
        let turns = plan_turns(&mol, &mol.structures(), Straighten::Level);
        let mut after = mol.clone();
        for (id, p) in ids.iter().zip([[0.0, 0.0], [1.0, 1.2], [2.5, 1.3]]) {
            after.atom_by_id_mut(*id).unwrap().pos = p;
        }
        turns[0].apply(&mut after);
        assert!(degrees(&after, [ids[0], ids[1]]).abs() < 1e-3);
        assert!(degrees(&after, [ids[1], ids[2]]).abs() > 30.0);
        let turns = plan_turns(&mol, &mol.structures(), Straighten::Upright);
        turns[0].apply(&mut after);
        assert!((degrees(&after, [ids[1], ids[2]]).abs() - 90.0).abs() < 1e-3);
        assert!(plan_turns(&mol, &mol.structures(), Straighten::Off).is_empty());
    }

    /// Of equally level bonds the one drawn first, whatever their last digits say.
    #[test]
    fn a_tie_goes_to_the_bond_drawn_first() {
        let mut mol = Molecule::default();
        let first = mol.add_atom("C".into(), [90.0, 70.0], 0);
        mol.insert_fragment(&Fragment::benzene(), first, 0.0, false);
        let chosen = plan_turns(&mol, &mol.structures(), Straighten::Level)[0].bond;
        for (k, by) in [(0, 1e-5), (1, -1e-5), (3, 2e-5), (4, -2e-5)] {
            let mut noisy = mol.clone();
            noisy.atoms[k].pos[1] += by;
            assert_eq!(plan_turns(&noisy, &noisy.structures(), Straighten::Level)[0].bond, chosen, "{k}");
        }
        assert_eq!(chosen, [mol.bonds[0].begin, mol.bonds[0].end]);
    }
}
