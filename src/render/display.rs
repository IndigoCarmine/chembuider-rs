//! The picture as a list of drawing items that no backend owns: what is drawn, in what order,
//! in what colour, what the labels cut away and what casts which shadow, all decided here once
//! from the shared scene ([`MoleculeScene`]). A backend only realizes the items:
//!
//! | | cuts | shadows |
//! |---|---|---|
//! | SVG (`svg`) | a mask | a blur filter |
//! | EMF | holes in the polygons | one blurred bitmap |
//! | canvas | white rects | one blurred texture |
//!
//! The items borrow the scene's points and laid-out text, so building the list copies no
//! geometry and lays out nothing.

use crate::widget::rich_text::RichGalley;
use crate::widget::scene::{MoleculeScene, SceneShape};
use egui::{Pos2, Rect, Vec2};
use std::collections::HashMap;

/// Opaque black: the colour of what has none of its own (bonds by default, page objects).
pub const BLACK: [u8; 4] = [0, 0, 0, 255];

/// How a [`DisplayList`] is built.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RenderOpts {
    /// Whether the structures' drop shadows are drawn ([`DisplayList::shadows`]).
    pub shadows: bool,
}

impl Default for RenderOpts {
    /// As the exported pictures are drawn: with the shadows.
    fn default() -> Self {
        Self { shadows: true }
    }
}

/// Where an item is in the drawing order, back to front. Every shadow
/// ([`DisplayList::shadows`]) is drawn under the first layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Layer {
    /// A shape on the page that is not edited (a rectangle, an oval, …), behind the structures.
    Shape,
    /// A ring's coloured interior.
    RingFill,
    /// The label of an atom the bonds are drawn over
    /// ([`SceneLabel::under_bonds`](crate::widget::scene::SceneLabel::under_bonds)).
    LowLabel,
    /// A bond's lines and wedges.
    Bond,
    /// An atom's label.
    Label,
    /// A shape as [`Shape`](Self::Shape), over the structures.
    ShapeOver,
    /// A page object (arrow, text, bracket, curly arrow, table), over the structures: each
    /// object's lines, then its filled shapes, then its text.
    Object,
}

impl Layer {
    /// Whether the label cuts ([`DisplayList::cuts`]) take this layer's items away, in the
    /// items themselves and in the shadows they cast: the bonds and the labels drawn under them.
    /// A ring's fill is not cut: it shows behind the labels on it, as in ChemDraw.
    pub fn is_cut(self) -> bool {
        matches!(self, Layer::LowLabel | Layer::Bond)
    }

    /// Whether this layer is part of the structures under the labels: the ring fills and what
    /// [`is_cut`](Self::is_cut).
    pub fn is_structure(self) -> bool {
        self == Layer::RingFill || self.is_cut()
    }
}

/// What in the document an item draws, for a backend that marks it (the canvas tints a hovered
/// or selected bond, atom or object).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tag {
    /// Nothing that can be picked (a ring fill, a shape).
    None,
    /// The bond of this id.
    Bond(u32),
    /// The atom of this id (its label).
    Atom(u32),
    /// The page object of this id.
    Object(u32),
}

/// How a line ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cap {
    /// Square, at the end point. The round ends a wide bond has at its atoms are polygons of
    /// their own.
    Butt,
}

