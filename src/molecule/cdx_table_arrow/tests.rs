use std::collections::HashSet;

use super::*;
use crate::molecule::cdx::{
    OBJ_PAGE, PROP_2D_POSITION, PROP_BOUNDING_BOX, cdxml_document, cdxml_of_document, merge_into_cdx,
    molecule_to_cdx_document, molecule_to_cdxml, read_cdx, read_cdxml,
};
use crate::molecule::cdx_codec;
use crate::molecule::reaction_table::{TableState, edit_cell, new_table};
use crate::molecule::{ArrowKind, BondOrder};
use crate::reaction::edit::CellRef;
use crate::reaction::table::BlockKind;

const PROP_SUPERSEDED_BY: u16 = 0x0013;
/// What names an object by its id: a column's fragment and a bond's ends.
const REFERENCES: [u16; 3] = [0x1208, 0x0604, 0x0605];
/// Head, tail, centre and the two axes of an arrow.
const PROPS_3D: [u16; 5] = [0x0207, 0x0208, 0x020D, 0x020E, 0x020F];

fn chain(m: &mut Molecule, at: [f32; 2], elements: &[&str]) {
    let add = |(i, e): (usize, &&str)| m.add_atom(e.to_string(), [at[0] + 1.3 * i as f32, at[1]], 0);
    let ids: Vec<u32> = elements.iter().enumerate().map(add).collect();
    for w in ids.windows(2) {
        m.add_bond(w[0], w[1], BondOrder::Single);
    }
}

/// Two reactions far enough on the page not to be moved onto it, one under the other: ethane to propane with a reagent in text, and methanol to ethanol.
fn reactions() -> (Molecule, [u32; 2]) {
    let mut m = Molecule::default();
    chain(&mut m, [8.0, 8.0], &["C", "C"]);
    let upper = m.add_arrow([12.0, 8.0], [18.0, 8.0], ArrowKind::Reaction);
    m.add_text([12.5, 7.0], "K2CO3 (2 eq)");
    chain(&mut m, [20.0, 8.0], &["C", "C", "C"]);
    chain(&mut m, [8.0, 20.0], &["C", "O"]);
    let lower = m.add_arrow([12.0, 20.0], [18.0, 20.0], ArrowKind::Reaction);
    chain(&mut m, [20.0, 20.0], &["C", "C", "O"]);
    (m, [upper, lower])
}

/// The table of `arrow` with its corner at `pos` and a mass typed in it.
fn add_table(m: &mut Molecule, arrow: u32, pos: [f32; 2]) {
    let table = ReactionTable { pos, ..new_table(m, Some(arrow)).unwrap() };
    let table = edit_cell(m, &table, CellRef::new(BlockKind::Reactants, 0, 4), "150 mg").unwrap().unwrap();
    m.push_object(PageObject::Table(table));
}

/// [`reactions`] with the table of the upper one under the lower one.
fn far_table() -> Molecule {
    let (mut m, [upper, _]) = reactions();
    add_table(&mut m, upper, [8.0, 23.0]);
    m
}

type Rows = (Vec<String>, Vec<String>);

/// The formulas of the reactants and of the products of each table.
fn rows(m: &Molecule) -> Vec<Rows> {
    m.objects.iter().filter_map(PageObject::as_table).map(|t| TableState::of(m, t).formulas()).collect()
}

fn row(reactants: &[&str], products: &[&str]) -> Rows {
    let all = |v: &[&str]| v.iter().map(|s| s.to_string()).collect();
    (all(reactants), all(products))
}

fn upper() -> Rows {
    row(&["C2H6", "CK2O3"], &["C3H8"])
}

fn lower() -> Rows {
    row(&["CH4O"], &["C2H6O"])
}

fn table(m: &Molecule) -> &ReactionTable {
    m.objects.iter().find_map(PageObject::as_table).unwrap()
}

/// The tail's y of the arrow that the first table names; `None` when its arrow is gone.
fn bound(m: &Molecule) -> Option<f32> {
    let arrow = table(m).arrow.expect("the file says which");
    (arrow != ReactionTable::ARROW_GONE).then(|| m.object_by_id(arrow).unwrap().as_arrow().unwrap().tail[1])
}

