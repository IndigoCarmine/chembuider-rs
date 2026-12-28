//! The page shapes in a new document: each as the object it was read from, so an orbital stays
//! an orbital and a TLC plate a plate. What it took from its document (a colour of the table, the
//! widths of its lines, its place in the stack) is written as the new document's.

use super::{
    Molecule, OBJ_ARROW, OBJ_CURVE, OBJ_GRAPHIC, P, PROP_BOLD_WIDTH, PROP_CAPTION_SIZE, PROP_CENTER_3D,
    PROP_CURVE_POINTS, PROP_CURVE_POINTS_3D, PROP_HASH_SPACING, PROP_HEAD_3D, PROP_LINE_WIDTH, PROP_MAJOR_AXIS_END_3D,
    PROP_MINOR_AXIS_END_3D, PROP_REPRESENTS, PROP_SUPERSEDED_BY, PROP_TAIL_3D, Shape, Shown, When, Widths, tlc,
    z_order,
};
use crate::config::TlcDesign;
use crate::molecule::cdx::{self, OBJ_BOND, OBJ_FRAGMENT, OBJ_GROUP, OBJ_NODE, OBJ_TEXT, PROP_TEXT};
use crate::molecule::cdx_codec::CdxObject;
use crate::molecule::cdx_colors::{self, ColorTable};
use crate::molecule::cdx_look::set_z;

const PROP_BACKGROUND_COLOR: u16 = 0x0302;

/// The object a shape was read from, with what it took from its document.
#[derive(Debug, Clone)]
pub(super) struct Source {
    object: CdxObject,
    /// The colours of the object and of all in it, each before what it holds.
    colors: Vec<Option<[u8; 4]>>,
    widths: Widths,
}

impl Source {
    pub fn of(obj: &CdxObject, colors: &ColorTable, widths: Widths) -> Self {
        fn clean(obj: &CdxObject, colors: &ColorTable, seen: &mut Vec<Option<[u8; 4]>>) -> CdxObject {
            seen.push(cdx_colors::foreground(obj, colors));
            let colors = &colors.inside(obj);
            // Objects are named by ids, which are given anew, and a background by its document's
            // table.
            let foreign = [PROP_REPRESENTS, PROP_SUPERSEDED_BY, PROP_BACKGROUND_COLOR];
            let props = obj.props.iter().filter(|(t, _)| !foreign.contains(t)).cloned().collect();
            // A symbol holds its word.
            let own = |c: &&CdxObject| matches!(c.tag, tlc::OBJ_LANE | tlc::OBJ_SPOT | OBJ_TEXT);
            let children = obj.children.iter().filter(own).map(|c| clean(c, colors, seen)).collect();
            CdxObject { tag: obj.tag, id: obj.id, props, children }
        }
        let mut seen = Vec::new();
        let object = clean(obj, colors, &mut seen);
        Source { object, colors: seen, widths }
    }

    /// The object in a document of `colors` and `widths`, moved by `shift` (CDX units).
    fn write(&self, shift: P, next: &mut u32, colors: &mut ColorTable, widths: Widths) -> CdxObject {
        fn renew(obj: &mut CdxObject, of: &mut dyn Iterator<Item = u16>, shift: P, next: &mut u32) {
            *next += 1;
            obj.id = *next;
            if let Some(color) = of.next() {
                obj.set(cdx_colors::PROP_FOREGROUND_COLOR, color.to_le_bytes().to_vec());
                // Its fonts are its document's too, so it is in the usual one.
                if let Some((_, text)) = obj.prop(PROP_TEXT).and_then(cdx::parse_cdx_string) {
                    obj.set(PROP_TEXT, cdx::cdx_string_with_colors(&[(0, 0, color)], &text));
                }
            }
            obj.props.iter_mut().for_each(|(tag, value)| moved(*tag, value, shift));
            obj.children.iter_mut().for_each(|c| renew(c, of, shift, next));
        }
        let mut object = self.object.clone();
        renew(&mut object, &mut self.colors.iter().map(|c| colors.index_of(*c)), shift, next);
        let own = self.widths;
        for (tag, own, usual) in [
            (PROP_LINE_WIDTH, own.line, widths.line),
            (PROP_BOLD_WIDTH, own.bold, widths.bold),
            (PROP_HASH_SPACING, own.hash, widths.hash),
        ] {
            if (own - usual).abs() > 1e-4 {
                object.set(tag, ((own * cdx::PT).round() as i32).to_le_bytes().to_vec());
            }
        }
        if (own.caption - widths.caption).abs() > 1e-4 {
            object.set(PROP_CAPTION_SIZE, ((own.caption * 20.0).round() as i16).to_le_bytes().to_vec());
        }
        object
    }
}

