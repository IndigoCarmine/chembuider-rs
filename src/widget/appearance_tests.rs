//! What the canvas paints for the appearance settings (OPE-16): a bond's line colour, an atom
//! label's and a page text's colour — each independent of the others — and the drop shadows
//! of the structures, painted before every structure's ring fills, bonds and labels.

use super::ChemStructEditor;
use crate::molecule::{BondOrder, PageObject, Shadow};
use egui::{Color32, ColorImage, Pos2, Rect, Shape, TextureId};
use std::collections::HashMap;
use std::sync::Arc;

const RED: [u8; 4] = [220, 20, 30, 255];
const BLUE: [u8; 4] = [10, 40, 230, 255];
const GREEN: [u8; 4] = [0, 128, 0, 255];

fn c32([r, g, b, a]: [u8; 4]) -> Color32 {
    Color32::from_rgba_unmultiplied(r, g, b, a)
}

/// Every painted shape, groups flattened, in paint order.
fn painted(editor: &mut ChemStructEditor) -> Vec<Shape> {
    clipped(editor).into_iter().map(|(_, s)| s).collect()
}

/// [`painted`], each shape with the clip rect it was painted in.
fn clipped(editor: &mut ChemStructEditor) -> Vec<(egui::Rect, Shape)> {
    clipped_with_images(editor).0
}

/// The images a frame uploaded, by texture: the shadows' textures.
type Images = HashMap<TextureId, Arc<ColorImage>>;

/// [`clipped`], with the images the frame uploaded.
fn clipped_with_images(editor: &mut ChemStructEditor) -> (Vec<(egui::Rect, Shape)>, Images) {
    let ctx = egui::Context::default();
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 480.0))),
        ..Default::default()
    };
    let (output, images) = crate::testkit::run_ui_with_images(&ctx, raw, |ui| {
        editor.ui(ui);
    });
    fn flatten(clip: egui::Rect, shape: &Shape, out: &mut Vec<(egui::Rect, Shape)>) {
        match shape {
            Shape::Vec(shapes) => shapes.iter().for_each(|s| flatten(clip, s, out)),
            s => out.push((clip, s.clone())),
        }
    }
    let mut out = Vec::new();
    for clipped in &output.shapes {
        flatten(clipped.clip_rect, &clipped.shape, &mut out);
    }
    (out, images)
}

/// A drop shadow as painted: an image (its texture, the rect it covers, its tint).
type ShadowImage = (TextureId, Rect, Color32);

/// The drop shadow `shape` paints, if it is one.
fn shadow_image(shape: &Shape) -> Option<ShadowImage> {
    match shape {
        Shape::Mesh(m) if m.texture_id != TextureId::default() => {
            Some((m.texture_id, m.calc_bounds(), m.vertices[0].color))
        }
        _ => None,
    }
}

/// The alpha (0–255) of the shadow texture `image`, painted over `rect`, at the screen point
/// `p` (interpolated, as a linear texture is sampled); 0 outside it.
fn alpha_at(image: &ColorImage, rect: Rect, p: Pos2) -> f32 {
    if !rect.contains(p) {
        return 0.0;
    }
    let [w, h] = image.size;
    let x = ((p.x - rect.min.x) / rect.width() * w as f32 - 0.5).clamp(0.0, w as f32 - 1.0);
    let y = ((p.y - rect.min.y) / rect.height() * h as f32 - 0.5).clamp(0.0, h as f32 - 1.0);
    let (x0, y0) = (x.floor() as usize, y.floor() as usize);
    let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
    let (fx, fy) = (x - x0 as f32, y - y0 as f32);
    let a = |x: usize, y: usize| image.pixels[y * w + x].a() as f32;
    (a(x0, y0) * (1.0 - fx) + a(x1, y0) * fx) * (1.0 - fy) + (a(x0, y1) * (1.0 - fx) + a(x1, y1) * fx) * fy
}

/// The most alpha the shadow texture `image` (painted over `rect`) has in `area`, sampled
/// every half point.
fn most_alpha_in(image: &ColorImage, rect: Rect, area: Rect) -> f32 {
    let mut most = 0.0f32;
    let mut y = area.min.y;
    while y <= area.max.y {
        let mut x = area.min.x;
        while x <= area.max.x {
            most = most.max(alpha_at(image, rect, Pos2::new(x, y)));
            x += 0.5;
        }
        y += 0.5;
    }
    most
}

