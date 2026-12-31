use super::{ChemStructEditor, DEFAULT_BOND_LENGTH};
use crate::config::{AtomAction, BondAction, ResolvedAtomAction, SelectionAction};
use crate::input::{DrawingKey, InputMap};
use crate::label_chain::Unexpanded;
use crate::molecule::page::snap_direction;
use crate::molecule::{
    ArrowKind, BondOrder, BondStereo, CurlyArrow, CurlyEnd, CurlyKind, PageArrow, PageObject, PageShape, ShapeKind,
};

// --- Group-hydrogen bookkeeping ---

/// Strip the group hydrogens that the bonds just drawn have left no room for on `atoms`
/// ([`Molecule::consume_excess_group_h`]).
///
/// Called from the **editing** paths only, wherever a user action adds a bond or raises an
/// order. Deliberately not hooked into
/// [`Molecule::add_bond`](crate::molecule::Molecule::add_bond), which import, cleanup and
/// fragment conversion also use and which must reproduce their input exactly.
///
/// Callers pass the two atoms of a new bond (plus, for a fragment or ring insertion, everything
/// it touched). The atom hotspot is left to the caller, which knows its fallback.
pub(crate) fn consume_group_h(editor: &mut ChemStructEditor, atoms: &[u32]) {
    for &id in atoms {
        for h in editor.molecule.consume_excess_group_h(id) {
            editor.selected_atoms.remove(&h);
            if editor.hovered_atom == Some(h) {
                editor.hovered_atom = None;
            }
        }
    }
}

/// Make room on `atom_id` for a bond about to be drawn out of it, taking off the group
/// hydrogens it would leave no room for ([`Molecule::make_room_for_bond`]), so the new bond takes
/// the place one of them held rather than going round it.
///
/// [`Molecule::make_room_for_bond`]: crate::molecule::Molecule::make_room_for_bond
fn make_room_for_bond(editor: &mut ChemStructEditor, atom_id: u32) {
    for h in editor.molecule.make_room_for_bond(atom_id) {
        editor.selected_atoms.remove(&h);
        if editor.hovered_atom == Some(h) {
            editor.hovered_atom = None;
        }
    }
}

/// Cycle a bond's order (the mouse gesture for "make this a double bond"), consuming any
/// group hydrogen the *increase* leaves no room for. A wrap back to single removes nothing.
fn cycle_bond_order(editor: &mut ChemStructEditor, bond_id: u32) {
    let Some(bond) = editor.molecule.bond_by_id(bond_id) else {
        return;
    };
    edit_bond_type(editor, bond_id, bond.order.cycle(), bond.stereo.clone());
}

/// What the Bond tool does to an existing bond it is pointed at (a click on the bond, or a
/// drag along it from `narrow` to its other atom).
///
/// With a stereo style chosen (wedge, hash, bold, …) a single bond is *replaced* by that
/// style rather than cycled to a double bond:
///
/// - a bond of another style (plain included) takes the chosen one. A style with a direction
///   (the wedges, the dative arrow) starts at `narrow`: the atom nearer the click, or the one
///   the drag began on;
/// - a bond already of the chosen style is turned round when the style has a direction, and
///   goes back to a plain bond when it has none (as pressing the style's key twice does).
///
/// Anything else (no style chosen, or a double or triple bond) cycles the bond's order.
pub(crate) fn retype_bond_with_tool(editor: &mut ChemStructEditor, bond_id: u32, narrow: Option<u32>) {
    let chosen = editor.current_bond_stereo.clone();
    let Some(bond) = editor.molecule.bond_by_id(bond_id) else {
        return;
    };
    if chosen == BondStereo::None || bond.order != BondOrder::Single {
        cycle_bond_order(editor, bond_id);
        return;
    }
    let directed = is_directed(&chosen);
    let (same, end) = (bond.stereo == chosen, bond.end);
    let reverse = if same { directed } else { directed && narrow == Some(end) };
    let stereo = if same && !directed { BondStereo::None } else { chosen };
    edit_bond_type(editor, bond_id, BondOrder::Single, stereo);
    if reverse {
        turn_bond_round(editor, bond_id);
    }
}

/// Whether a bond of style `stereo` has a direction, from its begin atom (a wedge's narrow end, a
/// dative bond's donor) to its end atom.
fn is_directed(stereo: &BondStereo) -> bool {
    matches!(stereo, BondStereo::WedgeUp | BondStereo::WedgeDown | BondStereo::HollowWedge | BondStereo::Dative)
}

/// Swap the two ends of `bond_id`, which turns a style with a direction round.
fn turn_bond_round(editor: &mut ChemStructEditor, bond_id: u32) {
    if let Some(bond) = editor.molecule.bond_by_id_mut(bond_id) {
        std::mem::swap(&mut bond.begin, &mut bond.end);
    }
}

/// The atom of `bond_id` nearer to `pos` (molecule coordinates).
pub(crate) fn nearer_bond_atom(editor: &ChemStructEditor, bond_id: u32, pos: [f32; 2]) -> Option<u32> {
    let bond = editor.molecule.bond_by_id(bond_id)?;
    let dist =
        |id: u32| editor.molecule.atom_by_id(id).map(|a| (a.pos[0] - pos[0]).powi(2) + (a.pos[1] - pos[1]).powi(2));
    Some(if dist(bond.end)? < dist(bond.begin)? { bond.end } else { bond.begin })
}

/// Apply a manual bond edit. Ring matching writes orders directly and keeps its own record.
pub(crate) fn edit_bond_type(editor: &mut ChemStructEditor, bond_id: u32, order: BondOrder, stereo: BondStereo) {
    let Some(bond) = editor.molecule.bond_by_id_mut(bond_id) else {
        return;
    };
    let grew = order.valence() > bond.order.valence();
    bond.order = order;
    bond.stereo = stereo;
    let (begin, end) = (bond.begin, bond.end);
    editor.molecule.press_leftovers.remove(&begin);
    editor.molecule.press_leftovers.remove(&end);
    if grew {
        consume_group_h(editor, &[begin, end]);
    }
}

// --- Primary-button drags ---

/// The phases of a drag made with the primary button, for the tools' drag gestures.
///
/// egui's `drag_started()` / `dragged()` / `drag_stopped()` fire for a drag by *any* button,
/// but the middle button belongs to the camera (`ChemStructEditor::ui` pans with it), so the
/// tools read their drags through this instead.
pub(crate) struct PrimaryDrag {
    pub(crate) started: bool,
    pub(crate) dragged: bool,
    pub(crate) stopped: bool,
    /// The drag stopped without the button coming up: egui aborted it (Escape).
    pub(crate) aborted: bool,
}

impl PrimaryDrag {
    pub(crate) fn of(response: &egui::Response, ui: &egui::Ui) -> Self {
        let (held, released) = ui.input(|i| {
            (
                i.pointer.button_down(egui::PointerButton::Primary),
                i.pointer.button_released(egui::PointerButton::Primary),
            )
        });
        Self {
            started: response.drag_started() && held,
            dragged: response.dragged() && held,
            // A primary drag ends by releasing the button, or is aborted (Escape) while it is
            // still held. `drag_stopped_by(Primary)` would only see the release, leaving the
            // gesture's state behind after an abort.
            stopped: response.drag_stopped() && (released || held),
            aborted: response.drag_stopped() && held && !released,
        }
    }
}

// --- What the tools do (see `super::tools` for which tool does what) ---

/// A bond out of atom `atom_id`, in the best free direction, to a new atom (or to one already
/// there): what a click on an atom of the chosen element does with the Bond tool. Where that bond already exists, its
/// order goes up instead. The new atom becomes the hotspot.
pub(crate) fn grow_bond(editor: &mut ChemStructEditor, atom_id: u32, center: egui::Pos2) {
    if editor.molecule.atom_by_id(atom_id).is_none() {
        return;
    }
    let before = editor.molecule.clone();
    // A dative bond takes none of the donor's valence (`Bond::valence`): an ammine keeps its
    // hydrogens.
    if editor.current_bond_stereo != BondStereo::Dative {
        make_room_for_bond(editor, atom_id);
    }
    let angle = editor.best_new_bond_angle(atom_id);
    let Some(src) = editor.molecule.atom_by_id(atom_id) else { return };
    let new_pos = [src.pos[0] + angle.cos() * DEFAULT_BOND_LENGTH, src.pos[1] + angle.sin() * DEFAULT_BOND_LENGTH];
    let new_id = find_or_create_atom(editor, new_pos, center);
    let existing = editor.molecule.bond_between(atom_id, new_id).map(|b| b.id);
    if new_id == atom_id || existing.is_some() {
        // No new bond after all: the hydrogens stay.
        editor.molecule = before;
    }
    if new_id != atom_id {
        if let Some(existing) = existing {
            cycle_bond_order(editor, existing);
        } else {
            add_drawn_bond(editor, atom_id, new_id);
        }
    }
    editor.hotspot_atom = Some(new_id);
}

/// A bond of the chosen order and style from `from` to `to`, as the Bond tool draws it.
fn add_drawn_bond(editor: &mut ChemStructEditor, from: u32, to: u32) {
    let bid = editor.molecule.add_bond(from, to, editor.current_bond_order.clone());
    if bid != 0 {
        editor.molecule.press_leftovers.remove(&from);
        editor.molecule.press_leftovers.remove(&to);
        if let Some(bond) = editor.molecule.bond_by_id_mut(bid) {
            bond.stereo = editor.current_bond_stereo.clone();
        }
        consume_group_h(editor, &[from, to]);
    }
}

/// End a bond drawn by dragging from atom `from`: to the atom under `end` (screen), or near it,
/// or else to a new atom there. A drag back onto `from` draws nothing; one onto an atom it is
/// already bonded to retypes that bond (see [`retype_bond_with_tool`]).
pub(crate) fn finish_bond(editor: &mut ChemStructEditor, from: u32, end: egui::Pos2, center: egui::Pos2) {
    if editor.molecule.atom_by_id(from).is_none() {
        return;
    }
    let mol_pos = editor.screen_to_mol(end, center);
    let target = editor
        .hit_test_atom(end, center)
        .or_else(|| editor.molecule.find_atom_near(mol_pos, crate::molecule::Molecule::SNAP_RADIUS))
        .unwrap_or_else(|| editor.molecule.add_atom(editor.current_element.clone(), mol_pos, 0));
    if target == from {
        return;
    }
    if let Some(existing) = editor.molecule.bond_between(from, target).map(|b| b.id) {
        retype_bond_with_tool(editor, existing, Some(from));
    } else {
        add_drawn_bond(editor, from, target);
    }
}

/// Remove what `hit` is (the Eraser's click, Delete on what is pointed at). Returns whether
/// something was removed.
pub(crate) fn erase(editor: &mut ChemStructEditor, hit: super::tools::Hit) -> bool {
    use super::tools::Hit;
    match hit {
        Hit::Atom(atom_id) => {
            // A deleted hotspot steps to a former neighbour (noted before the bonds go): without
            // a pointer nothing else could re-acquire one.
            let fallback = editor.molecule.neighbor_atom_ids(atom_id).into_iter().next();
            editor.molecule.remove_atom(atom_id);
            if editor.hotspot_atom == Some(atom_id) {
                editor.hotspot_atom = fallback;
            }
            editor.selected_atoms.remove(&atom_id);
            if editor.hovered_atom == Some(atom_id) {
                editor.hovered_atom = None;
            }
            true
        }
        Hit::Bond(bond_id) => {
            editor.molecule.remove_bond(bond_id);
            editor.selected_bonds.remove(&bond_id);
            if editor.hovered_bond == Some(bond_id) {
                editor.hovered_bond = None;
            }
            if editor.hotspot_bond == Some(bond_id) {
                editor.hotspot_bond = None;
            }
            true
        }
        Hit::Object(id) => {
            editor.molecule.remove_object(id);
            editor.selected_objects.remove(&id);
            if editor.hovered_object == Some(id) {
                editor.hovered_object = None;
            }
            true
        }
        Hit::Empty => false,
    }
}

/// Delete the current atom or bond target. Returns true if something was removed.
///
/// Pointer targets come first (an atom under the cursor beats a bond under it), then keyboard
/// targets. The keyboard *bond* target outranks the *atom* hotspot: it is only set by an
/// explicit Shift+arrow, whereas the atom hotspot lingers after every build action.
pub(crate) fn delete_hovered(editor: &mut ChemStructEditor) -> bool {
    use super::tools::Hit;
    let target = editor
        .hovered_atom
        .map(Hit::Atom)
        .or_else(|| editor.hovered_object.map(Hit::Object))
        .or_else(|| editor.hovered_bond.map(Hit::Bond))
        .or_else(|| editor.hotspot_bond.map(Hit::Bond))
        .or_else(|| editor.hotspot_atom.map(Hit::Atom));
    target.is_some_and(|hit| erase(editor, hit))
}

// --- Rubber-band (lasso) selection, shared by the Select and Bond tools ---

/// Finish a rubber-band selection: replace the selection with every atom whose screen position
/// falls inside the drawn polygon. A bond is covered only when both its ends are inside. A path
/// of fewer than three vertices (a mere flick) bounds no area and leaves the selection untouched.
pub(crate) fn lasso_select(editor: &mut ChemStructEditor, lasso: &[egui::Pos2], center: egui::Pos2) {
    if lasso.len() > 2 {
        editor.selected_atoms.clear();
        editor.selected_bonds.clear();
        editor.selected_objects.clear();
        select_inside(editor, |p| is_point_in_polygon(p, lasso), center);
    }
}

/// Finish a Ctrl+drag selection rectangle (`rect`, on screen): add to the selection what it
/// takes in, by the lasso's rules ([`lasso_select`]), keeping what was selected, as the app's
/// 3D view does. A rectangle with no area (a Ctrl+click that moved a little) takes nothing.
pub(crate) fn band_select(editor: &mut ChemStructEditor, rect: egui::Rect, center: egui::Pos2) {
    if rect.width() > 0.0 && rect.height() > 0.0 {
        select_inside(editor, |p| rect.contains(p), center);
    }
}

/// Ctrl+A (Cmd+A on macOS): replace the selection with everything drawn, as a lasso round it all
/// would.
pub(crate) fn select_all(editor: &mut ChemStructEditor, center: egui::Pos2) {
    editor.selected_atoms.clear();
    editor.selected_bonds.clear();
    editor.selected_objects.clear();
    select_inside(editor, |_| true, center);
}

/// Add to the selection every atom whose screen position is `inside`, and every page object
/// that lies inside whole: both ends of an arrow, a text's anchor, all the atoms of a bracket
/// (selected now or before), the atoms and free ends of a curly arrow.
fn select_inside(editor: &mut ChemStructEditor, inside: impl Fn(egui::Pos2) -> bool, center: egui::Pos2) {
    let hits: Vec<u32> = editor
        .molecule
        .atoms
        .iter()
        .filter(|atom| inside(editor.mol_to_screen(atom.pos, center)))
        .map(|atom| atom.id)
        .collect();
    editor.selected_atoms.extend(hits);
    let objects: Vec<u32> = editor
        .molecule
        .objects
        .iter()
        .filter(|o| match o {
            PageObject::Bracket(b) => {
                let atoms: Vec<u32> =
                    b.atoms.iter().copied().filter(|a| editor.molecule.atom_by_id(*a).is_some()).collect();
                !atoms.is_empty() && atoms.iter().all(|a| editor.selected_atoms.contains(a))
            }
            // A curly arrow with its atoms, and its free ends inside.
            PageObject::Curly(c) => {
                c.atoms(&editor.molecule).iter().all(|a| editor.selected_atoms.contains(a))
                    && o.key_points().iter().all(|p| inside(editor.mol_to_screen(*p, center)))
            }
            _ => o.key_points().iter().all(|p| inside(editor.mol_to_screen(*p, center))),
        })
        .map(PageObject::id)
        .collect();
    editor.selected_objects.extend(objects);
}

/// Begin turning the selection: by its handle (at `handle`, pressed at `origin`), which turns in
/// steps, or by Alt+drag (the pointer now at `at`), which turns freely.
pub(crate) fn start_rotation(
    editor: &ChemStructEditor,
    center: egui::Pos2,
    origin: egui::Pos2,
    at: egui::Pos2,
    handle: Option<egui::Pos2>,
    by_handle: bool,
) -> RotateDrag {
    let pivot = selection_centroid(editor);
    // The handle is grabbed where it was pressed; Alt+drag starts where the drag did.
    let grab = editor.screen_to_mol(if by_handle { origin } else { at }, center);
    let handle_at = handle.map_or(grab, |h| editor.screen_to_mol(h, center));
    RotateDrag {
        pivot,
        last_angle: (grab[1] - pivot[1]).atan2(grab[0] - pivot[0]),
        turned: 0.0,
        applied: 0.0,
        snap: by_handle,
        handle_offset: [handle_at[0] - pivot[0], handle_at[1] - pivot[1]],
    }
}

/// Turn the selection as the pointer, now at `to` (molecule coordinates), has turned about the
/// pivot. Shift turns freely where the handle would step.
pub(crate) fn drag_rotation(editor: &mut ChemStructEditor, rot: &mut RotateDrag, to: [f32; 2], shift: bool) {
    let angle = (to[1] - rot.pivot[1]).atan2(to[0] - rot.pivot[0]);
    let delta = rot.advance(angle, !rot.snap || shift);
    if delta != 0.0 {
        rotate_selection(editor, rot.pivot, delta);
    }
}

/// Move atom `atom_id` by `delta` (molecule coordinates), with the whole selection (page
/// objects too) when it is part of it.
pub(crate) fn drag_atom(editor: &mut ChemStructEditor, atom_id: u32, delta: [f32; 2]) {
    if editor.selected_atoms.contains(&atom_id) {
        move_selection(editor, delta);
    } else {
        move_atoms(editor, &[atom_id], delta);
    }
}

/// Move the whole selection, its atoms and page objects (a bracket's atoms with it), by `delta`
/// (molecule coordinates): what dragging a selected atom or object does, and a Shift+drag.
pub(crate) fn move_selection(editor: &mut ChemStructEditor, delta: [f32; 2]) {
    let atoms: Vec<u32> = editor.selected_atoms.iter().copied().collect();
    move_atoms(editor, &atoms, delta);
    let moved = editor.selected_atoms.clone();
    move_objects(editor, &editor.selected_objects.clone(), delta, &moved);
}

/// Go on with page-object drag `drag`: the pointer moved by `delta` and is now at `to` (both
/// molecule coordinates). Shift lets an arrow point any way. The drag as it now stands.
pub(crate) fn drag_object(
    editor: &mut ChemStructEditor,
    drag: ObjectDrag,
    delta: [f32; 2],
    to: [f32; 2],
    shift: bool,
) -> ObjectDrag {
    match drag {
        ObjectDrag::Move { id, with_selection } => {
            if with_selection {
                move_selection(editor, delta);
            } else {
                move_objects(editor, &[id].into_iter().collect(), delta, &Default::default());
            }
            drag
        }
        ObjectDrag::ArrowEnd { id, head } => {
            if let Some(PageObject::Arrow(a)) = editor.molecule.object_by_id_mut(id) {
                let (fixed, moving) = if head { (a.tail, &mut a.head) } else { (a.head, &mut a.tail) };
                *moving = if shift { to } else { snap_direction(fixed, to, 15.0) };
            }
            drag
        }
        ObjectDrag::NewArrow { tail, kind, .. } => {
            let head = if shift { to } else { snap_direction(tail, to, 15.0) };
            ObjectDrag::NewArrow { tail, head, kind }
        }
        ObjectDrag::NewShape { kind, from, .. } => {
            let d = [to[0] - from[0], to[1] - from[1]];
            let to = if kind.has_direction() {
                if shift { to } else { snap_direction(from, to, 15.0) }
            } else if shift && kind != ShapeKind::Curve {
                let side = d[0].abs().max(d[1].abs());
                [from[0] + side.copysign(d[0]), from[1] + side.copysign(d[1])]
            } else {
                to
            };
            ObjectDrag::NewShape { kind, from, to }
        }
        ObjectDrag::ShapeHandle { id, key } => {
            if let Some(PageObject::Shape(s)) = editor.molecule.object_by_id_mut(id) {
                s.move_handle(key, to, shift);
            }
            drag
        }
        ObjectDrag::CurlyPoint { id, index } => {
            if let Some(PageObject::Curly(c)) = editor.molecule.object_by_id(id) {
                let mut c = c.clone();
                if crate::molecule::curly::move_path_point(&editor.molecule, &mut c, index, to)
                    && let Some(PageObject::Curly(slot)) = editor.molecule.object_by_id_mut(id)
                {
                    *slot = c;
                }
            }
            drag
        }
        // The end follows the pointer as a free point; what it lands on is found at the release.
        ObjectDrag::CurlyRepoint { id, target, .. } => {
            if let Some(PageObject::Curly(c)) = editor.molecule.object_by_id_mut(id) {
                if target {
                    c.to = CurlyEnd::Point(to);
                } else {
                    c.from = CurlyEnd::Point(to);
                }
            }
            ObjectDrag::CurlyRepoint { id, target, at: to }
        }
        // Its head is found on the screen, where the atoms are hit (`curly_target`).
        ObjectDrag::NewCurly(_) => drag,
    }
}

// --- Page objects: the Arrow and Text tools, and dragging objects ---

/// A drag on page objects in progress.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ObjectDrag {
    /// The Arrow tool drawing a new arrow, from where the drag began to the pointer.
    NewArrow { tail: [f32; 2], head: [f32; 2], kind: ArrowKind },
    /// Moving page object `id` with the Select tool: alone, or with the whole selection (atoms
    /// included) when it is part of it.
    Move { id: u32, with_selection: bool },
    /// Dragging one end of arrow `id` (its head, or its tail).
    ArrowEnd { id: u32, head: bool },
    /// The Shape tool drawing a new shape, from where the drag began to the pointer.
    NewShape { kind: ShapeKind, from: [f32; 2], to: [f32; 2] },
    /// Dragging handle `key` of shape `id` ([`PageShape::handles`]).
    ShapeHandle { id: u32, key: u32 },
    /// The Curly arrow tool drawing a new curly arrow.
    NewCurly(CurlyDrag),
    /// Dragging point `index` of curly arrow `id`'s path (see
    /// [`CurlyArrow::path`]): a control point or a knot.
    CurlyPoint { id: u32, index: usize },
    /// Dragging the target end (or the source end) of curly arrow `id` onto something else; the
    /// pointer is at `at` (molecule coordinates).
    CurlyRepoint { id: u32, target: bool, at: [f32; 2] },
}

/// A curly arrow being drawn: from what the drag was pressed on (its source), to what the
/// pointer is over (its target).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct CurlyDrag {
    pub from: CurlyEnd,
    pub to: CurlyEnd,
    pub kind: CurlyKind,
}

impl CurlyDrag {
    /// The arrow as it would be drawn now: automatically, from its roles.
    pub(crate) fn arrow(&self) -> CurlyArrow {
        CurlyArrow::new(self.from, self.to, self.kind)
    }
}

/// The atom a source gives its electrons from: a lone pair's atom, a bond's `onto` atom.
fn source_atom(end: &CurlyEnd) -> Option<u32> {
    match *end {
        CurlyEnd::Atom(a) | CurlyEnd::Bond { onto: a, .. } => Some(a),
        CurlyEnd::Between(..) | CurlyEnd::Point(_) => None,
    }
}

/// What the target of a curly arrow from `from` is with the pointer at screen point `at`: the
/// atom under it (with `between`, the gap between that atom and the source's, where a bond is
/// to form), else the bond under it, else the free point. An arrow does not end where it
/// starts.
pub(crate) fn curly_target(
    editor: &ChemStructEditor,
    from: &CurlyEnd,
    at: egui::Pos2,
    center: egui::Pos2,
    between: bool,
) -> CurlyEnd {
    let to = editor.screen_to_mol(at, center);
    if let Some(atom) = editor.hit_test_atom(at, center) {
        if *from == CurlyEnd::Atom(atom) {
            return CurlyEnd::Point(to);
        }
        return match source_atom(from) {
            Some(s) if between && s != atom => CurlyEnd::Between(s, atom),
            _ => CurlyEnd::Atom(atom),
        };
    }
    if let Some(bond) = editor.hit_test_bond(at, center)
        && !matches!(*from, CurlyEnd::Bond { bond: b, .. } if b == bond)
        && let Some(onto) = nearer_bond_atom(editor, bond, to)
    {
        return CurlyEnd::Bond { bond, onto };
    }
    CurlyEnd::Point(to)
}

/// What a source dragged to screen point `at` is: the atom under it (a lone pair of it), else the
/// bond under it (its electrons, onto the atom nearer the pointer), else the free point. Not
/// the target's own atom or bond.
fn source_at(editor: &ChemStructEditor, target: &CurlyEnd, at: egui::Pos2, center: egui::Pos2) -> CurlyEnd {
    let to = editor.screen_to_mol(at, center);
    if let Some(atom) = editor.hit_test_atom(at, center) {
        return if *target == CurlyEnd::Atom(atom) { CurlyEnd::Point(to) } else { CurlyEnd::Atom(atom) };
    }
    if let Some(bond) = editor.hit_test_bond(at, center)
        && !matches!(*target, CurlyEnd::Bond { bond: b, .. } if b == bond)
        && let Some(onto) = nearer_bond_atom(editor, bond, to)
    {
        return CurlyEnd::Bond { bond, onto };
    }
    CurlyEnd::Point(to)
}

/// End a curly arrow drawn by dragging: add it, drawn automatically, and leave it the
/// selection, so its handles are there. One between free points too close to give it a
/// direction, or one that cannot be placed, draws nothing.
pub(crate) fn finish_curly(editor: &mut ChemStructEditor, drag: &CurlyDrag) {
    if let (CurlyEnd::Point(a), CurlyEnd::Point(b)) = (drag.from, drag.to)
        && ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt() < DEFAULT_BOND_LENGTH * 0.25
    {
        return;
    }
    let arrow = drag.arrow();
    if crate::molecule::curly::geometry(&editor.molecule, &arrow).is_none() {
        return;
    }
    let id = editor.molecule.add_curly_arrow(arrow);
    editor.selected_atoms.clear();
    editor.selected_bonds.clear();
    editor.selected_objects = [id].into_iter().collect();
}

/// The curly arrow that is the whole selection, whose handles can then be dragged.
pub(crate) fn lone_selected_curly(editor: &ChemStructEditor) -> Option<&CurlyArrow> {
    if editor.selected_objects.len() != 1 || !editor.selected_atoms.is_empty() {
        return None;
    }
    let id = *editor.selected_objects.iter().next()?;
    editor.molecule.object_by_id(id)?.as_curly()
}

/// The handles of the lone selected curly arrow ([`crate::molecule::curly::handles`]).
pub(crate) fn curly_handles(editor: &ChemStructEditor) -> Option<(u32, crate::molecule::curly::CurlyHandles)> {
    let c = lone_selected_curly(editor)?;
    Some((c.id, crate::molecule::curly::handles(&editor.molecule, c)?))
}

/// The handle of the lone selected curly arrow nearest screen point `screen`, if one is under
/// it, as the drag it starts: an end (to re-point it), or a knot or control point of its curve
/// (to shape it by hand).
pub(crate) fn curly_handle_at(editor: &ChemStructEditor, screen: egui::Pos2, center: egui::Pos2) -> Option<ObjectDrag> {
    let (id, h) = curly_handles(editor)?;
    let mut all: Vec<(ObjectDrag, [f32; 2])> = vec![
        (ObjectDrag::CurlyRepoint { id, target: true, at: h.head }, h.head),
        (ObjectDrag::CurlyRepoint { id, target: false, at: h.tail }, h.tail),
    ];
    all.extend(h.knots.iter().map(|&(index, p)| (ObjectDrag::CurlyPoint { id, index }, p)));
    all.extend(h.controls.iter().map(|&(index, p, _)| (ObjectDrag::CurlyPoint { id, index }, p)));
    all.into_iter()
        .map(|(drag, p)| (drag, editor.mol_to_screen(p, center).distance(screen)))
        .filter(|(_, d)| *d <= super::NODE_HIT_RADIUS_PX * 0.7)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(drag, _)| drag)
}

/// End the drag of curly arrow `id`'s target end (or source end), released at `at` (molecule
/// coordinates): its role is now what is there ([`curly_target`], or for the source, an atom's
/// lone pair or a bond with the atom nearer the pointer as `onto`), or a free point there. With
/// `between`, a target on an atom is the gap between it and the source's atom. A source newly
/// on an atom shows its lone pair; one on anything else none. An automatic arrow stays
/// automatic, drawn afresh for its new roles.
pub(crate) fn finish_curly_repoint(
    editor: &mut ChemStructEditor,
    id: u32,
    target: bool,
    at: [f32; 2],
    center: egui::Pos2,
    between: bool,
) {
    let Some(PageObject::Curly(c)) = editor.molecule.object_by_id(id) else { return };
    let screen = editor.mol_to_screen(at, center);
    let end = if target {
        curly_target(editor, &c.from, screen, center, between)
    } else {
        source_at(editor, &c.to, screen, center)
    };
    let was_on_atom = matches!(c.from, CurlyEnd::Atom(_));
    if let Some(PageObject::Curly(c)) = editor.molecule.object_by_id_mut(id) {
        if target {
            c.to = end;
        } else {
            c.from = end;
            let on_atom = matches!(end, CurlyEnd::Atom(_));
            c.dots = on_atom && (c.dots || !was_on_atom);
        }
    }
}

