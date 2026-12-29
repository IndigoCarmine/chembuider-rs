//! What is placed over or under an arrow, and stays so: a reagent drawn as a structure, a text, a
//! symbol ([`OnArrow`]).
//!
//! Each is centred on the middle of the arrow's shaft, its box so many points clear of the shaft; the
//! next on the same side as far from the one before. Where they go is worked out from the drawing as it
//! is ([`Molecule::place_on_arrows`]), so they follow an arrow that is moved, turned or made longer, and
//! give way as they grow. What only lies there, put by hand or by a version that did not know this, is
//! left alone: what is placed goes round it.
//!
//! What is bonded to a structure that is on no arrow is part of that, and on the arrow no more. A structure
//! cut in two stays as it was drawn, and can be taken off by halves.
//!
//! In a layout frame they are no cells of their own but part of their arrow's: the row makes room for
//! them, and the frame is drawn round them ([`super::layout`]). Off the arrow, or left by one that is
//! deleted, they are cells.
//!
//! It is saved with the drawing. A ChemDraw file has the positions only.

use std::collections::HashSet;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use super::Molecule;
use super::cdx_shape::object::ArrowShape;
use super::layout::LayoutCell;
use super::page::{ArrowKind, ArrowLine, PageArrow, PageObject};
use super::reaction_cleanup::{Bounds, Extents, across, caption_of, riding_on};
use crate::widget::DEFAULT_BOND_LENGTH;

/// How far what is on an arrow is off its shaft, in points, where nobody has said: half the size of
/// the labels, and more than an arrow's head reaches out.
pub const DEFAULT_ARROW_GAP: f32 = 5.0;
/// The gaps there can be, in points.
pub const ARROW_GAPS: std::ops::RangeInclusive<f32> = 0.0..=72.0;
/// A point, in molecule units.
const PT: f32 = DEFAULT_BOND_LENGTH / 14.4;
/// An arrow's head is so many times as long as half its width.
const HEAD: f32 = 4.0;
/// A move shorter than this is none.
const SETTLED: f32 = 1e-3;

/// A side of an arrow. Of one that runs straight up or down, `Above` is the left.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum ArrowSide {
    Below,
    #[default]
    #[serde(other)]
    Above,
}

/// A structure (with its captions) or a page object placed over or under an arrow.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OnArrow {
    /// The arrow's id: a reaction arrow, or a straight one among the shapes.
    pub arrow: u32,
    pub side: ArrowSide,
    /// The room between the shaft and it, or between the one before it and it, in points.
    pub gap: f32,
    /// A structure cut in two is one still, in its place as it was drawn, until one of its
    /// pieces is moved.
    pub what: LayoutCell,
}

impl Default for OnArrow {
    fn default() -> Self {
        Self { arrow: 0, side: ArrowSide::default(), gap: DEFAULT_ARROW_GAP, what: LayoutCell::default() }
    }
}

/// The straight arrow `object` is, as a plain one from its tail to its head: a reaction or
/// equilibrium arrow, or one of the other kinds (retrosynthesis, crossed out, …) but the arc.
pub(crate) fn straight(object: &PageObject) -> Option<PageArrow> {
    let arrow = match object {
        PageObject::Arrow(a) => a.clone(),
        PageObject::Shape(s) if s.arrow_shape().is_some_and(|shape| shape != ArrowShape::Arc) => {
            PageArrow { line: ArrowLine::default(), ..s.to_arrow(ArrowKind::Reaction)? }
        }
        _ => return None,
    };
    (direction(&arrow).is_some()).then_some(arrow)
}

/// The arrow's direction, as a unit vector.
pub(crate) fn direction(a: &PageArrow) -> Option<[f32; 2]> {
    let d = [a.head[0] - a.tail[0], a.head[1] - a.tail[1]];
    let length = d[0].hypot(d[1]);
    (length > 1e-6).then(|| d.map(|x| x / length))
}

