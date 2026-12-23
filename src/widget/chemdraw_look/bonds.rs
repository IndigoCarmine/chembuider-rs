//! The outlines of a structure's bonds as ChemDraw draws them.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::f64::consts::{PI, TAU};

use super::clip::subtract;
use super::labels::Label;
use super::{LabelRun, P, PER_UNIT};
use crate::config::StyleConfig;
use crate::molecule::cdx_look::Look;
use crate::molecule::depict::{atom_label, folded_h, should_show_label};
use crate::molecule::lookup::MolIndex;
use crate::molecule::{BondOrder, BondStereo, DoublePosition, Molecule};

/// From a double bond's line to its second one, in line widths.
const DOUBLE_SPACING: f64 = 2.5;
/// A solid wedge's wide end, half its width, in bold widths.
const WEDGE_HALF: f64 = 0.75;
/// A hashed wedge's narrow end, half its width, in line widths (calibrated).
const HASHED_TIP: f64 = 0.358;
/// Lines that meet at more than this angle (degrees) and leave less than this much room across
/// (line widths; the second when either is bold) end square instead of mitred (calibrated).
const SQUARE_ANGLE: f64 = 60.5;
const SQUARE_ROOM: f64 = 4.25;
const SQUARE_ROOM_BOLD: f64 = 3.024;
/// How far the gap in a crossed bond runs past the ends of the double bond over it, in margins
/// (calibrated; the second when it is bold). A single bond's runs a whole margin.
const DOUBLE_END_GAP: f64 = 0.4;
const DOUBLE_END_GAP_BOLD: f64 = 0.694;
/// The side of a cell of the grid the crossings are looked up in.
const CELL: f64 = 300.0;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Kind {
    Plain,
    Dashed,
    Hashed,
    Bold,
    /// Wide at the bond's first atom.
    Wedge,
    HashedWedge,
    /// One this look leaves to the ordinary drawing.
    Other,
}

/// Where a double bond's second line goes.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Double {
    /// Not a double bond.
    No,
    /// Both lines beside the axis.
    Centred,
    /// +1.0 or -1.0: the side of the bond's normal.
    Beside(f64),
}

struct Node {
    id: u32,
    p: P,
    depth: Option<f64>,
    label: Option<Label>,
    /// The label's height in the stack.
    z: u16,
    /// (neighbour, bond), in the molecule's order.
    bonds: Vec<(usize, usize)>,
}

struct Edge {
    id: u32,
    /// Its atoms; a wedge's wide end first.
    ends: [usize; 2],
    kind: Kind,
    order: BondOrder,
    double: Double,
    width: f64,
    z: u16,
    /// How far from each end its line starts: what the label there takes.
    trim: [f64; 2],
    crossing: Vec<usize>,
}

pub(super) struct Drawing {
    nodes: Vec<Node>,
    edges: Vec<Edge>,
    bold: f64,
    /// Half the width of a wedge's wide end.
    wedge: f64,
    /// From a double bond's line to its second one, in line widths.
    double: f64,
    margin: f64,
    hash: f64,
    walk: RefCell<Walk>,
}

/// How much larger than its default each of the style's sizes is: the document says what a size
/// is, and the user's own style (its config) changes that in proportion.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Scale {
    label: f64,
    bold: f64,
    wedge: f64,
    double: f64,
    margin: f64,
    hash: f64,
}

impl Scale {
    pub fn of(style: &StyleConfig) -> Self {
        let usual = StyleConfig::default();
        let ratio = |f: fn(&StyleConfig) -> f32| f64::from(f(style).max(0.01) / f(&usual));
        Self {
            label: ratio(|s| s.label_size),
            bold: ratio(|s| s.bold_width),
            wedge: ratio(|s| s.wedge_width),
            double: ratio(|s| s.double_bond_offset),
            margin: ratio(|s| s.label_trim_pad),
            hash: ratio(|s| s.dash_len + s.dash_gap),
        }
    }
}

/// Scratch for the shortest-path searches: marks by atom, valid when stamped with this search.
#[derive(Default)]
struct Walk {
    seen: Vec<(u32, u32)>,
    stamp: u32,
    queue: VecDeque<usize>,
}

fn sub(a: P, b: P) -> P {
    [a[0] - b[0], a[1] - b[1]]
}

fn dist(a: P, b: P) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

