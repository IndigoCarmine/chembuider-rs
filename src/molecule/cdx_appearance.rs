//! Ring fills ([`RingFill`](super::RingFill)) and drop shadows ([`Shadow`]) in a ChemDraw document, so that both
//! survive saving as CDX or CDXML and opening the file again.
//!
//! **A ring fill** is the shape ChemDraw itself draws for a filled area: a closed, filled
//! freeform curve (kCDXObj_Curve, CDXML `<curve>`, CurveType Closed | Filled and FillType
//! Solid). Its vertices are the ring's atoms in ring order, and each vertex is also its own two
//! Bézier control points, so the edges are straight. Its colour is an index into the colour
//! table, and its alpha is the 16-bit ForegroundAlpha (CDXML `alpha`, left out when opaque).
//! It sits on the page just before its structure's fragment, so ChemDraw draws it behind the
//! bonds. It carries an object tag named [`RING_FILL_TAG`]. That tag makes it a fill: on
//! reading, it is put back onto the atoms its vertices are on. A curve drawn in ChemDraw has no
//! such tag and stays a shape the editor keeps. A tagged curve whose vertices no longer lie on
//! a closed ring of atoms (for example, the structure was moved in ChemDraw without it) is
//! left out. The curve is not grouped with its structure, so moving the structure alone in
//! ChemDraw leaves the fill where it was.
//!
//! **A drop shadow** has no ChemDraw form. A structure's shadow is an object tag on its
//! fragment, named [`SHADOW_TAG`]. Its value is the shadow's colour, offset and blur as text:
//! `r g b a dx dy blur`, with the lengths in molecule units (a bond is 1.5). Object tags are
//! ChemDraw's way to attach data of one's own to an object. ChemDraw keeps the tag, since it is
//! marked persistent, and shows nothing of it, since it holds no text. On reading, every atom
//! of the fragment casts the shadow, which is what [`set_shadow`] gives a structure.
//!
//! **A bond's line style** ([`LineStyle`](super::LineStyle)) has no ChemDraw form either: a bond
//! drawn in any style but plain carries an object tag named [`LINE_STYLE_TAG`] whose value is the
//! style's name (`fountain`, `chalk`, …) and the values it is tuned by that are not the default
//! (`chalk grain=1.5 variation=2`). ChemDraw keeps it and draws the bond as plain lines, in
//! its colour and width. **A bond's underlay** (a marker's band, [`Bond::underlay`](super::Bond::underlay))
//! is likewise a tag named [`UNDERLAY_TAG`] whose value is its colour, `r g b a`; ChemDraw
//! draws nothing of it.
//!
//! A drawing without fills, shadows or looks writes none of them, so its file is byte for byte what it was
//! before these existed.
//!
//! **Versions.** The forms above are version 1 of these four tags, and they are written
//! without a version word, so that every program that reads them (including releases made
//! before the tags had versions, which expect exactly these words) still does. A reader takes a
//! tag with no `v` word, or with `v=1`, as version 1. A tag with any other `v` (`v=2`, `v=0`,
//! one that does not read) is not read at all: the bond, fragment or curve reads as it would
//! without the tag (plain lines, no underlay, no shadow, a curve that is a shape and not a
//! fill), so a file from a newer program opens, losing only what this one cannot show. A later
//! form of one of these tags that an older reader would misread must therefore write `v=2` (or
//! higher) in its value, which this version ignores.
//!
//! [`set_shadow`]: crate::widget::ChemStructEditor::set_shadow

use super::cdx::{self, PROP_BOUNDING_BOX, SCALE, WrittenIds};
use super::cdx_codec::CdxObject;
use super::cdx_colors::{self, ColorTable};
use super::{Molecule, Shadow};
use std::collections::HashMap;