pub(crate) fn length(a: &PageArrow) -> f32 {
    (a.head[0] - a.tail[0]).hypot(a.head[1] - a.tail[1])
}

/// The unit vector out of `arrow` towards `side`.
pub(crate) fn out(arrow: &PageArrow, side: ArrowSide) -> [f32; 2] {
    let [x, y] = direction(arrow).unwrap_or([1.0, 0.0]);
    let n = [y, -x];
    // Up the page, or to the left where it is neither.
    let up = if n[1].abs() > 1e-3 { n[1] < 0.0 } else { n[0] < 0.0 };
    if up == (side == ArrowSide::Above) { n } else { n.map(|v| -v) }
}

/// How far the point `p` is out of the line of `arrow` along its normal `n`.
pub(crate) fn off(arrow: &PageArrow, n: [f32; 2], p: [f32; 2]) -> f32 {
    (p[0] - arrow.tail[0]) * n[0] + (p[1] - arrow.tail[1]) * n[1]
}

/// How far a box reaches from its middle along the unit vector `n`.
fn reach(b: &Bounds, n: [f32; 2]) -> f32 {
    (n[0].abs() * b.width() + n[1].abs() * (b.max[1] - b.min[1])) * 0.5
}

/// How far `object`, which is `arrow`, reaches out of its shaft's line, its head included.
fn half_width(object: &PageObject, arrow: &PageArrow, measure: &mut impl FnMut(&Molecule) -> Extents) -> f32 {
    let mut level = object.clone();
    let [x, y] = direction(arrow).unwrap_or([1.0, 0.0]);
    match &mut level {
        PageObject::Arrow(a) => a.head = [a.tail[0] + length(arrow), a.tail[1]],
        PageObject::Shape(s) => s.rotate_about(arrow.tail, -y.atan2(x)),
        _ => return 0.0,
    }
    let (id, middle) = (object.id(), arrow.tail[1]);
    let mut alone = Molecule::default();
    alone.objects.push(level);
    let b = measure(&alone).objects.remove(&id);
    b.map_or(0.0, |b| (middle - b.min[1]).max(b.max[1] - middle).max(0.0))
}

impl Molecule {
    /// What is on arrow `arrow`, in order: on each side outward from the shaft.
    pub fn on_arrow(&self, arrow: u32) -> impl Iterator<Item = &OnArrow> {
        self.on_arrows.iter().filter(move |on| on.arrow == arrow)
    }

    /// What of `atoms` and `objects` is on an arrow.
    pub(crate) fn on_arrow_with(&self, atoms: &HashSet<u32>, objects: &HashSet<u32>) -> Vec<usize> {
        let touched = |on: &OnArrow| {
            on.what.atoms.iter().any(|a| atoms.contains(a)) || on.what.objects.iter().any(|o| objects.contains(o))
        };
        (0..self.on_arrows.len()).filter(|&k| touched(&self.on_arrows[k])).collect()
    }

    /// The gap of what is on the arrows, that of the one placed last; `None` with nothing there.
    pub(crate) fn placed_gap(&self) -> Option<f32> {
        self.on_arrows.last().map(|on| on.gap)
    }

    /// All the atoms, and all the page objects, that are on an arrow.
    pub(crate) fn all_on_arrows(&self) -> (HashSet<u32>, HashSet<u32>) {
        let what = || self.on_arrows.iter().map(|on| &on.what);
        (what().flat_map(|c| c.atoms.clone()).collect(), what().flat_map(|c| c.objects.clone()).collect())
    }

