//! What a ChemDraw document says about how its structures are drawn, beyond what the editor's
//! model holds: the document's line settings, the stacking order, which bonds cross, where a
//! label sits on its atom, and the rounded boxes on the page. It is what the ChemDraw look
//! ([`crate::widget::chemdraw_look`]) needs to draw a file as ChemDraw does.
//!
//! It is only ever a hint: everything is relative to the atoms and bonds (by id), so it follows
//! them when they are edited, and a label's entry is dropped once its atom says something else
//! ([`Look::label_of`]). An atom or bond without an entry is drawn by ChemDraw's defaults.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use super::bracket::{self, Bracket};
use super::cdx::{self, OBJ_GROUP, OBJ_TEXT, PROP_2D_POSITION, PROP_BOUNDING_BOX, PROP_TEXT};
use super::cdx_codec::CdxObject;
use super::cdx_colors::ColorTable;
use super::cdx_fonts::{self, FontTable, StyleRun};
use super::cdx_shape;
use super::depict::{displayed_h_count, folded_h};
use super::lookup::{AtomLookup, MolIndex};
use super::{
    LabelStyle,
    cdx::{FACE_BOLD, FACE_ITALIC},
};
use super::{Molecule, PageObject};
use crate::widget::{
    fonts::{self, FontName},
    rich_text::BASE_POINTS,
};

const PROP_CREATION_PROGRAM: u16 = 0x0003;
const PROP_Z_ORDER: u16 = 0x000A;
const PROP_BOND_DOUBLE_POSITION: u16 = 0x0603;
const PROP_BOND_CROSSING_BONDS: u16 = 0x060E;
const PROP_LABEL_LINE_STARTS: u16 = 0x0704;
const PROP_LABEL_ALIGNMENT: u16 = 0x0705;
const PROP_BOND_LENGTH: u16 = 0x0805;
const PROP_BOLD_WIDTH: u16 = 0x0806;
const PROP_LINE_WIDTH: u16 = 0x0807;
const PROP_MARGIN_WIDTH: u16 = 0x0808;
const PROP_HASH_SPACING: u16 = 0x0809;
const PROP_LABEL_JUSTIFICATION: u16 = 0x0823;
/// A coloured ring: its colour, and the bonds round it.
pub(crate) const OBJ_COLORED_AREA: u16 = 0x8032;
const PROP_BACKGROUND_COLOR: u16 = 0x0302;
const PROP_AREA_BONDS: u16 = 0x0B82;
const OBJ_GRAPHIC: u16 = 0x8007;
const PROP_GRAPHIC_TYPE: u16 = 0x0A00;
const GRAPHIC_BRACKET: i16 = 6;
const PROP_BRACKET_TYPE: u16 = 0x0A06;
const BRACKET_ROUND: i32 = 5;
const OBJ_ARROW: u16 = 0x8021;
const PROP_HEAD_SIZE: u16 = 0x0A20;
const PROP_ARROWHEAD_CENTER_SIZE: u16 = 0x0A30;
const PROP_ARROWHEAD_WIDTH: u16 = 0x0A31;
const PROP_ARROW_SHAFT_SPACING: u16 = 0x0A33;
const PROP_ARROW_EQUILIBRIUM_RATIO: u16 = 0x0A34;
const PROP_RECTANGLE_TYPE: u16 = 0x0A03;
const PROP_SHADOW_SIZE: u16 = 0x0A32;
const PROP_CORNER_RADIUS: u16 = 0x0A3C;

/// See the [module docs](self). Lengths are in points unless said otherwise.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Look {
    pub line: f64,
    pub bold: f64,
    pub margin: f64,
    pub hash: f64,
    /// The length of its bonds, `None` in a save from before this was kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bond_length: Option<f32>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub atoms: BTreeMap<u32, NodeLook>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub bonds: BTreeMap<u32, BondLook>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub boxes: Vec<BoxLook>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub brackets: Vec<BracketLook>,
    /// The page's brackets (by object id) as the editor placed them when they were read: one
    /// it would place elsewhere now has been edited, and is drawn there.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub placed: BTreeMap<u32, Placed>,
    /// The heads of the page's arrows, by object id.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub heads: BTreeMap<u32, HeadLook>,
}

