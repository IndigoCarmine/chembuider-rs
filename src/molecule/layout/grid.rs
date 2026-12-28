//! The slots of a grid: which row and column each cell is in, and how one is put in, taken out or
//! moved without wrapping the others anew.
//!
//! [`LayoutFrame::cells`] has a grid's slots row by row, [`columns`](LayoutFrame::columns) to a
//! row, an empty cell being a blank slot; the blanks after the last cell are left out. No row and
//! no column is all blank ([`Slots::write`]).
//!
//! What stays together is a *line*: a row, or a column of a grid spaced by its columns
//! ([`GridMode::Columns`]), which is the same with the axes swapped. A cell put in a line moves the
//! later ones of that line alone, up to its first blank slot, and past the end of the longest line
//! the grid grows. Taken out, it leaves a blank in a grid spaced both ways, whose lines are in
//! register; in the others the line closes up.

use std::collections::BTreeMap;

use super::super::reaction_cleanup::Bounds;
use super::{GridMode, LayoutCell, LayoutFrame, LayoutKind};

/// How far out of a line that is being put between two others, or at an end, is shown.
const BESIDE: f32 = 0.5;

#[derive(Default)]
struct Slot {
    cell: LayoutCell,
    /// A cell was here until now, and has left it blank.
    left: bool,
}

/// A grid's cells by line and place in it.
pub(super) struct Slots {
    lines: Vec<Vec<Slot>>,
    mode: GridMode,
}

/// Where in a grid something dragged goes, among the slots before what is dragged leaves them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct GridPlace {
    /// The line, by number; with `new_line`, the one a new line is made before.
    line: usize,
    /// The place in it.
    at: usize,
    new_line: bool,
}

/// What shows where something dragged goes, in molecule units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum DropMark {
    /// Between two cells, or lines.
    Line([[f32; 2]; 2]),
    /// In a blank slot.
    Slot(Bounds),
}

/// Put `cell` at `at` in `line`: the cells from there on move on by one, up to the first blank.
/// Where there is none, a slot before it that what is being moved has left is closed up instead;
/// else the line grows. Returns the place after it.
fn put(line: &mut Vec<Slot>, at: usize, cell: LayoutCell) -> usize {
    if line.len() < at {
        line.resize_with(at, Slot::default);
    }
    let mut at = at;
    if let Some(blank) = (at..line.len()).find(|&k| line[k].cell.is_empty()) {
        line.remove(blank);
    } else if let Some(left) = (0..at).rfind(|&k| line[k].left) {
        line.remove(left);
        at -= 1;
    }
    line.insert(at, Slot { cell, left: false });
    at + 1
}

impl Slots {
    /// The slots of `frame`, a grid. One spaced both ways has all its lines at full length: the
    /// blanks after its last cell are not stored, but can be put on. (Where the lines close up they
    /// are nowhere to be seen.)
    pub(super) fn of(frame: &LayoutFrame) -> Self {
        let mut slots = Self { lines: Vec::new(), mode: frame.grid_mode };
        for (k, cell) in frame.cells.iter().enumerate() {
            let (line, _) = frame.slot(k);
            if slots.lines.len() <= line {
                slots.lines.resize_with(line + 1, Vec::new);
            }
            slots.lines[line].push(Slot { cell: cell.clone(), left: false });
        }
        if slots.mode == GridMode::Both {
            let longest = slots.lines.iter().map(Vec::len).max().unwrap_or(0);
            slots.lines.iter_mut().for_each(|line| line.resize_with(longest, Slot::default));
        }
        slots
    }