    /// Put `what` on side `side` of arrow `arrow`, after `at` of those there. It leaves the layout frame it
    /// was in, and the arrow it was on. It is not moved yet ([`place_on_arrows`](Self::place_on_arrows)).
    pub(crate) fn put_on_arrow(&mut self, arrow: u32, side: ArrowSide, gap: f32, at: usize, what: Vec<LayoutCell>) {
        let atoms: HashSet<u32> = what.iter().flat_map(|c| c.atoms.iter().copied()).collect();
        let objects: HashSet<u32> = what.iter().flat_map(|c| c.objects.iter().copied()).collect();
        self.take_off_arrows(&atoms, &objects);
        self.take_out_of_layouts(&atoms, &objects);
        let mut there = (0..self.on_arrows.len())
            .filter(|&k| self.on_arrows[k].arrow == arrow && self.on_arrows[k].side == side)
            .skip(at);
        let k = there.next().unwrap_or(self.on_arrows.len());
        self.on_arrows.splice(k..k, what.into_iter().map(|what| OnArrow { arrow, side, gap, what }));
    }

    /// Have `atoms` and `objects` be on no arrow any more; they stay where they are.
    pub(crate) fn take_off_arrows(&mut self, atoms: &HashSet<u32>, objects: &HashSet<u32>) {
        for on in &mut self.on_arrows {
            on.what.atoms.retain(|a| !atoms.contains(a));
            on.what.objects.retain(|o| !objects.contains(o));
        }
        self.on_arrows.retain(|on| !on.what.is_empty());
    }

    /// The structures `what` is made of, a cell each, with the captions that are under it, or else under
    /// none: more than one of a structure that has been cut in two. `extents` may be empty; the captions
    /// are then told by their positions.
    pub(crate) fn pieces(&self, what: &LayoutCell, extents: &Extents) -> Vec<LayoutCell> {
        let own: HashSet<u32> = what.atoms.iter().copied().collect();
        let mut pieces: Vec<LayoutCell> = Vec::new();
        if !own.is_empty() {
            let parts = self.structures().into_iter().map(|s| s.into_iter().filter(|a| own.contains(a)).collect());
            pieces.extend(parts.map(|atoms| LayoutCell { atoms, objects: Vec::new() }).filter(|c| !c.is_empty()));
        }
        if pieces.len() < 2 {
            return vec![what.clone()];
        }
        let bodies: Vec<Bounds> = pieces.iter().map(|c| self.cell_box(c, extents).body).collect();
        let largest = (0..pieces.len()).max_by_key(|&k| pieces[k].atoms.len()).unwrap_or(0);
        for &o in &what.objects {
            let text = self.cell_box(&LayoutCell { atoms: Vec::new(), objects: vec![o] }, extents).outer;
            let under = Self::captioned(&text, bodies.iter().copied().enumerate());
            pieces[under.unwrap_or(largest)].objects.push(o);
        }
        pieces
    }

    /// Have the structures on the arrows that have been bonded, since `before`, to one that was on none be
    /// part of that: they are on no arrow any more, nor are their captions.
    pub(crate) fn release_joined(&mut self, before: &Molecule) {
        if self.on_arrows.is_empty() || before.on_arrows.is_empty() || self.bonds == before.bonds {
            return;
        }
        let (placed, _) = before.all_on_arrows();
        let free: HashSet<u32> = before.atoms.iter().map(|a| a.id).filter(|a| !placed.contains(a)).collect();
        let joined = self.structures().into_iter().filter(|s| {
            let has = |ids: &HashSet<u32>| s.iter().any(|a| ids.contains(a));
            has(&placed) && has(&free)
        });
        let joined: HashSet<u32> = joined.flatten().collect();
        if joined.is_empty() {
            return;
        }
        let pieces = before.on_arrows.iter().flat_map(|on| before.pieces(&on.what, &Extents::default()));
        let captions = pieces.filter(|c| c.atoms.iter().any(|a| joined.contains(a))).flat_map(|c| c.objects).collect();
        self.take_off_arrows(&joined, &captions);
    }

