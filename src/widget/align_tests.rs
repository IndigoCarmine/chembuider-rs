//! The structures of a reaction laid alike ([`Molecule::align_reaction`]).

use super::ChemStructEditor;
use super::layout::Ruler;
use crate::molecule::reaction_cleanup::Bounds;
use crate::molecule::{ArrowKind, BondOrder, BondStereo, Molecule, PageObject, Straighten};
use std::collections::HashMap;

/// A structure being drawn, by the names of its atoms.
#[derive(Default)]
struct Sketch {
    mol: Molecule,
    ids: HashMap<String, u32>,
}

impl Sketch {
    fn atom(mut self, name: &str, element: &str, pos: [f32; 2]) -> Self {
        let id = self.mol.add_atom(element.into(), pos, 0);
        self.ids.insert(name.into(), id);
        self
    }

    fn pos(&self, name: &str) -> [f32; 2] {
        self.mol.atom_by_id(self.ids[name]).unwrap().pos
    }

    fn bond(mut self, a: &str, b: &str, order: BondOrder) -> Self {
        self.mol.add_bond(self.ids[a], self.ids[b], order);
        self
    }

    /// An atom on another, in this direction (degrees, down the page).
    fn on(self, from: &str, name: &str, element: &str, degrees: f32, order: BondOrder) -> Self {
        let [x, y] = self.pos(from);
        let (sin, cos) = degrees.to_radians().sin_cos();
        self.atom(name, element, [x + 1.5 * cos, y + 1.5 * sin]).bond(from, name, order)
    }

    /// A benzene ring named `r` 0 to 5, round the page from the right, its middle at `middle`.
    fn ring(mut self, r: &str, middle: [f32; 2]) -> Self {
        for k in 0..6 {
            let (sin, cos) = (60.0 * k as f32).to_radians().sin_cos();
            self = self.atom(&format!("{r}{k}"), "C", [middle[0] + 1.5 * cos, middle[1] + 1.5 * sin]);
        }
        for k in 0..6 {
            let order = if k % 2 == 0 { BondOrder::Double } else { BondOrder::Single };
            self = self.bond(&format!("{r}{k}"), &format!("{r}{}", (k + 1) % 6), order);
        }
        self
    }
}

use BondOrder::{Double, Single};

fn bromoanisole() -> Sketch {
    let ring = Sketch::default().ring("a", [0.0, 0.0]);
    ring.on("a0", "Br", "Br", 0.0, Single).on("a3", "O", "O", 180.0, Single).on("O", "Me", "C", 120.0, Single)
}

fn boronic_acid() -> Sketch {
    let ring = Sketch::default().ring("b", [0.0, 0.0]);
    ring.on("b3", "B", "B", 180.0, Single).on("B", "O1", "O", 120.0, Single).on("B", "O2", "O", -120.0, Single)
}

fn methoxybiphenyl() -> Sketch {
    let ring = Sketch::default().ring("a", [0.0, 0.0]);
    let ring = ring.on("a3", "O", "O", 180.0, Single).on("O", "Me", "C", 120.0, Single).ring("b", [4.5, 0.0]);
    ring.bond("a0", "b3", Single)
}

/// A reaction on the page: the reactants, each turned by so many degrees, the arrow, the products.
struct Page {
    editor: ChemStructEditor,
    /// The atoms of each structure, by name.
    ids: Vec<HashMap<String, u32>>,
}

fn page(steps: Vec<Vec<(Sketch, f32)>>) -> Page {
    let mut editor = ChemStructEditor::default();
    let mut ids = Vec::new();
    let mut x = 0.0;
    let last = steps.len() - 1;
    for (n, side) in steps.into_iter().enumerate() {
        for (sketch, degrees) in side {
            let (sin, cos) = degrees.to_radians().sin_cos();
            let turned: Vec<[f32; 2]> = sketch
                .mol
                .atoms
                .iter()
                .map(|a| [a.pos[0] * cos - a.pos[1] * sin, a.pos[0] * sin + a.pos[1] * cos])
                .collect();
            let left = turned.iter().map(|p| p[0]).fold(f32::INFINITY, f32::min);
            let right = turned.iter().map(|p| p[0]).fold(f32::NEG_INFINITY, f32::max);
            let mut to = HashMap::new();
            for (atom, p) in sketch.mol.atoms.iter().zip(&turned) {
                to.insert(
                    atom.id,
                    editor.molecule.add_atom(atom.element.clone(), [p[0] - left + x, p[1]], atom.charge),
                );
            }
            for b in &sketch.mol.bonds {
                let id = editor.molecule.add_bond(to[&b.begin], to[&b.end], b.order.clone());
                editor.molecule.bond_by_id_mut(id).unwrap().stereo = b.stereo.clone();
            }
            ids.push(sketch.ids.into_iter().map(|(name, id)| (name, to[&id])).collect());
            x += right - left + 2.5;
        }
        if n < last {
            editor.molecule.add_arrow([x, 0.0], [x + 4.0, 0.0], ArrowKind::Reaction);
            x += 6.5;
        }
    }
    Page { editor, ids }
}