fn mass(m: &Molecule) -> Option<f64> {
    TableState::of(m, table(m)).reactants[0].sample_mass
}

/// The document of `m` after `change`, read from CDX and from CDXML.
fn reread(m: &Molecule, change: impl Fn(&mut CdxObject)) -> [Molecule; 2] {
    let mut cdx = cdx_codec::parse(&molecule_to_cdx_document(m)).unwrap();
    let mut cdxml = cdxml_document(&molecule_to_cdxml(m)).unwrap();
    change(&mut cdx);
    change(&mut cdxml);
    let imports = [read_cdx(&cdx_codec::write(&cdx)), read_cdxml(&cdxml_of_document(&cdxml))];
    imports.map(|import| import.unwrap().molecule)
}

fn walk(o: &mut CdxObject, f: &mut impl FnMut(&mut CdxObject)) {
    f(o);
    o.children.iter_mut().for_each(|c| walk(c, f));
}

fn page(doc: &mut CdxObject) -> &mut Vec<CdxObject> {
    &mut doc.children.iter_mut().find(|c| c.tag == OBJ_PAGE).unwrap().children
}

fn grid(doc: &mut CdxObject) -> &mut CdxObject {
    page(doc).iter_mut().find(|o| o.tag == cdx_table::OBJ_STOICHIOMETRY_GRID).unwrap()
}

fn is_marked(o: &CdxObject) -> bool {
    o.children.iter().any(|c| is_tag_named(c, ARROW_TAG))
}

fn unmark_arrows(doc: &mut CdxObject) {
    page(doc).iter_mut().for_each(unmark);
}

/// Every position in `o` and inside it (CDX units) through `f`.
fn positions(o: &mut CdxObject, f: &impl Fn(i32) -> i32) {
    walk(o, &mut |o| {
        for tag in [PROP_2D_POSITION, PROP_BOUNDING_BOX].into_iter().chain(PROPS_3D) {
            if let Some(v) = o.prop(tag) {
                let v = v.as_chunks::<4>().0.iter().flat_map(|c| f(i32::from_le_bytes(*c)).to_le_bytes()).collect();
                o.set(tag, v);
            }
        }
    });
}

/// Every id in `doc`, but for those local to a grid, and what names it through `f`.
fn renumber(doc: &mut CdxObject, mut f: impl FnMut(u32) -> u32) {
    let mut ids = HashMap::new();
    walk(doc, &mut |o| {
        if o.id != 0 && ![cdx_table::OBJ_SG_COMPONENT, cdx_table::OBJ_SG_DATUM].contains(&o.tag) {
            let new = f(o.id);
            ids.insert(o.id, new);
            o.id = new;
        }
    });
    walk(doc, &mut |o| {
        for tag in REFERENCES.into_iter().chain([PROP_SUPERSEDED_BY]) {
            if let Some(new) = o.prop_int(tag).and_then(|id| ids.get(&(id as u32))) {
                o.set(tag, new.to_le_bytes().to_vec());
            }
        }
    });
}

/// Take the arrow at place `k`, with the graphic it supersedes, off the page.
fn take_arrow(doc: &mut CdxObject, k: usize) -> Vec<CdxObject> {
    let page = page(doc);
    let id = page.iter().filter(|o| o.tag == OBJ_ARROW).nth(k).unwrap().id;
    let own = |o: &CdxObject| o.id == id || o.prop_int(PROP_SUPERSEDED_BY) == Some(id as i32);
    let (taken, left) = std::mem::take(page).into_iter().partition(own);
    *page = left;
    taken
}

/// As another program may save it: with new ids (the arrows' are each other's), positions to a hundredth of a
/// point, the objects in another order, and what it does not know kept, beside tags of its own.
fn saved_again(doc: &mut CdxObject) {
    let mut max = 0;
    walk(doc, &mut |o| {
        if ![cdx_table::OBJ_SG_COMPONENT, cdx_table::OBJ_SG_DATUM].contains(&o.tag) {
            max = max.max(o.id);
        }
    });
    renumber(doc, |id| max + 1 - id);
    positions(doc, &|v| ((f64::from(v) / 655.36).round() * 655.36).round() as i32);
    page(doc).reverse();
    let header = cdx_table::first_header(grid(doc)).unwrap();
    header.children.insert(0, object_tag(max + 1, "Other/Tag", Some("arrow=1")));
    let arrows = page(doc).iter_mut().filter(|o| o.tag == OBJ_ARROW);
    arrows.zip(max + 2..).for_each(|(o, id)| o.children.insert(0, object_tag(id, "Other/Tag", None)));
}

