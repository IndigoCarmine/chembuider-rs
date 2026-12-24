//! Tests of the ChemDraw look.

use super::*;
use crate::molecule::cdx::read_cdx;
use crate::molecule::{BondOrder, Molecule};

fn fixture(name: &str) -> Molecule {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name);
    read_cdx(&std::fs::read(path).unwrap()).unwrap().molecule
}

fn drawn(mol: &Molecule) -> Option<Arc<Picture>> {
    picture(mol, &StyleConfig::default())
}

/// The distance from `p` to the nearest corner of a bond's shapes.
fn reach(picture: &Picture, bond: u32, p: P) -> f64 {
    let points = picture.bonds[&bond].iter().flatten();
    points.map(|q| (q[0] - p[0]).hypot(q[1] - p[1])).fold(f64::INFINITY, f64::min)
}

fn at(mol: &Molecule, atom: u32) -> P {
    mol.atoms.iter().find(|a| a.id == atom).unwrap().pos.map(|v| v as f64 * PER_UNIT)
}

/// A bond of `mol` between two atoms drawn without a label.
fn bare_bond(mol: &Molecule, picture: &Picture) -> (u32, u32, u32) {
    let bare = |a: u32| !picture.labels.contains_key(&a);
    let bond = mol.bonds.iter().find(|b| bare(b.begin) && bare(b.end)).unwrap();
    (bond.id, bond.begin, bond.end)
}

#[test]
fn only_a_chemdraw_document_has_the_look_and_the_style_turns_it_off() {
    let theirs = fixture("chemdraw26_benzene.cdx");
    assert!(theirs.look.is_some() && drawn(&theirs).is_some());
    let off = StyleConfig { chemdraw_look: false, ..StyleConfig::default() };
    assert!(picture(&theirs, &off).is_none());

    let mut own = Molecule::default();
    let a = own.add_atom("C".into(), [0.0, 0.0], 0);
    let b = own.add_atom("C".into(), [1.5, 0.0], 0);
    own.add_bond(a, b, BondOrder::Single);
    assert!(drawn(&own).is_none());
}

#[test]
fn the_same_molecule_is_not_worked_out_again() {
    let mol = fixture("chemdraw26_charge_stereo.cdx");
    let first = drawn(&mol).unwrap();
    assert!(Arc::ptr_eq(&first, &drawn(&mol.clone()).unwrap()));
}

/// The geometry comes from the molecule as it is now: a moved atom takes its bonds with it.
#[test]
fn a_moved_atom_takes_its_bonds_along() {
    let mut mol = fixture("chemdraw26_benzene.cdx");
    let before = drawn(&mol).unwrap();
    let (bond, a, _) = bare_bond(&mol, &before);
    let old = at(&mol, a);
    assert!(reach(&before, bond, old) < 20.0);
    mol.atoms.iter_mut().find(|x| x.id == a).unwrap().pos[0] += 0.8;
    let after = drawn(&mol).unwrap();
    assert!(reach(&after, bond, at(&mol, a)) < 20.0, "drawn to the new place");
    assert!(reach(&after, bond, old) > 60.0, "and not to the old one");
}

/// An atom and a bond added in the editor are drawn in the look too.
#[test]
fn a_bond_added_later_is_drawn() {
    let mut mol = fixture("chemdraw26_benzene.cdx");
    let start = mol.atoms[0].id;
    let p = mol.atoms[0].pos;
    let new = mol.add_atom("C".into(), [p[0] + 1.0, p[1] - 1.0], 0);
    mol.add_bond(start, new, BondOrder::Single);
    let bond = mol.bonds.last().unwrap().id;
    let picture = drawn(&mol).unwrap();
    assert!(reach(&picture, bond, at(&mol, new)) < 20.0);
    assert!(picture.order.contains(&bond));
}

