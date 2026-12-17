//! What a ChemDraw document says of its atoms and bonds that the editor does not model
//! ([`cdx_kept`]): kept through reading and saving, and dropped by the edits that make it
//! untrue.

use super::*;

const ISOTOPE: u16 = 0x0420;
const RADICAL: u16 = 0x0422;
const ENHANCED_STEREO_TYPE: u16 = 0x0446;
const ENHANCED_STEREO_GROUP: u16 = 0x0447;
const GENERIC_NICKNAME: u16 = 0x0433;
const RESTRICT_TOPOLOGY: u16 = 0x0606;
const OBJECT_TAG: u16 = 0x8011;
/// kCDXNodeType_GenericNickname.
const NODE_GENERIC_NICKNAME: i16 = 7;
/// kCDXBondOrder Single | Double: a query bond, "single or double".
const ORDER_SINGLE_OR_DOUBLE: i16 = 3;

/// Where the atoms of [`original`] are: far enough from the page's edge that nothing is moved
/// onto it, so a node's position is its atom's times [`SCALE`].
const ISOTOPE_AT: [f32; 2] = [10.0, 10.0];
const CENTRE_AT: [f32; 2] = [11.3, 10.75];
const RADICAL_AT: [f32; 2] = [12.6, 10.0];
const QUERY_AT: [f32; 2] = [11.3, 12.25];
const R_AT: [f32; 2] = [15.0, 12.0];
const FAR_AT: [f32; 2] = [18.0, 10.0];
const FAR_END_AT: [f32; 2] = [19.3, 10.75];

/// The object tag another program put on the isotope's node: shown 10 pt right of it.
fn vendor_tag(id: u32, at: (f64, f64)) -> CdxObject {
    let mut tag = cdx_appearance::object_tag(id, "Vendor/Note", Some("checked"));
    tag.set(PROP_2D_POSITION, point(at.0 + 10.0 * PT, at.1));
    tag
}

/// A ChemDraw document with what the editor does not model on its nodes and bonds: a ¹³C with
/// another program's object tag, a stereocentre in an "or" enhanced stereo group (its wedge to
/// an oxygen radical), a query bond ("single or double", ring topology) to a nitrogen, a
/// generic nickname `R`, and an ethane far from the rest.
fn original() -> Vec<u8> {
    let mut m = Molecule::default();
    let c13 = m.add_atom("C".into(), ISOTOPE_AT, 0);
    let centre = m.add_atom("C".into(), CENTRE_AT, 0);
    let o = m.add_atom("O".into(), RADICAL_AT, 0);
    let n = m.add_atom("N".into(), QUERY_AT, 0);
    m.add_atom("R".into(), R_AT, 0);
    let far = m.add_atom("C".into(), FAR_AT, 0);
    let far_end = m.add_atom("C".into(), FAR_END_AT, 0);
    m.add_bond(c13, centre, BondOrder::Single);
    let wedge = m.add_bond(centre, o, BondOrder::Single);
    m.bond_by_id_mut(wedge).unwrap().stereo = BondStereo::WedgeUp;
    m.add_bond(centre, n, BondOrder::Single);
    m.add_bond(far, far_end, BondOrder::Single);
    let mut doc = cdx_codec::parse(&molecule_to_cdx_document(&m)).unwrap();
    let mut next = doc.max_id();
    let isotope = node_mut(&mut doc, ISOTOPE_AT);
    isotope.set(ISOTOPE, 13i16.to_le_bytes().to_vec());
    let at = node_point(isotope);
    next += 1;
    isotope.children.push(vendor_tag(next, at));
    let centre = node_mut(&mut doc, CENTRE_AT);
    centre.set(ENHANCED_STEREO_TYPE, vec![3]);
    centre.set(ENHANCED_STEREO_GROUP, 1i16.to_le_bytes().to_vec());
    // Doublet.
    node_mut(&mut doc, RADICAL_AT).set(RADICAL, vec![2]);
    let r = node_mut(&mut doc, R_AT);
    r.set(0x0400, NODE_GENERIC_NICKNAME.to_le_bytes().to_vec());
    r.set(GENERIC_NICKNAME, cdx_string(&[], "R"));
    let query = bond_mut(&mut doc, CENTRE_AT, QUERY_AT);
    query.set(PROP_BOND_ORDER, ORDER_SINGLE_OR_DOUBLE.to_le_bytes().to_vec());
    // Ring.
    query.set(RESTRICT_TOPOLOGY, vec![1]);
    cdx_codec::write(&doc)
}

