//! Named fonts for rich text: the font a span is set in ([`FontName`]), ChemDraw's Symbol font,
//! and the system fonts those names are drawn with.
//!
//! A span names its font by family; `None` is the text's base font: for a drawing's text Arial,
//! as in ChemDraw, or a font with its metrics ([`drawing_font`]). One comes with the library
//! ([`BUILT_IN`]), for a system without any and for pictures that are the same on every system
//! ([`with_fonts`]). Names are interned so [`FontName`] is `Copy`.
//!
//! [`SystemFontProvider`] installs, for a [`FontFamily::Name`], the system font of that name
//! followed by egui's proportional fonts as fallbacks. A name with no system font keeps its name
//! (so it round-trips to files) and is drawn in the default font.
//!
//! ChemDraw writes Greek as ASCII in the Symbol font ("p" is π). The span keeps it that way so
//! it goes back to ChemDraw unchanged; only drawing maps it ([`symbol_to_unicode`]) and draws
//! the result in the base font, so no Symbol font need be installed.
//!
//! egui's own fonts have no CJK; [`add_cjk_ui_font`] adds a system font for the
//! [UI language](crate::i18n).

use std::borrow::Cow;
use std::collections::HashSet;
use std::sync::{Arc, Mutex, OnceLock};

use egui::FontData;
use egui::epaint::text::{FontInsert, FontProvider, InsertFontFamily};
use egui::{FontFamily, FontPriority};

use crate::i18n::Language;

/// The name of ChemDraw's Greek font.
pub const SYMBOL: &str = "Symbol";

/// The family of a font a span is set in, interned so it is `Copy`.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FontName(&'static str);

impl FontName {
    /// The (interned) name `name`, trimmed.
    pub fn new(name: &str) -> Self {
        static NAMES: OnceLock<Mutex<HashSet<&'static str>>> = OnceLock::new();
        let name = name.trim();
        let mut names = NAMES.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
        if let Some(&known) = names.get(name) {
            return FontName(known);
        }
        let leaked: &'static str = Box::leak(name.to_owned().into_boxed_str());
        names.insert(leaked);
        FontName(leaked)
    }

    pub fn symbol() -> Self {
        Self::new(SYMBOL)
    }

    pub fn as_str(&self) -> &'static str {
        self.0
    }

    /// Whether this is the Symbol font (whose ASCII is Greek).
    pub fn is_symbol(&self) -> bool {
        self.0.eq_ignore_ascii_case(SYMBOL)
    }

    /// The egui family this font is drawn with: the font's own family, or `base` for Symbol
    /// (whose characters are drawn as Unicode in the base font; see the [module docs](self)).
    pub fn family(&self, base: &FontFamily) -> FontFamily {
        if self.is_symbol() { base.clone() } else { FontFamily::Name(self.0.into()) }
    }
}

impl std::fmt::Debug for FontName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}", self.0)
    }
}

impl std::fmt::Display for FontName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

impl serde::Serialize for FontName {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.0)
    }
}

impl<'de> serde::Deserialize<'de> for FontName {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let name = String::deserialize(d)?;
        Ok(FontName::new(&name))
    }
}

// ─── Symbol encoding ─────────────────────────────────────────────────────────

