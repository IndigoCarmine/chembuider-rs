//! What a ChemDraw document says about an atom or a bond that the editor does not model: kept
//! with the atom or bond it was read into, so that saving writes it back instead of dropping it.
//!
//! Reading a node or bond ([`read_node`], [`read_bond`]) keeps the properties and object tags
//! that [`read_cdx`](super::cdx::read_cdx) does not turn into the atom or bond: an isotope, a
//! radical, enhanced stereo, query restrictions (substituents, ring bond count, unsaturation,
//! ring or chain topology, reaction participation), a query bond order such as "single or
//! double", atom numbers, another program's object tags, and whatever property a newer ChemDraw
//! adds. They live in [`Molecule::chemdraw`](super::Molecule), keyed by the id of the atom or
//! bond, and are saved with the molecule. Writing ([`write_node`], [`write_bond`]) puts back on
//! the node or bond what still holds. This is one mechanism for every property, not one per
//! property: what the editor models is written by the writer, everything else passes through.
//!
//! # What is never kept
//!
//! - What the writer writes or derives itself, so that nothing is written twice or contradicts
//!   the drawing: positions and boxes, the element, node type, charge and hydrogen count, a
//!   bond's ends, order, display, double-bond position and line width, label text and label
//!   style, and this library's own object tags (`ChemBuilder/…`). That holds for an own tag of
//!   a later version than this library reads too (`cdx_appearance`): it is not read, so the
//!   bond reads as if it had none, and it is not kept either, so a save writes the bond as it
//!   is drawn here rather than beside a look or underlay that no longer matches what was edited.
//! - What names other objects by id (a node's bond ordering or attachments, an alternative
//!   group, a bond's circular ordering or crossing bonds, a bond's attachment points): ids are
//!   given anew when written, so these would point at the wrong objects.
//! - What names an entry of the document's colour or font table: a fresh document has other
//!   tables.
//! - What ChemDraw derives from the structure and would contradict an edited one: CIP labels
//!   (R/S, E/Z), the geometry of an atom's bonds and chemical warnings.
//! - ChemDraw's bookkeeping, which it writes on every node and bond and gives anew whenever it
//!   saves: the z-order, its atom ids, the "needs clean" flag. So a drawing ChemDraw saved
//!   without a change keeps nothing, and reads as the same molecule as before.
//! - The insides of an abbreviation (a fragment in a node) and the data of node types the
//!   writer does not write (nicknames, fragments, formulas, link nodes): such a node is
//!   written as a label, as before. An element list (`[C,N]`) or a generic nickname (`R`) is
//!   the exception: its node type and data are all in the node's own properties, so it is
//!   written back as one.
//!
//! # When an edit drops what is kept
//!
//! Each rule compares the atom or bond as it is when written with what was read, so no edit
//! has to remember to clear anything:
//!
//! - A deleted atom or bond takes its data with it.
//! - An atom whose element (or label) is not the one read keeps nothing: what ChemDraw said
//!   was said of that element (its isotope, radical, query restrictions, object tags).
//! - An atom's stereo data (enhanced stereo type and group, its show flag, implied wedged or
//!   hashed hydrogens) holds only while the atom's bonds are the ones read: the same bonds,
//!   between the same atoms, of the same order and stereo.
//! - A bond whose order, stereo or atoms are not the ones read drops what depends on its order:
//!   an order the editor shows as another (a query "single or double", "any", aromatic,
//!   ionic or hydrogen bonds read as single), a display the editor does not have (a wavy
//!   wedge, a dotted bond), the display of a double bond's second line.
//! - Everything else on a bond (ring or chain topology, reaction participation, object tags)
//!   stays as long as the bond does; everything else on an atom as long as its element.
//! - A copy of an atom or bond (pasted, duplicated) is a new atom or bond and keeps nothing.
//!
//! Positions inside a kept object tag (one ChemDraw shows beside its atom) move with the atom
//! or bond. An object tag's fonts and colours name the tables of the document it came from,
//! which saving into that document keeps.

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::cdx_codec::CdxObject;
use super::{Atom, Bond, BondOrder, BondStereo};

