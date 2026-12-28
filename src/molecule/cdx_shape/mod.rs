//! What a ChemDraw page shows beside the structures and the objects the editor models
//! ([`cdx_page`](super::cdx_page)): rectangles, ovals, lines, arcs, orbitals, brackets around
//! nothing, symbols, curves, TLC plates and the arrows that are no reaction or curly arrow.
//!
//! Each is read as a [`PageShape`] ([`object`]), a page object that holds the ChemDraw object
//! itself: it can be moved, reshaped and restyled, new ones are made the same way, and one that
//! was not edited is written back as it was ([`save`]). To draw one it is reduced here to
//! [`Part`]s (outlines to fill or stroke, in points); [`draw`] makes polygons of those. A symbol
//! that stands for an atom's charge is only shown, in ChemDraw's look: elsewhere its atom shows
//! the charge.
//!
//! They are drawn in either style and for any program's document.
//!
//! The values and points are those of the CDX specification (`doc/md` of the `cdx-file-rs`
//! codec), and sizes given as numbers are hundredths of the line width. Orbitals and TLC plates
//! have a design of the editor's own, in the size and place the document gives them.
//!
//! An object that would be seen in ChemDraw and is not drawn is counted
//! ([`CdxImport::other_objects`](super::cdx::CdxImport)).

mod arrow;
mod draw;
pub(crate) mod object;
#[cfg(test)]
mod object_tests;
mod orbital;
pub(crate) mod save;
mod symbol;
#[cfg(test)]
mod tests;
mod tlc;

use std::collections::HashSet;
use std::sync::{Arc, OnceLock};

use super::Molecule;
use super::bracket::BracketShape;
use super::cdx::{self, OBJ_BOND, OBJ_FRAGMENT, OBJ_GROUP, OBJ_NODE, OBJ_TEXT, PROP_TEXT};
use super::cdx_codec::CdxObject;
use super::cdx_colors::{self, ColorTable};
use super::curly;
use super::page::PageObject;
use crate::config::TlcDesign;
use object::PageShape;

pub(crate) use draw::{Drawn, Shown};

/// A point of the page, in points.
type P = [f64; 2];

const OBJ_GRAPHIC: u16 = 0x8007;
const OBJ_CURVE: u16 = 0x8008;
const OBJ_ARROW: u16 = 0x8021;
const OBJ_TLC_PLATE: u16 = 0x801D;

const PROP_Z_ORDER: u16 = 0x000A;
const PROP_REPRESENTS: u16 = 0x000E;
const PROP_VISIBLE: u16 = 0x0011;
const PROP_SUPERSEDED_BY: u16 = 0x0013;
const PROP_HEAD_3D: u16 = 0x0207;
const PROP_TAIL_3D: u16 = 0x0208;
const PROP_CENTER_3D: u16 = 0x020D;
const PROP_MAJOR_AXIS_END_3D: u16 = 0x020E;
const PROP_MINOR_AXIS_END_3D: u16 = 0x020F;
const PROP_FADE_PERCENT: u16 = 0x0303;
const PROP_ATOM_CHARGE: u16 = 0x0421;
const PROP_BOLD_WIDTH: u16 = 0x0806;
const PROP_LINE_WIDTH: u16 = 0x0807;
const PROP_HASH_SPACING: u16 = 0x0809;
const PROP_CAPTION_SIZE: u16 = 0x081D;
const PROP_GRAPHIC_TYPE: u16 = 0x0A00;
const PROP_LINE_TYPE: u16 = 0x0A01;
const PROP_ARROW_TYPE: u16 = 0x0A02;
const PROP_RECTANGLE_TYPE: u16 = 0x0A03;
const PROP_OVAL_TYPE: u16 = 0x0A04;
const PROP_ORBITAL_TYPE: u16 = 0x0A05;
const PROP_BRACKET_TYPE: u16 = 0x0A06;
const PROP_SYMBOL_TYPE: u16 = 0x0A07;
const PROP_CURVE_TYPE: u16 = 0x0A08;
const PROP_ANGULAR_SIZE: u16 = 0x0A21;
const PROP_CURVE_POINTS: u16 = 0x0A23;
const PROP_CURVE_POINTS_3D: u16 = 0x0A2E;
const PROP_SHADOW_SIZE: u16 = 0x0A32;
const PROP_CLOSED: u16 = 0x0A39;
const PROP_CORNER_RADIUS: u16 = 0x0A3C;

const BLACK: [u8; 4] = [0, 0, 0, 255];
const WHITE: [u8; 4] = [255; 4];
/// A corner's control points, from the corner, in radii (as `chemdraw_look::page` has it).
const CORNER: f64 = 0.44803;
/// The same for a quarter of an ellipse, from its middle.
const QUARTER: f64 = 0.552_285;
/// Corner radius and shadow of a rectangle that names none, in line widths.
const DEFAULT_RADIUS: f64 = 6.0;
const DEFAULT_SHADOW: f64 = 4.0;

