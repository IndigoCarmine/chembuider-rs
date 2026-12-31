//! The shapes of label text, as ChemDraw stops bonds at them: for each run of characters, the
//! pixel rows it covers when drawn one pixel to the drawing unit (1/20 pt).
//!
//! ChemDraw asks GDI+ for these, so on Windows so do we; elsewhere they are read off the font's
//! outline, which is within a unit of the same. Either way a run is measured once and kept.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use crate::widget::fonts;

/// A face of a system font.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct Face {
    pub family: String,
    pub bold: bool,
    pub italic: bool,
}

impl Face {
    /// The face a document's font `name` is drawn in, which may say its style itself (a file from
    /// a Mac names Helvetica Bold): Arial where the system lacks it, as ChemDraw does, or a font
    /// with Arial's metrics (Linux has Liberation Sans, and the library its own).
    pub fn of(name: &str, bold: bool, italic: bool) -> Option<Self> {
        let named = name.to_lowercase();
        let (family, says_bold, says_italic) = fonts::drawn_as(name);
        let own = Face { family: family.to_owned(), bold: bold || says_bold, italic: italic || says_italic };
        if has(&own) {
            return Some(own);
        }
        let (bold, italic) =
            (bold || named.contains("bold"), italic || named.contains("italic") || named.contains("oblique"));
        let (standard, ..) = fonts::drawn_as(fonts::DRAWING_FONTS[0]);
        [standard, fonts::BUILT_IN].map(|f| Face { family: f.to_owned(), bold, italic }).into_iter().find(has)
    }

    /// The name the text layout knows it by (see [`fonts::styled_name`]).
    pub fn name(&self) -> String {
        fonts::styled_name(&self.family, self.bold, self.italic)
    }
}

/// One row a run covers: from `x0` to `x1` (both covered), `y` down from the baseline.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Row {
    pub x0: f64,
    pub x1: f64,
    pub y: f64,
}

type Cache<K, V> = OnceLock<Mutex<HashMap<K, V>>>;

fn cached<K: std::hash::Hash + Eq, V: Clone>(cache: &'static Cache<K, V>, key: K, make: impl FnOnce(&K) -> V) -> V {
    let cache = cache.get_or_init(Default::default);
    if let Some(v) = cache.lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
        return v.clone();
    }
    let v = make(&key);
    cache.lock().unwrap_or_else(|e| e.into_inner()).insert(key, v.clone());
    v
}

/// Run `f` on the parsed font of `face`; `None` when the system has none.
fn with_font<T>(face: &Face, f: impl FnOnce(&ttf_parser::Face) -> T) -> Option<T> {
    let db = fonts::system_database();
    let id = fonts::system_face(&face.family, face.bold, face.italic)?;
    db.with_face_data(id, |data, index| ttf_parser::Face::parse(data, index).ok().map(|font| f(&font))).flatten()
}

/// Whether the system has `face`.
pub(super) fn has(face: &Face) -> bool {
    static CACHE: Cache<Face, bool> = OnceLock::new();
    cached(&CACHE, face.clone(), |f| with_font(f, |_| ()).is_some())
}

/// How far `c` moves the pen, in font sizes.
pub(super) fn advance(face: &Face, c: char) -> f64 {
    static CACHE: Cache<(Face, char), f64> = OnceLock::new();
    cached(&CACHE, (face.clone(), c), |(face, c)| {
        with_font(face, |font| {
            let glyph = font.glyph_index(*c)?;
            Some(f64::from(font.glyph_hor_advance(glyph)?) / f64::from(font.units_per_em()))
        })
        .flatten()
        .unwrap_or(0.5)
    })
}