/// kCDXObj_ObjectTag: the one kind of child object kept.
const OBJ_OBJECT_TAG: u16 = 0x8011;
/// kCDXProp_Name: an object tag's name, its text without style runs.
const PROP_NAME: u16 = 0x0008;
/// The prefix of this library's own object tags, which the reader reads and the writer writes.
const OWN_TAG_PREFIX: &[u8] = b"ChemBuilder/";

const PROP_2D_POSITION: u16 = 0x0200;
const PROP_3D_POSITION: u16 = 0x0201;
const PROP_BOUNDING_BOX: u16 = 0x0204;
const PROP_CHEMICAL_WARNING: u16 = 0x0010;

const PROP_NODE_TYPE: u16 = 0x0400;
const PROP_ATOM_ELEMENT_LIST: u16 = 0x0403;
const PROP_ATOM_GENERIC_NICKNAME: u16 = 0x0433;
const PROP_ATOM_GENERIC_LIST: u16 = 0x0441;

const PROP_BOND_ORDER: u16 = 0x0600;
const PROP_BOND_DISPLAY: u16 = 0x0601;

/// Node types (kCDXNodeType_*) whose data is all in the node's own properties, so a node of
/// one is written back as one while its label is as read: an element list (`[C,N]`), an
/// element list nickname, a generic nickname (`R`, `X`).
const RESTORED_NODE_TYPES: [i16; 3] = [2, 3, 7];
/// The node properties that belong to one of [`RESTORED_NODE_TYPES`]: kept only with it.
const NODE_TYPE_DATA: [u16; 3] = [PROP_ATOM_ELEMENT_LIST, PROP_ATOM_GENERIC_NICKNAME, PROP_ATOM_GENERIC_LIST];

/// How long a kept property of a node or bond holds (see the module's rules).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Class {
    /// Never kept: the writer writes it, it names other objects or a table entry, or ChemDraw
    /// derives it.
    Never,
    /// Kept while the atom's element is as read, or the bond exists.
    Held,
    /// A node's: kept while its element and its bonds are as read.
    Stereo,
    /// A bond's: kept while its order, stereo and atoms are as read.
    Order,
}

/// kCDXProp_ZOrder, kCDXProp_Atom_ID and kCDXProp_Node_NeedsClean: ChemDraw's bookkeeping.
const BOOKKEEPING: [u16; 3] = [0x000A, 0x044D, 0x0448];

/// The class of property `tag` of a node.
fn node_class(tag: u16) -> Class {
    match tag {
        _ if BOOKKEEPING.contains(&tag) => Class::Never,
        // Positions and boxes, colours, fonts, text and label style: the writer's, or entries
        // of the document's tables.
        0x0100..=0x03FF | 0x0700..=0x08FF => Class::Never,
        // Node type, label display, element, formula, charge, hydrogen count.
        0x0400 | 0x0401 | 0x0402 | 0x0404 | 0x0421 | 0x042B => Class::Never,
        // Bond ordering, attachments, alternative group: ids of other objects.
        0x0431 | 0x0432 | 0x0434 => Class::Never,
        // Data of node types written as labels: link counts, external connection type and
        // number.
        0x043D | 0x043E | 0x0440 | 0x044B => Class::Never,
        // The node-type data kept with a restored node type is decided in `read_node`.
        PROP_ATOM_ELEMENT_LIST | PROP_ATOM_GENERIC_NICKNAME | PROP_ATOM_GENERIC_LIST => Class::Never,
        // Derived by ChemDraw: CIP stereochemistry, bond geometry, chemical warnings.
        0x0437 | 0x0430 | PROP_CHEMICAL_WARNING => Class::Never,
        // Implied wedged and hashed hydrogens, enhanced stereo.
        0x042E | 0x042F | 0x0445..=0x0447 => Class::Stereo,
        _ => Class::Held,
    }
}

