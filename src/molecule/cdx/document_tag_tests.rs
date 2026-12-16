//! Document tags ([`set_document_tag`], [`document_tag`], [`remove_document_tag`]) through CDX
//! and CDXML, and what they change of a document read or merged (nothing).

use super::*;
use crate::molecule::{
    ArrowKind, BracketUsage, CurlyArrow, CurlyEnd, CurlyKind, PageText, Shadow, TextAlign,
};

const NAME: &str = "ODC/Molecule";

/// A drawing with something of every kind the writers write: a filled ring with a shadow,
/// labels and charges, both arrow kinds, a two-line text and a centred one, a curly arrow and a
/// polymer bracket.
fn drawing() -> Molecule {
    let mut m = Molecule::default();
    let ring: Vec<u32> = (0..6)
        .map(|i| {
            let t = i as f32 * std::f32::consts::PI / 3.0;
            m.add_atom("C".into(), [5.0 + 1.5 * t.cos(), 5.0 + 1.5 * t.sin()], 0)
        })
        .collect();
    for i in 0..6 {
        let order = if i % 2 == 0 {
            BondOrder::Double
        } else {
            BondOrder::Single
        };
        m.add_bond(ring[i], ring[(i + 1) % 6], order);
    }
    m.set_ring_fill(ring.clone(), [255, 200, 0, 128]);
    let o = m.add_atom("O".into(), [8.0, 5.0], -1);
    let co = m.add_bond(ring[0], o, BondOrder::Single);
    m.add_atom("CO_2Et".into(), [5.0, 8.0], 0);
    for &a in &ring {
        m.atom_by_id_mut(a).unwrap().shadow = Some(Shadow::default());
    }
    m.add_arrow([10.0, 5.0], [14.5, 5.0], ArrowKind::Reaction);
    m.add_arrow([10.0, 8.0], [14.5, 6.0], ArrowKind::Equilibrium);
    m.add_text([10.5, 4.2], "Pd(PPh_3)_4\nTHF, 60 \u{b0}C");
    m.push_object(PageObject::Text(PageText {
        id: 0,
        pos: [12.0, 7.0],
        text: "K_2CO_3".into(),
        align: TextAlign::Center,
        source: None,
        color: None,
    }));
    m.push_object(PageObject::Curly(CurlyArrow::new(
        CurlyEnd::Atom(o),
        CurlyEnd::Bond {
            bond: co,
            onto: ring[0],
        },
        CurlyKind::Pair,
    )));
    let chain: Vec<u32> = (0..4)
        .map(|k| {
            m.add_atom(
                "C".into(),
                [5.0 + k as f32 * 1.3, if k % 2 == 0 { 12.0 } else { 11.25 }],
                0,
            )
        })
        .collect();
    for w in chain.windows(2) {
        m.add_bond(w[0], w[1], BondOrder::Single);
    }
    m.add_bracket(&[chain[1], chain[2]].into(), BracketUsage::Sru);
    m
}

/// The document [`molecule_to_cdx_document`] writes for [`drawing`], as its tree.
fn drawing_document() -> CdxObject {
    cdx_codec::parse(&molecule_to_cdx_document(&drawing())).unwrap()
}

/// Text with everything that is not plain in CDX or CDXML: XML's special characters, line
/// breaks of both kinds, tabs, other control characters, Latin-1 and Japanese, `%` with and
/// without hex after it.
const AWKWARD: &str = "{\"name\":\"a&b <c> 'd'\",\"note\":\"line 1\nline 2\r\nline\t3\u{0}\u{7f}\",\"jp\":\"ベンゼン環・日本語\",\"latin\":\"25 °C, naïve\",\"pct\":\"100% %41 %zz %\"}";

/// About 300 KB of JSON-like text, past the two-byte length of a CDX property.
fn large_value() -> String {
    let mut s = String::from("{\"atoms\":[");
    for i in 0..12_000 {
        s.push_str(&format!(
            "{{\"id\":{i},\"el\":\"C\",\"pos\":[{}.25,{}.5]}},",
            i % 97,
            i % 89
        ));
    }
    s.push_str("\"末尾\"]}");
    assert!(s.len() > 200_000);
    s
}

fn tags(doc: &CdxObject) -> Vec<&CdxObject> {
    doc.children
        .iter()
        .filter(|c| cdx_appearance::is_tag_named(c, NAME))
        .collect()
}

fn via_cdx(doc: &CdxObject) -> CdxObject {
    cdx_codec::parse(&cdx_codec::write(doc)).unwrap()
}