/// What an item draws, in target pixels. Colours are straight (not premultiplied) RGBA.
pub enum Prim<'a> {
    /// A filled polygon, without an outline.
    Polygon { points: &'a [Pos2], rgba: [u8; 4] },
    /// A stroked straight line.
    Line { a: Pos2, b: Pos2, width: f32, cap: Cap, rgba: [u8; 4] },
    /// A filled polygon seen through a texture: its colour's alpha times the texture's, the
    /// texture laid as `grain` says (a hand-drawn bond look's paper grain, or one stamp).
    Textured { points: &'a [Pos2], rgba: [u8; 4], grain: super::texture::Grain },
    /// Laid-out text with its top-left corner at `origin`. Its colours are its spans' own (in the
    /// galley); how its glyphs are drawn (font atlas, SVG text, outlines) is up to the backend.
    Glyphs { galley: &'a RichGalley, origin: Pos2 },
}

/// One thing to draw.
pub struct Item<'a> {
    pub z: Layer,
    pub tag: Tag,
    pub prim: Prim<'a>,
}

/// The drop shadow one structure casts: the alpha of what casts it ([`items`](Self::items)),
/// blurred, moved and filled with its colour, as one shape (where two of its items overlap, the
/// shadow is no darker).
#[derive(Debug, Clone, PartialEq)]
pub struct Shadow {
    /// How far it is moved, in pixels.
    pub offset: Vec2,
    /// Its blur radius in pixels: twice the Gaussian's standard deviation.
    pub blur: f32,
    /// Straight RGBA.
    pub rgba: [u8; 4],
    /// The items that cast it (indices into [`DisplayList::items`]): its ring fills, bonds,
    /// then labels in the molecule's order of their atoms.
    pub items: Vec<usize>,
}

/// Everything a picture of the structures and the page objects draws: [`shadows`](Self::shadows)
/// first, then [`items`](Self::items) in order (sorted by their [`Layer`]); the items of a layer
/// that [`is_cut`](Layer::is_cut) have every rect of [`cuts`](Self::cuts) taken out of them.
pub struct DisplayList<'a> {
    /// The shapes behind, the ring fills (in the molecule's order), the bonds (each its lines, then its wedges and
    /// round ends), the labels (by atom id), the shapes over them and the page objects (in the molecule's order).
    pub items: Vec<Item<'a>>,
    /// What the labels cut away under them: what the letters cover (not the line box) grown by
    /// the label background's padding. One per label item, in their order; none for a label
    /// whose bonds stop at its letters by themselves.
    pub cuts: Vec<Rect>,
    /// The structures' drop shadows, in the order of the structures; none without
    /// [`RenderOpts::shadows`].
    pub shadows: Vec<Shadow>,
}

impl<'a> DisplayList<'a> {
    /// The items of `scene` in drawing order. The colours are settled here: a bond without a
    /// colour of its own and every page object's lines and shapes are [`BLACK`].
    pub fn from_scene(scene: &'a MoleculeScene, opts: &RenderOpts) -> Self {
        let mut items = Vec::new();
        let shape_item = |z: Layer, shape: &'a SceneShape| Item {
            z,
            tag: Tag::None,
            prim: match shape {
                SceneShape::Polygon(poly) => Prim::Polygon { points: &poly.points, rgba: poly.rgba },
                SceneShape::Text(text) => Prim::Glyphs { galley: &text.galley, origin: text.rect.min },
            },
        };
        items.extend(scene.shapes_behind.iter().map(|s| shape_item(Layer::Shape, s)));

        let ring_fills: Vec<usize> = scene
            .ring_fills
            .iter()
            .map(|poly| {
                items.push(Item {
                    z: Layer::RingFill,
                    tag: Tag::None,
                    prim: Prim::Polygon { points: &poly.points, rgba: poly.rgba },
                });
                items.len() - 1
            })
            .collect();

