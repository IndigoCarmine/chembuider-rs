//! The lines of multiple bonds in structures turned in 3D: a double bond's second line, a
//! centred double bond's two and a triple bond's outer two are laid out in the structure's own
//! plane, as the flat drawing has them, and turned and projected with the atoms.
//!
//! `tests/fixtures/flat_golden/bond_geometry.txt` is what the bond geometry of flat drawings
//! was in the commit before (every stroke and fill point as the bits of its `f32`s), so a test
//! comparing it shows that a flat drawing is drawn as before, bit for bit. Run with
//! `BLESS_BOND_GEOMETRY=1` to write it anew.

use chembuider_rs::config::StyleConfig;
use chembuider_rs::egui::{self, Pos2, Vec2};
use chembuider_rs::molecule::cdx::{read_cdx, read_cdxml};
use chembuider_rs::molecule::depth::{self, Rotation3};
use chembuider_rs::widget::SCALE_FACTOR;
use chembuider_rs::widget::scene::{MoleculeScene, RenderTransform};
use chembuider_rs::{BondOrder, BondStereo, DoublePosition, Molecule};
use std::fmt::Write as _;
use std::path::Path;

fn fixtures() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures"))
}

fn fonts() -> egui::epaint::text::Fonts {
    egui::epaint::text::Fonts::new(
        egui::epaint::text::TextOptions::default(),
        egui::FontDefinitions::default(),
    )
}

fn scene(mol: &Molecule, xf: RenderTransform) -> MoleculeScene {
    let mut fonts = fonts();
    let mut view = fonts.with_pixels_per_point(1.0);
    MoleculeScene::build(mol, &StyleConfig::default(), xf, |j| view.layout_job(j))
}

const EXPORT: RenderTransform = RenderTransform {
    coord_scale: SCALE_FACTOR,
    offset: Vec2::ZERO,
    visual_scale: 1.0,
};

/// A zoomed, panned editor view.
const EDITOR: RenderTransform = RenderTransform {
    coord_scale: SCALE_FACTOR * 1.7,
    offset: Vec2::new(13.5, -7.25),
    visual_scale: 1.7,
};

/// A flat drawing with every kind of multiple bond: a ring with a substituent and labels, a
/// chain with a cis and a trans double bond, a carbonyl, a nitrile, a lone ethene, double bonds
/// placed by hand, a quadruple bond and a double bond trimmed at two labels.
fn flat_molecule() -> Molecule {
    let mut m = Molecule::default();
    let ring: Vec<u32> = (0..6)
        .map(|k| {
            let a = std::f32::consts::TAU * k as f32 / 6.0 + 0.3;
            m.add_atom("C".into(), [1.5 * a.cos(), 1.5 * a.sin()], 0)
        })
        .collect();
    for k in 0..6 {
        let order = if k % 2 == 0 {
            BondOrder::Double
        } else {
            BondOrder::Single
        };
        m.add_bond(ring[k], ring[(k + 1) % 6], order);
    }
    let me = m.add_atom("C".into(), [3.2, 0.9], 0);
    m.add_bond(ring[0], me, BondOrder::Single);
    let oh = m.add_atom("O".into(), [-3.0, -0.6], 0);
    m.add_bond(ring[3], oh, BondOrder::Single);
    // A chain: C-C=C-C (cis), C=C trans, a carbonyl and a nitrile.
    let c: Vec<u32> = [
        [5.0, 0.0],
        [6.3, 0.75],
        [7.6, 0.0],
        [8.9, 0.75],
        [10.2, 0.0],
        [11.5, 0.75],
    ]
    .iter()
    .map(|&p| m.add_atom("C".into(), p, 0))
    .collect();
    m.add_bond(c[0], c[1], BondOrder::Single);
    m.add_bond(c[1], c[2], BondOrder::Double);
    m.add_bond(c[2], c[3], BondOrder::Single);
    m.add_bond(c[3], c[4], BondOrder::Double);
    m.add_bond(c[4], c[5], BondOrder::Single);
    let o = m.add_atom("O".into(), [6.3, 2.25], 0);
    m.add_bond(c[1], o, BondOrder::Single);
    let o2 = m.add_atom("O".into(), [8.9, 2.25], 0);
    m.add_bond(c[3], o2, BondOrder::Double);
    let n = m.add_atom("N".into(), [12.8, 1.5], 0);
    m.add_bond(c[5], n, BondOrder::Triple);
    // A lone ethene, double bonds placed by hand, a quadruple bond.
    let e1 = m.add_atom("C".into(), [0.0, 4.0], 0);
    let e2 = m.add_atom("C".into(), [1.3, 4.6], 0);
    m.add_bond(e1, e2, BondOrder::Double);
    for (k, position) in [
        DoublePosition::Left,
        DoublePosition::Right,
        DoublePosition::Center,
    ]
    .into_iter()
    .enumerate()
    {
        let x = 3.0 + 2.0 * k as f32;
        let a = m.add_atom("C".into(), [x, 4.0], 0);
        let b = m.add_atom("C".into(), [x + 1.2, 4.7], 0);
        let s = m.add_atom("C".into(), [x + 1.2, 6.2], 0);
        let id = m.add_bond(a, b, BondOrder::Double);
        m.bond_by_id_mut(id).unwrap().double_position = position;
        m.add_bond(b, s, BondOrder::Single);
    }
    let q1 = m.add_atom("Mo".into(), [10.0, 4.0], 0);
    let q2 = m.add_atom("Mo".into(), [11.5, 4.0], 0);
    m.add_bond(q1, q2, BondOrder::Quadruple);
    let w1 = m.add_atom("C".into(), [0.0, 7.0], 0);
    let w2 = m.add_atom("C".into(), [1.5, 7.0], 0);
    let w = m.add_bond(w1, w2, BondOrder::Single);
    m.bond_by_id_mut(w).unwrap().stereo = BondStereo::WedgeUp;
    let s1 = m.add_atom("S".into(), [3.0, 7.0], 0);
    let s2 = m.add_atom("N".into(), [4.2, 7.9], 0);
    m.add_bond(s1, s2, BondOrder::Double);
    m
}

