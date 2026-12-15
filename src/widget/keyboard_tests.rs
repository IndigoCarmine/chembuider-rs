//! Keyboard-only reachability: can every structure be drawn without touching the mouse?
//!
//! The objective this file measures is concrete: **every structure
//! `scripts/gen_test_structures.py` generates must be buildable with the keyboard alone.**
//! That is the 123 fixtures in `tests/fixtures/rendering/` (the other two,
//! [`NON_SCRIPT_FIXTURES`](crate::testkit::NON_SCRIPT_FIXTURES), are hand-made geometry cases).
//!
//! Every test here drives the real widget through [`crate::testkit`], which sends key events
//! and *no pointer events at all*, and asserts after each frame that no hover was fabricated.

use crate::molecule::canonical::is_isomorphic;
use crate::molecule::{BondOrder, Molecule};
use crate::testkit::{load_fixture, type_keys};
use crate::widget::draw;

/// Count bonds of a given order — the cheap check for "did the bond key land?".
fn count_order(mol: &Molecule, order: BondOrder) -> usize {
    mol.bonds.iter().filter(|b| b.order == order).count()
}

// ═══════════════════════════════════════════════════════════════════════════════
// Bootstrap
// ═══════════════════════════════════════════════════════════════════════════════

/// On an empty canvas only keys that `place_element_at_cursor` accepts can start a structure:
/// with no atom to hover and no hotspot to build from, everything else has no target.
///
/// This is the single most important thing to know when writing a key sequence, so it is
/// pinned here rather than left to be rediscovered.
#[test]
fn only_single_atom_keys_can_start_a_structure() {
    for key in ["c", "o", "n", "s", "f", "b"] {
        let editor = type_keys(key);
        assert!(
            !editor.molecule.atoms.is_empty(),
            "{key:?} should seed a structure on an empty canvas",
        );
        assert!(
            editor.hotspot_atom.is_some(),
            "{key:?} must leave a hotspot, or nothing can be built from it",
        );
    }

    for key in ["a", "1", "6"] {
        let editor = type_keys(key);
        assert!(
            editor.molecule.atoms.is_empty(),
            "{key:?} (benzene/chain/ring) has no target on an empty canvas and must do nothing",
        );
    }
}

// ═══════════════════════════════════════════════════════════════════════════════
// Bond targeting (Shift+arrow)
// ═══════════════════════════════════════════════════════════════════════════════

/// No atom may carry more than one double bond — that would be a pentavalent carbon.
///
/// This is a chemistry invariant, not a keyboard one: it caught `fuse_fragment_onto_bond`
/// adopting a free-standing ring's Kekulé pattern verbatim when fusing onto a bond whose
/// atoms already had double bonds, which produced impossible ring-fusion carbons.
fn assert_no_overvalent_atom(mol: &Molecule, what: &str) {
    for a in &mol.atoms {
        let doubles = mol.bonds.iter()
            .filter(|b| (b.begin == a.id || b.end == a.id) && b.order == BondOrder::Double)
            .count();
        assert!(
            doubles <= 1,
            "{what}: atom {} ({}) carries {doubles} double bonds",
            a.id, a.element,
        );
    }
}

/// Shift+arrow selects the bond towards the neighbour in that direction.
#[test]
fn shift_arrow_targets_a_bond() {
    // `c` seeds a carbon, `1` extends a one-carbon chain, so there is a bond to target.
    let editor = type_keys("c 1");
    assert_eq!(editor.molecule.bonds.len(), 1, "`c 1` should build one bond");
    assert!(editor.hotspot_bond.is_none(), "no bond targeted yet");

    // The chain grows up-and-right and the hotspot advances to the new atom, so the bond
    // now lies back to the left.
    let editor = type_keys("c 1 Shift+ArrowLeft");
    assert!(
        editor.hotspot_bond.is_some(),
        "Shift+arrow along a bond must target it; without this, no bond action is reachable",
    );

    // Pointing away from every neighbour targets nothing rather than guessing.
    let editor = type_keys("c 1 Shift+ArrowRight");
    assert!(editor.hotspot_bond.is_none(), "no neighbour in that direction");
}

/// A plain arrow moves the atom hotspot and must drop any bond target, which would otherwise
/// point at a bond nowhere near the new position.
#[test]
fn plain_arrow_clears_the_bond_target() {
    let editor = type_keys("c 1 Shift+ArrowLeft ArrowLeft");
    assert!(editor.hotspot_bond.is_none(), "moving the atom hotspot must clear the bond target");
}

#[test]
fn space_clears_the_bond_target() {
    let editor = type_keys("c 1 Shift+ArrowLeft Space");
    assert!(editor.hotspot_bond.is_none());
    assert!(editor.hotspot_atom.is_none());
}

// ═══════════════════════════════════════════════════════════════════════════════
// The two capabilities the goal actually requires
// ═══════════════════════════════════════════════════════════════════════════════

/// Bond order. 271 of the goal set's bonds are double and 7 are triple, spread across most
/// of the 123 structures, so this is the single most load-bearing capability.
#[test]
fn bond_order_is_reachable_by_keyboard() {
    let editor = type_keys("c 1 Shift+ArrowLeft 2");
    assert_eq!(
        count_order(&editor.molecule, BondOrder::Double), 1,
        "`2` on a targeted bond should make it double",
    );

    let editor = type_keys("c 1 Shift+ArrowLeft 3");
    assert_eq!(
        count_order(&editor.molecule, BondOrder::Triple), 1,
        "`3` on a targeted bond should make it triple",
    );
}

/// Ring fusion. 20 of the goal set are polycyclic (naphthalene, indole, caffeine, purine,
/// quinoline, …) and every one of them needs a ring fused onto an existing bond.
#[test]
fn ring_fusion_is_reachable_by_keyboard() {
    // Benzene from a seed carbon, then fuse a second benzene onto one of its bonds.
    let one_ring = type_keys("c a");
    assert_eq!(one_ring.molecule.atoms.len(), 6, "`c a` should build benzene");

    let fused = type_keys("c a Shift+ArrowRight a");
    assert_eq!(
        fused.molecule.atoms.len(), 10,
        "fusing benzene onto a benzene bond should give naphthalene's 10 atoms",
    );
    assert_no_overvalent_atom(&fused.molecule, "benzene fused onto benzene");
    assert!(
        is_isomorphic(&fused.molecule, &load_fixture("naphthalene")),
        "keyboard-built fused rings should match the naphthalene fixture",
    );
}

// ═══════════════════════════════════════════════════════════════════════════════
// Ring geometry
// ═══════════════════════════════════════════════════════════════════════════════

/// Every bond length in the molecule, in molecular units.
fn bond_lengths(mol: &Molecule) -> Vec<f32> {
    mol.bonds
        .iter()
        .map(|b| {
            let a = mol.atom_by_id(b.begin).expect("bond begin exists").pos;
            let c = mol.atom_by_id(b.end).expect("bond end exists").pos;
            (a[0] - c[0]).hypot(a[1] - c[1])
        })
        .collect()
}

/// A ring key must draw its ring at the same scale as everything else the editor draws.
///
/// `Fragment::ring` was built from a **unit** n-gon (side 1.0) while chains, the JSON
/// fragments and `fuse_ring_onto_bond` all work in `DEFAULT_BOND_LENGTH` (1.5) — so `6`
/// produced a cyclohexane two thirds the size of a `a`-built benzene sitting right next to it.
#[test]
fn ring_keys_use_the_standard_bond_length() {
    const L: f32 = crate::widget::DEFAULT_BOND_LENGTH;
    for (key, n) in [("v", 3), ("4", 4), ("5", 5), ("6", 6), ("7", 7), ("8", 8)] {
        let e = type_keys(&format!("c {key}"));
        assert_eq!(e.molecule.atoms.len(), n, "`c {key}` should build a {n}-membered ring");
        assert_eq!(e.molecule.bonds.len(), n, "`c {key}` should close the ring");
        for len in bond_lengths(&e.molecule) {
            assert!(
                (len - L).abs() < 0.01,
                "`c {key}`: ring edge is {len:.3}, expected the standard bond length {L}",
            );
        }
    }
}

/// The two routes to a six-ring — the ring key and the benzene fragment — must agree.
///
/// They are drawn side by side all the time (a cyclohexane hung off a benzene), so any
/// mismatch is immediately visible as one ring being smaller than the other.
#[test]
fn ring_key_and_benzene_fragment_build_the_same_hexagon() {
    let ring = bond_lengths(&type_keys("c 6").molecule);
    let benz = bond_lengths(&type_keys("c a").molecule);
    let mean = |v: &[f32]| v.iter().sum::<f32>() / v.len() as f32;
    let (r, b) = (mean(&ring), mean(&benz));
    assert!(
        (r - b).abs() < 0.01,
        "`6` builds edges of {r:.3} but `a` builds {b:.3} — the same ring at two scales",
    );
}

/// Fusing a *saturated* ring must leave the fragment's own orders alone — the Kekulé repair
/// is a fallback for invalid patterns, not a licence to invent double bonds.
#[test]
fn fusing_a_saturated_ring_adds_no_double_bonds() {
    let fused = type_keys("c 6 Shift+ArrowRight 6");
    assert_eq!(
        count_order(&fused.molecule, BondOrder::Double), 0,
        "fusing cyclohexane onto cyclohexane must stay fully saturated",
    );
}

/// `c` seeds a carbon on an empty canvas but *branches* once a hotspot exists.
///
/// These two behaviours share one key, and the cursor-placement path runs first, so an
/// unconditional carbon there made a methyl branch unreachable by keyboard: `c` dropped a
/// disconnected atom next to the structure instead.
/// A heteroatom must be able to *join* the structure, not just land beside it.
///
/// With no pointer there is no cursor to aim at, so dropping the atom at `last_mouse_mol`
/// left it as its own component: `c 1 o` produced a loose oxygen rather than an alcohol.
/// Since almost every structure in the goal set hangs a heteroatom off a carbon skeleton,
/// this single behaviour gated most of the objective.
#[test]
fn heteroatom_keys_join_the_structure() {
    let e = type_keys("c 1 O");
    assert_eq!(e.molecule.atoms.len(), 2, "`O` should retarget the hotspot, not add an atom");
    assert_eq!(e.molecule.bonds.len(), 1, "the oxygen must stay bonded to the carbon");
    assert!(
        e.molecule.atoms.iter().any(|a| a.element == "O"),
        "the hotspot atom should have become oxygen",
    );

    // Clearing the hotspot restores deliberate placement of a separate atom.
    let loose = type_keys("c 1 Space ArrowRight ArrowRight ArrowRight O");
    assert_eq!(loose.molecule.atoms.len(), 3);
    assert_eq!(loose.molecule.bonds.len(), 1, "with no hotspot, `O` seeds a separate component");
}

