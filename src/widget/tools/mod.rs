//! What the canvas does with the pointer and the keyboard: one default behaviour shared by every
//! tool, and the gestures each tool does its own way.
//!
//! A tool is a [`ToolBehavior`]; each method defaults to [`default`] (what the Select tool does),
//! so a tool writes only what it does differently and can still call `default::on_click(...)`.
//!
//! | input | default | overridden by |
//! |---|---|---|
//! | click | toggle what is under the pointer in the selection; on empty canvas, clear it | Bond, Eraser, Arrow, Text, Curly arrow, Shape |
//! | double-click | an atom or bond: select its molecule; a text or table cell: edit it; a curve or a TLC plate: a knot or a spot more, or (on one) less | Bond, Eraser, Arrow, Shape |
//! | double-click on empty canvas | fit the drawing to the view, as Ctrl+0 | tools that [draw there](ToolBehavior::draws_on_empty_click) |
//! | drag | from an atom, object, arrow end, curly handle or shape handle: move it; from empty canvas: lasso | Bond, Arrow, Curly arrow, Shape, 3D rotate |
//! | Shift+drag | with a selection: move it, unless pressed on what Shift steers (rotation handle, selected arrow end, curly or shape handle); else as a drag | tools that [use Shift](ToolBehavior::uses_shift_in_drags) |
//! | keys | drawing shortcuts, Delete, arrows; Escape aborts a drag, else clears the selection | — |
//!
//! Not overridable by tools: a layout frame's border, where nothing drawn is under the pointer (a
//! click selects the frame, a drag moves it); the selection's knobs (the curved arrow turns it, the round one
//! moves it as Shift+drag does) and flip button, Alt+drag rotation, Ctrl+drag
//! (⌘+drag) rectangle selection, middle/right-button pan and wheel zoom. A right-button drag pans
//! only past egui's drag threshold, so a right click stays a click (the host's context menu).
//! A drag's modifiers are read at its start, in this order: rotation arrow or Alt (with atoms
//! selected), the round knob, Ctrl, Shift, and only then the tool.
//!
//! Undo steps are taken here, not by the tools: each click, each key and each whole drag is one
//! step if it changed the drawing.
//!
//! [`dispatch`] gets two switches from [`ChemStructEditor::show`]:
//! - `pointer`: off while one of the editor's own boxes is open (a click outside closes it and
//!   is spent doing so) and during a cleanup. A host's text field does *not* stop the pointer.
//! - `keys`: off while any text field has the keyboard, in the frame one of the editor's boxes
//!   closes in (its Enter or Escape is spent closing it), and during a cleanup.

mod arrow;
mod bond;
mod curly;
pub(crate) mod default;
mod eraser;
pub(crate) mod rotate3d;
mod shape;
mod text;

use std::collections::HashSet;

use super::interact::{self, ObjectDrag, PrimaryDrag, RotateDrag};
use super::layout::CellDrag;
use super::{ChemStructEditor, KeyboardTarget, Tool};
use crate::input::{self, Held, InputMap};
use crate::molecule::Molecule;

/// What is under a point of the canvas, in the order the pointer takes them: an atom beats a
/// page object, and a page object a bond.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Hit {
    Atom(u32),
    Object(u32),
    Bond(u32),
    Empty,
}

impl ChemStructEditor {
    /// What is under screen point `at`.
    pub(crate) fn hit_at(&self, at: egui::Pos2, center: egui::Pos2) -> Hit {
        if let Some(id) = self.hit_test_atom(at, center) {
            Hit::Atom(id)
        } else if let Some(id) = self.hit_test_object(at, center) {
            Hit::Object(id)
        } else if let Some(id) = self.hit_test_bond(at, center) {
            Hit::Bond(id)
        } else {
            Hit::Empty
        }
    }
}

/// What a frame's handlers are given besides the editor.
pub(crate) struct Cx<'a> {
    pub response: &'a egui::Response,
    pub ui: &'a egui::Ui,
    pub center: egui::Pos2,
    pub map: &'a dyn InputMap,
}

impl Cx<'_> {
    /// What the modifiers held at the end of the frame make of a click or a drag.
    pub fn held(&self) -> Held {
        input::held(self.map, self.ui)
    }
}

/// A key pressed this frame (see [`interact::pressed_keys`]).
pub(crate) use interact::PressedKey;

