//! Layout frames: structures put in a row, a column or a grid that lines them up and spaces them
//! evenly, and stays, so that they are laid out again when they change.
//!
//! A frame ([`LayoutFrame`]) holds cells, in order. A cell is one connected structure with the
//! captions right under it, or a text, an arrow (with the texts riding on it, and what is placed on it) or a table on its
//! own; brackets and curly arrows go with the atoms they stand on.
//!
//! | | what is laid out |
//! |---|---|
//! | alignment ([`LayoutFrame::align_x`], [`align_y`](LayoutFrame::align_y)) | the structures, their captions left hanging under them |
//! | spacing along an axis by [`Spacing::Gap`] | the room between the cells' boxes, captions included, is the frame's gap |
//! | spacing along an axis by a point ([`Spacing::Centroid`], …) | the points are equally far apart, as close as leaves the frame's gap between the two boxes nearest each other: nothing overlaps |
//!
//! A grid keeps each cell's row and column, and may have blank slots ([`grid`]): a cell put in or
//! taken out moves none of another line. A blank takes no room.
//!
//! What is evenly spaced is chosen for each axis ([`LayoutFrame::spacing_x`],
//! [`spacing_y`](LayoutFrame::spacing_y)): a grid has both, a row or a column the one it runs along.
//!
//! The placement is the pure [`arrange`], from the cells' boxes ([`CellBox`]) and the frame's top
//! left corner, which stays: laying out what is laid out moves nothing. Text has no size without
//! fonts, so the caller measures the drawing ([`Extents`]), as for a reaction's cleanup.
//!
//! Frames are only shown by the editor: no picture or ChemDraw file has them.

use std::collections::{BTreeMap, HashMap, HashSet};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use super::Molecule;
use super::curly::CurlyEnd;
use super::depict::is_folded_h;
use super::page::PageObject;
use super::reaction_cleanup::{Bounds, CAPTION_REACH, Extents, riding_on};
use crate::widget::DEFAULT_BOND_LENGTH;

mod grid;
pub(crate) use grid::{DropMark, GridPlace};

/// A move shorter than this (molecule units) is none: what measuring the same drawing again
/// elsewhere on the page differs by.
const SETTLED: f32 = 1e-3;

/// What a frame lays its cells out as.
///
/// An arrangement this version does not know (one a newer version added) reads as a row, and so
/// for the frame's other choices, each as its default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum LayoutKind {
    /// Top to bottom.
    Column,
    /// Left to right, in rows of [`LayoutFrame::columns`].
    Grid,
    /// Left to right. Last, as `#[serde(other)]` must be.
    #[default]
    #[serde(other)]
    Row,
}

impl LayoutKind {
    pub const ALL: [LayoutKind; 3] = [LayoutKind::Row, LayoutKind::Column, LayoutKind::Grid];
}

/// Which way a grid is spaced evenly.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum GridMode {
    /// Down the page: each column by itself, so its rows are not level with the next column's;
    /// the columns stand evenly side by side.
    Columns,
    /// Both ways: the columns are straight and so are the rows, each as wide or tall as its
    /// largest cell needs.
    Both,
    /// Across the page: each row by itself, so its columns do not line up with the next row's;
    /// the rows stand evenly under each other.
    #[default]
    #[serde(other)]
    Rows,
}

impl GridMode {
    pub const ALL: [GridMode; 3] = [GridMode::Rows, GridMode::Columns, GridMode::Both];
}

/// Where along an axis things are lined up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum Align {
    /// Left, or top.
    Start,
    /// Right, or bottom.
    End,
    #[default]
    #[serde(other)]
    Center,
}

impl Align {
    pub const ALL: [Align; 3] = [Align::Start, Align::Center, Align::End];

    /// How far along a range the point lined up is, from 0 to 1.
    fn at(self) -> f32 {
        match self {
            Align::Start => 0.0,
            Align::Center => 0.5,
            Align::End => 1.0,
        }
    }
}

/// What is equally far apart in a frame, along one axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum Spacing {
    /// The structures' centroids: the mean of their atoms' positions.
    Centroid,
    /// The structures' centroids as pictures: each drawn on white, every point counting by how
    /// much darker than white it is.
    Visual,
    /// The middles of the cells' boxes.
    BoxCenter,
    /// The cells' boxes: the room between them.
    #[default]
    #[serde(other)]
    Gap,
}

impl Spacing {
    pub const ALL: [Spacing; 4] = [Spacing::Gap, Spacing::Centroid, Spacing::Visual, Spacing::BoxCenter];
}

/// One cell of a frame: a structure (all of its atoms) with its captions, or page objects.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LayoutCell {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub atoms: Vec<u32>,
    /// Captions, or what is in the cell on its own. The brackets and curly arrows on the atoms
    /// are not listed.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub objects: Vec<u32>,
}

impl LayoutCell {
    pub fn is_empty(&self) -> bool {
        self.atoms.is_empty() && self.objects.is_empty()
    }
}

/// A frame laying out its cells (see the [module docs](self)).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LayoutFrame {
    /// From the same allocator as the atoms' ids.
    pub id: u32,
    pub kind: LayoutKind,
    /// For a grid only, as are the [`columns`](Self::columns).
    pub grid_mode: GridMode,
    /// How many slots a row of the grid has: as many as its cells need, whatever this was set to.
    pub columns: u32,
    /// Where the structures of a column are lined up; in a grid spaced by its rows, where the
    /// rows shorter than the longest go. Nothing in a row.
    pub align_x: Align,
    /// Where the structures of a row are lined up; in a grid spaced by its columns, where the
    /// shorter columns go. Nothing in a column.
    pub align_y: Align,
    /// What is evenly spaced across the page. Nothing in a column.
    pub spacing_x: Spacing,
    /// What is evenly spaced down the page. Nothing in a row.
    pub spacing_y: Spacing,
    /// The smallest room between two cells' boxes, in molecule units.
    pub gap: f32,
    /// The top left corner of all the cells' boxes: laying out keeps it.
    pub pos: [f32; 2],
    /// In order: along the row or column, or row by row, where a grid's blank slots are empty cells
    /// but for those after its last cell.
    pub cells: Vec<LayoutCell>,
}

impl Default for LayoutFrame {
    fn default() -> Self {
        Self {
            id: 0,
            kind: LayoutKind::default(),
            grid_mode: GridMode::default(),
            columns: 1,
            align_x: Align::default(),
            align_y: Align::default(),
            spacing_x: Spacing::default(),
            spacing_y: Spacing::default(),
            gap: Self::DEFAULT_GAP,
            pos: [0.0; 2],
            cells: Vec::new(),
        }
    }
}

impl LayoutFrame {
    /// The gap of a new frame, 20 pt in print: more than a bond, which can be drawn from a structure without
    /// ending on the next one.
    pub const DEFAULT_GAP: f32 = 20.0 * DEFAULT_BOND_LENGTH / 14.4;
    /// The gaps a frame can have.
    pub const GAP_RANGE: std::ops::RangeInclusive<f32> = 0.0..=30.0;
    /// How far from the origin a frame can be: over a hundred metres in print.
    const FARTHEST: f32 = 1e6;

    /// Whether [`align_x`](Self::align_x) (`axis` 0) or [`align_y`](Self::align_y) (1) says
    /// anything in this frame: not along a row or a column, nor along an axis of a grid spaced both
    /// ways whose points are what is lined up on it.
    pub fn uses_align(&self, axis: usize) -> bool {
        match self.kind {
            LayoutKind::Row => axis == 1,
            LayoutKind::Column => axis == 0,
            LayoutKind::Grid => self.grid_mode != GridMode::Both || self.spacing(axis) == Spacing::Gap,
        }
    }

    /// Whether [`spacing_x`](Self::spacing_x) (`axis` 0) or [`spacing_y`](Self::spacing_y) (1) says
    /// anything in this frame: along a row or a column, and both in a grid.
    pub fn uses_spacing(&self, axis: usize) -> bool {
        match self.kind {
            LayoutKind::Row => axis == 0,
            LayoutKind::Column => axis == 1,
            LayoutKind::Grid => true,
        }
    }

    /// The axis its cells follow each other on (0: across the page).
    pub(crate) fn along(&self) -> usize {
        match (self.kind, self.grid_mode) {
            (LayoutKind::Column, _) | (LayoutKind::Grid, GridMode::Columns) => 1,
            _ => 0,
        }
    }

    /// What is evenly spaced along `axis` (0: across the page).
    pub fn spacing(&self, axis: usize) -> Spacing {
        if axis == 0 { self.spacing_x } else { self.spacing_y }
    }

    /// The cells as they stand side by side along one axis, and that axis (0: across the page):
    /// the rows of a row or a grid, the columns of a column or a grid spaced by its columns.
    /// `cells` are places in the frame, which not all have to be there.
    fn lines(&self, cells: impl Iterator<Item = usize>) -> (Vec<Vec<usize>>, usize) {
        let columns = self.columns.max(1) as usize;
        let line: fn(usize, usize) -> usize = match (self.kind, self.grid_mode) {
            (LayoutKind::Row | LayoutKind::Column, _) => |_, _| 0,
            (LayoutKind::Grid, GridMode::Columns) => |k, columns| k % columns,
            (LayoutKind::Grid, _) => |k, columns| k / columns,
        };
        let mut lines: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for k in cells {
            lines.entry(line(k, columns)).or_default().push(k);
        }
        (lines.into_values().collect(), self.along())
    }

    /// Bring what a file (or a host) says into the range it can be laid out with. `around` is the
    /// box of its cells, whose corner is the frame's when its own makes no sense.
    fn keep_in_range(&mut self, around: impl FnOnce(&Self) -> Option<Bounds>) {
        self.columns = self.columns.max(1);
        self.gap = if self.gap.is_finite() {
            self.gap.clamp(*Self::GAP_RANGE.start(), *Self::GAP_RANGE.end())
        } else {
            Self::DEFAULT_GAP
        };
        let on_a_page = |p: &[f32; 2]| p.iter().all(|v| v.abs() <= Self::FARTHEST);
        if !on_a_page(&self.pos) {
            self.pos = around(self).map(|b| b.min).filter(on_a_page).unwrap_or_default();
        }
    }
}

