//! Backend-independent geometry + style for drawing a molecule: the single source of geometry
//! for both the editor canvas (`draw.rs`) and the exported image (`molecule::image`), so the two
//! look the same. It produces a [`MoleculeScene`] of backend-neutral primitives.
//!
//! Primitives are in *target pixels*. [`RenderTransform`] maps molecule coordinates to pixels
//! (`coord_scale`, `offset`) and scales visual sizes (bond widths, font size, offsets) by
//! `visual_scale`. The editor passes `coord_scale = zoom * SCALE_FACTOR`, `visual_scale = zoom`;
//! the exporter passes `SCALE_FACTOR` and `1`, so both agree at zoom 1.

use std::collections::HashMap;
use std::sync::Arc;

use egui::text::LayoutJob;
use egui::{Color32, Pos2, Rect, Vec2};

use crate::config::StyleConfig;
use crate::molecule::lookup::{AtomLookup, MolIndex};
use crate::molecule::{
    ArrowKind, ArrowLine, BondOrder, BondStereo, Bracket, CurlyArrow, CurlyKind, DoublePosition, Molecule, PageObject,
    PageShape, PageText, ReactionTable, TextAlign,
};
use crate::reaction::edit::CellRef;
use crate::widget::rich_text::{RichText, SpanStyle};

use super::rich_text::{RichGalley, RichTextStyle};
use crate::molecule::cdx_shape::{Shapes, Shown, When};
use crate::molecule::depict::{atom_label, folded_h, should_show_label};

/// Arrowhead proportions, in line widths: what ChemDraw 25 writes for a new reaction arrow
/// (`HeadSize="2250" ArrowheadCenterSize="1969" ArrowheadWidth="563"`, hundredths of the line
/// width). The head is `ARROW_HEAD_LENGTH` long, `2 × ARROW_HEAD_HALF_WIDTH` wide, and its back
/// is notched: the shaft meets it `ARROW_HEAD_CENTER` behind the tip.
pub const ARROW_HEAD_LENGTH: f32 = 22.5;
/// See [`ARROW_HEAD_LENGTH`].
pub const ARROW_HEAD_CENTER: f32 = 19.69;
/// See [`ARROW_HEAD_LENGTH`].
pub const ARROW_HEAD_HALF_WIDTH: f32 = 5.63;
/// Distance between the two shafts of an equilibrium arrow, in line widths.
pub const ARROW_SHAFT_SPACING: f32 = 6.0;
/// A curly arrow's head, in line widths: smaller than a reaction arrow's
/// ([`ARROW_HEAD_LENGTH`]), as it is drawn among the atoms, but still notched.
pub const CURLY_HEAD_LENGTH: f32 = 11.0;
/// See [`CURLY_HEAD_LENGTH`].
pub const CURLY_HEAD_CENTER: f32 = 9.0;
/// See [`CURLY_HEAD_LENGTH`].
pub const CURLY_HEAD_HALF_WIDTH: f32 = 3.6;
/// The radius of a lone pair's dot, and the distance between the two dots' centres, in line
/// widths.
pub const LONE_PAIR_DOT_RADIUS: f32 = 1.6;
/// See [`LONE_PAIR_DOT_RADIUS`].
pub const LONE_PAIR_DOT_SPACING: f32 = 5.5;
/// ChemDraw's points to a molecule unit: its 14.4 pt bond is 1.5.
const PT_PER_UNIT: f32 = 9.6;
/// Baseline-to-baseline distance of a page text's lines, in font sizes.
pub const TEXT_LINE_HEIGHT: f32 = 1.2;

// Fixed internal detail (not user-tunable): hash-wedge line count and wavy-bond resolution.
const HASH_COUNT: usize = 6;
const WAVY_STEPS: usize = 16;

/// Maps molecule coordinates to target pixels and scales visual sizes. See the module docs.
#[derive(Clone, Copy, Debug)]
pub struct RenderTransform {
    /// Molecule units → pixels for atom positions.
    pub coord_scale: f32,
    /// Added (in pixels) after scaling — the editor's `center + pan`, the exporter's margin.
    pub offset: Vec2,
    /// Multiplier for visual sizes (widths, offsets, font size). `zoom` in the editor, `1` on export.
    pub visual_scale: f32,
}

impl RenderTransform {
    pub fn apply(&self, p: [f32; 2]) -> Pos2 {
        Pos2::new(p[0] * self.coord_scale + self.offset.x, p[1] * self.coord_scale + self.offset.y)
    }
}

/// A laid-out atom label: the galley plus the screen rect it occupies. The rect is positioned so
/// the label's *element symbol* (not the bounding box) is centered on the atom position.
pub struct SceneLabel {
    pub galley: RichGalley,
    /// The galley's line box, where it is painted.
    pub rect: Rect,
    /// What the letters themselves cover ([`RichGalley::ink_rect`]), inside `rect`: where bonds
    /// to the atom stop and what the white background hides. The line box is too tall: it would
    /// swallow a steep bond between two labels (an N–H at 60°).
    pub mask: Rect,
    /// The bonds are drawn over it (a ChemDraw document's stacking order), not it over them.
    pub under_bonds: bool,
}

/// A stroked line segment (bond line, hash, dash, wavy segment).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SceneStroke {
    pub a: Pos2,
    pub b: Pos2,
    pub width: f32,
}

/// The drawing primitives of one bond. `strokes` are stroked with the bond color; `fills` are
/// filled with the bond color (solid stereo wedges). Color is applied by the backend so the
/// editor can tint a hovered bond without changing the geometry.
pub struct SceneBond {
    pub bond_id: u32,
    pub strokes: Vec<SceneStroke>,
    pub fills: Vec<Vec<Pos2>>,
    /// Polygons drawn fainter than the bond's colour, over its `fills`: the strokes of a
    /// hand-drawn [`line style`](crate::molecule::Bond::line_style) (a pencil's passes, chalk). Empty for
    /// any other look.
    pub washes: Vec<Wash>,
    /// Polygons drawn before everything else of the bond, each in its own colour: a marker's
    /// band under its lines ([`Bond::underlay`](crate::molecule::Bond::underlay)).
    pub under: Vec<Wash>,
    /// The bond's own line colour (straight RGBA, [`Bond::color`](crate::molecule::Bond::color));
    /// `None` is the backend's default (black).
    pub color: Option<[u8; 4]>,
}

/// A polygon of a bond drawn in its colour (or `rgba`, its own) at `opacity` (of 255) of the
/// colour's own alpha.
#[derive(Clone, Debug, PartialEq)]
pub struct Wash {
    pub points: Vec<Pos2>,
    pub opacity: u8,
    /// Straight RGBA of its own; `None` is the bond's colour.
    pub rgba: Option<[u8; 4]>,
    /// The texture it is seen through, and where the texture lies; `None` for a plain fill.
    pub grain: Option<crate::render::texture::Grain>,
}

/// The drop shadow one structure casts ([`Molecule::structure_shadows`]) in target pixels: its
/// ring fills, bonds and labels drawn again in `color`, moved by `offset` and blurred by `blur`
/// (the blur radius, twice the Gaussian's standard deviation), behind every structure. What is
/// transparent casts none, as with an SVG shadow of the source's alpha.
#[derive(Clone, Debug, PartialEq)]
pub struct SceneShadow {
    pub offset: Vec2,
    pub blur: f32,
    /// Premultiplied, for the `Painter` backend.
    pub color: Color32,
    /// Straight RGBA, for the SVG/EMF backends.
    pub rgba: [u8; 4],
    /// What casts it: indices into the scene's [`ring_fills`](MoleculeScene::ring_fills) (as
    /// [`build_ring_fills`] makes them) and [`bonds`](MoleculeScene::bonds), and the atoms of
    /// the [`labels`](MoleculeScene::labels), in the molecule's order.
    pub ring_fills: Vec<usize>,
    pub bonds: Vec<usize>,
    pub labels: Vec<u32>,
}

/// The shadows the structures of `mol` cast under `xf`, one per shadowed structure, in order.
/// Lengths scale like atom positions, so each keeps its proportion at any zoom. `bonds` and
/// `labels` are the scene's.
pub fn build_shadows(
    mol: &Molecule,
    xf: RenderTransform,
    bonds: &[SceneBond],
    labels: &HashMap<u32, SceneLabel>,
) -> Vec<SceneShadow> {
    let structures = mol.structure_shadows();
    if structures.is_empty() {
        return Vec::new();
    }
    let index = MolIndex::new(mol);
    // The structure each atom is in (an index into `structures`).
    let mut structure_of: HashMap<u32, usize> = HashMap::new();
    for (k, (atoms, _)) in structures.iter().enumerate() {
        structure_of.extend(atoms.iter().map(|&a| (a, k)));
    }
    let mut out: Vec<SceneShadow> = structures
        .iter()
        .map(|(_, s)| SceneShadow {
            offset: Vec2::new(s.offset[0], s.offset[1]) * xf.coord_scale,
            blur: s.blur.max(0.0) * xf.coord_scale,
            color: color32(s.color),
            rgba: s.color,
            ring_fills: Vec::new(),
            bonds: Vec::new(),
            labels: Vec::new(),
        })
        .collect();
    let drawn_fills = mol.ring_fills.iter().filter(|rf| ring_fill_is_drawn(rf, &index));
    for (i, rf) in drawn_fills.enumerate() {
        if let Some(&k) = structure_of.get(&rf.atoms[0]) {
            out[k].ring_fills.push(i);
        }
    }
    let begin_of: HashMap<u32, u32> = mol.bonds.iter().map(|b| (b.id, b.begin)).collect();
    for (i, b) in bonds.iter().enumerate() {
        if let Some(&k) = begin_of.get(&b.bond_id).and_then(|a| structure_of.get(a)) {
            out[k].bonds.push(i);
        }
    }
    for atom in mol.atoms.iter().filter(|a| labels.contains_key(&a.id)) {
        if let Some(&k) = structure_of.get(&atom.id) {
            out[k].labels.push(atom.id);
        }
    }
    out
}

/// Straight RGBA as egui's (premultiplied) colour.
pub fn color32(rgba: [u8; 4]) -> Color32 {
    let [r, g, b, a] = rgba;
    Color32::from_rgba_unmultiplied(r, g, b, a)
}

/// A colored fill polygon (a ring interior), drawn behind everything else. `color` is the
/// premultiplied egui color (for the `Painter` backend); `rgba` is the original straight
/// (un-premultiplied) RGBA (for the SVG/EMF backends, which need the true channel values).
pub struct ScenePolygon {
    pub points: Vec<Pos2>,
    pub color: Color32,
    pub rgba: [u8; 4],
}

/// A piece of a shape on the page ([`PageShape`]).
pub enum SceneShape {
    Polygon(ScenePolygon),
    Text(SceneText),
}

/// Everything needed to draw a molecule, computed once and rendered by any backend. Draw order
/// is back-to-front: [`shapes_behind`](Self::shapes_behind), [`ring_fills`](Self::ring_fills), then [`bonds`](Self::bonds), then the white
/// label masks (each label's [`mask`](SceneLabel::mask) expanded by [`label_bg_pad`](Self::label_bg_pad)), then labels.
pub struct MoleculeScene {
    /// The shapes on the page (rectangles, ovals, …) that lie behind the structures, and behind
    /// everything else here.
    pub shapes_behind: Vec<SceneShape>,
    /// Those that lie over the structures, under the page objects.
    pub shapes_over: Vec<SceneShape>,
    pub ring_fills: Vec<ScenePolygon>,
    pub bonds: Vec<SceneBond>,
    pub labels: HashMap<u32, SceneLabel>,
    /// Padding of the white rectangle painted behind an atom label (already scaled).
    pub label_bg_pad: f32,
    /// Arrows and texts on the page ([`Molecule::objects`]), drawn over the structures.
    pub objects: Vec<SceneObject>,
    /// The drop shadows of the shadowed structures, drawn behind every structure's ring fills,
    /// bonds and labels.
    pub shadows: Vec<SceneShadow>,
}

/// One laid-out line of a page text: the galley and the rect it is painted in.
pub struct SceneText {
    pub galley: RichGalley,
    pub rect: Rect,
}

/// The drawing primitives of one page object: strokes and filled polygons (an arrow's shafts
/// and heads), laid-out text lines, and the rect covering all of it (for hit testing and
/// bounds). Color is up to the backend, as for [`SceneBond`].
pub struct SceneObject {
    pub object_id: u32,
    pub strokes: Vec<SceneStroke>,
    pub fills: Vec<Vec<Pos2>>,
    pub texts: Vec<SceneText>,
    pub rect: Rect,
}

impl MoleculeScene {
    /// Lay out labels, then build the bonds (trimmed at those labels) and ring fills of `mol`
    /// under `xf`. `layout` is the galley source, as for [`build_labels`].
    pub fn build(
        mol: &Molecule,
        style: &StyleConfig,
        xf: RenderTransform,
        layout: impl FnMut(LayoutJob) -> Arc<egui::Galley>,
    ) -> Self {
        let mut layout = layout;
        let mut scene = Self::build_structures(mol, style, xf, &mut layout, true);
        scene.objects = build_objects(mol, style, xf, &mut layout);
        scene
    }

    /// [`build`](Self::build) without the page objects, for a drawing that paints them its own
    /// way (the editor canvas) or not at all. Without `ring_fills` the scene has none, and its
    /// shadows cast none of theirs.
    pub fn build_structures(
        mol: &Molecule,
        style: &StyleConfig,
        xf: RenderTransform,
        layout: impl FnMut(LayoutJob) -> Arc<egui::Galley>,
        ring_fills: bool,
    ) -> Self {
        let look = look_applies(mol, style, xf).then(|| super::chemdraw_look::picture(mol, style)).flatten();
        let mut layout = layout;
        let (labels, bonds) = match &look {
            Some(look) => {
                let mut labels = look_labels(mol, look, xf, &mut layout);
                let bonds = look_bonds(mol, style, look, xf, &labels);
                // The bonds already stop at the letters; nothing is cut away under a label.
                labels.values_mut().for_each(|l| l.mask = Rect::NOTHING);
                (labels, bonds)
            }
            None => {
                let labels = build_labels(mol, style, xf, &mut layout);
                let bonds = build_bonds(mol, style, xf, &labels);
                (labels, bonds)
            }
        };
        let ring_fills = if ring_fills { build_ring_fills(mol, xf) } else { Vec::new() };
        let shadows = build_shadows(mol, xf, &bonds, &labels);
        let label_bg_pad = style.label_bg_pad * xf.visual_scale;
        let [shapes_behind, shapes_over] = build_shapes(mol, style, xf, look.is_some(), &mut layout);
        MoleculeScene {
            shapes_behind,
            shapes_over,
            ring_fills,
            bonds,
            labels,
            label_bg_pad,
            objects: Vec::new(),
            shadows,
        }
    }

    /// The pixel rect covering everything drawn, shadows included, plus every atom position of
    /// `mol` (bare atoms have no primitive of their own). `xf` must be the transform this scene
    /// was built with. `None` when there is nothing to cover.
    pub fn bounds(&self, mol: &Molecule, xf: RenderTransform) -> Option<Rect> {
        let mut r = Rect::NOTHING;
        for a in &mol.atoms {
            r.extend_with(xf.apply(a.pos));
        }
        for poly in &self.ring_fills {
            poly.points.iter().for_each(|p| r.extend_with(*p));
        }
        for shape in self.shapes_behind.iter().chain(&self.shapes_over) {
            match shape {
                SceneShape::Polygon(poly) => poly.points.iter().for_each(|p| r.extend_with(*p)),
                SceneShape::Text(text) => r = r.union(text.rect),
            }
        }
        for b in &self.bonds {
            for s in &b.strokes {
                r.extend_with(s.a);
                r.extend_with(s.b);
            }
            for f in b.fills.iter().chain(b.washes.iter().chain(&b.under).map(|w| &w.points)) {
                f.iter().for_each(|p| r.extend_with(*p));
            }
        }
        for l in self.labels.values() {
            r.extend_with(l.rect.min);
            r.extend_with(l.rect.max);
        }
        for shadow in &self.shadows {
            let cast = shadow_extent(shadow, &self.ring_fills, &self.bonds, &self.labels);
            if cast.min.x <= cast.max.x {
                r = r.union(cast);
            }
        }
        for o in self.objects.iter().filter(|o| o.rect.is_finite()) {
            r.extend_with(o.rect.min);
            r.extend_with(o.rect.max);
        }
        (r.min.x <= r.max.x && r.min.y <= r.max.y).then_some(r)
    }
}