/// A double-click at screen point `at` that shapes a curly arrow: on a knot of the lone
/// selected arrow's curve, take it out; on one of its control points, give it its automatic
/// shape back; on a curly arrow's curve, add a knot there (the arrow becoming the selection,
/// with its handles). Whether it was one of those.
pub(crate) fn curly_double_click(editor: &mut ChemStructEditor, at: egui::Pos2, center: egui::Pos2) -> bool {
    use crate::molecule::curly;
    let id = match curly_handle_at(editor, at, center) {
        Some(ObjectDrag::CurlyPoint { id, index }) => {
            if let Some(PageObject::Curly(c)) = editor.molecule.object_by_id_mut(id) {
                if index % 3 == 2 && c.is_shaped() {
                    curly::remove_knot(c, index);
                } else {
                    c.path.clear();
                }
            }
            return true;
        }
        Some(_) => return false,
        None => match editor.hit_at(at, center) {
            super::tools::Hit::Object(id) => id,
            _ => return false,
        },
    };
    let Some(PageObject::Curly(c)) = editor.molecule.object_by_id(id) else { return false };
    let mut c = c.clone();
    if curly::insert_knot(&editor.molecule, &mut c, editor.screen_to_mol(at, center)).is_none() {
        return false;
    }
    if let Some(PageObject::Curly(slot)) = editor.molecule.object_by_id_mut(id) {
        *slot = c;
    }
    editor.selected_atoms.clear();
    editor.selected_bonds.clear();
    editor.selected_objects = [id].into_iter().collect();
    true
}

/// A rotation of the selection in progress (Select tool): Alt+drag, or a drag of the rotation
/// handle. All angles are in radians, in molecule coordinates.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct RotateDrag {
    /// The point the selection turns about: its centroid when the drag began.
    pub(crate) pivot: [f32; 2],
    /// The pointer's angle about the pivot last frame.
    last_angle: f32,
    /// How far the pointer has turned about the pivot since the drag began.
    turned: f32,
    /// How far the selection has been turned so far: `turned`, or its nearest step.
    pub(crate) applied: f32,
    /// Turn in [`ROTATE_SNAP_DEG`] steps unless Shift is held (the handle; Alt+drag is free).
    snap: bool,
    /// Where the handle was, from the pivot, when the drag began; it turns with the selection.
    handle_offset: [f32; 2],
}

impl RotateDrag {
    /// Take the pointer's new angle about the pivot, and return how much further the selection
    /// has to turn. `free` turns it exactly as far as the pointer; otherwise in steps.
    fn advance(&mut self, angle: f32, free: bool) -> f32 {
        use std::f32::consts::{PI, TAU};
        // The shorter way round: the pointer's angle wraps at ±π.
        let step = (angle - self.last_angle + PI).rem_euclid(TAU) - PI;
        self.last_angle = angle;
        self.turned += step;
        let target = if free {
            self.turned
        } else {
            let unit = ROTATE_SNAP_DEG.to_radians();
            (self.turned / unit).round() * unit
        };
        let delta = target - self.applied;
        self.applied = target;
        delta
    }

    /// Where the handle is now: turned with the selection.
    pub(crate) fn handle_pos(&self) -> [f32; 2] {
        let (s, c) = self.applied.sin_cos();
        let [dx, dy] = self.handle_offset;
        [self.pivot[0] + dx * c - dy * s, self.pivot[1] + dx * s + dy * c]
    }
}

/// The step the rotation handle turns the selection in, in degrees (Shift turns it freely).
pub(crate) const ROTATE_SNAP_DEG: f32 = 15.0;
/// How far above the selection its knobs sit, in screen pixels.
pub(crate) const ROTATE_HANDLE_GAP: f32 = 26.0;
/// Within how many pixels of its middle a knob is grabbed.
pub(crate) const ROTATE_HANDLE_HIT: f32 = 9.0;
/// The radius the move knob is drawn with (pixels).
pub(crate) const MOVE_KNOB_RADIUS: f32 = 6.0;
/// How far the knobs beside the rotation arrow, the round one right of it and the flip button left of
/// it, are from it: clear of where it is grabbed.
const KNOB_SPACING: f32 = 24.0;

/// How wide and high the squares are that the canvas is divided into to find what is at a point (pixels).
const SQUARE: f32 = 32.0;

/// Something on screen that no knob may be over.
#[derive(Debug, Clone, Copy)]
enum InWay {
    /// About a point, so far.
    Point(egui::Pos2, f32),
    Room(egui::Rect),
}

impl InWay {
    fn rect(&self) -> egui::Rect {
        match *self {
            InWay::Point(p, radius) => egui::Rect::from_center_size(p, egui::Vec2::splat(2.0 * radius)),
            InWay::Room(r) => r,
        }
    }

    fn is_at(&self, p: egui::Pos2) -> bool {
        match *self {
            InWay::Point(q, radius) => q.distance_sq(p) < radius * radius,
            InWay::Room(r) => r.contains(p),
        }
    }
}

/// What is in the way on `canvas`, by the squares it reaches into: a point is tried against what is near
/// it alone, however much there is.
struct Squares {
    canvas: egui::Rect,
    columns: usize,
    squares: Vec<Vec<InWay>>,
}

impl Squares {
    fn new(canvas: egui::Rect, all: &[InWay]) -> Self {
        let count = |length: f32| (length / SQUARE) as usize + 1;
        let (columns, rows) = (count(canvas.width()), count(canvas.height()));
        let mut squares = Self { canvas, columns, squares: vec![Vec::new(); columns * rows] };
        for one in all {
            let r = one.rect().intersect(canvas);
            if !r.is_negative() {
                let ((left, top), (right, bottom)) = (squares.square(r.min), squares.square(r.max));
                for y in top..=bottom {
                    (left..=right).for_each(|x| squares.squares[y * columns + x].push(*one));
                }
            }
        }
        squares
    }

    fn square(&self, p: egui::Pos2) -> (usize, usize) {
        let by = (p - self.canvas.min) / SQUARE;
        (by.x as usize, by.y as usize)
    }

    /// Whether `p` is on the canvas and nothing is there.
    fn is_free(&self, p: egui::Pos2) -> bool {
        let (x, y) = self.square(p);
        self.canvas.contains(p) && !self.squares[y * self.columns + x].iter().any(|one| one.is_at(p))
    }

    /// The free place for the knobs, which are at `offsets` from it, that is nearest to `over`, a place away
    /// from `room`, the selection's, counting as longer for that. Those looked at are half a knob's room
    /// apart; the search goes outward from `over` and ends with the first found that none can beat.
    fn nearest(&self, over: egui::Pos2, room: egui::Rect, offsets: &[egui::Vec2]) -> Option<egui::Pos2> {
        let step = ROTATE_HANDLE_GAP / 2.0;
        let c = self.canvas;
        let most = [c.width(), c.height()].map(|length| (length / step) as i32);
        let start = [over.x - c.left(), over.y - c.top()].map(|by| (by / step).round() as i32);
        let mut best: Option<(f32, egui::Pos2)> = None;
        for ring in 0..=most[0].max(most[1]) {
            if best.is_some_and(|(far, _)| far <= (ring as f32 - 0.5) * step) {
                break;
            }
            for y in (start[1] - ring).max(0)..=(start[1] + ring).min(most[1]) {
                // All of the ring's first and last line, the two ends of the others.
                let whole = (y - start[1]).abs() == ring;
                let by = if whole { 1 } else { 2 * ring as usize };
                for x in (start[0] - ring..=start[0] + ring).step_by(by.max(1)).filter(|x| (0..=most[0]).contains(x)) {
                    let at = c.min + step * egui::vec2(x as f32, y as f32);
                    let far = at.distance(over) + 2.0 * (room.distance_to_pos(at) - ROTATE_HANDLE_GAP).max(0.0);
                    if best.is_none_or(|(least, _)| far < least) && offsets.iter().all(|k| self.is_free(at + *k)) {
                        best = Some((far, at));
                    }
                }
            }
        }
        best.map(|(_, at)| at)
    }
}

/// The knobs of the selection, on screen.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Knobs {
    /// The curved arrow that turns the selection.
    pub(crate) rotate: Option<egui::Pos2>,
    /// The round knob that moves it.
    pub(crate) shift: Option<egui::Pos2>,
    /// The flip button.
    pub(crate) flip: Option<egui::Pos2>,
    /// The stem from the selection to the knob over its middle.
    pub(crate) stem: Option<[egui::Pos2; 2]>,
}

/// The room of the selection on screen: its atoms with their labels, and with `objects` its page
/// objects; and how many atoms it has.
fn selection_room(editor: &ChemStructEditor, center: egui::Pos2, objects: bool) -> (egui::Rect, usize) {
    let mut room = egui::Rect::NOTHING;
    let atoms = editor.selected_atoms.iter().filter_map(|&id| editor.molecule.atom_by_id(id));
    let count = atoms.map(|a| room.extend_with(editor.mol_to_screen(a.pos, center))).count();
    // A label reaches as far over its atom as it is large: the knobs are clear of it as well.
    let labels = editor.last_label_rects.iter().filter(|(id, _)| editor.selected_atoms.contains(id));
    for (_, r) in labels.filter(|_| count > 0) {
        let by = ROTATE_HANDLE_GAP - ROTATE_HANDLE_HIT - 3.0;
        room.extend_with_y(room.top().min(r.top() + by));
        room.extend_with_y(room.bottom().max(r.bottom() - by));
    }
    for o in editor.molecule.objects.iter().filter(|o| objects && editor.selected_objects.contains(&o.id())) {
        match editor.last_object_rects.get(&o.id()) {
            Some(r) => room |= *r,
            None => o.key_points().iter().for_each(|&p| room.extend_with(editor.mol_to_screen(p, center))),
        }
    }
    (room, count)
}

/// The top-centre of the selected atoms on screen, whatever the tool; `None` with fewer than two
/// atoms selected.
pub(crate) fn selection_top(editor: &ChemStructEditor, center: egui::Pos2) -> Option<egui::Pos2> {
    let (room, count) = selection_room(editor, center, false);
    (count >= 2).then(|| room.center_top())
}

/// Whether a drag of the whole selection would move something: not a bond alone, nor a curly arrow
/// that stands on atoms.
fn can_move_selection(editor: &ChemStructEditor) -> bool {
    let moves = |o: &PageObject| match o {
        PageObject::Curly(c) => c.atoms(&editor.molecule).is_empty(),
        _ => true,
    };
    let objects = editor.molecule.objects.iter().filter(|o| editor.selected_objects.contains(&o.id()));
    editor.selected_atoms.iter().any(|&id| editor.molecule.atom_by_id(id).is_some()) || objects.into_iter().any(moves)
}

/// The selection's knobs as they stand: the curved arrow over its middle when it has two atoms or
/// more (a single one turned about itself stays as it is), the round knob right of it, or in its place,
/// when it can be moved, and the flip button left of it when one bond leaves it ([`flip_axis`]).
///
/// They are above the selection; below it, or further out, where they would be over an atom, a text or
/// another handle, or off the canvas. During a rotation there is the arrow alone, where it has been
/// turned to; during any other drag there is none.
pub(crate) fn knobs(editor: &ChemStructEditor, center: egui::Pos2) -> Knobs {
    if let Some(rot) = editor.rotate_drag() {
        return Knobs { rotate: Some(editor.mol_to_screen(rot.handle_pos(), center)), ..Default::default() };
    }
    if editor.gesture().is_some() {
        return Knobs::default();
    }
    let (room, count) = selection_room(editor, center, true);
    let (turns, moves) = (count >= 2, can_move_selection(editor));
    if !(turns || moves) || !room.is_finite() {
        return Knobs::default();
    }
    let flips = turns && flip_axis(editor).is_some();
    let beside = |by: f32| egui::vec2(by * KNOB_SPACING, 0.0);
    let offsets: Vec<egui::Vec2> = match (turns, moves) {
        (true, _) => [(true, 0.0), (moves, 1.0), (flips, -1.0)].iter().filter(|k| k.0).map(|k| beside(k.1)).collect(),
        (false, _) => vec![beside(0.0)],
    };

    // What the knobs may not be over, as far as each is clicked, and a knob itself.
    let hit = ROTATE_HANDLE_HIT;
    let handle = super::NODE_HIT_RADIUS_PX * 0.7;
    let canvas = editor.canvas.map(|r| r.shrink(hit + 1.0));
    let mut in_way: Vec<InWay> = Vec::new();
    // Off the canvas is no knob.
    let mut take = |one: InWay| {
        if canvas.is_none_or(|c| c.intersects(one.rect())) {
            in_way.push(one);
        }
    };
    let mut add = |p: [f32; 2], radius: f32| take(InWay::Point(editor.mol_to_screen(p, center), radius + hit));
    let shown =
        |a: &&crate::molecule::Atom| !(a.group_h && crate::molecule::depict::is_folded_h(&editor.molecule, a.id));
    editor.molecule.atoms.iter().filter(shown).for_each(|a| add(a.pos, super::NODE_HIT_RADIUS_PX));
    if let Some(a) = lone_selected_arrow(editor) {
        add(a.tail, handle);
        add(a.head, handle);
    }
    lone_selected_shape(editor).iter().flat_map(|s| s.handles()).for_each(|h| add(h.at, handle));
    if let Some((_, h)) = curly_handles(editor) {
        let bends = h.knots.iter().map(|k| k.1).chain(h.controls.iter().map(|k| k.1));
        bends.chain([h.head, h.tail]).for_each(|p| add(p, handle));
    }
    let rects = editor.last_label_rects.values().chain(editor.last_object_rects.values());
    rects.for_each(|r| take(InWay::Room(r.expand(hit))));
    let free = |at: egui::Pos2| {
        offsets
            .iter()
            .map(|by| at + *by)
            .all(|k| canvas.is_none_or(|c| c.contains(k)) && !in_way.iter().any(|one| one.is_at(k)))
    };
    // Along the page within the canvas, if the middle is off it.
    let (left, right) =
        (offsets.iter().map(|v| -v.x).fold(0.0, f32::max), offsets.iter().map(|v| v.x).fold(0.0, f32::max));
    let x = canvas.map_or(room.center().x, |c| room.center().x.max(c.left() + left).min(c.right() - right));
    let above = |k: f32| (egui::pos2(x, room.top() - k * ROTATE_HANDLE_GAP), egui::pos2(x, room.top() - 8.0));
    let below = |k: f32| (egui::pos2(x, room.bottom() + k * ROTATE_HANDLE_GAP), egui::pos2(x, room.bottom() + 8.0));
    let places = [above(1.0), below(1.0), above(2.0), below(2.0), above(3.0), below(3.0)];
    let (at, stem) = match places.into_iter().find(|(at, _)| free(*at)) {
        Some((at, foot)) => (at, Some([foot, at])),
        // The selection is about as large as the canvas or partly off it, or crowded: the free place on
        // the canvas nearest to over it, else over it all the same.
        None => {
            let (over, _) = above(1.0);
            let over = canvas.map_or(over, |c| egui::pos2(over.x, over.y.max(c.top()).min(c.bottom())));
            let near = canvas.filter(|c| c.is_positive());
            let near = near.and_then(|c| Squares::new(c, &in_way).nearest(over, room, &offsets));
            (near.unwrap_or(over), None)
        }
    };
    Knobs {
        rotate: turns.then_some(at),
        shift: moves.then(|| if turns { at + beside(1.0) } else { at }),
        flip: flips.then(|| at + beside(-1.0)),
        stem,
    }
}

/// Where the selection's rotation arrow is on screen ([`knobs`]).
#[cfg(test)]
pub(crate) fn rotation_handle(editor: &ChemStructEditor, center: egui::Pos2) -> Option<egui::Pos2> {
    knobs(editor, center).rotate
}

/// Where the flip button is on screen ([`knobs`]).
#[cfg(test)]
pub(crate) fn flip_button(editor: &ChemStructEditor, center: egui::Pos2) -> Option<egui::Pos2> {
    knobs(editor, center).flip
}

/// The bond a selection can be flipped over: the only bond with one atom selected and the
/// other not, as (the selected atom, the other). `None` when no bond leaves the selection (a
/// whole molecule), when two or more do, when fewer than two atoms are selected, or when the
/// bond's atoms are drawn on one point and give no line.
pub(crate) fn flip_axis(editor: &ChemStructEditor) -> Option<(u32, u32)> {
    let selected = &editor.selected_atoms;
    if selected.iter().filter(|id| editor.molecule.atom_by_id(**id).is_some()).count() < 2 {
        return None;
    }
    let mut leaving =
        editor.molecule.bonds.iter().filter_map(|b| match (selected.contains(&b.begin), selected.contains(&b.end)) {
            (true, false) => Some((b.begin, b.end)),
            (false, true) => Some((b.end, b.begin)),
            _ => None,
        });
    let axis = leaving.next()?;
    if leaving.next().is_some() {
        return None;
    }
    let (a, b) = (editor.molecule.atom_by_id(axis.0)?.pos, editor.molecule.atom_by_id(axis.1)?.pos);
    ((a[0] - b[0]).abs() > f32::EPSILON || (a[1] - b[1]).abs() > f32::EPSILON).then_some(axis)
}

/// Mirror the selection (atoms and page objects) in the line through the atoms `inside` and
/// `outside`, the bond that leaves it, and swap the wedges the mirroring would otherwise
/// invert. See [`ChemStructEditor::flip_selection`], which is this with an undo step.
///
/// The wedge rule: laying the selected part over to the other side of the bond is, in three
/// dimensions, turning it half round about that bond, which puts what was toward the viewer
/// away from them. A wedge is read at its narrow end (`begin`), so every solid or hashed wedge
/// that begins on a selected atom is swapped, the bond flipped over included when its narrow
/// end is the selected atom; one that begins on the unselected atom of that bond describes a
/// centre that did not move, and is kept. Bold and plain hashed bonds have no narrow end: they
/// are swapped when both their atoms are selected.
pub(crate) fn flip_selection_over(editor: &mut ChemStructEditor, inside: u32, outside: u32) {
    let (Some(a), Some(b)) =
        (editor.molecule.atom_by_id(inside).map(|x| x.pos), editor.molecule.atom_by_id(outside).map(|x| x.pos))
    else {
        return;
    };
    for id in editor.selected_atoms.clone() {
        if let Some(atom) = editor.molecule.atom_by_id_mut(id) {
            atom.pos = crate::molecule::page::reflect_point(atom.pos, a, b);
        }
    }
    // The selected atom of the bond is on the line: keep it exactly where it was.
    if let Some(atom) = editor.molecule.atom_by_id_mut(inside) {
        atom.pos = a;
    }
    for id in editor.selected_objects.clone() {
        if let Some(o) = editor.molecule.object_by_id_mut(id) {
            o.reflect_about(a, b);
        }
    }
    let selected = editor.selected_atoms.clone();
    for bond in &mut editor.molecule.bonds {
        let (begin_in, end_in) = (selected.contains(&bond.begin), selected.contains(&bond.end));
        bond.stereo = match &bond.stereo {
            BondStereo::WedgeUp if begin_in => BondStereo::WedgeDown,
            BondStereo::WedgeDown if begin_in => BondStereo::WedgeUp,
            BondStereo::Bold if begin_in && end_in => BondStereo::Hashed,
            BondStereo::Hashed if begin_in && end_in => BondStereo::Bold,
            other => other.clone(),
        };
        // Left and right of a mirrored bond have changed places: keep a double bond's second
        // line on the side of the drawing it was on.
        if begin_in && end_in {
            bond.double_position = bond.double_position.reversed();
        }
    }
}

/// The arrow that is the whole selection, whose ends can then be dragged.
pub(crate) fn lone_selected_arrow(editor: &ChemStructEditor) -> Option<&PageArrow> {
    if editor.selected_objects.len() != 1 || !editor.selected_atoms.is_empty() {
        return None;
    }
    let id = *editor.selected_objects.iter().next()?;
    editor.molecule.object_by_id(id)?.as_arrow()
}

/// The end of the lone selected arrow under screen point `screen`, if any.
pub(crate) fn arrow_end_at(editor: &ChemStructEditor, screen: egui::Pos2, center: egui::Pos2) -> Option<ObjectDrag> {
    let a = lone_selected_arrow(editor)?;
    let near = |p: [f32; 2]| editor.mol_to_screen(p, center).distance(screen) <= super::NODE_HIT_RADIUS_PX * 0.7;
    if near(a.head) {
        Some(ObjectDrag::ArrowEnd { id: a.id, head: true })
    } else if near(a.tail) {
        Some(ObjectDrag::ArrowEnd { id: a.id, head: false })
    } else {
        None
    }
}

/// Make page object `id` the selection.
pub(crate) fn select_object(editor: &mut ChemStructEditor, id: u32) {
    editor.selected_atoms.clear();
    editor.selected_bonds.clear();
    editor.selected_objects = [id].into_iter().collect();
}

/// The shape that is the whole selection, whose handles can then be dragged.
pub(crate) fn lone_selected_shape(editor: &ChemStructEditor) -> Option<&PageShape> {
    if editor.selected_objects.len() != 1 || !editor.selected_atoms.is_empty() || !editor.selected_bonds.is_empty() {
        return None;
    }
    let id = *editor.selected_objects.iter().next()?;
    editor.molecule.object_by_id(id)?.as_shape()
}

/// The handle of the lone selected shape nearest screen point `screen`, if one is under it, as
/// the drag it starts.
pub(crate) fn shape_handle_at(editor: &ChemStructEditor, screen: egui::Pos2, center: egui::Pos2) -> Option<ObjectDrag> {
    let shape = lone_selected_shape(editor)?;
    shape
        .handles()
        .into_iter()
        .map(|h| (h.key, editor.mol_to_screen(h.at, center).distance(screen)))
        .filter(|(_, d)| *d <= super::NODE_HIT_RADIUS_PX * 0.7)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(key, _)| ObjectDrag::ShapeHandle { id: shape.id, key })
}

/// The shape under screen point `at` that a double-click changes: a curve or a TLC plate.
fn changed_by_double_click(editor: &ChemStructEditor, at: egui::Pos2, center: egui::Pos2) -> Option<u32> {
    let super::tools::Hit::Object(id) = editor.hit_at(at, center) else { return None };
    let shape = editor.molecule.object_by_id(id)?.as_shape()?;
    (shape.closed().is_some() || shape.lanes().is_some()).then_some(id)
}

/// Whether a double-click at screen point `at` is for a shape there.
pub(crate) fn takes_double_click(editor: &ChemStructEditor, at: egui::Pos2, center: egui::Pos2) -> bool {
    changed_by_double_click(editor, at, center).is_some()
}

/// A double-click at screen point `at` on a curve or a TLC plate ([`PageShape::double_click`]),
/// which becomes the selection, with its handles. Whether it changed something.
pub(crate) fn shape_double_click(editor: &mut ChemStructEditor, at: egui::Pos2, center: egui::Pos2) -> bool {
    let (id, key) = match shape_handle_at(editor, at, center) {
        Some(ObjectDrag::ShapeHandle { id, key }) => (id, Some(key)),
        _ => match changed_by_double_click(editor, at, center) {
            Some(id) => (id, None),
            None => return false,
        },
    };
    let to = editor.screen_to_mol(at, center);
    let Some(PageObject::Shape(s)) = editor.molecule.object_by_id_mut(id) else { return false };
    let changed = s.double_click(key, to);
    select_object(editor, id);
    changed
}

/// Put a shape of `kind` from `from` to `to` on the page, leaving it the selection.
pub(crate) fn add_shape(editor: &mut ChemStructEditor, kind: ShapeKind, from: [f32; 2], to: [f32; 2]) {
    let shape = PageShape::new(kind, from, to, &editor.molecule);
    let id = editor.molecule.push_object(PageObject::Shape(shape));
    select_object(editor, id);
}

/// End a shape drawn by dragging from `from` to `to`. A drag too short to be one draws nothing,
/// but for a symbol, which has its own size.
pub(crate) fn finish_shape(editor: &mut ChemStructEditor, kind: ShapeKind, from: [f32; 2], to: [f32; 2]) {
    let long = (to[0] - from[0]).hypot(to[1] - from[1]) >= DEFAULT_BOND_LENGTH * 0.25;
    if long || matches!(kind, ShapeKind::Symbol(_)) {
        add_shape(editor, kind, from, to);
    }
}

/// Where a symbol for atom `id` goes: beside it, in the middle of the widest gap between its
/// bonds, the hydrogens of its label and the symbols it has, and along which way it lies (square
/// to the way there).
pub(crate) fn beside_atom(editor: &ChemStructEditor, id: u32) -> Option<[[f32; 2]; 2]> {
    use crate::molecule::depict;
    use std::f32::consts::{FRAC_PI_2, PI, TAU};
    let mol = &editor.molecule;
    let at = mol.atom_by_id(id)?.pos;
    let labelled = depict::should_show_label(mol, id);
    // From the middle of a letter to clear of it; a carbon's vertex has none.
    let away = if labelled { 0.95 } else { 0.55 };
    let way = |p: [f32; 2]| (p[1] - at[1]).atan2(p[0] - at[0]);
    let mut taken: Vec<f32> = mol
        .neighbor_atom_ids(id)
        .into_iter()
        .filter(|n| !depict::is_folded_h(mol, *n))
        .filter_map(|n| Some(way(mol.atom_by_id(n)?.pos)))
        .collect();
    if labelled && depict::displayed_h_count(mol, id) > 0 {
        let mirrored = depict::atom_label(mol, mol.atom_by_id(id)?).mirrored;
        taken.push(if mirrored { PI } else { 0.0 });
    }
    taken.extend(mol.page_shapes().filter_map(|s| s.bounds()).filter_map(|[a, b]| {
        let p = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
        let small = (b[0] - a[0]).max(b[1] - a[1]) < DEFAULT_BOND_LENGTH;
        (small && (p[0] - at[0]).hypot(p[1] - at[1]) < away * 1.5).then(|| way(p))
    }));
    taken.iter_mut().for_each(|a| *a = a.rem_euclid(TAU));
    taken.sort_by(f32::total_cmp);
    // Each gap with the way through its middle; with nothing there, up.
    let gaps = taken.iter().enumerate().map(|(k, &a)| {
        let next = taken.get(k + 1).copied().unwrap_or(taken[0] + TAU);
        (next - a, a + (next - a) / 2.0)
    });
    // Of gaps as wide, the one farthest up.
    let widest = gaps.reduce(|a, b| {
        let higher = b.1.sin() < a.1.sin() - 1e-3;
        if b.0 > a.0 + 1e-3 || (b.0 > a.0 - 1e-3 && higher) { b } else { a }
    });
    let angle = widest.map_or(-FRAC_PI_2, |g| g.1);
    let (sin, cos) = angle.sin_cos();
    let from = [at[0] + cos * away, at[1] + sin * away];
    Some([from, [from[0] - sin, from[1] + cos]])
}

/// Move page objects `ids` by `delta`. A bracket stands where its atoms are, so moving it
/// moves them, except those in `moved` (which the caller moves itself).
fn move_objects(
    editor: &mut ChemStructEditor,
    ids: &std::collections::HashSet<u32>,
    delta: [f32; 2],
    moved: &std::collections::HashSet<u32>,
) {
    let mut atoms: std::collections::HashSet<u32> = std::collections::HashSet::new();
    for o in &mut editor.molecule.objects {
        if ids.contains(&o.id()) {
            o.translate(delta);
            if let PageObject::Bracket(b) = o {
                atoms.extend(b.atoms.iter().copied().filter(|a| !moved.contains(a)));
            }
        }
    }
    for a in &mut editor.molecule.atoms {
        if atoms.contains(&a.id) {
            a.pos[0] += delta[0];
            a.pos[1] += delta[1];
        }
    }
}

/// End an arrow drawn by dragging from `tail` to `head`. A drag too short to give it a direction
/// draws nothing.
pub(crate) fn finish_arrow(editor: &mut ChemStructEditor, tail: [f32; 2], head: [f32; 2], kind: ArrowKind) {
    let (dx, dy) = (head[0] - tail[0], head[1] - tail[1]);
    if (dx * dx + dy * dy).sqrt() >= DEFAULT_BOND_LENGTH * 0.25 {
        editor.molecule.add_arrow(tail, head, kind);
    }
}

// --- Keys ---

/// Open the label box on atom `atom_id`, its key having been pressed at event `index`.
pub(crate) fn open_label_edit(editor: &mut ChemStructEditor, ui: &egui::Ui, atom_id: u32, index: usize) {
    let current = editor.molecule.atom_by_id(atom_id).map(|a| a.element.clone()).unwrap_or_default();
    editor.label_edit = Some((atom_id, current));
    type_on_into_box(editor, ui, index);
}

