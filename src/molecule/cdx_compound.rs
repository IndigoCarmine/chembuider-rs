//! Compounds and their labels ([`super::compound`]) in a ChemDraw document, all of it as ChemDraw's own
//! objects with a tag to tell them by.
//!
//! **A label** is a node of type Fragment (what ChemDraw makes of a structure contracted to a label),
//! with the whole structure it stands for in a fragment inside, wedges, charges and isotopes included.
//! It is centred on the node. The brackets of the structure, which have no place in a node, are in a tag
//! [`BRACKETS_TAG`] on that fragment: JSON, the atoms by the order of their nodes.
//!
//! **A named structure** is bound to the text with its name by a chemical property of the type of a
//! compound's label, as ChemDraw binds one.
//!
//! Both have a tag [`COMPOUND_TAG`]: `key=… name=…`, the name with what is no plain ASCII letter as
//! `%XX`. The key ties a label to its structure. As with the other tags
//! ([`super::cdx_appearance`]), one with `v=` anything but 1 is ignored.
//!
//! **A text** with labels has a tag for each compound: with `at=…`, the characters its labels begin at. The first has
//! all of the text, too, as `text=…`. Where neither the structure nor a label of it as an atom is on the page,
//! `structure=…` is the structure, as JSON. Both are written like the name. The text itself is as without.
//!
//! **Reading** does not need the application's own copy of the drawing:
//! - A label with the key of a structure on the page is that one's, and the structure as it is there
//!   is what counts, also where it was changed since.
//! - Any other label has the structure inside it, by itself. So has a Fragment node of another program that
//!   is bonded to nothing.
//! - What the texts under the structures say now goes before the names in the tags.
//! - A label in a text that was changed is one still where the item between two commas that it is in is the same
//!   and there is one such only. Any other is text, and counted ([`Molecule::labels_lost`]).
//! - A structure copied in ChemDraw has the tag twice: the one bound to its name is it, or else the first.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use super::bracket::{self, Bracket};
use super::cdx::{self, OBJ_FRAGMENT, OBJ_GROUP, OBJ_NODE, OBJ_TEXT, WrittenIds};
use super::cdx_appearance::{is_tag_named, object_tag, tag_value, without_known_version};
use super::cdx_codec::CdxObject;
use super::cdx_colors::ColorTable;
use super::cdx_fonts::{self, FontTable};
use super::compound::{Found, Runs, compound_name};
use super::{Molecule, PageObject};
use crate::widget::rich_text::RichText;

pub(crate) const COMPOUND_TAG: &str = "ChemBuilder/Compound";
pub(crate) const BRACKETS_TAG: &str = "ChemBuilder/Brackets";

/// kCDXNodeType_Fragment.
pub(crate) const NODE_FRAGMENT: i16 = 5;
const NODE_EXTERNAL_CONNECTION_POINT: i16 = 12;
const PROP_NODE_TYPE: u16 = 0x0400;

pub(crate) const OBJ_CHEMICAL_PROPERTY: u16 = 0x8020;
pub(crate) const PROP_BASIS_OBJECTS: u16 = 0x0B82;
pub(crate) const PROP_CHEMICAL_PROPERTY_TYPE: u16 = 0x0BB0;
pub(crate) const PROP_CHEMICAL_PROPERTY_DISPLAY_ID: u16 = 0x0BB1;
pub(crate) const PROP_CHEMICAL_PROPERTY_IS_ACTIVE: u16 = 0x0BB2;
/// The type of a chemical property that is a compound's label.
pub(crate) const CHEMICAL_PROPERTY_LABEL: u32 = 22;

fn tag_text(key: &str, name: &str) -> String {
    format!("key={key} name={}", word_of(name))
}

/// `text` as one word of a tag.
fn word_of(text: &str) -> String {
    cdx::encode_tag_text(text).replace(' ', "%20")
}

/// The key and the name of the compound `obj` is tagged with.
fn tagged(obj: &CdxObject) -> Option<(String, String)> {
    let text = tag_value(obj, COMPOUND_TAG)?;
    let word = |key: &str| text.split_whitespace().find_map(|w| w.strip_prefix(key)?.strip_prefix('='));
    Some((word("key")?.to_owned(), cdx::decode_tag_text(word("name")?)))
}

