//! Free-form objects on the page beside the structures: reaction arrows, text (reaction
//! conditions, captions) and reaction (stoichiometry) tables.
//!
//! They live in [`Molecule::objects`](super::Molecule::objects), so undo snapshots, dirty
//! checks, JSON saving and the shared scene cover them without a second code path.
//!
//! Coordinates are molecule units (a bond is 1.5, y grows downward), the same as atoms.

use serde::{Deserialize, Serialize};

use super::bracket::Bracket;
use super::cdx_shape::object::PageShape;
use super::curly::{CurlyArrow, CurlyEnd};
use crate::reaction::conditions::Amounts;
use crate::widget::rich_text::{RichText, has_labels};
use crate::widget::text_format::markup_of;

/// What an arrow means, which decides how it is drawn and written to ChemDraw.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum ArrowKind {
    /// A plain reaction arrow: one shaft, a full head at the head end.
    #[default]
    Reaction,
    /// An equilibrium arrow: two parallel shafts pointing opposite ways, each with a half
    /// head on its outer side (ChemDraw's "HalfLeft" head and tail).
    Equilibrium,
}

/// How an arrow's shaft is drawn (ChemDraw's `LineType`): plainly by default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct ArrowLine {
    #[serde(default)]
    pub dashed: bool,
    #[serde(default)]
    pub bold: bool,
}

impl ArrowLine {
    /// Whether it is plain.
    pub fn is_plain(&self) -> bool {
        *self == Self::default()
    }

    /// By ChemDraw's kCDXLineType bits.
    pub(crate) fn of_bits(bits: i32) -> Self {
        Self { dashed: bits & 1 != 0, bold: bits & 2 != 0 }
    }

    /// Its kCDXLineType bits.
    pub(crate) fn bits(self) -> i32 {
        i32::from(self.dashed) | i32::from(self.bold) << 1
    }
}

/// Which point of a text's first line [`PageText::pos`] is: ChemDraw's text justification.
/// An unknown saved alignment (from a newer version) reads as `Left`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum TextAlign {
    /// `pos` is the middle of the baseline; every line is centred on it.
    Center = 1,
    /// `pos` is the right end of the baseline.
    Right = 2,
    // Last, as `#[serde(other)]` requires; explicit discriminants keep `Left` at 0.
    /// `pos` is the left end of the baseline (ChemDraw's default for typed text).
    #[default]
    #[serde(other)]
    Left = 0,
}

/// A straight arrow from `tail` to `head`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PageArrow {
    pub id: u32,
    pub tail: [f32; 2],
    pub head: [f32; 2],
    pub kind: ArrowKind,
    /// The id of the ChemDraw object this arrow was read from (the `arrow` object, or a legacy
    /// line `graphic`), so saving back rewrites it instead of adding a second arrow. `None` for
    /// an arrow drawn here.
    #[serde(default)]
    pub source: Option<u32>,
    #[serde(default, skip_serializing_if = "ArrowLine::is_plain")]
    pub line: ArrowLine,
}

/// A block of text: one line per `\n`, each line in the rich-text markup the atom labels use
/// (`CO_2Et`, `^{13}C`, `**bold**`, `//italic//`; see [`RichText::parse`]).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PageText {
    pub id: u32,
    /// The anchor on the first line's baseline; which point it is depends on [`align`](Self::align).
    pub pos: [f32; 2],
    /// Markup, lines separated by `\n`.
    pub text: String,
    #[serde(default)]
    pub align: TextAlign,
    /// The id of the ChemDraw text object this was read from; see [`PageArrow::source`].
    #[serde(default)]
    pub source: Option<u32>,
    /// The colour of the whole text (straight RGBA); `None` draws it in the style's colour. The
    /// markup has no per-run colour.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<[u8; 4]>,
}

impl PageText {
    /// Each line of the text as rich text, in order (an empty text has one empty line). As it is drawn: what
    /// is marked as a label is not told ([`rich`](Self::rich)).
    pub fn lines(&self) -> Vec<RichText> {
        self.text.split('\n').map(|line| RichText::parse_marked(line).unmarked()).collect()
    }