    /// Give `frame` these slots, but for the rows and columns that are all blank, and for those that
    /// cells have left where the lines close up.
    pub(super) fn write(self, frame: &mut LayoutFrame) {
        let both = self.mode == GridMode::Both;
        let stays = |slot: Slot| (both || !slot.left).then_some(slot.cell);
        let mut lines: Vec<Vec<LayoutCell>> =
            self.lines.into_iter().map(|line| line.into_iter().filter_map(stays).collect()).collect();
        lines.retain(|line| line.iter().any(|c| !c.is_empty()));
        let longest = lines.iter().map(Vec::len).max().unwrap_or(0);
        let used: Vec<bool> =
            (0..longest).map(|at| lines.iter().any(|l| l.get(at).is_some_and(|c| !c.is_empty()))).collect();
        for line in &mut lines {
            let mut used = used.iter();
            line.retain(|_| used.next().is_some_and(|&u| u));
        }
        let longest = used.iter().filter(|&&u| u).count();
        let by_column = self.mode == GridMode::Columns;
        let (rows, columns) = if by_column { (longest, lines.len()) } else { (lines.len(), longest) };
        let mut cells: Vec<LayoutCell> = Vec::with_capacity(rows * columns);
        for row in 0..rows {
            for column in 0..columns {
                let (line, at) = if by_column { (column, row) } else { (row, column) };
                cells.push(lines[line].get_mut(at).map(std::mem::take).unwrap_or_default());
            }
        }
        while cells.last().is_some_and(LayoutCell::is_empty) {
            cells.pop();
        }
        frame.columns = (columns as u32).max(1);
        frame.cells = cells;
    }

    /// Change every cell by `change`; those it leaves empty have left their slot.
    fn change(&mut self, mut change: impl FnMut(&mut LayoutCell)) {
        for slot in self.lines.iter_mut().flatten().filter(|slot| !slot.cell.is_empty()) {
            change(&mut slot.cell);
            slot.left = slot.cell.is_empty();
        }
    }
}

impl LayoutFrame {
    /// The line slot `k` of a grid is in and its place there.
    fn slot(&self, k: usize) -> (usize, usize) {
        let columns = self.columns.max(1) as usize;
        let (row, column) = (k / columns, k % columns);
        if self.grid_mode == GridMode::Columns { (column, row) } else { (row, column) }
    }

    /// Change every cell that is no blank slot by `change`, and take those it leaves empty out.
    pub(crate) fn change_cells(&mut self, mut change: impl FnMut(&mut LayoutCell)) {
        if self.kind == LayoutKind::Grid {
            let mut slots = Slots::of(self);
            slots.change(change);
            slots.write(self);
        } else {
            self.cells.iter_mut().for_each(&mut change);
            self.cells.retain(|c| !c.is_empty());
        }
    }

    /// Put `pieces` in place of the cells: what has become of each, by its number, none if it is
    /// gone. More than one follow each other in its line.
    pub(super) fn replace_cells(&mut self, mut pieces: Vec<Vec<LayoutCell>>) {
        if self.kind != LayoutKind::Grid {
            self.cells = pieces.into_iter().flatten().collect();
            return;
        }
        let mut slots = Slots::of(self);
        // From the end of each line on, so that what is put in moves no slot still to come.
        for k in (0..self.cells.len()).rev().filter(|&k| !self.cells[k].is_empty()) {
            let (line, at) = self.slot(k);
            let line = &mut slots.lines[line];
            let mut now = std::mem::take(&mut pieces[k]).into_iter();
            line[at].cell = now.next().unwrap_or_default();
            line[at].left = line[at].cell.is_empty();
            for more in now.rev() {
                put(line, at + 1, more);
            }
        }
        slots.write(self);
    }

    /// Bring the cells in line after a host changed the frame from `before`: a grid made of a row or
    /// a column, or given another number of columns, is wrapped anew in reading order, and a row or
    /// a column has no blanks. Between the ways to space a grid each cell keeps its row and column.
    pub(crate) fn wrap_anew(&mut self, before: &LayoutFrame) {
        let grid = self.kind == LayoutKind::Grid;
        if !grid || before.kind != LayoutKind::Grid || before.columns != self.columns {
            self.cells.retain(|c| !c.is_empty());
        }
        if grid {
            Slots::of(self).write(self);
        }
    }

    /// Move what `leaves` says is dragged (cells left empty by it) to `place`, `units` being its
    /// cells in order.
    pub(crate) fn move_to(&mut self, place: GridPlace, units: Vec<LayoutCell>, leaves: impl FnMut(&mut LayoutCell)) {
        let mut slots = Slots::of(self);
        slots.change(leaves);
        if place.new_line {
            let mut line = Vec::new();
            units.into_iter().fold(place.at, |at, unit| put(&mut line, at, unit));
            slots.lines.insert(place.line.min(slots.lines.len()), line);
        } else if let Some(line) = slots.lines.get_mut(place.line) {
            units.into_iter().fold(place.at, |at, unit| put(line, at, unit));
        }
        slots.write(self);
    }