fn unit(a: P, b: P) -> P {
    let d = dist(a, b);
    [(b[0] - a[0]) / d, (b[1] - a[1]) / d]
}

fn dot(a: P, b: P) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

/// The normal every "side" here is told by.
fn normal(u: P) -> P {
    [-u[1], u[0]]
}

/// `from`, `along` in direction `u` and `aside` along its normal.
fn at(from: P, u: P, along: f64, aside: f64) -> P {
    [from[0] + u[0] * along - u[1] * aside, from[1] + u[1] * along + u[0] * aside]
}

impl Drawing {
    pub fn new(mol: &Molecule, look: &Look, style: &StyleConfig) -> Option<Self> {
        let index = MolIndex::new(mol);
        let scale = Scale::of(style);
        let mut place = HashMap::with_capacity(mol.atoms.len());
        let mut nodes = Vec::with_capacity(mol.atoms.len());
        for a in &mol.atoms {
            if folded_h(&index, a.id) || place.contains_key(&a.id) {
                continue;
            }
            let label = match look.label_of(a, &index) {
                Some(None) => None,
                Some(Some(l)) => Some(Label::stored(l, a.label_style, scale.label)?),
                None if should_show_label(&index, a.id) => {
                    Some(Label::composed(&atom_label(&index, a), a, scale.label)?)
                }
                None => None,
            };
            place.insert(a.id, nodes.len());
            nodes.push(Node {
                id: a.id,
                p: a.pos.map(|v| f64::from(v) * PER_UNIT),
                depth: a.z.map(|z| f64::from(z) * PER_UNIT),
                label,
                z: look.atoms.get(&a.id).and_then(|n| n.z).unwrap_or(u16::MAX),
                bonds: Vec::new(),
            });
        }
        let style_width = f64::from(style.bond_width / crate::widget::SCALE_FACTOR) * PER_UNIT;
        let mut edges: Vec<Edge> = Vec::with_capacity(mol.bonds.len());
        let mut edge_of = HashMap::with_capacity(mol.bonds.len());
        for b in &mol.bonds {
            let (Some(&a), Some(&e)) = (place.get(&b.begin), place.get(&b.end)) else { continue };
            if a == e || dist(nodes[a].p, nodes[e].p) < 1e-3 {
                continue;
            }
            let plain = b.line_style.is_plain() && b.underlay.is_none() && b.order != BondOrder::Quadruple;
            let kind = match b.stereo {
                _ if !plain => Kind::Other,
                BondStereo::None => Kind::Plain,
                BondStereo::Dashed => Kind::Dashed,
                BondStereo::Hashed => Kind::Hashed,
                BondStereo::Bold => Kind::Bold,
                BondStereo::WedgeUp => Kind::Wedge,
                BondStereo::WedgeDown => Kind::HashedWedge,
                BondStereo::Wavy | BondStereo::HollowWedge | BondStereo::Dative => Kind::Other,
            };
            // The editor's wedges have their narrow end first.
            let ends = if matches!(kind, Kind::Wedge | Kind::HashedWedge) { [e, a] } else { [a, e] };
            let k = edges.len();
            nodes[ends[0]].bonds.push((ends[1], k));
            nodes[ends[1]].bonds.push((ends[0], k));
            edge_of.insert(b.id, k);
            edges.push(Edge {
                id: b.id,
                ends,
                kind,
                order: b.order.clone(),
                double: Double::No,
                width: b.width.map_or(style_width, |w| f64::from(w) * 20.0),
                // A bond the document does not have was drawn since: on top.
                z: look.bonds.get(&b.id).and_then(|l| l.z).unwrap_or(u16::MAX),
                trim: [0.0; 2],
                crossing: Vec::new(),
            });
        }
        let walk = RefCell::new(Walk { seen: vec![(0, 0); nodes.len()], ..Walk::default() });
        let mut d = Self {
            nodes,
            edges,
            bold: look.bold * 20.0 * scale.bold,
            wedge: look.bold * 20.0 * WEDGE_HALF * scale.wedge,
            double: DOUBLE_SPACING * scale.double,
            margin: look.margin * 20.0 * scale.margin,
            hash: look.hash * 20.0 * scale.hash,
            walk,
        };
        for b in &mol.bonds {
            let Some(&k) = edge_of.get(&b.id) else { continue };
            let known = look.bonds.get(&b.id);
            if b.order == BondOrder::Double {
                d.edges[k].double = match b.double_position {
                    DoublePosition::Center => Double::Centred,
                    DoublePosition::Right => Double::Beside(-1.0),
                    DoublePosition::Left => Double::Beside(1.0),
                    DoublePosition::Auto => {
                        d.automatic(k, if known.and_then(|l| l.auto_side) == Some(2) { 1.0 } else { -1.0 })
                    }
                };
            }
            d.edges[k].crossing =
                known.map_or(Vec::new(), |l| l.crossing.iter().filter_map(|c| edge_of.get(c).copied()).collect());
            for end in 0..2 {
                d.edges[k].trim[end] = d.label_trim(k, end);
            }
        }
        Some(d)
    }