/// kCDXObj_Curve.
pub(crate) const OBJ_CURVE: u16 = 0x8008;
/// kCDXObj_ObjectTag.
const OBJ_OBJECT_TAG: u16 = 0x8011;
/// kCDXProp_Name: an object tag's name, its text without style runs.
const PROP_NAME: u16 = 0x0008;
const PROP_TAG_TYPE: u16 = 0x0D00;
/// kCDXProp_ObjectTag_Persistent: ChemDraw saves the tag again.
const PROP_TAG_PERSISTENT: u16 = 0x0D04;
const PROP_TAG_VALUE: u16 = 0x0D05;
/// kCDXObjectTagType_String: the value is a CDXString.
const TAG_TYPE_STRING: i16 = 3;
const PROP_CURVE_TYPE: u16 = 0x0A08;
const PROP_CURVE_POINTS: u16 = 0x0A23;
const PROP_FILL_TYPE: u16 = 0x0A37;
/// kCDXCurveType Closed | Filled.
const CURVE_CLOSED_FILLED: i16 = 0x0001 | 0x0080;
/// kCDXFillType_Solid.
const FILL_SOLID: i16 = 2;

/// The name of the object tag that makes a curve a ring fill.
pub(crate) const RING_FILL_TAG: &str = "ChemBuilder/RingFill";
/// The name of the object tag that holds a fragment's drop shadow.
pub(crate) const SHADOW_TAG: &str = "ChemBuilder/Shadow";
/// The name of the object tag that holds a bond's look.
pub(crate) const LINE_STYLE_TAG: &str = "ChemBuilder/LineStyle";
/// The name of the object tag that holds a bond's underlay colour.
pub(crate) const UNDERLAY_TAG: &str = "ChemBuilder/Underlay";
/// The version of the value of [`RING_FILL_TAG`], [`SHADOW_TAG`], [`LINE_STYLE_TAG`] and
/// [`UNDERLAY_TAG`] this reads: 1, the forms these tags have always had, written without a
/// version word. A reader takes a tag with no `v` word or with `v=1`, and ignores one with any
/// other `v`. A later form that an older reader would misread must write `v=2` (or higher).
const TAG_VERSION: u32 = 1;

/// How far a fill's vertex may be from its atom, in molecule units (a bond is 1.5). This covers
/// a coordinate rounded in CDXML, but not a vertex of a neighbouring atom.
const VERTEX_TOLERANCE: f32 = 0.02;

/// An object tag named `name`, persistent, with the text `value` when there is one.
pub(crate) fn object_tag(id: u32, name: &str, value: Option<&str>) -> CdxObject {
    let mut tag = CdxObject::new(OBJ_OBJECT_TAG, id);
    tag.set(PROP_NAME, name.as_bytes().to_vec());
    tag.set(PROP_TAG_PERSISTENT, vec![1]);
    if let Some(value) = value {
        tag.set(PROP_TAG_TYPE, TAG_TYPE_STRING.to_le_bytes().to_vec());
        tag.set(PROP_TAG_VALUE, cdx::cdx_string(&[], value));
    }
    tag
}

/// `obj`'s first object tag named `name`. The name is taken as plain text, as ChemDraw writes
/// it, or as a CDXString without style runs.
pub(crate) fn tag_named<'a>(obj: &'a CdxObject, name: &str) -> Option<&'a CdxObject> {
    obj.children.iter().find(|c| is_tag_named(c, name))
}

/// Whether `obj` is an object tag named `name`.
pub(crate) fn is_tag_named(obj: &CdxObject, name: &str) -> bool {
    obj.tag == OBJ_OBJECT_TAG
        && obj
            .prop(PROP_NAME)
            .is_some_and(|v| v == name.as_bytes() || v.strip_prefix(&[0, 0][..]) == Some(name.as_bytes()))
}

/// The text an object tag holds, if it holds one.
pub(crate) fn tag_text(tag: &CdxObject) -> Option<String> {
    cdx::parse_cdx_string(tag.prop(PROP_TAG_VALUE)?).map(|(_, text)| text)
}

