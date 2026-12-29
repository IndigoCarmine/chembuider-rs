//! Reaction cleanup: tidy a reaction scheme around its arrows.
//!
//! The arrows stay where they are. Every structure is redrawn by [`cleanup_2d`] on its own, then
//! everything on a reaction line is centred on the arrows' height and spaced evenly, keeping its
//! left-to-right order. Past a slanted arrow the line is level too, unless that takes what is on it so
//! far off the arrow's own that it is not read as part of its reaction: then it runs as the arrow does.
//! A stretch that cannot be laid out without going over an arrow is left
//! exactly as drawn (see [`arrange_reaction`]). What rides on an arrow stays with it; a caption
//! under a structure goes with the structure.
//!
//! The placement is the pure [`arrange_reaction`]; text has no size without fonts, so the caller
//! of [`Molecule::cleanup_reaction_scheme`] measures the drawing ([`Extents`]).

use std::collections::{HashMap, HashSet};

use super::Molecule;
use super::cleanup::cleanup_2d;
use super::page::{PageArrow, PageObject};
use super::reaction_table::{TableColumns, structures};
use super::straighten::{Straighten, plan_turns};
use crate::widget::DEFAULT_BOND_LENGTH;

/// Arrows across the page whose shafts are at most this far apart in height (molecule units,
/// half a bond) are on one reaction line: drawn level, give or take a slip of the hand. See
/// [`arrange_reaction`].
const LINE_TOLERANCE: f32 = DEFAULT_BOND_LENGTH * 0.5;
/// An arrow that runs down or up by no more than this for every unit across the page counts as level:
/// within the width of a page its line stays as near to a level one as a structure has to be.
const LEVEL: f32 = 0.01;
/// The smallest gap left between neighbours outside the arrows.
const MIN_GAP: f32 = 0.75;
/// The gap used when a line has nothing to measure it from (an arrow alone with one item).
const DEFAULT_GAP: f32 = 1.0;
/// How far from its shaft a text or structure may be and still ride on the arrow (as for the
/// reagents of a reaction table).
pub(crate) const REAGENT_REACH: f32 = 3.0;
/// How far under a structure a text may start and still be its caption.
pub(super) const CAPTION_REACH: f32 = 1.5;

/// An axis-aligned box in molecule units (y grows downward).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    pub min: [f32; 2],
    pub max: [f32; 2],
}

impl Bounds {
    pub fn new(min: [f32; 2], max: [f32; 2]) -> Self {
        Self { min, max }
    }

    /// The smallest box holding every point; `None` for no points.
    pub fn around(points: impl IntoIterator<Item = [f32; 2]>) -> Option<Self> {
        points.into_iter().fold(None, |acc: Option<Bounds>, p| {
            let b = Bounds::new(p, p);
            Some(acc.map_or(b, |a| a.union(b)))
        })
    }

    pub fn union(self, other: Bounds) -> Self {
        Self::new(
            [self.min[0].min(other.min[0]), self.min[1].min(other.min[1])],
            [self.max[0].max(other.max[0]), self.max[1].max(other.max[1])],
        )
    }

    pub fn width(&self) -> f32 {
        self.max[0] - self.min[0]
    }

    pub fn center(&self) -> [f32; 2] {
        [(self.min[0] + self.max[0]) * 0.5, (self.min[1] + self.max[1]) * 0.5]
    }

    /// The box moved by `d`.
    pub fn translate(self, d: [f32; 2]) -> Self {
        Self::new([self.min[0] + d[0], self.min[1] + d[1]], [self.max[0] + d[0], self.max[1] + d[1]])
    }

    /// Whether the boxes share some area (more than a rounding error); boxes that only touch do
    /// not. A box of no height (an arrow measured as its shaft) overlaps what it runs through,
    /// and a box of no width (a lone atom, an arrow down the page measured as its shaft) what it
    /// lies on: two such sides at the same place meet.
    pub fn overlaps(&self, other: &Bounds) -> bool {
        const SLACK: f32 = 1e-4;
        let meet = |axis: usize| {
            let (a, b) = ([self.min[axis], self.max[axis]], [other.min[axis], other.max[axis]]);
            let flat = |r: [f32; 2]| r[1] - r[0] <= SLACK;
            (a[0] < b[1] - SLACK && b[0] < a[1] - SLACK) || (flat(a) && flat(b) && (a[0] - b[0]).abs() <= SLACK)
        };
        meet(0) && meet(1)
    }
}

/// One thing on a reaction line, as [`arrange_reaction`] sees it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LineItem {
    /// The room it takes on the line, with whatever moves with it (an arrow's conditions, a
    /// structure's caption).
    pub bounds: Bounds,
    /// The room it takes as drawn, where it stays if its stretch is left as drawn (for a
    /// structure the cleanup redraws, other than `bounds`).
    pub drawn: Bounds,
    /// The height that goes on the reaction line: an arrow's shaft, the middle of a structure
    /// or a text.
    pub center_y: f32,
    /// Arrows stay where they are; everything else is placed around them.
    pub arrow: bool,
}

/// Where each item goes, as a move `[dx, dy]` per item (in order): arrows stay, everything else
/// is centred on its reaction line and spaced evenly along it, in its present left-to-right
/// order.
///
/// * **Lines.** Arrows are taken left to right; each joins the nearest line whose every shaft
///   is within `LINE_TOLERANCE` of its own and which it does not overlap across the page,
///   else it starts a new one (so a staircase of arrows is not chained into one line). Every
///   other item joins the line nearest its height, however far. With no arrow nothing moves.
/// * **Stretches.** A line's arrows cut it into stretches (before the first, between
///   neighbours, after the last); an item never leaves its stretch.
/// * **Height.** A stretch is centred on the shaft of the arrow on its left (before the first
///   arrow, on the first arrow's shaft): always a real shaft, never between two.
/// * **Spacing.** Between two arrows the items share the room in equal gaps. Outside them they
///   are laid out from the arrow outward with the line's gap: the mean of its current gaps, at
///   least `MIN_GAP`.
/// * **Left as drawn.** A stretch is left exactly as it is when its items do not fit between
///   its arrows even with no gaps, or when, laid out, one of them would overlap an arrow or an
///   item of another stretch. Of two colliding stretches the one on the upper line (or further
///   left) is laid out. [`plan_reaction`] tells which items these are.
pub fn arrange_reaction(items: &[LineItem]) -> Vec<[f32; 2]> {
    plan_reaction(items, &[]).into_iter().map(|d| d.unwrap_or([0.0; 2])).collect()
}

/// [`arrange_reaction`], telling apart the items left as drawn (`None`) because their stretch
/// cannot be laid out, from those placed (`Some`, perhaps where they already are). Nothing is
/// put over `obstacles` either (arrows running up or down the page, which make no line), nor
/// over an item left as drawn where it really is ([`LineItem::drawn`]). With no line, each item
/// stays where it is unless that is over an obstacle or another item: then it is left as drawn.
pub fn plan_reaction(items: &[LineItem], obstacles: &[Bounds]) -> Vec<Option<[f32; 2]>> {
    plan(items, obstacles, &Slants::default())
}

/// The line of an arrow that is not level.
#[derive(Clone, Copy, Debug, Default)]
struct Slant {
    /// How far down it runs for every unit to the right.
    down: f32,
    /// Where across the page the middle of the shaft is.
    middle: f32,
}

/// What a slanted arrow asks of [`plan`]: a level line past it soon runs too far off its own.
#[derive(Clone, Debug, Default)]
struct Slants {
    /// By arrow, for those whose line is followed.
    followed: HashMap<usize, Slant>,
    /// By item: the arrow it is on the line of, whichever is nearest in height.
    of: HashMap<usize, usize>,
    /// Items that are on no line and stay where they are, being by a steep arrow.
    apart: HashSet<usize>,
    /// Items whose stretch is left as drawn.
    left: HashSet<usize>,
}

/// [`plan_reaction`], with some lines along their slanted arrows.
fn plan(items: &[LineItem], obstacles: &[Bounds], slants: &Slants) -> Vec<Option<[f32; 2]>> {
    let mut lines = reaction_lines(items);
    let mut stretches: Vec<Stretch> = if lines.is_empty() {
        // No line: each item stays where it is (upper, then left ones first) unless that puts
        // it in the way, as below.
        let mut order: Vec<usize> = (0..items.len()).collect();
        order.sort_by(|&a, &b| {
            let (a, b) = (items[a].bounds.center(), items[b].bounds.center());
            a[1].total_cmp(&b[1]).then(a[0].total_cmp(&b[0]))
        });
        order.into_iter().map(|i| Stretch { items: vec![i], moves: Some(vec![[0.0; 2]]) }).collect()
    } else {
        // Upper lines first: where two lines' stretches collide, the upper one is laid out.
        lines.sort_by(|a, b| items[a[0]].center_y.total_cmp(&items[b[0]].center_y));
        let mut rows = lines.clone();
        for i in (0..items.len()).filter(|i| !items[*i].arrow && !slants.apart.contains(i)) {
            let off = |l: usize| {
                lines[l].iter().map(|&a| (items[i].center_y - items[a].center_y).abs()).fold(f32::INFINITY, f32::min)
            };
            let own = slants.of.get(&i).and_then(|arrow| lines.iter().position(|l| l.contains(arrow)));
            let nearest =
                own.unwrap_or_else(|| (0..lines.len()).min_by(|&a, &b| off(a).total_cmp(&off(b))).unwrap_or(0));
            rows[nearest].push(i);
        }
        let alone = (0..items.len()).filter(|i| slants.apart.contains(i));
        let alone = alone.map(|i| Stretch { items: vec![i], moves: Some(vec![[0.0; 2]]) });
        rows.into_iter().flat_map(|row| arrange_line(items, row, &slants.followed)).chain(alone).collect()
    };
    for stretch in stretches.iter_mut().filter(|s| s.items.iter().any(|i| slants.left.contains(i))) {
        stretch.moves = None;
    }

    // A stretch is laid out unless one of its items would overlap an obstacle, an item left as
    // drawn, or an item of an earlier stretch laid out. Giving way can put a later stretch's
    // drawn items in the way of another, so rounds repeat until nothing changes.
    // `slot`: each item's stretch and its place in it.
    let mut slot: Vec<Option<(usize, usize)>> = vec![None; items.len()];
    for (s, stretch) in stretches.iter().enumerate() {
        for (n, &k) in stretch.items.iter().enumerate() {
            slot[k] = Some((s, n));
        }
    }
    let mut placed: Vec<bool> = stretches.iter().map(|s| s.moves.is_some()).collect();
    let mut changed = true;
    while changed {
        changed = false;
        for (s, stretch) in stretches.iter().enumerate() {
            let Some(ds) = stretch.moves.as_ref().filter(|_| placed[s]) else { continue };
            let clear = stretch.items.iter().zip(ds).all(|(&k, &d)| {
                let b = items[k].bounds.translate(d);
                // Where item `j` is in the way, if at all.
                let now = |j: usize| match slot[j] {
                    Some((t, _)) if t == s || (placed[t] && t > s) => None,
                    Some((t, n)) if placed[t] => Some(items[j].bounds.translate(stretches[t].moves.as_ref()?[n])),
                    _ => Some(items[j].drawn),
                };
                obstacles.iter().all(|o| !b.overlaps(o)) && (0..items.len()).filter_map(now).all(|o| !b.overlaps(&o))
            });
            if !clear {
                placed[s] = false;
                changed = true;
            }
        }
    }

    let mut moves = vec![Some([0.0; 2]); items.len()];
    for (s, stretch) in stretches.iter().enumerate() {
        for (n, &k) in stretch.items.iter().enumerate() {
            moves[k] = stretch.moves.as_ref().filter(|_| placed[s]).map(|ds| ds[n]);
        }
    }
    moves
}