    pub fn labels(&self) -> HashMap<u32, Vec<LabelRun>> {
        self.nodes.iter().filter_map(|n| Some((n.id, n.label.as_ref()?.runs(n.p)))).collect()
    }

    fn grid(&self) -> HashMap<(i64, i64), Vec<usize>> {
        let mut grid: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
        for k in 0..self.edges.len() {
            for cell in self.cells(k) {
                grid.entry(cell).or_default().push(k);
            }
        }
        grid
    }

    /// See [`Picture::under`](super::Picture::under): the labels with a higher bond of other
    /// atoms within a letter's reach of their atom.
    pub fn labels_under_bonds(&self) -> HashSet<u32> {
        let grid = self.grid();
        let covered = |n: &Node, reach: f64| {
            let cell = |v: f64| (v / CELL).floor() as i64;
            let near = (cell(n.p[0] - reach)..=cell(n.p[0] + reach))
                .flat_map(|x| (cell(n.p[1] - reach)..=cell(n.p[1] + reach)).map(move |y| (x, y)));
            near.filter_map(|c| grid.get(&c)).flatten().any(|&k| {
                let [a, b] = self.ends(k);
                let u = unit(a, b);
                let along = dot(sub(n.p, a), u).clamp(0.0, dist(a, b));
                let own = n.bonds.iter().any(|(_, c)| *c == k);
                !own && self.edges[k].z > n.z && dist(at(a, u, along, 0.0), n.p) < reach
            })
        };
        let labelled = self.nodes.iter().filter_map(|n| Some((n, n.label.as_ref()?.size() / 2.0)));
        labelled.filter(|(n, reach)| covered(n, *reach)).map(|(n, _)| n.id).collect()
    }

    /// The bonds from the bottom of the stack up: one may be drawn over another it does not
    /// cross (a white one hiding what is under it).
    pub fn order(&self) -> Vec<u32> {
        let mut order: Vec<&Edge> = self.edges.iter().collect();
        order.sort_by_key(|e| e.z);
        order.into_iter().map(|e| e.id).collect()
    }

    pub fn shapes(&self) -> HashMap<u32, Vec<Vec<P>>> {
        let grid = self.grid();
        let drawn = self.edges.iter().enumerate().filter(|(_, e)| e.kind != Kind::Other);
        drawn
            .map(|(k, e)| {
                let mut shapes = self.outline(k);
                for over in self.over(k, &grid) {
                    let gap = self.gap(over);
                    shapes = shapes.iter().flat_map(|s| subtract(s, &gap)).collect();
                }
                (e.id, shapes)
            })
            .collect()
    }

    fn ends(&self, k: usize) -> [P; 2] {
        self.edges[k].ends.map(|n| self.nodes[n].p)
    }

    fn label_trim(&self, k: usize, end: usize) -> f64 {
        let e = &self.edges[k];
        let Some(label) = &self.nodes[e.ends[end]].label else { return 0.0 };
        let p = self.ends(k);
        let half = if matches!(e.kind, Kind::Hashed | Kind::Bold) { self.bold } else { e.width } / 2.0;
        label.trim(unit(p[end], p[1 - end]), self.margin + half, self.margin)
    }

    // ─── Double bonds ────────────────────────────────────────────────────────

