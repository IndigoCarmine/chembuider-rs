//! How a bond's lines are drawn ([`StrokeLook`]): plainly, as ChemDraw draws them, or as a
//! technical pen, a fountain pen, a brush, a pencil, a ballpoint, chalk or an engraving would.
//!
//! The look is only drawing: it does not change the bond's chemistry, its colour or its width.
//! The scene ([`crate::widget::scene`]) turns each look into plain lines and polygons, so every
//! picture of the structure (the canvas, SVG, PNG, EMF) draws it alike; the hand-drawn looks
//! wobble by a fixed pseudo-random sequence of the bond's id, so the same drawing looks the same
//! every time and on every platform.

use serde::{Deserialize, Serialize};

/// How a bond's lines are drawn ([`Bond::look`](super::Bond::look)).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StrokeLook {
    /// Straight lines with square ends, as ChemDraw draws them.
    #[default]
    Plain,
    /// Lines with round ends, so that the bonds meeting at an atom join in a curve.
    Round,
    /// Each line drawn as its two edges, hollow between them (a double stroke).
    Outline,
    /// A fountain pen: round ends, and a drop of ink where bonds meet at an atom.
    Ink,
    /// A brush: each line swells in the middle and tapers to its ends.
    Brush,
    /// A pencil: each line goes over two or three times, faintly and not quite straight.
    Pencil,
    /// A ballpoint: one thin line that is not quite straight.
    Ballpoint,
    /// Chalk: each line broken into rough, uneven pieces.
    Chalk,
    /// An engraving: the line with fine hatching along one side of it.
    Engraved,
}

impl StrokeLook {
    /// Every look, [`Plain`](Self::Plain) first.
    pub const ALL: [StrokeLook; 9] = [
        StrokeLook::Plain,
        StrokeLook::Round,
        StrokeLook::Outline,
        StrokeLook::Ink,
        StrokeLook::Brush,
        StrokeLook::Pencil,
        StrokeLook::Ballpoint,
        StrokeLook::Chalk,
        StrokeLook::Engraved,
    ];

    pub fn is_plain(&self) -> bool {
        *self == StrokeLook::Plain
    }

    /// The look's name as it is saved (in JSON and in a CDX object tag): `"round"`, `"ink"`, ….
    pub fn name(self) -> &'static str {
        match self {
            StrokeLook::Plain => "plain",
            StrokeLook::Round => "round",
            StrokeLook::Outline => "outline",
            StrokeLook::Ink => "ink",
            StrokeLook::Brush => "brush",
            StrokeLook::Pencil => "pencil",
            StrokeLook::Ballpoint => "ballpoint",
            StrokeLook::Chalk => "chalk",
            StrokeLook::Engraved => "engraved",
        }
    }

    /// The look named `name` ([`name`](Self::name)), case and surrounding space ignored.
    pub fn from_name(name: &str) -> Option<Self> {
        let name = name.trim();
        Self::ALL.into_iter().find(|l| l.name().eq_ignore_ascii_case(name))
    }

    /// Whether lines in this look are drawn by hand: not quite straight, from the bond's own
    /// pseudo-random sequence.
    pub fn is_hand_drawn(self) -> bool {
        matches!(self, StrokeLook::Pencil | StrokeLook::Ballpoint | StrokeLook::Chalk)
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
        assert_eq!(StrokeLook::from_name("crayon"), None);
    }

    #[test]
    fn a_bond_saved_without_a_look_reads_plain_and_a_plain_one_saves_none() {
        let mut mol = super::super::Molecule::default();
        let a = mol.add_atom("C".into(), [0.0, 0.0], 0);
        let b = mol.add_atom("C".into(), [1.5, 0.0], 0);
        let id = mol.add_bond(a, b, super::super::BondOrder::Single);
        let plain = serde_json::to_string(&mol).unwrap();
        assert!(!plain.contains("look"), "{plain}");
        mol.bond_by_id_mut(id).unwrap().look = StrokeLook::Chalk;
        let chalk = serde_json::to_string(&mol).unwrap();
        assert!(chalk.contains(r#""look":"chalk""#), "{chalk}");
        let back: super::super::Molecule = serde_json::from_str(&chalk).unwrap();
        assert_eq!(back.bond_by_id(id).unwrap().look, StrokeLook::Chalk);
        let back: super::super::Molecule = serde_json::from_str(&plain).unwrap();
        assert_eq!(back.bond_by_id(id).unwrap().look, StrokeLook::Plain);
    }
}
