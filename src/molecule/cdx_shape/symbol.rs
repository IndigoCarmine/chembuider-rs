//! ChemDraw's chemical symbols: marks about a point, their size the distance to a second one,
//! drawn a fifth thinner than lines and longer by half a line's width at each end.

use super::{P, PROP_SYMBOL_TYPE, Part, Path, Pen, add, ends, len, sub, unit};

/// The symbol types that are a word in a frame.
pub(super) const WORDS: std::ops::RangeInclusive<i32> = 10..=12;
/// The size of a symbol that does not say.
const DEFAULT_SIZE: f64 = 10.0;
/// The larger dot's radius, and how far a lone pair's bar passes its points.
const DOT: f64 = 2.0 / 9.0;

pub(super) fn parts(pen: &Pen) -> Option<Vec<Part>> {
    let [c, second] = ends(pen.obj)?;
    let d = sub(second, c);
    let (size, second) = if len(d) > 0.5 { (len(d), second) } else { (DEFAULT_SIZE, [c[0], c[1] + DEFAULT_SIZE]) };
    let line = pen.widths.line;
    // ChemDraw's pens are whole twentieths of a point.
    let thin = (0.8 * line * 20.0).round().max(1.0) / 20.0;
    let stroke = |path: Path| Part::Stroke { path, width: thin, dash: None, color: pen.color };
    let across = |[x, y]: P, half: f64| {
        let half = half * size + line / 2.0;
        stroke(Path::line(&[[x - half, y], [x + half, y]], false))
    };
    let upright = |[x, y]: P, half: f64| {
        let half = half * size + line / 2.0;
        stroke(Path::line(&[[x, y - half], [x, y + half]], false))
    };
    let dot = |p: P, r: f64| Part::Fill { path: Path::circle(p, r * size), color: pen.color };
    let circle = || stroke(Path::circle(c, 2.0 * DOT * size + thin / 2.0));
    let above = |y: f64| [c[0], c[1] + y * size];
    Some(match pen.obj.prop_int(PROP_SYMBOL_TYPE).unwrap_or(0) {
        0 => vec![dot(c, DOT), dot(second, DOT)],
        1 => vec![dot(c, DOT / 2.0)],
        2 => vec![dot(c, DOT), across(second, 2.0 * DOT), upright(second, 2.0 * DOT)],
        3 => vec![dot(c, DOT), across(second, 2.0 * DOT)],
        4 => vec![circle(), across(c, DOT), upright(c, DOT)],
        5 => vec![circle(), across(c, DOT)],
        6 => vec![upright(c, 0.4), across(above(-0.2), 0.2)],
        7 => vec![upright(c, 0.4), across(above(-0.2), 0.2), across(above(0.2), 0.2)],
        8 => vec![across(c, DOT), upright(c, DOT)],
        9 => vec![across(c, DOT)],
        // Its letters' width in Arial.
        10 => word(pen, c, size, "Rac", 1.778),
        11 => word(pen, c, size, "Abs", 1.723),
        12 => word(pen, c, size, "Rel", 1.5),
        13 => {
            let u = unit(sub(second, c))?;
            vec![stroke(Path::line(&[add(c, u, -DOT * size), add(second, u, DOT * size)], false))]
        }
        _ => return None,
    })
}

/// A word in a rounded box, in the document's caption size whatever the symbol's.
fn word(pen: &Pen, c: P, size: f64, text: &str, long: f64) -> Vec<Part> {
    let font = pen.widths.caption;
    let long = long * font;
    let (half, top, bottom) = (long / 2.0 + size / 4.0, -0.575 * font - size / 4.0, 0.32 * font + size / 4.0);
    let middle = [c[0], c[1] + (top + bottom) / 2.0];
    let frame = Path::rectangle(middle, [half, 0.0], [0.0, (bottom - top) / 2.0], 4.0 * pen.widths.line);
    let at = [c[0] - long / 2.0, c[1] + 0.32 * font];
    vec![pen.stroke(frame, false, false), Part::Text { at, long, text: text.to_owned(), size: font, color: pen.color }]
}
