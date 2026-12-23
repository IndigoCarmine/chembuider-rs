//! Where ChemDraw puts the characters of a label, and how far from the atom its bonds stop.
//!
//! The proportions are ChemDraw's for a 12 pt label (240 units), scaled to other sizes.

use std::borrow::Cow;

use super::glyphs::{self, Face};
use super::{LabelRun, P};
use crate::molecule::cdx_look::LabelLook;
use crate::molecule::depict::AtomLabel;
use crate::molecule::{Atom, LabelStyle};
use crate::widget::fonts::{FontName, display_text};
use crate::widget::rich_text::{BASE_POINTS, Script};

/// The label size the calibrated numbers below were measured at.
const MEASURED: f64 = 240.0;
/// From the atom down to its label's baseline.
const BASELINE: f64 = 94.5 / MEASURED;
const SCRIPT_SIZE: f64 = 0.75;
const SUBSCRIPT_DROP: f64 = 51.0 / MEASURED;
const SUPERSCRIPT_RISE: f64 = 80.0 / MEASURED;
/// Hydrogens above or below their atom, baseline to baseline (calibrated).
const STACKED: f64 = 199.5 / MEASURED;
/// The second line of a wrapped label, baseline to baseline (calibrated) …
const WRAPPED: f64 = 142.0 / MEASURED;
/// … and how much higher than drawn bonds take it to be (calibrated).
const WRAPPED_TRIM: f64 = 92.86 / MEASURED;
/// A label moved off its default place sits this much lower than its stored position
/// (calibrated).
const MOVED_DROP: f64 = 7.09 / MEASURED;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Level {
    Base,
    Sub,
    Super,
}

#[derive(Debug, Clone)]
struct Char {
    c: char,
    level: Level,
    /// The style run it is in.
    run: usize,
    size: f64,
}

/// A run of characters laid out from `x`, `y` (relative to the atom), on the label's first or
/// second line.
#[derive(Debug, Clone)]
struct Run {
    text: String,
    level: Level,
    run: usize,
    size: f64,
    x: f64,
    y: f64,
    second: bool,
}

/// A label laid out about its atom.
#[derive(Debug)]
pub(super) struct Label {
    faces: Vec<Face>,
    /// As drawn.
    drawn: Vec<Run>,
    /// As bonds see it: ChemDraw stops them as if the label were not moved by hand.
    seen: Vec<Run>,
    size: f64,
    toward_left: bool,
    /// The letters' pixel rows are half a unit lower.
    half: bool,
    /// The second line counts as a wrapped one, not as stacked hydrogens.
    wrapped: bool,
}

enum Side {
    /// Starts on the atom, or was moved by hand to this offset.
    Right(Option<P>),
    Centre,
    /// Written toward the left, ending on the atom.
    Left,
    /// These characters are centred on the atom.
    Anchor(std::ops::Range<usize>),
}

/// How far the place label `was` starts at by itself moves when it becomes `now`, `scale` times
/// as large: its first letter is centred on the atom.
pub(super) fn start_shift(was: &LabelLook, now: &LabelLook, scale: f64) -> Option<P> {
    let start = |l: &LabelLook, scale: f64| {
        let first = l.runs.first()?;
        let face = Face::of(&first.font, first.face & 1 != 0, first.face & 2 != 0)?;
        let size = first.size * 20.0 * scale;
        Some([-glyphs::advance(&face, l.text.chars().next()?) * size / 2.0, BASELINE * size])
    };
    let (was, is) = (start(was, 1.0)?, start(now, scale)?);
    Some([is[0] - was[0], is[1] - was[1]])
}