/// Of two bonds that cross, one is broken where the other passes.
#[test]
fn a_crossed_bond_is_broken() {
    let mut mol = fixture("chemdraw26_benzene.cdx");
    let mut line = |a: [f32; 2], b: [f32; 2]| {
        let a = mol.add_atom("C".into(), a, 0);
        let b = mol.add_atom("C".into(), b, 0);
        mol.add_bond(a, b, BondOrder::Single);
        mol.bonds.last().unwrap().id
    };
    let across = line([50.0, 50.0], [54.0, 50.0]);
    let down = line([52.0, 48.0], [52.0, 52.0]);
    let picture = drawn(&mol).unwrap();
    let mut pieces = [picture.bonds[&across].len(), picture.bonds[&down].len()];
    pieces.sort();
    assert_eq!(pieces, [1, 2]);
}

/// A bond to a label stops short of its atom; one to a bare atom does not.
#[test]
fn a_bond_stops_at_the_letters() {
    let mol = fixture("chemdraw26_charge_stereo.cdx");
    let picture = drawn(&mol).unwrap();
    let mut seen = 0;
    for bond in mol.bonds.iter().filter(|b| picture.bonds.contains_key(&b.id)) {
        for atom in [bond.begin, bond.end] {
            if picture.labels.contains_key(&atom) {
                assert!(reach(&picture, bond.id, at(&mol, atom)) > 40.0, "bond {} runs into its label", bond.id);
                seen += 1;
            }
        }
    }
    assert!(seen > 0);
}

/// The look is kept with a saved molecule, and forgets what was deleted.
#[test]
fn the_look_is_saved_with_the_molecule() {
    let mut mol = fixture("chemdraw26_charge_stereo.cdx");
    let json = serde_json::to_string(&mol).unwrap();
    let back: Molecule = serde_json::from_str(&json).unwrap();
    assert!(back.look == mol.look);
    assert_eq!(drawn(&back).unwrap().bonds, drawn(&mol).unwrap().bonds);

    let gone = mol.atoms[0].id;
    mol.remove_atom(gone);
    let back: Molecule = serde_json::from_str(&serde_json::to_string(&mol).unwrap()).unwrap();
    assert!(!back.look.unwrap().atoms.contains_key(&gone));
}

/// Everything the canvas draws of `mol`, written out.
fn picture_text(mol: &Molecule, style: &StyleConfig, view: &mut egui::epaint::text::FontsView<'_>) -> String {
    use crate::widget::{SCALE_FACTOR, scene};
    let xf = scene::RenderTransform { coord_scale: SCALE_FACTOR, offset: egui::Vec2::ZERO, visual_scale: 1.0 };
    let s = scene::MoleculeScene::build(mol, style, xf, |job| view.layout_job(job));
    let mut out = String::new();
    let mut galley = |g: &crate::widget::rich_text::RichGalley, rect: egui::Rect| {
        for p in &g.parts {
            let at = rect.min + p.offset;
            let text = p.galley.text();
            out +=
                &format!("{text} {at:.2?} {:.2} {} {:?} {:?} {:?}\n", p.size, p.italic, p.font, p.color, p.bold_offset);
        }
    };
    let mut labels: Vec<_> = s.labels.iter().collect();
    labels.sort_by_key(|(id, _)| **id);
    labels.into_iter().for_each(|(_, l)| galley(&l.galley, l.rect));
    s.objects.iter().flat_map(|o| &o.texts).for_each(|t| galley(&t.galley, t.rect));
    for b in &s.bonds {
        out += &format!("{} {:.2?} {:.2?} {:?} {:?} {:?}\n", b.bond_id, b.strokes, b.fills, b.washes, b.under, b.color);
    }
    for o in &s.objects {
        out += &format!("{} {:.2?} {:.2?}\n", o.object_id, o.strokes, o.fills);
    }
    out + &s.ring_fills.iter().map(|f| format!("{:.2?} {:?}\n", f.points, f.color)).collect::<String>()
}

