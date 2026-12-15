// What the writers make of flat drawings (no atom with a depth), shared by
// `tests/cdx_3d_rotate.rs` and the throw-away program that saved the golden files
// `tests/fixtures/flat_golden/*.cdx` from the commit before depths existed: those files are what
// these outputs were then, so a test comparing them shows that a flat drawing is written as
// before, byte for byte.
//
// Every output is a CDX document without its creation program (which names the version).

use chembuider_rs::molecule::cdx::{
    cdxml_document, merge_into_cdx, molecule_to_cdx_document, molecule_to_cdxml, read_cdx,
    read_cdxml,
};
use chembuider_rs::molecule::cdx_codec;
use chembuider_rs::{BondOrder, BondStereo, Molecule};

/// `bytes` (a CDX document) without its creation program.
fn without_version(bytes: &[u8]) -> Vec<u8> {
    let mut doc = cdx_codec::parse(bytes).expect("a CDX document");
    doc.props.retain(|(tag, _)| *tag != 0x0003);
    cdx_codec::write(&doc)
}

/// A flat drawing with a ring, a label, a charge, a wedge and a lone ion.
fn flat_molecule() -> Molecule {
    let mut m = Molecule::default();
    let ring: Vec<u32> = (0..6)
        .map(|k| {
            let a = std::f32::consts::TAU * k as f32 / 6.0;
            m.add_atom("C".into(), [1.5 * a.cos(), 1.5 * a.sin()], 0)
        })
        .collect();
    for k in 0..6 {
        let order = if k % 2 == 0 {
            BondOrder::Double
        } else {
            BondOrder::Single
        };
        m.add_bond(ring[k], ring[(k + 1) % 6], order);
    }
    let o = m.add_atom("O".into(), [3.0, 0.0], 0);
    m.add_bond(ring[0], o, BondOrder::Single);
    let me = m.add_atom("C".into(), [-3.0, 0.0], 0);
    let wedge = m.add_bond(ring[3], me, BondOrder::Single);
    m.bond_by_id_mut(wedge).unwrap().stereo = BondStereo::WedgeUp;
    let ph = m.add_atom("Ph".into(), [0.0, 3.0], 0);
    m.add_bond(ring[1], ph, BondOrder::Single);
    m.add_atom("Na".into(), [6.0, 0.0], 1);
    m
}

/// The outputs, by file name.
pub fn flat_outputs(fixtures: &std::path::Path) -> Vec<(&'static str, Vec<u8>)> {
    let mol = flat_molecule();
    let mut out = vec![
        ("new.cdx", without_version(&molecule_to_cdx_document(&mol))),
        (
            "new_cdxml.cdx",
            without_version(&cdx_codec::write(
                &cdxml_document(&molecule_to_cdxml(&mol)).unwrap(),
            )),
        ),
    ];
    // ChemDraw's own documents, opened and saved unedited as the app does it.
    let xml = std::fs::read_to_string(fixtures.join("chemdraw25_reaction.cdxml")).unwrap();
    let original = cdx_codec::write(&cdxml_document(&xml).unwrap());
    let read = read_cdxml(&xml).unwrap().molecule;
    out.push((
        "merge_reaction.cdx",
        without_version(&merge_into_cdx(&original, &read)),
    ));
    for (name, file) in [
        ("merge_benzene.cdx", "chemdraw26_benzene.cdx"),
        ("merge_real.cdx", "chemdraw_real.cdx"),
    ] {
        let original = std::fs::read(fixtures.join(file)).unwrap();
        let read = read_cdx(&original).unwrap().molecule;
        out.push((name, without_version(&merge_into_cdx(&original, &read))));
    }
    out
}
