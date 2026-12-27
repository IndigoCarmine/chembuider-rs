//! The canvas backend: a [`DisplayList`] painted with an egui [`Painter`], as the editor's
//! canvas, the reaction scheme and an app's thumbnails draw their structures.
//!
//! | | how |
//! |---|---|
//! | cuts | white rects, with the shadows, the shapes behind and the ring fills painted again inside each ([`paint_cuts`]) |
//! | shadows | a texture of the blurred alpha, as the export blurs it ([`paint_shadows`], `shadow`) |
//! | polygons | a path when convex, otherwise a mesh of the inside ([`polygon`]) |
//! | textured polygons | a mesh with the texture, repeating, each vertex at the page's place on it ([`textured`]) |
//! | text | the galleys, from egui's font atlas |
//!
//! [`paint`] draws a whole list. A caller that draws something of its own between the layers
//! (the canvas rings each atom just before its label) calls the passes itself, in this order:
//! [`paint_shadows`], [`paint_layer`] for the shapes behind, the ring fills and the bonds, [`paint_cuts`], then the
//! labels, the shapes over them and the page objects ([`paint_item`]).
//!
//! What the caller marks (a hovered or selected bond) it colours through `tint`, by the item's
//! [`Tag`]: `Some` colour replaces the item's own for its lines and polygons. Text keeps its
//! spans' colours.

pub(crate) mod ink;
pub(crate) mod shadow;

use super::display::{Cap, DisplayList, Item, Layer, Prim, Shadow, Tag};
use super::texture::{Grain, Texture};
use ::egui::{
    Color32, ColorImage, Context, Id, Mesh, Painter, Pos2, Rect, Shape, Stroke, TextureFilter, TextureHandle,
    TextureId, TextureOptions, TextureWrapMode, Vec2,
};

/// Paint all of `list`: the shadows, then its items layer by layer, the label cuts (as white
/// rects) between the bonds and the labels.
pub fn paint(painter: &Painter, list: &DisplayList, tint: impl Fn(Tag) -> Option<Color32>) {
    paint_shadows(painter, list);
    paint_layer(painter, list, Layer::Shape, &tint);
    paint_layer(painter, list, Layer::RingFill, &tint);
    paint_layer(painter, list, Layer::LowLabel, &tint);
    paint_layer(painter, list, Layer::Bond, &tint);
    paint_cuts(painter, list);
    paint_layer(painter, list, Layer::Label, &tint);
    paint_layer(painter, list, Layer::ShapeOver, &tint);
    paint_layer(painter, list, Layer::Object, &tint);
}

/// Paint the items of `list` in layer `z`, in order.
pub fn paint_layer(painter: &Painter, list: &DisplayList, z: Layer, tint: impl Fn(Tag) -> Option<Color32>) {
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
        Prim::Line { a, b, width, cap: Cap::Butt, rgba } => {
            painter.line_segment([a, b], Stroke::new(width, color(rgba)));
        }
        Prim::Glyphs { galley, origin } => galley.paint(painter, origin),
        Prim::Textured { points, rgba, grain } => {
            painter.add(textured(painter.ctx(), points, color(rgba), grain));
        }
    }
}

/// The polygon `points` filled with `color` seen through `grain`'s texture: a mesh of its
/// inside (a fan when convex, else [`fill_mesh`]) whose vertices are at their places on the
/// texture. It has no anti-aliased edge (the texture's own edge is rough anyway).
pub fn textured(ctx: &Context, points: &[Pos2], color: Color32, grain: Grain) -> Mesh {
    let mut mesh = if is_convex(points) {
        let mut fan = Mesh::default();
        for &p in points {
            fan.colored_vertex(p, color);
        }
        for i in 1..points.len().saturating_sub(1) as u32 {
            fan.add_triangle(0, i, i + 1);
        }
        fan
    } else {
        fill_mesh(points, color)
    };
    for v in &mut mesh.vertices {
        let [u, w] = grain.uv.at(v.pos);
        v.uv = Pos2::new(u, w);
    }
    mesh.texture_id = texture_id(ctx, grain.texture);
    mesh
}