/// The flat drawings the golden file has, by name.
fn flat_drawings() -> Vec<(&'static str, Molecule)> {
    let mut out = vec![("flat_molecule", flat_molecule())];
    for name in [
        "chemdraw25_reaction.cdxml",
        "scheme_two_rows.cdxml",
        "chemdraw_symbol_text.cdxml",
    ] {
        let xml = std::fs::read_to_string(fixtures().join(name)).unwrap();
        out.push((name, read_cdxml(&xml).unwrap().molecule));
    }
    for name in [
        "chemdraw26_benzene.cdx",
        "chemdraw_real.cdx",
        "chemdraw26_charge_stereo.cdx",
        "chemdraw26_abbreviations.cdx",
        "chemdraw25_analysis.cdx",
    ] {
        let bytes = std::fs::read(fixtures().join(name)).unwrap();
        out.push((name, read_cdx(&bytes).unwrap().molecule));
    }
    out
}

fn bits(p: egui::Pos2) -> String {
    format!("{:08x},{:08x}", p.x.to_bits(), p.y.to_bits())
}

/// The bond geometry of `mol` under `xf`, one line per stroke and fill.
fn bond_geometry(mol: &Molecule, xf: RenderTransform) -> String {
    let mut out = String::new();
    for bond in scene(mol, xf).bonds {
        for s in &bond.strokes {
            writeln!(
                out,
                "{} s {} {} {:08x}",
                bond.bond_id,
                bits(s.a),
                bits(s.b),
                s.width.to_bits()
            )
            .unwrap();
        }
        for f in &bond.fills {
            let points: Vec<String> = f.iter().map(|p| bits(*p)).collect();
            writeln!(out, "{} f {}", bond.bond_id, points.join(" ")).unwrap();
        }
    }
    out
}

fn flat_geometry() -> String {
    let mut out = String::new();
    for (name, mol) in flat_drawings() {
        assert!(!mol.has_depth(), "{name} is flat");
        for (view, xf) in [("export", EXPORT), ("editor", EDITOR)] {
            writeln!(out, "# {name} {view}").unwrap();
            out.push_str(&bond_geometry(&mol, xf));
        }
    }
    out
}

/// A flat drawing's bonds are drawn bit for bit as before depths existed.
#[test]
fn flat_drawings_are_drawn_as_before() {
    let path = fixtures().join("flat_golden/bond_geometry.txt");
    let now = flat_geometry();
    if std::env::var_os("BLESS_BOND_GEOMETRY").is_some() {
        std::fs::write(&path, &now).unwrap();
    }
    let golden = std::fs::read_to_string(&path)
        .unwrap()
        .replace("\r\n", "\n");
    assert!(now == golden, "the bond geometry of flat drawings changed");
}

// ─── Structures turned in 3D ──────────────────────────────────────────────────