/// Move the points of the property `tag`, `value`.
fn moved(tag: u16, value: &mut [u8], [dx, dy]: P) {
    // Where its points begin, how many numbers each has, and which of them are x and y.
    let (from, size, x, y) = match tag {
        cdx::PROP_2D_POSITION | cdx::PROP_BOUNDING_BOX => (0, 2, 1, 0),
        _ if tlc::PROP_CORNERS.contains(&tag) => (0, 2, 1, 0),
        PROP_CURVE_POINTS => (2, 2, 1, 0),
        cdx::PROP_3D_POSITION
        | PROP_HEAD_3D
        | PROP_TAIL_3D
        | PROP_CENTER_3D
        | PROP_MAJOR_AXIS_END_3D
        | PROP_MINOR_AXIS_END_3D => (0, 3, 0, 1),
        PROP_CURVE_POINTS_3D => (2, 3, 0, 1),
        _ => return,
    };
    let numbers = value.get_mut(from..).unwrap_or_default().as_chunks_mut::<4>().0;
    for point in numbers.chunks_exact_mut(size) {
        for (k, by) in [(x, dx), (y, dy)] {
            point[k] = i32::from_le_bytes(point[k]).saturating_add(by.round() as i32).to_le_bytes();
        }
    }
}

/// The shapes a new document has. A charge that is a symbol is not among them: the atoms are
/// written with their charges.
fn written(mol: &Molecule) -> impl Iterator<Item = &Shape> {
    mol.shapes.iter().flat_map(|s| &s.0.shapes).filter(|s| s.when != When::InLook)
}

/// The points the shapes of `mol` reach to, in its units.
pub(crate) fn corners(mol: &Molecule) -> impl Iterator<Item = [f32; 2]> {
    let shown = mol.shapes.iter().flat_map(|s| s.drawn(TlcDesign::default())).filter(|d| d.when != When::InLook);
    shown
        .flat_map(|d| match &d.what {
            Shown::Polygon { points, .. } => points.as_slice(),
            Shown::Text { at, .. } => std::slice::from_ref(at),
        })
        .copied()
}

/// Put the shapes of `mol` on the page `objects` of the new document `doc`, everything else
/// being there, moved by `shift` (CDX units). Then everything has a height in the stack, so that
/// the shapes lie behind or over the structures as they did.
pub(crate) fn insert(
    mol: &Molecule,
    doc: &CdxObject,
    shift: (f64, f64),
    next: &mut u32,
    colors: &mut ColorTable,
    objects: &mut Vec<CdxObject>,
) {
    let widths = Widths::DEFAULT.inside(doc);
    let (mut behind, mut over) = (Vec::new(), Vec::new());
    for shape in written(mol) {
        let object = shape.source.write([shift.0, shift.1], next, colors, widths);
        if shape.over { over.push(object) } else { behind.push(object) }
    }
    if behind.is_empty() && over.is_empty() {
        return;
    }
    let mut z = 0u16;
    for object in &mut behind {
        z = z.saturating_add(1);
        set_z(object, z);
    }
    let mut rest = Vec::new();
    stack(objects, &mut rest);
    // Those with a height keep their order.
    rest.sort_by_key(|(z, _)| *z);
    for (_, z_of) in rest {
        z = z.saturating_add(1);
        *z_of = z.to_le_bytes().to_vec();
    }
    for object in &mut over {
        z = z.saturating_add(1);
        set_z(object, z);
    }
    objects.splice(0..0, behind);
    objects.append(&mut over);
}

/// The heights of `objects`, and of the nodes and bonds in them, to be written.
fn stack<'a>(objects: &'a mut [CdxObject], out: &mut Vec<(u16, &'a mut Vec<u8>)>) {
    for object in objects {
        let holds = matches!(object.tag, OBJ_FRAGMENT | OBJ_GROUP);
        if holds || matches!(object.tag, OBJ_NODE | OBJ_BOND | OBJ_TEXT | OBJ_GRAPHIC | OBJ_CURVE | OBJ_ARROW) {
            let z = z_order(object).unwrap_or(0);
            set_z(object, z);
            let CdxObject { props, children, .. } = object;
            let (_, value) = props.iter_mut().find(|(t, _)| *t == super::PROP_Z_ORDER).expect("just set");
            out.push((z, value));
            if holds {
                stack(children, out);
            }
        }
    }
}
