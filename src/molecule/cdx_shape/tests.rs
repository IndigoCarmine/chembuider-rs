//! Every kind of page shape, read from CDXML and from CDX and drawn.

use super::*;
use crate::config::{StyleConfig, TlcDesign};
use crate::molecule::cdx::{
    cdxml_document, merge_into_cdx, molecule_to_cdx_document, molecule_to_cdxml, read_cdx, read_cdxml,
};
use crate::molecule::cdx_codec;
use crate::molecule::svg::molecule_to_svg_with;

const MM: &str = r#"LineWidth="1" BoldWidth="4" HashSpacing="2.5" CreationProgram="ChemDraw 26.0.0.6599""#;

fn xml_with(attrs: &str, page: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" ?><CDXML {attrs}><colortable><color r="1" g="1" b="1"/><color r="0" g="0" b="0"/><color r="1" g="0" b="0"/><color r="0" g="0" b="1"/></colortable><page id="1">{page}</page></CDXML>"#
    )
}

fn xml(page: &str) -> String {
    xml_with(MM, page)
}

/// The molecule and count, the same from CDXML and from CDX.
fn read_both(xml: &str) -> (Molecule, usize) {
    let a = read_cdxml(xml).unwrap();
    let b = read_cdx(&cdx_codec::write(&cdxml_document(xml).unwrap())).unwrap();
    assert_eq!(a.molecule.shapes, b.molecule.shapes, "CDXML and CDX: {xml}");
    assert_eq!(a.other_objects, b.other_objects, "{xml}");
    (a.molecule, a.other_objects)
}

type Polygon = (Vec<P>, [u8; 4]);

/// The polygons of `mol`'s shapes, in points.
fn polygons(mol: &Molecule) -> Vec<Polygon> {
    polygons_as(mol, TlcDesign::Lines)
}

fn polygons_as(mol: &Molecule, tlc: TlcDesign) -> Vec<Polygon> {
    let shapes = mol.shapes.iter().flat_map(|s| s.drawn(tlc));
    let polygon = |d: &Drawn| match &d.what {
        Shown::Polygon { points, rgba } => {
            let pt = |p: &[f32; 2]| p.map(|v| f64::from(v) * cdx::SCALE / cdx::PT);
            Some((points.iter().map(pt).collect(), *rgba))
        }
        Shown::Text { .. } => None,
    };
    shapes.filter_map(polygon).collect()
}

/// The box round `polygons`: left, top, right, bottom.
fn extent(polygons: &[Polygon]) -> [f64; 4] {
    let mut r = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    for [x, y] in polygons.iter().flat_map(|(p, _)| p) {
        r = [r[0].min(*x), r[1].min(*y), r[2].max(*x), r[3].max(*y)];
    }
    r
}

#[track_caller]
fn assert_extent(polygons: &[Polygon], want: [f64; 4], tolerance: f64) {
    let r = extent(polygons);
    assert!(r.iter().zip(want).all(|(a, b)| (a - b).abs() < tolerance), "{r:?}, not {want:?}");
}

fn area(points: &[P]) -> f64 {
    let n = points.len();
    let cross = |i: usize| points[i][0] * points[(i + 1) % n][1] - points[(i + 1) % n][0] * points[i][1];
    ((0..n).map(cross).sum::<f64>() / 2.0).abs()
}

/// One shape alone on the page, which is drawn and counted as nothing else.
#[track_caller]
fn alone(object: &str) -> Vec<Polygon> {
    let (mol, others) = read_both(&xml(object));
    assert_eq!(others, 0, "{object}");
    assert_eq!(mol.shapes.as_ref().map(|s| s.0.shapes.len()), Some(1), "{object}");
    let drawn = polygons(&mol);
    assert!(!drawn.is_empty(), "{object}");
    drawn
}

