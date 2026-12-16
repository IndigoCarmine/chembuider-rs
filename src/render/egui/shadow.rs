//! The canvas's drop shadows drawn as the exported pictures draw them (the SVG's
//! `feGaussianBlur` on the source alpha): the alpha of everything that casts a shadow, as one
//! shape (where two of its items overlap it is no darker), blurred, then painted moved by the
//! shadow's offset and in its colour.
//!
//! | step | how |
//! |---|---|
//! | polygons, lines | tiny-skia, anti-aliased: the polygons by the non-zero rule, the lines with butt ends |
//! | label cuts | cleared out of the ring fills and bonds, as the SVG's mask cuts them |
//! | glyphs | the coverage egui paints them with: each glyph's quad from the galley's mesh, sampled from the font atlas ([`Glyphs`]) |
//! | blur | a Gaussian, by its kernel (three standard deviations each side), along the rows and then the columns |
//! | colour | the texture is white in the blurred alpha; the shadow's colour tints it when painted |
//!
//! The mask is drawn at the painter's pixels per point, coarser when the blur is wide (no finer
//! than two pixels a standard deviation: the blur would take the finer detail away) or the
//! texture would be too big (it is scaled up when painted).
//!
//! The textures are kept in the context ([`Cache`]), by a hash of what each is drawn from,
//! taken relative to the mask's own corner ([`Plan::key`]): panning paints the same texture
//! elsewhere, and only a change of the shape, the zoom or the blur draws it again (dragging an
//! atom does, every frame; see [`texture`]). A texture no pass painted is let go.

use super::super::display::{DisplayList, Prim, Shadow};
use ::egui::{
    Color32, ColorImage, Context, Id, Painter, Pos2, Rect, TextureHandle, TextureId,
    TextureOptions, Vec2,
};
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Arc, Mutex};

/// The largest standard deviation, in mask pixels, at which the mask is drawn at full
/// resolution: a wider blur is drawn into a coarser mask, scaled up when painted.
const SIGMA_FULL_RES: f32 = 2.0;

/// The most pixels a mask may have along a side, and in all.
const MAX_SIDE: usize = 2048;
const MAX_PIXELS: usize = 1 << 20;

/// The most pixels a mask drawn while the shape changes pass after pass (an atom dragged) may
/// have: a quarter of [`MAX_PIXELS`], so that drawing it stays within a few milliseconds.
const MAX_PIXELS_BUSY: usize = 1 << 18;

/// The most textures kept: past it, the least recently painted go (but none painted in the
/// pass drawing a new one).
const MAX_TEXTURES: usize = 64;

/// The most glyph bitmaps kept ([`Glyphs`]): past it, they are all taken again.
const MAX_GLYPHS: usize = 4096;

/// Where a shadow's mask is drawn and how finely: what [`rasterize`] draws and [`Plan::key`]
/// names.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Plan {
    /// What the mask covers, in points, before the shadow's offset: what casts the shadow, grown
    /// by three standard deviations of the blur and a little more.
    pub rect: Rect,
    /// Mask pixels per point.
    pub scale: f32,
    /// The mask's width and height in pixels.
    pub size: [usize; 2],
    /// The blur's standard deviation, in mask pixels.
    pub sigma: f32,
}

impl Plan {
    /// The plan for `shadow` of `list` at `pixels_per_point`, the mask no bigger than `max_side`
    /// a side and `max_pixels` in all; `None` when nothing casts it.
    pub fn new(
        list: &DisplayList,
        shadow: &Shadow,
        pixels_per_point: f32,
        max_side: usize,
        max_pixels: usize,
    ) -> Option<Self> {
        let cast = casting_extent(list, shadow);
        if cast.min.x > cast.max.x || cast.min.y > cast.max.y || !cast.is_finite() {
            return None;
        }
        let ppp = pixels_per_point.max(1e-3);
        let sigma_pt = (0.5 * shadow.blur).max(0.0);
        // Two pixels more than the blur reaches, for the anti-aliased edges and the glyphs'
        // overhang past their line boxes.
        let rect = cast.expand(3.0 * sigma_pt + 2.0 / ppp);
        let max_side = max_side.clamp(16, MAX_SIDE) as f32;
        let mut k = (sigma_pt * ppp / SIGMA_FULL_RES).max(1.0);
        let side = rect.width().max(rect.height()) * ppp / k;
        if side > max_side {
            k *= side / max_side;
        }
        let pixels = rect.area() * ppp * ppp / (k * k);
        let max_pixels = max_pixels.clamp(256, MAX_PIXELS) as f32;
        if pixels > max_pixels {
            k *= (pixels / max_pixels).sqrt();
        }
        let size_at = |k: f32| {
            let scale = ppp / k;
            [
                ((rect.width() * scale).ceil() as usize).clamp(1, max_side as usize),
                ((rect.height() * scale).ceil() as usize).clamp(1, max_side as usize),
            ]
        };
        // Rounded up to whole pixels, a little coarser still if that went over.
        while size_at(k)[0] * size_at(k)[1] > max_pixels as usize {
            k *= 1.01;
        }
        let scale = ppp / k;
        Some(Self {
            rect,
            scale,
            size: size_at(k),
            sigma: sigma_pt * scale,
        })
    }

    /// Where the texture goes, in points, before the shadow's offset: the mask's whole pixels.
    pub fn painted_rect(&self) -> Rect {
        Rect::from_min_size(
            self.rect.min,
            Vec2::new(self.size[0] as f32, self.size[1] as f32) / self.scale,
        )
    }

    /// A mask point (in mask pixels) of the point `p` (in points).
    fn mask_point(&self, p: Pos2) -> Pos2 {
        ((p - self.rect.min) * self.scale).to_pos2()
    }