    /// The whole text with its line breaks, and with what is marked as a label.
    pub fn rich(&self) -> RichText {
        let mut rich = RichText::new();
        for (k, line) in self.text.split('\n').enumerate() {
            if k > 0 {
                rich = rich.text("\n");
            }
            rich = RichText::parse_marked(line).spans.into_iter().fold(rich, |rich, s| rich.span(s.text, s.style));
        }
        rich
    }

    /// Have each of the characters `labels` (in order) be the label of that name.
    pub(crate) fn relabel(&mut self, labels: &[(std::ops::Range<usize>, String)]) {
        let labels: Vec<_> = labels.iter().map(|(range, name)| (range.clone(), Some(name.clone()))).collect();
        self.text = markup_of(&self.rich().with_labels(&labels));
    }

    /// Have the labels of the text that `keep` does not take be ordinary text.
    pub(crate) fn unlabel(&mut self, keep: impl Fn(&str) -> bool) {
        let gone: Vec<_> =
            self.labels().into_iter().filter(|(_, name)| !keep(name)).map(|(range, _)| (range, None)).collect();
        if !gone.is_empty() {
            self.text = markup_of(&self.rich().with_labels(&gone));
        }
    }

    /// The runs of the text that are marked as labels: where each is in the characters of
    /// [`rich`](Self::rich), and the name it says.
    pub fn labels(&self) -> Vec<(std::ops::Range<usize>, String)> {
        if has_labels(&self.text) { self.rich().labels() } else { Vec::new() }
    }

    /// True when there is nothing to draw: every line is blank.
    pub fn is_blank(&self) -> bool {
        self.text.trim().is_empty()
    }
}

/// What the user entered for one column of a [`ReactionTable`]: a reactant's or a product's
/// quantities. Everything else the column shows (formula, MW, moles, masses, yield) is
/// computed from these and from the structure the column stands for.
///
/// Units are the ones [`reaction`](crate::reaction) works in: grams, millilitres, mol/L, g/mL
/// and percent (0–100). A reactant uses `limiting` … `volume`; a product `equivalents`,
/// `percent_completion`, `measured_mass` and `purity`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct TableEntry {
    /// An atom of the structure this column stands for, so the entries stay with that
    /// structure when others are added, removed or moved. `None` for a column read from a
    /// file before it was matched to a structure: it takes the first structure no other entry
    /// claims.
    pub atom: Option<u32>,
    pub limiting: bool,
    pub equivalents: Option<f64>,
    pub sample_mass: Option<f64>,
    pub percent_weight: Option<f64>,
    pub molarity: Option<f64>,
    pub density: Option<f64>,
    pub volume: Option<f64>,
    pub percent_completion: Option<f64>,
    pub measured_mass: Option<f64>,
    pub purity: Option<f64>,
    /// The ChemDraw fragment this column referred to (`ComponentReferenceID`), when read from
    /// a file. Reading resolves it to [`atom`](Self::atom).
    pub fragment: Option<u32>,
    /// The formula the file showed for this column, when read from one: saving compares it
    /// with the structure's current formula to tell whether ChemDraw's table is still right.
    pub formula: Option<String>,
}

impl TableEntry {
    /// Whether the two entries hold the same quantities (ignoring which structure they are
    /// attached to and what a file said about them).
    pub fn same_quantities(&self, other: &TableEntry) -> bool {
        let strip = |e: &TableEntry| TableEntry { atom: None, fragment: None, formula: None, ..e.clone() };
        strip(self) == strip(other)
    }
}

/// What the user entered for a substance written over or under the arrow, as [`TableEntry`] is for a
/// structure.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct WrittenEntry {
    /// The substance's name as it was written: what the values stay with when the text is written
    /// differently ([`identity`](crate::reaction::conditions::identity)).
    pub name: String,
    /// The typed values; what the text says itself is read from it each time.
    pub entry: TableEntry,
    /// What the text said of it then: which of two of the same name this one is.
    #[serde(skip_serializing_if = "is_blank")]
    pub said: Amounts,
    /// The key of the compound of the drawing that it is ([`Compound::key`](super::Compound::key)): the values
    /// are that one's then, whatever it is called.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub compound: Option<String>,
}