/// One node as the document had it. What it was then (`element`, `charge`, `degree`,
/// `hydrogens`) tells whether its label still says the same.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct NodeLook {
    element: String,
    charge: i8,
    degree: usize,
    /// The hydrogens the editor gives it, `None` in a save from before this was kept: a bond
    /// made double takes one of an `NH`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    hydrogens: Option<u8>,
    /// kCDXProp_ZOrder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub z: Option<u16>,
    /// `None` for a node drawn without a label.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    label: Option<LabelLook>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct LabelLook {
    /// The characters as stored: in reading order, whichever way the label is written.
    pub text: String,
    pub runs: Vec<RunLook>,
    /// kCDXProp_LabelJustification: -1 written toward the left, 1 centred, 0 toward the right.
    #[serde(default)]
    pub justify: i8,
    /// kCDXProp_LabelAlignment: 4 has the hydrogens above the atom, 5 below.
    #[serde(default)]
    pub align: u8,
    /// The character the second line starts at.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub second_line: Option<u16>,
    /// The text's own position, from the atom.
    pub at: [f64; 2],
}

/// A style run: from its first character on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct RunLook {
    pub start: u16,
    /// ChemDraw's face bits (bold 1, italic 2, formula 0x60, subscript 0x20, superscript 0x40).
    pub face: u16,
    pub size: f64,
    pub font: String,
}

impl LabelLook {
    /// The style the whole label has, as the reader gave it to the atom
    /// ([`Atom::label_style`](super::Atom::label_style)).
    fn style(&self) -> LabelStyle {
        let length = self.text.chars().count();
        let end = |k: usize| self.runs.get(k + 1).map_or(length, |r| usize::from(r.start));
        let runs = self.runs.iter().enumerate().filter(|(k, r)| usize::from(r.start) < end(*k).min(length));
        let runs: Vec<&RunLook> = runs.map(|(_, r)| r).collect();
        let Some(first) = runs.first() else { return LabelStyle::default() };
        LabelStyle {
            bold: runs.iter().all(|r| r.face & FACE_BOLD != 0),
            italic: runs.iter().all(|r| r.face & FACE_ITALIC != 0),
            font: font_of(first).filter(|f| !f.is_symbol() && runs.iter().all(|r| font_of(r) == Some(*f))),
            size: size_of(first).filter(|s| runs.iter().all(|r| size_of(r) == Some(*s))),
        }
    }

    /// The label with what the atom's `style` has changed since it was read, and that alone: an
    /// atom in the style it came in, or put back in it, has the document's own runs.
    pub fn in_style(&self, style: LabelStyle) -> Cow<'_, Self> {
        let was = self.style();
        if style == was {
            return Cow::Borrowed(self);
        }
        let mut label = self.clone();
        for run in &mut label.runs {
            if style.font != was.font && !run.font.eq_ignore_ascii_case(fonts::SYMBOL) {
                run.font = style.font.map_or(cdx_fonts::DEFAULT_FONT, |f| f.as_str()).to_owned();
            }
            if style.size != was.size {
                run.size = f64::from(style.size.unwrap_or(BASE_POINTS));
            }
            for (bit, now, was) in [(FACE_BOLD, style.bold, was.bold), (FACE_ITALIC, style.italic, was.italic)] {
                if now != was {
                    run.face = if now { run.face | bit } else { run.face & !bit };
                }
            }
        }
        Cow::Owned(label)
    }
}

impl LabelLook {
    /// Which way the label is written, and where its second line starts, on its text object.
    pub fn write_layout(&self, text: &mut CdxObject) {
        if self.align != 0 {
            text.set(PROP_LABEL_ALIGNMENT, vec![self.align]);
        }
        if self.justify != 0 {
            text.set(PROP_LABEL_JUSTIFICATION, self.justify.to_le_bytes().to_vec());
        }
        if let Some(second) = self.second_line {
            let starts = [2, second, self.text.chars().count() as u16];
            text.set(PROP_LABEL_LINE_STARTS, starts.iter().flat_map(|v| v.to_le_bytes()).collect());
        }
    }
}

impl BondLook {
    /// The bond's height, and the side its second line was last on, on its object.
    pub fn write(&self, object: &mut CdxObject, bond: &super::Bond) {
        if let Some(z) = self.z {
            set_z(object, z);
        }
        let automatic = bond.order == super::BondOrder::Double && bond.double_position == super::DoublePosition::Auto;
        if let Some(side) = self.auto_side.filter(|_| automatic) {
            object.set(PROP_BOND_DOUBLE_POSITION, i16::from(side).to_le_bytes().to_vec());
        }
    }
}