    /// The bonds between atoms `from` and `to` on the shortest way round `without`, if that is
    /// short enough to be a ring's.
    fn path(&self, from: usize, to: usize, without: usize) -> Option<u32> {
        const LONGEST: u32 = 18;
        let mut walk = self.walk.borrow_mut();
        let Walk { seen, stamp, queue } = &mut *walk;
        *stamp += 1;
        queue.clear();
        queue.push_back(from);
        seen[from] = (*stamp, 0);
        while let Some(v) = queue.pop_front() {
            let d = seen[v].1;
            if v == to {
                return Some(d);
            }
            if d > LONGEST {
                return None;
            }
            for &(o, _) in &self.nodes[v].bonds {
                if o != without && seen[o].0 != *stamp {
                    seen[o] = (*stamp, d + 1);
                    queue.push_back(o);
                }
            }
        }
        None
    }

    /// The place ChemDraw gives double bond `k`'s second line by itself: inside the smallest
    /// ring, else the side with more neighbours, else `last` (where it was).
    fn automatic(&self, k: usize, last: f64) -> Double {
        let [a, e] = self.edges[k].ends;
        let n = normal(sub(self.nodes[e].p, self.nodes[a].p));
        // By end and side (0: +, 1: -): the neighbours, and the shortest ring through one.
        let mut count = [[0usize; 2]; 2];
        let mut ring = [[None::<u32>; 2]; 2];
        for (i, (v, far)) in [(a, e), (e, a)].into_iter().enumerate() {
            for &(o, c) in &self.nodes[v].bonds {
                if c == k {
                    continue;
                }
                let side = usize::from(dot(sub(self.nodes[o].p, self.nodes[v].p), n) <= 0.0);
                count[i][side] += 1;
                if let Some(d) = self.path(o, far, v) {
                    ring[i][side] = Some(ring[i][side].map_or(d, |r| r.min(d)));
                }
            }
        }
        const SIGN: [f64; 2] = [1.0, -1.0];
        if ring.iter().flatten().any(Option::is_some) {
            let size = |side: usize| Some(ring[0][side]?.max(ring[1][side]?));
            match (size(0), size(1)) {
                (Some(p), Some(m)) if p != m => return Double::Beside(SIGN[usize::from(p > m)]),
                (Some(_), Some(_)) => return Double::Beside(self.richer_ring(k).unwrap_or(last)),
                (Some(_), None) => return Double::Beside(1.0),
                (None, Some(_)) => return Double::Beside(-1.0),
                (None, None) => {}
            }
        }
        let ends = count.map(|c| c[0] + c[1]);
        if ends.contains(&0) && ends[0].max(ends[1]) != 1 {
            return Double::Centred;
        }
        let (plus, minus) = (count[0][0] + count[1][0], count[0][1] + count[1][1]);
        Double::Beside(if plus == minus { last } else { SIGN[usize::from(plus < minus)] })
    }

    /// Between two rings of a size: the side of the one with more double bonds.
    fn richer_ring(&self, k: usize) -> Option<f64> {
        let [a, e] = self.edges[k].ends;
        let (pa, pe) = (self.nodes[a].p, self.nodes[e].p);
        let mut paths = vec![vec![a, e]];
        let mut rings: Vec<Vec<usize>> = Vec::new();
        for _ in 0..5 {
            let mut next = Vec::new();
            for p in &paths {
                for &(o, _) in &self.nodes[p[p.len() - 1]].bonds {
                    if o == a && p.len() > 2 {
                        rings.push(p.clone());
                    } else if !p.contains(&o) {
                        next.push([p.as_slice(), &[o]].concat());
                    }
                }
            }
            if !rings.is_empty() {
                break;
            }
            paths = next;
        }
        let mut most = [0usize; 2];
        for r in &rings {
            let sum = r.iter().fold([0.0, 0.0], |s, &i| [s[0] + self.nodes[i].p[0], s[1] + self.nodes[i].p[1]]);
            let centre = sum.map(|v| v / r.len() as f64);
            let side = usize::from(dot(sub(centre, pa), normal(sub(pe, pa))) <= 0.0);
            let doubles = (0..r.len())
                .flat_map(|i| {
                    let to = r[(i + 1) % r.len()];
                    self.nodes[r[i]].bonds.iter().filter(move |(o, _)| *o == to)
                })
                .filter(|(_, c)| self.edges[*c].order == BondOrder::Double)
                .count();
            most[side] = most[side].max(doubles);
        }
        (most[0] != most[1]).then(|| if most[0] > most[1] { 1.0 } else { -1.0 })
    }

