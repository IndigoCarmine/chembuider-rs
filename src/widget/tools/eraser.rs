//! The Eraser tool: a click removes what it is on, a drag all that it passes over, as one undo
//! step. Everything else is the default.

use std::collections::BTreeSet;

use super::{Cx, Gesture, Hit, ToolBehavior};
use crate::widget::ChemStructEditor;
use crate::widget::interact;

/// How far apart, in points, a drag looks for something to erase: less than anything is wide to
/// the pointer, so a quick stroke misses nothing.
const STEP: f32 = 3.0;

pub(crate) struct Eraser;

impl ToolBehavior for Eraser {
    fn on_click(&self, editor: &mut ChemStructEditor, _cx: &Cx, _at: egui::Pos2, hit: Hit) {
        interact::erase(editor, hit);
    }

    /// Quick clicks erase one thing each.
    fn on_double_click(&self, editor: &mut ChemStructEditor, cx: &Cx, at: egui::Pos2, hit: Hit) {
        self.on_click(editor, cx, at, hit);
    }

    fn on_drag_start(
        &self,
        editor: &mut ChemStructEditor,
        cx: &Cx,
        origin: egui::Pos2,
        at: egui::Pos2,
        _hit: Hit,
    ) -> Option<Gesture> {
        rub(editor, cx.center, origin, at);
        Some(Gesture::Erase { at })
    }
}

/// Erase all that lies between the screen points `from` and `to`.
///
/// A carbon left without its last bond goes too: it was drawn as the end of that bond only, and
/// would turn into a "C" (a methane) where the user rubbed something out.
pub(crate) fn rub(editor: &mut ChemStructEditor, center: egui::Pos2, from: egui::Pos2, to: egui::Pos2) {
    let steps = (from.distance(to) / STEP).ceil().max(1.0);
    for k in 0..=steps as u32 {
        let hit = editor.hit_at(from.lerp(to, k as f32 / steps), center);
        let ends: BTreeSet<u32> = match hit {
            Hit::Atom(id) => editor.molecule.neighbor_atom_ids(id).into_iter().collect(),
            Hit::Bond(id) => editor.molecule.bond_by_id(id).map(|b| [b.begin, b.end].into()).unwrap_or_default(),
            Hit::Object(_) | Hit::Empty => BTreeSet::new(),
        };
        interact::erase(editor, hit);
        for id in ends {
            let bare = editor.molecule.atom_by_id(id).is_some_and(|a| a.element == "C" && a.charge == 0)
                && editor.molecule.neighbor_atom_ids(id).is_empty();
            if bare {
                interact::erase(editor, Hit::Atom(id));
            }
        }
    }
}
