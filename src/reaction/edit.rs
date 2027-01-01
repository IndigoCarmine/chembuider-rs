//! Editing a [`Reaction`] from the UI: addressing the drawn figure, parsing typed
//! quantities, and the [`ReactionEditor`] widget that ties the two together.
//!
//! [`ReactionView`] stays a pure renderer with no editing chrome; everything interactive
//! lives here:
//!
//! * **addressing**: [`CellRef`] names a table cell, [`SchemePart`] a piece of a scheme item.
//!   [`cell_rect`] and [`scheme_item_rect`] turn those into screen rects off a measured
//!   [`FigureLayout`], and [`hit_test`] goes the other way, all without a window.
//! * **what is editable**: [`field_at`] maps a table row to the [`Field`] it edits. Derived
//!   rows are read-only; the table is rebuilt from
//!   [`Analysis::compute`](crate::reaction::Analysis) every frame.
//! * **typed values**: [`parse_value`] reads `1.00g`-style text back into base units; blank
//!   text clears the entry.
//!
//! ```no_run
//! use chembuider_rs::reaction::{ReactionEditor, demo};
//!
//! struct App { editor: ReactionEditor, reaction: chembuider_rs::reaction::Reaction }
//! impl App {
//!     fn ui(&mut self, ui: &mut chembuider_rs::egui::Ui) {
//!         // Click a cell to type into it, click `Limiting?` to move the limiting reagent.
//!         self.editor.show(ui, &mut self.reaction);
//!     }
//! }
//! ```

use egui::{Color32, Pos2, Rect, Sense, Stroke, StrokeKind};

use crate::molecule::Molecule;
use crate::widget::rich_text::RichText;

use super::model::{Analysis, Mass, Reaction};
use super::scheme::{ArrowLabel, PlacedKind, ReactionScheme, SchemeItem, SchemeStructure};
use super::table::BlockKind;
use super::view::{FigureLayout, ReactionView};

// --- Addressing ---

/// One value cell of the stoichiometry table: which block, which species column (0-based —
/// the row-label column is not addressable), which row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CellRef {
    pub block: BlockKind,
    pub column: usize,
    pub row: usize,
}

impl CellRef {
    pub const fn new(block: BlockKind, column: usize, row: usize) -> Self {
        Self { block, column, row }
    }

    /// The input this cell edits, or `None` for a computed (read-only) cell.
    pub fn field(self) -> Option<Field> {
        field_at(self.block, self.row)
    }
}

/// Which part of a scheme item a point fell on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SchemePart {
    /// The drawn structure.
    Structure,
    /// Reagents above an arrow's shaft.
    ArrowAbove,
    /// Conditions below an arrow's shaft.
    ArrowBelow,
    /// A free-standing text item.
    Text,
    /// A `+` separator — selectable (so it can be deleted) but not editable.
    Plus,
    /// The compound label under a structure (`(I)`), or where one would go.
    CompoundLabel,
    /// A row break — selectable (so it can be deleted) but not editable.
    LineBreak,
}

impl SchemePart {
    /// Whether the part carries a [`RichText`] the user can type into.
    pub const fn is_text(self) -> bool {
        matches!(self, Self::ArrowAbove | Self::ArrowBelow | Self::Text | Self::CompoundLabel)
    }
}

/// What a point in the figure lands on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    /// A table cell. Ask [`CellRef::field`] whether it can be typed into.
    Cell(CellRef),
    /// A scheme item, and the part of it under the point.
    Scheme { index: usize, part: SchemePart },
}

/// Half-height of an arrow's two clickable bands, so an *empty* label still has a target.
pub const ARROW_HIT_HALF_HEIGHT: f32 = 11.0;

/// Where a line break's marker sits after the last item of its row, and how wide it is: the
/// break takes no room in the figure, so the editor gives it a target of its own.
pub const LINE_BREAK_GAP: f32 = 6.0;
/// See [`LINE_BREAK_GAP`].
pub const LINE_BREAK_WIDTH: f32 = 14.0;

// --- Editable fields ---

/// An input of the analysis — the cells that can become
/// [`Origin::Entered`](crate::reaction::Origin). Everything else in the table is derived and
/// read-only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    /// `Limiting?` — a toggle rather than a typed value, see [`Analysis::set_limiting`].
    Limiting,
    /// `Equivalents`, in either block.
    Equivalents,
    SampleMass,
    PercentWeight,
    Molarity,
    Density,
    Volume,
    PercentCompletion,
    MeasuredMass,
    Purity,
}

impl Field {
    /// The unit family this field is entered in, for [`parse_value`].
    pub const fn unit(self) -> Unit {
        match self {
            Self::Limiting => Unit::Number,
            Self::Equivalents => Unit::Number,
            Self::SampleMass | Self::MeasuredMass => Unit::Mass,
            Self::PercentWeight | Self::PercentCompletion | Self::Purity => Unit::Percent,
            Self::Molarity => Unit::Molarity,
            Self::Density => Unit::Density,
            Self::Volume => Unit::Volume,
        }
    }

    /// Whether an edit box can be opened on the field (`Limiting?` is a toggle).
    pub const fn is_typed(self) -> bool {
        !matches!(self, Self::Limiting)
    }
}

/// The field a table row edits, by row index within its block; `None` for derived rows.
///
/// The indices follow [`REACTANT_ROWS`](crate::reaction::REACTANT_ROWS) and
/// [`PRODUCT_ROWS`](crate::reaction::PRODUCT_ROWS); `rows_and_fields_agree` pins them.
pub const fn field_at(block: BlockKind, row: usize) -> Option<Field> {
    match block {
        BlockKind::Reactants => match row {
            2 => Some(Field::Limiting),
            3 => Some(Field::Equivalents),
            4 => Some(Field::SampleMass),
            5 => Some(Field::PercentWeight),
            6 => Some(Field::Molarity),
            7 => Some(Field::Density),
            8 => Some(Field::Volume),
            _ => None,
        },
        BlockKind::Products => match row {
            2 => Some(Field::Equivalents),
            3 => Some(Field::PercentCompletion),
            6 => Some(Field::MeasuredMass),
            7 => Some(Field::Purity),
            _ => None,
        },
    }
}

// --- Typed values ---

/// The unit family of a field: which suffixes [`parse_value`] accepts, and the base unit it
/// returns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    /// Grams. `g` (default), `mg`, `kg`, `µg`/`ug`.
    Mass,
    /// Millilitres. `mL` (default), `L`, `µL`/`uL`.
    Volume,
    /// Percent. A trailing `%` is optional.
    Percent,
    /// mol/L. A trailing `M` is optional; `mM` and `µM` scale.
    Molarity,
    /// g/mL. A trailing `g/mL` (or `g/cm3`) is optional.
    Density,
    /// Dimensionless (equivalents, coefficients). A trailing `eq` is tolerated.
    Number,
}

/// Why a typed cell value was rejected.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ParseError {
    /// The text does not even start with a number.
    NotANumber,
    /// A number, followed by a unit this field does not take.
    UnknownUnit(String),
    /// A number outside the range the quantity can physically take.
    OutOfRange,
}

impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotANumber => write!(f, "not a number"),
            Self::UnknownUnit(u) => write!(f, "unknown unit '{u}'"),
            Self::OutOfRange => write!(f, "value out of range"),
        }
    }
}

impl std::error::Error for ParseError {}

/// Parse a typed cell value into base units (g, mL, %, mol/L, g/mL, dimensionless).
///
/// Accepts what the table prints (`700.00mg`), so a value can be typed straight back in. A
/// unit-less number is read in the field's base unit. Blank input clears the entry
/// (`Ok(None)`).
pub fn parse_value(unit: Unit, text: &str) -> Result<Option<f64>, ParseError> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }

    // Longest numeric prefix, so `1e-3g` reads as one milligram while `1eq` reads as 1.
    let mut split = None;
    for i in (1..=text.len()).rev() {
        if !text.is_char_boundary(i) {
            continue;
        }
        if let Ok(v) = text[..i].parse::<f64>() {
            split = Some((v, text[i..].trim()));
            break;
        }
    }
    let Some((number, suffix)) = split else {
        return Err(ParseError::NotANumber);
    };

    // `µ` is not ASCII, so it survives the fold and both spellings can be matched.
    let key = suffix.to_ascii_lowercase();
    let scale = match (unit, key.as_str()) {
        (Unit::Mass, "" | "g") => 1.0,
        (Unit::Mass, "mg") => 1e-3,
        (Unit::Mass, "kg") => 1e3,
        (Unit::Mass, "µg" | "ug") => 1e-6,
        (Unit::Volume, "" | "ml") => 1.0,
        (Unit::Volume, "l") => 1e3,
        (Unit::Volume, "µl" | "ul") => 1e-3,
        (Unit::Percent, "" | "%") => 1.0,
        (Unit::Molarity, "" | "m" | "mol/l") => 1.0,
        (Unit::Molarity, "mm") => 1e-3,
        (Unit::Molarity, "µm" | "um") => 1e-6,
        (Unit::Density, "" | "g/ml" | "g/cm3" | "g/cm^3") => 1.0,
        (Unit::Number, "" | "eq" | "equiv") => 1.0,
        _ => return Err(ParseError::UnknownUnit(suffix.to_string())),
    };

    let value = number * scale;
    // `"inf"` and `"nan"` parse as f64, and no amount can be negative.
    if !value.is_finite() || value < 0.0 {
        return Err(ParseError::OutOfRange);
    }
    // A zero here would be a silent divide-by-zero in the stoichiometry rather than an amount.
    if value == 0.0 && matches!(unit, Unit::Density | Unit::Molarity) {
        return Err(ParseError::OutOfRange);
    }
    Ok(Some(value))
}

/// Write a parsed value into the analysis; `None` clears the entry.
///
/// Returns `false` when the cell is out of range or read-only — including `Limiting?`, which
/// is a toggle and goes through [`Analysis::set_limiting`] instead.
pub fn set_field(analysis: &mut Analysis, cell: CellRef, value: Option<f64>) -> bool {
    let Some(field) = cell.field() else {
        return false;
    };
    match cell.block {
        BlockKind::Reactants => {
            let Some(r) = analysis.reactants.get_mut(cell.column) else {
                return false;
            };
            match field {
                Field::Equivalents => r.equivalents = value,
                Field::SampleMass => r.sample_mass = value.map(Mass::grams),
                Field::PercentWeight => r.percent_weight = value,
                Field::Molarity => r.molarity = value,
                Field::Density => r.density = value,
                Field::Volume => r.volume = value,
                _ => return false,
            }
        }
        BlockKind::Products => {
            let Some(p) = analysis.products.get_mut(cell.column) else {
                return false;
            };
            match field {
                Field::Equivalents => p.equivalents = value,
                Field::PercentCompletion => p.percent_completion = value,
                Field::MeasuredMass => p.measured_mass = value.map(Mass::grams),
                Field::Purity => p.purity = value,
                _ => return false,
            }
        }
    }
    true
}

/// The *entered* value of a cell, as text [`parse_value`] reads back to exactly the same
/// number: the text an edit box starts with.
///
/// Written with the shortest round-trip `f64` spelling, not the table's two decimals, so
/// committing an untouched box never rounds `0.004` eq to `0`. Empty when nothing was
/// entered, even if the cell shows a computed number, so pressing Enter changes nothing.
pub fn field_text(analysis: &Analysis, cell: CellRef) -> String {
    let Some(field) = cell.field() else {
        return String::new();
    };
    // Scale 1 in `parse_value`, so the round trip is exact.
    let suffix = match field.unit() {
        Unit::Mass => "g",
        Unit::Volume => "mL",
        Unit::Percent => "%",
        Unit::Molarity => "M",
        Unit::Density => "g/mL",
        Unit::Number => "",
    };
    let exact = |q: Option<f64>| q.map(|v| format!("{v}{suffix}")).unwrap_or_default();
    match cell.block {
        BlockKind::Reactants => {
            let Some(r) = analysis.reactants.get(cell.column) else {
                return String::new();
            };
            match field {
                Field::Limiting => if r.limiting { "Yes" } else { "No" }.to_string(),
                Field::Equivalents => exact(r.equivalents),
                Field::SampleMass => exact(r.sample_mass.map(Mass::as_grams)),
                Field::PercentWeight => exact(r.percent_weight),
                Field::Molarity => exact(r.molarity),
                Field::Density => exact(r.density),
                Field::Volume => exact(r.volume),
                _ => String::new(),
            }
        }
        BlockKind::Products => {
            let Some(p) = analysis.products.get(cell.column) else {
                return String::new();
            };
            match field {
                Field::Equivalents => exact(p.equivalents),
                Field::PercentCompletion => exact(p.percent_completion),
                Field::MeasuredMass => exact(p.measured_mass.map(Mass::as_grams)),
                Field::Purity => exact(p.purity),
                _ => String::new(),
            }
        }
    }
}

/// The markup of a scheme item's text, which an edit box starts with. Empty for parts that
/// carry no text.
pub fn scheme_text(scheme: &ReactionScheme, index: usize, part: SchemePart) -> String {
    let text_markup = |l: &ArrowLabel| l.as_text().map(|t| t.to_markup()).unwrap_or_default();
    match (scheme.items.get(index), part) {
        (Some(SchemeItem::Arrow(a)), SchemePart::ArrowAbove) => text_markup(&a.above),
        (Some(SchemeItem::Arrow(a)), SchemePart::ArrowBelow) => text_markup(&a.below),
        (Some(SchemeItem::Text(t)), SchemePart::Text) => t.to_markup(),
        (Some(SchemeItem::Structure(s)), SchemePart::CompoundLabel) => s.label().to_markup(),
        _ => String::new(),
    }
}

/// The structure drawn on an arrow's above/below label, if that label holds one.
pub fn scheme_arrow_structure(scheme: &ReactionScheme, index: usize, part: SchemePart) -> Option<&Molecule> {
    match (scheme.items.get(index), part) {
        (Some(SchemeItem::Arrow(a)), SchemePart::ArrowAbove) => a.above.as_structure(),
        (Some(SchemeItem::Arrow(a)), SchemePart::ArrowBelow) => a.below.as_structure(),
        _ => None,
    }
}

/// Draw `molecule` on an arrow's above/below label. Returns `false` (changing nothing) when
/// the item is not an arrow or the part is not an arrow band.
///
/// A structure already on the band is redrawn and keeps its
/// [`StructureId`](super::scheme::StructureId); text or nothing becomes a new structure with a
/// fresh id. To move an existing [`SchemeStructure`] onto a band, use
/// [`place_scheme_arrow_structure`].
pub fn set_scheme_arrow_structure(
    scheme: &mut ReactionScheme,
    index: usize,
    part: SchemePart,
    molecule: Molecule,
) -> bool {
    let Some(slot) = arrow_label_mut(scheme, index, part) else {
        return false;
    };
    match slot {
        ArrowLabel::Structure(s) => *s.molecule_mut() = molecule,
        other => *other = ArrowLabel::Structure(SchemeStructure::new(molecule)),
    }
    true
}

/// Put `structure` on an arrow's above/below label as it is (id included), replacing
/// whatever the band held. Returns `false` (changing nothing, and **dropping** `structure`)
/// when the item is not an arrow or the part is not an arrow band.
pub fn place_scheme_arrow_structure(
    scheme: &mut ReactionScheme,
    index: usize,
    part: SchemePart,
    structure: SchemeStructure,
) -> bool {
    let Some(slot) = arrow_label_mut(scheme, index, part) else {
        return false;
    };
    *slot = ArrowLabel::Structure(structure);
    true
}

/// Clear an arrow's above/below label back to empty, returning the structure it held (if any),
/// with its [`StructureId`](super::scheme::StructureId). A text label is cleared too but comes
/// back as `None`.
pub fn take_scheme_arrow_structure(
    scheme: &mut ReactionScheme,
    index: usize,
    part: SchemePart,
) -> Option<SchemeStructure> {
    let slot = arrow_label_mut(scheme, index, part)?;
    match std::mem::replace(slot, ArrowLabel::Empty) {
        ArrowLabel::Structure(s) => Some(s),
        _ => None,
    }
}

/// Move the main-line structure at `from` onto an arrow's above/below slot. The slot must not
/// hold a structure; otherwise nothing changes and `None` comes back. On success the arrow's
/// (possibly shifted) index is returned.
///
/// Like the other moves here, follow up with
/// [`sync_structures_from_scheme`](Reaction::sync_structures_from_scheme).
pub fn move_line_structure_to_arrow_slot(
    scheme: &mut ReactionScheme,
    from: usize,
    arrow_index: usize,
    part: SchemePart,
) -> Option<usize> {
    match arrow_label(scheme, arrow_index, part) {
        None => return None,                           // not an arrow band: nowhere to put the structure
        Some(ArrowLabel::Structure(_)) => return None, // don't clobber a structure already there
        Some(_) => {}
    }
    if !matches!(scheme.items.get(from), Some(SchemeItem::Structure(_))) {
        return None;
    }
    // Both ends were checked above, so the structure always lands.
    let Some(SchemeItem::Structure(structure)) = scheme.remove(from) else {
        unreachable!("item {from} was checked to be a structure");
    };
    let target = if from < arrow_index { arrow_index - 1 } else { arrow_index };
    place_scheme_arrow_structure(scheme, target, part, structure).then_some(target)
}

/// Swap a main-line structure with the structure on an arrow slot, each keeping its id: the
/// occupied-slot counterpart of [`move_line_structure_to_arrow_slot`]. Returns `false`
/// (changing nothing) unless `from` is a main-line structure and the slot holds a structure.
pub fn swap_line_structure_with_arrow_slot(
    scheme: &mut ReactionScheme,
    from: usize,
    arrow_index: usize,
    part: SchemePart,
) -> bool {
    if scheme_arrow_structure(scheme, arrow_index, part).is_none() {
        return false; // only a structure-occupied slot is swappable
    }
    if !matches!(scheme.items.get(from), Some(SchemeItem::Structure(_))) {
        return false;
    }
    let Some(mut moving) = take_scheme_arrow_structure(scheme, arrow_index, part) else {
        unreachable!("the slot was checked to hold a structure");
    };
    if let Some(SchemeItem::Structure(line)) = scheme.items.get_mut(from) {
        std::mem::swap(line, &mut moving);
    }
    place_scheme_arrow_structure(scheme, arrow_index, part, moving)
}

/// Move the structure on an arrow band back onto the reaction line at `insert_at` (a slot in
/// `0..=items.len()`, as [`scheme_drop_index`] reports), emptying the band. Returns the index
/// the structure landed at, or `None` when the band carries no structure.
pub fn move_arrow_structure_to_line(
    scheme: &mut ReactionScheme,
    index: usize,
    part: SchemePart,
    insert_at: usize,
) -> Option<usize> {
    let structure = take_scheme_arrow_structure(scheme, index, part)?;
    let at = insert_at.min(scheme.items.len());
    scheme.items.insert(at, SchemeItem::Structure(structure));
    Some(at)
}

fn arrow_label_mut(scheme: &mut ReactionScheme, index: usize, part: SchemePart) -> Option<&mut ArrowLabel> {
    match (scheme.items.get_mut(index), part) {
        (Some(SchemeItem::Arrow(a)), SchemePart::ArrowAbove) => Some(&mut a.above),
        (Some(SchemeItem::Arrow(a)), SchemePart::ArrowBelow) => Some(&mut a.below),
        _ => None,
    }
}

/// The arrow band's label, when the item is an arrow and the part names a band.
fn arrow_label(scheme: &ReactionScheme, index: usize, part: SchemePart) -> Option<&ArrowLabel> {
    match (scheme.items.get(index), part) {
        (Some(SchemeItem::Arrow(a)), SchemePart::ArrowAbove) => Some(&a.above),
        (Some(SchemeItem::Arrow(a)), SchemePart::ArrowBelow) => Some(&a.below),
        _ => None,
    }
}

/// Whether an arrow band holds *text*, which a dragged structure must not clobber.
fn arrow_slot_holds_text(scheme: &ReactionScheme, index: usize, part: SchemePart) -> bool {
    arrow_label(scheme, index, part).is_some_and(|l| l.as_text().is_some())
}