/// The Adobe Symbol encoding (Adobe's `symbol.txt`, as Windows and macOS map their Symbol fonts)
/// for the codes that differ from Latin-1: (code, Unicode). The Greek capitals Delta, Omega and
/// small mu are the Greek letters rather than the math signs Adobe's table lists beside them
/// (U+2206, U+2126, U+00B5), as a chemist typing D, W or m in Symbol means them.
const SYMBOL_TABLE: &[(u8, char)] = &[
    (0x22, '\u{2200}'), // ∀
    (0x24, '\u{2203}'), // ∃
    (0x27, '\u{220B}'), // ∋
    (0x2A, '\u{2217}'), // ∗
    (0x2D, '\u{2212}'), // −
    (0x40, '\u{2245}'), // ≅
    (b'A', 'Α'),
    (b'B', 'Β'),
    (b'C', 'Χ'),
    (b'D', 'Δ'),
    (b'E', 'Ε'),
    (b'F', 'Φ'),
    (b'G', 'Γ'),
    (b'H', 'Η'),
    (b'I', 'Ι'),
    (b'J', 'ϑ'),
    (b'K', 'Κ'),
    (b'L', 'Λ'),
    (b'M', 'Μ'),
    (b'N', 'Ν'),
    (b'O', 'Ο'),
    (b'P', 'Π'),
    (b'Q', 'Θ'),
    (b'R', 'Ρ'),
    (b'S', 'Σ'),
    (b'T', 'Τ'),
    (b'U', 'Υ'),
    (b'V', 'ς'),
    (b'W', 'Ω'),
    (b'X', 'Ξ'),
    (b'Y', 'Ψ'),
    (b'Z', 'Ζ'),
    (0x5C, '\u{2234}'), // ∴
    (0x5E, '\u{22A5}'), // ⊥
    (b'a', 'α'),
    (b'b', 'β'),
    (b'c', 'χ'),
    (b'd', 'δ'),
    (b'e', 'ε'),
    (b'f', 'φ'),
    (b'g', 'γ'),
    (b'h', 'η'),
    (b'i', 'ι'),
    (b'j', 'ϕ'),
    (b'k', 'κ'),
    (b'l', 'λ'),
    (b'm', 'μ'),
    (b'n', 'ν'),
    (b'o', 'ο'),
    (b'p', 'π'),
    (b'q', 'θ'),
    (b'r', 'ρ'),
    (b's', 'σ'),
    (b't', 'τ'),
    (b'u', 'υ'),
    (b'v', 'ϖ'),
    (b'w', 'ω'),
    (b'x', 'ξ'),
    (b'y', 'ψ'),
    (b'z', 'ζ'),
    (0x7E, '\u{223C}'), // ∼
    (0xA1, 'ϒ'),
    (0xA2, '\u{2032}'), // ′
    (0xA3, '\u{2264}'), // ≤
    (0xA4, '\u{2044}'), // ⁄
    (0xA5, '\u{221E}'), // ∞
    (0xA6, '\u{0192}'), // ƒ
    (0xA7, '\u{2663}'), // ♣
    (0xA8, '\u{2666}'), // ♦
    (0xA9, '\u{2665}'), // ♥
    (0xAA, '\u{2660}'), // ♠
    (0xAB, '\u{2194}'), // ↔
    (0xAC, '\u{2190}'), // ←
    (0xAD, '\u{2191}'), // ↑
    (0xAE, '\u{2192}'), // →
    (0xAF, '\u{2193}'), // ↓
    (0xB2, '\u{2033}'), // ″
    (0xB3, '\u{2265}'), // ≥
    (0xB4, '\u{00D7}'), // ×
    (0xB5, '\u{221D}'), // ∝
    (0xB6, '\u{2202}'), // ∂
    (0xB7, '\u{2022}'), // •
    (0xB8, '\u{00F7}'), // ÷
    (0xB9, '\u{2260}'), // ≠
    (0xBA, '\u{2261}'), // ≡
    (0xBB, '\u{2248}'), // ≈
    (0xBC, '\u{2026}'), // …
    (0xBE, '\u{23AF}'), // ⎯
    (0xBF, '\u{21B5}'), // ↵
    (0xC0, '\u{2135}'), // ℵ
    (0xC1, '\u{2111}'), // ℑ
    (0xC2, '\u{211C}'), // ℜ
    (0xC3, '\u{2118}'), // ℘
    (0xC4, '\u{2297}'), // ⊗
    (0xC5, '\u{2295}'), // ⊕
    (0xC6, '\u{2205}'), // ∅
    (0xC7, '\u{2229}'), // ∩
    (0xC8, '\u{222A}'), // ∪
    (0xC9, '\u{2283}'), // ⊃
    (0xCA, '\u{2287}'), // ⊇
    (0xCB, '\u{2284}'), // ⊄
    (0xCC, '\u{2282}'), // ⊂
    (0xCD, '\u{2286}'), // ⊆
    (0xCE, '\u{2208}'), // ∈
    (0xCF, '\u{2209}'), // ∉
    (0xD0, '\u{2220}'), // ∠
    (0xD1, '\u{2207}'), // ∇
    (0xD2, '\u{00AE}'), // ®
    (0xD3, '\u{00A9}'), // ©
    (0xD4, '\u{2122}'), // ™
    (0xD5, '\u{220F}'), // ∏
    (0xD6, '\u{221A}'), // √
    (0xD7, '\u{22C5}'), // ⋅
    (0xD8, '\u{00AC}'), // ¬
    (0xD9, '\u{2227}'), // ∧
    (0xDA, '\u{2228}'), // ∨
    (0xDB, '\u{21D4}'), // ⇔
    (0xDC, '\u{21D0}'), // ⇐
    (0xDD, '\u{21D1}'), // ⇑
    (0xDE, '\u{21D2}'), // ⇒
    (0xDF, '\u{21D3}'), // ⇓
    (0xE0, '\u{25CA}'), // ◊
    (0xE1, '\u{2329}'), // 〈
    (0xE5, '\u{2211}'), // ∑
    (0xF1, '\u{232A}'), // 〉
    (0xF2, '\u{222B}'), // ∫
];

/// The character a Symbol-font code shows: `p` is π, `D` is Δ. Codes the encoding shares with
/// Latin-1 (digits, most punctuation) are themselves; so is anything beyond Latin-1, except the
/// private-use copy U+F020–U+F0FF that some programs write Symbol text as.
pub fn symbol_to_unicode(c: char) -> char {
    let code = match c as u32 {
        code @ 0xF020..=0xF0FF => code - 0xF000,
        code => code,
    };
    if code > 0xFF {
        return c;
    }
    SYMBOL_TABLE.iter().find(|(k, _)| *k as u32 == code).map_or(char::from_u32(code).unwrap_or(c), |&(_, u)| u)
}

/// The Symbol-font code that shows `c` (π → `p`), if the encoding has one that is not `c` itself.
pub fn unicode_to_symbol(c: char) -> Option<char> {
    // Δ, Ω and μ also have the sign forms Adobe's table maps them from.
    let c = match c {
        '\u{2206}' => 'Δ',
        '\u{2126}' => 'Ω',
        '\u{00B5}' => 'μ',
        c => c,
    };
    SYMBOL_TABLE.iter().find(|(_, u)| *u == c).map(|&(k, _)| k as char)
}

/// The text a span in `font` shows: Symbol text mapped to Unicode, anything else as it is.
pub fn display_text(font: Option<FontName>, text: &str) -> Cow<'_, str> {
    match font {
        Some(f) if f.is_symbol() => Cow::Owned(text.chars().map(symbol_to_unicode).collect()),
        _ => Cow::Borrowed(text),
    }
}

// ─── System fonts ────────────────────────────────────────────────────────────

/// The system's fonts, read once (on the first call; [`install`] starts it in the background).
#[cfg(not(target_arch = "wasm32"))]
pub fn system_database() -> &'static fontdb::Database {
    static DB: OnceLock<fontdb::Database> = OnceLock::new();
    DB.get_or_init(|| {
        let mut db = fontdb::Database::new();
        db.load_system_fonts();
        for data in ARIMO {
            for id in db.load_font_source(fontdb::Source::Binary(Arc::new(data))) {
                rename(&mut db, id, BUILT_IN);
            }
        }
        db
    })
}