fn nodes(obj: &CdxObject) -> Vec<&CdxObject> {
    let mut out = Vec::new();
    for c in &obj.children {
        match c.tag {
            OBJ_NODE => out.push(c),
            OBJ_TEXT => {}
            _ => out.extend(nodes(c)),
        }
    }
    out
}

fn node_point(node: &CdxObject) -> (f64, f64) {
    let p = node.prop(PROP_2D_POSITION).unwrap();
    let n = |i: usize| i32::from_le_bytes([p[i], p[i + 1], p[i + 2], p[i + 3]]) as f64;
    (n(4), n(0))
}

/// Whether `node` stands where an atom at `at` is written.
fn is_at(node: &CdxObject, at: [f32; 2]) -> bool {
    let (x, y) = node_point(node);
    (x - at[0] as f64 * SCALE).abs() < 4.0 && (y - at[1] as f64 * SCALE).abs() < 4.0
}

fn node_at(doc: &CdxObject, at: [f32; 2]) -> &CdxObject {
    nodes(doc).into_iter().find(|n| is_at(n, at)).unwrap_or_else(|| panic!("a node at {at:?}"))
}

fn node_mut(obj: &mut CdxObject, at: [f32; 2]) -> &mut CdxObject {
    fn find(obj: &mut CdxObject, at: [f32; 2]) -> Option<&mut CdxObject> {
        for c in &mut obj.children {
            if c.tag == OBJ_NODE && is_at(c, at) {
                return Some(c);
            }
            if c.tag != OBJ_NODE
                && let Some(n) = find(c, at)
            {
                return Some(n);
            }
        }
        None
    }
    find(obj, at).unwrap()
}

fn bond_at(doc: &CdxObject, a: [f32; 2], b: [f32; 2]) -> &CdxObject {
    let (a, b) = (node_at(doc, a).id, node_at(doc, b).id);
    fn bonds(obj: &CdxObject) -> Vec<&CdxObject> {
        obj.children.iter().flat_map(|c| if c.tag == OBJ_BOND { vec![c] } else { bonds(c) }).collect()
    }
    let ends = |x: &CdxObject| (x.prop_u32(PROP_BOND_BEGIN).unwrap(), x.prop_u32(PROP_BOND_END).unwrap());
    bonds(doc).into_iter().find(|x| ends(x) == (a, b) || ends(x) == (b, a)).expect("a bond")
}

fn bond_mut(doc: &mut CdxObject, a: [f32; 2], b: [f32; 2]) -> &mut CdxObject {
    let id = bond_at(doc, a, b).id;
    fn find(obj: &mut CdxObject, id: u32) -> Option<&mut CdxObject> {
        for c in &mut obj.children {
            if c.tag == OBJ_BOND && c.id == id {
                return Some(c);
            }
            if let Some(b) = find(c, id) {
                return Some(b);
            }
        }
        None
    }
    find(doc, id).unwrap()
}

/// The atom read at `at`.
fn atom_at(m: &Molecule, at: [f32; 2]) -> u32 {
    m.atoms.iter().find(|a| (a.pos[0] - at[0]).abs() < 1e-3 && (a.pos[1] - at[1]).abs() < 1e-3).unwrap().id
}

/// An object's tag and properties.
type Content = (u16, Vec<(u16, Vec<u8>)>);

/// An object's properties and children, without the ids.
fn content(obj: &CdxObject) -> (Content, Vec<Content>) {
    let children = obj.children.iter().map(|c| (c.tag, c.props.clone())).collect();
    ((obj.tag, obj.props.clone()), children)
}