    /// A hash of everything the mask of `shadow` is drawn from: the items casting it and the
    /// label cuts over the mask, taken relative to the mask's corner (to an eighth of a pixel),
    /// the mask's size and scale and the blur. Where the mask is is not in it, so a texture is
    /// the same wherever the structure is panned to; neither are the offset and the colour, as
    /// the texture is painted moved and tinted.
    pub fn key(&self, list: &DisplayList, shadow: &Shadow) -> u64 {
        let mut h = DefaultHasher::new();
        let q = |v: f32| (v * self.scale * 8.0).round() as i64;
        let qp = |p: Pos2| (q(p.x - self.rect.min.x), q(p.y - self.rect.min.y));
        (self.size, self.scale.to_bits(), self.sigma.to_bits()).hash(&mut h);
        for item in list.casting(shadow) {
            (item.z.is_cut()).hash(&mut h);
            match item.prim {
                Prim::Polygon { points, rgba } => {
                    (0u8, rgba[3], points.len()).hash(&mut h);
                    points.iter().for_each(|p| qp(*p).hash(&mut h));
                }
                Prim::Line {
                    a, b, width, rgba, ..
                } => {
                    (1u8, rgba[3], qp(a), qp(b), q(width)).hash(&mut h);
                }
                Prim::Glyphs { galley, origin } => {
                    (2u8, qp(origin), galley.parts.len()).hash(&mut h);
                    for part in &galley.parts {
                        part.galley.job.hash(&mut h);
                        (
                            q(part.offset.x),
                            q(part.offset.y),
                            part.bold_offset.map(q),
                            part.color.a(),
                        )
                            .hash(&mut h);
                    }
                }
            }
        }
        for cut in list.cuts.iter().filter(|c| c.intersects(self.rect)) {
            (3u8, qp(cut.min), qp(cut.max)).hash(&mut h);
        }
        h.finish()
    }
}

/// What casts `shadow`, before its offset and blur: the bounds of its items (a label's by its
/// laid-out box).
pub(crate) fn casting_extent(list: &DisplayList, shadow: &Shadow) -> Rect {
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
    r
}

/// The blurred alpha (0–255) of what casts `shadow`, drawn as `plan` says, row by row: what the
/// SVG's `feGaussianBlur` on `SourceAlpha` gives, before it is moved and coloured. The ring
/// fills and bonds are cut under the labels (as the SVG's mask cuts them), the labels are not.
pub(crate) fn rasterize(
    list: &DisplayList,
    shadow: &Shadow,
    plan: &Plan,
    glyphs: &Glyphs,
) -> Vec<u8> {
    let [w, h] = plan.size;
    let mut alpha = cast_alpha(list, shadow, plan);
    for item in list.casting(shadow) {
        if let Prim::Glyphs { galley, origin } = item.prim {
            for part in &galley.parts {
                let a = part.color.a() as f32 / 255.0;
                if a == 0.0 {
                    continue;
                }
                let at = origin + part.offset;
                add_glyphs(&mut alpha, plan, glyphs, &part.galley, at, a);
                if let Some(dx) = part.bold_offset {
                    add_glyphs(
                        &mut alpha,
                        plan,
                        glyphs,
                        &part.galley,
                        at + Vec2::new(dx, 0.0),
                        a,
                    );
                }
            }
        }
    }
    blur(&mut alpha, w, h, plan.sigma);
    alpha
        .iter()
        .map(|a| (a.clamp(0.0, 1.0) * 255.0).round() as u8)
        .collect()
}

/// The alpha (0–1) of the ring fills and bonds casting `shadow`, drawn with tiny-skia and cut
/// under the labels. A line is the rectangle its butt-ended stroke covers. Everything opaque
/// is filled as one path, every part turning the same way (so the non-zero rule fills where
/// they overlap): opaque, they cover the same either way, and one fill costs much less than
/// many. Each translucent thing is filled on its own, over what is there.
fn cast_alpha(list: &DisplayList, shadow: &Shadow, plan: &Plan) -> Vec<f32> {
    let [w, h] = plan.size;
    let Some(mut pixmap) = tiny_skia::Pixmap::new(w as u32, h as u32) else {
        return vec![0.0; w * h];
    };
    let paint_of = |a: u8, blend_mode| {
        let mut paint = tiny_skia::Paint {
            anti_alias: true,
            blend_mode,
            ..Default::default()
        };
        paint.set_color_rgba8(0, 0, 0, a);
        paint
    };
    let fill = |pixmap: &mut tiny_skia::Pixmap, pb: tiny_skia::PathBuilder, a: u8| {
        if let Some(path) = pb.finish() {
            pixmap.fill_path(
                &path,
                &paint_of(a, tiny_skia::BlendMode::SourceOver),
                tiny_skia::FillRule::Winding,
                tiny_skia::Transform::identity(),
                None,
            );
        }
    };
    let mut opaque = tiny_skia::PathBuilder::new();
    let mut corners: Vec<Pos2> = Vec::new();
    for item in list.casting(shadow).filter(|i| i.z.is_cut()) {
        corners.clear();
        let alpha = match item.prim {
            Prim::Polygon { points, rgba } => {
                corners.extend(points.iter().map(|p| plan.mask_point(*p)));
                rgba[3]
            }
            Prim::Line {
                a, b, width, rgba, ..
            } => {
                let (a, b) = (plan.mask_point(a), plan.mask_point(b));
                let side = (b - a).normalized().rot90() * (0.5 * width * plan.scale);
                corners.extend([a + side, b + side, b - side, a - side]);
                rgba[3]
            }
            Prim::Glyphs { .. } => continue,
        };
        if alpha == 0 || corners.len() < 3 || !corners.iter().all(|p| p.is_finite()) {
            continue;
        }
        // Counter-clockwise on the screen (y down: a positive shoelace sum).
        let turn: f32 = (0..corners.len())
            .map(|i| {
                let (p, q) = (corners[i], corners[(i + 1) % corners.len()]);
                p.x * q.y - q.x * p.y
            })
            .sum();
        if turn == 0.0 {
            continue;
        }
        if turn < 0.0 {
            corners.reverse();
        }
        let mut single = tiny_skia::PathBuilder::new();
        let pb = if alpha == 255 {
            &mut opaque
        } else {
            &mut single
        };
        pb.move_to(corners[0].x, corners[0].y);
        corners[1..].iter().for_each(|p| pb.line_to(p.x, p.y));
        pb.close();
        if alpha < 255 {
            fill(&mut pixmap, single, alpha);
        }
    }
    fill(&mut pixmap, opaque, 255);
    let clear = paint_of(255, tiny_skia::BlendMode::Clear);
    for cut in list.cuts.iter().filter(|c| c.intersects(plan.rect)) {
        let (a, b) = (plan.mask_point(cut.min), plan.mask_point(cut.max));
        if let Some(r) = tiny_skia::Rect::from_ltrb(a.x, a.y, b.x, b.y) {
            pixmap.fill_rect(r, &clear, tiny_skia::Transform::identity(), None);
        }
    }
    pixmap
        .data()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| p[3] as f32 / 255.0)
        .collect()
}

