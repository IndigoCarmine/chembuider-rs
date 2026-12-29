//! Layout frames in the editor ([`crate::molecule::layout`]): making, changing and releasing
//! them, laying them out again when what is in them changes, and the drags that move a frame and
//! put structures in and out of one.
//!
//! **When frames are laid out.** [`ChemStructEditor::update_layouts`], which every frame of
//! [`show`](ChemStructEditor::show) ends with, compares the drawing with the one last laid out
//! ([`Settled`]). A drawing that was edited is laid out, in the undo step the edit made, whoever
//! made it: the canvas, or a host between two frames. One that changed without an edit (a file
//! opened, an undo) is taken as it is. While a drag, a text box or a cleanup is under way it
//! waits for the end.
//!
//! **Drags.** A frame is moved by its border. A structure moved whole takes the rest of its cell
//! with it, and where it is let go decides: over a frame it goes in at the place shown (a line
//! between its neighbours to be; in a grid also one between two lines, or a blank slot's outline),
//! elsewhere it is in none. A text let go under a structure is its
//! caption. What is in a frame and moves with all the rest of it moves the frame.
//!
//! What is on an arrow ([`crate::molecule::on_arrow`]) and dragged away is off it; the caption of a
//! structure there, dragged without it, goes back.
//!
//! **Other moves** (the arrow keys, a turn, a cleanup) take nothing out of a frame: a structure
//! goes back to its place, what hangs on it with it ([`Molecule::captions_follow`]).

use super::on_arrow::ArrowDrop;
use super::{ChemStructEditor, KeyboardTarget, SCALE_FACTOR, fonts, interact, scene, tools};
use crate::config::StyleConfig;
use crate::molecule::layout::{CellBox, DropMark, GridPlace, drop_place, is_caption};
use crate::molecule::on_arrow::{off, out, straight};
use crate::molecule::reaction_cleanup::{Bounds, Extents, riding_on};
use crate::molecule::{LayoutCell, LayoutFrame, LayoutKind, Molecule, PageArrow, PageObject};
use crate::render::egui::ink::ink_centroid;
use crate::render::{DisplayList, RenderOpts};
use std::collections::{HashMap, HashSet, VecDeque};

/// How far a frame's border is drawn outside what it lays out: in molecule units, and at least so
/// many pixels.
const BORDER_ROOM: f32 = 0.3;
const BORDER_ROOM_PX: f32 = 6.0;
/// How near a border the pointer is on it.
const BORDER_HIT_PX: f32 = 5.0;
/// How far outside a grid's border the pointer still puts what it drags in the grid (molecule
/// units; a bond is 1.5).
const GRID_REACH: f32 = 1.0;
/// How little a structure of a grid is moved to be put back: a quarter of its size, within these
/// bounds.
const HARDLY_LEAST: f32 = 0.3;
const HARDLY_MOST: f32 = 0.75;

/// The fonts and the style a drawing is measured with away from the canvas, at a fixed scale: the
/// zoom changes nothing.
pub(super) struct Ruler<'a> {
    fonts: egui::epaint::text::Fonts,
    style: &'a StyleConfig,
}

impl<'a> Ruler<'a> {
    const XF: scene::RenderTransform =
        scene::RenderTransform { coord_scale: SCALE_FACTOR, offset: egui::Vec2::ZERO, visual_scale: 1.0 };

    pub(super) fn new(style: &'a StyleConfig) -> Self {
        Self { fonts: fonts::standalone_fonts(), style }
    }

    /// The boxes of the labels and page objects of `mol`.
    pub(super) fn measure(&mut self, mol: &Molecule) -> Extents {
        let mut view = self.fonts.with_pixels_per_point(1.0);
        let built = scene::MoleculeScene::build(mol, self.style, Self::XF, |job| view.layout_job(job));
        let to_mol = |r: egui::Rect| {
            Bounds::new(
                [r.min.x / SCALE_FACTOR, r.min.y / SCALE_FACTOR],
                [r.max.x / SCALE_FACTOR, r.max.y / SCALE_FACTOR],
            )
        };
        Extents {
            atoms: built.labels.iter().map(|(&id, l)| (id, to_mol(l.rect))).collect(),
            objects: built
                .objects
                .iter()
                .filter(|o| o.rect.is_finite())
                .map(|o| (o.object_id, to_mol(o.rect)))
                .collect(),
        }
    }

    /// [`measure`](Self::measure) for the frames of `mol`, and the texts `fresh`. The automatic
    /// curve of a curly arrow goes round the atoms near it, those of the next cell too: one on a
    /// single structure is measured with that alone, or laying out would change what it goes by.
    fn measure_laid_out(&mut self, mol: &Molecule, fresh: &HashSet<u32>) -> Extents {
        let (atoms, objects) = mol.laid_out_things(fresh);
        let part = mol.part(&atoms, &objects);
        let mut extents = self.measure(&part);
        let curly: Vec<Vec<u32>> = part.curly_arrows().map(|c| c.atoms(&part)).filter(|on| !on.is_empty()).collect();
        if !curly.is_empty() {
            for structure in part.structures() {
                let structure: HashSet<u32> = structure.into_iter().collect();
                if curly.iter().any(|on| on.iter().all(|a| structure.contains(a))) {
                    let alone = self.measure(&part.part(&structure, &HashSet::new()));
                    extents.objects.extend(alone.objects);
                }
            }
        }
        extents
    }

