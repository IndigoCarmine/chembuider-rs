//! Designs: ready-made looks for a structure on a slide or in a graphical abstract (TOC), each
//! a bond look ([`StrokeLook`]), a line width, an ink and a label face, with now and then a
//! sparing accent colour or a soft underlay.
//!
//! A design is applied once ([`Design::apply`]): it sets the bonds' and atoms' own formatting
//! (colour, width, look, label face, the structure's shadow), the same formatting the editor's
//! format menu sets one by one. So every picture of the structure and every file it is saved
//! in keeps it, and ChemDraw shows all of it but the look. Atoms and bonds drawn afterwards
//! are not in it until it is applied again.

use super::{Molecule, Shadow, StrokeLook};
use crate::widget::fonts::FontName;
use std::collections::HashSet;

/// How a design colours what it does not leave in its ink.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Accent {
    /// Everything in the ink.
    None,
    /// The labels of these elements in their colour; the rest in the ink.
    Labels(&'static [(&'static str, [u8; 4])]),
    /// As `Labels`, and the bonds to an atom of these elements in their colour too.
    LabelsAndBonds { labels: &'static [(&'static str, [u8; 4])], bonds: &'static [(&'static str, [u8; 4])] },
    /// Every bond and label in a colour from `from` (at the structure's left) to `to` (at its
    /// right), by where its middle is.
    Gradient { from: [u8; 4], to: [u8; 4] },
}

/// A ready-made look for structures ([module docs](self)).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Design {
    /// A name that never changes, for settings and the app's commands: `"classic_editorial"`.
    pub id: &'static str,
    /// Its place in the list, from 1.
    pub number: u8,
    /// Its name in English: "Classic editorial".
    pub name: &'static str,
    /// How the bonds' lines are drawn.
    pub look: StrokeLook,
    /// The bonds' line width, in points.
    pub width: f32,
    /// The colour of the bonds and labels an accent leaves alone (straight RGBA).
    pub ink: [u8; 4],
    pub accent: Accent,
    /// Whether the labels are bold.
    pub bold: bool,
    /// The labels' font; `None` keeps the document's.
    pub font: Option<&'static str>,
    /// A marker's translucent band under the bonds' lines (straight RGBA,
    /// [`Bond::underlay`](super::Bond::underlay)); `None` takes any band away.
    pub underlay: Option<[u8; 4]>,
    /// The structure's drop shadow, as a soft glow (a watercolour's wash); `None` takes any
    /// shadow away.
    pub shadow: Option<Shadow>,
}

const BLACK: [u8; 4] = [0, 0, 0, 255];
const CHARCOAL: [u8; 4] = [45, 45, 48, 255];
const NAVY: [u8; 4] = [18, 32, 82, 255];
const DEEP_BLUE: [u8; 4] = [22, 64, 128, 255];

const ELEMENT: &[(&str, [u8; 4])] = &[("N", [37, 99, 235, 255]), ("O", [214, 48, 39, 255]), ("S", [202, 138, 4, 255])];
const DUOTONE: &[(&str, [u8; 4])] = &[("N", [20, 150, 145, 255]), ("O", [232, 106, 96, 255])];
const PASTEL_LABELS: &[(&str, [u8; 4])] = &[("O", [236, 120, 112, 255])];
const PASTEL_BONDS: &[(&str, [u8; 4])] = &[("N", [70, 182, 172, 255])];
const PENCIL_COLOURS: &[(&str, [u8; 4])] = &[("N", [58, 92, 168, 255]), ("O", [178, 72, 58, 255])];
const MARKER_LABELS: &[(&str, [u8; 4])] = &[("O", [205, 112, 90, 255])];
const WATERCOLOR_BONDS: &[(&str, [u8; 4])] = &[("O", [226, 140, 112, 255])];

