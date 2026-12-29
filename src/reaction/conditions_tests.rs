use super::*;
use crate::widget::rich_text::RichText;

/// Each substance as `name=formula`, `?` for none, and its amounts.
fn read(text: &str) -> Vec<String> {
    read_conditions(text)
        .iter()
        .map(|r| {
            let formula = r.formula.as_ref().map_or("?".to_string(), MolecularFormula::plain);
            let mut s = format!("{}={formula}", r.name);
            let a = r.amounts;
            let fields = [
                (a.equivalents, "eq"),
                (a.sample_mass, "g"),
                (a.percent_weight, "%"),
                (a.molarity, "M"),
                (a.volume, "mL"),
            ];
            for (value, unit) in fields {
                if let Some(v) = value {
                    s.push_str(&format!(" {}{unit}", (v * 1e6).round() / 1e6));
                }
            }
            s
        })
        .collect()
}

#[track_caller]
fn check(cases: &[(&str, &[&str])]) {
    let wrong: Vec<String> = cases
        .iter()
        .filter(|(text, meant)| read(text) != *meant)
        .map(|(text, meant)| format!("{text:?}\n   gives {:?}\n   not   {meant:?}", read(text)))
        .collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn items_are_split_between_substances_and_not_inside_them() {
    let cases: &[(&str, &[&str])] = &[
        ("K2CO3, Pd(PPh3)4, EtOH", &["K2CO3", "Pd(PPh3)4", "EtOH"]),
        ("K2CO3,EtOH", &["K2CO3", "EtOH"]),
        ("K2CO3，EtOH、還流；18 h;rt\nDMF", &["K2CO3", "EtOH", "還流", "18 h", "rt", "DMF"]),
        ("Ｋ２ＣＯ３，ＤＭＦ", &["K2CO3", "DMF"]),
        ("1,2-dichloroethane", &["1,2-dichloroethane"]),
        ("N,N-dimethylformamide", &["N,N-dimethylformamide"]),
        ("N, N-dimethylformamide, 80 °C", &["N, N-dimethylformamide", "80 °C"]),
        ("2,6-lutidine, DCM", &["2,6-lutidine", "DCM"]),
        ("2, 6-lutidine", &["2, 6-lutidine"]),
        ("Pd(dppf)Cl2, K2CO3", &["Pd(dppf)Cl2", "K2CO3"]),
        ("1,4-dioxane/H2O", &["1,4-dioxane/H2O"]),
        ("NaH,1,4-dioxane,100 °C", &["NaH", "1,4-dioxane", "100 °C"]),
        ("K2CO3 (2 eq),1,4-dioxane", &["K2CO3 (2 eq)", "1,4-dioxane"]),
        ("N2,1,4-dioxane", &["N2", "1,4-dioxane"]),
        ("80 °C,2-propanol", &["80 °C", "2-propanol"]),
        ("NaH, N-methylmorpholine", &["NaH", "N-methylmorpholine"]),
        ("rt, 2-butanone", &["rt", "2-butanone"]),
        (
            "1,3,5-trimethylbenzene, 1,1'-bis(diphenylphosphino)ferrocene",
            &["1,3,5-trimethylbenzene", "1,1'-bis(diphenylphosphino)ferrocene"],
        ),
        ("4,4'-di-tert-butyl-2,2'-bipyridine, NiCl2", &["4,4'-di-tert-butyl-2,2'-bipyridine", "NiCl2"]),
        ("N,N′-dicyclohexylcarbodiimide", &["N,N'-dicyclohexylcarbodiimide"]),
        ("N1,N3-dimethylurea", &["N1,N3-dimethylurea"]),
        ("cis,cis-1,5-cyclooctadiene", &["cis,cis-1,5-cyclooctadiene"]),
        ("1，2-ジクロロエタン、水", &["1,2-ジクロロエタン", "水"]),
        ("[1,1'-biphenyl]-2-ol, (1R,2R)-DACH", &["[1,1'-biphenyl]-2-ol", "(1R,2R)-DACH"]),
        ("dioxane/H2O (4:1, 5 mL), 90 °C", &["dioxane/H2O (4:1, 5 mL)", "90 °C"]),
        ("K2CO3 (1,5 eq), DMF", &["K2CO3 (1,5 eq)", "DMF"]),
        ("K2CO3 1,5 eq, DMF", &["K2CO3 1,5 eq", "DMF"]),
        // A bracket that is never closed holds nothing together.
        ("K2CO3 (2 eq, DMF, rt", &["K2CO3 (2 eq", "DMF", "rt"]),
        ("1) NaH, 2) MeI", &["1) NaH", "2) MeI"]),
        ("K2CO3 (2 eq,\n5 mmol)\nDMF", &["K2CO3 (2 eq, 5 mmol)", "DMF"]),
        (" , ;\n", &[]),
        ("", &[]),
    ];
    for (text, meant) in cases {
        assert_eq!(split_items(text), *meant, "{text:?}");
    }
}

#[test]
fn schemes_as_they_are_written() {
    check(&[
        ("K2CO3, Pd(PPh3)4, EtOH", &["K2CO3=CK2O3", "Pd(PPh3)4=C72H60P4Pd", "EtOH=C2H6O"]),
        ("K2CO3, EtOH, reflux", &["K2CO3=CK2O3", "EtOH=C2H6O"]),
        ("NaH (60%), THF, 0 °C to rt, 2 h", &["NaH=HNa 60%", "THF=C4H8O"]),
        ("NaH (60% in mineral oil, 1.2 eq), DMF, 0 °C → rt", &["NaH=HNa 1.2eq 60%", "DMF=C3H7NO"]),
        (
            "10 mol% Pd(OAc)2, SPhos (20 mol%), K3PO4 (2.0 equiv), toluene/H2O (10:1), 100 °C, 12 h",
            &["Pd(OAc)2=C4H6O4Pd 0.1eq", "SPhos=C26H35O2P 0.2eq", "K3PO4=K3O4P 2eq", "toluene=C7H8", "H2O=H2O"],
        ),
        (
            "Pd(PPh3)4 (5 mol %)\nNa2CO3 (2 M aq.)\nDME, 80 °C, overnight",
            &["Pd(PPh3)4=C72H60P4Pd 0.05eq", "Na2CO3=CNa2O3 2M", "DME=C4H10O2"],
        ),
        (
            "nBuLi (2.5 M in hexanes, 1.1 eq), THF, −78 °C, 1 h; then MeI (3 eq), −78 °C to rt",
            &["nBuLi=C4H9Li 1.1eq 2.5M", "THF=C4H8O", "MeI=CH3I 3eq"],
        ),
        ("2.5 M n-BuLi in hexanes, Et2O", &["n-BuLi=C4H9Li 2.5M", "Et2O=C4H10O"]),
        (
            "HATU (1.5 eq.), DIPEA (3 eq.), DMF, r.t., 16 h",
            &["HATU=C10H15F6N6OP 1.5eq", "DIPEA=C8H19N 3eq", "DMF=C3H7NO"],
        ),
        ("H2 (1 atm), 10% Pd/C, MeOH, rt", &["H2=H2", "Pd/C=?", "MeOH=CH4O"]),
        ("Pd/C (10 wt%), H2 balloon, EtOAc/MeOH = 4/1", &["Pd/C=?", "H2=H2", "EtOAc=C4H8O2", "MeOH=CH4O"]),
        ("TFA/CH2Cl2 (1:1), 0 °C, 30 min", &["TFA=C2HF3O2", "CH2Cl2=CH2Cl2"]),
        ("4 M HCl in dioxane, rt", &["HCl=ClH 4M"]),
        ("HCl (4 M in dioxane)", &["HCl=ClH 4M"]),
        ("2N HCl aq.", &["HCl=ClH 2M"]),
        ("LiOH·H2O, THF/MeOH/H2O (3:1:1)", &["LiOH·H2O=H3LiO2", "THF=C4H8O", "MeOH=CH4O", "H2O=H2O"]),
        ("EDC・HCl, HOBt, Et3N, CH2Cl2", &["EDC·HCl=C8H18ClN3", "HOBt=C6H5N3O", "Et3N=C6H15N", "CH2Cl2=CH2Cl2"]),
        ("1) O3, CH2Cl2, -78 °C; 2) Me2S", &["O3=O3", "CH2Cl2=CH2Cl2", "Me2S=C2H6S"]),
        (
            "(i) (COCl)2, DMSO, CH2Cl2, -78 °C (ii) Et3N",
            &["(COCl)2=C2Cl2O2", "DMSO=C2H6OS", "CH2Cl2=CH2Cl2", "Et3N=C6H15N"],
        ),
        ("BF3·OEt2, CH2Cl2", &["BF3·OEt2=C4H10BF3O", "CH2Cl2=CH2Cl2"]),
        ("炭酸カリウム（2当量）、エタノール、還流、3時間", &["炭酸カリウム=CK2O3 2eq", "エタノール=C2H6O"]),
        ("塩酸、水中、80℃、一晩", &["塩酸=ClH", "水=H2O"]),
        ("NBS, AIBN, CCl4, hν", &["NBS=C4H4BrNO2", "AIBN=C8H12N4", "CCl4=CCl4"]),
        (
            "CuI (10 mol%), 1,10-phenanthroline (20 mol%), Cs2CO3, N2 atmosphere",
            &["CuI=CuI 0.1eq", "1,10-phenanthroline=C12H8N2 0.2eq", "Cs2CO3=CCs2O3"],
        ),
        ("Grubbs II (5 mol%), DCM, 40 °C", &["Grubbs II=C46H65Cl2N2PRu 0.05eq", "DCM=CH2Cl2"]),
        ("PhB(OH)2, 4 Å MS, Cu(OAc)2, air", &["PhB(OH)2=C6H7BO2", "4 Å MS=?", "Cu(OAc)2=C4H6CuO4"]),
        ("Fe, NH4Cl, EtOH/H2O, 80 °C", &["Fe=Fe", "NH4Cl=ClH4N", "EtOH=C2H6O", "H2O=H2O"]),
        ("NaBH4, MeOH, 0 °C, 85%", &["NaBH4=BH4Na", "MeOH=CH4O"]),
    ]);
}

#[test]
fn conditions_are_no_substances() {
    for text in [
        "reflux",
        "Reflux",
        "REFLUX, 12 h",
        "rt",
        "RT",
        "r.t.",
        "room temperature",
        "overnight",
        "o/n",
        "80 °C",
        "80 ℃",
        "80°C",
        "80 oC",
        "80 ºC",
        "80 C",
        "-78 °C",
        "−78 °C to rt",
        "0 °C → rt",
        "0 °C to rt over night",
        "0-5 °C",
        "80–90 °C, 2–3 h",
        "2 h",
        "2h",
        "30 min",
        "3 days",
        "12 h, 85%",
        "85% yield",
        "yield: 85%",
        "quant.",
        "99% ee",
        "N2",
        "Ar",
        "N2 atmosphere",
        "under N2",
        "under Ar atmosphere",
        "N2 (balloon)",
        "argon",
        "air",
        "open air",
        "hν",
        "hv",
        "hν (365 nm)",
        "blue LED",
        "UV",
        "visible light",
        "microwave",
        "MW, 150 °C, 20 min",
        "μW",
        "Δ",
        "△",
        "heat",
        "sealed tube",
        "in vacuo",
        "50 psi",
        "1 atm",
        "sonication",
        "neat",
        "dark",
        "0.1 M",
        "1.2 V",
        "4:1",
        "還流",
        "加熱還流",
        "室温",
        "終夜",
        "一晩",
        "窒素雰囲気下",
        "アルゴン雰囲気下、室温",
        "80 °C、3時間",
        "光照射",
        "收率 90%",
        "回流",
        "室温过夜",
        "환류",
        "실온",
        "work-up",
        "Suzuki coupling",
        "hydrolysis",
        "加水分解",
        "cat.",
        "excess",
        "+",
        "→",
        "(1)",
        "12",
        "2 steps",
        "reflux 12 h",
        "rt/2 h",
        "50 °C/12 h",
    ] {
        assert_eq!(read(text), Vec::<String>::new(), "{text:?}");
    }
}

#[test]
fn amounts_go_to_their_substance() {
    check(&[
        ("K2CO3 (2.0 eq)", &["K2CO3=CK2O3 2eq"]),
        ("K2CO3 (2.0 eq.)", &["K2CO3=CK2O3 2eq"]),
        ("K2CO3 2.0 equiv", &["K2CO3=CK2O3 2eq"]),
        ("2.0 equiv K2CO3", &["K2CO3=CK2O3 2eq"]),
        ("K2CO3(2eq)", &["K2CO3=CK2O3 2eq"]),
        ("2 equiv. of K2CO3 in DMF (5 mL)", &["K2CO3=CK2O3 2eq", "DMF=C3H7NO 5mL"]),
        ("10 mol% Pd(OAc)2", &["Pd(OAc)2=C4H6O4Pd 0.1eq"]),
        ("Pd(OAc)2(10 mol%)", &["Pd(OAc)2=C4H6O4Pd 0.1eq"]),
        ("K2CO3, 2 eq, DMF, 5 mL", &["K2CO3=CK2O3 2eq", "DMF=C3H7NO 5mL"]),
        ("K2CO3\n(2 eq)\nDMF", &["K2CO3=CK2O3 2eq", "DMF=C3H7NO"]),
        ("EtOH (0.5 L)", &["EtOH=C2H6O 500mL"]),
        ("Et3N (150 μL, 1.1 mmol)", &["Et3N=C6H15N 0.15mL"]),
        ("NaH (60 mg)", &["NaH=HNa 0.06g"]),
        ("K2CO3 1,5 eq", &["K2CO3=CK2O3 1.5eq"]),
        // As in an equation, or the number of a step or a compound.
        ("2 NaOH", &["NaOH=HNaO"]),
        ("2 Mg", &["Mg=Mg"]),
        // The table has no moles to type.
        ("K2CO3 (2 mmol)", &["K2CO3=CK2O3"]),
        // A range is no number.
        ("K2CO3 (2-3 eq)", &["K2CO3=CK2O3"]),
        // How concentrated the reaction is, not what the solvent is.
        ("DMF (0.1 M)", &["DMF=C3H7NO"]),
        ("DMF, 0.1 M", &["DMF=C3H7NO"]),
        ("0.1 M in DMF", &["DMF=C3H7NO"]),
        // A loading by weight or an unnamed percentage is no content.
        ("Pd/C (10%)", &["Pd/C=?"]),
        ("Pd(OAc)2 (5%)", &["Pd(OAc)2=C4H6O4Pd"]),
        ("30% H2O2", &["H2O2=H2O2 30%"]),
        ("10% aq. Na2CO3", &["Na2CO3=CNa2O3 10%"]),
        ("10% TFA in DCM", &["TFA=C2HF3O2", "DCM=CH2Cl2"]),
        ("dioxane/H2O (4:1, 5 mL)", &["dioxane=C4H8O2 4mL", "H2O=H2O 1mL"]),
        ("dioxane/H2O (5 mL)", &["dioxane=C4H8O2", "H2O=H2O"]),
        ("excess MeI", &["MeI=CH3I"]),
        // An amount with nothing before it is nobody's.
        ("2 eq, K2CO3", &["K2CO3=CK2O3"]),
        ("1 N H2SO4", &["H2SO4=H2O4S"]),
    ]);
}

#[test]
fn mixtures_and_names_with_commas() {
    check(&[
        ("dioxane/H2O (4:1)", &["dioxane=C4H8O2", "H2O=H2O"]),
        ("1,4-dioxane/H2O", &["1,4-dioxane=C4H8O2", "H2O=H2O"]),
        ("THF-H2O", &["THF=C4H8O", "H2O=H2O"]),
        ("EtOH:H2O 1:1", &["EtOH=C2H6O", "H2O=H2O"]),
        ("NaH + DMF", &["NaH=HNa", "DMF=C3H7NO"]),
        ("Ac2O and pyridine", &["Ac2O=C4H6O3", "pyridine=C5H5N"]),
        ("K2CO3 in DMF", &["K2CO3=CK2O3", "DMF=C3H7NO"]),
        ("K2CO3 DMF", &["K2CO3=CK2O3", "DMF=C3H7NO"]),
        ("DMF/80 °C", &["DMF=C3H7NO"]),
        ("DMF/reflux", &["DMF=C3H7NO"]),
        ("refluxing EtOH", &["EtOH=C2H6O"]),
        ("dry THF, 0 °C", &["THF=C4H8O"]),
        ("1,2-dichloroethane", &["1,2-dichloroethane=C2H4Cl2"]),
        ("N,N-dimethylformamide", &["N,N-dimethylformamide=C3H7NO"]),
        ("2,6-lutidine", &["2,6-lutidine=C7H9N"]),
        ("Potassium carbonate, Ethanol", &["Potassium carbonate=CK2O3", "Ethanol=C2H6O"]),
        ("トルエン・水", &["トルエン=C7H8", "水=H2O"]),
        ("エタノール還流", &["エタノール=C2H6O"]),
        ("Pd/Al2O3", &["Pd/Al2O3=?"]),
        // The same substance twice is one, unless its amounts say otherwise.
        ("1) NaH, THF; 2) MeI, THF", &["NaH=HNa", "THF=C4H8O", "MeI=CH3I"]),
        ("ethanol, EtOH (5 mL)", &["ethanol=C2H6O 5mL"]),
        ("NaOH (1 eq), NaOH (2 eq)", &["NaOH=HNaO 1eq", "NaOH=HNaO 2eq"]),
    ]);
}

#[test]
fn formulas_are_not_misread() {
    check(&[
        ("CoCl2", &["CoCl2=Cl2Co"]),
        ("COCl2", &["COCl2=CCl2O"]),
        ("HF", &["HF=FH"]),
        ("CO", &["CO=CO"]),
        ("CO (1 atm)", &["CO=CO"]),
        ("O2 atmosphere", &["O2=O2"]),
        ("DMF", &["DMF=C3H7NO"]),
        ("NO2", &["NO2=NO2"]),
        ("CuSO4·5H2O", &["CuSO4·5H2O=CuH10O9S"]),
        ("CuSO4.5H2O", &["CuSO4.5H2O=CuH10O9S"]),
        ("Et3N·3HF", &["Et3N·3HF=C6H18F3N"]),
        ("K₂CO₃", &["K2CO3=CK2O3"]),
        ("PhMgBr", &["PhMgBr=C6H5BrMg"]),
        ("Ph3P", &["Ph3P=C18H15P"]),
        // Groups and radicals: names of no substance.
        ("Ph", &["Ph=?"]),
        ("OAc", &["OAc=?"]),
        ("CH3", &["CH3=?"]),
        // Abbreviations that spell elements.
        ("DIBS", &["DIBS=?"]),
        ("NFSI", &["NFSI=C12H10FNO4S2"]),
        ("DBN", &["DBN=C7H12N2"]),
        // A compound of the scheme, a ligand, a word.
        ("2a (1.2 eq)", &["2a=? 1.2eq"]),
        ("L1, base, solvent", &["L1=?", "base=?", "solvent=?"]),
        ("C1", &["C1=?"]),
        ("NBS or NIS", &["NBS or NIS=?"]),
        ("9-BBN", &["9-BBN=C8H15B"]),
        ("Lipase PS, buffer", &["Lipase PS=?", "buffer=?"]),
    ]);
}

#[test]
fn a_rich_text_reads_as_what_it_shows() {
    let mut m = crate::molecule::Molecule::default();
    let id = m.add_text([0.0, 0.0], "K_2CO_3, Pd(PPh_3)_4\n80 ^oC");
    let text = m.object_by_id(id).and_then(|o| o.as_text()).unwrap();
    assert_eq!(plain_text(text), "K2CO3, Pd(PPh3)4\n80 oC");
    assert_eq!(read(&plain_text(text)), ["K2CO3=CK2O3", "Pd(PPh3)4=C72H60P4Pd"]);
}

#[test]
fn whatever_is_typed_is_read_to_its_end() {
    let pieces =
        ["(", ")", "2", " ", ",", "-", "N", "eq", "%", "/", ".", "·", "K2CO3", "\n", "中", "°", "in", ":", "[", "+"];
    // A walk over many orders of them, the same every time.
    let mut state = 1u32;
    for _ in 0..4000 {
        let text: String = (0..12)
            .map(|_| {
                state = state.wrapping_mul(1_103_515_245).wrapping_add(12345);
                pieces[(state >> 16) as usize % pieces.len()]
            })
            .collect();
        for r in read_conditions(&text) {
            assert!(!r.name.trim().is_empty(), "{text:?}");
        }
    }
}

// --- What a wrong mass came of ---

#[test]
fn a_bracket_behind_a_name_is_part_of_it() {
    check(&[
        ("Fe(acac)3", &["Fe(acac)3=C15H21FeO6"]),
        ("Fe(CO)5", &["Fe(CO)5=C5FeO5"]),
        ("Fe(NO3)3·9H2O", &["Fe(NO3)3·9H2O=FeH18N3O18"]),
        ("Fe(OTf)3", &["Fe(OTf)3=C3F9FeO9S3"]),
        ("Fe(OAc)2", &["Fe(OAc)2=C4H6FeO4"]),
        ("Zn(OTf)2", &["Zn(OTf)2=C2F6O6S2Zn"]),
        ("Zn(OAc)2·2H2O", &["Zn(OAc)2·2H2O=C4H10O6Zn"]),
        ("Zn(CN)2 (0.6 eq)", &["Zn(CN)2=C2N2Zn 0.6eq"]),
        ("Zn(NTf2)2", &["Zn(NTf2)2=C4F12N2O8S4Zn"]),
        ("Mg(ClO4)2", &["Mg(ClO4)2=Cl2MgO8"]),
        ("Mg(OMe)2", &["Mg(OMe)2=C2H6MgO2"]),
        ("CO(NH2)2", &["CO(NH2)2=CH4N2O"]),
        ("Et3N(HF)3", &["Et3N(HF)3=C6H18F3N"]),
        ("S(TMS)2", &["S(TMS)2=C6H18SSi2"]),
        // Amounts in the bracket are still amounts, and another name for it another name.
        ("Fe(5 eq), Zn(powder)", &["Fe=Fe 5eq", "Zn=Zn"]),
        ("Et3N (TEA)", &["Et3N=C6H15N"]),
        // Another substance is not dropped.
        ("Pd(OAc)2 (dppf)", &["Pd(OAc)2 (dppf)=?"]),
        ("K2CO3 (1.5, 2.0 eq)", &["K2CO3 (1.5, 2.0 eq)=?"]),
    ]);
}

#[test]
fn calcium_and_indium_are_no_words() {
    check(&[
        ("Ca(OH)2", &["Ca(OH)2=CaH2O2"]),
        ("Ca(OAc)2", &["Ca(OAc)2=C4H6CaO4"]),
        ("Ca(OTf)2", &["Ca(OTf)2=C2CaF6O6S2"]),
        ("Ca(NO3)2·4H2O", &["Ca(NO3)2·4H2O=CaH8N2O10"]),
        ("In(OTf)3", &["In(OTf)3=C3F9InO9S3"]),
        ("Er(OTf)3", &["Er(OTf)3=C3ErF9O9S3"]),
        ("Ca, NH3", &["Ca=Ca", "NH3=H3N"]),
        ("In, NH4Cl", &["In=In", "NH4Cl=ClH4N"]),
        ("In (3 eq), NH4Cl", &["In=In 3eq", "NH4Cl=ClH4N"]),
        ("K2CO3 (ca. 2 eq)", &["K2CO3=CK2O3 2eq"]),
        ("K2CO3, ca. 2 eq", &["K2CO3=CK2O3 2eq"]),
        ("K2CO3 (Ca. 2 eq)", &["K2CO3=CK2O3 2eq"]),
        ("nBuLi (2.5 M in hexanes)", &["nBuLi=C4H9Li 2.5M"]),
        ("K2CO3 in DMF", &["K2CO3=CK2O3", "DMF=C3H7NO"]),
        ("reflux(12 h)", &[]),
    ]);
}

#[test]
fn ligands_are_not_read_as_elements() {
    check(&[
        ("[Ir(COD)Cl]2 (2 mol%)", &["[Ir(COD)Cl]2=C16H24Cl2Ir2 0.02eq"]),
        ("[Rh(COD)Cl]2", &["[Rh(COD)Cl]2=C16H24Cl2Rh2"]),
        ("Rh(COD)2BF4", &["Rh(COD)2BF4=C16H24BF4Rh"]),
        ("[Ir(COD)(OMe)]2", &["[Ir(COD)(OMe)]2=C18H30Ir2O2"]),
        ("Pt(COD)Cl2", &["Pt(COD)Cl2=C8H12Cl2Pt"]),
        ("PdCl2(COD)", &["PdCl2(COD)=C8H12Cl2Pd"]),
        ("Pd(DPPF)Cl2", &["Pd(DPPF)Cl2=C34H28Cl2FeP2Pd"]),
        ("PdCl2(DPPF)", &["PdCl2(DPPF)=C34H28Cl2FeP2Pd"]),
        ("Pd(PtBu3)2", &["Pd(PtBu3)2=C24H54P2Pd"]),
        ("HPtBu3BF4", &["HPtBu3BF4=C12H28BF4P"]),
        ("[HPtBu3]BF4", &["[HPtBu3]BF4=C12H28BF4P"]),
        // Platinum or phosphorus: not said.
        ("PtBu2Me", &["PtBu2Me=?"]),
        ("PtBu2Cl", &["PtBu2Cl=?"]),
        ("PhPtBu2", &["PhPtBu2=?"]),
        ("IPr", &["IPr=C27H36N2"]),
        ("IPr·HCl", &["IPr·HCl=C27H37ClN2"]),
        ("SIPr·HCl", &["SIPr·HCl=C27H39ClN2"]),
        ("IPrCuCl", &["IPrCuCl=C27H36ClCuN2"]),
        ("IPrAuCl", &["IPrAuCl=C27H36AuClN2"]),
        ("Pd(IPr)Cl2", &["Pd(IPr)Cl2=C27H36Cl2N2Pd"]),
        ("ICy", &["ICy=C15H24N2"]),
        ("Pd(II)", &["Pd(II)=?"]),
        ("Pd(0), Cu(I), Fe(III)", &["Pd(0)=?", "Cu(I)=?", "Fe(III)=?"]),
        ("13CO2", &["13CO2=?"]),
        ("1O2", &["1O2=?"]),
        ("[Pd] (5 mol%)", &["[Pd]=? 0.05eq"]),
        ("PdII, FeIII", &["PdII=?", "FeIII=?"]),
        ("CoPcF16", &["CoPcF16=?"]),
        ("scCO2, SCCO2", &["scCO2=?", "SCCO2=?"]),
        // The same traps under other names.
        ("Pd(NHC)Cl2", &["Pd(NHC)Cl2=?"]),
        ("(PNP)RuCl2", &["(PNP)RuCl2=?"]),
        ("PyBrOP", &["PyBrOP=?"]),
        ("MoOPH", &["MoOPH=?"]),
        ("HNiPr2", &["HNiPr2=C6H15N"]),
        ("Pr(OTf)3", &["Pr(OTf)3=?"]),
        ("PrCl3", &["PrCl3=?"]),
        ("PrNH2", &["PrNH2=C3H9N"]),
        ("SnBu4", &["SnBu4=C16H36Sn"]),
        // A ligand is whole, not a hydrogen short as the group of a label is.
        ("ZnCl2(THF)2", &["ZnCl2(THF)2=C8H16Cl2O2Zn"]),
        ("CrCl3(THF)3", &["CrCl3(THF)3=C12H24Cl3CrO3"]),
        ("PdCl2(PhCN)2", &["PdCl2(PhCN)2=C14H10Cl2N2Pd"]),
        // Typed wrongly: cobalt with a large O, a one for an l.
        ("CO(OAc)2", &["CO(OAc)2=?"]),
        ("AlC13", &["AlC13=?"]),
        ("MgBr", &["MgBr=?"]),
        // Deuterium where it is one.
        ("CD3I, LiAlD4, D2SO4", &["CD3I=CD3I", "LiAlD4=AlD4Li", "D2SO4=D2O4S"]),
        ("CDCl3", &["CDCl3=CCl3D"]),
        ("MeOD", &["MeOD=?"]),
        ("LiDBB", &["LiDBB=?"]),
    ]);
}

#[test]
fn a_yield_is_no_content() {
    check(&[
        ("NaOH, rt, 95%", &["NaOH=HNaO"]),
        ("NaOH, 95% yield", &["NaOH=HNaO"]),
        ("NaOH, 99% ee", &["NaOH=HNaO"]),
        ("NaOH, 95%", &["NaOH=HNaO"]),
        ("NaOH\n95%", &["NaOH=HNaO"]),
        ("HCl, reflux, 90%", &["HCl=ClH"]),
        ("HCl reflux 90%", &["HCl=ClH"]),
        ("AcOH, H2O2, 80 °C, 24 h, 70%", &["AcOH=C2H4O2", "H2O2=H2O2"]),
        ("NaOH (95% yield)", &["NaOH=HNaO"]),
        ("NaOH 95% ee", &["NaOH=HNaO"]),
        ("NaOH, 95% over 2 steps", &["NaOH=HNaO"]),
        ("NaOH, 95% (2 steps)", &["NaOH=HNaO"]),
        ("NaOH (50%), rt, 95%", &["NaOH=HNaO 50%"]),
        ("80 °C, 30% H2O2", &["H2O2=H2O2 30%"]),
    ]);
}

#[test]
fn numbers_are_read_whole_or_not_at_all() {
    check(&[
        ("K2CO3 (.5 eq)", &["K2CO3=CK2O3 0.5eq"]),
        ("K2CO3 (.05 eq)", &["K2CO3=CK2O3 0.05eq"]),
        (".5 eq K2CO3", &["K2CO3=CK2O3 0.5eq"]),
        ("DMF (.5 mL)", &["DMF=C3H7NO 0.5mL"]),
        ("DMF, .5 mL", &["DMF=C3H7NO 0.5mL"]),
        ("K2CO3 (2 x 1.5 eq)", &["K2CO3=CK2O3"]),
        ("K2CO3 (1.5 eq x 2)", &["K2CO3=CK2O3"]),
        ("K2CO3 (>2 eq)", &["K2CO3=CK2O3"]),
        ("K2CO3 (≥ 2 eq)", &["K2CO3=CK2O3"]),
        ("K2CO3 (1/2 eq)", &["K2CO3=CK2O3"]),
        ("K2CO3 1/2 eq", &["K2CO3=CK2O3"]),
        ("K2CO3 (½ eq)", &["K2CO3=CK2O3 0.5eq"]),
        ("K2CO3 (2 eq + 1 eq)", &["K2CO3=CK2O3"]),
        ("K2CO3 (2 + 1 eq)", &["K2CO3=CK2O3"]),
        ("K2CO3 (2 eq, then 1 eq)", &["K2CO3=CK2O3"]),
        ("K2CO3 (2 eq to 3 eq)", &["K2CO3=CK2O3"]),
        ("DMF (5 mL/min)", &["DMF=C3H7NO"]),
        ("K2CO3 (~2 eq)", &["K2CO3=CK2O3 2eq"]),
        ("K2CO3 (2当量以上)", &["K2CO3=CK2O3"]),
    ]);
}

#[test]
fn an_amount_is_of_what_it_stands_behind() {
    check(&[
        ("DMF, K2CO3 (2 eq), 80 °C, 0.1 M", &["DMF=C3H7NO", "K2CO3=CK2O3 2eq"]),
        ("K2CO3, 80 °C, 10 mL", &["K2CO3=CK2O3"]),
        ("K2CO3, 10 mL", &["K2CO3=CK2O3"]),
        ("DMF, HATU, 0.1 M", &["DMF=C3H7NO", "HATU=C10H15F6N6OP"]),
        ("K2CO3 80 °C 5 g", &["K2CO3=CK2O3"]),
        ("Et3N, 2 mL", &["Et3N=C6H15N 2mL"]),
        ("K2CO3, 276 mg, 2.0 mmol, 2 eq", &["K2CO3=CK2O3 2eq 0.276g"]),
        ("Pd/C, H2, 5 g", &["Pd/C=?", "H2=H2"]),
        ("K2CO3, DMF, 5 g scale", &["K2CO3=CK2O3", "DMF=C3H7NO"]),
        // A compound of the scheme between them.
        ("K2CO3, 2, 1.2 eq", &["K2CO3=CK2O3", "2=? 1.2eq"]),
        ("THF, cat. (5 mol%)", &["THF=C4H8O", "cat.=? 0.05eq"]),
        // Behind what a solution is in, they are of the solution.
        ("2.5 M nBuLi in hexanes (1.1 eq)", &["nBuLi=C4H9Li 1.1eq 2.5M"]),
        ("4 M HCl in 1,4-dioxane (5 mL)", &["HCl=ClH 4M 5mL"]),
        ("nBuLi, 2.5 M in hexanes, 1.1 eq", &["nBuLi=C4H9Li", "hexanes=C6H14"]),
        ("33% HBr in AcOH", &["HBr=BrH 33%", "AcOH=C2H4O2"]),
        ("NaOMe (30% in MeOH)", &["NaOMe=CH3NaO 30%"]),
        ("KOtBu (1 M/THF)", &["KOtBu=C4H9KO 1M"]),
        // The commas forgotten.
        ("K2CO3 (2 eq) DMF (5 mL) 80 °C", &["K2CO3=CK2O3 2eq", "DMF=C3H7NO 5mL"]),
        ("Pd(OAc)2 (5 mol%) Ni(dppp)Cl2 (1 eq)", &["Pd(OAc)2=C4H6O4Pd 0.05eq", "Ni(dppp)Cl2=C27H26Cl2NiP2 1eq"]),
        ("CuBr SMe2", &["CuBr SMe2=?"]),
        ("AcOH-H2O (4:1)", &["AcOH=C2H4O2", "H2O=H2O"]),
        ("H2O (2 drops)", &["H2O=H2O"]),
        // Used twice, in amounts that say different things.
        ("K2CO3 (2 eq), K2CO3 (1 g)", &["K2CO3=CK2O3 2eq", "K2CO3=CK2O3 1g"]),
    ]);
}

#[test]
fn numbered_compounds_have_a_column_with_their_amount() {
    check(&[
        ("2 (1.2 eq)", &["2=? 1.2eq"]),
        ("3 (1.5 equiv), K2CO3", &["3=? 1.5eq", "K2CO3=CK2O3"]),
        ("2d (1.2 eq)", &["2d=? 1.2eq"]),
        ("3h (1 eq), DMF, 3 h", &["3h=? 1eq", "DMF=C3H7NO"]),
        ("1 (1 eq) + 2 (1.2 eq)", &["1=? 1eq", "2=? 1.2eq"]),
        ("K2CO3, 3h (1 eq)", &["K2CO3=CK2O3", "3h=? 1eq"]),
        ("2a, 2b", &["2a=?", "2b=?"]),
        ("compound 2 (1.2 eq)", &["compound 2=? 1.2eq"]),
        ("3 h", &[]),
        ("3h", &[]),
        ("2 (1 atm)", &[]),
        ("(1)", &[]),
    ]);
}

#[test]
fn hydrates_with_a_space() {
    let blue = "CuH10O9S";
    for name in [
        "CuSO4 5H2O",
        "CuSO4 · 5H2O",
        "CuSO4·5 H2O",
        "CuSO4*5H2O",
        "CuSO4 pentahydrate",
        "CuSO4・5H2O",
        "CuSO4 · 5 H2O",
    ] {
        let read = read_conditions(&format!("{name} (5 mol%), DMF"));
        assert_eq!(read.len(), 2, "{name}: {read:?}");
        assert_eq!(read[0].formula.as_ref().map(MolecularFormula::plain).as_deref(), Some(blue), "{name}");
        assert_eq!(read[0].amounts.equivalents, Some(0.05), "{name}");
    }
    check(&[
        ("FeCl3 6H2O", &["FeCl3 6H2O=Cl3FeH12O6"]),
        ("LiOH · H2O", &["LiOH·H2O=H3LiO2"]),
        ("TsOH monohydrate", &["TsOH monohydrate=C7H10O4S"]),
        // With water, or its hydrate: not said.
        ("LiOH H2O", &["LiOH H2O=?"]),
        ("LiOH-H2O", &["LiOH-H2O=?"]),
        // No whole number of waters.
        ("CaSO4·0.5H2O", &["CaSO4·0.5H2O=?"]),
        ("CaSO4·½H2O", &["CaSO4·½H2O=?"]),
        ("RuCl3·xH2O", &["RuCl3·xH2O=?"]),
        ("K3PO4·nH2O", &["K3PO4·nH2O=?"]),
        ("Cp*2ZrCl2", &["Cp*2ZrCl2=C20H30Cl2Zr"]),
    ]);
}

#[test]
fn amounts_in_a_mixture() {
    check(&[
        ("4N HCl/dioxane", &["HCl=ClH 4M", "dioxane=C4H8O2"]),
        ("4 M HCl/EtOAc", &["HCl=ClH 4M", "EtOAc=C4H8O2"]),
        ("HCl/dioxane (4 M)", &["HCl=ClH 4M", "dioxane=C4H8O2"]),
        ("7N NH3/MeOH", &["NH3=H3N 7M", "MeOH=CH4O"]),
        ("2 M K2CO3/DME", &["K2CO3=CK2O3 2M", "DME=C4H10O2"]),
        ("dioxane (4 mL)/H2O (1 mL)", &["dioxane=C4H8O2 4mL", "H2O=H2O 1mL"]),
        ("NaI (0.1 eq)/K2CO3 (2 eq)", &["NaI=INa 0.1eq", "K2CO3=CK2O3 2eq"]),
        ("Pd(OAc)2/PPh3 (5 mol%/10 mol%)", &["Pd(OAc)2=C4H6O4Pd 0.05eq", "PPh3=C18H15P 0.1eq"]),
        ("NaI/K2CO3 (0.1/2 eq)", &["NaI=INa 0.1eq", "K2CO3=CK2O3 2eq"]),
        ("CuI/phen (10 mol%)", &["CuI=CuI", "phen=C12H8N2"]),
        ("Pd(OAc)2/PPh3 (1:2, 5 mol%)", &["Pd(OAc)2=C4H6O4Pd", "PPh3=C18H15P"]),
        // How concentrated the reaction is.
        ("K2CO3/DMF (0.1 M)", &["K2CO3=CK2O3", "DMF=C3H7NO"]),
        // Two protons: normal is not molar.
        ("2 N H2SO4/dioxane", &["H2SO4=H2O4S", "dioxane=C4H8O2"]),
        ("HBr/AcOH (33%)", &["HBr=BrH 33%", "AcOH=C2H4O2"]),
        ("K2CO3 (2 eq)/DMF", &["K2CO3=CK2O3 2eq", "DMF=C3H7NO"]),
        ("TFA:DCM 1:4", &["TFA=C2HF3O2", "DCM=CH2Cl2"]),
        ("TFA–CH2Cl2 (1:1)", &["TFA=C2HF3O2", "CH2Cl2=CH2Cl2"]),
        ("DMF/H2O 9/1", &["DMF=C3H7NO", "H2O=H2O"]),
        ("DMF/H2O 9/1, 80 °C", &["DMF=C3H7NO", "H2O=H2O"]),
        // The part that is not known is there by its name.
        ("FooCat/DMF", &["FooCat=?", "DMF=C3H7NO"]),
        ("Zn/Cu", &["Zn/Cu=?"]),
        ("Zn(Hg), HCl", &["Zn(Hg)=?", "HCl=ClH"]),
        ("Ca/NH3", &["Ca=Ca", "NH3=H3N"]),
        ("1,4-dioxane–H2O (4:1)", &["1,4-dioxane=C4H8O2", "H2O=H2O"]),
        ("DMF-DMA", &["DMF-DMA=C5H13NO2"]),
        // A salt or two substances.
        ("Et3N HCl", &["Et3N HCl=?"]),
        ("EDC HCl", &["EDC HCl=C8H18ClN3"]),
        ("Pd/BaSO4", &["Pd/BaSO4=?"]),
    ]);
}

#[test]
fn a_percentage_of_what_is_sold_diluted() {
    check(&[
        ("mCPBA (77%), CH2Cl2", &["mCPBA=C7H5ClO3 77%", "CH2Cl2=CH2Cl2"]),
        ("37% formalin", &["formalin=CH2O 37%"]),
        ("HI (57%)", &["HI=HI 57%"]),
        ("57% HI aq.", &["HI=HI 57%"]),
        ("37% HCHO aq", &["HCHO=CH2O 37%"]),
    ]);
}

#[test]
fn japanese_forms() {
    check(&[
        ("脱水THF", &["THF=C4H8O"]),
        ("乾燥THF、室温", &["THF=C4H8O"]),
        ("飽和炭酸水素ナトリウム水溶液", &["炭酸水素ナトリウム=CHNaO3"]),
        ("水酸化ナトリウム水溶液", &["水酸化ナトリウム=HNaO"]),
        ("10%水酸化ナトリウム水溶液", &["水酸化ナトリウム=HNaO 10%"]),
        ("1N塩酸", &["塩酸=ClH 1M"]),
        ("無水マレイン酸", &["無水マレイン酸=C4H2O3"]),
        ("無水フタル酸", &["無水フタル酸=C8H4O3"]),
        ("無水コハク酸", &["無水コハク酸=C4H4O3"]),
        ("無水なんとか酸", &["無水なんとか酸=?"]),
        ("無水酢酸", &["無水酢酸=C4H6O3"]),
        ("無水硫酸ナトリウム", &["硫酸ナトリウム=Na2O4S"]),
        // Iron(II) or iron(III).
        ("塩化鉄", &["塩化鉄=?"]),
    ]);
}

#[test]
fn more_conditions_are_no_substances() {
    for text in [
        "pH 7",
        "pH 7.4",
        "pH = 7",
        "pH 6-8",
        "脱気",
        "超音波照射",
        "光照射",
        "三日",
        "三日間",
        "warm to rt",
        "high vacuum",
        "80 degrees",
        "d.r. 10:1",
        "dr 10:1",
        "95% over 2 steps",
        "over 2 steps",
        "open to air",
        "Dean-Stark",
        "Dean–Stark trap",
        "freeze-pump-thaw",
        "neat",
        "bulk",
        "gram scale",
    ] {
        assert_eq!(read(text), Vec::<String>::new(), "{text:?}");
        assert_eq!(read(&format!("DMF, {text}")), ["DMF=C3H7NO"], "{text:?}");
    }
}

#[test]
fn an_ion_is_no_atom() {
    check(&[
        ("OH-", &["OH-=?"]),
        ("Cl-", &["Cl-=?"]),
        ("Na+", &["Na+=?"]),
        ("CO32-", &["CO32-=?"]),
        ("Fe3+", &["Fe3+=?"]),
    ]);
}

/// The time is about that of the length, whatever is left open.
#[test]
fn a_long_text_is_read_soon() {
    for text in
        ["(".repeat(20_000), "K2CO3 (".repeat(4_000), "((2 eq".repeat(3_000), "1,".repeat(20_000), "[(".repeat(9_000)]
    {
        let from = std::time::Instant::now();
        read_conditions(&text);
        assert!(from.elapsed().as_secs_f32() < 5.0, "{}…: {:?}", &text[..6], from.elapsed());
    }
}

/// Reagents, solvents, ligands and complexes as they are written, with molar masses computed from their
/// structures with another program (RDKit). A name that shows no formula is well; one that shows a wrong one
/// makes a chemist weigh out the wrong amount.
const SWEEP: &str = include_str!("reagents_sweep.txt");

/// Of the names of the sweep, these are shown without a formula.
const NAME_ONLY: &[&str] = &[
    "PyBrOP",
    "TBD",
    "MTBD",
    "BTMG",
    "TMG",
    "DTBP",
    "DMP",
    "pinBH",
    "BCF",
    "NaBArF",
    "TTMSS",
    "LiTMP",
    "AllylBr",
    "Ph2POH",
    "ADDP",
    "TEBAC",
    "MeOD",
    "13CO2",
    "13CH3I",
    "15NH3",
    "H218O",
    "DAST",
    "BSA",
    "BINOL",
    "BHT",
    "BOC-ON",
    "BocON",
    "BOP",
    "DMPU",
    "CSI",
    "DBDMH",
    "NHPI",
    "TIPS",
    "SDS",
    "TPP",
    "BOPCl",
    "BOP-Cl",
    "scCO2",
    "SCCO2",
    "SF4",
    "SF6",
    "PtBu2Me",
    "MePtBu2",
    "PtBu2Cl",
    "ClPtBu2",
    "PhPtBu2",
    "PtBu2Ph",
    "Pr(OTf)3",
    "PrCl3",
    "AgTFA",
    "fac-Ir(ppy)3",
    "CuTC",
    "IPrHCl",
    "Pd(NHC)Cl2",
];

#[test]
fn no_reagent_has_a_wrong_formula() {
    let mut wrong = Vec::new();
    let mut without = Vec::new();
    for line in SWEEP.lines() {
        let (name, mass) = line.split_once('\t').expect(line);
        let mass: f64 = mass.parse().expect(line);
        // The masses of the elements have two or three decimals here.
        let near = |f: &MolecularFormula| f.weight().is_some_and(|w| (w - mass).abs() < 0.04 + mass * 5e-5);
        for (text, amount, others) in [
            (name.to_string(), None, 0),
            (format!("{name} (5 mol%)"), Some(0.05), 0),
            (format!("{name} (1.5 eq), DMF, 80 °C, 95%"), Some(1.5), 1),
            (format!("10 mol% {name}, rt"), Some(0.1), 0),
            (format!("DMF, 12 h, {name}, 2 equiv, reflux"), Some(2.0), 1),
        ] {
            let read = read_conditions(&text);
            let own: Vec<_> = read.iter().filter(|r| others == 0 || r.name != "DMF").collect();
            let [one] = own[..] else {
                wrong.push(format!("{text:?}: {read:?}"));
                continue;
            };
            let amounts = Amounts { equivalents: amount, ..Amounts::default() };
            if one.formula.as_ref().is_some_and(|f| !near(f)) || one.amounts != amounts || read.len() != others + 1 {
                wrong.push(format!("{text:?} ({mass}): {read:?}"));
            }
            if one.formula.is_none() && !without.contains(&name) {
                without.push(name);
            }
        }
        // In a mixture, too, each part is itself or has no formula.
        for r in read_conditions(&format!("{name}/toluene (1.2 eq)")) {
            if r.name != "toluene" && r.formula.as_ref().is_some_and(|f| !near(f)) {
                wrong.push(format!("{name}/toluene ({mass}): {r:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}\n{}", wrong.len(), wrong.join("\n"));
    assert_eq!(without, NAME_ONLY);
}

/// Conditions and what is to be read of them, written down before the reader of the amounts was: `text => name
/// amounts; name amounts`, `!` where a content is stated that cannot be used, so that no mass follows.
const AMOUNTS: &str = include_str!("conditions_amounts.txt");

#[test]
fn amounts_are_right_or_blank() {
    let mut wrong = Vec::new();
    let mut lines = 0;
    for line in AMOUNTS.lines().filter(|l| !l.starts_with('#')) {
        let (text, meant) = line.split_once(" =>").expect(line);
        let text = text.replace("\\n", "\n");
        let one = |r: &WrittenReagent| {
            let a = r.amounts;
            let mut s = r.name.clone();
            let fields = [
                (a.equivalents, "eq"),
                (a.sample_mass, "g"),
                (a.percent_weight, "%"),
                (a.molarity, "M"),
                (a.volume, "mL"),
            ];
            for (value, unit) in fields {
                if let Some(v) = value {
                    s.push_str(&format!(" {}{unit}", (v * 1e6).round() / 1e6));
                }
            }
            s + if r.unclear { " !" } else { "" }
        };
        let read = read_conditions(&text).iter().map(one).collect::<Vec<_>>().join("; ");
        if read != meant.trim() {
            wrong.push(format!("{text:?}\n   gives {read}\n   not   {}", meant.trim()));
        }
        lines += 1;
    }
    assert!(wrong.is_empty(), "{} of {lines}\n{}", wrong.len(), wrong.join("\n"));
    assert!(lines >= 400, "{lines}");
}

/// Every order of `items`.
fn orders(items: &[String]) -> Vec<Vec<String>> {
    if items.is_empty() {
        return vec![Vec::new()];
    }
    let mut all = Vec::new();
    for k in 0..items.len() {
        let mut rest = items.to_vec();
        let first = rest.remove(k);
        for mut order in orders(&rest) {
            order.insert(0, first.clone());
            all.push(order);
        }
    }
    all
}

/// Whatever is said of a substance in whatever order: each value is the one written, of the one it is written
/// of, or blank. And no content is passed over without a word.
#[test]
fn no_order_of_amounts_gives_another_value() {
    #[derive(Clone, Copy, PartialEq)]
    enum Content {
        None,
        Molar(f64),
        Percent(f64),
        /// Not to be entered, whatever it is of.
        Unusable,
    }
    let contents = [
        ("", Content::None),
        ("2.5 M", Content::Molar(2.5)),
        ("0.1 M", Content::Molar(0.1)),
        ("4 N", Content::Molar(4.0)),
        ("60%", Content::Percent(60.0)),
        ("50 wt%", Content::Percent(50.0)),
        ("≤77%", Content::Unusable),
        ("70-75%", Content::Unusable),
        ("30% w/v", Content::Unusable),
        ("10 vol%", Content::Unusable),
        ("1-2 M", Content::Unusable),
        ("1,125 M", Content::Unusable),
    ];
    let names = [
        "nBuLi", "HCl", "NaH", "NaOH", "K2CO3", "TBAF", "mCPBA", "T3P", "Et3N", "PhCF3", "Pd(OAc)2", "TFA", "H2SO4",
        "H2O2", "MeNH2", "FooCat",
    ];
    let solvents = ["", "hexanes", "THF", "H2O", "mineral oil", "DMF", "EtOAc", "dioxane"];
    let amounts = [("1.1 eq", 0), ("120 mg", 1), ("5 mL", 2)];
    // All of them take minutes without optimization; then every so many is read.
    let step = if cfg!(debug_assertions) { 131 } else { 1 };
    let mut wrong = Vec::new();
    let mut read = 0;
    for name in names {
        for (content, meant) in contents {
            for solvent in solvents {
                for chosen in 0..8usize {
                    let amounts: Vec<(&str, usize)> =
                        amounts.iter().copied().filter(|(_, k)| chosen & (1 << k) != 0).collect();
                    let mut plain: Vec<String> = amounts.iter().map(|(a, _)| a.to_string()).collect();
                    let amounts_alone = plain.clone();
                    let within = if solvent.is_empty() { String::new() } else { format!(" in {solvent}") };
                    let mut dissolved = plain.clone();
                    if !content.is_empty() {
                        plain.push(content.to_string());
                        dissolved.push(format!("{content}{within}"));
                    }
                    let mut texts = Vec::new();
                    let bracket = |order: &[String]| {
                        if order.is_empty() { String::new() } else { format!(" ({})", order.join(", ")) }
                    };
                    for order in orders(&dissolved) {
                        texts.push(format!("{name}{}", bracket(&order)));
                        texts.push(format!("{name}{}", order.iter().map(|o| format!(" ({o})")).collect::<String>()));
                        texts.push(format!("{name}, {}", order.join(", ")));
                        texts.push(format!("{name} {}", order.join(" ")));
                        texts.push(format!("{} {name}", order.join(" ")));
                    }
                    for order in orders(&plain) {
                        texts.push(format!("{name}{within}{}", bracket(&order)));
                        for k in 0..=order.len() {
                            texts.push(format!("{name}{}{within}{}", bracket(&order[..k]), bracket(&order[k..])));
                            texts.push(format!("{} {name}{within}{}", order[..k].join(" "), bracket(&order[k..])));
                            texts.push(format!("{} {name}/{solvent}{}", order[..k].join(" "), bracket(&order[k..])));
                        }
                    }
                    for order in orders(&amounts_alone) {
                        texts.push(format!("{content} {name}{within}{}", bracket(&order)));
                    }
                    texts.sort();
                    texts.dedup();
                    for text in texts {
                        for text in [text.clone(), format!("{text}, DMA, 80 °C, 95%"), format!("DMA, {text}, rt")] {
                            read += 1;
                            if read % step != 0 {
                                continue;
                            }
                            let is = |v: Option<f64>, meant: Option<f64>| {
                                v.is_none_or(|v| meant.is_some_and(|m| (v - m).abs() < 1e-9))
                            };
                            let has = |k: usize, v: f64| (chosen & (1 << k) != 0).then_some(v);
                            for r in read_conditions(&text) {
                                let a = r.amounts;
                                let right = if r.name == name {
                                    let (molar, percent) = match meant {
                                        Content::Molar(m) => (Some(m), None),
                                        Content::Percent(p) => (None, Some(p)),
                                        _ => (None, None),
                                    };
                                    // Said, and not entered: no mass may follow. But one of what is no solution,
                                    // or a weak one, is the reaction's.
                                    let solution = ["nBuLi", "HCl", "NaOH", "TBAF", "H2SO4", "H2O2", "MeNH2"];
                                    let weak = matches!(meant, Content::Molar(m) if m < 0.5);
                                    let reaction = content.ends_with(['M', 'N']) && (weak || !solution.contains(&name));
                                    let passed_over = meant != Content::None
                                        && !reaction
                                        && a.molarity.is_none()
                                        && a.percent_weight.is_none()
                                        && (a.equivalents.is_some() || a.sample_mass.is_some())
                                        && r.formula.is_some()
                                        && !r.unclear;
                                    // A percentage in an item of its own at the end is a yield.
                                    let end = text.split(", DMA").next().unwrap_or(&text).trim_end_matches(", rt");
                                    let may_be_yield =
                                        [", ", " "].iter().any(|s| end.ends_with(&format!("{s}{content}")))
                                            && content.contains('%');
                                    is(a.equivalents, has(0, 1.1))
                                        && is(a.sample_mass, has(1, 0.12))
                                        && is(a.volume, has(2, 5.0))
                                        && is(a.molarity, molar)
                                        && is(a.percent_weight, percent)
                                        && (!passed_over || may_be_yield)
                                } else if r.name == solvent {
                                    is(a.volume, has(2, 5.0)) && Amounts { volume: None, ..a } == Amounts::default()
                                } else {
                                    a == Amounts::default() || r.formula.is_none()
                                };
                                if !right {
                                    wrong.push(format!("{text:?}: {r:?}"));
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{} of {read}\n{}", wrong.len(), wrong[..wrong.len().min(30)].join("\n"));
}

/// Several substances, each with numbers no other has, put together in many ways: a number is of the one it
/// was written with, or nowhere.
#[test]
fn no_amount_goes_to_another_substance() {
    let names = [
        "K2CO3", "nBuLi", "NaH", "HCl", "Et3N", "MeI", "Pd(OAc)2", "FooCat", "DMF", "THF", "H2O", "MeOH", "AcOH", "2a",
        "PhCF3", "NaOH",
    ];
    // The same every time.
    let mut state = 7u32;
    let mut any = |n: usize| {
        state = state.wrapping_mul(1_103_515_245).wrapping_add(12345);
        (state >> 16) as usize % n
    };
    let mut wrong = Vec::new();
    let all = if cfg!(debug_assertions) { 12_000 } else { 1_000_000 };
    for _ in 0..all {
        let mut chosen: Vec<&str> = Vec::new();
        while chosen.len() < 2 + any(3) {
            let name = names[any(names.len())];
            if !chosen.contains(&name) {
                chosen.push(name);
            }
        }
        let mut text = String::new();
        // For each name its equivalents, g, %, M and mL.
        let mut meant: Vec<(&str, [f64; 5])> = Vec::new();
        for (k, name) in chosen.iter().enumerate() {
            let n = (k + 1) as f64;
            let (eq, mg, percent, molar, ml) = (n + 0.1, 100.0 * n + 7.0, 10.0 * n + 3.0, n + 0.25, 2.0 * n + 0.5);
            meant.push((name, [eq, mg / 1000.0, percent, molar, ml]));
            let solvent = ["hexanes", "dioxane", "toluene", "DCM"][any(4)];
            let mut said: Vec<String> = Vec::new();
            for _ in 0..any(4) {
                said.push(match any(8) {
                    0 | 1 => format!("{eq} eq"),
                    2 => format!("{mg} mg"),
                    3 => format!("{percent}%"),
                    4 => format!("{molar} M"),
                    5 => format!("{molar} M in {solvent}"),
                    6 => format!("{percent} wt% in {solvent}"),
                    _ => format!("{ml} mL"),
                });
            }
            let list = said.join([", ", "; ", " "][any(3)]);
            // Before a name a list is parted by nothing, and a name is not run into what stands before it.
            let run_in = text.ends_with([' ', '/']) && !text.ends_with(", ") && !text.ends_with("; ");
            let bare = text.ends_with(") ") || text.ends_with(")/") || text.ends_with(" in ");
            let style = if run_in && bare { any(2) } else { any(7) };
            text += &match style {
                _ if said.is_empty() => name.to_string(),
                0 | 1 => format!("{name} ({list})"),
                2 => format!("{} {name}", said.join(" ")),
                3 => format!("{name} {list}"),
                4 => format!("{name}, {}", said.join(", ")),
                5 => format!("{name} in {solvent} ({list})"),
                _ => format!("{} {name} ({})", said[0], said[1..].join(", ")),
            };
            if k + 1 < chosen.len() {
                let separators = [", ", ", ", "; ", "\n", " + ", " and ", ", 80 °C, ", ", then ", "/", " ", " in "];
                // What a thing is in has its amounts read as the thing's, if it is a solvent.
                let next = chosen[k + 1];
                let solvent = ["DMF", "THF", "H2O", "MeOH", "AcOH"].contains(&next);
                let bracket = text.ends_with(')');
                text += separators[any(if !bracket {
                    8
                } else if solvent {
                    10
                } else {
                    11
                })];
            }
        }
        for r in read_conditions(&text) {
            let a = r.amounts;
            let own = meant.iter().find(|(name, _)| *name == r.name).map(|(_, own)| *own);
            let own = own.unwrap_or([f64::NAN; 5]);
            let read = [a.equivalents, a.sample_mass, a.percent_weight, a.molarity, a.volume];
            // Of the whole text it may be an unknown name, which is no other substance's.
            let unknown = r.formula.is_none() && !names.contains(&r.name.as_str());
            let right = read.iter().zip(own).all(|(v, own)| v.is_none_or(|v| (v - own).abs() < 1e-9));
            // The volume in the bracket behind "in water" may be the water's.
            let volume = a.volume.is_some() && Amounts { volume: None, ..a } == Amounts::default();
            let of_solvent = volume && ["hexanes", "dioxane", "toluene", "DCM"].contains(&r.name.as_str());
            if !(right || of_solvent || unknown) {
                wrong.push(format!("{text:?}: {} {a:?}", r.name));
            }
        }
    }
    assert!(wrong.is_empty(), "{} of {all}\n{}", wrong.len(), wrong[..wrong.len().min(60)].join("\n"));
}

/// What the two before could not see, having one solvent and one volume for the reagent and what it is in, and
/// no list that begins with an amount: each has its own here, and must be there.
#[test]
fn a_solution_in_a_solvent_and_amounts_first() {
    let mut wrong = Vec::new();
    let mut check = |text: String, meant: &[(&str, [Option<f64>; 4])]| {
        let read = read_conditions(&text);
        for (name, own) in meant {
            let found = read.iter().find(|r| r.name == *name).map(|r| r.amounts);
            let right = found.is_some_and(|a| {
                let values = [a.equivalents, a.percent_weight, a.molarity, a.volume];
                values.iter().zip(own).all(|(v, own)| v.is_none() || v == own)
            });
            if !right || read.len() != meant.len() {
                wrong.push(format!("{text:?}: {name} {found:?}"));
            }
        }
    };
    let contents = [
        ("2.5 M", None, Some(2.5)),
        ("2.5 M in hexanes", None, Some(2.5)),
        ("2.5 M aq.", None, Some(2.5)),
        ("60%", Some(60.0), None),
        ("60% in oil", Some(60.0), None),
        ("50 wt% in H2O", Some(50.0), None),
        ("0.1 M", None, None),
        ("≤77%", None, None),
    ];
    for name in ["nBuLi", "LDA", "TBAF", "BBr3", "NaOH", "HCl", "LiOH", "K2CO3", "NaH", "mCPBA", "HATU", "Et3N"] {
        for (content, percent, molar) in contents {
            let weak = content == "0.1 M";
            let molar = if weak { Some(0.1) } else { molar };
            for (solvent, volume) in ["THF", "MeOH", "DCM", "DMF"].iter().flat_map(|s| [(s, ""), (s, " (8 mL)")]) {
                let theirs = (!volume.is_empty()).then_some(8.0);
                let of_solvent = [None, None, None, theirs];
                let own = [Some(1.1), percent, molar, None];
                for text in [
                    format!("{name} ({content}, 1.1 eq) in {solvent}{volume}"),
                    format!("{name} (1.1 eq, {content}) in {solvent}{volume}"),
                    format!("1.1 eq {name} ({content}) in {solvent}{volume}"),
                    format!("{name} ({content}) (1.1 eq) in {solvent}{volume}, rt"),
                ] {
                    check(text, &[(name, own), (solvent, of_solvent)]);
                }
                let own = [Some(1.1), percent, molar, Some(3.0)];
                check(
                    format!("{name} ({content}, 1.1 eq, 3 mL) in {solvent}{volume}"),
                    &[(name, own), (solvent, of_solvent)],
                );
                let mixed = format!(
                    "{name} ({content}, 1.1 eq) in {solvent}/H2O (3:1{})",
                    volume.replace([' ', '('], "").replace("8mL)", ", 8 mL")
                );
                let part = |share: f64| [None, None, None, theirs.map(|v| v * share)];
                let own = [Some(1.1), percent, molar, None];
                check(mixed, &[(name, own), (solvent, part(0.75)), ("H2O", part(0.25))]);
            }
        }
    }
    let names = ["HATU", "DIPEA", "DMF", "K2CO3", "BnBr", "NaH", "MeOH", "FooCat"];
    for separator in ["\n", ", ", "; "] {
        for first in 0..names.len() {
            for count in 1..=4 {
                for unit in ["eq", "mL"] {
                    for before in ["", "0.2 M, ", "80 °C, ", "Mg, THF, rt, "] {
                        let chosen: Vec<&str> = (0..count).map(|k| names[(first + 3 * k) % names.len()]).collect();
                        let items =
                            chosen.iter().enumerate().flat_map(|(k, n)| [format!("{}.5 {unit}", k + 1), n.to_string()]);
                        let text = format!("{before}{}", items.collect::<Vec<_>>().join(separator));
                        let value = |k: usize, of: &str| (unit == of).then_some(k as f64 + 1.5);
                        let own =
                            chosen.iter().enumerate().map(|(k, n)| (*n, [value(k, "eq"), None, None, value(k, "mL")]));
                        let mut meant: Vec<_> = own.collect();
                        if before.starts_with("Mg") {
                            meant.extend([("Mg", [None; 4]), ("THF", [None; 4])]);
                        }
                        check(text, &meant);
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}\n{}", wrong.len(), wrong[..wrong.len().min(40)].join("\n"));
}

/// The compounds of a drawing: a number, some that could be a time or a mass, and some that are formulas.
fn drawn_names() -> Vec<Named> {
    let formula = MolecularFormula::parse("C9H10O").unwrap();
    let all = ["1", "2a", "3h", "1g", "C1", "S2", "rac-4", "(S)-5", "12", "DMF"].into_iter().zip(1..);
    all.map(|(name, id)| Named::new(id, name, formula.clone())).collect()
}

/// What of `text` is a compound of the drawing, by name, and what is something else.
fn own_and_others(text: &str) -> (Vec<String>, Vec<String>) {
    let (own, others): (Vec<_>, Vec<_>) =
        read_conditions_with(text, &drawn_names()).into_iter().partition(|r| r.compound.is_some());
    let names = |all: Vec<WrittenReagent>| all.into_iter().map(|r| r.name).collect();
    (names(own), names(others))
}

#[test]
fn the_names_of_the_drawing_go_before_all_else() {
    for (text, own, others) in [
        ("1 (1.2 eq), K2CO3, DMF", &["1", "DMF"][..], &["K2CO3"][..]),
        ("1", &["1"], &[]),
        ("1, 1.2 eq, THF", &["1"], &["THF"]),
        ("1 1.2 equiv", &["1"], &[]),
        ("5 mol% 1", &["1"], &[]),
        ("1) 1 (1 eq), NaH; 2) 2a", &["1", "2a"], &["NaH"]),
        // A time and a mass otherwise, and compounds here.
        ("3h (1.5 eq), rt", &["3h"], &[]),
        ("5 mol% 2a, toluene, 80 °C", &["2a"], &["toluene"]),
        ("K2CO3 and 2a", &["2a"], &["K2CO3"]),
        ("2a in THF", &["2a"], &["THF"]),
        ("2a/THF", &["2a"], &["THF"]),
        ("THF/2a", &["2a"], &["THF"]),
        ("C1 (2 eq)", &["C1"], &[]),
        ("S2", &["S2"], &[]),
        ("rac\u{2212}4 (1 eq)", &["rac-4"], &[]),
        // Behind anything else, with the space there is there.
        ("K2CO3, 1", &["1"], &["K2CO3"]),
        ("NaH; 1", &["1"], &["NaH"]),
        ("rt, 1", &["1"], &[]),
        ("H2, Pd/C, 12", &["12"], &["H2", "Pd/C"]),
        ("NaH\n1", &["1"], &["NaH"]),
        // In brackets, and joined to others.
        ("(1)", &["1"], &[]),
        ("(1) (1.2 eq)", &["1"], &[]),
        ("1 and 2a", &["1", "2a"], &[]),
        ("1 and 12", &["1", "12"], &[]),
        ("1 in THF", &["1"], &["THF"]),
        ("1 + NaH", &["1"], &["NaH"]),
        ("NaH and 1", &["1"], &["NaH"]),
        ("1 and K2CO3", &["1"], &["K2CO3"]),
        ("cat. 2a", &["2a"], &[]),
        // What is a number beside a condition is not known to be the compound, and is there.
        ("1 reflux", &[], &["1"]),
        ("1 and 3 h", &[], &["1"]),
        ("rt 1", &[], &["1"]),
        ("(S)-5 (1 eq)", &["(S)-5"], &[]),
    ] {
        let read = own_and_others(text);
        assert_eq!(
            (read.0.as_slice(), read.1.as_slice()),
            (
                &*own.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
                &*others.iter().map(|s| s.to_string()).collect::<Vec<_>>()
            ),
            "{text:?}"
        );
    }
    let amounts = read_conditions_with("1 (1.2 eq), 2a, 50 mg", &drawn_names());
    assert_eq!(amounts[0].amounts.equivalents, Some(1.2));
    assert!(amounts[1].amounts.sample_mass.is_some_and(|m| (m - 0.05).abs() < 1e-9));
}

/// The same letters where they are not the name.
#[test]
fn what_only_looks_like_a_name_of_the_drawing_is_none() {
    for text in [
        "1 atm",
        "1 h",
        "1 M HCl",
        "1 eq K2CO3",
        "1,2-dichloroethane",
        "dioxane/H2O (1:1)",
        "2 (3 h)",
        "NaOH, 1 N",
        "rt, 12 h",
        "1 bar CO",
        "12 °C",
        "3h reflux",
        "80 °C 3h",
        "1g K2CO3",
        "SC1",
        "2aa",
        "1·HCl",
        "1) K2CO3 2) THF",
        "C1-symmetric ligand",
    ] {
        assert_eq!(own_and_others(text).0, Vec::<String>::new(), "{text:?}");
        assert_eq!(read_conditions_with(text, &[]), read_conditions(text));
    }
}

/// The amounts of a compound of the drawing are read as those of anything else: right, or blank.
#[test]
fn a_name_has_its_amounts_as_any_substance_has() {
    let names = [Named::new(1, "2a", MolecularFormula::parse("C9H10O").unwrap())];
    let plain = [Named::new(1, "Q9z", MolecularFormula::parse("C9H10O").unwrap())];
    for item in AMOUNTS.lines().filter(|l| l.starts_with("Et3N") || l.starts_with("MeI")) {
        let text = item.split(" =>").next().unwrap().replace("\\n", "\n");
        let first = if text.starts_with("Et3N") { "Et3N" } else { "MeI" };
        let with = |name: &str, names: &[Named]| {
            let read = read_conditions_with(&text.replacen(first, name, 1), names);
            read.into_iter().map(|r| (r.compound, r.formula, r.amounts, r.unclear)).collect::<Vec<_>>()
        };
        assert_eq!(with("2a", &names), with("Q9z", &plain), "{text}");
    }
    let one = |text: &str| {
        let read = read_conditions_with(text, &names);
        let own = read.iter().find(|r| r.compound.is_some()).expect(text);
        (own.amounts.equivalents, own.amounts.sample_mass, own.amounts.molarity)
    };
    assert_eq!(one("2a (1.2 eq, 50 mg)"), (Some(1.2), Some(0.05), None));
    assert_eq!(one("1.2 eq 2a"), (Some(1.2), None, None));
    assert_eq!(one("2a (2-3 eq)"), (None, None, None));
    assert_eq!(one("2a, 1.2 eq"), (Some(1.2), None, None));
    assert_eq!(one("2a in THF (0.1 M)").2, None);
}

/// Names that are also numbers, elements, times and letters change nothing of what is read, but where the name
/// stands alone.
#[test]
fn names_do_not_change_what_else_is_read() {
    let formula = MolecularFormula::parse("C9H10O").unwrap();
    let names: Vec<Named> =
        ["1", "2a", "C", "Pd", "A", "3h"].iter().zip(1..).map(|(n, id)| Named::new(id, n, formula.clone())).collect();
    let (mut same, mut own) = (0, Vec::new());
    let words = |text: &str| -> Vec<String> {
        text.split(|c: char| c.is_whitespace() || ",;、()".contains(c)).map(String::from).collect()
    };
    for line in AMOUNTS.lines().filter(|l| !l.starts_with('#')) {
        let text = line.split(" =>").next().unwrap().replace("\\n", "\n");
        let (with, without) = (read_conditions_with(&text, &names), read_conditions(&text));
        if with == without {
            same += 1;
            continue;
        }
        // Only a name by itself is the drawing's.
        assert!(words(&text).iter().any(|w| ["1", "2a", "C", "Pd", "A", "3h"].contains(&w.as_str())), "{text:?}");
        assert!(with.iter().any(|r| r.compound.is_some()), "{text:?}: {with:?}");
        own.push(text);
    }
    eprintln!("{same} the same, with a name: {own:#?}");
    assert!(own.len() <= 12, "{own:#?}");
}

#[test]
fn what_is_known_as_a_whole_is_no_place_for_a_name() {
    let formula = MolecularFormula::parse("C9H10O").unwrap();
    let names: Vec<Named> = ["C", "Pd", "Al2O3", "Cu", "I", "THF"]
        .iter()
        .zip(1..)
        .map(|(n, id)| Named::new(id, n, formula.clone()))
        .collect();
    for text in
        ["Pd/C", "H2, Pd/C (10 wt%)", "10% Pd/C", "Pd/C, H2, MeOH", "Pd on C", "Rh/Al2O3", "BH3·THF", "Pd(OAc)2", "CuI"]
    {
        assert_eq!(read_conditions_with(text, &names), read_conditions(text), "{text}");
    }
    for text in ["C (1 eq)", "Pd, THF"] {
        assert!(read_conditions_with(text, &names)[0].compound.is_some(), "{text}");
    }
}

#[test]
fn names_are_written_anew_where_they_stand() {
    let formula = MolecularFormula::parse("C9H10O").unwrap();
    for (markup, old, new, want) in [
        ("2a in THF", "2a", "4", "4 in THF"),
        ("2a, 9-BBN", "2a", "5", "5, 9-BBN"),
        ("2a (2 eq)", "2a", "I2", "I2 (2 eq)"),
        ("1,2 and 1, 1 (1 eq)", "1", "7", "1,2 and 1, 7 (1 eq)"),
        ("NaH and 2a", "2a", "4", "NaH and 4"),
        ("THF/2a", "2a", "5b", "THF/5b"),
        ("K2CO3, 2a", "2a", "4", "K2CO3, 4"),
        ("rac\u{2212}4 (1 eq)", "rac-4", "5", "5 (1 eq)"),
        ("**2**a (1 eq), //rt//", "2a", "7", "**7** (1 eq), //rt//"),
        ("**2a** (1 eq)", "2a", "x_1", "**x\\_1** (1 eq)"),
        ("1 (1.1 eq), 1 M HCl, 1,2-dichloroethane, 1 h", "1", "2a", "2a (1.1 eq), 1 M HCl, 1,2-dichloroethane, 1 h"),
        ("80 \u{2103}, 2a\nK_2CO_3, 2a", "2a", "3", "80 \u{2103}, 3\nK_2CO_3, 3"),
        ("(1)", "1", "2", "(2)"),
        ("Pd/C, C", "C", "D", "Pd/C, D"),
    ] {
        let names = [Named::new(1, old, formula.clone())];
        let plain: Vec<String> = markup.split('\n').map(|l| RichText::parse(l).chars().collect()).collect();
        let spans: Vec<_> = mentions(&plain.join("\n"), &names).into_iter().map(|(_, span)| span).collect();
        assert_eq!(rewritten(markup, &spans, new), want, "{markup}");
    }
}

/// Whatever is written, names are found and written anew in it, and are the same compounds then.
#[test]
fn any_text_is_searched_and_rewritten() {
    let pieces = [
        "1",
        "2a",
        "C",
        "Pd",
        "3h",
        "/",
        " ",
        " ",
        ", ",
        ";",
        "\n",
        "(",
        ")",
        "[",
        "}",
        "{",
        "**",
        "//",
        "_",
        "^",
        "\\",
        "\u{2103}",
        "\u{2212}",
        "\u{ff11}",
        "THF",
        "NaH",
        "(1.2 eq)",
        "5 mol%",
        "h",
        "in",
        " and ",
        "+",
        "\u{b7}",
        "\u{1401}",
        "\u{89e6}\u{5a92}",
        "rt",
        "-",
        "'",
        ".",
    ];
    let formula = MolecularFormula::parse("C9H10O").unwrap();
    let names: Vec<Named> =
        ["1", "2a", "C", "Pd", "3h"].iter().zip(1..).map(|(n, id)| Named::new(id, n, formula.clone())).collect();
    let mut seed = 99u64;
    let mut random = |n: usize| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) as usize % n
    };
    let plain = |markup: &str| {
        let mut m = crate::molecule::Molecule::default();
        let id = m.add_text([0.0, 0.0], markup);
        plain_text(m.object_by_id(id).unwrap().as_text().unwrap())
    };
    let mut found = 0;
    for _ in 0..10_000 {
        let markup: String = (0..1 + random(9)).map(|_| pieces[random(pieces.len())]).collect();
        let text = plain(&markup);
        let read = read_conditions_with(&text, &names);
        assert!(
            read.iter().all(|r| !r.name.chars().any(|c| ('\u{1402}'..='\u{166c}').contains(&c))),
            "{markup:?}: {read:?}"
        );
        let was = mentions(&text, &names);
        let chars: Vec<char> = text.chars().collect();
        let mut last = 0;
        for (id, span) in &was {
            assert!(last <= span.start && span.end <= chars.len(), "{markup:?}");
            last = span.end;
            let own: String = normalized(&chars[span.clone()].iter().collect::<String>()).into_iter().collect();
            assert_eq!(own, ["1", "2a", "C", "Pd", "3h"][*id as usize - 1], "{markup:?}");
            assert!(read.iter().any(|r| r.compound == Some(*id)), "{markup:?}: {read:?}");
        }
        found += was.len();
        let spans: Vec<_> = was.iter().map(|(_, span)| span.clone()).collect();
        let new = plain(&rewritten(&markup, &spans, "Zz9"));
        let mut want = chars;
        spans.iter().rev().for_each(|s| drop(want.splice(s.clone(), "Zz9".chars())));
        assert_eq!(new, want.into_iter().collect::<String>(), "{markup:?}");
    }
    assert!(found > 500, "{found}");
}

/// How a name is written, and where, changes nothing: whether it is also a reagent, an element, a unit or a time.
#[test]
fn a_name_reads_the_same_however_it_is_written() {
    let all = [
        "NBS", "THF", "S", "I1", "I2", "Zn", "PCC", "Py", "O2", "H2", "S8", "C", "Pd", "In", "Ca", "N2", "A", "L1",
        "Et3N", "h", "g", "M", "L", "K", "rac-4", "(S)-5", "2a", "12b", "1", "7", "12", "3h", "1g", "1d", "2m",
    ];
    let mut bad = Vec::new();
    for name in all {
        let names = [Named::new(1, name, MolecularFormula::parse("C9H10O").unwrap())];
        let time = names[0].quantity;
        for (written, amount) in [
            ("@", false),
            ("@, 2 eq", true),
            ("@ 2 eq", true),
            ("@ (2 eq)", true),
            ("@(2 eq)", true),
            ("@ (2 eq, 50 mg)", true),
            ("2 eq @", true),
        ] {
            for place in [
                "@",
                "@, K2CO3",
                "K2CO3, @",
                "MeOH, @, K2CO3",
                "K2CO3; @",
                "K2CO3\n@, MeOH",
                "1) @",
                "1) @, K2CO3; 2) HCl",
                "1) @, K2CO3 2) HCl",
                "1) K2CO3; 2) @, HCl",
                "1) K2CO3 2) @; 3) HCl",
                "i) @, K2CO3; ii) HCl",
                "a) K2CO3; b) @",
                "(1) @, K2CO3",
                "step 1: @, K2CO3",
                "NaH and @",
                "@ and NaH",
                "@ + NaH",
                "NaH/@",
                "@/NaH",
                "@ in DMF",
                "@, 80 °C, 12 h",
                "80 °C, @",
                "@, 1,4-dioxane",
                "@, 9-BBN, toluene (3 mL)",
                "NaH, @, 1,2-DCE",
            ] {
                // Whose the amount is, is not told there: not of a name's any more than of another substance's.
                let apart = written == "@, 2 eq" && place.contains("@ ") | place.contains("@/");
                if apart {
                    continue;
                }
                let text = place.replace('@', &written.replace('@', name));
                let read = read_conditions_with(&text, &names);
                let (own, others): (Vec<_>, Vec<_>) = read.into_iter().partition(|r| r.compound.is_some());
                let without = read_conditions(&place.replace('@', "MeI"));
                let rest: Vec<&str> = without.iter().map(|r| r.name.as_str()).filter(|n| *n != "MeI").collect();
                let named = amount || !time || A_TIME_ALONE_IS_THE_NAME;
                let equivalents = own.first().and_then(|r| r.amounts.equivalents);
                // With two joined whose it is may not be told; then it is blank.
                let told =
                    equivalents == amount.then_some(2.0) || (equivalents.is_none() && place.contains(['+', '/']));
                let told = told || (equivalents.is_none() && (place.contains(" and ") || place.contains(" in ")));
                let others: Vec<&str> = others.iter().map(|r| r.name.as_str()).collect();
                if own.len() != usize::from(named) || !told || others != rest {
                    bad.push(format!("{text:?}: {equivalents:?} {} {others:?}, not {rest:?}", own.len()));
                }
            }
        }
    }
    assert!(bad.is_empty(), "{}:\n{}", bad.len(), bad.join("\n"));
}

/// `3h` and `1g` with nothing are what [`A_TIME_ALONE_IS_THE_NAME`] says, wherever they stand.
#[test]
fn a_time_alone_is_read_the_same_everywhere() {
    for (text, own, others) in [
        ("3h", &["3h"][..], &[][..]),
        ("1g, NaH", &["1g"], &["NaH"]),
        ("1) 3h, NaH; 2) HCl", &["3h"], &["NaH", "HCl"]),
        ("1) NaH; 2) 3h, MeI", &["3h"], &["NaH", "MeI"]),
        ("NaH and 3h", &["3h"], &["NaH"]),
        ("3h and NaH", &["3h"], &["NaH"]),
    ] {
        let own = if A_TIME_ALONE_IS_THE_NAME { own } else { &[] };
        let read = own_and_others(text);
        assert_eq!(
            (read.0.iter().map(|s| s.as_str()).collect::<Vec<_>>(), read.1.iter().map(|s| s.as_str()).collect()),
            (own.to_vec(), others.to_vec()),
            "{text}"
        );
    }
    for text in ["3h, 1.2 eq", "3h (1.2 eq)", "NaH, 3h, 1.2 eq", "1) 3h, 1.2 eq; 2) NaH", "NaH and 3h, 1.2 eq"] {
        assert_eq!(own_and_others(text).0, ["3h"], "{text}: with an amount it is the compound either way");
    }
    for text in ["rt/3h", "NaH in 3h", "reflux for 3h", "80 °C 3h", "3 h, 1.2 eq"] {
        assert!(own_and_others(text).0.is_empty(), "{text}");
    }
    // The mass of what is before it, or a compound: no equivalents of another either way.
    let read = read_conditions_with("i) 12, DIPEA; ii) 1g, DCM", &drawn_names());
    let dipea = read.iter().find(|r| r.name == "DIPEA").unwrap();
    assert_eq!(dipea.amounts.sample_mass, None, "{read:?}");
}

/// An amount that begins a step is not that of what is in the step before.
#[test]
fn an_amount_of_another_step_is_not_of_the_one_before() {
    for text in ["1) NaH; 2) 5 g", "i) NaH; ii) 5 g, DCM"] {
        assert_eq!(read_conditions(text)[0].amounts, Amounts::default(), "{text}");
    }
    assert_eq!(read_conditions("1) NaH, 5 g; 2) HCl")[0].amounts.sample_mass, Some(5.0));
}

#[test]
fn a_comma_with_a_space_ends_a_name() {
    let formula = MolecularFormula::parse("C9H10O").unwrap();
    let names: Vec<Named> =
        ["1", "2a", "3", "7", "N", "2"].iter().zip(1..).map(|(n, id)| Named::new(id, n, formula.clone())).collect();
    for (text, own, others) in [
        ("7, 1,4-dioxane", &["7"][..], &["1,4-dioxane"][..]),
        ("7, 2-MeTHF", &["7"], &["2-MeTHF"]),
        ("7, 1,2-DCE, 60 °C", &["7"], &["1,2-DCE"]),
        ("3, 9-BBN, THF", &["3"], &["9-BBN", "THF"]),
        ("2a, 9-BBN", &["2a"], &["9-BBN"]),
        ("1, L-proline", &["1"], &["L-proline"]),
        ("7, 3-Boc", &["7"], &["3-Boc"]),
        ("NaH, 7, 1,2-DCE", &["7"], &["NaH", "1,2-DCE"]),
        ("1) 7, 1,4-dioxane; 2) HCl", &["7"], &["1,4-dioxane", "HCl"]),
        ("1, 2, 1,4-dioxane", &["1", "2"], &["1,4-dioxane"]),
        // The one there with a space is a name with its locants still, or may be.
        ("1, 4-dioxane", &[], &["1, 4-dioxane"]),
        ("1, 2-dichloroethane", &[], &["1, 2-dichloroethane"]),
        ("1, 3-dimethoxybenzene", &[], &["1, 3-dimethoxybenzene"]),
        ("N, N-dimethylformamide", &[], &["N, N-dimethylformamide"]),
        ("1, 4-foobarone", &[], &["1", "4-foobarone"]),
    ] {
        let read = read_conditions_with(text, &names);
        let of = |own: bool| {
            read.iter().filter(|r| r.compound.is_some() == own).map(|r| r.name.as_str()).collect::<Vec<_>>()
        };
        assert_eq!((of(true), of(false)), (own.to_vec(), others.to_vec()), "{text}");
    }
}

/// What cannot be told to be a compound is there without a formula.
#[test]
fn a_number_of_the_drawing_is_never_left_out() {
    let formula = MolecularFormula::parse("C9H10O").unwrap();
    let names: Vec<Named> =
        ["1", "2", "3", "4", "7"].iter().zip(1..).map(|(n, id)| Named::new(id, n, formula.clone())).collect();
    for (text, want) in [
        ("3 / 4", &["3", "4"][..]),
        ("1 (1), NaH (2)", &["1"]),
        ("1,2 and 3", &["1", "2", "3"]),
        ("1,2,3", &["1", "2", "3"]),
        ("1,2", &["1", "2"]),
        ("1 2", &["1", "2"]),
        ("aq. 7 (2 M, 3 eq)", &["7"]),
        ("1,2 in THF", &["1", "2"]),
        ("1) 1 2; 2) NaH", &["1", "2"]),
        ("1,9", &["1"]),
        ("about 1", &["1"]),
    ] {
        let read = read_conditions_with(text, &names);
        for name in want {
            assert!(read.iter().any(|r| r.name == *name), "{text}: {name} in {read:?}");
        }
    }
    let aqueous = read_conditions_with("aq. 7 (2 M, 3 eq)", &names);
    assert_eq!((aqueous[0].compound, aqueous[0].amounts.equivalents), (Some(5), Some(3.0)), "{aqueous:?}");
}
