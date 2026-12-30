pub mod align;
pub mod bracket;
pub mod canonical;
pub mod cdx;
pub(crate) mod cdx_appearance;
pub(crate) mod cdx_bracket;
pub mod cdx_codec;
pub(crate) mod cdx_colors;
pub(crate) mod cdx_compound;
pub(crate) mod cdx_curly;
pub(crate) mod cdx_fonts;
pub(crate) mod cdx_kept;
pub(crate) mod cdx_look;
pub(crate) mod cdx_page;
pub(crate) mod cdx_shape;
pub(crate) mod cdx_table;
pub(crate) mod cdx_table_arrow;
#[cfg(test)]
mod chemdraw_look_tests;
pub mod cleanup;
pub mod compound;
pub mod curly;
pub mod depict;
pub mod depth;
pub mod design;
pub mod elements;
pub mod fragment;
#[cfg(windows)]
pub mod image;
pub mod layout;
pub mod line_style;
pub(crate) mod lookup;
pub mod mol2;
#[cfg(windows)]
pub mod ole;
pub mod on_arrow;
pub mod page;
pub mod part;
pub mod reaction_cleanup;
pub mod reaction_table;
pub mod smiles;
pub(crate) mod straighten;
#[cfg(not(target_arch = "wasm32"))]
pub mod svg;

mod fusion;
mod kekule;

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub use bracket::{Bracket, BracketShape, BracketUsage, RepeatPattern};
pub use cdx_shape::object::{ArrowShape, OrbitalKind, PageShape, ShapeFill, ShapeHandle, ShapeKind, SymbolKind};
pub use compound::{Compound, CompoundNotice, Resolved};
pub use curly::{CurlyArrow, CurlyEnd, CurlyKind};
pub use layout::{Align, GridMode, LayoutCell, LayoutFrame, LayoutKind, Spacing};
pub use on_arrow::{ArrowSide, OnArrow};
pub use page::{
    ArrowKind, ArrowLine, PageArrow, PageObject, PageText, ReactionTable, TableEntry, TextAlign, WrittenEntry,
};
pub use straighten::Straighten;

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub enum BondStereo {
    #[default]
    None,
    WedgeUp,     // w: solid wedge (toward viewer), narrow at begin
    WedgeDown,   // W/h: hash wedge (away from viewer), narrow at begin
    Bold,        // H/b: thick/heavy bond
    Dashed,      // d: dashed line
    Wavy,        // y: wavy bond (undefined stereo)
    Hashed,      // plain (non-wedged) hashed bond: evenly spaced ticks of constant width
    HollowWedge, // outlined (unfilled) wedge, narrow at begin
    Dative,      // dative (coordinate) bond: an arrow pointing from begin to end
}

/// Which side of a double bond its second line is drawn on (ChemDraw's "Bond Position").
///
/// `Left`/`Right` are relative to the bond's begin→end direction as seen on screen, so
/// reversing a bond must swap them (see [`DoublePosition::reversed`]). `Auto` leaves the
/// choice to the depiction, which picks the side the substituents are on.
///
/// A saved position this version does not know (one a newer version added) reads as `Auto`:
/// where the second line goes is only drawing, so the bond is still the double bond it was.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum DoublePosition {
    Left = 1,
    Center = 2,
    Right = 3,
    // Last, as `#[serde(other)]` must be: a name this version does not know reads as this.
    // The discriminants are written out so that each keeps the value it has with `Auto` first.
    #[default]
    #[serde(other)]
    Auto = 0,
}