/// What a design is unless it says otherwise: plain black lines of ChemDraw's width, labels in
/// Arial, no accent, no underlay, no shadow.
const BASE: Design = Design {
    id: "",
    number: 0,
    name: "",
    look: StrokeLook::Plain,
    width: 0.6,
    ink: BLACK,
    accent: Accent::None,
    bold: false,
    font: Some("Arial"),
    underlay: None,
    shadow: None,
};

/// Every design, in its order: first the graphic ones, then those drawn as a tool draws.
pub const DESIGNS: [Design; 26] = [
    Design { id: "classic_editorial", number: 1, name: "Classic editorial", width: 1.0, bold: true, ..BASE },
    Design { id: "monoline", number: 2, name: "Monoline", width: 0.45, font: Some("Segoe UI"), ..BASE },
    Design {
        id: "bold_geometry",
        number: 3,
        name: "Bold geometry",
        look: StrokeLook::Round,
        width: 1.7,
        ink: NAVY,
        bold: true,
        ..BASE
    },
    Design {
        id: "element_accent",
        number: 4,
        name: "Element accent",
        width: 0.9,
        ink: CHARCOAL,
        accent: Accent::Labels(ELEMENT),
        ..BASE
    },
    Design {
        id: "duotone",
        number: 5,
        name: "Duotone",
        width: 0.9,
        ink: NAVY,
        accent: Accent::Labels(DUOTONE),
        ..BASE
    },
    Design {
        id: "pastel_accents",
        number: 6,
        name: "Pastel accents",
        width: 0.9,
        ink: [62, 66, 78, 255],
        accent: Accent::LabelsAndBonds { labels: PASTEL_LABELS, bonds: PASTEL_BONDS },
        ..BASE
    },
    Design {
        id: "rounded_bonds",
        number: 7,
        name: "Rounded bonds",
        look: StrokeLook::Round,
        width: 1.5,
        ink: DEEP_BLUE,
        bold: true,
        ..BASE
    },
    Design {
        id: "double_stroke",
        number: 8,
        name: "Double stroke",
        look: StrokeLook::Outline,
        width: 1.6,
        ink: NAVY,
        font: Some("Times New Roman"),
        ..BASE
    },
    Design {
        id: "serif_chemistry",
        number: 9,
        name: "Serif chemistry",
        width: 0.75,
        font: Some("Times New Roman"),
        ..BASE
    },
    Design {
        id: "gradient_ink",
        number: 10,
        name: "Gradient ink",
        width: 1.0,
        ink: NAVY,
        accent: Accent::Gradient { from: [16, 38, 102, 255], to: [32, 170, 214, 255] },
        bold: true,
        ..BASE
    },
    Design {
        id: "graphite_pencil",
        number: 11,
        name: "Graphite pencil",
        look: StrokeLook::Pencil,
        width: 0.8,
        ink: [64, 64, 64, 255],
        ..BASE
    },
    Design {
        id: "colored_pencil",
        number: 12,
        name: "Colored pencil",
        look: StrokeLook::ColoredPencil,
        width: 0.8,
        ink: [70, 78, 96, 255],
        accent: Accent::Labels(PENCIL_COLOURS),
        ..BASE
    },
    Design { id: "technical_pen", number: 13, name: "Technical pen", look: StrokeLook::Round, width: 0.7, ..BASE },
    Design {
        id: "fountain_pen",
        number: 14,
        name: "Fountain pen",
        look: StrokeLook::Fountain,
        width: 0.8,
        ink: [20, 26, 72, 255],
        ..BASE
    },
    Design {
        id: "brush_pen",
        number: 15,
        name: "Brush pen",
        look: StrokeLook::BrushPen,
        width: 1.4,
        bold: true,
        ..BASE
    },
    Design {
        id: "ballpoint",
        number: 16,
        name: "Ballpoint",
        look: StrokeLook::Ballpoint,
        width: 0.55,
        ink: [38, 40, 150, 255],
        ..BASE
    },
    Design {
        id: "alcohol_marker",
        number: 17,
        name: "Alcohol marker",
        width: 0.9,
        ink: [40, 40, 40, 255],
        accent: Accent::Labels(MARKER_LABELS),
        underlay: Some([110, 206, 186, 110]),
        ..BASE
    },
    Design { id: "chalk", number: 18, name: "Chalk", look: StrokeLook::Chalk, width: 1.0, ink: CHARCOAL, ..BASE },
    Design {
        id: "watercolor_ink",
        number: 19,
        name: "Watercolor ink",
        width: 0.8,
        ink: NAVY,
        accent: Accent::LabelsAndBonds { labels: &[], bonds: WATERCOLOR_BONDS },
        shadow: Some(Shadow { color: [110, 176, 232, 170], offset: [0.0, 0.0], blur: 0.22 }),
        ..BASE
    },
    Design {
        id: "engraved_ink",
        number: 20,
        name: "Engraved ink",
        look: StrokeLook::Engraved,
        width: 0.7,
        font: Some("Times New Roman"),
        ..BASE
    },
    Design {
        id: "ink_brush",
        number: 21,
        name: "Ink brush",
        look: StrokeLook::InkBrush,
        width: 1.7,
        bold: true,
        ..BASE
    },
    Design {
        id: "crayon",
        number: 22,
        name: "Crayon",
        look: StrokeLook::Crayon,
        width: 1.1,
        ink: [44, 78, 160, 255],
        ..BASE
    },
    Design {
        id: "watercolor",
        number: 23,
        name: "Watercolor",
        look: StrokeLook::Watercolor,
        width: 1.4,
        ink: [36, 104, 184, 255],
        ..BASE
    },
    Design {
        id: "oil_paint",
        number: 24,
        name: "Oil paint",
        look: StrokeLook::OilPaint,
        width: 1.6,
        ink: [70, 50, 40, 255],
        bold: true,
        ..BASE
    },
    Design {
        id: "highlighter",
        number: 25,
        name: "Highlighter",
        look: StrokeLook::Highlighter,
        width: 2.6,
        ink: [236, 72, 153, 255],
        accent: Accent::Labels(&[("N", [40, 40, 40, 255]), ("O", [40, 40, 40, 255])]),
        ..BASE
    },
    Design { id: "ink_pen", number: 26, name: "Ink pen", look: StrokeLook::InkPen, width: 0.9, ..BASE },
];

