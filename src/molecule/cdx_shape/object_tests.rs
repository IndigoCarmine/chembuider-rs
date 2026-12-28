//! Shapes drawn here: made, saved, read again, changed, and written back into a document.

use super::object::{ArrowShape, OrbitalKind, PageShape, ShapeFill, ShapeKind, SymbolKind};
use super::*;
use crate::molecule::cdx::{
    cdxml_document, cdxml_of_document, merge_into_cdx, molecule_to_cdx_document, molecule_to_cdxml, read_cdx,
    read_cdxml,
};
use crate::molecule::page::{ArrowKind, ArrowLine};
use crate::molecule::{BondOrder, cdx_codec};

fn kinds() -> Vec<ShapeKind> {
    let mut all: Vec<ShapeKind> = ArrowShape::ALL.map(ShapeKind::Arrow).into();
    all.extend(SymbolKind::ALL.map(ShapeKind::Symbol));
    all.extend(OrbitalKind::ALL.map(ShapeKind::Orbital));
    all.extend([BracketShape::Round, BracketShape::Square, BracketShape::Curly].map(ShapeKind::Brackets));
    all.extend([
        ShapeKind::Line,
        ShapeKind::Arc,
        ShapeKind::Curve,
        ShapeKind::Rectangle,
        ShapeKind::RoundedRectangle,
        ShapeKind::Ellipse,
        ShapeKind::Circle,
        ShapeKind::TlcPlate,
    ]);
    all
}

/// Well inside the page, so writing moves nothing.
fn shape(kind: ShapeKind) -> PageShape {
    let [from, to] = kind.placed([12.0, 14.0]);
    PageShape::new(kind, from, to, &Molecule::default())
}

fn with(shapes: impl IntoIterator<Item = PageShape>) -> Molecule {
    let mut m = Molecule::default();
    let a = m.add_atom("C".into(), [8.0, 8.0], 0);
    let b = m.add_atom("O".into(), [9.5, 8.0], 0);
    m.add_bond(a, b, BondOrder::Single);
    for s in shapes {
        m.push_object(PageObject::Shape(s));
    }
    m
}

fn only(m: &Molecule) -> &PageShape {
    assert_eq!(m.page_shapes().count(), 1);
    m.page_shapes().next().unwrap()
}

/// That `a` and `b` are drawn alike, to a hundredth of a unit.
#[track_caller]
fn assert_alike(a: &PageShape, b: &PageShape, what: &str) {
    let (x, y) = (a.drawn(), b.drawn());
    let off = 0.01;
    assert_eq!(x.len(), y.len(), "{what}");
    for (p, q) in x.iter().zip(y) {
        match (&p.what, &q.what) {
            (Shown::Polygon { points: p, rgba: c }, Shown::Polygon { points: q, rgba: d }) => {
                assert_eq!(c, d, "{what}");
                assert!(p.len().abs_diff(q.len()) <= 2, "{what}");
                let extent = |p: &[[f32; 2]], k: usize| {
                    p.iter().fold([f32::MAX, f32::MIN], |r, v| [r[0].min(v[k]), r[1].max(v[k])])
                };
                for k in 0..2 {
                    let (e, f) = (extent(p, k), extent(q, k));
                    assert!((e[0] - f[0]).abs() < off && (e[1] - f[1]).abs() < off, "{what}: {e:?} {f:?}");
                }
            }
            (Shown::Text { at: p, text: s, .. }, Shown::Text { at: q, text: t, .. }) => {
                assert_eq!(s, t);
                assert!((p[0] - q[0]).abs() < 0.01 && (p[1] - q[1]).abs() < 0.01, "{what}");
            }
            _ => panic!("{what}"),
        }
    }
}

