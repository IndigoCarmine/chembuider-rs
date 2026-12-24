//! Test-only harness for driving [`ChemStructEditor`] through synthetic egui frames.
//!
//! Keyboard-only tests must not see a phantom cursor: with no pointer, the hover position
//! falls back to screen (0, 0), so [`CANVAS`] is kept off the origin and [`kbd_frame`] asserts
//! after every frame that no hover was fabricated.

use crate::widget::ChemStructEditor;

/// A canvas that does **not** contain `Pos2::ZERO` (see the module docs).
pub(crate) const CANVAS: egui::Rect = egui::Rect::from_min_max(egui::pos2(100.0, 100.0), egui::pos2(900.0, 700.0));

/// Drive one frame with an arbitrary event list.
pub(crate) fn run_frame(
    ctx: &egui::Context,
    screen_rect: egui::Rect,
    editor: &mut ChemStructEditor,
    events: Vec<egui::Event>,
) {
    run_frame_with_modifiers(ctx, screen_rect, editor, events, egui::Modifiers::default());
}

/// Run one headless frame, discarding its texture uploads (egui debug-asserts they were
/// applied before the output is dropped, and tests have no renderer).
pub(crate) fn run_ui(ctx: &egui::Context, raw: egui::RawInput, f: impl FnMut(&mut egui::Ui)) -> egui::FullOutput {
    let mut output = ctx.run_ui(raw, f);
    output.textures_delta.clear();
    output
}

/// As [`run_ui`], also returning the images the frame uploads whole (a drop shadow's texture),
/// by texture, but egui's font atlas.
pub(crate) fn run_ui_with_images(
    ctx: &egui::Context,
    raw: egui::RawInput,
    f: impl FnMut(&mut egui::Ui),
) -> (egui::FullOutput, std::collections::HashMap<egui::TextureId, std::sync::Arc<egui::ColorImage>>) {
    let mut output = ctx.run_ui(raw, f);
    let images = output
        .textures_delta
        .set
        .iter()
        .filter(|(id, _)| **id != egui::TextureId::default())
        .filter_map(|(id, deltas)| {
            let whole = deltas.iter().rev().find(|d| d.pos.is_none())?;
            let egui::ImageData::Color(image) = &whole.image;
            Some((*id, image.clone()))
        })
        .collect();
    output.textures_delta.clear();
    (output, images)
}

/// As [`run_frame`], but also sets the frame-level modifier state, which some handlers (undo,
/// redo) read instead of the per-event copy. egui keeps it across frames and changes it only on
/// `Event::ModifiersChanged`, so every frame starts with one.
pub(crate) fn run_frame_with_modifiers(
    ctx: &egui::Context,
    screen_rect: egui::Rect,
    editor: &mut ChemStructEditor,
    events: Vec<egui::Event>,
    modifiers: egui::Modifiers,
) {
    let events = std::iter::once(egui::Event::ModifiersChanged(modifiers)).chain(events).collect();
    let raw = egui::RawInput { screen_rect: Some(screen_rect), events, focused: true, ..Default::default() };
    let _ = run_ui(ctx, raw, |ui| {
        editor.ui(ui);
    });
}