/// A cell as [`arrange`] sees it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CellBox {
    /// All of it: atoms, labels, brackets and captions.
    pub outer: Bounds,
    /// What is lined up: all of it but the captions.
    pub body: Bounds,
    /// The point that is spaced evenly, for a [`Spacing`] other than the gap; across the page and
    /// down it each by the frame's choice for that axis.
    pub anchor: [f32; 2],
}

/// The room one or more cells take along an axis, and where in it their point is.
#[derive(Clone, Copy)]
struct Extent {
    lo: f32,
    hi: f32,
    at: f32,
}

/// How far each of `extents`, in order, goes to stand evenly after the one before it: `gap` apart,
/// or their points equally far apart with `gap` between the two nearest.
fn space(extents: &[Extent], by_gap: bool, gap: f32) -> Vec<f32> {
    if by_gap {
        let mut next = 0.0;
        return extents
            .iter()
            .map(|e| {
                let d = next - e.lo;
                next = e.hi + d + gap;
                d
            })
            .collect();
    }
    let pitch = extents.windows(2).map(|w| (w[0].hi - w[0].at) + (w[1].at - w[1].lo)).fold(0.0, f32::max) + gap;
    extents.iter().enumerate().map(|(k, e)| k as f32 * pitch - e.at).collect()
}

/// Where each cell goes, as a move `[dx, dy]` per cell, in order (see the [module docs](self)):
///
/// * a row or a column is one line, spaced along it and lined up across it;
/// * a grid spaced by its rows (or columns) is several such lines, each spaced by itself, then
///   put side by side like cells; a line shorter than the longest goes where the alignment along
///   it says;
/// * a grid spaced both ways has one place for each column and each row. By the gap, the cells
///   are lined up in it; else their points are on it. Each axis goes by its own spacing.
///
/// All of it is put with its top left corner on the frame's. A blank slot of a grid is `None`: it
/// keeps the others in their rows and columns, and takes no room.
pub fn arrange(frame: &LayoutFrame, cells: &[Option<CellBox>]) -> Vec<[f32; 2]> {
    let there: Vec<usize> = (0..cells.len()).filter(|&k| cells[k].is_some()).collect();
    let nowhere = Bounds::new([0.0; 2], [0.0; 2]);
    let blank = CellBox { outer: nowhere, body: nowhere, anchor: [0.0; 2] };
    let cells: Vec<CellBox> = cells.iter().map(|c| c.unwrap_or(blank)).collect();
    let mut moves = vec![[0.0f32; 2]; cells.len()];
    let by_gap = [0, 1].map(|axis| frame.spacing(axis) == Spacing::Gap);
    let align = [frame.align_x.at(), frame.align_y.at()];
    // How far cell `k`'s box and point are from what lines it up on `axis`.
    let aligned = |k: usize, axis: usize| {
        let c = &cells[k];
        c.body.min[axis] + align[axis] * (c.body.max[axis] - c.body.min[axis])
    };
    let extent = |k: usize, axis: usize, d: f32| Extent {
        lo: cells[k].outer.min[axis] + d,
        hi: cells[k].outer.max[axis] + d,
        // A point outside its box (one given by a caller) would let boxes overlap.
        at: cells[k].anchor[axis].max(cells[k].outer.min[axis]).min(cells[k].outer.max[axis]) + d,
    };
    let union = |es: &mut dyn Iterator<Item = Extent>| {
        es.reduce(|a, b| Extent { lo: a.lo.min(b.lo), hi: a.hi.max(b.hi), at: a.at }).unwrap_or(Extent {
            lo: 0.0,
            hi: 0.0,
            at: 0.0,
        })
    };

    if frame.kind == LayoutKind::Grid && frame.grid_mode == GridMode::Both {
        let columns = frame.columns.max(1) as usize;
        for axis in [0, 1] {
            let mut tracks: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
            for &k in &there {
                let t = if axis == 0 { k % columns } else { k / columns };
                tracks.entry(t).or_default().push(k);
            }
            let tracks: Vec<Vec<usize>> = tracks.into_values().collect();
            for &k in tracks.iter().flatten() {
                moves[k][axis] = if by_gap[axis] { -aligned(k, axis) } else { -extent(k, axis, 0.0).at };
            }
            // The points of a track are all on 0 now.
            let extents: Vec<Extent> = tracks
                .iter()
                .map(|t| Extent { at: 0.0, ..union(&mut t.iter().map(|&k| extent(k, axis, moves[k][axis]))) })
                .collect();
            for (track, d) in tracks.iter().zip(space(&extents, by_gap[axis], frame.gap)) {
                track.iter().for_each(|&k| moves[k][axis] += d);
            }
        }
    } else {
        let (lines, along) = frame.lines(there.iter().copied());
        let across = 1 - along;
        let mut lengths = Vec::with_capacity(lines.len());
        let mut extents = Vec::with_capacity(lines.len());
        for line in &lines {
            let row: Vec<Extent> = line.iter().map(|&k| extent(k, along, 0.0)).collect();
            for (&k, d) in line.iter().zip(space(&row, by_gap[along], frame.gap)) {
                moves[k][along] = d;
                moves[k][across] = -aligned(k, across);
            }
            lengths.push(union(&mut line.iter().map(|&k| extent(k, along, moves[k][along]))));
            let all = union(&mut line.iter().map(|&k| extent(k, across, moves[k][across])));
            // A line's own point: the middle of its box, or the mean of its cells' points.
            let at = if frame.spacing(across) == Spacing::BoxCenter {
                (all.lo + all.hi) * 0.5
            } else {
                line.iter().map(|&k| extent(k, across, moves[k][across]).at).sum::<f32>() / line.len().max(1) as f32
            };
            extents.push(Extent { at, ..all });
        }
        let longest = lengths.iter().map(|e| e.hi - e.lo).fold(0.0, f32::max);
        for ((line, length), d) in lines.iter().zip(&lengths).zip(space(&extents, by_gap[across], frame.gap)) {
            let shift = align[along] * (longest - (length.hi - length.lo)) - length.lo;
            for &k in line {
                moves[k][along] += shift;
                moves[k][across] += d;
            }
        }
    }

    let corner = there.iter().map(|&k| cells[k].outer.translate(moves[k])).reduce(Bounds::union);
    if let Some(all) = corner {
        for &k in &there {
            let d = &mut moves[k];
            d[0] += frame.pos[0] - all.min[0];
            d[1] += frame.pos[1] - all.min[1];
        }
    }
    moves
}

/// Whether `text` is a caption of the structure `body`: centred within its width, and under it. A
/// text's box is taller than its letters, so one set close under a label may reach a little into
/// the label's: its middle has to be below.
pub(crate) fn is_caption(body: &Bounds, text: &Bounds) -> bool {
    let [x, y] = text.center();
    x >= body.min[0] && x <= body.max[0] && y >= body.max[1] && text.min[1] - body.max[1] <= CAPTION_REACH
}

/// The order cells with these boxes are read in as a `kind`: left to right, top to bottom, or row
/// by row, those about as high up the page being a row.
fn reading_order(kind: LayoutKind, boxes: &[Bounds]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..boxes.len()).collect();
    let by = |axis: usize| move |&a: &usize, &b: &usize| boxes[a].center()[axis].total_cmp(&boxes[b].center()[axis]);
    match kind {
        LayoutKind::Row => order.sort_by(by(0)),
        LayoutKind::Column => order.sort_by(by(1)),
        LayoutKind::Grid => {
            order.sort_by(by(1));
            let height = |k: usize| boxes[k].max[1] - boxes[k].min[1];
            let mut rows: Vec<Vec<usize>> = Vec::new();
            for k in order {
                // In the row begun while its middle is within half the height of the tallest there.
                let y = boxes[k].center()[1];
                let joins = |row: &&mut Vec<usize>| {
                    let mean = row.iter().map(|&j| boxes[j].center()[1]).sum::<f32>() / row.len() as f32;
                    let tall = row.iter().map(|&j| height(j)).fold(height(k).max(DEFAULT_BOND_LENGTH), f32::max);
                    y - mean <= 0.5 * tall
                };
                match rows.last_mut().filter(joins) {
                    Some(row) => row.push(k),
                    None => rows.push(vec![k]),
                }
            }
            rows.iter_mut().for_each(|row| row.sort_by(by(0)));
            order = rows.into_iter().flatten().collect();
        }
    }
    order
}

/// Where something dropped at `at` goes among the cells of `frame` that stay, `staying` being
/// their places in the frame and their boxes, in order: its place among those that stay, and the
/// two ends of a line there, between its neighbours to be (`None` with no cell to stand by).
pub(crate) fn drop_place(
    frame: &LayoutFrame,
    staying: &[(usize, Bounds)],
    at: [f32; 2],
) -> (usize, Option<[[f32; 2]; 2]>) {
    // The lines, as places in `staying`.
    let place: HashMap<usize, usize> = staying.iter().enumerate().map(|(n, &(k, _))| (k, n)).collect();
    let (lines, along) = frame.lines(staying.iter().map(|&(k, _)| k));
    let across = 1 - along;
    let lines: Vec<(Vec<usize>, Bounds)> = lines
        .iter()
        .filter_map(|line| {
            let line: Vec<usize> = line.iter().map(|k| place[k]).collect();
            let all = line.iter().map(|&n| staying[n].1).reduce(Bounds::union)?;
            Some((line, all))
        })
        .collect();
    let off = |b: &Bounds| (b.center()[across] - at[across]).abs();
    let Some((line, all)) = lines.iter().min_by(|a, b| off(&a.1).total_cmp(&off(&b.1))) else { return (0, None) };
    let next = line.iter().position(|&n| staying[n].1.center()[along] > at[along]);
    let side = (frame.gap * 0.5).clamp(0.1, 0.5);
    let edge = |n: usize| (staying[n].1.min[along], staying[n].1.max[along]);
    let (index, x) = match next {
        Some(0) => (line[0], edge(line[0]).0 - side),
        Some(i) => (line[i], (edge(line[i - 1]).1 + edge(line[i]).0) * 0.5),
        None => {
            let last = line[line.len() - 1];
            (last + 1, edge(last).1 + side)
        }
    };
    let end = |y: f32| if along == 0 { [x, y] } else { [y, x] };
    (index, Some([end(all.min[across]), end(all.max[across])]))
}