/// The pixel rect `shadow` covers: what casts it (of `ring_fills`, `bonds` and `labels`, the
/// scene's), moved by its offset and grown by three standard deviations of its blur.
/// [`Rect::NOTHING`] when it is cast by nothing.
pub fn shadow_extent(
    shadow: &SceneShadow,
    ring_fills: &[ScenePolygon],
    bonds: &[SceneBond],
    labels: &HashMap<u32, SceneLabel>,
) -> Rect {
    let mut r = Rect::NOTHING;
    for poly in shadow.ring_fills.iter().filter_map(|&i| ring_fills.get(i)) {
        poly.points.iter().for_each(|p| r.extend_with(*p));
    }
    for b in shadow.bonds.iter().filter_map(|&i| bonds.get(i)) {
        for s in &b.strokes {
            r = r.union(Rect::from_two_pos(s.a, s.b).expand(s.width * 0.5));
        }
        b.fills.iter().flatten().for_each(|p| r.extend_with(*p));
        b.washes.iter().chain(&b.under).flat_map(|w| &w.points).for_each(|p| r.extend_with(*p));
    }
    for l in shadow.labels.iter().filter_map(|a| labels.get(a)) {
        r = r.union(l.rect);
    }
    if r.min.x > r.max.x {
        return Rect::NOTHING;
    }
    r.translate(shadow.offset).expand(1.5 * shadow.blur)
}

// ─── Label layout ─────────────────────────────────────────────────────────────

/// Lay out every visible atom label. Shared by the bond pass (endpoint trimming), the white
/// background pass and the label pass, so the baseline math runs once. `layout` is any galley
/// source: an `egui::Painter` (editor) or a standalone `Fonts` view (image export).
pub fn build_labels(
    mol: &Molecule,
    style: &StyleConfig,
    xf: RenderTransform,
    mut layout: impl FnMut(LayoutJob) -> Arc<egui::Galley>,
) -> HashMap<u32, SceneLabel> {
    let text_style = RichTextStyle::drawing(style.label_size * xf.visual_scale, Color32::BLACK);
    let colored = |c: Option<[u8; 4]>| c.map(|c| RichTextStyle { color: color32(c), ..text_style.clone() });
    let index = MolIndex::new(mol);
    let mut map = HashMap::new();
    for atom in &mol.atoms {
        if !should_show_label(&index, atom.id) {
            continue;
        }
        let label = atom_label(&index, atom);
        let galley = label.rich.layout_with(colored(atom.color).as_ref().unwrap_or(&text_style), &mut layout);
        let anchor = galley
            .char_range_rect(label.anchor_chars)
            .map(|r| r.center().to_vec2())
            .unwrap_or_else(|| galley.size() * 0.5);
        let sp = xf.apply(atom.pos);
        let rect = Rect::from_min_size(sp - anchor, galley.size());
        let mask = galley.ink_rect().map_or(rect, |ink| ink.translate(rect.min.to_vec2()));
        map.insert(atom.id, SceneLabel { galley, rect, mask, under_bonds: false });
    }
    map
}

// ─── ChemDraw's look ──────────────────────────────────────────────────────────

/// Points of a [`chemdraw_look::Picture`](super::chemdraw_look::Picture) in target pixels.
fn look_points(points: &[super::chemdraw_look::P], xf: RenderTransform) -> Vec<Pos2> {
    let scale = f64::from(xf.coord_scale) / super::chemdraw_look::PER_UNIT;
    let (x, y) = (f64::from(xf.offset.x), f64::from(xf.offset.y));
    points.iter().map(|p| Pos2::new((p[0] * scale + x) as f32, (p[1] * scale + y) as f32)).collect()
}

/// The text of `runs` laid out on ChemDraw's own baseline, and the rect it covers. Each character
/// is a part of its own, at its true distance: egui rounds a line's advances to whole pixels.
fn look_text(
    runs: &[super::chemdraw_look::LabelRun],
    color: Color32,
    xf: RenderTransform,
    layout: &mut impl FnMut(LayoutJob) -> Arc<egui::Galley>,
) -> (RichGalley, Rect) {
    let scale = xf.coord_scale / super::chemdraw_look::PER_UNIT as f32;
    let mut parts = Vec::new();
    let mut rect = Rect::NOTHING;
    for run in runs {
        let style = SpanStyle { font: Some(run.font), ..SpanStyle::default() };
        let text_style = RichTextStyle::drawing(run.size as f32 * scale, color);
        for &(c, x) in &run.chars {
            let galley = RichText::new().span(c.to_string(), style).layout_with(&text_style, &mut *layout);
            let start = look_points(&[[run.at[0] + x, run.at[1]]], xf)[0] - Vec2::new(0.0, galley.baseline());
            rect = rect.union(Rect::from_min_size(start, galley.size()));
            // From the picture's origin for now.
            parts.extend(galley.parts.into_iter().map(|mut part| {
                part.offset += start.to_vec2();
                part
            }));
        }
    }
    if parts.is_empty() {
        rect = Rect::from_min_size(Pos2::ZERO, Vec2::ZERO);
    }
    for part in &mut parts {
        part.offset -= rect.min.to_vec2();
    }
    (RichGalley { parts, size: rect.size() }, rect)
}

/// The labels of `look`.
fn look_labels(
    mol: &Molecule,
    look: &super::chemdraw_look::Picture,
    xf: RenderTransform,
    layout: &mut impl FnMut(LayoutJob) -> Arc<egui::Galley>,
) -> HashMap<u32, SceneLabel> {
    let mut map = HashMap::with_capacity(look.labels.len());
    for atom in &mol.atoms {
        let Some(runs) = look.labels.get(&atom.id) else { continue };
        let (galley, rect) = look_text(runs, atom.color.map_or(Color32::BLACK, color32), xf, layout);
        let mask = galley.ink_rect().map_or(rect, |ink| ink.translate(rect.min.to_vec2()));
        map.insert(atom.id, SceneLabel { galley, rect, mask, under_bonds: look.under.contains(&atom.id) });
    }
    map
}

/// Whether ChemDraw's look applies under `xf`: it is in its document's own sizes, so it is only
/// for a picture whose lines and letters are scaled as its positions are.
fn look_applies(mol: &Molecule, style: &StyleConfig, xf: RenderTransform) -> bool {
    style.chemdraw_look
        && mol.look.is_some()
        && (xf.coord_scale - super::SCALE_FACTOR * xf.visual_scale).abs() < 1e-3 * xf.coord_scale
}

/// A page object as its ChemDraw document draws it, if that says more than the editor does.
fn look_object(
    object: &PageObject,
    mol: &Molecule,
    style: &StyleConfig,
    xf: RenderTransform,
    layout: &mut impl FnMut(LayoutJob) -> Arc<egui::Galley>,
) -> Option<SceneObject> {
    let marks = super::chemdraw_look::marks(mol, object, style)?;
    let mut rect = Rect::NOTHING;
    let strokes: Vec<SceneStroke> = marks
        .lines
        .iter()
        .map(|&(a, b, w)| {
            let p = look_points(&[a, b], xf);
            let width = (w / super::chemdraw_look::PER_UNIT) as f32 * xf.coord_scale;
            rect = rect.union(Rect::from_two_pos(p[0], p[1]).expand(width * 0.5));
            SceneStroke { a: p[0], b: p[1], width }
        })
        .collect();
    let fills: Vec<Vec<Pos2>> = marks.fills.iter().map(|f| look_points(f, xf)).collect();
    fills.iter().flatten().for_each(|p| rect.extend_with(*p));
    let texts: Vec<SceneText> = marks
        .runs
        .iter()
        .map(|run| {
            let (galley, r) = look_text(std::slice::from_ref(run), Color32::BLACK, xf, layout);
            rect = rect.union(r);
            SceneText { galley, rect: r }
        })
        .collect();
    Some(SceneObject { object_id: object.id(), strokes, fills, texts, rect })
}

/// The bonds of `look`, and as [`build_bonds`] draws them those it has none for.
fn look_bonds(
    mol: &Molecule,
    style: &StyleConfig,
    look: &super::chemdraw_look::Picture,
    xf: RenderTransform,
    labels: &HashMap<u32, SceneLabel>,
) -> Vec<SceneBond> {
    let others: Vec<&crate::molecule::Bond> = mol.bonds.iter().filter(|b| !look.bonds.contains_key(&b.id)).collect();
    let mut others = if others.is_empty() {
        HashMap::new()
    } else {
        bonds_of(mol, others.into_iter(), style, xf, labels).into_iter().map(|b| (b.bond_id, b)).collect()
    };
    let colors: HashMap<u32, Option<[u8; 4]>> = mol.bonds.iter().map(|b| (b.id, b.color)).collect();
    look.order
        .iter()
        .filter_map(|&bond_id| match look.bonds.get(&bond_id) {
            Some(shapes) => Some(SceneBond {
                bond_id,
                strokes: Vec::new(),
                fills: shapes.iter().map(|s| look_points(s, xf)).collect(),
                washes: Vec::new(),
                under: Vec::new(),
                color: colors.get(&bond_id).copied().flatten(),
            }),
            None => others.remove(&bond_id),
        })
        .collect()
}

// ─── Page objects ─────────────────────────────────────────────────────────────

/// Primitives for every page object of `mol` (arrows and texts), in their order. Arrow lines are
/// as wide as bonds and their heads are sized in line widths, as ChemDraw sizes them; text is set
/// at the atom-label size. `layout` is the galley source, as for [`build_labels`].
pub fn build_objects(
    mol: &Molecule,
    style: &StyleConfig,
    xf: RenderTransform,
    mut layout: impl FnMut(LayoutJob) -> Arc<egui::Galley>,
) -> Vec<SceneObject> {
    mol.objects.iter().map(|o| build_object(o, mol, style, xf, &mut layout)).collect()
}

/// Primitives of one page object of `mol` (a table needs the structures it describes); see
/// [`build_objects`].
pub fn build_object(
    object: &PageObject,
    mol: &Molecule,
    style: &StyleConfig,
    xf: RenderTransform,
    layout: impl FnMut(LayoutJob) -> Arc<egui::Galley>,
) -> SceneObject {
    let mut layout = layout;
    let mut style = std::borrow::Cow::Borrowed(style);
    let mut shaft = Shaft::default();
    if let Some(look) = mol.look.as_ref().filter(|_| look_applies(mol, &style, xf)) {
        if let Some(drawn) = look_object(object, mol, &style, xf, &mut layout) {
            return drawn;
        }
        // The rest in the editor's shapes, with the document's lines.
        style.to_mut().bond_width *= (look.line * 20.0 / super::chemdraw_look::PER_UNIT) as f32 * super::SCALE_FACTOR
            / StyleConfig::default().bond_width;
        shaft = Shaft { bold: (look.bold / look.line) as f32, dash: (look.hash / look.line) as f32 };
    }
    let style = &*style;
    match object {
        PageObject::Arrow(a) => {
            let width = style.bond_width * xf.visual_scale;
            let (strokes, fills) = arrow_primitives(xf.apply(a.tail), xf.apply(a.head), a.kind, width);
            let strokes = lined(strokes, a.line, width, shaft);
            let mut rect = Rect::NOTHING;
            for st in &strokes {
                rect.extend_with(st.a);
                rect.extend_with(st.b);
            }
            fills.iter().flatten().for_each(|p| rect.extend_with(*p));
            if strokes.is_empty() {
                rect = Rect::from_center_size(xf.apply(a.tail), Vec2::splat(width));
            }
            SceneObject { object_id: a.id, strokes, fills, texts: Vec::new(), rect: rect.expand(width * 0.5) }
        }
        PageObject::Text(t) => {
            let texts = text_lines(t, style, xf, layout, look_applies(mol, style, xf));
            let rect = texts.iter().map(|l| l.rect).reduce(|a, b| a.union(b)).unwrap_or_else(|| {
                let size = style.label_size * xf.visual_scale;
                Rect::from_min_size(xf.apply(t.pos) - Vec2::new(0.0, size * 0.8), Vec2::new(1.0, size))
            });
            SceneObject { object_id: t.id, strokes: Vec::new(), fills: Vec::new(), texts, rect }
        }
        PageObject::Table(t) => build_table(t, mol, style, xf, layout).object,
        PageObject::Bracket(b) => build_bracket(b, mol, style, xf, layout),
        PageObject::Curly(c) => curly_with(c, mol, style, xf, shaft),
        // Painted behind or over the structures ([`build_shapes`]); here is only where it is.
        PageObject::Shape(s) => SceneObject {
            object_id: s.id,
            strokes: Vec::new(),
            fills: Vec::new(),
            texts: Vec::new(),
            rect: s.bounds().map_or(Rect::NOTHING, |[a, b]| Rect::from_two_pos(xf.apply(a), xf.apply(b))),
        },
    }
}

/// A curly arrow ([`crate::molecule::curly`]): its curved shaft, its head (whole, or half on the
/// outer side for a fish-hook) turned along the curve's last stretch, and the dots of the lone
/// pair it starts from. Lines are as wide as bonds and the head is sized in line widths, as for
/// a reaction arrow. An arrow that cannot be placed (an atom it names is gone) draws nothing.
pub fn build_curly(c: &CurlyArrow, mol: &Molecule, style: &StyleConfig, xf: RenderTransform) -> SceneObject {
    curly_with(c, mol, style, xf, Shaft::default())
}

fn curly_with(c: &CurlyArrow, mol: &Molecule, style: &StyleConfig, xf: RenderTransform, shaft: Shaft) -> SceneObject {
    let width = style.bond_width * xf.visual_scale;
    let Some(path) = crate::molecule::curly::geometry(mol, c) else {
        return SceneObject {
            object_id: c.id,
            strokes: Vec::new(),
            fills: Vec::new(),
            texts: Vec::new(),
            rect: Rect::NOTHING,
        };
    };
    let points: Vec<Pos2> = path.points.iter().map(|p| xf.apply(*p)).collect();
    let (strokes, mut fills) = curly_primitives(&points, c.kind, crate::molecule::curly::barb_left(&path), width);
    if let Some((middle, across)) = path.dots {
        let m = xf.apply(middle);
        let across = Vec2::new(across[0], across[1]) * (LONE_PAIR_DOT_SPACING * width * 0.5);
        for centre in [m + across, m - across] {
            fills.push(dot(centre, LONE_PAIR_DOT_RADIUS * width));
        }
    }
    let strokes = lined(strokes, c.line, width, shaft);
    let widest = strokes.iter().map(|s| s.width).fold(width, f32::max);
    let mut rect = Rect::NOTHING;
    points.iter().chain(fills.iter().flatten()).for_each(|p| rect.extend_with(*p));
    SceneObject { object_id: c.id, strokes, fills, texts: Vec::new(), rect: rect.expand(widest * 0.5) }
}

/// A filled round dot: a 12-sided polygon, round enough at the size of a lone pair's dot.
fn dot(centre: Pos2, radius: f32) -> Vec<Pos2> {
    (0..12)
        .map(|k| {
            let a = k as f32 * std::f32::consts::TAU / 12.0;
            centre + Vec2::new(a.cos(), a.sin()) * radius
        })
        .collect()
}

/// The shaft and head of a curly arrow along `points` (pixels, tail to tip), lines `width` wide.
/// A fish-hook's half head goes on the left of the curve's end when `barb_left`, else on its
/// right. The head points along the chord of the curve's last half head-length, and the shaft
/// stops at its notch. A head never takes more than half the curve.
pub fn curly_primitives(
    points: &[Pos2],
    kind: CurlyKind,
    barb_left: bool,
    width: f32,
) -> (Vec<SceneStroke>, Vec<Vec<Pos2>>) {
    let mut strokes = Vec::new();
    let mut fills = Vec::new();
    let total: f32 = points.windows(2).map(|w| w[0].distance(w[1])).sum();
    if points.len() < 2 || total < 1e-3 {
        return (strokes, fills);
    }
    let scale = (total * 0.5 / (CURLY_HEAD_LENGTH * width)).min(1.0);
    let head_len = CURLY_HEAD_LENGTH * width * scale;
    let center = CURLY_HEAD_CENTER * width * scale;
    let half = CURLY_HEAD_HALF_WIDTH * width * scale;
    // The point `back` along the curve from the tip.
    let at_from_tip = |back: f32| -> (Pos2, usize) {
        let mut left = back;
        for k in (1..points.len()).rev() {
            let step = points[k - 1].distance(points[k]);
            if step >= left && step > 0.0 {
                return (points[k] + (points[k - 1] - points[k]) * (left / step), k);
            }
            left -= step;
        }
        (points[0], 1)
    };
    let tip = *points.last().expect("two points at least");
    let (back, _) = at_from_tip(head_len * 0.5);
    let along = tip - back;
    if along.length() < 1e-4 {
        return (strokes, fills);
    }
    let dir = along / along.length();
    let notch = tip - dir * center;
    let base = tip - dir * head_len;
    // The shaft: the curve up to the notch's distance from the tip, then on to the notch.
    let (end, k) = at_from_tip(center);
    let mut shaft: Vec<Pos2> = points[..k].to_vec();
    shaft.push(end);
    shaft.push(notch);
    for w in shaft.windows(2) {
        if w[0].distance(w[1]) > 1e-4 {
            strokes.push(SceneStroke { a: w[0], b: w[1], width });
        }
    }
    // Left of the direction of travel, on a y-down screen.
    let left = Vec2::new(dir.y, -dir.x);
    match kind {
        CurlyKind::Pair => {
            fills.push(vec![tip, base + left * half, notch]);
            fills.push(vec![tip, notch, base - left * half]);
        }
        CurlyKind::Single => {
            let outer = if barb_left { left } else { -left };
            fills.push(vec![tip, base + outer * half, notch]);
        }
    }
    (strokes, fills)
}