/// `value` (the text of one of this module's tags) without its version word, when its version
/// is one this reads: none given, or `v=1` ([`TAG_VERSION`]). `None` for any other version,
/// or a `v` that does not read.
fn without_known_version(value: &str) -> Option<String> {
    let mut version = 1;
    let mut words = Vec::new();
    for word in value.split_whitespace() {
        match word.strip_prefix("v=") {
            Some(v) => version = v.parse().ok()?,
            None => words.push(word),
        }
    }
    (version == TAG_VERSION).then(|| words.join(" "))
}

/// The text of `obj`'s object tag named `name` without its version word
/// ([`without_known_version`]), if it has such a tag holding text of a version this reads.
fn tag_value(obj: &CdxObject, name: &str) -> Option<String> {
    without_known_version(&tag_text(tag_named(obj, name)?)?)
}

/// Whether `obj` is the curve of a ring fill written here: it has a [`RING_FILL_TAG`] of a
/// version this reads (one with no value at all, as written, is version 1).
pub(crate) fn is_ring_fill(obj: &CdxObject) -> bool {
    obj.tag == OBJ_CURVE
        && tag_named(obj, RING_FILL_TAG)
            .is_some_and(|tag| tag_text(tag).is_none_or(|text| without_known_version(&text).is_some()))
}

// ─── Writing ─────────────────────────────────────────────────────────────────

/// The object tag of a fragment that casts `shadow`.
pub(crate) fn shadow_tag(id: u32, shadow: &Shadow) -> CdxObject {
    let [r, g, b, a] = shadow.color;
    let [dx, dy] = shadow.offset;
    object_tag(id, SHADOW_TAG, Some(&format!("{r} {g} {b} {a} {dx} {dy} {}", shadow.blur)))
}

/// The object tag of a bond drawn in `style`, tuned by `params`: the style's name, then its
/// values that are not the default (`pencil wobble=1.5 variation=2`).
pub(crate) fn line_style_tag(id: u32, style: super::LineStyle, params: &super::LineParams) -> CdxObject {
    let words = params.to_words();
    let text = if words.is_empty() { style.name().to_string() } else { format!("{} {words}", style.name()) };
    object_tag(id, LINE_STYLE_TAG, Some(&text))
}

/// The object tag of a bond with an underlay of `tint`.
pub(crate) fn underlay_tag(id: u32, [r, g, b, a]: [u8; 4]) -> CdxObject {
    object_tag(id, UNDERLAY_TAG, Some(&format!("{r} {g} {b} {a}")))
}

/// The underlay colour of `bond`, if it has an [`UNDERLAY_TAG`] of a version this reads that
/// reads as one.
pub(crate) fn read_underlay(bond: &CdxObject) -> Option<[u8; 4]> {
    let text = tag_value(bond, UNDERLAY_TAG)?;
    let parts: Vec<u8> = text.split_whitespace().map(str::parse).collect::<Result<_, _>>().ok()?;
    parts.try_into().ok()
}

/// The line style of `bond` and its tuning, if it has a [`LINE_STYLE_TAG`] of a version this
/// reads naming one (values that do not read are the default).
pub(crate) fn read_line_style(bond: &CdxObject) -> Option<(super::LineStyle, super::LineParams)> {
    let text = tag_value(bond, LINE_STYLE_TAG)?;
    let mut words = text.split_whitespace();
    let style = super::LineStyle::from_name(words.next()?)?;
    Some((style, super::LineParams::from_words(words)))
}

