pub mod analysis;
#[cfg(test)]
mod appearance_tests;
pub mod bond_menu;
pub(crate) mod chemdraw_look;
mod compound;
mod conditions;
#[cfg(test)]
mod curly_tests;
pub mod draw;
#[cfg(test)]
mod feel_tests;
pub mod fonts;
#[cfg(test)]
mod frame_timing_tests;
#[cfg(test)]
pub(crate) mod ime_tests;
pub mod interact;
#[cfg(test)]
mod keyboard_solver;
#[cfg(test)]
mod keyboard_tests;
#[cfg(test)]
mod lasso_fill_tests;
pub(crate) mod layout;
mod line_style;
pub mod on_arrow;
#[cfg(test)]
mod page_tests;
#[cfg(test)]
mod render_tests;
pub mod rich_text;
pub mod scene;
#[cfg(test)]
mod shape_tests;
pub mod text_format;
pub(crate) mod tools;
pub mod view;

#[cfg(test)]
mod align_tests;
#[cfg(test)]
mod on_arrow_tests;
#[cfg(test)]
mod ring_fusion_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod straighten_tests;

pub use view::{FitOptions, ViewTransform};

use crate::config::Config;
use crate::i18n::{self, Msg};
use crate::input::{self, Command, InputMap, Recommended, View, ViewAction};
use crate::molecule::straighten::{Turn, plan_turn_of_bond, plan_turns};
use crate::molecule::{ArrowKind, BondOrder, BondStereo, DoublePosition, Molecule, PageObject, TextAlign};
use crate::render::{DisplayList, RenderOpts};
use serde::{Deserialize, Serialize};
use std::collections::{HashSet, VecDeque};

pub const DEFAULT_BOND_LENGTH: f32 = 1.5;

/// How close two geometric scores must be to count as a tie when the editor chooses where
/// to draw (a new bond's direction, a fragment's mirror image). Such ties on the 30° grid are
/// exact in theory, but `f32` rounding tips them differently on each platform's maths library.
/// A tie keeps the choice the code makes for equal scores.
const PLACEMENT_TIE: f32 = 1e-3;

/// The colour of the small note under one of the canvas's own boxes.
const BOX_NOTE: egui::Color32 = egui::Color32::from_rgb(40, 90, 200);

/// Marker prefix on the clipboard text so paste can recognise our own format and
/// ignore unrelated text. The remainder is JSON (`ClipMol`).
const CLIP_PREFIX: &str = "chembuilder-mol:";

#[derive(Serialize, Deserialize)]
struct ClipAtom {
    element: String,
    pos: [f32; 2],
    /// The depth of a structure turned in 3D ([`Atom::z`](crate::molecule::Atom::z)), so a
    /// pasted copy turns on as the original does; left out when there is none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    z: Option<f32>,
    charge: i8,
    /// Keeps a group's folded hydrogen folded across copy/paste. Defaulted so older clipboard
    /// text parses.
    #[serde(default)]
    group_h: bool,
    /// The label colour ([`Atom::color`](crate::molecule::Atom::color)); left out when there
    /// is none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    color: Option<[u8; 4]>,
    /// The structure's drop shadow ([`Atom::shadow`](crate::molecule::Atom::shadow)), as for
    /// `color`: a pasted structure keeps it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    shadow: Option<crate::molecule::Shadow>,
    /// The label's bold, italic, font and size ([`Atom::label_style`](crate::molecule::Atom::label_style)),
    /// as for `color`.
    #[serde(default, skip_serializing_if = "crate::molecule::LabelStyle::is_plain")]
    label_style: crate::molecule::LabelStyle,
}

#[derive(Serialize, Deserialize)]
struct ClipBond {
    begin: usize,
    end: usize,
    order: BondOrder,
    #[serde(default)]
    stereo: BondStereo,
    #[serde(default)]
    double_position: DoublePosition,
    /// The line colour ([`Bond::color`](crate::molecule::Bond::color)), as for [`ClipAtom::color`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    color: Option<[u8; 4]>,
    /// The line width ([`Bond::width`](crate::molecule::Bond::width)), as for the colour.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    width: Option<f32>,
}

/// A ring fill on the clipboard: atom *indices* (positions within `ClipMol::atoms`, not ids,
/// which change on paste) plus the straight RGBA color.
#[derive(Serialize, Deserialize)]
struct ClipRingFill {
    atoms: Vec<usize>,
    color: [u8; 4],
}

/// A page text on the clipboard (reaction conditions, a caption): what a [`PageText`] is, but
/// its id, which paste gives anew, and its ChemDraw source, which a copy is not.
///
/// [`PageText`]: crate::molecule::PageText
#[derive(Serialize, Deserialize)]
struct ClipText {
    pos: [f32; 2],
    text: String,
    #[serde(default)]
    align: crate::molecule::TextAlign,
    /// The text colour, as for [`ClipAtom::color`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    color: Option<[u8; 4]>,
}

/// One end of a curly arrow on the clipboard: what [`CurlyEnd`](crate::molecule::CurlyEnd) is,
/// with atom *indices* into `ClipMol::atoms` for ids, and a bond named by its two atoms.
#[derive(Serialize, Deserialize)]
enum ClipCurlyEnd {
    Atom(usize),
    Bond {
        begin: usize,
        end: usize,
        #[serde(alias = "side")]
        onto: usize,
    },
    Between(usize, usize),
    Point([f32; 2]),
}

/// A curly arrow on the clipboard: what a [`CurlyArrow`](crate::molecule::CurlyArrow) is, its
/// ends tied to the copied atoms.
#[derive(Serialize, Deserialize)]
struct ClipCurly {
    #[serde(alias = "tail")]
    from: ClipCurlyEnd,
    #[serde(alias = "head")]
    to: ClipCurlyEnd,
    #[serde(default)]
    flip: bool,
    #[serde(default)]
    kind: crate::molecule::CurlyKind,
    #[serde(default)]
    dots: bool,
    /// The free shape ([`CurlyArrow::path`](crate::molecule::CurlyArrow::path)): relative to the
    /// ends, so it pastes as it was.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    path: Vec<[f32; 2]>,
}

/// A self-contained copy of a sub-structure (atoms + the bonds among them), used for
/// clipboard copy/paste. Atom indices in bonds are positions within `atoms`.
#[derive(Serialize, Deserialize)]
struct ClipMol {
    atoms: Vec<ClipAtom>,
    bonds: Vec<ClipBond>,
    /// Colored ring interiors. Defaulted so older clipboard text parses.
    #[serde(default)]
    ring_fills: Vec<ClipRingFill>,
    /// Page texts; left out when there are none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    texts: Vec<ClipText>,
    /// Curly arrows, as for `texts`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    curly: Vec<ClipCurly>,
    /// The copied part with all it says, which is what is pasted. The lists above say what
    /// versions before this field read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    molecule: Option<Molecule>,
}

/// How much of what was pasted must be in view for the view to stay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reveal {
    /// All of it: it is all there is.
    All,
    /// Its middle.
    Middle,
}

/// How many of the copied atoms are looked for, to tell whether the original is still there.
const PASTE_PROBE: usize = 64;

/// `part` as clipboard text.
fn clip_text(part: &Molecule) -> Option<String> {
    let index: std::collections::HashMap<u32, usize> = part.atoms.iter().enumerate().map(|(i, a)| (a.id, i)).collect();
    let atoms = part.atoms.iter().map(|a| ClipAtom {
        element: a.element.clone(),
        pos: a.pos,
        z: a.z,
        charge: a.charge,
        group_h: a.group_h,
        color: a.color,
        shadow: a.shadow,
        label_style: a.label_style,
    });
    let bonds = part.bonds.iter().filter_map(|b| {
        Some(ClipBond {
            begin: *index.get(&b.begin)?,
            end: *index.get(&b.end)?,
            order: b.order.clone(),
            stereo: b.stereo.clone(),
            double_position: b.double_position,
            color: b.color,
            width: b.width,
        })
    });
    let ring_fills = part.ring_fills.iter().filter_map(|rf| {
        let atoms: Option<Vec<usize>> = rf.atoms.iter().map(|id| index.get(id).copied()).collect();
        Some(ClipRingFill { atoms: atoms?, color: rf.color })
    });
    let texts = part.objects.iter().filter_map(|o| o.as_text()).map(|t| ClipText {
        pos: t.pos,
        text: t.text.clone(),
        align: t.align,
        color: t.color,
    });
    let curly = part.curly_arrows().filter_map(|c| {
        let end = |e: &crate::molecule::CurlyEnd| -> Option<ClipCurlyEnd> {
            use crate::molecule::CurlyEnd;
            Some(match *e {
                CurlyEnd::Atom(a) => ClipCurlyEnd::Atom(*index.get(&a)?),
                CurlyEnd::Bond { bond, onto } => {
                    let b = part.bond_by_id(bond)?;
                    ClipCurlyEnd::Bond {
                        begin: *index.get(&b.begin)?,
                        end: *index.get(&b.end)?,
                        onto: *index.get(&onto)?,
                    }
                }
                CurlyEnd::Between(a, b) => ClipCurlyEnd::Between(*index.get(&a)?, *index.get(&b)?),
                CurlyEnd::Point(p) => ClipCurlyEnd::Point(p),
            })
        };
        Some(ClipCurly {
            from: end(&c.from)?,
            to: end(&c.to)?,
            flip: c.flip,
            kind: c.kind,
            dots: c.dots,
            path: c.path.clone(),
        })
    });
    let clip = ClipMol {
        atoms: atoms.collect(),
        bonds: bonds.collect(),
        ring_fills: ring_fills.collect(),
        texts: texts.collect(),
        curly: curly.collect(),
        molecule: Some(part.clone()),
    };
    serde_json::to_string(&clip).ok().map(|json| format!("{CLIP_PREFIX}{json}"))
}
pub const SCALE_FACTOR: f32 = 50.0;
pub const NODE_HIT_RADIUS_PX: f32 = 15.0;
pub const BOND_HIT_THRESHOLD_PX: f32 = 8.0;

#[derive(Debug, Clone, PartialEq)]
pub enum Tool {
    Select,
    Bond,
    Eraser,
    /// Draw a reaction or equilibrium arrow: drag from tail to head (the direction snaps to
    /// 15° steps; hold Shift for any angle), or click to place one of the default length.
    Arrow(ArrowKind),
    /// Place or edit a text (reaction conditions, captions): click empty canvas to start one,
    /// click a text to edit it. Enter or a click elsewhere commits, Shift+Enter starts a new
    /// line, Escape cancels; a text left empty is removed.
    Text,
    /// Draw a curly (electron-pushing) arrow: press on an atom (a lone pair) or a bond (its
    /// electrons, moving onto the atom nearer the press), drag to the atom or bond they go to,
    /// and release; Shift at the release on an atom points the head at the bond being made.
    /// What is stored is the arrow's meaning (source and target); it is drawn from that
    /// ([`crate::molecule::curly::layout`]). Its handles reshape it: control points, knots (a
    /// double-click adds or removes one; on a control point it restores the automatic shape),
    /// and the ends, which dragged elsewhere change its roles.
    CurlyArrow(crate::molecule::CurlyKind),
    /// Draw a shape on the page ([`crate::molecule::PageShape`]): an arrow of another kind, a
    /// symbol, a rectangle, an orbital, a TLC plate, …. Drag it out (Shift: any angle, or a
    /// square), or click to put one of the usual size; a symbol for an atom clicked on that goes
    /// beside it. The shape drawn is selected: its handles reshape it, with this tool and the
    /// Select tool.
    Shape(crate::molecule::ShapeKind),
    /// Turn a structure in space, as ChemDraw's 3D rotation tool does: drag to turn the
    /// selection (else the structure under the press, else the whole drawing) about its centroid
    /// like a trackball. The drawing is its projection; each atom keeps its depth
    /// ([`Atom::z`](crate::molecule::Atom::z)), written to CDX/CDXML as `xyz`. Escape during the
    /// drag puts it back; each drag is one undo step. Wedges are left as they are. Clicks and
    /// keys are the Select tool's.
    Rotate3D,
}

/// An arrow on the page of any kind but a curly one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AnyArrow {
    /// One a reaction can have ([`PageArrow`](crate::molecule::PageArrow)).
    Page(ArrowKind),
    /// One that is a shape ([`PageShape`](crate::molecule::PageShape)).
    Shape(crate::molecule::ArrowShape),
}

impl AnyArrow {
    fn of(object: &PageObject) -> Option<Self> {
        match object {
            PageObject::Arrow(a) => Some(AnyArrow::Page(a.kind)),
            PageObject::Shape(s) => s.arrow_shape().map(AnyArrow::Shape),
            _ => None,
        }
    }

    /// The tool that draws it.
    pub fn tool(self) -> Tool {
        match self {
            AnyArrow::Page(kind) => Tool::Arrow(kind),
            AnyArrow::Shape(shape) => Tool::Shape(crate::molecule::ShapeKind::Arrow(shape)),
        }
    }
}

impl std::fmt::Display for Tool {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Tool::Select => write!(f, "Select"),
            Tool::Bond => write!(f, "Bond"),
            Tool::Eraser => write!(f, "Eraser"),
            Tool::Arrow(ArrowKind::Reaction) => write!(f, "Reaction Arrow"),
            Tool::Arrow(ArrowKind::Equilibrium) => write!(f, "Equilibrium Arrow"),
            Tool::Text => write!(f, "Text"),
            Tool::CurlyArrow(crate::molecule::CurlyKind::Pair) => write!(f, "Curly Arrow"),
            Tool::CurlyArrow(crate::molecule::CurlyKind::Single) => write!(f, "Fish-hook Arrow"),
            Tool::Shape(_) => write!(f, "Shape"),
            Tool::Rotate3D => write!(f, "3D Rotate"),
        }
    }
}

/// Give `field` the keyboard unless it has it. Asking for it again would end what an input method is
/// composing in it, so a box that asked every frame could not be typed Japanese into.
pub(crate) fn keep_focus(field: &egui::Response) {
    if !field.has_focus() {
        field.request_focus();
    }
}

/// Whether an input method is composing text after this frame's events, or `None` if they do not say.
fn composing(ui: &egui::Ui) -> Option<bool> {
    ui.input(|i| {
        i.events.iter().rev().find_map(|e| match e {
            egui::Event::Ime(egui::ImeEvent::Preedit { text, .. }) => Some(!text.is_empty()),
            egui::Event::Ime(egui::ImeEvent::Commit(_)) => Some(false),
            _ => None,
        })
    })
}

/// A page text being typed or edited ([`ChemStructEditor::text_edit`]).
#[derive(Debug, Clone, PartialEq)]
pub struct TextEditState {
    /// The text being edited, or `None` for a new one, added when committed.
    pub id: Option<u32>,
    /// Where the text is anchored (see [`PageText::pos`](crate::molecule::PageText::pos)).
    pub pos: [f32; 2],
    pub align: TextAlign,
    /// The markup typed so far, lines separated by `\n`.
    pub text: String,
    /// The selection in [`text`](Self::text) (char indices, start ≤ end) as of the last frame
    /// the box had the keyboard: what a format bar's changes apply to.
    pub selection: Option<std::ops::Range<usize>>,
    /// A selection to give the box on its next frame (set when formatting rewrote the text).
    pub pending_selection: Option<std::ops::Range<usize>>,
    /// Symbol typing: what is typed goes into ChemDraw's Symbol font (Ctrl+G).
    pub symbol: bool,
    /// An atom of the structure that a new text is to be the name of.
    pub names: Option<u32>,
    /// While an input method composes text (Japanese before it is converted and confirmed): the text
    /// before that. What is composed is in [`text`](Self::text) already, and is not to be rewritten.
    pub composing_from: Option<String>,
}

impl TextEditState {
    /// A new, empty text anchored at `pos`.
    pub fn new(pos: [f32; 2]) -> Self {
        Self {
            id: None,
            pos,
            align: TextAlign::Left,
            text: String::new(),
            selection: None,
            pending_selection: None,
            symbol: false,
            names: None,
            composing_from: None,
        }
    }
}

/// A reaction-table cell being typed into ([`ChemStructEditor::table_edit`]).
#[derive(Debug, Clone, PartialEq)]
pub struct TableCellEdit {
    /// The table ([`ReactionTable::id`](crate::molecule::ReactionTable::id)).
    pub id: u32,
    pub cell: crate::reaction::edit::CellRef,
    /// What has been typed: a value with an optional unit (`1.5`, `250 mg`, `2 M`).
    pub text: String,
    /// Why the last Enter was refused, shown under the box.
    pub error: Option<String>,
}

pub struct ChemStructEditor {
    pub molecule: Molecule,
    pub tool: Tool,
    pub current_element: String,
    pub current_bond_order: BondOrder,
    pub zoom: f32,
    pub pan: egui::Vec2,

    pub selected_atoms: HashSet<u32>,
    /// Bonds selected on their own, by clicking them with the Select tool. A selected bond
    /// stands for its two atoms when the selection is laid out, and for itself when deleted. A
    /// bond whose two atoms are selected is covered through them without being listed here.
    pub selected_bonds: HashSet<u32>,

    /// The drag in progress (drawing a bond, a lasso, moving or turning things): see
    /// [`tools::Gesture`].
    gesture: Option<tools::ActiveGesture>,

    pub hovered_atom: Option<u32>,
    pub hovered_bond: Option<u32>,

    /// The "active" atom for keyboard navigation (hotspot).
    pub hotspot_atom: Option<u32>,

    /// The "active" bond for keyboard bond actions (order, stereo, ring/fragment fusion), so
    /// they work without hovering. Set with Shift+arrow from [`hotspot_atom`](Self::hotspot_atom);
    /// cleared by Space/Tab or by moving the atom hotspot.
    pub hotspot_bond: Option<u32>,

    /// Set while the next press of a ring key would go on from where a ring left off.
    ring_repeat: Option<RingRepeat>,

    /// Set while the keys build on what the last one drew, though the pointer rests elsewhere.
    onward: Option<Onward>,

    /// Loaded keyboard/fragment configuration (from JSON).
    pub config: Config,

    /// Label text-edit mode: (atom_id, current_text).
    /// While Some, keyboard input goes to the text field instead of shortcuts.
    pub label_edit: Option<(u32, String)>,

    /// The label `x` was last pressed on without effect, because it has no reading there or no room for its
    /// bonds or its charge. The editor
    /// only sets it; a host that tells the user takes it (`Option::take`) after `show`.
    pub unexpanded_label: Option<String>,

    /// The labels the last `x` left as they are, each once, with the reason: the one it was pressed on first
    /// (it is [`unexpanded_label`](Self::unexpanded_label) too), then others of the selection. The editor
    /// only sets it; a host that tells the user takes it after `show`.
    pub unexpanded_labels: Vec<(String, crate::label_chain::Unexpanded)>,

    /// What there is to tell of the named structures and their labels: why an edit was not made, or what
    /// became of a name. The editor only adds to it; a host that tells the user takes them after `show`.
    pub compound_notices: Vec<crate::molecule::CompoundNotice>,

    /// Keystrokes (key and text events) this frame could not take in their place, handed on to
    /// the start of the next frame, ahead of anything typed since.
    ///
    /// A quick typist, or a slow frame, puts several keystrokes in one frame, and they must
    /// come out as they would one per frame. Three cases cannot be handled within the frame:
    /// - what follows the `t` that opens [`label_edit`](Self::label_edit) is the label's
    ///   text (`tPh`), but the editor only reads input from the next frame on;
    /// - undo and redo act ahead of the tools' keys, so one with keys before it, or a second
    ///   one, waits for the next frame together with everything after it;
    /// - the canvas sits out the frame in which a click closes the label editor, so the keys
    ///   after that click wait for the next one.
    carried_keys: Vec<egui::Event>,

    /// Undo history (molecule snapshots, newest at back).
    pub undo_stack: VecDeque<crate::molecule::Molecule>,

    /// Redo history (newest at back). Cleared whenever a new edit is pushed onto `undo_stack`.
    pub redo_stack: VecDeque<crate::molecule::Molecule>,

    /// Where the keyboard was aiming at each state of `undo_stack`, last to last. A press moves
    /// the target onto what it just drew, so undoing the press has to put the target back: the
    /// keyboard has no other way to get one once its target is gone.
    undo_targets: VecDeque<KeyboardTarget>,

    /// How many edits have asked for an undo step: tells an edit of the drawing from another
    /// drawing put in its place.
    edits: u64,

    /// The drawing whose layout frames are laid out ([`layout`]); `None` for one without frames.
    settled: Option<layout::Settled>,
    /// What the last undo step took from the history, while its frames may still undo it.
    given_up: Option<layout::GivenUp>,
    /// Something was put on an arrow since the drawing was last laid out.
    unplaced: bool,
    /// The visual centroids of what is in its layout frames.
    ink: layout::InkCache,

    /// The layout frame made or clicked last ([`selected_layout`](Self::selected_layout)).
    layout_selection: Option<u32>,

    /// Set by a click on a frame's border ([`take_clicked_layout`](Self::take_clicked_layout)).
    layout_clicked: Option<u32>,

    /// The layout frame whose border the pointer is on.
    pub(crate) hovered_layout: Option<u32>,

    /// The same for `redo_stack`.
    redo_targets: VecDeque<KeyboardTarget>,

    /// Stereo type applied to newly drawn bonds.
    pub current_bond_stereo: BondStereo,

    /// Last known mouse position in molecule coordinates (for no-target atom placement).
    pub last_mouse_mol: [f32; 2],

    /// Whether a pointer was actually over the canvas this frame. In keyboard-only use
    /// [`last_mouse_mol`](Self::last_mouse_mol) is stale; element keys use this to choose
    /// between dropping an atom at the cursor and retargeting the hotspot.
    pub pointer_active: bool,

    /// Where the pointer was over the canvas (screen coordinates) at the end of the last frame:
    /// where it still was when this frame's first events came in.
    pointer_screen: Option<egui::Pos2>,
    /// Where the pointer is taken to be over the canvas now ([`Self::hover_at`]): for a key, where
    /// it was at the press.
    hover_screen: Option<egui::Pos2>,

    /// Active background cleanup computation, if any (None when idle).
    pub cleanup_job: Option<crate::molecule::cleanup::CleanupJob>,
    /// How the structures being cleaned up are turned, and the page objects that turn along.
    cleanup_turns: Vec<(crate::molecule::straighten::Turn, Vec<u32>)>,
    /// Which bond of each structure a clean-up leaves exactly level or upright. One bond selected
    /// alone is that bond instead (see [`toggle_cleanup`](Self::toggle_cleanup)).
    pub straighten: crate::molecule::Straighten,

    /// How far off the shaft what is placed over or under an arrow is, in points, in a drawing that has
    /// nothing placed yet; one that has keeps to [its own gap](Self::placed_arrow_gap)
    /// ([`place_on_arrow`](Self::place_on_arrow), [`set_arrow_gap`](Self::set_arrow_gap)).
    pub arrow_gap: f32,

    /// Starts the runs behind [`toggle_cleanup`](Self::toggle_cleanup); the built-in cleanup
    /// unless replaced with [`set_cleanup_engine`](Self::set_cleanup_engine).
    cleanup_engine: Box<dyn crate::molecule::cleanup::CleanupEngine + Send + Sync>,

    /// Previous-frame state of the "V" key (Windows OS-level Ctrl+V edge detection).
    #[cfg(windows)]
    last_v_down: bool,

    /// Whether this editor saw the press of the pointer button now down (or just released) on
    /// its canvas. A click or a drag whose press it never saw — one that began on a dialog or a
    /// menu before this editor was shown, or on another document's canvas in the same place —
    /// is not its to act on.
    pub(crate) press_seen: bool,
    /// A press now is for closing something: a popup (a host's menu or list, a right-click menu),
    /// which closes when the button is let go, or the box of a text or a table's cell.
    pub(crate) press_closes: bool,

    /// The angle box, while it is open: the selection is turned by the angle typed into it
    /// (see [`open_rotate_input`](Self::open_rotate_input)).
    rotate_edit: Option<RotateEdit>,

    /// The angle last entered in the angle box, offered again the next time it opens.
    rotate_last_text: String,

    /// Screen rects of the atom labels painted last frame, so a wide label ("CO2Et") is
    /// clickable over its whole text. One frame of lag is fine: hover runs before drawing.
    last_label_rects: std::collections::HashMap<u32, egui::Rect>,
    /// Where the canvas is on screen, once it has been shown.
    canvas: Option<egui::Rect>,

    /// Set by [`request_fit`](Self::request_fit); the next `ui()` fits the view and clears it.
    fit_requested: bool,
    /// Set by a paste: the next `ui()` fits the view when what was pasted is out of it.
    reveal_pasted: Option<Reveal>,

    /// The bond under the pointer when the canvas was last right-clicked: what the host's
    /// context menu acts on. Kept until [`clear_context_bond`](Self::clear_context_bond).
    context_bond: Option<u32>,

    /// Selected page objects (arrows, texts), by id: moved, deleted and rotated with the
    /// selected atoms.
    pub selected_objects: HashSet<u32>,

    /// The page object under the pointer (when no atom is).
    pub hovered_object: Option<u32>,

    /// The page text being typed, while the text box is open. Keyboard input goes to it.
    pub text_edit: Option<TextEditState>,
    /// What was last copied from the text box with labels in it: as text, and as it is.
    copied_labels: Option<(String, String)>,

    /// Set while [`text_edit`](Self::text_edit) is the box of an arrow's conditions.
    conditions: Option<conditions::Conditions>,
    /// The drawing as its named structures were last brought up to date with it.
    seen: Option<compound::Seen>,

