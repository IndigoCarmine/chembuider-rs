//! The canvas backend: a [`DisplayList`] painted with an egui [`Painter`], as the editor's
//! canvas, the reaction scheme and an app's thumbnails draw their structures.
//!
//! | | how |
//! |---|---|
//! | cuts | white rects, with the shadows painted again inside each ([`paint_cuts`]) |
//! | shadows | egui has no blur: layers, each a little wider and as faint ([`paint_shadows`]) |
//! | polygons | a path when convex, otherwise a mesh of the inside ([`polygon`]) |
//! | text | the galleys, from egui's font atlas |
//!
//! [`paint`] draws a whole list. A caller that draws something of its own between the layers
//! (the canvas rings each atom just before its label) calls the passes itself, in this order:
//! [`paint_shadows`], [`paint_layer`] for the ring fills and the bonds, [`paint_cuts`], then the
//! labels and the page objects ([`paint_item`]).
//!
//! What the caller marks (a hovered or selected bond) it colours through `tint`, by the item's
//! [`Tag`]: `Some` colour replaces the item's own for its lines and polygons. Text keeps its
//! spans' colours.

use super::display::{Cap, DisplayList, Item, Layer, Prim, Shadow, Tag};
use ::egui::epaint::{PathShape, PathStroke};
use ::egui::{Color32, Mesh, Painter, Pos2, Rect, Shape, Stroke, Vec2};

/// Paint all of `list`: the shadows, then its items layer by layer, the label cuts (as white
/// rects) between the bonds and the labels.
pub fn paint(painter: &Painter, list: &DisplayList, tint: impl Fn(Tag) -> Option<Color32>) {
    paint_shadows(painter, list);
    paint_layer(painter, list, Layer::RingFill, &tint);
    paint_layer(painter, list, Layer::Bond, &tint);
    paint_cuts(painter, list);
    paint_layer(painter, list, Layer::Label, &tint);
    paint_layer(painter, list, Layer::Object, &tint);
}

/// Paint the items of `list` in layer `z`, in order.
pub fn paint_layer(
    painter: &Painter,
    list: &DisplayList,
    z: Layer,
    tint: impl Fn(Tag) -> Option<Color32>,
) {
    for item in list.items.iter().filter(|i| i.z == z) {
        paint_item(painter, item, &tint);
    }
}

/// Paint one item: a polygon filled (see [`polygon`]), a line with flat ends, text from its
/// top-left corner.
pub fn paint_item(painter: &Painter, item: &Item, tint: impl Fn(Tag) -> Option<Color32>) {
    let color = |rgba: [u8; 4]| tint(item.tag).unwrap_or_else(|| color32(rgba));
    match item.prim {
        Prim::Polygon { points, rgba } => {
            painter.add(polygon(points, color(rgba)));
        }
        // egui's line segments end square at their end points.
        Prim::Line {
            a,
            b,
            width,
            cap: Cap::Butt,
            rgba,
        } => {
            painter.line_segment([a, b], Stroke::new(width, color(rgba)));
        }
        Prim::Glyphs { galley, origin } => galley.paint(painter, origin),
    }
}

/// What the labels cut away ([`DisplayList::cuts`]), as egui has no masks: a white rect over
/// each, then the shadows again inside each (clipped to it), so that a label shows over its
/// shadow as in the exported picture, where a label cuts a hole in the bonds, not in the
/// shadow. Paint it after the bonds and before the labels.
pub fn paint_cuts(painter: &Painter, list: &DisplayList) {
    for cut in &list.cuts {
        painter.rect_filled(*cut, 0.0, Color32::WHITE);
    }
    if list.shadows.is_empty() {
        return;
    }
    for cut in &list.cuts {
        paint_shadows(&painter.with_clip_rect(*cut), list);
    }
}

/// How many layers past the sharp one a blurred shadow is painted in (egui has no blur): each a
/// little wider and as faint, so the stack fades out over the blur radius. A blur under a pixel
/// is painted as one sharp layer.
const SHADOW_LAYERS: usize = 4;

/// The layers of `shadow` to paint: how far each spreads past the shape (pixels) and its colour.
fn shadow_layers(shadow: &Shadow) -> Vec<(f32, Color32)> {
    let color = color32(shadow.rgba);
    if shadow.blur < 1.0 {
        return vec![(0.0, color)];
    }
    let n = SHADOW_LAYERS + 1;
    (0..n)
        .map(|k| {
            let spread = shadow.blur * k as f32 / SHADOW_LAYERS as f32;
            (spread, color.gamma_multiply(1.0 / n as f32))
        })
        .collect()
}

