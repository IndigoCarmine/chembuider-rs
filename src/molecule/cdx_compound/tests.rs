use super::*;
use crate::molecule::cdx::{
    OBJ_PAGE, cdxml_document, cdxml_of_document, merge_into_cdx, molecule_to_cdx_document, molecule_to_cdxml, read_cdx,
    read_cdxml,
};
use crate::molecule::smiles::{read, to_smiles};
use crate::molecule::{ArrowKind, BondOrder, BondStereo, BracketUsage, cdx_codec};
use crate::reaction::MolecularFormula;

fn put(m: &mut Molecule, smiles: &str, at: [f32; 2]) -> Vec<u32> {
    let drawn = read::parse_laid_out(smiles).unwrap().mol;
    let new = m.insert(&drawn, at);
    drawn.atoms.iter().map(|a| new.atoms[&a.id]).collect()
}

/// A stereocentre, a charge, an abbreviation and an isotope, named; its label before an arrow.
fn drawing() -> (Molecule, Vec<u32>, u32) {
    let mut isotope = Molecule::default();
    put(&mut isotope, "CC(O)C[N+](C)(C)C", [0.0, 0.0]);
    let xml = molecule_to_cdxml(&isotope);
    let at = xml.find("<n ").unwrap() + 3;
    let isotope = read_cdxml(&format!("{}Isotope=\"13\" {}", &xml[..at], &xml[at..])).unwrap().molecule;
    let mut m = Molecule::default();
    let new = m.insert(&isotope, [10.0, 10.0]);
    let atoms: Vec<u32> = isotope.atoms.iter().map(|a| new.atoms[&a.id]).collect();
    m.atom_by_id_mut(atoms[5]).unwrap().element = "Ph".into();
    let bond = m.bond_between(atoms[1], atoms[2]).unwrap().id;
    m.bond_by_id_mut(bond).unwrap().stereo = BondStereo::WedgeUp;
    let place = m.caption_place(atoms[0]);
    let caption = m.add_text(place, "2a");
    let (id, _) = m.name_compound(atoms[0], "2a", Some(caption)).unwrap();
    let label = m.add_compound_label(id, [12.0, 25.0]).unwrap();
    m.add_arrow([15.0, 25.0], [21.0, 25.0], ArrowKind::Reaction);
    put(&mut m, "CC=O", [24.0, 25.0]);
    (m, atoms, label)
}

fn labels(m: &Molecule) -> Vec<u32> {
    m.atoms.iter().filter(|a| a.compound.is_some()).map(|a| a.id).collect()
}

/// A structure with everything that is chemistry about it, to compare two by.
fn whole(m: &Molecule) -> (String, String, Vec<BondStereo>, usize) {
    let stereo = m.bonds.iter().map(|b| b.stereo.clone()).filter(|s| *s != BondStereo::None).collect();
    let isotopes = m.atoms.iter().filter(|a| m.chemdraw.node(a.id).is_some()).count();
    (to_smiles(m), MolecularFormula::of(m).plain(), stereo, isotopes)
}

fn stands_for(m: &Molecule, label: u32) -> (String, String, Vec<BondStereo>, usize) {
    whole(&m.compound_structure(m.compound_of_label(label).unwrap().id).unwrap())
}

/// `m` written and read as each kind of file, by the ChemDraw objects alone.
fn each_way(m: &Molecule) -> [Molecule; 3] {
    let cdx = read_cdx(&molecule_to_cdx_document(m)).unwrap().molecule;
    let cdxml = read_cdxml(&molecule_to_cdxml(m)).unwrap().molecule;
    let again = merge_into_cdx(&molecule_to_cdx_document(m), &cdx);
    [cdx, cdxml, read_cdx(&again).unwrap().molecule]
}

