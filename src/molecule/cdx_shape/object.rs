//! A shape on the page as an object of the editor: a [`PageShape`], and the kinds of it that can
//! be drawn ([`ShapeKind`]).
//!
//! A shape is its ChemDraw object, properties and all, with what it took from the document
//! around it (line widths, colours). So whatever ChemDraw can say of it is kept, one is drawn the
//! same before it is saved and after it is read again, and moving or reshaping it is a change of
//! the object's points. Lengths inside are in points, as in the rest of [`cdx_shape`](super);
//! what comes in and goes out is in molecule units.

use std::sync::{Arc, OnceLock};

use serde::{Deserialize, Serialize};

use super::super::bracket::BracketShape;
use super::super::cdx::{self, PROP_BOUNDING_BOX, PT, SCALE};
use super::super::cdx_appearance;
use super::super::cdx_codec::CdxObject;
use super::super::page::{ArrowKind, ArrowLine, PageArrow, reflect_point, snap_direction};
use super::arrow::{
    PROP_ARROWHEAD_CENTER_SIZE, PROP_ARROWHEAD_HEAD, PROP_ARROWHEAD_TAIL, PROP_ARROWHEAD_TYPE, PROP_ARROWHEAD_WIDTH,
    PROP_FILL_TYPE, PROP_HEAD_SIZE, PROP_NO_GO, PROP_SHAFT_SPACING,
};
use super::draw::{self, Drawn, Shown};
use super::*;

/// The object tag on an arrow that a reader would otherwise take for a reaction arrow or a curly
/// arrow: it is a shape.
pub(crate) const SHAPE_TAG: &str = "ChemBuilder/Shape";

/// Points to a molecule unit.
const PER_UNIT: f64 = SCALE / PT;
/// The smallest side a box is given, in points.
const SMALLEST: f64 = 2.0;
/// The most an arc turns, in degrees: a whole circle has no ends.
const MOST_TURN: f64 = 340.0;
/// Below this an arc is straight, in degrees.
const LEAST_TURN: f64 = 3.0;

fn pt(p: [f32; 2]) -> P {
    p.map(|v| f64::from(v) * PER_UNIT)
}

fn unit_of(p: P) -> [f32; 2] {
    p.map(|v| (v / PER_UNIT) as f32)
}

fn times(v: P, k: f64) -> P {
    v.map(|x| x * k)
}

fn middle(a: P, b: P) -> P {
    [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]
}

fn dot(a: P, b: P) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

// --- Kinds ---

/// The arrows that are neither a reaction arrow ([`ArrowKind`]) nor a curly one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ArrowShape {
    /// A head at both ends: resonance.
    Resonance,
    /// Two shafts and an open head: retrosynthesis.
    Retrosynthetic,
    /// A block arrow in outline.
    Hollow,
    /// A reaction arrow crossed out: no reaction.
    Crossed,
    /// The same, struck through by two short lines.
    Struck,
    /// A reaction arrow along an arc.
    Arc,
}

impl ArrowShape {
    /// Every one, in the order a menu lists them.
    pub const ALL: [ArrowShape; 6] = [
        ArrowShape::Resonance,
        ArrowShape::Retrosynthetic,
        ArrowShape::Hollow,
        ArrowShape::Crossed,
        ArrowShape::Struck,
        ArrowShape::Arc,
    ];
}

/// ChemDraw's chemical symbols.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SymbolKind {
    LonePair = 0,
    /// A single electron: a radical's dot.
    Electron = 1,
    RadicalCation = 2,
    RadicalAnion = 3,
    CirclePlus = 4,
    CircleMinus = 5,
    Dagger = 6,
    DoubleDagger = 7,
    Plus = 8,
    Minus = 9,
    /// "Rac" in a frame.
    Racemic = 10,
    /// "Abs" in a frame.
    Absolute = 11,
    /// "Rel" in a frame.
    Relative = 12,
    /// A lone pair as a line.
    LonePairBar = 13,
}

impl SymbolKind {
    /// Every one, in the order a menu lists them.
    pub const ALL: [SymbolKind; 14] = [
        SymbolKind::LonePair,
        SymbolKind::LonePairBar,
        SymbolKind::Electron,
        SymbolKind::RadicalCation,
        SymbolKind::RadicalAnion,
        SymbolKind::CirclePlus,
        SymbolKind::CircleMinus,
        SymbolKind::Plus,
        SymbolKind::Minus,
        SymbolKind::Dagger,
        SymbolKind::DoubleDagger,
        SymbolKind::Racemic,
        SymbolKind::Absolute,
        SymbolKind::Relative,
    ];

    /// Between its two points, for one drawn here, in points: beside ACS letters and bonds, a
    /// lone pair as large as a curly arrow's.
    fn size(self) -> f64 {
        match self {
            SymbolKind::LonePair => 4.0,
            SymbolKind::LonePairBar | SymbolKind::RadicalCation | SymbolKind::RadicalAnion => 5.0,
            SymbolKind::Electron => 8.0,
            SymbolKind::CirclePlus | SymbolKind::CircleMinus | SymbolKind::Plus | SymbolKind::Minus => 7.0,
            SymbolKind::Dagger | SymbolKind::DoubleDagger => 10.0,
            SymbolKind::Racemic | SymbolKind::Absolute | SymbolKind::Relative => 8.0,
        }
    }

    /// Whether it lies between its two points, and so can be turned.
    fn is_long(self) -> bool {
        matches!(
            self,
            SymbolKind::LonePair | SymbolKind::LonePairBar | SymbolKind::RadicalCation | SymbolKind::RadicalAnion
        )
    }

    /// Whether it belongs to an atom: a click on one puts it beside that.
    pub fn is_for_an_atom(self) -> bool {
        !matches!(
            self,
            SymbolKind::Dagger
                | SymbolKind::DoubleDagger
                | SymbolKind::Racemic
                | SymbolKind::Absolute
                | SymbolKind::Relative
        )
    }
}

/// ChemDraw's orbitals.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OrbitalKind {
    S = 0,
    Oval = 1,
    Lobe = 2,
    P = 3,
    /// A hybrid, its small lobe coloured.
    HybridPlus = 4,
    /// A hybrid, its large lobe coloured.
    HybridMinus = 5,
    /// dz², its ring coloured.
    Dz2Plus = 6,
    /// dz², its lobes coloured.
    Dz2Minus = 7,
    Dxy = 8,
}

impl OrbitalKind {
    /// Every one, in the order a menu lists them.
    pub const ALL: [OrbitalKind; 9] = [
        OrbitalKind::S,
        OrbitalKind::Oval,
        OrbitalKind::Lobe,
        OrbitalKind::P,
        OrbitalKind::HybridPlus,
        OrbitalKind::HybridMinus,
        OrbitalKind::Dz2Plus,
        OrbitalKind::Dz2Minus,
        OrbitalKind::Dxy,
    ];
}

/// What a closed shape is filled with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ShapeFill {
    #[default]
    None,
    /// Its colour, lighter towards one place inside.
    Shaded,
    Solid,
}

/// The shapes that can be drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShapeKind {
    Arrow(ArrowShape),
    Symbol(SymbolKind),
    Line,
    Arc,
    /// A Bézier curve, shaped by its knots and control points.
    Curve,
    Rectangle,
    RoundedRectangle,
    Ellipse,
    Circle,
    Orbital(OrbitalKind),
    TlcPlate,
    /// A pair of brackets that encloses nothing (one round atoms is a
    /// [`Bracket`](crate::molecule::Bracket)).
    Brackets(BracketShape),
}

impl ShapeKind {
    /// Whether it is drawn from one end to the other, its direction snapping to 15° steps.
    pub(crate) fn has_direction(self) -> bool {
        matches!(
            self,
            ShapeKind::Arrow(_) | ShapeKind::Symbol(_) | ShapeKind::Line | ShapeKind::Arc | ShapeKind::Orbital(_)
        )
    }

