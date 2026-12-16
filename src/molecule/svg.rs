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

    /// The picture's items of every kind, whole and in order (the labels are drawn in atom
    /// order, so the SVG is the same on every run): three structures casting shadows (one
    /// opaque, one translucent, one transparent) with a ring fill, a red bond, a blue label and a
    /// translucent text; brackets and curly arrows over a shadowed structure; a reaction with
    /// its table, arrow and text; and every kind of stereo bond. The numbers are those of the
    /// SVG writer before it drew from the display list. Windows only, as the other pins: the
    /// layout of a few glyphs could depend on the system's fonts.
    #[cfg(windows)]
    #[test]
    fn svgs_of_every_kind_of_item_are_pinned() {
        use crate::molecule::reaction_table::{edit_cell, new_table};
        use crate::molecule::{
            ArrowKind, BondStereo, BracketUsage, CurlyArrow, CurlyEnd, CurlyKind, PageObject,
            PageText, TextAlign,
        };
        use crate::reaction::BlockKind;
        use crate::reaction::edit::CellRef;

        fn shadow(mol: &mut Molecule, atoms: &[u32], shadow: Shadow) {
            for a in mol.atoms.iter_mut().filter(|a| atoms.contains(&a.id)) {
                a.shadow = Some(shadow);
            }
        }
        fn fnv(svg: &str) -> u64 {
            svg.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
                (h ^ b as u64).wrapping_mul(0x100_0000_01b3)
            })
        }

        let three_shadows = {
            let mut m = Molecule::default();
            let c1 = m.add_atom("C".to_string(), [0.0, 0.0], 0);
            let c2 = m.add_atom("C".to_string(), [1.3, 0.75], 0);
            let o = m.add_atom("O".to_string(), [2.6, 0.0], 0);
            m.add_bond(c1, c2, BondOrder::Single);
            let co = m.add_bond(c2, o, BondOrder::Single);
            m.bond_by_id_mut(co).unwrap().color = Some([220, 20, 30, 255]);
            m.atom_by_id_mut(o).unwrap().color = Some([10, 40, 230, 255]);
            let t = m.add_text([0.0, 3.0], "THF");
            if let Some(PageObject::Text(t)) = m.object_by_id_mut(t) {
                t.color = Some([0, 128, 0, 128]);
            }
            let n = m.add_atom("N".to_string(), [6.0, 0.0], 0);
            let tri: Vec<u32> = [[0.0, 4.0], [1.5, 4.0], [0.75, 5.3]]
                .into_iter()
                .map(|p| m.add_atom("C".into(), p, 0))
                .collect();
            for k in 0..3 {
                m.add_bond(tri[k], tri[(k + 1) % 3], BondOrder::Single);
            }
            m.set_ring_fill(tri.clone(), [0, 200, 0, 255]);
            let s = |color| Shadow {
                color,
                offset: [0.15, 0.2],
                blur: 0.12,
            };
            shadow(&mut m, &[c1, c2, o], s([1, 2, 3, 255]));
            shadow(&mut m, &tri, s([4, 5, 6, 200]));
            shadow(&mut m, &[n], s([7, 8, 9, 0]));
            m
        };

        let brackets_and_curly_arrows = {
            let mut m = Molecule::default();
            let c = m.add_atom("C".to_string(), [0.0, 0.0], 0);
            let o = m.add_atom("O".to_string(), [1.3, 0.75], 0);
            let h = m.add_atom("H".to_string(), [2.6, 0.0], 0);
            let c2 = m.add_atom("C".to_string(), [-1.3, 0.75], 0);
            m.add_bond(c2, c, BondOrder::Single);
            let co = m.add_bond(c, o, BondOrder::Single);
            m.add_bond(o, h, BondOrder::Single);
            m.add_bracket(&[c, c2].into(), BracketUsage::Sru);
            m.add_bracket(&[o].into(), BracketUsage::MultipleGroup);
            let onto_h = CurlyArrow::new(
                CurlyEnd::Bond { bond: co, onto: o },
                CurlyEnd::Atom(h),
                CurlyKind::Single,
            );
            m.add_curly_arrow(onto_h);
            let onto_c = CurlyArrow::new(CurlyEnd::Atom(o), CurlyEnd::Atom(c2), CurlyKind::Pair);
            m.add_curly_arrow(onto_c);
            shadow(&mut m, &[c, c2], Shadow::default());
            m
        };

        let reaction_with_a_table = {
            let mut m = Molecule::default();
            let atoms = |m: &mut Molecule, atoms: &[(&str, [f32; 2])]| -> Vec<u32> {
                atoms
                    .iter()
                    .map(|&(el, p)| m.add_atom(el.into(), p, 0))
                    .collect()
            };
            let bonds = |m: &mut Molecule, pairs: &[(u32, u32)]| {
                for &(a, b) in pairs {
                    m.add_bond(a, b, BondOrder::Single);
                }
            };
            let r = atoms(
                &mut m,
                &[
                    ("Cl", [2.0, 5.0]),
                    ("C", [3.3, 4.25]),
                    ("C", [4.6, 5.0]),
                    ("C", [5.9, 4.25]),
                    ("O", [4.6, 6.5]),
                ],
            );
            bonds(
                &mut m,
                &[(r[0], r[1]), (r[1], r[2]), (r[2], r[3]), (r[2], r[4])],
            );
            m.add_arrow([8.0, 5.0], [12.0, 5.0], ArrowKind::Reaction);
            m.push_object(PageObject::Text(PageText {
                id: 0,
                pos: [10.0, 4.4],
                text: "NaH".into(),
                align: TextAlign::Center,
                source: None,
                color: None,
            }));
            let p = atoms(
                &mut m,
                &[
                    ("C", [14.0, 5.0]),
                    ("C", [15.5, 5.0]),
                    ("O", [14.75, 3.7]),
                    ("C", [16.25, 6.3]),
                ],
            );
            bonds(
                &mut m,
                &[(p[0], p[1]), (p[1], p[2]), (p[2], p[0]), (p[1], p[3])],
            );
            let t = new_table(&m, None).unwrap();
            let mass = CellRef::new(BlockKind::Reactants, 0, 4);
            let t = edit_cell(&m, &t, mass, "4.00 g").unwrap().unwrap();
            m.push_object(PageObject::Table(t));
            let all: Vec<u32> = m.atoms.iter().map(|a| a.id).collect();
            let flat = Shadow {
                color: [0, 0, 0, 100],
                offset: [0.1, 0.1],
                blur: 0.0,
            };
            shadow(&mut m, &all, flat);
            m
        };

        let stereo_bonds = {
            let mut m = Molecule::default();
            let kinds = [
                BondStereo::WedgeUp,
                BondStereo::WedgeDown,
                BondStereo::Bold,
                BondStereo::Dashed,
                BondStereo::Wavy,
                BondStereo::Hashed,
                BondStereo::HollowWedge,
                BondStereo::Dative,
            ];
            for (i, kind) in kinds.into_iter().enumerate() {
                let y = i as f32 * 1.2;
                let a = m.add_atom("C".to_string(), [0.0, y], 0);
                let el = if i % 2 == 0 { "Cl" } else { "C" };
                let b = m.add_atom(el.to_string(), [1.5, y], 0);
                let bond = m.add_bond(a, b, BondOrder::Single);
                m.bond_by_id_mut(bond).unwrap().stereo = kind;
            }
            let a = m.add_atom("C".to_string(), [3.0, 0.0], 0);
            let b = m.add_atom("N".to_string(), [4.5, 0.0], 1);
            m.add_bond(a, b, BondOrder::Triple);
            m
        };

        let style = StyleConfig::default();
        for (mol, pinned) in [
            (three_shadows, (4068, 14024763634705361395)),
            (brackets_and_curly_arrows, (14589, 15733537356064708163)),
            (reaction_with_a_table, (40548, 16101827260310111436)),
            (stereo_bonds, (7029, 16526087944656742564)),
        ] {
            let svg = molecule_to_svg_with(&mol, &style, &SvgOptions::default()).unwrap();
            assert_eq!((svg.len(), fnv(&svg)), pinned, "{svg}");
        }
    }
}