    /// A reaction-table cell being typed into, while its box is open.
    pub table_edit: Option<TableCellEdit>,

    /// Screen rects of the page texts and tables painted last frame, for hit testing, as for
    /// labels; and the cells of each table.
    last_object_rects: std::collections::HashMap<u32, egui::Rect>,
    last_table_cells: std::collections::HashMap<u32, Vec<(crate::reaction::edit::CellRef, egui::Rect)>>,

    /// The style new page texts are given where their characters set none (font, size, bold,
    /// italic); follows the format bar ([`text_format`]).
    pub new_text_style: rich_text::SpanStyle,
    /// How a new text is aligned ([`set_text_align`](Self::set_text_align)).
    pub new_text_align: TextAlign,

    /// Rects a host's text UI (a format bar) covers, registered with
    /// [`keep_text_edit_open_over`](Self::keep_text_edit_open_over) since the last frame.
    text_ui_rects: Vec<egui::Rect>,
}

/// What [`ChemStructEditor::show`] hands back: the canvas response, for a host to attach a
/// [`context_menu`](egui::Response::context_menu) to, and whether the molecule was modified.
pub struct EditorResponse {
    pub response: egui::Response,
    pub modified: bool,
}

impl Default for ChemStructEditor {
    fn default() -> Self {
        Self {
            molecule: Molecule::default(),
            tool: Tool::Bond,
            current_element: "C".to_string(),
            current_bond_order: BondOrder::Single,
            zoom: 1.0,
            pan: egui::Vec2::ZERO,
            selected_atoms: HashSet::new(),
            selected_bonds: HashSet::new(),
            gesture: None,
            hovered_atom: None,
            hovered_bond: None,
            hotspot_atom: None,
            hotspot_bond: None,
            ring_repeat: None,
            onward: None,
            config: Config::default(),
            label_edit: None,
            unexpanded_label: None,
            unexpanded_labels: Vec::new(),
            compound_notices: Vec::new(),
            seen: None,
            carried_keys: Vec::new(),
            undo_stack: VecDeque::new(),
            redo_stack: VecDeque::new(),
            undo_targets: VecDeque::new(),
            edits: 0,
            settled: None,
            given_up: None,
            unplaced: false,
            ink: Default::default(),
            layout_selection: None,
            layout_clicked: None,
            hovered_layout: None,
            redo_targets: VecDeque::new(),
            current_bond_stereo: BondStereo::None,
            last_mouse_mol: [0.0; 2],
            pointer_active: false,
            pointer_screen: None,
            hover_screen: None,
            cleanup_job: None,
            cleanup_turns: Vec::new(),
            straighten: Default::default(),
            arrow_gap: crate::molecule::on_arrow::DEFAULT_ARROW_GAP,
            cleanup_engine: Box::new(crate::molecule::cleanup::DefaultCleanupEngine),
            #[cfg(windows)]
            last_v_down: false,
            press_seen: false,
            press_closes: false,
            rotate_edit: None,
            rotate_last_text: "90".to_string(),
            last_label_rects: std::collections::HashMap::new(),
            canvas: None,
            fit_requested: false,
            reveal_pasted: None,
            context_bond: None,
            selected_objects: HashSet::new(),
            hovered_object: None,
            text_edit: None,
            copied_labels: None,
            conditions: None,
            table_edit: None,
            last_object_rects: std::collections::HashMap::new(),
            last_table_cells: std::collections::HashMap::new(),
            new_text_style: rich_text::SpanStyle::default(),
            new_text_align: TextAlign::Left,
            text_ui_rects: Vec::new(),
        }
    }
}

/// What [`ChemStructEditor::align_reactions`] has done.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Aligned {
    /// How many structures lie as another of their reaction does now.
    pub alike: usize,
    /// How many have their counterpart but do not lie as it does whichever way they are turned: they
    /// are drawn as its mirror image, or in another shape.
    pub unlike: usize,
    /// Whether anything was turned or moved.
    pub changed: bool,
}

/// Where the keyboard is aiming: [`hotspot_atom`](ChemStructEditor::hotspot_atom) and
/// [`hotspot_bond`](ChemStructEditor::hotspot_bond).
#[derive(Debug, Clone, Default)]
pub(crate) struct KeyboardTarget {
    atom: Option<u32>,
    bond: Option<u32>,
    ring_repeat: Option<RingRepeat>,
    onward: Option<Onward>,
}

/// The atom the keys act on ahead of the one under the pointer: the second attachment position of
/// what the last key drew ([`Fragment::next_attach_idx`](crate::molecule::fragment::Fragment)).
///
/// It holds while the pointer rests where it was at that press, give or take a hand's tremble
/// ([`Onward::STILL`]). While it does it *is* [`ChemStructEditor::hovered_atom`], so all that
/// asks what is pointed at, the marks on the canvas included, sees the atom the next key acts on.
#[derive(Debug, Clone)]
pub(crate) struct Onward {
    atom: u32,
    /// Where the pointer was at the press (screen).
    at: egui::Pos2,
}

impl Onward {
    /// How far (points) the pointer may stray and still count as resting: as far as egui lets it
    /// go during a click.
    const STILL: f32 = 6.0;
}

/// Where pressing a ring key again goes on from: the hotspot the ring left, or if that has no room
/// another atom of the ring.
#[derive(Debug, Clone)]
pub(crate) struct RingRepeat {
    /// The key that drew the ring.
    pub(crate) key: String,
    /// The hotspot it left, the only one this applies to.
    pub(crate) from: u32,
    /// The atom to act on instead.
    pub(crate) atom: u32,
}

/// Drop the oldest of `targets` beyond `len`, the size of the history they go with. The histories
/// are public and can be cleared without them; what is aligned is the newest end.
fn keep_newest(targets: &mut VecDeque<KeyboardTarget>, len: usize) {
    while targets.len() > len {
        targets.pop_front();
    }
}

impl ChemStructEditor {
    /// Push a snapshot of the current molecule state for undo.
    /// Deduplicates: does nothing if the state is identical to the last snapshot.
    pub fn push_undo(&mut self) {
        self.push_undo_aimed_at(self.keyboard_target());
    }

    /// [`push_undo`](Self::push_undo), with `target` as what undo goes back to aiming at: a press
    /// has already moved the target by the time it is known to be an undo step.
    pub(crate) fn push_undo_aimed_at(&mut self, target: KeyboardTarget) {
        self.edits += 1;
        let same = self.undo_stack.back() == Some(&self.molecule);
        if !same {
            let mut oldest = (None, None);
            if self.undo_stack.len() >= 50 {
                oldest.0 = self.undo_stack.pop_front();
            }
            self.undo_stack.push_back(self.molecule.clone());
            self.undo_targets.push_back(target);
            if self.undo_targets.len() > self.undo_stack.len() {
                oldest.1 = self.undo_targets.pop_front();
            }
            keep_newest(&mut self.undo_targets, self.undo_stack.len());
            let redo = (std::mem::take(&mut self.redo_stack), std::mem::take(&mut self.redo_targets));
            // Only the frames, what is placed on arrows and the labels can undo the step again.
            let steps = self.undo_stack.len();
            self.given_up = (self.lays_out() || self.seen.is_some()).then_some(layout::GivenUp { steps, oldest, redo });
        }
    }

    pub(crate) fn keyboard_target(&self) -> KeyboardTarget {
        KeyboardTarget {
            atom: self.hotspot_atom,
            bond: self.hotspot_bond,
            ring_repeat: self.ring_repeat.clone(),
            onward: self.onward.clone(),
        }
    }

    /// Aim the keyboard at `target`, or at as much of it as the drawing still has.
    fn aim_at(&mut self, target: KeyboardTarget) {
        self.hotspot_atom = target.atom.filter(|&id| self.molecule.atom_by_id(id).is_some());
        self.hotspot_bond = target.bond.filter(|&id| self.molecule.bond_by_id(id).is_some());
        self.ring_repeat = target.ring_repeat;
        self.onward = target.onward;
    }

    /// Let the keys go on from `atom`, the second attachment position of what one has just drawn:
    /// the hotspot moves there, and with a pointer over the canvas so does what it points at,
    /// until it moves.
    pub(crate) fn go_on_from(&mut self, atom: u32) {
        self.hotspot_atom = Some(atom);
        self.onward = self.hover_screen.map(|at| Onward { atom, at });
    }

    /// The atom held under a pointer at `at` by [`Self::go_on_from`], if any.
    pub(crate) fn onward_atom(&self, at: Option<egui::Pos2>) -> Option<u32> {
        let held = self.onward.as_ref()?;
        let still = at?.distance(held.at) <= Onward::STILL;
        (still && self.molecule.atom_by_id(held.atom).is_some()).then_some(held.atom)
    }

    /// Let the keys act on the atom under the pointer again, though it has not moved since one
    /// drew something with a second attachment position
    /// ([`Fragment::next_attach_idx`](crate::molecule::fragment::Fragment)). For a host that
    /// presses keys on the user's behalf, for a tool of its own.
    pub fn aim_at_pointer(&mut self) {
        self.onward = None;
    }

    /// Put the drawing back to before the last undo step without undoing it, for a host that makes
    /// the change again with another value (a slider still being dragged): done after this, it goes
    /// in the same step. False when there is no step.
    pub fn restart_step(&mut self) -> bool {
        let Some(before) = self.undo_stack.back() else { return false };
        self.molecule = before.clone();
        // What was laid out for the last value is not what the next one changes.
        self.settle();
        true
    }

    /// The bond the canvas was right-clicked on, for the host's context menu. The pointer is
    /// over the menu while it is open, so the hover cannot say this; read it inside the
    /// [`context_menu`](egui::Response::context_menu) closure of [`show`](Self::show)'s response.
    pub fn context_bond(&self) -> Option<u32> {
        self.context_bond
    }

    /// Forget the context-menu bond (once the menu has closed).
    pub fn clear_context_bond(&mut self) {
        self.context_bond = None;
    }

    /// Give bond `bond_id` an order and line style in one undo step — what a ChemDraw-style
    /// bond menu's "Single ▸ Hashed Wedged" or "Double" does. Raising the order consumes the
    /// group hydrogens it leaves no room for, as the order keys do. A style is drawn only on a
    /// single bond, so it is dropped for any higher order. Returns false when the bond does
    /// not exist or already looks like this.
    pub fn set_bond_type(&mut self, bond_id: u32, order: BondOrder, stereo: BondStereo) -> bool {
        let stereo = if order == BondOrder::Single { stereo } else { BondStereo::None };
        let Some(bond) = self.molecule.bond_by_id(bond_id) else { return false };
        if bond.order == order && bond.stereo == stereo {
            return false;
        }
        self.push_undo();
        interact::edit_bond_type(self, bond_id, order, stereo);
        true
    }

    /// Choose which side of bond `bond_id` its double-bond line goes on ([`DoublePosition`]).
    /// One undo step; false when the bond does not exist or already has this position.
    pub fn set_bond_double_position(&mut self, bond_id: u32, position: DoublePosition) -> bool {
        match self.molecule.bond_by_id(bond_id) {
            Some(bond) if bond.double_position != position => {}
            _ => return false,
        }
        self.push_undo();
        if let Some(bond) = self.molecule.bond_by_id_mut(bond_id) {
            bond.double_position = position;
        }
        true
    }

    /// Delete bond `bond_id` (its atoms stay). One undo step; false when there is no such bond.
    pub fn delete_bond(&mut self, bond_id: u32) -> bool {
        if self.molecule.bond_by_id(bond_id).is_none() {
            return false;
        }
        self.push_undo();
        self.molecule.remove_bond(bond_id);
        for slot in [&mut self.hovered_bond, &mut self.hotspot_bond, &mut self.context_bond] {
            if *slot == Some(bond_id) {
                *slot = None;
            }
        }
        true
    }

    /// Fill the smallest ring passing through `atom_id` with `color` (straight RGBA), drawn
    /// behind the bonds, as one undo step. Returns false (and does nothing) when the atom is on
    /// no ring.
    pub fn fill_ring_at(&mut self, atom_id: u32, color: [u8; 4]) -> bool {
        match self.molecule.smallest_ring_containing(atom_id) {
            Some(ring) => {
                self.push_undo();
                self.molecule.set_ring_fill(ring, color);
                true
            }
            None => false,
        }
    }

    /// The atoms the selection covers: the selected atoms and both ends of every selected bond
    /// (the Select tool can pick bonds on their own).
    fn selection_atom_ids(&self) -> Vec<u32> {
        let mut ids: Vec<u32> = self.selected_atoms.iter().copied().collect();
        for b in self.selected_bonds.iter().filter_map(|&id| self.molecule.bond_by_id(id)) {
            ids.extend([b.begin, b.end]);
        }
        ids.sort_unstable();
        ids.dedup();
        ids
    }

    /// Fill the ring the current selection points at.
    ///
    /// A selection of two or more atoms (a selected bond counts as its two atoms) *is* the ring
    /// the user means, so it wins over the hotspot: every ring confined to it is filled, as one
    /// undo step. Otherwise the smallest ring through one seed atom (a selected atom, else the
    /// hotspot). Returns false when there is no seed or it is on no ring.
    pub fn fill_selected_ring(&mut self, color: [u8; 4]) -> bool {
        let sel = self.selection_atom_ids();
        if sel.len() >= 2 {
            let rings = self.molecule.rings_from_atoms(&sel);
            if !rings.is_empty() {
                self.push_undo();
                for ring in rings {
                    self.molecule.set_ring_fill(ring, color);
                }
                return true;
            }
        }
        let seed = sel.first().copied().or(self.hotspot_atom);
        match seed {
            Some(a) => self.fill_ring_at(a, color),
            None => false,
        }
    }

    /// Remove ring fills the selection points at, as one undo step. Returns true if any went.
    ///
    /// As for [`fill_selected_ring`](Self::fill_selected_ring), a selection of two or more atoms
    /// (or bonds) is what the user means, whatever the hotspot: every fill whose ring lies
    /// within it goes, else every fill whose ring holds all of it (a selected bond of a filled
    /// ring), else nothing. Otherwise the fill through the hotspot, or through the one selected
    /// atom, goes.
    pub fn clear_selected_ring_fill(&mut self) -> bool {
        let sel = self.selection_atom_ids();
        if sel.len() >= 2 {
            let inside = |atoms: &[u32]| atoms.iter().all(|a| sel.binary_search(a).is_ok());
            let holds = |atoms: &[u32]| sel.iter().all(|a| atoms.contains(a));
            let within = self.molecule.ring_fills.iter().any(|rf| inside(&rf.atoms));
            let goes = |atoms: &[u32]| if within { inside(atoms) } else { holds(atoms) };
            if !self.molecule.ring_fills.iter().any(|rf| goes(&rf.atoms)) {
                return false;
            }
            self.push_undo();
            self.molecule.ring_fills.retain(|rf| !goes(&rf.atoms));
            return true;
        }
        let seed = self.hotspot_atom.or_else(|| sel.first().copied());
        match seed {
            Some(a) if self.molecule.ring_fills.iter().any(|rf| rf.atoms.contains(&a)) => {
                self.push_undo();
                self.molecule.clear_ring_fill_containing(a)
            }
            _ => false,
        }
    }

    /// Give the selected bonds — those selected on their own and those with both atoms selected
    /// — the line colour `color` (straight RGBA; `None` is the style's colour), as one undo step.
    /// Their atoms' labels keep their own colour. Returns false when no selected bond changes.
    /// The selected shapes take it too: it is the colour of all of one.
    pub fn set_selected_bond_color(&mut self, color: Option<[u8; 4]>) -> bool {
        let selected = |b: &crate::molecule::Bond| {
            self.selected_bonds.contains(&b.id)
                || (self.selected_atoms.contains(&b.begin) && self.selected_atoms.contains(&b.end))
        };
        let ids: Vec<u32> =
            self.molecule.bonds.iter().filter(|b| selected(b) && b.color != color).map(|b| b.id).collect();
        let of_shape = color.unwrap_or([0, 0, 0, 255]);
        let shapes: Vec<u32> = self.selected_shapes().filter(|s| s.color() != of_shape).map(|s| s.id).collect();
        if ids.is_empty() && shapes.is_empty() {
            return false;
        }
        self.push_undo();
        for b in self.molecule.bonds.iter_mut().filter(|b| ids.contains(&b.id)) {
            b.color = color;
        }
        for o in &mut self.molecule.objects {
            if let PageObject::Shape(s) = o
                && shapes.contains(&s.id)
            {
                s.set_color(of_shape);
            }
        }
        true
    }

    /// Give the selected bonds — as [`set_selected_bond_color`](Self::set_selected_bond_color)
    /// picks them — lines `width` points wide (`None` is the style's width), as one undo step. A
    /// width is kept within [`Bond::WIDTH_RANGE`](crate::molecule::Bond::WIDTH_RANGE). Returns
    /// false when no selected bond changes.
    pub fn set_selected_bond_width(&mut self, width: Option<f32>) -> bool {
        let range = crate::molecule::Bond::WIDTH_RANGE;
        let width = width.map(|w| w.clamp(*range.start(), *range.end()));
        let selected = |b: &crate::molecule::Bond| {
            self.selected_bonds.contains(&b.id)
                || (self.selected_atoms.contains(&b.begin) && self.selected_atoms.contains(&b.end))
        };
        let ids: Vec<u32> =
            self.molecule.bonds.iter().filter(|b| selected(b) && b.width != width).map(|b| b.id).collect();
        if ids.is_empty() {
            return false;
        }
        self.push_undo();
        for b in self.molecule.bonds.iter_mut().filter(|b| ids.contains(&b.id)) {
            b.width = width;
        }
        true
    }

    /// Give the labels of the selected atoms and the selected texts the text colour `color`
    /// (straight RGBA; `None` is the style's colour), as one undo step. Bonds keep their own
    /// colour. Returns false when nothing selected changes.
    pub fn set_selected_text_color(&mut self, color: Option<[u8; 4]>) -> bool {
        use crate::molecule::PageObject;
        let atoms: Vec<u32> = self
            .molecule
            .atoms
            .iter()
            .filter(|a| self.selected_atoms.contains(&a.id) && a.color != color)
            .map(|a| a.id)
            .collect();
        let texts: Vec<u32> = self
            .molecule
            .objects
            .iter()
            .filter(|o| self.selected_objects.contains(&o.id()))
            .filter(|o| matches!(o, PageObject::Text(t) if t.color != color))
            .map(|o| o.id())
            .collect();
        if atoms.is_empty() && texts.is_empty() {
            return false;
        }
        self.push_undo();
        for a in self.molecule.atoms.iter_mut().filter(|a| atoms.contains(&a.id)) {
            a.color = color;
        }
        for o in self.molecule.objects.iter_mut() {
            if let PageObject::Text(t) = o
                && texts.contains(&t.id)
            {
                t.color = color;
            }
        }
        true
    }

    /// The structures (connected atoms) the selection touches — through a selected atom or
    /// bond — or every structure when nothing at all is selected, as their atom ids. A
    /// selection of page objects alone touches none, and a selected layout frame the structures
    /// in it.
    fn selected_structures(&self) -> Vec<Vec<u32>> {
        let mut structures = self.molecule.structures();
        if let Some(frame) = self.selected_layout() {
            let inside: HashSet<u32> = frame.cells.iter().flat_map(|c| c.atoms.iter().copied()).collect();
            structures.retain(|atoms| atoms.iter().any(|a| inside.contains(a)));
            return structures;
        }
        let sel = self.selection_atom_ids();
        if !sel.is_empty() || !self.selected_objects.is_empty() {
            structures.retain(|atoms| atoms.iter().any(|a| sel.binary_search(a).is_ok()));
        }
        structures
    }

    /// Set the drop shadow of the structures the selection touches (through a selected atom or
    /// bond), or of every structure when nothing is selected; `None` removes theirs. One undo
    /// step. Other structures keep theirs. Returns false when nothing changes. Atoms drawn
    /// afterwards carry no shadow of their own. While they are bonded to the structure they cast
    /// its shadow, but a branch of them cut off later casts none.
    pub fn set_shadow(&mut self, shadow: Option<crate::molecule::Shadow>) -> bool {
        // Each atom of each structure carries the shadow, so it stays the structure's however the
        // structure is edited afterwards (see `Atom::shadow`).
        let atoms: HashSet<u32> = self.selected_structures().into_iter().flatten().collect();
        let changes = self.molecule.atoms.iter().any(|a| atoms.contains(&a.id) && a.shadow != shadow);
        if !changes {
            return false;
        }
        self.push_undo();
        for a in self.molecule.atoms.iter_mut().filter(|a| atoms.contains(&a.id)) {
            a.shadow = shadow;
        }
        true
    }

    /// Give the structures the selection touches (through a selected atom or bond), or every
    /// structure when nothing is selected, the preset `design`
    /// ([`PresetDesign::apply`](crate::molecule::design::PresetDesign::apply)): their bonds'
    /// line style, width, colour and band, their labels' colour and face, and their shadow. One
    /// undo step. Returns false when nothing changes.
    pub fn apply_design(&mut self, design: &crate::molecule::design::PresetDesign) -> bool {
        self.format_structures(|mol, atoms| design.apply(mol, atoms, true))
    }

    /// Give the structures the selection touches (or every structure) the line style `style`
    /// ([`LineStyle::apply`](crate::molecule::LineStyle::apply)); their colours and widths stay.
    /// One undo step. Returns false when nothing changes.
    pub fn apply_line_style(&mut self, style: crate::molecule::LineStyle) -> bool {
        self.format_structures(|mol, atoms| style.apply(mol, atoms))
    }

    /// Give the structures the selection touches (or every structure) the colour style `style`
    /// ([`ColorStyle::apply`](crate::molecule::design::ColorStyle::apply)); their line styles
    /// and widths stay. One undo step. Returns false when nothing changes.
    pub fn apply_color_style(&mut self, style: &crate::molecule::design::ColorStyle) -> bool {
        self.format_structures(|mol, atoms| style.apply(mol, atoms))
    }

    /// The atoms a design, line style or colour style applies to: those of the structures the
    /// selection touches (through a selected atom or bond, or in the selected layout frame), or of
    /// every structure when nothing is selected.
    pub fn styled_atoms(&self) -> HashSet<u32> {
        self.selected_structures().into_iter().flatten().collect()
    }

    /// `format` the atoms of the structures the selection touches (or of every structure)
    /// ([`styled_atoms`](Self::styled_atoms)), as one undo step when it changes anything (what
    /// it returns): how a panel of a design's settings makes each change.
    pub fn format_structures(
        &mut self,
        format: impl FnOnce(&mut crate::molecule::Molecule, &HashSet<u32>) -> bool,
    ) -> bool {
        let atoms = self.styled_atoms();
        let mut next = self.molecule.clone();
        if !format(&mut next, &atoms) {
            return false;
        }
        self.push_undo();
        self.molecule = next;
        true
    }

    /// The drop shadow of the first structure the selection touches, or of the first structure
    /// when nothing is selected (what a shadow control shows); `None` when it casts none.
    pub fn selected_shadow(&self) -> Option<crate::molecule::Shadow> {
        let first = self.selected_structures().into_iter().next()?;
        first.iter().find_map(|&id| self.molecule.atom_by_id(id)?.shadow)
    }

    /// Build a fragment from the current selection and save it to `fragments/<name>.json`.
    /// The attach point (the atom that will bond to the rest of a molecule on insertion) is
    /// the hotspot atom when it is part of the selection, otherwise the lowest-id selected atom.
    /// Only bonds whose both endpoints are selected are included. Positions are stored relative
    /// to the attach atom. The new fragment is also registered in the live config for immediate use.
    pub fn save_selection_as_fragment(&mut self, name: &str) -> Result<usize, String> {
        use crate::config::{FragAtomDef, FragBondDef, FragmentDef};

        let name = name.trim();
        // The name becomes `fragments/<name>.json`; refuse one that is not a plain file name.
        crate::molecule::fragment::Fragment::validate_name(name)?;
        let mut ids: Vec<u32> = self.selected_atoms.iter().copied().collect();
        if ids.is_empty() {
            return Err("select the atoms to save first (Select tool)".into());
        }
        ids.sort_unstable();

        let attach_id = match self.hotspot_atom {
            Some(h) if ids.contains(&h) => h,
            _ => ids[0],
        };
        let attach_idx = ids.iter().position(|&i| i == attach_id).unwrap();
        let base = self.molecule.atom_by_id(attach_id).ok_or("attach atom missing")?.pos;

        let atoms: Vec<FragAtomDef> = ids
            .iter()
            .map(|&id| {
                let a = self.molecule.atom_by_id(id).unwrap();
                FragAtomDef {
                    element: a.element.clone(),
                    pos: [a.pos[0] - base[0], a.pos[1] - base[1]],
                    charge: a.charge,
                }
            })
            .collect();

        let bonds: Vec<FragBondDef> = self
            .molecule
            .bonds
            .iter()
            .filter_map(|b| {
                let begin = ids.iter().position(|&i| i == b.begin)?;
                let end = ids.iter().position(|&i| i == b.end)?;
                Some(FragBondDef { begin, end, order: b.order.clone() })
            })
            .collect();

        let def = FragmentDef { name: name.to_string(), atoms, bonds, attach_idx, next_attach_idx: None };

        std::fs::create_dir_all("fragments").map_err(|e| e.to_string())?;
        let path = format!("fragments/{}.json", name);
        let json = serde_json::to_string_pretty(&def).map_err(|e| e.to_string())?;
        std::fs::write(&path, json).map_err(|e| e.to_string())?;

        // Register in the live config (override by name) so it's usable without restart.
        match self.config.fragments.iter_mut().find(|f| f.name == name) {
            Some(slot) => *slot = def,
            None => self.config.fragments.push(def),
        }
        Ok(ids.len())
    }

