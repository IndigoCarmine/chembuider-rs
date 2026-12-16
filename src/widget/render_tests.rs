//! Characterization tests for what [`ChemStructEditor::ui`] paints.
//!
//! These pin the editor canvas's shape list — paint order, coordinates, colours and label
//! text — as a [`shape_fingerprint`], so that restructuring the draw path (scene building,
//! decorations, renderer) can be shown not to change the picture. The expected fingerprints
//! record the current behaviour; they are not a spec of what the drawing *should* be.
//!
//! Each scene is chosen to reach a different part of the draw path: ring fills, bond kinds,
//! label backgrounds, rich labels, the per-atom ring order (hotspot → selection → hover →
//! over-valence → label, also all on one atom), hovered bonds under a non-default camera,
//! solid and hashed wedges (the bond `fills` path, plain and hovered), the bond-preview
//! and lasso overlays, and a soft drop shadow (its layers, and its repaint inside a label's
//! background).

use super::ChemStructEditor;
use crate::molecule::{BondOrder, BondStereo, Shadow};
use crate::testkit::{shape_fingerprint, CANVAS};

/// Run one frame on [`CANVAS`] and return its fingerprint.
fn frame(ctx: &egui::Context, editor: &mut ChemStructEditor, events: Vec<egui::Event>) -> String {
    let raw = egui::RawInput {
        screen_rect: Some(CANVAS),
        events,
        focused: true,
        ..Default::default()
    };
    let output = crate::testkit::run_ui(&ctx, raw, |ui| {
        editor.ui(ui);
    });
    shape_fingerprint(&output.shapes)
}

fn pointer_button(pos: egui::Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::default(),
    }
}

/// Compare against the pinned fingerprint, printing the whole actual value on mismatch so a
/// reviewer can see exactly which shapes moved.
#[track_caller]
fn assert_fingerprint(name: &str, actual: &str, expected: &str) {
    let expected = expected.trim();
    if actual != expected {
        let first = actual
            .lines()
            .zip(expected.lines())
            .position(|(a, e)| a != e)
            .unwrap_or_else(|| actual.lines().count().min(expected.lines().count()));
        panic!(
            "{name}: painted shapes differ from the pinned fingerprint (first difference at \
             line {})\n--- actual ---\n{actual}\n--- expected ---\n{expected}",
            first + 1,
        );
    }
}

/// A small molecule that reaches every static layer: a ring fill, single/double/triple
/// bonds, a charged rich label ("NH3+"), a plain label, and an over-valence atom.
///
/// Returns the editor, the id of the charged nitrogen and the id of the carbon bonded to it.
fn decorated_molecule() -> (ChemStructEditor, u32, u32) {
    let mut editor = ChemStructEditor::default();
    let m = &mut editor.molecule;
    let c1 = m.add_atom("C".to_string(), [0.0, 0.0], 0);
    let n = m.add_atom("N".to_string(), [1.5, 0.0], 1);
    let o = m.add_atom("O".to_string(), [-0.75, 1.3], 0);
    let c2 = m.add_atom("C".to_string(), [-0.75, -1.3], 0);
    let o2 = m.add_atom("O".to_string(), [-2.25, -1.3], 0);
    m.add_bond(c1, n, BondOrder::Single);
    m.add_bond(c1, o, BondOrder::Double);
    m.add_bond(c1, c2, BondOrder::Single);
    // O≡C: the oxygen is over-valence, so it gets the dashed warning ring.
    m.add_bond(c2, o2, BondOrder::Triple);
    m.set_ring_fill(vec![c1, n, o], [0, 200, 0, 128]);
    (editor, n, c1)
}

/// Every per-atom decoration at once on the charged nitrogen — hotspot, selection and hover
/// — plus a selected unlabeled carbon, so the relative order of the rings is pinned.
fn decorated_atoms_fingerprint() -> String {
    let ctx = egui::Context::default();
    let (mut editor, n, c1) = decorated_molecule();
    editor.hotspot_atom = Some(n);
    editor.selected_atoms.insert(n);
    editor.selected_atoms.insert(c1);

    // A frame without a pointer to record the label rects, then hover the nitrogen's label.
    frame(&ctx, &mut editor, Vec::new());
    let target = editor.last_label_rects[&n].center();
    frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(target)]);
    let fp = frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(target)]);

    assert_eq!(editor.hovered_atom, Some(n), "the pointer must hover the nitrogen");
    assert_eq!(editor.hotspot_atom, Some(n));
    assert!(editor.selected_atoms.contains(&n) && editor.selected_atoms.contains(&c1));
    fp
}

/// A hovered bond under a non-default camera (zoom and pan), so the zoom-scaled widths and
/// the hovered-bond tint are pinned.
fn hovered_bond_fingerprint() -> String {
    let ctx = egui::Context::default();
    let mut editor = ChemStructEditor { zoom: 1.5, pan: egui::vec2(20.0, -10.0), ..Default::default() };
    let m = &mut editor.molecule;
    let a = m.add_atom("C".to_string(), [-1.5, 0.0], 0);
    let b = m.add_atom("C".to_string(), [0.0, 0.75], 0);
    let c = m.add_atom("Cl".to_string(), [1.5, 0.0], 0);
    let ab = m.add_bond(a, b, BondOrder::Double);
    m.add_bond(b, c, BondOrder::Single);

    let center = CANVAS.center();
    let mid = editor.mol_to_screen([-0.75, 0.375], center);
    frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(mid)]);
    let fp = frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(mid)]);

    assert_eq!(editor.hovered_bond, Some(ab), "the pointer must hover the double bond");
    fp
}

/// Every per-atom decoration on an atom that is also over-valence, so the full per-atom order
/// hotspot → selection → hover → over-valence ring → label is pinned on one atom.
fn valence_ring_order_fingerprint() -> String {
    let ctx = egui::Context::default();
    let mut editor = ChemStructEditor::default();
    let m = &mut editor.molecule;
    let c = m.add_atom("C".to_string(), [0.0, 0.0], 0);
    let o = m.add_atom("O".to_string(), [1.5, 0.0], 0);
    m.add_bond(c, o, BondOrder::Triple);
    assert!(super::draw::is_valence_invalid(&editor.molecule, o), "C≡O must flag the oxygen");
    editor.hotspot_atom = Some(o);
    editor.selected_atoms.insert(o);

    frame(&ctx, &mut editor, Vec::new());
    let target = editor.last_label_rects[&o].center();
    frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(target)]);
    let fp = frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(target)]);

    assert_eq!(editor.hovered_atom, Some(o), "the pointer must hover the oxygen");
    assert_eq!(editor.hotspot_atom, Some(o));
    assert!(editor.selected_atoms.contains(&o));
    fp
}