/// The ends of the bond line painted in `color`.
fn segment_in(shapes: &[Shape], color: Color32) -> (Pos2, Pos2) {
    shapes
        .iter()
        .find_map(|s| match s {
            Shape::LineSegment { points, stroke } if stroke.color == color => Some((points[0], points[1])),
            _ => None,
        })
        .unwrap()
}

/// The screen rect of the text shape drawing `text`.
fn text_rect(shapes: &[Shape], text: &str) -> Rect {
    shapes
        .iter()
        .find_map(|s| match s {
            Shape::Text(t) if t.galley.job.text == text => Some(t.visual_bounding_rect()),
            _ => None,
        })
        .unwrap()
}

/// Give every atom the drop shadow `shadow`: the one structure casts it.
fn shadow_all(e: &mut ChemStructEditor, shadow: Shadow) {
    e.molecule.atoms.iter_mut().for_each(|a| a.shadow = Some(shadow));
}

/// The colour a text shape draws `text` in: its override, else its first section's.
fn text_color(shape: &Shape, text: &str) -> Option<Color32> {
    match shape {
        Shape::Text(t) if t.galley.job.text == text => {
            Some(t.override_text_color.unwrap_or_else(|| t.galley.job.sections[0].format.color))
        }
        _ => None,
    }
}

fn line_color(shape: &Shape) -> Option<Color32> {
    match shape {
        Shape::LineSegment { stroke, .. } => Some(stroke.color),
        _ => None,
    }
}

/// Ethanol with its C–O bond red, its O blue, and a green text.
fn coloured() -> ChemStructEditor {
    let mut e = ChemStructEditor::default();
    let c1 = e.molecule.add_atom("C".into(), [0.0, 0.0], 0);
    let c2 = e.molecule.add_atom("C".into(), [1.3, 0.75], 0);
    let o = e.molecule.add_atom("O".into(), [2.6, 0.0], 0);
    e.molecule.add_bond(c1, c2, BondOrder::Single);
    let co = e.molecule.add_bond(c2, o, BondOrder::Single);
    e.molecule.bond_by_id_mut(co).unwrap().color = Some(RED);
    e.molecule.atom_by_id_mut(o).unwrap().color = Some(BLUE);
    let t = e.molecule.add_text([0.0, 3.0], "THF");
    if let Some(PageObject::Text(t)) = e.molecule.object_by_id_mut(t) {
        t.color = Some(GREEN);
    }
    e
}

#[test]
fn the_canvas_paints_each_colour_where_it_was_set() {
    let mut e = coloured();
    let shapes = painted(&mut e);
    let lines: Vec<Color32> = shapes.iter().filter_map(line_color).collect();
    assert!(lines.contains(&c32(RED)), "the C–O bond is red: {lines:?}");
    assert!(lines.contains(&Color32::BLACK), "the C–C bond stays black: {lines:?}");
    assert!(!lines.contains(&c32(BLUE)), "the label's colour is not the bond's");
    let o: Vec<Color32> = shapes.iter().filter_map(|s| text_color(s, "OH")).collect();
    assert_eq!(o, vec![c32(BLUE)], "the O's label is blue, its bond notwithstanding");
    let thf: Vec<Color32> = shapes.iter().filter_map(|s| text_color(s, "THF")).collect();
    assert_eq!(thf, vec![c32(GREEN)]);
}

#[test]
fn the_scene_carries_the_colours_for_every_backend() {
    let e = coloured();
    let mut fonts = crate::widget::fonts::standalone_fonts();
    let mut view = fonts.with_pixels_per_point(1.0);
    let xf =
        super::scene::RenderTransform { coord_scale: super::SCALE_FACTOR, offset: egui::Vec2::ZERO, visual_scale: 1.0 };
    let scene = super::scene::MoleculeScene::build(&e.molecule, &e.config.style, xf, |job| view.layout_job(job));
    let colours: Vec<Option<[u8; 4]>> = scene.bonds.iter().map(|b| b.color).collect();
    assert!(colours.contains(&Some(RED)) && colours.contains(&None), "{colours:?}");
    let o = e.molecule.atoms.iter().find(|a| a.element == "O").unwrap().id;
    assert!(scene.labels[&o].galley.glyph_placements().iter().all(|g| g.color == c32(BLUE)));
    let text = &scene.objects[0].texts[0];
    assert!(text.galley.glyph_placements().iter().all(|g| g.color == c32(GREEN)));
    assert!(scene.shadows.is_empty());
}

