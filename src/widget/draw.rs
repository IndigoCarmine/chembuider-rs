use super::ChemStructEditor;
use super::rich_text::has_labels;
use super::scene::{self, MoleculeScene, RenderTransform};
use crate::molecule::layout::DropMark;
use crate::render::egui as render;
use crate::render::{DisplayList, Item, Layer, Tag};
use std::collections::{HashMap, HashSet};

// Display rules (label text, folded hydrogens, valence warnings) live in `molecule::depict`.
pub use crate::molecule::depict::{AtomLabel, is_folded_h, is_valence_invalid};
// Read only by the label oracle and tests below.
#[cfg(test)]
use crate::molecule::depict::{HSide, atom_label, displayed_h_count, h_side};

// Geometry helpers from `scene.rs`, for this file's tests.
#[cfg(test)]
pub(crate) use scene::{
    DoubleBondPlacement, double_bond_placement, perp_normal, segment_rect_exit, trimmed_bond_endpoints,
};

/// A laid-out atom label (galley + element-anchored screen rect).
pub use scene::SceneLabel as AtomLabelLayout;

/// The editor's pan/zoom as a [`RenderTransform`], taken from its
/// [`ViewTransform`](super::ViewTransform) so drawing and hit-testing share one camera.
fn editor_transform(editor: &ChemStructEditor, center: egui::Pos2) -> RenderTransform {
    editor.view(center).render_transform()
}

/// Lets `widget::view_tests` check [`editor_transform`] against `mol_to_screen`.
#[cfg(test)]
pub(super) fn editor_transform_for_tests(editor: &ChemStructEditor, center: egui::Pos2) -> RenderTransform {
    editor_transform(editor, center)
}

// ─── Per-frame structure scene ───────────────────────────────────────────────

/// Lay out every visible atom label: the labels of [`structure_scene`] alone.
pub fn compute_label_layouts(
    editor: &ChemStructEditor,
    painter: &egui::Painter,
    center: egui::Pos2,
) -> HashMap<u32, AtomLabelLayout> {
    scene::build_labels(&editor.molecule, &editor.config.style, editor_transform(editor, center), |job| {
        painter.layout_job(job)
    })
}

/// Build the structures' scene once per frame (labels, bonds trimmed at them, ring fills if
/// `ring_fills`, drop shadows) for [`draw_structures`]. Page objects are built by
/// [`draw_page_objects`].
pub fn structure_scene(
    editor: &ChemStructEditor,
    painter: &egui::Painter,
    center: egui::Pos2,
    ring_fills: bool,
) -> MoleculeScene {
    MoleculeScene::build_structures(
        &editor.molecule,
        &editor.config.style,
        editor_transform(editor, center),
        |job| painter.layout_job(job),
        ring_fills,
    )
}

// ─── The structures, from the display list ───────────────────────────────────

/// Paint the structures of `list` back to front: drop shadows, the page's shapes, ring fills and bonds (hovered or
/// selected bonds tinted), the label cuts, then each atom's rings and label.
pub fn draw_structures(editor: &ChemStructEditor, painter: &egui::Painter, center: egui::Pos2, list: &DisplayList) {
    let source = editor.pointed_source();
    let in_source =
        |id: u32| !source.is_empty() && editor.molecule.bond_by_id(id).is_some_and(|b| source.contains(&b.begin));
    let tint = |tag| match tag {
        // What the label under the pointer stands for.
        Tag::Bond(id) if in_source(id) => Some(POINTED),
        tag => bond_tint(editor, tag),
    };
    render::paint_shadows(painter, list);
    render::paint_layer(painter, list, Layer::Shape, tint);
    render::paint_layer(painter, list, Layer::RingFill, tint);
    render::paint_layer(painter, list, Layer::LowLabel, tint);
    render::paint_layer(painter, list, Layer::Bond, tint);
    render::paint_cuts(painter, list);
    draw_atom_labels(editor, painter, center, list, &source);
    render::paint_layer(painter, list, Layer::ShapeOver, tint);
}

/// The colour of what is pointed at.
const POINTED: egui::Color32 = egui::Color32::from_rgb(50, 180, 50);

/// The mark beside a label whose structure is not on the page: a ring struck through. On the screen alone.
fn draw_unlinked(painter: &egui::Painter, at: egui::Pos2, z: f32) {
    // As large as can be seen, however far the view is zoomed out.
    let z = z.max(1.0);
    let (r, stroke) = (3.5 * z, egui::Stroke::new(1.2 * z, egui::Color32::from_rgb(214, 110, 0)));
    painter.circle_stroke(at, r, stroke);
    painter.line_segment([at + egui::vec2(-r, r) * 1.3, at + egui::vec2(r, -r) * 1.3], stroke);
}

/// A hovered bond is tinted green, and so is the bond a context menu is open on; a bond
/// selected on its own is blue, like a selected atom's ring. Everything else keeps its colour.
fn bond_tint(editor: &ChemStructEditor, tag: Tag) -> Option<egui::Color32> {
    let Tag::Bond(id) = tag else { return None };
    if editor.hovered_bond == Some(id) || editor.context_bond == Some(id) {
        Some(egui::Color32::from_rgb(50, 180, 50))
    } else if editor.selected_bonds.contains(&id) {
        Some(egui::Color32::from_rgb(80, 130, 255))
    } else {
        None
    }
}

// ─── Layer 2: atom labels + selection/hover/hotspot rings ────────────────────

/// Each drawn atom's rings (hotspot, selection, hover, over-valence), then its label from
/// `list`, atom by atom.
fn draw_atom_labels(
    editor: &ChemStructEditor,
    painter: &egui::Painter,
    center: egui::Pos2,
    list: &DisplayList,
    source: &HashSet<u32>,
) {
    let labels: HashMap<u32, &Item> = list
        .items
        .iter()
        .filter(|i| i.z == Layer::Label)
        .filter_map(|i| match i.tag {
            Tag::Atom(atom) => Some((atom, i)),
            _ => None,
        })
        .collect();
    // Visual sizes scale with zoom so they track the panzoom transform (z == 1.0 = baseline).
    let z = editor.zoom;
    let bg = editor.config.style.atom_bg_radius * z;
    for atom in &editor.molecule.atoms {
        // A folded hydrogen is drawn nowhere, so a ring around it would hover in empty space.
        if is_folded_h(&editor.molecule, atom.id) {
            continue;
        }
        let sp = editor.mol_to_screen(atom.pos, center);
        let is_hovered = editor.hovered_atom == Some(atom.id) || source.contains(&atom.id);
        let is_selected = editor.selected_atoms.contains(&atom.id);
        let is_hotspot = editor.hotspot_atom == Some(atom.id);

        if is_hotspot {
            painter.circle_stroke(sp, bg + 9.0 * z, egui::Stroke::new(2.0 * z, egui::Color32::from_rgb(255, 140, 0)));
        }
        if is_selected {
            painter.circle_stroke(sp, bg + 5.0 * z, egui::Stroke::new(2.0 * z, egui::Color32::from_rgb(80, 130, 255)));
        }
        if is_hovered {
            painter.circle_stroke(sp, bg + 2.0 * z, egui::Stroke::new(1.5 * z, egui::Color32::from_rgb(50, 180, 50)));
        }
        // Over-valence warning: applies to all atoms, even unlabeled carbons.
        if is_valence_invalid(&editor.molecule, atom.id) {
            draw_dashed_circle(painter, sp, bg + 7.0 * z, egui::Color32::from_rgb(220, 30, 30), 1.5 * z);
        }

        if let Some(label) = labels.get(&atom.id) {
            render::paint_item(painter, label, |_| None);
        }
        if atom
            .compound
            .and_then(|id| editor.molecule.compound_by_id(id))
            .is_some_and(|c| !editor.molecule.is_linked(c))
        {
            let right = editor.last_label_rects.get(&atom.id).map_or(sp, |r| r.right_top());
            draw_unlinked(painter, right + egui::vec2(3.0, -1.0) * z, z);
        }
    }
}

// ─── Layer 2b: page objects (arrows, texts) ──────────────────────────────────

const SELECTED: egui::Color32 = egui::Color32::from_rgb(80, 130, 255);
const HOVERED: egui::Color32 = egui::Color32::from_rgb(50, 180, 50);

/// The labels in the text `t`: a ground under each while the text is pointed at, and the mark of those whose
/// structure is not on the page.
fn draw_text_labels(
    editor: &ChemStructEditor,
    painter: &egui::Painter,
    t: &crate::molecule::PageText,
    xf: scene::RenderTransform,
    hovered: bool,
) {
    let rects = scene::label_rects(t, &editor.config.style, xf, |job| painter.layout_job(job));
    for (rect, name) in rects {
        let Some(compound) = editor.molecule.compound_in(t.id, &name) else { continue };
        if hovered {
            painter.rect_filled(rect.expand(1.0), 2.0, super::compound::LABEL_COLOR.gamma_multiply(0.25));
        }
        if !editor.molecule.is_linked(compound) {
            draw_unlinked(painter, rect.center_top() + egui::vec2(0.0, -2.0) * editor.zoom, editor.zoom);
        }
    }
}