/// A chemical property that shows text `text` as the label of the structure of the objects `basis`.
pub(crate) fn label_property(id: u32, text: u32, basis: &[u32]) -> CdxObject {
    let mut p = CdxObject::new(OBJ_CHEMICAL_PROPERTY, id);
    p.set(PROP_CHEMICAL_PROPERTY_DISPLAY_ID, text.to_le_bytes().to_vec());
    p.set(PROP_CHEMICAL_PROPERTY_IS_ACTIVE, vec![1]);
    p.set(PROP_CHEMICAL_PROPERTY_TYPE, CHEMICAL_PROPERTY_LABEL.to_le_bytes().to_vec());
    p.set(PROP_BASIS_OBJECTS, basis.iter().flat_map(|id| id.to_le_bytes()).collect());
    p
}

/// The text and the objects of the structure that `obj` binds, if it is the label of one.
fn bound(obj: &CdxObject) -> Option<(u32, Vec<u32>)> {
    let label = obj.tag == OBJ_CHEMICAL_PROPERTY
        && obj.prop_int(PROP_CHEMICAL_PROPERTY_TYPE) == Some(CHEMICAL_PROPERTY_LABEL as i32);
    let basis = obj.prop(PROP_BASIS_OBJECTS).filter(|_| label)?;
    let ids = basis.as_chunks::<4>().0.iter().map(|b| u32::from_le_bytes(*b)).collect();
    Some((obj.prop_u32(PROP_CHEMICAL_PROPERTY_DISPLAY_ID)?, ids))
}

// --- Writing ---

/// Put what the labels of `mol` stand for into their nodes, and tag them and the named structures.
/// `fragments` are those `ids` tells of, written with `shift`. Last of all the structures, so that the ids of
/// the rest are what they are without compounds.
pub(crate) fn embed(
    mol: &Molecule,
    fragments: &mut [CdxObject],
    ids: &WrittenIds,
    shift: (f64, f64),
    next: &mut u32,
    colors: &mut ColorTable,
    fonts: &mut FontTable,
) {
    if mol.compounds.is_empty() {
        return;
    }
    let mut at: HashMap<u32, usize> = HashMap::new();
    at.extend(fragments.iter().enumerate().map(|(k, f)| (f.id, k)));
    let fragment = |atom: u32| ids.fragment_of.get(&atom).and_then(|f| at.get(f)).copied();
    let compounds: HashMap<u32, &super::Compound> = mol.compounds.iter().map(|c| (c.id, c)).collect();
    let mut structures: HashMap<u32, Option<Arc<Molecule>>> = HashMap::new();
    for atom in &mol.atoms {
        let Some(compound) = atom.compound.and_then(|id| compounds.get(&id)) else { continue };
        let (Some(k), Some(id)) = (fragment(atom.id), ids.node_of.get(&atom.id)) else { continue };
        let structure = structures.entry(compound.id).or_insert_with(|| mol.compound_structure(compound.id));
        let Some(structure) = structure else { continue };
        let Some(node) = fragments[k].children.iter_mut().find(|c| c.id == *id && c.tag == OBJ_NODE) else {
            continue;
        };
        // Of a label's text a file has the Latin letters alone, but for this.
        if !compound.name.chars().all(|c| (c as u32) < 0x100)
            && let Some(text) = node.children.iter_mut().find(|c| c.tag == OBJ_TEXT)
        {
            let runs = text.prop(cdx::PROP_TEXT).and_then(cdx_fonts::parse_string).map(|t| t.0).unwrap_or_default();
            let shown: String = RichText::parse(&atom.element).chars().collect();
            text.set(cdx::PROP_UTF8_TEXT, cdx_fonts::string_of(&runs, &shown, true));
        }
        if let Some(inside) = inside(structure, atom.pos, shift, next, colors, fonts) {
            node.set(PROP_NODE_TYPE, NODE_FRAGMENT.to_le_bytes().to_vec());
            node.children.insert(0, inside);
        }
        *next += 1;
        node.children.push(object_tag(*next, COMPOUND_TAG, Some(&tag_text(&compound.key, &compound.name))));
    }
    for compound in &mol.compounds {
        let source = mol.compound_source(compound);
        if let Some(k) = source.first().and_then(|&a| fragment(a)) {
            *next += 1;
            let tag = object_tag(*next, COMPOUND_TAG, Some(&tag_text(&compound.key, &compound.name)));
            fragments[k].children.push(tag);
        }
    }
}