/// The arrows of `items` gathered into reaction lines (see [`arrange_reaction`]), each line's
/// arrows left to right.
fn reaction_lines(items: &[LineItem]) -> Vec<Vec<usize>> {
    let mut arrows: Vec<usize> = (0..items.len()).filter(|&i| items[i].arrow).collect();
    arrows.sort_by(|&a, &b| items[a].bounds.center()[0].total_cmp(&items[b].bounds.center()[0]));
    let mut lines: Vec<Vec<usize>> = Vec::new();
    for i in arrows {
        let a = &items[i];
        let dy = |j: usize| (a.center_y - items[j].center_y).abs();
        let beside = |j: usize| {
            const SLACK: f32 = 1e-4;
            let b = &items[j].bounds;
            a.bounds.min[0] >= b.max[0] - SLACK || b.min[0] >= a.bounds.max[0] - SLACK
        };
        let joins = |l: &usize| lines[*l].iter().all(|&j| dy(j) <= LINE_TOLERANCE && beside(j));
        let off = |l: usize| lines[l].iter().map(|&j| dy(j)).fold(f32::INFINITY, f32::min);
        match (0..lines.len()).filter(joins).min_by(|&l, &m| off(l).total_cmp(&off(m))) {
            Some(l) => lines[l].push(i),
            None => lines.push(vec![i]),
        }
    }
    lines
}

/// A stretch of a line: its items, and their moves when laid out (`None`: no room).
struct Stretch {
    items: Vec<usize>,
    moves: Option<Vec<[f32; 2]>>,
}

/// Lay out one reaction line, stretch by stretch: `row` holds its arrows and items. Whether a
/// stretch so laid out keeps clear of the rest of the drawing is [`plan_reaction`]'s to say.
fn arrange_line(items: &[LineItem], mut row: Vec<usize>, slants: &HashMap<usize, Slant>) -> Vec<Stretch> {
    row.sort_by(|&a, &b| items[a].bounds.center()[0].total_cmp(&items[b].bounds.center()[0]));
    let at = |k: usize| &items[row[k]];
    let gaps: Vec<f32> = (1..row.len()).map(|k| at(k).bounds.min[0] - at(k - 1).bounds.max[0]).collect();
    let gap = match gaps.len() {
        0 => DEFAULT_GAP,
        n => (gaps.iter().sum::<f32>() / n as f32).max(MIN_GAP),
    };
    let arrows: Vec<usize> = (0..row.len()).filter(|&k| at(k).arrow).collect();
    let (Some(&first), Some(&last)) = (arrows.first(), arrows.last()) else { return Vec::new() };
    let mut stretches = Vec::new();
    // The stretch `ks` placed at `lefts` (`None`: no room) on the shaft of arrow `shaft`.
    let mut settle = |ks: std::ops::Range<usize>, shaft: usize, lefts: Option<Vec<f32>>| {
        let y = at(shaft).center_y;
        let slant = slants.get(&row[shaft]).copied().unwrap_or_default();
        let to = |(k, left): (usize, f32)| {
            let middle = left + at(k).bounds.width() * 0.5;
            [left - at(k).bounds.min[0], y + slant.down * (middle - slant.middle) - at(k).center_y]
        };
        let moves = lefts.map(|lefts| ks.clone().zip(lefts).map(to).collect());
        stretches.push(Stretch { items: ks.map(|k| row[k]).collect(), moves });
    };
    // Lefts laid out from `left` rightward with `gap` for the items `ks`.
    let rightward = |ks: std::ops::Range<usize>, mut left: f32, gap: f32| -> Vec<f32> {
        ks.map(|k| {
            let l = left + gap;
            left = l + at(k).bounds.width();
            l
        })
        .collect()
    };

    // Before the first arrow: right to left from it.
    let mut lefts = vec![0.0; first];
    let mut right = at(first).bounds.min[0];
    for k in (0..first).rev() {
        right -= gap + at(k).bounds.width();
        lefts[k] = right;
    }
    settle(0..first, first, Some(lefts));
    // After the last arrow: left to right from it.
    settle(last + 1..row.len(), last, Some(rightward(last + 1..row.len(), at(last).bounds.max[0], gap)));
    // Between two arrows: the room they leave, shared out in equal gaps.
    for pair in arrows.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let room = at(b).bounds.min[0] - at(a).bounds.max[0];
        let widths: f32 = (a + 1..b).map(|k| at(k).bounds.width()).sum();
        let gap = (room - widths) / (b - a) as f32;
        settle(a + 1..b, a, (gap >= 0.0).then(|| rightward(a + 1..b, at(a).bounds.max[0], gap)));
    }
    stretches
}

/// Boxes measured on the drawing, in molecule units: the drawn label of each atom that shows
/// one, and each page object (an arrow with its head, the lines of a text). What is missing
/// counts as a point: an atom at its position, an arrow along its shaft, a text at its anchor.
#[derive(Clone, Debug, Default)]
pub struct Extents {
    pub atoms: HashMap<u32, Bounds>,
    pub objects: HashMap<u32, Bounds>,
}

/// An arrow's direction `u`, its left-hand normal `n` and its length; `None` for a point.
fn arrow_frame(a: &PageArrow) -> Option<([f32; 2], [f32; 2], f32)> {
    let d = [a.head[0] - a.tail[0], a.head[1] - a.tail[1]];
    let len = (d[0] * d[0] + d[1] * d[1]).sqrt();
    (len > 1e-6).then(|| ([d[0] / len, d[1] / len], [-d[1] / len, d[0] / len], len))
}

/// `b` in `arrow`'s frame: how far its middle is along the shaft from the tail, and the range
/// it covers across the shaft's line (toward the normal `n`). `None` for an arrow of no length.
pub(crate) fn across(arrow: &PageArrow, b: &Bounds) -> Option<(f32, f32, f32)> {
    let (u, n, _) = arrow_frame(arrow)?;
    let project = |p: [f32; 2], axis: [f32; 2]| (p[0] - arrow.tail[0]) * axis[0] + (p[1] - arrow.tail[1]) * axis[1];
    let corners = [b.min, [b.max[0], b.min[1]], b.max, [b.min[0], b.max[1]]];
    let (lo, hi) = corners
        .iter()
        .map(|&p| project(p, n))
        .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), v| (lo.min(v), hi.max(v)));
    Some((project(b.center(), u), lo, hi))
}

/// Whether `b` rides on `arrow`: its middle is alongside the shaft, and it sits clear of the
/// shaft's line on one side, within [`REAGENT_REACH`] of it. Returns where its near side is
/// across the line (signed: positive on the normal's side), so that distance can be kept.
pub(crate) fn riding_on(arrow: &PageArrow, b: &Bounds) -> Option<f32> {
    let (_, _, len) = arrow_frame(arrow)?;
    let (t, lo, hi) = across(arrow, b)?;
    let near = if lo >= 0.0 {
        lo
    } else if hi <= 0.0 {
        hi
    } else {
        return None;
    };
    ((0.0..=len).contains(&t) && near.abs() <= REAGENT_REACH).then_some(near)
}

/// Whether `caption` starts just under `structure` and is centred within its width.
pub(crate) fn caption_of(structure: &Bounds, caption: &Bounds) -> bool {
    let x = caption.center()[0];
    let drop = caption.min[1] - structure.max[1];
    x >= structure.min[0] && x <= structure.max[0] && (-0.1..=CAPTION_REACH).contains(&drop)
}

/// What a structure or text is to the cleanup.
#[derive(Clone, Copy, PartialEq)]
enum Role {
    /// On a reaction line: centred and spaced.
    Free,
    /// Rides on arrow `objects[i]`: stays with it.
    OnArrow(usize),
    /// Placed on an arrow ([`OnArrow`](super::OnArrow)): goes where that says.
    Placed,
    /// The caption of structure `i`: goes with it.
    Caption(usize),
}

impl Molecule {
    /// Whether the page has an arrow (of some length) for
    /// [`cleanup_reaction_scheme`](Self::cleanup_reaction_scheme) to line things up on.
    pub fn has_reaction_arrow(&self) -> bool {
        self.objects.iter().any(|o| o.as_arrow().and_then(arrow_frame).is_some())
    }

