//! A bond's [`LineStyle`] as plain geometry: its scene lines and polygons ([`SceneBond`])
//! turned into those of the drawing tool, still only lines and polygons, so that every backend
//! draws them as it draws any bond.
//!
//! Each tool is drawn by the method that suits it:
//!
//! | tool | method |
//! |---|---|
//! | ballpoint | a fixed-width stroke |
//! | fountain pen | a slanted nib swept along the line (anisotropic): a parallelogram |
//! | brush pen | a variable-width path, tapering to its free ends |
//! | ink brush (毛筆) | many strands, the outer ones running dry |
//! | pencil | several stochastic paths, each fine and faint |
//! | coloured pencil | layers of strokes cut into cells whose strength is noise |
//! | chalk | particles scattered about the line |
//! | crayon | a broad stroke through a texture mask: cells of it left out |
//! | watercolour | layers of low opacity with noisy edges, pigment pooled at the edge |
//! | oil paint | bristles side by side, each its own shade |
//! | highlighter | a transparent polygon with chisel ends |
//! | ink pen | a variable-width path with noise on its edges |
//!
//! Sizes are in proportion to the line's own width, so a look keeps its proportions at any
//! zoom and in the exported pictures. The randomness is a pseudo-random sequence of the bond's
//! id, from integer hashing and plain arithmetic only: the same drawing comes out the same on
//! every platform.

use super::scene::{SceneBond, SceneStroke, Wash};
use crate::molecule::{LineParams, LineStyle};
use crate::render::texture::{Grain, Texture, UvMap};
use egui::{Pos2, Vec2};

/// What a look needs to know of the bond beyond its scene geometry.
pub(crate) struct LookContext {
    /// The bond's id: the seed of its randomness.
    pub bond_id: u32,
    /// Its two atoms' positions (before trimming at their labels).
    pub atoms: [Pos2; 2],
    /// Whether each atom is a junction of two or more bonds without a label: where a pen leaves
    /// a drop of ink, a brush does not taper and a sketched line runs on a little.
    pub junctions: [bool; 2],
    /// Whether each atom is a bare end: no other bond and no label (a methyl's tip), where a
    /// brush lifts off to a point. An end at a label stops blunt.
    pub tips: [bool; 2],
    /// The unit vector, square to the bond, towards the side its neighbours are on (a ring's
    /// inside): where an engraving's hatching goes.
    pub inside: Vec2,
    /// Whether both its atoms have other bonds: a bond inside a structure rather than one out to
    /// a terminal atom (a methyl, a carbonyl's O). Only these are hatched in an engraving.
    pub inner: bool,
    /// Where the drawing's own origin is on the page: what a paper grain is anchored to, so the
    /// grain stays in its place on the drawing as it pans and runs on from bond to bond.
    pub origin: Pos2,
    /// The bond's tuning of its line style ([`Bond::line_params`](crate::molecule::Bond::line_params)).
    pub params: LineParams,
}

/// The sides of the polygon a disc is drawn as.
const DISC_SIDES: usize = 16;

