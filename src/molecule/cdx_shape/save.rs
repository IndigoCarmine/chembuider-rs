//! Writing page shapes ([`PageShape`]) into a ChemDraw document.
//!
//! One read from the document it is saved into stays where it is there, byte for byte when it was
//! not edited ([`update`]); any other is written new on the page ([`add`]). An arrow is written
//! as ChemDraw does, with the line or arc `graphic` it supersedes beside it. What lies over the
//! structures is said by the stack ([`stack`]).

use std::collections::{HashMap, HashSet};

use super::super::cdx::{self, PROP_BOUNDING_BOX, PT};
use super::super::cdx_appearance;
use super::super::cdx_codec::CdxObject;
use super::super::cdx_colors::{self, ColorTable, PROP_FOREGROUND_ALPHA, PROP_FOREGROUND_COLOR};
use super::super::{cdx_curly, cdx_page};
use super::arrow::{PROP_ARROWHEAD_HEAD, PROP_ARROWHEAD_TAIL, PROP_ARROWHEAD_TYPE, PROP_HEAD_SIZE, PROP_SHAFT_SPACING};
use super::draw::Shown;
use super::object::{SHAPE_TAG, arc_centre, named};
use super::*;

const PROP_BACKGROUND_COLOR: u16 = 0x0302;

/// By the id each shape is written under, whether it lies over the structures ([`stack`]).
pub(crate) type Over = HashMap<u32, bool>;

fn shapes(mol: &Molecule) -> impl Iterator<Item = &PageShape> {
    mol.objects.iter().filter_map(PageObject::as_shape)
}

/// Whether anything of `obj` could be a page shape.
fn may_have_shapes(obj: &CdxObject) -> bool {
    obj.children.iter().any(|c| {
        matches!(c.tag, OBJ_GRAPHIC | OBJ_CURVE | OBJ_ARROW | OBJ_TLC_PLATE)
            || matches!(c.tag, cdx::OBJ_PAGE | OBJ_GROUP | OBJ_FRAGMENT) && may_have_shapes(c)
    })
}

/// Bring the shapes `doc` has in line with those of `mol` that were read from it: one edited is
/// changed where it is, one deleted taken out. `shift` (CDX units) moves all of `mol`. `read`
/// gives what reading `doc` makes of it.
#[allow(clippy::too_many_arguments)]
pub(crate) fn update(
    doc: &mut CdxObject,
    mol: &Molecule,
    shift: (f64, f64),
    next: &mut u32,
    colors: &mut ColorTable,
    over: &mut Over,
    read: impl Fn(&CdxObject) -> Option<Molecule>,
) {
    if !may_have_shapes(doc) {
        return;
    }
    let Some(was) = read(doc) else { return };
    let mut now: HashMap<u32, &PageShape> = HashMap::new();
    for shape in shapes(mol) {
        if let Some(source) = shape.source {
            now.entry(source).or_insert(shape);
        }
    }
    let was: HashMap<u32, &PageShape> = shapes(&was).filter_map(|s| Some((s.source?, s))).collect();
    if was.is_empty() {
        return;
    }
    let mut edit = Edit { was, now, shift, next, colors, over };
    for page in doc.children.iter_mut().filter(|c| c.tag == cdx::OBJ_PAGE) {
        edit.container(page);
    }
}

struct Edit<'a> {
    /// The document's shapes and the drawing's, by the id of their ChemDraw object.
    was: HashMap<u32, &'a PageShape>,
    now: HashMap<u32, &'a PageShape>,
    shift: (f64, f64),
    next: &'a mut u32,
    colors: &'a mut ColorTable,
    over: &'a mut Over,
}

impl Edit<'_> {
    fn is_changed(&self, id: u32) -> bool {
        self.shift != (0.0, 0.0)
            || match (self.was.get(&id), self.now.get(&id)) {
                (Some(was), Some(now)) => {
                    let (a, b) = (was.contents(), now.contents());
                    a.0 != b.0 || a.2 != b.2 || a.3 != b.3
                }
                _ => true,
            }
    }

    fn container(&mut self, obj: &mut CdxObject) {
        let mut kept = Vec::with_capacity(obj.children.len());
        for mut child in std::mem::take(&mut obj.children) {
            if matches!(child.tag, OBJ_GROUP | OBJ_FRAGMENT) {
                let empty = child.children.is_empty();
                self.container(&mut child);
                // A group left empty goes too.
                if child.tag == OBJ_GROUP && child.children.is_empty() && !empty {
                    continue;
                }
                kept.push(child);
                continue;
            }
            let id = child.id;
            // The older form of an arrow goes with it.
            let of = child.prop_u32(PROP_SUPERSEDED_BY).filter(|of| self.was.contains_key(of));
            if let Some(of) = of.filter(|_| child.tag == OBJ_GRAPHIC) {
                if let Some(now) = self.now.get(&of) {
                    if self.is_changed(of) {
                        set_older(&mut child, &now.shifted(self.shift), of);
                    }
                    kept.push(child);
                }
                continue;
            }
            let Some(was) = self.was.get(&id).copied() else {
                kept.push(child);
                continue;
            };
            let Some(now) = self.now.get(&id).copied() else { continue };
            self.over.insert(id, now.is_over());
            if self.is_changed(id) {
                let (_, _, color, spots) = now.contents();
                let (_, _, old_color, old_spots) = was.contents();
                let mut new = now.shifted(self.shift);
                new.id = id;
                if color != old_color {
                    set_color(&mut new, color, self.colors);
                }
                if spots != old_spots {
                    set_spots(&mut new, spots, self.colors);
                }
                finish(&mut new, now, self.shift, self.next);
                child = new;
            }
            kept.push(child);
        }
        obj.children = kept;
    }
}

