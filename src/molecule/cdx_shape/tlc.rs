//! A TLC plate: its border, origin and solvent front, and the spots of its lanes. It is a line
//! drawing with pale spots, or, of [`TlcDesign::Uv`], a green plate with dark ones.

use super::super::cdx;
use super::super::cdx_codec::CdxObject;
use super::super::cdx_colors::{self, ColorTable};
use super::{P, PROP_CURVE_TYPE, Part, Path, Pen, WHITE, add, blend, hidden, len, point_2d, sub, unit};
use crate::config::TlcDesign;

pub(super) const OBJ_LANE: u16 = 0x801E;
pub(super) const OBJ_SPOT: u16 = 0x801F;
pub(super) const PROP_CORNERS: [u16; 4] = [0x0209, 0x020A, 0x020B, 0x020C];
const PROP_TRANSPARENT: u16 = 0x0012;
pub(super) const PROP_WIDTH: u16 = 0x0812;
pub(super) const PROP_HEIGHT: u16 = 0x0813;
pub(super) const PROP_ORIGIN: u16 = 0x0AA0;
pub(super) const PROP_FRONT: u16 = 0x0AA1;
pub(super) const PROP_SHOW_ORIGIN: u16 = 0x0AA2;
pub(super) const PROP_SHOW_FRONT: u16 = 0x0AA3;
pub(super) const PROP_SHOW_BORDERS: u16 = 0x0AA4;
const PROP_SHOW_TICKS: u16 = 0x0AA5;
pub(super) const PROP_RF: u16 = 0x0AB0;
const PROP_TAIL: u16 = 0x0AB1;
const PROP_SHOW_RF: u16 = 0x0AB2;
/// Text beside a spot, in points.
const RF_SIZE: f64 = 7.5;
/// Left free at each side of the lanes, in points.
const SIDE: f64 = 5.0;
/// Of a plate's lines: the origin and front, the side ticks and the line round a spot, in line
/// widths.
const THIN: f64 = 2.0 / 3.0;
const TICK: f64 = 0.5;
const ROUND: f64 = 5.0 / 6.0;
/// How much of its colour a filled spot has inside its line.
const PALE: f64 = 0.36;

/// A plate under UV light: itself, its border, its lines, its ticks, and what is on it.
const GREEN: [u8; 4] = [150, 215, 130, 255];
const GREEN_BORDER: [u8; 4] = [63, 122, 58, 255];
const GREEN_LINE: [u8; 4] = [79, 138, 72, 255];
const GREEN_TICK: [u8; 4] = [106, 165, 98, 255];
const DARK: [u8; 4] = [45, 35, 80, 255];
const DARK_LINE: [u8; 4] = [45, 74, 43, 255];

pub(super) fn number(obj: &CdxObject, tag: u16) -> Option<f64> {
    obj.prop(tag).and_then(|v| <[u8; 8]>::try_from(v).ok()).map(f64::from_le_bytes).filter(|v| v.is_finite())
}

/// The colours of the spots of `plate`, lane by lane, read through `colors`.
pub(super) fn spot_colors(plate: &CdxObject, colors: &ColorTable) -> Vec<[u8; 4]> {
    let colors = colors.inside(plate);
    let lanes = plate.children.iter().filter(|c| c.tag == OBJ_LANE);
    lanes
        .flat_map(|lane| {
            let colors = colors.inside(lane);
            let spots = lane.children.iter().filter(|c| c.tag == OBJ_SPOT);
            spots
                .map(|spot| {
                    let [r, g, b, _] = cdx_colors::foreground(spot, &colors).unwrap_or(super::BLACK);
                    [r, g, b, cdx_colors::alpha(spot)]
                })
                .collect::<Vec<_>>()
        })
        .collect()
}

/// A place on a plate: `x` across from the left and `y` up from the bottom, as parts of it.
fn place([tl, tr, br, bl]: [P; 4], x: f64, y: f64) -> P {
    let (bottom, top) = (add(bl, sub(br, bl), x), add(tl, sub(tr, tl), x));
    add(bottom, sub(top, bottom), y)
}

