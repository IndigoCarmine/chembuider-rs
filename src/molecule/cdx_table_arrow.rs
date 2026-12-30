//! Which arrow a reaction table is of ([`ReactionTable::arrow`]) in a ChemDraw document.
//!
//! ChemDraw's grid does not name its arrow. A reader has the reaction step that the grid's fragments take part
//! in, where the document has one, and else the arrow nearest to the table: with several reactions on a page
//! that can be another's, and the table then shows its rows. So where the nearest arrow is not the table's own,
//! both are marked with an object tag, [`ARROW_TAG`], that holds the same key: the arrow's object, and the
//! grid's first header (in a component, where ChemDraw keeps tags of its own, as
//! [`cdx_table`](super::cdx_table) marks a column):
//!
//! ```text
//! <arrow id="7" …><objecttag … Name="ChemBuilder/TableArrow" Value="arrow=9c4f01d2a77b3e10"/></arrow>
//! <stoichiometrygrid id="9" …><sgcomponent id="1" ComponentIsHeader="yes" …>
//!   … <objecttag … Name="ChemBuilder/TableArrow" Value="arrow=9c4f01d2a77b3e10 ends=3.125,-24,7.125,-24"/>
//! ```
//!
//! The key is no object id: ChemDraw gives ids anew when it saves, and does not know of one inside a tag, so
//! that it could name another arrow afterwards. `ends` is the arrow's tail and head from the grid's corner, in
//! molecule units. A document whose tables are all nearest to their own arrow has no such tag.
//!
//! **Reading** takes, for a grid with the tag ([`link`]), the first of these that there is:
//!
//! 1. the arrow with the grid's key, wherever it was moved and however it was scaled;
//! 2. of several (an arrow that was copied), or where none has the key and only among those without another's,
//!    the one at `ends`;
//! 3. among the same, the only one whose reaction has the very structures that are the grid's columns.
//!
//! Where that tells none, the arrow is gone (`ReactionTable::ARROW_GONE`): the table keeps the columns it has in
//! the file, and is not given to another arrow. Saved again, its tag says `arrow=none`. A grid without the tag,
//! or with one that does not read, is read as ever.

use std::collections::{HashMap, HashSet};

use super::Molecule;
use super::cdx_appearance::{is_tag_named, object_tag, tag_named, tag_text, without_known_version};
use super::cdx_codec::CdxObject;
use super::cdx_table;
use super::page::{PageArrow, PageObject, ReactionTable};

/// The name of the tag of an arrow that is not the nearest to its table, and of that table's grid.
pub(crate) const ARROW_TAG: &str = "ChemBuilder/TableArrow";

/// The key of a table whose arrow is gone, which no arrow has.
const NO_KEY: &str = "none";

/// How far off `ends` an arrow may be, in molecule units: what both files' rounding makes of it.
const NEAR: f32 = 0.02;

const OBJ_ARROW: u16 = 0x8021;

/// The arrows and tables of a drawing that have to be marked.
pub(crate) struct Marks {
    /// The key of each arrow that is marked.
    keys: HashMap<u32, String>,
}

impl Marks {
    pub fn of(mol: &Molecule) -> Self {
        let tables = mol.objects.iter().filter_map(PageObject::as_table);
        let told: HashSet<u32> = tables.filter_map(|t| told_arrow(mol, t)).map(|a| a.id).collect();
        if told.is_empty() {
            return Self { keys: HashMap::new() };
        }
        let drawing = drawing_hash(mol);
        let key = |id: u32| (id, format!("{:016x}", fnv(drawing, &id.to_le_bytes())));
        Self { keys: told.into_iter().map(key).collect() }
    }

    /// Mark the ChemDraw objects of `arrow`, or take off the mark they had.
    pub fn mark_arrow(&self, objects: &mut [CdxObject], arrow: &PageArrow, next: &mut u32) {
        objects.iter_mut().for_each(unmark);
        let Some(key) = self.keys.get(&arrow.id) else { return };
        // The arrow itself, not the graphic it supersedes, which ChemDraw makes anew.
        let at = objects.iter().position(|o| o.tag == OBJ_ARROW).unwrap_or(0);
        if let Some(object) = objects.get_mut(at) {
            *next += 1;
            object.children.push(object_tag(*next, ARROW_TAG, Some(&format!("arrow={key}"))));
        }
    }

    /// Mark the grid of `table`, or take off the mark it had.
    pub fn mark_grid(&self, grid: &mut CdxObject, mol: &Molecule, table: &ReactionTable, next: &mut u32) {
        grid.children.iter_mut().for_each(unmark);
        let value = if table.arrow == Some(ReactionTable::ARROW_GONE) {
            format!("arrow={NO_KEY}")
        } else {
            let Some(arrow) = told_arrow(mol, table) else { return };
            let ends = ends_from(table, arrow).map(|v| ((v * 1000.0).round() / 1000.0).to_string());
            format!("arrow={} ends={}", self.keys[&arrow.id], ends.join(","))
        };
        if let Some(header) = cdx_table::first_header(grid) {
            *next += 1;
            header.children.push(object_tag(*next, ARROW_TAG, Some(&value)));
        }
    }
}