/// The class of property `tag` of a bond.
fn bond_class(tag: u16) -> Class {
    match tag {
        _ if BOOKKEEPING.contains(&tag) => Class::Never,
        // Positions and boxes, colours, fonts, text, line width and label style.
        0x0100..=0x03FF | 0x0700..=0x07FF | 0x0807 | 0x080A..=0x08FF => Class::Never,
        // Order and display are the writer's; one it cannot write is decided in `read_bond`.
        PROP_BOND_ORDER | PROP_BOND_DISPLAY => Class::Never,
        // Double position, ends, attachment points, CIP, circular ordering, crossing bonds.
        0x0603 | 0x0604 | 0x0605 | 0x0608 | 0x0609 | 0x060A | 0x060B | 0x060E => Class::Never,
        PROP_CHEMICAL_WARNING => Class::Never,
        // The display of a double bond's second line.
        0x0602 => Class::Order,
        _ => Class::Held,
    }
}

/// A property's value, saved as hex text.
#[derive(Debug, Clone, PartialEq)]
struct Bytes(Vec<u8>);

impl Serialize for Bytes {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.0.iter().map(|b| format!("{b:02x}")).collect::<String>())
    }
}

impl<'de> Deserialize<'de> for Bytes {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let text = String::deserialize(d)?;
        let digits = text.as_bytes();
        if digits.len() % 2 != 0 {
            return Err(serde::de::Error::custom("odd number of hex digits"));
        }
        digits
            .chunks(2)
            .map(|pair| {
                std::str::from_utf8(pair)
                    .ok()
                    .and_then(|p| u8::from_str_radix(p, 16).ok())
                    .ok_or_else(|| serde::de::Error::custom("not hex"))
            })
            .collect::<Result<Vec<u8>, _>>()
            .map(Bytes)
    }
}

/// A kept child object (an object tag): its tag, properties and children. Its id is given anew
/// when written.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct KeptObject {
    tag: u16,
    props: Vec<(u16, Bytes)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    children: Vec<KeptObject>,
}

impl KeptObject {
    fn of(obj: &CdxObject) -> Self {
        Self {
            tag: obj.tag,
            props: obj.props.iter().map(|(t, v)| (*t, Bytes(v.clone()))).collect(),
            children: obj.children.iter().map(KeptObject::of).collect(),
        }
    }

    /// The object with ids from `id`, its positions moved by `delta` (CDX units).
    fn to_cdx(&self, delta: (i32, i32), id: &mut dyn FnMut() -> u32) -> CdxObject {
        let mut obj = CdxObject::new(self.tag, id());
        obj.props = self.props.iter().map(|(t, v)| (*t, moved(*t, &v.0, delta))).collect();
        obj.children = self.children.iter().map(|c| c.to_cdx(delta, id)).collect();
        obj
    }
}

/// The value of property `tag`, moved by `delta` when it is a position or a box.
fn moved(tag: u16, v: &[u8], (dx, dy): (i32, i32)) -> Vec<u8> {
    let mut out = v.to_vec();
    if (dx, dy) == (0, 0) {
        return out;
    }
    // Each coordinate is an i32 at `at`; which ones are x and which y depends on the property.
    let mut shift = |at: usize, by: i32| {
        if let Some(b) = out.get(at..at + 4) {
            let n = i32::from_le_bytes([b[0], b[1], b[2], b[3]]).wrapping_add(by);
            out[at..at + 4].copy_from_slice(&n.to_le_bytes());
        }
    };
    match tag {
        // y, x.
        PROP_2D_POSITION if v.len() >= 8 => {
            shift(0, dy);
            shift(4, dx);
        }
        // x, y, z.
        PROP_3D_POSITION if v.len() >= 12 => {
            shift(0, dx);
            shift(4, dy);
        }
        // top, left, bottom, right.
        PROP_BOUNDING_BOX if v.len() >= 16 => {
            shift(0, dy);
            shift(4, dx);
            shift(8, dy);
            shift(12, dx);
        }
        _ => {}
    }
    out
}

/// A bond as read, to tell whether it still is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct BondAsRead {
    id: u32,
    begin: u32,
    end: u32,
    order: BondOrder,
    stereo: BondStereo,
}

impl BondAsRead {
    fn of(bond: &Bond) -> Self {
        Self { id: bond.id, begin: bond.begin, end: bond.end, order: bond.order.clone(), stereo: bond.stereo.clone() }
    }
}