/// The shadow is painted before everything of the structure, as one texture (white, so its
/// tint is its colour), offset by the shadow's offset: a sharp shadow is opaque under where a
/// bond would be moved to, and nothing where it is. The labels cast one too, in the same texture
/// (so under every bond, and it cannot cover another structure's); page texts cast none.
#[test]
fn the_shadow_is_painted_first_in_its_colour_and_offset() {
    let mut e = coloured();
    let shadow = Shadow { color: [40, 50, 60, 200], offset: [0.2, 0.3], blur: 0.0 };
    shadow_all(&mut e, shadow);
    let (shapes, images) = clipped_with_images(&mut e);
    let shapes: Vec<Shape> = shapes.into_iter().map(|(_, s)| s).collect();
    let first_shadow = shapes.iter().position(|s| shadow_image(s).is_some()).expect("the shadow");
    let (id, rect, tint) = shadow_image(&shapes[first_shadow]).unwrap();
    assert_eq!(tint, c32(shadow.color), "in its colour");
    let image = &images[&id];
    assert!(image.pixels.iter().all(|p| p.r() == p.a() && p.g() == p.a() && p.b() == p.a()), "white");
    let first_bond = shapes.iter().position(|s| line_color(s) == Some(Color32::BLACK)).unwrap();
    assert!(first_shadow < first_bond, "the shadow goes under the bonds");
    let label = shapes.iter().position(|s| text_color(s, "OH") == Some(c32(BLUE))).unwrap();
    assert!(first_shadow < label);
    // The shadow of the red bond is that bond moved by the offset (zoom 1: SCALE_FACTOR px/unit).
    let d = egui::vec2(shadow.offset[0], shadow.offset[1]) * super::SCALE_FACTOR * e.zoom;
    let (a, b) = segment_in(&shapes, c32(RED));
    let (mid, normal) = (a.lerp(b, 0.5), (b - a).normalized().rot90());
    assert!(alpha_at(image, rect, mid + d) >= 250.0, "a shadow of the red bond, offset by {d:?}");
    assert_eq!(alpha_at(image, rect, mid + d + normal * 5.0), 0.0, "as wide as the bond");
    assert_eq!(alpha_at(image, rect, mid + d - normal * 5.0), 0.0);
    assert_eq!(alpha_at(image, rect, mid), 0.0, "not where the bond is");
    // The label's: its letters' shapes, moved.
    let oh = text_rect(&shapes, "OH");
    assert!(most_alpha_in(image, rect, oh.translate(d)) >= 250.0, "the label casts one");
    // Page texts cast none.
    assert_eq!(most_alpha_in(image, rect, text_rect(&shapes, "THF").translate(d).expand(2.0)), 0.0);
}

/// A blurred shadow fades out over its blur: across the red bond's, its alpha falls off from
/// the middle as a Gaussian of half the blur radius would (10 px here: a standard deviation of
/// 5 px), and the texture reaches three standard deviations past the bond.
#[test]
fn a_blurred_shadow_fades_out_over_its_blur() {
    let mut e = coloured();
    shadow_all(&mut e, Shadow { blur: 0.2, ..Shadow::default() });
    let (shapes, images) = clipped_with_images(&mut e);
    let shapes: Vec<Shape> = shapes.into_iter().map(|(_, s)| s).collect();
    let (id, rect, _) = shapes.iter().find_map(shadow_image).expect("the shadow");
    let image = &images[&id];
    let d = egui::vec2(Shadow::default().offset[0], Shadow::default().offset[1]) * super::SCALE_FACTOR * e.zoom;
    let (a, b) = segment_in(&shapes, c32(RED));
    let (mid, normal) = (a.lerp(b, 0.5) + d, (b - a).normalized().rot90());
    for side in [normal, -normal] {
        let across: Vec<f32> =
            [0.0, 3.0, 6.0, 10.0, 15.0].iter().map(|x| alpha_at(image, rect, mid + side * *x)).collect();
        assert!(across.windows(2).all(|w| w[0] > w[1]), "fading out: {across:?}");
        // A 2-px line blurred by σ = 5 px: e^(-x²/2σ²) of the middle, to a few levels.
        assert!((across[2] / across[0] - (-0.72f32).exp()).abs() < 0.1, "at 6 px: {across:?}");
        assert!(across[4] < 0.05 * across[0], "all but gone at 3σ: {across:?}");
    }
    assert!(across_bond_reach(rect, a + d, b + d) >= 15.0 - 0.01, "three standard deviations round");
}