/// Every property the editor can change is seen to change in the look: whatever makes a
/// difference to the ordinary drawing makes one to this.
#[test]
fn every_edit_shows_in_the_look() {
    use crate::molecule::{BondStereo, BracketShape, DoublePosition, LineStyle, PageObject, RingFill, TextAlign};
    use crate::widget::fonts;

    // To see a change of font the system must have it: Linux has Liberation Serif for Times.
    let serif = ["Times New Roman", "Liberation Serif"].into_iter().find(|f| fonts::is_installed(f));
    let serif = FontName::new(serif.expect("a serif font to change to"));

    type Edit = Box<dyn Fn(&mut Molecule)>;
    let edits = |mol: &Molecule| {
        let mut out: Vec<(String, Edit)> = Vec::new();
        macro_rules! edit {
            ($list:ident, $id:expr, $name:expr, |$x:ident| $body:expr) => {{
                let id = $id;
                out.push((
                    format!("{} {id}: {}", stringify!($list), $name),
                    Box::new(move |m: &mut Molecule| {
                        let $x = m.$list.iter_mut().find(|x| x.id == id).unwrap();
                        $body;
                    }),
                ));
            }};
        }
        for a in &mol.atoms {
            for element in ["C", "N", "O", "Ph"] {
                edit!(atoms, a.id, element, |x| x.element = element.into());
            }
            for by in [-1, 1] {
                edit!(atoms, a.id, format!("charge {by}"), |x| x.charge += by);
            }
            edit!(atoms, a.id, "colour", |x| x.color = Some([200, 10, 10, 255]));
            edit!(atoms, a.id, "moved", |x| x.pos[0] += 0.3);
            edit!(atoms, a.id, "bold", |x| x.label_style.bold ^= true);
            edit!(atoms, a.id, "italic", |x| x.label_style.italic ^= true);
            edit!(atoms, a.id, "size", |x| x.label_style.size = Some(17.0));
            edit!(atoms, a.id, "font", |x| x.label_style.font = Some(serif));
            let id = a.id;
            out.push((format!("atom {id}: deleted"), Box::new(move |m| m.remove_atom(id))));
            out.push((
                format!("atom {id}: a bond more"),
                Box::new(move |m| {
                    let p = m.atom_by_id(id).unwrap().pos;
                    let new = m.add_atom("C".into(), [p[0] + 0.7, p[1] - 1.2], 0);
                    m.add_bond(id, new, BondOrder::Single);
                }),
            ));
        }
        for b in &mol.bonds {
            let id = b.id;
            out.push((format!("bond {id}: deleted"), Box::new(move |m| m.remove_bond(id))));
            let orders = [BondOrder::Single, BondOrder::Double, BondOrder::Triple, BondOrder::Quadruple];
            for stereo in [
                BondStereo::None,
                BondStereo::WedgeUp,
                BondStereo::WedgeDown,
                BondStereo::Bold,
                BondStereo::Dashed,
                BondStereo::Wavy,
                BondStereo::Hashed,
                BondStereo::HollowWedge,
                BondStereo::Dative,
            ] {
                for order in &orders {
                    let (order, stereo) = (order.clone(), stereo.clone());
                    let name = format!("{order:?} {stereo:?}");
                    edit!(bonds, id, name, |x| (x.order, x.stereo) = (order.clone(), stereo.clone()));
                }
            }
            edit!(bonds, id, "colour", |x| x.color = Some([200, 10, 10, 255]));
            edit!(bonds, id, "width", |x| x.width = Some(3.0));
            edit!(bonds, id, "underlay", |x| x.underlay = Some([200, 200, 10, 90]));
            edit!(bonds, id, "turned", |x| std::mem::swap(&mut x.begin, &mut x.end));
            edit!(bonds, id, "pencil", |x| x.line_style = LineStyle::Pencil);
        }
        for (k, o) in mol.objects.iter().enumerate() {
            let mut object = |name: &str, f: Box<dyn Fn(&mut PageObject)>| {
                out.push((format!("object {k}: {name}"), Box::new(move |m| f(&mut m.objects[k]))));
            };
            macro_rules! change {
                ($name:expr, $kind:ident, |$x:ident| $body:expr) => {
                    object(
                        $name,
                        Box::new(move |o| {
                            if let PageObject::$kind($x) = o {
                                $body;
                            }
                        }),
                    )
                };
            }
            match o {
                PageObject::Text(_) => {
                    change!("text", Text, |x| x.text = "other".into());
                    change!("bold", Text, |x| x.text = format!("**{}**", x.text));
                    change!("moved", Text, |x| x.pos[0] += 0.3);
                    change!("colour", Text, |x| x.color = Some([200, 10, 10, 255]));
                    change!("right", Text, |x| x.align = TextAlign::Right);
                }
                PageObject::Arrow(_) => {
                    change!("head", Arrow, |x| x.head[0] += 0.3);
                    change!("tail", Arrow, |x| x.tail[1] += 0.3);
                    change!("equilibrium", Arrow, |x| x.kind = crate::molecule::ArrowKind::Equilibrium);
                }
                PageObject::Bracket(_) => {
                    change!("label", Bracket, |x| x.label = "77".into());
                    change!("atoms", Bracket, |x| {
                        x.atoms.pop();
                    });
                    for shape in [BracketShape::Round, BracketShape::Curly, BracketShape::Square] {
                        change!("shape", Bracket, |x| x.shape = shape);
                    }
                }
                _ => {}
            }
        }
        for k in 0..mol.ring_fills.len() {
            out.push((format!("ring {k}: colour"), Box::new(move |m| m.ring_fills[k].color = [1, 2, 3, 255])));
        }
        let ring = mol.atoms.iter().take(3).map(|a| a.id).collect::<Vec<_>>();
        if ring.len() == 3 {
            let color = [9, 90, 190, 255];
            out.push((
                "a ring filled".into(),
                Box::new(move |m| {
                    m.ring_fills.push(RingFill { atoms: ring.clone(), color });
                }),
            ));
        }
        out
    };

    let (on, off) = (StyleConfig::default(), StyleConfig { chemdraw_look: false, ..StyleConfig::default() });
    fonts::tests::with_drawing_font(|_| {
        let mut fonts = fonts::standalone_fonts();
        let mut view = fonts.with_pixels_per_point(1.0);
        let mut ignored = Vec::new();
        let mut checked = 0;
        for name in [
            "chemdraw26_benzene.cdx",
            "chemdraw26_charge_stereo.cdx",
            "chemdraw26_abbreviations.cdx",
            "chemdraw25_reaction.cdx",
        ] {
            let mol = fixture(name);
            assert!(mol.look.is_some(), "{name}");
            let was = [&on, &off].map(|s| picture_text(&mol, s, &mut view));
            for (what, edit) in edits(&mol) {
                let mut edited = mol.clone();
                edit(&mut edited);
                if picture_text(&edited, &off, &mut view) == was[1] {
                    continue;
                }
                checked += 1;
                if picture_text(&edited, &on, &mut view) == was[0] {
                    ignored.push(format!("{name}: {what}"));
                }
            }
            // The side a double bond's second line is on by itself is one of the three.
            for bond in mol.bonds.iter().filter(|b| b.order == BondOrder::Double) {
                let sides = [DoublePosition::Left, DoublePosition::Center, DoublePosition::Right].map(|side| {
                    let mut edited = mol.clone();
                    edited.bond_by_id_mut(bond.id).unwrap().double_position = side;
                    picture_text(&edited, &on, &mut view)
                });
                if sides[0] == sides[1] || sides[1] == sides[2] || sides[0] == sides[2] {
                    ignored.push(format!("{name}: side of bond {}", bond.id));
                }
            }
            type Size = fn(&mut StyleConfig) -> &mut f32;
            let sizes: [(&str, Size); 7] = [
                ("label_size", |s| &mut s.label_size),
                ("bond_width", |s| &mut s.bond_width),
                ("double_bond_offset", |s| &mut s.double_bond_offset),
                ("wedge_width", |s| &mut s.wedge_width),
                ("bold_width", |s| &mut s.bold_width),
                ("dash_len", |s| &mut s.dash_len),
                ("label_trim_pad", |s| &mut s.label_trim_pad),
            ];
            for (what, size) in sizes {
                let changed = [&on, &off].map(|s| {
                    let mut s = s.clone();
                    *size(&mut s) *= 2.0;
                    picture_text(&mol, &s, &mut view)
                });
                if changed[1] != was[1] && changed[0] == was[0] {
                    ignored.push(format!("{name}: {what}"));
                }
            }
        }
        assert!(checked > 500, "{checked}");
        assert!(ignored.is_empty(), "{} of {checked} edits do not show:\n{}", ignored.len(), ignored.join("\n"));
    });
}

