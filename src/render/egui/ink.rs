//! Where the ink of a picture is, on average: the centroid the eye gives a structure, for the
//! layout frames spaced by it ([`Spacing::Visual`](crate::molecule::Spacing::Visual)).
//!
//! The display list is drawn in grey on white, as the exported pictures draw it but for the
//! shadows, with the shapes and glyphs of the canvas's shadows ([`super::shadow`]), and each
//! pixel weighs as much as it is darker than white: 1 for black, 0 for white, and a colour by its
//! brightness, seen through its opacity. So a wide line, a label and a filled ring draw the
//! centroid towards them. A textured polygon counts by its texture's mean.

use super::super::display::{DisplayList, Item, Layer, Prim};
use super::shadow::{Glyphs, MAX_PIXELS, MAX_SIDE, Plan, add_glyphs, fill_path, outline};
use ::egui::{Color32, ColorImage, Pos2, Rect, Vec2};
use tiny_skia::Pixmap;

/// How bright a colour is, from 0 (black) to 255 (white).
fn brightness([r, g, b]: [u8; 3]) -> u8 {
    (0.2126 * f32::from(r) + 0.7152 * f32::from(g) + 0.0722 * f32::from(b)).round() as u8
}

/// The centroid of the ink of `list` in `bounds` (which holds all it draws), in points; `None`
/// when all of it is white. Its texts are laid out at one pixel a point, and `atlas` is the font
/// atlas they are in. The picture has a pixel a point, or fewer when it would be too big.
pub(crate) fn ink_centroid(list: &DisplayList, bounds: Rect, atlas: impl FnOnce() -> ColorImage) -> Option<Pos2> {
    if !bounds.is_finite() || !bounds.is_positive() {
        return None;
    }
    let plan = Plan::over(bounds.expand(2.0), 0.0, 1.0, MAX_SIDE, MAX_PIXELS);
    let mut glyphs = Glyphs::default();
    glyphs.take(list.items.iter(), 1.0, atlas);

    let [w, h] = plan.size.map(|n| n as u32);
    let mut page = Pixmap::new(w, h)?;
    page.fill(tiny_skia::Color::WHITE);
    let under = |z: Layer| z < Layer::LowLabel;
    draw(&mut page, &plan, &glyphs, list.items.iter().filter(|i| under(i.z)));
    // The bonds on a sheet of their own, for the labels to be cut out of.
    let mut bonds = Pixmap::new(w, h)?;
    draw(&mut bonds, &plan, &glyphs, list.items.iter().filter(|i| i.z.is_cut()));
    plan.clear_cuts(&mut bonds, list);
    page.draw_pixmap(0, 0, bonds.as_ref(), &Default::default(), Default::default(), None);
    draw(&mut page, &plan, &glyphs, list.items.iter().filter(|i| !under(i.z) && !i.z.is_cut()));

    let (mut total, mut sum) = (0.0f64, [0.0f64; 2]);
    for (y, row) in page.data().chunks_exact(4 * w as usize).enumerate() {
        for (x, pixel) in row.as_chunks::<4>().0.iter().enumerate() {
            let ink = f64::from(255 - pixel[0]);
            total += ink;
            sum[0] += ink * (x as f64 + 0.5);
            sum[1] += ink * (y as f64 + 0.5);
        }
    }
    (total > 0.0).then(|| {
        let mean = sum.map(|s| (s / total) as f32 / plan.scale);
        plan.rect.min + Vec2::new(mean[0], mean[1])
    })
}