    /// What a copy takes: the selection as a drawing of its own ([`Molecule::part`]; a selected
    /// bond brings its two atoms), or the whole drawing when nothing is selected. `None` when
    /// there is nothing to copy. A selected layout frame is copied with all it lays out,
    /// what is on its arrows too.
    pub fn copied_part(&self) -> Option<Molecule> {
        if let Some(frame) = self.selected_layout() {
            let (atoms, objects) = self.molecule.things_in_layout(frame);
            return Some(self.molecule.part(&atoms, &objects));
        }
        let nothing =
            self.selected_atoms.is_empty() && self.selected_bonds.is_empty() && self.selected_objects.is_empty();
        let part = if nothing {
            self.molecule.clone()
        } else {
            let ends = self.molecule.bonds.iter().filter(|b| self.selected_bonds.contains(&b.id));
            let atoms = self.selected_atoms.iter().copied().chain(ends.flat_map(|b| [b.begin, b.end])).collect();
            self.molecule.part(&atoms, &self.selected_objects)
        };
        (!part.is_blank()).then_some(part)
    }

    /// Serialize the current selection (or the whole molecule when nothing is selected)
    /// into clipboard text ([`copied_part`](Self::copied_part)). Returns None if there is
    /// nothing to copy.
    pub fn copy_to_string(&self) -> Option<String> {
        clip_text(&self.copied_part()?)
    }

    /// Copy the selection (or the whole molecule when nothing is selected) to the system
    /// clipboard, as Ctrl+C does: for a host's Edit menu. Returns false when there is nothing to
    /// copy.
    pub fn copy(&self, ctx: &egui::Context) -> bool {
        let Some(part) = self.copied_part() else { return false };
        let Some(text) = clip_text(&part) else { return false };
        self.copy_to_clipboard(ctx, &part, text);
        true
    }

    /// Publish a copy to the system clipboard. On Windows this also attaches a CDX blob under
    /// the "ChemDraw Interchange Format" so the structure can be pasted into ChemDraw.
    #[cfg(windows)]
    fn copy_to_clipboard(&self, _ctx: &egui::Context, part: &Molecule, text: String) {
        let emf = crate::molecule::image::molecule_to_emf_styled(part, &self.config.style)
            .map(crate::clipboard::OwnedEmf::new);
        let png = crate::molecule::image::molecule_to_png_styled(part, &self.config.style);
        let dib = crate::molecule::image::molecule_to_dib_styled(part, &self.config.style);
        let cdx = crate::molecule::cdx::molecule_to_cdx_bytes(part);
        let embed = crate::molecule::ole::molecule_to_ole_embed(part);
        let descriptor = embed.as_ref().map(|_| crate::molecule::ole::object_descriptor(part));
        if crate::clipboard::set_clipboard(
            &text,
            emf,
            png.as_deref(),
            dib.as_deref(),
            cdx.as_deref(),
            embed.as_deref(),
            descriptor.as_deref(),
        )
        .is_err()
        {
            // Fall back to egui's text-only clipboard if the native path fails.
            _ctx.copy_text(text);
        }
    }

    #[cfg(not(windows))]
    fn copy_to_clipboard(&self, ctx: &egui::Context, _part: &Molecule, text: String) {
        ctx.copy_text(text);
    }

    /// Parse clipboard text in our format and paste the atoms/bonds and texts, offset slightly
    /// so the copy is visible, leaving what was pasted selected. Returns true if anything was
    /// added.
    pub fn paste_from_string(&mut self, text: &str) -> bool {
        let json = match text.strip_prefix(CLIP_PREFIX) {
            Some(rest) => rest,
            None => return false, // not our format
        };
        let Ok(clip) = serde_json::from_str::<ClipMol>(json) else { return false };
        let nothing = clip.atoms.is_empty() && clip.texts.is_empty() && clip.curly.is_empty();
        if nothing && clip.molecule.as_ref().is_none_or(Molecule::is_blank) {
            return false;
        }
        if let Some(copied) = &clip.molecule {
            return self.paste_copied(copied);
        }
        // The pasted atoms join the molecule a running cleanup is rewriting; stop it first.
        self.cancel_cleanup();
        self.push_undo();
        const OFFSET: [f32; 2] = [DEFAULT_BOND_LENGTH, DEFAULT_BOND_LENGTH];
        let new_ids: Vec<u32> = clip
            .atoms
            .iter()
            .map(|a| {
                let id =
                    self.molecule.add_atom(a.element.clone(), [a.pos[0] + OFFSET[0], a.pos[1] + OFFSET[1]], a.charge);
                if let Some(atom) = self.molecule.atom_by_id_mut(id) {
                    atom.group_h = a.group_h;
                    atom.z = a.z;
                    atom.color = a.color;
                    atom.shadow = a.shadow;
                    atom.label_style = a.label_style;
                }
                id
            })
            .collect();
        for b in &clip.bonds {
            if let (Some(&begin), Some(&end)) = (new_ids.get(b.begin), new_ids.get(b.end)) {
                let bid = self.molecule.add_bond(begin, end, b.order.clone());
                if bid != 0
                    && let Some(bond) = self.molecule.bond_by_id_mut(bid)
                {
                    bond.stereo = b.stereo.clone();
                    bond.double_position = b.double_position;
                    bond.color = b.color;
                    bond.width = b.width;
                }
            }
        }
        // Restore ring fills, remapping the copied atom indices to the freshly created ids.
        for rf in &clip.ring_fills {
            let ids: Option<Vec<u32>> = rf.atoms.iter().map(|i| new_ids.get(*i).copied()).collect();
            if let Some(ids) = ids {
                self.molecule.set_ring_fill(ids, rf.color);
            }
        }
        let new_texts: Vec<u32> = clip
            .texts
            .into_iter()
            .map(|t| {
                self.molecule.push_object(crate::molecule::PageObject::Text(crate::molecule::PageText {
                    id: 0,
                    pos: [t.pos[0] + OFFSET[0], t.pos[1] + OFFSET[1]],
                    text: t.text,
                    align: t.align,
                    source: None,
                    color: t.color,
                }))
            })
            .collect();
        let mut new_objects = new_texts;
        for c in &clip.curly {
            let end = |e: &ClipCurlyEnd| -> Option<crate::molecule::CurlyEnd> {
                use crate::molecule::CurlyEnd;
                let atom = |i: usize| new_ids.get(i).copied();
                Some(match *e {
                    ClipCurlyEnd::Atom(i) => CurlyEnd::Atom(atom(i)?),
                    ClipCurlyEnd::Bond { begin, end, onto } => CurlyEnd::Bond {
                        bond: self.molecule.bond_between(atom(begin)?, atom(end)?)?.id,
                        onto: atom(onto)?,
                    },
                    ClipCurlyEnd::Between(a, b) => CurlyEnd::Between(atom(a)?, atom(b)?),
                    ClipCurlyEnd::Point(p) => CurlyEnd::Point([p[0] + OFFSET[0], p[1] + OFFSET[1]]),
                })
            };
            if let (Some(from), Some(to)) = (end(&c.from), end(&c.to)) {
                let arrow = crate::molecule::CurlyArrow {
                    flip: c.flip,
                    dots: c.dots,
                    path: c.path.clone(),
                    ..crate::molecule::CurlyArrow::new(from, to, c.kind)
                };
                new_objects.push(self.molecule.add_curly_arrow(arrow));
            }
        }
        self.selected_atoms = new_ids.into_iter().collect();
        self.selected_bonds.clear();
        self.selected_objects = new_objects.into_iter().collect();
        true
    }

    /// Paste `copied`, copied here or in another editor: a bond length right and down of the
    /// original while that is still where it was, else at the cursor
    /// ([`paste_drawing`](Self::paste_drawing)).
    fn paste_copied(&mut self, copied: &Molecule) -> bool {
        let here = |a: &crate::molecule::Atom| {
            self.molecule.atom_by_id(a.id).is_some_and(|b| b.pos == a.pos && b.element == a.element)
        };
        let still = if copied.atoms.is_empty() {
            copied.objects.iter().any(|o| self.molecule.object_by_id(o.id()) == Some(o))
        } else {
            copied.atoms.iter().take(PASTE_PROBE).any(here)
        };
        if still { self.paste_moved(copied, [DEFAULT_BOND_LENGTH; 2]) } else { self.paste_drawing(copied) }
    }

    /// Put `other` (a drawing copied elsewhere, a CDX from ChemDraw) into this one with all it
    /// says of its atoms, bonds and page objects ([`Molecule::insert`]), centred on the cursor
    /// and selected, as one undo step. Centring is essential for a CDX, whose page coordinates
    /// would otherwise land the structure far off-screen. When it ends up out of view, the
    /// next frame fits the view. False (and nothing changes) when `other` is blank.
    pub fn paste_drawing(&mut self, other: &Molecule) -> bool {
        let points: Vec<[f32; 2]> = if other.atoms.is_empty() {
            other.objects.iter().flat_map(|o| o.key_points()).collect()
        } else {
            other.atoms.iter().map(|a| a.pos).collect()
        };
        if points.is_empty() {
            return false;
        }
        let n = points.len() as f32;
        let center = [0, 1].map(|k| points.iter().map(|p| p[k]).sum::<f32>() / n);
        let to = self.last_mouse_mol;
        self.paste_moved(other, [to[0] - center[0], to[1] - center[1]])
    }

    fn paste_moved(&mut self, other: &Molecule, delta: [f32; 2]) -> bool {
        if other.is_blank() {
            return false;
        }
        // The pasted atoms join the molecule a running cleanup is rewriting; stop it first.
        self.cancel_cleanup();
        self.push_undo();
        self.reveal_pasted = Some(if self.molecule.is_blank() { Reveal::All } else { Reveal::Middle });
        let new = self.molecule.insert(other, delta);
        self.selected_atoms = new.atoms.into_values().collect();
        self.selected_bonds.clear();
        self.selected_objects = new.objects.into_values().collect();
        self.compound_notices.extend(new.notices);
        true
    }

    /// Whether what was just pasted (it is selected) is out of `canvas`.
    fn pasted_out_of_view(&self, reveal: Reveal, canvas: egui::Rect) -> bool {
        let atoms = self.molecule.atoms.iter().filter(|a| self.selected_atoms.contains(&a.id)).map(|a| a.pos);
        let objects = self.molecule.objects.iter().filter(|o| self.selected_objects.contains(&o.id()));
        let mut bounds = egui::Rect::NOTHING;
        for p in atoms.chain(objects.flat_map(|o| o.key_points())) {
            bounds.extend_with(self.mol_to_screen(p, canvas.center()));
        }
        bounds.is_finite()
            && match reveal {
                Reveal::All => !canvas.contains_rect(bounds),
                Reveal::Middle => !canvas.contains(bounds.center()),
            }
    }

    /// Try to paste a structure from the clipboard's ChemDraw CDX format (Windows only).
    #[cfg(windows)]
    fn try_paste_cdx(&mut self) -> bool {
        let Some(bytes) = crate::clipboard::read_cdx() else { return false };
        match crate::molecule::cdx::cdx_bytes_to_molecule(&bytes) {
            Some(mol) => self.paste_drawing(&mol),
            None => false,
        }
    }

    /// Detect a fresh Ctrl+V keystroke straight from the OS keyboard state. egui consumes
    /// Ctrl+V into a text-only `Event::Paste` (which never fires for ChemDraw's non-text CDX),
    /// so we bypass it. Returns true once per V press while Ctrl is held.
    #[cfg(windows)]
    fn ctrl_v_pressed(&mut self) -> bool {
        #[link(name = "user32")]
        unsafe extern "system" {
            fn GetAsyncKeyState(v_key: i32) -> i16;
        }
        const VK_CONTROL: i32 = 0x11;
        const VK_V: i32 = 0x56;
        let down = |key: i32| (unsafe { GetAsyncKeyState(key) } as u16) & 0x8000 != 0;
        let v = down(VK_V);
        let edge = v && !self.last_v_down; // only on the press transition
        self.last_v_down = v;
        edge && down(VK_CONTROL)
    }

    /// Paste from the system clipboard on demand (toolbar button / Ctrl+V), since egui's
    /// `Event::Paste` is text-only. Tries our JSON text first, then the ChemDraw CDX format.
    pub fn paste_clipboard(&mut self) -> bool {
        #[cfg(windows)]
        {
            // Our own copy uses the private "ChemBuilder Molecule" format (full fidelity);
            // then fall back to ChemDraw CDX, then any plain text.
            if let Some(s) = crate::clipboard::read_app_format()
                && self.paste_from_string(&s)
            {
                return true;
            }
            if self.try_paste_cdx() {
                return true;
            }
            if let Some(text) = crate::clipboard::read_text() {
                return self.paste_from_string(&text);
            }
            false
        }
        #[cfg(not(windows))]
        {
            false
        }
    }

    /// True while a background cleanup computation is running.
    pub fn is_cleaning(&self) -> bool {
        self.cleanup_job.is_some()
    }

    /// Toggle the background cleanup: start it if idle, otherwise request it to stop.
    /// Starting pushes an undo step and starts a run from the cleanup engine (see
    /// [`set_cleanup_engine`](Self::set_cleanup_engine)); the built-in one runs in the
    /// background (a worker thread natively, one chunk per poll on wasm32).
    ///
    /// With part of the drawing selected, only the selected atoms (and both ends of each
    /// selected bond) move, laid out against the rest
    /// ([`CleanupEngine::start_partial`](crate::molecule::cleanup::CleanupEngine::start_partial)).
    /// With nothing or everything selected, the whole drawing is cleaned up.
    ///
    /// Each structure cleaned up as a whole is then turned about its middle so that one bond is
    /// exactly level: the one that was nearest to it before ([`straighten`](Self::straighten) has the
    /// other choices). With one bond selected and nothing else, or just its two atoms, the
    /// structure it is in is cleaned up as a whole, and that bond made level or upright, whichever
    /// it was nearer to. A selection that is part of a structure is not turned.
    ///
    /// Stopping only asks the run to stop: the next [`poll_cleanup`](Self::poll_cleanup) still
    /// copies in its last positions. To drop a run without it writing anything more, use
    /// [`cancel_cleanup`](Self::cancel_cleanup).
    pub fn toggle_cleanup(&mut self) {
        match &self.cleanup_job {
            Some(job) => job.cancel(),
            None => {
                if self.molecule.atoms.is_empty() {
                    return;
                }
                self.push_undo();
                let one_bond = self.lone_selected_bond();
                let movable: HashSet<u32> = self
                    .selected_atoms
                    .iter()
                    .copied()
                    .chain(
                        self.selected_bonds
                            .iter()
                            .filter_map(|&id| {
                                let b = self.molecule.bond_by_id(id)?;
                                Some([b.begin, b.end])
                            })
                            .flatten(),
                    )
                    .filter(|&id| self.molecule.atom_by_id(id).is_some())
                    .collect();
                let turn = one_bond.and_then(|id| plan_turn_of_bond(&self.molecule, id));
                // One bond is of its whole structure.
                let movable = turn.as_ref().map_or(movable, |t| t.atoms().iter().copied().collect());
                let turns = turn.map_or_else(
                    || {
                        let all = movable.is_empty();
                        let mut structures = self.molecule.structures();
                        structures.retain(|s| all || s.iter().all(|a| movable.contains(a)));
                        plan_turns(&self.molecule, &structures, self.straighten)
                    },
                    |turn| vec![turn],
                );
                let with = |t: &Turn| self.molecule.turns_with(t.atoms());
                self.cleanup_turns = turns.into_iter().map(|t| (t.clone(), with(&t))).collect();
                let whole = movable.is_empty() || movable.len() == self.molecule.atoms.len();
                self.cleanup_job = Some(if whole {
                    self.cleanup_engine.start(&self.molecule)
                } else {
                    self.cleanup_engine.start_partial(&self.molecule, &movable)
                });
            }
        }
    }

    /// The bond that is all there is in the selection: itself, or as its two atoms.
    fn lone_selected_bond(&self) -> Option<u32> {
        let mut bonds = self.selected_bonds.iter().copied();
        let (bond, more) = (bonds.next(), bonds.next());
        let atoms: Vec<u32> = self.selected_atoms.iter().copied().collect();
        match (bond, atoms[..].as_ref()) {
            (Some(bond), []) if more.is_none() => Some(bond),
            (bond, &[a, b]) if more.is_none() => {
                let between = self.molecule.bond_between(a, b)?.id;
                bond.is_none_or(|bond| bond == between).then_some(between)
            }
            _ => None,
        }
    }

    /// Stop a running cleanup at once and discard it: no more of its positions are written, so
    /// the molecule keeps the last preview. Returns whether a cleanup was running.
    ///
    /// Call this before replacing or restructuring the molecule (undo/redo, paste, a host's
    /// Clear or load): the run would otherwise go on writing positions, by atom id, into it.
    ///
    /// A finished run is joined; one still going is dropped instead (see
    /// [`CleanupRun`](crate::molecule::cleanup::CleanupRun)), since the worker only sees the
    /// cancel at its next chunk boundary and joining could freeze the UI for a second or more.
    pub fn cancel_cleanup(&mut self) -> bool {
        let Some(job) = self.cleanup_job.take() else { return false };
        self.cleanup_turns.clear();
        job.cancel();
        if job.is_done() {
            job.join();
        }
        true
    }

    /// Clean up the reaction scheme on the page (Ctrl+Shift+K): every arrow stays where it is,
    /// each structure is redrawn by the 2-D cleanup and turned: the first reactant as
    /// [`straighten`](Self::straighten) says, the product and the other reactants to lie like it
    /// ([`align_reactions`](Self::align_reactions)). The structures, `+` signs and other
    /// text are centred on the arrows' height and spaced evenly in their left-to-right order.
    /// Conditions over and under an arrow stay with it; a caption under a structure goes with
    /// it. See [`Molecule::cleanup_reaction_scheme`].
    ///
    /// Unlike [`toggle_cleanup`](Self::toggle_cleanup) this runs to the end at once: the layout
    /// needs every structure's final shape, and a scheme's structures are small. It is one undo
    /// step. A plain cleanup still running is stopped first (keeping the layout it reached).
    /// Returns `false`, changing nothing (a plain cleanup running goes on), when there is no
    /// arrow on the page; also `false` when the scheme is already tidy.
    pub fn cleanup_reaction(&mut self) -> bool {
        if !self.molecule.has_reaction_arrow() {
            return false;
        }
        self.cancel_cleanup();
        let mut ruler = layout::Ruler::new(&self.config.style);
        let mut cleaned = self.molecule.clone();
        let changed = cleaned.cleanup_reaction_scheme_turned(self.straighten, true, |mol| ruler.measure(mol));
        if !changed || cleaned == self.molecule {
            return false;
        }
        self.push_undo();
        self.molecule = cleaned;
        true
    }

    /// Lay the structures of the reactions drawn alike, as one undo step: the product is turned until
    /// the part it has in common with the first reactant that is found in it lies as in that, then each
    /// other reactant as its part of the product does ([`Molecule::align_reaction`]). Nothing is redrawn
    /// or mirrored; what would overlap after is moved apart along the arrow.
    ///
    /// It is for the reaction and equilibrium arrows selected, or all when none is. `None` when there
    /// is no such arrow with structures on both sides.
    pub fn align_reactions(&mut self) -> Option<Aligned> {
        let arrows = self.molecule.objects.iter().filter(|o| o.as_arrow().is_some()).map(PageObject::id);
        let arrows: Vec<u32> = arrows.collect();
        let mut chosen = arrows.clone();
        chosen.retain(|id| self.selected_objects.contains(id));
        self.cancel_cleanup();
        let mut ruler = layout::Ruler::new(&self.config.style);
        let mut turned = self.molecule.clone();
        let of = if chosen.is_empty() { &arrows } else { &chosen };
        let laid = turned.align_and_part(of, |mol| ruler.measure(mol))?;
        let changed = turned != self.molecule;
        if changed {
            self.push_undo();
            self.molecule = turned;
        }
        Some(Aligned { alike: laid.structures.len() - laid.unlike, unlike: laid.unlike, changed })
    }

    /// Replace the engine that [`toggle_cleanup`](Self::toggle_cleanup) starts runs from.
    /// A cleanup already running is unaffected; the next one uses `engine`.
    pub fn set_cleanup_engine(&mut self, engine: impl crate::molecule::cleanup::CleanupEngine + Send + Sync + 'static) {
        self.cleanup_engine = Box::new(engine);
    }

    /// Pump the background cleanup once per frame: copy the latest positions in for a live
    /// preview, and finalize (join the worker) once it reports done. Returns true while active.
    pub fn poll_cleanup(&mut self) -> bool {
        let Some(job) = &self.cleanup_job else { return false };
        // Read `is_done` before `latest`: only positions read after `is_done` returned true are
        // guaranteed final.  Checked the other way round, a run finishing between the two
        // calls would end the cleanup on the preview read just before its final positions.
        let done = job.is_done();
        self.molecule.lay_out_flat(job.latest());
        // Turned all along, so that it does not swing round at the end, nor is left aslant when it is
        // stopped half way.
        let turned: Vec<_> = self.cleanup_turns.iter().map(|(turn, _)| turn.apply(&mut self.molecule)).collect();
        if done {
            self.cleanup_job.take().unwrap().join();
            for ((_, along), turned) in std::mem::take(&mut self.cleanup_turns).iter().zip(turned) {
                if let Some((pivot, angle)) = turned {
                    self.molecule.turn_objects(along, pivot, angle);
                }
            }
            false
        } else {
            true
        }
    }

    /// Restore the previous molecule state, pushing the current one onto the redo stack.
    ///
    /// While a cleanup runs, undo cancels it instead: the run is discarded
    /// ([`cancel_cleanup`](Self::cancel_cleanup)) and the molecule goes back to the snapshot
    /// Cleanup took when it started (the top of the undo stack).  The half-relaxed preview is
    /// dropped rather than pushed onto the redo stack, so the redo history stays the one from
    /// before Cleanup started.
    ///
    /// A drag in progress is given up first, as Escape does, so what it had moved so far is in no
    /// step. Returns whether the drawing changed: also when giving the drag up was all there was
    /// to do.
    pub fn undo(&mut self) -> bool {
        let gave_up = self.abort_gesture();
        let cancelled_cleanup = self.cancel_cleanup();
        let frame = self.selected_layout().map(|f| f.id);
        self.given_up = None;
        if let Some(prev) = self.undo_stack.pop_back() {
            let target = self.undo_targets.pop_back().unwrap_or_default();
            if cancelled_cleanup {
                self.molecule = prev;
            } else {
                if self.redo_stack.len() >= 50 {
                    self.redo_stack.pop_front();
                }
                self.redo_stack.push_back(std::mem::replace(&mut self.molecule, prev));
                self.redo_targets.push_back(self.keyboard_target());
                keep_newest(&mut self.redo_targets, self.redo_stack.len());
            }
            self.clear_transient_state();
            // Settings being tried out: the frame they are of stays selected.
            self.layout_selection = frame.filter(|&id| self.molecule.layout_by_id(id).is_some());
            self.aim_at(target);
            self.settle();
            true
        } else {
            gave_up
        }
    }

    /// Re-apply a state previously undone, pushing the current one back onto the undo stack.
    ///
    /// A running cleanup is stopped first ([`cancel_cleanup`](Self::cancel_cleanup)), keeping
    /// the layout it reached as a Ctrl+K stop would, so it cannot overwrite the redone state.
    /// A drag in progress is given up first, as for [`undo`](Self::undo).
    pub fn redo(&mut self) -> bool {
        let gave_up = self.abort_gesture();
        self.cancel_cleanup();
        let frame = self.selected_layout().map(|f| f.id);
        self.given_up = None;
        if let Some(next) = self.redo_stack.pop_back() {
            let target = self.redo_targets.pop_back().unwrap_or_default();
            if self.undo_stack.len() >= 50 {
                self.undo_stack.pop_front();
            }
            self.undo_stack.push_back(std::mem::replace(&mut self.molecule, next));
            self.undo_targets.push_back(self.keyboard_target());
            keep_newest(&mut self.undo_targets, self.undo_stack.len());
            self.clear_transient_state();
            // Settings being tried out: the frame they are of stays selected.
            self.layout_selection = frame.filter(|&id| self.molecule.layout_by_id(id).is_some());
            self.aim_at(target);
            self.settle();
            true
        } else {
            gave_up
        }
    }

    /// Forget selections and in-progress edits, which may point at things the molecule just
    /// lost (undo, redo).
    fn clear_transient_state(&mut self) {
        self.selected_atoms.clear();
        self.selected_bonds.clear();
        self.selected_objects.clear();
        self.hotspot_atom = None;
        self.label_edit = None;
        self.text_edit = None;
        self.table_edit = None;
        self.gesture = None;
        self.rotate_edit = None;
        self.layout_selection = None;
    }

    /// Whether there is a selection to turn: two atoms or more (a single atom turned about
    /// itself stays where it is).
    pub fn can_rotate_selection(&self) -> bool {
        self.selected_atoms.iter().filter(|id| self.molecule.atom_by_id(**id).is_some()).count() >= 2
    }

