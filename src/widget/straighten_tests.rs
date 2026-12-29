//! What a clean-up does to the way structures lie on the page ([`Straighten`]).

use super::ChemStructEditor;
use crate::molecule::fragment::Fragment;
use crate::molecule::{BondOrder, BondStereo, Molecule, PageObject, Straighten};

fn clean_up(editor: &mut ChemStructEditor) {
    editor.toggle_cleanup();
    while editor.poll_cleanup() {
        std::thread::yield_now();
    }
}

/// The angle of a bond to the horizontal, 0 to 90 degrees.
fn slant(mol: &Molecule, bond: u32) -> f32 {
    let b = mol.bond_by_id(bond).unwrap();
    let (p, q) = (mol.atom_by_id(b.begin).unwrap().pos, mol.atom_by_id(b.end).unwrap().pos);
    (q[1] - p[1]).abs().atan2((q[0] - p[0]).abs()).to_degrees()
}

/// How far apart in height the two atoms of a bond are, and across.
fn off(mol: &Molecule, bond: u32) -> [f32; 2] {
    let b = mol.bond_by_id(bond).unwrap();
    let (p, q) = (mol.atom_by_id(b.begin).unwrap().pos, mol.atom_by_id(b.end).unwrap().pos);
    [(q[1] - p[1]).abs(), (q[0] - p[0]).abs()]
}

const EXACT: f32 = 1e-5;

/// Turn all atoms by this many degrees about the origin.
fn slanted(mol: &mut Molecule, degrees: f32) {
    let (sin, cos) = degrees.to_radians().sin_cos();
    for a in &mut mol.atoms {
        a.pos = [a.pos[0] * cos - a.pos[1] * sin, a.pos[0] * sin + a.pos[1] * cos];
    }
}

/// The structure of a SMILES, laid out, and slanted by `degrees` about the origin.
fn drawing(smiles: &str, degrees: f32) -> ChemStructEditor {
    let mut editor = ChemStructEditor { molecule: read(smiles), ..Default::default() };
    slanted(&mut editor.molecule, degrees);
    editor
}

fn read(smiles: &str) -> Molecule {
    crate::molecule::smiles::parse_laid_out(smiles).expect("a SMILES").mol
}

/// The bond nearest to level, of equal ones the first.
fn nearest_level(mol: &Molecule) -> u32 {
    let least = mol.bonds.iter().map(|b| slant(mol, b.id)).fold(f32::INFINITY, f32::min);
    mol.bonds.iter().find(|b| slant(mol, b.id) <= least + 0.01).unwrap().id
}

fn moved_most(a: &Molecule, b: &Molecule) -> f32 {
    let far =
        |(p, q): (&crate::molecule::Atom, &crate::molecule::Atom)| (p.pos[0] - q.pos[0]).hypot(p.pos[1] - q.pos[1]);
    a.atoms.iter().zip(&b.atoms).map(far).fold(0.0, f32::max)
}

/// The bond nearest to level is exactly level after, in one undo step, and a second clean-up
/// changes nothing.
#[test]
fn a_slanted_structure_is_put_straight() {
    for (what, smiles) in [("benzene", "C1=CC=CC=C1"), ("toluene", "CC1=CC=CC=C1"), ("hexane", "CCCCCC")] {
        for degrees in [7.0, -11.0, 20.0, 97.0] {
            let mut editor = drawing(smiles, degrees);
            let before = editor.molecule.clone();
            let bond = nearest_level(&before);
            clean_up(&mut editor);
            assert!(off(&editor.molecule, bond)[0] < EXACT, "{what} by {degrees}: {}", slant(&editor.molecule, bond));
            assert_eq!(editor.undo_stack.len(), 1);
            let once = editor.molecule.clone();
            clean_up(&mut editor);
            let moved = moved_most(&once, &editor.molecule);
            assert!(moved < 0.01, "{what} by {degrees}: {moved} the second time");
            let level = |m: &Molecule| m.bonds.iter().filter(|b| off(m, b.id)[0] < EXACT).count();
            assert!(level(&editor.molecule) >= 1, "{what} by {degrees}: level still");
            editor.undo();
            editor.undo();
            assert_eq!(editor.molecule, before, "{what} by {degrees}");
        }
    }
}