/// `mol` with every atom turned in space by `r` about the centroid.
fn turned(mol: &Molecule, r: &Rotation3) -> Molecule {
    let mut m = mol.clone();
    let ids: Vec<u32> = m.atoms.iter().map(|a| a.id).collect();
    assert!(m.rotate_atoms_3d(&ids, r));
    m
}

/// `mol` without its depths: what was drawn before depths were looked at.
fn flattened(mol: &Molecule) -> Molecule {
    let mut m = mol.clone();
    for a in &mut m.atoms {
        a.z = None;
    }
    m
}

/// Where a point `p` of the flat drawing of `mol` (pixels under [`EXPORT`], in the page's
/// plane) goes on screen when `mol` is turned by `r`, as [`turned`] turns it.
fn turn_point(mol: &Molecule, r: &Rotation3, p: Pos2) -> Pos2 {
    let n = mol.atoms.len() as f32;
    let c = mol.atoms.iter().fold([0.0_f32; 2], |s, a| {
        [s[0] + a.pos[0] / n, s[1] + a.pos[1] / n]
    });
    let c = [c[0] * SCALE_FACTOR, c[1] * SCALE_FACTOR];
    let d = depth::apply(r, [p.x - c[0], p.y - c[1], 0.0]);
    Pos2::new(c[0] + d[0], c[1] + d[1])
}

fn close(a: Pos2, b: Pos2) -> bool {
    (a - b).length() < 1e-2
}

/// Benzene as a flat-topped hexagon (y down), its bonds 1-2, 3-4 and 5-0 double; 1-2 lies
/// along x, below the centre.
fn benzene() -> Molecule {
    let mut m = Molecule::default();
    let ring: Vec<u32> = (0..6)
        .map(|k| {
            let a = std::f32::consts::TAU * k as f32 / 6.0;
            m.add_atom("C".into(), [2.0 + 1.5 * a.cos(), 1.0 + 1.5 * a.sin()], 0)
        })
        .collect();
    for k in 0..6 {
        let order = if k % 2 == 1 {
            BondOrder::Double
        } else {
            BondOrder::Single
        };
        m.add_bond(ring[k], ring[(k + 1) % 6], order);
    }
    m
}

/// The double bond `begin`–`end` of `mol`.
fn bond_between(mol: &Molecule, begin: usize, end: usize) -> u32 {
    let (a, b) = (mol.atoms[begin].id, mol.atoms[end].id);
    mol.bonds
        .iter()
        .find(|bd| (bd.begin, bd.end) == (a, b) || (bd.begin, bd.end) == (b, a))
        .unwrap()
        .id
}

fn strokes_of(scene: &MoleculeScene, bond: u32) -> Vec<(Pos2, Pos2)> {
    let b = scene
        .bonds
        .iter()
        .find(|b| b.bond_id == bond)
        .expect("the bond is drawn");
    b.strokes.iter().map(|s| (s.a, s.b)).collect()
}

/// Every stroke of `flat` (the flat drawing's scene) turned by `r` is the same stroke of the
/// scene of `mol` turned by `r`.
fn assert_lines_turn_with_the_atoms(mol: &Molecule, r: &Rotation3) {
    let flat = scene(mol, EXPORT);
    let now = scene(&turned(mol, r), EXPORT);
    assert_eq!(flat.bonds.len(), now.bonds.len());
    for (f, t) in flat.bonds.iter().zip(&now.bonds) {
        assert_eq!(f.strokes.len(), t.strokes.len());
        // A centred double bond turned to show its back has its two lines the other way about.
        for fs in &f.strokes {
            let (a, b) = (turn_point(mol, r, fs.a), turn_point(mol, r, fs.b));
            assert!(
                t.strokes.iter().any(|ts| close(ts.a, a) && close(ts.b, b)),
                "bond {}: no line {a:?}–{b:?} in {:?}",
                t.bond_id,
                t.strokes
            );
        }
    }
}

/// Turning a flat drawing by nothing gives it depths (all 0) and draws it as it was: its
/// lines are laid out in space then, the same as on the page.
#[test]
fn a_drawing_turned_by_nothing_is_drawn_as_it_was() {
    for mol in [benzene(), flat_molecule()] {
        let still = turned(&mol, &depth::IDENTITY);
        assert!(still.has_depth());
        for xf in [EXPORT, EDITOR] {
            assert_eq!(
                bond_geometry(&still, xf),
                bond_geometry(&flattened(&still), xf)
            );
        }
        let (before, after) = (scene(&mol, EXPORT), scene(&still, EXPORT));
        for (b, a) in before.bonds.iter().zip(&after.bonds) {
            for (sb, sa) in b.strokes.iter().zip(&a.strokes) {
                assert!(close(sb.a, sa.a) && close(sb.b, sa.b));
            }
        }
    }
}