    /// Where one put down with a click at `at` begins and ends.
    pub(crate) fn placed(self, at: [f32; 2]) -> [[f32; 2]; 2] {
        let about = |w: f32, h: f32| [[at[0] - w / 2.0, at[1] - h / 2.0], [at[0] + w / 2.0, at[1] + h / 2.0]];
        match self {
            ShapeKind::Arrow(_) | ShapeKind::Line | ShapeKind::Arc | ShapeKind::Curve => {
                [at, [at[0] + super::super::page::DEFAULT_ARROW_LENGTH, at[1]]]
            }
            // Pointing nowhere: as it usually lies.
            ShapeKind::Symbol(_) => [at, at],
            ShapeKind::Rectangle | ShapeKind::RoundedRectangle | ShapeKind::Ellipse | ShapeKind::Brackets(_) => {
                about(4.5, 3.0)
            }
            ShapeKind::Circle => about(3.0, 3.0),
            ShapeKind::Orbital(OrbitalKind::S) => [at, [at[0], at[1] - 0.75]],
            ShapeKind::Orbital(_) => [at, [at[0], at[1] - 1.8]],
            ShapeKind::TlcPlate => about(4.6, 5.6),
        }
    }
}

// --- The object ---

/// A shape on the page: an arrow of another kind than [`PageArrow`]'s, a symbol, a rectangle, an
/// orbital, a TLC plate, … (see [`ShapeKind`]), drawn here or read from a ChemDraw document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(from = "Saved", into = "Saved")]
pub struct PageShape {
    pub id: u32,
    /// The id of the ChemDraw object it was read from; see [`PageArrow::source`].
    pub source: Option<u32>,
    /// Shared by the copies of its molecule until one is changed (an undo step is one).
    inner: Arc<Inner>,
}

#[derive(Debug, Clone)]
struct Inner {
    /// The ChemDraw object, its own id 0.
    object: CdxObject,
    widths: Widths,
    color: [u8; 4],
    /// The colours of a TLC plate's spots ([`tlc::spot_colors`]).
    spots: Vec<[u8; 4]>,
    /// Whether it lies over the structures rather than behind them.
    over: bool,
    /// What it is drawn as, worked out when first asked for.
    /// With either [`TlcDesign`].
    drawn: [OnceLock<Vec<Drawn>>; 2],
}

impl PartialEq for Inner {
    fn eq(&self, other: &Self) -> bool {
        self.object == other.object
            && self.widths == other.widths
            && self.color == other.color
            && self.spots == other.spots
            && self.over == other.over
    }
}

/// How a [`PageShape`] is saved.
#[derive(Serialize, Deserialize)]
struct Saved {
    id: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    source: Option<u32>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    over: bool,
    color: [u8; 4],
    /// Of a line, a bold one and a dash, and the size of captions, in points.
    widths: [f64; 4],
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    spots: Vec<[u8; 4]>,
    object: SavedObject,
}

/// A ChemDraw object: its tag, and its properties by tag, their bytes in hexadecimal.
#[derive(Serialize, Deserialize)]
struct SavedObject {
    tag: u16,
    #[serde(default)]
    id: u32,
    props: Vec<(u16, String)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    children: Vec<SavedObject>,
}

impl From<&CdxObject> for SavedObject {
    fn from(o: &CdxObject) -> Self {
        let hex = |v: &[u8]| v.iter().map(|b| format!("{b:02x}")).collect();
        Self {
            tag: o.tag,
            id: o.id,
            props: o.props.iter().map(|(tag, v)| (*tag, hex(v))).collect(),
            children: o.children.iter().map(Self::from).collect(),
        }
    }
}

impl From<SavedObject> for CdxObject {
    fn from(s: SavedObject) -> Self {
        // A property that does not read is left out.
        let bytes = |hex: &str| -> Option<Vec<u8>> {
            let digits = hex.chars().map(|c| c.to_digit(16).map(|d| d as u8)).collect::<Option<Vec<u8>>>()?;
            digits.len().is_multiple_of(2).then(|| digits.chunks(2).map(|d| d[0] << 4 | d[1]).collect())
        };
        // The high bit of a tag tells an object from a property: one that is the wrong way round
        // would break the document it is written to.
        let is_object = |tag: u16| tag & 0x8000 != 0;
        let props = s.props.iter().filter(|(tag, _)| *tag != 0 && !is_object(*tag));
        Self {
            tag: s.tag,
            id: s.id,
            props: props.filter_map(|(tag, v)| Some((*tag, bytes(v)?))).collect(),
            children: s.children.into_iter().filter(|c| is_object(c.tag)).map(Self::from).collect(),
        }
    }
}

impl From<Saved> for PageShape {
    fn from(s: Saved) -> Self {
        let own = Widths::default();
        let width = |v: f64, default: f64| if v.is_finite() && v > 0.0 && v < 1e4 { v } else { default };
        let [line, bold, hash, caption] = s.widths;
        let widths = Widths {
            line: width(line, own.line),
            bold: width(bold, own.bold),
            hash: width(hash, own.hash),
            caption: width(caption, own.caption),
        };
        let object = CdxObject::from(s.object);
        let inner = Inner { object, widths, color: s.color, spots: s.spots, over: s.over, drawn: Default::default() };
        Self { id: s.id, source: s.source, inner: Arc::new(inner) }
    }
}

impl From<PageShape> for Saved {
    fn from(s: PageShape) -> Self {
        let i = &*s.inner;
        let Widths { line, bold, hash, caption } = i.widths;
        Self {
            id: s.id,
            source: s.source,
            over: i.over,
            color: i.color,
            widths: [line, bold, hash, caption],
            spots: i.spots.clone(),
            object: SavedObject::from(&i.object),
        }
    }
}

/// What can be done with a ChemDraw object, by what it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum What {
    /// An `arrow`, with or without heads, straight or an arc.
    Arrow,
    /// The line of an older document.
    Line,
    /// The arc of an older document.
    OldArc,
    Rectangle,
    Oval,
    Orbital,
    /// Brackets on both sides of a box.
    Pair,
    /// One bracket.
    Side,
    Symbol,
    Curve,
    Plate,
}

fn what(obj: &CdxObject) -> Option<What> {
    Some(match obj.tag {
        OBJ_ARROW => What::Arrow,
        OBJ_CURVE => What::Curve,
        OBJ_TLC_PLATE => What::Plate,
        _ => match obj.prop_int(PROP_GRAPHIC_TYPE)? {
            1 => What::Line,
            2 => What::OldArc,
            3 => What::Rectangle,
            4 => What::Oval,
            5 => What::Orbital,
            6 if obj.prop_int(PROP_BRACKET_TYPE).unwrap_or(0) < 3 => What::Pair,
            6 => What::Side,
            7 => What::Symbol,
            _ => return None,
        },
    })
}

/// A place on a shape to drag it by.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShapeHandle {
    /// What [`PageShape::move_handle`] knows it by.
    pub key: u32,
    pub at: [f32; 2],
    /// For the control point of a curve, the knot it pulls on.
    pub base: Option<[f32; 2]>,
}

const ARROW_TAIL: u32 = 0;
const ARROW_HEAD: u32 = 1;
const ARROW_BEND: u32 = 2;
/// The first spot of a TLC plate; its corners come before.
const SPOTS: u32 = 4;
/// The sides (right, down) of the corners of a box, by handle.
const CORNERS: [(f64, f64); 4] = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)];

fn i16_bytes(v: i16) -> Vec<u8> {
    v.to_le_bytes().to_vec()
}

fn point3(p: P) -> Vec<u8> {
    cdx::point3(p[0] * PT, p[1] * PT, 0.0)
}

fn point2(p: P) -> Vec<u8> {
    cdx::point(p[0] * PT, p[1] * PT)
}

fn set_ends(obj: &mut CdxObject, a: P, b: P) {
    obj.set(PROP_BOUNDING_BOX, cdx::rect([a[0], a[1], b[0], b[1]].map(|v| v * PT)));
}

fn remove(obj: &mut CdxObject, tag: u16) {
    obj.props.retain(|(t, _)| *t != tag);
}

/// The turn of an arrow, in degrees.
fn turn_of(obj: &CdxObject) -> f64 {
    obj.prop_int(PROP_ANGULAR_SIZE).map_or(0.0, |v| f64::from(v) / 10.0)
}

/// The centre of the arc from `tail` to `head` turning `degrees`.
pub(super) fn arc_centre(tail: P, head: P, degrees: f64) -> Option<P> {
    let d = sub(head, tail);
    let u = unit(d)?;
    let half = degrees.abs().to_radians() / 2.0;
    let radius = len(d) / (2.0 * half.sin());
    // A positive one bends to the right of its way.
    Some(add(middle(tail, head), left_of(u), radius * half.cos() * degrees.signum()))
}

