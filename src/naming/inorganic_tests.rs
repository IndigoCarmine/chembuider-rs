//! Compositional names of inorganic compounds (Red Book, IUPAC 2005): elements, binary
//! compounds and table salts, drawn as ions or with the metal bonded to the anion.
//!
//! Reference names are Wikipedia's (en); where they differ, the Red Book's is expected:
//!
//! - "hydrogencarbonate" in one word (IR-8.4, IR-8.5), not "hydrogen carbonate";
//! - every proportion by a multiplying prefix, "calcium dichloride" (IR-5.2, IR-5.4.2.1), not
//!   "calcium chloride" (an alternative name);
//! - oxoanions multiplied with "bis", "tris": "tricalcium bis(phosphate)" (IR-5.4.2.1).

use super::{NameResult, iupac_name};
use crate::molecule::smiles::parser::parse;
use crate::molecule::{BondOrder, Molecule};

fn name_of(smiles: &str) -> NameResult {
    iupac_name(&parse(smiles).0)
}

fn check_names(cases: &[(&str, &str)]) {
    let failures: Vec<String> = cases
        .iter()
        .filter_map(|(smiles, expected)| match name_of(smiles) {
            NameResult::Ok(name) if name == *expected => None,
            other => Some(format!("{smiles}: expected {expected:?}, got {other:?}")),
        })
        .collect();
    assert!(failures.is_empty(), "{} of {} names wrong:\n{}", failures.len(), cases.len(), failures.join("\n"));
}