#[test]
fn a_label_and_its_structure_come_back_from_the_chemdraw_objects() {
    let (m, atoms, label) = drawing();
    let want = stands_for(&m, label);
    assert_eq!((want.2.as_slice(), want.3), (&[BondStereo::WedgeUp][..], 1));
    assert!(want.0.contains("[N+]"), "{want:?}");
    for read in each_way(&m) {
        let [label] = labels(&read)[..] else { panic!("one label") };
        let c = read.compound_of_label(label).unwrap();
        assert_eq!((c.name.as_str(), &c.key, c.snapshot.is_none()), ("2a", &m.compounds[0].key, true));
        assert_eq!(c.source.len(), atoms.len());
        assert_eq!(read.object_by_id(c.caption.unwrap()).unwrap().as_text().unwrap().text, "2a");
        assert_eq!(stands_for(&read, label), want);
        assert_eq!(read.atoms.len(), m.atoms.len(), "what is inside the label is not on the page");
    }
}

#[test]
fn a_label_without_its_structure_has_it_inside() {
    let (m, _, label) = drawing();
    let want = stands_for(&m, label);
    let alone = m.part(&[label].into(), &HashSet::new());
    for read in each_way(&alone) {
        let [label] = labels(&read)[..] else { panic!("one label") };
        let c = read.compound_of_label(label).unwrap();
        assert!(c.source.is_empty() && !read.is_linked(c));
        assert_eq!((c.name.as_str(), &c.key), ("2a", &m.compounds[0].key));
        assert_eq!(stands_for(&read, label), want);
        // Nothing is lost or moved by going through once more.
        assert_eq!(
            molecule_to_cdxml(&read_cdxml(&molecule_to_cdxml(&read)).unwrap().molecule),
            molecule_to_cdxml(&read)
        );
    }
}

#[test]
fn the_structure_inside_is_where_the_label_is_and_is_all_there() {
    let (m, atoms, _) = drawing();
    let doc = cdxml_document(&molecule_to_cdxml(&m)).unwrap();
    let page = doc.children.iter().find(|c| c.tag == OBJ_PAGE).unwrap();
    let nodes = |f: &CdxObject| f.children.iter().filter(|c| c.tag == OBJ_NODE).cloned().collect::<Vec<_>>();
    let fragments: Vec<&CdxObject> = page.children.iter().filter(|c| c.tag == OBJ_FRAGMENT).collect();
    let node =
        fragments.iter().flat_map(|f| nodes(f)).find(|n| n.prop_i16(PROP_NODE_TYPE) == Some(NODE_FRAGMENT)).unwrap();
    assert_eq!(node.children.iter().map(|c| c.tag).collect::<Vec<_>>()[..2], [OBJ_FRAGMENT, OBJ_TEXT]);
    assert_eq!(nodes(&node.children[0]).len(), atoms.len());
    let ids: Vec<u32> = {
        fn all(o: &CdxObject, out: &mut Vec<u32>) {
            out.push(o.id);
            o.children.iter().for_each(|c| all(c, out));
        }
        let mut ids = Vec::new();
        page.children.iter().for_each(|c| all(c, &mut ids));
        ids
    };
    assert_eq!(ids.iter().collect::<HashSet<_>>().len(), ids.len(), "no id twice");
    let [(text, basis)] = &page.children.iter().filter_map(bound).collect::<Vec<_>>()[..] else { panic!("bound once") };
    assert!(page.children.iter().any(|c| c.id == *text && c.tag == OBJ_TEXT));
    assert_eq!(basis.len(), atoms.len() + atoms.len() - 1);
}

#[test]
fn a_structure_changed_in_chemdraw_is_what_its_label_stands_for() {
    let (m, atoms, _) = drawing();
    // Another element for the oxygen of the structure on the page, and not of the one inside.
    let mut doc = cdxml_document(&molecule_to_cdxml(&m)).unwrap();
    let page = doc.children.iter_mut().find(|c| c.tag == OBJ_PAGE).unwrap();
    let of_page = page.children.iter_mut().filter(|c| c.tag == OBJ_FRAGMENT);
    let structure = of_page.max_by_key(|f| f.children.len()).unwrap();
    let node = structure.children.iter_mut().filter(|c| c.tag == OBJ_NODE).nth(2).unwrap();
    assert_eq!(node.prop_i16(0x0402), Some(8), "the oxygen");
    node.set(0x0402, 16i16.to_le_bytes().to_vec());
    let read = read_cdxml(&cdxml_of_document(&doc)).unwrap().molecule;
    let c = read.compound_of_label(labels(&read)[0]).unwrap();
    assert_eq!(c.source.len(), atoms.len());
    assert!(stands_for(&read, labels(&read)[0]).1.contains('S'));
}