impl Page {
    fn pos(&self, structure: usize, name: &str) -> [f32; 2] {
        self.editor.molecule.atom_by_id(self.ids[structure][name]).unwrap().pos
    }

    /// How far these atoms of two structures are from lying on each other after a shift, at most.
    fn apart(&self, a: usize, b: usize, names: &[&str]) -> f32 {
        let n = names.len() as f32;
        let middle = |s: usize| [0, 1].map(|k| names.iter().map(|m| self.pos(s, m)[k]).sum::<f32>() / n);
        let (p, q) = (middle(a), middle(b));
        let off = |name: &&str| {
            let (at, to) = (self.pos(a, name), self.pos(b, name));
            (at[0] - p[0] - to[0] + q[0]).hypot(at[1] - p[1] - to[1] + q[1])
        };
        names.iter().map(off).fold(0.0, f32::max)
    }
}

/// [`ChemStructEditor::align_reactions`]: how many lie alike now, and whether anything moved. For
/// reactions with nothing drawn mirrored.
fn align(editor: &mut ChemStructEditor) -> Option<(usize, bool)> {
    let aligned = editor.align_reactions()?;
    assert_eq!(aligned.unlike, 0, "{aligned:?}");
    Some((aligned.alike, aligned.changed))
}

const RING_A: [&str; 8] = ["a0", "a1", "a2", "a3", "a4", "a5", "O", "Me"];

/// Like [`Page::apart`] for a ring whose upper and lower side cannot be told apart.
fn ring_apart(page: &Page, a: usize, b: usize) -> f32 {
    page.apart(a, b, &["b0", "b3"])
}

/// Suzuki: the product lies as the bromide does and the boronic acid as its ring in the product.
#[test]
fn a_coupling_is_laid_alike() {
    for (second, product) in [(77.0, -48.0), (-130.0, 95.0), (180.0, 170.0), (10.0, -20.0)] {
        let mut p =
            page(vec![vec![(bromoanisole(), 0.0), (boronic_acid(), second)], vec![(methoxybiphenyl(), product)]]);
        let before = p.editor.molecule.clone();
        assert_eq!(align(&mut p.editor), Some((2, true)));
        assert!(p.apart(0, 2, &RING_A) < 0.01, "{product}: {}", p.apart(0, 2, &RING_A));
        assert!(ring_apart(&p, 1, 2) < 0.01, "{second}, {product}");
        for name in ["Br", "O", "a1"] {
            // It may have to give way along the page.
            let was = |name: &str| before.atom_by_id(p.ids[0][name]).unwrap().pos;
            let (now, then) = ([p.pos(0, name), p.pos(0, "a0")], [was(name), was("a0")]);
            for k in 0..2 {
                let off = (now[0][k] - now[1][k]) - (then[0][k] - then[1][k]);
                assert!(off.abs() < 1e-4, "the first reactant is not turned");
            }
        }
        assert_eq!(p.editor.molecule.objects, before.objects, "and the arrow");
        assert_eq!(p.editor.undo_stack.len(), 1);
        let once = p.editor.molecule.clone();
        assert_eq!(align(&mut p.editor), Some((2, false)), "{second}, {product}");
        assert_eq!(p.editor.molecule, once);
        assert!(p.editor.undo());
        assert_eq!(p.editor.molecule, before);
    }
}

fn overlaps(p: &Page) -> bool {
    let m = &p.editor.molecule;
    let rooms: Vec<[f32; 4]> = p
        .ids
        .iter()
        .map(|ids| {
            let at = ids.values().map(|id| m.atom_by_id(*id).unwrap().pos);
            at.fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |r, q| {
                [r[0].min(q[0]), r[1].min(q[1]), r[2].max(q[0]), r[3].max(q[1])]
            })
        })
        .collect();
    let arrow = m.objects.iter().find_map(PageObject::as_arrow).unwrap();
    let on_arrow = rooms.iter().any(|r| r[0] < arrow.head[0] && arrow.tail[0] < r[2]);
    let each = |i: usize, j: usize| {
        let (a, b) = (rooms[i], rooms[j]);
        a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3]
    };
    on_arrow || (0..rooms.len()).any(|i| (0..i).any(|j| each(i, j)))
}

/// What was upright and is long when it lies makes room for itself.
#[test]
fn what_would_overlap_is_moved_apart() {
    let mut p = page(vec![vec![(bromoanisole(), 0.0), (boronic_acid(), 90.0)], vec![(methoxybiphenyl(), 90.0)]]);
    assert!(!overlaps(&p));
    align(&mut p.editor);
    assert!(!overlaps(&p));
}