impl Design {
    /// The design whose [`id`](Self::id) is `id`.
    pub fn by_id(id: &str) -> Option<&'static Design> {
        DESIGNS.iter().find(|d| d.id == id)
    }

    /// Give the atoms `atoms` of `mol` and the bonds between two of them this design's
    /// formatting; with `shadow`, also the design's shadow (or none). Returns whether anything
    /// changed. Page objects (arrows, texts) are left as they are.
    pub fn apply(&self, mol: &mut Molecule, atoms: &HashSet<u32>, shadow: bool) -> bool {
        let before = (mol.atoms.clone(), mol.bonds.clone());
        let elements: std::collections::HashMap<u32, String> =
            mol.atoms.iter().filter(|a| atoms.contains(&a.id)).map(|a| (a.id, a.element.clone())).collect();
        let gradient = self.gradient_span(mol, atoms);
        let colour_at = |x: f32| match (self.accent, gradient) {
            (Accent::Gradient { from, to }, Some((left, span))) => mix(from, to, ((x - left) / span).clamp(0.0, 1.0)),
            _ => self.ink,
        };
        let label_accent = |element: &str| match self.accent {
            Accent::Labels(list) | Accent::LabelsAndBonds { labels: list, .. } => find(list, element),
            _ => None,
        };
        for bond in mol.bonds.iter_mut().filter(|b| atoms.contains(&b.begin) && atoms.contains(&b.end)) {
            let x = |id: u32| before.0.iter().find(|a| a.id == id).map_or(0.0, |a| a.pos[0]);
            let mut colour = colour_at((x(bond.begin) + x(bond.end)) * 0.5);
            if let Accent::LabelsAndBonds { bonds, .. } = self.accent
                && let Some(c) = [bond.begin, bond.end].iter().find_map(|id| find(bonds, &elements[id]))
            {
                colour = c;
            }
            bond.color = Some(colour);
            bond.width = Some(self.width);
            bond.look = self.look;
            bond.underlay = self.underlay;
        }
        for atom in mol.atoms.iter_mut().filter(|a| atoms.contains(&a.id)) {
            atom.color = Some(label_accent(&atom.element).unwrap_or_else(|| colour_at(atom.pos[0])));
            atom.label_style.bold = self.bold;
            atom.label_style.font = self.font.map(FontName::new);
            if shadow {
                atom.shadow = self.shadow;
            }
        }
        (mol.atoms.as_slice(), mol.bonds.as_slice()) != (before.0.as_slice(), before.1.as_slice())
    }

    /// For a gradient, the left edge of `atoms` and how wide they span (at least a little).
    fn gradient_span(&self, mol: &Molecule, atoms: &HashSet<u32>) -> Option<(f32, f32)> {
        if !matches!(self.accent, Accent::Gradient { .. }) {
            return None;
        }
        let xs = mol.atoms.iter().filter(|a| atoms.contains(&a.id)).map(|a| a.pos[0]);
        let (lo, hi) = xs.fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), x| (lo.min(x), hi.max(x)));
        (lo <= hi).then(|| (lo, (hi - lo).max(1e-3)))
    }
}

