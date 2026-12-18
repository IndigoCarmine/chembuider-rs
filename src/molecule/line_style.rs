//! How a bond's lines are drawn ([`LineStyle`]): plainly, as ChemDraw draws them, or as a pen,
//! a brush, a pencil, chalk, a crayon, paint, a highlighter or an engraving would.
//!
//! The look is only drawing: it does not change the bond's chemistry, its colour or its width.
//! The scene ([`crate::widget::scene`]) turns each look into plain lines and polygons, so every
//! picture of the structure (the canvas, SVG, PNG, EMF) draws it alike; the hand-drawn looks
//! vary by a fixed pseudo-random sequence of the bond's id, so the same drawing looks the same
//! every time and on every platform.

use serde::{Deserialize, Serialize};

/// How a bond's lines are drawn ([`Bond::line_style`](super::Bond::line_style)). Each drawing tool is drawn
/// by its own method (see `widget::line_style`).
///
/// A saved name this version does not know (a look a newer version added) reads as
/// [`Plain`](Self::Plain), so the molecule still reads: the look is only drawing, and plain is
/// what ChemDraw shows of any look.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LineStyle {
    /// Lines with round ends, so that the bonds meeting at an atom join in a curve (a technical
    /// pen).
    Round = 1,
    /// Each line drawn as its two edges, hollow between them (a double stroke).
    Outline = 2,
    /// A fountain pen: a slanted nib swept along the line, broad across it and fine along it,
    /// and a drop of ink where bonds meet.
    Fountain = 3,
    /// A brush pen: a line whose width follows the pressure, tapering to its free ends.
    BrushPen = 4,
    /// An ink brush (毛筆): many bristles side by side, the outer ones running dry towards the
    /// end of the stroke.
    InkBrush = 5,
    /// An ink pen: a line whose width follows the pressure, its edges a little ragged where the
    /// ink bled into the paper.
    InkPen = 6,
    /// A pencil: several fine, faint paths along the line, each a little off it.
    Pencil = 7,
    /// A coloured pencil: layers of strokes whose strength varies along them, as wax on grain.
    ColoredPencil = 8,
    /// A ballpoint: one line of a fixed width.
    Ballpoint = 9,
    /// Chalk: particles scattered along the line, thickest at its middle.
    Chalk = 10,
    /// A crayon: a broad line with the paper's texture showing through it.
    Crayon = 11,
    /// Watercolour: translucent layers with uneven edges, the pigment pooled at them.
    Watercolor = 12,
    /// Oil paint: bristle marks side by side, each a little lighter or darker than the paint.
    OilPaint = 13,
    /// A highlighter: a broad translucent band with slanted (chisel) ends.
    Highlighter = 14,
    /// An engraving: the line with fine hatching along one side of it.
    Engraved = 15,
    // Last, as `#[serde(other)]` must be: a name this version does not know reads as this.
    // The discriminants are written out, `Plain` 0 and the rest in the order of `ALL`, because
    // the hand-drawn looks seed their noise by them: a look must draw the same in every version.
    /// Straight lines with square ends, as ChemDraw draws them.
    #[default]
    #[serde(other)]
    Plain = 0,
}

impl LineStyle {
    /// Every look, [`Plain`](Self::Plain) first.
    pub const ALL: [LineStyle; 16] = [
        LineStyle::Plain,
        LineStyle::Round,
        LineStyle::Outline,
        LineStyle::Fountain,
        LineStyle::BrushPen,
        LineStyle::InkBrush,
        LineStyle::InkPen,
        LineStyle::Pencil,
        LineStyle::ColoredPencil,
        LineStyle::Ballpoint,
        LineStyle::Chalk,
        LineStyle::Crayon,
        LineStyle::Watercolor,
        LineStyle::OilPaint,
        LineStyle::Highlighter,
        LineStyle::Engraved,
    ];

    pub fn is_plain(&self) -> bool {
        *self == LineStyle::Plain
    }

