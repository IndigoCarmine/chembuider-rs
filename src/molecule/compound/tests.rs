use super::*;
use crate::molecule::smiles::{read, to_smiles};
use crate::molecule::{ArrowKind, BondOrder, BondStereo, BracketUsage};
use crate::reaction::MolecularFormula;

thread_local! {
    /// How often a structure was looked up for its name or its label.
    pub(crate) static STRUCTURES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn put(m: &mut Molecule, smiles: &str, at: [f32; 2]) -> Vec<u32> {
    let drawn = read::parse_laid_out(smiles).unwrap().mol;
    let new = m.insert(&drawn, at);
    drawn.atoms.iter().map(|a| new.atoms[&a.id]).collect()
}

/// `smiles` drawn and called `name`, with its caption.
fn named(m: &mut Molecule, smiles: &str, name: &str, at: [f32; 2]) -> (Vec<u32>, u32) {
    let atoms = put(m, smiles, at);
    let place = m.caption_place(atoms[0]);
    let caption = m.add_text(place, name);
    let (id, _) = m.name_compound(atoms[0], name, Some(caption)).unwrap();
    (atoms, id)
}

fn formula(m: &Molecule, atoms: &[u32]) -> String {
    MolecularFormula::of(&m.substructure(atoms)).plain()
}

fn saved(m: &Molecule) -> Molecule {
    serde_json::from_str(&serde_json::to_string(m).unwrap()).unwrap()
}

/// Run `edit`, and bring the compounds up to date with it.
fn edit(m: &mut Molecule, edit: impl FnOnce(&mut Molecule)) -> Result<Vec<CompoundNotice>, CompoundNotice> {
    let before = m.clone();
    edit(m);
    m.update_compounds(&before)
}

#[test]
fn a_name_is_the_first_line_without_what_is_in_brackets() {
    for (text, want) in [
        ("1", Some("1")),
        (" 2a \n85%", Some("2a")),
        ("1 (85%)", Some("1")),
        ("(S)-3", Some("(S)-3")),
        ("rac-4'", Some("rac-4'")),
        ("化合物 5", Some("化合物 5")),
        ("α-6", Some("α-6")),
        ("", None),
        ("\n1", None),
        ("—", None),
        ("1, 2", None),
        ("1、2", None),
        (&"9".repeat(33), None),
    ] {
        assert_eq!(compound_name(text).as_deref(), want, "{text:?}");
    }
}

#[test]
fn a_label_counts_as_its_structure_and_follows_it() {
    let mut m = Molecule::default();
    // Charged, with an abbreviation, a stereocentre and isotopes to come.
    let (atoms, id) = named(&mut m, "C[N+](C)(C)C[C@H](O)c1ccccc1", "C1", [0.0, 0.0]);
    m.atom_by_id_mut(atoms[0]).unwrap().element = "Ph".into();
    let label = m.add_compound_label(id, [30.0, 0.0]).unwrap();
    assert_eq!(formula(&m, &[label]), formula(&m, &atoms));
    assert_ne!(formula(&m, &[label]), "CH4", "C1 is no carbon");
    let resolved = m.resolve_compounds();
    let copy: Vec<u32> = {
        let mut ids: Vec<u32> = resolved.owner.keys().copied().collect();
        ids.sort_unstable();
        ids
    };
    assert!(resolved.owner.values().all(|&l| l == label) && copy.len() == atoms.len());
    let (own, other) = (m.substructure(&atoms), resolved.molecule.substructure(&copy));
    assert!(crate::molecule::canonical::is_isomorphic(&own, &other));
    assert!(same_drawing(&own, &other));
    assert_eq!(to_smiles(&m), format!("{0}.{0}", to_smiles(&own)));
    // The middle of the structure is where the label is.
    let middle = middle_of(&other.atoms);
    assert!((middle[0] - 30.0).abs() < 1e-3 && middle[1].abs() < 1e-3, "{middle:?}");

    // The structure is edited: nothing has to be told.
    m.atom_by_id_mut(atoms[6]).unwrap().element = "S".into();
    assert_eq!(formula(&m, &[label]), formula(&m, &atoms));
    assert!(formula(&m, &[label]).contains('S'));
}

#[test]
fn a_drawing_without_labels_is_read_and_saved_as_it_was() {
    let mut m = Molecule::default();
    put(&mut m, "CCO", [0.0, 0.0]);
    m.add_text([0.0, 5.0], "1");
    assert!(matches!(m.resolve_compounds().molecule, Cow::Borrowed(_)));
    let json = serde_json::to_string(&m).unwrap();
    assert!(!json.contains("compound"), "{json}");
    assert_eq!(serde_json::to_string(&saved(&m)).unwrap(), json);
}

#[test]
fn isotopes_come_through_a_label() {
    let xml = crate::molecule::cdx::molecule_to_cdxml(&{
        let mut m = Molecule::default();
        put(&mut m, "CO", [0.0, 0.0]);
        m
    });
    let at = xml.find("<n ").unwrap() + 3;
    let xml = format!("{}Isotope=\"13\" {}", &xml[..at], &xml[at..]);
    let mut m = crate::molecule::cdx::read_cdxml(&xml).unwrap().molecule;
    let first = m.atoms[0].id;
    let (id, _) = m.name_compound(first, "1", None).unwrap();
    let label = m.add_compound_label(id, [20.0, 0.0]).unwrap();
    let resolved = m.resolve_compounds();
    let copy = resolved.owner.keys().copied().min().unwrap();
    assert!(m.chemdraw.node(first).is_some());
    assert!(m.chemdraw.same_node(first, &resolved.molecule.chemdraw, copy));
    let mut m = m.clone();
    edit(&mut m, |m| m.atoms.retain(|a| a.id == label)).unwrap();
    let kept = &m.compounds[0].snapshot.as_ref().unwrap().chemdraw;
    assert!(kept.node(first).is_some(), "the last structure keeps them too");
}

#[test]
fn a_deleted_structure_leaves_its_label_as_it_was_last() {
    let mut m = Molecule::default();
    let (atoms, id) = named(&mut m, "CCO", "1", [0.0, 0.0]);
    let (_, other) = named(&mut m, "CCN", "2", [0.0, 20.0]);
    let label = m.add_compound_label(id, [30.0, 0.0]).unwrap();
    let was = m.clone();
    let remove = |m: &mut Molecule, atoms: &[u32]| atoms.iter().for_each(|&a| m.remove_atom(a));
    // Atom by atom, as an eraser drawn over it goes: what is remembered is what it was before all that.
    assert_eq!(edit(&mut m, |m| remove(m, &atoms)), Ok(vec![]));
    assert!(!m.is_linked(m.compound_by_id(id).unwrap()));
    assert_eq!(formula(&m, &[label]), "C2H6O");
    let texts =
        |m: &Molecule| m.objects.iter().filter_map(PageObject::as_text).map(|t| t.text.clone()).collect::<Vec<_>>();
    assert_eq!((texts(&was), texts(&m)), (vec!["1".into(), "2".into()], vec!["2".to_owned()]), "its name goes with it");
    let back = saved(&m);
    assert_eq!(formula(&back, &[label]), "C2H6O", "and saved");
    assert!(m.is_linked(m.compound_by_id(other).unwrap()));
    assert_eq!(formula(&was, &[label]), "C2H6O");

    // The name can be given again: the label stands for that structure then.
    let again = put(&mut m, "CCCO", [0.0, 0.0]);
    let given = m.name_compound(again[0], "1", None).unwrap();
    assert_eq!(given, (id, Some(CompoundNotice::Relinked("1".into()))));
    assert_eq!(formula(&m, &[label]), "C3H8O");

    // With no label the compound is forgotten with its structure.
    let two = m.compound_source(m.compound_by_id(other).unwrap());
    edit(&mut m, |m| remove(m, &two)).unwrap();
    assert!(m.compound_by_id(other).is_none());
}

#[test]
fn of_a_structure_cut_in_two_the_piece_with_the_first_atom_has_the_name() {
    let mut m = Molecule::default();
    let (atoms, id) = named(&mut m, "CCCO", "1", [0.0, 0.0]);
    let label = m.add_compound_label(id, [30.0, 0.0]).unwrap();
    let bond = m.bond_between(atoms[1], atoms[2]).unwrap().id;
    edit(&mut m, |m| m.remove_bond(bond)).unwrap();
    assert_eq!(formula(&m, &[label]), "C2H6");
    // Without that atom the next is gone by.
    edit(&mut m, |m| m.remove_atom(atoms[0])).unwrap();
    assert_eq!(formula(&m, &[label]), "C", "a neutral atom on its own shows no hydrogens");
    // What is drawn on to it is part of it.
    edit(&mut m, |m| {
        let n = m.add_atom("N".into(), [-5.0, 0.0], 0);
        m.add_bond(n, atoms[1], BondOrder::Single);
    })
    .unwrap();
    assert_eq!(formula(&m, &[label]), "CH5N");
}

#[test]
fn of_two_named_structures_joined_one_name_stays() {
    let mut m = Molecule::default();
    let (a, one) = named(&mut m, "CC", "1", [0.0, 0.0]);
    let (b, two) = named(&mut m, "OC", "2", [10.0, 0.0]);
    let labels = [one, two].map(|id| m.add_compound_label(id, [id as f32, 30.0]).unwrap());
    let told = edit(&mut m, |m| {
        m.add_bond(a[1], b[1], BondOrder::Single);
    });
    assert_eq!(told, Ok(vec![CompoundNotice::Joined { kept: "1".into(), lost: "2".into() }]));
    assert_eq!(formula(&m, &[labels[0]]), "C3H8O");
    assert_eq!(formula(&m, &[labels[1]]), "CH4O", "as it was");
    assert!(!m.is_linked(m.compound_by_id(two).unwrap()));
}

#[test]
fn the_text_under_a_structure_is_its_name() {
    let mut m = Molecule::default();
    let (atoms, id) = named(&mut m, "CC", "1", [0.0, 0.0]);
    named(&mut m, "CO", "2", [10.0, 0.0]);
    let label = m.add_compound_label(id, [30.0, 0.0]).unwrap();
    let caption = m.compound_by_id(id).unwrap().caption.unwrap();
    let write = |m: &mut Molecule, text: &str| {
        let text = text.to_owned();
        edit(m, |m| match m.object_by_id_mut(caption) {
            Some(PageObject::Text(t)) => t.text = text,
            _ => unreachable!(),
        })
    };
    let reads = |m: &Molecule| m.object_by_id(caption).unwrap().as_text().unwrap().text.clone();
    assert_eq!(write(&mut m, "**3a**\n(85%)"), Ok(vec![]));
    assert_eq!(
        (m.compound_by_id(id).unwrap().name.as_str(), m.atom_by_id(label).unwrap().element.as_str()),
        ("3a", "3a")
    );
    assert_eq!(write(&mut m, "2"), Ok(vec![CompoundNotice::NameTaken("2".into())]));
    assert_eq!(reads(&m), "**3a**\n(85%)", "as it was");
    assert_eq!(write(&mut m, "3a, 3b"), Ok(vec![CompoundNotice::BadName("3a, 3b".into())]));
    assert_eq!(m.compound_by_id(id).unwrap().name, "3a");
    // It goes with the structure, unless it is moved itself.
    let at = |m: &Molecule| m.object_by_id(caption).unwrap().as_text().unwrap().pos;
    let was = at(&m);
    edit(&mut m, |m| m.atoms.iter_mut().filter(|a| atoms.contains(&a.id)).for_each(|a| a.pos[1] += 4.0)).unwrap();
    assert!((at(&m)[1] - was[1] - 4.0).abs() < 1e-4 && (at(&m)[0] - was[0]).abs() < 1e-4);
    // Deleted, the structure keeps its name for the label.
    edit(&mut m, |m| _ = m.remove_object(caption)).unwrap();
    assert_eq!(m.compound_by_id(id).map(|c| (c.name.as_str(), c.caption)), Some(("3a", None)));
    edit(&mut m, |m| m.remove_atom(label)).unwrap();
    assert!(m.compound_by_id(id).is_none(), "and nothing says it any more");
}

#[test]
fn a_label_can_be_nothing_but_one() {
    let mut m = Molecule::default();
    let (atoms, id) = named(&mut m, "CC", "1", [0.0, 0.0]);
    let label = m.add_compound_label(id, [30.0, 0.0]).unwrap();
    let whole = Err(CompoundNotice::LabelIsWhole("1".into()));
    assert_eq!(edit(&mut m.clone(), |m| _ = m.add_bond(atoms[0], label, BondOrder::Single)), whole);
    assert_eq!(edit(&mut m.clone(), |m| m.atom_by_id_mut(label).unwrap().charge = 1), whole);
    assert_eq!(edit(&mut m.clone(), |m| m.atom_by_id_mut(label).unwrap().element = "O".into()), whole);
    assert_eq!(edit(&mut m.clone(), |m| m.atom_by_id_mut(label).unwrap().element = "**1**".into()), Ok(vec![]));
    // Nor is it named itself: no label is in what one stands for.
    assert_eq!(m.can_name(label, "2"), Err(CompoundNotice::LabelOfLabel("1".into())));
    assert_eq!(m.can_name(atoms[0], ""), Err(CompoundNotice::BadName("".into())));
    let more = put(&mut m, "O", [50.0, 0.0]);
    assert_eq!(m.can_name(more[0], "1"), Err(CompoundNotice::NameTaken("1".into())));
    assert_eq!(m.next_compound_name(), "2");
    // One bonded all the same is not read as its structure.
    m.add_bond(more[0], label, BondOrder::Single);
    assert!(m.resolve_compounds().owner.is_empty());
}

#[test]
fn a_label_is_replaced_by_its_structure_where_it_is_named() {
    let mut m = Molecule::default();
    let (atoms, id) = named(&mut m, "CCO", "1", [0.0, 0.0]);
    let label = m.add_compound_label(id, [30.0, 0.0]).unwrap();
    m.add_bracket(&[label].into(), BracketUsage::MultipleGroup).unwrap();
    if let Some(PageObject::Bracket(b)) = m.objects.last_mut() {
        b.label = "2".into();
    }
    let arrow = m.add_arrow([25.0, 3.0], [35.0, 3.0], ArrowKind::Reaction);
    m.put_on_arrow(
        arrow,
        Default::default(),
        5.0,
        0,
        vec![super::super::LayoutCell { atoms: vec![label], objects: vec![] }],
    );
    // Twice what is in the brackets, and the structure.
    assert_eq!(MolecularFormula::of(&m).plain(), "C6H18O3");
    let new = m.expand_compound_label(label).unwrap();
    assert_eq!(m.on_arrow(arrow).next().unwrap().what.atoms, new);
    assert_eq!(MolecularFormula::of(&m).plain(), "C6H18O3");
    assert_eq!((m.atoms.len(), m.compound_with(new[0])), (2 * atoms.len(), None), "a structure of its own");
}

#[test]
fn copies_go_by_what_they_are_put_into() {
    let part = |m: &Molecule, atoms: &[u32], objects: &[u32]| {
        m.part(&atoms.iter().copied().collect(), &objects.iter().copied().collect())
    };
    let mut m = Molecule::default();
    let (atoms, id) = named(&mut m, "CCO", "1", [0.0, 0.0]);
    let label = m.add_compound_label(id, [30.0, 0.0]).unwrap();
    let caption = m.compound_by_id(id).unwrap().caption.unwrap();

    // The structure again: it has no name, and its text is a text.
    let mut twice = m.clone();
    let new = twice.insert(&part(&m, &atoms, &[caption]), [0.0, 20.0]);
    assert_eq!((twice.compounds.len(), new.notices), (1, vec![]));
    assert_eq!(twice.compound_with(new.atoms[&atoms[0]]), None);

    // The label again, once the structure was edited and renamed: of the structure as it is.
    let copied = part(&m, &[label], &[]);
    assert!(copied.compounds[0].source.is_empty());
    let mut later = m.clone();
    later.atom_by_id_mut(atoms[2]).unwrap().element = "S".into();
    later.rename(id, "7");
    let new = later.insert(&copied, [0.0, 20.0]);
    assert_eq!(new.notices, [CompoundNotice::Follows("1".into())]);
    let put = new.atoms[&label];
    assert_eq!((formula(&later, &[put]).as_str(), later.atom_by_id(put).unwrap().element.as_str()), ("C2H6S", "7"));

    // Cut and put back.
    let mut cut = m.clone();
    let all = part(&m, &atoms, &[caption]);
    edit(&mut cut, |m| {
        atoms.iter().for_each(|&a| m.remove_atom(a));
        m.remove_object(caption);
    })
    .unwrap();
    assert!(!cut.is_linked(&cut.compounds[0]));
    let new = cut.insert(&all, [0.0, 20.0]);
    assert!(cut.is_linked(&cut.compounds[0]) && cut.compounds.len() == 1);
    assert_eq!(cut.compounds[0].caption, Some(new.objects[&caption]));

    // Into another drawing the label alone takes its structure along.
    let mut other = Molecule::default();
    let new = other.insert(&copied, [0.0, 0.0]);
    assert_eq!(formula(&other, &[new.atoms[&label]]), "C2H6O");
    assert!(!other.is_linked(&other.compounds[0]));
    // Where the name is another structure's, both are kept.
    let mut other = Molecule::default();
    let (theirs, _) = named(&mut other, "CCN", "1", [0.0, 0.0]);
    let new = other.insert(&copied, [0.0, 30.0]);
    assert_eq!(new.notices, [CompoundNotice::KeptApart("1".into())]);
    assert_eq!(formula(&other, &[new.atoms[&label]]), "C2H6O");
    assert_eq!(other.compound_named("1").unwrap().source[0], theirs[0], "the name is still that one's");
    // And where it is the same structure's, it is that one.
    let mut other = Molecule::default();
    named(&mut other, "CCO", "1", [70.0, 0.0]);
    let new = other.insert(&copied, [0.0, 30.0]);
    assert_eq!((new.notices, other.compounds.len()), (vec![], 1));
    assert!(other.is_linked(other.compound_of_label(new.atoms[&label]).unwrap()));

    // Half of a structure is not the compound.
    assert!(part(&m, &atoms[..2], &[caption]).compounds.is_empty());
}

#[test]
fn mirror_images_are_told_apart() {
    let mut a = Molecule::default();
    let atoms = put(&mut a, "CC(O)N", [0.0, 0.0]);
    let bond = a.bond_between(atoms[1], atoms[2]).unwrap().id;
    a.bond_by_id_mut(bond).unwrap().stereo = BondStereo::WedgeUp;
    let mut b = a.clone();
    b.atoms.iter_mut().for_each(|x| x.pos[0] = 40.0 - x.pos[0]);
    assert!(crate::molecule::canonical::is_isomorphic(&a, &b), "it does not look at where they are");
    assert!(!same_drawing(&a, &b));
    b.atoms.iter_mut().for_each(|x| x.pos[0] = 47.0 - x.pos[0]);
    assert!(same_drawing(&a, &b));
}

/// A file can say anything: nothing of it hangs, panics or grows without end.
#[test]
fn what_a_file_says_wrongly_is_dropped() {
    let mut m = Molecule::default();
    let (atoms, id) = named(&mut m, "CCO", "1", [0.0, 0.0]);
    let label = m.add_compound_label(id, [30.0, 0.0]).unwrap();
    let json = serde_json::to_value(&m).unwrap();
    let read = |change: &dyn Fn(&mut serde_json::Value)| {
        let mut json = json.clone();
        change(&mut json);
        let mol: Molecule = serde_json::from_value(json).unwrap();
        assert_eq!(serde_json::to_value(saved(&mol)).unwrap(), serde_json::to_value(&mol).unwrap());
        mol.resolve_compounds();
        MolecularFormula::of(&mol);
        mol
    };
    assert_eq!(read(&|_| ()), m);
    // A label is what it stands for.
    let mol = read(&|j| j["compounds"][0]["source"] = serde_json::json!([label]));
    assert!(mol.compounds.is_empty() && mol.atom_by_id(label).unwrap().compound.is_none());
    // Two stand for each other.
    let mol = read(&|j| {
        let mut other = j["compounds"][0].clone();
        other["id"] = 900.into();
        other["source"] = serde_json::json!([label]);
        j["compounds"].as_array_mut().unwrap().push(other);
        j["compounds"][0]["source"] = serde_json::json!([atoms[0]]);
        j["atoms"][0]["compound"] = 900.into();
    });
    assert_eq!(mol.compounds.len(), 1);
    assert_ne!(mol.compounds[0].id, 900);
    // One in itself, many levels deep, each many times.
    let mol = read(&|j| {
        let mut inner = serde_json::to_value(&m).unwrap();
        for _ in 0..12 {
            let mut next = serde_json::to_value(&m).unwrap();
            next["compounds"][0]["source"] = serde_json::json!([]);
            let labels: Vec<_> = (100..200)
                .map(|k| {
                    let mut a = next["atoms"].as_array().unwrap().last().unwrap().clone();
                    a["id"] = k.into();
                    a
                })
                .collect();
            next["atoms"] = labels.into();
            next["bonds"] = serde_json::json!([]);
            next["compounds"][0]["snapshot"] = inner;
            inner = next;
        }
        j["compounds"][0]["source"] = serde_json::json!([]);
        j["compounds"][0]["snapshot"] = inner;
    });
    assert_eq!(mol.resolve_compounds().owner.len(), 100, "one level");
    // Keys and names that are none, ids of nothing, types that do not read.
    let mol = read(&|j| j["compounds"][0]["key"] = "\u{0}<&\"".into());
    assert!(is_key(&mol.compounds[0].key) && mol.atom_by_id(label).unwrap().compound.is_some());
    for (key, value) in [
        ("name", serde_json::json!("a,b")),
        ("name", serde_json::json!(5)),
        ("source", serde_json::json!([77777])),
        ("source", serde_json::json!("x")),
        ("snapshot", serde_json::json!({"atoms": 3})),
    ] {
        let mol = read(&|j| {
            if key == "snapshot" {
                j["compounds"][0]["source"] = serde_json::json!([]);
            }
            j["compounds"][0][key] = value.clone();
        });
        assert!(mol.compounds.is_empty(), "{key}: {value}");
    }
    let mol = read(&|j| j["compounds"][0]["caption"] = 77777.into());
    assert_eq!(mol.compounds[0].caption, None);
    let mol = read(&|j| j["compounds"] = "none".into());
    assert!(mol.compounds.is_empty() && mol.atoms.iter().all(|a| a.compound.is_none()));
    // A label that is bonded.
    let mol = read(&|j| {
        let mut b = j["bonds"][0].clone();
        b["id"] = 901.into();
        b["end"] = label.into();
        j["bonds"].as_array_mut().unwrap().push(b);
    });
    assert!(mol.atom_by_id(label).unwrap().compound.is_none());
}

#[test]
fn many_labels_of_a_large_structure_stop_at_what_a_drawing_may_have() {
    let mut m = Molecule::default();
    let mut last = m.add_atom("C".into(), [0.0, 0.0], 0);
    let first = last;
    for k in 1..300 {
        let next = m.add_atom("C".into(), [k as f32, 0.0], 0);
        m.push_bond(last, next, BondOrder::Single, BondStereo::None);
        last = next;
    }
    let (id, _) = m.name_compound(first, "1", None).unwrap();
    for k in 0..200 {
        m.add_compound_label(id, [k as f32, 10.0]).unwrap();
    }
    let resolved = m.resolve_compounds();
    assert!(resolved.owner.len() == 33 * 300);
    // What is left is not taken for something it is not.
    assert!(MolecularFormula::of(&m).weight().is_none());
}

/// `1` drawn at the top, its label before an arrow and something else after it.
fn reaction() -> (Molecule, Vec<u32>, u32, u32) {
    let mut m = Molecule::default();
    let (atoms, id) = named(&mut m, "CCO", "1", [0.0, -20.0]);
    let label = m.add_compound_label(id, [-3.0, 0.0]).unwrap();
    let arrow = m.add_arrow([0.0, 0.0], [6.0, 0.0], ArrowKind::Reaction);
    put(&mut m, "CC=O", [8.0, 0.0]);
    (m, atoms, label, arrow)
}

#[test]
fn a_reaction_table_shows_the_structure_of_a_label_as_it_is_now() {
    use crate::molecule::reaction_table::{TableState, new_table};
    let (mut m, atoms, label, arrow) = reaction();
    let table = new_table(&m, Some(arrow)).unwrap();
    let state = TableState::of(&m, &table);
    assert_eq!(state.columns.reactants, [vec![label]], "the structure itself is on no side");
    assert_eq!(state.formulas(), (vec!["C2H6O".into()], vec!["C2H4O".into()]));
    let weight = |m: &Molecule| TableState::of(m, &table).analysis.compute().reactants[0].mw;
    assert!((weight(&m).unwrap() - 46.07).abs() < 0.01);
    m.atom_by_id_mut(atoms[2]).unwrap().element = "S".into();
    assert_eq!(TableState::of(&m, &table).formulas().0, ["C2H6S"]);
    assert!((weight(&m).unwrap() - 62.13).abs() < 0.02);
}

#[test]
fn a_label_is_analysed_and_named_as_its_structure() {
    use crate::widget::analysis::{AnalysisPanel, analysis_target};
    let (mut m, atoms, label, _) = reaction();
    let mut panel = AnalysisPanel::default();
    let one = HashSet::from([label]);
    assert_eq!(panel.iupac_name(&m, &one).name(), Some("ethanol"));
    assert_eq!(panel.analysis(&m, &one).unwrap().formula.plain(), "C2H6O");
    assert_eq!(analysis_target(&m, &one).atoms.len(), 3);
    m.atom_by_id_mut(atoms[2]).unwrap().element = "N".into();
    assert_eq!(panel.iupac_name(&m, &one).name(), Some("ethanamine"));
    assert_eq!(panel.analysis(&m, &one).unwrap().formula.plain(), "C2H7N");
    // All that is drawn: the structure, its label and the product.
    assert_eq!(panel.analysis(&m, &HashSet::new()).unwrap().formula.plain(), "C6H18N2O");
    // One that stands for nothing has no name and no formula, whatever its own reads as.
    let mut lost = m.substructure(&[label]);
    lost.compounds.clear();
    lost.atoms[0].element = "C".into();
    assert_eq!(crate::naming::iupac_name(&lost).name(), None);
    assert_eq!(MolecularFormula::of(&lost).weight(), None);
    assert!(!to_smiles(&lost).contains('C'));
}

#[test]
fn a_product_is_turned_to_lie_as_what_a_label_stands_for() {
    let mut m = Molecule::default();
    let (_, id) = named(&mut m, "CC(=O)Nc1ccccc1", "1", [0.0, -20.0]);
    let label = m.add_compound_label(id, [-3.0, 0.0]).unwrap();
    let arrow = m.add_arrow([0.0, 0.0], [6.0, 0.0], ArrowKind::Reaction);
    let product = put(&mut m, "CC(=O)Nc1ccc(Br)cc1", [12.0, 0.0]);
    m.turn_atoms(&product, 1.0).unwrap();
    let was = m.clone();
    let laid = m.align_reactions(&[arrow], None, |_, _| panic!("a label is not laid out"));
    assert_eq!((laid.structures, laid.unlike), (vec![product.clone()], 0));
    let at = |m: &Molecule, a: u32| m.atom_by_id(a).unwrap().pos;
    assert_eq!((at(&m, label), m.atoms.len(), m.objects.len()), (at(&was, label), was.atoms.len(), was.objects.len()));
    assert_ne!(at(&m, product[0]), at(&was, product[0]));
    let along = |m: &Molecule, a: u32, b: u32| (at(m, b)[1] - at(m, a)[1]).atan2(at(m, b)[0] - at(m, a)[0]);
    let source = m.compound_source(m.compound_by_id(id).unwrap());
    let off = (along(&m, product[0], product[1]) - along(&m, source[0], source[1])).abs();
    assert!(off < 0.05, "{off}");
}

/// `1` and what else is needed over an arrow, by a text; the acid itself apart.
fn text_over_arrow(text: &str) -> (Molecule, Vec<u32>, u32, u32) {
    let mut m = Molecule::default();
    let (atoms, _) = named(&mut m, "CCO", "1", [0.0, -20.0]);
    put(&mut m, "CBr", [-4.0, 0.0]);
    let arrow = m.add_arrow([0.0, 0.0], [10.0, 0.0], ArrowKind::Reaction);
    put(&mut m, "CC=O", [13.0, 0.0]);
    let text = m.add_text([0.5, -1.0], text);
    (m, atoms, arrow, text)
}

#[test]
fn a_name_in_the_text_at_an_arrow_is_the_structure_as_it_is_now() {
    use crate::molecule::reaction_table::{TableState, new_table};
    let (mut m, atoms, arrow, text) = text_over_arrow("{#:1} (1.2 eq), K2CO3");
    let table = new_table(&m, Some(arrow)).unwrap();
    let column = |m: &Molecule| {
        let state = TableState::of(m, &table);
        let r = &state.analysis.compute().reactants[1];
        (state.formulas().0[1].clone(), r.mw.map(|w| (w * 10.0).round() / 10.0), state.written[0].amounts.equivalents)
    };
    assert_eq!(column(&m), ("C2H6O".into(), Some(46.1), Some(1.2)));
    m.atom_by_id_mut(atoms[2]).unwrap().element = "S".into();
    assert_eq!(column(&m), ("C2H6S".into(), Some(62.1), Some(1.2)));
    // Called something else, it is written so there, and nothing else is.
    let caption = m.compounds[0].caption.unwrap();
    edit(&mut m, |m| {
        if let Some(PageObject::Text(t)) = m.object_by_id_mut(caption) {
            t.text = "2a".into();
        }
    })
    .unwrap();
    assert_eq!(m.object_by_id(text).unwrap().as_text().unwrap().text, "{#:2a} (1.2 eq), K2CO3");
    assert_eq!(column(&m).0, "C2H6S");
    // Deleted, it is what it was.
    edit(&mut m, |m| atoms.iter().for_each(|&a| m.remove_atom(a))).unwrap();
    assert_eq!(column(&m).0, "C2H6S");
    assert_eq!(column(&saved(&m)).0, "C2H6S");
    // The text no longer says it: it is forgotten.
    edit(&mut m, |m| _ = m.remove_object(text)).unwrap();
    assert!(m.compounds.is_empty());
}

#[test]
fn a_text_put_into_another_drawing_means_what_it_meant() {
    let (m, _, arrow, text) = text_over_arrow("{#:1} (1.2 eq)");
    let part = m.part(&HashSet::new(), &[arrow, text].into());
    let written = |m: &Molecule, arrow: u32| {
        let arrow = m.object_by_id(arrow).unwrap().as_arrow().unwrap();
        m.written_reagents(arrow)[0].formula.as_ref().unwrap().plain()
    };
    assert_eq!(written(&part, arrow), "C2H6O");
    let (mut other, _, theirs, _) = text_over_arrow("{#:1} (3 eq)");
    let source = other.compounds[0].source[2];
    other.atom_by_id_mut(source).unwrap().element = "N".into();
    let new = other.insert(&part, [0.0, 30.0]);
    assert_eq!(new.notices, [CompoundNotice::KeptApart("1".into())]);
    for m in [other.clone(), saved(&other)] {
        assert_eq!((written(&m, theirs), written(&m, new.objects[&arrow])), ("C2H7N".into(), "C2H6O".into()));
    }
    use crate::molecule::cdx::{molecule_to_cdxml, read_cdxml};
    let read = read_cdxml(&molecule_to_cdxml(&other)).unwrap().molecule;
    let mut both: Vec<String> =
        read.objects.iter().filter(|o| o.as_arrow().is_some()).map(|o| written(&read, o.id())).collect();
    both.sort();
    assert_eq!(both, ["C2H6O", "C2H7N"]);
}

#[test]
fn the_structure_a_text_names_is_in_the_file_where_it_is_nowhere_else() {
    use crate::molecule::cdx::{merge_into_cdx, molecule_to_cdx_document, molecule_to_cdxml, read_cdx, read_cdxml};
    let (mut m, atoms, ..) = text_over_arrow("{#:1} (1.2 eq), K2CO3");
    let reads = |m: &Molecule| {
        let arrow = m.objects.iter().find_map(PageObject::as_arrow).unwrap();
        m.written_reagents(arrow).iter().map(|w| w.formula.as_ref().map(|f| f.plain())).collect::<Vec<_>>()
    };
    let want = [Some("C2H6O".to_owned()), Some("CK2O3".to_owned())];
    assert!(!molecule_to_cdxml(&m).contains("structure="), "it is on the page");
    for gone in [false, true] {
        if gone {
            edit(&mut m, |m| atoms.iter().for_each(|&a| m.remove_atom(a))).unwrap();
        }
        let cdx = molecule_to_cdx_document(&m);
        let read = read_cdx(&cdx).unwrap().molecule;
        let again = read_cdx(&merge_into_cdx(&cdx, &read)).unwrap().molecule;
        for read in [read_cdxml(&molecule_to_cdxml(&m)).unwrap().molecule, read, again] {
            assert_eq!(reads(&read), want);
            assert_eq!(read.compounds.len(), 1);
        }
    }
    // Bad ones are no structure.
    let xml = molecule_to_cdxml(&m);
    let at = xml.find("structure=").unwrap() + 10;
    let end = at + xml[at..].find('"').unwrap();
    for bad in ["", "%7B%7D", "nonsense", "%7B%22name%22:%22%22,%22atoms%22:[],%22bonds%22:[]%7D"] {
        let read = read_cdxml(&format!("{}{bad}{}", &xml[..at], &xml[end..])).unwrap().molecule;
        assert_eq!(reads(&read)[0], None, "{bad}");
    }
}

/// A copy of a source, older than what its label stands for now, brings no other structure to the label.
#[test]
fn an_old_copy_of_a_deleted_structure_does_not_change_its_label() {
    let mut m = Molecule::default();
    let (atoms, id) = named(&mut m, "CCO", "1", [0.0, 0.0]);
    let label = m.add_compound_label(id, [30.0, 0.0]).unwrap();
    let caption = m.compound_by_id(id).unwrap().caption.unwrap();
    let old = m.part(&atoms.iter().copied().collect(), &[caption].into());
    edit(&mut m, |m| m.atom_by_id_mut(atoms[2]).unwrap().element = "S".into()).unwrap();
    let now = m.part(&atoms.iter().copied().collect(), &[caption].into());
    edit(&mut m, |m| atoms.iter().for_each(|&a| m.remove_atom(a))).unwrap();
    assert_eq!(formula(&m, &[label]), "C2H6S");

    let mut with_old = m.clone();
    let new = with_old.insert(&old, [0.0, 20.0]);
    assert_eq!(formula(&with_old, &[label]), "C2H6S", "what it was last");
    assert_eq!(new.notices, [CompoundNotice::KeptApart("1".into())]);
    let pasted = with_old.compound_with(new.atoms[&atoms[0]]).expect("it has its name");
    assert_eq!((pasted.name.as_str(), pasted.id == id), ("1", false));
    assert_ne!(pasted.key, m.compound_by_id(id).unwrap().key);
    // The same structure is it again, as after a cut.
    let new = m.insert(&now, [0.0, 20.0]);
    assert_eq!((new.notices, m.compounds.len()), (vec![], 1));
    assert!(m.is_linked(&m.compounds[0]));
}

/// The text that an arrow is read by is no structure's name, however near it is.
#[test]
fn a_reagent_near_a_structure_is_not_taken_for_its_name() {
    use crate::molecule::cdx::{cdxml_document, cdxml_of_document, molecule_to_cdxml, read_cdxml};
    let mut m = Molecule::default();
    let atoms = put(&mut m, "CCO", [5.0, -4.6]);
    let (id, _) = m.name_compound(atoms[0], "1", None).unwrap();
    m.add_compound_label(id, [-3.0, 0.0]).unwrap();
    m.add_arrow([0.0, 0.0], [12.0, 0.0], ArrowKind::Reaction);
    put(&mut m, "CC=O", [15.0, 0.0]);
    let low = m.caption_place(atoms[0]);
    let text = m.add_text([low[0], -1.0], "{#:1}");
    if let Some(PageObject::Text(t)) = m.object_by_id_mut(text) {
        t.align = crate::molecule::TextAlign::Center;
    }
    assert!((low[1] + 1.0).abs() < 2.0 * CAPTION_DROP, "near enough to be taken: {low:?}");
    let reads = |m: &Molecule| {
        let arrow = m.objects.iter().find_map(PageObject::as_arrow).unwrap();
        m.written_reagents(arrow).iter().map(|w| w.name.clone()).collect::<Vec<_>>()
    };
    assert_eq!(reads(&m), ["1"]);
    let doc = cdxml_document(&molecule_to_cdxml(&m)).unwrap();
    let read = read_cdxml(&cdxml_of_document(&doc)).unwrap().molecule;
    assert_eq!(read.compounds.iter().map(|c| c.caption).collect::<Vec<_>>(), [None]);
    assert_eq!(reads(&read), ["1"]);
}

/// More names than are read are not left out without a word, nor by saving.
#[test]
fn names_beyond_what_is_read_are_counted() {
    let mut m = Molecule::default();
    for k in 0..MOST_COMPOUNDS + 5 {
        let a = m.add_atom("C".into(), [k as f32 * 4.0, 0.0], 0);
        let id = m.alloc_id();
        let key = format!("{k:032x}");
        let name = format!("n{k}");
        m.compounds.push(Compound { id, key, name, caption: None, source: vec![a], snapshot: None, texts: vec![] });
    }
    assert_eq!(m.names_left_out(), 0);
    let json = serde_json::to_string(&m).unwrap();
    assert_eq!(json.matches("\"key\"").count(), MOST_COMPOUNDS + 5, "all are saved");
    assert_eq!((saved(&m).compounds.len(), saved(&m).names_left_out()), (MOST_COMPOUNDS, 5));
    use crate::molecule::cdx::{molecule_to_cdxml, read_cdxml};
    let read = read_cdxml(&molecule_to_cdxml(&m)).unwrap().molecule;
    assert_eq!((read.compounds.len(), read.names_left_out()), (MOST_COMPOUNDS, 5));
}

/// Telling whose the labels of a file are takes as long as there are labels, not the square of it: eight times as
/// many take eight times as long, and would take 64 times.
#[test]
fn many_labels_are_told_in_step_with_their_number() {
    let mut structure = Molecule::default();
    put(&mut structure, "CO", [0.0, 0.0]);
    let inside = Arc::new(structure);
    let took = |n: usize| {
        let once = |_| {
            // With as many structures beside them.
            let mut m = Molecule::default();
            for k in 0..n {
                let pair = [0.0, 1.5].map(|x| m.add_atom("C".into(), [k as f32 * 3.0 + x, 9.0], 0));
                m.push_bond(pair[0], pair[1], BondOrder::Single, BondStereo::None);
            }
            let label = |k: usize| Found::Label {
                atom: m.add_atom("1".into(), [k as f32 * 3.0, 0.0], 0),
                tag: Some(("0123456789abcdef".into(), "1".into())),
                text: Some("1".into()),
                inside: Some(inside.clone()),
            };
            let found = (0..n).map(label).collect();
            let start = std::time::Instant::now();
            m.adopt_compounds(found);
            let took = start.elapsed();
            assert_eq!(m.atoms.iter().filter(|a| a.compound.is_some()).count(), n);
            took
        };
        (0..3).map(once).min().unwrap().as_secs_f64()
    };
    let times = took(16_000) / took(2_000);
    assert!(times < 28.0, "{times} times as long");
}

/// A structure with a group in brackets, twice, is the same in its own column and in its label's.
#[test]
fn brackets_count_in_the_column_of_a_structure() {
    use crate::molecule::reaction_table::{TableState, edit_cell, new_table};
    use crate::reaction::{BlockKind, CellRef, REACTANT_ROWS};
    let mut m = Molecule::default();
    let (atoms, id) = named(&mut m, "CC(F)O", "1", [-6.0, 0.0]);
    m.add_bracket(&[atoms[0]].into(), BracketUsage::MultipleGroup).unwrap();
    if let Some(PageObject::Bracket(b)) = m.objects.last_mut() {
        b.label = "2".into();
    }
    let arrow = m.add_arrow([0.0, 0.0], [8.0, 0.0], ArrowKind::Reaction);
    m.add_compound_label(id, [11.0, 0.0]).unwrap();
    let table = new_table(&m, Some(arrow)).unwrap();
    let row = REACTANT_ROWS.iter().position(|r| *r == "Sample Mass").unwrap();
    let table = edit_cell(&m, &table, CellRef::new(BlockKind::Reactants, 0, row), "50 mg").unwrap().unwrap();
    let (of_source, of_label) = TableState::of(&m, &table).formulas();
    assert_eq!(of_source, of_label);
    assert_eq!(of_source, [MolecularFormula::of(&m.structure_of(m.atoms.last().unwrap().id)).plain()]);
    // What was typed is as it was typed, and is through a file.
    use crate::molecule::cdx::{molecule_to_cdxml, read_cdxml};
    let mut page = m.clone();
    page.push_object(PageObject::Table(table));
    for m in [saved(&page), read_cdxml(&molecule_to_cdxml(&page)).unwrap().molecule] {
        let table = m.objects.iter().find_map(PageObject::as_table).unwrap();
        let mass = TableState::of(&m, table).reactants[0].sample_mass.unwrap();
        assert!((mass - 0.05).abs() < 1e-9, "{mass}");
    }
}

/// What reading and writing many labels costs: as `idle_frames`.
#[test]
#[ignore = "it measures"]
fn many_labels_cost() {
    use crate::molecule::cdx::{molecule_to_cdxml, read_cdxml};
    for n in [8_000, 32_000] {
        let mut m = Molecule::default();
        let (_, id) = named(&mut m, "C", "1", [0.0, -5.0]);
        for k in 0..n {
            m.add_compound_label(id, [(k % 200) as f32 * 3.0, (k / 200) as f32 * 3.0]).unwrap();
        }
        let timed = |what: &str, f: &mut dyn FnMut()| {
            let start = std::time::Instant::now();
            f();
            eprintln!("{n} labels: {what} {:?}", start.elapsed());
        };
        let mut xml = String::new();
        timed("written", &mut || xml = molecule_to_cdxml(&m));
        timed("read", &mut || _ = read_cdxml(&xml).unwrap());
        timed("resolved", &mut || _ = m.resolve_compounds());
        let json = serde_json::to_string(&m).unwrap();
        timed("read as JSON", &mut || _ = serde_json::from_str::<Molecule>(&json).unwrap());
        let before = m.clone();
        timed("after an edit", &mut || _ = m.update_compounds(&before));
    }
}

/// Values typed for `1` stay with the structure, whatever it and others are called since.
#[test]
fn typed_values_follow_the_compound_through_names() {
    use crate::molecule::reaction_table::{TableState, edit_cell, new_table};
    use crate::reaction::{BlockKind, CellRef, REACTANT_ROWS};
    let mut m = Molecule::default();
    let arrow = m.add_arrow([0.0, 0.0], [20.0, 0.0], ArrowKind::Reaction);
    put(&mut m, "CBr", [-4.0, 0.0]);
    let smiles = ["CC", "CCC", "CCCC", "CCCCC"];
    let ids: Vec<u32> =
        smiles.iter().zip(1..).map(|(s, k)| named(&mut m, s, &k.to_string(), [k as f32 * 12.0, -30.0]).1).collect();
    let text = m.add_text([0.5, -1.0], "{#:1} (1.1 eq), {#:2} (1.2 eq), {#:3}, K2CO3 (2 eq)");
    m.add_text([0.5, 1.4], "{#:4} in THF, rt, 12 h");
    let mut table = new_table(&m, Some(arrow)).unwrap();
    let row = REACTANT_ROWS.iter().position(|r| *r == "Sample Mass").unwrap();
    let formulas = ["C2H6", "C3H8", "C4H10", "C5H12"];
    let mass_of = |m: &Molecule, table: &crate::molecule::ReactionTable, formula: &str| {
        let state = TableState::of(m, table);
        let k = state.formulas().0.iter().position(|f| f == formula)?;
        state.reactants[k].sample_mass.map(|g| (g * 1000.0).round() as u32)
    };
    for (k, formula) in formulas.iter().enumerate() {
        let column = TableState::of(&m, &table).formulas().0.iter().position(|f| f == formula).unwrap();
        let cell = CellRef::new(BlockKind::Reactants, column, row);
        table = edit_cell(&m, &table, cell, &format!("{} mg", 10 * (k + 1))).unwrap().unwrap();
    }
    m.push_object(PageObject::Table(table));
    // Names that are numbers, times, elements, reagents and what is in a longer name; and back and forth.
    let pool = ["1", "2", "3", "4", "9", "2a", "3h", "C", "Pd", "S2", "rac-4", "12", "A", "THF", "80 °C", "K2CO3"];
    let mut seed = 7u32;
    let mut random = |n: usize| {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
        (seed >> 16) as usize % n
    };
    for step in 0..400 {
        let (id, name) = (ids[random(4)], pool[random(pool.len())]);
        let caption = m.compound_by_id(id).unwrap().caption.unwrap();
        let told = edit(&mut m, |m| {
            if let Some(PageObject::Text(t)) = m.object_by_id_mut(caption) {
                t.text = name.into();
            }
        })
        .unwrap();
        assert!(told.iter().all(|n| matches!(n, CompoundNotice::NameTaken(_))), "{told:?}");
        if step % 40 == 0 {
            use crate::molecule::cdx::{molecule_to_cdxml, read_cdxml};
            m = saved(&m);
            let read = read_cdxml(&molecule_to_cdxml(&m)).unwrap().molecule;
            let table = read.objects.iter().find_map(PageObject::as_table).unwrap();
            for (k, formula) in formulas.iter().enumerate() {
                assert_eq!(mass_of(&read, table, formula), Some(10 * (k as u32 + 1)), "{formula} from the file");
            }
        }
        let table = m.objects.iter().find_map(PageObject::as_table).unwrap();
        for (k, formula) in formulas.iter().enumerate() {
            let text = &m.object_by_id(text).unwrap().as_text().unwrap().text;
            assert_eq!(mass_of(&m, table, formula), Some(10 * (k as u32 + 1)), "step {step}: {formula} in {text:?}");
        }
    }
}

fn text_of(m: &Molecule, id: u32) -> String {
    m.object_by_id(id).unwrap().as_text().unwrap().text.clone()
}

fn write(m: &mut Molecule, id: u32, text: &str) {
    if let Some(PageObject::Text(t)) = m.object_by_id_mut(id) {
        t.text = text.into();
    }
}

/// A new name is written in every label, on an arrow or not, and nowhere else, whatever it would read as.
#[test]
fn a_new_name_is_written_in_the_labels_alone() {
    let (mut m, _, arrow, text) = text_over_arrow("{#:1} 3 h, 1 (1 eq), **{#:1}** in THF, {@Georgia:x{#:1}}");
    let note = m.add_text([0.0, 40.0], "from 1\nand {#:1}");
    let caption = m.compounds[0].caption.unwrap();
    let id = m.compounds[0].id;
    for name in ["3h", "2a", "S", "rt", "x_1", "K2CO3"] {
        assert_eq!(edit(&mut m, |m| write(m, caption, &label_of(name))).unwrap(), []);
        let set = label_of(name);
        assert_eq!(
            text_of(&m, text),
            format!("{{#:{set}}} 3 h, 1 (1 eq), **{{#:{set}}}** in THF, {{@Georgia:x}}{{#:{{@Georgia:{set}}}}}")
        );
        assert_eq!(text_of(&m, note), format!("from 1\nand {{#:{set}}}"));
        let written = m.written_reagents(m.object_by_id(arrow).unwrap().as_arrow().unwrap());
        assert!(written.iter().any(|w| w.compound == Some(id)), "{name}: {written:?}");
    }
}

/// A text that a new name makes longer is of its arrow still.
#[test]
fn a_longer_name_leaves_a_text_at_its_arrow() {
    use crate::molecule::TextAlign;
    for align in [TextAlign::Left, TextAlign::Right] {
        let (mut m, _, arrow, text) = text_over_arrow("{#:1}, K2CO3, NaH");
        let x = if align == TextAlign::Left { 5.5 } else { 4.5 };
        if let Some(PageObject::Text(t)) = m.object_by_id_mut(text) {
            (t.align, t.pos[0]) = (align, x);
        }
        let reads = |m: &Molecule| m.written_reagents(m.object_by_id(arrow).unwrap().as_arrow().unwrap()).len();
        assert_eq!(reads(&m), 3);
        let caption = m.compounds[0].caption.unwrap();
        edit(&mut m, |m| write(m, caption, "a-rather-long-name-of-a-compound")).unwrap();
        assert_eq!(reads(&m), 3, "{align:?}");
    }
}

/// Only what is marked, and is the name of a structure, is a label.
#[test]
fn what_is_marked_and_no_name_is_text() {
    let (mut m, _, arrow, text) = text_over_arrow("1, {#:5}, S, {#:1}");
    let reads = |m: &Molecule| {
        let read = m.written_reagents(m.object_by_id(arrow).unwrap().as_arrow().unwrap());
        read.into_iter().map(|w| (w.name, w.compound.is_some())).collect::<Vec<_>>()
    };
    assert_eq!(reads(&m), [("S".into(), false), ("1".into(), true)]);
    assert_eq!(text_of(&saved(&m), text), "1, 5, S, {#:1}");
    edit(&mut m, |m| _ = m.add_text([0.0, 50.0], "x")).unwrap();
    assert_eq!(text_of(&m, text), "1, 5, S, {#:1}");
    // A label in a text keeps the structure, as one that is an atom does; and is the same with no structures at all.
    let source = m.compounds[0].source.clone();
    edit(&mut m, |m| source.iter().for_each(|&a| m.remove_atom(a))).unwrap();
    assert_eq!((m.compounds.len(), reads(&m).len()), (1, 2));
    edit(&mut m, |m| write(m, text, "1, S")).unwrap();
    assert!(m.compounds.is_empty());
    // One that comes into a drawing whose 1 is another, and is no label where it was, is none here.
    let mut other = Molecule::default();
    named(&mut other, "CCN", "1", [0.0, 0.0]);
    let mut lone = Molecule::default();
    let text = lone.add_text([0.0, 0.0], "{#:1}");
    let new = other.insert(&lone, [0.0, 30.0]);
    assert_eq!(text_of(&other, new.objects[&text]), "1");
}

/// What an older drawing has in its texts and labels is what it said: it had no labels.
#[test]
fn an_old_text_that_looks_like_a_label_is_as_it_was() {
    let mut m = Molecule::default();
    m.add_atom("{#:x}".into(), [0.0, 0.0], 0);
    let json = |text: &str| {
        let mut m = m.clone();
        m.add_text([0.0, 5.0], "@@");
        serde_json::to_string(&m).unwrap().replace("@@", &text.replace('\\', "\\\\"))
    };
    for (text, shows) in [
        ("{#:5}", "{#:5}"),
        ("{#:x", "{#:x"),
        ("a_{#:5}b", "a#:5b"),
        ("\\{#:5}", "{#:5}"),
        ("{@Georgia:a{#:5}b", "a{#:5b"),
        ("**{#:5}**\\n{#:", "{#:5}\n{#:"),
    ] {
        let read: Molecule = serde_json::from_str(&json(text).replace("\\\\n", "\\n")).unwrap();
        let said = |m: &Molecule| {
            let t = m.objects[0].as_text().unwrap();
            let lines: Vec<String> = t.lines().iter().map(|l| l.chars().collect()).collect();
            (lines.join("\n"), t.labels().len())
        };
        assert_eq!(said(&read), (shows.to_owned(), 0), "{text}");
        assert_eq!(said(&saved(&read)), (shows.to_owned(), 0), "{text}");
        // And with a structure of that name since.
        let mut read = read;
        named(&mut read, "CCO", "5", [30.0, 0.0]);
        assert_eq!(said(&saved(&read)), (shows.to_owned(), 0), "{text}");
        let shown: String = RichText::parse(&read.atoms[0].element).chars().collect();
        assert_eq!(shown, "{#:x}");
    }
}

/// A copied text is of the structure it was of, called what that is called now.
#[test]
fn a_pasted_label_in_a_text_is_called_what_it_is_called_here() {
    let (mut m, _, arrow, text) = text_over_arrow("{#:1} (1 eq)");
    let part = m.part(&HashSet::new(), &[arrow, text].into());
    let caption = m.compounds[0].caption.unwrap();
    edit(&mut m, |m| write(m, caption, "2a")).unwrap();
    let new = m.insert(&part, [0.0, 30.0]);
    assert_eq!(text_of(&m, new.objects[&text]), "{#:2a} (1 eq)");
    assert_eq!(m.compounds.len(), 1);
}

/// A pasted table goes on by the compounds that came with it.
#[test]
fn values_of_a_pasted_table_go_with_its_compounds() {
    use crate::molecule::reaction_table::{TableState, edit_cell, new_table};
    use crate::reaction::{BlockKind, CellRef, REACTANT_ROWS};
    let row = REACTANT_ROWS.iter().position(|r| *r == "Sample Mass").unwrap();
    let (mut m, _, arrow, text) = text_over_arrow("{#:1} (1.2 eq)");
    let table = new_table(&m, Some(arrow)).unwrap();
    let table = edit_cell(&m, &table, CellRef::new(BlockKind::Reactants, 1, row), "50 mg").unwrap().unwrap();
    let table = m.push_object(PageObject::Table(table));
    let part = m.part(&HashSet::new(), &[arrow, text, table].into());
    // Where 1 is another, and the copy of the compound gets a key of its own.
    let (mut other, _, _, _) = text_over_arrow("{#:1} (3 eq)");
    let source = other.compounds[0].source[2];
    other.atom_by_id_mut(source).unwrap().element = "N".into();
    other.compounds[0].key = m.compounds[0].key.clone();
    let before = other.clone();
    other.compounds[0].source.clear();
    other.compounds[0].snapshot = before.compound_structure(before.compounds[0].id);
    let new = other.insert(&part, [0.0, 30.0]);
    let table = other.object_by_id(new.objects[&table]).unwrap().as_table().unwrap();
    let state = TableState::of(&other, table);
    assert_eq!(state.written[0].formula.as_ref().unwrap().plain(), "C2H6O");
    assert_eq!(state.reactants.last().unwrap().sample_mass, Some(0.05));
}

/// Reading and writing many labels that have no key takes a key for each, and not the whole drawing for each key.
#[test]
fn keys_are_made_of_the_drawing_once() {
    let mut m = Molecule::default();
    put(&mut m, "CCO", [0.0, 0.0]);
    let mut keys = Keys::default();
    let first = keys.make(&m);
    let of = keys.drawing;
    m.atoms[0].pos[0] += 1.0;
    let more: HashSet<String> = (0..1000).map(|_| keys.make(&m)).chain([first]).collect();
    assert_eq!((more.len(), keys.drawing), (1001, of));
    assert!(more.iter().all(|k| is_key(k)));
}
