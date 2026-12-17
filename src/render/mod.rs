//! Drawing the structures and the page objects, backend by backend, from one description of
//! the picture: the shared scene ([`crate::widget::scene`]) gives the geometry, the display list
//! ([`display::DisplayList`]) settles what is drawn, in what order and colour, what the labels
//! cut away and what casts which shadow, and each backend only writes the items its own way.
//! The SVG ([`svg`], on the desktop) and the egui canvas ([`egui`], everywhere the canvas
//! runs, wasm too) are such backends.

pub mod display;
pub mod egui;
#[cfg(not(target_arch = "wasm32"))]
pub mod svg;
pub mod texture;

pub use display::{Cap, DisplayList, Item, Layer, Prim, RenderOpts, Shadow, Tag};
pub use texture::{Grain, Texture, UvMap};

#[cfg(windows)]
pub mod emf;