/// The bug: the table went to the arrow it lies by, and showed the rows of that reaction.
#[test]
fn a_table_by_another_arrow_keeps_its_own_in_a_file() {
    let m = far_table();
    assert_eq!(rows(&m), [upper()]);
    for read in reread(&m, |_| {}) {
        assert_eq!((rows(&read), bound(&read), mass(&read)), (vec![upper()], Some(8.0), Some(0.15)));
    }
    // Without the tags it is read as it always was.
    for read in reread(&m, |doc| walk(doc, &mut unmark)) {
        assert_eq!((table(&read).arrow, rows(&read)), (None, vec![lower()]));
    }
}

#[test]
fn a_table_by_its_own_arrow_is_saved_without_a_tag() {
    let (mut m, arrows) = reactions();
    assert!(!molecule_to_cdxml(&m).contains(ARROW_TAG), "no table");
    add_table(&mut m, arrows[0], [8.0, 10.0]);
    add_table(&mut m, arrows[1], [8.0, 23.0]);
    assert!(!molecule_to_cdxml(&m).contains(ARROW_TAG));
    // The very bytes of tables that name none.
    let named = molecule_to_cdx_document(&m);
    for o in &mut m.objects {
        if let PageObject::Table(t) = o {
            t.arrow = None;
        }
    }
    assert_eq!(named, molecule_to_cdx_document(&m));
}

#[test]
fn the_tags_are_on_the_arrow_and_in_the_grid() {
    let m = far_table();
    let bytes = molecule_to_cdx_document(&m);
    assert_eq!(bytes, molecule_to_cdx_document(&m), "the same every time");
    let mut doc = cdx_codec::parse(&bytes).unwrap();
    let marked: Vec<u16> = page(&mut doc).iter().filter(|o| is_marked(o)).map(|o| o.tag).collect();
    assert_eq!(marked, [OBJ_ARROW], "one arrow, and not its graphic");
    let grid = grid(&mut doc);
    assert_eq!(grid.children.iter().map(is_marked).collect::<Vec<_>>(), [true, false, false, false, false]);
    assert_eq!(told(&grid.children[0]).unwrap().ends, Some([4.0, -15.0, 10.0, -15.0]));
}

#[test]
fn another_programs_save_keeps_the_arrow() {
    for lost in [false, true] {
        let again = reread(&far_table(), |doc| {
            saved_again(doc);
            if lost {
                unmark_arrows(doc);
            }
        });
        for read in again {
            assert_eq!((rows(&read), mass(&read)), (vec![upper()], Some(0.15)), "arrow's tag lost: {lost}");
            assert!((bound(&read).unwrap() - 8.0).abs() < 0.01);
        }
    }
}

/// Moved or made larger, the arrow no longer is where the grid says. It has the key; and where that is lost, the
/// grid's columns are still those of one reaction alone.
#[test]
fn an_arrow_or_table_that_was_moved_or_scaled_is_found() {
    let table = |doc: &mut CdxObject| cdx_table::translate_grid(grid(doc), (3e6, 5e6));
    let arrow = |doc: &mut CdxObject| {
        let mut arrow = take_arrow(doc, 0);
        arrow.iter_mut().for_each(|o| positions(o, &|v| v + 300_000));
        page(doc).extend(arrow);
    };
    let all = |doc: &mut CdxObject| positions(doc, &|v| (f64::from(v) * 1.1) as i32);
    type Change<'a> = (&'a str, &'a dyn Fn(&mut CdxObject));
    let changes: [Change; 3] = [("table", &table), ("arrow", &arrow), ("scale", &all)];
    for (what, change) in changes {
        for lost in [false, true] {
            let read = reread(&far_table(), |doc| {
                change(doc);
                if lost {
                    unmark_arrows(doc);
                }
            });
            for read in read {
                assert!(bound(&read).is_some_and(|y| y < 9.0), "{what}, arrow's tag lost: {lost}");
                assert_eq!(rows(&read)[0].1, upper().1, "{what}, arrow's tag lost: {lost}");
            }
        }
    }
}