    /// The centroid of the picture `alone` (of a cell, see [`Molecule::cells_alone`]). `None` when
    /// nothing of it shows on white.
    fn ink(&mut self, alone: &Molecule) -> Option<[f32; 2]> {
        let mut view = self.fonts.with_pixels_per_point(1.0);
        let built = scene::MoleculeScene::build(alone, self.style, Self::XF, |job| view.layout_job(job));
        let list = DisplayList::from_scene(&built, &RenderOpts { shadows: false });
        let at = ink_centroid(&list, built.bounds(alone, Self::XF)?, || view.image())?;
        Some([at.x / SCALE_FACTOR, at.y / SCALE_FACTOR])
    }
}

/// The centroids of the cells' pictures, kept from one layout to the next: a picture is drawn again
/// only when it looks different.
///
/// What a picture is drawn from is kept whole and compared whole, so whatever the drawing or the
/// style comes to hold counts too. Where the cell is on the page does not. There is one picture a
/// cell, of the cells there are.
#[derive(Debug, Clone, Default)]
pub(super) struct InkCache {
    style: Option<StyleConfig>,
    /// By the first atom (or object) of the cell: what was drawn, and its centroid from there.
    cells: HashMap<u32, (Molecule, Option<[f32; 2]>)>,
}

impl InkCache {
    /// The centroid of each of `cells`' pictures on the page.
    fn centroids(&mut self, ruler: &mut Ruler, mol: &Molecule, cells: &[LayoutCell]) -> Vec<Option<[f32; 2]>> {
        if self.style.as_ref() != Some(ruler.style) {
            self.cells.clear();
            self.style = Some(ruler.style.clone());
        }
        let alone = mol.cells_alone(cells).into_iter();
        let centroid = |(mut alone, from): (Molecule, [f32; 2])| {
            let first = alone.atoms.first().map(|a| a.id).or_else(|| alone.objects.first().map(PageObject::id))?;
            let kept = self.cells.get(&first).filter(|(kept, _)| {
                take_near_positions(&mut alone, kept);
                alone == *kept
            });
            let at = match kept {
                Some(&(_, at)) => at,
                None => {
                    let at = ruler.ink(&alone);
                    self.cells.insert(first, (alone, at));
                    at
                }
            };
            at.map(|at| [at[0] + from[0], at[1] + from[1]])
        };
        alone.map(centroid).collect()
    }

    /// Forget the cells that are in no frame of `mol` any more.
    fn keep_those_of(&mut self, mol: &Molecule) {
        if !self.cells.is_empty() {
            let cells = mol.layouts.iter().flat_map(|f| &f.cells);
            let ids: HashSet<u32> = cells.flat_map(|c| c.atoms.iter().chain(&c.objects)).copied().collect();
            self.cells.retain(|id, _| ids.contains(id));
        }
    }
}

/// Give what is in `mol` as good as where it is in `kept` the position there: what moving on the
/// page and back to the origin rounds off changes no picture.
fn take_near_positions(mol: &mut Molecule, kept: &Molecule) {
    const ROUNDING: f32 = 3e-4;
    let take = |p: &mut [f32; 2], q: [f32; 2]| {
        if (p[0] - q[0]).abs() <= ROUNDING && (p[1] - q[1]).abs() <= ROUNDING {
            *p = q;
        }
    };
    for (a, k) in mol.atoms.iter_mut().zip(&kept.atoms) {
        take(&mut a.pos, k.pos);
    }
    for pair in mol.objects.iter_mut().zip(&kept.objects) {
        match pair {
            (PageObject::Text(o), PageObject::Text(k)) => take(&mut o.pos, k.pos),
            (PageObject::Table(o), PageObject::Table(k)) => take(&mut o.pos, k.pos),
            (PageObject::Arrow(o), PageObject::Arrow(k)) => {
                take(&mut o.tail, k.tail);
                take(&mut o.head, k.head);
            }
            (PageObject::Shape(o), PageObject::Shape(k)) => {
                let near =
                    |(p, q): (&[f32; 2], [f32; 2])| (p[0] - q[0]).abs() <= ROUNDING && (p[1] - q[1]).abs() <= ROUNDING;
                if o.key_points().iter().zip(k.key_points()).all(near) {
                    *o = k.clone();
                }
            }
            (PageObject::Curly(o), PageObject::Curly(k)) => {
                let kept = PageObject::Curly(k.clone()).key_points();
                o.free_points_mut().into_iter().zip(kept).for_each(|(p, q)| take(p, q));
            }
            _ => {}
        }
    }
}

/// A frame's cells as last measured, with where the frame was then.
#[derive(Debug, Clone)]
struct FrameBoxes {
    id: u32,
    pos: [f32; 2],
    /// `None` for a blank slot of a grid.
    cells: Vec<Option<CellBox>>,
}

