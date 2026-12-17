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
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LineStyle {
    /// Straight lines with square ends, as ChemDraw draws them.
    #[default]
    Plain,
    /// Lines with round ends, so that the bonds meeting at an atom join in a curve (a technical
    /// pen).
    Round,
    /// Each line drawn as its two edges, hollow between them (a double stroke).
    Outline,
    /// A fountain pen: a slanted nib swept along the line, broad across it and fine along it,
    /// and a drop of ink where bonds meet.
    Fountain,
    /// A brush pen: a line whose width follows the pressure, tapering to its free ends.
    BrushPen,
    /// An ink brush (毛筆): many bristles side by side, the outer ones running dry towards the
    /// end of the stroke.
    InkBrush,
    /// An ink pen: a line whose width follows the pressure, its edges a little ragged where the
    /// ink bled into the paper.
    InkPen,
    /// A pencil: several fine, faint paths along the line, each a little off it.
    Pencil,
    /// A coloured pencil: layers of strokes whose strength varies along them, as wax on grain.
    ColoredPencil,
    /// A ballpoint: one line of a fixed width.
    Ballpoint,
    /// Chalk: particles scattered along the line, thickest at its middle.
    Chalk,
    /// A crayon: a broad line with the paper's texture showing through it.
    Crayon,
    /// Watercolour: translucent layers with uneven edges, the pigment pooled at them.
    Watercolor,
    /// Oil paint: bristle marks side by side, each a little lighter or darker than the paint.
    OilPaint,
    /// A highlighter: a broad translucent band with slanted (chisel) ends.
    Highlighter,
    /// An engraving: the line with fine hatching along one side of it.
    Engraved,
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

#[cfg(test)]
mod tests {
    use super::*;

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