/// Size of a bracket's label relative to the atom labels (ChemDraw: 7.5 pt beside 10 pt).
pub const BRACKET_LABEL_SCALE: f32 = 0.75;

/// A bracket pair as ChemDraw draws it: each mark across its crossing bond (lines as wide as
/// bonds), the label set small at the lower right of the closing one. A bracket whose atoms are
/// all gone draws nothing.
pub fn build_bracket(
    b: &Bracket,
    mol: &Molecule,
    style: &StyleConfig,
    xf: RenderTransform,
    mut layout: impl FnMut(LayoutJob) -> Arc<egui::Galley>,
) -> SceneObject {
    let width = style.bond_width * xf.visual_scale;
    let mut strokes = Vec::new();
    let mut texts = Vec::new();
    let mut rect = Rect::NOTHING;
    if let Some(g) = crate::molecule::bracket::geometry(mol, b) {
        for side in &g.sides {
            for line in crate::molecule::bracket::side_polylines(side, b.shape) {
                for w in line.windows(2) {
                    let (a, c) = (xf.apply(w[0]), xf.apply(w[1]));
                    rect.extend_with(a);
                    rect.extend_with(c);
                    strokes.push(SceneStroke { a, b: c, width });
                }
            }
        }
        let label = b.label.trim();
        if !label.is_empty() {
            let text_style =
                RichTextStyle::drawing(style.label_size * BRACKET_LABEL_SCALE * xf.visual_scale, Color32::BLACK);
            let galley = RichText::plain(label).layout_with(&text_style, &mut layout);
            let at = xf.apply(g.label_at);
            let r = Rect::from_min_size(Pos2::new(at.x, at.y - galley.baseline()), galley.size());
            rect = rect.union(r);
            texts.push(SceneText { galley, rect: r });
        }
    }
    // Nothing drawn: a rect that covers nothing (see `MoleculeScene::bounds`).
    let rect = if rect.is_finite() { rect.expand(width * 0.5) } else { Rect::NOTHING };
    SceneObject { object_id: b.id, strokes, fills: Vec::new(), texts, rect }
}

// ─── Reaction tables ──────────────────────────────────────────────────────────

/// ChemDraw's stoichiometry grid, in points (its text is 10 pt): from the grid's top to its
/// frames. The other `TABLE_` constants are the row height, from a row's top to its baseline,
/// the padding left of a cell's text (and right of the widest), the gap between the two
/// blocks, and from the frames' top up to the block titles' baseline.
pub const TABLE_FRAME_TOP: f32 = 15.0;
/// See [`TABLE_FRAME_TOP`].
pub const TABLE_ROW_HEIGHT: f32 = 15.0;
/// See [`TABLE_FRAME_TOP`].
pub const TABLE_BASELINE: f32 = 11.25;
/// See [`TABLE_FRAME_TOP`].
pub const TABLE_CELL_PAD: f32 = 7.5;
/// See [`TABLE_FRAME_TOP`].
pub const TABLE_BLOCK_GAP: f32 = 1.875;
/// See [`TABLE_FRAME_TOP`].
pub const TABLE_TITLE_RAISE: f32 = 3.75;
/// Letter spacing of the block titles (*R e a c t a n t s*), in points.
pub const TABLE_TITLE_TRACKING: f32 = 3.0;
/// The narrowest a value column gets, in points (a column with nothing in it yet).
pub const TABLE_MIN_COLUMN: f32 = 40.0;
/// Size of a unit after its number (`1.00`g), relative to the text.
pub const TABLE_UNIT_SCALE: f32 = 0.75;

/// A reaction table's primitives, and where each of its cells is (for picking the one to
/// edit): `cells` holds every value cell, labels and titles excluded, at its row's full height
/// and its column's full width.
pub struct TableScene {
    pub object: SceneObject,
    pub cells: Vec<(CellRef, Rect)>,
}

/// Whether a table of `mol` is drawn as ChemDraw's grid: only in a document ChemDraw wrote, shown
/// in its look.
pub(crate) fn table_is_chemdraws(mol: &Molecule, style: &StyleConfig) -> bool {
    style.chemdraw_look && mol.look.is_some()
}

/// Lay `table` out against the structures of `mol`: in a ChemDraw document as ChemDraw's grid
/// ([`chemdraw_table`]), else in the editor's own look ([`ruled_table`]). Sizes follow the atom
/// label size (taken as ChemDraw's 10 pt); rows and columns ([`grid_block`]) are the same in both,
/// so a table takes the same room on the page here and in ChemDraw.
pub fn build_table(
    table: &ReactionTable,
    mol: &Molecule,
    style: &StyleConfig,
    xf: RenderTransform,
    layout: impl FnMut(LayoutJob) -> Arc<egui::Galley>,
) -> TableScene {
    if table_is_chemdraws(mol, style) {
        chemdraw_table(table, mol, style, xf, layout)
    } else {
        ruled_table(table, mol, style, xf, layout)
    }
}

/// The text of one block of ChemDraw's grid, laid out, and the edges its columns get from it.
struct GridBlock {
    labels: Vec<RichGalley>,
    /// Each column's values, with their units.
    values: Vec<Vec<TableText>>,
    /// The left edge of the labels and of every column, then the block's right edge.
    column_x: Vec<f32>,
}

/// Lay out `block` as ChemDraw's grid has it, from `x0` on, a point being `pt`: columns as wide as
/// their widest text and its padding.
fn grid_block(
    block: &crate::reaction::table::TableBlock,
    x0: f32,
    pt: f32,
    layout: &mut impl FnMut(LayoutJob) -> Arc<egui::Galley>,
) -> GridBlock {
    let text_style = RichTextStyle::drawing(10.0 * pt, Color32::BLACK);
    let unit_style = RichTextStyle::drawing(10.0 * pt * TABLE_UNIT_SCALE, Color32::BLACK);
    let pad = TABLE_CELL_PAD * pt;
    let labels: Vec<_> =
        block.row_labels.iter().map(|l| RichText::plain(l.clone()).layout_with(&text_style, &mut *layout)).collect();
    let mut value = |c: &crate::reaction::table::Cell| {
        let value = c.text.layout_with(&text_style, &mut *layout);
        let unit = (!c.unit.is_empty()).then(|| RichText::plain(c.unit.clone()).layout_with(&unit_style, &mut *layout));
        (value, unit)
    };
    let values: Vec<Vec<_>> = block.columns.iter().map(|column| column.iter().map(&mut value).collect()).collect();
    let label_w = labels.iter().map(|g| g.size().x).fold(0.0, f32::max);
    let mut x = x0 + label_w + 2.0 * pad;
    let mut column_x = vec![x0, x];
    for column in &values {
        let w = column.iter().map(|(v, u)| v.size().x + u.as_ref().map_or(0.0, |u| u.size().x)).fold(0.0, f32::max);
        x += (w + 2.0 * pad).max(TABLE_MIN_COLUMN * pt);
        column_x.push(x);
    }
    GridBlock { labels, values, column_x }
}

/// The sizes of [`ruled_table`], in points.
mod ruled {
    /// Left of a row label, and right of a value: how far the rules reach past the text.
    pub const PAD: f32 = 3.0;
    /// How far short of its block's edge a rule stops where the other block is, to part the two.
    pub const INNER_INSET: f32 = 5.0;
    /// The least room left of a column's widest value.
    pub const MIN_GAP: f32 = 1.0;
    pub const TITLE_SIZE: f32 = 11.0;
    /// From the top rule up to the title's baseline.
    pub const TITLE_RAISE: f32 = 5.0;
    /// Between a number and its unit.
    pub const UNIT_GAP: f32 = 1.5;
    /// The bond width the rules are measured beside.
    pub const BOND: f32 = 0.6;
    pub const HEAVY_RULE: f32 = 1.0;
    pub const THIN_RULE: f32 = 0.5;
    /// Row labels and units, quieter than the values.
    pub const QUIET: egui::Color32 = egui::Color32::from_rgb(0x59, 0x59, 0x59);
}

/// A value of a table laid out, and its unit.
type TableText = (RichGalley, Option<RichGalley>);

/// A table with three horizontal rules to a block (over it, under its formulas and at its foot)
/// and nothing between columns: a bold title, grey row labels at the left, values and their
/// units at the right of their column, what the user entered in bold. Set in
/// [`table_font`](super::fonts::table_font), inside the columns of ChemDraw's grid
/// ([`grid_block`]); a column whose text is too wide for it in this font is set smaller.
fn ruled_table(
    table: &ReactionTable,
    mol: &Molecule,
    style: &StyleConfig,
    xf: RenderTransform,
    mut layout: impl FnMut(LayoutJob) -> Arc<egui::Galley>,
) -> TableScene {
    let blocks = crate::molecule::reaction_table::TableState::of(mol, table).blocks();
    let pt = style.label_size * xf.visual_scale / 10.0;
    // A point of the rules, which keep to the drawing's lines.
    let line = style.bond_width / ruled::BOND * xf.visual_scale;
    let font = super::fonts::table_font();
    let text_style = |scale: f32| RichTextStyle::drawing(10.0 * pt * scale, Color32::BLACK);
    let title_style = RichTextStyle::drawing(ruled::TITLE_SIZE * pt, Color32::BLACK);
    let quiet = SpanStyle { font, color: Some(ruled::QUIET), ..Default::default() };
    let origin = xf.apply(table.pos);
    let top = origin.y + TABLE_FRAME_TOP * pt;
    let row_height = TABLE_ROW_HEIGHT * pt;
    let baseline = |r: usize| top + r as f32 * row_height + TABLE_BASELINE * pt;
    let (pad, unit_gap) = (ruled::PAD * pt, ruled::UNIT_GAP * pt);

    let mut strokes = Vec::new();
    let mut texts = Vec::new();
    let mut cells = Vec::new();
    let mut place = |galley: RichGalley, x: f32, baseline: f32| {
        if !galley.parts.is_empty() {
            let rect = Rect::from_min_size(Pos2::new(x, baseline - galley.baseline()), galley.size());
            texts.push(SceneText { galley, rect });
        }
    };
    let mut x0 = origin.x;
    let mut bottom = top;
    let mut right_edge = x0;
    for (k, block) in blocks.iter().enumerate() {
        let edges = grid_block(block, x0, pt, &mut layout).column_x;
        let x1 = *edges.last().expect("one edge at least");
        // The rules' ends, and from a column's right edge to its values' end.
        let inset = |inner: bool| if inner { ruled::INNER_INSET * pt } else { 0.0 };
        let (rule_left, rule_right) = (x0 + inset(k > 0), x1 - inset(k + 1 < blocks.len()));
        let value_pad = x1 - rule_right + pad;

        let title = SpanStyle { font, bold: true, ..Default::default() };
        let title = RichText::new().span(block.title.clone(), title).layout_with(&title_style, &mut layout);
        place(title, rule_left + pad, top - ruled::TITLE_RAISE * pt);

        // `lay` at full size, or smaller where that is wider than `room`.
        let fit = |room: f32, lay: &mut dyn FnMut(f32) -> (Vec<TableText>, f32)| {
            let (texts, widest) = lay(1.0);
            if widest <= room { texts } else { lay(room / widest * 0.99).0 }
        };
        let labels = fit(edges[1] - rule_left - pad, &mut |scale| {
            let mut widest = 0.0_f32;
            let mut lay = |label: &String| {
                let g = RichText::new().span(label.clone(), quiet).layout_with(&text_style(scale), &mut layout);
                widest = widest.max(g.size().x);
                (g, None)
            };
            (block.row_labels.iter().map(&mut lay).collect(), widest)
        });
        for (r, (label, _)) in labels.into_iter().enumerate() {
            place(label, rule_left + pad, baseline(r));
        }
        for (c, column) in block.columns.iter().enumerate() {
            let (left, right) = (edges[c + 1], edges[c + 2]);
            let values = fit(right - value_pad - left - ruled::MIN_GAP * pt, &mut |scale| {
                let mut widest = 0.0_f32;
                let mut lay = |cell: &crate::reaction::table::Cell| {
                    let mut value = cell.text.clone();
                    for span in &mut value.spans {
                        span.style.font = font;
                        span.style.italic = false;
                    }
                    let value = value.layout_with(&text_style(scale), &mut layout);
                    let unit = (!cell.unit.is_empty()).then(|| {
                        let style = text_style(scale * TABLE_UNIT_SCALE);
                        RichText::new().span(cell.unit.clone(), quiet).layout_with(&style, &mut layout)
                    });
                    widest = widest.max(value.size().x + unit.as_ref().map_or(0.0, |u| unit_gap + u.size().x));
                    (value, unit)
                };
                (column.iter().map(&mut lay).collect(), widest)
            });
            for (r, (value, unit)) in values.into_iter().enumerate() {
                let mut end = right - value_pad;
                if let Some(unit) = unit {
                    end -= unit.size().x;
                    place(unit, end, baseline(r));
                    end -= unit_gap;
                }
                let start = end - value.size().x;
                place(value, start, baseline(r));
                let y = top + r as f32 * row_height;
                let rect = Rect::from_min_max(Pos2::new(left, y), Pos2::new(right, y + row_height));
                cells.push((CellRef::new(block.kind, c, r), rect));
            }
        }
        let foot = top + block.row_labels.len() as f32 * row_height;
        for (y, width) in [(top, ruled::HEAVY_RULE), (top + row_height, ruled::THIN_RULE), (foot, ruled::HEAVY_RULE)] {
            strokes.push(SceneStroke { a: Pos2::new(rule_left, y), b: Pos2::new(rule_right, y), width: width * line });
        }
        bottom = bottom.max(foot);
        right_edge = x1;
        x0 = x1 + TABLE_BLOCK_GAP * pt;
    }
    // As wide as the grid with its frame, lines as wide as bonds.
    let outside = Vec2::new(style.bond_width * xf.visual_scale, ruled::HEAVY_RULE * line) * 0.5;
    let mut rect = Rect::from_min_max(origin, Pos2::new(right_edge, bottom)).expand2(outside);
    for t in &texts {
        rect = rect.union(t.rect);
    }
    TableScene { object: SceneObject { object_id: table.id, strokes, fills: Vec::new(), texts, rect }, cells }
}