/// The canvas's texture of `texture` (white, its alpha the texture's), uploaded the first time
/// and kept: repeating unless it is a stamp, mipmapped so a grain does not shimmer when the
/// drawing is zoomed out.
fn texture_id(ctx: &Context, texture: Texture) -> TextureId {
    let key = Id::unique(("chembuilder_texture", texture.name()));
    if let Some(handle) = ctx.data(|d| d.get_temp::<TextureHandle>(key)) {
        return handle.id();
    }
    let size = super::texture::SIZE;
    let rgba: Vec<u8> = texture.alpha().iter().flat_map(|&a| [255, 255, 255, a]).collect();
    let image = ColorImage::from_rgba_unmultiplied([size, size], &rgba);
    let options = TextureOptions {
        magnification: TextureFilter::Linear,
        minification: TextureFilter::Linear,
        wrap_mode: if texture.repeats() { TextureWrapMode::Repeat } else { TextureWrapMode::ClampToEdge },
        mipmap_mode: Some(TextureFilter::Linear),
    };
    let handle = ctx.load_texture(format!("chembuilder {}", texture.name()), image, options);
    let id = handle.id();
    ctx.data_mut(|d| d.insert_temp(key, handle));
    id
}

/// What the labels cut away ([`DisplayList::cuts`]), as egui has no masks: a white rect over
/// each, then the shadows, the shapes behind and the ring fills again inside each (clipped to
/// it), so that a label shows over them as in the exported picture, where a label cuts a hole
/// in the bonds only. Paint it after the bonds and before the labels.
pub fn paint_cuts(painter: &Painter, list: &DisplayList) {
    for cut in &list.cuts {
        painter.rect_filled(*cut, 0.0, Color32::WHITE);
    }
    paint_cut_shadows(painter, list);
    // What lies under the labels and is not cut: the shapes behind and the ring fills.
    let under: Vec<(&Item, Rect)> = list
        .items
        .iter()
        .filter(|i| i.z == Layer::Shape || (i.z.is_structure() && !i.z.is_cut()))
        .map(|i| (i, item_bounds(i)))
        .collect();
    for cut in &list.cuts {
        let clipped = painter.with_clip_rect(*cut);
        for (item, _) in under.iter().filter(|(_, b)| b.intersects(*cut)) {
            paint_item(&clipped, item, |_| None);
        }
    }
}

/// The rect `item` covers (a galley's from its corner, its laid-out size).
fn item_bounds(item: &Item) -> Rect {
    match item.prim {
        Prim::Polygon { points, .. } | Prim::Textured { points, .. } => Rect::from_points(points),
        Prim::Line { a, b, width, .. } => Rect::from_two_pos(a, b).expand(0.5 * width),
        Prim::Glyphs { galley, origin } => Rect::from_min_size(origin, galley.size()),
    }
}

/// The shadows again inside each label cut (clipped to it), over its white rect.
fn paint_cut_shadows(painter: &Painter, list: &DisplayList) {
    if list.shadows.is_empty() || list.cuts.is_empty() {
        return;
    }
    // The textures the shadows were painted with (cached: nothing is drawn again).
    let shadows: Vec<(&Shadow, TextureId, Rect)> = list
        .shadows
        .iter()
        .filter(|s| s.rgba[3] > 0)
        .filter_map(|s| {
            let (id, rect) = shadow::texture(painter, list, s)?;
            Some((s, id, rect.translate(s.offset)))
        })
        .collect();
    for cut in &list.cuts {
        let clipped = painter.with_clip_rect(*cut);
        for (s, id, rect) in &shadows {
            if rect.intersects(clipped.clip_rect()) {
                paint_shadow_texture(&clipped, s, *id, *rect);
            }
        }
    }
}

/// The drop shadows of `list`, under everything else, as the exported pictures draw them
/// (see `shadow`). A shadow wholly outside the painter's clip rect is skipped.
pub fn paint_shadows(painter: &Painter, list: &DisplayList) {
    for s in &list.shadows {
        if s.rgba[3] == 0 || !shadow_extent(list, s).intersects(painter.clip_rect()) {
            continue;
        }
        if let Some((id, rect)) = shadow::texture(painter, list, s) {
            paint_shadow_texture(painter, s, id, rect.translate(s.offset));
        }
    }
}

/// The texture `id` of shadow `s` over `rect`, tinted with its colour (the texture is white).
fn paint_shadow_texture(painter: &Painter, s: &Shadow, id: TextureId, rect: Rect) {
    let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
    painter.image(id, rect, uv, color32(s.rgba));
}

/// The rect `shadow` covers: what casts it, moved by its offset and grown by three standard
/// deviations of its blur. [`Rect::NOTHING`] when it is cast by nothing.
pub fn shadow_extent(list: &DisplayList, shadow: &Shadow) -> Rect {
    let r = shadow::casting_extent(list, shadow);
    if r.min.x > r.max.x {
        return Rect::NOTHING;
    }
    r.translate(shadow.offset).expand(1.5 * shadow.blur)
}

/// The rect every shadow of `list` covers ([`shadow_extent`]), `None` when it casts none.
pub fn shadow_bounds(list: &DisplayList) -> Option<Rect> {
    list.shadows.iter().map(|s| shadow_extent(list, s)).filter(|r| r.min.x <= r.max.x).reduce(|a, b| a.union(b))
}