#[test]
fn every_kind_is_drawn_and_survives_cdx_cdxml_and_json() {
    for kind in kinds() {
        let what = format!("{kind:?}");
        let m = with([shape(kind)]);
        let own = only(&m);
        assert!(!own.drawn().is_empty(), "{what} is drawn");
        let bytes = molecule_to_cdx_document(&m);
        let xml = molecule_to_cdxml(&m);
        for (format, read) in [("CDX", read_cdx(&bytes).unwrap()), ("CDXML", read_cdxml(&xml).unwrap())] {
            let what = format!("{what} in {format}");
            assert_eq!(read.other_objects, 0, "{what}");
            assert_eq!(read.molecule.objects.len(), 1, "{what} is a shape and nothing else");
            let again = only(&read.molecule);
            assert_alike(own, again, &what);
            assert_eq!(again.arrow_shape(), own.arrow_shape(), "{what}");
            assert_eq!((again.line(), again.fill()), (own.line(), own.fill()), "{what}");
            assert_eq!(again.handles().len(), own.handles().len(), "{what}");
        }
        // ChemDraw's format knows all that is written.
        let read = cdx_file_rs::cdxml::parse_cdxml_with_warnings(&xml).unwrap();
        assert!(read.warnings.is_empty(), "{what}: {:?}", read.warnings);
        assert!(cdx_file_rs::file::CdxFile::from_bytes(&bytes).is_ok(), "{what}");

        let json = serde_json::to_string(&m).unwrap();
        assert_eq!(serde_json::from_str::<Molecule>(&json).unwrap(), m, "{what}");
        // Among the objects an earlier version reads there is nothing it does not know.
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert!(value.get("objects").is_none() && value["shapes"].as_array().unwrap().len() == 1, "{what}");
    }
}

/// A shape's place among the objects comes back.
#[test]
fn saved_objects_keep_their_order() {
    let mut m = with([shape(ShapeKind::Circle)]);
    m.add_text([1.0, 1.0], "a");
    m.push_object(PageObject::Shape(shape(ShapeKind::Line)));
    m.push_object(PageObject::Shape(shape(ShapeKind::Curve)));
    m.add_arrow([1.0, 1.0], [3.0, 1.0], ArrowKind::Reaction);
    let json = serde_json::to_string(&m).unwrap();
    assert_eq!(serde_json::from_str::<Molecule>(&json).unwrap(), m);
}

/// Every property written is as long as ChemDraw writes it.
#[test]
fn properties_have_chemdraws_sizes() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/shapes/line1.cdx");
    let doc = cdx_codec::parse(&std::fs::read(path).unwrap()).unwrap();
    type Sizes = std::collections::HashMap<(u16, u16), HashSet<usize>>;
    fn sizes(o: &CdxObject, out: &mut Sizes) {
        for (tag, v) in &o.props {
            out.entry((o.tag, *tag)).or_default().insert(v.len());
        }
        o.children.iter().for_each(|c| sizes(c, out));
    }
    let mut theirs = Sizes::new();
    sizes(&doc, &mut theirs);
    let mut seen = HashSet::new();
    for kind in kinds() {
        let doc = cdx_codec::parse(&molecule_to_cdx_document(&with([shape(kind)]))).unwrap();
        let mut ours = Sizes::new();
        for tag in [OBJ_GRAPHIC, OBJ_ARROW, OBJ_CURVE, OBJ_TLC_PLATE] {
            let page = doc.children.iter().find(|c| c.tag == cdx::OBJ_PAGE).unwrap();
            page.children.iter().filter(|c| c.tag == tag).for_each(|c| sizes(c, &mut ours));
        }
        for ((object, tag), own) in ours {
            // The points of a curve are as many as it has; a tag is not ChemDraw's own.
            if let Some(there) = theirs.get(&(object, tag)).filter(|_| tag != PROP_CURVE_POINTS && object != 0x8011) {
                assert!(own.is_subset(there), "{kind:?}: {object:#x} {tag:#x}: {own:?}, not {there:?}");
                seen.insert(tag);
            }
        }
    }
    assert!(seen.len() > 20, "{seen:?}");
}