/// A zigzag chain of `n` carbons along the page, with an oxygen at its end.
fn chain(n: usize) -> Sketch {
    let mut s = Sketch::default().atom("0", "C", [0.0, 0.0]);
    for k in 1..n {
        let element = if k + 1 == n { "O" } else { "C" };
        s = s.on(&format!("{}", k - 1), &format!("{k}"), element, if k % 2 == 1 { -30.0 } else { 30.0 }, Single);
    }
    s
}

/// Put `sketch` on the page turned by so many degrees, its box's `corner` (0 to 1 each way) at `at`.
fn put(p: &mut Page, sketch: &Sketch, degrees: f32, corner: [f32; 2], at: [f32; 2]) {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let turned = sketch.mol.atoms.iter().map(|a| [a.pos[0] * cos - a.pos[1] * sin, a.pos[0] * sin + a.pos[1] * cos]);
    let turned: Vec<[f32; 2]> = turned.collect();
    let from = [0, 1].map(|k| {
        let (lo, hi) = turned.iter().fold((f32::MAX, f32::MIN), |(lo, hi), p| (lo.min(p[k]), hi.max(p[k])));
        lo + (hi - lo) * corner[k]
    });
    let mol = &mut p.editor.molecule;
    let ids: HashMap<u32, u32> = (sketch.mol.atoms.iter().zip(&turned))
        .map(|(a, q)| (a.id, mol.add_atom(a.element.clone(), [0, 1].map(|k| q[k] - from[k] + at[k]), 0)))
        .collect();
    for b in &sketch.mol.bonds {
        mol.add_bond(ids[&b.begin], ids[&b.end], b.order.clone());
    }
    p.ids.push(sketch.ids.iter().map(|(name, id)| (name.clone(), ids[id])).collect());
}

/// The boxes of the structures and the arrows as drawn.
fn rooms(p: &Page) -> Vec<Bounds> {
    let mol = &p.editor.molecule;
    let measured = Ruler::new(&p.editor.config.style).measure(mol);
    let atoms = |ids: &HashMap<String, u32>| {
        let points = Bounds::around(ids.values().map(|id| mol.atom_by_id(*id).unwrap().pos)).unwrap();
        ids.values().filter_map(|id| measured.atoms.get(id).copied()).fold(points, Bounds::union)
    };
    let arrows = mol.objects.iter().filter(|o| o.as_arrow().is_some()).map(|o| measured.objects[&o.id()]);
    p.ids.iter().map(atoms).chain(arrows).collect()
}

fn first_overlap(p: &Page) -> Option<(usize, usize)> {
    let rooms = rooms(p);
    let pairs = (0..rooms.len()).flat_map(|i| (0..i).map(move |j| (j, i)));
    pairs.into_iter().find(|&(i, j)| rooms[i].overlaps(&rooms[j]))
}

/// Put `sketch` where `at` first is clear of all there is, out from `t`. Returns that `t`.
fn put_clear(p: &mut Page, sketch: &Sketch, degrees: f32, mut t: f32, by: f32, at: impl Fn(f32) -> [f32; 2]) -> f32 {
    // Boxes with room for a label and an arrow's head, as measuring every try takes long.
    let room = |points: &mut dyn Iterator<Item = [f32; 2]>| {
        let b = Bounds::around(points).unwrap();
        Bounds::new(b.min.map(|v| v - 0.8), b.max.map(|v| v + 0.8))
    };
    let mol = &p.editor.molecule;
    let atoms = p.ids.iter().map(|ids| room(&mut ids.values().map(|id| mol.atom_by_id(*id).unwrap().pos)));
    let there: Vec<Bounds> = atoms.chain(mol.objects.iter().map(|o| room(&mut o.key_points().into_iter()))).collect();
    loop {
        put(p, sketch, degrees, [0.5; 2], at(t));
        let ids: Vec<u32> = p.ids.last().unwrap().values().copied().collect();
        let mol = &mut p.editor.molecule;
        let own = room(&mut ids.iter().map(|id| mol.atom_by_id(*id).unwrap().pos));
        if there.iter().all(|b| !b.overlaps(&own)) {
            return t;
        }
        ids.into_iter().for_each(|id| mol.remove_atom(id));
        p.ids.pop();
        t += by;
    }
}

