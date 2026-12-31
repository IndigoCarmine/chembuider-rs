//! Stereodescriptors (P-9): E/Z from the drawn geometry of double bonds, R/S from wedges and
//! hashes, ranked by the CIP rules (P-92).
//!
//! Structures are drawn with explicit coordinates: x to the right, y *upward* (the molecule
//! stores y downward; forgetting the flip names every centre's mirror image), bonds one unit
//! long. Each expected descriptor was worked out by hand from the figure.
//!
//! Descriptors carry their unit's locant whenever the name cites it, "(2R)-butan-2-ol", and
//! none otherwise, "(E)-cyclooctene" (P-93.4.1.1), as in IUPAC 2013, not Wikipedia.

use super::{NameResult, iupac_name, iupac_name_with_notes};
use crate::molecule::{BondOrder, BondStereo, Molecule};

/// A molecule drawn from `atoms` (element, x, y with y upward) and `bonds` (from, to, kind):
/// `-` single, `=` double, `w` solid wedge, `h` hashed wedge, `~` wavy, `b` bold, `H` plain
/// hashed bond. A wedge's narrow end is at `from`.
fn draw(atoms: &[(&str, f32, f32)], bonds: &[(usize, usize, char)]) -> Molecule {
    let mut mol = Molecule::default();
    let ids: Vec<u32> = atoms.iter().map(|&(el, x, y)| mol.add_atom(el.into(), [x * 1.5, -y * 1.5], 0)).collect();
    for &(a, b, kind) in bonds {
        let order = if kind == '=' { BondOrder::Double } else { BondOrder::Single };
        mol.add_bond(ids[a], ids[b], order);
        mol.bonds.last_mut().unwrap().stereo = match kind {
            '-' | '=' => BondStereo::None,
            'w' => BondStereo::WedgeUp,
            'h' => BondStereo::WedgeDown,
            '~' => BondStereo::Wavy,
            'b' => BondStereo::Bold,
            'H' => BondStereo::Hashed,
            _ => panic!("bond kind {kind:?}"),
        };
    }
    mol
}

/// The same drawing with every solid wedge hashed and every hashed wedge solid: the mirror
/// image.
fn mirrored(mut mol: Molecule) -> Molecule {
    for b in &mut mol.bonds {
        b.stereo = match std::mem::take(&mut b.stereo) {
            BondStereo::WedgeUp => BondStereo::WedgeDown,
            BondStereo::WedgeDown => BondStereo::WedgeUp,
            s => s,
        };
    }
    mol
}

/// The `k`-th atom of a zigzag chain drawn left to right, starting low.
fn zz(k: usize) -> (f32, f32) {
    (0.866 * k as f32, if k % 2 == 1 { 0.5 } else { 0.0 })
}

