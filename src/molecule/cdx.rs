//! A `Molecule` as ChemDraw's binary CDX and back: the "ChemDraw Interchange Format" on the
//! clipboard and the `CONTENTS` of a ChemDraw object embedded in an Office document.
//!
//! The layout follows what ChemDraw 26 writes (fixtures `tests/fixtures/chemdraw26_*.cdx`):
//! - one fragment per connected structure, on one page, in ChemDraw's document style;
//! - a labelled atom carries its hydrogen count and a text object in formula face; hydrogens
//!   folded into a label ("NH2") are not nodes, only the count;
//! - a label that is no element ("Ph", "CO_2Et") is a node of no element with its text;
//! - what the editor does not model (isotopes, query data, other programs' tags) is kept per
//!   atom or bond and written back while still true (`cdx_kept`);
//! - the label of a compound has the structure it stands for inside it (`cdx_compound`).
//!
//! Positions are in 1/65536 pt, y down: [`SCALE`] maps the editor's 1.5-unit bond onto
//! ChemDraw's 14.4 pt one.

use super::cdx_codec::{self, CdxObject};
use super::cdx_colors::ColorTable;
use super::depict;
use super::lookup::{AtomLookup, MolIndex};
use super::{BondOrder, BondStereo, DoublePosition, Molecule, PageObject, charged_valence, elements};
use super::{
    cdx_appearance, cdx_bracket, cdx_colors, cdx_compound, cdx_curly, cdx_fonts, cdx_kept, cdx_look, cdx_page,
    cdx_shape, cdx_table, cdx_table_arrow,
};
use crate::widget::fonts::FontName;
use crate::widget::rich_text::{RichSpan, RichText, Script, SpanStyle};
use std::collections::{HashMap, HashSet};

// Objects (kCDXObj_*).
pub(crate) const OBJ_DOCUMENT: u16 = 0x8000;
pub(crate) const OBJ_PAGE: u16 = 0x8001;
pub(crate) const OBJ_GROUP: u16 = 0x8002;
pub(crate) const OBJ_FRAGMENT: u16 = 0x8003;
pub(crate) const OBJ_NODE: u16 = 0x8004;
pub(crate) const OBJ_BOND: u16 = 0x8005;
pub(crate) const OBJ_TEXT: u16 = 0x8006;

// Properties (kCDXProp_*).
const PROP_CREATION_PROGRAM: u16 = 0x0003;
pub(crate) const PROP_2D_POSITION: u16 = 0x0200;
/// kCDXProp_3DPosition (CDXML `xyz`): a node's point in space, x, y and z in CDX units, as
/// ChemDraw writes for a structure turned with its 3D rotation tool. Its x and y are the node's
/// `p`.
pub(crate) const PROP_3D_POSITION: u16 = 0x0201;
pub(crate) const PROP_BOUNDING_BOX: u16 = 0x0204;
const PROP_NODE_TYPE: u16 = 0x0400;
const PROP_NODE_ELEMENT: u16 = 0x0402;
const PROP_ATOM_CHARGE: u16 = 0x0421;
const PROP_ATOM_NUM_HYDROGENS: u16 = 0x042B;
pub(crate) const PROP_TEXT: u16 = 0x0700;
const PROP_LABEL_ALIGNMENT: u16 = 0x0705;
pub(crate) const PROP_UTF8_TEXT: u16 = 0x0709;
const PROP_BOND_ORDER: u16 = 0x0600;
const PROP_BOND_DISPLAY: u16 = 0x0601;
const PROP_BOND_DOUBLE_POSITION: u16 = 0x0603;
const PROP_BOND_BEGIN: u16 = 0x0604;
const PROP_BOND_END: u16 = 0x0605;
/// kCDXProp_LineWidth (CDXML `LineWidth`): a line width in CDX coordinates (1/65536 pt). The
/// document's is the width of every line that names none; a fragment's, or a bond's own,
/// overrides it.
const PROP_LINE_WIDTH: u16 = 0x0807;

/// kCDXBondOrder_Dative: a dative bond is an order of its own in CDX.
const ORDER_DATIVE: i16 = 0x1000;

/// Node types (kCDXNodeType_*) this module writes or reads specially.
const NODE_UNSPECIFIED: i16 = 0;
const NODE_ELEMENT: i16 = 1;
const NODE_EXTERNAL_CONNECTION_POINT: i16 = 12;

/// Label alignment (kCDXLabelAlignment_*): the first character on the atom, or the last.
const ALIGN_LEFT: u8 = 1;
const ALIGN_RIGHT: u8 = 3;

/// The most atoms, and the most bonds, [`read_cdx`] accepts, counting the hydrogens that
/// nodes' hydrogen counts add. Real drawings have a few thousand; anything far beyond is hostile
/// bytes that would keep the reader (and an Office host waiting on Render or Import) busy.
pub(crate) const MAX_READ_ATOMS: usize = 100_000;
/// See [`MAX_READ_ATOMS`].
pub(crate) const MAX_READ_BONDS: usize = 100_000;

/// ChemDraw 26's document style: bond length (14.4 pt), spacing and line widths, label and
/// caption styles (Arial 10 pt, formula face), the colour and font tables.
const DOCUMENT_STYLE: [(u16, &str); 14] = [
    (0x080a, "03006000c8000300"),
    (0x080b, "03000000c8000300"),
    (0x0809, "967e0200"),
    (0x0808, "5f960100"),
    (0x0807, "99990000"),
    (0x0806, "39030200"),
    (0x0805, "66660e00"),
    (0x0804, "b400"),
    (0x0803, "00007800"),
    (0x0802, "ffff2300ffff2300ffff2300ffff2300"),
    (0x0301, "0000"),
    (0x0302, "0100"),
    (0x0300, "0800ffffffffffff000000000000ffff00000000ffffffff00000000ffff00000000ffffffff00000000ffffffff0000ffff"),
    (0x0100, "000001000300e4040500417269616c"),
];

/// Font id of Arial in [`DOCUMENT_STYLE`]'s font table: the font of a label with none of its own.
pub(crate) const LABEL_FONT: u16 = 3;
/// Label size in 1/20 pt (10 pt): the size of a label with none of its own.
pub(super) const LABEL_SIZE: u16 = 200;
/// Formula face: digits become subscripts and a trailing charge a superscript.
const FACE_FORMULA: u16 = 0x60;
pub(crate) const FACE_BOLD: u16 = 0x01;
pub(crate) const FACE_ITALIC: u16 = 0x02;
const FACE_SUBSCRIPT: u16 = 0x20;
const FACE_SUPERSCRIPT: u16 = 0x40;

/// Molecule units → CDX units (1/65536 pt): the editor's 1.5-unit bond is ChemDraw's 14.4 pt.
pub const SCALE: f64 = 14.4 / 1.5 * 65536.0;

/// One point in CDX units.
pub(crate) const PT: f64 = 65536.0;
/// A structure starting above or left of the page edge is moved to this margin.
const PAGE_MARGIN: f64 = 36.0 * PT;
/// From an atom to its label's baseline, as ChemDraw places it (half the cap height of 10 pt Arial).
const LABEL_BASELINE: f64 = 3.9 * PT;

/// What a CDX file holds, as far as the editor goes.
#[derive(Debug, Clone)]
pub struct CdxImport {
    pub molecule: Molecule,
    /// The objects ChemDraw shows on the page and the editor does not (a table, an embedded
    /// picture, a spectrum, …): kept by [`merge_into_cdx`]. Not counted is what has no appearance of its
    /// own (a reaction scheme, an annotation, a bracketed group's record, a hidden object),
    /// which are kept as well.
    pub other_objects: usize,
}

fn hex(s: &str) -> Vec<u8> {
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
}

/// A CDXString: its style runs (start, font, face, size, colour), then the characters.
pub(crate) fn cdx_string(runs: &[(u16, u16)], text: &str) -> Vec<u8> {
    colored_cdx_string(runs, text, 0)
}

/// [`cdx_string`] with every run in colour index `color`.
fn colored_cdx_string(runs: &[(u16, u16)], text: &str, color: u16) -> Vec<u8> {
    let runs: Vec<(u16, u16, u16)> = runs.iter().map(|&(start, face)| (start, face, color)).collect();
    cdx_string_with_colors(&runs, text)
}

/// [`cdx_string`] with style runs (start, face, colour index) of their own colours.
pub(crate) fn cdx_string_with_colors(runs: &[(u16, u16, u16)], text: &str) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&(runs.len() as u16).to_le_bytes());
    for &(start, face, color) in runs {
        for v in [start, LABEL_FONT, face, LABEL_SIZE, color] {
            out.extend_from_slice(&v.to_le_bytes());
        }
    }
    out.extend(text.chars().map(|c| if (c as u32) < 0x100 { c as u8 } else { b'?' }));
    out
}

/// The text and style runs (start, face) of a CDXString.
pub(crate) fn parse_cdx_string(v: &[u8]) -> Option<(Vec<(usize, u16)>, String)> {
    let n = u16::from_le_bytes([*v.first()?, *v.get(1)?]) as usize;
    let mut runs = Vec::with_capacity(n);
    for i in 0..n {
        let s = v.get(2 + i * 10..2 + i * 10 + 10)?;
        runs.push((u16::from_le_bytes([s[0], s[1]]) as usize, u16::from_le_bytes([s[4], s[5]])));
    }
    // Windows-1252 in practice; the ASCII part is what labels use.
    let text = v.get(2 + n * 10..)?.iter().map(|&b| b as char).collect();
    Some((runs, text))
}

/// A CDXPoint3D: x, y, z (in that order, unlike a CDXPoint2D).
pub(crate) fn point3(x: f64, y: f64, z: f64) -> Vec<u8> {
    [x, y, z].iter().flat_map(|v| (v.round() as i32).to_le_bytes()).collect()
}

pub(crate) fn point(x: f64, y: f64) -> Vec<u8> {
    let mut v = Vec::with_capacity(8);
    v.extend_from_slice(&(y.round() as i32).to_le_bytes());
    v.extend_from_slice(&(x.round() as i32).to_le_bytes());
    v
}

/// A CDXRectangle: top, left, bottom, right.
pub(crate) fn rect(r: [f64; 4]) -> Vec<u8> {
    let [left, top, right, bottom] = r;
    [top, left, bottom, right].iter().flat_map(|v| (v.round() as i32).to_le_bytes()).collect()
}

pub(crate) fn union(a: Option<[f64; 4]>, b: [f64; 4]) -> [f64; 4] {
    match a {
        None => b,
        Some(a) => [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])],
    }
}

/// Approximate advance of a character of 10 pt Arial, in CDX units (enough to centre a label's
/// first or last letter on its atom the way ChemDraw does).
pub(crate) fn arial_width(c: char) -> f64 {
    let per_mille = match c {
        'i' | 'j' | 'l' => 222,
        'I' | 'f' | 't' | '/' => 278,
        'r' | '(' | ')' | '-' => 333,
        'm' | 'M' => 833,
        'w' => 722,
        'W' => 944,
        'O' | 'Q' | 'G' => 778,
        'H' | 'N' | 'C' | 'D' | 'R' | 'U' | 'A' | 'K' | 'X' => 722,
        '+' => 584,
        c if c.is_ascii_uppercase() => 667,
        _ => 556,
    };
    per_mille as f64 * 10.0 * PT / 1000.0
}

/// Where the label `text` of an atom at `at` (CDX units) goes, aligned on its first character or,
/// with `right`, its last: the text's origin on the baseline and its bounding box (left, top,
/// right, bottom), in CDX units. `scale` is the label's size over 10 pt.
pub(super) fn label_geometry(at: (f64, f64), text: &str, right: bool, scale: f64) -> ((f64, f64), [f64; 4]) {
    let (x, y) = at;
    let width_of = |c: char| arial_width(c) * scale;
    let first = text.chars().next().map_or(0.0, width_of);
    let last = text.chars().last().map_or(0.0, width_of);
    let width: f64 = text.chars().map(width_of).sum();
    let (origin_x, left) =
        if right { (x + last / 2.0, x + last / 2.0 - width) } else { (x - first / 2.0, x - first / 2.0) };
    let baseline = y + LABEL_BASELINE * scale;
    ((origin_x, baseline), [left, baseline - 7.2 * PT * scale, left + width, baseline + 2.1 * PT * scale])
}

/// The text object labelling an atom at `at` (CDX units): `label` with its style runs, aligned on
/// the first character or the last, its runs in colour index `color` and in their fonts, named
/// in `fonts` (the document's font table; a run in the label font is in [`LABEL_FONT`]).
fn label_object(id: u32, at: (f64, f64), label: &NodeLabel, color: u16, fonts: &mut cdx_fonts::FontTable) -> CdxObject {
    let (origin, bbox) = label_geometry(at, &label.text, label.right, label.size as f64 / LABEL_SIZE as f64);
    let runs: Vec<cdx_fonts::StyleRun> = label
        .runs
        .iter()
        .map(|r| cdx_fonts::StyleRun {
            start: r.start,
            font: r.font.map_or(LABEL_FONT, |f| fonts.id_for(f.as_str())),
            face: r.face,
            size: r.size,
            color,
        })
        .collect();
    let text = cdx_fonts::string_of(&runs, &label.text, false);
    let mut t = CdxObject::new(OBJ_TEXT, id);
    t.set(PROP_2D_POSITION, point(origin.0, origin.1));
    t.set(PROP_BOUNDING_BOX, rect(bbox));
    t.set(PROP_LABEL_ALIGNMENT, vec![if label.right { ALIGN_RIGHT } else { ALIGN_LEFT }]);
    t.set(PROP_TEXT, text.clone());
    t.set(PROP_UTF8_TEXT, text);
    t
}

