//! The structure as an SVG picture, drawn from the shared scene ([`crate::widget::scene`]):
//! the same primitives the on-screen editor draws, at its scale ([`SCALE_FACTOR`]), with each
//! glyph placed at egui's own layout position.
//!
//! It needs no rasterizer, so it is here on every desktop platform: the Windows raster and EMF
//! paths ([`super::image`]) draw from it, and a host that shows SVG can take it as it is
//! ([`molecule_to_svg_with`]).

use super::Molecule;
use crate::config::StyleConfig;
use crate::widget::SCALE_FACTOR;
use crate::widget::fonts::FontName;
use crate::widget::rich_text::RichGalley;
use crate::widget::scene::{MoleculeScene, RenderTransform, SceneLabel, SceneShadow};
use egui::Vec2;
use std::sync::{Arc, OnceLock};

/// Extra pixels of empty space around the drawn structure.
pub(super) const MARGIN_PX: f32 = 12.0;

/// The fonts an SVG's text is drawn in when its span names none (a named one comes first either
/// way).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SvgFont {
    /// egui's own bundled font, which the picture is laid out with: exact for a renderer that
    /// has it (the raster paths load it), otherwise the renderer's own default font.
    #[default]
    EguiBundled,
    /// The viewer's `sans-serif`, for a picture another program shows with its own fonts.
    HostSansSerif,
}

/// How [`molecule_to_svg_with`] draws.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SvgOptions {
    /// The font of text whose span names none.
    pub font: SvgFont,
    /// Whether the structures' drop shadows are drawn.
    pub shadows: bool,
}

impl Default for SvgOptions {
    /// As the exported pictures are drawn: in egui's font, with the shadows.
    fn default() -> Self {
        Self {
            font: SvgFont::EguiBundled,
            shadows: true,
        }
    }
}

/// System fonts plus egui's own bundled proportional font, loaded once. The returned family name
/// is egui's font (so SVG labels rasterize with the same glyphs the widget shows); it falls back
/// to `"sans-serif"` if the bundled font can't be extracted.
pub(super) fn egui_font() -> (Arc<fontdb::Database>, String) {
    static DB: OnceLock<(Arc<fontdb::Database>, String)> = OnceLock::new();
    DB.get_or_init(|| {
        // The system fonts (named fonts in text are drawn with them), read once for everything.
        let mut db = crate::widget::fonts::system_database().clone();
        let mut family = String::from("sans-serif");
        let defs = egui::FontDefinitions::default();
        if let Some(first) = defs
            .families
            .get(&egui::FontFamily::Proportional)
            .and_then(|names| names.first())
            && let Some(data) = defs.font_data.get(first)
        {
            let before: Vec<fontdb::ID> = db.faces().map(|f| f.id).collect();
            db.load_font_data((*data.font).as_ref().to_vec());
            if let Some(face) = db.faces().find(|f| !before.contains(&f.id))
                && let Some((fam, _)) = face.families.first()
            {
                family = fam.clone();
            }
        }
        (Arc::new(db), family)
    })
    .clone()
}

// ─── Shared scene bounds ───────────────────────────────────────────────────────

