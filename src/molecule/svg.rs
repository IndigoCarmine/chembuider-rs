//! The structure as an SVG picture: the shared scene ([`crate::widget::scene`]) laid out at the
//! editor's scale ([`SCALE_FACTOR`]), made a display list ([`crate::render::display`]) and
//! written by [`crate::render::svg`], each glyph at egui's own layout position.
//!
//! It needs no rasterizer, so it is here on every desktop platform: the Windows raster and EMF
//! paths ([`super::image`]) draw from it, and a host that shows SVG can take it as it is
//! ([`molecule_to_svg_with`]).

use super::Molecule;
use crate::config::StyleConfig;
use crate::render::svg::to_svg;
use crate::render::{DisplayList, RenderOpts};
use crate::widget::SCALE_FACTOR;
use crate::widget::scene::{MoleculeScene, RenderTransform};
use egui::Vec2;
use std::sync::Arc;

pub use crate::render::svg::{SvgFont, SvgOptions};

// ─── Shared scene bounds ───────────────────────────────────────────────────────

/// Build the shared scene at `SCALE_FACTOR` px/unit (offset 0), plus the pixel bounding rect of
/// everything in it ([`MoleculeScene::bounds`]). Returned so both the SVG and EMF paths lay the
/// structure out identically. `layout` is the galley source. `None` when nothing is drawn.
pub(crate) fn build_scene(
    mol: &Molecule,
    style: &StyleConfig,
    layout: impl FnMut(egui::text::LayoutJob) -> Arc<egui::Galley>,
) -> Option<(MoleculeScene, egui::Rect)> {
    let xf = RenderTransform {
        coord_scale: SCALE_FACTOR,
        offset: Vec2::ZERO,
        visual_scale: 1.0,
    };
    let scene = MoleculeScene::build(mol, style, xf, layout);
    let bounds = scene.bounds(mol, xf)?;
    Some((scene, bounds))
}

/// The shared scene of `mol` in `style`, laid out with a standalone egui font stack: the same
/// layout egui does on-screen, so label geometry matches (named fonts included: they are laid
/// out with the system font the SVG names). With its bounds, as [`build_scene`].
pub(crate) fn layout_scene(
    mol: &Molecule,
    style: &StyleConfig,
) -> Option<(MoleculeScene, egui::Rect)> {
    let mut fonts = crate::widget::fonts::standalone_fonts();
    let mut view = fonts.with_pixels_per_point(1.0);
    build_scene(mol, style, |job| view.layout_job(job))
}

// ─── SVG ───────────────────────────────────────────────────────────────────────

/// [`molecule_to_svg_with`] as the exported pictures are drawn ([`SvgOptions::default`]).
#[cfg(any(windows, test))]
pub(super) fn molecule_to_svg_styled(mol: &Molecule, style: &StyleConfig) -> Option<String> {
    molecule_to_svg_with(mol, style, &SvgOptions::default())
}

/// `mol` in `style` as an SVG: the structures' shadows (with [`SvgOptions::shadows`]), their ring
/// fills and bonds (with a hole cut under each label), each label glyph at egui's own layout
/// position, then the page objects (arrows, texts). The background stays transparent, with a
/// margin all round; the picture is in pixels at [`SCALE_FACTOR`] per unit. `None` when there is nothing to draw.
pub fn molecule_to_svg_with(
    mol: &Molecule,
    style: &StyleConfig,
    opts: &SvgOptions,
) -> Option<String> {
    let (scene, bounds) = layout_scene(mol, style)?;
    let list = DisplayList::from_scene(
        &scene,
        &RenderOpts {
            shadows: opts.shadows,
        },
    );
    Some(to_svg(&list, bounds, opts.font))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::molecule::{BondOrder, Shadow};
    use crate::render::svg::egui_font;

    /// Ethanol with its O labelled, a text with a named font and one without, all shadowed.
    fn sample() -> Molecule {
        let mut mol = Molecule::default();
        let c1 = mol.add_atom("C".to_string(), [0.0, 0.0], 0);
        let c2 = mol.add_atom("C".to_string(), [1.3, 0.75], 0);
        let o = mol.add_atom("O".to_string(), [2.6, 0.0], 0);
        mol.add_bond(c1, c2, BondOrder::Single);
        mol.add_bond(c2, o, BondOrder::Single);
        mol.add_text([0.0, 3.0], "{@Times New Roman:x}y");
        for atom in &mut mol.atoms {
            atom.shadow = Some(Shadow {
                color: [40, 50, 60, 128],
                offset: [0.2, 0.1],
                blur: 0.1,
            });
        }
        mol
    }

    fn with(font: SvgFont, shadows: bool) -> String {
        let opts = SvgOptions { font, shadows };
        molecule_to_svg_with(&sample(), &StyleConfig::default(), &opts).unwrap()
    }

    #[test]
    fn the_default_options_are_the_exported_pictures() {
        let default = SvgOptions::default();
        assert_eq!(
            default,
            SvgOptions {
                font: SvgFont::EguiBundled,
                shadows: true
            }
        );
        let styled = molecule_to_svg_styled(&sample(), &StyleConfig::default());
        assert_eq!(styled, Some(with(SvgFont::EguiBundled, true)));
    }

    #[test]
    fn text_is_written_in_the_font_asked_for() {
        let egui = egui_font().1;
        let bundled = with(SvgFont::EguiBundled, true);
        assert!(
            bundled.contains(&format!(r#"font-family="{egui}""#)),
            "{bundled}"
        );
        assert!(
            bundled.contains(&format!(r#"font-family="'Times New Roman', {egui}""#)),
            "{bundled}"
        );

        let host = with(SvgFont::HostSansSerif, true);
        assert!(host.contains(r#"font-family="sans-serif""#), "{host}");
        assert!(
            host.contains(r#"font-family="'Times New Roman', sans-serif""#),
            "{host}"
        );
        // Only the font differs: the glyphs are laid out (and placed) alike.
        assert_eq!(
            host.replace("sans-serif", &egui).len(),
            bundled.len(),
            "{host}\n{bundled}"
        );
    }

    #[test]
    fn shadows_off_leaves_out_the_shadow_filter() {
        for font in [SvgFont::EguiBundled, SvgFont::HostSansSerif] {
            let shadowed = with(font, true);
            assert!(
                shadowed.contains(r#"<g filter="url(#shadow0)">"#),
                "{shadowed}"
            );
            let plain = with(font, false);
            assert!(
                !plain.contains("filter") && !plain.contains("shadow"),
                "{plain}"
            );
            // The structure itself is drawn as with the shadow.
            assert_eq!(
                plain.matches("<line").count() * 2,
                shadowed.matches("<line").count()
            );
            assert!(plain.contains(">O</text>") && plain.contains(">x</text>"));
        }
    }
}