/// Turn `bond`'s lines and polygons into `look`'s.
pub(crate) fn stylize(look: LineStyle, bond: &mut SceneBond, cx: &LookContext) {
    // Another variation is another sequence for the same bond.
    let mut noise = Noise::new(cx.bond_id, (look as u64 + 1) ^ (u64::from(cx.params.variation) << 16));
    let noise = &mut noise;
    match look {
        LineStyle::Plain => {}
        LineStyle::Round => round(bond),
        LineStyle::Outline => outline(bond),
        LineStyle::Fountain => fountain(bond, cx),
        LineStyle::BrushPen => each_line(bond, cx, noise, brush_pen),
        LineStyle::InkBrush => each_line(bond, cx, noise, ink_brush),
        LineStyle::InkPen => each_line(bond, cx, noise, ink_pen),
        LineStyle::Pencil => each_line(bond, cx, noise, pencil),
        LineStyle::ColoredPencil => each_line(bond, cx, noise, colored_pencil),
        LineStyle::Ballpoint => each_line(bond, cx, noise, ballpoint),
        LineStyle::Chalk => each_line(bond, cx, noise, chalk),
        LineStyle::Crayon => each_line(bond, cx, noise, crayon),
        LineStyle::Watercolor => each_line(bond, cx, noise, watercolor),
        LineStyle::OilPaint => each_line(bond, cx, noise, oil_paint),
        LineStyle::Highlighter => each_line(bond, cx, noise, highlighter),
        LineStyle::Engraved => engraved(bond, cx),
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

/// The fountain pen's nib: a unit vector 40° up from the right (y grows downward), and how long
/// it is, as a part of the line's width.
#[cfg(test)]
const NIB: Vec2 = Vec2::new(0.766_044_4, -0.642_787_6);
const NIB_LENGTH: f32 = 1.7;
/// How large a fountain pen's drop of ink at a junction is (its radius, as a part of the line's
/// width).
const INK_DROP: f32 = 0.75;

/// The nib swept along each line: a parallelogram, broad where the line runs across the nib and
/// fine where it runs along it, over a hairline so no line vanishes; a drop of ink at each
/// junction the line reaches.
fn fountain(bond: &mut SceneBond, cx: &LookContext) {
    let Some(width) = bond.strokes.first().map(|s| s.width) else { return };
    let mut hairlines = Vec::new();
    let angle = cx.params.nib_angle.to_radians();
    let nib = Vec2::new(angle.cos(), -angle.sin());
    for s in std::mem::take(&mut bond.strokes) {
        let h = nib * (NIB_LENGTH * cx.params.contrast.max(0.0) * s.width * 0.5);
        bond.fills.push(vec![s.a - h, s.a + h, s.b + h, s.b - h]);
        hairlines.push(SceneStroke { width: s.width * 0.3, ..s });
    }
    for (atom, junction) in cx.atoms.into_iter().zip(cx.junctions) {
        let reached = hairlines.iter().any(|s| s.a.distance(atom) < 1e-3 || s.b.distance(atom) < 1e-3);
        if junction && reached {
            bond.fills.push(disc(atom, width * INK_DROP));
        }
    }
    bond.strokes = hairlines;
}

/// One of the bond's lines as a tool draws it, with what it knows of its ends.
struct Line {
    a: Pos2,
    b: Pos2,
    /// The unit direction from `a` to `b`, and the unit normal to its left.
    d: Vec2,
    n: Vec2,
    len: f32,
    /// The line's width.
    w: f32,
    /// Whether each end is at a junction ([`LookContext::junctions`]) the line reaches.
    junction: [bool; 2],
    /// Whether each end is at a bare end ([`LookContext::tips`]) the line reaches.
    tip: [bool; 2],
}

impl Line {
    fn of(s: &SceneStroke, cx: &LookContext) -> Option<Line> {
        let (d, n) = frame(s.a, s.b)?;
        let at = |p: Pos2, kind: [bool; 2]| cx.atoms.iter().zip(kind).any(|(q, k)| k && q.distance(p) < 1e-3);
        Some(Line {
            a: s.a,
            b: s.b,
            d,
            n,
            len: s.a.distance(s.b),
            w: s.width,
            junction: [at(s.a, cx.junctions), at(s.b, cx.junctions)],
            tip: [at(s.a, cx.tips), at(s.b, cx.tips)],
        })
    }

    /// The point `t` of the way along, moved `off` square to the line.
    fn at(&self, t: f32, off: f32) -> Pos2 {
        self.a + self.d * (self.len * t) + self.n * off
    }

    /// How wide a tool that tapers to free ends is at `t`: 1 along the line and at a junction,
    /// easing over `span` of the line to `free` at a bare end (a tip), and only a little
    /// narrower at any other end (one stopped at a label, a double bond's inner line).
    fn taper(&self, t: f32, free: f32, span: f32) -> f32 {
        let ease = |x: f32| {
            let x = (x / span).clamp(0.0, 1.0);
            x * x * (3.0 - 2.0 * x)
        };
        let end = |k: usize, x: f32| {
            let to = if self.junction[k] {
                1.0
            } else if self.tip[k] {
                free
            } else {
                0.8 + 0.2 * free
            };
            to + (1.0 - to) * ease(x)
        };
        end(0, t).min(end(1, 1.0 - t))
    }

    /// Where a stroke `over` past each end lies along the line, as `t`: past a junction it runs
    /// on (a sketch's crossing); `short` before a free end it stops.
    fn reach(&self, over: [f32; 2], short: [f32; 2]) -> (f32, f32) {
        let past = |k: usize| if self.junction[k] { over[k] } else { -short[k] };
        (-past(0) / self.len, 1.0 + past(1) / self.len)
    }

    /// `t`s from `t0` to `t1` about `step` apart along the line (at least two, at most 96).
    fn samples(&self, t0: f32, t1: f32, step: f32) -> Vec<f32> {
        let n = ((self.len * (t1 - t0) / step).ceil() as usize).clamp(1, 95);
        (0..=n).map(|i| t0 + (t1 - t0) * i as f32 / n as f32).collect()
    }
}

/// The polygon of a stroke along `line` at `ts`: its centre `off(t)` from the line, and its
/// edges `left(i)` and `right(i)` from its centre at the `i`th `t`.
fn stroke_polygon(line: &Line, ts: &[f32], off: impl Fn(f32) -> f32, half: impl Fn(usize) -> (f32, f32)) -> Vec<Pos2> {
    let left = ts.iter().enumerate().map(|(i, &t)| line.at(t, off(t) + half(i).0));
    let right = ts.iter().enumerate().rev().map(|(i, &t)| line.at(t, off(t) - half(i).1));
    left.chain(right).collect()
}

/// Draw each of `bond`'s lines with `tool` (lines too short for a stroke, a hashed wedge's
/// rungs, stay as they are), and shade its polygons (a solid wedge) in faintly as a hand-drawn
/// tool does.
fn each_line(bond: &mut SceneBond, cx: &LookContext, noise: &mut Noise, tool: fn(&Line, &mut Noise, &mut Tooled)) {
    let base = bond.color.unwrap_or([0, 0, 0, 255]);
    let mut out = Tooled { washes: Vec::new(), fills: Vec::new(), base, origin: cx.origin, p: cx.params };
    let mut keep = Vec::new();
    for s in std::mem::take(&mut bond.strokes) {
        match Line::of(&s, cx) {
            Some(line) if line.len >= 2.0 * line.w => tool(&line, noise, &mut out),
            _ => keep.push(s),
        }
    }
    bond.strokes = keep;
    bond.washes.extend(out.washes);
    bond.fills.extend(out.fills);
}

/// What a tool draws for a line: washes, and polygons in the bond's colour.
struct Tooled {
    washes: Vec<Wash>,
    fills: Vec<Vec<Pos2>>,
    /// The bond's colour (straight RGBA), for a tool that shades it.
    base: [u8; 4],
    /// [`LookContext::origin`].
    origin: Pos2,
    /// [`LookContext::params`].
    p: LineParams,
}

impl Tooled {
    fn wash(&mut self, points: Vec<Pos2>, opacity: f32) {
        self.wash_through(points, opacity, None);
    }

    /// A wash seen through `grain`.
    fn wash_through(&mut self, points: Vec<Pos2>, opacity: f32, grain: Option<Grain>) {
        let opacity = opacity.clamp(0.0, 255.0) as u8;
        if opacity > 0 && points.len() >= 3 {
            self.washes.push(Wash { points, opacity, rgba: None, grain });
        }
    }

    /// `texture` lying on the page, a tile `along` pixels long in the unit direction `dir` and
    /// `across` pixels square to it, anchored at the drawing's origin.
    fn grain(&self, texture: Texture, dir: Vec2, along: f32, across: f32) -> Option<Grain> {
        let n = Vec2::new(-dir.y, dir.x);
        Some(Grain { texture, uv: UvMap { origin: self.origin, u: dir / along, v: n / across } })
    }
}

/// `base` scaled by `k` and rounded, kept within `lo..=hi`: how many passes, strands or
/// bristles a tool draws at a density of `k`.
fn count(base: f32, k: f32, lo: usize, hi: usize) -> usize {
    ((base * k).round().max(0.0) as usize).clamp(lo, hi)
}

/// A ballpoint: one line of a fixed width with round ends, barely off straight.
fn ballpoint(l: &Line, noise: &mut Noise, out: &mut Tooled) {
    let wave = Wave::over(noise, l.len, 8.0 * l.w);
    let ts = l.samples(0.0, 1.0, 2.0 * l.w);
    let off = |t: f32| 0.06 * out.p.wobble * l.w * wave.at(t);
    out.fills.push(stroke_polygon(l, &ts, off, |_| (l.w * 0.5, l.w * 0.5)));
    out.fills.push(disc(l.at(0.0, off(0.0)), l.w * 0.5));
    out.fills.push(disc(l.at(1.0, off(1.0)), l.w * 0.5));
}

/// A brush pen: the width follows a slowly varying pressure, tapering to a point at a free
/// end; a junction gets a round blob.
fn brush_pen(l: &Line, noise: &mut Noise, out: &mut Tooled) {
    let pressure = Wave::over(noise, l.len, 5.0 * l.w);
    let ts = l.samples(0.0, 1.0, 0.5 * l.w);
    let free = (1.0 - 0.7 * out.p.taper).clamp(0.05, 1.0);
    let halves: Vec<f32> =
        ts.iter().map(|&t| 0.5 * l.w * (1.0 + 0.1 * out.p.wobble * pressure.at(t)) * l.taper(t, free, 0.3)).collect();
    out.fills.push(stroke_polygon(l, &ts, |_| 0.0, |i| (halves[i], halves[i])));
    for (k, t) in [(0, 0.0), (1, 1.0)] {
        if l.junction[k] {
            out.fills.push(disc(l.at(t, 0.0), 0.56 * l.w));
        }
    }
}

/// An ink pen: a pressure-varying width, a slight taper at free ends, and fine noise on both
/// edges where the ink bled.
fn ink_pen(l: &Line, noise: &mut Noise, out: &mut Tooled) {
    let pressure = Wave::over(noise, l.len, 4.0 * l.w);
    let ts = l.samples(0.0, 1.0, 0.35 * l.w);
    let edges: Vec<(f32, f32)> = ts
        .iter()
        .map(|&t| {
            let free = (1.0 - 0.4 * out.p.taper).clamp(0.05, 1.0);
            let half = 0.5 * l.w * (1.0 + 0.18 * out.p.wobble * pressure.at(t)) * l.taper(t, free, 0.15);
            let rough = 0.14 * out.p.roughness;
            (half * (1.0 + rough * noise.next()), half * (1.0 + rough * noise.next()))
        })
        .collect();
    out.fills.push(stroke_polygon(l, &ts, |_| 0.0, |i| edges[i]));
    for (k, t) in [(0, 0.0), (1, 1.0)] {
        if l.junction[k] {
            out.fills.push(disc(l.at(t, 0.0), 0.5 * l.w));
        }
    }
}

/// An ink brush: eleven strands across the stroke's width, pinched together at a free end (the
/// brush's tip); the outer strands run dry before the end, leaving streaks (掠れ).
fn ink_brush(l: &Line, noise: &mut Noise, out: &mut Tooled) {
    let strands = count(11.0, out.p.density, 3, 31);
    let (pinch, thin) = ((1.0 - 0.85 * out.p.taper).clamp(0.05, 1.0), (1.0 - 0.5 * out.p.taper).clamp(0.05, 1.0));
    for j in 0..strands {
        let across = j as f32 / (strands - 1) as f32 * 2.0 - 1.0;
        let base = across * 0.45 * l.w + 0.03 * l.w * noise.next();
        // As wide together as eleven strands are, however many there are.
        let half = 0.075 * l.w * 11.0 / strands as f32 * (0.8 + 0.4 * noise.unit());
        let t0 = 0.03 * noise.unit();
        let dry = across * across;
        let t1 = (1.0 - (0.02 + 0.4 * out.p.dryness * dry * noise.unit())).max(t0 + 0.05);
        let wave = Wave::over(noise, l.len, 6.0 * l.w);
        let ts = l.samples(t0, t1, 0.6 * l.w);
        let off = |t: f32| base * l.taper(t, pinch, 0.3) + 0.03 * out.p.wobble * l.w * wave.at(t);
        let h = |i: usize| {
            let k = half * l.taper(ts[i], thin, 0.3);
            (k, k)
        };
        out.wash(stroke_polygon(l, &ts, off, h), 215.0 + 40.0 * noise.unit());
    }
}

/// A pencil: four fine paths, each a little off the line and off straight, running on past
/// a junction and stopping a little short of a free end, all through the paper's grain (the
/// graphite catching on its tooth).
fn pencil(l: &Line, noise: &mut Noise, out: &mut Tooled) {
    let p = out.p;
    let grain = out.grain(Texture::Paper, Vec2::X, 8.0 * p.grain * l.w, 8.0 * p.grain * l.w);
    for _ in 0..count(4.0, p.density, 1, 12) {
        let shift = 0.25 * p.wobble * l.w * noise.next();
        let half = 0.24 * l.w * (0.8 + 0.4 * noise.unit());
        let over = [l.w * (0.2 + 0.7 * noise.unit()), l.w * (0.2 + 0.7 * noise.unit())].map(|o| o * p.roughness);
        let short = [0.3 * l.w * noise.unit(), 0.3 * l.w * noise.unit()].map(|o| o * p.roughness);
        let (t0, t1) = l.reach(over, short);
        let wave = Wave::over(noise, l.len, 5.0 * l.w);
        let ts = l.samples(t0, t1, 1.2 * l.w);
        let path = stroke_polygon(l, &ts, |t| shift + 0.1 * p.wobble * l.w * wave.at(t), |_| (half, half));
        out.wash_through(path, 120.0 + 60.0 * noise.unit(), grain);
    }
}

/// A coloured pencil: two layers of strokes through a coarse tooth stretched along the stroke
/// (the wax catching on the paper's grain as the pencil runs), their edges a little uneven.
fn colored_pencil(l: &Line, noise: &mut Noise, out: &mut Tooled) {
    let p = out.p;
    let grain = out.grain(Texture::Tooth, l.d, 9.0 * p.grain * l.w, 5.0 * p.grain * l.w);
    for layer in 0..count(2.0, p.density, 1, 6) {
        let shift = 0.1 * p.wobble * l.w * noise.next();
        let over = [0.4 * l.w * noise.unit(), 0.4 * l.w * noise.unit()];
        let (t0, t1) = l.reach(over, [0.0, 0.0]);
        let ts = l.samples(t0, t1, 0.8 * l.w);
        let half = l.w * if layer % 2 == 0 { 0.48 } else { 0.36 };
        let rough = 0.15 * p.roughness;
        let edges: Vec<(f32, f32)> =
            ts.iter().map(|_| (half * (1.0 + rough * noise.next()), half * (1.0 + rough * noise.next()))).collect();
        out.wash_through(stroke_polygon(l, &ts, |_| shift, |i| edges[i]), 255.0, grain);
    }
}

/// Chalk: the line gone over twice with rough edges through a coarse tooth (the chalk skipping
/// over the board), running on past a junction, and a few specks of dust stamped about it.
fn chalk(l: &Line, noise: &mut Noise, out: &mut Tooled) {
    let p = out.p;
    let grain = out.grain(Texture::Tooth, Vec2::X, 6.0 * p.grain * l.w, 6.0 * p.grain * l.w);
    let (t0, t1) = l.reach([0.5 * l.w, 0.5 * l.w], [0.0, 0.0]);
    for (half, opacity) in [(0.5, 255.0), (0.38, 170.0)] {
        let shift = 0.15 * p.wobble * l.w * noise.next();
        let ts = l.samples(t0, t1, 0.4 * l.w);
        let rough = 0.3 * p.roughness;
        let edges: Vec<(f32, f32)> = ts
            .iter()
            .map(|_| (l.w * half * (1.0 + rough * noise.next()), l.w * half * (1.0 + rough * noise.next())))
            .collect();
        out.wash_through(stroke_polygon(l, &ts, |_| shift, |i| edges[i]), opacity, grain);
    }
    let specks = (l.len / l.w * 0.6 * p.density) as usize;
    for _ in 0..specks {
        let at = l.at(t0 + (t1 - t0) * noise.unit(), 0.95 * l.w * noise.next());
        let half = l.w * (0.15 + 0.15 * noise.unit());
        let uv = UvMap::stamp(at, l.d, half);
        let (d, n) = (l.d * half, l.n * half);
        let quad = vec![at - d - n, at + d - n, at + d + n, at - d + n];
        out.wash_through(quad, 110.0 + 80.0 * noise.unit(), Some(Grain { texture: Texture::Speck, uv }));
    }
}

/// A crayon: a broad stroke with rough edges through a texture of wax streaked along it,
/// broken into runs with the paper showing in short breaks between them (more of them where the
/// wax wears thin).
fn crayon(l: &Line, noise: &mut Noise, out: &mut Tooled) {
    let p = out.p;
    let half = 0.55 * l.w;
    let grain = out.grain(Texture::Wax, l.d, 14.0 * p.grain * l.w, 6.0 * p.grain * l.w);
    let ts = l.samples(0.0, 1.0, 0.45 * l.w);
    let wear = Wave::over(noise, l.len, 3.0 * l.w);
    let rough = 0.14 * p.roughness * l.w;
    let edges: Vec<(f32, f32)> =
        ts.iter().map(|_| (half + rough * noise.next(), half + rough * noise.next())).collect();
    let kept: Vec<bool> =
        (0..ts.len() - 1).map(|i| noise.unit() < 1.0 - (0.05 - 0.04 * wear.at(ts[i])) * p.dryness).collect();
    let mut i = 0;
    while i < kept.len() {
        if !kept[i] {
            i += 1;
            continue;
        }
        let start = i;
        while i < kept.len() && kept[i] {
            i += 1;
        }
        // Cells start..i, points start..=i.
        let top = (start..=i).map(|k| l.at(ts[k], edges[k].0));
        let bottom = (start..=i).rev().map(|k| l.at(ts[k], -edges[k].1));
        out.wash_through(top.chain(bottom).collect(), 225.0 + 30.0 * noise.unit(), grain);
    }
}

/// Watercolour: three translucent layers of decreasing width, each with slowly wandering
/// edges, and the pigment pooled in a thin darker line along the widest layer's edges.
fn watercolor(l: &Line, noise: &mut Noise, out: &mut Tooled) {
    let p = out.p;
    let layers = count(3.0, p.density, 1, 6);
    for layer in 0..layers {
        let half = l.w * (0.62 - 0.36 * layer as f32 / layers as f32);
        let shift = 0.12 * l.w * noise.next();
        let (left, right) = (Wave::over(noise, l.len, 2.5 * l.w), Wave::over(noise, l.len, 2.5 * l.w));
        let over = [0.3 * l.w, 0.3 * l.w];
        let (t0, t1) = l.reach(over, [0.0, 0.0]);
        let ts = l.samples(t0, t1, 0.5 * l.w);
        let edge = |i: usize| {
            let taper = l.taper(ts[i], 0.55, 0.12);
            let rough = 0.28 * p.roughness;
            (half * taper * (1.0 + rough * left.at(ts[i])), half * taper * (1.0 + rough * right.at(ts[i])))
        };
        let grain = out.grain(Texture::Bloom, Vec2::X, 7.0 * p.grain * l.w, 7.0 * p.grain * l.w);
        out.wash_through(stroke_polygon(l, &ts, |_| shift, edge), 95.0, grain);
        if layer == 0 {
            for side in [1.0, -1.0] {
                let rim = |i: usize| {
                    let (a, b) = edge(i);
                    let y = if side > 0.0 { a } else { -b };
                    (y + 0.07 * l.w, -y + 0.07 * l.w)
                };
                out.wash(stroke_polygon(l, &ts, |_| shift, rim), 55.0);
            }
        }
    }
}

/// Oil paint: the paint laid down, then eight bristle marks across it, each a little lighter or
/// darker than the paint and starting and stopping raggedly.
fn oil_paint(l: &Line, noise: &mut Noise, out: &mut Tooled) {
    let p = out.p;
    let bristles = count(8.0, p.density, 2, 24);
    let half = 0.5 * l.w;
    let ts = l.samples(0.0, 1.0, 0.6 * l.w);
    let body = stroke_polygon(l, &ts, |_| 0.0, |i| (half * l.taper(ts[i], 0.7, 0.2), half * l.taper(ts[i], 0.7, 0.2)));
    let grain = out.grain(Texture::Bristle, l.d, 10.0 * p.grain * l.w, 2.5 * p.grain * l.w);
    out.wash_through(body, 255.0, grain);
    let band = 2.0 * half / bristles as f32;
    for j in 0..bristles {
        let centre = -half + band * (j as f32 + 0.5);
        let ragged = (0.08 * p.roughness).min(0.4);
        let t0 = ragged * noise.unit();
        let t1 = 1.0 - ragged * noise.unit();
        let wave = Wave::over(noise, l.len, 5.0 * l.w);
        let bts = l.samples(t0, t1, 0.6 * l.w);
        let h = 0.38 * band * (0.8 + 0.4 * noise.unit());
        let off = |t: f32| (centre + 0.08 * p.wobble * band * wave.at(t)) * l.taper(t, 0.7, 0.2);
        let rgba = shade(out.base, noise.next());
        let points = stroke_polygon(l, &bts, off, |_| (h, h));
        out.washes.push(Wash { points, opacity: 255, rgba: Some(rgba), grain: None });
    }
}

/// A highlighter: a broad transparent band with chisel (slanted) ends; where two bands overlap
/// it is darker, as ink laid twice.
fn highlighter(l: &Line, _noise: &mut Noise, out: &mut Tooled) {
    out.wash(chisel_band(l.a, l.b, 0.5 * l.w, 0.2 * l.w, 0.0), 120.0);
}

/// A band `half` wide each side of `a`–`b`, moved `shift` square to it, running `over` past
/// each end, its ends slanted as a chisel tip draws them.
fn chisel_band(a: Pos2, b: Pos2, half: f32, over: f32, shift: f32) -> Vec<Pos2> {
    let Some((d, n)) = frame(a, b) else { return Vec::new() };
    let slant = d * (0.5 * half);
    let (a, b) = (a - d * over + n * shift, b + d * over + n * shift);
    vec![a + n * half + slant, b + n * half + slant, b - n * half - slant, a - n * half - slant]
}

/// The band a marker draws under a bond's lines ([`Bond::underlay`](crate::molecule::Bond::underlay)):
/// broad enough to take in all of its `strokes`, a little off them to the lower right, stopping
/// a little short of its ends, in `tint`.
pub(crate) fn marker_band(strokes: &[SceneStroke], bond_id: u32, tint: [u8; 4]) -> Vec<Wash> {
    let Some(first) = strokes.first() else { return Vec::new() };
    let Some((_, n)) = frame(first.a, first.b) else { return Vec::new() };
    let w = first.width;
    let mid = |s: &SceneStroke| s.a + (s.b - s.a) * 0.5;
    let centre = strokes.iter().fold(Vec2::ZERO, |acc, s| acc + mid(s).to_vec2()) / strokes.len() as f32;
    let spread = strokes.iter().map(|s| (mid(s).to_vec2() - centre).dot(n).abs()).fold(0.0_f32, f32::max);
    let toward = if n.dot(Vec2::new(1.0, 1.0)) < 0.0 { -1.0 } else { 1.0 };
    let shift = n.dot(centre - mid(first).to_vec2()) + toward * 0.5 * w;
    let mut noise = Noise::new(bond_id, 99);
    let over = -0.3 * w + 0.4 * w * noise.unit();
    let points = chisel_band(first.a, first.b, spread + 1.2 * w, over, shift);
    vec![Wash { points, opacity: 255, rgba: Some(tint), grain: None }]
}

/// The line, with fine slanted hatching along the inside of the bond's main line (a ring's
/// inside), longest at its middle and dying away towards its ends. A bond out to a terminal
/// atom is not hatched.
fn engraved(bond: &mut SceneBond, cx: &LookContext) {
    if !cx.inner {
        return;
    }
    let Some(main) = bond.strokes.first().copied() else { return };
    let Some((d, n)) = frame(main.a, main.b) else { return };
    let side = if cx.inside.dot(n) < 0.0 { -n } else { n };
    let length = main.a.distance(main.b);
    let w = main.width;
    let spacing = (0.9 * w).max(length / 40.0) / cx.params.density.max(0.25);
    let mut at = length * 0.06;
    while at <= length * 0.94 {
        let t = at / length;
        let reach = 2.2 * w * (0.35 + 0.65 * 4.0 * t * (1.0 - t));
        let base = main.a + d * at + side * (w * 0.5);
        let tip = base + side * reach - d * (reach * 0.35);
        bond.strokes.push(SceneStroke { a: base, b: tip, width: w * 0.28 });
        at += spacing;
    }
}

/// `rgba` lighter (`s` > 0) or darker (`s` < 0) by up to 35 % of the way to white or black.
fn shade(rgba: [u8; 4], s: f32) -> [u8; 4] {
    let target = if s > 0.0 { 255.0 } else { 0.0 };
    let k = 0.35 * s.abs();
    let mut out = rgba;
    for c in &mut out[..3] {
        *c = (f32::from(*c) + (target - f32::from(*c)) * k).round() as u8;
    }
    out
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

/// A disc of radius `r` about `c`, as a polygon.
pub(crate) fn disc(c: Pos2, r: f32) -> Vec<Pos2> {
    (0..DISC_SIDES)
        .map(|k| {
            let a = k as f32 * std::f32::consts::TAU / DISC_SIDES as f32;
            c + r * Vec2::new(a.cos(), a.sin())
        })
        .collect()
}

/// A value in `[-1, 1]` that wanders smoothly along a line: random at evenly spaced knots, eased
/// between them.
struct Wave(Vec<f32>);

impl Wave {
    /// Knots about `every` apart along a line `len` long.
    fn over(noise: &mut Noise, len: f32, every: f32) -> Self {
        let knots = ((len / every).ceil() as usize).clamp(1, 32);
        Wave((0..=knots).map(|_| noise.next()).collect())
    }

    fn at(&self, t: f32) -> f32 {
        let k = self.0.len() - 1;
        let x = t.clamp(0.0, 1.0) * k as f32;
        let j = (x as usize).min(k - 1);
        let f = x - j as f32;
        let ease = f * f * (3.0 - 2.0 * f);
        self.0[j] + (self.0[j + 1] - self.0[j]) * ease
    }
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

    const W: f32 = 3.0;

    fn line(width: f32) -> SceneBond {
        SceneBond {
            bond_id: 7,
            strokes: vec![SceneStroke { a: Pos2::new(0.0, 0.0), b: Pos2::new(75.0, 0.0), width }],
            fills: Vec::new(),
            washes: Vec::new(),
            under: Vec::new(),
            color: None,
        }
    }

    fn cx(junctions: [bool; 2]) -> LookContext {
        LookContext {
            bond_id: 7,
            atoms: [Pos2::new(0.0, 0.0), Pos2::new(75.0, 0.0)],
            junctions,
            tips: junctions.map(|j| !j),
            inside: Vec2::new(0.0, 1.0),
            inner: true,
            origin: Pos2::ZERO,
            params: LineParams::default(),
        }
    }

    fn styled(look: LineStyle, junctions: [bool; 2]) -> SceneBond {
        let mut b = line(W);
        stylize(look, &mut b, &cx(junctions));
        b
    }

    /// Every point the bond draws.
    fn points(b: &SceneBond) -> Vec<Pos2> {
        let strokes = b.strokes.iter().flat_map(|s| [s.a, s.b]);
        let fills = b.fills.iter().flatten().copied();
        let washes = b.washes.iter().chain(&b.under).flat_map(|w| w.points.iter().copied());
        strokes.chain(fills).chain(washes).collect()
    }

    /// How much ink the bond lays at `x` across its line, as the most opacity of the washes and
    /// polygons whose span along the line takes `x` in (a polygon counts as fully opaque).
    fn coverage_at(b: &SceneBond, x: f32) -> usize {
        let spans = |p: &[Pos2]| {
            let (lo, hi) = p.iter().fold((f32::MAX, f32::MIN), |(lo, hi), q| (lo.min(q.x), hi.max(q.x)));
            lo <= x && x <= hi
        };
        b.fills.iter().filter(|p| spans(p)).count() + b.washes.iter().filter(|w| spans(&w.points)).count()
    }

    #[test]
    fn plain_changes_nothing() {
        let b = styled(LineStyle::Plain, [true, true]);
        assert_eq!(b.strokes, line(W).strokes);
        assert!(b.fills.is_empty() && b.washes.is_empty());
    }

    #[test]
    fn round_puts_a_disc_as_wide_as_the_line_on_each_end() {
        let b = styled(LineStyle::Round, [false, false]);
        assert_eq!(b.strokes, line(W).strokes);
        assert_eq!(b.fills.len(), 2);
        for (disc, end) in b.fills.iter().zip([Pos2::new(0.0, 0.0), Pos2::new(75.0, 0.0)]) {
            assert!(disc.iter().all(|p| (p.distance(end) - 1.5).abs() < 1e-4));
        }
    }

    #[test]
    fn an_outline_is_the_lines_two_edges() {
        let b = styled(LineStyle::Outline, [false, false]);
        let t = W * OUTLINE_EDGE;
        assert_eq!(b.strokes.len(), 2);
        for (s, y) in b.strokes.iter().zip([1.5 - t / 2.0, -(1.5 - t / 2.0)]) {
            assert!((s.a.y - y).abs() < 1e-5 && (s.b.y - y).abs() < 1e-5, "{s:?}");
            assert_eq!((s.a.x, s.b.x), (0.0, 75.0));
        }
        assert!(b.fills.is_empty() && b.washes.is_empty(), "hollow: nothing filled");
    }

    #[test]
    fn a_wedge_in_outline_is_its_edges() {
        let mut b = line(W);
        b.strokes.clear();
        b.fills.push(vec![Pos2::new(0.0, 0.0), Pos2::new(75.0, 4.0), Pos2::new(75.0, -4.0)]);
        stylize(LineStyle::Outline, &mut b, &cx([false, false]));
        assert!(b.fills.is_empty());
        assert_eq!(b.strokes.len(), 3);
    }

    /// The fountain pen's nib is broad across a line running across it, and fine along one
    /// running with it.
    #[test]
    fn a_fountain_pen_is_broad_across_its_nib_and_fine_along_it() {
        let across_nib = |dir: Vec2| {
            let mut b = line(W);
            b.strokes[0].b = Pos2::new(0.0, 0.0) + dir * 75.0;
            let mut c = cx([false, false]);
            c.atoms[1] = b.strokes[0].b;
            stylize(LineStyle::Fountain, &mut b, &c);
            let body = &b.fills[0];
            let n = Vec2::new(-dir.y, dir.x);
            let ys: Vec<f32> = body.iter().map(|p| p.to_vec2().dot(n)).collect();
            ys.iter().cloned().fold(f32::MIN, f32::max) - ys.iter().cloned().fold(f32::MAX, f32::min)
        };
        let along = across_nib(NIB);
        let square = across_nib(Vec2::new(NIB.y, -NIB.x));
        assert!(along < 1e-3, "a line along the nib is its hairline only: {along}");
        assert!((square - NIB_LENGTH * W).abs() < 1e-3, "{square}");
        // It keeps a hairline, and drops ink at the junctions it reaches.
        let b = styled(LineStyle::Fountain, [true, false]);
        assert!(b.strokes.iter().all(|s| (s.width - 0.3 * W).abs() < 1e-6));
        assert_eq!(b.fills.len(), 2, "its body and one drop");
    }

    #[test]
    fn a_brush_pen_tapers_to_free_ends_and_keeps_its_width_at_junctions() {
        let half_at = |b: &SceneBond, x: f32| {
            b.fills[0].iter().filter(|p| (p.x - x).abs() < 0.8).map(|p| p.y.abs()).fold(0.0_f32, f32::max)
        };
        let free = styled(LineStyle::BrushPen, [false, false]);
        assert!(half_at(&free, 0.0) < 0.5 * W * 0.4, "a point at a free end: {}", half_at(&free, 0.0));
        assert!(half_at(&free, 37.5) > 0.5 * W * 0.85);
        let joined = styled(LineStyle::BrushPen, [true, true]);
        assert!(half_at(&joined, 0.0) > 0.5 * W * 0.85);
        assert_eq!(joined.fills.len(), 3, "its body and a blob at each junction");
    }

    #[test]
    fn an_ink_brush_is_strands_whose_outer_ones_run_dry() {
        let b = styled(LineStyle::InkBrush, [false, false]);
        assert_eq!(b.washes.len(), 11);
        let reach = |w: &Wash| w.points.iter().map(|p| p.x).fold(f32::MIN, f32::max);
        let middle = reach(&b.washes[5]);
        let outer = reach(&b.washes[0]).min(reach(&b.washes[10]));
        assert!(middle > 70.0, "{middle}");
        assert!(b.washes.iter().all(|w| reach(w) <= 75.0 + 1e-3));
        // Over many bonds, the outer strands stop short more than the middle one does.
        let (mut o, mut m) = (0.0, 0.0);
        for id in 0..40 {
            let mut b = line(W);
            let mut c = cx([false, false]);
            c.bond_id = id;
            stylize(LineStyle::InkBrush, &mut b, &c);
            o += 75.0 - reach(&b.washes[0]);
            m += 75.0 - reach(&b.washes[5]);
        }
        assert!(o > 3.0 * m, "outer {o} middle {m}");
        let _ = outer;
    }

    /// The texture a wash is seen through, if any.
    fn texture(w: &Wash) -> Option<Texture> {
        w.grain.map(|g| g.texture)
    }

    #[test]
    fn a_pencil_is_four_paths_through_the_papers_grain_that_cross_at_junctions() {
        let b = styled(LineStyle::Pencil, [true, false]);
        assert_eq!(b.washes.len(), 4);
        assert!(b.washes.iter().all(|w| texture(w) == Some(Texture::Paper)));
        let start = |w: &Wash| w.points.iter().map(|p| p.x).fold(f32::MAX, f32::min);
        assert!(b.washes.iter().all(|w| start(w) < -0.1), "they run past the junction");
        let end = |w: &Wash| w.points.iter().map(|p| p.x).fold(f32::MIN, f32::max);
        assert!(b.washes.iter().all(|w| end(w) <= 75.0 + 1e-3), "and stop at the free end");
        // The grain is the page's, anchored at the drawing's origin: the same for every bond.
        let grains: Vec<_> = b.washes.iter().map(|w| w.grain.unwrap().uv).collect();
        assert!(grains.iter().all(|g| *g == grains[0] && g.origin == Pos2::ZERO));
    }

    /// A coloured pencil's and a crayon's grain runs along the stroke; the crayon's mask leaves
    /// short breaks.
    #[test]
    fn a_coloured_pencil_and_a_crayon_are_grained_along_the_stroke() {
        let along = |b: &SceneBond, t: Texture| {
            b.washes.iter().all(|w| {
                let g = w.grain.unwrap();
                g.texture == t && g.uv.u.normalized().dot(Vec2::X) > 0.999
            })
        };
        let pencil = styled(LineStyle::ColoredPencil, [false, false]);
        assert_eq!(pencil.washes.len(), 2, "two layers");
        assert!(along(&pencil, Texture::Tooth));
        let crayon = styled(LineStyle::Crayon, [false, false]);
        assert!(along(&crayon, Texture::Wax));
        assert!(crayon.washes.len() > 1, "the mask breaks the stroke into runs: {}", crayon.washes.len());
        let length: f32 = crayon
            .washes
            .iter()
            .map(|w| {
                let xs = w.points.iter().map(|p| p.x);
                xs.clone().fold(f32::MIN, f32::max) - xs.fold(f32::MAX, f32::min)
            })
            .sum();
        assert!(length < 75.0, "the mask leaves cells out");
        assert!(length > 75.0 * 0.6, "but most are drawn: {length}");
    }

    /// Chalk: two strokes through a coarse tooth, and specks of dust each stamped as one tile.
    #[test]
    fn chalk_is_grained_strokes_and_stamped_specks() {
        let b = styled(LineStyle::Chalk, [false, false]);
        let strokes: Vec<&Wash> = b.washes.iter().filter(|w| texture(w) == Some(Texture::Tooth)).collect();
        let specks: Vec<&Wash> = b.washes.iter().filter(|w| texture(w) == Some(Texture::Speck)).collect();
        assert_eq!(strokes.len(), 2);
        assert!(specks.len() >= 10, "{}", specks.len());
        assert_eq!(strokes.len() + specks.len(), b.washes.len());
        for speck in specks {
            let uv = speck.grain.unwrap().uv;
            let corners: Vec<[f32; 2]> = speck.points.iter().map(|&p| uv.at(p)).collect();
            for (c, want) in corners.iter().zip([[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]) {
                assert!((c[0] - want[0]).abs() < 1e-4 && (c[1] - want[1]).abs() < 1e-4, "{corners:?}");
            }
            assert!(speck.points.iter().all(|p| p.y.abs() < 1.3 * W));
        }
    }

    #[test]
    fn watercolour_is_blooming_layers_and_oil_paint_is_streaked_and_shaded() {
        let b = styled(LineStyle::Watercolor, [false, false]);
        assert_eq!(b.washes.len(), 5, "three layers and the two pooled edges");
        assert_eq!(b.washes.iter().filter(|w| texture(w) == Some(Texture::Bloom)).count(), 3);
        assert!(b.washes.iter().all(|w| w.opacity < 100));
        assert!(coverage_at(&b, 37.5) >= 3);

        let mut oil = line(W);
        oil.color = Some([100, 60, 40, 255]);
        stylize(LineStyle::OilPaint, &mut oil, &cx([false, false]));
        assert_eq!(texture(&oil.washes[0]), Some(Texture::Bristle), "the paint, streaked");
        assert_eq!(oil.washes.len(), 1 + 8, "and the bristles");
        let shades: std::collections::HashSet<[u8; 4]> = oil.washes.iter().filter_map(|w| w.rgba).collect();
        assert!(shades.len() > 4, "{shades:?}");
    }

    #[test]
    fn a_brush_lifts_off_only_at_a_bare_tip() {
        let mut c = cx([false, false]);
        c.tips = [true, false];
        let mut b = line(W);
        stylize(LineStyle::BrushPen, &mut b, &c);
        let half_at =
            |x: f32| b.fills[0].iter().filter(|p| (p.x - x).abs() < 0.8).map(|p| p.y.abs()).fold(0.0_f32, f32::max);
        assert!(half_at(0.0) < 0.5 * W * 0.4, "the tip: {}", half_at(0.0));
        assert!(half_at(75.0) > 0.5 * W * 0.7, "the end at a label: {}", half_at(75.0));
    }

    #[test]
    fn a_highlighter_is_one_translucent_chisel_band() {
        let b = styled(LineStyle::Highlighter, [false, false]);
        assert_eq!(b.washes.len(), 1);
        let band = &b.washes[0];
        assert!(band.opacity < 200 && band.points.len() == 4);
        assert!(band.points[0].x != band.points[3].x, "a slanted end");
    }

    #[test]
    fn a_marker_band_takes_in_every_line_off_to_the_lower_right() {
        let strokes = [
            SceneStroke { a: Pos2::new(0.0, -3.0), b: Pos2::new(75.0, -3.0), width: W },
            SceneStroke { a: Pos2::new(0.0, 3.0), b: Pos2::new(75.0, 3.0), width: W },
        ];
        let band = marker_band(&strokes, 1, [1, 2, 3, 120]);
        assert_eq!(band.len(), 1);
        assert_eq!(band[0].rgba, Some([1, 2, 3, 120]));
        let ys: Vec<f32> = band[0].points.iter().map(|p| p.y).collect();
        let (lo, hi) = (ys.iter().cloned().fold(f32::MAX, f32::min), ys.iter().cloned().fold(f32::MIN, f32::max));
        assert!(lo < -3.0 && hi > 3.0, "{lo} {hi}");
        assert!(hi + lo > 0.0, "off towards +y (down)");
    }

    #[test]
    fn hand_drawn_tools_are_the_same_every_time_and_differ_from_bond_to_bond() {
        for look in LineStyle::ALL {
            let b = styled(look, [true, false]);
            let again = styled(look, [true, false]);
            assert_eq!(points(&b).len(), points(&again).len(), "{look:?}");
            for (p, q) in points(&b).iter().zip(points(&again)) {
                assert!(p.distance(q) < 1e-6, "{look:?}");
            }
            for p in points(&b) {
                assert!(p.y.abs() < 4.0 * W && p.x > -3.0 * W && p.x < 75.0 + 3.0 * W, "{look:?} strays to {p:?}");
            }
        }
        let mut other = line(W);
        let mut c = cx([false, false]);
        c.bond_id = 8;
        stylize(LineStyle::Pencil, &mut other, &c);
        let first = styled(LineStyle::Pencil, [false, false]);
        assert!(points(&other).iter().zip(points(&first)).any(|(p, q)| p.distance(q) > 0.05));
    }

    #[test]
    fn engraving_hatches_the_inside_densely_longest_at_the_middle() {
        let b = styled(LineStyle::Engraved, [false, false]);
        assert_eq!(b.strokes[0], line(W).strokes[0]);
        let hatches = &b.strokes[1..];
        assert!(hatches.len() >= 20, "{}", hatches.len());
        assert!(hatches.iter().all(|h| h.a.y > 0.0 && h.b.y > h.a.y), "on the inside (+y)");
        let reach = |h: &SceneStroke| h.a.distance(h.b);
        let middle = hatches.iter().min_by(|p, q| (p.a.x - 37.5).abs().total_cmp(&(q.a.x - 37.5).abs())).unwrap();
        assert!(reach(middle) > reach(&hatches[0]) * 1.5);
        let mut c = cx([false, false]);
        c.inner = false;
        let mut b = line(W);
        stylize(LineStyle::Engraved, &mut b, &c);
        assert_eq!(b.strokes, line(W).strokes, "a bond out to a terminal atom is only its line");
    }

    /// [`styled`] tuned by `params`.
    fn tuned(look: LineStyle, junctions: [bool; 2], params: LineParams) -> SceneBond {
        let mut b = line(W);
        let mut c = cx(junctions);
        c.params = params;
        stylize(look, &mut b, &c);
        b
    }

    #[test]
    fn the_default_values_draw_the_style_as_designed_and_a_variation_draws_it_anew() {
        for look in LineStyle::ALL {
            let designed = styled(look, [true, false]);
            let default = tuned(look, [true, false], LineParams::default());
            assert_eq!(points(&designed), points(&default), "{look:?}");
            let other = tuned(look, [true, false], LineParams { variation: 3, ..Default::default() });
            let moved = points(&other).iter().zip(points(&designed)).any(|(p, q)| p.distance(q) > 1e-3)
                || points(&other).len() != points(&designed).len();
            assert_eq!(moved, look.varies(), "{look:?}: a variation changes exactly the styles that vary");
        }
    }

    #[test]
    fn density_counts_passes_strands_and_bristles() {
        let dense = LineParams { density: 2.0, ..Default::default() };
        assert_eq!(tuned(LineStyle::Pencil, [false, false], dense).washes.len(), 8);
        assert_eq!(tuned(LineStyle::InkBrush, [false, false], dense).washes.len(), 22);
        assert_eq!(tuned(LineStyle::OilPaint, [false, false], dense).washes.len(), 1 + 16);
        let hatches = |p| tuned(LineStyle::Engraved, [false, false], p).strokes.len();
        assert!(hatches(dense) > hatches(LineParams::default()) * 3 / 2);
    }

    /// Every value a style lists changes how it is drawn; one it does not list changes nothing.
    #[test]
    fn each_listed_value_changes_the_drawing() {
        // Its points, and where its textures lie.
        let drawing = |b: &SceneBond| (points(b), b.washes.iter().map(|w| w.grain.map(|g| g.uv)).collect::<Vec<_>>());
        for look in LineStyle::ALL {
            let (designed, grains) = drawing(&styled(look, [false, false]));
            for param in crate::molecule::Param::ALL {
                let mut p = LineParams::default();
                let changed = if param == crate::molecule::Param::NibAngle { 0.0 } else { 2.5 };
                param.set(&mut p, changed);
                let (drawn, laid) = drawing(&tuned(look, [false, false], p));
                let differs = drawn.len() != designed.len()
                    || drawn.iter().zip(&designed).any(|(a, b)| a.distance(*b) > 1e-3)
                    || laid != grains;
                assert_eq!(differs, look.params().contains(&param), "{look:?} {param:?}");
            }
        }
    }

    #[test]
    fn the_nib_angle_turns_the_broad_stroke_and_a_dry_crayon_breaks_more() {
        // At 0° the nib lies along a horizontal line: only the hairline is left of its breadth.
        let flat = tuned(LineStyle::Fountain, [false, false], LineParams { nib_angle: 0.0, ..Default::default() });
        let breadth = |b: &SceneBond| b.fills[0].iter().map(|p| p.y.abs()).fold(0.0_f32, f32::max);
        assert!(breadth(&flat) < 1e-3, "{}", breadth(&flat));
        let upright = tuned(LineStyle::Fountain, [false, false], LineParams { nib_angle: 90.0, ..Default::default() });
        assert!((breadth(&upright) - NIB_LENGTH * W * 0.5).abs() < 1e-3);

        let runs = |dryness: f32| {
            tuned(LineStyle::Crayon, [false, false], LineParams { dryness, ..Default::default() }).washes.len()
        };
        assert_eq!(runs(0.0), 1, "no breaks at all");
        assert!(runs(3.0) > runs(1.0));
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
