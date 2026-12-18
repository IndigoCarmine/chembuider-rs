//! Windows clipboard publishing. Like ChemDraw, a copy puts several formats on the clipboard
//! at once (OLE object, EMF, PNG/DIB, CDX and our own JSON under a private format), so the
//! structure pastes into ChemDraw and Office and round-trips for in-app paste.

#![cfg(windows)]

use clipboard_win::{Clipboard, raw, register_format};

/// Standard Windows clipboard format ids.
const CF_DIB: u32 = 8;
const CF_UNICODETEXT: u32 = 13;
const CF_ENHMETAFILE: u32 = 14;

#[link(name = "user32")]
unsafe extern "system" {
    fn SetClipboardData(format: u32, hmem: isize) -> isize;
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn DeleteEnhMetaFile(h: isize) -> i32;
}

/// An HENHMETAFILE this process still owns (as made by
/// [`molecule_to_emf_styled`](crate::molecule::image::molecule_to_emf_styled)): deleted on drop
/// unless [`set_on_clipboard`](Self::set_on_clipboard) hands it to the system, so a copy that
/// fails part-way does not leak a GDI object.
pub(crate) struct OwnedEmf(isize);

impl OwnedEmf {
    /// Take ownership of the metafile `handle`.
    pub(crate) fn new(handle: isize) -> Self {
        Self(handle)
    }

    /// Put the metafile on the open clipboard as CF_ENHMETAFILE. On success the clipboard owns
    /// the handle; on failure it is deleted here.
    fn set_on_clipboard(self) -> Result<(), String> {
        if unsafe { SetClipboardData(CF_ENHMETAFILE, self.0) } == 0 {
            return Err("set CF_ENHMETAFILE failed".to_string());
        }
        std::mem::forget(self);
        Ok(())
    }
}

impl Drop for OwnedEmf {
    fn drop(&mut self) {
        unsafe { DeleteEnhMetaFile(self.0) };
    }
}

/// Publish a copy with several flavors in one clipboard session (none clobbers another).
/// Order matters: apps pick by clipboard-enumeration order, so the OLE object goes first.
/// For OLE embedding, "Object Descriptor" + "Embed Source" must both be present.
pub fn set_clipboard(
    text: &str,
    emf: Option<OwnedEmf>,
    png: Option<&[u8]>,
    dib: Option<&[u8]>,
    cdx: Option<&[u8]>,
    embed: Option<&[u8]>,
    object_descriptor: Option<&[u8]>,
) -> Result<(), String> {
    let _clip = Clipboard::new_attempts(10).map_err(|e| format!("open clipboard: {e}"))?;
    raw::empty().map_err(|e| format!("empty clipboard: {e}"))?;

    let set_named = |name: &str, bytes: &[u8]| -> Result<(), String> {
        if let Some(format) = register_format(name) {
            raw::set_without_clear(format.get(), bytes).map_err(|e| format!("set {name}: {e}"))?;
        }
        Ok(())
    };

    // 1) OLE object first, so a plain paste embeds an editable ChemDraw object.
    if let (Some(od), Some(em)) = (object_descriptor, embed) {
        set_named("Object Descriptor", od)?;
        set_named("Embed Source", em)?;
        set_named("Native", em)?; // ChemDraw also exposes the same compound doc as "Native"
    }
    // 2) Enhanced metafile (vector picture / OLE presentation). The clipboard takes ownership
    //    of the HENHMETAFILE handle; an earlier return drops (deletes) it.
    if let Some(emf) = emf {
        emf.set_on_clipboard()?;
    }
    // 3) Raster images.
    if let Some(bytes) = png {
        set_named("PNG", bytes)?;
    }
    if let Some(bytes) = dib {
        raw::set_without_clear(CF_DIB, bytes).map_err(|e| format!("set image: {e}"))?;
    }
    // 4) ChemDraw native CDX.
    if let Some(bytes) = cdx {
        set_named("ChemDraw Interchange Format", bytes)?;
    }
    // 5) Our JSON under a private format, not CF_UNICODETEXT: with any text format on the
    //    clipboard, PowerPoint/Word paste the text instead of the picture.
    set_named(APP_FORMAT, text.as_bytes())?;
    let _ = CF_UNICODETEXT;
    Ok(())
}