/// Its arrow deleted, a table is not given to the one that is left: it keeps its columns, through more saves too.
#[test]
fn a_table_whose_arrow_was_deleted_goes_to_no_other() {
    let kept = |m: &Molecule, how: &str| {
        assert_eq!((rows(m), bound(m), mass(m)), (vec![upper()], None, Some(0.15)), "{how}");
        assert!(m.reaction_table_arrow(table(m)).is_none(), "{how}");
        assert_eq!(m.reaction_table_columns(table(m)), TableState::of(m, table(m)).columns, "{how}");
    };
    for read in reread(&far_table(), |doc| drop(take_arrow(doc, 0))) {
        kept(&read, "read");
        reread(&read, |_| {}).iter().for_each(|again| kept(again, "saved"));
        let merged = merge_into_cdx(&molecule_to_cdx_document(&read), &read);
        kept(&read_cdx(&merged).unwrap().molecule, "saved into its document");
        let atoms = read.atoms.iter().map(|a| a.id).collect();
        let objects = read.objects.iter().map(PageObject::id).collect();
        let (mut other, _) = reactions();
        other.insert(&read.part(&atoms, &objects), [40.0, 0.0]);
        kept(&other, "pasted");
        // A value can be typed in it still.
        let edited = edit_cell(&read, table(&read), CellRef::new(BlockKind::Reactants, 1, 3), "3").unwrap().unwrap();
        let typed = TableState::of(&read, &edited);
        assert_eq!(typed.analysis.reactants[1].equivalents, Some(3.0));
        assert_eq!(typed.formulas(), upper());
    }
    let without_any = |doc: &mut CdxObject| (0..2).for_each(|_| drop(take_arrow(doc, 0)));
    reread(&far_table(), without_any).iter().for_each(|read| kept(read, "no arrow at all"));
}

/// Of an arrow and its copy the table's is the one that is where it was.
#[test]
fn an_arrow_is_told_from_its_copy() {
    for first in [false, true] {
        let read = reread(&far_table(), |doc| {
            let mut copy = CdxObject::new(OBJ_PAGE, 0);
            copy.children = take_arrow(doc, 0);
            let own = copy.children.clone();
            renumber(&mut copy, |id| id + 500);
            positions(&mut copy, &|v| v + 30 * 65536);
            let both = if first { [copy.children, own] } else { [own, copy.children] };
            page(doc).extend(both.into_iter().flatten());
        });
        for read in read {
            assert_eq!((read.arrows().count(), bound(&read)), (3, Some(8.0)), "the copy first: {first}");
        }
    }
}

#[test]
fn an_arrow_may_have_two_tables() {
    let (mut m, arrows) = reactions();
    add_table(&mut m, arrows[0], [8.0, 23.0]);
    add_table(&mut m, arrows[0], [8.0, 33.0]);
    add_table(&mut m, arrows[1], [28.0, 23.0]);
    for read in reread(&m, saved_again) {
        let mut rows = rows(&read);
        rows.sort();
        assert_eq!(rows, [upper(), upper(), lower()]);
    }
}

/// Two arrows in one place are told apart by the key alone.
#[test]
fn arrows_in_one_place_are_told_apart() {
    let (mut m, _) = reactions();
    let twin = m.add_arrow([12.0, 8.0], [18.0, 8.0], ArrowKind::Equilibrium);
    add_table(&mut m, twin, [8.0, 10.0]);
    for change in [|_: &mut CdxObject| {}, saved_again] {
        for read in reread(&m, change) {
            assert_eq!(read.reaction_table_arrow(table(&read)).unwrap().kind, ArrowKind::Equilibrium);
        }
    }
}