/// A table as ChemDraw draws its stoichiometry grid: the italic, letter-spaced block title over a
/// framed block with a rule between columns, row labels in the first column, values left-aligned, units smaller.
fn chemdraw_table(
    table: &ReactionTable,
    mol: &Molecule,
    style: &StyleConfig,
    xf: RenderTransform,
    mut layout: impl FnMut(LayoutJob) -> Arc<egui::Galley>,
) -> TableScene {
    let state = crate::molecule::reaction_table::TableState::of(mol, table);
    let blocks = state.blocks();
    let pt = style.label_size * xf.visual_scale / 10.0;
    let width = style.bond_width * xf.visual_scale;
    let text_style = RichTextStyle::drawing(10.0 * pt, Color32::BLACK);
    let origin = xf.apply(table.pos);
    let frame_top = origin.y + TABLE_FRAME_TOP * pt;
    let rows = blocks.iter().map(|b| b.row_labels.len()).max().unwrap_or(0);
    let frame_bottom = frame_top + rows as f32 * TABLE_ROW_HEIGHT * pt;
    let pad = TABLE_CELL_PAD * pt;
    let mut strokes = Vec::new();
    let mut texts = Vec::new();
    let mut cells = Vec::new();
    // Put a laid-out text with its baseline at `baseline`, its left end at `x`; its width.
    let place = |galley: super::rich_text::RichGalley, x: f32, baseline: f32, texts: &mut Vec<SceneText>| -> f32 {
        let w = galley.size().x;
        let rect = Rect::from_min_size(Pos2::new(x, baseline - galley.baseline()), galley.size());
        if !galley.parts.is_empty() {
            texts.push(SceneText { galley, rect });
        }
        w
    };
    let mut x0 = origin.x;
    for block in &blocks {
        let GridBlock { labels, values, column_x } = grid_block(block, x0, pt, &mut layout);
        let x1 = *column_x.last().expect("one edge at least");
        // The frame and the rules between columns.
        for (a, b) in [
            ((x0, frame_top), (x1, frame_top)),
            ((x1, frame_top), (x1, frame_bottom)),
            ((x1, frame_bottom), (x0, frame_bottom)),
            ((x0, frame_bottom), (x0, frame_top)),
        ] {
            strokes.push(SceneStroke { a: Pos2::new(a.0, a.1), b: Pos2::new(b.0, b.1), width });
        }
        for &x in &column_x[1..column_x.len() - 1] {
            strokes.push(SceneStroke { a: Pos2::new(x, frame_top), b: Pos2::new(x, frame_bottom), width });
        }
        // The title, a letter at a time.
        let title_style = SpanStyle { italic: true, ..Default::default() };
        let mut tx = x0;
        for c in block.title.chars() {
            let g = RichText::new().span(c.to_string(), title_style).layout_with(&text_style, &mut layout);
            tx += place(g, tx, frame_top - TABLE_TITLE_RAISE * pt, &mut texts) + TABLE_TITLE_TRACKING * pt;
        }
        let baseline = |r: usize| frame_top + (r as f32 * TABLE_ROW_HEIGHT + TABLE_BASELINE) * pt;
        for (r, g) in labels.into_iter().enumerate() {
            place(g, x0 + pad, baseline(r), &mut texts);
        }
        for (c, column) in values.into_iter().enumerate() {
            let (left, right) = (column_x[c + 1], column_x[c + 2]);
            for (r, (value, unit)) in column.into_iter().enumerate() {
                let x = left + pad;
                let w = place(value, x, baseline(r), &mut texts);
                if let Some(unit) = unit {
                    place(unit, x + w, baseline(r), &mut texts);
                }
                let top = frame_top + r as f32 * TABLE_ROW_HEIGHT * pt;
                cells.push((
                    CellRef::new(block.kind, c, r),
                    Rect::from_min_max(Pos2::new(left, top), Pos2::new(right, top + TABLE_ROW_HEIGHT * pt)),
                ));
            }
        }
        x0 = x1 + TABLE_BLOCK_GAP * pt;
    }
    let mut rect = Rect::from_min_max(origin, Pos2::new(x0 - TABLE_BLOCK_GAP * pt, frame_bottom)).expand(width * 0.5);
    for t in &texts {
        rect = rect.union(t.rect);
    }
    TableScene { object: SceneObject { object_id: table.id, strokes, fills: Vec::new(), texts, rect }, cells }
}

/// Set the Symbol text of `line` as Unicode in Times New Roman, whose Greek has Symbol's shapes,
/// where the system has it (the editor's base font, which draws it otherwise, is a sans-serif).
fn greek_in_serif(line: &mut RichText) {
    const SERIF: &str = "Times New Roman";
    for span in line.spans.iter_mut().filter(|s| s.style.is_symbol()) {
        if super::fonts::is_installed(SERIF) {
            span.text = super::fonts::display_text(span.style.font, &span.text).into_owned();
            span.style.font = Some(super::fonts::FontName::new(SERIF));
        }
    }
}

/// The lines of a page text laid out and placed: line `k`'s baseline is `k` line heights below
/// the anchor, and each line sits right of, around or left of the anchor by its alignment.
fn text_lines(
    t: &PageText,
    style: &StyleConfig,
    xf: RenderTransform,
    mut layout: impl FnMut(LayoutJob) -> Arc<egui::Galley>,
    chemdraw_look: bool,
) -> Vec<SceneText> {
    let size = style.label_size * xf.visual_scale;
    let text_style = RichTextStyle::drawing(size, t.color.map_or(Color32::BLACK, color32));
    let anchor = xf.apply(t.pos);
    let mut out = Vec::new();
    for (k, line) in t.lines().iter_mut().enumerate() {
        if chemdraw_look {
            greek_in_serif(line);
        }
        let galley = line.layout_with(&text_style, &mut layout);
        if galley.parts.is_empty() {
            continue;
        }
        let w = galley.size().x;
        let x = match t.align {
            TextAlign::Left => anchor.x,
            TextAlign::Center => anchor.x - w * 0.5,
            TextAlign::Right => anchor.x - w,
        };
        let y = anchor.y + k as f32 * size * TEXT_LINE_HEIGHT - galley.baseline();
        let rect = Rect::from_min_size(Pos2::new(x, y), galley.size());
        out.push(SceneText { galley, rect });
    }
    out
}

/// Where the labels in `t` are on the screen, and the name each says.
pub(super) fn label_rects(
    t: &PageText,
    style: &StyleConfig,
    xf: RenderTransform,
    mut layout: impl FnMut(LayoutJob) -> Arc<egui::Galley>,
) -> Vec<(Rect, String)> {
    let size = style.label_size * xf.visual_scale;
    let text_style = RichTextStyle::drawing(size, Color32::BLACK);
    let anchor = xf.apply(t.pos);
    let mut out = Vec::new();
    for (k, line) in t.text.split('\n').map(RichText::parse_marked).enumerate() {
        let labels = line.labels();
        if labels.is_empty() {
            continue;
        }
        let whole = line.layout_with(&text_style, &mut layout);
        let x = anchor.x - super::text_format::along_line(t.align) * whole.size().x;
        let y = anchor.y + k as f32 * size * TEXT_LINE_HEIGHT - whole.baseline();
        for (range, name) in labels {
            let mut to = |end: usize| line.part(0..end).layout_with(&text_style, &mut layout).size().x;
            let (from, to) = (to(range.start), to(range.end));
            out.push((Rect::from_min_max(Pos2::new(x + from, y), Pos2::new(x + to, y + whole.size().y)), name));
        }
    }
    out
}

/// Shafts and heads of an arrow from `tail` to `head` (pixels), lines `width` wide. A head never
/// takes more than half the arrow, so a short arrow still shows a shaft. Each head is filled as
/// two triangles (tip, barb, notch), since the notched head is not convex.
pub fn arrow_primitives(tail: Pos2, head: Pos2, kind: ArrowKind, width: f32) -> (Vec<SceneStroke>, Vec<Vec<Pos2>>) {
    let mut strokes = Vec::new();
    let mut fills = Vec::new();
    let d = head - tail;
    let len = d.length();
    if len < 1e-3 {
        return (strokes, fills);
    }
    let u = d / len;
    // Left of the direction of travel, on a y-down screen.
    let left = Vec2::new(u.y, -u.x);
    let scale = (len * 0.5 / (ARROW_HEAD_LENGTH * width)).min(1.0);
    let head_len = ARROW_HEAD_LENGTH * width * scale;
    let center = ARROW_HEAD_CENTER * width * scale;
    let half = ARROW_HEAD_HALF_WIDTH * width * scale;
    // One shaft from `a` to `b` with a head at `b`: whole, or only its half on `side`.
    let mut one = |a: Pos2, b: Pos2, dir: Vec2, side: Vec2, half_head: bool| {
        let base = b - dir * head_len;
        let notch = b - dir * center;
        strokes.push(SceneStroke { a, b: notch, width });
        fills.push(vec![b, base + side * half, notch]);
        if !half_head {
            fills.push(vec![b, notch, base - side * half]);
        }
    };
    match kind {
        ArrowKind::Reaction => one(tail, head, u, left, false),
        ArrowKind::Equilibrium => {
            let off = left * (ARROW_SHAFT_SPACING * width * 0.5);
            // Forward on the left, back on the right; each half head points outward.
            one(tail + off, head + off, u, left, true);
            one(head - off, tail - off, -u, -left, true);
        }
    }
    (strokes, fills)
}

/// How wide a bold shaft is, and how long its dashes and gaps, in line widths.
#[derive(Debug, Clone, Copy)]
struct Shaft {
    bold: f32,
    dash: f32,
}

impl Default for Shaft {
    /// ChemDraw's own document settings: lines 0.6 pt, bold ones 2, dashes and gaps 2.5.
    fn default() -> Self {
        Self { bold: 2.0 / 0.6, dash: 2.5 / 0.6 }
    }
}

/// An arrow's shaft of `strokes`, `width` wide and each going on from the one before where it
/// ends, drawn as `line` says. Dashes begin at the head, or at the tail of one that turns left.
fn lined(strokes: Vec<SceneStroke>, line: ArrowLine, width: f32, shaft: Shaft) -> Vec<SceneStroke> {
    if line.is_plain() {
        return strokes;
    }
    let mut out = Vec::with_capacity(strokes.len());
    // Where in the pattern of a dash and a gap the shaft is, from its head on.
    let mut done = 0.0;
    let mut last: Option<Pos2> = None;
    let total: f32 = strokes.iter().map(|s| s.a.distance(s.b)).sum();
    // Far more dashes than can be seen are drawn longer.
    let dash = (shaft.dash * width).max(total / 10_000.0);
    let turns_left = strokes.windows(2).map(|w| (w[0].b - w[0].a, w[1].b - w[1].a)).find_map(|(u, v)| {
        let turn = u.x * v.y - u.y * v.x;
        (u.dot(v) > 0.0 && turn.abs() > 1e-6 * u.length() * v.length()).then_some(turn < 0.0)
    });
    let ordered: Vec<SceneStroke> = if turns_left == Some(true) {
        strokes.into_iter().map(|s| SceneStroke { a: s.b, b: s.a, ..s }).collect()
    } else {
        strokes.into_iter().rev().collect()
    };
    for s in ordered {
        let s = SceneStroke { width: if line.bold { s.width * shaft.bold } else { s.width }, ..s };
        let long = s.a.distance(s.b);
        if !line.dashed || long <= 0.0 {
            out.push(s);
            continue;
        }
        if last != Some(s.b) {
            done = 0.0;
        }
        let at = |t: f32| s.b + (s.a - s.b) * (t.clamp(0.0, long) / long);
        let mut k = (done / (2.0 * dash)).floor();
        while k * 2.0 * dash < done + long {
            let (from, to) = (k * 2.0 * dash - done, (k * 2.0 + 1.0) * dash - done);
            if to > 1e-3 * dash {
                out.push(SceneStroke { a: at(from), b: at(to), ..s });
            }
            k += 1.0;
        }
        done += long;
        last = Some(s.a);
    }
    out
}

// ─── Page shapes ──────────────────────────────────────────────────────────────

/// The shapes of `mol`, those behind the structures and those over them. `look`: whether the rest
/// is drawn in ChemDraw's look, in which charges can be symbols.
fn build_shapes(
    mol: &Molecule,
    style: &StyleConfig,
    xf: RenderTransform,
    look: bool,
    layout: &mut impl FnMut(LayoutJob) -> Arc<egui::Galley>,
) -> [Vec<SceneShape>; 2] {
    let mut out = [Vec::new(), Vec::new()];
    let charges = mol.shapes.iter().flat_map(Shapes::drawn).filter(|d| d.when != When::InLook || look);
    for d in charges.chain(mol.page_shapes().flat_map(|s| s.drawn_as(style.tlc_design))) {
        out[usize::from(d.over)].push(scene_shape(&d.what, xf, layout));
    }
    out
}

/// The pieces of `shape`, back to front: what is painted of one that is not in the drawing yet.
pub(crate) fn build_shape(
    shape: &PageShape,
    xf: RenderTransform,
    layout: &mut impl FnMut(LayoutJob) -> Arc<egui::Galley>,
) -> Vec<SceneShape> {
    shape.drawn().iter().map(|d| scene_shape(&d.what, xf, layout)).collect()
}

fn scene_shape(
    what: &Shown,
    xf: RenderTransform,
    layout: &mut impl FnMut(LayoutJob) -> Arc<egui::Galley>,
) -> SceneShape {
    match what {
        Shown::Polygon { points, rgba } => SceneShape::Polygon(ScenePolygon {
            points: points.iter().map(|p| xf.apply(*p)).collect(),
            color: color32(*rgba),
            rgba: *rgba,
        }),
        Shown::Text { at, text, size, rgba } => {
            let size = size / PT_PER_UNIT * xf.coord_scale;
            let style = RichTextStyle::drawing(size, color32(*rgba));
            let galley = RichText::plain(text).layout_with(&style, &mut *layout);
            let rect = Rect::from_center_size(xf.apply(*at), galley.size());
            SceneShape::Text(SceneText { galley, rect })
        }
    }
}

// ─── Ring fills ───────────────────────────────────────────────────────────────

/// The colored ring-interior polygons of `mol` in target-pixel coordinates. A fill referencing a
/// removed atom, or with fewer than three vertices, is skipped.
pub fn build_ring_fills(mol: &Molecule, xf: RenderTransform) -> Vec<ScenePolygon> {
    let index = MolIndex::new(mol);
    mol.ring_fills
        .iter()
        .filter_map(|rf| {
            if !ring_fill_is_drawn(rf, &index) {
                return None;
            }
            let mut points = Vec::with_capacity(rf.atoms.len());
            for &id in &rf.atoms {
                points.push(xf.apply(index.atom_by_id(id)?.pos));
            }
            let [r, g, b, a] = rf.color;
            Some(ScenePolygon { points, color: Color32::from_rgba_unmultiplied(r, g, b, a), rgba: rf.color })
        })
        .collect()
}

/// Whether [`build_ring_fills`] draws `rf`: it has three vertices or more, all of them atoms.
fn ring_fill_is_drawn(rf: &crate::molecule::RingFill, index: &MolIndex) -> bool {
    rf.atoms.len() >= 3 && rf.atoms.iter().all(|&id| index.atom_by_id(id).is_some())
}

// ─── Bonds ────────────────────────────────────────────────────────────────────

/// Bond primitives for every drawn bond, trimmed at the atom labels in `labels`. Bonds to a
/// folded terminal hydrogen are suppressed (the H shows in the heavy atom's label), and a bond
/// swallowed whole by its labels is skipped.
pub fn build_bonds(
    mol: &Molecule,
    style: &StyleConfig,
    xf: RenderTransform,
    labels: &HashMap<u32, SceneLabel>,
) -> Vec<SceneBond> {
    bonds_of(mol, mol.bonds.iter(), style, xf, labels)
}

