//! Designs for a structure on a slide or in a graphical abstract (TOC), in two independent
//! parts and the presets made of them:
//!
//! - a **line style** ([`LineStyle`]): how a bond's lines are computed — plain, rounded, a
//!   fountain pen's nib, a pencil's paths, chalk's particles, … (its own module);
//! - a **colour style** ([`ColorStyle`]): what colours the bonds and labels take — an ink, an
//!   accent for some elements or a gradient, a marker's band under the lines, a glow;
//! - a **preset design** ([`PresetDesign`]): a line style and a colour style, with the line
//!   width and the label face that suit them.
//!
//! Each is applied once to atoms of a drawing (`apply`): it sets the bonds' and atoms' own
//! formatting (colour, width, line style, band, label face, the structure's shadow), the same
//! formatting the editor's format menu sets one by one. So every picture of the structure and
//! every file it is saved in keeps it, and ChemDraw shows all of it but the line style and the
//! band. Atoms and bonds drawn afterwards are not in it until it is applied again.

use super::{LineStyle, Molecule, Shadow};
use crate::widget::fonts::FontName;
use std::collections::{HashMap, HashSet};

/// How a colour style colours what it does not leave in its ink.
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

/// The colours of a design ([module docs](self)): independent of how its lines are drawn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ColorStyle {
    /// A name that never changes, for settings and the app's commands: `"navy"`.
    pub id: &'static str,
    /// Its name in English: "Navy".
    pub name: &'static str,
    /// The colour of the bonds and labels an accent leaves alone (straight RGBA).
    pub ink: [u8; 4],
    pub accent: Accent,
    /// A marker's translucent band under the bonds' lines (straight RGBA,
    /// [`Bond::underlay`](super::Bond::underlay)); `None` takes any band away.
    pub underlay: Option<[u8; 4]>,
    /// A soft glow about the structure (its shadow, unmoved and blurred: a watercolour's
    /// wash). `None` leaves the structure's shadow as it is; a preset takes it away.
    pub glow: Option<Shadow>,
}

/// A ready-made design ([module docs](self)): a line style and a colour style, with a line
/// width and a label face.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PresetDesign {
    /// A name that never changes, for settings and the app's commands: `"classic_editorial"`.
    pub id: &'static str,
    /// Its place in the list, from 1.
    pub number: u8,
    /// Its name in English: "Classic editorial".
    pub name: &'static str,
    /// How the bonds' lines are drawn.
    pub line: LineStyle,
    /// What colours they and the labels take.
    pub color: &'static ColorStyle,
    /// The bonds' line width, in points.
    pub width: f32,
    /// Whether the labels are bold.
    pub bold: bool,
    /// The labels' font; `None` keeps the document's.
    pub font: Option<&'static str>,
}

// ─── Colour styles ────────────────────────────────────────────────────────────

/// What a colour style is unless it says otherwise: black, no accent, band or glow.
const PLAIN: ColorStyle =
    ColorStyle { id: "", name: "", ink: [0, 0, 0, 255], accent: Accent::None, underlay: None, glow: None };