/// Paint the page objects from the shared scene (the geometry the image export draws), tinted
/// when hovered or selected, with the end handles of a lone selected arrow and the arrow being
/// drawn. Returns the screen rect of every text and table painted, and every table's cells,
/// for next frame's hit testing.
pub fn draw_page_objects(editor: &ChemStructEditor, painter: &egui::Painter, center: egui::Pos2) -> PageObjectRects {
    use crate::molecule::PageObject;
    let xf = editor_transform(editor, center);
    let style = &editor.config.style;
    let editing = editor.text_edit.as_ref().and_then(|e| e.id);
    let mut rects = HashMap::new();
    let mut cells = HashMap::new();
    let editing_cell = editor.table_edit.as_ref().map(|e| (e.id, e.cell));
    let paint = |obj: &scene::SceneObject, color: egui::Color32| {
        for s in &obj.strokes {
            painter.line_segment([s.a, s.b], egui::Stroke::new(s.width, color));
        }
        for fill in &obj.fills {
            painter.add(crate::render::egui::polygon(fill, color));
        }
        for line in &obj.texts {
            line.galley.paint(painter, line.rect.min);
        }
    };
    for object in &editor.molecule.objects {
        let id = object.id();
        if editing == Some(id) {
            continue;
        }
        let selected = editor.selected_objects.contains(&id);
        let hovered = editor.hovered_object == Some(id);
        let color = if selected {
            SELECTED
        } else if hovered {
            HOVERED
        } else {
            egui::Color32::BLACK
        };
        if let PageObject::Table(t) = object {
            let mut table = scene::build_table(t, &editor.molecule, style, xf, |job| painter.layout_job(job));
            // The cell being typed into shows the edit box instead of its value.
            if let Some((_, cell)) = editing_cell.filter(|(eid, _)| *eid == id)
                && let Some(&(_, r)) = table.cells.iter().find(|(c, _)| *c == cell)
            {
                table.object.texts.retain(|line| !r.contains(line.rect.center()));
            }
            paint(&table.object, color);
            rects.insert(id, table.object.rect);
            cells.insert(id, table.cells);
            if selected || hovered {
                painter.rect_stroke(
                    table.object.rect.expand(2.0),
                    2.0,
                    egui::Stroke::new(1.0, color),
                    egui::StrokeKind::Outside,
                );
            }
            continue;
        }
        let obj = scene::build_object(object, &editor.molecule, style, xf, |job| painter.layout_job(job));
        if let PageObject::Shape(_) = object {
            // It is painted with the structures, in its own colour: here only that it is chosen.
            if (selected || hovered) && obj.rect.is_finite() {
                let stroke = egui::Stroke::new(1.0, color);
                painter.rect_stroke(obj.rect.expand(3.0), 2.0, stroke, egui::StrokeKind::Outside);
            }
            continue;
        }
        if let PageObject::Text(t) = object
            && has_labels(&t.text)
        {
            draw_text_labels(editor, painter, t, xf, hovered);
        }
        paint(&obj, color);
        if let PageObject::Bracket(_) = object {
            // Its label, for hit testing (the marks are tested by their geometry).
            if let Some(label) = obj.texts.first() {
                rects.insert(id, label.rect);
            }
        }
        if matches!(object, PageObject::Text(_)) {
            rects.insert(id, obj.rect);
            if selected || hovered {
                painter.rect_stroke(
                    obj.rect.expand(2.0),
                    2.0,
                    egui::Stroke::new(1.0, color),
                    egui::StrokeKind::Outside,
                );
            }
        }
    }
    // The ends of a lone selected arrow can be dragged: mark them.
    if let Some(a) = super::interact::lone_selected_arrow(editor) {
        for p in [a.tail, a.head] {
            let sp = xf.apply(p);
            painter.circle(sp, 4.0, egui::Color32::WHITE, egui::Stroke::new(1.5, SELECTED));
        }
    }
    // The handles that shape a lone selected curly arrow: a line from each control point to the
    // end of the piece it pulls on, the control points as rings, the knots between pieces as
    // squares, the ends (dragged onto something else) as diamonds.
    if let Some((_, h)) = super::interact::curly_handles(editor) {
        let thin = egui::Stroke::new(1.0, SELECTED.gamma_multiply(0.7));
        for &(_, p, base) in &h.controls {
            painter.line_segment([xf.apply(base), xf.apply(p)], thin);
        }
        for &(_, p, _) in &h.controls {
            painter.circle(xf.apply(p), 3.5, egui::Color32::WHITE, egui::Stroke::new(1.5, SELECTED));
        }
        for &(_, p) in &h.knots {
            let r = egui::Rect::from_center_size(xf.apply(p), egui::vec2(7.0, 7.0));
            painter.rect(r, 0.0, egui::Color32::WHITE, egui::Stroke::new(1.5, SELECTED), egui::StrokeKind::Middle);
        }
        for p in [h.tail, h.head] {
            let c = xf.apply(p);
            let diamond = vec![
                c + egui::vec2(0.0, -4.5),
                c + egui::vec2(4.5, 0.0),
                c + egui::vec2(0.0, 4.5),
                c + egui::vec2(-4.5, 0.0),
            ];
            painter.add(egui::Shape::convex_polygon(diamond, egui::Color32::WHITE, egui::Stroke::new(1.5, SELECTED)));
        }
    }
    // The handles of a lone selected shape: rings, and squares at the knots of a curve, each
    // control point on a line from its knot.
    if let Some(shape) = super::interact::lone_selected_shape(editor) {
        let handles = shape.handles();
        let ring = egui::Stroke::new(1.5, SELECTED);
        for (h, base) in handles.iter().filter_map(|h| Some((h, h.base?))) {
            painter
                .line_segment([xf.apply(base), xf.apply(h.at)], egui::Stroke::new(1.0, SELECTED.gamma_multiply(0.7)));
        }
        let curve = shape.closed().is_some();
        for h in &handles {
            let at = xf.apply(h.at);
            if curve && h.base.is_none() {
                let knot = egui::Rect::from_center_size(at, egui::vec2(7.0, 7.0));
                painter.rect(knot, 0.0, egui::Color32::WHITE, ring, egui::StrokeKind::Middle);
            } else {
                painter.circle(at, 3.5, egui::Color32::WHITE, ring);
            }
        }
    }
    // The shape being drawn with the Shape tool.
    if let Some(&super::interact::ObjectDrag::NewShape { kind, from, to }) = editor.object_drag() {
        let mut preview = crate::molecule::PageShape::new(kind, from, to, &editor.molecule);
        preview.set_color([80, 140, 255, 180]);
        for piece in scene::build_shape(&preview, xf, &mut |job| painter.layout_job(job)) {
            match piece {
                scene::SceneShape::Polygon(p) => _ = painter.add(crate::render::egui::polygon(&p.points, p.color)),
                scene::SceneShape::Text(t) => t.galley.paint(painter, t.rect.min),
            }
        }
    }
    // The curly arrow being drawn with the Curly arrow tool, bending as it will.
    if let Some(super::interact::ObjectDrag::NewCurly(drawing)) = editor.object_drag() {
        let preview = scene::build_curly(&drawing.arrow(), &editor.molecule, style, xf);
        paint(&preview, egui::Color32::from_rgba_unmultiplied(80, 140, 255, 180));
    }
    // The arrow being drawn with the Arrow tool.
    if let Some(&super::interact::ObjectDrag::NewArrow { tail, head, kind }) = editor.object_drag() {
        let preview = PageObject::Arrow(crate::molecule::PageArrow {
            id: 0,
            tail,
            head,
            kind,
            source: None,
            line: Default::default(),
        });
        let obj = scene::build_object(&preview, &editor.molecule, style, xf, |job| painter.layout_job(job));
        paint(&obj, egui::Color32::from_rgba_unmultiplied(80, 140, 255, 180));
    }
    PageObjectRects { rects, cells }
}

/// Where page objects were painted, for hit testing on the next frame: the rect of each text
/// and table, and each table's value cells.
#[derive(Default)]
pub struct PageObjectRects {
    pub rects: HashMap<u32, egui::Rect>,
    pub cells: HashMap<u32, Vec<(crate::reaction::edit::CellRef, egui::Rect)>>,
}

// ─── Layer 3: overlays ───────────────────────────────────────────────────────