    /// How much of its spacing a double bond shows, its structure turned in 3D: 1 when flat.
    fn tilt(&self, k: usize) -> f64 {
        let e = &self.edges[k];
        let p3 = |n: usize| [self.nodes[n].p[0], self.nodes[n].p[1], self.nodes[n].depth.unwrap_or(0.0)];
        let (a, b) = (p3(e.ends[0]), p3(e.ends[1]));
        let u: [f64; 3] = std::array::from_fn(|i| b[i] - a[i]);
        let flat = u[0].hypot(u[1]);
        if e.double == Double::Centred {
            return flat / flat.hypot(u[2]);
        }
        if e.ends.iter().all(|&n| self.nodes[n].depth.is_none()) {
            return 1.0;
        }
        let mut points = vec![a, b];
        let mut in_ring = false;
        for (v, far) in [(e.ends[0], e.ends[1]), (e.ends[1], e.ends[0])] {
            for &(o, c) in self.nodes[v].bonds.iter().filter(|(_, c)| *c != k) {
                debug_assert_ne!(c, k);
                points.push(p3(o));
                in_ring |= v == e.ends[0] && self.path(o, far, v).is_some();
            }
        }
        if !in_ring || points.len() < 3 {
            return 1.0;
        }
        let n = plane_normal(&points);
        let w = [n[1] * u[2] - n[2] * u[1], n[2] * u[0] - n[0] * u[2], n[0] * u[1] - n[1] * u[0]];
        let length = w.iter().map(|v| v * v).sum::<f64>().sqrt();
        if length < 1e-9 {
            return 1.0;
        }
        ((w[1] * u[0] - w[0] * u[1]) / (length * flat)).abs()
    }

    // ─── Outlines ────────────────────────────────────────────────────────────

    /// Half the width of bond `k` at its end `end`.
    fn half_width(&self, k: usize, end: usize) -> f64 {
        let e = &self.edges[k];
        match e.kind {
            Kind::Bold => self.bold / 2.0,
            Kind::Wedge if end == 0 => self.wedge,
            _ => e.width / 2.0,
        }
    }

    /// How fast that grows away from the end.
    fn slope(&self, k: usize, end: usize) -> f64 {
        if self.edges[k].kind != Kind::Wedge {
            return 0.0;
        }
        let [a, b] = self.ends(k);
        (self.half_width(k, 1 - end) - self.half_width(k, end)) / dist(a, b)
    }

    fn end_at(&self, k: usize, node: usize) -> usize {
        usize::from(self.edges[k].ends[0] != node)
    }