/// A label set in another style and back is the document's own again, as is one of a save from
/// before the hydrogens and the bracket's shape were kept.
#[test]
fn a_label_put_back_in_its_style_is_as_it_was() {
    let mol = fixture("chemdraw26_charge_stereo.cdx");
    let first = drawn(&mol).unwrap();
    let mut other = mol.clone();
    other.atoms.iter_mut().for_each(|a| a.label_style.bold ^= true);
    assert_ne!(drawn(&other).unwrap().labels, first.labels);
    other.atoms.iter_mut().for_each(|a| a.label_style.bold ^= true);
    assert_eq!(drawn(&other).unwrap().labels, first.labels);

    let mut saved = serde_json::to_value(&mol).unwrap();
    saved["look"].as_object_mut().unwrap().remove("bond_length").unwrap();
    for node in saved["look"]["atoms"].as_object_mut().unwrap().values_mut() {
        node.as_object_mut().unwrap().remove("hydrogens").unwrap();
    }
    let old: Molecule = serde_json::from_value(saved).unwrap();
    assert_eq!(drawn(&old).unwrap().labels, first.labels);
    assert_eq!(old.bond_length(), 1.5);
}

/// Whether `picture` draws `mol` where its atoms are now: every bond along the way between its
/// atoms, every label by its atom.
fn assert_follows(mol: &Molecule, picture: &Picture, what: &str) {
    let index = crate::molecule::lookup::MolIndex::new(mol);
    use crate::molecule::lookup::AtomLookup;
    let place = |id: u32| index.atom_by_id(id).unwrap().pos.map(|v| f64::from(v) * PER_UNIT);
    for b in mol.bonds.iter().filter(|b| picture.bonds.contains_key(&b.id)) {
        let (p, q) = (place(b.begin), place(b.end));
        let d = [q[0] - p[0], q[1] - p[1]];
        for c in picture.bonds[&b.id].iter().flatten() {
            let t = (((c[0] - p[0]) * d[0] + (c[1] - p[1]) * d[1]) / (d[0] * d[0] + d[1] * d[1])).clamp(0.0, 1.0);
            let off = (c[0] - p[0] - t * d[0]).hypot(c[1] - p[1] - t * d[1]);
            // A steep corner reaches out: half a bond length is far more than any.
            assert!(off < 0.75 * PER_UNIT, "{what}: bond {} is drawn {off} away", b.id);
        }
    }
    for (id, runs) in &picture.labels {
        let p = place(*id);
        let letters = runs.iter().flat_map(|r| r.chars.iter().map(move |(_, x)| [r.at[0] + x, r.at[1]]));
        let near = letters.map(|at| (at[0] - p[0]).hypot(at[1] - p[1])).fold(f64::INFINITY, f64::min);
        assert!(near < 2.0 * PER_UNIT, "{what}: the label of {id} is {near} away");
    }
}