impl Label {
    /// The label the document stored, in the style its atom has now and `scale` times as large.
    pub fn stored(l: &LabelLook, style: LabelStyle, scale: f64) -> Option<Self> {
        let now = l.in_style(style);
        let mut at = [l.at[0] * 20.0, l.at[1] * 20.0];
        if matches!(now, Cow::Owned(_)) || scale != 1.0 {
            // It keeps the distance it was moved by hand.
            let by = start_shift(l, &now, scale)?;
            at = [at[0] + by[0], at[1] + by[1]];
        }
        let l = now.as_ref();
        let faces: Vec<Face> =
            l.runs.iter().map(|r| Face::of(&r.font, r.face & 1 != 0, r.face & 2 != 0)).collect::<Option<_>>()?;
        let text: Vec<char> = l.text.chars().collect();
        let mut chars: Vec<Char> = Vec::with_capacity(text.len());
        for (i, &c) in text.iter().enumerate() {
            let run = l.runs.iter().rposition(|r| usize::from(r.start) <= i)?;
            let r = &l.runs[run];
            let level = match r.face & 0x60 {
                0x20 => Level::Sub,
                0x40 => Level::Super,
                // The formula face: counts below, a trailing charge above.
                0x60 if c.is_ascii_digit() => Level::Sub,
                0x60 if i > 0 && text[i..].iter().all(|c| matches!(c, '+' | '-')) => Level::Super,
                _ => Level::Base,
            };
            chars.push(Char { c, level, run, size: r.size * 20.0 * scale });
        }
        let side = match l.justify {
            -1 => Side::Left,
            1 => Side::Centre,
            // A label the editor wrote toward the left ("H2N"): it ends on the atom, where its
            // origin is.
            _ if l.align == 3 && l.at[0] > 0.0 => Side::Anchor(chars.len().saturating_sub(1)..chars.len()),
            _ => Side::Right(Some(at)),
        };
        // Calibrated: which labels ChemDraw rasterises half a unit lower. Why these is not
        // known; it moves a bond's end by a hundredth of a point.
        let stacked_above = l.text == "NH" && l.align == 4;
        let half = !(l.text.contains(['O', 'S', 'C', 'Z']) || stacked_above);
        // Stacked hydrogens (above, below) break after the first character.
        let second = match (l.second_line, l.align) {
            (None, _) => None,
            (Some(_), 4) => Some((1, -STACKED)),
            (Some(_), 5) => Some((1, STACKED)),
            (Some(at), _) => Some((usize::from(at), WRAPPED)),
        };
        Self::lay_out(faces, chars, side, second, half, !matches!(l.align, 4 | 5))
    }

    /// The label the editor gives `atom`, for one the document says nothing of; `scale` as in
    /// [`stored`](Self::stored).
    pub fn composed(label: &AtomLabel, atom: &Atom, scale: f64) -> Option<Self> {
        let mut faces = Vec::new();
        let mut chars = Vec::new();
        for (run, span) in label.rich.spans.iter().enumerate() {
            let font = span.style.font.or(atom.label_style.font);
            let family = font.filter(|f| !f.is_symbol()).map_or("Arial", |f| f.as_str());
            faces.push(Face::of(family, span.style.bold, span.style.italic)?);
            let level = match span.style.script {
                Script::Normal => Level::Base,
                Script::Sub => Level::Sub,
                Script::Super => Level::Super,
            };
            let size = f64::from(span.style.size.unwrap_or(BASE_POINTS)) * 20.0 * scale;
            chars.extend(display_text(font, &span.text).chars().map(|c| Char { c, level, run, size }));
        }
        Self::lay_out(faces, chars, Side::Anchor(label.anchor_chars.clone()), None, false, true)
    }

    fn lay_out(
        faces: Vec<Face>,
        mut chars: Vec<Char>,
        side: Side,
        second: Option<(usize, f64)>,
        half: bool,
        wrapped: bool,
    ) -> Option<Self> {
        let size = chars.first()?.size;
        let width = |c: &Char| {
            glyphs::advance(&faces[c.run], c.c) * c.size * if c.level == Level::Base { 1.0 } else { SCRIPT_SIZE }
        };
        let total = |cs: &[Char]| cs.iter().map(width).sum::<f64>();
        let toward_left = matches!(side, Side::Left);
        let x = match &side {
            Side::Right(_) => -width(&chars[0]) / 2.0,
            Side::Centre => -total(&chars) / 2.0,
            Side::Anchor(range) => {
                let end = range.end.min(chars.len());
                let start = range.start.min(end);
                -total(&chars[..start]) - total(&chars[start..end]) / 2.0
            }
            Side::Left => {
                let first = width(&chars[0]);
                let tokens = tokens(&chars);
                let own = total(&chars[tokens[0].clone()]);
                chars = tokens.into_iter().rev().flat_map(|t| chars[t].to_vec()).collect();
                -first / 2.0 - (total(&chars) - own)
            }
        };
        let baseline = BASELINE * size;
        let runs = |x0: f64, baseline: f64| {
            let mut out: Vec<Run> = Vec::new();
            let (mut x, mut drop) = (x0, 0.0);
            for (k, c) in chars.iter().enumerate() {
                if let Some((_, dy)) = second.filter(|(at, _)| *at == k) {
                    (x, drop) = (x0, dy * size);
                }
                let on_second = second.is_some_and(|(at, _)| k >= at);
                match out.last_mut() {
                    Some(r) if r.run == c.run && r.level == c.level && r.second == on_second => r.text.push(c.c),
                    _ => {
                        let shift = match c.level {
                            Level::Base => 0.0,
                            Level::Sub => SUBSCRIPT_DROP * c.size,
                            Level::Super => -SUPERSCRIPT_RISE * c.size,
                        };
                        out.push(Run {
                            text: c.c.to_string(),
                            level: c.level,
                            run: c.run,
                            size: c.size * if c.level == Level::Base { 1.0 } else { SCRIPT_SIZE },
                            x,
                            y: baseline + drop + shift,
                            second: on_second,
                        });
                    }
                }
                x += width(c);
            }
            out
        };
        let seen = runs(x, baseline);
        let drawn = match side {
            // Within a quarter point it is where ChemDraw puts it by itself.
            Side::Right(Some(at)) if (at[0] - x).abs() > 5.0 => runs(at[0], at[1] + MOVED_DROP * size),
            _ => seen.clone(),
        };
        Some(Self { faces, drawn, seen, size, toward_left, half, wrapped })
    }

