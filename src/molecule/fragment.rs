use super::{BondOrder, Molecule};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FragAtom {
    pub element: String,
    pub pos: [f32; 2],
    #[serde(default)]
    pub charge: i8,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FragBond {
    pub begin: usize,
    pub end: usize,
    pub order: BondOrder,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Fragment {
    pub name: String,
    pub atoms: Vec<FragAtom>,
    pub bonds: Vec<FragBond>,
    pub attach_idx: usize,
    /// The second attachment position: the atom the next key acts on once a key has drawn this
    /// fragment, so that keys typed one after the other build on (see [`Fragment::next_attach`]).
    /// Absent, the keys go on acting where they did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_attach_idx: Option<usize>,
}

/// Parametric fragments built in code (n-gons, chains). Every named group (OH, Boc, …) lives
/// only in `assets/fragments/*.json` and is reached through
/// [`Config::resolve_fragment`](crate::Config::resolve_fragment), which consults that list
/// first and only falls through to [`Fragment::ring`] and [`Fragment::benzene`].
impl Fragment {
    /// Regular n-membered carbocycle.
    pub fn ring(n: usize) -> Self {
        assert!(n >= 3);
        let positions = ring_positions(n);
        let atoms = positions.iter().map(|&pos| FragAtom { element: "C".into(), pos, charge: 0 }).collect();
        let bonds = (0..n).map(|k| FragBond { begin: k, end: (k + 1) % n, order: BondOrder::Single }).collect();
        Fragment { name: format!("ring{n}"), atoms, bonds, attach_idx: 0, next_attach_idx: Some(n - 1) }
    }

    /// Benzene with alternating single/double bonds.
    pub fn benzene() -> Self {
        let n = 6;
        let positions = ring_positions(n);
        let atoms = positions.iter().map(|&pos| FragAtom { element: "C".into(), pos, charge: 0 }).collect();
        let bonds = (0..n)
            .map(|k| FragBond {
                begin: k,
                end: (k + 1) % n,
                order: if k % 2 == 0 { BondOrder::Single } else { BondOrder::Double },
            })
            .collect();
        Fragment { name: "benzene".into(), atoms, bonds, attach_idx: 0, next_attach_idx: Some(n - 1) }
    }

    /// Linear chain of `n` carbons, spaced by
    /// [`DEFAULT_BOND_LENGTH`](crate::widget::DEFAULT_BOND_LENGTH). `atom[0]` is attach point at
    /// origin.
    pub fn chain(n: usize) -> Self {
        assert!(n >= 1);
        let l = crate::widget::DEFAULT_BOND_LENGTH;
        let atoms = (0..=n).map(|i| FragAtom { element: "C".into(), pos: [i as f32 * l, 0.0], charge: 0 }).collect();
        let bonds = (0..n).map(|i| FragBond { begin: i, end: i + 1, order: BondOrder::Single }).collect();
        Fragment { name: format!("chain{n}"), atoms, bonds, attach_idx: 0, next_attach_idx: Some(n) }
    }

    /// Zigzag chain of `n` carbons (alternating ±60° from main axis), at
    /// [`DEFAULT_BOND_LENGTH`](crate::widget::DEFAULT_BOND_LENGTH) per bond.
    pub fn zigzag(n: usize) -> Self {
        assert!(n >= 1);
        let l = crate::widget::DEFAULT_BOND_LENGTH;
        let angle_step = std::f32::consts::PI / 3.0; // 60°
        let mut atoms: Vec<FragAtom> = vec![FragAtom { element: "C".into(), pos: [0.0, 0.0], charge: 0 }];
        let mut x = 0.0_f32;
        let mut y = 0.0_f32;
        for i in 0..n {
            let dy = if i % 2 == 0 { angle_step.sin() } else { -angle_step.sin() };
            x += angle_step.cos() * l;
            y += dy * l;
            atoms.push(FragAtom { element: "C".into(), pos: [x, y], charge: 0 });
        }
        let bonds = (0..n).map(|i| FragBond { begin: i, end: i + 1, order: BondOrder::Single }).collect();
        Fragment { name: format!("zigzag{n}"), atoms, bonds, attach_idx: 0, next_attach_idx: Some(n) }
    }
}

// --- JSON I/O and Molecule interop ---

impl Fragment {
    /// Check that every index points at one of the atoms: at least one atom, `attach_idx` in
    /// range, each bond joining two distinct existing atoms.
    ///
    /// Fragment JSON is user-editable and placing code indexes `atoms` directly, so this is
    /// checked once where JSON is read; a loaded fragment is safe to index.
    pub fn validate(&self) -> Result<(), String> {
        let n = self.atoms.len();
        if n == 0 {
            return Err("fragment has no atoms".into());
        }
        if self.attach_idx >= n {
            return Err(format!("attach_idx {} is out of range for {n} atoms", self.attach_idx));
        }
        for (k, b) in self.bonds.iter().enumerate() {
            if b.begin >= n || b.end >= n {
                return Err(format!(
                    "bond {k} ({} -> {}) refers to an atom out of range for {n} atoms",
                    b.begin, b.end
                ));
            }
            if b.begin == b.end {
                return Err(format!("bond {k} joins atom {} to itself", b.begin));
            }
        }
        Ok(())
    }

    /// The second attachment position ([`next_attach_idx`](Self::next_attach_idx)), if it is one of
    /// the atoms. An index that is not is as good as none, unlike a wrong
    /// [`attach_idx`](Self::attach_idx), which makes the fragment unusable.
    pub fn next_attach(&self) -> Option<usize> {
        self.next_attach_idx.filter(|&i| i < self.atoms.len())
    }

    /// Check that the user-supplied `name` is safe as `fragments/<name>.json` on every platform,
    /// so the file lands inside `fragments/` and nowhere else.
    ///
    /// Refused: empty; `/`, `\`, `:` (Windows drive or stream) and `..`; control characters; a
    /// trailing `.` or whitespace (Windows drops them); Windows device names (`CON`, `NUL`,
    /// `COM1`–`COM9`, `COM¹`–`COM³`, `LPT…`, `CONIN$`, …) in any case, also with an extension
    /// (`NUL.x`) or trailing spaces before it (`CON .x`).
    ///
    /// Every writer of `fragments/<name>.json` calls this first; loading skips failing names.
    pub fn validate_name(name: &str) -> Result<(), String> {
        if name.is_empty() {
            return Err("fragment name is empty".into());
        }
        if let Some(c) = name.chars().find(|&c| matches!(c, '/' | '\\' | ':') || c.is_control()) {
            return Err(format!("fragment name {name:?} contains {c:?}, which is not allowed in a file name"));
        }
        if name.contains("..") {
            return Err(format!("fragment name {name:?} contains \"..\""));
        }
        if name.ends_with(|c: char| c == '.' || c.is_whitespace()) {
            return Err(format!("fragment name {name:?} ends with a dot or whitespace"));
        }
        let device = name.split('.').next().unwrap_or(name).trim_end().to_ascii_uppercase();
        // Windows also reserves COM¹–COM³ / LPT¹–LPT³ (superscript digits).
        let numbered = |prefix: &str| {
            device
                .strip_prefix(prefix)
                .is_some_and(|d| matches!(d, "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"))
        };
        if matches!(device.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
            || numbered("COM")
            || numbered("LPT")
        {
            return Err(format!("fragment name {name:?} is a reserved device name on Windows"));
        }
        Ok(())
    }

    /// Parse a fragment from its JSON representation (the on-disk `fragments/<name>.json` format).
    /// A fragment that parses but fails [`Fragment::validate`] is an error.
    pub fn from_json(s: &str) -> serde_json::Result<Self> {
        let frag: Self = serde_json::from_str(s)?;
        frag.validate().map_err(<serde_json::Error as serde::de::Error>::custom)?;
        Ok(frag)
    }

    /// Pretty-print the fragment as JSON, matching the on-disk fragment format.
    pub fn to_json(&self) -> serde_json::Result<String> {
        serde_json::to_string_pretty(self)
    }

    pub fn load(path: impl AsRef<Path>) -> std::io::Result<Self> {
        let text = std::fs::read_to_string(path)?;
        Self::from_json(&text).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
    }

    pub fn save(&self, path: impl AsRef<Path>) -> std::io::Result<()> {
        let json = self.to_json().map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        std::fs::write(path, json)
    }

    /// Materialize this fragment as a standalone [`Molecule`]. Atoms are added in fragment order,
    /// so `molecule.atoms[i]` corresponds to `self.atoms[i]` (and the attach atom is at
    /// `self.attach_idx`).
    pub fn to_molecule(&self) -> Molecule {
        let mut mol = Molecule { name: self.name.clone(), ..Default::default() };
        let ids: Vec<u32> = self.atoms.iter().map(|a| mol.add_atom(a.element.clone(), a.pos, a.charge)).collect();
        for b in &self.bonds {
            mol.add_bond(ids[b.begin], ids[b.end], b.order.clone());
        }
        mol
    }

    /// Rebuild a fragment from a molecule (e.g. after `cleanup_2d`), taking each atom's element,
    /// position and charge and re-indexing bond endpoints by atom order. `attach_idx` is carried
    /// over unchanged, so pass the same value used to build the molecule; the fragment has no
    /// second attachment position until [`next_attach_idx`](Self::next_attach_idx) is set.
    pub fn from_molecule(mol: &Molecule, attach_idx: usize) -> Self {
        let index_of: std::collections::HashMap<u32, usize> =
            mol.atoms.iter().enumerate().map(|(i, a)| (a.id, i)).collect();
        let atoms =
            mol.atoms.iter().map(|a| FragAtom { element: a.element.clone(), pos: a.pos, charge: a.charge }).collect();
        let bonds = mol
            .bonds
            .iter()
            .filter_map(|b| {
                Some(FragBond { begin: *index_of.get(&b.begin)?, end: *index_of.get(&b.end)?, order: b.order.clone() })
            })
            .collect();
        Fragment { name: mol.name.clone(), atoms, bonds, attach_idx, next_attach_idx: None }
    }
}

/// The smallest ring through the fragment's atoms `u` and `v`, joined by a bond, as atom indices
/// in cyclic order from `u`. `None` when that bond is on no ring.
pub fn ring_through_bond(frag: &Fragment, u: usize, v: usize) -> Option<Vec<usize>> {
    let n = frag.atoms.len();
    let mut previous = vec![None; n];
    previous[v] = Some(v);
    let mut queue = std::collections::VecDeque::from([v]);
    while let Some(at) = queue.pop_front() {
        if at == u {
            let mut cycle = vec![u];
            let mut step = u;
            while step != v {
                step = previous[step]?;
                cycle.push(step);
            }
            return Some(cycle);
        }
        for b in &frag.bonds {
            let to = if b.begin == at {
                b.end
            } else if b.end == at {
                b.begin
            } else {
                continue;
            };
            let is_the_bond = (at == v && to == u) || (at == u && to == v);
            if !is_the_bond && to < n && previous[to].is_none() {
                previous[to] = Some(at);
                queue.push_back(to);
            }
        }
    }
    None
}

/// Which of a fragment's atoms sit on one of its rings.
///
/// Leaves are pruned until none are left; whatever survives is on a cycle. Used by
/// [`Molecule::fragment_atoms_lost_to_snap`](crate::Molecule::fragment_atoms_lost_to_snap) to
/// tell a wanted ring fusion from a substituent that would be silently re-rooted.
pub fn ring_membership(frag: &Fragment) -> Vec<bool> {
    let n = frag.atoms.len();
    let mut alive = vec![true; n];
    let mut degree = vec![0usize; n];
    for b in &frag.bonds {
        if b.begin < n && b.end < n && b.begin != b.end {
            degree[b.begin] += 1;
            degree[b.end] += 1;
        }
    }
    while let Some(leaf) = (0..n).find(|&i| alive[i] && degree[i] <= 1) {
        alive[leaf] = false;
        degree[leaf] = 0;
        for b in &frag.bonds {
            if b.begin >= n || b.end >= n || b.begin == b.end {
                continue;
            }
            let other = if b.begin == leaf {
                b.end
            } else if b.end == leaf {
                b.begin
            } else {
                continue;
            };
            if alive[other] {
                degree[other] = degree[other].saturating_sub(1);
            }
        }
    }
    alive
}

/// Regular n-gon positions: `atom[0]` = (0,0), `atom[1]` = (L,0), ring below, where L is
/// [`DEFAULT_BOND_LENGTH`](crate::widget::DEFAULT_BOND_LENGTH).
///
/// Fragment coordinates are absolute molecule units: [`Molecule::insert_fragment`] only
/// translates and rotates, never scales, so this edge length is the size drawn on screen.
pub fn ring_positions(n: usize) -> Vec<[f32; 2]> {
    use std::f32::consts::{PI, TAU};
    let l = crate::widget::DEFAULT_BOND_LENGTH;
    let r = l / (2.0 * (PI / n as f32).sin());
    let center_y = -(r * r - l * l * 0.25).sqrt();
    let cx = l * 0.5;
    let cy = center_y;
    let alpha_0 = (0.0_f32 - cy).atan2(0.0_f32 - cx);
    (0..n)
        .map(|k| {
            let angle = alpha_0 - k as f32 * TAU / n as f32;
            [cx + r * angle.cos(), cy + r * angle.sin()]
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A C–O fragment whose attach index and single bond's endpoints are the caller's.
    fn two_atom_json(attach_idx: usize, begin: usize, end: usize) -> String {
        format!(
            r#"{{"name":"bad","atoms":[{{"element":"C","pos":[0.0,0.0]}},{{"element":"O","pos":[1.5,0.0]}}],"bonds":[{{"begin":{begin},"end":{end},"order":"Single"}}],"attach_idx":{attach_idx}}}"#
        )
    }

    /// Out-of-range indices are refused when the JSON is read, not panic later.
    #[test]
    fn from_json_rejects_indices_that_do_not_fit_the_atoms() {
        let cases = [
            ("bond end out of range", two_atom_json(0, 0, 99)),
            ("bond begin out of range", two_atom_json(0, 99, 1)),
            ("attach_idx out of range", two_atom_json(5, 0, 1)),
            ("bond joins an atom to itself", two_atom_json(0, 1, 1)),
            ("no atoms", r#"{"name":"empty","atoms":[],"bonds":[],"attach_idx":0}"#.to_string()),
        ];
        for (what, text) in cases {
            assert!(Fragment::from_json(&text).is_err(), "{what}");
        }
        assert!(Fragment::from_json(&two_atom_json(1, 0, 1)).is_ok());
    }

    /// A file with no second attachment position reads as having none and is written as it was; one
    /// with it comes back with it; one that points at no atom is as good as none.
    #[test]
    fn the_second_attachment_position_is_optional_in_json() {
        let old = Fragment::from_json(&two_atom_json(0, 0, 1)).unwrap();
        assert_eq!((old.next_attach_idx, old.next_attach()), (None, None));
        assert!(!old.to_json().unwrap().contains("next_attach_idx"));

        for (index, meant) in [(1, Some(1)), (7, None)] {
            let written = Fragment { next_attach_idx: Some(index), ..old.clone() }.to_json().unwrap();
            let read = Fragment::from_json(&written).unwrap();
            assert_eq!((read.next_attach_idx, read.next_attach()), (Some(index), meant));
        }
    }

    #[test]
    fn load_reports_a_bad_fragment_file_as_invalid_data() {
        let path = std::env::temp_dir().join(format!("chembuilder-bad-fragment-{}.json", std::process::id()));
        std::fs::write(&path, two_atom_json(0, 0, 99)).unwrap();
        let result = Fragment::load(&path);
        std::fs::remove_file(&path).unwrap();
        assert_eq!(result.unwrap_err().kind(), std::io::ErrorKind::InvalidData);
    }

    /// The validation must not turn away any fragment the crate ships.
    #[test]
    fn every_bundled_fragment_passes_validation() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/fragments");
        let mut count = 0;
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|x| x == "json") {
                let frag = Fragment::load(&path).unwrap_or_else(|e| panic!("{path:?}: {e}"));
                assert_eq!(frag.to_molecule().atoms.len(), frag.atoms.len(), "{path:?}");
                count += 1;
            }
        }
        assert!(count > 0, "no fragments found in {dir:?}");
    }

    #[test]
    fn validate_name_refuses_names_that_are_not_a_plain_file_name() {
        let bad = [
            "",
            "../evil",
            "..",
            "a..b",
            "a/b",
            "/abs",
            "a\\b",
            "C:x",
            "x:stream",
            "tab\there",
            "nl\n",
            "nul\0",
            "trailing.",
            "trailing ",
            "trailing\t",
            "CON",
            "con",
            "Prn",
            "AUX",
            "NUL",
            "NUL.x",
            "nul.tar.gz",
            "CON .x",
            "COM1",
            "com9",
            "LPT1",
            "lpt9.json",
            "COM¹",
            "lpt²",
            "COM³.json",
            "CONIN$",
            "conout$.x",
        ];
        for name in bad {
            assert!(Fragment::validate_name(name).is_err(), "{name:?} must be refused");
        }
        let good = [
            "OH", "CO2Me", "C12H25", "benzene", "ring6", "my group", "N-Boc", "a.b", "COM", "COM0", "COM10", "LPT",
            "CONx", "Nul2", ".hidden", "Ph", "COM⁴", "CONIN", "CONOUT",
        ];
        for name in good {
            assert!(Fragment::validate_name(name).is_ok(), "{name:?} must be accepted");
        }
    }

    /// Every fragment the crate ships (and the parametric ones it builds) has a name that the
    /// savers accept, so saving the config never refuses a built-in.
    #[test]
    fn every_shipped_fragment_name_is_a_valid_file_name() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut count = 0;
        for dir in ["assets/fragments", "fragments"] {
            for entry in std::fs::read_dir(root.join(dir)).unwrap() {
                let path = entry.unwrap().path();
                if path.extension().is_some_and(|x| x == "json") {
                    let frag = Fragment::load(&path).unwrap_or_else(|e| panic!("{path:?}: {e}"));
                    Fragment::validate_name(&frag.name).unwrap_or_else(|e| panic!("{path:?}: {e}"));
                    count += 1;
                }
            }
        }
        assert!(count > 0, "no fragments found");
        for frag in
            [Fragment::ring(3), Fragment::ring(12), Fragment::benzene(), Fragment::chain(4), Fragment::zigzag(4)]
        {
            Fragment::validate_name(&frag.name).unwrap_or_else(|e| panic!("{e}"));
        }
    }
}