/// Draw `items` in order in greys as bright as their colours.
fn draw<'a>(pixmap: &mut Pixmap, plan: &Plan, glyphs: &Glyphs, items: impl Iterator<Item = &'a Item<'a>>) {
    for item in items {
        if let Prim::Glyphs { galley, origin } = item.prim {
            for part in &galley.parts {
                let [r, g, b, a] = part.color.to_srgba_unmultiplied();
                let (grey, opacity) = (f32::from(brightness([r, g, b])) / 255.0, f32::from(a) / 255.0);
                if opacity == 0.0 {
                    continue;
                }
                let pixels = pixmap.data_mut().as_chunks_mut::<4>().0;
                let mut ink = |k: usize, cover: f32| {
                    for (c, channel) in pixels[k].iter_mut().enumerate() {
                        let to = if c == 3 { 1.0 } else { grey };
                        let was = f32::from(*channel) / 255.0;
                        *channel = ((was + (to - was) * cover) * 255.0).round() as u8;
                    }
                };
                let at = origin + part.offset;
                add_glyphs(plan, glyphs, &part.galley, at, opacity, &mut ink);
                if let Some(dx) = part.bold_offset {
                    add_glyphs(plan, glyphs, &part.galley, at + Vec2::new(dx, 0.0), opacity, &mut ink);
                }
            }
            continue;
        }
        let Some((path, [r, g, b, mut a])) = outline(item, plan) else { continue };
        if let Prim::Textured { grain, .. } = item.prim {
            let texture = grain.texture.alpha();
            let mean = texture.iter().map(|&t| u32::from(t)).sum::<u32>() / texture.len().max(1) as u32;
            a = (u32::from(a) * mean / 255) as u8;
        }
        let grey = brightness([r, g, b]);
        fill_path(pixmap, path, Color32::from_rgba_unmultiplied(grey, grey, grey, a));
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::display::{Cap, Tag};
    use super::*;

    const BLACK: [u8; 4] = [0, 0, 0, 255];

    fn centroid<const N: usize>(prims: [(Layer, Prim<'_>); N], cuts: Vec<Rect>) -> Option<Pos2> {
        let items = prims.into_iter().map(|(z, prim)| Item { z, tag: Tag::Bond(1), prim }).collect();
        let list = DisplayList { items, cuts, shadows: Vec::new() };
        let bounds = Rect::from_min_max(Pos2::ZERO, Pos2::new(200.0, 100.0));
        ink_centroid(&list, bounds, || unreachable!("no text"))
    }

    fn line(x: f32, width: f32, rgba: [u8; 4]) -> (Layer, Prim<'static>) {
        let (a, b) = (Pos2::new(x, 20.0), Pos2::new(x, 80.0));
        (Layer::Bond, Prim::Line { a, b, width, rgba, cap: Cap::Butt })
    }

    #[track_caller]
    fn at(found: Option<Pos2>, x: f32, y: f32) {
        let p = found.expect("ink");
        assert!((p - Pos2::new(x, y)).length() < 0.1, "{p:?}, not ({x}, {y})");
    }

    #[test]
    fn each_line_weighs_by_its_width_and_darkness() {
        at(centroid([line(50.0, 4.0, BLACK), line(150.0, 4.0, BLACK)], vec![]), 100.0, 50.0);
        at(centroid([line(50.0, 12.0, BLACK), line(150.0, 4.0, BLACK)], vec![]), 75.0, 50.0);
        // Half as dark, by its grey or by its opacity.
        let third = 50.0 + 100.0 / 3.0;
        at(centroid([line(50.0, 4.0, BLACK), line(150.0, 4.0, [127, 127, 127, 255])], vec![]), third, 50.0);
        at(centroid([line(50.0, 4.0, BLACK), line(150.0, 4.0, [0, 0, 0, 128])], vec![]), third, 50.0);
        // Yellow is light, blue dark.
        let to = |rgba| centroid([line(50.0, 4.0, BLACK), line(150.0, 4.0, rgba)], vec![]).unwrap().x;
        assert!(to([255, 255, 0, 255]) < 60.0 && to([0, 0, 255, 255]) > 90.0);
        assert_eq!(centroid([line(50.0, 4.0, [255; 4])], vec![]), None);
        assert_eq!(centroid([], vec![]), None);
    }

    /// A cut takes the bonds under it away, and the ring fills not.
    #[test]
    fn cuts_take_the_bonds_away_alone() {
        let cut = vec![Rect::from_min_max(Pos2::new(140.0, 0.0), Pos2::new(160.0, 100.0))];
        at(centroid([line(50.0, 4.0, BLACK), line(150.0, 4.0, BLACK)], cut.clone()), 50.0, 50.0);
        let square = [(145.0, 40.0), (155.0, 40.0), (155.0, 60.0), (145.0, 60.0)].map(|(x, y)| Pos2::new(x, y));
        let fill = (Layer::RingFill, Prim::Polygon { points: &square, rgba: BLACK });
        at(centroid([fill], cut), 150.0, 50.0);
    }
}