/// A benzene ring tilted by 60° about the screen's horizontal axis: its inner lines are its
/// flat drawing's turned with it, inside the squashed ring, and foreshortened as it is.
#[test]
fn a_tilted_rings_inner_lines_turn_with_it() {
    let mol = benzene();
    let off = StyleConfig::default().double_bond_offset;
    let tilt = std::f32::consts::FRAC_PI_3;
    for (axis, spacing) in [([1.0, 0.0, 0.0], off * tilt.cos()), ([0.0, 1.0, 0.0], off)] {
        let r = depth::axis_angle(axis, tilt);
        assert_lines_turn_with_the_atoms(&mol, &r);

        let t = turned(&mol, &r);
        let now = scene(&t, EXPORT);
        let ring: Vec<Pos2> = t
            .atoms
            .iter()
            .map(|a| Pos2::new(a.pos[0], a.pos[1]) * SCALE_FACTOR)
            .collect();
        let centre = ring.iter().fold(Pos2::ZERO, |s, p| s + p.to_vec2() / 6.0);
        // Inside the squashed hexagon: on the centre's side of every edge.
        let inside = |p: Pos2| {
            (0..6).all(|k| {
                let (a, b) = (ring[k], ring[(k + 1) % 6]);
                let side = |q: Pos2| (b - a).x * (q - a).y - (b - a).y * (q - a).x;
                side(p) * side(centre) > 0.0
            })
        };
        for (i, j) in [(1, 2), (3, 4), (5, 0)] {
            let lines = strokes_of(&now, bond_between(&t, i, j));
            assert_eq!(lines.len(), 2);
            let (inner_a, inner_b) = lines[1];
            assert!(
                inside(inner_a) && inside(inner_b),
                "{axis:?}: bond {i}-{j}'s inner line {:?}",
                lines[1]
            );
        }
        // The bond 1-2 lies along x: turned about x its inner line comes closer by cos 60°,
        // turned about y (along the screen's vertical) it keeps its distance.
        let (main_a, main_b) = strokes_of(&now, bond_between(&t, 1, 2))[0];
        let (inner_a, inner_b) = strokes_of(&now, bond_between(&t, 1, 2))[1];
        let dir = (main_b - main_a).normalized();
        let distance = |p: Pos2| (dir.x * (p - main_a).y - dir.y * (p - main_a).x).abs();
        for p in [inner_a, inner_b] {
            assert!(
                (distance(p) - spacing).abs() < 1e-3,
                "{axis:?}: {} is not {spacing}",
                distance(p)
            );
        }
    }
}

/// A ring seen edge on draws its inner lines on its bonds' lines, all finite.
#[test]
fn a_ring_seen_edge_on_draws_its_lines_on_the_bonds() {
    let mol = benzene();
    for axis in [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [1.0, 1.0, 0.0]] {
        let t = turned(&mol, &depth::axis_angle(axis, std::f32::consts::FRAC_PI_2));
        let now = scene(&t, EXPORT);
        for b in &now.bonds {
            for s in &b.strokes {
                assert!(
                    s.a.x.is_finite()
                        && s.a.y.is_finite()
                        && s.b.x.is_finite()
                        && s.b.y.is_finite()
                );
            }
            if let [(ma, mb), (ia, ib)] = strokes_of(&now, b.bond_id)[..] {
                let dir = (mb - ma).normalized();
                for p in [ia, ib] {
                    assert!(
                        (dir.x * (p - ma).y - dir.y * (p - ma).x).abs() < 1e-2,
                        "{axis:?}: {p:?} is off the bond"
                    );
                }
            }
        }
    }
}