/// [`build_bonds`] for some of the molecule's bonds.
fn bonds_of<'m>(
    mol: &'m Molecule,
    bonds: impl Iterator<Item = &'m crate::molecule::Bond>,
    style: &StyleConfig,
    xf: RenderTransform,
    labels: &HashMap<u32, SceneLabel>,
) -> Vec<SceneBond> {
    let vs = xf.visual_scale;
    let index = MolIndex::new(mol);
    // Where a structure is turned in 3D, its atoms' depths in pixels: the lines of a multiple
    // bond are laid out in the structure's own plane there (see `bond_frame_3d`).
    let depths = mol.depths();
    let depth_px = |id: u32| depths.get(&id).map(|z| z * xf.coord_scale);
    let mut out = Vec::new();
    for bond in bonds {
        let width = style.bond_width * vs * bond.line_scale();
        if folded_h(&index, bond.begin) || folded_h(&index, bond.end) {
            continue;
        }
        let (Some(a), Some(b)) = (index.atom_by_id(bond.begin), index.atom_by_id(bond.end)) else {
            continue;
        };
        let p1 = xf.apply(a.pos);
        let p2 = xf.apply(b.pos);

        let trim_rect = |id: u32| labels.get(&id).map(|l| l.mask.expand(style.label_trim_pad * vs));
        let Some((t1, t2)) = trimmed_bond_params(p1, p2, trim_rect(bond.begin), trim_rect(bond.end)) else {
            continue;
        };
        let (tp1, tp2) = (p1 + (p2 - p1) * t1, p1 + (p2 - p1) * t2);

        let mut strokes = Vec::new();
        let mut fills = Vec::new();
        match &bond.stereo {
            BondStereo::None => {
                // Whether each end carries other bonds: a bare terminal end (vinyl CH₂) has
                // nothing to make room for, so the inner line runs to the end there.
                let mut inset_ends = (false, false);
                // The neighbours on screen, and in space when the bond's structure is turned
                // in 3D (its ends and neighbours have depths).
                let mut neighbors: Vec<Pos2> = Vec::new();
                let mut neighbors_3d: Vec<[f32; 3]> = Vec::new();
                let ends_3d = depth_px(bond.begin).zip(depth_px(bond.end));
                if !matches!(bond.order, BondOrder::Single) {
                    for (end, other) in [(bond.begin, bond.end), (bond.end, bond.begin)] {
                        for nid in index.neighbor_atom_ids(end) {
                            if nid == other {
                                continue;
                            }
                            if let Some(na) = index.atom_by_id(nid) {
                                let p = xf.apply(na.pos);
                                neighbors.push(p);
                                if let Some(z) = depth_px(nid) {
                                    neighbors_3d.push([p.x, p.y, z]);
                                }
                                if end == bond.begin {
                                    inset_ends.0 = true;
                                } else {
                                    inset_ends.1 = true;
                                }
                            }
                        }
                    }
                }
                // The bond in space and the normal of its structure's plane there: `None` for a
                // flat drawing, and for a bond whose neighbours span no plane with it (a lone
                // ethene, a nitrile), which keeps the lines square to the bond on screen.
                let frame = ends_3d.and_then(|(z1, z2)| {
                    let (a3, b3) = ([p1.x, p1.y, z1], [p2.x, p2.y, z2]);
                    Some((a3, b3, plane_normal(a3, b3, &neighbors_3d)?))
                });
                let placement = if matches!(bond.order, BondOrder::Double) {
                    // A side the user chose wins; then the inside of the bond's ring, so a ring
                    // reads as its Kekulé structure; then the side the substituents suggest.
                    chosen_double_placement(bond.double_position).unwrap_or_else(|| {
                        let rings = rings_through(&index, bond.begin, bond.end);
                        match frame {
                            Some((a3, b3, plane)) => {
                                let normal = cross3(plane, unit3(sub3(b3, a3)));
                                let mid = [0, 1, 2].map(|i| (a3[i] + b3[i]) * 0.5);
                                let side = |id: u32| {
                                    let p = xf.apply(index.atom_by_id(id)?.pos);
                                    let q = [p.x, p.y, depth_px(id)?];
                                    Some((0..3).map(|i| (q[i] - mid[i]) * normal[i]).sum::<f32>())
                                };
                                ring_placement(&index, &rings, side)
                                    .unwrap_or_else(|| double_bond_placement_3d(a3, b3, plane, &neighbors_3d))
                            }
                            None => {
                                let normal = perp_normal(p1, p2);
                                let mid = Pos2::new((p1.x + p2.x) * 0.5, (p1.y + p2.y) * 0.5);
                                let side = |id: u32| {
                                    let p = xf.apply(index.atom_by_id(id)?.pos);
                                    Some((p.x - mid.x) * normal.0 + (p.y - mid.y) * normal.1)
                                };
                                ring_placement(&index, &rings, side)
                                    .unwrap_or_else(|| double_bond_placement(p1, p2, normal, &neighbors))
                            }
                        }
                    })
                } else {
                    DoubleBondPlacement::Symmetric
                };
                // The drawn (trimmed) bond and the side its other lines go to: in space, square
                // to the bond in its structure's plane, then projected; else on screen.
                let (e1, e2, normal) = match frame {
                    Some((a3, b3, plane)) => {
                        let depth_at = |t: f32| a3[2] + (b3[2] - a3[2]) * t;
                        let (e1, e2) = ([tp1.x, tp1.y, depth_at(t1)], [tp2.x, tp2.y, depth_at(t2)]);
                        // `trimmed_bond_params` leaves a bond at least a pixel long on screen.
                        (e1, e2, cross3(plane, unit3(sub3(e2, e1))))
                    }
                    None => {
                        let (nx, ny) = perp_normal(tp1, tp2);
                        ([tp1.x, tp1.y, 0.0], [tp2.x, tp2.y, 0.0], [nx, ny, 0.0])
                    }
                };
                push_bond_order(
                    &mut strokes,
                    e1,
                    e2,
                    normal,
                    &bond.order,
                    width,
                    style.double_bond_offset * vs,
                    placement,
                    inset_ends,
                );
            }
            BondStereo::WedgeUp => push_wedge_solid(&mut fills, tp1, tp2, style.wedge_width * vs),
            BondStereo::WedgeDown => push_wedge_hash(&mut strokes, (tp1, tp2), (p1, p2), style.wedge_width * vs, width),
            BondStereo::Bold => strokes.push(SceneStroke { a: tp1, b: tp2, width: style.bold_width * vs }),
            BondStereo::Dashed => push_dashed(&mut strokes, tp1, tp2, width, style.dash_len * vs, style.dash_gap * vs),
            BondStereo::Wavy => push_wavy(&mut strokes, tp1, tp2, width, style.wavy_amplitude * vs),
            BondStereo::Hashed => push_hashed(&mut strokes, tp1, tp2, style.wedge_width * vs * 0.6, width),
            BondStereo::HollowWedge => push_wedge_hollow(&mut strokes, tp1, tp2, style.wedge_width * vs, width),
            BondStereo::Dative => push_dative(&mut strokes, &mut fills, tp1, tp2, style.wedge_width * vs, width),
        }
        let mut scene_bond =
            SceneBond { bond_id: bond.id, strokes, fills, washes: Vec::new(), under: Vec::new(), color: bond.color };
        if let Some(tint) = bond.underlay {
            scene_bond.under = super::line_style::marker_band(&scene_bond.strokes, bond.id, tint);
        }
        if bond.line_style.is_plain() {
            // Lines wider than the style's show a notch where two square ends cross at an atom;
            // a disc on each end rounds the join. (Every other look draws its own ends.)
            if bond.line_scale() > 1.0 {
                round_line_ends(&scene_bond.strokes, [p1, p2], &mut scene_bond.fills);
            }
        } else {
            let cx = look_context(&index, labels, xf, bond, [p1, p2]);
            super::line_style::stylize(bond.line_style, &mut scene_bond, &cx);
        }
        out.push(scene_bond);
    }
    out
}

/// What `bond`'s look needs to know beyond its lines ([`line_style::LookContext`](super::line_style::LookContext)):
/// which of its atoms (at `atoms` on screen) are unlabelled junctions, and which side of it its
/// neighbours are on.
fn look_context(
    index: &MolIndex,
    labels: &HashMap<u32, SceneLabel>,
    xf: RenderTransform,
    bond: &crate::molecule::Bond,
    atoms: [Pos2; 2],
) -> super::line_style::LookContext {
    let mut junctions = [false; 2];
    let mut tips = [false; 2];
    let mut inner = true;
    let mut toward = Vec2::ZERO;
    let mid = atoms[0] + (atoms[1] - atoms[0]) * 0.5;
    for (i, (end, other)) in [(bond.begin, bond.end), (bond.end, bond.begin)].into_iter().enumerate() {
        let neighbours: Vec<u32> = index.neighbor_atom_ids(end).into_iter().filter(|&n| n != other).collect();
        junctions[i] = !neighbours.is_empty() && !labels.contains_key(&end);
        tips[i] = neighbours.is_empty() && !labels.contains_key(&end);
        inner &= !neighbours.is_empty();
        for n in neighbours {
            if let Some(atom) = index.atom_by_id(n) {
                toward += xf.apply(atom.pos) - mid;
            }
        }
    }
    let d = atoms[1] - atoms[0];
    let normal = Vec2::new(-d.y, d.x).normalized();
    let inside = if toward.dot(normal) < 0.0 { -normal } else { normal };
    super::line_style::LookContext {
        bond_id: bond.id,
        atoms,
        junctions,
        tips,
        inside,
        inner,
        origin: xf.apply([0.0, 0.0]),
        params: bond.line_params,
    }
}

/// A disc as wide as the line on each end of `strokes` that lies on one of the `atoms` (an end
/// trimmed at a label lies on none), into `fills`.
fn round_line_ends(strokes: &[SceneStroke], atoms: [Pos2; 2], fills: &mut Vec<Vec<Pos2>>) {
    const SIDES: usize = 16;
    for s in strokes {
        for end in [s.a, s.b] {
            if atoms.iter().any(|p| (end - *p).length() < 1e-3) {
                let r = s.width * 0.5;
                fills.push(
                    (0..SIDES)
                        .map(|k| {
                            let a = k as f32 * std::f32::consts::TAU / SIDES as f32;
                            end + r * Vec2::new(a.cos(), a.sin())
                        })
                        .collect(),
                );
            }
        }
    }
}

// ─── Geometry helpers (backend-neutral; shared by all renderers) ───────────────

/// Parametric `t` in `(0, 1]` where the segment `p → q` exits `rect` (slab method), for a `p`
/// inside the rect. `None` when `q` is also inside (the segment never leaves).
pub(crate) fn segment_rect_exit(p: Pos2, q: Pos2, rect: Rect) -> Option<f32> {
    let d = q - p;
    let tx = if d.x > 0.0 {
        (rect.max.x - p.x) / d.x
    } else if d.x < 0.0 {
        (rect.min.x - p.x) / d.x
    } else {
        f32::INFINITY
    };
    let ty = if d.y > 0.0 {
        (rect.max.y - p.y) / d.y
    } else if d.y < 0.0 {
        (rect.min.y - p.y) / d.y
    } else {
        f32::INFINITY
    };
    let t = tx.min(ty);
    (t.is_finite() && t <= 1.0).then_some(t.max(0.0))
}

/// Trim a bond's endpoints at the (already padded) label rects of its endpoint atoms. `None`
/// rect = unlabeled endpoint, no trim there. Returns `None` when the labels swallow the whole bond.
#[cfg(test)]
pub(crate) fn trimmed_bond_endpoints(p1: Pos2, p2: Pos2, r1: Option<Rect>, r2: Option<Rect>) -> Option<(Pos2, Pos2)> {
    let (t1, t2) = trimmed_bond_params(p1, p2, r1, r2)?;
    let at = |t: f32| p1 + (p2 - p1) * t;
    Some((at(t1), at(t2)))
}

/// Where the bond `p1 → p2` is trimmed at the (already padded) label rects of its endpoint
/// atoms, as fractions `(t1, t2)` of its length from `p1`, `0 ≤ t1 < t2 ≤ 1`: the trimmed bond
/// runs from `p1 + (p2 - p1) * t1` to `p1 + (p2 - p1) * t2`. `None` rect = unlabeled endpoint,
/// no trim there. Returns `None` when the labels swallow the whole bond (or leave less than a
/// pixel of it).
pub(crate) fn trimmed_bond_params(p1: Pos2, p2: Pos2, r1: Option<Rect>, r2: Option<Rect>) -> Option<(f32, f32)> {
    let t1 = match r1.map(|r| segment_rect_exit(p1, p2, r)) {
        None => 0.0,
        Some(Some(t)) => t,
        Some(None) => return None,
    };
    let t2 = match r2.map(|r| segment_rect_exit(p2, p1, r)) {
        None => 1.0,
        Some(Some(t)) => 1.0 - t,
        Some(None) => return None,
    };
    let len = (p2 - p1).length();
    if len < 1e-3 || (t2 - t1) * len < 1.0 {
        return None;
    }
    Some((t1, t2))
}

/// The placement a user-chosen [`DoublePosition`] asks for, or `None` for `Auto`.
///
/// `perp_normal` points to the right of the begin→end direction on screen (y grows downward),
/// so the inset line goes to `+1` for `Right` and `-1` for `Left`.
pub(crate) fn chosen_double_placement(position: DoublePosition) -> Option<DoubleBondPlacement> {
    match position {
        DoublePosition::Auto => None,
        DoublePosition::Center => Some(DoubleBondPlacement::Symmetric),
        DoublePosition::Right => Some(DoubleBondPlacement::Centered(1.0)),
        DoublePosition::Left => Some(DoubleBondPlacement::Centered(-1.0)),
    }
}

/// Where to place the two lines of a plain (non-stereo) double bond.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum DoubleBondPlacement {
    /// Two lines symmetric about the bond axis (terminal/isolated bonds or trans-disubstituted).
    Symmetric,
    /// Main line on the axis + a shorter inset line offset toward one side (`+1`/`-1` normal side).
    Centered(f32),
}

/// The lines of a plain bond of `order` from `p1` to `p2`, its other lines put to the side
/// `normal` (a unit vector square to the bond) as `placement` asks. Laid out in space and
/// projected onto the screen by dropping z: a flat drawing has z = 0 and `normal` is the bond's
/// [`perp_normal`]; for a structure turned in 3D `normal` lies in its plane, so the lines are
/// foreshortened with it. Lengths (`double_bond_offset`, the insets) are in space.
#[allow(clippy::too_many_arguments)]
fn push_bond_order(
    strokes: &mut Vec<SceneStroke>,
    p1: [f32; 3],
    p2: [f32; 3],
    normal: [f32; 3],
    order: &BondOrder,
    width: f32,
    double_bond_offset: f32,
    placement: DoubleBondPlacement,
    inset_ends: (bool, bool),
) {
    let stroke = |a: [f32; 3], b: [f32; 3]| SceneStroke { a: Pos2::new(a[0], a[1]), b: Pos2::new(b[0], b[1]), width };
    // `p` moved by `off` along `normal`.
    let beside = |p: [f32; 3], off: f32| [p[0] + normal[0] * off, p[1] + normal[1] * off, p[2] + normal[2] * off];
    match order {
        BondOrder::Single => strokes.push(stroke(p1, p2)),
        BondOrder::Double => match placement {
            DoubleBondPlacement::Symmetric => {
                let half = double_bond_offset * 0.5;
                strokes.push(stroke(beside(p1, half), beside(p2, half)));
                strokes.push(stroke(beside(p1, -half), beside(p2, -half)));
            }
            DoubleBondPlacement::Centered(side) => {
                strokes.push(stroke(p1, p2));
                let d = sub3(p2, p1);
                let len = norm3(d);
                let o = scale3(normal, double_bond_offset);
                let o = scale3(o, side);
                // Shorten the inner line only at ends that carry other bonds, so it stays clear
                // of them; at a bare terminal end it lines up with the main line.
                let inset = 0.15 * len;
                let in1 = if inset_ends.0 { inset } else { 0.0 };
                let in2 = if inset_ends.1 { inset } else { 0.0 };
                let u = if len > 0.001 { unit3(d) } else { [0.0; 3] };
                strokes.push(stroke(
                    [0, 1, 2].map(|i| p1[i] + u[i] * in1 + o[i]),
                    [0, 1, 2].map(|i| p2[i] - u[i] * in2 + o[i]),
                ));
            }
        },
        BondOrder::Triple => {
            let off = double_bond_offset;
            strokes.push(stroke(p1, p2));
            strokes.push(stroke(beside(p1, off), beside(p2, off)));
            strokes.push(stroke(beside(p1, -off), beside(p2, -off)));
        }
        BondOrder::Quadruple => {
            for k in [-1.5_f32, -0.5, 0.5, 1.5] {
                let off = double_bond_offset * k;
                strokes.push(stroke(beside(p1, off), beside(p2, off)));
            }
        }
    }
}

/// Solid filled wedge: narrow at p1 (begin), wide at p2 (end).
fn push_wedge_solid(fills: &mut Vec<Vec<Pos2>>, p1: Pos2, p2: Pos2, wedge_width: f32) {
    let (nx, ny) = perp_normal(p1, p2);
    fills.push(vec![
        p1,
        Pos2::new(p2.x + nx * wedge_width, p2.y + ny * wedge_width),
        Pos2::new(p2.x - nx * wedge_width, p2.y - ny * wedge_width),
    ]);
}

/// Hash wedge: short lines widening from p1 to p2, over the (possibly trimmed) segment; each
/// hash's half-width comes from its fraction along the ORIGINAL `full` segment.
fn push_wedge_hash(
    strokes: &mut Vec<SceneStroke>,
    trimmed: (Pos2, Pos2),
    full: (Pos2, Pos2),
    wedge_width: f32,
    line_width: f32,
) {
    let (p1, p2) = trimmed;
    let (full1, full2) = full;
    let (nx, ny) = perp_normal(p1, p2);
    let full_len = (full2 - full1).length().max(1e-3);
    for i in 1..=HASH_COUNT {
        let t = i as f32 / HASH_COUNT as f32;
        let px = p1.x + (p2.x - p1.x) * t;
        let py = p1.y + (p2.y - p1.y) * t;
        let full_t = ((Pos2::new(px, py) - full1).length() / full_len).min(1.0);
        let half = wedge_width * full_t;
        strokes.push(SceneStroke {
            a: Pos2::new(px + nx * half, py + ny * half),
            b: Pos2::new(px - nx * half, py - ny * half),
            width: line_width,
        });
    }
}

/// Plain hashed bond: crosswise ticks of one constant half-width, as many and as far apart as
/// the hashed wedge's (one more, since its first tick has no width at the narrow end).
fn push_hashed(strokes: &mut Vec<SceneStroke>, p1: Pos2, p2: Pos2, half_width: f32, line_width: f32) {
    let (nx, ny) = perp_normal(p1, p2);
    for i in 0..=HASH_COUNT {
        let t = i as f32 / HASH_COUNT as f32;
        let px = p1.x + (p2.x - p1.x) * t;
        let py = p1.y + (p2.y - p1.y) * t;
        strokes.push(SceneStroke {
            a: Pos2::new(px + nx * half_width, py + ny * half_width),
            b: Pos2::new(px - nx * half_width, py - ny * half_width),
            width: line_width,
        });
    }
}