/// A drawing put into another by another program, and by this one. Of the same drawing twice the keys are the
/// same, too: where the arrows are decides.
#[test]
fn a_drawing_pasted_into_another_keeps_its_table() {
    let m = far_table();
    let own_each = |read: &Molecule| {
        assert_eq!(rows(read), [upper(), upper()]);
        let arrows: HashSet<_> = read.objects.iter().filter_map(PageObject::as_table).map(|t| t.arrow).collect();
        assert_eq!(arrows.len(), 2);
    };
    for before in [false, true] {
        let read = reread(&m, |doc| {
            let mut pasted = doc.clone();
            renumber(&mut pasted, |id| id + 1000);
            positions(&mut pasted, &|v| v + 600 * 65536);
            let at = if before { 0 } else { page(doc).len() };
            page(doc).splice(at..at, std::mem::take(page(&mut pasted)));
        });
        read.iter().for_each(own_each);
    }
    let mut into = m.clone();
    into.insert(&read_cdx(&molecule_to_cdx_document(&m)).unwrap().molecule, [60.0, 60.0]);
    reread(&into, |_| {}).iter().for_each(own_each);
}

/// Saved into the document it came from, the tags are those of what the drawing is now.
#[test]
fn saving_again_renews_the_tags() {
    let put = |m: &Molecule, pos: [f32; 2]| {
        let mut m = m.clone();
        let upper = m.arrows().next().map(|a| a.id);
        for o in &mut m.objects {
            if let PageObject::Table(t) = o {
                (t.pos, t.arrow) = (pos, upper);
            }
        }
        m
    };
    let tags = |bytes: &[u8]| bytes.windows(ARROW_TAG.len()).filter(|w| *w == ARROW_TAG.as_bytes()).count();
    let mut file = molecule_to_cdx_document(&far_table());
    // As it is; under its own arrow, where it needs none; and off it again.
    for (pos, marked) in [([8.0, 23.0], 2), ([8.0, 10.0], 0), ([8.0, 26.0], 2)] {
        let read = read_cdx(&file).unwrap().molecule;
        file = merge_into_cdx(&file, &put(&read, pos));
        assert_eq!(tags(&file), marked, "{pos:?}");
        assert_eq!(rows(&read_cdx(&file).unwrap().molecule), [upper()], "{pos:?}");
    }
}

/// The intermediate between two steps is of both, and tells no arrow: with its own deleted, the table does not go
/// to the one that is left.
#[test]
fn a_structure_of_two_steps_does_not_tell_the_arrow() {
    let mut m = Molecule::default();
    chain(&mut m, [8.0, 8.0], &["C", "C"]);
    m.add_arrow([12.0, 8.0], [18.0, 8.0], ArrowKind::Reaction);
    chain(&mut m, [20.0, 8.0], &["C", "C", "C"]);
    let second = m.add_arrow([25.0, 8.0], [31.0, 8.0], ArrowKind::Reaction);
    chain(&mut m, [33.0, 8.0], &["C", "O"]);
    add_table(&mut m, second, [8.0, 11.0]);
    let own = row(&["C3H8"], &["CH4O"]);
    for read in reread(&m, saved_again) {
        assert_eq!(rows(&read), std::slice::from_ref(&own));
    }
    for read in reread(&m, |doc| drop(take_arrow(doc, 1))) {
        assert_eq!((rows(&read), bound(&read)), (vec![own.clone()], None));
    }
}

/// A tag that does not read, or is of a later version, is as none; what one says is not believed where nothing
/// bears it out.
#[test]
fn a_tag_that_does_not_read_is_passed_over() {
    let with = |value: &str| {
        reread(&far_table(), |doc| {
            unmark_arrows(doc);
            walk(doc, &mut |o| {
                if is_tag_named(o, ARROW_TAG) {
                    *o = object_tag(o.id, ARROW_TAG, Some(value));
                }
            });
        })
    };
    for value in ["", "garbage", "ends=1,2,3,4", "v=2 arrow=1"] {
        with(value).iter().for_each(|read| assert_eq!(table(read).arrow, None, "{value:?}"));
    }
    for value in ["arrow=1", "arrow=1 ends=NaN,0,0,0", "arrow=1 ends=1,2,3", "arrow=1 ends=900,2,3,4"] {
        with(value).iter().for_each(|read| assert_eq!(rows(read), [upper()], "{value:?}"));
    }
}
