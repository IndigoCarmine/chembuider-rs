//! Structures turned in 3D: the depth ([`Atom::z`](super::Atom::z)) of their atoms, and turning
//! atoms about a centre in space.
//!
//! A drawing stays a drawing: every atom is drawn at its [`pos`](super::Atom::pos), which is
//! where its point in space projects straight onto the page (ChemDraw's convention for a
//! structure turned with its 3D rotation tool, whose nodes carry both `p` and `xyz` with the
//! same x and y). The depth is what lets the structure be turned on: here
//! ([`Molecule::rotate_atoms_3d`]), and in ChemDraw after a save, as the node's `xyz`.
//!
//! An atom drawn flat beside a turned structure (a bond drawn onto it) has no depth of its own;
//! where one is needed it takes the mean depth of its neighbours that have one, else the mean
//! depth of its structure ([`Molecule::depths`]). A structure no atom of which has a depth has
//! none: it is turned from the page's plane (z = 0) and written without `xyz`.

use super::Molecule;
use std::collections::HashMap;

/// A rotation in space: a 3×3 matrix, rows first, applied to column vectors `(x, y, z)` with x
/// to the right, y down (as on the page) and z into the page.
pub type Rotation3 = [[f32; 3]; 3];

/// The rotation that turns nothing.
pub const IDENTITY: Rotation3 = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

/// The rotation by `angle` radians about `axis` (any length; right-handed in x right, y down, z
/// into the page). A zero or non-finite axis or angle turns nothing.
pub fn axis_angle(axis: [f32; 3], angle: f32) -> Rotation3 {
    let len = (axis[0] * axis[0] + axis[1] * axis[1] + axis[2] * axis[2]).sqrt();
    if !(len.is_finite() && len > 0.0 && angle.is_finite()) {
        return IDENTITY;
    }
    let [x, y, z] = [axis[0] / len, axis[1] / len, axis[2] / len];
    let (s, c) = angle.sin_cos();
    let t = 1.0 - c;
    [
        [t * x * x + c, t * x * y - s * z, t * x * z + s * y],
        [t * x * y + s * z, t * y * y + c, t * y * z - s * x],
        [t * x * z - s * y, t * y * z + s * x, t * z * z + c],
    ]
}

/// `a` after `b`: the rotation that turns by `b`, then by `a`.
pub fn compose(a: &Rotation3, b: &Rotation3) -> Rotation3 {
    let mut out = [[0.0; 3]; 3];
    for (i, row) in out.iter_mut().enumerate() {
        for (j, cell) in row.iter_mut().enumerate() {
            *cell = (0..3).map(|k| a[i][k] * b[k][j]).sum();
        }
    }
    out
}

/// `r` applied to `v`.
pub fn apply(r: &Rotation3, v: [f32; 3]) -> [f32; 3] {
    [0, 1, 2].map(|i| r[i][0] * v[0] + r[i][1] * v[1] + r[i][2] * v[2])
}

/// The rotation a trackball drag gives: a drag of `dx`, `dy` (screen pixels, y down) turns the
/// near side of what is dragged along with the pointer, about the screen's vertical axis for
/// `dx` and its horizontal axis for `dy`, by `radians_per_pixel` for each pixel dragged.
pub fn trackball(dx: f32, dy: f32, radians_per_pixel: f32) -> Rotation3 {
    let distance = (dx * dx + dy * dy).sqrt();
    if !(distance.is_finite() && distance > 0.0) {
        return IDENTITY;
    }
    // The near side (z < 0) moves along (dx, dy): the axis lies in the page, square to the
    // drag; turning about (dy, -dx, 0) by a positive angle carries (0, 0, -1) towards (dx, dy).
    axis_angle([dy, -dx, 0.0], distance * radians_per_pixel)
}

impl Molecule {
    /// Whether any atom has a depth ([`Atom::z`](super::Atom::z)): the drawing has a structure
    /// turned in 3D.
    pub fn has_depth(&self) -> bool {
        self.atoms.iter().any(|a| a.z.is_some())
    }