/// Whether the keys after this one are still the tools' to read.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum KeyFlow {
    Continue,
    /// The rest of the frame's keys have been handed on (the backtick that opens the label box
    /// does this: what follows it is the label's text).
    Stop,
}

/// A tool: the default behaviour, with what it does differently.
pub(crate) trait ToolBehavior: Sync {
    fn on_click(&self, editor: &mut ChemStructEditor, cx: &Cx, at: egui::Pos2, hit: Hit) {
        default::on_click(editor, cx, at, hit)
    }

    /// The second click of a double-click. The first one was an [`on_click`](Self::on_click).
    fn on_double_click(&self, editor: &mut ChemStructEditor, cx: &Cx, at: egui::Pos2, hit: Hit) {
        default::on_double_click(editor, cx, at, hit)
    }

    /// A primary drag begins, pressed at `origin` on `hit`; `at` is where the pointer is now
    /// (past egui's drag threshold, maybe well past). The gesture it starts, if any.
    fn on_drag_start(
        &self,
        editor: &mut ChemStructEditor,
        cx: &Cx,
        origin: egui::Pos2,
        at: egui::Pos2,
        hit: Hit,
    ) -> Option<Gesture> {
        default::on_drag_start(editor, cx, origin, at, hit)
    }

    /// Whether a click on empty canvas draws something with this tool (an atom, an arrow, a
    /// text). A double-click there is then two such clicks; with any other tool it fits the whole
    /// drawing to the view, as Ctrl+0 does.
    fn draws_on_empty_click(&self) -> bool {
        false
    }

    /// Whether Shift during a drag is the tool's own (the Arrow tool's free direction, the Curly
    /// arrow tool's head between two atoms). If not, a Shift+drag with something selected moves
    /// the selection, whatever it starts on.
    fn uses_shift_in_drags(&self) -> bool {
        false
    }

    /// A key pressed on the canvas. The hover is set to where the pointer was at that press.
    fn on_key(&self, editor: &mut ChemStructEditor, cx: &Cx, key: &PressedKey) -> KeyFlow {
        default::on_key(editor, cx, key)
    }
}

impl Tool {
    pub(crate) fn behavior(&self) -> &'static dyn ToolBehavior {
        match self {
            Tool::Select => &default::Select,
            Tool::Bond => &bond::Bond,
            Tool::Eraser => &eraser::Eraser,
            Tool::Arrow(_) => &arrow::Arrow,
            Tool::Text => &text::Text,
            Tool::Shape(_) => &shape::Shape,
            Tool::CurlyArrow(_) => &curly::Curly,
            Tool::Rotate3D => &rotate3d::Rotate3D,
        }
    }
}

// --- Gestures: the drags in progress ---

/// A primary-button drag in progress. Which one starts is the tool's choice
/// ([`ToolBehavior::on_drag_start`]); how it goes on and ends is the gesture's own, whatever the
/// tool.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Gesture {
    /// Drawing a bond from atom `from` to the pointer at `end` (screen).
    DrawBond { from: u32, end: egui::Pos2 },
    /// A rubber-band selection along `path` (screen), from the press.
    Lasso { path: Vec<egui::Pos2> },
    /// A selection rectangle from the press at `from` to the pointer at `to` (screen), dragged
    /// with Ctrl (⌘ on macOS) held: what it takes in is added to the selection.
    Band { from: egui::Pos2, to: egui::Pos2 },
    /// Erasing what the pointer passes over, now at `at` (screen).
    Erase { at: egui::Pos2 },
    /// Moving atom `atom`, with the whole selection when it is part of it.
    MoveAtom { atom: u32 },
    /// Moving the whole selection, from wherever the drag started (a Shift+drag), or by its round knob.
    MoveSelection,
    /// Moving page objects, or an arrow's end, or drawing a new arrow.
    Object(ObjectDrag),
    /// Turning the selection about its centroid.
    Rotate(RotateDrag),
    /// Turning a structure in space (the 3D rotation tool).
    Rotate3D(rotate3d::Rotate3DDrag),
    /// Moving layout frame `id` by its border, with all it lays out.
    MoveLayout { id: u32 },
}

