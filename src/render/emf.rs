//! A [`DisplayList`] as an Enhanced Metafile (GDI): the ring fills, bonds and page objects'
//! shapes as GDI lines and polygons, every glyph as a filled outline, the label cuts as holes in
//! the shapes themselves and the shadows as one blurred bitmap.
//!
//! What GDI cannot draw itself comes from the SVG backend ([`super::svg`]): the glyph outlines
//! are those of the same SVG text laid out by usvg with the same fonts, and the shadows are the
//! SVG's blur filters rasterized by resvg, so the metafile shows what the raster picture shows.
//!
//! The order is the list's. Translucent colours are blended over white.

use super::display::{DisplayList, Item, Prim};
use super::svg::{
    MARGIN_PX, SvgFont, egui_font, push_glyphs_svg, push_label_mask_svg, push_shadows_svg, svg_open,
};
use egui::{Pos2, Rect};

/// Metafile units per scene pixel: GDI coordinates are whole numbers, so the metafile is drawn
/// in sixteenths of a pixel (mapped back onto pixels), which keeps bond ends, line widths and
/// glyph outlines where the scene puts them instead of on the nearest pixel.
pub(crate) const EMF_UNITS: f32 = 16.0;

/// One piece of a glyph outline, in picture pixels (the scene moved as [`svg_open`] moves it).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum OutlineSegment {
    Move([f32; 2]),
    Line([f32; 2]),
    Cubic([[f32; 2]; 3]),
    Close,
}

/// A filled glyph outline and its colour (straight RGBA).
pub(crate) struct Outline {
    pub(crate) segments: Vec<OutlineSegment>,
    pub(crate) rgba: [u8; 4],
}

/// The outlines of the glyphs `push` writes (as [`push_glyphs_svg`] does): the very shapes the
/// raster path fills, since the same SVG text is laid out by the same code with the same fonts.
#[cfg(test)]
pub(crate) fn glyph_outlines(bounds: Rect, push: impl FnOnce(&mut String)) -> Vec<Outline> {
    let mut svg = svg_open(bounds);
    let empty = svg.len();
    push(&mut svg);
    if svg.len() == empty {
        return Vec::new();
    }
    svg.push_str("</g></svg>");
    parse_outlines(&svg, 1).pop().unwrap_or_default()
}

/// The id of the SVG group that holds the glyphs of item `i` (see [`outlines_of`]).
const ITEM_GROUP: &str = "item";

/// The glyph outlines of the SVG `svg`, into `slots` lists: those inside a group with the id
/// [`ITEM_GROUP`] and a number go to that number's list, the others to the first.
fn parse_outlines(svg: &str, slots: usize) -> Vec<Vec<Outline>> {
    use resvg::usvg;
    fn collect(
        group: &usvg::Group,
        text: Option<usvg::Transform>,
        slot: usize,
        out: &mut [Vec<Outline>],
    ) {
        for node in group.children() {
            match node {
                usvg::Node::Group(g) => {
                    let slot = g
                        .id()
                        .strip_prefix(ITEM_GROUP)
                        .and_then(|n| n.parse().ok())
                        .unwrap_or(slot);
                    collect(g, text, slot, out)
                }
                // A text's outlines are in the text's own coordinates.
                usvg::Node::Text(t) => collect(t.flattened(), Some(t.abs_transform()), slot, out),
                usvg::Node::Path(p) => {
                    let Some(fill) = p.fill() else { continue };
                    let usvg::Paint::Color(c) = fill.paint() else {
                        continue;
                    };
                    let ts = text.unwrap_or_else(|| p.abs_transform());
                    let at = |mut q: resvg::tiny_skia::Point| {
                        ts.map_point(&mut q);
                        [q.x, q.y]
                    };
                    let mut segments = Vec::new();
                    let mut last = [0.0f32; 2];
                    for seg in p.data().segments() {
                        use resvg::tiny_skia::PathSegment as S;
                        match seg {
                            S::MoveTo(q) => {
                                last = at(q);
                                segments.push(OutlineSegment::Move(last));
                            }
                            S::LineTo(q) => {
                                last = at(q);
                                segments.push(OutlineSegment::Line(last));
                            }
                            // GDI has cubic curves only: the same curve, its degree raised.
                            S::QuadTo(c1, q) => {
                                let (c1, end) = (at(c1), at(q));
                                let toward = |from: [f32; 2]| {
                                    [
                                        from[0] + (c1[0] - from[0]) * 2.0 / 3.0,
                                        from[1] + (c1[1] - from[1]) * 2.0 / 3.0,
                                    ]
                                };
                                segments.push(OutlineSegment::Cubic([
                                    toward(last),
                                    toward(end),
                                    end,
                                ]));
                                last = end;
                            }
                            S::CubicTo(c1, c2, q) => {
                                last = at(q);
                                segments.push(OutlineSegment::Cubic([at(c1), at(c2), last]));
                            }
                            S::Close => segments.push(OutlineSegment::Close),
                        }
                    }
                    let alpha = (fill.opacity().get() * 255.0).round() as u8;
                    if let Some(list) = out.get_mut(slot) {
                        list.push(Outline {
                            segments,
                            rgba: [c.red, c.green, c.blue, alpha],
                        });
                    }
                }
                usvg::Node::Image(_) => {}
            }
        }
    }

    let opt = usvg::Options {
        fontdb: egui_font().0,
        ..Default::default()
    };
    let mut out: Vec<Vec<Outline>> = (0..slots).map(|_| Vec::new()).collect();
    if let Ok(tree) = usvg::Tree::from_str(svg, &opt) {
        collect(tree.root(), None, 0, &mut out);
    }
    out
}