/// Parse a chord spec into an egui key event plus its modifier set.
///
/// Grammar: zero or more of `Ctrl+` / `Alt+` / `Shift+` (case-insensitive), then one key
/// token as `interact::key_to_str` spells it. An uppercase letter or a shifted digit-row symbol
/// implies Shift, except after `Ctrl+` or `Alt+` (so `Ctrl+Z` is undo, `Ctrl+Shift+Z` redo).
///
/// Returns a press followed by a release: without the release egui marks the next press of the
/// same key `repeat: true`, and the canvas drops repeats.
pub(crate) fn chord(spec: &str) -> (Vec<egui::Event>, egui::Modifiers) {
    let mut ctrl = false;
    // macOS's Cmd, as egui reports it there: `mac_cmd` and `command`, without `ctrl`.
    let mut cmd = false;
    let mut alt = false;
    let mut shift = false;
    let mut rest = spec;

    loop {
        let lower = rest.to_ascii_lowercase();
        if let Some(r) = lower.strip_prefix("ctrl+") {
            ctrl = true;
            rest = &rest[rest.len() - r.len()..];
        } else if let Some(r) = lower.strip_prefix("cmd+") {
            cmd = true;
            rest = &rest[rest.len() - r.len()..];
        } else if let Some(r) = lower.strip_prefix("alt+") {
            alt = true;
            rest = &rest[rest.len() - r.len()..];
        } else if let Some(r) = lower.strip_prefix("shift+") {
            shift = true;
            rest = &rest[rest.len() - r.len()..];
        } else {
            break;
        }
    }

    use egui::Key;
    let key = match rest {
        "Enter" => Key::Enter,
        "Space" => Key::Space,
        "Tab" => Key::Tab,
        "ArrowUp" => Key::ArrowUp,
        "ArrowDown" => Key::ArrowDown,
        "ArrowLeft" => Key::ArrowLeft,
        "ArrowRight" => Key::ArrowRight,
        "Delete" => Key::Delete,
        "Backspace" => Key::Backspace,
        "Escape" => Key::Escape,
        "`" => Key::Backtick,
        "-" => Key::Minus,
        "_" => {
            shift = true;
            Key::Minus
        }
        "=" => Key::Equals,
        "+" => {
            shift = true;
            Key::Equals
        }
        _ => {
            let mut chars = rest.chars();
            let (Some(c), None) = (chars.next(), chars.next()) else {
                panic!("testkit::chord: unrecognized key token {rest:?} in spec {spec:?}");
            };
            match c {
                'a'..='z' => letter_key(c),
                'A'..='Z' => {
                    // "A" means shift+a, but "Ctrl+A" means plain ctrl+a.
                    if !ctrl && !cmd && !alt {
                        shift = true;
                    }
                    letter_key(c.to_ascii_lowercase())
                }
                '0'..='9' => digit_key(c),
                ')' | '!' | '@' | '#' | '$' | '%' | '^' | '&' | '*' | '(' => {
                    shift = true;
                    let idx = ")!@#$%^&*(".find(c).expect("checked above");
                    digit_key(char::from(b'0' + idx as u8))
                }
                _ => panic!("testkit::chord: unrecognized key char {c:?} in spec {spec:?}"),
            }
        }
    };

    let modifiers = egui::Modifiers { alt, ctrl, shift, mac_cmd: cmd, command: ctrl || cmd };
    let events = vec![
        egui::Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers },
        egui::Event::Key { key, physical_key: Some(key), pressed: false, repeat: false, modifiers },
    ];
    (events, modifiers)
}

fn letter_key(c: char) -> egui::Key {
    use egui::Key::*;
    match c {
        'a' => A,
        'b' => B,
        'c' => C,
        'd' => D,
        'e' => E,
        'f' => F,
        'g' => G,
        'h' => H,
        'i' => I,
        'j' => J,
        'k' => K,
        'l' => L,
        'm' => M,
        'n' => N,
        'o' => O,
        'p' => P,
        'q' => Q,
        'r' => R,
        's' => S,
        't' => T,
        'u' => U,
        'v' => V,
        'w' => W,
        'x' => X,
        'y' => Y,
        'z' => Z,
        _ => unreachable!("letter_key called with {c:?}"),
    }
}

fn digit_key(c: char) -> egui::Key {
    use egui::Key::*;
    match c {
        '0' => Num0,
        '1' => Num1,
        '2' => Num2,
        '3' => Num3,
        '4' => Num4,
        '5' => Num5,
        '6' => Num6,
        '7' => Num7,
        '8' => Num8,
        '9' => Num9,
        _ => unreachable!("digit_key called with {c:?}"),
    }
}

/// Marks a token as *typed text* rather than a key chord: `text:P` types "P".
pub(crate) const TEXT_PREFIX: &str = "text:";