// ═══════════════════════════════════════════════════════════════════════════════
// Heteroatom survival
// ═══════════════════════════════════════════════════════════════════════════════

/// How many atoms of each element the molecule has.
fn elements(mol: &Molecule) -> std::collections::BTreeMap<&str, usize> {
    let mut out = std::collections::BTreeMap::new();
    for a in &mol.atoms {
        *out.entry(a.element.as_str()).or_insert(0) += 1;
    }
    out
}

/// A skeleton fragment grows *from* the hotspot atom; it does not replace it.
///
/// Every carbon-rooted fragment used to overwrite the atom it was grown from, so `a` on a
/// nitrogen erased the nitrogen and built plain benzene. The whole point of standing on an
/// N and pressing the benzene key is pyridine.
#[test]
fn a_carbon_rooted_fragment_keeps_the_heteroatom_it_grows_from() {
    for (keys, elem) in [("N a", "N"), ("O a", "O"), ("s a", "S")] {
        let e = type_keys(keys);
        assert_eq!(
            e.molecule.atoms.len(), 6,
            "`{keys}` should build one six-ring, got {:?}", elements(&e.molecule),
        );
        assert_eq!(
            elements(&e.molecule).get(elem), Some(&1),
            "`{keys}` must keep its {elem}, got {:?}", elements(&e.molecule),
        );
        assert_eq!(
            elements(&e.molecule).get("C"), Some(&5),
            "`{keys}`: the other five ring atoms are carbon, got {:?}", elements(&e.molecule),
        );
    }

    // The headline case, against the real structure.
    assert!(
        is_isomorphic(&type_keys("N a").molecule, &load_fixture("pyridine")),
        "`N a` should be pyridine",
    );

    // Ring keys go through the same path, so they behave the same way.
    let e = type_keys("N 6");
    assert_eq!(elements(&e.molecule).get("N"), Some(&1), "`N 6` should be a piperidine ring");
    assert_eq!(elements(&e.molecule).get("C"), Some(&5));
}

/// Charge belongs to the atom, not to the fragment grown off it.
///
/// Element and charge are set together, so preserving one while resetting the other would
/// silently neutralise an N⁺ the moment a ring was grown from it.
#[test]
fn growing_a_skeleton_keeps_the_atoms_charge() {
    let e = type_keys("N + a");
    let n = e.molecule.atoms.iter().find(|a| a.element == "N").expect("the N survives");
    assert_eq!(n.charge, 1, "the charge must survive the ring too");
}

/// On a plain carbon nothing changes: `a` is still benzene.
#[test]
fn a_carbon_rooted_fragment_on_a_carbon_is_unchanged() {
    let e = type_keys("c a");
    assert_eq!(elements(&e.molecule), std::collections::BTreeMap::from([("C", 6)]));
}

/// A *heteroatom-rooted* fragment still retargets the atom — that is what the key means.
///
/// `o` is "make this an OH", not "hang an OH off this carbon"; the same for `n` (NH2) and
/// the halogens. Keeping the old element here would give C–O–H where the user asked for a
/// two-atom alcohol.
#[test]
fn a_heteroatom_rooted_fragment_still_retargets_the_atom() {
    let e = type_keys("c 1 o");
    assert_eq!(e.molecule.atoms.len(), 3, "`o` inserts O–H onto the hotspot carbon");
    assert_eq!(
        elements(&e.molecule).get("C"), Some(&1),
        "the hotspot carbon must have *become* the O, got {:?}", elements(&e.molecule),
    );
    assert_eq!(elements(&e.molecule).get("O"), Some(&1));

    // Retargeting one heteroatom to another is still allowed.
    let e = type_keys("O 1 1 n");
    assert_eq!(
        elements(&e.molecule).get("N"), Some(&1),
        "`n` on a carbon must give the N of an NH2, got {:?}", elements(&e.molecule),
    );
}

/// Hydrogen is a cap, not a skeleton atom, so it is not preserved: a ring vertex or chain
/// carbon can never be an H, and leaving one there produces a structure nothing can fix.
#[test]
fn hydrogen_is_not_preserved_by_a_skeleton_fragment() {
    let e = type_keys("c 1 h a");
    assert_eq!(
        elements(&e.molecule).get("H"), None,
        "the H should have become the ring's carbon, got {:?}", elements(&e.molecule),
    );
}

/// Fusing onto a bond never touched the shared atoms' elements — this pins that, because the
/// atom path's fix would be pointless if the bond path still flattened heteroatoms.
#[test]
fn fusing_onto_a_bond_keeps_both_shared_atoms() {
    let e = type_keys("N 1 Shift+ArrowLeft a");
    assert_eq!(e.molecule.atoms.len(), 6, "benzene fused onto the N–C bond is a six-ring");
    assert_eq!(
        elements(&e.molecule).get("N"), Some(&1),
        "the fused ring must keep the nitrogen, got {:?}", elements(&e.molecule),
    );
}

// ═══════════════════════════════════════════════════════════════════════════════
// Parity gaps: reachable without a pointer, but not needed by the goal set
// ═══════════════════════════════════════════════════════════════════════════════

/// A second, *disconnected* component needs the insertion cursor to move — otherwise every
/// seeded atom lands on the same coordinate and snaps into the first component.
///
/// `ammonium_acetate` is the only structure in the goal set that needs this, but "all 123"
/// means it is required.
#[test]
fn a_disconnected_component_can_be_placed_apart() {
    // Seed an oxygen, drop the hotspot, walk the insertion cursor away, seed a nitrogen.
    let editor = type_keys("o Space ArrowRight ArrowRight ArrowRight n");
    assert_eq!(editor.molecule.atoms.len(), 2, "both atoms should exist");
    assert!(
        editor.molecule.bonds.is_empty(),
        "the two atoms must stay unbonded — they are separate components",
    );

    let (a, b) = (&editor.molecule.atoms[0], &editor.molecule.atoms[1]);
    let dist = ((a.pos[0] - b.pos[0]).powi(2) + (a.pos[1] - b.pos[1]).powi(2)).sqrt();
    assert!(
        dist > crate::molecule::Molecule::SNAP_RADIUS,
        "components placed {dist} apart would snap together",
    );
}

/// Deletion must work with no pointer, falling back to the keyboard target.
#[test]
fn delete_is_reachable_by_keyboard() {
    let built = type_keys("c 1");
    assert_eq!(built.molecule.atoms.len(), 2);

    // Delete acts on the hotspot atom, which `1` left on the newly added carbon.
    let after = type_keys("c 1 Delete");
    assert_eq!(after.molecule.atoms.len(), 1, "Delete should remove the hotspot atom");

    // An explicitly targeted bond outranks the lingering atom hotspot.
    let after = type_keys("c 1 Shift+ArrowLeft Delete");
    assert_eq!(after.molecule.atoms.len(), 2, "atoms should survive a bond delete");
    assert!(after.molecule.bonds.is_empty(), "the targeted bond should be gone");
}

/// The label editor, driven entirely from the keyboard.
///
/// This is the app's escape hatch for any element with no shortcut of its own — bare P and Si
/// have none, so it is the *only* route to `triphenylphosphine` or `tms_ether`. It had no test
/// at all until the harness learned to emit [`egui::Event::Text`]; before that the feature
/// looked like a product gap when it was really a gap in what the tests could drive.
///
/// `` ` `` opens the editor on the hotspot atom with its current element pre-selected, typing
/// replaces that selection, and Enter commits it straight into `atom.element`.
#[test]
fn label_editing_is_reachable_by_keyboard() {
    let e = type_keys("c 1 ` text:P Enter");
    assert_eq!(e.molecule.atoms.len(), 2, "editing a label must not add or remove atoms");
    assert_eq!(e.molecule.bonds.len(), 1, "nor disturb its bonds");
    assert!(
        e.molecule.atoms.iter().any(|a| a.element == "P"),
        "`` ` `` + text + Enter should write the typed element, got {:?}",
        e.molecule.atoms.iter().map(|a| &a.element).collect::<Vec<_>>(),
    );
    assert!(e.label_edit.is_none(), "Enter must close the editor");

    // Typing replaces the pre-selected element rather than appending to it — otherwise every
    // label would come out as "CP".
    assert!(
        !e.molecule.atoms.iter().any(|a| a.element.len() > 2),
        "the pre-filled element must be selected, so typing overwrites it",
    );

    // The hotspot survives the round trip, so a structure can keep growing afterwards. Without
    // this, a label edit would be a one-way door for a keyboard user.
    let grown = type_keys("c 1 ` text:P Enter 1");
    assert_eq!(grown.molecule.atoms.len(), 3, "building must continue after a label edit");
    assert!(grown.molecule.atoms.iter().any(|a| a.element == "P"), "and keep the new label");
}

/// A label the editor cannot resolve is still just text, so multi-character symbols work —
/// which is what `tms_ether` needs.
#[test]
fn label_editing_accepts_a_two_letter_element() {
    let e = type_keys("c 1 ` text:Si Enter");
    assert!(
        e.molecule.atoms.iter().any(|a| a.element == "Si"),
        "got {:?}",
        e.molecule.atoms.iter().map(|a| &a.element).collect::<Vec<_>>(),
    );
}