fn tags(node: &CdxObject) -> Vec<&CdxObject> {
    node.children.iter().filter(|c| c.tag == OBJECT_TAG).collect()
}

fn saved(original: &[u8], m: &Molecule) -> CdxObject {
    cdx_codec::parse(&merge_into_cdx(original, m)).unwrap()
}

/// Every property of `before` that the writer does not write itself is on `after`, byte for
/// byte, and on it once.
fn assert_kept(before: &CdxObject, after: &CdxObject, props: &[u16], what: &str) {
    for &tag in props {
        assert_eq!(after.prop(tag), before.prop(tag), "{what}: property {tag:#06x}");
        assert_eq!(after.props.iter().filter(|(t, _)| *t == tag).count(), 1, "{what}: {tag:#06x} once");
    }
}

/// Everything kept, as `assert_kept` has it, between the original document and `doc`.
fn assert_all_kept(before: &CdxObject, doc: &CdxObject, what: &str) {
    assert_kept(node_at(before, ISOTOPE_AT), node_at(doc, ISOTOPE_AT), &[ISOTOPE], what);
    let (was, now) = (tags(node_at(before, ISOTOPE_AT)), tags(node_at(doc, ISOTOPE_AT)));
    assert_eq!(now.len(), 1, "{what}: the object tag");
    assert_eq!(content(now[0]), content(was[0]), "{what}: the object tag, byte for byte");
    assert_kept(
        node_at(before, CENTRE_AT),
        node_at(doc, CENTRE_AT),
        &[ENHANCED_STEREO_TYPE, ENHANCED_STEREO_GROUP],
        what,
    );
    assert_kept(node_at(before, RADICAL_AT), node_at(doc, RADICAL_AT), &[RADICAL], what);
    assert_kept(node_at(before, R_AT), node_at(doc, R_AT), &[0x0400, GENERIC_NICKNAME], what);
    assert_kept(
        bond_at(before, CENTRE_AT, QUERY_AT),
        bond_at(doc, CENTRE_AT, QUERY_AT),
        &[PROP_BOND_ORDER, RESTRICT_TOPOLOGY],
        what,
    );
}

#[test]
fn saving_unchanged_keeps_what_the_editor_does_not_model() {
    let original = original();
    let m = read_cdx(&original).unwrap().molecule;
    assert_eq!(m.atom_by_id(atom_at(&m, R_AT)).unwrap().element, "R", "the nickname reads as its label");
    let before = cdx_codec::parse(&original).unwrap();
    let doc = saved(&original, &m);
    assert_all_kept(&before, &doc, "saved unchanged");
    // A new document of the molecule (a copy to the clipboard) carries it too.
    let fresh = cdx_codec::parse(&molecule_to_cdx_document(&m)).unwrap();
    assert_all_kept(&before, &fresh, "a new document");
    // Saved again, it is all still there.
    let again =
        merge_into_cdx(&merge_into_cdx(&original, &m), &read_cdx(&merge_into_cdx(&original, &m)).unwrap().molecule);
    assert_all_kept(&before, &cdx_codec::parse(&again).unwrap(), "saved twice");
}

#[test]
fn unrelated_edits_keep_it() {
    let original = original();
    let mut m = read_cdx(&original).unwrap().molecule;
    let (far, far_end) = (atom_at(&m, FAR_AT), atom_at(&m, FAR_END_AT));
    m.atom_by_id_mut(far_end).unwrap().element = "N".into();
    let new = m.add_atom("O".into(), [20.6, 10.0], 0);
    m.add_bond(far_end, new, BondOrder::Double);
    m.atom_by_id_mut(far).unwrap().charge = 1;
    // Its charge is the editor's to write; the radical stays.
    let o = atom_at(&m, RADICAL_AT);
    m.atom_by_id_mut(o).unwrap().charge = -1;
    let doc = saved(&original, &m);
    assert_all_kept(&cdx_codec::parse(&original).unwrap(), &doc, "edited elsewhere");
}