/// With an arrow down the page, or at any slant, what gives way does so along the arrow: it is still
/// beyond the arrow's end, on nothing else, and read as part of the reaction.
#[test]
fn what_gives_way_stays_in_the_reaction() {
    let sides = |p: &Page| {
        let mol = &p.editor.molecule;
        mol.reaction_sides(mol.objects.iter().find_map(PageObject::as_arrow))
    };
    let check = |mut p: Page, what: &str| {
        let was = sides(&p);
        if (was.reactants.len(), was.products.len()) != (p.ids.len() - 1, 1) || first_overlap(&p).is_some() {
            return false;
        }
        let aligned = p.editor.align_reactions().unwrap();
        assert_eq!(aligned.unlike, 0, "{what}");
        assert_eq!(first_overlap(&p), None, "{what}: {:?}", rooms(&p));
        let is = sides(&p);
        let same = |a: &[Vec<u32>], b: &[Vec<u32>]| a.len() == b.len() && a.iter().all(|s| b.contains(s));
        assert!(same(&is.reactants, &was.reactants) && is.products == was.products, "{what}: {was:?} {is:?}");
        let once = p.editor.molecule.clone();
        let again = p.editor.align_reactions().unwrap();
        assert_eq!((again, &p.editor.molecule), (super::Aligned { changed: false, ..aligned }, &once), "{what}");

        aligned.changed
    };
    let empty = || Page { editor: ChemStructEditor::default(), ids: Vec::new() };
    // As found: upright, a downward arrow, and level with its left end just right of the arrow.
    for n in [6, 8, 10] {
        let mut p = empty();
        put(&mut p, &chain(n), 90.0, [0.5, 1.0], [0.0, -0.8]);
        p.editor.molecule.add_arrow([0.0, 0.0], [0.0, 4.0], ArrowKind::Reaction);
        put(&mut p, &chain(n), 0.0, [0.0, 0.0], [0.2, 4.8]);
        assert!(check(p, &format!("{n} atoms")));
    }
    let reagent = Sketch::default().atom("B", "B", [0.0, 0.0]).on("B", "F1", "F", 0.0, Single);
    let reagent = reagent.on("B", "F2", "F", 120.0, Single).on("B", "F3", "F", 240.0, Single);
    let mut seen = 0;
    for slant in (0..360).step_by(15) {
        let (sin, cos) = (slant as f32).to_radians().sin_cos();
        let on = |t: f32, s: f32| [t * cos - s * sin, t * sin + s * cos];
        for (first, second) in [(0.0, 90.0), (90.0, 0.0), (30.0, 170.0), (-80.0, 45.0)] {
            for aside in [-1.0, 0.0, 1.0] {
                for more in [false, true] {
                    let mut p = empty();
                    p.editor.molecule.add_arrow([0.0, 0.0], on(4.0, 0.0), ArrowKind::Reaction);
                    // The nearest place clear of the arrow, on its line or to a side of it.
                    let at = |t: f32| on(t, aside);
                    let t = put_clear(&mut p, &chain(7), first, -0.5, -0.25, at);
                    if more {
                        put_clear(&mut p, &reagent, 20.0, t, -0.25, at);
                    }
                    put_clear(&mut p, &chain(7), second, 4.5, 0.25, at);
                    seen += usize::from(check(p, &format!("{slant}, {first}, {second}, {aside}, {more}")));
                }
            }
        }
    }
    assert!(seen > 400, "{seen}");
}

/// Acetic acid + ethanol: each oxygen by what it is, and the ethanol in what is left.
#[test]
fn an_ester_is_laid_alike() {
    let acid = Sketch::default().atom("C1", "C", [0.0, 0.0]).on("C1", "C2", "C", -30.0, Single);
    let acid = acid.on("C2", "=O", "O", -90.0, Double).on("C2", "O", "O", 30.0, Single);
    let ethanol = Sketch::default().atom("O", "O", [0.0, 0.0]).on("O", "C3", "C", -30.0, Single);
    let ethanol = ethanol.on("C3", "C4", "C", 30.0, Single);
    let ester = Sketch::default().atom("C1", "C", [0.0, 0.0]).on("C1", "C2", "C", -30.0, Single);
    let ester = ester.on("C2", "=O", "O", -90.0, Double).on("C2", "O", "O", 30.0, Single);
    let ester = ester.on("O", "C3", "C", -30.0, Single).on("C3", "C4", "C", 30.0, Single);
    let mut p = page(vec![vec![(acid, 15.0), (ethanol, 100.0)], vec![(ester, -70.0)]]);
    // The oxygen goes with one of them; two atoms of the ethanol are left, which is too few.
    assert_eq!(align(&mut p.editor), Some((1, true)));
    assert!(p.apart(0, 2, &["C1", "C2", "=O", "O"]) < 0.01);
}

/// Part of the structures of the quinazolinedione synthesis: the ring and the two carbonyls.
fn aminobenzoic_acid() -> Sketch {
    let ring = Sketch::default().ring("a", [0.0, 0.0]).on("a0", "N", "N", 0.0, Single);
    ring.on("a5", "C", "C", -60.0, Single).on("C", "=O", "O", -120.0, Double).on("C", "O", "O", 0.0, Single)
}

fn quinazolinedione() -> Sketch {
    let ring = Sketch::default().ring("a", [0.0, 0.0]).on("a0", "N", "N", 0.0, Single);
    let ring =
        ring.on("a5", "C", "C", -60.0, Single).on("C", "=O", "O", -120.0, Double).on("C", "N3", "N", 0.0, Single);
    ring.on("N3", "C2", "C", 60.0, Single).on("C2", "O2", "O", 0.0, Double).bond("C2", "N", Single)
}