/// The drop shadows of `list`, under everything else: what casts each ([`DisplayList::casting`])
/// moved by its offset, in its colour, blurred by layering. What is
/// transparent casts none, and a translucent thing a fainter one. Each item casts its own, so
/// where two overlap the shadow is darker (an SVG shadow is one shape). A shadow wholly outside
/// the painter's clip rect is skipped.
pub fn paint_shadows(painter: &Painter, list: &DisplayList) {
    for shadow in &list.shadows {
        if !shadow_extent(list, shadow).intersects(painter.clip_rect()) {
            continue;
        }
        let d = shadow.offset;
        for (spread, color) in shadow_layers(shadow) {
            for item in list.casting(shadow) {
                paint_cast(painter, item, d, spread, color);
            }
        }
    }
}

/// One layer of the shadow `item` casts: moved by `d`, grown by `spread`, in `color` scaled by
/// the item's own opacity.
fn paint_cast(painter: &Painter, item: &Item, d: Vec2, spread: f32, color: Color32) {
    let opacity = |a: u8| a as f32 / 255.0;
    match item.prim {
        Prim::Polygon { points, rgba } => {
            let color = color.gamma_multiply(opacity(rgba[3]));
            if color.a() == 0 {
                return;
            }
            let moved: Vec<Pos2> = points.iter().map(|p| *p + d).collect();
            let stroke = if spread > 0.0 {
                PathStroke::new(2.0 * spread, color)
            } else {
                PathStroke::NONE
            };
            if is_convex(points) {
                painter.add(PathShape {
                    points: moved,
                    closed: true,
                    fill: color,
                    stroke,
                });
            } else {
                painter.add(fill_mesh(&moved, color));
                if spread > 0.0 {
                    painter.add(PathShape {
                        points: moved,
                        closed: true,
                        fill: Color32::TRANSPARENT,
                        stroke,
                    });
                }
            }
        }
        Prim::Line {
            a, b, width, rgba, ..
        } => {
            let color = color.gamma_multiply(opacity(rgba[3]));
            if color.a() == 0 {
                return;
            }
            painter.line_segment([a + d, b + d], Stroke::new(width + 2.0 * spread, color));
        }
        Prim::Glyphs { galley, origin } => {
            // A layer of a blurred glyph: copies spread around the offset point.
            let around: &[Vec2] = if spread > 0.0 {
                &[
                    Vec2::new(1.0, 1.0),
                    Vec2::new(1.0, -1.0),
                    Vec2::new(-1.0, 1.0),
                    Vec2::new(-1.0, -1.0),
                ]
            } else {
                &[Vec2::ZERO]
            };
            // The text's own opacity: its colour's (a label is drawn in one).
            let alpha = galley.parts.iter().map(|p| p.color.a()).max().unwrap_or(0);
            let color = color.gamma_multiply(opacity(alpha) / around.len() as f32);
            if color.a() == 0 {
                return;
            }
            for v in around {
                galley.paint_in(painter, origin + d + *v * spread * 0.5, color);
            }
        }
    }
}

/// The rect `shadow` covers: what casts it, moved by its offset and grown by three standard
/// deviations of its blur. [`Rect::NOTHING`] when it is cast by nothing.
pub fn shadow_extent(list: &DisplayList, shadow: &Shadow) -> Rect {
    let mut r = Rect::NOTHING;
    for item in list.casting(shadow) {
        match item.prim {
            Prim::Polygon { points, .. } => points.iter().for_each(|p| r.extend_with(*p)),
            Prim::Line { a, b, width, .. } => {
                r = r.union(Rect::from_two_pos(a, b).expand(width * 0.5));
            }
            Prim::Glyphs { galley, origin } => {
                r = r.union(Rect::from_min_size(origin, galley.size()));
            }
        }
    }
    if r.min.x > r.max.x {
        return Rect::NOTHING;
    }
    r.translate(shadow.offset).expand(1.5 * shadow.blur)
}

/// The rect every shadow of `list` covers ([`shadow_extent`]), `None` when it casts none.
pub fn shadow_bounds(list: &DisplayList) -> Option<Rect> {
    list.shadows
        .iter()
        .map(|s| shadow_extent(list, s))
        .filter(|r| r.min.x <= r.max.x)
        .reduce(|a, b| a.union(b))
}

