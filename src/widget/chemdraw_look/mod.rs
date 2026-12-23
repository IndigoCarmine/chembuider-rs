//! A structure drawn the way ChemDraw draws it: the geometry of its bonds and labels, for a
//! molecule read from a ChemDraw document ([`crate::molecule::cdx_look`]).
//!
//! Everything is worked out from the molecule as it is now, so it stays right while the
//! structure is edited. The rules were found by comparing ChemDraw 26's own SVG export of a
//! drawing with its CDX file; a constant marked *calibrated* is a measured number whose origin
//! in ChemDraw is not known.
//!
//! - Two lines meeting at an atom are mitred, each with the neighbour nearest on that side.
//! - A line to a label stops a margin short of the letters' own outline ([`glyphs`]), not of
//!   their box.
//! - Where two bonds cross, the lower is broken by a margin on each side of the upper one
//!   ([`clip`]).
//!
//! Lengths are in twentieths of a point ([`PER_UNIT`] to the molecule's unit), as ChemDraw's
//! SVG has them, at any zoom: the result is kept while the molecule is the same ([`picture`])
//! and only scaled for each frame.

#[cfg(not(target_arch = "wasm32"))]
mod bonds;
#[cfg(not(target_arch = "wasm32"))]
mod clip;
#[cfg(not(target_arch = "wasm32"))]
mod glyphs;
#[cfg(not(target_arch = "wasm32"))]
mod labels;
#[cfg(not(target_arch = "wasm32"))]
mod page;
#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use super::fonts::FontName;
use crate::config::StyleConfig;
use crate::molecule::Molecule;

/// Drawing units (1/20 pt) to the molecule's unit (9.6 pt).
pub(crate) const PER_UNIT: f64 = 192.0;

/// A point, in drawing units.
pub(crate) type P = [f64; 2];

/// A structure's bonds and labels as ChemDraw draws them.
#[derive(Debug, Default)]
pub(crate) struct Picture {
    /// The filled shapes of each bond (none for one wholly hidden). A bond that is not here is
    /// one this look does not draw (wavy, hollow, dative, hand-drawn), and an ordinary bond to
    /// the rest.
    pub bonds: HashMap<u32, Vec<Vec<P>>>,
    /// Every bond, the lowest in the document's stack first.
    pub order: Vec<u32>,
    /// The text of each labelled atom.
    pub labels: HashMap<u32, Vec<LabelRun>>,
    /// The labelled atoms whose label another bond is drawn over: lower in the stack than one
    /// that passes through it.
    pub under: HashSet<u32>,
    /// What lies behind the structures: the page's rounded boxes and their shadows.
    pub backdrop: Vec<(Vec<P>, [u8; 4])>,
}

/// A piece of a label in one font and size.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct LabelRun {
    /// Each character and how far from the start it stands.
    pub chars: Vec<(char, f64)>,
    /// The start of its baseline.
    pub at: P,
    pub size: f64,
    pub font: FontName,
}

/// How `mol` is drawn in ChemDraw's look; `None` when it is not (it came from no ChemDraw
/// document, the style has the look off, or a font of its labels is not on this system). The
/// last few results are kept, so asking again for the same molecule costs a comparison.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn picture(mol: &Molecule, style: &StyleConfig) -> Option<Arc<Picture>> {
    use crate::molecule::{Atom, Bond, cdx_look};
    use std::cell::RefCell;

    struct Kept {
        atoms: Vec<Atom>,
        bonds: Vec<Bond>,
        look: cdx_look::Shared,
        bond_width: f32,
        scale: bonds::Scale,
        picture: Option<Arc<Picture>>,
    }
    // One for each thread: the canvas draws on one, and an export elsewhere does not push its out.
    thread_local!(static CACHE: RefCell<Vec<Kept>> = const { RefCell::new(Vec::new()) });
    const KEPT: usize = 4;

    let look = mol.look.as_ref().filter(|_| style.chemdraw_look)?;
    let scale = bonds::Scale::of(style);
    let same = |k: &Kept| {
        k.bond_width == style.bond_width
            && k.scale == scale
            && k.atoms == mol.atoms
            && k.bonds == mol.bonds
            && k.look == *look
    };
    let hit = CACHE.with_borrow_mut(|cache| {
        // The most recently used last.
        let hit = cache.remove(cache.iter().position(same)?);
        let picture = hit.picture.clone();
        cache.push(hit);
        Some(picture)
    });
    if let Some(picture) = hit {
        return picture;
    }
    let picture = build(mol, look, style).map(Arc::new);
    CACHE.with_borrow_mut(|cache| {
        if cache.len() >= KEPT {
            cache.remove(0);
        }
        cache.push(Kept {
            atoms: mol.atoms.clone(),
            bonds: mol.bonds.clone(),
            look: look.clone(),
            bond_width: style.bond_width,
            scale,
            picture: picture.clone(),
        });
    });
    picture
}

/// How far (points) the text of a label moves when it changes from `was` to `now`; `None` when
/// that cannot be measured here.
pub(crate) fn label_shift(
    was: &crate::molecule::cdx_look::LabelLook,
    now: &crate::molecule::cdx_look::LabelLook,
) -> Option<[f64; 2]> {
    #[cfg(not(target_arch = "wasm32"))]
    return labels::start_shift(was, now, 1.0).map(|by| by.map(|v| v / 20.0));
    #[cfg(target_arch = "wasm32")]
    {
        let _ = (was, now);
        None
    }
}

/// A page object as ChemDraw draws it.
#[derive(Debug, Default)]
pub(crate) struct Marks {
    /// An arrow's shaft: from, to, and its width.
    pub shaft: Option<(P, P, f64)>,
    pub fills: Vec<Vec<P>>,
    pub runs: Vec<LabelRun>,
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) use page::marks;

#[cfg(target_arch = "wasm32")]
pub(crate) fn marks(_: &Molecule, _: &crate::molecule::PageObject, _: &StyleConfig) -> Option<Marks> {
    None
}

/// The web has no system fonts to measure labels with.
#[cfg(target_arch = "wasm32")]
pub(crate) fn picture(_: &Molecule, _: &StyleConfig) -> Option<Arc<Picture>> {
    None
}

#[cfg(not(target_arch = "wasm32"))]
fn build(mol: &Molecule, look: &crate::molecule::cdx_look::Look, style: &StyleConfig) -> Option<Picture> {
    let drawing = bonds::Drawing::new(mol, look, style)?;
    Some(Picture {
        bonds: drawing.shapes(),
        order: drawing.order(),
        under: drawing.labels_under_bonds(),
        labels: drawing.labels(),
        backdrop: page::backdrop(look, style),
    })
}