/// Hand what is typed in this frame after event `index`, which has opened a box, on to that box.
pub(crate) fn type_on_into_box(editor: &mut ChemStructEditor, ui: &egui::Ui, index: usize) {
    // Whatever follows that key in this frame is the label's text, not more shortcuts. The
    // box first reads input next frame, so it gets them then (ahead of any keystrokes an undo
    // chord already handed on: they came later).
    let mut carry = keystrokes_after(ui, index);
    carry.append(&mut editor.carried_keys);
    editor.carried_keys = carry;
    if !editor.carried_keys.is_empty() {
        ui.ctx().request_repaint();
    }
}

/// Write `typed`, the text of the label box, over each of `atoms`. Nothing typed changes nothing.
///
/// What is written over is the label as it is drawn, so a hydrogen folded into it goes too where the
/// new one does not fold it: `OMe` over an OH is not an OMe with a hydrogen beside it.
pub(crate) fn write_label(editor: &mut ChemStructEditor, atoms: &[u32], typed: &str) {
    use crate::molecule::depict::{subscript_counts, typed_ion};
    if typed.is_empty() {
        return;
    }
    let ion = typed_ion(typed);
    for &id in atoms {
        if let Some(a) = editor.molecule.atom_by_id_mut(id) {
            a.compound = None;
        }
        rewrite_atom(editor, id, |a| {
            if let Some((element, charge)) = &ion {
                // A lone ion (`Fe2+`) is the element with that charge, which the label then shows as
                // a superscript (Fe²⁺), not a count (Fe₂+).
                a.element = element.clone();
                a.charge = *charge;
            } else {
                // Counts typed as plain digits (`CH2OH`) are subscripts, as in a formula, and a
                // charge at the end a superscript.
                a.element = subscript_counts(typed);
            }
        });
    }
}

/// Write over atom `id` with `write`, and remove the hydrogens that were folded into its label if
/// the new one does not fold them.
fn rewrite_atom(editor: &mut ChemStructEditor, id: u32, write: impl FnOnce(&mut crate::molecule::Atom)) {
    use crate::molecule::depict::is_folded_h;
    let neighbors = editor.molecule.neighbor_atom_ids(id);
    let folded: Vec<u32> = neighbors.into_iter().filter(|&n| is_folded_h(&editor.molecule, n)).collect();
    let Some(a) = editor.molecule.atom_by_id_mut(id) else { return };
    write(a);
    for h in folded {
        if !is_folded_h(&editor.molecule, h) {
            editor.molecule.remove_atom(h);
            editor.selected_atoms.remove(&h);
            if editor.hotspot_atom == Some(h) {
                editor.hotspot_atom = Some(id);
            }
        }
    }
}

/// Make `atom` the element `element`, with no charge, as an element key does ([`write_element`]):
/// what a click on it does with the Bond tool where the two differ. Its bonds stay, and so do the
/// hydrogens in its label that the new element has room for.
pub(crate) fn replace_element(editor: &mut ChemStructEditor, atom: u32, element: &str) {
    rewrite_atom(editor, atom, |a| write_element(a, element, 0));
    editor.hotspot_atom = Some(atom);
}

/// Write an element and its charge over what `atom` was, a label (`NO_2`, `Ph`) included.
fn write_element(atom: &mut crate::molecule::Atom, element: &str, charge: i8) {
    atom.element = element.to_owned();
    atom.charge = charge;
}

/// The hover state [`ChemStructEditor::show`] sets each frame.
#[derive(Clone, Copy)]
pub(crate) struct Hover {
    atom: Option<u32>,
    bond: Option<u32>,
    object: Option<u32>,
    /// The pointer in molecule coordinates, if one is over the canvas. With none,
    /// `last_mouse_mol` is the keyboard's insertion cursor, which the arrows move, and is left be.
    mouse_mol: Option<[f32; 2]>,
    /// The atom is one the last key drew, not one under the pointer.
    held: bool,
}

impl Hover {
    pub(crate) fn of(editor: &ChemStructEditor) -> Self {
        Self {
            atom: editor.hovered_atom,
            bond: editor.hovered_bond,
            object: editor.hovered_object,
            mouse_mol: editor.pointer_active.then_some(editor.last_mouse_mol),
            held: editor.onward_atom(editor.hover_screen).is_some(),
        }
    }

    /// Whether the drawing still has all that this is on.
    fn is_there(&self, mol: &crate::molecule::Molecule) -> bool {
        self.atom.is_none_or(|id| mol.atom_by_id(id).is_some())
            && self.bond.is_none_or(|id| mol.bond_by_id(id).is_some())
            && self.object.is_none_or(|id| mol.object_by_id(id).is_some())
    }

    /// Put this hover back, for the pointer `at`. If what it is on has gone (a key deleted it),
    /// the hover is on what is there now, as it will be in the next frame. So it is where a key
    /// has drawn something for the next to build on, or has let go of that.
    pub(crate) fn restore(self, editor: &mut ChemStructEditor, at: Option<egui::Pos2>, center: egui::Pos2) {
        if self.held || editor.onward_atom(at).is_some() || !self.is_there(&editor.molecule) {
            editor.hover_at(at, center);
            return;
        }
        editor.hovered_atom = self.atom;
        editor.hovered_bond = self.bond;
        editor.hovered_object = self.object;
        editor.hover_screen = at;
        editor.pointer_active = self.mouse_mol.is_some();
        if let Some(mouse_mol) = self.mouse_mol {
            editor.last_mouse_mol = mouse_mol;
        }
    }
}

/// Point the hover state at where the pointer was when the key at event `index` was pressed.
///
/// [`ChemStructEditor::show`] hit-tests once a frame, where the pointer ends up; a key pressed
/// before the pointer moved on (or left the canvas) in the same frame must act where the pointer
/// was then. `end_pointer` and `end_hover` are where the frame ends and the hover there.
pub(crate) fn hover_at_key(
    editor: &mut ChemStructEditor,
    ui: &egui::Ui,
    response: &egui::Response,
    center: egui::Pos2,
    index: usize,
    end_pointer: Option<egui::Pos2>,
    end_hover: Hover,
) {
    let moved = ui.input(|i| {
        i.events.iter().take(index).rev().find_map(|e| match e {
            egui::Event::PointerMoved(p) => Some(Some(*p)),
            egui::Event::PointerGone => Some(None),
            _ => None,
        })
    });
    // With no pointer event ahead of the key, the pointer was where the last frame left it.
    let at = moved.unwrap_or(editor.pointer_screen).filter(|p| response.rect.contains(*p));
    if at == end_pointer {
        end_hover.restore(editor, at, center);
    } else {
        editor.hover_at(at, center);
    }
}

/// The direction an arrow key walks in, if `key` is one.
pub(crate) fn arrow_direction(key: &str) -> Option<(f32, f32)> {
    match key {
        "ArrowRight" => Some((1.0, 0.0)),
        "ArrowLeft" => Some((-1.0, 0.0)),
        "ArrowUp" => Some((0.0, -1.0)),
        "ArrowDown" => Some((0.0, 1.0)),
        _ => None,
    }
}

/// Arrow key navigation, auto-repeat included.
///
/// Plain arrow walks the hotspot atom to the neighbour in that direction. Shift+arrow instead
/// targets the *bond* to that neighbour ([`hotspot_bond`](ChemStructEditor::hotspot_bond)).
///
/// `shift` is the Shift state of the arrow press itself, not the frame's modifier state, which
/// is the one at the *end* of the frame.
pub(crate) fn walk_keyboard_target(editor: &mut ChemStructEditor, dx: f32, dy: f32, shift: bool) {
    match editor.hotspot_atom {
        Some(src_id) => {
            if let Some(next) = navigate_direction(&editor.molecule, src_id, dx, dy) {
                if shift {
                    editor.hotspot_bond = editor.molecule.bond_between(src_id, next).map(|b| b.id);
                } else {
                    editor.hotspot_atom = Some(next);
                    // A bond target from the old position would be stale and would
                    // silently steer the next bond key at the wrong bond.
                    editor.hotspot_bond = None;
                }
            }
        }
        // With no hotspot the arrows move the *insertion cursor* instead, so keyboard-only use
        // can place a separate component. Space/Tab drops the hotspot to get here.
        None => {
            editor.last_mouse_mol[0] += dx * DEFAULT_BOND_LENGTH;
            editor.last_mouse_mol[1] += dy * DEFAULT_BOND_LENGTH;
        }
    }
}

/// Press `key` on atom `atom_id` as one undo step, if it changes anything, with `target` as where
/// undo goes back to aiming. Returns whether it did. The keys then go on from the second attachment
/// position of what was drawn, if it has one.
pub(crate) fn press_on_atom(
    editor: &mut ChemStructEditor,
    atom_id: u32,
    key: &str,
    target: super::KeyboardTarget,
    aim: Aim,
) -> bool {
    let before = (editor.molecule.clone(), target);
    let (outcome, next) = dispatch_atom_key(editor, atom_id, key, aim);
    let modified = outcome != KeyOutcome::Nothing;
    if modified {
        push_undo_of(editor, before);
    }
    if let Some(next) = next {
        editor.go_on_from(next);
    }
    aim_ring_repeat(editor, outcome, key);
    modified
}

/// The selected atoms a key can be meant for all of, by id.
///
/// Left out are the hydrogens folded into a label, which nobody sees being selected, and the
/// atoms of a molecule that is selected whole. That is how a paste, a double-click and Ctrl+A
/// leave it, to be moved or turned as one thing: a key on one of its atoms means that atom, and
/// writing the same over all of them would only destroy it. (An atom on its own is not such a
/// molecule.)
pub(crate) fn selected_targets(editor: &ChemStructEditor) -> Vec<u32> {
    let mol = &editor.molecule;
    let drawn = |id: &u32| !crate::molecule::depict::is_folded_h(mol, *id);
    let mut left: std::collections::BTreeSet<u32> =
        editor.selected_atoms.iter().copied().filter(|&id| mol.atom_by_id(id).is_some()).filter(drawn).collect();
    let mut targets = Vec::new();
    while let Some(&seed) = left.first() {
        let molecule: Vec<u32> = mol.connected_atoms(seed).into_iter().filter(drawn).collect();
        let whole = molecule.len() > 1 && molecule.iter().all(|id| left.contains(id));
        for id in molecule {
            if left.remove(&id) && !whole {
                targets.push(id);
            }
        }
        // Whatever `connected_atoms` says, the seed is dealt with.
        left.remove(&seed);
    }
    targets.sort_unstable();
    targets
}

/// The atoms a key aimed at `atom_id` acts on: every one of [`selected_targets`] when it is one of
/// two or more, else only itself.
pub(crate) fn key_targets(editor: &ChemStructEditor, atom_id: u32) -> Vec<u32> {
    if editor.selected_atoms.len() >= 2 && editor.selected_atoms.contains(&atom_id) {
        let targets = selected_targets(editor);
        if targets.len() >= 2 && targets.contains(&atom_id) {
            return targets;
        }
    }
    vec![atom_id]
}

/// The atom the label box opens on for a selection of two or more when none is aimed at: the one
/// nearest the pointer.
pub(crate) fn nearest_selected_target(editor: &ChemStructEditor) -> Option<u32> {
    let targets = selected_targets(editor);
    let [x, y] = editor.last_mouse_mol;
    let far = |id: &u32| editor.molecule.atom_by_id(*id).map_or(f32::MAX, |a| (a.pos[0] - x).hypot(a.pos[1] - y));
    if targets.len() < 2 {
        return None;
    }
    targets.into_iter().min_by(|a, b| far(a).total_cmp(&far(b)))
}

/// Press `key` where the user aimed it, at `atom_id`: on every selected atom when it is one of them
/// ([`key_targets`]), as one undo step, else on it alone ([`press_on_atom`]).
///
/// It is all or one. Where what the key draws on one of the atoms would run into another atom,
/// the new parts of the others included (rings on two atoms of one ring, say), the key acts on
/// `atom_id` alone, as with nothing selected.
pub(crate) fn press_on_atoms(editor: &mut ChemStructEditor, atom_id: u32, key: &str, target: super::KeyboardTarget) {
    let targets = key_targets(editor, atom_id);
    if targets.len() < 2 || !press_on_each(editor, &targets, atom_id, key) {
        press_on_atom(editor, atom_id, key, target, Aim::User);
    }
}

/// Press `key` on each of `targets`, leaving the keyboard aimed at `aimed` among them, so that the
/// next key acts on all of them again. If it does nothing on one of them, or there is no room for
/// all, nothing is changed and the answer is false. The undo step is the caller's to take
/// ([`as_one_step`](super::tools::as_one_step)).
fn press_on_each(editor: &mut ChemStructEditor, targets: &[u32], aimed: u32, key: &str) -> bool {
    let untouched = (editor.molecule.clone(), editor.selected_atoms.clone(), editor.hotspot_atom);
    for &id in targets {
        let before = editor.molecule.clone();
        let pressed = dispatch_atom_key(editor, id, key, Aim::User).0 != KeyOutcome::Nothing;
        if !pressed || !grew_clear(&before, &editor.molecule, id) {
            (editor.molecule, editor.selected_atoms, editor.hotspot_atom) = untouched;
            return false;
        }
    }
    editor.hotspot_atom = Some(aimed);
    true
}

/// Whether what was drawn on atom `on` between `before` and `after` keeps clear of everything
/// that was there: bonded to nothing but `on`, on top of no atom and across no bond.
fn grew_clear(before: &crate::molecule::Molecule, after: &crate::molecule::Molecule, on: u32) -> bool {
    /// Atoms closer than this are on top of each other.
    const APART: f32 = DEFAULT_BOND_LENGTH / 2.0;
    use crate::molecule::{cleanup::segments_cross, depict::is_folded_h};
    use std::collections::{HashMap, HashSet};

    let old_atoms: HashSet<u32> = before.atoms.iter().map(|a| a.id).collect();
    let old_bonds: HashSet<u32> = before.bonds.iter().map(|b| b.id).collect();
    let (old, new): (Vec<_>, Vec<_>) = after.bonds.iter().partition(|b| old_bonds.contains(&b.id));
    if new.iter().any(|b| [b.begin, b.end].iter().any(|id| *id != on && old_atoms.contains(id))) {
        return false;
    }
    // The hydrogens folded into a label take no room of their own.
    let drawn: HashMap<u32, [f32; 2]> =
        after.atoms.iter().filter(|a| !is_folded_h(after, a.id)).map(|a| (a.id, a.pos)).collect();
    let near = |p: [f32; 2], q: [f32; 2]| (p[0] - q[0]).hypot(p[1] - q[1]) < APART;
    let on_top = drawn
        .iter()
        .filter(|(id, _)| !old_atoms.contains(id))
        .any(|(_, p)| drawn.iter().any(|(id, q)| *id != on && old_atoms.contains(id) && near(*p, *q)));
    let ends = |b: &crate::molecule::Bond| Some((*drawn.get(&b.begin)?, *drawn.get(&b.end)?));
    let old: Vec<_> = old.into_iter().filter(|b| b.begin != on && b.end != on).filter_map(ends).collect();
    let across = new.into_iter().filter_map(ends).any(|(p, q)| old.iter().any(|(r, s)| segments_cross(p, q, *r, *s)));
    !on_top && !across
}

/// Record `before`, the drawing as it was before the press just made and where the keyboard was
/// aiming, as an undo step.
fn push_undo_of(editor: &mut ChemStructEditor, (molecule, target): (crate::molecule::Molecule, super::KeyboardTarget)) {
    let after = std::mem::replace(&mut editor.molecule, molecule);
    editor.push_undo_aimed_at(target);
    editor.molecule = after;
}

/// Where the keyboard target goes after `key` drew `ring`, given as a walk round it from one end
/// of the bond it was drawn on to the other: the first bond round the ring on which `key` would
/// draw another. `None` if there is no such bond.
///
/// The bond a ring was drawn on has rings on both sides, so the target has to move on for the
/// next press to do anything. Always walking round the ring in the same sense is what makes that
/// a sheet: the first free bond in that sense is the one against what is already there, so the
/// rings wind round the first one in a spiral with no gaps, where the bond opposite would give a
/// ribbon one ring wide.
pub(crate) fn next_bond_round_ring(editor: &mut ChemStructEditor, ring: &[u32], key: &str) -> Option<u32> {
    let positions: Vec<[f32; 2]> =
        ring.iter().filter_map(|&id| editor.molecule.atom_by_id(id).map(|a| a.pos)).collect();
    let area: f32 = (0..positions.len())
        .map(|i| {
            let (p, q) = (positions[i], positions[(i + 1) % positions.len()]);
            p[0] * q[1] - q[0] * p[1]
        })
        .sum();
    let mut walk = ring.to_vec();
    if area < 0.0 {
        walk.reverse();
    }

    let bonds: Vec<u32> =
        walk.windows(2).filter_map(|pair| editor.molecule.bond_between(pair[0], pair[1]).map(|b| b.id)).collect();
    bonds.into_iter().find(|&bond| would_draw_ring(editor, bond, key))
}

/// Whether `key` on `bond_id` would draw a ring. Asking the press itself means the answer cannot
/// differ from what the press then does.
fn would_draw_ring(editor: &mut ChemStructEditor, bond_id: u32, key: &str) -> bool {
    try_press(editor, |editor| dispatch_bond_key(editor, bond_id, key))
}

/// [`would_draw_ring`], for `key` on atom `atom_id`.
fn would_draw_ring_at_atom(editor: &mut ChemStructEditor, atom_id: u32, key: &str) -> bool {
    editor.molecule.atom_by_id(atom_id).is_some()
        && try_press(editor, |editor| dispatch_atom_key(editor, atom_id, key, Aim::Repeat).0)
}

/// Whether `press` adds a ring, leaving everything as it found it.
fn try_press(editor: &mut ChemStructEditor, press: impl FnOnce(&mut ChemStructEditor) -> KeyOutcome) -> bool {
    let molecule = editor.molecule.clone();
    let selected = editor.selected_atoms.clone();
    let target = editor.hotspot_atom;
    let bonds = molecule.bonds.len();
    let drawn = matches!(press(editor), KeyOutcome::RingDrawn(_)) && editor.molecule.bonds.len() > bonds;
    editor.molecule = molecule;
    editor.selected_atoms = selected;
    editor.hotspot_atom = target;
    drawn
}

/// After `key` drew a ring from an atom, work out where pressing it again should go on from.
///
/// The press has left the hotspot on the ring's last atom, and that is where the arrows walk on
/// from. But it can be an existing atom the ring merged with, a ring-fusion atom with rings all
/// round it, on which the next press would do nothing. As on a bond ([`next_bond_round_ring`]) the
/// target has to move on for repeated presses to go on drawing, so the same key straight after
/// acts on the last atom of the ring where it can ([`RingRepeat`](super::RingRepeat)).
///
/// That is the hotspot itself where it can, and it is still a repeat: the press only left the
/// hotspot there, so the next one is not the user pointing at that atom ([`Aim`]).
///
/// With the pointer resting on the canvas the atom to go on from is marked, for any key to act on
/// ([`Onward`](super::Onward)): then the mark and the hotspot are moved to where the ring goes.
fn aim_ring_repeat(editor: &mut ChemStructEditor, outcome: KeyOutcome, key: &str) {
    let (KeyOutcome::RingDrawn(ring), Some(mut from)) = (outcome, editor.hotspot_atom) else {
        return;
    };
    let next =
        std::iter::once(from).chain(ring.iter().rev().copied()).find(|&id| would_draw_ring_at_atom(editor, id, key));
    if let (Some(atom), true) = (next, editor.onward.is_some()) {
        editor.go_on_from(atom);
        from = atom;
    }
    editor.ring_repeat = next.map(|atom| super::RingRepeat { key: key.to_string(), from, atom });
}

/// The atom this press of `key` is the repeat of a ring press on, if it is one. Any press but a
/// chord ends the repeat, so an arrow or another key finds the hotspot as the ring left it, and
/// Ctrl+Z does not spend the repeat it has just put back.
pub(crate) fn take_ring_repeat(editor: &mut ChemStructEditor, key: &str) -> Option<u32> {
    editor
        .ring_repeat
        .take()
        .filter(|r| r.key == key && editor.hotspot_atom == Some(r.from))
        .map(|r| r.atom)
        .filter(|&id| editor.molecule.atom_by_id(id).is_some())
}

// --- Config-driven dispatch ---

/// What `key` does to atom `atom_id`, and the atom the next key is to go on from, if what it drew
/// has a second attachment position ([`Fragment::next_attach`](crate::molecule::fragment::Fragment::next_attach);
/// a chain has its far end).
fn dispatch_atom_key(editor: &mut ChemStructEditor, atom_id: u32, key: &str, aim: Aim) -> (KeyOutcome, Option<u32>) {
    let actions: Vec<AtomAction> = editor
        .config
        .atom_shortcuts
        .iter()
        .filter(|s| s.key == key && !s.ctrl && !s.alt)
        .map(|s| s.action.clone())
        .collect();

    for action in &actions {
        let resolved = editor.config.atom_action_to_fragment(action);
        if let Some(resolved) = resolved {
            return apply_atom_action(editor, atom_id, resolved, aim);
        }
    }
    (KeyOutcome::Nothing, None)
}

/// How a press came to be on the atom it is on.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Aim {
    /// The user pointed at it, with the mouse or the arrows.
    User,
    /// It is the same ring key again, going on from where the last ring left off. That can be a
    /// saturated atom the ring went through, which nobody asked to change.
    Repeat,
}

/// What a key did to the atom or bond it was pressed on.
#[derive(PartialEq)]
pub(crate) enum KeyOutcome {
    /// Nothing changed: no such key, or no room for what it draws.
    Nothing,
    /// The target was edited, or something with no ring through it was drawn on it.
    Edited,
    /// A ring was drawn. On a bond: its atoms, walking round from one end of the bond to the
    /// other. On an atom: its atoms in the fragment's order.
    RingDrawn(Vec<u32>),
}

/// Whether `key` has a bond shortcut, whatever it then does on a given bond.
pub(crate) fn is_bond_key(editor: &ChemStructEditor, key: &str) -> bool {
    editor.config.bond_shortcuts.iter().any(|s| s.key == key && !s.ctrl && !s.alt)
}

/// Whether the configuration has a shortcut for `key` on an atom or a bond.
pub(crate) fn is_configured_key(editor: &ChemStructEditor, key: &str) -> bool {
    is_bond_key(editor, key) || editor.config.atom_shortcuts.iter().any(|s| s.key == key && !s.ctrl && !s.alt)
}

pub(crate) fn dispatch_bond_key(editor: &mut ChemStructEditor, bond_id: u32, key: &str) -> KeyOutcome {
    let actions: Vec<BondAction> = editor
        .config
        .bond_shortcuts
        .iter()
        .filter(|s| s.key == key && !s.ctrl && !s.alt)
        .map(|s| s.action.clone())
        .collect();

    for action in &actions {
        let outcome = apply_bond_action(editor, bond_id, action);
        if outcome != KeyOutcome::Nothing {
            return outcome;
        }
    }
    KeyOutcome::Nothing
}

// --- Action applicators ---

/// Whether `element` carries chemistry a skeleton fragment must not silently discard.
///
/// Carbon is the skeleton's own default, and hydrogen (or an isotope label for it) is a cap
/// rather than a structural position — everything else is information the user typed in and
/// expects to still be there afterwards.
fn is_heteroatom(element: &str) -> bool {
    !matches!(element, "C" | "H" | "D" | "T")
}

/// Apply `action` to an atom. A ring with nowhere to go at that atom leaves everything as it was.
/// Returns what [`dispatch_atom_key`] does.
fn apply_atom_action(
    editor: &mut ChemStructEditor,
    atom_id: u32,
    action: ResolvedAtomAction,
    aim: Aim,
) -> (KeyOutcome, Option<u32>) {
    let mut outcome = KeyOutcome::Edited;
    let mut next = None;
    match action {
        ResolvedAtomAction::InsertFragment(frag) => {
            // A single-atom fragment changes the element in place: Br on a C makes Br, not C-Br.
            if frag.atoms.len() == 1 && frag.bonds.is_empty() {
                if let Some(atom) = editor.molecule.atom_by_id_mut(atom_id) {
                    write_element(atom, &frag.atoms[0].element, frag.atoms[0].charge);
                }
                editor.hotspot_atom = Some(atom_id);
            } else {
                // `insert_fragment` merges the attach atom into the existing one by id only,
                // leaving its element and charge. Which element wins is decided here:
                //
                // - **Heteroatom-rooted** (OH, NH2, OMe, …): the root element *is* what the key
                //   means, so it overwrites (as `expand_label` does): 'o' on a C makes an O–H.
                // - **Carbon-rooted** (benzene, the ring keys, Et, Boc, …): a skeleton grown
                //   *from* the atom, so an existing heteroatom keeps its element and charge:
                //   `a` on an N is pyridine.
                //
                // Hydrogen is not kept: a terminal cap is never a ring vertex or chain atom.
                let before = editor.molecule.clone();
                let keep_existing = frag.atoms[frag.attach_idx].element == "C"
                    && editor.molecule.atom_by_id(atom_id).is_some_and(|a| is_heteroatom(&a.element));
                if !keep_existing {
                    let root_elem = frag.atoms[frag.attach_idx].element.clone();
                    let root_charge = frag.atoms[frag.attach_idx].charge;
                    if let Some(atom) = editor.molecule.atom_by_id_mut(atom_id) {
                        atom.element = root_elem;
                        atom.charge = root_charge;
                    }
                }

                // The fragment's first bond takes the place of a hydrogen it displaces.
                make_room_for_bond(editor, atom_id);
                // Detect best orientation: angle + flip to keep ring bulk away from existing bonds
                let (angle, flip) = editor.best_fragment_placement(atom_id, &frag);
                let on_ring = crate::molecule::fragment::ring_membership(&frag);
                let places = editor.molecule.fragment_placement(&frag, atom_id, angle, flip);
                let new_ids = if !on_ring[frag.attach_idx] {
                    editor.molecule.insert_fragment(&frag, atom_id, angle, flip)
                } else if let Some(new_ids) =
                    keep_existing.then(|| insert_keeping_carbons_sound(editor, &frag, atom_id, angle, flip)).flatten()
                {
                    new_ids
                } else {
                    let drawn = draw_ring_at_atom(editor, &frag, atom_id, angle, flip, aim);
                    let Some(atoms) = drawn else {
                        editor.molecule = before;
                        return (KeyOutcome::Nothing, None);
                    };
                    next = frag.next_attach().map(|i| atoms[i]);
                    outcome = KeyOutcome::RingDrawn(atoms.clone());
                    let mut new_ids: Vec<u32> = Vec::new();
                    for id in atoms {
                        if id != atom_id && !new_ids.contains(&id) {
                            new_ids.push(id);
                        }
                    }
                    new_ids
                };

                // The fragment's bonds are new bonds on the atom it landed on (and on any atom
                // it snapped onto), so group hydrogens there may have nowhere to sit: a ring off
                // an NH₂ nitrogen is pyridine, not a pentavalent N.
                let mut touched = vec![atom_id];
                touched.extend(new_ids.iter().copied());
                consume_group_h(editor, &touched);

                // The hotspot goes to the last new atom that still exists: `s` on a saturated
                // centre inserts an S–H whose hydrogen is consumed on the spot.
                if !new_ids.is_empty() {
                    let alive = new_ids.iter().rev().copied().find(|&id| editor.molecule.atom_by_id(id).is_some());
                    editor.hotspot_atom = Some(alive.unwrap_or(atom_id));
                }
                // Off its rings the fragment is where it was placed.
                if outcome == KeyOutcome::Edited && !new_ids.is_empty() {
                    let place = frag.next_attach().and_then(|i| places.get(i).copied());
                    next =
                        place.and_then(|p| editor.molecule.find_atom_near(p, crate::molecule::Molecule::SNAP_RADIUS));
                }
            }
        }
        ResolvedAtomAction::ExtendChain(n, _zigzag) => {
            next = extend_chain(editor, atom_id, n);
        }
        ResolvedAtomAction::ModifyCharge(delta) => {
            if let Some(atom) = editor.molecule.atom_by_id_mut(atom_id) {
                atom.charge = atom.charge.saturating_add(delta);
            }
        }
    }
    // Taken off again to make room, or hidden in a label, it is no place to go on from.
    let next = next.filter(|&id| {
        editor.molecule.atom_by_id(id).is_some() && !crate::molecule::depict::is_folded_h(&editor.molecule, id)
    });
    (outcome, next)
}

