//! Orbitals, about a centre and as far as a second point: rounded drops with a soft light on
//! them, the two phases in two colours. The document names one colour, that of the part its
//! orbital type colours; the other phase has blue's or red's counterpart ([`other_phase`]).

use super::{P, PROP_ORBITAL_TYPE, Part, Path, Pen, WHITE, add, axes, blend, ends, left_of, len, sub};

/// One half of a lobe's outline, from its inner end (0, 0) to its outer (0, 1): for each piece
/// two control points and its end, (aside, out).
type Half = [[P; 3]; 2];

const LOBE: Half = [[[0.14, 0.21], [0.291_25, 0.437], [0.291_25, 0.70]], [[0.291_25, 0.866], [0.161, 1.0], [0.0, 1.0]]];
/// The wider one of dxy, whose four just meet at the centre.
const WIDE: Half = [[[0.16, 0.19], [0.352, 0.418], [0.352, 0.65]], [[0.352, 0.843], [0.194, 1.0], [0.0, 1.0]]];
/// Half the width and height of the ring of dz2.
const RING: P = [0.4454, 0.132];
/// The outline's width, in line widths.
const LINE: f64 = 5.0 / 6.0;

const BLUE: [u8; 3] = [30, 80, 200];
const RED: [u8; 3] = [215, 55, 50];

/// The colour of the phase opposite to `color`'s: red for the blues, blue for every other
/// colour. A grey has none, its other phase stays white.
fn other_phase([r, g, b, a]: [u8; 4]) -> Option<[u8; 4]> {
    let (most, least) = (r.max(g).max(b), r.min(g).min(b));
    if most - least < 40 {
        return None;
    }
    let [r, g, b] = if b == most && b > r { RED } else { BLUE };
    Some([r, g, b, a])
}

/// What a part of an orbital is filled with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// The document's colour.
    Own,
    Other,
    /// White: an orbital of one part without a phase.
    Empty,
}

/// The outline whose half is `half`, `out` and `aside` being 1 long; it is the same on the
/// other side.
fn both_sides(half: &Half, c: P, out: P, aside: P) -> Path {
    let at = |[x, y]: P| add(add(c, aside, x), out, y);
    let other = |[x, y]: P| at([-x, y]);
    let [[a, b, wide], [d, e, tip]] = *half;
    let pieces = vec![
        [a, b, wide].map(at),
        [d, e, tip].map(at),
        [other(e), other(d), other(wide)],
        [other(b), other(a), at([0.0, 0.0])],
    ];
    Path { start: at([0.0, 0.0]), pieces, closed: true }
}

/// A part of an orbital: its inside, then its line.
fn part(pen: &Pen, path: Path, phase: Phase, filled: bool, round: bool) -> [Part; 2] {
    let color = match phase {
        Phase::Other => other_phase(pen.color),
        _ => Some(pen.color),
    };
    let empty = phase == Phase::Empty || color.is_none();
    let color = color.unwrap_or(pen.color);
    let pen = Pen { obj: pen.obj, widths: pen.widths, color };
    let tint = |k: f64| blend(color, WHITE, k);
    let inside = match pen.faded() {
        Some(color) if !filled && !empty => Part::Fill { path: path.clone(), color },
        _ => {
            let [light, middle, edge] = match (empty, filled) {
                (true, _) => [WHITE, WHITE, tint(0.16)],
                (_, true) => [tint(0.45), tint(0.8), color],
                (_, false) => [tint(0.14), tint(0.42), tint(0.8)],
            };
            // White hides what is behind it, whatever the orbital's own opacity.
            let edge = if empty { [edge[0], edge[1], edge[2], 255] } else { edge };
            Part::Tint { path: path.clone(), light, middle, edge, round }
        }
    };
    let line = Part::Stroke { path, width: LINE * pen.widths.line, dash: None, color };
    [inside, line]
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
    // One of a single part has its colour when it is shaded or filled; which part of the others
    // has it is in their names.
    let single = if filled || t & 0x100 != 0 { Phase::Own } else { Phase::Empty };
    let own = |yes: bool| if yes { Phase::Own } else { Phase::Other };
    let times = |v: P, k: f64| v.map(|x| x * k);
    let back = times(u, -1.0);
    let lobe = |half: &Half, out: P, phase| part(pen, both_sides(half, c, out, left_of(out)), phase, filled, false);
    let parts = match kind {
        0 => vec![part(pen, Path::circle(c, len(u)), single, filled, true)],
        1 => {
            // An oval that names no width.
            let [c, u, v] = axes(pen).unwrap_or([c, u, times(left_of(u), 0.4)]);
            vec![part(pen, Path::ellipse(c, u, v), single, filled, true)]
        }
        2 => vec![lobe(&LOBE, u, single)],
        3 => vec![lobe(&LOBE, back, Phase::Other), lobe(&LOBE, u, Phase::Own)],
        // The small lobe has the colour in the plus one, the large in the minus.
        4 | 5 => vec![lobe(&LOBE, times(back, 0.4), own(kind == 4)), lobe(&LOBE, u, own(kind == 5))],
        // The ring has the colour in the plus one, the lobes in the minus. It passes before the
        // one lobe and behind the other.
        6 | 7 => {
            let ring = Path::ellipse(c, times(left_of(u), RING[0]), times(u, RING[1]));
            vec![
                lobe(&LOBE, back, own(kind == 7)),
                part(pen, ring, own(kind == 6), filled, true),
                lobe(&LOBE, u, own(kind == 7)),
            ]
        }
        8 => {
            let across = left_of(u);
            [(u, true), (back, true), (across, false), (times(across, -1.0), false)]
                .map(|(out, coloured)| lobe(&WIDE, out, own(coloured)))
                .into()
        }
        _ => return None,
    };
    Some(parts.into_iter().flatten().collect())
}
