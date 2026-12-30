//! Fused ring systems. "BB": an example of the IUPAC 2013 recommendations (Blue Book), whose
//! preferred name is the expected one.

use super::{NameKind, NameResult, iupac_alternatives, iupac_name};
use crate::molecule::smiles::parser::parse;

fn check(cases: &[(&str, &str)]) {
    let wrong: Vec<String> = cases
        .iter()
        .filter_map(|&(smiles, expected)| match iupac_name(&parse(smiles).0) {
            NameResult::Ok(n) if n == expected => None,
            other => Some(format!("{smiles}: {other:?}, not {expected:?}")),
        })
        .collect();
    assert!(wrong.is_empty(), "{} of {} wrong:\n{}", wrong.len(), cases.len(), wrong.join("\n"));
}

fn check_refused(cases: &[(&str, &str)]) {
    for (smiles, reason) in cases {
        match iupac_name(&parse(smiles).0) {
            NameResult::Unsupported(r) => assert!(r.contains(reason), "{smiles}: {r:?} lacks {reason:?}"),
            other => panic!("{smiles}: expected a refusal ({reason}), got {other:?}"),
        }
    }
}

#[test]
fn mancude_systems() {
    check(&[
        ("C1=CC=C2C=CC=CC2=C1", "naphthalene"),
        ("C1=CC=C2C=C3C=CC=CC3=CC2=C1", "anthracene"),
        ("C1=CC=C2C(=C1)C=CC1=CC=CC=C21", "phenanthrene"),
        ("C1C=CC2=CC=CC=C12", "1H-indene"),
        ("C1C2=CC=CC=C2C2=CC=CC=C12", "9H-fluorene"),
        ("C1=CC=C2C=CC=C2C=C1", "azulene"),
        ("C1=CC2=CC=CC3=CC=CC1=C23", "acenaphthylene"),
        ("C1=CC2=C3C(=C1)C=CC1=CC=CC(=C31)C=C2", "pyrene"),
        ("N1C=CC2=CC=CC=C12", "1H-indole"),
        ("C1C=NC2=CC=CC=C12", "3H-indole"),
        ("N1C=C2C=CC=CC2=C1", "2H-isoindole"),
        ("C1=CC=C2N=CC=CC2=C1", "quinoline"),
        ("C1=CC=C2C=NC=CC2=C1", "isoquinoline"),
        ("N1C2=CC=CC=C2C2=CC=CC=C12", "9H-carbazole"),
        ("C1=CC=C2C=C3C=CC=CC3=NC2=C1", "acridine"),
        ("N1C=NC2=NC=NC=C12", "7H-purine"),
        ("N1C=NC2=CN=CN=C12", "9H-purine"),
        ("O1C=CC2=CC=CC=C12", "1-benzofuran"),
        ("C1=COC2=CC=CC=C2C1", "4H-1-benzopyran"),
        ("C1C=CC2=CC=CC=C2O1", "2H-1-benzopyran"),
        ("C1C2=CC=CC=C2OC2=CC=CC=C12", "9H-xanthene"),
        ("N1C2=CC=CC=C2SC2=CC=CC=C12", "10H-phenothiazine"),
        ("O1C2=CC=CC=C2C2=CC=CC=C12", "dibenzo[b,d]furan"),
        ("N1C=NC2=CC=CC=C12", "1H-1,3-benzimidazole"),
        ("C1OC2=CC=CC=C2O1", "2H-1,3-benzodioxole"),
    ]);
}