/// Read a drawing's frames as far as they make sense: a value of a frame that is none is its
/// default (its place: where its cells are, see [`Molecule::check_layouts`]), and what is no frame
/// or has no usable id is left out. Damage in a frame costs no more than the frame.
pub(super) fn read_layouts<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<LayoutFrame>, D::Error> {
    fn read<T: DeserializeOwned>(from: &Value, key: &str) -> Option<T> {
        from.get(key).and_then(|v| T::deserialize(v).ok())
    }
    fn list(from: &Value, key: &str) -> Vec<Value> {
        read(from, key).unwrap_or_default()
    }
    fn ids(from: &Value, key: &str) -> Vec<u32> {
        list(from, key).iter().filter_map(|v| u32::deserialize(v).ok()).collect()
    }
    let frame = |v: &Value| {
        let usual = LayoutFrame::default();
        Some(LayoutFrame {
            // The ids given out next go on from it.
            id: read(v, "id").filter(|&id: &u32| id <= u32::MAX / 2)?,
            kind: read(v, "kind").unwrap_or(usual.kind),
            grid_mode: read(v, "grid_mode").unwrap_or(usual.grid_mode),
            columns: read(v, "columns").unwrap_or(usual.columns),
            align_x: read(v, "align_x").unwrap_or(usual.align_x),
            align_y: read(v, "align_y").unwrap_or(usual.align_y),
            spacing_x: read(v, "spacing_x").unwrap_or(usual.spacing_x),
            spacing_y: read(v, "spacing_y").unwrap_or(usual.spacing_y),
            gap: read(v, "gap").unwrap_or(usual.gap),
            pos: read(v, "pos").unwrap_or([f32::NAN; 2]),
            cells: list(v, "cells")
                .iter()
                .map(|c| LayoutCell { atoms: ids(c, "atoms"), objects: ids(c, "objects") })
                .collect(),
        })
    };
    let all = Value::deserialize(from)?;
    Ok(all.as_array().into_iter().flatten().filter_map(frame).collect())
}

impl Molecule {
    pub fn layout_by_id(&self, id: u32) -> Option<&LayoutFrame> {
        self.layouts.iter().find(|f| f.id == id)
    }

    pub(crate) fn layout_by_id_mut(&mut self, id: u32) -> Option<&mut LayoutFrame> {
        self.layouts.iter_mut().find(|f| f.id == id)
    }

    /// Bring the frames, as a file or a host gives them, in line with the drawing and into range:
    /// what is saved, and what is read. Nothing is in two cells or in one that is not there or
    /// goes with its atoms ([`stands_alone`](Self::stands_alone)), no cell is empty but for a
    /// grid's blank slots, and no frame has no cells.
    pub(super) fn check_layouts(&mut self) {
        if self.layouts.is_empty() {
            return;
        }
        let atoms: HashSet<u32> = self.atoms.iter().map(|a| a.id).collect();
        let objects: HashSet<u32> = self.objects.iter().filter(|o| self.stands_alone(o)).map(PageObject::id).collect();
        let (mut seen, mut ids) = (HashSet::new(), HashSet::new());
        let mut layouts = std::mem::take(&mut self.layouts);
        layouts.retain_mut(|frame| {
            frame.change_cells(|cell| {
                cell.atoms.retain(|a| atoms.contains(a) && seen.insert(*a));
                cell.objects.retain(|o| objects.contains(o) && seen.insert(*o));
            });
            frame.keep_in_range(|frame| {
                // By the atoms' and objects' positions: there are no fonts to measure with.
                let unmeasured = Extents { atoms: HashMap::new(), objects: HashMap::new() };
                let cells = frame.cells.iter().filter(|c| !c.is_empty());
                cells.map(|c| self.cell_box(c, &unmeasured).outer).reduce(Bounds::union)
            });
            !frame.cells.is_empty() && ids.insert(frame.id)
        });
        self.layouts = layouts;
    }

    /// Whether page object `o` can be in a cell by its own id: brackets and the curly arrows on
    /// atoms go with their atoms.
    pub(crate) fn stands_alone(&self, o: &PageObject) -> bool {
        match o {
            PageObject::Bracket(_) => false,
            PageObject::Curly(c) => c.atoms(self).is_empty(),
            PageObject::Arrow(_) | PageObject::Text(_) | PageObject::Table(_) | PageObject::Shape(_) => true,
        }
    }

    /// The atoms of `atoms` that are drawn: not the hydrogens folded into a label.
    pub(crate) fn drawn_atoms<'a>(&'a self, atoms: &'a [u32]) -> impl Iterator<Item = &'a super::Atom> {
        atoms.iter().filter_map(|&id| self.atom_by_id(id)).filter(|a| !(a.group_h && is_folded_h(self, a.id)))
    }

    /// Whether the brackets or curly arrow `o` stand on `atoms` alone.
    fn is_on(&self, o: &PageObject, atoms: &HashSet<u32>) -> bool {
        let on = match o {
            PageObject::Bracket(b) => b.atoms.clone(),
            PageObject::Curly(c) => c.atoms(self),
            _ => return false,
        };
        !on.is_empty() && on.iter().all(|a| atoms.contains(a))
    }

    /// The boxes of `cell` as measured in `extents`, its point the mean of its atoms' positions
    /// (or the middle of what it holds, when that is no structure).
    pub(crate) fn cell_box(&self, cell: &LayoutCell, extents: &Extents) -> CellBox {
        let of_object = |id: u32| {
            let o = self.object_by_id(id)?;
            extents.objects.get(&id).copied().or_else(|| Bounds::around(o.key_points()))
        };
        let objects = || cell.objects.iter().filter_map(|&id| of_object(id));
        let nowhere = Bounds::new([0.0; 2], [0.0; 2]);
        let positions: Vec<[f32; 2]> = self.drawn_atoms(&cell.atoms).map(|a| a.pos).collect();
        let Some(skeleton) = Bounds::around(positions.iter().copied()) else {
            // An arrow is lined up by itself, with what is on it around it.
            let arrows = cell.objects.iter().filter(|&&id| {
                self.object_by_id(id).is_some_and(|o| o.as_arrow().is_some()) || self.on_arrow(id).next().is_some()
            });
            let placed = cell.objects.iter().filter_map(|&id| self.on_arrow_box(id, extents));
            let outer = objects().chain(placed).reduce(Bounds::union).unwrap_or(nowhere);
            let body = arrows.filter_map(|&id| of_object(id)).reduce(Bounds::union).unwrap_or(outer);
            return CellBox { outer, body, anchor: body.center() };
        };
        let atoms: HashSet<u32> = cell.atoms.iter().copied().collect();
        let labels = cell.atoms.iter().filter_map(|id| extents.atoms.get(id).copied());
        let on = self.objects.iter().filter(|o| self.is_on(o, &atoms)).filter_map(|o| of_object(o.id()));
        let body = labels.chain(on).fold(skeleton, Bounds::union);
        let n = positions.len() as f32;
        let anchor = [0, 1].map(|k| positions.iter().map(|p| p[k]).sum::<f32>() / n);
        CellBox { outer: objects().fold(body, Bounds::union), body, anchor }
    }

    /// The boxes of the cells of `frame`, `None` for a blank slot.
    pub(crate) fn cell_boxes(&self, frame: &LayoutFrame, extents: &Extents) -> Vec<Option<CellBox>> {
        frame.cells.iter().map(|c| (!c.is_empty()).then(|| self.cell_box(c, extents))).collect()
    }

    /// Move everything in `cell` by `d`, with what is on an arrow in it.
    pub(crate) fn translate_cell(&mut self, cell: &LayoutCell, d: [f32; 2]) {
        for id in &cell.objects {
            let on: Vec<LayoutCell> = self.on_arrow(*id).map(|on| on.what.clone()).collect();
            on.iter().for_each(|what| self.translate_cell(what, d));
        }
        self.translate_atoms(&cell.atoms, d);
        let atoms: HashSet<u32> = cell.atoms.iter().copied().collect();
        // The free end of a curly arrow from one of the atoms goes with it.
        let mut moving: HashSet<u32> = cell.objects.iter().copied().collect();
        moving.extend(self.objects.iter().filter(|o| self.is_on(o, &atoms)).map(PageObject::id));
        self.objects.iter_mut().filter(|o| moving.contains(&o.id())).for_each(|o| o.translate(d));
    }

    /// The nearest of `cells` (by number, each with the box of its structure) whose caption a
    /// text in `text` is.
    pub(crate) fn captioned<T>(text: &Bounds, cells: impl Iterator<Item = (T, Bounds)>) -> Option<T> {
        cells
            .filter(|(_, body)| is_caption(body, text))
            .min_by(|(_, a), (_, b)| (text.min[1] - a.max[1]).abs().total_cmp(&(text.min[1] - b.max[1]).abs()))
            .map(|(cell, _)| cell)
    }

    /// Take `atoms` and `objects` out of the frames they are in. Emptied cells go (from a grid
    /// spaced both ways, leaving a blank slot), and frames.
    pub(crate) fn take_out_of_layouts(&mut self, atoms: &HashSet<u32>, objects: &HashSet<u32>) {
        for frame in &mut self.layouts {
            frame.change_cells(|cell| {
                cell.atoms.retain(|a| !atoms.contains(a));
                cell.objects.retain(|o| !objects.contains(o));
            });
        }
        self.layouts.retain(|f| !f.cells.is_empty());
    }

