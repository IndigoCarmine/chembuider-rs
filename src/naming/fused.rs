//! Fused ring systems with a name of their own: the systems the namer knows, how to recognise
//! them, and which hydrogens of their names are indicated, added or "hydro".
//!
//! Names come from a fixed table (Tables 2.7 and 2.8 of P-25, P-25.1.2, P-25.2.2): the
//! preferred names of ring systems that need no fusion descriptor worked out ("anthracene",
//! "1H-indole", "1-benzofuran"). Systems outside the table are refused.

use std::sync::LazyLock;

use super::engine::Style;
use super::graph::{El, Graph};

/// A skeletal locant as one number that sorts as IUPAC compares locants (P-31.1.4, P-14.3.5):
/// 4 < 4' < 4a < 4b < 5. `letter`: 0 for none, 1 for "a"; `superscript`: the bonds between an
/// interior atom and the fusion atom it is numbered from (P-25.3.3.3.1), 0 for none.
pub(crate) const fn locant(number: usize, letter: u32, superscript: u32) -> u32 {
    (number as u32) << 12 | letter << 8 | superscript << 4
}

/// A locant as written: "4", "4a", "3a¹", "4'", "1''".
pub(crate) fn locant_text(l: u32) -> String {
    let mut out = (l >> 12).to_string();
    match l >> 8 & 15 {
        0 => {}
        k => out.push((b'a' + k as u8 - 1) as char),
    }
    match l >> 4 & 15 {
        0 => {}
        1 => out.push('¹'),
        2 => out.push('²'),
        k => out += &format!("^{k}"),
    }
    out + &"'".repeat((l & 15) as usize)
}

/// A set of atoms of a system, by their index in [`FusedRing::locs`].
type Set = u32;

/// A fused ring system with a name and a fixed numbering. Its atoms are in the order of their
/// locants.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct FusedRing {
    pub name: &'static str,
    /// Another accepted name of the system, and the style of name that uses it.
    other: Option<(Style, &'static str)>,
    pub locs: Vec<u32>,
    pub el: Vec<El>,
    nbrs: Vec<Set>,
    /// The number of rings.
    pub rings: usize,
    /// The atoms that can have a double bond in the ring: carbon, and nitrogen with two ring bonds.
    unsaturable: Set,
    /// Fusion atoms, the interior ones included.
    fusion: Set,
    interior: Set,
    /// The mancude system has an atom without a double bond: its name needs indicated hydrogen.
    pub indicated: bool,
}

/// The hydrogens a name cites, as indices into [`FusedRing::locs`], ascending.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Hydrogens {
    /// "1H-" in front of the name (P-58.2.1).
    pub indicated: Vec<usize>,
    /// "(2H)" after the locants of the suffix (P-58.2.2).
    pub added: Vec<usize>,
    /// The "hydro" prefixes (P-31.2.3).
    pub hydro: Vec<usize>,
    /// Every double bond is hydrogenated: the "hydro" locants are left out (P-31.2.3.3.2).
    pub all: bool,
}

/// Perimeters shared by many systems: the locants around the edge, and the bonds across.
const INDENE: (&str, &str) = ("1 2 3 3a 4 5 6 7 7a", "3a-7a");
const NAPHTHALENE: (&str, &str) = ("1 2 3 4 4a 5 6 7 8 8a", "4a-8a");
const BENZAZEPINE: (&str, &str) = ("1 2 3 4 5 5a 6 7 8 9 9a", "5a-9a");
const ANTHRACENE: (&str, &str) = ("1 2 3 4 4a 10 10a 5 6 7 8 8a 9 9a", "4a-9a 8a-10a");
const PHENAZINE: (&str, &str) = ("1 2 3 4 4a 5 5a 6 7 8 9 9a 10 10a", "4a-10a 5a-9a");
const PHENANTHRIDINE: (&str, &str) = ("1 2 3 4 4a 5 6 6a 7 8 9 10 10a 10b", "4a-10b 6a-10a");
const FLUORENE: (&str, &str) = ("1 2 3 4 4a 4b 5 6 7 8 8a 9 9a", "4a-9a 4b-8a");
const DIBENZOFURAN: (&str, &str) = ("1 2 3 4 4a 5 5a 6 7 8 9 9a 9b", "4a-9b 5a-9a");
const PHENALENE: (&str, &str) = ("1 2 3 3a 4 5 6 6a 7 8 9 9a", "3a1-3a 3a1-6a 3a1-9a");