/// Rings of bonds 1.5 long that stand on their points (two bonds upright each), as they are mostly
/// drawn, by where their middles are in widths and rows of a honeycomb; atoms they share are one.
fn honeycomb(middles: &[(f32, f32)]) -> Molecule {
    let mut mol = Molecule::default();
    for (x, y) in middles {
        let middle = [x * 1.5 * 3.0_f32.sqrt(), y * 2.25];
        let corner = |k: usize| {
            let angle = (60.0 * k as f32 + 30.0).to_radians();
            [middle[0] + 1.5 * angle.cos(), middle[1] + 1.5 * angle.sin()]
        };
        let ids: Vec<u32> = (0..6)
            .map(|k| mol.find_atom_near(corner(k), 0.4).unwrap_or_else(|| mol.add_atom("C".into(), corner(k), 0)))
            .collect();
        for k in 0..6 {
            if mol.bond_between(ids[k], ids[(k + 1) % 6]).is_none() {
                mol.add_bond(ids[k], ids[(k + 1) % 6], BondOrder::Single);
            }
        }
    }
    mol
}

/// How drawings with no level bond come out: turned by up to 30 degrees, for there is no exception.
#[test]
fn what_the_default_does_to_common_drawings() {
    let zigzag = |n: usize| {
        let mut mol = Molecule::default();
        let ids: Vec<u32> = (0..n)
            .map(|k| mol.add_atom("C".into(), [k as f32 * 1.299, if k % 2 == 0 { 0.0 } else { -0.75 }], 0))
            .collect();
        for w in ids.windows(2) {
            mol.add_bond(w[0], w[1], BondOrder::Single);
        }
        mol
    };
    let hang = |mut mol: Molecule, at: [f32; 2], to: [f32; 2]| {
        let from = mol.find_atom_near(at, 0.4).unwrap();
        let new = mol.add_atom("C".into(), to, 0);
        mol.add_bond(from, new, BondOrder::Single);
        mol
    };
    let biphenyl = {
        // One over the other: the bond between them upright.
        let mut mol = honeycomb(&[(0.0, 0.0), (0.0, 2.0)]);
        let [a, b] = [1.5, 3.0].map(|y| mol.find_atom_near([0.0, y], 0.4).unwrap());
        mol.add_bond(a, b, BondOrder::Single);
        mol
    };
    for (what, mol, turned) in [
        ("hexane, zigzag along x", zigzag(6), 30.0),
        ("benzene with upright bonds", honeycomb(&[(0.0, 0.0)]), 30.0),
        ("toluene, its methyl on top", hang(honeycomb(&[(0.0, 0.0)]), [0.0, -1.5], [0.0, -3.0]), 30.0),
        ("biphenyl, one ring over the other", biphenyl, 30.0),
        ("naphthalene, side by side", honeycomb(&[(0.0, 0.0), (1.0, 0.0)]), 30.0),
        ("four rings as in a steroid", honeycomb(&[(0.0, 0.0), (1.0, 0.0), (1.5, -1.0), (2.5, -1.0)]), 30.0),
    ] {
        let mut editor = ChemStructEditor { molecule: mol.clone(), ..Default::default() };
        let bond = nearest_level(&mol);
        assert!((slant(&mol, bond) - 30.0).abs() < 0.1, "{what}: none is level");
        clean_up(&mut editor);
        assert!(off(&editor.molecule, bond)[0] < EXACT, "{what}");
        // The turn, by the way from the first atom to the last.
        let way = |m: &Molecule| {
            let (p, q) = (m.atoms[0].pos, m.atoms[m.atoms.len() - 1].pos);
            (q[1] - p[1]).atan2(q[0] - p[0]).to_degrees()
        };
        let by = (way(&editor.molecule) - way(&mol) + 180.0).rem_euclid(360.0) - 180.0;
        println!("{what}: turned by {by:.1} degrees");
        assert!((by.abs() - turned).abs() < 1.0, "{what}: by {by}");
    }
}

