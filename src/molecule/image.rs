//! Render a `Molecule` to a bitmap (Windows DIB) / PNG / EMF for the clipboard, like ChemDraw's
//! image flavor. The raster path draws to an SVG, rasterized with resvg; the EMF path draws GDI
//! and EMF+ records. Windows-only (depends on resvg).
//!
//! Both paths build their geometry from [`crate::widget::scene`], the same primitives the
//! on-screen editor draws, so the picture matches the canvas (scale [`SCALE_FACTOR`]). Label
//! glyphs sit at egui's own layout coordinates in the drawing's fonts (Arial by default).
//!
//! The SVG is written by [`crate::render::svg`] (API re-exported here), the EMF by
//! [`crate::render::emf`].

use super::Molecule;
#[cfg(test)]
use super::svg::build_scene;
pub use super::svg::{SvgFont, SvgOptions, molecule_to_svg_with};
use super::svg::{layout_scene, molecule_to_svg_styled};
use crate::config::StyleConfig;
#[cfg(test)]
use crate::render::emf::{EMF_UNITS, OutlineSegment, glyph_outlines};
use crate::render::svg::font_database;
#[cfg(test)]
use crate::render::svg::{MARGIN_PX, push_glyphs_svg};
use crate::render::{DisplayList, RenderOpts};
use crate::widget::SCALE_FACTOR;
use crate::widget::fonts::{FontSet, with_fonts};

/// Render the molecule in `style` to an RGBA pixmap. `background` paints an opaque fill (e.g.
/// white); None leaves the background transparent.
fn render_pixmap(
    mol: &Molecule,
    style: &StyleConfig,
    background: Option<resvg::tiny_skia::Color>,
) -> Option<resvg::tiny_skia::Pixmap> {
    if mol.draws_nothing() {
        return None;
    }
    let svg = with_fonts(FontSet::Office, || molecule_to_svg_styled(mol, style))?;
    let opt = resvg::usvg::Options { fontdb: font_database(), ..Default::default() };
    let tree = resvg::usvg::Tree::from_str(&svg, &opt).ok()?;

    let size = tree.size();
    let w = size.width().ceil() as u32;
    let h = size.height().ceil() as u32;
    if w == 0 || h == 0 || w > 4000 || h > 4000 {
        return None;
    }
    let mut pixmap = resvg::tiny_skia::Pixmap::new(w, h)?;
    if let Some(color) = background {
        pixmap.fill(color);
    }
    resvg::render(&tree, resvg::tiny_skia::Transform::identity(), &mut pixmap.as_mut());
    Some(pixmap)
}

/// Points per pixel of the drawing: its 1.5-unit bond is ChemDraw's 14.4 pt one.
pub const PT_PER_PX: f32 = 14.4 / (1.5 * SCALE_FACTOR);

/// A picture of the structure for a document (transparent PNG, at most `max_side` pixels a
/// side), drawn in ChemDraw's style, and the size it is drawn at, in points at ChemDraw's
/// scale. `None` with no atoms.
pub fn preview_png(mol: &Molecule, max_side: u32) -> Option<(Vec<u8>, [f32; 2])> {
    if mol.draws_nothing() {
        return None;
    }
    let svg = with_fonts(FontSet::Office, || molecule_to_svg_styled(mol, &StyleConfig::chemdraw()))?;
    let opt = resvg::usvg::Options { fontdb: font_database(), ..Default::default() };
    let tree = resvg::usvg::Tree::from_str(&svg, &opt).ok()?;
    let size = tree.size();
    let scale = (max_side as f32 / size.width().max(size.height())).min(1.0);
    let w = (size.width() * scale).ceil().max(1.0) as u32;
    let h = (size.height() * scale).ceil().max(1.0) as u32;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(w, h)?;
    resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(scale, scale), &mut pixmap.as_mut());
    let png = pixmap.encode_png().ok()?;
    Some((png, [size.width() * PT_PER_PX, size.height() * PT_PER_PX]))
}

/// An empty transparent PNG of `w` × `h` pixels (the picture of an object with nothing drawn yet).
pub fn blank_png(w: u32, h: u32) -> Vec<u8> {
    resvg::tiny_skia::Pixmap::new(w.max(1), h.max(1)).and_then(|p| p.encode_png().ok()).unwrap_or_default()
}

/// PNG bytes of the structure with a TRANSPARENT background (modern Office pastes the registered
/// "PNG" format as an image).
pub fn molecule_to_png(mol: &Molecule) -> Option<Vec<u8>> {
    molecule_to_png_styled(mol, &StyleConfig::default())
}

/// [`molecule_to_png`] in `style` (the canvas's, so the picture is what the canvas shows).
pub fn molecule_to_png_styled(mol: &Molecule, style: &StyleConfig) -> Option<Vec<u8>> {
    render_pixmap(mol, style, None)?.encode_png().ok()
}

/// CF_DIB byte blob: BITMAPINFOHEADER + bottom-up 24bpp BI_RGB pixels — the most broadly
/// accepted DIB layout. (32bpp/top-down DIBs are rejected by some apps, incl. PowerPoint, which
/// then falls back to pasting our text.)
pub fn molecule_to_dib(mol: &Molecule) -> Option<Vec<u8>> {
    molecule_to_dib_styled(mol, &StyleConfig::default())
}

/// [`molecule_to_dib`] in `style` (the canvas's, so the picture is what the canvas shows).
pub fn molecule_to_dib_styled(mol: &Molecule, style: &StyleConfig) -> Option<Vec<u8>> {
    // 24bpp DIB can't carry alpha, so keep the legacy raster on white.
    let pixmap = render_pixmap(mol, style, Some(resvg::tiny_skia::Color::WHITE))?;
    let (w, h) = (pixmap.width() as usize, pixmap.height() as usize);
    let rgba = pixmap.data();
    let stride = (w * 3 + 3) & !3; // each row padded to a 4-byte boundary
    let image_size = stride * h;

    let mut dib = Vec::with_capacity(40 + image_size);
    dib.extend_from_slice(&40u32.to_le_bytes());
    dib.extend_from_slice(&(w as i32).to_le_bytes());
    dib.extend_from_slice(&(h as i32).to_le_bytes()); // positive = bottom-up
    dib.extend_from_slice(&1u16.to_le_bytes()); // planes
    dib.extend_from_slice(&24u16.to_le_bytes()); // bpp
    dib.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
    dib.extend_from_slice(&(image_size as u32).to_le_bytes());
    dib.extend_from_slice(&0i32.to_le_bytes());
    dib.extend_from_slice(&0i32.to_le_bytes());
    dib.extend_from_slice(&0u32.to_le_bytes());
    dib.extend_from_slice(&0u32.to_le_bytes());
    // Bottom-up rows; RGBA → BGR; pad each row to `stride`.
    for row in (0..h).rev() {
        let start = row * w * 4;
        for px in rgba[start..start + w * 4].as_chunks::<4>().0 {
            dib.extend_from_slice(&[px[2], px[1], px[0]]);
        }
        dib.resize(dib.len() + (stride - w * 3), 0);
    }
    Some(dib)
}

/// The molecule as SVG in the default style; `None` when there is nothing to draw.
#[cfg(test)]
fn molecule_to_svg(mol: &Molecule) -> Option<String> {
    molecule_to_svg_styled(mol, &StyleConfig::default())
}

// --- EMF (GDI vector) path ---

/// Render the molecule to an Enhanced Metafile and return the HENHMETAFILE handle, for
/// CF_ENHMETAFILE (what Office pastes as a picture, and an embedded OLE object's presentation).
/// None if empty. The caller owns the handle.
pub fn molecule_to_emf(mol: &Molecule) -> Option<isize> {
    molecule_to_emf_styled(mol, &StyleConfig::default())
}