/// Run arrow `obj` from `tail` to `head`, turning `degrees` on the way.
fn set_arrow(obj: &mut CdxObject, tail: P, head: P, degrees: f64) {
    let tenths = (degrees * 10.0).round() as i16;
    if tenths == 0 {
        remove(obj, PROP_ANGULAR_SIZE);
    } else {
        obj.set(PROP_ANGULAR_SIZE, i16_bytes(tenths));
    }
    obj.set(PROP_HEAD_3D, point3(head));
    obj.set(PROP_TAIL_3D, point3(tail));
    let d = sub(head, tail);
    let (c, major, minor) = match arc_centre(tail, head, degrees).filter(|_| tenths != 0) {
        Some(c) => {
            let r = len(sub(head, c));
            (c, add(c, [1.0, 0.0], r), add(c, [0.0, 1.0], r))
        }
        None => {
            let c = middle(tail, head);
            (c, add(c, d, 1.0), add(c, left_of(d), -1.0))
        }
    };
    obj.set(PROP_CENTER_3D, point3(c));
    obj.set(PROP_MAJOR_AXIS_END_3D, point3(major));
    obj.set(PROP_MINOR_AXIS_END_3D, point3(minor));
}

/// The ends of a straight or bent arrow or line, its tail first.
fn line_ends(obj: &CdxObject) -> Option<[P; 2]> {
    match what(obj)? {
        What::Arrow => Some([point_3d(obj, PROP_TAIL_3D)?, point_3d(obj, PROP_HEAD_3D)?]),
        What::Line => ends(obj).map(|[head, tail]| [tail, head]),
        What::Side => ends(obj),
        _ => None,
    }
}

/// The middle and the half sides (right, down) of a rectangle, an oval, a plate or the box of a
/// pair of brackets.
fn frame(obj: &CdxObject) -> Option<[P; 3]> {
    let axes = || {
        let [c, major, minor] =
            [PROP_CENTER_3D, PROP_MAJOR_AXIS_END_3D, PROP_MINOR_AXIS_END_3D].map(|tag| point_3d(obj, tag));
        let (c, u, v) = (c?, sub(major?, c?), sub(minor?, c?));
        (len(u) > 0.0 && len(v) > 0.0).then_some([c, u, v])
    };
    let upright = |[a, b]: [P; 2]| {
        let half = [(b[0] - a[0]).abs() / 2.0, (b[1] - a[1]).abs() / 2.0];
        [middle(a, b), [half[0], 0.0], [0.0, half[1]]]
    };
    match what(obj)? {
        What::Rectangle => axes().or_else(|| ends(obj).map(upright)),
        What::Oval => {
            let [c, u, v] = axes().or_else(|| {
                let [end, c] = ends(obj)?;
                let u = sub(end, c);
                Some([c, u, times(left_of(u), -1.0)])
            })?;
            // A circle's radius is its first axis.
            let circle = obj.prop_int(PROP_OVAL_TYPE).unwrap_or(0) & 1 != 0;
            Some([c, u, if circle { times(unit(v).unwrap_or([0.0, 1.0]), len(u)) } else { v }])
        }
        What::Pair => ends(obj).map(upright),
        What::Plate => {
            let [tl, tr, br, bl] = tlc::corners(obj)?;
            let c = middle(middle(tl, tr), middle(bl, br));
            Some([c, times(sub(br, bl), 0.5), times(sub(bl, tl), 0.5)])
        }
        _ => None,
    }
}

fn set_frame(obj: &mut CdxObject, [c, u, v]: [P; 3]) {
    let corner = |x: f64, y: f64| add(add(c, u, x), v, y);
    match what(obj) {
        Some(What::Pair) => set_ends(obj, corner(-1.0, -1.0), corner(1.0, 1.0)),
        Some(What::Plate) => {
            let at = CORNERS.map(|(x, y)| corner(x, y));
            for (tag, p) in tlc::PROP_CORNERS.into_iter().zip(at) {
                obj.set(tag, point2(p));
            }
        }
        kind => {
            if kind == Some(What::Rectangle) {
                set_ends(obj, corner(1.0, 1.0), corner(-1.0, -1.0));
            } else {
                set_ends(obj, add(c, u, 1.0), c);
            }
            obj.set(PROP_CENTER_3D, point3(c));
            obj.set(PROP_MAJOR_AXIS_END_3D, point3(add(c, u, 1.0)));
            obj.set(PROP_MINOR_AXIS_END_3D, point3(add(c, v, 1.0)));
        }
    }
}

/// The points of a curve: each knot after the control point into it and before the one out.
fn curve_points(obj: &CdxObject) -> Option<Vec<P>> {
    let v = obj.prop(PROP_CURVE_POINTS)?;
    let n = usize::from(u16::from_le_bytes([*v.first()?, *v.get(1)?]));
    let int = |at: usize| v.get(at..at + 4).map(|b| f64::from(i32::from_le_bytes([b[0], b[1], b[2], b[3]])) / PT);
    let points: Vec<P> = (0..n).map(|k| Some([int(2 + k * 8 + 4)?, int(2 + k * 8)?])).collect::<Option<_>>()?;
    (n >= 3 && n.is_multiple_of(3)).then_some(points)
}

fn set_curve_points(obj: &mut CdxObject, points: &[P]) {
    let mut v = (points.len() as u16).to_le_bytes().to_vec();
    points.iter().for_each(|p| v.extend(point2(*p)));
    obj.set(PROP_CURVE_POINTS, v);
    remove(obj, PROP_CURVE_POINTS_3D);
}

fn is_closed(obj: &CdxObject) -> bool {
    obj.prop_int(PROP_CURVE_TYPE).unwrap_or(0) & 1 != 0 || cdx::is_set(obj, PROP_CLOSED)
}

/// Set or clear `bits` of integer property `tag`.
fn set_bits(obj: &mut CdxObject, tag: u16, bits: i32, on: bool) {
    let v = obj.prop_int(tag).unwrap_or(0);
    let new = if on { v | bits } else { v & !bits };
    if new != v {
        obj.set(tag, i16_bytes(new as i16));
    }
}

/// Move every point `obj` and what is in it names by `d`.
fn shift(obj: &mut CdxObject, d: P) {
    for tag in [PROP_HEAD_3D, PROP_TAIL_3D, PROP_CENTER_3D, PROP_MAJOR_AXIS_END_3D, PROP_MINOR_AXIS_END_3D] {
        shift_ints(obj, tag, 0, 12, &[d[0], d[1], 0.0]);
    }
    shift_ints(obj, PROP_BOUNDING_BOX, 0, 16, &[d[1], d[0]]);
    for tag in tlc::PROP_CORNERS.into_iter().chain([cdx::PROP_2D_POSITION]) {
        shift_ints(obj, tag, 0, 8, &[d[1], d[0]]);
    }
    shift_ints(obj, PROP_CURVE_POINTS, 2, usize::MAX, &[d[1], d[0]]);
    shift_ints(obj, PROP_CURVE_POINTS_3D, 2, usize::MAX, &[d[0], d[1], 0.0]);
    obj.children.iter_mut().for_each(|c| shift(c, d));
}

/// Add `by` (points, over and over) to the 32-bit coordinates of property `tag` from byte `from`
/// up to byte `to`.
fn shift_ints(obj: &mut CdxObject, tag: u16, from: usize, to: usize, by: &[f64]) {
    let Some((_, v)) = obj.props.iter_mut().find(|(t, _)| *t == tag) else { return };
    let to = to.min(v.len());
    let Some(v) = v.get_mut(from..to) else { return };
    for (k, n) in v.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let moved = f64::from(i32::from_le_bytes(*n)) + by[k % by.len()] * PT;
        *n = (moved.round() as i32).to_le_bytes();
    }
}

impl Widths {
    /// Those of what is drawn on `mol`: its ChemDraw document's, or the editor's own.
    pub(crate) fn of(mol: &super::Molecule) -> Self {
        match &mol.look {
            Some(look) => Self { line: look.line, bold: look.bold, hash: look.hash, ..Self::default() },
            // As they are written into a new document, to the bit.
            None => {
                static OWN: OnceLock<Widths> = OnceLock::new();
                *OWN.get_or_init(|| Self::default().inside(&cdx::new_document()))
            }
        }
    }
}