/// Digits typed into a label count what is before them, so they are subscripts, as in a
/// formula: `CH2OH` is kept as `CH_2OH`. Digits already in markup are left as typed.
#[test]
fn digits_typed_into_a_label_are_subscripts() {
    for (typed, kept) in [
        ("CH2OH", "CH_2OH"),
        ("C12H25", "C_{12}H_{25}"),
        ("SO_4^{2-}", "SO_4^{2-}"),
        ("NH4+", "NH_4^+"),
    ] {
        let e = type_keys(&format!("c 1 ` text:{typed} Enter"));
        assert!(
            e.molecule.atoms.iter().any(|a| a.element == kept),
            "{typed}: got {:?}",
            e.molecule.atoms.iter().map(|a| &a.element).collect::<Vec<_>>(),
        );
    }
}

/// A lone ion typed into a label is the element with that charge: `Fe2+` is iron(II), drawn
/// Fe²⁺, not a label Fe₂+ with a count.
#[test]
fn an_ion_typed_into_a_label_is_a_charged_element() {
    for (typed, element, charge) in [("Fe2+", "Fe", 2), ("Fe+3", "Fe", 3), ("Cl-", "Cl", -1)] {
        let e = type_keys(&format!("c 1 ` text:{typed} Enter"));
        assert!(
            e.molecule.atoms.iter().any(|a| a.element == element && a.charge == charge),
            "{typed}: got {:?}",
            e.molecule.atoms.iter().map(|a| (&a.element, a.charge)).collect::<Vec<_>>(),
        );
    }
}

/// Ctrl+1/2/3/4 switch tools; without this the keyboard cannot leave the Bond tool.
#[test]
fn tool_switching_is_reachable_by_keyboard() {
    use crate::Tool;
    assert_eq!(type_keys("").tool, Tool::Bond, "Bond is the default tool");
    assert_eq!(type_keys("Ctrl+1").tool, Tool::Select);
    assert_eq!(type_keys("Ctrl+3").tool, Tool::Eraser);
    assert_eq!(type_keys("Ctrl+4").tool, Tool::Rotate3D);
    assert_eq!(type_keys("Ctrl+1 Ctrl+2").tool, Tool::Bond);
}

/// `g` grows the selection from the hotspot, which is the only route to selection — and so
/// to move and rotate — without a pointer.
#[test]
fn selection_is_reachable_by_keyboard() {
    // Ctrl+1 switches to the Select tool, where `g` adds the hotspot to the selection.
    let editor = type_keys("c 1 Ctrl+1 g");
    assert!(
        !editor.selected_atoms.is_empty(),
        "`g` must add the hotspot atom to the selection with no pointer",
    );
}

// ═══════════════════════════════════════════════════════════════════════════════
// Hydrogens
// ═══════════════════════════════════════════════════════════════════════════════

/// Nothing the user cannot see may change what the user *can* see.
///
/// A folded hydrogen is drawn nowhere — no vertex, no bond line, no label — so it must
/// never be the reason its heavy neighbour wears the red over-valence ring. When it was,
/// the warning had no visible cause and no reachable fix: the offending atom could only be
/// found by lassoing empty space.
fn assert_no_invisible_atom_inflates_a_valence(mol: &Molecule, what: &str) {
    for a in &mol.atoms {
        if !draw::is_folded_h(mol, a.id) {
            continue;
        }
        for n in mol.neighbor_atom_ids(a.id) {
            assert!(
                !draw::is_valence_invalid(mol, n),
                "{what}: atom {n} is flagged over-valence by hydrogen {}, which is not drawn",
                a.id,
            );
        }
    }
}

/// A hydrogen the user asked for by name must appear on the canvas.
///
/// `h` retargets the hotspot atom to hydrogen. Folding *every* terminal hydrogen into its
/// neighbour's label made that atom vanish outright — the key looked like it did nothing at
/// all, leaving only the orange hotspot ring floating a bond length from the structure.
#[test]
fn a_hydrogen_placed_on_purpose_is_drawn() {
    let e = type_keys("c 1 h");
    let h = e.molecule.atoms.iter()
        .find(|a| a.element == "H")
        .expect("`h` should put a hydrogen on the canvas");
    assert!(
        !draw::is_folded_h(&e.molecule, h.id),
        "a hydrogen the user placed is an atom like any other and must be drawn",
    );
}

/// Nothing may be over-valence, and no atom may be sitting somewhere the user cannot see it.
///
/// Together with [`assert_no_invisible_atom_inflates_a_valence`] this is what "the structure
/// came out clean" means: no red ring anywhere, and every atom either drawn on the canvas or
/// legitimately folded into a neighbour's label.
fn assert_no_valence_warning(mol: &Molecule, what: &str) {
    for a in &mol.atoms {
        assert!(
            !draw::is_valence_invalid(mol, a.id),
            "{what}: atom {} ({}) wears the over-valence ring",
            a.id, a.element,
        );
    }
}

/// Azobenzene, Ph–N=N–Ph, drawn the way the `n` key invites: each nitrogen arrives as an
/// NH₂ group and then grows the bonds that leave its label no hydrogen to show.
///
/// A group's hydrogen stands in for spare valence (see [`crate::molecule::Atom::group_h`]),
/// so once the azo double bond and the second aryl bond have taken that valence there is
/// nothing left for it to stand in for, and it goes. Before that, this sequence produced two
/// pentavalent nitrogens: two red rings, and two hydrogens that appeared nowhere on the
/// canvas — the structure from the bug report. What has to come out is plain azobenzene:
/// twelve carbons, two nitrogens, no hydrogen atoms at all and no warning.
#[test]
fn azobenzene_from_the_n_key_needs_no_hand_cleanup() {
    let e = type_keys(
        "c a ArrowLeft 1 n ArrowDown 1 n ArrowRight Shift+ArrowRight 2 ArrowRight ArrowDown 1 a",
    );

    // The skeleton really is Ph–N=N–Ph: two nitrogens, joined to each other by a double bond.
    let ns: Vec<u32> = e.molecule.atoms.iter()
        .filter(|a| a.element == "N")
        .map(|a| a.id)
        .collect();
    assert_eq!(ns.len(), 2, "azobenzene has two nitrogens");
    assert_eq!(
        e.molecule.bond_between(ns[0], ns[1]).map(|b| b.order.clone()),
        Some(BondOrder::Double),
        "the two nitrogens should be joined by the azo double bond",
    );

    assert_eq!(
        elements(&e.molecule),
        std::collections::BTreeMap::from([("C", 12), ("N", 2)]),
        "azobenzene is C12H10N2 — every hydrogen here is implicit, so none is an atom",
    );
    assert_eq!(e.molecule.bonds.len(), 15, "two rings (12) plus C–N, N=N, N–C");
    assert_no_valence_warning(&e.molecule, "azobenzene built with `n`");
    assert_no_invisible_atom_inflates_a_valence(&e.molecule, "azobenzene built with `n`");
}

/// The same rule reached through a fragment rather than a bond key: growing a ring off an
/// `n`-inserted nitrogen is pyridine.
///
/// The benzene fragment gives the nitrogen two ring bonds (one of them the Kekulé double), so
/// with the group hydrogen still attached it would stand at 1 + 1 + 2 = 4 — a pentavalent N
/// wearing a warning ring, over a hydrogen that had already stopped being drawn.
#[test]
fn a_ring_grown_on_a_group_nitrogen_is_pyridine() {
    let e = type_keys("c n ArrowLeft a");
    assert_eq!(
        elements(&e.molecule),
        std::collections::BTreeMap::from([("C", 5), ("N", 1)]),
        "the NH₂ hydrogen has no room in a pyridine ring and must be gone",
    );
    assert!(is_isomorphic(&e.molecule, &load_fixture("pyridine")), "`c n ArrowLeft a` is pyridine");
    assert_no_valence_warning(&e.molecule, "pyridine grown on an NH2 nitrogen");
}

/// Inserting a group is not itself a reason to lose a hydrogen: nothing is consumed until a
/// bond actually arrives.
///
/// This is the other half of the rule, and the half a too-eager version breaks — an `s` that
/// dropped its hydrogen on sight would make S–H unreachable, and with it every thiol.
///
/// `S` (SiH₃) used to be listed here with two hydrogens rather than three. That was never this
/// rule's doing, nor the fragment's: see
/// [`a_fragment_never_lands_an_atom_on_an_existing_one`].
#[test]
fn an_untouched_group_keeps_every_hydrogen_it_brought() {
    for (key, heavy, hydrogens) in
        [("n", "N", 1), ("o", "O", 1), ("s", "S", 1), ("p", "P", 2), ("S", "Si", 3)]
    {
        let e = type_keys(&format!("c 1 {key}"));
        let got = elements(&e.molecule);
        assert_eq!(
            got.get("H"), Some(&hydrogens),
            "`c 1 {key}` should keep all {hydrogens} of its hydrogens, got {got:?}",
        );
        assert_eq!(got.get(heavy), Some(&1), "`c 1 {key}` should place one {heavy}, got {got:?}");
        for h in e.molecule.atoms.iter().filter(|a| a.element == "H") {
            assert!(
                draw::is_folded_h(&e.molecule, h.id),
                "`c 1 {key}`: hydrogen {} belongs inside the label, not on the canvas", h.id,
            );
        }
        assert_no_valence_warning(&e.molecule, &format!("`c 1 {key}`"));
    }
}

