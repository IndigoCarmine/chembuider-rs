//! What ChemDraw draws on the page beside the structures: rounded boxes and their shadows,
//! round brackets and arrows.

use super::clip::subtract;
use super::glyphs::Face;
use super::{Marks, P, PER_UNIT, labels};
use crate::config::StyleConfig;
use crate::molecule::cdx_look::{BoxLook, BracketLook, HeadLook, Look, Placed};
use crate::molecule::{ArrowKind, Molecule, PageArrow, PageObject};

/// The control points of a rounded corner, from the box's corner, in radii (calibrated; a true
/// quarter circle has 0.4477).
const CORNER: f64 = 0.44803;
/// A shadow's colour: a quarter black.
const SHADOW: [u8; 4] = [0, 0, 0, 63];
const STEPS: usize = 24;

/// The width of the page objects' lines: ChemDraw draws them with whole-unit pens. The user's
/// own bond width changes it in proportion.
fn pen(look: &Look, style: &StyleConfig) -> f64 {
    (look.line * 20.0).round() * f64::from(style.bond_width / StyleConfig::default().bond_width)
}

/// What `object` of `mol` looks like in its ChemDraw document; `None` for one the document
/// does not say more of than the editor, or that was edited since.
pub(crate) fn marks(mol: &Molecule, object: &PageObject, style: &StyleConfig) -> Option<Marks> {
    let look = mol.look.as_ref()?;
    let pen = pen(look, style);
    match object {
        PageObject::Bracket(b) => {
            if !look.placed.get(&b.id)?.still(&Placed::of(mol, b)?) {
                return None;
            }
            let sides: Vec<&BracketLook> = look.brackets.iter().filter(|s| s.object == Some(b.id)).collect();
            if sides.len() != 2 {
                return None;
            }
            let mut out = Marks::default();
            for side in sides {
                out.fills.push(arc(side, pen));
                if let Some((text, style, at)) = &side.label {
                    let face = Face::of(&style.font, style.face & 1 != 0, style.face & 2 != 0)?;
                    out.runs.push(labels::run(&face, text, style.size * 20.0, at.map(|v| v * PER_UNIT)));
                }
            }
            Some(out)
        }
        PageObject::Arrow(a) if a.kind == ArrowKind::Reaction => arrow(a, look.heads.get(&a.id)?, pen),
        _ => None,
    }
}

/// The outline of a round bracket's line, `width` wide: a sixth of a circle through its ends.
fn arc(b: &BracketLook, width: f64) -> Vec<P> {
    const PIECES: usize = 32;
    let [from, to] = b.ends.map(|p| p.map(|v| v * PER_UNIT));
    let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
    let r = dx.hypot(dy);
    // The centre is to the left of the way (y down), so that the line bows to the right.
    let h = 3f64.sqrt() / 2.0;
    let centre = [(from[0] + to[0]) / 2.0 + dy * h, (from[1] + to[1]) / 2.0 - dx * h];
    // Calibrated: ChemDraw turns a closing bracket one degree about that centre.
    let turn = if dy < 0.0 { 1f64.to_radians() } else { 0.0 };
    let start = (from[1] - centre[1]).atan2(from[0] - centre[0]) + turn;
    let on = |k: usize, r: f64| {
        let a = start - std::f64::consts::FRAC_PI_3 * k as f64 / PIECES as f64;
        [centre[0] + r * a.cos(), centre[1] + r * a.sin()]
    };
    let outside = (0..=PIECES).map(|k| on(k, r + width / 2.0));
    outside.chain((0..=PIECES).rev().map(|k| on(k, r - width / 2.0))).collect()
}