pub const BLACK: ColorStyle = ColorStyle { id: "black", name: "Black", ..PLAIN };
pub const CHARCOAL: ColorStyle = ColorStyle { id: "charcoal", name: "Charcoal", ink: [45, 45, 48, 255], ..PLAIN };
pub const NAVY: ColorStyle = ColorStyle { id: "navy", name: "Navy", ink: [18, 32, 82, 255], ..PLAIN };
pub const DEEP_BLUE: ColorStyle = ColorStyle { id: "deep_blue", name: "Deep blue", ink: [22, 64, 128, 255], ..PLAIN };
pub const ELEMENT_ACCENT: ColorStyle = ColorStyle {
    id: "element_accent",
    name: "Element accent",
    ink: [45, 45, 48, 255],
    accent: Accent::Labels(&[("N", [37, 99, 235, 255]), ("O", [214, 48, 39, 255]), ("S", [202, 138, 4, 255])]),
    ..PLAIN
};
pub const DUOTONE: ColorStyle = ColorStyle {
    id: "duotone",
    name: "Duotone",
    ink: [18, 32, 82, 255],
    accent: Accent::Labels(&[("N", [20, 150, 145, 255]), ("O", [232, 106, 96, 255])]),
    ..PLAIN
};
pub const PASTEL: ColorStyle = ColorStyle {
    id: "pastel",
    name: "Pastel accents",
    ink: [62, 66, 78, 255],
    accent: Accent::LabelsAndBonds { labels: &[("O", [236, 120, 112, 255])], bonds: &[("N", [70, 182, 172, 255])] },
    ..PLAIN
};
pub const GRADIENT_INK: ColorStyle = ColorStyle {
    id: "gradient_ink",
    name: "Gradient ink",
    ink: [18, 32, 82, 255],
    accent: Accent::Gradient { from: [16, 38, 102, 255], to: [32, 170, 214, 255] },
    ..PLAIN
};
pub const GRAPHITE: ColorStyle = ColorStyle { id: "graphite", name: "Graphite", ink: [64, 64, 64, 255], ..PLAIN };
pub const COLORED_PENCIL: ColorStyle = ColorStyle {
    id: "colored_pencil",
    name: "Colored pencil",
    ink: [70, 78, 96, 255],
    accent: Accent::Labels(&[("N", [58, 92, 168, 255]), ("O", [178, 72, 58, 255])]),
    ..PLAIN
};
pub const FOUNTAIN_INK: ColorStyle =
    ColorStyle { id: "fountain_ink", name: "Fountain ink", ink: [20, 26, 72, 255], ..PLAIN };
pub const BALLPOINT_BLUE: ColorStyle =
    ColorStyle { id: "ballpoint_blue", name: "Ballpoint blue", ink: [38, 40, 150, 255], ..PLAIN };
pub const MARKER: ColorStyle = ColorStyle {
    id: "marker",
    name: "Marker",
    ink: [40, 40, 40, 255],
    accent: Accent::Labels(&[("O", [205, 112, 90, 255])]),
    underlay: Some([110, 206, 186, 110]),
    ..PLAIN
};
pub const WATERCOLOR_GLOW: ColorStyle = ColorStyle {
    id: "watercolor_glow",
    name: "Watercolor glow",
    ink: [18, 32, 82, 255],
    accent: Accent::LabelsAndBonds { labels: &[], bonds: &[("O", [226, 140, 112, 255])] },
    glow: Some(Shadow { color: [110, 176, 232, 170], offset: [0.0, 0.0], blur: 0.22 }),
    ..PLAIN
};
pub const CRAYON_BLUE: ColorStyle =
    ColorStyle { id: "crayon_blue", name: "Crayon blue", ink: [44, 78, 160, 255], ..PLAIN };
pub const WATERCOLOR_BLUE: ColorStyle =
    ColorStyle { id: "watercolor_blue", name: "Watercolor blue", ink: [36, 104, 184, 255], ..PLAIN };
pub const UMBER: ColorStyle = ColorStyle { id: "umber", name: "Umber", ink: [70, 50, 40, 255], ..PLAIN };
pub const HIGHLIGHTER_PINK: ColorStyle = ColorStyle {
    id: "highlighter_pink",
    name: "Highlighter pink",
    ink: [236, 72, 153, 255],
    accent: Accent::Labels(&[("N", [40, 40, 40, 255]), ("O", [40, 40, 40, 255])]),
    ..PLAIN
};

/// Every colour style, in its order.
pub const COLOR_STYLES: [&ColorStyle; 18] = [
    &BLACK,
    &CHARCOAL,
    &NAVY,
    &DEEP_BLUE,
    &ELEMENT_ACCENT,
    &DUOTONE,
    &PASTEL,
    &GRADIENT_INK,
    &GRAPHITE,
    &COLORED_PENCIL,
    &FOUNTAIN_INK,
    &BALLPOINT_BLUE,
    &MARKER,
    &WATERCOLOR_GLOW,
    &CRAYON_BLUE,
    &WATERCOLOR_BLUE,
    &UMBER,
    &HIGHLIGHTER_PINK,
];