/// A fragment must not drop one of its own atoms on top of an atom that is already there.
///
/// `best_new_bond_angle` puts a new bond 120° away from the one the atom already carries, and a
/// three-fold group (SiH₃, CF₃, TMS, TBS) branches ±120° off its own axis — so one branch points
/// straight back down the existing bond and lands *exactly* on the neighbour, one bond-length
/// out. `insert_fragment`'s snap then merges the two and the group silently arrives an atom
/// short: `c 1 S` drew SiH₂, with the missing hydrogen sitting 0.0001 from the carbon.
///
/// Note what this is *not*. The geometry only became coincident when the JSON fragments moved
/// to the editor's 1.5 bond length: at the old 1.0 spacing the stray branch landed 0.5 from the
/// neighbour, outside `SNAP_RADIUS` (0.4), and nothing merged. Widening the fragment is what
/// exposed the placement bug, so "the fragment is drawn too small" is exactly backwards.
///
/// Checked over every built-in fragment rather than just the four that trip it, because the
/// rule is about placement and not about any one group's shape.
///
/// A chain end is the case to check because it is the one with nothing to fuse to. Landing a
/// *ring* vertex on an existing atom is a wanted move elsewhere — it is how `5` on a benzene
/// carbon draws an indole — so the editor allows it; here there is no second ring in sight and
/// every fragment must arrive whole.
#[test]
fn a_fragment_never_lands_an_atom_on_an_existing_one() {
    let config = crate::Config::embedded();
    let mut failures = Vec::new();

    for def in &config.fragments {
        let frag = def.to_fragment();
        if frag.atoms.len() < 2 {
            continue; // single-atom fragments relabel the atom; there is nothing to place
        }
        // A chain end: one existing neighbour, which is the case that goes wrong.
        let mut e = type_keys("c 1");
        let hot = e.hotspot_atom.expect("`c 1` leaves the hotspot on the new atom");
        let before = e.molecule.atoms.len();

        let (angle, flip) = e.best_fragment_placement(hot, &frag);
        let new_ids = e.molecule.insert_fragment(&frag, hot, angle, flip);

        let want = frag.atoms.len() - 1; // every atom but the root, which fuses onto `hot`
        if new_ids.len() != want || e.molecule.atoms.len() != before + want {
            failures.push(format!(
                "  {:<8} placed {} of {want} atoms ({} → {} in the molecule)",
                def.name,
                new_ids.len(),
                before,
                e.molecule.atoms.len(),
            ));
        }
    }

    assert!(
        failures.is_empty(),
        "fragments lost atoms to the insertion snap:\n{}",
        failures.join("\n"),
    );
}

/// The same rule seen from the keyboard, on the group that actually shipped broken.
#[test]
fn sih3_arrives_with_three_hydrogens() {
    let e = type_keys("c 1 S");
    assert_eq!(
        elements(&e.molecule),
        std::collections::BTreeMap::from([("C", 1), ("Si", 1), ("H", 3)]),
        "`c 1 S` is CH₃–SiH₃; the group brings three hydrogens and keeps all three",
    );

    // And they are three *distinct* places, not three ids sharing a coordinate.
    let snap = crate::molecule::Molecule::SNAP_RADIUS;
    for (i, a) in e.molecule.atoms.iter().enumerate() {
        for b in e.molecule.atoms.iter().skip(i + 1) {
            let d = (a.pos[0] - b.pos[0]).hypot(a.pos[1] - b.pos[1]);
            assert!(
                d >= snap,
                "atoms {} ({}) and {} ({}) are {d:.4} apart — closer than the snap radius {snap}",
                a.id, a.element, b.id, b.element,
            );
        }
    }
}

/// A hydrogen the user placed by hand is an ordinary atom, and no amount of bonding removes it.
///
/// `c 1 h ArrowLeft N a` puts an H on an atom, turns that atom into a nitrogen and then grows
/// a benzene from it — the exact shape of the pyridine case above, except that the hydrogen
/// was typed rather than delivered by a group. The nitrogen therefore really is over-valence,
/// and that is the correct outcome: the warning is about an atom the user can see and delete.
#[test]
fn a_hydrogen_placed_on_purpose_survives_any_amount_of_bonding() {
    let e = type_keys("c 1 h ArrowLeft N a");
    let h = e.molecule.atoms.iter()
        .find(|a| a.element == "H")
        .expect("a hand-placed hydrogen is never consumed");
    assert!(!h.group_h, "`h` places an ordinary atom, not a group's decoration");
    assert!(!draw::is_folded_h(&e.molecule, h.id), "and it is drawn on the canvas");

    let n = e.molecule.atoms.iter().find(|a| a.element == "N").expect("the N survives the ring");
    assert_eq!(
        e.molecule.bond_order_sum(n.id), 4,
        "N–H plus the ring's single and double bond is four bond-orders",
    );
    assert!(
        draw::is_valence_invalid(&e.molecule, n.id),
        "an explicit hydrogen that over-bonds its neighbour must still say so",
    );
    assert_no_invisible_atom_inflates_a_valence(&e.molecule, "a hand-placed hydrogen on a ring N");
}

// ═══════════════════════════════════════════════════════════════════════════════
// Golden key sequences
// ═══════════════════════════════════════════════════════════════════════════════

/// A structure from the goal set, and a key sequence that builds it.
struct Golden {
    fixture: &'static str,
    keys: &'static str,
}

