//! A bond's [`StrokeLook`] as plain geometry: its scene lines and polygons ([`SceneBond`])
//! turned into round-ended, hollow, tapered or hand-drawn ones, still only lines and polygons,
//! so that every backend draws them as it draws any bond.
//!
//! Sizes are in proportion to the line's own width (and, for the hatching, the bond's length),
//! so a look keeps its proportions at any zoom and in the exported pictures. The hand-drawn
//! looks wobble by a pseudo-random sequence of the bond's id, from integer hashing and plain
//! arithmetic only: the same drawing comes out the same on every platform.

use super::scene::{SceneBond, SceneStroke, Wash};
use crate::molecule::StrokeLook;
use egui::{Pos2, Vec2};

/// What a look needs to know of the bond beyond its scene geometry.
pub(crate) struct LookContext {
    /// The bond's id: the seed of its wobble.
    pub bond_id: u32,
    /// Its two atoms' positions (before trimming at their labels).
    pub atoms: [Pos2; 2],
    /// Whether a fountain pen leaves a drop of ink at each atom: a junction of two or more
    /// bonds, without a label.
    pub junctions: [bool; 2],
    /// The unit vector, square to the bond, towards the side its neighbours are on (a ring's
    /// inside): where an engraving's hatching goes.
    pub inside: Vec2,
    /// Whether both its atoms have other bonds: a bond inside a structure rather than one out to
    /// a terminal atom (a methyl, a carbonyl's O). Only these are hatched in an engraving.
    pub inner: bool,
}

/// The sides of the polygon a disc is drawn as.
const DISC_SIDES: usize = 16;

/// Turn `bond`'s lines and polygons into `look`'s.
pub(crate) fn stylize(look: StrokeLook, bond: &mut SceneBond, cx: &LookContext) {
    match look {
        StrokeLook::Plain => {}
        StrokeLook::Round => round(bond),
        StrokeLook::Outline => outline(bond),
        StrokeLook::Ink => ink(bond, cx),
        StrokeLook::Brush => brush(bond),
        StrokeLook::Pencil => pencil(bond, cx),
        StrokeLook::Ballpoint => ballpoint(bond, cx),
        StrokeLook::Chalk => chalk(bond, cx),
        StrokeLook::Engraved => engraved(bond, cx),
    }
}

/// A disc on each end of every line.
fn round(bond: &mut SceneBond) {
    for s in &bond.strokes {
        bond.fills.push(disc(s.a, s.width * 0.5));
        bond.fills.push(disc(s.b, s.width * 0.5));
    }
}

/// How thick a hollow line's edges are, as a part of its width.
const OUTLINE_EDGE: f32 = 0.3;

/// Each line as its two edges, hollow between them and open at its ends (a double stroke); each
/// polygon (a wedge) as its outline.
fn outline(bond: &mut SceneBond) {
    let mut lines = Vec::new();
    for s in &bond.strokes {
        let Some((_, n)) = frame(s.a, s.b) else { continue };
        let t = s.width * OUTLINE_EDGE;
        let side = n * (s.width - t) * 0.5;
        lines.push(SceneStroke { a: s.a + side, b: s.b + side, width: t });
        lines.push(SceneStroke { a: s.a - side, b: s.b - side, width: t });
    }
    let edge = bond.strokes.first().map_or(1.0, |s| s.width * OUTLINE_EDGE);
    for poly in &bond.fills {
        for (i, &a) in poly.iter().enumerate() {
            let b = poly[(i + 1) % poly.len()];
            lines.push(SceneStroke { a, b, width: edge });
        }
    }
    bond.strokes = lines;
    bond.fills.clear();
}

/// How large a fountain pen's drop of ink at a junction is, as a part of the line's width
/// (its radius).
const INK_DROP: f32 = 1.05;

/// Round ends, and a drop of ink at each junction the bond's main line reaches.
fn ink(bond: &mut SceneBond, cx: &LookContext) {
    round(bond);
    let Some(width) = bond.strokes.first().map(|s| s.width) else { return };
    for (atom, junction) in cx.atoms.into_iter().zip(cx.junctions) {
        let reached = bond.strokes.iter().any(|s| s.a.distance(atom) < 1e-3 || s.b.distance(atom) < 1e-3);
        if junction && reached {
            bond.fills.push(disc(atom, width * INK_DROP));
        }
    }
}