/// Put an object at height `z` of the stack.
pub(crate) fn set_z(object: &mut CdxObject, z: u16) {
    object.set(PROP_Z_ORDER, z.to_le_bytes().to_vec());
}

/// Whether `object` is, or holds, a bond or node with a height of its own.
pub(crate) fn has_stacked_bond(object: &CdxObject) -> bool {
    (matches!(object.tag, cdx::OBJ_BOND | cdx::OBJ_NODE) && z_order(object).is_some())
        || object.children.iter().any(has_stacked_bond)
}

/// A run's font and size as the editor has them: none for the document default.
fn font_of(run: &RunLook) -> Option<FontName> {
    (!run.font.eq_ignore_ascii_case(cdx_fonts::DEFAULT_FONT)).then(|| FontName::new(&run.font))
}

fn size_of(run: &RunLook) -> Option<f32> {
    let size = run.size as f32;
    (size > 0.0 && size != BASE_POINTS).then_some(size)
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct BondLook {
    /// kCDXProp_ZOrder: a higher bond breaks the lower one where they cross.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub z: Option<u16>,
    /// The side ChemDraw last put a double bond's second line on by itself (1 right, 2 left).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_side: Option<u8>,
    /// The bonds (editor ids) the document says cross this one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub crossing: Vec<u32>,
}

/// A rounded box, in molecule units (its lengths in points). It is drawn as the page shape it is
/// ([`cdx_shape`]); kept and saved for earlier versions, whose look drew it from this.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct BoxLook {
    pub min: [f64; 2],
    pub max: [f64; 2],
    pub radius: f64,
    pub shadow: f64,
}

/// One round bracket as the document drew it, in molecule units.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct BracketLook {
    /// The editor's object it is one side of; `None` for one that encloses nothing here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub object: Option<u32>,
    /// Its ends: it bows to the right of the way from the first to the second.
    pub ends: [[f64; 2]; 2],
    /// The text beside it (`n`), its style and the start of its baseline.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<(String, RunLook, [f64; 2])>,
}

/// Where a bracket stood, and what it said.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Placed {
    ends: Vec<[[f32; 2]; 2]>,
    label: String,
    /// `None` in a save from before this was kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    shape: Option<bracket::BracketShape>,
}

impl Placed {
    pub fn of(mol: &Molecule, b: &Bracket) -> Option<Self> {
        let g = bracket::geometry(mol, b)?;
        Some(Self {
            ends: g.sides.iter().map(|s| [s.start, s.end]).collect(),
            label: b.label.clone(),
            shape: Some(b.shape),
        })
    }

    /// Whether the bracket is `now` as it was read, but for the rounding of a move (it is moved
    /// with its atoms when it is pasted).
    pub fn still(&self, now: &Self) -> bool {
        let near = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).abs() < 1e-3 && (a[1] - b[1]).abs() < 1e-3;
        self.ends.len() == now.ends.len()
            && self.ends.iter().zip(&now.ends).all(|(a, b)| near(a[0], b[0]) && near(a[1], b[1]))
            && self.label == now.label
            && (self.shape.is_none() || self.shape == now.shape)
    }
}

/// An arrowhead's length, its length on the axis and half its width, in points.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct HeadLook {
    pub length: f64,
    pub center: f64,
    pub half: f64,
    /// Between the two shafts of an equilibrium arrow.
    #[serde(default)]
    pub spacing: f64,
    /// How many times longer its forward shaft is, when it says so.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ratio: Option<f64>,
}

impl Look {
    /// The settings of `doc`, when ChemDraw wrote it; the editor's own files are drawn in the
    /// editor's style.
    pub fn of_document(doc: &CdxObject) -> Option<Self> {
        let program = doc.prop(PROP_CREATION_PROGRAM)?;
        if !program.windows(8).any(|w| w == b"ChemDraw") {
            return None;
        }
        let length = |tag, default: f64| match doc.prop_int(tag) {
            Some(v) if v > 0 => f64::from(v) / 65536.0,
            _ => default,
        };
        Some(Look {
            line: length(PROP_LINE_WIDTH, 0.6),
            bold: length(PROP_BOLD_WIDTH, 2.0),
            margin: length(PROP_MARGIN_WIDTH, 1.6),
            hash: length(PROP_HASH_SPACING, 2.5),
            bond_length: Some(length(PROP_BOND_LENGTH, 14.4) as f32),
            atoms: BTreeMap::new(),
            bonds: BTreeMap::new(),
            boxes: Vec::new(),
            brackets: Vec::new(),
            placed: BTreeMap::new(),
            heads: BTreeMap::new(),
        })
    }