    /// Turn the selection (its atoms, and the arrows and texts selected with them) by
    /// `degrees` about the centroid of its atoms, as one undo step. Positive is clockwise on
    /// screen, the sign the rotation handle shows while it is dragged. Only positions change:
    /// a wedge keeps its narrow end.
    ///
    /// Returns false, changing nothing, when there is nothing to turn
    /// ([`can_rotate_selection`](Self::can_rotate_selection)) or the angle is no turn at all
    /// (a multiple of 360°, or not a number).
    pub fn rotate_selection_by(&mut self, degrees: f32) -> bool {
        if !self.can_rotate_selection() || !degrees.is_finite() || degrees.rem_euclid(360.0) == 0.0 {
            return false;
        }
        self.push_undo();
        let pivot = interact::selection_centroid(self);
        interact::rotate_selection(self, pivot, degrees.to_radians());
        true
    }

    /// Turn the selected atoms in space by `rotation` about their centroid (in x, y and z), as
    /// one undo step: what the 3D rotation tool ([`Tool::Rotate3D`]) does with a drag (the
    /// hydrogens folded into a selected atom's label turn with it). With nothing selected the
    /// whole drawing turns. Each atom's [`pos`](crate::molecule::Atom::pos)
    /// becomes its projection onto the page and its [`z`](crate::molecule::Atom::z) its depth;
    /// an atom without a depth starts from the one
    /// [`Molecule::depths`](crate::molecule::Molecule::depths) gives it (0 in a flat structure).
    /// Page objects stay where they are, and wedges and hashes as they are.
    ///
    /// Build `rotation` with [`depth::axis_angle`](crate::molecule::depth::axis_angle) (x right,
    /// y down, z into the page). Returns false, changing nothing, when fewer than two atoms
    /// would turn or `rotation` is not a finite matrix.
    pub fn rotate_selection_3d(&mut self, rotation: crate::molecule::depth::Rotation3) -> bool {
        if !rotation.iter().flatten().all(|v| v.is_finite()) {
            return false;
        }
        let ids = tools::rotate3d::atoms_to_turn(self, tools::Hit::Empty);
        let points = self.molecule.points_3d(&ids);
        if points.len() < 2 {
            return false;
        }
        let Some(center) = crate::molecule::depth::centroid(&points) else { return false };
        // A running cleanup would write its flat layout over the turn.
        self.cancel_cleanup();
        self.push_undo();
        self.molecule.place_turned(&points, center, &rotation);
        true
    }

    /// Whether the selection can be flipped ([`flip_selection`](Self::flip_selection)): two
    /// atoms or more are selected, and exactly one bond leaves the selection.
    pub fn can_flip_selection(&self) -> bool {
        interact::flip_axis(self).is_some()
    }

    /// Flip the selection over the one bond that leaves it: every selected atom (and the
    /// arrows and texts selected with them) is mirrored in the line through that bond's two
    /// atoms, as one undo step. The bond's own atoms are on the line and stay, so the part
    /// selected is laid over to the other side of the bond.
    ///
    /// Mirroring a drawing inverts what its wedges say, so the wedges are swapped to keep it
    /// (as turning that part of the molecule half round about the bond does): solid and
    /// hashed wedges that start (narrow end) on a selected atom change places, and so do bold
    /// and plain hashed bonds between two selected atoms. A double bond inside the selection
    /// keeps its E/Z; only when the bond flipped over is itself a double bond does its E/Z
    /// change, which is then the point of flipping it.
    ///
    /// Returns false, changing nothing, unless
    /// [`can_flip_selection`](Self::can_flip_selection).
    pub fn flip_selection(&mut self) -> bool {
        let Some((inside, outside)) = interact::flip_axis(self) else {
            return false;
        };
        self.push_undo();
        interact::flip_selection_over(self, inside, outside);
        true
    }

    /// Open the angle box by the selection: a small field that takes an angle in degrees
    /// (clockwise positive; a decimal is fine) and, on Enter, turns the selection by it
    /// ([`rotate_selection_by`](Self::rotate_selection_by)). Escape, or a click elsewhere,
    /// closes it without turning anything. Also opened by Ctrl+R and by a double-click on the
    /// rotation handle; this is for a host's menu.
    ///
    /// Returns false, opening nothing, when there is nothing to turn.
    pub fn open_rotate_input(&mut self) -> bool {
        if !self.can_rotate_selection() {
            return false;
        }
        self.rotate_edit = Some(RotateEdit { text: self.rotate_last_text.clone(), focus: true });
        true
    }

    /// Whether the angle box is open.
    pub fn is_rotate_input_open(&self) -> bool {
        self.rotate_edit.is_some()
    }