impl PageShape {
    /// The object of `pen`, as read.
    pub(super) fn read(pen: &Pen, spots: Vec<[u8; 4]>, over: bool) -> Self {
        let mut object = pen.obj.clone();
        let source = std::mem::take(&mut object.id);
        let inner = Inner { object, widths: pen.widths, color: pen.color, spots, over, drawn: Default::default() };
        Self { id: 0, source: Some(source), inner: Arc::new(inner) }
    }

    fn of(object: CdxObject, widths: Widths) -> Self {
        let spots = object.children.iter().map(|lane| lane.children.len()).sum();
        let spots = vec![BLACK; spots];
        let inner = Inner { object, widths, color: BLACK, spots, over: false, drawn: Default::default() };
        Self { id: 0, source: None, inner: Arc::new(inner) }
    }

    /// A shape of `kind` from `from` to `to`: from end to end, from corner to corner, from the
    /// middle of an orbital to its tip, from the middle of a symbol the way it lies (one with no
    /// way to go lies as usual). Its lines are those of what is drawn on `mol`.
    pub fn new(kind: ShapeKind, from: [f32; 2], to: [f32; 2], mol: &super::Molecule) -> Self {
        let (a, b) = (pt(from), pt(to));
        let graphic = |t: i16| {
            let mut g = CdxObject::new(OBJ_GRAPHIC, 0);
            set_ends(&mut g, a, b);
            g.set(PROP_GRAPHIC_TYPE, i16_bytes(t));
            g
        };
        // Right and down from the upper left, at least as large as can be seen.
        let half = |k: usize| ((b[k] - a[k]).abs() / 2.0).max(SMALLEST / 2.0);
        let boxed = [middle(a, b), [half(0), 0.0], [0.0, half(1)]];
        let object = match kind {
            ShapeKind::Arrow(shape) => {
                let mut o = headless(a, b, 0.0);
                give_heads(&mut o, shape);
                o
            }
            ShapeKind::Line => headless(a, b, 0.0),
            // Over the way from left to right.
            ShapeKind::Arc => headless(a, b, -90.0),
            ShapeKind::Symbol(symbol) => {
                let mut g = graphic(7);
                g.set(PROP_SYMBOL_TYPE, i16_bytes(symbol as i16));
                let usual = if symbol.is_long() { [1.0, 0.0] } else { [0.0, 1.0] };
                let way = unit(sub(b, a)).filter(|_| symbol.is_long()).unwrap_or(usual);
                let from = if symbol.is_long() { add(a, way, -symbol.size() / 2.0) } else { a };
                set_ends(&mut g, from, add(from, way, symbol.size()));
                g
            }
            ShapeKind::Curve => {
                let mut c = CdxObject::new(OBJ_CURVE, 0);
                c.set(PROP_BOUNDING_BOX, Vec::new()); // first, as ChemDraw orders it; set on writing
                let d = sub(b, a);
                let aside = times(left_of(d), 0.3);
                set_curve_points(
                    &mut c,
                    &[a, a, add(add(a, d, 0.35), aside, 1.0), add(add(b, d, -0.35), aside, -1.0), b, b],
                );
                c
            }
            ShapeKind::Rectangle | ShapeKind::RoundedRectangle => {
                let mut g = graphic(3);
                let rounded = kind == ShapeKind::RoundedRectangle;
                g.set(PROP_RECTANGLE_TYPE, i16_bytes(i16::from(rounded)));
                if rounded {
                    g.set(PROP_CORNER_RADIUS, i16_bytes(1000));
                }
                set_frame(&mut g, boxed);
                g
            }
            ShapeKind::Ellipse | ShapeKind::Circle => {
                let mut g = graphic(4);
                let circle = kind == ShapeKind::Circle;
                g.set(PROP_OVAL_TYPE, i16_bytes(i16::from(circle)));
                let [c, u, v] = boxed;
                let r = u[0].max(v[1]);
                set_frame(&mut g, if circle { [c, [r, 0.0], [0.0, r]] } else { boxed });
                g
            }
            ShapeKind::Brackets(shape) => {
                let mut g = graphic(6);
                let t = match shape {
                    BracketShape::Round => 0,
                    BracketShape::Square => 1,
                    BracketShape::Curly => 2,
                };
                g.set(PROP_BRACKET_TYPE, i16_bytes(t));
                set_frame(&mut g, boxed);
                g
            }
            ShapeKind::Orbital(orbital) => {
                let mut g = graphic(5);
                g.set(PROP_ORBITAL_TYPE, i16_bytes(orbital as i16));
                let u = if len(sub(b, a)) < SMALLEST { [0.0, -SMALLEST] } else { sub(b, a) };
                set_orbital(&mut g, a, u);
                g
            }
            ShapeKind::TlcPlate => {
                let mut o = CdxObject::new(OBJ_TLC_PLATE, 0);
                o.set(PROP_BOUNDING_BOX, Vec::new()); // as above
                set_frame(&mut o, boxed);
                o.set(tlc::PROP_ORIGIN, 0.12f64.to_le_bytes().to_vec());
                o.set(tlc::PROP_FRONT, 0.08f64.to_le_bytes().to_vec());
                // Flags that are set by being there.
                for tag in [tlc::PROP_SHOW_ORIGIN, tlc::PROP_SHOW_FRONT, tlc::PROP_SHOW_BORDERS] {
                    o.set(tag, Vec::new());
                }
                o.children = [0.3, 0.6, 0.3].map(|rf| lane(&[rf])).into();
                o
            }
        };
        Self::of(object, Widths::of(mol))
    }

    /// Arrow `arrow` as one of shape `shape`, where it is and with its line.
    pub fn of_arrow(arrow: &PageArrow, shape: ArrowShape, mol: &super::Molecule) -> Self {
        let mut new = Self::new(ShapeKind::Arrow(shape), arrow.tail, arrow.head, mol);
        new.set_line(arrow.line);
        new.id = arrow.id;
        new
    }

    /// This arrow as a reaction or equilibrium arrow, where it is and with its line; `None` for
    /// what is no arrow.
    pub fn to_arrow(&self, kind: ArrowKind) -> Option<PageArrow> {
        self.arrow_shape()?;
        let [tail, head] = line_ends(&self.inner.object)?.map(unit_of);
        Some(PageArrow { id: self.id, tail, head, kind, source: None, line: self.line().unwrap_or_default() })
    }

    fn edit(&mut self, change: impl FnOnce(&mut Inner)) {
        let inner = Arc::make_mut(&mut self.inner);
        inner.drawn = Default::default();
        change(inner);
    }

    // --- What it is ---

    fn what(&self) -> Option<What> {
        what(&self.inner.object)
    }

    /// Whether it is one of the things put at an atom: a symbol, or an orbital.
    pub(crate) fn is_symbol_or_orbital(&self) -> bool {
        matches!(self.what(), Some(What::Symbol | What::Orbital))
    }

    /// Which arrow it is, for an arrow with a head.
    pub fn arrow_shape(&self) -> Option<ArrowShape> {
        let o = &self.inner.object;
        if o.tag != OBJ_ARROW {
            return None;
        }
        let head = |tag| o.prop_int(tag).is_some_and(|v| v > 1);
        let spaced = o.prop_int(PROP_SHAFT_SPACING).is_some_and(|v| v > 0);
        match (o.prop_int(PROP_ARROWHEAD_TYPE).unwrap_or(1), o.prop_int(PROP_NO_GO).unwrap_or(0)) {
            _ if !head(PROP_ARROWHEAD_HEAD) => None,
            (_, 2) => Some(ArrowShape::Crossed),
            (_, 3) => Some(ArrowShape::Struck),
            (2, _) => Some(ArrowShape::Hollow),
            (3, _) if spaced => Some(ArrowShape::Retrosynthetic),
            _ if head(PROP_ARROWHEAD_TAIL) => Some(ArrowShape::Resonance),
            _ => Some(ArrowShape::Arc),
        }
    }