/// Executable witnesses that a structure really is keyboard-reachable.
///
/// Each entry is a genuine proof for one structure, and together they document the keyboard
/// language. **All 123 of the goal set are covered** — that is the objective, met.
///
/// Note the case distinction on heteroatom keys: lowercase `o`/`n` insert the *group* (OH,
/// NH2, with explicit hydrogens) while uppercase `O`/`N` place the bare atom. The fixtures
/// carry no explicit hydrogens, so goldens use the uppercase forms.
///
/// Three idioms are worth recognising when reading these:
///
/// - `s Delete` is how a sulfur is placed. There is no bare-S key, so `s` inserts S–H and
///   `Delete` strips the hydrogen; the hotspot lands back on the sulfur, so building continues
///   normally (see `dimethyl_disulfide`, which does it twice). On a centre that is *already*
///   full — the S(VI) of a sulfone, sulfonamide or sulfate — plain `s` is enough and the
///   `Delete` must be left off: the group hydrogen has nowhere to sit, so it is consumed the
///   moment it arrives and the `Delete` would fall through onto the sulfur itself.
/// - `` ` text:P Enter `` sets an element through the label editor. P and Si have no binding at
///   all, and this is the app's general escape hatch for exactly that.
/// - **A heteroatom seed survives the ring grown from it**, so a heterocycle is seeded rather
///   than retrofitted: `N a` is pyridine, `N 6` piperidine, `O 5` tetrahydrofuran. Every one of
///   these used to lay down an all-carbon ring and walk back to retarget an atom, which is why
///   so many of these sequences are shorter than they once were.
///
/// The first five are hand-authored. The rest were found by
/// [`keyboard_solver`](super::keyboard_solver), which searches key sequences against the real
/// widget; they are kept verbatim rather than tidied, because their value is as a regression
/// record of what the editor accepted, not as pretty prose. Regenerate with
/// `cargo test --lib solve_all_fixtures -- --ignored --nocapture`.
const GOLDENS: &[Golden] = &[
    Golden { fixture: "benzene",      keys: "c a" },
    Golden { fixture: "cyclohexane",  keys: "c 6" },
    Golden { fixture: "cyclopropane", keys: "c v" },
    Golden { fixture: "naphthalene",  keys: "c a Shift+ArrowRight a" },
    Golden { fixture: "ethanol",      keys: "c 1 1 O" },

    Golden { fixture: "acetaldehyde",         keys: "c 1 2" },
    Golden { fixture: "acetamide",            keys: "N 1 1 ArrowLeft 2" },
    Golden { fixture: "acetanilide",          keys: "N 1 a ArrowRight ArrowUp 1 1 ArrowRight 2" },
    Golden { fixture: "acetate",              keys: "O 1 1 ArrowLeft 2 ArrowRight ArrowUp -" },
    Golden { fixture: "acetic_acid",          keys: "O 1 1 ArrowLeft 2" },
    Golden { fixture: "acetone",              keys: "c 1 1 ArrowLeft 2" },
    Golden { fixture: "acetonitrile",         keys: "N 1 1 ArrowLeft ArrowLeft Shift+ArrowDown 3 ArrowDown" },
    Golden { fixture: "acetylene_diol",       keys: "O 1 1 1 O ArrowLeft ArrowLeft Shift+ArrowRight 3 ArrowRight" },
    Golden { fixture: "alanine",              keys: "N 1 1 ArrowLeft 1 1 O ArrowRight 2" },
    Golden { fixture: "ammonium_acetate",     keys: "N + Space ArrowRight ArrowRight ArrowRight O 1 1 ArrowLeft 2 ArrowRight ArrowUp -" },
    Golden { fixture: "aniline",              keys: "N 1 a" },
    Golden { fixture: "anisole",              keys: "O 1 ArrowLeft 1 a" },
    Golden { fixture: "anthracene",           keys: "c a ArrowRight ArrowRight ArrowDown Shift+ArrowRight a ArrowRight ArrowRight ArrowRight Shift+ArrowDown a ArrowDown" },
    Golden { fixture: "aspirin",              keys: "c a ArrowLeft 1 1 1 ArrowLeft 2 ArrowRight ArrowRight ArrowRight ArrowRight 1 1 O ArrowRight 2 ArrowLeft ArrowRight ArrowUp ArrowLeft O" },
    Golden { fixture: "benzaldehyde",         keys: "c a ArrowLeft 1 2" },
    Golden { fixture: "benzenesulfonamide",   keys: "N 1 1 a ArrowLeft ArrowLeft 2 ArrowRight 2 ArrowLeft s" },
    Golden { fixture: "benzimidazole",        keys: "N 5 ArrowLeft ArrowDown Shift+ArrowRight a ArrowRight ArrowUp N ArrowLeft Shift+ArrowRight 2 ArrowRight" },
    Golden { fixture: "benzofuran",           keys: "O 5 ArrowLeft ArrowDown Shift+ArrowRight a ArrowRight ArrowUp ArrowLeft Shift+ArrowRight 2 ArrowRight" },
    Golden { fixture: "benzoic_acid",         keys: "O 1 1 a ArrowLeft ArrowLeft 2" },
    Golden { fixture: "benzonitrile",         keys: "N 1 1 a ArrowLeft ArrowLeft ArrowLeft Shift+ArrowDown 3 ArrowDown" },
    Golden { fixture: "benzothiophene",       keys: "c a ArrowRight ArrowRight ArrowDown 5 ArrowRight s Delete ArrowDown ArrowLeft Shift+ArrowRight 2 ArrowRight" },
    Golden { fixture: "bicarbonate",          keys: "O 1 2 ArrowLeft 1 O -" },
    Golden { fixture: "biphenyl",             keys: "c a ArrowRight ArrowRight 1 a" },
    Golden { fixture: "caffeine",             keys: "N 6 5 ArrowUp 1 ArrowLeft N ArrowDown ArrowRight 2 ArrowLeft ArrowDown 1 ArrowLeft N ArrowLeft 2 ArrowRight ArrowUp 1 ArrowRight ArrowUp ArrowLeft N ArrowRight Shift+ArrowDown 2 ArrowDown ArrowDown ArrowRight Shift+ArrowLeft 2 ArrowLeft" },
    Golden { fixture: "carbamate",            keys: "N 1 1 1 ArrowLeft O ArrowLeft 2" },
    Golden { fixture: "carbazole",            keys: "N 5 ArrowLeft ArrowDown Shift+ArrowRight a ArrowRight ArrowUp ArrowLeft Shift+ArrowRight a ArrowRight" },
    Golden { fixture: "carbon_tetrachloride", keys: "l 1 1 l ArrowLeft 1 l ArrowRight 1 l" },
    Golden { fixture: "carbonate",            keys: "O 1 2 ArrowLeft 2 - ArrowRight ArrowUp - ArrowRight ArrowLeft Shift+ArrowRight 1 ArrowRight" },
    Golden { fixture: "catechol",             keys: "O 1 a ArrowRight ArrowRight 1 O" },
    Golden { fixture: "cf3_chlorobenzene",    keys: "f 1 1 a ArrowLeft ArrowLeft 1 f ArrowRight 1 f ArrowLeft ArrowRight ArrowRight ArrowRight ArrowRight 1 l" },
    Golden { fixture: "chloroform",           keys: "l 1 1 l ArrowLeft 1 l" },
    Golden { fixture: "citric_acid",          keys: "O 1 1 1 1 1 1 O ArrowRight ArrowDown ArrowRight 1 1 O ArrowLeft 2 ArrowLeft ArrowLeft 1 O ArrowLeft ArrowDown ArrowLeft 2 ArrowRight ArrowRight ArrowRight ArrowLeft ArrowUp 2" },
    Golden { fixture: "coumarin",             keys: "O 1 2 ArrowLeft ArrowLeft Shift+ArrowDown a ArrowDown ArrowLeft ArrowLeft ArrowLeft Shift+ArrowUp a ArrowUp" },
    Golden { fixture: "cyclohexene",          keys: "c 6 ArrowRight Shift+ArrowLeft 2 ArrowLeft" },
    Golden { fixture: "cyclopentanone",       keys: "c 5 ArrowLeft 2" },
    Golden { fixture: "cysteine",             keys: "N 1 1 1 s Delete ArrowLeft ArrowLeft 1 1 O ArrowRight 2" },
    Golden { fixture: "dibenzofuran",         keys: "O 5 ArrowLeft ArrowDown Shift+ArrowRight a ArrowRight ArrowUp ArrowLeft Shift+ArrowRight a ArrowRight" },
    Golden { fixture: "diethyl_ether",        keys: "O 1 1 ArrowLeft ArrowLeft 1 1" },
    Golden { fixture: "dimethyl_carbonate",   keys: "O 1 ArrowLeft 1 1 1 ArrowLeft O ArrowRight 2" },
    Golden { fixture: "dimethyl_disulfide",   keys: "c 1 1 1 ArrowLeft ArrowLeft s Delete ArrowRight s Delete" },
    Golden { fixture: "dimethyl_ether",       keys: "O 1 ArrowLeft 1" },
    Golden { fixture: "dimethyl_sulfone",     keys: "c 1 1 ArrowLeft 2 ArrowRight 2 ArrowLeft s" },
    Golden { fixture: "dimethyl_sulfoxide",   keys: "c 1 1 ArrowLeft 2 ArrowRight s Delete" },
    Golden { fixture: "dioxane",              keys: "O 6 ArrowRight ArrowRight O" },
    Golden { fixture: "diphenylacetylene",    keys: "c a ArrowRight ArrowRight 1 1 1 a ArrowRight ArrowRight ArrowDown Shift+ArrowRight 3 ArrowRight" },
    Golden { fixture: "dopamine",             keys: "N 1 1 1 a ArrowRight 1 O ArrowLeft ArrowLeft 1 O" },
    Golden { fixture: "epoxide",              keys: "O v" },
    Golden { fixture: "ethanethiol",          keys: "c 1 1 s Delete" },
    Golden { fixture: "ethyl_benzoate",       keys: "O 1 1 ArrowLeft ArrowLeft 1 1 a ArrowRight ArrowRight 2" },
    Golden { fixture: "ethylene_glycol",      keys: "O 1 1 1 O" },
    Golden { fixture: "formamide",            keys: "N 1 2" },
    Golden { fixture: "fructose",             keys: "O 1 1 1 1 1 1 1 O ArrowLeft ArrowRight 1 O ArrowLeft ArrowDown 1 O ArrowRight ArrowRight 1 O ArrowLeft ArrowDown 2" },
    Golden { fixture: "furan",                keys: "O 5 ArrowLeft ArrowDown Shift+ArrowRight 2 ArrowRight ArrowRight ArrowLeft Shift+ArrowRight 2 ArrowRight" },
    Golden { fixture: "gamma_butyrolactone",  keys: "O 5 ArrowLeft ArrowDown 2" },
    Golden { fixture: "glucose_open",         keys: "O 1 1 1 1 1 1 2 ArrowLeft ArrowRight 1 O ArrowLeft ArrowDown 1 O ArrowRight ArrowRight 1 O ArrowLeft ArrowDown 1 O" },
    Golden { fixture: "glucose_ring",         keys: "O 1 1 6 1 O ArrowRight ArrowRight 1 O ArrowLeft ArrowUp 1 O ArrowLeft ArrowLeft 1 O ArrowLeft ArrowLeft O" },
    Golden { fixture: "glycine",              keys: "N 1 1 1 O ArrowLeft 2" },
    Golden { fixture: "guanidine",            keys: "N 1 1 N ArrowLeft 1 N ArrowRight ArrowRight Shift+ArrowLeft 2 ArrowLeft" },
    Golden { fixture: "guanidinium",          keys: "N 1 1 N ArrowLeft 1 N ArrowRight ArrowRight + ArrowLeft Shift+ArrowRight 2 ArrowRight" },
    Golden { fixture: "histamine",            keys: "N 1 1 1 5 N ArrowRight ArrowLeft N ArrowLeft ArrowDown Shift+ArrowLeft 2 ArrowLeft ArrowDown ArrowRight Shift+ArrowRight 2 ArrowRight" },
    Golden { fixture: "ibuprofen",            keys: "O 1 1 1 a ArrowRight ArrowLeft 1 1 1 ArrowLeft 1 ArrowRight ArrowDown ArrowLeft ArrowLeft ArrowLeft ArrowRight ArrowDown 1 ArrowLeft ArrowLeft 2" },
    Golden { fixture: "imidazole",            keys: "N 5 ArrowRight N ArrowLeft Shift+ArrowRight 2 ArrowRight ArrowDown ArrowLeft Shift+ArrowRight 2 ArrowRight" },
    Golden { fixture: "indole",               keys: "N 5 ArrowLeft ArrowDown Shift+ArrowRight a ArrowRight ArrowUp ArrowLeft Shift+ArrowRight 2 ArrowRight" },
    Golden { fixture: "indomethacin_core",    keys: "l 1 a ArrowDown ArrowRight 1 1 5 ArrowLeft ArrowUp Shift+ArrowRight a ArrowRight ArrowDown 1 1 1 O ArrowLeft 2 ArrowLeft ArrowLeft ArrowLeft ArrowLeft 1 ArrowRight ArrowLeft N ArrowLeft 2 ArrowRight ArrowRight ArrowRight ArrowRight Shift+ArrowLeft 2 ArrowLeft" },
    Golden { fixture: "isoquinoline",         keys: "N a ArrowRight ArrowRight Shift+ArrowLeft a ArrowLeft" },
    Golden { fixture: "lactic_acid",          keys: "O 1 1 ArrowLeft 1 1 O ArrowRight 2" },
    Golden { fixture: "malonic_acid",         keys: "O 1 1 1 1 O ArrowRight 2 ArrowLeft ArrowDown ArrowLeft 2" },
    Golden { fixture: "mesitylene",           keys: "c a ArrowLeft 1 ArrowRight ArrowRight ArrowRight 1 ArrowLeft ArrowUp ArrowLeft 1" },
    Golden { fixture: "methionine",           keys: "O 1 1 1 ArrowLeft 1 N ArrowLeft ArrowUp 1 1 1 ArrowRight s Delete ArrowDown ArrowRight ArrowDown ArrowLeft 2" },
    Golden { fixture: "methoxide",            keys: "O - 1" },
    Golden { fixture: "methylamine",          keys: "N 1" },
    Golden { fixture: "morpholine",           keys: "N 6 ArrowRight ArrowRight O" },
    Golden { fixture: "nicotine",             keys: "N 5 1 a ArrowRight ArrowDown ArrowLeft 1 ArrowRight ArrowRight ArrowUp ArrowRight ArrowUp N" },
    Golden { fixture: "nitrate",              keys: "O 1 2 ArrowLeft 2 - ArrowRight N + ArrowUp - ArrowRight ArrowLeft Shift+ArrowRight 1 ArrowRight" },
    Golden { fixture: "nitrobenzene",         keys: "O 1 1 a ArrowLeft ArrowLeft 2 ArrowRight N + ArrowUp -" },
    Golden { fixture: "nitromethane",         keys: "O 1 2 ArrowLeft N + 1 ArrowRight ArrowUp -" },
    Golden { fixture: "oxalic_acid",          keys: "O 1 1 1 O ArrowLeft 2 ArrowLeft ArrowLeft 2" },
    Golden { fixture: "oxazole",              keys: "N 5 ArrowRight ArrowDown O ArrowLeft ArrowLeft Shift+ArrowDown 2 ArrowDown ArrowLeft ArrowRight Shift+ArrowRight 2 ArrowRight" },
    Golden { fixture: "paracetamol",          keys: "O 1 a ArrowDown ArrowRight 1 1 1 ArrowLeft 2 ArrowLeft ArrowLeft N" },
    Golden { fixture: "phenol",               keys: "O 1 a" },
    Golden { fixture: "phenylalanine",        keys: "N 1 1 1 a ArrowLeft ArrowDown ArrowLeft 1 1 O ArrowRight 2" },
    Golden { fixture: "phosphate",            keys: "O 1 2 ArrowLeft 1 O - ArrowRight 1 O - ArrowLeft ` text:P Enter" },
    Golden { fixture: "piperazine",           keys: "N 6 ArrowRight ArrowRight N" },
    Golden { fixture: "piperidine",           keys: "N 6" },
    Golden { fixture: "proline",              keys: "O 1 1 5 N ArrowLeft ArrowLeft 2" },
    Golden { fixture: "propargyl_alcohol",    keys: "O 1 1 1 ArrowLeft Shift+ArrowRight 3 ArrowRight" },
    Golden { fixture: "propyne",              keys: "c 1 1 ArrowLeft Shift+ArrowRight 3 ArrowRight" },
    Golden { fixture: "purine",               keys: "N a 5 ArrowUp N ArrowLeft ArrowLeft N ArrowDown ArrowRight ArrowRight ArrowDown N ArrowRight ArrowLeft ArrowUp ArrowLeft Shift+ArrowRight 2 ArrowRight" },
    Golden { fixture: "pyrazine",             keys: "N a ArrowRight ArrowRight N" },
    Golden { fixture: "pyrazole",             keys: "N 5 N ArrowRight Shift+ArrowLeft 2 ArrowLeft ArrowLeft ArrowDown Shift+ArrowRight 2 ArrowRight" },
    Golden { fixture: "pyridine",             keys: "N a" },
    Golden { fixture: "pyrimidine",           keys: "N a ArrowRight N" },
    Golden { fixture: "pyrrole",              keys: "N 5 ArrowLeft ArrowDown Shift+ArrowRight 2 ArrowRight ArrowRight ArrowLeft Shift+ArrowRight 2 ArrowRight" },
    Golden { fixture: "quinoline",            keys: "N a ArrowLeft ArrowRight Shift+ArrowDown a ArrowDown" },
    Golden { fixture: "resorcinol",           keys: "O 1 a ArrowDown 1 O" },
    Golden { fixture: "salicylic_acid",       keys: "O 1 1 a ArrowLeft ArrowRight 1 O ArrowRight ArrowDown ArrowLeft 2" },
    Golden { fixture: "serine",               keys: "N 1 1 1 O ArrowLeft ArrowLeft 1 1 O ArrowRight 2" },
    Golden { fixture: "serotonin",            keys: "O 1 a ArrowDown 5 ArrowLeft ArrowDown 1 1 1 N ArrowLeft ArrowRight ArrowRight ArrowRight ArrowRight N ArrowLeft ArrowLeft Shift+ArrowDown 2 ArrowDown" },
    Golden { fixture: "styrene",              keys: "c a ArrowLeft 1 1 ArrowRight Shift+ArrowLeft 2 ArrowLeft" },
    Golden { fixture: "succinic_acid",        keys: "O 1 1 1 1 1 O ArrowLeft 2 ArrowRight ArrowRight ArrowDown ArrowLeft 2" },
    Golden { fixture: "sulfanilamide",        keys: "N 1 a ArrowDown ArrowRight 1 2 ArrowLeft 2 ArrowRight 1 N ArrowLeft s" },
    Golden { fixture: "sulfate",              keys: "O 1 2 ArrowLeft 2 ArrowRight ArrowUp - ArrowRight 1 O - ArrowLeft s" },
    Golden { fixture: "tert_butanol",         keys: "O 1 1 ArrowLeft 1 ArrowRight 1" },
    Golden { fixture: "tetrahydrofuran",      keys: "O 5" },
    Golden { fixture: "tetramethylammonium",  keys: "N + 1 ArrowLeft 1 ArrowLeft 1 ArrowRight 1" },
    Golden { fixture: "tetrazole",            keys: "N 5 N ArrowRight N ArrowDown N ArrowLeft ArrowLeft Shift+ArrowDown 2 ArrowDown ArrowLeft ArrowRight Shift+ArrowRight 2 ArrowRight" },
    Golden { fixture: "tfa",                  keys: "O 1 1 1 f ArrowLeft 1 f ArrowLeft 1 f ArrowLeft ArrowLeft 2" },
    Golden { fixture: "thiazole",             keys: "N 5 ArrowRight s Delete ArrowDown ArrowLeft Shift+ArrowRight 2 ArrowRight ArrowLeft ArrowLeft Shift+ArrowRight 2 ArrowRight" },
    Golden { fixture: "thiophene",            keys: "c 5 ArrowRight s Delete ArrowDown ArrowLeft Shift+ArrowRight 2 ArrowRight ArrowLeft ArrowLeft Shift+ArrowRight 2 ArrowRight" },
    Golden { fixture: "tms_ether",            keys: "O 1 1 ArrowLeft ArrowLeft 1 1 ArrowRight ArrowDown ArrowDown 1 ArrowRight 1 ArrowLeft ` text:Si Enter" },
    Golden { fixture: "toluene",              keys: "c a ArrowLeft 1" },
    Golden { fixture: "triazole",             keys: "N 5 ArrowRight ArrowDown N ArrowRight N ArrowDown ArrowLeft Shift+ArrowRight 2 ArrowRight ArrowLeft ArrowLeft Shift+ArrowRight 2 ArrowRight" },
    Golden { fixture: "triethyl_phosphate",   keys: "O 1 1 ArrowLeft ArrowLeft 1 1 O ArrowRight 1 1 1 ArrowRight ArrowDown O ArrowLeft ArrowLeft 1 1 ArrowRight ArrowDown ArrowRight 2 ArrowLeft ` text:P Enter" },
    Golden { fixture: "trimethylamine",       keys: "N 1 ArrowLeft 1 ArrowLeft 1" },
    Golden { fixture: "triphenylphosphine",   keys: "c a ArrowRight ArrowRight 1 1 a ArrowLeft ArrowDown 1 a ArrowUp ArrowUp ` text:P Enter" },
    Golden { fixture: "tryptophan",           keys: "N 1 1 1 5 ArrowRight Shift+ArrowDown a ArrowDown ArrowLeft ArrowDown ArrowLeft 1 1 O ArrowRight 2 ArrowLeft ArrowRight ArrowRight ArrowRight ArrowLeft ArrowRight N ArrowLeft ArrowDown Shift+ArrowLeft 2 ArrowLeft" },
    Golden { fixture: "urea",                 keys: "N 1 1 N ArrowLeft 2" },
    Golden { fixture: "vanillin",             keys: "O 1 ArrowLeft 1 a 1 O ArrowLeft ArrowLeft ArrowLeft ArrowUp 1 2" },
];

