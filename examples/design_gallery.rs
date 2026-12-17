//! Caffeine drawn in every design ([`PRESETS`]), one picture each, for eyeballing the designs
//! and the line styles they draw in whenever their drawing changes:
//!
//! ```text
//! cargo run --example design_gallery                # into target/design_gallery
//! cargo run --example design_gallery -- out_dir
//! ```
//!
//! Each picture is the exported SVG ([`molecule_to_svg_with`]): on Windows, where the library
//! has its rasterizer, a PNG of it at three times its size on white; elsewhere the SVG itself.

use chembuider_rs::config::StyleConfig;
use chembuider_rs::molecule::design::PRESETS;
use chembuider_rs::molecule::svg::{SvgOptions, molecule_to_svg_with};
use chembuider_rs::molecule::{BondOrder, Molecule};
use std::collections::HashSet;

/// How many times the exported picture's size the PNGs are.
#[cfg(windows)]
const ZOOM: f32 = 3.0;

fn main() {
    let out_dir = std::env::args().nth(1).unwrap_or_else(|| "target/design_gallery".to_string());
    std::fs::create_dir_all(&out_dir).unwrap();
    let style = StyleConfig::default();
    for design in &PRESETS {
        let mut mol = caffeine();
        let atoms: HashSet<u32> = mol.atoms.iter().map(|a| a.id).collect();
        design.apply(&mut mol, &atoms, true);
        let path = write_picture(&format!("{out_dir}/{:02}_{}", design.number, design.id), &mol, &style);
        // The drawing itself, for `render_gallery --from=` to draw on the canvas.
        let json = format!("{out_dir}/{:02}_{}.json", design.number, design.id);
        std::fs::write(json, serde_json::to_string(&mol).unwrap()).unwrap();
        println!("{path}");
    }

    // Every design on one page, six to a row, each with its number and name under it: a
    // document to open in an app and look through.
    let mut page = Molecule::default();
    for (k, design) in PRESETS.iter().enumerate() {
        let (dx, dy) = ((k % 6) as f32 * 9.5, (k / 6) as f32 * 9.5);
        let atoms: HashSet<u32> = add_caffeine(&mut page, [dx, dy]).into_iter().collect();
        design.apply(&mut page, &atoms, true);
        page.add_text([dx - 2.0, dy + 4.6], format!("{:02} {}", design.number, design.name));
    }
    let path = format!("{out_dir}/designs.cdxml");
    std::fs::write(&path, chembuider_rs::molecule::cdx::molecule_to_cdxml(&page)).unwrap();
    println!("{path}");
}

/// `mol`'s picture written to `stem` (with its extension added): the path written.
#[cfg(windows)]
fn write_picture(stem: &str, mol: &Molecule, style: &StyleConfig) -> String {
    let path = format!("{stem}.png");
    std::fs::write(&path, png(mol, style)).unwrap();
    path
}

/// `mol`'s picture written to `stem` (with its extension added): the path written.
#[cfg(not(windows))]
fn write_picture(stem: &str, mol: &Molecule, style: &StyleConfig) -> String {
    let path = format!("{stem}.svg");
    std::fs::write(&path, molecule_to_svg_with(mol, style, &SvgOptions::default()).expect("a picture")).unwrap();
    path
}

/// `mol`'s exported SVG as a PNG at [`ZOOM`] on white.
#[cfg(windows)]
pub fn png(mol: &Molecule, style: &StyleConfig) -> Vec<u8> {
    let svg = molecule_to_svg_with(mol, style, &SvgOptions::default()).expect("a picture");
    let mut opt = resvg::usvg::Options::default();
    opt.fontdb_mut().load_system_fonts();
    let tree = resvg::usvg::Tree::from_str(&svg, &opt).expect("valid SVG");
    let size = tree.size();
    let (w, h) = ((size.width() * ZOOM).ceil() as u32, (size.height() * ZOOM).ceil() as u32);
    let mut pixmap = resvg::tiny_skia::Pixmap::new(w, h).unwrap();
    pixmap.fill(resvg::tiny_skia::Color::WHITE);
    resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(ZOOM, ZOOM), &mut pixmap.as_mut());
    pixmap.encode_png().unwrap()
}

/// Caffeine, drawn as the reference sheet draws it: the six-membered ring pointing up, the
/// five-membered one on its right, a methyl on each nitrogen but N9.
pub fn caffeine() -> Molecule {
    let mut m = Molecule::default();
    add_caffeine(&mut m, [0.0, 0.0]);
    m
}

/// [`caffeine`] added to `m` with its six-membered ring's centre at `centre`: the new atoms' ids.
pub fn add_caffeine(m: &mut Molecule, centre: [f32; 2]) -> Vec<u32> {
    const BOND: f32 = 1.5;
    let first = m.atoms.len();
    let at = |c: [f32; 2], r: f32, deg: f32| {
        let a = deg.to_radians();
        [c[0] + r * a.cos(), c[1] + r * a.sin()]
    };
    let hex = centre;
    // y grows downward: -90° is the top.
    let c6 = m.add_atom("C".into(), at(hex, BOND, -90.0), 0);
    let c5 = m.add_atom("C".into(), at(hex, BOND, -30.0), 0);
    let c4 = m.add_atom("C".into(), at(hex, BOND, 30.0), 0);
    let n3 = m.add_atom("N".into(), at(hex, BOND, 90.0), 0);
    let c2 = m.add_atom("C".into(), at(hex, BOND, 150.0), 0);
    let n1 = m.add_atom("N".into(), at(hex, BOND, 210.0), 0);
    // The pentagon on the C5–C4 edge, outward to the right.
    let r5 = BOND / (2.0 * 36f32.to_radians().sin());
    let apothem = BOND / (2.0 * 36f32.to_radians().tan());
    let edge_x = BOND * 30f32.to_radians().cos();
    let pent = [centre[0] + edge_x + apothem, centre[1]];
    // C5 is at 180° + 36° from the pentagon's centre (y down), C4 at 180° − 36°.
    let n7 = m.add_atom("N".into(), at(pent, r5, 216.0 + 72.0), 0);
    let c8 = m.add_atom("C".into(), at(pent, r5, 0.0), 0);
    let n9 = m.add_atom("N".into(), at(pent, r5, 72.0), 0);
    let ring = [(n1, c2), (c2, n3), (n3, c4), (c4, c5), (c5, c6), (c6, n1), (c5, n7), (n7, c8), (c8, n9), (n9, c4)];
    for (a, b) in ring {
        let order = if [(c4, c5), (c8, n9)].contains(&(a, b)) { BondOrder::Double } else { BondOrder::Single };
        m.add_bond(a, b, order);
    }
    let out = |m: &mut Molecule, atom: u32, element: &str, centre: [f32; 2], order: BondOrder| {
        let p = m.atom_by_id(atom).unwrap().pos;
        let (dx, dy) = (p[0] - centre[0], p[1] - centre[1]);
        let len = (dx * dx + dy * dy).sqrt();
        let q = [p[0] + BOND * dx / len, p[1] + BOND * dy / len];
        let sub = m.add_atom(element.into(), q, 0);
        m.add_bond(atom, sub, order);
    };
    out(m, c6, "O", hex, BondOrder::Double);
    out(m, c2, "O", hex, BondOrder::Double);
    out(m, n1, "C", hex, BondOrder::Single);
    out(m, n3, "C", hex, BondOrder::Single);
    out(m, n7, "C", pent, BondOrder::Single);
    m.atoms[first..].iter().map(|a| a.id).collect()
}