fn apply_bond_action(editor: &mut ChemStructEditor, bond_id: u32, action: &BondAction) -> KeyOutcome {
    match action {
        BondAction::Stereo { stereo } => {
            if let Some(bond) = editor.molecule.bond_by_id(bond_id) {
                // Cycle through stereo if same type pressed again
                let next = if bond.stereo == *stereo { BondStereo::None } else { stereo.clone() };
                // Under the pointer, a style with a direction starts at the atom nearer to it, as
                // where the Bond tool clicks. The keyboard's own target keeps the bond's direction.
                let turn = bond.order == BondOrder::Single
                    && is_directed(&next)
                    && editor.hovered_bond == Some(bond_id)
                    && nearer_bond_atom(editor, bond_id, editor.last_mouse_mol) == Some(bond.end);
                edit_bond_type(editor, bond_id, bond.order.clone(), next);
                if turn {
                    turn_bond_round(editor, bond_id);
                }
            }
            KeyOutcome::Edited
        }
        BondAction::Order { order } => {
            edit_bond_type(editor, bond_id, order.clone(), BondStereo::None);
            KeyOutcome::Edited
        }
        // Fuse ring onto the bond (bond becomes one edge of the ring)
        BondAction::Ring { ring } => fuse_ring_onto_bond(editor, bond_id, *ring),
        // Fuse a named fragment (e.g. benzene) onto the bond, sharing it as one edge.
        // Ignore unknown fragment names.
        BondAction::Fragment { fragment } => editor
            .config
            .resolve_fragment(fragment)
            .map_or(KeyOutcome::Nothing, |frag| fuse_fragment_onto_bond(editor, bond_id, &frag)),
    }
}

pub(crate) fn apply_selection_action(editor: &mut ChemStructEditor, action: &SelectionAction) {
    const STEP: f32 = DEFAULT_BOND_LENGTH;
    const ROTATE_DEG: f32 = std::f32::consts::PI / 12.0; // 15°

    let selected: Vec<u32> = editor.selected_atoms.iter().cloned().collect();
    if selected.is_empty() {
        return;
    }

    match action {
        SelectionAction::MoveRight => move_atoms(editor, &selected, [STEP, 0.0]),
        SelectionAction::MoveLeft => move_atoms(editor, &selected, [-STEP, 0.0]),
        SelectionAction::MoveUp => move_atoms(editor, &selected, [0.0, -STEP]),
        SelectionAction::MoveDown => move_atoms(editor, &selected, [0.0, STEP]),
        SelectionAction::RotateCW => rotate_atoms(editor, &selected, ROTATE_DEG),
        SelectionAction::RotateCCW => rotate_atoms(editor, &selected, -ROTATE_DEG),
    }
}

// --- Geometric helpers ---

/// Extend a chain of `n` carbons from `from_atom_id`, using best angle each step.
/// Snaps to existing atoms when the computed position is within SNAP_RADIUS. Returns the far end.
fn extend_chain(editor: &mut ChemStructEditor, from_atom_id: u32, n: usize) -> Option<u32> {
    let snap = crate::molecule::Molecule::SNAP_RADIUS;
    let mut current = from_atom_id;
    for _ in 0..n {
        make_room_for_bond(editor, current);
        let angle = editor.best_new_bond_angle(current);
        let new_pos = {
            let src = editor.molecule.atom_by_id(current).unwrap();
            [src.pos[0] + angle.cos() * DEFAULT_BOND_LENGTH, src.pos[1] + angle.sin() * DEFAULT_BOND_LENGTH]
        };
        let new_id = editor
            .molecule
            .find_atom_near(new_pos, snap)
            .unwrap_or_else(|| editor.molecule.add_atom("C".to_string(), new_pos, 0));
        if editor.molecule.add_bond(current, new_id, BondOrder::Single) != 0 {
            consume_group_h(editor, &[current, new_id]);
        }
        if new_id == current {
            break;
        } // guard: snapped to self
        current = new_id;
    }
    editor.hotspot_atom = Some(current);
    (current != from_atom_id).then_some(current)
}

/// Fuse an n-membered ring onto a bond, sharing that bond as one edge.
///
/// The polygon's side is the **shared bond's own length**, not [`DEFAULT_BOND_LENGTH`]: the new
/// ring keeps that edge, so it is the only side length for which the ring can be both regular
/// and closed.
///
/// The ring goes on the left of the bond's begin→end direction unless that side is taken, in
/// which case it goes on the other, as anything drawn on a bond does ([`fuse_on_bond`]).
fn fuse_ring_onto_bond(editor: &mut ChemStructEditor, bond_id: u32, n: usize) -> KeyOutcome {
    if n < 3 {
        return KeyOutcome::Nothing;
    }
    let frag = crate::molecule::fragment::Fragment::ring(n);
    // `Fragment::ring` lies on the right of its first edge, so its left is the mirror image.
    let left = true;
    let atoms = fuse_on_bond(editor, bond_id, &frag, Some(left), None);
    bond_key_outcome(&frag, atoms)
}

/// Fuse a named fragment onto a bond, sharing that bond as one edge.
///
/// With both sides of the bond free the fragment goes on the side away from the neighbours of the
/// bond's end atoms.
fn fuse_fragment_onto_bond(
    editor: &mut ChemStructEditor,
    bond_id: u32,
    frag: &crate::molecule::fragment::Fragment,
) -> KeyOutcome {
    let atoms = fuse_on_bond(editor, bond_id, frag, None, None);
    bond_key_outcome(frag, atoms)
}

/// What [`fuse_on_bond`] coming back with `atoms` amounts to.
fn bond_key_outcome(frag: &crate::molecule::fragment::Fragment, atoms: Option<Vec<u32>>) -> KeyOutcome {
    let Some(atoms) = atoms else {
        return KeyOutcome::Nothing;
    };
    let (attach, next) = (frag.attach_idx, (frag.attach_idx + 1) % frag.atoms.len());
    match crate::molecule::fragment::ring_through_bond(frag, attach, next) {
        Some(cycle) => KeyOutcome::RingDrawn(cycle.iter().map(|&i| atoms[i]).collect()),
        None => KeyOutcome::Edited,
    }
}

/// [`insert_fragment`](crate::molecule::Molecule::insert_fragment), for a ring grown from a
/// heteroatom, taken back if a carbon cannot hold it. Returns the atoms it added.
///
/// How many bonds a heteroatom should have is the user's to judge: a ring grown from an N with a
/// hydrogen they placed themselves over-bonds that N, and the warning is the right answer, so the
/// bonds are left as the fragment draws them. A carbon has no such latitude.
fn insert_keeping_carbons_sound(
    editor: &mut ChemStructEditor,
    frag: &crate::molecule::fragment::Fragment,
    atom_id: u32,
    angle: f32,
    flip: bool,
) -> Option<Vec<u32>> {
    let before = editor.molecule.clone();
    let new_ids = editor.molecule.insert_fragment(frag, atom_id, angle, flip);
    let over_bonded =
        editor.molecule.atoms.iter().any(|a| a.element == "C" && is_over_bonded(&before, &editor.molecule, a.id));
    if over_bonded {
        editor.molecule = before;
        return None;
    }
    Some(new_ids)
}

/// Whether atom `id` has more bonds in `after` than it can hold and than it had in `before`.
fn is_over_bonded(before: &crate::molecule::Molecule, after: &crate::molecule::Molecule, id: u32) -> bool {
    let was = before.valence_excess(id);
    after.valence_excess(id).is_some_and(|excess| excess > 0 && was.is_none_or(|old| excess > old))
}

/// Draw a fragment whose attach atom is on one of its rings at atom `atom_id`, placed by `angle`
/// and `flip` if that can be drawn soundly and on one of the atom's bonds otherwise. Returns the
/// atom each fragment atom became, or `None`, with the bonds as they were, if the ring has nowhere
/// to go at this atom.
///
/// A ring drawn at an atom usually lands on what is there. A vertex beside the attach atom that
/// comes down on a neighbour means the ring lies along that bond, which makes this the same act as
/// pressing the key on the bond, and it gets the same answers: whether it fits, and which double
/// bonds the system ends up with. With nothing beside it the ring stands on the atom alone. That
/// takes two new bonds, which an atom with three already (a ring-fusion carbon) has no room for,
/// but such an atom may still have a bond with a free side.
///
/// `aim` says whether the user pointed at the atom, which is what lets a ring at a saturated atom
/// give it a double bond (see [`draw_fragment_on`]).
fn draw_ring_at_atom(
    editor: &mut ChemStructEditor,
    frag: &crate::molecule::fragment::Fragment,
    atom_id: u32,
    angle: f32,
    flip: bool,
    aim: Aim,
) -> Option<Vec<u32>> {
    let aimed = (aim == Aim::User).then_some(atom_id);
    let attach = frag.attach_idx;
    let positions = editor.molecule.fragment_placement(frag, atom_id, angle, flip);
    if positions.is_empty() {
        return None;
    }

    let on_ring = crate::molecule::fragment::ring_membership(frag);
    let beside: Vec<usize> = frag
        .bonds
        .iter()
        .filter_map(|b| match (b.begin == attach, b.end == attach) {
            (true, _) => Some(b.end),
            (_, true) => Some(b.begin),
            _ => None,
        })
        .filter(|&i| on_ring[i])
        .collect();
    let along_bonds: Vec<(usize, u32)> = beside
        .into_iter()
        .filter_map(|i| {
            let neighbour = editor.molecule.fusion_snap(positions[i])?;
            editor.molecule.bond_between(atom_id, neighbour).map(|_| (i, neighbour))
        })
        .collect();

    let drawn = if along_bonds.is_empty() {
        draw_unless_over_bonded(editor, frag, &positions, &[(attach, atom_id)], aimed)
    } else {
        along_bonds.into_iter().find_map(|(i, neighbour)| {
            let shared = (atom_id, neighbour);
            fuse_at(editor, frag, &positions, (attach, i), shared, aimed)
        })
    };
    if drawn.is_some() {
        return drawn;
    }

    let bonds: Vec<u32> = editor.molecule.bonds_for_atom(atom_id).iter().map(|b| b.id).collect();
    bonds.into_iter().find_map(|bond| fuse_on_bond(editor, bond, frag, None, aimed))
}

/// Draw `frag` on a bond, its attach edge (`attach_idx` → next) mapped onto the bond's endpoints
/// by a similarity transform (translation + rotation + uniform scale), on the mirror side `flip`
/// if given and on the side clear of the bond's neighbours otherwise.
///
/// Those are preferences; whether a side works is decided by asking whether the fragment fits
/// there ([`Molecule::fusion_fits`](crate::molecule::Molecule::fusion_fits)), not by clearance:
/// a hexagon on a bond beside a ring-fusion atom has a vertex exactly on an atom on *both*
/// sides, but on one of them the whole ring is already drawn.
///
/// If neither side fits, or the only ones that do would over-bond an atom, nothing changes.
/// Returns the atom each fragment atom became, or `None` if the fragment was not drawn. `aimed` is
/// as for [`draw_fragment_on`].
fn fuse_on_bond(
    editor: &mut ChemStructEditor,
    bond_id: u32,
    frag: &crate::molecule::fragment::Fragment,
    flip: Option<bool>,
    aimed: Option<u32>,
) -> Option<Vec<u32>> {
    let n = frag.atoms.len();
    if n < 2 {
        return None;
    }
    let attach = frag.attach_idx;
    let next = (attach + 1) % n;

    let (a_id, b_id) = {
        let bond = editor.molecule.bonds.iter().find(|b| b.id == bond_id)?;
        (bond.begin, bond.end)
    };
    let (pa, pb) = (editor.molecule.atom_by_id(a_id)?.pos, editor.molecule.atom_by_id(b_id)?.pos);

    // Raw fragment attach-edge endpoints.
    let p0 = frag.atoms[attach].pos;
    let p1 = frag.atoms[next].pos;
    let fdx = p1[0] - p0[0];
    let fdy = p1[1] - p0[1];
    let flen = (fdx * fdx + fdy * fdy).sqrt();
    if flen < 1e-6 {
        return None;
    }

    let bdx = pb[0] - pa[0];
    let bdy = pb[1] - pa[1];
    let blen = (bdx * bdx + bdy * bdy).sqrt();
    if blen < 1e-6 {
        return None;
    }

    let scale = blen / flen;
    // Rotation that takes the (normalized) fragment edge onto the (normalized) bond edge.
    let fang = fdy.atan2(fdx);
    let bang = bdy.atan2(bdx);

    // Transform a raw fragment point with the given handedness (flip = mirror across the edge).
    let transform = |p: [f32; 2], flip: bool| -> [f32; 2] {
        // Translate so p0 is at origin.
        let mut x = p[0] - p0[0];
        let mut y = p[1] - p0[1];
        // Optional reflection across the fragment edge axis: rotate edge to x-axis, flip y, rotate back.
        if flip {
            let (s, c) = (-fang).sin_cos();
            let rx = x * c - y * s;
            let ry = x * s + y * c;
            let ry = -ry;
            let (s2, c2) = fang.sin_cos();
            x = rx * c2 - ry * s2;
            y = rx * s2 + ry * c2;
        }
        // Scale + rotate from fragment edge angle to bond edge angle, then translate to pa.
        let dang = bang - fang;
        let (s, c) = dang.sin_cos();
        let sx = x * scale;
        let sy = y * scale;
        [pa[0] + sx * c - sy * s, pa[1] + sx * s + sy * c]
    };

    // Existing neighbor atom positions (excluding a_id/b_id themselves) to clear from.
    let mut neighbors: Vec<[f32; 2]> = Vec::new();
    for &nid in editor.molecule.neighbor_atom_ids(a_id).iter().chain(editor.molecule.neighbor_atom_ids(b_id).iter()) {
        if nid == a_id || nid == b_id {
            continue;
        }
        if let Some(at) = editor.molecule.atom_by_id(nid) {
            neighbors.push(at.pos);
        }
    }

    // Score a handedness by the minimum clearance of the fragment's non-edge atoms from neighbors.
    let clearance = |flip: bool| -> f32 {
        let mut min_clear = f32::MAX;
        for (i, fa) in frag.atoms.iter().enumerate() {
            if i == attach || i == next {
                continue;
            }
            let q = transform(fa.pos, flip);
            for nb in &neighbors {
                let dx = q[0] - nb[0];
                let dy = q[1] - nb[1];
                let d = (dx * dx + dy * dy).sqrt();
                if d < min_clear {
                    min_clear = d;
                }
            }
        }
        min_clear
    };

    let preferred = flip.unwrap_or_else(|| !neighbors.is_empty() && clearance(true) > clearance(false));

    [preferred, !preferred].into_iter().find_map(|flip| {
        let positions: Vec<[f32; 2]> = frag.atoms.iter().map(|fa| transform(fa.pos, flip)).collect();
        fuse_at(editor, frag, &positions, (attach, next), (a_id, b_id), aimed)
    })
}

/// Draw `frag` at `positions`, its `edge` being the bond `shared`, if it fits there and leaves no
/// atom over-bonded. Returns the atom each fragment atom became.
fn fuse_at(
    editor: &mut ChemStructEditor,
    frag: &crate::molecule::fragment::Fragment,
    positions: &[[f32; 2]],
    edge: (usize, usize),
    shared: (u32, u32),
    aimed: Option<u32>,
) -> Option<Vec<u32>> {
    if !editor.molecule.fusion_fits(frag, positions, edge, shared) {
        return None;
    }
    let positions = editor.molecule.fit_to_atoms(positions, edge, shared);
    let on_bond = [(edge.0, shared.0), (edge.1, shared.1)];
    draw_unless_over_bonded(editor, frag, &positions, &on_bond, aimed)
}

/// [`draw_fragment_on`], taken back if it leaves an atom with more bonds than it can hold.
fn draw_unless_over_bonded(
    editor: &mut ChemStructEditor,
    frag: &crate::molecule::fragment::Fragment,
    positions: &[[f32; 2]],
    on: &[(usize, u32)],
    aimed: Option<u32>,
) -> Option<Vec<u32>> {
    let before = editor.molecule.clone();
    let atoms = draw_fragment_on(editor, frag, positions, on, aimed);
    if atoms.iter().any(|&id| is_over_bonded(&before, &editor.molecule, id)) {
        editor.molecule = before;
        return None;
    }
    Some(atoms)
}

/// Add `frag` to the drawing at `positions` and settle the bond orders. `on` pairs the fragment
/// atoms that stand on an existing atom with that atom: one for a fragment on an atom, or the two
/// ends of the bond it shares. Returns the atom each fragment atom became. `aimed` is the atom the
/// user pointed at, if it was an atom.
///
/// Vertices on an existing atom merge with it, and bonds that coincide with existing ones are not
/// drawn again and keep their order: whatever the fragment says about them, those bonds are part
/// of a drawing that was consistent without it. The one exception is the shared edge of an
/// unsaturated fragment, which takes the fragment's order so that a benzene on a lone C=C is
/// fully alternating relative to it, and a benzene on a saturated bond with nothing else under it
/// is a whole one: that is how `5` and then `a` draws an indole.
fn draw_fragment_on(
    editor: &mut ChemStructEditor,
    frag: &crate::molecule::fragment::Fragment,
    positions: &[[f32; 2]],
    on: &[(usize, u32)],
    aimed: Option<u32>,
) -> Vec<u32> {
    let mut merged = false;
    let mut id_map: Vec<u32> = Vec::with_capacity(frag.atoms.len());
    for (i, fa) in frag.atoms.iter().enumerate() {
        id_map.push(if let Some(&(_, id)) = on.iter().find(|p| p.0 == i) {
            id
        } else if let Some(existing) = editor.molecule.fusion_snap(positions[i]) {
            merged = true;
            existing
        } else {
            editor.molecule.add_fragment_atom(fa.element.clone(), positions[i], fa.charge)
        });
    }

    let shared = match on {
        &[(_, u), (_, v)] => Some((u, v)),
        _ => None,
    };
    let is_shared = |u: u32, v: u32| shared == Some((u, v)) || shared == Some((v, u));
    let unsaturated = frag.bonds.iter().any(|b| b.order == BondOrder::Double);
    // The shared edge's original order, kept so the repair pass below can restore it.
    let shared_bond = shared.and_then(|(u, v)| editor.molecule.bond_between(u, v)).map(|b| (b.id, b.order.clone()));
    let on_ring = crate::molecule::fragment::ring_membership(frag);

    let mut new_ring_bonds: Vec<(u32, u32)> = Vec::new();
    let mut rewritten: Vec<u32> = Vec::new();
    for fb in &frag.bonds {
        let (u, v) = (id_map[fb.begin], id_map[fb.end]);
        if u == v {
            continue;
        }
        match editor.molecule.bond_between(u, v).map(|b| b.id) {
            Some(id) if is_shared(u, v) => {
                if let (true, Some(bond)) = (unsaturated, editor.molecule.bond_by_id_mut(id)) {
                    bond.order = fb.order.clone();
                }
            }
            Some(_) => merged = true,
            None => {
                editor.molecule.add_bond(u, v, fb.order.clone());
                if on_ring[fb.begin] && on_ring[fb.end] {
                    new_ring_bonds.push((u, v));
                }
            }
        }
    }

    // A fragment's bond orders describe a *free-standing* ring, so they know nothing about the
    // double bonds of what it lands on. Adopting them verbatim can leave a carbon with two double
    // bonds, and a ring sharing more than one bond has a pattern only the whole system can settle.
    //
    // A saturated fragment brings no double bonds to settle, and a fragment whose own pattern is
    // valid on a plain fusion keeps it.
    let clash = id_map.iter().any(|&id| {
        double_count(&editor.molecule, id) > 1 || editor.molecule.valence_excess(id).is_some_and(|excess| excess > 0)
    });
    if unsaturated && (merged || clash) {
        // The pre-existing bond was already consistent with the rest of the molecule; the
        // fragment has no standing to change it.
        if let Some((id, order)) = shared_bond
            && let Some(bond) = editor.molecule.bond_by_id_mut(id)
        {
            bond.order = order;
        }
        for &(u, v) in &new_ring_bonds {
            if let Some(id) = editor.molecule.bond_between(u, v).map(|b| b.id)
                && let Some(bond) = editor.molecule.bond_by_id_mut(id)
                // Never demote a triple bond: it is an explicit choice, not alternation.
                && bond.order == BondOrder::Double
            {
                bond.order = BondOrder::Single;
            }
        }
        // Trying the new bonds first, in fragment order, is the walk from one fusion atom to the
        // other that gives a ring fused on one edge its pattern.
        let ring_atoms: Vec<u32> = (0..id_map.len()).filter(|&i| on_ring[i]).map(|i| id_map[i]).collect();
        // A ring atom that was saturated stays so, and the ring takes what pattern it can around
        // it, unless the user pointed at that very atom.
        let mut saturated = editor.molecule.saturated_ring_atoms(&ring_atoms, &new_ring_bonds);
        saturated.retain(|&id| Some(id) != aimed);
        rewritten = editor.molecule.rekekulize(&ring_atoms, &new_ring_bonds, &saturated);
    }

    // Last, once every order has settled: the fused ring is new valence on the shared atoms, and
    // a rewrite on whatever it paired up, so any group hydrogen they no longer have room for goes.
    consume_group_h(editor, &id_map);
    consume_group_h(editor, &rewritten);
    id_map
}

/// How many double bonds `atom_id` currently carries.
fn double_count(mol: &crate::molecule::Molecule, atom_id: u32) -> usize {
    mol.bonds.iter().filter(|b| (b.begin == atom_id || b.end == atom_id) && b.order == BondOrder::Double).count()
}

/// Two neighbours whose directions are this close to the arrow's (in cosine) are a tie.
///
/// On the 30° grid the editor draws on, a tie is exact in theory: an arrow along a zigzag's
/// axis has a neighbour 60° to either side. In `f32` the two cosines differ by rounding, about
/// 1e-5, and by a different amount on each platform's maths library; this is well above that and
/// well below the 0.13 that separates two grid directions.
const DIRECTION_TIE: f32 = 1e-3;

/// Find the neighbor atom most in direction (dx, dy) from source.
///
/// Of two neighbours equally far from the arrow's direction ([`DIRECTION_TIE`]), the arrow
/// turns clockwise on screen (y grows downward): `ArrowRight` takes the lower, `ArrowLeft` the
/// upper, `ArrowUp` the right and `ArrowDown` the left one.
///
/// `pub(crate)` so the keyboard solver uses this very rule rather than a copy that could drift.
pub(crate) fn navigate_direction(mol: &crate::molecule::Molecule, src_id: u32, dx: f32, dy: f32) -> Option<u32> {
    let src = mol.atom_by_id(src_id)?;
    // (id, cosine to the arrow, how far clockwise of it)
    let candidates: Vec<(u32, f32, f32)> = mol
        .neighbor_atom_ids(src_id)
        .into_iter()
        .filter_map(|nid| {
            let n = mol.atom_by_id(nid)?;
            let ddx = n.pos[0] - src.pos[0];
            let ddy = n.pos[1] - src.pos[1];
            let len = (ddx * ddx + ddy * ddy).sqrt();
            if len < 0.001 {
                return None;
            }
            let (ux, uy) = (ddx / len, ddy / len);
            let dot = ux * dx + uy * dy;
            // (-dy, dx) is the arrow turned a quarter clockwise, with y downward.
            let clockwise = ux * -dy + uy * dx;
            if dot > 0.0 { Some((nid, dot, clockwise)) } else { None }
        })
        .collect();
    let best = candidates.iter().map(|c| c.1).fold(f32::NEG_INFINITY, f32::max);
    candidates
        .into_iter()
        .filter(|c| c.1 > best - DIRECTION_TIE)
        .max_by(|a, b| a.2.total_cmp(&b.2).then(b.0.cmp(&a.0)))
        .map(|(id, _, _)| id)
}

fn move_atoms(editor: &mut ChemStructEditor, ids: &[u32], delta: [f32; 2]) {
    for &id in ids {
        if let Some(atom) = editor.molecule.atom_by_id_mut(id) {
            atom.pos[0] += delta[0];
            atom.pos[1] += delta[1];
        }
    }
}

/// Centroid (molecule coords) of the current selection, or origin when empty.
pub(crate) fn selection_centroid(editor: &ChemStructEditor) -> [f32; 2] {
    let (mut cx, mut cy, mut n) = (0.0_f32, 0.0_f32, 0u32);
    for &id in &editor.selected_atoms {
        if let Some(a) = editor.molecule.atom_by_id(id) {
            cx += a.pos[0];
            cy += a.pos[1];
            n += 1;
        }
    }
    if n == 0 { [0.0, 0.0] } else { [cx / n as f32, cy / n as f32] }
}

/// Turn the selection (atoms and page objects) by `angle` about `pivot`. Only positions change:
/// a bond keeps its two atoms in their order, so a wedge keeps its narrow end.
pub(crate) fn rotate_selection(editor: &mut ChemStructEditor, pivot: [f32; 2], angle: f32) {
    let (sin_a, cos_a) = angle.sin_cos();
    for id in editor.selected_atoms.clone() {
        if let Some(atom) = editor.molecule.atom_by_id_mut(id) {
            let (dx, dy) = (atom.pos[0] - pivot[0], atom.pos[1] - pivot[1]);
            atom.pos = [pivot[0] + dx * cos_a - dy * sin_a, pivot[1] + dx * sin_a + dy * cos_a];
        }
    }
    for id in editor.selected_objects.clone() {
        if let Some(o) = editor.molecule.object_by_id_mut(id) {
            o.rotate_about(pivot, angle);
        }
    }
}

fn rotate_atoms(editor: &mut ChemStructEditor, ids: &[u32], angle: f32) {
    let (mut cx, mut cy) = (0.0_f32, 0.0_f32);
    let mut count = 0;
    for &id in ids {
        if let Some(a) = editor.molecule.atom_by_id(id) {
            cx += a.pos[0];
            cy += a.pos[1];
            count += 1;
        }
    }
    if count == 0 {
        return;
    }
    cx /= count as f32;
    cy /= count as f32;

    let (sin_a, cos_a) = angle.sin_cos();
    for &id in ids {
        if let Some(atom) = editor.molecule.atom_by_id_mut(id) {
            let dx = atom.pos[0] - cx;
            let dy = atom.pos[1] - cy;
            atom.pos = [cx + dx * cos_a - dy * sin_a, cy + dx * sin_a + dy * cos_a];
        }
    }
}

// --- Key-string helpers ---

/// A key pressed this frame, in the order the presses came.
pub(crate) struct PressedKey {
    /// See [`DrawingKey::key`].
    pub(crate) key: String,
    pub(crate) shift: bool,
    pub(crate) ctrl: bool,
    pub(crate) alt: bool,
    /// An auto-repeat of a key held down.
    pub(crate) repeat: bool,
    /// Where the press sits in this frame's `InputState::events`.
    pub(crate) index: usize,
}

/// Every drawing key pressed this frame ([`InputMap::drawing_key`]), auto-repeats included, each
/// with the modifiers held *at that press* (not the frame's final modifier state).
pub(crate) fn pressed_keys(ui: &egui::Ui, map: &dyn InputMap) -> Vec<PressedKey> {
    ui.input(|i| {
        let pressed = i.events.iter().enumerate().filter_map(|(index, event)| match event {
            egui::Event::Key { key, pressed: true, modifiers, repeat, .. } => {
                let DrawingKey { key, shift, ctrl, alt } = map.drawing_key(*key, *modifiers)?;
                Some(PressedKey { key, shift, ctrl, alt, repeat: *repeat, index })
            }
            _ => None,
        });
        pressed.collect()
    })
}

/// The keystrokes (key and text events) after the press at `index` in this frame's events,
/// less the text the press itself typed.
fn keystrokes_after(ui: &egui::Ui, index: usize) -> Vec<egui::Event> {
    ui.input(|i| {
        // The press's own character (a `t`'s "t") comes after it, before the next press.
        let mut own_text = true;
        i.events
            .iter()
            .skip(index + 1)
            .filter(|e| match e {
                egui::Event::Key { pressed, .. } => {
                    own_text &= !*pressed;
                    true
                }
                egui::Event::Text(_) => !own_text,
                _ => false,
            })
            .cloned()
            .collect()
    })
}

// --- ExpandLabel ---

fn bonds_of_label(editor: &ChemStructEditor, atom_id: u32) -> crate::label_chain::Bonds {
    let bonds = crate::label_chain::expanded::bonds_of(&editor.molecule, &[atom_id].into());
    bonds.get(&atom_id).copied().unwrap_or_default()
}

/// Why [`expand_label`] leaves the label of `atom_id` as it is; `None` when it does not, or there is no
/// such atom.
pub(crate) fn why_not_expanded(editor: &ChemStructEditor, atom_id: u32) -> Option<Unexpanded> {
    if let Some(c) = editor.molecule.compound_of_label(atom_id) {
        return editor.molecule.compound_structure(c.id).is_none().then_some(Unexpanded::Unknown);
    }
    let atom = editor.molecule.atom_by_id(atom_id)?;
    crate::label_chain::why_not_expanded(&editor.config, &atom.element, bonds_of_label(editor, atom_id), atom.charge)
}

/// Expand the labels among `atoms`, and note those that stay ([`ChemStructEditor::unexpanded_labels`]). A plain
/// element has nothing to expand.
pub(crate) fn expand_labels(editor: &mut ChemStructEditor, atoms: &[u32]) {
    editor.unexpanded_labels.clear();
    for &id in atoms {
        match why_not_expanded(editor, id) {
            None => {
                expand_label(editor, id);
            }
            Some(why) => {
                let label = editor.molecule.atom_by_id(id).map(|a| a.element.clone()).unwrap_or_default();
                let left = (label, why);
                let element = crate::molecule::elements::atomic_number(&left.0).is_some();
                if !element && !editor.unexpanded_labels.contains(&left) {
                    editor.unexpanded_labels.push(left);
                }
            }
        }
    }
    editor.unexpanded_label = editor.unexpanded_labels.first().map(|(label, _)| label.clone());
}

