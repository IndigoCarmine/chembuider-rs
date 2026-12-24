//! ChemDraw's orbitals, about a centre and as far as a second point; what has no colour is white.

use super::{Outline, P, PROP_ORBITAL_TYPE, Part, Path, Pen, Style, add, axes, ends, left_of, len, sub};

const WHITE: [u8; 4] = [255; 4];

/// One half of a lobe's outline, from its inner end (0, 0) to its outer (0, 1): for each piece
/// two control points and its end, (aside, out).
type Half = [[P; 3]; 3];

const LOBE: Half = [
    [[0.156_25, 0.0], [0.291_25, 0.51], [0.291_25, 0.6675]],
    [[0.291_25, 0.86], [0.25, 1.0], [0.0, 1.0]],
    [[0.0, 1.0]; 3],
];
/// The wider one of dxy, pointed at the centre.
const WIDE: Half =
    [[[0.0, 0.0], [0.352, 0.3575], [0.352, 0.6675]], [[0.352, 0.86], [0.25, 1.0], [0.0, 1.0]], [[0.0, 1.0]; 3]];
/// Half of the ring of dz2, from its lower middle to its upper, which passes behind a lobe.
const RING: [[P; 3]; 4] = [
    [[0.1433, -0.1375], [0.4454, -0.0992], [0.4454, 0.0]],
    [[0.4454, 0.0792], [0.2213, 0.1221], [0.1404, 0.1267]],
    [[0.1067, 0.0792], [0.07, 0.0], [0.0, 0.0]],
    [[0.0, 0.0]; 3],
];

/// The outline whose half is `half` from `start`, `out` and `aside` being 1 long; it is the same
/// on the other side.
fn both_sides(start: P, half: &[[P; 3]], c: P, out: P, aside: P) -> Path {
    let at = |[x, y]: P| add(add(c, aside, x), out, y);
    let other = |[x, y]: P| at([-x, y]);
    let half: Vec<&[P; 3]> = half.iter().take_while(|p| p[0] != p[2] || p[1] != p[2]).collect();
    let mut pieces: Vec<[P; 3]> = half.iter().map(|p| p.map(at)).collect();
    for (k, [a, b, _]) in half.iter().enumerate().rev() {
        let to = if k == 0 { start } else { half[k - 1][2] };
        pieces.push([other(*b), other(*a), other(to)]);
    }
    Path { start: at(start), pieces, closed: true }
}

pub(super) fn parts(pen: &Pen) -> Option<Vec<Part>> {
    let t = pen.obj.prop_int(PROP_ORBITAL_TYPE).unwrap_or(0);
    // ChemDraw makes a hybrid of a shaded p orbital.
    let t = if t == 0x103 { 5 } else { t };
    let (kind, filled) = (t & 0xFF, t & 0x200 != 0);
    let [end, c] = ends(pen.obj)?;
    let u = sub(end, c);
    if len(u) < 1e-3 {
        return None;
    }
    // Those with parts are shaded when they are not filled; which part has the colour is in
    // their names.
    let shaded = t & 0x100 != 0 || (3..=8).contains(&kind) && !filled;
    let drawn = |path: Path, coloured: bool, kind: Outline| {
        if coloured && (shaded || filled) {
            return pen.closed(path, Style { shaded, filled, kind, ..Style::default() });
        }
        vec![Part::Fill { path: path.clone(), color: WHITE }, pen.stroke(path, false, false)]
    };
    let lobe = |half: &Half, out: P| both_sides([0.0, 0.0], half, c, out, left_of(out));
    let times = |v: P, k: f64| v.map(|x| x * k);
    let back = times(u, -1.0);
    let mut out = Vec::new();
    match kind {
        0 | 1 => {
            let [c, u, v] = match axes(pen) {
                Some(axes) => axes,
                // An oval that names no width.
                None => [c, u, times(left_of(u), 0.4)],
            };
            let path = if kind == 0 { Path::circle(c, len(u)) } else { Path::ellipse(c, u, v) };
            let v = if kind == 0 { left_of(u) } else { v };
            out.extend(drawn(path, true, Outline::of_ellipse(u, v)));
        }
        2 => out.extend(drawn(lobe(&LOBE, u), true, Outline::Path)),
        3 => {
            out.extend(drawn(lobe(&LOBE, u), true, Outline::Path));
            out.extend(drawn(lobe(&LOBE, back), false, Outline::Path));
        }
        4 | 5 => {
            // The small lobe has the colour in the plus one, the large in the minus.
            out.extend(drawn(lobe(&LOBE, times(back, 0.4)), kind == 4, Outline::Path));
            out.extend(drawn(lobe(&LOBE, u), kind == 5, Outline::Path));
        }
        6 | 7 => {
            // The ring has the colour in the plus one, the lobes in the minus.
            out.extend(drawn(lobe(&LOBE, u), kind == 7, Outline::Path));
            out.extend(drawn(lobe(&LOBE, back), kind == 7, Outline::Path));
            out.extend(drawn(both_sides([0.0, -0.1375], &RING, c, u, left_of(u)), kind == 6, Outline::Path));
        }
        8 => {
            let across = left_of(u);
            for (out_to, coloured) in [(u, true), (back, true), (across, false), (times(across, -1.0), false)] {
                out.extend(drawn(lobe(&WIDE, out_to), coloured, Outline::Path));
            }
        }
        _ => return None,
    }
    Some(out)
}
