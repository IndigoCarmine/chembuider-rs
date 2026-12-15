//! Structures turned in 3D (ChemDraw's 3D rotation tool): each node of such a structure has
//! `xyz` besides `p`, with the same x and y. The depth is read into `Atom::z`, kept through
//! edits that move the drawing in its plane, and written back on every node of the structure,
//! so ChemDraw can turn it on after a save here. A flat drawing is written as before.
//!
//! `chemdraw26_3d_rotated.cdxml` is diphenylmethane turned in 3D by ChemDraw 26.1.

mod common {
    pub mod flat_outputs;
}

use chembuider_rs::molecule::cdx::{
    SCALE, cdxml_document, cdxml_of_document, merge_into_cdx, read_cdx, read_cdxml,
};
use chembuider_rs::molecule::cdx_codec::{self, CdxObject};
use chembuider_rs::molecule::cleanup::cleanup_2d;
use chembuider_rs::molecule::depth;
use chembuider_rs::{BondOrder, ChemStructEditor, Molecule};
use std::path::Path;

const NODE: u16 = 0x8004;
const P: u16 = 0x0200;
const XYZ: u16 = 0x0201;

fn fixtures() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures"))
}

fn sample_xml() -> String {
    std::fs::read_to_string(fixtures().join("chemdraw26_3d_rotated.cdxml")).unwrap()
}

/// The sample as the app opens it: the document (as CDX) and the molecule read from it.
fn open_sample() -> (Vec<u8>, Molecule) {
    let xml = sample_xml();
    let original = cdx_codec::write(&cdxml_document(&xml).unwrap());
    (original, read_cdxml(&xml).unwrap().molecule)
}

fn i32_at(v: &[u8], i: usize) -> i32 {
    i32::from_le_bytes(v[i..i + 4].try_into().unwrap())
}

/// Every node in `obj`: its `p` (x, y) and its `xyz` (x, y, z), raw CDX units.
fn nodes(obj: &CdxObject, out: &mut Vec<([i32; 2], Option<[i32; 3]>)>) {
    if obj.tag == NODE
        && let Some(p) = obj.prop(P)
    {
        let xyz = obj
            .prop(XYZ)
            .map(|v| [i32_at(v, 0), i32_at(v, 4), i32_at(v, 8)]);
        out.push(([i32_at(p, 4), i32_at(p, 0)], xyz));
    }
    for c in &obj.children {
        nodes(c, out);
    }
}

fn nodes_of(doc: &CdxObject) -> Vec<([i32; 2], Option<[i32; 3]>)> {
    let mut out = Vec::new();
    nodes(doc, &mut out);
    out
}

/// The node of `list` at `p` (within a unit: a position read into f32 and written back can be
/// one off).
fn node_at(list: &[([i32; 2], Option<[i32; 3]>)], p: [i32; 2]) -> ([i32; 2], Option<[i32; 3]>) {
    *list
        .iter()
        .find(|(q, _)| (q[0] - p[0]).abs() <= 1 && (q[1] - p[1]).abs() <= 1)
        .unwrap_or_else(|| panic!("no node at {p:?} in {list:?}"))
}

/// Each written node has `xyz`, its x and y are exactly its `p`, and its z is the original's.
fn assert_keeps_depths(written: &CdxObject) {
    let before = nodes_of(&cdxml_document(&sample_xml()).unwrap());
    let after = nodes_of(written);
    assert_eq!(after.len(), before.len());
    for (p, xyz) in &after {
        let xyz = xyz.unwrap_or_else(|| panic!("node at {p:?} without xyz"));
        assert_eq!([xyz[0], xyz[1]], *p, "xyz's x and y are p's");
        let (_, old) = node_at(&before, *p);
        let old = old.unwrap();
        assert!((xyz[2] - old[2]).abs() <= 1, "z {} was {}", xyz[2], old[2]);
    }
}

