//! The lasso's translucent fill must cover what the lasso selects, and nothing else.
//!
//! These drive a Select-tool drag through real frames, tessellate what the editor paints with
//! egui's own tessellator, and sample the fill triangles on a pixel grid. The sampled fill is
//! compared with the inside of the lasso polygon by the rule the lasso selects by
//! ([`is_point_in_polygon`], even-odd), so what is shaded is what will be selected.

use super::ChemStructEditor;
use super::interact::is_point_in_polygon;
use crate::testkit::CANVAS;

/// The lasso fill colour, as painted (premultiplied).
fn fill_color() -> egui::Color32 {
    egui::Color32::from_rgba_unmultiplied(100, 150, 255, 30)
}

/// The lasso outline colour.
const OUTLINE: egui::Color32 = egui::Color32::from_rgb(80, 130, 255);

/// Drag the Select tool from `path[0]` through the rest of `path` (one pointer move per frame)
/// and return the tessellated frame painted with the button still down, and the lasso polygon.
fn lasso_frame(path: &[egui::Pos2]) -> (Vec<egui::ClippedPrimitive>, Vec<egui::Pos2>) {
    let ctx = egui::Context::default();
    let mut editor = ChemStructEditor::default();
    let run = |editor: &mut ChemStructEditor, events: Vec<egui::Event>| {
        let raw = egui::RawInput {
            screen_rect: Some(CANVAS),
            events,
            focused: true,
            ..Default::default()
        };
        crate::testkit::run_ui(&ctx, raw, |ui| {
            editor.ui(ui);
        })
    };
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::default(),
    };
    run(&mut editor, vec![egui::Event::PointerMoved(path[0])]);
    let mut out = run(&mut editor, vec![button(path[0], true)]);
    for &p in &path[1..] {
        out = run(&mut editor, vec![egui::Event::PointerMoved(p)]);
    }
    let lasso = editor.lasso_path().to_vec();
    assert!(lasso.len() > 1, "a lasso must be in flight");
    (ctx.tessellate(out.shapes, out.pixels_per_point), lasso)
}

fn distance_to_segment(p: egui::Pos2, a: egui::Pos2, b: egui::Pos2) -> f32 {
    let ab = b - a;
    let t = if ab.length_sq() > 0.0 {
        ((p - a).dot(ab) / ab.length_sq()).clamp(0.0, 1.0)
    } else {
        0.0
    };
    p.distance(a + t * ab)
}

/// Near the lasso's outline the stroke and the anti-aliasing fringe decide, not the rule.
fn near_outline(p: egui::Pos2, poly: &[egui::Pos2], margin: f32) -> bool {
    (0..poly.len()).any(|i| distance_to_segment(p, poly[i], poly[(i + 1) % poly.len()]) < margin)
}

/// The fill's opacity (0–1) at every pixel centre of [`CANVAS`], from the triangles whose
/// vertices are all the fill colour or its transparent fringe.
fn fill_coverage(prims: &[egui::ClippedPrimitive]) -> Vec<f32> {
    let (w, h) = (CANVAS.width() as usize, CANVAS.height() as usize);
    let mut cov = vec![0.0f32; w * h];
    let fill = fill_color();
    for prim in prims {
        let egui::epaint::Primitive::Mesh(mesh) = &prim.primitive else {
            continue;
        };
        for tri in mesh.indices.as_chunks::<3>().0 {
            let v = [0, 1, 2].map(|k| mesh.vertices[tri[k] as usize]);
            let is_fill = v
                .iter()
                .all(|v| v.color == fill || v.color == egui::Color32::TRANSPARENT)
                && v.iter().any(|v| v.color == fill);
            if !is_fill {
                continue;
            }
            raster_triangle(&v, w, h, |i, rgba| {
                cov[i] = (cov[i] + rgba[3] / fill.a() as f32).min(1.0)
            });
        }
    }
    cov
}

/// Call `plot(pixel index, interpolated premultiplied rgba)` for every pixel centre of
/// [`CANVAS`] inside the triangle.
fn raster_triangle(
    v: &[egui::epaint::Vertex; 3],
    w: usize,
    h: usize,
    mut plot: impl FnMut(usize, [f32; 4]),
) {
    let p = v.map(|v| v.pos - CANVAS.min.to_vec2());
    if !p.iter().all(|p| p.x.is_finite() && p.y.is_finite()) {
        return;
    }
    let area = (p[1] - p[0]).x * (p[2] - p[0]).y - (p[1] - p[0]).y * (p[2] - p[0]).x;
    if area.abs() < 1e-6 {
        return;
    }
    let x0 = p
        .iter()
        .map(|p| p.x)
        .fold(f32::INFINITY, f32::min)
        .floor()
        .max(0.0) as usize;
    let x1 = (p
        .iter()
        .map(|p| p.x)
        .fold(f32::NEG_INFINITY, f32::max)
        .ceil()
        .max(0.0) as usize)
        .min(w);
    let y0 = p
        .iter()
        .map(|p| p.y)
        .fold(f32::INFINITY, f32::min)
        .floor()
        .max(0.0) as usize;
    let y1 = (p
        .iter()
        .map(|p| p.y)
        .fold(f32::NEG_INFINITY, f32::max)
        .ceil()
        .max(0.0) as usize)
        .min(h);
    for y in y0..y1 {
        for x in x0..x1 {
            let q = egui::pos2(x as f32 + 0.5, y as f32 + 0.5);
            let e = |a: egui::Pos2, b: egui::Pos2| (b - a).x * (q - a).y - (b - a).y * (q - a).x;
            let (b0, b1, b2) = (
                e(p[1], p[2]) / area,
                e(p[2], p[0]) / area,
                e(p[0], p[1]) / area,
            );
            if b0 < 0.0 || b1 < 0.0 || b2 < 0.0 {
                continue;
            }
            let c = [0, 1, 2].map(|k| v[k].color.to_array().map(|c| c as f32));
            let rgba = [0, 1, 2, 3].map(|ch| b0 * c[0][ch] + b1 * c[1][ch] + b2 * c[2][ch]);
            plot(y * w + x, rgba);
        }
    }
}