pub fn draw_overlays(editor: &ChemStructEditor, painter: &egui::Painter, center: egui::Pos2) {
    if let Some((src_id, end)) = editor.bond_preview()
        && let Some(src) = editor.molecule.atom_by_id(src_id)
    {
        let sp = editor.mol_to_screen(src.pos, center);
        painter.line_segment(
            [sp, end],
            egui::Stroke::new(1.5 * editor.zoom, egui::Color32::from_rgba_unmultiplied(80, 140, 255, 180)),
        );
    }

    // The selection's knobs, on a stem: the curved arrow that turns it, and beside it the round one
    // that moves it. During a rotation the arrow turns with the selection, on a spoke from the pivot,
    // with the angle turned so far beside it.
    let knobs = super::interact::knobs(editor, center);
    let blue = egui::Color32::from_rgb(80, 130, 255);
    if let Some(ends) = knobs.stem {
        painter.line_segment(ends, egui::Stroke::new(1.0, blue));
    }
    if let Some(handle) = knobs.rotate {
        if let Some(rot) = editor.rotate_drag() {
            let pivot = editor.mol_to_screen(rot.pivot, center);
            painter.line_segment([pivot, handle], egui::Stroke::new(1.0, blue));
            painter.circle_filled(pivot, 2.5, blue);
            // Screen y points down, so a positive turn is clockwise on screen.
            painter.text(
                handle + egui::vec2(14.0, 0.0),
                egui::Align2::LEFT_CENTER,
                format!("{:.0}°", rot.applied.to_degrees()),
                egui::FontId::proportional(12.0),
                blue,
            );
        }
        rotation_arrow(painter, handle, blue);
    }
    if let Some(at) = knobs.shift {
        painter.circle(at, super::interact::MOVE_KNOB_RADIUS, egui::Color32::WHITE, egui::Stroke::new(1.5, blue));
    }

    // The flip button beside the arrow, when one bond leaves the selection to flip it over:
    // a shape and its mirror image either side of a dashed line.
    if let Some(at) = knobs.flip {
        let stroke = egui::Stroke::new(1.2, blue);
        painter.rect_filled(egui::Rect::from_center_size(at, egui::vec2(18.0, 16.0)), 3.0, egui::Color32::WHITE);
        for k in 0..3 {
            let y = at.y - 7.0 + 5.0 * k as f32;
            painter.line_segment([egui::pos2(at.x, y), egui::pos2(at.x, y + 3.0)], stroke);
        }
        let wing = |side: f32| {
            vec![
                egui::pos2(at.x + side * 2.5, at.y - 5.0),
                egui::pos2(at.x + side * 2.5, at.y + 5.0),
                egui::pos2(at.x + side * 8.0, at.y + 5.0),
            ]
        };
        painter.add(egui::Shape::closed_line(wing(-1.0), stroke));
        painter.add(egui::Shape::convex_polygon(wing(1.0), blue, stroke));
    }

    draw_layouts(editor, painter, center);

    if editor.lasso_path().len() > 1 {
        let path = editor.lasso_path();
        // A hand-drawn lasso is rarely convex and often crosses itself, which epaint's path
        // fill (a fan from the first point) cannot take: the fill is meshed here instead.
        painter.add(render::fill_mesh(path, egui::Color32::from_rgba_unmultiplied(100, 150, 255, 30)));
        painter
            .extend(lasso_outline(path, egui::Stroke::new(1.5 * editor.zoom, egui::Color32::from_rgb(80, 130, 255))));
    }

    // Selection rectangle (Ctrl+drag), in the lasso's colours.
    if let Some(rect) = editor.band_rect() {
        painter.rect(
            rect,
            0.0,
            egui::Color32::from_rgba_unmultiplied(100, 150, 255, 30),
            egui::Stroke::new(1.5 * editor.zoom, egui::Color32::from_rgb(80, 130, 255)),
            egui::StrokeKind::Middle,
        );
    }
}

/// The layout frames' borders, which only the canvas shows: faint, and blue for the frame under
/// the pointer (or being moved) and the one selected; and the line or the blank slot where a
/// structure being dragged into a frame would go.
fn draw_layouts(editor: &ChemStructEditor, painter: &egui::Painter, center: egui::Pos2) {
    for frame in &editor.molecule.layouts {
        let Some(rect) = editor.layout_rect(frame.id, center) else { continue };
        let selected = editor.selected_layout().is_some_and(|f| f.id == frame.id);
        let stroke = if selected {
            egui::Stroke::new(1.5, SELECTED)
        } else if editor.hovered_layout == Some(frame.id) {
            egui::Stroke::new(1.0, SELECTED)
        } else {
            egui::Stroke::new(1.0, egui::Color32::from_rgb(190, 198, 214))
        };
        painter.rect_stroke(rect, 4.0, stroke, egui::StrokeKind::Middle);
    }
    match editor.layout_drop_mark() {
        Some(DropMark::Line(ends)) => {
            let ends = ends.map(|p| editor.mol_to_screen(p, center));
            painter.line_segment(ends, egui::Stroke::new(2.5, SELECTED));
            ends.iter().for_each(|&p| _ = painter.circle_filled(p, 3.5, SELECTED));
        }
        Some(DropMark::Slot(b)) => {
            let slot =
                egui::Rect::from_two_pos(editor.mol_to_screen(b.min, center), editor.mol_to_screen(b.max, center));
            painter.rect_filled(slot, 4.0, SELECTED.gamma_multiply(0.12));
            painter.rect_stroke(slot, 4.0, egui::Stroke::new(2.5, SELECTED), egui::StrokeKind::Middle);
        }
        None => {}
    }
}

/// The outline of the closed lasso `points`.
///
/// epaint's miters grow without bound as a corner closes, so where a drag doubles back the miter
/// shoots across the canvas. The outline is therefore broken into open lines at corners whose
/// miter would exceed four half-widths (turns over about 150°).
pub(crate) fn lasso_outline(points: &[egui::Pos2], stroke: egui::Stroke) -> Vec<egui::Shape> {
    let mut pts: Vec<egui::Pos2> = points.to_vec();
    pts.dedup();
    while pts.len() > 1 && pts.first() == pts.last() {
        pts.pop();
    }
    let n = pts.len();
    if n < 2 {
        return Vec::new();
    }
    // A miter reaches out 1 / cos(turn / 2) half-widths; cos(turn / 2) is the length of the
    // mean of the two edges' unit directions.
    const MITER_LIMIT: f32 = 4.0;
    let sharp = |i: usize| {
        let (prev, here, next) = (pts[(i + n - 1) % n], pts[i], pts[(i + 1) % n]);
        let mean = 0.5 * ((here - prev).normalized() + (next - here).normalized());
        mean.length_sq() * MITER_LIMIT * MITER_LIMIT < 1.0
    };
    let Some(first) = (0..n).find(|&i| sharp(i)) else {
        return vec![egui::Shape::closed_line(pts, stroke)];
    };
    // Walk once round the loop from the first sharp corner, ending a line at each.
    let mut shapes = Vec::new();
    let mut run = vec![pts[first]];
    for k in 1..=n {
        let i = (first + k) % n;
        run.push(pts[i]);
        if k == n || sharp(i) {
            shapes.push(egui::Shape::line(std::mem::replace(&mut run, vec![pts[i]]), stroke));
        }
    }
    shapes
}

// ─── Helpers ─────────────────────────────────────────────────────────────────

/// A small clockwise arrow in `rect`: three quarters of a circle ending in an arrowhead. It
/// stands before the angle box's field to say which way a positive angle turns.
pub(crate) fn clockwise_mark(painter: &egui::Painter, rect: egui::Rect, color: egui::Color32) {
    let (c, r) = (rect.center(), rect.width().min(rect.height()) * 0.36);
    let stroke = egui::Stroke::new(1.3, color);
    // Screen y points down, so a growing angle runs clockwise.
    let at = |deg: f32| {
        let a = deg.to_radians();
        c + r * egui::vec2(a.cos(), a.sin())
    };
    let points: Vec<egui::Pos2> = (0..=18).map(|k| at(-240.0 + 15.0 * k as f32)).collect();
    painter.add(egui::Shape::line(points, stroke));
    let (tip, a) = (at(30.0), 30.0_f32.to_radians());
    let along = egui::vec2(-a.sin(), a.cos());
    let across = egui::vec2(a.cos(), a.sin());
    painter.line_segment([tip, tip - 3.5 * along + 3.0 * across], stroke);
    painter.line_segment([tip, tip - 3.5 * along - 3.0 * across], stroke);
}

/// The knob that turns the selection, about `at`: most of a circle ending in a filled arrowhead, on a
/// white ground that lets nothing behind it through.
fn rotation_arrow(painter: &egui::Painter, at: egui::Pos2, color: egui::Color32) {
    const RADIUS: f32 = 6.5;
    painter.circle_filled(at, RADIUS + 3.0, egui::Color32::WHITE);
    let on = |deg: f32| at + RADIUS * egui::Vec2::angled(deg.to_radians());
    // Clockwise from the lower right round to the right, where the head points down: open there.
    let turn = (0..=20).map(|k| on(70.0 + 13.5 * k as f32)).collect();
    painter.add(egui::Shape::line(turn, egui::Stroke::new(1.8, color)));
    let back = on(-20.0);
    let along = egui::Vec2::angled(80.0_f32.to_radians());
    let head = vec![back + 6.5 * along, back + 4.0 * along.rot90(), back - 4.0 * along.rot90()];
    painter.add(egui::Shape::convex_polygon(head, color, egui::Stroke::NONE));
}