/// The goal set must be *entirely* witnessed — that is the acceptance criterion, and a
/// structure that quietly went unexamined would look exactly like one that passed.
#[test]
fn every_goal_structure_has_a_golden() {
    use std::collections::HashSet;

    let covered: HashSet<&str> = GOLDENS.iter().map(|g| g.fixture).collect();
    let missing: Vec<String> = crate::testkit::script_fixtures()
        .into_iter()
        .map(|(name, _)| name)
        .filter(|name| !covered.contains(name.as_str()))
        .collect();

    assert!(missing.is_empty(), "goal structures with no golden: {missing:?}");
    assert_eq!(covered.len(), 123, "every structure the generator makes is keyboard-reachable");
}

#[test]
fn golden_key_sequences_build_their_structures() {
    let mut failures = Vec::new();
    for g in GOLDENS {
        let editor = type_keys(g.keys);
        let want = load_fixture(g.fixture);
        if !is_isomorphic(&editor.molecule, &want) {
            failures.push(format!(
                "  {:<14} keys {:<28} built {} atoms/{} bonds, want {} atoms/{} bonds",
                g.fixture, g.keys,
                editor.molecule.atoms.len(), editor.molecule.bonds.len(),
                want.atoms.len(), want.bonds.len(),
            ));
        }
    }
    assert!(failures.is_empty(), "golden sequences failed:\n{}", failures.join("\n"));
}

// ═══════════════════════════════════════════════════════════════════════════════
// Label expansion, including chained fragment names (`MeOPh` = Me–O–Ph)
// ═══════════════════════════════════════════════════════════════════════════════

/// Type `label` onto a fresh atom and press `x` to expand it.
///
/// `prefix` builds whatever the atom should already be attached to; `""` leaves it bare.
/// `` ` `` opens the label editor on the hotspot, Enter commits, `x` runs `expand_label`.
fn expand(prefix: &str, label: &str) -> Molecule {
    let seed = if prefix.is_empty() { "c".to_string() } else { format!("c {prefix}") };
    type_keys(&format!("{seed} ` text:{label} Enter x")).molecule
}

/// Heavy (non-hydrogen) neighbours of an atom.
fn heavy_degree(mol: &Molecule, id: u32) -> usize {
    mol.neighbor_atom_ids(id)
        .iter()
        .filter(|n| mol.atom_by_id(**n).is_some_and(|a| a.element != "H"))
        .count()
}

/// Each built-in alkyl fragment `CnH(2n+1)` expands to exactly n carbons: the labelled atom
/// itself becomes the chain's first carbon, as with `Me` and `Et`, so no extra carbon is added.
#[test]
fn alkyl_labels_expand_to_their_carbon_count() {
    let carbons = |label: &str| expand("", label).atoms.iter().filter(|a| a.element == "C").count();
    for n in 2..=12 {
        let label = format!("C{n}H{}", 2 * n + 1);
        assert_eq!(carbons(&label), n, "{label}");
    }
    assert_eq!(carbons("C2H5"), carbons("Et"), "C2H5 and Et are both ethyl");
}

/// The headline case: three fragment names run together expand to the three fragments bonded
/// in that order. On a bare atom `MeOPh` is exactly anisole, CH3–O–C6H5.
#[test]
fn a_chained_label_expands_into_a_chain() {
    let mol = expand("", "MeOPh");
    assert_eq!(mol.atoms.len(), 8, "CH3 + O + C6H5");
    assert_eq!(mol.bonds.len(), 8, "6 ring bonds + ring–O + O–CH3");
    assert!(
        is_isomorphic(&mol, &load_fixture("anisole")),
        "MeOPh should build anisole, got {} atoms / {} bonds",
        mol.atoms.len(),
        mol.bonds.len(),
    );
}