#[test]
fn the_sample_reads_with_depths() {
    let (_, mol) = open_sample();
    assert_eq!(mol.atoms.len(), 13);
    let before = nodes_of(&cdxml_document(&sample_xml()).unwrap());
    for a in &mol.atoms {
        let z = a.z.expect("every atom has a depth");
        let p = [
            (a.pos[0] as f64 * SCALE).round() as i32,
            (a.pos[1] as f64 * SCALE).round() as i32,
        ];
        let (_, xyz) = node_at(&before, p);
        assert!(((z as f64 * SCALE).round() as i32 - xyz.unwrap()[2]).abs() <= 1);
    }
    // 3D bond lengths are ChemDraw's 14.4 pt (1.5 here), give or take its rounding.
    let points: std::collections::HashMap<u32, [f32; 3]> = mol
        .points_3d(&mol.atoms.iter().map(|a| a.id).collect::<Vec<_>>())
        .into_iter()
        .collect();
    for b in &mol.bonds {
        let (p, q) = (points[&b.begin], points[&b.end]);
        let l = ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2) + (p[2] - q[2]).powi(2)).sqrt();
        assert!((l - 1.5).abs() < 0.01, "bond {} is {l}", b.id);
    }
}

#[test]
fn saving_as_cdxml_keeps_the_depths() {
    let (original, mol) = open_sample();
    let xml = cdxml_of_document(&cdx_codec::parse(&merge_into_cdx(&original, &mol)).unwrap());
    assert_eq!(xml.matches(" xyz=\"").count(), 13);
    assert_keeps_depths(&cdxml_document(&xml).unwrap());
    // And it opens again with the same depths.
    let again = read_cdxml(&xml).unwrap().molecule;
    for (a, b) in again.atoms.iter().zip(&mol.atoms) {
        assert!((a.z.unwrap() - b.z.unwrap()).abs() as f64 * SCALE <= 1.0);
    }
}

#[test]
fn saving_as_cdx_keeps_the_depths() {
    let (original, mol) = open_sample();
    let cdx = merge_into_cdx(&original, &mol);
    assert_keeps_depths(&cdx_codec::parse(&cdx).unwrap());
    let again = read_cdx(&cdx).unwrap().molecule;
    assert_eq!(again.atoms.len(), mol.atoms.len());
    for (a, b) in again.atoms.iter().zip(&mol.atoms) {
        assert!((a.z.unwrap() - b.z.unwrap()).abs() as f64 * SCALE <= 1.0);
    }
}

/// A flat drawing, new or opened from ChemDraw, is written byte for byte as before depths
/// existed (the golden files were saved by the commit before).
#[test]
fn flat_drawings_are_written_as_before() {
    for (name, bytes) in common::flat_outputs::flat_outputs(fixtures()) {
        let golden = std::fs::read(fixtures().join("flat_golden").join(name)).unwrap();
        assert!(bytes == golden, "{name} changed");
        assert!(
            !nodes_of(&cdx_codec::parse(&bytes).unwrap())
                .iter()
                .any(|(_, xyz)| xyz.is_some()),
            "{name}"
        );
    }
}

/// Moving an atom keeps its depth; `xyz` follows its new `p`.
#[test]
fn a_moved_atom_keeps_its_depth() {
    let (original, mut mol) = open_sample();
    let z = mol.atoms[0].z;
    mol.atoms[0].pos[0] += 1.5;
    let doc = cdx_codec::parse(&merge_into_cdx(&original, &mol)).unwrap();
    let p = [
        (mol.atoms[0].pos[0] as f64 * SCALE).round() as i32,
        (mol.atoms[0].pos[1] as f64 * SCALE).round() as i32,
    ];
    let (p, xyz) = node_at(&nodes_of(&doc), p);
    let xyz = xyz.unwrap();
    assert_eq!([xyz[0], xyz[1]], p);
    assert!((xyz[2] as f64 - z.unwrap() as f64 * SCALE).abs() <= 1.0);
}

