//! How a bond's lines are drawn ([`StrokeLook`]): plainly, as ChemDraw draws them, or as a pen,
//! a brush, a pencil, chalk, a crayon, paint, a highlighter or an engraving would.
//!
//! The look is only drawing: it does not change the bond's chemistry, its colour or its width.
//! The scene ([`crate::widget::scene`]) turns each look into plain lines and polygons, so every
//! picture of the structure (the canvas, SVG, PNG, EMF) draws it alike; the hand-drawn looks
//! vary by a fixed pseudo-random sequence of the bond's id, so the same drawing looks the same
//! every time and on every platform.

use serde::{Deserialize, Serialize};

/// How a bond's lines are drawn ([`Bond::look`](super::Bond::look)). Each drawing tool is drawn
/// by its own method (see `widget::stroke_look`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StrokeLook {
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

impl StrokeLook {
    /// Every look, [`Plain`](Self::Plain) first.
    pub const ALL: [StrokeLook; 16] = [
        StrokeLook::Plain,
        StrokeLook::Round,
        StrokeLook::Outline,
        StrokeLook::Fountain,
        StrokeLook::BrushPen,
        StrokeLook::InkBrush,
        StrokeLook::InkPen,
        StrokeLook::Pencil,
        StrokeLook::ColoredPencil,
        StrokeLook::Ballpoint,
        StrokeLook::Chalk,
        StrokeLook::Crayon,
        StrokeLook::Watercolor,
        StrokeLook::OilPaint,
        StrokeLook::Highlighter,
        StrokeLook::Engraved,
    ];

    pub fn is_plain(&self) -> bool {
        *self == StrokeLook::Plain
    }

    /// The look's name as it is saved (in JSON and in a CDX object tag): `"fountain"`,
    /// `"colored_pencil"`, ….
    pub fn name(self) -> &'static str {
        match self {
            StrokeLook::Plain => "plain",
            StrokeLook::Round => "round",
            StrokeLook::Outline => "outline",
            StrokeLook::Fountain => "fountain",
            StrokeLook::BrushPen => "brush_pen",
            StrokeLook::InkBrush => "ink_brush",
            StrokeLook::InkPen => "ink_pen",
            StrokeLook::Pencil => "pencil",
            StrokeLook::ColoredPencil => "colored_pencil",
            StrokeLook::Ballpoint => "ballpoint",
            StrokeLook::Chalk => "chalk",
            StrokeLook::Crayon => "crayon",
            StrokeLook::Watercolor => "watercolor",
            StrokeLook::OilPaint => "oil_paint",
            StrokeLook::Highlighter => "highlighter",
            StrokeLook::Engraved => "engraved",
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
        for look in StrokeLook::ALL {
            assert_eq!(StrokeLook::from_name(look.name()), Some(look));
            assert_eq!(StrokeLook::from_name(&format!(" {} ", look.name().to_uppercase())), Some(look));
            let json = serde_json::to_string(&look).unwrap();
            assert_eq!(json, format!("\"{}\"", look.name()), "saved by the same name");
        }
        assert_eq!(StrokeLook::from_name("crayola"), None);
    }

    #[test]
    fn a_bond_saved_without_a_look_reads_plain_and_a_plain_one_saves_none() {
        let mut mol = super::super::Molecule::default();
        let a = mol.add_atom("C".into(), [0.0, 0.0], 0);
        let b = mol.add_atom("C".into(), [1.5, 0.0], 0);
        let id = mol.add_bond(a, b, super::super::BondOrder::Single);
        let plain = serde_json::to_string(&mol).unwrap();
        assert!(!plain.contains("look") && !plain.contains("underlay"), "{plain}");
        let bond = mol.bond_by_id_mut(id).unwrap();
        bond.look = StrokeLook::Chalk;
        bond.underlay = Some([1, 2, 3, 4]);
        let chalk = serde_json::to_string(&mol).unwrap();
        assert!(chalk.contains(r#""look":"chalk""#), "{chalk}");
        let back: super::super::Molecule = serde_json::from_str(&chalk).unwrap();
        assert_eq!(back.bond_by_id(id).unwrap().look, StrokeLook::Chalk);
        assert_eq!(back.bond_by_id(id).unwrap().underlay, Some([1, 2, 3, 4]));
        let back: super::super::Molecule = serde_json::from_str(&plain).unwrap();
        assert_eq!(back.bond_by_id(id).unwrap().look, StrokeLook::Plain);
        assert_eq!(back.bond_by_id(id).unwrap().underlay, None);
    }
}
