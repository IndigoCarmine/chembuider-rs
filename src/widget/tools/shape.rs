//! The Shape tool: a drag draws a shape ([`ShapeKind`]) from end to end or from corner to corner
//! (a line's direction snaps to 15° steps unless Shift is held, which makes a box square
//! instead); a click puts one of the usual size there, a symbol for an atom beside the atom
//! clicked. What was drawn is left the selection, with its handles; a click on a shape that is
//! there selects that. Everything else is the default.

use super::{Cx, Gesture, Hit, ToolBehavior};
use crate::molecule::ShapeKind;
use crate::widget::interact::{self, ObjectDrag};
use crate::widget::{ChemStructEditor, Tool};

pub(crate) struct Shape;

fn kind(editor: &ChemStructEditor) -> Option<ShapeKind> {
    match editor.tool {
        Tool::Shape(kind) => Some(kind),
        _ => None,
    }
}

impl ToolBehavior for Shape {
    fn uses_shift_in_drags(&self) -> bool {
        true
    }

    /// A click puts a shape, so quick clicks put shapes rather than fit the view.
    fn draws_on_empty_click(&self) -> bool {
        true
    }

    fn on_click(&self, editor: &mut ChemStructEditor, cx: &Cx, at: egui::Pos2, hit: Hit) {
        let Some(kind) = kind(editor) else { return };
        let symbol = matches!(kind, ShapeKind::Symbol(_));
        match hit {
            Hit::Object(id) if !symbol && editor.molecule.object_by_id(id).is_some_and(|o| o.as_shape().is_some()) => {
                interact::select_object(editor, id);
            }
            Hit::Atom(atom) if matches!(kind, ShapeKind::Symbol(s) if s.is_for_an_atom()) => {
                if let Some([from, to]) = interact::beside_atom(editor, atom) {
                    interact::add_shape(editor, kind, from, to);
                }
            }
            _ => {
                let [from, to] = kind.placed(editor.screen_to_mol(at, cx.center));
                interact::add_shape(editor, kind, from, to);
            }
        }
    }

    /// Quick clicks put one shape each.
    fn on_double_click(&self, editor: &mut ChemStructEditor, cx: &Cx, at: egui::Pos2, hit: Hit) {
        self.on_click(editor, cx, at, hit);
    }

    fn on_drag_start(
        &self,
        editor: &mut ChemStructEditor,
        cx: &Cx,
        origin: egui::Pos2,
        _at: egui::Pos2,
        _hit: Hit,
    ) -> Option<Gesture> {
        if let Some(handle) = interact::shape_handle_at(editor, origin, cx.center) {
            return Some(Gesture::Object(handle));
        }
        let from = editor.screen_to_mol(origin, cx.center);
        Some(Gesture::Object(ObjectDrag::NewShape { kind: kind(editor)?, from, to: from }))
    }
}