#[test]
fn lines_and_fills_are_kept_and_change_what_is_drawn() {
    for kind in kinds() {
        let plain = shape(kind);
        for line in [(true, false), (false, true), (true, true)].map(|(dashed, bold)| ArrowLine { dashed, bold }) {
            let mut s = plain.clone();
            assert_eq!(s.set_line(line), plain.line().is_some(), "{kind:?}");
            if plain.line().is_some() {
                assert_ne!(s, plain);
                let read = read_cdx(&molecule_to_cdx_document(&with([s.clone()]))).unwrap().molecule;
                assert_eq!(only(&read).line(), Some(line), "{kind:?}");
                assert_alike(&s, only(&read), &format!("{kind:?} {line:?}"));
                assert!(s.set_line(ArrowLine::default()));
                assert_alike(&s, &plain, "plain again");
            }
        }
        for fill in [ShapeFill::Solid, ShapeFill::Shaded] {
            let mut s = plain.clone();
            let can = plain.fill().is_some_and(|was| was != fill);
            assert_eq!(s.set_fill(fill), can, "{kind:?} {fill:?}");
            s.set_color([255, 0, 0, 255]);
            if can {
                assert_eq!(s.fill(), Some(fill), "{kind:?}");
                let read = read_cdxml(&molecule_to_cdxml(&with([s.clone()]))).unwrap().molecule;
                assert_eq!((only(&read).fill(), only(&read).color()), (Some(fill), [255, 0, 0, 255]), "{kind:?}");
                assert_alike(&s, only(&read), &format!("{kind:?} {fill:?}"));
            }
        }
    }
}

#[test]
fn a_shape_moves_turns_and_is_mirrored() {
    for kind in kinds() {
        let was = shape(kind);
        let what = format!("{kind:?}");
        let mut s = was.clone();
        s.translate([1.25, -2.5]);
        let (a, b) = (was.bounds().unwrap(), s.bounds().unwrap());
        assert!((b[0][0] - a[0][0] - 1.25).abs() < 0.01 && (b[1][1] - a[1][1] + 2.5).abs() < 0.01, "{what}");
        s.translate([-1.25, 2.5]);
        assert_eq!(s, was, "{what}");

        // Four quarters are none.
        for _ in 0..4 {
            s.rotate_about([10.0, 10.0], std::f32::consts::FRAC_PI_2);
        }
        assert_alike(&s, &was, &what);
        s.rotate_about([10.0, 10.0], std::f32::consts::FRAC_PI_2);
        let middle = |s: &PageShape| s.bounds().map(|[a, b]| [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]).unwrap();
        let (p, q) = (middle(&was), middle(&s));
        assert!((q[0] - (20.0 - p[1])).abs() < 0.3 && (q[1] - p[0]).abs() < 0.3, "{what}: {p:?} {q:?}");

        let mut s = was.clone();
        s.reflect_about([0.0, 10.0], [1.0, 10.0]);
        let q = middle(&s);
        assert!((q[1] - (20.0 - p[1])).abs() < 0.5 && (q[0] - p[0]).abs() < 0.3, "{what}: {p:?} {q:?}");
        s.reflect_about([0.0, 10.0], [1.0, 10.0]);
        assert_alike(&s, &was, &what);
    }
}

