//! A label naming one of the user's fragments (`fragments/*.json`) has a formula and a weight,
//! as it expands. Formulas are read process-wide, so this is a test binary of its own: setting
//! the fragments here cannot change what the library's unit tests read.

use chembuider_rs::config::{FragAtomDef, FragBondDef, FragmentDef};
use chembuider_rs::reaction::{
    FormulaGroup, MolecularFormula, fragment_groups, fragment_groups_with, set_formula_groups,
};
use chembuider_rs::{BondOrder, Config, Molecule};

/// Methoxymethyl, `CH2-O-CH3`, attached by its CH2: no built-in fragment.
const MOM: &str = r#"{
  "name": "MOM",
  "atoms": [
    { "element": "C", "pos": [0.0, 0.0] },
    { "element": "O", "pos": [1.5, 0.0] },
    { "element": "C", "pos": [2.25, 1.3] }
  ],
  "bonds": [
    { "begin": 0, "end": 1, "order": "Single" },
    { "begin": 1, "end": 2, "order": "Single" }
  ],
  "attach_idx": 0
}"#;

/// A carbon carrying the label `label`: `CH3-<label>`.
fn methyl(label: &str) -> Molecule {
    let mut m = Molecule::default();
    let c = m.add_atom("C".into(), [0.0, 0.0], 0);
    let x = m.add_atom(label.into(), [1.5, 0.0], 0);
    m.add_bond(c, x, BondOrder::Single);
    m
}

/// The groups are the process's: one test at a time.
static GROUPS: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn read(label: &str) -> (String, Option<String>) {
    let formula = MolecularFormula::of(&methyl(label));
    (formula.plain(), formula.weight().map(|w| format!("{w:.2}")))
}

#[test]
fn a_label_naming_a_user_fragment_has_a_formula_and_a_weight() {
    let _turn = GROUPS.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!("chembuilder-user-fragment-formula-{}", std::process::id()));
    let fragments = dir.join(chembuider_rs::config::FRAGMENTS_DIR_NAME);
    std::fs::create_dir_all(&fragments).unwrap();
    std::fs::write(fragments.join("MOM.json"), MOM).unwrap();
    let config = Config::load_from(&dir);
    std::fs::remove_dir_all(&dir).unwrap();

    // Expand knows it.
    assert!(chembuider_rs::label_chain::resolve_label(&config, "MOM").is_some());
    let phenyl = read("Ph");
    // Until the app registers the config's fragments, only the built-in ones are read.
    assert_eq!(read("MOM").1, None);

    set_formula_groups(fragment_groups(&config.fragments));

    // CH3-CH2-O-CH3.
    assert_eq!(read("MOM"), ("C3H8O".to_string(), Some("60.10".to_string())));
    // Inside a formula too.
    let label = MolecularFormula::of(&{
        let mut m = Molecule::default();
        m.add_atom("Zn(MOM)2".into(), [0.0, 0.0], 0);
        m
    });
    assert_eq!(label.plain(), "C4H10O2Zn");
    // The built-in fragments read as before.
    assert_eq!(read("Ph"), phenyl);
    assert_eq!(phenyl, ("C7H8".to_string(), Some("92.14".to_string())));
}

/// A fragment named `name`: these atoms on a carbon that the bond goes to.
fn fragment(name: &str, atoms: &[&str]) -> FragmentDef {
    let atom = |(i, element): (usize, &&str)| FragAtomDef {
        element: element.to_string(),
        pos: [1.5 * i as f32, 0.0],
        charge: 0,
    };
    FragmentDef {
        name: name.to_string(),
        atoms: std::iter::once(&"C").chain(atoms).enumerate().map(atom).collect(),
        bonds: (1..=atoms.len()).map(|end| FragBondDef { begin: 0, end, order: BondOrder::Single }).collect(),
        attach_idx: 0,
        next_attach_idx: None,
    }
}