/// `structure` as the one fragment inside a node at `at`.
fn inside(
    structure: &Molecule,
    at: [f32; 2],
    shift: (f64, f64),
    next: &mut u32,
    colors: &mut ColorTable,
    fonts: &mut FontTable,
) -> Option<CdxObject> {
    let mut structure = structure.clone();
    let n = structure.atoms.len().max(1) as f32;
    let middle = [0, 1].map(|k| structure.atoms.iter().map(|a| a.pos[k]).sum::<f32>() / n);
    for a in &mut structure.atoms {
        a.pos = [a.pos[0] - middle[0] + at[0], a.pos[1] - middle[1] + at[1]];
    }
    let mut ids = WrittenIds::default();
    let mut all = cdx::fragments_mapped(&structure, shift, next, &mut ids, colors, fonts).into_iter();
    let mut whole = all.next()?;
    all.for_each(|more| whole.children.extend(more.children));
    let nodes = whole.children.iter().filter(|c| c.tag == OBJ_NODE).map(|c| c.id);
    let place: HashMap<u32, u32> = nodes.zip(0..).collect();
    let brackets: Vec<Bracket> = structure
        .brackets()
        .map(|b| {
            let atoms = b.atoms.iter().filter_map(|a| place.get(ids.node_of.get(a)?).copied());
            Bracket { atoms: atoms.collect(), source: None, ..b.clone() }
        })
        .collect();
    if !brackets.is_empty()
        && let Ok(json) = serde_json::to_string(&brackets)
    {
        *next += 1;
        whole.children.push(object_tag(*next, BRACKETS_TAG, Some(&cdx::encode_tag_text(&json).replace(' ', "%20"))));
    }
    Some(whole)
}

/// The chemical properties that bind the names of `mol`'s compounds to their structures. `objects` is what
/// its page objects were written as, in their order.
///
/// The texts with labels are tagged with their compounds.
pub(crate) fn bind_names(
    mol: &Molecule,
    objects: &mut [CdxObject],
    ids: &WrittenIds,
    next: &mut u32,
) -> Vec<CdxObject> {
    let texts = objects.iter_mut().filter(|o| o.tag == OBJ_TEXT);
    texts.for_each(|t| t.children.retain(|c| !is_tag_named(c, COMPOUND_TAG)));
    if mol.compounds.is_empty() {
        return Vec::new();
    }
    let texts = mol.objects.iter().filter_map(PageObject::as_text).filter(|t| !t.is_blank()).map(|t| t.id);
    let written = objects.iter().filter(|o| o.tag == OBJ_TEXT).map(|o| o.id);
    let text_of: HashMap<u32, u32> = texts.zip(written).collect();
    let labelled: HashSet<u32> = mol.atoms.iter().filter_map(|a| a.compound).collect();
    for text in mol.objects.iter().filter_map(PageObject::as_text) {
        let mut at: HashMap<String, Vec<String>> = HashMap::new();
        for (range, name) in text.labels() {
            at.entry(name).or_default().push(range.start.to_string());
        }
        let mut said = Some(text.rich().chars().collect::<String>());
        let Some(object) = text_of.get(&text.id).and_then(|id| objects.iter_mut().find(|o| o.id == *id)) else {
            continue;
        };
        for c in mol.compounds_named(text).into_iter().filter_map(|id| mol.compound_by_id(id)) {
            let mut value = tag_text(&c.key, &c.name);
            value += &format!(" at={}", at.get(&c.name).map_or_else(String::new, |at| at.join(",")));
            if let Some(said) = said.take() {
                value += &format!(" text={}", word_of(&said));
            }
            if !mol.is_linked(c)
                && !labelled.contains(&c.id)
                && let Some(json) = c.snapshot.as_deref().and_then(|s| serde_json::to_string(s).ok())
            {
                value += &format!(" structure={}", word_of(&json));
            }
            *next += 1;
            object.children.push(object_tag(*next, COMPOUND_TAG, Some(&value)));
        }
    }
    let bind = |c: &super::Compound| {
        let text = *text_of.get(&c.caption?)?;
        let source: HashSet<u32> = mol.compound_source(c).into_iter().collect();
        let nodes = mol.atoms.iter().filter(|a| source.contains(&a.id)).filter_map(|a| ids.node_of.get(&a.id));
        let bonds = mol.bonds.iter().filter(|b| source.contains(&b.begin)).filter_map(|b| ids.bond_of.get(&b.id));
        let basis: Vec<u32> = nodes.chain(bonds).copied().collect();
        (!basis.is_empty()).then(|| {
            *next += 1;
            label_property(*next, text, &basis)
        })
    };
    mol.compounds.iter().filter_map(bind).collect()
}