/// The drawing its frames were last laid out in (or were found in).
#[derive(Debug, Clone)]
pub(super) struct Settled {
    molecule: Molecule,
    /// [`ChemStructEditor::edits`] then.
    edits: u64,
    /// Its frames' boxes, once measured.
    boxes: Option<Vec<FrameBoxes>>,
}

/// What the last undo step took from the history when it was made, for when the frames undo the
/// change and the step goes again.
#[derive(Debug, Clone)]
pub(super) struct GivenUp {
    /// How many steps there were with it.
    pub(super) steps: usize,
    /// The step that was one too many, and where the keyboard was aiming at it.
    pub(super) oldest: (Option<Molecule>, Option<KeyboardTarget>),
    /// The redo history, likewise.
    pub(super) redo: (VecDeque<Molecule>, VecDeque<KeyboardTarget>),
}

impl ChemStructEditor {
    /// Lay the frames out again if what is in them was edited since they were
    /// ([module docs](self)), as part of the edit's undo step. Returns whether anything moved.
    ///
    /// [`show`](Self::show) does this. A host calls it after a change of its own that it goes on
    /// from before the next frame.
    ///
    /// The named structures and their labels are brought up to date first
    /// ([`Molecule::update_compounds`]).
    pub fn update_layouts(&mut self) -> bool {
        let named = self.update_compounds();
        self.lay_out_again() | named
    }

    fn lay_out_again(&mut self) -> bool {
        if !self.lays_out() {
            self.unplaced = false;
            self.settled = None;
            self.ink = InkCache::default();
            return false;
        }
        let busy = self.gesture.is_some()
            || self.label_edit.is_some()
            || self.text_edit.is_some()
            || self.table_edit.is_some()
            || self.is_cleaning();
        if busy {
            return self.follow_arrow_end();
        }
        let edited = match &mut self.settled {
            Some(settled) if settled.molecule == self.molecule => {
                settled.edits = self.edits;
                false
            }
            Some(settled) => settled.edits != self.edits && !self.undo_stack.is_empty(),
            None => false,
        };
        if !std::mem::take(&mut self.unplaced) && !edited {
            if self.settled.as_ref().is_none_or(|s| s.molecule != self.molecule) {
                self.settle();
            }
            self.measure_settled();
            return false;
        }

        let edit = self.molecule.clone();
        if let Some(settled) = self.settled.take() {
            let before = settled.molecule;
            let at = |m: &Molecule, id: u32| m.object_by_id(id).and_then(|o| o.as_text()).map(|t| t.pos);
            let texts = self.molecule.objects.iter().filter(|o| o.as_text().is_some()).map(PageObject::id);
            let fresh = texts.filter(|&id| at(&before, id) != at(&self.molecule, id)).collect();
            self.molecule.release_joined(&before);
            self.molecule.captions_back(&before);
            self.molecule.captions_follow(&before);
            self.molecule.carry_layouts(&before);
            self.lay_out(&fresh);
            self.settle_near(&before);
        } else {
            self.lay_out(&HashSet::new());
        }
        // An edit the frames undo (a structure dragged back to its place) is no step.
        if self.undo_stack.back() == Some(&self.molecule) {
            self.drop_step();
        }
        self.molecule != edit
    }

    /// Take the drawing just laid out as it was `before`, as far as only rounding is between them.
    pub(super) fn settle_near(&mut self, before: &Molecule) {
        self.molecule.snap_layouts_to(before);
        self.molecule.keep_arrow_order(before);
        if let Some(settled) = &mut self.settled {
            settled.molecule = self.molecule.clone();
        }
    }

    /// Take the last undo step back, which turned out to change nothing, with all it did to the
    /// history.
    pub(super) fn drop_step(&mut self) {
        let given_up = self.given_up.take().filter(|g| g.steps == self.undo_stack.len());
        self.undo_stack.pop_back();
        self.undo_targets.pop_back();
        let Some(GivenUp { oldest, redo, .. }) = given_up.filter(|_| self.redo_stack.is_empty()) else { return };
        if let Some(oldest) = oldest.0 {
            self.undo_stack.push_front(oldest);
        }
        if let Some(target) = oldest.1 {
            self.undo_targets.push_front(target);
        }
        (self.redo_stack, self.redo_targets) = redo;
    }

    /// Bring every frame's cells, and what is placed on the arrows, up to date (see
    /// [`Molecule::refresh_layouts`] for `fresh`) and lay them out.
    pub(super) fn lay_out(&mut self, fresh: &HashSet<u32>) {
        let mut ruler = Ruler::new(&self.config.style);
        let mol = &mut self.molecule;
        mol.refresh_on_arrows();
        mol.place_on_arrows(&mut |mol| ruler.measure(mol));
        let extents = ruler.measure_laid_out(mol, fresh);
        mol.refresh_layouts(fresh, &extents);
        let ink = &mut self.ink;
        let boxes = mol.arrange_layouts(&extents, |mol, cells| ink.centroids(&mut ruler, mol, cells));
        ink.keep_those_of(mol);
        self.settle();
        self.keep_boxes(boxes);
    }

    /// Take the drawing as it is as laid out.
    pub(super) fn settle(&mut self) {
        self.see_compounds();
        self.settled =
            self.lays_out().then(|| Settled { molecule: self.molecule.clone(), edits: self.edits, boxes: None });
    }