impl Gesture {
    /// Whether the drawing changes while the drag goes on (rather than when it ends).
    fn moves(&self) -> bool {
        matches!(
            self,
            Gesture::Erase { .. }
                | Gesture::MoveAtom { .. }
                | Gesture::MoveSelection
                | Gesture::Rotate(_)
                | Gesture::Rotate3D(_)
                | Gesture::MoveLayout { .. }
                | Gesture::Object(
                    ObjectDrag::Move { .. }
                        | ObjectDrag::ArrowEnd { .. }
                        | ObjectDrag::CurlyPoint { .. }
                        | ObjectDrag::CurlyRepoint { .. }
                        | ObjectDrag::ShapeHandle { .. }
                )
        )
    }
}

/// The gesture in progress, with the tool it belongs to and the drawing as it was when it began
/// (what undo goes back to, and what an aborted move is put back to).
#[derive(Debug, Clone)]
pub(crate) struct ActiveGesture {
    pub(crate) gesture: Gesture,
    tool: Tool,
    before: Molecule,
    /// What was selected then: the eraser takes what it erases out of the selection.
    selected: [HashSet<u32>; 3],
    target: KeyboardTarget,
    /// What the drag does in the layout frames, for one that moves things in or into them.
    cells: Option<CellDrag>,
}

impl ChemStructEditor {
    pub(crate) fn gesture(&self) -> Option<&Gesture> {
        self.gesture.as_ref().map(|g| &g.gesture)
    }

    fn gesture_mut(&mut self) -> Option<&mut Gesture> {
        self.gesture.as_mut().map(|g| &mut g.gesture)
    }

    /// The path of the rubber band being drawn (empty when there is none).
    pub(crate) fn lasso_path(&self) -> &[egui::Pos2] {
        match self.gesture() {
            Some(Gesture::Lasso { path }) => path,
            _ => &[],
        }
    }

    /// The selection rectangle being dragged (screen), if one is.
    pub(crate) fn band_rect(&self) -> Option<egui::Rect> {
        match self.gesture() {
            Some(Gesture::Band { from, to }) => Some(egui::Rect::from_two_pos(*from, *to)),
            _ => None,
        }
    }

    /// The bond being drawn: the atom it starts at and where the pointer is (screen).
    pub(crate) fn bond_preview(&self) -> Option<(u32, egui::Pos2)> {
        match self.gesture() {
            Some(Gesture::DrawBond { from, end }) => Some((*from, *end)),
            _ => None,
        }
    }

    pub(crate) fn rotate_drag(&self) -> Option<&RotateDrag> {
        match self.gesture() {
            Some(Gesture::Rotate(rot)) => Some(rot),
            _ => None,
        }
    }

    pub(crate) fn object_drag(&self) -> Option<&ObjectDrag> {
        match self.gesture() {
            Some(Gesture::Object(drag)) => Some(drag),
            _ => None,
        }
    }

    pub(crate) fn cell_drag(&self) -> Option<&CellDrag> {
        self.gesture.as_ref()?.cells.as_ref()
    }

    /// Give up the gesture in progress, putting back what it moved: what Escape does to a drag,
    /// and what switching tools does. Returns whether the drawing changed (back).
    pub(crate) fn abort_gesture(&mut self) -> bool {
        match self.gesture.take() {
            Some(active) if active.gesture.moves() && self.molecule != active.before => {
                self.molecule = active.before;
                [self.selected_atoms, self.selected_bonds, self.selected_objects] = active.selected;
                true
            }
            _ => false,
        }
    }

    /// Switch to `tool`. What was in progress with the old one ends: a drag is given up, and the
    /// keyboard's bond target, ring repeat and hold on what it last drew are dropped. Hosts should switch tools with this;
    /// a `tool` written directly still has its old drag given up on the next frame.
    pub fn set_tool(&mut self, tool: Tool) {
        if self.tool == tool {
            return;
        }
        let _ = self.abort_gesture();
        self.hotspot_bond = None;
        self.ring_repeat = None;
        self.onward = None;
        self.tool = tool;
    }
}

// --- The frame ---

/// Do one change as one undo step: run `change`, and if the drawing changed, record what it was
/// (aimed where the keyboard was aiming). A change that pushed its own step is not recorded
/// twice. Returns what `change` returned, and whether the drawing changed.
pub(crate) fn as_one_step<R>(
    editor: &mut ChemStructEditor,
    change: impl FnOnce(&mut ChemStructEditor) -> R,
) -> (R, bool) {
    let before = (editor.molecule.clone(), editor.keyboard_target());
    let result = change(editor);
    let changed = editor.molecule != before.0;
    if changed {
        record_step(editor, before.0, before.1);
    }
    (result, changed)
}