impl DoublePosition {
    /// The same position for the bond read end→begin.
    pub fn reversed(self) -> Self {
        match self {
            DoublePosition::Left => DoublePosition::Right,
            DoublePosition::Right => DoublePosition::Left,
            other => other,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum BondOrder {
    Single,
    Double,
    Triple,
    Quadruple,
}

impl BondOrder {
    /// The click gesture's order cycle. Quadruple is reachable only by choosing it, so the
    /// cycle stays Single → Double → Triple, and a quadruple bond drops back to single.
    pub fn cycle(&self) -> Self {
        match self {
            BondOrder::Single => BondOrder::Double,
            BondOrder::Double => BondOrder::Triple,
            BondOrder::Triple | BondOrder::Quadruple => BondOrder::Single,
        }
    }

    /// What this bond contributes to each of its two atoms' valence.
    pub fn valence(&self) -> i16 {
        match self {
            BondOrder::Single => 1,
            BondOrder::Double => 2,
            BondOrder::Triple => 3,
            BondOrder::Quadruple => 4,
        }
    }

    pub fn mol2_type(&self) -> &'static str {
        match self {
            BondOrder::Single => "1",
            BondOrder::Double => "2",
            BondOrder::Triple => "3",
            // Tripos MOL2 has no quadruple bond type.
            BondOrder::Quadruple => "un",
        }
    }
}

/// Standard organic valence for implicit H calculation (the element's lowest
/// common valence: S counts hydrogens like H₂S, not like a sulfone).
///
/// `None` for anything with no standard valence — a custom label, a metal, a group name —
/// which is the signal that no hydrogen or over-valence conclusion may be drawn about it.
pub fn normal_valence(element: &str) -> Option<u8> {
    match element {
        "C" => Some(4),
        "N" => Some(3),
        "O" => Some(2),
        "S" => Some(2),
        "P" => Some(3),
        "F" | "Cl" | "Br" | "I" => Some(1),
        "B" => Some(3),
        "Si" => Some(4),
        "H" => Some(1),
        _ => None,
    }
}

/// Highest common valence: the threshold above which an atom is genuinely over-bonded.
///
/// Used by the over-valence warning and by [`Molecule::consume_excess_group_h`], so that
/// hypervalent-but-normal S(VI) and P(V) centers (sulfones, sulfonamides, sulfates,
/// phosphates) are neither flagged nor stripped of hydrogens.
pub fn max_valence(element: &str) -> Option<u8> {
    match element {
        "S" => Some(6),
        "P" => Some(5),
        other => normal_valence(other),
    }
}

/// Valence electrons of the neutral atom, for the elements [`normal_valence`] knows.
fn valence_electrons(element: &str) -> Option<i16> {
    match element {
        "H" => Some(1),
        "B" => Some(3),
        "C" | "Si" => Some(4),
        "N" | "P" => Some(5),
        "O" | "S" => Some(6),
        "F" | "Cl" | "Br" | "I" => Some(7),
        _ => None,
    }
}

/// The valence a charged atom fills with hydrogen: that of the element it is isoelectronic
/// with. `None` exactly where [`normal_valence`] is `None`.
///
/// With `e` = valence electrons − charge, the atom makes `min(e, 8 − e)` bonds (`min(e, 2 − e)`
/// for hydrogen). `valence + charge` agrees only for `e ≥ 4`: C⁺ is CH₃⁺ (3, not 5), B⁻ is
/// BH₄⁻ (4, not 2), while N⁺ is NH₄⁺ and O⁻ is HO⁻ either way. This matches ChemDraw, RDKit
/// and the OpenSMILES/MDL readers. Radicals and the expanded valences of S and P are left
/// out; the result is never negative.
pub(crate) fn charged_valence(element: &str, charge: i8) -> Option<i16> {
    let e = valence_electrons(element)? - charge as i16;
    let shell = if element == "H" { 2 } else { 8 };
    Some(e.min(shell - e).max(0))
}

/// The over-valence threshold of a charged atom: [`charged_valence`] plus whatever expanded
/// valence the element has on top of its lowest one ([`max_valence`] − [`normal_valence`]:
/// +4 for S, +2 for P, 0 for everything else).
///
/// The limit the warning ring and [`Molecule::consume_excess_group_h`] measure against, so it
/// moves with a charge exactly as the label's hydrogen count does (BF₄⁻ is not over-bonded).
pub(crate) fn charged_max_valence(element: &str, charge: i8) -> Option<i16> {
    let expanded = max_valence(element)? as i16 - normal_valence(element)? as i16;
    Some(charged_valence(element, charge)? + expanded)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Atom {
    pub id: u32,
    pub element: String,
    pub pos: [f32; 2],
    /// The atom's depth, in the units of [`pos`](Self::pos), for a structure turned in 3D
    /// (ChemDraw's "3D rotate"): the atom stands at `(pos[0], pos[1], z)` and is drawn at `pos`
    /// (a CDX node's `p` is the x and y of its `xyz`, kCDXProp_3DPosition). z grows into the
    /// page (x right, y down). `None` for an atom only ever drawn flat; [`Molecule::depths`]
    /// fills one in where needed. A 2D cleanup that lays the atom out anew drops it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub z: Option<f32>,
    pub charge: i8,
    /// A hydrogen that arrived as part of a group label (OH, NH₂, …) rather than being drawn on
    /// purpose: it is folded into its heavy neighbour's text instead of getting a vertex. A
    /// hydrogen the user placed is always drawn. Meaningless on anything but a hydrogen.
    #[serde(default)]
    pub group_h: bool,
    /// The colour of the atom's label (straight RGBA); `None` draws it in the style's colour.
    /// Independent of the colour of its bonds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<[u8; 4]>,
    /// The drop shadow of the structure this atom is in ([`Molecule::shadow_of`]): a structure
    /// casts the shadow of its lowest-id atom that has one.
    /// [`set_shadow`](crate::ChemStructEditor::set_shadow) gives it to every atom the structure
    /// has at that time. In CDX/CDXML it is an object tag on the fragment (`cdx_appearance`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shadow: Option<Shadow>,
    /// Bold, italic, font and size over the atom's whole label as drawn, hydrogens and charge
    /// included. Only the look, not the chemistry. Plain is the document's label font and
    /// size ([`StyleConfig::label_size`](crate::config::StyleConfig::label_size)); markup inside
    /// the label (the italic *t* of `//t//Bu`) applies on top.
    /// In CDX/CDXML these are the label text's style runs (face bits: bold 1, italic 2, on top
    /// of the formula face); read back from a face, font or size that covers the whole label.
    #[serde(default, skip_serializing_if = "LabelStyle::is_plain")]
    pub label_style: LabelStyle,
    /// The compound the atom is a label of ([`compound`]), by its id: it stands for that structure,
    /// and [`element`](Self::element) is its name, whatever that would read as by itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compound: Option<u32>,
}

/// The style of an atom's whole label ([`Atom::label_style`]). Every field defaults when
/// missing from a file.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct LabelStyle {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub bold: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub italic: bool,
    /// The font the label is set in; `None` is the document's label font. A part of the label
    /// whose markup names a font of its own (Symbol's Greek) keeps it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font: Option<crate::widget::fonts::FontName>,
    /// The size of the label in points, as a text's
    /// [`SpanStyle::size`](crate::widget::rich_text::SpanStyle::size): the document's label
    /// size counts as [`BASE_POINTS`](crate::widget::rich_text::BASE_POINTS) (10 pt), so 14 is
    /// 1.4 times as large. `None` is the document's label size.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<f32>,
}

impl LabelStyle {
    /// Neither bold nor italic, in the document's label font and size.
    pub fn is_plain(&self) -> bool {
        *self == Self::default()
    }

    /// How many times the document's label size the label is drawn at (1 with no size of its
    /// own): what anything that measures a label without laying it out scales by.
    pub fn scale(&self) -> f32 {
        self.size.map_or(1.0, |pt| pt / crate::widget::rich_text::BASE_POINTS)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Bond {
    pub id: u32,
    pub begin: u32,
    pub end: u32,
    pub order: BondOrder,
    #[serde(default)]
    pub stereo: BondStereo,
    /// Where a double bond's second line goes; meaningless on any other order.
    pub double_position: DoublePosition,
    /// The colour of the bond's lines and wedges (straight RGBA); `None` draws it in the
    /// style's colour.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<[u8; 4]>,
    /// The width of the bond's lines in points, ChemDraw's `LineWidth`; `None` draws them in
    /// the style's width, [`Bond::DEFAULT_WIDTH`] in a document. A wedge's wide end and a bold
    /// bond keep their own widths, as in ChemDraw.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<f32>,
    /// How the bond's lines are drawn: plain, rounded, outlined, or as a pen, brush, pencil or
    /// chalk would draw them ([`LineStyle`]). Only the look: the bond's order, stereo, colour
    /// and width are the same either way. Saved only when not plain, and in CDX and CDXML as an
    /// object tag on the bond (`cdx_appearance`), which ChemDraw keeps and draws as plain lines.
    #[serde(default, skip_serializing_if = "LineStyle::is_plain")]
    pub line_style: LineStyle,
    /// The values the line style is tuned by ([`LineParams`]): how much it wobbles, how large
    /// its grain is, …. Saved only when not the default, and in CDX and CDXML with the line
    /// style's tag.
    #[serde(default, skip_serializing_if = "LineParams::is_default")]
    pub line_params: LineParams,
    /// A broad translucent band of this colour (straight RGBA) under the bond's lines, as a
    /// marker highlights them; `None` for none. Saved in CDX and CDXML as an object tag on the
    /// bond (`cdx_appearance`), which ChemDraw keeps and does not draw.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub underlay: Option<[u8; 4]>,
}

pub use line_style::{LineParams, LineStyle, Param};

impl Bond {
    /// The line width, in points, that a bond with no [`width`](Self::width) of its own is
    /// drawn in: ChemDraw's (ACS) document style, which the default style draws in.
    pub const DEFAULT_WIDTH: f32 = 0.6;
    /// The narrowest and the widest line a bond is given ([`Self::width`]): ChemDraw's limits.
    pub const WIDTH_RANGE: std::ops::RangeInclusive<f32> = 0.1..=10.0;

    /// How many times as wide as the style's lines this bond's lines are drawn.
    pub fn line_scale(&self) -> f32 {
        self.width.map_or(1.0, |w| w / Self::DEFAULT_WIDTH)
    }

    /// What this bond takes of each of its two atoms' valence: its order's, except for a
    /// dative bond, which takes none (the donor gives a lone pair, the acceptor takes it into
    /// an empty orbital: an ammine ligand keeps its three hydrogens).
    pub fn valence(&self) -> i16 {
        if self.stereo == BondStereo::Dative { 0 } else { self.order.valence() }
    }
}

/// A drop shadow cast by one structure (a connected set of atoms, [`Molecule::structures`]):
/// its ring fills, bonds and atom labels (not the arrows and texts on the page), drawn behind
/// everything else. Each structure has its own, kept on its atoms ([`Atom::shadow`]).
///
/// Lengths are molecule units (a bond is 1.5, y grows downward), so the shadow keeps its
/// proportion to the drawing at any zoom and in the exported picture.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Shadow {
    /// Straight (un-premultiplied) RGBA; the alpha is the shadow's opacity.
    pub color: [u8; 4],
    /// How far the shadow is moved from what casts it.
    pub offset: [f32; 2],
    /// How soft its edge is: the blur radius (twice the standard deviation of the Gaussian
    /// blur); 0 is a hard-edged copy.
    pub blur: f32,
}

impl Default for Shadow {
    /// A soft grey shadow to the lower right.
    fn default() -> Self {
        Self { color: [0, 0, 0, 90], offset: [0.12, 0.12], blur: 0.1 }
    }
}

/// A colored fill painted inside a ring, *behind* the bond lines (ChemDraw's ring shading).
/// In CDX and CDXML it is a closed, filled curve that ChemDraw draws too (`cdx_appearance`).
///
/// The ring is stored as atom ids, not coordinates, so the fill follows the atoms as they move.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RingFill {
    /// Atom ids forming the ring, in cyclic (polygon) order.
    pub atoms: Vec<u32>,
    /// Straight (un-premultiplied) RGBA fill color.
    pub color: [u8; 4],
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(from = "MoleculeData", into = "MoleculeData")]
pub struct Molecule {
    pub name: String,
    pub atoms: Vec<Atom>,
    pub bonds: Vec<Bond>,
    /// Colored ring interiors (drawn behind bonds). Empty for a plain structure.
    pub ring_fills: Vec<RingFill>,
    /// Reaction arrows and text on the page beside the structures ([`page`]). Their ids come
    /// from the same allocator as atoms and bonds, so one id never names two things.
    pub objects: Vec<PageObject>,
    /// The frames that lay structures out in rows, columns and grids ([`layout`]); their ids come
    /// from the same allocator too. Shown by the editor alone, and in no picture.
    pub layouts: Vec<LayoutFrame>,
    /// What is placed over and under the arrows ([`on_arrow`]).
    pub(crate) on_arrows: Vec<OnArrow>,
    /// The structures that have a name, and what the labels among the atoms stand for ([`compound`]).
    pub(crate) compounds: Vec<Compound>,
    /// How many more there were in the file it was read from ([`names_left_out`](Self::names_left_out)). Not saved.
    pub(crate) names_left_out: usize,
    /// How many labels in texts of the file it was read from were not found again ([`labels_lost`](Self::labels_lost)).
    /// Not saved.
    pub(crate) labels_lost: usize,
    next_id: u32,
    /// The atoms a ring press drew and could not give a partner (phenalene's odd carbon), which
    /// the next ring may pair up ([`rekekulize`](Self::rekekulize)). Kept here so undo and redo
    /// carry it; not saved.
    pub(crate) press_leftovers: BTreeSet<u32>,
    /// What the ChemDraw document the atoms and bonds were read from says of them that the
    /// editor does not model (an isotope, a radical, enhanced stereo, query data, object
    /// tags), by atom and bond id, for writing it back ([`cdx_kept`]). Saved with the
    /// molecule, for the atoms and bonds it still has.
    pub(crate) chemdraw: cdx_kept::Kept,
    /// How the ChemDraw document it was read from draws it ([`cdx_look`]); `None` for a molecule
    /// that came from no such document.
    pub(crate) look: Option<cdx_look::Shared>,
    /// The symbols its ChemDraw document shows charges by ([`cdx_shape`]): drawn, not edited, and
    /// not saved with the molecule ([`take_shapes_of`](Self::take_shapes_of)).
    pub(crate) shapes: Option<cdx_shape::Shapes>,
}

/// What a saved [`Molecule`] holds: everything but the id allocator, which is re-derived on
/// load so a new atom or bond never reuses an id already in the file, and the record of what
/// presses left over.
#[derive(Serialize, Deserialize)]
struct MoleculeData {
    name: String,
    atoms: Vec<Atom>,
    bonds: Vec<Bond>,
    #[serde(default)]
    ring_fills: Vec<RingFill>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    objects: Vec<PageObject>,
    /// The shapes, each with its place among the objects: apart from those, so that a version
    /// that does not know them reads the rest.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    shapes: Vec<(usize, PageShape)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty", deserialize_with = "layout::read_layouts")]
    layouts: Vec<LayoutFrame>,
    #[serde(default, skip_serializing_if = "Vec::is_empty", deserialize_with = "on_arrow::read_on_arrows")]
    on_arrows: Vec<OnArrow>,
    #[serde(default, skip_serializing_if = "Vec::is_empty", deserialize_with = "compound::read_compounds")]
    compounds: Vec<Compound>,
    #[serde(default, skip_serializing_if = "cdx_kept::Kept::is_empty")]
    chemdraw: cdx_kept::Kept,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    look: Option<cdx_look::Look>,
}

impl From<MoleculeData> for Molecule {
    fn from(mut d: MoleculeData) -> Self {
        for (at, shape) in std::mem::take(&mut d.shapes) {
            d.objects.insert(at.min(d.objects.len()), PageObject::Shape(shape));
        }
        if d.compounds.is_empty() {
            // It has no labels: what looks like one was only typed, by a version that knew none.
            for object in &mut d.objects {
                if let PageObject::Text(t) = object
                    && crate::widget::rich_text::has_labels(&t.text)
                {
                    t.text = crate::widget::rich_text::without_labels(&t.text);
                }
            }
        }
        let max_id = d
            .atoms
            .iter()
            .map(|a| a.id)
            .chain(d.bonds.iter().map(|b| b.id))
            .chain(d.objects.iter().map(PageObject::id))
            .chain(d.layouts.iter().map(|f| f.id))
            .chain(d.compounds.iter().map(|c| c.id))
            .max();
        let mut mol = Self {
            layouts: d.layouts,
            on_arrows: d.on_arrows,
            compounds: d.compounds,
            names_left_out: 0,
            labels_lost: 0,
            chemdraw: kept_of(d.chemdraw, &d.atoms, &d.bonds),
            look: look_of(d.look, &d.atoms, &d.bonds).map(|l| cdx_look::Shared(std::sync::Arc::new(l))),
            name: d.name,
            atoms: d.atoms,
            bonds: d.bonds,
            ring_fills: d.ring_fills,
            objects: d.objects,
            next_id: max_id.map_or(1, |m| m + 1),
            press_leftovers: BTreeSet::new(),
            shapes: None,
        };
        mol.check_layouts();
        mol.check_on_arrows();
        mol.limit_compounds();
        mol.check_compounds();
        mol
    }
}

impl From<Molecule> for MoleculeData {
    fn from(mut m: Molecule) -> Self {
        m.check_layouts();
        m.check_on_arrows();
        m.check_compounds();
        let (mut objects, mut shapes) = (Vec::with_capacity(m.objects.len()), Vec::new());
        for (at, object) in m.objects.into_iter().enumerate() {
            match object {
                PageObject::Shape(shape) => shapes.push((at, shape)),
                object => objects.push(object),
            }
        }
        let chemdraw = kept_of(m.chemdraw, &m.atoms, &m.bonds);
        let look = look_of(m.look.map(|l| std::sync::Arc::unwrap_or_clone(l.0)), &m.atoms, &m.bonds);
        Self {
            layouts: m.layouts,
            on_arrows: m.on_arrows,
            compounds: m.compounds,
            name: m.name,
            atoms: m.atoms,
            bonds: m.bonds,
            ring_fills: m.ring_fills,
            objects,
            shapes,
            chemdraw,
            look,
        }
    }
}

/// What `kept` holds of `atoms` and `bonds`: a molecule saves and loads nothing kept for an
/// atom or bond it no longer has, whose id a new one could be given.
fn kept_of(mut kept: cdx_kept::Kept, atoms: &[Atom], bonds: &[Bond]) -> cdx_kept::Kept {
    kept.retain(&atoms.iter().map(|a| a.id).collect(), &bonds.iter().map(|b| b.id).collect());
    kept
}

/// [`kept_of`], for how the document drew them.
fn look_of(mut look: Option<cdx_look::Look>, atoms: &[Atom], bonds: &[Bond]) -> Option<cdx_look::Look> {
    if let Some(look) = &mut look {
        look.retain(&atoms.iter().map(|a| a.id).collect(), &bonds.iter().map(|b| b.id).collect());
    }
    look
}

impl Default for Molecule {
    fn default() -> Self {
        Self {
            name: "MOL".to_string(),
            atoms: Vec::new(),
            bonds: Vec::new(),
            ring_fills: Vec::new(),
            objects: Vec::new(),
            layouts: Vec::new(),
            on_arrows: Vec::new(),
            compounds: Vec::new(),
            names_left_out: 0,
            labels_lost: 0,
            next_id: 1,
            press_leftovers: BTreeSet::new(),
            chemdraw: cdx_kept::Kept::default(),
            look: None,
            shapes: None,
        }
    }
}

impl Molecule {
    fn alloc_id(&mut self) -> u32 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    pub fn add_atom(&mut self, element: String, pos: [f32; 2], charge: i8) -> u32 {
        let id = self.alloc_id();
        self.atoms.push(Atom {
            id,
            element,
            pos,
            z: None,
            charge,
            group_h: false,
            color: None,
            shadow: None,
            label_style: LabelStyle::default(),
            compound: None,
        });
        id
    }

    /// Add an atom that a fragment brings with it. A fragment's hydrogens belong to the group
    /// it draws (see [`Atom::group_h`]); everything else is an ordinary atom.
    pub(crate) fn add_fragment_atom(&mut self, element: String, pos: [f32; 2], charge: i8) -> u32 {
        let id = self.alloc_id();
        let group_h = element == "H";
        self.atoms.push(Atom {
            id,
            element,
            pos,
            z: None,
            charge,
            group_h,
            color: None,
            shadow: None,
            label_style: LabelStyle::default(),
            compound: None,
        });
        id
    }

    pub fn add_bond(&mut self, begin: u32, end: u32, order: BondOrder) -> u32 {
        if self.bond_between(begin, end).is_some() {
            return 0;
        }
        self.push_bond(begin, end, order, BondStereo::None)
    }

    /// Add a bond the caller knows is not there yet (a reader that tracks its own bonds, where
    /// [`add_bond`](Self::add_bond)'s search through every bond would make reading quadratic).
    pub(crate) fn push_bond(&mut self, begin: u32, end: u32, order: BondOrder, stereo: BondStereo) -> u32 {
        let id = self.alloc_id();
        self.bonds.push(Bond {
            id,
            begin,
            end,
            order,
            stereo,
            double_position: DoublePosition::Auto,
            color: None,
            width: None,
            line_style: LineStyle::Plain,
            line_params: LineParams::default(),
            underlay: None,
        });
        id
    }

    /// Add a reaction arrow from `tail` to `head`; returns its id.
    pub fn add_arrow(&mut self, tail: [f32; 2], head: [f32; 2], kind: ArrowKind) -> u32 {
        let id = self.alloc_id();
        self.objects.push(PageObject::Arrow(PageArrow {
            id,
            tail,
            head,
            kind,
            source: None,
            line: Default::default(),
        }));
        id
    }

    /// Add a left-aligned text whose first baseline starts at `pos`; returns its id.
    /// `text` is markup, one line per newline (see [`PageText`]).
    pub fn add_text(&mut self, pos: [f32; 2], text: impl Into<String>) -> u32 {
        let id = self.alloc_id();
        self.objects.push(PageObject::Text(PageText {
            id,
            pos,
            text: text.into(),
            align: TextAlign::Left,
            source: None,
            color: None,
        }));
        id
    }

    /// Add a page object as it is, giving it a fresh id (the one it carries is ignored).
    pub fn push_object(&mut self, mut object: PageObject) -> u32 {
        let id = self.alloc_id();
        object.set_id(id);
        self.objects.push(object);
        id
    }

    pub fn object_by_id(&self, id: u32) -> Option<&PageObject> {
        self.objects.iter().find(|o| o.id() == id)
    }

    pub fn object_by_id_mut(&mut self, id: u32) -> Option<&mut PageObject> {
        self.objects.iter_mut().find(|o| o.id() == id)
    }

    /// Remove the page object `id`; false when there is none.
    pub fn remove_object(&mut self, id: u32) -> bool {
        let before = self.objects.len();
        self.objects.retain(|o| o.id() != id);
        self.objects.len() != before
    }

    /// True when there is nothing to edit: no atoms and no page objects.
    pub fn is_blank(&self) -> bool {
        self.atoms.is_empty() && self.objects.is_empty()
    }

    /// True when a picture of it would be empty: it [`is_blank`](Self::is_blank) and its
    /// document shows no charge as a symbol.
    pub fn draws_nothing(&self) -> bool {
        self.is_blank() && self.shapes.is_none()
    }

    /// Have the page shapes of `read`, which was read from the document this molecule was kept
    /// beside in another form, in place of its own: for one kept by a version that did not know
    /// them, or a document whose shapes were edited since.
    pub fn take_shapes_of(&mut self, read: &Molecule) {
        self.take_charges_of(read);
        self.objects.retain(|o| o.as_shape().is_none());
        for shape in read.objects.iter().filter(|o| o.as_shape().is_some()) {
            self.push_object(shape.clone());
        }
        self.check_layouts();
        self.check_on_arrows();
    }

    /// Show the charges `read` shows as symbols ([`take_shapes_of`](Self::take_shapes_of)); the
    /// shapes stay.
    pub fn take_charges_of(&mut self, read: &Molecule) {
        self.shapes = read.shapes.clone();
    }

    /// The shapes on the page.
    pub fn page_shapes(&self) -> impl Iterator<Item = &PageShape> {
        self.objects.iter().filter_map(PageObject::as_shape)
    }

    /// What the shapes and the charges' symbols are drawn as, for the tests of reading them.
    #[cfg(test)]
    pub(crate) fn drawn_shapes(&self) -> Vec<cdx_shape::Drawn> {
        self.drawn_shapes_as(Default::default())
    }

    #[cfg(test)]
    pub(crate) fn drawn_shapes_as(&self, tlc: crate::config::TlcDesign) -> Vec<cdx_shape::Drawn> {
        let own = self.page_shapes().flat_map(|s| s.drawn_as(tlc));
        self.shapes.iter().flat_map(cdx_shape::Shapes::drawn).chain(own).cloned().collect()
    }

    pub fn remove_atom(&mut self, id: u32) {
        self.detach_curly_from_atom(id);
        self.atoms.retain(|a| a.id != id);
        self.bonds.retain(|b| b.begin != id && b.end != id);
        self.press_leftovers.remove(&id);
        self.drop_broken_ring_fills();
        self.drop_atom_from_brackets(id);
    }

    /// Take a deleted atom out of the brackets enclosing it; brackets left enclosing nothing
    /// go too.
    fn drop_atom_from_brackets(&mut self, id: u32) {
        if !self.objects.iter().any(|o| matches!(o, PageObject::Bracket(_))) {
            return;
        }
        self.objects.retain_mut(|o| match o {
            PageObject::Bracket(b) => {
                b.atoms.retain(|&a| a != id);
                !b.atoms.is_empty()
            }
            _ => true,
        });
    }

    /// Put brackets of `usage` around `atoms` (with the hydrogens folded into their labels);
    /// returns the new object's id, or `None` when none of the atoms exists.
    pub fn add_bracket(&mut self, atoms: &std::collections::HashSet<u32>, usage: BracketUsage) -> Option<u32> {
        let enclosed = bracket::atoms_for_selection(self, atoms);
        if enclosed.is_empty() {
            return None;
        }
        Some(self.push_object(PageObject::Bracket(Bracket::new(enclosed, usage))))
    }

    /// The brackets on the page.
    pub fn brackets(&self) -> impl Iterator<Item = &Bracket> {
        self.objects.iter().filter_map(PageObject::as_bracket)
    }

    pub fn remove_bond(&mut self, id: u32) {
        self.detach_curly_from_bond(id);
        if let Some(bond) = self.bond_by_id(id) {
            let (begin, end) = (bond.begin, bond.end);
            self.press_leftovers.remove(&begin);
            self.press_leftovers.remove(&end);
        }
        self.bonds.retain(|b| b.id != id);
        self.drop_broken_ring_fills();
    }

    /// Drop every ring fill whose cycle is no longer closed. A fill describes a ring only while
    /// all of its atoms exist and each consecutive pair (wrapping around) is still bonded;
    /// once an atom or a ring bond is deleted the polygon would shade an open chain.
    fn drop_broken_ring_fills(&mut self) {
        let mut fills = std::mem::take(&mut self.ring_fills);
        fills.retain(|rf| self.ring_is_closed(&rf.atoms));
        self.ring_fills = fills;
    }

    fn ring_is_closed(&self, cycle: &[u32]) -> bool {
        let n = cycle.len();
        cycle.iter().all(|&id| self.atom_by_id(id).is_some())
            && (0..n).all(|k| self.bond_between(cycle[k], cycle[(k + 1) % n]).is_some())
    }

    pub fn atom_by_id(&self, id: u32) -> Option<&Atom> {
        self.atoms.iter().find(|a| a.id == id)
    }

    /// How long the bonds of this drawing are meant to be: as its ChemDraw document says, or
    /// the editor's own length.
    pub fn bond_length(&self) -> f32 {
        let own = crate::widget::DEFAULT_BOND_LENGTH;
        // `DEFAULT_BOND_LENGTH` is 14.4 pt.
        self.look.as_ref().and_then(|l| l.bond_length).map_or(own, |pt| pt / 14.4 * own)
    }

    /// Put atoms (by id) where a clean-up laid them out: flat anew, so a depth they had
    /// ([`Atom::z`]) goes. An id not here any more is ignored.
    pub(crate) fn lay_out_flat(&mut self, positions: Vec<(u32, [f32; 2])>) {
        let positions: std::collections::HashMap<u32, [f32; 2]> = positions.into_iter().collect();
        for atom in &mut self.atoms {
            if let Some(&pos) = positions.get(&atom.id) {
                atom.pos = pos;
                atom.z = None;
            }
        }
    }

    pub fn atom_by_id_mut(&mut self, id: u32) -> Option<&mut Atom> {
        self.atoms.iter_mut().find(|a| a.id == id)
    }

    pub fn bond_by_id(&self, id: u32) -> Option<&Bond> {
        self.bonds.iter().find(|b| b.id == id)
    }

    pub fn bond_by_id_mut(&mut self, id: u32) -> Option<&mut Bond> {
        self.bonds.iter_mut().find(|b| b.id == id)
    }

    pub fn bonds_for_atom(&self, atom_id: u32) -> Vec<&Bond> {
        self.bonds.iter().filter(|b| b.begin == atom_id || b.end == atom_id).collect()
    }

    pub fn bond_between(&self, a: u32, b: u32) -> Option<&Bond> {
        self.bonds.iter().find(|bond| (bond.begin == a && bond.end == b) || (bond.begin == b && bond.end == a))
    }

    /// Find the closest atom within `radius` (molecular units) of `pos`.
    /// Used to snap new atoms onto existing ones instead of creating duplicates.
    pub fn find_atom_near(&self, pos: [f32; 2], radius: f32) -> Option<u32> {
        let r2 = radius * radius;
        self.atoms
            .iter()
            .filter(|a| {
                let dx = a.pos[0] - pos[0];
                let dy = a.pos[1] - pos[1];
                dx * dx + dy * dy < r2
            })
            .min_by(|a, b| {
                let da = (a.pos[0] - pos[0]).powi(2) + (a.pos[1] - pos[1]).powi(2);
                let db = (b.pos[0] - pos[0]).powi(2) + (b.pos[1] - pos[1]).powi(2);
                da.partial_cmp(&db).unwrap()
            })
            .map(|a| a.id)
    }

    pub fn neighbor_atom_ids(&self, atom_id: u32) -> Vec<u32> {
        self.bonds_for_atom(atom_id).iter().map(|b| if b.begin == atom_id { b.end } else { b.begin }).collect()
    }

    /// The connected structures, each as its sorted atom ids, in the order of their first atom
    /// (what a shadow, a reaction table's column or a cleanup takes as one structure).
    pub fn structures(&self) -> Vec<Vec<u32>> {
        reaction_table::structures(self)
    }

    /// The drop shadow each structure casts, with the structure's sorted atom ids: the shadow of
    /// its lowest-id atom that has one ([`Atom::shadow`]). Structures that cast none are left
    /// out.
    pub fn structure_shadows(&self) -> Vec<(Vec<u32>, Shadow)> {
        let shadow_of: std::collections::HashMap<u32, Shadow> =
            self.atoms.iter().filter_map(|a| Some((a.id, a.shadow?))).collect();
        if shadow_of.is_empty() {
            return Vec::new();
        }
        self.structures()
            .into_iter()
            .filter_map(|atoms| {
                let shadow = atoms.iter().find_map(|id| shadow_of.get(id).copied())?;
                Some((atoms, shadow))
            })
            .collect()
    }

    /// The drop shadow the structure holding `atom_id` casts ([`structure_shadows`](Self::structure_shadows)).
    pub fn shadow_of(&self, atom_id: u32) -> Option<Shadow> {
        let mut atoms = self.connected_atoms(atom_id);
        atoms.sort_unstable();
        atoms.iter().find_map(|&id| self.atom_by_id(id)?.shadow)
    }

    /// All atom ids in the same connected molecule as `start` (graph traversal over bonds,
    /// includes `start`).
    pub fn connected_atoms(&self, start: u32) -> Vec<u32> {
        if self.atom_by_id(start).is_none() {
            return vec![];
        }
        let mut seen = std::collections::HashSet::from([start]);
        let mut queue = vec![start];
        while let Some(id) = queue.pop() {
            for n in self.neighbor_atom_ids(id) {
                if seen.insert(n) {
                    queue.push(n);
                }
            }
        }
        seen.into_iter().collect()
    }

    /// Total bond order carried by `atom_id`.
    pub fn bond_order_sum(&self, atom_id: u32) -> i16 {
        self.bonds_for_atom(atom_id).iter().map(|b| b.valence()).sum()
    }

    // ─── Rings ────────────────────────────────────────────────────────────────

    /// Shortest path (inclusive vertex list `[src, …, dst]`) over the bond graph, never
    /// traversing the single undirected edge `forbid`. `None` if `dst` is unreachable.
    fn shortest_path(&self, src: u32, dst: u32, forbid: (u32, u32)) -> Option<Vec<u32>> {
        use std::collections::VecDeque;
        let mut prev: std::collections::HashMap<u32, u32> = std::collections::HashMap::new();
        let mut visited: std::collections::HashSet<u32> = std::collections::HashSet::from([src]);
        let mut queue: VecDeque<u32> = VecDeque::from([src]);
        while let Some(u) = queue.pop_front() {
            if u == dst {
                let mut path = vec![dst];
                let mut cur = dst;
                while cur != src {
                    cur = prev[&cur];
                    path.push(cur);
                }
                path.reverse();
                return Some(path);
            }
            for n in self.neighbor_atom_ids(u) {
                let is_forbidden = (u == forbid.0 && n == forbid.1) || (u == forbid.1 && n == forbid.0);
                if is_forbidden {
                    continue;
                }
                if visited.insert(n) {
                    prev.insert(n, u);
                    queue.push_back(n);
                }
            }
        }
        None
    }

    /// The smallest ring (cycle) that passes through `atom_id`, as its atom ids in cyclic
    /// order, or `None` when the atom is on no ring. Found by, for each neighbour `n`, taking
    /// the shortest path from `n` back to the atom that does *not* reuse the direct `atom—n`
    /// bond: that path plus the atom closes a cycle, and the shortest such cycle is the ring.
    pub fn smallest_ring_containing(&self, atom_id: u32) -> Option<Vec<u32>> {
        self.atom_by_id(atom_id)?;
        let mut best: Option<Vec<u32>> = None;
        for n in self.neighbor_atom_ids(atom_id) {
            if let Some(path) = self.shortest_path(n, atom_id, (atom_id, n)) {
                // path = [n, …, atom_id]; ring = [atom_id, n, …] (drop the trailing atom_id).
                if path.len() >= 3 {
                    let mut ring = Vec::with_capacity(path.len());
                    ring.push(atom_id);
                    ring.extend_from_slice(&path[..path.len() - 1]);
                    if best.as_ref().is_none_or(|b| ring.len() < b.len()) {
                        best = Some(ring);
                    }
                }
            }
        }
        best
    }

    /// Shortest path like [`shortest_path`](Self::shortest_path), but confined to the vertex
    /// set `allowed`: BFS never steps onto an atom outside it. Both `src` and `dst` are assumed
    /// to be in `allowed`.
    fn shortest_path_within(
        &self,
        src: u32,
        dst: u32,
        forbid: (u32, u32),
        allowed: &std::collections::HashSet<u32>,
    ) -> Option<Vec<u32>> {
        use std::collections::VecDeque;
        let mut prev: std::collections::HashMap<u32, u32> = std::collections::HashMap::new();
        let mut visited: std::collections::HashSet<u32> = std::collections::HashSet::from([src]);
        let mut queue: VecDeque<u32> = VecDeque::from([src]);
        while let Some(u) = queue.pop_front() {
            if u == dst {
                let mut path = vec![dst];
                let mut cur = dst;
                while cur != src {
                    cur = prev[&cur];
                    path.push(cur);
                }
                path.reverse();
                return Some(path);
            }
            for n in self.neighbor_atom_ids(u) {
                if !allowed.contains(&n) {
                    continue;
                }
                let is_forbidden = (u == forbid.0 && n == forbid.1) || (u == forbid.1 && n == forbid.0);
                if is_forbidden {
                    continue;
                }
                if visited.insert(n) {
                    prev.insert(n, u);
                    queue.push_back(n);
                }
            }
        }
        None
    }

    /// The rings a *selection* of atoms means, each in cyclic (polygon) order; empty if the
    /// selected atoms enclose no ring.
    ///
    /// The search is confined to `atoms`, so on a fused system the selection decides which ring
    /// is meant. Every ring it encloses is returned: the smallest ring through each bond inside
    /// the selection, deduplicated by atom set. Seeding per bond keeps rings whose atoms are all
    /// shared (triphenylene's centre) and never yields an envelope around a fused system.
    /// Ordered by smallest atom id.
    pub fn rings_from_atoms(&self, atoms: &[u32]) -> Vec<Vec<u32>> {
        let allowed: std::collections::HashSet<u32> = atoms.iter().copied().collect();
        if allowed.len() < 3 {
            return Vec::new();
        }
        let mut seeds: Vec<u32> = allowed.iter().copied().collect();
        seeds.sort_unstable();
        let mut seen: std::collections::HashSet<Vec<u32>> = std::collections::HashSet::new();
        let mut rings: Vec<Vec<u32>> = Vec::new();
        for &u in &seeds {
            for n in self.neighbor_atom_ids(u) {
                if n <= u || !allowed.contains(&n) {
                    continue;
                }
                // path = [n, …, u] avoiding the direct u—n bond; ring = [u, n, …].
                let Some(path) = self.shortest_path_within(n, u, (u, n), &allowed) else {
                    continue;
                };
                if path.len() < 3 {
                    continue;
                }
                let mut ring = Vec::with_capacity(path.len());
                ring.push(u);
                ring.extend_from_slice(&path[..path.len() - 1]);
                let mut key = ring.clone();
                key.sort_unstable();
                if seen.insert(key) {
                    rings.push(ring);
                }
            }
        }
        rings.sort_by_key(|r| r.iter().copied().min());
        rings
    }

    /// Add (or replace) a ring fill on the given cyclic atom-id list with `color` (straight
    /// RGBA). An existing fill covering the same set of atoms is replaced, so re-filling a ring
    /// recolors it rather than stacking translucent layers.
    pub fn set_ring_fill(&mut self, atoms: Vec<u32>, color: [u8; 4]) {
        let key = {
            let mut s = atoms.clone();
            s.sort_unstable();
            s
        };
        self.ring_fills.retain(|rf| {
            let mut s = rf.atoms.clone();
            s.sort_unstable();
            s != key
        });
        self.ring_fills.push(RingFill { atoms, color });
    }

    /// Remove any ring fill whose cycle contains `atom_id`. Returns true if one was removed.
    pub fn clear_ring_fill_containing(&mut self, atom_id: u32) -> bool {
        let before = self.ring_fills.len();
        self.ring_fills.retain(|rf| !rf.atoms.contains(&atom_id));
        self.ring_fills.len() != before
    }

    /// Drop the group hydrogens that `atom_id` no longer has room for, and only those.
    ///
    /// A group hydrogen ([`Atom::group_h`]) stands for a label's spare valence, so when a bond
    /// uses that valence up the hydrogen goes (Ph–N=N–Ph, not two pentavalent nitrogens).
    /// **Call this from editing paths only**: import and layout build graphs through
    /// [`add_bond`](Self::add_bond) and must not lose hydrogens.
    ///
    /// Only terminal group hydrogens are taken (one placed by hand stays and is flagged), and
    /// only the excess over `charged_max_valence`, the warning ring's threshold (the lower
    /// [`normal_valence`] would strip every sulfoxide's S). Highest id first, matching
    /// [`is_folded_h`](crate::molecule::depict::is_folded_h), which folds the lowest ids.
    ///
    /// Returns the ids removed.
    pub fn consume_excess_group_h(&mut self, atom_id: u32) -> Vec<u32> {
        let removed = self.excess_group_h(atom_id, 0);
        for &h in &removed {
            self.remove_atom(h);
        }
        removed
    }

    /// Make room on `atom_id` for one more single bond: drop the group hydrogens that bond
    /// would leave no room for, as [`consume_excess_group_h`](Self::consume_excess_group_h)
    /// would once it is there. Done *before* the bond is drawn, the place a hydrogen held is
    /// free for it: the H of an N–H stands exactly where the next bond out of the N belongs.
    ///
    /// Returns the ids removed.
    pub fn make_room_for_bond(&mut self, atom_id: u32) -> Vec<u32> {
        let removed = self.excess_group_h(atom_id, 1);
        for &h in &removed {
            self.remove_atom(h);
        }
        removed
    }

    /// The group hydrogens [`consume_excess_group_h`](Self::consume_excess_group_h) takes off
    /// `atom_id` once its bonds carry `added` more valence than now, in the order it takes them.
    fn excess_group_h(&self, atom_id: u32, added: i16) -> Vec<u32> {
        let Some(atom) = self.atom_by_id(atom_id) else { return Vec::new() };
        let Some(limit) = charged_max_valence(&atom.element, atom.charge) else { return Vec::new() };
        let mut sum = self.bond_order_sum(atom_id) + added;
        if sum <= limit {
            return Vec::new();
        }

        let mut candidates: Vec<(u32, i16)> = self
            .bonds_for_atom(atom_id)
            .iter()
            .map(|b| (if b.begin == atom_id { b.end } else { b.begin }, b.valence()))
            .filter(|&(other, _)| {
                self.atom_by_id(other).is_some_and(|a| a.element == "H" && a.group_h)
                    && self.bonds_for_atom(other).len() == 1
            })
            .collect();
        candidates.sort_by_key(|&(h, _)| std::cmp::Reverse(h));

        let mut excess = Vec::new();
        for (h, contribution) in candidates {
            if sum <= limit {
                break;
            }
            sum -= contribution;
            excess.push(h);
        }
        excess
    }

    /// Snap radius for merging overlapping atoms (molecular units).
    pub const SNAP_RADIUS: f32 = 0.4;

    /// Where every fragment atom would land if the fragment were inserted at `attach_to` with
    /// this `angle`/`flip` — the same transform [`insert_fragment`](Self::insert_fragment) uses,
    /// exposed so a caller can inspect a placement *before* committing to it.
    ///
    /// The entry at `frag.attach_idx` is the attach atom's own position. Returns an empty vec
    /// when there is nothing to place (missing atom, or a fragment of fewer than two atoms —
    /// `insert_fragment` declines those too, so the two agree by construction).
    pub fn fragment_placement(
        &self,
        frag: &fragment::Fragment,
        attach_to: u32,
        angle: f32,
        flip: bool,
    ) -> Vec<[f32; 2]> {
        let Some(base_pos) = self.atom_by_id(attach_to).map(|a| a.pos) else {
            return Vec::new();
        };
        if frag.atoms.len() < 2 {
            return Vec::new();
        }
        let next_idx = (frag.attach_idx + 1) % frag.atoms.len();
        let attach_raw = frag.atoms[frag.attach_idx].pos;
        let next_raw = frag.atoms[next_idx].pos;
        let raw_angle = (next_raw[1] - attach_raw[1]).atan2(next_raw[0] - attach_raw[0]);

        // Canonicalize: rotate by -raw_angle, then optionally flip y, then rotate by angle.
        let (sin_neg, cos_neg) = (-raw_angle).sin_cos();
        let (sin_a, cos_a) = angle.sin_cos();

        frag.atoms
            .iter()
            .map(|fa| {
                let dx = fa.pos[0] - attach_raw[0];
                let dy = fa.pos[1] - attach_raw[1];
                // Step 1: canonicalize (rotate so raw_angle → 0)
                let dx_c = dx * cos_neg - dy * sin_neg;
                let dy_c = (dx * sin_neg + dy * cos_neg) * if flip { -1.0 } else { 1.0 };
                // Step 2: rotate to target angle
                let rx = dx_c * cos_a - dy_c * sin_a;
                let ry = dx_c * sin_a + dy_c * cos_a;
                [base_pos[0] + rx, base_pos[1] + ry]
            })
            .collect()
    }

    /// How many atoms the fragment would *lose* to `insert_fragment`'s snap at this placement.
    ///
    /// A ring vertex of the fragment landing on an existing atom is ring fusion, not a loss.
    /// A branch atom landing on one is: the branch is re-rooted onto the neighbour, or a
    /// terminal atom is dropped.
    /// [`best_fragment_placement`](crate::ChemStructEditor::best_fragment_placement) rotates the
    /// placement until this count is zero.
    pub fn fragment_atoms_lost_to_snap(
        &self,
        frag: &fragment::Fragment,
        attach_to: u32,
        angle: f32,
        flip: bool,
    ) -> usize {
        let on_ring = fragment::ring_membership(frag);
        self.fragment_placement(frag, attach_to, angle, flip)
            .into_iter()
            .enumerate()
            .filter(|&(i, pos)| {
                i != frag.attach_idx && !on_ring[i] && self.find_atom_near(pos, Self::SNAP_RADIUS).is_some()
            })
            .count()
    }

    /// Fuse a Fragment onto an existing atom.
    /// `attach_to` becomes `fragment.atoms[attach_idx]`.
    /// `angle` = direction (radians) from attach_to toward the next atom.
    /// `flip`  = mirror the fragment across the attach→next axis.
    /// Returns IDs of all newly created atoms.
    pub fn insert_fragment(&mut self, frag: &fragment::Fragment, attach_to: u32, angle: f32, flip: bool) -> Vec<u32> {
        self.put_in_fragment(frag, attach_to, angle, flip, true)
    }

    /// [`insert_fragment`](Self::insert_fragment) that fuses nothing: every atom of the fragment is a new one,
    /// also where one is drawn already. For what a label stands for, which is a structure of its own.
    pub(crate) fn insert_fragment_apart(
        &mut self,
        frag: &fragment::Fragment,
        attach_to: u32,
        angle: f32,
        flip: bool,
    ) -> Vec<u32> {
        self.put_in_fragment(frag, attach_to, angle, flip, false)
    }

    fn put_in_fragment(
        &mut self,
        frag: &fragment::Fragment,
        attach_to: u32,
        angle: f32,
        flip: bool,
        fuse: bool,
    ) -> Vec<u32> {
        let positions = self.fragment_placement(frag, attach_to, angle, flip);
        if positions.is_empty() {
            return vec![];
        }

        let mut id_map: Vec<Option<u32>> = vec![None; frag.atoms.len()];
        id_map[frag.attach_idx] = Some(attach_to);

        let mut new_ids: Vec<u32> = Vec::new();
        for (i, fa) in frag.atoms.iter().enumerate() {
            if i == frag.attach_idx {
                continue;
            }
            let new_pos = positions[i];
            // Snap: if an existing atom is within SNAP_RADIUS, reuse it instead of creating a duplicate
            let drawn = if fuse { self.find_atom_near(new_pos, Self::SNAP_RADIUS) } else { None };
            let new_id = if let Some(existing) = drawn {
                existing
            } else {
                self.add_fragment_atom(fa.element.to_string(), new_pos, fa.charge)
            };
            id_map[i] = Some(new_id);
            if !new_ids.contains(&new_id) {
                new_ids.push(new_id);
            }
        }

        for fb in &frag.bonds {
            if let (Some(a), Some(b)) = (id_map[fb.begin], id_map[fb.end]) {
                self.add_bond(a, b, fb.order.clone());
            }
        }

        new_ids
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An unknown saved double-bond position reads as `Auto`; known ones read as themselves.
    #[test]
    fn a_double_position_this_version_does_not_know_reads_auto() {
        let mut m = Molecule::default();
        let a = m.add_atom("C".into(), [0.0, 0.0], 0);
        let b = m.add_atom("C".into(), [1.5, 0.0], 0);
        let id = m.add_bond(a, b, BondOrder::Double);
        m.bond_by_id_mut(id).unwrap().double_position = DoublePosition::Left;
        let saved = serde_json::to_string(&m).unwrap();
        assert!(saved.contains(r#""double_position":"Left""#), "{saved}");
        let back: Molecule = serde_json::from_str(&saved.replace(r#""Left""#, r#""Both""#)).unwrap();
        let bond = back.bond_by_id(id).unwrap();
        assert_eq!((bond.order.clone(), bond.double_position), (BondOrder::Double, DoublePosition::Auto));
        for position in [DoublePosition::Auto, DoublePosition::Left, DoublePosition::Center, DoublePosition::Right] {
            let saved = serde_json::to_string(&position).unwrap();
            assert_eq!(serde_json::from_str::<DoublePosition>(&saved).unwrap(), position);
        }
    }

    #[test]
    fn connected_atoms_finds_one_molecule() {
        let mut m = Molecule::default();
        // Molecule A: a–b–c
        let a = m.add_atom("C".to_string(), [0.0, 0.0], 0);
        let b = m.add_atom("C".to_string(), [1.0, 0.0], 0);
        let c = m.add_atom("O".to_string(), [2.0, 0.0], 0);
        m.add_bond(a, b, BondOrder::Single);
        m.add_bond(b, c, BondOrder::Single);
        // Molecule B: a separate, unbonded atom
        let d = m.add_atom("N".to_string(), [5.0, 0.0], 0);

        let mut got = m.connected_atoms(b);
        got.sort();
        let mut want = vec![a, b, c];
        want.sort();
        assert_eq!(got, want, "reaches the whole A component from any of its atoms");
        assert_eq!(m.connected_atoms(d), vec![d], "isolated atom is its own molecule");
    }

    /// The valence a charged atom fills with hydrogen, including doubly charged and hydrogen
    /// ions.
    #[test]
    fn charged_valence_follows_the_isoelectronic_element() {
        for (el, charge, want) in [
            ("C", 0, Some(4)),
            ("C", 1, Some(3)),
            ("C", -1, Some(3)),
            ("C", 2, Some(2)),
            ("N", 0, Some(3)),
            ("N", 1, Some(4)),
            ("N", -1, Some(2)),
            ("N", 2, Some(3)),
            ("O", 0, Some(2)),
            ("O", 1, Some(3)),
            ("O", -1, Some(1)),
            ("O", 2, Some(4)),
            ("B", 0, Some(3)),
            ("B", -1, Some(4)),
            ("B", 1, Some(2)),
            ("F", 0, Some(1)),
            ("F", -1, Some(0)),
            ("Cl", 1, Some(2)),
            ("H", 0, Some(1)),
            ("H", 1, Some(0)),
            ("H", -1, Some(0)),
            ("Si", -1, Some(3)),
            ("S", -1, Some(1)),
            ("P", 1, Some(4)),
            ("Fe", 2, None),
            ("Xx", 0, None),
        ] {
            assert_eq!(charged_valence(el, charge), want, "{el} with charge {charge:+}");
        }
        // Neutral, the table agrees with `normal_valence` element for element.
        for el in ["C", "N", "O", "S", "P", "F", "Cl", "Br", "I", "B", "Si", "H"] {
            assert_eq!(
                charged_valence(el, 0),
                normal_valence(el).map(i16::from),
                "{el}: the electron table disagrees with normal_valence",
            );
        }
    }

    /// The over-valence threshold moves with a charge as the hydrogen count does, on top of the
    /// expanded valence of S and P; it is `max_valence + charge` only where `e ≥ 4`.
    #[test]
    fn charged_max_valence_moves_with_the_label() {
        for el in ["C", "N", "O", "S", "P", "F", "Cl", "Br", "I", "B", "Si", "H"] {
            assert_eq!(charged_max_valence(el, 0), max_valence(el).map(i16::from), "{el}");
        }
        for (el, charge) in [
            ("N", 1),
            ("N", -1),
            ("O", 1),
            ("O", -1),
            ("C", -1),
            ("S", 1),
            ("S", -1),
            ("S", 2),
            ("P", 1),
            ("P", -1),
            ("Cl", 1),
            ("Br", -1),
            ("Si", -1),
        ] {
            assert_eq!(
                charged_max_valence(el, charge),
                max_valence(el).map(|v| v as i16 + charge as i16),
                "{el}{charge:+} keeps the old threshold",
            );
        }
        for (el, charge, want) in
            [("C", 1, 3), ("Si", 1, 3), ("C", 2, 2), ("N", 2, 3), ("B", -1, 4), ("B", 1, 2), ("H", 1, 0)]
        {
            assert_eq!(charged_max_valence(el, charge), Some(want), "{el}{charge:+}");
        }
        assert_eq!(charged_max_valence("Fe", 2), None);
    }

    /// A heavy atom carrying `n` group hydrogens, plus one heavy neighbour to bond onto.
    fn with_group_h(element: &str, n: usize) -> (Molecule, u32, u32, Vec<u32>) {
        let mut m = Molecule::default();
        let c = m.add_atom("C".to_string(), [0.0, 0.0], 0);
        let x = m.add_atom(element.to_string(), [1.5, 0.0], 0);
        m.add_bond(c, x, BondOrder::Single);
        let hs = (0..n)
            .map(|i| {
                let h = m.add_fragment_atom("H".to_string(), [3.0, i as f32], 0);
                m.add_bond(x, h, BondOrder::Single);
                h
            })
            .collect();
        (m, c, x, hs)
    }

    /// Nothing is consumed while the atom still has room, and exactly the excess goes when it
    /// runs out.
    #[test]
    fn only_the_excess_group_hydrogens_are_consumed() {
        // N with two group hydrogens and one heavy bond: full, but not over.
        let (mut m, _c, n, hs) = with_group_h("N", 2);
        assert!(m.consume_excess_group_h(n).is_empty(), "a full valence is not an excess");
        assert_eq!(m.atoms.len(), 4);

        // A second heavy neighbour takes one of the three: exactly one hydrogen goes.
        let c2 = m.add_atom("C".to_string(), [1.5, 1.5], 0);
        m.add_bond(n, c2, BondOrder::Single);
        assert_eq!(
            m.consume_excess_group_h(n),
            vec![hs[1]],
            "the excess is one hydrogen, and it is the most recently added",
        );
        assert!(m.atom_by_id(hs[0]).is_some(), "the other hydrogen is still needed");
        assert_eq!(m.bond_order_sum(n), 3, "and the nitrogen is back at its valence");

        // Raising that bond to a double takes the last one too.
        let bid = m.bond_between(n, c2).expect("the bond exists").id;
        m.bond_by_id_mut(bid).expect("the bond exists").order = BondOrder::Double;
        assert_eq!(m.consume_excess_group_h(n), vec![hs[0]]);
        assert_eq!(m.bond_order_sum(n), 3);
    }

    /// A hydrogen the user drew is an atom, not a label decoration: it is never taken, and the
    /// over-valence it causes is the correct, visible answer.
    #[test]
    fn a_hand_placed_hydrogen_is_never_consumed() {
        let mut m = Molecule::default();
        let c = m.add_atom("C".to_string(), [0.0, 0.0], 0);
        let n = m.add_atom("N".to_string(), [1.5, 0.0], 0);
        m.add_bond(c, n, BondOrder::Single);
        let explicit = m.add_atom("H".to_string(), [3.0, 0.0], 0);
        m.add_bond(n, explicit, BondOrder::Single);
        let c2 = m.add_atom("C".to_string(), [1.5, 1.5], 0);
        m.add_bond(n, c2, BondOrder::Double);

        assert!(m.consume_excess_group_h(n).is_empty(), "nothing here is a group's hydrogen");
        assert!(m.atom_by_id(explicit).is_some());
        assert_eq!(m.bond_order_sum(n), 4, "the nitrogen stays over-valence, visibly so");
    }

    /// The threshold is the element's *highest* common valence, the same one the warning ring
    /// uses. Sulfur is where the two differ: an S–H on a sulfoxide sulfur is ordinary chemistry
    /// and must survive, and only the seventh bond-order takes it.
    #[test]
    fn sulfur_is_measured_against_its_hypervalent_limit() {
        let (mut m, _c, s, hs) = with_group_h("S", 1);
        for (i, order) in [BondOrder::Double, BondOrder::Double].into_iter().enumerate() {
            let o = m.add_atom("O".to_string(), [1.5, -(i as f32) - 1.0], 0);
            m.add_bond(s, o, order);
            assert!(m.consume_excess_group_h(s).is_empty(), "S(IV)/S(VI) is not over-valence, so its hydrogen stays",);
        }
        assert_eq!(m.bond_order_sum(s), 6);

        let c2 = m.add_atom("C".to_string(), [3.0, -3.0], 0);
        m.add_bond(s, c2, BondOrder::Single);
        assert_eq!(m.consume_excess_group_h(s), vec![hs[0]], "the seventh bond-order takes it");
    }

    /// Only *terminal* group hydrogens are candidates, so consuming one can never split the
    /// molecule in two — a bridging hydrogen is left alone however over-valent its neighbour is.
    #[test]
    fn a_bridging_group_hydrogen_is_left_alone() {
        let mut m = Molecule::default();
        let o = m.add_atom("O".to_string(), [0.0, 0.0], 0);
        let h = m.add_fragment_atom("H".to_string(), [1.5, 0.0], 0);
        let far = m.add_atom("C".to_string(), [3.0, 0.0], 0);
        let c1 = m.add_atom("C".to_string(), [0.0, 1.5], 0);
        let c2 = m.add_atom("C".to_string(), [0.0, -1.5], 0);
        for (a, b) in [(o, h), (h, far), (o, c1), (o, c2)] {
            m.add_bond(a, b, BondOrder::Single);
        }
        assert!(m.consume_excess_group_h(o).is_empty(), "removing it would disconnect `far`");
        assert_eq!(m.atoms.len(), 5);
    }

    /// Unknown elements have no valence to exceed, so nothing is ever taken from them.
    #[test]
    fn an_element_with_no_standard_valence_keeps_its_hydrogens() {
        let (mut m, _c, x, _hs) = with_group_h("Zz", 3);
        assert!(m.consume_excess_group_h(x).is_empty());
        assert!(m.consume_excess_group_h(9999).is_empty(), "and a missing atom is not a panic");
    }

    /// A ring of `n` carbons, returned with the atom ids in order.
    fn carbon_ring(n: usize) -> (Molecule, Vec<u32>) {
        let mut m = Molecule::default();
        let ids: Vec<u32> = (0..n)
            .map(|k| {
                let a = (k as f32) * std::f32::consts::TAU / n as f32;
                m.add_atom("C".to_string(), [a.cos(), a.sin()], 0)
            })
            .collect();
        for k in 0..n {
            m.add_bond(ids[k], ids[(k + 1) % n], BondOrder::Single);
        }
        (m, ids)
    }

    #[test]
    fn smallest_ring_finds_the_cycle_through_an_atom() {
        let (m, ids) = carbon_ring(6);
        let ring = m.smallest_ring_containing(ids[0]).expect("benzene atom is on a ring");
        assert_eq!(ring.len(), 6, "the six-membered ring");
        assert_eq!(ring[0], ids[0], "the queried atom leads the cycle");
        // Every ring atom appears exactly once, and they are all the ring's atoms.
        let mut got = ring.clone();
        got.sort_unstable();
        let mut want = ids.clone();
        want.sort_unstable();
        assert_eq!(got, want);
    }

    #[test]
    fn smallest_ring_prefers_the_smaller_of_fused_rings() {
        // A cyclohexane fused to a cyclopropane sharing an edge (ids[0]-ids[1]).
        let (mut m, ids) = carbon_ring(6);
        let bridge = m.add_atom("C".to_string(), [2.0, 0.0], 0);
        m.add_bond(ids[0], bridge, BondOrder::Single);
        m.add_bond(ids[1], bridge, BondOrder::Single);
        let ring = m.smallest_ring_containing(ids[0]).unwrap();
        assert_eq!(ring.len(), 3, "the 3-membered ring is smaller than the 6-membered one");
        assert!(ring.contains(&bridge) && ring.contains(&ids[1]));
    }

    #[test]
    fn a_chain_atom_is_on_no_ring() {
        let mut m = Molecule::default();
        let a = m.add_atom("C".to_string(), [0.0, 0.0], 0);
        let b = m.add_atom("C".to_string(), [1.0, 0.0], 0);
        m.add_bond(a, b, BondOrder::Single);
        assert!(m.smallest_ring_containing(a).is_none());
    }

    #[test]
    fn ring_fill_is_set_replaced_and_pruned() {
        let (mut m, ids) = carbon_ring(6);
        let ring = m.smallest_ring_containing(ids[0]).unwrap();
        m.set_ring_fill(ring.clone(), [1, 2, 3, 4]);
        assert_eq!(m.ring_fills.len(), 1);

        // Re-filling the same ring (any rotation) replaces rather than stacks.
        let mut rotated = ring.clone();
        rotated.rotate_left(2);
        m.set_ring_fill(rotated, [9, 9, 9, 255]);
        assert_eq!(m.ring_fills.len(), 1);
        assert_eq!(m.ring_fills[0].color, [9, 9, 9, 255]);

        // Deleting a ring atom drops the now-meaningless fill.
        m.remove_atom(ids[0]);
        assert!(m.ring_fills.is_empty(), "a fill whose ring lost an atom is removed");
    }

    #[test]
    fn removing_a_ring_bond_drops_the_fill_but_other_bonds_do_not() {
        let (mut m, ids) = carbon_ring(6);
        let sub = m.add_atom("C".to_string(), [2.0, 0.0], 0);
        let sub_bond = m.add_bond(ids[0], sub, BondOrder::Single);
        let ring = m.smallest_ring_containing(ids[0]).unwrap();
        m.set_ring_fill(ring, [1, 2, 3, 4]);

        // A bond that is not on the filled cycle leaves the ring intact.
        m.remove_bond(sub_bond);
        assert_eq!(m.ring_fills.len(), 1, "an unrelated bond's removal keeps the fill");

        // Opening the ring leaves a chain: the fill no longer describes a ring.
        let ring_bond = m.bond_between(ids[2], ids[3]).unwrap().id;
        m.remove_bond(ring_bond);
        assert!(m.ring_fills.is_empty(), "a fill whose ring lost a bond is removed");
    }

    #[test]
    fn removing_a_bond_of_the_other_fused_ring_keeps_the_fill() {
        // A cyclohexane fused to a cyclopropane on the ids[0]-ids[1] edge; only the
        // six-membered ring is filled.
        let (mut m, ids) = carbon_ring(6);
        let bridge = m.add_atom("C".to_string(), [2.0, 0.0], 0);
        let b0 = m.add_bond(ids[0], bridge, BondOrder::Single);
        m.add_bond(ids[1], bridge, BondOrder::Single);
        m.set_ring_fill(ids.clone(), [1, 2, 3, 4]);

        // Breaking the three-membered ring does not touch the filled six-ring.
        m.remove_bond(b0);
        assert_eq!(m.ring_fills.len(), 1);

        // Removing the shared edge does open the six-ring.
        let shared = m.bond_between(ids[0], ids[1]).unwrap().id;
        m.remove_bond(shared);
        assert!(m.ring_fills.is_empty(), "the shared edge was on the filled cycle");
    }
}