/// Add the glyphs of `galley`, its top-left corner at `at` (points), with opacity `opacity`, to
/// the mask `alpha` (as one more layer: `a + g - a·g`). Each glyph is the quad egui paints it
/// with (sheared when italic), filled with its bitmap from the font atlas: sampled bilinearly
/// where a mask pixel is no bigger than a texel, otherwise averaged over a few samples a pixel
/// each way (a box filter; the blur takes what finer detail it misses).
fn add_glyphs(
    alpha: &mut [f32],
    plan: &Plan,
    glyphs: &Glyphs,
    galley: &::egui::Galley,
    at: Pos2,
    opacity: f32,
) {
    let [w, h] = plan.size;
    // Atlas texels per mask pixel, each way.
    let texels = glyphs.pixels_per_point / plan.scale;
    let n = texels.ceil().clamp(1.0, 3.0) as usize;
    let inv = 1.0 / (n * n) as f32;
    for row in &galley.rows {
        let mesh = &row.visuals.mesh;
        let base = at + row.pos.to_vec2();
        for glyph in &row.glyphs {
            if glyph.uv_rect.is_nothing() {
                continue;
            }
            let Some(bitmap) = glyphs.get(&GlyphKey::new(glyph, glyphs.pixels_per_point)) else {
                continue;
            };
            let first = glyph.first_vertex as usize;
            let Some(v) = mesh.vertices.get(first..first + 4) else {
                continue;
            };
            // Top-left (the bitmap's first texel), top-right and bottom-left corners.
            let q0 = plan.mask_point(base + v[0].pos.to_vec2());
            let e1 = plan.mask_point(base + v[1].pos.to_vec2()) - q0;
            let e2 = plan.mask_point(base + v[2].pos.to_vec2()) - q0;
            let det = e1.x * e2.y - e1.y * e2.x;
            if det.abs() < 1e-6 {
                continue;
            }
            // (s, t), where a mask point is across and down the quad (0–1), changes by these a
            // pixel right and a pixel down.
            let (ds_dx, ds_dy) = (e2.y / det, -e2.x / det);
            let (dt_dx, dt_dy) = (-e1.y / det, e1.x / det);
            let corners = [q0, q0 + e1, q0 + e2, q0 + e1 + e2];
            let lo = corners
                .iter()
                .fold(Pos2::new(f32::MAX, f32::MAX), |m, c| m.min(*c));
            let hi = corners
                .iter()
                .fold(Pos2::new(f32::MIN, f32::MIN), |m, c| m.max(*c));
            let (x0, x1) = (
                lo.x.floor().max(0.0) as usize,
                (hi.x.ceil().max(0.0) as usize).min(w),
            );
            let (y0, y1) = (
                lo.y.floor().max(0.0) as usize,
                (hi.y.ceil().max(0.0) as usize).min(h),
            );
            let step = 1.0 / n as f32;
            for y in y0..y1 {
                for x in x0..x1 {
                    let mut sum = 0.0;
                    for sy in 0..n {
                        let py = y as f32 + (sy as f32 + 0.5) * step - q0.y;
                        let px = x as f32 + 0.5 * step - q0.x;
                        let mut s = px * ds_dx + py * ds_dy;
                        let mut t = px * dt_dx + py * dt_dy;
                        for _ in 0..n {
                            if (0.0..1.0).contains(&s) && (0.0..1.0).contains(&t) {
                                sum += if n == 1 {
                                    bitmap.sample(s, t)
                                } else {
                                    bitmap.nearest(s, t)
                                };
                            }
                            s += ds_dx * step;
                            t += dt_dx * step;
                        }
                    }
                    let g = sum * inv * opacity;
                    if g > 0.0 {
                        let a = &mut alpha[y * w + x];
                        *a += g - *a * g;
                    }
                }
            }
        }
    }
}

/// Blur `alpha` (`w`×`h`, row by row) by a Gaussian of standard deviation `sigma` pixels: its
/// kernel, cut off at three standard deviations, along the rows and then down the columns.
/// Outside the mask is transparent. A blur under 0.05 px does nothing (as in resvg). The masks
/// are drawn coarse enough that `sigma` is at most [`SIGMA_FULL_RES`]: thirteen taps.
pub(crate) fn blur(alpha: &mut [f32], w: usize, h: usize, sigma: f32) {
    if sigma.is_nan() || sigma < 0.05 || w == 0 || h == 0 || alpha.len() != w * h {
        return;
    }
    let r = (3.0 * sigma).ceil() as usize;
    let mut weights: Vec<f32> = (0..=2 * r)
        .map(|i| {
            let x = i as f32 - r as f32;
            (-x * x / (2.0 * sigma * sigma)).exp()
        })
        .collect();
    let total: f32 = weights.iter().sum();
    weights.iter_mut().for_each(|v| *v /= total);
    let mut tmp = vec![0.0; w * h];
    convolve_rows(alpha, &mut tmp, w, &weights);
    convolve_columns(&tmp, alpha, w, h, &weights);
}

/// Each row of `src` (`w` wide) convolved with `weights` (odd, centred) into `dst`.
fn convolve_rows(src: &[f32], dst: &mut [f32], w: usize, weights: &[f32]) {
    let r = weights.len() / 2;
    for (s, d) in src.chunks_exact(w).zip(dst.chunks_exact_mut(w)) {
        for (i, out) in d.iter_mut().enumerate() {
            let lo = i.saturating_sub(r);
            let hi = (i + r + 1).min(w);
            *out = s[lo..hi]
                .iter()
                .zip(&weights[lo + r - i..])
                .map(|(v, k)| v * k)
                .sum();
        }
    }
}