/// Drive the frames that deliver `text` to whatever text field currently has focus
/// (`egui::TextEdit` inserts from [`egui::Event::Text`], which [`chord`] never emits).
///
/// Two frames: an idle one, as a real user's typing has between keystrokes, then the text.
pub(crate) fn text_frames(ctx: &egui::Context, editor: &mut ChemStructEditor, text: &str) {
    run_frame(ctx, CANVAS, editor, Vec::new());
    run_frame(ctx, CANVAS, editor, vec![egui::Event::Text(text.to_string())]);
}

/// Drive exactly one chord — or one [`TEXT_PREFIX`] token — with **no pointer events at all**,
/// then assert that the frame fabricated no hover.
///
/// One chord per frame is required: the canvas drops presses egui marks `repeat: true`.
pub(crate) fn kbd_frame(ctx: &egui::Context, editor: &mut ChemStructEditor, spec: &str) {
    match spec.strip_prefix(TEXT_PREFIX) {
        Some(text) => text_frames(ctx, editor, text),
        None => {
            let (events, modifiers) = chord(spec);
            run_frame_with_modifiers(ctx, CANVAS, editor, events, modifiers);
        }
    }

    assert!(
        editor.hovered_atom.is_none() && editor.hovered_bond.is_none(),
        "testkit: frame for {spec:?} fabricated hover state (atom={:?}, bond={:?}) — \
         the canvas must not contain Pos2::ZERO, or ChemStructEditor::ui's \
         `hover_pos().unwrap_or(ZERO)` fallback will pretend a cursor is present",
        editor.hovered_atom,
        editor.hovered_bond,
    );
}

/// Run a whitespace-separated chord sequence against a fresh editor, keyboard only.
///
/// A token may also be `text:<s>` ([`TEXT_PREFIX`]): `` "c 1 ` text:P Enter" `` labels the
/// second atom "P" through the label editor.
///
/// The editor uses [`Config::default`](crate::Config::default) (compiled in, no file I/O).
/// Never switch this to `Config::load`: a developer's local config would change test outcomes.
pub(crate) fn type_keys(seq: &str) -> ChemStructEditor {
    let mut editor = ChemStructEditor::default();
    type_keys_into(&mut editor, seq);
    editor
}

/// As [`type_keys`], but against an editor you have already set up.
pub(crate) fn type_keys_into(editor: &mut ChemStructEditor, seq: &str) {
    let ctx = egui::Context::default();
    for spec in seq.split_whitespace() {
        kbd_frame(&ctx, editor, spec);
    }
}

// --- Fixtures ---

/// The fixtures in `tests/fixtures/rendering/` that `gen_test_structures.py` does not produce:
/// geometry edge cases for the render gallery, excluded from the keyboard-reachability goal.
pub(crate) const NON_SCRIPT_FIXTURES: [&str; 2] = ["bent_alkyne", "short_bond"];

/// Absolute path to the fixture directory (from `CARGO_MANIFEST_DIR`, not the CWD).
pub(crate) fn fixture_dir() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/rendering")
}

/// Load one fixture by bare name (no `.json`), through the app's own paste path. Fixtures are
/// bare `ClipMol` JSON without the `chembuilder-mol:` marker; positions get recentred.
pub(crate) fn load_fixture(name: &str) -> crate::molecule::Molecule {
    let path = fixture_dir().join(format!("{name}.json"));
    let json = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("cannot read fixture {}: {e}", path.display()));

    let mut editor = ChemStructEditor::default();
    assert!(
        editor.paste_from_string(&format!("chembuilder-mol:{}", json.trim())),
        "fixture {name} is not in the editor's clipboard format",
    );
    editor.molecule
}

/// Every fixture on disk, sorted by name.
pub(crate) fn all_fixtures() -> Vec<(String, crate::molecule::Molecule)> {
    let mut names: Vec<String> = std::fs::read_dir(fixture_dir())
        .expect("fixture directory should exist")
        .filter_map(|e| {
            let name = e.ok()?.file_name().into_string().ok()?;
            name.strip_suffix(".json").map(str::to_string)
        })
        .collect();
    names.sort();
    names
        .into_iter()
        .map(|n| {
            let m = load_fixture(&n);
            (n, m)
        })
        .collect()
}