impl ColorStyle {
    /// The colour style whose [`id`](Self::id) is `id`.
    pub fn by_id(id: &str) -> Option<&'static ColorStyle> {
        COLOR_STYLES.into_iter().find(|c| c.id == id)
    }

    /// Give the atoms `atoms` of `mol` and the bonds between two of them these colours: the
    /// bonds' colour and band, the labels' colour, and the glow if there is one. Returns
    /// whether anything changed. Page objects (arrows, texts) are left as they are.
    pub fn apply(&self, mol: &mut Molecule, atoms: &HashSet<u32>) -> bool {
        let mut changed = paint(mol, atoms, self.ink, self.accent);
        for bond in mol.bonds.iter_mut().filter(|b| atoms.contains(&b.begin) && atoms.contains(&b.end)) {
            changed |= bond.underlay != self.underlay;
            bond.underlay = self.underlay;
        }
        if self.glow.is_some() {
            for atom in mol.atoms.iter_mut().filter(|a| atoms.contains(&a.id)) {
                changed |= atom.shadow != self.glow;
                atom.shadow = self.glow;
            }
        }
        changed
    }
}

/// Colour the atoms `atoms` of `mol` and the bonds between two of them: everything in `ink`,
/// but what `accent` colours otherwise (some elements' labels and bonds, or a gradient). Only
/// the colours: the bands, line styles and shadows stay. Returns whether anything changed.
pub fn paint(mol: &mut Molecule, atoms: &HashSet<u32>, ink: [u8; 4], accent: Accent) -> bool {
    let before = (mol.atoms.clone(), mol.bonds.clone());
    let at: HashMap<u32, (&str, f32)> =
        before.0.iter().filter(|a| atoms.contains(&a.id)).map(|a| (a.id, (a.element.as_str(), a.pos[0]))).collect();
    let span = match accent {
        Accent::Gradient { .. } => {
            let (lo, hi) =
                at.values().fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), &(_, x)| (lo.min(x), hi.max(x)));
            (lo <= hi).then(|| (lo, (hi - lo).max(1e-3)))
        }
        _ => None,
    };
    let colour_at = |x: f32| match (accent, span) {
        (Accent::Gradient { from, to }, Some((left, width))) => mix(from, to, ((x - left) / width).clamp(0.0, 1.0)),
        _ => ink,
    };
    let label_accent = |element: &str| match accent {
        Accent::Labels(list) | Accent::LabelsAndBonds { labels: list, .. } => find(list, element),
        _ => None,
    };
    for bond in mol.bonds.iter_mut() {
        let (Some(&(e1, x1)), Some(&(e2, x2))) = (at.get(&bond.begin), at.get(&bond.end)) else { continue };
        let mut colour = colour_at((x1 + x2) * 0.5);
        if let Accent::LabelsAndBonds { bonds, .. } = accent
            && let Some(c) = find(bonds, e1).or_else(|| find(bonds, e2))
        {
            colour = c;
        }
        bond.color = Some(colour);
    }
    for atom in mol.atoms.iter_mut().filter(|a| atoms.contains(&a.id)) {
        atom.color = Some(label_accent(&atom.element).unwrap_or_else(|| colour_at(atom.pos[0])));
    }
    (mol.atoms.as_slice(), mol.bonds.as_slice()) != (before.0.as_slice(), before.1.as_slice())
}

impl LineStyle {
    /// Give the bonds between two of `atoms` of `mol` this line style (their colours and widths
    /// stay as they are). Returns whether anything changed.
    pub fn apply(self, mol: &mut Molecule, atoms: &HashSet<u32>) -> bool {
        let mut changed = false;
        for bond in mol.bonds.iter_mut().filter(|b| atoms.contains(&b.begin) && atoms.contains(&b.end)) {
            changed |= bond.line_style != self;
            bond.line_style = self;
        }
        changed
    }
}

