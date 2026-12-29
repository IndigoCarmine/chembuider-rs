use super::*;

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
        ("2 NaOH", &["NaOH=HNaO 2eq"]),
        ("2 Mg", &["Mg=Mg 2eq"]),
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
