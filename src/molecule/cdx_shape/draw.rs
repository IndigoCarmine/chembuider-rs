//! The parts of a shape as polygons: outlines flattened, lines given their width and dashes,
//! shaded insides made of steps.

use super::{Outline, P, Part, Path, Shape, When, add, blend, left_of, len, sub, unit};
use crate::molecule::cdx::{PT, SCALE};
use crate::widget::chemdraw_look::clip::{intersect, subtract};

/// One thing to draw, back to front.
#[derive(Debug, Clone)]
pub(crate) struct Drawn {
    pub over: bool,
    pub when: When,
    /// Whether its outline is one to see: not that of a step of shading or of a shadow.
    pub edge: bool,
    pub what: Shown,
}

/// In molecule units.
#[derive(Debug, Clone)]
pub(crate) enum Shown {
    Polygon {
        points: Vec<[f32; 2]>,
        rgba: [u8; 4],
    },
    /// Text centred on `at`, `size` points.
    Text {
        at: [f32; 2],
        text: String,
        size: f32,
        rgba: [u8; 4],
    },
}

/// How much of an object's colour its shadow has.
const SHADOW: u8 = 63;
/// The steps from a shaded shape's edge to its light, each a smaller copy of its outline.
const SHADES: usize = 32;
/// The same of a spot, from where it begins to show to where it is full.
const SPOT_STEPS: usize = 14;

fn units(p: P) -> [f32; 2] {
    p.map(|v| (v * PT / SCALE) as f32)
}

pub(super) fn draw(shapes: &[Shape]) -> Vec<Drawn> {
    let mut out = Vec::new();
    for shape in shapes {
        let mut push = |edge, what| out.push(Drawn { over: shape.over, when: shape.when, edge, what });
        for part in &shape.parts {
            if let Part::Text { at, long, text, size, color } = part {
                // Its middle: a line of text lies about its baseline by the half of its height.
                let at = [at[0] + long / 2.0, at[1] - 0.33 * size];
                push(true, Shown::Text { at: units(at), text: text.clone(), size: *size as f32, rgba: *color });
                continue;
            }
            for (k, (points, rgba)) in polygons(part).into_iter().enumerate() {
                let edge = !matches!(part, Part::Shadow { .. })
                    && (k == 0 || !matches!(part, Part::Shade { .. } | Part::Tint { .. } | Part::Spot { .. }));
                if points.len() > 2 && points.iter().flatten().all(|v| v.is_finite()) {
                    push(edge, Shown::Polygon { points: points.into_iter().map(units).collect(), rgba });
                }
            }
        }
    }
    out
}

fn polygons(part: &Part) -> Vec<(Vec<P>, [u8; 4])> {
    match part {
        Part::Fill { path, color } => vec![(flatten(path), *color)],
        Part::Shade { path, color, kind } => {
            let points = flatten(path);
            // Copies laid over one another would add up when they are translucent.
            if color[3] < u8::MAX {
                return vec![(points, *color)];
            }
            let mix = |v: u8, k: f64| (f64::from(v) + (255.0 - f64::from(v)) * (1.0 - (1.0 - k) * (1.0 - k))) as u8;
            let at = |k: f64| [mix(color[0], k), mix(color[1], k), mix(color[2], k), 255];
            shade(&points, matches!(kind, Outline::Ellipse | Outline::Circle), at)
        }
        Part::Tint { path, light, middle, edge, round } => {
            let points = flatten(path);
            if middle[3] < u8::MAX {
                return vec![(points, *middle)];
            }
            shade(&points, *round, |k| {
                if k < 0.5 { blend(*middle, *edge, 2.0 * k) } else { blend(*light, *middle, 2.0 * k - 1.0) }
            })
        }
        Part::Spot { path, color, ground } => spot(&flatten(path), *color, *ground),
        Part::Stroke { path, width, dash, color } => {
            let points = flatten(path);
            let lines = match dash {
                Some(dash) => dashes(&points, path.closed, *dash).iter().flat_map(|d| line(d, *width)).collect(),
                None if path.closed => ring(&points, *width),
                None => line(&points, *width),
            };
            lines.into_iter().map(|p| (p, *color)).collect()
        }
        Part::Shadow { path, by, color } => {
            let color = [color[0], color[1], color[2], (u32::from(color[3]) * u32::from(SHADOW) / 255) as u8];
            let shape = flatten(path);
            let cast: Vec<P> = shape.iter().map(|p| add(*p, *by, 1.0)).collect();
            subtract(&cast, &shape).into_iter().map(|p| (p, color)).collect()
        }
        Part::Text { .. } => Vec::new(),
    }
}