/// Pixels the fill paints outside the lasso, and pixels inside it that it leaves bare,
/// away from the outline.
fn fill_errors(path: &[egui::Pos2]) -> (usize, usize, usize) {
    let (prims, lasso) = lasso_frame(path);
    let cov = fill_coverage(&prims);
    let w = CANVAS.width() as usize;
    let (mut outside, mut missing, mut inside_total) = (0, 0, 0);
    for (i, &c) in cov.iter().enumerate() {
        let q = CANVAS.min + egui::vec2((i % w) as f32 + 0.5, (i / w) as f32 + 0.5);
        if near_outline(q, &lasso, 2.0) {
            continue;
        }
        let inside = is_point_in_polygon(q, &lasso);
        inside_total += inside as usize;
        if c >= 0.5 && !inside {
            outside += 1;
        } else if c < 0.5 && inside {
            missing += 1;
        }
    }
    (outside, missing, inside_total)
}

/// The fill's painted area: each fill triangle's area times its mean opacity, overlaps counted
/// twice as they are painted twice.
fn fill_area(prims: &[egui::ClippedPrimitive]) -> f32 {
    let fill = fill_color();
    meshes(prims)
        .flat_map(|mesh| {
            mesh.indices
                .as_chunks::<3>()
                .0
                .iter()
                .map(move |tri| [0, 1, 2].map(|k| mesh.vertices[tri[k] as usize]))
        })
        .filter(|v| {
            v.iter().any(|v| v.color == fill)
                && v.iter()
                    .all(|v| v.color == fill || v.color == egui::Color32::TRANSPARENT)
        })
        .map(|v| {
            let (a, b) = (v[1].pos - v[0].pos, v[2].pos - v[0].pos);
            let opacity = v
                .iter()
                .map(|v| v.color.a() as f32 / fill.a() as f32)
                .sum::<f32>()
                / 3.0;
            0.5 * (a.x * b.y - a.y * b.x).abs() * opacity
        })
        .sum()
}

fn meshes(prims: &[egui::ClippedPrimitive]) -> impl Iterator<Item = &egui::Mesh> {
    prims.iter().filter_map(|p| match &p.primitive {
        egui::epaint::Primitive::Mesh(mesh) => Some(mesh),
        _ => None,
    })
}

/// The pixel centres of [`CANVAS`] inside the lasso: its true area.
fn inside_area(lasso: &[egui::Pos2]) -> f32 {
    let (w, h) = (CANVAS.width() as usize, CANVAS.height() as usize);
    (0..w * h)
        .filter(|i| {
            is_point_in_polygon(
                CANVAS.min + egui::vec2((i % w) as f32 + 0.5, (i / w) as f32 + 0.5),
                lasso,
            )
        })
        .count() as f32
}

fn perimeter(lasso: &[egui::Pos2]) -> f32 {
    (0..lasso.len())
        .map(|i| lasso[i].distance(lasso[(i + 1) % lasso.len()]))
        .sum()
}

// ─── The drags ───────────────────────────────────────────────────────────────

fn at(points: &[(f32, f32)]) -> Vec<egui::Pos2> {
    let origin = CANVAS.min + egui::vec2(150.0, 150.0);
    points
        .iter()
        .map(|&(x, y)| origin + egui::vec2(x, y))
        .collect()
}

/// A straight drag, one point every 15 px.
fn straight_line() -> Vec<egui::Pos2> {
    at(&(0..=20)
        .map(|i| (15.0 * i as f32, 6.0 * i as f32))
        .collect::<Vec<_>>())
}

/// A straight drag as a hand makes it: wobbling a pixel or two either side of the line.
fn shaky_line() -> Vec<egui::Pos2> {
    let wobble = [0.0, 1.5, -1.0, 2.0, -2.0, 0.5, 1.0, -1.5, 2.0, -0.5];
    at(&(0..=30)
        .map(|i| (12.0 * i as f32, 3.0 * i as f32 + wobble[i % wobble.len()]))
        .collect::<Vec<_>>())
}