    /// Make an arrow one of shape `shape`. False for what is no arrow, or is that already.
    pub fn set_arrow_shape(&mut self, shape: ArrowShape) -> bool {
        let Some(was) = self.arrow_shape().filter(|was| *was != shape) else { return false };
        self.edit(|i| {
            // Made into an arc it bends; made into another from an arc it is straight.
            if (was == ArrowShape::Arc) != (shape == ArrowShape::Arc)
                && let Some([tail, head]) = line_ends(&i.object)
            {
                set_arrow(&mut i.object, tail, head, 0.0);
            }
            give_heads(&mut i.object, shape);
        });
        true
    }

    /// Whether it is a TLC plate, and then how many lanes it has.
    pub fn lanes(&self) -> Option<usize> {
        let o = &self.inner.object;
        (o.tag == OBJ_TLC_PLATE).then(|| o.children.iter().filter(|c| c.tag == tlc::OBJ_LANE).count())
    }

    /// Give a TLC plate one lane more, with a spot, or take its last one away (not its only one).
    pub fn change_lanes(&mut self, more: bool) -> bool {
        if !self.lanes().is_some_and(|n| if more { n < 50 } else { n > 1 }) {
            return false;
        }
        self.edit(|i| {
            if more {
                i.object.children.push(lane(&[0.5]));
                i.spots.push(BLACK);
            } else if let Some(last) = i.object.children.iter().rposition(|c| c.tag == tlc::OBJ_LANE) {
                let gone = i.object.children.remove(last);
                let spots = gone.children.iter().filter(|c| c.tag == tlc::OBJ_SPOT).count();
                i.spots.truncate(i.spots.len().saturating_sub(spots));
            }
        });
        true
    }

    /// Whether it is a curve that can be open or closed, and then which it is.
    pub fn closed(&self) -> Option<bool> {
        (self.inner.object.tag == OBJ_CURVE).then(|| is_closed(&self.inner.object))
    }

    pub fn set_closed(&mut self, closed: bool) -> bool {
        if self.closed().is_none_or(|was| was == closed) {
            return false;
        }
        self.edit(|i| {
            set_bits(&mut i.object, PROP_CURVE_TYPE, 1, closed);
            remove(&mut i.object, PROP_CLOSED);
        });
        true
    }

    /// How its line is drawn; `None` for a shape whose line is always plain.
    pub fn line(&self) -> Option<ArrowLine> {
        let o = &self.inner.object;
        let (tag, dashed, bold) = line_bits(o)?;
        let mut v = o.prop_int(tag).unwrap_or(0);
        if o.tag == OBJ_CURVE {
            // Either property can say it.
            v |= (o.prop_int(PROP_LINE_TYPE).unwrap_or(0) & 3) << 1;
        }
        Some(ArrowLine { dashed: v & dashed != 0, bold: v & bold != 0 })
    }

    pub fn set_line(&mut self, line: ArrowLine) -> bool {
        if self.line().is_none_or(|was| was == line) {
            return false;
        }
        self.edit(|i| {
            let Some((tag, dashed, bold)) = line_bits(&i.object) else { return };
            set_bits(&mut i.object, tag, dashed, line.dashed);
            set_bits(&mut i.object, tag, bold, line.bold);
            if i.object.tag == OBJ_CURVE {
                remove(&mut i.object, PROP_LINE_TYPE);
            }
        });
        true
    }

    /// What it is filled with; `None` for a shape that has no inside to fill.
    pub fn fill(&self) -> Option<ShapeFill> {
        let o = &self.inner.object;
        let of = |shaded: bool, solid: bool| match (solid, shaded) {
            (true, _) => ShapeFill::Solid,
            (_, true) => ShapeFill::Shaded,
            _ => ShapeFill::None,
        };
        if self.what()? == What::Orbital {
            let t = o.prop_int(PROP_ORBITAL_TYPE).unwrap_or(0);
            return Some(of(t & 0x100 != 0 || t & 0xFF > 2, t & 0x200 != 0));
        }
        if self.arrow_shape() == Some(ArrowShape::Hollow) {
            let t = o.prop_int(PROP_FILL_TYPE).unwrap_or(0);
            return Some(of(t == 4, t == 2));
        }
        let (tag, shaded, solid) = fill_bits(o)?;
        let t = o.prop_int(tag).unwrap_or(0);
        Some(of(t & shaded != 0, t & solid != 0))
    }

    /// Fill it with `fill`. An orbital of several parts is always shaded or solid. False when that
    /// changes nothing.
    pub fn set_fill(&mut self, fill: ShapeFill) -> bool {
        if self.fill().is_none_or(|was| was == fill) {
            return false;
        }
        let before = self.clone();
        self.edit(|i| {
            let o = &mut i.object;
            // A fade is a filling of its own.
            remove(o, PROP_FADE_PERCENT);
            if what(o) == Some(What::Orbital) {
                let kind = match o.prop_int(PROP_ORBITAL_TYPE).unwrap_or(0) {
                    // As ChemDraw has it: see `orbital`.
                    0x103 => 5,
                    t => t & 0xFF,
                };
                let bit = match fill {
                    ShapeFill::Solid => 0x200,
                    ShapeFill::Shaded if kind < 3 => 0x100,
                    _ => 0,
                };
                o.set(PROP_ORBITAL_TYPE, i16_bytes((kind | bit) as i16));
                // ChemDraw says it of the first two as of an oval, too.
                remove(o, PROP_OVAL_TYPE);
            } else if o.tag == OBJ_ARROW {
                let t = match fill {
                    ShapeFill::None => 1,
                    ShapeFill::Solid => 2,
                    ShapeFill::Shaded => 4,
                };
                o.set(PROP_FILL_TYPE, i16_bytes(t));
            } else if let Some((tag, shaded, solid)) = fill_bits(o) {
                set_bits(o, tag, shaded, fill == ShapeFill::Shaded);
                set_bits(o, tag, solid, fill == ShapeFill::Solid);
            }
        });
        *self != before
    }

    /// Whether it is something that can be written: not so for one of a broken file.
    pub(super) fn is_known(&self) -> bool {
        self.what().is_some()
    }

    /// Its colour (straight RGBA).
    pub fn color(&self) -> [u8; 4] {
        self.inner.color
    }

    pub fn set_color(&mut self, color: [u8; 4]) -> bool {
        if self.inner.color == color {
            return false;
        }
        self.edit(|i| i.color = color);
        true
    }

    /// Whether it lies over the structures rather than behind them.
    pub fn is_over(&self) -> bool {
        self.inner.over
    }

    pub fn set_over(&mut self, over: bool) -> bool {
        if self.inner.over == over {
            return false;
        }
        self.edit(|i| i.over = over);
        true
    }

    // --- Where it is ---

    /// What it is drawn as.
    pub(crate) fn drawn(&self) -> &[Drawn] {
        self.drawn_as(TlcDesign::Lines)
    }

    /// The same, a TLC plate in `design`.
    pub(crate) fn drawn_as(&self, design: TlcDesign) -> &[Drawn] {
        let i = &*self.inner;
        // Only a plate looks different.
        let uv = design == TlcDesign::Uv && i.object.tag == OBJ_TLC_PLATE;
        i.drawn[usize::from(uv)].get_or_init(|| {
            let pen = Pen { obj: &i.object, widths: i.widths, color: i.color };
            let parts = parts_of(&pen, &i.spots, design).unwrap_or_default();
            draw::draw(&[Shape { z: 0, over: i.over, when: When::Always, parts }])
        })
    }

    /// The box round it, its least and its greatest corner; `None` for one that draws nothing.
    pub fn bounds(&self) -> Option<[[f32; 2]; 2]> {
        let mut r: Option<[[f32; 2]; 2]> = None;
        let mut extend = |p: [f32; 2]| {
            let [lo, hi] = r.unwrap_or([p, p]);
            r = Some([[lo[0].min(p[0]), lo[1].min(p[1])], [hi[0].max(p[0]), hi[1].max(p[1])]]);
        };
        for d in self.drawn() {
            match &d.what {
                Shown::Polygon { points, .. } => points.iter().for_each(|p| extend(*p)),
                Shown::Text { at, text, size, .. } => {
                    let half = text_half(text, *size);
                    extend([at[0] - half[0], at[1] - half[1]]);
                    extend([at[0] + half[0], at[1] + half[1]]);
                }
            }
        }
        r
    }