/// The same label on an atom that already has a bond gives the same chain with one more
/// neighbour on its leading carbon — `–CH2–O–Ph` rather than `CH3–O–Ph`.
///
/// Hydrogens are never stored (they are counted from valence when the label is drawn), so the
/// observable difference is exactly this: the leading carbon's heavy degree goes 1 → 2.
#[test]
fn a_chained_label_expands_the_same_way_on_a_bonded_atom() {
    let bare = expand("", "MeOPh");
    let bonded = expand("1", "MeOPh"); // `1` grows a one-carbon chain first

    assert_eq!(bonded.atoms.len(), bare.atoms.len() + 1, "one extra carbon from the prefix");
    assert_eq!(bonded.bonds.len(), bare.bonds.len() + 1, "and one extra bond");
    assert_eq!(bonded.atoms.len(), 9, "CH3CH2–O–C6H5");

    // The oxygen still bridges exactly two carbons in both cases.
    let o_degree = |m: &Molecule| {
        let o = m.atoms.iter().find(|a| a.element == "O").expect("the ether oxygen");
        heavy_degree(m, o.id)
    };
    assert_eq!(o_degree(&bare), 2);
    assert_eq!(o_degree(&bonded), 2);

    // The methyl carbon of the bare case has one heavy neighbour; with a prefix bond it has two.
    let leading = |m: &Molecule| {
        let o = m.atoms.iter().find(|a| a.element == "O").unwrap();
        m.neighbor_atom_ids(o.id)
            .into_iter()
            .map(|n| heavy_degree(m, n))
            .min()
            .unwrap()
    };
    assert_eq!(leading(&bare), 1, "CH3– has only the oxygen");
    assert_eq!(leading(&bonded), 2, "–CH2– has the oxygen and the prefix carbon");
}

/// Single fragment names must expand exactly as they always did — the chain reading is only
/// consulted for labels that are not names.
#[test]
fn a_single_fragment_label_still_expands_on_its_own() {
    for (label, atoms, bonds) in [
        ("OMe", 2, 1),
        ("NO2", 3, 2),
        ("CO2Me", 4, 3),
        ("TMS", 4, 3),
        ("Boc", 7, 6),
        ("benzene", 6, 6),
    ] {
        let mol = expand("", label);
        assert_eq!(mol.atoms.len(), atoms, "{label}: atom count");
        assert_eq!(mol.bonds.len(), bonds, "{label}: bond count");
    }
}

/// A label with no reading is left untouched — expansion never half-applies or invents atoms.
#[test]
fn an_unreadable_label_is_left_alone() {
    for label in ["Qq", "MeQq", "Si", "P", "BOC", "COC"] {
        let mol = expand("", label);
        assert_eq!(mol.atoms.len(), 1, "{label}: nothing should have been added");
        assert!(mol.bonds.is_empty(), "{label}: nothing should have been bonded");
        assert_eq!(
            mol.atoms[0].element, label,
            "{label}: the label text must survive verbatim",
        );
    }
}

/// Case is significant, and `Ph` (phenyl) versus `PH2` (phosphino) is where it bites.
#[test]
fn chained_labels_are_case_sensitive() {
    let phenyl = expand("", "MeOPh");
    let phosphino = expand("", "MeOPH2");
    assert_eq!(phenyl.atoms.len(), 8, "Me–O–C6H5");
    assert_eq!(phosphino.atoms.len(), 3, "Me–O–PH2 (the hydrogens are the label's, not atoms)");
    assert!(phosphino.atoms.iter().any(|a| a.element == "P"));
    assert!(!phenyl.atoms.iter().any(|a| a.element == "P"));
}

/// Write `label` on the middle atom of C–label–C, then press `x` with that atom as the hotspot.
fn expand_between_two_carbons(label: &str) -> (Molecule, u32) {
    let mut editor = crate::ChemStructEditor::default();
    let mol = &mut editor.molecule;
    let a = mol.add_atom("C".into(), [0.0, 0.0], 0);
    let x = mol.add_atom(label.into(), [1.3, -0.75], 0);
    let b = mol.add_atom("C".into(), [2.6, 0.0], 0);
    mol.add_bond(a, x, BondOrder::Single);
    mol.add_bond(x, b, BondOrder::Single);
    editor.hotspot_atom = Some(x);
    crate::testkit::type_keys_into(&mut editor, "x");
    (editor.molecule, x)
}

/// A fragment whose attach atom has no room for the label atom's bonds is not expanded.
///
/// `Ph` is a monovalent group: its ipso carbon already has three bond orders inside the ring,
/// so a `Ph` written between two carbons used to become a pentavalent ipso carbon (or, with
/// the ring snapped onto the second neighbour, a broken ring). Like a label with no reading,
/// it is now left as it is.
#[test]
fn a_label_with_more_bonds_than_its_fragment_takes_is_left_alone() {
    for label in ["Ph", "OMe", "CO2Me"] {
        let (mol, x) = expand_between_two_carbons(label);
        let element = &mol.atom_by_id(x).unwrap().element;
        assert_eq!((mol.atoms.len(), mol.bonds.len()), (3, 2), "{label}");
        assert_eq!(element, label, "{label}: the label survives");
    }
    // Room for both bonds: still expanded as before.
    for (label, atoms) in [("Me", 3), ("NH", 3), ("Et", 4)] {
        let (mol, x) = expand_between_two_carbons(label);
        let heavy = mol.atoms.iter().filter(|a| a.element != "H").count();
        assert_ne!(mol.atom_by_id(x).unwrap().element, label, "{label} expands");
        assert!(heavy >= atoms, "{label}");
        for a in &mol.atoms {
            let limit = crate::molecule::charged_max_valence(&a.element, a.charge);
            let over = limit.is_some_and(|l| mol.bond_order_sum(a.id) > l);
            assert!(!over, "{label}: {} over-valent", a.element);
        }
    }
}

/// `DDP` has no chain reading: D–D–P would put the middle deuterium on two bonds.
#[test]
fn a_hydrogen_isotope_is_not_read_inside_a_chained_label() {
    let mol = expand("1", "DDP");
    assert!(mol.atoms.iter().any(|a| a.element == "DDP"));
    assert!(!mol.atoms.iter().any(|a| a.element == "D"));
}

/// A name that only *looks* splittable must not be nibbled apart: `NO2` is the nitro group,
/// `CO2Me` the methyl ester, and neither may be read as a chain starting with `N` or `C`.
#[test]
fn multi_character_fragment_names_are_not_split() {
    for (label, want_elements) in [
        ("NO2", vec!["N", "O", "O"]),
        ("CO2Me", vec!["C", "C", "O", "O"]),
        ("SiH3", vec!["H", "H", "H", "Si"]),
        ("CF3", vec!["C", "F", "F", "F"]),
    ] {
        let mol = expand("", label);
        let mut got: Vec<&str> = mol.atoms.iter().map(|a| a.element.as_str()).collect();
        got.sort_unstable();
        assert_eq!(got, want_elements, "{label}");
    }
}

// ═══════════════════════════════════════════════════════════════════════════════
// Condensed formulas and abbreviations as labels
// ═══════════════════════════════════════════════════════════════════════════════

/// The orders of the bonds between two elements, sorted.
fn orders_between(mol: &Molecule, a: &str, b: &str) -> Vec<i16> {
    let element = |id: u32| mol.atom_by_id(id).map(|atom| atom.element.as_str());
    let mut orders: Vec<i16> = mol
        .bonds
        .iter()
        .filter(|bond| {
            let ends = (element(bond.begin), element(bond.end));
            ends == (Some(a), Some(b)) || ends == (Some(b), Some(a))
        })
        .map(|bond| bond.order.valence())
        .collect();
    orders.sort_unstable();
    orders
}

fn over_bonded(mol: &Molecule) -> Vec<String> {
    mol.atoms
        .iter()
        .filter(|a| crate::molecule::depict::is_valence_invalid(mol, a.id))
        .map(|a| a.element.clone())
        .collect()
}

/// `CN`, `CHO` and `COOH` on the end of a chain are a nitrile, an aldehyde and a carboxylic
/// acid — not the single-bonded chains C–N, C–H–O and C–O–O–H they used to expand into.
#[test]
fn cn_cho_and_cooh_expand_with_their_multiple_bonds() {
    let nitrile = expand("1", "CN");
    assert_eq!(nitrile.atoms.len(), 3, "C–C≡N");
    assert_eq!(orders_between(&nitrile, "C", "N"), [3]);

    let aldehyde = expand("1", "CHO");
    assert_eq!(aldehyde.atoms.len(), 3, "C–C(=O)H, the hydrogen implicit");
    assert_eq!(orders_between(&aldehyde, "C", "O"), [2]);
    assert!(aldehyde.atoms.iter().all(|a| a.element != "H"));

    for label in ["COOH", "CO2H"] {
        let acid = expand("1", label);
        assert_eq!(orders_between(&acid, "C", "O"), [1, 2], "{label}: C(=O)–OH");
        assert!(orders_between(&acid, "O", "O").is_empty(), "{label}: no peroxide");
        assert_eq!(acid.atoms.iter().filter(|a| a.element == "C").count(), 2, "{label}");
        assert_eq!(over_bonded(&acid), Vec::<String>::new(), "{label}");
    }
}