/// The rows of `text` in `face` at `size`, its baseline on the pixel grid, or half a pixel below
/// it for `half`.
pub(super) fn rows(face: &Face, size: f64, half: bool, text: &str) -> Arc<Vec<Row>> {
    static CACHE: Cache<(Face, u64, bool, String), Arc<Vec<Row>>> = OnceLock::new();
    cached(&CACHE, (face.clone(), size.to_bits(), half, text.to_owned()), |(face, _, half, text)| {
        #[cfg(windows)]
        if let Some(rows) = gdiplus::rows(face, size, *half, text) {
            return Arc::new(rows);
        }
        Arc::new(outline_rows(face, size, *half, text))
    })
}

/// A glyph outline as closed polylines, y down.
#[derive(Default)]
struct Outline {
    contours: Vec<Vec<[f64; 2]>>,
    scale: f64,
    shift: [f64; 2],
}

impl Outline {
    fn point(&self, x: f32, y: f32) -> [f64; 2] {
        [f64::from(x) * self.scale + self.shift[0], self.shift[1] - f64::from(y) * self.scale]
    }
    fn curve(&mut self, at: impl Fn([f64; 2], f64) -> [f64; 2]) {
        const STEPS: usize = 8;
        let Some(contour) = self.contours.last_mut() else { return };
        let Some(&from) = contour.last() else { return };
        contour.extend((1..=STEPS).map(|k| at(from, k as f64 / STEPS as f64)));
    }
}

impl ttf_parser::OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        let p = self.point(x, y);
        self.contours.push(vec![p]);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        let p = self.point(x, y);
        if let Some(c) = self.contours.last_mut() {
            c.push(p);
        }
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let (b, c) = (self.point(x1, y1), self.point(x, y));
        self.curve(|a, t| {
            let s = 1.0 - t;
            [0, 1].map(|i| s * s * a[i] + 2.0 * s * t * b[i] + t * t * c[i])
        });
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let (b, c, d) = (self.point(x1, y1), self.point(x2, y2), self.point(x, y));
        self.curve(|a, t| {
            let s = 1.0 - t;
            [0, 1].map(|i| s * s * s * a[i] + 3.0 * s * s * t * b[i] + 3.0 * s * t * t * c[i] + t * t * t * d[i])
        });
    }
    fn close(&mut self) {}
}

/// [`rows`] off the font's outline: each pixel whose centre line the outline crosses.
fn outline_rows(face: &Face, size: f64, half: bool, text: &str) -> Vec<Row> {
    with_font(face, |font| {
        let mut out = Vec::new();
        let scale = size / f64::from(font.units_per_em());
        let mut pen = 0.0;
        for c in text.chars() {
            let mut o = Outline { contours: Vec::new(), scale, shift: [pen, if half { 0.5 } else { 0.0 }] };
            if let Some(glyph) = font.glyph_index(c) {
                font.outline_glyph(glyph, &mut o);
            }
            pen += advance(face, c) * size;
            let ys = || o.contours.iter().flatten().map(|p| p[1]);
            let (top, bottom) = (ys().fold(f64::MAX, f64::min), ys().fold(f64::MIN, f64::max));
            let mut y = top.floor();
            while y < bottom {
                let (mut x0, mut x1) = (f64::MAX, f64::MIN);
                for contour in &o.contours {
                    for (k, a) in contour.iter().enumerate() {
                        let b = contour[(k + 1) % contour.len()];
                        let mid = y + 0.5;
                        if (a[1] <= mid) != (b[1] <= mid) {
                            let x = a[0] + (mid - a[1]) / (b[1] - a[1]) * (b[0] - a[0]);
                            (x0, x1) = (x0.min(x), x1.max(x));
                        }
                    }
                }
                if x0 <= x1 {
                    out.push(Row { x0: x0.round(), x1: x1.round() - 1.0, y });
                }
                y += 1.0;
            }
        }
        out
    })
    .unwrap_or_default()
}