#[test]
fn handles_reshape() {
    let at = |s: &PageShape, key: u32| s.handles().into_iter().find(|h| h.key == key).unwrap().at;
    let near = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).hypot(a[1] - b[1]) < 0.01;
    for kind in kinds() {
        let mut s = shape(kind);
        for h in s.handles() {
            // Dropped where it is, every handle leaves the shape as it is.
            let before = s.clone();
            s.move_handle(h.key, h.at, true);
            if !matches!(kind, ShapeKind::Rectangle | ShapeKind::RoundedRectangle | ShapeKind::Ellipse)
                && !matches!(kind, ShapeKind::Brackets(_) | ShapeKind::TlcPlate)
            {
                assert_alike(&s, &before, &format!("{kind:?} by {}", h.key));
            }
            s = before;
        }
    }
    // An arrow's end snaps to 15 degrees unless it is free.
    let mut arrow = shape(ShapeKind::Arrow(ArrowShape::Resonance));
    let (tail, head) = (at(&arrow, 0), at(&arrow, 1));
    arrow.move_handle(1, [head[0], head[1] + 0.1], false);
    assert!((at(&arrow, 1)[1] - tail[1]).abs() < 0.01 && near(at(&arrow, 0), tail));
    arrow.move_handle(1, [head[0], head[1] + 0.1], true);
    assert!(near(at(&arrow, 1), [head[0], head[1] + 0.1]));
    // Its middle bends it, through where it is dragged.
    let through = [(tail[0] + head[0]) / 2.0, tail[1] + 1.0];
    let mut arrow = shape(ShapeKind::Arrow(ArrowShape::Resonance));
    arrow.move_handle(2, through, false);
    assert!(near(at(&arrow, 2), through));
    assert!(arrow.hit(through, 0.05).0, "the shaft is there");
    // A corner leaves the one opposite; Shift makes a square.
    let mut b = shape(ShapeKind::Rectangle);
    let (fixed, to) = (at(&b, 0), [20.0, 18.0]);
    b.move_handle(2, to, false);
    assert!(near(at(&b, 0), fixed) && near(at(&b, 2), to));
    b.move_handle(2, to, true);
    let c = at(&b, 2);
    assert!(near(at(&b, 0), fixed) && (c[0] - fixed[0] - (c[1] - fixed[1])).abs() < 0.01);
    // A turned one is sized along its own sides.
    b.rotate_about(fixed, 0.5);
    let (fixed, side) = (at(&b, 0), at(&b, 1));
    b.move_handle(2, [30.0, 30.0], false);
    let wide = at(&b, 1);
    let cross = (side[0] - fixed[0]) * (wide[1] - fixed[1]) - (side[1] - fixed[1]) * (wide[0] - fixed[0]);
    assert!(near(at(&b, 0), fixed) && cross.abs() < 0.05, "{cross}");
}

#[test]
fn curves_and_plates_gain_and_lose_what_is_double_clicked() {
    let mut c = shape(ShapeKind::Curve);
    let was = c.clone();
    let on = c.handles().iter().find(|h| h.key == 1).unwrap().at;
    assert!(c.double_click(None, [on[0] + 2.0, on[1]]));
    assert_eq!(c.handles().iter().filter(|h| h.base.is_none()).count(), 3);
    let (a, b) = (was.bounds().unwrap(), c.bounds().unwrap());
    assert!((0..2).all(|k| (a[k][1] - b[k][1]).abs() < 0.02), "the course is as it was: {a:?} {b:?}");
    assert!(c.double_click(Some(4), [0.0; 2]) && !c.double_click(Some(1), [0.0; 2]), "two knots stay");
    assert!(c.set_closed(true) && c.closed() == Some(true));

    let mut p = shape(ShapeKind::TlcPlate);
    assert_eq!((p.lanes(), p.handles().len()), (Some(3), 7));
    assert!(p.change_lanes(true));
    assert_eq!((p.lanes(), p.handles().len()), (Some(4), 8));
    assert!(p.double_click(None, [10.5, 14.0]));
    assert_eq!(p.handles().len(), 9);
    // Its spots run between the origin and the front, whatever it is dragged to.
    let h = p.handles()[4];
    p.move_handle(h.key, [h.at[0] + 3.0, -100.0], false);
    let top = p.handles()[4].at;
    assert!((top[0] - h.at[0]).abs() < 0.01 && top[1] > 11.2 && top[1] < 12.0, "{top:?}");
    assert!(p.double_click(Some(4), top));
    assert_eq!(p.handles().len(), 8);
    let read = read_cdx(&molecule_to_cdx_document(&with([p.clone()]))).unwrap().molecule;
    assert_alike(&p, only(&read), "the plate");
    for _ in 0..5 {
        p.change_lanes(false);
    }
    assert_eq!(p.lanes(), Some(1), "one is left");
    assert!(shape(ShapeKind::Circle).lanes().is_none() && !shape(ShapeKind::Circle).change_lanes(true));
}