fn rect(attrs: &str) -> Vec<Polygon> {
    alone(&format!(r#"<graphic id="5" BoundingBox="100 100 160 140" GraphicType="Rectangle" {attrs}/>"#))
}

fn svg(mol: &Molecule, look: bool) -> String {
    let style = StyleConfig { chemdraw_look: look, ..Default::default() };
    molecule_to_svg_with(mol, &style, &Default::default()).expect("something is drawn")
}

const RED: [u8; 4] = [255, 0, 0, 255];

#[test]
fn rectangles_have_their_sides_corners_and_lines() {
    let plain = rect(r#"RectangleType="Plain""#);
    assert_extent(&plain, [99.5, 99.5, 160.5, 140.5], 0.01);
    assert!(plain.iter().all(|(_, c)| *c == BLACK));
    let line: f64 = plain.iter().map(|(p, _)| area(p)).sum();
    assert!((line - 200.0).abs() < 1.0, "a line 1 wide round 60 by 40: {line}");

    assert_extent(&rect(r#"RectangleType="Bold""#), [98.0, 98.0, 162.0, 142.0], 0.01);
    assert_extent(&rect(r#"RectangleType="Plain" LineWidth="2""#), [99.0, 99.0, 161.0, 141.0], 0.01);
    let dashed = rect(r#"RectangleType="Dashed""#);
    assert!(dashed.len() > 20, "{}", dashed.len());

    // The corner of a rounded one is cut: no point of it lies near the corner itself.
    let near = |polygons: &[Polygon]| {
        polygons.iter().flat_map(|(p, _)| p).map(|p| len(sub(*p, [100.0, 100.0]))).fold(f64::MAX, f64::min)
    };
    let round = rect(r#"RectangleType="RoundEdge Filled" CornerRadius="1000""#);
    assert!(near(&round) > 3.0 && near(&plain) < 1.0, "{}", near(&round));
}

#[test]
fn rectangles_are_filled_faded_shaded_and_cast_shadows() {
    let filled = rect(r#"RectangleType="Filled" color="4""#);
    assert_eq!(filled.len(), 1);
    assert_eq!(filled[0].1, RED);
    assert_extent(&filled, [100.0, 100.0, 160.0, 140.0], 0.01);
    assert!((area(&filled[0].0) - 2400.0).abs() < 1.0);

    let faded = rect(r#"RectangleType="Plain" color="4" FadePercent="300""#);
    assert_eq!(faded[0].1, [255, 179, 179, 255], "30 % of red over white, inside");
    assert!(faded[1..].iter().all(|(_, c)| *c == RED), "its line is not faded");

    let shaded = rect(r#"RectangleType="Shaded" color="4""#);
    let green: Vec<u8> = shaded.iter().map(|(_, c)| c[1]).collect();
    // From red to nearly white, and its line in red over that.
    let (line, light) = green.split_last().unwrap();
    assert!(light.is_sorted() && light[0] == 0 && *light.last().unwrap() > 240 && *line == 0, "{green:?}");
    assert_extent(&shaded, [99.5, 99.5, 160.5, 140.5], 0.01);

    let shadow = rect(r#"RectangleType="Shadow" ShadowSize="600""#);
    assert_extent(&shadow, [99.5, 99.5, 166.0, 146.0], 0.01);
    let cast: Vec<_> = shadow.iter().filter(|(_, c)| c[3] < 255).collect();
    // Only beside the rectangle, whose inside stays clear.
    assert!((cast.iter().map(|(p, _)| area(p)).sum::<f64>() - (2400.0 - 54.0 * 34.0)).abs() < 1.0);
}

#[test]
fn rectangles_and_ovals_turn_with_their_axes() {
    let axes = |c: &str, a: &str, b: &str| format!(r#"Center3D="{c}" MajorAxisEnd3D="{a}" MinorAxisEnd3D="{b}""#);
    // Half sides 50 and 25, turned by the 3-4-5 angle.
    let turned = axes("200 200 0", "240 230 0", "185 220 0");
    let r = alone(&format!(
        r#"<graphic id="5" BoundingBox="0 0 1 1" GraphicType="Rectangle" RectangleType="Filled" {turned}/>"#
    ));
    assert_extent(&r, [145.0, 150.0, 255.0, 250.0], 0.01);
    let o = alone(&format!(
        r#"<graphic id="5" BoundingBox="240 230 200 200" GraphicType="Oval" OvalType="Filled" {turned}/>"#
    ));
    let (x, y) = (40f64.hypot(15.0), 30f64.hypot(20.0));
    assert_extent(&o, [200.0 - x, 200.0 - y, 200.0 + x, 200.0 + y], 0.1);
}

fn oval(attrs: &str) -> Vec<Polygon> {
    alone(&format!(
        r#"<graphic id="5" BoundingBox="130 100 100 100" GraphicType="Oval" {attrs} Center3D="100 100 0" MajorAxisEnd3D="130 100 0" MinorAxisEnd3D="100 120 0"/>"#
    ))
}

#[test]
fn ovals_take_every_type() {
    assert_extent(&oval(r#"OvalType="""#), [69.5, 79.5, 130.5, 120.5], 0.05);
    assert_extent(&oval(r#"OvalType="Bold""#), [68.0, 78.0, 132.0, 122.0], 0.05);
    assert_extent(&oval(r#"OvalType="Shadowed" ShadowSize="600""#), [69.5, 79.5, 136.0, 126.0], 0.05);
    assert!(oval(r#"OvalType="Dashed""#).len() > 20);
    let filled = oval(r#"OvalType="Filled" color="4""#);
    assert_eq!((filled.len(), filled[0].1), (2, RED), "ChemDraw draws a filled oval's line too");
    assert!((area(&filled[0].0) - std::f64::consts::PI * 600.0).abs() < 10.0);
    assert_extent(&filled, [69.5, 79.5, 130.5, 120.5], 0.05);
    let shaded = oval(r#"OvalType="Shaded" color="4""#);
    assert!(shaded.len() > 10 && shaded[0].1 == RED);
    // A circle's radius is its first axis; without axes, its two points say all.
    assert_extent(&oval(r#"OvalType="Circle Filled""#), [70.0, 70.0, 130.0, 130.0], 0.05);
    let two = alone(r#"<graphic id="5" BoundingBox="130 100 100 100" GraphicType="Oval" OvalType="Circle Filled"/>"#);
    assert_extent(&two, [70.0, 70.0, 130.0, 130.0], 0.05);
}

#[test]
fn lines_take_every_type() {
    let line =
        |attrs: &str| alone(&format!(r#"<graphic id="5" BoundingBox="150 100 100 100" GraphicType="Line" {attrs}/>"#));
    assert_extent(&line(""), [100.0, 99.5, 150.0, 100.5], 0.01);
    assert_extent(&line(r#"LineType="Bold""#), [100.0, 98.0, 150.0, 102.0], 0.01);
    let dashed = line(r#"LineType="Dashed""#);
    assert!((9..=11).contains(&dashed.len()), "{}", dashed.len());
    let wavy = extent(&line(r#"LineType="Wavy""#));
    assert!(wavy[1] < 99.0 && wavy[3] > 101.0, "{wavy:?}");
}

#[test]
fn arcs_bend_the_way_their_angle_says() {
    // From (100, 100) half round the centre to (150, 100): below for a positive angle.
    let arc = |angle: i32| {
        alone(&format!(r#"<graphic id="5" BoundingBox="150 100 125 100" GraphicType="Arc" AngularSize="{angle}"/>"#))
    };
    let (a, b) = (extent(&arc(180)), extent(&arc(-180)));
    let below = |r: [f64; 4]| r[3] > 125.0 && r[1] > 99.0;
    let above = |r: [f64; 4]| r[1] < 75.0 && r[3] < 101.0;
    assert!(below(a) && above(b) || above(a) && below(b), "{a:?} {b:?}");
    assert_extent(&arc(360), [99.5, 74.5, 150.5, 125.5], 0.1);
}

#[test]
fn every_orbital_is_drawn_about_its_centre() {
    let orbital = |t: &str| {
        alone(&format!(
            r#"<graphic id="5" BoundingBox="100 70 100 100" GraphicType="Orbital" OrbitalType="{t}" color="4" Center3D="100 100 0" MajorAxisEnd3D="100 70 0" MinorAxisEnd3D="130 100 0"/>"#
        ))
    };
    for t in [
        "s",
        "oval",
        "lobe",
        "p",
        "hybridPlus",
        "hybridMinus",
        "dz2Plus",
        "dz2Minus",
        "dxy",
        "sShaded",
        "ovalShaded",
        "lobeShaded",
        "pShaded",
        "sFilled",
        "ovalFilled",
        "lobeFilled",
        "pFilled",
        "hybridPlusFilled",
        "hybridMinusFilled",
        "dz2PlusFilled",
        "dz2MinusFilled",
        "dxyFilled",
    ] {
        let drawn = orbital(t);
        let r = extent(&drawn);
        assert!((r[1] - 70.0).abs() < 1.0, "{t} reaches the end of its axis: {r:?}");
        assert!(r[0] >= 69.0 && r[2] <= 131.0 && r[3] <= 131.0, "{t}: {r:?}");
        // Its line in the document's red, but for the parts in the other phase.
        let one = ["s", "oval", "lobe"].contains(&t.trim_end_matches("Filled").trim_end_matches("Shaded"));
        let blue = [30, 80, 200, 255];
        assert!(drawn.iter().any(|(_, c)| *c == RED), "{t}");
        assert_eq!(drawn.iter().any(|(_, c)| *c == blue), !one, "{t}");
        // One without a phase is all but white inside.
        let deep = drawn.iter().any(|(p, c)| c[1] < 200 && area(p) > 60.0 && convexish(p));
        assert_eq!(deep, !["s", "oval", "lobe"].contains(&t), "{t}");
    }
}

/// The other phase of a blue is red, and of a grey white; a translucent orbital lets what is
/// behind it through evenly.
#[test]
fn the_other_phase_of_an_orbital_goes_by_its_colour() {
    let p = |attrs: &str| {
        alone(&format!(
            r#"<graphic id="5" BoundingBox="100 70 100 100" GraphicType="Orbital" OrbitalType="p" {attrs}/>"#
        ))
    };
    // The middle of the lower lobe, the other phase, by what is drawn there last.
    let lower = |drawn: &[Polygon]| {
        let on = |p: &[P]| p.iter().any(|q| q[1] > 101.0) && convexish(p);
        drawn.iter().rfind(|(q, _)| on(q)).unwrap().1
    };
    let blue = lower(&p(r#"color="5""#));
    assert!(blue[0] > blue[1] && blue[0] > blue[2], "{blue:?}");
    assert_eq!(lower(&p("")), [255; 4]);
    let clear = p(r#"color="5" alpha="32768""#);
    assert_eq!(clear.iter().filter(|(q, _)| convexish(q)).count(), 2, "one polygon to a lobe");
    assert!(clear.iter().all(|(_, c)| c[3] < 255));
}

/// Whether `points` fill most of the box round them, as a filled shape does and a line does not.
fn convexish(points: &[P]) -> bool {
    let r = extent(&[(points.to_vec(), BLACK)]);
    area(points) > 0.45 * (r[2] - r[0]) * (r[3] - r[1])
}

#[test]
fn loose_brackets_of_every_shape_are_drawn() {
    let bracket = |t: &str, bounds: &str| {
        // Red, for the look draws a plain round one by itself.
        alone(&format!(r#"<graphic id="5" BoundingBox="{bounds}" GraphicType="Bracket" BracketType="{t}" color="4"/>"#))
    };
    for t in ["RoundPair", "SquarePair", "CurlyPair"] {
        let r = extent(&bracket(t, "100 100 150 160"));
        assert!(r[0] < 100.0 && r[2] > 150.0 && r[0] > 85.0 && r[2] < 165.0, "{t}: {r:?}");
        // The ends of ChemDraw's round pair lean over by about a line's width.
        assert!((r[1] - 100.0).abs() < 1.0 && (r[3] - 160.0).abs() < 1.25, "{t}: {r:?}");
    }
    for t in ["Round", "Square", "Curly"] {
        let left = extent(&bracket(t, "100 160 100 100"));
        let right = extent(&bracket(t, "100 100 100 160"));
        // Mirror images about the line of their ends; the round ones are leant a little, each its
        // own way.
        let near = if t == "Round" { 1.0 } else { 0.1 };
        assert!((left[0] + right[2] - 200.0).abs() < near, "{t}: {left:?} {right:?}");
        assert!((left[2] + right[0] - 200.0).abs() < near, "{t}: {left:?} {right:?}");
    }
    let (square, round) = (extent(&bracket("Square", "100 160 100 100")), extent(&bracket("Round", "100 160 100 100")));
    assert!(square[2] > 101.0 && round[0] < 95.0, "lips to the right, a bow to the left: {square:?} {round:?}");
}

#[test]
fn every_symbol_is_drawn_at_its_place() {
    for t in [
        "LonePair",
        "Electron",
        "RadicalCation",
        "RadicalAnion",
        "CirclePlus",
        "CircleMinus",
        "Dagger",
        "DoubleDagger",
        "Plus",
        "Minus",
        "LonePairBar",
    ] {
        let drawn =
            alone(&format!(r#"<graphic id="5" BoundingBox="100 100 100 110" GraphicType="Symbol" SymbolType="{t}"/>"#));
        let r = extent(&drawn);
        // A lone pair has a dot of 20/9 at each of its points and its bar is
        // as long, a radical ion its
        // circled sign about the second one.
        let below = match t {
            "LonePair" | "LonePairBar" => 112.3,
            "RadicalCation" | "RadicalAnion" => 115.0,
            _ => 111.0,
        };
        assert!(r[0] > 90.0 && r[2] < 110.0 && r[1] > 90.0 && r[3] < below, "{t}: {r:?}");
    }
    for (t, text) in [("Racemic", "Rac"), ("Absolute", "Abs"), ("Relative", "Rel")] {
        let xml =
            xml(&format!(r#"<graphic id="5" BoundingBox="100 100 100 110" GraphicType="Symbol" SymbolType="{t}"/>"#));
        let (mol, others) = read_both(&xml);
        assert_eq!(others, 0);
        // The word in a frame.
        let drawn = mol.shapes.as_ref().unwrap().drawn(TlcDesign::Lines);
        let words: Vec<_> =
            drawn.iter().filter(|d| matches!(&d.what, Shown::Text { text: s, .. } if s == text)).collect();
        assert!(words.len() == 1 && drawn.len() > 1, "{t}");
        for look in [true, false] {
            // The SVG has a text for every character.
            let svg = svg(&mol, look);
            let shown: String = svg.split("</text>").filter_map(|s| s.rsplit_once('>')).map(|(_, c)| c).collect();
            assert_eq!(shown, text, "look {look}");
        }
    }
}

#[test]
fn a_charge_symbol_is_drawn_only_where_its_atom_shows_no_charge() {
    let xml = xml(
        r#"<fragment id="2"><n id="3" p="100 100" Element="7" Charge="1" NumHydrogens="0"/><graphic id="5" BoundingBox="108 92 108 98" GraphicType="Symbol" SymbolType="CirclePlus"><represent attribute="Charge" object="3"/></graphic></fragment>"#,
    );
    let (mol, others) = read_both(&xml);
    assert_eq!(others, 0);
    let drawn = mol.shapes.as_ref().unwrap().drawn(TlcDesign::Lines);
    assert!(!drawn.is_empty() && drawn.iter().all(|d| d.when == When::InLook));
}

const CURVE: &str = "100 120 100 120 110 100 130 100 140 120 150 140 180 120 180 120 180 120";

fn curve(attrs: &str) -> Vec<Polygon> {
    alone(&format!(r#"<curve id="5" CurvePoints="{CURVE}" {attrs}/>"#))
}

#[test]
fn curves_are_lines_and_areas() {
    let open = extent(&curve(""));
    assert!(open[0] > 99.0 && open[2] < 181.0 && open[1] > 100.0 && open[3] < 140.0, "{open:?}");
    let widest = |p: &[Polygon]| p.iter().map(|(p, _)| area(p)).sum::<f64>();
    let ratio = widest(&curve(r#"CurveType="4""#)) / widest(&curve(""));
    assert!((3.5..4.5).contains(&ratio), "bold is 4 for a line of 1: {ratio}");
    assert!(curve(r#"CurveType="2""#).len() > 10, "dashed");
    let doubled = extent(&curve(r#"CurveType="512" CurveSpacing="600""#));
    assert!(doubled[1] < open[1] - 2.0, "two lines, on either side: {doubled:?}");
    let filled = curve(r#"CurveType="129" color="4""#);
    assert_eq!((filled.len(), filled[0].1), (1, RED));
    let shaded = curve(r#"CurveType="257" color="4""#);
    assert!(shaded.len() > 10 && shaded[0].1 == RED);
    let faded = curve(r#"CurveType="1" color="4" FadePercent="300""#);
    assert_eq!(faded[0].1, [255, 179, 179, 255]);
}

#[test]
fn a_curve_of_one_point_is_nothing_and_a_loop_on_one_is_drawn() {
    let (mol, others) = read_both(&xml(r#"<curve id="5" CurveType="1" CurvePoints="10 10 10 10 10 10"/>"#));
    assert!(mol.shapes.is_none() && others == 0);
    let r = extent(&alone(r#"<curve id="5" CurveType="129" CurvePoints="80 70 100 100 120 70"/>"#));
    assert!(r[0] < 98.0 && r[2] > 102.0 && r[1] < 80.0, "{r:?}");
}

fn arrow(attrs: &str) -> Vec<Polygon> {
    alone(&format!(
        r#"<arrow id="5" HeadSize="1000" ArrowheadCenterSize="875" ArrowheadWidth="250" {attrs} Head3D="160 100 0" Tail3D="100 100 0"/>"#
    ))
}

#[test]
fn arrows_the_editor_has_no_kind_for_are_drawn() {
    let plain = arrow("");
    assert_extent(&plain, [100.0, 99.5, 160.0, 100.5], 0.01);
    let both = arrow(r#"ArrowheadHead="Full" ArrowheadTail="Full" ArrowheadType="Solid""#);
    assert_extent(&both, [100.0, 97.5, 160.0, 102.5], 0.6);
    assert!(both.len() >= 3, "a line and two heads");

    let hollow = r#"ArrowheadHead="Full" ArrowheadType="Hollow" ArrowShaftSpacing="800""#;
    let outline = extent(&arrow(hollow));
    assert!(outline[1] < 95.0 && outline[3] > 105.0, "a block arrow: {outline:?}");
    let filled = arrow(&format!(r#"{hollow} FillType="Solid" color="4""#));
    assert!(filled.iter().any(|(p, c)| *c == RED && area(p) > 300.0));
    assert!(arrow(&format!(r#"{hollow} FillType="Shaded" color="4""#)).len() > 10);

    let angle = arrow(r#"ArrowheadHead="Full" ArrowheadType="Angle" ArrowShaftSpacing="400""#);
    let shafts = extent(&angle);
    assert!(shafts[1] < 98.0 && shafts[3] > 102.0, "two shafts: {shafts:?}");
}

#[test]
fn tlc_plates_have_their_plate_lines_and_spots() {
    let plate = |spot: &str| {
        alone(&format!(
            r#"<tlcplate id="5" TopLeft="100 100" TopRight="150 100" BottomRight="150 200" BottomLeft="100 200" OriginFraction="0.1" SolventFrontFraction="0.1" ShowOrigin="yes" ShowSolventFront="yes" ShowBorders="yes"><tlclane id="6">{spot}</tlclane></tlcplate>"#
        ))
    };
    let empty = plate("");
    assert_extent(&empty, [99.5, 99.5, 150.5, 200.5], 0.6);
    let spot = plate(r#"<tlcspot id="7" Rf="0.5" Width="8" Height="8" CurveType="128" color="4"/>"#);
    let red: Vec<Polygon> = spot.into_iter().filter(|(_, c)| *c == RED).collect();
    assert_eq!(red.len(), 1, "the line round it");
    // Half way from the origin (190) to the front (110), in the middle of the only lane.
    assert_extent(&red, [121.0, 146.0, 129.0, 154.0], 0.6);
}

/// Under UV light the plate is green to its edge, and a spot of any colour dark, in its place.
#[test]
fn a_tlc_plate_has_a_design_for_uv_light() {
    let xml = xml(
        r#"<tlcplate id="5" TopLeft="100 100" TopRight="150 100" BottomRight="150 200" BottomLeft="100 200" OriginFraction="0.1" SolventFrontFraction="0.1" ShowBorders="yes"><tlclane id="6"><tlcspot id="7" Rf="0.5" Width="8" Height="8" CurveType="128" color="4"/></tlclane></tlcplate>"#,
    );
    let (mol, _) = read_both(&xml);
    let uv = polygons_as(&mol, TlcDesign::Uv);
    let lines = polygons_as(&mol, TlcDesign::Lines);
    assert!(extent(&uv).iter().zip(extent(&lines)).all(|(a, b)| (a - b).abs() < 1e-6), "the same size");
    assert_eq!(uv[0].1, [150, 215, 130, 255]);
    assert_extent(&uv[..1], [100.0, 100.0, 150.0, 200.0], 0.01);
    assert!(uv.iter().all(|(_, c)| *c != RED));
    let dark: Vec<Polygon> = uv.into_iter().filter(|(_, c)| c[1] < 60 && c[2] > 70).collect();
    assert!(!dark.is_empty());
    let [left, top, right, bottom] = extent(&dark);
    assert!(((left + right) / 2.0 - 125.0).abs() < 0.01 && ((top + bottom) / 2.0 - 150.0).abs() < 0.01);
}

/// The table: what ChemDraw shows but the editor does not is counted, what only records
/// something is not.
#[test]
fn the_count_is_what_chemdraw_shows_and_the_editor_does_not() {
    for (object, count) in [
        (r#"<table id="5" BoundingBox="0 0 10 10"/>"#, 1),
        (r#"<embeddedobject id="5" BoundingBox="0 0 10 10"/>"#, 1),
        (r#"<spectrum id="5" BoundingBox="0 0 10 10"/>"#, 1),
        (r#"<bioshape id="5" BoundingBox="0 0 10 10"/>"#, 1),
        (r#"<table id="5" Visible="no" BoundingBox="0 0 10 10"/>"#, 0),
        (r#"<scheme id="5"><step id="6"/></scheme>"#, 0),
        (r#"<annotation id="5" Keyword="a" Content="b"/>"#, 0),
        (r#"<bracketedgroup id="5" BracketUsage="Unspecified"/>"#, 0),
        (r#"<graphic id="5" BoundingBox="0 0 10 10" GraphicType="Undefined"/>"#, 0),
        (r#"<graphic id="5" BoundingBox="0 0 10 10" GraphicType="Line" Visible="no"/>"#, 0),
        // A type no reader knows, and a graphic that says nothing of where it is.
        (r#"<graphic id="5" BoundingBox="0 0 10 10" GraphicType="Bracket" BracketType="6"/>"#, 1),
        (r#"<graphic id="5" GraphicType="Rectangle"/>"#, 1),
    ] {
        for object in [object.to_owned(), format!(r#"<group id="4">{object}</group>"#)] {
            let (mol, others) = read_both(&xml(&object));
            assert_eq!(others, count, "{object}");
            assert!(mol.shapes.is_none(), "{object}");
        }
    }
}

#[test]
fn a_superseded_graphic_is_its_arrow() {
    let both = r#"<graphic id="4" SupersededBy="5" BoundingBox="160 100 100 100" GraphicType="Line"/><arrow id="5" Head3D="160 100 0" Tail3D="100 100 0"/>"#;
    assert_eq!(alone(both).len(), 1);
    // Of an arrow that is not there, the graphic is what is left.
    let left = r#"<graphic id="4" SupersededBy="5" BoundingBox="160 100 100 100" GraphicType="Line"/>"#;
    assert_eq!(alone(left).len(), 1);
}

/// A rectangle behind and one over a structure, with plain rounded box and round bracket that
/// ChemDraw's look draws itself.
fn page() -> String {
    r#"<fragment id="2" Z="5"><n id="3" p="100 100" Z="5"/><n id="4" p="114.4 100" Z="6"/><b id="5" Z="7" B="3" E="4"/></fragment>
<graphic id="10" Z="9" BoundingBox="60 90 110 110" GraphicType="Rectangle" RectangleType="Filled" color="4"/>
<graphic id="11" Z="1" BoundingBox="90 90 300 110" GraphicType="Rectangle" RectangleType="Filled" color="5"/>
<graphic id="12" Z="2" BoundingBox="40 40 120 160" GraphicType="Rectangle" RectangleType="RoundEdge" CornerRadius="600"/>
<graphic id="13" Z="3" BoundingBox="30 160 30 40" GraphicType="Bracket" BracketType="Round"/>"#
        .to_owned()
}

#[test]
fn shapes_are_stacked_about_the_structures() {
    let (mol, _) = read_both(&xml(&page()));
    let shapes = &mol.shapes.as_ref().unwrap().0.shapes;
    assert_eq!(
        shapes.iter().map(|s| (s.z, s.over)).collect::<Vec<_>>(),
        [(1, false), (2, false), (3, false), (9, true)]
    );
    // Without the black shapes, what lies between the two coloured ones is the structure.
    let two = page().lines().take(3).collect::<String>();
    let (mol, _) = read_both(&xml(&two));
    for look in [true, false] {
        let svg = svg(&mol, look);
        let drawn: Vec<&str> =
            svg.split('<').filter(|e| ["polygon", "line", "path"].iter().any(|t| e.starts_with(t))).collect();
        assert!(drawn.len() > 2, "{drawn:?}");
        assert!(drawn[0].contains("rgb(0,0,255)"), "look {look}: {drawn:?}");
        assert!(drawn[drawn.len() - 1].contains("rgb(255,0,0)"), "look {look}: {drawn:?}");
    }
}

#[test]
fn every_shape_is_drawn_once_in_either_look_and_in_any_programs_document() {
    let (mol, others) = read_both(&xml(&page()));
    assert_eq!(others, 0);
    let whens = |m: &Molecule| m.shapes.as_ref().unwrap().0.shapes.iter().map(|s| s.when).collect::<Vec<_>>();
    assert_eq!(whens(&mol), [When::Always, When::NotInLook, When::NotInLook, When::Always]);
    let mut without = mol.clone();
    without.shapes = None;
    let polygons = |m: &Molecule, look: bool| svg(m, look).matches("<polygon").count();
    // Of the four, the look draws two itself; the other style has none of them on its own.
    assert_eq!(polygons(&mol, true), polygons(&without, true) + 2);
    assert!(polygons(&mol, false) >= polygons(&without, false) + 4);

    // Another program's document has no look, so all of it is drawn here, whatever the setting.
    let (other, others) = read_both(&xml_with(r#"LineWidth="1""#, &page()));
    assert!(other.look.is_none() && others == 0);
    assert_eq!(whens(&other), [When::Always; 4]);
    assert_eq!(svg(&other, true).matches("rgb(255,0,0)").count(), 1);
}

#[test]
fn pictures_reach_round_the_shapes() {
    let size = |m: &Molecule, look: bool| {
        let svg = svg(m, look);
        let n = |key: &str| -> f32 { svg.split(key).nth(1).unwrap().split('"').next().unwrap().parse().unwrap() };
        [n("width=\""), n("height=\"")]
    };
    for look in [true, false] {
        let (small, _) = read_both(&xml(r#"<graphic id="1" BoundingBox="0 0 100 50" GraphicType="Rectangle"/>"#));
        let (large, _) = read_both(&xml(r#"<graphic id="1" BoundingBox="0 0 300 150" GraphicType="Rectangle"/>"#));
        let (a, b) = (size(&small, look), size(&large, look));
        // 200 by 100 points more, at the pictures' scale.
        let px = |pt: f32| pt * (cdx::PT / cdx::SCALE) as f32 * crate::widget::SCALE_FACTOR;
        assert!((b[0] - a[0] - px(200.0)).abs() <= 2.0 && (b[1] - a[1] - px(100.0)).abs() <= 2.0, "{a:?} {b:?}");
    }
}

#[test]
fn shapes_alone_are_a_picture_but_nothing_to_edit() {
    let (mol, _) = read_both(&xml(r#"<graphic id="1" BoundingBox="0 0 100 50" GraphicType="Rectangle"/>"#));
    assert!(mol.is_blank() && !mol.draws_nothing());
    #[cfg(windows)]
    assert!(crate::molecule::image::preview_png(&mol, 200).is_some());
    assert!(Molecule::default().draws_nothing());
}

/// Saved with the structure edited, the shapes' objects are what they were, and show again.
#[test]
fn saving_keeps_the_objects_as_they_were() {
    let doc = cdxml_document(&xml(&format!(
        r#"{}<curve id="20" CurvePoints="{CURVE}" CurveType="129"/><table id="21" BoundingBox="0 0 10 10"/>"#,
        page()
    )))
    .unwrap();
    let original = cdx_codec::write(&doc);
    let import = read_cdx(&original).unwrap();
    assert_eq!(import.other_objects, 1, "the table");
    let mut mol = import.molecule;
    let n = mol.add_atom("N".into(), [20.0, 20.0], 0);
    mol.add_bond(mol.atoms[0].id, n, crate::molecule::BondOrder::Single);
    let saved = merge_into_cdx(&original, &mol);
    let after = cdx_codec::parse(&saved).unwrap();
    let find = |doc: &CdxObject, id: u32, tag: u16| {
        let page = doc.children.iter().find(|c| c.tag == cdx::OBJ_PAGE).unwrap();
        page.children.iter().filter(|c| c.id == id && c.tag == tag).cloned().collect::<Vec<_>>()
    };
    let kept =
        [(10, OBJ_GRAPHIC), (11, OBJ_GRAPHIC), (12, OBJ_GRAPHIC), (13, OBJ_GRAPHIC), (20, OBJ_CURVE), (21, 0x8016)];
    for (id, tag) in kept {
        let was = find(&doc, id, tag);
        assert_eq!(was.len(), 1, "{id}");
        assert_eq!(find(&after, id, tag), was, "object {id}");
    }
    let again = read_cdx(&saved).unwrap();
    assert_eq!(again.other_objects, 1);
    assert_eq!(polygons(&again.molecule), polygons(&mol));
}

/// A new document, CDXML or CDX, has every shape as the kind of object it was, drawn the same:
/// in its colour and line, at its place about the structure, and in the stack.
#[test]
fn a_new_document_has_the_shapes() {
    let theirs = r#"<fragment id="2" Z="5"><n id="3" p="100 100" Z="5"/><n id="4" p="114.4 100" Z="6"/><b id="5" Z="7" B="3" E="4"/></fragment>
<group id="6" color="5"><graphic id="7" Z="9" BoundingBox="100 76 100 100" GraphicType="Orbital" OrbitalType="p"/></group>
<graphic id="8" Z="1" BoundingBox="150 76 150 100" GraphicType="Orbital" OrbitalType="dxyFilled" color="4" LineWidth="2"/>
<graphic id="9" Z="2" BoundingBox="40 40 120 160" GraphicType="Rectangle" RectangleType="Dashed" alpha="32768"/>
<curve id="10" Z="3" CurvePoints="40 40 40 40 60 80 80 80 90 60 90 60" CurveType="0"/>
<arrow id="11" Z="4" ArrowheadHead="Full" ArrowheadType="Hollow" ArrowShaftSpacing="400" Head3D="90 50 0" Tail3D="50 50 0"/>
<tlcplate id="12" Z="10" TopLeft="200 100" TopRight="250 100" BottomRight="250 200" BottomLeft="200 200" OriginFraction="0.1" SolventFrontFraction="0.1" ShowOrigin="yes" ShowSolventFront="yes" ShowBorders="yes" color="5"><tlclane id="13"><tlcspot id="14" Rf="0.5" Width="8" Height="8" CurveType="128" color="4"/></tlclane><tlclane id="15"><tlcspot id="16" Rf="0.25" Tail="4" Width="8" Height="6" ShowRf="yes"/></tlclane></tlcplate>"#;
    // One beside the page's edge is moved, everything else with it.
    for (page, moves) in [(theirs.to_owned(), false), (theirs.replace("\"40 40 120 160\"", "\"-20 10 120 160\""), true)]
    {
        let (mol, others) = read_both(&xml(&page));
        assert_eq!((others, mol.shapes.as_ref().unwrap().0.shapes.len()), (0, 6));
        let text = molecule_to_cdxml(&mol);
        for kind in ["OrbitalType=\"p\"", "OrbitalType=\"dxyFilled\"", "<tlcplate", "<tlcspot", "<curve", "<arrow"] {
            assert!(text.contains(kind), "{kind}");
        }
        for read in [read_cdxml(&text).unwrap(), read_cdx(&molecule_to_cdx_document(&mol)).unwrap()] {
            assert_eq!(read.other_objects, 0);
            let new = &read.molecule;
            let by = [0, 1].map(|k| f64::from(new.atoms[0].pos[k] - mol.atoms[0].pos[k]) * cdx::SCALE / cdx::PT);
            assert_eq!(by[0] > 1.0 && by[1] > 1.0, moves, "{by:?}");
            for tlc in [TlcDesign::Lines, TlcDesign::Uv] {
                let (was, is) = (polygons_as(&mol, tlc), polygons_as(new, tlc));
                assert_eq!(was.len(), is.len());
                for ((p, c), (q, d)) in was.iter().zip(&is) {
                    assert_eq!((c, p.len()), (d, q.len()));
                    assert!(p.iter().zip(q).all(|(p, q)| len(sub(add(*p, by, 1.0), *q)) < 0.01), "{p:?} {q:?}");
                }
            }
            let over = |m: &Molecule| m.shapes.as_ref().unwrap().0.shapes.iter().map(|s| s.over).collect::<Vec<_>>();
            assert_eq!(over(new), over(&mol));
            // And again from there.
            assert_eq!(read_cdxml(&molecule_to_cdxml(new)).unwrap().molecule.shapes, new.shapes);
        }
    }
}

/// The atoms of a new document show their charges, so a symbol for one is not written too; and
/// one with shapes alone is a document as well.
#[test]
fn a_new_document_has_no_charge_twice() {
    let (mol, _) = read_both(&xml(
        r#"<fragment id="2"><n id="3" p="100 100" Element="7" Charge="1" NumHydrogens="0"/><graphic id="5" BoundingBox="108 92 108 98" GraphicType="Symbol" SymbolType="CirclePlus"><represent attribute="Charge" object="3"/></graphic></fragment>"#,
    ));
    assert!(mol.shapes.is_some());
    let text = molecule_to_cdxml(&mol);
    assert!(!text.contains("<graphic") && text.contains("Charge=\"1\""), "{text}");

    let (mol, _) =
        read_both(&xml(r#"<graphic id="1" BoundingBox="100 70 100 100" GraphicType="Orbital" OrbitalType="s"/>"#));
    assert!(read_cdxml(&molecule_to_cdxml(&mol)).unwrap().molecule.shapes.is_some());
}

/// Broken input is counted or left out, and never drawn at no place.
#[test]
fn broken_numbers_do_not_reach_the_picture() {
    let mut doc = cdxml_document(&xml(&format!(r#"<curve id="5" CurvePoints="{CURVE}"/>"#))).unwrap();
    let page = doc.children.iter_mut().find(|c| c.tag == cdx::OBJ_PAGE).unwrap();
    let points = page.children[0].prop(PROP_CURVE_POINTS).unwrap().to_vec();
    page.children[0].set(PROP_CURVE_POINTS, points[..20].to_vec());
    let read = read_cdx(&cdx_codec::write(&doc)).unwrap();
    assert!(read.molecule.shapes.is_none() && read.other_objects == 1);
    let far = "-32000 -32000 32000 32000";
    // Long lines with the finest dashes and waves: a bounded number of pieces.
    let page = format!(
        r#"<graphic id="1" BoundingBox="{far}" GraphicType="Rectangle" RectangleType="Dashed"/><graphic id="2" BoundingBox="{far}" GraphicType="Line" LineType="Wavy"/>"#
    );
    let (mol, _) = read_both(&xml_with(r#"HashSpacing="0.01" LineWidth="0.001""#, &page));
    let points: Vec<f64> = polygons(&mol).into_iter().flat_map(|(p, _)| p).flatten().collect();
    assert!((1_000..1_000_000).contains(&points.len()), "{}", points.len());
    assert!(points.iter().all(|v| v.is_finite()));
}