/// Every id in `obj`'s pages.
fn ids(obj: &CdxObject, out: &mut HashSet<u32>) {
    out.insert(obj.id);
    obj.children.iter().for_each(|c| ids(c, out));
}

/// The ChemDraw objects of the shapes of `mol` that `doc` does not have (its pages as they are
/// after [`update`]), with ids from `next`.
pub(crate) fn add(
    doc: &CdxObject,
    mol: &Molecule,
    shift: (f64, f64),
    next: &mut u32,
    colors: &mut ColorTable,
    over: &mut Over,
) -> Vec<CdxObject> {
    let mut there = HashSet::new();
    let pages = || doc.children.iter().filter(|c| c.tag == cdx::OBJ_PAGE);
    if shapes(mol).any(|s| s.source.is_some()) {
        pages().for_each(|p| ids(p, &mut there));
    }
    let mut widths = Widths::default().inside(doc);
    if let Some(page) = pages().next() {
        widths = widths.inside(page);
    }
    let mut out = Vec::new();
    for shape in shapes(mol) {
        // Of two with one source, a copy of the other, one is it.
        if !shape.is_known() || shape.source.is_some_and(|s| there.remove(&s)) {
            continue;
        }
        let (_, own, color, spots) = shape.contents();
        let mut o = shape.shifted(shift);
        set_color(&mut o, color, colors);
        set_spots(&mut o, spots, colors);
        for (tag, own, around) in [
            (PROP_LINE_WIDTH, own.line, widths.line),
            (PROP_BOLD_WIDTH, own.bold, widths.bold),
            (PROP_HASH_SPACING, own.hash, widths.hash),
        ] {
            o.props.retain(|(t, _)| *t != tag);
            if (own - around).abs() > 1e-4 {
                o.set(tag, ((own * PT).round() as i32).to_le_bytes().to_vec());
            }
        }
        o.props.retain(|(t, _)| *t != PROP_CAPTION_SIZE);
        if (own.caption - widths.caption).abs() > 0.01 {
            o.set(PROP_CAPTION_SIZE, ((own.caption * 20.0).round() as i16).to_le_bytes().to_vec());
        }
        // Its own parts, and a symbol's word. A tag can name atoms of the document it came from.
        o.children.retain(|c| matches!(c.tag, tlc::OBJ_LANE | tlc::OBJ_SPOT | OBJ_TEXT));
        // So can what a symbol stands for; and its place is one in that document's stack, a
        // background one of its colours.
        let foreign = [PROP_Z_ORDER, PROP_REPRESENTS, PROP_SUPERSEDED_BY, PROP_BACKGROUND_COLOR];
        o.props.retain(|(t, _)| !foreign.contains(t));
        // In the usual font: the others are of that document's table.
        for text in o.children.iter_mut().filter(|c| c.tag == OBJ_TEXT) {
            set_color(text, color, colors);
            if let Some((_, word)) = text.prop(PROP_TEXT).and_then(cdx::parse_cdx_string) {
                let color = colors.index_of(named(color));
                text.set(PROP_TEXT, cdx::cdx_string_with_colors(&[(0, 0, color)], &word));
            }
        }
        if o.tag == OBJ_ARROW {
            *next += 1;
            let mut older = CdxObject::new(OBJ_GRAPHIC, *next);
            set_older(&mut older, &o, *next + 1);
            out.push(older);
        }
        *next += 1;
        o.id = *next;
        over.insert(o.id, shape.is_over());
        renumber(&mut o, next);
        finish(&mut o, shape, shift, next);
        out.push(o);
    }
    out
}

/// New ids for all `obj` holds.
fn renumber(obj: &mut CdxObject, next: &mut u32) {
    for c in &mut obj.children {
        *next += 1;
        c.id = *next;
        renumber(c, next);
    }
}