/// Each column of `src` (`w`×`h`) convolved with `weights` (odd, centred) into `dst`, a row at a
/// time.
fn convolve_columns(src: &[f32], dst: &mut [f32], w: usize, h: usize, weights: &[f32]) {
    let r = weights.len() / 2;
    for y in 0..h {
        let d = &mut dst[y * w..(y + 1) * w];
        d.fill(0.0);
        for (j, k) in weights.iter().enumerate() {
            let Some(sy) = (y + j).checked_sub(r).filter(|sy| *sy < h) else {
                continue;
            };
            for (o, v) in d.iter_mut().zip(&src[sy * w..(sy + 1) * w]) {
                *o += v * k;
            }
        }
    }
}

// ─── Glyph coverage from egui's font atlas ───────────────────────────────────

/// A glyph as egui placed it in its font atlas: its character, where its bitmap is (texels),
/// the size and offset it is drawn at (points), and the pixels per point it was rasterized at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct GlyphKey {
    chr: char,
    uv: [u16; 4],
    size: [u32; 4],
    ppp: u32,
}

impl GlyphKey {
    fn new(glyph: &::egui::epaint::text::Glyph, ppp: f32) -> Self {
        let uv = &glyph.uv_rect;
        Self {
            chr: glyph.chr,
            uv: [uv.min[0], uv.min[1], uv.max[0], uv.max[1]],
            size: [
                uv.size.x.to_bits(),
                uv.size.y.to_bits(),
                uv.offset.x.to_bits(),
                uv.offset.y.to_bits(),
            ],
            ppp: ppp.to_bits(),
        }
    }
}

/// A glyph's bitmap: its coverage (0–1), copied out of the font atlas.
pub(crate) struct GlyphBitmap {
    w: usize,
    h: usize,
    alpha: Vec<f32>,
}

impl GlyphBitmap {
    /// The coverage of the texel at `(s, t)` (0–1 across and down the bitmap).
    fn nearest(&self, s: f32, t: f32) -> f32 {
        let x = ((s * self.w as f32) as usize).min(self.w - 1);
        let y = ((t * self.h as f32) as usize).min(self.h - 1);
        self.alpha[y * self.w + x]
    }

    /// The coverage at `(s, t)` (0–1 across and down the bitmap), interpolated between the
    /// texel centres, transparent past the edges.
    fn sample(&self, s: f32, t: f32) -> f32 {
        let x = s * self.w as f32 - 0.5;
        let y = t * self.h as f32 - 0.5;
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = (x - x0, y - y0);
        let at = |xi: f32, yi: f32| {
            if xi < 0.0 || yi < 0.0 || xi >= self.w as f32 || yi >= self.h as f32 {
                0.0
            } else {
                self.alpha[yi as usize * self.w + xi as usize]
            }
        };
        let top = at(x0, y0) * (1.0 - fx) + at(x0 + 1.0, y0) * fx;
        let bottom = at(x0, y0 + 1.0) * (1.0 - fx) + at(x0 + 1.0, y0 + 1.0) * fx;
        top * (1.0 - fy) + bottom * fy
    }
}

/// The bitmaps of the glyphs the shadows have needed, copied out of egui's font atlas: the
/// coverage egui paints the labels with, whatever their font (named, CJK, a symbol), at the
/// pixels per point they were laid out at. egui lends the atlas only as a copy, which is big,
/// so it is copied only when a glyph not seen before is needed (a label typed), and only that
/// glyph's texels are kept.
#[derive(Default)]
pub(crate) struct Glyphs {
    map: HashMap<GlyphKey, GlyphBitmap>,
    /// The pixels per point of the glyphs wanted now (the painter's).
    pixels_per_point: f32,
}

impl Glyphs {
    fn get(&self, key: &GlyphKey) -> Option<&GlyphBitmap> {
        self.map.get(key)
    }

    /// Have the bitmap of every glyph casting `shadow`, laid out at `pixels_per_point`, copying
    /// the atlas from `ctx` if one is missing.
    pub fn fetch(
        &mut self,
        ctx: &Context,
        list: &DisplayList,
        shadow: &Shadow,
        pixels_per_point: f32,
    ) {
        self.pixels_per_point = pixels_per_point;
        let mut missing = Vec::new();
        for item in list.casting(shadow) {
            let Prim::Glyphs { galley, .. } = item.prim else {
                continue;
            };
            for part in &galley.parts {
                for row in &part.galley.rows {
                    for g in row.glyphs.iter().filter(|g| !g.uv_rect.is_nothing()) {
                        let key = GlyphKey::new(g, pixels_per_point);
                        if !self.map.contains_key(&key) {
                            missing.push(key);
                        }
                    }
                }
            }
        }
        if missing.is_empty() {
            return;
        }
        if self.map.len() + missing.len() > MAX_GLYPHS {
            self.map.clear();
        }
        let atlas = ctx.fonts(|f| f.image());
        for key in missing {
            let [x0, y0, x1, y1] = key.uv.map(usize::from);
            if x1 > atlas.size[0] || y1 > atlas.size[1] || x1 <= x0 || y1 <= y0 {
                continue;
            }
            let (w, h) = (x1 - x0, y1 - y0);
            let mut alpha = Vec::with_capacity(w * h);
            for y in y0..y1 {
                alpha.extend(
                    atlas.pixels[y * atlas.size[0] + x0..y * atlas.size[0] + x1]
                        .iter()
                        .map(|c| c.a() as f32 / 255.0),
                );
            }
            self.map.insert(key, GlyphBitmap { w, h, alpha });
        }
    }
}

// ─── The textures, kept in the context ───────────────────────────────────────

/// A shadow's texture and when it was last painted.
struct Entry {
    texture: TextureHandle,
    used: u64,
}

/// The shadows' textures by [`Plan::key`], and the glyphs they were drawn with, kept in the
/// context's temporary data.
#[derive(Default)]
pub(crate) struct Cache {
    textures: HashMap<u64, Entry>,
    glyphs: Glyphs,
    /// The last two passes textures were drawn in, the latest first.
    drawn: [Option<u64>; 2],
}

fn cache(ctx: &Context) -> Arc<Mutex<Cache>> {
    ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<Arc<Mutex<Cache>>>(Id::unique("chembuilder_shadow_textures"))
            .clone()
    })
}