    /// The points that stand for it in a lasso: the ends of a line, else the corners of its box.
    pub(crate) fn key_points(&self) -> Vec<[f32; 2]> {
        if let Some(ends) = line_ends(&self.inner.object).filter(|_| self.what() != Some(What::Side)) {
            return ends.map(unit_of).to_vec();
        }
        self.bounds().map(|[a, b]| vec![a, [b[0], a[1]], b, [a[0], b[1]]]).unwrap_or_default()
    }

    /// Whether `p` is within `reach` of one of its lines, and whether it is inside it, on what it
    /// is filled with.
    pub(crate) fn hit(&self, p: [f32; 2], reach: f32) -> (bool, bool) {
        let near = |[lo, hi]: [[f32; 2]; 2]| (0..2).all(|k| p[k] >= lo[k] - reach && p[k] <= hi[k] + reach);
        if !self.bounds().is_some_and(near) {
            return (false, false);
        }
        let (mut line, mut inside) = (false, false);
        for d in self.drawn() {
            match &d.what {
                Shown::Text { at, text, size, .. } => {
                    let half = text_half(text, *size);
                    line |= (0..2).all(|k| (p[k] - at[k]).abs() <= half[k] + reach);
                }
                Shown::Polygon { points, .. } => {
                    let mut within = false;
                    for (i, &a) in points.iter().enumerate() {
                        let b = points[(i + 1) % points.len()];
                        line |= d.edge && distance(p, a, b) <= reach;
                        if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0]
                        {
                            within = !within;
                        }
                    }
                    inside |= within;
                }
            }
            if line {
                break;
            }
        }
        (line, inside)
    }

    pub(crate) fn translate(&mut self, delta: [f32; 2]) {
        if delta != [0.0; 2] {
            self.edit(|i| shift(&mut i.object, pt(delta)));
        }
    }

    /// Move it by `d`, in CDX units.
    pub(super) fn shifted(&self, d: (f64, f64)) -> CdxObject {
        let mut object = self.inner.object.clone();
        if d != (0.0, 0.0) {
            shift(&mut object, [d.0 / PT, d.1 / PT]);
        }
        object
    }

    /// Turn it by `angle` (radians, clockwise on the page) about `center`. What stands upright (a
    /// pair of brackets, a dagger, a word) only moves.
    pub(crate) fn rotate_about(&mut self, center: [f32; 2], angle: f32) {
        let c = pt(center);
        let (sin, cos) = f64::from(angle).sin_cos();
        self.transform(
            |p| {
                let d = sub(p, c);
                [c[0] + d[0] * cos - d[1] * sin, c[1] + d[0] * sin + d[1] * cos]
            },
            false,
        );
    }

    /// Mirror it in the line through `a` and `b`.
    pub(crate) fn reflect_about(&mut self, a: [f32; 2], b: [f32; 2]) {
        self.transform(|p| pt(reflect_point(unit_of(p), a, b)), true);
    }

    /// Put its points where `f`, a turn or (`mirror`) a reflection, has them.
    fn transform(&mut self, f: impl Fn(P) -> P, mirror: bool) {
        let Some(what) = self.what() else { return };
        self.edit(|i| {
            let o = &mut i.object;
            // What only moves goes where its middle does.
            let carry = |o: &mut CdxObject, middle: P| shift(o, sub(f(middle), middle));
            match what {
                What::Arrow => {
                    let Some([tail, head]) = line_ends(o) else { return };
                    let turn = turn_of(o);
                    set_arrow(o, f(tail), f(head), if mirror { -turn } else { turn });
                    if mirror {
                        swap_halves(o);
                    }
                }
                What::Line => {
                    let Some([tail, head]) = line_ends(o) else { return };
                    set_ends(o, f(head), f(tail));
                }
                What::OldArc => {
                    let Some([end, centre]) = ends(o) else { return };
                    set_ends(o, f(end), f(centre));
                    if mirror {
                        let turn = o.prop_int(PROP_ANGULAR_SIZE).unwrap_or(900);
                        o.set(PROP_ANGULAR_SIZE, i16_bytes(-turn as i16));
                    }
                }
                What::Side => {
                    // It opens to one side of its way.
                    let Some([a, b]) = ends(o).map(|e| e.map(&f)) else { return };
                    if mirror { set_ends(o, b, a) } else { set_ends(o, a, b) }
                }
                What::Rectangle | What::Oval | What::Plate => {
                    let Some([c, u, v]) = frame(o) else { return };
                    let new = f(c);
                    set_frame(o, [new, sub(f(add(c, u, 1.0)), new), sub(f(add(c, v, 1.0)), new)]);
                }
                What::Pair => {
                    if let Some([c, ..]) = frame(o) {
                        carry(o, c);
                    }
                }
                What::Orbital => {
                    let Some([end, c]) = ends(o) else { return };
                    let new = f(c);
                    set_orbital(o, new, sub(f(end), new));
                }
                What::Symbol => {
                    let Some([a, b]) = ends(o) else { return };
                    if is_long(o) { set_ends(o, f(a), f(b)) } else { carry(o, a) }
                }
                What::Curve => {
                    let Some(points) = curve_points(o) else { return };
                    set_curve_points(o, &points.into_iter().map(&f).collect::<Vec<_>>());
                    if mirror {
                        swap_halves(o);
                    }
                }
            }
        });
    }

    // --- Its handles ---

    /// The places to drag it by, when it is all that is selected: ends, the middle of an arrow
    /// (which bends it), corners, the tip of an orbital, the knots and control points of a curve,
    /// the spots of a TLC plate.
    pub fn handles(&self) -> Vec<ShapeHandle> {
        let o = &self.inner.object;
        let handle = |key: u32, at: P| ShapeHandle { key, at: unit_of(at), base: None };
        let Some(what) = self.what() else { return Vec::new() };
        match what {
            What::Arrow | What::Line | What::Side => {
                let Some([tail, head]) = line_ends(o) else { return Vec::new() };
                let mut out = vec![handle(ARROW_TAIL, tail), handle(ARROW_HEAD, head)];
                if what == What::Arrow {
                    out.push(handle(ARROW_BEND, bend_at(tail, head, turn_of(o))));
                }
                out
            }
            What::Rectangle | What::Oval | What::Pair | What::Plate => {
                let Some([c, u, v]) = frame(o) else { return Vec::new() };
                let corners = CORNERS.iter().enumerate();
                let mut out: Vec<_> = corners.map(|(k, (x, y))| handle(k as u32, add(add(c, u, *x), v, *y))).collect();
                if what == What::Plate {
                    out.extend(
                        spots(o).into_iter().enumerate().filter_map(|(n, (lane, _, rf))| {
                            Some(handle(SPOTS + n as u32, tlc::spot_at(o, lane, rf)?))
                        }),
                    );
                }
                out
            }
            What::Orbital => ends(o).map(|[end, _]| vec![handle(0, end)]).unwrap_or_default(),
            What::Symbol if is_long(o) => ends(o).map(|[_, end]| vec![handle(0, end)]).unwrap_or_default(),
            What::Symbol | What::OldArc => Vec::new(),
            What::Curve => {
                let Some(points) = curve_points(o) else { return Vec::new() };
                let (last, closed) = (points.len() - 1, is_closed(o));
                let mut out = Vec::new();
                for (k, &p) in points.iter().enumerate() {
                    let base = match k % 3 {
                        1 => None,
                        // The controls outside an open curve pull on nothing.
                        _ if !closed && (k == 0 || k == last) => continue,
                        0 => Some(points[k + 1]),
                        _ => Some(points[k - 1]),
                    };
                    out.push(ShapeHandle { base: base.map(unit_of), ..handle(k as u32, p) });
                }
                out
            }
        }
    }

    /// Drag handle `key` to `to`. `free` (Shift) lets a line point any way, and keeps the box of a
    /// rectangle or an oval square.
    pub fn move_handle(&mut self, key: u32, to: [f32; 2], free: bool) {
        let Some(what) = self.what() else { return };
        // From `fixed` in steps of 15 degrees.
        let snapped = |fixed: P| if free { pt(to) } else { pt(snap_direction(unit_of(fixed), to, 15.0)) };
        let p = pt(to);
        self.edit(|i| {
            let o = &mut i.object;
            match what {
                What::Arrow | What::Line | What::Side => {
                    let Some([tail, head]) = line_ends(o) else { return };
                    let turn = turn_of(o);
                    let (tail, head, turn) = match key {
                        ARROW_TAIL => (snapped(head), head, turn),
                        ARROW_HEAD => (tail, snapped(tail), turn),
                        _ => (tail, head, turn_through(tail, head, p)),
                    };
                    if len(sub(head, tail)) < SMALLEST {
                        return;
                    }
                    match what {
                        What::Arrow => set_arrow(o, tail, head, turn),
                        What::Line => set_ends(o, head, tail),
                        _ => set_ends(o, tail, head),
                    }
                }
                What::Plate if key >= SPOTS => {
                    let Some(&(lane, n, _)) = spots(o).get((key - SPOTS) as usize) else { return };
                    let Some((_, rf)) = tlc::lane_near(o, p) else { return };
                    let lanes = o.children.iter_mut().filter(|c| c.tag == tlc::OBJ_LANE);
                    let spot =
                        lanes.skip(lane).flat_map(|l| l.children.iter_mut().filter(|c| c.tag == tlc::OBJ_SPOT)).nth(n);
                    if let Some(spot) = spot {
                        spot.set(tlc::PROP_RF, rf.to_le_bytes().to_vec());
                    }
                }
                What::Rectangle | What::Oval | What::Pair | What::Plate => {
                    let Some([c, u, v]) = frame(o) else { return };
                    let Some(&(x, y)) = CORNERS.get(key as usize) else { return };
                    let (Some(right), Some(down)) = (unit(u), unit(v)) else { return };
                    let fixed = add(add(c, u, -x), v, -y);
                    let d = sub(p, fixed);
                    let mut a = (dot(d, right) * x).max(SMALLEST) / 2.0;
                    let mut b = (dot(d, down) * y).max(SMALLEST) / 2.0;
                    let circle = what == What::Oval && o.prop_int(PROP_OVAL_TYPE).unwrap_or(0) & 1 != 0;
                    if circle || free {
                        a = a.max(b);
                        b = a;
                    }
                    let c = add(add(fixed, right, a * x), down, b * y);
                    set_frame(o, [c, times(right, a), times(down, b)]);
                }
                What::Orbital => {
                    let Some([_, c]) = ends(o) else { return };
                    let u = sub(snapped(c), c);
                    if len(u) >= SMALLEST {
                        set_orbital(o, c, u);
                    }
                }
                What::Symbol => {
                    let Some([a, b]) = ends(o) else { return };
                    // As large as it is, turned about its first point.
                    if let Some(way) = unit(sub(snapped(a), a)) {
                        set_ends(o, a, add(a, way, len(sub(b, a))));
                    }
                }
                What::Curve => {
                    let (Some(mut points), k) = (curve_points(o), key as usize) else { return };
                    let Some(&was) = points.get(k) else { return };
                    if k % 3 == 1 {
                        // A knot takes its control points along.
                        let d = sub(p, was);
                        points[k - 1..=k + 1].iter_mut().for_each(|q| *q = add(*q, d, 1.0));
                    } else {
                        points[k] = p;
                    }
                    set_curve_points(o, &points);
                }
                What::OldArc => {}
            }
        });
    }

    /// A double-click at `at`: on handle `key`, take that knot out of a curve or that spot off a
    /// TLC plate; elsewhere, put a knot there or a spot in the nearest lane. False for a shape that
    /// has neither, or a curve's last two knots.
    pub fn double_click(&mut self, key: Option<u32>, at: [f32; 2]) -> bool {
        let p = pt(at);
        let mut done = false;
        match self.what() {
            Some(What::Curve) => self.edit(|i| {
                let Some(mut points) = curve_points(&i.object) else { return };
                done = match key {
                    Some(k) if k % 3 == 1 && points.len() > 6 => {
                        points.drain(k as usize - 1..=k as usize + 1);
                        true
                    }
                    Some(_) => false,
                    None => insert_knot(&mut points, is_closed(&i.object), p),
                };
                if done {
                    set_curve_points(&mut i.object, &points);
                }
            }),
            Some(What::Plate) => self.edit(|i| {
                let o = &mut i.object;
                match key {
                    Some(k) if k >= SPOTS => {
                        let n = (k - SPOTS) as usize;
                        let Some(&(lane, own, _)) = spots(o).get(n) else { return };
                        let Some(lane) = o.children.iter_mut().filter(|c| c.tag == tlc::OBJ_LANE).nth(lane) else {
                            return;
                        };
                        let Some(at) = nth_spot(lane, own) else { return };
                        lane.children.remove(at);
                        if n < i.spots.len() {
                            i.spots.remove(n);
                        }
                        done = true;
                    }
                    Some(_) => {}
                    None => {
                        let Some((lane, rf)) = tlc::lane_near(o, p) else { return };
                        let before = spots(o).iter().filter(|s| s.0 <= lane).count();
                        if let Some(lane) = o.children.iter_mut().filter(|c| c.tag == tlc::OBJ_LANE).nth(lane) {
                            lane.children.push(spot(rf));
                            i.spots.insert(before.min(i.spots.len()), BLACK);
                            done = true;
                        }
                    }
                }
            }),
            _ => {}
        }
        done
    }

    /// The object itself, its colours and line widths, for writing it.
    pub(super) fn contents(&self) -> (&CdxObject, Widths, [u8; 4], &[[u8; 4]]) {
        let i = &*self.inner;
        (&i.object, i.widths, i.color, &i.spots)
    }
}