fn check_refused(cases: &[(&str, &str)]) {
    let failures: Vec<String> = cases
        .iter()
        .filter_map(|(smiles, reason)| match name_of(smiles) {
            NameResult::Unsupported(r) if r.contains(reason) => None,
            other => Some(format!("{smiles}: expected a refusal with {reason:?}, got {other:?}")),
        })
        .collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Elements (IR-3.4.3, IR-5.2): "trioxygen"; one atom the bare name.
#[test]
fn elements() {
    check_names(&[
        // Wikipedia: "ozone"; systematic "trioxygen" (IR-1.5.3.2). Charged and ring forms are
        // both O3.
        ("O=[O+][O-]", "trioxygen"),
        ("O1OO1", "trioxygen"),
        ("O=O", "dioxygen"),
        ("N#N", "dinitrogen"),
        ("ClCl", "dichlorine"),
        ("BrBr", "dibromine"),
        ("[H][H]", "dihydrogen"),
        ("S1SSSSSSS1", "octasulfur"), // IR-5.2
        ("P12P3P1P23", "tetraphosphorus"),
        ("[Ar]", "argon"),
        ("[Na]", "sodium"),
        ("[Fe]", "iron"),
        ("[Hg]", "mercury"),
        ("[Al]", "aluminium"),
        ("[Cs]", "caesium"),
        ("[Og]", "oganesson"),
    ]);
}

/// Every element has its English name (IR-3, Table I), spelt as IUPAC does.
#[test]
fn every_element_is_named() {
    use crate::molecule::elements::symbol;
    for z in 1..=118 {
        let s = symbol(z).unwrap();
        assert!(!super::inorganic::element_name(s).unwrap().is_empty(), "{s}");
    }
    assert_eq!(super::inorganic::element_name("S"), Some("sulfur"));
    assert_eq!(super::inorganic::element_name("Ds"), Some("darmstadtium"));
    assert_eq!(super::inorganic::element_name("Ph"), None);
}

/// Salts drawn as separate ions (IR-5.4).
#[test]
fn salts_of_separate_ions() {
    check_names(&[
        ("[Na+].[Cl-]", "sodium chloride"),  // Wikipedia; Red Book IR-1.5.3.2, Example 2
        ("[K+].[Br-]", "potassium bromide"), // Wikipedia
        ("[Na+].[H-]", "sodium hydride"),    // Wikipedia
        // Wikipedia: "calcium chloride" (see the module notes).
        ("[Ca+2].[Cl-].[Cl-]", "calcium dichloride"),
        ("[Cl-].[Mg+2].[Cl-]", "magnesium dichloride"),
        ("[Li+].[F-]", "lithium fluoride"),
        ("[Cs+].[I-]", "caesium iodide"),
        ("[Na+].[Na+].[O-2]", "disodium oxide"),
        ("[Al+3].[Al+3].[O-2].[O-2].[O-2]", "dialuminium trioxide"),
        ("[Na+].[Na+].[S-2]", "disodium sulfide"),
        ("[Mg+2].[Mg+2].[Mg+2].[N-3].[N-3]", "trimagnesium dinitride"),
        ("[Ca+2].[Ca+2].[Ca+2].[P-3].[P-3]", "tricalcium diphosphide"), // IR-5.2, Example 10
        ("[Zn+2].[Cl-].[Cl-]", "zinc dichloride"),
        ("[NH4+].[Cl-]", "ammonium chloride"), // IR-1.5.3.2, Example 7
        ("[Ba+2].[O-][O-]", "barium peroxide"),
        ("[Na+].[N-]=[N+]=[N-]", "sodium azide"),
        ("[Na+].[OH-]", "sodium hydroxide"),
        ("[Ca+2].[OH-].[OH-]", "calcium dihydroxide"),
        ("[Na+].[C-]#N", "sodium cyanide"), // IR-1.5.3.2, Example 6
        // An organic anion is named by the substitutive engine (P-65.6.2.1).
        ("[Na+].CC([O-])=O", "sodium acetate"),
        ("[Ca+2].CC([O-])=O.CC([O-])=O", "calcium diacetate"),
        // Two formula units drawn: one name.
        ("[Na+].[Cl-].[Na+].[Cl-]", "sodium chloride"),
        // A neutral compound beside the salt keeps its own name.
        ("CCO.[Na+].[Cl-]", "ethanol; sodium chloride"),
    ]);
}

/// Several cations are cited in alphabetical order (IR-5.4.1).
#[test]
fn several_cations() {
    check_names(&[
        ("[K+].[Na+].[O-]S([O-])(=O)=O", "potassium sodium sulfate"),
        ("[Na+].[K+].[O-]S(=O)(=O)[O-]", "potassium sodium sulfate"),
        ("[K+].[Mg+2].[Cl-].[Cl-].[Cl-]", "magnesium potassium trichloride"), // IR-5.4.2.1, Ex. 4
        (
            "[K+].[Al+3].[O-]S([O-])(=O)=O.[O-]S([O-])(=O)=O",
            "aluminium potassium bis(sulfate)", // IR-5.5, Ex. 11 (KAl(SO4)2 of the hydrate)
        ),
        ("[NH4+].[Na+].OP([O-])([O-])=O", "ammonium sodium hydrogenphosphate"), // IR-5.4.1, Ex. 7
    ]);
}

/// Oxoanions (Table IR-8.1, IR-8.5), wherever the charges are drawn.
#[test]
fn oxoanions() {
    check_names(&[
        ("[Na+].[Na+].[O-]C([O-])=O", "disodium carbonate"),
        // Wikipedia: "sodium hydrogen carbonate" (see the module notes).
        ("[Na+].OC([O-])=O", "sodium hydrogencarbonate"),
        ("[Ca+2].OC([O-])=O.OC([O-])=O", "calcium bis(hydrogencarbonate)"), // IR-5.4.2.1, Ex. 11
        ("[Na+].[O-][N+]([O-])=O", "sodium nitrate"),
        ("[Na+].[O-]N(=O)=O", "sodium nitrate"),
        // "bis": "dinitrate" would be ambiguous with dinitrate(N–N)(2−) (IR-5.4.2.1).
        ("[Ca+2].[O-][N+]([O-])=O.[O-][N+]([O-])=O", "calcium bis(nitrate)"),
        ("[Na+].[O-]N=O", "sodium nitrite"),
        ("[Na+].[Na+].[O-]S([O-])(=O)=O", "disodium sulfate"),
        ("[Na+].[Na+].[O-][S+2]([O-])([O-])[O-]", "disodium sulfate"),
        ("[Na+].OS([O-])(=O)=O", "sodium hydrogensulfate"),
        ("[Na+].[Na+].[O-]S([O-])=O", "disodium sulfite"),
        ("[Na+].OS([O-])=O", "sodium hydrogensulfite"),
        ("[Na+].[Na+].[Na+].[O-]P([O-])([O-])=O", "trisodium phosphate"),
        (
            "[Ca+2].[Ca+2].[Ca+2].[O-]P([O-])([O-])=O.[O-]P([O-])([O-])=O",
            "tricalcium bis(phosphate)", // IR-5.4.2.1, Example 9
        ),
        ("[Na+].[Na+].OP([O-])([O-])=O", "disodium hydrogenphosphate"),
        ("[K+].OP(O)([O-])=O", "potassium dihydrogenphosphate"),
        ("[K+].[O-]Cl(=O)(=O)=O", "potassium perchlorate"),
        ("[K+].[O-]Cl(=O)=O", "potassium chlorate"),
        ("[Na+].[O-]Cl=O", "sodium chlorite"),
        ("[Na+].[O-]Cl", "sodium hypochlorite"),
        ("[K+].[O-]Br(=O)=O", "potassium bromate"),
        ("[K+].[O-]I(=O)=O", "potassium iodate"),
        ("[K+].[O-]I(=O)(=O)=O", "potassium periodate"),
        ("[Na+].[Na+].[O-][Se]([O-])(=O)=O", "disodium selenate"),
    ]);
}

/// A salt drawn with bonds ("Na–Cl") is named as the salt (IR-5.2); a metal bonded to an
/// organic structure is refused.
#[test]
fn salts_drawn_with_bonds() {
    check_names(&[
        ("[Na]Cl", "sodium chloride"),
        ("[K]Br", "potassium bromide"),
        ("[Na][H]", "sodium hydride"),
        ("Cl[Ca]Cl", "calcium dichloride"),
        ("[Na]O[Na]", "disodium oxide"),
        ("[Na]O", "sodium hydroxide"),
        ("[Na]OC(O)=O", "sodium hydrogencarbonate"),
        ("[Na]OS(=O)(=O)O[K]", "potassium sodium sulfate"),
        ("[Na]C#N", "sodium cyanide"),
    ]);
    check_refused(&[
        ("CC(=O)O[Na]", "draw a salt as separate ions"),
        ("C[Li]", "draw a salt as separate ions"),
        ("C[Mg]Br", "draw a salt as separate ions"),
        ("Cl[Na]Cl", "bonds"),
        ("[Na]=O", "bonds"),
        ("[Na][Na]", "bonds"),
    ]);
}

/// A bonded salt is named on its own in drawing order; only charged structures are pooled into
/// one salt, so no undrawn double salt is named.
#[test]
fn bonded_salts_are_named_one_by_one() {
    check_names(&[
        ("Cl[Ca]Cl.[Na]Cl", "calcium dichloride; sodium chloride"),
        ("Cl[Mg]Cl.[K]Cl", "magnesium dichloride; potassium chloride"),
        ("[Na]Br.[K]Br", "sodium bromide; potassium bromide"),
        ("[Na]Cl.[K]Cl", "sodium chloride; potassium chloride"),
        ("[Na]OS(=O)(=O)O[Na].[K]OS(=O)(=O)O[K]", "disodium sulfate; dipotassium sulfate"),
        // A bonded salt beside a salt drawn as ions: each its own name, in drawing order.
        ("Cl[Ca]Cl.[Na+].[Cl-]", "calcium dichloride; sodium chloride"),
        ("[Na+].[Cl-].Cl[Ca]Cl", "sodium chloride; calcium dichloride"),
        ("[Na]Cl.[K+].[Br-]", "sodium chloride; potassium bromide"),
        ("[Na]O[Na].[Na]Cl", "disodium oxide; sodium chloride"),
        ("[Na]Cl.[Na+].CC([O-])=O", "sodium chloride; sodium acetate"),
        // A charged structure with a bonded metal is one ion of the salt drawn as ions.
        ("[Na]OS(=O)(=O)[O-].[Na+]", "disodium sulfate"),
    ]);
    // The ions drawn on their own are still one salt.
    check_names(&[
        ("[K+].[Mg+2].[Cl-].[Cl-].[Cl-]", "magnesium potassium trichloride"),
        ("[Na+].[K+].[O-]S(=O)(=O)[O-]", "potassium sodium sulfate"),
        ("CCO.[Na+].[Cl-]", "ethanol; sodium chloride"),
    ]);
}

/// A drawing whose hydrogen was drawn as an atom on the ion, or whose ion is an abbreviation.
#[test]
fn drawn_hydrogens_and_labels() {
    // Na+ and a hydride drawn as a lone "H" atom carrying the charge.
    let mut m = Molecule::default();
    m.add_atom("Na".into(), [0.0, 0.0], 1);
    m.add_atom("H".into(), [1.5, 0.0], -1);
    assert_eq!(iupac_name(&m), NameResult::Ok("sodium hydride".into()));
    // Na–OH with the hydroxide drawn as an "OH" label.
    let mut m = Molecule::default();
    let na = m.add_atom("Na".into(), [0.0, 0.0], 0);
    let oh = m.add_atom("OH".into(), [1.5, 0.0], 0);
    m.add_bond(na, oh, BondOrder::Single);
    assert_eq!(iupac_name(&m), NameResult::Ok("sodium hydroxide".into()));
}

/// What the namer cannot name safely is refused with the reason.
#[test]
fn refusals() {
    check_refused(&[
        // Charges that do not balance.
        ("[Na+].[Cl-].[Cl-]", "charges do not balance"),
        ("[Ca+2].[Cl-]", "charges do not balance"),
        ("[Cl-]", "charges do not balance"),
        ("[Na+].[O-]S([O-])(=O)=O", "charges do not balance"),
        // Transition-metal salts need an oxidation or charge number: iron(II) or iron(III)?
        ("[Fe+2].[Cl-].[Cl-]", "oxidation number"),
        ("[Cu+].[Cl-]", "oxidation number"),
        ("Cl[Fe](Cl)Cl", "oxidation number"),
        ("[Sn+2].[Cl-].[Cl-]", "oxidation number"),
        // Silver and gallium have one common charge, but are outside the supported set.
        ("[Ag+].[Cl-]", "not in the supported fixed-charge set"),
        ("[Ga+3].[Cl-].[Cl-].[Cl-]", "not in the supported fixed-charge set"),
        ("[Fe+2].[Cl-].[Cl-]", "not in the supported fixed-charge set"),
        // Coordination compounds: K4[Fe(CN)6], [Cu(NH3)4]2+.
        ("[K+].[K+].[K+].[K+].N#C[Fe-4](C#N)(C#N)(C#N)(C#N)C#N", "coordination"),
        ("N[Cu+2](N)(N)N.[O-]S([O-])(=O)=O", "coordination"),
        // A charge the metal does not take.
        ("[Na+2].[O-2]", "charge"),
        ("[Ca+].[Cl-]", "charge"),
        // Ions outside the tables, and more than one kind of anion.
        ("[Na+].[NH2-]", "not in the table"),
        ("[Na+].[O-]P([O-])(=O)P([O-])([O-])=O.[Na+].[Na+].[Na+]", "not in the table"),
        ("[Na+].[Na+].[Cl-].[Br-]", "more than one kind of anion"),
        ("[H+].[Cl-]", "hydron"),
        // Molecular compounds other than elements: hydrides, oxoacids, binary compounds of
        // nonmetals (their names need the element order of Table VI).
        ("O", "no carbon"),
        ("N", "no carbon"),
        ("Cl", "no carbon"),
        ("OO", "no carbon"),
        ("OS(O)(=O)=O", "no carbon"),
        ("FS(F)(F)(F)(F)F", "no carbon"),
        // A lone neutral hydrogen atom is H2 by its valence; H–H is drawn for dihydrogen.
        ("[H]", "hydrogen"),
    ]);
}

/// Multiplying prefixes are spelt up to 9999; a larger count is refused.
#[test]
fn counts_beyond_the_numerals_are_refused() {
    let ring = |n: usize| format!("S1{}S1", "S".repeat(n - 2));
    assert_eq!(name_of(&ring(9999)), NameResult::Ok("nonanonacontanonactanonaliasulfur".into()));
    match name_of(&ring(12000)) {
        NameResult::Unsupported(r) => assert!(r.contains("9999"), "{r}"),
        other => panic!("expected a refusal, got {other:?}"),
    }
}