// --- Polylines ---

/// The points of `path`, each piece in steps by its length; a closed one does not repeat its
/// first point.
pub(super) fn flatten(path: &Path) -> Vec<P> {
    let mut out = vec![path.start];
    for [a, b, to] in &path.pieces {
        let from = *out.last().expect("a first point");
        let chord = sub(*to, from);
        // How far the control points lie off the straight line.
        let off = |p: P| {
            let d = sub(p, from);
            let l = len(chord);
            if l < 1e-9 { len(d) } else { (d[0] * chord[1] - d[1] * chord[0]).abs() / l }
        };
        let bend = off(*a).max(off(*b));
        let n = if bend < 0.01 { 1 } else { ((bend * 40.0).sqrt().ceil() as usize).clamp(4, 40) };
        for i in 1..=n {
            let t = i as f64 / n as f64;
            let s = 1.0 - t;
            let p: P = [0, 1]
                .map(|k| s * s * s * from[k] + 3.0 * s * s * t * a[k] + 3.0 * s * t * t * b[k] + t * t * t * to[k]);
            if len(sub(p, *out.last().expect("a first point"))) > 1e-4 {
                out.push(p);
            }
        }
    }
    if path.closed && out.len() > 1 && len(sub(out[0], out[out.len() - 1])) < 1e-3 {
        out.pop();
    }
    out
}

pub(super) fn length(points: &[P]) -> f64 {
    points.windows(2).map(|w| len(sub(w[1], w[0]))).sum()
}

/// The point `at` along the line `points`.
pub(super) fn along(points: &[P], at: f64) -> P {
    let mut left = at;
    for w in points.windows(2) {
        let l = len(sub(w[1], w[0]));
        if left <= l && l > 0.0 {
            return add(w[0], sub(w[1], w[0]), left / l);
        }
        left -= l;
    }
    points[points.len() - 1]
}

/// The piece of `points` from `from` to `to` along it.
fn piece(points: &[P], from: f64, to: f64) -> Vec<P> {
    let mut out = vec![along(points, from)];
    let mut at = 0.0;
    for w in points.windows(2) {
        at += len(sub(w[1], w[0]));
        if at > from + 1e-6 && at < to - 1e-6 {
            out.push(w[1]);
        }
    }
    out.push(along(points, to));
    out
}

/// `points` without `first` of its start and `last` of its end.
pub(super) fn trim(points: &[P], first: f64, last: f64) -> Vec<P> {
    let total = length(points);
    if first + last >= total || first <= 0.0 && last <= 0.0 {
        points.to_vec()
    } else {
        piece(points, first, total - last)
    }
}

/// The line `points` moved `by` to its left, mitred at its corners but for the outside of very
/// sharp ones.
pub(super) fn offset(points: &[P], by: f64) -> Vec<P> {
    side(points, by, false)
}

/// The same of a line that may be closed.
pub(super) fn beside(points: &[P], by: f64, closed: bool) -> Vec<P> {
    side(points, by, closed)
}