#[test]
fn substituents_and_suffixes() {
    check(&[
        ("CC1=CC=CC2=CC=CC=C12", "1-methylnaphthalene"),
        ("[O-][N+](=O)C1=CC2=CC=CC=C2C=C1", "2-nitronaphthalene"), // BB
        ("COC1=CC2=CC=CC=C2C=C1", "2-methoxynaphthalene"),         // BB
        ("CC1=CC=C([N+]([O-])=O)C2=CC=CC=C12", "1-methyl-4-nitronaphthalene"), // BB
        ("OC1=CC=CC2=CC=CC=C12", "naphthalen-1-ol"),               // BB
        ("OC1=C2C=CC=CC2=CC2=CC=CC=C12", "anthracen-9-ol"),        // BB
        ("OC1=CC=CC2=CC=CN=C12", "quinolin-8-ol"),                 // BB
        ("NC1=CC=NC2=CC=CC=C12", "quinolin-4-amine"),              // BB
        ("NC1=CCC2=CC=CC=C12", "1H-inden-3-amine"),                // BB
        ("CC1=CCC2=CC=CC=C12", "3-methyl-1H-indene"),              // BB
        ("OC(=O)C1=CC2=CC=CC=C2C=C1", "naphthalene-2-carboxylic acid"), // BB
        ("OC(=O)C1=CC2=CC=CC=C2N1", "1H-indole-2-carboxylic acid"), // BB
        ("OC(=O)C1=CC(=CC2=C(Cl)C(Cl)=CC=C12)C(O)=O", "5,6-dichloronaphthalene-1,3-dicarboxylic acid"),
        ("CCN1C2=CC=CC=C2C2=CC=CC=C12", "9-ethyl-9H-carbazole"),
        ("CN1C=NC2=CC=CC=C12", "1-methyl-1H-1,3-benzimidazole"),
        ("NC1=NC=NC2=C1NC=N2", "7H-purin-6-amine"),
        ("OC(=O)CC1=CC2=CC=CC=C2C=C1", "(naphthalen-2-yl)acetic acid"), // BB
        ("C(C1=CC2=CC=CC=C2C=C1)C1=CC=CC=N1", "2-[(naphthalen-2-yl)methyl]pyridine"), // BB
        ("C1=CC=CC=C1C1=CC2=CC=CC=C2C=C1", "2-phenylnaphthalene"),      // BB
        ("OC(=O)CN1C=CC2=CC=CC=C12", "(1H-indol-1-yl)acetic acid"),     // BB
        ("CC1=C(C)C2=CN(CC(O)=O)C=C2C=C1", "(4,5-dimethyl-2H-isoindol-2-yl)acetic acid"),
        ("*C1=CC2=CC=CC=C2C=C1", "naphthalen-2-yl"), // BB
        ("CCOC(=O)C1=CC2=CC=CC=C2C=C1", "ethyl naphthalene-2-carboxylate"),
        ("OCC1=C2C=CC=CC2=CC2=CC=CC=C12", "(anthracen-9-yl)methanol"),
    ]);
}

#[test]
fn hydro_prefixes_and_indicated_hydrogen() {
    check(&[
        ("C1CC=CC2=CC=CC=C12", "1,2-dihydronaphthalene"),       // BB
        ("C1C=CCC2=CC=CC=C12", "1,4-dihydronaphthalene"),       // BB
        ("C1CCCC2=CC=CC=C12", "1,2,3,4-tetrahydronaphthalene"), // BB
        ("C1CCC2CCCCC2C1", "decahydronaphthalene"),             // BB
        ("C1CCC2CC3CCCCC3CC2C1", "tetradecahydroanthracene"),   // BB
        ("C1CCC2=CC=CC=C2C=C1", "6,7-dihydro-5H-benzo[7]annulene"),
        ("C1CC2=CC=CC=C2C1", "2,3-dihydro-1H-indene"), // BB
        ("C1C=CC=C2C1C=CC2", "3a,4-dihydro-1H-indene"),
        ("C1CC2CCCCC2C1", "octahydro-1H-indene"),
        ("C1CC2=CC=CC=C2N1", "2,3-dihydro-1H-indole"),        // BB
        ("C1NCC2=CC=CC=C12", "2,3-dihydro-1H-isoindole"),     // BB
        ("C1CC2=CC=CC=C2OC1", "3,4-dihydro-2H-1-benzopyran"), // BB
        ("C1CCC2=C(C1)C1=CC=CC=C1N2", "2,3,4,9-tetrahydro-1H-carbazole"),
        ("FC1=CC2=C(CCCC2)C=C1", "6-fluoro-1,2,3,4-tetrahydronaphthalene"), // BB
        ("CC1=CC=CC2=C1C=CCC2", "5-methyl-1,2-dihydronaphthalene"),         // BB
        ("BrC12C=CC=CC1C=CC=C2", "4a-bromo-4a,8a-dihydronaphthalene"),      // BB
        ("BrC12C=CC=CC1(Cl)C=CC=C2", "4a-bromo-8a-chloro-4a,8a-dihydronaphthalene"), // BB
        ("BrC1=C(Br)C(Br)=C(Br)C2=C1CCCC2", "5,6,7,8-tetrabromo-1,2,3,4-tetrahydronaphthalene"), // BB
        ("NC1CCCC2=CC=CC=C12", "1,2,3,4-tetrahydronaphthalen-1-amine"),     // BB
        ("NC1=CC2=C(CCCC2)C=C1", "5,6,7,8-tetrahydronaphthalen-2-amine"),   // BB
        ("OC1=CC2=C(CCCC2)C=C1", "5,6,7,8-tetrahydronaphthalen-2-ol"),      // BB
        ("OC1=CCCC2=CC=CC=C12", "3,4-dihydronaphthalen-1-ol"),              // BB
        ("*C1=CCCC2=CC=CC=C12", "3,4-dihydronaphthalen-1-yl"),              // BB
        ("*C1CC2=CC=CC=C2C1", "2,3-dihydro-1H-inden-2-yl"),                 // BB
        ("*C1CC2=CC=CC=C2N1", "2,3-dihydro-1H-indol-2-yl"),                 // BB
        ("*N1CC2=CC=CC=C2C1", "1,3-dihydro-2H-isoindol-2-yl"),              // BB
        ("*C1=CC2=CC=CC=C2CN1", "1,2-dihydroisoquinolin-3-yl"),             // BB
        ("C1C2=CC=CC=C2C(=C)C2=CC=CC=C12", "9-methylidene-9,10-dihydroanthracene"),
        ("CC1CCC2=CC=CC=C2N1", "2-methyl-1,2,3,4-tetrahydroquinoline"),
    ]);
}