/// One bond selected, or its two atoms, is made level or upright, whichever is nearer, its whole
/// structure with it, whatever the setting.
#[test]
fn the_selected_bond_is_the_straight_one() {
    for setting in [Straighten::Level, Straighten::Upright, Straighten::Off] {
        for by_atoms in [false, true] {
            for (degrees, upright) in [(20.0, false), (-35.0, false), (65.0, true), (-80.0, true)] {
                let mut editor = drawing("CCCCCC", 0.0);
                let bond = editor.molecule.bonds[2].id;
                let b = editor.molecule.bonds[2].clone();
                let d = {
                    let at = |id| editor.molecule.atom_by_id(id).unwrap().pos;
                    let (p, q) = (at(b.begin), at(b.end));
                    (q[1] - p[1]).atan2(q[0] - p[0]).to_degrees()
                };
                slanted(&mut editor.molecule, degrees - d);
                editor.straighten = setting;
                // Another structure, which is not cleaned up.
                editor.molecule.add_atom("N".into(), [20.0, 0.0], 0);
                if by_atoms {
                    editor.selected_atoms.extend([b.begin, b.end]);
                } else {
                    editor.selected_bonds.insert(bond);
                }
                clean_up(&mut editor);
                let [dy, dx] = off(&editor.molecule, bond);
                assert!(if upright { dx } else { dy } < EXACT, "{setting:?} at {degrees}: {dx} {dy}");
                assert_eq!(editor.molecule.atoms.last().unwrap().pos, [20.0, 0.0]);
            }
        }
    }
}

/// Each structure turns about its own middle by its own bond.
#[test]
fn structures_turn_each_on_their_own() {
    let mut editor = drawing("C1=CC=CC=C1", 7.0);
    let mut other = read("CC1=CC=CC=C1");
    slanted(&mut other, -9.0);
    let mut bonds = vec![nearest_level(&editor.molecule)];
    let ids: std::collections::HashMap<u32, u32> = other
        .atoms
        .iter()
        .map(|a| (a.id, editor.molecule.add_atom(a.element.clone(), [a.pos[0] + 12.0, a.pos[1]], 0)))
        .collect();
    let level = nearest_level(&other);
    for b in &other.bonds {
        let id = editor.molecule.add_bond(ids[&b.begin], ids[&b.end], b.order.clone());
        if b.id == level {
            bonds.push(id);
        }
    }
    let whole = editor.molecule.clone();
    clean_up(&mut editor);
    for bond in &bonds {
        assert!(off(&editor.molecule, *bond)[0] < EXACT);
    }
    // One of them selected whole: that one alone.
    let mut editor = ChemStructEditor { molecule: whole.clone(), ..Default::default() };
    editor.selected_atoms.extend(ids.values());
    clean_up(&mut editor);
    assert!(off(&editor.molecule, bonds[1])[0] < EXACT);
    assert_eq!(off(&editor.molecule, bonds[0]), off(&whole, bonds[0]));
}

/// Part of a structure is cleaned up where it is joined to the rest.
#[test]
fn part_of_a_structure_is_not_turned() {
    let mut editor = drawing("CCCCCCCC", 10.0);
    let ids: Vec<u32> = editor.molecule.atoms.iter().map(|a| a.id).collect();
    let before = editor.molecule.clone();
    editor.selected_atoms.extend(&ids[..3]);
    clean_up(&mut editor);
    for id in &ids[3..] {
        assert_eq!(editor.molecule.atom_by_id(*id).unwrap().pos, before.atom_by_id(*id).unwrap().pos);
    }
    let bond = nearest_level(&before);
    assert!((slant(&editor.molecule, bond) - slant(&before, bond)).abs() < 5.0);
}

#[test]
fn the_setting_chooses_upright_or_nothing() {
    let mut plain = drawing("CCCCCC", 7.0);
    plain.straighten = Straighten::Off;
    let bond = nearest_level(&plain.molecule);
    clean_up(&mut plain);
    assert!(off(&plain.molecule, bond)[0] > 0.01, "as it is computed: {}", slant(&plain.molecule, bond));

    let mut upright = drawing("CCCCCC", 40.0);
    upright.straighten = Straighten::Upright;
    let mol = &upright.molecule;
    let steepest = mol.bonds.iter().max_by(|a, b| slant(mol, a.id).total_cmp(&slant(mol, b.id))).unwrap().id;
    clean_up(&mut upright);
    assert!(off(&upright.molecule, steepest)[1] < EXACT);
}