/// Toluene and propene (a double bond with neighbours on one end only) and a trans double
/// bond (centred, both lines turned) tilted in space: their lines are their flat drawing's
/// turned with them.
#[test]
fn double_bonds_with_neighbours_on_one_end_or_centred_turn_with_the_atoms() {
    let mut toluene = benzene();
    let c0 = toluene.atoms[0].id;
    let me = toluene.add_atom("C".into(), [5.0, 1.0], 0);
    toluene.add_bond(c0, me, BondOrder::Single);

    let mut propene = Molecule::default();
    let a = propene.add_atom("C".into(), [0.0, 0.0], 0);
    let b = propene.add_atom("C".into(), [1.3, 0.75], 0);
    let c = propene.add_atom("C".into(), [2.6, 0.0], 0);
    propene.add_bond(a, b, BondOrder::Double);
    propene.add_bond(b, c, BondOrder::Single);

    let mut butene = propene.clone();
    let d = butene.add_atom("C".into(), [-1.3, 0.75], 0);
    butene.add_bond(d, a, BondOrder::Single);
    assert_eq!(
        strokes_of(&scene(&butene, EXPORT), butene.bonds[0].id).len(),
        2
    );

    for mol in [toluene, propene, butene] {
        for (axis, angle) in [
            ([1.0, 0.0, 0.0], std::f32::consts::FRAC_PI_3),
            ([0.3, 1.0, 0.2], 0.8),
            ([1.0, -0.5, 0.0], 2.4),
        ] {
            assert_lines_turn_with_the_atoms(&mol, &depth::axis_angle(axis, angle));
        }
    }
}

/// A C=O's inner line, trimmed at the O's label on screen, still lies where the flat drawing's
/// turned with the structure goes: beside the bond on the side of the carbon's neighbour, by
/// the flat offset turned in space.
#[test]
fn a_carbonyls_inner_line_turns_with_the_atoms() {
    let mut mol = Molecule::default();
    let c1 = mol.add_atom("C".into(), [0.0, 0.0], 0);
    let c2 = mol.add_atom("C".into(), [1.3, 0.75], 0);
    let o = mol.add_atom("O".into(), [1.3, 2.25], 0);
    mol.add_bond(c1, c2, BondOrder::Single);
    let co = mol.add_bond(c2, o, BondOrder::Double);
    let flat = strokes_of(&scene(&mol, EXPORT), co);
    // The flat inner line's offset from the bond (towards the methyl, to the left).
    let offset = flat[1].0 - flat[0].0;
    let offset = offset
        - (flat[0].1 - flat[0].0).normalized() * offset.dot((flat[0].1 - flat[0].0).normalized());
    assert!(offset.x < 0.0);
    for (axis, angle) in [
        ([1.0, 0.0, 0.0], std::f32::consts::FRAC_PI_3),
        ([0.0, 1.0, 0.0], std::f32::consts::FRAC_PI_3),
        ([0.3, 1.0, 0.2], 0.8),
    ] {
        let r = depth::axis_angle(axis, angle);
        let lines = strokes_of(&scene(&turned(&mol, &r), EXPORT), co);
        let moved = depth::apply(&r, [offset.x, offset.y, 0.0]);
        let (ma, mb) = (
            lines[0].0 + Vec2::new(moved[0], moved[1]),
            lines[0].1 + Vec2::new(moved[0], moved[1]),
        );
        let dir = (mb - ma).normalized();
        for p in [lines[1].0, lines[1].1] {
            assert!(
                (dir.x * (p - ma).y - dir.y * (p - ma).x).abs() < 1e-2,
                "{axis:?}: {p:?} is off {ma:?}–{mb:?}"
            );
        }
    }
}

/// A bond with no neighbour off its line has no plane of its own: a lone ethene or O₂ and a
/// nitrile turned in space are drawn as their projection would be drawn flat, their lines
/// square to the bond on screen.
#[test]
fn a_bond_without_a_plane_keeps_its_lines_square_to_it_on_screen() {
    let mut mol = Molecule::default();
    let a = mol.add_atom("C".into(), [0.0, 0.0], 0);
    let b = mol.add_atom("C".into(), [1.3, 0.75], 0);
    mol.add_bond(a, b, BondOrder::Double);
    let o1 = mol.add_atom("O".into(), [4.0, 0.0], 0);
    let o2 = mol.add_atom("O".into(), [5.5, 0.0], 0);
    mol.add_bond(o1, o2, BondOrder::Double);
    let c = mol.add_atom("C".into(), [0.0, 3.0], 0);
    let n1 = mol.add_atom("C".into(), [1.5, 3.0], 0);
    let n = mol.add_atom("N".into(), [3.0, 3.0], 0);
    mol.add_bond(c, n1, BondOrder::Single);
    mol.add_bond(n1, n, BondOrder::Triple);
    let t = turned(&mol, &depth::axis_angle([0.3, 1.0, 0.2], 0.8));
    assert!(t.has_depth());
    for xf in [EXPORT, EDITOR] {
        assert_eq!(bond_geometry(&t, xf), bond_geometry(&flattened(&t), xf));
    }
}