/// Straight RGBA as egui's (premultiplied) colour.
pub fn color32([r, g, b, a]: [u8; 4]) -> Color32 {
    Color32::from_rgba_unmultiplied(r, g, b, a)
}

/// The polygon `points` filled with `color`, without an outline. egui fills a path as a fan,
/// which is right for a convex polygon only: a concave one (a macrocycle's ring fill bent
/// round, a U) is meshed instead ([`fill_mesh`]), its edges without egui's anti-aliasing.
pub fn polygon(points: &[Pos2], color: Color32) -> Shape {
    if is_convex(points) {
        Shape::convex_polygon(points.to_vec(), color, Stroke::NONE)
    } else {
        fill_mesh(points, color).into()
    }
}

/// Whether the closed polygon `points` is convex: it turns the same way at every corner, once
/// round. Corners where it runs straight on (or doubles back on a repeated point) count for
/// neither way.
pub fn is_convex(points: &[Pos2]) -> bool {
    let n = points.len();
    if n < 4 {
        return true;
    }
    let mut sign = 0.0_f32;
    let mut turned = 0.0_f32;
    for i in 0..n {
        let (a, b, c) = (points[i], points[(i + 1) % n], points[(i + 2) % n]);
        let (u, v) = (b - a, c - b);
        let cross = u.x * v.y - u.y * v.x;
        // Relative to the edges, so that a straight run's rounding is not a turn.
        if cross.abs() <= 1e-5 * u.length() * v.length() {
            continue;
        }
        if sign == 0.0 {
            sign = cross.signum();
        } else if cross.signum() != sign {
            return false;
        }
        turned += cross.atan2(u.dot(v));
    }
    // Turning the same way more than once round is a star, not a convex polygon.
    turned.abs() < std::f32::consts::TAU + 1e-3
}

/// The inside of the closed polygon `points` by the even-odd rule, as a mesh of trapezoids. Any
/// polygon is taken, concave or crossing itself; one with no area (a straight drag) gives none.
///
/// The plane is cut into horizontal slabs at every vertex and every crossing of two edges, so
/// that within a slab no edges cross; the edges spanning a slab, taken left to right in pairs,
/// then bound the inside.
pub fn fill_mesh(points: &[Pos2], color: Color32) -> Mesh {
    let mut mesh = Mesh::default();
    let n = points.len();
    if n < 3 {
        return mesh;
    }
    // Each edge from its upper end to its lower; horizontal edges bound no slab.
    let mut edges: Vec<(Pos2, Pos2)> = (0..n)
        .map(|i| (points[i], points[(i + 1) % n]))
        .filter(|(a, b)| a.y != b.y && a.is_finite() && b.is_finite())
        .map(|(a, b)| if a.y < b.y { (a, b) } else { (b, a) })
        .collect();
    edges.sort_by(|e, f| e.0.y.total_cmp(&f.0.y));
    let x_at = |(a, b): (Pos2, Pos2), y: f32| a.x + (y - a.y) * (b.x - a.x) / (b.y - a.y);

    let mut cuts: Vec<f32> = edges.iter().flat_map(|e| [e.0.y, e.1.y]).collect();
    for (i, &e) in edges.iter().enumerate() {
        // Sorted by top, so the edges that can meet this one are the next few.
        for &f in edges[i + 1..].iter().take_while(|f| f.0.y < e.1.y) {
            if let Some(y) = crossing_y(e, f) {
                cuts.push(y);
            }
        }
    }
    cuts.sort_by(f32::total_cmp);
    cuts.dedup();

    let mut active: Vec<(Pos2, Pos2)> = Vec::new();
    let mut next = 0;
    for slab in cuts.windows(2) {
        let (y0, y1) = (slab[0], slab[1]);
        active.retain(|e| e.1.y > y0);
        while next < edges.len() && edges[next].0.y <= y0 {
            if edges[next].1.y > y0 {
                active.push(edges[next]);
            }
            next += 1;
        }
        let ym = 0.5 * (y0 + y1);
        active.sort_by(|&e, &f| x_at(e, ym).total_cmp(&x_at(f, ym)));
        for &[l, r] in active.as_chunks::<2>().0 {
            let i = mesh.vertices.len() as u32;
            for (x, y) in [
                (x_at(l, y0), y0),
                (x_at(r, y0), y0),
                (x_at(r, y1), y1),
                (x_at(l, y1), y1),
            ] {
                mesh.colored_vertex(Pos2::new(x, y), color);
            }
            mesh.add_triangle(i, i + 1, i + 2);
            mesh.add_triangle(i, i + 2, i + 3);
        }
    }
    mesh
}