/// Record `molecule`, the drawing before a change already made, as an undo step.
fn record_step(editor: &mut ChemStructEditor, molecule: Molecule, target: KeyboardTarget) {
    let after = std::mem::replace(&mut editor.molecule, molecule);
    editor.push_undo_aimed_at(target);
    editor.molecule = after;
}

/// Handle this frame's canvas input with the current tool. Returns whether the drawing changed.
pub(crate) fn dispatch(
    editor: &mut ChemStructEditor,
    response: &egui::Response,
    center: egui::Pos2,
    ui: &egui::Ui,
    map: &dyn InputMap,
    pointer: bool,
    keys: bool,
) -> bool {
    let cx = Cx { response, ui, center, map };
    let tool = editor.tool.behavior();
    let mut changed = false;

    // A drag left over from another tool (a host that set `tool` directly) is given up.
    if editor.gesture.as_ref().is_some_and(|g| g.tool != editor.tool) {
        changed |= editor.abort_gesture();
    }

    let mut aborted = false;
    if pointer {
        let (drag_aborted, pointer_changed) = pointer_input(editor, &cx, tool);
        aborted = drag_aborted;
        changed |= pointer_changed;
    } else if editor.gesture.is_some() {
        // The canvas stopped taking the pointer in mid-drag (a cleanup started).
        changed |= editor.abort_gesture();
    }
    if keys {
        changed |= key_input(editor, &cx, tool, aborted);
    }
    changed
}

