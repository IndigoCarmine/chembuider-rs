//! Lines with arrowheads: ChemDraw's `arrow` objects, and the lines, arcs and curves of older
//! documents that carry a head themselves. Every number is measured in ChemDraw 26's SVG of
//! arrows of several lengths, head sizes and line widths, but for what is marked.

use super::super::cdx;
use super::draw::{along, flatten, length, offset, trim};
use super::{
    OBJ_ARROW, P, PROP_ANGULAR_SIZE, PROP_ARROW_TYPE, PROP_HEAD_3D, PROP_LINE_TYPE, PROP_TAIL_3D, Part, Path, Pen,
    Style, add, left_of, len, point_3d, sub, unit,
};

pub(super) const PROP_HEAD_SIZE: u16 = 0x0A20;
pub(super) const PROP_ARROWHEAD_TYPE: u16 = 0x0A2F;
pub(super) const PROP_ARROWHEAD_CENTER_SIZE: u16 = 0x0A30;
pub(super) const PROP_ARROWHEAD_WIDTH: u16 = 0x0A31;
pub(super) const PROP_SHAFT_SPACING: u16 = 0x0A33;
const PROP_EQUILIBRIUM_RATIO: u16 = 0x0A34;
pub(super) const PROP_ARROWHEAD_HEAD: u16 = 0x0A35;
pub(super) const PROP_ARROWHEAD_TAIL: u16 = 0x0A36;
pub(super) const PROP_FILL_TYPE: u16 = 0x0A37;
const PROP_DIPOLE: u16 = 0x0A3A;
pub(super) const PROP_NO_GO: u16 = 0x0A3B;

/// A head that says nothing of its size, in line widths: from its tip to its barbs, from its tip
/// to its notch, and half across the barbs.
const HEAD: [f64; 3] = [10.0, 8.75, 2.5];
/// How much farther out ChemDraw's roundings put the left and the right barb, in points.
const BARBS: [f64; 2] = [0.1, 0.05];

/// The head at one end, its halves as seen travelling towards that end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum End {
    None,
    Full,
    Left,
    Right,
}