#[test]
fn a_ring_closure_is_laid_alike() {
    let urea = Sketch::default().atom("C2", "C", [0.0, 0.0]).on("C2", "O2", "O", -90.0, Double);
    let urea = urea.on("C2", "N", "N", 30.0, Single).on("C2", "N3", "N", 150.0, Single);
    for (second, product) in [(0.0, 40.0), (50.0, -160.0)] {
        let urea = Sketch { mol: urea.mol.clone(), ids: urea.ids.clone() };
        let mut p = page(vec![vec![(aminobenzoic_acid(), 0.0), (urea, second)], vec![(quinazolinedione(), product)]]);
        assert_eq!(align(&mut p.editor), Some((2, true)));
        // The acid has one nitrogen of the ring closed; the other, the carbon and its oxygen are the
        // urea's.
        assert!(p.apart(1, 2, &["C2", "O2"]) < 0.01);
        assert!(p.apart(0, 2, &["a0", "a1", "a2", "a3", "a4", "a5", "N", "C", "=O"]) < 0.01);
    }
}

/// A reagent that is not in the product stays as it is, and one drawn as a label has no counterpart.
#[test]
fn a_reagent_is_left_alone() {
    let base =
        Sketch::default().atom("N", "N", [0.0, 0.0]).on("N", "C1", "C", 20.0, Single).on("N", "C2", "C", 140.0, Single);
    let base = base.on("N", "C3", "C", 260.0, Single).on("C1", "C4", "C", 80.0, Single);
    let base = base.on("C2", "C5", "C", 200.0, Single).on("C3", "C6", "C", 320.0, Single);
    let label = Sketch::default().atom("Pd", "Pd(PPh_3)_4", [0.0, 0.0]);
    let mut p = page(vec![
        vec![(bromoanisole(), 0.0), (boronic_acid(), 77.0), (base, 0.0), (label, 0.0)],
        vec![(methoxybiphenyl(), 50.0)],
    ]);
    let before = p.editor.molecule.clone();
    assert_eq!(align(&mut p.editor), Some((2, true)));
    let shape = |m: &Molecule| {
        let [a, b] = ["N", "C4"].map(|n| m.atom_by_id(p.ids[2][n]).unwrap().pos);
        [a[0] - b[0], a[1] - b[1]]
    };
    let (was, is) = (shape(&before), shape(&p.editor.molecule));
    assert!((was[0] - is[0]).abs() < 1e-4 && (was[1] - is[1]).abs() < 1e-4, "{was:?} {is:?}");
}

/// Two of the same make a symmetric product: the first as its half, the second as the other one.
#[test]
fn two_equal_reactants_take_the_two_halves() {
    let half = |r: &str| Sketch::default().ring(r, [0.0, 0.0]).on(&format!("{r}0"), "I", "I", 0.0, Single);
    let product = Sketch::default().ring("a", [0.0, 0.0]).ring("b", [4.5, 0.0]).bond("a0", "b3", Single);
    let mut p = page(vec![vec![(half("a"), 0.0), (half("b"), 33.0)], vec![(product, 70.0)]]);
    assert_eq!(align(&mut p.editor), Some((2, true)));
    let slant = |s: usize, a: &str, b: &str| {
        let (p, q) = (p.pos(s, a), p.pos(s, b));
        (q[1] - p[1]).atan2(q[0] - p[0]).to_degrees().rem_euclid(60.0)
    };
    for (what, angle) in [("product", slant(2, "a0", "a1")), ("second", slant(1, "b0", "b1"))] {
        assert!(!(0.1..=59.9).contains(&angle), "{what}: {angle}");
    }
    let once = p.editor.molecule.clone();
    assert_eq!(align(&mut p.editor), Some((2, false)));
    assert_eq!(p.editor.molecule, once);
}

/// B lies as A, and then C as B: B is not turned again.
#[test]
fn steps_are_gone_through_one_by_one() {
    let phenol = || Sketch::default().ring("a", [0.0, 0.0]).on("a3", "O", "O", 180.0, Single);
    let mut p = page(vec![
        vec![(phenol(), 0.0)],
        vec![(phenol().on("O", "Me", "C", 120.0, Single), 80.0)],
        vec![(bromoanisole(), -110.0)],
    ]);
    assert_eq!(align(&mut p.editor), Some((2, true)));
    assert!(p.apart(0, 1, &["a0", "a3", "O"]) < 0.01);
    assert!(p.apart(1, 2, &["a0", "a3", "O", "Me"]) < 0.01);
    // By a selected arrow, that step alone.
    let mut p = page(vec![vec![(phenol(), 0.0)], vec![(phenol(), 80.0)], vec![(bromoanisole(), -110.0)]]);
    let second = p.editor.molecule.objects.iter().filter_map(PageObject::as_arrow).nth(1).unwrap().id;
    let was = p.apart(0, 1, &["a0", "a3", "O"]);
    p.editor.selected_objects.insert(second);
    assert_eq!(align(&mut p.editor), Some((1, true)));
    assert!((p.apart(0, 1, &["a0", "a3", "O"]) - was).abs() < 1e-3);
    assert!(p.apart(1, 2, &["a0", "a3", "O"]) < 0.01);
}