/// The spots of plate `o`, in order: the lane of each, its number there and its retention factor.
fn spots(o: &CdxObject) -> Vec<(usize, usize, f64)> {
    let lanes = o.children.iter().filter(|c| c.tag == tlc::OBJ_LANE).enumerate();
    lanes
        .flat_map(|(k, lane)| {
            let own = lane.children.iter().filter(|c| c.tag == tlc::OBJ_SPOT).enumerate();
            own.map(move |(n, s)| (k, n, tlc::number(s, tlc::PROP_RF).unwrap_or(0.0)))
        })
        .collect()
}

/// Where among what `lane` holds its spot number `n` is.
fn nth_spot(lane: &CdxObject, n: usize) -> Option<usize> {
    let mut of_spots = lane.children.iter().enumerate().filter(|(_, c)| c.tag == tlc::OBJ_SPOT);
    of_spots.nth(n).map(|(at, _)| at)
}

fn spot(rf: f64) -> CdxObject {
    let mut s = CdxObject::new(tlc::OBJ_SPOT, 0);
    s.set(tlc::PROP_RF, rf.to_le_bytes().to_vec());
    for (tag, points) in [(tlc::PROP_WIDTH, 6.0), (tlc::PROP_HEIGHT, 6.0)] {
        s.set(tag, ((points * PT) as i32).to_le_bytes().to_vec());
    }
    // Filled.
    s.set(PROP_CURVE_TYPE, i16_bytes(0x80));
    s
}

fn lane(rfs: &[f64]) -> CdxObject {
    CdxObject { children: rfs.iter().map(|rf| spot(*rf)).collect(), ..CdxObject::new(tlc::OBJ_LANE, 0) }
}

/// An arrow without heads: a line or an arc.
fn headless(tail: P, head: P, degrees: f64) -> CdxObject {
    let mut a = CdxObject::new(OBJ_ARROW, 0);
    a.set(PROP_BOUNDING_BOX, Vec::new()); // first, as ChemDraw orders it; set on writing
    a.set(PROP_FILL_TYPE, i16_bytes(1));
    a.set(PROP_ARROWHEAD_TYPE, i16_bytes(1));
    set_arrow(&mut a, tail, head, degrees);
    a
}