/// The curve of each of `mol`'s ring fills, put into `objects` just before the fragment its
/// ring was written into (`ids`), in the order of the fills. A fill is written when it has
/// three atoms or more and all of them were written as nodes, the same fills the editor draws.
/// Its colour joins the colour table. `shift` is the one the fragments were written with.
pub(crate) fn insert_ring_fills(
    mol: &Molecule,
    shift: (f64, f64),
    next: &mut u32,
    ids: &WrittenIds,
    colors: &mut ColorTable,
    objects: &mut Vec<CdxObject>,
) {
    if mol.ring_fills.is_empty() {
        return;
    }
    let pos: HashMap<u32, [f32; 2]> = mol.atoms.iter().map(|a| (a.id, a.pos)).collect();
    for rf in &mol.ring_fills {
        if rf.atoms.len() < 3 || !rf.atoms.iter().all(|a| ids.node_of.contains_key(a)) {
            continue;
        }
        let Some(&fragment) = ids.fragment_of.get(&rf.atoms[0]) else { continue };
        let Some(at) = objects.iter().position(|o| o.id == fragment) else { continue };
        let vertices: Vec<(f64, f64)> = rf
            .atoms
            .iter()
            .map(|a| {
                let p = pos[a];
                (p[0] as f64 * SCALE + shift.0, p[1] as f64 * SCALE + shift.1)
            })
            .collect();
        *next += 1;
        let mut curve = CdxObject::new(OBJ_CURVE, *next);
        let bbox = vertices.iter().fold(None, |b, &(x, y)| Some(cdx::union(b, [x, y, x, y])));
        curve.set(PROP_BOUNDING_BOX, cdx::rect(bbox.expect("three vertices or more")));
        curve.set(cdx_colors::PROP_FOREGROUND_COLOR, colors.index_of(Some(rf.color)).to_le_bytes().to_vec());
        cdx_colors::set_alpha(&mut curve, rf.color[3]);
        curve.set(PROP_CURVE_TYPE, CURVE_CLOSED_FILLED.to_le_bytes().to_vec());
        curve.set(PROP_FILL_TYPE, FILL_SOLID.to_le_bytes().to_vec());
        // Each vertex as (control in, vertex, control out), all three the same point.
        let mut points = ((vertices.len() * 3) as u16).to_le_bytes().to_vec();
        for &(x, y) in &vertices {
            for _ in 0..3 {
                points.extend(cdx::point(x, y));
            }
        }
        curve.set(PROP_CURVE_POINTS, points);
        *next += 1;
        curve.children.push(object_tag(*next, RING_FILL_TAG, None));
        objects.insert(at, curve);
    }
}

// ─── Reading ─────────────────────────────────────────────────────────────────

/// The drop shadow `frag` casts, if it has a [`SHADOW_TAG`] of a version this reads that reads
/// as one.
pub(crate) fn read_shadow(frag: &CdxObject) -> Option<Shadow> {
    let text = tag_value(frag, SHADOW_TAG)?;
    let v: Vec<&str> = text.split_whitespace().collect();
    let [r, g, b, a, dx, dy, blur] = v[..] else { return None };
    let channel = |s: &str| s.parse::<u8>().ok();
    let length = |s: &str| s.parse::<f32>().ok().filter(|v| v.is_finite());
    Some(Shadow {
        color: [channel(r)?, channel(g)?, channel(b)?, channel(a)?],
        offset: [length(dx)?, length(dy)?],
        blur: length(blur)?.max(0.0),
    })
}

/// A ring fill as read from its curve: its vertices (molecule units) and colour, not yet put
/// onto atoms ([`link_ring_fills`]).
#[derive(Debug, Clone)]
pub(crate) struct ReadFill {
    vertices: Vec<[f32; 2]>,
    color: [u8; 4],
}

/// The ring fills inside `obj` (a page, and the groups in it), added to `out` with their
/// curve's id. `colors` is the colour table as read in `obj`.
pub(crate) fn read_ring_fills(obj: &CdxObject, colors: &ColorTable, out: &mut Vec<(u32, ReadFill)>) {
    let colors = &colors.inside(obj);
    for c in &obj.children {
        if c.tag == cdx::OBJ_GROUP {
            read_ring_fills(c, colors, out);
        } else if is_ring_fill(c) {
            // Black, the editor's default colour, reads as none; a fill is always in one.
            let [r, g, b, _] = cdx_colors::foreground(c, colors).unwrap_or([0, 0, 0, 255]);
            let vertices = curve_vertices(c).unwrap_or_default();
            out.push((c.id, ReadFill { vertices, color: [r, g, b, cdx_colors::alpha(c)] }));
        }
    }
}