#[test]
fn an_arrow_becomes_any_other() {
    let page = Molecule::default();
    for shape in ArrowShape::ALL {
        let mut s = PageShape::new(ShapeKind::Arrow(shape), [1.0, 1.0], [5.0, 2.0], &page);
        for other in ArrowShape::ALL {
            assert_eq!(s.arrow_shape() != Some(other), s.set_arrow_shape(other));
            assert_eq!(s.arrow_shape(), Some(other));
            assert_alike(&s, &PageShape::new(ShapeKind::Arrow(other), [1.0, 1.0], [5.0, 2.0], &page), "as if new");
        }
        let line = ArrowLine { dashed: true, bold: false };
        s.set_line(line);
        let arrow = s.to_arrow(ArrowKind::Equilibrium).unwrap();
        assert_eq!((arrow.kind, arrow.line), (ArrowKind::Equilibrium, line));
        assert_eq!(PageShape::of_arrow(&arrow, s.arrow_shape().unwrap(), &page).line(), Some(line));
    }
    assert!(shape(ShapeKind::Line).to_arrow(ArrowKind::Reaction).is_none());
}

/// A page as ChemDraw has it: a rectangle, an arrow with its older form and a circle in a group, a
/// symbol in the structure's fragment, and something the editor does not know.
fn document() -> Vec<u8> {
    let xml = r#"<?xml version="1.0" encoding="UTF-8" ?><CDXML LineWidth="1" BoldWidth="4"><colortable><color r="1" g="1" b="1"/><color r="0" g="0" b="0"/><color r="1" g="0" b="0"/></colortable><page id="1">
<fragment id="2"><n id="3" p="100 100"/><n id="4" p="114.4 100"/><b id="5" B="3" E="4"/><graphic id="6" BoundingBox="100 90 104 90" GraphicType="Symbol" SymbolType="Electron"><represent attribute="Radical" object="3"/></graphic></fragment>
<graphic id="10" BoundingBox="60 190 110 210" GraphicType="Rectangle" RectangleType="Plain" color="4"/>
<group id="11"><graphic id="12" SupersededBy="13" BoundingBox="260 100 200 100" GraphicType="Line" ArrowType="Resonance" HeadSize="1000"/><arrow id="13" ArrowheadHead="Full" ArrowheadTail="Full" ArrowheadType="Solid" HeadSize="1000" Head3D="260 100 0" Tail3D="200 100 0"/>
<graphic id="14" BoundingBox="330 100 300 100" GraphicType="Oval" OvalType="Circle"/></group>
<table id="20" BoundingBox="0 0 10 10"/></page></CDXML>"#;
    cdx_codec::write(&cdxml_document(xml).unwrap())
}

fn find(bytes: &[u8], id: u32) -> Vec<CdxObject> {
    fn walk(o: &CdxObject, id: u32, out: &mut Vec<CdxObject>) {
        if o.id == id {
            out.push(o.clone());
        }
        o.children.iter().for_each(|c| walk(c, id, out));
    }
    let mut out = Vec::new();
    walk(&cdx_codec::parse(bytes).unwrap(), id, &mut out);
    out
}