/// The rows as GDI+ makes them: the region of the text's path.
#[cfg(windows)]
mod gdiplus {
    use super::{Face, Row};
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};
    use std::sync::OnceLock;

    #[repr(C)]
    struct StartupInput {
        version: u32,
        callback: *const c_void,
        suppress_thread: i32,
        suppress_codecs: i32,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct RectF {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
    }

    // The tests of the exported pictures declare the start-up with a type of their own.
    #[allow(clashing_extern_declarations)]
    #[link(name = "gdiplus")]
    unsafe extern "system" {
        fn GdiplusStartup(token: *mut usize, input: *const StartupInput, output: *mut c_void) -> i32;
        fn GdipCreateFontFamilyFromName(name: *const u16, collection: *mut c_void, family: *mut *mut c_void) -> i32;
        fn GdipDeleteFontFamily(family: *mut c_void) -> i32;
        fn GdipGetEmHeight(family: *const c_void, style: i32, height: *mut u16) -> i32;
        fn GdipGetCellAscent(family: *const c_void, style: i32, ascent: *mut u16) -> i32;
        fn GdipStringFormatGetGenericTypographic(format: *mut *mut c_void) -> i32;
        fn GdipDeleteStringFormat(format: *mut c_void) -> i32;
        fn GdipCreatePath(fill: i32, path: *mut *mut c_void) -> i32;
        fn GdipDeletePath(path: *mut c_void) -> i32;
        fn GdipAddPathString(
            path: *mut c_void,
            text: *const u16,
            length: i32,
            family: *const c_void,
            style: i32,
            size: f32,
            layout: *const RectF,
            format: *const c_void,
        ) -> i32;
        fn GdipCreateRegionPath(path: *mut c_void, region: *mut *mut c_void) -> i32;
        fn GdipDeleteRegion(region: *mut c_void) -> i32;
        fn GdipCreateMatrix(matrix: *mut *mut c_void) -> i32;
        fn GdipDeleteMatrix(matrix: *mut c_void) -> i32;
        fn GdipGetRegionScansCount(region: *mut c_void, count: *mut u32, matrix: *mut c_void) -> i32;
        fn GdipGetRegionScans(region: *mut c_void, scans: *mut RectF, count: *mut i32, matrix: *mut c_void) -> i32;
    }

    /// Start GDI+ once for the process (it is never shut down). Whether it is there.
    fn started() -> bool {
        static STARTED: OnceLock<bool> = OnceLock::new();
        *STARTED.get_or_init(|| {
            let input = StartupInput { version: 1, callback: null(), suppress_thread: 0, suppress_codecs: 0 };
            let mut token = 0;
            // SAFETY: `input` is a valid GdiplusStartupInput; no output is asked for, which is
            // allowed when the background thread is not suppressed.
            unsafe { GdiplusStartup(&mut token, &input, null_mut()) == 0 }
        })
    }

    /// A GDI+ object and what deletes it.
    struct Owned(*mut c_void, unsafe extern "system" fn(*mut c_void) -> i32);

    impl Owned {
        /// The object `make` puts in its argument, unless it fails.
        fn new(
            delete: unsafe extern "system" fn(*mut c_void) -> i32,
            make: impl FnOnce(*mut *mut c_void) -> i32,
        ) -> Option<Self> {
            let mut p = null_mut();
            (make(&mut p) == 0 && !p.is_null()).then_some(Self(p, delete))
        }
    }

    impl Drop for Owned {
        fn drop(&mut self) {
            // SAFETY: the object was made by GDI+ and is deleted once, here.
            unsafe { (self.1)(self.0) };
        }
    }

    pub(super) fn rows(face: &Face, size: f64, half: bool, text: &str) -> Option<Vec<Row>> {
        if !started() {
            return None;
        }
        let name: Vec<u16> = face.family.encode_utf16().chain([0]).collect();
        let text: Vec<u16> = text.encode_utf16().collect();
        let style = i32::from(face.bold) | i32::from(face.italic) << 1;
        // SAFETY: every pointer passed is to a live local or to a GDI+ object `Owned` keeps
        // until the end; `scans` has room for the count GDI+ gave.
        unsafe {
            let family =
                Owned::new(GdipDeleteFontFamily, |p| GdipCreateFontFamilyFromName(name.as_ptr(), null_mut(), p))?;
            let (mut em, mut ascent) = (0u16, 0u16);
            if GdipGetEmHeight(family.0, style, &mut em) != 0
                || GdipGetCellAscent(family.0, style, &mut ascent) != 0
                || em == 0
            {
                return None;
            }
            let format = Owned::new(GdipDeleteStringFormat, |p| GdipStringFormatGetGenericTypographic(p))?;
            let path = Owned::new(GdipDeletePath, |p| GdipCreatePath(0, p))?;
            let layout = RectF { y: if half { 0.5 } else { 0.0 }, ..RectF::default() };
            let length = i32::try_from(text.len()).ok()?;
            if GdipAddPathString(path.0, text.as_ptr(), length, family.0, style, size as f32, &layout, format.0) != 0 {
                return None;
            }
            let region = Owned::new(GdipDeleteRegion, |p| GdipCreateRegionPath(path.0, p))?;
            let matrix = Owned::new(GdipDeleteMatrix, |p| GdipCreateMatrix(p))?;
            let mut count = 0u32;
            if GdipGetRegionScansCount(region.0, &mut count, matrix.0) != 0 {
                return None;
            }
            let mut scans = vec![RectF::default(); count as usize];
            let mut got = i32::try_from(count).ok()?;
            if count > 0 && GdipGetRegionScans(region.0, scans.as_mut_ptr(), &mut got, matrix.0) != 0 {
                return None;
            }
            scans.truncate(got.max(0) as usize);
            let baseline = (f64::from(ascent) / f64::from(em) * size).floor();
            Some(
                scans
                    .iter()
                    .flat_map(|r| {
                        let (x0, y0) = (f64::from(r.x), f64::from(r.y) - baseline);
                        let x1 = x0 + f64::from(r.w) - 1.0;
                        (0..r.h as usize).map(move |k| Row { x0, x1, y: y0 + k as f64 })
                    })
                    .collect(),
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// "Helvetica Bold" is Helvetica's bold face where the system has Helvetica, not Arial's:
    /// the face the label has once its style is set apart from the name.
    #[test]
    fn a_name_with_its_style_is_that_face_of_its_family() {
        let family = ["Helvetica", "Times New Roman", "Liberation Serif"].into_iter().find(|f| fonts::is_installed(f));
        let family = family.expect("a font that is not the standard one");
        let face = |bold, italic| Some(Face { family: family.to_owned(), bold, italic });
        assert_eq!(Face::of(&format!("{family} Bold"), false, false), face(true, false));
        assert_eq!(Face::of(&format!("{family} Bold"), true, false), Face::of(family, true, false));
        assert_eq!(Face::of(&format!("{family} Bold Italic"), false, false), face(true, true));
        assert_eq!(Face::of("No Such Font Bold", false, false), Face::of("Arial", true, false));
    }

    /// The portable outline scan stands in for GDI+ to about a unit.
    #[test]
    fn the_outline_scan_agrees_with_gdiplus() {
        let face = Face { family: "Arial".into(), bold: true, italic: false };
        if !has(&face) {
            return;
        }
        let extent = |rows: &[Row]| {
            rows.iter().fold([f64::MAX, f64::MIN, f64::MAX, f64::MIN], |e, r| {
                [e[0].min(r.x0), e[1].max(r.x1), e[2].min(r.y), e[3].max(r.y)]
            })
        };
        for text in ["O", "NH", "OC"] {
            let (a, b) = (extent(&rows(&face, 240.0, false, text)), extent(&outline_rows(&face, 240.0, false, text)));
            for k in 0..4 {
                assert!((a[k] - b[k]).abs() <= 2.0, "{text}: {a:?} {b:?}");
            }
        }
    }
}