fn is_blank(said: &Amounts) -> bool {
    *said == Amounts::default()
}

/// A stoichiometry table (ChemDraw's "Reaction Analysis" grid) for the reaction of one arrow:
/// a *Reactants* and a *Products* block, one column per structure, and one per substance written over
/// or under the arrow. The columns are worked out from the drawing every time
/// ([`Molecule::reaction_table_columns`](super::Molecule::reaction_table_columns)); only the
/// entered quantities are stored.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReactionTable {
    pub id: u32,
    /// The table's top-left corner (where ChemDraw places the grid), in molecule units.
    pub pos: [f32; 2],
    /// The arrow ([`PageArrow::id`]) whose reaction the table describes. `None`, or an arrow
    /// that is gone, means the reaction arrow nearest to the table, but for
    /// [`ARROW_GONE`](Self::ARROW_GONE).
    #[serde(default)]
    pub arrow: Option<u32>,
    #[serde(default)]
    pub reactants: Vec<TableEntry>,
    #[serde(default)]
    pub products: Vec<TableEntry>,
    /// The entries of the substances the texts over and under the arrow name, which are columns after
    /// the reactants'. `None` for a table made before there were such columns: it has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub written: Option<Vec<WrittenEntry>>,
    /// The id of the ChemDraw stoichiometry grid this was read from; see [`PageArrow::source`].
    #[serde(default)]
    pub source: Option<u32>,
}

impl ReactionTable {
    /// The [`arrow`](Self::arrow) of a table read from a file that says it had one, and which of those in the
    /// file that is cannot be told: another program deleted it, say. The table is given to no other then. Its
    /// columns are the ones it has entries for. No object has this id.
    pub const ARROW_GONE: u32 = 0;
}

/// One free-form object on the page.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum PageObject {
    Arrow(PageArrow),
    Text(PageText),
    Table(ReactionTable),
    /// Polymer / repeating-unit brackets around some atoms ([`super::bracket`]). They have no
    /// position of their own: they stand where their atoms are.
    Bracket(Bracket),
    /// An electron-pushing arrow of a mechanism ([`super::curly`]). It stands where the atoms
    /// and bonds its ends name are; only its free ends have positions of their own.
    Curly(CurlyArrow),
    /// Anything else that is drawn on the page: arrows of other kinds, symbols, rectangles,
    /// orbitals, TLC plates, … ([`PageShape`]). In a saved [`Molecule`](super::Molecule) they are
    /// beside the objects, for the versions that do not know them.
    Shape(PageShape),
}

impl PageObject {
    pub fn id(&self) -> u32 {
        match self {
            PageObject::Arrow(a) => a.id,
            PageObject::Text(t) => t.id,
            PageObject::Table(t) => t.id,
            PageObject::Bracket(b) => b.id,
            PageObject::Curly(c) => c.id,
            PageObject::Shape(s) => s.id,
        }
    }

    pub fn set_id(&mut self, id: u32) {
        match self {
            PageObject::Arrow(a) => a.id = id,
            PageObject::Text(t) => t.id = id,
            PageObject::Table(t) => t.id = id,
            PageObject::Bracket(b) => b.id = id,
            PageObject::Curly(c) => c.id = id,
            PageObject::Shape(s) => s.id = id,
        }
    }

    /// The id of the ChemDraw object this was read from, if any.
    pub fn source(&self) -> Option<u32> {
        match self {
            PageObject::Arrow(a) => a.source,
            PageObject::Text(t) => t.source,
            PageObject::Table(t) => t.source,
            PageObject::Bracket(b) => b.source,
            PageObject::Curly(c) => c.source,
            PageObject::Shape(s) => s.source,
        }
    }