/// Call the face `id` of `db` `family`, and nothing else.
#[cfg(not(target_arch = "wasm32"))]
fn rename(db: &mut fontdb::Database, id: fontdb::ID, family: &str) {
    if let Some(mut face) = db.face(id).cloned() {
        db.remove_face(id);
        face.families = vec![(family.to_owned(), fontdb::Language::English_UnitedStates)];
        db.push_face_info(face);
    }
}

/// The family in [`system_database`] of the font that comes with the library: Arimo, which has
/// Arial's metrics (see `scripts/drawing-fonts.py`), under a name no installed font has. It is on
/// no list of fonts and in no document.
pub(crate) const BUILT_IN: &str = "chembuilder-drawing";

#[cfg(not(target_arch = "wasm32"))]
const ARIMO: [&[u8]; 4] = [
    include_bytes!("../../assets/fonts/Arimo-Regular.ttf"),
    include_bytes!("../../assets/fonts/Arimo-Bold.ttf"),
    include_bytes!("../../assets/fonts/Arimo-Italic.ttf"),
    include_bytes!("../../assets/fonts/Arimo-BoldItalic.ttf"),
];

/// What a drawing's text that names no font is set in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum FontSet {
    /// The system's Arial or a font like it, else the library's own: the canvas.
    #[default]
    Standard,
    /// The library's own: a picture that is the same on every system.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    BuiltIn,
    /// As `Standard`, and tables in the font Office's own are in: the pictures for Office.
    #[cfg(windows)]
    Office,
}

thread_local!(static FONT_SET: std::cell::Cell<FontSet> = const { std::cell::Cell::new(FontSet::Standard) });

/// Run `f`, which lays a drawing out or writes it, with the fonts of `set`.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn with_fonts<R>(set: FontSet, f: impl FnOnce() -> R) -> R {
    struct Back(FontSet);
    impl Drop for Back {
        fn drop(&mut self) {
            FONT_SET.set(self.0);
        }
    }
    let _back = Back(FONT_SET.replace(set));
    f()
}

/// The families of the installed fonts, sorted case-insensitively, without duplicates. Always
/// includes [`SYMBOL`] (drawn from its encoding, installed or not). Empty on the web except for it.
pub fn system_families() -> &'static [String] {
    static FAMILIES: OnceLock<Vec<String>> = OnceLock::new();
    FAMILIES.get_or_init(|| {
        #[allow(unused_mut)]
        let mut names: Vec<String> = vec![SYMBOL.to_owned()];
        #[cfg(not(target_arch = "wasm32"))]
        for face in system_database().faces() {
            // The first family name is the English one, which is what documents store.
            if let Some((name, _)) = face.families.first().filter(|(name, _)| name != BUILT_IN) {
                names.push(name.clone());
            }
        }
        names.sort_by_key(|n| n.to_lowercase());
        names.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
        names
    })
}

/// Whether the system has a font of family `name` (case-insensitive). Symbol always counts.
pub fn is_installed(name: &str) -> bool {
    name.eq_ignore_ascii_case(SYMBOL)
        || (name == BUILT_IN && cfg!(not(target_arch = "wasm32")))
        || system_families().iter().any(|f| f.eq_ignore_ascii_case(name))
}

// ─── CJK UI font ─────────────────────────────────────────────────────────────

/// Simplified Chinese UI fonts: Windows, macOS, Linux.
const CJK_SC: [&str; 5] = ["Microsoft YaHei", "PingFang SC", "Noto Sans CJK SC", "Noto Sans SC", "Source Han Sans SC"];
/// Traditional Chinese UI fonts.
const CJK_TC: [&str; 5] =
    ["Microsoft JhengHei", "PingFang TC", "Noto Sans CJK TC", "Noto Sans TC", "Source Han Sans TC"];
/// Korean UI fonts.
const CJK_KR: [&str; 5] =
    ["Malgun Gothic", "Apple SD Gothic Neo", "Noto Sans CJK KR", "Noto Sans KR", "Source Han Sans KR"];
/// Japanese UI fonts.
const CJK_JP: [&str; 8] = [
    "Yu Gothic",
    "Meiryo",
    "MS Gothic",
    "Hiragino Sans",
    "Hiragino Kaku Gothic ProN",
    "Noto Sans CJK JP",
    "Noto Sans JP",
    "Source Han Sans JP",
];

/// The font data key [`add_cjk_ui_font`] installs its font under.
pub const CJK_UI_FONT: &str = "chembuilder-cjk-ui";

/// System font families with CJK glyphs, in the order to try for labels in `language`: for
/// Simplified Chinese, Traditional Chinese and Korean their own fonts first, then Japanese, then
/// the rest; Japanese fonts first for every other language.
pub fn cjk_ui_font_families(language: Language) -> Vec<&'static str> {
    let groups: [&[&'static str]; 4] = match language {
        Language::ZhHans => [&CJK_SC, &CJK_JP, &CJK_TC, &CJK_KR],
        Language::ZhHant => [&CJK_TC, &CJK_JP, &CJK_SC, &CJK_KR],
        Language::Ko => [&CJK_KR, &CJK_JP, &CJK_SC, &CJK_TC],
        _ => [&CJK_JP, &CJK_SC, &CJK_TC, &CJK_KR],
    };
    groups.concat()
}