    /// The bonds at `node` that bond `k` is joined to there.
    fn joined(&self, node: usize, k: usize) -> impl Iterator<Item = (usize, usize)> + '_ {
        let bonds = &self.nodes[node].bonds;
        bonds.iter().copied().filter(move |&(_, c)| {
            let e = &self.edges[c];
            c != k && !(e.double == Double::Centred && bonds.len() > 1) && e.kind != Kind::HashedWedge
        })
    }

    /// The corner of bond `k`'s line at its end `end`, on side `side` of the direction away
    /// from it: mitred with the nearest neighbour round that side, or square.
    fn corner(&self, k: usize, end: usize, side: f64) -> P {
        let e = &self.edges[k];
        let (v, far) = (e.ends[end], e.ends[1 - end]);
        let p = self.nodes[v].p;
        let u = unit(p, self.nodes[far].p);
        let n = normal(u).map(|c| c * side);
        let mut h = self.half_width(k, end);
        let nearest = self
            .joined(v, k)
            .map(|(o, c)| {
                let t = unit(p, self.nodes[o].p);
                (dot(t, n).atan2(dot(t, u)).rem_euclid(TAU), c)
            })
            .min_by(|a, b| a.0.total_cmp(&b.0));
        let mut along = 0.0;
        if let Some((angle, c)) = nearest.filter(|(a, _)| a.sin().abs() > 1e-3) {
            let between = angle.min(TAU - angle);
            let length = dist(p, self.nodes[far].p) - e.trim[1 - end];
            let bold = e.kind == Kind::Bold || self.edges[c].kind == Kind::Bold;
            let room = if bold { SQUARE_ROOM_BOLD } else { SQUARE_ROOM } * e.width;
            let square = between.to_degrees() > SQUARE_ANGLE && length * between.sin() < room;
            if !square {
                // My edge is h·n + t·(u + s1·n); the neighbour's near one is its own, turned
                // toward me. Where they meet, along u:
                let there = self.end_at(c, v);
                let (ca, sa) = (angle.cos(), angle.sin());
                let (h2, s1, s2) = (self.half_width(c, there), self.slope(k, end), self.slope(c, there));
                let b = [ca + sa * s2, sa - ca * s2];
                let d = [sa * h2, -ca * h2 - h];
                let det = b[1] - s1 * b[0];
                if det.abs() > 1e-9 {
                    along = (d[0] * b[1] - d[1] * b[0]) / det;
                    h += s1 * along;
                }
            }
        }
        [p[0] + n[0] * h + u[0] * along, p[1] + n[1] * h + u[1] * along]
    }

    /// The points bond `k`'s line ends in at its end `end`, from its left to its right as seen
    /// from there.
    fn line_end(&self, k: usize, end: usize) -> Vec<P> {
        let e = &self.edges[k];
        let (v, far) = (e.ends[end], e.ends[1 - end]);
        let p = self.nodes[v].p;
        let h = self.half_width(k, end);
        if self.nodes[v].label.is_some() {
            let u = unit(p, self.nodes[far].p);
            return vec![at(p, u, e.trim[end], h), at(p, u, e.trim[end], -h)];
        }
        let (c1, c2) = (self.corner(k, end, 1.0), self.corner(k, end, -1.0));
        let joined = self.joined(v, k).count();
        if joined == 1 {
            return vec![c1, c2];
        }
        // Between two corners the atom itself is a point of the outline, unless it is on the
        // line between them.
        let off = ((p[0] - c1[0]) * (c2[1] - c1[1]) - (p[1] - c1[1]) * (c2[0] - c1[0])) / dist(c1, c2).max(1e-9);
        let one_square = joined > 1 && [c1, c2].iter().any(|&q| (dist(q, p) - h).abs() < 1e-6);
        if off.abs() > 0.05 || one_square { vec![c1, p, c2] } else { vec![c1, c2] }
    }

    /// A line beside bond `k`, `off` along its normal: inside the angle to the neighbours there
    /// for the second line of a double bond (`inner`), or up to them for one of a centred pair.
    fn beside(&self, k: usize, off: f64, inner: bool) -> Vec<P> {
        self.wide_beside(k, off, inner, self.edges[k].width / 2.0)
    }

    /// [`beside`](Self::beside), the line `h` to either side of its middle.
    fn wide_beside(&self, k: usize, off: f64, inner: bool, h: f64) -> Vec<P> {
        let e = &self.edges[k];
        let [a, b] = self.ends(k);
        let u = unit(a, b);
        let side = normal(u).map(|c| c * if off > 0.0 { 1.0 } else { -1.0 });
        let start = |end: usize| {
            let v = e.ends[end];
            if self.nodes[v].label.is_some() {
                return e.trim[end];
            }
            let p = self.nodes[v].p;
            let away = unit(p, self.nodes[e.ends[1 - end]].p);
            let nearest = self.nodes[v]
                .bonds
                .iter()
                .filter(|(_, c)| *c != k)
                .map(|&(o, _)| {
                    let t = unit(p, self.nodes[o].p);
                    dot(t, side).atan2(dot(t, away)).rem_euclid(TAU)
                })
                .min_by(f64::total_cmp);
            match nearest {
                Some(angle) if angle < PI - 1e-3 => off.abs() / if inner { angle / 2.0 } else { angle }.tan(),
                _ => 0.0,
            }
        };
        let (t0, t1) = (start(0), dist(a, b) - start(1));
        vec![at(a, u, t0, off + h), at(a, u, t0, off - h), at(a, u, t1, off - h), at(a, u, t1, off + h)]
    }

    /// The bars of a dashed or hashed bond.
    fn bars(&self, k: usize) -> Vec<Vec<P>> {
        let e = &self.edges[k];
        let [a, b] = self.ends(k);
        let u = unit(a, b);
        let length = dist(a, b);
        let (t0, mut t1) = (e.trim[0], length - e.trim[1]);
        let bar = |from: f64, to: f64, h0: f64, h1: f64| {
            vec![at(a, u, from, h0), at(a, u, from, -h0), at(a, u, to, -h1), at(a, u, to, h1)]
        };
        if e.kind == Kind::Dashed {
            let n = ((t1 - t0) / self.hash) as i64;
            let n = (n - 1 + n.rem_euclid(2)).max(3);
            let step = (t1 - t0) / n as f64;
            return (0..n)
                .step_by(2)
                .map(|i| {
                    let mut s = bar(t0 + i as f64 * step, t0 + (i + 1) as f64 * step, e.width / 2.0, e.width / 2.0);
                    // The first and last dash join their neighbours as a plain bond does.
                    if i == n - 1 {
                        s.truncate(2);
                        s.extend(self.line_end(k, 1));
                    }
                    if i == 0 {
                        s.splice(..2, self.line_end(k, 0));
                    }
                    s
                })
                .collect();
        }
        let wedge = e.kind == Kind::HashedWedge;
        if wedge {
            t1 -= self.hash;
        }
        let half = |t: f64| {
            let wide = self.wedge;
            if wedge { wide + (HASHED_TIP * e.width - wide) * t / length } else { self.bold / 2.0 }
        };
        let room = t1 - t0 - e.width;
        let gaps = (room / self.hash).max(0.0) as i64;
        let step = if gaps > 0 { room / gaps as f64 } else { 0.0 };
        (0..=gaps).map(|i| t0 + i as f64 * step).map(|t| bar(t, t + e.width, half(t), half(t + e.width))).collect()
    }

    /// The shapes of bond `k`, before others break it.
    fn outline(&self, k: usize) -> Vec<Vec<P>> {
        let e = &self.edges[k];
        if e.double == Double::Centred && e.kind == Kind::Bold {
            // One line is the bold one, as far from the other as beside the axis.
            let h = self.bold / 2.0;
            let off = (self.double * e.width + h - e.width / 2.0) / 2.0 * self.tilt(k);
            return vec![self.wide_beside(k, -off, false, h), self.beside(k, off, false)];
        }
        if e.double == Double::Centred && e.kind == Kind::Plain {
            let off = self.double * e.width / 2.0 * self.tilt(k);
            return vec![self.beside(k, -off, false), self.beside(k, off, false)];
        }
        let [a, b] = self.ends(k);
        // Two labels with no room between them.
        if e.trim[0] + e.trim[1] >= dist(a, b) {
            return Vec::new();
        }
        if matches!(e.kind, Kind::Dashed | Kind::Hashed | Kind::HashedWedge) {
            let mut out = self.bars(k);
            // The other lines of a bond that is double too.
            let off = self.double * e.width * self.tilt(k);
            match e.double {
                Double::No => {}
                Double::Beside(side) => out.push(self.beside(k, off * side, true)),
                Double::Centred => out.push(self.beside(k, off, false)),
            }
            if e.order == BondOrder::Triple {
                out.extend([self.beside(k, -off, true), self.beside(k, off, true)]);
            }
            return out;
        }
        let mut out = vec![[self.line_end(k, 0), self.line_end(k, 1)].concat()];
        if let Double::Beside(side) = e.double {
            let off = (self.double * e.width + self.half_width(k, 0) - e.width / 2.0) * self.tilt(k);
            out.push(self.beside(k, off * side, true));
        }
        if e.order == BondOrder::Triple {
            let off = self.double * e.width;
            out.extend([self.beside(k, -off, true), self.beside(k, off, true)]);
        }
        out
    }

    // ─── Crossings ───────────────────────────────────────────────────────────

    /// What bond `k` breaks of a bond it passes over: its lines and a margin round them.
    fn gap(&self, k: usize) -> [P; 4] {
        let e = &self.edges[k];
        let [a, b] = self.ends(k);
        let u = unit(a, b);
        let (w, h, bold) = (e.width, self.half_width(k, 0), e.kind == Kind::Bold);
        let line = h + self.margin;
        let (lo, hi, past) = match e.double {
            Double::No => (-line, line, self.margin),
            Double::Centred => {
                let half = self.double * w / 2.0 + self.margin;
                (-half, half, self.margin)
            }
            Double::Beside(side) => {
                // The far side reaches the second line's middle and a margin (calibrated: a hair
                // less for a bold one); the near side the line's, likewise.
                let far = self.double * w + h - w / 2.0 + self.margin - if bold { 0.092 } else { 0.0 };
                let near = h - w / 2.0 + self.margin;
                let past = self.margin * if bold { DOUBLE_END_GAP_BOLD } else { DOUBLE_END_GAP };
                if side > 0.0 { (-near, far, past) } else { (-far, near, past) }
            }
        };
        let (t0, t1) = (e.trim[0] - past, dist(a, b) - e.trim[1] + past);
        [at(a, u, t0, lo), at(a, u, t1, lo), at(a, u, t1, hi), at(a, u, t0, hi)]
    }

    fn cells(&self, k: usize) -> impl Iterator<Item = (i64, i64)> + use<> {
        let [a, b] = self.ends(k);
        let cell = |v: f64| (v / CELL).floor() as i64;
        let (x0, x1) = (cell(a[0].min(b[0])), cell(a[0].max(b[0])));
        let (y0, y1) = (cell(a[1].min(b[1])), cell(a[1].max(b[1])));
        // A bond right across the page (a mistake, mostly) is not looked for everywhere.
        let far = (x1 - x0) * (y1 - y0) > 10_000;
        (x0..=if far { x0 } else { x1 }).flat_map(move |x| (y0..=if far { y0 } else { y1 }).map(move |y| (x, y)))
    }

    fn cross(&self, k: usize, c: usize) -> bool {
        let ([p, q], [r, s]) = (self.ends(k), self.ends(c));
        let turn = |a: P, b: P, c: P| (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
        turn(p, q, r) * turn(p, q, s) < 0.0 && turn(r, s, p) * turn(r, s, q) < 0.0
    }

    /// The bonds over bond `k`: those the document says cross it and those that do, when they
    /// are bold and it is not, or else higher in the stack.
    fn over(&self, k: usize, grid: &HashMap<(i64, i64), Vec<usize>>) -> Vec<usize> {
        let e = &self.edges[k];
        let mut out = e.crossing.clone();
        for cell in self.cells(k) {
            for &c in grid.get(&cell).into_iter().flatten() {
                let apart = self.edges[c].ends.iter().all(|n| !e.ends.contains(n));
                if c != k && apart && !out.contains(&c) && self.cross(k, c) {
                    out.push(c);
                }
            }
        }
        // Bonds new to the document have one height; the later one is over.
        let height = |c: usize| {
            let e = &self.edges[c];
            (e.kind == Kind::Bold, e.z, if e.z == u16::MAX { c } else { 0 })
        };
        out.retain(|&c| height(c) > height(k));
        out
    }
}