    /// Move the whole object by `delta` (molecule units). Brackets go where their atoms go, so
    /// moving them alone does nothing.
    pub fn translate(&mut self, delta: [f32; 2]) {
        let shift = |p: &mut [f32; 2]| {
            p[0] += delta[0];
            p[1] += delta[1];
        };
        match self {
            PageObject::Arrow(a) => {
                shift(&mut a.tail);
                shift(&mut a.head);
            }
            PageObject::Text(t) => shift(&mut t.pos),
            PageObject::Table(t) => shift(&mut t.pos),
            PageObject::Bracket(_) => {}
            PageObject::Curly(c) => c.free_points_mut().into_iter().for_each(shift),
            PageObject::Shape(s) => s.translate(delta),
        }
    }

    /// Rotate the object's reference points by `angle` (radians) about `center`. A text keeps
    /// its orientation, as does a table; only their anchors move.
    pub fn rotate_about(&mut self, center: [f32; 2], angle: f32) {
        let (s, c) = angle.sin_cos();
        let rot = |p: &mut [f32; 2]| {
            let (dx, dy) = (p[0] - center[0], p[1] - center[1]);
            *p = [center[0] + dx * c - dy * s, center[1] + dx * s + dy * c];
        };
        match self {
            PageObject::Arrow(a) => {
                rot(&mut a.tail);
                rot(&mut a.head);
            }
            PageObject::Text(t) => rot(&mut t.pos),
            PageObject::Table(t) => rot(&mut t.pos),
            PageObject::Bracket(_) => {}
            PageObject::Curly(c) => c.free_points_mut().into_iter().for_each(rot),
            PageObject::Shape(s) => s.rotate_about(center, angle),
        }
    }

    /// Mirror the object's reference points in the line through `a` and `b`. As with
    /// [`rotate_about`](Self::rotate_about), texts and tables keep their orientation.
    pub fn reflect_about(&mut self, a: [f32; 2], b: [f32; 2]) {
        let reflect = |p: &mut [f32; 2]| *p = reflect_point(*p, a, b);
        match self {
            PageObject::Arrow(arrow) => {
                reflect(&mut arrow.tail);
                reflect(&mut arrow.head);
            }
            PageObject::Text(t) => reflect(&mut t.pos),
            PageObject::Table(t) => reflect(&mut t.pos),
            PageObject::Bracket(_) => {}
            // A hand-set shape is mirrored; an automatic one is laid out afresh from the
            // mirrored atoms anyway.
            PageObject::Curly(c) => {
                c.free_points_mut().into_iter().for_each(reflect);
                if c.is_shaped() {
                    c.flip();
                }
            }
            PageObject::Shape(s) => s.reflect_about(a, b),
        }
    }

    /// The points that stand for the object in a lasso or a bounding box: an arrow's two ends,
    /// a text's anchor, a table's top-left corner, a curly arrow's free ends. Brackets have none
    /// (their atoms stand for them), nor do the ends of a curly arrow that stand on atoms.
    pub fn key_points(&self) -> Vec<[f32; 2]> {
        match self {
            PageObject::Arrow(a) => vec![a.tail, a.head],
            PageObject::Text(t) => vec![t.pos],
            PageObject::Table(t) => vec![t.pos],
            PageObject::Bracket(_) => Vec::new(),
            PageObject::Curly(c) => [c.from, c.to]
                .into_iter()
                .filter_map(|e| match e {
                    CurlyEnd::Point(p) => Some(p),
                    _ => None,
                })
                .collect(),
            PageObject::Shape(s) => s.key_points(),
        }
    }

    pub fn as_arrow(&self) -> Option<&PageArrow> {
        match self {
            PageObject::Arrow(a) => Some(a),
            _ => None,
        }
    }

    pub fn as_text(&self) -> Option<&PageText> {
        match self {
            PageObject::Text(t) => Some(t),
            _ => None,
        }
    }

    pub fn as_table(&self) -> Option<&ReactionTable> {
        match self {
            PageObject::Table(t) => Some(t),
            _ => None,
        }
    }