/// Each line as a brush stroke: heavier where it starts, a little fuller in the middle and
/// narrower at its round ends. Lines too short for a stroke (a hashed wedge's rungs) stay as they are.
fn brush(bond: &mut SceneBond) {
    const SAMPLES: usize = 12;
    let half = |w: f32, t: f32| w * 0.5 * (0.7 + 0.45 * 4.0 * t * (1.0 - t)) * (1.15 - 0.3 * t);
    let mut keep = Vec::new();
    for s in std::mem::take(&mut bond.strokes) {
        let Some((_, n)) = frame(s.a, s.b) else { continue };
        if s.a.distance(s.b) < 3.0 * s.width {
            keep.push(s);
            continue;
        }
        let ts: Vec<f32> = (0..=SAMPLES).map(|i| i as f32 / SAMPLES as f32).collect();
        let centre: Vec<Pos2> = ts.iter().map(|&t| s.a + (s.b - s.a) * t).collect();
        let halves: Vec<f32> = ts.iter().map(|&t| half(s.width, t)).collect();
        bond.fills.push(ribbon(&centre, &halves, n));
        bond.fills.push(disc(s.a, halves[0]));
        bond.fills.push(disc(s.b, halves[SAMPLES]));
    }
    bond.strokes = keep;
}

/// Each line gone over three times with a pencil, each pass faint, a little off the line and
/// not quite straight, overshooting its ends a little; a wedge shaded in solidly.
fn pencil(bond: &mut SceneBond, cx: &LookContext) {
    let mut noise = Noise::new(cx.bond_id, 1);
    for s in std::mem::take(&mut bond.strokes) {
        let w = s.width;
        for _ in 0..3 {
            let pass = Pass {
                wobble: 0.35 * w,
                shift: 0.3 * w * noise.next(),
                overshoot: [w * (0.3 + 0.4 * noise.next()), w * (0.3 + 0.4 * noise.next())],
                half: 0.42 * w * (1.0 + 0.15 * noise.next()),
                opacity: 120,
            };
            pass.draw(&s, &mut noise, &mut bond.washes);
        }
    }
    shade_fills(bond, 200);
}

/// Each line drawn once with a ballpoint: thin and not quite straight.
fn ballpoint(bond: &mut SceneBond, cx: &LookContext) {
    let mut noise = Noise::new(cx.bond_id, 2);
    for s in std::mem::take(&mut bond.strokes) {
        let w = s.width;
        let pass = Pass {
            wobble: 0.22 * w,
            shift: 0.0,
            overshoot: [0.15 * w * noise.next(), 0.15 * w * noise.next()],
            half: 0.45 * w,
            opacity: 235,
        };
        pass.draw(&s, &mut noise, &mut bond.washes);
    }
    shade_fills(bond, 235);
}

/// Each line in chalk: gone over three times in rough pieces of uneven strength, with small
/// gaps between them where the chalk skipped; a wedge shaded in unevenly.
fn chalk(bond: &mut SceneBond, cx: &LookContext) {
    let mut noise = Noise::new(cx.bond_id, 3);
    for s in std::mem::take(&mut bond.strokes) {
        let w = s.width;
        let length = s.a.distance(s.b);
        if length < 1e-3 {
            continue;
        }
        for (strength, thickness) in [(1.0, 0.42), (0.8, 0.34), (0.6, 0.3)] {
            let mut at = w * 0.6 * noise.unit();
            while at < length {
                let piece = w * (4.0 + 6.0 * noise.unit());
                let end = (at + piece).min(length);
                let part = SceneStroke {
                    a: s.a + (s.b - s.a) * (at / length),
                    b: s.a + (s.b - s.a) * (end / length),
                    width: w,
                };
                let opacity = strength * (140.0 + 90.0 * noise.unit());
                let pass = Pass {
                    wobble: 0.3 * w,
                    shift: 0.35 * w * noise.next(),
                    overshoot: [0.0, 0.0],
                    half: thickness * w * (0.8 + 0.4 * noise.unit()),
                    opacity: opacity as u8,
                };
                pass.draw(&part, &mut noise, &mut bond.washes);
                at = end + w * (0.1 + 0.4 * noise.unit());
            }
        }
    }
    shade_fills(bond, 170);
}