/// Draw a dashed circle (used as the over-valence warning ring).
fn draw_dashed_circle(
    painter: &egui::Painter,
    center: egui::Pos2,
    radius: f32,
    color: egui::Color32,
    stroke_width: f32,
) {
    const SEGMENTS: usize = 20;
    let stroke = egui::Stroke::new(stroke_width, color);
    for i in (0..SEGMENTS).step_by(2) {
        let a0 = i as f32 / SEGMENTS as f32 * std::f32::consts::TAU;
        let a1 = (i + 1) as f32 / SEGMENTS as f32 * std::f32::consts::TAU;
        painter.line_segment(
            [
                egui::pos2(center.x + radius * a0.cos(), center.y + radius * a0.sin()),
                egui::pos2(center.x + radius * a1.cos(), center.y + radius * a1.sin()),
            ],
            stroke,
        );
    }
}

/// Plain-text label (scripts flattened) — the rendering path uses `atom_label`; this is
/// the readable oracle used by tests. Kept in sync by `label_oracle_matches_rich_label`.
#[cfg(test)]
fn atom_label_text(mol: &crate::molecule::Molecule, atom: &crate::molecule::Atom) -> String {
    let h = displayed_h_count(mol, atom.id);
    let side = if h >= 1 { h_side(mol, atom.id) } else { HSide::Right };
    let h_part = match h {
        0 => String::new(),
        1 => "H".to_string(),
        n => format!("H{n}"),
    };
    let mut s = match side {
        HSide::Right => format!("{}{}", atom.element, h_part),
        HSide::Left => format!("{}{}", h_part, atom.element),
    };
    match atom.charge {
        0 => {}
        1 => s.push('+'),
        -1 => s.push('-'),
        c if c > 0 => s.push_str(&format!("{}+", c)),
        c => s.push_str(&format!("{}-", -c)),
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::molecule::{BondOrder, Molecule};

    fn label(mol: &Molecule, id: u32) -> String {
        atom_label_text(mol, mol.atom_by_id(id).unwrap())
    }

    /// The built-in NH₂ fragment, as the editor ships it.
    fn nh2() -> crate::molecule::fragment::Fragment {
        crate::Config::embedded().resolve_fragment("NH2").expect("NH2 is a built-in fragment")
    }

    /// A neutral lone (unbonded) atom shows just its symbol, no implicit H.
    #[test]
    fn lone_atoms_show_bare_symbol() {
        let mut m = Molecule::default();
        for el in ["O", "N", "S", "Br", "C", "P", "F"] {
            let id = m.add_atom(el.to_string(), [0.0, 0.0], 0);
            assert_eq!(label(&m, id), el, "lone {el} should render as '{el}'");
        }
    }

    /// A lone ion shows and counts the hydrogens it has, as its SMILES does; one that has none,
    /// or no standard valence, gains none. A bonded ion fills what its bonds leave.
    #[test]
    fn lone_ions_show_their_hydrogens() {
        use crate::molecule::smiles::to_smiles;
        use crate::reaction::formula::MolecularFormula;
        for (el, charge, shown, formula, smiles) in [
            ("N", 1, "NH4+", "H4N", "[NH4+]"),
            ("N", -1, "NH2-", "H2N", "[NH2-]"),
            ("O", 1, "OH3+", "H3O", "[OH3+]"),
            ("O", -1, "OH-", "HO", "[OH-]"),
            ("S", -1, "SH-", "HS", "[SH-]"),
            ("O", -2, "O2-", "O", "[O-2]"),
            ("Cl", -1, "Cl-", "Cl", "[Cl-]"),
            ("Na", 1, "Na+", "Na", "[Na+]"),
            ("Fe", 2, "Fe2+", "Fe", "[Fe+2]"),
            ("H", 1, "H+", "H", "[H+]"),
        ] {
            let mut m = Molecule::default();
            let x = m.add_atom(el.to_string(), [0.0, 0.0], charge);
            let got = (label(&m, x), MolecularFormula::of(&m).plain(), to_smiles(&m));
            assert_eq!(got, (shown.into(), formula.into(), smiles.into()), "{el}{charge:+} alone");
        }
        for (el, charge, shown, formula, smiles) in
            [("N", 1, "NH3+", "CH6N", "C[NH3+]"), ("O", -1, "O-", "CH3O", "C[O-]")]
        {
            let mut m = Molecule::default();
            let c = m.add_atom("C".to_string(), [0.0, 0.0], 0);
            let x = m.add_atom(el.to_string(), [1.0, 0.0], charge);
            m.add_bond(c, x, BondOrder::Single);
            let got = (label(&m, x), MolecularFormula::of(&m).plain(), to_smiles(&m));
            assert_eq!(got, (shown.into(), formula.into(), smiles.into()), "C-{el}{charge:+}");
        }
    }

    /// Once bonded, valence is filled with implicit H (hydroxyl/amine/thiol, etc.).
    #[test]
    fn bonded_heteroatoms_fill_valence_with_h() {
        for (el, want) in [("O", "OH"), ("N", "NH2"), ("S", "SH"), ("Br", "Br"), ("P", "PH2")] {
            let mut m = Molecule::default();
            let c = m.add_atom("C".to_string(), [0.0, 0.0], 0);
            let x = m.add_atom(el.to_string(), [1.0, 0.0], 0);
            m.add_bond(c, x, BondOrder::Single);
            assert_eq!(label(&m, x), want, "C-{el} should render as '{want}'");
        }
        // Carbonyl: a double bond consumes two valences → no H.
        let mut m = Molecule::default();
        let c = m.add_atom("C".to_string(), [0.0, 0.0], 0);
        let o = m.add_atom("O".to_string(), [1.0, 0.0], 0);
        m.add_bond(c, o, BondOrder::Double);
        assert_eq!(label(&m, o), "O", "C=O oxygen should render as 'O'");
    }

    /// A charge changes the hydrogen count by its effect on valence electrons: N⁺/O⁺ gain a
    /// bond (onium), C⁺ and C⁻ lose one, B⁻ gains one (borate).
    #[test]
    fn charge_changes_valence_by_the_atoms_electron_count() {
        for (el, charge, want) in [
            ("C", 1, "CH2+"),  // ethyl cation: CH3+ with one H traded for the bond
            ("C", -1, "CH2-"), // CH3- carbanion
            ("N", 1, "NH3+"),  // NH4+
            ("N", -1, "NH-"),  // NH2- amide
            ("O", 1, "OH2+"),  // H3O+
            ("O", -1, "O-"),   // alkoxide
            ("B", -1, "BH3-"), // BH4- borate
            ("B", 1, "BH+"),   // BH2+ borinium
            ("Si", 1, "SiH2+"),
            ("P", 1, "PH3+"), // PH4+ phosphonium
            ("S", 1, "SH2+"), // H3S+ sulfonium
        ] {
            let mut m = Molecule::default();
            let c = m.add_atom("C".to_string(), [0.0, 0.0], 0);
            let x = m.add_atom(el.to_string(), [1.0, 0.0], charge);
            m.add_bond(c, x, BondOrder::Single);
            assert_eq!(label(&m, x), want, "C-{el}({charge:+}) should render as '{want}'");
        }
    }

    #[test]
    fn over_valence_is_flagged() {
        // Carbon with 5 single bonds → invalid; 4 → valid; 3 → valid (CH).
        let mut m = Molecule::default();
        let c = m.add_atom("C".to_string(), [0.0, 0.0], 0);
        let mut ns = Vec::new();
        for i in 0..5 {
            let n = m.add_atom("H".to_string(), [i as f32 + 1.0, 0.0], 0);
            m.add_bond(c, n, BondOrder::Single);
            ns.push(n);
        }
        assert!(is_valence_invalid(&m, c), "pentavalent carbon must be flagged");
        m.remove_atom(ns[4]);
        assert!(!is_valence_invalid(&m, c), "tetravalent carbon is valid");
        m.remove_atom(ns[3]);
        assert!(!is_valence_invalid(&m, c), "under-valence carbon is valid (implicit H)");

        // Oxygen with a triple bond → over-valence.
        let mut m = Molecule::default();
        let a = m.add_atom("C".to_string(), [0.0, 0.0], 0);
        let o = m.add_atom("O".to_string(), [1.0, 0.0], 0);
        m.add_bond(a, o, BondOrder::Triple);
        assert!(is_valence_invalid(&m, o), "O with a triple bond is over-valence");

        // Hypervalent-but-ordinary sulfur: a sulfonamide S (two S=O, S-N, S-C = 6) is
        // valid; seven bond-orders tips it over.
        let mut m = Molecule::default();
        let s = m.add_atom("S".to_string(), [0.0, 0.0], 0);
        let o1 = m.add_atom("O".to_string(), [0.0, 1.0], 0);
        let o2 = m.add_atom("O".to_string(), [0.0, -1.0], 0);
        let n = m.add_atom("N".to_string(), [1.0, 0.0], 0);
        let c = m.add_atom("C".to_string(), [-1.0, 0.0], 0);
        m.add_bond(s, o1, BondOrder::Double);
        m.add_bond(s, o2, BondOrder::Double);
        m.add_bond(s, n, BondOrder::Single);
        m.add_bond(s, c, BondOrder::Single);
        assert!(!is_valence_invalid(&m, s), "sulfonamide S(VI) must not be flagged");
        let x = m.add_atom("C".to_string(), [1.0, 1.0], 0);
        m.add_bond(s, x, BondOrder::Single);
        assert!(is_valence_invalid(&m, s), "seven bond-orders on S is over-valence");
        // But H-filling still uses the low valence: S with one bond shows SH, not SH5.
        let mut m = Molecule::default();
        let c = m.add_atom("C".to_string(), [0.0, 0.0], 0);
        let s = m.add_atom("S".to_string(), [1.0, 0.0], 0);
        m.add_bond(c, s, BondOrder::Single);
        assert_eq!(label(&m, s), "SH");
    }

    /// C–X with charge `charge` on X, and `n` group hydrogens on X (as a fragment brings them).
    fn charged_with_group_h(el: &str, charge: i8, n: usize) -> (Molecule, u32, Vec<u32>) {
        let mut m = Molecule::default();
        let c = m.add_atom("C".to_string(), [0.0, 0.0], 0);
        let x = m.add_atom(el.to_string(), [1.0, 0.0], charge);
        m.add_bond(c, x, BondOrder::Single);
        let hs = (0..n)
            .map(|i| {
                let h = m.add_atom("H".to_string(), [2.0, i as f32], 0);
                m.atom_by_id_mut(h).unwrap().group_h = true;
                m.add_bond(x, h, BondOrder::Single);
                h
            })
            .collect();
        (m, x, hs)
    }

    /// `donor → acceptor` as a dative bond (an arrow from the donor) in `m`.
    fn dative(m: &mut Molecule, donor: u32, acceptor: u32) {
        let id = m.add_bond(donor, acceptor, BondOrder::Single);
        m.bonds.iter_mut().find(|b| b.id == id).unwrap().stereo = crate::molecule::BondStereo::Dative;
    }

    /// A dative bond takes no valence from either end; formula and SMILES agree with the labels
    /// (SMILES writes the complex as separate components).
    #[test]
    fn a_dative_bond_takes_no_valence() {
        use crate::molecule::smiles::to_smiles;
        use crate::reaction::formula::MolecularFormula;

        // [Fe(NH3)]2+: the ammine nitrogen keeps its three hydrogens.
        let mut m = Molecule::default();
        let fe = m.add_atom("Fe".to_string(), [0.0, 0.0], 2);
        let n = m.add_atom("N".to_string(), [1.5, 0.0], 0);
        dative(&mut m, n, fe);
        assert_eq!(label(&m, n), "NH3");
        assert!(!is_valence_invalid(&m, n));
        assert_eq!(m.bond_order_sum(n), 0);
        assert_eq!(MolecularFormula::of(&m).plain(), "FeH3N");
        assert_eq!(to_smiles(&m), "N.[Fe+2]");

        // Pyridine on a metal: the nitrogen's two ring bonds and its double bond are all it
        // has; the dative bond is no fourth one.
        let mut m = Molecule::default();
        let fe = m.add_atom("Fe".to_string(), [0.0, 3.0], 2);
        let ring: Vec<u32> = (0..6)
            .map(|i| {
                let a = (i as f32) * std::f32::consts::FRAC_PI_3;
                let el = if i == 0 { "N" } else { "C" };
                m.add_atom(el.to_string(), [1.5 * a.sin(), 1.5 * a.cos()], 0)
            })
            .collect();
        for i in 0..6 {
            let order = if i % 2 == 0 { BondOrder::Double } else { BondOrder::Single };
            m.add_bond(ring[i], ring[(i + 1) % 6], order);
        }
        dative(&mut m, ring[0], fe);
        assert_eq!(label(&m, ring[0]), "N");
        assert!(!is_valence_invalid(&m, ring[0]), "the pyridine nitrogen is not over-bonded");
        assert_eq!(MolecularFormula::of(&m).plain(), "C5H5FeN");
        assert_eq!(to_smiles(&m), "C1=CC=CC=N1.[Fe+2]");

        // H3N→BH3: the acceptor keeps its hydrogens too.
        let mut m = Molecule::default();
        let n = m.add_atom("N".to_string(), [0.0, 0.0], 0);
        let b = m.add_atom("B".to_string(), [1.5, 0.0], 0);
        dative(&mut m, n, b);
        let h = |m: &Molecule, id| crate::molecule::depict::displayed_h_count(m, id);
        assert_eq!((h(&m, n), h(&m, b)), (3, 3));
        assert!(!is_valence_invalid(&m, b));
        assert_eq!(MolecularFormula::of(&m).plain(), "BH6N");

        // An ordinary fourth bond on a neutral nitrogen is still flagged.
        let mut m = Molecule::default();
        let fe = m.add_atom("Fe".to_string(), [0.0, 0.0], 0);
        let n = m.add_atom("N".to_string(), [1.5, 0.0], 0);
        m.add_bond(n, fe, BondOrder::Single);
        for i in 0..3 {
            let c = m.add_atom("C".to_string(), [2.5, i as f32], 0);
            m.add_bond(n, c, BondOrder::Single);
        }
        assert!(is_valence_invalid(&m, n));
    }

    /// The warning ring and the label agree on what a charge does: a bond the label has room
    /// for is never flagged, and one it has no room for always is.
    #[test]
    fn over_valence_moves_with_the_charge_like_the_label() {
        // Borate: C–BH2 made B⁻ has room for four, so both hydrogens fold into "BH3-" and
        // nothing is over-bonded or taken.
        let (mut m, b, hs) = charged_with_group_h("B", -1, 2);
        assert_eq!(label(&m, b), "BH3-");
        assert!(hs.iter().all(|&h| is_folded_h(&m, h)), "both hydrogens are in the label");
        assert!(!is_valence_invalid(&m, b), "a borate with three bonds is not over-bonded");
        assert!(m.consume_excess_group_h(b).is_empty(), "nothing is in excess");

        // BF4⁻: four bonds on B⁻ is its full valence.
        let mut m = Molecule::default();
        let b = m.add_atom("B".to_string(), [0.0, 0.0], -1);
        for i in 0..4 {
            let f = m.add_atom("F".to_string(), [1.0, i as f32], 0);
            m.add_bond(b, f, BondOrder::Single);
        }
        assert!(!is_valence_invalid(&m, b), "BF4- is not over-bonded");

        // Cations of the carbon group have room for three: C–SiH3 or C–CH3 made X⁺ carries
        // one bond too many, which is flagged and, being a group hydrogen, taken.
        for el in ["Si", "C"] {
            let (mut m, x, hs) = charged_with_group_h(el, 1, 3);
            assert!(is_valence_invalid(&m, x), "{el}+ with four bonds is over-bonded");
            assert_eq!(m.consume_excess_group_h(x), vec![hs[2]], "{el}+: one hydrogen goes");
            assert!(!is_valence_invalid(&m, x), "{el}+ is back at its valence");
            assert_eq!(label(&m, x), format!("{el}H2+"));
            assert!(hs[..2].iter().all(|&h| is_folded_h(&m, h)), "{el}+: the rest are folded");
        }
        // Four heavy neighbours on C⁺ are flagged too — nothing there to take.
        let mut m = Molecule::default();
        let c = m.add_atom("C".to_string(), [0.0, 0.0], 1);
        for i in 0..4 {
            let n = m.add_atom("C".to_string(), [1.0, i as f32], 0);
            m.add_bond(c, n, BondOrder::Single);
        }
        assert!(is_valence_invalid(&m, c), "a carbocation with four bonds is over-bonded");

        // B⁺ has room for two, so three bonds are one too many.
        let mut m = Molecule::default();
        let b = m.add_atom("B".to_string(), [0.0, 0.0], 1);
        for i in 0..3 {
            let n = m.add_atom("C".to_string(), [1.0, i as f32], 0);
            m.add_bond(b, n, BondOrder::Single);
        }
        assert!(is_valence_invalid(&m, b), "B+ with three bonds is over-bonded");
    }

    /// The rich label carries the same characters as the plain-text oracle, with the H
    /// count as a subscript span and the charge as a superscript span.
    #[test]
    fn label_oracle_matches_rich_label() {
        use crate::widget::rich_text::Script;
        let mut m = Molecule::default();
        let c = m.add_atom("C".to_string(), [0.0, 0.0], 0);
        let n = m.add_atom("N".to_string(), [1.5, 0.0], 1); // NH3+ once bonded (bond from the left)
        let o = m.add_atom("O".to_string(), [3.0, 0.0], -2); // O 2- (over-reduced, but exercises multi-charge)
        m.add_bond(c, n, BondOrder::Single);

        for id in [n, o] {
            let atom = m.atom_by_id(id).unwrap();
            let rich = atom_label(&m, atom).rich;
            let flat: String = rich.spans.iter().map(|s| s.text.as_str()).collect();
            assert_eq!(flat, atom_label_text(&m, atom));
        }

        // NH3+ (bond from the left keeps reading order): 3 subscript, + superscript.
        let rich = atom_label(&m, m.atom_by_id(n).unwrap()).rich;
        let scripts: Vec<(String, Script)> = rich.spans.iter().map(|s| (s.text.clone(), s.style.script)).collect();
        assert_eq!(
            scripts,
            vec![("NH".to_string(), Script::Normal), ("3".to_string(), Script::Sub), ("+".to_string(), Script::Super),]
        );

        // O with charge -2 renders the chemistry-style "2-" superscript.
        let rich = atom_label(&m, m.atom_by_id(o).unwrap()).rich;
        assert_eq!(rich.spans.last().map(|s| (s.text.as_str(), s.style.script)), Some(("2-", Script::Super)));
    }

    /// Only a *group's* hydrogen folds into the label; one the user drew stays an ordinary atom.
    #[test]
    fn only_a_groups_hydrogen_folds_into_the_label() {
        // Drawn on purpose: its own vertex, and it counts against the neighbour's valence
        // like any other bond (C–H with three implicit hydrogens is still methane).
        let mut m = Molecule::default();
        let c = m.add_atom("C".to_string(), [0.0, 0.0], 0);
        let h = m.add_atom("H".to_string(), [1.5, 0.0], 0);
        m.add_bond(c, h, BondOrder::Single);
        assert!(!is_folded_h(&m, h), "a hydrogen placed by hand must stay visible");
        assert_eq!(label(&m, h), "H");

        // Arrived inside an NH2 group: label decoration, folded into "NH2".
        let mut m = Molecule::default();
        let c = m.add_atom("C".to_string(), [0.0, 0.0], 0);
        let n = m.add_atom("N".to_string(), [1.5, 0.0], 0);
        m.add_bond(c, n, BondOrder::Single);
        let group = m.insert_fragment(&nh2(), n, 0.0, false);
        assert!(is_folded_h(&m, group[0]), "a group's hydrogen belongs in its label");
        assert_eq!(label(&m, n), "NH2");
    }

    /// A group hydrogen stays folded only while the label can still show it; once heavy bonds
    /// fill the valence it is drawn, so the over-valence warning points at something visible.
    #[test]
    fn a_group_hydrogen_unfolds_when_the_label_has_no_room() {
        let mut m = Molecule::default();
        let c = m.add_atom("C".to_string(), [0.0, 0.0], 0);
        let n = m.add_atom("N".to_string(), [1.5, 0.0], 0);
        m.add_bond(c, n, BondOrder::Single);
        let h = m.insert_fragment(&nh2(), n, 0.0, false)[0];
        assert!(is_folded_h(&m, h), "one heavy bond leaves the label two hydrogens to show");

        // A second heavy neighbour, double-bonded: N now has three bond-orders of its own.
        let n2 = m.add_atom("N".to_string(), [1.5, 1.5], 0);
        m.add_bond(n, n2, BondOrder::Double);
        assert!(!is_folded_h(&m, h), "with no implicit hydrogen left, the group's must be drawn");
        assert_eq!(label(&m, n), "N", "the label shows no hydrogen it is not holding");
        assert!(is_valence_invalid(&m, n), "four bond-orders on N is over-valence, visibly so");
    }

    /// Hydrogens flip to the free side: a terminal O whose bond comes from the RIGHT
    /// renders "HO"; from the LEFT renders "OH". Anchor chars always cover the element.
    #[test]
    fn h_side_flips_terminal_labels() {
        use crate::widget::rich_text::Script;

        // C at the right of O → bond direction +x from O's perspective → flip: "HO".
        let mut m = Molecule::default();
        let o = m.add_atom("O".to_string(), [0.0, 0.0], 0);
        let c = m.add_atom("C".to_string(), [1.5, 0.0], 0);
        m.add_bond(o, c, BondOrder::Single);
        assert_eq!(h_side(&m, o), HSide::Left);
        let label = atom_label(&m, m.atom_by_id(o).unwrap());
        let flat: String = label.rich.spans.iter().map(|s| s.text.as_str()).collect();
        assert_eq!(flat, "HO");
        assert_eq!(flat, atom_label_text(&m, m.atom_by_id(o).unwrap()));
        assert_eq!(label.anchor_chars, 1..2, "anchor must be the O, after the H");

        // C at the left of O → default order "OH", anchored on the leading O.
        let mut m = Molecule::default();
        let c = m.add_atom("C".to_string(), [0.0, 0.0], 0);
        let o = m.add_atom("O".to_string(), [1.5, 0.0], 0);
        m.add_bond(c, o, BondOrder::Single);
        assert_eq!(h_side(&m, o), HSide::Right);
        let label = atom_label(&m, m.atom_by_id(o).unwrap());
        let flat: String = label.rich.spans.iter().map(|s| s.text.as_str()).collect();
        assert_eq!(flat, "OH");
        assert_eq!(label.anchor_chars, 0..1);

        // Flipped charged amine: H first, count subscript right after the H, charge last.
        let mut m = Molecule::default();
        let n = m.add_atom("N".to_string(), [0.0, 0.0], 1);
        let c = m.add_atom("C".to_string(), [1.5, 0.0], 0);
        m.add_bond(n, c, BondOrder::Single);
        let label = atom_label(&m, m.atom_by_id(n).unwrap());
        let scripts: Vec<(String, Script)> =
            label.rich.spans.iter().map(|s| (s.text.clone(), s.style.script)).collect();
        assert_eq!(
            scripts,
            vec![
                ("H".to_string(), Script::Normal),
                ("3".to_string(), Script::Sub),
                ("N".to_string(), Script::Normal),
                ("+".to_string(), Script::Super),
            ]
        );
        assert_eq!(label.anchor_chars, 2..3, "anchor is the N after H and the count");

        // Near-vertical bond stays in the deadzone → no flip.
        let mut m = Molecule::default();
        let o = m.add_atom("O".to_string(), [0.0, 0.0], 0);
        let c = m.add_atom("C".to_string(), [0.0, 1.5], 0);
        m.add_bond(o, c, BondOrder::Single);
        assert_eq!(h_side(&m, o), HSide::Right);

        // Two neighbors straddling the atom cancel out → no flip.
        let mut m = Molecule::default();
        let o = m.add_atom("O".to_string(), [0.0, 0.0], 0);
        let a = m.add_atom("C".to_string(), [-1.5, 0.0], 0);
        let b = m.add_atom("C".to_string(), [1.5, 0.0], 0);
        m.add_bond(a, o, BondOrder::Single);
        m.add_bond(o, b, BondOrder::Single);
        assert_eq!(h_side(&m, o), HSide::Right);

        // Custom label with an element token: anchor covers the whole leading token.
        let mut m = Molecule::default();
        let x = m.add_atom("Cl".to_string(), [0.0, 0.0], 0);
        let label = atom_label(&m, m.atom_by_id(x).unwrap());
        assert_eq!(label.anchor_chars, 0..2);
        let x2 = m.add_atom("CO2Et".to_string(), [1.0, 0.0], 0);
        let label = atom_label(&m, m.atom_by_id(x2).unwrap());
        assert_eq!(label.anchor_chars, 0..1, "CO2Et anchors on the C only");
    }

    #[test]
    fn segment_rect_exit_finds_the_leaving_point() {
        let rect = egui::Rect::from_min_max(egui::pos2(-10.0, -5.0), egui::pos2(10.0, 5.0));
        let c = egui::pos2(0.0, 0.0);

        // Exit right: t where x reaches 10 on the way to (40, 0).
        let t = segment_rect_exit(c, egui::pos2(40.0, 0.0), rect).unwrap();
        assert!((t - 0.25).abs() < 1e-5);
        // Exit top (y-min side).
        let t = segment_rect_exit(c, egui::pos2(0.0, -20.0), rect).unwrap();
        assert!((t - 0.25).abs() < 1e-5);
        // Diagonal: the y slab (5/20) is hit before the x slab (10/20).
        let t = segment_rect_exit(c, egui::pos2(20.0, 20.0), rect).unwrap();
        assert!((t - 0.25).abs() < 1e-5);
        // Axis-parallel with zero x movement.
        let t = segment_rect_exit(c, egui::pos2(0.0, 50.0), rect).unwrap();
        assert!((t - 0.1).abs() < 1e-5);
        // Never exits: destination inside the rect.
        assert!(segment_rect_exit(c, egui::pos2(5.0, 0.0), rect).is_none());
    }

    #[test]
    fn trimmed_bond_endpoints_clip_at_labels() {
        let p1 = egui::pos2(0.0, 0.0);
        let p2 = egui::pos2(100.0, 0.0);
        let r1 = egui::Rect::from_center_size(p1, egui::vec2(20.0, 10.0));
        let r2 = egui::Rect::from_center_size(p2, egui::vec2(40.0, 10.0));

        // Both ends labeled: clipped at each rect's edge.
        let (a, b) = trimmed_bond_endpoints(p1, p2, Some(r1), Some(r2)).unwrap();
        assert!((a.x - 10.0).abs() < 1e-4 && a.y == 0.0);
        assert!((b.x - 80.0).abs() < 1e-4 && b.y == 0.0);

        // Only one end labeled: the other end stays put.
        let (a, b) = trimmed_bond_endpoints(p1, p2, Some(r1), None).unwrap();
        assert!((a.x - 10.0).abs() < 1e-4);
        assert_eq!(b, p2);

        // Unlabeled: identity.
        assert_eq!(trimmed_bond_endpoints(p1, p2, None, None), Some((p1, p2)));

        // Overlapping label rects swallow the bond entirely.
        let big1 = egui::Rect::from_center_size(p1, egui::vec2(130.0, 10.0));
        let big2 = egui::Rect::from_center_size(p2, egui::vec2(130.0, 10.0));
        assert_eq!(trimmed_bond_endpoints(p1, p2, Some(big1), Some(big2)), None);

        // Whole bond inside one label rect → swallowed too.
        let huge = egui::Rect::from_center_size(p1, egui::vec2(300.0, 30.0));
        assert_eq!(trimmed_bond_endpoints(p1, p2, Some(huge), None), None);
    }

    /// End-to-end: run one headless editor frame (real egui context, real fonts) and check
    /// that a charged amine paints its label as separate galleys — the base "NH", the
    /// subscript count, and the superscript charge — through the full `ui()` paint path.
    #[test]
    fn editor_frame_paints_rich_labels() {
        let ctx = egui::Context::default();
        let mut editor = ChemStructEditor::default();
        let c = editor.molecule.add_atom("C".to_string(), [0.0, 0.0], 0);
        let n = editor.molecule.add_atom("N".to_string(), [1.5, 0.0], 1);
        editor.molecule.add_bond(c, n, BondOrder::Single);

        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 480.0))),
            ..Default::default()
        };
        let output = crate::testkit::run_ui(&ctx, raw, |ui| {
            editor.ui(ui);
        });

        // Collect the text of every painted galley (recursing into shape groups).
        fn collect_text(shape: &egui::Shape, out: &mut Vec<String>) {
            match shape {
                egui::Shape::Text(t) => out.push(t.galley.job.text.clone()),
                egui::Shape::Vec(shapes) => {
                    for s in shapes {
                        collect_text(s, out);
                    }
                }
                _ => {}
            }
        }
        let mut texts = Vec::new();
        for clipped in &output.shapes {
            collect_text(&clipped.shape, &mut texts);
        }
        for expect in ["NH", "3", "+"] {
            assert!(texts.iter().any(|t| t == expect), "expected a '{expect}' galley among painted text {texts:?}");
        }
    }

    /// Anchoring: the element glyph (not the bounding box) is centered on the atom, so a
    /// flipped "HO" extends left of the atom and the O sits exactly on it. Runs the real
    /// layout path (fonts + galleys) inside a headless frame.
    #[test]
    fn labels_anchor_the_element_glyph_on_the_atom() {
        let ctx = egui::Context::default();
        let mut editor = ChemStructEditor::default();
        let o = editor.molecule.add_atom("O".to_string(), [0.0, 0.0], 0);
        let c = editor.molecule.add_atom("C".to_string(), [1.5, 0.0], 0);
        editor.molecule.add_bond(o, c, BondOrder::Single); // bond from the right → "HO"

        let center = egui::pos2(200.0, 150.0);
        let _ = crate::testkit::run_ui(&ctx, egui::RawInput::default(), |ui| {
            let layouts = compute_label_layouts(&editor, ui.painter(), center);
            let layout = &layouts[&o];
            let sp = editor.mol_to_screen([0.0, 0.0], center);
            assert!(layout.rect.contains(sp), "atom must sit inside its label rect");

            // The anchor char (the O of "HO") is centered on the atom position.
            let label = atom_label(&editor.molecule, editor.molecule.atom_by_id(o).unwrap());
            let flat: String = label.rich.spans.iter().map(|s| s.text.as_str()).collect();
            assert_eq!(flat, "HO");
            let a = layout.galley.char_range_rect(label.anchor_chars).unwrap();
            let anchor_screen = layout.rect.min + a.center().to_vec2();
            assert!((anchor_screen.x - sp.x).abs() < 0.75, "{anchor_screen:?} vs {sp:?}");
            assert!((anchor_screen.y - sp.y).abs() < 0.75, "{anchor_screen:?} vs {sp:?}");

            // "HO" extends to the left of the anchored O.
            assert!(layout.rect.center().x < sp.x);
        });
    }

    /// A condensed label whose bond comes from the right is mirrored group by group
    /// (`OC_2H_5` reads `C₂H₅O`, O on the atom); from the left it keeps its reading order.
    #[test]
    fn condensed_labels_mirror_toward_the_free_side() {
        use crate::widget::rich_text::Script;
        let scripts = |label: &crate::molecule::depict::AtomLabel| -> Vec<(String, Script)> {
            label.rich.spans.iter().map(|s| (s.text.clone(), s.style.script)).collect()
        };

        // Ring carbon to the lower right of the substituent: the bond points right → mirror.
        let mut m = Molecule::default();
        let x = m.add_atom("OC_2H_5".to_string(), [0.0, 0.0], 0);
        let c = m.add_atom("C".to_string(), [1.3, 0.75], 0);
        m.add_bond(x, c, BondOrder::Single);
        let label = atom_label(&m, m.atom_by_id(x).unwrap());
        assert_eq!(
            scripts(&label),
            vec![
                ("C".to_string(), Script::Normal),
                ("2".to_string(), Script::Sub),
                ("H".to_string(), Script::Normal),
                ("5".to_string(), Script::Sub),
                ("O".to_string(), Script::Normal),
            ]
        );
        assert_eq!(label.anchor_chars, 4..5, "the O, now last, sits on the atom");
        assert!(label.mirrored);

        // Bond from the left: unchanged reading order, anchored on the leading O.
        let mut m = Molecule::default();
        let c = m.add_atom("C".to_string(), [-1.3, 0.75], 0);
        let x = m.add_atom("OC_2H_5".to_string(), [0.0, 0.0], 0);
        m.add_bond(c, x, BondOrder::Single);
        let label = atom_label(&m, m.atom_by_id(x).unwrap());
        let flat: String = label.rich.spans.iter().map(|s| s.text.as_str()).collect();
        assert_eq!(flat, "OC2H5");
        assert_eq!(label.anchor_chars, 0..1);
        assert!(!label.mirrored);

        // Units move whole, a one-atom unit with hydrogens is mirrored too, and the anchor is the
        // attachment atom's symbol.
        for (text, mirrored, anchor) in [
            ("CO_2Et", "EtO2C", 4..5),
            ("OMe", "MeO", 2..3),
            ("NO_2", "O2N", 2..3),
            ("OCH_3", "H3CO", 3..4),
            ("CH_2OH", "HOH2C", 4..5),
        ] {
            let mut m = Molecule::default();
            let x = m.add_atom(text.to_string(), [0.0, 0.0], 0);
            let c = m.add_atom("C".to_string(), [1.5, 0.0], 0);
            m.add_bond(x, c, BondOrder::Single);
            let label = atom_label(&m, m.atom_by_id(x).unwrap());
            let flat: String = label.rich.spans.iter().map(|s| s.text.as_str()).collect();
            assert_eq!(flat, mirrored, "{text}");
            assert_eq!(label.anchor_chars, anchor, "{text}");
        }

        // One unit (Ph), or not a plain run of element tokens (italic tBu, N(CH3)2): kept as typed.
        for text in ["Ph", "//t//Bu", "N(CH_3)_2"] {
            let mut m = Molecule::default();
            let x = m.add_atom(text.to_string(), [0.0, 0.0], 0);
            let c = m.add_atom("C".to_string(), [1.5, 0.0], 0);
            m.add_bond(x, c, BondOrder::Single);
            let label = atom_label(&m, m.atom_by_id(x).unwrap());
            assert!(!label.mirrored, "{text}");
        }
    }

    /// A name is one unit: `TDP` is no T, D and P, so with its bond on the right it reads as it is
    /// typed, ends on the atom and is moved whole inside a longer label. A name that is spelled
    /// from the pieces of its own structure (`OMe`, `CO2Me`, `BPin`) is still turned round.
    #[test]
    fn a_name_is_never_reversed_letter_by_letter() {
        for (text, shown, anchor) in [
            ("TDP", "TDP", "P"),
            ("TTP", "TTP", "P"),
            ("TEG", "TEG", "G"),
            ("TMS", "TMS", "S"),
            ("TBS", "TBS", "S"),
            ("TES", "TES", "S"),
            ("TIPS", "TIPS", "S"),
            ("TBDPS", "TBDPS", "S"),
            ("TBDMS", "TBDMS", "S"),
            ("PMB", "PMB", "B"),
            ("OTBS", "TBSO", "O"),
            ("OTBDPS", "TBDPSO", "O"),
            ("NHPMB", "PMBHN", "N"),
            ("CH_2OTIPS", "TIPSOH2C", "C"),
            // As before: one unit, and what is made of its own pieces.
            ("Boc", "Boc", "Boc"),
            ("Fmoc", "Fmoc", "Fmoc"),
            ("NHBoc", "BocHN", "N"),
            ("OTf", "TfO", "O"),
            ("OTs", "TsO", "O"),
            ("OMe", "MeO", "O"),
            ("CO_2Me", "MeO2C", "C"),
            ("CF_3", "F3C", "C"),
            ("NO_2", "O2N", "N"),
            ("N_3", "N3", "N"),
            ("MgBr", "BrMg", "Mg"),
            ("BPin", "PinB", "B"),
            ("SiH_3", "SiH3", "Si"),
            ("C_{12}H_{25}", "C12H25", "C"),
            ("OC_{12}H_{25}", "C12H25O", "O"),
            // No name: letters that are no known one are still units.
            ("QXZ", "ZXQ", "Q"),
        ] {
            let mut m = Molecule::default();
            let x = m.add_atom(text.to_string(), [0.0, 0.0], 0);
            let c = m.add_atom("C".to_string(), [1.5, 0.0], 0);
            m.add_bond(x, c, BondOrder::Single);
            let label = atom_label(&m, m.atom_by_id(x).unwrap());
            let flat: Vec<char> = label.rich.spans.iter().flat_map(|s| s.text.chars()).collect();
            assert_eq!(flat.iter().collect::<String>(), shown, "{text}");
            assert_eq!(flat[label.anchor_chars.clone()].iter().collect::<String>(), anchor, "{text} on the atom");
            // From the left everything reads as typed, from its first symbol on.
            m.atom_by_id_mut(c).unwrap().pos = [-1.5, 0.0];
            let label = atom_label(&m, m.atom_by_id(x).unwrap());
            let flat: String = label.rich.spans.iter().map(|s| s.text.as_str()).collect();
            assert_eq!((flat, label.anchor_chars.start), (text.replace(['_', '{', '}'], ""), 0));
        }
    }

    /// The mirrored label is laid out to the left of the atom with its O on it, so the bond
    /// from the right, trimmed at the label rect, reaches the O instead of running under C₂H₅.
    #[test]
    fn mirrored_condensed_label_extends_left_of_the_atom() {
        let ctx = egui::Context::default();
        let mut editor = ChemStructEditor::default();
        let x = editor.molecule.add_atom("OC_2H_5".to_string(), [0.0, 0.0], 0);
        let c = editor.molecule.add_atom("C".to_string(), [1.3, 0.75], 0);
        editor.molecule.add_bond(x, c, BondOrder::Single);

        let center = egui::pos2(200.0, 150.0);
        let _ = crate::testkit::run_ui(&ctx, egui::RawInput::default(), |ui| {
            let layouts = compute_label_layouts(&editor, ui.painter(), center);
            let layout = &layouts[&x];
            let sp = editor.mol_to_screen([0.0, 0.0], center);
            let label = atom_label(&editor.molecule, editor.molecule.atom_by_id(x).unwrap());
            let a = layout.galley.char_range_rect(label.anchor_chars).unwrap();
            let anchor_screen = layout.rect.min + a.center().to_vec2();
            assert!((anchor_screen.x - sp.x).abs() < 0.75, "{anchor_screen:?} vs {sp:?}");
            // The label ends at the O: all of it but half the O lies left of the atom.
            assert!(layout.rect.max.x <= sp.x + a.width(), "{:?} vs {sp:?}", layout.rect);
            assert!(layout.rect.min.x < sp.x - 2.0 * a.width());
        });
    }

    /// Bond lines stop at the label boundary instead of striking through the text.
    #[test]
    fn editor_frame_trims_bonds_at_labels() {
        let ctx = egui::Context::default();
        let mut editor = ChemStructEditor::default();
        let c = editor.molecule.add_atom("C".to_string(), [-1.5, 0.0], 0);
        let o = editor.molecule.add_atom("O".to_string(), [0.0, 0.0], 0);
        editor.molecule.add_bond(c, o, BondOrder::Single);

        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 480.0))),
            ..Default::default()
        };
        let output = crate::testkit::run_ui(&ctx, raw, |ui| {
            editor.ui(ui);
        });

        let label_rect = *editor.last_label_rects.get(&o).expect("O label rect recorded");
        fn collect_lines(shape: &egui::Shape, out: &mut Vec<[egui::Pos2; 2]>) {
            match shape {
                egui::Shape::LineSegment { points, .. } => out.push(*points),
                egui::Shape::Vec(shapes) => {
                    for s in shapes {
                        collect_lines(s, out);
                    }
                }
                _ => {}
            }
        }
        let mut lines = Vec::new();
        for clipped in &output.shapes {
            collect_lines(&clipped.shape, &mut lines);
        }
        // Exactly one bond line, and neither endpoint reaches into the label rect.
        assert!(!lines.is_empty(), "the C-O bond must be painted");
        for [a, b] in &lines {
            assert!(
                !label_rect.contains(*a) && !label_rect.contains(*b),
                "bond endpoint inside label rect: {a:?}/{b:?} in {label_rect:?}"
            );
        }
    }

    /// Wide labels are clickable over their whole text via last-frame label rects.
    #[test]
    fn hit_test_covers_the_label_rect() {
        let ctx = egui::Context::default();
        let mut editor = ChemStructEditor::default();
        let a = editor.molecule.add_atom("CO2Et".to_string(), [0.0, 0.0], 0);

        let center = egui::pos2(200.0, 150.0);
        let _ = crate::testkit::run_ui(&ctx, egui::RawInput::default(), |ui| {
            let layouts = compute_label_layouts(&editor, ui.painter(), center);
            editor.last_label_rects = layouts.iter().map(|(id, l)| (*id, l.rect)).collect();
        });

        let rect = editor.last_label_rects[&a];
        assert!(rect.width() > 30.0, "CO2Et should lay out wide, got {rect:?}");
        let sp = editor.mol_to_screen([0.0, 0.0], center);
        let far_point = egui::pos2(rect.max.x - 2.0, rect.center().y);
        assert!(
            sp.distance(far_point) > super::super::NODE_HIT_RADIUS_PX,
            "test point must be outside the base hit circle"
        );
        assert_eq!(editor.hit_test_atom(far_point, center), Some(a));
        // Outside both circle and rect: no hit.
        assert_eq!(editor.hit_test_atom(egui::pos2(rect.max.x + 30.0, rect.max.y + 30.0), center), None);
    }

    /// Side-decision for double-bond line placement. The helper is space-agnostic, so the test
    /// works in plain (molecule-like) coordinates: bond along the x axis with normal (0, 1).
    #[test]
    fn double_bond_placement_picks_substituent_side() {
        let p1 = egui::Pos2::new(0.0, 0.0);
        let p2 = egui::Pos2::new(2.0, 0.0);
        let normal = perp_normal(p1, p2); // (0, 1) for a horizontal bond

        // Ring-like / cis: both neighbors above the axis (same, +normal side) → Centered(+1).
        let cis = [egui::Pos2::new(0.0, 1.0), egui::Pos2::new(2.0, 1.0)];
        assert_eq!(double_bond_placement(p1, p2, normal, &cis), DoubleBondPlacement::Centered(1.0),);

        // Cis on the other side → Centered(-1).
        let cis_neg = [egui::Pos2::new(0.0, -1.0), egui::Pos2::new(2.0, -1.0)];
        assert_eq!(double_bond_placement(p1, p2, normal, &cis_neg), DoubleBondPlacement::Centered(-1.0),);

        // Trans: one neighbor on each side → Symmetric.
        let trans = [egui::Pos2::new(0.0, 1.0), egui::Pos2::new(2.0, -1.0)];
        assert_eq!(double_bond_placement(p1, p2, normal, &trans), DoubleBondPlacement::Symmetric,);

        // Asymmetric: two neighbors above, one below → inset line toward the majority.
        let asym = [egui::Pos2::new(0.0, 1.0), egui::Pos2::new(2.0, 1.0), egui::Pos2::new(2.0, -1.0)];
        assert_eq!(double_bond_placement(p1, p2, normal, &asym), DoubleBondPlacement::Centered(1.0),);
        let asym_neg = [egui::Pos2::new(0.0, -1.0), egui::Pos2::new(2.0, -1.0), egui::Pos2::new(0.0, 1.0)];
        assert_eq!(double_bond_placement(p1, p2, normal, &asym_neg), DoubleBondPlacement::Centered(-1.0),);

        // Terminal / isolated: no neighbors → Symmetric.
        assert_eq!(double_bond_placement(p1, p2, normal, &[]), DoubleBondPlacement::Symmetric,);
    }
}