    pub fn as_bracket(&self) -> Option<&Bracket> {
        match self {
            PageObject::Bracket(b) => Some(b),
            _ => None,
        }
    }

    pub fn as_shape(&self) -> Option<&PageShape> {
        match self {
            PageObject::Shape(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_curly(&self) -> Option<&CurlyArrow> {
        match self {
            PageObject::Curly(c) => Some(c),
            _ => None,
        }
    }
}

/// The default length of an arrow placed with a click: three bonds.
pub const DEFAULT_ARROW_LENGTH: f32 = 4.5;

/// The mirror image of `p` in the line through `a` and `b`; `p` itself when the two are one
/// point and there is no line.
pub fn reflect_point(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let len2 = dx * dx + dy * dy;
    if len2 <= f32::EPSILON {
        return p;
    }
    // The foot of the perpendicular from `p`, and as far again beyond it.
    let t = ((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / len2;
    let foot = [a[0] + t * dx, a[1] + t * dy];
    [2.0 * foot[0] - p[0], 2.0 * foot[1] - p[1]]
}

/// `head` moved so the direction `tail → head` is a multiple of `step_deg` degrees, keeping
/// its length.
pub fn snap_direction(tail: [f32; 2], head: [f32; 2], step_deg: f32) -> [f32; 2] {
    let (dx, dy) = (head[0] - tail[0], head[1] - tail[1]);
    let len = (dx * dx + dy * dy).sqrt();
    if len < 1e-6 {
        return head;
    }
    let step = step_deg.to_radians();
    let angle = (dy.atan2(dx) / step).round() * step;
    [tail[0] + len * angle.cos(), tail[1] + len * angle.sin()]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An unknown alignment reads as left; known ones round-trip.
    #[test]
    fn an_alignment_this_version_does_not_know_reads_left() {
        assert_eq!(serde_json::from_str::<TextAlign>(r#""Justified""#).unwrap(), TextAlign::Left);
        for align in [TextAlign::Left, TextAlign::Center, TextAlign::Right] {
            let saved = serde_json::to_string(&align).unwrap();
            assert_eq!(serde_json::from_str::<TextAlign>(&saved).unwrap(), align);
        }
    }

    #[test]
    fn snapping_keeps_length_and_rounds_the_angle() {
        let head = snap_direction([0.0, 0.0], [3.0, 0.3], 15.0);
        assert!((head[1]).abs() < 1e-5, "5.7° snaps to 0°: {head:?}");
        assert!((head[0] - (9.0f32 + 0.09).sqrt()).abs() < 1e-5);
        let head = snap_direction([1.0, 1.0], [2.0, 2.1], 15.0);
        let angle = (head[1] - 1.0).atan2(head[0] - 1.0).to_degrees();
        assert!((angle - 45.0).abs() < 1e-3, "{angle}");
    }

    #[test]
    fn text_lines_split_on_newlines() {
        let t = PageText {
            id: 1,
            pos: [0.0, 0.0],
            text: "Pd(PPh_3)_4\nTHF, 60 °C".into(),
            align: TextAlign::Left,
            source: None,
            color: None,
        };
        let lines = t.lines();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].spans.len(), 4, "Pd(PPh, 3, )_, 4");
        assert!(!t.is_blank());
        assert!(PageText { text: " \n ".into(), ..t }.is_blank());
    }

    #[test]
    fn translate_and_rotate_move_the_reference_points() {
        let mut a = PageObject::Arrow(PageArrow {
            id: 1,
            tail: [0.0, 0.0],
            head: [2.0, 0.0],
            kind: ArrowKind::Reaction,
            source: None,
            line: Default::default(),
        });
        a.translate([1.0, 1.0]);
        assert_eq!(a.key_points(), vec![[1.0, 1.0], [3.0, 1.0]]);
        a.rotate_about([1.0, 1.0], std::f32::consts::FRAC_PI_2);
        let head = a.as_arrow().unwrap().head;
        assert!((head[0] - 1.0).abs() < 1e-5 && (head[1] - 3.0).abs() < 1e-5, "{head:?}");
    }
}