    fn keep_boxes(&mut self, boxes: Vec<Vec<Option<CellBox>>>) {
        if let Some(settled) = &mut self.settled {
            let frames = settled.molecule.layouts.iter().zip(boxes);
            settled.boxes = Some(frames.map(|(f, cells)| FrameBoxes { id: f.id, pos: f.pos, cells }).collect());
        }
    }

    /// Have the boxes of the frames as they are, for their borders.
    fn measure_settled(&mut self) {
        if self.settled.as_ref().is_none_or(|s| s.boxes.is_some()) {
            return;
        }
        let mol = &self.molecule;
        let extents = Ruler::new(&self.config.style).measure_laid_out(mol, &HashSet::new());
        let boxes = mol.layouts.iter().map(|f| mol.cell_boxes(f, &extents)).collect();
        self.keep_boxes(boxes);
    }

    // --- What a host does with them ---

    /// Whether the selection has something [`add_layout`](Self::add_layout) can put in a frame.
    pub fn can_add_layout(&self) -> bool {
        !self.selected_atoms.is_empty()
            || !self.selected_bonds.is_empty()
            || self.molecule.objects.iter().any(|o| {
                self.selected_objects.contains(&o.id()) && (o.as_bracket().is_some() || self.molecule.stands_alone(o))
            })
    }

    /// Put the structures the selection touches, each with the captions under it, and the selected
    /// texts, arrows and tables in a new frame of `kind`, laid out in their present order, and
    /// select it. One undo step. The frame's id, or `None` when nothing is selected that can be in
    /// one.
    pub fn add_layout(&mut self, kind: LayoutKind) -> Option<u32> {
        if !self.can_add_layout() {
            return None;
        }
        self.cancel_cleanup();
        let mut atoms: HashSet<u32> = self.selection_atom_ids().into_iter().collect();
        let brackets = self.molecule.brackets().filter(|b| self.selected_objects.contains(&b.id));
        atoms.extend(brackets.flat_map(|b| b.atoms.iter().copied()));
        let extents = Ruler::new(&self.config.style).measure(&self.molecule);
        let before = self.molecule.clone();
        // A structure drawn over an arrow is no neighbour of it.
        let arrows = self.molecule.objects.iter().filter(|o| self.selected_objects.contains(&o.id()));
        let arrows: Vec<(u32, PageArrow)> = arrows.filter_map(|o| Some((o.id(), straight(o)?))).collect();
        let gap = self.gap_here();
        for (arrow, shaft) in arrows {
            for (side, what) in self.molecule.lying_on(&shaft, &extents) {
                self.molecule.put_on_arrow(arrow, side, gap, usize::MAX, vec![what]);
            }
        }
        let Some(id) = self.molecule.add_layout_of(kind, &atoms, &self.selected_objects, &extents) else {
            self.molecule = before;
            return None;
        };
        self.lay_out(&HashSet::new());
        self.record_layout_step(before);
        self.select_layout(id);
        Some(id)
    }

    /// Change frame `id` by `change` (its kind, alignment, spacing, …) and lay it out. A grid given
    /// another number of columns is wrapped anew ([`LayoutFrame::wrap_anew`]). One undo
    /// step; false when there is no such frame or nothing changed.
    pub fn edit_layout(&mut self, id: u32, change: impl FnOnce(&mut LayoutFrame)) -> bool {
        let before = self.molecule.clone();
        let Some(frame) = self.molecule.layout_by_id_mut(id) else { return false };
        change(frame);
        frame.id = id;
        if let Some(before) = before.layout_by_id(id) {
            frame.wrap_anew(before);
        }
        if self.molecule == before {
            return false;
        }
        self.cancel_cleanup();
        self.lay_out(&HashSet::new());
        if self.molecule == before {
            return false;
        }
        self.record_layout_step(before);
        true
    }

    /// Release frame `id`: it goes, and what it laid out stays where it is. One undo step; false
    /// when there is no such frame.
    pub fn remove_layout(&mut self, id: u32) -> bool {
        if self.molecule.layout_by_id(id).is_none() {
            return false;
        }
        self.push_undo();
        self.molecule.layouts.retain(|f| f.id != id);
        if self.layout_selection == Some(id) {
            self.layout_selection = None;
        }
        true
    }

    /// The frame that is selected: made or clicked last, with nothing else selected since.
    pub fn selected_layout(&self) -> Option<&LayoutFrame> {
        let nothing_else =
            self.selected_atoms.is_empty() && self.selected_bonds.is_empty() && self.selected_objects.is_empty();
        self.layout_selection.filter(|_| nothing_else).and_then(|id| self.molecule.layout_by_id(id))
    }

    /// Select frame `id` and nothing else. False when there is no such frame.
    pub fn select_layout(&mut self, id: u32) -> bool {
        if self.molecule.layout_by_id(id).is_none() {
            return false;
        }
        self.selected_atoms.clear();
        self.selected_bonds.clear();
        self.selected_objects.clear();
        self.layout_selection = Some(id);
        true
    }

    /// The frame whose border was clicked since this was last asked, for a host that then shows
    /// its settings.
    pub fn take_clicked_layout(&mut self) -> Option<u32> {
        self.layout_clicked.take()
    }