    /// Show the angle box while it is open, and act on Enter and Escape. Returns whether the
    /// selection was turned, and whether the box closed this frame.
    fn show_rotate_edit(&mut self, ui: &mut egui::Ui, center: egui::Pos2, canvas_id: egui::Id) -> (bool, bool) {
        let Some(mut edit) = self.rotate_edit.take() else {
            return (false, false);
        };
        // The selection went (a host cleared it): nothing left to turn.
        let Some(top) = interact::selection_top(self, center).filter(|_| self.can_rotate_selection()) else {
            return (false, true);
        };
        let box_id = canvas_id.with("rotate_edit_box");
        let opening = std::mem::take(&mut edit.focus);
        // Beside the rotation arrow.
        let pos = top + egui::vec2(14.0, -(interact::ROTATE_HANDLE_GAP + 14.0));
        let text = &mut edit.text;
        let (response, sizing) = egui::Area::new(egui::Id::unique("rotate_edit_area"))
            .fixed_pos(pos)
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style())
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            // Which way a positive angle turns, without a word to translate.
                            let (mark, _) = ui.allocate_exact_size(egui::vec2(16.0, 16.0), egui::Sense::hover());
                            draw::clockwise_mark(ui.painter(), mark, ui.visuals().text_color());
                            // Focus is asked for only when the box opens (every frame, it could
                            // not be clicked away), and *before* the box reads this frame's
                            // input, so digits typed in that frame are kept. The offered angle
                            // is selected, so typing replaces it.
                            if opening {
                                let mut state = egui::text_edit::TextEditState::default();
                                state.cursor.set_char_range(Some(egui::text::CCursorRange::two(
                                    egui::text::CCursor::new(0),
                                    egui::text::CCursor::new(text.chars().count()),
                                )));
                                state.store(ui.ctx(), box_id);
                                ui.memory_mut(|m| m.request_focus(box_id));
                            }
                            let response =
                                egui::TextEdit::singleline(text).id(box_id).desired_width(52.0).show(ui).response;
                            ui.label("°");
                            // egui lays a new `Area` out in an invisible sizing pass, where
                            // the box lets go of the focus it was just given (see the label
                            // editor): take it back.
                            let sizing = ui.is_sizing_pass();
                            if sizing {
                                ui.memory_mut(|m| m.request_focus(box_id));
                            }
                            (response, sizing)
                        })
                        .inner
                    })
                    .inner
            })
            .inner;

        let (enter, escape) = ui.input(|i| (i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Escape)));
        if enter && !escape {
            return match parse_angle(&edit.text) {
                Some(degrees) => {
                    // Hand the keyboard back to the canvas now: a box that just stops being
                    // shown keeps its focus until egui reaps it, a frame later.
                    response.surrender_focus();
                    self.rotate_last_text = edit.text.trim().to_string();
                    (self.rotate_selection_by(degrees), true)
                }
                None => {
                    // Not an angle: Enter took the focus away, give it back and stay open.
                    edit.focus = true;
                    self.rotate_edit = Some(edit);
                    (false, false)
                }
            };
        }
        // Escape, or the focus went elsewhere (a click on the canvas, a host's field): closed
        // without turning anything.
        let focused = ui.memory(|m| m.has_focus(box_id));
        if escape || response.lost_focus() || !(focused || opening || sizing) {
            response.surrender_focus();
            return (false, true);
        }
        self.rotate_edit = Some(edit);
        (false, false)
    }

    /// Delete everything selected, atoms, bonds and page objects, in one undo step; a selected
    /// layout frame is released ([`remove_layout`](Self::remove_layout)). Returns false when
    /// nothing is selected.
    pub fn delete_selection(&mut self) -> bool {
        if let Some(id) = self.selected_layout().map(|f| f.id) {
            return self.remove_layout(id);
        }
        if self.selected_atoms.is_empty() && self.selected_bonds.is_empty() && self.selected_objects.is_empty() {
            return false;
        }
        self.push_undo();
        // A curly arrow goes with what all of its tied ends stand on.
        let gone: Vec<u32> = self
            .molecule
            .curly_arrows()
            .filter(|c| {
                let goes = |e: &crate::molecule::CurlyEnd| match *e {
                    crate::molecule::CurlyEnd::Bond { bond, .. } if self.selected_bonds.contains(&bond) => true,
                    _ => e.atoms(&self.molecule).iter().any(|a| self.selected_atoms.contains(a)),
                };
                let tied: Vec<_> = [c.from, c.to].into_iter().filter(|e| e.is_attached()).collect();
                !tied.is_empty() && tied.iter().all(goes)
            })
            .map(|c| c.id)
            .collect();
        self.selected_objects.extend(gone);
        // A deleted hotspot steps to a former neighbour that stays, as when it is deleted by
        // itself (`interact::erase`).
        if let Some(id) = self.hotspot_atom.filter(|id| self.selected_atoms.contains(id)) {
            let neighbours = self.molecule.neighbor_atom_ids(id);
            self.hotspot_atom = neighbours.into_iter().find(|id| !self.selected_atoms.contains(id));
        }
        for id in std::mem::take(&mut self.selected_bonds) {
            self.molecule.remove_bond(id);
        }
        for id in std::mem::take(&mut self.selected_atoms) {
            self.molecule.remove_atom(id);
        }
        for id in std::mem::take(&mut self.selected_objects) {
            self.molecule.remove_object(id);
        }
        self.hotspot_bond = self.hotspot_bond.filter(|&id| self.molecule.bond_by_id(id).is_some());
        true
    }

    /// Delete what a copy of the selection takes ([`copied_part`](Self::copied_part)), for a cut:
    /// a selected layout frame goes with all it lays out. One undo step; false when nothing is
    /// selected.
    pub fn delete_copied(&mut self) -> bool {
        if let Some(frame) = self.selected_layout().cloned() {
            (self.selected_atoms, self.selected_objects) = self.molecule.things_in_layout(&frame);
        }
        self.delete_selection()
    }

    /// Open the text box on page text `id` (as a double-click or the Text tool does). False
    /// when there is no such text.
    pub fn edit_text(&mut self, id: u32) -> bool {
        self.conditions = None;
        match self.molecule.object_by_id(id) {
            Some(PageObject::Text(t)) => {
                self.text_edit = Some(TextEditState {
                    id: Some(id),
                    align: t.align,
                    text: t.text.clone(),
                    ..TextEditState::new(t.pos)
                });
                true
            }
            // A bracket's label is edited in the same box.
            Some(PageObject::Bracket(b)) => {
                let Some(g) = crate::molecule::bracket::geometry(&self.molecule, b) else { return false };
                self.text_edit =
                    Some(TextEditState { id: Some(id), text: b.label.clone(), ..TextEditState::new(g.label_at) });
                true
            }
            _ => false,
        }
    }

    /// Put brackets of `usage` around the selected atoms (see [`crate::molecule::bracket`]) as one
    /// undo step, and select them. Returns the bracket's id, or `None` when no atom is selected.
    pub fn bracket_selection(&mut self, usage: crate::molecule::BracketUsage) -> Option<u32> {
        if self.selected_atoms.is_empty() {
            return None;
        }
        let before = self.molecule.clone();
        let id = self.molecule.add_bracket(&self.selected_atoms, usage)?;
        let after = std::mem::replace(&mut self.molecule, before);
        self.push_undo();
        self.molecule = after;
        self.selected_objects = [id].into_iter().collect();
        Some(id)
    }

    /// The brackets that are selected, or failing that the brackets around any selected atom.
    pub fn selected_brackets(&self) -> Vec<u32> {
        let chosen: Vec<u32> =
            self.molecule.brackets().filter(|b| self.selected_objects.contains(&b.id)).map(|b| b.id).collect();
        if !chosen.is_empty() {
            return chosen;
        }
        self.molecule
            .brackets()
            .filter(|b| b.atoms.iter().any(|a| self.selected_atoms.contains(a)))
            .map(|b| b.id)
            .collect()
    }

    /// Change bracket `id`'s meaning, its label becoming that usage's default (`n`, `2`, `co`).
    /// One undo step; false when there is no such bracket or it already means that.
    pub fn set_bracket_usage(&mut self, id: u32, usage: crate::molecule::BracketUsage) -> bool {
        match self.molecule.object_by_id(id) {
            Some(PageObject::Bracket(b)) if b.usage != usage => {}
            _ => return false,
        }
        self.push_undo();
        if let Some(PageObject::Bracket(b)) = self.molecule.object_by_id_mut(id) {
            b.usage = usage;
            b.label = usage.default_label().to_string();
        }
        true
    }

    /// Change bracket `id`'s shape (square, round, curly). One undo step; false when there is
    /// no such bracket or it already has that shape.
    pub fn set_bracket_shape(&mut self, id: u32, shape: crate::molecule::BracketShape) -> bool {
        match self.molecule.object_by_id(id) {
            Some(PageObject::Bracket(b)) if b.shape != shape => {}
            _ => return false,
        }
        self.push_undo();
        if let Some(PageObject::Bracket(b)) = self.molecule.object_by_id_mut(id) {
            b.shape = shape;
        }
        true
    }

    /// Change the selected page objects, as one undo step: `change` is given each in turn. False
    /// when none is selected or nothing changed.
    fn change_selected_objects(&mut self, mut change: impl FnMut(&mut PageObject)) -> bool {
        if self.selected_objects.is_empty() {
            return false;
        }
        let before = self.molecule.clone();
        for o in self.molecule.objects.iter_mut().filter(|o| self.selected_objects.contains(&o.id())) {
            change(o);
        }
        if self.molecule == before {
            return false;
        }
        let after = std::mem::replace(&mut self.molecule, before);
        self.push_undo();
        self.molecule = after;
        true
    }

    /// The selected page objects, in the order drawn.
    fn chosen_objects(&self) -> impl Iterator<Item = &PageObject> {
        self.molecule.objects.iter().filter(|o| self.selected_objects.contains(&o.id()))
    }

    /// The shapes that are selected.
    pub fn selected_shapes(&self) -> impl Iterator<Item = &crate::molecule::PageShape> {
        self.chosen_objects().filter_map(PageObject::as_shape)
    }

    /// How each selected line is drawn, dashed or bold: of the arrows of every kind, the curly
    /// arrows, and the shapes that have a line.
    pub fn selected_lines(&self) -> impl Iterator<Item = crate::molecule::ArrowLine> {
        self.chosen_objects().filter_map(|o| match o {
            PageObject::Arrow(a) => Some(a.line),
            PageObject::Curly(c) => Some(c.line),
            PageObject::Shape(s) => s.line(),
            _ => None,
        })
    }

    /// Change how the selected lines ([`selected_lines`](Self::selected_lines)) are drawn: `None`
    /// leaves dashed, or bold, as each has it. One undo step; false when that changes nothing.
    pub fn set_selected_lines(&mut self, dashed: Option<bool>, bold: Option<bool>) -> bool {
        let new = |line: crate::molecule::ArrowLine| crate::molecule::ArrowLine {
            dashed: dashed.unwrap_or(line.dashed),
            bold: bold.unwrap_or(line.bold),
        };
        self.change_selected_objects(|o| match o {
            PageObject::Arrow(a) => a.line = new(a.line),
            PageObject::Curly(c) => c.line = new(c.line),
            PageObject::Shape(s) => {
                if let Some(line) = s.line() {
                    s.set_line(new(line));
                }
            }
            _ => {}
        })
    }

    /// What each selected arrow is, but for the curly ones.
    pub fn selected_arrows(&self) -> impl Iterator<Item = AnyArrow> {
        self.chosen_objects().filter_map(AnyArrow::of)
    }

    /// Make each selected arrow, but for the curly ones, a `kind`, where it is and with its line.
    /// One undo step; false when that changes nothing.
    pub fn set_selected_arrows(&mut self, kind: AnyArrow) -> bool {
        let mut page = Molecule::default();
        page.look = self.molecule.look.clone();
        self.change_selected_objects(|o| match (&mut *o, kind) {
            (PageObject::Arrow(a), AnyArrow::Page(kind)) => a.kind = kind,
            (PageObject::Arrow(a), AnyArrow::Shape(shape)) => {
                *o = PageObject::Shape(crate::molecule::PageShape::of_arrow(a, shape, &page));
            }
            (PageObject::Shape(s), AnyArrow::Page(kind)) => {
                if let Some(arrow) = s.to_arrow(kind) {
                    *o = PageObject::Arrow(arrow);
                }
            }
            (PageObject::Shape(s), AnyArrow::Shape(shape)) => {
                s.set_arrow_shape(shape);
            }
            _ => {}
        })
    }

    /// Fill the selected shapes with `fill`. One undo step; false when that changes nothing.
    pub fn set_selected_shape_fill(&mut self, fill: crate::molecule::ShapeFill) -> bool {
        self.change_selected_shapes(|s| _ = s.set_fill(fill))
    }

    /// Put the selected shapes over the structures, or behind them, and over or behind the other
    /// shapes there. One undo step; false when none is selected or that changes nothing.
    pub fn stack_selected_shapes(&mut self, over: bool) -> bool {
        let chosen = self.selected_objects.clone();
        let is_chosen = |o: &PageObject| o.as_shape().is_some_and(|s| chosen.contains(&s.id));
        if !self.molecule.objects.iter().any(is_chosen) {
            return false;
        }
        let before = self.molecule.clone();
        let (mut moved, rest): (Vec<_>, Vec<_>) =
            std::mem::take(&mut self.molecule.objects).into_iter().partition(is_chosen);
        for o in &mut moved {
            if let PageObject::Shape(s) = o {
                s.set_over(over);
            }
        }
        self.molecule.objects =
            if over { rest.into_iter().chain(moved).collect() } else { moved.into_iter().chain(rest).collect() };
        if self.molecule == before {
            return false;
        }
        let after = std::mem::replace(&mut self.molecule, before);
        self.push_undo();
        self.molecule = after;
        true
    }

    /// Close the selected curves, or open them. One undo step; false when that changes nothing.
    pub fn set_selected_curves_closed(&mut self, closed: bool) -> bool {
        self.change_selected_shapes(|s| _ = s.set_closed(closed))
    }

    /// Give the selected TLC plates one lane more, or one less. One undo step; false when that
    /// changes nothing.
    pub fn change_selected_lanes(&mut self, more: bool) -> bool {
        self.change_selected_shapes(|s| _ = s.change_lanes(more))
    }

    fn change_selected_shapes(&mut self, change: impl Fn(&mut crate::molecule::PageShape)) -> bool {
        self.change_selected_objects(|o| {
            if let PageObject::Shape(s) = o {
                change(s);
            }
        })
    }

    /// The curly arrows that are selected.
    pub fn selected_curly_arrows(&self) -> Vec<u32> {
        self.molecule.curly_arrows().filter(|c| self.selected_objects.contains(&c.id)).map(|c| c.id).collect()
    }

    /// Change the selected curly arrows, as one undo step: `change` is given each in turn.
    /// False when none is selected or nothing changed.
    fn change_selected_curly(&mut self, change: impl Fn(&mut crate::molecule::CurlyArrow)) -> bool {
        let ids = self.selected_curly_arrows();
        if ids.is_empty() {
            return false;
        }
        let before = self.molecule.clone();
        for id in ids {
            if let Some(PageObject::Curly(c)) = self.molecule.object_by_id_mut(id) {
                change(c);
            }
        }
        if self.molecule == before {
            return false;
        }
        let after = std::mem::replace(&mut self.molecule, before);
        self.push_undo();
        self.molecule = after;
        true
    }

    /// Make the selected curly arrows bend the other way. One undo step; false when no curly
    /// arrow is selected.
    pub fn flip_selected_curly_arrows(&mut self) -> bool {
        self.change_selected_curly(|c| c.flip())
    }

    /// Make the selected curly arrows move an electron pair (a full head) or a single electron
    /// (a fish-hook). One undo step; false when that changes nothing.
    pub fn set_selected_curly_kind(&mut self, kind: crate::molecule::CurlyKind) -> bool {
        self.change_selected_curly(|c| c.kind = kind)
    }

    /// Show or hide the lone pair the selected curly arrows start from (those whose source is
    /// a lone pair). One undo step; false when that changes nothing.
    pub fn set_selected_curly_dots(&mut self, dots: bool) -> bool {
        self.change_selected_curly(|c| c.dots = dots && matches!(c.from, crate::molecule::CurlyEnd::Atom(_)))
    }

    /// Give the selected curly arrows back their automatic shape, letting go of any shape set
    /// by hand. One undo step; false when none had one.
    pub fn reset_selected_curly_shapes(&mut self) -> bool {
        self.change_selected_curly(|c| c.path.clear())
    }

    /// What the lone selected curly arrow says, in words (`C=O → (O) → H`): for a status bar.
    /// `None` unless one curly arrow, and nothing else, is selected.
    pub fn selected_curly_description(&self) -> Option<String> {
        let c = interact::lone_selected_curly(self)?;
        Some(crate::molecule::curly::describe(&self.molecule, c))
    }

    /// Close the text box, keeping what was typed: a new text is added, an edited one changed,
    /// and one left blank removed, each as one undo step. Returns whether the molecule changed.
    pub fn commit_text_edit(&mut self) -> bool {
        self.follow_conditions();
        let Some(edit) = self.text_edit.take() else { return false };
        let conditions = self.conditions.take();
        let text = edit.text.trim_end().to_string();
        let blank = text.trim().is_empty();
        match edit.id {
            Some(id) if matches!(self.molecule.object_by_id(id), Some(PageObject::Bracket(_))) => {
                let Some(PageObject::Bracket(current)) = self.molecule.object_by_id(id) else { return false };
                // A label cleared goes back to the usage's own.
                let text = if blank { current.usage.default_label().to_string() } else { text.trim().to_string() };
                if current.label == text {
                    return false;
                }
                self.push_undo();
                if let Some(PageObject::Bracket(b)) = self.molecule.object_by_id_mut(id) {
                    b.label = text;
                }
                true
            }
            Some(id) => {
                let Some(PageObject::Text(current)) = self.molecule.object_by_id(id) else { return false };
                if blank {
                    self.push_undo();
                    self.molecule.remove_object(id);
                    self.selected_objects.remove(&id);
                    true
                } else if current.text != text || current.align != edit.align {
                    let was = PageObject::Text(current.clone());
                    let at_arrow = self.is_at_arrow(id);
                    self.push_undo();
                    if let Some(PageObject::Text(t)) = self.molecule.object_by_id_mut(id) {
                        t.text = text;
                        if t.align != edit.align {
                            (t.align, t.pos) = (edit.align, edit.pos);
                        }
                    }
                    if let Some(conditions) = conditions {
                        self.keep_off_arrow(conditions, id, &was);
                    }
                    self.tell_off_arrow(id, at_arrow);
                    true
                } else {
                    false
                }
            }
            None if blank => false,
            None if edit.names.is_some() => edit.names.is_some_and(|atom| self.commit_name(atom, &edit, &text)),
            None => {
                self.push_undo();
                let id = self.molecule.add_text(edit.pos, self.styled_new_text(&text));
                if let Some(PageObject::Text(t)) = self.molecule.object_by_id_mut(id) {
                    t.align = edit.align;
                }
                if let Some(of) = conditions {
                    self.put_conditions(of, id);
                }
                true
            }
        }
    }

    /// Insert a reaction table for the reaction of the selected arrow (or of the first reaction
    /// arrow on the page; every structure when there is none), under it, as one undo step, and
    /// select it. Returns its id, or `None` when there are no structures to tabulate.
    pub fn insert_reaction_table(&mut self) -> Option<u32> {
        let arrow = self
            .selected_objects
            .iter()
            .copied()
            .find(|id| self.molecule.object_by_id(*id).is_some_and(|o| o.as_arrow().is_some()));
        let table = crate::molecule::reaction_table::new_table(&self.molecule, arrow)?;
        self.push_undo();
        let id = self.molecule.push_object(PageObject::Table(table));
        self.selected_atoms.clear();
        self.selected_bonds.clear();
        self.selected_objects = [id].into_iter().collect();
        Some(id)
    }

    /// Edit `cell` of table `id`, as a double-click on it does: `Limiting?` toggles at once (one
    /// undo step), an entered quantity opens the edit box. Returns whether the molecule changed.
    pub fn edit_table_cell(&mut self, id: u32, cell: crate::reaction::edit::CellRef) -> bool {
        use crate::molecule::reaction_table::{CellAction, cell_action, edit_cell};
        let Some(PageObject::Table(table)) = self.molecule.object_by_id(id) else { return false };
        match cell_action(&self.molecule, table, cell) {
            CellAction::ReadOnly => false,
            CellAction::Toggle => match edit_cell(&self.molecule, table, cell, "") {
                Ok(Some(edited)) if &edited != table => {
                    self.push_undo();
                    if let Some(PageObject::Table(t)) = self.molecule.object_by_id_mut(id) {
                        *t = edited;
                    }
                    true
                }
                _ => false,
            },
            CellAction::Type(text) => {
                self.table_edit = Some(TableCellEdit { id, cell, text, error: None });
                false
            }
        }
    }

    /// Close the table cell box, writing what was typed (one undo step when it changes the
    /// table). A value that does not read is refused: the box stays open with the reason in
    /// [`TableCellEdit::error`]. Returns whether the molecule changed.
    pub fn commit_table_edit(&mut self) -> bool {
        use crate::molecule::reaction_table::edit_cell;
        let Some(edit) = self.table_edit.take() else { return false };
        let Some(PageObject::Table(table)) = self.molecule.object_by_id(edit.id) else { return false };
        match edit_cell(&self.molecule, table, edit.cell, &edit.text) {
            Ok(Some(edited)) if &edited != table => {
                self.push_undo();
                if let Some(PageObject::Table(t)) = self.molecule.object_by_id_mut(edit.id) {
                    *t = edited;
                }
                true
            }
            Ok(_) => false,
            Err(e) => {
                self.table_edit = Some(TableCellEdit { error: Some(e.to_string()), ..edit });
                false
            }
        }
    }

    /// The cell that Tab goes to from `cell` of table `id`, or with `back` Shift+Tab: the next one
    /// that is typed into, along the row to the next structure, then in the next row, then in the
    /// next block, as the table was painted last. Computed cells and `Limiting?` are passed over.
    fn next_table_cell(
        &self,
        id: u32,
        cell: crate::reaction::edit::CellRef,
        back: bool,
    ) -> Option<crate::reaction::edit::CellRef> {
        use crate::molecule::reaction_table::{CellAction, cell_action};
        let Some(PageObject::Table(table)) = self.molecule.object_by_id(id) else { return None };
        let place =
            |c: &crate::reaction::edit::CellRef| (c.block == crate::reaction::BlockKind::Products, c.row, c.column);
        let from = place(&cell);
        let typed =
            |c: &crate::reaction::edit::CellRef| matches!(cell_action(&self.molecule, table, *c), CellAction::Type(_));
        let cells = self.last_table_cells.get(&id)?.iter().map(|(c, _)| *c).filter(typed);
        if back {
            cells.filter(|c| place(c) < from).max_by_key(place)
        } else {
            cells.filter(|c| place(c) > from).min_by_key(place)
        }
    }

    /// Close the table cell box as Enter does and open the next cell's ([`Self::next_table_cell`]).
    /// A box left as it was opened writes nothing, and a value that does not read stays in its
    /// box. Returns whether the molecule changed.
    fn go_to_next_cell(&mut self, back: bool) -> bool {
        use crate::molecule::reaction_table::{CellAction, cell_action};
        let Some(edit) = self.table_edit.clone() else { return false };
        let next = self.next_table_cell(edit.id, edit.cell, back);
        let untouched = matches!(self.molecule.object_by_id(edit.id), Some(PageObject::Table(table))
            if cell_action(&self.molecule, table, edit.cell) == CellAction::Type(edit.text.clone()));
        let changed = if untouched {
            self.table_edit = None;
            false
        } else {
            self.commit_table_edit()
        };
        if self.table_edit.is_none()
            && let Some(next) = next
        {
            self.edit_table_cell(edit.id, next);
        }
        changed
    }

    /// The value cell of table `id` under screen point `screen`, as painted last frame.
    pub fn table_cell_at(&self, id: u32, screen: egui::Pos2) -> Option<crate::reaction::edit::CellRef> {
        self.last_table_cells.get(&id)?.iter().find(|(_, r)| r.contains(screen)).map(|(c, _)| *c)
    }

    /// The page object under screen point `screen`: an arrow near its shaft, a text over the
    /// rect it was painted in last frame. The topmost (last drawn) wins.
    pub fn hit_test_object(&self, screen: egui::Pos2, center: egui::Pos2) -> Option<u32> {
        let view = self.view(center);
        self.molecule.objects.iter().rev().find_map(|o| {
            let hit = match o {
                PageObject::Arrow(a) => {
                    let spread = match a.kind {
                        ArrowKind::Reaction => 0.0,
                        ArrowKind::Equilibrium => {
                            scene::ARROW_SHAFT_SPACING * self.config.style.bond_width * self.zoom * 0.5
                        }
                    };
                    let d = point_to_segment_dist(screen, view.mol_to_screen(a.tail), view.mol_to_screen(a.head));
                    d <= BOND_HIT_THRESHOLD_PX + spread
                }
                PageObject::Text(t) => match self.last_object_rects.get(&t.id) {
                    Some(r) => r.expand(3.0).contains(screen),
                    None => view.mol_to_screen(t.pos).distance(screen) <= NODE_HIT_RADIUS_PX,
                },
                PageObject::Table(t) => match self.last_object_rects.get(&t.id) {
                    Some(r) => r.contains(screen),
                    None => view.mol_to_screen(t.pos).distance(screen) <= NODE_HIT_RADIUS_PX,
                },
                // On its lines; on what it is filled with only where no bond is, which it may lie
                // behind.
                PageObject::Shape(s) => {
                    let reach = BOND_HIT_THRESHOLD_PX * 0.75 / (SCALE_FACTOR * self.zoom).max(1e-6);
                    let (line, inside) = s.hit(view.screen_to_mol(screen), reach);
                    line || (inside && self.hit_test_bond(screen, center).is_none())
                }
                // Near its curve, or on its lone pair.
                PageObject::Curly(c) => crate::molecule::curly::geometry(&self.molecule, c).is_some_and(|path| {
                    let near_curve = path.points.windows(2).any(|w| {
                        point_to_segment_dist(screen, view.mol_to_screen(w[0]), view.mol_to_screen(w[1]))
                            <= BOND_HIT_THRESHOLD_PX
                    });
                    near_curve
                        || path
                            .dots
                            .is_some_and(|(m, _)| view.mol_to_screen(m).distance(screen) <= BOND_HIT_THRESHOLD_PX)
                }),
                // On a bracket mark, or on its label.
                PageObject::Bracket(b) => {
                    self.last_object_rects.get(&b.id).is_some_and(|r| r.expand(2.0).contains(screen))
                        || crate::molecule::bracket::geometry(&self.molecule, b).is_some_and(|g| {
                            g.sides.iter().any(|s| {
                                let d = point_to_segment_dist(
                                    screen,
                                    view.mol_to_screen(s.start),
                                    view.mol_to_screen(s.end),
                                );
                                d <= BOND_HIT_THRESHOLD_PX
                            })
                        })
                }
            };
            hit.then(|| o.id())
        })
    }

    /// The current camera (zoom, pan) placed on a canvas centered at `center`.
    pub fn view(&self, center: egui::Pos2) -> ViewTransform {
        ViewTransform::new(self.zoom, self.pan, center)
    }

    /// Zoom and pan so the whole drawing — atoms, bonds, ring fills and atom labels — sits
    /// centered on `canvas` (the rect [`ui`](Self::ui) draws into) with [`FitOptions::default`].
    /// Does nothing when the molecule is empty. Labels are laid out with `ctx`'s fonts; before
    /// the first frame, use [`request_fit`](Self::request_fit) instead.
    ///
    /// # Panics
    ///
    /// If `ctx` has never started a frame (egui creates its fonts then). Calling it during the
    /// first frame, inside `run_ui`, is fine.
    pub fn fit_view(&mut self, ctx: &egui::Context, canvas: egui::Rect) {
        self.fit_view_with(ctx, canvas, FitOptions::default());
    }

    /// Fit the view (as [`fit_view`](Self::fit_view)) at the start of the next
    /// [`ui`](Self::ui) call, on the canvas that frame draws into. Usable before any frame
    /// has run and without knowing the canvas size, e.g. right after loading a drawing.
    pub fn request_fit(&mut self) {
        self.fit_requested = true;
    }

    /// [`fit_view`](Self::fit_view) with a chosen margin, zoom range, or zoom kept as is.
    ///
    /// # Panics
    ///
    /// If `ctx` has never started a frame, as for [`fit_view`](Self::fit_view).
    pub fn fit_view_with(&mut self, ctx: &egui::Context, canvas: egui::Rect, opts: FitOptions) {
        self.fit_with_layout(canvas, opts, |job| ctx.fonts_mut(|f| f.layout_job(job)));
    }

    fn fit_with_layout(
        &mut self,
        canvas: egui::Rect,
        opts: FitOptions,
        layout: impl FnMut(egui::text::LayoutJob) -> std::sync::Arc<egui::Galley>,
    ) {
        let style = &self.config.style;
        if let Some(v) = view::fit_transform(&self.molecule, style, canvas, self.zoom, opts, layout) {
            self.zoom = v.zoom;
            self.pan = v.pan;
        }
    }

    /// Zoom by `factor` about the screen point `anchor` (see [`ViewTransform::zoomed_about`]).
    fn zoom_about(&mut self, factor: f32, anchor: egui::Pos2, center: egui::Pos2) {
        let zoomed = self.view(center).zoomed_about(factor, anchor);
        self.zoom = zoomed.zoom;
        self.pan = zoomed.pan;
    }

    pub fn mol_to_screen(&self, pos: [f32; 2], center: egui::Pos2) -> egui::Pos2 {
        self.view(center).mol_to_screen(pos)
    }

    pub fn screen_to_mol(&self, screen: egui::Pos2, center: egui::Pos2) -> [f32; 2] {
        self.view(center).screen_to_mol(screen)
    }

    /// Screen rects of the atom labels painted last frame (atom id → rect). Empty until
    /// the first `ui()` frame. Useful for fitting a view around the drawn structure.
    pub fn label_rects(&self) -> &std::collections::HashMap<u32, egui::Rect> {
        &self.last_label_rects
    }

    pub fn hit_test_atom(&self, screen: egui::Pos2, center: egui::Pos2) -> Option<u32> {
        let mut best: Option<(u32, f32)> = None;
        for atom in &self.molecule.atoms {
            // Folded terminal H atoms are invisible; don't let them capture hover/clicks.
            if draw::is_folded_h(&self.molecule, atom.id) {
                continue;
            }
            let sp = self.mol_to_screen(atom.pos, center);
            let d = sp.distance(screen);
            // Within the base radius, or anywhere on the label painted last frame.
            let in_label = self.last_label_rects.get(&atom.id).is_some_and(|r| r.contains(screen));
            if (d <= NODE_HIT_RADIUS_PX || in_label) && best.is_none_or(|(_, bd)| d < bd) {
                best = Some((atom.id, d));
            }
        }
        best.map(|(id, _)| id)
    }

    pub fn hit_test_bond(&self, screen: egui::Pos2, center: egui::Pos2) -> Option<u32> {
        let mut best: Option<(u32, f32)> = None;
        for bond in &self.molecule.bonds {
            let Some(a) = self.molecule.atom_by_id(bond.begin) else { continue };
            let Some(b) = self.molecule.atom_by_id(bond.end) else { continue };
            let p1 = self.mol_to_screen(a.pos, center);
            let p2 = self.mol_to_screen(b.pos, center);
            let d = point_to_segment_dist(screen, p1, p2);
            if d <= BOND_HIT_THRESHOLD_PX && best.is_none_or(|(_, bd)| d < bd) {
                best = Some((bond.id, d));
            }
        }
        best.map(|(id, _)| id)
    }

    /// Expand every atom label that is no element (`Ph`, `OMe`, `C12H25`, `MeOPh`) into the
    /// atoms it stands for, as the `x` key does on one atom. Returns the labels that were left
    /// as they are because they have no reading, in atom order.
    ///
    /// Not an undo step of its own: push one first if the user should be able to take it back.
    pub fn expand_all_labels(&mut self) -> Vec<String> {
        use crate::molecule::elements::element_of_label;
        let labelled: Vec<(u32, String)> = self
            .molecule
            .atoms
            .iter()
            .filter(|a| a.compound.is_some() || element_of_label(&a.element).is_none())
            .map(|a| (a.id, a.element.clone()))
            .collect();
        let mut unexpanded = Vec::new();
        for (atom_id, label) in labelled {
            if !interact::expand_label(self, atom_id) {
                unexpanded.push(label);
            }
        }
        unexpanded
    }

    /// The drawing as CDXML with every abbreviation expanded ([`expand_all_labels`] on a copy;
    /// the editor's own drawing keeps its labels).
    ///
    /// [`molecule_to_cdxml`](crate::molecule::cdx::molecule_to_cdxml) writes a label such as
    /// `Ph` or `C12H25` as a text node of no element, which ChemDraw shows as drawn but which a
    /// reader that does not know the abbreviation takes for something else: RDKit's
    /// `MolsFromCDXML` reads such a node as a single carbon, without a warning. Write this
    /// instead when the CDXML is for such a reader. Labels with no reading stay labels.
    ///
    /// [`expand_all_labels`]: Self::expand_all_labels
    pub fn to_cdxml_expanded(&self) -> String {
        let mut copy =
            ChemStructEditor { config: self.config.clone(), molecule: self.molecule.clone(), ..Default::default() };
        copy.expand_all_labels();
        crate::molecule::cdx::molecule_to_cdxml(&copy.molecule)
    }

    pub fn bond_angles_from(&self, atom_id: u32) -> Vec<f32> {
        let Some(src) = self.molecule.atom_by_id(atom_id) else {
            return vec![];
        };
        self.molecule
            .neighbor_atom_ids(atom_id)
            .iter()
            .filter_map(|&nid| {
                let n = self.molecule.atom_by_id(nid)?;
                let dx = n.pos[0] - src.pos[0];
                let dy = n.pos[1] - src.pos[1];
                Some(dy.atan2(dx))
            })
            .collect()
    }

    /// Returns `(angle, flip)` for inserting a fragment at `atom_id`.
    /// `angle` is the direction from the attach atom toward the fragment's next atom.
    /// `flip`  is true when mirroring the fragment across that axis gives better clearance
    /// from existing bonds.
    ///
    /// The angle starts at [`best_new_bond_angle`](Self::best_new_bond_angle), which only places
    /// the *first* bond, and is then rotated in 60° steps until the fragment loses no atoms to
    /// [`insert_fragment`](crate::Molecule::insert_fragment)'s snap (see
    /// [`fragment_atoms_lost_to_snap`](crate::Molecule::fragment_atoms_lost_to_snap)). Otherwise
    /// a three-fold group (SiH₃, CF₃) on an atom with one bond puts a branch exactly on the
    /// existing neighbour, and the snap merges the two.
    pub fn best_fragment_placement(&self, atom_id: u32, frag: &crate::molecule::fragment::Fragment) -> (f32, bool) {
        let (angle, flip) = self.preferred_fragment_placement(atom_id, frag);
        if self.molecule.fragment_atoms_lost_to_snap(frag, atom_id, angle, flip) == 0 {
            return (angle, flip);
        }

        // Rotate away from the preferred angle, nearest first, and prefer un-mirroring over
        // rotating: both keep more of the preferred layout than the next step out does. 60° is
        // the step because it is the grid everything else in the editor is drawn on.
        const STEP: f32 = std::f32::consts::FRAC_PI_3;
        let mut best = (angle, flip, usize::MAX);
        for turns in [0.0, 1.0, -1.0, 2.0, -2.0, 3.0] {
            let candidate = normalize_angle(angle + turns * STEP);
            for mirrored in [flip, !flip] {
                let lost = self.molecule.fragment_atoms_lost_to_snap(frag, atom_id, candidate, mirrored);
                if lost == 0 {
                    return (candidate, mirrored);
                }
                if lost < best.2 {
                    best = (candidate, mirrored, lost);
                }
            }
        }
        // Nowhere is clear — a fully enclosed atom. Take the least-bad orientation and let the
        // snap do what it can; there is no room left to draw the group whole.
        (best.0, best.1)
    }

    /// The orientation [`best_fragment_placement`](Self::best_fragment_placement) would like,
    /// before it checks whether the fragment actually fits there: the standard bond angle, plus
    /// the mirroring that keeps the fragment's bulk clear of the atom's existing neighbours.
    fn preferred_fragment_placement(&self, atom_id: u32, frag: &crate::molecule::fragment::Fragment) -> (f32, bool) {
        let base_angle = self.best_new_bond_angle(atom_id);

        // Linear or trivial fragments: no flip needed.
        if frag.atoms.len() <= 2 {
            return (base_angle, false);
        }

        let attach_raw = frag.atoms[frag.attach_idx].pos;
        let next_idx = (frag.attach_idx + 1) % frag.atoms.len();
        let next_raw = frag.atoms[next_idx].pos;
        let raw_angle = (next_raw[1] - attach_raw[1]).atan2(next_raw[0] - attach_raw[0]);

        // Centroid of the fragment in canonical frame (raw_angle = 0).
        let n = frag.atoms.len() as f32;
        let sum_dx: f32 = frag.atoms.iter().map(|a| a.pos[0] - attach_raw[0]).sum::<f32>() / n;
        let sum_dy: f32 = frag.atoms.iter().map(|a| a.pos[1] - attach_raw[1]).sum::<f32>() / n;
        let (sin_neg, cos_neg) = (-raw_angle).sin_cos();
        let dx_c = sum_dx * cos_neg - sum_dy * sin_neg;
        let dy_c = sum_dx * sin_neg + sum_dy * cos_neg;

        // If the centroid is nearly on-axis, flipping has no effect.
        if dy_c.abs() < 0.05 {
            return (base_angle, false);
        }

        let src_pos = match self.molecule.atom_by_id(atom_id) {
            Some(a) => a.pos,
            None => return (base_angle, false),
        };
        let (sin_a, cos_a) = base_angle.sin_cos();

        // World position of centroid for normal and flipped orientations.
        let center_normal = [src_pos[0] + dx_c * cos_a - dy_c * sin_a, src_pos[1] + dx_c * sin_a + dy_c * cos_a];
        let center_flip = [
            src_pos[0] + dx_c * cos_a + dy_c * sin_a, // dy_c negated
            src_pos[1] + dx_c * sin_a - dy_c * cos_a,
        ];

        // Score: min squared distance from centroid to existing neighbor atoms.
        // Larger score = more space = preferred.
        let neighbors = self.molecule.neighbor_atom_ids(atom_id);
        if neighbors.is_empty() {
            return (base_angle, false);
        }

        let min_dist_sq = |cx: f32, cy: f32| -> f32 {
            neighbors
                .iter()
                .filter_map(|&nid| self.molecule.atom_by_id(nid))
                .map(|nb| {
                    let ddx = nb.pos[0] - cx;
                    let ddy = nb.pos[1] - cy;
                    ddx * ddx + ddy * ddy
                })
                .fold(f32::MAX, f32::min)
        };

        let score_normal = min_dist_sq(center_normal[0], center_normal[1]);
        let score_flip = min_dist_sq(center_flip[0], center_flip[1]);

        // Equally good either way: not mirrored.
        (base_angle, score_flip > score_normal * (1.0 + PLACEMENT_TIE))
    }

    pub fn best_new_bond_angle(&self, atom_id: u32) -> f32 {
        let mut angles = self.bond_angles_from(atom_id);

        if angles.is_empty() {
            return std::f32::consts::PI / 3.0;
        }

        if angles.len() == 1 {
            let existing = angles[0];
            let opt1 = existing + std::f32::consts::PI * 2.0 / 3.0;
            let opt2 = existing - std::f32::consts::PI * 2.0 / 3.0;
            return if opt1.sin() <= opt2.sin() + PLACEMENT_TIE {
                normalize_angle(opt1)
            } else {
                normalize_angle(opt2)
            };
        }

        angles.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let n = angles.len();
        // Each gap between neighbouring bonds, with the direction that halves it.
        let gaps: Vec<(f32, f32)> = (0..n)
            .map(|i| {
                let next = if i + 1 < n { angles[i + 1] } else { angles[0] + std::f32::consts::TAU };
                let gap = next - angles[i];
                (gap, angles[i] + gap * 0.5)
            })
            .collect();
        let widest = gaps.iter().map(|g| g.0).fold(0.0_f32, f32::max);
        // Of equal gaps, the rightmost direction, then the upper one (y grows downward). Not the
        // first in angle order: a bond pointing left is at +π or -π as rounding falls.
        let best = gaps
            .iter()
            .filter(|g| g.0 > widest - PLACEMENT_TIE)
            .map(|g| g.1)
            .reduce(|a, b| {
                let (ca, cb) = (a.cos(), b.cos());
                if (ca - cb).abs() > PLACEMENT_TIE {
                    if cb > ca { b } else { a }
                } else if b.sin() < a.sin() {
                    b
                } else {
                    a
                }
            })
            .unwrap_or(0.0);
        normalize_angle(best)
    }

    /// Show the page text box while [`text_edit`](Self::text_edit) is open, and close it on
    /// Enter (commit), Escape (cancel) or a click elsewhere (commit). Returns whether a commit
    /// changed the molecule.
    fn show_text_edit(&mut self, ui: &mut egui::Ui, center: egui::Pos2) -> bool {
        let Some(edit) = self.text_edit.as_ref() else {
            self.conditions = None;
            return false;
        };
        // An edited text that undo or a host removed has nothing left to edit.
        if edit.id.is_some_and(|id| self.molecule.object_by_id(id).is_none()) {
            self.text_edit = None;
            self.conditions = None;
            return false;
        }
        // egui lays a new box out before it takes any input: what is typed already waits a frame.
        if let Some(conditions) = self.conditions.as_mut().filter(|c| !c.shown) {
            conditions.shown = true;
            self.hold_keys(ui, 0);
        }
        // Over and under an arrow Tab goes from one box to the other.
        let popup = egui::Popup::is_any_open(ui.ctx());
        let tab = if self.conditions.is_some() && !popup { self.take_tab(ui) } else { None };
        let Some(edit) = self.text_edit.as_ref() else { return false };
        let size = self.config.style.label_size * self.zoom;
        let anchor = self.mol_to_screen(edit.pos, center);
        let width = (size * 12.0).max(120.0);
        // The box lies about its anchor as the text will.
        let along = text_format::along_line(edit.align);
        let top_left = anchor - egui::vec2(4.0 + along * width, size * 1.1);
        let halign = match edit.align {
            TextAlign::Left => egui::Align::Min,
            TextAlign::Center => egui::Align::Center,
            TextAlign::Right => egui::Align::Max,
        };
        let rows = edit.text.lines().count().max(1);
        // Ctrl+G: Symbol (ChemDraw's Greek font) for the selection, or Symbol typing on or off.
        if ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::G)) {
            let format = self.text_format();
            let on = match format.target {
                text_format::FormatTarget::Editing { selection: true } => !format.style.is_symbol(),
                _ => !format.symbol_typing,
            };
            self.apply_text_format(text_format::FormatChange::Symbol(on));
        }
        // The text as drawn, for a preview under the box (the markup does not show the Greek).
        let preview: Vec<rich_text::RichText> = self.text_edit.as_ref().map_or_else(Vec::new, |edit| {
            let text = if edit.id.is_none() { self.styled_new_text(&edit.text) } else { edit.text.clone() };
            if text.contains("{@") { text.split('\n').map(rich_text::RichText::parse).collect() } else { Vec::new() }
        });
        let Some(edit) = self.text_edit.as_mut() else { return false };
        let box_id = egui::Id::unique("chembuilder_page_text_box");
        // egui forgets the selection of a box it lays out for the first time: it is made once that has the
        // keyboard.
        if edit.pending_selection.is_some() && !ui.memory(|m| m.has_focus(box_id)) {
            ui.ctx().request_repaint();
        } else if let Some(sel) = edit.pending_selection.take() {
            let mut state = egui::TextEdit::load_state(ui.ctx(), box_id).unwrap_or_default();
            state.cursor.set_char_range(Some(egui::text::CCursorRange::two(
                egui::text::CCursor::new(sel.start),
                egui::text::CCursor::new(sel.end),
            )));
            egui::TextEdit::store_state(ui.ctx(), box_id, state);
        }
        let before = edit.text.clone();
        let symbol = edit.symbol;
        if let Some((plain, marked)) = &self.copied_labels {
            compound::paste_labels(ui.ctx(), plain, marked);
        }
        let keeps_tab = self.conditions.is_some();
        let area =
            egui::Area::new(egui::Id::unique("chembuilder_page_text_edit")).fixed_pos(top_left).show(ui.ctx(), |ui| {
                let mut lay_out = compound::box_layouter(size);
                let labels = rich_text::has_labels(&edit.text);
                let text_box = egui::TextEdit::multiline(&mut edit.text);
                let text_box = if labels { text_box.layouter(&mut lay_out) } else { text_box };
                let output = text_box
                    .id(box_id)
                    .desired_width(width)
                    .align(egui::Align2([halign, egui::Align::TOP]))
                    .desired_rows(rows)
                    .font(egui::FontId::new(size, fonts::drawing_family()))
                    .hint_text("H_2O, 25 \u{b0}C")
                    .lock_focus(keeps_tab)
                    .return_key(egui::KeyboardShortcut::new(egui::Modifiers::SHIFT, egui::Key::Enter))
                    .show(ui);
                if let Some(range) = output.cursor_range {
                    let [a, b] = range.sorted_cursors();
                    edit.selection = Some(usize::from(a.index)..usize::from(b.index));
                }
                if symbol {
                    let hint = if ui.ctx().os().is_mac() { "Symbol (\u{2318}G)" } else { "Symbol (Ctrl+G)" };
                    ui.label(egui::RichText::new(hint).small().color(BOX_NOTE));
                }
                for line in &preview {
                    ui.add(rich_text::RichLabel::new(line.clone()).size(size).family(fonts::drawing_family()));
                }
                output.response
            });
        let response = area.inner;
        self.copy_labels(ui.ctx());
        // While a popup is open (a host's font list, with its search box) it has the keyboard,
        // and its Enter and Escape are its own.
        if !popup {
            keep_focus(&response);
        }
        let (enter, escape) =
            ui.input(|i| (i.key_pressed(egui::Key::Enter) && !i.modifiers.shift, i.key_pressed(egui::Key::Escape)));
        let (enter, escape) = (enter && !popup, escape && !popup);
        // A press on the host's format bar, or in a popup (its font list), is part of editing.
        let keep = std::mem::take(&mut self.text_ui_rects);
        let clicked_elsewhere = ui.input(|i| i.pointer.any_pressed())
            && !popup
            && ui
                .input(|i| i.pointer.interact_pos())
                .is_some_and(|p| !area.response.rect.contains(p) && !keep.iter().any(|r| r.contains(p)));
        // Text an input method composes is looked at as a whole, once it is confirmed or the box closes.
        let composing = composing(ui);
        if let Some(edit) = &mut self.text_edit {
            if composing == Some(true) && edit.composing_from.is_none() {
                edit.composing_from = Some(before.clone());
            }
            if edit.composing_from.is_none() || composing == Some(false) || clicked_elsewhere {
                let typed_from = edit.composing_from.take().unwrap_or_else(|| before.clone());
                if edit.text != typed_from {
                    self.typed_by_labels(&typed_from);
                    if symbol {
                        self.symbol_typed(&typed_from);
                    }
                }
            }
        }
        if escape {
            self.text_edit = None;
            self.conditions = None;
            response.surrender_focus();
            false
        } else if enter || clicked_elsewhere {
            response.surrender_focus();
            self.commit_text_edit()
        } else if let Some(back) = tab {
            let changed = self.next_conditions(back);
            if let Some(next) = &mut self.text_edit {
                // The same box, for another text: the cursor goes to its end.
                let end = next.text.chars().count();
                next.pending_selection = Some(end..end);
                ui.ctx().request_repaint();
            } else {
                response.surrender_focus();
            }
            changed
        } else {
            if self.text_edit.as_ref().is_some_and(|e| e.text != before) {
                self.follow_conditions();
            }
            false
        }
    }

    /// The first Tab of this frame, for a box that Tab goes on from: `Some(true)` with Shift. What
    /// is typed after it is for the box that opens next, which gets it in the next frame
    /// ([`carried_keys`](Self::carried_keys)).
    fn take_tab(&mut self, ui: &egui::Ui) -> Option<bool> {
        let tab = |e: &egui::Event| match e {
            egui::Event::Key { key: egui::Key::Tab, pressed: true, modifiers: m, .. } => {
                (!m.any() || m.shift_only()).then_some(m.shift)
            }
            _ => None,
        };
        let (at, back) = ui.ctx().input_mut(|i| {
            let at = i.events.iter().position(|e| tab(e).is_some())?;
            Some((at, tab(&i.events.remove(at))?))
        })?;
        self.hold_keys(ui, at);
        Some(back)
    }

    /// Take what this frame's events from `from` on type, for the next frame to have first
    /// ([`carried_keys`](Self::carried_keys)).
    fn hold_keys(&mut self, ui: &egui::Ui, from: usize) {
        let mut held = Vec::new();
        ui.ctx().input_mut(|i| {
            let mut k = 0;
            i.events.retain(|e| {
                let take = k >= from && matches!(e, egui::Event::Key { .. } | egui::Event::Text(_));
                k += 1;
                if take {
                    held.push(e.clone());
                }
                !take
            });
        });
        if !held.is_empty() {
            self.carried_keys.splice(0..0, held);
            ui.ctx().request_repaint();
        }
    }

    /// Show the box of the table cell being typed into, over that cell; Enter commits (unless
    /// the value does not read), Escape cancels, a click elsewhere commits, and Tab commits and goes
    /// on to the next cell ([`Self::go_to_next_cell`]). Returns whether a commit changed the
    /// molecule.
    fn show_table_edit(&mut self, ui: &mut egui::Ui) -> bool {
        let Some(edit) = self.table_edit.as_ref() else { return false };
        let cell_rect = self
            .last_table_cells
            .get(&edit.id)
            .and_then(|cells| cells.iter().find(|(c, _)| *c == edit.cell))
            .map(|(_, r)| *r);
        let (Some(rect), true) = (cell_rect, self.molecule.object_by_id(edit.id).is_some()) else {
            self.table_edit = None;
            return false;
        };
        let size = (rect.height() * 0.6).max(10.0);
        // Over the value: at the left of ChemDraw's cells, at the right of the editor's own.
        let width = rect.width().max(80.0);
        let (at, align, family) = if scene::table_is_chemdraws(&self.molecule, &self.config.style) {
            (rect.min, egui::Align::Min, fonts::drawing_family())
        } else {
            let family = fonts::table_font().map_or_else(fonts::drawing_family, |f| f.family(&fonts::drawing_family()));
            (egui::pos2(rect.right() - width, rect.top()), egui::Align::Max, family)
        };
        let tab = if egui::Popup::is_any_open(ui.ctx()) { None } else { self.take_tab(ui) };
        let Some(edit) = self.table_edit.as_mut() else { return false };
        let area = egui::Area::new(egui::Id::unique("chembuilder_table_cell_edit"))
            .fixed_pos(at)
            .order(egui::Order::Foreground)
            .show(ui.ctx(), |ui| {
                let response = egui::TextEdit::singleline(&mut edit.text)
                    .desired_width(width)
                    .align(egui::Align2([align, egui::Align::Min]))
                    .font(egui::FontId::new(size, family))
                    // Tab is the box's: it takes the keyboard to no other widget.
                    .lock_focus(true)
                    .show(ui)
                    .response;
                if let Some(error) = &edit.error {
                    ui.colored_label(egui::Color32::from_rgb(200, 40, 40), error);
                }
                response
            });
        let response = area.inner;
        keep_focus(&response);
        let (enter, escape) = ui.input(|i| (i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Escape)));
        let clicked_elsewhere = ui.input(|i| i.pointer.any_pressed())
            && ui.input(|i| i.pointer.interact_pos()).is_some_and(|p| !area.response.rect.contains(p));
        if escape {
            self.table_edit = None;
            response.surrender_focus();
            false
        } else if enter || clicked_elsewhere {
            let changed = self.commit_table_edit();
            if clicked_elsewhere {
                // A click away never leaves a refused box behind.
                self.table_edit = None;
            }
            if self.table_edit.is_none() {
                response.surrender_focus();
            }
            changed
        } else if let Some(back) = tab {
            // Shown in the next frame, where the table then has the cell.
            let changed = self.go_to_next_cell(back);
            if self.table_edit.as_ref().is_some_and(|e| e.error.is_none()) {
                // Another cell's text in the same box: the cursor as in one just opened.
                egui::TextEdit::store_state(ui.ctx(), response.id, egui::text_edit::TextEditState::default());
                ui.ctx().request_repaint();
            } else if self.table_edit.is_none() {
                response.surrender_focus();
            }
            changed
        } else {
            false
        }
    }

    /// Set the hover state (and the pointer tracking) for a pointer at `mouse_pos`, screen
    /// coordinates over the canvas, or for no pointer.
    pub(crate) fn hover_at(&mut self, mouse_pos: Option<egui::Pos2>, center: egui::Pos2) {
        self.pointer_active = mouse_pos.is_some();
        self.hover_screen = mouse_pos;
        if let Some(mouse_pos) = mouse_pos {
            self.last_mouse_mol = self.screen_to_mol(mouse_pos, center);
            self.hovered_atom = self.hit_test_atom(mouse_pos, center);
            // An atom beats a page object, and a page object a bond (a label or condition
            // text sitting over a bond is what the pointer is meant to be on).
            self.hovered_object =
                if self.hovered_atom.is_none() { self.hit_test_object(mouse_pos, center) } else { None };
            self.hovered_bond = if self.hovered_atom.is_none() && self.hovered_object.is_none() {
                self.hit_test_bond(mouse_pos, center)
            } else {
                None
            };
        } else {
            self.hovered_atom = None;
            self.hovered_bond = None;
            self.hovered_object = None;
        }
        // The keys build on what the last one drew until the pointer moves.
        if let Some(atom) = self.onward_atom(mouse_pos) {
            self.hovered_atom = Some(atom);
            self.hovered_bond = None;
            self.hovered_object = None;
        }
    }

    /// This frame's undo (Ctrl+Z) or redo (Ctrl+Y, Ctrl+Shift+Z) chord, as (undo, redo). On macOS
    /// Cmd does as Ctrl.
    ///
    /// Undo and redo act ahead of the tools' keys, so they only keep their place among the
    /// frame's keys when they come first. One with keys ahead of it waits for the next frame,
    /// and so does a second one, each with every keystroke after it ([`carried_keys`]).
    ///
    /// [`carried_keys`]: Self::carried_keys
    fn take_undo_chord(&mut self, ui: &egui::Ui, map: &dyn InputMap) -> (bool, bool) {
        let undo = |e: &egui::Event| input::command_of(map, e) == Some(Command::Undo);
        let redo = |e: &egui::Event| input::command_of(map, e) == Some(Command::Redo);
        let carried_before = self.carried_keys.len();
        let chord = ui.ctx().input_mut(|i| {
            let first_key = i.events.iter().position(|e| matches!(e, egui::Event::Key { pressed: true, .. }));
            let mut chords = i.events.iter().enumerate().filter(|(_, e)| undo(e) || redo(e)).map(|(k, _)| k);
            let Some(first) = chords.next() else { return (false, false) };
            let (now, wait_from) = if Some(first) == first_key {
                (Some((undo(&i.events[first]), redo(&i.events[first]))), chords.next())
            } else {
                (None, Some(first))
            };
            if let Some(from) = wait_from {
                let mut k = 0;
                i.events.retain(|e| {
                    let wait = k >= from && matches!(e, egui::Event::Key { .. } | egui::Event::Text(_));
                    k += 1;
                    if wait {
                        self.carried_keys.push(e.clone());
                    }
                    !wait
                });
            }
            now.unwrap_or((false, false))
        });
        if self.carried_keys.len() > carried_before {
            ui.ctx().request_repaint();
        }
        chord
    }

    /// Main entry point called from the app each frame. Returns true if molecule was modified.
    ///
    /// A host that wants the canvas [`Response`](egui::Response) — to attach a context menu,
    /// say — calls [`show`](Self::show) instead.
    pub fn ui(&mut self, ui: &mut egui::Ui) -> bool {
        self.show(ui).modified
    }

    /// [`ui`](Self::ui), also returning the canvas response.
    pub fn show(&mut self, ui: &mut egui::Ui) -> EditorResponse {
        self.show_with(ui, &Recommended)
    }

    /// [`show`](Self::show), with the mouse, the trackpad and the keys read through `map`.
    pub fn show_with(&mut self, ui: &mut egui::Ui, map: &dyn InputMap) -> EditorResponse {
        let given = |ui: &egui::Ui, command: Command| ui.input(|i| input::given(map, i, &command));
        // Named fonts in texts are drawn with the system's fonts.
        fonts::install(ui.ctx());
        let (rect, response) = ui.allocate_exact_size(ui.available_size(), egui::Sense::click_and_drag());
        let center = rect.center();
        self.canvas = Some(rect);
        let painter = ui.painter_at(rect);

        // Keystrokes last frame handed on (see `carried_keys`) come first.
        let carried = std::mem::take(&mut self.carried_keys);
        if !carried.is_empty() {
            ui.ctx().input_mut(|i| {
                i.events.splice(0..0, carried);
            });
        }

        // Ctrl+0: fit the whole drawing to the canvas, read here so the fit lands in this frame.
        // Not while a text field (ours, or the host's: a focused button does not type) has the
        // keyboard. The drawing shortcuts skip Ctrl-modified keys, so `0` does not also fire.
        let host_typing = ui.ctx().text_edit_focused();
        let text_input = self.label_edit.is_some()
            || self.text_edit.is_some()
            || self.table_edit.is_some()
            || self.rotate_edit.is_some()
            || host_typing;
        if !text_input && given(ui, Command::Fit) {
            self.request_fit();
        }
        // Ctrl+R: the angle box, to turn the selection by a typed angle. It opens (below) in
        // this same frame, which keeps the `r` from the tools' own keys.
        if !text_input && given(ui, Command::AskAngle) {
            self.open_rotate_input();
        }
        // Ctrl+A (Cmd+A on macOS): select everything drawn.
        if !text_input && given(ui, Command::SelectAll) {
            interact::select_all(self, center);
        }
        // Ctrl+Shift+F: flip the selection over the one bond that leaves it. The key is spent
        // here, so that it is not also read by the tools.
        let flip_chord = |e: &egui::Event| input::command_of(map, e) == Some(Command::Flip);
        let flipped = !text_input && ui.input(|i| i.events.iter().any(flip_chord)) && {
            ui.ctx().input_mut(|i| i.events.retain(|e| !flip_chord(e)));
            self.flip_selection()
        };

        // A fit asked for by `request_fit`: this frame's canvas, laid out with the same fonts the
        // draw pass below uses, and before hover/hit testing so the whole frame sees one view.
        let out_of_view = self.reveal_pasted.take().is_some_and(|r| self.pasted_out_of_view(r, rect));
        if std::mem::take(&mut self.fit_requested) || out_of_view {
            self.fit_with_layout(rect, FitOptions::default(), |job| painter.layout_job(job));
        }

        painter.rect_filled(rect, 0.0, egui::Color32::WHITE);

        // `hover_pos()` is None in keyboard-only use. Never substitute a position for it: the
        // editor would hover whatever is drawn there and route keys to it.
        let mouse_pos = response.hover_pos().filter(|p| rect.contains(*p));
        // A press of a button is on what is there.
        if ui.input(|i| i.pointer.any_pressed()) {
            self.onward = None;
        }
        self.hover_at(mouse_pos, center);
        // Selected objects that undo, redo or deletion removed are no longer selected.
        if !self.selected_objects.is_empty() {
            let mol = &self.molecule;
            self.selected_objects.retain(|id| mol.object_by_id(*id).is_some());
        }
        // Likewise selected bonds that a deletion (of the bond or of one of its atoms) removed.
        if !self.selected_bonds.is_empty() {
            let mol = &self.molecule;
            self.selected_bonds.retain(|id| mol.bond_by_id(*id).is_some());
        }

        // The same goes for the atom the keyboard is on (the host can edit `molecule` too).
        self.hotspot_atom = self.hotspot_atom.filter(|&id| self.molecule.atom_by_id(id).is_some());
        // A keyboard bond target is only meaningful while that bond exists; undo, redo, deletion
        // and label expansion can all remove it, so it is checked here once.
        if let Some(bid) = self.hotspot_bond
            && !self.molecule.bonds.iter().any(|b| b.id == bid)
        {
            self.hotspot_bond = None;
        }
        if let Some(bid) = self.context_bond
            && !self.molecule.bonds.iter().any(|b| b.id == bid)
        {
            self.context_bond = None;
        }

        // A right-click remembers the bond under the pointer (or none) for the host's context
        // menu: once the menu opens the pointer is over it, and the hover is gone.
        if response.secondary_clicked() {
            self.context_bond = self.hovered_bond;
        }

        // Scrolls and pinches, with the pointer on the canvas.
        if let Some(mouse_pos) = mouse_pos {
            for action in map.scroll(ui.ctx(), View::Page) {
                match action {
                    ViewAction::Pan(by) => self.pan += by,
                    ViewAction::Zoom(factor) => self.zoom_about(factor, mouse_pos, center),
                    // A page does not turn.
                    ViewAction::Orbit(_) => {}
                }
            }
        }

        // Ctrl+1/2/3/4: switch tool. Handled here, above the tool dispatch, which takes no
        // Ctrl-modified key but the selection shortcuts.
        for tool in [Tool::Select, Tool::Bond, Tool::Eraser, Tool::Rotate3D] {
            if given(ui, Command::Tool(tool.clone())) {
                self.set_tool(tool);
            }
        }

        // Ctrl+Z (Cmd+Z on macOS): undo. Ctrl+Y or Ctrl+Shift+Z: redo.
        let (undo_pressed, redo_pressed) = self.take_undo_chord(ui, map);
        // The text, cell and angle boxes keep Ctrl+Z / Ctrl+Y for their own typing.
        let own_undo = self.text_edit.is_some() || self.table_edit.is_some() || self.rotate_edit.is_some();
        let did_undo = undo_pressed && !own_undo && self.undo();
        let did_redo = redo_pressed && !own_undo && self.redo();
        if did_undo || did_redo {
            // The keys are aimed as they were then, ahead of the pointer or not.
            self.hover_at(mouse_pos, center);
        }

        // Copy/paste only act on the canvas when no text field has focus.
        let editing_text = text_input;

        // Copy (Ctrl/Cmd+C): egui converts the shortcut into Event::Copy/Cut — `key_pressed(C)`
        // does NOT fire — so we listen for those events (with a raw-key fallback). On Windows
        // we publish text + CDX (+ image + Embed Source); elsewhere just text.
        let do_copy = !editing_text
            && ui.input(|i| {
                i.events.iter().any(|e| matches!(e, egui::Event::Copy | egui::Event::Cut))
                    || (i.modifiers.command && i.key_pressed(egui::Key::C))
            });
        if do_copy {
            self.copy(ui.ctx());
        }

        // Paste (Ctrl+V). On Windows, detect the keystroke from the OS (egui's Ctrl+V is
        // text-only and won't fire for ChemDraw's non-text CDX) and read the clipboard
        // directly. Elsewhere, use egui's Event::Paste(text).
        #[cfg(windows)]
        {
            let app_focused = ui.input(|i| i.focused);
            // Always sample the key so edge-detection state stays current, even if suppressed.
            let ctrl_v = self.ctrl_v_pressed();
            if ctrl_v && app_focused && !editing_text {
                self.paste_clipboard();
            }
        }
        #[cfg(not(windows))]
        if !editing_text {
            let pasted = ui.input(|i| {
                i.events.iter().find_map(|e| match e {
                    egui::Event::Paste(t) => Some(t.clone()),
                    _ => None,
                })
            });
            if let Some(text) = pasted {
                self.paste_from_string(&text);
            }
        }

        // Ctrl+K: toggle background clean-up (start, or stop if already running).
        // Ctrl+Shift+K: clean up the reaction scheme around its arrows.
        let cleanup_toggle = given(ui, Command::CleanUp);
        let reaction_cleanup = given(ui, Command::CleanUpReaction);
        if cleanup_toggle {
            self.toggle_cleanup();
        }
        if reaction_cleanup {
            self.cleanup_reaction();
        }
        // Pump the background job: live-preview positions, finalize when done.
        let was_cleaning = self.is_cleaning();
        let cleaning = self.poll_cleanup();
        if cleaning || was_cleaning {
            // Keep animating while the worker runs, and force one more frame on completion
            // so the toolbar button reverts from "Stop" to "Clean Up" (egui is otherwise
            // idle without input).
            ui.ctx().request_repaint();
        }

        // ── Label text-edit overlay ──────────────────────────────────────────
        let mut label_confirmed = false;
        let mut label_focus_lost = false;
        // Extract what we need before the mutable borrow of label_edit
        // Font size scales with zoom so it tracks the panzoom transform (zoom == 1.0 = baseline),
        // and with the label's own size, so the box shows the label as large as it is drawn.
        let label_scale = self
            .label_edit
            .as_ref()
            .and_then(|(atom_id, _)| self.molecule.atom_by_id(*atom_id))
            .map_or(1.0, |a| a.label_style.scale());
        let label_size = self.config.style.label_size * self.zoom * label_scale;
        let label_state: Option<(u32, egui::Pos2)> = self.label_edit.as_ref().and_then(|(atom_id, _)| {
            let pos = self.molecule.atom_by_id(*atom_id)?.pos;
            Some((*atom_id, self.mol_to_screen(pos, center)))
        });

        // Set when the box is confirmed: the text, and whether it is for every selected atom.
        let mut label_typed: Option<(String, bool)> = None;
        let label_atoms = label_state.map_or(1, |(id, _)| interact::key_targets(self, id).len());

        if let (Some((edit_id, screen_pos)), Some((_, text))) = (label_state, self.label_edit.as_mut()) {
            let box_id = response.id.with("label_edit_box");
            let area_resp = egui::Area::new(egui::Id::unique("label_edit_area"))
                .fixed_pos(screen_pos + egui::vec2(12.0, -12.0))
                .show(ui.ctx(), |ui| {
                    // Focus the box *before* it reads this frame's input: focus requested after
                    // `TextEdit::show` only reaches it next frame, dropping the first letter typed.
                    // Not focused yet means just opened: select the pre-filled element text too,
                    // so typing replaces it.
                    if !ui.memory(|m| m.has_focus(box_id)) {
                        let mut state = egui::text_edit::TextEditState::default();
                        state.cursor.set_char_range(Some(egui::text::CCursorRange::two(
                            egui::text::CCursor::new(0),
                            egui::text::CCursor::new(text.chars().count()),
                        )));
                        state.store(ui.ctx(), box_id);
                        ui.memory_mut(|m| m.request_focus(box_id));
                    }
                    let response = egui::TextEdit::singleline(text)
                        .id(box_id)
                        // As wide as what is typed: the letters are as large as the label's.
                        .desired_width(80.0)
                        .clip_text(false)
                        .font(egui::FontId::new(label_size, fonts::drawing_family()))
                        .show(ui)
                        .response;
                    // egui lays a new `Area` out in an invisible sizing pass, where the box lets
                    // go of focus. Take it back, or next frame the box looks just opened and
                    // selects the typed text for the next key to replace.
                    if ui.is_sizing_pass() {
                        ui.memory_mut(|m| m.request_focus(box_id));
                    }
                    if label_atoms > 1 {
                        let note = i18n::trf(i18n::language(), Msg::AppliesToAtoms, &[("n", &label_atoms)]);
                        ui.label(egui::RichText::new(note).small().color(BOX_NOTE));
                    }
                    response
                });
            // Focus is asked for only when the box opens, above: asked every frame, it would be
            // taken back from a click elsewhere and `lost_focus()` could never fire.

            let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
            let escape = ui.input(|i| i.key_pressed(egui::Key::Escape));
            let lost_focus = area_resp.inner.lost_focus();
            if enter || lost_focus {
                let typed = text.trim().to_string();
                // A click away from a box nothing was typed into is no order to write the one
                // atom's label over the others.
                let unchanged = self.molecule.atom_by_id(edit_id).is_some_and(|a| a.element == typed);
                label_typed = Some((typed, enter || !unchanged));
                label_confirmed = true;
            }
            if escape {
                label_confirmed = true;
            }
            // A click elsewhere that closes the box (focus lost other than by Enter or Escape) is
            // spent closing it, and does not also reach the canvas below.
            label_focus_lost = lost_focus && !enter && !escape;

            // Hand keyboard focus back to the canvas the moment the editor closes: a `TextEdit`
            // that stops being shown keeps its focus until egui reaps it, which would eat the
            // first key after committing.
            if label_confirmed {
                area_resp.inner.surrender_focus();
                // The keys typed into the box are its own: only those after the Enter or Escape
                // that closed it reach the canvas shortcuts (`h⏎` in one frame must not also fire
                // `h` on the atom). Closed by a click, the canvas sits this frame out
                // (`label_focus_lost`), so the keys after the click wait for `carried_keys`.
                let mut after_click = Vec::new();
                ui.ctx().input_mut(|i| {
                    let closed_at = if label_focus_lost {
                        // egui moves focus on the click, which completes on the release.
                        i.events.iter().position(|e| matches!(e, egui::Event::PointerButton { pressed: false, .. }))
                    } else {
                        i.events.iter().position(|e| {
                            matches!(
                                e,
                                egui::Event::Key { key: egui::Key::Enter | egui::Key::Escape, pressed: true, .. }
                            )
                        })
                    };
                    let end = closed_at.map_or(i.events.len(), |k| k + 1);
                    let mut k = 0;
                    i.events.retain(|e| {
                        let typed = matches!(e, egui::Event::Key { .. } | egui::Event::Text(_));
                        k += 1;
                        if typed && k > end && label_focus_lost {
                            after_click.push(e.clone());
                            return false;
                        }
                        k > end || !typed
                    });
                });
                if !after_click.is_empty() {
                    // Ahead of any an undo chord handed on: those came later.
                    self.carried_keys.splice(0..0, after_click);
                    ui.ctx().request_repaint();
                }
            }
        } else if self.label_edit.is_some() {
            label_confirmed = true; // atom no longer exists
        }
        if let (Some((atom_id, _)), Some((typed, all))) = (label_state, label_typed) {
            let targets = if all { interact::key_targets(self, atom_id) } else { vec![atom_id] };
            tools::as_one_step(self, |editor| interact::write_label(editor, &targets, &typed));
        }
        if label_confirmed {
            self.label_edit = None;
        }
        let label_editing = self.label_edit.is_some();

        // ── Page text box ────────────────────────────────────────────────────
        // The keys of a frame that starts with a text or cell box open are the box's, the
        // Enter or Escape that closes it included: none of them reaches the tools' shortcuts.
        let text_was_open = self.text_edit.is_some() || self.table_edit.is_some();
        let text_committed = self.show_text_edit(ui, center) | self.show_table_edit(ui);
        let text_editing = self.text_edit.is_some() || self.table_edit.is_some();

        // ── Angle box (turn the selection by a typed angle) ──────────────────
        // The canvas sits out every frame the box is open, and the one it closes in: the Enter,
        // the Escape or the click that closed it is spent on closing it, and the keys typed
        // into it (digits, Backspace, Delete) never reach the tools' shortcuts.
        let (rotate_committed, rotate_closed) = self.show_rotate_edit(ui, center, response.id);
        let rotate_editing = self.rotate_edit.is_some() || rotate_closed;

        // What the canvas takes this frame (see `tools` for the rules):
        // - the pointer, unless one of the editor's own boxes is open or closed this frame (the
        //   click that closes one is spent on that), or a cleanup is rewriting the positions
        //   (editing would fight the worker). A host's text field does not stop it: a click on
        //   the canvas takes the keyboard from it.
        // - the keys, unless any text field has the keyboard or had it as the frame began
        //   (typing must not leak into the shortcuts), or a cleanup runs.
        let own_box = label_editing || label_focus_lost || text_editing || rotate_editing;
        let pointer_input = !(own_box || cleaning);
        let key_input = !(own_box || text_was_open || cleaning || ui.ctx().text_edit_focused());
        if cleaning && response.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Progress);
        }
        self.press_closes = text_was_open || egui::Popup::is_any_open(ui.ctx());
        let tool_modified = tools::dispatch(self, &response, center, ui, map, pointer_input, key_input);
        // The layout frames follow what was edited, here or by the host since the last frame.
        let laid_out = self.update_layouts();
        // Next frame's keys start out from here (see `interact::hover_at_key`).
        self.pointer_screen = mouse_pos;
        // The pointer has moved, or left: it points for itself again, also once it is back.
        if self.onward_atom(mouse_pos).is_none() {
            self.onward = None;
        }

        // A drag with another button than the tools' (`PrimaryDrag`) pans, whatever the tool,
        // after the tool handler so the tool sees this frame's pre-pan view.
        if pointer_input && let Some(by) = map.drag_pan(&response, View::Page) {
            self.pan += by;
        }
        let modified = cleanup_toggle
            | label_confirmed
            | text_committed
            | rotate_committed
            | flipped
            | tool_modified
            | laid_out
            | cleaning
            | did_undo
            | did_redo;

        // Build the structures once; keep the label rects for next frame's hit testing.
        let structures = draw::structure_scene(self, &painter, center, true);
        self.last_label_rects = structures.labels.iter().map(|(id, l)| (*id, l.rect)).collect();
        // Painted from the same display list as the exported pictures, so the two look alike.
        let list = DisplayList::from_scene(&structures, &RenderOpts::default());
        draw::draw_structures(self, &painter, center, &list);
        let painted = draw::draw_page_objects(self, &painter, center);
        self.last_object_rects = painted.rects;
        self.last_table_cells = painted.cells;
        draw::draw_overlays(self, &painter, center);

        EditorResponse { response, modified }
    }
}