/// What another program may leave of it.
#[test]
fn what_is_left_of_the_tags_is_gone_by() {
    let (m, _, label) = drawing();
    let want = stands_for(&m, label);
    let xml = molecule_to_cdxml(&m);
    let without = |takes: &dyn Fn(&CdxObject, &CdxObject) -> bool| {
        fn strip(o: &mut CdxObject, takes: &dyn Fn(&CdxObject, &CdxObject) -> bool) {
            let of = CdxObject { children: Vec::new(), ..o.clone() };
            o.children.retain(|c| !takes(&of, c));
            o.children.iter_mut().for_each(|c| strip(c, takes));
        }
        let mut doc = cdxml_document(&xml).unwrap();
        strip(&mut doc, takes);
        read_cdxml(&cdxml_of_document(&doc)).unwrap().molecule
    };
    let tag = |c: &CdxObject| super::super::cdx_appearance::is_tag_named(c, COMPOUND_TAG);
    // No tag at all: a label with a structure inside, and no names.
    let read = without(&|_, c| tag(c));
    let c = read.compound_of_label(labels(&read)[0]).unwrap().clone();
    assert!(c.source.is_empty() && c.name == "2a" && read.compounds.len() == 1);
    assert_eq!(stands_for(&read, labels(&read)[0]), want);
    // None on the label: it is told by its name and structure.
    let read = without(&|of, c| of.tag == OBJ_NODE && tag(c));
    assert!(read.is_linked(read.compound_of_label(labels(&read)[0]).unwrap()) && read.compounds.len() == 1);
    // The text is bound no more: it is the one under the structure.
    let read = without(&|_, c| c.tag == OBJ_CHEMICAL_PROPERTY);
    assert!(read.compounds[0].caption.is_some() && read.compounds[0].source.len() > 3);
    // The structure itself is gone.
    let read = without(&|_, c| c.tag == OBJ_FRAGMENT && c.children.iter().any(tag));
    assert_eq!(stands_for(&read, labels(&read)[0]), want);
    // The one inside is.
    let read = without(&|of, c| of.tag == OBJ_NODE && c.tag == OBJ_FRAGMENT);
    assert!(labels(&read).is_empty(), "a node of another type is no label");
}

#[test]
fn names_written_anew_in_chemdraw_are_read() {
    let (m, ..) = drawing();
    let xml = molecule_to_cdxml(&m);
    assert_eq!(xml.matches(">2a<").count(), 2, "the label and the name\n{xml}");
    let first = xml.find(">2a<").unwrap();
    let second = first + 1 + xml[first + 1..].find(">2a<").unwrap();
    let write = |at: usize, text: &str| format!("{}>{text}<{}", &xml[..at], &xml[at + 4..]);
    // The label comes first, being in a structure: one written over is another.
    let read = read_cdxml(&write(first, "7")).unwrap().molecule;
    let c = read.compound_of_label(labels(&read)[0]).unwrap();
    assert_eq!((c.name.as_str(), c.source.len(), read.compounds.len()), ("7", 0, 2));
    // Under the structure, it is the name, and the label's too.
    let read = read_cdxml(&write(second, "7")).unwrap().molecule;
    let label = labels(&read)[0];
    assert_eq!(read.compounds.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["7"]);
    assert_eq!(read.atom_by_id(label).unwrap().element, "7");
}