#[test]
fn changing_an_atoms_element_drops_what_was_said_of_it() {
    let original = original();
    let mut m = read_cdx(&original).unwrap().molecule;
    let c13 = atom_at(&m, ISOTOPE_AT);
    m.atom_by_id_mut(c13).unwrap().element = "N".into();
    let r = atom_at(&m, R_AT);
    m.atom_by_id_mut(r).unwrap().element = "Ph".into();
    let doc = saved(&original, &m);
    let n = node_at(&doc, ISOTOPE_AT);
    assert_eq!(n.prop(ISOTOPE), None, "no ¹⁵N for a ¹³C changed to N");
    assert!(tags(n).is_empty(), "nor what was noted of the carbon");
    let ph = node_at(&doc, R_AT);
    assert_eq!(ph.prop_i16(0x0400), Some(NODE_UNSPECIFIED), "Ph is a label, no generic nickname");
    assert_eq!(ph.prop(GENERIC_NICKNAME), None);
    // The rest is untouched.
    let before = cdx_codec::parse(&original).unwrap();
    assert_kept(node_at(&before, RADICAL_AT), node_at(&doc, RADICAL_AT), &[RADICAL], "the radical");
    assert_kept(
        node_at(&before, CENTRE_AT),
        node_at(&doc, CENTRE_AT),
        &[ENHANCED_STEREO_TYPE, ENHANCED_STEREO_GROUP],
        "the stereocentre",
    );
}

#[test]
fn changing_a_bonds_order_drops_its_query_order_but_not_its_topology() {
    let original = original();
    let mut m = read_cdx(&original).unwrap().molecule;
    let (centre, n) = (atom_at(&m, CENTRE_AT), atom_at(&m, QUERY_AT));
    let bond = m.bond_between(centre, n).unwrap().id;
    m.bond_by_id_mut(bond).unwrap().order = BondOrder::Double;
    let doc = saved(&original, &m);
    let b = bond_at(&doc, CENTRE_AT, QUERY_AT);
    assert_eq!(b.prop_i16(PROP_BOND_ORDER), Some(2), "a double bond, as drawn");
    assert_eq!(b.props.iter().filter(|(t, _)| *t == PROP_BOND_ORDER).count(), 1);
    assert_eq!(b.prop(RESTRICT_TOPOLOGY), Some(&[1u8][..]), "still in a ring");
}

#[test]
fn a_stereocentres_enhanced_stereo_holds_while_its_bonds_do() {
    let original = original();
    let mut m = read_cdx(&original).unwrap().molecule;
    let (centre, o) = (atom_at(&m, CENTRE_AT), atom_at(&m, RADICAL_AT));
    let wedge = m.bond_between(centre, o).unwrap().id;
    m.bond_by_id_mut(wedge).unwrap().stereo = BondStereo::WedgeDown;
    let doc = saved(&original, &m);
    let c = node_at(&doc, CENTRE_AT);
    assert_eq!((c.prop(ENHANCED_STEREO_TYPE), c.prop(ENHANCED_STEREO_GROUP)), (None, None), "wedge turned");
    assert_eq!(node_at(&doc, RADICAL_AT).prop(RADICAL), Some(&[2u8][..]), "the radical stays");

    let mut m = read_cdx(&original).unwrap().molecule;
    let methyl = m.add_atom("C".into(), [11.3, 9.25], 0);
    m.add_bond(atom_at(&m, CENTRE_AT), methyl, BondOrder::Single);
    let c = saved(&original, &m);
    assert_eq!(node_at(&c, CENTRE_AT).prop(ENHANCED_STEREO_TYPE), None, "a fourth bond");
}

#[test]
fn a_deleted_atom_takes_its_data_with_it() {
    let original = original();
    let mut m = read_cdx(&original).unwrap().molecule;
    let o = atom_at(&m, RADICAL_AT);
    m.remove_atom(o);
    let doc = saved(&original, &m);
    assert!(nodes(&doc).iter().all(|n| n.prop(RADICAL).is_none()));
    // Nor does a molecule saved and loaded keep it, for an atom a later one could take the id of.
    let json = serde_json::to_string(&m).unwrap();
    let back: Molecule = serde_json::from_str(&json).unwrap();
    assert!(back.chemdraw.node(o).is_none());
}

