# chembuider-rs

*[日本語版 README →](README.ja.md)*

An [egui](https://github.com/emilk/egui) widget library for drawing and editing **2D chemical
structure diagrams** in Rust — skeletal formulas, stereo bonds, ring & functional-group
templates, automatic 2D clean-up, MOL2 / SMILES export, and (on Windows) ChemDraw-compatible
clipboard interop.

The core type is [`ChemStructEditor`](src/widget/mod.rs): an immediate-mode widget you hold in
your app and render each frame with `editor.ui(ui)`. Everything app-specific (toolbar, menus,
file dialogs) lives in your host application — see [`examples/editor.rs`](examples/editor.rs)
for a complete one.

## Features

- **Drawing tools** — Select, Bond, and Eraser, with hover highlighting and snapping.
- **Atoms & elements** — single-key placement of heteroatoms and charges; carbons are drawn
  implicitly with implicit hydrogens (CH₃, OH, NH₂ …) and subscripts.
- **Rich labels** — atom labels render with true baseline-aligned subscripts and
  superscripts (NH₃⁺, SO₄²⁻); custom labels support a lightweight markup for scripts,
  bold, and italics (see [Rich text labels](#rich-text-labels)).
- **Bonds** — single / double / triple (cycle by clicking), plus wedge, hash, bold, dashed,
  and wavy stereo bonds.
- **Templates** — rings (3–10 membered), zig-zag chains, benzene, and a library of built-in
  functional-group **fragments** (Boc, Cbz, CF₃, CO₂Me, TMS, BPin, …) you can extend.
- **Edit gestures** — lasso / `Ctrl`-drag rectangle / double-click selection, drag (or `Shift`-drag from anywhere) to move, `Alt`-drag to rotate,
  drag onto an atom to bond, `Delete` to remove.
- **2D clean-up** — force-directed layout relaxation that runs on a background thread (never
  freezes the UI) and can be cancelled. Each structure is then turned so that the bond that was
  nearest to level is exactly level (`ChemStructEditor::straighten`: or upright, or not at all); one
  bond selected is that bond instead.
- **Reactions laid alike** — the product is turned until its part in common with the first reactant
  found in it lies as that does, and the other reactants as their parts of it (`align_reactions()`, and
  part of the reaction clean-up). Nothing is mirrored; what is drawn as the mirror image is reported.
- **Valence hints** — over-bonded atoms are flagged with a red dashed circle.
- **Export** — Tripos **MOL2** via `molecule::mol2::to_mol2_string`, and canonical **SMILES**
  via `molecule::smiles::to_smiles` (Kekulé, deterministic, no stereochemistry).
- **Clipboard (Windows)** — copy/paste structures as ChemDraw-compatible **CDX**, a
  transparent **image**, and an **OLE** object, so a paste into PowerPoint embeds an editable
  ChemDraw drawing.

## Quick start

Try the bundled editor application:

```sh
cargo run --example editor
```

## Using the widget in your own app

Add the crate and a matching egui/eframe:

```toml
[dependencies]
chembuider-rs = { git = "https://github.com/IndigoCarmine/chembuider-rs" }
eframe = "0.37"
```

The widget depends only on `egui` (re-exported as `chembuider_rs::egui` so you always get a
version-matched API). Drop it into any `egui::Ui`:

```rust
use chembuider_rs::{egui, ChemStructEditor};

#[derive(Default)]
struct MyApp {
    editor: ChemStructEditor,
}

impl eframe::App for MyApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        // Draw the editor and process this frame's input.
        // Returns `true` on frames where the molecule was modified.
        let _changed = self.editor.ui(ui);
    }
}
```

`ChemStructEditor::default()` performs **no file I/O** — it ships with built-in shortcuts and
fragments (`Config::embedded()`). To load user shortcuts/fragments from disk instead, assign
`editor.config = Config::load();` (this is what the example app does).

## Controls

### Tools

| Tool | Actions |
| --- | --- |
| **Select** | Click / lasso-drag to select · `Ctrl`-drag (`⌘` on macOS) a rectangle, in any tool, to add what it encloses to the selection · double-click for the whole molecule · `Ctrl`+`A` (`⌘`+`A` on macOS) for everything · double-click empty canvas to fit the whole drawing to the view (in every tool but Bond, Arrow and Text, whose click there draws) · drag to move, or `Shift`-drag (in any tool but Arrow and Curly arrow) to move the selection from wherever the drag starts · drag the round knob above the selection to move it, as `Shift`-drag does · drag the curved arrow beside it to rotate in 15° steps (`Shift`: freely), or `Alt`-drag to rotate · `Ctrl`+`R` (or double-click the curved arrow) to type an angle · `Ctrl`+`Shift`+`F` (or the button left of the curved arrow) to flip the selection over the one bond that leaves it · `Delete` to remove |
| **Bond** | Click an atom of another element than the chosen one to make it that element, or one of the same element to extend a chain · drag atom→atom to draw a bond · click a bond to cycle single/double/triple |
| **Eraser** | Click an atom or bond to remove it; drag to remove everything the pointer passes over |
| **Shape** | Drag or click to draw what no other tool does: resonance, retrosynthesis and other arrows, chemical symbols (a click on an atom puts a lone pair beside it), shapes, orbitals, TLC plates · drag the handles of a selected one to reshape it (see `ShapeKind` and `PageShape`) |

In every tool, the mouse wheel (or a pinch) zooms about the cursor, and a middle- or
right-button drag pans the view. So does a two-finger swipe on a trackpad on macOS; elsewhere
egui cannot tell it from a wheel, and it zooms. Shift+wheel pans sideways. The tools' drags above use the left button, so a middle- or
right-button drag only pans: it neither lassoes, selects nor moves atoms. A right-button drag
pans once the pointer has moved a few pixels; a right click that moves less is still a click,
which opens the host's context menu (a drag never does).

### Keyboard

While hovering the canvas, single keys place elements, fragments, and templates. On macOS, `⌘` does what
`Ctrl` does (`Ctrl` works too). A few examples:

| Key | Result |
| --- | --- |
| `o` / `n` / `s` / `f` | OH · NH₂ · SH · F |
| `O` / `N` | bare O · bare N atom |
| `2` | carbonyl (=O) |
| `a` / `3` | benzene ring |
| `4`–`8` | 4- to 8-membered ring |
| `z` / `Z` | zig-zag chain |
| `+` / `-` | increase / decrease charge (on a lone N: NH₄⁺ / NH₂⁻) |
| `Ctrl`+`K` | clean up layout |
| `Ctrl`+`Z` | undo |
| `Ctrl`+`Y` / `Ctrl`+`Shift`+`Z` | redo |
| `Ctrl`+`C` / `Ctrl`+`V` | copy / paste (Windows) |
| `Esc` | give up the drag in progress or close the open input box, keeping the selection; otherwise clear the selection (in every tool) |
| `Ctrl`+`0` | fit the whole structure to the view (so does a double-click on empty canvas) |
| `Ctrl`+`1` / `2` / `3` / `4` | switch to the Select / Bond / Eraser / 3D rotate tool |

While a text field has focus (the label editor or a toolbar field), the canvas ignores the
tools' keys, mouse gestures, and middle- and right-button pan, as well as `Ctrl`+`C` / `Ctrl`+`V` and
`Ctrl`+`0`; undo/redo, `Ctrl`+`K`, and `Ctrl`+`1`–`4` still act on the canvas. While a
clean-up runs, the tools' keys and mouse gestures and the middle- and right-button pan are off;
`Ctrl`+`K` (stop), `Ctrl`+`0`, zoom, `Ctrl`+`1`–`4`, and copy/paste still work. An undo
cancels the clean-up and restores the structure from before it; a redo or a paste first stops the
clean-up where it is. See
[docs/MANUAL.ja.md](docs/MANUAL.ja.md) §2 for the full table.

Over a bond, a key that has a meaning on bonds acts on the bond (`w` wedge, `h` hashed wedge, `b` bold,
`d` dashed; a wedge is narrow at the atom nearer the pointer) even where it also names an element.

Keys typed one after the other build on: a fragment can have a second attachment position
(`next_attach_idx` in its JSON, optional), and after a key has drawn it the next one acts there,
ahead of the atom under the pointer, until the pointer moves. Chains, `e` and rings have one: with
the pointer on a ring atom `1` `q` is a methoxy group. The others leave the target alone. After a ring
it is the atom where the same ring key again finds room; it is marked, and every key acts on it.

Over a reaction arrow `t` opens a box for the conditions above it, and `Tab` the one below (so
does a double-click with the Select tool; `edit_conditions_from_menu()` for a host's menu). They are ordinary
texts, placed on the arrow as below, and clear of a structure drawn there; the ones an arrow has are
opened again.

Any text, structure or symbol can be placed over or under a straight arrow: let it go there in a drag
(where it will be is shown), or call `place_on_arrow(ArrowSide::Above)` for the selection. It is centred on
the shaft and its box is `arrow_gap` points (5) clear of it, several on one side one further out than the
other; a gap less than the arrow's head reaches out is counted from the head for what would touch that. It
stays so when the arrow is moved, turned or made longer, when it changes itself and when things are cleaned
up, until it is dragged away, bonded to a structure that is on no arrow, or `take_off_arrow()` is called.
In a layout frame it is part of the arrow's cell: the row leaves room for it, and off the arrow, or when
that is deleted, it is a member of the row. A drawing keeps the gap it has (`placed_arrow_gap()`); a new
`arrow_gap` is for drawings with nothing placed yet, and `set_arrow_gap()` changes what is placed too. A "+"
and a box round something placed are not placed by a drag. `Molecule`'s JSON keeps it (`on_arrows`, left out when there is none);
ChemDraw files have the positions only.

A structure can be given a name (`name_structure()` opens the text box under it) and be used by it:
`place_label()` puts a label on the page that is read as that structure wherever the chemistry counts, and
follows its edits (`molecule::compound`). In a text it is a label only where it is marked as one (`FormatChange::Label`, like bold;
`{#:1} (1.2 eq), K2CO3` in the markup), never because of what it says. For chemistry of your own read `Molecule::resolve_compounds()`.
A label takes no bonds; `ChemStructEditor::compound_notices` says why an edit was not made. CDX and CDXML
files have the structure inside the label.

A reaction table (`insert_reaction_table()`) has a column for each substance of its arrow: the structures
before it, those drawn over or under it, and what the texts there name. `K2CO3 (2 eq), Pd(PPh3)4 (5 mol%),
dioxane/H2O (4:1), 80 °C` gives four, with their equivalents; the temperature is none
(`reaction::conditions` has the rules, `reaction::reagents` the names). The columns follow the text; what is
typed in the table goes before it and stays with its substance. A name that is not known is a column
with that name and no mass. So is one that can be read in two ways (`PtBu2Me`), and an amount is entered only
where it is clear of what it is: not a yield, a range, or one behind a temperature. A content that is stated
and cannot be read as a number by weight (`≤77%`, `30% w/v`, `conc.`) leaves the masses blank, too
(`WrittenReagent::unclear`). A typed value outdoes what the text says against it. Nothing on the arrow is limiting unless it is chosen. Tables of files written
before this are left without the text's columns (`ReactionTable::written`). In a ChemDraw file a tag on the
column says that it is of the text; a grid without such tags keeps the columns it has.

A ChemDraw file does not say which arrow a table is of, and a reader takes the nearest. Where that is not the
table's own, the arrow and the grid are marked with the same key (`molecule::cdx_table_arrow` has the rules), so
that the table finds its arrow again after another program saved the file. When the arrow is no longer there, the
table goes to no other: it keeps the columns it has in the file (`ReactionTable::ARROW_GONE`). Insert it anew to
have its columns follow the drawing.

With two or more atoms selected, an atom key, `x` or a label (`t`) used on one of them goes to all
of them in one undo step: click three OH groups, press `t`, type `OC12H25`, `Enter`. A molecule
selected whole is not written over: there the key acts on the one atom.

Selected atoms can be nudged with `Shift`+arrows (or `Ctrl`+arrows) and rotated with
`Alt`+arrows. The full, user-editable key map lives in
[`assets/default_config.json`](assets/default_config.json).

egui's default `zoom_with_keyboard` option also treats `Ctrl`+`0` as "reset GUI zoom", so if
the GUI scale was changed with `Ctrl`+`+`/`-`, the same key resets it too. A host app can turn
that off with `ctx.options_mut(|o| o.zoom_with_keyboard = false)`.

## Rich text labels

Atom labels are drawn by a dedicated rich-text renderer (`widget::rich_text`) that lays each
styled run out as its own galley and places it with real baseline arithmetic, so subscripts,
superscripts, bold, and italics stay crisp at any zoom. Hydrogen counts become subscripts and
charges become superscripts automatically (NH₃⁺, SO₄²⁻).

Labels follow ChemDraw drawing conventions: the element symbol itself (not the label's
bounding box) is centered on the atom position, hydrogens flip to the atom's free side when
its bonds come from the right (HO–, H₂N–), and bonds are trimmed at the label boundary
instead of striking through the text. Rendering across many structures can be checked with
`cargo run --example render_gallery`, which draws the RDKit-generated fixtures in
`tests/fixtures/rendering/` headlessly (raw and after 2D clean-up) into BMP contact sheets.

Custom labels (press `t` on an atom to edit; `` ` `` does the same) and the standalone `RichLabel` widget accept
a lightweight markup:

| syntax          | result                                |
|-----------------|---------------------------------------|
| `_2` / `_{aq}`  | subscript (one char / braced group)   |
| `^+` / `^{2-}`  | superscript (one char / braced group) |
| `**text**`      | bold                                  |
| `//text//`      | italic                                |
| `\x`            | literal `x` (escape)                  |
| `{#:2a}`        | the label of a structure of the drawing |

So `CO_2Et` renders as CO₂Et and `//t//Bu` as *t*Bu. The renderer is exported for host apps:

```rust
use chembuider_rs::{RichLabel, RichText};

ui.add(RichLabel::new("[Cu(NH_3)_4]^{2+}").size(20.0)); // as an egui widget
RichText::parse("SO_4^{2-}")                            // or paint directly
    .paint(&painter, pos, egui::Align2::CENTER_CENTER, &style);
```

## Language

The widgets' labels, menus and messages (the Analysis panel, the bond menu, the ibisOffice
editor) come in Japanese, English, Simplified and Traditional Chinese, Spanish, French,
German, Brazilian Portuguese, Korean, Russian and Italian. Set the language once for the
whole process:

```rust
use chembuider_rs::i18n::{self, Language};

i18n::set_language(Language::Ko);
// or from a BCP-47 tag / POSIX locale
i18n::set_language(Language::from_tag("zh-TW").unwrap_or(Language::En));
```

Until it is set, nothing changes: the widgets are in English, or in Japanese where the older
per-widget flags ask for it (`AnalysisPanel::ja`, `bond_menu(ui, bond, true)`). IUPAC names
are English in every language. Chinese, Japanese and Korean labels need a font that has
them: `widget::fonts::add_cjk_ui_font(&mut fonts, language)` adds a system one (YaHei /
JhengHei / Malgun Gothic, PingFang SC / TC / Apple SD Gothic Neo, Noto Sans CJK SC / TC / KR
first for those languages; a Japanese font otherwise).

## Configuration

`Config` holds the key shortcuts, drawing style (label size, bond widths, dash spacing, …),
and fragment library. Defaults are compiled into the crate; `Config::load()` additionally
reads `chembuilder_config.json` and a `fragments/` directory from the working directory, and
`Config::save()` writes them back. `Config::load_from(dir)` and `Config::save_to(dir)` do the
same in a directory of the program's choosing (such as the user's config directory), so the
settings do not depend on where the program was started; `Config::is_saved_in(dir)` tells
whether a directory holds a saved config. New fragments can be saved straight from the example
app's toolbar.

## Editing ChemDraw objects in ibisOffice

`chembuilder-office` (feature `office`, Windows) is an external editor for
[ibisOffice](https://github.com/IndigoCarmine/ibis-office): its embedded structures are ChemDraw
objects (`ChemDraw_x64.Document.6.0`, the CDX in `CONTENTS`), so a file saved in ibisOffice opens
in PowerPoint/Word/Excel with ChemDraw, and the other way round.

```sh
cargo build --release --features office --bin chembuilder-office
target/release/chembuilder-office --install-ibis-handler   # writes %APPDATA%\ibisOffice\embed-handlers\chembuilder.toml
```

In ibisOffice, then:

- double-click a ChemDraw object to edit it here; each edit goes back to the document;
- Ctrl+V a structure copied in ChemDraw (or ChemBuilder) to paste it as a ChemDraw object;
- Insert ▸ Object ▸ ChemBuilder for a new one, or ▸ From File for a `.cdx`;
- Ctrl+C an object to paste it into Office or ChemDraw.

ChemDraw's own pictures of objects (vector EMF) are drawn by ChemBuilder on the screen; the
file keeps them until an object is edited. Run by hand, `chembuilder-office file.cdx` edits a
CDX file. The protocol is implemented from ibisOffice's published description and shares no
code with it.

## Platform support

The editor is cross-platform. The CDX / image / OLE **clipboard** features are Windows-only
(gated behind `#[cfg(windows)]`); on other platforms copy/paste falls back to plain text.

The example uses eframe's **glow** (OpenGL) backend rather than wgpu, to sidestep a wgpu-hal
Direct3D12 build issue on current Windows toolchains.

## Project layout

```
src/lib.rs            library root & public API
src/widget/           the ChemStructEditor widget (drawing + interaction)
src/molecule/         data model, MOL2, SMILES, 2D clean-up, CDX/image/OLE (Windows)
src/config.rs         shortcuts, style, fragment library
src/bin/clipdump.rs   diagnostic tool: dump clipboard formats (Windows)
examples/editor.rs    full host application
examples/render_gallery.rs  headless BMP gallery of the rendering fixtures
scripts/gen_test_structures.py  RDKit generator for tests/fixtures/rendering/
assets/               default config + built-in fragment JSON
```

## Known limitations

Saving into a ChemDraw document (`molecule::cdx::merge_into_cdx`, which saving as CDXML goes
through too) keeps the document's settings, the objects the editor does not show, and what
ChemDraw says of each atom and bond that the editor does not model: isotopes, radicals,
enhanced stereo, query restrictions and query bond orders, element lists and generic nicknames
(`R`), atom numbers and other programs' object tags. The editor neither shows nor edits these;
it writes them back as long as the edit leaves them true. An atom whose element is changed
loses them, an atom's enhanced stereo goes when its bonds change, and a bond's query order when
its order or stereo changes. What still does not survive a save:

- CIP labels (R/S, E/Z), bond geometries and chemical warnings that ChemDraw stored: an edit
  may make them untrue, so they are left out. So are ChemDraw's z-orders, atom ids and "needs
  clean" flags, which ChemDraw gives anew whenever it saves.
- The hidden structure of an abbreviation (nickname) that is bonded to something, and link nodes, multi- and
  variable-attachment nodes, alternative groups and formula nodes: they are written back as
  text labels.
- Properties that name other objects by id (a node's bond ordering, a bond's circular ordering,
  crossing bonds and attachment points), and objects elsewhere in the document that name a
  node, bond or fragment (other than the brackets, curved arrows and reaction tables the editor
  reads): ids are given anew when the structures are written.
- A fragment's own properties and object tags (other than this library's drop shadow).
- In CDXML, an attribute the CDXML codec does not know (one a newer ChemDraw added) is not
  read, and a property read from CDX that CDXML has no name for is not written.
- A new document (`molecule_to_cdxml`, `molecule_to_cdx_document`) has the shapes read from a page
  (rectangles, ovals, orbitals, TLC plates, …) as the kinds of object they were. The design of
  orbitals and TLC plates is this library's: ChemDraw shows them in its own.
- A structure pasted from ChemDraw's clipboard keeps only what the editor models.

## Status

Pre-1.0 and evolving; the public API may change between minor versions.

## License

Copyright © 2026 IndigoCarmine.

Licensed under the either of [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option (MIT OR Apache-2.0).

The fonts in `assets/fonts` are [Arimo](https://github.com/googlefonts/arimo), under the
[SIL Open Font License 1.1](assets/fonts/OFL.txt). A program built with this library contains them.
