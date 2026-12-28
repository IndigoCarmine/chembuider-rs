//! What ChemDraw draws on the page beside the structures: round brackets and arrows. Its boxes
//! are page shapes ([`cdx_shape`](crate::molecule::cdx_shape)).

use super::glyphs::Face;
use super::{Marks, P, PER_UNIT, labels};
use crate::config::StyleConfig;
use crate::molecule::cdx_look::{BracketLook, HeadLook, Look};
use crate::molecule::{ArrowKind, Molecule, PageArrow, PageObject};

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
            let mut out = Marks::default();
            for side in look.bracket_of(mol, b)? {
                out.fills.push(arc(side, pen));
                if let Some((text, style, at)) = &side.label {
                    let face = Face::of(&style.font, style.face & 1 != 0, style.face & 2 != 0)?;
                    out.runs.push(labels::run(&face, text, style.size * 20.0, at.map(|v| v * PER_UNIT)));
                }
            }
            Some(out)
        }
        PageObject::Arrow(a) => arrow(a, look.heads.get(&a.id)?, look, pen),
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

/// An arrow: its shaft or its two, and its heads with a curved back. The half and whole units are
/// ChemDraw's roundings, as it exports them.
fn arrow(a: &PageArrow, head: &HeadLook, look: &Look, pen: f64) -> Option<Marks> {
    const PIECES: usize = 12;
    let [tip, tail] = [a.head, a.tail].map(|p| p.map(|v| f64::from(v) * PER_UNIT));
    let length = (tail[0] - tip[0]).hypot(tail[1] - tip[1]);
    let [long, notch, half] = [head.length, head.center, head.half].map(|v| v * 20.0);
    if length < 1e-6 || a.kind == ArrowKind::Equilibrium && head.spacing <= 0.0 {
        return None;
    }
    // A head takes no more than two thirds of the arrow.
    let fit = (length * 2.0 / 3.0 / long).min(1.0);
    let [long, notch, half] = [long, notch, half].map(|v| v * fit);
    let width = if a.line.bold { pen * look.bold / look.line } else { pen };
    let hash = look.hash * 20.0;
    let u = [(tail[0] - tip[0]) / length, (tail[1] - tip[1]) / length];
    // `right` is on the left of the way to the tip.
    let (left, right) = (-half - 1.0, half + 2.0);
    let curve = |from: P, by: [P; 2], to: P, k: usize| {
        let t = k as f64 / PIECES as f64;
        let s = 1.0 - t;
        [0, 1]
            .map(|i| s * s * s * from[i] + 3.0 * s * s * t * by[0][i] + 3.0 * s * t * t * by[1][i] + t * t * t * to[i])
    };
    // How far aside the back leaves the axis, in the head's half widths.
    let back = (notch / (2.0 * long) * 1e4).round() / 1e4;
    let mut marks = Marks::default();
    // One shaft of `length` from the tip `tip` the way `u`, with the head there or its left half.
    let mut one = |tip: P, u: P, length: f64, whole: bool| {
        let at = |along: f64, aside: f64| [tip[0] + u[0] * along - u[1] * aside, tip[1] + u[1] * along + u[0] * aside];
        let (b1, b2) = (at(long, left), at(long, right));
        // Half a head reaches over the shaft.
        let over = if whole { 0.0 } else { -width / 2.0 };
        let middle = at(notch, over);
        let mut shape = vec![at(0.0, over)];
        if whole {
            shape.extend((0..PIECES).map(|k| curve(b1, [b1, at(notch, back * left)], middle, k)));
        }
        shape.extend((0..=PIECES).map(|k| curve(middle, [at(notch, over + back * right), b2], b2, k)));
        marks.fills.push(shape);
        let from = notch - 1.0;
        if a.line.dashed && hash > 0.0 {
            // The first begins at the head; the last is what is left.
            let hash = hash.max((length - from) / 10_000.0);
            let count = ((length - from) / hash / 2.0 - 1e-6).ceil() as usize;
            marks.lines.extend(
                (0..count)
                    .map(|k| from + 2.0 * k as f64 * hash)
                    .map(|start| (at((start + hash).min(length), 0.0), at(start, 0.0), width)),
            );
        } else {
            marks.lines.push((at(length, 0.0), at(from, 0.0), width));
        }
    };
    if a.kind == ArrowKind::Reaction {
        one(tip, u, length, true);
        return Some(marks);
    }
    let s = head.spacing * 10.0;
    let at = |along: f64, aside: f64| [tip[0] + u[0] * along - u[1] * aside, tip[1] + u[1] * along + u[0] * aside];
    // Without a ratio the tips reach out past the shafts' other ends; with one the shaft back,
    // beside its head, is so many times shorter.
    let (reach, back) = match head.ratio {
        Some(ratio) => (0.0, (length - notch) / ratio + notch),
        None => (s, length + s),
    };
    one(at(-reach, s), u, length + reach, false);
    let end = if head.ratio.is_some() { (length + back) / 2.0 } else { length + s };
    one(at(end, -s), [-u[0], -u[1]], back, false);
    Some(marks)
}