/// Straight RGBA as egui's (premultiplied) colour.
pub fn color32([r, g, b, a]: [u8; 4]) -> Color32 {
    Color32::from_rgba_unmultiplied(r, g, b, a)
}

/// The polygon `points` filled with `color`, without an outline. egui fills a path as a fan,
/// which is right for a convex polygon only: a concave one (a macrocycle's ring fill bent
/// round, a U) is meshed instead ([`fill_mesh`]). A mesh has no anti-aliased edge, so an opaque
/// one gets a hairline of its colour round it, which has (on a translucent one it would show).
pub fn polygon(points: &[Pos2], color: Color32) -> Shape {
    let Some(edge) = blunted(points) else { return fill_mesh(points, color).into() };
    if is_convex(points) {
        Shape::convex_polygon(edge, color, Stroke::NONE)
    } else {
        let mesh = fill_mesh(points, color).into();
        if color.is_opaque() { Shape::Vec(vec![mesh, Shape::closed_line(edge, Stroke::new(0.5, color))]) } else { mesh }
    }
}

/// Whether egui's edge smoothing would move a corner of the closed path `points` far out: it goes
/// along the mitre, which has no limit, so a needle's tip (an orbital's lobe, a dash a hair wide)
/// shoots across the page. Far is over sixteen times the edge's own width, an angle under 7
/// degrees; arrowheads and wedges keep their points.
fn has_needle(points: &[Pos2]) -> bool {
    let n = points.len();
    let Some(&last) = points.last() else { return false };
    // As egui goes round: a repeated point keeps the way in.
    let mut u = (points[0] - last).normalized();
    (0..n).any(|i| {
        let mut v = (points[(i + 1) % n] - points[i]).normalized();
        if u == Vec2::ZERO {
            u = v;
        } else if v == Vec2::ZERO {
            v = u;
        }
        is_needle(std::mem::replace(&mut u, v), v)
    })
}

/// Whether the corner between the unit ways in and out `u` and `v` is that sharp.
fn is_needle(u: Vec2, v: Vec2) -> bool {
    // The mitre's length is one over that of the mean of the two edges' normals.
    ((u + v) * 0.5).length_sq() < 1.0 / 256.0
}