/// Stereo bonds, which paint through the bond `fills` path: a solid wedge drawn normally, a
/// solid wedge under the pointer (hover tint on the fill), and a hashed wedge.
fn stereo_bonds_fingerprint() -> String {
    fn set_stereo(editor: &mut ChemStructEditor, bond: u32, stereo: BondStereo) {
        editor.molecule.bonds.iter_mut().find(|b| b.id == bond).expect("bond exists").stereo = stereo;
    }

    let ctx = egui::Context::default();
    let mut editor = ChemStructEditor::default();
    let m = &mut editor.molecule;
    let c0 = m.add_atom("C".to_string(), [0.0, 0.0], 0);
    let c1 = m.add_atom("C".to_string(), [1.5, 0.0], 0);
    let c2 = m.add_atom("C".to_string(), [-0.75, 1.3], 0);
    let o = m.add_atom("O".to_string(), [-0.75, -1.3], 0);
    let plain = m.add_bond(c0, c1, BondOrder::Single);
    let hovered = m.add_bond(c0, c2, BondOrder::Single);
    let hashed = m.add_bond(c0, o, BondOrder::Single);
    set_stereo(&mut editor, plain, BondStereo::WedgeUp);
    set_stereo(&mut editor, hovered, BondStereo::WedgeUp);
    set_stereo(&mut editor, hashed, BondStereo::WedgeDown);

    let mid = editor.mol_to_screen([-0.375, 0.65], CANVAS.center());
    frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(mid)]);
    let fp = frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(mid)]);

    assert_eq!(editor.hovered_bond, Some(hovered), "the pointer must hover the second wedge");
    fp
}

/// The two overlays: a Bond-tool drag in progress (preview line) and, separately, a
/// Select-tool drag on empty canvas (lasso).
fn overlays_fingerprint() -> String {
    let center = CANVAS.center();

    // Bond preview: press on the atom, drag away, and stop mid-gesture.
    let ctx = egui::Context::default();
    let mut editor = ChemStructEditor { tool: super::Tool::Bond, ..Default::default() };
    let a = editor.molecule.add_atom("C".to_string(), [0.0, 0.0], 0);
    let start = editor.mol_to_screen([0.0, 0.0], center);
    let path = [start + egui::vec2(20.0, 5.0), start + egui::vec2(60.0, 20.0), start + egui::vec2(90.0, 30.0)];
    frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(start)]);
    frame(&ctx, &mut editor, vec![pointer_button(start, true)]);
    let mut preview = String::new();
    for p in path {
        preview = frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(p)]);
    }
    assert_eq!(editor.bond_preview().map(|(from, _)| from), Some(a), "the drag must start a bond from the atom");

    // Lasso: press on empty canvas and trace a triangle.
    let ctx = egui::Context::default();
    let mut editor = ChemStructEditor::default();
    editor.molecule.add_atom("O".to_string(), [0.0, 0.0], 0);
    let origin = center + egui::vec2(-120.0, -90.0);
    let trace = [origin + egui::vec2(40.0, 0.0), origin + egui::vec2(80.0, 10.0), origin + egui::vec2(60.0, 70.0)];
    frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(origin)]);
    frame(&ctx, &mut editor, vec![pointer_button(origin, true)]);
    let mut lasso = String::new();
    for p in trace {
        lasso = frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(p)]);
    }
    assert!(editor.lasso_path().len() > 1, "a lasso must be in flight");

    format!("# bond preview\n{preview}\n# lasso\n{lasso}")
}

/// A structure with a blurred drop shadow, a ring fill and labels, one of its bonds selected:
/// the shadow's layers (fills, bonds, label copies), the ring fill, the bonds trimmed at the
/// labels, the label backgrounds with the shadow painted again inside each, and the labels, all
/// built from one frame's scene parts.
fn shadowed_ring_with_labels_fingerprint() -> String {
    let ctx = egui::Context::default();
    let mut editor = ChemStructEditor::default();
    let m = &mut editor.molecule;
    let c = m.add_atom("C".to_string(), [0.0, 0.0], 0);
    let n = m.add_atom("N".to_string(), [1.5, 0.0], 0);
    let o = m.add_atom("O".to_string(), [0.75, 1.3], 0);
    m.add_bond(c, n, BondOrder::Single);
    let selected = m.add_bond(n, o, BondOrder::Single);
    m.add_bond(o, c, BondOrder::Single);
    m.set_ring_fill(vec![c, n, o], [0, 120, 200, 160]);
    let shadow = Shadow {
        color: [40, 50, 60, 180],
        offset: [0.1, 0.15],
        blur: 0.06,
    };
    m.atoms.iter_mut().for_each(|a| a.shadow = Some(shadow));
    editor.selected_bonds.insert(selected);
    label_clips_sorted(&frame(&ctx, &mut editor, Vec::new()))
}

/// `fp` with each run of blocks painted under a clip other than the first (the canvas's) put in
/// order: the shadow is painted again inside each label background, and the backgrounds come
/// out of the labels' `HashMap` in no fixed order.
fn label_clips_sorted(fp: &str) -> String {
    let mut blocks: Vec<Vec<&str>> = Vec::new();
    for line in fp.lines() {
        match blocks.last_mut() {
            Some(block) if !line.starts_with("clip ") => block.push(line),
            _ => blocks.push(vec![line]),
        }
    }
    let canvas = blocks.first().map(|b| b[0]);
    let (mut out, mut run): (Vec<Vec<&str>>, Vec<Vec<&str>>) = (Vec::new(), Vec::new());
    for block in blocks {
        if Some(block[0]) == canvas {
            run.sort();
            out.append(&mut run);
            out.push(block);
        } else {
            run.push(block);
        }
    }
    run.sort();
    out.append(&mut run);
    out.concat().join("\n")
}

#[test]
fn shadowed_ring_with_labels_is_pinned_for_one_scene() {
    assert_fingerprint(
        "shadowed_ring_with_labels",
        &shadowed_ring_with_labels_fingerprint(),
        SHADOWED_RING_WITH_LABELS,
    );
}

/// An oxirene — a filled three-membered ring with a double bond and a labelled oxygen — casting
/// the default drop shadow, soft-edged: the shadow's layers under the ring fill, the bonds and
/// the label, and painted again inside the label's background, so the canvas's shadows are
/// pinned.
fn shadowed_fingerprint() -> String {
    let ctx = egui::Context::default();
    let mut editor = ChemStructEditor::default();
    let m = &mut editor.molecule;
    let c1 = m.add_atom("C".to_string(), [0.0, 0.0], 0);
    let c2 = m.add_atom("C".to_string(), [1.5, 0.0], 0);
    let o = m.add_atom("O".to_string(), [0.75, 1.3], 0);
    m.add_bond(c1, c2, BondOrder::Double);
    m.add_bond(c2, o, BondOrder::Single);
    m.add_bond(o, c1, BondOrder::Single);
    m.set_ring_fill(vec![c1, c2, o], [0, 200, 0, 128]);
    let shadow = crate::molecule::Shadow::default();
    assert!(shadow.blur > 0.0, "a soft shadow, painted in layers");
    for atom in &mut editor.molecule.atoms {
        atom.shadow = Some(shadow);
    }
    frame(&ctx, &mut editor, Vec::new());
    frame(&ctx, &mut editor, Vec::new())
}

#[test]
fn decorated_atoms_are_pinned() {
    assert_fingerprint("decorated_atoms", &decorated_atoms_fingerprint(), DECORATED_ATOMS);
}