#[test]
fn names_that_read_as_elements_and_names_of_other_letters() {
    for name in ["C", "S2", "Ph", "α-1", "化合物 3", "10%", "1'", "(S)-4", "x_2"] {
        let mut m = Molecule::default();
        let atoms = put(&mut m, "CCO", [10.0, 10.0]);
        let place = m.caption_place(atoms[0]);
        let caption = m.add_text(place, crate::widget::rich_text::RichText::plain(name).to_compact_markup());
        let (id, _) = m.name_compound(atoms[0], name, Some(caption)).unwrap();
        let label = m.add_compound_label(id, [20.0, 10.0]).unwrap();
        for m in [m.clone(), m.part(&[label].into(), &HashSet::new())] {
            for read in each_way(&m) {
                let label = labels(&read)[0];
                assert_eq!(read.compound_of_label(label).unwrap().name, name);
                assert_eq!(MolecularFormula::of(&read.substructure(&[label])).plain(), "C2H6O", "{name}");
                assert_eq!(read.compounds.len(), 1);
            }
        }
    }
}

#[test]
fn the_brackets_of_a_structure_come_through_its_label() {
    let mut m = Molecule::default();
    let atoms = put(&mut m, "CCCCO", [10.0, 10.0]);
    m.add_bracket(&[atoms[1], atoms[2]].into(), BracketUsage::MultipleGroup).unwrap();
    if let Some(PageObject::Bracket(b)) = m.objects.last_mut() {
        b.label = "3".into();
    }
    let (id, _) = m.name_compound(atoms[0], "1", None).unwrap();
    let label = m.add_compound_label(id, [20.0, 10.0]).unwrap();
    let formula = MolecularFormula::of(&m.structure_of(label)).plain();
    assert_eq!(formula, "C8H18O");
    for read in each_way(&m.part(&[label].into(), &HashSet::new())) {
        assert_eq!(MolecularFormula::of(&read.structure_of(labels(&read)[0])).plain(), formula);
    }
}

#[test]
fn saving_over_a_chemdraw_document_binds_the_names_once() {
    let (m, ..) = drawing();
    let mut bytes = molecule_to_cdx_document(&m);
    for _ in 0..3 {
        let read = read_cdx(&bytes).unwrap().molecule;
        bytes = merge_into_cdx(&bytes, &read);
    }
    let doc = cdx_codec::parse(&bytes).unwrap();
    let bound = doc.children.iter().flat_map(|p| &p.children).filter_map(bound).count();
    assert_eq!(bound, 1);
    // One that has no name any more is bound to none.
    let mut read = read_cdx(&bytes).unwrap().molecule;
    let before = read.clone();
    let caption = read.compounds[0].caption.unwrap();
    labels(&read).into_iter().for_each(|l| read.remove_atom(l));
    read.remove_object(caption);
    read.update_compounds(&before).unwrap();
    let bytes = merge_into_cdx(&bytes, &read);
    assert!(!bytes.windows(COMPOUND_TAG.len()).any(|w| w == COMPOUND_TAG.as_bytes()));
    let doc = cdx_codec::parse(&bytes).unwrap();
    assert!(!doc.children.iter().flat_map(|p| &p.children).any(|c| c.tag == OBJ_CHEMICAL_PROPERTY));
}

#[test]
fn a_structure_copied_in_chemdraw_is_the_compound_once() {
    let (m, ..) = drawing();
    let mut doc = cdxml_document(&molecule_to_cdxml(&m)).unwrap();
    let page = doc.children.iter_mut().find(|c| c.tag == OBJ_PAGE).unwrap();
    let mut copy =
        page.children.iter().filter(|c| c.tag == OBJ_FRAGMENT).max_by_key(|f| f.children.len()).unwrap().clone();
    copy.id += 5000;
    for c in &mut copy.children {
        c.id += 5000;
        for tag in [0x0604, 0x0605] {
            if let Some(id) = c.prop_u32(tag) {
                c.set(tag, (id + 5000).to_le_bytes().to_vec());
            }
        }
    }
    // Before the one that is bound to the name.
    page.children.insert(0, copy);
    let read = read_cdxml(&cdxml_of_document(&doc)).unwrap().molecule;
    assert_eq!(read.compounds.len(), 1);
    assert!(read.compounds[0].caption.is_some());
    assert_ne!(read.compounds[0].source[0], read.atoms[0].id);
}