/// The colour `list` gives `element`.
fn find(list: &[(&str, [u8; 4])], element: &str) -> Option<[u8; 4]> {
    list.iter().find(|(e, _)| *e == element).map(|(_, c)| *c)
}

/// `t` of the way from `a` to `b`, channel by channel.
fn mix(a: [u8; 4], b: [u8; 4], t: f32) -> [u8; 4] {
    std::array::from_fn(|i| (f32::from(a[i]) + (f32::from(b[i]) - f32::from(a[i])) * t).round() as u8)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::molecule::BondOrder;

    /// A methylamine-like chain C–N–C=O and, apart, a lone C–C.
    fn sample() -> (Molecule, HashSet<u32>, Vec<u32>) {
        let mut m = Molecule::default();
        let c1 = m.add_atom("C".into(), [0.0, 0.0], 0);
        let n = m.add_atom("N".into(), [1.3, 0.75], 0);
        let c2 = m.add_atom("C".into(), [2.6, 0.0], 0);
        let o = m.add_atom("O".into(), [3.9, 0.75], 0);
        m.add_bond(c1, n, BondOrder::Single);
        m.add_bond(n, c2, BondOrder::Single);
        m.add_bond(c2, o, BondOrder::Double);
        let x = m.add_atom("C".into(), [10.0, 0.0], 0);
        let y = m.add_atom("C".into(), [11.5, 0.0], 0);
        m.add_bond(x, y, BondOrder::Single);
        (m, [c1, n, c2, o].into_iter().collect(), vec![c1, n, c2, o, x, y])
    }

    #[test]
    fn the_designs_are_numbered_in_order_with_unique_ids() {
        for (i, d) in DESIGNS.iter().enumerate() {
            assert_eq!(usize::from(d.number), i + 1);
            assert_eq!(Design::by_id(d.id), Some(d));
            assert!(super::super::Bond::WIDTH_RANGE.contains(&d.width), "{}", d.id);
        }
        let ids: HashSet<&str> = DESIGNS.iter().map(|d| d.id).collect();
        assert_eq!(ids.len(), DESIGNS.len());
        // Every look is some design's.
        for look in StrokeLook::ALL {
            assert!(DESIGNS.iter().any(|d| d.look == look), "{look:?}");
        }
    }

    #[test]
    fn a_design_formats_only_the_atoms_given_and_the_bonds_between_them() {
        let (mut m, atoms, all) = sample();
        let design = Design::by_id("fountain_pen").unwrap();
        assert!(design.apply(&mut m, &atoms, true));
        for b in &m.bonds {
            let inside = atoms.contains(&b.begin) && atoms.contains(&b.end);
            assert_eq!(b.look == StrokeLook::Fountain, inside);
            assert_eq!(b.width == Some(design.width), inside);
            assert_eq!(b.color == Some(design.ink), inside);
        }
        for a in &m.atoms {
            assert_eq!(a.color.is_some(), atoms.contains(&a.id));
        }
        assert_eq!(m.atoms.len(), all.len());
        // A second time changes nothing.
        assert!(!design.apply(&mut m, &atoms, true));
    }

    #[test]
    fn accents_colour_the_elements_labels_and_bonds() {
        let (mut m, atoms, ids) = sample();
        let element = Design::by_id("element_accent").unwrap();
        element.apply(&mut m, &atoms, true);
        let colour = |m: &Molecule, id: u32| m.atom_by_id(id).unwrap().color;
        assert_eq!(colour(&m, ids[1]), find(ELEMENT, "N"));
        assert_eq!(colour(&m, ids[3]), find(ELEMENT, "O"));
        assert_eq!(colour(&m, ids[0]), Some(element.ink));
        assert!(m.bonds.iter().filter(|b| atoms.contains(&b.begin)).all(|b| b.color == Some(element.ink)));

        let pastel = Design::by_id("pastel_accents").unwrap();
        pastel.apply(&mut m, &atoms, true);
        let to_n: Vec<_> = m.bonds.iter().filter(|b| b.begin == ids[1] || b.end == ids[1]).collect();
        assert_eq!(to_n.len(), 2);
        assert!(to_n.iter().all(|b| b.color == find(PASTEL_BONDS, "N")));
        let c_o = m.bonds.iter().find(|b| b.end == ids[3]).unwrap();
        assert_eq!(c_o.color, Some(pastel.ink));
    }

    #[test]
    fn a_gradient_runs_from_left_to_right() {
        let (mut m, atoms, ids) = sample();
        let design = Design::by_id("gradient_ink").unwrap();
        design.apply(&mut m, &atoms, true);
        let Accent::Gradient { from, to } = design.accent else { unreachable!() };
        assert_eq!(m.atom_by_id(ids[0]).unwrap().color, Some(from));
        assert_eq!(m.atom_by_id(ids[3]).unwrap().color, Some(to));
        let blue = |id: u32| m.bonds.iter().find(|b| b.begin == id).unwrap().color.unwrap()[2];
        assert!(blue(ids[0]) < blue(ids[1]) && blue(ids[1]) < blue(ids[2]));
    }

    #[test]
    fn labels_take_the_face_and_a_design_sets_or_clears_the_shadow() {
        let (mut m, atoms, ids) = sample();
        m.atom_by_id_mut(ids[1]).unwrap().label_style.size = Some(14.0);
        Design::by_id("watercolor_ink").unwrap().apply(&mut m, &atoms, true);
        let n = m.atom_by_id(ids[1]).unwrap();
        assert!(n.shadow.is_some());
        assert_eq!(n.label_style.font.map(|f| f.as_str()), Some("Arial"));
        assert_eq!(n.label_style.size, Some(14.0), "the size is the label's own");
        Design::by_id("serif_chemistry").unwrap().apply(&mut m, &atoms, false);
        assert!(m.atom_by_id(ids[1]).unwrap().shadow.is_some(), "kept without `shadow`");
        Design::by_id("brush_pen").unwrap().apply(&mut m, &atoms, true);
        let n = m.atom_by_id(ids[1]).unwrap();
        assert!(n.shadow.is_none() && n.label_style.bold);
    }
}