    /// The sides of bracket `b` of `mol` as the document drew them; `None` when the document
    /// says nothing of it, or it was edited since.
    pub fn bracket_of(&self, mol: &Molecule, b: &Bracket) -> Option<[&BracketLook; 2]> {
        if !self.placed.get(&b.id)?.still(&Placed::of(mol, b)?) {
            return None;
        }
        let mut sides = self.brackets.iter().filter(|s| s.object == Some(b.id));
        let both = [sides.next()?, sides.next()?];
        sides.next().is_none().then_some(both)
    }

    /// Whether the document had atom `id` as it is now, and then the label it had (`None` for
    /// no label). Its style is another matter ([`LabelLook::in_style`]).
    pub fn label_of(&self, atom: &super::Atom, mol: &MolIndex) -> Option<Option<&LabelLook>> {
        let n = self.atoms.get(&atom.id)?;
        let same = n.element == atom.element
            && n.charge == atom.charge
            && n.degree == drawn_degree(mol, atom.id)
            && n.hydrogens.is_none_or(|h| h == displayed_h_count(mol, atom.id));
        same.then_some(n.label.as_ref())
    }

    /// Which bonds cross which, on the bonds of `fragments`; `bond_of` has the id each was
    /// written with.
    pub fn write_crossings(&self, fragments: &mut [CdxObject], bond_of: &HashMap<u32, u32>) {
        let mut lists: HashMap<u32, Vec<u8>> = HashMap::new();
        for (id, bond) in &self.bonds {
            let over: Vec<u8> =
                bond.crossing.iter().filter_map(|c| bond_of.get(c)).flat_map(|c| c.to_le_bytes()).collect();
            if let Some(&written) = bond_of.get(id).filter(|_| !over.is_empty()) {
                lists.insert(written, over);
            }
        }
        for object in fragments.iter_mut().flat_map(|f| &mut f.children) {
            if let Some(list) = lists.remove(&object.id) {
                object.set(PROP_BOND_CROSSING_BONDS, list);
            }
        }
    }

    /// Forget the atoms and bonds that are gone (an id can be given again).
    pub fn retain(&mut self, atoms: &HashSet<u32>, bonds: &HashSet<u32>) {
        self.atoms.retain(|id, _| atoms.contains(id));
        self.bonds.retain(|id, _| bonds.contains(id));
        for b in self.bonds.values_mut() {
            b.crossing.retain(|id| bonds.contains(id));
        }
    }

    /// Keep of the page only what belongs to `objects`: no boxes, and no brackets of others.
    pub fn retain_objects(&mut self, objects: &HashSet<u32>) {
        self.boxes.clear();
        self.brackets.retain(|b| b.object.is_some_and(|o| objects.contains(&o)));
        self.placed.retain(|id, _| objects.contains(id));
        self.heads.retain(|id, _| objects.contains(id));
    }

    /// The document's settings alone, without what it says of any atom, bond or object.
    pub fn settings(&self) -> Self {
        Self {
            atoms: BTreeMap::new(),
            bonds: BTreeMap::new(),
            boxes: Vec::new(),
            brackets: Vec::new(),
            placed: BTreeMap::new(),
            heads: BTreeMap::new(),
            ..*self
        }
    }