/// Name, skeleton (perimeter, other bonds), heteroatoms ("N1 O4"), another accepted name.
type Entry = (&'static str, (&'static str, &'static str), &'static str, Option<(Style, &'static str)>);

const fn retained(name: &'static str) -> Option<(Style, &'static str)> {
    Some((Style::Retained, name))
}

const fn systematic(name: &'static str) -> Option<(Style, &'static str)> {
    Some((Style::Systematic, name))
}

#[rustfmt::skip]
const TABLE: &[Entry] = &[
    // Hydrocarbons (P-25.1.1, P-25.1.2).
    ("naphthalene", NAPHTHALENE, "", None),
    ("anthracene", ANTHRACENE, "", None),
    ("phenanthrene", ("1 2 3 4 4a 4b 5 6 7 8 8a 9 10 10a", "4a-10a 4b-8a"), "", None),
    ("indene", INDENE, "", None),
    ("fluorene", FLUORENE, "", None),
    ("azulene", ("1 2 3 3a 4 5 6 7 8 8a", "3a-8a"), "", None),
    ("pentalene", ("1 2 3 3a 4 5 6 6a", "3a-6a"), "", None),
    ("benzo[7]annulene", ("1 2 3 4 4a 5 6 7 8 9 9a", "4a-9a"), "", None),
    ("heptalene", ("1 2 3 4 5 5a 6 7 8 9 10 10a", "5a-10a"), "", None),
    ("biphenylene", ("1 2 3 4 4a 4b 5 6 7 8 8a 8b", "4a-8b 4b-8a"), "", None),
    ("s-indacene", ("1 2 3 3a 4 4a 5 6 7 7a 8 8a", "3a-8a 4a-7a"), "", None),
    ("as-indacene", ("1 2 3 3a 4 5 5a 6 7 8 8a 8b", "3a-8b 5a-8a"), "", None),
    ("acenaphthylene", ("1 2 2a 3 4 5 5a 6 7 8 8a", "2a1-2a 2a1-5a 2a1-8a"), "", None),
    ("aceanthrylene", ("1 2 2a 3 4 5 5a 6 6a 7 8 9 10 10a 10b", "6a-10a 2a1-2a 2a1-5a 2a1-10b"), "", None),
    ("acephenanthrylene", ("1 2 3 3a 4 5 5a 6 6a 7 8 9 10 10a 10b", "6a-10a 3a1-3a 3a1-5a 3a1-10b"), "", None),
    ("phenalene", PHENALENE, "", None),
    ("fluoranthene", ("1 2 3 3a 4 5 6 6a 6b 7 8 9 10 10a 10b", "6b-10a 3a1-3a 3a1-6a 3a1-10b"), "", None),
    ("pyrene", ("1 2 3 3a 4 5 5a 6 7 8 8a 9 10 10a", "3a1-3a 3a1-10a 3a1-5a1 5a1-5a 5a1-8a"), "", None),
    ("triphenylene", ("1 2 3 4 4a 4b 5 6 7 8 8a 8b 9 10 11 12 12a 12b", "4a-12b 4b-8a 8b-12a"), "", None),
    ("chrysene", ("1 2 3 4 4a 4b 5 6 6a 7 8 9 10 10a 10b 11 12 12a", "4a-12a 4b-10b 6a-10a"), "", None),
    ("tetracene", ("1 2 3 4 4a 5 5a 6 6a 7 8 9 10 10a 11 11a 12 12a", "4a-12a 5a-11a 6a-10a"), "", None),
    ("perylene", ("1 2 3 3a 4 5 6 6a 6b 7 8 9 9a 10 11 12 12a 12b",
        "3a1-3a 3a1-6a 3a1-12b 6b1-6b 6b1-9a 6b1-12a"), "", None),
    ("pentacene", ("1 2 3 4 4a 5 5a 6 6a 7 7a 8 9 10 11 11a 12 12a 13 13a 14 14a",
        "4a-14a 5a-13a 6a-12a 7a-11a"), "", None),
    ("picene", ("1 2 3 4 4a 5 6 6a 6b 7 8 8a 9 10 11 12 12a 12b 13 14 14a 14b",
        "4a-14b 6a-14a 6b-12b 8a-12a"), "", None),
    ("coronene", ("1 2 2a 3 4 4a 5 6 6a 7 8 8a 9 10 10a 11 12 12a",
        "2a-2a1 4a-4a1 6a-6a1 8a-8a1 10a-10a1 12a-12a1 2a1-4a1 4a1-6a1 6a1-8a1 8a1-10a1 10a1-12a1 12a1-2a1"), "", None),
    // Nitrogen heterocycles (P-25.2.1).
    ("indole", INDENE, "N1", None),
    ("isoindole", INDENE, "N2", None),
    ("indazole", INDENE, "N1 N2", None),
    ("purine", ("1 2 3 4 9 8 7 5 6", "4-5"), "N1 N3 N7 N9", None),
    ("indolizine", ("1 2 3 4 5 6 7 8 8a", "4-8a"), "N4", None),
    ("pyrrolizine", ("1 2 3 4 5 6 7 7a", "4-7a"), "N4", None),
    ("quinolizine", ("1 2 3 4 5 6 7 8 9 9a", "5-9a"), "N5", None),
    ("quinoline", NAPHTHALENE, "N1", None),
    ("isoquinoline", NAPHTHALENE, "N2", None),
    ("cinnoline", NAPHTHALENE, "N1 N2", None),
    ("quinazoline", NAPHTHALENE, "N1 N3", None),
    ("quinoxaline", NAPHTHALENE, "N1 N4", None),
    ("phthalazine", NAPHTHALENE, "N2 N3", None),
    ("1,5-naphthyridine", NAPHTHALENE, "N1 N5", None),
    ("1,6-naphthyridine", NAPHTHALENE, "N1 N6", None),
    ("1,7-naphthyridine", NAPHTHALENE, "N1 N7", None),
    ("1,8-naphthyridine", NAPHTHALENE, "N1 N8", None),
    ("2,6-naphthyridine", NAPHTHALENE, "N2 N6", None),
    ("2,7-naphthyridine", NAPHTHALENE, "N2 N7", None),
    ("pteridine", NAPHTHALENE, "N1 N3 N5 N8", None),
    ("carbazole", FLUORENE, "N9", None),
    ("acridine", ANTHRACENE, "N10", None),
    ("phenazine", PHENAZINE, "N5 N10", None),
    ("phenanthridine", PHENANTHRIDINE, "N5", None),
    ("perimidine", PHENALENE, "N1 N3", None),
    ("1,7-phenanthroline", PHENANTHRIDINE, "N1 N7", None),
    ("1,8-phenanthroline", PHENANTHRIDINE, "N1 N8", None),
    ("1,9-phenanthroline", PHENANTHRIDINE, "N1 N9", None),
    ("1,10-phenanthroline", PHENANTHRIDINE, "N1 N10", None),
    ("2,7-phenanthroline", PHENANTHRIDINE, "N2 N7", None),
    ("2,8-phenanthroline", PHENANTHRIDINE, "N2 N8", None),
    ("2,9-phenanthroline", PHENANTHRIDINE, "N2 N9", None),
    ("3,7-phenanthroline", PHENANTHRIDINE, "N3 N7", None),
    ("3,8-phenanthroline", PHENANTHRIDINE, "N3 N8", None),
    ("4,7-phenanthroline", PHENANTHRIDINE, "N4 N7", None),
    ("phenoxazine", PHENAZINE, "O5 N10", None),
    ("phenothiazine", PHENAZINE, "S5 N10", None),
    // Heterocycles without nitrogen (P-25.2.1, P-25.2.2.2, P-25.2.2.3).
    ("xanthene", ANTHRACENE, "O10", None),
    ("thioxanthene", ANTHRACENE, "S10", None),
    ("oxanthrene", PHENAZINE, "O5 O10", None),
    ("thianthrene", PHENAZINE, "S5 S10", None),
    ("phenoxathiine", PHENAZINE, "O5 S10", None),
    ("dibenzo[b,d]furan", DIBENZOFURAN, "O5", systematic("dibenzofuran")),
    ("dibenzo[b,d]thiophene", DIBENZOFURAN, "S5", systematic("dibenzothiophene")),
    // A heteromonocycle fused to a benzene ring (P-25.2.2.4); the locants are always cited.
    ("1-benzofuran", INDENE, "O1", None),
    ("2-benzofuran", INDENE, "O2", None),
    ("1-benzothiophene", INDENE, "S1", None),
    ("2-benzothiophene", INDENE, "S2", None),
    ("1,3-benzimidazole", INDENE, "N1 N3", systematic("benzimidazole")),
    ("1,2,3-benzotriazole", INDENE, "N1 N2 N3", systematic("benzotriazole")),
    ("1,3-benzoxazole", INDENE, "O1 N3", None),
    ("1,2-benzoxazole", INDENE, "O1 N2", None),
    ("2,1-benzoxazole", INDENE, "N1 O2", None),
    ("1,3-benzothiazole", INDENE, "S1 N3", None),
    ("1,2-benzothiazole", INDENE, "S1 N2", None),
    ("2,1-benzothiazole", INDENE, "N1 S2", None),
    ("1,2,3-benzothiadiazole", INDENE, "S1 N2 N3", None),
    ("2,1,3-benzothiadiazole", INDENE, "N1 S2 N3", None),
    ("2,1,3-benzoxadiazole", INDENE, "N1 O2 N3", None),
    ("1,3-benzodioxole", INDENE, "O1 O3", None),
    ("1-benzopyran", NAPHTHALENE, "O1", retained("chromene")),
    ("2-benzopyran", NAPHTHALENE, "O2", retained("isochromene")),
    ("1-benzothiopyran", NAPHTHALENE, "S1", retained("thiochromene")),
    ("2-benzothiopyran", NAPHTHALENE, "S2", retained("isothiochromene")),
    ("1,4-benzodioxine", NAPHTHALENE, "O1 O4", None),
    ("1,2-benzoxazine", NAPHTHALENE, "O1 N2", None),
    ("1,3-benzoxazine", NAPHTHALENE, "O1 N3", None),
    ("1,4-benzoxazine", NAPHTHALENE, "O1 N4", None),
    ("2,1-benzoxazine", NAPHTHALENE, "N1 O2", None),
    ("2,3-benzoxazine", NAPHTHALENE, "O2 N3", None),
    ("3,1-benzoxazine", NAPHTHALENE, "N1 O3", None),
    ("1,2-benzothiazine", NAPHTHALENE, "S1 N2", None),
    ("1,3-benzothiazine", NAPHTHALENE, "S1 N3", None),
    ("1,4-benzothiazine", NAPHTHALENE, "S1 N4", None),
    ("3,1-benzothiazine", NAPHTHALENE, "N1 S3", None),
    ("1-benzazepine", BENZAZEPINE, "N1", None),
    ("2-benzazepine", BENZAZEPINE, "N2", None),
    ("3-benzazepine", BENZAZEPINE, "N3", None),
    ("1,3-benzodiazepine", BENZAZEPINE, "N1 N3", None),
    ("1,4-benzodiazepine", BENZAZEPINE, "N1 N4", None),
    ("1,5-benzodiazepine", BENZAZEPINE, "N1 N5", None),
    ("2,3-benzodiazepine", BENZAZEPINE, "N2 N3", None),
];

pub(crate) static RINGS: LazyLock<Vec<FusedRing>> = LazyLock::new(|| TABLE.iter().map(FusedRing::read).collect());

/// Read a locant of the table: "10", "4a", "3a1".
fn read_locant(s: &str) -> u32 {
    let digits = s.find(|c: char| c.is_ascii_lowercase()).unwrap_or(s.len());
    let number = s[..digits].parse().expect("a number");
    let letter = s[digits..].bytes().next().map_or(0, |b| u32::from(b - b'a') + 1);
    let superscript = s.get(digits + 1..).filter(|t| !t.is_empty()).map_or(0, |t| t.parse().expect("a number"));
    locant(number, letter, superscript)
}

/// The members of `set`, ascending.
fn members(set: Set) -> impl Iterator<Item = usize> {
    (0..Set::BITS as usize).filter(move |&i| set >> i & 1 == 1)
}

impl FusedRing {
    fn read(&(name, (perimeter, across), hetero, other): &Entry) -> FusedRing {
        let edge: Vec<u32> = perimeter.split(' ').map(read_locant).collect();
        let mut bonds: Vec<(u32, u32)> = (0..edge.len()).map(|i| (edge[i], edge[(i + 1) % edge.len()])).collect();
        bonds.extend(across.split(' ').map(|b| {
            let (x, y) = b.split_once('-').expect("a bond");
            (read_locant(x), read_locant(y))
        }));
        let mut locs: Vec<u32> = bonds.iter().flat_map(|b| [b.0, b.1]).collect();
        locs.sort_unstable();
        locs.dedup();
        let at = |l: u32| locs.binary_search(&l).expect("a locant of the system");
        let mut el = vec![El::C; locs.len()];
        for h in hetero.split_whitespace() {
            el[at(read_locant(&h[1..]))] = match &h[..1] {
                "N" => El::N,
                "O" => El::O,
                _ => El::S,
            };
        }
        let mut nbrs: Vec<Set> = vec![0; locs.len()];
        for &(x, y) in &bonds {
            nbrs[at(x)] |= 1 << at(y);
            nbrs[at(y)] |= 1 << at(x);
        }
        let set = |f: &dyn Fn(usize) -> bool| (0..locs.len()).filter(|&i| f(i)).fold(0, |s, i| s | 1 << i);
        let fusion = set(&|i| nbrs[i].count_ones() == 3);
        let unsaturable = set(&|i| el[i] == El::C || (el[i] == El::N && nbrs[i].count_ones() == 2));
        let interior = set(&|i| !edge.contains(&locs[i]));
        let rings = bonds.len() + 1 - locs.len();
        let mut ring =
            FusedRing { name, other, locs, el, nbrs, rings, unsaturable, fusion, interior, indicated: false };
        ring.indicated = !ring.pairs_up(unsaturable);
        ring
    }

    /// The name of the mancude system in names of `style`, without its indicated hydrogen.
    pub(crate) fn name_in(&self, style: Style) -> &'static str {
        self.other.filter(|o| o.0 == style).map_or(self.name, |o| o.1)
    }

    pub(crate) fn hetero_locants(&self) -> Vec<usize> {
        (0..self.el.len()).filter(|&i| self.el[i] != El::C).map(|i| self.locs[i] as usize).collect()
    }

    /// Whether the atoms of `set` can all have a double bond to another of them.
    fn pairs_up(&self, set: Set) -> bool {
        // The atom with the fewest partners left first, which settles most sets at once.
        let Some(a) = members(set).min_by_key(|&a| (self.nbrs[a] & set).count_ones()) else {
            return true;
        };
        members(self.nbrs[a] & set).any(|b| self.pairs_up(set & !(1 << a) & !(1 << b)))
    }

    /// How a name cites the hydrogens of the system whose atoms `saturated` have no double bond
    /// in the ring (P-58.2). `needs`: the atoms whose suffix the mancude system has no hydrogen
    /// for: a ketone's, a free valence's on nitrogen or a fusion atom.
    pub(crate) fn hydrogens(&self, saturated: Set, needs: Set) -> Option<Hydrogens> {
        let saturated = saturated & self.unsaturable;
        let needs = needs & self.unsaturable;
        // Every form of indicated hydrogen worth trying, best first.
        let mut indicated: Vec<Set> = Vec::new();
        if self.indicated {
            let fits = |&i: &usize| self.pairs_up(self.unsaturable & !(1 << i));
            // P-58.2.3.1.1: on the one atom that needs it. Otherwise on the lowest atom, not a
            // fusion atom if possible (P-58.2.1.2, P-58.2.3.1.3).
            if needs.count_ones() == 1 {
                indicated.extend(members(needs).filter(fits).map(|i| 1 << i));
            }
            for set in [saturated & !self.fusion, saturated & self.fusion & !self.interior, saturated & self.interior] {
                indicated.extend(members(set).filter(fits).map(|i| 1 << i));
            }
        } else {
            indicated.push(0);
        }
        for i in indicated {
            let rest = needs & !i;
            let free = saturated & !i & !rest;
            // P-58.2.2.2: added hydrogen on the lowest atoms of the periphery; none where the
            // suffixes merely remove double bonds (P-58.2.2.3).
            let candidates: Vec<usize> = members(free & !self.interior).chain(members(free & self.interior)).collect();
            for k in 0..=rest.count_ones() as usize {
                if let Some(added) = self.added(self.unsaturable & !i & !rest, &candidates, k) {
                    let hydro = saturated & !i & !rest & !added;
                    return Some(Hydrogens {
                        indicated: members(i).collect(),
                        added: members(added).collect(),
                        hydro: members(hydro).collect(),
                        all: saturated == self.unsaturable,
                    });
                }
            }
        }
        None
    }

    /// The first `k` of `candidates`, in their order, without which the atoms of `set` pair up.
    fn added(&self, set: Set, candidates: &[usize], k: usize) -> Option<Set> {
        if k == 0 {
            return self.pairs_up(set).then_some(0);
        }
        candidates
            .iter()
            .enumerate()
            .find_map(|(j, &a)| self.added(set & !(1 << a), &candidates[j + 1..], k - 1).map(|found| found | 1 << a))
    }
}

/// A recognised fused system of a structure.
pub(crate) struct Fused {
    pub kind: &'static FusedRing,
    /// Every numbering of the system, each its atoms in the order of [`FusedRing::locs`].
    pub numberings: Vec<Vec<usize>>,
    /// Whether every atom that can have a double bond in the ring has one.
    pub mancude: bool,
}

impl Fused {
    /// The atoms of a numbering without a double bond in the ring, as a set of the table's.
    pub(crate) fn saturated(&self, g: &Graph, atoms: &[usize]) -> Set {
        (0..atoms.len())
            .filter(|&i| !members(self.kind.nbrs[i]).any(|j| g.order(atoms[i], atoms[j]) > 1))
            .fold(0, |s, i| s | 1 << i)
    }
}

/// Recognise the ring system with the atoms `system`; `nb`: the ring bonds of every atom of the
/// structure. Bond orders do not matter here.
pub(crate) fn recognise(g: &Graph, nb: &[Vec<usize>], system: &[usize]) -> Option<Fused> {
    let bonds = system.iter().map(|&a| nb[a].len()).sum::<usize>() / 2;
    let elements = |e: El| system.iter().filter(|&&a| g.el[a] == e).count();
    let count = [El::C, El::N, El::O, El::S].map(elements);
    for kind in RINGS.iter() {
        if kind.locs.len() != system.len()
            || bonds + 1 != system.len() + kind.rings
            || [El::C, El::N, El::O, El::S].map(|e| kind.el.iter().filter(|&&x| x == e).count()) != count
        {
            continue;
        }
        // The atoms of the table in an order that reaches each from an earlier one.
        let mut order = vec![(0, 0)];
        let mut reached: Set = 1;
        let mut k = 0;
        while k < order.len() {
            let i = order[k].0;
            for j in members(kind.nbrs[i] & !reached) {
                reached |= 1 << j;
                order.push((j, i));
            }
            k += 1;
        }
        let mut numberings = Vec::new();
        for &start in system {
            let mut image = vec![usize::MAX; system.len()];
            extend(g, nb, kind, &order, 0, start, &mut image, &mut numberings);
        }
        if let Some(first) = numberings.first().cloned() {
            let mut fused = Fused { kind, numberings, mancude: false };
            fused.mancude = fused.saturated(g, &first) & kind.unsaturable == 0;
            return Some(fused);
        }
    }
    None
}

/// Put the atom `a` at place `k` of `order`, and the places after it wherever they fit; every
/// complete numbering goes to `out`.
#[allow(clippy::too_many_arguments)]
fn extend(
    g: &Graph,
    nb: &[Vec<usize>],
    kind: &FusedRing,
    order: &[(usize, usize)],
    k: usize,
    a: usize,
    image: &mut Vec<usize>,
    out: &mut Vec<Vec<usize>>,
) {
    let i = order[k].0;
    let fits = g.el[a] == kind.el[i]
        && nb[a].len() == kind.nbrs[i].count_ones() as usize
        && !image.contains(&a)
        && members(kind.nbrs[i]).all(|j| image[j] == usize::MAX || nb[a].contains(&image[j]));
    if !fits {
        return;
    }
    image[i] = a;
    if let Some(&(_, from)) = order.get(k + 1) {
        for &b in &nb[image[from]] {
            extend(g, nb, kind, order, k + 1, b, image, out);
        }
    } else {
        out.push(image.clone());
    }
    image[i] = usize::MAX;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locants_sort_and_read_as_written() {
        let l = |s| read_locant(s);
        let sorted = [l("3a1"), l("4"), l("4") + 1, l("4a"), l("4b"), l("5"), l("10"), l("10a")];
        assert!(sorted.is_sorted());
        let text: Vec<String> = sorted.iter().map(|&l| locant_text(l)).collect();
        assert_eq!(text, ["3a¹", "4", "4'", "4a", "4b", "5", "10", "10a"]);
    }

    /// Each entry is a planar fused system of the rings its name says, with at most one atom
    /// that needs indicated hydrogen, and no two entries are one system.
    #[test]
    fn the_table_is_sound() {
        for r in RINGS.iter() {
            assert!((2..=7).contains(&r.rings), "{}", r.name);
            assert!(r.nbrs.iter().all(|n| (2..=3).contains(&n.count_ones())), "{}", r.name);
            let odd = r.unsaturable.count_ones() % 2 == 1;
            assert_eq!(r.indicated, odd, "{}", r.name);
            // The last peripheral atom is a fusion atom next to locant 1, except in purine.
            assert!(r.name == "purine" || r.fusion & 1 == 0, "{}", r.name);
        }
        let g = |r: &FusedRing| Graph {
            el: r.el.clone(),
            charge: vec![0; r.el.len()],
            h: vec![0; r.el.len()],
            adj: r.nbrs.iter().map(|&n| members(n).map(|j| (j, 1)).collect()).collect(),
            free: vec![],
            drawn: Default::default(),
        };
        for r in RINGS.iter() {
            let nb: Vec<Vec<usize>> = r.nbrs.iter().map(|&n| members(n).collect()).collect();
            let all: Vec<usize> = (0..r.el.len()).collect();
            let found = recognise(&g(r), &nb, &all).expect("in the table");
            assert_eq!(found.kind.name, r.name);
        }
    }

    /// The hydrogens of P-58.2 and P-31.2: saturated atoms, those that need a hydrogen for
    /// their suffix → indicated, added, hydro.
    #[test]
    fn hydrogens_follow_p_58_2() {
        let cases = [
            ("naphthalene", "1 2", "1", "", "2", ""),
            ("naphthalene", "1 2 3 4", "1", "", "2", "3 4"),
            ("naphthalene", "1 2 3 4 4a 5", "4a", "", "2", "1 3 4 5"),
            ("naphthalene", "2 4a 5 6 7 8", "2", "", "4a", "5 6 7 8"),
            ("naphthalene", "1 2 3 4", "1 4", "", "", "2 3"),
            ("anthracene", "1 2 9 10", "1 9 10", "", "2", ""),
            ("indole", "1 2 3", "3", "3", "", "1 2"),
            ("indole", "1 2 3", "2 3", "1", "", ""),
            ("indene", "1 2 3", "", "1", "", "2 3"),
            ("indene", "3a 4 5", "", "4", "", "3a 5"),
            ("indene", "1 3a 4", "3a", "3a", "", "1 4"),
            ("indene", "1 2 3 3a 4", "1 4", "1", "2", "3 3a"),
            ("isoindole", "1 2 3", "1 3", "1", "2", ""),
            ("purine", "1 2 3 6 7", "2 6", "1", "", "3 7"),
        ];
        for (name, saturated, needs, indicated, added, hydro) in cases {
            let r = RINGS.iter().find(|r| r.name == name).unwrap();
            let read = |s: &str| -> Vec<usize> {
                s.split_whitespace().map(|l| r.locs.binary_search(&read_locant(l)).unwrap()).collect()
            };
            let set = |s: &str| read(s).into_iter().fold(0, |s, i| s | 1 << i);
            let h = r.hydrogens(set(saturated), set(needs)).unwrap();
            let expected = Hydrogens { indicated: read(indicated), added: read(added), hydro: read(hydro), all: false };
            assert_eq!(h, expected, "{name}: {saturated}; {needs}");
        }
    }
}