/// Replace an atom whose element text matches a known fragment name with the
/// full fragment structure, preserving all bonds to the rest of the molecule.
///
/// The label may also *chain* names (`MeOPh` = Me–O–Ph); see
/// [`label_chain`](crate::label_chain), which welds such a chain into one fragment so the
/// insertion below is the same either way.
pub(crate) fn expand_label(editor: &mut ChemStructEditor, atom_id: u32) -> bool {
    if editor.molecule.compound_of_label(atom_id).is_some() {
        return editor.expand_compound(atom_id);
    }
    let Some(atom) = editor.molecule.atom_by_id(atom_id) else { return false };
    let bonds = bonds_of_label(editor, atom_id);
    let expansion = crate::label_chain::expansion_with(&editor.config, &atom.element, bonds, atom.charge);
    let Ok(frag) = expansion else { return false };

    // Change attach atom's element to match fragment's root atom, whose charge has the label's in it
    let root_elem = frag.atoms[frag.attach_idx].element.clone();
    let root_charge = frag.atoms[frag.attach_idx].charge;
    if let Some(atom) = editor.molecule.atom_by_id_mut(atom_id) {
        atom.element = root_elem;
        atom.charge = root_charge;
    }

    // Pick direction & flip, then insert the fragment in-place
    let (angle, flip) = label_placement(editor, atom_id, &frag);
    let new_ids = editor.molecule.insert_fragment_apart(&frag, atom_id, angle, flip);

    // Same rule as the atom key that inserts a fragment: expanding "SiH3" onto a silicon that
    // already carries two bonds writes one hydrogen too many, and it is not one the user typed.
    let mut touched = vec![atom_id];
    touched.extend(new_ids);
    consume_group_h(editor, &touched);

    true
}

/// Where an expanded label's fragment goes: [`best_fragment_placement`], unless that lands one
/// of its atoms on an atom already drawn — then the nearest turn (in steps of 30°, either
/// way round, mirrored or not) that lands none.
///
/// `best_fragment_placement` lets a *ring* atom land on an existing one, because for a ring key
/// that is ring fusion. A label is a substituent: its phenyl landing on the ring next to it
/// (they share the 60° grid, so it does whenever the two are 60° apart) would silently merge
/// the two rings and lose atoms.
///
/// [`best_fragment_placement`]: ChemStructEditor::best_fragment_placement
fn label_placement(editor: &ChemStructEditor, atom_id: u32, frag: &crate::molecule::fragment::Fragment) -> (f32, bool) {
    let mol = &editor.molecule;
    let lands_on_an_atom = |angle: f32, flip: bool| {
        mol.fragment_placement(frag, atom_id, angle, flip).into_iter().enumerate().any(|(i, pos)| {
            i != frag.attach_idx && mol.find_atom_near(pos, crate::molecule::Molecule::SNAP_RADIUS).is_some()
        })
    };
    let (angle, flip) = editor.best_fragment_placement(atom_id, frag);
    if !lands_on_an_atom(angle, flip) {
        return (angle, flip);
    }
    for step in 1..=6 {
        for turn in [step as f32, -(step as f32)] {
            let candidate = super::normalize_angle(angle + turn * std::f32::consts::FRAC_PI_6);
            for mirrored in [flip, !flip] {
                if !lands_on_an_atom(candidate, mirrored) {
                    return (candidate, mirrored);
                }
            }
        }
    }
    (angle, flip)
}

/// If `key` names an element, drop a bare atom of it at the cursor (`last_mouse_mol`).
///
/// Applies to any fragment whose root (attach) atom is a heteroatom ("o" for OH, "n" for NH2,
/// halogens, …), and to a lone carbon ("c", "m") **only while there is no hotspot**, so a
/// structure can be started on an empty canvas. Multi-atom carbon-rooted fragments (chains,
/// benzene) always build from the hotspot.
///
/// **Requires a live pointer once a hotspot exists.** With the keyboard, `last_mouse_mol` is a
/// leftover, and placing there would strand each heteroatom as its own component; deferring
/// lets `dispatch_atom_key` retarget the hotspot instead. Space/Tab drops the hotspot when a
/// separate component really is wanted.
pub(crate) fn place_element_at_cursor(editor: &mut ChemStructEditor, key: &str) -> bool {
    if !editor.pointer_active && editor.hotspot_atom.is_some() {
        return false;
    }

    let actions: Vec<crate::config::AtomAction> = editor
        .config
        .atom_shortcuts
        .iter()
        .filter(|s| s.key == key && !s.ctrl && !s.alt)
        .map(|s| s.action.clone())
        .collect();

    for action in &actions {
        if let Some(crate::config::ResolvedAtomAction::InsertFragment(frag)) =
            editor.config.atom_action_to_fragment(action)
        {
            let root = &frag.atoms[frag.attach_idx];
            let is_single = frag.atoms.len() == 1 && frag.bonds.is_empty();
            if is_single || root.element != "C" {
                editor.push_undo();
                let new_id = editor.molecule.add_atom(root.element.clone(), editor.last_mouse_mol, root.charge);
                editor.hotspot_atom = Some(new_id);
                return true;
            }
        }
    }
    false
}

fn find_or_create_atom(editor: &mut ChemStructEditor, mol_pos: [f32; 2], center: egui::Pos2) -> u32 {
    // Screen-space snap (covers normal hover radius)
    let screen = editor.mol_to_screen(mol_pos, center);
    if let Some(id) = editor.hit_test_atom(screen, center) {
        return id;
    }
    // Molecular-coordinate snap (catches ring closures and overlapping atoms)
    if let Some(id) = editor.molecule.find_atom_near(mol_pos, crate::molecule::Molecule::SNAP_RADIUS) {
        return id;
    }
    editor.molecule.add_atom(editor.current_element.clone(), mol_pos, 0)
}