/// Build the shared scene at `SCALE_FACTOR` px/unit (offset 0), plus the pixel bounding rect of
/// everything in it ([`MoleculeScene::bounds`]). Returned so both the SVG and EMF paths lay the
/// structure out identically. `layout` is the galley source. `None` when nothing is drawn.
pub(super) fn build_scene(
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
pub(super) fn layout_scene(
    mol: &Molecule,
    style: &StyleConfig,
) -> Option<(MoleculeScene, egui::Rect)> {
    let mut fonts = crate::widget::fonts::standalone_fonts();
    let mut view = fonts.with_pixels_per_point(1.0);
    build_scene(mol, style, |job| view.layout_job(job))
}

// ─── SVG ───────────────────────────────────────────────────────────────────────

fn xml_escape(c: char) -> String {
    match c {
        '&' => "&amp;".into(),
        '<' => "&lt;".into(),
        '>' => "&gt;".into(),
        '"' => "&quot;".into(),
        '\'' => "&apos;".into(),
        other => other.to_string(),
    }
}

/// An SVG paint attribute (`fill` or `stroke`) for straight RGBA, `None` being black: `black`
/// for opaque black (what everything was before colours), otherwise `rgb(…)` with an opacity
/// attribute when it is translucent.
fn svg_paint(attr: &str, rgba: Option<[u8; 4]>) -> String {
    match rgba {
        None | Some([0, 0, 0, 255]) => format!(r#"{attr}="black""#),
        Some([r, g, b, 255]) => format!(r#"{attr}="rgb({r},{g},{b})""#),
        Some([r, g, b, a]) => format!(
            r#"{attr}="rgb({r},{g},{b})" {attr}-opacity="{:.3}""#,
            a as f32 / 255.0
        ),
    }
}

/// [`svg_paint`] for a glyph's (premultiplied) egui colour.
fn svg_glyph_fill(color: egui::Color32) -> String {
    svg_paint("fill", Some(color.to_srgba_unmultiplied()))
}

/// A glyph's SVG font family: its span's named font first, then `font`'s.
fn glyph_family(named: Option<FontName>, font: SvgFont) -> String {
    let family = match font {
        SvgFont::EguiBundled => egui_font().1,
        SvgFont::HostSansSerif => String::from("sans-serif"),
    };
    match named {
        Some(f) => format!("{}, {family}", svg_family(f.as_str())),
        None => family,
    }
}

/// A font family name for an SVG `font-family` attribute: quoted, with what XML reserves escaped.
fn svg_family(name: &str) -> String {
    let escaped: String = name
        .chars()
        .filter(|c| *c != '\'')
        .map(xml_escape)
        .collect();
    format!("'{escaped}'")
}

/// The opening of the picture's SVG: its size (`bounds` and a margin of `MARGIN_PX` all round)
/// and the group that moves the scene into it. Closed with `</g></svg>`.
pub(super) fn svg_open(bounds: egui::Rect) -> String {
    let w = bounds.width() + 2.0 * MARGIN_PX;
    let h = bounds.height() + 2.0 * MARGIN_PX;
    let dx = MARGIN_PX - bounds.min.x;
    let dy = MARGIN_PX - bounds.min.y;
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w:.0}" height="{h:.0}" viewBox="0 0 {w:.0} {h:.0}"><g transform="translate({dx:.3},{dy:.3})">"#
    )
}

/// The mask that cuts a hole through the ring fills and bonds under each label (rather than
/// covering them with white), so the background stays transparent around the labels. Whether
/// there is one (there is none without labels).
pub(super) fn push_label_mask_svg(
    s: &mut String,
    scene: &MoleculeScene,
    bounds: egui::Rect,
) -> bool {
    let masked = !scene.labels.is_empty();
    if masked {
        let w = bounds.width() + 2.0 * MARGIN_PX;
        let h = bounds.height() + 2.0 * MARGIN_PX;
        let (x, y) = (bounds.min.x - MARGIN_PX, bounds.min.y - MARGIN_PX);
        s.push_str(&format!(
            r#"<defs><mask id="labels" maskUnits="userSpaceOnUse" x="{x:.2}" y="{y:.2}" width="{w:.2}" height="{h:.2}"><rect x="{x:.2}" y="{y:.2}" width="{w:.2}" height="{h:.2}" fill="white"/>"#
        ));
        for label in scene.labels.values() {
            let r = label.mask.expand(scene.label_bg_pad);
            s.push_str(&format!(
                r#"<rect x="{:.2}" y="{:.2}" width="{:.2}" height="{:.2}" fill="black"/>"#,
                r.min.x,
                r.min.y,
                r.width(),
                r.height()
            ));
        }
        s.push_str(r#"</mask></defs>"#);
    }
    masked
}

/// The structures' drop shadows: each a copy of what casts it (its text in `font`), drawn
/// through a filter that keeps only the copy's alpha (so what is transparent casts nothing),
/// blurred, moved and flooded with the shadow's colour. Page objects cast none.
pub(super) fn push_shadows_svg(
    s: &mut String,
    scene: &MoleculeScene,
    bounds: egui::Rect,
    masked: bool,
    font: SvgFont,
) {
    let w = bounds.width() + 2.0 * MARGIN_PX;
    let h = bounds.height() + 2.0 * MARGIN_PX;
    for (k, shadow) in scene.shadows.iter().enumerate() {
        let (x, y) = (bounds.min.x - MARGIN_PX, bounds.min.y - MARGIN_PX);
        let [r, g, b, a] = shadow.rgba;
        s.push_str(&format!(
            r#"<defs><filter id="shadow{k}" filterUnits="userSpaceOnUse" x="{x:.2}" y="{y:.2}" width="{w:.2}" height="{h:.2}"><feGaussianBlur in="SourceAlpha" stdDeviation="{:.3}"/><feOffset dx="{:.3}" dy="{:.3}" result="cast"/><feFlood flood-color="rgb({r},{g},{b})" flood-opacity="{:.3}"/><feComposite in2="cast" operator="in"/></filter></defs><g filter="url(#shadow{k})">"#,
            shadow.blur * 0.5,
            shadow.offset.x,
            shadow.offset.y,
            a as f32 / 255.0
        ));
        let labels: Vec<&SceneLabel> = shadow
            .labels
            .iter()
            .filter_map(|a| scene.labels.get(a))
            .collect();
        push_structure_svg(s, scene, Some(shadow), masked, &labels, font);
        s.push_str("</g>");
    }
}

/// The glyphs of `galley`, laid out from `base`, each a `<text>` at egui's own position, in
/// egui's font (as the raster and EMF paths draw them).
#[cfg(windows)]
pub(super) fn push_glyphs_svg(s: &mut String, base: egui::Pos2, galley: &RichGalley) {
    push_glyphs_in(s, base, galley, SvgFont::EguiBundled);
}

/// [`push_glyphs_svg`] in `font`.
fn push_glyphs_in(s: &mut String, base: egui::Pos2, galley: &RichGalley, font: SvgFont) {
    for g in galley.glyph_placements() {
        let ch = xml_escape(g.chr);
        let style_attr = if g.italic {
            r#" font-style="italic""#
        } else {
            ""
        };
        let y = base.y + g.baseline_y;
        let family = glyph_family(g.font, font);
        let fill = svg_glyph_fill(g.color);
        let mut emit = |gx: f32| {
            s.push_str(&format!(
                r#"<text x="{gx:.3}" y="{y:.3}" font-size="{:.3}" font-family="{family}"{style_attr} {fill} xml:space="preserve">{ch}</text>"#,
                g.size
            ));
        };
        emit(base.x + g.x);
        if let Some(dxb) = g.bold_offset {
            emit(base.x + g.x + dxb); // faux-bold double strike, as egui does on-screen
        }
    }
}

/// [`molecule_to_svg_with`] as the exported pictures are drawn ([`SvgOptions::default`]).
#[cfg(any(windows, test))]
pub(super) fn molecule_to_svg_styled(mol: &Molecule, style: &StyleConfig) -> Option<String> {
    molecule_to_svg_with(mol, style, &SvgOptions::default())
}

/// `mol` in `style` as an SVG: the structures' shadows (with [`SvgOptions::shadows`]), their ring
/// fills and bonds (with a hole cut under each label), each label glyph at egui's own layout
/// position, then the page objects (arrows, texts). The background stays transparent, with a
/// margin of [`MARGIN_PX`] pixels all round; the picture is in pixels at [`SCALE_FACTOR`] per
/// unit. `None` when there is nothing to draw.
pub fn molecule_to_svg_with(
    mol: &Molecule,
    style: &StyleConfig,
    opts: &SvgOptions,
) -> Option<String> {
    let (scene, bounds) = layout_scene(mol, style)?;
    let mut s = svg_open(bounds);
    let masked = push_label_mask_svg(&mut s, &scene, bounds);

    // The shadows, under all of the structures' ring fills, bonds and labels.
    if opts.shadows {
        push_shadows_svg(&mut s, &scene, bounds, masked, opts.font);
    }

    let labels: Vec<&SceneLabel> = scene.labels.values().collect();
    push_structure_svg(&mut s, &scene, None, masked, &labels, opts.font);

    // Page objects (arrows, texts) over everything else.
    for obj in &scene.objects {
        for st in &obj.strokes {
            s.push_str(&format!(
                r#"<line x1="{:.2}" y1="{:.2}" x2="{:.2}" y2="{:.2}" stroke="black" stroke-width="{:.3}" stroke-linecap="butt"/>"#,
                st.a.x, st.a.y, st.b.x, st.b.y, st.width
            ));
        }
        for fill in &obj.fills {
            let pts = fill
                .iter()
                .map(|p| format!("{:.2},{:.2}", p.x, p.y))
                .collect::<Vec<_>>()
                .join(" ");
            s.push_str(&format!(r#"<polygon points="{pts}" fill="black"/>"#));
        }
        for line in &obj.texts {
            push_glyphs_in(&mut s, line.rect.min, &line.galley, opts.font);
        }
    }

    s.push_str("</g></svg>");
    Some(s)
}

/// The ring fills and bonds of `scene` (through the labels' mask when `masked`), then the glyphs
/// of `labels` in `font`: everything, or only what casts `shadow`.
fn push_structure_svg(
    s: &mut String,
    scene: &MoleculeScene,
    shadow: Option<&SceneShadow>,
    masked: bool,
    labels: &[&SceneLabel],
    font: SvgFont,
) {
    if masked {
        s.push_str(r#"<g mask="url(#labels)">"#);
    }

    // Ring fills (backmost). Translucent RGBA → fill + fill-opacity.
    for (i, poly) in scene.ring_fills.iter().enumerate() {
        if shadow.is_some_and(|sh| !sh.ring_fills.contains(&i)) {
            continue;
        }
        let pts = poly
            .points
            .iter()
            .map(|p| format!("{:.2},{:.2}", p.x, p.y))
            .collect::<Vec<_>>()
            .join(" ");
        let [r, g, b, a] = poly.rgba;
        s.push_str(&format!(
            r#"<polygon points="{pts}" fill="rgb({r},{g},{b})" fill-opacity="{:.3}"/>"#,
            a as f32 / 255.0
        ));
    }

    // Bonds: stroked lines + filled stereo wedges, in the bond's colour (black by default). The
    // lines end square at their end points, as the canvas's (and the EMF's) do: the scene adds
    // the round ends a wide line has at its atoms itself.
    for (i, bond) in scene.bonds.iter().enumerate() {
        if shadow.is_some_and(|sh| !sh.bonds.contains(&i)) {
            continue;
        }
        let stroke = svg_paint("stroke", bond.color);
        for st in &bond.strokes {
            s.push_str(&format!(
                r#"<line x1="{:.2}" y1="{:.2}" x2="{:.2}" y2="{:.2}" {stroke} stroke-width="{:.3}" stroke-linecap="butt"/>"#,
                st.a.x, st.a.y, st.b.x, st.b.y, st.width
            ));
        }
        let fill_attr = svg_paint("fill", bond.color);
        for fill in &bond.fills {
            let pts = fill
                .iter()
                .map(|p| format!("{:.2},{:.2}", p.x, p.y))
                .collect::<Vec<_>>()
                .join(" ");
            s.push_str(&format!(r#"<polygon points="{pts}" {fill_attr}/>"#));
        }
    }

    if masked {
        s.push_str("</g>");
    }
    for label in labels {
        push_glyphs_in(s, label.rect.min, &label.galley, font);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::molecule::{BondOrder, Shadow};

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