#[test]
fn hovered_bond_is_pinned() {
    assert_fingerprint("hovered_bond", &hovered_bond_fingerprint(), HOVERED_BOND);
}

#[test]
fn valence_ring_order_is_pinned() {
    assert_fingerprint("valence_ring_order", &valence_ring_order_fingerprint(), VALENCE_RING_ORDER);
}

#[test]
fn stereo_bonds_are_pinned() {
    assert_fingerprint("stereo_bonds", &stereo_bonds_fingerprint(), STEREO_BONDS);
}

#[test]
fn overlays_are_pinned() {
    assert_fingerprint("overlays", &overlays_fingerprint(), OVERLAYS);
}

#[test]
fn drop_shadow_is_pinned() {
    assert_fingerprint("drop_shadow", &shadowed_fingerprint(), DROP_SHADOW);
}

/// A concave ring fill (a U-shaped macrocycle) is filled where the ring is, its notch left
/// open: egui fills a path as a fan, right for convex rings only, so it is meshed instead.
#[test]
fn a_concave_ring_fill_leaves_its_notch_open() {
    let ctx = egui::Context::default();
    let mut editor = ChemStructEditor::default();
    let m = &mut editor.molecule;
    let corners = [
        [0.0, 0.0],
        [1.5, 0.0],
        [1.5, 3.0],
        [3.0, 3.0],
        [3.0, 0.0],
        [4.5, 0.0],
        [4.5, 4.5],
        [0.0, 4.5],
    ];
    let ring: Vec<u32> = corners
        .iter()
        .map(|&p| m.add_atom("C".to_string(), p, 0))
        .collect();
    for (i, &a) in ring.iter().enumerate() {
        m.add_bond(a, ring[(i + 1) % ring.len()], BondOrder::Single);
    }
    let rgba = [0, 120, 200, 160];
    m.set_ring_fill(ring, rgba);
    let raw = egui::RawInput {
        screen_rect: Some(CANVAS),
        ..Default::default()
    };
    let output = crate::testkit::run_ui(&ctx, raw, |ui| {
        editor.ui(ui);
    });
    let fill = egui::Color32::from_rgba_unmultiplied(rgba[0], rgba[1], rgba[2], rgba[3]);
    let meshes: Vec<&egui::Mesh> = output
        .shapes
        .iter()
        .filter_map(|c| match &c.shape {
            egui::Shape::Mesh(mesh) if mesh.vertices.iter().all(|v| v.color == fill) => {
                Some(&**mesh)
            }
            _ => None,
        })
        .collect();
    assert_eq!(meshes.len(), 1, "the ring fill, meshed");
    assert!(
        !output
            .shapes
            .iter()
            .any(|c| matches!(&c.shape, egui::Shape::Path(p) if p.fill == fill)),
        "and not filled as a path (its hull)"
    );
    let covered = |p: [f32; 2]| {
        let p = editor.mol_to_screen(p, CANVAS.center());
        let mesh = meshes[0];
        mesh.indices.as_chunks::<3>().0.iter().any(|t| {
            let [a, b, c] = [0, 1, 2].map(|k| mesh.vertices[t[k] as usize].pos);
            let side = |u: egui::Pos2, v: egui::Pos2| (v - u).x * (p - u).y - (v - u).y * (p - u).x;
            let s = [side(a, b), side(b, c), side(c, a)];
            s.iter().all(|&x| x >= 0.0) || s.iter().all(|&x| x <= 0.0)
        })
    };
    for arm in [[0.75, 1.0], [3.75, 1.0], [2.25, 4.0], [0.2, 4.3]] {
        assert!(covered(arm), "{arm:?} is inside the ring");
    }
    for notch in [[2.25, 0.2], [2.25, 1.5], [1.6, 2.9], [2.9, 2.9]] {
        assert!(
            !covered(notch),
            "{notch:?} is in the notch, outside the ring"
        );
    }
}

/// The fingerprint must not depend on anything carried between contexts (font atlas state,
/// ids, hashing order): building the same scenes again in fresh contexts gives the same text.
#[test]
fn fingerprints_are_reproducible() {
    assert_eq!(decorated_atoms_fingerprint(), decorated_atoms_fingerprint());
    assert_eq!(hovered_bond_fingerprint(), hovered_bond_fingerprint());
    assert_eq!(valence_ring_order_fingerprint(), valence_ring_order_fingerprint());
    assert_eq!(stereo_bonds_fingerprint(), stereo_bonds_fingerprint());
    assert_eq!(overlays_fingerprint(), overlays_fingerprint());
    assert_eq!(shadowed_ring_with_labels_fingerprint(), shadowed_ring_with_labels_fingerprint());
    assert_eq!(shadowed_fingerprint(), shadowed_fingerprint());
}

