//! Reaction schemes and ChemDraw-style stoichiometry ("Analysis") tables.
//!
//! A [`Reaction`] is a [`ReactionScheme`] — structures, `+` separators and an arrow carrying
//! its conditions — plus an [`Analysis`], the reagents with the quantities the chemist
//! actually entered. [`ReactionView`] draws both: the scheme on top, the table underneath.
//!
//! Everything in the table is derived from the drawn structures: `Formula` and `MW` count
//! the atoms the renderer displays, implicit hydrogens included ([`formula`]); amounts
//! follow from the limiting reagent ([`stoich`]); exact mass, isotope pattern and elemental
//! analysis are in [`properties`], for the ESI ion chosen in [`ion`].
//!
//! A figure can be built from code, as below, or edited in the UI with [`ReactionEditor`]
//! (see [`edit`]).
//!
//! ```no_run
//! use chembuider_rs::reaction::{
//!     Analysis, Arrow, Mass, Product, Reactant, Reaction, ReactionScheme, ReactionView, demo,
//! };
//!
//! let scheme = ReactionScheme::new()
//!     .structure(demo::phenol())
//!     .arrow(Arrow::new().above("MeI").below("K_2CO_3"))
//!     .structure(demo::anisole());
//!
//! let analysis = Analysis::new()
//!     .reactant(Reactant::new(demo::phenol()).limiting().equivalents(1.0)
//!                                            .sample_mass(Mass::grams(1.0)))
//!     .reactant(Reactant::new(demo::methyl_iodide()).equivalents(1.10))
//!     .reactant(Reactant::new(demo::potassium_carbonate()).equivalents(3.00))
//!     .product(Product::new(demo::anisole()).measured_mass(Mass::milligrams(700.0)));
//!
//! let reaction = Reaction::new(scheme, analysis);
//! let mut view = ReactionView::new(); // keep this between frames, it owns a drawing context
//! # let ui: &mut chembuider_rs::egui::Ui = unimplemented!();
//! view.show(ui, &reaction);
//! ```
//!
//! See `examples/reaction_scheme.rs` for a complete host application.

pub mod cdxml;
pub mod conditions;
pub mod demo;
pub mod edit;
pub mod formula;
pub mod ion;
pub mod isotopes;
pub mod label_formula;
pub mod model;
pub mod properties;
pub mod reagents;
pub mod scheme;
pub mod stoich;
pub mod style;
pub mod table;
pub mod text;
pub mod view;
mod written_amounts;
mod written_formula;

pub use edit::{
    CellRef, EditTarget, Field, Hit, ParseError, ReactionEditor, SchemePart, StructureRef, Unit, arrow_slot_at,
    cell_rect, cleanup_scheme_structure, field_at, hit_test, move_arrow_structure_to_line,
    move_line_structure_to_arrow_slot, parse_value, place_scheme_arrow_structure, scheme_arrow_structure,
    scheme_drop_index, scheme_item_rect, set_scheme_arrow_structure, swap_line_structure_with_arrow_slot,
    take_scheme_arrow_structure,
};
pub(crate) use formula::is_parsable;
pub use formula::{MolecularFormula, PolymerFormula, atomic_weight, molecular_weight};
pub use ion::{Adduct, ELECTRON_MASS, Ion, IonError};
pub use isotopes::isotopes;
pub(crate) use label_formula::formula_groups;
pub use label_formula::{FormulaGroup, LabelFormulaError, fragment_groups, fragment_groups_with, set_fragments};
pub use model::{Analysis, FILE_FORMAT, FILE_VERSION, Mass, Product, Reactant, Reaction, StructureRole};
pub use properties::{FormulaAnalysis, IsotopePeak, REPORT_MIN_RELATIVE};
pub use scheme::{Arrow, ArrowLabel, ReactionScheme, SchemeItem, SchemeLayout, SchemeStructure, StructureId};
pub use stoich::{
    AnalysisResult, Formatted, Origin, ProductAnalysis, Quantity, ReactantAnalysis, format_mass, format_moles,
    format_number, format_percent,
};
pub use style::ReactionStyle;
pub use table::{AnalysisTable, BlockKind, Cell, PRODUCT_ROWS, REACTANT_ROWS, TableBlock};
pub use text::{Run, RunLayout};
pub use view::{FigureLayout, ReactionView};
pub(crate) use written_formula::is_metal;