// ─── Preset designs ───────────────────────────────────────────────────────────

/// What a preset is unless it says otherwise: plain black lines of ChemDraw's width, labels in
/// Arial.
const BASE: PresetDesign = PresetDesign {
    id: "",
    number: 0,
    name: "",
    line: LineStyle::Plain,
    color: &BLACK,
    width: 0.6,
    bold: false,
    font: Some("Arial"),
};

/// Every preset design, in its order: first the graphic ones, then those drawn as a tool draws.
pub const PRESETS: [PresetDesign; 26] = [
    PresetDesign { id: "classic_editorial", number: 1, name: "Classic editorial", width: 1.0, bold: true, ..BASE },
    PresetDesign { id: "monoline", number: 2, name: "Monoline", width: 0.45, font: Some("Segoe UI"), ..BASE },
    PresetDesign {
        id: "bold_geometry",
        number: 3,
        name: "Bold geometry",
        line: LineStyle::Round,
        color: &NAVY,
        width: 1.7,
        bold: true,
        ..BASE
    },
    PresetDesign {
        id: "element_accent",
        number: 4,
        name: "Element accent",
        color: &ELEMENT_ACCENT,
        width: 0.9,
        ..BASE
    },
    PresetDesign { id: "duotone", number: 5, name: "Duotone", color: &DUOTONE, width: 0.9, ..BASE },
    PresetDesign { id: "pastel_accents", number: 6, name: "Pastel accents", color: &PASTEL, width: 0.9, ..BASE },
    PresetDesign {
        id: "rounded_bonds",
        number: 7,
        name: "Rounded bonds",
        line: LineStyle::Round,
        color: &DEEP_BLUE,
        width: 1.5,
        bold: true,
        ..BASE
    },
    PresetDesign {
        id: "double_stroke",
        number: 8,
        name: "Double stroke",
        line: LineStyle::Outline,
        color: &NAVY,
        width: 1.6,
        font: Some("Times New Roman"),
        ..BASE
    },
    PresetDesign {
        id: "serif_chemistry",
        number: 9,
        name: "Serif chemistry",
        width: 0.75,
        font: Some("Times New Roman"),
        ..BASE
    },
    PresetDesign {
        id: "gradient_ink",
        number: 10,
        name: "Gradient ink",
        color: &GRADIENT_INK,
        width: 1.0,
        bold: true,
        ..BASE
    },
    PresetDesign {
        id: "graphite_pencil",
        number: 11,
        name: "Graphite pencil",
        line: LineStyle::Pencil,
        color: &GRAPHITE,
        width: 0.8,
        ..BASE
    },
    PresetDesign {
        id: "colored_pencil",
        number: 12,
        name: "Colored pencil",
        line: LineStyle::ColoredPencil,
        color: &COLORED_PENCIL,
        width: 0.8,
        ..BASE
    },
    PresetDesign { id: "technical_pen", number: 13, name: "Technical pen", line: LineStyle::Round, width: 0.7, ..BASE },
    PresetDesign {
        id: "fountain_pen",
        number: 14,
        name: "Fountain pen",
        line: LineStyle::Fountain,
        color: &FOUNTAIN_INK,
        width: 0.8,
        ..BASE
    },
    PresetDesign {
        id: "brush_pen",
        number: 15,
        name: "Brush pen",
        line: LineStyle::BrushPen,
        width: 1.4,
        bold: true,
        ..BASE
    },
    PresetDesign {
        id: "ballpoint",
        number: 16,
        name: "Ballpoint",
        line: LineStyle::Ballpoint,
        color: &BALLPOINT_BLUE,
        width: 0.55,
        ..BASE
    },
    PresetDesign { id: "alcohol_marker", number: 17, name: "Alcohol marker", color: &MARKER, width: 0.9, ..BASE },
    PresetDesign {
        id: "chalk",
        number: 18,
        name: "Chalk",
        line: LineStyle::Chalk,
        color: &CHARCOAL,
        width: 1.0,
        ..BASE
    },
    PresetDesign {
        id: "watercolor_ink",
        number: 19,
        name: "Watercolor ink",
        color: &WATERCOLOR_GLOW,
        width: 0.8,
        ..BASE
    },
    PresetDesign {
        id: "engraved_ink",
        number: 20,
        name: "Engraved ink",
        line: LineStyle::Engraved,
        width: 0.7,
        font: Some("Times New Roman"),
        ..BASE
    },
    PresetDesign {
        id: "ink_brush",
        number: 21,
        name: "Ink brush",
        line: LineStyle::InkBrush,
        width: 1.7,
        bold: true,
        ..BASE
    },
    PresetDesign {
        id: "crayon",
        number: 22,
        name: "Crayon",
        line: LineStyle::Crayon,
        color: &CRAYON_BLUE,
        width: 1.1,
        ..BASE
    },
    PresetDesign {
        id: "watercolor",
        number: 23,
        name: "Watercolor",
        line: LineStyle::Watercolor,
        color: &WATERCOLOR_BLUE,
        width: 1.4,
        ..BASE
    },
    PresetDesign {
        id: "oil_paint",
        number: 24,
        name: "Oil paint",
        line: LineStyle::OilPaint,
        color: &UMBER,
        width: 1.6,
        bold: true,
        ..BASE
    },
    PresetDesign {
        id: "highlighter",
        number: 25,
        name: "Highlighter",
        line: LineStyle::Highlighter,
        color: &HIGHLIGHTER_PINK,
        width: 2.6,
        ..BASE
    },
    PresetDesign { id: "ink_pen", number: 26, name: "Ink pen", line: LineStyle::InkPen, width: 0.9, ..BASE },
];