/// The keyboard-only goal set: every structure `scripts/gen_test_structures.py` generates.
pub(crate) fn script_fixtures() -> Vec<(String, crate::molecule::Molecule)> {
    all_fixtures().into_iter().filter(|(n, _)| !NON_SCRIPT_FIXTURES.contains(&n.as_str())).collect()
}

// --- Shape fingerprints ---

/// A line-per-shape text fingerprint of a frame's painted shapes, in paint order, to pin what
/// the editor draws. `Shape::Vec` groups are flattened, `Noop` is skipped, and a `clip` line is
/// emitted whenever the clip rect changes. Coordinates are rounded to 3 decimals; text is
/// recorded by string, format and position, not glyph geometry.
///
/// Within a run of consecutive unstroked rects of the same fill the lines are sorted: they
/// paint the same pixels in any order, and label backgrounds come from a `HashMap`.
pub(crate) fn shape_fingerprint(shapes: &[egui::epaint::ClippedShape]) -> String {
    let mut lines = Vec::new();
    let mut clip = None;
    for clipped in shapes {
        if clip != Some(clipped.clip_rect) {
            clip = Some(clipped.clip_rect);
            lines.push(FpLine::new(format!("clip {}", fp_rect(clipped.clip_rect))));
        }
        fp_shape(&clipped.shape, &mut lines);
    }

    let mut out: Vec<&str> = Vec::with_capacity(lines.len());
    let mut i = 0;
    while i < lines.len() {
        let mut j = i + 1;
        if let Some(fill) = lines[i].plain_fill {
            while j < lines.len() && lines[j].plain_fill == Some(fill) {
                j += 1;
            }
        }
        let mut run: Vec<&str> = lines[i..j].iter().map(|l| l.text.as_str()).collect();
        run.sort_unstable();
        out.extend(run);
        i = j;
    }
    out.join("\n")
}

/// One fingerprint line. `plain_fill` is the fill colour of an unstroked rect, which decides
/// the neighbours it commutes with (see [`shape_fingerprint`]); `None` for every other shape.
struct FpLine {
    text: String,
    plain_fill: Option<egui::Color32>,
}

impl FpLine {
    fn new(text: String) -> Self {
        Self { text, plain_fill: None }
    }
}

fn fp_num(v: f32) -> String {
    let r = (v * 1000.0).round() / 1000.0;
    // Fold -0.000 into 0.000 so the sign of a vanishing value is not part of the fingerprint.
    format!("{:.3}", if r == 0.0 { 0.0 } else { r })
}

fn fp_pos(p: egui::Pos2) -> String {
    format!("({},{})", fp_num(p.x), fp_num(p.y))
}

fn fp_rect(r: egui::Rect) -> String {
    format!("{}-{}", fp_pos(r.min), fp_pos(r.max))
}

fn fp_color(c: egui::Color32) -> String {
    let [r, g, b, a] = c.to_array();
    format!("#{r:02x}{g:02x}{b:02x}{a:02x}")
}

fn fp_stroke(s: egui::Stroke) -> String {
    format!("{}/{}", fp_num(s.width), fp_color(s.color))
}