/// The shapes of a drawing that are shown but are no page object (the symbols of charges), shared
/// by the copies of its molecule (an undo step is one).
#[derive(Debug, Clone)]
pub(crate) struct Shapes(Arc<List>);

#[derive(Debug)]
struct List {
    /// The lowest in the document's stack first.
    shapes: Vec<Shape>,
    /// What they are drawn as, worked out once: they do not change.
    drawn: OnceLock<Vec<Drawn>>,
}

impl PartialEq for Shapes {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0) || self.0.shapes == other.0.shapes
    }
}

impl Shapes {
    pub fn drawn(&self) -> &[Drawn] {
        self.0.drawn.get_or_init(|| draw::draw(&self.0.shapes))
    }
}

/// In which of the two styles a shape is drawn here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum When {
    Always,
    /// An atom's charge as a symbol: outside ChemDraw's look the atom shows its own.
    InLook,
}

#[derive(Debug, Clone, PartialEq)]
struct Shape {
    z: u16,
    /// Over the structures: higher in the document's stack than every one of them.
    over: bool,
    when: When,
    parts: Vec<Part>,
}

/// An outline: a first point, then for each piece its two control points and its end.
#[derive(Debug, Clone, PartialEq)]
struct Path {
    start: P,
    pieces: Vec<[P; 3]>,
    closed: bool,
}

impl Path {
    fn line(points: &[P], closed: bool) -> Self {
        let pieces = points.windows(2).map(|w| [w[0], w[1], w[1]]).collect();
        Path { start: points[0], pieces, closed }
    }

    /// From the end opposite `u` round by that of `v`, as ChemDraw's dashes go.
    fn ellipse(c: P, u: P, v: P) -> Self {
        let u = [-u[0], -u[1]];
        let at = |x: f64, y: f64| [c[0] + u[0] * x + v[0] * y, c[1] + u[1] * x + v[1] * y];
        let k = QUARTER;
        let pieces = vec![
            [at(1.0, k), at(k, 1.0), at(0.0, 1.0)],
            [at(-k, 1.0), at(-1.0, k), at(-1.0, 0.0)],
            [at(-1.0, -k), at(-k, -1.0), at(0.0, -1.0)],
            [at(k, -1.0), at(1.0, -k), at(1.0, 0.0)],
        ];
        Path { start: at(1.0, 0.0), pieces, closed: true }
    }

    fn circle(c: P, r: f64) -> Self {
        Self::ellipse(c, [r, 0.0], [0.0, r])
    }

    /// The parallelogram about `c` with the half sides `u` (right) and `v` (down), its corners
    /// rounded by `r`, though by no more than half of either side. It begins where ChemDraw's
    /// dashes do.
    fn rectangle(c: P, u: P, v: P, r: f64) -> Self {
        let at = |x: f64, y: f64| [c[0] + u[0] * x + v[0] * y, c[1] + u[1] * x + v[1] * y];
        let (a, b) = (len(u), len(v));
        if r.min(a).min(b) <= 0.0 {
            return Self::line(&[at(1.0, 1.0), at(1.0, -1.0), at(-1.0, -1.0), at(-1.0, 1.0)], true);
        }
        // From a corner along each side, as a part of the half side.
        let (x, y) = ((r / a).min(1.0), (r / b).min(1.0));
        let (cx, cy) = (x * CORNER, y * CORNER);
        let mut points = Vec::new();
        for (sx, sy, first) in [(-1.0, -1.0, true), (1.0, -1.0, false), (1.0, 1.0, true), (-1.0, 1.0, false)] {
            let up = |d: f64| at(sx, sy - sy * d);
            let along = |d: f64| at(sx - sx * d, sy);
            points.push(if first {
                [up(y), up(cy), along(cx), along(x)]
            } else {
                [along(x), along(cx), up(cy), up(y)]
            });
        }
        let mut path = Path { start: points[3][3], pieces: Vec::new(), closed: true };
        for [from, a, b, to] in points {
            path.pieces.push([path.end(), from, from]);
            path.pieces.push([a, b, to]);
        }
        path
    }

    /// The arc from `from` to `to`, turning `degrees` counterclockwise on the page.
    fn arc(from: P, to: P, degrees: f64) -> Self {
        let f = |p: P| p.map(|v| v as f32);
        let pieces = curly::arc_pieces(f(from), f(to), degrees as f32);
        let d = |p: [f32; 2]| p.map(f64::from);
        Path { start: from, pieces: pieces.iter().map(|p| [d(p[1]), d(p[2]), d(p[3])]).collect(), closed: false }
    }