/// Stopped half way, what has been reached so far is straight already.
#[test]
fn stopped_half_way_it_is_straight_too() {
    let mut editor = drawing("CC12CCC3C(CCC4=CC(=O)CCC34C)C1CCC2O", 13.0);
    let bond = nearest_level(&editor.molecule);
    editor.toggle_cleanup();
    editor.poll_cleanup();
    if editor.is_cleaning() {
        editor.toggle_cleanup();
    }
    while editor.poll_cleanup() {
        std::thread::yield_now();
    }
    assert!(off(&editor.molecule, bond)[0] < EXACT);
    assert_eq!(editor.undo_stack.len(), 1);
}

/// Wedges keep their bonds and ends, and the configuration stays; brackets, a curly arrow and a
/// ring's fill are of the atoms, and a lone pair beside one turns along.
#[test]
fn what_is_on_a_structure_turns_with_it() {
    use crate::molecule::{ShapeKind, SymbolKind};
    let mut editor = drawing("CC(O)CC", 0.0);
    let mol = &mut editor.molecule;
    let centre = mol.atoms[1].id;
    let bond = mol.bonds.iter().find(|b| b.begin == mol.atoms[2].id || b.end == mol.atoms[2].id).unwrap().id;
    let b = mol.bond_by_id_mut(bond).unwrap();
    if b.begin != centre {
        std::mem::swap(&mut b.begin, &mut b.end);
    }
    b.stereo = BondStereo::WedgeUp;
    slanted(mol, 17.0);
    let oxygen = mol.atoms[2].clone();
    let [from, to] = super::interact::beside_atom(&editor, oxygen.id).unwrap();
    let shape = crate::molecule::PageShape::new(ShapeKind::Symbol(SymbolKind::LonePair), from, to, &editor.molecule);
    let pair = editor.molecule.push_object(PageObject::Shape(shape));
    let before = editor.molecule.clone();
    let name = |m: &Molecule| crate::naming::iupac_name(m).name().expect("a name").to_string();
    assert!(name(&before).contains("(2"), "with its configuration: {}", name(&before));
    let beside = |m: &Molecule| {
        let at = m.object_by_id(pair).unwrap().key_points()[0];
        let o = m.atom_by_id(oxygen.id).unwrap().pos;
        (at[0] - o[0]).hypot(at[1] - o[1])
    };
    clean_up(&mut editor);
    assert_eq!(name(&editor.molecule), name(&before));
    assert_eq!(editor.molecule.bonds, before.bonds);
    assert!(
        (beside(&editor.molecule) - beside(&before)).abs() < 0.3,
        "{} {}",
        beside(&before),
        beside(&editor.molecule)
    );
}

/// The clean-up of a scheme turns its structures by the same rule, and what lay straight in the
/// drawing is what is straight after; the arrow stays.
#[test]
fn a_scheme_is_put_straight_as_well() {
    let mut editor = drawing("CC1=CC=CC=C1", 8.0);
    let mut bonds = vec![nearest_level(&editor.molecule)];
    editor.molecule.add_arrow([6.0, 0.0], [10.0, 0.0], crate::molecule::ArrowKind::Reaction);
    let first = editor.molecule.add_atom("C".into(), [14.0, 0.0], 0);
    editor.molecule.insert_fragment(&Fragment::benzene(), first, 0.2, false);
    // Nothing of the toluene is in it: it would lie as that does.
    for a in editor.molecule.atoms.iter_mut().skip(7) {
        a.element = "N".into();
    }
    let mol = &editor.molecule;
    let product = mol.bonds.iter().skip(7).min_by(|a, b| slant(mol, a.id).total_cmp(&slant(mol, b.id)));
    bonds.push(product.unwrap().id);
    assert!(editor.cleanup_reaction());
    for bond in &bonds {
        assert!(off(&editor.molecule, *bond)[0] < EXACT, "{}", slant(&editor.molecule, *bond));
    }
    let once = editor.molecule.clone();
    editor.cleanup_reaction();
    assert!(moved_most(&once, &editor.molecule) < 0.01);
}

/// A structure of two atoms, both selected, is one bond selected.
#[test]
fn ethane_is_one_bond() {
    let mut editor = ChemStructEditor::default();
    let a = editor.molecule.add_atom("C".into(), [0.0, 0.0], 0);
    let b = editor.molecule.add_atom("C".into(), [0.4, 1.4], 0);
    let bond = editor.molecule.add_bond(a, b, BondOrder::Single);
    editor.selected_atoms.extend([a, b]);
    clean_up(&mut editor);
    assert!(off(&editor.molecule, bond)[1] < EXACT, "nearer to upright");
}