/// A wedge stays on its bond with its end, and the name with its configuration is the same.
#[test]
fn configurations_are_kept() {
    let alcohol = |x: &str| {
        let s = Sketch::default().atom("C1", "C", [0.0, 0.0]).on("C1", "C2", "C", -30.0, Single);
        let s = s.on("C2", "C3", "C", 30.0, Single).on("C3", "C4", "C", -30.0, Single);
        let mut s = s.on("C2", "X", x, -90.0, Single);
        let bond = s.mol.bond_between(s.ids["C2"], s.ids["X"]).unwrap().id;
        s.mol.bond_by_id_mut(bond).unwrap().stereo = BondStereo::WedgeUp;
        s
    };
    let mut p = page(vec![vec![(alcohol("O"), 0.0)], vec![(alcohol("Cl"), 130.0)]]);
    let name = |p: &Page| {
        let ids: Vec<u32> = p.ids[1].values().copied().collect();
        crate::naming::iupac_name(&p.editor.molecule.substructure(&ids)).name().expect("a name").to_string()
    };
    let before = (name(&p), p.editor.molecule.bonds.clone());
    assert!(before.0.contains("(2"), "{}", before.0);
    align(&mut p.editor);
    assert!(p.apart(0, 1, &["C1", "C2", "C3", "C4"]) < 0.01);
    assert_eq!((name(&p), p.editor.molecule.bonds.clone()), before);
}

/// The product drawn as the mirror image: no turn makes the two alike, and none is made for nothing.
#[test]
fn a_mirror_image_is_turned_only_if_that_helps() {
    let acid = aminobenzoic_acid();
    let mut mirrored = aminobenzoic_acid();
    for a in &mut mirrored.mol.atoms {
        a.pos[1] = -a.pos[1];
    }
    let mut p = page(vec![vec![(acid, 0.0)], vec![(mirrored, 0.0)]]);
    let names = ["a0", "a1", "a2", "a3", "a4", "a5", "N", "C", "=O", "O"];
    let before = p.apart(0, 1, &names);
    p.editor.align_reactions();
    assert!(p.apart(0, 1, &names) <= before + 1e-3);
}

/// What is drawn as the mirror image, at whatever angle, is said to be: it is not alike, and is not
/// called so the second time either. With another reactant that does lie alike, both are said.
#[test]
fn a_mirror_image_is_told_from_what_lies_alike() {
    let mirrored = |sketch: Sketch| {
        let mut sketch = sketch;
        sketch.mol.atoms.iter_mut().for_each(|a| a.pos[1] = -a.pos[1]);
        sketch
    };
    for degrees in (0..360).step_by(15) {
        for structure in [aminobenzoic_acid, quinazolinedione] {
            let mut p = page(vec![vec![(structure(), 0.0)], vec![(mirrored(structure()), degrees as f32)]]);
            for press in 1..=2 {
                let aligned = p.editor.align_reactions().unwrap();
                assert_eq!((aligned.alike, aligned.unlike), (0, 1), "{degrees}, press {press}");
                assert!(!aligned.changed || press == 1, "{degrees}");
            }
            // One not mirrored is alike at any angle.
            let mut p = page(vec![vec![(structure(), 0.0)], vec![(structure(), degrees as f32)]]);
            assert_eq!(align(&mut p.editor), Some((1, degrees != 0)));
        }
    }
    let mut p = page(vec![
        vec![(aminobenzoic_acid(), 0.0)],
        vec![(aminobenzoic_acid(), 50.0)],
        vec![(mirrored(aminobenzoic_acid()), 0.0)],
    ]);
    let aligned = p.editor.align_reactions().unwrap();
    assert_eq!((aligned.alike, aligned.unlike, aligned.changed), (1, 1, true));
}

fn triethylamine() -> Sketch {
    let base = Sketch::default().atom("N", "N", [0.0, 0.0]);
    let base = base.on("N", "C1", "C", 20.0, Single).on("C1", "C2", "C", 80.0, Single);
    let base = base.on("N", "C3", "C", 140.0, Single).on("C3", "C4", "C", 200.0, Single);
    base.on("N", "C5", "C", 260.0, Single).on("C5", "C6", "C", 320.0, Single)
}

