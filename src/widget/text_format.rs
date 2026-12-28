//! Formatting page text: fonts, sizes, bold/italic, sub/superscripts and ChemDraw's Symbol font,
//! for a host's format bar and the text box's own shortcut (Ctrl+G toggles Symbol).
//!
//! A change ([`FormatChange`]) goes to, in this order:
//! - the open text box: its selected characters, or its whole text. With nothing selected,
//!   toggling Symbol instead switches *Symbol typing* (typing `p` gives π);
//! - otherwise every selected page text, whole, in one undo step. Bold, italic, font and size
//!   also go to the selected atoms' labels, whole
//!   ([`Atom::label_style`](crate::molecule::Atom::label_style)); `None` puts a label back in the
//!   document's ([`StyleConfig::label_size`](crate::config::StyleConfig::label_size)). Symbol and
//!   sub/superscript leave labels alone (a label's scripts are its formula's).
//!
//! Font, size, bold and italic changes also become the style of new texts
//! ([`ChemStructEditor::new_text_style`]), except on a selection of labels alone, where the
//! change is the labels' only.
//!
//! The text box holds markup, so formatting rewrites it ([`RichText::to_compact_markup`]) line
//! by line, so no group spans a line break, and keeps the selection over the same characters.

use std::ops::Range;

use super::ChemStructEditor;
use super::fonts::{self, FontName};
use super::rich_text::{RichText, Script, SpanStyle};
use crate::molecule::depict::{atom_label, should_show_label};
use crate::molecule::lookup::MolIndex;
use crate::molecule::{LabelStyle, PageObject, TextAlign};

/// The format of the text the user is working on: the first selected character's style (or the
/// one before the cursor), or the style of new text when nothing is being edited.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct TextFormat {
    pub style: SpanStyle,
    /// Whether Symbol typing is on in the text box.
    pub symbol_typing: bool,
    /// What a change would apply to.
    pub target: FormatTarget,
    /// How many selected atoms' labels bold, italic, the font and the size would go to as well
    /// (none while the text box is open); see [`ChemStructEditor::selected_label_styles`].
    pub labels: usize,
}

/// What [`ChemStructEditor::apply_text_format`] would change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FormatTarget {
    /// Only the style of new texts; or, when [`TextFormat::labels`] is not 0 (atoms' labels
    /// selected and no text), only those labels.
    #[default]
    NewText,
    /// The text box's selection (or its whole text when nothing is selected).
    Editing { selection: bool },
    /// The selected page texts (this many).
    Selected(usize),
}

/// One formatting change.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FormatChange {
    /// Set in this font (`None`: the base font).
    Font(Option<FontName>),
    /// At this size in points (`None`: the base size).
    Size(Option<f32>),
    Bold(bool),
    Italic(bool),
    Script(Script),
    /// In Symbol (true) or back in the base font (false); with nothing selected in the text box,
    /// Symbol typing on or off.
    Symbol(bool),
}

/// The characters `text` holds once its font goes from `from` to `to`, keeping how they look:
/// Greek typed as Unicode becomes Symbol's ASCII going into Symbol, and Symbol's ASCII becomes
/// the Greek it showed coming out of it.
fn convert_font_text(text: &str, from: Option<FontName>, to: Option<FontName>) -> String {
    let (was, is) = (from.is_some_and(|f| f.is_symbol()), to.is_some_and(|f| f.is_symbol()));
    match (was, is) {
        (false, true) => text.chars().map(|c| fonts::unicode_to_symbol(c).unwrap_or(c)).collect(),
        (true, false) => text.chars().map(fonts::symbol_to_unicode).collect(),
        _ => text.to_owned(),
    }
}

/// `font` once its text is no longer bold, or italic (`change`): "Arial Bold", ChemDraw's name
/// for a face, is bold whatever the text's own style is, so it goes back to Arial (`None`, the
/// base font). `None` for a change that leaves the font alone.
fn font_without(font: FontName, change: FormatChange) -> Option<Option<FontName>> {
    let (family, bold, italic) = fonts::unstyled_name(font);
    let keep = match change {
        FormatChange::Bold(false) if bold => italic.then_some("Italic"),
        FormatChange::Italic(false) if italic => bold.then_some("Bold"),
        _ => return None,
    };
    Some(match keep {
        Some(style) => Some(FontName::new(&format!("{} {style}", family.as_str()))),
        None => Some(family).filter(|f| !f.as_str().eq_ignore_ascii_case("Arial")),
    })
}

/// `style`, bold or italic too when its font is a face that is.
fn with_named_style(mut style: SpanStyle) -> SpanStyle {
    if let Some(font) = style.font {
        let (_, bold, italic) = fonts::unstyled_name(font);
        style.bold |= bold;
        style.italic |= italic;
    }
    style
}

/// `rich` with `change` applied to the characters in `range`. A font change leaves Symbol
/// text in Symbol (as ChemDraw keeps Greek Greek when a caption's font changes); only
/// [`FormatChange::Symbol`] or choosing Symbol itself moves text in or out of it.
pub fn apply_to(rich: &RichText, range: Range<usize>, change: FormatChange) -> RichText {
    rich.map_range(range, |text, style| {
        if let Some(font) = style.font.and_then(|f| font_without(f, change)) {
            style.font = font;
        }
        let font = match change {
            FormatChange::Font(f) if style.is_symbol() && !f.is_some_and(|f| f.is_symbol()) => None,
            FormatChange::Font(f) => Some(f),
            FormatChange::Symbol(true) => Some(Some(FontName::symbol())),
            FormatChange::Symbol(false) if style.is_symbol() => Some(None),
            _ => None,
        };
        match change {
            FormatChange::Size(s) => style.size = s,
            FormatChange::Bold(b) => style.bold = b,
            FormatChange::Italic(i) => style.italic = i,
            FormatChange::Script(s) => style.script = s,
            FormatChange::Font(_) | FormatChange::Symbol(_) => {}
        }
        match font {
            Some(to) => {
                let out = convert_font_text(text, style.font, to);
                style.font = to;
                out
            }
            None => text.to_owned(),
        }
    })
}

/// Markup for rich text that may hold line breaks: one line at a time, so no group spans one.
pub fn markup_of(rich: &RichText) -> String {
    let mut lines = vec![RichText::new()];
    for span in &rich.spans {
        for (k, part) in span.text.split('\n').enumerate() {
            if k > 0 {
                lines.push(RichText::new());
            }
            let line = lines.last_mut().expect("one line at least");
            *line = std::mem::take(line).span(part, span.style);
        }
    }
    lines.iter().map(RichText::to_compact_markup).collect::<Vec<_>>().join("\n")
}