/// A long, almost straight drag that bows gently one way and then the other.
fn gentle_s() -> Vec<egui::Pos2> {
    at(&(0..=40)
        .map(|i| {
            let t = i as f32 / 40.0;
            (
                450.0 * t,
                120.0 * t + 14.0 * (std::f32::consts::TAU * t).sin(),
            )
        })
        .collect::<Vec<_>>())
}

/// A "C": the fan from the first point would cover the mouth.
fn c_shape() -> Vec<egui::Pos2> {
    let mut pts = Vec::new();
    for i in 0..=24 {
        let a = std::f32::consts::PI * (0.25 + 1.5 * i as f32 / 24.0);
        pts.push((200.0 + 150.0 * a.cos(), 170.0 - 150.0 * a.sin()));
    }
    for i in 0..=24 {
        let a = std::f32::consts::PI * (1.75 - 1.5 * i as f32 / 24.0);
        pts.push((200.0 + 70.0 * a.cos(), 170.0 - 70.0 * a.sin()));
    }
    at(&pts)
}

/// An "L" started at the tip of its short arm.
fn l_shape() -> Vec<egui::Pos2> {
    let corners = [
        (300.0, 260.0),
        (300.0, 320.0),
        (0.0, 320.0),
        (0.0, 0.0),
        (60.0, 0.0),
        (60.0, 260.0),
        (300.0, 260.0),
    ];
    let mut pts = vec![corners[0]];
    for pair in corners.windows(2) {
        let ((x0, y0), (x1, y1)) = (pair[0], pair[1]);
        for k in 1..=6 {
            let t = k as f32 / 6.0;
            pts.push((x0 + t * (x1 - x0), y0 + t * (y1 - y0)));
        }
    }
    at(&pts)
}

/// A figure eight: the path crosses itself once.
fn figure_eight() -> Vec<egui::Pos2> {
    at(&(0..=48)
        .map(|i| {
            let t = std::f32::consts::TAU * i as f32 / 48.0;
            (220.0 + 200.0 * t.sin(), 160.0 + 120.0 * (t.sin() * t.cos()))
        })
        .collect::<Vec<_>>())
}

/// A straight drag at a slant whose points fall between pixels, as on a scaled display:
/// rounding bends it by a hair at each point.
fn slanted_line() -> Vec<egui::Pos2> {
    at(&(0..=25)
        .map(|i| (11.37 * i as f32, 4.21 * i as f32))
        .collect::<Vec<_>>())
}

fn cases() -> Vec<(&'static str, Vec<egui::Pos2>)> {
    vec![
        ("straight_line", straight_line()),
        ("slanted_line", slanted_line()),
        ("shaky_line", shaky_line()),
        ("gentle_s", gentle_s()),
        ("c_shape", c_shape()),
        ("l_shape", l_shape()),
        ("figure_eight", figure_eight()),
    ]
}

// ─── The tests ─────────────────────────────────────────────────────────────────

/// Away from the outline, the fill is painted exactly where the lasso will select: not over the
/// mouth of a "C" or the crook of an "L", and in both loops of a figure eight.
#[test]
fn the_fill_covers_what_the_lasso_selects_and_nothing_else() {
    for (name, path) in cases() {
        let (outside, missing, inside) = fill_errors(&path);
        assert!(
            outside <= 10,
            "{name}: the fill paints {outside} px outside the lasso"
        );
        assert!(
            missing <= 10,
            "{name}: the fill leaves {missing} of {inside} px inside the lasso bare"
        );
    }
}

/// The painted fill is no larger than the lasso's true area, give or take a pixel along the
/// outline: nothing is painted twice, and a straight drag, which encloses nothing, paints
/// (next to) nothing.
#[test]
fn the_fill_area_is_the_lasso_area() {
    for (name, path) in cases() {
        let (prims, lasso) = lasso_frame(&path);
        let (painted, area, tolerance) =
            (fill_area(&prims), inside_area(&lasso), perimeter(&lasso));
        assert!(
            (painted - area).abs() <= tolerance,
            "{name}: the fill paints {painted} px², the lasso encloses {area} px² (tolerance {tolerance})"
        );
    }
    for (name, path) in [
        ("straight_line", straight_line()),
        ("slanted_line", slanted_line()),
    ] {
        let (prims, _) = lasso_frame(&path);
        let painted = fill_area(&prims);
        assert!(
            painted < 1.0,
            "{name}: a straight drag encloses nothing, but the fill paints {painted} px²"
        );
    }
}

/// Where a drag doubles back (the far end of a straight drag), the outline turns round there
/// instead of shooting off across the canvas on a miter.
#[test]
fn the_lasso_is_painted_beside_its_path() {
    for (name, path) in cases() {
        let (prims, lasso) = lasso_frame(&path);
        // A mitered corner reaches out at most four half-widths (0.75 px), and the fringe 0.5 px more.
        let near = egui::Rect::from_points(&lasso).expand(3.5);
        let fill = fill_color();
        for v in meshes(&prims)
            .flat_map(|m| &m.vertices)
            .filter(|v| v.color == fill || v.color == OUTLINE)
        {
            assert!(
                near.contains(v.pos),
                "{name}: the lasso paints at {:?}, away from its path {near:?}",
                v.pos
            );
        }
    }
}