/// The glyph outlines of every item of `list`, by item (none for an item that is not text):
/// one SVG of all the text, each item's in a group of its own, laid out once.
fn outlines_of(list: &DisplayList, bounds: Rect) -> Vec<Vec<Outline>> {
    let mut svg = svg_open(bounds);
    let empty = svg.len();
    for (i, item) in list.items.iter().enumerate() {
        if let Prim::Glyphs { galley, origin } = item.prim {
            svg.push_str(&format!(r#"<g id="{ITEM_GROUP}{i}">"#));
            push_glyphs_svg(&mut svg, origin, galley);
            svg.push_str("</g>");
        }
    }
    if svg.len() == empty {
        return (0..list.items.len()).map(|_| Vec::new()).collect();
    }
    svg.push_str("</g></svg>");
    parse_outlines(&svg, list.items.len())
}

/// The shadows of `list` alone, blurred, as the raster path draws them: the part of the picture
/// they cover (its left, top, width and height in picture pixels) and its pixels, premultiplied
/// BGRA, top row first. `None` when nothing casts a visible shadow.
pub(crate) fn shadow_bitmap(list: &DisplayList, bounds: Rect) -> Option<([u32; 4], Vec<u8>)> {
    if list.shadows.iter().all(|s| s.rgba[3] == 0) {
        return None;
    }
    let mut svg = svg_open(bounds);
    let masked = push_label_mask_svg(&mut svg, list, bounds);
    push_shadows_svg(&mut svg, list, bounds, masked, SvgFont::EguiBundled);
    svg.push_str("</g></svg>");
    let opt = resvg::usvg::Options {
        fontdb: egui_font().0,
        ..Default::default()
    };
    let tree = resvg::usvg::Tree::from_str(&svg, &opt).ok()?;
    let (w, h) = (
        tree.size().width().ceil() as u32,
        tree.size().height().ceil() as u32,
    );
    if w == 0 || h == 0 || w > 4000 || h > 4000 {
        return None;
    }
    let mut pixmap = resvg::tiny_skia::Pixmap::new(w, h)?;
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::identity(),
        &mut pixmap.as_mut(),
    );

    // Only the rows and columns with something in them.
    let data = pixmap.data();
    let alpha = |x: u32, y: u32| data[(y * w + x) as usize * 4 + 3];
    let rows: Vec<u32> = (0..h)
        .filter(|&y| (0..w).any(|x| alpha(x, y) != 0))
        .collect();
    let cols: Vec<u32> = (0..w)
        .filter(|&x| (0..h).any(|y| alpha(x, y) != 0))
        .collect();
    let (top, bottom) = (*rows.first()?, *rows.last()?);
    let (left, right) = (*cols.first()?, *cols.last()?);
    let (cw, ch) = (right - left + 1, bottom - top + 1);
    let mut bgra = Vec::with_capacity((cw * ch) as usize * 4);
    for y in top..=bottom {
        let row = &data[((y * w + left) as usize * 4)..((y * w + right + 1) as usize * 4)];
        for px in row.as_chunks::<4>().0 {
            bgra.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
        }
    }
    Some(([left, top, cw, ch], bgra))
}

/// Premultiplied BGRA pixels (`w` × `h`, top row first) laid over white, as a 24-bit DIB's
/// rows: bottom row first, each padded to four bytes.
fn over_white_bgr_bottom_up(bgra: &[u8], w: usize, h: usize) -> Vec<u8> {
    let stride = (w * 3).div_ceil(4) * 4;
    let mut out = vec![0u8; stride * h];
    for (y, row) in bgra.chunks_exact(w * 4).enumerate() {
        let dest = &mut out[(h - 1 - y) * stride..][..w * 3];
        for (px, to) in row
            .as_chunks::<4>()
            .0
            .iter()
            .zip(dest.as_chunks_mut::<3>().0)
        {
            // Premultiplied: over white is the colour plus white where the pixel lets it through.
            *to = [0, 1, 2].map(|i| px[i].saturating_add(255 - px[3]));
        }
    }
    out
}

/// A straight RGBA colour as a GDI one (`0x00BBGGRR`), which has no alpha: a translucent one is
/// approximated over a white page (the one part of the EMF picture that assumes a white
/// background).
fn over_white(rgba: [u8; 4]) -> u32 {
    let a = rgba[3] as f32 / 255.0;
    let blend = |v: u8| (v as f32 * a + 255.0 * (1.0 - a)).round() as u32;
    (blend(rgba[2]) << 16) | (blend(rgba[1]) << 8) | blend(rgba[0])
}

/// The few EMF+ records ([MS-EMFPLUS]) the metafile carries its shadows in, each list item the
/// payload of one GDI comment ("EMF+" and its records). Coordinates are the reference device's
/// pixels, which are the picture's.
mod emf_plus {
    const SIGNATURE: &[u8] = b"EMF+";
    const VERSION: u32 = 0xDBC0_1002;
    /// The most object data one record carries; a larger object continues in the next.
    const CHUNK: usize = 32 * 1024;

    fn record(kind: u16, flags: u16, data: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(12 + data.len());
        out.extend_from_slice(&kind.to_le_bytes());
        out.extend_from_slice(&flags.to_le_bytes());
        out.extend_from_slice(&(12 + data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(data);
        out
    }

    fn payload(records: &[Vec<u8>]) -> Vec<u8> {
        [SIGNATURE.to_vec()]
            .into_iter()
            .chain(records.iter().cloned())
            .flatten()
            .collect()
    }

    fn words(values: &[u32]) -> Vec<u8> {
        values.iter().flat_map(|v| v.to_le_bytes()).collect()
    }

    /// The header (the metafile's first record): a dual metafile recorded against a display of
    /// `dpi_x` × `dpi_y`, drawing in its pixels.
    pub fn header(dpi_x: i32, dpi_y: i32) -> Vec<u8> {
        let header = record(
            0x4001,
            0x0001,
            &words(&[VERSION, 1, dpi_x as u32, dpi_y as u32]),
        );
        // EmfPlusSetPageTransform: UnitPixel, a scale of 1.
        let page = record(0x4030, 2, &1.0f32.to_le_bytes());
        payload(&[header, page])
    }

    /// The bitmap `bgra` (premultiplied, top row first) drawn at `[left, top, w, h]`, then
    /// GetDC: the GDI records that follow are drawn too. `None` if it cannot be encoded.
    pub fn shadow([left, top, w, h]: [u32; 4], bgra: &[u8]) -> Option<Vec<Vec<u8>>> {
        // EmfPlusImage of an EmfPlusBitmap: compressed, a PNG (a blurred shadow packs small).
        let rgba: Vec<u8> = bgra
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|p| [p[2], p[1], p[0], p[3]])
            .collect();
        let png = resvg::tiny_skia::IntSize::from_wh(w, h)
            .and_then(|size| resvg::tiny_skia::Pixmap::from_vec(rgba, size))
            .and_then(|pixmap| pixmap.encode_png().ok())?;
        let mut image = words(&[VERSION, 1, w, h, 0, 0, 1]);
        image.extend_from_slice(&png);
        // The record data is padded to whole words.
        image.resize(image.len().div_ceil(4) * 4, 0);
        // EmfPlusObject records (object type 5, image; slot 1), continued while more follows.
        let chunks: Vec<&[u8]> = image.chunks(CHUNK).collect();
        let mut out: Vec<Vec<u8>> = chunks
            .iter()
            .enumerate()
            .map(|(i, chunk)| {
                let last = i + 1 == chunks.len();
                let data = if last {
                    chunk.to_vec()
                } else {
                    [words(&[image.len() as u32]), chunk.to_vec()].concat()
                };
                payload(&[record(
                    0x4008,
                    if last { 0 } else { 0x8000 } | (5 << 8) | 1,
                    &data,
                )])
            })
            .collect();
        // EmfPlusDrawImage of slot 1 (no image attributes, which would be slot 0): the source
        // in pixels, the destination rect.
        let rect = |r: [f32; 4]| -> Vec<u8> { r.iter().flat_map(|v| v.to_le_bytes()).collect() };
        let mut draw = words(&[0, 2]);
        draw.extend(rect([0.0, 0.0, w as f32, h as f32]));
        draw.extend(rect([left as f32, top as f32, w as f32, h as f32]));
        // EmfPlusGetDC.
        out.push(payload(&[record(0x401A, 1, &draw), record(0x4004, 0, &[])]));
        Some(out)
    }

    /// EmfPlusEndOfFile.
    pub fn end_of_file() -> Vec<u8> {
        payload(&[record(0x4002, 0, &[])])
    }
}

/// The part of the polygon `points` inside `rect` (Sutherland–Hodgman, one side of the rect at
/// a time); fewer than three points when there is none.
pub(crate) fn polygon_in_rect(points: &[Pos2], rect: Rect) -> Vec<Pos2> {
    // Each side: which coordinate, its limit, and whether inside is below it.
    let sides = [
        (0, rect.min.x, false),
        (0, rect.max.x, true),
        (1, rect.min.y, false),
        (1, rect.max.y, true),
    ];
    let mut out = points.to_vec();
    for (axis, limit, below) in sides {
        let at = |p: Pos2| if axis == 0 { p.x } else { p.y };
        let inside = |p: Pos2| {
            if below {
                at(p) <= limit
            } else {
                at(p) >= limit
            }
        };
        let input = std::mem::take(&mut out);
        for (i, &p) in input.iter().enumerate() {
            let q = input[(i + 1) % input.len()];
            if inside(p) {
                out.push(p);
            }
            if inside(p) != inside(q) {
                out.push(p + (q - p) * ((limit - at(p)) / (at(q) - at(p))));
            }
        }
        if out.len() < 3 {
            return Vec::new();
        }
    }
    out
}

/// Twice the area of the polygon `points` (unsigned).
pub(crate) fn polygon_area2(points: &[Pos2]) -> f32 {
    let n = points.len();
    (0..n)
        .map(|i| points[i].x * points[(i + 1) % n].y - points[(i + 1) % n].x * points[i].y)
        .sum::<f32>()
        .abs()
}

/// `list` as an Enhanced Metafile of `bounds` (the scene's, in its pixels) with a margin of
/// [`MARGIN_PX`] all round, as the SVG of the list is drawn ([`super::svg::to_svg`]); the
/// HENHMETAFILE handle, owned by the caller, or `None` if GDI fails.
///
/// The shadows come first, under everything: GDI has neither blur nor alpha, so they are one
/// bitmap, laid over white and ANDed onto the page for GDI (and the Windows metafile it converts
/// to), and with its alpha in EMF+ records for EMF+ players such as Office's, the picture then
/// being an EMF+ dual metafile. Then the items, in the list's order: those that the labels cut
/// ([`Layer::is_cut`](super::display::Layer::is_cut): ring fills, then bonds' lines at their
/// own widths with flat ends and their wedges), with every cut taken out of the shapes
/// themselves (Word misplaces a GDI clip region in this metafile's units); the labels' glyphs,
/// each at egui's layout position as the filled outline of the font the raster path uses (so
/// sub- and superscripts, named fonts and faux bold come out as on-screen, whatever fonts the
/// reader has); and each page object's lines, shapes and text, so that one drawn over another
/// covers it as in the SVG. Translucent colours are blended over white.
pub fn to_emf(list: &DisplayList, bounds: Rect) -> Option<isize> {
    #[repr(C)]
    struct Point_ {
        x: i32,
        y: i32,
    }
    #[repr(C)]
    struct LogBrush {
        style: u32,
        color: u32,
        hatch: usize,
    }
    #[repr(C)]
    struct BitmapInfoHeader {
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
        fn CreateEnhMetaFileW(h: isize, f: *const u16, r: *const i32, d: *const u16) -> isize;
        fn CloseEnhMetaFile(h: isize) -> isize;
        fn SetMapMode(h: isize, mode: i32) -> i32;
        fn SetWindowExtEx(h: isize, x: i32, y: i32, old: *mut core::ffi::c_void) -> i32;
        fn SetViewportExtEx(h: isize, x: i32, y: i32, old: *mut core::ffi::c_void) -> i32;
        fn MoveToEx(h: isize, x: i32, y: i32, p: *mut core::ffi::c_void) -> i32;
        fn LineTo(h: isize, x: i32, y: i32) -> i32;
        fn Polygon(h: isize, pts: *const Point_, n: i32) -> i32;
        fn PolyPolygon(h: isize, pts: *const Point_, counts: *const i32, n: i32) -> i32;
        fn PolyBezierTo(h: isize, pts: *const Point_, n: u32) -> i32;
        fn BeginPath(h: isize) -> i32;
        fn CloseFigure(h: isize) -> i32;
        fn EndPath(h: isize) -> i32;
        fn FillPath(h: isize) -> i32;
        fn SetPolyFillMode(h: isize, mode: i32) -> i32;
        fn CreatePen(style: i32, width: i32, color: u32) -> isize;
        fn ExtCreatePen(
            style: u32,
            width: u32,
            brush: *const LogBrush,
            n: u32,
            dashes: *const u32,
        ) -> isize;
        fn CreateSolidBrush(color: u32) -> isize;
        fn SelectObject(h: isize, o: isize) -> isize;
        fn DeleteObject(o: isize) -> i32;
        fn SetBkMode(h: isize, m: i32) -> i32;
        fn SetStretchBltMode(h: isize, mode: i32) -> i32;
        fn GdiComment(h: isize, size: u32, data: *const u8) -> i32;
        fn SaveDC(h: isize) -> i32;
        fn RestoreDC(h: isize, n: i32) -> i32;
        fn GetDeviceCaps(h: isize, index: i32) -> i32;
        fn StretchDIBits(
            h: isize,
            x: i32,
            y: i32,
            w: i32,
            hh: i32,
            sx: i32,
            sy: i32,
            sw: i32,
            sh: i32,
            bits: *const u8,
            info: *const BitmapInfoHeader,
            usage: u32,
            rop: u32,
        ) -> i32;
    }
    const WHITE: u32 = 0x00FF_FFFF;
    const SRCAND: u32 = 0x0088_00C6;

    // Scene pixels → picture pixels (as the SVG's) → metafile units.
    let dx = MARGIN_PX - bounds.min.x;
    let dy = MARGIN_PX - bounds.min.y;
    let unit = |v: f32| (v * EMF_UNITS).round() as i32;
    let tx = |x: f32| unit(x + dx);
    let ty = |y: f32| unit(y + dy);

    // What is not GDI's to draw: the glyph outlines and the shadows' pixels.
    let outlines = outlines_of(list, bounds);
    let shadows = shadow_bitmap(list, bounds);

    unsafe {
        let hdc = CreateEnhMetaFileW(0, std::ptr::null(), std::ptr::null(), std::ptr::null());
        if hdc == 0 {
            return None;
        }
        let comment = |payload: &[u8]| GdiComment(hdc, payload.len() as u32, payload.as_ptr());
        // Sixteen units to the pixel, both ways (MM_ANISOTROPIC).
        let set_up = || {
            SetMapMode(hdc, 8);
            SetWindowExtEx(
                hdc,
                EMF_UNITS as i32,
                EMF_UNITS as i32,
                std::ptr::null_mut(),
            );
            SetViewportExtEx(hdc, 1, 1, std::ptr::null_mut());
            SetBkMode(hdc, 1); // TRANSPARENT
        };

        // The shadows, under every structure's ring fills, bonds and labels. GDI has no blur
        // and its one way to blend by alpha (an AlphaBlend) is dropped by the conversion to a
        // Windows metafile and drawn hard-edged (or not at all) by players other than GDI's, so
        // the picture carries them twice, as an EMF+ dual metafile does: for GDI's players, their
        // pixels laid over white and ANDed onto the page (SRCAND: the page stays as it is where
        // they are white); for EMF+ players (Office's and GDI+, which skip GDI records outside a
        // GetDC section), the bitmap with its alpha (a PNG), after which GetDC hands the rest of
        // the picture to the GDI records.
        let shadows = shadows.map(|(at, bgra)| {
            let plus = emf_plus::shadow(at, &bgra);
            (at, bgra, plus)
        });
        if let Some(([left, top, w, h], bgra, plus)) = &shadows {
            if plus.is_some() {
                comment(&emf_plus::header(
                    GetDeviceCaps(hdc, 88),
                    GetDeviceCaps(hdc, 90),
                ));
            }
            // In a state of its own: EMF+ players skip it, so what it sets is set again after.
            SaveDC(hdc);
            set_up();
            let info = BitmapInfoHeader {
                size: 40,
                width: *w as i32,
                height: *h as i32,
                planes: 1,
                bit_count: 24,
                compression: 0,
                size_image: 0,
                x_ppm: 0,
                y_ppm: 0,
                clr_used: 0,
                clr_important: 0,
            };
            let bits = over_white_bgr_bottom_up(bgra, *w as usize, *h as usize);
            SetStretchBltMode(hdc, 4); // HALFTONE, should a player scale it
            StretchDIBits(
                hdc,
                unit(*left as f32),
                unit(*top as f32),
                unit(*w as f32),
                unit(*h as f32),
                0,
                0,
                *w as i32,
                *h as i32,
                bits.as_ptr(),
                &info,
                0,
                SRCAND,
            );
            RestoreDC(hdc, -1);
            for payload in plus.iter().flatten() {
                comment(payload);
            }
        }
        set_up();
        let no_pen = CreatePen(5, 0, WHITE); // PS_NULL
        let old_pen = SelectObject(hdc, no_pen);
        // The polygon fill mode, set only when it changes (the items take turns at it).
        let mode = std::cell::Cell::new(0);
        let fill_mode = |m: i32| {
            if mode.replace(m) != m {
                SetPolyFillMode(hdc, m);
            }
        };

        // A filled polygon in `color`, without an outline and without what of it is in `cuts`:
        // those parts are second outlines, which the alternate fill mode leaves empty.
        let polygon = |points: &[Pos2], color: u32, cuts: &[Rect]| {
            let holes: Vec<Vec<Pos2>> = cuts
                .iter()
                .map(|&cut| polygon_in_rect(points, cut))
                .filter(|hole| polygon_area2(hole) > 1e-3)
                .collect();
            let brush = CreateSolidBrush(color);
            let old = SelectObject(hdc, brush);
            let pts: Vec<Point_> = std::iter::once(points)
                .chain(holes.iter().map(Vec::as_slice))
                .flatten()
                .map(|p| Point_ {
                    x: tx(p.x),
                    y: ty(p.y),
                })
                .collect();
            if holes.is_empty() {
                Polygon(hdc, pts.as_ptr(), pts.len() as i32);
            } else {
                let counts: Vec<i32> = std::iter::once(points.len())
                    .chain(holes.iter().map(Vec::len))
                    .map(|n| n as i32)
                    .collect();
                fill_mode(1); // ALTERNATE
                PolyPolygon(hdc, pts.as_ptr(), counts.as_ptr(), counts.len() as i32);
            }
            SelectObject(hdc, old);
            DeleteObject(brush);
        };
        // A line of `width` pixels in `color`, its ends cut square at its end points (as the
        // canvas's line segments are): PS_GEOMETRIC | PS_ENDCAP_FLAT | PS_JOIN_MITER. One that
        // runs into any of `cuts` is the polygon it covers instead, with that cut out of it.
        let stroke = |a: Pos2, b: Pos2, width: f32, color: u32, cuts: &[Rect]| {
            let along = (b - a).normalized();
            let side = egui::vec2(-along.y, along.x) * (width * 0.5);
            let covered = [a + side, b + side, b - side, a - side];
            if cuts
                .iter()
                .any(|&cut| polygon_area2(&polygon_in_rect(&covered, cut)) > 1e-3)
            {
                return polygon(&covered, color, cuts);
            }
            let brush = LogBrush {
                style: 0,
                color,
                hatch: 0,
            };
            let pen = ExtCreatePen(
                0x0001_0000 | 0x0000_0200 | 0x0000_2000,
                unit(width).max(1) as u32,
                &brush,
                0,
                std::ptr::null(),
            );
            SelectObject(hdc, pen);
            MoveToEx(hdc, tx(a.x), ty(a.y), std::ptr::null_mut());
            LineTo(hdc, tx(b.x), ty(b.y));
            SelectObject(hdc, no_pen);
            DeleteObject(pen);
        };
        // An item's lines and polygons (not its text, which is outlines), without `cuts`; one
        // with nothing to show is left out.
        let shape = |item: &Item, cuts: &[Rect]| match item.prim {
            Prim::Polygon { points, rgba } if rgba[3] > 0 => {
                polygon(points, over_white(rgba), cuts)
            }
            Prim::Line {
                a, b, width, rgba, ..
            } if rgba[3] > 0 => stroke(a, b, width, over_white(rgba), cuts),
            _ => {}
        };
        // Filled glyph outlines (already in picture pixels).
        let fill_outlines = |outlines: &[Outline]| {
            let pt = |p: [f32; 2]| Point_ {
                x: unit(p[0]),
                y: unit(p[1]),
            };
            fill_mode(2); // WINDING, how font outlines are filled
            for outline in outlines.iter().filter(|o| o.rgba[3] > 0) {
                let brush = CreateSolidBrush(over_white(outline.rgba));
                let old = SelectObject(hdc, brush);
                BeginPath(hdc);
                for seg in &outline.segments {
                    match *seg {
                        OutlineSegment::Move(p) => {
                            let p = pt(p);
                            MoveToEx(hdc, p.x, p.y, std::ptr::null_mut());
                        }
                        OutlineSegment::Line(p) => {
                            let p = pt(p);
                            LineTo(hdc, p.x, p.y);
                        }
                        OutlineSegment::Cubic(c) => {
                            let pts = c.map(pt);
                            PolyBezierTo(hdc, pts.as_ptr(), 3);
                        }
                        OutlineSegment::Close => {
                            CloseFigure(hdc);
                        }
                    }
                }
                EndPath(hdc);
                FillPath(hdc);
                SelectObject(hdc, old);
                DeleteObject(brush);
            }
        };

        // The items in the list's order: ring fills (backmost), then bonds' lines and wedges, cut
        // away under each label (rather than covered with white), so the background stays
        // transparent there; the labels; and each page object's lines, shapes and text.
        for (item, outlines) in list.items.iter().zip(&outlines) {
            match item.prim {
                Prim::Glyphs { .. } => fill_outlines(outlines),
                _ if item.z.is_cut() => shape(item, &list.cuts),
                _ => shape(item, &[]),
            }
        }

        SelectObject(hdc, old_pen);
        DeleteObject(no_pen);
        if shadows.as_ref().is_some_and(|(_, _, plus)| plus.is_some()) {
            comment(&emf_plus::end_of_file());
        }
        let hemf = CloseEnhMetaFile(hdc);
        (hemf != 0).then_some(hemf)
    }
}