#[test]
fn an_object_tag_moves_with_its_atom() {
    let original = original();
    let mut m = read_cdx(&original).unwrap().molecule;
    let c13 = atom_at(&m, ISOTOPE_AT);
    let moved = [ISOTOPE_AT[0] + 1.0, ISOTOPE_AT[1]];
    m.atom_by_id_mut(c13).unwrap().pos = moved;
    let doc = saved(&original, &m);
    let node = node_at(&doc, moved);
    let tag = tags(node)[0];
    let (nx, ny) = node_point(node);
    let (tx, ty) = node_point(tag);
    assert!((tx - nx - 10.0 * PT).abs() < 4.0 && (ty - ny).abs() < 4.0, "10 pt right of its atom still");
}

#[test]
fn the_molecule_keeps_it_through_its_own_json() {
    // As a CDX this app wrote carries the molecule: what it reads back from it saves the same.
    let original = original();
    let m = read_cdx(&original).unwrap().molecule;
    let json = serde_json::to_string(&m).unwrap();
    let back: Molecule = serde_json::from_str(&json).unwrap();
    assert_eq!(back, m);
    assert_all_kept(&cdx_codec::parse(&original).unwrap(), &saved(&original, &back), "through JSON");
}

#[test]
fn a_document_written_here_keeps_nothing() {
    // So a molecule read from what the writer wrote is the molecule (and its JSON) it was before.
    let mut m = Molecule::default();
    let n = m.add_atom("N".into(), [10.0, 10.0], 1);
    let c = m.add_atom("C".into(), [11.3, 10.75], 0);
    let o = m.add_atom("OMe".into(), [12.6, 10.0], 0);
    m.add_atom("Ph".into(), [14.0, 12.0], 0);
    let a = m.add_bond(n, c, BondOrder::Single);
    let b = m.add_bond(c, o, BondOrder::Double);
    m.bond_by_id_mut(a).unwrap().stereo = BondStereo::Dative;
    m.bond_by_id_mut(a).unwrap().width = Some(1.0);
    m.bond_by_id_mut(b).unwrap().color = Some([200, 0, 0, 255]);
    m.bond_by_id_mut(b).unwrap().line_style = crate::molecule::LineStyle::InkPen;
    m.bond_by_id_mut(b).unwrap().underlay = Some([255, 255, 0, 128]);
    m.atom_by_id_mut(c).unwrap().color = Some([0, 0, 200, 255]);
    m.atom_by_id_mut(n).unwrap().label_style.bold = true;
    for bytes in [molecule_to_cdx_document(&m), merge_into_cdx(&original(), &m)] {
        let back = read_cdx(&bytes).unwrap().molecule;
        let ours: Vec<u32> = back.atoms.iter().filter(|a| a.pos[0] < 15.0).map(|a| a.id).collect();
        assert!(ours.iter().all(|&a| back.chemdraw.node(a).is_none()), "{:?}", back.chemdraw);
    }
    let fresh = read_cdx(&molecule_to_cdx_document(&m)).unwrap().molecule;
    assert!(fresh.chemdraw.is_empty());
    assert!(!serde_json::to_string(&fresh).unwrap().contains("chemdraw"));
}

#[test]
fn cdxml_keeps_it_too() {
    // The app saves a CDXML by merging into its tree as CDX and writing that as CDXML.
    let xml = cdxml_of_document(&cdx_codec::parse(&original()).unwrap());
    for attribute in [
        r#"Isotope="13""#,
        r#"Radical="Doublet""#,
        r#"EnhancedStereoType="Or""#,
        r#"EnhancedStereoGroupNum="1""#,
        r#"NodeType="GenericNickname""#,
        r#"Order="1 2""#,
        "Vendor/Note",
    ] {
        assert!(xml.contains(attribute), "{attribute} in the original CDXML");
    }
    let m = read_cdxml(&xml).unwrap().molecule;
    let tree = cdx_codec::write(&cdxml_document(&xml).unwrap());
    let saved_xml = cdxml_of_document(&saved(&tree, &m));
    let before = cdxml_document(&xml).unwrap();
    let after = cdxml_document(&saved_xml).unwrap();
    assert_all_kept(&before, &after, "CDXML");
}