/// What is kept of a node, for the atom it was read into.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct KeptNode {
    /// The atom's element (or label) as read.
    element: String,
    /// The atom's bonds as read (by id), when it has stereo data to keep.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    bonds: Vec<BondAsRead>,
    /// Where the node was (x, y in CDX units), when it has object tags to move with it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    at: Option<[i32; 2]>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    props: Vec<(u16, Bytes)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    tags: Vec<KeptObject>,
}

/// What is kept of a bond, for the bond it was read into.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct KeptBond {
    /// The bond as read.
    read: BondAsRead,
    /// Where the bond's middle was (x, y in CDX units), when it has object tags to move with it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    at: Option<[i32; 2]>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    props: Vec<(u16, Bytes)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    tags: Vec<KeptObject>,
}

/// Everything kept of a molecule's nodes and bonds, by atom and bond id: nothing at all (and
/// no allocation) for a molecule drawn here. Shared between the copies of a molecule (an undo
/// history holds many), as reading is the only thing that adds to it; one pointer wide, as
/// every molecule carries it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(from = "KeptData", into = "KeptData")]
pub(crate) struct Kept(Option<Arc<KeptData>>);

/// [`Kept`]'s contents, as saved.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct KeptData {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    atoms: BTreeMap<u32, KeptNode>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    bonds: BTreeMap<u32, KeptBond>,
}

impl From<KeptData> for Kept {
    fn from(d: KeptData) -> Self {
        Self((!d.atoms.is_empty() || !d.bonds.is_empty()).then(|| Arc::new(d)))
    }
}

impl From<Kept> for KeptData {
    fn from(k: Kept) -> Self {
        k.0.map(Arc::unwrap_or_clone).unwrap_or_default()
    }
}

impl Kept {
    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_none()
    }

    pub(crate) fn node(&self, atom: u32) -> Option<&KeptNode> {
        self.0.as_ref()?.atoms.get(&atom)
    }

    pub(crate) fn bond(&self, bond: u32) -> Option<&KeptBond> {
        self.0.as_ref()?.bonds.get(&bond)
    }

    fn data(&mut self) -> &mut KeptData {
        Arc::make_mut(self.0.get_or_insert_with(Default::default))
    }

    fn insert_node(&mut self, atom: u32, kept: KeptNode) {
        self.data().atoms.insert(atom, kept);
    }

    fn insert_bond(&mut self, bond: u32, kept: KeptBond) {
        self.data().bonds.insert(bond, kept);
    }

    /// Only what is kept of `atoms` and `bonds`: what a molecule saves, so that what was kept
    /// of a deleted atom never reaches an atom given its id later.
    pub(crate) fn retain(&mut self, atoms: &HashSet<u32>, bonds: &HashSet<u32>) {
        let Some(data) = &self.0 else { return };
        if data.atoms.keys().all(|a| atoms.contains(a)) && data.bonds.keys().all(|b| bonds.contains(b)) {
            return;
        }
        let data = self.data();
        data.atoms.retain(|a, _| atoms.contains(a));
        data.bonds.retain(|b, _| bonds.contains(b));
        if data.atoms.is_empty() && data.bonds.is_empty() {
            self.0 = None;
        }
    }
}

/// Whether `obj` is an object tag of this library's own (`ChemBuilder/…`).
fn is_own_tag(obj: &CdxObject) -> bool {
    // As plain text, as ChemDraw writes it, or as a CDXString without style runs.
    obj.prop(PROP_NAME).is_some_and(|name| {
        name.starts_with(OWN_TAG_PREFIX)
            || name.strip_prefix(&[0, 0][..]).is_some_and(|n| n.starts_with(OWN_TAG_PREFIX))
    })
}

/// The object tags of `obj` that are kept: every one but this library's own.
fn kept_tags(obj: &CdxObject) -> Vec<KeptObject> {
    obj.children.iter().filter(|c| c.tag == OBJ_OBJECT_TAG && !is_own_tag(c)).map(KeptObject::of).collect()
}

/// A position property (y, x) as x, y.
fn point_of(obj: &CdxObject) -> Option<[i32; 2]> {
    let p = obj.prop(PROP_2D_POSITION).filter(|p| p.len() >= 8)?;
    Some([i32::from_le_bytes([p[4], p[5], p[6], p[7]]), i32::from_le_bytes([p[0], p[1], p[2], p[3]])])
}