/// The angle box's state while it is open.
#[derive(Debug, Clone, PartialEq)]
struct RotateEdit {
    /// What has been typed so far.
    text: String,
    /// The box has yet to be given the keyboard: when it opens, and after an Enter on
    /// something that is not an angle.
    focus: bool,
}

/// The angle typed into the angle box, in degrees: a number, with a decimal point or comma, a
/// sign, and a `°` after it if the user likes. Full-width digits (an IME left on) count too.
pub(crate) fn parse_angle(text: &str) -> Option<f32> {
    let ascii: String = text
        .trim()
        .trim_end_matches('°')
        .trim()
        .chars()
        .map(|c| match c {
            '０'..='９' => char::from(b'0' + (c as u32 - '０' as u32) as u8),
            ',' | '．' | '，' => '.',
            '－' | '−' | 'ー' => '-',
            '＋' => '+',
            c => c,
        })
        .collect();
    ascii.parse::<f32>().ok().filter(|degrees| degrees.is_finite())
}

pub fn point_to_segment_dist(p: egui::Pos2, a: egui::Pos2, b: egui::Pos2) -> f32 {
    let ab = b - a;
    let ap = p - a;
    let ab_sq = ab.length_sq();
    if ab_sq == 0.0 {
        return ap.length();
    }
    let t = ((ap.x * ab.x + ap.y * ab.y) / ab_sq).clamp(0.0, 1.0);
    (p - (a + ab * t)).length()
}