/// How far `rect` reaches past the segment `a`–`b` at the least, each way.
fn across_bond_reach(rect: Rect, a: Pos2, b: Pos2) -> f32 {
    let r = Rect::from_two_pos(a, b);
    [r.min.x - rect.min.x, r.min.y - rect.min.y, rect.max.x - r.max.x, rect.max.y - r.max.y]
        .into_iter()
        .fold(f32::MAX, f32::min)
}

#[test]
fn no_shadow_paints_nothing_extra() {
    let mut plain = coloured();
    let mut shadowed = coloured();
    shadow_all(&mut shadowed, Shadow::default());
    assert!(painted(&mut shadowed).len() > painted(&mut plain).len());
}

/// The label backgrounds hide what is under a label; the shadows are painted again inside them
/// (clipped to them, the same texture), after them and before the labels, so a label shows over
/// its shadow.
#[test]
fn shadows_are_painted_again_inside_the_label_backgrounds() {
    let mut e = coloured();
    let shadow = Shadow { color: [40, 50, 60, 200], offset: [0.1, 0.1], blur: 0.0 };
    shadow_all(&mut e, shadow);
    let shapes = clipped(&mut e);
    let first = shapes.iter().find_map(|(_, s)| shadow_image(s)).expect("the shadow");
    let label = shapes.iter().position(|(_, s)| text_color(s, "OH") == Some(c32(BLUE))).unwrap();
    // The label's background: the last white box before it (the canvas is one too).
    let background = shapes[..label]
        .iter()
        .rposition(|(_, s)| matches!(s, Shape::Rect(r) if r.fill == Color32::WHITE))
        .expect("a label background");
    let again: Vec<(Rect, ShadowImage)> =
        shapes[background..label].iter().filter_map(|(c, s)| Some((*c, shadow_image(s)?))).collect();
    assert_eq!(again.len(), 1, "the shadow, once more");
    assert_eq!(again[0].1, first, "the same texture, in the same place and colour");
    let Shape::Rect(bg) = &shapes[background].1 else { unreachable!() };
    assert!(bg.rect.contains_rect(again[0].0), "clipped to the background: {:?} in {:?}", again[0].0, bg.rect);
}

/// Two structures: only the shadowed one casts a shadow.
#[test]
fn only_the_shadowed_structure_casts_one() {
    let mut e = coloured();
    let n = e.molecule.add_atom("N".into(), [6.0, 0.0], 0);
    let shadow = Shadow { color: [40, 50, 60, 200], offset: [0.1, 0.1], blur: 0.0 };
    e.molecule.atom_by_id_mut(n).unwrap().shadow = Some(shadow);
    let (shapes, images) = clipped_with_images(&mut e);
    let shapes: Vec<Shape> = shapes.into_iter().map(|(_, s)| s).collect();
    let shadows: Vec<ShadowImage> = shapes.iter().filter_map(shadow_image).collect();
    assert!(shadows.iter().all(|s| *s == shadows[0]), "one shadow: {shadows:?}");
    let (id, rect, tint) = shadows[0];
    assert_eq!(tint, c32(shadow.color));
    let image = &images[&id];
    let d = egui::vec2(5.0, 5.0);
    let n_label = e.label_rects()[&n];
    assert!(most_alpha_in(image, rect, n_label.translate(d)) >= 250.0, "the N's label");
    for colour in [Color32::BLACK, c32(RED)] {
        let (a, b) = segment_in(&shapes, colour);
        assert_eq!(alpha_at(image, rect, a.lerp(b, 0.5) + d), 0.0, "ethanol's bonds cast none");
    }
    assert_eq!(most_alpha_in(image, rect, text_rect(&shapes, "OH").translate(d)), 0.0, "nor its O");
}