fn via_cdxml(doc: &CdxObject) -> CdxObject {
    let xml = cdxml_of_document(doc);
    let read =
        cdx_file_rs::cdxml::parse_cdxml_with_warnings(&cdx_table::widths_from_cdxml(&xml)).unwrap();
    assert!(read.warnings.is_empty(), "{:?}", read.warnings);
    cdxml_document(&xml).unwrap()
}

#[test]
fn stored_text_is_printable_ascii_and_decodes_to_what_was_stored() {
    for value in [AWKWARD, "", "plain {\"v\":1}", "%", "%4", "%%41"] {
        let stored = encode_tag_text(value);
        assert!(
            stored.bytes().all(|b| (0x20..0x7F).contains(&b)),
            "{stored}"
        );
        assert_eq!(decode_tag_text(&stored), value);
    }
    assert_eq!(
        encode_tag_text("{\"v\":1}"),
        "{\"v\":1}",
        "JSON keeps its look"
    );
    // Not written here: what is no `%XX` stands for itself, Latin-1 included.
    assert_eq!(
        decode_tag_text("50% off, 25 °C, %4g"),
        "50% off, 25 °C, %4g"
    );
    assert_eq!(
        decode_tag_text("%+1"),
        "%+1",
        "only two hex digits make a byte"
    );
}

#[test]
fn a_tag_survives_cdx_and_cdxml_exactly() {
    let large = large_value();
    for value in [AWKWARD, large.as_str(), ""] {
        let mut doc = drawing_document();
        set_document_tag(&mut doc, NAME, value);
        assert_eq!(document_tag(&doc, NAME).as_deref(), Some(value));
        for (route, back) in [
            ("CDX", via_cdx(&doc)),
            ("CDXML", via_cdxml(&doc)),
            ("CDXML twice", via_cdxml(&via_cdxml(&doc))),
        ] {
            assert_eq!(
                document_tag(&back, NAME).as_deref(),
                Some(value),
                "through {route}"
            );
            assert_eq!(tags(&back).len(), 1, "through {route}");
        }
    }
}

#[test]
fn a_large_tag_uses_the_long_property_length() {
    let large = large_value();
    let mut doc = drawing_document();
    set_document_tag(&mut doc, NAME, &large);
    let stored = tags(&doc)[0].prop(0x0D05).unwrap();
    assert!(stored.len() > 0xFFFF);
    let bytes = cdx_codec::write(&doc);
    // Tag, 0xFFFF, then the length in four bytes.
    let mut long = 0x0D05u16.to_le_bytes().to_vec();
    long.extend_from_slice(&0xFFFFu16.to_le_bytes());
    long.extend_from_slice(&(stored.len() as u32).to_le_bytes());
    assert!(bytes.windows(long.len()).any(|w| w == long));
    assert_eq!(cdx_codec::parse(&bytes).unwrap(), doc);
}

#[test]
fn the_tag_is_a_persistent_string_tag_of_the_document_not_of_a_page() {
    let mut doc = drawing_document();
    set_document_tag(&mut doc, NAME, "{\"v\":1}");
    let xml = cdxml_of_document(&doc);
    let tag_line = xml
        .lines()
        .find(|l| l.contains("<objecttag") && l.contains(NAME))
        .expect(&xml);
    assert!(
        tag_line.starts_with(" <objecttag "),
        "a child of <CDXML>: {tag_line}"
    );
    for attr in [
        "TagType=\"String\"",
        "Persistent=\"yes\"",
        "Name=\"ODC/Molecule\"",
        "Value=\"{&quot;v&quot;:1}\"",
    ] {
        assert!(tag_line.contains(attr), "{attr} in {tag_line}");
    }
    let page = doc.children.iter().find(|c| c.tag == OBJ_PAGE).unwrap();
    assert!(cdx_appearance::tag_named(page, NAME).is_none());
    assert_eq!(
        doc.children.last().unwrap().id,
        cdx_table::document_max_id(&doc),
        "the next id, last"
    );
}