    /// Record `before`, the drawing before a change to its frames that has laid them out, as an
    /// undo step.
    pub(super) fn record_layout_step(&mut self, before: Molecule) {
        let after = std::mem::replace(&mut self.molecule, before);
        self.push_undo();
        self.molecule = after;
        if let Some(settled) = &mut self.settled {
            settled.edits = self.edits;
        }
    }

    // --- On the canvas ---

    /// The border of frame `id` on screen, as it is drawn.
    pub fn layout_rect(&self, id: u32, center: egui::Pos2) -> Option<egui::Rect> {
        let boxes = self.settled.as_ref()?.boxes.as_ref()?.iter().find(|b| b.id == id)?;
        let now = self.molecule.layout_by_id(id)?.pos;
        let all = boxes.cells.iter().flatten().map(|c| c.outer).reduce(Bounds::union)?;
        // Being dragged, the frame is no longer where it was measured.
        let all = all.translate([now[0] - boxes.pos[0], now[1] - boxes.pos[1]]);
        let view = self.view(center);
        let rect = egui::Rect::from_two_pos(view.mol_to_screen(all.min), view.mol_to_screen(all.max));
        Some(rect.expand((BORDER_ROOM * SCALE_FACTOR * self.zoom).max(BORDER_ROOM_PX)))
    }

    /// The frame whose border is under screen point `at`, when nothing drawn is: that is taken
    /// first. For a host with drawing tools of its own.
    pub fn layout_border_at(&self, at: egui::Pos2, center: egui::Pos2) -> Option<u32> {
        if self.molecule.layouts.is_empty() {
            return None;
        }
        let on = |f: &&LayoutFrame| {
            self.layout_rect(f.id, center)
                .is_some_and(|r| r.expand(BORDER_HIT_PX).contains(at) && !r.shrink(BORDER_HIT_PX).contains(at))
        };
        let id = self.molecule.layouts.iter().rev().find(on)?.id;
        let free = self.hit_at(at, center) == tools::Hit::Empty
            && interact::arrow_end_at(self, at, center).is_none()
            && interact::curly_handle_at(self, at, center).is_none();
        free.then_some(id)
    }

    /// Move frame `id` with all it lays out by `d` (molecule units).
    pub(crate) fn move_layout(&mut self, id: u32, d: [f32; 2]) {
        let Some(frame) = self.molecule.layout_by_id_mut(id) else { return };
        frame.pos = [frame.pos[0] + d[0], frame.pos[1] + d[1]];
        for cell in frame.cells.clone() {
            self.molecule.translate_cell(&cell, d);
        }
    }

    /// Where what is being dragged would go in a frame, to be shown on the canvas.
    pub(crate) fn layout_drop_mark(&self) -> Option<DropMark> {
        match self.cell_drag()?.drop.as_ref()? {
            Drop::Place { line, .. } | Drop::Caption { line, .. } => line.map(DropMark::Line),
            Drop::Grid { mark, .. } => Some(*mark),
            Drop::OnArrow(drop) => Some(DropMark::Slot(drop.room)),
            Drop::Back { .. } => None,
        }
    }
}

/// Where what is dragged goes when it is let go.
#[derive(Debug, Clone, PartialEq)]
enum Drop {
    /// In the row or column `frame`, at `index` among the cells that stay in it.
    Place { frame: u32, index: usize, line: Option<[[f32; 2]; 2]> },
    /// In the grid `frame`.
    Grid { frame: u32, place: GridPlace, mark: DropMark },
    /// Hardly moved from their slots of the grid `frame`: back where they were.
    Back { frame: u32 },
    /// Under the structure that has `atom`, as its caption.
    Caption { atom: u32, line: Option<[[f32; 2]; 2]> },
    /// Over or under an arrow.
    OnArrow(ArrowDrop),
}

/// What a drag does to the frames, and to what is placed on arrows, beside moving things: worked out
/// when it starts, for a drag of atoms or page objects in a drawing with a frame or an arrow.
#[derive(Debug, Clone)]
pub(crate) struct CellDrag {
    /// What is moved whole and goes in or out of frames, a cell each, with its box when the drag
    /// began.
    units: Vec<(LayoutCell, Bounds)>,
    /// What moves with it without being part of the drag: the rest of its cells, and the
    /// hydrogens folded into its labels.
    riders: LayoutCell,
    /// The captions of the units that are in no frame, by the unit's number: they come along only
    /// if it is put in one.
    behind: Vec<(usize, u32)>,
    /// The frames all of which is dragged.
    carried: HashSet<u32>,
    /// How far it has been dragged.
    moved: [f32; 2],
    /// The boxes on the page when it began.
    extents: Extents,
    drop: Option<Drop>,
}