    /// Make `what`, which was on arrow `arrow`, members of the frame the arrow is in: next to it on the side
    /// of its tail, so that a reagent stays among the reactants; in its place, if it is gone. Nothing
    /// changes where the arrow is in no frame. Nothing moves yet.
    pub(crate) fn put_beside_in_layout(&mut self, arrow: u32, what: Vec<LayoutCell>) {
        let gone = self.object_by_id(arrow).is_none();
        let shaft = self.object_by_id(arrow).and_then(super::on_arrow::straight);
        for frame in &mut self.layouts {
            let Some(at) = frame.cells.iter().position(|c| c.objects.contains(&arrow)) else { continue };
            let along = frame.along();
            let back = shaft.as_ref().is_some_and(|a| a.head[along] < a.tail[along]);
            let mut pieces: Vec<Vec<LayoutCell>> = frame.cells.iter().map(|c| vec![c.clone()]).collect();
            if gone {
                pieces[at][0].objects.retain(|&o| o != arrow);
            }
            let from = if back { 1 } else { 0 };
            pieces[at].splice(from..from, what);
            pieces[at].retain(|c| !c.is_empty());
            frame.replace_cells(pieces);
            return;
        }
    }

    /// Put the structures with an atom in `atoms`, each with the captions under it, and the page
    /// objects `objects` in a new frame of `kind` in their present order, its top left corner
    /// where theirs is. They leave the frames they were in. The new frame's id, or `None` when
    /// there is nothing to put in it. Nothing moves yet.
    ///
    /// A text riding on an arrow (reaction conditions) goes in the arrow's cell. What is placed on an
    /// arrow is its arrow's, and goes in none.
    pub(crate) fn add_layout_of(
        &mut self,
        kind: LayoutKind,
        atoms: &HashSet<u32>,
        objects: &HashSet<u32>,
        extents: &Extents,
    ) -> Option<u32> {
        let mut cells: Vec<LayoutCell> = Vec::new();
        let mut bodies: Vec<(Option<usize>, Bounds)> = Vec::new();
        let (placed_atoms, placed) = self.all_on_arrows();
        for structure in self.structures().into_iter().filter(|s| !placed_atoms.contains(&s[0])) {
            let chosen = structure.iter().any(|a| atoms.contains(a));
            let cell = LayoutCell { atoms: structure, objects: Vec::new() };
            bodies.push((chosen.then_some(cells.len()), self.cell_box(&cell, extents).body));
            if chosen {
                cells.push(cell);
            }
        }
        // Everything but the texts first, so the arrows are there for the texts on them.
        let (texts, others): (Vec<_>, Vec<_>) =
            (self.objects.iter().filter(|o| self.stands_alone(o) && !placed.contains(&o.id())))
                .partition(|o| o.as_text().is_some());
        let mut arrows = Vec::new();
        for o in others.into_iter().filter(|o| objects.contains(&o.id())) {
            arrows.extend(o.as_arrow().map(|a| (cells.len(), a)));
            cells.push(LayoutCell { atoms: Vec::new(), objects: vec![o.id()] });
        }
        for o in texts {
            let own = LayoutCell { atoms: Vec::new(), objects: vec![o.id()] };
            let text = self.cell_box(&own, extents).outer;
            let on_arrow = arrows.iter().find(|(_, a)| riding_on(a, &text).is_some()).map(|&(cell, _)| cell);
            match on_arrow.or_else(|| Self::captioned(&text, bodies.iter().copied()).flatten()) {
                Some(cell) => cells[cell].objects.push(o.id()),
                None if objects.contains(&o.id()) => cells.push(own),
                None => {}
            }
        }
        if cells.is_empty() {
            return None;
        }
        let boxes: Vec<CellBox> = cells.iter().map(|c| self.cell_box(c, extents)).collect();
        let pos = boxes.iter().map(|b| b.outer).reduce(Bounds::union)?.min;
        let order = reading_order(kind, &boxes.iter().map(|b| b.body).collect::<Vec<_>>());
        let cells: Vec<LayoutCell> = order.into_iter().map(|k| std::mem::take(&mut cells[k])).collect();

        self.take_out_of_layouts(
            &cells.iter().flat_map(|c| c.atoms.iter().copied()).collect(),
            &cells.iter().flat_map(|c| c.objects.iter().copied()).collect(),
        );
        let id = self.alloc_id();
        let columns = (cells.len() as f32).sqrt().ceil().max(1.0) as u32;
        self.layouts.push(LayoutFrame { id, kind, columns, pos, cells, ..Default::default() });
        Some(id)
    }

    /// All that `frame` lays out: the atoms and page objects of its cells, and what is on its arrows.
    pub(crate) fn things_in_layout(&self, frame: &LayoutFrame) -> (HashSet<u32>, HashSet<u32>) {
        let own: HashSet<u32> = frame.cells.iter().flat_map(|c| c.objects.iter().copied()).collect();
        let on_arrows = || self.on_arrows.iter().filter(|on| own.contains(&on.arrow)).map(|on| &on.what);
        let atoms = frame.cells.iter().chain(on_arrows()).flat_map(|c| c.atoms.iter().copied()).collect();
        let objects = on_arrows().flat_map(|c| c.objects.iter().copied()).chain(own.iter().copied()).collect();
        (atoms, objects)
    }

    /// The atoms and page objects of the frames, each structure whole: what has to be measured
    /// to lay the frames out, with the texts `fresh`, which may be captions.
    pub(crate) fn laid_out_things(&self, fresh: &HashSet<u32>) -> (HashSet<u32>, HashSet<u32>) {
        let listed: HashSet<u32> = self.layouts.iter().flat_map(|f| &f.cells).flat_map(|c| c.atoms.clone()).collect();
        let atoms: HashSet<u32> =
            self.structures().into_iter().filter(|s| s.iter().any(|a| listed.contains(a))).flatten().collect();
        let objects = self.layouts.iter().flat_map(|f| &f.cells).flat_map(|c| c.objects.iter().copied());
        let (placed_atoms, placed) = self.all_on_arrows();
        (atoms.into_iter().chain(placed_atoms).collect(), objects.chain(fresh.iter().copied()).chain(placed).collect())
    }

    /// Bring the cells up to date with the drawing: atoms drawn onto a structure join its cell; a
    /// structure cut in two is two cells, one after the other; two joined are one; what was
    /// deleted leaves its cell, as does a curly arrow put on an atom, and a cell left empty goes. In
    /// a grid no cell of another line moves for it. A text of `fresh` (new, or just put where it is)
    /// that is under a structure becomes its caption.
    pub(crate) fn refresh_layouts(&mut self, fresh: &HashSet<u32>, extents: &Extents) {
        let structures = self.structures();
        let of: HashMap<u32, usize> =
            structures.iter().enumerate().flat_map(|(s, atoms)| atoms.iter().map(move |&a| (a, s))).collect();
        let there: HashSet<u32> = self.objects.iter().filter(|o| self.stands_alone(o)).map(PageObject::id).collect();
        // The cell each structure is in by now, and where the captions of one taken before go.
        let mut cell_of: HashMap<usize, (usize, usize)> = HashMap::new();
        let mut layouts: Vec<LayoutFrame> = Vec::new();
        // Each frame as it was, and the number there of what each of its cells has come from.
        let mut origins: Vec<(LayoutFrame, Vec<usize>)> = Vec::new();
        for (f, mut frame) in std::mem::take(&mut self.layouts).into_iter().enumerate() {
            let mut cells: Vec<LayoutCell> = Vec::new();
            let mut left: Vec<((usize, usize), Vec<u32>)> = Vec::new();
            let (was, mut from) = (frame.clone(), Vec::new());
            for (k, mut cell) in std::mem::take(&mut frame.cells).into_iter().enumerate() {
                if cell.is_empty() {
                    continue;
                }
                cell.objects.retain(|o| there.contains(o));
                let mut pieces: Vec<usize> = cell.atoms.iter().filter_map(|a| of.get(a).copied()).collect();
                pieces.sort_unstable();
                pieces.dedup();
                let taken = pieces.iter().find_map(|s| cell_of.get(s).copied());
                pieces.retain(|s| !cell_of.contains_key(s));
                if pieces.is_empty() {
                    match taken {
                        Some(cell_there) => left.push((cell_there, cell.objects)),
                        None if cell.objects.is_empty() => {}
                        None => {
                            from.push(k);
                            cells.push(LayoutCell { atoms: Vec::new(), objects: cell.objects });
                        }
                    }
                    continue;
                }
                let mut pieces: Vec<(usize, Bounds)> = pieces
                    .into_iter()
                    .map(|s| {
                        let cell = LayoutCell { atoms: structures[s].clone(), objects: Vec::new() };
                        (s, self.cell_box(&cell, extents).body)
                    })
                    .collect();
                let along = frame.along();
                pieces.sort_by(|a, b| a.1.center()[along].total_cmp(&b.1.center()[along]));
                let first = cells.len();
                for (n, (s, _)) in pieces.iter().enumerate() {
                    cell_of.insert(*s, (f, first + n));
                    from.push(k);
                    cells.push(LayoutCell { atoms: structures[*s].clone(), objects: Vec::new() });
                }
                // The captions stay with the piece they are under, else with the largest.
                let largest = (0..pieces.len()).max_by_key(|&n| structures[pieces[n].0].len()).unwrap_or(0);
                for o in cell.objects {
                    let own = LayoutCell { atoms: Vec::new(), objects: vec![o] };
                    let text = self.cell_box(&own, extents).outer;
                    let under = Self::captioned(&text, pieces.iter().enumerate().map(|(n, p)| (n, p.1)));
                    cells[first + under.unwrap_or(largest)].objects.push(o);
                }
            }
            frame.cells = cells;
            layouts.push(frame);
            origins.push((was, from));
            for ((f, c), objects) in left {
                layouts[f].cells[c].objects.extend(objects);
            }
        }

        let mut held: HashSet<u32> = layouts.iter().flat_map(|f| &f.cells).flat_map(|c| c.objects.clone()).collect();
        held.extend(self.all_on_arrows().1);
        for &id in fresh.iter().filter(|id| !held.contains(id)) {
            if self.object_by_id(id).is_none_or(|o| o.as_text().is_none()) {
                continue;
            }
            let own = LayoutCell { atoms: Vec::new(), objects: vec![id] };
            let text = self.cell_box(&own, extents).outer;
            // Of the structures in no frame as well: a text nearer to one of those is not taken.
            let bodies = structures.iter().enumerate().map(|(s, atoms)| {
                let cell = LayoutCell { atoms: atoms.clone(), objects: Vec::new() };
                (cell_of.get(&s).copied(), self.cell_box(&cell, extents).body)
            });
            if let Some((f, c)) = Self::captioned(&text, bodies).flatten() {
                layouts[f].cells[c].objects.push(id);
            }
        }
        for (frame, (was, from)) in layouts.iter_mut().zip(origins) {
            let mut pieces: Vec<Vec<LayoutCell>> = vec![Vec::new(); was.cells.len()];
            for (k, cell) in from.into_iter().zip(std::mem::take(&mut frame.cells)) {
                pieces[k].push(cell);
            }
            *frame = was;
            frame.replace_cells(pieces);
        }
        layouts.retain(|f| !f.cells.is_empty());
        self.layouts = layouts;
    }