    /// The arc of `degrees` about `centre` as ChemDraw draws one: quarters from its anticlockwise
    /// start, and a rest that is a little flatter than a circle.
    fn arc_about(centre: P, from: P, degrees: f64) -> Self {
        let quarter = std::f64::consts::FRAC_PI_2;
        let all = degrees.abs().to_radians();
        let quarters = ((all / quarter - 1e-9).ceil() - 1.0).max(0.0);
        let rest = all - quarters * quarter;
        let flat = rest / 3.0 * (1.0 + 0.0017 * rest.powi(4));
        let mut steps = vec![(quarter, QUARTER); quarters as usize];
        steps.push((rest, flat));
        // On the page's downward axis an arc of a positive angle goes back round the centre.
        let way = -degrees.signum();
        if way > 0.0 {
            steps.reverse();
        }
        let mut p = sub(from, centre);
        let mut pieces = Vec::with_capacity(steps.len());
        for (angle, handle) in steps {
            let (sin, cos) = (angle * way).sin_cos();
            let q = [p[0] * cos - p[1] * sin, p[0] * sin + p[1] * cos];
            let along = |p: P, by: f64| add(add(centre, p, 1.0), [-p[1] * way, p[0] * way], by);
            pieces.push([along(p, handle), along(q, -handle), add(centre, q, 1.0)]);
            p = q;
        }
        Path { start: from, pieces, closed: false }
    }

    /// The open path in parts that begin at the pieces `at`.
    fn split(&self, at: &[usize]) -> Vec<Self> {
        let mut out = Vec::with_capacity(at.len() + 1);
        let (mut start, mut from) = (self.start, 0);
        for &to in at.iter().chain([&self.pieces.len()]) {
            let pieces = self.pieces[from..to].to_vec();
            let end = pieces.last().map_or(start, |p| p[2]);
            out.push(Path { start, pieces, closed: false });
            (start, from) = (end, to);
        }
        out
    }

    fn end(&self) -> P {
        self.pieces.last().map_or(self.start, |p| p[2])
    }
}

/// One thing a shape is made of.
#[derive(Debug, Clone, PartialEq)]
enum Part {
    Fill {
        path: Path,
        color: [u8; 4],
    },
    /// Filled from white at a lit point, up and to the left of the middle, to `color` at the
    /// outline.
    Shade {
        path: Path,
        color: [u8; 4],
        kind: Outline,
    },
    /// Filled from `light` at the same lit point through `middle` to `edge` at the outline.
    Tint {
        path: Path,
        light: [u8; 4],
        middle: [u8; 4],
        edge: [u8; 4],
        round: bool,
    },
    /// A spot of `color` that fades into `ground` towards its outline.
    Spot {
        path: Path,
        color: [u8; 4],
        ground: [u8; 4],
    },
    Stroke {
        path: Path,
        width: f64,
        /// The length of its dashes and of the gaps between them.
        dash: Option<f64>,
        color: [u8; 4],
    },
    /// The shadow a shape casts, moved `by`, beside it.
    Shadow {
        path: Path,
        by: P,
        color: [u8; 4],
    },
    /// Text from `at`, on its baseline, `long` in ChemDraw's font.
    Text {
        long: f64,
        at: P,
        text: String,
        size: f64,
        color: [u8; 4],
    },
}

/// So much (0 to 1) of `color` over `ground`, as opaque as `color`.
fn blend(color: [u8; 4], ground: [u8; 4], k: f64) -> [u8; 4] {
    let mix = |i: usize| (f64::from(ground[i]) + (f64::from(color[i]) - f64::from(ground[i])) * k).round() as u8;
    [mix(0), mix(1), mix(2), color[3]]
}

fn add(a: P, b: P, k: f64) -> P {
    [a[0] + b[0] * k, a[1] + b[1] * k]
}

fn sub(a: P, b: P) -> P {
    [a[0] - b[0], a[1] - b[1]]
}

fn len(v: P) -> f64 {
    v[0].hypot(v[1])
}

fn unit(v: P) -> Option<P> {
    let l = len(v);
    (l > 1e-6).then(|| [v[0] / l, v[1] / l])
}

/// Left of `u` on the page.
fn left_of(u: P) -> P {
    [u[1], -u[0]]
}

/// A 3D point property's place on the page.
fn point_3d(obj: &CdxObject, tag: u16) -> Option<P> {
    let v = obj.prop(tag).filter(|v| v.len() >= 8)?;
    let n = |i: usize| f64::from(i32::from_le_bytes([v[i], v[i + 1], v[i + 2], v[i + 3]])) / cdx::PT;
    Some([n(0), n(4)])
}

/// A 2D point property (y first).
fn point_2d(obj: &CdxObject, tag: u16) -> Option<P> {
    point_3d(obj, tag).map(|[y, x]| [x, y])
}

/// The two points of a graphic's "bounding box".
fn ends(obj: &CdxObject) -> Option<[P; 2]> {
    let [x0, y0, x1, y1] = cdx::bounding_box(obj)?.map(|v| v / cdx::PT);
    Some([[x0, y0], [x1, y1]])
}

fn hidden(obj: &CdxObject) -> bool {
    obj.prop(PROP_VISIBLE).is_some_and(|v| v.first() == Some(&0))
}

