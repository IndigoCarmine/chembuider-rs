//! The Bond tool: draws. A click makes an atom the chosen element, or grows a bond from one that is
//! that element already; it retypes a bond with the chosen order and style, and puts a new atom on
//! empty canvas. A drag from an atom draws a bond to
//! wherever it is let go. Everything else is the default.

use super::{Cx, Gesture, Hit, ToolBehavior, default};
use crate::widget::ChemStructEditor;
use crate::widget::interact;

pub(crate) struct Bond;

impl ToolBehavior for Bond {
    /// A click on empty canvas puts an atom, so quick clicks there put atoms (and a bond from
    /// the first: the second lands on it) rather than fit the view.
    fn draws_on_empty_click(&self) -> bool {
        true
    }

    fn on_click(&self, editor: &mut ChemStructEditor, cx: &Cx, at: egui::Pos2, hit: Hit) {
        match hit {
            Hit::Atom(atom) => {
                // A label (`NO_2`, `Ph`) is no element, so it differs from every one.
                let chosen = editor.current_element.clone();
                if editor.molecule.atom_by_id(atom).is_some_and(|a| a.element != chosen) {
                    interact::replace_element(editor, atom, &chosen);
                } else {
                    interact::grow_bond(editor, atom, cx.center);
                }
            }
            Hit::Bond(bond) => {
                // With a wedge (or another stereo style) chosen, a single bond becomes that
                // style, its narrow end at the atom nearer the click.
                let narrow = interact::nearer_bond_atom(editor, bond, editor.screen_to_mol(at, cx.center));
                interact::retype_bond_with_tool(editor, bond, narrow);
            }
            Hit::Empty => {
                let pos = editor.screen_to_mol(at, cx.center);
                let id = editor.molecule.add_atom(editor.current_element.clone(), pos, 0);
                editor.hotspot_atom = Some(id);
            }
            Hit::Object(_) => default::on_click(editor, cx, at, hit),
        }
    }

    /// Quick clicks on an atom do what as many single clicks do; a text or table is
    /// edited, as by default.
    fn on_double_click(&self, editor: &mut ChemStructEditor, cx: &Cx, at: egui::Pos2, hit: Hit) {
        match hit {
            Hit::Object(_) => default::on_double_click(editor, cx, at, hit),
            _ => self.on_click(editor, cx, at, hit),
        }
    }

    fn on_drag_start(
        &self,
        editor: &mut ChemStructEditor,
        cx: &Cx,
        origin: egui::Pos2,
        at: egui::Pos2,
        hit: Hit,
    ) -> Option<Gesture> {
        // From an atom, or one the pointer has just crossed (a press slightly off it).
        let from = match hit {
            Hit::Atom(atom) => Some(atom),
            Hit::Empty => editor.hovered_atom,
            Hit::Bond(_) | Hit::Object(_) => None,
        };
        match from {
            Some(from) => Some(Gesture::DrawBond { from, end: at }),
            None => default::on_drag_start(editor, cx, origin, at, hit),
        }
    }
}