/// Whether an arrow's above/below slot holds a *structure*, where no text box may open.
fn scheme_part_holds_structure(scheme: &ReactionScheme, index: usize, part: SchemePart) -> bool {
    scheme_arrow_structure(scheme, index, part).is_some()
}

/// Write markup back into a scheme item's text. Returns `false` when the part carries no
/// text. The markup goes through [`RichText::parse`], so `K_2CO_3` gets real subscripts.
pub fn set_scheme_text(scheme: &mut ReactionScheme, index: usize, part: SchemePart, markup: &str) -> bool {
    match (scheme.items.get_mut(index), part) {
        (Some(SchemeItem::Arrow(a)), SchemePart::ArrowAbove) => a.above = ArrowLabel::from(RichText::parse(markup)),
        (Some(SchemeItem::Arrow(a)), SchemePart::ArrowBelow) => a.below = ArrowLabel::from(RichText::parse(markup)),
        (Some(SchemeItem::Text(t)), SchemePart::Text) => *t = RichText::parse(markup),
        (Some(SchemeItem::Structure(s)), SchemePart::CompoundLabel) => s.set_label(RichText::parse(markup)),
        _ => return false,
    }
    true
}

/// Run the 2-D layout cleanup ([`crate::molecule::cleanup`]) on the structure at `index`,
/// synchronously (fine for scheme-sized structures). Returns `false` when the item is not a
/// structure.
pub fn cleanup_scheme_structure(scheme: &mut ReactionScheme, index: usize) -> bool {
    match scheme.items.get_mut(index) {
        Some(SchemeItem::Structure(mol)) => {
            crate::molecule::cleanup::cleanup_2d(mol);
            true
        }
        _ => false,
    }
}

// --- Geometry ---

/// Screen rect of a table cell, for a figure whose top-left corner is at `top_left`.
/// `None` when the block is absent or the row/column is out of range.
pub fn cell_rect(layout: &FigureLayout, top_left: Pos2, cell: CellRef) -> Option<Rect> {
    let i = layout.table.block_index(cell.block)?;
    let block = layout.table_layout.blocks.get(i)?;
    if cell.row >= layout.table.blocks[i].row_labels.len() {
        return None;
    }
    // Column 0 of the layout is the row labels, so a species column is one further along.
    let x0 = *block.column_x.get(cell.column + 1)?;
    let x1 = *block.column_x.get(cell.column + 2)?;
    let frame = block.frame.translate((top_left + layout.table_offset).to_vec2());
    let y0 = frame.min.y + cell.row as f32 * block.row_height;
    Some(Rect::from_min_max(Pos2::new(frame.min.x + x0, y0), Pos2::new(frame.min.x + x1, y0 + block.row_height)))
}

/// Screen rect of one part of a scheme item, for a figure whose top-left corner is at
/// `top_left`.
///
/// An arrow's two bands are the halves of its box split at the reaction line, each at least
/// [`ARROW_HIT_HALF_HEIGHT`] tall. A structure's box stops at its compound label, a part of its
/// own (with no label, a band where one would go). A line break is a narrow band at the end
/// of its row.
pub fn scheme_item_rect(layout: &FigureLayout, top_left: Pos2, index: usize, part: SchemePart) -> Option<Rect> {
    let origin = top_left + layout.scheme_offset;
    let placed = layout.scheme.items.get(index)?;
    let rect = placed.rect.translate(origin.to_vec2());
    let line_y = origin.y + layout.scheme.line_of(index);
    let label = match &placed.kind {
        PlacedKind::Structure { label, .. } => label.as_ref().map(|l| l.rect.translate(origin.to_vec2())),
        _ => None,
    };
    Some(match part {
        SchemePart::Structure => match label {
            Some(l) => Rect::from_min_max(rect.min, Pos2::new(rect.max.x, l.min.y)),
            None => rect,
        },
        SchemePart::CompoundLabel => match label {
            Some(l) => Rect::from_min_max(
                Pos2::new(rect.min.x.min(l.min.x), l.min.y),
                Pos2::new(rect.max.x.max(l.max.x), l.max.y),
            ),
            None => Rect::from_min_max(
                Pos2::new(rect.min.x, rect.max.y),
                Pos2::new(rect.max.x, rect.max.y + 2.0 * ARROW_HIT_HALF_HEIGHT),
            ),
        },
        SchemePart::LineBreak => {
            let row = layout.scheme.rows.get(placed.row)?;
            Rect::from_min_max(
                Pos2::new(rect.min.x + LINE_BREAK_GAP, origin.y + row.top),
                Pos2::new(rect.min.x + LINE_BREAK_GAP + LINE_BREAK_WIDTH, origin.y + row.bottom),
            )
        }
        SchemePart::ArrowAbove => Rect::from_min_max(
            Pos2::new(rect.min.x, rect.min.y.min(line_y - ARROW_HIT_HALF_HEIGHT)),
            Pos2::new(rect.max.x, line_y),
        ),
        SchemePart::ArrowBelow => Rect::from_min_max(
            Pos2::new(rect.min.x, line_y),
            Pos2::new(rect.max.x, rect.max.y.max(line_y + ARROW_HIT_HALF_HEIGHT)),
        ),
        _ => rect,
    })
}

/// Where a scheme item dragged to `pointer` would drop: an insertion slot in
/// `0..=items.len()`, after the items of the pointer's row whose centre sits left of it but
/// before the row's line break. Independent of which item is dragged; the caller converts it
/// to a final index.
pub fn scheme_drop_index(layout: &FigureLayout, top_left: Pos2, pointer: Pos2) -> usize {
    let origin = top_left + layout.scheme_offset;
    let scheme = &layout.scheme;
    let Some(row) = scheme.row_at(pointer.y - origin.y).and_then(|r| scheme.rows.get(r)) else {
        return 0;
    };
    row.items.start
        + scheme.items[row.items.clone()]
            .iter()
            .filter(|placed| !matches!(placed.kind, PlacedKind::LineBreak))
            .filter(|placed| placed.rect.translate(origin.to_vec2()).center().x < pointer.x)
            .count()
}

/// The arrow above/below band under `pointer`, if any: a drop slot for a dragged structure.
pub fn arrow_slot_at(
    scheme: &ReactionScheme,
    layout: &FigureLayout,
    top_left: Pos2,
    pointer: Pos2,
) -> Option<(usize, SchemePart)> {
    match hit_test(scheme, layout, top_left, pointer) {
        Some(Hit::Scheme { index, part }) if matches!(part, SchemePart::ArrowAbove | SchemePart::ArrowBelow) => {
            Some((index, part))
        }
        _ => None,
    }
}

/// A vertical caret marking where a dragged item will drop, spanning the row it drops on.
fn draw_drop_caret(painter: &egui::Painter, layout: &FigureLayout, top_left: Pos2, insert_at: usize, color: Color32) {
    let origin = top_left + layout.scheme_offset;
    let scheme = &layout.scheme;
    // Before the item at the slot when it starts something on its row; otherwise after the
    // item before the slot (the end of a row, where a line break or the scheme's end follows).
    let starts_row = |i: usize| i == 0 || matches!(scheme.items[i - 1].kind, PlacedKind::LineBreak);
    let (placed, x) = match scheme.items.get(insert_at) {
        Some(p) if !matches!(p.kind, PlacedKind::LineBreak) || starts_row(insert_at) => (p, p.rect.min.x),
        _ => match insert_at.checked_sub(1).and_then(|i| scheme.items.get(i)) {
            Some(p) => (p, p.rect.max.x),
            None => return,
        },
    };
    let Some(row) = scheme.rows.get(placed.row) else { return };
    painter.line_segment(
        [Pos2::new(origin.x + x, origin.y + row.top), Pos2::new(origin.x + x, origin.y + row.bottom)],
        Stroke::new(2.5, color),
    );
}

/// The parts of a scheme item that [`hit_test`] can answer with, in the order it tries them.
/// The first one is what selecting the item as a whole names.
fn scheme_item_parts(item: &SchemeItem) -> &'static [SchemePart] {
    match item {
        SchemeItem::Structure(_) => &[SchemePart::Structure, SchemePart::CompoundLabel],
        SchemeItem::Plus => &[SchemePart::Plus],
        SchemeItem::Arrow(_) => &[SchemePart::ArrowAbove, SchemePart::ArrowBelow],
        SchemeItem::Text(_) => &[SchemePart::Text],
        SchemeItem::LineBreak => &[SchemePart::LineBreak],
    }
}

/// What is under `pos` in a figure drawn with its top-left corner at `top_left`.
pub fn hit_test(scheme: &ReactionScheme, layout: &FigureLayout, top_left: Pos2, pos: Pos2) -> Option<Hit> {
    for (index, placed) in layout.scheme.items.iter().enumerate() {
        let parts = match scheme.items.get(index) {
            Some(item) if matches!(placed.kind, PlacedKind::Arrow { .. }) == matches!(item, SchemeItem::Arrow(_)) => {
                scheme_item_parts(item)
            }
            // A mismatch means a stale layout: hit nothing rather than the wrong item.
            _ => &[],
        };
        for &part in parts {
            if scheme_item_rect(layout, top_left, index, part).is_some_and(|r| r.contains(pos)) {
                return Some(Hit::Scheme { index, part });
            }
        }
    }

    let origin = top_left + layout.table_offset;
    for (i, block) in layout.table_layout.blocks.iter().enumerate() {
        let frame = block.frame.translate(origin.to_vec2());
        if !frame.contains(pos) || block.row_height <= 0.0 {
            continue;
        }
        let kind = layout.table.blocks[i].kind;
        let row = ((pos.y - frame.min.y) / block.row_height).floor() as usize;
        if row >= layout.table.blocks[i].row_labels.len() {
            continue;
        }
        let x = pos.x - frame.min.x;
        // Column 0 is the row labels, which nothing can be typed into.
        let column = block.column_x.windows(2).position(|w| x >= w[0] && x < w[1])?;
        if column == 0 {
            return None;
        }
        return Some(Hit::Cell(CellRef::new(kind, column - 1, row)));
    }
    None
}

// --- The widget ---

/// What the edit box is open on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditTarget {
    Cell(CellRef),
    SchemeText { index: usize, part: SchemePart },
}

/// A drawn structure the host is asked to open in a canvas editor, as a double-click leaves
/// it for [`ReactionEditor::take_edit_request`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StructureRef {
    /// A main-line [`SchemeItem::Structure`] at this scheme index.
    Item(usize),
    /// A structure riding on an arrow's above/below label.
    ArrowLabel { index: usize, part: SchemePart },
}

/// The open edit box: what it edits and what has been typed into it so far.
struct Editing {
    target: EditTarget,
    text: String,
}

/// What a drag picked up.
#[derive(Clone, Copy)]
enum DragSource {
    /// A main-line scheme item at this index (reorders along the line).
    Item(usize),
    /// A structure riding on an arrow's above/below label (moves between slots).
    ArrowLabel { index: usize, part: SchemePart },
}

impl DragSource {
    /// Whether this source *is* the given arrow slot (not a drop target for itself).
    fn is_slot(self, index: usize, part: SchemePart) -> bool {
        matches!(self, Self::ArrowLabel { index: i, part: p } if i == index && p == part)
    }

    /// Whether what was picked up is a structure, the only thing an arrow slot can take.
    fn carries_structure(self, scheme: &ReactionScheme) -> bool {
        match self {
            Self::Item(i) => matches!(scheme.items.get(i), Some(SchemeItem::Structure(_))),
            Self::ArrowLabel { index, part } => scheme_arrow_structure(scheme, index, part).is_some(),
        }
    }
}

/// A scheme item being dragged: either reordered along the line, or dropped onto an arrow slot.
#[derive(Clone, Copy)]
struct DragReorder {
    source: DragSource,
    /// The line slot the drop would land at: the number of items to its left
    /// (`0..=items.len()`).
    insert_at: usize,
    /// The arrow slot the drop would land on: only while a structure is dragged, only slots
    /// that accept it (empty or holding a structure, never text), never the source's own.
    to_slot: Option<(usize, SchemePart)>,
    /// Whether the pointer is over any arrow band. For an arrow-label source this tells
    /// "resting on a band" (do nothing) apart from "over the line" (drop back onto it).
    over_band: bool,
}

/// Interactive front end for [`ReactionView`]: the same figure, plus click-to-edit.
///
/// Hold one between frames. Adding and removing columns or scheme items are ordinary edits of
/// the [`Reaction`]; this widget covers what needs the drawn figure to point at.
pub struct ReactionEditor {
    pub view: ReactionView,
    /// Outline colour for the hovered and selected cell.
    pub highlight: Color32,
    edit: Option<Editing>,
    selection: Option<Hit>,
    error: Option<String>,
    /// Set when a scheme structure is double-clicked; see
    /// [`take_edit_request`](Self::take_edit_request).
    edit_request: Option<StructureRef>,
    /// What the pointer was over when the context menu opened.
    context_target: Option<Hit>,
    drag: Option<DragReorder>,
    /// See [`take_scheme_rearranged`](Self::take_scheme_rearranged).
    scheme_rearranged: bool,
    /// The figure was the last thing clicked, so Delete/Backspace act on its selection. Not
    /// egui keyboard focus, which would mute a neighbouring structure canvas.
    keyboard: bool,
}

impl Default for ReactionEditor {
    fn default() -> Self {
        Self::new()
    }
}

impl ReactionEditor {
    pub fn new() -> Self {
        Self {
            view: ReactionView::new(),
            highlight: Color32::from_rgb(60, 120, 220),
            edit: None,
            selection: None,
            error: None,
            edit_request: None,
            context_target: None,
            drag: None,
            scheme_rearranged: false,
            keyboard: false,
        }
    }

    /// What was clicked last, which host commands apply to.
    pub fn selection(&self) -> Option<Hit> {
        self.selection
    }

    pub fn select(&mut self, hit: Option<Hit>) {
        self.selection = hit;
    }

    /// Take the pending "edit this structure" request, set when a scheme structure is
    /// double-clicked. The host loads it into a
    /// [`ChemStructEditor`](crate::widget::ChemStructEditor) and writes it back through the
    /// selection the same double-click leaves.
    pub fn take_edit_request(&mut self) -> Option<StructureRef> {
        self.edit_request.take()
    }

    /// What the pointer was over when the context menu was opened, for a
    /// [`Response::context_menu`](egui::Response::context_menu) closure.
    pub fn context_target(&self) -> Option<Hit> {
        self.context_target
    }

    /// Forget the context-menu target (after the menu closes).
    pub fn clear_context_target(&mut self) {
        self.context_target = None;
    }

    pub fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// Take whether scheme structures moved to other positions since the last call. The host
    /// must re-check anything it holds by scheme position (a kept [`StructureRef`]), since it
    /// may now name a different structure.
    pub fn take_scheme_rearranged(&mut self) -> bool {
        std::mem::take(&mut self.scheme_rearranged)
    }

    /// Delete the selected scheme item — what Delete/Backspace do in [`show`](Self::show).
    ///
    /// * a main-line structure, `+`, text item or line break is removed from the line;
    /// * a compound label is cleared, its structure kept;
    /// * an arrow band holding a structure loses that structure. A band of text or nothing
    ///   deletes nothing: an arrow is removed from the context menu, never by a stray key;
    /// * a table cell deletes nothing.
    ///
    /// The table follows ([`Reaction::sync_structures_from_scheme`]). Returns `true` when
    /// something was deleted; the selection is then cleared and
    /// [`take_scheme_rearranged`](Self::take_scheme_rearranged) reports the change.
    pub fn delete_selected(&mut self, reaction: &mut Reaction) -> bool {
        let Some(Hit::Scheme { index, part }) = self.selection else {
            return false;
        };
        let deleted = match part {
            SchemePart::Structure | SchemePart::Plus | SchemePart::Text | SchemePart::LineBreak => {
                reaction.scheme.remove(index).is_some()
            }
            SchemePart::CompoundLabel => {
                !scheme_text(&reaction.scheme, index, part).is_empty()
                    && set_scheme_text(&mut reaction.scheme, index, part, "")
            }
            SchemePart::ArrowAbove | SchemePart::ArrowBelow => {
                scheme_arrow_structure(&reaction.scheme, index, part).is_some()
                    && take_scheme_arrow_structure(&mut reaction.scheme, index, part).is_some()
            }
        };
        if deleted {
            reaction.sync_structures_from_scheme();
            self.selection = None;
            self.edit = None;
            self.scheme_rearranged = true;
        }
        deleted
    }

    /// [`cleanup_scheme_structure`] on the selected scheme structure, if any. Returns the index
    /// that was cleaned up.
    pub fn cleanup_selected_structure(&mut self, reaction: &mut Reaction) -> Option<usize> {
        match self.selection {
            Some(Hit::Scheme { index, part: SchemePart::Structure })
                if cleanup_scheme_structure(&mut reaction.scheme, index) =>
            {
                Some(index)
            }
            _ => None,
        }
    }

    pub fn editing(&self) -> Option<(EditTarget, &str)> {
        self.edit.as_ref().map(|e| (e.target, e.text.as_str()))
    }

    /// Why the last edit was rejected, if it was. Cleared by the next accepted one.
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// Open the edit box on `target`, seeded with whatever is entered there.
    ///
    /// Returns `false`, leaving any open box alone, when the target carries nothing typeable.
    pub fn begin_edit(&mut self, target: EditTarget, reaction: &Reaction) -> bool {
        let text = match target {
            EditTarget::Cell(cell) => match cell.field() {
                Some(f) if f.is_typed() => field_text(&reaction.analysis, cell),
                _ => return false,
            },
            EditTarget::SchemeText { index, part } => {
                // A structure on an arrow label is edited on the canvas, not here.
                if !part.is_text()
                    || index >= reaction.scheme.items.len()
                    || scheme_part_holds_structure(&reaction.scheme, index, part)
                {
                    return false;
                }
                scheme_text(&reaction.scheme, index, part)
            }
        };
        self.edit = Some(Editing { target, text });
        self.error = None;
        true
    }

    /// No-op when no box is open.
    pub fn set_edit_text(&mut self, text: impl Into<String>) {
        if let Some(e) = self.edit.as_mut() {
            e.text = text.into();
        }
    }

    /// Apply the open box to `reaction`.
    ///
    /// On success the box closes. On a parse error it stays open with the offending text, and
    /// the message is kept in [`error`](Self::error).
    pub fn commit_edit(&mut self, reaction: &mut Reaction) -> Result<(), ParseError> {
        let Some(editing) = self.edit.as_ref() else {
            return Ok(());
        };
        match editing.target {
            EditTarget::Cell(cell) => {
                let unit = cell.field().map_or(Unit::Number, Field::unit);
                match parse_value(unit, &editing.text) {
                    Ok(value) => {
                        set_field(&mut reaction.analysis, cell, value);
                    }
                    Err(e) => {
                        self.error = Some(e.to_string());
                        return Err(e);
                    }
                }
            }
            EditTarget::SchemeText { index, part } => {
                set_scheme_text(&mut reaction.scheme, index, part, &editing.text);
                // Reagents written over the arrow get (or lose) their table columns.
                reaction.sync_structures_from_scheme();
            }
        }
        self.edit = None;
        self.error = None;
        Ok(())
    }

    pub fn cancel_edit(&mut self) {
        self.edit = None;
    }

    /// Act on a click that landed on `hit`: it becomes the selection, `Limiting?` toggles,
    /// and any other editable target opens the edit box.
    ///
    /// Clicking the reagent that is already limiting *clears* the flag, so "no declared
    /// limiting reagent" stays reachable from the figure.
    pub fn click(&mut self, hit: Hit, reaction: &mut Reaction) {
        self.selection = Some(hit);
        match hit {
            // `field_at` only names `Limiting` in the Reactants block.
            Hit::Cell(cell) => match cell.field() {
                Some(Field::Limiting) => {
                    let was = reaction.analysis.reactants.get(cell.column).is_some_and(|r| r.limiting);
                    reaction.analysis.set_limiting((!was).then_some(cell.column));
                    self.edit = None;
                }
                _ => {
                    if !self.begin_edit(EditTarget::Cell(cell), reaction) {
                        self.edit = None;
                    }
                }
            },
            Hit::Scheme { index, part } => {
                if !self.begin_edit(EditTarget::SchemeText { index, part }, reaction) {
                    self.edit = None;
                }
            }
        }
    }