pub fn normalize_angle(a: f32) -> f32 {
    let mut a = a;
    while a > std::f32::consts::PI {
        a -= std::f32::consts::TAU;
    }
    while a < -std::f32::consts::PI {
        a += std::f32::consts::TAU;
    }
    a
}

#[cfg(test)]
mod clipboard_tests {
    use super::*;

    #[test]
    fn copy_paste_roundtrip() {
        let mut e = ChemStructEditor::default();
        let a = e.molecule.add_atom("O".to_string(), [0.0, 0.0], 0);
        let b = e.molecule.add_atom("C".to_string(), [1.5, 0.0], 0);
        e.molecule.add_bond(a, b, BondOrder::Double);

        // Copy (whole molecule, since nothing is selected).
        let text = e.copy_to_string().expect("should copy");
        assert!(text.starts_with(CLIP_PREFIX));

        let atoms_before = e.molecule.atoms.len();
        let bonds_before = e.molecule.bonds.len();
        assert!(e.paste_from_string(&text));
        assert_eq!(e.molecule.atoms.len(), atoms_before + 2);
        assert_eq!(e.molecule.bonds.len(), bonds_before + 1);
        assert_eq!(e.selected_atoms.len(), 2, "pasted atoms should be selected");

        // Foreign clipboard text is ignored.
        assert!(!e.paste_from_string("just some text"));
        assert!(!e.paste_from_string(""));
    }

    /// With something selected only that is copied; a bond alone brings its two atoms.
    #[test]
    fn a_copy_holds_the_selection_alone() {
        let mut e = ChemStructEditor::default();
        let ids: Vec<u32> = (0..4).map(|k| e.molecule.add_atom("C".into(), [k as f32 * 1.5, 0.0], 0)).collect();
        for w in ids.windows(2) {
            e.molecule.add_bond(w[0], w[1], BondOrder::Single);
        }
        let paste = |text: &str| {
            let mut into = ChemStructEditor::default();
            assert!(into.paste_from_string(text));
            (into.molecule.atoms.len(), into.molecule.bonds.len())
        };
        assert_eq!(paste(&e.copy_to_string().unwrap()), (4, 3));
        e.selected_bonds = [e.molecule.bonds[1].id].into();
        assert_eq!(paste(&e.copy_to_string().unwrap()), (2, 1));
        e.selected_atoms = [ids[0]].into();
        e.selected_bonds.clear();
        assert_eq!(paste(&e.copy_to_string().unwrap()), (1, 0));
        // Text from a version that did not write the whole part is still read.
        let old = r#"chembuilder-mol:{"atoms":[{"element":"N","pos":[0.0,0.0],"charge":0}],"bonds":[]}"#;
        assert_eq!(paste(old), (1, 0));
    }

    #[test]
    fn copy_paste_preserves_ring_fills() {
        let mut e = ChemStructEditor::default();
        // A triangle ring, filled green.
        let a = e.molecule.add_atom("C".to_string(), [0.0, 0.0], 0);
        let b = e.molecule.add_atom("C".to_string(), [1.5, 0.0], 0);
        let c = e.molecule.add_atom("C".to_string(), [0.75, 1.3], 0);
        e.molecule.add_bond(a, b, BondOrder::Single);
        e.molecule.add_bond(b, c, BondOrder::Single);
        e.molecule.add_bond(c, a, BondOrder::Single);
        e.molecule.set_ring_fill(vec![a, b, c], [0, 200, 0, 128]);

        let text = e.copy_to_string().expect("copy");
        // A fresh editor receives the paste; the fill's color survives the round-trip.
        let mut e2 = ChemStructEditor::default();
        assert!(e2.paste_from_string(&text));
        assert_eq!(e2.molecule.ring_fills.len(), 1, "the ring fill was pasted");
        assert_eq!(e2.molecule.ring_fills[0].color, [0, 200, 0, 128], "with its color");
        // And it references three real, freshly-created atoms.
        assert_eq!(e2.molecule.ring_fills[0].atoms.len(), 3);
        for id in &e2.molecule.ring_fills[0].atoms {
            assert!(e2.molecule.atom_by_id(*id).is_some());
        }
    }

    #[test]
    fn fill_ring_at_colors_the_smallest_ring() {
        let mut e = ChemStructEditor::default();
        let ids: Vec<u32> = (0..6)
            .map(|k| {
                let a = (k as f32) * std::f32::consts::TAU / 6.0;
                e.molecule.add_atom("C".to_string(), [a.cos(), a.sin()], 0)
            })
            .collect();
        for k in 0..6 {
            e.molecule.add_bond(ids[k], ids[(k + 1) % 6], BondOrder::Single);
        }
        assert!(e.fill_ring_at(ids[0], [255, 0, 0, 255]));
        assert_eq!(e.molecule.ring_fills.len(), 1);
        assert_eq!(e.molecule.ring_fills[0].atoms.len(), 6);
        // Undo (the fill recorded a snapshot) removes it again.
        assert!(e.undo());
        assert!(e.molecule.ring_fills.is_empty());
    }

    // Benzene (6-ring) with a 4-ring fused onto its b0—b1 edge, plus the two square-only atoms.
    // Returns (editor, benzene_ids, square_only_s0, square_only_s1).
    fn fused_benzene_and_square() -> (ChemStructEditor, Vec<u32>, u32, u32) {
        use std::f32::consts::TAU;
        let mut e = ChemStructEditor::default();
        let b: Vec<u32> = (0..6)
            .map(|k| {
                let a = (k as f32) * TAU / 6.0;
                e.molecule.add_atom("C".to_string(), [a.cos(), a.sin()], 0)
            })
            .collect();
        for k in 0..6 {
            e.molecule.add_bond(b[k], b[(k + 1) % 6], BondOrder::Single);
        }
        // Square: b1—s0—s1—b0, sharing the b0—b1 edge with benzene.
        let s0 = e.molecule.add_atom("C".to_string(), [2.0, 0.5], 0);
        let s1 = e.molecule.add_atom("C".to_string(), [2.0, -0.5], 0);
        e.molecule.add_bond(b[1], s0, BondOrder::Single);
        e.molecule.add_bond(s0, s1, BondOrder::Single);
        e.molecule.add_bond(s1, b[0], BondOrder::Single);
        (e, b, s0, s1)
    }

    // Every consecutive pair (including the wrap) of a filled ring must be a real bond, or the
    // fill polygon self-intersects. Also returns the fill's atoms as an unordered set.
    fn assert_ring_is_a_cycle(e: &ChemStructEditor) -> std::collections::HashSet<u32> {
        let ring = &e.molecule.ring_fills[0].atoms;
        for w in 0..ring.len() {
            let (u, v) = (ring[w], ring[(w + 1) % ring.len()]);
            assert!(
                e.molecule.neighbor_atom_ids(u).contains(&v),
                "polygon edge {u}->{v} must be a real bond (cyclic order)"
            );
        }
        ring.iter().copied().collect()
    }

    #[test]
    fn fill_selected_ring_fills_the_selected_ring_on_a_fused_bicyclic() {
        // Selecting the square's four atoms fills the square, even with the hotspot on benzene.
        let (mut e, b, s0, s1) = fused_benzene_and_square();
        e.selected_atoms = [b[0], b[1], s0, s1].into_iter().collect();
        e.hotspot_atom = Some(b[3]); // on benzene, off the square

        assert!(e.fill_selected_ring([255, 0, 0, 255]));
        assert_eq!(e.molecule.ring_fills.len(), 1);
        let filled = assert_ring_is_a_cycle(&e);
        assert_eq!(
            filled,
            [b[0], b[1], s0, s1].into_iter().collect(),
            "the four selected atoms — the square — are filled, not benzene"
        );
    }

    #[test]
    fn fill_selected_ring_fills_benzene_when_benzene_is_selected() {
        // The mirror case: selecting benzene's six atoms fills the hexagon, even with the
        // hotspot parked on a square-only atom.
        let (mut e, b, s0, _s1) = fused_benzene_and_square();
        e.selected_atoms = b.iter().copied().collect();
        e.hotspot_atom = Some(s0); // on the square, off benzene

        assert!(e.fill_selected_ring([0, 0, 255, 255]));
        assert_eq!(e.molecule.ring_fills.len(), 1);
        let filled = assert_ring_is_a_cycle(&e);
        assert_eq!(
            filled,
            b.iter().copied().collect(),
            "the six selected atoms — benzene — are filled, not the square"
        );
    }

    #[test]
    fn fill_selected_ring_fills_every_ring_of_a_fused_selection() {
        // Selecting both fused rings whole fills both, not just the smaller one.
        let (mut e, b, s0, s1) = fused_benzene_and_square();
        e.selected_atoms = b.iter().copied().chain([s0, s1]).collect();

        assert!(e.fill_selected_ring([255, 0, 0, 255]));
        let mut sizes: Vec<usize> = e.molecule.ring_fills.iter().map(|rf| rf.atoms.len()).collect();
        sizes.sort_unstable();
        assert_eq!(sizes, vec![4, 6], "square and hexagon filled, no envelope ring");
        // One undo step reverts all of them.
        assert!(e.undo());
        assert!(e.molecule.ring_fills.is_empty());
    }

    #[test]
    fn fill_selected_ring_fills_separate_selected_rings() {
        // Two disconnected hexagons selected together: both are filled.
        use std::f32::consts::TAU;
        let mut e = ChemStructEditor::default();
        for cx in [0.0f32, 5.0] {
            let ids: Vec<u32> = (0..6)
                .map(|k| {
                    let a = (k as f32) * TAU / 6.0;
                    e.molecule.add_atom("C".to_string(), [cx + a.cos(), a.sin()], 0)
                })
                .collect();
            for k in 0..6 {
                e.molecule.add_bond(ids[k], ids[(k + 1) % 6], BondOrder::Single);
            }
            e.selected_atoms.extend(ids);
        }
        assert!(e.fill_selected_ring([0, 0, 255, 255]));
        assert_eq!(e.molecule.ring_fills.len(), 2);
    }

    #[test]
    fn fill_selected_ring_fills_a_ring_whose_atoms_are_all_shared() {
        // Triphenylene-like: a central hexagon c0..c5 with a hexagon fused on c0—c1, c2—c3 and
        // c4—c5. Every central atom also lies on an outer ring, yet the central ring is filled.
        use std::f32::consts::TAU;
        let mut e = ChemStructEditor::default();
        let c: Vec<u32> = (0..6)
            .map(|k| {
                let a = (k as f32) * TAU / 6.0;
                e.molecule.add_atom("C".to_string(), [a.cos(), a.sin()], 0)
            })
            .collect();
        for k in 0..6 {
            e.molecule.add_bond(c[k], c[(k + 1) % 6], BondOrder::Single);
        }
        let mut all = c.clone();
        for k in [0usize, 2, 4] {
            // Outer ring: c[k]—o0—o1—o2—o3—c[k+1].
            let o: Vec<u32> =
                (0..4).map(|j| e.molecule.add_atom("C".to_string(), [10.0 + k as f32, j as f32], 0)).collect();
            e.molecule.add_bond(c[k], o[0], BondOrder::Single);
            for j in 0..3 {
                e.molecule.add_bond(o[j], o[j + 1], BondOrder::Single);
            }
            e.molecule.add_bond(o[3], c[k + 1], BondOrder::Single);
            all.extend(o);
        }
        e.selected_atoms = all.into_iter().collect();
        assert!(e.fill_selected_ring([0, 200, 0, 255]));
        assert_eq!(e.molecule.ring_fills.len(), 4, "three outer rings plus the central one");
        let central: std::collections::HashSet<u32> = c.iter().copied().collect();
        assert!(
            e.molecule
                .ring_fills
                .iter()
                .any(|rf| rf.atoms.iter().copied().collect::<std::collections::HashSet<_>>() == central)
        );
    }

    #[test]
    fn fill_selected_ring_falls_back_to_seed_when_selection_forms_no_ring() {
        // A selection that encloses no ring of its own falls back to the smallest ring through
        // the lowest selected atom (still preferring the selection over the hotspot).
        let (mut e, b, s0, _s1) = fused_benzene_and_square();
        // b[0] and s0 do not form a cycle by themselves; b[0] is on both rings, and its
        // smallest ring is the 4-membered square.
        e.selected_atoms = [b[0], s0].into_iter().collect();
        e.hotspot_atom = Some(b[3]);
        assert!(e.fill_selected_ring([0, 200, 0, 255]));
        assert_eq!(e.molecule.ring_fills[0].atoms.len(), 4, "fell back to b0's smallest ring");
    }

    /// Three bonds 120° apart leave three equal gaps; the new bond takes the rightmost, however
    /// rounding leans, including the bond pointing left landing at +π or at -π.
    #[test]
    fn a_new_bond_between_equal_gaps_goes_right() {
        for lean in [0.0_f32, 1e-6, -1e-6] {
            let mut e = ChemStructEditor::default();
            let c = e.molecule.add_atom("C".into(), [0.0, 0.0], 0);
            let at = |deg: f32| [1.5 * deg.to_radians().cos(), 1.5 * deg.to_radians().sin()];
            let left = e.molecule.add_atom("C".into(), [-1.5, lean], 0);
            let up = e.molecule.add_atom("C".into(), at(-60.0), 0);
            let down = e.molecule.add_atom("C".into(), at(60.0), 0);
            for n in [left, up, down] {
                e.molecule.add_bond(c, n, BondOrder::Single);
            }
            let angle = e.best_new_bond_angle(c);
            assert!(angle.cos() > 0.999, "lean {lean}: the new bond points at {}°", angle.to_degrees());
        }
    }

    #[test]
    fn paste_molecule_recenters_on_cursor() {
        let mut e = ChemStructEditor { last_mouse_mol: [5.0, 7.0], ..Default::default() };
        // A structure with large absolute coords, like CDX pasted from ChemDraw.
        let mut other = Molecule::default();
        other.add_atom("C".to_string(), [100.0, 200.0], 0);
        other.add_atom("O".to_string(), [101.5, 200.0], 0);
        assert!(e.paste_drawing(&other));
        let n = e.molecule.atoms.len() as f32;
        let cx = e.molecule.atoms.iter().map(|a| a.pos[0]).sum::<f32>() / n;
        let cy = e.molecule.atoms.iter().map(|a| a.pos[1]).sum::<f32>() / n;
        assert!(
            (cx - 5.0).abs() < 0.01 && (cy - 7.0).abs() < 0.01,
            "pasted centroid should land on the cursor, got ({cx},{cy})"
        );
    }
}

#[cfg(test)]
mod undo_redo_tests {
    use super::*;

    #[test]
    fn undo_then_redo_restores_the_undone_state() {
        let mut e = ChemStructEditor::default();
        e.push_undo(); // snapshot of the empty molecule
        e.molecule.add_atom("C".to_string(), [0.0, 0.0], 0);

        assert!(e.undo(), "should undo back to the empty molecule");
        assert!(e.molecule.atoms.is_empty());

        assert!(e.redo(), "should redo back to the one-atom state");
        assert_eq!(e.molecule.atoms.len(), 1);

        assert!(!e.redo(), "nothing left to redo");
    }

    #[test]
    fn a_new_edit_clears_the_redo_stack() {
        let mut e = ChemStructEditor::default();
        e.push_undo();
        e.molecule.add_atom("C".to_string(), [0.0, 0.0], 0);
        assert!(e.undo());
        assert_eq!(e.redo_stack.len(), 1);

        // A fresh edit (push_undo + mutation) should invalidate the old redo branch.
        e.push_undo();
        e.molecule.add_atom("O".to_string(), [1.5, 0.0], 0);
        assert!(e.redo_stack.is_empty(), "starting a new edit after undo must clear redo");
        assert!(!e.redo());
    }

    #[test]
    fn ctrl_z_undoes_a_click_placed_atom_through_the_full_ui() {
        use crate::testkit::{run_frame, run_frame_with_modifiers};

        let ctx = egui::Context::default();
        let mut editor = ChemStructEditor::default();
        let screen_rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 480.0));
        let p1 = egui::pos2(300.0, 200.0);
        let p2 = egui::pos2(450.0, 280.0);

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
        assert_eq!(editor.molecule.atoms.len(), 2, "two clicks on empty canvas should place two atoms");

        let (events, modifiers) = crate::testkit::chord("Ctrl+Z");
        run_frame_with_modifiers(&ctx, screen_rect, &mut editor, events, modifiers);
        assert_eq!(editor.molecule.atoms.len(), 1, "Ctrl+Z should undo the second atom placement");
    }
}

/// Tests for the editor's view (camera): the mol <-> screen mapping, scroll zoom and
/// middle-button pan.
#[cfg(test)]
mod view_tests {
    use super::*;
    use crate::testkit::run_frame;

    /// Several non-trivial cameras, including the zoom clamp bounds.
    fn cameras() -> Vec<(f32, egui::Vec2)> {
        vec![
            (1.0, egui::Vec2::ZERO),
            (0.1, egui::vec2(-40.0, 12.5)),
            (2.75, egui::vec2(130.0, -77.0)),
            (20.0, egui::vec2(3.0, 9000.0)),
        ]
    }

    fn assert_close(a: egui::Pos2, b: egui::Pos2, what: &str) {
        assert!((a.x - b.x).abs() <= 1e-3 && (a.y - b.y).abs() <= 1e-3, "{what}: {a:?} != {b:?}");
    }

    #[test]
    fn mol_to_screen_and_screen_to_mol_round_trip() {
        let center = egui::pos2(321.0, 245.0);
        for (zoom, pan) in cameras() {
            let e = ChemStructEditor { zoom, pan, ..Default::default() };
            for p in [[0.0, 0.0], [1.5, -2.25], [-7.0, 3.0]] {
                let back = e.screen_to_mol(e.mol_to_screen(p, center), center);
                assert!(
                    (back[0] - p[0]).abs() <= 1e-4 && (back[1] - p[1]).abs() <= 1e-4,
                    "zoom {zoom} pan {pan:?}: {p:?} round-tripped to {back:?}"
                );
            }
            for s in [center, egui::pos2(0.0, 0.0), egui::pos2(800.0, 13.0)] {
                let back = e.mol_to_screen(e.screen_to_mol(s, center), center);
                assert_close(back, s, &format!("zoom {zoom} pan {pan:?}: screen round trip"));
            }
        }
    }

    #[test]
    fn mol_to_screen_places_the_origin_at_center_plus_pan_and_scales_by_zoom() {
        let center = egui::pos2(321.0, 245.0);
        let e = ChemStructEditor { zoom: 2.0, pan: egui::vec2(10.0, -5.0), ..Default::default() };
        assert_close(e.mol_to_screen([0.0, 0.0], center), center + e.pan, "origin");
        assert_close(
            e.mol_to_screen([1.0, 1.0], center),
            center + e.pan + egui::vec2(2.0 * SCALE_FACTOR, 2.0 * SCALE_FACTOR),
            "unit offset",
        );
    }

    #[test]
    fn draw_transform_agrees_with_mol_to_screen() {
        let center = egui::pos2(321.0, 245.0);
        for (zoom, pan) in cameras() {
            let e = ChemStructEditor { zoom, pan, ..Default::default() };
            let t = draw::editor_transform_for_tests(&e, center);
            assert_eq!(t.visual_scale, zoom, "visual sizes scale by zoom alone");
            for p in [[0.0, 0.0], [1.5, -2.25], [-7.0, 3.0]] {
                assert_close(t.apply(p), e.mol_to_screen(p, center), &format!("zoom {zoom} pan {pan:?} point {p:?}"));
            }
        }
    }