const DROP_SHADOW: &str = r#"
clip (100.000,100.000)-(900.000,700.000)
rect (100.000,100.000)-(900.000,700.000) fill=#ffffffff stroke=0.000/#00000000 corner=0/0/0/0 kind=Outside blur=0.000 round_px=None angle=0.000 brush=none
path closed=true fill=#00000009 stroke=0.000/#00000000 pts=[(506.000,406.000) (581.000,406.000) (543.500,471.000)] kind=Middle
line (506.000,406.000) (581.000,406.000) stroke=3.125/#00000012
line (517.250,419.542) (569.750,419.542) stroke=3.125/#00000012
line (581.000,406.000) (557.490,446.750) stroke=3.125/#00000012
line (529.510,446.750) (506.000,406.000) stroke=3.125/#00000012
text "O" at=(523.344,441.000) sections=["O":#000000ff@52.083] families=[Proportional] override=#00000012 opacity=1.000 angle=0.000 fallback=#00000012 underline=0.000/#00000000
path closed=true fill=#00000009 stroke=2.500/#00000009 pts=[(506.000,406.000) (581.000,406.000) (543.500,471.000)] kind=Middle
line (506.000,406.000) (581.000,406.000) stroke=5.625/#00000012
line (517.250,419.542) (569.750,419.542) stroke=5.625/#00000012
line (581.000,406.000) (557.490,446.750) stroke=5.625/#00000012
line (529.510,446.750) (506.000,406.000) stroke=5.625/#00000012
text "O" at=(523.969,441.625) sections=["O":#000000ff@52.083] families=[Proportional] override=#00000005 opacity=1.000 angle=0.000 fallback=#00000005 underline=0.000/#00000000
text "O" at=(523.969,440.375) sections=["O":#000000ff@52.083] families=[Proportional] override=#00000005 opacity=1.000 angle=0.000 fallback=#00000005 underline=0.000/#00000000
text "O" at=(522.719,441.625) sections=["O":#000000ff@52.083] families=[Proportional] override=#00000005 opacity=1.000 angle=0.000 fallback=#00000005 underline=0.000/#00000000
text "O" at=(522.719,440.375) sections=["O":#000000ff@52.083] families=[Proportional] override=#00000005 opacity=1.000 angle=0.000 fallback=#00000005 underline=0.000/#00000000
path closed=true fill=#00000009 stroke=5.000/#00000009 pts=[(506.000,406.000) (581.000,406.000) (543.500,471.000)] kind=Middle
line (506.000,406.000) (581.000,406.000) stroke=8.125/#00000012
line (517.250,419.542) (569.750,419.542) stroke=8.125/#00000012
line (581.000,406.000) (557.490,446.750) stroke=8.125/#00000012
line (529.510,446.750) (506.000,406.000) stroke=8.125/#00000012
text "O" at=(524.594,442.250) sections=["O":#000000ff@52.083] families=[Proportional] override=#00000005 opacity=1.000 angle=0.000 fallback=#00000005 underline=0.000/#00000000
text "O" at=(524.594,439.750) sections=["O":#000000ff@52.083] families=[Proportional] override=#00000005 opacity=1.000 angle=0.000 fallback=#00000005 underline=0.000/#00000000
text "O" at=(522.094,442.250) sections=["O":#000000ff@52.083] families=[Proportional] override=#00000005 opacity=1.000 angle=0.000 fallback=#00000005 underline=0.000/#00000000
text "O" at=(522.094,439.750) sections=["O":#000000ff@52.083] families=[Proportional] override=#00000005 opacity=1.000 angle=0.000 fallback=#00000005 underline=0.000/#00000000
path closed=true fill=#00000009 stroke=7.500/#00000009 pts=[(506.000,406.000) (581.000,406.000) (543.500,471.000)] kind=Middle
line (506.000,406.000) (581.000,406.000) stroke=10.625/#00000012
line (517.250,419.542) (569.750,419.542) stroke=10.625/#00000012
line (581.000,406.000) (557.490,446.750) stroke=10.625/#00000012
line (529.510,446.750) (506.000,406.000) stroke=10.625/#00000012
text "O" at=(525.219,442.875) sections=["O":#000000ff@52.083] families=[Proportional] override=#00000005 opacity=1.000 angle=0.000 fallback=#00000005 underline=0.000/#00000000
text "O" at=(525.219,439.125) sections=["O":#000000ff@52.083] families=[Proportional] override=#00000005 opacity=1.000 angle=0.000 fallback=#00000005 underline=0.000/#00000000
text "O" at=(521.469,442.875) sections=["O":#000000ff@52.083] families=[Proportional] override=#00000005 opacity=1.000 angle=0.000 fallback=#00000005 underline=0.000/#00000000
text "O" at=(521.469,439.125) sections=["O":#000000ff@52.083] families=[Proportional] override=#00000005 opacity=1.000 angle=0.000 fallback=#00000005 underline=0.000/#00000000
path closed=true fill=#00000009 stroke=10.000/#00000009 pts=[(506.000,406.000) (581.000,406.000) (543.500,471.000)] kind=Middle
line (506.000,406.000) (581.000,406.000) stroke=13.125/#00000012
line (517.250,419.542) (569.750,419.542) stroke=13.125/#00000012
line (581.000,406.000) (557.490,446.750) stroke=13.125/#00000012
line (529.510,446.750) (506.000,406.000) stroke=13.125/#00000012
text "O" at=(525.844,443.500) sections=["O":#000000ff@52.083] families=[Proportional] override=#00000005 opacity=1.000 angle=0.000 fallback=#00000005 underline=0.000/#00000000
text "O" at=(525.844,438.500) sections=["O":#000000ff@52.083] families=[Proportional] override=#00000005 opacity=1.000 angle=0.000 fallback=#00000005 underline=0.000/#00000000
text "O" at=(520.844,443.500) sections=["O":#000000ff@52.083] families=[Proportional] override=#00000005 opacity=1.000 angle=0.000 fallback=#00000005 underline=0.000/#00000000
text "O" at=(520.844,438.500) sections=["O":#000000ff@52.083] families=[Proportional] override=#00000005 opacity=1.000 angle=0.000 fallback=#00000005 underline=0.000/#00000000
path closed=true fill=#00640080 stroke=0.000/#00000000 pts=[(500.000,400.000) (575.000,400.000) (537.500,465.000)] kind=Middle
line (500.000,400.000) (575.000,400.000) stroke=3.125/#000000ff
line (511.250,413.542) (563.750,413.542) stroke=3.125/#000000ff
line (575.000,400.000) (551.490,440.750) stroke=3.125/#000000ff
line (523.510,440.750) (500.000,400.000) stroke=3.125/#000000ff
rect (516.177,442.833)-(559.510,489.167) fill=#ffffffff stroke=0.000/#00000000 corner=0/0/0/0 kind=Outside blur=0.000 round_px=None angle=0.000 brush=none
clip (516.177,442.833)-(559.510,489.167)
path closed=true fill=#00000009 stroke=0.000/#00000000 pts=[(506.000,406.000) (581.000,406.000) (543.500,471.000)] kind=Middle
line (506.000,406.000) (581.000,406.000) stroke=3.125/#00000012
line (517.250,419.542) (569.750,419.542) stroke=3.125/#00000012
line (581.000,406.000) (557.490,446.750) stroke=3.125/#00000012
line (529.510,446.750) (506.000,406.000) stroke=3.125/#00000012
text "O" at=(523.344,441.000) sections=["O":#000000ff@52.083] families=[Proportional] override=#00000012 opacity=1.000 angle=0.000 fallback=#00000012 underline=0.000/#00000000
path closed=true fill=#00000009 stroke=2.500/#00000009 pts=[(506.000,406.000) (581.000,406.000) (543.500,471.000)] kind=Middle
line (506.000,406.000) (581.000,406.000) stroke=5.625/#00000012
line (517.250,419.542) (569.750,419.542) stroke=5.625/#00000012
line (581.000,406.000) (557.490,446.750) stroke=5.625/#00000012
line (529.510,446.750) (506.000,406.000) stroke=5.625/#00000012
text "O" at=(523.969,441.625) sections=["O":#000000ff@52.083] families=[Proportional] override=#00000005 opacity=1.000 angle=0.000 fallback=#00000005 underline=0.000/#00000000
text "O" at=(523.969,440.375) sections=["O":#000000ff@52.083] families=[Proportional] override=#00000005 opacity=1.000 angle=0.000 fallback=#00000005 underline=0.000/#00000000
text "O" at=(522.719,441.625) sections=["O":#000000ff@52.083] families=[Proportional] override=#00000005 opacity=1.000 angle=0.000 fallback=#00000005 underline=0.000/#00000000
text "O" at=(522.719,440.375) sections=["O":#000000ff@52.083] families=[Proportional] override=#00000005 opacity=1.000 angle=0.000 fallback=#00000005 underline=0.000/#00000000
path closed=true fill=#00000009 stroke=5.000/#00000009 pts=[(506.000,406.000) (581.000,406.000) (543.500,471.000)] kind=Middle
line (506.000,406.000) (581.000,406.000) stroke=8.125/#00000012
line (517.250,419.542) (569.750,419.542) stroke=8.125/#00000012
line (581.000,406.000) (557.490,446.750) stroke=8.125/#00000012
line (529.510,446.750) (506.000,406.000) stroke=8.125/#00000012
text "O" at=(524.594,442.250) sections=["O":#000000ff@52.083] families=[Proportional] override=#00000005 opacity=1.000 angle=0.000 fallback=#00000005 underline=0.000/#00000000
text "O" at=(524.594,439.750) sections=["O":#000000ff@52.083] families=[Proportional] override=#00000005 opacity=1.000 angle=0.000 fallback=#00000005 underline=0.000/#00000000
text "O" at=(522.094,442.250) sections=["O":#000000ff@52.083] families=[Proportional] override=#00000005 opacity=1.000 angle=0.000 fallback=#00000005 underline=0.000/#00000000
text "O" at=(522.094,439.750) sections=["O":#000000ff@52.083] families=[Proportional] override=#00000005 opacity=1.000 angle=0.000 fallback=#00000005 underline=0.000/#00000000
path closed=true fill=#00000009 stroke=7.500/#00000009 pts=[(506.000,406.000) (581.000,406.000) (543.500,471.000)] kind=Middle
line (506.000,406.000) (581.000,406.000) stroke=10.625/#00000012
line (517.250,419.542) (569.750,419.542) stroke=10.625/#00000012
line (581.000,406.000) (557.490,446.750) stroke=10.625/#00000012
line (529.510,446.750) (506.000,406.000) stroke=10.625/#00000012
text "O" at=(525.219,442.875) sections=["O":#000000ff@52.083] families=[Proportional] override=#00000005 opacity=1.000 angle=0.000 fallback=#00000005 underline=0.000/#00000000
text "O" at=(525.219,439.125) sections=["O":#000000ff@52.083] families=[Proportional] override=#00000005 opacity=1.000 angle=0.000 fallback=#00000005 underline=0.000/#00000000
text "O" at=(521.469,442.875) sections=["O":#000000ff@52.083] families=[Proportional] override=#00000005 opacity=1.000 angle=0.000 fallback=#00000005 underline=0.000/#00000000
text "O" at=(521.469,439.125) sections=["O":#000000ff@52.083] families=[Proportional] override=#00000005 opacity=1.000 angle=0.000 fallback=#00000005 underline=0.000/#00000000
path closed=true fill=#00000009 stroke=10.000/#00000009 pts=[(506.000,406.000) (581.000,406.000) (543.500,471.000)] kind=Middle
line (506.000,406.000) (581.000,406.000) stroke=13.125/#00000012
line (517.250,419.542) (569.750,419.542) stroke=13.125/#00000012
line (581.000,406.000) (557.490,446.750) stroke=13.125/#00000012
line (529.510,446.750) (506.000,406.000) stroke=13.125/#00000012
text "O" at=(525.844,443.500) sections=["O":#000000ff@52.083] families=[Proportional] override=#00000005 opacity=1.000 angle=0.000 fallback=#00000005 underline=0.000/#00000000
text "O" at=(525.844,438.500) sections=["O":#000000ff@52.083] families=[Proportional] override=#00000005 opacity=1.000 angle=0.000 fallback=#00000005 underline=0.000/#00000000
text "O" at=(520.844,443.500) sections=["O":#000000ff@52.083] families=[Proportional] override=#00000005 opacity=1.000 angle=0.000 fallback=#00000005 underline=0.000/#00000000
text "O" at=(520.844,438.500) sections=["O":#000000ff@52.083] families=[Proportional] override=#00000005 opacity=1.000 angle=0.000 fallback=#00000005 underline=0.000/#00000000
clip (100.000,100.000)-(900.000,700.000)
text "O" at=(517.344,435.000) sections=["O":#000000ff@52.083] families=[Proportional] override=none opacity=1.000 angle=0.000 fallback=#000000ff underline=0.000/#00000000
"#;

const VALENCE_RING_ORDER: &str = r#"
clip (100.000,100.000)-(900.000,700.000)
rect (100.000,100.000)-(900.000,700.000) fill=#ffffffff stroke=0.000/#00000000 corner=0/0/0/0 kind=Outside blur=0.000 round_px=None angle=0.000 brush=none
line (500.000,400.000) (551.594,400.000) stroke=3.125/#000000ff
line (500.000,413.542) (551.594,413.542) stroke=3.125/#000000ff
line (500.000,386.458) (551.594,386.458) stroke=3.125/#000000ff
rect (553.677,377.833)-(597.010,424.167) fill=#ffffffff stroke=0.000/#00000000 corner=0/0/0/0 kind=Outside blur=0.000 round_px=None angle=0.000 brush=none
circle c=(575.000,400.000) r=18.000 fill=#00000000 stroke=2.000/#ff8c00ff
circle c=(575.000,400.000) r=14.000 fill=#00000000 stroke=2.000/#5082ffff
circle c=(575.000,400.000) r=11.000 fill=#00000000 stroke=1.500/#32b432ff
line (591.000,400.000) (590.217,404.944) stroke=1.500/#dc1e1eff
line (587.944,409.405) (584.405,412.944) stroke=1.500/#dc1e1eff
line (579.944,415.217) (575.000,416.000) stroke=1.500/#dc1e1eff
line (570.056,415.217) (565.595,412.944) stroke=1.500/#dc1e1eff
line (562.056,409.405) (559.783,404.944) stroke=1.500/#dc1e1eff
line (559.000,400.000) (559.783,395.056) stroke=1.500/#dc1e1eff
line (562.056,390.595) (565.595,387.056) stroke=1.500/#dc1e1eff
line (570.056,384.783) (575.000,384.000) stroke=1.500/#dc1e1eff
line (579.944,384.783) (584.405,387.056) stroke=1.500/#dc1e1eff
line (587.944,390.595) (590.217,395.056) stroke=1.500/#dc1e1eff
text "O" at=(554.844,370.000) sections=["O":#000000ff@52.083] families=[Proportional] override=none opacity=1.000 angle=0.000 fallback=#000000ff underline=0.000/#00000000
"#;

const STEREO_BONDS: &str = r#"
clip (100.000,100.000)-(900.000,700.000)
rect (100.000,100.000)-(900.000,700.000) fill=#ffffffff stroke=0.000/#00000000 corner=0/0/0/0 kind=Outside blur=0.000 round_px=None angle=0.000 brush=none
path closed=true fill=#000000ff stroke=0.000/#00000000 pts=[(500.000,400.000) (575.000,406.771) (575.000,393.229)] kind=Middle
path closed=true fill=#32b432ff stroke=0.000/#00000000 pts=[(500.000,400.000) (456.635,461.616) (468.365,468.384)] kind=Middle
line (496.857,393.205) (495.691,393.878) stroke=3.125/#000000ff
line (493.714,386.411) (491.383,387.756) stroke=3.125/#000000ff
line (490.570,379.616) (487.074,381.634) stroke=3.125/#000000ff
line (487.427,372.822) (482.765,375.511) stroke=3.125/#000000ff
line (484.284,366.027) (478.457,369.389) stroke=3.125/#000000ff
line (481.141,359.233) (474.148,363.267) stroke=3.125/#000000ff
rect (406.177,312.833)-(484.510,359.167) fill=#ffffffff stroke=0.000/#00000000 corner=0/0/0/0 kind=Outside blur=0.000 round_px=None angle=0.000 brush=none
text "HO" at=(406.344,305.000) sections=["HO":#000000ff@52.083] families=[Proportional] override=none opacity=1.000 angle=0.000 fallback=#000000ff underline=0.000/#00000000
"#;

const DECORATED_ATOMS: &str = r#"
clip (100.000,100.000)-(900.000,700.000)
rect (100.000,100.000)-(900.000,700.000) fill=#ffffffff stroke=0.000/#00000000 corner=0/0/0/0 kind=Outside blur=0.000 round_px=None angle=0.000 brush=none
path closed=true fill=#00640080 stroke=0.000/#00000000 pts=[(500.000,400.000) (575.000,400.000) (462.500,465.000)] kind=Middle
line (500.000,400.000) (554.286,400.000) stroke=3.125/#000000ff
line (494.135,396.616) (470.626,437.366) stroke=3.125/#000000ff
line (505.865,403.384) (482.355,444.134) stroke=3.125/#000000ff
line (500.000,400.000) (462.500,335.000) stroke=3.125/#000000ff
line (462.500,335.000) (411.594,335.000) stroke=3.125/#000000ff
line (462.500,321.458) (411.594,321.458) stroke=3.125/#000000ff
line (462.500,348.542) (411.594,348.542) stroke=3.125/#000000ff
rect (366.177,312.833)-(409.510,359.167) fill=#ffffffff stroke=0.000/#00000000 corner=0/0/0/0 kind=Outside blur=0.000 round_px=None angle=0.000 brush=none
rect (441.177,442.833)-(484.510,489.167) fill=#ffffffff stroke=0.000/#00000000 corner=0/0/0/0 kind=Outside blur=0.000 round_px=None angle=0.000 brush=none
rect (556.370,376.042)-(673.234,431.500) fill=#ffffffff stroke=0.000/#00000000 corner=0/0/0/0 kind=Outside blur=0.000 round_px=None angle=0.000 brush=none
circle c=(500.000,400.000) r=14.000 fill=#00000000 stroke=2.000/#5082ffff
circle c=(575.000,400.000) r=18.000 fill=#00000000 stroke=2.000/#ff8c00ff
circle c=(575.000,400.000) r=14.000 fill=#00000000 stroke=2.000/#5082ffff
circle c=(575.000,400.000) r=11.000 fill=#00000000 stroke=1.500/#32b432ff
text "NH" at=(556.536,370.000) sections=["NH":#000000ff@52.083] families=[Proportional] override=none opacity=1.000 angle=0.000 fallback=#000000ff underline=0.000/#00000000
text "3" at=(629.505,393.333) sections=["3":#000000ff@36.458] families=[Proportional] override=none opacity=1.000 angle=0.000 fallback=#000000ff underline=0.000/#00000000
text "+" at=(650.068,365.208) sections=["+":#000000ff@36.458] families=[Proportional] override=none opacity=1.000 angle=0.000 fallback=#000000ff underline=0.000/#00000000
text "O" at=(442.344,435.000) sections=["O":#000000ff@52.083] families=[Proportional] override=none opacity=1.000 angle=0.000 fallback=#000000ff underline=0.000/#00000000
line (403.500,335.000) (402.717,339.944) stroke=1.500/#dc1e1eff
line (400.444,344.405) (396.905,347.944) stroke=1.500/#dc1e1eff
line (392.444,350.217) (387.500,351.000) stroke=1.500/#dc1e1eff
line (382.556,350.217) (378.095,347.944) stroke=1.500/#dc1e1eff
line (374.556,344.405) (372.283,339.944) stroke=1.500/#dc1e1eff
line (371.500,335.000) (372.283,330.056) stroke=1.500/#dc1e1eff
line (374.556,325.595) (378.095,322.056) stroke=1.500/#dc1e1eff
line (382.556,319.783) (387.500,319.000) stroke=1.500/#dc1e1eff
line (392.444,319.783) (396.905,322.056) stroke=1.500/#dc1e1eff
line (400.444,325.595) (402.717,330.056) stroke=1.500/#dc1e1eff
text "O" at=(367.344,305.000) sections=["O":#000000ff@52.083] families=[Proportional] override=none opacity=1.000 angle=0.000 fallback=#000000ff underline=0.000/#00000000
line (537.500,392.000) (537.500,374.000) stroke=1.000/#5082ffff
circle c=(537.500,374.000) r=5.000 fill=#ffffffff stroke=1.500/#5082ffff
"#;

const HOVERED_BOND: &str = r#"
clip (100.000,100.000)-(900.000,700.000)
rect (100.000,100.000)-(900.000,700.000) fill=#ffffffff stroke=0.000/#00000000 corner=0/0/0/0 kind=Outside blur=0.000 round_px=None angle=0.000 brush=none
line (407.500,390.000) (520.000,446.250) stroke=4.688/#32b432ff
line (416.584,371.832) (512.209,419.644) stroke=4.688/#32b432ff
line (520.000,446.250) (593.664,409.418) stroke=4.688/#000000ff
rect (596.789,350.750)-(671.289,425.250) fill=#ffffffff stroke=0.000/#00000000 corner=0/0/0/0 kind=Outside blur=0.000 round_px=None angle=0.000 brush=none
text "Cl" at=(599.039,345.000) sections=["Cl":#000000ff@78.125] families=[Proportional] override=none opacity=1.000 angle=0.000 fallback=#000000ff underline=0.000/#00000000
"#;

const OVERLAYS: &str = r#"
# bond preview
clip (100.000,100.000)-(900.000,700.000)
rect (100.000,100.000)-(900.000,700.000) fill=#ffffffff stroke=0.000/#00000000 corner=0/0/0/0 kind=Outside blur=0.000 round_px=None angle=0.000 brush=none
rect (482.974,377.833)-(519.307,424.167) fill=#ffffffff stroke=0.000/#00000000 corner=0/0/0/0 kind=Outside blur=0.000 round_px=None angle=0.000 brush=none
text "C" at=(484.141,370.000) sections=["C":#000000ff@52.083] families=[Proportional] override=none opacity=1.000 angle=0.000 fallback=#000000ff underline=0.000/#00000000
line (500.000,400.000) (590.000,430.000) stroke=1.500/#3863b4b4
# lasso
clip (100.000,100.000)-(900.000,700.000)
rect (100.000,100.000)-(900.000,700.000) fill=#ffffffff stroke=0.000/#00000000 corner=0/0/0/0 kind=Outside blur=0.000 round_px=None angle=0.000 brush=none
rect (478.677,377.833)-(522.010,424.167) fill=#ffffffff stroke=0.000/#00000000 corner=0/0/0/0 kind=Outside blur=0.000 round_px=None angle=0.000 brush=none
text "O" at=(479.844,370.000) sections=["O":#000000ff@52.083] families=[Proportional] override=none opacity=1.000 angle=0.000 fallback=#000000ff underline=0.000/#00000000
mesh vertices=8 indices=12
path closed=true fill=#00000000 stroke=1.500/#5082ffff pts=[(380.000,310.000) (420.000,310.000) (460.000,320.000) (440.000,380.000)] kind=Middle
"#;

const SHADOWED_RING_WITH_LABELS: &str = r#"
clip (100.000,100.000)-(900.000,700.000)
rect (100.000,100.000)-(900.000,700.000) fill=#ffffffff stroke=0.000/#00000000 corner=0/0/0/0 kind=Outside blur=0.000 round_px=None angle=0.000 brush=none
path closed=true fill=#04040517 stroke=0.000/#00000000 pts=[(505.000,407.500) (580.000,407.500) (542.500,472.500)] kind=Middle
line (505.000,407.500) (559.286,407.500) stroke=3.125/#06070824
line (565.433,432.750) (556.490,448.250) stroke=3.125/#06070824
line (528.510,448.250) (505.000,407.500) stroke=3.125/#06070824
text "NH" at=(561.536,377.500) sections=["NH":#000000ff@52.083] families=[Proportional] override=#06070824 opacity=1.000 angle=0.000 fallback=#06070824 underline=0.000/#00000000
text "O" at=(522.344,442.500) sections=["O":#000000ff@52.083] families=[Proportional] override=#06070824 opacity=1.000 angle=0.000 fallback=#06070824 underline=0.000/#00000000
path closed=true fill=#04040517 stroke=1.500/#04040517 pts=[(505.000,407.500) (580.000,407.500) (542.500,472.500)] kind=Middle
line (505.000,407.500) (559.286,407.500) stroke=4.625/#06070824
line (565.433,432.750) (556.490,448.250) stroke=4.625/#06070824
line (528.510,448.250) (505.000,407.500) stroke=4.625/#06070824
text "NH" at=(561.911,377.875) sections=["NH":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "NH" at=(561.911,377.125) sections=["NH":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "NH" at=(561.161,377.875) sections=["NH":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "NH" at=(561.161,377.125) sections=["NH":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "O" at=(522.719,442.875) sections=["O":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "O" at=(522.719,442.125) sections=["O":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "O" at=(521.969,442.875) sections=["O":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "O" at=(521.969,442.125) sections=["O":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
path closed=true fill=#04040517 stroke=3.000/#04040517 pts=[(505.000,407.500) (580.000,407.500) (542.500,472.500)] kind=Middle
line (505.000,407.500) (559.286,407.500) stroke=6.125/#06070824
line (565.433,432.750) (556.490,448.250) stroke=6.125/#06070824
line (528.510,448.250) (505.000,407.500) stroke=6.125/#06070824
text "NH" at=(562.286,378.250) sections=["NH":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "NH" at=(562.286,376.750) sections=["NH":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "NH" at=(560.786,378.250) sections=["NH":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "NH" at=(560.786,376.750) sections=["NH":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "O" at=(523.094,443.250) sections=["O":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "O" at=(523.094,441.750) sections=["O":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "O" at=(521.594,443.250) sections=["O":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "O" at=(521.594,441.750) sections=["O":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
path closed=true fill=#04040517 stroke=4.500/#04040517 pts=[(505.000,407.500) (580.000,407.500) (542.500,472.500)] kind=Middle
line (505.000,407.500) (559.286,407.500) stroke=7.625/#06070824
line (565.433,432.750) (556.490,448.250) stroke=7.625/#06070824
line (528.510,448.250) (505.000,407.500) stroke=7.625/#06070824
text "NH" at=(562.661,378.625) sections=["NH":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "NH" at=(562.661,376.375) sections=["NH":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "NH" at=(560.411,378.625) sections=["NH":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "NH" at=(560.411,376.375) sections=["NH":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "O" at=(523.469,443.625) sections=["O":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "O" at=(523.469,441.375) sections=["O":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "O" at=(521.219,443.625) sections=["O":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "O" at=(521.219,441.375) sections=["O":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
path closed=true fill=#04040517 stroke=6.000/#04040517 pts=[(505.000,407.500) (580.000,407.500) (542.500,472.500)] kind=Middle
line (505.000,407.500) (559.286,407.500) stroke=9.125/#06070824
line (565.433,432.750) (556.490,448.250) stroke=9.125/#06070824
line (528.510,448.250) (505.000,407.500) stroke=9.125/#06070824
text "NH" at=(563.036,379.000) sections=["NH":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "NH" at=(563.036,376.000) sections=["NH":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "NH" at=(560.036,379.000) sections=["NH":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "NH" at=(560.036,376.000) sections=["NH":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "O" at=(523.844,444.000) sections=["O":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "O" at=(523.844,441.000) sections=["O":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "O" at=(520.844,444.000) sections=["O":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "O" at=(520.844,441.000) sections=["O":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
path closed=true fill=#004b7da0 stroke=0.000/#00000000 pts=[(500.000,400.000) (575.000,400.000) (537.500,465.000)] kind=Middle
line (500.000,400.000) (554.286,400.000) stroke=3.125/#000000ff
line (560.433,425.250) (551.490,440.750) stroke=3.125/#5082ffff
line (523.510,440.750) (500.000,400.000) stroke=3.125/#000000ff
rect (516.177,442.833)-(559.510,489.167) fill=#ffffffff stroke=0.000/#00000000 corner=0/0/0/0 kind=Outside blur=0.000 round_px=None angle=0.000 brush=none
rect (556.370,378.833)-(629.703,423.167) fill=#ffffffff stroke=0.000/#00000000 corner=0/0/0/0 kind=Outside blur=0.000 round_px=None angle=0.000 brush=none
clip (516.177,442.833)-(559.510,489.167)
path closed=true fill=#04040517 stroke=0.000/#00000000 pts=[(505.000,407.500) (580.000,407.500) (542.500,472.500)] kind=Middle
line (505.000,407.500) (559.286,407.500) stroke=3.125/#06070824
line (565.433,432.750) (556.490,448.250) stroke=3.125/#06070824
line (528.510,448.250) (505.000,407.500) stroke=3.125/#06070824
text "NH" at=(561.536,377.500) sections=["NH":#000000ff@52.083] families=[Proportional] override=#06070824 opacity=1.000 angle=0.000 fallback=#06070824 underline=0.000/#00000000
text "O" at=(522.344,442.500) sections=["O":#000000ff@52.083] families=[Proportional] override=#06070824 opacity=1.000 angle=0.000 fallback=#06070824 underline=0.000/#00000000
path closed=true fill=#04040517 stroke=1.500/#04040517 pts=[(505.000,407.500) (580.000,407.500) (542.500,472.500)] kind=Middle
line (505.000,407.500) (559.286,407.500) stroke=4.625/#06070824
line (565.433,432.750) (556.490,448.250) stroke=4.625/#06070824
line (528.510,448.250) (505.000,407.500) stroke=4.625/#06070824
text "NH" at=(561.911,377.875) sections=["NH":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "NH" at=(561.911,377.125) sections=["NH":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "NH" at=(561.161,377.875) sections=["NH":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "NH" at=(561.161,377.125) sections=["NH":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "O" at=(522.719,442.875) sections=["O":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "O" at=(522.719,442.125) sections=["O":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "O" at=(521.969,442.875) sections=["O":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "O" at=(521.969,442.125) sections=["O":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
path closed=true fill=#04040517 stroke=3.000/#04040517 pts=[(505.000,407.500) (580.000,407.500) (542.500,472.500)] kind=Middle
line (505.000,407.500) (559.286,407.500) stroke=6.125/#06070824
line (565.433,432.750) (556.490,448.250) stroke=6.125/#06070824
line (528.510,448.250) (505.000,407.500) stroke=6.125/#06070824
text "NH" at=(562.286,378.250) sections=["NH":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "NH" at=(562.286,376.750) sections=["NH":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "NH" at=(560.786,378.250) sections=["NH":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "NH" at=(560.786,376.750) sections=["NH":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "O" at=(523.094,443.250) sections=["O":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "O" at=(523.094,441.750) sections=["O":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "O" at=(521.594,443.250) sections=["O":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "O" at=(521.594,441.750) sections=["O":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
path closed=true fill=#04040517 stroke=4.500/#04040517 pts=[(505.000,407.500) (580.000,407.500) (542.500,472.500)] kind=Middle
line (505.000,407.500) (559.286,407.500) stroke=7.625/#06070824
line (565.433,432.750) (556.490,448.250) stroke=7.625/#06070824
line (528.510,448.250) (505.000,407.500) stroke=7.625/#06070824
text "NH" at=(562.661,378.625) sections=["NH":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "NH" at=(562.661,376.375) sections=["NH":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "NH" at=(560.411,378.625) sections=["NH":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "NH" at=(560.411,376.375) sections=["NH":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "O" at=(523.469,443.625) sections=["O":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "O" at=(523.469,441.375) sections=["O":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "O" at=(521.219,443.625) sections=["O":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "O" at=(521.219,441.375) sections=["O":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
path closed=true fill=#04040517 stroke=6.000/#04040517 pts=[(505.000,407.500) (580.000,407.500) (542.500,472.500)] kind=Middle
line (505.000,407.500) (559.286,407.500) stroke=9.125/#06070824
line (565.433,432.750) (556.490,448.250) stroke=9.125/#06070824
line (528.510,448.250) (505.000,407.500) stroke=9.125/#06070824
text "NH" at=(563.036,379.000) sections=["NH":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "NH" at=(563.036,376.000) sections=["NH":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "NH" at=(560.036,379.000) sections=["NH":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "NH" at=(560.036,376.000) sections=["NH":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "O" at=(523.844,444.000) sections=["O":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "O" at=(523.844,441.000) sections=["O":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "O" at=(520.844,444.000) sections=["O":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "O" at=(520.844,441.000) sections=["O":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
clip (556.370,378.833)-(629.703,423.167)
path closed=true fill=#04040517 stroke=0.000/#00000000 pts=[(505.000,407.500) (580.000,407.500) (542.500,472.500)] kind=Middle
line (505.000,407.500) (559.286,407.500) stroke=3.125/#06070824
line (565.433,432.750) (556.490,448.250) stroke=3.125/#06070824
line (528.510,448.250) (505.000,407.500) stroke=3.125/#06070824
text "NH" at=(561.536,377.500) sections=["NH":#000000ff@52.083] families=[Proportional] override=#06070824 opacity=1.000 angle=0.000 fallback=#06070824 underline=0.000/#00000000
text "O" at=(522.344,442.500) sections=["O":#000000ff@52.083] families=[Proportional] override=#06070824 opacity=1.000 angle=0.000 fallback=#06070824 underline=0.000/#00000000
path closed=true fill=#04040517 stroke=1.500/#04040517 pts=[(505.000,407.500) (580.000,407.500) (542.500,472.500)] kind=Middle
line (505.000,407.500) (559.286,407.500) stroke=4.625/#06070824
line (565.433,432.750) (556.490,448.250) stroke=4.625/#06070824
line (528.510,448.250) (505.000,407.500) stroke=4.625/#06070824
text "NH" at=(561.911,377.875) sections=["NH":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "NH" at=(561.911,377.125) sections=["NH":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "NH" at=(561.161,377.875) sections=["NH":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "NH" at=(561.161,377.125) sections=["NH":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "O" at=(522.719,442.875) sections=["O":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "O" at=(522.719,442.125) sections=["O":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "O" at=(521.969,442.875) sections=["O":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "O" at=(521.969,442.125) sections=["O":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
path closed=true fill=#04040517 stroke=3.000/#04040517 pts=[(505.000,407.500) (580.000,407.500) (542.500,472.500)] kind=Middle
line (505.000,407.500) (559.286,407.500) stroke=6.125/#06070824
line (565.433,432.750) (556.490,448.250) stroke=6.125/#06070824
line (528.510,448.250) (505.000,407.500) stroke=6.125/#06070824
text "NH" at=(562.286,378.250) sections=["NH":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "NH" at=(562.286,376.750) sections=["NH":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "NH" at=(560.786,378.250) sections=["NH":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "NH" at=(560.786,376.750) sections=["NH":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "O" at=(523.094,443.250) sections=["O":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "O" at=(523.094,441.750) sections=["O":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "O" at=(521.594,443.250) sections=["O":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "O" at=(521.594,441.750) sections=["O":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
path closed=true fill=#04040517 stroke=4.500/#04040517 pts=[(505.000,407.500) (580.000,407.500) (542.500,472.500)] kind=Middle
line (505.000,407.500) (559.286,407.500) stroke=7.625/#06070824
line (565.433,432.750) (556.490,448.250) stroke=7.625/#06070824
line (528.510,448.250) (505.000,407.500) stroke=7.625/#06070824
text "NH" at=(562.661,378.625) sections=["NH":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "NH" at=(562.661,376.375) sections=["NH":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "NH" at=(560.411,378.625) sections=["NH":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "NH" at=(560.411,376.375) sections=["NH":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "O" at=(523.469,443.625) sections=["O":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "O" at=(523.469,441.375) sections=["O":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "O" at=(521.219,443.625) sections=["O":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "O" at=(521.219,441.375) sections=["O":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
path closed=true fill=#04040517 stroke=6.000/#04040517 pts=[(505.000,407.500) (580.000,407.500) (542.500,472.500)] kind=Middle
line (505.000,407.500) (559.286,407.500) stroke=9.125/#06070824
line (565.433,432.750) (556.490,448.250) stroke=9.125/#06070824
line (528.510,448.250) (505.000,407.500) stroke=9.125/#06070824
text "NH" at=(563.036,379.000) sections=["NH":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "NH" at=(563.036,376.000) sections=["NH":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "NH" at=(560.036,379.000) sections=["NH":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "NH" at=(560.036,376.000) sections=["NH":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "O" at=(523.844,444.000) sections=["O":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "O" at=(523.844,441.000) sections=["O":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "O" at=(520.844,444.000) sections=["O":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
text "O" at=(520.844,441.000) sections=["O":#000000ff@52.083] families=[Proportional] override=#02020209 opacity=1.000 angle=0.000 fallback=#02020209 underline=0.000/#00000000
clip (100.000,100.000)-(900.000,700.000)
text "NH" at=(556.536,370.000) sections=["NH":#000000ff@52.083] families=[Proportional] override=none opacity=1.000 angle=0.000 fallback=#000000ff underline=0.000/#00000000
text "O" at=(517.344,435.000) sections=["O":#000000ff@52.083] families=[Proportional] override=none opacity=1.000 angle=0.000 fallback=#000000ff underline=0.000/#00000000
"#;