#[test]
fn a_document_keeps_what_was_not_edited_and_takes_what_was() {
    let original = document();
    let read = read_cdx(&original).unwrap();
    assert_eq!((read.molecule.page_shapes().count(), read.other_objects), (4, 1));
    let of = |m: &Molecule, source: u32| m.page_shapes().find(|s| s.source == Some(source)).unwrap().id;

    // As it is.
    let saved = merge_into_cdx(&original, &read.molecule);
    for id in [10, 11, 12, 13, 14, 20] {
        assert_eq!(find(&saved, id), find(&original, id), "object {id}");
    }
    let again = read_cdx(&saved).unwrap();
    assert_eq!((again.molecule.page_shapes().count(), again.other_objects), (4, 1));
    // The symbol of the structure, which is written anew, names no atom by its old id.
    let fragment = read.molecule.page_shapes().find(|s| s.source == Some(6)).unwrap();
    let symbol = again.molecule.page_shapes().find(|s| ![10, 13, 14].contains(&s.source.unwrap())).unwrap();
    assert_alike(fragment, symbol, "the radical");
    assert!(find(&saved, symbol.source.unwrap())[0].prop(PROP_REPRESENTS).is_none());

    // One moved, one coloured, one deleted, one drawn.
    let mut m = read.molecule.clone();
    let (arrow, circle, rectangle) = (of(&m, 13), of(&m, 14), of(&m, 10));
    m.object_by_id_mut(arrow).unwrap().translate([0.0, 1.5]);
    let Some(PageObject::Shape(s)) = m.object_by_id_mut(circle) else { panic!() };
    s.set_color([0, 0, 255, 255]);
    m.remove_object(rectangle);
    let new = PageShape::new(ShapeKind::Symbol(SymbolKind::Dagger), [30.0, 5.0], [30.0, 5.0], &m);
    m.push_object(PageObject::Shape(new));
    let saved = merge_into_cdx(&original, &m);
    assert!(find(&saved, 10).is_empty());
    assert_eq!(find(&saved, 20), find(&original, 20));
    let group = &find(&saved, 11)[0];
    assert_eq!(group.children.iter().map(|c| c.id).collect::<Vec<_>>(), [12, 13, 14], "still in their group");
    let [head, tail] = ends(&group.children[0]).unwrap();
    assert!((head[1] - 114.4).abs() < 0.01 && (tail[0] - 200.0).abs() < 0.01, "the older form goes along");
    let again = read_cdx(&saved).unwrap();
    assert_eq!((again.molecule.page_shapes().count(), again.other_objects), (4, 1));
    for (now, id) in [(arrow, 13), (circle, 14)] {
        let now = m.object_by_id(now).unwrap().as_shape().unwrap();
        let saved = again.molecule.object_by_id(of(&again.molecule, id)).unwrap().as_shape().unwrap();
        assert_alike(now, saved, &format!("{id}"));
    }
    // Saved again from what is saved, nothing doubles.
    let twice = read_cdx(&merge_into_cdx(&saved, &again.molecule)).unwrap();
    assert_eq!(twice.molecule.page_shapes().count(), 4);

    // The arrow deleted, its older form does not come back as one.
    m.remove_object(arrow);
    let read = read_cdx(&merge_into_cdx(&original, &m)).unwrap();
    assert_eq!(read.molecule.page_shapes().count(), 3);
}

/// A molecule that says nothing of where its shapes are in the document is written over them.
#[test]
fn shapes_without_a_source_replace_those_of_the_document() {
    let m = with(kinds().into_iter().map(shape));
    let bytes = molecule_to_cdx_document(&m);
    let read = read_cdx(&merge_into_cdx(&bytes, &m)).unwrap();
    assert_eq!((read.molecule.page_shapes().count(), read.molecule.objects.len()), (kinds().len(), kinds().len()));
    // An arrow made another kind of arrow takes the place of what it was.
    let mut m = Molecule::default();
    m.add_arrow([5.0, 5.0], [9.0, 5.0], ArrowKind::Reaction);
    let bytes = molecule_to_cdx_document(&m);
    let mut m = read_cdx(&bytes).unwrap().molecule;
    let shape = PageShape::of_arrow(m.objects[0].as_arrow().unwrap(), ArrowShape::Crossed, &m);
    m.objects[0] = PageObject::Shape(shape);
    let read = read_cdx(&merge_into_cdx(&bytes, &m)).unwrap().molecule;
    assert_eq!(read.objects.len(), 1);
    assert_eq!(only(&read).arrow_shape(), Some(ArrowShape::Crossed));
}