#[test]
fn setting_again_replaces_and_leaves_one_tag() {
    let mut doc = drawing_document();
    set_document_tag(&mut doc, NAME, "first");
    let id = tags(&doc)[0].id;
    set_document_tag(&mut doc, "Other/Tag", "other");
    set_document_tag(&mut doc, NAME, "second");
    assert_eq!(tags(&doc).len(), 1);
    assert_eq!(tags(&doc)[0].id, id, "the same tag, with its id");
    assert_eq!(document_tag(&doc, NAME).as_deref(), Some("second"));
    assert_eq!(document_tag(&doc, "Other/Tag").as_deref(), Some("other"));

    // Two of the same name (not written here): one is left, with the new value.
    doc.children
        .push(cdx_appearance::object_tag(9000, NAME, Some("stray")));
    set_document_tag(&mut doc, NAME, "third");
    assert_eq!(tags(&doc).len(), 1);
    assert_eq!(document_tag(&doc, NAME).as_deref(), Some("third"));

    assert_eq!(
        remove_document_tag(&mut doc, NAME).as_deref(),
        Some("third")
    );
    assert_eq!(document_tag(&doc, NAME), None);
    assert_eq!(remove_document_tag(&mut doc, NAME), None);
    assert_eq!(
        document_tag(&doc, "Other/Tag").as_deref(),
        Some("other"),
        "other tags stay"
    );
}

/// A tag on a page or an object (a shadow's, a ring fill's) is not the document's.
#[test]
fn only_the_documents_own_tags_are_read() {
    let mut doc = drawing_document();
    doc.children[0]
        .children
        .push(cdx_appearance::object_tag(9000, NAME, Some("on the page")));
    assert_eq!(document_tag(&doc, NAME), None);
    assert_eq!(remove_document_tag(&mut doc, NAME), None);
    assert!(
        cdx_appearance::tag_named(&doc.children[0], NAME).is_some(),
        "left where it is"
    );
}

#[test]
fn reading_a_tagged_document_reads_what_the_untagged_one_does() {
    let doc = drawing_document();
    let mut tagged = doc.clone();
    set_document_tag(&mut tagged, NAME, AWKWARD);
    let plain = read_cdx(&cdx_codec::write(&doc)).unwrap();
    assert_eq!(plain.other_objects, 0, "everything in the drawing is read");
    for import in [
        read_cdx(&cdx_codec::write(&tagged)).unwrap(),
        read_cdxml(&cdxml_of_document(&tagged)).unwrap(),
    ] {
        assert_eq!(import.other_objects, plain.other_objects);
        assert_eq!(import.molecule, plain.molecule);
    }

    // A ChemDraw document with a shape of its own: still one other object, tag or not.
    let mut chemdraw = cdx_codec::parse(include_bytes!(
        "../../../tests/fixtures/chemdraw26_benzene.cdx"
    ))
    .unwrap();
    let mut caption = CdxObject::new(OBJ_TEXT, 500);
    caption.set(PROP_TEXT, cdx_string(&[(0, 0)], "compound 1"));
    chemdraw.children[0].children.push(caption);
    let untagged = read_cdx(&cdx_codec::write(&chemdraw)).unwrap();
    set_document_tag(&mut chemdraw, NAME, "{}");
    let tagged = read_cdx(&cdx_codec::write(&chemdraw)).unwrap();
    assert_eq!((tagged.other_objects, untagged.other_objects), (1, 1));
    assert_eq!(tagged.molecule, untagged.molecule);
}

#[test]
fn merging_keeps_the_document_tag() {
    for original in [
        cdx_codec::parse(include_bytes!(
            "../../../tests/fixtures/chemdraw26_benzene.cdx"
        ))
        .unwrap(),
        drawing_document(),
    ] {
        let mut tagged = original.clone();
        set_document_tag(&mut tagged, NAME, AWKWARD);
        let tagged = cdx_codec::write(&tagged);
        let mut mol = read_cdx(&tagged).unwrap().molecule;
        let first = mol.atoms[0].id;
        let pos = mol.atoms[0].pos;
        let n = mol.add_atom("N".into(), [pos[0], pos[1] - 1.5], 0);
        mol.add_bond(first, n, BondOrder::Single);

        let merged = merge_into_cdx(&tagged, &mol);
        let doc = cdx_codec::parse(&merged).unwrap();
        assert_eq!(document_tag(&doc, NAME).as_deref(), Some(AWKWARD));
        assert_eq!(tags(&doc).len(), 1);
        let import = read_cdx(&merged).unwrap();
        assert_eq!(import.molecule.atoms.len(), mol.atoms.len());
        assert_eq!(
            import.other_objects,
            read_cdx(&merge_into_cdx(&cdx_codec::write(&original), &mol))
                .unwrap()
                .other_objects
        );
    }
}