/// Whether property `tag` of a node of `node_type` (its NodeType value), never kept otherwise,
/// is kept as the data of a node type that is written back ([`RESTORED_NODE_TYPES`]).
fn restores_node_type(node_type: Option<&[u8]>, tag: u16) -> bool {
    let restored = match node_type {
        Some([lo, hi, ..]) => RESTORED_NODE_TYPES.contains(&i16::from_le_bytes([*lo, *hi])),
        _ => false,
    };
    restored && (tag == PROP_NODE_TYPE || NODE_TYPE_DATA.contains(&tag))
}

/// Read what is kept of `node` for the atom reading just made of it, the last of `mol`'s
/// atoms (its element or label set). Stereo data waits for the atom's bonds: see
/// [`note_bonds`].
pub(crate) fn read_node(node: &CdxObject, mol: &mut super::Molecule) {
    let Some((atom, element)) = mol.atoms.last().map(|a| (a.id, a.element.clone())) else { return };
    let mut props: Vec<(u16, Bytes)> = Vec::new();
    for (tag, value) in &node.props {
        let keep = match node_class(*tag) {
            Class::Never => restores_node_type(node.prop(PROP_NODE_TYPE), *tag),
            _ => true,
        };
        if keep {
            props.push((*tag, Bytes(value.clone())));
        }
    }
    let tags = kept_tags(node);
    if props.is_empty() && tags.is_empty() {
        return;
    }
    let at = if tags.is_empty() { None } else { point_of(node) };
    mol.chemdraw.insert_node(atom, KeptNode { element, bonds: Vec::new(), at, props, tags });
}

/// Note, for the atoms of one fragment that keep stereo data, the bonds they were read with:
/// the fragment's atoms are `mol.atoms[atoms..]`, and as they are new, all their bonds are in
/// `mol.bonds[bonds..]` (so reading stays linear in the document's size).
pub(crate) fn note_bonds(mol: &mut super::Molecule, atoms: usize, bonds: usize) {
    let stereo: Vec<u32> = mol.atoms[atoms..]
        .iter()
        .map(|a| a.id)
        .filter(|&a| mol.chemdraw.node(a).is_some_and(|k| k.props.iter().any(|(t, _)| node_class(*t) == Class::Stereo)))
        .collect();
    for atom in stereo {
        let mut read: Vec<BondAsRead> =
            mol.bonds[bonds..].iter().filter(|b| b.begin == atom || b.end == atom).map(BondAsRead::of).collect();
        read.sort_by_key(|b| b.id);
        if let Some(mut kept) = mol.chemdraw.node(atom).cloned() {
            kept.bonds = read;
            mol.chemdraw.insert_node(atom, kept);
        }
    }
}

/// The bonds of `atom`, by id.
fn bonds_of(index: &impl super::lookup::AtomLookup, atom: u32) -> Vec<BondAsRead> {
    let mut bonds: Vec<BondAsRead> = index.bonds_for_atom(atom).into_iter().map(BondAsRead::of).collect();
    bonds.sort_by_key(|b| b.id);
    bonds
}

/// Read what is kept of `obj`, the ChemDraw bond that the last of `mol`'s bonds was just read
/// from, between atoms at `ends`. `written_order` is the order the writer gives the bond as
/// read: when it is not the bond's own order (a query order, aromatic, ionic), the bond's own
/// is kept, and so is a display the reader does not know.
pub(crate) fn read_bond(obj: &CdxObject, written_order: i16, ends: ([f32; 2], [f32; 2]), mol: &mut super::Molecule) {
    let Some(read) = mol.bonds.last().map(BondAsRead::of) else { return };
    let mut props: Vec<(u16, Bytes)> = Vec::new();
    for (tag, value) in &obj.props {
        let keep = match bond_class(*tag) {
            Class::Never => match *tag {
                PROP_BOND_ORDER => obj.prop_i16(PROP_BOND_ORDER) != Some(written_order),
                // The reader knows displays 0 to 10 (solid to hollow wedges).
                PROP_BOND_DISPLAY => !(0..=10).contains(&obj.prop_i16(PROP_BOND_DISPLAY).unwrap_or(0)),
                _ => false,
            },
            _ => true,
        };
        if keep {
            props.push((*tag, Bytes(value.clone())));
        }
    }
    let tags = kept_tags(obj);
    if props.is_empty() && tags.is_empty() {
        return;
    }
    let at = (!tags.is_empty()).then(|| cdx_middle(ends.0, ends.1));
    mol.chemdraw.insert_bond(read.id, KeptBond { read, at, props, tags });
}