/// An atom drawn onto a turned structure has no depth of its own; it is written with its
/// neighbour's (the mean of its neighbours'), and the rest of the structure with theirs.
#[test]
fn a_new_atom_takes_its_neighbours_depth() {
    let (original, mut mol) = open_sample();
    let (a, b) = (mol.atoms[3].clone(), mol.atoms[4].clone());
    let one = mol.add_atom("O".into(), [a.pos[0] - 1.3, a.pos[1] + 0.75], 0);
    mol.add_bond(a.id, one, BondOrder::Single);
    let two = mol.add_atom(
        "N".into(),
        [
            (a.pos[0] + b.pos[0]) / 2.0 - 1.0,
            (a.pos[1] + b.pos[1]) / 2.0,
        ],
        0,
    );
    mol.add_bond(a.id, two, BondOrder::Single);
    mol.add_bond(b.id, two, BondOrder::Single);
    assert_eq!(
        mol.atom_by_id(one).unwrap().z,
        None,
        "nothing is stored on the atom"
    );
    let doc = cdx_codec::parse(&merge_into_cdx(&original, &mol)).unwrap();
    let written = nodes_of(&doc);
    assert_eq!(written.len(), 15);
    assert!(
        written.iter().all(|(_, xyz)| xyz.is_some()),
        "every node of the structure has xyz"
    );
    let z_of = |id: u32| {
        let atom = mol.atom_by_id(id).unwrap();
        let p = [
            (atom.pos[0] as f64 * SCALE).round() as i32,
            (atom.pos[1] as f64 * SCALE).round() as i32,
        ];
        node_at(&written, p).1.unwrap()[2] as f64 / SCALE
    };
    assert!((z_of(one) - a.z.unwrap() as f64).abs() < 1e-4);
    assert!((z_of(two) - (a.z.unwrap() + b.z.unwrap()) as f64 / 2.0).abs() < 1e-4);
}

/// A 2D cleanup lays the structure out flat anew: its depths go, and it is written flat.
#[test]
fn cleanup_drops_the_depths() {
    let (original, mut mol) = open_sample();
    cleanup_2d(&mut mol);
    assert!(mol.atoms.iter().all(|a| a.z.is_none()));
    let doc = cdx_codec::parse(&merge_into_cdx(&original, &mol)).unwrap();
    assert!(nodes_of(&doc).iter().all(|(_, xyz)| xyz.is_none()));
}

/// Turning the sample by 30° about the page's vertical axis: the bonds keep their 3D length,
/// each atom is drawn where its point projects, and the saved file has the new depths.
#[test]
fn turning_the_sample_in_3d() {
    let (original, mol) = open_sample();
    let mut editor = ChemStructEditor::default();
    editor.molecule = mol.clone();
    let r = depth::axis_angle([0.0, 1.0, 0.0], 30f32.to_radians());
    assert!(editor.rotate_selection_3d(r));
    assert_eq!(editor.undo_stack.len(), 1, "one undo step");
    let ids: Vec<u32> = mol.atoms.iter().map(|a| a.id).collect();
    let before: std::collections::HashMap<u32, [f32; 3]> =
        mol.points_3d(&ids).into_iter().collect();
    let after: std::collections::HashMap<u32, [f32; 3]> =
        editor.molecule.points_3d(&ids).into_iter().collect();
    let len = |p: [f32; 3], q: [f32; 3]| {
        ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2) + (p[2] - q[2]).powi(2)).sqrt()
    };
    for b in &mol.bonds {
        let (l0, l1) = (
            len(before[&b.begin], before[&b.end]),
            len(after[&b.begin], after[&b.end]),
        );
        assert!((l0 - l1).abs() < 1e-4, "bond {}: {l0} → {l1}", b.id);
    }
    // About the vertical axis, y does not change and x and z do.
    for a in &editor.molecule.atoms {
        let old = mol.atom_by_id(a.id).unwrap();
        assert!((a.pos[1] - old.pos[1]).abs() < 1e-4);
        assert_eq!(after[&a.id], [a.pos[0], a.pos[1], a.z.unwrap()]);
    }
    let xml =
        cdxml_of_document(&cdx_codec::parse(&merge_into_cdx(&original, &editor.molecule)).unwrap());
    let written = nodes_of(&cdxml_document(&xml).unwrap());
    for a in &editor.molecule.atoms {
        let p = [
            (a.pos[0] as f64 * SCALE).round() as i32,
            (a.pos[1] as f64 * SCALE).round() as i32,
        ];
        let (p, xyz) = node_at(&written, p);
        let xyz = xyz.unwrap();
        assert_eq!([xyz[0], xyz[1]], p);
        assert!((xyz[2] as f64 - a.z.unwrap() as f64 * SCALE).abs() <= 1.0);
    }
    assert!(editor.undo());
    assert_eq!(editor.molecule, mol);
}