/// The corners of `plate`: top left, top right, bottom right, bottom left.
pub(super) fn corners(plate: &CdxObject) -> Option<[P; 4]> {
    let [tl, tr, br, bl] = PROP_CORNERS.map(|tag| point_2d(plate, tag));
    Some([tl?, tr?, br?, bl?])
}

/// How far up the origin and the solvent front are, as parts of the plate.
fn run(plate: &CdxObject) -> (f64, f64) {
    (number(plate, PROP_ORIGIN).unwrap_or(0.0), 1.0 - number(plate, PROP_FRONT).unwrap_or(0.0))
}

/// How far across lane `k` of `lanes` is on a plate `wide`.
fn lane_at(wide: f64, k: usize, lanes: usize) -> f64 {
    (SIDE + (wide - 2.0 * SIDE) * (k as f64 + 0.5) / lanes as f64) / wide
}

/// Where a spot of `rf` in lane `k` of `plate` is.
pub(super) fn spot_at(plate: &CdxObject, k: usize, rf: f64) -> Option<P> {
    let c = corners(plate)?;
    let lanes = plate.children.iter().filter(|c| c.tag == OBJ_LANE).count();
    let (origin, front) = run(plate);
    Some(place(c, lane_at(len(sub(c[2], c[3])), k, lanes), origin + (front - origin) * rf))
}

/// The lane of `plate` nearest `p`, and the retention factor there (of 0 to 1).
pub(super) fn lane_near(plate: &CdxObject, p: P) -> Option<(usize, f64)> {
    let lanes = plate.children.iter().filter(|c| c.tag == OBJ_LANE).count();
    let nearest = (0..lanes)
        .filter_map(|k| Some((k, spot_at(plate, k, 0.0)?, spot_at(plate, k, 1.0)?)))
        .map(|(k, from, to)| {
            let (d, way) = (sub(p, from), sub(to, from));
            let rf = (d[0] * way[0] + d[1] * way[1]) / (way[0] * way[0] + way[1] * way[1]).max(1e-9);
            (k, rf.clamp(0.0, 1.0), len(sub(p, add(from, way, rf))))
        })
        .min_by(|a, b| a.2.total_cmp(&b.2))?;
    Some((nearest.0, nearest.1))
}