/// Private clipboard format carrying our own JSON structure (in-app copy/paste fidelity).
pub const APP_FORMAT: &str = "ChemBuilder Molecule";

/// Read CDX bytes from the clipboard's "ChemDraw Interchange Format", if present
/// (e.g. after copying a structure in ChemDraw).
pub fn read_cdx() -> Option<Vec<u8>> {
    let _clip = Clipboard::new_attempts(10).ok()?;
    let format = register_format("ChemDraw Interchange Format")?;
    let mut out = Vec::new();
    raw::get_vec(format.get(), &mut out).ok()?;
    (!out.is_empty()).then_some(out)
}

/// Read Unicode text (CF_UNICODETEXT) from the clipboard, if any.
pub fn read_text() -> Option<String> {
    clipboard_win::get_clipboard_string().ok()
}

/// Read our private "ChemBuilder Molecule" JSON, if present (for in-app paste).
pub fn read_app_format() -> Option<String> {
    let _clip = Clipboard::new_attempts(10).ok()?;
    let format = register_format(APP_FORMAT)?;
    let mut out = Vec::new();
    raw::get_vec(format.get(), &mut out).ok()?;
    String::from_utf8(out).ok().filter(|s| !s.is_empty())
}

#[cfg(test)]
mod tests {
    use super::OwnedEmf;
    use crate::molecule::Molecule;
    use crate::molecule::image::molecule_to_emf;

    #[link(name = "gdi32")]
    unsafe extern "system" {
        fn GetEnhMetaFileBits(h: isize, size: u32, data: *mut u8) -> u32;
    }

    /// Whether `h` is still a live metafile handle (GDI answers 0 for a deleted one).
    fn is_live(h: isize) -> bool {
        let size = unsafe { GetEnhMetaFileBits(h, 0, std::ptr::null_mut()) };
        size != 0
    }

    fn sample_emf() -> isize {
        let mut mol = Molecule::default();
        mol.add_text([0.0, 0.0], "x");
        molecule_to_emf(&mol).expect("an EMF of the text")
    }

    /// A metafile that never reaches the clipboard is deleted when its guard drops.
    #[test]
    fn owned_emf_frees_on_drop() {
        let h = sample_emf();
        assert!(is_live(h));
        drop(OwnedEmf::new(h));
        assert!(!is_live(h), "the guard deletes the metafile");
    }

    /// A failed hand-off (no clipboard is open on this thread, so SetClipboardData fails) still
    /// deletes the metafile, and leaves the clipboard alone.
    #[test]
    fn owned_emf_frees_when_set_fails() {
        let h = sample_emf();
        assert!(OwnedEmf::new(h).set_on_clipboard().is_err());
        assert!(!is_live(h), "a failed hand-off deletes the metafile");
    }

    /// Diagnostic: does set_clipboard actually publish all formats? (overwrites the clipboard)
    ///   cargo test set_then_read_clipboard -- --ignored --nocapture
    #[test]
    #[ignore = "overwrites the clipboard"]
    fn set_then_read_clipboard() {
        let cdx = b"VjCD0100example-cdx".to_vec();
        let r = super::set_clipboard(
            "chembuilder-mol:{}",
            None,
            Some(b"pngdata"),
            Some(b"dibdata"),
            Some(&cdx),
            Some(b"embeddata"),
            Some(b"oddata"),
        );
        eprintln!("set_clipboard -> {r:?}");
        eprintln!("read_cdx -> {:?} bytes", super::read_cdx().map(|b| b.len()));
        eprintln!("read_app_format -> {:?}", super::read_app_format());
        eprintln!("read_text -> {:?}", super::read_text());
    }

    /// Diagnostic: read the LIVE clipboard. Copy in ChemDraw first, then run:
    ///   cargo test read_live_clipboard -- --ignored --nocapture
    #[test]
    #[ignore = "reads the live clipboard"]
    fn read_live_clipboard() {
        match super::read_cdx() {
            Some(b) => eprintln!("read_cdx: {} bytes, magic={:?}", b.len(), b.get(0..8)),
            None => eprintln!("read_cdx: None"),
        }
        match super::read_text() {
            Some(t) => eprintln!("read_text: {} chars: {:?}", t.len(), &t[..t.len().min(60)]),
            None => eprintln!("read_text: None"),
        }
    }
}