/// The structure commands move what is drawn: clean-up, moving, turning (3D too), mirroring,
/// deleting.
#[test]
fn the_structure_commands_show_in_the_look() {
    use crate::ChemStructEditor;
    use crate::widget::interact;
    type Command = fn(&mut ChemStructEditor);
    let command: [(&str, Command); 6] = [
        ("moved", |e| interact::move_selection(e, [0.7, -0.4])),
        ("turned", |e| assert!(e.rotate_selection_by(40.0))),
        ("turned in 3D", |e| {
            assert!(e.rotate_selection_3d([[1.0, 0.0, 0.0], [0.0, 0.8, -0.6], [0.0, 0.6, 0.8]]));
        }),
        ("mirrored", |e| {
            // About its bond to an atom left out.
            let ends = |a: &u32| e.molecule.bonds.iter().filter(|b| b.begin == *a || b.end == *a).count() == 1;
            let end = e.selected_atoms.iter().copied().filter(ends).min().unwrap();
            e.selected_atoms.remove(&end);
            assert!(e.flip_selection());
        }),
        ("deleted", |e| assert!(e.delete_selection())),
        ("cleaned up", |e| {
            let selected = e.selected_atoms.clone();
            for a in e.molecule.atoms.iter_mut().filter(|a| a.id % 2 == 0 && selected.contains(&a.id)) {
                a.pos[0] += 0.4;
            }
            e.toggle_cleanup();
            while e.poll_cleanup() {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        }),
    ];
    for name in ["chemdraw26_charge_stereo.cdx", "chemdraw26_abbreviations.cdx"] {
        let mol = fixture(name);
        let was = drawn(&mol).unwrap();
        assert_follows(&mol, &was, name);
        let structure = mol.structures().into_iter().max_by_key(|s| s.len()).unwrap();
        for (what, run) in command {
            let mut e = ChemStructEditor { molecule: mol.clone(), ..Default::default() };
            e.selected_atoms = structure.iter().copied().collect();
            run(&mut e);
            assert_ne!(e.molecule, mol, "{name}: {what}");
            let now = drawn(&e.molecule).unwrap();
            assert_ne!(now.bonds, was.bonds, "{name}: {what}");
            assert_follows(&e.molecule, &now, &format!("{name}: {what}"));
            for b in mol.bonds.iter().filter(|b| !structure.contains(&b.begin)) {
                assert_eq!(now.bonds.get(&b.id), was.bonds.get(&b.id), "{name}: {what}, bond {}", b.id);
            }
        }
    }
}

/// A clean-up gives a ChemDraw document's structures its own bond length, not the editor's.
#[test]
fn a_clean_up_keeps_the_documents_bond_length() {
    let mut saved = serde_json::to_value(fixture("chemdraw26_benzene.cdx")).unwrap();
    saved["look"]["bond_length"] = 17.0.into();
    let mut mol: Molecule = serde_json::from_value(saved).unwrap();
    crate::molecule::cleanup::cleanup_2d(&mut mol);
    for b in &mol.bonds {
        let [p, q] = [b.begin, b.end].map(|id| mol.atom_by_id(id).unwrap().pos);
        let length = (p[0] - q[0]).hypot(p[1] - q[1]);
        assert!((length - 17.0 / 9.6).abs() < 0.03, "{length}");
    }
}

/// A round bracket is drawn as its document has it until its shape is changed.
#[test]
fn a_bracket_of_another_shape_is_not_the_documents() {
    use crate::molecule::{BracketShape, PageObject};
    let xml = r#"<?xml version="1.0"?><CDXML CreationProgram="ChemDraw 21.0.0.28" BondLength="30"><page id="20"><fragment id="1"><n id="9" p="296.49 349.53"/><n id="10" p="322.47 334.53"/><n id="11" p="348.45 349.53"/><n id="12" p="374.43 334.53"/><b id="20" B="9" E="10"/><b id="21" B="10" E="11"/><b id="25" B="11" E="12"/><graphic id="28" BoundingBox="308.96 364.53 308.96 334.53" GraphicType="Bracket" BracketType="Round"/><graphic id="32" BoundingBox="360.97 334.53 360.97 364.53" GraphicType="Bracket" BracketType="Round" BracketUsage="SRU"/></fragment><bracketedgroup id="57" BracketedObjectIDs="10 11" BracketUsage="SRU" SRULabel="n"><bracketattachment id="58" GraphicID="32"><crossingbond id="59" BondID="25" InnerAtomID="11"/></bracketattachment><bracketattachment id="60" GraphicID="28"><crossingbond id="61" BondID="20" InnerAtomID="10"/></bracketattachment></bracketedgroup></page></CDXML>"#;
    let mut mol = crate::molecule::cdx::read_cdxml(xml).unwrap().molecule;
    let theirs = |mol: &Molecule| marks(mol, &mol.objects[0], &StyleConfig::default()).is_some();
    assert!(theirs(&mol));
    let PageObject::Bracket(b) = &mut mol.objects[0] else { panic!("a bracket") };
    assert_eq!(b.shape, BracketShape::Round);
    b.shape = BracketShape::Curly;
    assert!(!theirs(&mol));
}

/// Saved over its document, a drawing keeps where its labels stand and which bonds are on top,
/// edited labels too.
#[test]
fn a_saved_document_is_drawn_as_before() {
    use crate::molecule::cdx::merge_into_cdx;
    for name in ["chemdraw26_charge_stereo.cdx", "chemdraw26_abbreviations.cdx", "chemdraw25_reaction.cdx"] {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name);
        let original = std::fs::read(path).unwrap();
        let mut mol = read_cdx(&original).unwrap().molecule;
        for bold in [false, true] {
            if bold {
                mol.atoms.iter_mut().for_each(|a| a.label_style.bold ^= true);
            }
            let again = read_cdx(&merge_into_cdx(&original, &mol)).unwrap().molecule;
            // What is drawn, wherever in the lists it is now.
            let shown = |mol: &Molecule| {
                let picture = drawn(mol).unwrap();
                let round = |p: P| p.map(|v| v.round() as i64);
                let mut labels: Vec<_> = (picture.labels.values().flatten())
                    .map(|r| (round(r.at), r.font, r.size as i64, r.chars.iter().map(|c| c.0).collect::<String>()))
                    .collect();
                labels.sort_by(|a, b| (a.0, &a.3).cmp(&(b.0, &b.3)));
                let heights = |m: &Molecule| {
                    let look = m.look.clone().unwrap();
                    let mut z: Vec<_> = look.bonds.values().map(|b| (b.z, b.auto_side, b.crossing.len())).collect();
                    z.sort();
                    z
                };
                (labels, heights(mol))
            };
            assert_eq!(shown(&again), shown(&mol), "{name}, bold {bold}");
        }
    }
}