    /// Where something dropped at `at` goes in this grid and how that is shown. `boxes` are those of
    /// the slots, `None` for a blank one, and `dragged` says which of them are being dragged: where
    /// they were still counts as their lines' room, but not as something to stand by.
    pub(crate) fn grid_place(
        &self,
        boxes: &[Option<Bounds>],
        dragged: impl Fn(usize) -> bool,
        at: [f32; 2],
    ) -> Option<(GridPlace, DropMark)> {
        let both = self.grid_mode == GridMode::Both;
        let along = self.along();
        let across = 1 - along;
        let point = |a: f32, c: f32| if along == 0 { [a, c] } else { [c, a] };
        // What the lines take across, and in a grid spaced both ways, the places along them.
        let mut lines: BTreeMap<usize, Bounds> = BTreeMap::new();
        let mut places: BTreeMap<usize, Bounds> = BTreeMap::new();
        let mut staying: BTreeMap<usize, Vec<(usize, Bounds)>> = BTreeMap::new();
        let mut leaving: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        let mut order: Vec<usize> = (0..boxes.len()).collect();
        order.sort_by_key(|&k| self.slot(k));
        for k in order {
            let (line, place) = self.slot(k);
            let Some(b) = boxes[k] else { continue };
            lines.entry(line).and_modify(|all| *all = all.union(b)).or_insert(b);
            places.entry(place).and_modify(|all| *all = all.union(b)).or_insert(b);
            if dragged(k) {
                leaving.entry(line).or_default().push(place);
            } else {
                staying.entry(line).or_default().push((place, b));
            }
        }
        let all = lines.values().copied().reduce(Bounds::union)?;
        let stay = |line: usize| staying.get(&line).map_or(&[][..], Vec::as_slice);
        let left = |line: usize| leaving.get(&line).map_or(&[][..], Vec::as_slice);
        let off = |b: &Bounds, axis: usize| (b.min[axis] - at[axis]).max(at[axis] - b.max[axis]).max(0.0);
        let nearest = |of: &BTreeMap<usize, Bounds>, axis: usize| {
            of.iter().min_by(|a, b| off(a.1, axis).total_cmp(&off(b.1, axis))).map(|(&n, _)| n)
        };

        // Between two lines, before the first or after the last: a line of its own.
        let bands: Vec<(usize, Bounds)> = lines.iter().map(|(&n, &b)| (n, b)).collect();
        let (first, last) = (bands[0], bands[bands.len() - 1]);
        let between = bands.windows(2).find_map(|w| {
            let (lo, hi) = (w[0].1.max[across], w[1].1.min[across]);
            // Lines that touch have a little room between them all the same.
            let height = |b: &Bounds| b.max[across] - b.min[across];
            let room = ((hi - lo) * 0.5).max((0.15 * height(&w[0].1).min(height(&w[1].1))).min(0.35));
            let middle = (lo + hi) * 0.5;
            ((at[across] - middle).abs() < room).then_some((w[1].0, middle))
        });
        let new_line = if at[across] < first.1.min[across] {
            Some((first.0, first.1.min[across] - BESIDE))
        } else if at[across] > last.1.max[across] {
            Some((last.0 + 1, last.1.max[across] + BESIDE))
        } else {
            between
        };
        let line = nearest(&lines, across)?;
        if let Some((before, c)) = new_line {
            let place = if both {
                nearest(&places, along)?
            } else {
                // In no register: beside the cell nearest in the line next to it.
                let to = |b: &Bounds| (b.center()[along] - at[along]).abs();
                let beside = stay(line).iter().min_by(|a, b| to(&a.1).total_cmp(&to(&b.1))).map_or(0, |c| c.0);
                beside - left(line).iter().filter(|&&place| place < beside).count()
            };
            let mark = DropMark::Line([point(all.min[along], c), point(all.max[along], c)]);
            return Some((GridPlace { line: before, at: place, new_line: true }, mark));
        }

        let band = lines[&line];
        let slot = |lo: f32, hi: f32| {
            let (a, b) = (point(lo, band.min[across]), point(hi, band.max[across]));
            DropMark::Slot(Bounds::new(a, b))
        };
        let bar = |a: f32| DropMark::Line([point(a, band.min[across]), point(a, band.max[across])]);
        let here = stay(line);
        let (place, mark) = if both {
            let near = nearest(&places, along)?;
            let is_there = |place: usize| here.iter().find(|c| c.0 == place).map(|c| c.1);
            let place = near + usize::from(is_there(near).is_some_and(|b| at[along] > b.center()[along]));
            let mark = match places.get(&place) {
                Some(b) if is_there(place).is_none() => slot(b.min[along], b.max[along]),
                next => {
                    let before = places.range(..place).next_back().map(|(_, b)| b.max[along]);
                    bar(match (before, next) {
                        (Some(lo), Some(hi)) => (lo + hi.min[along]) * 0.5,
                        (None, _) => all.min[along] - BESIDE,
                        (Some(lo), None) => lo + BESIDE,
                    })
                }
            };
            (place, mark)
        } else {
            let next = here.iter().position(|c| c.1.center()[along] > at[along]).unwrap_or(here.len());
            let before = next.checked_sub(1).map(|n| here[n]);
            let mark = match (before, here.get(next)) {
                (Some(a), Some(b)) => bar((a.1.max[along] + b.1.min[along]) * 0.5),
                (Some(a), None) => bar(a.1.max[along] + BESIDE),
                (None, Some(b)) => bar(b.1.min[along] - BESIDE),
                (None, None) => slot(band.min[along], band.max[along]),
            };
            // Between the two it was between: where it was.
            let after = before.map_or(0, |c| c.0 + 1);
            let until = here.get(next).map_or(usize::MAX, |c| c.0);
            let own = left(line).iter().copied().find(|place| (after..until).contains(place));
            (own.unwrap_or(after), mark)
        };
        Some((GridPlace { line, at: place, new_line: false }, mark))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A grid of cells each of one atom, named by a letter, a blank being a point: `"AB/C.D"`. For
    /// a grid spaced by its columns, the lines are its columns.
    fn grid(mode: GridMode, lines: &str) -> LayoutFrame {
        let cell =
            |c: char| LayoutCell { atoms: (c != '.').then_some(c as u32).into_iter().collect(), objects: vec![] };
        let lines =
            lines.split('/').map(|l| l.chars().map(|c| Slot { cell: cell(c), left: false }).collect()).collect();
        let mut frame = LayoutFrame { kind: LayoutKind::Grid, grid_mode: mode, ..Default::default() };
        Slots { lines, mode }.write(&mut frame);
        frame
    }

    fn shown(frame: &LayoutFrame) -> String {
        let name = |s: &Slot| s.cell.atoms.first().map_or('.', |&a| char::from_u32(a).unwrap());
        let line = |l: &Vec<Slot>| l.iter().map(name).collect::<String>().trim_end_matches('.').to_owned();
        Slots::of(frame).lines.iter().map(line).collect::<Vec<_>>().join("/")
    }

    /// The box of place `at` of line `line`: six wide, four apart. With the axes swapped for a grid
    /// spaced by its columns.
    fn spot(frame: &LayoutFrame, line: usize, at: usize) -> Bounds {
        let p = if frame.along() == 0 { [at, line] } else { [line, at] }.map(|n| n as f32 * 10.0);
        Bounds::new(p, [p[0] + 6.0, p[1] + 6.0])
    }

    /// Drop `what` (which may be in the grid) at `along` and `across` the lines.
    fn dropped(frame: &LayoutFrame, what: &str, along: f32, across: f32) -> (String, DropMark) {
        let is = |c: &LayoutCell| c.atoms.first().is_some_and(|&a| what.contains(char::from_u32(a).unwrap()));
        let boxes: Vec<_> = (0..frame.cells.len())
            .map(|k| {
                let (line, at) = frame.slot(k);
                (!frame.cells[k].is_empty()).then(|| spot(frame, line, at))
            })
            .collect();
        let at = if frame.along() == 0 { [along, across] } else { [across, along] };
        let (place, mark) = frame.grid_place(&boxes, |k| is(&frame.cells[k]), at).unwrap();
        let mut frame = frame.clone();
        let units = what.chars().map(|c| LayoutCell { atoms: vec![c as u32], objects: vec![] }).collect();
        frame.move_to(place, units, |c| {
            if is(c) {
                *c = LayoutCell::default();
            }
        });
        (shown(&frame), mark)
    }

    /// Three reactions, one to a line: two reactants, an arrow and the product.
    const REACTIONS: &str = "ABaP/CDbQ/EFcR";

    #[test]
    fn a_grid_is_written_row_by_row() {
        for mode in GridMode::ALL {
            let frame = grid(mode, "AB/C.D/.E");
            assert_eq!(shown(&frame), "AB/C.D/.E", "{mode:?}");
        }
        assert_eq!(grid(GridMode::Rows, "AB/C.D").columns, 3);
        assert_eq!(grid(GridMode::Columns, "AB/C.D").columns, 2);
        // Lines and places that are all blank go, and so do the blanks at the end.
        let frame = grid(GridMode::Both, ".A.B/..../.C../");
        assert_eq!((shown(&frame).as_str(), frame.columns, frame.cells.len()), ("AB/C", 2, 3));
    }

    /// At every place of every line: that line alone moves on, and the grid grows by one.
    #[test]
    fn put_in_a_line_no_other_line_moves() {
        for mode in GridMode::ALL {
            let frame = grid(mode, REACTIONS);
            let lines: Vec<&str> = REACTIONS.split('/').collect();
            for line in 0..3 {
                for at in 0..=4 {
                    let mut want: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
                    want[line].insert(at, 'X');
                    // In the room before the place, just before the cell there, and just after the last.
                    let x = at as f32 * 10.0;
                    for along in
                        [x - 2.0, x - 1.0, if at < 4 { x + 2.0 } else { x - 4.5 }, if at > 0 { x - 6.0 } else { -3.0 }]
                    {
                        for across in [0.5, 3.0, 5.5] {
                            let (now, mark) = dropped(&frame, "X", along, line as f32 * 10.0 + across);
                            assert_eq!(now, want.join("/"), "{mode:?}, line {line}, at {at}, {along}");
                            let DropMark::Line(ends) = mark else { panic!("{mark:?}") };
                            let axis = frame.along();
                            assert_eq!(ends[0][axis], ends[1][axis], "across the line");
                            assert_eq!(
                                [ends[0][1 - axis], ends[1][1 - axis]],
                                [0.0, 6.0].map(|c| line as f32 * 10.0 + c)
                            );
                        }
                    }
                }
            }
        }
    }

    /// Between any two lines, and before and after them all: a line of its own, at the place under
    /// the pointer.
    #[test]
    fn put_between_lines_it_is_a_new_one() {
        for mode in GridMode::ALL {
            let frame = grid(mode, REACTIONS);
            for before in 0..=3 {
                for at in 0..4 {
                    let mut want: Vec<String> = REACTIONS.split('/').map(str::to_owned).collect();
                    want.insert(before, format!("{}X", ".".repeat(at)));
                    let across = before as f32 * 10.0 - 2.0;
                    let (now, mark) = dropped(&frame, "X", at as f32 * 10.0 + 3.0, across);
                    // A first line of blanks and one cell keeps its place too.
                    assert_eq!(now, want.join("/"), "{mode:?}, before {before}, at {at}");
                    let DropMark::Line(ends) = mark else { panic!("{mark:?}") };
                    let axis = frame.along();
                    assert_eq!([ends[0][axis], ends[1][axis]], [0.0, 36.0], "the whole length");
                    assert_eq!(ends[0][1 - axis], ends[1][1 - axis]);
                }
            }
            // Beside the corners: the first or last place.
            assert_eq!(dropped(&frame, "X", -3.0, 8.0).0, "ABaP/X/CDbQ/EFcR");
            assert_eq!(dropped(&frame, "X", 39.0, 8.0).0, "ABaP/...X/CDbQ/EFcR");
        }
    }

    #[test]
    fn a_blank_slot_is_filled_and_nothing_moves() {
        let frame = grid(GridMode::Both, "ABaP/C.bQ/EF");
        for along in [8.5, 13.0, 17.5] {
            let (now, mark) = dropped(&frame, "X", along, 13.0);
            assert_eq!(now, "ABaP/CXbQ/EF");
            assert_eq!(mark, DropMark::Slot(spot(&frame, 1, 1)));
        }
        assert_eq!(dropped(&frame, "X", 5.0, 13.0), ("ABaP/CXbQ/EF".into(), DropMark::Slot(spot(&frame, 1, 1))));
        assert_eq!(dropped(&frame, "X", 33.0, 23.0), ("ABaP/C.bQ/EF.X".into(), DropMark::Slot(spot(&frame, 2, 3))));
        // Before the first of the line: it moves into the blank, and no farther.
        assert_eq!(dropped(&frame, "X", -1.0, 13.0).0, "ABaP/XCbQ/EF");
        assert_eq!(dropped(&frame, "X", 1.0, 23.0).0, "ABaP/C.bQ/XEF");
        // Where the lines close up a blank has no room of its own, and is used up all the same.
        for mode in [GridMode::Rows, GridMode::Columns] {
            let frame = grid(mode, "ABaP/C.bQ/EF");
            assert_eq!(dropped(&frame, "X", 18.0, 13.0).0, "ABaP/CXbQ/EF", "{mode:?}");
        }
    }

    /// What is moved leaves a blank in a grid spaced both ways, and its line closes up in the
    /// others; where it goes is where it was shown, before it left.
    #[test]
    fn moved_within_the_grid() {
        use GridMode::{Both, Columns, Rows};
        let cases = [
            // To the end and the start of another line.
            (Both, "B", 38.0, 13.0, "A.aP/CDbQB/EFcR"),
            (Rows, "B", 38.0, 13.0, "AaP/CDbQB/EFcR"),
            (Columns, "B", 38.0, 13.0, "AaP/CDbQB/EFcR"),
            (Both, "R", -2.0, 3.0, "RABaP/CDbQ/EFc"),
            (Rows, "R", -2.0, 3.0, "RABaP/CDbQ/EFc"),
            // Within its line: the others make room in the blank it left, to either side.
            (Both, "P", 1.0, 3.0, "PABa/CDbQ/EFcR"),
            (Both, "A", 38.0, 3.0, "BaPA/CDbQ/EFcR"),
            (Both, "B", 28.0, 3.0, "AaBP/CDbQ/EFcR"),
            (Rows, "A", 38.0, 3.0, "BaPA/CDbQ/EFcR"),
            (Rows, "A", 18.0, 3.0, "BAaP/CDbQ/EFcR"),
            (Columns, "P", 8.0, 3.0, "APBa/CDbQ/EFcR"),
            // To a line of its own.
            (Both, "D", 13.0, 28.0, "ABaP/C.bQ/EFcR/.D"),
            (Rows, "D", 13.0, 28.0, "ABaP/CbQ/EFcR/.D"),
            // Two together.
            (Both, "CD", 38.0, 3.0, "ABaPCD/..bQ/EFcR"),
            (Rows, "CD", 8.0, 23.0, "ABaP/bQ/ECDFcR"),
        ];
        for (mode, what, along, across, want) in cases {
            assert_eq!(dropped(&grid(mode, REACTIONS), what, along, across).0, want, "{mode:?} {what}");
        }
        // Let go where it was, whatever is there: as it was.
        for mode in GridMode::ALL {
            for lines in [REACTIONS, "AB/C/DE", "A.B/CD", "AB.C/D.E", "A/.B"] {
                let frame = grid(mode, lines);
                for k in (0..frame.cells.len()).filter(|&k| !frame.cells[k].is_empty()) {
                    let (line, at) = frame.slot(k);
                    let what = char::from_u32(frame.cells[k].atoms[0]).unwrap().to_string();
                    let here = |n: usize, d: f32| n as f32 * 10.0 + d;
                    for d in [0.5, 3.0, 5.5] {
                        let (now, _) = dropped(&frame, &what, here(at, d), here(line, 3.0));
                        assert_eq!(now, lines, "{mode:?} {what}");
                    }
                }
            }
        }
        // The last of its line goes, and the line with it; so does a place no other line has.
        assert_eq!(dropped(&grid(GridMode::Both, "ABC/D"), "D", 38.0, 3.0).0, "ABCD");
        assert_eq!(dropped(&grid(GridMode::Both, "ABC/D"), "C", 13.0, 13.0).0, "AB/DC");
    }

    /// The blanks after the last cell are slots like any other, though they are not stored: a cell
    /// of the last line put on one, or beside the last, leaves its own slot blank. Only past a cell
    /// in the last place of all is there none, and the slot it left closes up.
    #[test]
    fn moved_onto_a_blank_after_the_last_cell() {
        let both = grid(GridMode::Both, "ABaP/CDbQ/EF");
        let cases = [
            ("F", 23.0, "E.F"),
            ("F", 33.0, "E..F"),
            ("E", 23.0, ".FE"),
            ("E", 33.0, ".F.E"),
            ("EF", 23.0, "..EF"),
            ("F", 38.0, "E..F"),
            ("E", 38.0, ".F.E"),
        ];
        for (what, along, want) in cases {
            let (now, mark) = dropped(&both, what, along, 23.0);
            assert_eq!(now, format!("ABaP/CDbQ/{want}"), "{what} to {along}");
            assert_eq!(mark, DropMark::Slot(spot(&both, 2, along as usize / 10)), "{what} to {along}");
        }
        assert_eq!(dropped(&grid(GridMode::Both, REACTIONS), "E", 38.0, 23.0).0, "ABaP/CDbQ/FcRE", "a full line");
        // A line that closes up has no blank to put it on: after its last cell is next to it.
        for mode in [GridMode::Rows, GridMode::Columns] {
            let frame = grid(mode, "ABaP/CDbQ/EF");
            for along in [23.0, 33.0, 38.0] {
                assert_eq!(dropped(&frame, "F", along, 23.0).0, "ABaP/CDbQ/EF", "{mode:?}");
                assert_eq!(dropped(&frame, "E", along, 23.0).0, "ABaP/CDbQ/FE", "{mode:?}");
            }
        }
    }

    #[test]
    fn taken_out_and_cut_in_pieces() {
        let without = |mode, lines: &str, what: &str| {
            let mut frame = grid(mode, lines);
            frame.change_cells(|c| c.atoms.retain(|&a| !what.contains(char::from_u32(a).unwrap())));
            shown(&frame)
        };
        assert_eq!(without(GridMode::Both, REACTIONS, "D"), "ABaP/C.bQ/EFcR");
        assert_eq!(without(GridMode::Both, REACTIONS, "BDF"), "AaP/CbQ/EcR", "a column of blanks goes");
        for mode in [GridMode::Rows, GridMode::Columns] {
            assert_eq!(without(mode, REACTIONS, "D"), "ABaP/CbQ/EFcR", "{mode:?}");
        }
        for mode in GridMode::ALL {
            assert_eq!(without(mode, REACTIONS, "CDbQ"), "ABaP/EFcR", "{mode:?}: the line goes");
            // B in three, D gone.
            let mut frame = grid(mode, REACTIONS);
            let cell = |c: char| LayoutCell { atoms: vec![c as u32], objects: vec![] };
            let pieces = frame.cells.iter().map(|c| match char::from_u32(c.atoms[0]).unwrap() {
                'B' => vec![cell('B'), cell('X'), cell('Y')],
                'D' => vec![],
                c => vec![cell(c)],
            });
            let pieces = pieces.collect();
            frame.replace_cells(pieces);
            let want = if mode == GridMode::Both { "ABXYaP/C.bQ/EFcR" } else { "ABXYaP/CbQ/EFcR" };
            assert_eq!(shown(&frame), want, "{mode:?}");
        }
    }

    /// A number of columns set, and another kind of frame, wrap the cells anew; another way to
    /// space the grid does not.
    #[test]
    fn wrapped_anew_only_when_asked_to() {
        let before = grid(GridMode::Both, "AB.C/.D/..EF");
        let changed = |change: &dyn Fn(&mut LayoutFrame)| {
            let mut frame = before.clone();
            change(&mut frame);
            frame.wrap_anew(&before);
            frame
        };
        assert_eq!(shown(&changed(&|f| f.columns = 2)), "AB/CD/EF");
        assert_eq!(shown(&changed(&|f| f.grid_mode = GridMode::Rows)), "AB.C/.D/..EF");
        let columns = changed(&|f| f.grid_mode = GridMode::Columns);
        assert_eq!((shown(&columns).as_str(), &columns.cells), ("A/BD/..E/C.F", &before.cells));
        let row = changed(&|f| f.kind = LayoutKind::Row);
        assert_eq!(
            row.cells.iter().map(|c| c.atoms[0]).collect::<Vec<_>>(),
            "ABCDEF".chars().map(u32::from).collect::<Vec<_>>()
        );
        let mut again = row.clone();
        again.kind = LayoutKind::Grid;
        again.wrap_anew(&row);
        assert_eq!((shown(&again).as_str(), again.columns), ("ABCD/EF", 4));
        // More columns than cells: as many as there are.
        assert_eq!(changed(&|f| f.columns = u32::MAX).columns, 6);
    }
}