    /// Clean up the reaction scheme on the page (see the [module docs](self)). `measure` gives
    /// the drawing's boxes; it is called once before the structures are cleaned and once after.
    /// A stretch [`plan_reaction`] cannot lay out is put back exactly as drawn.
    ///
    /// Returns `false`, changing nothing, when the page has no arrow to line things up on.
    pub fn cleanup_reaction_scheme(&mut self, measure: impl FnMut(&Molecule) -> Extents) -> bool {
        self.cleanup_reaction_scheme_turned(Straighten::Off, false, measure)
    }

    /// [`cleanup_reaction_scheme`](Self::cleanup_reaction_scheme), the structures turned once they
    /// are redrawn, before the room they take is measured. With `align` those of each reaction are
    /// laid alike ([`align_reaction`](Self::align_reaction)); the reactant that is gone by, and what
    /// has no counterpart, is turned as `straighten` says.
    pub fn cleanup_reaction_scheme_turned(
        &mut self,
        straighten: Straighten,
        align: bool,
        mut measure: impl FnMut(&Molecule) -> Extents,
    ) -> bool {
        let arrows: Vec<usize> =
            (0..self.objects.len()).filter(|&i| self.objects[i].as_arrow().and_then(arrow_frame).is_some()).collect();
        if arrows.is_empty() {
            return false;
        }
        let groups = structures(self);
        let texts: Vec<usize> = (0..self.objects.len()).filter(|&i| self.objects[i].as_text().is_some()).collect();
        let drawn = self.clone();
        // The drawing as it is, for what ends up left as drawn.
        let drawn_atoms: HashMap<u32, ([f32; 2], Option<f32>)> =
            self.atoms.iter().map(|a| (a.id, (a.pos, a.z))).collect();
        let drawn_texts: Vec<PageObject> = texts.iter().map(|&i| self.objects[i].clone()).collect();

        // Who rides on which arrow, and which text is whose caption, from the drawing as it is.
        let before = measure(self);
        let boxes_before: Vec<Bounds> = groups.iter().map(|g| self.structure_bounds(g, &before)).collect();
        let drawn_text_boxes: Vec<Bounds> = texts.iter().map(|&i| self.object_bounds(i, &before)).collect();
        let on_arrow = |b: &Bounds| {
            arrows.iter().copied().find_map(|i| riding_on(self.objects[i].as_arrow()?, b).map(|near| (i, near)))
        };
        // What is placed on an arrow is on that one, wherever it is drawn.
        let (placed_atoms, placed_objects) = self.all_on_arrows();
        let structure_roles: Vec<(Role, f32)> = groups
            .iter()
            .zip(&boxes_before)
            .map(|(group, b)| match on_arrow(b) {
                _ if placed_atoms.contains(&group[0]) => (Role::Placed, 0.0),
                Some((i, near)) => (Role::OnArrow(i), near),
                None => (Role::Free, 0.0),
            })
            .collect();
        let text_roles: Vec<Role> = texts
            .iter()
            .zip(&drawn_text_boxes)
            .map(|(&t, b)| {
                if placed_objects.contains(&self.objects[t].id()) {
                    return Role::Placed;
                }
                if let Some((i, _)) = on_arrow(b) {
                    return Role::OnArrow(i);
                }
                let owner = (0..groups.len())
                    .filter(|&s| structure_roles[s].0 == Role::Free && caption_of(&boxes_before[s], b))
                    .min_by(|&a, &c| {
                        let drop = |s: usize| b.min[1] - boxes_before[s].max[1];
                        drop(a).abs().total_cmp(&drop(c).abs())
                    });
                owner.map_or(Role::Free, Role::Caption)
            })
            .collect();

        // Each structure redrawn on its own, kept centred where it was.
        let turns = plan_turns(self, &groups, straighten);
        for group in &groups {
            let mut redrawn = self.substructure(group);
            cleanup_2d(&mut redrawn);
            let old = Bounds::around(group.iter().filter_map(|&id| self.atom_by_id(id)).map(|a| a.pos));
            let new = Bounds::around(redrawn.atoms.iter().map(|a| a.pos));
            let (Some(old), Some(new)) = (old, new) else { continue };
            let shift = [old.center()[0] - new.center()[0], old.center()[1] - new.center()[1]];
            let at: HashMap<u32, [f32; 2]> = redrawn.atoms.iter().map(|a| (a.id, a.pos)).collect();
            for atom in self.atoms.iter_mut() {
                if let Some(p) = at.get(&atom.id) {
                    atom.pos = [p[0] + shift[0], p[1] + shift[1]];
                    // Laid out flat anew: a depth from a 3D turn no longer fits it.
                    atom.z = None;
                }
            }
        }

        // Turned about their middles, which are then back where they were.
        let put_straight = |mol: &mut Molecule, group: &[u32]| {
            if let Some(turn) = turns.iter().find(|t| t.is_of(group)) {
                turn.apply(mol);
            }
        };
        let middle = |mol: &Molecule, group: &[u32]| {
            Bounds::around(group.iter().filter_map(|&id| mol.atom_by_id(id)).map(|a| a.pos)).map(|b| b.center())
        };
        let middles: Vec<_> = groups.iter().map(|g| middle(self, g)).collect();
        let mut settled: HashSet<u32> = HashSet::new();
        if align {
            let ids: Vec<u32> = arrows.iter().map(|&i| self.objects[i].id()).collect();
            let laid = self.align_reactions(&ids, None, |mol, first| {
                put_straight(mol, first);
                settled.extend(first);
            });
            settled.extend(laid.structures.iter().flatten());
        }
        for (group, was) in groups.iter().zip(middles) {
            if !settled.contains(&group[0]) {
                put_straight(self, group);
            }
            if let (Some(was), Some(now)) = (was, middle(self, group)) {
                self.translate_atoms(group, [was[0] - now[0], was[1] - now[1]]);
            }
        }

        // With no line to be put on, one that a turn has taken off its arrow's goes back to it.
        let steep = |a: &PageArrow| (a.head[0] - a.tail[0]).abs() < (a.head[1] - a.tail[1]).abs();
        if arrows.iter().filter_map(|&i| self.objects[i].as_arrow()).all(steep) {
            let ids: Vec<u32> = arrows.iter().map(|&i| self.objects[i].id()).collect();
            for (group, d) in self.back_on_line(&ids, &drawn) {
                self.translate_atoms(&group, d);
            }
        }

        // A structure riding on an arrow keeps its near side where it was: the same distance
        // from the shaft, however much bigger or smaller the cleanup made it.
        let after = measure(self);
        let mut structure_boxes: Vec<Bounds> = groups.iter().map(|g| self.structure_bounds(g, &after)).collect();
        for (s, group) in groups.iter().enumerate() {
            let (Role::OnArrow(i), near) = structure_roles[s] else { continue };
            let Some(arrow) = self.objects[i].as_arrow() else { continue };
            let (Some((_, n, _)), Some((_, lo, hi))) = (arrow_frame(arrow), across(arrow, &structure_boxes[s])) else {
                continue;
            };
            let now = if near >= 0.0 { lo } else { hi };
            let d = [n[0] * (near - now), n[1] * (near - now)];
            self.translate_atoms(group, d);
            structure_boxes[s] = structure_boxes[s].translate(d);
        }
        // What is placed on an arrow has its room, clear of what lies there as it is now.
        let after = if self.place_on_arrows(&mut measure) { measure(self) } else { after };
        for (b, group) in structure_boxes.iter_mut().zip(&groups) {
            *b = self.structure_bounds(group, &after);
        }
        // A caption keeps its distance under its structure's (new) bottom.
        let mut text_boxes: Vec<Bounds> = texts.iter().map(|&i| self.object_bounds(i, &after)).collect();
        for t in 0..texts.len() {
            let Role::Caption(s) = text_roles[t] else { continue };
            let d = [0.0, structure_boxes[s].max[1] - boxes_before[s].max[1]];
            self.objects[texts[t]].translate(d);
            text_boxes[t] = text_boxes[t].translate(d);
        }

        // The lines: arrows (with what rides on them), structures (with their captions), texts.
        enum Member {
            /// `objects[i]`.
            Arrow(usize),
            Structure(usize),
            Text(usize),
        }
        let mut members: Vec<Member> = Vec::new();
        let mut items: Vec<LineItem> = Vec::new();
        let mut obstacles: Vec<Bounds> = Vec::new();
        for &i in &arrows {
            let PageObject::Arrow(a) = &self.objects[i] else { continue };
            let mut bounds = self.object_bounds(i, &after);
            for (s, b) in structure_boxes.iter().enumerate() {
                if structure_roles[s].0 == Role::OnArrow(i) {
                    bounds = bounds.union(*b);
                }
            }
            for (t, b) in text_boxes.iter().enumerate() {
                if text_roles[t] == Role::OnArrow(i) {
                    bounds = bounds.union(*b);
                }
            }
            if let Some(b) = self.on_arrow_box(a.id, &after) {
                bounds = bounds.union(b);
            }
            // Only an arrow running across the page makes a reaction line; one running up or
            // down is an obstacle.
            if steep(a) {
                obstacles.push(bounds);
                continue;
            }
            members.push(Member::Arrow(i));
            items.push(LineItem { bounds, drawn: bounds, center_y: (a.tail[1] + a.head[1]) * 0.5, arrow: true });
        }
        for (s, b) in structure_boxes.iter().enumerate() {
            if structure_roles[s].0 != Role::Free {
                continue;
            }
            let captions = || (0..texts.len()).filter(|&t| text_roles[t] == Role::Caption(s));
            let bounds = captions().fold(*b, |acc, t| acc.union(text_boxes[t]));
            // As drawn, should it be left so: its uncleaned atoms and unmoved captions.
            let drawn = captions().fold(boxes_before[s], |acc, t| acc.union(drawn_text_boxes[t]));
            members.push(Member::Structure(s));
            items.push(LineItem { bounds, drawn, center_y: b.center()[1], arrow: false });
        }
        for (t, b) in text_boxes.iter().enumerate() {
            if text_roles[t] != Role::Free {
                continue;
            }
            members.push(Member::Text(t));
            items.push(LineItem { bounds: *b, drawn: drawn_text_boxes[t], center_y: b.center()[1], arrow: false });
        }

        // Laid out on the cleaned-up structures, since their size sets the spacing; a stretch
        // that cannot be laid out is put back as drawn rather than left half done.
        let lay_out = |mol: &mut Molecule, moves: &[Option<[f32; 2]>]| {
            for (member, &d) in members.iter().zip(moves) {
                match (member, d) {
                    (Member::Arrow(_), _) => {}
                    (&Member::Structure(s), Some(d)) => {
                        mol.translate_atoms(&groups[s], d);
                        for t in (0..texts.len()).filter(|&t| text_roles[t] == Role::Caption(s)) {
                            mol.objects[texts[t]].translate(d);
                        }
                    }
                    (&Member::Structure(s), None) => {
                        for atom in mol.atoms.iter_mut().filter(|a| groups[s].contains(&a.id)) {
                            if let Some(&(p, z)) = drawn_atoms.get(&atom.id) {
                                atom.pos = p;
                                atom.z = z;
                            }
                        }
                        for t in (0..texts.len()).filter(|&t| text_roles[t] == Role::Caption(s)) {
                            mol.objects[texts[t]] = drawn_texts[t].clone();
                        }
                    }
                    (&Member::Text(t), Some(d)) => mol.objects[texts[t]].translate(d),
                    (&Member::Text(t), None) => mol.objects[texts[t]] = drawn_texts[t].clone(),
                }
            }
        };

        // On a level line, what a slanted arrow is far from is not read as part of its reaction any
        // more. Then its line is followed instead. If that will not do either, as with another arrow of
        // another slant after it, the stretch is left as drawn. What is by a steep arrow, far from any
        // line, stays where it is.
        let slant = |a: &PageArrow| Slant {
            down: (a.head[1] - a.tail[1]) / (a.head[0] - a.tail[0]),
            middle: (a.head[0] + a.tail[0]) * 0.5,
        };
        let item_of = |arrow: usize| members.iter().position(|m| matches!(m, Member::Arrow(i) if *i == arrow));
        // Each with its item, and how it runs, if it is on a line.
        let slanted: Vec<(Option<(usize, Slant)>, u32)> = (arrows.iter())
            .filter_map(|&i| Some((i, self.objects[i].as_arrow()?)))
            .filter(|(_, a)| steep(a) || slant(a).down.abs() > LEVEL)
            .map(|(i, a)| (item_of(i).map(|k| (k, slant(a))), a.id))
            .collect();
        let sides = |mol: &Molecule, id: u32| mol.reaction_sides(mol.object_by_id(id).and_then(PageObject::as_arrow));
        let read: Vec<TableColumns> = slanted.iter().map(|&(_, id)| sides(&drawn, id)).collect();
        // The items of the structures that arrow `n` of `slanted` has lost in `mol`.
        let lost = |mol: &Molecule, n: usize| -> Vec<usize> {
            let now = sides(mol, slanted[n].1);
            let gone = |member: &Member| {
                let Member::Structure(s) = member else { return false };
                let is_in = |side: &[Vec<u32>]| side.contains(&groups[*s]);
                (is_in(&read[n].reactants) && !is_in(&now.reactants))
                    || (is_in(&read[n].products) && !is_in(&now.products))
            };
            (0..members.len()).filter(|&k| gone(&members[k])).collect()
        };
        let mut slants = Slants::default();
        // A layout frame has the say over where its arrow and what is in line with it are. What is in none
        // is not put among them.
        let framed: HashSet<u32> = self
            .layouts
            .iter()
            .flat_map(|f| &f.cells)
            .flat_map(|c| c.atoms.iter().chain(&c.objects))
            .copied()
            .collect();
        let id_of = |member: &Member| match *member {
            Member::Arrow(i) => self.objects[i].id(),
            Member::Structure(s) => groups[s][0],
            Member::Text(t) => self.objects[texts[t]].id(),
        };
        for (k, item) in items.iter().enumerate().filter(|(k, i)| !i.arrow && !framed.contains(&id_of(&members[*k]))) {
            let lines = (0..items.len()).filter(|&a| items[a].arrow);
            let off = |a: usize| (items[a].center_y - item.center_y).abs();
            let nearest = lines.min_by(|&a, &b| off(a).total_cmp(&off(b)));
            if nearest.is_some_and(|a| framed.contains(&id_of(&members[a]))) {
                slants.apart.insert(k);
            }
        }
        loop {
            let moves = plan(&items, &obstacles, &slants);
            let mut laid_out = self.clone();
            lay_out(&mut laid_out, &moves);
            let mut changed = false;
            for n in 0..slanted.len() {
                let mut lost = lost(&laid_out, n);
                if slanted[n].0.is_none() {
                    lost.retain(|&k| moves[k].is_some_and(|d| d[1].abs() > REAGENT_REACH || slants.apart.contains(&k)));
                    for &item in &lost {
                        changed |= slants.apart.insert(item);
                    }
                }
                if lost.is_empty() {
                    continue;
                }
                // The arrows of one line are followed together.
                let own = slanted[n].0.map(|(k, _)| k);
                let line = reaction_lines(&items).into_iter().find(|l| own.is_some_and(|k| l.contains(&k)));
                for (m, (k, slant)) in slanted.iter().enumerate().filter_map(|(m, a)| Some((m, a.0?))) {
                    let with = line.as_ref().is_some_and(|l| l.contains(&k));
                    if !with || slants.followed.insert(k, slant).is_some() {
                        continue;
                    }
                    changed = true;
                    for (item, member) in members.iter().enumerate() {
                        let Member::Structure(s) = member else { continue };
                        if read[m].reactants.contains(&groups[*s]) || read[m].products.contains(&groups[*s]) {
                            slants.of.entry(item).or_insert(k);
                        }
                    }
                }
                if !changed {
                    for item in lost {
                        changed |= slants.left.insert(item);
                    }
                }
            }
            if !changed {
                *self = laid_out;
                break;
            }
        }
        true
    }