#[test]
fn ketones_and_added_hydrogen() {
    check(&[
        ("O=C1CC=CC2=CC=CC=C12", "naphthalen-1(2H)-one"),                  // BB
        ("O=C1C=CCC2=CC=CC=C12", "naphthalen-1(4H)-one"),                  // BB
        ("O=C1CCCC2=CC=CC=C12", "3,4-dihydronaphthalen-1(2H)-one"),        // BB
        ("O=C1C=CC2CCCCC2=C1", "5,6,7,8-tetrahydronaphthalen-2(4aH)-one"), // BB
        ("O=C1C=CC(=O)C2=CC=CC=C12", "naphthalene-1,4-dione"),             // BB
        ("O=C1C=CC2=CC=CC=C2C1=O", "naphthalene-1,2-dione"),               // BB
        ("O=C1CCC(=O)C2=CC=CC=C12", "2,3-dihydronaphthalene-1,4-dione"),   // BB
        ("O=C1C2=CC=CC=C2C(=O)C2=CC=CC=C12", "anthracene-9,10-dione"),     // BB
        ("O=C1CC=CC2=C1C(=O)C1=CC=CC=C1C2=O", "anthracene-1,9,10(2H)-trione"), // BB
        ("O=C1CC2=CC=CC=C2C2=CC=CC=C12", "phenanthren-9(10H)-one"),
        ("O=C1C=CC2=CC=CC=C12", "1H-inden-1-one"),            // BB
        ("O=C1C=CC2=CC=CC2=C1", "5H-inden-5-one"),            // BB
        ("O=C1CCC2=CC=CC=C12", "2,3-dihydro-1H-inden-1-one"), // BB
        ("O=C1CC2=CC=CC=C2C1", "1,3-dihydro-2H-inden-2-one"),
        ("O=C1C(=O)C2=CC=CC=C2C1=O", "1H-indene-1,2,3-trione"), // BB
        ("O=C1CCC2C1=CC=CC2=O", "3,3a-dihydro-1H-indene-1,4(2H)-dione"), // BB
        ("O=C1C2=CC=CC=C2C2=CC=CC=C12", "9H-fluoren-9-one"),
        ("O=C1C=CC2=CC=CC=C2N1", "quinolin-2(1H)-one"),       // BB
        ("O=C1NC=CC2=CC=CC=C12", "isoquinolin-1(2H)-one"),    // BB
        ("O=C1C=CC(=O)C2=NC=CC=C12", "quinoline-5,8-dione"),  // BB
        ("O=C1CNC2=CC=CC=C12", "1,2-dihydro-3H-indol-3-one"), // BB
        ("O=C1CC2=CC=CC=C2N1", "1,3-dihydro-2H-indol-2-one"),
        ("O=C1NC2=CC=CC=C2C1=O", "1H-indole-2,3-dione"),
        ("O=C1NC(=O)C2=CC=CC=C12", "1H-isoindole-1,3(2H)-dione"),
        ("O=C1OC(=O)C2=CC=CC=C12", "2-benzofuran-1,3-dione"), // BB
        ("O=C1OCC2=CC=CC=C12", "2-benzofuran-1(3H)-one"),
        ("O=C1C=COC2=CC=CC=C12", "4H-1-benzopyran-4-one"),
        ("O=C1C=CC2=CC=CC=C2O1", "2H-1-benzopyran-2-one"),
        ("O=C1C=CC=C2OC=CC=C12", "5H-1-benzopyran-5-one"),
        ("O=C1C=CC2=CC=COC2=C1", "7H-1-benzopyran-7-one"), // BB
        ("O=C1C2=CC=CC=C2NC2=CC=CC=C12", "acridin-9(10H)-one"),
        ("CN1C=NC2=C1C(=O)N(C)C(=O)N2C", "1,3,7-trimethyl-3,7-dihydro-1H-purine-2,6-dione"),
        (
            "CN1C(=O)CN=C(C2=CC=CC=C2)C2=CC(Cl)=CC=C12",
            "7-chloro-1-methyl-5-phenyl-1,3-dihydro-2H-1,4-benzodiazepin-2-one",
        ),
        ("CC1=CC2=C(C=C1)C(=O)C1=CC=CC=C1C2=O", "2-methylanthracene-9,10-dione"), // BB
        ("CC1=CC2=C(C(O)=C1)C(=O)C1=C(O)C=CC=C1C2=O", "1,8-dihydroxy-3-methylanthracene-9,10-dione"), // BB
        // The suffix is senior to oxo, and to "hydro" for low locants.
        ("OC(=O)C1=CC2=C(C=C1)C(=O)CCC2=O", "5,8-dioxo-5,6,7,8-tetrahydronaphthalene-2-carboxylic acid"), // BB
        ("OC(=O)C1CCC(=O)C2=CC=CC=C12", "4-oxo-1,2,3,4-tetrahydronaphthalene-1-carboxylic acid"),         // BB
        ("OC(=O)C1=CC2=C(C=C1)C(=O)C1=CC=CC=C1C2=O", "9,10-dioxo-9,10-dihydroanthracene-2-carboxylic acid"), // BB
        // A suffix on a fusion atom needs added or indicated hydrogen.
        ("OC(=O)C12C=CCC=C1C=CC=C2", "naphthalene-4a(2H)-carboxylic acid"), // BB
        ("OC(=O)C12CCCC=C1C=CC=C2", "3,4-dihydronaphthalene-4a(2H)-carboxylic acid"),
        ("NC12C=CCC=C1C=CC=C2", "naphthalen-4a(2H)-amine"), // BB
        ("NC1C=CC2(N)C=CC=CC2=C1", "naphthalene-2,4a(2H)-diamine"), // BB
        ("OC12CC=CC=C1C=CC=C2", "naphthalen-4a(4H)-ol"),
        ("OC12C=CC=CC1(O)C=CC=C2", "naphthalene-4a,8a-diol"),   // BB
        ("*N1CCCC2=CC=CC=C12", "3,4-dihydroquinolin-1(2H)-yl"), // BB
    ]);
}

