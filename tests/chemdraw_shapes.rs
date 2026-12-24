//! The page shapes against ChemDraw's own drawing of them. `fixtures/shapes/*.cdxml` and `.cdx`
//! were saved by ChemDraw 26; the `.txt` beside them holds what was measured in the SVG it
//! exported of the same document: per labelled cell the label and where it is, the box round the
//! ink and its darkness (area times how dark), in points.

use chembuider_rs::config::StyleConfig;
use chembuider_rs::molecule::Molecule;
use chembuider_rs::molecule::cdx::{read_cdx, read_cdxml};
use chembuider_rs::molecule::svg::molecule_to_svg_with;

/// SVG pixels to a point.
const PX: f64 = 50.0 / 9.6;
/// Pixels to a point here: a line of 0.6 is a whole number of them.
const FINE: f64 = 20.0;

struct Polygon {
    points: Vec<[f64; 2]>,
    /// How dark, of 0 to 1, by its darkest channel.
    dark: f64,
    alpha: f64,
}

fn attribute<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let at = tag.find(&format!(" {name}=\""))? + name.len() + 3;
    tag[at..].split('"').next()
}

fn number(tag: &str, name: &str) -> f64 {
    attribute(tag, name).unwrap().parse().unwrap()
}

/// What is drawn of `mol`, but for its texts, in the document's points.
fn drawn(mol: &Molecule) -> Vec<Polygon> {
    let svg = molecule_to_svg_with(mol, &StyleConfig::default(), &Default::default()).unwrap();
    let mut out = Vec::new();
    for tag in svg.split('<') {
        let points = if tag.starts_with("polygon ") {
            let numbers: Vec<f64> =
                attribute(tag, "points").unwrap().split([' ', ',']).map(|v| v.parse::<f64>().unwrap() / PX).collect();
            numbers.chunks(2).map(|p| [p[0], p[1]]).collect()
        } else if tag.starts_with("line ") {
            let [x1, y1, x2, y2, w] = ["x1", "y1", "x2", "y2", "stroke-width"].map(|n| number(tag, n) / PX);
            let long = (x2 - x1).hypot(y2 - y1).max(1e-9);
            let (x, y) = ((y2 - y1) / long * w / 2.0, (x1 - x2) / long * w / 2.0);
            vec![[x1 + x, y1 + y], [x2 + x, y2 + y], [x2 - x, y2 - y], [x1 - x, y1 - y]]
        } else {
            continue;
        };
        let color = attribute(tag, "fill").filter(|c| *c != "none").or(attribute(tag, "stroke")).unwrap();
        let least = match color.strip_prefix("rgb(") {
            Some(rgb) => {
                rgb.trim_end_matches(')').split(',').map(|v| v.trim().parse::<f64>().unwrap()).fold(255.0, f64::min)
            }
            None => 0.0,
        };
        let alpha = attribute(tag, "fill-opacity").map_or(1.0, |v| v.parse().unwrap());
        out.push(Polygon { points, dark: 1.0 - least / 255.0, alpha });
    }
    out
}

/// The darkness of a cell of the page, `left`, `top` and `size` in points, pixel by pixel.
fn paint(polygons: &[Polygon], [left, top]: [f64; 2], [w, h]: [f64; 2]) -> Vec<Vec<f64>> {
    let (columns, rows) = ((w * FINE) as usize, (h * FINE) as usize);
    let mut cell = vec![vec![0.0; columns]; rows];
    for p in polygons {
        let far = |k: usize| p.points.iter().fold([f64::MAX, f64::MIN], |r, q| [r[0].min(q[k]), r[1].max(q[k])]);
        let ([x0, x1], [y0, y1]) = (far(0), far(1));
        if x1 < left || x0 > left + w || y1 < top || y0 > top + h {
            continue;
        }
        for (row, line) in cell.iter_mut().enumerate() {
            let y = top + (row as f64 + 0.5) / FINE;
            let n = p.points.len();
            // SVG fills by winding.
            let mut crossings: Vec<(f64, i32)> = (0..n)
                .filter_map(|i| {
                    let (a, b) = (p.points[i], p.points[(i + 1) % n]);
                    ((a[1] > y) != (b[1] > y))
                        .then(|| (a[0] + (b[0] - a[0]) * (y - a[1]) / (b[1] - a[1]), if a[1] > y { 1 } else { -1 }))
                })
                .collect();
            crossings.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut winding = 0;
            for pair in crossings.windows(2) {
                winding += pair[0].1;
                if winding == 0 {
                    continue;
                }
                let column = |x: f64| (((x - left) * FINE - 0.5).ceil().max(0.0) as usize).min(columns);
                for v in &mut line[column(pair[0].0)..column(pair[1].0).max(column(pair[0].0))] {
                    *v += (p.dark - *v) * p.alpha;
                }
            }
        }
    }
    cell
}