    /// The box of the structure made of `atoms`: its atoms and their drawn labels.
    fn structure_bounds(&self, atoms: &[u32], extents: &Extents) -> Bounds {
        let points = atoms.iter().filter_map(|&id| self.atom_by_id(id)).map(|a| a.pos);
        let mut b = Bounds::around(points).unwrap_or(Bounds::new([0.0; 2], [0.0; 2]));
        for id in atoms {
            if let Some(label) = extents.atoms.get(id) {
                b = b.union(*label);
            }
        }
        b
    }

    /// The box of page object `objects[i]`, as measured or else its key points.
    fn object_bounds(&self, i: usize, extents: &Extents) -> Bounds {
        let object = &self.objects[i];
        extents
            .objects
            .get(&object.id())
            .copied()
            .or_else(|| Bounds::around(object.key_points()))
            .unwrap_or(Bounds::new([0.0; 2], [0.0; 2]))
    }

    pub(super) fn translate_atoms(&mut self, atoms: &[u32], d: [f32; 2]) {
        let ids: HashSet<u32> = atoms.iter().copied().collect();
        for atom in self.atoms.iter_mut().filter(|a| ids.contains(&a.id)) {
            atom.pos[0] += d[0];
            atom.pos[1] += d[1];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::molecule::{ArrowKind, BondOrder};

    const EPS: f32 = 1e-3;

    fn item(min_x: f32, max_x: f32, center_y: f32, height: f32, arrow: bool) -> LineItem {
        let h = height * 0.5;
        let bounds = Bounds::new([min_x, center_y - h], [max_x, center_y + h]);
        LineItem { bounds, drawn: bounds, center_y, arrow }
    }

    /// The items moved as `moves` says.
    fn moved(items: &[LineItem], moves: &[[f32; 2]]) -> Vec<LineItem> {
        items
            .iter()
            .zip(moves)
            .map(|(it, d)| LineItem { bounds: it.bounds.translate(*d), center_y: it.center_y + d[1], ..*it })
            .collect()
    }

    /// The gaps between neighbours, left to right.
    fn gaps(items: &[LineItem]) -> Vec<f32> {
        let mut sorted: Vec<&LineItem> = items.iter().collect();
        sorted.sort_by(|a, b| a.bounds.min[0].total_cmp(&b.bounds.min[0]));
        sorted.windows(2).map(|w| w[1].bounds.min[0] - w[0].bounds.max[0]).collect()
    }

    fn assert_all_close(values: &[f32], want: f32, what: &str) {
        for v in values {
            assert!((v - want).abs() < EPS, "{what}: {values:?}, expected all {want}");
        }
    }

    /// One step: the arrow stays, everything is centred on its shaft and spaced by the mean of
    /// the gaps there were, in the same order.
    #[test]
    fn one_step_centres_on_the_arrow_and_spaces_evenly() {
        let items = [
            item(0.0, 2.0, 0.0, 2.0, false),   // reactant
            item(3.0, 3.4, 0.3, 0.6, false),   // +
            item(5.0, 8.0, -0.5, 3.0, false),  // reactant
            item(10.0, 14.0, 0.5, 0.4, true),  // arrow
            item(16.0, 19.0, 2.0, 2.0, false), // product
        ];
        let moves = arrange_reaction(&items);
        assert_eq!(moves[3], [0.0, 0.0], "the arrow stays");
        let after = moved(&items, &moves);
        for it in &after {
            assert!((it.center_y - 0.5).abs() < EPS, "centred on the shaft: {after:?}");
        }
        // Gaps were 1, 1.6, 2, 2.
        assert_all_close(&gaps(&after), 1.65, "even gaps");
        let order: Vec<f32> = after.iter().map(|i| i.bounds.min[0]).collect();
        assert!(order.windows(2).all(|w| w[0] < w[1]), "left-to-right order kept: {order:?}");
    }

    /// Two steps: between the arrows the intermediate shares the room they leave equally on
    /// both sides; outside them the line's gap is used. Both arrows stay.
    #[test]
    fn two_steps_share_the_room_between_the_arrows() {
        let items = [
            item(0.0, 2.0, 1.0, 2.0, false),  // start
            item(3.0, 6.0, 0.0, 0.4, true),   // arrow 1
            item(6.5, 8.5, 1.5, 2.0, false),  // intermediate, too close to arrow 1
            item(12.0, 15.0, 0.0, 0.4, true), // arrow 2
            item(18.0, 20.0, -1.0, 2.0, false),
        ];
        let moves = arrange_reaction(&items);
        assert_eq!((moves[1], moves[3]), ([0.0, 0.0], [0.0, 0.0]), "arrows stay");
        let after = moved(&items, &moves);
        for it in &after {
            assert!(it.center_y.abs() < EPS, "centred on the shafts: {after:?}");
        }
        let g = gaps(&after);
        assert!((g[1] - g[2]).abs() < EPS && (g[1] - 2.0).abs() < EPS, "(room 6 - width 2) / 2 each side: {g:?}");
        // The line's gap: the mean of 1, 0.5, 3.5, 3.
        assert!((g[0] - 2.0).abs() < EPS && (g[3] - 2.0).abs() < EPS, "outer gaps: {g:?}");
    }

    /// Lines of arrows at different heights are laid out apart: each item goes on the nearest.
    #[test]
    fn each_item_goes_on_the_nearest_line() {
        let items = [
            item(0.0, 2.0, 0.5, 2.0, false),
            item(4.0, 7.0, 0.0, 0.4, true),
            item(0.0, 2.0, 9.0, 2.0, false),
            item(4.0, 7.0, 10.0, 0.4, true),
            item(9.0, 11.0, 10.5, 2.0, false),
        ];
        let after = moved(&items, &arrange_reaction(&items));
        assert!(after[0].center_y.abs() < EPS);
        assert!((after[2].center_y - 10.0).abs() < EPS && (after[4].center_y - 10.0).abs() < EPS);
        assert_all_close(&[after[1].bounds.min[0] - after[0].bounds.max[0]], 2.0, "first line's own gap");
        let second: Vec<LineItem> = vec![after[2], after[3], after[4]];
        assert_all_close(&gaps(&second), 2.0, "second line's gaps (2, 2)");
    }

    /// Arrows at different heights, even close ones, are separate lines: an item between them
    /// goes on one arrow's shaft, never halfway between the two.
    #[test]
    fn arrows_at_different_heights_are_separate_lines() {
        let items = [
            item(0.0, 3.0, 0.0, 0.4, true),
            item(4.0, 6.0, 0.6, 2.0, false),
            item(8.0, 11.0, 1.0, 0.4, true),
            item(12.0, 14.0, 0.4, 2.0, false),
        ];
        let after = moved(&items, &arrange_reaction(&items));
        for it in &after {
            let on_a_shaft = [0.0, 1.0].iter().any(|y| (it.center_y - y).abs() < EPS);
            assert!(on_a_shaft, "every item on one arrow's shaft: {after:?}");
        }
        assert!((after[1].center_y - 1.0).abs() < EPS, "the nearer line: {after:?}");
        assert!(after[3].center_y.abs() < EPS, "the nearer line: {after:?}");
        assert_clear_of_arrows(&after);
    }

    /// Whether two boxes share some area.
    fn overlap(a: &Bounds, b: &Bounds) -> bool {
        const SLACK: f32 = 1e-4;
        let apart = |lo: f32, hi: f32| lo >= hi - SLACK;
        let apart_x = apart(a.min[0], b.max[0]) || apart(b.min[0], a.max[0]);
        !(apart_x || apart(a.min[1], b.max[1]) || apart(b.min[1], a.max[1]))
    }

    /// No item (other than an arrow) is over any arrow.
    fn assert_clear_of_arrows(after: &[LineItem]) {
        for it in after.iter().filter(|it| !it.arrow) {
            for arrow in after.iter().filter(|it| it.arrow) {
                assert!(!overlap(&it.bounds, &arrow.bounds), "{it:?} is over the arrow {arrow:?}: {after:?}");
            }
        }
    }

    /// The items' left-to-right order, as their positions in `items`.
    fn order(items: &[LineItem]) -> Vec<usize> {
        let mut order: Vec<usize> = (0..items.len()).collect();
        order.sort_by(|&a, &b| items[a].bounds.center()[0].total_cmp(&items[b].bounds.center()[0]));
        order
    }

    /// A → B → C with the second arrow `dy` lower than the first.
    fn two_steps_at(dy: f32) -> [LineItem; 5] {
        [
            item(0.0, 2.0, 0.5, 2.0, false),   // A
            item(3.0, 6.0, 0.0, 0.4, true),    // arrow 1
            item(7.0, 9.0, 0.5, 2.0, false),   // B
            item(10.0, 13.0, dy, 0.4, true),   // arrow 2
            item(14.0, 16.0, 0.5, 2.0, false), // C
        ]
    }

    /// Arrows at nearly the same height (up to half a bond apart) are one line: both are fixed
    /// ends of the room between them, B is spaced evenly in it, and every item sits on one of
    /// the arrows' shafts — never over an arrow, never past one.
    #[test]
    fn nearly_level_arrows_are_one_line() {
        for dy in [0.2, 0.04, -0.06, 0.74, -0.74] {
            let items = two_steps_at(dy);
            let moves = arrange_reaction(&items);
            assert_eq!((moves[1], moves[3]), ([0.0; 2], [0.0; 2]), "arrows stay (dy {dy})");
            let after = moved(&items, &moves);
            assert_clear_of_arrows(&after);
            assert_eq!(order(&after), order(&items), "order kept (dy {dy}): {after:?}");
            let left = after[2].bounds.min[0] - after[1].bounds.max[0];
            let right = after[3].bounds.min[0] - after[2].bounds.max[0];
            assert!((left - right).abs() < EPS && left > 0.0, "B halfway (dy {dy}): {left} {right}");
            for it in &after {
                let on_a_shaft = [0.0, dy].iter().any(|y| (it.center_y - y).abs() < 1e-5);
                assert!(on_a_shaft, "every item on an arrow's shaft (dy {dy}): {after:?}");
            }
            // Before the first arrow on its shaft; after an arrow on the shaft of that arrow.
            assert!(after[0].center_y.abs() < 1e-5 && after[2].center_y.abs() < 1e-5, "dy {dy}: {after:?}");
            assert!((after[4].center_y - dy).abs() < 1e-5, "dy {dy}: {after:?}");
        }
    }

    /// Arrows just over half a bond apart in height are separate lines, but laying one out never
    /// puts an item over the other's arrow: what would land there is left as drawn.
    #[test]
    fn arrows_just_beyond_the_tolerance_are_separate_lines_that_keep_clear() {
        for dy in [0.76, -0.76, 0.9] {
            let items = two_steps_at(dy);
            let moves = arrange_reaction(&items);
            assert_eq!((moves[1], moves[3]), ([0.0; 2], [0.0; 2]), "arrows stay (dy {dy})");
            let after = moved(&items, &moves);
            assert_clear_of_arrows(&after);
            assert_eq!(order(&after), order(&items), "order kept (dy {dy}): {after:?}");
        }
    }

    /// The intermediate stays between the arrows (0.06 apart) and sits on a real shaft (0.04
    /// apart), not halfway between them.
    #[test]
    fn an_intermediate_stays_between_nearly_level_arrows_on_a_real_shaft() {
        for dy in [0.06, 0.04] {
            let items = [
                item(0.0, 3.0, 0.0, 0.4, true),
                item(8.0, 11.0, dy, 0.4, true),
                item(-20.0, -18.0, 0.0, 2.0, false),
                item(4.0, 6.0, 0.0, 2.0, false),
            ];
            let after = moved(&items, &arrange_reaction(&items));
            let b = after[3].bounds;
            assert!(b.min[0] > 3.0 && b.max[0] < 8.0, "between the arrows (dy {dy}): {after:?}");
            assert!(((b.min[0] - 3.0) - (8.0 - b.max[0])).abs() < EPS, "halfway (dy {dy}): {after:?}");
            assert!(after[3].center_y.abs() < 1e-6, "on the first arrow's shaft (dy {dy}): {after:?}");
            assert!(after[2].center_y.abs() < 1e-6, "on the first arrow's shaft (dy {dy}): {after:?}");
        }
    }

    /// A room between two arrows too narrow for what is in it is left as drawn: nothing is put
    /// over an arrow or past it, and the order stays.
    #[test]
    fn a_crowded_room_between_arrows_is_left_alone() {
        let items = [
            item(1.0, 3.0, 0.0, 0.4, true),    // arrow, centre 2
            item(5.5, 6.5, 0.5, 0.6, false),   // centre 6
            item(0.1, 12.1, -2.0, 2.0, false), // centre 6.1, wider than the room
            item(6.0, 8.0, 0.0, 0.4, true),    // arrow, centre 7
            item(10.0, 12.0, 1.0, 2.0, false), // after the last arrow: still laid out
        ];
        let moves = arrange_reaction(&items);
        let after = moved(&items, &moves);
        let x = |it: &LineItem| it.bounds.center()[0];
        assert!(x(&after[1]) < x(&after[2]), "order kept: {after:?}");
        for it in &after[1..3] {
            assert!(x(it) > 2.0 && x(it) < 7.0, "not across a fixed arrow: {after:?}");
        }
        assert_eq!((moves[1], moves[2]), ([0.0; 2], [0.0; 2]), "left as drawn");
        assert!(after[4].center_y.abs() < EPS, "the rest of the line is still tidied");
    }

    /// No two items (other than arrows) overlap after the moves unless they did before: laying
    /// out one line never puts its items onto another line's.
    fn assert_no_new_overlaps(items: &[LineItem], after: &[LineItem]) {
        for i in 0..items.len() {
            for j in i + 1..items.len() {
                if items[i].arrow || items[j].arrow || overlap(&items[i].bounds, &items[j].bounds) {
                    continue;
                }
                assert!(!overlap(&after[i].bounds, &after[j].bounds), "items {i} and {j} now overlap: {after:?}");
            }
        }
    }

    /// Every item is either where it was or on a shaft at most [`LINE_TOLERANCE`] from the shaft
    /// nearest to where it was: never carried along a chain of arrows to a far one.
    fn assert_near_its_nearest_shaft(items: &[LineItem], after: &[LineItem]) {
        for (it, now) in items.iter().zip(after).filter(|(it, _)| !it.arrow) {
            if now.bounds == it.bounds {
                continue;
            }
            let nearest = items
                .iter()
                .filter(|a| a.arrow)
                .map(|a| a.center_y)
                .min_by(|a, b| (a - it.center_y).abs().total_cmp(&(b - it.center_y).abs()))
                .unwrap();
            assert!(
                (now.center_y - nearest).abs() <= LINE_TOLERANCE + 1e-5,
                "{it:?} went to {} off its nearest shaft {nearest}: {after:?}",
                now.center_y
            );
        }
    }

    /// Two nearby lines (arrows 0.9 apart in height): laying out the second would put C on top
    /// of B, laid out on the first; C is left as drawn instead.
    #[test]
    fn a_line_never_puts_an_item_onto_another_lines_item() {
        let items = [
            item(0.0, 3.0, 0.0, 0.4, true),    // arrow 1
            item(4.0, 8.0, 0.2, 2.0, false),   // B, on arrow 1's line
            item(8.5, 9.5, 0.8, 1.0, false),   // C, on arrow 2's line
            item(10.0, 13.0, 0.9, 0.4, true),  // arrow 2
            item(16.0, 18.0, 0.9, 2.0, false), // D
        ];
        let moves = plan_reaction(&items, &[]);
        let after = moved(&items, &arrange_reaction(&items));
        assert_no_new_overlaps(&items, &after);
        assert_clear_of_arrows(&after);
        assert_eq!(moves[2], None, "C is left as drawn: {moves:?}");
        assert!(after[1].center_y.abs() < EPS && (after[4].center_y - 0.9).abs() < EPS, "the rest is tidied");
    }

    /// Arrows `0.7` apart in height, one after another along the page (a scheme drifting down),
    /// each product just after its arrow on that arrow's shaft; `row` adds the arrow of a real
    /// second row at 3.5 over the first arrow, with its product.
    fn staircase(steps: usize, row: bool) -> Vec<LineItem> {
        let mut items = vec![item(-4.0, -2.0, 0.1, 2.0, false)]; // the reactant
        for k in 0..steps {
            let (x, y) = (10.0 * k as f32, 0.7 * k as f32);
            items.push(item(x, x + 3.0, y, 0.4, true));
            items.push(item(x + 5.0, x + 7.0, y, 2.0, false));
        }
        if row {
            items.push(item(0.0, 3.0, 3.5, 0.4, true));
            items.push(item(5.0, 7.0, 3.6, 2.0, false));
        }
        items
    }

    /// A staircase is not chained into one line: every item stays within half a bond of the
    /// shaft it was nearest to, with nothing over an arrow or another item.
    #[test]
    fn a_staircase_of_arrows_is_not_chained_into_one_line() {
        for steps in [3, 5, 8] {
            let items = staircase(steps, false);
            let after = moved(&items, &arrange_reaction(&items));
            assert_near_its_nearest_shaft(&items, &after);
            assert_clear_of_arrows(&after);
            assert_no_new_overlaps(&items, &after);
            assert!(after[0].center_y.abs() < EPS, "the reactant on the first shaft: {after:?}");
        }
        // An item exactly on the third shaft stays on it.
        let items = [
            item(0.0, 2.0, 0.0, 0.4, true),
            item(10.0, 12.0, 0.7, 0.4, true),
            item(20.0, 22.0, 1.4, 0.4, true),
            item(4.0, 6.0, 1.4, 0.4, false),
        ];
        let moves = arrange_reaction(&items);
        assert!(moves[3][1].abs() < EPS, "kept on its own shaft: {moves:?}");
    }

    /// A staircase beside a real second row: the second row is never joined with the first.
    #[test]
    fn a_staircase_leaves_a_second_row_alone() {
        for steps in [4, 5] {
            let items = staircase(steps, true);
            let after = moved(&items, &arrange_reaction(&items));
            assert_near_its_nearest_shaft(&items, &after);
            assert_clear_of_arrows(&after);
            assert_no_new_overlaps(&items, &after);
            let n = items.len();
            assert!(after[0].center_y.abs() < EPS, "the reactant stays on row 1 (steps {steps}): {after:?}");
            assert!((after[n - 1].center_y - 3.5).abs() < EPS, "row 2's product on row 2 (steps {steps}): {after:?}");
        }
        // Clear of the staircase (2.1 is more than half a bond from 3.5), row 2 is laid out on
        // its own: its product is just after its arrow, at the line's own gap.
        let items = staircase(4, true);
        let after = moved(&items, &arrange_reaction(&items));
        let n = items.len();
        assert!((after[n - 1].bounds.min[0] - 5.0).abs() < EPS, "row 2's product in place: {after:?}");
    }

    /// Nothing is put over an obstacle (an arrow down the page): the stretch that would be is
    /// left as drawn, the rest is laid out.
    #[test]
    fn a_stretch_laid_out_onto_an_obstacle_is_left_as_drawn() {
        let items = [
            item(-6.0, -4.0, 1.0, 2.0, false), // before the arrow
            item(0.0, 3.0, 0.0, 0.4, true),
            item(5.0, 7.0, 3.0, 2.0, false), // after it, laid out at 5..7 on the shaft
        ];
        let down = Bounds::new([5.8, -1.0], [6.2, 1.0]);
        let moves = plan_reaction(&items, &[down]);
        assert_eq!(moves[2], None, "would cover the arrow down: {moves:?}");
        assert!(moves[0].is_some_and(|d| (d[1] + 1.0).abs() < EPS), "the reactant is laid out: {moves:?}");
        let clear = plan_reaction(&items, &[Bounds::new([5.8, 2.0], [6.2, 4.0])]);
        assert!(clear[2].is_some(), "an obstacle not in the way changes nothing: {clear:?}");
    }

    /// Two arrows one over the other are never one line, however close in height: what is
    /// before them goes on the nearer one's shaft, not on the first one's.
    #[test]
    fn arrows_one_over_the_other_are_never_one_line() {
        let items = [item(0.0, 3.0, 0.0, 0.4, true), item(0.5, 3.5, 0.5, 0.4, true), item(-3.0, -1.0, 0.6, 1.0, false)];
        let moves = arrange_reaction(&items);
        let after = moved(&items, &moves);
        assert!((after[2].center_y - 0.5).abs() < EPS, "on the nearest shaft: {after:?}");
        assert_clear_of_arrows(&after);
    }

    #[test]
    fn nothing_moves_without_an_arrow() {
        let items = [item(0.0, 2.0, 0.0, 2.0, false), item(5.0, 6.0, 3.0, 1.0, false)];
        assert_eq!(arrange_reaction(&items), vec![[0.0, 0.0]; 2]);
    }

    // ── On the page ──────────────────────────────────────────────────────────

    /// A badly drawn chain of `n` carbons starting at `at`: bonds too long and the zig-zag
    /// uneven, so the cleanup changes its shape.
    fn sloppy_chain(mol: &mut Molecule, at: [f32; 2], n: usize) -> Vec<u32> {
        let ids: Vec<u32> = (0..n)
            .map(|k| {
                let y = if k % 2 == 0 { 0.0 } else { 0.4 + 0.3 * k as f32 };
                mol.add_atom("C".into(), [at[0] + 2.1 * k as f32, at[1] + y], 0)
            })
            .collect();
        for w in ids.windows(2) {
            mol.add_bond(w[0], w[1], BondOrder::Single);
        }
        ids
    }

    /// Text measured as if each character were 0.4 wide and a line 0.6 high around its anchor
    /// (the baseline's left end); arrows as their shaft, 0.4 high.
    fn fake_extents(mol: &Molecule) -> Extents {
        let mut e = Extents::default();
        for o in &mol.objects {
            let b = match o {
                PageObject::Text(t) => {
                    let w = 0.4 * t.text.chars().count() as f32;
                    Bounds::new([t.pos[0], t.pos[1] - 0.45], [t.pos[0] + w, t.pos[1] + 0.15])
                }
                PageObject::Arrow(a) => {
                    let b = Bounds::around([a.tail, a.head]).unwrap();
                    Bounds::new([b.min[0], b.min[1] - 0.2], [b.max[0], b.max[1] + 0.2])
                }
                _ => continue,
            };
            e.objects.insert(o.id(), b);
        }
        e
    }

    fn atoms_box(mol: &Molecule, ids: &[u32]) -> Bounds {
        Bounds::around(ids.iter().map(|&id| mol.atom_by_id(id).unwrap().pos)).unwrap()
    }

    fn object_box(mol: &Molecule, id: u32) -> Bounds {
        fake_extents(mol).objects[&id]
    }

    /// The structure's atoms relative to its first atom.
    fn shape(mol: &Molecule, ids: &[u32]) -> Vec<[f32; 2]> {
        let o = mol.atom_by_id(ids[0]).unwrap().pos;
        ids.iter().map(|&id| mol.atom_by_id(id).unwrap().pos).map(|p| [p[0] - o[0], p[1] - o[1]]).collect()
    }

    fn assert_same_shape(got: &[[f32; 2]], want: &[[f32; 2]]) {
        for (g, w) in got.iter().zip(want) {
            assert!((g[0] - w[0]).abs() < EPS && (g[1] - w[1]).abs() < EPS, "{got:?} vs {want:?}");
        }
    }

    /// What the plain 2-D cleanup makes of structure `ids` on its own.
    fn cleaned_shape(mol: &Molecule, ids: &[u32]) -> Vec<[f32; 2]> {
        let mut sub = mol.substructure(ids);
        cleanup_2d(&mut sub);
        let cleaned = shape(&sub, ids);
        assert!(cleaned != shape(mol, ids), "the test structure must need cleaning up");
        cleaned
    }

    /// A + B → C with conditions over and under the arrow, everything off the line.
    #[test]
    fn a_one_step_scheme_lines_up_on_its_fixed_arrow() {
        let mut mol = Molecule::default();
        let a = sloppy_chain(&mut mol, [-14.0, 1.0], 3);
        let plus = mol.add_text([-8.5, -0.8], "+");
        let b = sloppy_chain(&mut mol, [-6.0, 2.5], 2);
        let arrow = mol.add_arrow([0.0, 0.0], [5.0, 0.0], ArrowKind::Reaction);
        let above = mol.add_text([0.8, -0.6], "MeI");
        let below = mol.add_text([0.5, 1.0], "K_2CO_3");
        let c = sloppy_chain(&mut mol, [9.0, -2.0], 4);
        let shapes: Vec<Vec<[f32; 2]>> = [&a, &b, &c].iter().map(|s| cleaned_shape(&mol, s)).collect();
        let (above_box, below_box) = (object_box(&mol, above), object_box(&mol, below));

        assert!(mol.cleanup_reaction_scheme(fake_extents));

        let PageObject::Arrow(after) = mol.object_by_id(arrow).unwrap() else { panic!("an arrow") };
        assert_eq!((after.tail, after.head), ([0.0, 0.0], [5.0, 0.0]), "the arrow stays");
        assert_eq!(object_box(&mol, above), above_box, "conditions ride on the arrow");
        assert_eq!(object_box(&mol, below), below_box, "conditions ride on the arrow");
        for (s, want) in [&a, &b, &c].iter().zip(&shapes) {
            assert!(atoms_box(&mol, s).center()[1].abs() < EPS, "structure centred on the shaft");
            assert_same_shape(&shape(&mol, s), want);
        }
        assert!(object_box(&mol, plus).center()[1].abs() < EPS, "+ centred on the shaft");

        let arrow_box = object_box(&mol, arrow).union(above_box).union(below_box);
        let line = [atoms_box(&mol, &a), object_box(&mol, plus), atoms_box(&mol, &b), arrow_box, atoms_box(&mol, &c)];
        let g: Vec<f32> = line.windows(2).map(|w| w[1].min[0] - w[0].max[0]).collect();
        assert!(g.iter().all(|&x| x > 0.0), "order kept, nothing overlapping: {g:?}");
        assert_all_close(&g, g[0], "even gaps");
    }

    /// A → B → C: both arrows stay, B sits in the middle of the room between them, and A and C
    /// are as far from their arrows as the line's gap.
    #[test]
    fn a_two_step_scheme_keeps_both_arrows() {
        let mut mol = Molecule::default();
        let a = sloppy_chain(&mut mol, [-9.0, 2.0], 3);
        let first = mol.add_arrow([0.0, 0.0], [4.0, 0.0], ArrowKind::Reaction);
        let b = sloppy_chain(&mut mol, [4.5, -1.5], 3);
        let second = mol.add_arrow([14.0, 0.0], [18.0, 0.0], ArrowKind::Equilibrium);
        let c = sloppy_chain(&mut mol, [25.0, 3.0], 2);

        assert!(mol.cleanup_reaction_scheme(fake_extents));

        assert_eq!(mol.object_by_id(first).unwrap().key_points(), vec![[0.0, 0.0], [4.0, 0.0]]);
        assert_eq!(mol.object_by_id(second).unwrap().key_points(), vec![[14.0, 0.0], [18.0, 0.0]]);
        for s in [&a, &b, &c] {
            assert!(atoms_box(&mol, s).center()[1].abs() < EPS, "centred on the shafts");
        }
        let (first_box, second_box) = (object_box(&mol, first), object_box(&mol, second));
        let bb = atoms_box(&mol, &b);
        let (left, right) = (bb.min[0] - first_box.max[0], second_box.min[0] - bb.max[0]);
        assert!((left - right).abs() < EPS && left > 0.0, "B halfway between the arrows: {left} {right}");
        let before = first_box.min[0] - atoms_box(&mol, &a).max[0];
        let after = atoms_box(&mol, &c).min[0] - second_box.max[0];
        assert!((before - after).abs() < EPS && before > 0.0, "the line's gap on both ends: {before} {after}");
    }

    /// A compound number under a structure goes with it, keeping its place under it.
    #[test]
    fn a_caption_goes_with_its_structure() {
        let mut mol = Molecule::default();
        let a = sloppy_chain(&mut mol, [-9.0, 3.0], 3);
        let ab = atoms_box(&mol, &a);
        let caption = mol.add_text([ab.center()[0] - 0.2, ab.max[1] + 0.8], "1");
        let drop = object_box(&mol, caption).min[1] - ab.max[1];
        mol.add_arrow([0.0, 0.0], [4.0, 0.0], ArrowKind::Reaction);

        assert!(mol.cleanup_reaction_scheme(fake_extents));

        let (ab, cb) = (atoms_box(&mol, &a), object_box(&mol, caption));
        assert!(ab.center()[1].abs() < EPS, "the structure is centred, not its caption with it");
        assert!((cb.min[1] - ab.max[1] - drop).abs() < EPS, "same distance under it");
        assert!((cb.center()[0] - ab.center()[0]).abs() < EPS, "still under its middle");
    }

    /// A reagent drawn over the arrow is cleaned up but stays over it, as far from the shaft.
    #[test]
    fn a_structure_over_the_arrow_stays_over_it() {
        let mut mol = Molecule::default();
        mol.add_arrow([0.0, 0.0], [8.0, 0.0], ArrowKind::Reaction);
        let r = sloppy_chain(&mut mol, [1.0, -2.5], 3);
        let want = cleaned_shape(&mol, &r);
        let before = atoms_box(&mol, &r);

        assert!(mol.cleanup_reaction_scheme(fake_extents));

        let after = atoms_box(&mol, &r);
        assert!((after.max[1] - before.max[1]).abs() < EPS, "its bottom stays: {before:?} {after:?}");
        assert!((after.center()[0] - before.center()[0]).abs() < EPS);
        assert_same_shape(&shape(&mol, &r), &want);
    }

    /// An arrow running down the page (to a next row) stays, with its conditions, but makes no
    /// line: the structure beside it goes on the line of the arrow across the page.
    #[test]
    fn an_arrow_down_the_page_makes_no_line() {
        let mut mol = Molecule::default();
        let across = mol.add_arrow([0.0, 0.0], [4.0, 0.0], ArrowKind::Reaction);
        let down = mol.add_arrow([16.0, 2.0], [16.0, 8.0], ArrowKind::Reaction);
        let condition = mol.add_text([16.5, 5.0], "H_2");
        let p = sloppy_chain(&mut mol, [7.0, 4.0], 3);
        let condition_box = object_box(&mol, condition);

        assert!(mol.cleanup_reaction_scheme(fake_extents));

        assert_eq!(mol.object_by_id(across).unwrap().key_points(), vec![[0.0, 0.0], [4.0, 0.0]]);
        assert_eq!(mol.object_by_id(down).unwrap().key_points(), vec![[16.0, 2.0], [16.0, 8.0]]);
        assert_eq!(object_box(&mol, condition), condition_box, "rides on the arrow down");
        assert!(atoms_box(&mol, &p).center()[1].abs() < EPS, "on the line across, not at 5");
    }

    /// An arrow running down the page is never covered: the structure that would be laid out onto
    /// it (after the arrow across, at the line's gap) is left exactly as drawn.
    #[test]
    fn nothing_is_put_onto_an_arrow_down_the_page() {
        let mut mol = Molecule::default();
        mol.add_arrow([0.0, 0.0], [4.0, 0.0], ArrowKind::Reaction);
        let down = mol.add_arrow([9.0, -1.0], [9.0, 1.0], ArrowKind::Reaction);
        let p = sloppy_chain(&mut mol, [7.0, 5.0], 3);
        cleaned_shape(&mol, &p);
        let before = mol.clone();

        assert!(mol.cleanup_reaction_scheme(fake_extents));

        let down_box = object_box(&mol, down);
        for &id in &p {
            let at = mol.atom_by_id(id).unwrap().pos;
            assert_eq!(at, before.atom_by_id(id).unwrap().pos, "atom {id} as drawn");
            assert!(!Bounds::new(at, at).overlaps(&down_box) && !overlap(&atoms_box(&mol, &p), &down_box));
        }

        // A lone carbon below the arrow down the page is not put onto its shaft.
        let mut mol = Molecule::default();
        mol.add_arrow([0.0, 0.0], [4.0, 0.0], ArrowKind::Reaction);
        let down = mol.add_arrow([8.5, -1.0], [8.5, 1.0], ArrowKind::Reaction);
        let c = mol.add_atom("C".into(), [8.5, 5.0], 0);
        assert!(mol.cleanup_reaction_scheme(fake_extents));
        let at = mol.atom_by_id(c).unwrap().pos;
        assert_eq!(at, [8.5, 5.0], "left as drawn, not on the shaft {:?}", object_box(&mol, down));
    }

    /// A structure that fitted between two arrows as drawn but no longer does once cleaned up is
    /// left exactly as drawn — atoms and caption — while the rest of the scheme is tidied.
    #[test]
    fn a_room_the_cleanup_makes_too_crowded_is_left_exactly_as_drawn() {
        let mut mol = Molecule::default();
        mol.add_arrow([0.0, 0.0], [3.0, 0.0], ArrowKind::Reaction);
        mol.add_arrow([4.0, 0.0], [7.0, 0.0], ArrowKind::Reaction);
        let crowded = vec![mol.add_atom("C".into(), [3.2, 2.0], 0), mol.add_atom("C".into(), [3.8, 2.3], 0)];
        mol.add_bond(crowded[0], crowded[1], BondOrder::Single);
        let caption = mol.add_text([3.3, 3.2], "1");
        let product = sloppy_chain(&mut mol, [10.0, 3.0], 3);
        let cleaned = cleaned_shape(&mol, &crowded);
        let width = cleaned.iter().map(|p| p[0]).fold(f32::NEG_INFINITY, f32::max)
            - cleaned.iter().map(|p| p[0]).fold(f32::INFINITY, f32::min);
        assert!(width > 1.0, "cleaned up it is wider than the room between the arrows: {width}");
        let before = mol.clone();

        assert!(mol.cleanup_reaction_scheme(fake_extents));

        for &id in &crowded {
            assert_eq!(mol.atom_by_id(id).unwrap().pos, before.atom_by_id(id).unwrap().pos, "atom {id} as drawn");
        }
        assert_eq!(mol.object_by_id(caption), before.object_by_id(caption), "caption as drawn");
        assert!(atoms_box(&mol, &product).center()[1].abs() < EPS, "the product is still put on the line");
    }

    /// A bond or an arrow's shaft, end to end.
    type Segment = [[f32; 2]; 2];

    /// Whether segments `p` and `q` cross (touching at an end does not count).
    fn cross(p: Segment, q: Segment) -> bool {
        let side =
            |a: [f32; 2], b: [f32; 2], c: [f32; 2]| (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
        let (d1, d2) = (side(q[0], q[1], p[0]), side(q[0], q[1], p[1]));
        let (d3, d4) = (side(p[0], p[1], q[0]), side(p[0], p[1], q[1]));
        d1 * d2 < 0.0 && d3 * d4 < 0.0
    }

    /// The structures, each with its box (atoms only) and its bonds as segments, and the
    /// arrows' shafts.
    fn layout(mol: &Molecule) -> (Vec<(Bounds, Vec<Segment>)>, Vec<Segment>) {
        let pos = |id: u32| mol.atom_by_id(id).unwrap().pos;
        let structures = structures(mol)
            .iter()
            .map(|s| {
                let bonds =
                    mol.bonds.iter().filter(|b| s.contains(&b.begin)).map(|b| [pos(b.begin), pos(b.end)]).collect();
                (atoms_box(mol, s), bonds)
            })
            .collect();
        let shafts = mol.objects.iter().filter_map(|o| o.as_arrow()).map(|a| [a.tail, a.head]).collect();
        (structures, shafts)
    }

    /// No two structures that were apart overlap after the cleanup, no bond crosses a bond of
    /// another structure or an arrow it did not cross before.
    fn assert_no_new_collisions(before: &Molecule, after: &Molecule) {
        let ((was, shafts), (now, _)) = (layout(before), layout(after));
        for i in 0..now.len() {
            for &shaft in &shafts {
                for k in 0..now[i].1.len() {
                    if !cross(was[i].1[k], shaft) {
                        assert!(!cross(now[i].1[k], shaft), "structure {i} now crosses an arrow: {now:?}");
                    }
                }
            }
            for j in i + 1..now.len() {
                if !overlap(&was[i].0, &was[j].0) {
                    assert!(!overlap(&now[i].0, &now[j].0), "structures {i} and {j} now overlap: {now:?}");
                }
                for (k, &p) in now[i].1.iter().enumerate() {
                    for (l, &q) in now[j].1.iter().enumerate() {
                        if !cross(was[i].1[k], was[j].1[l]) {
                            assert!(!cross(p, q), "bonds of structures {i} and {j} now cross: {now:?}");
                        }
                    }
                }
            }
        }
    }

    /// Whether structure `ids` is exactly as in `before`.
    fn as_drawn(mol: &Molecule, before: &Molecule, ids: &[u32]) -> bool {
        ids.iter().all(|&id| mol.atom_by_id(id).unwrap().pos == before.atom_by_id(id).unwrap().pos)
    }

    /// A stretch is checked against what is left as drawn where it really is: the drawn shape,
    /// not the cleaned-up one centred there. A product laid out onto a structure that is
    /// left as drawn (it would cover an arrow down the page) is left as drawn too.
    #[test]
    fn a_stretch_keeps_clear_of_a_structure_left_as_drawn_as_it_was_drawn() {
        let mut mol = Molecule::default();
        mol.add_arrow([6.0, 0.0], [9.0, 0.0], ArrowKind::Reaction);
        let product = sloppy_chain(&mut mol, [10.0, -1.5], 3);
        mol.add_arrow([5.0, 3.0], [9.0, 3.0], ArrowKind::Reaction);
        mol.add_arrow([11.0, 2.0], [11.0, 4.0], ArrowKind::Reaction);
        let lower: Vec<u32> = [[10.0, 4.0], [12.0, 0.3], [14.0, 4.0]].map(|p| mol.add_atom("C".into(), p, 0)).to_vec();
        for w in lower.windows(2) {
            mol.add_bond(w[0], w[1], BondOrder::Single);
        }
        let before = mol.clone();

        assert!(mol.cleanup_reaction_scheme(fake_extents));

        assert!(as_drawn(&mol, &before, &lower), "the lower structure would cover the arrow down");
        assert_no_new_collisions(&before, &mol);
        let (pb, lb) = (atoms_box(&mol, &product), atoms_box(&mol, &lower));
        assert!(!overlap(&pb, &lb), "the product is not put onto it: {pb:?} {lb:?}");
        if !as_drawn(&mol, &before, &product) {
            assert_same_shape(&shape(&mol, &product), &cleaned_shape(&before, &product));
        }
    }

    /// The same in [`plan_reaction`] alone: an item whose stretch cannot be laid out is in the
    /// way where it was drawn, not where its cleaned-up box would be.
    #[test]
    fn plan_reaction_checks_against_the_drawn_box_of_what_is_left_as_drawn() {
        let mut items = [
            item(0.0, 3.0, 0.0, 0.4, true),
            item(5.0, 7.0, 3.0, 2.0, false), // laid out where it is, before the second arrow
            item(10.0, 13.0, 3.0, 0.4, true),
            item(16.0, 18.0, 3.0, 1.0, false), // after it, onto the obstacle: left as drawn
        ];
        let down = Bounds::new([16.8, 2.0], [17.2, 4.0]);
        // Cleaned up it was small and out of the way; drawn it reaches up onto the first line.
        items[3].drawn = Bounds::new([3.0, 0.1], [6.0, 4.0]);
        let moves = plan_reaction(&items, &[down]);
        assert_eq!(moves[3], None, "{moves:?}");
        assert_eq!(moves[1], None, "would land on the drawn box: {moves:?}");
    }

    /// With only arrows down the page there is no line, yet a structure the cleanup makes
    /// bigger is not left over the arrow: it stays as drawn.
    #[test]
    fn with_only_an_arrow_down_the_page_nothing_is_cleaned_up_onto_it() {
        let mut mol = Molecule::default();
        mol.add_arrow([10.0, -2.0], [10.0, 2.0], ArrowKind::Reaction);
        let chain: Vec<u32> = (0..8)
            .map(|k| mol.add_atom("C".into(), [4.5 + 0.3 * k as f32, if k % 2 == 0 { 0.0 } else { 0.15 }], 0))
            .collect();
        for w in chain.windows(2) {
            mol.add_bond(w[0], w[1], BondOrder::Single);
        }
        let mut cleaned = mol.substructure(&chain);
        cleanup_2d(&mut cleaned);
        let grown = atoms_box(&cleaned, &chain);
        assert!(grown.width() > 6.0, "the cleanup makes it reach the arrow from where it is: {grown:?}");
        let before = mol.clone();

        mol.cleanup_reaction_scheme(fake_extents);

        assert!(as_drawn(&mol, &before, &chain), "left as drawn: {:?}", atoms_box(&mol, &chain));
        assert_no_new_collisions(&before, &mol);
    }

    /// Through the editor with its real fonts: A cleaned up and laid out must not cross B,
    /// which is left as drawn; and it is one undo step.
    #[test]
    fn the_editor_never_lays_a_structure_across_one_left_as_drawn() {
        let mut editor = crate::widget::ChemStructEditor::default();
        let mol = &mut editor.molecule;
        mol.add_arrow([0.0, 0.0], [3.0, 0.0], ArrowKind::Reaction);
        mol.add_arrow([10.0, 0.9], [13.0, 0.9], ArrowKind::Reaction);
        mol.add_arrow([8.5, -1.0], [8.5, 1.0], ArrowKind::Reaction);
        for (p, q) in
            [([5.806, 2.787], [13.306, 1.491]), ([5.190, 1.473], [11.482, -0.711]), ([15.494, 0.519], [23.450, 0.441])]
        {
            let a = mol.add_atom("C".into(), p, 0);
            let b = mol.add_atom("C".into(), q, 0);
            mol.add_bond(a, b, BondOrder::Single);
        }
        let before = editor.molecule.clone();
        let depth = editor.undo_stack.len();

        assert!(editor.cleanup_reaction(), "D is still tidied");
        assert_eq!(editor.undo_stack.len(), depth + 1, "one undo step");
        assert_no_new_collisions(&before, &editor.molecule);
        let b = crate::molecule::reaction_table::structures(&before);
        assert!(as_drawn(&editor.molecule, &before, &b[1]), "B is left as drawn (it is in the way of the arrows)");
        assert!(editor.undo());
        assert_eq!(editor.molecule, before, "one Undo is the drawing before the cleanup");
    }

    #[test]
    fn without_an_arrow_nothing_changes() {
        let mut mol = Molecule::default();
        sloppy_chain(&mut mol, [0.0, 0.0], 3);
        mol.add_text([5.0, 0.0], "+");
        let before = mol.clone();
        assert!(!mol.cleanup_reaction_scheme(fake_extents));
        assert_eq!(mol, before);
    }
}