/// Every atom of an expanded group arrives, on a chain end and on a ring, and none of them is
/// over-bonded: nothing is lost to the insertion snap and the bond orders fit the valences.
#[test]
fn expanded_groups_arrive_whole_and_within_valence() {
    let config = crate::Config::embedded();
    for prefix in ["1", "a 1"] {
        for label in [
            "CN", "CHO", "COOH", "CO2Et", "COMe", "CONMe2", "CCl3", "NMe2", "NHBoc", "NHAc", "OAc",
            "OTf", "OMs", "OTs", "OBn", "OtBu", "SO2Me", "SO3H", "SiMe3", "OSiMe3", "CH2Ph",
            "Bn", "Bz", "tBu", "iPr", "Pr", "Bu", "Tf", "Ms", "Ts", "Fmoc", "TIPS", "TBDPS", "Piv",
            "BPin", "Tr", "PMB", "Cy", "TES", "iBu", "sBu", "Si(iPr)3", "CPh3", "NBn2", "OTBDPS", "OTIPS",
        ] {
            let before = type_keys(&format!("c {prefix}")).molecule;
            let frag = crate::label_chain::resolve_label_on(&config, label, Some(1))
                .unwrap_or_else(|| panic!("{label} has a reading"));
            let mol = expand(prefix, label);
            // The labelled atom is the fragment's attachment atom, so that one is not new.
            assert_eq!(mol.atoms.len(), before.atoms.len() + frag.atoms.len() - 1, "{label} after {prefix:?}: atoms");
            assert_eq!(mol.bonds.len(), before.bonds.len() + frag.bonds.len(), "{label} after {prefix:?}: bonds");
            assert_eq!(over_bonded(&mol), Vec::<String>::new(), "{label} after {prefix:?}");
        }
    }
}

/// An abbreviation joins the structure through the atom its name implies: the sulfur of `Ts`,
/// the boron of `BPin`, the CH2 of `Bn` — the labelled atom becomes that atom, and no carbon
/// is put in between.
#[test]
fn abbreviations_attach_through_their_own_atom() {
    for (label, element, atoms) in [("Ts", "S", 10), ("Ms", "S", 4), ("BPin", "B", 9), ("Bn", "C", 7), ("TIPS", "Si", 10)] {
        let editor = type_keys(&format!("c 1 ` text:{label} Enter x"));
        let mol = &editor.molecule;
        assert_eq!(mol.atoms.len(), 1 + atoms, "{label}");
        let first = mol.atoms[0].id;
        let attached: Vec<&str> = mol
            .neighbor_atom_ids(first)
            .into_iter()
            .filter_map(|id| mol.atom_by_id(id).map(|a| a.element.as_str()))
            .collect();
        assert_eq!(attached, [element], "{label}: what the chain carbon is bonded to");
    }
}

/// A formula is held to the bonds its atom has: `CO` on a chain end — where it would turn into
/// an aldehyde — is left as the label it is, and reported.
#[test]
fn a_formula_that_does_not_fit_its_atom_is_left_alone() {
    let end = type_keys("c 1 ` text:CO Enter x");
    assert_eq!(end.molecule.atoms.len(), 2);
    assert!(end.molecule.atoms.iter().any(|a| a.element == "CO"), "the label stays");
    assert_eq!(end.unexpanded_label.as_deref(), Some("CO"));

    // The same label on an atom between two others is a ketone carbon.
    let mut inside = type_keys("c 1 1");
    let middle = inside
        .molecule
        .atoms
        .iter()
        .map(|a| a.id)
        .find(|&id| inside.molecule.neighbor_atom_ids(id).len() == 2)
        .expect("a chain of three has a middle atom");
    inside.molecule.atom_by_id_mut(middle).unwrap().element = "CO".to_string();
    inside.hotspot_atom = Some(middle);
    crate::testkit::type_keys_into(&mut inside, "x");
    assert_eq!(inside.molecule.atoms.len(), 4, "C–C(=O)–C");
    assert_eq!(orders_between(&inside.molecule, "C", "O"), [2]);
    assert_eq!(over_bonded(&inside.molecule), Vec::<String>::new());
}

/// `x` on a label with no reading changes nothing, leaves no undo step, and says which label
/// it was; on a plain element there is nothing to say.
#[test]
fn x_on_an_unreadable_label_reports_it_and_leaves_no_undo_step() {
    let labelled = type_keys("c 1 ` text:Qq Enter");
    let mut editor = type_keys("c 1 ` text:Qq Enter x");
    assert_eq!(editor.molecule, labelled.molecule);
    assert_eq!(editor.undo_stack.len(), labelled.undo_stack.len(), "no undo step for nothing");
    assert_eq!(editor.unexpanded_label.take().as_deref(), Some("Qq"));

    let plain = type_keys("c 1 x");
    assert_eq!(plain.unexpanded_label, None, "a carbon has nothing to expand");
    let expanded = type_keys("c 1 ` text:CN Enter x");
    assert_eq!(expanded.unexpanded_label, None);
}

/// One undo takes an expansion back to the label it came from, and redo expands it again.
#[test]
fn undo_takes_an_expansion_back_to_its_label() {
    let labelled = type_keys("c 1 ` text:CO2Et Enter");
    let mut editor = type_keys("c 1 ` text:CO2Et Enter x");
    let expanded = editor.molecule.clone();
    assert_eq!(expanded.atoms.len(), 6, "C–C(=O)–O–C–C");
    assert!(editor.undo());
    assert_eq!(editor.molecule, labelled.molecule, "the label is back");
    assert!(editor.redo());
    assert_eq!(editor.molecule, expanded);
}

// ═══════════════════════════════════════════════════════════════════════════════
// `3` on an atom is `a`
// ═══════════════════════════════════════════════════════════════════════════════

/// Everything a press leaves behind that the next press, or undo, reads.
fn after(seq: &str) -> (Molecule, Option<u32>, Option<u32>, usize, Option<u32>) {
    let e = type_keys(seq);
    let repeat = e.ring_repeat.as_ref().map(|r| r.atom);
    (e.molecule, e.hotspot_atom, e.hotspot_bond, e.undo_stack.len(), repeat)
}

/// `3` on an atom draws the benzene `a` draws, in the same place and as one undo step, and
/// pressed again goes on from the same atom as `a` does.
#[test]
fn three_on_an_atom_draws_what_a_draws() {
    for (with_a, with_3) in [
        ("c a", "c 3"),
        ("c a a", "c 3 3"),
        ("c a a a a", "c 3 3 3 3"),
        ("c 1 a", "c 1 3"),
        ("c a ArrowLeft a", "c a ArrowLeft 3"),
        ("N a", "N 3"),
        ("N + a", "N + 3"),
    ] {
        assert_eq!(after(with_3), after(with_a), "`{with_3}` should be `{with_a}`");
    }
    assert_eq!(type_keys("c 3").molecule.atoms.len(), 6, "a benzene, not a chain");
    assert_eq!(count_order(&type_keys("c 3").molecule, BondOrder::Double), 3);
    assert!(
        is_isomorphic(&type_keys("N 3").molecule, &load_fixture("pyridine")),
        "`N 3` should be pyridine",
    );

    // One press, one undo step: undo takes it back to the seed carbon.
    let mut e = type_keys("c 3");
    assert!(e.undo());
    assert_eq!(e.molecule, type_keys("c").molecule);

    // Pressed again it is the ring repeat, going on from the same atom as `a`.
    let e = type_keys("c 3");
    let repeat = e.ring_repeat.as_ref().expect("a ring from an atom sets up the repeat");
    assert_eq!(repeat.key, "3");
    assert_eq!(type_keys("c 3 3").molecule.atoms.len(), 10, "a second ring, fused on");
}

/// Off an atom nothing changed: `3` on empty canvas does nothing (as `a` does), and on a bond
/// it still makes a triple bond where `a` fuses a benzene.
#[test]
fn three_off_an_atom_is_as_it_was() {
    assert!(type_keys("3").molecule.atoms.is_empty(), "nothing to act on");

    let triple = type_keys("c 1 Shift+ArrowLeft 3");
    assert_eq!(triple.molecule.atoms.len(), 2);
    assert_eq!(count_order(&triple.molecule, BondOrder::Triple), 1, "`3` on a bond is triple");

    let ring = type_keys("c a Shift+ArrowRight 3");
    assert_eq!(ring.molecule.atoms.len(), 6, "no ring fused on");
    assert_eq!(count_order(&ring.molecule, BondOrder::Triple), 1);
    assert_eq!(type_keys("c a Shift+ArrowRight a").molecule.atoms.len(), 10, "`a` there fuses");

    // The keys round it are unchanged: `1` adds one carbon, `2` an oxo, `z` a zigzag.
    assert_eq!(type_keys("c 1").molecule.atoms.len(), 2);
    assert_eq!(count_order(&type_keys("c 1 2").molecule, BondOrder::Double), 1);
    assert_eq!(type_keys("c z").molecule.atoms.len(), 3);
}

/// A `chembuilder_config.json` saved while `3` on an atom added three carbons replaces the
/// defaults whole; read in, its `3` draws the benzene too.
#[test]
fn a_saved_config_with_the_old_3_draws_benzene() {
    let mut old = serde_json::to_value(crate::Config::embedded()).unwrap();
    for s in old["atom_shortcuts"].as_array_mut().unwrap() {
        if s["key"] == "3" {
            *s = serde_json::json!({ "key": "3", "chain": 3 });
        }
    }

    // As it was saved, `3` is the old chain of three.
    let mut unread = crate::widget::ChemStructEditor::default();
    unread.config = serde_json::from_value(old.clone()).unwrap();
    crate::testkit::type_keys_into(&mut unread, "c 3");
    assert_eq!(unread.molecule.atoms.len(), 4, "the old binding was a chain of three");

    let mut read = crate::widget::ChemStructEditor::default();
    read.config = crate::Config::from_saved(&old.to_string()).unwrap();
    crate::testkit::type_keys_into(&mut read, "c 3");
    assert_eq!(read.molecule, type_keys("c a").molecule, "read in, `3` is `a`");
    crate::testkit::type_keys_into(&mut read, "Shift+ArrowRight 3");
    assert_eq!(count_order(&read.molecule, BondOrder::Triple), 1, "and on a bond still triple");

    // A `3` of the user's own stays theirs.
    for s in old["atom_shortcuts"].as_array_mut().unwrap() {
        if s["key"] == "3" {
            *s = serde_json::json!({ "key": "3", "ring": 5 });
        }
    }
    let mut custom = crate::widget::ChemStructEditor::default();
    custom.config = crate::Config::from_saved(&old.to_string()).unwrap();
    crate::testkit::type_keys_into(&mut custom, "c 3");
    assert_eq!(custom.molecule.atoms.len(), 5, "a five-ring, as the user bound it");
}