    /// Put the captions of structures on the arrows that have been moved since `before` without their
    /// structure back under it.
    pub(crate) fn captions_back(&mut self, before: &Molecule) {
        let mut back: Vec<PageObject> = Vec::new();
        for on in self.on_arrows.iter().filter(|on| !on.what.atoms.is_empty() && !on.what.objects.is_empty()) {
            let of = |mol: &Molecule, a: u32| mol.atom_by_id(a).map(|a| a.pos);
            if on.what.atoms.iter().any(|&a| of(self, a) != of(before, a)) {
                continue;
            }
            let first = on.what.atoms[0];
            let Some(was) = before.on_arrows.iter().find(|on| on.what.atoms.contains(&first)) else { continue };
            for id in on.what.objects.iter().filter(|o| was.what.objects.contains(o)) {
                let (Some(PageObject::Text(now)), Some(PageObject::Text(then))) =
                    (self.object_by_id(*id), before.object_by_id(*id))
                else {
                    continue;
                };
                if now.pos != then.pos && *then == (super::PageText { pos: then.pos, ..now.clone() }) {
                    back.push(PageObject::Text(then.clone()));
                }
            }
        }
        for o in back {
            if let Some(slot) = self.object_by_id_mut(o.id()) {
                *slot = o;
            }
        }
    }

    /// Have what is on the arrows listed as in `before`, if it is the same: in the same order on each side
    /// of each arrow.
    pub(crate) fn keep_arrow_order(&mut self, before: &Molecule) {
        let sorted = |mol: &Molecule| {
            let mut on = mol.on_arrows.clone();
            on.sort_by_key(|on| (on.arrow, on.side == ArrowSide::Below));
            on
        };
        if self.on_arrows != before.on_arrows && sorted(self) == sorted(before) {
            self.on_arrows = before.on_arrows.clone();
        }
    }

    /// Drop what does not hold: an arrow that is gone, what is gone or is in a layout frame or on two
    /// arrows. For what is saved, and what is read.
    pub(super) fn check_on_arrows(&mut self) {
        if self.on_arrows.is_empty() {
            return;
        }
        let atoms: HashSet<u32> = self.atoms.iter().map(|a| a.id).collect();
        let alone =
            self.objects.iter().filter(|o| self.stands_alone(o) && straight(o).is_none() && o.as_table().is_none());
        let objects: HashSet<u32> = alone.map(PageObject::id).collect();
        let arrows: HashSet<u32> = self.objects.iter().filter(|o| straight(o).is_some()).map(PageObject::id).collect();
        let cells = || self.layouts.iter().flat_map(|f| &f.cells);
        let mut seen: HashSet<u32> = cells().flat_map(|c| c.atoms.iter().chain(&c.objects)).copied().collect();
        self.on_arrows.retain_mut(|on| {
            if !arrows.contains(&on.arrow) || on.what.objects.contains(&on.arrow) {
                return false;
            }
            on.gap = if on.gap.is_finite() { on.gap } else { DEFAULT_ARROW_GAP };
            on.gap = on.gap.clamp(*ARROW_GAPS.start(), *ARROW_GAPS.end());
            on.what.atoms.retain(|a| atoms.contains(a) && seen.insert(*a));
            on.what.objects.retain(|o| objects.contains(o) && seen.insert(*o));
            !on.what.is_empty()
        });
    }