#[test]
fn what_lies_over_the_structures_does_when_read_again() {
    let mut over = shape(ShapeKind::Circle);
    over.set_over(true);
    let m = with([shape(ShapeKind::Rectangle), over, shape(ShapeKind::Ellipse)]);
    let bytes = molecule_to_cdx_document(&m);
    let read = read_cdx(&bytes).unwrap().molecule;
    let stacked = |m: &Molecule| {
        let mut all: Vec<_> = m.page_shapes().map(|s| (s.source, s.is_over())).collect();
        all.sort();
        all.iter().map(|s| s.1).collect::<Vec<_>>()
    };
    assert_eq!(stacked(&read), [false, true, false]);
    // Turned round, and saved into the same document.
    let mut m = read;
    for o in &mut m.objects {
        if let PageObject::Shape(s) = o {
            let over = s.is_over();
            s.set_over(!over);
        }
    }
    assert_eq!(stacked(&read_cdx(&merge_into_cdx(&bytes, &m)).unwrap().molecule), [true, false, true]);
    // Without one over them the structures say nothing of a stack.
    let plain =
        cdxml_of_document(&cdx_codec::parse(&molecule_to_cdx_document(&with([shape(ShapeKind::Rectangle)]))).unwrap());
    assert!(!plain.contains(" Z=\""), "{plain}");
}

/// Drawn on a page of another line width, it is written with what it has.
#[test]
fn a_shape_takes_its_lines_along() {
    let original = document();
    let mut m = read_cdx(&original).unwrap().molecule;
    let thin = shape(ShapeKind::Rectangle);
    m.push_object(PageObject::Shape(thin.clone()));
    let read = read_cdx(&merge_into_cdx(&original, &m)).unwrap().molecule;
    let new = read.page_shapes().max_by_key(|s| s.source).unwrap();
    assert_alike(&thin, new, "0.6 pt on a page of 1 pt");
}

#[test]
fn a_broken_shape_in_a_file_is_harmless() {
    for json in [
        r#"{"id":1,"color":[0,0,0,255],"widths":[-1,0,1e300,0],"object":{"tag":32775,"props":[[2560,"0300"],[516,"zz"],[516,"00"]]}}"#,
        r#"{"id":1,"color":[0,0,0,255],"widths":[1,1,1,1],"object":{"tag":7,"props":[]}}"#,
        r#"{"id":1,"color":[0,0,0,255],"widths":[1,1,1,1],"object":{"tag":32776,"props":[[2595,"ffff"]]}}"#,
        r#"{"id":1,"color":[0,0,0,255],"widths":[1,1,1,1],"object":{"tag":32797,"props":[],"children":[{"tag":32798,"props":[]}]}}"#,
    ] {
        let mut s: PageShape = serde_json::from_str(json).unwrap();
        assert!(s.bounds().is_none() && s.handles().is_empty(), "{json}");
        s.translate([1.0, 1.0]);
        s.rotate_about([0.0, 0.0], 1.0);
        s.reflect_about([0.0, 0.0], [1.0, 0.0]);
        s.move_handle(5, [1.0, 1.0], false);
        s.double_click(None, [1.0, 1.0]);
        let _ = (s.hit([0.0, 0.0], 1.0), s.line(), s.fill(), s.arrow_shape());
        let _ = read_cdx(&molecule_to_cdx_document(&with([s]))).unwrap();
    }
}