/// Add the first installed font of [`cjk_ui_font_families`]`(language)` to `fonts` (as
/// [`CJK_UI_FONT`]), behind egui's own fonts so it draws only what they lack. Calling it again
/// replaces the font. Returns the family used; `None` (and `fonts` unchanged) when the system
/// has none of them, or on the web.
///
/// The first call reads the system's font list, which can take a moment. Then call
/// `ctx.set_fonts(fonts)`.
pub fn add_cjk_ui_font(fonts: &mut egui::FontDefinitions, language: Language) -> Option<&'static str> {
    #[cfg(not(target_arch = "wasm32"))]
    for family in cjk_ui_font_families(language) {
        if let Some(data) = system_font_data(family) {
            add_fallback_font(CJK_UI_FONT, data.clone());
            fonts.font_data.insert(CJK_UI_FONT.to_owned(), Arc::new(data));
            for list in [FontFamily::Proportional, FontFamily::Monospace] {
                let list = fonts.families.entry(list).or_default();
                list.retain(|f| f != CJK_UI_FONT);
                list.push(CJK_UI_FONT.to_owned());
            }
            return Some(family);
        }
    }
    #[cfg(target_arch = "wasm32")]
    let _ = (fonts, language);
    None
}

/// The name a face of `family` is set by in a [`FontName`]: the family alone for the regular one,
/// else with " Bold", " Italic" or " Bold Italic" after it, as the system names its faces.
pub fn styled_name(family: &str, bold: bool, italic: bool) -> String {
    format!("{family}{}{}", if bold { " Bold" } else { "" }, if italic { " Italic" } else { "" })
}

/// The font `name` without the style it names itself, and that style: bold Arial for "Arial
/// Bold", as ChemDraw calls it, whether or not the system has the font. A family of the system
/// that is called so ("Segoe UI Semibold") is no other's style.
pub(crate) fn unstyled_name(name: FontName) -> (FontName, bool, bool) {
    let full = name.as_str();
    let (rest, italic) = full.strip_suffix(" Italic").map_or((full, false), |r| (r, true));
    let (family, bold) = rest.strip_suffix(" Bold").map_or((rest, false), |r| (r, true));
    if !(bold || italic) || family.is_empty() || is_installed(full) {
        (name, false, false)
    } else {
        (FontName::new(family), bold, italic)
    }
}

/// The family and style (bold, italic) `name` stands for: what [`styled_name`] made it of. A name
/// that is a family of its own is that family, whatever it ends in.
pub fn split_styled_name(name: &str) -> (&str, bool, bool) {
    let (rest, italic) = name.strip_suffix(" Italic").map_or((name, false), |r| (r, true));
    let (family, bold) = rest.strip_suffix(" Bold").map_or((rest, false), |r| (r, true));
    if (bold || italic) && !is_installed(name) && is_installed(family) {
        (family, bold, italic)
    } else {
        (name, false, false)
    }
}

/// The family and style the font `name` is drawn in: its own ([`split_styled_name`]). Arial,
/// which is what a text without a font is in, is the picture's own font where it has one
/// ([`FontSet::BuiltIn`]), and on a system without it, as each of [`DRAWING_FONTS`], one like it.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn drawn_as(name: &str) -> (&str, bool, bool) {
    let (rest, italic) = name.strip_suffix(" Italic").map_or((name, false), |r| (r, true));
    let (family, bold) = rest.strip_suffix(" Bold").map_or((rest, false), |r| (r, true));
    let is = |f: &str| f.eq_ignore_ascii_case(family);
    if is(DRAWING_FONTS[0]) && FONT_SET.get() == FontSet::BuiltIn {
        (BUILT_IN, bold, italic)
    } else if DRAWING_FONTS.into_iter().any(is) && !is_installed(family) {
        let alike = DRAWING_FONTS.into_iter().find(|f| system_face(f, false, false).is_some());
        (alike.unwrap_or(BUILT_IN), bold, italic)
    } else {
        split_styled_name(name)
    }
}

/// The system's face of `family` in the style asked for, if it has that very one.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn system_face(family: &str, bold: bool, italic: bool) -> Option<fontdb::ID> {
    let db = system_database();
    let query = fontdb::Query {
        families: &[fontdb::Family::Name(family)],
        weight: if bold { fontdb::Weight::BOLD } else { fontdb::Weight::NORMAL },
        style: if italic { fontdb::Style::Italic } else { fontdb::Style::Normal },
        ..Default::default()
    };
    let id = db.query(&query)?;
    // `query` matches loosely; take the face only when it is the one asked for.
    let face = db.face(id)?;
    let named = face.families.iter().any(|(f, _)| f.eq_ignore_ascii_case(family));
    let styled = !(bold || italic)
        || (face.weight >= fontdb::Weight::SEMIBOLD) == bold && (face.style != fontdb::Style::Normal) == italic;
    (named && styled).then_some(id)
}

/// The fonts a drawing's text is set in where it names none: ChemDraw's Arial, else one with the
/// same metrics.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) const DRAWING_FONTS: [&str; 4] = ["Arial", "Liberation Sans", "Arimo", "Helvetica"];

/// The first of [`DRAWING_FONTS`] the system has, else the library's own ([`BUILT_IN`]). `None` on
/// the web, where a drawing's text is in egui's proportional font.
///
/// The unit tests draw as such a system does, so that what they pin is the same on every machine;
/// [`tests::with_drawing_font`] sets the system's.
pub fn drawing_font() -> Option<FontName> {
    if FONT_SET.get() == FontSet::BuiltIn {
        return Some(FontName::new(BUILT_IN));
    }
    #[cfg(test)]
    return tests::DRAWING_FONT.get();
    #[cfg(not(test))]
    system_drawing_font()
}