/// What is inked of the arrow in points from its tail (100, 100), as the look's SVG or, without
/// the look, the editor's own has it: the pieces across the line x, as (top, bottom).
fn arrow_cut(arrow: &str, x: f64, look: bool) -> Vec<(f64, f64)> {
    let xml = format!(
        r#"<CDXML LineWidth="1" BoldWidth="4" HashSpacing="2.5" CreationProgram="ChemDraw 26.0.0.6599"><page id="1"><arrow id="5" FillType="None" ArrowheadType="Solid" {arrow} Head3D="200 100 0" Tail3D="100 100 0"/></page></CDXML>"#
    );
    let mol = crate::molecule::cdx::read_cdxml(&xml).unwrap().molecule;
    assert_eq!(mol.objects.len(), 1, "the editor's own arrow");
    let style = StyleConfig { chemdraw_look: look, ..StyleConfig::default() };
    let svg = crate::molecule::svg::molecule_to_svg_with(&mol, &style, &Default::default()).unwrap();
    let px = 50.0 / 9.6;
    let mut out = Vec::new();
    for tag in svg.split('<') {
        let get = |name: &str| tag.split(&format!(" {name}=\"")).nth(1).and_then(|s| s.split('"').next());
        let number = |name: &str| get(name).unwrap().parse::<f64>().unwrap() / px;
        let points: Vec<P> = if tag.starts_with("polygon ") {
            let n: Vec<f64> =
                get("points").unwrap().split([' ', ',']).map(|v| v.parse::<f64>().unwrap() / px).collect();
            n.chunks(2).map(|p| [p[0], p[1]]).collect()
        } else if tag.starts_with("line ") {
            let (a, b, half) =
                ([number("x1"), number("y1")], [number("x2"), number("y2")], number("stroke-width") / 2.0);
            let l = (b[0] - a[0]).hypot(b[1] - a[1]);
            let n = [(b[1] - a[1]) / l * half, (a[0] - b[0]) / l * half];
            vec![
                [a[0] + n[0], a[1] + n[1]],
                [b[0] + n[0], b[1] + n[1]],
                [b[0] - n[0], b[1] - n[1]],
                [a[0] - n[0], a[1] - n[1]],
            ]
        } else {
            continue;
        };
        let cross = (0..points.len()).filter_map(|i| {
            let (a, b) = (points[i], points[(i + 1) % points.len()]);
            ((a[0] > x) != (b[0] > x)).then(|| a[1] + (b[1] - a[1]) * (x - a[0]) / (b[0] - a[0]))
        });
        let r = cross.fold((f64::MAX, f64::MIN), |r, y| (r.0.min(y), r.1.max(y)));
        if r.0 < r.1 {
            out.push(r);
        }
    }
    out
}