fn unmark(object: &mut CdxObject) {
    object.children.retain(|c| !is_tag_named(c, ARROW_TAG));
}

/// The arrow of `table`, where a reader would not surely find it by itself.
fn told_arrow<'a>(mol: &'a Molecule, table: &ReactionTable) -> Option<&'a PageArrow> {
    let own = mol.object_by_id(table.arrow?)?.as_arrow()?;
    (!mol.is_clearly_nearest(table, own)).then_some(own)
}

/// The tail and the head of `arrow` from the corner of `table`.
fn ends_from(table: &ReactionTable, arrow: &PageArrow) -> [f32; 4] {
    let [x, y] = table.pos;
    [arrow.tail[0] - x, arrow.tail[1] - y, arrow.head[0] - x, arrow.head[1] - y]
}

/// FNV-1a: the same on every system and in every version.
fn fnv(hash: u64, bytes: &[u8]) -> u64 {
    bytes.iter().fold(hash, |h, &b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3))
}

/// What tells this drawing from others, so that one pasted into it brings other keys along.
fn drawing_hash(mol: &Molecule) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325;
    let mut point = |p: [f32; 2]| hash = p.iter().fold(hash, |h, v| fnv(h, &v.to_bits().to_le_bytes()));
    mol.atoms.iter().for_each(|a| point(a.pos));
    for object in &mol.objects {
        object.key_points().into_iter().for_each(&mut point);
    }
    for atom in &mol.atoms {
        hash = fnv(hash, atom.element.as_bytes());
    }
    hash
}

/// What the tag of a grid says.
struct Told {
    key: String,
    ends: Option<[f32; 4]>,
}

/// What the tag on `object` says; `None` without one that reads.
fn told(object: &CdxObject) -> Option<Told> {
    let value = without_known_version(&tag_text(tag_named(object, ARROW_TAG)?)?)?;
    let word = |name: &str| value.split_whitespace().find_map(|w| w.strip_prefix(name)?.strip_prefix('='));
    let ends = word("ends").and_then(|v| {
        let ends: Vec<f32> = v.split(',').map(|v| v.parse().ok()).collect::<Option<_>>()?;
        <[f32; 4]>::try_from(ends).ok().filter(|e| e.iter().all(|v| v.is_finite()))
    });
    Some(Told { key: word("arrow")?.to_string(), ends })
}

/// Tie each table of `mol` whose grid is marked to its arrow. `objects` are those of the document's pages, and
/// `object_of` has what each of them was read as.
pub(crate) fn link(mol: &mut Molecule, objects: &[&CdxObject], object_of: &HashMap<u32, u32>) {
    let of_grid = |o: &&CdxObject| o.tag == cdx_table::OBJ_STOICHIOMETRY_GRID;
    let grids: HashMap<u32, Told> = objects
        .iter()
        .copied()
        .filter(of_grid)
        .filter_map(|grid| Some((*object_of.get(&grid.id)?, grid.children.iter().find_map(told)?)))
        .collect();
    if grids.is_empty() {
        return;
    }
    let keys: HashMap<u32, String> =
        objects.iter().filter(|o| !of_grid(o)).filter_map(|o| Some((*object_of.get(&o.id)?, told(o)?.key))).collect();
    for i in 0..mol.objects.len() {
        let PageObject::Table(table) = &mol.objects[i] else { continue };
        let Some(told) = grids.get(&table.id) else { continue };
        let arrow = find(mol, table, told, &keys).unwrap_or(ReactionTable::ARROW_GONE);
        if let PageObject::Table(table) = &mut mol.objects[i] {
            table.arrow = Some(arrow);
        }
    }
}

/// The arrow that `told` is of; `keys` has those of the arrows that are marked.
fn find(mol: &Molecule, table: &ReactionTable, told: &Told, keys: &HashMap<u32, String>) -> Option<u32> {
    let mut among: Vec<&PageArrow> = mol.arrows().filter(|a| keys.get(&a.id) == Some(&told.key)).collect();
    if let [arrow] = among[..] {
        return Some(arrow.id);
    }
    if among.is_empty() {
        among = mol.arrows().filter(|a| !keys.contains_key(&a.id)).collect();
    }
    let at_ends = told.ends.and_then(|ends| {
        let off = |a: &PageArrow| ends_from(table, a).iter().zip(ends).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
        let nearest = among.iter().map(|a| (off(a), a.id)).min_by(|a, b| a.0.total_cmp(&b.0))?;
        (nearest.0 <= NEAR).then_some(nearest.1)
    });
    at_ends.or_else(|| {
        let columns = mol.kept_columns(table);
        let whole = table.reactants.iter().chain(&table.products).all(|e| e.atom.is_some());
        if !whole || columns.reactants.is_empty() || columns.products.is_empty() {
            return None;
        }
        let set = |side: Vec<Vec<u32>>| side.into_iter().collect::<HashSet<_>>();
        let (reactants, products) = (set(columns.reactants), set(columns.products));
        let mut same = among.into_iter().filter(|a| {
            let sides = mol.reaction_sides(Some(a));
            set(sides.reactants) == reactants && set(sides.products) == products
        });
        same.next().filter(|_| same.next().is_none()).map(|a| a.id)
    })
}

#[cfg(test)]
mod tests;