impl End {
    fn of(value: Option<i16>) -> Self {
        match value {
            Some(2) => End::Full,
            Some(3) => End::Left,
            Some(4) => End::Right,
            _ => End::None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Solid,
    /// A block arrow: one outline round shaft and head.
    Hollow,
    /// Two lines meeting at the tip.
    Angle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NoGo {
    None,
    Cross,
    Hash,
}

/// What is drawn on a line. Lengths in points.
#[derive(Debug, Clone, Copy)]
pub(super) struct Heads {
    head: End,
    tail: End,
    kind: Kind,
    /// Of a head: from tip to barbs, from tip to notch, and half across the barbs.
    length: f64,
    center: f64,
    half: f64,
    /// Between the two shafts, or across a block arrow's one; 0 for a single line.
    pub spacing: f64,
    /// How many times longer the forward shaft of an equilibrium is, when it says so.
    ratio: Option<f64>,
    no_go: NoGo,
    dipole: bool,
    /// Bits as kCDXLineType: dashed 1, bold 2, wavy 4.
    line: i32,
    /// kCDXFillType: 2 solid, 4 shaded.
    fill: i16,
}

impl Heads {
    fn plain(pen: &Pen, line: i32) -> Self {
        let size = pen.size(PROP_HEAD_SIZE);
        let part = |of: f64| size.map_or(of * pen.widths.line, |size| size * of / HEAD[0]);
        Self {
            head: End::None,
            tail: End::None,
            kind: Kind::Solid,
            length: part(HEAD[0]),
            center: pen.size(PROP_ARROWHEAD_CENTER_SIZE).unwrap_or(part(HEAD[1])),
            half: pen.size(PROP_ARROWHEAD_WIDTH).unwrap_or(part(HEAD[2])),
            spacing: 0.0,
            ratio: None,
            no_go: NoGo::None,
            dipole: false,
            line,
            fill: 0,
        }
    }

    /// Those of a line or arc `graphic`, by its kCDXArrowType bits. ChemDraw makes plain lines
    /// of those that are crossed out or dipoles.
    pub fn of_graphic(pen: &Pen) -> Self {
        let mut h = Self::plain(pen, pen.obj.prop_int(PROP_LINE_TYPE).unwrap_or(0));
        // A head size below 0 is a half head on the other side.
        let half = if pen.obj.prop_i16(PROP_HEAD_SIZE).is_some_and(|v| v < 0) { End::Right } else { End::Left };
        if half == End::Right {
            let k = -f64::from(pen.obj.prop_i16(PROP_HEAD_SIZE).unwrap_or(0)) / 100.0 * pen.widths.line / HEAD[0];
            (h.length, h.center, h.half) = (HEAD[0] * k, HEAD[1] * k, HEAD[2] * k);
        }
        match pen.obj.prop_int(PROP_ARROW_TYPE).unwrap_or(0) & 63 {
            0 => {}
            1 => h.head = half,
            2 => h.head = End::Full,
            4 => (h.head, h.tail) = (End::Full, End::Full),
            8 => (h.head, h.tail, h.spacing) = (half, half, 3.0 * pen.widths.line),
            16 => {
                (h.head, h.kind) = (End::Full, Kind::Hollow);
                // A block arrow only when it says how large.
                if let Some(size) = pen.size(PROP_HEAD_SIZE) {
                    (h.center, h.spacing) = (size, size);
                }
            }
            _ => (h.head, h.kind) = (End::Full, Kind::Angle),
        }
        h
    }

    /// Whether there is a head at all.
    pub fn any(&self) -> bool {
        self.head != End::None || self.tail != End::None
    }

    /// Those of an open `curve`, by its own arrowheads, else its kCDXCurveType bits.
    fn of_curve(pen: &Pen, bits: i32) -> [End; 2] {
        let end = |tag, full, half| match pen.obj.prop_i16(tag) {
            None | Some(0) if bits & full != 0 => End::Full,
            None | Some(0) if bits & half != 0 => End::Left,
            own => End::of(own),
        };
        [end(PROP_ARROWHEAD_HEAD, 8, 0x20), end(PROP_ARROWHEAD_TAIL, 0x10, 0x40)]
    }

    fn of_arrow(pen: &Pen) -> Self {
        let mut h = Self::plain(pen, pen.obj.prop_int(PROP_LINE_TYPE).unwrap_or(0));
        h.head = End::of(pen.obj.prop_i16(PROP_ARROWHEAD_HEAD));
        h.tail = End::of(pen.obj.prop_i16(PROP_ARROWHEAD_TAIL));
        h.kind = kind(pen);
        h.spacing = pen.size(PROP_SHAFT_SPACING).unwrap_or(0.0);
        h.ratio = pen.obj.prop_i16(PROP_EQUILIBRIUM_RATIO).map(|v| (f64::from(v as u16) / 100.0).max(1.0));
        h.no_go = match pen.obj.prop_int(PROP_NO_GO) {
            Some(2) => NoGo::Cross,
            Some(3) => NoGo::Hash,
            _ => NoGo::None,
        };
        h.dipole = cdx::is_set(pen.obj, PROP_DIPOLE);
        if h.dipole && h.kind == Kind::Hollow {
            h.spacing = 0.0;
        }
        h.fill = pen.obj.prop_i16(PROP_FILL_TYPE).unwrap_or(0);
        h
    }
}

fn kind(pen: &Pen) -> Kind {
    match pen.obj.prop_i16(PROP_ARROWHEAD_TYPE) {
        Some(2) => Kind::Hollow,
        Some(3) => Kind::Angle,
        _ => Kind::Solid,
    }
}

/// An `arrow` object: straight, or an arc of `AngularSize` tenths of a degree.
pub(super) fn parts(pen: &Pen) -> Option<Vec<Part>> {
    debug_assert_eq!(pen.obj.tag, OBJ_ARROW);
    let (tail, head) = (point_3d(pen.obj, PROP_TAIL_3D)?, point_3d(pen.obj, PROP_HEAD_3D)?);
    let path = match pen.obj.prop_int(PROP_ANGULAR_SIZE) {
        Some(tenths) if tenths != 0 => Path::arc(tail, head, f64::from(tenths) / 10.0),
        _ => Path::line(&[tail, head], false),
    };
    with_heads(pen, path, Heads::of_arrow(pen))
}

/// The end of a line at a head, `points` leading to its tip.
struct Tip {
    at: P,
    /// Where the notch is, on the line too.
    notch: P,
    /// From the tip back to the notch and on to the middle between the barbs, and left of the
    /// way to the tip.
    back: P,
    left: P,
}

impl Tip {
    fn of(points: &[P], h: &Heads) -> Option<Self> {
        let at = *points.last()?;
        let notch = within(points, h.center);
        let back = unit(sub(notch, at)).or_else(|| unit(sub(within(points, h.length), at)))?;
        Some(Self { at, notch, back, left: left_of([-back[0], -back[1]]) })
    }

    /// The barbs: `half` to the left and to the right.
    fn barbs(&self, long: f64, half: f64) -> [P; 2] {
        let middle = add(self.at, self.back, long);
        [add(middle, self.left, half + BARBS[0]), add(middle, self.left, -half - BARBS[1])]
    }
}

/// The last point of the line `points` that is `r` from its end.
fn within(points: &[P], r: f64) -> P {
    let end = points[points.len() - 1];
    for w in points.windows(2).rev() {
        if len(sub(w[0], end)) >= r {
            let (mut near, mut far) = (w[1], w[0]);
            for _ in 0..30 {
                let middle = [(near[0] + far[0]) / 2.0, (near[1] + far[1]) / 2.0];
                *(if len(sub(middle, end)) < r { &mut near } else { &mut far }) = middle;
            }
            return near;
        }
    }
    points[0]
}

/// The centre of the arc `points` are on.
fn centre_of(points: &[P]) -> Option<P> {
    let [a, b, c] = [0, points.len() / 2, points.len() - 1].map(|k| points[k]);
    let (u, v) = (sub(b, a), sub(c, a));
    let det = 2.0 * (u[0] * v[1] - u[1] * v[0]);
    let (uu, vv) = (u[0] * u[0] + u[1] * u[1], v[0] * v[0] + v[1] * v[1]);
    (det.abs() > 1e-9).then(|| [a[0] + (v[1] * uu - u[1] * vv) / det, a[1] + (u[0] * vv - v[0] * uu) / det])
}

/// The part of the line `points` between its ends' notches.
fn between(points: &[P], [tail, head]: [Option<&Tip>; 2]) -> Vec<P> {
    let from_start = |at: P| -> f64 {
        let mut before = 0.0;
        let mut best = (f64::MAX, 0.0);
        for w in points.windows(2) {
            let l = len(sub(w[1], w[0]));
            let d = sub(at, w[0]);
            let t = if l > 0.0 {
                ((d[0] * (w[1][0] - w[0][0]) + d[1] * (w[1][1] - w[0][1])) / l).clamp(0.0, l)
            } else {
                0.0
            };
            let off = len(sub(at, along(w, t)));
            if off < best.0 {
                best = (off, before + t);
            }
            before += l;
        }
        best.1
    };
    let total = length(points);
    let first = tail.map_or(0.0, |t| from_start(t.notch));
    let last = head.map_or(0.0, |t| total - from_start(t.notch));
    // Two heads in a short line overlap: the shaft is then inside them.
    if first + last >= total { Vec::new() } else { trim(points, first, last) }
}

/// `path` as `h` has it drawn: nothing for one with no length.
pub(super) fn with_heads(pen: &Pen, path: Path, mut h: Heads) -> Option<Vec<Part>> {
    let mut points = flatten(&path);
    let straight = points.len() == 2;
    let total = length(&points);
    if total < 1e-3 {
        return Some(Vec::new());
    }
    let (bold, dashed) = (h.line & 2 != 0, h.line & 1 != 0);
    if h.line & 4 != 0 && !h.any() && straight {
        points.reverse();
        return Some(vec![pen.stroke(wave(points[0], points[1], pen.widths.bold / 2.0), false, false)]);
    }
    let unfitted = h.half;
    // A head takes no more than two thirds of the line.
    let fit = (total * 2.0 / 3.0 / h.length).min(1.0);
    (h.length, h.center, h.half) = (h.length * fit, h.center * fit, h.half * fit);
    let reversed = |points: &[P]| points.iter().rev().copied().collect::<Vec<P>>();
    // The dashes begin at the head of a straight arrow, and of one that turns clockwise.
    let arc = if straight || path.closed { None } else { centre_of(&points) };
    let stroke = |shaft: &[P]| {
        // One of two shafts may go the other way than the line does.
        let clockwise = shaft.len() > 2 && {
            let (u, v) = (sub(shaft[1], shaft[0]), sub(shaft[2], shaft[1]));
            u[0] * v[1] - u[1] * v[0] > 0.0
        };
        let shaft = if straight || clockwise { reversed(shaft) } else { shaft.to_vec() };
        let path = match arc {
            // What is left of an arc is one too. (By now it goes round anticlockwise.)
            Some(c) => {
                let angle = |p: P| (p[1] - c[1]).atan2(p[0] - c[0]).to_degrees();
                Path::arc_about(c, shaft[0], (angle(shaft[0]) - angle(shaft[shaft.len() - 1])).rem_euclid(360.0))
            }
            None => Path::line(&shaft, false),
        };
        pen.stroke(path, bold, dashed)
    };
    let mut parts = Vec::new();
    let paired = h.head == h.tail && matches!(h.head, End::Left | End::Right);

    if h.kind == Kind::Hollow && h.spacing > 0.0 && h.any() {
        let style = Style { filled: h.fill == 2, shaded: h.fill == 4, dashed, bold, ..Style::default() };
        parts.extend(pen.closed(Path::line(&block(&points, &h)?, true), style));
    } else if h.spacing > 0.0 && paired {
        // An equilibrium: each shaft with the half head on its outside; the one on the left is
        // the long one.
        let s = h.spacing / 2.0;
        let mut there = offset(&points, s);
        let mut back = reversed(&offset(&points, -s));
        let mut reach = 0.0;
        if let Some(ratio) = h.ratio {
            // What is left of the shorter one beside its head is so many times shorter.
            let long = length(&back);
            let spare = (long - ((long - h.center) / ratio + h.center)).max(0.0) / 2.0;
            // ChemDraw puts that of the other hand off the middle.
            let end = if h.head == End::Left { spare } else { spare * (1.0 + 1.0 / ratio) / 2.0 };
            back = trim(&back, spare, end);
        } else if straight {
            reach = s;
            // Uneven or not said, their tips reach out past the shafts' other ends.
            let (tip, end) = if h.head == End::Left { (1, 0) } else { (0, 1) };
            for shaft in [&mut there, &mut back] {
                let u = unit(sub(shaft[tip], shaft[end]))?;
                shaft[tip] = add(shaft[tip], u, s);
            }
        }
        for shaft in [there, back] {
            let (ends, reach) = if h.head == End::Left {
                ([End::None, h.head], [0.0, reach])
            } else {
                ([h.head, End::None], [reach, 0.0])
            };
            headed(pen, &shaft, ends, &h, reach, &stroke, &mut parts)?;
        }
    } else if h.spacing > 0.0 && h.kind == Kind::Angle && h.any() {
        // Its head is as wide as it is deep: the two shafts end on its lines. (ChemDraw draws
        // the shafts of one along an arc straight.)
        let s = h.spacing / 2.0;
        let stop = |end: End| if end == End::None { 0.0 } else { h.length * s / h.center.max(s) };
        for side in [-s, s] {
            parts.push(stroke(&trim(&offset(&points, side), stop(h.tail), stop(h.head))));
        }
        for (points, end) in [(&points, h.head), (&reversed(&points), h.tail)] {
            if end != End::None {
                let tip = Tip::of(points, &h)?;
                let middle = add(tip.at, tip.back, h.length);
                let [left, right] = [1.0, -1.0].map(|side| add(middle, tip.left, side * h.center));
                // Two lines, their corner not filled out.
                parts.extend([left, right].map(|barb| pen.stroke(Path::line(&[barb, tip.at], false), bold, false)));
            }
        }
    } else if h.spacing > 0.0 {
        let s = h.spacing / 2.0;
        let [head, tail] = [(&points, h.head), (&reversed(&points), h.tail)]
            .map(|(points, end)| if end == End::None { None } else { Tip::of(points, &h) });
        for side in [-s, s] {
            parts.push(stroke(&between(&offset(&points, side), [tail.as_ref(), head.as_ref()])));
        }
        for (tip, end) in [(head, h.head), (tail, h.tail)] {
            if let Some(tip) = tip {
                parts.push(solid(pen, &tip, end, &h, 0.0));
            }
        }
    } else {
        headed(pen, &points, [h.tail, h.head], &h, [0.0; 2], &stroke, &mut parts)?;
    }

    // The marks on a shaft: as large as the head is wide, so none without a head.
    if !h.any() {
        return Some(parts);
    }
    let line = |a: P, b: P| pen.stroke(Path::line(&[a, b], false), bold, false);
    let u = unit(sub(points[points.len() - 1], points[0]))?;
    let left = left_of(u);
    let at = |on: P, x: f64, y: f64| add(add(on, u, x), left, y);
    let middle = along(&points, total / 2.0);
    let k = 2.0
        * match h.kind {
            Kind::Hollow if h.spacing > 0.0 => h.center,
            // Beside two shafts (from one spacing only).
            _ => h.half + 0.357 * h.spacing,
        };
    match h.no_go {
        NoGo::None => {}
        NoGo::Cross => {
            parts.push(line(at(middle, -k, k), at(middle, k, -k)));
            parts.push(line(at(middle, -k, -k), at(middle, k, k)));
        }
        NoGo::Hash => {
            for x in [-k / 2.0, k / 2.0] {
                parts.push(line(at(middle, x - k / 2.0, -k), at(middle, x + k / 2.0, k)));
            }
        }
    }
    if h.dipole {
        let on = along(&points, unfitted.min(total));
        let left = left_of(unit(sub(on, points[0])).unwrap_or(u));
        parts.push(line(add(on, left, -h.half), add(on, left, h.half)));
    }
    Some(parts)
}

/// One shaft along `points` with the heads of its two ends.
fn headed(
    pen: &Pen,
    points: &[P],
    ends: [End; 2],
    h: &Heads,
    reach: [f64; 2],
    stroke: &impl Fn(&[P]) -> Part,
    parts: &mut Vec<Part>,
) -> Option<()> {
    let reversed: Vec<P> = points.iter().rev().copied().collect();
    let tip = |points: &[P], end: End| if end == End::None { Ok(None) } else { Tip::of(points, h).ok_or(()).map(Some) };
    let (tail, head) = (tip(&reversed, ends[0]).ok()?, tip(points, ends[1]).ok()?);
    let shaft = if h.kind == Kind::Angle { points.to_vec() } else { between(points, [tail.as_ref(), head.as_ref()]) };
    if shaft.len() > 1 {
        // Between the ends that were put farther out the shaft stays as it was.
        parts.push(stroke(&if h.kind == Kind::Angle { trim(&shaft, reach[0], reach[1]) } else { shaft }));
    }
    let bold = h.line & 2 != 0;
    for (tip, end) in [(head, ends[1]), (tail, ends[0])] {
        let Some(tip) = tip else { continue };
        let lean = pen.width(bold) / 2.0;
        match h.kind {
            Kind::Solid => parts.push(solid(pen, &tip, end, h, lean)),
            // The outline of a solid one.
            Kind::Hollow => parts.push(pen.stroke(outline(&tip, end, h, lean), bold, false)),
            Kind::Angle => {
                let [left, right] = tip.barbs(h.length, h.half);
                let line = match end {
                    End::Left => vec![left, add(tip.at, tip.left, -lean)],
                    End::Right => vec![add(tip.at, tip.left, lean), right],
                    _ => vec![left, tip.at, right],
                };
                parts.push(pen.stroke(Path::line(&line, false), bold, false));
            }
        }
    }
    Some(())
}

fn solid(pen: &Pen, tip: &Tip, end: End, h: &Heads, lean: f64) -> Part {
    Part::Fill { path: outline(tip, end, h, lean), color: pen.color }
}

/// The outline of the head at `tip`, its back curved in to the notch. Half a head takes the
/// shaft's far edge in, `lean` from its middle.
fn outline(tip: &Tip, end: End, h: &Heads, lean: f64) -> Path {
    let [left, right] = tip.barbs(h.length, h.half);
    // The back leaves the notch straight aside, by so much of the way to the barbs.
    let back = h.center / (2.0 * h.length);
    let [on, off] = [back * (h.half + BARBS[0]), -back * (h.half + BARBS[1])];
    let straight = |a: P, b: P| [a, b, b];
    let (start, pieces) = match end {
        End::Left | End::Right => {
            let (barb, control, lean) = if end == End::Left { (left, on, -lean) } else { (right, off, lean) };
            let (at, notch) = (add(tip.at, tip.left, lean), add(tip.notch, tip.left, lean));
            let control = add(notch, tip.left, control);
            (at, vec![straight(at, barb), [barb, control, notch], straight(notch, at)])
        }
        _ => {
            let at = tip.at;
            let [on, off] = [on, off].map(|by| add(tip.notch, tip.left, by));
            let back = [[left, on, tip.notch], [off, right, right]];
            (at, vec![straight(at, left), back[0], back[1], straight(right, at)])
        }
    };
    Path { start, pieces, closed: true }
}

/// The outline of a block arrow along `points`: its head as wide on each side as it is deep
/// (`ArrowheadCenterSize`), its shaft `ArrowShaftSpacing` wide.
fn block(points: &[P], h: &Heads) -> Option<Vec<P>> {
    let s = h.spacing / 2.0;
    // Where the back of the head meets the side of the shaft: on the way from notch to barb.
    let part = (s / h.center).min(1.0);
    let stop = |end: End| if end == End::None { 0.0 } else { h.center + (h.length - h.center) * part };
    let mut out = if h.tail == End::None { vec![points[0]] } else { Vec::new() };
    let mut way = points.to_vec();
    for (behind, ahead) in [(h.tail, h.head), (h.head, h.tail)] {
        let [left, _] = end_sides(ahead);
        let [_, right] = end_sides(behind);
        let tip = if ahead == End::None { None } else { Some(Tip::of(&way, h)?) };
        let edge = offset(&way, s);
        out.extend(trim(&edge, if right { stop(behind) } else { 0.0 }, if left { stop(ahead) } else { 0.0 }));
        if let Some(tip) = tip {
            let middle = add(tip.at, tip.back, h.length);
            out.extend(left.then(|| add(middle, tip.left, h.center)));
            out.push(tip.at);
            way.reverse();
            let [_, right] = end_sides(ahead);
            out.extend(right.then(|| add(middle, tip.left, -h.center)));
        } else {
            way.reverse();
        }
    }
    if h.tail != End::None {
        // From its tail's tip on.
        out.rotate_right(1 + usize::from(end_sides(h.tail)[1]));
    }
    Some(out)
}

/// Which sides (left, right) of a head are there.
fn end_sides(end: End) -> [bool; 2] {
    [matches!(end, End::Full | End::Left), matches!(end, End::Full | End::Right)]
}

/// A straight wavy line from `from` (its head) to `to`: quarters of ellipses `q` high and about
/// as long, an odd number of whole ones made even; a line that is no whole number of them long
/// ends before its end.
fn wave(from: P, to: P, q: f64) -> Path {
    let d = sub(to, from);
    let total = len(d);
    let (u, up) = ([d[0] / total, d[1] / total], [-d[1] / total, d[0] / total]);
    let q = q.max(1e-3);
    // Far more waves than can be seen are drawn larger.
    let n = (total / q).min(20_000.0);
    let whole = (n - n.round()).abs() < 1e-6;
    let n = if whole && n.round() as i64 % 2 == 0 { n.round() } else { n + 1.0 };
    let long = total / n;
    let at = |x: f64, y: f64| add(add(from, u, x * long), up, y * q);
    let k = super::QUARTER;
    let pieces = (0..(n + 1e-6).floor() as usize)
        .map(|i| {
            let x = i as f64;
            let side = if i / 2 % 2 == 0 { 1.0 } else { -1.0 };
            if i % 2 == 0 {
                [at(x, k * side), at(x + 1.0 - k, side), at(x + 1.0, side)]
            } else {
                [at(x + k, side), at(x + 1.0, k * side), at(x + 1.0, 0.0)]
            }
        })
        .collect();
    Path { start: from, pieces, closed: false }
}

/// The heads of an open `curve` along `points`, which ChemDraw puts past its ends, the same
/// size whatever the object says; `doubled` for one of two lines.
pub(super) fn curve_heads(pen: &Pen, points: &[P], bits: i32, doubled: bool) -> Vec<Part> {
    let ends = Heads::of_curve(pen, bits);
    let line = pen.widths.line;
    let width = if doubled { pen.widths.bold + 2.0 * line } else { pen.width(bits & 4 != 0) };
    // From the end of the curve on: the notch, the tip and, before it, the barbs; half across.
    let [notch, tip, barbs, half] = if doubled {
        let on = 2.75 * line;
        [on - 1.375 * width, 2.0 * width + on, on - 2.0 * width, 2.0 * width - 1.5 * line]
    } else {
        [0.0, 6.75 * width, -1.25 * width, 2.5 * width]
    };
    let reversed: Vec<P> = points.iter().rev().copied().collect();
    let mut out = Vec::new();
    for (points, end) in [(points, ends[0]), (&reversed[..], ends[1])] {
        if end == End::None {
            continue;
        }
        let last = points[points.len() - 1];
        let Some(u) = unit(sub(last, along(points, (length(points) - 0.05).max(0.0)))) else { continue };
        let at = |x: f64, y: f64| add(add(last, u, x), left_of(u), y);
        let lean = 0.43 * width;
        let shape = match end {
            End::Left => vec![at(tip, -lean), at(barbs, half), at(notch, -lean)],
            End::Right => vec![at(tip, lean), at(barbs, -half), at(notch, lean)],
            _ => vec![at(tip, 0.0), at(barbs, half), at(notch, 0.0), at(barbs, -half)],
        };
        out.push(Part::Fill { path: Path::line(&shape, true), color: pen.color });
    }
    out
}