    /// The depth of every atom of a structure that has depths (one at least of its atoms has
    /// [`z`](super::Atom::z)): its own, or for an atom without one the mean depth of its
    /// neighbours that have one, else the mean depth of the structure's atoms that have one.
    /// Atoms of a structure without depths are not in the map. Computed, never stored: an atom
    /// keeps `None` until it is turned.
    pub fn depths(&self) -> HashMap<u32, f32> {
        let mut out = HashMap::new();
        if !self.has_depth() {
            return out;
        }
        let own: HashMap<u32, f32> = self
            .atoms
            .iter()
            .filter_map(|a| Some((a.id, a.z?)))
            .collect();
        let mut adjacent: HashMap<u32, Vec<u32>> = HashMap::new();
        for b in &self.bonds {
            adjacent.entry(b.begin).or_default().push(b.end);
            adjacent.entry(b.end).or_default().push(b.begin);
        }
        let mean = |zs: &mut dyn Iterator<Item = f32>| {
            let (sum, n) = zs.fold((0.0_f64, 0usize), |(s, n), z| (s + z as f64, n + 1));
            (n > 0).then(|| (sum / n as f64) as f32)
        };
        for structure in self.structures() {
            let Some(structure_mean) =
                mean(&mut structure.iter().filter_map(|id| own.get(id).copied()))
            else {
                continue;
            };
            for &id in &structure {
                let z = own.get(&id).copied().unwrap_or_else(|| {
                    let mut neighbours = adjacent
                        .get(&id)
                        .into_iter()
                        .flatten()
                        .filter_map(|n| own.get(n).copied());
                    mean(&mut neighbours).unwrap_or(structure_mean)
                });
                out.insert(id, z);
            }
        }
        out
    }

    /// The points in space of the atoms `ids` (those that exist, in order): each atom's
    /// [`pos`](super::Atom::pos) with its depth from [`depths`](Self::depths), or 0 in a
    /// structure without depths.
    pub fn points_3d(&self, ids: &[u32]) -> Vec<(u32, [f32; 3])> {
        let depths = self.depths();
        ids.iter()
            .filter_map(|&id| {
                let a = self.atom_by_id(id)?;
                Some((
                    id,
                    [a.pos[0], a.pos[1], depths.get(&id).copied().unwrap_or(0.0)],
                ))
            })
            .collect()
    }

    /// Turn the atoms `ids` in space by `rotation` about their centroid (in x, y and z), as
    /// ChemDraw's 3D rotation tool does: each atom's [`pos`](super::Atom::pos) becomes the x and
    /// y of where it goes, and its [`z`](super::Atom::z) the depth. An atom without a depth
    /// starts from the one [`depths`](Self::depths) gives it (0 in a structure without any).
    /// Bonds, their wedges and everything else are left as they are. Returns whether there was
    /// an atom to turn.
    pub fn rotate_atoms_3d(&mut self, ids: &[u32], rotation: &Rotation3) -> bool {
        let points = self.points_3d(ids);
        let Some(center) = centroid(&points) else {
            return false;
        };
        self.place_turned(&points, center, rotation);
        true
    }

    /// Put each of `points` (an atom and where it was in space) where `rotation` about `center`
    /// takes it.
    pub(crate) fn place_turned(
        &mut self,
        points: &[(u32, [f32; 3])],
        center: [f32; 3],
        rotation: &Rotation3,
    ) {
        for &(id, p) in points {
            let d = apply(
                rotation,
                [p[0] - center[0], p[1] - center[1], p[2] - center[2]],
            );
            if let Some(atom) = self.atom_by_id_mut(id) {
                atom.pos = [center[0] + d[0], center[1] + d[1]];
                atom.z = Some(center[2] + d[2]);
            }
        }
    }
}