/// The pointer: the selection's handles, then clicks and drags as the tool has them. Returns
/// whether a drag was aborted (Escape) this frame, and whether the drawing changed.
fn pointer_input(editor: &mut ChemStructEditor, cx: &Cx, tool: &dyn ToolBehavior) -> (bool, bool) {
    let mut changed = false;
    let response = cx.response;
    let at = response.interact_pointer_pos().or_else(|| cx.ui.input(|i| i.pointer.latest_pos()));
    let drag = PrimaryDrag::of(response, cx.ui);

    // The selection's knobs and flip button, whatever the tool.
    let interact::Knobs { rotate: handle, shift: knob, flip: flip_at, .. } = interact::knobs(editor, cx.center);
    let on_handle = |p: egui::Pos2| handle.is_some_and(|h| h.distance(p) <= interact::ROTATE_HANDLE_HIT);
    let on_knob = |p: egui::Pos2| knob.is_some_and(|k| k.distance(p) <= interact::ROTATE_HANDLE_HIT);
    let on_flip = |p: egui::Pos2| flip_at.is_some_and(|f| f.distance(p) <= interact::ROTATE_HANDLE_HIT);
    let rotating = editor.rotate_drag().is_some();
    let hover = cx.ui.input(|i| i.pointer.hover_pos());
    editor.hovered_layout = hover
        .filter(|p| editor.gesture.is_none() && response.rect.contains(*p))
        .and_then(|p| editor.layout_border_at(p, cx.center));
    if rotating || hover.is_some_and(on_handle) {
        cx.ui.ctx().set_cursor_icon(if rotating { egui::CursorIcon::Grabbing } else { egui::CursorIcon::Grab });
    } else if hover.is_some_and(on_flip) {
        cx.ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    } else if hover.is_some_and(on_knob)
        || editor.hovered_layout.is_some()
        || matches!(editor.gesture(), Some(Gesture::MoveSelection | Gesture::MoveLayout { .. }))
    {
        cx.ui.ctx().set_cursor_icon(egui::CursorIcon::Move);
    } else if editor.tool == Tool::Rotate3D && hover.is_some_and(|p| response.rect.contains(p)) {
        let turning = matches!(editor.gesture(), Some(Gesture::Rotate3D(_)));
        cx.ui.ctx().set_cursor_icon(if turning { egui::CursorIcon::Grabbing } else { egui::CursorIcon::AllScroll });
    }

    // A press on the canvas this frame makes the clicks and drags that follow this editor's.
    if cx.ui.input(|i| i.pointer.any_pressed())
        && cx.ui.input(|i| i.pointer.press_origin()).is_some_and(|p| response.rect.contains(p))
    {
        // Not one that closes a popup or a box: that is all it does, wherever it is let go.
        editor.press_seen = !editor.press_closes;
    }
    let seen = editor.press_seen;

    // ── Clicks ───────────────────────────────────────────────────────────────
    if (response.clicked() || response.double_clicked())
        && seen
        && let Some(at) = at
    {
        if on_flip(at) {
            changed |= editor.flip_selection();
        } else if on_handle(at) {
            // A double-click on the handle asks for the angle instead of a drag.
            if response.double_clicked() {
                editor.open_rotate_input();
            }
        } else if on_knob(at) {
            // The knob is for dragging: a click on it is for nothing that may be under it.
        } else if interact::curly_handle_at(editor, at, cx.center).is_some()
            || (response.double_clicked() && is_curly_at(editor, at, cx.center))
        {
            // A curly arrow's handles are dragged, not clicked: a click on one keeps the
            // selection, and a double-click there, or on a curly arrow's curve, shapes it.
            if response.double_clicked() {
                let (_, shaped) = as_one_step(editor, |editor| interact::curly_double_click(editor, at, cx.center));
                changed |= shaped;
            }
        } else if interact::shape_handle_at(editor, at, cx.center).is_some()
            || (response.double_clicked() && interact::takes_double_click(editor, at, cx.center))
        {
            // So are a shape's; a double-click changes the knots of a curve, the spots of a plate.
            if response.double_clicked() {
                let (_, shaped) = as_one_step(editor, |editor| interact::shape_double_click(editor, at, cx.center));
                changed |= shaped;
            }
        } else if let Some(id) = editor.layout_border_at(at, cx.center) {
            editor.select_layout(id);
            editor.layout_clicked = Some(id);
        } else if response.double_clicked() && fits_on_double_click(editor, cx, tool, at) {
            // A double-click on empty canvas shows the whole drawing, whatever the tool (but for
            // those that draw there), as in the app's other views. The fit lands next frame.
            editor.request_fit();
            cx.ui.ctx().request_repaint();
        } else {
            editor.layout_selection = None;
            let hit = editor.hit_at(at, cx.center);
            let ((), click_changed) = as_one_step(editor, |editor| {
                if response.double_clicked() {
                    tool.on_double_click(editor, cx, at, hit);
                } else {
                    tool.on_click(editor, cx, at, hit);
                }
            });
            changed |= click_changed;
        }
    }

    // ── Drags ────────────────────────────────────────────────────────────────
    if drag.started
        && seen
        && let Some(at) = at
    {
        // What the drag acts on is picked at the press: by the time `drag_started()` fires the
        // pointer may already have left the atom it was pressed on.
        let origin = cx.ui.input(|i| i.pointer.press_origin()).unwrap_or(at);
        editor.gesture = None;
        let before = editor.molecule.clone();
        let selected = [&editor.selected_atoms, &editor.selected_bonds, &editor.selected_objects].map(HashSet::clone);
        let target = editor.keyboard_target();
        let by_handle = on_handle(origin);
        let gesture = if by_handle || (cx.held().turn && !on_knob(origin) && !editor.selected_atoms.is_empty()) {
            Some(Gesture::Rotate(interact::start_rotation(editor, cx.center, origin, at, handle, by_handle)))
        } else if on_knob(origin) {
            // The round knob is a Shift+drag without the Shift.
            Some(Gesture::MoveSelection)
        } else if cx.held().select {
            // Ctrl+drag selects by a rectangle in every tool, from wherever it starts, as in the
            // app's 3D view.
            Some(Gesture::Band { from: origin, to: at })
        } else if cx.held().shift && shift_moves_selection(editor, cx, tool, origin) {
            // Shift+drag moves the selection, from wherever it starts, as Alt+drag turns it.
            Some(Gesture::MoveSelection)
        } else if let Some(id) = editor.layout_border_at(origin, cx.center) {
            editor.select_layout(id);
            Some(Gesture::MoveLayout { id })
        } else {
            let hit = editor.hit_at(origin, cx.center);
            tool.on_drag_start(editor, cx, origin, at, hit)
        };
        if !matches!(gesture, Some(Gesture::MoveLayout { .. })) {
            editor.layout_selection = None;
        }
        editor.gesture = gesture.map(|gesture| ActiveGesture {
            cells: CellDrag::start(editor, &gesture, cx.center),
            gesture,
            tool: editor.tool.clone(),
            before,
            selected,
            target,
        });
    }

    if drag.dragged
        && let Some(at) = at
    {
        drag_on(editor, cx, at);
        changed |= editor.gesture().is_some_and(Gesture::moves);
    }

    let mut aborted = false;
    if drag.stopped {
        aborted = drag.aborted;
        if aborted {
            changed |= editor.abort_gesture();
        } else if let Some(active) = editor.gesture.take() {
            finish(editor, cx, active.gesture);
            if let Some(cells) = active.cells {
                cells.finish(editor);
            }
            if editor.molecule != active.before {
                record_step(editor, active.before, active.target);
                changed = true;
            }
        }
    }

    if cx.ui.input(|i| i.pointer.any_released()) && !cx.ui.input(|i| i.pointer.any_down()) {
        editor.press_seen = false;
    }

    // Keyboard focus comes to the canvas pressed on, so a Tab or an arrow does not move it on
    // to a button that Space or Enter would then press.
    canvas_focus(cx);
    (aborted, changed)
}