/// The lengths objects take from what they are in, in points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Widths {
    line: f64,
    bold: f64,
    hash: f64,
    /// The size of captions, in points.
    caption: f64,
}

impl Default for Widths {
    /// ChemDraw's own style, for a document that names none.
    fn default() -> Self {
        Self { line: 0.6, bold: 2.0, hash: 2.5, caption: 10.0 }
    }
}

impl Widths {
    fn inside(self, obj: &CdxObject) -> Self {
        let own = |tag, outer| match obj.prop_int(tag) {
            Some(v) if v > 0 => f64::from(v) / cdx::PT,
            _ => outer,
        };
        Self {
            line: own(PROP_LINE_WIDTH, self.line),
            bold: own(PROP_BOLD_WIDTH, self.bold),
            hash: own(PROP_HASH_SPACING, self.hash),
            caption: match obj.prop_i16(PROP_CAPTION_SIZE) {
                Some(v) if v > 0 => f64::from(v) / 20.0,
                _ => self.caption,
            },
        }
    }
}

/// How one object is drawn: its colours and lines.
struct Pen<'a> {
    obj: &'a CdxObject,
    widths: Widths,
    color: [u8; 4],
}

impl Pen<'_> {
    /// A size property, in points.
    fn size(&self, tag: u16) -> Option<f64> {
        let v = self.obj.prop(tag).filter(|v| v.len() >= 2)?;
        let v = u16::from_le_bytes([v[0], v[1]]);
        (v > 0).then(|| f64::from(v) / 100.0 * self.widths.line)
    }

    fn width(&self, bold: bool) -> f64 {
        if bold { self.widths.bold } else { self.widths.line }
    }

    fn stroke(&self, path: Path, bold: bool, dashed: bool) -> Part {
        Part::Stroke { path, width: self.width(bold), dash: dashed.then_some(self.widths.hash), color: self.color }
    }

    /// The colour inside of ChemDraw's faded kind: one with a `FadePercent` (tenths of a percent)
    /// is filled with so much of its colour over white, open curves too.
    fn faded(&self) -> Option<[u8; 4]> {
        let k = f64::from(self.obj.prop_int(PROP_FADE_PERCENT).filter(|v| (0..1000).contains(v))?) / 1000.0;
        Some(blend(self.color, WHITE, k))
    }

    /// The parts of a closed `path`: shadow, inside, then its line. Which line a filled or shaded
    /// one has is as ChemDraw has it for each combination, odd as that is.
    fn closed(&self, path: Path, s: Style) -> Vec<Part> {
        let mut parts = Vec::new();
        if s.shadow {
            // Down and to the right as the shape itself is turned.
            let by = self.size(PROP_SHADOW_SIZE).unwrap_or(DEFAULT_SHADOW * self.widths.line);
            let by = [0, 1].map(|k| by * (s.along[0][k] + s.along[1][k]));
            // Under a shaded rectangle it is laid down twice.
            for _ in 0..=usize::from(s.kind == Outline::Rectangle && s.shaded && !s.filled) {
                parts.push(Part::Shadow { path: path.clone(), by, color: self.color });
            }
        }
        if s.filled {
            parts.push(Part::Fill { path: path.clone(), color: self.color });
        } else if let Some(color) = self.faded() {
            parts.push(Part::Fill { path: path.clone(), color });
        } else if s.shaded {
            parts.push(Part::Shade { path: path.clone(), color: self.color, kind: s.kind });
        }
        let (line, bold) = match s.kind {
            _ if !(s.shaded || s.filled) => (true, s.bold),
            Outline::Path => (s.bold, s.bold),
            Outline::Rectangle => (s.bold || !s.filled, s.bold),
            Outline::Ellipse => (s.bold || !s.dashed, s.bold),
            Outline::Circle if s.filled => (s.dashed, false),
            Outline::Circle => (true, s.bold),
        };
        if line {
            parts.push(self.stroke(path, bold, s.dashed));
        }
        parts
    }
}

/// What ChemDraw draws a closed outline as.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Outline {
    #[default]
    Path,
    Rectangle,
    /// One along the page's axes; any other is a path.
    Ellipse,
    Circle,
}

impl Outline {
    fn of_ellipse(u: P, v: P) -> Self {
        let flat = |p: P| p[0].abs().min(p[1].abs()) < 0.01;
        match flat(u) && flat(v) {
            _ if (len(u) - len(v)).abs() < 0.01 => Outline::Circle,
            true => Outline::Ellipse,
            false => Outline::Path,
        }
    }
}

/// How a closed outline is drawn.
#[derive(Debug, Clone, Copy, Default)]
struct Style {
    shadow: bool,
    shaded: bool,
    kind: Outline,
    /// The directions of its two axes.
    along: [P; 2],
    filled: bool,
    dashed: bool,
    bold: bool,
}

// --- Reading ---