/// `points` for a path with a smoothed edge: every needle-sharp corner ([`has_needle`]) cut
/// square, a tenth of a point wide. `None` for one so thin that cutting does not help.
fn blunted(points: &[Pos2]) -> Option<Vec<Pos2>> {
    const HALF: f32 = 0.05;
    if !has_needle(points) {
        return Some(points.to_vec());
    }
    let near = |a: &mut Pos2, b: &mut Pos2| a.distance(*b) < HALF;
    let mut corners = points.to_vec();
    corners.dedup_by(near);
    while corners.len() > 1 && corners[0].distance(corners[corners.len() - 1]) < HALF {
        corners.pop();
    }
    let n = corners.len();
    let mut out = Vec::with_capacity(n + 2);
    for i in 0..n {
        let tip = corners[i];
        let (u, v) = ((tip - corners[(i + n - 1) % n]).normalized(), (corners[(i + 1) % n] - tip).normalized());
        if !is_needle(u, v) {
            out.push(tip);
            continue;
        }
        let aside = (u - v).normalized().rot90() * HALF;
        // The side the way in is on comes first.
        let aside = if (v - u * u.dot(v)).dot(aside) < 0.0 { aside } else { -aside };
        out.extend([tip + aside, tip - aside]);
    }
    (n >= 3 && !has_needle(&out)).then_some(out)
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
            for (x, y) in [(x_at(l, y0), y0), (x_at(r, y0), y0), (x_at(r, y1), y1), (x_at(l, y1), y1)] {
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
    use ::egui::epaint::PathStroke;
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

    /// A textured polygon is a mesh with the texture, each vertex at its page place on it, the
    /// texture uploaded once and kept for every polygon of it.
    #[test]
    fn a_textured_polygon_is_a_mesh_with_its_page_place_on_the_texture() {
        use crate::render::texture::{Grain, Texture, UvMap};
        let ctx = Context::default();
        let grain = Grain { texture: Texture::Tooth, uv: UvMap::grain(pos2(3.0, 4.0), ::egui::Vec2::X, 20.0) };
        let colour = Color32::from_rgb(200, 10, 10);
        for points in [vec![pos2(0.0, 0.0), pos2(40.0, 0.0), pos2(40.0, 10.0), pos2(0.0, 10.0)], u_shape()] {
            let mesh = textured(&ctx, &points, colour, grain);
            assert_ne!(mesh.texture_id, TextureId::default(), "not the font atlas");
            assert!(!mesh.indices.is_empty());
            for v in &mesh.vertices {
                let [u, w] = grain.uv.at(v.pos);
                assert_eq!(v.uv, Pos2::new(u, w));
                assert_eq!(v.color, colour);
            }
            assert!(
                covers(&mesh, points.iter().fold(Pos2::ZERO, |c, p| c + p.to_vec2() / points.len() as f32))
                    || points.len() > 4
            );
        }
        let again = textured(&ctx, &u_shape(), colour, grain);
        assert_eq!(again.texture_id, textured(&ctx, &u_shape(), colour, grain).texture_id, "uploaded once");
        let other = Grain { texture: Texture::Paper, ..grain };
        assert_ne!(textured(&ctx, &u_shape(), colour, other).texture_id, again.texture_id);
        let mut out = ctx.run_ui(::egui::RawInput::default(), |_| {});
        out.textures_delta.clear();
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
        let Shape::Path(path) = polygon(&hexagon, color) else { panic!("a convex ring is filled as a path") };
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
        let Shape::Mesh(mesh) = polygon(&u_shape(), color) else { panic!("a concave ring is meshed") };
        assert!(mesh.vertices.iter().all(|v| v.color == color));
    }

    /// egui's edge smoothing moves a sharp corner far out: whatever is filled stays by its shape.
    #[test]
    fn needle_corners_do_not_shoot_out() {
        let needle = |half: f32| vec![pos2(50.0, 50.0), pos2(80.0, 50.0 - half), pos2(80.0, 50.0 + half)];
        let dart =
            |half: f32| vec![pos2(50.0, 50.0), pos2(80.0, 50.0 - half), pos2(75.0, 50.0), pos2(80.0, 50.0 + half)];
        let there_and_back = vec![pos2(50.0, 50.0), pos2(80.0, 50.0), pos2(50.0, 50.0), pos2(50.0, 50.0)];
        let mut shapes = vec![there_and_back];
        // Slivers of every kind, as cutting a dashed line up leaves: a few points about a line.
        let mut seed = 1_u32;
        let mut random = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as f32 / (1 << 24) as f32
        };
        for k in 0..3000 {
            let (long, thin) = ([0.02, 0.3, 4.0][k % 3], [1e-4, 0.01, 0.06, 0.4][k / 3 % 4]);
            let count = 3 + k / 12 % 5;
            shapes.push((0..count).map(|_| pos2(500.0 + long * random(), 300.0 + thin * random())).collect());
        }
        for half in [3.0, 0.3, 0.03, 0.001] {
            for mut shape in [needle(half), dart(half)] {
                shapes.push(shape.clone());
                shape.reverse();
                shapes.push(shape);
            }
        }
        let ctx = Context::default();
        let mut out = ctx.run_ui(::egui::RawInput::default(), |_| {});
        out.textures_delta.clear();
        for points in shapes {
            let shape = ::egui::epaint::ClippedShape {
                clip_rect: Rect::EVERYTHING,
                shape: polygon(&points, Color32::RED),
                transform_after_tessellation: Default::default(),
            };
            for clipped in ctx.tessellate(vec![shape], 1.0) {
                let ::egui::epaint::Primitive::Mesh(mesh) = clipped.primitive else { continue };
                // Sixteen times the point egui draws a hairline out to on each side.
                let reach = Rect::from_points(&points).expand(16.1);
                for v in &mesh.vertices {
                    assert!(reach.contains(v.pos), "{points:?} reaches {:?}", v.pos);
                }
            }
        }
        // A square's corners stay as they are.
        let square = [pos2(0.0, 0.0), pos2(9.0, 0.0), pos2(9.0, 9.0), pos2(0.0, 9.0)];
        assert_eq!(blunted(&square).as_deref(), Some(&square[..]));
    }

    /// The mesh of a concave polygon covers its inside, the notch left open: a fan from the
    /// first point (egui's path fill) would cover the hull.
    #[test]
    fn a_concave_fill_leaves_its_notch_open() {
        let mesh = fill_mesh(&u_shape(), Color32::RED);
        for inside in [pos2(5.0, 5.0), pos2(25.0, 5.0), pos2(15.0, 25.0), pos2(5.0, 28.0)] {
            assert!(covers(&mesh, inside), "{inside:?} is inside the U");
        }
        for notch in [pos2(15.0, 1.0), pos2(15.0, 10.0), pos2(11.0, 19.0), pos2(19.0, 19.0)] {
            assert!(!covers(&mesh, notch), "{notch:?} is in the notch");
        }
    }
}