impl CellDrag {
    /// The part in the frames and on the arrows of the drag `gesture`, which is about to start; `None`
    /// when it has none.
    pub(crate) fn start(editor: &ChemStructEditor, gesture: &tools::Gesture, center: egui::Pos2) -> Option<Self> {
        use interact::ObjectDrag;
        use tools::Gesture;
        let mol = &editor.molecule;
        if mol.layouts.is_empty() && !mol.objects.iter().any(|o| straight(o).is_some()) {
            return None;
        }
        let selection = || (editor.selected_atoms.clone(), editor.selected_objects.clone());
        let (mut atoms, objects) = match gesture {
            Gesture::MoveAtom { atom } if !editor.selected_atoms.contains(atom) => ([*atom].into(), HashSet::new()),
            Gesture::Object(ObjectDrag::Move { id, with_selection: false }) => (HashSet::new(), [*id].into()),
            Gesture::MoveAtom { .. }
            | Gesture::MoveSelection
            | Gesture::Object(ObjectDrag::Move { with_selection: true, .. }) => selection(),
            _ => return None,
        };
        // A bracket is moved by its atoms.
        atoms.extend(mol.brackets().filter(|b| objects.contains(&b.id)).flat_map(|b| b.atoms.iter().copied()));

        // The boxes on the page: of the structures by the labels painted last, of the texts by
        // where they were.
        let view = editor.view(center);
        let to_mol = |r: &egui::Rect| Bounds::new(view.screen_to_mol(r.min), view.screen_to_mol(r.max));
        let extents = Extents {
            atoms: editor.last_label_rects.iter().map(|(&id, r)| (id, to_mol(r))).collect(),
            objects: editor.last_object_rects.iter().map(|(&id, r)| (id, to_mol(r))).collect(),
        };
        let mut drag = CellDrag {
            units: Vec::new(),
            riders: LayoutCell::default(),
            behind: Vec::new(),
            carried: HashSet::new(),
            moved: [0.0; 2],
            extents: Extents::default(),
            drop: None,
        };
        let whole = |ids: &[u32]| mol.drawn_atoms(ids).all(|a| atoms.contains(&a.id));

        // What is on an arrow goes along with it, and is off it when dragged away by itself.
        let mut held: HashSet<u32> = HashSet::new();
        for on in &mol.on_arrows {
            let along = objects.contains(&on.arrow);
            let is_dragged = |what: &LayoutCell| {
                if what.atoms.is_empty() {
                    what.objects.iter().any(|o| objects.contains(o))
                } else {
                    whole(&what.atoms)
                }
            };
            // A structure cut in two is dragged off by halves.
            let mut pieces = mol.pieces(&on.what, &extents);
            if pieces.iter().all(is_dragged) {
                pieces = vec![on.what.clone()];
            }
            for what in pieces {
                let dragged = is_dragged(&what);
                if along || dragged {
                    drag.riders.atoms.extend(what.atoms.iter().filter(|a| !atoms.contains(a)));
                    drag.riders.objects.extend(what.objects.iter().filter(|o| !objects.contains(o)));
                }
                // A caption dragged without its structure is no unit: it goes back (`captions_back`).
                held.extend(what.atoms.iter().chain(&what.objects));
                if dragged && !along {
                    let body = mol.cell_box(&what, &extents).body;
                    drag.units.push((what, body));
                }
            }
        }

        // The cells dragged whole: by their structure, an arrow (its texts come along), or all
        // the texts there are.
        for frame in &mol.layouts {
            let dragged: Vec<bool> = frame
                .cells
                .iter()
                .map(|cell| {
                    let is_arrow = |o: &u32| mol.object_by_id(*o).is_some_and(|o| o.as_arrow().is_some());
                    if cell.is_empty() {
                        false
                    } else if !cell.atoms.is_empty() {
                        whole(&cell.atoms)
                    } else if cell.objects.iter().any(is_arrow) {
                        cell.objects.iter().filter(|o| is_arrow(o)).all(|o| objects.contains(o))
                    } else {
                        cell.objects.iter().all(|o| objects.contains(o))
                    }
                })
                .collect();
            // All of a frame moves the frame; a frame's only cell can be taken out of it.
            let cells = frame.cells.iter().filter(|c| !c.is_empty()).count();
            let carried = cells > 1 && dragged.iter().filter(|d| **d).count() == cells;
            if carried {
                drag.carried.insert(frame.id);
            }
            for (cell, _) in frame.cells.iter().zip(dragged).filter(|(_, d)| *d) {
                drag.riders.atoms.extend(cell.atoms.iter().filter(|a| !atoms.contains(a)));
                drag.riders.objects.extend(cell.objects.iter().filter(|o| !objects.contains(o)));
                held.extend(cell.atoms.iter().chain(&cell.objects));
                if !carried {
                    drag.units.push((cell.clone(), mol.cell_box(cell, &extents).body));
                }
            }
        }

        // What is in no frame: whole structures with their captions, then the objects.
        let in_frames: HashSet<u32> =
            mol.layouts.iter().flat_map(|f| &f.cells).flat_map(|c| c.atoms.iter().chain(&c.objects)).copied().collect();
        let texts = || mol.objects.iter().filter(|o| o.as_text().is_some()).map(PageObject::id);
        let box_of = |id: u32| {
            let own = LayoutCell { atoms: Vec::new(), objects: vec![id] };
            mol.cell_box(&own, &extents).outer
        };
        for structure in mol.structures() {
            if structure.iter().any(|a| in_frames.contains(a) || held.contains(a)) || !whole(&structure) {
                continue;
            }
            drag.riders.atoms.extend(structure.iter().filter(|a| !atoms.contains(a)));
            let mut cell = LayoutCell { atoms: structure, objects: Vec::new() };
            let body = mol.cell_box(&cell, &extents).body;
            for id in texts().filter(|id| !in_frames.contains(id) && !held.contains(id)).collect::<Vec<_>>() {
                if !is_caption(&body, &box_of(id)) {
                } else if objects.contains(&id) {
                    held.insert(id);
                    cell.objects.push(id);
                } else {
                    drag.behind.push((drag.units.len(), id));
                }
            }
            drag.units.push((cell, body));
        }
        for arrow in mol.objects.iter().filter_map(PageObject::as_arrow) {
            if held.contains(&arrow.id) || !objects.contains(&arrow.id) {
                continue;
            }
            let mut cell = LayoutCell { atoms: Vec::new(), objects: vec![arrow.id] };
            let on: Vec<u32> = texts()
                .filter(|id| objects.contains(id) && !held.contains(id) && riding_on(arrow, &box_of(*id)).is_some())
                .collect();
            held.insert(arrow.id);
            held.extend(&on);
            cell.objects.extend(on);
            drag.units.push((cell, box_of(arrow.id)));
        }
        for o in mol.objects.iter().filter(|o| objects.contains(&o.id()) && mol.stands_alone(o)) {
            if !held.contains(&o.id()) {
                drag.units.push((LayoutCell { atoms: Vec::new(), objects: vec![o.id()] }, box_of(o.id())));
            }
        }
        drag.extents = extents;
        (!drag.units.is_empty() || !drag.riders.is_empty()).then_some(drag)
    }

