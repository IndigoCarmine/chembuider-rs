//! Japanese typed into the boxes of the canvas, as egui-winit hands on what an input method does.

use super::{ChemStructEditor, TextEditState};
use crate::molecule::{PageObject, PageText};
use crate::testkit::{CANVAS, chord, run_ui};

pub(crate) fn preedit(text: &str) -> egui::Event {
    egui::Event::Ime(egui::ImeEvent::Preedit { text: text.into(), active_range_chars: None })
}

pub(crate) fn commit(text: &str) -> egui::Event {
    egui::Event::Ime(egui::ImeEvent::Commit(text.into()))
}

/// One frame, and whether it left the input method on and composing.
pub(crate) fn frame(ctx: &egui::Context, editor: &mut ChemStructEditor, events: Vec<egui::Event>) -> bool {
    let raw = egui::RawInput { screen_rect: Some(CANVAS), events, focused: true, ..Default::default() };
    let output = run_ui(ctx, raw, |ui| {
        editor.ui(ui);
    });
    output.platform_output.ime.is_some_and(|ime| !ime.should_interrupt_composition)
}

fn open(edit: TextEditState) -> (egui::Context, ChemStructEditor) {
    let ctx = egui::Context::default();
    let mut editor = ChemStructEditor { text_edit: Some(edit), ..Default::default() };
    for _ in 0..3 {
        frame(&ctx, &mut editor, vec![]);
    }
    (ctx, editor)
}

fn text(editor: &ChemStructEditor) -> &str {
    &editor.text_edit.as_ref().unwrap().text
}

#[test]
fn japanese_is_composed_in_a_page_text() {
    let (ctx, mut e) = open(TextEditState::new([0.0, 0.0]));
    for typed in ["s", "し", "しt", "しつ", "しつおn", "室温"] {
        assert!(frame(&ctx, &mut e, vec![preedit(typed)]), "{typed} is left composing");
        assert_eq!(text(&e), typed);
        assert!(frame(&ctx, &mut e, vec![]), "and in a frame without input");
    }
    // What Windows sends for the Enter that confirms.
    frame(&ctx, &mut e, vec![preedit(""), commit("室温")]);
    assert_eq!(text(&e), "室温");
    let (enter, _) = chord("Enter");
    frame(&ctx, &mut e, enter);
    assert!(e.text_edit.is_none());
    let texts: Vec<&str> =
        e.molecule.objects.iter().filter_map(PageObject::as_text).map(|t: &PageText| t.text.as_str()).collect();
    assert_eq!(texts, ["室温"]);
}

/// Symbol typing rewrites what is typed: not while it is composed, and once it is confirmed.
#[test]
fn symbol_typing_waits_for_the_composed_text() {
    let (ctx, mut e) = open(TextEditState { symbol: true, ..TextEditState::new([0.0, 0.0]) });
    for typed in ["a", "ab"] {
        frame(&ctx, &mut e, vec![preedit(typed)]);
        frame(&ctx, &mut e, vec![]);
        assert_eq!(text(&e), typed);
    }
    frame(&ctx, &mut e, vec![preedit(""), commit("ab")]);
    assert_eq!(text(&e), "{@Symbol:ab}");
}

/// A click away in the middle of a composition keeps what is seen, formatted as if confirmed.
#[test]
fn a_click_away_keeps_the_composed_text() {
    let (ctx, mut e) = open(TextEditState { symbol: true, ..TextEditState::new([0.0, 0.0]) });
    frame(&ctx, &mut e, vec![preedit("ab")]);
    let pos = CANVAS.min + egui::vec2(10.0, 10.0);
    let button = egui::PointerButton::Primary;
    let press = egui::Event::PointerButton { pos, button, pressed: true, modifiers: Default::default() };
    frame(&ctx, &mut e, vec![egui::Event::PointerMoved(pos), press]);
    assert!(e.text_edit.is_none());
    let texts: Vec<_> = e.molecule.objects.iter().filter_map(PageObject::as_text).map(|t| t.text.clone()).collect();
    assert_eq!(texts, ["{@Symbol:ab}"]);
}

#[test]
fn japanese_is_composed_in_an_atom_label() {
    let ctx = egui::Context::default();
    let mut e = ChemStructEditor::default();
    for spec in ["c", "`"] {
        frame(&ctx, &mut e, chord(spec).0);
    }
    frame(&ctx, &mut e, vec![]);
    for typed in ["き", "基"] {
        assert!(frame(&ctx, &mut e, vec![preedit(typed)]));
        assert!(frame(&ctx, &mut e, vec![]));
    }
    frame(&ctx, &mut e, vec![preedit(""), commit("基")]);
    assert_eq!(e.label_edit.as_ref().map(|(_, t)| t.as_str()), Some("基"));
}