#[test]
fn assemblies() {
    check(&[
        ("C1=CC2=CC=CC=C2C=C1C1=CC=CC2=CC=CC=C12", "1,2'-binaphthalene"), // BB
        ("OC1=CC=C2C=CC=CC2=C1C1=C(O)C=CC2=CC=CC=C12", "[1,1'-binaphthalene]-2,2'-diol"),
        ("OC1=C(C=CC2=CC=CC=C12)C1=C(O)C2=CC=CC=C2C=C1", "[2,2'-binaphthalene]-1,1'-diol"), // BB
        ("OC1=CC=C2C=CC=CC2=C1C1=CC=CC2=CC=CC=C12", "[1,1'-binaphthalen]-2-ol"),
        ("C1=CC=C2N=C(C=CC2=C1)C1=NC2=CC=CC=C2C=C1", "2,2'-biquinoline"), // BB
    ]);
    check_refused(&[("C1CC2=CC=CC=C2CC1C1CCC2=CC=CC=C2C1", "ring assembly of fused")]);
}

#[test]
fn outside_the_table_or_undecided() {
    check_refused(&[
        ("C1=CC2=C3C(=C1)C=CC1=CC4=CC=CC=C4C(=C31)C=C2", "supported fused systems"), // a benzopyrene
        ("S1C=CC2=C1C=CS2", "supported fused systems"),
        ("C(C1=C2C=CC=CC2=CC2=CC=CC=C12)C1=CC=CC2=C1C=CC1=CC=CC=C21", "seniority between different fused"),
    ]);
}

#[test]
fn alternatives_use_the_other_names() {
    let names = |s: &str| iupac_alternatives(&parse(s).0);
    assert!(names("C1C=CC2=CC=CC=C2O1").contains(&(NameKind::Retained, "2H-chromene".into())));
    assert!(names("N1C=NC2=CC=CC=C12").contains(&(NameKind::Systematic, "1H-benzimidazole".into())));
}