    /// Draw the figure and process a frame of interaction: hover and selection outlines, the
    /// edit-box overlay, and clicks.
    pub fn show(&mut self, ui: &mut egui::Ui, reaction: &mut Reaction) -> egui::Response {
        let painter = ui.painter().clone();
        let layout = self.view.measure(&painter, reaction);
        // A press-release without movement is still a click.
        let (rect, response) = ui.allocate_exact_size(layout.size, Sense::click_and_drag());
        if ui.is_rect_visible(rect) {
            let painter = ui.painter().clone();
            self.view.paint_layout(&layout, &painter, rect.min, reaction);
        }

        let hover = response.hover_pos().and_then(|p| hit_test(&reaction.scheme, &layout, rect.min, p));

        // --- Drag a scheme item ---
        // A main-line item reorders; a structure on an arrow label moves between slots. A drag
        // that starts on the table does nothing.
        if response.drag_started() {
            let start = response.interact_pointer_pos().and_then(|p| hit_test(&reaction.scheme, &layout, rect.min, p));
            let source = match start {
                Some(Hit::Scheme { index, part })
                    if matches!(part, SchemePart::ArrowAbove | SchemePart::ArrowBelow)
                        && scheme_arrow_structure(&reaction.scheme, index, part).is_some() =>
                {
                    Some(DragSource::ArrowLabel { index, part })
                }
                Some(Hit::Scheme { index, .. }) => Some(DragSource::Item(index)),
                _ => None,
            };
            if let Some(source) = source {
                let insert_at = match source {
                    DragSource::Item(i) => i,
                    DragSource::ArrowLabel { index, .. } => index,
                };
                // Settle the open box now, while the indices it names still hold.
                self.leave_edit(ui, reaction);
                self.drag = Some(DragReorder { source, insert_at, to_slot: None, over_band: false });
            }
        }
        if response.dragged()
            && let (Some(drag), Some(p)) = (self.drag.as_mut(), response.interact_pointer_pos())
        {
            let source = drag.source;
            drag.insert_at = scheme_drop_index(&layout, rect.min, p);
            // A drop onto an acceptable arrow band takes priority over reordering. A text band
            // is not acceptable: the drag reorders along the line instead.
            let carries_structure = source.carries_structure(&reaction.scheme);
            drag.to_slot = arrow_slot_at(&reaction.scheme, &layout, rect.min, p).filter(|&(ti, tp)| {
                carries_structure && !source.is_slot(ti, tp) && !arrow_slot_holds_text(&reaction.scheme, ti, tp)
            });
            drag.over_band = matches!(
                hit_test(&reaction.scheme, &layout, rect.min, p),
                Some(Hit::Scheme { part: SchemePart::ArrowAbove | SchemePart::ArrowBelow, .. })
            );
        }

        // Outlines over the finished figure; an idle figure is the plain rendering, except for
        // a faint marker on each line break so it can be found and deleted.
        let painter = ui.painter().clone();
        for (index, item) in reaction.scheme.items.iter().enumerate() {
            if let (SchemeItem::LineBreak, Some(r)) =
                (item, scheme_item_rect(&layout, rect.min, index, SchemePart::LineBreak))
            {
                painter.text(
                    r.center(),
                    egui::Align2::CENTER_CENTER,
                    "↵",
                    egui::FontId::proportional(14.0),
                    Color32::from_gray(160),
                );
            }
        }
        let outline = |hit: Hit, stroke: Stroke| {
            let r = match hit {
                Hit::Cell(cell) => cell_rect(&layout, rect.min, cell),
                Hit::Scheme { index, part } => scheme_item_rect(&layout, rect.min, index, part),
            };
            if let Some(r) = r {
                painter.rect_stroke(r, 2.0, stroke, StrokeKind::Inside);
            }
        };
        if let Some(hit) = self.selection {
            outline(hit, Stroke::new(1.5, self.highlight));
        }
        // While dragging, the drop caret replaces the hover outline.
        if self.drag.is_none() {
            if let Some(hit) = hover.filter(|h| Some(*h) != self.selection) {
                outline(hit, Stroke::new(1.0, self.highlight.gamma_multiply(0.5)));
            }
        } else if let Some(drag) = self.drag {
            let source_hit = match drag.source {
                // `Structure` is how `scheme_item_rect` gives a main-line item's whole box.
                DragSource::Item(index) => Hit::Scheme { index, part: SchemePart::Structure },
                DragSource::ArrowLabel { index, part } => Hit::Scheme { index, part },
            };
            outline(source_hit, Stroke::new(1.5, self.highlight.gamma_multiply(0.7)));
            // Highlight the arrow slot it would land on, else a caret on the reaction line.
            if let Some((ti, tp)) = drag.to_slot {
                outline(Hit::Scheme { index: ti, part: tp }, Stroke::new(2.0, self.highlight));
            } else {
                let on_line = match drag.source {
                    DragSource::Item(_) => true,
                    DragSource::ArrowLabel { .. } => !drag.over_band,
                };
                if on_line {
                    draw_drop_caret(&painter, &layout, rect.min, drag.insert_at, self.highlight);
                }
            }
        }

        if self.drag.is_some() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        } else if hover.is_some() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }

        if response.drag_stopped()
            && let Some(drag) = self.drag.take()
        {
            if let Some((ti, tp)) = drag.to_slot {
                self.drop_into_arrow_slot(reaction, drag.source, ti, tp);
            } else {
                match drag.source {
                    DragSource::Item(from) => {
                        // `insert_at` counts items left of the pointer, the moved one included
                        // when it was dropped to the right of where it started.
                        let target = if drag.insert_at > from { drag.insert_at - 1 } else { drag.insert_at };
                        let delta = target as isize - from as isize;
                        if let Some(landed) = reaction.scheme.move_item(from, delta) {
                            reaction.sync_structures_from_scheme();
                            self.scheme_rearranged |= landed != from;
                            // Select what landed by the part a click on it would give.
                            self.selection = reaction
                                .scheme
                                .items
                                .get(landed)
                                .and_then(|item| scheme_item_parts(item).first())
                                .map(|&part| Hit::Scheme { index: landed, part });
                        }
                    }
                    DragSource::ArrowLabel { index, part } => {
                        // Resting on any band leaves it where it was.
                        if !drag.over_band {
                            self.drop_arrow_structure_onto_line(reaction, index, part, drag.insert_at);
                        }
                    }
                }
            }
        }

        // The overlay runs before the click below, so clicking straight from one cell to the
        // next commits the first (the box loses focus) and then opens the second.
        self.edit_overlay(ui, reaction, &layout, rect.min);

        // Double-click a structure to ask the host to open it in a molecule editor.
        if response.double_clicked() {
            match hover {
                Some(Hit::Scheme { index, part: SchemePart::Structure }) => {
                    self.selection = Some(Hit::Scheme { index, part: SchemePart::Structure });
                    self.edit_request = Some(StructureRef::Item(index));
                    self.edit = None;
                }
                Some(Hit::Scheme { index, part })
                    if matches!(part, SchemePart::ArrowAbove | SchemePart::ArrowBelow)
                        && scheme_arrow_structure(&reaction.scheme, index, part).is_some() =>
                {
                    self.selection = Some(Hit::Scheme { index, part });
                    self.edit_request = Some(StructureRef::ArrowLabel { index, part });
                    self.edit = None;
                }
                _ => {}
            }
        } else if response.clicked() {
            match hover {
                Some(hit) => self.click(hit, reaction),
                None => self.selection = None,
            }
        }

        // Record what the host's context menu (on the returned response) was opened on.
        if response.secondary_clicked() {
            self.context_target = hover;
            if let Some(hit) = hover {
                self.selection = Some(hit);
            }
        }

        // Delete/Backspace remove the selected scheme item while the figure was clicked last,
        // no text box takes the keys, and the pointer is not over another part of the window
        // (a structure canvas deletes under its pointer on the same keys).
        if ui.input(|i| i.pointer.any_pressed()) {
            self.keyboard = response.contains_pointer();
        }
        let delete = ui.input(|i| i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace));
        let pointer_here = ui.input(|i| i.pointer.hover_pos()).is_none_or(|p| ui.clip_rect().contains(p));
        if delete && self.keyboard && self.edit.is_none() && !ui.ctx().text_edit_focused() && pointer_here {
            self.delete_selected(reaction);
        }

        response
    }

    /// Land a dragged structure on the arrow slot `(ti, tp)`, already vetted as acceptable
    /// (empty or holding a structure). A main-line structure moves into an empty slot or swaps
    /// with the structure there; one from another slot swaps with whatever the target held.
    fn drop_into_arrow_slot(&mut self, reaction: &mut Reaction, source: DragSource, ti: usize, tp: SchemePart) {
        match source {
            DragSource::Item(from) => {
                if scheme_arrow_structure(&reaction.scheme, ti, tp).is_some() {
                    if swap_line_structure_with_arrow_slot(&mut reaction.scheme, from, ti, tp) {
                        reaction.sync_structures_from_scheme();
                        self.scheme_rearranged = true;
                        self.selection = Some(Hit::Scheme { index: from, part: SchemePart::Structure });
                    }
                } else if let Some(landed) = move_line_structure_to_arrow_slot(&mut reaction.scheme, from, ti, tp) {
                    reaction.sync_structures_from_scheme();
                    self.scheme_rearranged = true;
                    self.selection = Some(Hit::Scheme { index: landed, part: tp });
                }
            }
            DragSource::ArrowLabel { index, part } => {
                // Check the target before taking anything off, so no structure is lost.
                if arrow_label(&reaction.scheme, ti, tp).is_none()
                    || scheme_arrow_structure(&reaction.scheme, index, part).is_none()
                {
                    return;
                }
                let Some(moving) = take_scheme_arrow_structure(&mut reaction.scheme, index, part) else {
                    return;
                };
                let displaced = take_scheme_arrow_structure(&mut reaction.scheme, ti, tp);
                place_scheme_arrow_structure(&mut reaction.scheme, ti, tp, moving);
                if let Some(d) = displaced {
                    place_scheme_arrow_structure(&mut reaction.scheme, index, part, d);
                }
                reaction.sync_structures_from_scheme();
                self.scheme_rearranged = true;
                self.selection = Some(Hit::Scheme { index: ti, part: tp });
            }
        }
    }

    /// Drop the structure on an arrow band back onto the reaction line at `insert_at`.
    fn drop_arrow_structure_onto_line(
        &mut self,
        reaction: &mut Reaction,
        index: usize,
        part: SchemePart,
        insert_at: usize,
    ) {
        if let Some(at) = move_arrow_structure_to_line(&mut reaction.scheme, index, part, insert_at) {
            reaction.sync_structures_from_scheme();
            self.scheme_rearranged = true;
            self.selection = Some(Hit::Scheme { index: at, part: SchemePart::Structure });
        }
    }

    /// The edit box's widget id, fixed so its focus can be handed back from outside the
    /// overlay.
    fn edit_box_id(ui: &egui::Ui) -> egui::Id {
        ui.scope_id().with("reaction_cell_edit_text")
    }

    /// The user moved on from the open box (clicked away, or started a drag): commit what was
    /// typed. A bad value is dropped rather than trapping the user ([`error`](Self::error) says
    /// so). Either way the box closes and gives up the keyboard.
    fn leave_edit(&mut self, ui: &egui::Ui, reaction: &mut Reaction) {
        if self.edit.is_none() {
            return;
        }
        if self.commit_edit(reaction).is_err() {
            self.edit = None;
        }
        let id = Self::edit_box_id(ui);
        ui.ctx().memory_mut(|m| m.surrender_focus(id));
    }

    /// The floating text box: an [`egui::Area`] over the cell, Enter to commit, Escape to
    /// abandon, commit on focus loss.
    fn edit_overlay(&mut self, ui: &mut egui::Ui, reaction: &mut Reaction, layout: &FigureLayout, top_left: Pos2) {
        let Some(target) = self.edit.as_ref().map(|e| e.target) else {
            return;
        };
        let anchor = match target {
            EditTarget::Cell(cell) => cell_rect(layout, top_left, cell),
            EditTarget::SchemeText { index, part } => scheme_item_rect(layout, top_left, index, part),
        };
        // The target can vanish under the box (a column deleted by the host).
        let Some(anchor) = anchor else {
            self.edit = None;
            return;
        };

        // Copied out so the commit below can take `&mut self`.
        let mut text = self.edit.as_ref().map_or(String::new(), |e| e.text.clone());

        // Live check, so a bad unit is flagged as it is typed.
        let live_error = match target {
            EditTarget::Cell(cell) => {
                let unit = cell.field().map_or(Unit::Number, Field::unit);
                parse_value(unit, &text).err()
            }
            EditTarget::SchemeText { .. } => None,
        };
        // What the cell shows now, offered as a hint: an empty box means "leave it computed".
        let hint = match target {
            EditTarget::Cell(cell) => layout
                .table
                .block_index(cell.block)
                .and_then(|i| layout.table.blocks[i].columns.get(cell.column))
                .and_then(|col| col.get(cell.row))
                .map(|c| c.plain())
                .unwrap_or_default(),
            EditTarget::SchemeText { .. } => String::new(),
        };

        let width = anchor.width().max(88.0);
        let multiline = matches!(target, EditTarget::SchemeText { part: SchemePart::CompoundLabel, .. });
        let box_id = Self::edit_box_id(ui);
        let area = egui::Area::new(ui.scope_id().with("reaction_cell_edit"))
            .order(egui::Order::Foreground)
            // egui sizes a new Area's first, invisible pass at `default_area_size` (600 x 400),
            // and that rect decides hit-testing on the next frame, swallowing clicks on the
            // figure. A realistic guess avoids it.
            .default_size(egui::vec2(width + 24.0, 40.0))
            .fixed_pos(anchor.min)
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style())
                    .show(ui, |ui| {
                        // A compound label can run over lines: Shift+Enter breaks the line.
                        let edit = if multiline {
                            egui::TextEdit::multiline(&mut text)
                                .desired_rows(2)
                                .return_key(egui::KeyboardShortcut::new(egui::Modifiers::SHIFT, egui::Key::Enter))
                        } else {
                            egui::TextEdit::singleline(&mut text)
                        };
                        let mut output = edit.id(box_id).desired_width(width).hint_text(hint).show(ui);
                        // Select the seeded text on the first frame (before `request_focus()`
                        // below lands) so typing replaces it.
                        if !output.response.has_focus() {
                            let range = egui::text::CCursorRange::two(
                                egui::text::CCursor::new(0),
                                egui::text::CCursor::new(text.chars().count()),
                            );
                            output.state.cursor.set_char_range(Some(range));
                            output.state.store(ui.ctx(), output.response.id);
                        }
                        if let Some(e) = &live_error {
                            ui.colored_label(Color32::from_rgb(190, 40, 40), e.to_string());
                        }
                        output.response
                    })
                    .inner
            });
        let response = area.inner;
        crate::widget::keep_focus(&response);
        if let Some(e) = self.edit.as_mut() {
            e.text = text;
        }

        let enter = ui.input(|i| i.key_pressed(egui::Key::Enter) && !(multiline && i.modifiers.shift));
        let escape = ui.input(|i| i.key_pressed(egui::Key::Escape));
        let lost = response.lost_focus() && !enter;

        if escape {
            self.cancel_edit();
        } else if enter {
            // A rejected Enter keeps the box open with the offending text.
            let _ = self.commit_edit(reaction);
        } else if lost {
            self.leave_edit(ui, reaction);
        }
        if self.edit.is_none() {
            // A TextEdit that stops being shown keeps its focus until egui reaps it.
            response.surrender_focus();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reaction::demo;
    use crate::reaction::formula::MolecularFormula;
    use crate::reaction::model::{Product, Reactant};
    use crate::reaction::stoich::{format_mass, format_moles, format_percent};
    use crate::reaction::table::{AnalysisTable, PRODUCT_ROWS, REACTANT_ROWS};
    use crate::reaction::{Arrow, Origin};
    use egui::Vec2;

    /// Run `f` inside a headless egui frame with a real font stack, handing it a measured
    /// figure at a known top-left corner.
    fn with_figure(reaction: &Reaction, mut f: impl FnMut(&FigureLayout, Pos2)) {
        const TOP_LEFT: Pos2 = Pos2::new(30.0, 20.0);
        let ctx = egui::Context::default();
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1400.0, 900.0))),
            ..Default::default()
        };
        let mut view = ReactionView::new();
        let _ = crate::testkit::run_ui(&ctx, raw, |ui| {
            let layout = view.measure(ui.painter(), reaction);
            f(&layout, TOP_LEFT);
        });
    }

    // --- Which cells are editable ---

    /// The row indices in [`field_at`] are pinned to the row *labels*.
    #[test]
    fn rows_and_fields_agree() {
        let editable_reactant = [
            ("Limiting?", Field::Limiting),
            ("Equivalents", Field::Equivalents),
            ("Sample Mass", Field::SampleMass),
            ("%Weight", Field::PercentWeight),
            ("Molarity", Field::Molarity),
            ("Density", Field::Density),
            ("Volume", Field::Volume),
        ];
        for (label, field) in editable_reactant {
            let row = REACTANT_ROWS.iter().position(|r| *r == label).unwrap();
            assert_eq!(field_at(BlockKind::Reactants, row), Some(field), "{label}");
        }
        for (label, field) in [
            ("Equivalents", Field::Equivalents),
            ("%Completion", Field::PercentCompletion),
            ("Measured Mass", Field::MeasuredMass),
            ("Purity", Field::Purity),
        ] {
            let row = PRODUCT_ROWS.iter().position(|r| *r == label).unwrap();
            assert_eq!(field_at(BlockKind::Products, row), Some(field), "{label}");
        }

        // Everything derived is read-only.
        for label in ["Formula", "MW", "Reactant Moles", "Reactant Mass"] {
            let row = REACTANT_ROWS.iter().position(|r| *r == label).unwrap();
            assert_eq!(field_at(BlockKind::Reactants, row), None, "{label}");
        }
        for label in ["Formula", "MW", "Expected Mass", "Expected Moles", "Product Mass", "Product Moles", "%Yield"] {
            let row = PRODUCT_ROWS.iter().position(|r| *r == label).unwrap();
            assert_eq!(field_at(BlockKind::Products, row), None, "{label}");
        }
        // Out of range is not editable either.
        assert_eq!(field_at(BlockKind::Reactants, 99), None);
    }

    // --- Parsing ---

    /// The units the table prints are the units it reads back.
    #[test]
    fn values_parse_in_the_units_the_table_prints() {
        // The unit scaling is a float multiply, so compare to the last significant digit.
        let ok = |u, s: &str, want: f64| {
            let got = parse_value(u, s).unwrap().unwrap();
            assert!((got - want).abs() < 1e-9, "'{s}' → {got}, expected {want}");
        };
        ok(Unit::Mass, "1.00g", 1.0);
        ok(Unit::Mass, "700.00mg", 0.7);
        ok(Unit::Mass, "1.20kg", 1200.0);
        ok(Unit::Mass, "2.5", 2.5); // a bare number is the base unit
        ok(Unit::Mass, " 700 MG ", 0.7); // case and space are forgiven
        ok(Unit::Volume, "5.00mL", 5.0);
        ok(Unit::Volume, "1.5L", 1500.0);
        ok(Unit::Percent, "60.00%", 60.0);
        ok(Unit::Molarity, "2.00M", 2.0);
        ok(Unit::Molarity, "50mM", 0.05);
        ok(Unit::Density, "2.28g/mL", 2.28);
        ok(Unit::Number, "1.10", 1.10);
        ok(Unit::Number, "3eq", 3.0);
        // The numeric prefix is taken as long as possible, so an exponent is not mistaken
        // for the start of a unit.
        ok(Unit::Mass, "1e-3", 1e-3);
    }

    /// Blank means "not entered": the entry is cleared and the cell goes back to computed.
    #[test]
    fn blank_input_clears_the_entry() {
        assert_eq!(parse_value(Unit::Mass, ""), Ok(None));
        assert_eq!(parse_value(Unit::Mass, "   "), Ok(None));

        let mut reaction = demo::williamson_ether_synthesis();
        let cell = CellRef::new(BlockKind::Reactants, 0, 4); // phenol, Sample Mass
        assert!(reaction.analysis.reactants[0].sample_mass.is_some());
        assert!(set_field(&mut reaction.analysis, cell, None));
        assert!(reaction.analysis.reactants[0].sample_mass.is_none());

        // With no weighed sample left, the whole table loses its scale.
        let a = reaction.analysis.compute();
        assert!(a.limiting_moles.is_none());
        assert!(a.reactants[0].moles.is_none());
        assert!(a.products[0].percent_yield.is_none());
    }

    /// Bad input is rejected rather than guessed at.
    #[test]
    fn invalid_input_is_rejected() {
        assert_eq!(parse_value(Unit::Mass, "abc"), Err(ParseError::NotANumber));
        assert_eq!(parse_value(Unit::Mass, "-1g"), Err(ParseError::OutOfRange));
        assert_eq!(parse_value(Unit::Mass, "inf"), Err(ParseError::OutOfRange));
        assert_eq!(parse_value(Unit::Mass, "nan"), Err(ParseError::OutOfRange));
        assert_eq!(
            parse_value(Unit::Mass, "1.0mL"),
            Err(ParseError::UnknownUnit("mL".into())),
            "a volume unit is not a mass"
        );
        assert_eq!(
            parse_value(Unit::Number, "1.0g"),
            Err(ParseError::UnknownUnit("g".into())),
            "equivalents are dimensionless"
        );
        // A density or concentration of zero would be a divide-by-zero, not an amount.
        assert_eq!(parse_value(Unit::Density, "0"), Err(ParseError::OutOfRange));
        assert_eq!(parse_value(Unit::Molarity, "0M"), Err(ParseError::OutOfRange));
        // A zero mass is a legitimate (if odd) entry.
        assert_eq!(parse_value(Unit::Mass, "0g"), Ok(Some(0.0)));
    }

    /// Every entered value round-trips: what the box seeds is what the parser reads back.
    #[test]
    fn entered_values_round_trip_through_the_edit_box() {
        let analysis = Analysis::new()
            .reactant(
                Reactant::new(demo::phenol())
                    .limiting()
                    .equivalents(1.0)
                    .sample_mass(Mass::milligrams(700.0))
                    .percent_weight(60.0)
                    .molarity(2.0)
                    .density(2.28)
                    .volume(5.0),
            )
            .product(
                Product::new(demo::anisole())
                    .equivalents(1.0)
                    .percent_completion(50.0)
                    .measured_mass(Mass::grams(1.0))
                    .purity(95.0),
            );
        let expect = [
            (BlockKind::Reactants, 3, 1.0),
            (BlockKind::Reactants, 4, 0.7),
            (BlockKind::Reactants, 5, 60.0),
            (BlockKind::Reactants, 6, 2.0),
            (BlockKind::Reactants, 7, 2.28),
            (BlockKind::Reactants, 8, 5.0),
            (BlockKind::Products, 2, 1.0),
            (BlockKind::Products, 3, 50.0),
            (BlockKind::Products, 6, 1.0),
            (BlockKind::Products, 7, 95.0),
        ];
        for (block, row, value) in expect {
            let cell = CellRef::new(block, 0, row);
            let text = field_text(&analysis, cell);
            assert!(!text.is_empty(), "{block:?} row {row} should seed the box");
            let field = cell.field().unwrap();
            let back = parse_value(field.unit(), &text)
                .unwrap_or_else(|e| panic!("{block:?} row {row}: '{text}' rejected: {e}"))
                .unwrap();
            assert!((back - value).abs() < 1e-6, "{block:?} row {row}: '{text}' → {back}, expected {value}");
        }

        // A cell with nothing entered seeds an empty box, even where the table prints a
        // computed number.
        let plain = demo::williamson_ether_synthesis().analysis;
        assert_eq!(field_text(&plain, CellRef::new(BlockKind::Reactants, 1, 4)), "");
        assert_eq!(field_text(&plain, CellRef::new(BlockKind::Reactants, 0, 4)), "1g");
    }

    // --- Editing recomputes ---

    /// Changing an input immediately changes every value derived from it.
    #[test]
    fn editing_a_cell_recomputes_the_derived_cells() {
        let mut reaction = demo::williamson_ether_synthesis();
        let before = reaction.analysis.compute();
        assert_eq!(format_mass(before.reactants[1].mass.unwrap().value).joined(), "1.66g");
        assert_eq!(format_percent(before.products[0].percent_yield.unwrap().value).joined(), "60.92%");

        // Double the limiting reagent: everything scaled from it doubles.
        let cell = CellRef::new(BlockKind::Reactants, 0, 4);
        assert!(set_field(&mut reaction.analysis, cell, Some(2.0)));
        let after = reaction.analysis.compute();
        assert_eq!(format_mass(after.reactants[1].mass.unwrap().value).joined(), "3.32g");
        assert_eq!(format_moles(after.limiting_moles.unwrap()).joined(), "21.25mmol");
        // …and half as much of it was converted.
        assert_eq!(format_percent(after.products[0].percent_yield.unwrap().value).joined(), "30.46%");

        // The edited cell is now an entered value; the ones derived from it are not.
        assert_eq!(after.reactants[0].sample_mass.unwrap().origin, Origin::Entered);
        assert_eq!(after.reactants[1].sample_mass.unwrap().origin, Origin::Computed);

        // Equivalents of a co-reagent rescale only that column.
        let cell = CellRef::new(BlockKind::Reactants, 1, 3);
        assert!(set_field(&mut reaction.analysis, cell, Some(2.0)));
        let after = reaction.analysis.compute();
        assert_eq!(format_moles(after.reactants[1].moles.unwrap().value).joined(), "42.50mmol");
        assert_eq!(format_moles(after.reactants[2].moles.unwrap().value).joined(), "63.75mmol");
    }

    /// A computed cell cannot be written to, and neither can a column that is not there.
    #[test]
    fn read_only_and_missing_cells_reject_writes() {
        let mut reaction = demo::williamson_ether_synthesis();
        for row in [0, 1, 9, 10] {
            assert!(
                !set_field(&mut reaction.analysis, CellRef::new(BlockKind::Reactants, 0, row), Some(1.0)),
                "{} must be read-only",
                REACTANT_ROWS[row]
            );
        }
        // `Limiting?` is editable, but as a toggle — not by writing a number.
        assert!(!set_field(&mut reaction.analysis, CellRef::new(BlockKind::Reactants, 0, 2), Some(1.0)));
        assert!(!set_field(&mut reaction.analysis, CellRef::new(BlockKind::Reactants, 9, 4), Some(1.0)));
        assert!(!set_field(&mut reaction.analysis, CellRef::new(BlockKind::Products, 9, 6), Some(1.0)));
    }

    // --- Limiting reagent ---

    /// Exactly one reagent is limiting, and moving the flag rescales the whole table.
    #[test]
    fn limiting_is_exclusive_and_rescales_everything() {
        let mut reaction = demo::williamson_ether_synthesis();
        // Give MeI a weighed mass so it can carry the scale once it is limiting.
        set_field(&mut reaction.analysis, CellRef::new(BlockKind::Reactants, 1, 4), Some(1.0));

        reaction.analysis.set_limiting(Some(1));
        let flags: Vec<bool> = reaction.analysis.reactants.iter().map(|r| r.limiting).collect();
        assert_eq!(flags, [false, true, false], "only one reagent may be limiting");
        assert_eq!(reaction.analysis.limiting(), Some(1));

        let a = reaction.analysis.compute();
        assert_eq!(a.limiting_index, Some(1));
        // 1.00 g of MeI is 7.05 mmol, and phenol now follows from it.
        assert_eq!(format_moles(a.limiting_moles.unwrap()).joined(), "7.05mmol");
        assert_eq!(format_moles(a.reactants[0].moles.unwrap().value).joined(), "10.63mmol");

        // Clearing the flag is a legal state: the fallback finds the first reagent that
        // pins down an amount of its own, which is phenol again.
        reaction.analysis.set_limiting(None);
        assert!(reaction.analysis.limiting().is_none());
        let a = reaction.analysis.compute();
        assert_eq!(a.limiting_index, Some(0));
        assert_eq!(format_moles(a.limiting_moles.unwrap()).joined(), "10.63mmol");
    }

    /// Clicking `Limiting?` moves the flag; clicking the reagent that already has it clears it.
    #[test]
    fn clicking_limiting_toggles_it() {
        let mut reaction = demo::williamson_ether_synthesis();
        let mut editor = ReactionEditor::new();

        editor.click(Hit::Cell(CellRef::new(BlockKind::Reactants, 2, 2)), &mut reaction);
        assert_eq!(reaction.analysis.limiting(), Some(2));
        assert!(editor.editing().is_none(), "a toggle must not open a text box");

        editor.click(Hit::Cell(CellRef::new(BlockKind::Reactants, 2, 2)), &mut reaction);
        assert_eq!(reaction.analysis.limiting(), None, "clicking it again clears it");
    }

    /// Clearing the declaration on phenol lets the fallback pick it again; the cell shows the
    /// change as a regular (inferred) "Yes" instead of a bold-italic one.
    #[test]
    fn clearing_a_declared_limiting_reagent_shows_the_inferred_one() {
        let mut reaction = demo::williamson_ether_synthesis();
        let mut editor = ReactionEditor::new();
        let cell = CellRef::new(BlockKind::Reactants, 0, 2);
        let limiting_cell = |reaction: &Reaction| {
            AnalysisTable::from_result(&reaction.analysis.compute()).blocks[0].columns[0][2].clone()
        };

        let before = limiting_cell(&reaction);
        assert_eq!((before.plain(), before.is_entered()), ("Yes".to_string(), true));
        assert_eq!(field_text(&reaction.analysis, cell), "Yes");

        editor.click(Hit::Cell(cell), &mut reaction);
        assert_eq!(reaction.analysis.limiting(), None);
        let after = limiting_cell(&reaction);
        assert_eq!((after.plain(), after.is_entered()), ("Yes".to_string(), false));
        assert_eq!(field_text(&reaction.analysis, cell), "No");

        // Clicking the inferred "Yes" declares it again.
        editor.click(Hit::Cell(cell), &mut reaction);
        assert_eq!(reaction.analysis.limiting(), Some(0));
        assert!(limiting_cell(&reaction).is_entered());
    }

    /// Deleting the limiting reagent leaves the reaction without one; the derived amounts go
    /// blank.
    #[test]
    fn deleting_the_limiting_reagent_blanks_the_derived_amounts() {
        let mut reaction = demo::williamson_ether_synthesis();
        let removed = reaction.analysis.remove_reactant(0).expect("phenol is column 0");
        assert!(removed.limiting);
        assert_eq!(reaction.analysis.reactants.len(), 2);
        assert!(reaction.analysis.limiting().is_none(), "no neighbour is promoted");

        let a = reaction.analysis.compute();
        assert!(a.limiting_moles.is_none());
        for r in &a.reactants {
            assert!(r.moles.is_none(), "no scale, no amounts");
            assert!(r.mass.is_none());
            assert!(r.sample_mass.is_none());
            // What the user actually typed survives.
            assert!(r.equivalents.unwrap().is_entered());
        }
        assert!(a.products[0].expected_moles.is_none());
        assert!(a.products[0].percent_yield.is_none());
        // The measured mass is still the user's, and still says how much material there is.
        assert_eq!(format_mass(a.products[0].mass.unwrap().value).joined(), "700.00mg");

        // Naming a new limiting reagent and weighing it brings the table back.
        reaction.analysis.set_limiting(Some(0));
        set_field(&mut reaction.analysis, CellRef::new(BlockKind::Reactants, 0, 4), Some(1.0));
        let a = reaction.analysis.compute();
        assert_eq!(format_moles(a.limiting_moles.unwrap()).joined(), "7.05mmol");
    }

    // --- Adding and deleting columns ---

    /// Adding a column adds a column; deleting one deletes exactly that one.
    #[test]
    fn columns_can_be_added_and_deleted() {
        let mut reaction = demo::williamson_ether_synthesis();
        let table = AnalysisTable::from_result(&reaction.analysis.compute());
        assert_eq!(table.blocks[0].columns.len(), 3);

        let i = reaction.analysis.add_reactant(Reactant::new(demo::methyl_iodide()).equivalents(2.0));
        assert_eq!(i, 3);
        let j = reaction.analysis.add_product(Product::new(demo::phenol()));
        assert_eq!(j, 1);
        let table = AnalysisTable::from_result(&reaction.analysis.compute());
        assert_eq!(table.blocks[0].columns.len(), 4);
        assert_eq!(table.blocks[1].columns.len(), 2);
        // The new reactant is derived from the limiting reagent straight away.
        assert_eq!(table.blocks[0].columns[3][0].plain(), "CH3I");
        assert_eq!(table.blocks[0].columns[3][9].plain(), "21.25mmol");

        // Delete a middle reactant: the ones after it shuffle down.
        let gone = reaction.analysis.remove_reactant(1).unwrap();
        assert_eq!(MolecularFormula::of(&gone.molecule).plain(), "CH3I");
        let table = AnalysisTable::from_result(&reaction.analysis.compute());
        let formulas: Vec<String> = table.blocks[0].columns.iter().map(|c| c[0].plain()).collect();
        assert_eq!(formulas, ["C6H6O", "CK2O3", "CH3I"]);

        assert!(reaction.analysis.remove_product(1).is_some());
        assert!(reaction.analysis.remove_product(9).is_none(), "out of range is ignored");
        assert!(reaction.analysis.remove_reactant(9).is_none());

        // Emptying a block drops the block, not just its columns.
        while reaction.analysis.remove_product(0).is_some() {}
        let table = AnalysisTable::from_result(&reaction.analysis.compute());
        assert_eq!(table.blocks.len(), 1);
        assert_eq!(table.block_index(BlockKind::Products), None);
        assert_eq!(table.block_index(BlockKind::Reactants), Some(0));
    }

    /// Scheme items can be appended, removed and reordered.
    #[test]
    fn scheme_items_can_be_added_and_deleted() {
        let mut scheme = demo::williamson_ether_synthesis().scheme;
        assert_eq!(scheme.items.len(), 3);

        let i = scheme.add(SchemeItem::Plus);
        assert_eq!(i, 3);
        scheme.add(SchemeItem::Text(RichText::parse("Δ")));
        assert_eq!(scheme.items.len(), 5);

        assert!(matches!(scheme.remove(3), Some(SchemeItem::Plus)));
        assert!(scheme.remove(99).is_none());
        assert_eq!(scheme.items.len(), 4);

        // Reordering clamps at the ends rather than wrapping or failing.
        assert_eq!(scheme.move_item(3, -1), Some(2));
        assert!(matches!(scheme.items[2], SchemeItem::Text(_)));
        assert_eq!(scheme.move_item(2, -9), Some(0));
        assert_eq!(scheme.move_item(0, 9), Some(3));
        assert_eq!(scheme.move_item(9, 1), None);
    }

    // --- Scheme text ---

    /// Arrow labels and free text round-trip through the box as markup, subscripts included.
    #[test]
    fn scheme_text_round_trips_as_markup() {
        let mut scheme = demo::williamson_ether_synthesis().scheme;
        assert_eq!(scheme_text(&scheme, 1, SchemePart::ArrowAbove), "MeI");
        assert_eq!(scheme_text(&scheme, 1, SchemePart::ArrowBelow), "K_{2}CO_{3}");
        // A structure carries no text, and neither does a label that was never written.
        assert_eq!(scheme_text(&scheme, 0, SchemePart::Structure), "");
        assert_eq!(scheme_text(&scheme, 99, SchemePart::Text), "");

        assert!(set_scheme_text(&mut scheme, 1, SchemePart::ArrowBelow, "Cs_2CO_3, DMF"));
        assert_eq!(scheme_text(&scheme, 1, SchemePart::ArrowBelow), "Cs_{2}CO_{3}, DMF");
        let SchemeItem::Arrow(arrow) = &scheme.items[1] else { panic!("item 1 is the arrow") };
        let below = arrow.below.as_text().expect("the label below is text");
        assert_eq!(below.spans.iter().map(|s| s.text.as_str()).collect::<String>(), "Cs2CO3, DMF");
        assert!(below.spans.iter().any(|s| s.text == "2" && s.style.script == crate::widget::rich_text::Script::Sub));

        // Nothing to write to is reported rather than silently dropped.
        assert!(!set_scheme_text(&mut scheme, 0, SchemePart::ArrowAbove, "x"));
        assert!(!set_scheme_text(&mut scheme, 99, SchemePart::Text, "x"));
    }

    // --- Geometry ---

    /// The rect the layout gives for a cell hit-tests to that same cell; the row-label column
    /// is not addressable.
    #[test]
    fn cells_hit_test_to_themselves() {
        let reaction = demo::williamson_ether_synthesis();
        with_figure(&reaction, |layout, top_left| {
            for (block, columns) in [(BlockKind::Reactants, 3), (BlockKind::Products, 1)] {
                for column in 0..columns {
                    for row in 0..REACTANT_ROWS.len() {
                        let cell = CellRef::new(block, column, row);
                        let rect = cell_rect(layout, top_left, cell).unwrap_or_else(|| panic!("no rect for {cell:?}"));
                        assert!(rect.width() > 0.0 && rect.height() > 0.0);
                        assert_eq!(
                            hit_test(&reaction.scheme, layout, top_left, rect.center()),
                            Some(Hit::Cell(cell)),
                            "{cell:?} at {rect:?}"
                        );
                    }
                }
            }

            // Out of range asks for nothing.
            assert!(cell_rect(layout, top_left, CellRef::new(BlockKind::Reactants, 3, 0)).is_none());
            assert!(cell_rect(layout, top_left, CellRef::new(BlockKind::Reactants, 0, 11)).is_none());

            // The row-label column is inside the frame but is not a cell.
            let first = cell_rect(layout, top_left, CellRef::new(BlockKind::Reactants, 0, 0)).unwrap();
            let labels = Pos2::new(first.min.x - 10.0, first.center().y);
            assert_eq!(hit_test(&reaction.scheme, layout, top_left, labels), None);
            // So is everything outside the figure.
            assert_eq!(hit_test(&reaction.scheme, layout, top_left, top_left - Vec2::splat(50.0)), None);
        });
    }

    /// The hit test and the drawn table agree on where each `Limiting?` cell is.
    #[test]
    fn hit_test_finds_the_row_the_label_names() {
        let reaction = demo::williamson_ether_synthesis();
        let table = AnalysisTable::from_result(&reaction.analysis.compute());
        with_figure(&reaction, |layout, top_left| {
            let row = REACTANT_ROWS.iter().position(|r| *r == "Limiting?").unwrap();
            assert!(table.blocks[0].columns.len() >= 3, "three reactant columns");
            for (column, cells) in table.blocks[0].columns.iter().enumerate().take(3) {
                let cell = CellRef::new(BlockKind::Reactants, column, row);
                let rect = cell_rect(layout, top_left, cell).unwrap();
                assert_eq!(hit_test(&reaction.scheme, layout, top_left, rect.center()), Some(Hit::Cell(cell)));
                assert_eq!(cells[row].plain(), if column == 0 { "Yes" } else { "No" });
            }
        });
    }

    /// Scheme items answer for themselves, and the arrow splits into two text bands at the
    /// reaction line — even when it carries no text at all.
    #[test]
    fn scheme_items_hit_test_by_part() {
        let reaction = demo::williamson_ether_synthesis();
        with_figure(&reaction, |layout, top_left| {
            let line_y = top_left.y + layout.scheme_offset.y + layout.scheme.center_line;

            for (index, part) in [(0, SchemePart::Structure), (2, SchemePart::Structure)] {
                let rect = scheme_item_rect(layout, top_left, index, part).unwrap();
                assert_eq!(
                    hit_test(&reaction.scheme, layout, top_left, rect.center()),
                    Some(Hit::Scheme { index, part })
                );
            }

            let above = scheme_item_rect(layout, top_left, 1, SchemePart::ArrowAbove).unwrap();
            let below = scheme_item_rect(layout, top_left, 1, SchemePart::ArrowBelow).unwrap();
            assert!((above.max.y - line_y).abs() < 0.01, "the bands meet at the shaft");
            assert!((below.min.y - line_y).abs() < 0.01);
            assert_eq!(
                hit_test(&reaction.scheme, layout, top_left, above.center()),
                Some(Hit::Scheme { index: 1, part: SchemePart::ArrowAbove })
            );
            assert_eq!(
                hit_test(&reaction.scheme, layout, top_left, below.center()),
                Some(Hit::Scheme { index: 1, part: SchemePart::ArrowBelow })
            );
        });

        // A bare arrow's bands are grown so there is still something to click.
        let bare = Reaction::new(
            ReactionScheme::new().structure(demo::phenol()).plus().arrow(Arrow::new()).text("Δ"),
            Analysis::new(),
        );
        with_figure(&bare, |layout, top_left| {
            let above = scheme_item_rect(layout, top_left, 2, SchemePart::ArrowAbove).unwrap();
            assert!(above.height() >= ARROW_HIT_HALF_HEIGHT - 0.01, "{above:?}");
            assert_eq!(
                hit_test(&bare.scheme, layout, top_left, above.center()),
                Some(Hit::Scheme { index: 2, part: SchemePart::ArrowAbove })
            );
            // `+` and free text answer as themselves.
            for (index, part) in [(1, SchemePart::Plus), (3, SchemePart::Text)] {
                let rect = scheme_item_rect(layout, top_left, index, part).unwrap();
                assert_eq!(hit_test(&bare.scheme, layout, top_left, rect.center()), Some(Hit::Scheme { index, part }));
            }
        });
    }

    // --- Cleanup ---

    /// Cleanup relaxes a scheme structure in place and leaves every other item untouched.
    #[test]
    fn cleanup_scheme_structure_relaxes_only_structures() {
        use crate::molecule::{BondOrder, Molecule};

        let mut mol = Molecule::default();
        let a = mol.add_atom("C".to_string(), [0.0, 0.0], 0);
        let b = mol.add_atom("C".to_string(), [5.0, 0.0], 0); // bond far too long
        mol.add_bond(a, b, BondOrder::Single);
        let mut scheme = ReactionScheme::new().structure(mol).plus();

        assert!(cleanup_scheme_structure(&mut scheme, 0), "index 0 is a structure");
        let SchemeItem::Structure(relaxed) = &scheme.items[0] else {
            panic!("item 0 is a structure");
        };
        let (p, q) = (relaxed.atoms[0].pos, relaxed.atoms[1].pos);
        let d = ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2)).sqrt();
        assert!((d - 1.5).abs() < 0.2, "the bond relaxes toward L = 1.5, got {d}");

        // A `+` (and an out-of-range index) is not a structure — reported, not cleaned.
        assert!(!cleanup_scheme_structure(&mut scheme, 1), "index 1 is a plus");
        assert!(!cleanup_scheme_structure(&mut scheme, 99), "out of range");
    }

    /// Cleanup redraws a scheme structure where it was: its atoms' centroid does not move.
    #[test]
    fn cleanup_scheme_structure_keeps_the_centroid() {
        use crate::molecule::{BondOrder, Molecule};

        let mut mol = Molecule::default();
        let ids: Vec<u32> = [[300.0, 200.0], [305.0, 200.5], [306.0, 203.0]]
            .iter()
            .map(|&p| mol.add_atom("C".to_string(), p, 0))
            .collect();
        mol.add_bond(ids[0], ids[1], BondOrder::Single);
        mol.add_bond(ids[1], ids[2], BondOrder::Single);
        let centroid = |m: &Molecule| {
            let n = m.atoms.len() as f32;
            let (x, y) = m.atoms.iter().fold((0.0, 0.0), |(x, y), a| (x + a.pos[0], y + a.pos[1]));
            [x / n, y / n]
        };
        let was = centroid(&mol);
        let mut scheme = ReactionScheme::new().structure(mol);

        assert!(cleanup_scheme_structure(&mut scheme, 0));

        let SchemeItem::Structure(relaxed) = &scheme.items[0] else { panic!("item 0 is a structure") };
        let now = centroid(relaxed);
        assert!(
            (now[0] - was[0]).abs() < 1e-3 && (now[1] - was[1]).abs() < 1e-3,
            "centroid moved from {was:?} to {now:?}"
        );
    }

    // --- Drag to reorder ---

    /// The drop slot is the number of items whose centre sits left of the pointer, so it runs
    /// `0..=items.len()` across the reaction line.
    #[test]
    fn scheme_drop_index_counts_items_left_of_the_pointer() {
        let reaction = demo::williamson_ether_synthesis();
        with_figure(&reaction, |layout, top_left| {
            let origin = top_left + layout.scheme_offset;
            let centre: Vec<f32> =
                layout.scheme.items.iter().map(|p| p.rect.translate(origin.to_vec2()).center().x).collect();
            let y = origin.y + layout.scheme.center_line;

            assert_eq!(scheme_drop_index(layout, top_left, Pos2::new(origin.x - 50.0, y)), 0);
            assert_eq!(scheme_drop_index(layout, top_left, Pos2::new(centre[2] + 500.0, y)), 3);
            assert_eq!(scheme_drop_index(layout, top_left, Pos2::new(centre[0] + 1.0, y)), 1);
            assert_eq!(scheme_drop_index(layout, top_left, Pos2::new(centre[1] + 1.0, y)), 2);
        });
    }

    /// The drop-slot → final-index conversion in `show`'s `drag_stopped` handler moves an item
    /// to exactly the gap the caret pointed at, whichever direction it travelled.
    #[test]
    fn dragging_reorders_scheme_items() {
        // Mirror the index math in `ReactionEditor::show`.
        fn drop(scheme: &mut ReactionScheme, from: usize, insert_at: usize) -> Option<usize> {
            let target = if insert_at > from { insert_at - 1 } else { insert_at };
            scheme.move_item(from, target as isize - from as isize)
        }

        // [Structure, Arrow, Structure]
        let mut scheme = demo::williamson_ether_synthesis().scheme;
        // Drag the first structure past the end (slot 3): it lands last.
        assert_eq!(drop(&mut scheme, 0, 3), Some(2));
        assert!(matches!(scheme.items[0], SchemeItem::Arrow(_)));
        assert!(matches!(scheme.items[2], SchemeItem::Structure(_)));
        // Drag it back to the front (slot 0).
        assert_eq!(drop(&mut scheme, 2, 0), Some(0));
        assert!(matches!(scheme.items[0], SchemeItem::Structure(_)));
        assert!(matches!(scheme.items[1], SchemeItem::Arrow(_)));
    }

    // --- Structures on arrow labels ---

    /// A structure can be placed on an arrow's above/below label, read back, hit-tested and
    /// taken off again — and a text box refuses to open on a structure label.
    #[test]
    fn arrow_label_structures_place_hit_and_refuse_the_text_box() {
        let mut scheme = ReactionScheme::new()
            .structure(demo::benzene())
            .arrow(Arrow::new().below("cat."))
            .structure(demo::benzene());

        // Place biphenyl above the arrow (item 1).
        assert!(set_scheme_arrow_structure(&mut scheme, 1, SchemePart::ArrowAbove, demo::biphenyl()));
        assert!(scheme_arrow_structure(&scheme, 1, SchemePart::ArrowAbove).is_some());
        // A non-arrow item, or a non-arrow part, refuses.
        assert!(!set_scheme_arrow_structure(&mut scheme, 0, SchemePart::ArrowAbove, demo::benzene()));
        assert!(!set_scheme_arrow_structure(&mut scheme, 1, SchemePart::Text, demo::benzene()));

        let reaction = Reaction::new(scheme, Analysis::new());
        with_figure(&reaction, |layout, top_left| {
            // The above band now covers the drawn structure, and hit-tests to it.
            let rect = scheme_item_rect(layout, top_left, 1, SchemePart::ArrowAbove).unwrap();
            assert_eq!(
                hit_test(&reaction.scheme, layout, top_left, rect.center()),
                Some(Hit::Scheme { index: 1, part: SchemePart::ArrowAbove })
            );
            // And it is a drop slot the drag code can find.
            assert_eq!(
                arrow_slot_at(&reaction.scheme, layout, top_left, rect.center()),
                Some((1, SchemePart::ArrowAbove))
            );
        });

        // A text edit box opens on the (text) label below, but not on the structure above.
        let mut editor = ReactionEditor::new();
        assert!(!editor.begin_edit(EditTarget::SchemeText { index: 1, part: SchemePart::ArrowAbove }, &reaction));
        assert!(editor.begin_edit(EditTarget::SchemeText { index: 1, part: SchemePart::ArrowBelow }, &reaction));

        // Taking the structure off leaves the slot empty.
        let mut scheme = reaction.scheme;
        let taken = take_scheme_arrow_structure(&mut scheme, 1, SchemePart::ArrowAbove);
        assert!(taken.is_some());
        assert!(scheme_arrow_structure(&scheme, 1, SchemePart::ArrowAbove).is_none());
    }

    /// Dropping a *main-line* structure onto an empty arrow slot moves it off the line and
    /// re-derives the columns; an occupied slot is left untouched.
    #[test]
    fn dragging_a_line_structure_onto_an_arrow_slot_moves_it() {
        // [Structure(phenol), Arrow, Structure(anisole)]
        let mut scheme = demo::williamson_ether_synthesis().scheme;
        // Move the product (item 2) up onto the arrow's above slot.
        let landed = move_line_structure_to_arrow_slot(&mut scheme, 2, 1, SchemePart::ArrowAbove);
        assert_eq!(landed, Some(1), "the arrow keeps index 1 (removed item was to its right)");
        assert_eq!(scheme.items.len(), 2, "the structure left the reaction line");
        assert_eq!(
            MolecularFormula::of(scheme_arrow_structure(&scheme, 1, SchemePart::ArrowAbove).unwrap()).plain(),
            "C7H8O",
            "anisole now rides above the arrow"
        );
        // The slot is occupied now, so a second drop is refused rather than clobbering it.
        assert!(move_line_structure_to_arrow_slot(&mut scheme, 0, 1, SchemePart::ArrowAbove).is_none());
        // A non-structure source, or a non-arrow target, is refused too.
        assert!(move_line_structure_to_arrow_slot(&mut scheme, 1, 1, SchemePart::ArrowBelow).is_none());
    }

    /// Two arrow-label structures swap when one is dropped on the other (the primitives the
    /// drag handler composes for an arrow-label source).
    #[test]
    fn arrow_label_structures_swap_between_slots() {
        let mut scheme = ReactionScheme::new().arrow(Arrow::new());
        set_scheme_arrow_structure(&mut scheme, 0, SchemePart::ArrowAbove, demo::benzene());
        set_scheme_arrow_structure(&mut scheme, 0, SchemePart::ArrowBelow, demo::phenol());

        // Swap above <-> below with the same primitives `drop_into_arrow_slot` uses.
        let src = take_scheme_arrow_structure(&mut scheme, 0, SchemePart::ArrowAbove).unwrap();
        let displaced = take_scheme_arrow_structure(&mut scheme, 0, SchemePart::ArrowBelow);
        place_scheme_arrow_structure(&mut scheme, 0, SchemePart::ArrowBelow, src);
        place_scheme_arrow_structure(&mut scheme, 0, SchemePart::ArrowAbove, displaced.unwrap());

        assert_eq!(
            MolecularFormula::of(scheme_arrow_structure(&scheme, 0, SchemePart::ArrowAbove).unwrap()).plain(),
            "C6H6O",
            "phenol moved up"
        );
        assert_eq!(
            MolecularFormula::of(scheme_arrow_structure(&scheme, 0, SchemePart::ArrowBelow).unwrap()).plain(),
            "C6H6",
            "benzene moved down"
        );
    }

    /// Dropping a main-line structure onto a slot that already holds one swaps them; the line
    /// keeps its length.
    #[test]
    fn dragging_a_line_structure_onto_an_occupied_slot_swaps() {
        // [Structure(phenol), Arrow(above = biphenyl), Structure(anisole)]
        let mut scheme = ReactionScheme::new()
            .structure(demo::phenol())
            .arrow(Arrow::new().above_structure(demo::biphenyl()))
            .structure(demo::anisole());

        assert!(swap_line_structure_with_arrow_slot(&mut scheme, 0, 1, SchemePart::ArrowAbove));
        assert_eq!(scheme.items.len(), 3, "a swap keeps the reaction line's length");
        // The line position now holds biphenyl; the slot holds the (former line) phenol.
        let SchemeItem::Structure(m) = &scheme.items[0] else { panic!("item 0 is a structure") };
        assert_eq!(MolecularFormula::of(m).plain(), "C12H10", "biphenyl came down onto the line");
        assert_eq!(
            MolecularFormula::of(scheme_arrow_structure(&scheme, 1, SchemePart::ArrowAbove).unwrap()).plain(),
            "C6H6O",
            "phenol went up onto the arrow"
        );

        // A text- or empty-occupied slot is not swappable (no structure to trade back).
        let mut text_slot = ReactionScheme::new().structure(demo::phenol()).arrow(Arrow::new().above("cat."));
        assert!(!swap_line_structure_with_arrow_slot(&mut text_slot, 0, 1, SchemePart::ArrowAbove));
        let mut empty_slot = ReactionScheme::new().structure(demo::phenol()).arrow(Arrow::new());
        assert!(!swap_line_structure_with_arrow_slot(&mut empty_slot, 0, 1, SchemePart::ArrowAbove));
        // A non-structure source is refused too.
        assert!(!swap_line_structure_with_arrow_slot(&mut scheme, 1, 1, SchemePart::ArrowAbove));
    }

    /// Dragging a structure off an arrow band back onto the reaction line inserts it as a
    /// main-line structure and empties the band.
    #[test]
    fn dragging_an_arrow_structure_onto_the_line_inserts_it() {
        // [Structure(phenol), Arrow(above = biphenyl), Structure(anisole)]
        let mut scheme = ReactionScheme::new()
            .structure(demo::phenol())
            .arrow(Arrow::new().above_structure(demo::biphenyl()))
            .structure(demo::anisole());

        // Drop biphenyl back onto the line at slot 3 (after anisole).
        let landed = move_arrow_structure_to_line(&mut scheme, 1, SchemePart::ArrowAbove, 3);
        assert_eq!(landed, Some(3));
        assert_eq!(scheme.items.len(), 4, "the structure rejoined the line");
        let SchemeItem::Structure(m) = &scheme.items[3] else { panic!("item 3 is a structure") };
        assert_eq!(MolecularFormula::of(m).plain(), "C12H10");
        // The band is empty now.
        assert!(scheme_arrow_structure(&scheme, 1, SchemePart::ArrowAbove).is_none());
        let SchemeItem::Arrow(a) = &scheme.items[1] else { panic!("item 1 is the arrow") };
        assert!(a.above.is_empty(), "the arrow band is back to empty");

        // An empty (or text) band yields nothing to move.
        assert!(move_arrow_structure_to_line(&mut scheme, 1, SchemePart::ArrowAbove, 0).is_none());
    }

    /// After biphenyl and phenol trade places, re-syncing re-derives each column from the
    /// structure now standing there.
    #[test]
    fn swapping_keeps_reactant_columns_aligned() {
        use crate::reaction::model::{Product, Reactant};
        let scheme = ReactionScheme::new()
            .structure(demo::phenol())
            .arrow(Arrow::new().above_structure(demo::biphenyl()))
            .structure(demo::anisole());
        let analysis = Analysis::new()
            .reactant(Reactant::new(demo::phenol()).limiting().sample_mass(Mass::grams(1.0)))
            .reactant(Reactant::new(demo::benzene()).equivalents(1.0)) // the arrow reagent's column
            .product(Product::new(demo::anisole()));
        let mut reaction = Reaction::new(scheme, analysis);
        reaction.sync_structures_from_scheme();
        assert_eq!(reaction.analysis.compute().reactants[1].formula.plain(), "C12H10");

        assert!(swap_line_structure_with_arrow_slot(&mut reaction.scheme, 0, 1, SchemePart::ArrowAbove));
        reaction.sync_structures_from_scheme();
        let a = reaction.analysis.compute();
        assert_eq!(a.reactants[0].formula.plain(), "C12H10", "biphenyl now on the line, column 0");
        assert_eq!(a.reactants[1].formula.plain(), "C6H6O", "phenol now over the arrow, column 1");
    }

    // --- Structure ids travel with their structure ---

    use crate::reaction::StructureId;
    const ABOVE: SchemePart = SchemePart::ArrowAbove;
    const BELOW: SchemePart = SchemePart::ArrowBelow;

    /// Where the structure with `id` sits: a main-line item (`part: Structure`) or an arrow band.
    fn find_scheme_structure(scheme: &ReactionScheme, id: StructureId) -> Option<Hit> {
        scheme.items.iter().enumerate().find_map(|(index, item)| match item {
            SchemeItem::Structure(s) if s.id() == id => Some(Hit::Scheme { index, part: SchemePart::Structure }),
            SchemeItem::Arrow(a) => [(ABOVE, &a.above), (BELOW, &a.below)]
                .into_iter()
                .find(|(_, l)| matches!(l, ArrowLabel::Structure(s) if s.id() == id))
                .map(|(part, _)| Hit::Scheme { index, part }),
            _ => None,
        })
    }

    fn on_line(index: usize) -> Option<Hit> {
        Some(Hit::Scheme { index, part: SchemePart::Structure })
    }

    fn on_band(index: usize, part: SchemePart) -> Option<Hit> {
        Some(Hit::Scheme { index, part })
    }

    fn line_id(scheme: &ReactionScheme, index: usize) -> StructureId {
        match &scheme.items[index] {
            SchemeItem::Structure(s) => s.id(),
            other => panic!("item {index} is not a structure: {other:?}"),
        }
    }

    fn slot_id(scheme: &ReactionScheme, index: usize, part: SchemePart) -> StructureId {
        match arrow_label(scheme, index, part) {
            Some(ArrowLabel::Structure(s)) => s.id(),
            other => panic!("({index}, {part:?}) holds no structure: {other:?}"),
        }
    }

    /// [Structure(phenol), Arrow(above = biphenyl, below = benzene), Structure(anisole)]
    fn id_scheme() -> ReactionScheme {
        ReactionScheme::new()
            .structure(demo::phenol())
            .arrow(Arrow::new().above_structure(demo::biphenyl()).below_structure(demo::benzene()))
            .structure(demo::anisole())
    }

    #[test]
    fn ids_follow_a_reorder_along_the_line() {
        let mut scheme = id_scheme();
        let (phenol, anisole) = (line_id(&scheme, 0), line_id(&scheme, 2));
        assert_eq!(scheme.move_item(2, -2), Some(0));
        assert_eq!(find_scheme_structure(&scheme, anisole), on_line(0));
        assert_eq!(find_scheme_structure(&scheme, phenol), on_line(1));
    }

    #[test]
    fn ids_follow_a_line_structure_onto_an_empty_slot() {
        let mut scheme = id_scheme();
        let anisole = line_id(&scheme, 2);
        take_scheme_arrow_structure(&mut scheme, 1, ABOVE);
        assert_eq!(move_line_structure_to_arrow_slot(&mut scheme, 2, 1, ABOVE), Some(1));
        assert_eq!(find_scheme_structure(&scheme, anisole), on_band(1, ABOVE));
        assert!(scheme_arrow_structure(&scheme, 1, ABOVE).unwrap() == &demo::anisole());
    }

    /// A target that is not an arrow band is refused before the structure leaves the line.
    #[test]
    fn a_line_structure_is_not_lost_on_a_non_band_target() {
        let mut scheme = id_scheme();
        let phenol = line_id(&scheme, 0);
        assert_eq!(move_line_structure_to_arrow_slot(&mut scheme, 0, 1, SchemePart::Text), None);
        assert_eq!(find_scheme_structure(&scheme, phenol), on_line(0));
        assert_eq!(scheme.items.len(), 3);
    }

    #[test]
    fn ids_follow_a_line_slot_swap() {
        let mut scheme = id_scheme();
        let (phenol, biphenyl) = (line_id(&scheme, 0), slot_id(&scheme, 1, ABOVE));
        assert!(swap_line_structure_with_arrow_slot(&mut scheme, 0, 1, ABOVE));
        assert_eq!(find_scheme_structure(&scheme, phenol), on_band(1, ABOVE));
        assert_eq!(find_scheme_structure(&scheme, biphenyl), on_line(0));
    }

    #[test]
    fn ids_follow_an_arrow_structure_back_onto_the_line() {
        let mut scheme = id_scheme();
        let benzene = slot_id(&scheme, 1, BELOW);
        assert_eq!(move_arrow_structure_to_line(&mut scheme, 1, BELOW, 3), Some(3));
        assert_eq!(find_scheme_structure(&scheme, benzene), on_line(3));
        // `take` hands the structure back with its id.
        let biphenyl = slot_id(&scheme, 1, ABOVE);
        let taken = take_scheme_arrow_structure(&mut scheme, 1, ABOVE).unwrap();
        assert_eq!(taken.id(), biphenyl);
        assert!(place_scheme_arrow_structure(&mut scheme, 1, BELOW, taken));
        assert_eq!(find_scheme_structure(&scheme, biphenyl), on_band(1, BELOW));
    }

    /// Slot to slot through the drag handler: a swap of two occupied bands, then a move onto an
    /// empty one.
    #[test]
    fn ids_follow_a_slot_to_slot_drop() {
        let mut reaction = Reaction::new(id_scheme(), Analysis::new());
        let mut editor = ReactionEditor::new();
        let above = slot_id(&reaction.scheme, 1, ABOVE);
        let below = slot_id(&reaction.scheme, 1, BELOW);
        let source = DragSource::ArrowLabel { index: 1, part: ABOVE };

        editor.drop_into_arrow_slot(&mut reaction, source, 1, BELOW);
        assert_eq!(find_scheme_structure(&reaction.scheme, above), on_band(1, BELOW));
        assert_eq!(find_scheme_structure(&reaction.scheme, below), on_band(1, ABOVE));

        // Empty the above band, then drop the below structure onto it.
        let taken = take_scheme_arrow_structure(&mut reaction.scheme, 1, ABOVE).unwrap();
        assert_eq!(taken.id(), below);
        let source = DragSource::ArrowLabel { index: 1, part: BELOW };
        editor.drop_into_arrow_slot(&mut reaction, source, 1, ABOVE);
        assert_eq!(find_scheme_structure(&reaction.scheme, above), on_band(1, ABOVE));
        assert!(arrow_label(&reaction.scheme, 1, BELOW).unwrap().is_empty());

        // A target that is not a band leaves the source where it was.
        let source = DragSource::ArrowLabel { index: 1, part: ABOVE };
        editor.drop_into_arrow_slot(&mut reaction, source, 0, BELOW);
        assert_eq!(find_scheme_structure(&reaction.scheme, above), on_band(1, ABOVE));
    }

    /// The drag handler's line-to-slot paths keep ids too (move onto an empty band, swap with an
    /// occupied one).
    #[test]
    fn ids_follow_a_line_to_slot_drop() {
        let mut reaction = Reaction::new(id_scheme(), Analysis::new());
        let mut editor = ReactionEditor::new();
        let phenol = line_id(&reaction.scheme, 0);
        let biphenyl = slot_id(&reaction.scheme, 1, ABOVE);
        editor.drop_into_arrow_slot(&mut reaction, DragSource::Item(0), 1, ABOVE);
        assert_eq!(find_scheme_structure(&reaction.scheme, phenol), on_band(1, ABOVE));
        assert_eq!(find_scheme_structure(&reaction.scheme, biphenyl), on_line(0));

        take_scheme_arrow_structure(&mut reaction.scheme, 1, BELOW);
        let anisole = line_id(&reaction.scheme, 2);
        editor.drop_into_arrow_slot(&mut reaction, DragSource::Item(2), 1, BELOW);
        assert_eq!(find_scheme_structure(&reaction.scheme, anisole), on_band(1, BELOW));
    }

    /// Redrawing a structure keeps its id; a band that held text or nothing gets a fresh one.
    #[test]
    fn replacing_a_structure_keeps_its_id() {
        let mut reaction = Reaction::new(id_scheme(), Analysis::new());
        let phenol = line_id(&reaction.scheme, 0);
        assert!(reaction.set_scheme_structure(0, demo::anisole()));
        assert_eq!(line_id(&reaction.scheme, 0), phenol);
        assert!(matches!(&reaction.scheme.items[0], SchemeItem::Structure(s) if *s == demo::anisole()));

        let biphenyl = slot_id(&reaction.scheme, 1, ABOVE);
        assert!(reaction.set_scheme_arrow_structure(1, ABOVE, demo::phenol()));
        assert_eq!(slot_id(&reaction.scheme, 1, ABOVE), biphenyl);
        assert!(scheme_arrow_structure(&reaction.scheme, 1, ABOVE).unwrap() == &demo::phenol());

        // An empty band gets a brand-new structure.
        take_scheme_arrow_structure(&mut reaction.scheme, 1, BELOW);
        assert!(set_scheme_arrow_structure(&mut reaction.scheme, 1, BELOW, demo::benzene()));
        let fresh = slot_id(&reaction.scheme, 1, BELOW);
        assert_ne!(fresh, biphenyl);
        assert_ne!(fresh, phenol);
    }

    #[test]
    fn adding_the_same_molecule_twice_gives_two_ids() {
        let mut scheme = ReactionScheme::new();
        let a = scheme.add(SchemeItem::Structure(demo::phenol().into()));
        let b = scheme.add(SchemeItem::Structure(demo::phenol().into()));
        assert_ne!(line_id(&scheme, a), line_id(&scheme, b));
    }

    // --- The widget ---

    /// The whole edit cycle without a window: open a box on a cell, type, commit — and the
    /// derived cells follow.
    #[test]
    fn the_edit_box_commits_and_recomputes() {
        let mut reaction = demo::williamson_ether_synthesis();
        let mut editor = ReactionEditor::new();
        let cell = CellRef::new(BlockKind::Products, 0, 6); // Measured Mass

        assert!(editor.begin_edit(EditTarget::Cell(cell), &reaction));
        assert_eq!(editor.editing().map(|(_, t)| t), Some("0.7g"));

        editor.set_edit_text("1.00g");
        editor.commit_edit(&mut reaction).unwrap();
        assert!(editor.editing().is_none(), "a good value closes the box");
        assert_eq!(reaction.analysis.products[0].measured_mass.map(Mass::as_grams), Some(1.0));
        let a = reaction.analysis.compute();
        assert_eq!(format_percent(a.products[0].percent_yield.unwrap().value).joined(), "87.03%");

        // Blank sends the cell back to "not entered".
        assert!(editor.begin_edit(EditTarget::Cell(cell), &reaction));
        editor.set_edit_text("");
        editor.commit_edit(&mut reaction).unwrap();
        assert!(reaction.analysis.products[0].measured_mass.is_none());
        assert!(reaction.analysis.compute().products[0].percent_yield.is_none());

        // Read-only cells refuse to open.
        assert!(!editor.begin_edit(EditTarget::Cell(CellRef::new(BlockKind::Products, 0, 10)), &reaction));
        assert!(!editor.begin_edit(EditTarget::Cell(CellRef::new(BlockKind::Reactants, 0, 2)), &reaction));
        assert!(!editor.begin_edit(EditTarget::SchemeText { index: 0, part: SchemePart::Structure }, &reaction));
    }

    /// Committing an untouched box writes back exactly the entered value, unrounded.
    #[test]
    fn an_untouched_box_leaves_the_entry_exactly_as_it_was() {
        let mut reaction = demo::williamson_ether_synthesis();
        reaction.analysis.reactants[0].equivalents = Some(0.004);
        reaction.analysis.reactants[0].sample_mass = Some(Mass::grams(1.2345));
        reaction.analysis.reactants[0].molarity = Some(0.004);
        reaction.analysis.reactants[0].density = Some(0.789);
        reaction.analysis.reactants[0].volume = Some(0.125);
        reaction.analysis.reactants[0].percent_weight = Some(99.995);
        reaction.analysis.products[0].equivalents = Some(1.125);
        reaction.analysis.products[0].percent_completion = Some(87.125);
        reaction.analysis.products[0].measured_mass = Some(Mass::grams(0.7));
        reaction.analysis.products[0].purity = Some(1.0 / 3.0);
        let before = reaction.analysis.clone();

        let mut editor = ReactionEditor::new();
        for (block, row) in [
            (BlockKind::Reactants, 3),
            (BlockKind::Reactants, 4),
            (BlockKind::Reactants, 5),
            (BlockKind::Reactants, 6),
            (BlockKind::Reactants, 7),
            (BlockKind::Reactants, 8),
            (BlockKind::Products, 2),
            (BlockKind::Products, 3),
            (BlockKind::Products, 6),
            (BlockKind::Products, 7),
        ] {
            let cell = CellRef::new(block, 0, row);
            assert!(editor.begin_edit(EditTarget::Cell(cell), &reaction));
            editor
                .commit_edit(&mut reaction)
                .unwrap_or_else(|e| panic!("{block:?} row {row}: untouched box rejected: {e}"));
        }
        assert_eq!(reaction.analysis.reactants[0].equivalents, before.reactants[0].equivalents);
        assert_eq!(reaction.analysis.reactants[0].sample_mass, before.reactants[0].sample_mass);
        assert_eq!(reaction.analysis.reactants[0].percent_weight, before.reactants[0].percent_weight);
        assert_eq!(reaction.analysis.reactants[0].molarity, before.reactants[0].molarity);
        assert_eq!(reaction.analysis.reactants[0].density, before.reactants[0].density);
        assert_eq!(reaction.analysis.reactants[0].volume, before.reactants[0].volume);
        assert_eq!(reaction.analysis.products[0].equivalents, before.products[0].equivalents);
        assert_eq!(reaction.analysis.products[0].percent_completion, before.products[0].percent_completion);
        assert_eq!(reaction.analysis.products[0].measured_mass, before.products[0].measured_mass);
        assert_eq!(reaction.analysis.products[0].purity, before.products[0].purity);
    }

    /// A rejected value keeps the box open with the offending text and writes nothing.
    #[test]
    fn a_rejected_value_keeps_the_box_open() {
        let mut reaction = demo::williamson_ether_synthesis();
        let mut editor = ReactionEditor::new();
        let cell = CellRef::new(BlockKind::Reactants, 0, 4);

        editor.begin_edit(EditTarget::Cell(cell), &reaction);
        editor.set_edit_text("two grams");
        assert_eq!(editor.commit_edit(&mut reaction), Err(ParseError::NotANumber));
        assert_eq!(editor.editing().map(|(_, t)| t), Some("two grams"));
        assert_eq!(editor.error(), Some("not a number"));
        assert_eq!(
            reaction.analysis.reactants[0].sample_mass.map(Mass::as_grams),
            Some(1.0),
            "the old value is untouched"
        );

        // Fixing it commits and clears the message.
        editor.set_edit_text("2g");
        editor.commit_edit(&mut reaction).unwrap();
        assert!(editor.editing().is_none());
        assert_eq!(editor.error(), None);
        assert_eq!(reaction.analysis.reactants[0].sample_mass.map(Mass::as_grams), Some(2.0));

        // Escape abandons a bad value without writing it.
        editor.begin_edit(EditTarget::Cell(cell), &reaction);
        editor.set_edit_text("-5g");
        editor.cancel_edit();
        assert_eq!(reaction.analysis.reactants[0].sample_mass.map(Mass::as_grams), Some(2.0));
    }

    /// Editing an arrow label through the box parses its markup.
    #[test]
    fn the_edit_box_writes_scheme_text() {
        let mut reaction = demo::williamson_ether_synthesis();
        let mut editor = ReactionEditor::new();
        let target = EditTarget::SchemeText { index: 1, part: SchemePart::ArrowAbove };

        assert!(editor.begin_edit(target, &reaction));
        assert_eq!(editor.editing().map(|(_, t)| t), Some("MeI"));
        editor.set_edit_text("Me_2SO_4");
        editor.commit_edit(&mut reaction).unwrap();
        let SchemeItem::Arrow(arrow) = &reaction.scheme.items[1] else { panic!("item 1 is the arrow") };
        let above = arrow.above.as_text().expect("the label above is text");
        assert_eq!(above.spans.iter().map(|s| s.text.as_str()).collect::<String>(), "Me2SO4");
    }

    /// Deleting the selection: a main-line structure takes its column, a band structure leaves
    /// its band, and a text band or a cell deletes nothing.
    #[test]
    fn delete_selected_removes_the_selected_structure() {
        let mut reaction = Reaction::from_scheme(
            ReactionScheme::new()
                .structure(demo::phenol())
                .plus()
                .structure(demo::benzene())
                .arrow(Arrow::new().above_structure(demo::methyl_iodide()).below("K_2CO_3"))
                .structure(demo::anisole()),
        );
        let formulas = |r: &Reaction| -> Vec<String> {
            r.analysis.compute().reactants.iter().map(|c| c.formula.plain()).collect()
        };
        assert_eq!(formulas(&reaction), ["C6H6O", "C6H6", "CH3I", "CK2O3"]);
        let mut editor = ReactionEditor::new();

        // Nothing selected, or a cell: nothing to delete.
        assert!(!editor.delete_selected(&mut reaction));
        editor.select(Some(Hit::Cell(CellRef::new(BlockKind::Reactants, 0, 0))));
        assert!(!editor.delete_selected(&mut reaction));

        // The benzene on the line (item 2).
        editor.select(Some(Hit::Scheme { index: 2, part: SchemePart::Structure }));
        assert!(editor.delete_selected(&mut reaction));
        assert_eq!(reaction.scheme.items.len(), 4);
        assert_eq!(formulas(&reaction), ["C6H6O", "CH3I", "CK2O3"]);
        assert_eq!(editor.selection(), None);
        assert!(editor.take_scheme_rearranged());

        // The MeI above the arrow (now item 2): the band empties, the arrow stays.
        editor.select(Some(Hit::Scheme { index: 2, part: SchemePart::ArrowAbove }));
        assert!(editor.delete_selected(&mut reaction));
        assert!(matches!(&reaction.scheme.items[2], SchemeItem::Arrow(a) if a.above.is_empty()));
        assert_eq!(formulas(&reaction), ["C6H6O", "CK2O3"]);

        // The text band below it is not deleted by the key.
        editor.select(Some(Hit::Scheme { index: 2, part: SchemePart::ArrowBelow }));
        assert!(!editor.delete_selected(&mut reaction));
        assert_eq!(formulas(&reaction), ["C6H6O", "CK2O3"]);

        // A `+` goes like a structure.
        editor.select(Some(Hit::Scheme { index: 1, part: SchemePart::Plus }));
        assert!(editor.delete_selected(&mut reaction));
        assert!(matches!(reaction.scheme.items[1], SchemeItem::Arrow(_)));
    }

    /// Through the widget: click a structure, press Delete, and it is gone. A press elsewhere
    /// first disarms the key.
    #[test]
    fn delete_key_removes_the_clicked_structure() {
        let mut reaction = Reaction::from_scheme(
            ReactionScheme::new()
                .structure(demo::phenol())
                .plus()
                .structure(demo::benzene())
                .arrow(Arrow::new())
                .structure(demo::anisole()),
        );
        let mut editor = ReactionEditor::new();
        let ctx = egui::Context::default();
        let run = |editor: &mut ReactionEditor, reaction: &mut Reaction, events: Vec<egui::Event>| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, Vec2::new(1400.0, 900.0))),
                events,
                ..Default::default()
            };
            let mut layout = None;
            let _ = crate::testkit::run_ui(&ctx, input, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let top_left = ui.next_widget_position();
                    layout = Some((editor.view.measure(ui.painter(), reaction), top_left));
                    editor.show(ui, reaction);
                });
            });
            layout.unwrap()
        };
        let key = |key: egui::Key| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let press = |pos: Pos2, pressed: bool| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };

        let (layout, top_left) = run(&mut editor, &mut reaction, vec![]);
        let benzene = scheme_item_rect(&layout, top_left, 2, SchemePart::Structure).unwrap().center();

        // A press elsewhere first: the key does nothing.
        let away = Pos2::new(1390.0, 890.0);
        run(&mut editor, &mut reaction, vec![egui::Event::PointerMoved(benzene)]);
        run(&mut editor, &mut reaction, vec![press(benzene, true), press(benzene, false)]);
        assert_eq!(editor.selection(), Some(Hit::Scheme { index: 2, part: SchemePart::Structure }));
        run(&mut editor, &mut reaction, vec![egui::Event::PointerMoved(away), press(away, true), press(away, false)]);
        editor.select(Some(Hit::Scheme { index: 2, part: SchemePart::Structure }));
        run(&mut editor, &mut reaction, vec![key(egui::Key::Delete)]);
        assert_eq!(reaction.scheme.items.len(), 5, "disarmed by the press elsewhere");

        // Click the benzene, then Backspace: gone, and its column with it.
        run(&mut editor, &mut reaction, vec![egui::Event::PointerMoved(benzene)]);
        run(&mut editor, &mut reaction, vec![press(benzene, true), press(benzene, false)]);
        run(&mut editor, &mut reaction, vec![key(egui::Key::Backspace)]);
        assert_eq!(reaction.scheme.items.len(), 4);
        let formulas: Vec<String> = reaction.analysis.compute().reactants.iter().map(|c| c.formula.plain()).collect();
        assert_eq!(formulas, ["C6H6O"]);
    }

    /// Committing arrow text regenerates the table: a formula typed over the arrow gets its
    /// column straight away.
    #[test]
    fn committing_arrow_text_adds_its_reagent_column() {
        let mut reaction = demo::williamson_ether_synthesis();
        let mut editor = ReactionEditor::new();
        let target = EditTarget::SchemeText { index: 1, part: SchemePart::ArrowAbove };

        assert!(editor.begin_edit(target, &reaction));
        editor.set_edit_text("MeI, NaH");
        editor.commit_edit(&mut reaction).unwrap();
        let formulas: Vec<String> = reaction.analysis.compute().reactants.iter().map(|r| r.formula.plain()).collect();
        // NaH is written above the arrow, K₂CO₃ below it: scheme order puts NaH first.
        assert_eq!(formulas, ["C6H6O", "CH3I", "HNa", "CK2O3"]);
    }

    /// Clicking a drawn cell opens the box on *that* cell; a computed one only selects.
    #[test]
    fn clicking_the_drawn_figure_opens_the_box_on_that_cell() {
        let mut reaction = demo::williamson_ether_synthesis();
        let mut editor = ReactionEditor::new();
        let ctx = egui::Context::default();

        /// One frame of the editor, returning the measured layout and the corner it was drawn
        /// at.
        fn frame(
            ctx: &egui::Context,
            editor: &mut ReactionEditor,
            reaction: &mut Reaction,
            events: Vec<egui::Event>,
        ) -> (FigureLayout, Pos2) {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1400.0, 900.0))),
                events,
                focused: true,
                ..Default::default()
            };
            let mut view = ReactionView::new();
            let mut figure = None;
            let _ = crate::testkit::run_ui(ctx, raw, |ui| {
                // Measure the same figure the editor is about to draw, with the same fonts.
                let layout = view.measure(ui.painter(), reaction);
                let origin = editor.show(ui, reaction).rect.min;
                figure = Some((layout, origin));
            });
            figure.expect("the closure runs exactly once")
        }

        /// Move onto `target`, then press and release there. The move needs a frame of its own:
        /// egui resolves a click against a widget rect it has already seen.
        fn click_at(ctx: &egui::Context, editor: &mut ReactionEditor, reaction: &mut Reaction, target: Pos2) {
            let button = |pressed| egui::Event::PointerButton {
                pos: target,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            };
            frame(ctx, editor, reaction, vec![egui::Event::PointerMoved(target)]);
            frame(ctx, editor, reaction, vec![button(true), button(false)]);
        }

        let (layout, origin) = frame(&ctx, &mut editor, &mut reaction, Vec::new());
        let cell = CellRef::new(BlockKind::Reactants, 1, 3); // MeI, Equivalents
        click_at(&ctx, &mut editor, &mut reaction, cell_rect(&layout, origin, cell).unwrap().center());
        assert_eq!(editor.selection(), Some(Hit::Cell(cell)));
        assert_eq!(
            editor.editing().map(|(t, text)| (t, text.to_string())),
            Some((EditTarget::Cell(cell), "1.1".to_string())),
            "clicking Equivalents opens it seeded with what is entered there"
        );

        // Straight on to a computed cell: the open box must not swallow the click.
        let moles = CellRef::new(BlockKind::Reactants, 1, 9);
        click_at(&ctx, &mut editor, &mut reaction, cell_rect(&layout, origin, moles).unwrap().center());
        assert_eq!(editor.selection(), Some(Hit::Cell(moles)));
        assert!(editor.editing().is_none(), "Reactant Moles is computed");
    }

    /// A drag that reorders the scheme is reported to the host exactly once; a plain click
    /// reports nothing.
    #[test]
    fn a_drag_reorder_is_reported_to_the_host() {
        let mut reaction = demo::williamson_ether_synthesis();
        let mut editor = ReactionEditor::new();
        let ctx = egui::Context::default();

        fn frame(
            ctx: &egui::Context,
            editor: &mut ReactionEditor,
            reaction: &mut Reaction,
            events: Vec<egui::Event>,
        ) -> (FigureLayout, Pos2) {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1400.0, 900.0))),
                events,
                focused: true,
                ..Default::default()
            };
            let mut view = ReactionView::new();
            let mut figure = None;
            let _ = crate::testkit::run_ui(ctx, raw, |ui| {
                let layout = view.measure(ui.painter(), reaction);
                let origin = editor.show(ui, reaction).rect.min;
                figure = Some((layout, origin));
            });
            figure.expect("the closure runs exactly once")
        }
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };

        let (layout, origin) = frame(&ctx, &mut editor, &mut reaction, Vec::new());
        let first = scheme_item_rect(&layout, origin, 0, SchemePart::Structure).unwrap();
        let last = scheme_item_rect(&layout, origin, 2, SchemePart::Structure).unwrap();
        let (phenol, anisole) = (line_id(&reaction.scheme, 0), line_id(&reaction.scheme, 2));

        // A click on a structure selects it but leaves the scheme as it was.
        let start = last.center();
        frame(&ctx, &mut editor, &mut reaction, vec![egui::Event::PointerMoved(start)]);
        frame(&ctx, &mut editor, &mut reaction, vec![button(start, true), button(start, false)]);
        assert!(!editor.take_scheme_rearranged(), "a click does not rearrange the scheme");

        // Drag the product (anisole) to the far left, ahead of phenol.
        let end = Pos2::new(first.min.x + 2.0, first.center().y);
        // egui picks the item up at wherever the pointer is when it first crosses the drag
        // threshold, so nudge it off the press point while still over the product.
        let nudge = start + Vec2::new(-12.0, 0.0);
        frame(&ctx, &mut editor, &mut reaction, vec![button(start, true)]);
        frame(&ctx, &mut editor, &mut reaction, vec![egui::Event::PointerMoved(nudge)]);
        frame(&ctx, &mut editor, &mut reaction, vec![egui::Event::PointerMoved(end)]);
        assert!(editor.is_dragging(), "the press-and-move picked the product up");
        frame(&ctx, &mut editor, &mut reaction, vec![button(end, false)]);

        assert!(!editor.is_dragging());
        assert!(
            matches!(&reaction.scheme.items[0], SchemeItem::Structure(m) if *m == demo::anisole()),
            "the drag moved anisole to the front"
        );
        // Each structure took its id along.
        assert_eq!(line_id(&reaction.scheme, 0), anisole);
        assert_eq!(find_scheme_structure(&reaction.scheme, phenol), on_line(1));
        assert!(editor.take_scheme_rearranged(), "the reorder is reported");
        assert!(!editor.take_scheme_rearranged(), "and only once");
    }

    /// Only a dragged *structure* is offered an arrow slot; a `+` or the arrow itself passing
    /// over a band is still a reorder.
    #[test]
    fn only_a_dragged_structure_targets_an_arrow_slot() {
        fn frame(
            ctx: &egui::Context,
            editor: &mut ReactionEditor,
            reaction: &mut Reaction,
            events: Vec<egui::Event>,
        ) -> (FigureLayout, Pos2) {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1400.0, 900.0))),
                events,
                focused: true,
                ..Default::default()
            };
            let mut view = ReactionView::new();
            let mut figure = None;
            let _ = crate::testkit::run_ui(ctx, raw, |ui| {
                let layout = view.measure(ui.painter(), reaction);
                let origin = editor.show(ui, reaction).rect.min;
                figure = Some((layout, origin));
            });
            figure.expect("the closure runs exactly once")
        }
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        /// Press at `start`, cross the drag threshold at `nudge`, move to `end`, and return
        /// the slot the drag is targeting there (before letting go).
        fn drag_to(
            ctx: &egui::Context,
            editor: &mut ReactionEditor,
            reaction: &mut Reaction,
            start: Pos2,
            nudge: Pos2,
            end: Pos2,
        ) -> Option<(usize, SchemePart)> {
            let button = |pos, pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            };
            frame(ctx, editor, reaction, vec![egui::Event::PointerMoved(start)]);
            frame(ctx, editor, reaction, vec![button(start, true)]);
            frame(ctx, editor, reaction, vec![egui::Event::PointerMoved(nudge)]);
            frame(ctx, editor, reaction, vec![egui::Event::PointerMoved(end)]);
            assert!(editor.is_dragging(), "the press-and-move picked the item up");
            editor.drag.and_then(|d| d.to_slot)
        }
        let scheme = || {
            ReactionScheme::new()
                .structure(demo::phenol())
                .plus()
                .structure(demo::benzene())
                .arrow(Arrow::new())
                .structure(demo::anisole())
        };

        // A `+` dragged over the arrow's empty above band: no slot, and the drop reorders.
        let mut reaction = Reaction::new(scheme(), Analysis::new());
        let mut editor = ReactionEditor::new();
        let ctx = egui::Context::default();
        let (layout, origin) = frame(&ctx, &mut editor, &mut reaction, Vec::new());
        let plus = scheme_item_rect(&layout, origin, 1, SchemePart::Plus).unwrap();
        let band = scheme_item_rect(&layout, origin, 3, SchemePart::ArrowAbove).unwrap();
        // Just right of the arrow's centre, so four items sit left of the pointer.
        let end = band.center() + Vec2::new(4.0, 0.0);
        assert_eq!(scheme_drop_index(&layout, origin, end), 4);
        let start = plus.left_center() + Vec2::new(1.0, 0.0);
        let nudge = plus.right_center() - Vec2::new(1.0, 0.0);
        let to_slot = drag_to(&ctx, &mut editor, &mut reaction, start, nudge, end);
        assert_eq!(to_slot, None, "a `+` is not offered the arrow slot");
        frame(&ctx, &mut editor, &mut reaction, vec![button(end, false)]);
        assert!(!editor.is_dragging());
        assert!(matches!(reaction.scheme.items[3], SchemeItem::Plus), "the `+` reordered to just after the arrow");
        let SchemeItem::Arrow(a) = &reaction.scheme.items[2] else { panic!("item 2 is the arrow") };
        assert!(a.above.is_empty(), "the band was left alone");
        assert!(editor.take_scheme_rearranged(), "the reorder is reported");

        // The arrow itself, picked up by its own empty above band and held there: its own band
        // is not a drop target, and letting go in place moves nothing.
        let mut reaction = Reaction::new(scheme(), Analysis::new());
        let mut editor = ReactionEditor::new();
        let ctx = egui::Context::default();
        let (layout, origin) = frame(&ctx, &mut editor, &mut reaction, Vec::new());
        let band = scheme_item_rect(&layout, origin, 3, SchemePart::ArrowAbove).unwrap();
        let start = band.center() - Vec2::new(10.0, 0.0);
        let end = band.center() - Vec2::new(1.0, 0.0);
        let to_slot = drag_to(&ctx, &mut editor, &mut reaction, start, end, end);
        assert_eq!(to_slot, None, "the arrow is not offered its own band");
        frame(&ctx, &mut editor, &mut reaction, vec![button(end, false)]);
        assert_eq!(reaction.scheme.items.len(), 5);
        assert!(matches!(reaction.scheme.items[1], SchemeItem::Plus), "nothing moved");
        let SchemeItem::Arrow(a) = &reaction.scheme.items[3] else { panic!("item 3 is the arrow") };
        assert!(a.above.is_empty() && a.below.is_empty(), "the bands were left alone");
        assert!(!editor.take_scheme_rearranged(), "dropped back in place");

        // A structure over the same band still targets it, and lands on it.
        let mut reaction = Reaction::new(scheme(), Analysis::new());
        let mut editor = ReactionEditor::new();
        let ctx = egui::Context::default();
        let (layout, origin) = frame(&ctx, &mut editor, &mut reaction, Vec::new());
        let benzene = scheme_item_rect(&layout, origin, 2, SchemePart::Structure).unwrap();
        let band = scheme_item_rect(&layout, origin, 3, SchemePart::ArrowAbove).unwrap();
        let start = benzene.center();
        let to_slot = drag_to(&ctx, &mut editor, &mut reaction, start, start + Vec2::new(12.0, 0.0), band.center());
        assert_eq!(to_slot, Some((3, SchemePart::ArrowAbove)));
        frame(&ctx, &mut editor, &mut reaction, vec![button(band.center(), false)]);
        assert!(
            scheme_arrow_structure(&reaction.scheme, 2, SchemePart::ArrowAbove).is_some_and(|m| *m == demo::benzene()),
            "benzene now rides above the arrow"
        );
        assert!(editor.take_scheme_rearranged());
    }

    /// After a drag, the selection names the landed item with the part [`hit_test`] gives it
    /// (a `+` as `Plus`), not as a `Structure`.
    #[test]
    fn a_drag_reorder_selects_the_landed_item_by_its_kind() {
        fn frame(
            ctx: &egui::Context,
            editor: &mut ReactionEditor,
            reaction: &mut Reaction,
            events: Vec<egui::Event>,
        ) -> (FigureLayout, Pos2) {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1400.0, 900.0))),
                events,
                focused: true,
                ..Default::default()
            };
            let mut view = ReactionView::new();
            let mut figure = None;
            let _ = crate::testkit::run_ui(ctx, raw, |ui| {
                let layout = view.measure(ui.painter(), reaction);
                let origin = editor.show(ui, reaction).rect.min;
                figure = Some((layout, origin));
            });
            figure.expect("the closure runs exactly once")
        }
        /// Press at `start`, cross the drag threshold at `nudge`, let go at `end`.
        fn drag(
            ctx: &egui::Context,
            editor: &mut ReactionEditor,
            reaction: &mut Reaction,
            start: Pos2,
            nudge: Pos2,
            end: Pos2,
        ) {
            let button = |pos, pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            };
            frame(ctx, editor, reaction, vec![egui::Event::PointerMoved(start)]);
            frame(ctx, editor, reaction, vec![button(start, true)]);
            frame(ctx, editor, reaction, vec![egui::Event::PointerMoved(nudge)]);
            frame(ctx, editor, reaction, vec![egui::Event::PointerMoved(end)]);
            assert!(editor.is_dragging(), "the press-and-move picked the item up");
            frame(ctx, editor, reaction, vec![button(end, false)]);
            assert!(!editor.is_dragging());
        }
        // phenol + benzene → anisole  heat
        let scheme = || {
            ReactionScheme::new()
                .structure(demo::phenol())
                .plus()
                .structure(demo::benzene())
                .arrow(Arrow::new())
                .structure(demo::anisole())
                .text("heat")
        };

        // The `+` dragged to the front of the line.
        let mut reaction = Reaction::new(scheme(), Analysis::new());
        let mut editor = ReactionEditor::new();
        let ctx = egui::Context::default();
        let (layout, origin) = frame(&ctx, &mut editor, &mut reaction, Vec::new());
        let first = scheme_item_rect(&layout, origin, 0, SchemePart::Structure).unwrap();
        let front = Pos2::new(first.min.x + 2.0, first.center().y);
        let plus = scheme_item_rect(&layout, origin, 1, SchemePart::Plus).unwrap();
        let start = plus.right_center() - Vec2::new(1.0, 0.0);
        let nudge = plus.left_center() + Vec2::new(1.0, 0.0);
        drag(&ctx, &mut editor, &mut reaction, start, nudge, front);
        assert!(matches!(reaction.scheme.items[0], SchemeItem::Plus), "the `+` moved to the front");
        assert_eq!(editor.selection(), Some(Hit::Scheme { index: 0, part: SchemePart::Plus }));

        // The text item dragged to the front of the line.
        let mut reaction = Reaction::new(scheme(), Analysis::new());
        let mut editor = ReactionEditor::new();
        let ctx = egui::Context::default();
        let (layout, origin) = frame(&ctx, &mut editor, &mut reaction, Vec::new());
        let text = scheme_item_rect(&layout, origin, 5, SchemePart::Text).unwrap();
        let start = text.right_center() - Vec2::new(1.0, 0.0);
        let nudge = text.left_center() + Vec2::new(1.0, 0.0);
        drag(&ctx, &mut editor, &mut reaction, start, nudge, front);
        assert!(matches!(reaction.scheme.items[0], SchemeItem::Text(_)), "the text moved to the front");
        assert_eq!(editor.selection(), Some(Hit::Scheme { index: 0, part: SchemePart::Text }));

        // The arrow, picked up by its empty above band, dragged to the front of the line.
        let mut reaction = Reaction::new(scheme(), Analysis::new());
        let mut editor = ReactionEditor::new();
        let ctx = egui::Context::default();
        let (layout, origin) = frame(&ctx, &mut editor, &mut reaction, Vec::new());
        let band = scheme_item_rect(&layout, origin, 3, SchemePart::ArrowAbove).unwrap();
        let start = band.center();
        let nudge = start - Vec2::new(12.0, 0.0);
        drag(&ctx, &mut editor, &mut reaction, start, nudge, front);
        assert!(matches!(reaction.scheme.items[0], SchemeItem::Arrow(_)), "the arrow moved to the front");
        assert_eq!(editor.selection(), Some(Hit::Scheme { index: 0, part: SchemePart::ArrowAbove }));
        // Nothing structure-only acts on it.
        assert_eq!(editor.cleanup_selected_structure(&mut reaction), None);

        // A structure still lands selected as a structure.
        let mut reaction = Reaction::new(scheme(), Analysis::new());
        let mut editor = ReactionEditor::new();
        let ctx = egui::Context::default();
        let (layout, origin) = frame(&ctx, &mut editor, &mut reaction, Vec::new());
        let anisole = scheme_item_rect(&layout, origin, 4, SchemePart::Structure).unwrap();
        let start = anisole.center();
        let nudge = start - Vec2::new(12.0, 0.0);
        drag(&ctx, &mut editor, &mut reaction, start, nudge, front);
        assert!(
            matches!(&reaction.scheme.items[0], SchemeItem::Structure(m) if *m == demo::anisole()),
            "anisole moved to the front"
        );
        assert_eq!(editor.selection(), Some(Hit::Scheme { index: 0, part: SchemePart::Structure }));
    }

    /// Picking up a scheme item while the edit box is open leaves the box as clicking away
    /// does: what was typed is committed (a bad value dropped with its message kept).
    #[test]
    fn dragging_a_scheme_item_commits_the_open_box() {
        fn frame(
            ctx: &egui::Context,
            editor: &mut ReactionEditor,
            reaction: &mut Reaction,
            events: Vec<egui::Event>,
        ) -> (FigureLayout, Pos2) {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1400.0, 900.0))),
                events,
                focused: true,
                ..Default::default()
            };
            let mut view = ReactionView::new();
            let mut figure = None;
            let _ = crate::testkit::run_ui(ctx, raw, |ui| {
                let layout = view.measure(ui.painter(), reaction);
                let origin = editor.show(ui, reaction).rect.min;
                figure = Some((layout, origin));
            });
            figure.expect("the closure runs exactly once")
        }

        /// On a fresh demo reaction: click `cell`, type `typed` into the box that opens, then
        /// drag the product to the front of the line.
        fn type_then_drag(cell: CellRef, typed: &str) -> (Reaction, ReactionEditor, egui::Context) {
            let mut reaction = demo::williamson_ether_synthesis();
            let mut editor = ReactionEditor::new();
            let ctx = egui::Context::default();
            let button = |pos, pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            };

            let (layout, origin) = frame(&ctx, &mut editor, &mut reaction, Vec::new());
            let at = cell_rect(&layout, origin, cell).unwrap().center();
            frame(&ctx, &mut editor, &mut reaction, vec![egui::Event::PointerMoved(at)]);
            frame(&ctx, &mut editor, &mut reaction, vec![button(at, true), button(at, false)]);
            assert_eq!(editor.editing().map(|(t, _)| t), Some(EditTarget::Cell(cell)));
            // A frame for the box to take focus (and select its seeded text), then type over it.
            frame(&ctx, &mut editor, &mut reaction, Vec::new());
            frame(&ctx, &mut editor, &mut reaction, vec![egui::Event::Text(typed.to_string())]);
            assert_eq!(editor.editing().map(|(_, t)| t), Some(typed), "the typing landed");
            assert!(ctx.memory(|m| m.focused()).is_some(), "the box has the keyboard");

            let first = scheme_item_rect(&layout, origin, 0, SchemePart::Structure).unwrap();
            let last = scheme_item_rect(&layout, origin, 2, SchemePart::Structure).unwrap();
            let start = last.center();
            let nudge = start + Vec2::new(-12.0, 0.0);
            let end = Pos2::new(first.min.x + 2.0, first.center().y);
            frame(&ctx, &mut editor, &mut reaction, vec![egui::Event::PointerMoved(start)]);
            frame(&ctx, &mut editor, &mut reaction, vec![button(start, true)]);
            frame(&ctx, &mut editor, &mut reaction, vec![egui::Event::PointerMoved(nudge)]);
            frame(&ctx, &mut editor, &mut reaction, vec![egui::Event::PointerMoved(end)]);
            assert!(editor.is_dragging(), "the press-and-move picked the product up");
            frame(&ctx, &mut editor, &mut reaction, vec![button(end, false)]);
            assert!(!editor.is_dragging());
            assert!(editor.take_scheme_rearranged(), "the drag reordered the line");
            (reaction, editor, ctx)
        }

        // A good value is written. The dragged anisole crossed the arrow and became reactant 0,
        // so phenol's column is reactant 1.
        let sample_mass = CellRef::new(BlockKind::Reactants, 0, 4);
        let (reaction, editor, ctx) = type_then_drag(sample_mass, "2.5g");
        assert_eq!(
            reaction.analysis.reactants[1].sample_mass.map(Mass::as_grams),
            Some(2.5),
            "the typed Sample Mass reached the analysis"
        );
        assert!(editor.editing().is_none(), "the box closed");
        assert_eq!(editor.error(), None);
        assert_eq!(ctx.memory(|m| m.focused()), None, "the box handed the keyboard back");

        // A value that does not parse closes the box too, leaving the old value and saying why.
        let (reaction, editor, ctx) = type_then_drag(sample_mass, "two grams");
        assert_eq!(reaction.analysis.reactants[1].sample_mass.map(Mass::as_grams), Some(1.0));
        assert!(editor.editing().is_none(), "a drag never leaves the box open behind it");
        assert_eq!(editor.error(), Some("not a number"));
        assert_eq!(ctx.memory(|m| m.focused()), None);
    }

    /// The box of a cell leaves an input method composing.
    #[test]
    fn an_input_method_composes_in_a_cell() {
        use crate::widget::ime_tests::preedit;
        let mut reaction = demo::williamson_ether_synthesis();
        let mut editor = ReactionEditor::new();
        let ctx = egui::Context::default();
        let mut frame = |events| {
            let screen_rect = Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1400.0, 900.0)));
            let raw = egui::RawInput { screen_rect, events, focused: true, ..Default::default() };
            let output = crate::testkit::run_ui(&ctx, raw, |ui| {
                if editor.editing().is_none() {
                    editor.begin_edit(EditTarget::Cell(CellRef::new(BlockKind::Reactants, 0, 4)), &reaction);
                }
                editor.show(ui, &mut reaction);
            });
            let on = output.platform_output.ime.is_some_and(|ime| !ime.should_interrupt_composition);
            (on, editor.editing().map(|(_, t)| t.to_owned()).unwrap_or_default())
        };
        for _ in 0..3 {
            frame(vec![]);
        }
        for typed in ["\u{ff13}", "\u{ff13}\u{ff10}"] {
            assert_eq!(frame(vec![preedit(typed)]), (true, typed.to_owned()));
            assert_eq!(frame(vec![]), (true, typed.to_owned()));
        }
    }

    /// The interactive path allocates and paints exactly what the plain view does.
    #[test]
    fn the_widget_paints_the_same_figure_as_the_plain_view() {
        fn texts(output: &egui::FullOutput) -> Vec<String> {
            fn walk(shape: &egui::Shape, out: &mut Vec<String>) {
                match shape {
                    egui::Shape::Text(t) => out.push(t.galley.job.text.clone()),
                    egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
                    _ => {}
                }
            }
            let mut out = Vec::new();
            for clipped in &output.shapes {
                walk(&clipped.shape, &mut out);
            }
            out
        }
        let raw = || egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1400.0, 900.0))),
            ..Default::default()
        };

        let reaction = demo::williamson_ether_synthesis();
        let ctx = egui::Context::default();
        let mut view = ReactionView::new();
        let mut plain_rect = Rect::NOTHING;
        let plain = crate::testkit::run_ui(&ctx, raw(), |ui| plain_rect = view.show(ui, &reaction).rect);

        let mut reaction = reaction;
        let ctx = egui::Context::default();
        let mut editor = ReactionEditor::new();
        let mut edit_rect = Rect::NOTHING;
        let edited = crate::testkit::run_ui(&ctx, raw(), |ui| {
            edit_rect = editor.show(ui, &mut reaction).rect;
        });

        assert!((plain_rect.size() - edit_rect.size()).length() < 0.1);
        assert_eq!(texts(&plain), texts(&edited), "an idle editor must draw exactly the plain figure");
    }

    // --- Entered values stay with their compound through every move ---
    //
    // Each compound carries values of its own, so a column beside the wrong structure shows up
    // as a mismatch. None of these moves crosses the arrow.

    /// One reactant column as it was entered, keyed by its name.
    struct Entered {
        name: &'static str,
        molecule: fn() -> Molecule,
        limiting: bool,
        sample_mass: Option<f64>,
        equivalents: Option<f64>,
        /// Whether a scheme structure draws it (K₂CO₃ is only a table column).
        drawn: bool,
    }

    const ENTERED: [Entered; 5] = [
        Entered {
            name: "phenol",
            molecule: demo::phenol,
            limiting: true,
            sample_mass: Some(1.0),
            equivalents: None,
            drawn: true,
        },
        Entered {
            name: "benzene",
            molecule: demo::benzene,
            limiting: false,
            sample_mass: Some(3.0),
            equivalents: Some(2.0),
            drawn: true,
        },
        Entered {
            name: "biphenyl",
            molecule: demo::biphenyl,
            limiting: false,
            sample_mass: None,
            equivalents: Some(0.1),
            drawn: true,
        },
        Entered {
            name: "MeI",
            molecule: demo::methyl_iodide,
            limiting: false,
            sample_mass: None,
            equivalents: Some(1.5),
            drawn: true,
        },
        Entered {
            name: "K2CO3",
            molecule: demo::potassium_carbonate,
            limiting: false,
            sample_mass: None,
            equivalents: Some(3.0),
            drawn: false,
        },
    ];

    /// `phenol + benzene →(above: biphenyl, below: MeI or nothing) anisole`, with a column for
    /// each structure (linked by [`Reaction::new`]) plus an undrawn K₂CO₃ column at the end.
    fn valued_reaction(mei_below: bool) -> Reaction {
        let mut arrow = Arrow::new().above_structure(demo::biphenyl());
        if mei_below {
            arrow = arrow.below_structure(demo::methyl_iodide());
        }
        let scheme = ReactionScheme::new()
            .structure(demo::phenol())
            .plus()
            .structure(demo::benzene())
            .arrow(arrow)
            .structure(demo::anisole());
        let mut analysis = Analysis::new();
        for e in ENTERED.iter().filter(|e| mei_below || e.name != "MeI") {
            let mut r = Reactant::new((e.molecule)()).name(e.name);
            r.limiting = e.limiting;
            r.sample_mass = e.sample_mass.map(Mass::grams);
            r.equivalents = e.equivalents;
            analysis.add_reactant(r);
        }
        analysis.add_product(Product::new(demo::anisole()).name("anisole").measured_mass(Mass::grams(0.7)));
        Reaction::new(scheme, analysis)
    }

    /// The molecule the scheme draws for `id`, on the line or on an arrow band.
    fn drawn_molecule(scheme: &ReactionScheme, id: StructureId) -> Option<&Molecule> {
        match find_scheme_structure(scheme, id)? {
            Hit::Scheme { index, part: SchemePart::Structure } => match &scheme.items[index] {
                SchemeItem::Structure(s) => Some(s.molecule()),
                _ => None,
            },
            Hit::Scheme { index, part } => scheme_arrow_structure(scheme, index, part),
            Hit::Cell(_) => None,
        }
    }

    /// The reactant columns read `order` (by name), and every column still holds its own
    /// compound's molecule and entered values, linked to the structure that draws it.
    fn assert_values_follow(reaction: &Reaction, order: &[&str]) {
        let names: Vec<_> = reaction.analysis.reactants.iter().map(|r| r.name.as_deref().unwrap_or("?")).collect();
        assert_eq!(names, order, "the reactant columns are in scheme order");
        for r in &reaction.analysis.reactants {
            let name = r.name.as_deref().unwrap();
            let e = ENTERED.iter().find(|e| e.name == name).unwrap();
            assert!(r.molecule == (e.molecule)(), "{name}: the column kept its molecule");
            assert_eq!(r.limiting, e.limiting, "{name}: limiting stayed with the compound");
            assert_eq!(
                r.sample_mass.map(Mass::as_grams),
                e.sample_mass,
                "{name}: sample mass stayed with the compound"
            );
            assert_eq!(r.equivalents, e.equivalents, "{name}: equivalents stayed with the compound");
            match r.structure {
                Some(id) => {
                    assert!(e.drawn, "{name}: an undrawn column was never linked");
                    assert!(
                        drawn_molecule(&reaction.scheme, id) == Some(&r.molecule),
                        "{name}: the column is linked to the structure that draws it"
                    );
                }
                None => assert!(!e.drawn, "{name}: the column lost its structure"),
            }
        }
        let [p] = reaction.analysis.products.as_slice() else { panic!("one product column") };
        assert_eq!(p.name.as_deref(), Some("anisole"));
        assert!(p.molecule == demo::anisole());
        assert_eq!(p.measured_mass.map(Mass::as_grams), Some(0.7));
        let id = p.structure.expect("the product stays linked");
        assert!(drawn_molecule(&reaction.scheme, id) == Some(&demo::anisole()));
    }

    /// The fixture itself: [`Reaction::new`] links by position, in scheme order.
    #[test]
    fn valued_reaction_starts_linked_in_scheme_order() {
        assert_values_follow(&valued_reaction(true), &["phenol", "benzene", "biphenyl", "MeI", "K2CO3"]);
        assert_values_follow(&valued_reaction(false), &["phenol", "benzene", "biphenyl", "K2CO3"]);
    }

    /// The edit-layer moves, followed by the resync the widget does after each of them.
    #[test]
    fn values_follow_their_compound_through_the_edit_layer_moves() {
        // Along the line: benzene to the front.
        let mut reaction = valued_reaction(true);
        assert_eq!(reaction.scheme.move_item(2, -2), Some(0));
        reaction.sync_structures_from_scheme();
        assert_values_follow(&reaction, &["benzene", "phenol", "biphenyl", "MeI", "K2CO3"]);

        // Line → empty slot: phenol onto the empty below band (the arrow shifts to index 2).
        let mut reaction = valued_reaction(false);
        assert_eq!(move_line_structure_to_arrow_slot(&mut reaction.scheme, 0, 3, BELOW), Some(2));
        reaction.sync_structures_from_scheme();
        assert_values_follow(&reaction, &["benzene", "biphenyl", "phenol", "K2CO3"]);

        // Line ↔ occupied slot: phenol and biphenyl trade places.
        let mut reaction = valued_reaction(true);
        assert!(swap_line_structure_with_arrow_slot(&mut reaction.scheme, 0, 3, ABOVE));
        reaction.sync_structures_from_scheme();
        assert_values_follow(&reaction, &["biphenyl", "benzene", "phenol", "MeI", "K2CO3"]);

        // Slot → line: MeI to the front of the line.
        let mut reaction = valued_reaction(true);
        assert_eq!(move_arrow_structure_to_line(&mut reaction.scheme, 3, BELOW, 0), Some(0));
        reaction.sync_structures_from_scheme();
        assert_values_follow(&reaction, &["MeI", "phenol", "benzene", "biphenyl", "K2CO3"]);
    }

    /// Every path of the drop handler.
    #[test]
    fn values_follow_their_compound_through_drop_into_arrow_slot() {
        let mut editor = ReactionEditor::new();

        let mut reaction = valued_reaction(false);
        editor.drop_into_arrow_slot(&mut reaction, DragSource::Item(0), 3, BELOW);
        assert_values_follow(&reaction, &["benzene", "biphenyl", "phenol", "K2CO3"]);

        let mut reaction = valued_reaction(true);
        editor.drop_into_arrow_slot(&mut reaction, DragSource::Item(2), 3, ABOVE);
        assert_values_follow(&reaction, &["phenol", "biphenyl", "benzene", "MeI", "K2CO3"]);

        let mut reaction = valued_reaction(true);
        let above = DragSource::ArrowLabel { index: 3, part: ABOVE };
        editor.drop_into_arrow_slot(&mut reaction, above, 3, BELOW);
        assert_values_follow(&reaction, &["phenol", "benzene", "MeI", "biphenyl", "K2CO3"]);

        let mut reaction = valued_reaction(false);
        editor.drop_into_arrow_slot(&mut reaction, above, 3, BELOW);
        assert!(arrow_label(&reaction.scheme, 3, ABOVE).unwrap().is_empty());
        assert_values_follow(&reaction, &["phenol", "benzene", "biphenyl", "K2CO3"]);

        let mut reaction = valued_reaction(true);
        editor.drop_arrow_structure_onto_line(&mut reaction, 3, BELOW, 0);
        assert_values_follow(&reaction, &["MeI", "phenol", "benzene", "biphenyl", "K2CO3"]);
    }

    /// Through the widget, every kind of drag leaves the entered values with the same compound.
    #[test]
    fn values_follow_their_compound_through_a_widget_drag() {
        fn frame(
            ctx: &egui::Context,
            editor: &mut ReactionEditor,
            reaction: &mut Reaction,
            events: Vec<egui::Event>,
        ) -> (FigureLayout, Pos2) {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1400.0, 900.0))),
                events,
                focused: true,
                ..Default::default()
            };
            let mut view = ReactionView::new();
            let mut figure = None;
            let _ = crate::testkit::run_ui(ctx, raw, |ui| {
                let layout = view.measure(ui.painter(), reaction);
                let origin = editor.show(ui, reaction).rect.min;
                figure = Some((layout, origin));
            });
            figure.expect("the closure runs exactly once")
        }
        /// On a fresh [`valued_reaction`]: press where `from` says, cross the drag threshold
        /// `nudge` away, let go where `to` says, and hand back the reaction.
        fn drag(
            mei_below: bool,
            from: impl Fn(&FigureLayout, Pos2) -> Pos2,
            nudge: Vec2,
            to: impl Fn(&FigureLayout, Pos2) -> Pos2,
        ) -> Reaction {
            let mut reaction = valued_reaction(mei_below);
            let mut editor = ReactionEditor::new();
            let ctx = egui::Context::default();
            let button = |pos, pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            };
            let (layout, origin) = frame(&ctx, &mut editor, &mut reaction, Vec::new());
            let (start, end) = (from(&layout, origin), to(&layout, origin));
            frame(&ctx, &mut editor, &mut reaction, vec![egui::Event::PointerMoved(start)]);
            frame(&ctx, &mut editor, &mut reaction, vec![button(start, true)]);
            frame(&ctx, &mut editor, &mut reaction, vec![egui::Event::PointerMoved(start + nudge)]);
            frame(&ctx, &mut editor, &mut reaction, vec![egui::Event::PointerMoved(end)]);
            assert!(editor.is_dragging(), "the press-and-move picked the item up");
            frame(&ctx, &mut editor, &mut reaction, vec![button(end, false)]);
            assert!(!editor.is_dragging());
            assert!(editor.take_scheme_rearranged(), "the drag changed the scheme");
            reaction
        }
        let center =
            |index, part| move |l: &FigureLayout, o: Pos2| scheme_item_rect(l, o, index, part).unwrap().center();
        // The front of the line, over phenol (not over an arrow band).
        let front = |l: &FigureLayout, o: Pos2| {
            let first = scheme_item_rect(l, o, 0, SchemePart::Structure).unwrap();
            Pos2::new(first.min.x + 2.0, first.center().y)
        };
        let line_draws = |r: &Reaction, index: usize, m: Molecule| matches!(&r.scheme.items[index], SchemeItem::Structure(s) if *s == m);
        let band_draws = |r: &Reaction, index: usize, part: SchemePart, m: Molecule| {
            scheme_arrow_structure(&r.scheme, index, part) == Some(&m)
        };
        let left = Vec2::new(-12.0, 0.0);
        let right = Vec2::new(12.0, 0.0);

        // Reorder along the line: benzene to the front.
        let reaction = drag(true, center(2, SchemePart::Structure), left, front);
        assert!(line_draws(&reaction, 0, demo::benzene()));
        assert_values_follow(&reaction, &["benzene", "phenol", "biphenyl", "MeI", "K2CO3"]);

        // Line → empty slot: phenol onto the arrow's empty below band.
        let reaction = drag(false, center(0, SchemePart::Structure), right, center(3, BELOW));
        assert!(band_draws(&reaction, 2, BELOW, demo::phenol()));
        assert_values_follow(&reaction, &["benzene", "biphenyl", "phenol", "K2CO3"]);

        // Line ↔ occupied slot: phenol onto biphenyl's band, biphenyl back onto the line.
        let reaction = drag(true, center(0, SchemePart::Structure), right, center(3, ABOVE));
        assert!(band_draws(&reaction, 3, ABOVE, demo::phenol()));
        assert_values_follow(&reaction, &["biphenyl", "benzene", "phenol", "MeI", "K2CO3"]);

        // Slot ↔ slot: biphenyl (above) dropped on MeI (below); the two trade bands.
        let reaction = drag(true, center(3, ABOVE), left, center(3, BELOW));
        assert!(band_draws(&reaction, 3, ABOVE, demo::methyl_iodide()));
        assert_values_follow(&reaction, &["phenol", "benzene", "MeI", "biphenyl", "K2CO3"]);

        // Slot → line: MeI off its band to the front of the line.
        let reaction = drag(true, center(3, BELOW), left, front);
        assert!(line_draws(&reaction, 0, demo::methyl_iodide()));
        assert_values_follow(&reaction, &["MeI", "phenol", "benzene", "biphenyl", "K2CO3"]);
    }

    // --- Multi-step schemes ---

    #[test]
    fn a_multi_step_figure_has_no_table() {
        let reaction = demo::multi_step_scheme();
        with_figure(&reaction, |layout, _| {
            assert!(layout.table.is_empty());
            let m = crate::reaction::ReactionStyle::default().margin;
            assert!((layout.size.y - (layout.scheme.size.y + 2.0 * m)).abs() < 0.01);
        });
    }

    /// Every part of every item on either row answers for itself at its own centre.
    #[test]
    fn both_rows_hit_test_by_part() {
        let reaction = demo::multi_step_scheme();
        with_figure(&reaction, |layout, top_left| {
            for (index, item) in reaction.scheme.items.iter().enumerate() {
                for &part in scheme_item_parts(item) {
                    let rect = scheme_item_rect(layout, top_left, index, part).unwrap();
                    assert_eq!(
                        hit_test(&reaction.scheme, layout, top_left, rect.center()),
                        Some(Hit::Scheme { index, part }),
                        "item {index} {part:?}"
                    );
                }
            }
            // The arrow on the second row splits at that row's line, not the first's.
            let origin = top_left + layout.scheme_offset;
            let line = origin.y + layout.scheme.line_of(7);
            assert!(line > origin.y + layout.scheme.center_line);
            let above = scheme_item_rect(layout, top_left, 7, SchemePart::ArrowAbove).unwrap();
            let below = scheme_item_rect(layout, top_left, 7, SchemePart::ArrowBelow).unwrap();
            assert_eq!((above.max.y, below.min.y), (line, line));
            // A structure stops where its label starts.
            let structure = scheme_item_rect(layout, top_left, 8, SchemePart::Structure).unwrap();
            let label = scheme_item_rect(layout, top_left, 8, SchemePart::CompoundLabel).unwrap();
            assert_eq!(structure.max.y, label.min.y);
        });
    }

    #[test]
    fn an_unlabelled_structure_offers_a_band_for_a_label() {
        let reaction = demo::williamson_ether_synthesis();
        with_figure(&reaction, |layout, top_left| {
            let structure = scheme_item_rect(layout, top_left, 0, SchemePart::Structure).unwrap();
            let band = scheme_item_rect(layout, top_left, 0, SchemePart::CompoundLabel).unwrap();
            assert_eq!(band.min.y, structure.max.y);
            assert_eq!(
                hit_test(&reaction.scheme, layout, top_left, band.center()),
                Some(Hit::Scheme { index: 0, part: SchemePart::CompoundLabel })
            );
        });
    }

    #[test]
    fn a_drop_lands_on_the_row_under_the_pointer() {
        let reaction = demo::multi_step_scheme();
        with_figure(&reaction, |layout, top_left| {
            let origin = top_left + layout.scheme_offset;
            let rows = &layout.scheme.rows;
            let y = |row: usize| origin.y + rows[row].center_line;
            assert_eq!(scheme_drop_index(layout, top_left, Pos2::new(origin.x - 50.0, y(0))), 0);
            // Past the end of the first row: before its line break, still on it.
            assert_eq!(scheme_drop_index(layout, top_left, Pos2::new(origin.x + 5000.0, y(0))), 5);
            assert_eq!(scheme_drop_index(layout, top_left, Pos2::new(origin.x - 50.0, y(1))), 6);
            assert_eq!(scheme_drop_index(layout, top_left, Pos2::new(origin.x + 5000.0, y(1))), 11);
        });
    }

    #[test]
    fn a_compound_label_is_edited_as_markup() {
        let mut scheme = demo::multi_step_scheme().scheme;
        assert_eq!(
            scheme_text(&scheme, 10, SchemePart::CompoundLabel),
            "**4**
(V)"
        );
        assert!(set_scheme_text(&mut scheme, 0, SchemePart::CompoundLabel, "**1**"));
        let SchemeItem::Structure(s) = &scheme.items[0] else { panic!("a structure") };
        assert_eq!(s.label(), &RichText::parse("**1**"));
        assert!(!set_scheme_text(&mut scheme, 5, SchemePart::CompoundLabel, "x"), "a line break has no label");
    }
}