/// The height at which edges `e` and `f` (each top end first) cross, strictly between their
/// ends, if they do.
fn crossing_y(e: (Pos2, Pos2), f: (Pos2, Pos2)) -> Option<f32> {
    let (r, s) = (e.1 - e.0, f.1 - f.0);
    let denom = r.x * s.y - r.y * s.x;
    if denom == 0.0 {
        return None;
    }
    let d = f.0 - e.0;
    let t = (d.x * s.y - d.y * s.x) / denom;
    let u = (d.x * r.y - d.y * r.x) / denom;
    (0.0 < t && t < 1.0 && 0.0 < u && u < 1.0).then_some(e.0.y + t * r.y)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ::egui::pos2;

    /// A U: two arms joined at the bottom, the notch between them open at the top.
    fn u_shape() -> Vec<Pos2> {
        vec![
            pos2(0.0, 0.0),
            pos2(10.0, 0.0),
            pos2(10.0, 20.0),
            pos2(20.0, 20.0),
            pos2(20.0, 0.0),
            pos2(30.0, 0.0),
            pos2(30.0, 30.0),
            pos2(0.0, 30.0),
        ]
    }

    /// Whether `p` is inside one of the mesh's triangles.
    fn covers(mesh: &Mesh, p: Pos2) -> bool {
        mesh.indices.as_chunks::<3>().0.iter().any(|t| {
            let [a, b, c] = [0, 1, 2].map(|k| mesh.vertices[t[k] as usize].pos);
            let side = |u: Pos2, v: Pos2| (v - u).x * (p - u).y - (v - u).y * (p - u).x;
            let (s1, s2, s3) = (side(a, b), side(b, c), side(c, a));
            (s1 >= 0.0 && s2 >= 0.0 && s3 >= 0.0) || (s1 <= 0.0 && s2 <= 0.0 && s3 <= 0.0)
        })
    }

    #[test]
    fn convex_polygons_stay_paths_and_concave_ones_are_meshed() {
        let hexagon: Vec<Pos2> = (0..6)
            .map(|k| {
                let a = k as f32 * std::f32::consts::FRAC_PI_3;
                pos2(50.0 + 30.0 * a.cos(), 50.0 + 30.0 * a.sin())
            })
            .collect();
        assert!(is_convex(&hexagon));
        let mut backwards = hexagon.clone();
        backwards.reverse();
        assert!(is_convex(&backwards), "either way round");
        // Three atoms in a row on one side: still convex.
        let mut straight = hexagon.clone();
        straight.insert(1, hexagon[0].lerp(hexagon[1], 0.5));
        assert!(is_convex(&straight));
        assert!(is_convex(&hexagon[..3]), "a triangle");

        let color = Color32::from_rgba_unmultiplied(0, 120, 200, 160);
        let Shape::Path(path) = polygon(&hexagon, color) else {
            panic!("a convex ring is filled as a path")
        };
        assert_eq!(path.points, hexagon);
        assert!(path.closed && path.fill == color && path.stroke == PathStroke::NONE);

        assert!(!is_convex(&u_shape()));
        // A pentagram turns one way at every point, but twice round.
        let star: Vec<Pos2> = (0..5)
            .map(|k| {
                let a = k as f32 * 2.0 * std::f32::consts::TAU / 5.0;
                pos2(a.cos(), a.sin())
            })
            .collect();
        assert!(!is_convex(&star));
        let Shape::Mesh(mesh) = polygon(&u_shape(), color) else {
            panic!("a concave ring is meshed")
        };
        assert!(mesh.vertices.iter().all(|v| v.color == color));
    }

    /// The mesh of a concave polygon covers its inside, the notch left open: a fan from the
    /// first point (egui's path fill) would cover the hull.
    #[test]
    fn a_concave_fill_leaves_its_notch_open() {
        let mesh = fill_mesh(&u_shape(), Color32::RED);
        for inside in [
            pos2(5.0, 5.0),
            pos2(25.0, 5.0),
            pos2(15.0, 25.0),
            pos2(5.0, 28.0),
        ] {
            assert!(covers(&mesh, inside), "{inside:?} is inside the U");
        }
        for notch in [
            pos2(15.0, 1.0),
            pos2(15.0, 10.0),
            pos2(11.0, 19.0),
            pos2(19.0, 19.0),
        ] {
            assert!(!covers(&mesh, notch), "{notch:?} is in the notch");
        }
    }
}