/// The text object labelling an atom at `at` (CDX units) as its ChemDraw document had it, in the
/// atom's `style` now: written toward the same side, with the same second line and moved by hand
/// as far.
fn stored_label_object(
    id: u32,
    at: (f64, f64),
    label: &cdx_look::LabelLook,
    style: super::LabelStyle,
    color: u16,
    fonts: &mut cdx_fonts::FontTable,
) -> CdxObject {
    let now = label.in_style(style);
    let points = |l: &cdx_look::LabelLook| l.runs.first().map_or(10.0, |r| r.size);
    let first = label.text.chars().next().map_or(0.0, |c| arial_width(c) / PT / 10.0);
    // A larger letter centred on the atom starts further out, on a lower baseline.
    let by = crate::widget::chemdraw_look::label_shift(label, &now).unwrap_or_else(|| {
        let grown = points(&now) - points(label);
        [-first * grown / 2.0, grown * LABEL_BASELINE / PT / 10.0]
    });
    let side = if label.justify == 0 { by[0] } else { 0.0 };
    let origin = (at.0 + (label.at[0] + side) * PT, at.1 + (label.at[1] + by[1]) * PT);
    let runs: Vec<cdx_fonts::StyleRun> = now
        .runs
        .iter()
        .map(|r| cdx_fonts::StyleRun {
            start: r.start,
            font: fonts.id_for(&r.font),
            face: r.face,
            size: cdx_fonts::twentieths(Some(r.size as f32)),
            color,
        })
        .collect();
    let scale = points(&now) / 10.0;
    let width = label.text.chars().map(arial_width).sum::<f64>() * scale;
    let left = match label.justify {
        -1 => at.0 + first * points(&now) * PT / 2.0 - width,
        1 => at.0 - width / 2.0,
        _ => origin.0,
    };
    let text = cdx_fonts::string_of(&runs, &label.text, false);
    let mut t = CdxObject::new(OBJ_TEXT, id);
    t.set(PROP_2D_POSITION, point(origin.0, origin.1));
    t.set(PROP_BOUNDING_BOX, rect([left, origin.1 - 7.2 * PT * scale, left + width, origin.1 + 2.1 * PT * scale]));
    now.write_layout(&mut t);
    t.set(PROP_TEXT, text.clone());
    t.set(PROP_UTF8_TEXT, text);
    t
}

/// What an atom is written as: the node's type and element.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum NodeKind {
    /// Carbon, ChemDraw's default node: no type and no element written.
    Carbon,
    /// Any other element, by atomic number.
    Element(u16),
    /// A label that is no element ("Ph", "CO_2Et", "D"): a node of no element, its text all
    /// there is of it.
    Unspecified,
}

/// The label a node carries: its text with its style runs, aligned on its first character or,
/// with `right`, its last (the hydrogens of "H2N" before the atom), and the size of the whole
/// label (1/20 pt: the atom's, [`LABEL_SIZE`] for one with none of its own), which its box is
/// measured at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct NodeLabel {
    pub runs: Vec<LabelRun>,
    pub text: String,
    pub right: bool,
    pub size: u16,
}

/// One style run of a node's label: from character `start` on, this face, font (`None`: the
/// label font, Arial) and size (1/20 pt).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct LabelRun {
    pub start: u16,
    pub face: u16,
    pub font: Option<FontName>,
    pub size: u16,
}

/// The runs of a label laid out as `rich`: a run starts where the face, the font or the size
/// changes (each span's own, the atom's filled in by [`depict::atom_label`]).
fn label_runs(rich: &RichText) -> (Vec<LabelRun>, String) {
    let (faces, text) = runs_of(rich);
    let mut runs: Vec<LabelRun> = Vec::new();
    let mut at = 0u16;
    let mut faces = faces.into_iter().peekable();
    let mut face = 0;
    for span in rich.spans.iter().filter(|s| !s.text.is_empty()) {
        let (font, size) = (span.style.font, cdx_fonts::twentieths(span.style.size));
        let n = span.text.chars().count() as u16;
        for k in at..at + n {
            while let Some(&(start, f)) = faces.peek() {
                if start > k {
                    break;
                }
                face = f;
                faces.next();
            }
            if runs.last().is_none_or(|r| (r.face, r.font, r.size) != (face, font, size)) {
                runs.push(LabelRun { start: k, face, font, size });
            }
        }
        at += n;
    }
    (runs, text)
}

/// How an atom is written as a node. Shared by CDX and CDXML ([`molecule_to_cdxml`]) so the two
/// describe the same structure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct NodeRules {
    pub kind: NodeKind,
    /// The hydrogens the label shows, for an element with a label (they are not nodes of their own).
    pub num_hydrogens: Option<i16>,
    pub charge: i8,
    pub label: Option<NodeLabel>,
}

/// Whether `atom_id` is a node of its own: a hydrogen folded into its neighbour's label ("NH2")
/// is only that label's hydrogen count, and its bond is not written either.
pub(super) fn is_node(mol: &impl AtomLookup, atom_id: u32) -> bool {
    !depict::folded_h(mol, atom_id)
}

/// The node `atom` is written as (see [`NodeRules`]). A writer asks this of every atom, so it
/// passes a [`MolIndex`] built once rather than the molecule, whose lookups scan.
pub(super) fn node_rules(mol: &impl AtomLookup, atom: &super::Atom) -> NodeRules {
    // The name of a compound is no element, whatever it reads (`C`, `S`).
    let z = elements::element_of_label(&atom.element).filter(|_| atom.compound.is_none());
    let kind = match z {
        Some(6) => NodeKind::Carbon,
        Some(z) => NodeKind::Element(z),
        None => NodeKind::Unspecified,
    };
    let shown = depict::should_show_label(mol, atom.id);
    let num_hydrogens = (z.is_some() && shown).then(|| depict::displayed_h_count(mol, atom.id) as i16);
    let size = cdx_fonts::twentieths(atom.label_style.size);
    let label = shown.then(|| {
        let shown = depict::atom_label(mol, atom);
        let (mut runs, text) = label_runs(&shown.rich);
        // An element's label is a formula, written the way ChemDraw writes its own, in the
        // atom's bold, italic, font and size (an abbreviation's runs carry them already).
        if z.is_some() {
            let face = FACE_FORMULA | label_face(atom.label_style);
            runs = vec![LabelRun { start: 0, face, font: atom.label_style.font, size }];
        }
        NodeLabel { runs, text, right: shown.mirrored, size }
    });
    NodeRules { kind, num_hydrogens, charge: atom.charge, label }
}

/// The bold and italic bits of the face of a label in `style`.
fn label_face(style: super::LabelStyle) -> u16 {
    let mut face = 0;
    if style.bold {
        face |= FACE_BOLD;
    }
    if style.italic {
        face |= FACE_ITALIC;
    }
    face
}

/// The style a node's label `rich` has all over ([`Atom::label_style`](super::Atom::label_style)):
/// bold where every character is bold, italic where every one is italic, the font and the size
/// every character is in (none for the document's, 10 pt Arial, as [`cdx_fonts::rich_of`]
/// reads them; and never Symbol, whose letters are the label's Greek). Plain for no text.
fn whole_label_style(rich: &RichText) -> super::LabelStyle {
    let spans: Vec<&SpanStyle> = rich.spans.iter().filter(|s| !s.text.is_empty()).map(|s| &s.style).collect();
    let Some(first) = spans.first() else {
        return super::LabelStyle::default();
    };
    let (bold, italic) = spans.iter().fold((true, true), |(b, i), s| (b && s.bold, i && s.italic));
    let font = first.font.filter(|f| !f.is_symbol() && spans.iter().all(|s| s.font == Some(*f)));
    let size = first.size.filter(|z| spans.iter().all(|s| s.size == Some(*z)));
    super::LabelStyle { bold, italic, font, size }
}

/// Style runs (start char, face) for rich text, and its characters.
pub(crate) fn runs_of(rich: &RichText) -> (Vec<(u16, u16)>, String) {
    let (runs, text) = colored_runs_of(rich, |_| 0);
    (runs.into_iter().map(|(start, face, _)| (start, face)).collect(), text)
}

/// [`runs_of`] with each run's colour index too, `color_of` naming a span's colour (straight
/// RGBA, `None` for an uncoloured span); a run starts where the face or the colour changes.
pub(crate) fn colored_runs_of(
    rich: &RichText,
    mut color_of: impl FnMut(Option<[u8; 4]>) -> u16,
) -> (Vec<(u16, u16, u16)>, String) {
    let mut runs: Vec<(u16, u16, u16)> = Vec::new();
    let mut text = String::new();
    for span in &rich.spans {
        let mut face = match span.style.script {
            Script::Normal => 0,
            Script::Sub => FACE_SUBSCRIPT,
            Script::Super => FACE_SUPERSCRIPT,
        };
        if span.style.bold {
            face |= FACE_BOLD;
        }
        if span.style.italic {
            face |= FACE_ITALIC;
        }
        let color = color_of(span.style.color.map(|c| c.to_srgba_unmultiplied()));
        if runs.last().is_none_or(|r| (r.1, r.2) != (face, color)) {
            runs.push((text.chars().count() as u16, face, color));
        }
        text.push_str(&span.text);
    }
    (runs, text)
}

/// Rich text from a CDXString's runs: formula face turns digits into subscripts and the
/// trailing charge into a superscript, as ChemDraw draws it.
pub(crate) fn rich_of(runs: &[(usize, u16)], text: &str) -> RichText {
    let runs: Vec<(usize, u16, Option<egui::Color32>)> =
        runs.iter().map(|&(start, face)| (start, face, None)).collect();
    colored_rich_of(&runs, text)
}

/// [`rich_of`] from runs (start, face, colour) that each give their spans a colour too.
pub(crate) fn colored_rich_of(runs: &[(usize, u16, Option<egui::Color32>)], text: &str) -> RichText {
    let chars: Vec<char> = text.chars().collect();
    let mut rich = RichText::new();
    let runs = if runs.is_empty() { vec![(0, 0, None)] } else { runs.to_vec() };
    for (i, &(start, face, color)) in runs.iter().enumerate() {
        let end = runs.get(i + 1).map_or(chars.len(), |r| r.0).min(chars.len());
        let Some(part) = chars.get(start.min(end)..end) else { continue };
        let base =
            SpanStyle { bold: face & FACE_BOLD != 0, italic: face & FACE_ITALIC != 0, color, ..Default::default() };
        if face & FACE_FORMULA == FACE_FORMULA {
            let charge_from = part.iter().rposition(|c| !matches!(c, '+' | '-')).map_or(0, |p| p + 1);
            for (k, &c) in part.iter().enumerate() {
                let script = if k >= charge_from {
                    Script::Super
                } else if c.is_ascii_digit() && k > 0 {
                    Script::Sub
                } else {
                    Script::Normal
                };
                rich = rich.span(c.to_string(), SpanStyle { script, ..base });
            }
        } else {
            let script = match face & FACE_FORMULA {
                FACE_SUBSCRIPT => Script::Sub,
                FACE_SUPERSCRIPT => Script::Super,
                _ => Script::Normal,
            };
            rich = rich.span(part.iter().collect::<String>(), SpanStyle { script, ..base });
        }
    }
    rich
}

/// Markup for `rich` as someone would type it: a one-character script without braces
/// (`CO_2Et`, `NH_4^+`), longer ones braced.
pub(crate) fn compact_markup(rich: &RichText) -> String {
    rich.to_compact_markup()
}

/// The structures of `mol` as fragments (one per connected structure), with ids from `next`.
/// Positions are moved by `shift` (CDX units).
pub(crate) fn fragments(
    mol: &Molecule,
    shift: (f64, f64),
    next: &mut u32,
    colors: &mut ColorTable,
    fonts: &mut cdx_fonts::FontTable,
) -> Vec<CdxObject> {
    fragments_mapped(mol, shift, next, &mut WrittenIds::default(), colors, fonts)
}

/// What the atoms and bonds of a molecule were written as: the fragment and the node of each
/// atom, the ChemDraw bond of each bond.
#[derive(Debug, Default)]
pub(crate) struct WrittenIds {
    pub fragment_of: HashMap<u32, u32>,
    pub node_of: HashMap<u32, u32>,
    pub bond_of: HashMap<u32, u32>,
}