/// The middle of two atom positions, in CDX units (before any shift onto the page).
fn cdx_middle(a: [f32; 2], b: [f32; 2]) -> [i32; 2] {
    let c = |i: usize| ((a[i] as f64 + b[i] as f64) / 2.0 * super::cdx::SCALE).round() as i32;
    [c(0), c(1)]
}

/// How far to move what was at `was` to have it at `now` (CDX units): nothing for what moved
/// no more than the rounding of a round trip through the editor's `f32` positions (a few
/// units, more far from the origin), so a drawing saved unchanged keeps every byte.
fn delta(was: Option<[i32; 2]>, now: (f64, f64)) -> (i32, i32) {
    let Some([x, y]) = was else { return (0, 0) };
    let (dx, dy) = (now.0 - x as f64, now.1 - y as f64);
    let tolerance = (x.unsigned_abs().max(y.unsigned_abs()) as f64 * 1e-6).max(2.0);
    if dx.abs() < tolerance && dy.abs() < tolerance { (0, 0) } else { (dx.round() as i32, dy.round() as i32) }
}

/// Put on `node`, the node just written for `atom` at `at` (CDX units), what is kept of it and
/// still holds (see the module's rules). `bonds` are the atom's bonds now; new objects take
/// their ids from `id`.
pub(crate) fn write_node(
    node: &mut CdxObject,
    kept: &KeptNode,
    atom: &Atom,
    bonds: &impl super::lookup::AtomLookup,
    at: (f64, f64),
    id: &mut dyn FnMut() -> u32,
) {
    if atom.element != kept.element {
        return;
    }
    let stereo_holds = bonds_of(bonds, atom.id) == kept.bonds;
    let node_type = kept.props.iter().find(|(t, _)| *t == PROP_NODE_TYPE).map(|(_, v)| v.0.as_slice());
    for (tag, value) in &kept.props {
        match node_class(*tag) {
            Class::Stereo if !stereo_holds => {}
            // A restored node type replaces the writer's; nothing else of the writer's is
            // replaced, whatever a saved molecule says.
            Class::Never if restores_node_type(node_type, *tag) => node.set(*tag, value.0.clone()),
            Class::Never => {}
            _ if node.prop(*tag).is_none() => node.props.push((*tag, value.0.clone())),
            _ => {}
        }
    }
    let delta = delta(kept.at, at);
    node.children.extend(kept.tags.iter().map(|t| t.to_cdx(delta, id)));
}

/// Put on `obj`, the ChemDraw bond just written for `bond`, what is kept of it and still holds
/// (see the module's rules). `mid` is the bond's middle as written (CDX units); new objects
/// take their ids from `id`.
pub(crate) fn write_bond(
    obj: &mut CdxObject,
    kept: &KeptBond,
    bond: &Bond,
    mid: (f64, f64),
    id: &mut dyn FnMut() -> u32,
) {
    let as_read = BondAsRead::of(bond) == kept.read;
    for (tag, value) in &kept.props {
        match bond_class(*tag) {
            Class::Order | Class::Never if !as_read => {}
            // An order or display the writer could not write replaces its own; nothing else of
            // the writer's is replaced, whatever a saved molecule says.
            Class::Never if matches!(*tag, PROP_BOND_ORDER | PROP_BOND_DISPLAY) => obj.set(*tag, value.0.clone()),
            Class::Never => {}
            _ if obj.prop(*tag).is_none() => obj.props.push((*tag, value.0.clone())),
            _ => {}
        }
    }
    let delta = delta(kept.at, mid);
    obj.children.extend(kept.tags.iter().map(|t| t.to_cdx(delta, id)));
}