/// Hollow wedge: the outline of the solid wedge's triangle, narrow at p1 (begin).
fn push_wedge_hollow(strokes: &mut Vec<SceneStroke>, p1: Pos2, p2: Pos2, wedge_width: f32, line_width: f32) {
    let (nx, ny) = perp_normal(p1, p2);
    let left = Pos2::new(p2.x + nx * wedge_width, p2.y + ny * wedge_width);
    let right = Pos2::new(p2.x - nx * wedge_width, p2.y - ny * wedge_width);
    for (a, b) in [(p1, left), (left, right), (right, p1)] {
        strokes.push(SceneStroke { a, b, width: line_width });
    }
}

/// Dative bond: a line from p1 (begin) with a filled arrowhead at p2 (end).
fn push_dative(
    strokes: &mut Vec<SceneStroke>,
    fills: &mut Vec<Vec<Pos2>>,
    p1: Pos2,
    p2: Pos2,
    head_width: f32,
    line_width: f32,
) {
    let len = (p2 - p1).length();
    if len < 0.001 {
        return;
    }
    let dir = (p2 - p1) / len;
    let (nx, ny) = perp_normal(p1, p2);
    // The head is at most a third of the bond, so a short bond still shows its shaft.
    let head_len = (head_width * 2.5).min(len / 3.0);
    let base = p2 - dir * head_len;
    strokes.push(SceneStroke { a: p1, b: base, width: line_width });
    fills.push(vec![
        p2,
        Pos2::new(base.x + nx * head_width, base.y + ny * head_width),
        Pos2::new(base.x - nx * head_width, base.y - ny * head_width),
    ]);
}

fn push_dashed(strokes: &mut Vec<SceneStroke>, p1: Pos2, p2: Pos2, width: f32, dash_len: f32, dash_gap: f32) {
    let dx = p2.x - p1.x;
    let dy = p2.y - p1.y;
    let total = (dx * dx + dy * dy).sqrt();
    if total < 0.001 {
        return;
    }
    let (ux, uy) = (dx / total, dy / total);
    let mut t = 0.0_f32;
    let mut drawing = true;
    while t < total {
        let seg = if drawing { dash_len } else { dash_gap };
        let end_t = (t + seg).min(total);
        if drawing {
            strokes.push(SceneStroke {
                a: Pos2::new(p1.x + ux * t, p1.y + uy * t),
                b: Pos2::new(p1.x + ux * end_t, p1.y + uy * end_t),
                width,
            });
        }
        t = end_t;
        drawing = !drawing;
    }
}

/// Wavy bond (sine-wave approximation).
fn push_wavy(strokes: &mut Vec<SceneStroke>, p1: Pos2, p2: Pos2, width: f32, wavy_amplitude: f32) {
    let (nx, ny) = perp_normal(p1, p2);
    let mut pts: Vec<Pos2> = Vec::with_capacity(WAVY_STEPS + 1);
    for i in 0..=WAVY_STEPS {
        let t = i as f32 / WAVY_STEPS as f32;
        let px = p1.x + (p2.x - p1.x) * t;
        let py = p1.y + (p2.y - p1.y) * t;
        let wave = (t * std::f32::consts::TAU * 2.0).sin() * wavy_amplitude;
        pts.push(Pos2::new(px + nx * wave, py + ny * wave));
    }
    for win in pts.windows(2) {
        strokes.push(SceneStroke { a: win[0], b: win[1], width });
    }
}

pub(crate) fn perp_normal(p1: Pos2, p2: Pos2) -> (f32, f32) {
    let dx = p2.x - p1.x;
    let dy = p2.y - p1.y;
    let len = (dx * dx + dy * dy).sqrt();
    if len < 0.001 {
        return (0.0, 1.0);
    }
    (-dy / len, dx / len)
}

/// Decide the line placement for a plain double bond from where its neighboring atoms sit
/// relative to the bond axis (ChemDraw convention: inset line toward the more-substituted side).
/// Space-agnostic — works in whatever space `p1/p2`, `normal`, `neighbors` share.
pub(crate) fn double_bond_placement(p1: Pos2, p2: Pos2, normal: (f32, f32), neighbors: &[Pos2]) -> DoubleBondPlacement {
    let mid = Pos2::new((p1.x + p2.x) * 0.5, (p1.y + p2.y) * 0.5);
    placement_by_sides(neighbors.iter().map(|n| (n.x - mid.x) * normal.0 + (n.y - mid.y) * normal.1))
}

/// [`double_bond_placement`] in space, for a bond `p1 → p2` of a structure turned in 3D whose
/// plane there has the normal `plane` ([`plane_normal`]): the neighbours are counted on either
/// side of the bond in that plane, `+1` being the side `plane × (p2 - p1)`: the right of the
/// bond on screen, as for [`perp_normal`], since `plane` has z ≥ 0.
pub(crate) fn double_bond_placement_3d(
    p1: [f32; 3],
    p2: [f32; 3],
    plane: [f32; 3],
    neighbors: &[[f32; 3]],
) -> DoubleBondPlacement {
    let normal = cross3(plane, unit3(sub3(p2, p1)));
    let mid = [0, 1, 2].map(|i| (p1[i] + p2[i]) * 0.5);
    placement_by_sides(
        neighbors
            .iter()
            .map(|n| (n[0] - mid[0]) * normal[0] + (n[1] - mid[1]) * normal[1] + (n[2] - mid[2]) * normal[2]),
    )
}

/// The largest ring whose inside decides where a ring double bond's inner line goes: the rings
/// drawn as Kekulé structures are small, and the search stays cheap in large drawings.
const MAX_KEKULE_RING: usize = 8;

/// The rings of at most [`MAX_KEKULE_RING`] atoms through the bond `a`–`b`, each as its atoms
/// in order from `a` round to `b`.
fn rings_through(index: &MolIndex, a: u32, b: u32) -> Vec<Vec<u32>> {
    fn walk(index: &MolIndex, b: u32, path: &mut Vec<u32>, rings: &mut Vec<Vec<u32>>) {
        let last = *path.last().expect("the path starts at the bond's first atom");
        for n in index.neighbor_atom_ids(last) {
            if n == b {
                // Not the bond itself, and no larger than the largest ring looked for.
                if path.len() >= 2 && path.len() < MAX_KEKULE_RING {
                    let mut ring = path.clone();
                    ring.push(b);
                    rings.push(ring);
                }
            } else if path.len() + 1 < MAX_KEKULE_RING && !path.contains(&n) {
                path.push(n);
                walk(index, b, path, rings);
                path.pop();
            }
        }
    }
    let mut rings = Vec::new();
    if a != b {
        walk(index, b, &mut vec![a], &mut rings);
    }
    rings
}

/// A ring on one side of a double bond, as [`ring_side`] weighs it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct RingSide {
    /// How many atoms it has.
    size: usize,
    /// How many of its bonds are double.
    doubles: usize,
}

/// The side of a ring double bond its inner line goes to: `+1.0` or `-1.0` along the normal
/// [`DoubleBondPlacement::Centered`] uses, given the smallest ring on each side. The inside of
/// the ring when only one side has one; between two (a bond shared by fused rings), the ring
/// with more double bonds, so its Kekulé structure reads whole, then a six-membered one, then
/// the smaller. `None` when neither side has a ring or nothing tells them apart.
fn ring_side(positive: Option<RingSide>, negative: Option<RingSide>) -> Option<f32> {
    let key = |r: RingSide| (r.doubles, r.size == 6, std::cmp::Reverse(r.size));
    match (positive, negative) {
        (Some(_), None) => Some(1.0),
        (None, Some(_)) => Some(-1.0),
        (Some(p), Some(n)) => match key(p).cmp(&key(n)) {
            std::cmp::Ordering::Greater => Some(1.0),
            std::cmp::Ordering::Less => Some(-1.0),
            std::cmp::Ordering::Equal => None,
        },
        (None, None) => None,
    }
}

/// The placement of a ring double bond: its inner line inside the ring ([`ring_side`]), the
/// smallest ring on each side found among `rings` ([`rings_through`]); `side` gives an atom's
/// distance from the bond's middle along the normal. `None` for a bond in no ring, or when the
/// rings do not decide.
fn ring_placement(
    index: &MolIndex,
    rings: &[Vec<u32>],
    side: impl Fn(u32) -> Option<f32>,
) -> Option<DoubleBondPlacement> {
    let eps = 1e-3_f32;
    let (mut positive, mut negative): (Option<RingSide>, Option<RingSide>) = (None, None);
    for ring in rings {
        // The ring's other atoms lie on one side of the bond; their sum says which.
        let Some(dot) = ring[1..ring.len() - 1].iter().map(|&id| side(id)).sum::<Option<f32>>() else {
            continue;
        };
        let doubles = (0..ring.len())
            .filter(|&k| {
                let (u, v) = (ring[k], ring[(k + 1) % ring.len()]);
                index.bonds_for_atom(u).iter().any(|b| {
                    matches!(b.order, BondOrder::Double)
                        && ((b.begin == u && b.end == v) || (b.begin == v && b.end == u))
                })
            })
            .count();
        let found = RingSide { size: ring.len(), doubles };
        let slot = if dot > eps {
            &mut positive
        } else if dot < -eps {
            &mut negative
        } else {
            continue;
        };
        if slot.is_none_or(|r| found.size < r.size) {
            *slot = Some(found);
        }
    }
    ring_side(positive, negative).map(DoubleBondPlacement::Centered)
}

/// The placement of a double bond whose neighbours are `dots` from its middle along a normal
/// to it: its inset line goes to the side with more of them, and it is centred when neither
/// side has more.
fn placement_by_sides(dots: impl Iterator<Item = f32>) -> DoubleBondPlacement {
    let eps = 1e-3_f32;
    let mut positive = 0;
    let mut negative = 0;
    for dot in dots {
        if dot > eps {
            positive += 1;
        } else if dot < -eps {
            negative += 1;
        }
    }
    match (positive, negative) {
        (p, n) if p > n => DoubleBondPlacement::Centered(1.0),
        (p, n) if n > p => DoubleBondPlacement::Centered(-1.0),
        _ => DoubleBondPlacement::Symmetric,
    }
}

// ─── Bonds in space (structures turned in 3D) ─────────────────────────────────

/// The unit normal of the plane a bond `p1 → p2` lies in with its `neighbors` (points in
/// space), turned to face away from the viewer (z ≥ 0, so that for a flat structure it is
/// `(0, 0, 1)` and `normal × bond` is the bond's [`perp_normal`]). Each neighbour off the bond's
/// line spans a plane with it; their normals are summed, each weighted by how far the neighbour
/// is from the line and turned to the side of the farthest one's. `None` when there is no
/// neighbour off the line (a lone ethene, a nitrile's): the bond has no plane of its own.
pub(crate) fn plane_normal(p1: [f32; 3], p2: [f32; 3], neighbors: &[[f32; 3]]) -> Option<[f32; 3]> {
    let axis = sub3(p2, p1);
    let len = norm3(axis);
    if !len.is_finite() || len <= 1e-3 {
        return None;
    }
    let along = unit3(axis);
    let mid = [0, 1, 2].map(|i| (p1[i] + p2[i]) * 0.5);
    // A neighbour less than about a degree off the bond's line, as seen from its middle, spans
    // no plane worth the name with it.
    let normals: Vec<[f32; 3]> =
        neighbors.iter().map(|&n| cross3(along, sub3(n, mid))).filter(|c| norm3(*c) > 0.02 * len).collect();
    let reference = normals.iter().copied().max_by(|a, b| norm3(*a).total_cmp(&norm3(*b)))?;
    let sum = normals.iter().fold([0.0_f32; 3], |s, &c| {
        let c = if dot3(c, reference) < 0.0 { scale3(c, -1.0) } else { c };
        [s[0] + c[0], s[1] + c[1], s[2] + c[2]]
    });
    let size = norm3(sum);
    if !size.is_finite() || size <= 1e-6 {
        return None;
    }
    let normal = unit3(sum);
    Some(if normal[2] < 0.0 { scale3(normal, -1.0) } else { normal })
}

fn sub3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn scale3(a: [f32; 3], k: f32) -> [f32; 3] {
    [a[0] * k, a[1] * k, a[2] * k]
}