/// Take off `page` the chemical properties [`bind_names`] wrote, before the structures they are of are taken
/// off: those of a structure with a [`COMPOUND_TAG`]. ChemDraw's own stay.
pub(crate) fn unbind_names(page: &mut CdxObject) {
    let mut named: HashSet<u32> = HashSet::new();
    each_fragment(page, &mut |f| {
        if tagged(f).is_some() {
            named.insert(f.id);
            named.extend(f.children.iter().map(|c| c.id));
        }
    });
    if named.is_empty() {
        return;
    }
    fn take(obj: &mut CdxObject, named: &HashSet<u32>) {
        obj.children.retain(|c| !bound(c).is_some_and(|(_, basis)| basis.iter().any(|id| named.contains(id))));
        obj.children.iter_mut().filter(|c| c.tag == OBJ_GROUP).for_each(|c| take(c, named));
    }
    take(page, &named);
}

fn each_fragment(obj: &CdxObject, f: &mut impl FnMut(&CdxObject)) {
    for c in &obj.children {
        match c.tag {
            OBJ_FRAGMENT => f(c),
            OBJ_GROUP => each_fragment(c, f),
            _ => {}
        }
    }
}

// --- Reading ---

/// A label as read, to be told whose it is once the page is.
struct Label {
    atom: u32,
    tag: Option<(String, String)>,
    /// What it reads.
    text: Option<String>,
    inside: Option<Molecule>,
}

/// What is read of the compounds while the structures are.
#[derive(Default)]
pub(crate) struct Reader {
    labels: Vec<Label>,
    /// The first atom of each structure that is tagged, and its tag.
    named: Vec<(u32, (String, String))>,
    /// Inside a label nothing more is.
    off: bool,
}

impl Reader {
    /// One that reads nothing: a label is the text it is.
    pub(crate) fn none() -> Self {
        Self { off: true, ..Self::default() }
    }

    /// Note `node`, which became the atom `atom`.
    pub(crate) fn node(&mut self, node: &CdxObject, atom: u32, colors: &ColorTable, fonts: &FontTable) {
        if self.off || node.prop_i16(PROP_NODE_TYPE) != Some(NODE_FRAGMENT) {
            return;
        }
        let inside: Vec<&CdxObject> = node.children.iter().filter(|c| c.tag == OBJ_FRAGMENT).collect();
        let outward = |c: &CdxObject| c.prop_i16(PROP_NODE_TYPE) == Some(NODE_EXTERNAL_CONNECTION_POINT);
        // A substituent, which ChemDraw has contracted: the label is what it is attached by.
        if inside.is_empty() || inside.iter().any(|f| f.children.iter().any(outward)) {
            return;
        }
        let mut structure = Molecule::default();
        for fragment in inside {
            let first = structure.atoms.len();
            cdx::read_fragment(fragment, &mut structure, colors, fonts);
            read_brackets(fragment, first, &mut structure);
        }
        let text = node.children.iter().find(|c| c.tag == OBJ_TEXT).and_then(|t| cdx_fonts::text_of(t, fonts));
        let text = text.and_then(|t| compound_name(&t.chars().collect::<String>()));
        let inside = (!structure.atoms.is_empty()).then_some(structure);
        self.labels.push(Label { atom, tag: tagged(node), text, inside });
    }

    /// Note `fragment`, whose first atom is `atom`.
    pub(crate) fn fragment(&mut self, fragment: &CdxObject, atom: Option<u32>) {
        if let (false, Some(atom), Some(tag)) = (self.off, atom, tagged(fragment)) {
            self.named.push((atom, tag));
        }
    }