/// `spots` are the colours of its spots ([`spot_colors`]).
pub(super) fn parts(pen: &Pen, spots: &[[u8; 4]], design: TlcDesign) -> Option<Vec<Part>> {
    let plate = pen.obj;
    let [tl, tr, br, bl] = corners(plate)?;
    let at = |x: f64, y: f64| place([tl, tr, br, bl], x, y);
    let height = len(sub(tl, bl));
    let (across, up) = (unit(sub(br, bl))?, unit(sub(tl, bl))?);
    let (origin, front) = run(plate);
    let shown = |tag| cdx::is_set(plate, tag);
    let uv = design == TlcDesign::Uv;
    let [border_color, line_color, tick_color] =
        if uv { [GREEN_BORDER, GREEN_LINE, GREEN_TICK] } else { [pen.color, pen.color, blend(pen.color, WHITE, 0.5)] };
    let stroke =
        |path: Path, width: f64, color| Part::Stroke { path, width: width * pen.widths.line, dash: None, color };
    let line = |a: P, b: P, width: f64, color| stroke(Path::line(&[a, b], false), width, color);
    let clear = shown(PROP_TRANSPARENT);
    let mut parts = Vec::new();
    let border = Path::line(&[tl, tr, br, bl], true);
    // Its ground under its spots, unless it says it is transparent.
    if !clear && (uv || shown(PROP_SHOW_BORDERS)) {
        parts.push(Part::Fill { path: border.clone(), color: if uv { GREEN } else { WHITE } });
    }
    if shown(PROP_SHOW_BORDERS) {
        parts.push(stroke(border, 1.0, border_color));
    }
    for (tag, y) in [(PROP_SHOW_ORIGIN, origin), (PROP_SHOW_FRONT, front)] {
        if shown(tag) {
            parts.push(line(at(0.0, y), at(1.0, y), THIN, line_color));
        }
    }
    if shown(PROP_SHOW_TICKS) {
        // Ten parts from origin to front, every other tick shorter.
        let long = 0.6 + 0.02 * (front - origin) * height;
        for k in 0..=10 {
            let y = origin + (front - origin) * f64::from(k) / 10.0;
            let long = if k % 2 == 0 { long } else { 0.6 * long };
            for (x, long) in [(0.0, long), (1.0, -long)] {
                let p = at(x, y);
                parts.push(line(p, add(p, across, long), TICK, tick_color));
            }
        }
    }
    let lanes: Vec<&CdxObject> = plate.children.iter().filter(|c| c.tag == OBJ_LANE).collect();
    // The number of the first spot of the lane.
    let mut before = 0;
    for (k, lane) in lanes.iter().enumerate() {
        let own: Vec<&CdxObject> = lane.children.iter().filter(|c| c.tag == OBJ_SPOT).collect();
        let first = before;
        before += own.len();
        if hidden(lane) {
            continue;
        }
        let x = lane_at(len(sub(br, bl)), k, lanes.len());
        // Where its spot was put on.
        let start = at(x, origin);
        let mark = 2.0 * pen.widths.line;
        parts.push(line(add(start, up, mark), add(start, up, -mark), THIN, line_color));
        for (n, spot) in own.into_iter().enumerate().filter(|(_, s)| !hidden(s)) {
            let c = at(x, origin + (front - origin) * number(spot, PROP_RF).unwrap_or(0.0));
            let length = |tag| spot.prop_int(tag).map_or(0.0, |v| f64::from(v) / super::cdx::PT);
            let (w, h) = (length(PROP_WIDTH) / 2.0, length(PROP_HEIGHT) / 2.0);
            if w <= 0.0 || h <= 0.0 {
                continue;
            }
            let color = spots.get(first + n).copied().unwrap_or(super::BLACK);
            let pen = Pen { obj: spot, widths: pen.widths.inside(spot), color };
            let t = spot.prop_int(PROP_CURVE_TYPE).unwrap_or(0);
            let has = |bit: i32| t & bit != 0;
            // Its line lies round the spot.
            let bold = has(4) && !has(0x80);
            let grow = pen.width(bold) / 2.0;
            let (w, h) = (w + grow, h + grow);
            let filled = has(0x80);
            // That of a filled one lies within what it takes.
            let inner = if filled && !uv { ROUND * pen.widths.line / 2.0 } else { 0.0 };
            let (rx, ry) = ((w - inner).max(w / 2.0), (h - inner).max(h / 2.0));
            let mut path = Path::ellipse(c, across.map(|v| v * rx), up.map(|v| -v * ry));
            // The lower half reaches down by the tail, as a drop does.
            let tail = length(PROP_TAIL).max(0.0);
            path.pieces[0][0] = add(path.pieces[0][0], up, -0.45 * tail);
            path.pieces[1][1] = add(path.pieces[1][1], up, -0.45 * tail);
            path.pieces[0][1] = add(path.pieces[0][1], up, -tail);
            path.pieces[0][2] = add(path.pieces[0][2], up, -tail);
            path.pieces[1][0] = add(path.pieces[1][0], up, -tail);
            let color = if uv { DARK_LINE } else { pen.color };
            let inside = if uv && filled && !clear {
                // Its colour is not seen under UV light.
                Some(Part::Spot { path: path.clone(), color: DARK, ground: GREEN })
            } else if filled {
                let color = if uv { DARK } else { blend(pen.color, WHITE, PALE) };
                Some(Part::Fill { path: path.clone(), color })
            } else {
                pen.faded().filter(|_| !uv).map(|color| Part::Fill { path: path.clone(), color })
            };
            parts.extend(inside);
            if !(uv && filled) {
                let width = if bold { pen.widths.bold.min(w / 2.0) } else { ROUND * pen.widths.line };
                parts.push(Part::Stroke { path, width, dash: has(2).then_some(pen.widths.hash), color });
            }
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
                    parts.push(Part::Text { at, long, text, size, color });
                }
            }
        }
    }
    Some(parts)
}