    /// Bring what is on the arrows up to date with the drawing: atoms drawn onto a structure go with
    /// it, what was deleted goes. A structure joined to one in a layout frame is that one's. What was on an
    /// arrow of a layout frame that is gone, or is no straight one any more, takes its place there.
    pub(crate) fn refresh_on_arrows(&mut self) {
        if self.on_arrows.is_empty() {
            return;
        }
        let structures = self.structures();
        let framed: HashSet<u32> =
            self.layouts.iter().flat_map(|f| &f.cells).flat_map(|c| c.atoms.iter().copied()).collect();
        for on in &mut self.on_arrows {
            let own: HashSet<u32> = on.what.atoms.drain(..).collect();
            let whole = structures.iter().filter(|s| s.iter().any(|a| own.contains(a)));
            on.what.atoms.extend(whole.filter(|s| !s.iter().any(|a| framed.contains(a))).flatten());
        }
        let mut left: Vec<(u32, Vec<LayoutCell>)> = Vec::new();
        for on in self.on_arrows.iter().filter(|on| self.object_by_id(on.arrow).and_then(straight).is_none()) {
            match left.iter_mut().find(|(arrow, _)| *arrow == on.arrow) {
                Some((_, what)) => what.push(on.what.clone()),
                None => left.push((on.arrow, vec![on.what.clone()])),
            }
        }
        self.on_arrows.retain(|on| !left.iter().any(|(arrow, _)| *arrow == on.arrow));
        for (arrow, what) in left {
            let pieces = what.iter().flat_map(|c| self.pieces(c, &Extents::default())).collect();
            self.put_beside_in_layout(arrow, pieces);
        }
        self.check_on_arrows();
    }

    /// The structures that lie over or under `arrow` without having been put on one or in a frame, each
    /// with the side it is on.
    pub(crate) fn lying_on(&self, arrow: &PageArrow, extents: &Extents) -> Vec<(ArrowSide, LayoutCell)> {
        let (placed, _) = self.all_on_arrows();
        let cells = self.layouts.iter().flat_map(|f| &f.cells);
        let framed: HashSet<u32> = cells.flat_map(|c| c.atoms.iter().copied()).collect();
        let n = out(arrow, ArrowSide::Above);
        let free = self.structures().into_iter().filter(|s| !placed.contains(&s[0]) && !framed.contains(&s[0]));
        let mut lying: Vec<(f32, LayoutCell)> = free
            .filter_map(|atoms| {
                let cell = LayoutCell { atoms, objects: Vec::new() };
                let b = self.cell_box(&cell, extents).body;
                riding_on(arrow, &b)?;
                Some((off(arrow, n, b.center()), cell))
            })
            .collect();
        lying.sort_by(|a, b| a.0.abs().total_cmp(&b.0.abs()));
        let side = |far: f32| if far >= 0.0 { ArrowSide::Above } else { ArrowSide::Below };
        lying.into_iter().map(|(far, cell)| (side(far), cell)).collect()
    }

    /// The texts under the structure `atoms` that are its captions and nothing else's.
    pub(crate) fn captions_under(&self, atoms: &[u32], extents: &Extents) -> Vec<u32> {
        let cell = LayoutCell { atoms: atoms.to_vec(), objects: Vec::new() };
        let body = self.cell_box(&cell, extents).body;
        let (_, placed) = self.all_on_arrows();
        let cells = self.layouts.iter().flat_map(|f| &f.cells);
        let taken: HashSet<u32> = cells.flat_map(|c| c.objects.iter().copied()).chain(placed).collect();
        let on_arrow =
            |b: &Bounds| self.objects.iter().filter_map(PageObject::as_arrow).any(|a| riding_on(a, b).is_some());
        let texts = self.objects.iter().filter(|o| o.as_text().is_some_and(|t| t.text != "+"));
        let mut under = Vec::new();
        for id in texts.map(PageObject::id).filter(|id| !taken.contains(id)) {
            let Some(b) = extents.objects.get(&id) else { continue };
            if caption_of(&body, b) && !on_arrow(b) {
                under.push(id);
            }
        }
        under
    }