/// [`fragments`], recording in `ids` what each atom and bond went into. A coloured atom (its
/// node and label) or bond names its colour in `colors`, the document's colour table; a label
/// in a font of its own names it in `fonts`, the document's font table.
pub(crate) fn fragments_mapped(
    mol: &Molecule,
    shift: (f64, f64),
    next: &mut u32,
    ids: &mut WrittenIds,
    colors: &mut ColorTable,
    fonts: &mut cdx_fonts::FontTable,
) -> Vec<CdxObject> {
    let mut id = || {
        *next += 1;
        *next
    };
    // The molecule's own lookups scan; index once.
    let index = MolIndex::new(mol);
    let visible: Vec<&super::Atom> = mol.atoms.iter().filter(|a| is_node(&index, a.id)).collect();
    // Structures in the order of their first node; nodes in atom order, bonds in bond order.
    let mut structure_of: HashMap<u32, usize> = HashMap::new();
    let mut structures: Vec<(Vec<&super::Atom>, Vec<&super::Bond>)> = Vec::new();
    for &atom in &visible {
        let k = match structure_of.get(&atom.id) {
            Some(&k) => k,
            None => {
                let k = structures.len();
                structures.push((Vec::new(), Vec::new()));
                structure_of.insert(atom.id, k);
                let mut queue = vec![atom.id];
                while let Some(a) = queue.pop() {
                    for n in index.neighbor_atom_ids(a) {
                        if let std::collections::hash_map::Entry::Vacant(e) = structure_of.entry(n) {
                            e.insert(k);
                            queue.push(n);
                        }
                    }
                }
                k
            }
        };
        structures[k].0.push(atom);
    }
    let visible_ids: HashSet<u32> = visible.iter().map(|a| a.id).collect();
    for bond in &mol.bonds {
        if visible_ids.contains(&bond.begin) && visible_ids.contains(&bond.end) {
            structures[structure_of[&bond.begin]].1.push(bond);
        }
    }
    let shadows: HashMap<u32, super::Shadow> = if mol.atoms.iter().any(|a| a.shadow.is_some()) {
        mol.structure_shadows().into_iter().flat_map(|(atoms, s)| atoms.into_iter().map(move |a| (a, s))).collect()
    } else {
        HashMap::new()
    };
    // Every node of a structure turned in 3D gets `xyz` too, so ChemDraw can keep turning it.
    let depths = mol.depths();
    let mut out = Vec::new();
    let mut fragment_ids = Vec::with_capacity(structures.len());
    for (members, bonds) in structures {
        let mut frag = CdxObject::new(OBJ_FRAGMENT, id());
        fragment_ids.push(frag.id);
        let shadow = members.first().and_then(|a| shadows.get(&a.id));
        let mut bbox = None;
        let mut nodes: HashMap<u32, u32> = HashMap::new();
        for atom in members {
            let node_id = id();
            nodes.insert(atom.id, node_id);
            ids.node_of.insert(atom.id, node_id);
            let at = (atom.pos[0] as f64 * SCALE + shift.0, atom.pos[1] as f64 * SCALE + shift.1);
            bbox = Some(union(bbox, [at.0, at.1, at.0, at.1]));
            let mut node = CdxObject::new(OBJ_NODE, node_id);
            node.set(PROP_2D_POSITION, point(at.0, at.1));
            if let Some(&z) = depths.get(&atom.id) {
                node.set(PROP_3D_POSITION, point3(at.0, at.1, z as f64 * SCALE));
            }
            let rules = node_rules(&index, atom);
            match rules.kind {
                NodeKind::Carbon => {}
                NodeKind::Element(z) => node.set(PROP_NODE_ELEMENT, (z as i16).to_le_bytes().to_vec()),
                NodeKind::Unspecified => node.set(PROP_NODE_TYPE, NODE_UNSPECIFIED.to_le_bytes().to_vec()),
            }
            if let Some(h) = rules.num_hydrogens {
                node.set(PROP_ATOM_NUM_HYDROGENS, h.to_le_bytes().to_vec());
            }
            if rules.charge != 0 {
                node.set(PROP_ATOM_CHARGE, vec![rules.charge as u8]);
            }
            cdx_colors::set_foreground(&mut node, atom.color, colors);
            let look = mol.look.as_ref();
            if let Some(z) = look.and_then(|l| l.atoms.get(&atom.id)?.z) {
                cdx_look::set_z(&mut node, z);
            }
            let theirs = look.and_then(|l| l.label_of(atom, &index));
            if let Some(Some(label)) = theirs {
                let color = colors.index_of(atom.color);
                node.children.push(stored_label_object(id(), at, label, atom.label_style, color, fonts));
            } else if let Some(label) = &rules.label
                // A lone carbon the document shows no letter for stays so.
                && !(theirs.is_some() && rules.kind == NodeKind::Carbon)
            {
                node.children.push(label_object(id(), at, label, colors.index_of(atom.color), fonts));
            }
            if let Some(kept) = mol.chemdraw.node(atom.id) {
                cdx_kept::write_node(&mut node, kept, atom, &index, at, &mut id);
            }
            frag.children.push(node);
        }
        for bond in bonds {
            let (Some(&begin), Some(&end)) = (nodes.get(&bond.begin), nodes.get(&bond.end)) else { continue };
            let mut b = CdxObject::new(OBJ_BOND, id());
            ids.bond_of.insert(bond.id, b.id);
            b.set(PROP_BOND_BEGIN, begin.to_le_bytes().to_vec());
            b.set(PROP_BOND_END, end.to_le_bytes().to_vec());
            let order = written_order(&bond.order, &bond.stereo);
            if order != 1 {
                b.set(PROP_BOND_ORDER, order.to_le_bytes().to_vec());
            }
            let display: i16 = match bond.stereo {
                BondStereo::None | BondStereo::Dative => 0,
                BondStereo::Dashed => 1,
                BondStereo::Hashed => 2,
                BondStereo::WedgeDown => 3,
                BondStereo::Bold => 5,
                BondStereo::WedgeUp => 6,
                BondStereo::Wavy => 8,
                BondStereo::HollowWedge => 9,
            };
            if display != 0 {
                b.set(PROP_BOND_DISPLAY, display.to_le_bytes().to_vec());
            }
            // kCDXBondDoublePosition: only a side the user chose (the "User…" values); an
            // automatic one is ChemDraw's default and left unwritten.
            let position: Option<i16> = match bond.double_position {
                _ if bond.order != BondOrder::Double => None,
                DoublePosition::Auto => None,
                DoublePosition::Center => Some(0x0100),
                DoublePosition::Right => Some(0x0101),
                DoublePosition::Left => Some(0x0102),
            };
            if let Some(position) = position {
                b.set(PROP_BOND_DOUBLE_POSITION, position.to_le_bytes().to_vec());
            }
            if let Some(look) = mol.look.as_ref().and_then(|l| l.bonds.get(&bond.id)) {
                look.write(&mut b, bond);
            }
            cdx_colors::set_foreground(&mut b, bond.color, colors);
            if let Some(width) = bond.width {
                b.set(PROP_LINE_WIDTH, coordinate(width).to_le_bytes().to_vec());
            }
            if !bond.line_style.is_plain() {
                b.children.push(cdx_appearance::line_style_tag(id(), bond.line_style, &bond.line_params));
            }
            if let Some(tint) = bond.underlay {
                b.children.push(cdx_appearance::underlay_tag(id(), tint));
            }
            if let Some(kept) = mol.chemdraw.bond(bond.id) {
                let at = |a: u32| index.atom_by_id(a).map_or([0.0; 2], |a| a.pos);
                let (p, q) = (at(bond.begin), at(bond.end));
                let mid = |i: usize| (p[i] as f64 + q[i] as f64) / 2.0 * SCALE;
                cdx_kept::write_bond(&mut b, kept, bond, (mid(0) + shift.0, mid(1) + shift.1), &mut id);
            }
            frag.children.push(b);
        }
        if let Some(shadow) = shadow {
            frag.children.push(cdx_appearance::shadow_tag(id(), shadow));
        }
        if let Some(bbox) = bbox {
            frag.props.insert(0, (PROP_BOUNDING_BOX, rect(bbox)));
        }
        out.push(frag);
    }
    for (atom, k) in structure_of {
        ids.fragment_of.insert(atom, fragment_ids[k]);
    }
    if let Some(look) = &mol.look {
        look.write_crossings(&mut out, &ids.bond_of);
    }
    cdx_compound::embed(mol, &mut out, ids, shift, next, colors, fonts);
    out
}

/// The kCDXBondOrder flags written for a bond of `order` and `stereo`. ChemDraw keeps a dative
/// bond as an order of its own (0x1000), not as a display.
fn written_order(order: &BondOrder, stereo: &BondStereo) -> i16 {
    match (order, stereo) {
        (_, BondStereo::Dative) => ORDER_DATIVE,
        (BondOrder::Single, _) => 1,
        (BondOrder::Double, _) => 2,
        (BondOrder::Triple, _) => 4,
        (BondOrder::Quadruple, _) => 8,
    }
}

/// The box an object on the page covers (CDX units): its bounding box, or, for a
/// stoichiometry grid (which has none), the extent of its columns and rows.
fn page_extent(obj: &CdxObject) -> Option<[f64; 4]> {
    bounding_box(obj).or_else(|| cdx_table::grid_extent(obj))
}

/// How far to move `mol` (its atoms, page objects and shapes) so it does not start above or left
/// of the page.
fn page_shift(mol: &Molecule) -> (f64, f64) {
    onto_page(mol, true, PAGE_MARGIN)
}

/// How far to move `mol` so that nothing is closer to the page's top or left edge than `limit`
/// (CDX units); whatever is moved ends up [`PAGE_MARGIN`] from the edge.
fn shift_onto_page(mol: &Molecule, limit: f64) -> (f64, f64) {
    // A shape the document had there may lie off the page, as it did.
    onto_page(mol, false, limit)
}

fn onto_page(mol: &Molecule, all_shapes: bool, limit: f64) -> (f64, f64) {
    let objects = mol.objects.iter().flat_map(|o| match o {
        PageObject::Shape(s) if all_shapes || s.source.is_none() => s.bounds().map_or(Vec::new(), |b| b.to_vec()),
        PageObject::Shape(_) => Vec::new(),
        _ => o.key_points(),
    });
    let points = mol.atoms.iter().map(|a| a.pos).chain(objects);
    let least = points.fold([f32::INFINITY; 2], |m, p| [m[0].min(p[0]), m[1].min(p[1])]);
    let fix = |m: f32| match f64::from(m) * SCALE {
        m if m.is_finite() && m < limit => (PAGE_MARGIN - m).ceil(),
        _ => 0.0,
    };
    (fix(least[0]), fix(least[1]))
}

pub(crate) fn bounding_box(obj: &CdxObject) -> Option<[f64; 4]> {
    let v = obj.prop(PROP_BOUNDING_BOX).filter(|v| v.len() >= 16)?;
    let n = |i: usize| i32::from_le_bytes([v[i], v[i + 1], v[i + 2], v[i + 3]]) as f64;
    Some([n(4), n(0), n(12), n(8)])
}

/// An empty ChemDraw document in ChemDraw's own style ([`DOCUMENT_STYLE`]), naming this
/// program as its creator.
pub(crate) fn new_document() -> CdxObject {
    let mut doc = CdxObject::new(OBJ_DOCUMENT, 0);
    doc.set(PROP_CREATION_PROGRAM, cdx_string(&[], &format!("ChemBuilder {}", env!("CARGO_PKG_VERSION"))));
    for (tag, value) in DOCUMENT_STYLE {
        doc.set(tag, hex(value));
    }
    doc
}

/// A new ChemDraw document holding `mol` (an empty page when it has no atoms), as CDX bytes.
pub fn molecule_to_cdx_document(mol: &Molecule) -> Vec<u8> {
    cdx_codec::write(&molecule_document(mol))
}

/// The same document as [`molecule_to_cdx_document`], written as CDXML: one object tree, two
/// encodings, so both formats describe the same structure.
pub fn molecule_to_cdxml(mol: &Molecule) -> String {
    cdxml_of_document(&molecule_document(mol))
}

/// A new ChemDraw document holding `mol`, as its object tree.
fn molecule_document(mol: &Molecule) -> CdxObject {
    let mut doc = new_document();
    let mut next = 0;
    let mut page = CdxObject::new(OBJ_PAGE, {
        next += 1;
        next
    });
    let shift = page_shift(mol);
    let mut ids = WrittenIds::default();
    let mut colors = ColorTable::of(&doc);
    let mut fonts = cdx_fonts::FontTable::of(&doc);
    page.children = fragments_mapped(mol, shift, &mut next, &mut ids, &mut colors, &mut fonts);
    let mut owned = cdx_page::Owned::new();
    let objects = cdx_page::write_objects(mol, &ids, &mut owned, shift, &mut next, &mut fonts, &mut colors);
    page.children.extend(objects);
    let brackets = cdx_bracket::write_brackets(mol, &ids, &mut owned, shift, &mut next, &mut fonts, &mut page.children);
    fonts.store(&mut doc);
    page.children.extend(brackets);
    let mut over = Default::default();
    let shapes = cdx_shape::save::add(&doc, mol, shift, &mut next, &mut colors, &mut over);
    page.children.extend(shapes);
    // Last, so the ids and colours of everything else are what they are without fills.
    cdx_appearance::insert_ring_fills(mol, shift, &mut next, &ids, &mut colors, &mut page.children);
    let names = cdx_compound::bind_names(mol, &mut page.children, &ids, &mut next);
    page.children.extend(names);
    colors.store(&mut doc);
    if let Some(bbox) = page.children.iter().filter_map(page_extent).reduce(|a, b| union(Some(a), b)) {
        doc.props.insert(1, (PROP_BOUNDING_BOX, rect(bbox)));
    }
    cdx_shape::save::stack_anew(&mut page.children, &over);
    doc.children.push(page);
    doc
}

/// Serialize `mol` to CDX bytes, or None if nothing is drawn (nothing to put on the clipboard).
pub fn molecule_to_cdx_bytes(mol: &Molecule) -> Option<Vec<u8>> {
    (!mol.is_blank()).then(|| molecule_to_cdx_document(mol))
}

/// Drop every fragment inside `obj`, the curves of the ring fills written with them, and the
/// groups left empty.
fn strip_structures(obj: &mut CdxObject) {
    obj.children.retain_mut(|c| match c.tag {
        OBJ_FRAGMENT => false,
        cdx_appearance::OBJ_CURVE if cdx_appearance::is_ring_fill(c) => false,
        OBJ_GROUP => {
            strip_structures(c);
            !c.children.is_empty()
        }
        _ => true,
    });
}

/// `original` (a ChemDraw document) with its structures and the arrows, texts, tables, brackets
/// and shapes the editor reads ([`read_cdx`]) replaced by `mol`'s. An object read from the
/// document goes back under its id with only what was edited rewritten; everything else on the
/// page and the document settings stay as they were. Structures are written anew, carrying what
/// `cdx_kept` kept. If `original` is not CDX, a new document as
/// [`molecule_to_cdx_document`].
pub fn merge_into_cdx(original: &[u8], mol: &Molecule) -> Vec<u8> {
    let Some(mut doc) = cdx_codec::parse(original).filter(|d| d.tag == OBJ_DOCUMENT) else {
        return molecule_to_cdx_document(mol);
    };
    // New ids start past every id the document had, so none is reused for something else.
    let mut next = cdx_table::document_max_id(&doc);
    let mut owned = cdx_page::Owned::new();
    let mut fonts = cdx_fonts::FontTable::of(&doc);
    let mut colors = ColorTable::of(&doc);
    // Only a drawing dragged off the top or left edge moves: ChemDraw's own drawings often sit
    // within the margin, beside the kept objects.
    let shift = shift_onto_page(mol, 0.0);
    // First, while what they are among is still there.
    let mut over = Default::default();
    cdx_shape::save::update(&mut doc, mol, shift, &mut next, &mut colors, &mut over, |doc| {
        read_document(doc).map(|read| read.molecule)
    });
    for page in doc.children.iter_mut().filter(|c| c.tag == OBJ_PAGE) {
        cdx_page::take_owned(page, &mut owned, &fonts, &colors);
        cdx_compound::unbind_names(page);
        strip_structures(page);
    }
    if !doc.children.iter().any(|c| c.tag == OBJ_PAGE) {
        next += 1;
        doc.children.push(CdxObject::new(OBJ_PAGE, next));
    }
    // What is written goes on the first page: what names no colour there is in the page's.
    let mut colors = colors.inside(doc.children.iter().find(|c| c.tag == OBJ_PAGE).expect("a page"));
    let mut ids = WrittenIds::default();
    let mut new = fragments_mapped(mol, shift, &mut next, &mut ids, &mut colors, &mut fonts);
    new.extend(cdx_page::write_objects(mol, &ids, &mut owned, shift, &mut next, &mut fonts, &mut colors));
    let brackets = cdx_bracket::write_brackets(mol, &ids, &mut owned, shift, &mut next, &mut fonts, &mut new);
    fonts.store(&mut doc);
    new.extend(brackets);
    new.extend(cdx_shape::save::add(&doc, mol, shift, &mut next, &mut colors, &mut over));
    // Last, so the ids and colours of everything else are what they are without fills.
    cdx_appearance::insert_ring_fills(mol, shift, &mut next, &ids, &mut colors, &mut new);
    let names = cdx_compound::bind_names(mol, &mut new, &ids, &mut next);
    new.extend(names);
    colors.store(&mut doc);
    let page = doc.children.iter_mut().find(|c| c.tag == OBJ_PAGE).expect("a page");
    page.children.extend(new);
    cdx_shape::save::stack(&mut doc, &over);
    let bbox = doc
        .children
        .iter()
        .filter(|c| c.tag == OBJ_PAGE)
        .flat_map(|p| p.children.iter())
        .filter_map(page_extent)
        .reduce(|a, b| union(Some(a), b));
    match bbox {
        Some(bbox) => doc.set(PROP_BOUNDING_BOX, rect(bbox)),
        None => doc.props.retain(|(t, _)| *t != PROP_BOUNDING_BOX),
    }
    cdx_codec::write(&doc)
}