/// `label` on a methyl as a formula, and the same once every label in it is expanded that can be.
fn label_and_drawn(config: &Config, label: &str) -> [(String, Option<String>); 2] {
    let as_text = |m: &Molecule| {
        let f = MolecularFormula::of(m);
        (f.plain(), f.weight().map(|w| format!("{w:.2}")))
    };
    let mut m = methyl(label);
    let labelled = as_text(&m);
    // Three deep is as far as the fragments below go.
    for _ in 0..3 {
        for id in m.atoms.iter().map(|a| a.id).collect::<Vec<_>>() {
            let label = m.atom_by_id(id).unwrap().element.clone();
            let Some(frag) = config.resolve_fragment(&label).filter(|f| f.atoms.len() > 1) else { continue };
            m.atom_by_id_mut(id).unwrap().element = frag.atoms[frag.attach_idx].element.clone();
            let ids: Vec<u32> = (0..frag.atoms.len())
                .map(|i| if i == frag.attach_idx { id } else { m.add_atom(frag.atoms[i].element.clone(), [0.0; 2], 0) })
                .collect();
            for bond in &frag.bonds {
                m.add_bond(ids[bond.begin], ids[bond.end], bond.order.clone());
            }
        }
    }
    [labelled, as_text(&m)]
}

/// A user's fragment counts as what it expands into, down to the labels in it, whatever its name
/// looks like; one with something unknown in it has no weight, and is not read as elements either.
#[test]
fn a_user_fragment_counts_as_it_expands() {
    let _turn = GROUPS.lock().unwrap_or_else(|e| e.into_inner());
    let mut config = Config::embedded();
    config.fragments.extend([
        // Labels in it, and a fragment with labels in a fragment.
        fragment("Dend", &["TDP", "OMe"]),
        fragment("Outer", &["Dend", "Dend", "OC_{12}H_{25}"]),
        // Named like elements, with others inside; beginning with a digit; with brackets.
        fragment("BOC", &["O", "OtBu"]),
        fragment("4-FC6H4", &["F"]),
        fragment("CH(CF3)2", &["CF3", "CF3"]),
        fragment("my group", &["Cl"]),
        fragment("NBS", &["Br"]),
        // Something in it is not known.
        fragment("Linker", &["R"]),
        fragment("CO", &["X"]),
        // One in the other, and one in itself.
        fragment("Aa", &["Bb"]),
        fragment("Bb", &["Aa"]),
        fragment("Self", &["Self"]),
        fragment("Ts", &["Ts"]),
        // More atoms than can be counted.
        fragment("Huge", &[&format!("Pd(OAc)_{{{}}}", usize::MAX / 2), "Dend"]),
    ]);
    set_formula_groups(fragment_groups(&config.fragments));

    for (label, formula, weight) in [
        ("TDP", "C43H80O3", "645.11"),
        ("Dend", "C45H84O4", "689.16"),
        ("BOC", "C6H14O2", "118.18"),
        ("4-FC6H4", "C2H5F", "48.06"),
        ("CH(CF3)2", "C4H4F6", "166.06"),
        ("my group", "C2H5Cl", "64.51"),
        ("NBS", "C2H5Br", "108.97"),
    ] {
        let [labelled, drawn] = label_and_drawn(&config, label);
        assert_eq!(labelled, drawn, "{label}");
        assert_eq!(labelled, (formula.to_string(), Some(weight.to_string())), "{label}");
    }
    let [labelled, drawn] = label_and_drawn(&config, "Outer");
    assert_eq!(labelled, drawn);
    assert!(labelled.1.is_some(), "{labelled:?}");

    for label in ["Linker", "CO", "Aa", "Bb", "Self", "Ts", "Huge"] {
        assert_eq!(read(label).1, None, "{label}: {:?}", read(label));
    }
    assert_eq!(read("Linker").0, "C2H5R");
    assert_eq!(read("Zn(Linker)2").1, None);

    // In a longer formula a name that spells elements is the elements: this
    // `CO` is only that where it stands alone.
    assert_eq!(read("CH2COOH"), ("C3H6O2".to_string(), Some("74.08".to_string())));
    // A ligand of the app's own, in a fragment.
    let ligand = FormulaGroup::written("dppf", &[], "C34H28FeP2").unwrap();
    config.fragments.push(fragment("Cat", &["Pd(dppf)Cl"]));
    let mut groups = vec![ligand];
    groups.extend(fragment_groups_with(&config.fragments, &groups));
    set_formula_groups(groups);
    assert_eq!(read("Cat").0, "C36H33ClFeP2Pd");
    assert!(read("Cat").1.is_some());
}