    /// Put what is on the arrows where it belongs (see the [module docs](self)). `measure` gives a
    /// drawing's boxes; it is asked for a part of this one. Returns whether anything moved.
    pub(crate) fn place_on_arrows(&mut self, measure: &mut impl FnMut(&Molecule) -> Extents) -> bool {
        if self.on_arrows.is_empty() {
            return false;
        }
        let mut arrows: Vec<u32> = Vec::new();
        self.on_arrows.iter().for_each(|on| {
            if !arrows.contains(&on.arrow) {
                arrows.push(on.arrow);
            }
        });
        // What is placed, and all that may lie by the arrows by hand: the structures and texts with a
        // point near one.
        let shafts: Vec<PageArrow> =
            arrows.iter().filter_map(|&id| self.object_by_id(id)).filter_map(straight).collect();
        let near = |p: [f32; 2]| {
            shafts.iter().any(|a| {
                let far = length(a) + 12.0;
                (p[0] - (a.tail[0] + a.head[0]) * 0.5).abs() < far && (p[1] - (a.tail[1] + a.head[1]) * 0.5).abs() < far
            })
        };
        let (placed_atoms, placed_objects) = self.all_on_arrows();
        let position = |id: u32| self.atom_by_id(id).is_some_and(|a| near(a.pos));
        let structures: Vec<Vec<u32>> =
            self.structures().into_iter().filter(|s| s.iter().any(|&a| position(a))).collect();
        let atoms: HashSet<u32> = structures.iter().flatten().copied().chain(placed_atoms.iter().copied()).collect();
        let texts = self.objects.iter().filter_map(PageObject::as_text).filter(|t| near(t.pos)).map(|t| t.id);
        let texts: Vec<u32> = texts.filter(|t| !placed_objects.contains(t)).collect();
        let objects: HashSet<u32> = texts.iter().chain(&placed_objects).copied().collect();
        let extents = measure(&self.part(&atoms, &objects));
        // Each with something of it, to know it by.
        let mut lying: Vec<(u32, Bounds)> = structures
            .into_iter()
            .filter(|s| !placed_atoms.contains(&s[0]))
            .map(|atoms| (atoms[0], self.cell_box(&LayoutCell { atoms, objects: Vec::new() }, &extents).body))
            .collect();
        lying.extend(texts.iter().filter_map(|t| Some((*t, *extents.objects.get(t)?))));

        let mut moved = false;
        for id in arrows {
            let Some(object) = self.object_by_id(id).cloned() else { continue };
            let Some(arrow) = straight(&object) else { continue };
            let wide = half_width(&object, &arrow, measure);
            let u = direction(&arrow).unwrap_or([1.0, 0.0]);
            let middle = [0, 1].map(|k| (arrow.tail[k] + arrow.head[k]) * 0.5);
            // Only the end of a plain arrow is as wide as its head.
            let pointed = matches!(&object, PageObject::Arrow(a) if a.kind == ArrowKind::Reaction);
            let clear = if pointed { length(&arrow) * 0.5 - HEAD * wide } else { 0.0 };
            // The other members of its layout frame are in no way: the frame has them make room.
            let cells = self.layouts.iter().map(|f| &f.cells).find(|c| c.iter().any(|c| c.objects.contains(&id)));
            let others = cells.into_iter().flatten().filter(|c| !c.objects.contains(&id));
            let members: HashSet<u32> = others.flat_map(|c| c.atoms.iter().chain(&c.objects)).copied().collect();
            for side in [ArrowSide::Above, ArrowSide::Below] {
                let n = out(&arrow, side);
                // How far out the stretch along `n` that each thing lying there takes is.
                let in_way: Vec<(Bounds, f32)> = lying
                    .iter()
                    .filter(|(own, _)| !members.contains(own))
                    .map(|(_, b)| b)
                    .filter(|b| riding_on(&arrow, b).is_some() && off(&arrow, n, b.center()) > 0.0)
                    .map(|b| (*b, off(&arrow, n, b.center()) + reach(b, n)))
                    .collect();
                let mut from = None;
                for k in 0..self.on_arrows.len() {
                    let on = &self.on_arrows[k];
                    if (on.arrow, on.side) != (id, side) {
                        continue;
                    }
                    let what = on.what.clone();
                    let gap = on.gap * PT;
                    let b = self.cell_box(&what, &extents).outer;
                    let r = reach(&b, n);
                    let touches = gap < wide && reach(&b, u) > clear;
                    let mut near = from.unwrap_or(if touches { wide } else { 0.0 }) + gap;
                    let at = |near: f32| [0, 1].map(|i| middle[i] + n[i] * (near + r) - b.center()[i]);
                    // Past what lies in its way, one after the other.
                    for _ in 0..in_way.len() {
                        let (here, s) = (b.translate(at(near)), gap - SETTLED);
                        let wide = Bounds::new([here.min[0] - s, here.min[1] - s], [here.max[0] + s, here.max[1] + s]);
                        let hit = in_way.iter().filter(|(o, far)| wide.overlaps(o) && *far + gap > near + SETTLED);
                        let Some(far) = hit.map(|(_, far)| *far).reduce(f32::max) else { break };
                        near = far + gap;
                    }
                    let d = at(near);
                    if d.iter().any(|v| v.abs() >= SETTLED) && d.iter().all(|v| v.is_finite()) {
                        self.translate_cell(&what, d);
                        moved = true;
                    }
                    from = Some(near + 2.0 * r);
                }
            }
        }
        moved
    }