    #[test]
    fn scroll_zoom_keeps_the_point_under_the_cursor_fixed() {
        let ctx = egui::Context::default();
        let mut editor = ChemStructEditor { zoom: 1.3, pan: egui::vec2(25.0, -15.0), ..Default::default() };
        let screen_rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 480.0));
        // Off-center, so a zoom about the canvas center (rather than the cursor) would move it.
        let cursor = egui::pos2(500.0, 120.0);

        // Two frames: the canvas only reports hover once egui has laid it out a frame earlier.
        for _ in 0..2 {
            run_frame(&ctx, screen_rect, &mut editor, vec![egui::Event::PointerMoved(cursor)]);
        }
        assert!(editor.pointer_active, "the cursor must be over the canvas");
        // `last_mouse_mol` is `screen_to_mol(cursor, center)` taken at the start of each frame.
        let before = editor.last_mouse_mol;
        let zoom_before = editor.zoom;

        for (i, dy) in [120.0_f32, -40.0].into_iter().enumerate() {
            run_frame(
                &ctx,
                screen_rect,
                &mut editor,
                vec![egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: egui::vec2(0.0, dy),
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Unknown,
                    modifiers: Default::default(),
                }],
            );
            // egui spreads one wheel event over several frames; let it play out.
            for _ in 0..30 {
                run_frame(&ctx, screen_rect, &mut editor, vec![]);
            }
            // One more frame so `last_mouse_mol` is re-sampled under the final camera.
            run_frame(&ctx, screen_rect, &mut editor, vec![egui::Event::PointerMoved(cursor)]);
            let after = editor.last_mouse_mol;
            assert!(
                (after[0] - before[0]).abs() <= 1e-3 && (after[1] - before[1]).abs() <= 1e-3,
                "scroll #{i}: the molecule point under the cursor moved from {before:?} to {after:?}"
            );
        }
        assert!(
            (editor.zoom - zoom_before).abs() > 1e-3,
            "the scroll must actually have zoomed (zoom stayed {})",
            editor.zoom
        );
    }

    /// One scroll gesture from `source` with the pointer on the canvas, played out. Returns how
    /// far it panned and by what factor it zoomed.
    fn scrolled(
        source: egui::MouseWheelSource,
        unit: egui::MouseWheelUnit,
        steps: &[egui::Vec2],
        modifiers: egui::Modifiers,
    ) -> (egui::Vec2, f32) {
        let ctx = egui::Context::default();
        let mut editor = ChemStructEditor { zoom: 1.3, pan: egui::vec2(25.0, -15.0), ..Default::default() };
        let screen_rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 480.0));
        for _ in 0..2 {
            let over = egui::Event::PointerMoved(egui::pos2(500.0, 120.0));
            run_frame(&ctx, screen_rect, &mut editor, vec![over]);
        }
        let (zoom, pan) = (editor.zoom, editor.pan);
        let event = |phase, delta| egui::Event::MouseWheel { unit, delta, phase, source, modifiers };
        // As the backend reports them: a wheel has no start and end.
        let phases = source != egui::MouseWheelSource::Wheel;
        if phases {
            run_frame(&ctx, screen_rect, &mut editor, vec![event(egui::TouchPhase::Start, egui::Vec2::ZERO)]);
        }
        for &delta in steps {
            run_frame(&ctx, screen_rect, &mut editor, vec![event(egui::TouchPhase::Move, delta)]);
        }
        if phases {
            run_frame(&ctx, screen_rect, &mut editor, vec![event(egui::TouchPhase::End, egui::Vec2::ZERO)]);
        }
        for _ in 0..60 {
            run_frame(&ctx, screen_rect, &mut editor, vec![]);
        }
        (editor.pan - pan, editor.zoom / zoom)
    }

    #[test]
    fn two_fingers_on_a_trackpad_pan_by_what_they_move() {
        use egui::{Modifiers, MouseWheelSource, MouseWheelUnit, vec2};
        for source in [MouseWheelSource::Trackpad, MouseWheelSource::Momentum] {
            for step in [vec2(12.0, 0.0), vec2(0.0, -7.0), vec2(-30.0, 20.0)] {
                let (pan, zoom) = scrolled(source, MouseWheelUnit::Point, &[step; 3], Modifiers::NONE);
                assert!((pan - step * 3.0).length() < 1e-3, "{source:?} {step:?}: panned {pan:?}");
                assert_eq!(zoom, 1.0, "{source:?} {step:?}");
            }
        }
        // With Ctrl (Cmd on macOS) they zoom instead.
        let ctrl = Modifiers::COMMAND | Modifiers::CTRL;
        let (_, zoom) = scrolled(MouseWheelSource::Trackpad, MouseWheelUnit::Point, &[vec2(0.0, 20.0); 3], ctrl);
        assert!(zoom > 1.01, "zoomed by {zoom}");
    }

    #[test]
    fn a_mouse_wheel_zooms_and_with_shift_pans_sideways() {
        use egui::{Modifiers, MouseWheelSource, MouseWheelUnit, vec2};
        let notch = [vec2(0.0, 1.0)];
        let (_, zoom) = scrolled(MouseWheelSource::Wheel, MouseWheelUnit::Line, &notch, Modifiers::NONE);
        assert!(zoom > 1.01, "zoomed by {zoom}");
        let (pan, zoom) = scrolled(MouseWheelSource::Wheel, MouseWheelUnit::Line, &notch, Modifiers::SHIFT);
        assert!(pan.x > 1.0 && pan.y == 0.0, "panned {pan:?}");
        assert_eq!(zoom, 1.0);
    }

    #[test]
    fn pinch_zoom_keeps_the_point_under_the_cursor_fixed_and_is_clamped() {
        let ctx = egui::Context::default();
        let mut editor = ChemStructEditor { zoom: 1.3, pan: egui::vec2(25.0, -15.0), ..Default::default() };
        let screen_rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 480.0));
        let cursor = egui::pos2(500.0, 120.0);
        for _ in 0..2 {
            run_frame(&ctx, screen_rect, &mut editor, vec![egui::Event::PointerMoved(cursor)]);
        }
        assert!(editor.pointer_active, "the cursor must be over the canvas");
        let before = editor.last_mouse_mol;

        for (factor, zoom) in [(1.5_f32, 1.3_f32 * 1.5), (0.5, 1.3 * 1.5 * 0.5)] {
            run_frame(&ctx, screen_rect, &mut editor, vec![egui::Event::Zoom(factor)]);
            assert!((editor.zoom - zoom).abs() <= 1e-5, "pinch {factor}: zoom {}", editor.zoom);
            run_frame(&ctx, screen_rect, &mut editor, vec![egui::Event::PointerMoved(cursor)]);
            let after = editor.last_mouse_mol;
            assert!(
                (after[0] - before[0]).abs() <= 1e-3 && (after[1] - before[1]).abs() <= 1e-3,
                "pinch {factor}: the molecule point under the cursor moved from {before:?} to {after:?}"
            );
        }
        for (factor, bound) in [(1.0e4_f32, 20.0_f32), (1.0e-4, 0.1)] {
            run_frame(&ctx, screen_rect, &mut editor, vec![egui::Event::Zoom(factor)]);
            assert_eq!(editor.zoom, bound, "pinch {factor} should end at the clamp bound");
        }
    }

    #[test]
    fn select_drag_moves_the_atom_by_the_pointer_delta_in_molecule_units() {
        let ctx = egui::Context::default();
        let mut editor =
            ChemStructEditor { tool: Tool::Select, zoom: 1.7, pan: egui::vec2(-20.0, 30.0), ..Default::default() };
        let id = editor.molecule.add_atom("C".to_string(), [0.5, -0.25], 0);
        let screen_rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 480.0));
        let center = screen_rect.center();
        let p0 = editor.mol_to_screen([0.5, -0.25], center);

        run_frame(&ctx, screen_rect, &mut editor, vec![egui::Event::PointerMoved(p0)]);
        run_frame(
            &ctx,
            screen_rect,
            &mut editor,
            vec![egui::Event::PointerButton {
                pos: p0,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: Default::default(),
            }],
        );
        // The first 5 px step stays under egui's drag threshold, so it is not a drag yet and
        // does not move the atom; the drag (and the atom) follows from the next step on.
        let step = egui::vec2(4.0, -3.0);
        let mut p = p0 + step;
        run_frame(&ctx, screen_rect, &mut editor, vec![egui::Event::PointerMoved(p)]);
        let drag_from = p;
        for _ in 0..5 {
            p += step;
            run_frame(&ctx, screen_rect, &mut editor, vec![egui::Event::PointerMoved(p)]);
        }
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
        let moved = p - drag_from;
        let s = 1.7 * SCALE_FACTOR;
        let pos = editor.molecule.atom_by_id(id).unwrap().pos;
        assert!(
            (pos[0] - (0.5 + moved.x / s)).abs() <= 1e-4 && (pos[1] - (-0.25 + moved.y / s)).abs() <= 1e-4,
            "atom ended at {pos:?} after a {moved:?} drag"
        );
    }

    #[test]
    fn scroll_up_zooms_in_and_zoom_is_clamped_to_0_1_through_20() {
        let ctx = egui::Context::default();
        let screen_rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 480.0));
        let cursor = egui::pos2(320.0, 240.0);
        for (dy, bound) in [(1.0e5_f32, 20.0_f32), (-1.0e5, 0.1)] {
            let mut editor = ChemStructEditor::default();
            run_frame(&ctx, screen_rect, &mut editor, vec![egui::Event::PointerMoved(cursor)]);
            run_frame(
                &ctx,
                screen_rect,
                &mut editor,
                vec![egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: egui::vec2(0.0, dy),
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Unknown,
                    modifiers: Default::default(),
                }],
            );
            for _ in 0..60 {
                run_frame(&ctx, screen_rect, &mut editor, vec![]);
            }
            assert_eq!(editor.zoom, bound, "scroll delta {dy} should end at the clamp bound");
        }
    }

    #[test]
    fn middle_drag_pans_by_the_pointer_delta_in_the_bond_tool() {
        let editor = ChemStructEditor::default();
        assert_eq!(editor.tool, Tool::Bond);
        assert_middle_drag_pans(editor);
    }

    #[test]
    fn middle_drag_pans_by_the_pointer_delta_in_the_select_tool() {
        assert_middle_drag_pans(ChemStructEditor { tool: Tool::Select, ..Default::default() });
    }

    #[test]
    fn middle_drag_pans_by_the_pointer_delta_in_the_eraser_tool() {
        assert_middle_drag_pans(ChemStructEditor { tool: Tool::Eraser, ..Default::default() });
    }

    /// A focused field of the host's does not stop the pointer: the camera still pans (only
    /// the keys stay with the field).
    #[test]
    fn middle_drag_pans_while_a_host_field_has_focus() {
        for tool in [Tool::Bond, Tool::Select, Tool::Eraser] {
            let ctx = egui::Context::default();
            let mut editor = ChemStructEditor { tool: tool.clone(), ..Default::default() };
            let screen_rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 480.0));
            let field = egui::Id::unique("some_text_field");
            let p0 = egui::pos2(300.0, 200.0);
            let p1 = egui::pos2(340.0, 170.0);
            let frame = |editor: &mut ChemStructEditor, events: Vec<egui::Event>| {
                let raw =
                    egui::RawInput { screen_rect: Some(screen_rect), events, focused: true, ..Default::default() };
                let _ = crate::testkit::run_ui(&ctx, raw, |ui| {
                    ui.memory_mut(|m| m.request_focus(field));
                    editor.ui(ui);
                });
            };
            frame(&mut editor, vec![egui::Event::PointerMoved(p0)]);
            frame(
                &mut editor,
                vec![egui::Event::PointerButton {
                    pos: p0,
                    button: egui::PointerButton::Middle,
                    pressed: true,
                    modifiers: Default::default(),
                }],
            );
            let pan_start = editor.pan;
            frame(&mut editor, vec![egui::Event::PointerMoved(p1)]);
            assert_ne!(editor.pan, pan_start, "{tool:?}: the middle drag pans");
        }
    }

    fn assert_middle_drag_pans(mut editor: ChemStructEditor) {
        let ctx = egui::Context::default();
        let tool = editor.tool.clone();
        let screen_rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 480.0));
        let p0 = egui::pos2(300.0, 200.0);
        let p1 = egui::pos2(340.0, 170.0);
        let p2 = egui::pos2(360.0, 230.0);

        run_frame(&ctx, screen_rect, &mut editor, vec![egui::Event::PointerMoved(p0)]);
        run_frame(
            &ctx,
            screen_rect,
            &mut editor,
            vec![egui::Event::PointerButton {
                pos: p0,
                button: egui::PointerButton::Middle,
                pressed: true,
                modifiers: Default::default(),
            }],
        );
        let pan_start = editor.pan;
        run_frame(&ctx, screen_rect, &mut editor, vec![egui::Event::PointerMoved(p1)]);
        assert_eq!(editor.pan, pan_start + (p1 - p0), "{tool:?}: pan follows the middle-drag delta");
        run_frame(&ctx, screen_rect, &mut editor, vec![egui::Event::PointerMoved(p2)]);
        assert_eq!(editor.pan, pan_start + (p2 - p0), "{tool:?}: pan accumulates over the drag");
        run_frame(
            &ctx,
            screen_rect,
            &mut editor,
            vec![egui::Event::PointerButton {
                pos: p2,
                button: egui::PointerButton::Middle,
                pressed: false,
                modifiers: Default::default(),
            }],
        );
        let pan_end = editor.pan;
        run_frame(&ctx, screen_rect, &mut editor, vec![egui::Event::PointerMoved(p0)]);
        assert_eq!(editor.pan, pan_end, "{tool:?}: moving after the release does not pan");
    }

    /// Middle-drag along `path` (press at the first point, release at the last), calling
    /// `during` after every frame the button is held. Returns whether any frame's `ui()`
    /// reported a modification.
    fn middle_drag_along(
        editor: &mut ChemStructEditor,
        path: &[egui::Pos2],
        mut during: impl FnMut(&ChemStructEditor),
    ) -> bool {
        let ctx = egui::Context::default();
        let screen_rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 480.0));
        let frame = |editor: &mut ChemStructEditor, events: Vec<egui::Event>| {
            let raw = egui::RawInput { screen_rect: Some(screen_rect), events, focused: true, ..Default::default() };
            let mut modified = false;
            let _ = crate::testkit::run_ui(&ctx, raw, |ui| modified = editor.ui(ui));
            modified
        };
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Middle,
            pressed,
            modifiers: Default::default(),
        };
        let (first, last) = (path[0], path[path.len() - 1]);
        let mut modified = frame(editor, vec![egui::Event::PointerMoved(first)]);
        modified |= frame(editor, vec![button(first, true)]);
        during(editor);
        for &p in &path[1..] {
            modified |= frame(editor, vec![egui::Event::PointerMoved(p)]);
            during(editor);
        }
        modified |= frame(editor, vec![button(last, false)]);
        modified
    }

    /// The canvas center of the 640x480 test screen, where mol (0, 0) sits at the default view.
    const MID: egui::Pos2 = egui::pos2(320.0, 240.0);

    #[test]
    fn select_middle_drag_from_an_atom_only_pans() {
        let mut editor = ChemStructEditor { tool: Tool::Select, ..Default::default() };
        let atom = editor.molecule.add_atom("C".to_string(), [0.0, 0.0], 0);
        let undo_len = editor.undo_stack.len();
        let pan_start = editor.pan;

        // Small first steps so the drag starts while the pointer is still over the atom (the
        // Select tool picks the dragged atom from the hover at drag start).
        let path = [
            MID,
            MID + egui::vec2(4.0, 2.0),
            MID + egui::vec2(8.0, 4.0),
            MID + egui::vec2(60.0, 30.0),
            MID + egui::vec2(100.0, 50.0),
        ];
        let modified = middle_drag_along(&mut editor, &path, |_| {});

        assert_ne!(editor.pan, pan_start, "the middle drag pans");
        assert_eq!(editor.molecule.atom_by_id(atom).unwrap().pos, [0.0, 0.0], "atom not moved");
        assert!(editor.selected_atoms.is_empty(), "selection unchanged");
        assert_eq!(editor.undo_stack.len(), undo_len, "no undo snapshot");
        assert!(!modified, "ui() reports no modification");
    }

    #[test]
    fn select_middle_drag_around_an_atom_does_not_lasso() {
        let mut editor = ChemStructEditor { tool: Tool::Select, ..Default::default() };
        editor.molecule.add_atom("C".to_string(), [0.0, 0.0], 0);
        let pan_start = editor.pan;

        // Starts in empty space and circles the atom at MID.
        let path = [
            MID + egui::vec2(-150.0, 0.0),
            MID + egui::vec2(0.0, -150.0),
            MID + egui::vec2(150.0, 0.0),
            MID + egui::vec2(0.0, 150.0),
            MID + egui::vec2(-150.0, 0.0),
        ];
        // The path is closed, so the pan ends where it began; check it moved along the way.
        let mut panned = false;
        middle_drag_along(&mut editor, &path, |e| {
            assert!(e.lasso_path().is_empty(), "no lasso path during a middle drag");
            panned |= e.pan != pan_start;
        });

        assert!(panned, "the middle drag pans");
        assert!(editor.selected_atoms.is_empty(), "nothing lasso-selected");
    }

    /// Escape aborts an egui drag while the primary button is still held; the tool must still
    /// see that as the end of its primary drag and tear the lasso down.
    #[test]
    fn select_primary_lasso_aborted_by_escape_is_torn_down() {
        let ctx = egui::Context::default();
        let mut editor = ChemStructEditor { tool: Tool::Select, ..Default::default() };
        let screen_rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 480.0));
        let p0 = MID + egui::vec2(-150.0, 0.0);
        run_frame(&ctx, screen_rect, &mut editor, vec![egui::Event::PointerMoved(p0)]);
        run_frame(
            &ctx,
            screen_rect,
            &mut editor,
            vec![egui::Event::PointerButton {
                pos: p0,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: Default::default(),
            }],
        );
        for p in [p0 + egui::vec2(40.0, -40.0), p0 + egui::vec2(80.0, -60.0)] {
            run_frame(&ctx, screen_rect, &mut editor, vec![egui::Event::PointerMoved(p)]);
        }
        assert!(!editor.lasso_path().is_empty(), "the primary drag draws a lasso");

        let (events, modifiers) = crate::testkit::chord("Escape");
        crate::testkit::run_frame_with_modifiers(&ctx, screen_rect, &mut editor, events, modifiers);
        assert!(editor.lasso_path().is_empty(), "the aborted lasso is cleared");
        assert!(editor.gesture().is_none(), "the aborted lasso is torn down");
    }

    #[test]
    fn bond_middle_drag_from_an_atom_does_not_draw_a_bond() {
        let mut editor = ChemStructEditor::default();
        assert_eq!(editor.tool, Tool::Bond);
        editor.molecule.add_atom("C".to_string(), [0.0, 0.0], 0);
        let undo_len = editor.undo_stack.len();

        let path = [MID, MID + egui::vec2(80.0, 40.0), MID + egui::vec2(150.0, 90.0)];
        middle_drag_along(&mut editor, &path, |e| {
            assert!(e.bond_preview().is_none(), "no bond preview during a middle drag");
        });

        assert_eq!(editor.molecule.atoms.len(), 1, "no atom added");
        assert!(editor.molecule.bonds.is_empty(), "no bond added");
        assert_eq!(editor.undo_stack.len(), undo_len, "no undo snapshot");
    }
}

/// `fit_view` frames the drawing the editor then actually paints.
#[cfg(test)]
mod fit_tests {
    use super::*;

    /// A drawing far from the origin whose extremes are labels: H2N on the left, CO2Et on the
    /// right, 45 units apart.
    fn labeled_editor() -> ChemStructEditor {
        let mut editor = ChemStructEditor::default();
        let m = &mut editor.molecule;
        for [(e1, p1), (e2, p2)] in
            [[("N", [-20.0, 3.0]), ("C", [-18.5, 3.0])], [("CO2Et", [25.0, 4.0]), ("C", [23.5, 4.0])]]
        {
            let a = m.add_atom(e1.to_string(), p1, 0);
            let b = m.add_atom(e2.to_string(), p2, 0);
            m.add_bond(a, b, BondOrder::Single);
        }
        editor
    }

    /// Run one frame; returns the canvas rect the editor drew into.
    fn frame(ctx: &egui::Context, editor: &mut ChemStructEditor) -> egui::Rect {
        let screen = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(640.0, 480.0));
        let raw = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
        let mut canvas = egui::Rect::NOTHING;
        let _ = crate::testkit::run_ui(ctx, raw, |ui| {
            canvas = ui.available_rect_before_wrap();
            editor.ui(ui);
        });
        canvas
    }

    /// Every atom and every label rect painted in the last frame lies inside the margin, and
    /// the drawing's bounding rect is centered on the canvas.
    fn assert_framed(editor: &ChemStructEditor, canvas: egui::Rect) {
        let avail = canvas.shrink(FitOptions::default().margin).expand(0.01);
        let center = canvas.center();
        let mut bounds = egui::Rect::NOTHING;
        for a in &editor.molecule.atoms {
            let p = editor.mol_to_screen(a.pos, center);
            assert!(avail.contains(p), "atom {p:?} outside {avail:?}");
            bounds.extend_with(p);
        }
        assert_eq!(editor.label_rects().len(), 2, "both labels painted");
        for r in editor.label_rects().values() {
            assert!(avail.contains_rect(*r), "label {r:?} outside {avail:?}");
            bounds = bounds.union(*r);
        }
        let off = bounds.center() - center;
        assert!(off.x.abs() <= 1.0 && off.y.abs() <= 1.0, "drawing center off by {off:?}");
    }

    #[test]
    fn fit_view_frames_the_painted_drawing() {
        let ctx = egui::Context::default();
        let mut editor = labeled_editor();
        let canvas = frame(&ctx, &mut editor);
        editor.fit_view(&ctx, canvas);
        assert!(editor.zoom < 1.0, "45 units do not fit 600 px at zoom 1");
        assert_eq!(frame(&ctx, &mut editor), canvas);
        assert_framed(&editor, canvas);

        let (zoom, pan) = (editor.zoom, editor.pan);
        editor.fit_view_with(&ctx, canvas, FitOptions { keep_zoom: true, ..Default::default() });
        assert_eq!(editor.zoom, zoom, "keep_zoom keeps the zoom");
        assert!((editor.pan - pan).length() < 1e-3, "an already fitted view stays put");

        let mut empty = ChemStructEditor { zoom: 2.0, pan: egui::vec2(5.0, 6.0), ..Default::default() };
        empty.fit_view(&ctx, canvas);
        assert_eq!((empty.zoom, empty.pan), (2.0, egui::vec2(5.0, 6.0)), "nothing to fit");
    }

    #[test]
    fn request_fit_applies_on_the_next_frame_with_its_canvas_once() {
        // A fresh context: no frame has run, so `fit_view` could not lay labels out yet.
        let ctx = egui::Context::default();
        let mut editor = labeled_editor();
        editor.request_fit();
        assert_eq!((editor.zoom, editor.pan), (1.0, egui::Vec2::ZERO), "nothing until ui()");
        let canvas = frame(&ctx, &mut editor);
        assert_framed(&editor, canvas);

        // The request is used up: a later pan stays.
        editor.pan += egui::vec2(40.0, -25.0);
        let pan = editor.pan;
        frame(&ctx, &mut editor);
        assert_eq!(editor.pan, pan);
    }

    /// Run one frame delivering the chord `spec`; with `text_field`, a host text field that
    /// holds keyboard focus is shown above the editor. Returns the editor's canvas rect.
    fn chord_frame(
        ctx: &egui::Context,
        editor: &mut ChemStructEditor,
        spec: &str,
        mut text_field: Option<&mut String>,
    ) -> egui::Rect {
        let screen = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(640.0, 480.0));
        let (events, modifiers) = crate::testkit::chord(spec);
        let events = std::iter::once(egui::Event::ModifiersChanged(modifiers)).chain(events).collect();
        let raw = egui::RawInput { screen_rect: Some(screen), events, focused: true, ..Default::default() };
        let mut canvas = egui::Rect::NOTHING;
        let _ = crate::testkit::run_ui(ctx, raw, |ui| {
            if let Some(text) = text_field.as_deref_mut() {
                ui.add(egui::TextEdit::singleline(text)).request_focus();
            }
            canvas = ui.available_rect_before_wrap();
            editor.ui(ui);
        });
        canvas
    }

    #[test]
    fn ctrl_0_fits_the_view_in_the_same_frame_in_every_tool() {
        // A hotspot gives the plain `0` shortcut (extend by one carbon) a target, so a Ctrl+0
        // that leaked into the drawing shortcuts would add an atom.
        let with_hotspot = |tool: Tool| {
            let mut editor = ChemStructEditor { tool, ..labeled_editor() };
            editor.hotspot_atom = Some(editor.molecule.atoms[1].id);
            editor
        };

        // Control: with that hotspot, plain `0` does draw in the Bond tool.
        let mut plain = with_hotspot(Tool::Bond);
        let atoms = plain.molecule.atoms.len();
        chord_frame(&egui::Context::default(), &mut plain, "0", None);
        assert!(plain.molecule.atoms.len() > atoms, "plain `0` extends the hotspot");

        for tool in [Tool::Bond, Tool::Select, Tool::Eraser] {
            let ctx = egui::Context::default();
            let mut editor = with_hotspot(tool.clone());
            let atoms = editor.molecule.atoms.len();
            let undo_len = editor.undo_stack.len();
            let canvas = chord_frame(&ctx, &mut editor, "Ctrl+0", None);
            assert!(editor.zoom < 1.0, "{tool:?}: Ctrl+0 zooms out to fit");
            assert_framed(&editor, canvas);
            // Ctrl+0 only moves the view: it does not also run the plain `0` shortcut.
            assert_eq!(editor.molecule.atoms.len(), atoms, "{tool:?}: nothing drawn");
            assert_eq!(editor.undo_stack.len(), undo_len, "{tool:?}: no undo snapshot");
        }
    }

    #[test]
    fn ctrl_0_does_nothing_while_a_host_text_field_has_focus() {
        let ctx = egui::Context::default();
        let mut editor = labeled_editor();
        let mut text = String::new();
        // First frame: the field takes focus.
        chord_frame(&ctx, &mut editor, "Escape", Some(&mut text));
        assert!(ctx.egui_wants_keyboard_input());
        chord_frame(&ctx, &mut editor, "Ctrl+0", Some(&mut text));
        assert_eq!((editor.zoom, editor.pan), (1.0, egui::Vec2::ZERO), "view unchanged");
    }

    #[test]
    fn ctrl_0_does_nothing_while_the_label_editor_is_open() {
        let ctx = egui::Context::default();
        let mut editor = labeled_editor();
        let id = editor.molecule.atoms[1].id;
        editor.label_edit = Some((id, "C".to_string()));
        // On its first frame the label box is not focused yet; Ctrl+0 is still text input.
        chord_frame(&ctx, &mut editor, "Ctrl+0", None);
        assert_eq!((editor.zoom, editor.pan), (1.0, egui::Vec2::ZERO), "view unchanged");
        chord_frame(&ctx, &mut editor, "Ctrl+0", None);
        assert_eq!((editor.zoom, editor.pan), (1.0, egui::Vec2::ZERO), "view unchanged");
        assert!(editor.label_edit.is_some(), "the label editor stays open");
    }
}