/// The line, with fine slanted hatching along the inside of the bond's main line (a ring's
/// inside), away from both its ends. A bond out to a terminal atom is not hatched.
fn engraved(bond: &mut SceneBond, cx: &LookContext) {
    if !cx.inner {
        return;
    }
    let Some(main) = bond.strokes.first().copied() else { return };
    let Some((d, n)) = frame(main.a, main.b) else { return };
    let side = if cx.inside.dot(n) < 0.0 { -n } else { n };
    let length = main.a.distance(main.b);
    let w = main.width;
    let spacing = (1.5 * w).max(length / 22.0);
    let reach = (2.0 * w).max(length * 0.08);
    let mut at = length * 0.18;
    while at <= length * 0.82 {
        let base = main.a + d * at + side * (w * 0.5);
        let tip = base + side * reach - d * (reach * 0.55);
        bond.strokes.push(SceneStroke { a: base, b: tip, width: w * 0.4 });
        at += spacing;
    }
}

/// One pass of a hand-drawn line over a scene line: a ribbon `half` wide each side of a centre
/// line that wobbles by up to `wobble` square to the line, is moved `shift` off it, and runs
/// `overshoot` past each end (a negative one stops short).
struct Pass {
    wobble: f32,
    shift: f32,
    overshoot: [f32; 2],
    half: f32,
    opacity: u8,
}

impl Pass {
    fn draw(&self, s: &SceneStroke, noise: &mut Noise, washes: &mut Vec<Wash>) {
        let Some((d, n)) = frame(s.a, s.b) else { return };
        let a = s.a - d * self.overshoot[0];
        let b = s.b + d * self.overshoot[1];
        let length = a.distance(b);
        if length <= 0.0 {
            return;
        }
        // The wobble's knots, about every six line widths, eased between.
        let knots = ((length / (6.0 * s.width)).ceil() as usize).clamp(2, 8);
        let offsets: Vec<f32> = (0..=knots).map(|_| self.wobble * noise.next()).collect();
        let samples = (knots * 4).min(32);
        let centre: Vec<Pos2> = (0..=samples)
            .map(|i| {
                let t = i as f32 / samples as f32;
                let k = t * knots as f32;
                let j = (k as usize).min(knots - 1);
                let f = k - j as f32;
                let ease = f * f * (3.0 - 2.0 * f);
                let off = offsets[j] + (offsets[j + 1] - offsets[j]) * ease;
                a + (b - a) * t + n * (off + self.shift)
            })
            .collect();
        let halves = vec![self.half; centre.len()];
        washes.push(Wash { points: ribbon(&centre, &halves, n), opacity: self.opacity });
    }
}

/// The bond's polygons (a wedge) as washes of `opacity`, as a hand-drawn line shades them.
fn shade_fills(bond: &mut SceneBond, opacity: u8) {
    for points in std::mem::take(&mut bond.fills) {
        bond.washes.push(Wash { points, opacity });
    }
}

/// The unit direction from `a` to `b` and the unit normal to its left; `None` for a line of no
/// length.
fn frame(a: Pos2, b: Pos2) -> Option<(Vec2, Vec2)> {
    let v = b - a;
    let len = v.length();
    (len > 1e-6).then(|| {
        let d = v / len;
        (d, Vec2::new(-d.y, d.x))
    })
}

/// The polygon `halves[i]` either side of each `centre[i]`, square to `n`: one side forward,
/// the other back.
fn ribbon(centre: &[Pos2], halves: &[f32], n: Vec2) -> Vec<Pos2> {
    let left = centre.iter().zip(halves).map(|(c, h)| *c + n * *h);
    let right = centre.iter().zip(halves).rev().map(|(c, h)| *c - n * *h);
    left.chain(right).collect()
}

/// A disc of radius `r` about `c`, as a polygon.
pub(crate) fn disc(c: Pos2, r: f32) -> Vec<Pos2> {
    (0..DISC_SIDES)
        .map(|k| {
            let a = k as f32 * std::f32::consts::TAU / DISC_SIDES as f32;
            c + r * Vec2::new(a.cos(), a.sin())
        })
        .collect()
}

/// A pseudo-random sequence for one bond and one look (SplitMix64): the same numbers for the
/// same bond on every platform, as it is integer arithmetic.
struct Noise(u64);

impl Noise {
    fn new(bond_id: u32, look: u64) -> Self {
        Noise((u64::from(bond_id) << 8) ^ look.wrapping_mul(0x9E37_79B9_7F4A_7C15))
    }