    /// Give `mol`, read from `pages`, its compounds. `atoms_of` tells the atoms of a node and `object_of`
    /// the page object of a ChemDraw one.
    pub(crate) fn finish<'a>(
        self,
        mol: &mut Molecule,
        pages: impl Iterator<Item = &'a CdxObject>,
        atoms_of: &HashMap<u32, Vec<u32>>,
        object_of: &HashMap<u32, u32>,
    ) {
        let pages: Vec<&CdxObject> = pages.collect();
        let mut texts = Vec::new();
        pages.iter().for_each(|page| tagged_texts(page, &mut texts));
        let word_in = |value: &str, key: &str| {
            value.split_whitespace().find_map(|w| Some(w.strip_prefix(key)?.strip_prefix('=')?.to_owned()))
        };
        let mut said: HashMap<u32, Arc<str>> = HashMap::new();
        for (text, value) in &texts {
            if let Some(was) = word_in(value, "text") {
                said.entry(*text).or_insert_with(|| cdx::decode_tag_text(&was).into());
            }
        }
        let texts: Vec<Found> = texts
            .into_iter()
            .filter_map(|(text, value)| {
                let word = |key: &str| word_in(&value, key);
                let inside = word("structure").and_then(|s| serde_json::from_str(&cdx::decode_tag_text(&s)).ok());
                let name = cdx::decode_tag_text(&word("name")?);
                let at = word("at")?.split(',').filter_map(|at| at.parse().ok()).collect();
                let runs = Runs { at, was: said.get(&text)?.clone() };
                Some(Found::Text {
                    text: *object_of.get(&text)?,
                    key: word("key")?,
                    name,
                    runs,
                    inside: inside.map(Arc::new),
                })
            })
            .collect();
        if self.labels.is_empty() && self.named.is_empty() && texts.is_empty() {
            return;
        }
        // The text bound to each atom.
        let mut text_of: HashMap<u32, u32> = HashMap::new();
        if !self.named.is_empty() {
            for (text, basis) in pages.iter().flat_map(|p| p.children.iter()).filter_map(bound) {
                if let Some(&text) = object_of.get(&text) {
                    let atoms = basis.iter().filter_map(|id| atoms_of.get(id)).flatten();
                    text_of.extend(atoms.map(|&a| (a, text)));
                }
            }
        }
        let mut named = self.named;
        named.sort_by_key(|(atom, _)| !text_of.contains_key(atom));
        let sources = named.into_iter().map(|(atom, (key, name))| Found::Source {
            atom,
            key,
            name,
            caption: text_of.get(&atom).copied(),
        });
        let labels = self.labels.into_iter().map(|l| Found::Label {
            atom: l.atom,
            tag: l.tag,
            text: l.text,
            inside: l.inside.map(Arc::new),
        });
        mol.adopt_compounds(sources.chain(labels).chain(texts).collect());
    }
}

/// The texts on a page that are tagged, each with what the tag says.
fn tagged_texts(obj: &CdxObject, out: &mut Vec<(u32, String)>) {
    for c in &obj.children {
        if c.tag == OBJ_GROUP {
            tagged_texts(c, out);
        } else if c.tag == OBJ_TEXT {
            let tags = c.children.iter().filter(|t| is_tag_named(t, COMPOUND_TAG));
            let values = tags.filter_map(super::cdx_appearance::tag_text).filter_map(|v| without_known_version(&v));
            out.extend(values.map(|value| (c.id, value)));
        }
    }
}

/// The brackets that `fragment` is tagged with, around its atoms, those of `mol` from `first` on.
fn read_brackets(fragment: &CdxObject, first: usize, mol: &mut Molecule) {
    let Some(text) = tag_value(fragment, BRACKETS_TAG) else { return };
    let Ok(brackets) = serde_json::from_str::<Vec<Bracket>>(&cdx::decode_tag_text(&text)) else { return };
    for b in brackets {
        let atoms = b.atoms.iter().filter_map(|&k| mol.atoms.get(first + k as usize)).map(|a| a.id);
        let atoms = bracket::atoms_for_selection(mol, &atoms.collect());
        if !atoms.is_empty() {
            mol.push_object(PageObject::Bracket(Bracket { atoms, source: None, ..b }));
        }
    }
}

#[cfg(test)]
mod tests;