/// A substituent that ChemDraw contracted is the label it was.
#[test]
fn a_bonded_fragment_node_is_an_abbreviation_as_before() {
    let mut m = Molecule::default();
    let atoms = put(&mut m, "CCO", [10.0, 10.0]);
    m.atom_by_id_mut(atoms[2]).unwrap().element = "CO_2Et".into();
    let xml = molecule_to_cdxml(&m);
    let read = |inside: &str| {
        let xml = xml.replacen("NodeType=\"Unspecified\"", "NodeType=\"Fragment\"", 1);
        let at = xml.find("NodeType=\"Fragment\"").unwrap();
        let at = at + xml[at..].find('>').unwrap() + 1;
        read_cdxml(&format!("{}{inside}{}", &xml[..at], &xml[at..])).unwrap().molecule
    };
    for point in ["<n id=\"903\" p=\"20 10\" NodeType=\"ExternalConnectionPoint\"/>", ""] {
        let inside =
            format!("<fragment id=\"900\"><n id=\"901\" p=\"0 0\"/><n id=\"902\" p=\"10 0\"/>{point}</fragment>");
        let mol = read(&inside);
        assert_eq!((mol.atoms.len(), mol.bonds.len(), mol.compounds.len()), (3, 2, 0));
        assert!(mol.atoms.iter().any(|a| a.element == "CO_2Et"));
    }
}

/// Files that say anything at all.
#[test]
fn hostile_insides_are_bounded() {
    let (m, _, label) = drawing();
    let alone = m.part(&[label].into(), &HashSet::new());
    let xml = molecule_to_cdxml(&alone);
    // Labels in labels, a hundred and more deep.
    let (open, close) = ("<fragment id=\"9001\"><n id=\"9002\" p=\"1 1\" NodeType=\"Fragment\">", "</n></fragment>");
    let at = xml.find("<fragment").unwrap();
    let at = at + 1 + xml[at + 1..].find("<fragment").unwrap();
    for deep in [1, 40, 150, 100_000] {
        let nested = format!("{}{}{}{}", &xml[..at], open.repeat(deep), close.repeat(deep), &xml[at..]);
        if let Some(read) = read_cdxml(&nested) {
            assert!(read.molecule.atoms.len() <= 2);
            read.molecule.resolve_compounds();
        }
    }
    // More atoms inside than a file may have.
    let many = "<n id=\"9002\" p=\"1 1\"/>".repeat(cdx::MAX_READ_ATOMS + 1);
    let large = format!("{}<fragment id=\"9001\">{many}</fragment>{}", &xml[..at], &xml[at..]);
    assert!(read_cdxml(&large).is_none());
    // Tags that say nothing, or the wrong thing.
    let value = format!("key={} name=2a", m.compounds[0].key);
    assert!(xml.contains(&value), "{xml}");
    for bad in ["", "key= name=", "name=2a", "key=abc name=%ZZ%C3", "v=2 key=abc name=1", "key=a,b;c name=,,,"] {
        let read = read_cdxml(&xml.replace(&value, bad)).unwrap().molecule;
        let saved = molecule_to_cdxml(&read);
        read_cdxml(&saved).unwrap();
        if let [label] = labels(&read)[..] {
            assert_eq!(
                stands_for(&read, label),
                stands_for(&m, m.atoms.iter().find(|a| a.compound.is_some()).unwrap().id)
            );
        }
    }
    // Bytes changed anywhere in the binary form.
    let bytes = molecule_to_cdx_document(&m);
    for k in (22..bytes.len()).step_by(3) {
        let mut bytes = bytes.clone();
        bytes[k] ^= 0x15;
        if let Some(read) = read_cdx(&bytes) {
            read.molecule.resolve_compounds();
            molecule_to_cdx_document(&read.molecule);
        }
    }
    // A bond to a label, which is then none.
    let mut bonded = m.clone();
    let other = bonded.add_atom("C".into(), [13.0, 26.0], 0);
    bonded.add_bond(other, label, BondOrder::Single);
    let read = read_cdx(&molecule_to_cdx_document(&bonded)).unwrap().molecule;
    assert!(labels(&read).is_empty());
}

