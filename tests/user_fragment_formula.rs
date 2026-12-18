//! A label naming one of the user's fragments (`fragments/*.json`) has a formula and a weight,
//! as it expands. Formulas are read process-wide, so this is a test binary of its own: setting
//! the fragments here cannot change what the library's unit tests read.

use chembuider_rs::reaction::{MolecularFormula, fragment_groups, set_formula_groups};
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

fn read(label: &str) -> (String, Option<String>) {
    let formula = MolecularFormula::of(&methyl(label));
    (formula.plain(), formula.weight().map(|w| format!("{w:.2}")))
}

#[test]
fn a_label_naming_a_user_fragment_has_a_formula_and_a_weight() {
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