/// A reaction arrow: its shaft, and its head with a curved back. The half and whole units are
/// ChemDraw's roundings (calibrated).
fn arrow(a: &PageArrow, head: &HeadLook, pen: f64) -> Option<Marks> {
    const PIECES: usize = 12;
    let [tip, tail] = [a.head, a.tail].map(|p| p.map(|v| f64::from(v) * PER_UNIT));
    let length = (tail[0] - tip[0]).hypot(tail[1] - tip[1]);
    let [long, notch, half] = [head.length, head.center, head.half].map(|v| v * 20.0);
    if length <= long {
        return None;
    }
    let u = [(tail[0] - tip[0]) / length, (tail[1] - tip[1]) / length];
    let at = |along: f64, aside: f64| [tip[0] + u[0] * along - u[1] * aside, tip[1] + u[1] * along + u[0] * aside];
    let (left, right) = (-half - 1.0, half + 2.0);
    let curve = |from: P, by: [P; 2], to: P, k: usize| {
        let t = k as f64 / PIECES as f64;
        let s = 1.0 - t;
        [0, 1]
            .map(|i| s * s * s * from[i] + 3.0 * s * s * t * by[0][i] + 3.0 * s * t * t * by[1][i] + t * t * t * to[i])
    };
    // How far aside the back leaves the axis, in the head's half widths (calibrated).
    const BACK: f64 = 0.4377;
    let (b1, b2, middle) = (at(long, left), at(long, right), at(notch, 0.0));
    let mut shape = vec![at(0.0, 0.0)];
    shape.extend((0..PIECES).map(|k| curve(b1, [b1, at(notch, BACK * left)], middle, k)));
    shape.extend((0..=PIECES).map(|k| curve(middle, [at(notch, BACK * right), b2], b2, k)));
    let shaft = Some((at(length, 0.0), at(notch - 1.0, 0.0), pen));
    Some(Marks { shaft, fills: vec![shape], ..Marks::default() })
}

pub(super) fn backdrop(look: &Look, style: &StyleConfig) -> Vec<(Vec<P>, [u8; 4])> {
    let half = pen(look, style) / 2.0;
    let mut out = Vec::new();
    for b in &look.boxes {
        let outline = |grow: f64| outline(b, grow);
        if b.shadow > 0.0 {
            let d = b.shadow * 20.0;
            let cast: Vec<P> = outline(0.0).into_iter().map(|p| [p[0] + d, p[1] + d]).collect();
            out.extend(subtract(&cast, &outline(0.0)).into_iter().map(|p| (p, SHADOW)));
        }
        // The line as one ring: round the outside, then back round the inside.
        let mut ring = outline(half);
        ring.push(ring[0]);
        let mut inside = outline(-half);
        inside.push(inside[0]);
        inside.reverse();
        ring.extend(inside);
        out.push((ring, [0, 0, 0, 255]));
    }
    // The brackets that are no object of the editor's.
    out.extend(look.brackets.iter().filter(|b| b.object.is_none()).map(|b| (arc(b, 2.0 * half), [0, 0, 0, 255])));
    out
}

/// The outline of `b` moved out by `grow`, anticlockwise from its lower left on the screen's
/// (y down) axes.
fn outline(b: &BoxLook, grow: f64) -> Vec<P> {
    let [x0, y0] = b.min.map(|v| v * PER_UNIT);
    let [x1, y1] = b.max.map(|v| v * PER_UNIT);
    let r = (b.radius * 20.0).min((x1 - x0) / 2.0).min((y1 - y0) / 2.0).max(0.0);
    let k = r * CORNER;
    let mut out = Vec::with_capacity(4 * (STEPS + 1));
    // Each corner's curve: start, two controls, end.
    for c in [
        [[x0, y0 + r], [x0, y0 + k], [x0 + k, y0], [x0 + r, y0]],
        [[x1 - r, y0], [x1 - k, y0], [x1, y0 + k], [x1, y0 + r]],
        [[x1, y1 - r], [x1, y1 - k], [x1 - k, y1], [x1 - r, y1]],
        [[x0 + r, y1], [x0 + k, y1], [x0, y1 - k], [x0, y1 - r]],
    ] {
        for i in 0..=STEPS {
            let t = i as f64 / STEPS as f64;
            let s = 1.0 - t;
            let p: P = [0, 1].map(|a| {
                s * s * s * c[0][a] + 3.0 * s * s * t * c[1][a] + 3.0 * s * t * t * c[2][a] + t * t * t * c[3][a]
            });
            let d: P = [0, 1]
                .map(|a| s * s * (c[1][a] - c[0][a]) + 2.0 * s * t * (c[2][a] - c[1][a]) + t * t * (c[3][a] - c[2][a]));
            let length = d[0].hypot(d[1]).max(1e-9);
            // Outward: left of the way round, on y-down axes.
            out.push([p[0] + d[1] / length * grow, p[1] - d[0] / length * grow]);
        }
    }
    out
}