/// The characters of `markup`'s text a markup range covers (those whose markup lies in it).
pub fn text_range(map: &[usize], markup: Range<usize>) -> Range<usize> {
    let count = |at: usize| map.iter().filter(|&&m| m < at).count();
    count(markup.start)..count(markup.end)
}

/// The markup range that covers the text characters `range` (`map` from
/// [`RichText::parse_mapped`] of the markup, `len` its length in chars).
pub fn markup_range(map: &[usize], len: usize, range: Range<usize>) -> Range<usize> {
    let at = |k: usize| map.get(k).copied().unwrap_or(len);
    if range.is_empty() {
        let p = if range.start == 0 { at(0).min(len) } else { map.get(range.start - 1).map_or(len, |m| m + 1) };
        return p..p;
    }
    at(range.start)..map.get(range.end - 1).map_or(len, |m| m + 1)
}

/// `style` over `base`: each of `style`'s font, size, bold and italic that is not set comes
/// from `base`. What new text is given.
fn fill_style(style: &mut SpanStyle, base: &SpanStyle) {
    if style.font.is_none() {
        style.font = base.font;
    }
    if style.size.is_none() {
        style.size = base.size;
    }
    style.bold |= base.bold;
    style.italic |= base.italic;
}

/// How far along a line the anchor of a text aligned by `align` is, as a part of its length.
pub(super) fn along_line(align: TextAlign) -> f32 {
    match align {
        TextAlign::Left => 0.0,
        TextAlign::Center => 0.5,
        TextAlign::Right => 1.0,
    }
}