    /// Take over what `other` says of the atoms, bonds and objects given new ids, moved by
    /// `delta` and stacked over what is here. The settings stay.
    pub fn merge(&mut self, other: &Self, ids: &NewIds, delta: [f64; 2]) {
        let heights = self.atoms.values().map(|a| a.z).chain(self.bonds.values().map(|b| b.z));
        let over = heights.flatten().max().map_or(0, |z| z.saturating_add(1));
        let lifted = |z: Option<u16>| z.map(|z| z.saturating_add(over));
        let moved = |p: [f64; 2]| [p[0] + delta[0], p[1] + delta[1]];
        for (id, atom) in &other.atoms {
            if let Some(&id) = ids.atoms.get(id) {
                self.atoms.insert(id, NodeLook { z: lifted(atom.z), ..atom.clone() });
            }
        }
        for (id, bond) in &other.bonds {
            if let Some(&id) = ids.bonds.get(id) {
                let crossing = bond.crossing.iter().filter_map(|c| ids.bonds.get(c).copied()).collect();
                self.bonds.insert(id, BondLook { z: lifted(bond.z), crossing, auto_side: bond.auto_side });
            }
        }
        self.boxes.extend(other.boxes.iter().map(|b| BoxLook { min: moved(b.min), max: moved(b.max), ..b.clone() }));
        for b in &other.brackets {
            let object = b.object.map(|o| ids.objects.get(&o).copied());
            if object == Some(None) {
                continue;
            }
            self.brackets.push(BracketLook {
                object: object.flatten(),
                ends: b.ends.map(moved),
                label: b.label.clone().map(|(text, run, at)| (text, run, moved(at))),
            });
        }
        for (id, placed) in &other.placed {
            if let Some(&id) = ids.objects.get(id) {
                let ends = placed.ends.iter().map(|e| e.map(|p| moved(p.map(f64::from)).map(|v| v as f32))).collect();
                self.placed.insert(id, Placed { ends, ..placed.clone() });
            }
        }
        for (id, head) in &other.heads {
            if let Some(&id) = ids.objects.get(id) {
                self.heads.insert(id, *head);
            }
        }
    }
}

/// The ids things were given on being put into another drawing, by the ids they had.
pub(crate) struct NewIds<'a> {
    pub atoms: &'a HashMap<u32, u32>,
    pub bonds: &'a HashMap<u32, u32>,
    pub objects: &'a HashMap<u32, u32>,
}

/// The number of atom `id`'s bonds that are drawn (not those to hydrogens in its label).
pub(crate) fn drawn_degree(mol: &impl AtomLookup, id: u32) -> usize {
    mol.neighbor_atom_ids(id).into_iter().filter(|&n| !folded_h(mol, n)).count()
}

/// A [`Look`] shared by the copies of a molecule (an undo step is one).
#[derive(Debug, Clone)]
pub(crate) struct Shared(pub Arc<Look>);

impl PartialEq for Shared {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0) || self.0 == other.0
    }
}

impl std::ops::Deref for Shared {
    type Target = Look;
    fn deref(&self) -> &Look {
        &self.0
    }
}

/// Collects a document's [`Look`] while its structures are read.
pub(crate) struct Reader {
    look: Option<Look>,
    /// CDX bond id → editor id, for the crossing lists.
    bond_ids: HashMap<u32, u32>,
    crossing: Vec<(u32, Vec<u32>)>,
}

fn ids(obj: &CdxObject, tag: u16) -> Vec<u32> {
    let v = obj.prop(tag).unwrap_or_default();
    v.as_chunks::<4>().0.iter().map(|c| u32::from_le_bytes(*c)).collect()
}

fn z_order(obj: &CdxObject) -> Option<u16> {
    obj.prop_i16(PROP_Z_ORDER).map(|z| z as u16)
}

fn run_look(r: &StyleRun, fonts: &FontTable) -> RunLook {
    RunLook {
        start: r.start,
        face: r.face,
        size: f64::from(r.size) / 20.0,
        font: fonts.name(r.font).unwrap_or("Arial").to_owned(),
    }
}

/// A position property, in points.
fn position(obj: &CdxObject) -> Option<[f64; 2]> {
    let v = obj.prop(PROP_2D_POSITION).filter(|p| p.len() >= 8)?;
    let at = |i: usize| f64::from(i32::from_le_bytes([v[i], v[i + 1], v[i + 2], v[i + 3]])) / 65536.0;
    Some([at(4), at(0)])
}

impl Reader {
    /// For reading structures alone, without a document around them.
    pub fn none() -> Self {
        Self { look: None, bond_ids: HashMap::new(), crossing: Vec::new() }
    }

    pub fn new(doc: &CdxObject) -> Self {
        Self { look: Look::of_document(doc), bond_ids: HashMap::new(), crossing: Vec::new() }
    }