/// The texture of `shadow` (white in its blurred alpha) and where it goes (points, before the
/// offset), from the context's cache or drawn now ([`rasterize`]): drawn again whenever its
/// [`Plan::key`] changes. Dragging an atom changes it every frame: about 2 ms (optimized build)
/// for a fifty-atom structure with the default shadow at any zoom (the mask is coarser the wider
/// the blur), more for a sharp one, whose mask is as fine as the screen. So while textures are drawn pass after
/// pass, a missing one is drawn with at most [`MAX_PIXELS_BUSY`] pixels, and once the shape
/// settles a pass later at full size (a repaint is asked for). Textures no pass painted in the
/// last two are let go. `None` when nothing casts it.
pub(crate) fn texture(
    painter: &Painter,
    list: &DisplayList,
    shadow: &Shadow,
) -> Option<(TextureId, Rect)> {
    let ctx = painter.ctx();
    let ppp = painter.pixels_per_point();
    let max_side = ctx.input(|i| i.max_texture_side);
    let full = Plan::new(list, shadow, ppp, max_side, MAX_PIXELS)?;
    let key = full.key(list, shadow);
    let now = ctx.cumulative_pass_nr();
    let cache = cache(ctx);
    let mut cache = cache.lock().unwrap_or_else(|e| e.into_inner());
    cache.textures.retain(|_, e| e.used + 1 >= now);
    let found = |cache: &mut Cache, key: u64| {
        let entry = cache.textures.get_mut(&key)?;
        entry.used = now;
        Some(entry.texture.id())
    };
    if let Some(id) = found(&mut cache, key) {
        return Some((id, full.painted_rect()));
    }
    // Whether textures were drawn in the pass before this one.
    let busy = cache.drawn.iter().flatten().any(|pass| pass + 1 == now);
    let (plan, key) = match Plan::new(list, shadow, ppp, max_side, MAX_PIXELS_BUSY) {
        Some(coarse) if busy && coarse != full => {
            ctx.request_repaint();
            let coarse_key = coarse.key(list, shadow);
            if let Some(id) = found(&mut cache, coarse_key) {
                return Some((id, coarse.painted_rect()));
            }
            (coarse, coarse_key)
        }
        _ => (full, key),
    };
    cache.glyphs.fetch(ctx, list, shadow, ppp);
    let alpha = rasterize(list, shadow, &plan, &cache.glyphs);
    let pixels = alpha.into_iter().map(Color32::from_white_alpha).collect();
    let image = ColorImage::new(plan.size, pixels);
    let texture = ctx.load_texture("chembuilder shadow", image, TextureOptions::LINEAR);
    let id = texture.id();
    if cache.textures.len() >= MAX_TEXTURES
        && let Some(oldest) = cache
            .textures
            .iter()
            .filter(|(_, e)| e.used < now)
            .min_by_key(|(_, e)| e.used)
            .map(|(k, _)| *k)
    {
        cache.textures.remove(&oldest);
    }
    cache.textures.insert(key, Entry { texture, used: now });
    if cache.drawn[0] != Some(now) {
        cache.drawn = [Some(now), cache.drawn[0]];
    }
    Some((id, plan.painted_rect()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::display::{BLACK, Cap, Item, Layer, Tag};
    use ::egui::{pos2, vec2};

    /// A shadow of `items` (indices into the list), sharp, in black.
    fn sharp(items: Vec<usize>) -> Shadow {
        Shadow {
            offset: vec2(1.0, 1.0),
            blur: 0.0,
            rgba: BLACK,
            items,
        }
    }

    /// The mask of `shadow` at one pixel a point, and its plan.
    fn mask(list: &DisplayList, shadow: &Shadow) -> (Plan, Vec<u8>) {
        let plan = Plan::new(list, shadow, 1.0, MAX_SIDE, MAX_PIXELS).unwrap();
        let alpha = rasterize(list, shadow, &plan, &Glyphs::default());
        (plan, alpha)
    }

    /// The mask's alpha at the point `p` (points).
    fn at(plan: &Plan, alpha: &[u8], p: Pos2) -> u8 {
        let m = plan.mask_point(p);
        alpha[m.y as usize * plan.size[0] + m.x as usize]
    }

    fn polygon<'a>(z: Layer, points: &'a [Pos2], a: u8) -> Item<'a> {
        Item {
            z,
            tag: Tag::None,
            prim: Prim::Polygon {
                points,
                rgba: [200, 10, 10, a],
            },
        }
    }

    fn square(x: f32, y: f32) -> [Pos2; 4] {
        [
            pos2(x, y),
            pos2(x + 20.0, y),
            pos2(x + 20.0, y + 20.0),
            pos2(x, y + 20.0),
        ]
    }

    /// The shadow is of the alpha of everything casting it, as one picture (the SVG's
    /// `SourceAlpha`): two opaque things overlapping cast no darker a shadow than one, a
    /// translucent thing a fainter one, two translucent ones over each other a darker one, as
    /// they look; what is transparent casts none. The colour of what casts it does not matter.
    #[test]
    fn the_shadow_is_of_the_alpha_of_what_casts_it_as_one_picture() {
        let (a, b, c, d) = (
            square(0.0, 0.0),
            square(10.0, 0.0),
            square(0.0, 40.0),
            square(10.0, 40.0),
        );
        let e = square(60.0, 0.0);
        let list = DisplayList {
            items: vec![
                polygon(Layer::Bond, &a, 255),
                polygon(Layer::Bond, &b, 255),
                polygon(Layer::RingFill, &c, 128),
                polygon(Layer::RingFill, &d, 128),
                polygon(Layer::RingFill, &e, 0),
            ],
            cuts: Vec::new(),
            shadows: vec![sharp(vec![0, 1, 2, 3, 4])],
        };
        let (plan, alpha) = mask(&list, &list.shadows[0]);
        assert_eq!(at(&plan, &alpha, pos2(5.0, 10.0)), 255);
        assert_eq!(
            at(&plan, &alpha, pos2(15.0, 10.0)),
            255,
            "the overlap is no darker"
        );
        assert_eq!(at(&plan, &alpha, pos2(5.0, 50.0)), 128);
        let both = at(&plan, &alpha, pos2(15.0, 50.0));
        assert!(
            (190..=193).contains(&both),
            "a + a - a·a over each other: {both}"
        );
        assert_eq!(at(&plan, &alpha, pos2(70.0, 10.0)), 0, "transparent");
        assert_eq!(at(&plan, &alpha, pos2(45.0, 10.0)), 0, "nothing there");
    }

    /// The labels' cuts take the ring fills and bonds out of the shadow (as the SVG's mask), not
    /// what the labels themselves cast; a line casts the rectangle its butt-ended stroke covers.
    #[test]
    fn the_cuts_take_the_bonds_out_of_the_shadow() {
        let list = DisplayList {
            items: vec![Item {
                z: Layer::Bond,
                tag: Tag::Bond(1),
                prim: Prim::Line {
                    a: pos2(0.0, 10.0),
                    b: pos2(40.0, 10.0),
                    width: 4.0,
                    cap: Cap::Butt,
                    rgba: BLACK,
                },
            }],
            cuts: vec![Rect::from_min_max(pos2(30.0, 0.0), pos2(50.0, 20.0))],
            shadows: vec![sharp(vec![0])],
        };
        let (plan, alpha) = mask(&list, &list.shadows[0]);
        assert_eq!(at(&plan, &alpha, pos2(10.0, 10.0)), 255);
        assert_eq!(
            at(&plan, &alpha, pos2(10.0, 11.5)),
            255,
            "half the width each side"
        );
        assert_eq!(at(&plan, &alpha, pos2(10.0, 12.5)), 0);
        assert_eq!(at(&plan, &alpha, pos2(-0.5, 10.0)), 0, "a butt end");
        assert_eq!(
            at(&plan, &alpha, pos2(35.0, 10.0)),
            0,
            "cut under the label"
        );
    }

    /// The blur is a Gaussian: a point spreads with its standard deviation (half the shadow's
    /// blur radius, in mask pixels), round, its weight kept.
    #[test]
    fn the_blur_is_a_gaussian() {
        for sigma in [0.6f32, 1.0, 1.5, 2.0, 3.5] {
            let n = 121;
            let mut a = vec![0.0; n * n];
            a[60 * n + 60] = 1.0;
            blur(&mut a, n, n, sigma);
            let total: f32 = a.iter().sum();
            assert!(
                (total - 1.0).abs() < 1e-3,
                "σ {sigma}: the weight is kept ({total})"
            );
            let var: f32 = (0..n * n)
                .map(|i| a[i] * ((i % n) as f32 - 60.0).powi(2))
                .sum();
            assert!(
                (var.sqrt() / sigma - 1.0).abs() < 0.05,
                "σ {sigma}: spread {}",
                var.sqrt()
            );
            let peak = a[60 * n + 60];
            let gauss = 1.0 / (std::f32::consts::TAU * sigma * sigma);
            assert!(
                (peak / gauss - 1.0).abs() < 0.06,
                "σ {sigma}: peak {peak} against {gauss}"
            );
            // Round: as high two standard deviations along a row as down a column, and as
            // across a diagonal at the same distance, to a per cent of the peak.
            let r = (2.0 * sigma).round() as usize;
            let (row, column) = (a[60 * n + 60 + r], a[(60 + r) * n + 60]);
            assert!((row - column).abs() <= 1e-6, "σ {sigma}: {row} {column}");
            let d = (r as f32 / std::f32::consts::SQRT_2).round() as usize;
            let want = gauss * (-((2 * d * d) as f32) / (2.0 * sigma * sigma)).exp();
            assert!(
                (a[(60 + d) * n + 60 + d] - want).abs() <= 0.01 * peak + 0.06 * want,
                "σ {sigma}: diagonal"
            );
        }
        let mut a = vec![0.5; 9];
        blur(&mut a, 3, 3, 0.01);
        assert_eq!(a, vec![0.5; 9], "too small a blur does nothing");
    }

    /// A structure's shadow is kept when it is panned (its key is relative to the mask), and drawn
    /// again when its shape, the zoom or the blur changes.
    #[test]
    fn the_key_ignores_panning_but_not_the_shape() {
        let mut mol = crate::reaction::demo::phenol();
        mol.atoms
            .iter_mut()
            .for_each(|a| a.shadow = Some(crate::molecule::Shadow::default()));
        let style = crate::config::StyleConfig::default();
        let mut fonts = crate::widget::fonts::standalone_fonts();
        let mut view = fonts.with_pixels_per_point(1.0);
        let mut key = |mol: &crate::molecule::Molecule, offset: Vec2, zoom: f32| {
            let xf = crate::widget::scene::RenderTransform {
                coord_scale: crate::widget::SCALE_FACTOR * zoom,
                offset,
                visual_scale: zoom,
            };
            let scene = crate::widget::scene::MoleculeScene::build_structures(
                mol,
                &style,
                xf,
                |job| view.layout_job(job),
                true,
            );
            let list = DisplayList::from_scene(&scene, &crate::render::RenderOpts::default());
            let plan = Plan::new(&list, &list.shadows[0], 1.0, MAX_SIDE, MAX_PIXELS).unwrap();
            (plan.key(&list, &list.shadows[0]), plan.size)
        };
        let here = key(&mol, vec2(300.0, 200.0), 1.0);
        assert_eq!(
            key(&mol, vec2(337.0, 188.0), 1.0),
            here,
            "panned by whole pixels"
        );
        assert_eq!(
            key(&mol, vec2(-1200.25, 3000.5), 1.0),
            here,
            "panned far, by a fraction of a pixel"
        );
        assert_ne!(key(&mol, vec2(300.0, 200.0), 1.25).0, here.0, "zoomed");
        let mut moved = mol.clone();
        moved.atoms[2].pos[0] += 0.05;
        assert_ne!(
            key(&moved, vec2(300.0, 200.0), 1.0).0,
            here.0,
            "an atom dragged"
        );
        let mut blurred = mol.clone();
        blurred.atoms.iter_mut().for_each(|a| {
            a.shadow = Some(crate::molecule::Shadow {
                blur: 0.3,
                ..Default::default()
            })
        });
        assert_ne!(
            key(&blurred, vec2(300.0, 200.0), 1.0).0,
            here.0,
            "blurred more"
        );
        let mut coloured = mol.clone();
        coloured.atoms.iter_mut().for_each(|a| {
            a.shadow = Some(crate::molecule::Shadow {
                color: [200, 0, 0, 40],
                offset: [0.4, 0.0],
                ..Default::default()
            })
        });
        assert_eq!(
            key(&coloured, vec2(300.0, 200.0), 1.0),
            here,
            "the colour and offset are painted, not drawn"
        );
    }

    /// However far the canvas is zoomed in, a mask is no bigger than [`MAX_SIDE`] a side and
    /// [`MAX_PIXELS`] in all: it is drawn coarser and scaled up, covering the same rect. A wide
    /// blur is drawn coarser too, a few pixels a standard deviation.
    #[test]
    fn a_huge_shadow_is_drawn_coarser_not_bigger() {
        let big = [
            pos2(0.0, 0.0),
            pos2(20_000.0, 0.0),
            pos2(20_000.0, 9_000.0),
            pos2(0.0, 9_000.0),
        ];
        let list = DisplayList {
            items: vec![polygon(Layer::RingFill, &big, 255)],
            cuts: Vec::new(),
            shadows: vec![sharp(vec![0])],
        };
        for ppp in [1.0, 2.0] {
            let plan = Plan::new(&list, &list.shadows[0], ppp, 16_384, MAX_PIXELS).unwrap();
            assert!(
                plan.size[0] <= MAX_SIDE
                    && plan.size[1] <= MAX_SIDE
                    && plan.size[0] * plan.size[1] <= MAX_PIXELS,
                "{:?}",
                plan.size
            );
            assert!(
                plan.painted_rect()
                    .contains_rect(Rect::from_min_max(big[0], big[2]))
            );
            let small = Plan::new(&list, &list.shadows[0], ppp, 512, MAX_PIXELS).unwrap();
            assert!(
                small.size[0] <= 512,
                "no bigger than the renderer takes: {:?}",
                small.size
            );
            let busy = Plan::new(&list, &list.shadows[0], ppp, 16_384, MAX_PIXELS_BUSY).unwrap();
            assert!(busy.size[0] * busy.size[1] <= MAX_PIXELS_BUSY);
        }
        let dot = square(0.0, 0.0);
        let wide = DisplayList {
            items: vec![polygon(Layer::RingFill, &dot, 255)],
            cuts: Vec::new(),
            shadows: vec![Shadow {
                blur: 40.0,
                ..sharp(vec![0])
            }],
        };
        let plan = Plan::new(&wide, &wide.shadows[0], 1.0, MAX_SIDE, MAX_PIXELS).unwrap();
        assert!((plan.sigma - SIGMA_FULL_RES).abs() < 1e-3, "{plan:?}");
        assert!(
            plan.rect
                .contains_rect(Rect::from_min_max(dot[0], dot[2]).expand(60.0)),
            "three standard deviations round"
        );
    }

    /// The canvas: a shadowed structure paints one texture under it, kept from frame to frame
    /// while it is panned (no upload, the same texture moved), and drawn again when an atom
    /// moves.
    #[test]
    fn the_canvas_keeps_the_texture_while_panning() {
        let mut editor = crate::widget::ChemStructEditor::default();
        editor.molecule = crate::reaction::demo::phenol();
        editor
            .molecule
            .atoms
            .iter_mut()
            .for_each(|a| a.shadow = Some(crate::molecule::Shadow::default()));
        let ctx = Context::default();
        let frame = |editor: &mut crate::widget::ChemStructEditor| {
            let raw = ::egui::RawInput {
                screen_rect: Some(crate::testkit::CANVAS),
                ..Default::default()
            };
            let (out, images) = crate::testkit::run_ui_with_images(&ctx, raw, |ui| {
                editor.ui(ui);
            });
            let shadows: Vec<(TextureId, Rect)> = out
                .shapes
                .iter()
                .filter_map(|c| match &c.shape {
                    ::egui::Shape::Mesh(m) if m.texture_id != TextureId::default() => {
                        Some((m.texture_id, m.calc_bounds()))
                    }
                    _ => None,
                })
                .collect();
            (shadows, images)
        };
        let (first, uploaded) = frame(&mut editor);
        assert!(
            !first.is_empty() && uploaded.contains_key(&first[0].0),
            "drawn and uploaded"
        );
        // The shadow alone (the label cuts paint it again, clipped, with the same texture).
        assert!(
            first
                .iter()
                .all(|(id, r)| *id == first[0].0 && *r == first[0].1)
        );
        let size = uploaded[&first[0].0].size;
        let image = &uploaded[&first[0].0];
        assert!(
            image
                .pixels
                .iter()
                .all(|p| p.r() == p.a() && p.g() == p.a() && p.b() == p.a()),
            "white: the tint colours it"
        );
        assert!(
            image.pixels.iter().any(|p| p.a() > 128) && image.pixels.iter().any(|p| p.a() == 0)
        );
        // The default blur is 2.5 px a standard deviation: drawn at 2 px (0.8 pixel a point).
        assert_eq!(
            size,
            [
                (first[0].1.width() * 0.8).round() as usize,
                (first[0].1.height() * 0.8).round() as usize
            ]
        );

        editor.pan += vec2(40.0, -15.0);
        let (panned, uploaded) = frame(&mut editor);
        assert!(uploaded.is_empty(), "nothing drawn again");
        assert_eq!(panned[0].0, first[0].0);
        assert!((panned[0].1.min - (first[0].1.min + vec2(40.0, -15.0))).length() < 1e-3);

        editor.molecule.atoms[0].pos[1] += 0.2;
        let (moved, uploaded) = frame(&mut editor);
        assert!(
            uploaded.contains_key(&moved[0].0) && moved[0].0 != first[0].0,
            "drawn again"
        );
    }

    /// The point of the canvas's real blur: its shadow is the exported picture's. The shadow of a
    /// ring-filled structure with labels, on the canvas at zoom 1, against the PNG export's (its
    /// shadow filter alone, rasterized by resvg as the PNG is), pixel for pixel in the export's
    /// frame: as much shadow (summed alpha, ±15%), as dark at its darkest (±15%), in the same
    /// place (its centroid within half a pixel), and close everywhere.
    #[cfg(windows)]
    #[test]
    fn the_canvas_shadow_is_the_png_exports() {
        use crate::render::svg::{
            MARGIN_PX, SvgFont, egui_font, push_label_mask_svg, push_shadows_svg, svg_open,
        };
        let shadows = [
            crate::molecule::Shadow::default(),
            crate::molecule::Shadow {
                color: [20, 30, 40, 160],
                offset: [0.15, 0.2],
                blur: 0.2,
            },
            crate::molecule::Shadow {
                color: [0, 0, 0, 200],
                offset: [0.1, 0.1],
                blur: 0.06,
            },
            crate::molecule::Shadow {
                color: [0, 0, 0, 200],
                offset: [0.1, 0.1],
                blur: 0.0,
            },
        ];
        for shadow in shadows {
            let mut mol = crate::reaction::demo::phenol();
            let ring: Vec<u32> = mol.atoms[..6].iter().map(|a| a.id).collect();
            let p = mol.atoms[0].pos;
            let n = mol.add_atom("N".into(), [p[0] - 1.3, p[1] + 0.75], 0);
            mol.add_bond(ring[0], n, crate::molecule::BondOrder::Single);
            mol.set_ring_fill(ring, [0, 120, 200, 160]);
            mol.atoms.iter_mut().for_each(|a| a.shadow = Some(shadow));
            let style = crate::config::StyleConfig::default();

            // The export's shadow, alone.
            let (scene, bounds) = crate::molecule::svg::layout_scene(&mol, &style).unwrap();
            let list = DisplayList::from_scene(&scene, &crate::render::RenderOpts::default());
            let mut svg = svg_open(bounds);
            let masked = push_label_mask_svg(&mut svg, &list, bounds);
            push_shadows_svg(&mut svg, &list, bounds, masked, SvgFont::EguiBundled);
            svg.push_str("</g></svg>");
            let opt = resvg::usvg::Options {
                fontdb: egui_font().0,
                ..Default::default()
            };
            let tree = resvg::usvg::Tree::from_str(&svg, &opt).unwrap();
            let (w, h) = (
                tree.size().width().ceil() as usize,
                tree.size().height().ceil() as usize,
            );
            let mut pixmap = resvg::tiny_skia::Pixmap::new(w as u32, h as u32).unwrap();
            resvg::render(
                &tree,
                resvg::tiny_skia::Transform::identity(),
                &mut pixmap.as_mut(),
            );
            let export: Vec<f32> = pixmap
                .pixels()
                .iter()
                .map(|p| p.alpha() as f32 / 255.0)
                .collect();

            // The canvas's, in the same frame: its texture, placed by a label.
            let mut editor = crate::widget::ChemStructEditor::default();
            editor.molecule = mol.clone();
            let ctx = Context::default();
            let raw = ::egui::RawInput {
                screen_rect: Some(crate::testkit::CANVAS),
                ..Default::default()
            };
            let (out, images) = crate::testkit::run_ui_with_images(&ctx, raw, |ui| {
                editor.ui(ui);
            });
            let (id, rect, tint) = out
                .shapes
                .iter()
                .find_map(|c| match &c.shape {
                    ::egui::Shape::Mesh(m) if m.texture_id != TextureId::default() => {
                        Some((m.texture_id, m.calc_bounds(), m.vertices[0].color))
                    }
                    _ => None,
                })
                .expect("the shadow's texture");
            let texture = &images[&id];
            let o = mol.atoms.iter().find(|a| a.element == "O").unwrap().id;
            let (on_canvas, in_export) = (editor.label_rects()[&o], scene.labels[&o].rect);
            assert!(
                (on_canvas.size() - in_export.size()).length() < 0.01,
                "laid out alike"
            );
            let shift = on_canvas.min - in_export.min;
            let canvas: Vec<f32> = (0..w * h)
                .map(|i| {
                    let p = pos2((i % w) as f32 + 0.5, (i / w) as f32 + 0.5)
                        - Vec2::splat(MARGIN_PX)
                        + bounds.min.to_vec2()
                        + shift;
                    let (s, t) = (
                        (p.x - rect.min.x) / rect.width(),
                        (p.y - rect.min.y) / rect.height(),
                    );
                    sample_texture(texture, s, t) * tint.a() as f32 / 255.0
                })
                .collect();

            let sum = |a: &[f32]| a.iter().sum::<f32>();
            let max = |a: &[f32]| a.iter().cloned().fold(0.0, f32::max);
            let centroid = |a: &[f32]| {
                let s = sum(a);
                (0..w * h).fold(Vec2::ZERO, |c, i| {
                    c + vec2((i % w) as f32, (i / w) as f32) * a[i]
                }) / s
            };
            let diff: f32 = export.iter().zip(&canvas).map(|(e, c)| (e - c).abs()).sum();
            let report = format!(
                "{shadow:?}: summed alpha {:.1} on the canvas, {:.1} in the export; darkest {:.3} and {:.3}; centroid {:?} and {:?}; differing by {:.1}% of the export's",
                sum(&canvas),
                sum(&export),
                max(&canvas),
                max(&export),
                centroid(&canvas),
                centroid(&export),
                100.0 * diff / sum(&export)
            );
            eprintln!("{report}");
            assert!((sum(&canvas) / sum(&export) - 1.0).abs() < 0.15, "{report}");
            assert!((max(&canvas) / max(&export) - 1.0).abs() < 0.15, "{report}");
            // The canvas draws the labels' glyphs where egui puts them, to the pixel; the export
            // at their exact positions.
            assert!(
                (centroid(&canvas) - centroid(&export)).length() < 0.75,
                "{report}"
            );
            assert!(diff < 0.15 * sum(&export), "{report}");
        }
    }

    /// The alpha (0–1) of `image` at `(s, t)` (0–1 across and down), interpolated as a GPU
    /// samples a linear texture, clamped at its edges.
    #[cfg(windows)]
    fn sample_texture(image: &ColorImage, s: f32, t: f32) -> f32 {
        let [w, h] = image.size;
        let x = (s * w as f32 - 0.5).clamp(0.0, w as f32 - 1.0);
        let y = (t * h as f32 - 0.5).clamp(0.0, h as f32 - 1.0);
        let (x0, y0) = (x.floor() as usize, y.floor() as usize);
        let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
        let (fx, fy) = (x - x0 as f32, y - y0 as f32);
        let a = |x: usize, y: usize| image.pixels[y * w + x].a() as f32 / 255.0;
        let top = a(x0, y0) * (1.0 - fx) + a(x1, y0) * fx;
        let bottom = a(x0, y1) * (1.0 - fx) + a(x1, y1) * fx;
        top * (1.0 - fy) + bottom * fy
    }
}