impl ChemStructEditor {
    /// Whether `atom` has a label on the canvas: the editor's own, or one its ChemDraw document
    /// shows (a `CH3` at the end of a chain).
    fn has_drawn_label(&self, index: &MolIndex, atom: &crate::molecule::Atom) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        if self.config.style.chemdraw_look
            && let Some(label) = self.molecule.look.as_ref().and_then(|l| l.label_of(atom, index))
        {
            return label.is_some();
        }
        should_show_label(index, atom.id)
    }

    /// The format of what the user is working on; see [`TextFormat`].
    pub fn text_format(&self) -> TextFormat {
        if let Some(edit) = &self.text_edit {
            let (rich, map) = RichText::parse_mapped(&edit.text);
            let sel = edit.selection.clone().map(|s| text_range(&map, s));
            let selection = sel.as_ref().is_some_and(|s| !s.is_empty());
            let at = match &sel {
                Some(s) if !s.is_empty() => s.start..s.start + 1,
                Some(s) if s.start > 0 => s.start - 1..s.start,
                _ => 0..1,
            };
            let mut style = with_named_style(rich.styles_in(at).first().copied().unwrap_or_default());
            if edit.id.is_none() {
                fill_style(&mut style, &self.new_text_style);
            }
            return TextFormat {
                style,
                symbol_typing: edit.symbol,
                target: FormatTarget::Editing { selection },
                labels: 0,
            };
        }
        let labels = self.selected_labels().len();
        let selected = self.selected_texts();
        if let Some(first) = selected.first().and_then(|id| self.molecule.object_by_id(*id)).and_then(|o| o.as_text()) {
            let style = first.lines().iter().find_map(|l| l.spans.first().map(|s| s.style)).unwrap_or_default();
            let style = with_named_style(style);
            return TextFormat { style, symbol_typing: false, target: FormatTarget::Selected(selected.len()), labels };
        }
        // Labels alone: a change is theirs only, so the format is the first one's.
        if let Some(&style) = self.selected_label_styles().first() {
            return TextFormat { style, labels, ..Default::default() };
        }
        TextFormat { style: self.new_text_style, labels, ..Default::default() }
    }

    /// The selected atoms that have a label drawn, by id, in molecule order: those bold, italic,
    /// the font and the size go to, with the selected texts. None while the text box is open.
    fn selected_labels(&self) -> Vec<&crate::molecule::Atom> {
        if self.text_edit.is_some() || self.selected_atoms.is_empty() {
            return Vec::new();
        }
        let index = MolIndex::new(&self.molecule);
        self.molecule
            .atoms
            .iter()
            .filter(|a| self.selected_atoms.contains(&a.id) && self.has_drawn_label(&index, a))
            .collect()
    }

    /// The style of every run of the selected atoms' labels as drawn (a bold "OH" is two bold
    /// runs), with the atom's font and size on runs that set none (`None`: the document's). Empty
    /// while the text box is open.
    pub fn selected_label_styles(&self) -> Vec<SpanStyle> {
        let index = MolIndex::new(&self.molecule);
        self.selected_labels()
            .into_iter()
            .flat_map(|atom| atom_label(&index, atom).rich.spans)
            .filter(|span| !span.text.is_empty())
            .map(|span| with_named_style(span.style))
            .collect()
    }

    /// The label style `atom` takes for `change`, and its markup when that changes too. `None`
    /// when nothing changes.
    ///
    /// Off clears the atom-wide style only: an abbreviation's own partial markup stays (the
    /// italic *t* of `//t//Bu`). But a style the markup gives the whole text (a typed `**Bn**`)
    /// is taken out too, or the press would do nothing. A font or size is the whole label's: one
    /// the markup gives part of it goes, except Symbol's Greek.
    fn restyled_label(atom: &crate::molecule::Atom, change: FormatChange) -> Option<(LabelStyle, Option<String>)> {
        let mut style = atom.label_style;
        if let Some(font) = style.font.and_then(|f| font_without(f, change)) {
            style.font = font;
        }
        let (on, has): (bool, fn(&SpanStyle) -> bool) = match change {
            FormatChange::Bold(on) => {
                style.bold = on;
                (on, |s| s.bold)
            }
            FormatChange::Italic(on) => {
                style.italic = on;
                (on, |s| s.italic)
            }
            FormatChange::Font(font) => {
                if font.is_some_and(|f| f.is_symbol()) {
                    return None;
                }
                style.font = font;
                let element = Self::label_markup_without(&atom.element, |s| {
                    if !s.is_symbol() {
                        s.font = None;
                    }
                });
                return (style != atom.label_style || element.is_some()).then_some((style, element));
            }
            FormatChange::Size(size) => {
                style.size = size;
                let element = Self::label_markup_without(&atom.element, |s| s.size = None);
                return (style != atom.label_style || element.is_some()).then_some((style, element));
            }
            _ => return None,
        };
        let element = (!on)
            .then(|| RichText::parse(&atom.element))
            .filter(|rich| {
                let mut spans = rich.spans.iter().filter(|s| !s.text.is_empty()).peekable();
                spans.peek().is_some() && spans.all(|s| has(&s.style))
            })
            .map(|rich| markup_of(&apply_to(&rich, 0..rich.char_count(), change)));
        (style != atom.label_style || element.is_some()).then_some((style, element))
    }

    /// The markup `element` (an atom's label) becomes with `clear` applied to the style of each
    /// of its runs; `None` when that changes none of them.
    fn label_markup_without(element: &str, clear: impl Fn(&mut SpanStyle)) -> Option<String> {
        let mut rich = RichText::parse(element);
        let mut changed = false;
        for span in rich.spans.iter_mut().filter(|s| !s.text.is_empty()) {
            let before = span.style;
            clear(&mut span.style);
            changed |= span.style != before;
        }
        changed.then(|| markup_of(&rich))
    }

    /// The selected page texts, by id, in page order.
    fn selected_texts(&self) -> Vec<u32> {
        self.molecule
            .objects
            .iter()
            .filter(|o| o.as_text().is_some() && self.selected_objects.contains(&o.id()))
            .map(|o| o.id())
            .collect()
    }

    /// Apply `change` to what the user is working on (see the [module docs](self)). Returns
    /// whether the molecule changed (the text box's text is not the molecule until committed).
    pub fn apply_text_format(&mut self, change: FormatChange) -> bool {
        // Bold, italic, a font or a size for a selection of atoms' labels alone is theirs only;
        // otherwise it is also the style of new texts.
        let labels_only =
            self.text_edit.is_none() && self.selected_texts().is_empty() && !self.selected_labels().is_empty();
        match change {
            FormatChange::Font(_) | FormatChange::Size(_) | FormatChange::Bold(_) | FormatChange::Italic(_)
                if labels_only => {}
            FormatChange::Font(f) => self.new_text_style.font = f.filter(|f| !f.is_symbol()),
            FormatChange::Size(s) => self.new_text_style.size = s,
            FormatChange::Bold(b) => self.new_text_style.bold = b,
            FormatChange::Italic(i) => self.new_text_style.italic = i,
            FormatChange::Script(_) | FormatChange::Symbol(_) => {}
        }
        if let Some(edit) = self.text_edit.as_mut() {
            let (rich, map) = RichText::parse_mapped(&edit.text);
            let sel = edit.selection.clone().map(|s| text_range(&map, s)).filter(|s| !s.is_empty());
            let range = match (&sel, change) {
                (None, FormatChange::Symbol(on)) => {
                    edit.symbol = on;
                    // Typing on after Symbol text that was just typed would go into its group:
                    // step the cursor out of the groups closing there.
                    if let (false, Some(cursor)) = (on, edit.selection.as_ref().map(|s| s.end)) {
                        let chars: Vec<char> = edit.text.chars().collect();
                        let k = text_range(&map, 0..cursor).end;
                        if k > 0 && rich.styles_in(k - 1..k).first().is_some_and(|s| s.is_symbol()) {
                            let mut p = cursor;
                            while chars.get(p) == Some(&'}') {
                                p += 1;
                            }
                            if p != cursor {
                                edit.pending_selection = Some(p..p);
                                edit.selection = Some(p..p);
                            }
                        }
                    }
                    return false;
                }
                (Some(s), _) => s.clone(),
                (None, _) => 0..rich.char_count(),
            };
            let out = apply_to(&rich, range.clone(), change);
            let text = markup_of(&out);
            if text != edit.text {
                let (_, new_map) = RichText::parse_mapped(&text);
                let new_len = text.chars().count();
                edit.text = text;
                edit.pending_selection = sel.map(|s| markup_range(&new_map, new_len, s));
                if edit.pending_selection.is_none() {
                    edit.pending_selection = Some(new_len..new_len);
                }
                edit.selection = edit.pending_selection.clone();
            }
            return false;
        }
        let ids = self.selected_texts();
        let labels: Vec<(u32, LabelStyle, Option<String>)> = self
            .selected_labels()
            .into_iter()
            .filter_map(|atom| Self::restyled_label(atom, change).map(|(style, element)| (atom.id, style, element)))
            .collect();
        let mut changed: Vec<(u32, String)> = Vec::new();
        for id in ids {
            let Some(PageObject::Text(t)) = self.molecule.object_by_id(id) else { continue };
            // Lines are parsed apart, as the text is drawn.
            let mut rich = RichText::new();
            for (k, line) in t.lines().into_iter().enumerate() {
                if k > 0 {
                    rich = rich.text("\n");
                }
                for span in line.spans {
                    rich = rich.span(span.text, span.style);
                }
            }
            let out = markup_of(&apply_to(&rich, 0..rich.char_count(), change));
            if out != t.text {
                changed.push((id, out));
            }
        }
        if changed.is_empty() && labels.is_empty() {
            return false;
        }
        self.push_undo();
        for (id, text) in changed {
            if let Some(PageObject::Text(t)) = self.molecule.object_by_id_mut(id) {
                t.text = text;
            }
        }
        for (id, style, element) in labels {
            if let Some(atom) = self.molecule.atom_by_id_mut(id) {
                atom.label_style = style;
                if let Some(element) = element {
                    atom.element = element;
                }
            }
        }
        true
    }

    /// How the text being edited is aligned, else the first selected one, else a new one.
    pub fn text_align(&self) -> TextAlign {
        let selected = || {
            let first = *self.selected_texts().first()?;
            Some(self.molecule.object_by_id(first)?.as_text()?.align)
        };
        self.text_edit.as_ref().map(|e| e.align).or_else(selected).unwrap_or(self.new_text_align)
    }

    /// Align the text being edited, or the selected texts, by `align`, each staying where it is on
    /// the page; and new texts from now on. Selected texts change as one undo step; the text being
    /// edited when the edit is committed. Returns whether the molecule changed.
    pub fn set_text_align(&mut self, align: TextAlign) -> bool {
        self.new_text_align = align;
        if let Some(edit) = &self.text_edit {
            // Of a new text the place clicked stays its anchor.
            let moved = edit.id.map_or(0.0, |id| self.anchor_shift(id, edit.align, align));
            if let Some(edit) = self.text_edit.as_mut() {
                edit.pos[0] += moved;
                edit.align = align;
            }
            return false;
        }
        let changed: Vec<(u32, f32)> = self
            .selected_texts()
            .into_iter()
            .filter_map(|id| {
                let was = self.molecule.object_by_id(id)?.as_text()?.align;
                (was != align).then(|| (id, self.anchor_shift(id, was, align)))
            })
            .collect();
        if changed.is_empty() {
            return false;
        }
        self.push_undo();
        for (id, moved) in changed {
            if let Some(PageObject::Text(t)) = self.molecule.object_by_id_mut(id) {
                t.pos[0] += moved;
                t.align = align;
            }
        }
        true
    }

    /// How far right the anchor of text `id` goes when its alignment goes from `was` to `now` and
    /// it stays in place: by its width as last painted, else about.
    fn anchor_shift(&self, id: u32, was: TextAlign, now: TextAlign) -> f32 {
        let Some(text) = self.molecule.object_by_id(id).and_then(|o| o.as_text()) else { return 0.0 };
        let painted = self.last_object_rects.get(&id).map(|r| r.width() / (super::SCALE_FACTOR * self.zoom));
        let width = painted.unwrap_or_else(|| crate::molecule::cdx_page::text_width(text));
        (along_line(now) - along_line(was)) * width
    }

    /// Markup for a new text typed as `markup`: [`new_text_style`](Self::new_text_style) fills
    /// in what its characters do not set themselves.
    pub fn styled_new_text(&self, markup: &str) -> String {
        if self.new_text_style == SpanStyle::default() {
            return markup.to_owned();
        }
        let lines: Vec<String> = markup
            .split('\n')
            .map(|line| {
                let mut out = RichText::new();
                for span in RichText::parse(line).spans {
                    let mut style = span.style;
                    fill_style(&mut style, &self.new_text_style);
                    out = out.span(span.text, style);
                }
                out.to_compact_markup()
            })
            .collect();
        lines.join("\n")
    }

    /// Keep the text box open when the pointer is pressed inside `rect` (a host's format bar).
    /// Call it every frame the bar is shown.
    pub fn keep_text_edit_open_over(&mut self, rect: egui::Rect) {
        self.text_ui_rects.push(rect);
    }

    /// After the text box changed `before` into the current text with Symbol typing on: set
    /// what was typed in Symbol, and put the cursor after it.
    pub(super) fn symbol_typed(&mut self, before: &str) {
        let Some(edit) = self.text_edit.as_mut() else { return };
        let (old, new): (Vec<char>, Vec<char>) = (before.chars().collect(), edit.text.chars().collect());
        let prefix = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
        let suffix = old[prefix..].iter().rev().zip(new[prefix..].iter().rev()).take_while(|(a, b)| a == b).count();
        let inserted = prefix..new.len() - suffix;
        if inserted.is_empty() {
            return;
        }
        let (rich, map) = RichText::parse_mapped(&edit.text);
        let range = text_range(&map, inserted);
        if range.is_empty() || rich.styles_in(range.clone()).iter().all(|s| s.is_symbol()) {
            return;
        }
        let text = markup_of(&apply_to(&rich, range.clone(), FormatChange::Symbol(true)));
        let (_, new_map) = RichText::parse_mapped(&text);
        let len = text.chars().count();
        let cursor = markup_range(&new_map, len, range.end..range.end);
        edit.text = text;
        edit.selection = Some(cursor.clone());
        edit.pending_selection = Some(cursor);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widget::TextEditState;

    fn editing(text: &str, selection: Option<Range<usize>>) -> ChemStructEditor {
        ChemStructEditor {
            text_edit: Some(TextEditState { text: text.into(), selection, ..TextEditState::new([0.0, 0.0]) }),
            ..Default::default()
        }
    }

    #[test]
    fn symbol_on_a_selection_keeps_its_look() {
        // "αb" with "αb" selected: α (Unicode) becomes Symbol's a, b becomes β.
        let mut e = editing("αb c", Some(0..2));
        e.apply_text_format(FormatChange::Symbol(true));
        let edit = e.text_edit.as_ref().unwrap();
        assert_eq!(edit.text, "{@Symbol:ab} c");
        assert_eq!(edit.pending_selection, Some(9..11));
        // And out of it again: shown the same, now as Unicode in the base font.
        let mut e = editing("{@Symbol:ab} c", Some(9..11));
        e.apply_text_format(FormatChange::Symbol(false));
        assert_eq!(e.text_edit.as_ref().unwrap().text, "αβ c");
    }

    #[test]
    fn with_nothing_selected_a_change_takes_the_whole_text_and_symbol_switches_typing() {
        let mut e = editing("a\nb", None);
        e.apply_text_format(FormatChange::Font(Some(FontName::new("Georgia"))));
        assert_eq!(e.text_edit.as_ref().unwrap().text, "{@Georgia:a}\n{@Georgia:b}");
        assert_eq!(e.new_text_style.font, Some(FontName::new("Georgia")), "new text follows");
        e.apply_text_format(FormatChange::Symbol(true));
        assert!(e.text_edit.as_ref().unwrap().symbol);
        assert!(e.text_format().symbol_typing);
    }

    #[test]
    fn a_font_change_keeps_symbol_text_in_symbol() {
        let rich = RichText::parse("heat {@Symbol:D}");
        let out = apply_to(&rich, 0..rich.char_count(), FormatChange::Font(Some(FontName::new("Georgia"))));
        assert_eq!(out.to_compact_markup(), "{@Georgia:heat }{@Symbol:D}");
    }

    #[test]
    fn typing_in_symbol_sets_the_typed_letters_in_symbol() {
        let mut e = editing("x", None);
        e.text_edit.as_mut().unwrap().symbol = true;
        e.text_edit.as_mut().unwrap().text = "xp".into();
        e.symbol_typed("x");
        let edit = e.text_edit.as_ref().unwrap();
        assert_eq!(edit.text, "x{@Symbol:p}");
        assert_eq!(edit.pending_selection, Some(11..11), "the cursor stays after the π");
        // Typing on inside the group changes nothing more.
        let mut e = editing("x{@Symbol:p}", None);
        e.text_edit.as_mut().unwrap().symbol = true;
        e.text_edit.as_mut().unwrap().text = "x{@Symbol:pa}".into();
        e.symbol_typed("x{@Symbol:p}");
        assert_eq!(e.text_edit.as_ref().unwrap().text, "x{@Symbol:pa}");
    }

    #[test]
    fn selected_texts_are_formatted_whole_in_one_undo_step() {
        let mut e = ChemStructEditor::default();
        let a = e.molecule.add_text([0.0, 0.0], "K_2CO_3");
        let b = e.molecule.add_text([0.0, 3.0], "THF");
        e.selected_objects.extend([a, b]);
        assert_eq!(e.text_format().target, FormatTarget::Selected(2));
        assert!(e.apply_text_format(FormatChange::Size(Some(12.0))));
        assert_eq!(e.undo_stack.len(), 1);
        let texts: Vec<&str> = e.molecule.objects.iter().filter_map(|o| o.as_text()).map(|t| t.text.as_str()).collect();
        assert_eq!(texts, ["{@,12:K_2CO_3}", "{@,12:THF}"]);
        assert!(!e.apply_text_format(FormatChange::Size(Some(12.0))), "nothing more to change");
    }

    /// Ethanol's OH, an ammonium's NH₃⁺ and a Ph on one carbon chain, with a caption: the
    /// atoms (O, N, Ph) and the text's id.
    fn labelled() -> (ChemStructEditor, [u32; 3], u32) {
        use crate::molecule::BondOrder;
        let mut e = ChemStructEditor::default();
        let m = &mut e.molecule;
        let c1 = m.add_atom("C".into(), [0.0, 0.0], 0);
        let c2 = m.add_atom("C".into(), [1.3, 0.75], 0);
        let o = m.add_atom("O".into(), [2.6, 0.0], 0);
        let n = m.add_atom("N".into(), [-1.3, 0.75], 1);
        let ph = m.add_atom("Ph".into(), [0.0, -1.5], 0);
        m.add_bond(c1, c2, BondOrder::Single);
        m.add_bond(c2, o, BondOrder::Single);
        m.add_bond(c1, n, BondOrder::Single);
        m.add_bond(c1, ph, BondOrder::Single);
        let text = m.add_text([0.0, 3.0], "THF");
        (e, [o, n, ph], text)
    }

    /// What the labels mean: every atom's element, charge and hydrogens shown, and the SMILES.
    fn chemistry(m: &crate::Molecule) -> (Vec<(String, i8, u8)>, String) {
        let atoms = m
            .atoms
            .iter()
            .map(|a| (a.element.clone(), a.charge, crate::molecule::depict::displayed_h_count(m, a.id)))
            .collect();
        (atoms, crate::molecule::smiles::to_smiles(m))
    }

    #[test]
    fn bold_and_italic_go_to_the_selected_labels_whole_in_one_undo_step() {
        let (mut e, [o, n, ph], text) = labelled();
        let before = chemistry(&e.molecule);
        // The whole structure is selected: its carbons have no label to style.
        e.selected_atoms = e.molecule.atoms.iter().map(|a| a.id).collect();
        let format = e.text_format();
        assert_eq!((format.target, format.labels), (FormatTarget::NewText, 3));
        assert!(e.selected_label_styles().iter().all(|s| !s.bold));
        assert!(e.apply_text_format(FormatChange::Bold(true)));
        assert_eq!(e.undo_stack.len(), 1);
        for id in [o, n, ph] {
            assert_eq!(e.molecule.atom_by_id(id).unwrap().label_style, LabelStyle { bold: true, ..Default::default() });
        }
        let carbon = e.molecule.atoms.iter().find(|a| a.element == "C").unwrap();
        assert!(carbon.label_style.is_plain(), "a carbon drawn without a label is left alone");
        // Every run as drawn: OH, H₃N⁺ with its count and charge, Ph.
        let styles = e.selected_label_styles();
        assert!(styles.len() >= 6 && styles.iter().all(|s| s.bold && !s.italic), "{styles:?}");
        assert_eq!(chemistry(&e.molecule), before, "the labels mean what they meant");
        assert_eq!(e.molecule.object_by_id(text).unwrap().as_text().unwrap().text, "THF", "not selected");
        assert!(!e.apply_text_format(FormatChange::Bold(true)), "nothing more to change");
        e.undo();
        assert!(e.molecule.atoms.iter().all(|a| a.label_style.is_plain()), "one step takes it all back");
    }

    #[test]
    fn a_selection_of_texts_and_labels_is_styled_together_and_off_keeps_the_markup_style() {
        let (mut e, [o, _, ph], text) = labelled();
        e.molecule.atom_by_id_mut(ph).unwrap().element = "//t//Bu".into();
        e.selected_atoms = [o, ph].into();
        e.selected_objects = [text].into();
        let format = e.text_format();
        assert_eq!((format.target, format.labels), (FormatTarget::Selected(1), 2));
        // tBu's t is italic, the rest is not: some runs are, so italic goes on everywhere.
        assert!(e.selected_label_styles().iter().any(|s| s.italic));
        assert!(e.apply_text_format(FormatChange::Italic(true)));
        assert_eq!(e.undo_stack.len(), 1, "texts and labels in one step");
        assert_eq!(e.molecule.object_by_id(text).unwrap().as_text().unwrap().text, "//THF//");
        assert!(e.selected_label_styles().iter().all(|s| s.italic));
        assert_eq!(e.molecule.atom_by_id(ph).unwrap().element, "//t//Bu", "the markup is kept");
        // Off clears the atom-wide italic only: tBu keeps its italic t, so it is mixed again
        // and the next press is italic on, not stuck.
        assert!(e.apply_text_format(FormatChange::Italic(false)));
        assert_eq!(e.undo_stack.len(), 2);
        assert_eq!(e.molecule.atom_by_id(ph).unwrap().element, "//t//Bu");
        assert!(!e.molecule.atom_by_id(ph).unwrap().label_style.italic);
        assert_eq!(e.molecule.object_by_id(text).unwrap().as_text().unwrap().text, "THF");
        let italic: Vec<bool> = e.selected_label_styles().iter().map(|s| s.italic).collect();
        assert!(italic.contains(&true) && italic.contains(&false), "mixed: {italic:?}");
        assert!(e.apply_text_format(FormatChange::Italic(true)));
        assert!(e.molecule.atom_by_id(ph).unwrap().label_style.italic);
    }

    /// A style the markup gives a label's whole text (a typed `**Bn**`) is the atom-wide style:
    /// off takes it out, so the label does not stay all bold with the press doing nothing.
    #[test]
    fn off_takes_out_a_style_the_markup_gives_the_whole_label() {
        let (mut e, [_, _, ph], _) = labelled();
        e.molecule.atom_by_id_mut(ph).unwrap().element = "**Bn**".into();
        e.selected_atoms = [ph].into();
        assert!(e.selected_label_styles().iter().all(|s| s.bold));
        assert!(e.apply_text_format(FormatChange::Bold(false)));
        assert_eq!(e.molecule.atom_by_id(ph).unwrap().element, "Bn");
        assert!(e.selected_label_styles().iter().all(|s| !s.bold));
    }

    /// A style change for atoms' labels alone leaves the style of new texts; with a selected
    /// text, or in the text box, it is new texts' style too.
    #[test]
    fn labels_alone_leave_the_style_of_new_texts() {
        let (mut e, [o, ..], text) = labelled();
        e.selected_atoms = [o].into();
        assert!(e.apply_text_format(FormatChange::Bold(true)));
        assert!(e.apply_text_format(FormatChange::Italic(true)));
        assert!(e.apply_text_format(FormatChange::Size(Some(12.0))));
        assert!(e.apply_text_format(FormatChange::Font(Some(FontName::new("Georgia")))));
        let want = LabelStyle { bold: true, italic: true, font: Some(FontName::new("Georgia")), size: Some(12.0) };
        assert_eq!(e.molecule.atom_by_id(o).unwrap().label_style, want);
        assert_eq!(e.new_text_style, SpanStyle::default(), "new texts keep their style");
        // With a text in the selection, the change is new texts' too.
        e.selected_objects = [text].into();
        assert!(e.apply_text_format(FormatChange::Bold(false)));
        assert!(e.apply_text_format(FormatChange::Bold(true)));
        assert!(e.new_text_style.bold);
        assert!(e.apply_text_format(FormatChange::Size(Some(14.0))));
        assert_eq!(e.new_text_style.size, Some(14.0));
        // Atoms with no label (a carbon) leave the change to new texts.
        e.selected_objects.clear();
        e.selected_atoms = e.molecule.atoms.iter().filter(|a| a.element == "C").map(|a| a.id).collect();
        assert!(!e.apply_text_format(FormatChange::Size(Some(9.0))));
        assert_eq!(e.new_text_style.size, Some(9.0));
    }

    /// The font and size go to the selected labels whole, with the selected texts, in one undo
    /// step; the format shown is theirs, mixed where the labels differ.
    #[test]
    fn font_and_size_go_to_the_selected_labels_in_one_undo_step() {
        let (mut e, [o, n, ph], text) = labelled();
        let before = chemistry(&e.molecule);
        let georgia = FontName::new("Georgia");
        e.selected_atoms = [o, n].into();
        e.selected_objects = [text].into();
        assert!(e.apply_text_format(FormatChange::Size(Some(14.0))));
        assert!(e.apply_text_format(FormatChange::Font(Some(georgia))));
        assert_eq!(e.undo_stack.len(), 2, "one step a change, texts and labels together");
        for id in [o, n] {
            let style = e.molecule.atom_by_id(id).unwrap().label_style;
            assert_eq!((style.font, style.size), (Some(georgia), Some(14.0)));
        }
        assert!(e.molecule.atom_by_id(ph).unwrap().label_style.is_plain(), "not selected");
        assert_eq!(e.molecule.object_by_id(text).unwrap().as_text().unwrap().text, "{@Georgia,14:THF}");
        assert_eq!(chemistry(&e.molecule), before, "the labels mean what they meant");
        // Every run as drawn is in them: hydrogens, counts and charge too.
        let styles = e.selected_label_styles();
        assert!(
            styles.len() >= 4 && styles.iter().all(|s| s.font == Some(georgia) && s.size == Some(14.0)),
            "{styles:?}"
        );
        assert!(!e.apply_text_format(FormatChange::Size(Some(14.0))), "nothing more to change");

        // Labels alone: what the bar shows is theirs, not new texts'.
        e.selected_objects.clear();
        let format = e.text_format();
        assert_eq!((format.target, format.labels), (FormatTarget::NewText, 2));
        assert_eq!((format.style.font, format.style.size), (Some(georgia), Some(14.0)));
        // With Ph (in the document's font and size) as well, they are mixed.
        e.selected_atoms.insert(ph);
        let styles = e.selected_label_styles();
        assert!(styles.iter().any(|s| s.size == Some(14.0)) && styles.iter().any(|s| s.size.is_none()));
        assert!(styles.iter().any(|s| s.font == Some(georgia)) && styles.iter().any(|s| s.font.is_none()));
        // The default from the bar puts them all back in the document's.
        assert!(e.apply_text_format(FormatChange::Size(None)));
        assert!(e.apply_text_format(FormatChange::Font(None)));
        assert!(e.molecule.atoms.iter().all(|a| a.label_style.is_plain()));
        e.undo();
        e.undo();
        for id in [o, n] {
            assert_eq!(e.molecule.atom_by_id(id).unwrap().label_style.size, Some(14.0), "undone");
        }
        e.undo();
        e.undo();
        assert!(e.molecule.atoms.iter().all(|a| a.label_style.is_plain()), "all the way back");
        assert_eq!(e.molecule.object_by_id(text).unwrap().as_text().unwrap().text, "THF");
    }

    /// The label is laid out at its size: larger, its box with it, so bonds stop short of it and
    /// a click finds it.
    #[test]
    fn a_label_is_laid_out_at_its_size() {
        use crate::widget::scene::{RenderTransform, build_labels};
        let (mut e, [o, ..], _) = labelled();
        let style = crate::config::StyleConfig::chemdraw();
        let xf =
            RenderTransform { coord_scale: crate::widget::SCALE_FACTOR, offset: egui::Vec2::ZERO, visual_scale: 1.0 };
        let mut fonts = crate::widget::fonts::standalone_fonts();
        let mut view = fonts.with_pixels_per_point(1.0);
        let rect = |m: &crate::Molecule, view: &mut egui::epaint::text::FontsView<'_>| {
            build_labels(m, &style, xf, |job| view.layout_job(job))[&o].rect
        };
        let plain = rect(&e.molecule, &mut view);
        e.molecule.atom_by_id_mut(o).unwrap().label_style.size = Some(20.0);
        let large = rect(&e.molecule, &mut view);
        let (w, h) = (large.width() / plain.width(), large.height() / plain.height());
        assert!((w - 2.0).abs() < 0.15 && (h - 2.0).abs() < 0.15, "{plain:?} → {large:?}");
        // The O is still the part centred on the atom.
        let at = xf.apply(e.molecule.atom_by_id(o).unwrap().pos);
        assert!(large.contains(at));
    }

    /// A label's markup keeps Symbol's Greek through a font change but loses other partial fonts
    /// and sizes; Symbol is no label font.
    #[test]
    fn a_font_or_size_is_the_whole_labels() {
        let (mut e, [_, _, ph], _) = labelled();
        e.molecule.atom_by_id_mut(ph).unwrap().element = "{@Symbol:a}{@Times,12:Bu}".into();
        e.selected_atoms = [ph].into();
        assert!(e.apply_text_format(FormatChange::Font(Some(FontName::new("Georgia")))));
        assert_eq!(e.molecule.atom_by_id(ph).unwrap().element, "{@Symbol:a}{@,12:Bu}");
        assert!(e.apply_text_format(FormatChange::Size(Some(9.0))));
        assert_eq!(e.molecule.atom_by_id(ph).unwrap().element, "{@Symbol:a}Bu");
        let style = e.molecule.atom_by_id(ph).unwrap().label_style;
        assert_eq!((style.font, style.size), (Some(FontName::new("Georgia")), Some(9.0)));
        let runs = e.selected_label_styles();
        assert!(runs[0].is_symbol() && runs[1].font == Some(FontName::new("Georgia")), "{runs:?}");
        assert!(!e.apply_text_format(FormatChange::Font(Some(FontName::symbol()))), "no Symbol labels");
        assert!(!e.apply_text_format(FormatChange::Symbol(true)));
    }

    #[test]
    fn other_changes_leave_labels_alone_and_the_text_box_takes_none() {
        let (mut e, [o, ..], _) = labelled();
        e.selected_atoms = [o].into();
        for change in [FormatChange::Script(Script::Sub), FormatChange::Symbol(true)] {
            assert!(!e.apply_text_format(change), "{change:?}");
        }
        assert_eq!(e.molecule.atom_by_id(o).unwrap().element, "O");
        // While the text box is open, the change is the box's.
        e.text_edit = Some(TextEditState { text: "x".into(), ..TextEditState::new([0.0, 5.0]) });
        assert_eq!(e.text_format().labels, 0);
        assert!(e.selected_label_styles().is_empty());
        assert!(!e.apply_text_format(FormatChange::Bold(true)));
        assert!(!e.apply_text_format(FormatChange::Size(Some(14.0))));
        assert!(e.molecule.atom_by_id(o).unwrap().label_style.is_plain());
        let boxed = RichText::parse(&e.text_edit.as_ref().unwrap().text);
        assert_eq!(
            boxed.spans.iter().map(|s| (s.text.as_str(), s.style.bold, s.style.size)).collect::<Vec<_>>(),
            [("x", true, Some(14.0))]
        );
    }

    /// Styled labels round-trip through CDXML, CDX (face bits: bold 1, italic 2, on the formula
    /// face) and the clipboard.
    #[test]
    fn styled_labels_round_trip_through_cdxml_cdx_and_the_clipboard() {
        use crate::molecule::cdx;
        let (mut e, [o, n, ph], _) = labelled();
        e.selected_atoms = [o, ph].into();
        e.apply_text_format(FormatChange::Bold(true));
        e.selected_atoms = [n, ph].into();
        e.apply_text_format(FormatChange::Italic(true));
        let styles = |m: &crate::Molecule| -> Vec<(String, LabelStyle)> {
            m.atoms.iter().map(|a| (a.element.clone(), a.label_style)).collect()
        };
        let want = styles(&e.molecule);
        assert!(want.contains(&("O".into(), LabelStyle { bold: true, ..Default::default() })));
        assert!(want.contains(&("N".into(), LabelStyle { italic: true, ..Default::default() })));
        assert!(want.contains(&("Ph".into(), LabelStyle { bold: true, italic: true, ..Default::default() })));

        let xml = cdx::molecule_to_cdxml(&e.molecule);
        // OH in bold formula face (0x61), H₃N⁺ in italic (0x62), Ph bold and italic (3).
        for face in ["face=\"97\"", "face=\"98\"", "face=\"3\""] {
            assert!(xml.contains(face), "{face} in {xml}");
        }
        let back = cdx::read_cdxml(&xml).unwrap().molecule;
        assert_eq!(styles(&back), want);
        let back = cdx::read_cdx(&cdx::molecule_to_cdx_document(&e.molecule)).unwrap().molecule;
        assert_eq!(styles(&back), want);
        assert_eq!(chemistry(&back), chemistry(&e.molecule), "the labels mean the same");

        let all: Vec<u32> = e.molecule.atoms.iter().map(|a| a.id).collect();
        e.selected_atoms = all.into_iter().collect();
        let clip = e.copy_to_string().unwrap();
        let mut pasted = ChemStructEditor::default();
        assert!(pasted.paste_from_string(&clip));
        assert_eq!(styles(&pasted.molecule), want);
    }

    /// Labels with their own font and size round-trip through CDXML, CDX, a merged ChemDraw
    /// document, the clipboard and JSON; older JSON without them still reads.
    #[test]
    fn label_fonts_and_sizes_round_trip_through_every_format() {
        use crate::molecule::cdx;
        let (mut e, [o, n, ph], _) = labelled();
        let georgia = FontName::new("Georgia");
        e.selected_atoms = [o, ph].into();
        e.apply_text_format(FormatChange::Font(Some(georgia)));
        e.apply_text_format(FormatChange::Bold(true));
        e.selected_atoms = [n, ph].into();
        e.apply_text_format(FormatChange::Size(Some(14.0)));
        let styles = |m: &crate::Molecule| -> Vec<(String, LabelStyle)> {
            m.atoms.iter().map(|a| (a.element.clone(), a.label_style)).collect()
        };
        let want = styles(&e.molecule);
        assert!(want.contains(&("O".into(), LabelStyle { bold: true, font: Some(georgia), ..Default::default() })));
        assert!(want.contains(&("N".into(), LabelStyle { size: Some(14.0), ..Default::default() })));
        assert!(want.contains(&(
            "Ph".into(),
            LabelStyle { bold: true, font: Some(georgia), size: Some(14.0), ..Default::default() }
        )));

        let xml = cdx::molecule_to_cdxml(&e.molecule);
        assert!(xml.contains("name=\"Georgia\""), "Georgia in the font table: {xml}");
        assert!(xml.contains("size=\"14\""), "{xml}");
        let back = cdx::read_cdxml(&xml).unwrap().molecule;
        assert_eq!(styles(&back), want);
        assert_eq!(chemistry(&back), chemistry(&e.molecule), "the labels mean the same");
        let bytes = cdx::molecule_to_cdx_document(&e.molecule);
        assert_eq!(styles(&cdx::read_cdx(&bytes).unwrap().molecule), want);
        // Written into a ChemDraw document again, as a document opened from ChemDraw is saved.
        let merged = cdx::merge_into_cdx(&cdx::molecule_to_cdx_document(&crate::Molecule::default()), &e.molecule);
        assert_eq!(styles(&cdx::read_cdx(&merged).unwrap().molecule), want);

        // The 14 pt label's box is 1.4 times as tall as a 10 pt one's.
        let doc = cdx::cdxml_document(&xml).unwrap();
        let mut heights = Vec::new();
        fn boxes(o: &crate::molecule::cdx_codec::CdxObject, out: &mut Vec<f64>) {
            if let Some(b) = cdx::bounding_box(o).filter(|_| o.tag == cdx::OBJ_TEXT) {
                out.push(b[3] - b[1]);
            }
            o.children.iter().for_each(|c| boxes(c, out));
        }
        boxes(&doc, &mut heights);
        let (lo, hi) = heights.iter().fold((f64::MAX, 0.0_f64), |(l, h), &v| (l.min(v), h.max(v)));
        assert!((hi / lo - 1.4).abs() < 0.01, "{heights:?}");

        let all: Vec<u32> = e.molecule.atoms.iter().map(|a| a.id).collect();
        e.selected_atoms = all.into_iter().collect();
        let clip = e.copy_to_string().unwrap();
        let mut pasted = ChemStructEditor::default();
        assert!(pasted.paste_from_string(&clip));
        assert_eq!(styles(&pasted.molecule), want);

        let json = serde_json::to_string(&e.molecule).unwrap();
        assert!(json.contains("\"font\":\"Georgia\"") && json.contains("\"size\":14.0"), "{json}");
        let back: crate::Molecule = serde_json::from_str(&json).unwrap();
        assert_eq!(styles(&back), want);
        // A plain label writes no style at all, so files stay as they were.
        let carbon = e.molecule.atoms.iter().find(|a| a.element == "C").unwrap();
        assert!(!serde_json::to_string(carbon).unwrap().contains("label_style"));
        // An atom saved before labels had a font or a size.
        let mut old = serde_json::to_value(e.molecule.atom_by_id(o).unwrap()).unwrap();
        old["label_style"] = serde_json::json!({ "bold": true });
        let old: crate::molecule::Atom = serde_json::from_value(old).unwrap();
        assert_eq!(old.label_style, LabelStyle { bold: true, ..Default::default() });
    }

    /// A ChemDraw label in one font and size all over is in them (ChemDraw's 10 pt Arial is the
    /// document's, none); a size or font on part of it is not kept, but Symbol's Greek is.
    #[test]
    fn a_chemdraw_labels_font_and_size_are_read_as_the_atoms() {
        use crate::molecule::cdx;
        let doc = |runs: &str| {
            format!(
                r#"<?xml version="1.0"?><CDXML><fonttable><font id="3" charset="iso-8859-1" name="Arial"/><font id="5" charset="iso-8859-1" name="Times New Roman"/><font id="6" charset="Symbol" name="Symbol"/></fonttable><page id="1"><fragment id="2"><n id="3" p="100 100" NodeType="Unspecified"><t p="96 104">{runs}</t></n></fragment></page></CDXML>"#
            )
        };
        let atom = |runs: &str| cdx::read_cdxml(&doc(runs)).unwrap().molecule.atoms[0].clone();
        let times = atom(r#"<s font="5" size="14" face="0">Bn</s>"#);
        assert_eq!(times.element, "Bn");
        assert_eq!(
            times.label_style,
            LabelStyle { font: Some(FontName::new("Times New Roman")), size: Some(14.0), ..Default::default() }
        );
        let arial = atom(r#"<s font="3" size="10" face="0">Bn</s>"#);
        assert!(arial.label_style.is_plain());
        let part = atom(r#"<s font="5" size="12" face="0">B</s><s font="3" size="10" face="0">n</s>"#);
        assert_eq!((part.element.as_str(), part.label_style), ("Bn", LabelStyle::default()));
        let greek = atom(r#"<s font="6" size="10" face="0">a</s><s font="5" size="10" face="0">Bu</s>"#);
        assert_eq!(greek.element, "{@Symbol:a}Bu");
        assert!(greek.label_style.is_plain());
        // An element's label in Times at 8 pt.
        let xml = doc(r#"<s font="5" size="8" face="96">OH</s>"#).replace("NodeType=\"Unspecified\"", "Element=\"8\"");
        let oxygen = cdx::read_cdxml(&xml).unwrap().molecule.atoms[0].clone();
        assert_eq!(oxygen.element, "O");
        assert_eq!(
            (oxygen.label_style.font, oxygen.label_style.size),
            (Some(FontName::new("Times New Roman")), Some(8.0))
        );
    }

    /// A ChemDraw label made bold whole is the atom's style, not markup; one bold in part keeps
    /// its markup.
    #[test]
    fn a_whole_label_face_is_read_as_the_atoms_style() {
        let doc = |label: &str| {
            format!(
                r#"<?xml version="1.0"?><CDXML><page id="1"><fragment id="2"><n id="3" p="100 100" NodeType="Unspecified"><t p="96 104"><s font="3" size="10" face="{label}</s></t></n></fragment></page></CDXML>"#
            )
        };
        let atom = |xml: &str| cdx::read_cdxml(xml).unwrap().molecule.atoms[0].clone();
        use crate::molecule::cdx;
        let whole = atom(&doc("1\">Bn"));
        assert_eq!(
            (whole.element.as_str(), whole.label_style),
            ("Bn", LabelStyle { bold: true, ..Default::default() })
        );
        let part = cdx::read_cdxml(&doc("2\">t</s><s font=\"3\" size=\"10\" face=\"0\">Bu")).unwrap().molecule;
        assert_eq!(part.atoms[0].element, "//t//Bu");
        assert!(part.atoms[0].label_style.is_plain());
    }

    #[test]
    fn new_text_takes_the_current_style() {
        let mut e = ChemStructEditor::default();
        e.new_text_style.font = Some(FontName::new("Georgia"));
        assert_eq!(e.styled_new_text("a{@Arial:b}\nc"), "{@Georgia:a}{@Arial:b}\n{@Georgia:c}");
        e.new_text_style = SpanStyle::default();
        assert_eq!(e.styled_new_text("a_2"), "a_2");
    }

    #[test]
    fn ranges_map_between_markup_and_text() {
        let (_, map) = RichText::parse_mapped("a{@Symbol:b}c");
        assert_eq!(text_range(&map, 0..13), 0..3);
        assert_eq!(text_range(&map, 10..11), 1..2);
        assert_eq!(markup_range(&map, 13, 1..2), 10..11);
        assert_eq!(markup_range(&map, 13, 3..3), 13..13);
        assert_eq!(markup_range(&map, 13, 2..2), 11..11);
    }
}
