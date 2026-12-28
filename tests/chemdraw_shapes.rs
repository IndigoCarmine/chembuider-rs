//! Every kind of page shape, in documents saved by ChemDraw 26 (`fixtures/shapes`), is read and
//! drawn: none is counted as an object that is not shown.

use chembuider_rs::config::{StyleConfig, TlcDesign};
use chembuider_rs::molecule::cdx::{CdxImport, molecule_to_cdxml, read_cdx, read_cdxml};
use chembuider_rs::molecule::svg::molecule_to_svg_with;

#[track_caller]
fn all_shown(read: CdxImport) {
    assert_eq!(read.other_objects, 0, "none is left out");
    // Every one is in a new document too.
    let new = molecule_to_cdxml(&read.molecule);
    let count = |kind: &str| new.matches(kind).count();
    let kinds = ["RectangleType=", "OvalType=", "OrbitalType=", "SymbolType=", "<tlcspot"].map(count);
    assert_eq!(kinds, [17, 19, 22, 14, 3]);
    assert_eq!(count(">Rac<"), 1);
    assert_eq!(read_cdxml(&new).unwrap().other_objects, 0);
    let svg = |tlc_design| {
        let style = StyleConfig { tlc_design, ..StyleConfig::default() };
        molecule_to_svg_with(&read.molecule, &style, &Default::default()).unwrap()
    };
    let (lines, uv) = (svg(TlcDesign::Lines), svg(TlcDesign::Uv));
    assert!(lines.matches("<polygon").count() > 1000);
    // The document's plate is green under UV light only.
    let green = "rgb(150,215,130)";
    assert!(uv.contains(green) && !lines.contains(green));
}

#[test]
fn every_shape_of_a_cdxml_is_shown() {
    all_shown(read_cdxml(include_str!("fixtures/shapes/line1.cdxml")).unwrap());
    all_shown(read_cdxml(include_str!("fixtures/shapes/line06.cdxml")).unwrap());
}

#[test]
fn every_shape_of_a_cdx_is_shown() {
    all_shown(read_cdx(include_bytes!("fixtures/shapes/line1.cdx")).unwrap());
}