/// `1` drawn, an arrow, and `text` over it.
fn with_text(text: &str) -> (Molecule, u32) {
    let mut m = Molecule::default();
    let atoms = {
        let drawn = crate::molecule::smiles::read::parse_laid_out("CCO").unwrap().mol;
        let new = m.insert(&drawn, [0.0, -20.0]);
        drawn.atoms.iter().map(|a| new.atoms[&a.id]).collect::<Vec<_>>()
    };
    let caption = m.add_text(m.caption_place(atoms[0]), "1");
    m.name_compound(atoms[0], "1", Some(caption)).unwrap();
    m.add_arrow([0.0, 0.0], [20.0, 0.0], crate::molecule::ArrowKind::Reaction);
    let id = m.add_text([0.5, -1.0], text);
    (m, id)
}

/// The text over the arrow, which is the last.
fn over(m: &Molecule) -> String {
    m.objects.iter().filter_map(PageObject::as_text).next_back().unwrap().text.clone()
}

#[test]
fn labels_in_a_text_come_back_from_a_file() {
    use crate::molecule::cdx::{merge_into_cdx, molecule_to_cdx_document, molecule_to_cdxml, read_cdx, read_cdxml};
    for text in [
        "{#:1} (1.2 eq), K_2CO_3",
        "1 h, {#:1}, **{#:1}** in THF\n//t//BuOH, {#:1}",
        "80 °C, {#:1} 触媒, 25%",
        "{@Georgia:x }{#:{@Georgia:1}}{@Georgia: y}",
    ] {
        let (m, _) = with_text(text);
        let text = over(&m);
        let cdx = molecule_to_cdx_document(&m);
        let read = read_cdx(&cdx).unwrap().molecule;
        assert_eq!(over(&read), text);
        assert_eq!(over(&read_cdxml(&molecule_to_cdxml(&m)).unwrap().molecule), text);
        let merged = merge_into_cdx(&cdx, &read);
        let again = read_cdx(&merged).unwrap().molecule;
        assert_eq!((over(&again), again.labels_lost()), (text.clone(), 0));
        // Taken off, no tag is left.
        let mut none = again.clone();
        for o in &mut none.objects {
            if let PageObject::Text(t) = o {
                t.unlabel(|_| false);
            }
        }
        let file = merge_into_cdx(&merged, &none);
        assert!(!over(&read_cdx(&file).unwrap().molecule).contains("{#:"), "{text}");
    }
}

/// The text of a file is the same with labels and without: its characters, its fonts and its place.
#[test]
fn a_label_changes_nothing_of_a_text_in_a_file() {
    use crate::molecule::cdx::{cdxml_document, molecule_to_cdxml};
    fn texts(o: &CdxObject, out: &mut Vec<Vec<(u16, Vec<u8>)>>) {
        if o.tag == OBJ_TEXT {
            out.push(o.props.clone());
        }
        o.children.iter().for_each(|c| texts(c, out));
    }
    let read = |text: &str| {
        let mut out = Vec::new();
        texts(&cdxml_document(&molecule_to_cdxml(&with_text(text).0)).unwrap(), &mut out);
        out
    };
    assert_eq!(read("**{#:1} (1.2** eq), K_2CO_3"), read("**1 (1.2** eq), K_2CO_3"));
}