#[test]
fn chemdraws_bookkeeping_is_not_kept() {
    // ChemDraw writes a z-order, an atom id, CIP labels, bond orderings and "needs clean" on
    // its nodes and bonds, and writes them anew whenever it saves: none of it is kept, so a
    // drawing ChemDraw saved unchanged reads as the same molecule, and saves as before.
    let fixture = |name: &str| {
        std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)).unwrap()
    };
    for name in ["chemdraw25_reaction.cdx", "chemdraw26_charge_stereo.cdx", "chemdraw_real.cdx"] {
        let m = read_cdx(&fixture(name)).unwrap().molecule;
        assert!(m.chemdraw.is_empty(), "{name}: {:?}", m.chemdraw);
    }
    let xml = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/chemdraw26_3d_rotated.cdxml"),
    )
    .unwrap();
    assert!(read_cdxml(&xml).unwrap().molecule.chemdraw.is_empty());
}

#[test]
fn chemdraws_data_comes_back_among_its_bookkeeping() {
    // The ¹³C of a ChemDraw drawing that has all of ChemDraw's bookkeeping too.
    let original = cdx_codec::parse(&original()).unwrap();
    let mut doc = original.clone();
    let c13 = node_mut(&mut doc, ISOTOPE_AT);
    let isotope = c13.prop(ISOTOPE).unwrap().to_vec();
    c13.props = vec![
        (PROP_2D_POSITION, c13.prop(PROP_2D_POSITION).unwrap().to_vec()),
        (0x000A, 7i16.to_le_bytes().to_vec()),
        (ISOTOPE, isotope.clone()),
        (0x0437, vec![1]),
        (0x044D, 1u32.to_le_bytes().to_vec()),
        (0x0448, vec![1]),
        (0x0430, vec![7]),
    ];
    let bytes = cdx_codec::write(&doc);
    let m = read_cdx(&bytes).unwrap().molecule;
    let saved = saved(&bytes, &m);
    let node = node_at(&saved, ISOTOPE_AT);
    assert_eq!(node.prop(ISOTOPE), Some(isotope.as_slice()));
    for tag in [0x000A, 0x0437, 0x044D, 0x0448, 0x0430] {
        assert_eq!(node.prop(tag), None, "{tag:#06x} is ChemDraw's to give again");
    }
}

#[test]
fn a_saved_molecule_cannot_make_the_writer_contradict_the_drawing() {
    // A molecule's JSON comes from files anyone can write: what it says is kept of an atom or
    // bond never replaces what the writer writes of it (here, the element and the bond's ends).
    let original = original();
    let m = read_cdx(&original).unwrap().molecule;
    let c13 = atom_at(&m, ISOTOPE_AT);
    let mut json: serde_json::Value = serde_json::to_value(&m).unwrap();
    let atom = &mut json["chemdraw"]["atoms"][c13.to_string()]["props"];
    atom.as_array_mut().unwrap().push(serde_json::json!([PROP_NODE_ELEMENT, "5c00"]));
    let bond = json["chemdraw"]["bonds"].as_object_mut().unwrap().values_mut().next().unwrap();
    bond["props"].as_array_mut().unwrap().push(serde_json::json!([PROP_BOND_BEGIN, "ffffffff"]));
    let m: Molecule = serde_json::from_value(json).unwrap();
    let doc = saved(&original, &m);
    assert_eq!(node_at(&doc, ISOTOPE_AT).prop(PROP_NODE_ELEMENT), None, "still a carbon");
    assert_eq!(node_at(&doc, ISOTOPE_AT).prop(ISOTOPE), Some(&13i16.to_le_bytes()[..]));
    bond_at(&doc, CENTRE_AT, QUERY_AT);
}