/// Atoms to draw: element, x, y (upward).
type Atoms = Vec<(&'static str, f32, f32)>;
/// Bonds to draw: from, to, kind (see [`draw`]).
type Bonds = Vec<(usize, usize, char)>;

/// A zigzag chain of `n` carbons (atoms 0..n), single bonds except the `doubles` (index of the
/// first atom of each).
fn chain(n: usize, doubles: &[usize]) -> (Atoms, Bonds) {
    let atoms = (0..n)
        .map(|k| {
            let (x, y) = zz(k);
            ("C", x, y)
        })
        .collect();
    let bonds = (0..n - 1).map(|k| (k, k + 1, if doubles.contains(&k) { '=' } else { '-' })).collect();
    (atoms, bonds)
}

/// `chain`, plus `extra` atoms bonded to chain atoms: (element, x, y, chain atom, bond kind).
fn chain_with(n: usize, doubles: &[usize], extra: &[(&'static str, f32, f32, usize, char)]) -> Molecule {
    let (mut atoms, mut bonds) = chain(n, doubles);
    for &(el, x, y, on, kind) in extra {
        bonds.push((on, atoms.len(), kind));
        atoms.push((el, x, y));
    }
    draw(&atoms, &bonds)
}

fn name(mol: &Molecule) -> String {
    match iupac_name(mol) {
        NameResult::Ok(n) => n,
        other => panic!("not named: {other:?}"),
    }
}

/// The name and the notes about stereo units left without a descriptor.
fn noted(mol: &Molecule) -> (String, Vec<String>) {
    match iupac_name_with_notes(mol) {
        (NameResult::Ok(n), notes) => (n, notes),
        other => panic!("not named: {other:?}"),
    }
}

/// Butan-2-ol (or 2-bromobutane with `x` = "Br") with the group on C2 drawn upward as `kind`.
fn butan_2_x(x: &'static str, kind: char) -> Molecule {
    chain_with(4, &[], &[(x, 0.866, 1.5, 1, kind)])
}

/// Hydroxy on a solid wedge, C1 lower left, C3 lower right: R.
#[test]
fn butan_2_ol() {
    assert_eq!(name(&butan_2_x("O", 'w')), "(2R)-butan-2-ol"); // Wikipedia: "(R)-butan-2-ol"
    assert_eq!(name(&butan_2_x("O", 'h')), "(2S)-butan-2-ol");
}

#[test]
fn bromobutane() {
    assert_eq!(name(&butan_2_x("Br", 'w')), "(2R)-2-bromobutane");
    assert_eq!(name(&butan_2_x("Br", 'h')), "(2S)-2-bromobutane");
}

/// The hydrogen drawn as an atom on a hashed wedge, the hydroxy group plain: R.
#[test]
fn drawn_hydrogen_on_a_wedge() {
    let (c2x, c2y) = zz(1);
    let mol = chain_with(4, &[], &[("O", c2x - 0.5, c2y + 0.866, 1, '-'), ("H", c2x + 0.5, c2y + 0.866, 1, 'h')]);
    assert_eq!(name(&mol), "(2R)-butan-2-ol");
    assert_eq!(name(&mirrored(mol)), "(2S)-butan-2-ol");
}

/// Mirroring the wedges inverts every centre.
#[test]
fn reversed_wedges_invert_the_descriptor() {
    for (mol, r, s) in [
        (butan_2_x("O", 'w'), "(2R)-butan-2-ol", "(2S)-butan-2-ol"),
        (butan_2_x("Br", 'w'), "(2R)-2-bromobutane", "(2S)-2-bromobutane"),
        (alanine('h'), "(2S)-2-aminopropanoic acid", "(2R)-2-aminopropanoic acid"),
    ] {
        assert_eq!(name(&mol), r);
        assert_eq!(name(&mirrored(mol)), s);
    }
}

/// L-alanine (not named "alanine"): N > COOH > CH3 > H, amino group hashed: S.
fn alanine(kind: char) -> Molecule {
    // C3 (methyl), C2, C1 (carboxy), with the oxygens on C1 and the nitrogen on C2.
    let (c1x, c1y) = zz(2);
    let mut atoms = vec![("C", zz(0).0, zz(0).1), ("C", zz(1).0, zz(1).1), ("C", c1x, c1y)];
    atoms.extend([("O", c1x, c1y - 1.0), ("O", c1x + 0.866, c1y + 0.5), ("N", zz(1).0, 1.5)]);
    draw(&atoms, &[(0, 1, '-'), (1, 2, '-'), (2, 3, '='), (2, 4, '-'), (1, 5, kind)])
}

#[test]
fn alanine_skeleton() {
    assert_eq!(name(&alanine('h')), "(2S)-2-aminopropanoic acid"); // L-alanine
    assert_eq!(name(&alanine('w')), "(2R)-2-aminopropanoic acid"); // D-alanine
}

/// An ester's descriptors go after the alkyl group: "ethyl (2S)-2-hydroxypropanoate".
#[test]
fn ester() {
    let (c1x, c1y) = zz(2);
    let mol = draw(
        &[
            ("C", zz(0).0, zz(0).1),
            ("C", zz(1).0, zz(1).1),
            ("C", c1x, c1y),
            ("O", c1x, c1y - 1.0),
            ("O", c1x + 0.866, c1y + 0.5),
            ("O", zz(1).0, 1.5),
            ("C", c1x + 1.732, c1y),
            ("C", c1x + 2.598, c1y + 0.5),
        ],
        &[(0, 1, '-'), (1, 2, '-'), (2, 3, '='), (2, 4, '-'), (1, 5, 'h'), (4, 6, '-'), (6, 7, '-')],
    );
    assert_eq!(name(&mol), "ethyl (2S)-2-hydroxypropanoate");
}

/// But-2-ene and pent-2-ene: a zigzag is trans (E); the cis isomer turns the chain back.
#[test]
fn double_bond_geometry() {
    let trans = |n| {
        let (a, b) = chain(n, &[1]);
        draw(&a, &b)
    };
    // The cis isomers: C4 below C3, C5 continuing the zigzag from there.
    let cis = |n: usize| {
        let mut atoms = vec![("C", zz(0).0, zz(0).1), ("C", zz(1).0, zz(1).1), ("C", zz(2).0, zz(2).1)];
        atoms.push(("C", zz(2).0, zz(2).1 - 1.0));
        let mut bonds = vec![(0, 1, '-'), (1, 2, '='), (2, 3, '-')];
        if n == 5 {
            atoms.push(("C", zz(3).0, zz(2).1 - 1.5));
            bonds.push((3, 4, '-'));
        }
        draw(&atoms, &bonds)
    };
    assert_eq!(name(&trans(4)), "(2E)-but-2-ene");
    assert_eq!(name(&cis(4)), "(2Z)-but-2-ene");
    assert_eq!(name(&trans(5)), "(2E)-pent-2-ene"); // Wikipedia: "(E)-pent-2-ene"
    assert_eq!(name(&cis(5)), "(2Z)-pent-2-ene"); // Wikipedia: "(Z)-pent-2-ene"
}

/// \[n\]annulene is given even when the polygon fixes the ring double bonds as Z.
#[test]
fn drawn_annulenes() {
    use super::{NameKind, iupac_alternatives};
    for (n, r) in [(10, 1.6), (14, 2.3)] {
        let doubles: Vec<usize> = (0..n).step_by(2).collect();
        let (a, b) = polygon(n, r, &doubles);
        let mol = draw(&a, &b);
        assert!(name(&mol).starts_with('('), "{n}: {}", name(&mol));
        assert_eq!(iupac_alternatives(&mol), [(NameKind::Systematic, format!("[{n}]annulene"))], "{n}: {}", name(&mol));
    }
}

/// cis/trans only for one double bond whose atoms each carry one hydrogen (Z is cis).
#[test]
fn cis_trans_alternatives() {
    use super::{NameKind, iupac_alternatives};
    let alt = |mol: &Molecule| -> Vec<String> {
        iupac_alternatives(mol).into_iter().filter(|(k, _)| *k == NameKind::Systematic).map(|(_, n)| n).collect()
    };
    let trans = |n| {
        let (a, b) = chain(n, &[1]);
        draw(&a, &b)
    };
    let cis = |n: usize| {
        let mut atoms = vec![("C", zz(0).0, zz(0).1), ("C", zz(1).0, zz(1).1), ("C", zz(2).0, zz(2).1)];
        atoms.push(("C", zz(2).0, zz(2).1 - 1.0));
        let mut bonds = vec![(0, 1, '-'), (1, 2, '='), (2, 3, '-')];
        if n == 5 {
            atoms.push(("C", zz(3).0, zz(2).1 - 1.5));
            bonds.push((3, 4, '-'));
        }
        draw(&atoms, &bonds)
    };
    assert_eq!(name(&trans(4)), "(2E)-but-2-ene");
    assert_eq!(alt(&trans(4)), ["trans-but-2-ene"]);
    assert_eq!(name(&cis(4)), "(2Z)-but-2-ene");
    assert_eq!(alt(&cis(4)), ["cis-but-2-ene"]);
    assert_eq!(alt(&trans(5)), ["trans-pent-2-ene"]);
    assert_eq!(alt(&cis(5)), ["cis-pent-2-ene"]);
    // (E)-1,2-dichloroethene: the descriptor without a locant, and so cis/trans.
    let dichloro = chain_with(2, &[0], &[("Cl", 0.0, -1.0, 0, '-'), ("Cl", 0.866, 1.5, 1, '-')]);
    assert_eq!(name(&dichloro), "(E)-1,2-dichloroethene");
    assert_eq!(alt(&dichloro), ["trans-1,2-dichloroethene"]);
    // 3-Methylpent-2-ene: C3 carries two carbons, so E/Z only.
    let trisubstituted = chain_with(5, &[1], &[("C", 1.732, -1.0, 2, '-')]);
    assert!(name(&trisubstituted).contains("3-methylpent-2-ene"), "{}", name(&trisubstituted));
    assert!(alt(&trisubstituted).is_empty(), "{:?}", alt(&trisubstituted));
    // Hexa-2,4-diene: two units.
    let (a, b) = chain(6, &[1, 3]);
    let diene = draw(&a, &b);
    assert_eq!(name(&diene), "(2E,4E)-hexa-2,4-diene");
    assert!(alt(&diene).is_empty(), "{:?}", alt(&diene));
    // But-2-ene drawn straight: no descriptor, no cis/trans.
    let straight = draw(
        &[("C", 0.0, 0.0), ("C", 1.0, 0.0), ("C", 2.0, 0.0), ("C", 3.0, 0.0)],
        &[(0, 1, '-'), (1, 2, '='), (2, 3, '-')],
    );
    assert!(iupac_alternatives(&straight).is_empty());
}

/// E/Z and R/S together, in ascending order of their locants (P-93).
#[test]
fn descriptors_in_order_of_locants() {
    let mol = chain_with(6, &[3], &[("O", zz(2).0, -1.0, 2, 'w')]);
    assert_eq!(name(&mol), "(3S,4E)-hex-4-en-3-ol");
    assert_eq!(name(&mirrored(mol)), "(3R,4E)-hex-4-en-3-ol");
}

/// Duplicate atoms (P-92.1): vinyl (C, C, H) outranks ethyl (C, H, H): R.
#[test]
fn duplicate_atoms() {
    let mol = chain_with(5, &[0], &[("C", zz(2).0, -1.0, 2, 'w')]);
    assert_eq!(name(&mol), "(3R)-3-methylpent-1-ene");
}

/// Vinyl > isopropyl, decided at the second sphere (P-92.1).
#[test]
fn duplicate_atoms_one_sphere_further() {
    let mol = chain_with(5, &[0], &[("C", zz(2).0, -1.0, 2, 'w'), ("C", zz(3).0, 1.5, 3, '-')]);
    assert_eq!(name(&mol), "(3R)-3,4-dimethylpent-1-ene");
}

/// Butyl > propyl on C4 of 4-methyloctane, decided at the fourth sphere: R.
#[test]
fn deep_comparison() {
    let mol = chain_with(8, &[], &[("C", zz(3).0, 1.5, 3, 'w')]);
    assert_eq!(name(&mol), "(4R)-4-methyloctane");
    assert_eq!(name(&mirrored(mol)), "(4S)-4-methyloctane");
}

/// Tartaric acid (2R,3R); the meso acid is (2R,3S), the lower locant going to R (P-14.4 (j)).
#[test]
fn tartaric_acid() {
    let tartaric = |k2: char, k3: char| {
        draw(
            &[
                ("C", zz(0).0, zz(0).1),
                ("C", zz(1).0, zz(1).1),
                ("C", zz(2).0, zz(2).1),
                ("C", zz(3).0, zz(3).1),
                ("O", zz(0).0, -1.0),
                ("O", -0.866, 0.5),
                ("O", zz(1).0, 1.5),
                ("O", zz(2).0, -1.0),
                ("O", zz(3).0, 1.5),
                ("O", zz(4).0, zz(4).1),
            ],
            &[
                (0, 1, '-'),
                (1, 2, '-'),
                (2, 3, '-'),
                (0, 4, '='),
                (0, 5, '-'),
                (1, 6, k2),
                (2, 7, k3),
                (3, 8, '='),
                (3, 9, '-'),
            ],
        )
    };
    assert_eq!(name(&tartaric('h', 'h')), "(2R,3R)-2,3-dihydroxybutanedioic acid");
    assert_eq!(name(&tartaric('w', 'w')), "(2S,3S)-2,3-dihydroxybutanedioic acid");
    assert_eq!(name(&tartaric('w', 'h')), "(2R,3S)-2,3-dihydroxybutanedioic acid");
    assert_eq!(name(&tartaric('h', 'w')), "(2R,3S)-2,3-dihydroxybutanedioic acid");
}

/// Penicillin G drawn the usual way (β-lactam left, C5 above the shared bond): (2S,5R,6R).
fn penicillin_g(c2: char, c5: char, c6: char) -> Molecule {
    let atoms = [
        ("N", 0.0, -0.5),     // 0: N1
        ("C", 0.951, -0.809), // 1: C2
        ("C", 1.539, 0.0),    // 2: C3
        ("S", 0.951, 0.809),  // 3: S4
        ("C", 0.0, 0.5),      // 4: C5
        ("C", -1.0, 0.5),     // 5: C6
        ("C", -1.0, -0.5),    // 6: C7
        ("O", -1.7, -1.2),    // 7: O on C7
        ("C", 2.3, 0.5),      // 8: methyl on C3
        ("C", 2.3, -0.5),     // 9: methyl on C3
        ("C", 1.26, -1.76),   // 10: carboxy C on C2
        ("O", 2.2, -2.1),     // 11: =O
        ("O", 0.6, -2.5),     // 12: OH
        ("H", 0.0, 1.5),      // 13: H on C5
        ("N", -1.5, 1.37),    // 14: amide N on C6
        ("C", -2.5, 1.37),    // 15: amide C=O
        ("O", -3.0, 0.5),     // 16: =O
        ("C", -3.0, 2.24),    // 17: CH2
        ("C", -4.0, 2.24),    // 18: phenyl C1
        ("C", -4.5, 3.11),    // 19
        ("C", -5.5, 3.11),    // 20
        ("C", -6.0, 2.24),    // 21
        ("C", -5.5, 1.37),    // 22
        ("C", -4.5, 1.37),    // 23
    ];
    let bonds = [
        (0, 1, '-'),
        (1, 2, '-'),
        (2, 3, '-'),
        (4, 3, '-'),
        (4, 0, '-'),
        (4, 5, '-'),
        (5, 6, '-'),
        (6, 0, '-'),
        (6, 7, '='),
        (2, 8, '-'),
        (2, 9, '-'),
        (1, 10, c2),
        (10, 11, '='),
        (10, 12, '-'),
        (4, 13, c5),
        (5, 14, c6),
        (14, 15, '-'),
        (15, 16, '='),
        (15, 17, '-'),
        (17, 18, '-'),
        (18, 19, '='),
        (19, 20, '-'),
        (20, 21, '='),
        (21, 22, '-'),
        (22, 23, '='),
        (23, 18, '-'),
    ];
    draw(&atoms, &bonds)
}

/// The full name of penicillin G (acylamino prefix per P-66.1.1.4.3).
#[test]
fn penicillin_g_full_name() {
    let constitution = "3,3-dimethyl-7-oxo-6-(2-phenylacetamido)-4-thia-1-azabicyclo[3.2.0]heptane-2-carboxylic acid";
    let natural = penicillin_g('h', 'h', 'w');
    assert_eq!(name(&natural), format!("(2S,5R,6R)-{constitution}"));
    assert_eq!(name(&mirrored(natural)), format!("(2R,5S,6S)-{constitution}"));
    // Only C6 inverted (the 6-epimer): the hydrogens trans.
    assert_eq!(name(&penicillin_g('h', 'h', 'h')), format!("(2S,5R,6S)-{constitution}"));
}

/// A drawing that does not fix a configuration gets no descriptor, and a note says why.
#[test]
fn undetermined_configurations_get_no_descriptor() {
    let cases = [
        // No wedge at the centre.
        (butan_2_x("O", '-'), "butan-2-ol", "C2"),
        // A wavy bond: the configuration is left open.
        (butan_2_x("O", '~'), "butan-2-ol", "wavy"),
        // A bold or plain hashed bond says nothing definite about a tetrahedral centre.
        (butan_2_x("O", 'b'), "butan-2-ol", "C2"),
        (butan_2_x("O", 'H'), "butan-2-ol", "C2"),
        // The wedge's narrow end is at the oxygen, so it describes the oxygen, not C2.
        (
            draw(
                &[("C", 0.0, 0.0), ("C", 0.866, 0.5), ("C", 1.732, 0.0), ("C", 2.598, 0.5), ("O", 0.866, 1.5)],
                &[(0, 1, '-'), (1, 2, '-'), (2, 3, '-'), (4, 1, 'w')],
            ),
            "butan-2-ol",
            "C2",
        ),
        // But-2-ene drawn straight: no side for the methyl groups.
        (
            draw(
                &[("C", 0.0, 0.0), ("C", 1.0, 0.0), ("C", 2.0, 0.0), ("C", 3.0, 0.0)],
                &[(0, 1, '-'), (1, 2, '='), (2, 3, '-')],
            ),
            "but-2-ene",
            "C2",
        ),
        // A wavy bond on a double bond's carbon: either isomer.
        (
            draw(
                &[("C", 0.0, 0.0), ("C", 0.866, 0.5), ("C", 1.732, 0.0), ("C", 2.598, 0.5)],
                &[(0, 1, '~'), (1, 2, '='), (2, 3, '-')],
            ),
            "but-2-ene",
            "wavy",
        ),
    ];
    for (mol, expected, why) in cases {
        let (n, notes) = noted(&mol);
        assert_eq!(n, expected);
        assert!(notes.iter().any(|t| t.contains(why)), "{expected}: notes {notes:?} lack {why:?}");
    }
}

/// A double-bond end whose ligands differ only in their own configuration (Rules 3–5): no
/// descriptor, with a note.
#[test]
fn double_bond_end_with_ligands_alike_but_for_configuration() {
    let mol = draw(
        &[
            ("C", zz(0).0, zz(0).1),
            ("C", zz(1).0, zz(1).1),
            ("C", zz(2).0, zz(2).1),
            ("C", zz(3).0, zz(3).1),
            ("C", zz(4).0, zz(4).1),
            ("O", zz(1).0, 1.5),
            ("O", zz(3).0, 1.5),
            ("C", zz(2).0, -1.0),
            ("C", zz(3).0, -1.5),
        ],
        &[(0, 1, '-'), (1, 2, '-'), (2, 3, '-'), (3, 4, '-'), (1, 5, 'w'), (3, 6, 'h'), (2, 7, '='), (7, 8, '-')],
    );
    let (_, notes) = noted(&mol);
    assert!(notes.iter().any(|t| t.contains("double bond") && t.contains("own configuration")), "{notes:?}");
}

/// No stereogenic unit, no descriptor and no note (alike ligands, small rings, P-93).
#[test]
fn no_stereogenic_unit() {
    let pentan_3_ol = chain_with(5, &[], &[("O", zz(2).0, -1.0, 2, 'w')]);
    let methylbutene = chain_with(4, &[1], &[("C", zz(1).0, 1.5, 1, '-')]);
    let butene = {
        let (a, b) = chain(4, &[0]);
        draw(&a, &b)
    };
    let hexagon: Vec<(&str, f32, f32)> = (0..6)
        .map(|k| {
            let t = std::f32::consts::PI / 3.0 * k as f32;
            ("C", t.cos(), t.sin())
        })
        .collect();
    let cyclohexene =
        draw(&hexagon, &(0..6).map(|k| (k, (k + 1) % 6, if k == 0 { '=' } else { '-' })).collect::<Vec<_>>());
    for (mol, expected) in [
        (pentan_3_ol, "pentan-3-ol"),
        (methylbutene, "2-methylbut-2-ene"),
        (butene, "but-1-ene"),
        (cyclohexene, "cyclohexene"),
    ] {
        assert_eq!(noted(&mol), (expected.to_string(), vec![]));
    }
}

/// A regular `n`-gon of carbons (atoms 0..n), radius `r`, single bonds except the `doubles`
/// (index of the first atom of each).
fn polygon(n: usize, r: f32, doubles: &[usize]) -> (Atoms, Bonds) {
    let atoms = (0..n)
        .map(|k| {
            let t = std::f32::consts::TAU / n as f32 * k as f32;
            ("C", r * t.cos(), r * t.sin())
        })
        .collect();
    let bonds = (0..n).map(|k| (k, (k + 1) % n, if doubles.contains(&k) { '=' } else { '-' })).collect();
    (atoms, bonds)
}

/// A double bond in a ring of eight or more is stereogenic (P-93.5.1.4.1); "(Z)-cyclooctene"
/// cites no locant (P-93.4.1.1).
#[test]
fn double_bond_in_a_large_ring() {
    let (a, b) = polygon(8, 1.3, &[0]);
    assert_eq!(name(&draw(&a, &b)), "(Z)-cyclooctene");
    let (a, b) = polygon(10, 1.6, &[0]);
    assert_eq!(name(&draw(&a, &b)), "(Z)-cyclodecene");
}

/// Eight-membered rings with several double bonds: no Z descriptor and no note (P-91.2.2).
#[test]
fn cis_double_bonds_of_an_eight_membered_polyene() {
    for (doubles, expected) in [
        (&[0, 2, 4, 6][..], "cycloocta-1,3,5,7-tetraene"),
        (&[1, 3, 5, 7][..], "cycloocta-1,3,5,7-tetraene"),
        (&[0, 2][..], "cycloocta-1,3-diene"),
        (&[0, 4][..], "cycloocta-1,5-diene"),
    ] {
        let (a, b) = polygon(8, 1.3, doubles);
        assert_eq!(noted(&draw(&a, &b)), (expected.to_string(), vec![]));
    }
}

/// Cyclododecene with C12 (atom 11) moved across the double bond C1=C2: E.
#[test]
fn trans_double_bond_in_a_large_ring() {
    let (mut a, b) = polygon(12, 1.9, &[0]);
    let (p, q) = ((a[0].1, a[0].2), (a[1].1, a[1].2));
    let (dx, dy) = (q.0 - p.0, q.1 - p.1);
    let (x, y) = (a[11].1 - p.0, a[11].2 - p.1);
    let t = (x * dx + y * dy) / (dx * dx + dy * dy);
    let (fx, fy) = (p.0 + t * dx, p.1 + t * dy);
    a[11] = ("C", 2.0 * fx - a[11].1, 2.0 * fy - a[11].2);
    assert_eq!(name(&draw(&a, &b)), "(E)-cyclododecene");
}

/// Where the name cites ring locants, so do the descriptors: (1Z,3Z)-cyclodeca-1,3-diene.
#[test]
fn ring_descriptors_with_locants() {
    let (a, b) = polygon(10, 1.6, &[0, 2]);
    assert_eq!(name(&draw(&a, &b)), "(1Z,3Z)-cyclodeca-1,3-diene");
}

/// Cyclonon-4-en-1-ol, hydroxy on a solid wedge pointing outward: C1 is S (C2 > C9 at the
/// third sphere), the double bond Z.
#[test]
fn ring_centre_and_double_bond() {
    let (mut a, mut b) = polygon(9, 1.5, &[3]);
    a.push(("O", 2.5, 0.0));
    b.push((0, 9, 'w'));
    let mol = draw(&a, &b);
    assert_eq!(name(&mol), "(1S,4Z)-cyclonon-4-en-1-ol");
    assert_eq!(name(&mirrored(mol)), "(1R,4Z)-cyclonon-4-en-1-ol");
}

/// A one-carbon parent cites no locant, nor does its descriptor (P-91.3, P-93.4.1.1).
#[test]
fn one_carbon_parent() {
    let methane = |x: &'static str, y: &'static str, z: &'static str| {
        draw(
            &[("C", 0.0, 0.0), (x, 0.0, 1.0), (y, -0.866, -0.5), (z, 0.866, -0.5)],
            &[(0, 1, 'w'), (0, 2, '-'), (0, 3, '-')],
        )
    };
    let mol = methane("Br", "Cl", "F");
    assert_eq!(name(&mol), "(S)-bromo(chloro)(fluoro)methane");
    assert_eq!(name(&mirrored(mol)), "(R)-bromo(chloro)(fluoro)methane");
    // Cl > F > O > H, in the same places: S.
    let mol = methane("Cl", "F", "O");
    assert_eq!(name(&mol), "(S)-chloro(fluoro)methanol");
    assert_eq!(name(&mirrored(mol)), "(R)-chloro(fluoro)methanol");
}

/// "(E)-1,2-dichloroethene": ethene cites no locant for its double bond, so neither does the
/// descriptor (P-93.4.1.1).
#[test]
fn ethene_double_bond() {
    let ethene = |cl2: (f32, f32)| {
        draw(
            &[("Cl", zz(0).0, zz(0).1), ("C", zz(1).0, zz(1).1), ("C", zz(2).0, zz(2).1), ("Cl", cl2.0, cl2.1)],
            &[(0, 1, '-'), (1, 2, '='), (2, 3, '-')],
        )
    };
    assert_eq!(name(&ethene(zz(3))), "(E)-1,2-dichloroethene");
    assert_eq!(name(&ethene((zz(2).0, -1.0))), "(Z)-1,2-dichloroethene");
}

/// (1R)-1-phenylethan-1-ol, the same in either Kekulé structure (P-92.1.4.4).
#[test]
fn phenylethanol_in_either_kekule_structure() {
    for first in [0, 1] {
        let (mut a, mut b) = polygon(6, 1.0, &[first, first + 2, first + 4]);
        // The ring to the right of the centre, its atom 3 (at the left) bonded to it.
        for atom in &mut a {
            atom.1 += 2.0;
        }
        a.extend([("C", 0.0, 0.0), ("O", -0.5, 0.866), ("C", -0.5, -0.866)]);
        b.extend([(6, 3, '-'), (6, 7, 'w'), (6, 8, '-')]);
        let mol = draw(&a, &b);
        assert_eq!(name(&mol), "(1R)-1-phenylethan-1-ol", "Kekulé {first}");
        assert_eq!(name(&mirrored(mol)), "(1S)-1-phenylethan-1-ol");
    }
}

/// Pyridin-2-yl–C*H(OH)–C(CH3)(NMe2)–CH2OH: the mean duplicate (P-92.1.4.4) makes pyridyl
/// outrank C2 in either Kekulé structure, so C* is S.
#[test]
fn mancude_heterocycle_in_either_kekule_structure() {
    let mol = |c2_n: bool| {
        // The ring: C2' (atom 0) at the centre's lower left, then N1', C6', C5', C4', C3'
        // around a centre further out.
        let (cx, cy) = (-1.732, -1.0);
        let mut atoms: Atoms = (0..6)
            .map(|k| {
                let t = (30.0 + 60.0 * k as f32).to_radians();
                (if k == 1 { "N" } else { "C" }, cx + t.cos(), cy + t.sin())
            })
            .collect();
        let doubles: [usize; 3] = if c2_n { [0, 2, 4] } else { [1, 3, 5] };
        let mut bonds: Bonds = (0..6).map(|k| (k, (k + 1) % 6, if doubles.contains(&k) { '=' } else { '-' })).collect();
        atoms.extend([
            ("C", 0.0, 0.0),     // 6: C1
            ("O", 0.0, 1.0),     // 7
            ("C", 0.866, -0.5),  // 8: C2
            ("C", 1.366, 0.366), // 9: C3
            ("O", 2.366, 0.366), // 10
            ("C", 1.866, -0.5),  // 11: the methyl group
            ("N", 0.866, -1.5),  // 12
            ("C", 0.0, -2.0),    // 13
            ("C", 1.732, -2.0),  // 14
        ]);
        bonds.extend([
            (6, 0, '-'),
            (6, 7, 'w'),
            (6, 8, '-'),
            (8, 9, '-'),
            (9, 10, '-'),
            (8, 11, '-'),
            (8, 12, '-'),
            (12, 13, '-'),
            (12, 14, '-'),
        ]);
        draw(&atoms, &bonds)
    };
    let expected = "(1S)-2-(dimethylamino)-2-methyl-1-(pyridin-2-yl)propane-1,3-diol";
    for c2_n in [true, false] {
        assert_eq!(name(&mol(c2_n)), expected, "C2'=N1' drawn: {c2_n}");
        assert_eq!(name(&mirrored(mol(c2_n))), expected.replace("(1S)", "(1R)"), "C2'=N1' drawn: {c2_n}");
    }
}

/// Cumulated ring double bonds keep their drawn duplicates (P-92.1.4.2): cyclonona-1,2-dienyl
/// outranks isopropyl, S.
#[test]
fn cumulated_ring_double_bonds_keep_their_duplicates() {
    let mol = |doubles: &[usize]| {
        let (mut a, mut b) = polygon(9, 1.5, doubles);
        a.extend([
            ("C", 2.5, 0.0),    // 9: C1
            ("O", 2.5, 1.0),    // 10
            ("C", 3.0, -0.866), // 11: C2
            ("C", 4.0, -0.866), // 12
            ("C", 2.5, -1.732), // 13
        ]);
        b.extend([(9, 0, '-'), (9, 10, 'w'), (9, 11, '-'), (11, 12, '-'), (11, 13, '-')]);
        draw(&a, &b)
    };
    for (doubles, ring) in [(&[0][..], "cyclonon-1-en-1-yl"), (&[0, 1][..], "cyclonona-1,2-dien-1-yl")] {
        let expected = format!("(1S)-1-({ring})-2-methylpropan-1-ol");
        assert_eq!(name(&mol(doubles)), expected);
        assert_eq!(name(&mirrored(mol(doubles))), expected.replace("(1S)", "(1R)"));
    }
}

/// Alike ligands without stereogenic units of their own (or with the same configurations) make
/// no unit and no Rules 3–5 note; the meso triol's pseudoasymmetric C3 keeps its note.
#[test]
fn no_pseudoasymmetric_note_without_a_stereogenic_unit_in_the_ligands() {
    let hexagon = |cx: f32, cy: f32| -> Atoms {
        (0..6)
            .map(|k| {
                let t = std::f32::consts::PI / 3.0 * k as f32 + std::f32::consts::PI / 6.0;
                ("C", cx + t.cos(), cy + t.sin())
            })
            .collect()
    };
    // 1,3-Diphenylpropan-2-ol: rings 0–5 and 6–11, the chain 12–14, O 15.
    let mut atoms = hexagon(-1.0, 1.0);
    atoms.extend(hexagon(4.5, 1.0));
    atoms.extend([("C", zz(1).0, zz(1).1), ("C", zz(2).0, zz(2).1), ("C", zz(3).0, zz(3).1), ("O", zz(2).0, -1.0)]);
    let mut bonds: Bonds = Vec::new();
    for base in [0, 6] {
        for k in 0..6 {
            bonds.push((base + k, base + (k + 1) % 6, if k % 2 == 0 { '=' } else { '-' }));
        }
    }
    bonds.extend([(12, 4, '-'), (12, 13, '-'), (13, 14, '-'), (14, 9, '-'), (13, 15, 'w')]);
    let diphenyl = draw(&atoms, &bonds);
    // 4-Hydroxycyclohexan-1-one: the ring 0–5, =O on atom 0, OH on atom 3.
    let mut atoms = hexagon(0.0, 0.0);
    atoms.extend([("O", 1.732, 1.0), ("O", -1.732, -1.0)]);
    let mut bonds: Bonds = (0..6).map(|k| (k, (k + 1) % 6, '-')).collect();
    bonds.extend([(0, 6, '='), (3, 7, 'w')]);
    let cyclohexanone = draw(&atoms, &bonds);
    // Pentane-2,3,4-triol, C2 and C4 up, their hydroxy groups above them, C3's below.
    let triol = |c4: char| {
        chain_with(5, &[], &[("O", zz(1).0, 1.5, 1, 'w'), ("O", zz(2).0, -1.0, 2, '-'), ("O", zz(3).0, 1.5, 3, c4)])
    };
    for (mol, expected) in [
        (diphenyl, "1,3-diphenylpropan-2-ol"),
        (cyclohexanone, "4-hydroxycyclohexan-1-one"),
        (triol('h'), "(2R,4R)-pentane-2,3,4-triol"),
    ] {
        assert_eq!(noted(&mol), (expected.to_string(), vec![]));
    }
    let (n, notes) = noted(&triol('w'));
    assert_eq!(n, "(2R,4S)-pentane-2,3,4-triol");
    assert!(notes.iter().any(|t| t.contains("C3") && t.contains("own configuration")), "{notes:?}");
}

/// Descriptors are given for the parent chain or ring only; a stereocentre in a substituent
/// prefix ("[(2R)-butan-2-yl]") is left out, with a note.
#[test]
fn stereocentre_in_a_substituent() {
    // Butane drawn as a zigzag, a benzene ring above C2, bonded to it by a solid wedge.
    let ring: Vec<(&str, f32, f32)> = (0..6)
        .map(|k| {
            let t = std::f32::consts::PI / 3.0 * k as f32 - std::f32::consts::PI / 2.0;
            ("C", zz(1).0 + t.cos(), 2.5 + t.sin())
        })
        .collect();
    let (mut atoms, mut bonds) = chain(4, &[]);
    let base = atoms.len();
    atoms.extend(ring);
    for k in 0..6 {
        bonds.push((base + k, base + (k + 1) % 6, if k % 2 == 0 { '=' } else { '-' }));
    }
    bonds.push((1, base, 'w'));
    let mol = draw(&atoms, &bonds);
    let (n, notes) = noted(&mol);
    assert_eq!(n, "(butan-2-yl)benzene");
    assert!(notes.iter().any(|t| t.contains("substituent")), "{notes:?}");
}

/// A centre at the end of a long chain is ranked without exhausting the stack.
#[test]
fn long_chain() {
    let mol = chain_with(1500, &[], &[("Br", 0.866, 1.5, 1, 'w')]);
    let n = name(&mol);
    assert!(n.starts_with("(2R)-2-bromo"), "{n}");
}

/// The centres of a hydrogenated fused system, the fusion atoms with their letters.
#[test]
fn fused_ring_centres() {
    let hexagon = |cx: f32| {
        [(0.0, 1.0), (0.866, 0.5), (0.866, -0.5), (0.0, -1.0), (-0.866, -0.5), (-0.866, 0.5)].map(|(x, y)| (cx + x, y))
    };
    // The left ring is benzene; the right one has C1 at its top, with a hydroxy group.
    let (left, right) = (hexagon(0.0), hexagon(1.732));
    let mut atoms: Atoms = left.iter().map(|&(x, y)| ("C", x, y)).collect();
    atoms.extend([right[0], right[1], right[2], right[3]].map(|(x, y)| ("C", x, y)));
    atoms.push(("O", 1.732, 2.0));
    let ring = |aromatic: bool| -> Bonds {
        let d = if aromatic { '=' } else { '-' };
        vec![(0, 1, '-'), (1, 2, d), (2, 3, '-'), (3, 4, d), (4, 5, '-'), (5, 0, d)]
    };
    let rest: Bonds = vec![(1, 6, '-'), (6, 7, '-'), (7, 8, '-'), (8, 9, '-'), (9, 2, '-')];
    // O > C8a > C2 > H, seen from the front (the hydroxy group is up, H down): O at the top, C8a
    // lower left, C2 lower right: anticlockwise, S.
    let tetralol = [ring(true), rest, vec![(6, 10, 'w')]].concat();
    assert_eq!(name(&draw(&atoms, &tetralol)), "(1S)-1,2,3,4-tetrahydronaphthalen-1-ol");
    assert_eq!(name(&mirrored(draw(&atoms, &tetralol))), "(1R)-1,2,3,4-tetrahydronaphthalen-1-ol");
    // C4a with a methyl group, toward the viewer; C8a=C1 and the ketone C2 are in the right ring.
    // C8a > C4 > C5 > CH3; C8a below, C4 upper right, C5 upper left: anticlockwise from the side
    // of the methyl group, so R.
    atoms[10] = ("C", 0.866, 1.5);
    atoms.push(("O", 3.464, -1.0));
    let rest: Bonds = vec![(1, 6, '-'), (6, 7, '-'), (7, 8, '-'), (8, 9, '-'), (9, 2, '='), (8, 11, '=')];
    let enone = [ring(false), rest, vec![(1, 10, 'w')]].concat();
    assert_eq!(name(&draw(&atoms, &enone)), "(4aR)-4a-methyl-4,4a,5,6,7,8-hexahydronaphthalen-2(3H)-one");
}