/// The normal of the plane nearest to `points`: the direction they spread least in (the
/// smallest eigenvector of their covariance, by Jacobi rotations).
fn plane_normal(points: &[[f64; 3]]) -> [f64; 3] {
    let n = points.len() as f64;
    let mean: [f64; 3] = std::array::from_fn(|i| points.iter().map(|p| p[i]).sum::<f64>() / n);
    let mut m: [[f64; 3]; 3] = std::array::from_fn(|i| {
        std::array::from_fn(|j| points.iter().map(|p| (p[i] - mean[i]) * (p[j] - mean[j])).sum())
    });
    let mut v = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    for _ in 0..12 {
        for (p, q) in [(0, 1), (0, 2), (1, 2)] {
            if m[p][q].abs() < 1e-14 * (m[p][p].abs() + m[q][q].abs()) || m[p][q] == 0.0 {
                continue;
            }
            let theta = (m[q][q] - m[p][p]) / (2.0 * m[p][q]);
            let t = theta.signum() / (theta.abs() + theta.hypot(1.0));
            let c = 1.0 / t.hypot(1.0);
            let s = t * c;
            for row in &mut m {
                (row[p], row[q]) = (c * row[p] - s * row[q], s * row[p] + c * row[q]);
            }
            let (rp, rq) = (m[p], m[q]);
            for i in 0..3 {
                (m[p][i], m[q][i]) = (c * rp[i] - s * rq[i], s * rp[i] + c * rq[i]);
            }
            for row in &mut v {
                (row[p], row[q]) = (c * row[p] - s * row[q], s * row[p] + c * row[q]);
            }
        }
    }
    let least = (0..3).min_by(|&a, &b| m[a][a].total_cmp(&m[b][b])).unwrap_or(2);
    [v[0][least], v[1][least], v[2][least]]
}