fn numbers(field: &str) -> Vec<f64> {
    field.split(' ').map(|v| v.parse().unwrap()).collect()
}

/// Every cell of `measured` against `mol`; the greatest differences: of an edge of the box round
/// the ink (points), and of its darkness (a part of it).
#[track_caller]
fn compare(mol: &Molecule, measured: &str) {
    let polygons = drawn(mol);
    let mut wrong = Vec::new();
    for line in measured.lines() {
        let fields: Vec<&str> = line.split('|').collect();
        let (name, at, want) = (fields[0], numbers(fields[1]), numbers(fields[2]));
        // One the editor has as a curly arrow of its own, drawn in its own style.
        if name == "arc, dashed" {
            continue;
        }
        let (left, top) = (at[0] - 44.0, at[1] - 63.0);
        let cell = paint(&polygons, [left, top], [88.0, 55.0]);
        let mut ink = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
        let mut dark = 0.0;
        for (row, line) in cell.iter().enumerate() {
            for (column, v) in line.iter().enumerate().filter(|(_, v)| **v > 0.02) {
                let (x, y) = (left + column as f64 / FINE, top + row as f64 / FINE);
                ink = [ink[0].min(x), ink[1].min(y), ink[2].max(x + 1.0 / FINE), ink[3].max(y + 1.0 / FINE)];
                dark += v / FINE / FINE;
            }
        }
        let off = ink.iter().zip(&want).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max);
        // Their letters, which are not measured here, are in the frames of these and on the plate.
        let text = matches!(name, "Racemic" | "Absolute" | "Relative" | "TLC plate");
        let want_dark: f64 = fields[3].parse().unwrap();
        let darker = if text { 0.0 } else { (dark - want_dark).abs() / want_dark };
        println!("{name:22} box {off:.2} darkness {darker:.3}");
        if off > 0.4 || darker > 0.05 {
            wrong.push(format!("{name}: box {ink:.2?} for {want:?}, darkness {dark:.1} for {want_dark}"));
        }
    }
    assert!(measured.lines().count() > 100);
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn every_shape_is_drawn_as_chemdraw_draws_it() {
    let read = read_cdxml(include_str!("fixtures/shapes/line1.cdxml")).unwrap();
    assert_eq!(read.other_objects, 0, "none is left out");
    compare(&read.molecule, include_str!("fixtures/shapes/line1.txt"));
}

#[test]
fn chemdraws_own_cdx_is_drawn_the_same() {
    let read = read_cdx(include_bytes!("fixtures/shapes/line1.cdx")).unwrap();
    assert_eq!(read.other_objects, 0, "none is left out");
    compare(&read.molecule, include_str!("fixtures/shapes/line1.txt"));
}

/// The same shapes in a document with lines of 0.6 pt, bold ones of 2 and a hash spacing of 2.
#[test]
fn shapes_follow_the_documents_line_widths() {
    let read = read_cdxml(include_str!("fixtures/shapes/line06.cdxml")).unwrap();
    assert_eq!(read.other_objects, 0);
    compare(&read.molecule, include_str!("fixtures/shapes/line06.txt"));
}