/// A flat drawing turned in 3D starts from the page's plane and is written with `xyz`.
#[test]
fn a_flat_drawing_turned_in_3d_gets_depths() {
    let mut editor = ChemStructEditor::default();
    let a = editor.molecule.add_atom("C".into(), [0.0, 0.0], 0);
    let b = editor.molecule.add_atom("C".into(), [1.5, 0.0], 0);
    editor.molecule.add_bond(a, b, BondOrder::Single);
    assert!(editor.rotate_selection_3d(depth::axis_angle([0.0, 1.0, 0.0], 60f32.to_radians())));
    let (pa, pb) = (
        editor.molecule.atom_by_id(a).unwrap().clone(),
        editor.molecule.atom_by_id(b).unwrap().clone(),
    );
    assert!(
        ((pb.pos[0] - pa.pos[0]) - 0.75).abs() < 1e-5,
        "foreshortened to cos 60°"
    );
    assert!(((pb.z.unwrap() - pa.z.unwrap()).abs() - 1.5 * 60f32.to_radians().sin()).abs() < 1e-5);
    let doc = cdx_codec::parse(&chembuider_rs::molecule::cdx::molecule_to_cdx_document(
        &editor.molecule,
    ))
    .unwrap();
    assert!(nodes_of(&doc).iter().all(|(_, xyz)| xyz.is_some()));
    // Nothing to turn: no atoms.
    assert!(!ChemStructEditor::default().rotate_selection_3d(depth::IDENTITY));
}

/// JSON written before depths existed (no `z`) still reads, and a flat atom writes none.
#[test]
fn json_without_depths_still_reads() {
    let mut mol = Molecule::default();
    mol.add_atom("C".into(), [0.0, 0.0], 0);
    let json = serde_json::to_string(&mol).unwrap();
    assert!(!json.contains("\"z\""), "{json}");
    let back: Molecule = serde_json::from_str(&json).unwrap();
    assert_eq!(back, mol);
    mol.atoms[0].z = Some(2.5);
    let json = serde_json::to_string(&mol).unwrap();
    assert!(json.contains("\"z\":2.5"));
    assert_eq!(serde_json::from_str::<Molecule>(&json).unwrap(), mol);
}

/// Turning or flipping in the page's plane keeps each atom's depth.
#[test]
fn turning_in_the_plane_keeps_the_depths() {
    let (_, mol) = open_sample();
    let mut editor = ChemStructEditor::default();
    editor.molecule = mol.clone();
    editor.selected_atoms = mol.atoms.iter().map(|a| a.id).collect();
    assert!(editor.rotate_selection_by(30.0));
    for a in &editor.molecule.atoms {
        let old = mol.atom_by_id(a.id).unwrap();
        assert_ne!(a.pos, old.pos);
        assert_eq!(a.z, old.z);
    }
}
