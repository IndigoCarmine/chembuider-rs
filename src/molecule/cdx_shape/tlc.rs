//! A TLC plate: its border, origin and solvent front, and the spots of its lanes.

use super::super::cdx;
use super::super::cdx_codec::CdxObject;
use super::super::cdx_colors::{self, ColorTable};
use super::{P, PROP_CURVE_TYPE, Part, Path, Pen, Style, add, hidden, len, point_2d, sub, unit};

const OBJ_LANE: u16 = 0x801E;
const OBJ_SPOT: u16 = 0x801F;
const PROP_CORNERS: [u16; 4] = [0x0209, 0x020A, 0x020B, 0x020C];
const PROP_TRANSPARENT: u16 = 0x0012;
const PROP_WIDTH: u16 = 0x0812;
const PROP_HEIGHT: u16 = 0x0813;
const PROP_ORIGIN: u16 = 0x0AA0;
const PROP_FRONT: u16 = 0x0AA1;
const PROP_SHOW_ORIGIN: u16 = 0x0AA2;
const PROP_SHOW_FRONT: u16 = 0x0AA3;
const PROP_SHOW_BORDERS: u16 = 0x0AA4;
const PROP_SHOW_TICKS: u16 = 0x0AA5;
const PROP_RF: u16 = 0x0AB0;
const PROP_TAIL: u16 = 0x0AB1;
const PROP_SHOW_RF: u16 = 0x0AB2;
/// Text beside a spot, in points.
const RF_SIZE: f64 = 7.5;
/// Left free at each side of the lanes, in points.
const SIDE: f64 = 5.0;

fn number(obj: &CdxObject, tag: u16) -> Option<f64> {
    obj.prop(tag).and_then(|v| <[u8; 8]>::try_from(v).ok()).map(f64::from_le_bytes).filter(|v| v.is_finite())
}

pub(super) fn parts(pen: &Pen, colors: &ColorTable) -> Option<Vec<Part>> {
    let plate = pen.obj;
    let [tl, tr, br, bl] = PROP_CORNERS.map(|tag| point_2d(plate, tag));
    let (tl, tr, br, bl) = (tl?, tr?, br?, bl?);
    // `x` across from the left, `y` up from the bottom, as parts of the plate.
    let at = |x: f64, y: f64| -> P {
        let (bottom, top) = (add(bl, sub(br, bl), x), add(tl, sub(tr, tl), x));
        add(bottom, sub(top, bottom), y)
    };
    let height = len(sub(tl, bl));
    let (across, up) = (unit(sub(br, bl))?, unit(sub(tl, bl))?);
    let origin = number(plate, PROP_ORIGIN).unwrap_or(0.0);
    let front = 1.0 - number(plate, PROP_FRONT).unwrap_or(0.0);
    let shown = |tag| cdx::is_set(plate, tag);
    let line = |a: P, b: P, dashed: bool| pen.stroke(Path::line(&[a, b], false), false, dashed);
    let mut parts = Vec::new();
    if shown(PROP_SHOW_BORDERS) {
        let border = Path::line(&[tl, tr, br, bl], true);
        // White under its spots, unless it says it is transparent (that guessed).
        if !shown(PROP_TRANSPARENT) {
            parts.push(Part::Fill { path: border.clone(), color: [255; 4] });
        }
        parts.push(pen.stroke(border, false, false));
    }
    for (tag, y) in [(PROP_SHOW_ORIGIN, origin), (PROP_SHOW_FRONT, front)] {
        if shown(tag) {
            parts.push(line(at(0.0, y), at(1.0, y), true));
        }
    }
    if shown(PROP_SHOW_TICKS) {
        // Ten parts from origin to front, every other tick shorter.
        let long = 0.75 + 0.025 * (front - origin) * height;
        for k in 0..=10 {
            let y = origin + (front - origin) * f64::from(k) / 10.0;
            let long = if k % 2 == 0 { long } else { 0.6 * long };
            for (x, long) in [(0.0, long), (1.0, -long)] {
                let p = at(x, y);
                parts.push(line(p, add(p, across, long), false));
            }
        }
    }
    let lanes: Vec<&CdxObject> = plate.children.iter().filter(|c| c.tag == OBJ_LANE).collect();
    for (k, lane) in lanes.iter().enumerate().filter(|(_, l)| !hidden(l)) {
        let colors = &colors.inside(plate).inside(lane);
        let wide = len(sub(br, bl));
        let x = (SIDE + (wide - 2.0 * SIDE) * (k as f64 + 0.5) / lanes.len() as f64) / wide;
        // Where its spot was put on.
        let start = at(x, origin);
        let mark = 3.0 * pen.widths.line;
        parts.push(line(add(start, up, mark), add(start, up, -mark), false));
        for spot in lane.children.iter().filter(|c| c.tag == OBJ_SPOT && !hidden(c)) {
            let c = at(x, origin + (front - origin) * number(spot, PROP_RF).unwrap_or(0.0));
            let length = |tag| spot.prop_int(tag).map_or(0.0, |v| f64::from(v) / super::cdx::PT);
            let (w, h) = (length(PROP_WIDTH) / 2.0, length(PROP_HEIGHT) / 2.0);
            if w <= 0.0 || h <= 0.0 {
                continue;
            }
            let [r, g, b, _] = cdx_colors::foreground(spot, colors).unwrap_or(super::BLACK);
            let pen = Pen { obj: spot, widths: pen.widths.inside(spot), color: [r, g, b, cdx_colors::alpha(spot)] };
            let t = spot.prop_int(PROP_CURVE_TYPE).unwrap_or(0);
            let has = |bit: i32| t & bit != 0;
            // Its line lies round the spot. ChemDraw shades none.
            let bold = has(4) && !has(0x80);
            let grow = pen.width(bold) / 2.0;
            let (w, h) = (w + grow, h + grow);
            let mut path = Path::ellipse(c, across.map(|v| v * w), up.map(|v| -v * h));
            // The lower half reaches down by the tail.
            let tail = length(PROP_TAIL).max(0.0);
            path.pieces[0][1] = add(path.pieces[0][1], up, -tail);
            path.pieces[0][2] = add(path.pieces[0][2], up, -tail);
            path.pieces[1][0] = add(path.pieces[1][0], up, -tail);
            let mut spot_parts = pen.closed(path, Style { dashed: has(2), filled: has(0x80), ..Style::default() });
            if let (true, Some(Part::Stroke { width, .. })) = (bold, spot_parts.last_mut()) {
                *width = pen.widths.bold.min(w / 2.0);
            }
            parts.extend(spot_parts);
            if cdx::is_set(spot, PROP_SHOW_RF) {
                // To its upper right: R, a lower f, and the number.
                let at = |x: f64, y: f64| add(add(c, across, w + x), up, h - y);
                let f = 0.75 * RF_SIZE;
                let number = format!("= {:.2}", number(spot, PROP_RF).unwrap_or(0.0));
                // The widths of their letters in Arial.
                for (at, long, text, size) in [
                    (at(0.0, 0.0), 0.722 * RF_SIZE, "R".to_owned(), RF_SIZE),
                    (at(0.722 * RF_SIZE, 1.65), 0.278 * f, "f".to_owned(), f),
                    (at(1.209 * RF_SIZE, 0.0), 2.808 * RF_SIZE, number, RF_SIZE),
                ] {
                    parts.push(Part::Text { at, long, text, size, color: pen.color });
                }
            }
        }
    }
    Some(parts)
}
