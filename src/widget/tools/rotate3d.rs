//! The 3D rotation tool: a drag turns a structure in space, as ChemDraw's 3D rotation tool
//! does. Clicks and keys are the default behaviour.
//!
//! What turns is the selection when there is one; else the structure the drag starts on (an
//! atom or a bond of it); else, from empty canvas, the whole drawing. It turns about the
//! centroid of its atoms in space, like a trackball: dragging to the right turns it about the
//! screen's vertical axis and dragging down about its horizontal axis, the near side following
//! the pointer, by [`RADIANS_PER_PIXEL`] for each pixel dragged (whatever the zoom). The
//! drawing follows the drag as it goes; the release keeps it as one undo step and Escape
//! puts it back. Each atom is left with its depth ([`Atom::z`](crate::molecule::Atom::z)), so
//! the structure can be turned on later, here or in ChemDraw.

use super::{Cx, Gesture, Hit, ToolBehavior};
use crate::molecule::depth::{self, Rotation3};
use crate::widget::ChemStructEditor;

/// How far a drag of one pixel turns: half a degree, so a drag across a 360-pixel drawing
/// turns it half round.
pub(crate) const RADIANS_PER_PIXEL: f32 = std::f32::consts::PI / 360.0;

/// A 3D turn in progress.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Rotate3DDrag {
    /// The atoms that turn and where each was in space when the drag began.
    points: Vec<(u32, [f32; 3])>,
    /// What they turn about: their centroid in space.
    center: [f32; 3],
    /// The turn so far.
    rotation: Rotation3,
    /// Where the pointer was (screen) when the turn was last brought up to date.
    last: egui::Pos2,
}

pub(crate) struct Rotate3D;

impl ToolBehavior for Rotate3D {
    fn on_drag_start(
        &self,
        editor: &mut ChemStructEditor,
        _cx: &Cx,
        origin: egui::Pos2,
        _at: egui::Pos2,
        hit: Hit,
    ) -> Option<Gesture> {
        start(editor, origin, hit).map(Gesture::Rotate3D)
    }
}

/// The atoms a turn begun on `hit` takes: the selection's (with the hydrogens folded into their
/// labels), else the structure under the press, else every atom.
pub(crate) fn atoms_to_turn(editor: &ChemStructEditor, hit: Hit) -> Vec<u32> {
    let mol = &editor.molecule;
    let mut ids: Vec<u32> = if !editor.selected_atoms.is_empty() {
        let mut ids: Vec<u32> = editor
            .selected_atoms
            .iter()
            .copied()
            .filter(|&id| mol.atom_by_id(id).is_some())
            .collect();
        let folded: Vec<u32> = ids
            .iter()
            .flat_map(|&id| mol.neighbor_atom_ids(id))
            .filter(|&n| {
                mol.atom_by_id(n).is_some_and(|a| a.group_h) && !editor.selected_atoms.contains(&n)
            })
            .collect();
        ids.extend(folded);
        ids
    } else {
        match hit {
            Hit::Atom(id) => mol.connected_atoms(id),
            Hit::Bond(id) => mol
                .bond_by_id(id)
                .map(|b| mol.connected_atoms(b.begin))
                .unwrap_or_default(),
            Hit::Object(_) | Hit::Empty => mol.atoms.iter().map(|a| a.id).collect(),
        }
    };
    ids.sort_unstable();
    ids.dedup();
    ids
}

/// Begin a turn pressed at `origin` on `hit`; nothing to begin when fewer than two atoms would
/// turn (one atom turned about itself stays where it is).
fn start(editor: &ChemStructEditor, origin: egui::Pos2, hit: Hit) -> Option<Rotate3DDrag> {
    let ids = atoms_to_turn(editor, hit);
    if ids.len() < 2 {
        return None;
    }
    let points = editor.molecule.points_3d(&ids);
    let center = depth::centroid(&points)?;
    Some(Rotate3DDrag {
        points,
        center,
        rotation: depth::IDENTITY,
        last: origin,
    })
}

/// The pointer moved to `at` (screen): turn further by the drag since the last move, and put
/// the atoms where the whole turn so far takes them.
pub(crate) fn drag(editor: &mut ChemStructEditor, turn: &mut Rotate3DDrag, at: egui::Pos2) {
    let d = at - turn.last;
    if d == egui::Vec2::ZERO {
        return;
    }
    turn.last = at;
    turn.rotation = depth::compose(
        &depth::trackball(d.x, d.y, RADIANS_PER_PIXEL),
        &turn.rotation,
    );
    editor
        .molecule
        .place_turned(&turn.points, turn.center, &turn.rotation);
}