/// Whether a double-click at screen point `at` fits the drawing to the view: it is on empty
/// canvas, with no arrow end there, and the tool does not draw there.
fn fits_on_double_click(editor: &ChemStructEditor, cx: &Cx, tool: &dyn ToolBehavior, at: egui::Pos2) -> bool {
    !tool.draws_on_empty_click()
        && editor.hit_at(at, cx.center) == Hit::Empty
        && interact::arrow_end_at(editor, at, cx.center).is_none()
}

/// Whether a Shift+drag pressed at screen point `origin` moves the selection: there is one, the
/// tool gives Shift no meaning of its own, and the press is not on what Shift steers (the
/// selected arrow's end, a curly arrow's handle). The rotation handle is taken before this.
fn shift_moves_selection(editor: &ChemStructEditor, cx: &Cx, tool: &dyn ToolBehavior, origin: egui::Pos2) -> bool {
    (!editor.selected_atoms.is_empty() || !editor.selected_objects.is_empty())
        && !tool.uses_shift_in_drags()
        && interact::arrow_end_at(editor, origin, cx.center).is_none()
        && interact::curly_handle_at(editor, origin, cx.center).is_none()
        && interact::shape_handle_at(editor, origin, cx.center).is_none()
}

fn is_curly_at(editor: &ChemStructEditor, at: egui::Pos2, center: egui::Pos2) -> bool {
    matches!(editor.hit_at(at, center), Hit::Object(id) if editor.molecule.object_by_id(id).is_some_and(|o| o.as_curly().is_some()))
}

fn drag_on(editor: &mut ChemStructEditor, cx: &Cx, at: egui::Pos2) {
    let delta = editor.view(cx.center).screen_delta_to_mol(cx.response.drag_delta());
    let shift = cx.held().shift;
    let Some(gesture) = editor.gesture().cloned() else { return };
    match gesture {
        Gesture::DrawBond { .. } => {
            if let Some(Gesture::DrawBond { end, .. }) = editor.gesture_mut() {
                *end = at;
            }
        }
        Gesture::Lasso { .. } => {
            if let Some(Gesture::Lasso { path }) = editor.gesture_mut() {
                path.push(at);
            }
        }
        Gesture::Band { .. } => {
            if let Some(Gesture::Band { to, .. }) = editor.gesture_mut() {
                *to = at;
            }
        }
        Gesture::Erase { at: from } => {
            eraser::rub(editor, cx.center, from, at);
            if let Some(Gesture::Erase { at: last }) = editor.gesture_mut() {
                *last = at;
            }
        }
        Gesture::MoveAtom { atom } => interact::drag_atom(editor, atom, delta),
        Gesture::MoveSelection => interact::move_selection(editor, delta),
        Gesture::MoveLayout { id } => editor.move_layout(id, delta),
        Gesture::Object(ObjectDrag::NewCurly(mut drawing)) => {
            drawing.to = interact::curly_target(editor, &drawing.from, at, cx.center, shift);
            if let Some(Gesture::Object(ObjectDrag::NewCurly(d))) = editor.gesture_mut() {
                *d = drawing;
            }
        }
        Gesture::Object(drag) => {
            let drag = interact::drag_object(editor, drag, delta, editor.screen_to_mol(at, cx.center), shift);
            if let Some(Gesture::Object(d)) = editor.gesture_mut() {
                *d = drag;
            }
        }
        Gesture::Rotate(mut rot) => {
            interact::drag_rotation(editor, &mut rot, editor.screen_to_mol(at, cx.center), shift);
            if let Some(Gesture::Rotate(r)) = editor.gesture_mut() {
                *r = rot;
            }
        }
        Gesture::Rotate3D(mut turn) => {
            rotate3d::drag(editor, &mut turn, at);
            if let Some(Gesture::Rotate3D(t)) = editor.gesture_mut() {
                *t = turn;
            }
        }
    }
    if let Some(mut cells) = editor.gesture.as_mut().and_then(|g| g.cells.take()) {
        cells.drag_on(editor, delta, at, cx.center);
        if let Some(active) = &mut editor.gesture {
            active.cells = Some(cells);
        }
    }
}