    /// The look's name as it is saved (in JSON and in a CDX object tag): `"fountain"`,
    /// `"colored_pencil"`, ….
    pub fn name(self) -> &'static str {
        match self {
            LineStyle::Plain => "plain",
            LineStyle::Round => "round",
            LineStyle::Outline => "outline",
            LineStyle::Fountain => "fountain",
            LineStyle::BrushPen => "brush_pen",
            LineStyle::InkBrush => "ink_brush",
            LineStyle::InkPen => "ink_pen",
            LineStyle::Pencil => "pencil",
            LineStyle::ColoredPencil => "colored_pencil",
            LineStyle::Ballpoint => "ballpoint",
            LineStyle::Chalk => "chalk",
            LineStyle::Crayon => "crayon",
            LineStyle::Watercolor => "watercolor",
            LineStyle::OilPaint => "oil_paint",
            LineStyle::Highlighter => "highlighter",
            LineStyle::Engraved => "engraved",
        }
    }

    /// The style's name to show, in English: "Fountain pen", "Double stroke", ….
    pub fn title(self) -> &'static str {
        match self {
            LineStyle::Plain => "Plain",
            LineStyle::Round => "Round",
            LineStyle::Outline => "Double stroke",
            LineStyle::Fountain => "Fountain pen",
            LineStyle::BrushPen => "Brush pen",
            LineStyle::InkBrush => "Ink brush",
            LineStyle::InkPen => "Ink pen",
            LineStyle::Pencil => "Pencil",
            LineStyle::ColoredPencil => "Colored pencil",
            LineStyle::Ballpoint => "Ballpoint",
            LineStyle::Chalk => "Chalk",
            LineStyle::Crayon => "Crayon",
            LineStyle::Watercolor => "Watercolor",
            LineStyle::OilPaint => "Oil paint",
            LineStyle::Highlighter => "Highlighter",
            LineStyle::Engraved => "Engraved",
        }
    }

    /// The look named `name` ([`name`](Self::name)), case and surrounding space ignored.
    pub fn from_name(name: &str) -> Option<Self> {
        let name = name.trim();
        Self::ALL.into_iter().find(|l| l.name().eq_ignore_ascii_case(name))
    }
}

/// The values a line style is tuned by ([`Bond::line_params`](super::Bond::line_params)): each
/// a multiple of the style's own amount (1 is the style as designed), but for the nib's angle
/// (in degrees) and the variation (a seed). A style reads only the ones it lists
/// ([`LineStyle::params`]); the rest are kept but change nothing.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LineParams {
    /// How far a hand-drawn line strays from straight, and how much a pen's pressure varies.
    pub wobble: f32,
    /// How rough a line's edges are.
    pub roughness: f32,
    /// How large a texture's grain is.
    pub grain: f32,
    /// How many passes, strands, bristles, specks or hatches there are.
    pub density: f32,
    /// How dry a brush or a crayon runs: how much is left out.
    pub dryness: f32,
    /// How much a brush narrows to its free ends.
    pub taper: f32,
    /// The fountain pen's nib, in degrees up from the right.
    pub nib_angle: f32,
    /// How much broader a fountain pen's nib is across than along.
    pub contrast: f32,
    /// Which of the style's random variations it is: another seed draws the same style anew.
    pub variation: u32,
}

impl Default for LineParams {
    fn default() -> Self {
        Self {
            wobble: 1.0,
            roughness: 1.0,
            grain: 1.0,
            density: 1.0,
            dryness: 1.0,
            taper: 1.0,
            nib_angle: 40.0,
            contrast: 1.0,
            variation: 0,
        }
    }
}

/// One tunable value of [`LineParams`] (all but the variation).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Param {
    Wobble,
    Roughness,
    Grain,
    Density,
    Dryness,
    Taper,
    NibAngle,
    Contrast,
}

impl Param {
    pub const ALL: [Param; 8] = [
        Param::Wobble,
        Param::Roughness,
        Param::Grain,
        Param::Density,
        Param::Dryness,
        Param::Taper,
        Param::NibAngle,
        Param::Contrast,
    ];

    /// The values it may take.
    pub fn range(self) -> std::ops::RangeInclusive<f32> {
        match self {
            Param::NibAngle => -90.0..=90.0,
            Param::Density | Param::Grain => 0.25..=4.0,
            _ => 0.0..=3.0,
        }
    }

    /// Its value in `p`.
    pub fn get(self, p: &LineParams) -> f32 {
        match self {
            Param::Wobble => p.wobble,
            Param::Roughness => p.roughness,
            Param::Grain => p.grain,
            Param::Density => p.density,
            Param::Dryness => p.dryness,
            Param::Taper => p.taper,
            Param::NibAngle => p.nib_angle,
            Param::Contrast => p.contrast,
        }
    }