fn side(points: &[P], by: f64, closed: bool) -> Vec<P> {
    let n = points.len();
    let way = |i: usize| unit(sub(points[(i + 1) % n], points[i % n]));
    let mut out = Vec::with_capacity(n);
    for (i, &p) in points.iter().enumerate() {
        let before = if i > 0 || closed { way(i + n - 1) } else { None };
        let after = if i + 1 < n || closed { way(i) } else { None };
        let (a, b) = match (before, after) {
            (Some(a), Some(b)) => (left_of(a), left_of(b)),
            (Some(a), None) | (None, Some(a)) => (left_of(a), left_of(a)),
            (None, None) => {
                out.push(p);
                continue;
            }
        };
        let middle = [a[0] + b[0], a[1] + b[1]];
        // 1 + the cosine between the two. The mitre is 4 line widths long at an eighth, where
        // SVG cuts it off.
        let k = 1.0 + a[0] * b[0] + a[1] * b[1];
        // `a` is square to the way in: outside, the way out goes to its other side.
        let outside = by * (a[0] * -b[1] + a[1] * b[0]) < 0.0;
        if k < 0.125 && outside {
            out.extend([add(p, a, by), add(p, b, by)]);
        } else {
            out.push(add(p, middle, by / k.max(0.01)));
        }
    }
    out
}

// --- Lines ---

/// The outlines of an open line `width` wide. It is cut where it has turned far, so that none
/// crosses itself (neighbouring pieces then share a segment, and with it their corner), and at
/// a turn too tight for its width, which gets a round corner.
fn line(points: &[P], width: f64) -> Vec<Vec<P>> {
    let n = points.len();
    if n < 2 {
        return Vec::new();
    }
    let half = width / 2.0;
    let mut out = Vec::new();
    let mut outline = |from: usize, to: usize| {
        let points = &points[from..=to];
        let back = side(points, -half, false);
        out.push(side(points, half, false).into_iter().chain(back.into_iter().rev()).collect());
    };
    let mut round = Vec::new();
    let (mut from, mut turned) = (0, 0.0);
    for i in 1..n - 1 {
        let [a, b, c] = [points[i - 1], points[i], points[i + 1]];
        let angle = turn(a, b, c).abs();
        turned += angle;
        // The mitre inside the corner would reach past the end of a segment.
        let reach = if angle > 3.1 { f64::MAX } else { half * (angle / 2.0).tan() };
        if reach > len(sub(b, a)).min(len(sub(c, b))) && angle > 0.2 {
            outline(from, i);
            round.push(flatten(&Path::circle(b, half)));
            (from, turned) = (i, 0.0);
        } else if turned > 2.0 && i > from + 1 {
            outline(from, i);
            (from, turned) = (i - 1, angle);
        }
    }
    outline(from, n - 1);
    out.extend(round);
    out
}

/// The angle turned at `b`.
fn turn(a: P, b: P, c: P) -> f64 {
    let (u, v) = (sub(b, a), sub(c, b));
    (u[0] * v[1] - u[1] * v[0]).atan2(u[0] * v[0] + u[1] * v[1])
}

fn convex(points: &[P]) -> bool {
    let n = points.len();
    let turns: Vec<f64> = (0..n).map(|i| turn(points[i], points[(i + 1) % n], points[(i + 2) % n])).collect();
    let all = turns.iter().sum::<f64>().abs();
    (turns.iter().all(|t| *t > -1e-6) || turns.iter().all(|t| *t < 1e-6)) && all < 7.0
}

/// The line round a closed outline: for a convex one a single ring (round the outside, then
/// back round the inside).
fn ring(points: &[P], width: f64) -> Vec<Vec<P>> {
    if points.len() < 3 {
        return line(points, width);
    }
    if !convex(points) {
        let mut open = points.to_vec();
        open.extend([points[0], points[1]]);
        return line(&open, width);
    }
    let mut ring = side(points, width / 2.0, true);
    ring.push(ring[0]);
    let mut other = side(points, -width / 2.0, true);
    other.push(other[0]);
    other.reverse();
    ring.extend(other);
    vec![ring]
}

/// The dashes of a line, as long as the gaps between them, from its start; the last is what is
/// left.
fn dashes(points: &[P], closed: bool, dash: f64) -> Vec<Vec<P>> {
    let mut points = points.to_vec();
    if closed {
        points.push(points[0]);
    }
    let total = length(&points);
    // Far more dashes than can be seen are drawn longer.
    let dash = dash.max(total / 10_000.0);
    let count = (total / dash / 2.0 - 1e-6).ceil() as usize;
    (0..count).map(|k| 2.0 * k as f64 * dash).map(|from| piece(&points, from, (from + dash).min(total))).collect()
}