fn set_color(o: &mut CdxObject, color: [u8; 4], colors: &mut ColorTable) {
    o.props.retain(|(t, _)| !matches!(*t, PROP_FOREGROUND_COLOR | PROP_FOREGROUND_ALPHA));
    cdx_colors::set_foreground(o, named(color), colors);
    cdx_colors::set_alpha(o, color[3]);
}

fn set_spots(o: &mut CdxObject, spots: &[[u8; 4]], colors: &mut ColorTable) {
    let lanes = o.children.iter_mut().filter(|c| c.tag == tlc::OBJ_LANE);
    let own = lanes.flat_map(|l| l.children.iter_mut().filter(|c| c.tag == tlc::OBJ_SPOT));
    for (spot, color) in own.zip(spots) {
        set_color(spot, *color, colors);
        // Said even when black: the plate can have a colour, which its spots would take on.
        if spot.prop(PROP_FOREGROUND_COLOR).is_none() {
            spot.set(PROP_FOREGROUND_COLOR, 0u16.to_le_bytes().to_vec());
        }
    }
}

/// What the object of `shape` says of itself once it is where it goes: ids for new parts, the
/// box round it where ChemDraw has one, and that it is a shape where a reader would take it for
/// something else.
fn finish(o: &mut CdxObject, shape: &PageShape, shift: (f64, f64), next: &mut u32) {
    fn number(o: &mut CdxObject, next: &mut u32) {
        for c in &mut o.children {
            if c.id == 0 {
                *next += 1;
                c.id = *next;
            }
            number(c, next);
        }
    }
    number(o, next);
    if o.tag != OBJ_GRAPHIC {
        let mut b: Option<[f64; 4]> = None;
        for d in shape.drawn() {
            if let Shown::Polygon { points, .. } = &d.what {
                for p in points {
                    let [x, y] = p.map(|v| f64::from(v) * cdx::SCALE);
                    b = Some(cdx::union(b, [x, y, x, y]));
                }
            }
        }
        match b {
            Some([l, t, r, b]) => {
                o.set(PROP_BOUNDING_BOX, cdx::rect([l + shift.0, t + shift.1, r + shift.0, b + shift.1]));
            }
            None => o.props.retain(|(t, _)| *t != PROP_BOUNDING_BOX),
        }
    }
    let tagged = cdx_appearance::tag_named(o, SHAPE_TAG).is_some();
    if o.tag == OBJ_ARROW && !tagged && (cdx_page::is_page_arrow(o) || cdx_curly::is_curly_arrow(o)) {
        *next += 1;
        o.children.push(cdx_appearance::object_tag(*next, SHAPE_TAG, Some("v=1")));
    }
}

/// Make `g` the older form of arrow `a`, whose id is `id`: a line or an arc `graphic` for
/// programs that do not know the newer one.
fn set_older(g: &mut CdxObject, a: &CdxObject, id: u32) {
    let short = |v: i16| v.to_le_bytes().to_vec();
    let (Some(head), Some(tail)) = (point_3d(a, PROP_HEAD_3D), point_3d(a, PROP_TAIL_3D)) else { return };
    let turn = a.prop_int(PROP_ANGULAR_SIZE).unwrap_or(0);
    let centre = arc_centre(tail, head, f64::from(turn) / 10.0).filter(|_| turn != 0);
    g.set(PROP_SUPERSEDED_BY, id.to_le_bytes().to_vec());
    let end = centre.unwrap_or(tail);
    g.set(PROP_BOUNDING_BOX, cdx::rect([head[0], head[1], end[0], end[1]].map(|v| v * PT)));
    for tag in [PROP_FOREGROUND_COLOR, PROP_FOREGROUND_ALPHA, PROP_LINE_WIDTH, PROP_BOLD_WIDTH, PROP_LINE_TYPE] {
        g.props.retain(|(t, _)| *t != tag);
        if let Some(v) = a.prop(tag) {
            g.set(tag, v.to_vec());
        }
    }
    g.set(PROP_GRAPHIC_TYPE, short(if centre.is_some() { 2 } else { 1 }));
    let has = |tag| a.prop_int(tag).is_some_and(|v| v > 1);
    let spaced = a.prop_int(PROP_SHAFT_SPACING).is_some_and(|v| v > 0);
    let arrow = match a.prop_int(PROP_ARROWHEAD_TYPE) {
        _ if !has(PROP_ARROWHEAD_HEAD) => 0,
        Some(2) => 16,
        Some(3) if spaced => 32,
        _ if has(PROP_ARROWHEAD_TAIL) => 4,
        _ => 2,
    };
    g.set(PROP_ARROW_TYPE, short(arrow));
    g.set(PROP_HEAD_SIZE, a.prop(PROP_HEAD_SIZE).map_or_else(|| short(1000), <[u8]>::to_vec));
    if centre.is_some() {
        // ChemDraw's roundings, the sign kept (the other way for one without a head).
        let nearest = [900, 1200, 1800, 2700].into_iter().min_by_key(|v: &i32| (v - turn.abs()).abs());
        let sign = turn.signum() * if arrow == 0 { -1 } else { 1 };
        g.set(PROP_ANGULAR_SIZE, short((nearest.unwrap_or(900) * sign) as i16));
    } else {
        g.props.retain(|(t, _)| *t != PROP_ANGULAR_SIZE);
    }
}

