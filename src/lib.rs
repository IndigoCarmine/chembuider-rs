//! `chembuider` — an [egui](https://github.com/emilk/egui) widget for drawing and editing
//! 2D chemical structure diagrams.
//!
//! The core type is [`ChemStructEditor`]: an immediate-mode widget you hold in your app and
//! render each frame with [`ChemStructEditor::ui`]. It manages a [`Molecule`] and exposes
//! tools for placing atoms, drawing bonds, fragments, ring templates, stereo, cleanup, and
//! (on Windows) ChemDraw-compatible clipboard interop.
//!
//! ```no_run
//! use chembuider_rs::{egui, ChemStructEditor};
//! struct MyApp { editor: ChemStructEditor }
//! impl MyApp {
//!     fn ui(&mut self, ui: &mut egui::Ui) {
//!         self.editor.ui(ui); // draw the editor and process input for this frame
//!     }
//! }
//! ```
//!
//! See `examples/editor.rs` for a complete host application (toolbar, status bar, MOL2 export).
//!
//! The mouse, the trackpad and the shortcuts reach the editor through an interface that a host
//! can use for its own views and replace: see [`input`].
//!
//! The widgets' labels and menus come in eleven languages; pick one with
//! [`i18n::set_language`] (see [`i18n`]).

pub mod config;
pub mod i18n;
pub mod input;
pub mod label_chain;
pub mod molecule;
pub mod naming;
pub mod reaction;
pub mod render;
pub mod widget;

/// Windows clipboard plumbing (CDX / image / OLE), used internally by the widget.
#[cfg(windows)]
mod clipboard;

#[cfg(all(windows, feature = "office"))]
pub mod office;

/// How the controls feel, as recorded traces.
#[cfg(any(test, feature = "feel"))]
pub mod feel;

/// Shared harness for driving the widget through synthetic egui frames in tests.
#[cfg(test)]
pub(crate) mod testkit;

/// Re-export of the exact [`egui`] version this widget is built against, so host apps can
/// depend on a matching API without pinning the version themselves.
pub use egui;

pub use config::Config;
pub use molecule::{Atom, Bond, BondOrder, BondStereo, DoublePosition, LabelStyle, Molecule, Shadow};
pub use widget::bond_menu::{BondMenuAction, bond_menu, bond_menu_in};
pub use widget::rich_text::{RichGalley, RichLabel, RichSpan, RichText, RichTextStyle, Script, SpanStyle};
pub use widget::{AnyArrow, ChemStructEditor, EditorResponse, Tool};