fn fp_shape(shape: &egui::Shape, out: &mut Vec<FpLine>) {
    use egui::Shape;
    let text = match shape {
        Shape::Noop => return,
        Shape::Vec(shapes) => {
            for s in shapes {
                fp_shape(s, out);
            }
            return;
        }
        Shape::Rect(r) => {
            let unstroked = r.stroke.width == 0.0 || r.stroke.color.a() == 0;
            let cr = r.corner_radius;
            out.push(FpLine {
                text: format!(
                    "rect {} fill={} stroke={} corner={}/{}/{}/{} kind={:?} blur={} round_px={:?} \
                     angle={} brush={}",
                    fp_rect(r.rect),
                    fp_color(r.fill),
                    fp_stroke(r.stroke),
                    cr.nw,
                    cr.ne,
                    cr.sw,
                    cr.se,
                    r.stroke_kind,
                    fp_num(r.blur_width),
                    r.round_to_pixels,
                    fp_num(r.angle),
                    if r.brush.is_some() { "set" } else { "none" },
                ),
                plain_fill: unstroked.then_some(r.fill),
            });
            return;
        }
        Shape::Circle(c) => format!(
            "circle c={} r={} fill={} stroke={}",
            fp_pos(c.center),
            fp_num(c.radius),
            fp_color(c.fill),
            fp_stroke(c.stroke),
        ),
        Shape::Ellipse(e) => format!(
            "ellipse c={} r=({},{}) fill={} stroke={}",
            fp_pos(e.center),
            fp_num(e.radius.x),
            fp_num(e.radius.y),
            fp_color(e.fill),
            fp_stroke(e.stroke),
        ),
        Shape::LineSegment { points, stroke } => {
            format!("line {} {} stroke={}", fp_pos(points[0]), fp_pos(points[1]), fp_stroke(*stroke),)
        }
        Shape::Path(p) => {
            let stroke_color = match &p.stroke.color {
                egui::epaint::ColorMode::Solid(c) => fp_color(*c),
                egui::epaint::ColorMode::UV(_) => "uv".to_string(),
            };
            let pts: Vec<String> = p.points.iter().map(|q| fp_pos(*q)).collect();
            format!(
                "path closed={} fill={} stroke={}/{} pts=[{}] kind={:?}",
                p.closed,
                fp_color(p.fill),
                fp_num(p.stroke.width),
                stroke_color,
                pts.join(" "),
                p.stroke.kind,
            )
        }
        Shape::Text(t) => {
            let job = &t.galley.job;
            let sections: Vec<String> = job
                .sections
                .iter()
                .map(|s| {
                    format!(
                        "{:?}:{}@{}",
                        &job.text[s.byte_range.start.0..s.byte_range.end.0],
                        fp_color(s.format.color),
                        fp_num(s.format.font_id.size),
                    )
                })
                .collect();
            let families: Vec<String> = job.sections.iter().map(|s| format!("{:?}", s.format.font_id.family)).collect();
            format!(
                "text {:?} at={} sections=[{}] families=[{}] override={} opacity={} angle={} \
                 fallback={} underline={}",
                job.text,
                fp_pos(t.pos),
                sections.join(" "),
                families.join(" "),
                t.override_text_color.map_or_else(|| "none".to_string(), fp_color),
                fp_num(t.opacity_factor),
                fp_num(t.angle),
                fp_color(t.fallback_color),
                fp_stroke(t.underline),
            )
        }
        // An image (a drop shadow's texture); its pixels come from `run_ui_with_images`.
        Shape::Mesh(m) if m.texture_id != egui::TextureId::default() => {
            let uv = m.vertices.iter().fold(egui::Rect::NOTHING, |r, v| r.union(egui::Rect::from_min_max(v.uv, v.uv)));
            format!(
                "image rect={} uv={} tint={} vertices={} indices={}",
                fp_rect(m.calc_bounds()),
                fp_rect(uv),
                m.vertices.first().map_or_else(|| "none".to_string(), |v| fp_color(v.color)),
                m.vertices.len(),
                m.indices.len(),
            )
        }
        Shape::Mesh(m) => format!("mesh vertices={} indices={}", m.vertices.len(), m.indices.len()),
        Shape::QuadraticBezier(b) => {
            let pts: Vec<String> = b.points.iter().map(|q| fp_pos(*q)).collect();
            format!("qbezier [{}] fill={}", pts.join(" "), fp_color(b.fill))
        }
        Shape::CubicBezier(b) => {
            let pts: Vec<String> = b.points.iter().map(|q| fp_pos(*q)).collect();
            format!("cbezier [{}] fill={}", pts.join(" "), fp_color(b.fill))
        }
        Shape::Band(b) => {
            format!("band points={} fill={} stroke={}", b.points.len(), fp_color(b.fill), fp_stroke(b.stroke))
        }
        Shape::Callback(_) => "callback".to_string(),
    };
    out.push(FpLine::new(text));
}