/// [`drawing_font`], looked up once.
#[cfg_attr(test, allow(dead_code))]
fn system_drawing_font() -> Option<FontName> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        static FONT: OnceLock<Option<FontName>> = OnceLock::new();
        *FONT.get_or_init(|| {
            first_drawing_font(|f| system_face(f, false, false).is_some()).or_else(|| Some(FontName::new(BUILT_IN)))
        })
    }
    #[cfg(target_arch = "wasm32")]
    None
}

#[cfg(not(target_arch = "wasm32"))]
fn first_drawing_font(installed: impl Fn(&str) -> bool) -> Option<FontName> {
    DRAWING_FONTS.into_iter().find(|f| installed(f)).map(FontName::new)
}

/// The font a reaction table of the editor's own is set in: the drawing's, whose digits are all as
/// wide, so that numbers line up. In the pictures for Office, [`OFFICE_TABLE_FONT`] where the
/// system has it.
pub fn table_font() -> Option<FontName> {
    let standard = drawing_font();
    #[cfg(windows)]
    if FONT_SET.get() == FontSet::Office && standard.is_some() && is_installed(OFFICE_TABLE_FONT) {
        return Some(FontName::new(OFFICE_TABLE_FONT));
    }
    standard
}

#[cfg(windows)]
const OFFICE_TABLE_FONT: &str = "Segoe UI";

/// The egui family of a drawing's text that names no font ([`drawing_font`]). The program's own
/// texts (menus, panels) are not a drawing's: they stay in the host's fonts.
pub fn drawing_family() -> FontFamily {
    drawing_font().map_or(FontFamily::Proportional, |f| FontFamily::Name(f.as_str().into()))
}

/// A bold or italic face of a font ([`styled_face`]).
#[cfg(not(target_arch = "wasm32"))]
pub(crate) struct StyledFace {
    /// What the face is set by ([`styled_name`]). Only for drawing: a document keeps the font's
    /// own name and its bold and italic.
    pub name: FontName,
    /// Whether the face is bold itself, so that it is not struck twice.
    pub bold: bool,
    /// Whether the face is italic itself, so that it is not slanted again.
    pub italic: bool,
    chars: HashSet<char>,
}

#[cfg(not(target_arch = "wasm32"))]
impl StyledFace {
    /// Whether the face has `c`. What it lacks comes from a fallback font, which is neither bold
    /// nor italic.
    pub fn has(&self, c: char) -> bool {
        self.chars.contains(&c)
    }
}

/// The face the system has of `font` in the style asked for; for bold italic without one, the
/// bold one. `None` for a font without one. Looked up once for each font.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn styled_face(font: FontName, bold: bool, italic: bool) -> Option<Arc<StyledFace>> {
    type Cache = Mutex<std::collections::HashMap<(FontName, bool, bool), Option<Arc<StyledFace>>>>;
    static CACHE: OnceLock<Cache> = OnceLock::new();
    // The name may say a style itself ("Arial Bold").
    let (family, named_bold, named_italic) = drawn_as(font.as_str());
    let (bold, italic) = (bold || named_bold, italic || named_italic);
    let key = (FontName::new(family), bold, italic);
    let cache = CACHE.get_or_init(Default::default);
    if let Some(found) = cache.lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
        return found.clone();
    }
    let wanted: &[bool] = if bold && italic { &[true, false] } else { &[italic] };
    let found = wanted.iter().find_map(|&italic| {
        let id = system_face(family, bold, italic)?;
        let mut chars = HashSet::new();
        system_database().with_face_data(id, |bytes, index| {
            let face = ttf_parser::Face::parse(bytes, index).ok()?;
            for table in face.tables().cmap?.subtables.into_iter().filter(|t| t.is_unicode()) {
                table.codepoints(|c| chars.extend(char::from_u32(c).filter(|&c| face.glyph_index(c).is_some())));
            }
            Some(())
        })??;
        let name = FontName::new(&styled_name(family, bold, italic));
        Some(Arc::new(StyledFace { name, bold, italic, chars }))
    });
    cache.lock().unwrap_or_else(|e| e.into_inner()).insert(key, found.clone());
    found
}

/// Fonts that named families fall back on after egui's own ([`add_fallback_font`]).
static FALLBACKS: Mutex<Vec<(String, FontData)>> = Mutex::new(Vec::new());

/// What finds a font for a character none of the others has ([`set_fallback_provider`]).
static FALLBACK_PROVIDER: Mutex<Option<Arc<dyn FontProvider>>> = Mutex::new(None);

/// Draw with `data` what a named font, or a drawing's standard font, and egui's own fonts lack
/// (Japanese, say): on the canvas, in the pictures, and in their layout. `FontDefinitions` does
/// this only for its own families, so a host that adds a font there for its texts adds it here
/// too, before `ctx.set_fonts`. A font added under the same `name` replaces the one before.
/// [`add_cjk_ui_font`] calls this.
pub fn add_fallback_font(name: &str, data: FontData) {
    let mut fonts = FALLBACKS.lock().unwrap_or_else(|e| e.into_inner());
    fonts.retain(|(n, _)| n != name);
    fonts.push((name.to_owned(), data));
    drop(fonts);
    #[cfg(not(target_arch = "wasm32"))]
    stand_in::forget();
}

/// Find a font for what all of these lack with `provider`, in the pictures: a host that has one in
/// its context (the system's fallback fonts) gives it here too, or such a character is laid out in
/// a picture as wide as a box.
pub fn set_fallback_provider(provider: Arc<dyn FontProvider>) {
    *FALLBACK_PROVIDER.lock().unwrap_or_else(|e| e.into_inner()) = Some(provider);
    #[cfg(not(target_arch = "wasm32"))]
    stand_in::forget();
}