    pub fn size(&self) -> f64 {
        self.size
    }

    /// The text to draw for an atom at `p`.
    pub fn runs(&self, p: P) -> Vec<LabelRun> {
        self.drawn.iter().map(|r| run(&self.faces[r.run], &r.text, r.size, [p[0] + r.x, p[1] + r.y])).collect()
    }

    /// How far from the atom a line toward `u` (a unit vector) starts: `margin` past the last of
    /// the letters within `reach` of its axis.
    pub fn trim(&self, u: P, reach: f64, margin: f64) -> f64 {
        // Along an axis (within 10°) the letters count whole, not where the line meets them.
        let along_axis = u[0].abs().min(u[1].abs()) < 0.17;
        let scale = self.size / MEASURED;
        let mut far = f64::MIN;
        for r in &self.seen {
            // Calibrated: a rounding of ChemDraw's in labels of several runs.
            let mut x = r.x;
            let after = x > 50.0 * scale;
            if self.seen.len() > 1 && self.toward_left != after {
                x += if after { 0.072 } else { -0.07 };
            }
            let half = self.half && r.level == Level::Base;
            // Calibrated: from the baseline up to where the rows are counted from.
            let up = match r.level {
                Level::Base => 6.0 * scale + if half { 0.5 } else { 0.0 },
                Level::Sub | Level::Super => 5.005 * scale,
            };
            let mut y0 = r.y - up;
            if self.wrapped && r.second {
                y0 -= WRAPPED_TRIM * self.size;
            }
            for row in glyphs::rows(&self.faces[r.run], r.size, half, &r.text).iter() {
                let (x0, x1, y) = (x + row.x0, x + row.x1, y0 + row.y);
                if along_axis && u[0].abs() < u[1].abs() {
                    if x0 <= reach && x1 >= -reach {
                        far = far.max(y * u[1]);
                    }
                    continue;
                }
                if along_axis {
                    if y.abs() <= reach {
                        far = far.max(x0 * u[0]).max(x1 * u[0]);
                    }
                    continue;
                }
                // The part of the row within reach, on whole units from either end of it.
                let (a, b) = ((y * u[0] - reach) / u[1], (y * u[0] + reach) / u[1]);
                let lo = x0 + ((a.min(b) - x0).max(0.0) - 1e-9).ceil();
                let hi = x1 - ((x1 - a.max(b)).max(0.0) - 1e-9).ceil();
                if lo <= hi {
                    far = far.max((lo * u[0]).max(hi * u[0]) + y * u[1]);
                }
            }
        }
        far.max(0.0) + margin
    }
}

/// `text` set in `face` from `at` on.
pub(super) fn run(face: &Face, text: &str, size: f64, at: P) -> LabelRun {
    let mut x = 0.0;
    let place = |c: char| {
        let here = x;
        x += glyphs::advance(face, c) * size;
        (c, here)
    };
    LabelRun { chars: text.chars().map(place).collect(), at, size, font: FontName::new(&face.name()) }
}

/// The pieces a label written toward the left is turned round in: an element with its counts,
/// and a counted hydrocarbon (`C12H25`) as one.
fn tokens(chars: &[Char]) -> Vec<std::ops::Range<usize>> {
    let digits = |from: usize| chars[from..].iter().take_while(|c| c.c.is_ascii_digit()).count();
    let chain = |j: usize| {
        let n = (chars[j].c == 'C').then(|| digits(j + 1)).filter(|&n| n > 0)?;
        let h = j + 1 + n;
        let m = (chars.get(h)?.c == 'H').then(|| digits(h + 1)).filter(|&m| m > 0)?;
        Some(h + 1 + m)
    };
    let mut out: Vec<std::ops::Range<usize>> = Vec::new();
    let mut chain_end = 0;
    for (j, c) in chars.iter().enumerate() {
        let joined = j < chain_end || c.c.is_lowercase() || c.level != Level::Base;
        match out.last_mut() {
            Some(t) if joined => t.end = j + 1,
            _ => out.push(j..j + 1),
        }
        if let Some(end) = chain(j) {
            chain_end = end;
        }
    }
    out
}