/// What the app hashes: the document without its tag. Taking the tag out gives the bytes the
/// untagged document writes, however the tagged one travelled: through CDX as it is, through
/// CDXML once it has been through CDXML ([`cdxml_settles_a_document_in_one_pass`]).
#[test]
fn removing_the_tag_gives_the_untagged_bytes_back() {
    let doc = drawing_document();
    let plain = cdx_codec::write(&doc);
    let mut tagged = doc.clone();
    set_document_tag(&mut tagged, NAME, &large_value());
    for (route, mut back) in [("in memory", tagged.clone()), ("CDX", via_cdx(&tagged))] {
        assert_eq!(remove_document_tag(&mut back, NAME), Some(large_value()));
        assert_eq!(cdx_codec::write(&back), plain, "through {route}");
    }

    let settled = via_cdxml(&doc);
    let mut tagged = settled.clone();
    set_document_tag(&mut tagged, NAME, &large_value());
    let mut back = via_cdxml(&tagged);
    assert_eq!(remove_document_tag(&mut back, NAME), Some(large_value()));
    assert_eq!(
        cdx_codec::write(&back),
        cdx_codec::write(&settled),
        "through CDXML: {:#?}",
        differences(&settled, &back)
    );
}

/// A document read from CDXML reads back from CDXML as the same tree, byte for byte as CDX.
///
/// The first pass is not like that for a document this crate writes: CDXML gives back the same
/// drawing, but not the same tree. What differs (cdx-file-rs at e98de81, this crate's writers):
/// - the document's LabelStyle and CaptionStyle (0x080A, 0x080B) come first among its
///   properties, as the CDXML reader puts its style attributes first;
/// - a text (0x8006) gets a UTF-8 Text property (0x0709) beside its Text, as the reader gives
///   every `<t>`;
/// - a curly arrow's (0x8021) ArrowSource and ArrowTarget (0x0A3E, 0x0A3F), ids written in
///   four bytes, come back in the two of the INT16 the CDXML table gives them;
/// - the text in a polymer bracket's label tag, written with id 0, gets the next free id, which
///   is one more when the document has a tag of its own.
///
/// So a CDXML file is hashed as what CDXML gives: the document after one pass through it.
#[test]
fn cdxml_settles_a_document_in_one_pass() {
    let chemdraw = |name: &str| {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name);
        cdx_codec::parse(&std::fs::read(path).unwrap()).unwrap()
    };
    for doc in [
        drawing_document(),
        cdx_codec::parse(&molecule_to_cdx_document(&Molecule::default())).unwrap(),
        chemdraw("chemdraw_real.cdx"),
        chemdraw("chemdraw26_benzene.cdx"),
    ] {
        let once = cdxml_document(&cdxml_of_document(&doc)).unwrap();
        let twice = cdxml_document(&cdxml_of_document(&once)).unwrap();
        assert_eq!(
            cdx_codec::write(&twice),
            cdx_codec::write(&once),
            "{:#?}",
            differences(&once, &twice)
        );
    }
}

/// Where two trees differ (at most 20 places), for a failure message: an object's tag or id,
/// its properties (their values, or only their order), its number of children.
fn differences(a: &CdxObject, b: &CdxObject) -> Vec<String> {
    fn walk(a: &CdxObject, b: &CdxObject, path: &str, out: &mut Vec<String>) {
        if out.len() >= 20 {
            return;
        }
        let here = format!("{path}/0x{:04X}#{}", a.tag, a.id);
        if (a.tag, a.id) != (b.tag, b.id) {
            out.push(format!("{here}: vs 0x{:04X}#{}", b.tag, b.id));
            return;
        }
        if a.props != b.props {
            let tags = |o: &CdxObject| {
                o.props
                    .iter()
                    .map(|(t, _)| format!("{t:04X}"))
                    .collect::<Vec<_>>()
                    .join(" ")
            };
            let values: Vec<String> = a
                .props
                .iter()
                .filter(|(t, v)| b.prop(*t) != Some(v.as_slice()))
                .map(|(t, v)| format!("0x{t:04X}: {v:02X?} vs {:02X?}", b.prop(*t)))
                .chain(
                    b.props
                        .iter()
                        .filter(|(t, _)| a.prop(*t).is_none())
                        .map(|(t, v)| format!("0x{t:04X}: None vs {v:02X?}")),
                )
                .collect();
            out.push(format!(
                "{here}: props [{}] vs [{}]; values {values:?}",
                tags(a),
                tags(b)
            ));
        }
        if a.children.len() != b.children.len() {
            out.push(format!(
                "{here}: {} vs {} children",
                a.children.len(),
                b.children.len()
            ));
        }
        for (x, y) in a.children.iter().zip(&b.children) {
            walk(x, y, &here, out);
        }
    }
    let mut out = Vec::new();
    walk(a, b, "", &mut out);
    out
}