/// Have the stack of `doc` say which of its shapes lie over the structures and which behind.
pub(crate) fn stack(doc: &mut CdxObject, over: &Over) {
    if over.is_empty() {
        return;
    }
    let mut top = None;
    fn survey(obj: &CdxObject, top: &mut Option<u16>) {
        for c in &obj.children {
            if matches!(c.tag, OBJ_FRAGMENT | OBJ_NODE | OBJ_BOND) {
                *top = (*top).max(z_order(c));
            }
            if matches!(c.tag, cdx::OBJ_PAGE | OBJ_GROUP | OBJ_FRAGMENT) {
                survey(c, top);
            }
        }
    }
    survey(doc, &mut top);
    let first = top.is_none() && over.values().any(|over| *over);
    let top = top.unwrap_or(1);
    fn put(obj: &mut CdxObject, over: &Over, top: u16, next: &mut u16, first: bool) {
        for c in &mut obj.children {
            let z = z_order(c);
            match over.get(&c.id) {
                Some(true) if z.is_none_or(|z| z <= top) => {
                    c.set(PROP_Z_ORDER, next.to_le_bytes().to_vec());
                    *next = next.saturating_add(1);
                }
                Some(false) if z.is_some_and(|z| z > top) => c.set(PROP_Z_ORDER, 0u16.to_le_bytes().to_vec()),
                Some(_) => {}
                None if first && c.tag == OBJ_FRAGMENT => c.set(PROP_Z_ORDER, top.to_le_bytes().to_vec()),
                None => {}
            }
            if matches!(c.tag, cdx::OBJ_PAGE | OBJ_GROUP) {
                put(c, over, top, next, first);
            }
        }
    }
    put(doc, over, top, &mut top.saturating_add(1), first);
}

/// Give all of the page `objects` of a new document its height in the stack, and put the shapes
/// behind the structures first and those over them last: some programs go by the one, some by
/// the other.
pub(crate) fn stack_anew(objects: &mut [CdxObject], over: &Over) {
    if over.is_empty() {
        return;
    }
    // The older form of an arrow goes with it.
    let of = |o: &CdxObject| over.get(&o.prop_u32(PROP_SUPERSEDED_BY).unwrap_or(o.id)).copied();
    let place = |o: &CdxObject| match of(o) {
        Some(false) => 0,
        None => 1,
        Some(true) => 2,
    };
    objects.sort_by_key(place);
    let first = objects.partition_point(|o| place(o) == 0);
    let last = objects.partition_point(|o| place(o) < 2);
    let mut z = 0u16;
    let mut rise = || {
        z = z.saturating_add(1);
        z.to_le_bytes().to_vec()
    };
    objects[..first].iter_mut().for_each(|o| o.set(PROP_Z_ORDER, rise()));
    let mut rest = Vec::new();
    heights(&mut objects[first..last], &mut rest);
    // Those with a height keep their order.
    rest.sort_by_key(|(z, _)| *z);
    rest.into_iter().for_each(|(_, value)| *value = rise());
    objects[last..].iter_mut().for_each(|o| o.set(PROP_Z_ORDER, rise()));
}

/// The heights of `objects`, and of the nodes and bonds in them, to be written.
fn heights<'a>(objects: &'a mut [CdxObject], out: &mut Vec<(u16, &'a mut Vec<u8>)>) {
    for object in objects {
        let holds = matches!(object.tag, OBJ_FRAGMENT | OBJ_GROUP);
        if holds || matches!(object.tag, OBJ_NODE | OBJ_BOND | OBJ_TEXT | OBJ_GRAPHIC | OBJ_CURVE | OBJ_ARROW) {
            let z = z_order(object).unwrap_or(0);
            object.set(PROP_Z_ORDER, z.to_le_bytes().to_vec());
            let CdxObject { props, children, .. } = object;
            if let Some((_, value)) = props.iter_mut().find(|(t, _)| *t == PROP_Z_ORDER) {
                out.push((z, value));
            }
            if holds {
                heights(children, out);
            }
        }
    }
}