/// Give arrow `o` the heads, shafts and marks of `shape`, as large as a reaction arrow's; block and
/// open arrows as ChemDraw draws them.
fn give_heads(o: &mut CdxObject, shape: ArrowShape) {
    use crate::widget::scene::{ARROW_HEAD_CENTER, ARROW_HEAD_HALF_WIDTH, ARROW_HEAD_LENGTH};
    let usual = [ARROW_HEAD_LENGTH, ARROW_HEAD_CENTER, ARROW_HEAD_HALF_WIDTH].map(|v| (v * 100.0).round() as i16);
    let (kind, [size, center, width], spacing) = match shape {
        ArrowShape::Hollow => (2, [1200, 1200, 200], 800),
        ArrowShape::Retrosynthetic => (3, [1200, 1200, 600], 600),
        _ => (1, usual, 0),
    };
    o.set(PROP_ARROWHEAD_HEAD, i16_bytes(2));
    if shape == ArrowShape::Resonance {
        o.set(PROP_ARROWHEAD_TAIL, i16_bytes(2));
    } else {
        remove(o, PROP_ARROWHEAD_TAIL);
    }
    o.set(PROP_ARROWHEAD_TYPE, i16_bytes(kind));
    o.set(PROP_HEAD_SIZE, i16_bytes(size));
    o.set(PROP_ARROWHEAD_CENTER_SIZE, i16_bytes(center));
    o.set(PROP_ARROWHEAD_WIDTH, i16_bytes(width));
    if spacing > 0 {
        o.set(PROP_SHAFT_SPACING, i16_bytes(spacing));
    } else {
        remove(o, PROP_SHAFT_SPACING);
    }
    match shape {
        ArrowShape::Crossed => o.set(PROP_NO_GO, vec![2]),
        ArrowShape::Struck => o.set(PROP_NO_GO, vec![3]),
        _ => remove(o, PROP_NO_GO),
    }
    if shape != ArrowShape::Hollow {
        o.set(PROP_FILL_TYPE, i16_bytes(1));
    }
    if shape == ArrowShape::Arc
        && turn_of(o) == 0.0
        && let Some([tail, head]) = line_ends(o)
    {
        set_arrow(o, tail, head, -90.0);
    }
    // Which one it is a reader tells by these, but for the arrows it takes for others of the
    // editor's: `save` tags those.
    o.children.retain(|c| !cdx_appearance::is_tag_named(c, SHAPE_TAG));
}

/// Give half a head at either end of `o` its other half instead: its mirror image.
fn swap_halves(o: &mut CdxObject) {
    for tag in [PROP_ARROWHEAD_HEAD, PROP_ARROWHEAD_TAIL] {
        match o.prop_int(tag) {
            Some(3) => o.set(tag, i16_bytes(4)),
            Some(4) => o.set(tag, i16_bytes(3)),
            _ => {}
        }
    }
}

/// Put orbital `o` about `c`, its tip `u` from there, as wide for its length as it was.
fn set_orbital(o: &mut CdxObject, c: P, u: P) {
    let kind = o.prop_int(PROP_ORBITAL_TYPE).unwrap_or(0) & 0xFF;
    let old = frame_axes(o);
    set_ends(o, add(c, u, 1.0), c);
    let wide = match old {
        Some((u, v)) if len(u) > 0.0 => len(v) / len(u),
        _ if kind == 0 => 1.0,
        _ => 0.5,
    };
    if kind < 2 || old.is_some() {
        o.set(PROP_CENTER_3D, point3(c));
        o.set(PROP_MAJOR_AXIS_END_3D, point3(add(c, u, 1.0)));
        o.set(PROP_MINOR_AXIS_END_3D, point3(add(c, left_of(u), -wide)));
    }
}

/// The two axes `o` names.
fn frame_axes(o: &CdxObject) -> Option<(P, P)> {
    let c = point_3d(o, PROP_CENTER_3D)?;
    Some((sub(point_3d(o, PROP_MAJOR_AXIS_END_3D)?, c), sub(point_3d(o, PROP_MINOR_AXIS_END_3D)?, c)))
}

/// Whether symbol `o` lies between its two points ([`SymbolKind::is_long`]).
fn is_long(o: &CdxObject) -> bool {
    let t = o.prop_int(PROP_SYMBOL_TYPE).unwrap_or(0);
    SymbolKind::ALL.iter().any(|k| *k as i32 == t && k.is_long())
}

/// The property that says how a shape's line is drawn, with its bits for dashed and bold.
fn line_bits(o: &CdxObject) -> Option<(u16, i32, i32)> {
    match what(o)? {
        What::Arrow | What::Line | What::OldArc => Some((PROP_LINE_TYPE, 1, 2)),
        What::Rectangle => Some((PROP_RECTANGLE_TYPE, 16, 32)),
        What::Oval => Some((PROP_OVAL_TYPE, 8, 16)),
        What::Curve => Some((PROP_CURVE_TYPE, 2, 4)),
        _ => None,
    }
}

/// The property that says what a shape is filled with, with its bits for shaded and solid.
fn fill_bits(o: &CdxObject) -> Option<(u16, i32, i32)> {
    match what(o)? {
        What::Rectangle => Some((PROP_RECTANGLE_TYPE, 4, 8)),
        What::Oval => Some((PROP_OVAL_TYPE, 2, 4)),
        What::Curve => Some((PROP_CURVE_TYPE, 0x100, 0x80)),
        _ => None,
    }
}

/// The middle of an arrow from `tail` to `head` turning `degrees`: where it is bent by.
fn bend_at(tail: P, head: P, degrees: f64) -> P {
    let d = sub(head, tail);
    // Half the chord times the tangent of a quarter of the turn, to the right for a positive one.
    let deep = len(d) / 2.0 * (degrees.to_radians() / 4.0).tan();
    match unit(d) {
        Some(u) => add(middle(tail, head), left_of(u), -deep),
        None => tail,
    }
}

/// The turn, in degrees, of an arc from `tail` to `head` as deep as `p` is beside it.
fn turn_through(tail: P, head: P, p: P) -> f64 {
    let d = sub(head, tail);
    let Some(u) = unit(d) else { return 0.0 };
    let deep = -dot(sub(p, middle(tail, head)), left_of(u));
    let degrees = 4.0 * (2.0 * deep / len(d)).atan().to_degrees();
    if degrees.abs() < LEAST_TURN { 0.0 } else { degrees.clamp(-MOST_TURN, MOST_TURN) }
}

/// Put a knot into the curve of `points` where it is nearest `p`, leaving its course as it is.
fn insert_knot(points: &mut Vec<P>, closed: bool, p: P) -> bool {
    let knots = points.len() / 3;
    let pieces = if closed { knots } else { knots - 1 };
    let piece = |k: usize| {
        let n = points.len();
        [points[3 * k + 1], points[3 * k + 2], points[(3 * k + 3) % n], points[(3 * k + 4) % n]]
    };
    let split = |[a, b, c, d]: [P; 4], t: f64| {
        let mix = |p: P, q: P| add(times(p, 1.0 - t), q, t);
        let (ab, bc, cd) = (mix(a, b), mix(b, c), mix(c, d));
        let (abc, bcd) = (mix(ab, bc), mix(bc, cd));
        [ab, abc, mix(abc, bcd), bcd, cd]
    };
    let nearest = (0..pieces)
        .flat_map(|k| (1..40).map(move |i| (k, f64::from(i) / 40.0)))
        .map(|(k, t)| (k, t, len(sub(split(piece(k), t)[2], p))))
        .min_by(|a, b| a.2.total_cmp(&b.2));
    let Some((k, t, _)) = nearest else { return false };
    let [into, before, knot, after, out] = split(piece(k), t);
    let n = points.len();
    points[3 * k + 2] = into;
    points[(3 * k + 3) % n] = out;
    points.splice(3 * k + 3..3 * k + 3, [before, knot, after]);
    true
}

/// Half the width and the height of `text` of `size` points, about.
fn text_half(text: &str, size: f32) -> [f32; 2] {
    let wide: f64 = text.chars().map(cdx::arial_width).sum::<f64>() / PT / 10.0;
    [(wide * f64::from(size) / PER_UNIT / 2.0) as f32, (f64::from(size) / PER_UNIT / 2.0) as f32]
}

fn distance(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let (d, e) = ([b[0] - a[0], b[1] - a[1]], [p[0] - a[0], p[1] - a[1]]);
    let l = d[0] * d[0] + d[1] * d[1];
    let t = if l > 0.0 { ((e[0] * d[0] + e[1] * d[1]) / l).clamp(0.0, 1.0) } else { 0.0 };
    (e[0] - d[0] * t).hypot(e[1] - d[1] * t)
}

/// The colour of a shape as an object's: `None` for the editor's own, black.
pub(super) fn named(color: [u8; 4]) -> Option<[u8; 4]> {
    (color[..3] != BLACK[..3]).then_some(color)
}