/// What another program changed: a label is one still only where that is certain, and what is not is counted.
#[test]
fn a_label_in_a_changed_text_is_found_only_where_that_is_certain() {
    use crate::molecule::cdx::{molecule_to_cdxml, read_cdxml};
    for (was, now, want, lost) in [
        ("{#:1} (1.2 eq), K2CO3", "1 (1.2 eq), Cs2CO3", "{#:1} (1.2 eq), Cs2CO3", 0),
        ("{#:1} (1.2 eq), K2CO3", "NaH, 1 (1.2 eq), K2CO3", "NaH, {#:1} (1.2 eq), K2CO3", 0),
        ("{#:1} (1.2 eq), K2CO3", "1 (1.5 eq), K2CO3", "1 (1.5 eq), K2CO3", 1),
        ("{#:1}, K2CO3", "1 h, K2CO3", "1 h, K2CO3", 1),
        ("{#:1}, K2CO3", "K2CO3", "K2CO3", 1),
        ("{#:1}, K2CO3", "1, 1, K2CO3", "1, 1, K2CO3", 1),
        ("{#:1}, 1, K2CO3", "1, 1, THF", "1, 1, THF", 1),
        ("{#:1}, NaH, {#:1} (2 eq)", "2, NaH, 1 (2 eq)", "2, NaH, {#:1} (2 eq)", 1),
    ] {
        let xml = molecule_to_cdxml(&with_text(was).0);
        let plain = was.replace("{#:1}", "1");
        let at = xml.find(&format!(">{plain}<")).expect("one run") + 1;
        let read = read_cdxml(&format!("{}{now}{}", &xml[..at], &xml[at + plain.len()..])).unwrap().molecule;
        assert_eq!((over(&read), read.labels_lost()), (want.to_owned(), lost), "{was} -> {now}");
    }
}

/// A structure called something else in ChemDraw is called so by its labels in texts, too.
#[test]
fn a_name_changed_in_chemdraw_goes_into_the_labels_of_the_texts() {
    use crate::molecule::cdx::{molecule_to_cdxml, read_cdxml};
    let xml = molecule_to_cdxml(&with_text("{#:1} (1.2 eq)").0);
    let at = xml.find(">1<").unwrap() + 1;
    let read = read_cdxml(&format!("{}7{}", &xml[..at], &xml[at + 1..])).unwrap().molecule;
    assert_eq!((read.compounds()[0].name.as_str(), over(&read).as_str()), ("7", "{#:7} (1.2 eq)"));
}

#[test]
fn a_tag_of_a_text_that_does_not_hold_is_dropped() {
    use crate::molecule::cdx::{molecule_to_cdxml, read_cdxml};
    let xml = molecule_to_cdxml(&with_text("{#:1} (1.2 eq)").0);
    let at = xml.find(" at=0").unwrap();
    for bad in
        [" at=", " at=5", " at=0,0,0,0", " at=18446744073709551615", " at=-1,x", " ta=0", " at=99999999999999999999999"]
    {
        let read = read_cdxml(&format!("{}{bad}{}", &xml[..at], &xml[at + 5..])).unwrap().molecule;
        let text = over(&read);
        assert_eq!(text.replace("{#:1}", "1"), "1 (1.2 eq)", "{bad}");
        assert_eq!(text.contains("{#:"), bad.contains("0,0"), "{bad}: {text}");
    }
    let many = (0..200_000).map(|_| "0").collect::<Vec<_>>().join(",");
    let start = std::time::Instant::now();
    read_cdxml(&format!("{} at={many}{}", &xml[..at], &xml[at + 5..])).unwrap();
    assert!(start.elapsed().as_secs() < 20);
    // Many in one text, and many names, take no longer than as many characters do.
    let (mut m, text) = with_text(&vec!["{#:1}"; 20_000].join(" 1 eq, "));
    for k in 2..300 {
        let a = m.add_atom("C".into(), [k as f32 * 4.0, 60.0], 0);
        m.name_compound(a, &format!("n{k}"), None).unwrap();
    }
    if let Some(PageObject::Text(t)) = m.object_by_id_mut(text) {
        (2..300).for_each(|k| t.text += &format!(", {{#:n{k}}}"));
    }
    let start = std::time::Instant::now();
    let read = read_cdxml(&molecule_to_cdxml(&m)).unwrap().molecule;
    assert_eq!(over(&read), over(&m));
    assert!(start.elapsed().as_secs() < 60, "{:?}", start.elapsed());
}