/// A base or a catalyst drawn first is no reference: the first reactant that is in the product is, in
/// the clean-up as well. The one drawn first is not turned.
#[test]
fn what_is_not_in_the_product_is_no_reference() {
    let catalyst = || Sketch::default().atom("Pd", "Pd(PPh_3)_4", [0.0, 0.0]);
    for before in 1..=2 {
        for clean_up in [false, true] {
            let mut left = vec![(triethylamine(), 40.0), (catalyst(), 0.0)];
            left.truncate(before);
            left.extend([(bromoanisole(), 0.0), (boronic_acid(), 77.0)]);
            let mut p = page(vec![left, vec![(methoxybiphenyl(), -48.0)]]);
            let (reference, product) = (before, before + 2);
            let slant = |p: &Page, s: usize, a: &str, b: &str| {
                let (a, b) = (p.pos(s, a), p.pos(s, b));
                (b[1] - a[1]).atan2(b[0] - a[0])
            };
            let was = [slant(&p, 0, "N", "C1"), slant(&p, reference, "Br", "O")];
            let once = |p: &mut Page| {
                if clean_up { p.editor.cleanup_reaction() } else { p.editor.align_reactions().unwrap().changed }
            };
            assert!(once(&mut p));
            assert!(p.apart(reference, product, &RING_A) < 0.1, "{before}, {clean_up}");
            assert!(ring_apart(&p, reference + 1, product) < 0.1, "{before}, {clean_up}");
            if clean_up {
                let (a, b) = (p.pos(reference, "Br"), p.pos(reference, "a0"));
                assert!((a[1] - b[1]).abs() < 1e-3, "the reference is put straight");
            } else {
                let is = [slant(&p, 0, "N", "C1"), slant(&p, reference, "Br", "O")];
                assert!(was.iter().zip(is).all(|(a, b)| (a - b).abs() < 1e-3), "{before}: {was:?} {is:?}");
                assert!(!once(&mut p), "{before}: a second time");
            }
        }
    }
}

/// The reaction clean-up does the same to what it redraws, the first reactant straight by the rule
/// of any clean-up, and a second one changes nothing.
#[test]
fn the_reaction_clean_up_lays_alike() {
    for straighten in [Straighten::Level, Straighten::Off] {
        let mut p = page(vec![vec![(bromoanisole(), 12.0), (boronic_acid(), 77.0)], vec![(methoxybiphenyl(), -48.0)]]);
        p.editor.straighten = straighten;
        assert!(p.editor.cleanup_reaction());
        assert!(p.apart(0, 2, &RING_A) < 0.1, "{straighten:?}: {}", p.apart(0, 2, &RING_A));
        assert!(ring_apart(&p, 1, 2) < 0.1, "{straighten:?}");
        assert!(!overlaps(&p), "{straighten:?}");
        let level = {
            let (a, b) = (p.pos(0, "Br"), p.pos(0, "a0"));
            (a[1] - b[1]).abs()
        };
        assert_eq!(level < 1e-3, straighten == Straighten::Level, "{straighten:?}: {level}");
        assert_eq!(p.editor.undo_stack.len(), 1);
        let once = p.editor.molecule.clone();
        p.editor.cleanup_reaction();
        let moved = once.atoms.iter().zip(&p.editor.molecule.atoms);
        let most = moved.map(|(a, b)| (a.pos[0] - b.pos[0]).hypot(a.pos[1] - b.pos[1])).fold(0.0, f32::max);
        assert!(most < 0.02, "{straighten:?}: {most} the second time");
    }
}