fn dot3(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn norm3(a: [f32; 3]) -> f32 {
    (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt()
}

/// `a` divided by its length (each component divided, as [`perp_normal`] does, so a vector
/// in the page's plane comes out bit for bit as it does there).
fn unit3(a: [f32; 3]) -> [f32; 3] {
    let len = norm3(a);
    [a[0] / len, a[1] / len, a[2] / len]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::molecule::{BondOrder, BondStereo};
    use crate::widget::SCALE_FACTOR;

    /// A standalone egui font stack (no GPU), the same one the image exporter uses, so scene
    /// layout in a test matches what ships.
    fn fonts() -> egui::epaint::text::Fonts {
        egui::epaint::text::Fonts::new(egui::epaint::text::TextOptions::default(), egui::FontDefinitions::default())
    }

    /// A small structure exercising a placed double bond, a stereo wedge and a labeled hetero-atom.
    fn sample() -> Molecule {
        let mut m = Molecule::default();
        let c1 = m.add_atom("C".to_string(), [0.0, 0.0], 0);
        let c2 = m.add_atom("C".to_string(), [1.0, 0.0], 0);
        let c3 = m.add_atom("C".to_string(), [1.5, 1.0], 0);
        let o = m.add_atom("O".to_string(), [-0.6, 0.6], 0);
        m.add_bond(c1, c2, BondOrder::Double);
        m.add_bond(c2, c3, BondOrder::Single);
        let w = m.add_bond(c1, o, BondOrder::Single);
        m.bond_by_id_mut(w).unwrap().stereo = BondStereo::WedgeUp;
        m
    }

    /// A bond between two labels steeper than the labels are wide (an N–H at 60°) is drawn:
    /// bonds stop at the letters' ink, not the overlapping line boxes, and no background hides it.
    #[test]
    fn a_steep_bond_between_two_labels_is_drawn() {
        let mut m = Molecule::default();
        let len = crate::widget::DEFAULT_BOND_LENGTH;
        let n = m.add_atom("N".to_string(), [0.0, 0.0], 0);
        let h = m.add_atom("H".to_string(), [len * 0.5, -len * 0.866], 0);
        let ring =
            [m.add_atom("C".to_string(), [len, 0.0], 0), m.add_atom("C".to_string(), [-len * 0.5, len * 0.866], 0)];
        for c in ring {
            m.add_bond(n, c, BondOrder::Single);
        }
        let nh = m.add_bond(n, h, BondOrder::Single);
        let style = StyleConfig::default();
        let mut fonts = fonts();
        let mut view = fonts.with_pixels_per_point(1.0);
        let xf = RenderTransform { coord_scale: SCALE_FACTOR, offset: Vec2::ZERO, visual_scale: 1.0 };
        let labels = build_labels(&m, &style, xf, |j| view.layout_job(j));
        let (pn, ph) = (xf.apply(m.atom_by_id(n).unwrap().pos), xf.apply(m.atom_by_id(h).unwrap().pos));
        let pad = style.label_trim_pad;
        assert_eq!(
            trimmed_bond_endpoints(pn, ph, Some(labels[&n].rect.expand(pad)), Some(labels[&h].rect.expand(pad))),
            None,
            "the line boxes swallow this bond (else the test shows nothing)"
        );

        let bonds = build_bonds(&m, &style, xf, &labels);
        let drawn = bonds.iter().find(|b| b.bond_id == nh).expect("the N–H bond is drawn");
        let background = |id: u32| labels[&id].mask.expand(style.label_bg_pad);
        for id in [n, h] {
            assert!(labels[&id].rect.contains_rect(labels[&id].mask), "the ink is inside the line box");
        }
        for stroke in &drawn.strokes {
            assert!((stroke.b - stroke.a).length() >= 5.0, "a visible line");
            for p in [stroke.a, stroke.b] {
                assert!(!background(n).contains(p) && !background(h).contains(p), "no background hides it");
            }
        }
    }

    /// The editor and the image exporter get identical geometry: at zoom 1 their transforms
    /// differ only by the pan, so every stroke, fill and label rect coincides once it is removed.
    #[test]
    fn editor_and_export_geometry_match_up_to_offset() {
        let m = sample();
        let style = StyleConfig::default();
        let mut fonts = fonts();
        let mut view = fonts.with_pixels_per_point(1.0);

        let pan = Vec2::new(137.0, 42.0);
        let editor = RenderTransform { coord_scale: SCALE_FACTOR, offset: pan, visual_scale: 1.0 };
        let export = RenderTransform { coord_scale: SCALE_FACTOR, offset: Vec2::ZERO, visual_scale: 1.0 };

        let ed_labels = build_labels(&m, &style, editor, |j| view.layout_job(j));
        let ex_labels = build_labels(&m, &style, export, |j| view.layout_job(j));
        let ed_bonds = build_bonds(&m, &style, editor, &ed_labels);
        let ex_bonds = build_bonds(&m, &style, export, &ex_labels);

        assert_eq!(ed_bonds.len(), ex_bonds.len(), "same bonds drawn");
        let mut saw_double = false;
        let mut saw_wedge = false;
        for (a, b) in ed_bonds.iter().zip(&ex_bonds) {
            assert_eq!(a.strokes.len(), b.strokes.len());
            assert_eq!(a.fills.len(), b.fills.len());
            if a.strokes.len() == 2 {
                saw_double = true;
            }
            if !a.fills.is_empty() {
                saw_wedge = true;
            }
            for (sa, sb) in a.strokes.iter().zip(&b.strokes) {
                assert!((sa.width - sb.width).abs() < 1e-4, "stroke widths match");
                assert!(((sa.a - sb.a) - pan).length() < 1e-3, "stroke start differs only by pan");
                assert!(((sa.b - sb.b) - pan).length() < 1e-3, "stroke end differs only by pan");
            }
            for (fa, fb) in a.fills.iter().zip(&b.fills) {
                assert_eq!(fa.len(), fb.len());
                for (pa, pb) in fa.iter().zip(fb) {
                    assert!(((*pa - *pb) - pan).length() < 1e-3, "wedge vertex differs only by pan");
                }
            }
        }
        assert!(saw_double, "the C=C double bond yields two strokes");
        assert!(saw_wedge, "the C–O wedge yields a filled polygon");

        // The one labeled atom (O) lays out to the same rect once the pan is removed.
        let o_id = *ed_labels.keys().next().unwrap();
        let ed_rect = ed_labels[&o_id].rect;
        let ex_rect = ex_labels[&o_id].rect;
        assert!((ed_rect.min - ex_rect.min - pan).length() < 1e-3);
        assert!((ed_rect.size() - ex_rect.size()).length() < 1e-3);
    }

    /// A single mol-unit maps to `SCALE_FACTOR` pixels; visual sizes track `visual_scale`.
    #[test]
    fn double_bond_offset_scales_with_visual_scale() {
        let mut m = Molecule::default();
        let a = m.add_atom("C".to_string(), [0.0, 0.0], 0);
        let b = m.add_atom("C".to_string(), [1.0, 0.0], 0);
        m.add_bond(a, b, BondOrder::Double); // isolated ⇒ symmetric pair
        let style = StyleConfig::default();
        let labels = HashMap::new();

        let xf = RenderTransform { coord_scale: SCALE_FACTOR, offset: Vec2::ZERO, visual_scale: 2.0 };
        let bonds = build_bonds(&m, &style, xf, &labels);
        let strokes = &bonds[0].strokes;
        assert_eq!(strokes.len(), 2);
        // Symmetric lines sit ±(offset*visual_scale)/2 off the axis (y = 0).
        let expected = style.double_bond_offset * 2.0 * 0.5;
        assert!((strokes[0].a.y.abs() - expected).abs() < 1e-3);
        assert!((strokes[1].a.y.abs() - expected).abs() < 1e-3);
        assert!((strokes[0].width - style.bond_width * 2.0).abs() < 1e-4);
    }

    /// A bond's own line width ([`Bond::width`](crate::molecule::Bond::width)) scales its lines
    /// against the style's, ChemDraw's 0.6 pt: 1.2 pt is twice as wide. A wedge keeps its size.
    #[test]
    fn a_bonds_width_scales_its_lines() {
        let mut m = Molecule::default();
        let a = m.add_atom("C".to_string(), [0.0, 0.0], 0);
        let b = m.add_atom("C".to_string(), [1.0, 0.0], 0);
        let c = m.add_atom("C".to_string(), [2.0, 0.5], 0);
        let ab = m.add_bond(a, b, BondOrder::Double);
        let bc = m.add_bond(b, c, BondOrder::Single);
        let style = StyleConfig::default();
        let xf = RenderTransform { coord_scale: SCALE_FACTOR, offset: Vec2::ZERO, visual_scale: 1.0 };
        let wedge = |m: &Molecule| build_bonds(m, &style, xf, &HashMap::new())[1].fills.clone();
        m.bond_by_id_mut(bc).unwrap().stereo = BondStereo::WedgeUp;
        let narrow = wedge(&m);
        for id in [ab, bc] {
            m.bond_by_id_mut(id).unwrap().width = Some(1.2);
        }
        let bonds = build_bonds(&m, &style, xf, &HashMap::new());
        assert!(bonds[0].strokes.iter().all(|s| (s.width - style.bond_width * 2.0).abs() < 1e-4));
        assert_eq!(bonds[1].fills, narrow, "a wedge is drawn as before");
    }

    /// A wide line's ends at its atoms are rounded (a disc each), so two wide lines join
    /// without a notch; an end at a label, and a line of the style's width, have none.
    #[test]
    fn a_wide_line_has_round_ends_at_its_atoms() {
        let mut m = Molecule::default();
        let a = m.add_atom("C".to_string(), [0.0, 0.0], 0);
        let b = m.add_atom("C".to_string(), [1.0, 0.0], 0);
        let ab = m.add_bond(a, b, BondOrder::Single);
        let style = StyleConfig::default();
        let xf = RenderTransform { coord_scale: SCALE_FACTOR, offset: Vec2::ZERO, visual_scale: 1.0 };
        assert!(build_bonds(&m, &style, xf, &HashMap::new())[0].fills.is_empty());
        m.bond_by_id_mut(ab).unwrap().width = Some(1.5);
        let fills = build_bonds(&m, &style, xf, &HashMap::new())[0].fills.clone();
        assert_eq!(fills.len(), 2);
        let r = style.bond_width * 2.5 * 0.5;
        assert!(fills[0].iter().all(|p| (p.to_vec2().length() - r).abs() < 1e-3), "centred on the atom");
    }

    /// Vinyl (R–CH=CH₂): the inner line of the offset double bond is shortened only at the end
    /// that carries another bond; at the bare terminal CH₂ it reaches as far as the main line.
    #[test]
    fn double_bond_inner_line_reaches_bare_terminal_end() {
        let mut m = Molecule::default();
        let r = m.add_atom("C".to_string(), [-0.5, 0.87], 0);
        let c = m.add_atom("C".to_string(), [0.0, 0.0], 0);
        let t = m.add_atom("C".to_string(), [1.0, 0.0], 0);
        m.add_bond(r, c, BondOrder::Single);
        m.add_bond(c, t, BondOrder::Double);
        let style = StyleConfig::default();
        let xf = RenderTransform { coord_scale: SCALE_FACTOR, offset: Vec2::ZERO, visual_scale: 1.0 };
        let bonds = build_bonds(&m, &style, xf, &HashMap::new());
        let strokes = &bonds[1].strokes;
        assert_eq!(strokes.len(), 2, "main line + inner line");
        let (main, inner) = (&strokes[0], &strokes[1]);
        // Bond runs along +x from c (x=0) to t (x=SCALE_FACTOR).
        assert!((inner.b.x - main.b.x).abs() < 1e-3, "inner line ends flush at the terminal CH₂");
        assert!(inner.a.x > main.a.x + 1.0, "inner line is still inset at the substituted end");
    }

    /// `bounds` covers the atoms, the bonds and the label rects, follows the transform's offset,
    /// and is `None` for an empty molecule.
    #[test]
    fn scene_bounds_cover_labels_and_follow_offset() {
        let m = sample();
        let style = StyleConfig::default();
        let mut fonts = fonts();
        let mut view = fonts.with_pixels_per_point(1.0);
        let xf = RenderTransform { coord_scale: SCALE_FACTOR, offset: Vec2::ZERO, visual_scale: 2.0 };
        let scene = MoleculeScene::build(&m, &style, xf, |j| view.layout_job(j));
        assert!((scene.label_bg_pad - style.label_bg_pad * 2.0).abs() < 1e-6);
        let b = scene.bounds(&m, xf).expect("non-empty");
        for a in &m.atoms {
            assert!(b.contains(xf.apply(a.pos)));
        }
        let label = scene.labels.values().next().expect("the O label").rect;
        assert!(b.contains_rect(label), "label rect {label:?} inside {b:?}");
        assert!(b.min.x < xf.apply(m.atoms[3].pos).x, "the O label extends past its atom");

        let pan = Vec2::new(30.0, -12.0);
        let moved = RenderTransform { offset: pan, ..xf };
        let moved_scene = MoleculeScene::build(&m, &style, moved, |j| view.layout_job(j));
        let mb = moved_scene.bounds(&m, moved).unwrap();
        assert!((mb.min - b.min - pan).length() < 1e-3 && (mb.max - b.max - pan).length() < 1e-3);

        let empty = Molecule::default();
        let es = MoleculeScene::build(&empty, &style, xf, |j| view.layout_job(j));
        assert!(es.bounds(&empty, xf).is_none());
    }

    #[test]
    fn ring_fill_polygon_follows_atoms() {
        let mut m = Molecule::default();
        let a = m.add_atom("C".to_string(), [0.0, 0.0], 0);
        let b = m.add_atom("C".to_string(), [2.0, 0.0], 0);
        let c = m.add_atom("C".to_string(), [1.0, 2.0], 0);
        m.set_ring_fill(vec![a, b, c], [10, 20, 30, 200]);
        let xf = RenderTransform { coord_scale: SCALE_FACTOR, offset: Vec2::ZERO, visual_scale: 1.0 };
        let polys = build_ring_fills(&m, xf);
        assert_eq!(polys.len(), 1);
        assert_eq!(polys[0].points.len(), 3);
        assert_eq!(polys[0].points[1], Pos2::new(2.0 * SCALE_FACTOR, 0.0));
        assert_eq!(polys[0].color, Color32::from_rgba_unmultiplied(10, 20, 30, 200));
    }

    /// A hexagon of carbons around the origin with Kekulé double bonds (0=1, 2=3, 4=5), and the
    /// ring's atom ids.
    fn kekule_benzene(m: &mut Molecule) -> Vec<u32> {
        let ids: Vec<u32> = (0..6)
            .map(|k| {
                let a = std::f32::consts::FRAC_PI_3 * k as f32;
                m.add_atom("C".to_string(), [a.cos(), a.sin()], 0)
            })
            .collect();
        for k in 0..6 {
            let order = if k % 2 == 0 { BondOrder::Double } else { BondOrder::Single };
            m.add_bond(ids[k], ids[(k + 1) % 6], order);
        }
        ids
    }

    /// The drawn lines of bond `id` of `m`: how far each lies from the bond's axis, signed so
    /// that positive is toward `toward` (a point in the drawing's coordinates).
    fn offsets_toward(m: &Molecule, id: u32, toward: [f32; 2]) -> Vec<f32> {
        let xf = RenderTransform { coord_scale: SCALE_FACTOR, offset: Vec2::ZERO, visual_scale: 1.0 };
        let bond = m.bond_by_id(id).unwrap();
        let (p1, p2) = (xf.apply(m.atom_by_id(bond.begin).unwrap().pos), xf.apply(m.atom_by_id(bond.end).unwrap().pos));
        let axis = (p2 - p1).normalized();
        let mut normal = Vec2::new(-axis.y, axis.x);
        if normal.dot(xf.apply(toward) - p1) < 0.0 {
            normal = -normal;
        }
        let drawn = build_bonds(m, &StyleConfig::default(), xf, &HashMap::new());
        let drawn = drawn.iter().find(|b| b.bond_id == id).unwrap();
        drawn.strokes.iter().map(|s| normal.dot(((s.a + s.b.to_vec2()) * 0.5) - p1)).collect()
    }

    /// A ring double bond whose ends each have a neighbour outside the ring as well as inside
    /// (a substituent, a fused ring) has its inner line inside the ring, so the ring reads as
    /// its Kekulé structure; counting the neighbours alone would centre it.
    #[test]
    fn a_ring_double_bond_with_substituents_on_both_ends_is_drawn_inside_the_ring() {
        let mut m = Molecule::default();
        let ids = kekule_benzene(&mut m);
        for &i in &ids[0..2] {
            let p = m.atom_by_id(i).unwrap().pos;
            let out = m.add_atom("C".to_string(), [p[0] * 2.0, p[1] * 2.0], 0);
            m.add_bond(i, out, BondOrder::Single);
        }
        let double = m.bond_between(ids[0], ids[1]).unwrap().id;
        let mut offsets = offsets_toward(&m, double, [0.0, 0.0]);
        offsets.sort_by(f32::total_cmp);
        assert_eq!(offsets.len(), 2);
        assert!(offsets[0].abs() < 1e-3, "one line on the axis: {offsets:?}");
        assert!(offsets[1] > 1.0, "the other toward the ring's centre: {offsets:?}");
    }

    /// A double bond shared by two fused rings goes into the ring with more double bonds: in
    /// indene, the benzene ring rather than the five-membered one.
    #[test]
    fn a_fused_double_bond_goes_into_the_ring_with_more_double_bonds() {
        let mut m = Molecule::default();
        let ids = kekule_benzene(&mut m);
        // The five-membered ring on the bond 0=1, away from the benzene's centre.
        let (p0, p1) = (m.atom_by_id(ids[0]).unwrap().pos, m.atom_by_id(ids[1]).unwrap().pos);
        let out = |p: [f32; 2]| [p[0] * 1.9, p[1] * 1.9];
        let mid = [(p0[0] + p1[0]) * 1.5, (p0[1] + p1[1]) * 1.5];
        let a = m.add_atom("C".to_string(), out(p0), 0);
        let b = m.add_atom("C".to_string(), mid, 0);
        let c = m.add_atom("C".to_string(), out(p1), 0);
        m.add_bond(ids[0], a, BondOrder::Single);
        m.add_bond(a, b, BondOrder::Single);
        m.add_bond(b, c, BondOrder::Single);
        m.add_bond(c, ids[1], BondOrder::Single);
        let fused = m.bond_between(ids[0], ids[1]).unwrap().id;
        let mut offsets = offsets_toward(&m, fused, [0.0, 0.0]);
        offsets.sort_by(f32::total_cmp);
        assert!(offsets[0].abs() < 1e-3 && offsets[1] > 1.0, "into the benzene: {offsets:?}");
    }

    /// A double bond out of a ring (a carbonyl on a ring) is placed by its neighbours: the rings
    /// it touches do not count.
    #[test]
    fn a_double_bond_leaving_a_ring_is_placed_by_its_neighbours() {
        let mut m = Molecule::default();
        let ids = kekule_benzene(&mut m);
        let o = m.add_atom("O".to_string(), [2.0, 0.0], 0);
        let carbonyl = m.add_bond(ids[0], o, BondOrder::Double);
        let index = MolIndex::new(&m);
        assert!(rings_through(&index, ids[0], o).is_empty());
        let mut offsets = offsets_toward(&m, carbonyl, [0.0, 1.0]);
        offsets.sort_by(f32::total_cmp);
        // Both ring neighbours of the carbon are on either side: the lines are centred.
        assert!((offsets[0] + offsets[1]).abs() < 1e-3, "centred: {offsets:?}");
    }

    #[test]
    fn ring_side_prefers_the_only_ring_then_the_more_kekule_then_the_six_membered() {
        let ring = |size, doubles| Some(RingSide { size, doubles });
        assert_eq!(ring_side(ring(6, 3), None), Some(1.0));
        assert_eq!(ring_side(None, ring(5, 1)), Some(-1.0));
        assert_eq!(ring_side(ring(5, 1), ring(6, 3)), Some(-1.0), "more double bonds");
        assert_eq!(ring_side(ring(6, 2), ring(5, 2)), Some(1.0), "then the six-membered");
        assert_eq!(ring_side(ring(5, 1), ring(7, 1)), Some(1.0), "then the smaller");
        assert_eq!(ring_side(ring(6, 2), ring(6, 2)), None);
        assert_eq!(ring_side(None, None), None);
    }

    /// One bond drawn with `order`/`stereo`/`position`, at scale 1 with no labels: its primitives.
    fn lone_bond(order: BondOrder, stereo: BondStereo, position: DoublePosition) -> SceneBond {
        let mut m = Molecule::default();
        let a = m.add_atom("C".to_string(), [0.0, 0.0], 0);
        let b = m.add_atom("C".to_string(), [1.0, 0.0], 0);
        let id = m.add_bond(a, b, order);
        let bond = m.bond_by_id_mut(id).unwrap();
        bond.stereo = stereo;
        bond.double_position = position;
        let xf = RenderTransform { coord_scale: SCALE_FACTOR, offset: Vec2::ZERO, visual_scale: 1.0 };
        build_bonds(&m, &StyleConfig::default(), xf, &HashMap::new()).remove(0)
    }

    #[test]
    fn a_quadruple_bond_is_four_parallel_lines_symmetric_about_the_axis() {
        let bond = lone_bond(BondOrder::Quadruple, BondStereo::None, DoublePosition::Auto);
        assert_eq!(bond.strokes.len(), 4);
        let mut ys: Vec<f32> = bond.strokes.iter().map(|s| s.a.y).collect();
        ys.sort_by(f32::total_cmp);
        for s in &bond.strokes {
            assert!((s.a.y - s.b.y).abs() < 1e-4, "parallel to the (horizontal) bond");
        }
        assert!((ys[0] + ys[3]).abs() < 1e-4 && (ys[1] + ys[2]).abs() < 1e-4, "symmetric: {ys:?}");
        assert!(((ys[1] - ys[0]) - (ys[2] - ys[1])).abs() < 1e-4, "evenly spaced: {ys:?}");
    }

    #[test]
    fn a_hashed_bond_has_ticks_of_one_width_unlike_the_hashed_wedge() {
        let len = |s: &SceneStroke| (s.b - s.a).length();
        let hashed = lone_bond(BondOrder::Single, BondStereo::Hashed, DoublePosition::Auto);
        assert!(hashed.strokes.len() >= 3 && hashed.fills.is_empty());
        let first = len(&hashed.strokes[0]);
        assert!(first > 1.0);
        assert!(hashed.strokes.iter().all(|s| (len(s) - first).abs() < 1e-3));

        let wedge = lone_bond(BondOrder::Single, BondStereo::WedgeDown, DoublePosition::Auto);
        assert!(len(wedge.strokes.last().unwrap()) > len(&wedge.strokes[0]) + 1.0, "the wedge widens");
    }

    #[test]
    fn a_hollow_wedge_is_the_outline_of_the_solid_one() {
        let solid = lone_bond(BondOrder::Single, BondStereo::WedgeUp, DoublePosition::Auto);
        let hollow = lone_bond(BondOrder::Single, BondStereo::HollowWedge, DoublePosition::Auto);
        assert!(hollow.fills.is_empty());
        assert_eq!(hollow.strokes.len(), 3);
        // Each corner of the solid wedge's triangle is a corner of the outline.
        for corner in &solid.fills[0] {
            assert!(hollow.strokes.iter().any(|s| s.a == *corner || s.b == *corner), "{corner:?}");
        }
    }

    #[test]
    fn a_dative_bond_is_a_line_with_an_arrowhead_at_its_end() {
        let bond = lone_bond(BondOrder::Single, BondStereo::Dative, DoublePosition::Auto);
        let end = Pos2::new(SCALE_FACTOR, 0.0);
        assert_eq!(bond.strokes.len(), 1);
        assert_eq!(bond.strokes[0].a, Pos2::ZERO, "the shaft leaves the begin atom");
        assert_eq!(bond.fills.len(), 1);
        assert_eq!(bond.fills[0][0], end, "the arrow points at the end atom");
        assert!(bond.fills[0][1..].iter().all(|p| p.x < end.x && p.x > SCALE_FACTOR * 0.5));
    }

    /// A chosen double-bond side beats the automatic one, and `Left`/`Right` are as seen
    /// looking from the begin atom to the end atom on screen (y grows downward): for a bond
    /// drawn left to right, Right is below the axis.
    #[test]
    fn a_chosen_double_bond_position_places_the_inset_line_on_that_side() {
        let inset_y = |position| {
            let bond = lone_bond(BondOrder::Double, BondStereo::None, position);
            assert_eq!(bond.strokes.len(), 2);
            assert!(bond.strokes.iter().any(|s| s.a.y == 0.0 && s.b.y == 0.0), "{position:?} keeps the axis line");
            bond.strokes.iter().find(|s| s.a.y != 0.0).unwrap().a.y
        };
        assert!(inset_y(DoublePosition::Right) > 0.0);
        assert!(inset_y(DoublePosition::Left) < 0.0);

        let center = lone_bond(BondOrder::Double, BondStereo::None, DoublePosition::Center);
        assert!((center.strokes[0].a.y + center.strokes[1].a.y).abs() < 1e-4, "symmetric");
        assert!(center.strokes.iter().all(|s| s.a.y != 0.0));
    }

    #[test]
    fn a_chosen_side_wins_over_the_substituents() {
        // A neighbour above the axis would pull the inset line up; Right puts it below anyway.
        let mut m = Molecule::default();
        let a = m.add_atom("C".to_string(), [0.0, 0.0], 0);
        let b = m.add_atom("C".to_string(), [1.0, 0.0], 0);
        let c = m.add_atom("C".to_string(), [1.5, -0.8], 0);
        let id = m.add_bond(a, b, BondOrder::Double);
        m.add_bond(b, c, BondOrder::Single);
        let xf = RenderTransform { coord_scale: SCALE_FACTOR, offset: Vec2::ZERO, visual_scale: 1.0 };
        let inset = |m: &Molecule| {
            let bonds = build_bonds(m, &StyleConfig::default(), xf, &HashMap::new());
            let double = bonds.into_iter().find(|sb| sb.bond_id == id).unwrap();
            double.strokes.iter().find(|s| s.a.y != 0.0).unwrap().a.y
        };
        assert!(inset(&m) < 0.0, "automatic: toward the substituent");
        m.bond_by_id_mut(id).unwrap().double_position = DoublePosition::Right;
        assert!(inset(&m) > 0.0, "chosen: Right");
    }

    /// A reaction table is drawn as ChemDraw draws its grid: two framed blocks (four sides
    /// each) with a rule between columns, the letter-spaced titles, labels and values, and a
    /// cell rect for every value; the scene's bounds take it in.
    #[test]
    fn a_table_in_a_chemdraw_document_draws_frames_rules_and_cells() {
        let mut m = Molecule::default();
        let theirs = r#"<CDXML CreationProgram="ChemDraw 21.0.0.28" BondLength="14.4"><page id="2"><fragment id="1"><n id="9" p="10 10"/></fragment></page></CDXML>"#;
        m.look = crate::molecule::cdx::read_cdxml(theirs).unwrap().molecule.look;
        assert!(m.look.is_some());
        let a = m.add_atom("C".into(), [0.0, 0.0], 0);
        let b = m.add_atom("O".into(), [1.3, 0.0], 0);
        m.add_bond(a, b, BondOrder::Single);
        m.add_arrow([2.5, 0.0], [5.5, 0.0], ArrowKind::Reaction);
        m.add_atom("C".into(), [6.5, 0.0], 0);
        let table = crate::molecule::reaction_table::new_table(&m, None).unwrap();
        let id = m.push_object(PageObject::Table(table));
        let PageObject::Table(table) = m.object_by_id(id).unwrap().clone() else { unreachable!() };
        let style = StyleConfig::chemdraw();
        let xf = RenderTransform { coord_scale: SCALE_FACTOR, offset: Vec2::ZERO, visual_scale: 1.0 };
        let mut fonts = fonts();
        let mut view = fonts.with_pixels_per_point(1.0);
        let scene = build_table(&table, &m, &style, xf, |job| view.layout_job(job));
        let horizontal = scene.object.strokes.iter().filter(|s| (s.a.y - s.b.y).abs() < 1e-3).count();
        assert_eq!(horizontal, 4, "top and bottom of each block, no rules between rows");
        // Reactants: 4 sides + 1 rule; Products: 4 sides + 1 rule.
        assert_eq!(scene.object.strokes.len(), 10);
        assert_eq!(scene.cells.len(), 2 * 11, "one value column per block");
        let text: String = scene.object.texts.iter().flat_map(|t| t.galley.glyph_placements()).map(|g| g.chr).collect();
        for expected in ["Reactants", "Products", "Formula", "%Yield", "Yes", "32.04"] {
            assert!(text.contains(expected), "{expected} in {text}");
        }
        // 10 pt text on a 14.4 pt bond: a row is 15 pt.
        let pt = style.label_size / 10.0;
        let r = scene.cells[1].1;
        assert!((r.height() - 15.0 * pt).abs() < 1e-3);
        let full = MoleculeScene::build(&m, &style, xf, |job| view.layout_job(job));
        let bounds = full.bounds(&m, xf).unwrap();
        assert!(bounds.max.y >= scene.object.rect.max.y - 1e-3 && bounds.max.x >= scene.object.rect.max.x - 1e-3);
    }

    /// The editor's own table has the edges of ChemDraw's grid, however many columns it has and
    /// whatever is in them, and keeps every text in its own cell.
    #[test]
    fn both_looks_of_a_table_have_the_same_columns() {
        use crate::molecule::reaction_table::{edit_cell, new_table};
        use crate::reaction::BlockKind::{Products, Reactants};
        let style = StyleConfig::default();
        let xf = RenderTransform { coord_scale: SCALE_FACTOR, offset: Vec2::ZERO, visual_scale: 1.0 };
        let pt = style.label_size / 10.0;
        let check = |reactants: usize, products: usize, carbons: usize, entries: &[(CellRef, &str)]| {
            let mut m = Molecule::default();
            let chain = |m: &mut Molecule, x: f32| {
                let mut last = m.add_atom("N".into(), [x, 0.0], 0);
                for k in 0..carbons {
                    let el = if k % 5 == 4 { "O" } else { "C" };
                    let next = m.add_atom(el.into(), [x + 0.01 * k as f32, 0.0], 0);
                    m.add_bond(last, next, BondOrder::Single);
                    last = next;
                }
            };
            (0..reactants).for_each(|k| chain(&mut m, 3.0 * k as f32));
            let x = 3.0 * reactants as f32;
            m.add_arrow([x, 0.0], [x + 3.0, 0.0], ArrowKind::Reaction);
            (0..products).for_each(|k| chain(&mut m, x + 5.0 + 3.0 * k as f32));
            let mut table = new_table(&m, None).unwrap();
            for (cell, text) in entries {
                table = edit_cell(&m, &table, *cell, text).unwrap().unwrap();
            }
            let mut fonts = super::super::fonts::standalone_fonts();
            let mut view = fonts.with_pixels_per_point(1.0);
            let grid = chemdraw_table(&table, &m, &style, xf, |job| view.layout_job(job));
            let own = ruled_table(&table, &m, &style, xf, |job| view.layout_job(job));
            let what = format!("{reactants} + {products}, {carbons} long");
            assert_eq!(own.cells, grid.cells, "{what}");
            assert_eq!(own.object.rect.x_range(), grid.object.rect.x_range(), "{what}");
            assert_eq!(own.object.strokes[0].a.x, grid.object.strokes[0].a.x, "{what}");

            // Every text in one cell, or left of its block's first: a label or a title.
            let labels_end = |kind| {
                let mut of = own.cells.iter().filter(|(c, _)| c.block == kind && c.column == 0);
                of.next().map_or(f32::INFINITY, |(_, r)| r.min.x)
            };
            let products_from = own.object.strokes[3].a.x;
            let mut in_cells = 0;
            for t in &own.object.texts {
                let text: String = t.galley.parts.iter().map(|p| p.galley.job.text.as_str()).collect();
                if let Some((_, r)) = own.cells.iter().find(|(_, r)| r.contains(t.rect.center())) {
                    assert!(t.rect.min.x > r.min.x && t.rect.max.x < r.max.x, "{what}: {text} in {r:?}");
                    in_cells += 1;
                } else {
                    let end = labels_end(if t.rect.min.x > products_from { Products } else { Reactants });
                    assert!(t.rect.max.x < end, "{what}: {text} before {end}");
                }
            }
            // No two texts of a row touch.
            for (i, a) in own.object.texts.iter().enumerate() {
                for b in &own.object.texts[i + 1..] {
                    let row = (a.rect.center().y - b.rect.center().y).abs() < 7.0 * pt;
                    assert!(
                        !row || !a.rect.x_range().intersects(b.rect.x_range()),
                        "{what}: {:?} {:?}",
                        a.rect,
                        b.rect
                    );
                }
            }
            in_cells
        };
        let at = CellRef::new;
        let long = [
            (at(Reactants, 0, 4), "123456.78 g"),
            (at(Reactants, 0, 5), "97.25"),
            (at(Reactants, 1, 3), "1234.56"),
            (at(Reactants, 1, 7), "12345.67"),
            (at(Products, 0, 6), "98765.43 g"),
        ];
        let all = || {
            for n in [1, 2, 4, 8] {
                assert!(check(n, 1, 1, &[]) > 0);
            }
            check(1, 0, 1, &[]);
            check(2, 3, 3, &long);
            check(4, 1, 100, &long);
            // Far past any padding: the text gives way, not the column.
            check(2, 1, 1, &[(at(Reactants, 1, 3), "123456789012345678901234567890123456789012345678901234567890")]);
        };
        all();
        super::super::fonts::tests::with_drawing_font(|_| all());
    }

    /// The editor's own table: three horizontal rules to a block and none between columns, every
    /// value ending at the right of its cell, what was entered in the bold face, all in the
    /// table's font where the system has one.
    #[test]
    fn a_table_of_the_editors_own_has_three_rules_a_block_and_values_at_the_right() {
        use crate::molecule::reaction_table::{edit_cell, new_table};
        let mut m = Molecule::default();
        m.add_atom("O".into(), [0.0, 0.0], 0);
        m.add_arrow([2.5, 0.0], [5.5, 0.0], ArrowKind::Reaction);
        m.add_atom("C".into(), [6.5, 0.0], 0);
        let mass = CellRef::new(crate::reaction::BlockKind::Reactants, 0, 4);
        let table = edit_cell(&m, &new_table(&m, None).unwrap(), mass, "1.5 g").unwrap().unwrap();
        let style = StyleConfig::default();
        let xf = RenderTransform { coord_scale: SCALE_FACTOR, offset: Vec2::ZERO, visual_scale: 1.0 };
        let pt = style.label_size / 10.0;
        let check = |font: Option<super::super::fonts::FontName>| {
            let mut fonts = super::super::fonts::standalone_fonts();
            let mut view = fonts.with_pixels_per_point(1.0);
            let scene = build_table(&table, &m, &style, xf, |job| view.layout_job(job));
            let rules = &scene.object.strokes;
            assert_eq!(rules.len(), 6);
            assert!(rules.iter().all(|s| s.a.y == s.b.y));
            for block in rules.chunks(3) {
                assert!((block[1].a.y - block[0].a.y - TABLE_ROW_HEIGHT * pt).abs() < 1e-3, "under the formulas");
                assert!(block[0].width > block[1].width && block[0].width == block[2].width);
            }
            assert!(rules[3].a.x > rules[0].b.x + 8.0 * pt, "the blocks stand apart");
            assert_eq!(scene.cells.len(), 2 * 11);
            for (cell, r) in &scene.cells {
                assert!((r.height() - TABLE_ROW_HEIGHT * pt).abs() < 1e-3);
                let inside: Vec<_> = scene.object.texts.iter().filter(|t| r.contains(t.rect.center())).collect();
                let Some(end) = inside.iter().map(|t| t.rect.max.x).reduce(f32::max) else { continue };
                let rule = rules[if cell.block == crate::reaction::BlockKind::Reactants { 0 } else { 3 }].b.x;
                assert!((rule - end - ruled::PAD * pt).abs() < 1e-2, "{cell:?} ends at {end}, its rule at {rule}");
                assert!(inside.iter().all(|t| t.rect.min.x > r.min.x), "{cell:?} fits its cell");
            }
            let parts = || scene.object.texts.iter().flat_map(|t| &t.galley.parts);
            assert!(parts().all(|p| !p.italic));
            let of = |text: &str| parts().find(|p| p.galley.job.text == text).unwrap_or_else(|| panic!("{text}"));
            assert_eq!(of("Sample Mass").color, ruled::QUIET);
            if let Some(font) = font {
                let family = |p: &crate::widget::rich_text::RichGalleyPart| {
                    let name = p.font.expect("a font of its own").as_str();
                    let (family, bold, _) = super::super::fonts::split_styled_name(name);
                    (family, bold || p.bold_offset.is_some())
                };
                assert!(parts().all(|p| family(p).0 == font.as_str()));
                assert_eq!((family(of("1.50")).1, family(of("MW")).1), (true, false));
            } else {
                assert!(of("1.50").bold_offset.is_some() && of("MW").bold_offset.is_none());
            }
        };
        check(None);
        super::super::fonts::tests::with_drawing_font(|_| check(super::super::fonts::table_font()));
    }
}