    /// Go on: the drag has moved its own things by `delta`, and the pointer is at `pointer`.
    pub(crate) fn drag_on(
        &mut self,
        editor: &mut ChemStructEditor,
        delta: [f32; 2],
        pointer: egui::Pos2,
        center: egui::Pos2,
    ) {
        editor.molecule.translate_cell(&self.riders, delta);
        self.moved = [self.moved[0] + delta[0], self.moved[1] + delta[1]];
        self.drop = self.find_drop(editor, pointer, center);
    }

    /// Whether `cell` is one of what is dragged.
    fn has(&self, cell: &LayoutCell) -> bool {
        self.units.iter().any(|(unit, _)| unit == cell)
    }

    fn find_drop(&self, editor: &ChemStructEditor, pointer: egui::Pos2, center: egui::Pos2) -> Option<Drop> {
        let mol = &editor.molecule;
        let at = self.units.iter().map(|(_, b)| *b).reduce(Bounds::union)?.translate(self.moved);
        let last = match &self.drop {
            Some(Drop::OnArrow(last)) => Some(last),
            _ => None,
        };
        let units: Vec<_> = self.units.iter().map(|(unit, b)| (unit.clone(), b.translate(self.moved))).collect();
        if let Some(drop) = ArrowDrop::find(editor, &units, &self.extents, last) {
            return Some(Drop::OnArrow(drop));
        }
        let boxes = editor.settled.as_ref()?.boxes.as_ref()?;
        let frames = || mol.layouts.iter().filter_map(|f| Some((f, boxes.iter().find(|b| b.id == f.id)?)));
        if let [(unit, _)] = &self.units[..]
            && let ([], [id]) = (&unit.atoms[..], &unit.objects[..])
            && mol.object_by_id(*id).is_some_and(|o| o.as_text().is_some())
        {
            let bodies = frames()
                .flat_map(|(f, b)| f.cells.iter().zip(&b.cells))
                .filter_map(|(cell, b)| Some((*cell.atoms.first()?, b.as_ref()?.body)))
                .map(|(atom, body)| ((atom, body), body));
            if let Some((atom, body)) = Molecule::captioned(&at, bodies) {
                let y = body.max[1] + 0.1;
                return Some(Drop::Caption { atom, line: Some([[body.min[0], y], [body.max[0], y]]) });
            }
        }
        // Over a frame with its middle or the pointer: a structure is held anywhere.
        let middle = editor.mol_to_screen(at.center(), center);
        // The ends of a grid's lines, and the lines before and after its own, are beside it: the
        // pointer may be a little outside.
        let beside = |f: &LayoutFrame| match f.kind {
            LayoutKind::Grid => GRID_REACH * SCALE_FACTOR * editor.zoom,
            LayoutKind::Row | LayoutKind::Column => 0.0,
        };
        let points_at =
            |f: &LayoutFrame| editor.layout_rect(f.id, center).is_some_and(|r| r.expand(beside(f)).contains(pointer));
        let over = |f: &LayoutFrame| {
            editor.layout_rect(f.id, center).is_some_and(|r| r.contains(middle) || r.contains(pointer))
        };
        // One it is in goes before one it is only beside.
        let not_carried = |f: &LayoutFrame| !self.carried.contains(&f.id);
        let (frame, boxes) = frames()
            .rfind(|(f, _)| not_carried(f) && over(f))
            .or_else(|| frames().rfind(|(f, _)| not_carried(f) && points_at(f)))?;
        if frame.kind == LayoutKind::Grid {
            let point = if points_at(frame) { editor.screen_to_mol(pointer, center) } else { at.center() };
            // Where the grid is drawn; it was measured there too, unless it is moved.
            let slots: Vec<Option<Bounds>> = boxes.cells.iter().map(|b| b.map(|b| b.outer)).collect();
            let dragged = |k: usize| self.has(&frame.cells[k]);
            // Held by its edge, a structure moved a little has the pointer in the next room.
            let hardly = |axis: usize| {
                let least = self.units.iter().map(|(_, b)| b.max[axis] - b.min[axis]).fold(f32::INFINITY, f32::min);
                self.moved[axis].abs() < (least * 0.25).clamp(HARDLY_LEAST, HARDLY_MOST)
            };
            let from_here = (0..frame.cells.len()).filter(|&k| dragged(k)).count() == self.units.len();
            if from_here && hardly(0) && hardly(1) {
                return Some(Drop::Back { frame: frame.id });
            }
            let (place, mark) = frame.grid_place(&slots, dragged, point)?;
            return Some(Drop::Grid { frame: frame.id, place, mark });
        }
        let staying: Vec<(usize, Bounds)> = frame
            .cells
            .iter()
            .zip(&boxes.cells)
            .enumerate()
            .filter(|(_, (cell, _))| !self.has(cell))
            .filter_map(|(k, (_, b))| Some((k, b.as_ref()?.outer)))
            .collect();
        let (index, line) = drop_place(frame, &staying, at.center());
        Some(Drop::Place { frame: frame.id, index, line })
    }