/// The centroid of `points`, or `None` when there are none.
pub(crate) fn centroid(points: &[(u32, [f32; 3])]) -> Option<[f32; 3]> {
    if points.is_empty() {
        return None;
    }
    let n = points.len() as f32;
    let sum = points.iter().fold([0.0_f32; 3], |s, (_, p)| {
        [s[0] + p[0], s[1] + p[1], s[2] + p[2]]
    });
    Some(sum.map(|v| v / n))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::molecule::BondOrder;

    fn dist(a: [f32; 3], b: [f32; 3]) -> f32 {
        ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
    }

    #[test]
    fn axis_angle_turns_x_to_y_about_z() {
        let r = axis_angle([0.0, 0.0, 1.0], std::f32::consts::FRAC_PI_2);
        let v = apply(&r, [1.0, 0.0, 0.0]);
        assert!(dist(v, [0.0, 1.0, 0.0]) < 1e-6, "{v:?}");
        assert_eq!(axis_angle([0.0; 3], 1.0), IDENTITY);
    }

    #[test]
    fn trackball_carries_the_near_side_with_the_pointer() {
        let r = trackball(10.0, 0.0, 0.01);
        let near = apply(&r, [0.0, 0.0, -1.0]);
        assert!(near[0] > 0.0 && near[1].abs() < 1e-6, "{near:?}");
        let r = trackball(0.0, 10.0, 0.01);
        let near = apply(&r, [0.0, 0.0, -1.0]);
        assert!(near[1] > 0.0 && near[0].abs() < 1e-6, "{near:?}");
        assert_eq!(trackball(0.0, 0.0, 0.01), IDENTITY);
    }

    #[test]
    fn depths_fill_atoms_without_one_from_neighbours_then_the_structure() {
        let mut mol = Molecule::default();
        let a = mol.add_atom("C".into(), [0.0, 0.0], 0);
        let b = mol.add_atom("C".into(), [1.5, 0.0], 0);
        let c = mol.add_atom("C".into(), [3.0, 0.0], 0);
        let d = mol.add_atom("C".into(), [4.5, 0.0], 0);
        let lone = mol.add_atom("C".into(), [9.0, 9.0], 0);
        mol.add_bond(a, b, BondOrder::Single);
        mol.add_bond(b, c, BondOrder::Single);
        mol.add_bond(c, d, BondOrder::Single);
        assert!(mol.depths().is_empty());
        mol.atom_by_id_mut(a).unwrap().z = Some(1.0);
        mol.atom_by_id_mut(c).unwrap().z = Some(3.0);
        let depths = mol.depths();
        assert_eq!(depths[&a], 1.0);
        assert_eq!(depths[&b], 2.0, "the mean of its two neighbours");
        assert_eq!(depths[&d], 3.0, "its one neighbour with a depth");
        assert!(
            !depths.contains_key(&lone),
            "a structure without depths has none"
        );
        // An atom none of whose neighbours has a depth takes the structure's mean.
        let e = mol.add_atom("C".into(), [6.0, 0.0], 0);
        mol.add_bond(d, e, BondOrder::Single);
        assert_eq!(mol.depths()[&e], 2.0);
    }

    #[test]
    fn rotating_keeps_lengths_and_projects_onto_pos() {
        let mut mol = Molecule::default();
        let a = mol.add_atom("C".into(), [0.0, 0.0], 0);
        let b = mol.add_atom("C".into(), [1.5, 0.0], 0);
        let c = mol.add_atom("C".into(), [2.25, 1.3], 0);
        mol.add_bond(a, b, BondOrder::Single);
        mol.add_bond(b, c, BondOrder::Single);
        let before = mol.points_3d(&[a, b, c]);
        let r = axis_angle([0.3, 1.0, 0.2], 0.7);
        assert!(mol.rotate_atoms_3d(&[a, b, c], &r));
        let after = mol.points_3d(&[a, b, c]);
        for (i, j) in [(0, 1), (1, 2), (0, 2)] {
            let (l0, l1) = (dist(before[i].1, before[j].1), dist(after[i].1, after[j].1));
            assert!((l0 - l1).abs() < 1e-5, "{l0} vs {l1}");
        }
        // The centroid stays put, and each atom's pos is the x and y of its point.
        let (c0, c1) = (centroid(&before).unwrap(), centroid(&after).unwrap());
        assert!(dist(c0, c1) < 1e-5);
        for (id, p) in after {
            let atom = mol.atom_by_id(id).unwrap();
            assert_eq!(atom.pos, [p[0], p[1]]);
            assert_eq!(atom.z, Some(p[2]));
        }
        assert!(!mol.rotate_atoms_3d(&[], &r));
    }
}