        // The labels come out of a map: in atom order, so that every picture of the same
        // structure is drawn the same way.
        let mut labels: Vec<_> = scene.labels.iter().collect();
        labels.sort_unstable_by_key(|(atom, _)| **atom);
        let (low, labels): (Vec<_>, Vec<_>) = labels.into_iter().partition(|(_, l)| l.under_bonds);
        let mut label_items = HashMap::with_capacity(scene.labels.len());
        let label_item = |z: Layer, atom: u32, label: &'a crate::widget::scene::SceneLabel| Item {
            z,
            tag: Tag::Atom(atom),
            prim: Prim::Glyphs { galley: &label.galley, origin: label.rect.min },
        };
        for (&atom, label) in low {
            label_items.insert(atom, items.len());
            items.push(label_item(Layer::LowLabel, atom, label));
        }

        // The items of each bond, as a range.
        let bonds: Vec<std::ops::Range<usize>> = scene
            .bonds
            .iter()
            .map(|bond| {
                let start = items.len();
                let tag = Tag::Bond(bond.bond_id);
                let rgba = bond.color.unwrap_or(BLACK);
                let push_washes = |items: &mut Vec<Item<'a>>, washes: &'a [crate::widget::scene::Wash]| {
                    for wash in washes {
                        let [r, g, b, a] = wash.rgba.unwrap_or(rgba);
                        let alpha = (u32::from(a) * u32::from(wash.opacity) + 127) / 255;
                        let rgba = [r, g, b, alpha as u8];
                        let prim = match wash.grain {
                            Some(grain) => Prim::Textured { points: &wash.points, rgba, grain },
                            None => Prim::Polygon { points: &wash.points, rgba },
                        };
                        items.push(Item { z: Layer::Bond, tag, prim });
                    }
                };
                push_washes(&mut items, &bond.under);
                push_strokes_and_fills(&mut items, Layer::Bond, tag, rgba, &bond.strokes, &bond.fills);
                push_washes(&mut items, &bond.washes);
                start..items.len()
            })
            .collect();

        let mut cuts = Vec::with_capacity(labels.len());
        for (&atom, label) in labels {
            label_items.insert(atom, items.len());
            items.push(label_item(Layer::Label, atom, label));
            // A label whose bonds stop at its letters already has an empty mask.
            if label.mask.is_positive() {
                cuts.push(label.mask.expand(scene.label_bg_pad));
            }
        }

        items.extend(scene.shapes_over.iter().map(|s| shape_item(Layer::ShapeOver, s)));
        for obj in &scene.objects {
            let tag = Tag::Object(obj.object_id);
            push_strokes_and_fills(&mut items, Layer::Object, tag, BLACK, &obj.strokes, &obj.fills);
            for line in &obj.texts {
                items.push(Item {
                    z: Layer::Object,
                    tag,
                    prim: Prim::Glyphs { galley: &line.galley, origin: line.rect.min },
                });
            }
        }

        let shadows = if opts.shadows {
            scene
                .shadows
                .iter()
                .map(|s| {
                    let fills = s.ring_fills.iter().filter_map(|&i| ring_fills.get(i));
                    let bonds = s.bonds.iter().filter_map(|&i| bonds.get(i));
                    let labels = s.labels.iter().filter_map(|a| label_items.get(a));
                    Shadow {
                        offset: s.offset,
                        blur: s.blur,
                        rgba: s.rgba,
                        items: fills.copied().chain(bonds.flat_map(Clone::clone)).chain(labels.copied()).collect(),
                    }
                })
                .collect()
        } else {
            Vec::new()
        };

        DisplayList { items, cuts, shadows }
    }

    /// The items that cast `shadow`, in its order.
    pub fn casting<'s>(&'s self, shadow: &'s Shadow) -> impl Iterator<Item = &'s Item<'a>> {
        shadow.items.iter().map(|&i| &self.items[i])
    }
}

