//! A [`DisplayList`] as an SVG picture: each item an element, each glyph a `<text>` at egui's
//! own layout position, the label cuts a mask and each shadow a blur filter.
//!
//! It needs no rasterizer, so it is here on every desktop platform: the Windows raster and EMF
//! paths ([`crate::molecule::image`]) draw from it, and a host that shows SVG can take it as it
//! is ([`crate::molecule::svg::molecule_to_svg_with`]).

use super::display::{Cap, DisplayList, Item, Layer, Prim};
use crate::widget::fonts::{DRAWING_FONTS, FontName, TABLE_FONTS, drawing_font, split_styled_name};
use crate::widget::rich_text::RichGalley;
use std::sync::{Arc, OnceLock};

/// Extra pixels of empty space around the drawn structure.
pub const MARGIN_PX: f32 = 12.0;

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

/// How [`molecule_to_svg_with`](crate::molecule::svg::molecule_to_svg_with) draws.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SvgOptions {
    /// The font of text whose span names none.
    pub font: SvgFont,
    /// Whether the structures' drop shadows are drawn.
    pub shadows: bool,
}

impl Default for SvgOptions {
    /// As the exported pictures are drawn: in the drawing's fonts, with the shadows.
    fn default() -> Self {
        Self { font: SvgFont::EguiBundled, shadows: true }
    }
}