/// Whether `rectangle` is one [`cdx_look::Reader::boxes`](super::cdx_look) keeps for earlier
/// versions, whose look drew it itself: a black, unfilled rounded one of the document's line.
pub(crate) fn in_look_box(obj: &CdxObject, colors: &ColorTable) -> bool {
    obj.tag == OBJ_GRAPHIC
        && obj.prop_i16(PROP_GRAPHIC_TYPE) == Some(3)
        && obj.prop_int(PROP_RECTANGLE_TYPE).is_some_and(|t| t & 1 != 0 && t & !3 == 0)
        && obj.prop_int(PROP_CORNER_RADIUS).is_some_and(|v| v > 0)
        && cdx::bounding_box(obj).is_some()
        && !turned(obj)
        && obj.prop(PROP_FADE_PERCENT).is_none()
        && in_look_pen(obj, colors)
}

/// The same of `graphic`, a round bracket, when it is no side of an editor's one.
pub(crate) fn in_look_bracket(obj: &CdxObject, colors: &ColorTable) -> bool {
    obj.prop_int(PROP_BRACKET_TYPE) == Some(5) && in_look_pen(obj, colors)
}

fn in_look_pen(obj: &CdxObject, colors: &ColorTable) -> bool {
    !hidden(obj)
        && cdx_colors::foreground(obj, colors).is_none()
        && cdx_colors::alpha(obj) == u8::MAX
        && obj.prop(PROP_LINE_WIDTH).is_none()
}

/// Whether a rectangle's sides are not along the page's.
fn turned(obj: &CdxObject) -> bool {
    let (Some(c), Some(m)) = (point_3d(obj, PROP_CENTER_3D), point_3d(obj, PROP_MAJOR_AXIS_END_3D)) else {
        return false;
    };
    // Its shadow turns with it, a quarter too.
    let d = sub(m, c);
    let down = point_3d(obj, PROP_MINOR_AXIS_END_3D).is_none_or(|n| n[1] >= c[1]);
    d[1].abs() > 0.01 || d[0] < 0.0 || !down
}

struct Reader<'a> {
    /// The objects drawn already (as page objects).
    taken: &'a HashSet<u32>,
    /// Every object's id, for what a graphic is superseded by.
    ids: HashSet<u32>,
    /// The highest a structure is in the stack.
    top: Option<u16>,
    /// The symbols of charges.
    shapes: Vec<Shape>,
    /// The rest, with where each is in the stack.
    objects: Vec<(u16, PageShape)>,
    /// The objects seen in ChemDraw that are not drawn.
    others: usize,
}

/// The shapes of `doc`'s pages, but for the objects `taken`, put into `mol`; gives the number of
/// objects that are not drawn.
pub(crate) fn read(doc: &CdxObject, taken: &HashSet<u32>, colors: &ColorTable, mol: &mut Molecule) -> usize {
    let mut reader =
        Reader { taken, ids: HashSet::new(), top: None, shapes: Vec::new(), objects: Vec::new(), others: 0 };
    let widths = Widths::default().inside(doc);
    let pages = || doc.children.iter().filter(|c| c.tag == cdx::OBJ_PAGE);
    pages().for_each(|p| reader.survey(p));
    pages().for_each(|p| reader.container(p, colors, widths));
    let Reader { mut shapes, mut objects, others, .. } = reader;
    // After everything else, so that the ids of the rest are what they are without them.
    objects.sort_by_key(|(z, _)| *z);
    for (_, shape) in objects {
        mol.push_object(PageObject::Shape(shape));
    }
    if !shapes.is_empty() {
        shapes.sort_by_key(|s| s.z);
        mol.shapes = Some(Shapes(Arc::new(List { shapes, drawn: Default::default() })));
    }
    others
}

fn z_order(obj: &CdxObject) -> Option<u16> {
    obj.prop_i16(PROP_Z_ORDER).map(|z| z as u16)
}