/// The button was released: finish `gesture`.
fn finish(editor: &mut ChemStructEditor, cx: &Cx, gesture: Gesture) {
    match gesture {
        Gesture::DrawBond { from, end } => interact::finish_bond(editor, from, end, cx.center),
        Gesture::Lasso { path } => interact::lasso_select(editor, &path, cx.center),
        Gesture::Band { from, to } => interact::band_select(editor, egui::Rect::from_two_pos(from, to), cx.center),
        Gesture::Object(ObjectDrag::NewArrow { tail, head, kind }) => interact::finish_arrow(editor, tail, head, kind),
        Gesture::Object(ObjectDrag::NewCurly(drag)) => interact::finish_curly(editor, &drag),
        Gesture::Object(ObjectDrag::NewShape { kind, from, to }) => interact::finish_shape(editor, kind, from, to),
        Gesture::Object(ObjectDrag::CurlyRepoint { id, target, at }) => {
            interact::finish_curly_repoint(editor, id, target, at, cx.center, cx.held().shift)
        }
        Gesture::Erase { .. }
        | Gesture::MoveAtom { .. }
        | Gesture::MoveSelection
        | Gesture::MoveLayout { .. }
        | Gesture::Object(_)
        | Gesture::Rotate(_)
        | Gesture::Rotate3D(_) => {}
    }
}

/// Give the canvas egui's keyboard focus when it is pressed, and keep Tab, the arrows and
/// Escape from moving it on. So a host cannot use
/// [`egui_wants_keyboard_input`](egui::Context::egui_wants_keyboard_input) to tell whether a
/// text field is typing; use [`text_edit_focused`](egui::Context::text_edit_focused).
fn canvas_focus(cx: &Cx) {
    let id = cx.response.id;
    let pressed_here = cx.response.is_pointer_button_down_on();
    cx.ui.ctx().memory_mut(|m| {
        if pressed_here && m.focused() != Some(id) {
            m.request_focus(id);
        }
        if m.has_focus(id) {
            m.set_focus_lock_filter(
                id,
                egui::EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: true },
            );
        }
    });
}

/// The keys in the order pressed, each with the hover where the pointer was at that press and
/// each one undo step. Returns whether the drawing changed.
fn key_input(editor: &mut ChemStructEditor, cx: &Cx, tool: &dyn ToolBehavior, aborted: bool) -> bool {
    let mut changed = false;
    let end_hover = interact::Hover::of(editor);
    let end_pointer = cx.response.hover_pos().filter(|p| cx.response.rect.contains(*p));
    for key in &interact::pressed_keys(cx.ui, cx.map) {
        // The Escape that aborted a drag is spent on that.
        if aborted && key.key == "Escape" {
            continue;
        }
        interact::hover_at_key(editor, cx.ui, cx.response, cx.center, key.index, end_pointer, end_hover);
        let (flow, key_changed) = as_one_step(editor, |editor| tool.on_key(editor, cx, key));
        changed |= key_changed;
        if flow == KeyFlow::Stop {
            break;
        }
    }
    // The frame ends with the pointer where it ended up, for drawing and its own gestures.
    end_hover.restore(editor, end_pointer, cx.center);
    changed
}

#[cfg(test)]
mod tests;