/// The vertices of a curve whose points are (control in, vertex, control out) triples, in
/// molecule units as the reader places atoms.
fn curve_vertices(curve: &CdxObject) -> Option<Vec<[f32; 2]>> {
    let v = curve.prop(PROP_CURVE_POINTS)?;
    let n = u16::from_le_bytes([*v.first()?, *v.get(1)?]) as usize;
    if !n.is_multiple_of(3) {
        return None;
    }
    let int = |at: usize| v.get(at..at + 4).map(|b| i32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f64 / SCALE);
    (0..n / 3)
        .map(|k| {
            let at = 2 + (k * 3 + 1) * 8;
            Some([int(at + 4)? as f32, int(at)? as f32])
        })
        .collect()
}

/// Atoms (id, position) by the grid cell they are in.
type AtomGrid = HashMap<(i64, i64), Vec<(u32, [f32; 2])>>;

/// Put each fill onto the atoms of `mol` its vertices are on, in their order, when those make
/// a closed ring of three atoms or more. Any other fill is left out.
pub(crate) fn link_ring_fills(mol: &mut Molecule, fills: Vec<ReadFill>) {
    if fills.is_empty() {
        return;
    }
    // The atoms by the cell of a grid of the tolerance's size they are in: a vertex's atom is in
    // its cell or a neighbouring one.
    let cell = |p: [f32; 2]| ((p[0] / VERTEX_TOLERANCE).floor() as i64, (p[1] / VERTEX_TOLERANCE).floor() as i64);
    let mut grid: AtomGrid = HashMap::new();
    for a in mol.atoms.iter().filter(|a| !a.group_h) {
        grid.entry(cell(a.pos)).or_default().push((a.id, a.pos));
    }
    let atom_at = |p: [f32; 2]| {
        let (cx, cy) = cell(p);
        let near = (cx - 1..=cx + 1).flat_map(|x| (cy - 1..=cy + 1).map(move |y| (x, y)));
        near.filter_map(|k| grid.get(&k))
            .flatten()
            .map(|&(id, q)| (id, (q[0] - p[0]).hypot(q[1] - p[1])))
            .filter(|&(_, d)| d <= VERTEX_TOLERANCE)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(id, _)| id)
    };
    for fill in fills {
        let Some(atoms) = fill.vertices.iter().map(|&p| atom_at(p)).collect::<Option<Vec<u32>>>() else { continue };
        let mut distinct = atoms.clone();
        distinct.sort_unstable();
        distinct.dedup();
        if atoms.len() >= 3 && distinct.len() == atoms.len() && mol.ring_is_closed(&atoms) {
            mol.set_ring_fill(atoms, fill.color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::molecule::cdx::{molecule_to_cdx_document, read_cdx};
    use crate::molecule::{BondOrder, RingFill, cdx_codec};

    /// A triangle of carbons, filled.
    fn triangle() -> Molecule {
        let mut m = Molecule::default();
        let ids: Vec<u32> =
            [[1.5, 0.0], [-0.75, 1.25], [-0.75, -1.25]].into_iter().map(|p| m.add_atom("C".into(), p, 0)).collect();
        for k in 0..3 {
            m.add_bond(ids[k], ids[(k + 1) % 3], BondOrder::Single);
        }
        m.set_ring_fill(ids, [1, 2, 3, 4]);
        m
    }

    #[test]
    fn every_look_reads_back_from_cdx_and_cdxml() {
        use super::super::{BondOrder, LineStyle};
        for look in LineStyle::ALL {
            let mut mol = Molecule::default();
            let a = mol.add_atom("C".into(), [0.0, 0.0], 0);
            let b = mol.add_atom("C".into(), [1.5, 0.0], 0);
            let c = mol.add_atom("O".into(), [2.25, 1.3], 0);
            let ab = mol.add_bond(a, b, BondOrder::Single);
            mol.add_bond(b, c, BondOrder::Double);
            mol.bond_by_id_mut(ab).unwrap().line_style = look;
            let tuned = super::super::LineParams { wobble: 1.75, variation: 4, ..Default::default() };
            if !look.is_plain() {
                mol.bond_by_id_mut(ab).unwrap().line_params = tuned;
            }
            mol.bond_by_id_mut(ab).unwrap().underlay = (!look.is_plain()).then_some([10, 200, 30, 90]);
            let cdx = cdx::molecule_to_cdx_document(&mol);
            assert_eq!(cdx.windows(LINE_STYLE_TAG.len()).any(|w| w == LINE_STYLE_TAG.as_bytes()), !look.is_plain());
            let looks = |m: &Molecule| {
                let mut v: Vec<LineStyle> = m.bonds.iter().map(|b| b.line_style).collect();
                v.sort_by_key(|l| l.name());
                v
            };
            let mut want = vec![look, LineStyle::Plain];
            want.sort_by_key(|l| l.name());
            let underlays = |m: &Molecule| m.bonds.iter().filter_map(|b| b.underlay).collect::<Vec<_>>();
            let want_underlay = if look.is_plain() { vec![] } else { vec![[10, 200, 30, 90]] };
            let read = cdx::read_cdx(&cdx).unwrap().molecule;
            assert_eq!(looks(&read), want, "{look:?} in CDX");
            let params = |m: &Molecule| {
                m.bonds.iter().filter(|b| !b.line_style.is_plain()).map(|b| b.line_params).collect::<Vec<_>>()
            };
            assert_eq!(params(&read), if look.is_plain() { vec![] } else { vec![tuned] }, "{look:?}'s values in CDX");
            assert_eq!(underlays(&read), want_underlay);
            let xml = cdx::molecule_to_cdxml(&mol);
            let read = cdx::read_cdxml(&xml).unwrap().molecule;
            assert_eq!(looks(&read), want, "{look:?} in CDXML");
            assert_eq!(underlays(&read), want_underlay);
        }
    }

    #[test]
    fn a_stroke_tag_that_names_no_look_is_plain() {
        let mut bond = CdxObject::new(cdx::OBJ_BOND, 1);
        bond.children.push(object_tag(2, LINE_STYLE_TAG, Some("crayola")));
        assert_eq!(read_line_style(&bond), None);
        assert_eq!(read_line_style(&CdxObject::new(cdx::OBJ_BOND, 1)), None);
        for bad in ["1 2 3", "1 2 3 4 5", "1 2 3 300", "red"] {
            let mut bond = CdxObject::new(cdx::OBJ_BOND, 1);
            bond.children.push(object_tag(2, UNDERLAY_TAG, Some(bad)));
            assert_eq!(read_underlay(&bond), None, "{bad}");
        }
    }

    #[test]
    fn a_shadow_tag_reads_back_exactly() {
        let shadow = Shadow { color: [1, 2, 3, 4], offset: [0.1, -1e-3], blur: 0.25 };
        let mut frag = CdxObject::new(cdx::OBJ_FRAGMENT, 1);
        frag.children.push(shadow_tag(2, &shadow));
        assert_eq!(read_shadow(&frag), Some(shadow));
    }

    #[test]
    fn a_shadow_tag_that_does_not_read_is_no_shadow() {
        for value in ["", "1 2 3", "1 2 3 300 0 0 0", "1 2 3 4 NaN 0 0", "1 2 3 4 0 0 0 9"] {
            let mut frag = CdxObject::new(cdx::OBJ_FRAGMENT, 1);
            frag.children.push(object_tag(2, SHADOW_TAG, Some(value)));
            assert_eq!(read_shadow(&frag), None, "{value:?}");
        }
        assert_eq!(read_shadow(&CdxObject::new(cdx::OBJ_FRAGMENT, 1)), None);
    }

    /// A fill whose curve no longer lies on its ring (moved away in ChemDraw) is left out, and
    /// so is one on atoms that make no ring.
    #[test]
    fn a_fill_off_its_ring_is_left_out() {
        let m = triangle();
        let bytes = molecule_to_cdx_document(&m);
        let mut doc = cdx_codec::parse(&bytes).unwrap();
        let curve = doc.children[0].children.iter_mut().find(|c| c.tag == OBJ_CURVE).unwrap();
        let points = curve.prop(PROP_CURVE_POINTS).unwrap().to_vec();
        let mut moved = points.clone();
        // The y of every point, 1 pt further down.
        for k in 0..(points.len() - 2) / 8 {
            let at = 2 + k * 8;
            let y = i32::from_le_bytes(points[at..at + 4].try_into().unwrap()) + 65536;
            moved[at..at + 4].copy_from_slice(&y.to_le_bytes());
        }
        curve.set(PROP_CURVE_POINTS, moved);
        let read = read_cdx(&cdx_codec::write(&doc)).unwrap();
        assert!(read.molecule.ring_fills.is_empty());
        assert_eq!(read.other_objects, 0, "not a shape either");

        // The triangle's fill over the chain C–C–C it becomes without a bond: no ring.
        let doc = cdx_codec::parse(&bytes).unwrap();
        let mut fills = Vec::new();
        read_ring_fills(&doc.children[0], &ColorTable::of(&doc), &mut fills);
        assert_eq!(fills.len(), 1);
        let mut chain = read_cdx(&bytes).unwrap().molecule;
        chain.ring_fills.clear();
        let b = chain.bonds[2].id;
        chain.bonds.retain(|x| x.id != b);
        link_ring_fills(&mut chain, fills.into_iter().map(|(_, f)| f).collect());
        assert!(chain.ring_fills.is_empty());
    }

    /// The triangle with every one of this module's tags: its fill, a shadow, and a bond drawn
    /// in chalk, tuned, over an underlay.
    fn every_tag() -> Molecule {
        let mut m = triangle();
        let shadow = Shadow { color: [1, 2, 3, 4], offset: [0.1, -1e-3], blur: 0.25 };
        for a in &mut m.atoms {
            a.shadow = Some(shadow);
        }
        let bond = &mut m.bonds[0];
        bond.line_style = super::super::LineStyle::Chalk;
        bond.line_params = super::super::LineParams { grain: 1.5, variation: 2, ..Default::default() };
        bond.underlay = Some([10, 200, 30, 90]);
        m
    }

    /// The names of this module's four tags.
    const OWN_TAGS: [&str; 4] = [RING_FILL_TAG, SHADOW_TAG, LINE_STYLE_TAG, UNDERLAY_TAG];

    /// Every object tag in `obj` named one of [`OWN_TAGS`], given the value `change` makes of
    /// its text (`None`: no value at all).
    fn retag(obj: &mut CdxObject, change: &dyn Fn(&str) -> Option<String>) {
        for c in &mut obj.children {
            match OWN_TAGS.into_iter().find(|name| is_tag_named(c, name)) {
                Some(name) => {
                    let value = change(&tag_text(c).unwrap_or_default());
                    *c = object_tag(c.id, name, value.as_deref());
                }
                None => retag(c, change),
            }
        }
    }

    /// The texts of every object tag in `obj` named one of [`OWN_TAGS`] (`""` for none).
    fn own_tag_texts(obj: &CdxObject) -> Vec<String> {
        let mut out = Vec::new();
        for c in &obj.children {
            if OWN_TAGS.into_iter().any(|name| is_tag_named(c, name)) {
                out.push(tag_text(c).unwrap_or_default());
            }
            out.extend(own_tag_texts(c));
        }
        out
    }

    /// The appearance of `m` this module's tags carry: its fills, each bond's look, tuning and
    /// underlay, and each atom's shadow.
    fn appearance(m: &Molecule) -> String {
        let bonds: Vec<_> = m.bonds.iter().map(|b| (b.line_style, b.line_params, b.underlay)).collect();
        let shadows: Vec<_> = m.atoms.iter().map(|a| a.shadow).collect();
        format!("{:?} {bonds:?} {shadows:?}", m.ring_fills)
    }

    /// `doc` read back through CDX and through CDXML.
    fn read_both(doc: &CdxObject) -> [cdx::CdxImport; 2] {
        let from_cdx = read_cdx(&cdx_codec::write(doc)).unwrap();
        let from_cdxml = cdx::read_cdxml(&cdx::cdxml_of_document(doc)).unwrap();
        [from_cdx, from_cdxml]
    }

    /// `text` with the version word `version` appended, as a later writer might put it.
    fn with_version(text: &str, version: &str) -> Option<String> {
        Some(format!("{text} {version}").trim().to_string())
    }

    /// Each of the four tags is written in its version 1 form, without a version word, as
    /// before tags had versions, so releases that expect exactly these words still read them.
    #[test]
    fn every_tag_is_written_without_a_version() {
        let doc = cdx_codec::parse(&molecule_to_cdx_document(&every_tag())).unwrap();
        let mut texts = own_tag_texts(&doc);
        texts.sort();
        assert_eq!(texts, ["", "1 2 3 4 0.1 -0.001 0.25", "10 200 30 90", "chalk grain=1.5 variation=2"]);
        let fill = doc.children[0].children.iter().find(|c| is_ring_fill(c)).unwrap();
        assert_eq!(tag_named(fill, RING_FILL_TAG).unwrap().prop(PROP_TAG_VALUE), None, "the fill's tag has no value");
        let xml = cdx::molecule_to_cdxml(&every_tag());
        assert!(!xml.contains("v=1"), "{xml}");
    }

    /// A tag as written (no `v` word, a fill's tag with no value) and the same tag with `v=1`
    /// both read as version 1, to the same appearance.
    #[test]
    fn a_tag_without_a_version_or_with_v1_reads_the_same() {
        let m = every_tag();
        let mut doc = cdx_codec::parse(&molecule_to_cdx_document(&m)).unwrap();
        for read in read_both(&doc) {
            assert_eq!(appearance(&read.molecule), appearance(&m));
            assert_eq!(read.other_objects, 0);
        }
        retag(&mut doc, &|text| with_version(text, "v=1"));
        let mut texts = own_tag_texts(&doc);
        texts.sort();
        assert_eq!(
            texts,
            ["1 2 3 4 0.1 -0.001 0.25 v=1", "10 200 30 90 v=1", "chalk grain=1.5 variation=2 v=1", "v=1"]
        );
        for read in read_both(&doc) {
            assert_eq!(appearance(&read.molecule), appearance(&m));
            assert_eq!(read.other_objects, 0);
        }
    }

    /// A tag of any version but 1 (or whose version does not read) is ignored:
    /// the structure reads as it would without it, a fill's curve as a shape of its own. The
    /// tags are this library's own, so `cdx_kept` does not keep them either: saving the read
    /// structure writes none of them.
    #[test]
    fn a_tag_of_a_later_version_is_ignored() {
        let m = every_tag();
        let plain = {
            let mut p = m.clone();
            p.ring_fills.clear();
            for a in &mut p.atoms {
                a.shadow = None;
            }
            for b in &mut p.bonds {
                (b.line_style, b.line_params, b.underlay) = Default::default();
            }
            p
        };
        for version in ["v=2", "v=999", "v=x", "v=0"] {
            let mut doc = cdx_codec::parse(&molecule_to_cdx_document(&m)).unwrap();
            retag(&mut doc, &|text| with_version(text, version));
            for read in read_both(&doc) {
                assert_eq!(appearance(&read.molecule), appearance(&plain), "{version}");
                assert_eq!(read.other_objects, 1, "{version}: the curve is a shape");
                let again = cdx_codec::parse(&molecule_to_cdx_document(&read.molecule)).unwrap();
                assert!(own_tag_texts(&again).is_empty(), "{version}");
            }
        }
    }

    #[test]
    fn a_fill_is_read_onto_its_atoms_in_ring_order() {
        let m = triangle();
        let read = read_cdx(&molecule_to_cdx_document(&m)).unwrap().molecule;
        let ids: Vec<u32> = read.atoms.iter().map(|a| a.id).collect();
        assert_eq!(read.ring_fills, [RingFill { atoms: ids, color: [1, 2, 3, 4] }]);
    }
}