impl PresetDesign {
    /// The preset whose [`id`](Self::id) is `id`.
    pub fn by_id(id: &str) -> Option<&'static PresetDesign> {
        PRESETS.iter().find(|d| d.id == id)
    }

    /// Give the atoms `atoms` of `mol` and the bonds between two of them this design: its
    /// colour style ([`ColorStyle::apply`]), its line style and width, its label face; with
    /// `shadow`, also the colour style's glow, or no shadow at all. Returns whether anything
    /// changed. Page objects (arrows, texts) are left as they are.
    pub fn apply(&self, mol: &mut Molecule, atoms: &HashSet<u32>, shadow: bool) -> bool {
        let before = (mol.atoms.clone(), mol.bonds.clone());
        self.color.apply(mol, atoms);
        self.line.apply(mol, atoms);
        for bond in mol.bonds.iter_mut().filter(|b| atoms.contains(&b.begin) && atoms.contains(&b.end)) {
            bond.width = Some(self.width);
        }
        for atom in mol.atoms.iter_mut().filter(|a| atoms.contains(&a.id)) {
            atom.label_style.bold = self.bold;
            atom.label_style.font = self.font.map(FontName::new);
            if shadow {
                atom.shadow = self.color.glow;
            } else {
                atom.shadow = before.0.iter().find(|a| a.id == atom.id).and_then(|a| a.shadow);
            }
        }
        (mol.atoms.as_slice(), mol.bonds.as_slice()) != (before.0.as_slice(), before.1.as_slice())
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
    fn presets_are_numbered_in_order_with_unique_ids_and_known_parts() {
        for (i, d) in PRESETS.iter().enumerate() {
            assert_eq!(usize::from(d.number), i + 1);
            assert_eq!(PresetDesign::by_id(d.id), Some(d));
            assert!(super::super::Bond::WIDTH_RANGE.contains(&d.width), "{}", d.id);
            assert_eq!(ColorStyle::by_id(d.color.id), Some(d.color), "{}: its colour style is listed", d.id);
        }
        let ids: HashSet<&str> = PRESETS.iter().map(|d| d.id).collect();
        assert_eq!(ids.len(), PRESETS.len());
        let colours: HashSet<&str> = COLOR_STYLES.iter().map(|c| c.id).collect();
        assert_eq!(colours.len(), COLOR_STYLES.len(), "colour styles have unique ids");
        // Every line style and every colour style is some preset's.
        for line in LineStyle::ALL {
            assert!(PRESETS.iter().any(|d| d.line == line), "{line:?}");
        }
        for colour in COLOR_STYLES {
            assert!(PRESETS.iter().any(|d| d.color.id == colour.id), "{}", colour.id);
        }
    }

    /// A preset is exactly its colour style, its line style, and its width and label face.
    #[test]
    fn a_preset_is_its_colour_style_and_line_style_together() {
        for preset in &PRESETS {
            let (mut whole, atoms, _) = sample();
            preset.apply(&mut whole, &atoms, true);
            let (mut parts, ..) = sample();
            preset.color.apply(&mut parts, &atoms);
            preset.line.apply(&mut parts, &atoms);
            for (a, b) in whole.bonds.iter().zip(&parts.bonds) {
                assert_eq!((a.color, a.underlay, a.line_style), (b.color, b.underlay, b.line_style), "{}", preset.id);
            }
            for (a, b) in whole.atoms.iter().zip(&parts.atoms) {
                assert_eq!(a.color, b.color, "{}", preset.id);
            }
        }
    }

    #[test]
    fn a_preset_formats_only_the_atoms_given_and_the_bonds_between_them() {
        let (mut m, atoms, all) = sample();
        let design = PresetDesign::by_id("fountain_pen").unwrap();
        assert!(design.apply(&mut m, &atoms, true));
        for b in &m.bonds {
            let inside = atoms.contains(&b.begin) && atoms.contains(&b.end);
            assert_eq!(b.line_style == LineStyle::Fountain, inside);
            assert_eq!(b.width == Some(design.width), inside);
            assert_eq!(b.color == Some(design.color.ink), inside);
        }
        for a in &m.atoms {
            assert_eq!(a.color.is_some(), atoms.contains(&a.id));
        }
        assert_eq!(m.atoms.len(), all.len());
        assert!(!design.apply(&mut m, &atoms, true), "a second time changes nothing");
    }

    /// A line style leaves the colours and widths, a colour style the line styles and widths.
    #[test]
    fn line_and_colour_styles_apply_independently() {
        let (mut m, atoms, _) = sample();
        PresetDesign::by_id("ballpoint").unwrap().apply(&mut m, &atoms, true);
        let colours: Vec<_> = m.bonds.iter().map(|b| (b.color, b.width)).collect();
        assert!(LineStyle::Chalk.apply(&mut m, &atoms));
        assert_eq!(m.bonds.iter().map(|b| (b.color, b.width)).collect::<Vec<_>>(), colours);
        assert!(!LineStyle::Chalk.apply(&mut m, &atoms));
        let inner: Vec<_> = m.bonds.iter().filter(|b| atoms.contains(&b.begin)).map(|b| b.line_style).collect();
        assert!(inner.iter().all(|&l| l == LineStyle::Chalk));

        assert!(MARKER.apply(&mut m, &atoms));
        for b in m.bonds.iter().filter(|b| atoms.contains(&b.begin)) {
            assert_eq!((b.line_style, b.underlay, b.width), (LineStyle::Chalk, MARKER.underlay, Some(0.55)));
        }
        // A colour style without a glow leaves the structure's shadow; with one it sets it.
        let shadow = Shadow::default();
        m.atoms.iter_mut().for_each(|a| a.shadow = Some(shadow));
        NAVY.apply(&mut m, &atoms);
        assert!(m.atoms.iter().all(|a| a.shadow == Some(shadow)));
        WATERCOLOR_GLOW.apply(&mut m, &atoms);
        assert!(m.atoms.iter().filter(|a| atoms.contains(&a.id)).all(|a| a.shadow == WATERCOLOR_GLOW.glow));
    }

    #[test]
    fn accents_colour_the_elements_labels_and_bonds() {
        let (mut m, atoms, ids) = sample();
        ELEMENT_ACCENT.apply(&mut m, &atoms);
        let colour = |m: &Molecule, id: u32| m.atom_by_id(id).unwrap().color;
        let Accent::Labels(list) = ELEMENT_ACCENT.accent else { unreachable!() };
        assert_eq!(colour(&m, ids[1]), find(list, "N"));
        assert_eq!(colour(&m, ids[3]), find(list, "O"));
        assert_eq!(colour(&m, ids[0]), Some(ELEMENT_ACCENT.ink));
        assert!(m.bonds.iter().filter(|b| atoms.contains(&b.begin)).all(|b| b.color == Some(ELEMENT_ACCENT.ink)));

        PASTEL.apply(&mut m, &atoms);
        let Accent::LabelsAndBonds { bonds, .. } = PASTEL.accent else { unreachable!() };
        let to_n: Vec<_> = m.bonds.iter().filter(|b| b.begin == ids[1] || b.end == ids[1]).collect();
        assert_eq!(to_n.len(), 2);
        assert!(to_n.iter().all(|b| b.color == find(bonds, "N")));
        let c_o = m.bonds.iter().find(|b| b.end == ids[3]).unwrap();
        assert_eq!(c_o.color, Some(PASTEL.ink));
    }

    /// Painting changes only colours: a band, a line style and a shadow stay.
    #[test]
    fn paint_changes_only_the_colours() {
        let (mut m, atoms, _) = sample();
        MARKER.apply(&mut m, &atoms);
        LineStyle::Chalk.apply(&mut m, &atoms);
        let shadow = Some(Shadow::default());
        m.atoms.iter_mut().for_each(|a| a.shadow = shadow);
        let red = [200, 0, 0, 255];
        assert!(paint(&mut m, &atoms, red, Accent::None));
        for b in m.bonds.iter().filter(|b| atoms.contains(&b.begin)) {
            assert_eq!((b.color, b.underlay, b.line_style), (Some(red), MARKER.underlay, LineStyle::Chalk));
        }
        assert!(m.atoms.iter().all(|a| a.shadow == shadow));
        assert!(!paint(&mut m, &atoms, red, Accent::None), "nothing more to change");
    }

    #[test]
    fn a_gradient_runs_from_left_to_right() {
        let (mut m, atoms, ids) = sample();
        GRADIENT_INK.apply(&mut m, &atoms);
        let Accent::Gradient { from, to } = GRADIENT_INK.accent else { unreachable!() };
        assert_eq!(m.atom_by_id(ids[0]).unwrap().color, Some(from));
        assert_eq!(m.atom_by_id(ids[3]).unwrap().color, Some(to));
        let blue = |id: u32| m.bonds.iter().find(|b| b.begin == id).unwrap().color.unwrap()[2];
        assert!(blue(ids[0]) < blue(ids[1]) && blue(ids[1]) < blue(ids[2]));
    }

    #[test]
    fn labels_take_the_face_and_a_preset_sets_or_clears_the_shadow() {
        let (mut m, atoms, ids) = sample();
        m.atom_by_id_mut(ids[1]).unwrap().label_style.size = Some(14.0);
        PresetDesign::by_id("watercolor_ink").unwrap().apply(&mut m, &atoms, true);
        let n = m.atom_by_id(ids[1]).unwrap();
        assert!(n.shadow.is_some());
        assert_eq!(n.label_style.font.map(|f| f.as_str()), Some("Arial"));
        assert_eq!(n.label_style.size, Some(14.0), "the size is the label's own");
        PresetDesign::by_id("serif_chemistry").unwrap().apply(&mut m, &atoms, false);
        assert!(m.atom_by_id(ids[1]).unwrap().shadow.is_some(), "kept without `shadow`");
        PresetDesign::by_id("brush_pen").unwrap().apply(&mut m, &atoms, true);
        let n = m.atom_by_id(ids[1]).unwrap();
        assert!(n.shadow.is_none() && n.label_style.bold);
    }
}