    /// Have what hangs on the structures of the frames, and on those placed on arrows, follow those
    /// moved since `before` by themselves (pushed by the arrow keys, turned, cleaned up): their
    /// captions, the free ends of their curly arrows, and the texts on an arrow. What was moved too,
    /// or by itself, stays where it was put.
    ///
    /// It goes as far as the middle of the foot of its structure, over the atoms there are in both
    /// drawings. So a structure moved as a whole takes it along by as much; one turned or drawn
    /// otherwise has it under its foot as before, wherever its atoms went on the way and however
    /// often; and atoms drawn or deleted, which move no other, leave it alone.
    pub(crate) fn captions_follow(&mut self, before: &Molecule) {
        let was: HashMap<u32, [f32; 2]> = before.atoms.iter().map(|a| (a.id, a.pos)).collect();
        let foot = |points: &mut dyn Iterator<Item = [f32; 2]>| {
            Bounds::around(points).map(|b| [(b.min[0] + b.max[0]) * 0.5, b.max[1]])
        };
        let middle = |o: Option<&PageObject>| {
            o.and_then(PageObject::as_arrow).map(|a| [0, 1].map(|k| (a.tail[k] + a.head[k]) * 0.5))
        };
        let mut moves: HashMap<u32, [f32; 2]> = HashMap::new();
        let on_arrows: Vec<LayoutCell> =
            before.on_arrows.iter().flat_map(|on| before.pieces(&on.what, &Extents::default())).collect();
        for cell in before.layouts.iter().flat_map(|f| &f.cells).chain(&on_arrows) {
            let both: Vec<_> = self.drawn_atoms(&cell.atoms).filter_map(|a| Some((*was.get(&a.id)?, a.pos))).collect();
            let ends = if cell.atoms.is_empty() {
                let of = |&o: &u32| Some((middle(before.object_by_id(o))?, middle(self.object_by_id(o))?));
                cell.objects.iter().find_map(of)
            } else {
                foot(&mut both.iter().map(|p| p.0)).zip(foot(&mut both.iter().map(|p| p.1)))
            };
            let Some((from, to)) = ends else { continue };
            let d = [to[0] - from[0], to[1] - from[1]];
            if d == [0.0; 2] {
                continue;
            }
            let is_text = |o: &&u32| before.object_by_id(**o).is_some_and(|o| o.as_text().is_some());
            moves.extend(cell.objects.iter().filter(is_text).map(|&o| (o, d)));
            let atoms: HashSet<u32> = cell.atoms.iter().copied().collect();
            let curly = before.objects.iter().filter(|o| o.as_curly().is_some() && before.is_on(o, &atoms));
            moves.extend(curly.map(|o| (o.id(), d)));
        }
        for o in &mut self.objects {
            let Some(&d) = moves.get(&o.id()) else { continue };
            if before.object_by_id(o.id()).is_some_and(|b| b.key_points() == o.key_points()) {
                o.translate(d);
            }
        }
    }

    /// Let the frames whose whole contents have been moved together since `before` (all of it
    /// selected and dragged, say) move with them, rather than put them back.
    pub(crate) fn carry_layouts(&mut self, before: &Molecule) {
        let moved = |from: [f32; 2], to: [f32; 2]| [to[0] - from[0], to[1] - from[1]];
        let was: HashMap<u32, [f32; 2]> = before.atoms.iter().map(|a| (a.id, a.pos)).collect();
        let is: HashMap<u32, [f32; 2]> = self.atoms.iter().map(|a| (a.id, a.pos)).collect();
        let first = |o: Option<&PageObject>| o.and_then(|o| o.key_points().first().copied());
        for f in 0..self.layouts.len() {
            let frame = &self.layouts[f];
            if before.layout_by_id(frame.id).is_none_or(|b| b.pos != frame.pos) {
                continue;
            }
            let atoms =
                frame.cells.iter().flat_map(|c| &c.atoms).filter_map(|a| Some(moved(*was.get(a)?, *is.get(a)?)));
            let objects = frame
                .cells
                .iter()
                .flat_map(|c| &c.objects)
                .filter_map(|&o| Some(moved(first(before.object_by_id(o))?, first(self.object_by_id(o))?)));
            let mut by = atoms.chain(objects);
            let Some(d) = by.next() else { continue };
            let same = by.all(|e| (e[0] - d[0]).abs() < SETTLED && (e[1] - d[1]).abs() < SETTLED);
            if same && (d[0].abs() >= SETTLED || d[1].abs() >= SETTLED) {
                let pos = &mut self.layouts[f].pos;
                *pos = [pos[0] + d[0], pos[1] + d[1]];
            }
        }
    }

    /// Lay out every frame ([`arrange`]) from the boxes in `extents`; `ink` gives the centroid of
    /// each cell's picture, for the frames spaced by it. A frame laid out already stays exactly as it
    /// is. Returns the cells' boxes where they now are, frame by frame, `None` for a blank slot.
    pub(crate) fn arrange_layouts(
        &mut self,
        extents: &Extents,
        mut ink: impl FnMut(&Molecule, &[LayoutCell]) -> Vec<Option<[f32; 2]>>,
    ) -> Vec<Vec<Option<CellBox>>> {
        let mut all = Vec::with_capacity(self.layouts.len());
        for f in 0..self.layouts.len() {
            let mut boxes = self.cell_boxes(&self.layouts[f], extents);
            self.layouts[f].keep_in_range(|_| boxes.iter().flatten().map(|b| b.outer).reduce(Bounds::union));
            let frame = self.layouts[f].clone();
            let used = |axis: &usize| frame.uses_spacing(*axis);
            let visual = [0, 1].iter().filter(|&a| used(a)).any(|&axis| frame.spacing(axis) == Spacing::Visual);
            let pictures = if visual { ink(self, &frame.cells) } else { Vec::new() };
            for axis in [0, 1].into_iter().filter(used) {
                match frame.spacing(axis) {
                    Spacing::Visual => {
                        for (b, at) in boxes.iter_mut().zip(&pictures) {
                            let Some(b) = b else { continue };
                            b.anchor[axis] = at.map_or(b.anchor[axis], |at| at[axis]);
                        }
                    }
                    Spacing::BoxCenter => {
                        boxes.iter_mut().flatten().for_each(|b| b.anchor[axis] = b.outer.center()[axis]);
                    }
                    Spacing::Gap | Spacing::Centroid => {}
                }
            }
            let moves = arrange(&frame, &boxes);
            for ((b, cell), d) in boxes.iter_mut().zip(&frame.cells).zip(moves) {
                let Some(b) = b else { continue };
                if d.iter().any(|v| v.abs() >= SETTLED) && d.iter().all(|v| v.is_finite()) {
                    self.translate_cell(cell, d);
                    *b = CellBox {
                        outer: b.outer.translate(d),
                        body: b.body.translate(d),
                        anchor: [b.anchor[0] + d[0], b.anchor[1] + d[1]],
                    };
                }
            }
            all.push(boxes);
        }
        all
    }