// --- Shading ---

/// How far the outline `points` is from `c` the way `d`, first and at the most.
fn reach(points: &[P], c: P, d: P) -> [f64; 2] {
    let first = (0..points.len())
        .filter_map(|i| {
            let (p, q) = (points[i], points[(i + 1) % points.len()]);
            let (e, f) = (sub(q, p), sub(p, c));
            let det = d[0] * e[1] - d[1] * e[0];
            let (t, u) = ((f[0] * e[1] - f[1] * e[0]) / det, (f[0] * d[1] - f[1] * d[0]) / det);
            (det.abs() > 1e-12 && t > 0.0 && (-1e-9..=1.0 + 1e-9).contains(&u)).then_some(t)
        })
        .fold(f64::MAX, f64::min);
    let most = points.iter().map(|p| sub(*p, c)).map(|p| p[0] * d[0] + p[1] * d[1]).fold(0.0, f64::max);
    [first.min(most * 1e3), most]
}

/// The corners of the box round `points`.
fn corners(points: &[P]) -> [P; 2] {
    let (mut lo, mut hi) = ([f64::MAX; 2], [f64::MIN; 2]);
    for p in points {
        for k in 0..2 {
            (lo[k], hi[k]) = (lo[k].min(p[k]), hi[k].max(p[k]));
        }
    }
    [lo, hi]
}

/// `points` filled with `color` by the part of the way (0 to 1) from its edge to a lit place
/// inside: the outline drawn over itself, ever smaller about it.
fn shade(points: &[P], round: bool, color: impl Fn(f64) -> [u8; 4]) -> Vec<(Vec<P>, [u8; 4])> {
    let mut out = vec![(points.to_vec(), color(0.0))];
    let [lo, hi] = corners(points);
    let half = [(hi[0] - lo[0]) / 2.0, (hi[1] - lo[1]) / 2.0];
    let Some(d) = unit([-half[0], -half[1]]) else { return out };
    if points.len() < 3 {
        return out;
    }
    let c = [lo[0] + half[0], lo[1] + half[1]];
    // The part of the size the last copy would have, its middle at the light: on the way from
    // the middle to the upper left, as far as an ellipse's focus is on its diagonal.
    let last = if round { 1.0 / 8.0 } else { 1.0 / 12.0 };
    let [first, most] = reach(points, c, d);
    // In a bent shape, whose edge is near the middle, that is of its size (from one arrow only).
    let far = if first < 0.5 * most { 0.91 * most } else { first };
    let light = add(c, d, far * std::f64::consts::FRAC_1_SQRT_2);
    // Copies that shrink so keep one point where it is.
    let fixed = [0, 1].map(|k| c[k] + (light[k] - c[k]) / (1.0 - last));
    let whole = convex(points);
    for step in 1..SHADES {
        let k = step as f64 / SHADES as f64;
        let s = 1.0 - k * (1.0 - last);
        let smaller: Vec<P> = points.iter().map(|p| add(fixed, sub(*p, fixed), s)).collect();
        let color = color(k);
        // The copies of a bent shape can lie partly outside it.
        let shown = if whole { vec![smaller] } else { intersect(&smaller, points) };
        out.extend(shown.into_iter().map(|p| (p, color)));
    }
    out
}

/// `points` filled with `color` in its middle half, fading into `ground` towards its edge.
fn spot(points: &[P], color: [u8; 4], ground: [u8; 4]) -> Vec<(Vec<P>, [u8; 4])> {
    if color[3] < u8::MAX {
        return vec![(points.to_vec(), color)];
    }
    let [lo, hi] = corners(points);
    let c = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0];
    let step = |i: usize| {
        let k = i as f64 / SPOT_STEPS as f64;
        let smaller = points.iter().map(|p| add(c, sub(*p, c), 1.0 - 0.5 * (i - 1) as f64 / SPOT_STEPS as f64));
        (smaller.collect(), blend(color, ground, k * k * (3.0 - 2.0 * k)))
    };
    (1..=SPOT_STEPS).map(step).collect()
}