/// Read one fragment's own nodes and bonds into `mol` (not the hidden insides of an
/// abbreviation, which ChemDraw keeps as a fragment inside its node). `colors` and `fonts` are
/// the document's tables; `colors` should already be [`ColorTable::inside`] the container.
pub(crate) fn read_fragment(frag: &CdxObject, mol: &mut Molecule, colors: &ColorTable, fonts: &cdx_fonts::FontTable) {
    read_fragment_mapped(frag, mol, &mut HashMap::new(), colors, fonts, &mut Readers::none());
}

/// What reads more of the structures as they are read.
struct Readers {
    look: cdx_look::Reader,
    compounds: cdx_compound::Reader,
}

impl Readers {
    fn none() -> Self {
        Self { look: cdx_look::Reader::none(), compounds: cdx_compound::Reader::none() }
    }
}

/// [`read_fragment`], recording in `atoms_of` the atom each node became (and, under the
/// fragment's id, all of them): what a bracketed group's ids point at.
fn read_fragment_mapped(
    frag: &CdxObject,
    mol: &mut Molecule,
    atoms_of: &mut HashMap<u32, Vec<u32>>,
    colors: &ColorTable,
    fonts: &cdx_fonts::FontTable,
    more: &mut Readers,
) {
    // The colour of the fragment's nodes and bonds that name none of their own.
    let colors = &colors.inside(frag);
    let mut atoms: HashMap<u32, u32> = HashMap::new();
    // Atoms ChemDraw gives a hydrogen count (H2O on its own), with their position.
    let mut hydrogens: Vec<(u32, [f32; 2], usize)> = Vec::new();
    // The fragment's bonds (lower id first) and atoms they join: the atoms are new, so only
    // these can be repeated, and checking here keeps reading linear.
    let mut bonds: HashSet<(u32, u32)> = HashSet::new();
    let mut bonded: HashSet<u32> = HashSet::new();
    // The atoms of each CDX bond, for the coloured rings.
    let mut bond_ends: HashMap<u32, [u32; 2]> = HashMap::new();
    let (first, first_bond) = (mol.atoms.len(), mol.bonds.len());
    // Where each atom read is, for what is kept of the bonds between them.
    let mut positions: HashMap<u32, [f32; 2]> = HashMap::new();
    for node in frag.children.iter().filter(|c| c.tag == OBJ_NODE) {
        let node_type = node.prop_i16(PROP_NODE_TYPE).unwrap_or(NODE_ELEMENT);
        if node_type == NODE_EXTERNAL_CONNECTION_POINT {
            continue;
        }
        let (x, y) = match node.prop(PROP_2D_POSITION).filter(|p| p.len() >= 8) {
            Some(p) => (
                i32::from_le_bytes([p[4], p[5], p[6], p[7]]) as f64 / SCALE,
                i32::from_le_bytes([p[0], p[1], p[2], p[3]]) as f64 / SCALE,
            ),
            None => (0.0, 0.0),
        };
        // The depth of a node ChemDraw turned in 3D; its x and y are the `p` read above.
        let z = node
            .prop(PROP_3D_POSITION)
            .filter(|p| p.len() >= 12)
            .map(|p| (i32::from_le_bytes([p[8], p[9], p[10], p[11]]) as f64 / SCALE) as f32);
        let charge = node.prop_int(PROP_ATOM_CHARGE).unwrap_or(0).clamp(-128, 127) as i8;
        let label_text = node.children.iter().find(|c| c.tag == OBJ_TEXT).and_then(|t| t.prop(PROP_TEXT));
        // In the fonts and sizes of its runs (none for ChemDraw's 10 pt Arial).
        let label =
            label_text.and_then(cdx_fonts::parse_string).map(|(runs, text)| cdx_fonts::rich_of(&runs, &text, fonts));
        // The label's colour: the node's own, else its text's first coloured run (0, black, is
        // what ChemDraw writes for a plain run), else what the node inherits.
        let run_color = || {
            let (runs, _) = cdx_fonts::parse_string(label_text?)?;
            runs.iter().map(|r| r.color).find(|&c| c != 0)
        };
        let color = match cdx_colors::own_index(node) {
            Some(own) => colors.rgba(own),
            None => colors.rgba(run_color().unwrap_or(colors.inherited())),
        };
        // Bold, italic, a font or a size over the whole label is the atom's (the face ChemDraw
        // gives a label made bold); bold or italic on part of it stays in an abbreviation's
        // markup, and so does Symbol (its Greek), but no other font or size of a part.
        let label_style = label.as_ref().map(whole_label_style).unwrap_or_default();
        let element = match node.prop_i16(PROP_NODE_ELEMENT) {
            Some(z) if node_type == NODE_ELEMENT => elements::symbol(z as u16).unwrap_or("C").to_string(),
            None if node_type == NODE_ELEMENT => "C".to_string(),
            // A label of its own (Ph, CO2Et, R): the text, without the charge the editor adds back
            // and the style the atom carries.
            _ => match label {
                Some(mut rich) => {
                    if charge != 0 {
                        while rich.spans.last().is_some_and(|s| s.style.script == Script::Super) {
                            rich.spans.pop();
                        }
                    }
                    rich.spans.retain(|s: &RichSpan| !s.text.is_empty());
                    for span in &mut rich.spans {
                        span.style.bold &= !label_style.bold;
                        span.style.italic &= !label_style.italic;
                        if !span.style.is_symbol() {
                            span.style.font = None;
                        }
                        span.style.size = None;
                    }
                    let markup = compact_markup(&rich);
                    if markup.is_empty() { "C".to_string() } else { markup }
                }
                None => match node.prop_i16(PROP_NODE_ELEMENT).and_then(|z| elements::symbol(z as u16)) {
                    Some(symbol) => symbol.to_string(),
                    None => "C".to_string(),
                },
            },
        };
        let pos = [x as f32, y as f32];
        // The hydrogens an ion on its own shows without having them as atoms (NH4+).
        let implied = if charge == 0 { None } else { charged_valence(&element, charge) };
        let atom = mol.add_atom(element, pos, charge);
        if let Some(a) = mol.atoms.last_mut() {
            a.color = color;
            a.z = z;
            a.label_style = label_style;
        }
        cdx_kept::read_node(node, mol);
        more.look.node(node, atom, fonts);
        more.compounds.node(node, atom, colors, fonts);
        positions.insert(atom, pos);
        atoms.insert(node.id, atom);
        atoms_of.insert(node.id, vec![atom]);
        atoms_of.entry(frag.id).or_default().push(atom);
        if let Some(h) = hydrogen_count(node).filter(|&h| implied != Some(h as i16)) {
            hydrogens.push((atom, pos, h));
        }
    }
    for bond in frag.children.iter().filter(|c| c.tag == OBJ_BOND) {
        let (Some(begin), Some(end)) = (bond.prop_u32(PROP_BOND_BEGIN), bond.prop_u32(PROP_BOND_END)) else { continue };
        let (Some(&a), Some(&b)) = (atoms.get(&begin), atoms.get(&end)) else { continue };
        let order_flags = bond.prop_i16(PROP_BOND_ORDER);
        let order = match order_flags {
            Some(2) => BondOrder::Double,
            Some(4) => BondOrder::Triple,
            Some(8) => BondOrder::Quadruple,
            _ => BondOrder::Single,
        };
        // The "…End" displays have the narrow end at the bond's end: turned around.
        let (stereo, a, b) = match bond.prop_i16(PROP_BOND_DISPLAY).unwrap_or(0) {
            1 => (BondStereo::Dashed, a, b),
            2 => (BondStereo::Hashed, a, b),
            3 => (BondStereo::WedgeDown, a, b),
            4 => (BondStereo::WedgeDown, b, a),
            5 => (BondStereo::Bold, a, b),
            6 => (BondStereo::WedgeUp, a, b),
            7 => (BondStereo::WedgeUp, b, a),
            8 => (BondStereo::Wavy, a, b),
            9 => (BondStereo::HollowWedge, a, b),
            10 => (BondStereo::HollowWedge, b, a),
            _ if order_flags == Some(ORDER_DATIVE) => (BondStereo::Dative, a, b),
            _ => (BondStereo::None, a, b),
        };
        let double_position = match bond.prop_i16(PROP_BOND_DOUBLE_POSITION) {
            Some(0x0100) => DoublePosition::Center,
            Some(0x0101) => DoublePosition::Right,
            Some(0x0102) => DoublePosition::Left,
            _ => DoublePosition::Auto,
        };
        // A bond given twice is one bond, the first, as `Molecule::add_bond` has it.
        if bonds.insert((a.min(b), a.max(b))) {
            let written = written_order(&order, &stereo);
            mol.push_bond(a, b, order, stereo);
            if let Some(last) = mol.bonds.last_mut() {
                last.double_position = double_position;
                last.color = cdx_colors::foreground(bond, colors);
                last.width = line_width(bond);
                (last.line_style, last.line_params) = cdx_appearance::read_line_style(bond).unwrap_or_default();
                last.underlay = cdx_appearance::read_underlay(bond);
            }
            if let Some(last) = mol.bonds.last() {
                more.look.bond(bond, frag, last.id);
            }
            bond_ends.insert(bond.id, [a, b]);
            cdx_kept::read_bond(bond, written, (positions[&a], positions[&b]), mol);
            bonded.extend([a, b]);
        }
    }
    for (ring, color) in cdx_look::colored_rings(frag, &bond_ends) {
        mol.set_ring_fill(ring, colors.rgba(color).unwrap_or([0, 0, 0, 255]));
    }
    // A neutral atom on its own shows no hydrogens here unless it has them: ChemDraw's H2O would
    // come back as O. They are the label's (group) hydrogens, as an `n` key's NH2 has.
    for (atom, at, count) in hydrogens {
        if bonded.contains(&atom) {
            continue;
        }
        for k in 0..count {
            let angle = k as f32 * std::f32::consts::TAU / count as f32;
            // A group's hydrogen (`group_h`), new and so not bonded yet.
            let h = mol.add_fragment_atom("H".to_string(), [at[0] + angle.cos(), at[1] + angle.sin()], 0);
            mol.push_bond(atom, h, BondOrder::Single, BondStereo::None);
        }
    }
    // The atoms' bonds, hydrogens included, for what is kept of their stereo.
    cdx_kept::note_bonds(mol, first, first_bond);
    more.compounds.fragment(frag, mol.atoms.get(first).map(|a| a.id));
    // The fragment's drop shadow: every atom of it casts it, as `set_shadow` has a structure.
    if let Some(shadow) = cdx_appearance::read_shadow(frag) {
        for a in &mut mol.atoms[first..] {
            a.shadow = Some(shadow);
        }
    }
}

/// The hydrogens an element node's count (H2O) gives it, the most [`read_fragment`] adds for
/// them: at most 8 (and only to a node that ends up with no bonds and does not imply them).
fn hydrogen_count(node: &CdxObject) -> Option<usize> {
    if node.prop_i16(PROP_NODE_TYPE).unwrap_or(NODE_ELEMENT) != NODE_ELEMENT {
        return None;
    }
    node.prop_int(PROP_ATOM_NUM_HYDROGENS).filter(|&h| h > 0).map(|h| h.min(8) as usize)
}

/// Add up the most atoms and bonds [`read_container`] can make of `obj`'s structures: a node
/// and a bond each, and each node's hydrogens with their bonds, whether or not the node ends up
/// with bonds of its own (which would leave its hydrogens out).
pub(crate) fn count_structures(obj: &CdxObject, atoms: &mut usize, bonds: &mut usize) {
    for child in &obj.children {
        match child.tag {
            OBJ_FRAGMENT => {
                for c in &child.children {
                    match c.tag {
                        OBJ_NODE => {
                            let h = hydrogen_count(c).unwrap_or(0);
                            *atoms += 1 + h;
                            *bonds += h;
                            // The structure inside a label is read too.
                            count_structures(c, atoms, bonds);
                        }
                        OBJ_BOND => *bonds += 1,
                        _ => {}
                    }
                }
            }
            OBJ_GROUP => count_structures(child, atoms, bonds),
            _ => {}
        }
    }
}

/// Read `obj`'s structures into `mol`.
/// `first_atom` records the first atom each fragment was read into, `atoms_of` the atoms each
/// node and fragment became.
fn read_container(
    obj: &CdxObject,
    mol: &mut Molecule,
    first_atom: &mut HashMap<u32, u32>,
    atoms_of: &mut HashMap<u32, Vec<u32>>,
    colors: &ColorTable,
    fonts: &cdx_fonts::FontTable,
    more: &mut Readers,
) {
    // The colour what `obj` holds is in when it names none.
    let colors = &colors.inside(obj);
    for child in &obj.children {
        match child.tag {
            OBJ_FRAGMENT => {
                let before = mol.atoms.len();
                read_fragment_mapped(child, mol, atoms_of, colors, fonts, more);
                if let Some(a) = mol.atoms.get(before) {
                    first_atom.insert(child.id, a.id);
                }
            }
            OBJ_GROUP => read_container(child, mol, first_atom, atoms_of, colors, fonts, more),
            _ => {}
        }
    }
}

/// The structures of a CDX document (empty when it has none), or `None` when the bytes are
/// not CDX, or its structures are larger than `MAX_READ_ATOMS` / `MAX_READ_BONDS` allow.
pub fn read_cdx(bytes: &[u8]) -> Option<CdxImport> {
    read_document(&cdx_codec::parse(bytes)?)
}

/// The structures of a CDXML document, read as [`read_cdx`] reads CDX: both are the same
/// object tree, written as XML. `None` when the text is not CDXML, or its structures are too
/// large.
pub fn read_cdxml(xml: &str) -> Option<CdxImport> {
    read_document(&cdxml_document(xml)?)
}

/// Elements of a CDXML document are not nested deeper than this, as in CDX: what reads them does so by
/// recursion.
const MAX_XML_DEPTH: usize = 256;

