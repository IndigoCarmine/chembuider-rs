//! Drawing the structures and the page objects, backend by backend, from one description of
//! the picture: the shared scene ([`crate::widget::scene`]) gives the geometry, the display list
//! ([`display::DisplayList`]) settles what is drawn, in what order and colour, what the labels
//! cut away and what casts which shadow, and each backend only writes the items its own way.
//! The SVG ([`svg`]) is the first such backend.

pub mod display;
pub mod svg;

pub use display::{Cap, DisplayList, Item, Layer, Prim, RenderOpts, Shadow, Tag};

#[cfg(windows)]
pub mod emf;