    /// Give what is in a cell, or on an arrow, and back where it was in `before`, but for rounding, its position
    /// there exactly: a structure dragged a little within its place leaves the drawing as it was.
    pub(crate) fn snap_layouts_to(&mut self, before: &Molecule) {
        let near = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).abs() < SETTLED && (a[1] - b[1]).abs() < SETTLED;
        let was: HashMap<u32, [f32; 2]> = before.atoms.iter().map(|a| (a.id, a.pos)).collect();
        let is: HashMap<u32, [f32; 2]> = self.atoms.iter().map(|a| (a.id, a.pos)).collect();
        let mut back: HashMap<u32, [f32; 2]> = HashMap::new();
        let on_arrows = self.on_arrows.iter().map(|on| &on.what);
        for cell in self.layouts.iter().flat_map(|f| &f.cells).chain(on_arrows) {
            let old: Option<Vec<_>> = cell
                .atoms
                .iter()
                .map(|a| was.get(a).copied().filter(|&p| is.get(a).is_some_and(|&q| near(p, q))).map(|p| (*a, p)))
                .collect();
            back.extend(old.into_iter().flatten());
        }
        for atom in &mut self.atoms {
            if let Some(&p) = back.get(&atom.id) {
                atom.pos = p;
            }
        }
        let cells = || self.layouts.iter().flat_map(|f| &f.cells).chain(self.on_arrows.iter().map(|on| &on.what));
        let mut objects: HashSet<u32> = cells().flat_map(|c| c.objects.clone()).collect();
        let atoms: HashSet<u32> = cells().flat_map(|c| c.atoms.clone()).collect();
        objects.extend(self.objects.iter().filter(|o| self.is_on(o, &atoms)).map(PageObject::id));
        for o in self.objects.iter_mut().filter(|o| objects.contains(&o.id())) {
            let old = before.object_by_id(o.id());
            match (o, old) {
                (PageObject::Text(o), Some(PageObject::Text(b))) if near(o.pos, b.pos) => o.pos = b.pos,
                (PageObject::Table(o), Some(PageObject::Table(b))) if near(o.pos, b.pos) => o.pos = b.pos,
                (PageObject::Arrow(o), Some(PageObject::Arrow(b))) if near(o.tail, b.tail) && near(o.head, b.head) => {
                    (o.tail, o.head) = (b.tail, b.head);
                }
                (PageObject::Shape(o), Some(PageObject::Shape(b)))
                    if o.key_points().iter().zip(b.key_points()).all(|(p, q)| near(*p, q)) =>
                {
                    *o = b.clone();
                }
                (PageObject::Curly(o), Some(PageObject::Curly(b))) => {
                    for (end, was) in [(&mut o.from, b.from), (&mut o.to, b.to)] {
                        if let (CurlyEnd::Point(p), CurlyEnd::Point(q)) = (&*end, was)
                            && near(*p, q)
                        {
                            *end = was;
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::BondOrder;
    use super::super::page::{PageText, TextAlign};
    use super::*;

    /// Cells of assorted sizes with a caption under some, their points off the middle.
    fn cells(n: usize) -> Vec<CellBox> {
        (0..n)
            .map(|k| {
                let (w, h) = (1.0 + (k * 7 % 5) as f32, 1.5 + (k * 5 % 4) as f32);
                let (x, y) = (k as f32 * 2.3 - 4.0, (k * 3 % 7) as f32);
                let body = Bounds::new([x, y], [x + w, y + h]);
                let caption = Bounds::new([x - 0.4, y + h + 0.3], [x + w * 0.5, y + h + 1.0]);
                let outer = if k % 3 == 1 { body.union(caption) } else { body };
                CellBox { outer, body, anchor: [x + 0.3 * w, y + 0.6 * h] }
            })
            .collect()
    }

    /// [`cells`] with the points `frame` spaces along each axis.
    fn cells_for(frame: &LayoutFrame, n: usize) -> Vec<CellBox> {
        let mut cells = cells(n);
        for c in &mut cells {
            for axis in [0, 1].into_iter().filter(|&axis| frame.spacing(axis) == Spacing::BoxCenter) {
                c.anchor[axis] = c.outer.center()[axis];
            }
        }
        cells
    }

    /// Things in order along an axis are evenly spaced: each with where it begins and ends and its
    /// point. By the gap, that is the room between them; else their points are equally far apart,
    /// with the gap between the nearest two.
    #[track_caller]
    fn assert_spaced(frame: &LayoutFrame, axis: usize, things: &[(f32, f32, f32)]) {
        let gaps: Vec<f32> = things.windows(2).map(|w| w[1].0 - w[0].1).collect();
        let steps: Vec<f32> = things.windows(2).map(|w| w[1].2 - w[0].2).collect();
        if frame.spacing(axis) == Spacing::Gap {
            assert!(gaps.iter().all(|&g| near(g, frame.gap)), "{axis}, {frame:?}: {gaps:?}");
        } else {
            let least = gaps.iter().copied().fold(f32::INFINITY, f32::min);
            assert!(steps.iter().all(|&s| near(s, steps[0])), "{axis}, {frame:?}: {steps:?}");
            assert!(gaps.is_empty() || near(least, frame.gap), "{axis}, {frame:?}: {gaps:?}");
        }
    }

    /// [`arrange`] with no blank slot.
    fn arrange_all(frame: &LayoutFrame, cells: &[CellBox]) -> Vec<[f32; 2]> {
        arrange(frame, &cells.iter().copied().map(Some).collect::<Vec<_>>())
    }

    fn moved(cells: &[CellBox], moves: &[[f32; 2]]) -> Vec<CellBox> {
        cells
            .iter()
            .zip(moves)
            .map(|(c, &d)| CellBox {
                outer: c.outer.translate(d),
                body: c.body.translate(d),
                anchor: [c.anchor[0] + d[0], c.anchor[1] + d[1]],
            })
            .collect()
    }

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3
    }

    /// Every kind, alignment and spacing along either axis.
    fn all_frames() -> Vec<LayoutFrame> {
        let mut frames = Vec::new();
        for kind in LayoutKind::ALL {
            for grid_mode in GridMode::ALL {
                for align_x in Align::ALL {
                    for align_y in Align::ALL {
                        for (spacing_x, spacing_y) in
                            Spacing::ALL.into_iter().flat_map(|x| Spacing::ALL.map(|y| (x, y)))
                        {
                            let base = LayoutFrame { kind, grid_mode, align_x, align_y, ..Default::default() };
                            let base = LayoutFrame { spacing_x, spacing_y, columns: 3, ..base };
                            frames.push(LayoutFrame { gap: 0.8, pos: [2.0, -3.0], ..base });
                        }
                    }
                }
            }
        }
        frames
    }

    /// Whatever the frame, its corner is kept, no two cells are nearer than the gap, and laying
    /// out again moves nothing.
    #[test]
    fn nothing_overlaps_and_laying_out_again_moves_nothing() {
        for n in [1, 2, 3, 5, 7] {
            for frame in all_frames() {
                let cells = cells_for(&frame, n);
                let laid = moved(&cells, &arrange_all(&frame, &cells));
                let all = laid.iter().map(|c| c.outer).reduce(Bounds::union).unwrap();
                assert!(near(all.min[0], 2.0) && near(all.min[1], -3.0), "{frame:?}");
                for (i, a) in laid.iter().enumerate() {
                    for b in &laid[i + 1..] {
                        let apart = |k: usize| (b.outer.min[k] - a.outer.max[k]).max(a.outer.min[k] - b.outer.max[k]);
                        assert!(apart(0).max(apart(1)) > frame.gap - 1e-3, "{n} cells, {frame:?}");
                    }
                }
                for d in arrange_all(&frame, &laid) {
                    assert!(d.iter().all(|v| v.abs() < 1e-4), "{n} cells, {frame:?}: {d:?}");
                }
            }
        }
    }

    /// Along each line the cells are evenly spaced by the spacing of that axis, and the lines by
    /// that of the other; across it, the structures are lined up.
    #[test]
    fn lines_are_evenly_spaced_and_lined_up() {
        for frame in all_frames().into_iter().filter(|f| f.kind != LayoutKind::Grid || f.grid_mode != GridMode::Both) {
            let cells = cells_for(&frame, 7);
            let laid = moved(&cells, &arrange_all(&frame, &cells));
            let (lines, along) = frame.lines(0..7);
            let across = 1 - along;
            let align = if across == 0 { frame.align_x } else { frame.align_y };
            let things: Vec<_> = lines
                .iter()
                .map(|line| {
                    let all = line.iter().map(|&k| laid[k].outer).reduce(Bounds::union).unwrap();
                    let mean = line.iter().map(|&k| laid[k].anchor[across]).sum::<f32>() / line.len() as f32;
                    let middle = frame.spacing(across) == Spacing::BoxCenter;
                    let at = if middle { all.center()[across] } else { mean };
                    (all.min[across], all.max[across], at)
                })
                .collect();
            assert_spaced(&frame, across, &things);
            for line in lines {
                let one = |&k: &usize| (laid[k].outer.min[along], laid[k].outer.max[along], laid[k].anchor[along]);
                assert_spaced(&frame, along, &line.iter().map(one).collect::<Vec<_>>());
                let at = |k: usize| {
                    let b = laid[k].body;
                    b.min[across] + align.at() * (b.max[across] - b.min[across])
                };
                assert!(line.iter().all(|&k| near(at(k), at(line[0]))), "{frame:?}");
            }
        }
    }

    /// A grid spaced by its rows has its rows evenly under each other, and a short row where the
    /// alignment says.
    #[test]
    fn rows_of_a_grid_stand_evenly_and_short_ones_are_aligned() {
        for (align_x, at) in [(Align::Start, 0.0), (Align::Center, 0.5), (Align::End, 1.0)] {
            let frame = LayoutFrame { kind: LayoutKind::Grid, columns: 3, align_x, gap: 0.8, ..Default::default() };
            let cells = cells(8);
            let laid = moved(&cells, &arrange_all(&frame, &cells));
            let rows: Vec<Bounds> =
                laid.chunks(3).map(|r| r.iter().map(|c| c.outer).reduce(Bounds::union).unwrap()).collect();
            assert!(rows.windows(2).all(|w| near(w[1].min[1] - w[0].max[1], 0.8)), "{rows:?}");
            let all = rows.iter().copied().reduce(Bounds::union).unwrap();
            for r in &rows {
                assert!(near(r.min[0] - all.min[0], at * (all.width() - r.width())), "{align_x:?}: {rows:?}");
            }
        }
    }

    /// A grid spaced both ways: straight columns and rows, by the gap or the points.
    #[test]
    fn a_full_grid_is_straight_both_ways() {
        for frame in all_frames().into_iter().filter(|f| f.kind == LayoutKind::Grid && f.grid_mode == GridMode::Both) {
            let cells = cells_for(&frame, 8);
            let laid = moved(&cells, &arrange_all(&frame, &cells));
            for (k, c) in laid.iter().enumerate() {
                for (axis, first) in [(0, k % 3), (1, k / 3 * 3)] {
                    let align = [frame.align_x, frame.align_y][axis].at();
                    let at = |c: &CellBox| match frame.spacing(axis) {
                        Spacing::Gap => c.body.min[axis] + align * (c.body.max[axis] - c.body.min[axis]),
                        _ => c.anchor[axis],
                    };
                    assert!(near(at(c), at(&laid[first])), "{frame:?}");
                }
            }
            let track = |axis: usize, cells: &mut dyn Iterator<Item = &CellBox>| {
                let cells: Vec<&CellBox> = cells.collect();
                let all = cells.iter().map(|c| c.outer).reduce(Bounds::union).unwrap();
                (all.min[axis], all.max[axis], cells[0].anchor[axis])
            };
            let columns: Vec<_> = (0..3).map(|t| track(0, &mut laid.iter().skip(t).step_by(3))).collect();
            assert_spaced(&frame, 0, &columns);
            let rows: Vec<_> = laid.chunks(3).map(|row| track(1, &mut row.iter())).collect();
            assert_spaced(&frame, 1, &rows);
            for axis in [0, 1] {
                assert_eq!(frame.uses_align(axis), frame.spacing(axis) == Spacing::Gap, "{frame:?}");
            }
        }
    }

    /// With blank slots, every way to space a grid is even over the cells there are, nothing
    /// overlaps, laying out again moves nothing, and in a grid spaced both ways each cell keeps its
    /// row and column.
    #[test]
    fn blank_slots_take_no_room() {
        // By the slots of three rows of four; no row and no column is all blank.
        let patterns = ["xx.x/x.xx/.xxx", "x.../.x../..xx", "xxxx/...x/x", ".xxx/xx/..xx", "x..x/.xx./x..x"];
        for pattern in patterns {
            let rows: Vec<Vec<bool>> = pattern.split('/').map(|r| r.chars().map(|c| c == 'x').collect()).collect();
            let there = |k: usize| rows[k / 4].get(k % 4).copied().unwrap_or(false);
            for frame in all_frames().into_iter().filter(|f| f.kind == LayoutKind::Grid) {
                let frame = LayoutFrame { columns: 4, ..frame };
                let last = (0..12).rfind(|&k| there(k)).unwrap();
                let slots: Vec<Option<CellBox>> =
                    cells_for(&frame, last + 1).into_iter().enumerate().map(|(k, c)| there(k).then_some(c)).collect();
                let go = |slots: &[Option<CellBox>]| -> Vec<Option<CellBox>> {
                    let moves = arrange(&frame, slots);
                    slots.iter().zip(moves).map(|(c, d)| c.map(|c| moved(&[c], &[d])[0])).collect()
                };
                let laid = go(&slots);
                for d in arrange(&frame, &laid) {
                    assert!(d.iter().all(|v| v.abs() < 1e-4), "{pattern}, {frame:?}: {d:?}");
                }
                let all: Vec<CellBox> = laid.iter().flatten().copied().collect();
                for (i, a) in all.iter().enumerate() {
                    for b in &all[i + 1..] {
                        let apart = |k: usize| (b.outer.min[k] - a.outer.max[k]).max(a.outer.min[k] - b.outer.max[k]);
                        assert!(apart(0).max(apart(1)) > frame.gap - 1e-3, "{pattern}, {frame:?}");
                    }
                }
                let corner = all.iter().map(|c| c.outer).reduce(Bounds::union).unwrap().min;
                assert!(near(corner[0], 2.0) && near(corner[1], -3.0), "{pattern}, {frame:?}");

                let both = frame.grid_mode == GridMode::Both;
                let (along, across) = (frame.along(), 1 - frame.along());
                for axis in [0, 1] {
                    // The rows (axis 1) or columns (axis 0): what each takes on the axis, and its point.
                    let tracks: Vec<Vec<CellBox>> = (0..if axis == 0 { 4 } else { 3 })
                        .map(|t| {
                            let on = |k: &usize| (if axis == 0 { k % 4 } else { k / 4 }) == t;
                            (0..laid.len()).filter(on).filter_map(|k| laid[k]).collect()
                        })
                        .collect();
                    let things: Vec<(f32, f32, f32)> = tracks
                        .iter()
                        .map(|t| {
                            let all = t.iter().map(|c| c.outer).reduce(Bounds::union).unwrap();
                            let mean = t.iter().map(|c| c.anchor[axis]).sum::<f32>() / t.len() as f32;
                            let middle = !both && frame.spacing(axis) == Spacing::BoxCenter;
                            (all.min[axis], all.max[axis], if middle { all.center()[axis] } else { mean })
                        })
                        .collect();
                    if both || axis == across {
                        assert_spaced(&frame, axis, &things);
                    }
                    if both {
                        let align = [frame.align_x, frame.align_y][axis].at();
                        let at = |c: &CellBox| match frame.spacing(axis) {
                            Spacing::Gap => c.body.min[axis] + align * (c.body.max[axis] - c.body.min[axis]),
                            _ => c.anchor[axis],
                        };
                        assert!(
                            tracks.iter().all(|t| t.iter().all(|c| near(at(c), at(&t[0])))),
                            "{pattern}, {frame:?}"
                        );
                    } else if axis == across {
                        for line in &tracks {
                            let one = |c: &CellBox| (c.outer.min[along], c.outer.max[along], c.anchor[along]);
                            assert_spaced(&frame, along, &line.iter().map(one).collect::<Vec<_>>());
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_grid_is_read_row_by_row_from_a_rough_drawing() {
        let at = |x: f32, y: f32| Bounds::new([x, y], [x + 2.0, y + 2.0]);
        let boxes = [at(10.0, 0.4), at(0.0, 5.3), at(5.0, -0.3), at(0.0, 0.0), at(5.2, 5.0)];
        assert_eq!(reading_order(LayoutKind::Grid, &boxes), [3, 2, 0, 1, 4]);
        assert_eq!(reading_order(LayoutKind::Column, &boxes)[..2], [2, 3]);
    }

    fn text(mol: &mut Molecule, s: &str, pos: [f32; 2]) -> u32 {
        let align = TextAlign::Center;
        mol.push_object(PageObject::Text(PageText { id: 0, pos, text: s.into(), align, source: None, color: None }))
    }

    fn pair(mol: &mut Molecule, x: f32) -> [u32; 2] {
        let a = mol.add_atom("C".into(), [x, 0.0], 0);
        let b = mol.add_atom("C".into(), [x + 1.5, 0.0], 0);
        mol.add_bond(a, b, BondOrder::Single);
        [a, b]
    }

    fn no_extents() -> Extents {
        Extents { atoms: HashMap::new(), objects: HashMap::new() }
    }

    /// A frame of two structures, the first with a caption.
    fn framed() -> (Molecule, [u32; 2], [u32; 2], u32) {
        let mut mol = Molecule::default();
        let (a, b) = (pair(&mut mol, 0.0), pair(&mut mol, 5.0));
        let t = text(&mut mol, "1", [0.75, 0.6]);
        mol.add_layout_of(LayoutKind::Row, &[a[0], b[0]].into(), &HashSet::new(), &no_extents()).unwrap();
        (mol, a, b, t)
    }

    /// A caption is under its structure: close under a label too, and not beside or far below it.
    #[test]
    fn a_caption_is_under_its_structure() {
        let body = Bounds::new([0.0, 0.0], [4.0, 3.0]);
        let at = |x: f32, y: f32| Bounds::new([x, y], [x + 0.6, y + 1.0]);
        assert!(is_caption(&body, &at(1.0, 3.2)) && is_caption(&body, &at(1.0, 2.6)));
        assert!(!is_caption(&body, &at(1.0, 2.3)), "beside its foot");
        assert!(!is_caption(&body, &at(4.2, 3.2)) && !is_caption(&body, &at(1.0, 4.8)));
    }

    #[test]
    fn a_structure_goes_in_a_frame_with_its_caption() {
        let (mol, a, b, t) = framed();
        let cells = &mol.layouts[0].cells;
        assert_eq!(cells.len(), 2);
        assert_eq!((&cells[0].atoms[..], &cells[0].objects[..]), (&a[..], &[t][..]));
        assert_eq!((&cells[1].atoms[..], &cells[1].objects[..]), (&b[..], &[][..]));
    }

    /// A drawing without frames is saved as it was before there were any; one with frames comes
    /// back the same, and what a file says of things that are not there is dropped.
    #[test]
    fn frames_are_saved_and_checked() {
        let mut plain = Molecule::default();
        pair(&mut plain, 0.0);
        assert!(!serde_json::to_string(&plain).unwrap().contains("layouts"));

        let (mut mol, a, ..) = framed();
        let json = serde_json::to_string(&mol).unwrap();
        let mut back: Molecule = serde_json::from_str(&json).unwrap();
        assert_eq!(back, mol);
        assert_ne!(back.add_atom("C".into(), [0.0; 2], 0), mol.layouts[0].id, "ids go on after the frame's");

        mol.layouts[0].cells[0].atoms.push(9999);
        mol.layouts[0].cells[1] = LayoutCell { atoms: a.to_vec(), objects: vec![9998] };
        let mut json: serde_json::Value = serde_json::from_str(&json).unwrap();
        json["layouts"] = serde_json::to_value(&mol.layouts).unwrap();
        json["layouts"][0]["kind"] = "Spiral".into();
        json["layouts"][0]["columns"] = 0.into();
        let back: Molecule = serde_json::from_value(json).unwrap();
        let frame = &back.layouts[0];
        assert_eq!((frame.cells.len(), &frame.cells[0].atoms[..]), (1, &a[..]));
        assert_eq!((frame.kind, frame.columns), (LayoutKind::Row, 1));
    }

    /// A frame is copied with everything in it, and not with a part of it.
    #[test]
    fn a_frame_is_copied_whole_or_not_at_all() {
        let (mol, a, b, t) = framed();
        let part = mol.part(&a.into(), &[t].into());
        assert!(part.layouts.is_empty());
        let all = mol.part(&a.into_iter().chain(b).collect(), &[t].into());
        assert_eq!(all.layouts, mol.layouts);

        let mut page = mol.clone();
        page.insert(&all, [0.0, 10.0]);
        assert_eq!(page.layouts.len(), 2);
        let (old, new) = (&page.layouts[0], &page.layouts[1]);
        assert_ne!(old.id, new.id);
        assert!(near(new.pos[1] - old.pos[1], 10.0) && near(new.pos[0], old.pos[0]));
        assert_eq!(new.cells.len(), 2);
        let ids = |f: &LayoutFrame| -> HashSet<u32> {
            f.cells.iter().flat_map(|c| c.atoms.iter().chain(&c.objects)).copied().collect()
        };
        assert_eq!(ids(new).len(), 5);
        assert!(ids(new).is_disjoint(&ids(old)));
    }

    /// What is drawn onto, cut from, or joined to a structure in a frame.
    #[test]
    fn cells_follow_their_structures() {
        let (mut mol, a, b, t) = framed();
        let c = mol.add_atom("C".into(), [-1.5, 0.0], 0);
        mol.add_bond(a[0], c, BondOrder::Single);
        mol.refresh_layouts(&HashSet::new(), &no_extents());
        assert!(mol.layouts[0].cells[0].atoms.contains(&c), "grown");

        let mut cut = mol.clone();
        let bond = cut.bonds.iter().find(|b| b.begin == a[0] && b.end == a[1]).unwrap().id;
        cut.remove_bond(bond);
        cut.refresh_layouts(&HashSet::new(), &no_extents());
        let cells = &cut.layouts[0].cells;
        assert_eq!(cells.len(), 3, "cut in two");
        assert!(cells[0].atoms.contains(&c) && cells[1].atoms == [a[1]] && cells[2].atoms == b);
        assert_eq!(cells.iter().map(|c| c.objects.len()).sum::<usize>(), 1, "one has the caption");

        mol.add_bond(a[1], b[0], BondOrder::Single);
        mol.refresh_layouts(&HashSet::new(), &no_extents());
        assert_eq!(mol.layouts[0].cells.len(), 1, "joined");
        assert_eq!(mol.layouts[0].cells[0].objects, [t]);

        for id in [a, b].concat().into_iter().chain([c]) {
            mol.remove_atom(id);
        }
        mol.refresh_layouts(&HashSet::new(), &no_extents());
        assert_eq!(mol.layouts[0].cells, [LayoutCell { atoms: vec![], objects: vec![t] }]);
        mol.remove_object(t);
        mol.refresh_layouts(&HashSet::new(), &no_extents());
        assert!(mol.layouts.is_empty());
    }

    /// A grid is saved as the list of its slots. One from before there were blanks is wrapped as it
    /// was; slots with nothing of their own are blank, and make no room for themselves.
    #[test]
    fn the_slots_of_a_grid_are_saved_and_checked() {
        use serde_json::{Value, json};
        let mut mol = Molecule::default();
        let ids: Vec<u32> = (0..5).map(|k| mol.add_atom("C".into(), [k as f32 * 3.0, 0.0], 0)).collect();
        let read = |mode: &str, columns: u32, cells: Vec<Value>| -> (u32, Vec<usize>) {
            let mut json = serde_json::to_value(&mol).unwrap();
            json["layouts"] =
                json!([{ "id": 500, "kind": "Grid", "grid_mode": mode, "columns": columns, "cells": cells }]);
            let back: Molecule = serde_json::from_str(&json.to_string()).unwrap();
            let again: Molecule = serde_json::from_str(&serde_json::to_string(&back).unwrap()).unwrap();
            assert_eq!(again, back);
            let frame = &back.layouts[0];
            let name = |c: &LayoutCell| c.atoms.first().map_or(0, |a| 1 + ids.iter().position(|i| i == a).unwrap());
            (frame.columns, frame.cells.iter().map(name).collect())
        };
        let cell = |k: usize| json!({ "atoms": [ids[k - 1]] });
        let blank = || json!({});
        for mode in ["Rows", "Columns", "Both"] {
            assert_eq!(read(mode, 2, (1..=5).map(cell).collect()), (2, vec![1, 2, 3, 4, 5]), "{mode}: an old file");
            assert_eq!(read(mode, 2, vec![cell(1), blank(), cell(2), cell(3)]), (2, vec![1, 0, 2, 3]), "{mode}");
            // Blank rows, columns and ends, and more columns than there are cells.
            let sparse = vec![blank(), cell(1), blank(), blank(), blank(), blank(), cell(2), json!(null), blank()];
            assert_eq!(read(mode, 3, sparse), (2, vec![0, 1, 2]), "{mode}");
            assert_eq!(read(mode, u32::MAX, vec![cell(1), cell(2)]), (2, vec![1, 2]), "{mode}");
        }
        // The same twice, and what is not there.
        let twice = || vec![cell(1), cell(2), cell(1), cell(3), json!({ "atoms": [9999] }), cell(4)];
        assert_eq!(read("Both", 2, twice()), (2, vec![1, 2, 0, 3, 0, 4]));
        assert_eq!(read("Rows", 2, twice()), (2, vec![1, 2, 3, 0, 4]));
    }

    /// Damage in a frame costs its values, or the frame, and never the drawing.
    #[test]
    fn a_damaged_frame_does_not_lose_the_drawing() {
        use serde_json::{Value, json};
        let (mol, ..) = framed();
        let good = serde_json::to_value(&mol).unwrap();
        let read = |key: &str, v: Value| {
            let mut json = good.clone();
            json["layouts"][0][key] = v;
            // As text: what a file has.
            let back: Molecule = serde_json::from_str(&json.to_string()).unwrap();
            assert_eq!(back.atoms, mol.atoms, "{key}");
            back.layouts
        };
        for bad in [json!(null), json!(-1), json!("3"), json!(2.5), json!(1e12), json!([])] {
            let frame = &read("columns", bad)[0];
            assert_eq!(frame, &LayoutFrame { columns: 1, ..mol.layouts[0].clone() });
        }
        for bad in [json!(null), json!("wide"), json!({})] {
            assert_eq!(read("gap", bad.clone())[0].gap, LayoutFrame::DEFAULT_GAP);
            assert_eq!(read("kind", bad.clone())[0].kind, LayoutKind::Row);
            assert_eq!(read("spacing_x", bad.clone())[0].spacing_x, Spacing::Gap);
            assert_eq!(read("align_x", bad)[0].align_x, Align::Center);
        }
        assert_eq!(read("gap", json!(1e39))[0].gap, LayoutFrame::DEFAULT_GAP);
        // A corner that is none, or nowhere near a page: where the structures are.
        for bad in [json!(null), json!([1.0]), json!([null, 0.0]), json!([1e30, 0.0]), json!([0.0, -1e39])] {
            let pos = read("pos", bad)[0].pos;
            assert!(near(pos[0], 0.0) && near(pos[1], 0.0), "{pos:?}");
        }
        for bad in [json!(null), json!(-4), json!(u32::MAX)] {
            assert!(read("id", bad).is_empty());
        }
        let cells = json!([null, { "atoms": [mol.atoms[0].id, null, -3], "objects": 7 }]);
        assert_eq!(read("cells", cells)[0].cells, [LayoutCell { atoms: vec![mol.atoms[0].id], objects: vec![] }]);
        assert!(read("cells", json!(5)).is_empty());

        for bad in [json!(null), json!("frames"), json!([null, 3])] {
            let mut json = good.clone();
            json["layouts"] = bad;
            let back: Molecule = serde_json::from_value(json).unwrap();
            assert!(back.atoms == mol.atoms && back.layouts.is_empty());
        }
        // One bad frame leaves the others.
        let mut json = good.clone();
        json["layouts"].as_array_mut().unwrap().insert(0, json!("?"));
        let back: Molecule = serde_json::from_value(json).unwrap();
        assert_eq!(back.layouts, mol.layouts);
    }

    /// What spaces a row or a column is that of its axis, and the frame keeps the other for when it
    /// is made another kind. The pictures are drawn only for an axis in use.
    #[test]
    fn pictures_are_drawn_only_for_an_axis_in_use() {
        use Spacing::{Centroid, Gap, Visual};
        for kind in LayoutKind::ALL {
            for (spacing_x, spacing_y) in [(Visual, Gap), (Gap, Visual), (Visual, Visual), (Centroid, Gap)] {
                let (mut mol, ..) = framed();
                let frame = &mut mol.layouts[0];
                (frame.kind, frame.spacing_x, frame.spacing_y) = (kind, spacing_x, spacing_y);
                let mut drawn = 0;
                mol.arrange_layouts(&no_extents(), |_, cells| {
                    drawn += 1;
                    vec![None; cells.len()]
                });
                let used = match kind {
                    LayoutKind::Row => spacing_x == Visual,
                    LayoutKind::Column => spacing_y == Visual,
                    LayoutKind::Grid => spacing_x == Visual || spacing_y == Visual,
                };
                assert_eq!(drawn, usize::from(used), "{kind:?} {spacing_x:?} {spacing_y:?}");
                assert_eq!((mol.layouts[0].spacing_x, mol.layouts[0].spacing_y), (spacing_x, spacing_y));
            }
        }
    }

    /// A frame from before the axes had a spacing each, with one for both, is read without it.
    #[test]
    fn a_frame_with_one_spacing_for_both_axes_is_read() {
        let (mol, ..) = framed();
        let mut json = serde_json::to_value(&mol).unwrap();
        let frame = json["layouts"][0].as_object_mut().unwrap();
        frame.remove("spacing_x");
        frame.remove("spacing_y");
        frame.insert("spacing".into(), "Visual".into());
        assert_eq!(serde_json::from_value::<Molecule>(json).unwrap(), mol);
    }

    /// What goes with its atoms has no cell of its own, whatever a file says.
    #[test]
    fn a_file_puts_nothing_in_a_cell_that_stands_on_atoms() {
        use super::super::{CurlyArrow, CurlyEnd};
        let (mut mol, a, ..) = framed();
        let (from, to) = (CurlyEnd::Atom(a[0]), CurlyEnd::Point([0.0, -2.0]));
        let curly = mol.push_object(PageObject::Curly(CurlyArrow::new(from, to, Default::default())));
        let bracket = mol.add_bracket(&a.into(), Default::default()).unwrap();
        let good = mol.layouts.clone();
        mol.layouts[0].cells.push(LayoutCell { atoms: vec![], objects: vec![curly, bracket] });
        mol.layouts[0].cells[0].objects.push(curly);
        let mut json = serde_json::to_value(&mol).unwrap();
        json["layouts"] = serde_json::to_value(&mol.layouts).unwrap();
        let back: Molecule = serde_json::from_value(json).unwrap();
        assert_eq!(back.layouts, good);
    }
}