/// An arrow the editor has as its own is dashed and bold as ChemDraw draws it: as long on as
/// off, and bold as its document says.
#[test]
fn a_reaction_arrow_is_dashed_and_bold() {
    let full = r#"ArrowheadHead="Full" HeadSize="1000" ArrowheadCenterSize="875" ArrowheadWidth="250""#;
    for look in [true, false] {
        let on = |line: &str| {
            let arrow = format!("{full} {line}");
            (0..320).filter(|k| !arrow_cut(&arrow, 102.013 + f64::from(*k) * 0.25, look).is_empty()).count()
        };
        assert_eq!(on(""), 320, "look {look}");
        let dashed = on(r#"LineType="Dashed""#);
        assert!((130..=200).contains(&dashed), "look {look}: about half, not {dashed} of 320");
        let wide = |line: &str| {
            let cut = arrow_cut(&format!("{full} {line}"), 150.013, look);
            cut.iter().map(|(a, b)| b - a).fold(0.0, f64::max)
        };
        let bold = wide(r#"LineType="Bold""#);
        // In the document's widths, and without the look in the editor's own.
        let want = if look { (1.0, 4.0) } else { (0.6, 2.0) };
        assert!((wide("") - want.0).abs() < 0.01 && (bold - want.1).abs() < 0.01, "look {look}: {bold}");
        let mean = |arrow: &str| arrow_cut(&format!("{full} {arrow}"), 150.013, look).len();
        assert_eq!((mean(""), mean(r#"LineType="Bold""#)), (1, 1));
    }
}

#[test]
fn both_lines_of_an_equilibrium_arrow_are_dashed_and_bold() {
    let half = r#"ArrowheadHead="HalfLeft" ArrowheadTail="HalfLeft" ArrowShaftSpacing="300" HeadSize="1000" ArrowheadCenterSize="875" ArrowheadWidth="250""#;
    for look in [true, false] {
        assert_eq!(arrow_cut(half, 150.013, look).len(), 2, "look {look}");
        let gaps = (0..160).filter(|k| {
            arrow_cut(&format!(r#"{half} LineType="Dashed""#), 120.013 + f64::from(*k) * 0.25, look).len() < 2
        });
        assert!(gaps.count() > 50, "look {look}");
    }
}

/// An arrow that says nothing of its head has ChemDraw's: 10 line widths long.
#[test]
fn a_head_without_a_size_is_chemdraws_own() {
    let said = r#"ArrowheadHead="Full" HeadSize="1000" ArrowheadCenterSize="875" ArrowheadWidth="250""#;
    for x in [190.5, 191.013, 193.0, 197.0] {
        let (a, b) = (arrow_cut(said, x, true), arrow_cut(r#"ArrowheadHead="Full""#, x, true));
        assert_eq!(a, b, "at {x}");
        assert!(a.iter().any(|(top, bottom)| bottom - top > 0.4), "{a:?}");
    }
}