/// Whether the elements of `xml` are nested deeper than [`MAX_XML_DEPTH`].
fn too_deep(xml: &str) -> bool {
    let bytes = xml.as_bytes();
    let (mut depth, mut at) = (0usize, 0);
    while let Some(open) = bytes[at..].iter().position(|&b| b == b'<').map(|k| at + k) {
        // A comment ends at its own mark, a tag at the first `>` that is not in quotes.
        if bytes[open..].starts_with(b"<!--") {
            at = xml[open..].find("-->").map_or(bytes.len(), |k| open + k + 3);
            continue;
        }
        let mut quote = None;
        let end = bytes[open..].iter().position(|&b| {
            match quote {
                Some(q) if b == q => quote = None,
                None if matches!(b, b'"' | b'\'') => quote = Some(b),
                _ => {}
            }
            quote.is_none() && b == b'>'
        });
        let Some(end) = end.map(|k| open + k) else { return false };
        match bytes.get(open + 1) {
            Some(b'/') => depth = depth.saturating_sub(1),
            Some(b'!' | b'?') => {}
            _ if bytes[end - 1] == b'/' => {}
            _ => depth += 1,
        }
        if depth > MAX_XML_DEPTH {
            return true;
        }
        at = end + 1;
    }
    false
}

/// A CDXML document as the object tree a CDX file holds. `None` for one that is none, or is nested
/// deeper than any that ChemDraw writes.
pub fn cdxml_document(xml: &str) -> Option<CdxObject> {
    if too_deep(xml) {
        return None;
    }
    let mut doc = cdx_file_rs::cdxml::parse_cdxml(&cdx_table::widths_from_cdxml(xml)).ok().map(CdxObject::from)?;
    imply_flags(&mut doc);
    Some(doc)
}

/// The flags ChemDraw 26 reads as set by being there, without a byte of value (CDXBooleanImplied),
/// and stops reading the document at when they have one: `Transparent`, `ImplicitHydrogens`,
/// `RxnChange`, `AbnormalValence`, `NeedsClean`, `Closed`, `Dipole`, and of a TLC plate
/// `ShowOrigin`, `ShowSolventFront`, `ShowBorders`, `ShowSideTicks` and `ShowRf`.
const IMPLIED_FLAGS: [u16; 12] =
    [0x0012, 0x0424, 0x0427, 0x0429, 0x0448, 0x0A39, 0x0A3A, 0x0AA2, 0x0AA3, 0x0AA4, 0x0AA5, 0x0AB2];

/// Whether `obj` has the flag `tag`: one there without a value is set.
pub(crate) fn is_set(obj: &CdxObject, tag: u16) -> bool {
    obj.prop(tag).is_some_and(|v| v.first().is_none_or(|&b| b != 0))
}

/// Writes the [`IMPLIED_FLAGS`] as ChemDraw does: the codec gives each a byte of value.
fn imply_flags(obj: &mut CdxObject) {
    obj.props.retain_mut(|(tag, value)| {
        let set = value.first().is_none_or(|&v| v != 0);
        if IMPLIED_FLAGS.contains(tag) {
            value.clear();
            return set;
        }
        true
    });
    obj.children.iter_mut().for_each(imply_flags);
}

/// A CDX object tree written as CDXML.
pub fn cdxml_of_document(doc: &CdxObject) -> String {
    cdx_table::widths_to_cdxml(cdx_file_rs::cdxml::write_cdxml(&doc.clone().into()))
}

// --- Document tags ---
//
// A program's own data for a whole document: an object tag (kCDXObj_ObjectTag, CDXML
// `<objecttag>`) directly inside the document, beside its pages. ChemDraw keeps it on save, and
// it is the only custom data CDXML can carry (the codec drops unknown elements and attributes).
//
// The value is a CDXString (Latin-1) and CDXML turns a line break into a carriage return, so
// text is stored as printable ASCII: each UTF-8 byte that is a control character, non-ASCII or
// `%` is written `%XX`.
//
// Through CDXML the first round trip changes the tree slightly (property order, the UTF-8 copy
// of a text, ids of objects written without one); after that it is stable.

/// The text of the document's object tag named `name` (directly inside the document, not on a
/// page), as [`set_document_tag`] stored it. `None` when the document has no such tag or the
/// tag holds no text. A `%XX` that is no byte of UTF-8 text reads as U+FFFD.
pub fn document_tag(doc: &CdxObject, name: &str) -> Option<String> {
    cdx_appearance::tag_text(cdx_appearance::tag_named(doc, name)?).map(|stored| decode_tag_text(&stored))
}

/// Give the document exactly one object tag named `name` holding `value`: an existing one keeps
/// its id and place; otherwise a new tag goes last, with the next unused id.
pub fn set_document_tag(doc: &mut CdxObject, name: &str, value: &str) {
    let stored = encode_tag_text(value);
    match doc.children.iter().position(|c| cdx_appearance::is_tag_named(c, name)) {
        Some(at) => {
            let id = doc.children[at].id;
            doc.children[at] = cdx_appearance::object_tag(id, name, Some(&stored));
            let mut seen = 0;
            doc.children.retain(|c| {
                let named = cdx_appearance::is_tag_named(c, name);
                seen += usize::from(named);
                !named || seen == 1
            });
        }
        None => {
            let id = cdx_table::document_max_id(doc) + 1;
            doc.children.push(cdx_appearance::object_tag(id, name, Some(&stored)));
        }
    }
}

/// Take the document's object tags named `name` out of it, giving the text of the first (as
/// [`document_tag`] reads it). Taking out a tag [`set_document_tag`] added gives back the
/// document as it was before, so it writes the same bytes.
pub fn remove_document_tag(doc: &mut CdxObject, name: &str) -> Option<String> {
    let value = document_tag(doc, name);
    doc.children.retain(|c| !cdx_appearance::is_tag_named(c, name));
    value
}