    /// `p` with this value `v`, kept within [`range`](Self::range).
    pub fn set(self, p: &mut LineParams, v: f32) {
        let r = self.range();
        let v = v.clamp(*r.start(), *r.end());
        match self {
            Param::Wobble => p.wobble = v,
            Param::Roughness => p.roughness = v,
            Param::Grain => p.grain = v,
            Param::Density => p.density = v,
            Param::Dryness => p.dryness = v,
            Param::Taper => p.taper = v,
            Param::NibAngle => p.nib_angle = v,
            Param::Contrast => p.contrast = v,
        }
    }

    /// Its key in a saved line style's text (`wobble=1.5`).
    pub fn key(self) -> &'static str {
        match self {
            Param::Wobble => "wobble",
            Param::Roughness => "roughness",
            Param::Grain => "grain",
            Param::Density => "density",
            Param::Dryness => "dryness",
            Param::Taper => "taper",
            Param::NibAngle => "nib_angle",
            Param::Contrast => "contrast",
        }
    }
}

impl LineParams {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// The values that are not the default, as `key=value` words (`wobble=1.5 variation=3`),
    /// for a saved line style's text; empty for the default.
    pub fn to_words(&self) -> String {
        let default = Self::default();
        let mut words: Vec<String> = Param::ALL
            .into_iter()
            .filter(|p| p.get(self) != p.get(&default))
            .map(|p| format!("{}={}", p.key(), p.get(self)))
            .collect();
        if self.variation != 0 {
            words.push(format!("variation={}", self.variation));
        }
        words.join(" ")
    }

    /// The values `words` give ([`to_words`](Self::to_words)), the rest the default; a word that
    /// does not read is skipped.
    pub fn from_words<'a>(words: impl IntoIterator<Item = &'a str>) -> Self {
        let mut p = Self::default();
        for word in words {
            let Some((key, value)) = word.split_once('=') else { continue };
            if key == "variation" {
                if let Ok(v) = value.parse() {
                    p.variation = v;
                }
            } else if let (Some(param), Ok(v)) = (Param::ALL.into_iter().find(|p| p.key() == key), value.parse::<f32>())
                && v.is_finite()
            {
                param.set(&mut p, v);
            }
        }
        p
    }
}