/// Push `strokes` as butt-ended lines, then `fills` as polygons, all in `rgba`.
fn push_strokes_and_fills<'a>(
    items: &mut Vec<Item<'a>>,
    z: Layer,
    tag: Tag,
    rgba: [u8; 4],
    strokes: &[crate::widget::scene::SceneStroke],
    fills: &'a [Vec<Pos2>],
) {
    for st in strokes {
        items.push(Item { z, tag, prim: Prim::Line { a: st.a, b: st.b, width: st.width, cap: Cap::Butt, rgba } });
    }
    for fill in fills {
        items.push(Item { z, tag, prim: Prim::Polygon { points: fill, rgba } });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::StyleConfig;
    use crate::molecule::svg::layout_scene;
    use crate::molecule::{ArrowKind, BondOrder, BondStereo, Molecule, Shadow as MolShadow};

    /// Two structures and two page objects: a filled triangle with a wedge out to a labelled O
    /// and a red bond out to a labelled N, beside a lone labelled Cl; an arrow and a text.
    fn sample() -> (Molecule, Vec<u32>, u32) {
        let mut m = Molecule::default();
        let c1 = m.add_atom("C".to_string(), [0.0, 0.0], 0);
        let c2 = m.add_atom("C".to_string(), [1.5, 0.0], 0);
        let c3 = m.add_atom("C".to_string(), [0.75, 1.3], 0);
        let o = m.add_atom("O".to_string(), [-1.0, -0.8], 0);
        let n = m.add_atom("N".to_string(), [2.6, 0.9], 0);
        m.add_bond(c1, c2, BondOrder::Double);
        m.add_bond(c2, c3, BondOrder::Single);
        m.add_bond(c3, c1, BondOrder::Single);
        let w = m.add_bond(c1, o, BondOrder::Single);
        m.bond_by_id_mut(w).unwrap().stereo = BondStereo::WedgeUp;
        let red = m.add_bond(c2, n, BondOrder::Single);
        m.bond_by_id_mut(red).unwrap().color = Some([255, 0, 0, 255]);
        m.set_ring_fill(vec![c1, c2, c3], [0, 200, 0, 128]);
        let cl = m.add_atom("Cl".to_string(), [6.0, 0.0], 0);
        m.add_arrow([0.0, 4.0], [4.5, 4.0], ArrowKind::Reaction);
        m.add_text([0.5, 3.5], "THF");
        (m, vec![c1, c2, c3, o, n], cl)
    }

    fn shadow(rgba: [u8; 4]) -> MolShadow {
        MolShadow { color: rgba, offset: [0.2, 0.1], blur: 0.1 }
    }

    #[test]
    fn items_come_in_layer_order_one_per_primitive() {
        let (mol, ..) = sample();
        let (scene, _) = layout_scene(&mol, &StyleConfig::default()).unwrap();
        let list = DisplayList::from_scene(&scene, &RenderOpts::default());
        assert!(list.items.is_sorted_by_key(|i| i.z));
        let count = |z: Layer| list.items.iter().filter(|i| i.z == z).count();
        assert_eq!(count(Layer::RingFill), scene.ring_fills.len());
        assert_eq!(count(Layer::RingFill), 1);
        let bond_prims: usize =
            scene.bonds.iter().map(|b| b.strokes.len() + b.fills.len() + b.washes.len() + b.under.len()).sum();
        assert_eq!(count(Layer::Bond), bond_prims);
        assert_eq!(count(Layer::Label), scene.labels.len());
        assert_eq!(count(Layer::Label), 3, "the O, N and Cl");
        let object_prims: usize = scene.objects.iter().map(|o| o.strokes.len() + o.fills.len() + o.texts.len()).sum();
        assert_eq!(count(Layer::Object), object_prims);
        // Each object's lines, then its shapes, then its text.
        let arrow = scene.objects[0].object_id;
        let kinds: Vec<u8> = list
            .items
            .iter()
            .filter(|i| i.tag == Tag::Object(arrow))
            .map(|i| match i.prim {
                Prim::Line { .. } => 0,
                Prim::Polygon { .. } | Prim::Textured { .. } => 1,
                Prim::Glyphs { .. } => 2,
            })
            .collect();
        assert!(kinds.contains(&0) && kinds.contains(&1) && kinds.is_sorted(), "{kinds:?}");
        assert!(!Layer::RingFill.is_cut() && Layer::Bond.is_cut() && Layer::LowLabel.is_cut());
        assert!(Layer::RingFill.is_structure() && Layer::Bond.is_structure());
        assert!(!Layer::Label.is_structure() && !Layer::Shape.is_structure());
        assert!(!Layer::Label.is_cut() && !Layer::Object.is_cut());
    }

    #[test]
    fn labels_are_in_atom_order_and_cut_their_ink_grown_by_the_pad() {
        let (mol, ..) = sample();
        let (scene, _) = layout_scene(&mol, &StyleConfig::default()).unwrap();
        assert!(scene.label_bg_pad > 0.0);
        let list = DisplayList::from_scene(&scene, &RenderOpts::default());
        let labels: Vec<&Item> = list.items.iter().filter(|i| i.z == Layer::Label).collect();
        let mut atoms: Vec<u32> = scene.labels.keys().copied().collect();
        atoms.sort_unstable();
        assert_eq!(
            labels.iter().map(|i| i.tag).collect::<Vec<_>>(),
            atoms.iter().map(|&a| Tag::Atom(a)).collect::<Vec<_>>()
        );
        assert_eq!(list.cuts.len(), labels.len());
        for (item, cut) in labels.iter().zip(&list.cuts) {
            let Tag::Atom(atom) = item.tag else { unreachable!() };
            let label = &scene.labels[&atom];
            assert_eq!(*cut, label.mask.expand(scene.label_bg_pad));
            assert!(label.rect.contains_rect(label.mask) && *cut != label.rect.expand(scene.label_bg_pad));
            let Prim::Glyphs { galley, origin } = item.prim else { panic!("a label is text") };
            assert!(std::ptr::eq(galley, &label.galley), "the scene's own layout");
            assert_eq!(origin, label.rect.min);
        }
        // No labels, nothing cut.
        let mut bare = Molecule::default();
        let a = bare.add_atom("C".to_string(), [0.0, 0.0], 0);
        let b = bare.add_atom("C".to_string(), [1.5, 0.0], 0);
        bare.add_bond(a, b, BondOrder::Single);
        let (scene, _) = layout_scene(&bare, &StyleConfig::default()).unwrap();
        assert!(DisplayList::from_scene(&scene, &RenderOpts::default()).cuts.is_empty());
    }

    #[test]
    fn items_are_tagged_with_what_they_draw_in_its_colour() {
        let (mol, ..) = sample();
        let (scene, _) = layout_scene(&mol, &StyleConfig::default()).unwrap();
        let list = DisplayList::from_scene(&scene, &RenderOpts::default());
        let red = mol.bonds.iter().find(|b| b.color.is_some()).unwrap().id;
        for item in &list.items {
            match (item.z, item.tag, &item.prim) {
                (Layer::RingFill, Tag::None, Prim::Polygon { rgba, .. }) => {
                    assert_eq!(*rgba, [0, 200, 0, 128])
                }
                (Layer::Bond, Tag::Bond(id), Prim::Line { rgba, .. } | Prim::Polygon { rgba, .. }) => {
                    assert!(mol.bond_by_id(id).is_some());
                    let want = if id == red { [255, 0, 0, 255] } else { BLACK };
                    assert_eq!(*rgba, want, "bond {id}");
                }
                (Layer::Label, Tag::Atom(id), Prim::Glyphs { .. }) => {
                    assert!(mol.atom_by_id(id).is_some())
                }
                (Layer::Object, Tag::Object(id), prim) => {
                    assert!(mol.objects.iter().any(|o| o.id() == id));
                    if let Prim::Line { rgba, .. } | Prim::Polygon { rgba, .. } = prim {
                        assert_eq!(*rgba, BLACK);
                    }
                }
                (z, tag, _) => panic!("{z:?} {tag:?}"),
            }
        }
        // Every bond and object has its items, in the scene's order.
        let mut bonds: Vec<u32> = list
            .items
            .iter()
            .filter_map(|i| match i.tag {
                Tag::Bond(id) => Some(id),
                _ => None,
            })
            .collect();
        bonds.dedup();
        assert_eq!(bonds, scene.bonds.iter().map(|b| b.bond_id).collect::<Vec<_>>());
    }

    #[test]
    fn a_shadow_names_the_items_of_the_structure_casting_it() {
        let (mut mol, triangle, cl) = sample();
        for a in mol.atoms.iter_mut().filter(|a| triangle.contains(&a.id)) {
            a.shadow = Some(shadow([40, 50, 60, 128]));
        }
        let (scene, _) = layout_scene(&mol, &StyleConfig::default()).unwrap();
        let list = DisplayList::from_scene(&scene, &RenderOpts::default());
        assert_eq!(list.shadows.len(), 1);
        let s = &list.shadows[0];
        assert_eq!((s.offset, s.blur, s.rgba), (scene.shadows[0].offset, scene.shadows[0].blur, [40, 50, 60, 128]));
        // The ring fill, every item of every bond, and the O and N labels: not the Cl.
        let casting: Vec<&Item> = list.casting(s).collect();
        assert_eq!(casting.iter().filter(|i| i.z == Layer::RingFill).count(), 1);
        let bond_items = list.items.iter().filter(|i| i.z == Layer::Bond).count();
        assert_eq!(casting.iter().filter(|i| i.z == Layer::Bond).count(), bond_items);
        let labels: Vec<Tag> = casting.iter().filter(|i| i.z == Layer::Label).map(|i| i.tag).collect();
        assert_eq!(labels, [Tag::Atom(triangle[3]), Tag::Atom(triangle[4])]);
        assert!(casting.iter().all(|i| i.z != Layer::Object && i.tag != Tag::Atom(cl)));
        assert!(s.items.is_sorted(), "ring fills, bonds, labels: {:?}", s.items);

        // Shadowing the Cl instead: its label alone.
        let (mut mol, _, cl) = sample();
        mol.atom_by_id_mut(cl).unwrap().shadow = Some(shadow([1, 2, 3, 255]));
        let (scene, _) = layout_scene(&mol, &StyleConfig::default()).unwrap();
        let list = DisplayList::from_scene(&scene, &RenderOpts::default());
        let tags: Vec<Tag> = list.casting(&list.shadows[0]).map(|i| i.tag).collect();
        assert_eq!(tags, [Tag::Atom(cl)]);

        // Without shadows, the same items and no shadow.
        let plain = DisplayList::from_scene(&scene, &RenderOpts { shadows: false });
        assert!(plain.shadows.is_empty());
        assert_eq!(plain.items.len(), list.items.len());
        assert_eq!(plain.cuts, list.cuts);
    }
}