/// `text` as a document tag stores it: printable ASCII other than `%` as it is, every other
/// byte of its UTF-8 as `%XX`.
pub(super) fn encode_tag_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for &b in text.as_bytes() {
        if (0x20..0x7F).contains(&b) && b != b'%' {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// The text [`encode_tag_text`] stored as `stored`. A character that is not part of a `%XX`
/// stands for itself, so a tag ChemDraw wrote (Latin-1 text) reads as its text.
pub(super) fn decode_tag_text(stored: &str) -> String {
    let mut bytes = Vec::with_capacity(stored.len());
    let mut chars = stored.chars();
    while let Some(c) = chars.next() {
        if c == '%' {
            let rest = chars.as_str();
            let hex = rest.get(..2).filter(|h| h.bytes().all(|d| d.is_ascii_hexdigit()));
            if let Some(b) = hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
                bytes.push(b);
                chars = rest[2..].chars();
                continue;
            }
        }
        let mut buf = [0; 4];
        bytes.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// A width in points as a CDX coordinate (1/65536 pt).
fn coordinate(points: f32) -> i32 {
    (points as f64 * 65536.0).round() as i32
}

/// The width of `bond`'s lines, its own `LineWidth` or the one it inherits (see
/// [`inherit_line_widths`]), in points: `None` for the default
/// ([`Bond::DEFAULT_WIDTH`](super::Bond::DEFAULT_WIDTH)), the width of a bond that names none.
fn line_width(bond: &CdxObject) -> Option<f32> {
    let range = super::Bond::WIDTH_RANGE;
    let points = bond.prop_int(PROP_LINE_WIDTH)? as f32 / 65536.0;
    // ChemDraw writes 0.6 pt as 0x9999, a hair under it.
    ((points - super::Bond::DEFAULT_WIDTH).abs() > 0.005).then(|| points.clamp(*range.start(), *range.end()))
}

/// Give every bond in `obj` that names no `LineWidth` of its own the one it is drawn in: that of
/// the nearest object around it that names one (its fragment, a page, the document), `inherited`
/// above `obj`.
fn inherit_line_widths(obj: &mut CdxObject, inherited: Option<Vec<u8>>) {
    let own = obj.prop(PROP_LINE_WIDTH).map(<[u8]>::to_vec);
    if obj.tag == OBJ_BOND {
        if let (None, Some(width)) = (own, inherited) {
            obj.set(PROP_LINE_WIDTH, width);
        }
        return;
    }
    let here = own.or(inherited);
    for child in &mut obj.children {
        inherit_line_widths(child, here.clone());
    }
}

fn read_document(doc: &CdxObject) -> Option<CdxImport> {
    if doc.tag != OBJ_DOCUMENT {
        return None;
    }
    // The line widths a document's bonds inherit, put onto the bonds: a structure drawn in a
    // ChemDraw document of 1 pt lines keeps them.
    let mut doc = doc.clone();
    inherit_line_widths(&mut doc, None);
    let doc = &doc;
    let pages = || doc.children.iter().filter(|c| c.tag == OBJ_PAGE);
    let (mut atoms, mut bonds) = (0, 0);
    for page in pages() {
        count_structures(page, &mut atoms, &mut bonds);
    }
    // Checked before anything is built, on an upper bound of what reading makes (hydrogens
    // included): the molecule read never has more atoms or bonds than the limits.
    if atoms > MAX_READ_ATOMS || bonds > MAX_READ_BONDS {
        return None;
    }
    let fonts = cdx_fonts::FontTable::of(doc);
    let colors = ColorTable::of(doc);
    let mut more = Readers { look: cdx_look::Reader::new(doc), compounds: Default::default() };
    let mut molecule = Molecule::default();
    // What is read as something to edit, or as a fill of its ring.
    let mut taken = HashSet::new();
    let mut first_atom = HashMap::new();
    let mut atoms_of = HashMap::new();
    // The object each ChemDraw id became (an arrow's `arrow` and its graphic both name it).
    let mut object_of: HashMap<u32, u32> = HashMap::new();
    // The ring fills' curves, put onto their atoms once every structure is read.
    let mut fills = Vec::new();
    for page in pages() {
        let converted = cdx_page::convert_page(page, &fonts, &colors);
        let before = fills.len();
        cdx_appearance::read_ring_fills(page, &colors, &mut fills);
        taken.extend(fills[before..].iter().map(|(id, _)| *id));
        read_container(page, &mut molecule, &mut first_atom, &mut atoms_of, &colors, &fonts, &mut more);
        more.look.boxes(page, &colors);
        let mut bonds = HashMap::new();
        cdx_curly::bond_nodes(page, &mut bonds);
        for mut c in converted {
            // A curly arrow's ends go onto the atoms and bonds they stand on, now they are read.
            if let (PageObject::Curly(a), Some(links)) = (&mut c.object, &c.links) {
                cdx_curly::link(a, links, &molecule, &cdx_curly::ReadIds { atoms_of: &atoms_of, bonds: &bonds });
            }
            // A bracket's ids are its nodes': it encloses the atoms they became, when there are any.
            if let PageObject::Bracket(b) = &mut c.object {
                cdx_bracket::link(b, &atoms_of);
                // Of one around nothing, the graphics are shapes like any other.
                if b.atoms.is_empty() {
                    continue;
                }
            }
            taken.extend(c.ids.iter().copied());
            let id = molecule.push_object(c.object);
            object_of.extend(c.ids.iter().map(|&cdx_id| (cdx_id, id)));
        }
    }
    for page in pages() {
        more.look.marks(page, &object_of, &colors, &fonts);
    }
    cdx_appearance::link_ring_fills(&mut molecule, fills.into_iter().map(|(_, f)| f).collect());
    let steps: Vec<&CdxObject> = pages().flat_map(cdx_page::reaction_steps).collect();
    for object in &mut molecule.objects {
        if let PageObject::Table(table) = object {
            cdx_page::link_table(table, &first_atom, &object_of, &steps);
        }
    }
    cdx_table_arrow::link(&mut molecule, &pages().flat_map(cdx_page::page_objects).collect::<Vec<_>>(), &object_of);
    more.look.finish(&mut molecule);
    more.compounds.finish(&mut molecule, pages(), &atoms_of, &object_of);
    // What the text says is read with the drawing's names.
    super::reaction_table::adopt_written(&mut molecule);
    let other_objects = cdx_shape::read(doc, &taken, &colors, &mut molecule);
    Some(CdxImport { molecule, other_objects })
}

/// Parse CDX bytes (e.g. pasted from ChemDraw, or our own copy) into a Molecule.
/// Returns None if the bytes aren't a parseable CDX with at least one atom.
pub fn cdx_bytes_to_molecule(bytes: &[u8]) -> Option<Molecule> {
    read_cdx(bytes).map(|i| i.molecule).filter(|m| !m.atoms.is_empty())
}

#[cfg(test)]
mod document_tag_tests;

#[cfg(test)]
mod kept_tests;

#[cfg(test)]
mod tests {
    use super::*;

    fn elements_of(mol: &Molecule) -> Vec<String> {
        let mut e: Vec<String> = mol.atoms.iter().map(|a| a.element.clone()).collect();
        e.sort();
        e
    }

    /// ChemDraw 26 stops reading a CDX at one of these flags that has a value.
    #[test]
    fn flags_that_are_there_or_not_have_no_value_in_cdx() {
        let xml = |value: &str| {
            format!(
                r#"<CDXML><page id="1"><arrow id="5" ArrowheadHead="Full" Dipole="{value}" Head3D="200 100 0" Tail3D="100 100 0"/><curve id="6" Closed="{value}" CurvePoints="0 0 0 0 9 9 9 9 9 0 9 0"/><tlcplate id="7" ShowOrigin="{value}" ShowSolventFront="{value}" ShowBorders="{value}" ShowSideTicks="{value}" Transparent="{value}"/></page></CDXML>"#
            )
        };
        fn flags(obj: &CdxObject) -> Vec<Vec<u8>> {
            let own = obj.props.iter().filter(|(t, _)| IMPLIED_FLAGS.contains(t)).map(|(_, v)| v.clone());
            own.chain(obj.children.iter().flat_map(flags)).collect()
        }
        let set = cdxml_document(&xml("yes")).unwrap();
        assert_eq!(flags(&set), vec![Vec::<u8>::new(); 7]);
        assert!(flags(&cdxml_document(&xml("no")).unwrap()).is_empty(), "one that is off is left out");
        // Through the bytes and back to CDXML they are still said to be on.
        let again = cdx_codec::parse(&cdx_codec::write(&set)).unwrap();
        assert_eq!(flags(&again).len(), 7);
        let back = cdxml_of_document(&again);
        for flag in
            ["Dipole", "Closed", "ShowOrigin", "ShowSolventFront", "ShowBorders", "ShowSideTicks", "Transparent"]
        {
            assert!(back.contains(&format!("{flag}=\"yes\"")), "{flag}: {back}");
        }
    }

    #[test]
    fn produces_cdx_with_magic_header() {
        let mut mol = Molecule::default();
        let a = mol.add_atom("O".to_string(), [0.0, 0.0], 0);
        let b = mol.add_atom("C".to_string(), [1.5, 0.0], 0);
        mol.add_bond(a, b, BondOrder::Double);
        let bytes = molecule_to_cdx_bytes(&mol).expect("should produce bytes");
        assert_eq!(&bytes[0..8], b"VjCD0100", "CDX files start with the magic header");
    }

    #[test]
    fn empty_molecule_yields_none_but_an_empty_document_reads_back_empty() {
        assert!(molecule_to_cdx_bytes(&Molecule::default()).is_none());
        let doc = molecule_to_cdx_document(&Molecule::default());
        let back = read_cdx(&doc).expect("a document");
        assert!(back.molecule.atoms.is_empty());
    }

    /// Reads a real ChemDraw clipboard CDX (a brominated naphthol), pinning ChemDraw's byte layout.
    #[test]
    fn parse_real_chemdraw_cdx() {
        let bytes = include_bytes!("../../tests/fixtures/chemdraw_real.cdx");
        let mol = cdx_bytes_to_molecule(bytes).expect("parse real ChemDraw CDX");
        assert_eq!(mol.atoms.len(), 12);
        assert_eq!(mol.bonds.len(), 13);
        assert!(mol.atoms.iter().any(|a| a.element == "O"), "finds the oxygen");
        assert!(mol.atoms.iter().any(|a| a.element == "Br"), "finds the bromine");
        assert!(
            mol.bonds.iter().filter(|b| b.order == BondOrder::Double).count() >= 4,
            "finds the aromatic double bonds"
        );
    }

    /// ChemDraw 26's own file (saved from SMILES `C[C@H](N)C(=O)[O-].[NH4+]`): charges, the
    /// wedge, and two structures inside a group.
    #[test]
    fn reads_chemdraw_charges_wedges_and_groups() {
        let bytes = include_bytes!("../../tests/fixtures/chemdraw26_charge_stereo.cdx");
        let mol = cdx_bytes_to_molecule(bytes).expect("parses");
        let heavy = Molecule { atoms: mol.atoms.iter().filter(|a| a.element != "H").cloned().collect(), ..mol.clone() };
        assert_eq!(elements_of(&heavy), ["C", "C", "C", "N", "N", "O", "O"]);
        // The ammonium on its own has its four hydrogens (in its label, "NH4+"), none of them an atom.
        let ammonium = mol.atoms.iter().find(|a| a.element == "N" && a.charge == 1).unwrap();
        assert_eq!(depict::displayed_h_count(&mol, ammonium.id), 4);
        assert_eq!(mol.atoms.len(), heavy.atoms.len());
        // And they go back to ChemDraw as its hydrogen count, not as atoms.
        let doc = cdx_codec::parse(&molecule_to_cdx_document(&mol)).unwrap();
        let mut nodes = Vec::new();
        find(&doc, OBJ_NODE, &mut nodes);
        assert_eq!(nodes.len(), 7);
        let n = nodes.iter().find(|n| n.prop_int(PROP_ATOM_CHARGE) == Some(1)).unwrap();
        assert_eq!(n.prop_i16(PROP_ATOM_NUM_HYDROGENS), Some(4));
        let charges: Vec<(String, i8)> =
            mol.atoms.iter().filter(|a| a.charge != 0).map(|a| (a.element.clone(), a.charge)).collect();
        assert_eq!(charges.len(), 2);
        assert!(charges.contains(&("O".to_string(), -1)) && charges.contains(&("N".to_string(), 1)));
        let wedge = mol.bonds.iter().find(|b| b.stereo == BondStereo::WedgeUp).expect("the wedge");
        // Narrow end on the stereocentre (a carbon), wide end on the nitrogen.
        assert_eq!(mol.atom_by_id(wedge.begin).unwrap().element, "C");
        assert_eq!(mol.atom_by_id(wedge.end).unwrap().element, "N");
    }

    /// Ions on their own come back from CDX and CDXML with the hydrogens they had, and as the
    /// drawing they were: no hydrogen becomes an atom. So the opposite charge leaves a plain
    /// atom. Water, whose hydrogens a neutral atom does not imply, has them as atoms.
    #[test]
    fn lone_ions_come_back_with_their_hydrogens() {
        for (el, charge, h) in [
            ("N", 1, 4),
            ("N", -1, 2),
            ("O", -1, 1),
            ("O", 1, 3),
            ("S", -1, 1),
            ("Cl", -1, 0),
            ("Na", 1, 0),
            ("N", 0, 0),
        ] {
            let mut m = Molecule::default();
            m.add_atom(el.to_string(), [0.0, 0.0], charge);
            let from_cdx = read_cdx(&molecule_to_cdx_document(&m)).expect("CDX reads").molecule;
            let from_cdxml = read_cdxml(&molecule_to_cdxml(&m)).expect("CDXML reads").molecule;
            for mut back in [from_cdx, from_cdxml] {
                assert_eq!(back.atoms.len(), 1, "{el}{charge:+}");
                assert_eq!((back.atoms[0].element.as_str(), back.atoms[0].charge), (el, charge));
                assert_eq!(depict::displayed_h_count(&back, back.atoms[0].id), h, "{el}{charge:+}");
                back.atoms[0].charge = 0;
                assert_eq!(depict::displayed_h_count(&back, back.atoms[0].id), 0, "{el}{charge:+} neutralised");
            }
        }
        let mut water = Molecule::default();
        let o = water.add_atom("O".to_string(), [0.0, 0.0], 0);
        for k in 0..2 {
            let h = water.add_fragment_atom("H".to_string(), [1.0, k as f32], 0);
            water.add_bond(o, h, BondOrder::Single);
        }
        let back = read_cdx(&molecule_to_cdx_document(&water)).expect("CDX reads").molecule;
        assert_eq!((back.atoms.len(), depict::displayed_h_count(&back, back.atoms[0].id)), (3, 2));
        // An ion that has its hydrogens as atoms (from SMILES) counts each once.
        let mut ammonium = Molecule::default();
        let n = ammonium.add_atom("N".to_string(), [0.0, 0.0], 1);
        for k in 0..4 {
            let h = ammonium.add_fragment_atom("H".to_string(), [1.0, k as f32], 0);
            ammonium.add_bond(n, h, BondOrder::Single);
        }
        assert_eq!(crate::reaction::MolecularFormula::of(&ammonium).plain(), "H4N");
        let back = read_cdx(&molecule_to_cdx_document(&ammonium)).expect("CDX reads").molecule;
        assert_eq!((back.atoms.len(), crate::reaction::MolecularFormula::of(&back).plain()), (1, "H4N".into()));
    }

    #[test]
    fn reads_the_powerpoint_sample() {
        let bytes = include_bytes!("../../tests/fixtures/chemdraw26_benzene.cdx");
        let mol = cdx_bytes_to_molecule(bytes).expect("parses");
        assert_eq!((mol.atoms.len(), mol.bonds.len()), (6, 6));
        // ChemDraw's 14.4 pt bond is the editor's 1.5 units.
        let b = &mol.bonds[0];
        let (p, q) = (mol.atom_by_id(b.begin).unwrap().pos, mol.atom_by_id(b.end).unwrap().pos);
        let len = ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2)).sqrt();
        assert!((len - 1.5).abs() < 0.01, "bond length {len}");
    }

    /// The document style is ChemDraw's: the bond length property is the one ChemDraw reads.
    #[test]
    fn writes_chemdraws_document_style() {
        let mut mol = Molecule::default();
        mol.add_atom("C".to_string(), [0.0, 0.0], 0);
        let doc = cdx_codec::parse(&molecule_to_cdx_document(&mol)).unwrap();
        assert_eq!(doc.prop_u32(0x0805), Some(943_718), "14.4 pt");
        assert!(doc.prop(0x0100).is_some(), "font table");
    }

    fn find<'a>(obj: &'a CdxObject, tag: u16, out: &mut Vec<&'a CdxObject>) {
        for c in &obj.children {
            if c.tag == tag {
                out.push(c);
            }
            find(c, tag, out);
        }
    }

    /// The ethyl cation CH3–CH2+: ChemDraw reads NumHydrogens as the cation's own count, so it
    /// must be the carbocation's two, not the four a "valence + charge" count would give.
    #[test]
    fn writes_a_carbocations_hydrogen_count() {
        let mut mol = Molecule::default();
        let c1 = mol.add_atom("C".to_string(), [0.0, 0.0], 0);
        let c2 = mol.add_atom("C".to_string(), [1.3, 0.0], 1);
        mol.add_bond(c1, c2, BondOrder::Single);

        let doc = cdx_codec::parse(&molecule_to_cdx_document(&mol)).unwrap();
        let mut nodes = Vec::new();
        find(&doc, OBJ_NODE, &mut nodes);
        let cation = nodes.iter().find(|n| n.prop_int(PROP_ATOM_CHARGE) == Some(1)).unwrap();
        assert_eq!(cation.prop_i16(PROP_ATOM_NUM_HYDROGENS), Some(2));
        let (_, label) = parse_cdx_string(cation.children[0].prop(PROP_TEXT).unwrap()).unwrap();
        assert_eq!(label, "CH2+");
    }

    #[test]
    fn writes_labels_charges_and_folded_hydrogens_like_chemdraw() {
        // H2N–CH2–C(=O)–O(-)
        let mut mol = Molecule::default();
        let n = mol.add_atom("N".to_string(), [0.0, 0.0], 0);
        let c1 = mol.add_atom("C".to_string(), [1.3, 0.75], 0);
        let c2 = mol.add_atom("C".to_string(), [2.6, 0.0], 0);
        let o1 = mol.add_atom("O".to_string(), [2.6, -1.5], 0);
        let o2 = mol.add_atom("O".to_string(), [3.9, 0.75], -1);
        mol.add_bond(n, c1, BondOrder::Single);
        mol.add_bond(c1, c2, BondOrder::Single);
        mol.add_bond(c2, o1, BondOrder::Double);
        mol.add_bond(c2, o2, BondOrder::Single);
        // A hydrogen of the NH2 group: folded into the label, not a node.
        let h = mol.add_atom("H".to_string(), [-1.0, 0.5], 0);
        mol.atom_by_id_mut(h).unwrap().group_h = true;
        mol.add_bond(n, h, BondOrder::Single);

        let doc = cdx_codec::parse(&molecule_to_cdx_document(&mol)).unwrap();
        let mut nodes = Vec::new();
        find(&doc, OBJ_NODE, &mut nodes);
        assert_eq!(nodes.len(), 5, "the folded hydrogen is not a node");
        let nitrogen = nodes.iter().find(|n| n.prop_i16(PROP_NODE_ELEMENT) == Some(7)).unwrap();
        assert_eq!(nitrogen.prop_i16(PROP_ATOM_NUM_HYDROGENS), Some(2));
        let text = &nitrogen.children[0];
        let (runs, label) = parse_cdx_string(text.prop(PROP_TEXT).unwrap()).unwrap();
        assert_eq!(runs, [(0, FACE_FORMULA)]);
        // The bond comes from the right, so the hydrogens are on the left: "H2N", right-aligned.
        assert_eq!(label, "H2N");
        assert_eq!(text.prop(PROP_LABEL_ALIGNMENT), Some(&[ALIGN_RIGHT][..]));
        let anion = nodes.iter().find(|n| n.prop_int(PROP_ATOM_CHARGE) == Some(-1)).unwrap();
        let (_, label) = parse_cdx_string(anion.children[0].prop(PROP_TEXT).unwrap()).unwrap();
        assert_eq!(label, "O-");
        // Carbons carry no label.
        assert_eq!(nodes.iter().filter(|n| n.children.is_empty()).count(), 2);
        let mut bonds = Vec::new();
        find(&doc, OBJ_BOND, &mut bonds);
        assert_eq!(bonds.len(), 4, "no bond to the folded hydrogen");
        let ids: std::collections::HashSet<u32> = nodes.iter().map(|n| n.id).collect();
        assert!(bonds.iter().all(|b| ids.contains(&b.prop_u32(PROP_BOND_BEGIN).unwrap())
            && ids.contains(&b.prop_u32(PROP_BOND_END).unwrap())));
    }

    /// "Ac" and "Ts" are the acetyl and tosyl labels, not actinium and tennessine: written and
    /// read back as labels.
    #[test]
    fn acetyl_and_tosyl_labels_are_written_as_labels_not_elements() {
        let mut mol = Molecule::default();
        let n = mol.add_atom("N".to_string(), [0.0, 0.0], 0);
        let ac = mol.add_atom("Ac".to_string(), [1.3, 0.75], 0);
        let ts = mol.add_atom("Ts".to_string(), [-1.3, 0.75], 0);
        mol.add_bond(n, ac, BondOrder::Single);
        mol.add_bond(n, ts, BondOrder::Single);

        let doc = cdx_codec::parse(&molecule_to_cdx_document(&mol)).unwrap();
        let mut nodes = Vec::new();
        find(&doc, OBJ_NODE, &mut nodes);
        for text in ["Ac", "Ts"] {
            let node = nodes
                .iter()
                .find(|n| {
                    n.children
                        .first()
                        .and_then(|t| t.prop(PROP_TEXT))
                        .and_then(parse_cdx_string)
                        .is_some_and(|(_, l)| l == text)
                })
                .unwrap_or_else(|| panic!("{text} has its label"));
            assert_eq!(node.prop_i16(PROP_NODE_TYPE), Some(NODE_UNSPECIFIED), "{text}");
            assert_eq!(node.prop_i16(PROP_NODE_ELEMENT), None, "{text} is no element");
            assert_eq!(node.prop_i16(PROP_ATOM_NUM_HYDROGENS), None, "{text}");
        }
        let back = cdx_bytes_to_molecule(&molecule_to_cdx_document(&mol)).expect("reads back");
        assert_eq!(elements_of(&back), ["Ac", "N", "Ts"]);
    }

    /// Actinium from ChemDraw (a node of element 89) still reads as "Ac".
    #[test]
    fn reads_an_actinium_node_as_ac() {
        let mut mol = Molecule::default();
        mol.add_atom("Pt".to_string(), [0.0, 0.0], 0);
        let mut doc = cdx_codec::parse(&molecule_to_cdx_document(&mol)).unwrap();
        fn set_element(obj: &mut CdxObject) {
            for c in &mut obj.children {
                if c.tag == OBJ_NODE && c.prop_i16(PROP_NODE_ELEMENT) == Some(78) {
                    c.set(PROP_NODE_ELEMENT, 89i16.to_le_bytes().to_vec());
                }
                set_element(c);
            }
        }
        set_element(&mut doc);
        let back = cdx_bytes_to_molecule(&cdx_codec::write(&doc)).expect("reads");
        assert_eq!(elements_of(&back), ["Ac"]);
    }

    /// A chain of carbons `C0–C1–…`, bond k from Ck to Ck+1 with the given order and stereo.
    fn chain_of(bonds: &[(BondOrder, BondStereo, DoublePosition)]) -> Molecule {
        let mut mol = Molecule::default();
        let atoms: Vec<u32> =
            (0..=bonds.len()).map(|k| mol.add_atom("C".to_string(), [k as f32 * 1.5, (k % 2) as f32], 0)).collect();
        for (k, (order, stereo, position)) in bonds.iter().enumerate() {
            let id = mol.add_bond(atoms[k], atoms[k + 1], order.clone());
            let bond = mol.bond_by_id_mut(id).unwrap();
            bond.stereo = stereo.clone();
            bond.double_position = *position;
        }
        mol
    }

    /// Quadruple, hashed, hollow wedge, dative and a chosen double-bond side survive a round
    /// trip, with each bond's direction kept.
    #[test]
    fn round_trips_the_bond_menus_orders_styles_and_double_positions() {
        use DoublePosition::*;
        let bonds = [
            (BondOrder::Quadruple, BondStereo::None, Auto),
            (BondOrder::Single, BondStereo::Hashed, Auto),
            (BondOrder::Single, BondStereo::HollowWedge, Auto),
            (BondOrder::Single, BondStereo::Dative, Auto),
            (BondOrder::Double, BondStereo::None, Left),
            (BondOrder::Double, BondStereo::None, Right),
            (BondOrder::Double, BondStereo::None, Center),
            (BondOrder::Double, BondStereo::None, Auto),
        ];
        let mol = chain_of(&bonds);
        let back = cdx_bytes_to_molecule(&molecule_to_cdx_document(&mol)).expect("reads back");
        assert_eq!(back.bonds.len(), bonds.len());
        for (k, (bond, (order, stereo, position))) in back.bonds.iter().zip(&bonds).enumerate() {
            assert_eq!((&bond.order, &bond.stereo, bond.double_position), (order, stereo, *position), "bond {k}");
            assert_eq!(
                (bond.begin, bond.end),
                (back.atoms[k].id, back.atoms[k + 1].id),
                "bond {k} keeps its direction"
            );
        }
    }

    /// ChemDraw's "…End" hollow wedge has its narrow end at the bond's end atom: read turned around.
    #[test]
    fn a_hollow_wedge_drawn_from_the_end_is_read_from_its_narrow_end() {
        let mol = chain_of(&[(BondOrder::Single, BondStereo::HollowWedge, DoublePosition::Auto)]);
        let mut doc = cdx_codec::parse(&molecule_to_cdx_document(&mol)).unwrap();
        fn flip(obj: &mut CdxObject) {
            if obj.tag == OBJ_BOND {
                obj.set(PROP_BOND_DISPLAY, 10i16.to_le_bytes().to_vec());
            }
            obj.children.iter_mut().for_each(flip);
        }
        flip(&mut doc);
        let back = cdx_bytes_to_molecule(&cdx_codec::write(&doc)).unwrap();
        let bond = &back.bonds[0];
        assert_eq!(bond.stereo, BondStereo::HollowWedge);
        assert_eq!((bond.begin, bond.end), (back.atoms[1].id, back.atoms[0].id));
    }

    #[test]
    fn round_trips_elements_charges_stereo_and_labels() {
        let mut mol = Molecule::default();
        let c = mol.add_atom("C".to_string(), [0.0, 0.0], 0);
        let pt = mol.add_atom("Pt".to_string(), [1.5, 0.0], 2);
        let se = mol.add_atom("Se".to_string(), [0.0, 1.5], 0);
        let ph = mol.add_atom("Ph".to_string(), [-1.5, 0.0], 0);
        let ester = mol.add_atom("CO_2Et".to_string(), [0.0, -1.5], 0);
        let tbu = mol.add_atom("//t//Bu".to_string(), [1.5, 1.5], 0);
        let n = mol.add_atom("N".to_string(), [3.0, 0.0], 1);
        let stereo = [
            (c, pt, BondStereo::WedgeUp),
            (c, se, BondStereo::WedgeDown),
            (c, ph, BondStereo::Bold),
            (c, ester, BondStereo::Dashed),
            (se, tbu, BondStereo::Wavy),
            (pt, n, BondStereo::None),
        ];
        for (a, b, s) in &stereo {
            let id = mol.add_bond(*a, *b, BondOrder::Single);
            mol.bond_by_id_mut(id).unwrap().stereo = s.clone();
        }
        let id = mol.bond_between(pt, n).unwrap().id;
        mol.bond_by_id_mut(id).unwrap().order = BondOrder::Triple;

        let back = cdx_bytes_to_molecule(&molecule_to_cdx_document(&mol)).expect("reads back");
        assert_eq!(back.atoms.len(), mol.atoms.len());
        let by_element = |m: &Molecule, e: &str| m.atoms.iter().find(|a| a.element == e).cloned();
        for atom in &mol.atoms {
            let other = by_element(&back, &atom.element).unwrap_or_else(|| panic!("{} came back", atom.element));
            assert_eq!(other.charge, atom.charge, "{}", atom.element);
        }
        // Positions keep their shape (the whole structure may move onto the page).
        let d = |m: &Molecule, a: &str, b: &str| {
            let (p, q) = (by_element(m, a).unwrap().pos, by_element(m, b).unwrap().pos);
            ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2)).sqrt()
        };
        assert!((d(&back, "Pt", "Se") - d(&mol, "Pt", "Se")).abs() < 1e-3);
        for (a, b, s) in &stereo {
            let (ea, eb) = (&mol.atom_by_id(*a).unwrap().element, &mol.atom_by_id(*b).unwrap().element);
            let (ia, ib) = (by_element(&back, ea).unwrap().id, by_element(&back, eb).unwrap().id);
            let bond = back.bond_between(ia, ib).expect("bond");
            assert_eq!(&bond.stereo, s, "{ea}-{eb}");
            if *s != BondStereo::None {
                assert_eq!(bond.begin, ia, "narrow end kept on {ea}");
            }
        }
        let triple = back.bonds.iter().filter(|b| b.order == BondOrder::Triple).count();
        assert_eq!(triple, 1);
    }

    /// A fragment's name whose bond comes from the right is in the file as it is, not letter by
    /// letter backwards, so it is still that fragment when the file is opened: formula and weight.
    #[test]
    fn a_name_with_its_bond_on_the_right_comes_back_as_that_name() {
        use crate::reaction::MolecularFormula;
        for name in ["TDP", "TTP", "TEG", "TMS", "TIPS", "PMB", "OMe", "CO_2Me", "OTBS"] {
            let mut mol = Molecule::default();
            let x = mol.add_atom(name.to_string(), [0.0, 0.0], 0);
            let c = mol.add_atom("C".to_string(), [1.5, 0.0], 0);
            mol.add_bond(x, c, BondOrder::Single);
            let (formula, weight) = (MolecularFormula::of(&mol), MolecularFormula::of(&mol).weight());
            assert!(weight.is_some(), "{name}");
            let xml = molecule_to_cdxml(&mol);
            for back in
                [cdx_bytes_to_molecule(&molecule_to_cdx_document(&mol)).unwrap(), read_cdxml(&xml).unwrap().molecule]
            {
                assert_eq!(MolecularFormula::of(&back), formula, "{name}: {:?}", elements_of(&back));
            }
        }
    }

    #[test]
    fn writing_moves_structures_onto_the_page_once() {
        let mut mol = Molecule::default();
        mol.add_atom("C".to_string(), [-10.0, -4.0], 0);
        mol.add_atom("O".to_string(), [-8.5, -4.0], 0);
        let once = cdx_bytes_to_molecule(&molecule_to_cdx_document(&mol)).unwrap();
        assert!(once.atoms.iter().all(|a| a.pos[0] > 0.0 && a.pos[1] > 0.0));
        let twice = cdx_bytes_to_molecule(&molecule_to_cdx_document(&once)).unwrap();
        for (a, b) in once.atoms.iter().zip(&twice.atoms) {
            assert!(
                (a.pos[0] - b.pos[0]).abs() < 1e-4 && (a.pos[1] - b.pos[1]).abs() < 1e-4,
                "stable once on the page"
            );
        }
    }

    #[test]
    fn merging_keeps_chemdraws_settings_and_other_objects() {
        let original = include_bytes!("../../tests/fixtures/chemdraw26_benzene.cdx");
        let mut doc = cdx_codec::parse(original).unwrap();
        // A caption next to the structure, as ChemDraw would have it on the page.
        let mut caption = CdxObject::new(OBJ_TEXT, 500);
        caption.set(PROP_TEXT, cdx_string(&[(0, 0)], "compound 1"));
        doc.children[0].children.push(caption);
        let original = cdx_codec::write(&doc);

        let mut mol = cdx_bytes_to_molecule(&original).unwrap();
        let first = mol.atoms[0].id;
        let pos = mol.atoms[0].pos;
        let o = mol.add_atom("O".to_string(), [pos[0], pos[1] - 1.5], 0);
        mol.add_bond(first, o, BondOrder::Single);

        let merged = merge_into_cdx(&original, &mol);
        let import = read_cdx(&merged).unwrap();
        assert_eq!(import.molecule.atoms.len(), 7, "the structure is replaced, not doubled");
        assert_eq!(import.other_objects, 1, "the caption stays");
        let doc = cdx_codec::parse(&merged).unwrap();
        assert_eq!(doc.prop(PROP_CREATION_PROGRAM), cdx_codec::parse(&original).unwrap().prop(PROP_CREATION_PROGRAM));
        let mut ids: Vec<u32> = Vec::new();
        fn all_ids(o: &CdxObject, out: &mut Vec<u32>) {
            if o.tag != OBJ_TEXT {
                out.push(o.id);
            }
            o.children.iter().for_each(|c| all_ids(c, out));
        }
        all_ids(&doc, &mut ids);
        let unique: std::collections::HashSet<_> = ids.iter().collect();
        assert_eq!(unique.len(), ids.len(), "no id is used twice");
    }

    /// A CDX document with one carbon chain per entry of `chains`, each node with hydrogen count
    /// `hydrogens` (if not 0), and the chain's bonds repeated `passes` times.
    fn chain_document(chains: &[usize], passes: usize, hydrogens: i16) -> Vec<u8> {
        let mut next = 1;
        let mut id = || {
            next += 1;
            next
        };
        let mut page = CdxObject::new(OBJ_PAGE, id());
        for &n in chains {
            let mut frag = CdxObject::new(OBJ_FRAGMENT, id());
            let nodes: Vec<u32> = (0..n).map(|_| id()).collect();
            for (k, &node) in nodes.iter().enumerate() {
                let mut obj = CdxObject::new(OBJ_NODE, node);
                obj.set(PROP_2D_POSITION, point(0.0, k as f64 * SCALE));
                if hydrogens != 0 {
                    obj.set(PROP_ATOM_NUM_HYDROGENS, hydrogens.to_le_bytes().to_vec());
                }
                frag.children.push(obj);
            }
            for _ in 0..passes {
                for pair in nodes.windows(2) {
                    let mut bond = CdxObject::new(OBJ_BOND, id());
                    bond.set(PROP_BOND_BEGIN, pair[0].to_le_bytes().to_vec());
                    bond.set(PROP_BOND_END, pair[1].to_le_bytes().to_vec());
                    frag.children.push(bond);
                }
            }
            page.children.push(frag);
        }
        let mut doc = CdxObject::new(OBJ_DOCUMENT, 1);
        doc.children.push(page);
        cdx_codec::write(&doc)
    }

    #[test]
    fn reads_a_chain_as_large_as_allowed_and_drops_repeated_bonds() {
        let import = read_cdx(&chain_document(&[MAX_READ_ATOMS / 2], 2, 0)).expect("within the limits");
        assert_eq!(import.molecule.atoms.len(), MAX_READ_ATOMS / 2);
        assert_eq!(import.molecule.bonds.len(), MAX_READ_ATOMS / 2 - 1, "a bond given twice is one bond");
        let import =
            read_cdx(&chain_document(&[MAX_READ_ATOMS / 2, MAX_READ_ATOMS / 2], 1, 0)).expect("within the limits");
        assert_eq!(import.molecule.atoms.len(), MAX_READ_ATOMS);
        assert_eq!(import.molecule.bonds.len(), MAX_READ_ATOMS - 2);
    }

    #[test]
    fn refuses_documents_with_more_atoms_or_bonds_than_allowed() {
        // In one fragment, and across fragments of one document.
        assert!(read_cdx(&chain_document(&[MAX_READ_ATOMS + 1], 1, 0)).is_none());
        assert!(read_cdx(&chain_document(&[MAX_READ_ATOMS / 2 + 1, MAX_READ_ATOMS / 2], 1, 0)).is_none());
        // Bonds over the limit, even when they repeat bonds already there.
        assert!(read_cdx(&chain_document(&[MAX_READ_BONDS / 2 + 2], 2, 0)).is_none());
        assert!(cdx_bytes_to_molecule(&chain_document(&[MAX_READ_ATOMS + 1], 1, 0)).is_none());
    }

    #[test]
    fn counts_the_hydrogens_nodes_bring_against_the_limits() {
        // Carbons on their own, each with eight hydrogens (more are read as eight): nine atoms
        // and eight bonds a node.
        let n = MAX_READ_ATOMS / 9;
        for h in [8, 100] {
            let mol = read_cdx(&chain_document(&[n], 0, h)).expect("within the limits").molecule;
            assert_eq!(mol.atoms.len(), 9 * n);
            assert_eq!(mol.bonds.len(), 8 * n);
            assert!(mol.atoms.iter().filter(|a| a.element == "H").all(|a| a.group_h));
        }
        assert!(read_cdx(&chain_document(&[n + 1], 0, 8)).is_none(), "too many atoms with the hydrogens");
        // Hydrogens counted, and their bonds, even on a node whose bonds leave them out.
        let n = MAX_READ_BONDS / 3 + 2;
        assert!(2 * n <= MAX_READ_ATOMS && 2 * (n - 1) <= MAX_READ_BONDS);
        assert!(read_cdx(&chain_document(&[n], 2, 0)).is_some());
        assert!(read_cdx(&chain_document(&[n], 2, 1)).is_none(), "too many bonds with the hydrogens");
    }

    #[test]
    fn formula_runs_become_scripts() {
        assert_eq!(compact_markup(&rich_of(&[(0, FACE_FORMULA)], "NH4+")), "NH_4^+");
        assert_eq!(compact_markup(&rich_of(&[(0, 0), (2, FACE_SUBSCRIPT), (3, 0)], "CO2Et")), "CO_2Et");
        assert_eq!(compact_markup(&rich_of(&[(0, FACE_ITALIC), (1, 0)], "tBu")), "//t//Bu");
        assert_eq!(compact_markup(&rich_of(&[(0, 0), (2, FACE_SUBSCRIPT)], "SO42")), "SO_{42}");
        for markup in ["CO_2Et", "//t//Bu", "**Bn**", "SO_{42}", "N_3"] {
            let rich = RichText::parse(markup);
            assert_eq!(compact_markup(&rich), markup);
        }
    }

    /// A molecule touching every writer rule: labels, charges, folded and explicit hydrogens,
    /// every bond display, a ring fill, a lone ion, and interleaved structures.
    fn writer_fixture() -> Molecule {
        let mut m = Molecule::default();
        let group_h = |m: &mut Molecule, heavy: u32, pos: [f32; 2]| {
            let h = m.add_atom("H".to_string(), pos, 0);
            m.atom_by_id_mut(h).unwrap().group_h = true;
            m.add_bond(heavy, h, BondOrder::Single);
        };
        let bond = |m: &mut Molecule, a: u32, b: u32, stereo: BondStereo| {
            let id = m.add_bond(a, b, BondOrder::Single);
            m.bond_by_id_mut(id).unwrap().stereo = stereo;
        };
        // A filled benzene ring, its atoms and bonds interleaved with a second structure's.
        let mut ring = Vec::new();
        let mut other = Vec::new();
        for i in 0..6 {
            let t = i as f32 * std::f32::consts::PI / 3.0;
            ring.push(m.add_atom("C".to_string(), [1.5 * t.cos(), 1.5 * t.sin()], 0));
            if i % 2 == 0 {
                let k = i / 2;
                other.push(m.add_atom(["N", "C", "S"][k].to_string(), [8.0 + i as f32, 0.0], [1, 0, -1][k]));
            }
        }
        for i in 0..6 {
            let order = if i % 2 == 0 { BondOrder::Double } else { BondOrder::Single };
            m.add_bond(ring[i], ring[(i + 1) % 6], order);
            if i == 1 {
                m.add_bond(other[0], other[1], BondOrder::Single);
            }
        }
        m.add_bond(other[1], other[2], BondOrder::Triple);
        m.set_ring_fill(ring.clone(), [255, 200, 0, 128]);
        // NH2 on the ring's right, and H3N+ (its hydrogens before the N) on the second structure.
        let n = m.add_atom("N".to_string(), [3.0, 0.0], 0);
        m.add_bond(ring[0], n, BondOrder::Single);
        group_h(&mut m, n, [3.8, 0.5]);
        group_h(&mut m, n, [3.8, -0.5]);
        for k in 0..3 {
            group_h(&mut m, other[0], [7.0, k as f32]);
        }
        // An alkoxide on a bold bond, a wedge to an ester label, a hash to Ph, dashed and wavy bonds.
        let o = m.add_atom("O".to_string(), [-3.0, 0.0], -1);
        bond(&mut m, ring[3], o, BondStereo::Bold);
        let ester = m.add_atom("CO_2Et".to_string(), [0.75, 3.0], 0);
        bond(&mut m, ring[1], ester, BondStereo::WedgeUp);
        let ph = m.add_atom("Ph".to_string(), [-0.75, 3.0], 0);
        bond(&mut m, ring[2], ph, BondStereo::WedgeDown);
        let tbu = m.add_atom("//t//Bu".to_string(), [-0.75, -3.0], 0);
        bond(&mut m, ring[4], tbu, BondStereo::Dashed);
        let d = m.add_atom("D".to_string(), [0.75, -3.0], 0);
        bond(&mut m, ring[5], d, BondStereo::Wavy);
        // A hydrogen drawn on purpose stays an atom; a carbanion; a lone chloride.
        let h = m.add_atom("H".to_string(), [-1.0, 5.0], 0);
        m.add_bond(ph, h, BondOrder::Single);
        let anion = m.add_atom("C".to_string(), [12.0, 2.0], -1);
        m.add_bond(other[2], anion, BondOrder::Single);
        m.add_atom("Cl".to_string(), [-5.0, -5.0], -1);
        m
    }

    /// `molecule_to_cdx_document` without its creation program (which names the version).
    fn cdx_without_version(mol: &Molecule) -> Vec<u8> {
        let mut bytes = molecule_to_cdx_document(mol);
        let program = cdx_string(&[], &format!("ChemBuilder {}", env!("CARGO_PKG_VERSION")));
        let mut prop = PROP_CREATION_PROGRAM.to_le_bytes().to_vec();
        prop.extend_from_slice(&(program.len() as u16).to_le_bytes());
        prop.extend_from_slice(&program);
        let at = bytes.windows(prop.len()).position(|w| w == prop).expect("a creation program");
        bytes.drain(at..at + prop.len());
        bytes
    }

    /// [`writer_fixture`] is written byte for byte as the golden file. The golden file has no
    /// ring fill; with the fill, the output is that plus the fill's curve and colour.
    #[test]
    fn writers_keep_their_output() {
        let golden = include_bytes!("../../tests/fixtures/writer_golden.cdx");
        let mut m = writer_fixture();
        let filled = cdx_without_version(&m);
        m.ring_fills.clear();
        assert_eq!(cdx_without_version(&m), golden);

        let mut doc = cdx_codec::parse(&filled).unwrap();
        let page = &mut doc.children[0];
        let curves: Vec<CdxObject> =
            page.children.iter().filter(|c| cdx_appearance::is_ring_fill(c)).cloned().collect();
        assert_eq!(curves.len(), 1);
        page.children.retain(|c| !cdx_appearance::is_ring_fill(c));
        // The fill's colour is the one the golden table gets next.
        let golden_doc = cdx_codec::parse(golden).unwrap();
        let next_new = ColorTable::of(&golden_doc).index_of(Some([255, 200, 0, 255]));
        assert_eq!(cdx_colors::own_index(&curves[0]), Some(next_new));
        assert_eq!(ColorTable::of(&doc).rgba(next_new), Some([255, 200, 0, 255]));
        doc.set(cdx_colors::PROP_COLOR_TABLE, golden_doc.prop(cdx_colors::PROP_COLOR_TABLE).unwrap().to_vec());
        assert_eq!(cdx_codec::write(&doc), golden, "nothing else changes");
    }

    /// A zigzag chain of `n` atoms, every tenth an NH whose hydrogen is folded into its label.
    fn chain(n: usize) -> Molecule {
        let mut m = Molecule::default();
        let mut prev = None;
        for i in 0..n {
            let at = [i as f32 * 1.3, if i % 2 == 0 { 0.0 } else { 0.75 }];
            let element = if i % 10 == 5 { "N" } else { "C" };
            let a = m.add_atom(element.to_string(), at, 0);
            if element == "N" {
                let h = m.add_atom("H".to_string(), [at[0], at[1] + 1.0], 0);
                m.atom_by_id_mut(h).unwrap().group_h = true;
                m.add_bond(a, h, BondOrder::Single);
            }
            if let Some(p) = prev {
                m.add_bond(p, a, BondOrder::Single);
            }
            prev = Some(a);
        }
        m
    }

    /// How long both writers take on long chains: run in release with `--ignored --nocapture`.
    #[test]
    #[ignore]
    fn writer_time_on_long_chains() {
        for n in [25_000, 50_000, 100_000] {
            let m = chain(n);
            let t = std::time::Instant::now();
            let cdx = molecule_to_cdx_document(&m);
            let t_cdx = t.elapsed();
            let t = std::time::Instant::now();
            let xml = molecule_to_cdxml(&m);
            let t_xml = t.elapsed();
            println!("{n:>7} atoms: cdx {t_cdx:?} ({} bytes), cdxml {t_xml:?} ({} bytes)", cdx.len(), xml.len());
        }
    }

    // --- CDXML ---

    fn count(hay: &str, needle: &str) -> usize {
        hay.matches(needle).count()
    }

    /// A CDXML document reads back to the molecule the CDX one does.
    fn assert_cdxml_reads_like_cdx(m: &Molecule) -> String {
        let xml = molecule_to_cdxml(m);
        let from_xml = read_cdxml(&xml).expect("CDXML reads").molecule;
        let from_cdx = read_cdx(&molecule_to_cdx_document(m)).expect("CDX reads").molecule;
        assert_eq!(from_xml, from_cdx, "{xml}");
        let read = cdx_file_rs::cdxml::parse_cdxml_with_warnings(&xml).unwrap();
        assert!(read.warnings.is_empty(), "{:?}", read.warnings);
        xml
    }

    #[test]
    fn cdxml_is_the_cdx_document_written_as_xml() {
        let xml = assert_cdxml_reads_like_cdx(&writer_fixture());
        assert!(xml.starts_with("<?xml ") && xml.contains("<!DOCTYPE CDXML"));
        // ChemDraw's own style: 14.4 pt, as ChemDraw stores it.
        assert!(xml.contains("BondLength=\"14.399994\""), "{xml}");
        assert!(xml.contains("<font id=\"3\" charset=\"iso-8859-1\" name=\"Arial\"/>"), "{xml}");
    }

    #[test]
    fn cdxml_names_elements_charges_and_bond_styles() {
        let mut mol = Molecule::default();
        let c = mol.add_atom("C".to_string(), [0.0, 0.0], 0);
        let o = mol.add_atom("O".to_string(), [1.5, 0.0], -1);
        let n = mol.add_atom("N".to_string(), [0.0, 1.5], 0);
        let up = mol.add_bond(c, o, BondOrder::Single);
        mol.bond_by_id_mut(up).unwrap().stereo = BondStereo::WedgeUp;
        let down = mol.add_bond(c, n, BondOrder::Single);
        mol.bond_by_id_mut(down).unwrap().stereo = BondStereo::WedgeDown;
        let xml = assert_cdxml_reads_like_cdx(&mol);
        assert_eq!(count(&xml, "Element="), 2, "carbon is the default node: {xml}");
        assert!(xml.contains("Element=\"8\"") && xml.contains("Element=\"7\""), "{xml}");
        assert!(xml.contains("Charge=\"-1\""), "{xml}");
        assert!(xml.contains("Display=\"WedgeBegin\"") && xml.contains("Display=\"WedgedHashBegin\""), "{xml}");
    }

    #[test]
    fn cdxml_keeps_the_bond_menus_orders_styles_and_double_positions() {
        let mut mol = Molecule::default();
        let atoms: Vec<u32> = (0..6).map(|k| mol.add_atom("C".to_string(), [k as f32, 0.0], 0)).collect();
        let mut bond = |k: usize, order: BondOrder, stereo: BondStereo, position: DoublePosition| {
            let id = mol.add_bond(atoms[k], atoms[k + 1], order);
            let b = mol.bond_by_id_mut(id).unwrap();
            b.stereo = stereo;
            b.double_position = position;
        };
        bond(0, BondOrder::Quadruple, BondStereo::None, DoublePosition::Auto);
        bond(1, BondOrder::Single, BondStereo::Hashed, DoublePosition::Auto);
        bond(2, BondOrder::Single, BondStereo::HollowWedge, DoublePosition::Auto);
        bond(3, BondOrder::Single, BondStereo::Dative, DoublePosition::Auto);
        bond(4, BondOrder::Double, BondStereo::None, DoublePosition::Left);
        let xml = assert_cdxml_reads_like_cdx(&mol);
        assert_eq!(count(&xml, "Order=\"4\""), 1, "{xml}");
        assert_eq!(count(&xml, "Display=\"Hash\""), 1, "{xml}");
        assert_eq!(count(&xml, "Display=\"HollowWedgeBegin\""), 1, "{xml}");
        assert_eq!(count(&xml, "Order=\"dative\""), 1, "{xml}");
        assert_eq!(count(&xml, "DoublePosition=\"Left\""), 1, "{xml}");
        assert!(!xml.contains("Display2"), "the double bond's side is its own property: {xml}");
        // And back: the side the user chose survives CDX.
        let read = read_cdx(&molecule_to_cdx_document(&mol)).unwrap().molecule;
        assert!(read.bonds.iter().any(|b| b.double_position == DoublePosition::Left));
    }

    #[test]
    fn cdxml_labels_are_unspecified_nodes_with_their_text() {
        let mut mol = Molecule::default();
        let c = mol.add_atom("C".to_string(), [0.0, 0.0], 0);
        let ester = mol.add_atom("CO_2Et".to_string(), [0.0, -1.5], 0);
        let odd = mol.add_atom("R&D<1>".to_string(), [1.5, 0.0], 0);
        mol.add_bond(c, ester, BondOrder::Single);
        mol.add_bond(c, odd, BondOrder::Single);
        let xml = assert_cdxml_reads_like_cdx(&mol);
        assert_eq!(count(&xml, "NodeType=\"Unspecified\""), 2, "{xml}");
        assert!(xml.contains(">CO</s><s font=\"3\" size=\"10\" face=\"32\" color=\"0\">2</s>"), "{xml}");
        assert!(xml.contains("R&amp;D&lt;1&gt;") && !xml.contains("R&D"), "{xml}");
    }

    #[test]
    fn cdxml_folds_group_hydrogens_into_the_label() {
        // H2N–CH3, with one hydrogen of the NH2 an atom brought in by the group.
        let mut mol = Molecule::default();
        let n = mol.add_atom("N".to_string(), [0.0, 0.0], 0);
        let c = mol.add_atom("C".to_string(), [1.3, 0.75], 0);
        mol.add_bond(n, c, BondOrder::Single);
        let h = mol.add_atom("H".to_string(), [-1.0, 0.5], 0);
        mol.atom_by_id_mut(h).unwrap().group_h = true;
        mol.add_bond(n, h, BondOrder::Single);
        let xml = molecule_to_cdxml(&mol);
        assert_eq!(count(&xml, "<n "), 2, "the group's hydrogen is not a node: {xml}");
        assert_eq!(count(&xml, "<b "), 1, "nor is its bond: {xml}");
        assert!(xml.contains("NumHydrogens=\"2\"") && xml.contains("LabelAlignment=\"Right\""), "{xml}");
    }
}