/// [`molecule_to_emf`] in `style`, drawn by [`crate::render::emf::to_emf`]. An EMF+ dual
/// metafile: EMF+ players (Office) draw true alpha, GDI players blend translucent colours over
/// white.
pub fn molecule_to_emf_styled(mol: &Molecule, style: &StyleConfig) -> Option<isize> {
    if mol.draws_nothing() {
        return None;
    }
    with_fonts(FontSet::Office, || {
        let (scene, bounds) = layout_scene(mol, style)?;
        let list = DisplayList::from_scene(&scene, &RenderOpts::default());
        crate::render::emf::to_emf(&list, bounds)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::molecule::{BondOrder, BondStereo};

    /// Labeled heteroatoms (O, N with H), a placed double bond, a solid wedge and a ring fill.
    fn bounds_sample() -> Molecule {
        let mut m = Molecule::default();
        let c1 = m.add_atom("C".to_string(), [0.0, 0.0], 0);
        let c2 = m.add_atom("C".to_string(), [1.5, 0.0], 0);
        let c3 = m.add_atom("C".to_string(), [0.75, 1.3], 0);
        let o = m.add_atom("O".to_string(), [-1.0, -0.8], 0);
        let n = m.add_atom("N".to_string(), [2.6, 0.9], 0);
        m.add_bond(c1, c2, BondOrder::Double);
        m.add_bond(c2, c3, BondOrder::Single);
        m.add_bond(c3, c1, BondOrder::Single);
        let w = m.add_bond(c1, o, BondOrder::Single);
        m.bond_by_id_mut(w).unwrap().stereo = BondStereo::WedgeUp;
        m.add_bond(c2, n, BondOrder::Single);
        m.set_ring_fill(vec![c1, c2, c3], [0, 200, 0, 128]);
        m
    }

    /// Pins the exported picture's bounds (atoms ∪ ring fills ∪ bonds ∪ labels) to fixed numbers,
    /// so moving the bounds computation cannot shift the picture's size or placement.
    #[test]
    fn scene_bounds_are_pinned() {
        let mol = bounds_sample();
        let style = StyleConfig::default();
        let mut fonts = egui::epaint::text::Fonts::new(
            egui::epaint::text::TextOptions::default(),
            egui::FontDefinitions::default(),
        );
        let mut view = fonts.with_pixels_per_point(1.0);
        let (_, b) = build_scene(&mol, &style, |job| view.layout_job(job)).unwrap();
        let expected = [-106.156, -70.0, 205.068, 80.333];
        for (got, want) in [b.min.x, b.min.y, b.max.x, b.max.y].into_iter().zip(expected) {
            assert!((got - want).abs() < 1e-3, "bounds {b:?}, expected {expected:?}");
        }
        let svg = molecule_to_svg(&mol).unwrap();
        assert!(
            svg.starts_with(
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="335" height="174" viewBox="0 0 335 174"><g transform="translate(118.156,82.000)">"#
            ),
            "picture size and placement: {}",
            &svg[..120]
        );
    }

    /// Pins the whole SVG (FNV-1a of its sorted elements: label order comes from a `HashMap`) of
    /// a structure exercising most drawing rules.
    #[test]
    fn svg_output_is_pinned() {
        let mut mol = bounds_sample();
        let n = mol.atoms[4].id;
        for (i, y) in [(0, 0.9), (1, -0.1)] {
            let h = mol.add_atom("H".to_string(), [3.4 + i as f32 * 0.1, y], 0);
            mol.atom_by_id_mut(h).unwrap().group_h = true;
            mol.add_bond(n, h, BondOrder::Single);
        }
        let c4 = mol.add_atom("C".to_string(), [0.75, 2.8], 0);
        mol.add_bond(mol.atoms[2].id, c4, BondOrder::Double);
        let s = mol.add_atom("S".to_string(), [-0.5, 3.5], -1);
        mol.add_bond(c4, s, BondOrder::Single);
        let svg = molecule_to_svg(&mol).unwrap();
        assert!(!svg.contains(">H</text><text x=\"3"), "the group hydrogens fold into NH2");
        let mut elements: Vec<&str> = svg.split('<').collect();
        elements.sort_unstable();
        let fnv = elements
            .concat()
            .bytes()
            .fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3));
        assert_eq!((svg.len(), fnv), (2385, 3036018577948017926), "{svg}");
    }

    #[test]
    fn preview_is_drawn_at_chemdraws_scale() {
        let mut mol = Molecule::default();
        let a = mol.add_atom("C".to_string(), [0.0, 0.0], 0);
        let b = mol.add_atom("C".to_string(), [1.5, 0.0], 0);
        mol.add_bond(a, b, crate::molecule::BondOrder::Single);
        let (png, [w, h]) = preview_png(&mol, 2400).expect("a picture");
        assert_eq!(&png[1..4], b"PNG");
        // One 14.4 pt bond plus the margins on both sides.
        assert!((w - (14.4 + 2.0 * MARGIN_PX * PT_PER_PX)).abs() < 2.0, "width {w} pt");
        assert!(h > 0.0);
        let (small, _) = preview_png(&mol, 20).unwrap();
        let width = u32::from_be_bytes([small[16], small[17], small[18], small[19]]);
        assert!(width <= 20, "fits {width}");
        assert!(preview_png(&Molecule::default(), 100).is_none());
        assert_eq!(&blank_png(4, 2)[1..4], b"PNG");
    }

    #[test]
    fn svg_draws_bonds_and_heteroatom_labels() {
        let mut mol = Molecule::default();
        let c = mol.add_atom("C".to_string(), [0.0, 0.0], 0);
        let o = mol.add_atom("O".to_string(), [1.5, 0.0], 0);
        mol.add_bond(c, o, BondOrder::Double);
        let svg = molecule_to_svg(&mol).unwrap();
        assert!(svg.starts_with("<svg"));
        assert!(svg.ends_with("</svg>"));
        assert_eq!(svg.matches("<line").count(), 2, "double bond renders two lines");
        assert!(svg.contains(">O</text>"), "oxygen gets a label");
        assert!(!svg.contains(">C</text>"), "carbon stays a skeletal vertex");
    }

    /// Arrows and text are part of the picture, and are enough of one on their own.
    #[test]
    fn svg_and_emf_draw_arrows_and_text() {
        use crate::molecule::ArrowKind;
        let mut mol = Molecule::default();
        mol.add_arrow([0.0, 0.0], [4.5, 0.0], ArrowKind::Reaction);
        mol.add_arrow([0.0, 2.0], [4.5, 2.0], ArrowKind::Equilibrium);
        mol.add_text([0.5, -0.5], "K_2CO_3");
        let svg = molecule_to_svg(&mol).expect("arrows alone are a picture");
        assert_eq!(svg.matches("<line").count(), 3, "one shaft, and two for the equilibrium");
        assert_eq!(svg.matches("<polygon").count(), 4, "a full head is two triangles, a half head one");
        assert!(svg.contains(">K</text>") && svg.contains(">O</text>"), "{svg}");
        assert!(molecule_to_png(&mol).is_some());
        let emf = molecule_to_emf(&mol).expect("an EMF of the arrows");
        #[link(name = "gdi32")]
        unsafe extern "system" {
            fn DeleteEnhMetaFile(h: isize) -> i32;
        }
        unsafe { DeleteEnhMetaFile(emf) };
    }

    /// Named fonts reach the SVG (by name, with egui's font after them) and Symbol text is drawn
    /// as its Greek.
    #[test]
    fn svg_and_emf_draw_texts_in_their_fonts() {
        let mut mol = Molecule::default();
        mol.add_text([0.0, 0.0], "{@Times New Roman,14:x}{@Symbol:p}y");
        let svg = molecule_to_svg(&mol).expect("text alone is a picture");
        assert!(svg.contains("font-family=\"'Times New Roman', ") && svg.contains(">x</text>"), "{svg}");
        assert!(svg.contains(">π</text>") && !svg.contains(">p</text>"), "{svg}");
        assert!(molecule_to_png(&mol).is_some());
        let emf = molecule_to_emf(&mol).expect("an EMF of the text");
        #[link(name = "gdi32")]
        unsafe extern "system" {
            fn DeleteEnhMetaFile(h: isize) -> i32;
        }
        unsafe { DeleteEnhMetaFile(emf) };
    }

    /// Bold in a font with a bold face is in the SVG once, as that family with the weight bold,
    /// and once in the metafile's outlines; saving keeps the font's own name and the bold.
    #[test]
    fn bold_in_a_named_font_is_drawn_once_and_saved_by_name() {
        use crate::molecule::cdx;
        if crate::widget::fonts::system_face("Georgia", true, false).is_none() {
            eprintln!("skipped: no Georgia Bold");
            return;
        }
        let mut mol = Molecule::default();
        mol.add_text([0.0, 0.0], "{@Georgia:**x**}");
        let svg = molecule_to_svg(&mol).unwrap();
        assert_eq!(svg.matches(">x</text>").count(), 1, "{svg}");
        assert!(svg.contains("font-family=\"'Georgia', ") && svg.contains(r#" font-weight="bold""#), "{svg}");
        let start = svg.find("<text").unwrap();
        let glyphs = &svg[start..svg.rfind("</text>").unwrap() + 7];
        let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(50.0, 50.0));
        assert_eq!(glyph_outlines(bounds, |s| s.push_str(glyphs)).len(), 1);

        // The base font has no bold face: twice, and not made bold a second way.
        let mut base = Molecule::default();
        base.add_text([0.0, 0.0], "**x**");
        let svg = molecule_to_svg(&base).unwrap();
        assert_eq!(svg.matches(">x</text>").count(), 2, "{svg}");
        assert!(!svg.contains("font-weight"), "{svg}");

        let texts = |m: &Molecule| m.objects.iter().filter_map(|o| Some(o.as_text()?.text.clone())).collect::<Vec<_>>();
        let (xml, bytes) = (cdx::molecule_to_cdxml(&mol), cdx::molecule_to_cdx_document(&mol));
        let json = serde_json::to_string(&mol).unwrap();
        assert!(!xml.contains("Georgia Bold") && !json.contains("Georgia Bold"));
        for back in [
            cdx::read_cdxml(&xml).unwrap().molecule,
            cdx::read_cdx(&bytes).unwrap().molecule,
            serde_json::from_str(&json).unwrap(),
        ] {
            let lines = back.objects[0].as_text().unwrap().lines();
            let style = lines[0].spans[0].style;
            assert!(
                style.bold && style.font == Some(crate::widget::fonts::FontName::new("Georgia")),
                "{:?}",
                texts(&back)
            );
        }
    }

    #[test]
    fn labels_cut_holes_instead_of_painting_white() {
        let mut mol = Molecule::default();
        let c = mol.add_atom("C".to_string(), [0.0, 0.0], 0);
        let o = mol.add_atom("O".to_string(), [1.5, 0.0], 0);
        mol.add_bond(c, o, BondOrder::Single);
        let svg = molecule_to_svg(&mol).unwrap();
        assert!(svg.contains(r#"<mask id="labels""#), "labels mask the drawing");
        assert!(svg.contains(r#"mask="url(#labels)""#));
        assert_eq!(svg.matches(r#"fill="white""#).count(), 1, "the only white is the mask's own");

        // Without labels there is no mask at all.
        let mut bare = Molecule::default();
        let a = bare.add_atom("C".to_string(), [0.0, 0.0], 0);
        let b = bare.add_atom("C".to_string(), [1.5, 0.0], 0);
        bare.add_bond(a, b, BondOrder::Single);
        assert!(!molecule_to_svg(&bare).unwrap().contains("mask"));

        // The preview has a transparent background and no white box behind the label.
        let (png, _) = preview_png(&mol, 2400).unwrap();
        let pixmap = resvg::tiny_skia::Pixmap::decode_png(&png).unwrap();
        assert!(pixmap.data().as_chunks::<4>().0.iter().any(|p| p[3] == 0), "background is transparent");
        assert!(!pixmap.data().as_chunks::<4>().0.contains(&[255, 255, 255, 255]), "no white boxes");
    }

    #[test]
    fn svg_renders_wedge_and_ring_fill() {
        // Solid wedge → a black polygon; a filled ring → a translucent polygon.
        let mut mol = Molecule::default();
        let a = mol.add_atom("C".to_string(), [0.0, 0.0], 0);
        let b = mol.add_atom("C".to_string(), [1.5, 0.0], 0);
        let bond = mol.add_bond(a, b, BondOrder::Single);
        mol.bond_by_id_mut(bond).unwrap().stereo = BondStereo::WedgeUp;
        let svg = molecule_to_svg(&mol).unwrap();
        assert!(svg.contains(r#"fill="black""#), "solid wedge is a black polygon");

        // A triangle ring, filled green.
        let mut ring = Molecule::default();
        let r1 = ring.add_atom("C".to_string(), [0.0, 0.0], 0);
        let r2 = ring.add_atom("C".to_string(), [1.5, 0.0], 0);
        let r3 = ring.add_atom("C".to_string(), [0.75, 1.3], 0);
        ring.add_bond(r1, r2, BondOrder::Single);
        ring.add_bond(r2, r3, BondOrder::Single);
        ring.add_bond(r3, r1, BondOrder::Single);
        ring.set_ring_fill(vec![r1, r2, r3], [0, 200, 0, 128]);
        let svg = molecule_to_svg(&ring).unwrap();
        assert!(svg.contains("fill-opacity"), "ring fill is a translucent polygon");
        assert!(svg.contains("rgb(0,200,0)"), "ring fill keeps its color");
    }

    /// Ethanol, its C–O bond red and its O blue, beside a translucent green text.
    fn coloured() -> Molecule {
        let mut mol = Molecule::default();
        let c1 = mol.add_atom("C".to_string(), [0.0, 0.0], 0);
        let c2 = mol.add_atom("C".to_string(), [1.3, 0.75], 0);
        let o = mol.add_atom("O".to_string(), [2.6, 0.0], 0);
        mol.add_bond(c1, c2, BondOrder::Single);
        let co = mol.add_bond(c2, o, BondOrder::Single);
        mol.bond_by_id_mut(co).unwrap().color = Some([220, 20, 30, 255]);
        mol.atom_by_id_mut(o).unwrap().color = Some([10, 40, 230, 255]);
        let t = mol.add_text([0.0, 3.0], "THF");
        if let Some(crate::molecule::PageObject::Text(t)) = mol.object_by_id_mut(t) {
            t.color = Some([0, 128, 0, 128]);
        }
        mol
    }

    #[test]
    fn svg_draws_line_and_text_colours_independently() {
        let svg = molecule_to_svg(&coloured()).unwrap();
        assert!(svg.contains(r#"stroke="rgb(220,20,30)""#), "the red bond's lines: {svg}");
        let mut wedged = coloured();
        let co = wedged.bonds.iter().find(|b| b.color.is_some()).unwrap().id;
        wedged.bond_by_id_mut(co).unwrap().stereo = BondStereo::WedgeUp;
        let wedge = molecule_to_svg(&wedged).unwrap();
        assert!(wedge.contains(r#"fill="rgb(220,20,30)"/>"#), "the red bond's wedge: {wedge}");
        assert!(svg.contains(r#"stroke="black""#), "the C–C bond stays black");
        let glyphs =
            |ch: char| -> Vec<&str> { svg.split("<text ").filter(|t| t.contains(&format!(">{ch}</text>"))).collect() };
        assert!(glyphs('O').iter().all(|t| t.contains(r#"fill="rgb(10,40,230)""#)), "the O is blue: {svg}");
        // The label's H (THF's H is the text's).
        assert_eq!(
            glyphs('H').iter().filter(|t| t.contains(r#"fill="rgb(10,40,230)""#)).count(),
            1,
            "and its H: {svg}"
        );
        assert!(!svg.contains(r#"stroke="rgb(10,40,230)""#), "the label's colour is not the bond's");
        assert!(
            glyphs('T').iter().all(|t| t.contains(r#"fill="rgb(0,128,0)" fill-opacity="0.502""#)),
            "the translucent green text: {svg}"
        );
        assert!(!svg.contains("feDropShadow"), "no shadow unless set");
    }

    /// Give every atom of `atoms` the shadow `shadow` (their structure casts it).
    fn shadow_atoms(mol: &mut Molecule, atoms: &[u32], shadow: crate::molecule::Shadow) {
        for a in mol.atoms.iter_mut().filter(|a| atoms.contains(&a.id)) {
            a.shadow = Some(shadow);
        }
    }

    fn shadow_all(mol: &mut Molecule, shadow: crate::molecule::Shadow) {
        let ids: Vec<u32> = mol.atoms.iter().map(|a| a.id).collect();
        shadow_atoms(mol, &ids, shadow);
    }

    #[test]
    fn svg_casts_the_shadow_of_the_structures_only() {
        let mut mol = coloured();
        let plain = molecule_to_svg(&mol).unwrap();
        shadow_all(&mut mol, crate::molecule::Shadow { color: [40, 50, 60, 128], offset: [0.2, 0.1], blur: 0.1 });
        let svg = molecule_to_svg(&mol).unwrap();
        // Blurred, moved and flooded alpha of a copy of what casts it.
        assert!(
            svg.contains(r#"<feGaussianBlur in="SourceAlpha" stdDeviation="2.500"/><feOffset dx="10.000" dy="5.000" result="cast"/><feFlood flood-color="rgb(40,50,60)" flood-opacity="0.502"/><feComposite in2="cast" operator="in"/>"#),
            "{svg}"
        );
        // The shadow's group holds a copy of the bonds and labels, before the structure itself,
        // and the page text after both casts none.
        let group = svg.find(r#"<g filter="url(#shadow0)">"#).expect("a shadowed group");
        // The structure itself is the last group through the labels' mask.
        let structure = svg.rfind(r#"<g mask="url(#labels)">"#).unwrap();
        let shadow = &svg[group..structure];
        assert!(shadow.contains("<line") && shadow.contains(">O</text>"), "{svg}");
        let foreground = &svg[structure..];
        assert_eq!(foreground.matches("<line").count(), shadow.matches("<line").count(), "every bond, once each");
        let text = svg.find(">T</text>").unwrap();
        assert!(text > structure && !shadow.contains(">T</text>"), "the text casts no shadow: {svg}");
        // The picture grows to hold the shadow.
        let width = |s: &str| s.split("width=\"").nth(1).unwrap().split('"').next().unwrap().parse::<f32>().unwrap();
        assert!(width(&svg) > width(&plain), "{} vs {}", width(&svg), width(&plain));
        // And the raster shows it.
        assert!(render_pixmap(&mol, &StyleConfig::default(), None).is_some());
    }

    /// Ethanol beside a lone, labelled nitrogen: two structures.
    fn two_structures() -> (Molecule, Vec<u32>, u32) {
        let mut mol = coloured();
        let ethanol: Vec<u32> = mol.atoms.iter().map(|a| a.id).collect();
        let n = mol.add_atom("N".to_string(), [6.0, 0.0], 0);
        (mol, ethanol, n)
    }

    #[test]
    fn svg_shadows_only_the_shadowed_structure() {
        let (mut mol, ethanol, n) = two_structures();
        shadow_atoms(&mut mol, &[n], crate::molecule::Shadow::default());
        let svg = molecule_to_svg(&mol).unwrap();
        assert_eq!(svg.matches("<filter ").count(), 1, "{svg}");
        let group = svg.find(r#"<g filter="url(#shadow0)">"#).unwrap();
        let end = svg.rfind(r#"<g mask="url(#labels)">"#).unwrap();
        let shadow = &svg[group..end];
        // The nitrogen's label (NH3) casts it; ethanol's bonds and its O do not.
        assert!(shadow.contains(">N</text>"), "{shadow}");
        assert!(!shadow.contains(">O</text>") && !shadow.contains("<line"), "{shadow}");

        // Shadowing ethanol instead: its bonds and O, not the nitrogen.
        let (mut mol, ..) = two_structures();
        shadow_atoms(&mut mol, &ethanol[..1], crate::molecule::Shadow::default());
        let svg = molecule_to_svg(&mol).unwrap();
        let group = svg.find(r#"<g filter="url(#shadow0)">"#).unwrap();
        let end = svg.rfind(r#"<g mask="url(#labels)">"#).unwrap();
        let shadow = &svg[group..end];
        assert_eq!(shadow.matches("<line").count(), 2, "{shadow}");
        assert!(shadow.contains(">O</text>") && !shadow.contains(">N</text>"), "{shadow}");
    }

    /// Every structure's shadow comes before any structure's ring fills, bonds and labels, which
    /// come in that order.
    #[test]
    fn svg_draws_all_shadows_then_ring_fills_then_bonds_then_labels() {
        let (mut mol, ethanol, n) = two_structures();
        let tri: Vec<u32> =
            [[0.0, 4.0], [1.5, 4.0], [0.75, 5.3]].into_iter().map(|p| mol.add_atom("C".into(), p, 0)).collect();
        for k in 0..3 {
            mol.add_bond(tri[k], tri[(k + 1) % 3], BondOrder::Single);
        }
        mol.set_ring_fill(tri.clone(), [0, 200, 0, 255]);
        shadow_atoms(&mut mol, &ethanol, crate::molecule::Shadow { color: [1, 2, 3, 255], ..Default::default() });
        shadow_atoms(&mut mol, &tri, crate::molecule::Shadow { color: [4, 5, 6, 255], ..Default::default() });
        shadow_atoms(&mut mol, &[n], crate::molecule::Shadow { color: [7, 8, 9, 255], ..Default::default() });
        let svg = molecule_to_svg(&mol).unwrap();
        let at = |needle: &str| svg.find(needle).unwrap_or_else(|| panic!("{needle} in {svg}"));
        let shadows = [at(r#"url(#shadow0)">"#), at(r#"url(#shadow1)">"#), at(r#"url(#shadow2)">"#)];
        assert!(svg.contains("rgb(1,2,3)") && svg.contains("rgb(4,5,6)") && svg.contains("rgb(7,8,9)"));
        // The ring fills come just before the bonds' masked group (the labels do not cut them).
        let masked = svg.rfind(r#"<g mask="url(#labels)">"#).unwrap();
        let structures = svg[..masked].rfind("<polygon").unwrap();
        assert!(shadows.iter().all(|&s| s < structures), "{svg}");
        let foreground = &svg[structures..];
        let fill = foreground.find("<polygon").unwrap();
        let bond = foreground.find("<line").unwrap();
        let label = foreground.find("<text").unwrap();
        assert!(fill < bond && bond < label, "{foreground}");
    }

    /// A shadow is under every structure, not only its own: one cast right onto another
    /// structure's red bond leaves the bond red.
    #[test]
    fn a_shadow_cast_onto_another_structure_goes_under_it() {
        let mut mol = Molecule::default();
        // The red bond comes first, the one casting a shadow onto it second.
        let a = mol.add_atom("C".into(), [0.0, 1.0], 0);
        let b = mol.add_atom("C".into(), [1.5, 1.0], 0);
        let red = mol.add_bond(a, b, BondOrder::Single);
        mol.bond_by_id_mut(red).unwrap().color = Some([255, 0, 0, 255]);
        let c = mol.add_atom("C".into(), [0.0, 0.0], 0);
        let d = mol.add_atom("C".into(), [1.5, 0.0], 0);
        mol.add_bond(c, d, BondOrder::Single);
        shadow_atoms(
            &mut mol,
            &[c, d],
            crate::molecule::Shadow { color: [0, 255, 0, 255], offset: [0.0, 1.0], blur: 0.0 },
        );
        let pixmap = render_pixmap(&mol, &StyleConfig::default(), None).unwrap();
        let count = |f: &dyn Fn(u8, u8, u8) -> bool| {
            pixmap.pixels().iter().filter(|p| p.alpha() == 255 && f(p.red(), p.green(), p.blue())).count()
        };
        let (reds, greens) = (count(&|r, g, _| r > 200 && g < 60), count(&|r, g, _| g > 200 && r < 60));
        assert!(reds > 20 && greens * 10 < reds, "{reds} red, {greens} green pixels");
    }

    #[test]
    fn emf_draws_colours_and_the_shadows() {
        unsafe extern "system" {
            fn DeleteEnhMetaFile(h: isize) -> i32;
        }
        let (mut mol, _, n) = two_structures();
        shadow_atoms(&mut mol, &[n], crate::molecule::Shadow::default());
        let h = molecule_to_emf(&mol).expect("a metafile");
        unsafe { DeleteEnhMetaFile(h) };
        shadow_all(&mut mol, crate::molecule::Shadow::default());
        let h = molecule_to_emf(&mol).expect("a metafile");
        unsafe { DeleteEnhMetaFile(h) };
    }

    #[test]
    fn png_and_dib_are_well_formed() {
        let mut mol = Molecule::default();
        let c = mol.add_atom("C".to_string(), [0.0, 0.0], 0);
        let o = mol.add_atom("O".to_string(), [1.5, 0.0], 0);
        mol.add_bond(c, o, BondOrder::Single);

        let png = molecule_to_png(&mol).expect("png");
        assert_eq!(&png[0..8], &[0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A], "PNG signature");

        let dib = molecule_to_dib(&mol).expect("dib");
        assert_eq!(u32::from_le_bytes([dib[0], dib[1], dib[2], dib[3]]), 40, "BITMAPINFOHEADER");
        let h = i32::from_le_bytes([dib[8], dib[9], dib[10], dib[11]]);
        assert!(h > 0, "bottom-up DIB (positive height)");
    }

    /// Bond lines end square, as on the canvas and in the EMF: no round cap past the end point.
    #[test]
    fn raster_bond_lines_end_square_as_on_the_canvas() {
        let mut mol = Molecule::default();
        let a = mol.add_atom("C".to_string(), [0.0, 0.0], 0);
        let b = mol.add_atom("C".to_string(), [1.5, 0.0], 0);
        let c = mol.add_atom("C".to_string(), [2.25, 1.3], 0);
        mol.add_bond(a, b, BondOrder::Double);
        mol.add_bond(b, c, BondOrder::Single);
        let style = StyleConfig::default();
        let (scene, bounds) = layout_scene(&mol, &style).unwrap();
        let shift = egui::vec2(MARGIN_PX - bounds.min.x, MARGIN_PX - bounds.min.y);
        let raster = render_pixmap(&mol, &style, Some(resvg::tiny_skia::Color::WHITE)).unwrap();
        let level = |p: egui::Pos2| {
            let px = raster.pixel(p.x.floor() as u32, p.y.floor() as u32).unwrap();
            (px.red() as u32 + px.green() as u32 + px.blue() as u32) / 3
        };
        // The double bond's shortened inner line: dark along it, white just past its ends.
        let strokes = &scene.bonds.iter().find(|b| b.strokes.len() == 2).unwrap().strokes;
        let inner = strokes.iter().min_by(|p, q| (p.b - p.a).length().total_cmp(&(q.b - q.a).length())).unwrap();
        let along = (inner.b - inner.a).normalized();
        for (end, out) in [(inner.a, -along), (inner.b, along)] {
            let end = end + shift;
            assert!(level(end - out * 2.0) < 128, "ink along the line at {end:?}");
            assert!(level(end + out * (0.45 * inner.width)) > 200, "a cap past {end:?}");
        }
    }

    /// PNG and DIB are drawn in the style given: wider bonds draw more ink.
    #[test]
    fn raster_pictures_are_drawn_in_the_given_style() {
        let mol = benzylidene_barbiturate();
        let wide = StyleConfig { bond_width: StyleConfig::default().bond_width * 3.0, ..StyleConfig::default() };
        let ink = |dib: Vec<u8>| dib[40..].iter().filter(|&&v| v < 96).count();
        let (plain, styled) = (ink(molecule_to_dib(&mol).unwrap()), ink(molecule_to_dib_styled(&mol, &wide).unwrap()));
        assert!(styled as f32 > 1.5 * plain as f32, "{styled} dark bytes in the wide style, {plain} by default");
        assert_ne!(molecule_to_png_styled(&mol, &wide), molecule_to_png(&mol));
    }

    /// Timing of `preview_png` on long chains; time per atom should stay flat. Run with
    /// `cargo test --release --lib preview_scales -- --ignored --nocapture`.
    #[test]
    #[ignore = "timing; run explicitly in release"]
    fn preview_scales_linearly_with_chain_length() {
        for n in [25_000u32, 50_000, 100_000] {
            let mut mol = Molecule::default();
            let mut prev = None;
            for i in 0..n {
                let element = if i % 10 == 5 { "O" } else { "C" };
                let y = if i % 2 == 0 { 0.0 } else { 0.75 };
                let id = mol.add_atom(element.to_string(), [i as f32 * 1.3, y], 0);
                if let Some(p) = prev {
                    mol.add_bond(p, id, BondOrder::Single);
                }
                prev = Some(id);
            }
            let start = std::time::Instant::now();
            let mut fonts = egui::epaint::text::Fonts::new(
                egui::epaint::text::TextOptions::default(),
                egui::FontDefinitions::default(),
            );
            let mut view = fonts.with_pixels_per_point(1.0);
            build_scene(&mol, &StyleConfig::chemdraw(), |job| view.layout_job(job)).unwrap();
            let scene = start.elapsed();
            let start = std::time::Instant::now();
            preview_png(&mol, 2400).unwrap();
            let total = start.elapsed();
            eprintln!("{n} atoms: scene {scene:?}, preview_png {total:?}");
        }
    }

    #[test]
    fn emf_is_a_valid_metafile() {
        #[link(name = "gdi32")]
        unsafe extern "system" {
            fn GetEnhMetaFileBits(h: isize, n: u32, b: *mut u8) -> u32;
            fn DeleteEnhMetaFile(h: isize) -> i32;
        }
        let mut mol = Molecule::default();
        let c = mol.add_atom("C".to_string(), [0.0, 0.0], 0);
        let o = mol.add_atom("O".to_string(), [1.5, 0.0], 0);
        mol.add_bond(c, o, BondOrder::Double);

        let hemf = molecule_to_emf(&mol).expect("emf handle");
        unsafe {
            let size = GetEnhMetaFileBits(hemf, 0, std::ptr::null_mut());
            assert!(size > 88, "non-trivial EMF");
            let mut buf = vec![0u8; size as usize];
            GetEnhMetaFileBits(hemf, size, buf.as_mut_ptr());
            assert_eq!(u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]), 1, "EMR_HEADER");
            assert_eq!(&buf[40..44], b" EMF", "EMF signature");
            DeleteEnhMetaFile(hemf);
        }
    }

    // --- The metafile against the scene and the raster picture ---

    /// 5-benzylidenebarbituric acid: three labelled carbonyl oxygens, two ring NH whose
    /// hydrogens sit on opposite sides, an exocyclic double bond and a benzene ring.
    fn benzylidene_barbiturate() -> Molecule {
        let mut m = Molecule::default();
        let at = |c: [f32; 2], r: f32, k: i32| {
            let a = (30.0 + 60.0 * k as f32).to_radians();
            [c[0] + r * a.cos(), c[1] + r * a.sin()]
        };
        let ring: Vec<u32> = ["C", "C", "N", "C", "N", "C"]
            .iter()
            .enumerate()
            .map(|(k, el)| m.add_atom(el.to_string(), at([0.0, 0.0], 1.5, k as i32), 0))
            .collect();
        for k in 0..6 {
            m.add_bond(ring[k], ring[(k + 1) % 6], BondOrder::Single);
        }
        for k in [1, 3, 5] {
            let o = m.add_atom("O".to_string(), at([0.0, 0.0], 3.0, k), 0);
            m.add_bond(ring[k as usize], o, BondOrder::Double);
        }
        let ch = m.add_atom("C".to_string(), at([0.0, 0.0], 3.0, 0), 0);
        m.add_bond(ring[0], ch, BondOrder::Double);
        let centre = {
            let p = at([0.0, 0.0], 3.0, 0);
            [p[0] + 3.0, p[1]]
        };
        let phenyl: Vec<u32> = (0..6).map(|k| m.add_atom("C".to_string(), at(centre, 1.5, k), 0)).collect();
        for k in 0..6 {
            let order = if k % 2 == 0 { BondOrder::Double } else { BondOrder::Single };
            m.add_bond(phenyl[k], phenyl[(k + 1) % 6], order);
        }
        // The ring vertex nearest the CH.
        let nearest = *phenyl
            .iter()
            .min_by(|a, b| {
                let d = |id: &u32| {
                    let p = m.atoms.iter().find(|x| x.id == *id).unwrap().pos;
                    let q = m.atoms.iter().find(|x| x.id == ch).unwrap().pos;
                    (p[0] - q[0]).hypot(p[1] - q[1])
                };
                d(a).total_cmp(&d(b))
            })
            .unwrap();
        m.add_bond(ch, nearest, BondOrder::Single);
        m
    }

    /// The records of a metafile (type, then the bytes after the type and size), and the bounds
    /// of what it draws in pixels (left, top, right, bottom, both ends included). Frees it.
    fn emf_records(hemf: isize) -> (Vec<(u32, Vec<u8>)>, [i32; 4]) {
        #[link(name = "gdi32")]
        unsafe extern "system" {
            fn GetEnhMetaFileBits(h: isize, n: u32, b: *mut u8) -> u32;
            fn DeleteEnhMetaFile(h: isize) -> i32;
        }
        let buf = unsafe {
            let size = GetEnhMetaFileBits(hemf, 0, std::ptr::null_mut());
            let mut buf = vec![0u8; size as usize];
            GetEnhMetaFileBits(hemf, size, buf.as_mut_ptr());
            DeleteEnhMetaFile(hemf);
            buf
        };
        let int = |at: usize| i32::from_le_bytes(buf[at..at + 4].try_into().unwrap());
        let bounds = [int(8), int(12), int(16), int(20)];
        let mut records = Vec::new();
        let mut at = 0;
        while at + 8 <= buf.len() {
            let size = int(at + 4) as usize;
            records.push((int(at) as u32, buf[at + 8..at + size].to_vec()));
            at += size;
        }
        (records, bounds)
    }

    fn ints(bytes: &[u8]) -> Vec<i32> {
        bytes.as_chunks::<4>().0.iter().map(|c| i32::from_le_bytes(*c)).collect()
    }

    const EMR_MOVETOEX: u32 = 27;
    const EMR_POLYPOLYGON16: u32 = 91;
    const EMR_LINETO: u32 = 54;
    const EMR_BEGINPATH: u32 = 59;
    const EMR_FILLPATH: u32 = 62;
    const EMR_EXTTEXTOUTA: u32 = 83;
    const EMR_EXTTEXTOUTW: u32 = 84;
    const EMR_ALPHABLEND: u32 = 114;
    const EMR_STRETCHDIBITS: u32 = 81;
    const EMR_GDICOMMENT: u32 = 70;

    /// The metafile's bond lines run between the scene's own end points, to a sixteenth of a
    /// pixel, and it sets no clip region (Word misplaces one in these units).
    #[test]
    fn emf_draws_the_scenes_bonds_without_a_clip_region() {
        let mol = benzylidene_barbiturate();
        let style = StyleConfig::default();
        let (scene, bounds) = layout_scene(&mol, &style).unwrap();
        let (dx, dy) = (MARGIN_PX - bounds.min.x, MARGIN_PX - bounds.min.y);
        let unit = |v: f32| (v * EMF_UNITS).round() as i32;
        let (records, _) = emf_records(molecule_to_emf(&mol).unwrap());
        assert_eq!(scene.labels.len(), 5, "three O and two NH");
        // EMR_EXCLUDECLIPRECT, EMR_INTERSECTCLIPRECT, EMR_SELECTCLIPPATH, EMR_EXTSELECTCLIPRGN.
        assert!(!records.iter().any(|r| [29, 30, 67, 75].contains(&r.0)), "no clipping");

        // The lines before the first glyph outline are the bonds' strokes, in order: all but
        // the two a label's rect reaches (the outer lines of two C=O, beside the O), which are
        // shapes with that corner cut off.
        let first_path = records.iter().position(|r| r.0 == EMR_BEGINPATH).expect("glyph outlines");
        let ends: Vec<Vec<i32>> = records[..first_path]
            .iter()
            .filter(|r| r.0 == EMR_MOVETOEX || r.0 == EMR_LINETO)
            .map(|r| ints(&r.1))
            .collect();
        let strokes: Vec<Vec<i32>> = scene
            .bonds
            .iter()
            .flat_map(|b| &b.strokes)
            .flat_map(|s| [vec![unit(s.a.x + dx), unit(s.a.y + dy)], vec![unit(s.b.x + dx), unit(s.b.y + dy)]])
            .collect();
        assert!(strokes.len() >= 2 * 24, "{} stroke ends", strokes.len());
        let cut = records.iter().filter(|r| r.0 == EMR_POLYPOLYGON16).count();
        assert_eq!(cut, 2);
        assert_eq!(ends.len(), strokes.len() - 2 * cut);
        let mut rest = strokes.chunks(2);
        for line in ends.chunks(2) {
            assert!(rest.any(|stroke| stroke == line), "{line:?} is not the scene's next stroke");
        }
    }

    /// Labels are glyph outlines, not text the reader's GDI lays out in a font of its own, and
    /// every outline lies inside its label's rect.
    #[test]
    fn emf_labels_are_the_layouts_glyph_outlines() {
        let mol = benzylidene_barbiturate();
        let (records, _) = emf_records(molecule_to_emf(&mol).unwrap());
        assert!(!records.iter().any(|r| r.0 == EMR_EXTTEXTOUTW || r.0 == EMR_EXTTEXTOUTA), "no GDI text");
        // O, O, O, N, H, N, H.
        assert_eq!(records.iter().filter(|r| r.0 == EMR_FILLPATH).count(), 7);

        let (scene, bounds) = layout_scene(&mol, &StyleConfig::default()).unwrap();
        let (dx, dy) = (MARGIN_PX - bounds.min.x, MARGIN_PX - bounds.min.y);
        for label in scene.labels.values() {
            let outlines = glyph_outlines(bounds, |s| push_glyphs_svg(s, label.rect.min, &label.galley));
            assert!(!outlines.is_empty());
            let rect = label.rect.translate(egui::vec2(dx, dy)).expand(1.0);
            let mut ink = egui::Rect::NOTHING;
            for seg in outlines.iter().flat_map(|o| &o.segments) {
                let points: Vec<[f32; 2]> = match *seg {
                    OutlineSegment::Move(p) | OutlineSegment::Line(p) => vec![p],
                    OutlineSegment::Cubic(c) => c.to_vec(),
                    OutlineSegment::Close => vec![],
                };
                points.iter().for_each(|p| ink.extend_with(egui::pos2(p[0], p[1])));
            }
            assert!(rect.contains_rect(ink), "glyphs {ink:?} outside their label {rect:?}");
            // The glyphs fill most of the label's width: they are where the layout put them.
            assert!(ink.width() > 0.7 * label.rect.width(), "glyphs {ink:?} in {rect:?}");
        }
    }

    /// A label's rect is cut out of the bond lines crossing it, not out of the ring's fill,
    /// which shows behind the label.
    #[test]
    fn emf_cuts_crossing_bonds_but_not_fills_at_the_labels() {
        let mol = filled_ring_with_a_label();
        let (scene, _) = layout_scene(&mol, &StyleConfig::default()).unwrap();
        assert_eq!(scene.labels.len(), 1);
        let (records, _) = emf_records(molecule_to_emf(&mol).unwrap());
        // The bond across the ring, an outline and a hole; the fill is whole.
        let holed: Vec<Vec<i32>> = records.iter().filter(|r| r.0 == EMR_POLYPOLYGON16).map(|r| ints(&r.1)).collect();
        assert_eq!(holed.len(), 1, "{} records", records.len());
        // After the bounds (4 ints): the number of polygons.
        assert!(holed.iter().all(|r| r[4] == 2), "{holed:?}");
    }

    /// A triangle of two carbons and a nitrogen, filled dark, and a bond between two more
    /// carbons drawn right across the nitrogen's label.
    fn filled_ring_with_a_label() -> Molecule {
        let mut m = Molecule::default();
        let n = m.add_atom("N".to_string(), [0.0, 0.0], 0);
        let a = m.add_atom("C".to_string(), [1.3, 0.75], 0);
        let b = m.add_atom("C".to_string(), [1.3, -0.75], 0);
        m.add_bond(n, a, BondOrder::Single);
        m.add_bond(a, b, BondOrder::Single);
        m.add_bond(b, n, BondOrder::Single);
        m.set_ring_fill(vec![n, a, b], [0, 0, 90, 255]);
        let left = m.add_atom("C".to_string(), [-1.5, 0.1], 0);
        let right = m.add_atom("C".to_string(), [3.0, 0.1], 0);
        m.add_bond(left, right, BondOrder::Single);
        m
    }

    /// The EMF+ records in the metafile's comments, in order: their types and flags.
    fn emf_plus_records(records: &[(u32, Vec<u8>)]) -> Vec<(u16, u16)> {
        let mut kinds = Vec::new();
        for data in
            records.iter().filter(|r| r.0 == EMR_GDICOMMENT && r.1.get(4..8) == Some(b"EMF+")).map(|r| &r.1[8..])
        {
            let mut at = 0;
            while at + 12 <= data.len() {
                let word = |i: usize| u16::from_le_bytes([data[at + i], data[at + i + 1]]);
                kinds.push((word(0), word(2)));
                at += u32::from_le_bytes(data[at + 4..at + 8].try_into().unwrap()) as usize;
            }
        }
        kinds
    }

    /// Every picture is an EMF+ dual metafile (EMF+ header first, EndOfFile last, no GetDC). A
    /// blurred shadow is one bitmap under the structure (GDI cannot blur): for GDI, opaque and
    /// ANDed onto the page (no AlphaBlend, which conversion to a Windows metafile drops); for
    /// EMF+ players a PNG image object drawn first.
    #[test]
    fn emf_shadow_is_one_blurred_bitmap() {
        const SRCAND: i32 = 0x0088_00C6;
        const SETTINGS: [u16; 4] = [0x4001, 0x401E, 0x4022, 0x4030];
        let image = |&(kind, flags): &(u16, u16)| kind == 0x4008 && (flags >> 8) & 0x7F == 5;
        let mut mol = benzylidene_barbiturate();
        let (records, _) = emf_records(molecule_to_emf(&mol).unwrap());
        assert!(!records.iter().any(|r| [EMR_ALPHABLEND, EMR_STRETCHDIBITS].contains(&r.0)));
        assert_eq!(records[1].0, EMR_GDICOMMENT);
        let plain = emf_plus_records(&records);
        let kinds: Vec<u16> = plain.iter().map(|r| r.0).collect();
        assert_eq!(kinds[..4], SETTINGS);
        assert_eq!(kinds.last(), Some(&0x4002));
        assert!(!kinds.contains(&0x4004) && !kinds.contains(&0x401A), "{kinds:x?}");
        assert!(!plain.iter().any(image));
        let lines = records.iter().filter(|r| r.0 == EMR_LINETO).count();

        shadow_all(&mut mol, crate::molecule::Shadow::default());
        let (records, _) = emf_records(molecule_to_emf(&mol).unwrap());
        assert_eq!(records.iter().filter(|r| r.0 == EMR_ALPHABLEND).count(), 0);
        let bitmaps: Vec<&(u32, Vec<u8>)> = records.iter().filter(|r| r.0 == EMR_STRETCHDIBITS).collect();
        assert_eq!(bitmaps.len(), 1);
        // After the bounds (4), the place in both (6), where the bitmap is (4) and its usage:
        // dwRop.
        assert_eq!(ints(&bitmaps[0].1)[15], SRCAND);
        // The settings, then the image object (in parts) and its DrawImage, then the
        // structure's records as without the shadow, and EndOfFile.
        assert_eq!(records[1].0, EMR_GDICOMMENT);
        let shadowed = emf_plus_records(&records);
        let parts = shadowed[4..].iter().take_while(|r| image(r)).count();
        assert!(parts >= 1, "{shadowed:x?}");
        assert_eq!(shadowed[4 + parts].0, 0x401A);
        assert_eq!(shadowed[..4], plain[..4]);
        assert_eq!(shadowed[5 + parts..], plain[4..]);
        // No hard-edged copies of the bonds.
        assert_eq!(records.iter().filter(|r| r.0 == EMR_LINETO).count(), lines);
    }

    /// The number of soft grey pixels (a blurred shadow's) and of dark ones (ink) among `bgra`.
    fn grey_and_dark(bgra: &[u8]) -> (usize, usize) {
        let level = |p: &[u8; 4]| (p[0] as u32 + p[1] as u32 + p[2] as u32) / 3;
        let px = bgra.as_chunks::<4>().0;
        (px.iter().filter(|p| (120..250).contains(&level(p))).count(), px.iter().filter(|p| level(p) < 96).count())
    }

    /// `hemf` converted to a Windows metafile (as the clipboard's and an OLE cache's
    /// CF_METAFILEPICT is) and played back on white at `w` × `h` pixels: its pixels (BGRA).
    /// Frees the metafile.
    fn play_as_windows_metafile(hemf: isize, w: i32, h: i32) -> Vec<u8> {
        #[link(name = "gdi32")]
        unsafe extern "system" {
            fn GetDC(hwnd: isize) -> isize;
            fn GetWinMetaFileBits(h: isize, n: u32, b: *mut u8, mode: i32, dc: isize) -> u32;
            fn SetMetaFileBitsEx(n: u32, b: *const u8) -> isize;
            fn PlayMetaFile(dc: isize, h: isize) -> i32;
            fn DeleteMetaFile(h: isize) -> i32;
            fn SetMapMode(h: isize, mode: i32) -> i32;
            fn SetViewportExtEx(h: isize, x: i32, y: i32, old: *mut core::ffi::c_void) -> i32;
            fn DeleteEnhMetaFile(h: isize) -> i32;
        }
        #[link(name = "user32")]
        unsafe extern "system" {
            fn ReleaseDC(hwnd: isize, dc: isize) -> i32;
        }
        unsafe {
            let screen = GetDC(0);
            let size = GetWinMetaFileBits(hemf, 0, std::ptr::null_mut(), 8, screen);
            let mut bits = vec![0u8; size as usize];
            assert_eq!(GetWinMetaFileBits(hemf, size, bits.as_mut_ptr(), 8, screen), size);
            ReleaseDC(0, screen);
            DeleteEnhMetaFile(hemf);
            let wmf = SetMetaFileBitsEx(size, bits.as_ptr());
            assert!(wmf != 0);
            let pixels = on_white(w, h, |dc| {
                SetMapMode(dc, 8); // MM_ANISOTROPIC, the metafile sets its window
                SetViewportExtEx(dc, w, h, std::ptr::null_mut());
                assert!(PlayMetaFile(dc, wmf) != 0);
            });
            DeleteMetaFile(wmf);
            pixels
        }
    }

    /// `hemf` drawn by GDI+, whose metafile player is not GDI's (as Office's is not), on white
    /// at `w` × `h` pixels: its pixels (BGRA). Frees the metafile.
    fn play_with_gdiplus(hemf: isize, w: i32, h: i32) -> Vec<u8> {
        #[repr(C)]
        struct StartupInput {
            version: u32,
            callback: usize,
            no_thread: i32,
            no_codecs: i32,
        }
        #[link(name = "gdiplus")]
        unsafe extern "system" {
            fn GdiplusStartup(token: *mut usize, input: *const StartupInput, output: *mut core::ffi::c_void) -> i32;
            fn GdipCreateMetafileFromEmf(h: isize, delete: i32, metafile: *mut isize) -> i32;
            fn GdipCreateBitmapFromScan0(
                w: i32,
                h: i32,
                stride: i32,
                format: i32,
                scan0: *mut u8,
                bitmap: *mut isize,
            ) -> i32;
            fn GdipGetImageGraphicsContext(image: isize, graphics: *mut isize) -> i32;
            fn GdipGraphicsClear(graphics: isize, argb: u32) -> i32;
            fn GdipDrawImageRectI(graphics: isize, image: isize, x: i32, y: i32, w: i32, h: i32) -> i32;
            fn GdipDeleteGraphics(graphics: isize) -> i32;
            fn GdipDisposeImage(image: isize) -> i32;
        }
        unsafe {
            let mut token = 0usize;
            let input = StartupInput { version: 1, callback: 0, no_thread: 0, no_codecs: 0 };
            assert_eq!(GdiplusStartup(&mut token, &input, std::ptr::null_mut()), 0);
            let mut metafile = 0isize;
            assert_eq!(GdipCreateMetafileFromEmf(hemf, 1, &mut metafile), 0);
            let mut pixels = vec![0u8; (w * h * 4) as usize];
            let mut bitmap = 0isize;
            // PixelFormat32bppARGB
            assert_eq!(GdipCreateBitmapFromScan0(w, h, w * 4, 0x0026_200A, pixels.as_mut_ptr(), &mut bitmap), 0);
            let mut graphics = 0isize;
            assert_eq!(GdipGetImageGraphicsContext(bitmap, &mut graphics), 0);
            GdipGraphicsClear(graphics, 0xFFFF_FFFF);
            assert_eq!(GdipDrawImageRectI(graphics, metafile, 0, 0, w, h), 0);
            GdipDeleteGraphics(graphics);
            GdipDisposeImage(bitmap);
            GdipDisposeImage(metafile);
            pixels
        }
    }

    /// A white `w` × `h` 32-bit DIB section in a memory DC, drawn into by `draw`: its pixels.
    fn on_white(w: i32, h: i32, draw: impl FnOnce(isize)) -> Vec<u8> {
        #[repr(C)]
        struct Header {
            size: u32,
            width: i32,
            height: i32,
            planes: u16,
            bit_count: u16,
            compression: u32,
            size_image: u32,
            x_ppm: i32,
            y_ppm: i32,
            clr_used: u32,
            clr_important: u32,
        }
        #[link(name = "gdi32")]
        unsafe extern "system" {
            fn CreateCompatibleDC(h: isize) -> isize;
            fn DeleteDC(h: isize) -> i32;
            fn CreateDIBSection(
                h: isize,
                info: *const Header,
                usage: u32,
                bits: *mut *mut u8,
                section: isize,
                offset: u32,
            ) -> isize;
            fn SelectObject(h: isize, o: isize) -> isize;
            fn DeleteObject(o: isize) -> i32;
        }
        unsafe {
            let info = Header {
                size: 40,
                width: w,
                height: -h,
                planes: 1,
                bit_count: 32,
                compression: 0,
                size_image: 0,
                x_ppm: 0,
                y_ppm: 0,
                clr_used: 0,
                clr_important: 0,
            };
            let mem = CreateCompatibleDC(0);
            let mut bits: *mut u8 = std::ptr::null_mut();
            let bitmap = CreateDIBSection(mem, &info, 0, &mut bits, 0, 0);
            assert!(bitmap != 0 && !bits.is_null());
            std::ptr::write_bytes(bits, 0xFF, (w * h * 4) as usize);
            let old = SelectObject(mem, bitmap);
            draw(mem);
            let pixels = std::slice::from_raw_parts(bits, (w * h * 4) as usize).to_vec();
            SelectObject(mem, old);
            DeleteObject(bitmap);
            DeleteDC(mem);
            pixels
        }
    }

    /// A shadow plays back as soft grey in every player: the Windows metafile made from it (what
    /// CF_METAFILEPICT holds) and GDI+ (no per-pixel alpha, like Office's), never a hard-edged
    /// black copy.
    #[test]
    fn emf_shadow_survives_every_metafile_player() {
        let mut mol = benzylidene_barbiturate();
        shadow_all(&mut mol, crate::molecule::Shadow::default());
        let (_, [w, h], gdi) = play_emf(molecule_to_emf(&mol).unwrap());
        let (w, h) = (w as i32, h as i32);
        let (grey, dark) = grey_and_dark(&gdi);
        assert!(grey > 2000, "{grey} grey pixels played by GDI");
        for (player, pixels) in [
            ("the Windows metafile", play_as_windows_metafile(molecule_to_emf(&mol).unwrap(), w, h)),
            ("GDI+", play_with_gdiplus(molecule_to_emf(&mol).unwrap(), w, h)),
        ] {
            let (g, d) = grey_and_dark(&pixels);
            assert!((g as f32 / grey as f32 - 1.0).abs() < 0.15, "{player}: {g} grey pixels, GDI {grey}");
            assert!((d as f32 / dark as f32) < 1.15, "{player}: {d} dark pixels, GDI {dark}");
        }
    }

    /// Textured bonds (a bitmap in the metafile) draw as much ink in GDI, the Windows metafile
    /// and GDI+.
    #[test]
    fn textured_bonds_survive_every_metafile_player() {
        for look in [crate::molecule::LineStyle::Chalk, crate::molecule::LineStyle::Watercolor] {
            let mut mol = benzylidene_barbiturate();
            for b in &mut mol.bonds {
                b.line_style = look;
                b.width = Some(1.2);
            }
            let (_, [w, h], gdi) = play_emf(molecule_to_emf(&mol).unwrap());
            let (w, h) = (w as i32, h as i32);
            let ink = |pixels: &[u8]| {
                let (grey, dark) = grey_and_dark(pixels);
                grey + dark
            };
            let base = ink(&gdi);
            assert!(base > 2000, "{look:?}: {base} inked pixels played by GDI");
            for (player, pixels) in [
                ("the Windows metafile", play_as_windows_metafile(molecule_to_emf(&mol).unwrap(), w, h)),
                ("GDI+", play_with_gdiplus(molecule_to_emf(&mol).unwrap(), w, h)),
            ] {
                let n = ink(&pixels);
                assert!(
                    (n as f32 / base as f32 - 1.0).abs() < 0.2,
                    "{look:?} in {player}: {n} inked pixels, GDI {base}"
                );
            }
        }
    }

    /// The shapes of a ChemDraw page are in the PNG and in the metafile, whoever plays it, with
    /// the area they have on the page: a red filled rectangle, a green filled circle, a shaded box.
    #[test]
    fn page_shapes_are_in_the_png_and_in_every_players_metafile() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8" ?><CDXML BoldWidth="4" LineWidth="1"><colortable><color r="1" g="1" b="1"/><color r="0" g="0" b="0"/><color r="1" g="0" b="0"/><color r="0" g="1" b="0"/></colortable><page id="1">
<graphic id="2" BoundingBox="0 0 50 40" GraphicType="Rectangle" RectangleType="Filled" color="4"/>
<graphic id="3" BoundingBox="100 20 80 20" GraphicType="Oval" OvalType="Circle Filled" color="5"/>
<graphic id="4" BoundingBox="120 0 160 40" GraphicType="Rectangle" RectangleType="Shaded"/>
</page></CDXML>"#;
        let mol = crate::molecule::cdx::read_cdxml(xml).unwrap().molecule;
        // Square points of the page as pixels: a unit is 9.6 pt.
        let px = |pt2: f32| pt2 * (crate::widget::SCALE_FACTOR / 9.6).powi(2);
        let check = |what: &str, areas: [usize; 3]| {
            let want = [px(2000.0), px(400.0 * std::f32::consts::PI)];
            for (got, want) in areas.iter().zip(want) {
                assert!((*got as f32 / want - 1.0).abs() < 0.05, "{what}: {areas:?}, not {want}");
            }
            assert!(areas[2] as f32 > 0.3 * px(1600.0), "{what}: greys of the shading {areas:?}");
        };
        let areas = |px: &mut dyn Iterator<Item = [u8; 3]>| {
            px.fold([0; 3], |[red, green, grey], [r, g, b]| match () {
                () if r > 200 && g < 60 && b < 60 => [red + 1, green, grey],
                () if g > 200 && r < 60 && b < 60 => [red, green + 1, grey],
                () if r == g && g == b && (20..235).contains(&r) => [red, green, grey + 1],
                () => [red, green, grey],
            })
        };
        let png = render_pixmap(&mol, &StyleConfig::default(), Some(resvg::tiny_skia::Color::WHITE)).unwrap();
        check("PNG", areas(&mut png.pixels().iter().map(|p| [p.red(), p.green(), p.blue()])));

        let (_, [w, h], gdi) = play_emf(molecule_to_emf(&mol).unwrap());
        let (w, h) = (w as i32, h as i32);
        for (player, pixels) in [
            ("GDI", gdi),
            ("the Windows metafile", play_as_windows_metafile(molecule_to_emf(&mol).unwrap(), w, h)),
            ("GDI+", play_with_gdiplus(molecule_to_emf(&mol).unwrap(), w, h)),
        ] {
            check(player, areas(&mut pixels.as_chunks::<4>().0.iter().map(|&[b, g, r, _]| [r, g, b])));
        }
    }

    /// The metafile, played back at one pixel per scene pixel on white: its bounds' left and
    /// top in the picture, its width and height, and its pixels (BGRA, top row first).
    fn play_emf(hemf: isize) -> ([i32; 2], [usize; 2], Vec<u8>) {
        #[repr(C)]
        struct Header {
            size: u32,
            width: i32,
            height: i32,
            planes: u16,
            bit_count: u16,
            compression: u32,
            size_image: u32,
            x_ppm: i32,
            y_ppm: i32,
            clr_used: u32,
            clr_important: u32,
        }
        #[link(name = "gdi32")]
        unsafe extern "system" {
            fn GetEnhMetaFileHeader(h: isize, n: u32, b: *mut u8) -> u32;
            fn PlayEnhMetaFile(dc: isize, h: isize, rect: *const i32) -> i32;
            fn DeleteEnhMetaFile(h: isize) -> i32;
            fn CreateCompatibleDC(h: isize) -> isize;
            fn DeleteDC(h: isize) -> i32;
            fn CreateDIBSection(
                h: isize,
                info: *const Header,
                usage: u32,
                bits: *mut *mut u8,
                section: isize,
                offset: u32,
            ) -> isize;
            fn SelectObject(h: isize, o: isize) -> isize;
            fn DeleteObject(o: isize) -> i32;
        }
        unsafe {
            let mut header = [0u8; 88];
            GetEnhMetaFileHeader(hemf, 88, header.as_mut_ptr());
            let int = |at: usize| i32::from_le_bytes(header[at..at + 4].try_into().unwrap());
            let (left, top, right, bottom) = (int(8), int(12), int(16), int(20));
            let (w, h) = ((right - left + 1) as usize, (bottom - top + 1) as usize);
            let info = Header {
                size: 40,
                width: w as i32,
                height: -(h as i32),
                planes: 1,
                bit_count: 32,
                compression: 0,
                size_image: 0,
                x_ppm: 0,
                y_ppm: 0,
                clr_used: 0,
                clr_important: 0,
            };
            let mem = CreateCompatibleDC(0);
            let mut bits: *mut u8 = std::ptr::null_mut();
            let bitmap = CreateDIBSection(mem, &info, 0, &mut bits, 0, 0);
            assert!(bitmap != 0 && !bits.is_null());
            std::ptr::write_bytes(bits, 0xFF, w * h * 4);
            let old = SelectObject(mem, bitmap);
            let rect = [0, 0, w as i32, h as i32];
            assert!(PlayEnhMetaFile(mem, hemf, rect.as_ptr()) != 0);
            let pixels = std::slice::from_raw_parts(bits, w * h * 4).to_vec();
            SelectObject(mem, old);
            DeleteObject(bitmap);
            DeleteDC(mem);
            DeleteEnhMetaFile(hemf);
            ([left, top], [w, h], pixels)
        }
    }

    /// Where a grid of pixels is dark (`true`), from a per-pixel darkness test.
    fn dark_grid(w: usize, h: usize, dark: impl Fn(usize, usize) -> bool) -> Vec<Vec<bool>> {
        (0..h).map(|y| (0..w).map(|x| dark(x, y)).collect()).collect()
    }

    /// The share of `a`'s dark pixels with a dark pixel of `b` within `reach` pixels.
    fn covered(a: &[Vec<bool>], b: &[Vec<bool>], reach: i32) -> f32 {
        let (h, w) = (a.len() as i32, a[0].len() as i32);
        let (mut all, mut hit) = (0u32, 0u32);
        for y in 0..h {
            for x in 0..w {
                if !a[y as usize][x as usize] {
                    continue;
                }
                all += 1;
                let near = (-reach..=reach).any(|j| {
                    (-reach..=reach).any(|i| {
                        let (xx, yy) = (x + i, y + j);
                        xx >= 0 && yy >= 0 && xx < w && yy < h && b[yy as usize][xx as usize]
                    })
                });
                hit += near as u32;
            }
        }
        assert!(all > 300, "{all} dark pixels");
        hit as f32 / all as f32
    }

    /// Played back, the metafile has the raster picture's ink in the same places. Writes both
    /// to `target/emf_compare` for a look.
    #[test]
    fn emf_plays_back_as_the_raster_picture() {
        for case in 0..5 {
            let shadowed = case == 1;
            let mut mol = if case == 2 { filled_ring_with_a_label() } else { benzylidene_barbiturate() };
            if shadowed {
                shadow_all(&mut mol, crate::molecule::Shadow::default());
            }
            // Bonds drawn through a texture, which the metafile carries as a bitmap.
            let textured =
                [None, None, None, Some(crate::molecule::LineStyle::Chalk), Some(crate::molecule::LineStyle::Crayon)]
                    [case];
            if let Some(look) = textured {
                for b in &mut mol.bonds {
                    b.line_style = look;
                    b.width = Some(1.2);
                }
            }
            let raster = render_pixmap(&mol, &StyleConfig::default(), Some(resvg::tiny_skia::Color::WHITE)).unwrap();
            let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target").join("emf_compare");
            std::fs::create_dir_all(&dir).unwrap();
            let name = ["plain", "shadowed", "cut", "chalk", "crayon"][case];
            let hemf = molecule_to_emf(&mol).unwrap();
            // The metafile itself too, to put into a document by hand.
            #[link(name = "gdi32")]
            unsafe extern "system" {
                fn CopyEnhMetaFileW(h: isize, file: *const u16) -> isize;
                fn DeleteEnhMetaFile(h: isize) -> i32;
            }
            let file: Vec<u16> = dir.join(format!("{name}.emf")).to_string_lossy().encode_utf16().chain([0]).collect();
            unsafe { DeleteEnhMetaFile(CopyEnhMetaFileW(hemf, file.as_ptr())) };
            let ([left, top], [w, h], emf) = play_emf(hemf);
            let mut played = resvg::tiny_skia::Pixmap::new(w as u32, h as u32).unwrap();
            for (px, src) in played.data_mut().as_chunks_mut::<4>().0.iter_mut().zip(emf.as_chunks::<4>().0) {
                px.copy_from_slice(&[src[2], src[1], src[0], 255]);
            }
            played.save_png(dir.join(format!("{name}_emf.png"))).unwrap();
            raster.save_png(dir.join(format!("{name}_raster.png"))).unwrap();

            let level = |x: usize, y: usize| -> [u32; 2] {
                let e = &emf[(y * w + x) * 4..];
                let (rx, ry) = (x as i32 + left, y as i32 + top);
                let r = if rx >= 0 && ry >= 0 && (rx as u32) < raster.width() && (ry as u32) < raster.height() {
                    let p = raster.pixel(rx as u32, ry as u32).unwrap();
                    (p.red() as u32 + p.green() as u32 + p.blue() as u32) / 3
                } else {
                    255
                };
                [(e[0] as u32 + e[1] as u32 + e[2] as u32) / 3, r]
            };
            let from_emf = dark_grid(w, h, |x, y| level(x, y)[0] < 96);
            let from_raster = dark_grid(w, h, |x, y| level(x, y)[1] < 96);
            let (a, b) = (covered(&from_emf, &from_raster, 2), covered(&from_raster, &from_emf, 2));
            // A grain is resampled from the bitmap's finer pixels, so its specks move a little.
            let need = if textured.is_some() { 0.95 } else { 0.985 };
            assert!(a > need && b > need, "{name}: {a} of the metafile's ink is in the raster, {b} the other way");

            // The shadow is the raster's: as much soft grey, not a second hard-edged structure.
            let grey = |which: usize| {
                (0..h)
                    .flat_map(|y| (0..w).map(move |x| (x, y)))
                    .filter(|&(x, y)| (120..250).contains(&level(x, y)[which]))
                    .count() as f32
            };
            if shadowed {
                let (e, r) = (grey(0), grey(1));
                assert!(e > 2000.0 && (e / r - 1.0).abs() < 0.15, "{e} grey pixels in the metafile, {r} in the raster");
            }
        }
    }

    /// The bounds sample (its ring fill translucent green) casting the default shadow, which
    /// shows through the ring fill.
    fn translucent_ring_over_its_shadow() -> Molecule {
        let mut mol = bounds_sample();
        shadow_all(&mut mol, crate::molecule::Shadow::default());
        mol
    }

    /// Page objects drawn over one another, in this order: a large red text, an arrow across
    /// it, and a large translucent blue text over the arrow's head.
    fn overlapping_objects() -> Molecule {
        use crate::molecule::{ArrowKind, PageObject};
        let mut mol = Molecule::default();
        let colour = |mol: &mut Molecule, id: u32, rgba: [u8; 4]| {
            if let Some(PageObject::Text(t)) = mol.object_by_id_mut(id) {
                t.color = Some(rgba);
            }
        };
        let red = mol.add_text([0.0, 0.0], "{@,30:WWW}");
        colour(&mut mol, red, [220, 0, 0, 255]);
        mol.add_arrow([-0.3, -0.35], [5.2, -0.35], ArrowKind::Reaction);
        let blue = mol.add_text([4.4, 0.0], "{@,30:MM}");
        colour(&mut mol, blue, [0, 0, 255, 110]);
        mol
    }

    /// `mol` with `recolour` applied to every translucent colour (ring fills, bonds, labels,
    /// texts).
    fn with_translucent(mol: &Molecule, recolour: impl Fn(&mut [u8; 4])) -> Molecule {
        let each = |c: &mut [u8; 4]| {
            if c[3] < 255 {
                recolour(c)
            }
        };
        let mut mol = mol.clone();
        mol.ring_fills.iter_mut().for_each(|f| each(&mut f.color));
        mol.bonds.iter_mut().filter_map(|b| b.color.as_mut()).for_each(each);
        mol.atoms.iter_mut().filter_map(|a| a.color.as_mut()).for_each(each);
        for object in &mut mol.objects {
            if let crate::molecule::PageObject::Text(t) = object
                && let Some(c) = t.color.as_mut()
            {
                each(c)
            }
        }
        mol
    }

    /// GDI+ (like Office) draws the EMF+ records with true alpha and in list order, matching the
    /// raster picture; GDI draws the same but with translucent colours laid over white. Writes
    /// the playbacks to `target/emf_compare` for a look.
    #[test]
    fn emf_plus_plays_back_translucency_and_stacking_as_the_raster_picture() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target").join("emf_compare");
        std::fs::create_dir_all(&dir).unwrap();
        for (name, mol) in
            [("ring_over_shadow", translucent_ring_over_its_shadow()), ("overlapping_objects", overlapping_objects())]
        {
            let white = Some(resvg::tiny_skia::Color::WHITE);
            let render = |mol: &Molecule| render_pixmap(mol, &StyleConfig::default(), white).unwrap();
            let raster = render(&mol);
            // Translucent colours laid over white (and so the shadows they cast deeper, which
            // the metafile's are not: this picture is GDI's only where they are).
            let over_white = |c: &mut [u8; 4]| {
                let a = c[3] as f32 / 255.0;
                for v in &mut c[..3] {
                    *v = (*v as f32 * a + 255.0 * (1.0 - a)).round() as u8;
                }
                c[3] = 255;
            };
            let flat = render(&with_translucent(&mol, over_white));
            // Where they are: the pictures without shadows with them over white and without them.
            let mut bare = mol.clone();
            bare.atoms.iter_mut().for_each(|a| a.shadow = None);
            let (with, without) =
                (render(&with_translucent(&bare, over_white)), render(&with_translucent(&bare, |c| c[3] = 0)));

            let ([left, top], [w, h], gdi) = play_emf(molecule_to_emf(&mol).unwrap());
            let plus = play_with_gdiplus(molecule_to_emf(&mol).unwrap(), w as i32, h as i32);
            for (player, pixels) in [("gdi", &gdi), ("gdiplus", &plus)] {
                let mut p = resvg::tiny_skia::Pixmap::new(w as u32, h as u32).unwrap();
                for (px, src) in p.data_mut().as_chunks_mut::<4>().0.iter_mut().zip(pixels.as_chunks::<4>().0) {
                    px.copy_from_slice(&[src[2], src[1], src[0], 255]);
                }
                p.save_png(dir.join(format!("{name}_{player}.png"))).unwrap();
            }

            // RGB of a player's pixel and of a raster picture's at the same place (white off it).
            let played = |pixels: &[u8], x: usize, y: usize| -> [i32; 3] {
                let p = &pixels[(y * w + x) * 4..];
                [p[2] as i32, p[1] as i32, p[0] as i32]
            };
            let drawn = |raster: &resvg::tiny_skia::Pixmap, x: usize, y: usize| -> [i32; 3] {
                let (rx, ry) = (x as i32 + left, y as i32 + top);
                raster
                    .pixel(rx as u32, ry as u32)
                    .filter(|_| rx >= 0 && ry >= 0)
                    .map_or([255; 3], |p| [p.red() as i32, p.green() as i32, p.blue() as i32])
            };
            let differ = |a: [i32; 3], b: [i32; 3], by: i32| (0..3).any(|i| (a[i] - b[i]).abs() > by);
            let gdis = |x: usize, y: usize| {
                if differ(drawn(&with, x, y), drawn(&without, x, y), 6) {
                    drawn(&flat, x, y)
                } else {
                    drawn(&raster, x, y)
                }
            };
            let pluses = |x: usize, y: usize| drawn(&raster, x, y);
            // The pixels inside a patch of one colour (not white) of both pictures: away from
            // edges, which anti-aliasing (the raster's, GDI+'s; GDI has none) draws apart.
            let inside: Vec<(usize, usize)> = (1..h - 1)
                .flat_map(|y| (1..w - 1).map(move |x| (x, y)))
                .filter(|&(x, y)| {
                    pluses(x, y) != [255; 3]
                        && (-1..=1).all(|j: i32| {
                            (-1..=1).all(|i: i32| {
                                let (xx, yy) = ((x as i32 + i) as usize, (y as i32 + j) as usize);
                                !differ(pluses(xx, yy), pluses(x, y), 6) && !differ(gdis(xx, yy), gdis(x, y), 6)
                            })
                        })
                })
                .collect();
            // Where translucency shows: the two pictures differ.
            let see_through: Vec<(usize, usize)> =
                inside.iter().copied().filter(|&(x, y)| differ(pluses(x, y), gdis(x, y), 30)).collect();
            assert!(
                inside.len() > 2000 && see_through.len() > 150,
                "{name}: {} pixels inside, {} see-through",
                inside.len(),
                see_through.len()
            );
            // The share of `at` where the player draws the expected colour.
            let agree = |pixels: &[u8], expected: &dyn Fn(usize, usize) -> [i32; 3], at: &[(usize, usize)]| {
                at.iter().filter(|&&(x, y)| !differ(played(pixels, x, y), expected(x, y), 12)).count() as f32
                    / at.len() as f32
            };
            let numbers = [
                agree(&plus, &pluses, &inside),
                agree(&plus, &pluses, &see_through),
                agree(&gdi, &gdis, &inside),
                agree(&gdi, &gdis, &see_through),
            ];
            eprintln!(
                "{name}: {} inside, {} see-through; GDI+ and GDI agree: {numbers:?}",
                inside.len(),
                see_through.len()
            );
            let [plus_all, plus_through, gdi_all, gdi_through] = numbers;
            assert!(
                plus_all > 0.97 && plus_through > 0.95,
                "{name}: GDI+ agrees with the raster picture at {plus_all} inside, {plus_through} see-through"
            );
            assert!(
                gdi_all > 0.97 && gdi_through > 0.95,
                "{name}: GDI agrees with the picture over white at {gdi_all} inside, {gdi_through} see-through"
            );

            // What is black (the arrow, the bonds, the black labels) is black in the same places:
            // nothing drawn before it covers it.
            let black = |c: [i32; 3]| c.iter().all(|&v| v < 128);
            for (player, pixels, expected) in
                [("GDI+", &plus, &pluses as &dyn Fn(usize, usize) -> [i32; 3]), ("GDI", &gdi, &gdis)]
            {
                let from_player = dark_grid(w, h, |x, y| black(played(pixels, x, y)));
                let from_raster = dark_grid(w, h, |x, y| black(expected(x, y)));
                let (a, b) = (covered(&from_player, &from_raster, 1), covered(&from_raster, &from_player, 1));
                eprintln!("{name}: {player}'s black {a} in the raster's, {b} the other way");
                assert!(a > 0.97 && b > 0.97, "{name}: {a} of {player}'s black is the raster's, {b} the other way");
            }
        }
    }

    // --- The metafile's records, pinned ---

    const EMR_HEADER: u32 = 1;

    /// FNV-1a of `bytes`, carried on from `hash`.
    fn fnv(hash: u64, bytes: &[u8]) -> u64 {
        bytes.iter().fold(hash, |h, &b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3))
    }

    const FNV_START: u64 = 0xcbf2_9ce4_8422_2325;

    /// What pins a metafile (frees it): a count per record type, a hash of every record in
    /// order, and a hash of its bitmaps' pixels. Machine-dependent parts are left out: the
    /// header beyond its bounds (reference display's frame and size) and the EMF+ header's DPI.
    fn emf_fingerprint(hemf: isize) -> (Vec<(u32, usize)>, u64, u64) {
        let (records, bounds) = emf_records(hemf);
        let mut histogram = std::collections::BTreeMap::<u32, usize>::new();
        let mut shapes = fnv(FNV_START, &bounds.map(i32::to_le_bytes).concat());
        let mut pixels = FNV_START;
        for (kind, data) in &records {
            *histogram.entry(*kind).or_default() += 1;
            let mut shape: Vec<u8> = data.clone();
            match *kind {
                EMR_HEADER => shape.clear(),
                EMR_STRETCHDIBITS => {
                    // offBitsSrc and cbBitsSrc, counted from the record's start (8 bytes before
                    // `data`).
                    let d = ints(data);
                    let (at, n) = (d[12] as usize - 8, d[13] as usize);
                    pixels = fnv(pixels, &data[at..at + n]);
                    shape.truncate(at);
                }
                EMR_GDICOMMENT if data.get(4..8) == Some(b"EMF+") => {
                    shape.truncate(8);
                    let mut at = 8;
                    while at + 12 <= data.len() {
                        let size = u32::from_le_bytes(data[at + 4..at + 8].try_into().unwrap());
                        let record = &data[at..at + size as usize];
                        match u16::from_le_bytes([record[0], record[1]]) {
                            // EmfPlusObject of an image: its header here, its data the pixels.
                            0x4008 if record[3] & 0x7F == 5 => {
                                shape.extend(&record[..12]);
                                pixels = fnv(pixels, &record[12..]);
                            }
                            // EmfPlusHeader: but the reference display's DPI.
                            0x4001 => shape.extend(&record[..20]),
                            _ => shape.extend(record),
                        }
                        at += size as usize;
                    }
                }
                _ => {}
            }
            shapes = fnv(fnv(shapes, &kind.to_le_bytes()), &shape);
        }
        (histogram.into_iter().collect(), shapes, pixels)
    }

    /// Pins the metafile of the bounds sample record by record.
    #[test]
    fn emf_records_are_pinned() {
        let print = emf_fingerprint(molecule_to_emf_styled(&bounds_sample(), &StyleConfig::default()).unwrap());
        #[rustfmt::skip]
        let histogram = vec![
            (1, 1), (9, 1), (11, 1), (14, 1), (17, 1), (18, 1), (19, 2), (27, 11), (37, 26), (39, 7),
            (40, 12), (54, 42), (59, 5), (60, 5), (61, 6), (62, 5), (70, 14), (86, 1), (88, 72), (91, 1),
            (95, 5),
        ];
        // No bitmap: nothing casts a shadow.
        assert_eq!(print, (histogram, 821419162998035662, FNV_START), "{print:?}");
    }

    /// Pins the metafile of a shadowed structure record by record, the shadow's pixels (the GDI
    /// bitmap and the EMF+ PNG, which resvg draws the same way every time) included.
    #[test]
    fn emf_records_of_a_shadow_are_pinned() {
        let mut mol = benzylidene_barbiturate();
        shadow_all(&mut mol, crate::molecule::Shadow::default());
        let print = emf_fingerprint(molecule_to_emf_styled(&mol, &StyleConfig::default()).unwrap());
        assert_eq!(
            print,
            emf_fingerprint(molecule_to_emf_styled(&mol, &StyleConfig::default()).unwrap()),
            "the same metafile twice"
        );
        #[rustfmt::skip]
        let histogram = vec![
            (1, 1), (9, 2), (11, 2), (14, 1), (17, 2), (18, 2), (19, 2), (21, 1), (27, 32), (33, 1),
            (34, 1), (37, 64), (39, 9), (40, 31), (54, 62), (59, 7), (60, 7), (61, 10), (62, 7),
            (70, 34), (81, 1), (88, 116), (91, 2), (95, 22),
        ];
        assert_eq!(print, (histogram, 887131657029856375, 1588071681222363733), "{print:?}");
    }
}