    pub fn node(&mut self, node: &CdxObject, atom: u32, fonts: &FontTable) {
        let Some(look) = &mut self.look else { return };
        let label = node.children.iter().find(|c| c.tag == OBJ_TEXT).and_then(|t| {
            let (runs, text) = cdx_fonts::parse_string(t.prop(PROP_TEXT)?)?;
            let (from, at) = (position(node)?, position(t).or_else(|| position(node))?);
            // The first line is implied or written (0); what counts is where the second starts.
            let starts: Vec<u16> = t
                .prop(PROP_LABEL_LINE_STARTS)
                .unwrap_or_default()
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_le_bytes(*c))
                .collect();
            Some(LabelLook {
                text,
                runs: runs.iter().map(|r| run_look(r, fonts)).collect(),
                justify: t.prop_int(PROP_LABEL_JUSTIFICATION).unwrap_or(0).clamp(-1, 1) as i8,
                align: t.prop_int(PROP_LABEL_ALIGNMENT).unwrap_or(0).clamp(0, 255) as u8,
                // (count, end of line 1, end of line 2)
                second_line: (starts.len() == 3).then(|| starts[1]),
                at: [at[0] - from[0], at[1] - from[1]],
            })
        });
        // What the atom is now is filled in by `finish`, once its bonds are read.
        look.atoms.insert(
            atom,
            NodeLook { element: String::new(), charge: 0, degree: 0, hydrogens: None, z: z_order(node), label },
        );
    }

    /// Bond `bond` of fragment `frag`, whose place in the stack it has when it names none.
    pub fn bond(&mut self, bond: &CdxObject, frag: &CdxObject, id: u32) {
        let Some(look) = &mut self.look else { return };
        self.bond_ids.insert(bond.id, id);
        let auto_side = bond.prop_i16(PROP_BOND_DOUBLE_POSITION).filter(|p| (1..=2).contains(p)).map(|p| p as u8);
        look.bonds.insert(id, BondLook { z: z_order(bond).or_else(|| z_order(frag)), auto_side, crossing: Vec::new() });
        let crossing = ids(bond, PROP_BOND_CROSSING_BONDS);
        if !crossing.is_empty() {
            self.crossing.push((id, crossing));
        }
    }

    /// The plain rounded boxes in `obj` (a page, and the groups in it): see [`BoxLook`].
    pub fn boxes(&mut self, obj: &CdxObject, colors: &ColorTable) {
        let Some(look) = &mut self.look else { return };
        let colors = &colors.inside(obj);
        for c in &obj.children {
            if cdx_shape::in_look_box(c, colors)
                && let Some([x0, y0, x1, y1]) = c.prop(PROP_BOUNDING_BOX).and(cdx::bounding_box(c))
            {
                let (sx, sy) = ((x0.min(x1), x0.max(x1)), (y0.min(y1), y0.max(y1)));
                // Both in hundredths of the line width.
                let widths = |tag| f64::from(c.prop_int(tag).unwrap_or(0).max(0)) / 100.0 * look.line;
                look.boxes.push(BoxLook {
                    min: [sx.0 / cdx::SCALE, sy.0 / cdx::SCALE],
                    max: [sx.1 / cdx::SCALE, sy.1 / cdx::SCALE],
                    radius: widths(PROP_CORNER_RADIUS),
                    shadow: if c.prop_int(PROP_RECTANGLE_TYPE).is_some_and(|t| t & 2 != 0) {
                        widths(PROP_SHADOW_SIZE)
                    } else {
                        0.0
                    },
                });
            }
        }
        for c in obj.children.iter().filter(|c| c.tag == OBJ_GROUP) {
            self.boxes(c, colors);
        }
    }

    /// The round brackets and arrowheads in `obj` (a page, and the fragments and groups in it),
    /// those of the editor's objects by `object_of` (CDX id → object id).
    pub fn marks(&mut self, obj: &CdxObject, object_of: &HashMap<u32, u32>, colors: &ColorTable, fonts: &FontTable) {
        let Some(look) = &mut self.look else { return };
        let colors = &colors.inside(obj);
        for c in &obj.children {
            match c.tag {
                OBJ_GRAPHIC
                    if c.prop_i16(PROP_GRAPHIC_TYPE) == Some(GRAPHIC_BRACKET)
                        && c.prop_int(PROP_BRACKET_TYPE) == Some(BRACKET_ROUND) =>
                {
                    let Some([x0, y0, x1, y1]) = cdx::bounding_box(c).map(|b| b.map(|v| v / cdx::SCALE)) else {
                        continue;
                    };
                    // ChemDraw keeps texts it does not show there at the page's origin.
                    let label = c.children.iter().flat_map(|t| &t.children).find_map(|t| {
                        let at = position(t).filter(|p| *p != [0.0, 0.0] && t.tag == OBJ_TEXT)?;
                        let (runs, text) = cdx_fonts::parse_string(t.prop(PROP_TEXT)?)?;
                        Some((text, run_look(runs.first()?, fonts), at.map(|v| v * 65536.0 / cdx::SCALE)))
                    });
                    let object = object_of.get(&c.id).copied();
                    // One around nothing is a shape, kept here as a box is ([`BoxLook`]).
                    if object.is_none() && !cdx_shape::in_look_bracket(c, colors) {
                        continue;
                    }
                    look.brackets.push(BracketLook { object, ends: [[x1, y1], [x0, y0]], label });
                }
                // An arrow, or the line of an older document that is one.
                OBJ_ARROW | OBJ_GRAPHIC if c.tag == OBJ_ARROW || c.prop_i16(PROP_GRAPHIC_TYPE) == Some(1) => {
                    let Some(&id) = object_of.get(&c.id) else { continue };
                    let widths = |tag| c.prop_int(tag).filter(|v| *v > 0).map(|v| f64::from(v) / 100.0 * look.line);
                    // What it does not say is as ChemDraw has it by itself.
                    let length = widths(PROP_HEAD_SIZE).unwrap_or(10.0 * look.line);
                    let shafts = if c.tag == OBJ_ARROW { 0.0 } else { 3.0 * look.line };
                    let head = HeadLook {
                        length,
                        center: widths(PROP_ARROWHEAD_CENTER_SIZE).unwrap_or(0.875 * length),
                        half: widths(PROP_ARROWHEAD_WIDTH).unwrap_or(0.25 * length),
                        spacing: widths(PROP_ARROW_SHAFT_SPACING).unwrap_or(shafts),
                        ratio: c.prop_i16(PROP_ARROW_EQUILIBRIUM_RATIO).map(|v| (f64::from(v as u16) / 100.0).max(1.0)),
                    };
                    // An arrow says more than the line it took the place of.
                    if c.tag == OBJ_ARROW {
                        look.heads.insert(id, head);
                    } else {
                        look.heads.entry(id).or_insert(head);
                    }
                }
                _ => {}
            }
        }
        for c in obj.children.iter().filter(|c| matches!(c.tag, OBJ_GROUP | cdx::OBJ_FRAGMENT)) {
            self.marks(c, object_of, colors, fonts);
        }
    }

    /// Put what was read into `mol`, now that all of its atoms and bonds are there.
    pub fn finish(self, mol: &mut Molecule) {
        let Some(mut look) = self.look else { return };
        for (id, crossing) in self.crossing {
            if let Some(b) = look.bonds.get_mut(&id) {
                b.crossing = crossing.iter().filter_map(|c| self.bond_ids.get(c).copied()).collect();
            }
        }
        let index = MolIndex::new(mol);
        for (id, n) in &mut look.atoms {
            if let Some(a) = index.atom_by_id(*id) {
                (n.element, n.charge, n.degree) = (a.element.clone(), a.charge, drawn_degree(&index, *id));
                n.hydrogens = Some(displayed_h_count(&index, *id));
            }
        }
        for object in &mol.objects {
            if let PageObject::Bracket(b) = object
                && let Some(placed) = Placed::of(mol, b)
            {
                look.placed.insert(b.id, placed);
            }
        }
        mol.look = Some(Shared(Arc::new(look)));
    }
}

/// The coloured rings of fragment `frag`, as the atoms round each and its colour index.
/// `ends` are the atoms of each CDX bond.
pub(crate) fn colored_rings(frag: &CdxObject, ends: &HashMap<u32, [u32; 2]>) -> Vec<(Vec<u32>, u16)> {
    let mut out = Vec::new();
    for area in frag.children.iter().filter(|c| c.tag == OBJ_COLORED_AREA) {
        let Some(bonds) = ids(area, PROP_AREA_BONDS).iter().map(|b| ends.get(b).copied()).collect::<Option<Vec<_>>>()
        else {
            continue;
        };
        let Some((&[first, second], rest)) = bonds.split_first() else { continue };
        let mut left = rest.to_vec();
        let mut ring = vec![first, second];
        while let Some(k) = left.iter().position(|b| b.contains(ring.last().expect("two atoms at least"))) {
            let [a, b] = left.remove(k);
            ring.push(if Some(&a) == ring.last() { b } else { a });
        }
        if left.is_empty() && ring.len() > 3 && ring.first() == ring.last() {
            ring.pop();
            out.push((ring, area.prop_i16(PROP_BACKGROUND_COLOR).unwrap_or(0) as u16));
        }
    }
    out
}