    /// The box round all that is on arrow `arrow`, `None` with nothing there.
    pub(crate) fn on_arrow_box(&self, arrow: u32, extents: &Extents) -> Option<Bounds> {
        self.on_arrow(arrow).map(|on| self.cell_box(&on.what, extents).outer).reduce(Bounds::union)
    }
}

/// Where something with the box `b`, being dragged, would go on `arrow`, on which `there` is (each with
/// its side and its box, in order): the side, and after how many of those there. `None` where it is not
/// by the arrow: its middle is to be over or under the shaft, and its near side at most a bond further
/// out than all that is there.
pub(crate) fn drop_on(arrow: &PageArrow, there: &[(ArrowSide, Bounds)], b: &Bounds) -> Option<(ArrowSide, usize)> {
    let (along, _, _) = across(arrow, b)?;
    if !(0.0..=length(arrow)).contains(&along) {
        return None;
    }
    let up = off(arrow, out(arrow, ArrowSide::Above), b.center());
    let side = if up >= -SETTLED { ArrowSide::Above } else { ArrowSide::Below };
    let n = out(arrow, side);
    let there = || there.iter().filter(|(s, _)| *s == side).map(|(_, b)| (off(arrow, n, b.center()), reach(b, n)));
    let top = there().map(|(middle, half)| middle + half).fold(0.0, f32::max);
    let middle = up.abs();
    (middle - reach(b, n) <= top + DEFAULT_BOND_LENGTH)
        .then(|| (side, there().filter(|(there, _)| *there < middle).count()))
}

/// Read what a file says is on its arrows as far as it makes sense: a value that is none is the usual, and
/// what has no arrow is left out. Damage here costs no more than this.
pub(super) fn read_on_arrows<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<OnArrow>, D::Error> {
    fn read<T: DeserializeOwned>(from: &Value, key: &str) -> Option<T> {
        from.get(key).and_then(|v| T::deserialize(v).ok())
    }
    let ids = |from: &Value, key: &str| -> Vec<u32> {
        let list: Vec<Value> = read(from, key).unwrap_or_default();
        list.iter().filter_map(|v| u32::deserialize(v).ok()).collect()
    };
    let on = |v: &Value| {
        let what = v.get("what")?;
        Some(OnArrow {
            arrow: read(v, "arrow")?,
            side: read(v, "side").unwrap_or_default(),
            gap: read(v, "gap").unwrap_or(DEFAULT_ARROW_GAP),
            what: LayoutCell { atoms: ids(what, "atoms"), objects: ids(what, "objects") },
        })
    };
    let all = Value::deserialize(from)?;
    Ok(all.as_array().into_iter().flatten().filter_map(on).collect())
}