/// Whether `point` lies inside the closed `polygon` by the even-odd rule: what a lasso selects,
/// and what its fill ([`crate::render::egui::fill_mesh`]) covers.
pub(crate) fn is_point_in_polygon(point: egui::Pos2, polygon: &[egui::Pos2]) -> bool {
    if polygon.len() < 3 {
        return false;
    }
    let mut inside = false;
    let mut j = polygon.len() - 1;
    for i in 0..polygon.len() {
        let pi = polygon[i];
        let pj = polygon[j];
        if ((pi.y > point.y) != (pj.y > point.y)) && (point.x < (pj.x - pi.x) * (point.y - pi.y) / (pj.y - pi.y) + pi.x)
        {
            inside = !inside;
        }
        j = i;
    }
    inside
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{AtomAction, AtomShortcut};
    use crate::testkit::run_frame;

    /// Two neighbours 60° either side of an arrow are a tie, and the arrow turns clockwise on
    /// screen, however rounding leans: the same keys build the same structure on every platform.
    #[test]
    fn an_arrow_between_two_neighbours_turns_clockwise() {
        // (arrow, the neighbour it must take: +1 the one turned clockwise of it, -1 the other)
        for (dx, dy) in [(1.0_f32, 0.0_f32), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
            for lean in [0.0_f32, 1e-5, -1e-5] {
                let mut mol = crate::molecule::Molecule::default();
                let centre = mol.add_atom("C".into(), [0.0, 0.0], 0);
                let at = |turn: f32| {
                    let a = dy.atan2(dx) + turn;
                    [1.5 * a.cos(), 1.5 * a.sin()]
                };
                // With y downward a positive angle turns clockwise. The lean tips the cosines
                // one way or the other, as rounding does.
                let clockwise = mol.add_atom("C".into(), at(60f32.to_radians() + lean), 0);
                let counter = mol.add_atom("C".into(), at(-60f32.to_radians() + lean), 0);
                mol.add_bond(centre, counter, BondOrder::Single);
                mol.add_bond(centre, clockwise, BondOrder::Single);
                assert_eq!(
                    navigate_direction(&mol, centre, dx, dy),
                    Some(clockwise),
                    "arrow ({dx}, {dy}), lean {lean}"
                );
            }
        }
    }

    /// A label inside a fragment, written plainly in its file (TDP's `OC12H25` arms), comes out
    /// of the expansion with its counts as subscripts, as a label typed into the label box does.
    #[test]
    fn labels_inside_an_expanded_fragment_get_subscript_counts() {
        let mut editor = ChemStructEditor::default();
        let c = editor.molecule.add_atom("C".into(), [0.0, 0.0], 0);
        let g = editor.molecule.add_atom("TDP".into(), [1.5, 0.0], 0);
        editor.molecule.add_bond(c, g, BondOrder::Single);
        assert!(expand_label(&mut editor, g));
        let labels: Vec<&str> =
            editor.molecule.atoms.iter().map(|a| a.element.as_str()).filter(|e| e.contains("12")).collect();
        assert_eq!(labels, ["OC_{12}H_{25}"; 3]);
    }

    /// The aryl groups whose arms are themselves labels (TDP: three OC12H25; TTP: three TEG)
    /// expand onto a methyl: the ring is drawn, the arms stay labels, and the arms count as the
    /// atoms they stand for.
    #[test]
    fn aryl_groups_with_labelled_arms_expand() {
        use crate::reaction::MolecularFormula;
        for (name, arm, formula) in [("TDP", "OC12H25", "C43H80O3"), ("TTP", "TEG", "C28H50O12")] {
            let mut editor = ChemStructEditor::default();
            let c = editor.molecule.add_atom("C".into(), [0.0, 0.0], 0);
            let g = editor.molecule.add_atom(name.into(), [1.5, 0.0], 0);
            editor.molecule.add_bond(c, g, BondOrder::Single);
            assert!(expand_label(&mut editor, g), "{name} expands");
            // The arms' counts are subscripts, as in a label typed into the label box.
            let arm = crate::molecule::depict::subscript_counts(arm);
            let arms = editor.molecule.atoms.iter().filter(|a| a.element == arm).count();
            let carbons = editor.molecule.atoms.iter().filter(|a| a.element == "C").count();
            assert_eq!((arms, carbons), (3, 7), "{name}: a ring of six on the methyl, three {arm} arms");
            let after = MolecularFormula::of(&editor.molecule);
            assert!(
                after.unknown_elements().is_empty(),
                "{name}: every arm is understood: {:?}",
                after.unknown_elements()
            );
            assert_eq!(after.plain(), formula, "{name} on a methyl");
        }
    }

    /// Every built-in fragment, and every other spelling of one, counts as a label what it counts
    /// once expanded: the same formula and the same weight, whichever side its bond comes from.
    #[test]
    fn a_fragment_label_has_the_formula_of_its_expansion() {
        use crate::reaction::MolecularFormula;
        let config = crate::config::Config::embedded();
        let aliases = crate::label_chain::ALIASES.iter().map(|(alias, _)| alias.to_string());
        let names: Vec<String> = config.fragments.iter().map(|f| f.name.clone()).chain(aliases).collect();
        assert!(names.len() > 70, "{}", names.len());
        let mut wrong = Vec::new();
        for name in &names {
            for x in [1.5, -1.5] {
                let mut editor = ChemStructEditor::default();
                let c = editor.molecule.add_atom("C".into(), [0.0, 0.0], 0);
                let g = editor.molecule.add_atom(name.clone(), [x, 0.0], 0);
                editor.molecule.add_bond(c, g, BondOrder::Single);
                let label = MolecularFormula::of(&editor.molecule);
                assert!(expand_label(&mut editor, g), "{name} expands");
                let drawn = MolecularFormula::of(&editor.molecule);
                assert!(drawn.weight().is_some(), "{name}: {}", drawn.plain());
                if label != drawn {
                    wrong.push(format!("{name} at {x}: {} for {}", label.plain(), drawn.plain()));
                }
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// The order a digit is.
    fn order_of(digit: char) -> BondOrder {
        match digit {
            '1' => BondOrder::Single,
            '2' => BondOrder::Double,
            _ => BondOrder::Triple,
        }
    }

    /// The formula of a label is the one its drawing has once Expand has done all it can, or has no weight:
    /// for every built-in fragment and spelling and for many condensed labels, with every number and order
    /// of bonds, in brackets, and in one another.
    #[test]
    fn a_label_weighs_what_its_expansion_weighs_or_nothing() {
        use crate::reaction::MolecularFormula;
        let config = crate::config::Config::embedded();
        let mut labels: Vec<String> = config.fragments.iter().map(|f| f.name.clone()).collect();
        labels.extend(crate::label_chain::ALIASES.iter().map(|(alias, _)| alias.to_string()));
        // Heads with what hangs on them, once to three times; and these behind a CH2.
        for head in ["C", "CH", "CH2", "N", "NH", "O", "S", "SO2", "CO", "CO2", "PO", "Si"] {
            for tail in ["", "H", "Me", "Ph", "OMe", "Boc", "TDP", "F"] {
                for count in ["", "2", "3"] {
                    labels.extend([format!("{head}{tail}{count}"), format!("CH2{head}{tail}{count}")]);
                    labels.extend([format!("{head}({tail}){count}"), format!("{tail}{count}{head}")]);
                }
            }
        }
        labels.sort();
        labels.dedup();
        labels.retain(|l| crate::label_chain::expanded::is_label(l));
        assert!(labels.len() > 900, "{}", labels.len());

        /// What is wrong with `label`; and how often it was weighed.
        fn check(label: &str) -> (Vec<String>, usize) {
            let (mut wrong, mut weighed) = (Vec::new(), 0);
            let bonds = ["1", "11", "111", "2", "21", "3", "1111"];
            let cases = bonds.iter().flat_map(|orders| [0, 1, -1].map(|charge| (*orders, 1, charge)));
            for (orders, bracket, charge) in cases.chain([("1", 3, 0), ("11", 2, 0), ("11", 2, 1), ("1", 1, 2)]) {
                let mut editor = ChemStructEditor::default();
                let mol = &mut editor.molecule;
                let x = mol.add_atom(label.to_string(), [0.0, 0.0], charge);
                for (k, order) in orders.chars().enumerate() {
                    // Far off, or what is put in could land on them.
                    let (sin, cos) = (k as f32 * std::f32::consts::FRAC_PI_2).sin_cos();
                    let c = mol.add_atom("C".into(), [99.0 * cos, 99.0 * sin], 0);
                    mol.add_bond(x, c, order_of(order));
                }
                let around = mol.add_bracket(&[x].into(), crate::molecule::bracket::BracketUsage::MultipleGroup);
                let around = around.unwrap();
                let bracket_of = |mol: &mut crate::molecule::Molecule,
                                  change: &dyn Fn(&mut crate::molecule::Bracket)| {
                    if let Some(crate::molecule::PageObject::Bracket(b)) = mol.object_by_id_mut(around) {
                        change(b);
                    }
                };
                bracket_of(mol, &|b| b.label = bracket.to_string());
                let before = mol.clone();
                let counted = MolecularFormula::of(mol);
                assert_eq!(*mol, before, "the drawing is as it was");

                // Until there is nothing more to expand.
                let mut left;
                loop {
                    let known = editor.molecule.atoms.len();
                    left = !editor.expand_all_labels().is_empty();
                    let new: Vec<u32> = editor.molecule.atoms.iter().skip(known).map(|a| a.id).collect();
                    let more = !new.is_empty();
                    bracket_of(&mut editor.molecule, &|b| b.atoms.extend(&new));
                    if !more {
                        break;
                    }
                }
                let drawn = MolecularFormula::of(&editor.molecule);
                // What is made of the drawing elsewhere is the same, or it is refused. (Not asked of all: it takes
                // as long as the rest.)
                if bracket == 1 && ["1", "11", "2"].contains(&orders) && !label.starts_with("CH2") {
                    let net = |m: &crate::molecule::Molecule| m.atoms.iter().map(|a| a.charge as i32).sum::<i32>();
                    let same = |m: &crate::molecule::Molecule| {
                        MolecularFormula::of(m) == drawn && net(m) == net(&editor.molecule)
                    };
                    let whole = crate::label_chain::expanded_drawing(&before, &editor.config);
                    let laid_out = whole.endless.is_empty() && whole.left.is_empty() != left && same(&whole.molecule);
                    let owned = whole.molecule.atoms.iter().filter(|a| before.atom_by_id(a.id).is_none());
                    let traced = owned.clone().count() == whole.of_label.len()
                        && owned.into_iter().all(|a| whole.of_label.get(&a.id) == Some(&x));
                    let all: Vec<usize> = (0..before.atoms.len()).collect();
                    let named = match crate::naming::graph::expand(&before, &all, &editor.config) {
                        Ok(raw) => !left && same(&raw.to_molecule()),
                        Err(why) => left && why.starts_with("unknown label"),
                    };
                    if !(laid_out && traced && named) {
                        wrong.push(format!("{label} {orders} {charge:+}: {laid_out} {traced} {named}"));
                    }
                }
                let what = |of: &str| format!("{label} {orders} x{bracket} {charge:+}: {of}");
                let net: i32 = editor.molecule.atoms.iter().map(|a| a.charge as i32).sum();
                if net != charge as i32 {
                    wrong.push(what(&format!("a net charge of {net:+}")));
                }
                // The charge brings no hydrogen the label does not have, and takes none but for a bond too many.
                let expanded = editor.molecule.atom_by_id(x).unwrap().element != label;
                if charge != 0 && expanded && bracket == 1 {
                    let hydrogens = |f: &MolecularFormula| f.counts.iter().find(|(el, _)| el == "H").map_or(0, |h| h.1);
                    let own = hydrogens(&MolecularFormula::of_label(label).unwrap());
                    let around: usize = orders.chars().map(|o| 4 - o.to_digit(10).unwrap() as usize).sum();
                    let now = hydrogens(&drawn);
                    let spare = orders.chars().map(|o| o.to_digit(10).unwrap() as usize).sum::<usize>() - 1;
                    if now > own + around || now + spare < own + around {
                        wrong.push(what(&format!("{now} H for {own} and {around}")));
                    }
                }
                match counted.weight() {
                    Some(_) if counted == drawn => weighed += 1,
                    // Not weighed, and Expand leaves something of it.
                    None if left => {}
                    _ => wrong.push(what(&format!("{} for {}", counted.plain(), drawn.plain()))),
                }
            }
            (wrong, weighed)
        }
        let parts: Vec<(Vec<String>, usize)> = std::thread::scope(|scope| {
            let part = |labels: &[String]| labels.iter().map(|l| check(l)).collect::<Vec<_>>();
            let running: Vec<_> =
                labels.chunks(labels.len().div_ceil(8)).map(|l| scope.spawn(move || part(l))).collect();
            running.into_iter().flat_map(|r| r.join().unwrap()).collect()
        });
        let wrong: Vec<&String> = parts.iter().flat_map(|(wrong, _)| wrong).collect();
        assert!(wrong.is_empty(), "{}: {:#?}", wrong.len(), &wrong[..wrong.len().min(40)]);
        let weighed: usize = parts.iter().map(|(_, n)| n).sum();
        assert!(weighed > 2500, "{weighed}");
    }

    /// What a label stands for is new, however crowded it is where it comes: no atom of it is taken for one that is
    /// drawn, though it lands on one whichever way it is turned.
    #[test]
    fn what_a_label_stands_for_is_never_fused_to_the_drawing() {
        use crate::reaction::MolecularFormula;
        for (label, atoms) in [("Ph", 6), ("Tr", 19), ("TBDPS", 17), ("OMe", 2)] {
            let mut editor = ChemStructEditor::default();
            let x = editor.molecule.add_atom(label.into(), [0.0, 0.0], 0);
            for i in -9..=9 {
                for j in -9..=9 {
                    if (i, j) != (0, 0) {
                        editor.molecule.add_atom("O".into(), [i as f32 * 0.5, j as f32 * 0.5], 0);
                    }
                }
            }
            let near = editor.molecule.atoms.iter().find(|a| a.pos == [0.5, 0.0]).unwrap().id;
            editor.molecule.add_bond(x, near, BondOrder::Single);
            let (before, there) = (MolecularFormula::of(&editor.molecule), editor.molecule.atoms.len());
            assert!(expand_label(&mut editor, x));
            assert_eq!(MolecularFormula::of(&editor.molecule), before, "{label}");
            assert_eq!(editor.molecule.atoms.len(), there + atoms - 1, "{label}");
        }
    }

    /// The charge of a label is that of the atom Expand puts there, where that can have it with the bonds and
    /// the hydrogens there are; else the label stays, and why is told.
    #[test]
    fn the_charge_of_a_label_survives_its_expansion() {
        use crate::label_chain::Unexpanded::{Charge, NoRoom, Unknown};
        use crate::reaction::MolecularFormula;
        let on = |label: &str, charge: i8, orders: &str| {
            let mut editor = ChemStructEditor::default();
            let x = editor.molecule.add_atom(label.into(), [0.0, 0.0], charge);
            for (k, order) in orders.chars().enumerate() {
                let c = editor.molecule.add_atom("C".into(), [99.0, 99.0 * k as f32], 0);
                editor.molecule.add_bond(x, c, order_of(order));
            }
            let why = why_not_expanded(&editor, x);
            let done = expand_label(&mut editor, x);
            let mol = &editor.molecule;
            let root = mol.atom_by_id(x).unwrap();
            assert!(!mol.atoms.iter().any(|a| crate::molecule::depict::is_valence_invalid(mol, a.id)), "{label}");
            let net: i32 = mol.atoms.iter().map(|a| a.charge as i32).sum();
            assert_eq!((done, net), (why.is_none(), charge as i32), "{label} {charge:+} {orders}");
            (why, format!("{}{:+}", root.element, root.charge), MolecularFormula::of(mol).plain())
        };
        for (label, charge, orders, root, formula) in [
            ("NH2", 1, "11", "N+1", "C2H8N"),
            ("NMe2", 1, "11", "N+1", "C4H12N"),
            ("NHMe", 1, "11", "N+1", "C3H10N"),
            ("NH", 1, "111", "N+1", "C3H10N"),
            ("NMe3", 1, "1", "N+1", "C4H12N"),
            ("NH_3", 1, "1", "N+1", "CH6N"),
            ("PPh3", 1, "1", "P+1", "C19H18P"),
            ("NMe2", 1, "2", "N+1", "C3H8N"),
            ("OH", 1, "11", "O+1", "C2H7O"),
            ("OMe", 1, "11", "O+1", "C3H9O"),
            ("SMe", 1, "11", "S+1", "C3H9S"),
            ("BF3", -1, "1", "B-1", "CH3BF3"),
            ("BH2", -1, "11", "B-1", "C2H8B"),
            ("NH", -1, "1", "N-1", "CH4N"),
            ("CH2", 1, "1", "C+1", "C2H5"),
            ("CH2", -1, "1", "C-1", "C2H5"),
            ("CO", 1, "1", "C+1", "C2H3O"),
            // Alone, where the label is all of the ion.
            ("NMe4", 1, "", "N+1", "C4H12N"),
            ("NH4", 1, "", "N+1", "H4N"),
            ("Me", 1, "", "C+1", "CH3"),
            ("OMe", -1, "", "O-1", "CH3O"),
            ("OAc", -1, "", "O-1", "C2H3O2"),
            ("OH", -1, "", "O-1", "HO"),
            ("BF4", -1, "", "B-1", "BF4"),
            // The charge of the fragment's own atom is made up for: N+ and O- of a nitro group.
            ("NO2", -1, "", "N+0", "NO2"),
            ("N3", -1, "", "N-1", "N3"),
            // Its own charges stay as they are, of no matter to the label's.
            ("NO2", 0, "1", "N+1", "CH3NO2"),
            ("N3", 0, "1", "N+0", "CH3N3"),
            // A metal has no valence to go by.
            ("MgBr", 1, "", "Mg+1", "BrMg"),
        ] {
            assert_eq!(on(label, charge, orders), (None, root.into(), formula.into()), "{label} {charge:+} {orders}");
        }
        for (label, charge, orders, why) in [
            // No room for the charge, or a hydrogen too few to fill it.
            ("Ph", 1, "1", Charge),
            ("Me", 1, "1", Charge),
            ("NH2", 1, "1", Charge),
            ("NH2", -1, "11", Charge),
            ("OH", 1, "1", Charge),
            ("NO2", 1, "1", Charge),
            ("NO2", -1, "1", Charge),
            ("N3", 1, "1", Charge),
            ("Boc", -1, "1", Charge),
            ("EtPh", 1, "1", Charge),
            ("NMe", 1, "11", Charge),
            // No peroxide, which there would be room for.
            ("COOH", 1, "11", NoRoom),
            ("Ph", 0, "11", NoRoom),
            ("Ph", 1, "11", NoRoom),
            ("OMe", 0, "11", NoRoom),
            ("CH_3", 0, "11", NoRoom),
            ("NHBoc", 0, "11", NoRoom),
            ("NMe2", 0, "2", NoRoom),
            ("TDP", 0, "2", NoRoom),
            // Sulfur keeps its hydrogen, and has no valence of three.
            ("SH", 0, "11", NoRoom),
            ("PH2", 0, "11", NoRoom),
            ("Qq", 0, "11", Unknown),
            ("R", 1, "1", Unknown),
            ("CO", 0, "1", Unknown),
        ] {
            assert_eq!(on(label, charge, orders).0, Some(why), "{label} {charge:+} {orders}");
        }
        // A metal takes no hydrogen of a label it shares: it stays, rather than lose one.
        for (label, to, stays) in [
            ("OH", ["Pd", "Pd"], true),
            ("NH2", ["C", "Pd"], true),
            ("Me", ["Pd", "Pd"], true),
            ("CH2", ["C", "Pd"], false),
            ("NMe", ["Pd", "Pd"], false),
        ] {
            let mut editor = ChemStructEditor::default();
            let x = editor.molecule.add_atom(label.into(), [0.0, 0.0], 0);
            for (k, to) in to.into_iter().enumerate() {
                let c = editor.molecule.add_atom(to.into(), [99.0, 99.0 * k as f32], 0);
                editor.molecule.add_bond(x, c, BondOrder::Single);
            }
            let before = MolecularFormula::of(&editor.molecule);
            assert_eq!(why_not_expanded(&editor, x), stays.then_some(NoRoom), "{label}");
            expand_label(&mut editor, x);
            assert_eq!(MolecularFormula::of(&editor.molecule), before, "{label} on {to:?}");
        }
    }

    /// What there is where a label has more bonds than one: on the atom Expand puts there, if it has room
    /// for them; else the name alone, and no weight.
    #[test]
    fn a_label_counts_with_the_bonds_it_has() {
        use crate::reaction::MolecularFormula;
        let on = |label: &str, to: &str, charge: i8, orders: &str| {
            let mut m = crate::molecule::Molecule::default();
            let x = m.add_atom(label.into(), [0.0, 0.0], charge);
            for (k, order) in orders.chars().enumerate() {
                let c = m.add_atom(to.into(), [1.5, k as f32], 0);
                m.add_bond(x, c, order_of(order));
            }
            let f = MolecularFormula::of(&m);
            format!("{}{}", f.plain(), if f.weight().is_none() { " ?" } else { "" })
        };
        for (label, orders, formula) in [
            // The ring's atom has no room for two: this was C8H11.
            ("Ph", "11", "C2H6[Ph] ?"),
            ("Ph", "2", "CH2[Ph] ?"),
            ("TDP", "11", "C2H6[TDP] ?"),
            ("OMe", "11", "C2H6[OMe] ?"),
            ("CH_3", "11", "C2H6[CH3] ?"),
            ("NHBoc", "11", "C2H6[NHBoc] ?"),
            ("C14H29", "11", "C2H6[C14H29] ?"),
            ("OC12H25", "11", "C2H6[OC12H25] ?"),
            // These have.
            ("Bn", "11", "C9H12"),
            ("C12H25", "11", "C14H30"),
            ("CH2", "11", "C3H8"),
            ("NH", "11", "C2H7N"),
            ("O", "11", "C2H6O"),
            ("S", "11", "C2H6S"),
            ("SO2", "11", "C2H6O2S"),
            ("CO", "11", "C3H6O"),
            ("CO_2", "11", "C3H6O2"),
            ("CHMe", "11", "C4H10"),
            ("NBoc", "11", "C7H15NO2"),
            ("CH2CH2", "11", "C4H10"),
            ("C6H4", "11", "C8H10"),
            ("NHCO", "11", "C3H7NO"),
            ("CH", "111", "C4H10"),
            ("N", "111", "C3H9N"),
            ("CH2", "2", "C2H4"),
            ("NBoc", "2", "C6H11NO2"),
            ("O", "2", "CH2O"),
            ("PPh3", "2", "C19H17P"),
            ("CH", "3", "C2H2"),
            // Radicals and what is drawn without its charge are as they are written.
            ("CH2", "1", "C2H5"),
            ("CH", "11", "C3H7"),
            ("PPh3", "1", "C19H18P"),
        ] {
            assert_eq!(on(label, "C", 0, orders), formula, "{label} {orders:?}");
        }
        // The charge makes the room.
        assert_eq!(on("NH2", "C", 1, "11"), "C2H8N");
        assert_eq!(on("NMe2", "C", 1, "11"), "C4H12N");
        assert_eq!(on("NMe2", "C", 0, "11"), "C2H6[NMe2] ?");
        assert_eq!(on("OH", "C", 1, "11"), "C2H7O");
        assert_eq!(on("Ph", "C", 1, "11"), "C2H6[Ph] ?");
        // One without a place takes nothing from the label.
        assert_eq!(on("EtPh", "C", 1, "1"), "C9H12");
        assert_eq!(on("NH2", "C", 1, "1"), "CH5N");
        assert_eq!(on("NMe", "C", 1, "11"), "C3H9N");
        assert_eq!(on("Me", "C", 1, "11"), "C2H6[Me] ?");
        // A metal takes nothing of a ligand, however many bonds are drawn.
        for (label, formula) in [("OAc", "C2H3O2Pd2"), ("OH", "HOPd2"), ("Ph", "C6H5Pd2"), ("PPh2", "C12H10PPd2")] {
            assert_eq!(on(label, "Pd", 0, "11"), formula);
            assert!(!on(label, "PdCl", 0, "11").ends_with('?'), "{label}");
        }
    }

    /// Bond tool: dragging from an atom into empty space draws a bond to a new atom there.
    #[test]
    fn bond_tool_drag_from_atom_to_empty_space_creates_bonded_atom() {
        let ctx = egui::Context::default();
        let mut editor = ChemStructEditor::default();
        assert_eq!(editor.tool, crate::Tool::Bond);

        let screen_rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 480.0));
        let p1 = egui::pos2(300.0, 200.0);
        let p2 = egui::pos2(450.0, 280.0); // far from p1, empty space

        // Frame 1: press, then (frame 1b) release on empty canvas -> places the first atom
        // exactly at p1. Split across two frames: egui's click detection needs the release
        // to arrive in a later input batch than the press, like a real mouse click would.
        run_frame(&ctx, screen_rect, &mut editor, vec![egui::Event::PointerMoved(p1)]);
        run_frame(
            &ctx,
            screen_rect,
            &mut editor,
            vec![egui::Event::PointerButton {
                pos: p1,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: Default::default(),
            }],
        );
        run_frame(
            &ctx,
            screen_rect,
            &mut editor,
            vec![egui::Event::PointerButton {
                pos: p1,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: Default::default(),
            }],
        );
        assert_eq!(editor.molecule.atoms.len(), 1, "click on empty canvas should place one atom");
        let atom_id = editor.molecule.atoms[0].id;
        let pos_before = editor.molecule.atom_by_id(atom_id).unwrap().pos;

        // Frame 2: press down exactly on that atom.
        run_frame(
            &ctx,
            screen_rect,
            &mut editor,
            vec![egui::Event::PointerButton {
                pos: p1,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: Default::default(),
            }],
        );
        // Frame 3: drag out to p2 (well past any drag threshold).
        run_frame(&ctx, screen_rect, &mut editor, vec![egui::Event::PointerMoved(p2)]);
        // Frame 4: release at p2, in empty space.
        run_frame(
            &ctx,
            screen_rect,
            &mut editor,
            vec![egui::Event::PointerButton {
                pos: p2,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: Default::default(),
            }],
        );

        assert_eq!(editor.molecule.atoms.len(), 2, "dragging from an atom to empty space should create a new atom");
        assert_eq!(
            editor.molecule.bonds.len(),
            1,
            "dragging from an atom to empty space should bond it to the new atom"
        );
        let pos_after = editor.molecule.atom_by_id(atom_id).unwrap().pos;
        assert_eq!(pos_before, pos_after, "the source atom must stay put, not be moved by the drag");
    }

    /// Bond tool: a drag that *begins over empty canvas* runs the Select tool's rubber-band
    /// selection, creating and moving nothing.
    #[test]
    fn bond_tool_drag_from_empty_space_rubber_band_selects() {
        let ctx = egui::Context::default();
        let mut editor = ChemStructEditor::default();
        assert_eq!(editor.tool, crate::Tool::Bond);

        let screen_rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 480.0));
        let center = screen_rect.center();

        // Two atoms, far enough apart that a small marquee around one excludes the other.
        let a = editor.molecule.add_atom("C".to_string(), [0.0, 0.0], 0);
        let b = editor.molecule.add_atom("C".to_string(), [4.0, 0.0], 0);
        let a_screen = editor.mol_to_screen([0.0, 0.0], center);

        // A rectangular path around atom `a`. Every corner is >15px (NODE_HIT_RADIUS_PX) from
        // any atom, so the press begins in genuinely empty space.
        let corners = [
            a_screen + egui::vec2(-40.0, -40.0),
            a_screen + egui::vec2(40.0, -40.0),
            a_screen + egui::vec2(40.0, 40.0),
            a_screen + egui::vec2(-40.0, 40.0),
            a_screen + egui::vec2(-40.0, -40.0),
        ];

        // Move to the first corner, then press there (empty space).
        run_frame(&ctx, screen_rect, &mut editor, vec![egui::Event::PointerMoved(corners[0])]);
        run_frame(
            &ctx,
            screen_rect,
            &mut editor,
            vec![egui::Event::PointerButton {
                pos: corners[0],
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: Default::default(),
            }],
        );
        // Drag around the box, one move per frame, to build up the lasso polygon.
        for c in &corners[1..] {
            run_frame(&ctx, screen_rect, &mut editor, vec![egui::Event::PointerMoved(*c)]);
        }
        // Release to commit the selection.
        run_frame(
            &ctx,
            screen_rect,
            &mut editor,
            vec![egui::Event::PointerButton {
                pos: *corners.last().unwrap(),
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: Default::default(),
            }],
        );

        assert!(editor.selected_atoms.contains(&a), "atom inside the marquee should be selected");
        assert!(!editor.selected_atoms.contains(&b), "atom outside the marquee must not be selected");
        assert_eq!(editor.molecule.atoms.len(), 2, "rubber-band selection must not create atoms");
        assert!(editor.molecule.bonds.is_empty(), "rubber-band selection must not create bonds");
    }

    /// Bond tool: a drag that *begins on an atom* still draws a bond, not a marquee.
    #[test]
    fn bond_tool_drag_from_atom_still_draws_bond_after_marquee_support() {
        let ctx = egui::Context::default();
        let mut editor = ChemStructEditor::default();

        let screen_rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 480.0));
        let center = screen_rect.center();
        let a = editor.molecule.add_atom("C".to_string(), [0.0, 0.0], 0);
        let a_screen = editor.mol_to_screen([0.0, 0.0], center);
        let end = a_screen + egui::vec2(150.0, 80.0); // empty space, past the drag threshold

        run_frame(&ctx, screen_rect, &mut editor, vec![egui::Event::PointerMoved(a_screen)]);
        run_frame(
            &ctx,
            screen_rect,
            &mut editor,
            vec![egui::Event::PointerButton {
                pos: a_screen,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: Default::default(),
            }],
        );
        run_frame(&ctx, screen_rect, &mut editor, vec![egui::Event::PointerMoved(end)]);
        run_frame(
            &ctx,
            screen_rect,
            &mut editor,
            vec![egui::Event::PointerButton {
                pos: end,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: Default::default(),
            }],
        );

        assert_eq!(
            editor.molecule.atoms.len(),
            2,
            "dragging from an atom into empty space should create a bonded atom"
        );
        assert_eq!(editor.molecule.bonds.len(), 1, "and bond it to the source atom");
        assert!(editor.selected_atoms.is_empty(), "a bond-draw drag must not select anything");
        let _ = a;
    }

    /// Dragging from one existing atom onto another draws a bond between them (both atoms
    /// keep their own identity/position — this is a bond, not a merge).
    #[test]
    fn bond_tool_drag_from_atom_to_atom_creates_bond() {
        let ctx = egui::Context::default();
        let mut editor = ChemStructEditor::default();

        let screen_rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 480.0));
        let p1 = egui::pos2(300.0, 200.0);
        let p2 = egui::pos2(450.0, 280.0);

        // Place two atoms, one at p1 and one at p2.
        for p in [p1, p2] {
            run_frame(&ctx, screen_rect, &mut editor, vec![egui::Event::PointerMoved(p)]);
            run_frame(
                &ctx,
                screen_rect,
                &mut editor,
                vec![egui::Event::PointerButton {
                    pos: p,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: Default::default(),
                }],
            );
            run_frame(
                &ctx,
                screen_rect,
                &mut editor,
                vec![egui::Event::PointerButton {
                    pos: p,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: Default::default(),
                }],
            );
        }
        assert_eq!(editor.molecule.atoms.len(), 2);
        assert!(editor.molecule.bonds.is_empty());

        // Drag from the atom at p1 onto the atom at p2.
        run_frame(
            &ctx,
            screen_rect,
            &mut editor,
            vec![egui::Event::PointerButton {
                pos: p1,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: Default::default(),
            }],
        );
        run_frame(&ctx, screen_rect, &mut editor, vec![egui::Event::PointerMoved(p2)]);
        run_frame(
            &ctx,
            screen_rect,
            &mut editor,
            vec![egui::Event::PointerButton {
                pos: p2,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: Default::default(),
            }],
        );

        assert_eq!(editor.molecule.atoms.len(), 2, "both atoms must still exist — this bonds, it doesn't merge");
        assert_eq!(editor.molecule.bonds.len(), 1, "dragging atom-to-atom should draw exactly one bond");
    }

    /// Deleting with the Eraser tool is one undo step, like every other mutation.
    #[test]
    fn eraser_tool_delete_is_undoable() {
        let ctx = egui::Context::default();
        let mut editor = ChemStructEditor::default();
        let a = editor.molecule.add_atom("C".to_string(), [0.0, 0.0], 0);
        let b = editor.molecule.add_atom("C".to_string(), [1.5, 0.0], 0);
        editor.molecule.add_bond(a, b, BondOrder::Single);
        editor.tool = crate::Tool::Eraser;

        let screen_rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 480.0));
        let center = screen_rect.center();
        let p_a = editor.mol_to_screen([0.0, 0.0], center);

        run_frame(&ctx, screen_rect, &mut editor, vec![egui::Event::PointerMoved(p_a)]);
        run_frame(
            &ctx,
            screen_rect,
            &mut editor,
            vec![egui::Event::PointerButton {
                pos: p_a,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: Default::default(),
            }],
        );
        run_frame(
            &ctx,
            screen_rect,
            &mut editor,
            vec![egui::Event::PointerButton {
                pos: p_a,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: Default::default(),
            }],
        );

        assert_eq!(editor.molecule.atoms.len(), 1, "eraser click should delete the hovered atom");
        assert!(editor.undo(), "the delete must have pushed an undo snapshot");
        assert_eq!(editor.molecule.atoms.len(), 2, "undo should restore the deleted atom");
        assert_eq!(editor.molecule.bonds.len(), 1, "undo should restore its bond too");
    }

    /// Primary-button drag along `path` (press at the first point, release at the last), one
    /// pointer move per frame, with `modifiers` held throughout.
    fn primary_drag_along(editor: &mut ChemStructEditor, path: &[egui::Pos2], modifiers: egui::Modifiers) {
        let ctx = egui::Context::default();
        let screen_rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 480.0));
        let frame = |editor: &mut ChemStructEditor, events| {
            crate::testkit::run_frame_with_modifiers(&ctx, screen_rect, editor, events, modifiers);
        };
        let button =
            |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers };
        let (Some(&first), Some(&last)) = (path.first(), path.last()) else { return frame(editor, vec![]) };
        frame(editor, vec![egui::Event::PointerMoved(first)]);
        frame(editor, vec![button(first, true)]);
        for &p in &path[1..] {
            frame(editor, vec![egui::Event::PointerMoved(p)]);
        }
        frame(editor, vec![button(last, false)]);
    }

    /// The canvas center of the 640x480 test screen, where mol (0, 0) sits at the default view.
    const MID: egui::Pos2 = egui::pos2(320.0, 240.0);

    /// A drag path starting on the atom at `MID`: a few small steps, then well away over many
    /// frames.
    fn drag_path_from_mid() -> Vec<egui::Pos2> {
        let mut path = vec![MID, MID + egui::vec2(4.0, 2.0), MID + egui::vec2(8.0, 4.0)];
        path.extend((1..=10).map(|k| MID + egui::vec2(8.0 + 10.0 * k as f32, 4.0 + 5.0 * k as f32)));
        path
    }

    /// Select tool: dragging an atom moves it, and that move is one undo step — undo puts the
    /// atom back where it was, redo moves it again. The drag spans many frames; it must not
    /// leave a snapshot per frame behind.
    #[test]
    fn select_drag_of_an_atom_is_one_undo_step() {
        let mut editor = ChemStructEditor { tool: crate::Tool::Select, ..Default::default() };
        let a = editor.molecule.add_atom("C".to_string(), [0.0, 0.0], 0);
        let b = editor.molecule.add_atom("C".to_string(), [3.0, 0.0], 0);
        editor.molecule.add_bond(a, b, BondOrder::Single);
        let before = editor.molecule.clone();

        primary_drag_along(&mut editor, &drag_path_from_mid(), Default::default());

        let moved = editor.molecule.atom_by_id(a).unwrap().pos;
        assert_ne!(moved, [0.0, 0.0], "the drag moves the atom");
        assert_eq!(editor.molecule.atom_by_id(b).unwrap().pos, [3.0, 0.0], "an unselected neighbour stays");
        assert_eq!(editor.undo_stack.len(), 1, "one drag pushes exactly one undo snapshot");

        assert!(editor.undo(), "the move is undoable");
        assert_eq!(editor.molecule, before, "undo restores the pre-drag position");
        assert!(editor.redo(), "the move is redoable");
        assert_eq!(editor.molecule.atom_by_id(a).unwrap().pos, moved, "redo re-applies the move");
    }

    /// Select tool: dragging one atom of a multi-atom selection moves the whole selection, as
    /// one undo step.
    #[test]
    fn select_drag_of_a_selection_is_one_undo_step() {
        let mut editor = ChemStructEditor { tool: crate::Tool::Select, ..Default::default() };
        let a = editor.molecule.add_atom("C".to_string(), [0.0, 0.0], 0);
        let b = editor.molecule.add_atom("C".to_string(), [1.5, 0.0], 0);
        let c = editor.molecule.add_atom("C".to_string(), [5.0, 0.0], 0);
        editor.selected_atoms.extend([a, b]);
        let before = editor.molecule.clone();

        primary_drag_along(&mut editor, &drag_path_from_mid(), Default::default());

        assert_ne!(editor.molecule.atom_by_id(a).unwrap().pos, [0.0, 0.0], "the dragged atom moves");
        assert_ne!(editor.molecule.atom_by_id(b).unwrap().pos, [1.5, 0.0], "the rest of the selection moves");
        assert_eq!(editor.molecule.atom_by_id(c).unwrap().pos, [5.0, 0.0], "an unselected atom stays");
        assert_eq!(editor.undo_stack.len(), 1, "one drag pushes exactly one undo snapshot");

        assert!(editor.undo(), "the move is undoable");
        assert_eq!(editor.molecule, before, "undo restores every selected atom");
    }

    /// Select tool: Alt+drag rotates the selection about its centroid, as one undo step.
    #[test]
    fn select_alt_drag_rotation_is_one_undo_step() {
        let mut editor = ChemStructEditor { tool: crate::Tool::Select, ..Default::default() };
        let a = editor.molecule.add_atom("C".to_string(), [-1.5, 0.0], 0);
        let b = editor.molecule.add_atom("C".to_string(), [1.5, 0.0], 0);
        editor.selected_atoms.extend([a, b]);
        let before = editor.molecule.clone();

        // Start off the centroid (mol (0, 0) is at MID) and sweep round it.
        let path: Vec<egui::Pos2> = (0..=8)
            .map(|k| {
                let t = k as f32 * 0.15;
                MID + 80.0 * egui::vec2(t.cos(), t.sin())
            })
            .collect();
        primary_drag_along(&mut editor, &path, egui::Modifiers::ALT);

        assert_ne!(editor.molecule, before, "the Alt+drag rotates the selection");
        assert_eq!(editor.undo_stack.len(), 1, "one rotation pushes exactly one undo snapshot");
        assert!(editor.undo(), "the rotation is undoable");
        assert_eq!(editor.molecule, before, "undo restores the pre-rotation positions");
    }

    /// A wedge from `a` to `b`, with a third atom `c` hanging off `b`, `a` and `b` selected.
    /// The selection's centroid is mol (0, 0), which is at `MID`.
    fn selected_wedge() -> (ChemStructEditor, [u32; 3], u32) {
        let mut editor = ChemStructEditor { tool: crate::Tool::Select, ..Default::default() };
        let a = editor.molecule.add_atom("C".to_string(), [-1.5, 0.0], 0);
        let b = editor.molecule.add_atom("C".to_string(), [1.5, 0.0], 0);
        let c = editor.molecule.add_atom("N".to_string(), [3.0, 2.0], 0);
        let wedge = editor.molecule.add_bond(a, b, BondOrder::Single);
        editor.molecule.bond_by_id_mut(wedge).unwrap().stereo = BondStereo::WedgeUp;
        editor.molecule.add_bond(b, c, BondOrder::Single);
        editor.selected_atoms.extend([a, b]);
        (editor, [a, b, c], wedge)
    }

    /// The direction of the bond from `from` to `to`, in degrees.
    fn direction_deg(editor: &ChemStructEditor, from: u32, to: u32) -> f32 {
        let (p, q) = (editor.molecule.atom_by_id(from).unwrap().pos, editor.molecule.atom_by_id(to).unwrap().pos);
        (q[1] - p[1]).atan2(q[0] - p[0]).to_degrees()
    }

    /// A path from the selection's rotation handle round `MID` by `degrees`, in small steps.
    fn handle_sweep(editor: &ChemStructEditor, degrees: f32) -> Vec<egui::Pos2> {
        let handle = rotation_handle(editor, MID).expect("a selection of two atoms has a handle");
        let (r, start) = ((handle - MID).length(), (handle - MID).angle());
        (0..=20)
            .map(|k| {
                let t = start + (degrees * k as f32 / 20.0).to_radians();
                MID + r * egui::vec2(t.cos(), t.sin())
            })
            .collect()
    }

    fn on_canvas(editor: &mut ChemStructEditor) -> Knobs {
        primary_drag_along(editor, &[], Default::default());
        knobs(editor, MID)
    }

    /// The round knob moves the selection as a Shift+drag does, in every tool, atoms and page objects
    /// alike, as one undo step; and a click on it, or two, is for nothing.
    #[test]
    fn the_round_knob_drags_as_shift_does() {
        let path = |from: egui::Pos2| (0..=8).map(|k| from + egui::vec2(9.0, 5.0) * k as f32).collect::<Vec<_>>();
        for tool in
            [crate::Tool::Select, crate::Tool::Bond, crate::Tool::Eraser, crate::Tool::Text, crate::Tool::Rotate3D]
        {
            let start = || {
                let (mut editor, ..) = selected_wedge();
                let text = editor.molecule.add_text([-1.0, 1.5], "with it");
                editor.selected_objects.insert(text);
                editor.tool = tool.clone();
                editor
            };
            let mut by_knob = start();
            let knob = on_canvas(&mut by_knob).shift.expect("a knob");
            let before = by_knob.molecule.clone();
            for _ in 0..2 {
                primary_drag_along(&mut by_knob, &[knob], Default::default());
            }
            assert_eq!(by_knob.molecule, before, "{tool}: a click");
            assert!(by_knob.undo_stack.is_empty() && by_knob.selected_atoms.len() == 2, "{tool}");
            primary_drag_along(&mut by_knob, &path(knob), Default::default());

            let mut by_shift = start();
            primary_drag_along(&mut by_shift, &path(knob), egui::Modifiers::SHIFT);
            assert_ne!(by_knob.molecule, before, "{tool}");
            assert_eq!(by_knob.molecule, by_shift.molecule, "{tool}");
            assert_eq!(by_knob.undo_stack.len(), 1, "{tool}");
            assert_eq!(by_knob.selected_atoms, by_shift.selected_atoms, "{tool}");
            assert!(by_knob.undo());
            assert_eq!(by_knob.molecule, before, "{tool}");
        }
        // Where Shift has a meaning of the tool's own, the knob moves the selection still.
        let (mut editor, [a, ..], _) = selected_wedge();
        editor.tool = crate::Tool::Arrow(crate::molecule::ArrowKind::Reaction);
        let knob = on_canvas(&mut editor).shift.unwrap();
        primary_drag_along(&mut editor, &path(knob), Default::default());
        assert!(editor.molecule.objects.is_empty() && pos_of(&editor, a) != [-1.5, 0.0]);
    }

    /// What cannot be turned has the round knob alone, what cannot be moved none.
    #[test]
    fn only_the_knobs_that_work_are_there() {
        let (mut editor, [a, b, _], wedge) = selected_wedge();
        let text = editor.molecule.add_text([0.0, 2.0], "a text");
        let arrow = editor.molecule.add_arrow([-1.0, -2.0], [1.0, -2.0], ArrowKind::default());
        let curly = crate::molecule::CurlyArrow::new(CurlyEnd::Atom(a), CurlyEnd::Atom(b), CurlyKind::Pair);
        let curly = editor.molecule.add_curly_arrow(curly);
        let has = |editor: &mut ChemStructEditor| {
            let k = on_canvas(editor);
            (k.rotate.is_some(), k.shift.is_some())
        };
        assert_eq!(has(&mut editor), (true, true));
        editor.selected_atoms.remove(&b);
        assert_eq!(has(&mut editor), (false, true), "one atom");
        editor.selected_atoms.clear();
        assert_eq!(has(&mut editor), (false, false), "nothing");
        for (id, moves) in [(text, true), (arrow, true), (curly, false)] {
            editor.selected_objects = [id].into();
            assert_eq!(has(&mut editor), (false, moves), "{id}");
        }
        editor.selected_objects.clear();
        editor.selected_bonds.insert(wedge);
        assert_eq!(has(&mut editor), (false, false), "a bond alone");
    }

    /// Whatever is selected, at any zoom and anywhere on the canvas, the knobs are on it, and where each
    /// is grabbed is no other knob, no atom and no handle.
    #[test]
    fn the_knobs_are_clear_of_all_else() {
        let canvas = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 480.0));
        for zoom in [0.3, 1.0, 4.0] {
            for pan in [[0.0, 0.0], [0.0, -235.0], [0.0, 225.0], [-310.0, 0.0], [312.0, -230.0]] {
                for chosen in 0..5 {
                    let (mut editor, [a, b, c], _) = selected_wedge();
                    let arrow = editor.molecule.add_arrow([-1.0, 0.0], [1.0, 0.0], ArrowKind::default());
                    let shape = PageShape::new(ShapeKind::Rectangle, [-1.0, -1.0], [1.0, 1.0], &editor.molecule);
                    let shape = editor.molecule.push_object(PageObject::Shape(shape));
                    match chosen {
                        0 => {}
                        1 => editor.selected_atoms = [a].into(),
                        2 => editor.selected_atoms = [b, c].into(),
                        n => {
                            editor.selected_atoms.clear();
                            editor.selected_objects = [if n == 3 { arrow } else { shape }].into();
                        }
                    }
                    editor.zoom = zoom;
                    editor.pan = pan.into();
                    let k = on_canvas(&mut editor);
                    let all: Vec<egui::Pos2> = [k.rotate, k.shift, k.flip].into_iter().flatten().collect();
                    let what = format!("zoom {zoom}, pan {pan:?}, {chosen}: {k:?}");
                    assert!(k.shift.is_some() && (k.rotate.is_some() == (chosen % 2 == 0 && chosen < 4)), "{what}");
                    for (n, p) in all.iter().enumerate() {
                        assert!(canvas.contains(*p), "{what}");
                        assert!(all[n + 1..].iter().all(|q| p.distance(*q) > 2.0 * ROTATE_HANDLE_HIT), "{what}");
                        // All round where it is grabbed.
                        for turn in 0..12 {
                            let at = *p
                                + (ROTATE_HANDLE_HIT - 0.1)
                                    * egui::Vec2::angled(turn as f32 * std::f32::consts::FRAC_PI_6);
                            assert_eq!(editor.hit_test_atom(at, MID), None, "{what}");
                            assert!(arrow_end_at(&editor, at, MID).is_none(), "{what}");
                            assert!(shape_handle_at(&editor, at, MID).is_none(), "{what}");
                        }
                    }
                }
            }
        }
    }

    /// On a page of thousands of atoms the knobs are over none of them, and near the selection where there
    /// is room near it.
    #[test]
    fn the_knobs_are_clear_of_atoms_on_a_large_page() {
        let canvas = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 480.0));
        for zoom in [0.6, 1.0] {
            let mut editor = ChemStructEditor { tool: crate::Tool::Select, zoom, ..Default::default() };
            // Rows of atoms all over the page, but for a hole of about 5 x 3 bonds right of the middle.
            let hole = |p: [f32; 2]| (3.0..10.0).contains(&p[0]) && p[1].abs() < 3.0;
            for k in 0..70 {
                for l in 0..60 {
                    let p = [(k - 35) as f32 * 1.5, (l - 30) as f32 * 1.3];
                    if !hole(p) {
                        let id = editor.molecule.add_atom("C".into(), p, 0);
                        if p[0].abs() < 1.6 && p[1].abs() < 1.4 {
                            editor.selected_atoms.insert(id);
                        }
                    }
                }
            }
            assert!(editor.molecule.atoms.len() > 4000 && editor.selected_atoms.len() == 9);
            let k = on_canvas(&mut editor);
            let selection = egui::Rect::from_center_size(egui::Pos2::ZERO, egui::vec2(3.0, 2.6));
            for p in [k.rotate.unwrap(), k.shift.unwrap()] {
                assert!(canvas.contains(p));
                assert_eq!(editor.hit_test_atom(p, MID), None, "zoom {zoom}: {p:?}");
                let at = editor.screen_to_mol(p, MID);
                let far = selection.distance_to_pos(at.into());
                assert!(far < 4.0, "zoom {zoom}: in the room beside it, not {at:?}");
            }
        }
    }

    /// The rotation handle stands above the selection, and only for the Select tool with two
    /// atoms or more selected.
    #[test]
    fn rotation_handle_stands_above_a_selection_of_two_atoms() {
        let (mut editor, [a, b, _], _) = selected_wedge();
        let handle = rotation_handle(&editor, MID).unwrap();
        assert_eq!(handle.x, MID.x, "over the middle of the selection");
        assert!(handle.y < MID.y, "above it");

        editor.selected_atoms.remove(&b);
        assert!(rotation_handle(&editor, MID).is_none(), "a single atom has nothing to turn");
        editor.selected_atoms.insert(b);
        editor.tool = crate::Tool::Bond;
        assert!(rotation_handle(&editor, MID).is_some(), "the handle is there whatever the tool");
        let _ = a;
    }

    /// Dragging the handle turns the selection about its centroid in 15° steps: a 50° sweep
    /// lands on 45°. Bond lengths and the pivot stay, the unselected atom stays, and the wedge
    /// still runs from the same atom to the same atom.
    #[test]
    fn handle_drag_rotates_the_selection_in_steps_about_its_centroid() {
        let (mut editor, [a, b, c], wedge) = selected_wedge();
        let before = editor.molecule.clone();

        let path = handle_sweep(&editor, 50.0);
        primary_drag_along(&mut editor, &path, Default::default());

        let turned = direction_deg(&editor, a, b);
        assert!((turned - 45.0).abs() < 1e-3, "50° of sweep snaps to 45°, got {turned}");
        let (pa, pb) = (editor.molecule.atom_by_id(a).unwrap().pos, editor.molecule.atom_by_id(b).unwrap().pos);
        assert!((pa[0] + pb[0]).abs() < 1e-4 && (pa[1] + pb[1]).abs() < 1e-4, "the centroid stays at (0, 0)");
        let length = ((pb[0] - pa[0]).powi(2) + (pb[1] - pa[1]).powi(2)).sqrt();
        assert!((length - 3.0).abs() < 1e-4, "the bond keeps its length, got {length}");
        assert_eq!(editor.molecule.atom_by_id(c).unwrap().pos, [3.0, 2.0], "an unselected atom stays");

        let bond = editor.molecule.bond_by_id(wedge).unwrap();
        assert_eq!((bond.begin, bond.end), (a, b), "the wedge keeps its narrow end on the same atom");
        assert_eq!(bond.stereo, BondStereo::WedgeUp);
        assert_eq!(editor.selected_atoms, [a, b].into_iter().collect(), "the selection is kept");
        assert!(editor.rotate_drag().is_none(), "the rotation ends with the drag");

        assert_eq!(editor.undo_stack.len(), 1, "one rotation pushes exactly one undo snapshot");
        assert!(editor.undo(), "the rotation is undoable");
        assert_eq!(editor.molecule, before, "undo restores the pre-rotation positions");
        assert!(editor.redo(), "the rotation is redoable");
        assert!((direction_deg(&editor, a, b) - 45.0).abs() < 1e-3, "redo turns it again");
    }

    /// With Shift held the handle turns the selection freely, by the pointer's own angle.
    #[test]
    fn handle_drag_with_shift_rotates_freely() {
        let (mut editor, [a, b, _], _) = selected_wedge();
        let path = handle_sweep(&editor, 50.0);
        primary_drag_along(&mut editor, &path, egui::Modifiers::SHIFT);
        let turned = direction_deg(&editor, a, b);
        assert!((turned - 50.0).abs() < 0.01, "Shift follows the pointer: 50°, got {turned}");
    }

    /// The other way round, and past half a turn: the pointer's angle wraps, the rotation does
    /// not.
    #[test]
    fn handle_drag_rotates_backwards_and_past_half_a_turn() {
        let (mut editor, [a, b, _], _) = selected_wedge();
        let path = handle_sweep(&editor, -200.0);
        primary_drag_along(&mut editor, &path, Default::default());
        // 200° backwards snaps to −195°, which is the same direction as +165°.
        let turned = direction_deg(&editor, a, b);
        assert!((turned - 165.0).abs() < 1e-2, "got {turned}");
    }

    /// A page object in the selection turns with the atoms, about the same pivot.
    #[test]
    fn handle_drag_rotates_selected_page_objects_too() {
        let (mut editor, _, _) = selected_wedge();
        let arrow = editor.molecule.add_arrow([0.0, 0.0], [2.0, 0.0], ArrowKind::default());
        editor.selected_objects.insert(arrow);

        let path = handle_sweep(&editor, 90.0);
        primary_drag_along(&mut editor, &path, Default::default());

        let Some(PageObject::Arrow(arrow)) = editor.molecule.object_by_id(arrow) else { panic!("the arrow is kept") };
        assert!(arrow.tail[0].abs() < 1e-4 && arrow.tail[1].abs() < 1e-4, "its tail is on the pivot");
        assert!(
            arrow.head[0].abs() < 1e-4 && (arrow.head[1] - 2.0).abs() < 1e-4,
            "its head turned a quarter: {:?}",
            arrow.head
        );
    }

    /// A click on the handle is not a click on the canvas under it: the selection stays, and
    /// nothing is pushed onto the undo stack.
    #[test]
    fn click_on_the_rotation_handle_keeps_the_selection() {
        let (mut editor, [a, b, _], _) = selected_wedge();
        let handle = rotation_handle(&editor, MID).unwrap();
        primary_drag_along(&mut editor, &[handle], Default::default());
        assert_eq!(editor.selected_atoms, [a, b].into_iter().collect());
        assert!(editor.undo_stack.is_empty());
    }

    /// `rotate_selection_by` turns the selection by the angle given, clockwise on screen for a
    /// positive one (y grows downward, so that is the positive sense of `atan2`), about its
    /// centroid, as one undo step.
    #[test]
    fn rotate_selection_by_turns_clockwise_about_the_centroid() {
        let (mut editor, [a, b, c], wedge) = selected_wedge();
        let before = editor.molecule.clone();

        assert!(editor.rotate_selection_by(30.0));

        let turned = direction_deg(&editor, a, b);
        assert!((turned - 30.0).abs() < 1e-3, "a positive angle turns clockwise on screen, got {turned}");
        let (pa, pb) = (editor.molecule.atom_by_id(a).unwrap().pos, editor.molecule.atom_by_id(b).unwrap().pos);
        assert!(pb[1] > 0.0, "the right-hand atom went down the screen");
        assert!((pa[0] + pb[0]).abs() < 1e-4 && (pa[1] + pb[1]).abs() < 1e-4, "the centroid stays at (0, 0)");
        let length = ((pb[0] - pa[0]).powi(2) + (pb[1] - pa[1]).powi(2)).sqrt();
        assert!((length - 3.0).abs() < 1e-4, "the bond keeps its length, got {length}");
        assert_eq!(editor.molecule.atom_by_id(c).unwrap().pos, [3.0, 2.0], "an unselected atom stays");
        let bond = editor.molecule.bond_by_id(wedge).unwrap();
        assert_eq!((bond.begin, bond.end, bond.stereo.clone()), (a, b, BondStereo::WedgeUp), "the wedge is kept");

        assert_eq!(editor.undo_stack.len(), 1, "one undo step");
        assert!(editor.undo());
        assert_eq!(editor.molecule, before, "undo restores the positions");
    }

    /// A negative angle turns the other way, and a decimal one is taken as it is.
    #[test]
    fn rotate_selection_by_takes_negative_and_decimal_angles() {
        let (mut editor, [a, b, _], _) = selected_wedge();
        assert!(editor.rotate_selection_by(-12.5));
        let turned = direction_deg(&editor, a, b);
        assert!((turned + 12.5).abs() < 1e-3, "got {turned}");
    }

    /// Nothing to turn, or no turn at all: nothing changes and nothing is pushed for undo.
    #[test]
    fn rotate_selection_by_refuses_what_is_no_rotation() {
        let (mut editor, [_, b, _], _) = selected_wedge();
        let before = editor.molecule.clone();
        assert!(!editor.rotate_selection_by(0.0));
        assert!(!editor.rotate_selection_by(360.0));
        assert!(!editor.rotate_selection_by(f32::NAN));
        editor.selected_atoms.remove(&b);
        assert!(!editor.can_rotate_selection());
        assert!(!editor.rotate_selection_by(30.0), "a single atom has nothing to turn");
        assert!(!editor.open_rotate_input(), "and no angle box opens for it");
        assert_eq!(editor.molecule, before);
        assert!(editor.undo_stack.is_empty());
    }

    /// Ctrl+R opens the angle box with the last angle offered; typing replaces it, and Enter
    /// turns the selection by what was typed, as one undo step, and closes the box.
    #[test]
    fn angle_box_turns_the_selection_by_the_typed_angle() {
        let (mut editor, [a, b, _], _) = selected_wedge();
        let before = editor.molecule.clone();
        let ctx = egui::Context::default();

        crate::testkit::kbd_frame(&ctx, &mut editor, "Ctrl+R");
        assert_eq!(editor.rotate_edit.as_ref().map(|e| e.text.as_str()), Some("90"), "the box opens, offering 90");
        assert_eq!(editor.molecule, before, "nothing turns until Enter");
        crate::testkit::kbd_frame(&ctx, &mut editor, "text:30");
        assert_eq!(editor.rotate_edit.as_ref().map(|e| e.text.as_str()), Some("30"), "typing replaces the offer");
        crate::testkit::kbd_frame(&ctx, &mut editor, "Enter");

        assert!(!editor.is_rotate_input_open(), "Enter closes the box");
        let turned = direction_deg(&editor, a, b);
        assert!((turned - 30.0).abs() < 1e-3, "turned by the typed 30°, got {turned}");
        assert_eq!(editor.selected_atoms, [a, b].into_iter().collect(), "the selection is kept");
        assert_eq!(editor.undo_stack.len(), 1, "one undo step");

        // The angle is remembered: Ctrl+R, Enter turns by it again.
        crate::testkit::kbd_frame(&ctx, &mut editor, "Ctrl+R");
        assert_eq!(editor.rotate_edit.as_ref().map(|e| e.text.as_str()), Some("30"));
        crate::testkit::kbd_frame(&ctx, &mut editor, "Enter");
        let turned = direction_deg(&editor, a, b);
        assert!((turned - 60.0).abs() < 1e-3, "30° more, got {turned}");
        assert_eq!(editor.undo_stack.len(), 2);

        assert!(editor.undo() && editor.undo());
        assert_eq!(editor.molecule, before, "undo twice restores the drawing");
    }

    /// Digits typed in the very frame the box opens in are not dropped: Ctrl+R, 4, 5 and Enter
    /// all in one frame turn by 45°.
    #[test]
    fn angle_box_takes_what_is_typed_in_the_frame_it_opens_in() {
        let (mut editor, [a, b, _], _) = selected_wedge();
        let ctx = egui::Context::default();
        let (mut events, _) = crate::testkit::chord("Ctrl+R");
        events.push(egui::Event::Text("45".to_string()));
        crate::testkit::run_frame(
            &ctx,
            egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 480.0)),
            &mut editor,
            events,
        );
        assert_eq!(editor.rotate_edit.as_ref().map(|e| e.text.as_str()), Some("45"));
        crate::testkit::kbd_frame(&ctx, &mut editor, "Enter");
        let turned = direction_deg(&editor, a, b);
        assert!((turned - 45.0).abs() < 1e-3, "got {turned}");
    }

    /// Escape closes the box and turns nothing: the drawing, the undo stack and the selection
    /// are as they were.
    #[test]
    fn angle_box_escape_changes_nothing() {
        let (mut editor, [a, b, _], _) = selected_wedge();
        let before = editor.molecule.clone();
        let ctx = egui::Context::default();
        crate::testkit::kbd_frame(&ctx, &mut editor, "Ctrl+R");
        crate::testkit::kbd_frame(&ctx, &mut editor, "text:45");
        crate::testkit::kbd_frame(&ctx, &mut editor, "Escape");
        assert!(!editor.is_rotate_input_open(), "Escape closes the box");
        assert_eq!(editor.molecule, before, "nothing turned");
        assert!(editor.undo_stack.is_empty(), "nothing to undo");
        assert_eq!(editor.selected_atoms, [a, b].into_iter().collect(), "the selection is kept");
        // The cancelled angle is not the one remembered.
        crate::testkit::kbd_frame(&ctx, &mut editor, "Ctrl+R");
        assert_eq!(editor.rotate_edit.as_ref().map(|e| e.text.as_str()), Some("90"));
    }

    /// While the box is open its keys are its own: Backspace and Delete edit the text instead
    /// of deleting the selection, digits and letters fire no atom or bond shortcut, Ctrl+Z is
    /// the box's, and the Enter that closes it does nothing else. Afterwards the canvas has
    /// its keys back.
    #[test]
    fn angle_box_keys_do_not_reach_the_canvas_shortcuts() {
        let (mut editor, [a, b, _], _) = selected_wedge();
        editor.push_undo(); // something Ctrl+Z could take back
        let before = editor.molecule.clone();
        let ctx = egui::Context::default();
        crate::testkit::kbd_frame(&ctx, &mut editor, "Ctrl+R");
        for key in
            ["text:1", "1", "text:2", "2", "Backspace", "Delete", "text:n", "n", "o", "a", "Ctrl+Z", "Ctrl+0", "Ctrl+R"]
        {
            crate::testkit::kbd_frame(&ctx, &mut editor, key);
            assert!(editor.is_rotate_input_open(), "{key:?} leaves the box open");
            assert_eq!(editor.molecule, before, "{key:?} does not reach the drawing");
            assert_eq!(editor.selected_atoms, [a, b].into_iter().collect(), "{key:?} leaves the selection");
            assert_eq!(editor.undo_stack.len(), 1, "{key:?} leaves the undo stack");
            assert_eq!((editor.zoom, editor.pan), (1.0, egui::Vec2::ZERO), "{key:?} leaves the view");
        }
        // Not an angle: Enter turns nothing and the box stays for it to be put right.
        crate::testkit::kbd_frame(&ctx, &mut editor, "text:x");
        assert!(editor.rotate_edit.as_ref().is_some_and(|e| e.text.contains('x')), "the box takes the typing");
        crate::testkit::kbd_frame(&ctx, &mut editor, "Enter");
        assert!(editor.is_rotate_input_open(), "Enter on what is not an angle keeps the box");
        assert_eq!(editor.molecule, before);
        crate::testkit::kbd_frame(&ctx, &mut editor, "Escape");
        assert!(!editor.is_rotate_input_open());
        assert_eq!(editor.molecule, before);

        // The canvas takes keys again from the next frame on.
        crate::testkit::kbd_frame(&ctx, &mut editor, "Delete");
        assert!(editor.molecule.atom_by_id(a).is_none(), "Delete removes the selection again");
    }

    /// A double-click on the rotation handle opens the angle box, and leaves the selection and
    /// the drawing alone.
    #[test]
    fn double_click_on_the_rotation_handle_opens_the_angle_box() {
        let (mut editor, [a, b, _], _) = selected_wedge();
        let before = editor.molecule.clone();
        let handle = rotation_handle(&editor, MID).unwrap();
        let ctx = egui::Context::default();
        let screen_rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 480.0));
        let button = |pressed| egui::Event::PointerButton {
            pos: handle,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        crate::testkit::run_frame(&ctx, screen_rect, &mut editor, vec![egui::Event::PointerMoved(handle)]);
        for pressed in [true, false, true, false] {
            crate::testkit::run_frame(&ctx, screen_rect, &mut editor, vec![button(pressed)]);
        }
        assert!(editor.is_rotate_input_open(), "the double-click opens the box");
        assert_eq!(editor.selected_atoms, [a, b].into_iter().collect());
        assert_eq!(editor.molecule, before);

        // It stays open over the following frames, and takes typing.
        crate::testkit::run_frame(&ctx, screen_rect, &mut editor, Vec::new());
        crate::testkit::run_frame(&ctx, screen_rect, &mut editor, vec![egui::Event::Text("15".to_string())]);
        assert_eq!(editor.rotate_edit.as_ref().map(|e| e.text.as_str()), Some("15"));

        // A click on the canvas closes it without turning anything, and is spent on that: the
        // selection is not cleared by it.
        let away = MID + egui::vec2(200.0, 150.0);
        let click = |pressed| egui::Event::PointerButton {
            pos: away,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        crate::testkit::run_frame(&ctx, screen_rect, &mut editor, vec![egui::Event::PointerMoved(away)]);
        crate::testkit::run_frame(&ctx, screen_rect, &mut editor, vec![click(true)]);
        crate::testkit::run_frame(&ctx, screen_rect, &mut editor, vec![click(false)]);
        assert!(!editor.is_rotate_input_open(), "a click elsewhere closes the box");
        assert_eq!(editor.molecule, before, "and turns nothing");
        assert_eq!(editor.selected_atoms, [a, b].into_iter().collect(), "the click is spent closing it");
    }

    /// What counts as an angle.
    #[test]
    fn parse_angle_reads_degrees() {
        use crate::widget::parse_angle;
        assert_eq!(parse_angle("30"), Some(30.0));
        assert_eq!(parse_angle(" -12.5° "), Some(-12.5));
        assert_eq!(parse_angle("+7,5"), Some(7.5));
        assert_eq!(parse_angle("４５"), Some(45.0));
        assert_eq!(parse_angle("－９０．５"), Some(-90.5));
        assert_eq!(parse_angle(""), None);
        assert_eq!(parse_angle("abc"), None);
        assert_eq!(parse_angle("inf"), None);
        assert_eq!(parse_angle("NaN"), None);
    }

    /// A chain drawn as a zigzag, C0 – C1 – C2 – C3 – C4, one bond 1.5 long each, C1 at mol
    /// (0, 0) (`MID` on screen) and the C0–C1 bond slanted. Returns the editor (Select tool,
    /// nothing selected) and the atoms.
    fn zigzag() -> (ChemStructEditor, [u32; 5]) {
        let mut editor = ChemStructEditor { tool: crate::Tool::Select, ..Default::default() };
        let pos = [[-1.3, 0.75], [0.0, 0.0], [1.3, 0.75], [2.6, 0.0], [3.9, 0.75]];
        let ids = pos.map(|p| editor.molecule.add_atom("C".to_string(), p, 0));
        for pair in ids.windows(2) {
            editor.molecule.add_bond(pair[0], pair[1], BondOrder::Single);
        }
        (editor, ids)
    }

    fn pos_of(editor: &ChemStructEditor, id: u32) -> [f32; 2] {
        editor.molecule.atom_by_id(id).unwrap().pos
    }

    fn dist(p: [f32; 2], q: [f32; 2]) -> f32 {
        ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2)).sqrt()
    }

    /// Flipping lays the selected part over the bond that leaves it: the bond's own atoms stay,
    /// every selected atom goes to its mirror image in the bond's line, distances are kept,
    /// the unselected part stays, and a second flip puts everything back. One undo step each.
    #[test]
    fn flip_mirrors_the_selection_in_the_bond_that_leaves_it() {
        let (mut editor, ids) = zigzag();
        let [c0, c1, c2, c3, c4] = ids;
        editor.selected_atoms.extend([c1, c2, c3, c4]);
        let before = editor.molecule.clone();
        assert_eq!(flip_axis(&editor), Some((c1, c0)), "the C0–C1 bond is the one that leaves");
        assert!(editor.can_flip_selection());

        assert!(editor.flip_selection());

        assert_eq!(pos_of(&editor, c0), [-1.3, 0.75], "the unselected atom stays");
        assert_eq!(pos_of(&editor, c1), [0.0, 0.0], "the selected atom of the bond is on the line and stays");
        // C2 was at (1.3, 0.75); its mirror image in the line through (0, 0) and (-1.3, 0.75).
        let axis = (0.75_f32).atan2(-1.3);
        let was = (0.75_f32).atan2(1.3);
        let now = 2.0 * axis - was;
        let c2_now = pos_of(&editor, c2);
        assert!(
            dist(c2_now, [1.3_f32.hypot(0.75) * now.cos(), 1.3_f32.hypot(0.75) * now.sin()]) < 1e-3,
            "C2 is mirrored: {c2_now:?}"
        );
        assert!(dist(c2_now, [1.3, 0.75]) > 0.5, "and so has moved");
        for (k, pair) in ids.windows(2).enumerate() {
            let (was, now) = (
                dist(before.atom_by_id(pair[0]).unwrap().pos, before.atom_by_id(pair[1]).unwrap().pos),
                dist(pos_of(&editor, pair[0]), pos_of(&editor, pair[1])),
            );
            assert!((was - now).abs() < 1e-4, "bond {k} keeps its length");
        }
        let (was, now) = (
            dist(before.atom_by_id(c2).unwrap().pos, before.atom_by_id(c4).unwrap().pos),
            dist(pos_of(&editor, c2), pos_of(&editor, c4)),
        );
        assert!((was - now).abs() < 1e-4, "distances inside the selection are kept");
        // A mirror image: the turn C2 → C3 → C4 has changed its sense.
        let turn = |e: &crate::molecule::Molecule| {
            let p = [c2, c3, c4].map(|id| e.atom_by_id(id).unwrap().pos);
            (p[1][0] - p[0][0]) * (p[2][1] - p[1][1]) - (p[1][1] - p[0][1]) * (p[2][0] - p[1][0])
        };
        assert!(turn(&before) * turn(&editor.molecule) < 0.0, "the selected part is a mirror image");
        assert_eq!(editor.selected_atoms.len(), 4, "the selection is kept");
        assert_eq!(editor.undo_stack.len(), 1, "one undo step");

        assert!(editor.flip_selection(), "flipping again");
        for id in ids {
            assert!(dist(pos_of(&editor, id), before.atom_by_id(id).unwrap().pos) < 1e-4, "puts every atom back");
        }
        assert!(editor.undo() && editor.undo());
        assert_eq!(editor.molecule, before, "undo restores the drawing exactly");
    }

    /// Only a selection that one bond leaves can be flipped: a whole molecule (none), the
    /// middle of a chain (two) and a single atom change nothing and push nothing for undo.
    #[test]
    fn flip_needs_exactly_one_bond_leaving_the_selection() {
        let (mut editor, [c0, c1, c2, c3, c4]) = zigzag();
        let before = editor.molecule.clone();
        for selection in [vec![c0, c1, c2, c3, c4], vec![c1, c2, c3], vec![c4], vec![]] {
            editor.selected_atoms = selection.iter().copied().collect();
            assert!(!editor.can_flip_selection(), "{selection:?}");
            assert!(!editor.flip_selection(), "{selection:?}");
            assert!(flip_button(&editor, MID).is_none(), "no button for {selection:?}");
            assert_eq!(editor.molecule, before);
            assert!(editor.undo_stack.is_empty());
        }
        // A ring bond closes a second way out: C0–C2 added, {C1, C2 …} now has two bonds out.
        editor.molecule.add_bond(c0, c2, BondOrder::Single);
        editor.selected_atoms = [c1, c2, c3, c4].into_iter().collect();
        assert!(!editor.can_flip_selection());
    }

    /// The wedges are swapped where the mirroring would invert what they say: those that begin
    /// (narrow end) on a selected atom, and bold/hashed bonds between two selected atoms. The
    /// narrow ends stay where they are, and a wedge that begins on the unselected atom is kept.
    #[test]
    fn flip_swaps_the_wedges_that_begin_in_the_selection() {
        let (mut editor, [c0, c1, c2, c3, c4]) = zigzag();
        let set = |editor: &mut ChemStructEditor, a: u32, b: u32, stereo: BondStereo| {
            let id = editor.molecule.bond_between(a, b).unwrap().id;
            let bond = editor.molecule.bond_by_id_mut(id).unwrap();
            (bond.begin, bond.end, bond.stereo) = (a, b, stereo);
            id
        };
        let outer = set(&mut editor, c0, c1, BondStereo::WedgeUp); // narrow end outside
        let solid = set(&mut editor, c2, c1, BondStereo::WedgeUp); // both inside
        let hash = set(&mut editor, c2, c3, BondStereo::WedgeDown);
        let bold = set(&mut editor, c3, c4, BondStereo::Bold);
        editor.selected_atoms.extend([c1, c2, c3, c4]);

        assert!(editor.flip_selection());

        let bond = |id: u32| editor.molecule.bond_by_id(id).unwrap().clone();
        assert_eq!(
            (bond(outer).begin, bond(outer).end, bond(outer).stereo),
            (c0, c1, BondStereo::WedgeUp),
            "kept: its centre did not move"
        );
        assert_eq!((bond(solid).begin, bond(solid).end, bond(solid).stereo), (c2, c1, BondStereo::WedgeDown));
        assert_eq!((bond(hash).begin, bond(hash).end, bond(hash).stereo), (c2, c3, BondStereo::WedgeUp));
        assert_eq!(bond(bold).stereo, BondStereo::Hashed);

        // The bond flipped over, when its narrow end is the selected atom, is swapped too.
        let (mut editor, [c0, c1, c2, c3, c4]) = zigzag();
        let outer = set(&mut editor, c1, c0, BondStereo::WedgeDown);
        editor.selected_atoms.extend([c1, c2, c3, c4]);
        assert!(editor.flip_selection());
        let bond = editor.molecule.bond_by_id(outer).unwrap();
        assert_eq!((bond.begin, bond.end, bond.stereo.clone()), (c1, c0, BondStereo::WedgeUp));
    }

    /// (2R)-butan-2-ol and friends: C1 – C2(OH) – C3 – C4 as a zigzag, the hydroxyl up the page
    /// from C2 on a solid wedge that starts at C2. Returns the atoms C1, C2, C3, C4, O.
    fn butan_2_ol() -> (ChemStructEditor, [u32; 5]) {
        let mut editor = ChemStructEditor { tool: crate::Tool::Select, ..Default::default() };
        let pos = [[-1.3, 0.75], [0.0, 0.0], [1.3, 0.75], [2.6, 0.0]];
        let c = pos.map(|p| editor.molecule.add_atom("C".to_string(), p, 0));
        for pair in c.windows(2) {
            editor.molecule.add_bond(pair[0], pair[1], BondOrder::Single);
        }
        let o = editor.molecule.add_atom("O".to_string(), [0.0, -1.5], 0);
        let wedge = editor.molecule.add_bond(c[1], o, BondOrder::Single);
        editor.molecule.bond_by_id_mut(wedge).unwrap().stereo = BondStereo::WedgeUp;
        (editor, [c[0], c[1], c[2], c[3], o])
    }

    fn name_of(editor: &ChemStructEditor) -> String {
        crate::naming::iupac_name(&editor.molecule).name().expect("the structure has a name").to_string()
    }

    /// The configuration survives a flip, whichever side of the bond the centre is on: the name
    /// with its R/S descriptor is the same before and after. (Mirroring alone, without the
    /// wedge swap, gives the other enantiomer: the check that this test can tell.)
    #[test]
    fn flip_keeps_the_configuration_of_stereocentres() {
        // The centre is in the part flipped: {C2, O, C1} over the C2–C3 bond.
        let (mut editor, [c1, c2, c3, _c4, o]) = butan_2_ol();
        let before = name_of(&editor);
        assert!(before.starts_with("(2R)-") || before.starts_with("(2S)-"), "a descriptor to keep: {before}");
        editor.selected_atoms.extend([c1, c2, o]);
        assert_eq!(flip_axis(&editor), Some((c2, c3)));
        assert!(editor.flip_selection());
        assert_ne!(pos_of(&editor, o), [0.0, -1.5], "the hydroxyl has moved");
        assert_eq!(name_of(&editor), before, "the centre keeps its configuration");

        // Without the swap the same mirroring inverts it.
        let wedge = editor.molecule.bond_between(c2, o).unwrap().id;
        editor.molecule.bond_by_id_mut(wedge).unwrap().stereo = BondStereo::WedgeUp;
        assert_ne!(name_of(&editor), before, "mirroring alone would invert the centre");

        // The centre is on the far side of the bond: {C3, C4} over the C2–C3 bond.
        let (mut editor, [_c1, c2, c3, c4, _o]) = butan_2_ol();
        let before = name_of(&editor);
        editor.selected_atoms.extend([c3, c4]);
        assert_eq!(flip_axis(&editor), Some((c3, c2)));
        assert!(editor.flip_selection());
        assert_ne!(pos_of(&editor, c4), [2.6, 0.0], "the ethyl end has moved");
        assert_eq!(name_of(&editor), before, "a centre outside the selection is untouched");

        // A wedge from the centre to the part flipped ({O} alone is one atom; take the centre's
        // other neighbour): the wedge begins outside the selection and is kept.
        let (mut editor, [c1, c2, c3, c4, o]) = butan_2_ol();
        let wedge = editor.molecule.bond_between(c2, o).unwrap().id;
        editor.molecule.bond_by_id_mut(wedge).unwrap().stereo = BondStereo::None;
        let to_c3 = editor.molecule.bond_between(c2, c3).unwrap().id;
        editor.molecule.bond_by_id_mut(to_c3).unwrap().stereo = BondStereo::WedgeUp;
        let before = name_of(&editor);
        assert!(before.starts_with("(2R)-") || before.starts_with("(2S)-"), "a descriptor to keep: {before}");
        editor.selected_atoms.extend([c3, c4]);
        assert!(editor.flip_selection());
        assert_eq!(editor.molecule.bond_by_id(to_c3).unwrap().stereo, BondStereo::WedgeUp);
        assert_eq!(name_of(&editor), before);
        let _ = c1;
    }

    /// A double bond inside the part flipped keeps its E/Z (a mirror image has the same sides
    /// together). Flipping one end of a double bond over that bond itself is the one case that
    /// changes it: E becomes Z.
    #[test]
    fn flip_keeps_e_z_inside_the_selection() {
        // C0 – C1 – C2 = C3 – C4 as a zigzag: (E)-pent-2-ene.
        let (mut editor, [c0, c1, c2, c3, c4]) = zigzag();
        let double = editor.molecule.bond_between(c2, c3).unwrap().id;
        editor.molecule.bond_by_id_mut(double).unwrap().order = BondOrder::Double;
        let before = name_of(&editor);
        assert!(before.contains("(2E)") || before.contains("(E)"), "an E double bond to keep: {before}");

        editor.selected_atoms.extend([c1, c2, c3, c4]);
        assert!(editor.flip_selection());
        assert_eq!(name_of(&editor), before, "E stays E inside the flipped part");

        // Over the double bond itself: {C3, C4} about C2=C3.
        editor.selected_atoms = [c3, c4].into_iter().collect();
        assert_eq!(flip_axis(&editor), Some((c3, c2)));
        assert!(editor.flip_selection());
        let after = name_of(&editor);
        assert!(after.contains('Z'), "flipping an end over its own double bond turns E into Z: {after}");
        let _ = c0;
    }

    /// A selected arrow is mirrored with the atoms.
    #[test]
    fn flip_mirrors_selected_page_objects_too() {
        let mut editor = ChemStructEditor { tool: crate::Tool::Select, ..Default::default() };
        let a = editor.molecule.add_atom("C".to_string(), [-1.5, 0.0], 0);
        let b = editor.molecule.add_atom("C".to_string(), [0.0, 0.0], 0);
        let c = editor.molecule.add_atom("C".to_string(), [1.0, 1.0], 0);
        editor.molecule.add_bond(a, b, BondOrder::Single);
        editor.molecule.add_bond(b, c, BondOrder::Single);
        let arrow = editor.molecule.add_arrow([2.0, 1.0], [3.0, 2.0], ArrowKind::default());
        editor.selected_atoms.extend([b, c]);
        editor.selected_objects.insert(arrow);

        assert!(editor.flip_selection());

        assert_eq!(pos_of(&editor, c), [1.0, -1.0], "mirrored in the x axis, the line of the a–b bond");
        let Some(PageObject::Arrow(arrow)) = editor.molecule.object_by_id(arrow) else { panic!("the arrow is kept") };
        assert_eq!((arrow.tail, arrow.head), ([2.0, -1.0], [3.0, -2.0]));
    }

    /// The two ways in: Ctrl+Shift+F, and a click on the button beside the rotation handle.
    /// Either is one undo step and keeps the selection.
    #[test]
    fn flip_by_shortcut_and_by_its_button() {
        let (mut editor, [_c0, c1, c2, c3, c4]) = zigzag();
        editor.selected_atoms.extend([c1, c2, c3, c4]);
        let before = editor.molecule.clone();

        crate::testkit::type_keys_into(&mut editor, "Ctrl+Shift+F");
        assert_ne!(editor.molecule, before, "the shortcut flips");
        assert_eq!(editor.molecule.atoms.len(), 5, "and the F draws nothing");
        assert_eq!(editor.undo_stack.len(), 1);
        let flipped = editor.molecule.clone();

        // The canvas the button is on is the one it is clicked on.
        primary_drag_along(&mut editor, &[], Default::default());
        let button = flip_button(&editor, MID).expect("one bond leaves the selection: there is a button");
        let handle = rotation_handle(&editor, MID).unwrap();
        assert!(button.x < handle.x && button.y == handle.y, "left of the rotation handle");
        primary_drag_along(&mut editor, &[button], Default::default());
        assert_ne!(editor.molecule, flipped, "a click on the button flips");
        assert_eq!(editor.undo_stack.len(), 2);
        assert_eq!(editor.selected_atoms, [c1, c2, c3, c4].into_iter().collect(), "the selection is kept");
        for atom in &before.atoms {
            assert!(dist(pos_of(&editor, atom.id), atom.pos) < 1e-4, "twice is back where it began");
        }

        // With nothing to flip the shortcut does nothing.
        editor.selected_atoms.clear();
        let now = editor.molecule.clone();
        crate::testkit::type_keys_into(&mut editor, "Ctrl+Shift+F");
        assert_eq!(editor.molecule, now);
        assert_eq!(editor.undo_stack.len(), 2);
    }

    /// Select tool: a click on an atom (no movement) only toggles the selection; it changes no
    /// coordinates, so it must not leave an undo snapshot behind.
    #[test]
    fn select_click_on_an_atom_pushes_no_undo() {
        let mut editor = ChemStructEditor { tool: crate::Tool::Select, ..Default::default() };
        let a = editor.molecule.add_atom("C".to_string(), [0.0, 0.0], 0);

        primary_drag_along(&mut editor, &[MID], Default::default());

        assert!(editor.selected_atoms.contains(&a), "the click selects the atom");
        assert_eq!(editor.molecule.atom_by_id(a).unwrap().pos, [0.0, 0.0], "the click moves nothing");
        assert!(editor.undo_stack.is_empty(), "a click pushes no undo snapshot");
    }

    /// Select tool: a drag that leaves the atom in a single frame, far past egui's drag
    /// threshold, still grabs the atom it was pressed on. `drag_started()` only fires once the
    /// pointer is already off the atom, so the dragged atom must come from the press origin,
    /// not from the hover at drag start.
    #[test]
    fn select_fast_drag_off_an_atom_still_moves_it() {
        let mut editor = ChemStructEditor { tool: crate::Tool::Select, ..Default::default() };
        let a = editor.molecule.add_atom("C".to_string(), [0.0, 0.0], 0);

        primary_drag_along(&mut editor, &[MID, MID + egui::vec2(150.0, 80.0)], Default::default());

        assert_ne!(editor.molecule.atom_by_id(a).unwrap().pos, [0.0, 0.0], "the fast drag moves the atom");
        assert!(editor.selected_atoms.is_empty(), "a move drag runs no lasso");
        assert_eq!(editor.undo_stack.len(), 1, "the move is one undo step");
    }

    /// Select tool: the lasso polygon starts where the button was pressed, not where the
    /// pointer was when the drag threshold was crossed. Here the first move jumps a whole side
    /// of the square in one frame; an atom inside the square but outside the triangle left
    /// after dropping the press corner must still be selected.
    #[test]
    fn select_fast_lasso_includes_the_press_origin() {
        let mut editor = ChemStructEditor { tool: crate::Tool::Select, ..Default::default() };
        // Near the press corner (but outside the atom hit radius of it), on its side of the
        // square's diagonal.
        let near_corner = editor.screen_to_mol(MID + egui::vec2(-20.0, -20.0), MID);
        let a = editor.molecule.add_atom("C".to_string(), near_corner, 0);

        let path = [
            MID + egui::vec2(-40.0, -40.0),
            MID + egui::vec2(40.0, -40.0),
            MID + egui::vec2(40.0, 40.0),
            MID + egui::vec2(-40.0, 40.0),
        ];
        primary_drag_along(&mut editor, &path, Default::default());

        assert!(editor.selected_atoms.contains(&a), "the atom inside the lasso is selected");
        assert!(editor.undo_stack.is_empty(), "a lasso changes no coordinates");
    }

    /// A five-carbon zigzag chain with its middle bond (atoms 2–3) dragged out of shape, and
    /// the screen point at the middle of that bond on the 640x480 test screen.
    fn chain_with_distorted_middle_bond(editor: &mut ChemStructEditor) -> (Vec<u32>, u32, egui::Pos2) {
        let (dx, dy) = (1.5 * 0.75_f32.sqrt(), 0.75);
        let chain: Vec<u32> = (0..5)
            .map(|i| editor.molecule.add_atom("C".to_string(), [i as f32 * dx, (i % 2) as f32 * dy], 0))
            .collect();
        for w in chain.windows(2) {
            editor.molecule.add_bond(w[0], w[1], BondOrder::Single);
        }
        editor.molecule.atom_by_id_mut(chain[2]).unwrap().pos = [2.2, -0.9];
        editor.molecule.atom_by_id_mut(chain[3]).unwrap().pos = [4.6, 1.6];
        let bond = editor.molecule.bond_between(chain[2], chain[3]).unwrap().id;
        let mid = editor.mol_to_screen([3.4, 0.35], MID);
        (chain, bond, mid)
    }

    /// Select tool: a second click on a selected bond deselects it, a click on empty canvas
    /// clears a bond selection, and a lasso replaces it.
    #[test]
    fn select_click_toggles_a_bond_and_empty_click_or_lasso_clears_it() {
        let mut editor = ChemStructEditor { tool: crate::Tool::Select, ..Default::default() };
        let (_, bond, mid) = chain_with_distorted_middle_bond(&mut editor);
        let empty = MID + egui::vec2(-200.0, 150.0);

        primary_drag_along(&mut editor, &[mid], Default::default());
        assert!(editor.selected_bonds.contains(&bond));
        primary_drag_along(&mut editor, &[mid], Default::default());
        assert!(editor.selected_bonds.is_empty(), "a second click deselects the bond");

        primary_drag_along(&mut editor, &[mid], Default::default());
        primary_drag_along(&mut editor, &[empty], Default::default());
        assert!(editor.selected_bonds.is_empty(), "a click on empty canvas clears it");

        primary_drag_along(&mut editor, &[mid], Default::default());
        let lasso =
            [empty, empty + egui::vec2(30.0, 0.0), empty + egui::vec2(30.0, 30.0), empty + egui::vec2(0.0, 30.0)];
        primary_drag_along(&mut editor, &lasso, Default::default());
        assert!(editor.selected_bonds.is_empty(), "a lasso replaces the selection");
        assert!(editor.undo_stack.is_empty(), "selecting pushes no undo snapshot");
    }

    /// Ctrl held: the modifiers of a Ctrl+drag (⌘+drag on macOS).
    fn ctrl() -> egui::Modifiers {
        egui::Modifiers::COMMAND
    }

    /// A Ctrl+drag along the diagonal from `from` to `to`, a few frames long.
    fn band_path(from: egui::Pos2, to: egui::Pos2) -> Vec<egui::Pos2> {
        (0..=8).map(|k| from + (to - from) * (k as f32 / 8.0)).collect()
    }

    /// Ctrl+drag selects by a rectangle, in every tool and from wherever it starts: the atoms
    /// inside are added to the selection (what was selected stays, as in the app's 3D view),
    /// those outside are not, and nothing is drawn, moved or recorded for undo.
    #[test]
    fn ctrl_drag_adds_the_atoms_in_a_rectangle_in_every_tool() {
        for tool in [crate::Tool::Select, crate::Tool::Bond, crate::Tool::Eraser] {
            let mut editor = ChemStructEditor { tool: tool.clone(), ..Default::default() };
            let a = editor.molecule.add_atom("C".to_string(), [0.0, 0.0], 0);
            let b = editor.molecule.add_atom("C".to_string(), [1.5, 0.0], 0);
            let far = editor.molecule.add_atom("C".to_string(), [8.0, 6.0], 0);
            editor.molecule.add_bond(a, b, BondOrder::Single);
            editor.selected_atoms.insert(far);
            let before = editor.molecule.clone();
            let (sa, sb) = (editor.mol_to_screen([0.0, 0.0], MID), editor.mol_to_screen([1.5, 0.0], MID));
            let pad = egui::vec2(12.0, 12.0);

            // From the atom `a` itself, past `b`: a plain drag there would move `a` or draw a bond.
            primary_drag_along(&mut editor, &band_path(sa, sb.max(sa) + pad), ctrl());
            let label = format!("{tool:?}");
            assert!(editor.selected_atoms.contains(&a), "{label}: the atom the drag starts on");
            assert!(editor.selected_atoms.contains(&b), "{label}: the atom inside");
            assert!(editor.selected_atoms.contains(&far), "{label}: the old selection stays");
            assert_eq!(editor.molecule, before, "{label}: nothing drawn, moved or erased");
            assert!(editor.undo_stack.is_empty(), "{label}: selecting records no undo step");
            assert!(editor.gesture().is_none(), "{label}: the rectangle is gone once released");
        }
    }

    /// The rectangle takes only what lies inside it, and is shown while it is dragged.
    #[test]
    fn ctrl_drag_rectangle_is_shown_and_leaves_outside_atoms_alone() {
        let mut editor = ChemStructEditor { tool: crate::Tool::Select, ..Default::default() };
        let a = editor.molecule.add_atom("C".to_string(), [0.0, 0.0], 0);
        let b = editor.molecule.add_atom("C".to_string(), [6.0, 0.0], 0);
        let sa = editor.mol_to_screen([0.0, 0.0], MID);
        let (from, to) = (sa - egui::vec2(10.0, 10.0), sa + egui::vec2(10.0, 10.0));

        let ctx = egui::Context::default();
        let screen_rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 480.0));
        let frame = |editor: &mut ChemStructEditor, events| {
            crate::testkit::run_frame_with_modifiers(&ctx, screen_rect, editor, events, ctrl());
        };
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: ctrl(),
        };
        frame(&mut editor, vec![egui::Event::PointerMoved(from)]);
        frame(&mut editor, vec![button(from, true)]);
        for p in band_path(from, to).into_iter().skip(1) {
            frame(&mut editor, vec![egui::Event::PointerMoved(p)]);
        }
        let shown = editor.band_rect().expect("the rectangle is shown while dragged");
        assert!(shown.contains(sa) && shown.min.x <= from.x + 0.5 && shown.max.x >= to.x - 0.5, "{shown:?}");
        frame(&mut editor, vec![button(to, false)]);

        assert!(editor.selected_atoms.contains(&a));
        assert!(!editor.selected_atoms.contains(&b), "the atom outside the rectangle");
        assert!(editor.band_rect().is_none());
    }

    /// A rectangle with no area (Ctrl held on a click that barely moved) takes nothing in.
    #[test]
    fn band_select_with_no_area_selects_nothing() {
        let mut editor = ChemStructEditor::default();
        editor.molecule.add_atom("C".to_string(), [0.0, 0.0], 0);
        let at = editor.mol_to_screen([0.0, 0.0], MID);
        band_select(&mut editor, egui::Rect::from_two_pos(at, at + egui::vec2(0.0, 5.0)), MID);
        assert!(editor.selected_atoms.is_empty());
    }

    /// Delete with a bond selected removes that bond only: its atoms, and their other bonds,
    /// stay.
    #[test]
    fn deleting_a_selected_bond_removes_only_the_bond() {
        let mut editor = ChemStructEditor { tool: crate::Tool::Select, ..Default::default() };
        let (chain, bond, mid) = chain_with_distorted_middle_bond(&mut editor);
        primary_drag_along(&mut editor, &[mid], Default::default());

        assert!(editor.delete_selection());
        assert!(editor.molecule.bond_by_id(bond).is_none(), "the selected bond is deleted");
        assert_eq!(editor.molecule.atoms.len(), chain.len(), "no atom is deleted");
        assert_eq!(editor.molecule.bonds.len(), chain.len() - 2, "the other bonds stay");
        assert!(editor.selected_bonds.is_empty());
        assert!(editor.undo());
        assert!(editor.molecule.bond_by_id(bond).is_some(), "undo brings the bond back");
    }

    /// The Bond tool keeps its own click on a bond: it cycles the bond's order and selects
    /// nothing (bond selection is the Select tool's).
    #[test]
    fn bond_tool_click_on_a_bond_still_cycles_its_order() {
        let mut editor = ChemStructEditor::default();
        assert_eq!(editor.tool, crate::Tool::Bond);
        let (_, bond, mid) = chain_with_distorted_middle_bond(&mut editor);

        primary_drag_along(&mut editor, &[mid], Default::default());

        assert_eq!(editor.molecule.bond_by_id(bond).unwrap().order, BondOrder::Double);
        assert!(editor.selected_bonds.is_empty() && editor.selected_atoms.is_empty());
    }

    /// The Bond tool with `stereo` chosen, over a single bond from (0, 0) (at `MID`) to
    /// (3, 0), and that bond's id and atoms.
    fn bond_tool_over_single_bond(stereo: BondStereo) -> (ChemStructEditor, u32, [u32; 2]) {
        let mut editor =
            ChemStructEditor { tool: crate::Tool::Bond, current_bond_stereo: stereo, ..Default::default() };
        let a = editor.molecule.add_atom("C".to_string(), [0.0, 0.0], 0);
        let b = editor.molecule.add_atom("C".to_string(), [3.0, 0.0], 0);
        let bond = editor.molecule.add_bond(a, b, BondOrder::Single);
        (editor, bond, [a, b])
    }

    /// The screen point `t` of the way along the bond from `a` to `b`.
    fn along_bond(editor: &ChemStructEditor, a: u32, b: u32, t: f32) -> egui::Pos2 {
        let (p, q) = (editor.molecule.atom_by_id(a).unwrap().pos, editor.molecule.atom_by_id(b).unwrap().pos);
        editor.mol_to_screen([p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t], MID)
    }

    fn click_at(editor: &mut ChemStructEditor, at: egui::Pos2) {
        primary_drag_along(editor, &[at], Default::default());
    }

    /// Wedge tool: a click on a single bond makes it a wedge instead of a double bond, with
    /// the narrow end (the bond's `begin`) at the atom nearer the click; one undo puts the
    /// plain bond back.
    #[test]
    fn wedge_tool_click_on_a_single_bond_replaces_it_with_a_wedge() {
        for stereo in [BondStereo::WedgeUp, BondStereo::WedgeDown, BondStereo::HollowWedge] {
            // Nearer `a`: the bond keeps its direction.
            let (mut editor, bond, [a, b]) = bond_tool_over_single_bond(stereo.clone());
            let before = editor.molecule.clone();
            let at = along_bond(&editor, a, b, 0.35);
            click_at(&mut editor, at);
            let after = editor.molecule.bond_by_id(bond).unwrap().clone();
            assert_eq!(after.order, BondOrder::Single, "the bond stays single");
            assert_eq!(after.stereo, stereo);
            assert_eq!((after.begin, after.end), (a, b), "narrow end at the atom nearer the click");
            assert_eq!(editor.molecule.bonds.len(), 1, "no bond is added");
            assert_eq!(editor.molecule.atoms.len(), 2, "no atom is added");
            assert!(editor.undo(), "the replacement is undoable");
            assert_eq!(editor.molecule, before, "one undo restores the plain bond");

            // Nearer `b`: the wedge starts there.
            let (mut editor, bond, [a, b]) = bond_tool_over_single_bond(stereo.clone());
            let at = along_bond(&editor, a, b, 0.65);
            click_at(&mut editor, at);
            let after = editor.molecule.bond_by_id(bond).unwrap();
            assert_eq!(after.stereo, stereo);
            assert_eq!((after.begin, after.end), (b, a), "narrow end at the atom nearer the click");
        }
    }

    /// Wedge tool: a click on a bond that is already that wedge turns it round; a wedge of
    /// another kind is replaced, starting at the atom nearer the click.
    #[test]
    fn wedge_tool_click_on_a_wedge_reverses_or_replaces_it() {
        let (mut editor, bond, [a, b]) = bond_tool_over_single_bond(BondStereo::WedgeUp);
        let at = along_bond(&editor, a, b, 0.35);
        click_at(&mut editor, at);
        click_at(&mut editor, at);
        let after = editor.molecule.bond_by_id(bond).unwrap().clone();
        assert_eq!(after.stereo, BondStereo::WedgeUp);
        assert_eq!((after.begin, after.end), (b, a), "the second click turns the wedge round");
        click_at(&mut editor, at);
        let after = editor.molecule.bond_by_id(bond).unwrap().clone();
        assert_eq!((after.begin, after.end), (a, b), "and the third turns it back");

        editor.current_bond_stereo = BondStereo::WedgeDown;
        let at = along_bond(&editor, a, b, 0.65);
        click_at(&mut editor, at);
        let after = editor.molecule.bond_by_id(bond).unwrap();
        assert_eq!(after.stereo, BondStereo::WedgeDown, "another wedge replaces it");
        assert_eq!((after.begin, after.end), (b, a), "from the atom nearer the click");
    }

    /// The dative bond tool: a drag from a ligand's nitrogen to a metal draws an arrow from
    /// the nitrogen; a click on it turns it round, like a wedge.
    #[test]
    fn dative_tool_drag_draws_an_arrow_from_the_donor() {
        let mut editor =
            ChemStructEditor { tool: crate::Tool::Bond, current_bond_stereo: BondStereo::Dative, ..Default::default() };
        let n = editor.molecule.add_atom("N".to_string(), [0.0, 0.0], 0);
        let fe = editor.molecule.add_atom("Fe".to_string(), [3.0, 0.0], 2);
        let from = editor.mol_to_screen([0.0, 0.0], MID);
        let to = editor.mol_to_screen([3.0, 0.0], MID);
        let mid = egui::pos2((from.x + to.x) / 2.0, (from.y + to.y) / 2.0);
        primary_drag_along(&mut editor, &[from, mid, to], Default::default());
        assert_eq!(editor.molecule.bonds.len(), 1);
        let bond = editor.molecule.bonds[0].clone();
        assert_eq!((bond.order, bond.stereo), (BondOrder::Single, BondStereo::Dative));
        assert_eq!((bond.begin, bond.end), (n, fe), "from the nitrogen to the iron");

        let at = along_bond(&editor, n, fe, 0.35);
        click_at(&mut editor, at);
        let bond = editor.molecule.bond_by_id(bond.id).unwrap();
        assert_eq!((bond.begin, bond.end), (fe, n), "a click turns it round");
    }

    /// Clicking an ammine's nitrogen with the dative tool grows an arrow and leaves its three
    /// hydrogens: unlike a single bond, the arrow takes none of the nitrogen's valence.
    #[test]
    fn dative_tool_click_keeps_the_donors_hydrogens() {
        for (stereo, left) in [(BondStereo::Dative, 3), (BondStereo::None, 2)] {
            let mut editor =
                ChemStructEditor { tool: crate::Tool::Bond, current_bond_stereo: stereo.clone(), ..Default::default() };
            editor.current_element = "N".to_string();
            let n = editor.molecule.add_atom("N".to_string(), [0.0, 0.0], 0);
            for k in 0..3 {
                let a = (120.0 * k as f32 + 90.0).to_radians();
                let h = editor.molecule.add_atom("H".to_string(), [a.cos(), a.sin()], 0);
                editor.molecule.atom_by_id_mut(h).unwrap().group_h = true;
                editor.molecule.add_bond(n, h, BondOrder::Single);
            }
            let at = editor.mol_to_screen([0.0, 0.0], MID);
            click_at(&mut editor, at);
            let hydrogens = editor.molecule.atoms.iter().filter(|a| a.element == "H").count();
            assert_eq!(hydrogens, left, "{stereo:?}");
            assert_eq!(editor.molecule.bonds_for_atom(n).len(), left + 1, "{stereo:?}: grown");
        }
    }

    /// A style without a direction (bold) replaces a single bond the same way, keeps the
    /// bond's atoms as they were, and a second click takes it off again.
    #[test]
    fn bold_tool_click_on_a_single_bond_toggles_the_style() {
        let (mut editor, bond, [a, b]) = bond_tool_over_single_bond(BondStereo::Bold);
        let at = along_bond(&editor, a, b, 0.65);
        click_at(&mut editor, at);
        let after = editor.molecule.bond_by_id(bond).unwrap().clone();
        assert_eq!((after.order, after.stereo), (BondOrder::Single, BondStereo::Bold));
        assert_eq!((after.begin, after.end), (a, b));
        click_at(&mut editor, at);
        assert_eq!(editor.molecule.bond_by_id(bond).unwrap().stereo, BondStereo::None);
    }

    /// Wedge tool: a double bond is not a wedge's to replace; the click cycles its order. And
    /// with no style chosen a single bond still becomes a double bond.
    #[test]
    fn wedge_tool_leaves_multiple_bonds_to_the_order_cycle() {
        let (mut editor, bond, [a, b]) = bond_tool_over_single_bond(BondStereo::WedgeUp);
        editor.molecule.bond_by_id_mut(bond).unwrap().order = BondOrder::Double;
        let at = along_bond(&editor, a, b, 0.5);
        click_at(&mut editor, at);
        let after = editor.molecule.bond_by_id(bond).unwrap();
        assert_eq!((after.order.clone(), after.stereo.clone()), (BondOrder::Triple, BondStereo::None));

        let (mut editor, bond, [a, b]) = bond_tool_over_single_bond(BondStereo::None);
        let at = along_bond(&editor, a, b, 0.5);
        click_at(&mut editor, at);
        assert_eq!(editor.molecule.bond_by_id(bond).unwrap().order, BondOrder::Double);
    }

    /// Wedge tool: dragging from one atom of a single bond to the other replaces the bond with
    /// a wedge that starts where the drag did.
    #[test]
    fn wedge_tool_drag_along_a_single_bond_replaces_it_from_the_drag_start() {
        let (mut editor, bond, [a, b]) = bond_tool_over_single_bond(BondStereo::WedgeUp);
        let (from, to) = (along_bond(&editor, a, b, 1.0), along_bond(&editor, a, b, 0.0));
        let path: Vec<egui::Pos2> = (0..=10).map(|k| from + (to - from) * (k as f32 / 10.0)).collect();
        primary_drag_along(&mut editor, &path, Default::default());
        let after = editor.molecule.bond_by_id(bond).unwrap();
        assert_eq!((after.order.clone(), after.stereo.clone()), (BondOrder::Single, BondStereo::WedgeUp));
        assert_eq!((after.begin, after.end), (b, a), "the wedge starts on the atom the drag began on");
        assert_eq!(editor.molecule.bonds.len(), 1);
        assert_eq!(editor.undo_stack.len(), 1, "one undo step");
    }

    fn frag_shortcut(key: &str, fragment: &str) -> AtomShortcut {
        AtomShortcut {
            key: key.to_string(),
            ctrl: false,
            alt: false,
            action: AtomAction::Fragment { fragment: fragment.to_string() },
        }
    }

    /// Editor with a controlled element-shortcut set (independent of the user's on-disk config).
    /// The referenced fragments (O/OH/N/NH2/SH/Br/benzene) are all built-in.
    fn editor() -> ChemStructEditor {
        let mut e = ChemStructEditor::default();
        e.config.atom_shortcuts = vec![
            frag_shortcut("O", "O"),
            frag_shortcut("o", "OH"),
            frag_shortcut("N", "N"),
            frag_shortcut("n", "NH2"),
            frag_shortcut("s", "SH"),
            frag_shortcut("b", "Br"),
            frag_shortcut("a", "benzene"),
        ];
        e
    }

    /// Element keys (single-atom or heteroatom-rooted fragments) drop a lone atom of that
    /// element at the cursor — no stray carbon, no attached H group.
    #[test]
    fn element_keys_place_bare_atom_at_cursor() {
        for (key, want) in [("O", "O"), ("o", "O"), ("N", "N"), ("n", "N"), ("s", "S"), ("b", "Br")] {
            let mut e = editor();
            e.last_mouse_mol = [2.0, 3.0];
            assert!(place_element_at_cursor(&mut e, key), "key '{key}' should place an atom");
            assert_eq!(e.molecule.atoms.len(), 1, "key '{key}' must add exactly one atom");
            let atom = &e.molecule.atoms[0];
            assert_eq!(atom.element, want, "key '{key}' should place element {want}");
            assert_eq!(atom.pos, [2.0, 3.0], "key '{key}' should place at the cursor");
            assert!(e.molecule.bonds.is_empty(), "key '{key}' must not create bonds");
        }
    }

    /// Multi-atom carbon-rooted fragments (benzene) are NOT placed at the cursor; they fall
    /// through to the build-from-hotspot path.
    #[test]
    fn carbon_multi_fragments_do_not_place_at_cursor() {
        let mut e = editor();
        assert!(!place_element_at_cursor(&mut e, "a"), "benzene should not place at cursor");
        assert!(e.molecule.atoms.is_empty());
    }

    /// Fusing benzene onto a single bond yields a 6-membered ring sharing that bond:
    /// 6 atoms, 6 ring bonds, 3 double bonds.
    #[test]
    fn fuse_benzene_onto_bond_builds_aromatic_ring() {
        let mut e = editor();
        let a = e.molecule.add_atom("C".to_string(), [0.0, 0.0], 0);
        let b = e.molecule.add_atom("C".to_string(), [1.0, 0.0], 0);
        let bond_id = e.molecule.add_bond(a, b, BondOrder::Single);

        let frag = e.config.resolve_fragment("benzene").expect("benzene fragment");
        fuse_fragment_onto_bond(&mut e, bond_id, &frag);

        assert_eq!(e.molecule.atoms.len(), 6, "benzene fuse should yield 6 atoms");
        assert_eq!(e.molecule.bonds.len(), 6, "benzene fuse should yield 6 ring bonds");
        let doubles = e.molecule.bonds.iter().filter(|bd| bd.order == BondOrder::Double).count();
        assert_eq!(doubles, 3, "aromatic benzene should have 3 double bonds");
    }

    /// Cycling a bond's order is the mouse gesture for "make this a double bond", and it takes
    /// valence from both ends exactly as the `2`/`3` keys do — so a group's hydrogen goes with
    /// it. Cycling back down to single frees valence and must take nothing.
    #[test]
    fn cycling_a_bond_order_consumes_only_on_the_way_up() {
        let mut e = editor();
        let c = e.molecule.add_atom("C".to_string(), [0.0, 0.0], 0);
        let n = e.molecule.add_atom("N".to_string(), [1.5, 0.0], 0);
        let bid = e.molecule.add_bond(c, n, BondOrder::Single);
        let nh2 = crate::Config::embedded().resolve_fragment("NH2").expect("NH2 is a built-in fragment");
        let h = e.molecule.insert_fragment(&nh2, n, 0.0, false)[0];

        cycle_bond_order(&mut e, bid); // single → double: N is at 2 + 1 = 3, exactly full
        assert!(e.molecule.atom_by_id(h).is_some(), "a full valence is not an excess");

        cycle_bond_order(&mut e, bid); // double → triple: 3 + 1 = 4, over
        assert!(e.molecule.atom_by_id(h).is_none(), "the group's hydrogen has nowhere left to sit");
        assert_eq!(e.molecule.atoms.len(), 2);

        // Triple → single wraps back around; there is nothing left to take and nothing to undo.
        cycle_bond_order(&mut e, bid);
        assert_eq!(e.molecule.atoms.len(), 2);
        assert_eq!(e.molecule.bond_between(c, n).map(|b| b.order.clone()), Some(BondOrder::Single));
    }

    /// A ring fused onto an existing bond is a *regular* polygon **on that bond**, whatever the
    /// bond's length: every edge as long as the shared one, and no two atoms on one spot.
    #[test]
    fn fused_ring_is_regular_on_any_bond_length() {
        for shared in [1.0_f32, DEFAULT_BOND_LENGTH, 2.4] {
            for n in 3..=8usize {
                let mut e = ChemStructEditor::default();
                let a = e.molecule.add_atom("C".to_string(), [0.0, 0.0], 0);
                let b = e.molecule.add_atom("C".to_string(), [shared, 0.0], 0);
                let bond_id = e.molecule.add_bond(a, b, BondOrder::Single);

                fuse_ring_onto_bond(&mut e, bond_id, n);

                assert_eq!(e.molecule.atoms.len(), n, "ring {n} on a {shared} bond: atom count");
                assert_eq!(e.molecule.bonds.len(), n, "ring {n} on a {shared} bond: not closed");
                for bd in &e.molecule.bonds {
                    let p = e.molecule.atom_by_id(bd.begin).unwrap().pos;
                    let q = e.molecule.atom_by_id(bd.end).unwrap().pos;
                    let len = (p[0] - q[0]).hypot(p[1] - q[1]);
                    assert!(
                        (len - shared).abs() < 0.01,
                        "ring {n} fused onto a {shared} bond has a {len:.3} edge — not regular",
                    );
                }
            }
        }
    }
}