/// How far down, in font sizes, `font` has to go for its baseline to be that of `main`, on whose
/// line egui centres it.
#[cfg(not(target_arch = "wasm32"))]
fn baseline_shift(main: &FontData, font: &FontData) -> Option<f32> {
    let metrics = |data: &FontData| {
        let face = ttf_parser::Face::parse(data.bytes(), data.index).ok()?;
        let em = f32::from(face.units_per_em());
        let [up, down, gap] = [face.ascender(), face.descender(), face.line_gap()].map(|v| f32::from(v) / em);
        Some((up, up - down + gap))
    };
    let ((main_up, main_line), (up, line)) = (metrics(main)?, metrics(font)?);
    Some(main_up - (up + 0.5 * (main_line - line)))
}

/// The face the system font `name` stands for ([`split_styled_name`]), loaded once and shared.
#[cfg(not(target_arch = "wasm32"))]
fn system_font_data(name: &str) -> Option<FontData> {
    type Cache = Mutex<std::collections::HashMap<String, Option<FontData>>>;
    static CACHE: OnceLock<Cache> = OnceLock::new();
    let (family, bold, italic) = drawn_as(name);
    let key = styled_name(family, bold, italic).to_lowercase();
    let cache = CACHE.get_or_init(Default::default);
    if let Some(found) = cache.lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
        return found.clone();
    }
    let db = system_database();
    let data = system_face(family, bold, italic).and_then(|id| {
        db.with_face_data(id, |bytes, index| {
            let mut data = FontData::from_owned(bytes.to_vec());
            data.index = index;
            data
        })
    });
    cache.lock().unwrap_or_else(|e| e.into_inner()).insert(key, data.clone());
    data
}

/// An egui [`FontProvider`] for [`FontFamily::Name`] families: the system font of that name,
/// then egui's default proportional fonts as fallbacks. See the [module docs](self).
#[derive(Debug, Default)]
pub struct SystemFontProvider;