impl LineStyle {
    /// The values this style is tuned by, in the order a panel shows them.
    pub fn params(self) -> &'static [Param] {
        use Param::*;
        match self {
            LineStyle::Plain | LineStyle::Round | LineStyle::Outline | LineStyle::Highlighter => &[],
            LineStyle::Fountain => &[NibAngle, Contrast],
            LineStyle::BrushPen => &[Wobble, Taper],
            LineStyle::InkBrush => &[Density, Dryness, Taper, Wobble],
            LineStyle::InkPen => &[Wobble, Roughness, Taper],
            LineStyle::Pencil => &[Wobble, Roughness, Grain, Density],
            LineStyle::ColoredPencil => &[Wobble, Roughness, Grain, Density],
            LineStyle::Ballpoint => &[Wobble],
            LineStyle::Chalk => &[Wobble, Roughness, Grain, Density],
            LineStyle::Crayon => &[Roughness, Grain, Dryness],
            LineStyle::Watercolor => &[Roughness, Grain, Density],
            LineStyle::OilPaint => &[Wobble, Roughness, Grain, Density],
            LineStyle::Engraved => &[Density],
        }
    }

    /// Whether the style is drawn with randomness, which [`LineParams::variation`] reseeds.
    pub fn varies(self) -> bool {
        !matches!(
            self,
            LineStyle::Plain
                | LineStyle::Round
                | LineStyle::Outline
                | LineStyle::Fountain
                | LineStyle::Highlighter
                | LineStyle::Engraved
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn params_go_to_words_and_back() {
        let mut p = LineParams::default();
        assert_eq!(p.to_words(), "");
        assert_eq!(LineParams::from_words(p.to_words().split_whitespace()), p);
        p.wobble = 1.5;
        p.nib_angle = -20.0;
        p.variation = 7;
        assert_eq!(p.to_words(), "wobble=1.5 nib_angle=-20 variation=7");
        assert_eq!(LineParams::from_words(p.to_words().split_whitespace()), p);
        // Out of range is kept in range; what does not read is skipped.
        let q = LineParams::from_words(["density=99", "taper=x", "grain=NaN", "bogus=1", "nonsense"]);
        assert_eq!(q.density, 4.0);
        assert_eq!((q.taper, q.grain), (1.0, 1.0));
    }

    #[test]
    fn styles_list_the_values_they_read() {
        for style in LineStyle::ALL {
            let params = style.params();
            let unique: std::collections::HashSet<_> = params.iter().collect();
            assert_eq!(unique.len(), params.len(), "{style:?}");
        }
        assert!(LineStyle::Plain.params().is_empty() && !LineStyle::Plain.varies());
        assert!(LineStyle::Fountain.params().contains(&Param::NibAngle));
        assert!(LineStyle::Chalk.varies());
    }

    #[test]
    fn names_go_back_to_their_looks() {
        for look in LineStyle::ALL {
            assert_eq!(LineStyle::from_name(look.name()), Some(look));
            assert_eq!(LineStyle::from_name(&format!(" {} ", look.name().to_uppercase())), Some(look));
            let json = serde_json::to_string(&look).unwrap();
            assert_eq!(json, format!("\"{}\"", look.name()), "saved by the same name");
        }
        assert_eq!(LineStyle::from_name("crayola"), None);
    }

    /// A look a newer version added reads as plain, alone and on a saved bond, so the molecule
    /// still reads; the looks this version knows read as themselves.
    #[test]
    fn a_look_this_version_does_not_know_reads_plain() {
        assert_eq!(serde_json::from_str::<LineStyle>(r#""sketchy""#).unwrap(), LineStyle::Plain);
        assert_eq!(serde_json::from_str::<LineStyle>(r#""chalk""#).unwrap(), LineStyle::Chalk);
        let mut mol = super::super::Molecule::default();
        let a = mol.add_atom("C".into(), [0.0, 0.0], 0);
        let b = mol.add_atom("C".into(), [1.5, 0.0], 0);
        let id = mol.add_bond(a, b, super::super::BondOrder::Double);
        mol.bond_by_id_mut(id).unwrap().line_style = LineStyle::Chalk;
        let saved = serde_json::to_string(&mol).unwrap().replace(r#""chalk""#, r#""sketchy""#);
        let back: super::super::Molecule = serde_json::from_str(&saved).unwrap();
        let bond = back.bond_by_id(id).unwrap();
        assert_eq!(bond.line_style, LineStyle::Plain);
        assert_eq!(bond.order, super::super::BondOrder::Double);
    }

    /// Each look's discriminant, which seeds its noise, is its place in `ALL`, `Plain` 0: the
    /// order the variants are declared in (`Plain` last, for `#[serde(other)]`) changes nothing
    /// drawn.
    #[test]
    fn each_look_keeps_its_discriminant() {
        for (k, look) in LineStyle::ALL.into_iter().enumerate() {
            assert_eq!(look as usize, k, "{look:?}");
        }
    }

    #[test]
    fn a_bond_saved_without_a_look_reads_plain_and_a_plain_one_saves_none() {
        let mut mol = super::super::Molecule::default();
        let a = mol.add_atom("C".into(), [0.0, 0.0], 0);
        let b = mol.add_atom("C".into(), [1.5, 0.0], 0);
        let id = mol.add_bond(a, b, super::super::BondOrder::Single);
        let plain = serde_json::to_string(&mol).unwrap();
        assert!(!plain.contains("line_style") && !plain.contains("underlay"), "{plain}");
        let bond = mol.bond_by_id_mut(id).unwrap();
        bond.line_style = LineStyle::Chalk;
        bond.underlay = Some([1, 2, 3, 4]);
        let chalk = serde_json::to_string(&mol).unwrap();
        assert!(chalk.contains(r#""line_style":"chalk""#), "{chalk}");
        let back: super::super::Molecule = serde_json::from_str(&chalk).unwrap();
        assert_eq!(back.bond_by_id(id).unwrap().line_style, LineStyle::Chalk);
        assert_eq!(back.bond_by_id(id).unwrap().underlay, Some([1, 2, 3, 4]));
        let back: super::super::Molecule = serde_json::from_str(&plain).unwrap();
        assert_eq!(back.bond_by_id(id).unwrap().line_style, LineStyle::Plain);
        assert_eq!(back.bond_by_id(id).unwrap().underlay, None);
    }
}