/// System fonts plus egui's own bundled proportional font, loaded once. The returned family name
/// is egui's font, the last resort for a drawing's text (so that SVG labels rasterize with the
/// glyphs the widget shows); it falls back to `"sans-serif"` if that font can't be extracted.
pub(crate) fn egui_font() -> (Arc<fontdb::Database>, String) {
    static DB: OnceLock<(Arc<fontdb::Database>, String)> = OnceLock::new();
    DB.get_or_init(|| {
        // The system fonts (named fonts in text are drawn with them), read once for everything.
        let mut db = crate::widget::fonts::system_database().clone();
        let mut family = String::from("sans-serif");
        let defs = egui::FontDefinitions::default();
        if let Some(first) = defs.families.get(&egui::FontFamily::Proportional).and_then(|names| names.first())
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

/// An SVG paint attribute (`fill` or `stroke`) for straight RGBA: `black` for opaque black,
/// otherwise `rgb(…)` with an opacity attribute when it is translucent.
fn svg_paint(attr: &str, rgba: [u8; 4]) -> String {
    match rgba {
        [0, 0, 0, 255] => format!(r#"{attr}="black""#),
        [r, g, b, 255] => format!(r#"{attr}="rgb({r},{g},{b})""#),
        [r, g, b, a] => format!(r#"{attr}="rgb({r},{g},{b})" {attr}-opacity="{:.3}""#, a as f32 / 255.0),
    }
}

/// A glyph's SVG font family: its span's named font first, then `font`'s; for the standard font
/// of drawings ([`drawing_font`]) that one, then the others with its metrics.
fn glyph_family(named: Option<FontName>, font: SvgFont) -> String {
    let family = match font {
        SvgFont::EguiBundled => egui_font().1,
        SvgFont::HostSansSerif => String::from("sans-serif"),
    };
    let standard = drawing_font().map(|f| f.as_str());
    let named = named.map(|f| split_styled_name(f.as_str()).0);
    match (named.or(standard), standard) {
        (None, _) => family,
        (Some(f), Some(standard)) if f.eq_ignore_ascii_case(standard) => {
            let alike = DRAWING_FONTS.into_iter().filter(|a| *a != standard);
            let mut list: Vec<String> = std::iter::once(standard).chain(alike).map(svg_family).collect();
            list.push(family);
            if font == SvgFont::EguiBundled {
                list.push(String::from("sans-serif"));
            }
            list.join(", ")
        }
        // A table's font, on a system without it: the others like it.
        (Some(f), _) if TABLE_FONTS.contains(&f) => {
            let alike = TABLE_FONTS.into_iter().filter(|a| *a != f);
            let mut list: Vec<String> = std::iter::once(f).chain(alike).map(svg_family).collect();
            list.push(family);
            if font == SvgFont::EguiBundled {
                list.push(String::from("sans-serif"));
            }
            list.join(", ")
        }
        (Some(f), _) => format!("{}, {family}", svg_family(f)),
    }
}

/// The weight and style attributes of a glyph: `italic`, or what its named font's own name says
/// ("Arial Bold").
fn glyph_style(named: Option<FontName>, italic: bool) -> &'static str {
    let (_, bold, slanted) = named.map_or(("", false, false), |f| split_styled_name(f.as_str()));
    match (bold, italic || slanted) {
        (false, false) => "",
        (false, true) => r#" font-style="italic""#,
        (true, false) => r#" font-weight="bold""#,
        (true, true) => r#" font-weight="bold" font-style="italic""#,
    }
}

/// A font family name for an SVG `font-family` attribute: quoted, with what XML reserves escaped.
fn svg_family(name: &str) -> String {
    let escaped: String = name.chars().filter(|c| *c != '\'').map(xml_escape).collect();
    format!("'{escaped}'")
}

/// `list` as an SVG picture of `bounds` (the scene's, in its pixels) with a margin of
/// [`MARGIN_PX`] all round and a transparent background, its text in `font`: the shadows, the
/// page's shapes, the ring fills, then the bonds through the labels' mask, the labels, and the page objects.
pub fn to_svg(list: &DisplayList, bounds: egui::Rect, font: SvgFont) -> String {
    let mut s = svg_open(bounds);
    let masked = push_label_mask_svg(&mut s, list, bounds);
    push_shadows_svg(&mut s, list, bounds, masked, font);
    let shape = |i: &&Item| i.z == Layer::Shape;
    let last = |i: &&Item| matches!(i.z, Layer::ShapeOver | Layer::Object);
    for item in list.items.iter().filter(shape) {
        push_item_svg(&mut s, item, font);
    }
    let structures = list.items.iter().filter(|i| !shape(i) && !last(i));
    push_structure_svg(&mut s, structures, masked, font);
    for item in list.items.iter().filter(last) {
        push_item_svg(&mut s, item, font);
    }
    s.push_str("</g></svg>");
    s
}

/// The opening of the picture's SVG: its size (`bounds` and a margin of `MARGIN_PX` all round)
/// and the group that moves the scene into it. Closed with `</g></svg>`.
pub(crate) fn svg_open(bounds: egui::Rect) -> String {
    let w = bounds.width() + 2.0 * MARGIN_PX;
    let h = bounds.height() + 2.0 * MARGIN_PX;
    let dx = MARGIN_PX - bounds.min.x;
    let dy = MARGIN_PX - bounds.min.y;
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w:.0}" height="{h:.0}" viewBox="0 0 {w:.0} {h:.0}"><g transform="translate({dx:.3},{dy:.3})">"#
    )
}

/// The mask of the list's cuts, which cuts a hole through the bonds under each
/// label (rather than covering them with white), so the background stays transparent around the
/// labels. Whether there is one (there is none without cuts).
pub(crate) fn push_label_mask_svg(s: &mut String, list: &DisplayList, bounds: egui::Rect) -> bool {
    let masked = !list.cuts.is_empty();
    if masked {
        let w = bounds.width() + 2.0 * MARGIN_PX;
        let h = bounds.height() + 2.0 * MARGIN_PX;
        let (x, y) = (bounds.min.x - MARGIN_PX, bounds.min.y - MARGIN_PX);
        s.push_str(&format!(
            r#"<defs><mask id="labels" maskUnits="userSpaceOnUse" x="{x:.2}" y="{y:.2}" width="{w:.2}" height="{h:.2}"><rect x="{x:.2}" y="{y:.2}" width="{w:.2}" height="{h:.2}" fill="white"/>"#
        ));
        for r in &list.cuts {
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

/// The list's drop shadows: each a copy of what casts it (its text in `font`), drawn through a
/// filter that keeps only the copy's alpha (so what is transparent casts nothing), blurred, moved
/// and flooded with the shadow's colour.
pub(crate) fn push_shadows_svg(s: &mut String, list: &DisplayList, bounds: egui::Rect, masked: bool, font: SvgFont) {
    let w = bounds.width() + 2.0 * MARGIN_PX;
    let h = bounds.height() + 2.0 * MARGIN_PX;
    for (k, shadow) in list.shadows.iter().enumerate() {
        let (x, y) = (bounds.min.x - MARGIN_PX, bounds.min.y - MARGIN_PX);
        let [r, g, b, a] = shadow.rgba;
        s.push_str(&format!(
            r#"<defs><filter id="shadow{k}" filterUnits="userSpaceOnUse" x="{x:.2}" y="{y:.2}" width="{w:.2}" height="{h:.2}"><feGaussianBlur in="SourceAlpha" stdDeviation="{:.3}"/><feOffset dx="{:.3}" dy="{:.3}" result="cast"/><feFlood flood-color="rgb({r},{g},{b})" flood-opacity="{:.3}"/><feComposite in2="cast" operator="in"/></filter></defs><g filter="url(#shadow{k})">"#,
            shadow.blur * 0.5,
            shadow.offset.x,
            shadow.offset.y,
            a as f32 / 255.0
        ));
        push_structure_svg(s, list.casting(shadow), masked, font);
        s.push_str("</g>");
    }
}

/// The glyphs of `galley`, laid out from `base`, each a `<text>` at egui's own position, in
/// the drawing's fonts (as the raster and EMF paths draw them).
#[cfg(windows)]
pub(crate) fn push_glyphs_svg(s: &mut String, base: egui::Pos2, galley: &RichGalley) {
    push_glyphs_in(s, base, galley, SvgFont::EguiBundled);
}

/// [`push_glyphs_svg`] in `font`.
fn push_glyphs_in(s: &mut String, base: egui::Pos2, galley: &RichGalley, font: SvgFont) {
    for g in galley.glyph_placements() {
        let ch = xml_escape(g.chr);
        let style_attr = glyph_style(g.font, g.italic);
        let y = base.y + g.baseline_y;
        let family = glyph_family(g.font, font);
        let fill = svg_paint("fill", g.color.to_srgba_unmultiplied());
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

/// `items` of the structures: the ring fills, those the labels cut (the bonds) through the
/// labels' mask when `masked`, then the rest (the labels) over them, their text in `font`.
fn push_structure_svg<'i, 'a: 'i>(
    s: &mut String,
    items: impl Iterator<Item = &'i Item<'a>>,
    masked: bool,
    font: SvgFont,
) {
    let (under, over): (Vec<&Item>, Vec<&Item>) = items.partition(|i| i.z.is_structure());
    let (cut, fills): (Vec<&Item>, Vec<&Item>) = under.into_iter().partition(|i| i.z.is_cut());
    for item in fills {
        push_item_svg(s, item, font);
    }
    if masked {
        s.push_str(r#"<g mask="url(#labels)">"#);
    }
    for item in cut {
        push_item_svg(s, item, font);
    }
    if masked {
        s.push_str("</g>");
    }
    for item in over {
        push_item_svg(s, item, font);
    }
}

/// One item as an SVG element (a glyph's text, one element per glyph). A ring fill's colour is
/// always written with its opacity; any other colour as [`svg_paint`] writes it.
fn push_item_svg(s: &mut String, item: &Item, font: SvgFont) {
    let points =
        |points: &[egui::Pos2]| points.iter().map(|p| format!("{:.2},{:.2}", p.x, p.y)).collect::<Vec<_>>().join(" ");
    match item.prim {
        Prim::Polygon { points: pts, rgba } if item.z == Layer::RingFill => {
            let [r, g, b, a] = rgba;
            s.push_str(&format!(
                r#"<polygon points="{}" fill="rgb({r},{g},{b})" fill-opacity="{:.3}"/>"#,
                points(pts),
                a as f32 / 255.0
            ));
        }
        Prim::Polygon { points: pts, rgba } => {
            s.push_str(&format!(r#"<polygon points="{}" {}/>"#, points(pts), svg_paint("fill", rgba)));
        }
        Prim::Line { a, b, width, cap, rgba } => {
            let cap = match cap {
                Cap::Butt => "butt",
            };
            s.push_str(&format!(
                r#"<line x1="{:.2}" y1="{:.2}" x2="{:.2}" y2="{:.2}" {} stroke-width="{width:.3}" stroke-linecap="{cap}"/>"#,
                a.x,
                a.y,
                b.x,
                b.y,
                svg_paint("stroke", rgba)
            ));
        }
        Prim::Glyphs { galley, origin } => push_glyphs_in(s, origin, galley, font),
        Prim::Textured { points: pts, rgba, grain } => push_textured_svg(s, pts, rgba, grain),
    }
}

/// The polygon `pts` filled with `rgba` through a luminance mask of `grain`'s texture: a
/// `<pattern>` of the texture's image laid as the grain says. The image (a greyscale PNG) is
/// written into the picture once, the first time a texture is used, and every pattern of it
/// refers to it.
fn push_textured_svg(s: &mut String, pts: &[egui::Pos2], rgba: [u8; 4], grain: super::texture::Grain) {
    let points = pts.iter().map(|p| format!("{:.2},{:.2}", p.x, p.y)).collect::<Vec<_>>().join(" ");
    let Some([a, b, c, d, e, f]) = grain.uv.svg_matrix() else {
        s.push_str(&format!(r#"<polygon points="{points}" {}/>"#, svg_paint("fill", rgba)));
        return;
    };
    let image = format!("chembuilder-{}", grain.texture.name());
    if !s.contains(&format!(r#"id="{image}""#)) {
        let size = super::texture::SIZE;
        s.push_str(&format!(
            r#"<defs><image id="{image}" width="{size}" height="{size}" href="{}"/></defs>"#,
            grain.texture.data_url()
        ));
    }
    // Unique within the picture: where in it this element starts.
    let id = format!("grain{}", s.len());
    let size = super::texture::SIZE;
    s.push_str(&format!(
        r##"<defs><pattern id="{id}p" patternUnits="userSpaceOnUse" width="{size}" height="{size}" patternTransform="matrix({a:.6} {b:.6} {c:.6} {d:.6} {e:.3} {f:.3})"><use href="#{image}"/></pattern><mask id="{id}"><polygon points="{points}" fill="url(#{id}p)"/></mask></defs><polygon points="{points}" {} mask="url(#{id})"/>"##,
        svg_paint("fill", rgba)
    ));
}

/// The textured items of `list` alone (through the labels' mask), as a picture of `bounds`:
/// what the EMF draws as a bitmap.
#[cfg(windows)]
pub(crate) fn textured_svg(list: &DisplayList, bounds: egui::Rect) -> Option<String> {
    let textured: Vec<&Item> = list.items.iter().filter(|i| matches!(i.prim, Prim::Textured { .. })).collect();
    if textured.is_empty() {
        return None;
    }
    let mut s = svg_open(bounds);
    let masked = push_label_mask_svg(&mut s, list, bounds);
    push_structure_svg(&mut s, textured.into_iter(), masked, SvgFont::EguiBundled);
    s.push_str("</g></svg>");
    Some(s)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::display::{BLACK, Shadow, Tag};
    use egui::{Rect, pos2, vec2};

    /// The writer draws what the list says, scene or not: a hand-made list of a red ring fill,
    /// a bond line, a page object's triangle, one cut and a shadow of the bond.
    #[test]
    fn it_writes_the_list_it_is_given() {
        let ring = [pos2(0.0, 0.0), pos2(10.0, 0.0), pos2(5.0, 8.0)];
        let head = [pos2(20.0, 0.0), pos2(24.0, 2.0), pos2(20.0, 4.0)];
        let list = DisplayList {
            items: vec![
                Item {
                    z: Layer::RingFill,
                    tag: Tag::None,
                    prim: Prim::Polygon { points: &ring, rgba: [255, 0, 0, 255] },
                },
                Item {
                    z: Layer::Bond,
                    tag: Tag::Bond(7),
                    prim: Prim::Line {
                        a: pos2(0.0, 0.0),
                        b: pos2(10.0, 0.0),
                        width: 1.5,
                        cap: Cap::Butt,
                        rgba: [0, 0, 255, 128],
                    },
                },
                Item { z: Layer::Object, tag: Tag::Object(3), prim: Prim::Polygon { points: &head, rgba: BLACK } },
            ],
            cuts: vec![Rect::from_min_size(pos2(4.0, -1.0), vec2(2.0, 2.0))],
            shadows: vec![Shadow { offset: vec2(1.0, 2.0), blur: 3.0, rgba: [10, 20, 30, 255], items: vec![1] }],
        };
        let bounds = Rect::from_min_max(pos2(0.0, 0.0), pos2(24.0, 8.0));
        let svg = to_svg(&list, bounds, SvgFont::EguiBundled);
        let line = r#"<line x1="0.00" y1="0.00" x2="10.00" y2="0.00" stroke="rgb(0,0,255)" stroke-opacity="0.502" stroke-width="1.500" stroke-linecap="butt"/>"#;
        let expected = [
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="48" height="32" viewBox="0 0 48 32"><g transform="translate(12.000,12.000)">"#,
            r#"<defs><mask id="labels" maskUnits="userSpaceOnUse" x="-12.00" y="-12.00" width="48.00" height="32.00"><rect x="-12.00" y="-12.00" width="48.00" height="32.00" fill="white"/><rect x="4.00" y="-1.00" width="2.00" height="2.00" fill="black"/></mask></defs>"#,
            r#"<defs><filter id="shadow0" filterUnits="userSpaceOnUse" x="-12.00" y="-12.00" width="48.00" height="32.00"><feGaussianBlur in="SourceAlpha" stdDeviation="1.500"/><feOffset dx="1.000" dy="2.000" result="cast"/><feFlood flood-color="rgb(10,20,30)" flood-opacity="1.000"/><feComposite in2="cast" operator="in"/></filter></defs><g filter="url(#shadow0)">"#,
            r#"<g mask="url(#labels)">"#,
            line,
            "</g></g>",
            // The ring fill is not cut under the label; the bond is.
            r#"<polygon points="0.00,0.00 10.00,0.00 5.00,8.00" fill="rgb(255,0,0)" fill-opacity="1.000"/>"#,
            r#"<g mask="url(#labels)">"#,
            line,
            "</g>",
            r#"<polygon points="20.00,0.00 24.00,2.00 20.00,4.00" fill="black"/>"#,
            "</g></svg>",
        ]
        .concat();
        assert_eq!(svg, expected);

        // Without cuts there is no mask, and without shadows no filter.
        let bare = DisplayList { cuts: Vec::new(), shadows: Vec::new(), ..list };
        let svg = to_svg(&bare, bounds, SvgFont::EguiBundled);
        assert!(!svg.contains("mask") && !svg.contains("filter"), "{svg}");
        assert!(svg.contains(line), "{svg}");
    }
}