impl Reader<'_> {
    fn survey(&mut self, obj: &CdxObject) {
        for c in &obj.children {
            match c.tag {
                OBJ_FRAGMENT | OBJ_NODE | OBJ_BOND => self.top = self.top.max(z_order(c)),
                _ => {
                    self.ids.insert(c.id);
                }
            }
            if matches!(c.tag, OBJ_GROUP | OBJ_FRAGMENT) {
                self.survey(c);
            }
        }
    }

    fn container(&mut self, obj: &CdxObject, colors: &ColorTable, widths: Widths) {
        let colors = &colors.inside(obj);
        let widths = widths.inside(obj);
        for c in &obj.children {
            if matches!(c.tag, OBJ_GROUP | OBJ_FRAGMENT) {
                self.container(c, colors, widths);
                continue;
            }
            if self.taken.contains(&c.id) || hidden(c) {
                continue;
            }
            match c.tag {
                OBJ_GRAPHIC | OBJ_CURVE | OBJ_ARROW | OBJ_TLC_PLATE => self.shape(c, colors, widths),
                // What else a fragment holds is its structure's.
                _ if obj.tag == OBJ_FRAGMENT => {}
                // A text with characters that was not read has no place on the page.
                OBJ_TEXT => {
                    let text = c.prop(PROP_TEXT).and_then(cdx::parse_cdx_string).map(|(_, t)| t);
                    self.others += usize::from(text.is_some_and(|t| !t.trim().is_empty()));
                }
                _ => self.others += usize::from(is_seen(c.tag)),
            }
        }
    }

    fn shape(&mut self, obj: &CdxObject, colors: &ColorTable, widths: Widths) {
        // The older form of an object beside it is that object.
        if obj.prop_u32(PROP_SUPERSEDED_BY).is_some_and(|id| self.ids.contains(&id)) {
            return;
        }
        let [r, g, b, _] = cdx_colors::foreground(obj, colors).unwrap_or(BLACK);
        let pen = Pen { obj, widths: widths.inside(obj), color: [r, g, b, cdx_colors::alpha(obj)] };
        // Undefined: nothing to see.
        if obj.tag == OBJ_GRAPHIC && obj.prop_int(PROP_GRAPHIC_TYPE).unwrap_or(0) == 0 {
            return;
        }
        let spots = if obj.tag == OBJ_TLC_PLATE { tlc::spot_colors(obj, colors) } else { Vec::new() };
        let Some(parts) = parts_of(&pen, &spots, TlcDesign::Lines) else {
            self.others += 1;
            return;
        };
        if parts.is_empty() {
            return;
        }
        let z = z_order(obj);
        let over = z.zip(self.top).is_some_and(|(z, top)| z > top);
        if obj.tag == OBJ_GRAPHIC && obj.prop_i16(PROP_GRAPHIC_TYPE) == Some(7) && shows_charge(obj) {
            self.shapes.push(Shape { z: z.unwrap_or(0), over, when: When::InLook, parts });
        } else {
            self.objects.push((z.unwrap_or(0), PageShape::read(&pen, spots, over)));
        }
    }
}

/// What the object of `pen` is drawn as; `spots` are the colours of a TLC plate's spots
/// ([`tlc::spot_colors`]). `None` for one that cannot be read.
fn parts_of(pen: &Pen, spots: &[[u8; 4]], design: TlcDesign) -> Option<Vec<Part>> {
    match pen.obj.tag {
        OBJ_GRAPHIC => match pen.obj.prop_int(PROP_GRAPHIC_TYPE).unwrap_or(0) {
            1 | 2 => line(pen),
            3 => rectangle(pen),
            4 => oval(pen),
            5 => orbital::parts(pen),
            6 => loose_bracket(pen),
            7 => symbol::parts(pen),
            _ => None,
        },
        OBJ_CURVE => curve(pen),
        OBJ_ARROW => arrow::parts(pen),
        OBJ_TLC_PLATE => tlc::parts(pen, spots, design),
        _ => None,
    }
}

/// Whether an object of type `tag` that is not read is one ChemDraw shows. The others only
/// record something (a reaction scheme, an annotation, a bracketed group's members, a chemical
/// property, whose text is a text of its own) or lay out ChemDraw's window.
fn is_seen(tag: u16) -> bool {
    !matches!(
        tag,
        0x800B // template grid
            | 0x800D | 0x800E // reaction scheme and step
            | 0x800F // object definition
            | 0x8011 // object tag
            | 0x8014 // cross-reference
            | 0x8015 // splitter
            | 0x8017
            ..=0x8019 // bracketed group, bracket attachment, crossing bond
            | 0x8020 // chemical property
            | 0x8029 | 0x802A // R-logic
            | 0x802B // annotation
            | 0x8030 | 0x8031 // document properties
            | 0x8032 // coloured area, read with the rings
    )
}

/// Whether a symbol stands for an atom's charge (`RepresentsProperty`: object, property).
/// ChemDraw says so of the words (Rac, Abs, Rel) as well, which no atom shows.
fn shows_charge(obj: &CdxObject) -> bool {
    let v = obj.prop(PROP_REPRESENTS).unwrap_or_default();
    !obj.prop_int(PROP_SYMBOL_TYPE).is_some_and(|t| symbol::WORDS.contains(&t))
        && v.as_chunks::<6>().0.iter().any(|e| u16::from_le_bytes([e[4], e[5]]) == PROP_ATOM_CHARGE)
}

/// A line or an arc, with the arrowheads an older document gives it.
fn line(pen: &Pen) -> Option<Vec<Part>> {
    let [first, second] = ends(pen.obj)?;
    let heads = arrow::Heads::of_graphic(pen);
    let path = if pen.obj.prop_i16(PROP_GRAPHIC_TYPE) == Some(2) {
        // The end and the centre, as `cdx_curly::read_graphic` has it.
        let degrees = pen.obj.prop_int(PROP_ANGULAR_SIZE).map_or(90.0, |v| f64::from(v) / 10.0);
        // ChemDraw turns one without a head, or without a size of it, the other way.
        let sized = pen.obj.prop(arrow::PROP_HEAD_SIZE).is_some();
        let degrees = if heads.any() && sized { degrees } else { -degrees };
        let d = sub(first, second);
        let (sin, cos) = degrees.to_radians().sin_cos();
        let from = add(second, [d[0] * cos - d[1] * sin, d[0] * sin + d[1] * cos], 1.0);
        if degrees.abs() >= 359.9 { Path::circle(second, len(d)) } else { Path::arc(from, first, degrees) }
    } else {
        Path::line(&[second, first], false)
    };
    arrow::with_heads(pen, path, heads)
}