/// `Me–[CH2–CH2–O]–Me`, the repeat unit's brackets labelled `label` (`"3"`, `"n"`): a zigzag
/// along x, the three unit atoms bracketed.
pub(crate) fn glyme(label: &str) -> crate::molecule::Molecule {
    use crate::molecule::{BondOrder, BracketUsage, Molecule, PageObject};
    let mut m = Molecule::default();
    let ids: Vec<u32> = ["C", "C", "C", "O", "C"]
        .iter()
        .enumerate()
        .map(|(k, el)| m.add_atom((*el).into(), [k as f32 * 1.3, if k % 2 == 0 { 0.0 } else { -0.75 }], 0))
        .collect();
    for w in ids.windows(2) {
        m.add_bond(w[0], w[1], BondOrder::Single);
    }
    let id = m.add_bracket(&[ids[1], ids[2], ids[3]].into(), BracketUsage::Sru).unwrap();
    if let Some(PageObject::Bracket(b)) = m.object_by_id_mut(id) {
        b.label = label.into();
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canvas_excludes_the_screen_origin() {
        assert!(!CANVAS.contains(egui::Pos2::ZERO), "the whole keyboard-only harness rests on this");
    }

    #[test]
    fn chord_parses_modifiers_and_shift_conventions() {
        let plain = chord("a").1;
        assert!(!plain.shift && !plain.ctrl && !plain.alt);

        // Uppercase implies shift...
        assert!(chord("A").1.shift);
        // ...but not when Ctrl/Alt are present, so Ctrl+Z is undo not redo.
        let undo = chord("Ctrl+Z").1;
        assert!(undo.ctrl && !undo.shift);
        let redo = chord("Ctrl+Shift+Z").1;
        assert!(redo.ctrl && redo.shift);

        // Shifted digit-row symbols.
        assert!(chord("^").1.shift);
        assert!(!chord("6").1.shift);
    }

    /// The harness's key tokens round-trip through the widget's own key parser.
    #[test]
    fn chord_agrees_with_the_widgets_key_parser() {
        for (spec, expected) in [
            ("a", "a"),
            ("A", "A"),
            ("6", "6"),
            ("^", "^"),
            ("`", "`"),
            ("-", "-"),
            ("=", "="),
            ("+", "+"),
            ("Enter", "Enter"),
            ("Space", "Space"),
            ("Tab", "Tab"),
            ("ArrowLeft", "ArrowLeft"),
        ] {
            let (events, _) = chord(spec);
            let egui::Event::Key { key, modifiers, .. } = events[0] else {
                panic!("chord({spec:?}) did not produce a key event");
            };
            assert_eq!(
                crate::widget::interact::key_to_str(key, modifiers.shift).as_deref(),
                Some(expected),
                "chord({spec:?}) must round-trip through key_to_str",
            );
        }
    }

    /// A chord is delivered on every frame, including when the same key repeats (the release
    /// in [`chord`] keeps egui from marking the second press a repeat).
    #[test]
    fn a_repeated_key_is_delivered_on_every_frame() {
        let editor = type_keys("o o");
        assert_eq!(editor.molecule.atoms.len(), 2, "the second `o` must not be swallowed as an auto-repeat",);
    }

    /// A `text:` token reaches the label editor as typed characters.
    #[test]
    fn a_text_token_types_into_the_label_editor() {
        let editor = type_keys("c ` text:Xx Enter");
        assert_eq!(
            editor.molecule.atoms.first().map(|a| a.element.as_str()),
            Some("Xx"),
            "text: should be delivered as typed characters, not as key chords",
        );
    }

    /// Text sent on the frame the label editor first appears lands in it.
    #[test]
    fn text_on_the_label_editors_first_frame_is_not_dropped() {
        let ctx = egui::Context::default();
        let mut editor = ChemStructEditor::default();
        for spec in ["c", "`"] {
            kbd_frame(&ctx, &mut editor, spec);
        }
        run_frame(&ctx, CANVAS, &mut editor, vec![egui::Event::Text("Xx".to_string())]);
        assert_eq!(
            editor.label_edit.as_ref().map(|(_, t)| t.as_str()),
            Some("Xx"),
            "text on the editor's very first frame must replace the pre-filled element",
        );
    }

    /// No pointer means no hover, even on a canvas containing the screen origin (so this tests
    /// the widget, not the harness's [`CANVAS`] offset).
    #[test]
    fn no_pointer_means_no_hover_even_on_an_origin_canvas() {
        let ctx = egui::Context::default();
        let mut editor = ChemStructEditor::default();
        let origin_canvas = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));

        for _ in 0..2 {
            let (events, modifiers) = chord("o");
            run_frame_with_modifiers(&ctx, origin_canvas, &mut editor, events, modifiers);
            assert!(
                editor.hovered_atom.is_none() && editor.hovered_bond.is_none(),
                "a pointerless frame must not fabricate hover",
            );
        }
        assert_eq!(editor.last_mouse_mol, [0.0, 0.0], "a pointerless frame must not move the insertion cursor",);
        assert_eq!(
            editor.molecule.atoms.len(),
            2,
            "both keypresses should place an atom; a phantom hover would divert the second",
        );
    }

    /// [`canonical_key`](crate::molecule::canonical::canonical_key) (a WL refinement, so
    /// collisions are possible) tells all 125 distinct fixtures apart.
    #[test]
    fn every_fixture_has_a_distinct_canonical_key() {
        use crate::molecule::canonical::canonical_key;
        use std::collections::HashMap;

        let mut seen: HashMap<String, String> = HashMap::new();
        for (name, mol) in all_fixtures() {
            if let Some(prev) = seen.insert(canonical_key(&mol), name.clone()) {
                panic!("canonical_key collision between distinct structures: {prev} and {name}");
            }
        }
        assert_eq!(seen.len(), 125, "expected 125 fixtures on disk");
    }

    /// Identity survives re-ordering: a keyboard-built structure never shares atom ids or
    /// ordering with a fixture.
    #[test]
    fn fixtures_are_isomorphic_to_their_own_reordering() {
        use crate::molecule::canonical::{canonical_key, is_isomorphic};

        for (name, mol) in all_fixtures() {
            let shuffled = reverse_atom_order(&mol);
            assert_eq!(canonical_key(&mol), canonical_key(&shuffled), "{name}: canonical key changed under reordering",);
            assert!(is_isomorphic(&mol, &shuffled), "{name}: not isomorphic to itself reordered");
        }
    }

    /// Rebuild a molecule with atoms added in reverse order, so every id and index differs.
    fn reverse_atom_order(mol: &crate::molecule::Molecule) -> crate::molecule::Molecule {
        let mut out = crate::molecule::Molecule::default();
        let mut id_map = std::collections::HashMap::new();
        for a in mol.atoms.iter().rev() {
            id_map.insert(a.id, out.add_atom(a.element.clone(), a.pos, a.charge));
        }
        for b in mol.bonds.iter().rev() {
            // Swap begin/end too, to catch any residual endpoint-order sensitivity.
            let nb = out.add_bond(id_map[&b.end], id_map[&b.begin], b.order.clone());
            if let Some(bond) = out.bond_by_id_mut(nb) {
                bond.stereo = b.stereo.clone();
                bond.double_position = b.double_position.reversed();
            }
        }
        out
    }

    #[test]
    fn the_goal_set_is_the_generator_script_output() {
        assert_eq!(
            script_fixtures().len(),
            123,
            "the keyboard-only goal is defined as gen_test_structures.py's output",
        );
    }

    #[test]
    fn keyboard_only_frames_place_and_track_a_hotspot() {
        let editor = type_keys("o");
        assert_eq!(editor.molecule.atoms.len(), 1, "`o` should place one atom");
        assert!(editor.hovered_atom.is_none());
        assert!(
            editor.hotspot_atom.is_some(),
            "placing at the cursor must set the hotspot, or nothing can be built from it",
        );
    }
}