    fn bits(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// The next number in `[0, 1)`.
    fn unit(&mut self) -> f32 {
        (self.bits() >> 40) as f32 / (1u64 << 24) as f32
    }

    /// The next number in `[-1, 1)`.
    fn next(&mut self) -> f32 {
        self.unit() * 2.0 - 1.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(width: f32) -> SceneBond {
        SceneBond {
            bond_id: 7,
            strokes: vec![SceneStroke { a: Pos2::new(0.0, 0.0), b: Pos2::new(75.0, 0.0), width }],
            fills: Vec::new(),
            washes: Vec::new(),
            color: None,
        }
    }

    fn cx(junctions: [bool; 2]) -> LookContext {
        LookContext {
            bond_id: 7,
            atoms: [Pos2::new(0.0, 0.0), Pos2::new(75.0, 0.0)],
            junctions,
            inside: Vec2::new(0.0, 1.0),
            inner: true,
        }
    }

    fn styled(look: StrokeLook, junctions: [bool; 2]) -> SceneBond {
        let mut b = line(3.0);
        stylize(look, &mut b, &cx(junctions));
        b
    }

    /// Every point the bond draws.
    fn points(b: &SceneBond) -> Vec<Pos2> {
        let strokes = b.strokes.iter().flat_map(|s| [s.a, s.b]);
        let fills = b.fills.iter().flatten().copied();
        let washes = b.washes.iter().flat_map(|w| w.points.iter().copied());
        strokes.chain(fills).chain(washes).collect()
    }

    #[test]
    fn plain_changes_nothing() {
        let b = styled(StrokeLook::Plain, [true, true]);
        assert_eq!(b.strokes, line(3.0).strokes);
        assert!(b.fills.is_empty() && b.washes.is_empty());
    }

    #[test]
    fn round_puts_a_disc_as_wide_as_the_line_on_each_end() {
        let b = styled(StrokeLook::Round, [false, false]);
        assert_eq!(b.strokes, line(3.0).strokes);
        assert_eq!(b.fills.len(), 2);
        for (disc, end) in b.fills.iter().zip([Pos2::new(0.0, 0.0), Pos2::new(75.0, 0.0)]) {
            assert!(disc.iter().all(|p| (p.distance(end) - 1.5).abs() < 1e-4));
        }
    }

    #[test]
    fn an_outline_is_the_lines_two_edges() {
        let b = styled(StrokeLook::Outline, [false, false]);
        let t = 3.0 * OUTLINE_EDGE;
        assert_eq!(b.strokes.len(), 2);
        // The two edges run the line's length on its two sides, their outer edge on the line's.
        for (s, y) in b.strokes[..2].iter().zip([1.5 - t / 2.0, -(1.5 - t / 2.0)]) {
            assert!((s.a.y - y).abs() < 1e-5 && (s.b.y - y).abs() < 1e-5, "{s:?}");
            assert_eq!((s.a.x, s.b.x), (0.0, 75.0));
            assert!((s.width - t).abs() < 1e-6);
        }
        assert!(b.fills.is_empty() && b.washes.is_empty(), "hollow: nothing filled");
    }

    #[test]
    fn a_wedge_in_outline_is_its_edges() {
        let mut b = line(3.0);
        b.strokes.clear();
        b.fills.push(vec![Pos2::new(0.0, 0.0), Pos2::new(75.0, 4.0), Pos2::new(75.0, -4.0)]);
        stylize(StrokeLook::Outline, &mut b, &cx([false, false]));
        assert!(b.fills.is_empty());
        assert_eq!(b.strokes.len(), 3);
    }

    #[test]
    fn ink_drops_only_at_junctions_the_line_reaches() {
        let drops = |b: &SceneBond| b.fills.iter().filter(|f| f[0].distance(f[8]) > 3.5).count();
        assert_eq!(drops(&styled(StrokeLook::Ink, [true, false])), 1);
        assert_eq!(drops(&styled(StrokeLook::Ink, [true, true])), 2);
        assert_eq!(drops(&styled(StrokeLook::Ink, [false, false])), 0);
        // A line trimmed at a label reaches no atom.
        let mut trimmed = line(3.0);
        trimmed.strokes[0].a = Pos2::new(10.0, 0.0);
        stylize(StrokeLook::Ink, &mut trimmed, &cx([true, false]));
        assert_eq!(drops(&trimmed), 0);
    }

    #[test]
    fn a_brush_stroke_swells_in_the_middle_and_starts_heavier_than_it_ends() {
        let b = styled(StrokeLook::Brush, [false, false]);
        assert!(b.strokes.is_empty());
        let body = &b.fills[0];
        let half = |x: f32| body.iter().filter(|p| (p.x - x).abs() < 1e-3).map(|p| p.y.abs()).fold(0.0_f32, f32::max);
        assert!(half(37.5) > 1.5 * 1.05, "the middle is wider than the line: {}", half(37.5));
        assert!(half(0.0) > half(75.0), "{} {}", half(0.0), half(75.0));
        assert!(half(0.0) < half(37.5));
    }

    #[test]
    fn hand_drawn_lines_stay_near_the_line_and_are_the_same_every_time() {
        for look in [StrokeLook::Pencil, StrokeLook::Ballpoint, StrokeLook::Chalk] {
            let b = styled(look, [false, false]);
            assert!(b.strokes.is_empty() && !b.washes.is_empty(), "{look:?}");
            for p in points(&b) {
                assert!(p.y.abs() < 3.0 * 1.5, "{look:?} strays to {p:?}");
                assert!(p.x > -4.0 && p.x < 79.0, "{look:?} overshoots to {p:?}");
            }
            assert!(b.washes.iter().all(|w| w.opacity > 0));
            let again = styled(look, [false, false]);
            for (p, q) in points(&b).iter().zip(points(&again)) {
                assert!(p.distance(q) < 1e-6);
            }
            // Not a straight ribbon: it wobbles.
            let ribbon = &b.washes[0].points;
            let left = &ribbon[..ribbon.len() / 2];
            assert!(left.iter().any(|p| (p.y - left[0].y).abs() > 0.05), "{look:?} is straight");
        }
        // Another bond wobbles another way.
        let mut other = line(3.0);
        other.bond_id = 8;
        let mut c = cx([false, false]);
        c.bond_id = 8;
        stylize(StrokeLook::Pencil, &mut other, &c);
        let first = styled(StrokeLook::Pencil, [false, false]);
        assert!(points(&other).iter().zip(points(&first)).any(|(p, q)| p.distance(q) > 0.05));
    }

    #[test]
    fn a_pencil_goes_over_each_line_three_times_and_chalk_breaks_it() {
        assert_eq!(styled(StrokeLook::Pencil, [false, false]).washes.len(), 3);
        assert_eq!(styled(StrokeLook::Ballpoint, [false, false]).washes.len(), 1);
        assert!(styled(StrokeLook::Chalk, [false, false]).washes.len() > 9);
    }

    #[test]
    fn engraving_hatches_the_inside_away_from_the_ends() {
        let b = styled(StrokeLook::Engraved, [false, false]);
        assert_eq!(b.strokes[0], line(3.0).strokes[0]);
        let hatches = &b.strokes[1..];
        assert!(hatches.len() >= 5, "{}", hatches.len());
        for h in hatches {
            assert!(h.a.y > 0.0 && h.b.y > h.a.y, "on the inside (+y): {h:?}");
            assert!(h.a.x > 75.0 * 0.15 && h.a.x < 75.0 * 0.85);
        }
        let mut c = cx([false, false]);
        c.inside = Vec2::new(0.0, -1.0);
        let mut b = line(3.0);
        stylize(StrokeLook::Engraved, &mut b, &c);
        assert!(b.strokes[1..].iter().all(|h| h.b.y < 0.0));
        // A bond out to a terminal atom is only its line.
        c.inner = false;
        let mut b = line(3.0);
        stylize(StrokeLook::Engraved, &mut b, &c);
        assert_eq!(b.strokes, line(3.0).strokes);
    }

    #[test]
    fn the_noise_is_spread_over_its_range() {
        let mut n = Noise::new(1, 1);
        let xs: Vec<f32> = (0..1000).map(|_| n.next()).collect();
        assert!(xs.iter().all(|x| (-1.0..1.0).contains(x)));
        let mean = xs.iter().sum::<f32>() / xs.len() as f32;
        assert!(mean.abs() < 0.1, "{mean}");
        assert!(xs.iter().any(|&x| x > 0.9) && xs.iter().any(|&x| x < -0.9));
    }
}