/// Whatever way the arrow runs, a second clean-up changes nothing: the first leaves every structure
/// where it is read as part of the reaction still, and laid alike.
#[test]
fn the_reaction_clean_up_is_done_at_once_at_any_slant() {
    let mut wrong = Vec::new();
    for slant in (-90..=180).step_by(10).chain([5, 15, 25, 35, 45, 135]) {
        let (sin, cos) = (slant as f32).to_radians().sin_cos();
        for (space, length) in [(1.5, 4.0), (3.0, 6.0)] {
            for others in 0..=2 {
                let mut p = Page { editor: ChemStructEditor::default(), ids: Vec::new() };
                p.editor.molecule.add_arrow([0.0, 0.0], [length * cos, length * sin], ArrowKind::Reaction);
                let at = |t: f32| [t * cos, t * sin];
                let mut t = 0.0;
                let reactants = [(boronic_acid(), 77.0), (bromoanisole(), 12.0), (triethylamine(), 30.0)];
                for (sketch, degrees) in reactants.into_iter().take(others + 1) {
                    t = put_clear(&mut p, &sketch, degrees, t, -0.25, at) - space;
                }
                put_clear(&mut p, &methoxybiphenyl(), -48.0, length, 0.25, at);
                let what = format!("{slant} degrees, {space}, {} reactants", others + 1);
                let sides = |p: &Page| {
                    let mol = &p.editor.molecule;
                    let mut sides = mol.reaction_sides(mol.objects.iter().find_map(PageObject::as_arrow));
                    sides.reactants.sort();
                    sides
                };
                let was = sides(&p);
                assert_eq!((was.reactants.len(), was.products.len()), (others + 1, 1), "{what}");
                assert!(p.editor.cleanup_reaction(), "{what}");
                let once = p.editor.molecule.clone();
                if sides(&p) != was {
                    wrong.push(format!("{what}: read otherwise"));
                }
                if let Some(two) = first_overlap(&p) {
                    wrong.push(format!("{what}: {two:?} overlap"));
                }
                p.editor.cleanup_reaction();
                let moved = once.atoms.iter().zip(&p.editor.molecule.atoms);
                let most = moved.map(|(a, b)| (a.pos[0] - b.pos[0]).hypot(a.pos[1] - b.pos[1])).fold(0.0, f32::max);
                if most > 0.02 {
                    wrong.push(format!("{what}: {most} the second time"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}:\n{}", wrong.len(), wrong.join("\n"));
}

/// What goes in and comes out again is laid as it is once cleaned up, not as it was drawn.
#[test]
fn the_reaction_clean_up_lays_a_second_product_at_once() {
    let mut p = page(vec![
        vec![(bromoanisole(), 12.0), (boronic_acid(), 77.0), (triethylamine(), 40.0)],
        vec![(methoxybiphenyl(), -48.0), (triethylamine(), -70.0)],
    ]);
    assert!(p.editor.cleanup_reaction());
    let once = p.editor.molecule.clone();
    p.editor.cleanup_reaction();
    for (a, b) in once.atoms.iter().zip(&p.editor.molecule.atoms) {
        assert!((a.pos[0] - b.pos[0]).hypot(a.pos[1] - b.pos[1]) < 0.02, "{a:?} {b:?}");
    }
}

/// Of steps whose arrows run at different slants the clean-up loses nothing either.
#[test]
fn the_reaction_clean_up_keeps_each_step_of_a_bent_scheme() {
    for slants in [[0, 40], [30, 0], [35, -35], [-20, 70], [80, 20], [45, 45]] {
        let mut p = Page { editor: ChemStructEditor::default(), ids: Vec::new() };
        let mut at = [0.0, 0.0];
        put(&mut p, &bromoanisole(), 12.0, [0.5; 2], at);
        for (slant, product) in slants.into_iter().zip([-48.0, 70.0]) {
            let (sin, cos) = (slant as f32).to_radians().sin_cos();
            let on = |from: [f32; 2], t: f32| [from[0] + t * cos, from[1] + t * sin];
            let tail = on(at, 7.0);
            p.editor.molecule.add_arrow(tail, on(tail, 4.0), ArrowKind::Reaction);
            at = on(tail, 11.0);
            put(&mut p, &methoxybiphenyl(), product, [0.5; 2], at);
        }
        let read = |p: &Page| {
            let arrows = p.editor.molecule.objects.iter().filter_map(PageObject::as_arrow);
            arrows.map(|a| p.editor.molecule.reaction_sides(Some(a))).collect::<Vec<_>>()
        };
        let was = read(&p);
        assert!(was.iter().all(|s| !s.reactants.is_empty() && !s.products.is_empty()), "{slants:?}: {was:?}");
        p.editor.cleanup_reaction();
        assert_eq!(read(&p), was, "{slants:?}");
        assert_eq!(first_overlap(&p), None, "{slants:?}");
    }
}

#[test]
fn without_a_reaction_there_is_nothing_to_lay() {
    let mut p = page(vec![vec![(bromoanisole(), 0.0), (boronic_acid(), 10.0)]]);
    assert_eq!(align(&mut p.editor), None);
    p.editor.molecule.add_arrow([90.0, 0.0], [94.0, 0.0], ArrowKind::Reaction);
    assert_eq!(align(&mut p.editor), None, "nothing after its head");
    assert!(p.editor.undo_stack.is_empty());
}

/// Large structures full of the same ring do not keep the window waiting: the search has an end, and
/// what it has found by then is taken.
#[test]
fn a_large_structure_is_searched_for_a_bounded_time() {
    let sheet = |n: usize| {
        let mut mol = Molecule::default();
        for row in 0..n {
            for column in 0..n {
                let middle = [(column as f32 + row as f32 * 0.5) * 2.598, row as f32 * 2.25];
                let corner = |k: usize| {
                    let (sin, cos) = (60.0 * k as f32 + 30.0).to_radians().sin_cos();
                    [middle[0] + 1.5 * cos, middle[1] + 1.5 * sin]
                };
                let ids: Vec<u32> = (0..6)
                    .map(|k| {
                        mol.find_atom_near(corner(k), 0.4).unwrap_or_else(|| mol.add_atom("C".into(), corner(k), 0))
                    })
                    .collect();
                for k in 0..6 {
                    if mol.bond_between(ids[k], ids[(k + 1) % 6]).is_none() {
                        mol.add_bond(ids[k], ids[(k + 1) % 6], Single);
                    }
                }
            }
        }
        Sketch { mol, ids: HashMap::new() }
    };
    let (a, b) = (sheet(8), sheet(8));
    let atoms = a.mol.atoms.len();
    assert!(atoms > 150);
    let mut p = page(vec![vec![(a, 0.0)], vec![(b, 25.0)]]);
    let begun = std::time::Instant::now();
    assert_eq!(align(&mut p.editor), Some((1, true)));
    println!("{atoms} atoms each: {:?}", begun.elapsed());
    assert!(begun.elapsed().as_secs() < 20, "{:?}", begun.elapsed());
}