/// The middle of a rectangle and its half sides, which need not be along the page's.
fn axes(pen: &Pen) -> Option<[P; 3]> {
    let at = |tag| point_3d(pen.obj, tag);
    if let (Some(c), Some(major), Some(minor)) =
        (at(PROP_CENTER_3D), at(PROP_MAJOR_AXIS_END_3D), at(PROP_MINOR_AXIS_END_3D))
    {
        let (u, v) = (sub(major, c), sub(minor, c));
        if len(u) > 0.0 && len(v) > 0.0 {
            return Some([c, u, v]);
        }
    }
    None
}

fn rectangle(pen: &Pen) -> Option<Vec<Part>> {
    let t = pen.obj.prop_int(PROP_RECTANGLE_TYPE).unwrap_or(0);
    let has = |bit: i32| t & bit != 0;
    let [c, u, v] = match axes(pen) {
        Some(axes) => axes,
        None => {
            let [a, b] = ends(pen.obj)?;
            let half = [(b[0] - a[0]).abs() / 2.0, (b[1] - a[1]).abs() / 2.0];
            [[(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0], [half[0], 0.0], [0.0, half[1]]]
        }
    };
    let r = if has(1) { pen.size(PROP_CORNER_RADIUS).unwrap_or(DEFAULT_RADIUS * pen.widths.line) } else { 0.0 };
    let style = Style {
        shadow: has(2),
        shaded: has(4),
        filled: has(8),
        dashed: has(16),
        bold: has(32),
        kind: Outline::Rectangle,
        along: along(u, v),
    };
    Some(pen.closed(Path::rectangle(c, u, v, r), style))
}

fn along(u: P, v: P) -> [P; 2] {
    [unit(u).unwrap_or([1.0, 0.0]), unit(v).unwrap_or([0.0, 1.0])]
}

fn oval(pen: &Pen) -> Option<Vec<Part>> {
    let t = pen.obj.prop_int(PROP_OVAL_TYPE).unwrap_or(0);
    let has = |bit: i32| t & bit != 0;
    let [c, u, v] = match axes(pen) {
        Some(axes) => axes,
        // The end of the longer axis, then the centre: a circle is all that says.
        None => {
            let [end, c] = ends(pen.obj)?;
            let u = sub(end, c);
            [c, u, left_of(u)]
        }
    };
    let v = if has(1) { unit(v).map_or(v, |d| [d[0] * len(u), d[1] * len(u)]) } else { v };
    let kind = Outline::of_ellipse(u, v);
    let style = Style {
        shadow: has(32),
        shaded: has(2),
        filled: has(4),
        dashed: has(8),
        bold: has(16),
        kind,
        along: along(u, v),
    };
    Some(pen.closed(Path::ellipse(c, u, v), style))
}

/// Brackets that are no bracketed group's: a pair round its box, or one side through two ends.
/// `LipSize` changes nothing in ChemDraw.
fn loose_bracket(pen: &Pen) -> Option<Vec<Part>> {
    let [a, b] = ends(pen.obj)?;
    let kind = pen.obj.prop_int(PROP_BRACKET_TYPE).unwrap_or(0);
    let shape = match kind {
        0 | 5 => BracketShape::Round,
        1 | 3 => BracketShape::Square,
        2 | 4 => BracketShape::Curly,
        _ => return None,
    };
    let sides = if kind < 3 {
        let (mut x0, mut x1) = (a[0].min(b[0]), a[0].max(b[0]));
        let (y0, y1) = (a[1].min(b[1]), a[1].max(b[1]));
        if shape == BracketShape::Round {
            // Round ones bow out to their box.
            let bow = (y1 - y0) * (1.0 - 0.75f64.sqrt());
            (x0, x1) = (x0 + bow, x1 - bow);
        }
        vec![[[x0, y1], [x0, y0]], [[x1, y0], [x1, y1]]]
    } else {
        vec![[a, b]]
    };
    let side = |[a, b]: [P; 2]| {
        let whole = bracket_side(a, b, shape);
        // The lines that meet in a corner are drawn each by itself, their corner not filled out.
        let lines = match shape {
            BracketShape::Round => vec![whole],
            BracketShape::Square => whole.split(&[1, 2]),
            BracketShape::Curly => whole.split(&[3]),
        };
        lines.into_iter().map(|line| pen.stroke(line, false, false)).collect::<Vec<_>>()
    };
    Some(sides.into_iter().flat_map(side).collect())
}

/// One bracket from `a` to `b`; it opens to the right of that way.
fn bracket_side(a: P, b: P, shape: BracketShape) -> Path {
    let d = sub(b, a);
    let long = len(d).max(1e-6);
    let (u, open) = (d.map(|v| v / long), [-d[1] / long, d[0] / long]);
    let at = |along: f64, x: f64| add(add(a, u, along), open, x);
    match shape {
        // A sixth of a circle, bowing out; ChemDraw turns a closing one a degree about its centre.
        BracketShape::Round => {
            let centre = at(long / 2.0, long * 0.75f64.sqrt());
            let (sin, cos) = if d[1] > 0.0 { 1f64.to_radians().sin_cos() } else { (0.0, 1.0) };
            let turn = |p: P| {
                let [x, y] = sub(p, centre);
                [centre[0] + x * cos - y * sin, centre[1] + x * sin + y * cos]
            };
            Path::arc(turn(a), turn(b), -60.0)
        }
        BracketShape::Square => {
            let lip = 0.0725 * long;
            Path::line(&[at(0.0, lip), a, b, at(long, lip)], false)
        }
        // Quarters of a circle at the ends and to the point in the middle, straight between.
        BracketShape::Curly => {
            let (r, m) = (0.0721 * long, long / 2.0);
            let k = r * (1.0 - QUARTER);
            let straight = |from: f64, to: f64| [at(from, 0.0), at(to, 0.0), at(to, 0.0)];
            let pieces = vec![
                [at(0.0, k), at(k, 0.0), at(r, 0.0)],
                straight(r, m - r),
                [at(m - k, 0.0), at(m, -k), at(m, -r)],
                [at(m, -k), at(m + k, 0.0), at(m + r, 0.0)],
                straight(m + r, long - r),
                [at(long - k, 0.0), at(long, k), at(long, r)],
            ];
            Path { start: at(0.0, r), pieces, closed: false }
        }
    }
}

/// A curve: Bézier pieces through its knots, each stored as (control in, knot, control out).
fn curve(pen: &Pen) -> Option<Vec<Part>> {
    let Some(v) = pen.obj.prop(PROP_CURVE_POINTS) else {
        // Without any points there is nothing to see (its 3D ones alone are not read).
        return pen.obj.prop(PROP_CURVE_POINTS_3D).is_none().then(Vec::new);
    };
    let int = |at: usize| v.get(at..at + 4).map(|b| f64::from(i32::from_le_bytes([b[0], b[1], b[2], b[3]])) / cdx::PT);
    let n = usize::from(u16::from_le_bytes([*v.first()?, *v.get(1)?]));
    if !n.is_multiple_of(3) {
        return None;
    }
    let points: Vec<P> = (0..n).map(|k| Some([int(2 + k * 8 + 4)?, int(2 + k * 8)?])).collect::<Option<_>>()?;
    // Dashed and bold by either property.
    let line = pen.obj.prop_int(PROP_LINE_TYPE).unwrap_or(0);
    let t = pen.obj.prop_int(PROP_CURVE_TYPE).unwrap_or(0) | (line & 3) << 1;
    let has = |bit: i32| t & bit != 0;
    let closed = has(1) || cdx::is_set(pen.obj, PROP_CLOSED);
    let (shaded, filled) = (has(0x100), has(0x80));
    if points.iter().all(|p| *p == points[0]) || (n == 3 && !closed) {
        // A single point is nothing to see; one knot joined to itself can be a loop.
        return Some(Vec::new());
    }
    let knots = points.as_chunks::<3>().0;
    let open: Vec<[P; 3]> = knots.windows(2).map(|w| [w[0][2], w[1][0], w[1][1]]).collect();
    let start = knots[0][1];
    let path = Path { start, pieces: open.clone(), closed: false };
    let mut round = Path { start, pieces: open, closed: true };
    if closed {
        let (last, first) = (knots[knots.len() - 1], knots[0]);
        round.pieces.push([last[2], first[0], first[1]]);
    }
    let mut parts = Vec::new();
    if has(0x200) {
        // Two lines, a bold line's width between them whatever `CurveSpacing` says.
        let path = if closed { round.clone() } else { path.clone() };
        let points = draw::flatten(&path);
        for by in [-1.0, 1.0] {
            let side = draw::beside(&points, by * (pen.widths.bold + pen.widths.line) / 2.0, closed);
            parts.push(pen.stroke(Path::line(&side, closed), false, has(2)));
        }
    } else if closed || shaded || filled {
        parts = pen.closed(round, Style { shaded, filled, dashed: has(2), bold: has(4), ..Style::default() });
    } else {
        if let Some(color) = pen.faded() {
            parts.push(Part::Fill { path: round, color });
        }
        parts.push(pen.stroke(path.clone(), has(4), has(2)));
    }
    if !closed {
        parts.extend(arrow::curve_heads(pen, &draw::flatten(&path), t, has(0x200)));
    }
    Some(parts)
}