impl FontProvider for SystemFontProvider {
    fn fonts_for_family(&self, family: &FontFamily) -> Vec<FontInsert> {
        let FontFamily::Name(name) = family else { return Vec::new() };
        let to_family = |priority| vec![InsertFontFamily { family: family.clone(), priority }];
        let mut out = Vec::new();
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(data) = system_font_data(name) {
            out.push(FontInsert::new(
                &format!("system:{}", name.to_lowercase()),
                data,
                to_family(FontPriority::Highest),
            ));
        }
        #[cfg(target_arch = "wasm32")]
        let _ = name;
        // egui's own fonts after it (or instead of it), under the names egui installs them by,
        // so they are the faces already loaded.
        let defaults = egui::FontDefinitions::default();
        for font in defaults.families.get(&FontFamily::Proportional).into_iter().flatten() {
            if let Some(data) = defaults.font_data.get(font) {
                out.push(FontInsert::new(font, (**data).clone(), to_family(FontPriority::Lowest)));
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        let main = out.first().map(|font| font.data.clone());
        for (fallback, data) in FALLBACKS.lock().unwrap_or_else(|e| e.into_inner()).iter() {
            #[allow(unused_mut)]
            let (mut key, mut data) = (fallback.clone(), data.clone());
            #[cfg(not(target_arch = "wasm32"))]
            if let Some(shift) = main.as_ref().and_then(|main| baseline_shift(main, &data)) {
                data.tweak.y_offset_factor += shift;
                // egui keeps one font a name, and the shift is this family's.
                key = format!("{key}:{name}");
            }
            out.push(FontInsert::new(&key, data, to_family(FontPriority::Lowest)));
        }
        out
    }
}

/// Add [`SystemFontProvider`] to `ctx` (once; later calls do nothing), and start reading the
/// system's font list in the background so the first named font or font menu does not wait.
pub fn install(ctx: &egui::Context) {
    let id = egui::Id::unique("chembuilder_system_font_provider");
    if ctx.data(|d| d.get_temp::<bool>(id)).unwrap_or(false) {
        return;
    }
    ctx.data_mut(|d| d.insert_temp(id, true));
    ctx.add_font_provider(Arc::new(SystemFontProvider));
    #[cfg(not(target_arch = "wasm32"))]
    std::thread::spawn(|| {
        system_families();
    });
}

/// A standalone egui font stack (egui's default fonts) that also draws named system fonts, for
/// laying text out away from a context (the image exports).
pub fn standalone_fonts() -> egui::epaint::text::Fonts {
    egui::epaint::text::Fonts::new(egui::epaint::text::TextOptions::default(), egui::FontDefinitions::default())
        .with_font_providers(
            std::iter::once(Arc::new(SystemFontProvider) as Arc<dyn FontProvider>)
                .chain(FALLBACK_PROVIDER.lock().unwrap_or_else(|e| e.into_inner()).clone())
                .collect(),
        )
}

/// The font a picture draws a character in that the text's own font lacks: the one egui lays it
/// out in, so that it is as wide as its place. A renderer left to itself takes any font that has
/// the character.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) mod stand_in {
    use super::*;
    use std::collections::HashMap;

    /// A font that stands in for others.
    pub(crate) struct StandIn {
        /// What [`database`] calls it.
        pub key: String,
        /// Its own name, for a program that may have it installed.
        pub family: String,
        data: FontData,
    }

    impl StandIn {
        fn new(name: &str, data: &FontData) -> Self {
            let mut db = fontdb::Database::new();
            db.load_font_source(fontdb::Source::Binary(data.font.clone()));
            let face = db.faces().find(|f| f.index == data.index);
            let family = face.and_then(|f| f.families.first()).map_or_else(String::new, |(name, _)| name.clone());
            Self { key: format!("stand-in:{name}"), family, data: data.clone() }
        }

        fn has(&self, c: char) -> bool {
            ttf_parser::Face::parse(self.data.bytes(), self.data.index).is_ok_and(|face| face.glyph_index(c).is_some())
        }
    }

    #[derive(Default)]
    struct Known {
        /// egui's own fonts and [`FALLBACKS`], in egui's order, then what the provider has found.
        fonts: Vec<Arc<StandIn>>,
        listed: bool,
        of: HashMap<(FontName, char), Option<Arc<StandIn>>>,
        database: Option<Arc<fontdb::Database>>,
    }

    static KNOWN: Mutex<Option<Known>> = Mutex::new(None);

    /// The fonts have changed.
    pub(super) fn forget() {
        *KNOWN.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    impl Known {
        fn list(&mut self) {
            if std::mem::replace(&mut self.listed, true) {
                return;
            }
            let defaults = egui::FontDefinitions::default();
            for name in defaults.families.get(&FontFamily::Proportional).into_iter().flatten() {
                if let Some(data) = defaults.font_data.get(name) {
                    self.fonts.push(Arc::new(StandIn::new(name, data)));
                }
            }
            for (name, data) in FALLBACKS.lock().unwrap_or_else(|e| e.into_inner()).iter() {
                self.fonts.push(Arc::new(StandIn::new(name, data)));
            }
        }

        fn find(&mut self, font: FontName, c: char) -> Option<Arc<StandIn>> {
            self.list();
            let (family, bold, italic) = drawn_as(font.as_str());
            if let Some(id) = system_face(family, bold, italic) {
                let has = |bytes: &[u8], index| {
                    ttf_parser::Face::parse(bytes, index).is_ok_and(|face| face.glyph_index(c).is_some())
                };
                if system_database().with_face_data(id, has)? {
                    return None;
                }
            } else if self.fonts.first().is_some_and(|f| f.has(c)) {
                return None; // egui's font is this one's already
            }
            if let Some(found) = self.fonts.iter().find(|f| f.has(c)) {
                return Some(found.clone());
            }
            let provider = FALLBACK_PROVIDER.lock().unwrap_or_else(|e| e.into_inner()).clone()?;
            let mut utf8 = [0; 4];
            let request = egui::epaint::text::FallbackRequest {
                cluster: c.encode_utf8(&mut utf8),
                family: &FontFamily::Name(font.as_str().into()),
            };
            let insert = provider.font_for(&request)?;
            let found = Arc::new(StandIn::new(&insert.name, &insert.data));
            self.fonts.push(found.clone());
            self.database = None;
            Some(found)
        }
    }

    /// The font that stands in for `font` (a drawing's own when `None`) at `c`; `None` when none
    /// has to, or none has it.
    pub(crate) fn of(font: Option<FontName>, c: char) -> Option<Arc<StandIn>> {
        let font = font.or_else(drawing_font)?;
        if c.is_whitespace() || c.is_control() {
            return None;
        }
        // Arial is another font in another set.
        let (family, bold, italic) = drawn_as(font.as_str());
        let key = (FontName::new(&styled_name(family, bold, italic)), c);
        let mut known = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
        let known = known.get_or_insert_default();
        if let Some(found) = known.of.get(&key) {
            return found.clone();
        }
        let found = known.find(font, c);
        known.of.insert(key, found.clone());
        found
    }

    /// The system's fonts, egui's own under its own name, and those that stand in under their
    /// keys: all that a picture's text is drawn in.
    pub(crate) fn database() -> Arc<fontdb::Database> {
        let mut known = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
        let known = known.get_or_insert_default();
        known.list();
        if let Some(db) = &known.database {
            return db.clone();
        }
        let mut db = system_database().clone();
        for (i, font) in known.fonts.iter().enumerate() {
            let load = |db: &mut fontdb::Database| db.load_font_source(fontdb::Source::Binary(font.data.font.clone()));
            if i == 0 {
                load(&mut db);
            }
            for id in load(&mut db) {
                if db.face(id).is_some_and(|face| face.index == font.data.index) {
                    rename(&mut db, id, &font.key);
                } else {
                    db.remove_face(id);
                }
            }
        }
        let db = Arc::new(db);
        known.database = Some(db.clone());
        db
    }

    /// The name of egui's own proportional font.
    pub(crate) fn egui_family() -> &'static str {
        static FAMILY: OnceLock<String> = OnceLock::new();
        FAMILY.get_or_init(|| {
            let mut known = Known::default();
            known.list();
            let first = known.fonts.first().map(|f| f.family.clone());
            first.filter(|f| !f.is_empty()).unwrap_or_else(|| "sans-serif".into())
        })
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    thread_local! {
        /// What [`drawing_font`] is on this thread.
        pub(super) static DRAWING_FONT: std::cell::Cell<Option<FontName>> = const { std::cell::Cell::new(None) };
    }

    /// Run `f` with the drawings' standard font the system has, as the program does; `None`
    /// where it has none.
    pub(crate) fn with_drawing_font<R>(f: impl FnOnce(FontName) -> R) -> Option<R> {
        let font = system_drawing_font()?;
        DRAWING_FONT.set(Some(font));
        let result = f(font);
        DRAWING_FONT.set(None);
        Some(result)
    }

    #[test]
    fn drawings_are_in_arial_or_a_font_like_it() {
        let pick = |installed: &[&str]| first_drawing_font(|f| installed.contains(&f)).map(|f| f.as_str());
        assert_eq!(pick(&["Helvetica", "Arimo", "Liberation Sans", "Arial"]), Some("Arial"));
        assert_eq!(pick(&["Arimo", "Liberation Sans"]), Some("Liberation Sans"));
        assert_eq!(pick(&["Helvetica", "Arimo"]), Some("Arimo"));
        assert_eq!(pick(&["Helvetica"]), Some("Helvetica"));
        assert_eq!(pick(&["Ubuntu", "DejaVu Sans"]), None);
        assert_eq!(drawing_family(), FontFamily::Proportional, "without one, egui's own font");
        with_drawing_font(|f| assert_eq!(drawing_family(), FontFamily::Name(f.as_str().into())));
    }

    /// The program's own texts are not a drawing's.
    #[test]
    fn the_programs_own_font_stays() {
        let size = |fonts: &mut egui::epaint::text::Fonts| {
            let id = egui::FontId::proportional(14.0);
            let job = egui::text::LayoutJob::simple("Menu".into(), id, egui::Color32::BLACK, f32::INFINITY);
            fonts.with_pixels_per_point(1.0).layout_job(job).rect
        };
        let mut plain = egui::epaint::text::Fonts::new(Default::default(), egui::FontDefinitions::default());
        with_drawing_font(|_| assert_eq!(size(&mut standalone_fonts()), size(&mut plain)));
    }

    #[test]
    fn cjk_fonts_follow_the_language() {
        assert_eq!(cjk_ui_font_families(Language::ZhHans)[0], "Microsoft YaHei");
        assert_eq!(cjk_ui_font_families(Language::ZhHant)[0], "Microsoft JhengHei");
        assert_eq!(cjk_ui_font_families(Language::Ko)[0], "Malgun Gothic");
        for language in [Language::Ja, Language::En, Language::De] {
            assert_eq!(cjk_ui_font_families(language)[0], "Yu Gothic", "Japanese first, as before");
        }
        // Every language falls back to a Japanese font after its own.
        let sc = cjk_ui_font_families(Language::ZhHans);
        assert_eq!(sc[CJK_SC.len()], "Yu Gothic");
        assert!(sc.contains(&"PingFang SC") && sc.contains(&"Noto Sans CJK SC"));
        assert_eq!(sc.len(), CJK_SC.len() + CJK_TC.len() + CJK_KR.len() + CJK_JP.len());
    }

    #[test]
    fn a_cjk_font_is_added_behind_eguis_once() {
        let mut fonts = egui::FontDefinitions::default();
        let before = fonts.families[&FontFamily::Proportional].clone();
        match add_cjk_ui_font(&mut fonts, Language::Ko) {
            Some(_) => {
                add_cjk_ui_font(&mut fonts, Language::ZhHans);
                let after = &fonts.families[&FontFamily::Proportional];
                assert_eq!(after[..before.len()], before[..], "egui's fonts first");
                assert_eq!(after.iter().filter(|f| *f == CJK_UI_FONT).count(), 1);
                assert_eq!(after.last().map(String::as_str), Some(CJK_UI_FONT));
            }
            // A system without CJK fonts: nothing changes.
            None => assert_eq!(fonts.families[&FontFamily::Proportional], before),
        }
    }

    #[test]
    fn names_are_interned_and_compare_by_content() {
        let a = FontName::new("Times New Roman");
        let b = FontName::new(" Times New Roman ");
        assert_eq!(a, b);
        assert!(std::ptr::eq(a.as_str(), b.as_str()));
        assert!(FontName::new("symbol").is_symbol());
        assert!(!a.is_symbol());
        let json = serde_json::to_string(&a).unwrap();
        assert_eq!(json, "\"Times New Roman\"");
        assert_eq!(serde_json::from_str::<FontName>(&json).unwrap(), a);
    }

    #[test]
    fn symbol_ascii_is_greek() {
        let shown: String = "pabgDmWS".chars().map(symbol_to_unicode).collect();
        assert_eq!(shown, "παβγΔμΩΣ");
        // Digits, brackets and spaces are themselves; so is anything already Unicode.
        assert_eq!(symbol_to_unicode('2'), '2');
        assert_eq!(symbol_to_unicode('('), '(');
        assert_eq!(symbol_to_unicode('π'), 'π');
        // The private-use copy some programs write.
        assert_eq!(symbol_to_unicode('\u{F070}'), 'π');
        // Latin-1 codes of the upper half.
        assert_eq!(symbol_to_unicode('\u{B0}'), '°');
        assert_eq!(symbol_to_unicode('\u{AE}'), '→');
        assert_eq!(display_text(Some(FontName::symbol()), "a-D"), "α\u{2212}Δ");
        assert_eq!(display_text(Some(FontName::new("Arial")), "a"), "a");
    }

    #[test]
    fn unicode_maps_back_to_symbol_codes() {
        for (code, _) in SYMBOL_TABLE {
            let c = *code as char;
            assert_eq!(unicode_to_symbol(symbol_to_unicode(c)), Some(c), "{c:?}");
        }
        assert_eq!(unicode_to_symbol('µ'), Some('m'));
        assert_eq!(unicode_to_symbol('x'), None);
    }

    #[test]
    fn provider_falls_back_to_egui_fonts_for_unknown_names() {
        let fonts = SystemFontProvider.fonts_for_family(&FontFamily::Name("No Such Font 12345".into()));
        assert!(!fonts.is_empty(), "the default fonts stand in");
        assert!(fonts.iter().all(|f| !f.name.starts_with("system:")));
        assert!(SystemFontProvider.fonts_for_family(&FontFamily::Proportional).is_empty());
    }

    #[test]
    fn standalone_fonts_lay_out_a_named_family() {
        let mut fonts = standalone_fonts();
        let mut view = fonts.with_pixels_per_point(1.0);
        let galley = view.layout_no_wrap(
            "Abc".into(),
            egui::FontId::new(14.0, FontFamily::Name("No Such Font 12345".into())),
            egui::Color32::BLACK,
        );
        assert!(galley.rect.width() > 10.0);
    }
}