/// What is transparent casts no shadow, and what is translucent a fainter one.
#[test]
fn a_transparent_bond_or_label_casts_no_shadow() {
    let mut e = coloured();
    let shadow = Shadow { color: [40, 50, 60, 200], offset: [0.1, 0.1], blur: 0.0 };
    shadow_all(&mut e, shadow);
    let co = e.molecule.bonds.iter().find(|b| b.color == Some(RED)).unwrap().id;
    let o = e.molecule.atoms.iter().find(|a| a.element == "O").unwrap().id;
    let d = egui::vec2(5.0, 5.0);
    // The shadow's alpha under the bond drawn in `colour`, and its most under the O's label.
    let shadow_of = |e: &mut ChemStructEditor, colour: Color32| {
        let (shapes, images) = clipped_with_images(e);
        let shapes: Vec<Shape> = shapes.into_iter().map(|(_, s)| s).collect();
        let (id, rect, _) = shapes.iter().find_map(shadow_image).expect("the C–C bond's shadow");
        let (a, b) = segment_in(&shapes, colour);
        (
            alpha_at(&images[&id], rect, a.lerp(b, 0.5) + d),
            most_alpha_in(&images[&id], rect, e.label_rects()[&o].translate(d)),
        )
    };
    assert!(shadow_of(&mut e, Color32::BLACK).0 >= 250.0, "the C–C bond's");
    // The C–O bond drawn in a transparent colour (black, so it can be found), the O too.
    e.molecule.bond_by_id_mut(co).unwrap().color = Some([0, 0, 0, 0]);
    e.molecule.atom_by_id_mut(o).unwrap().color = Some([10, 40, 230, 0]);
    let (co_shadow, o_shadow) = shadow_of(&mut e, Color32::TRANSPARENT);
    assert_eq!(co_shadow, 0.0, "the C–O bond casts none");
    assert_eq!(o_shadow, 0.0, "the O's label casts none");
    // Half transparent: half as dark.
    e.molecule.bond_by_id_mut(co).unwrap().color = Some([0, 0, 0, 128]);
    let (faint, _) = shadow_of(&mut e, Color32::from_rgba_unmultiplied(0, 0, 0, 128));
    assert!((faint - 128.0).abs() <= 3.0, "a translucent bond's is fainter: {faint}");
}

/// A design formats the structure the selection touches, or every one with nothing selected,
/// as one undo step; the canvas then paints it in the design's lines and colours.
#[test]
fn a_design_formats_the_selected_structure_in_one_undo_step() {
    use crate::molecule::LineStyle;
    use crate::molecule::design::PresetDesign;
    let mut e = coloured();
    let lone = e.molecule.add_atom("N".into(), [8.0, 0.0], 0);
    let fountain = PresetDesign::by_id("fountain_pen").unwrap();
    let c1 = e.molecule.atoms[0].id;
    e.selected_atoms.insert(c1);
    assert!(e.apply_design(fountain));
    assert!(
        e.molecule.bonds.iter().all(|b| b.line_style == LineStyle::Fountain && b.color == Some(fountain.color.ink))
    );
    assert_eq!(e.molecule.atom_by_id(lone).unwrap().color, None, "another structure is left alone");
    assert!(!e.apply_design(fountain), "nothing more to change");
    let lines: Vec<Color32> = painted(&mut e).iter().filter_map(line_color).collect();
    assert!(lines.iter().all(|&c| c == c32(fountain.color.ink)), "{lines:?}");

    e.undo();
    assert!(e.molecule.bonds.iter().all(|b| b.line_style == LineStyle::Plain));
    assert_eq!(e.molecule.bonds[1].color, Some(RED), "as it was before");

    e.selected_atoms.clear();
    assert!(e.apply_design(PresetDesign::by_id("chalk").unwrap()));
    assert!(e.molecule.atom_by_id(lone).unwrap().color.is_some(), "nothing selected: every structure");
}

/// A line style and a colour style apply on their own, each one undo step, each leaving what
/// the other sets.
#[test]
fn line_and_colour_styles_apply_on_their_own() {
    use crate::molecule::LineStyle;
    use crate::molecule::design::{ColorStyle, MARKER};
    let mut e = coloured();
    assert!(e.apply_line_style(LineStyle::Pencil));
    assert!(e.molecule.bonds.iter().all(|b| b.line_style == LineStyle::Pencil));
    assert_eq!(e.molecule.bonds[1].color, Some(RED), "the colour is the bond's own still");
    assert!(!e.apply_line_style(LineStyle::Pencil));

    assert!(e.apply_color_style(ColorStyle::by_id("marker").unwrap()));
    assert!(e.molecule.bonds.iter().all(|b| b.line_style == LineStyle::Pencil && b.underlay == MARKER.underlay));
    assert!(e.molecule.bonds.iter().all(|b| b.color == Some(MARKER.ink)));

    e.undo();
    assert_eq!(e.molecule.bonds[1].color, Some(RED), "the colour style taken back alone");
    assert!(e.molecule.bonds.iter().all(|b| b.line_style == LineStyle::Pencil));
    e.undo();
    assert!(e.molecule.bonds.iter().all(|b| b.line_style == LineStyle::Plain));
}