    /// The button was let go: what was dragged leaves the frames it was in, and goes where
    /// [`find_drop`](Self::find_drop) last said. The frames are laid out after this.
    pub(crate) fn finish(mut self, editor: &mut ChemStructEditor) {
        if self.units.is_empty() {
            return;
        }
        let gap = editor.gap_here();
        let mol = &mut editor.molecule;
        let drop = self.drop.take();
        // A grid takes in what leaves one of its slots knowing which.
        let grid = match drop {
            Some(Drop::Grid { frame, .. } | Drop::Back { frame }) => Some(frame),
            _ => None,
        };
        let atoms: HashSet<u32> = self.units.iter().flat_map(|(unit, _)| unit.atoms.iter().copied()).collect();
        let objects: HashSet<u32> = self.units.iter().flat_map(|(unit, _)| unit.objects.iter().copied()).collect();
        let leave = |cell: &mut LayoutCell| {
            cell.atoms.retain(|a| !atoms.contains(a));
            cell.objects.retain(|o| !objects.contains(o));
        };
        mol.layouts.iter_mut().filter(|f| Some(f.id) != grid).for_each(|f| f.change_cells(leave));
        mol.take_off_arrows(&atoms, &objects);
        if let Some(Drop::OnArrow(ArrowDrop { arrow, side, .. })) = &drop {
            self.bring_captions(mol);
            if let Some(shaft) = mol.object_by_id(*arrow).and_then(straight) {
                let n = out(&shaft, *side);
                self.units.sort_by(|a, b| off(&shaft, n, a.1.center()).total_cmp(&off(&shaft, n, b.1.center())));
            }
        }
        if let Some(Drop::Place { frame, .. } | Drop::Grid { frame, .. }) = drop {
            self.bring_captions(mol);
            let along = mol.layout_by_id(frame).map_or(0, LayoutFrame::along);
            self.units.sort_by(|a, b| a.1.center()[along].total_cmp(&b.1.center()[along]));
        }
        match drop {
            Some(Drop::Grid { frame, place, .. }) => {
                if let Some(frame) = mol.layout_by_id_mut(frame) {
                    frame.move_to(place, self.units.into_iter().map(|(cell, _)| cell).collect(), leave);
                }
            }
            Some(Drop::Place { frame, index, .. }) => {
                if let Some(frame) = mol.layout_by_id_mut(frame) {
                    let index = index.min(frame.cells.len());
                    frame.cells.splice(index..index, self.units.into_iter().map(|(cell, _)| cell));
                }
            }
            Some(Drop::Caption { atom, .. }) => {
                let cells = mol.layouts.iter_mut().flat_map(|f| &mut f.cells);
                if let Some(cell) = cells.into_iter().find(|c| c.atoms.contains(&atom)) {
                    cell.objects.extend(self.units.into_iter().flat_map(|(unit, _)| unit.objects));
                }
            }
            Some(Drop::OnArrow(ArrowDrop { arrow, side, at, .. })) => {
                let what = self.units.into_iter().map(|(cell, _)| cell).collect();
                mol.put_on_arrow(arrow, side, gap, at, what);
                editor.unplaced = true;
            }
            Some(Drop::Back { .. }) | None => {}
        }
        editor.molecule.layouts.retain(|f| !f.cells.is_empty());
    }

    /// Have the captions of what is put somewhere come along, as part of it.
    fn bring_captions(&mut self, mol: &mut Molecule) {
        for (unit, text) in std::mem::take(&mut self.behind) {
            if let Some(o) = mol.object_by_id_mut(text) {
                o.translate(self.moved);
            }
            self.units[unit].0.objects.push(text);
        }
    }
}

#[cfg(test)]
mod tests;
