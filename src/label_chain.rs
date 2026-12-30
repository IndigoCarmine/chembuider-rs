//! What an atom label stands for: a fragment name, or a condensed formula spelled from names.
//!
//! [`resolve_label`] tries an exact fragment name ([`Config::resolve_fragment`]) **first**, so
//! a label that is a fragment name always resolves to that very fragment. A label that is not
//! one is read, in this order:
//!
//! 1. without its rich-text markup (`CO_2H` is `CO2H`, `//t//Bu` is `tBu`), as a fragment name
//!    or one of the other spellings of a built-in one (`t-Bu`, `Bpin`);
//! 2. as a **condensed formula** (`condensed`): fragment names and element symbols with
//!    counts and parentheses, joined with the bond orders their valences demand —
//!
//!    ```text
//!      "MeOPh"  →  CH3–O–C6H5        "CN"     →  C≡N
//!      "NaOMe"  →  Na–O–CH3          "CHO"    →  C(=O)H
//!      "NMe2"   →  N(CH3)2           "CO2Et"  →  C(=O)–O–CH2CH3
//!    ```
//!
//!    and only when every atom comes out with its valence exactly filled;
//! 3. the same with its units in reverse, for a label typed the way it is drawn on the left
//!    of a structure (`HOOC`, `MeO`, `O2N`, `EtO2C`);
//! 4. as the one fragment name it matches but for case (`ph`, `boc`), and only when the label
//!    as typed does not even split into element symbols and names — `CO`, `NO`, `BN` and `PH`
//!    are formulas, never cobalt, nobelium, benzyl or phenyl.
//!
//! A label with none of these readings resolves to `None` and is left alone: `Qq`, a bare
//! element symbol (`Si`), a whole formula (`H2O`), or anything whose valences do not come out.
//!
//! Hydrogens are implicit (counted at draw time from valence), never stored: `MeOPh` on an atom
//! with one bond yields –CH2–O–C6H5. A condensed formula that *starts with an element* says how
//! many bonds its first atom has left, and [`resolve_label_on`] holds it to the bonds the atom
//! really has.
//!
//! # The chain reading
//!
//! [`tokenize`], [`compose`] and [`exit_idx`] split a label into names and weld them
//! head-to-tail with single bonds. [`resolve_label`] does not use them (a chain of single bonds
//! reads `CN` as C–N). The leftmost token attaches to the parent atom, and each next token's
//! entry atom (its `attach_idx`) bonds to the previous token's *exit* atom: the
//! **non-hydrogen atom farthest from the entry** by bond count (lowest index on a tie), or the
//! entry itself if there is none. Each fragment's own bond orders and charges are kept.

mod condensed;
pub(crate) mod expanded;

pub(crate) use expanded::Bonds;
pub use expanded::{ExpandedDrawing, expanded_drawing};

pub(crate) use condensed::ALIASES;

use crate::config::Config;
use crate::molecule::fragment::{FragAtom, FragBond, Fragment};
use crate::molecule::{BondOrder, charged_max_valence, charged_valence};

/// Length of a link bond between two tokens, matching `widget::DEFAULT_BOND_LENGTH` and the
/// spacing the fragment JSON files are drawn at.
const LINK_LENGTH: f32 = 1.5;

/// Half-angle of the zigzag the chain is laid out along. Consecutive links alternate ±30°
/// about the +x axis, which keeps the layout monotone in x, so a later token can never fold
/// back onto an earlier one and be swallowed by `Molecule::insert_fragment`'s snap radius.
const ZIGZAG: f32 = std::f32::consts::FRAC_PI_6;

// --- Entry point ---

/// Resolve an atom label to the fragment it should expand into (see the [module docs](self)).
/// `None` when the label has no reading at all: leave the label alone.
pub fn resolve_label(config: &Config, label: &str) -> Option<Fragment> {
    resolve_label_on(config, label, None)
}

/// [`resolve_label`] for a label written on an atom that already has `bonds` bond orders to
/// the rest of the structure (`None`: not known).
///
/// The bonds matter to a condensed formula that starts with an element, whose first atom must
/// have exactly that many valences left: `CO` is the carbonyl of a ketone on an atom with two
/// bonds and has no reading at a chain end, where it would come out as an aldehyde. An atom
/// with no bond yet takes any group. Fragment names are not held to this.
pub fn resolve_label_on(config: &Config, label: &str, bonds: Option<i16>) -> Option<Fragment> {
    resolve_as_typed(config, label, bonds).or_else(|| but_for_case(config, label))
}

/// The one fragment `label` is but for the case of its letters.
fn but_for_case(config: &Config, label: &str) -> Option<Fragment> {
    let plain = condensed::plain(label);
    let mut frag =
        (!condensed::splits(config, &plain)).then(|| condensed::fragment_but_for_case(config, &plain)).flatten()?;
    frag.name = label.to_string();
    Some(frag)
}

/// [`resolve_label_on`] with the case of the letters as it is: `ph` is nothing.
fn resolve_as_typed(config: &Config, label: &str, bonds: Option<i16>) -> Option<Fragment> {
    read_as_typed(config, label, bonds, 0).map(|(frag, _)| frag)
}

/// What `label` reads as on an atom with `bonds` and `charge`; and whether that is a formula that begins with
/// an element, which then has the charge.
fn read_as_typed(config: &Config, label: &str, bonds: Option<i16>, charge: i8) -> Option<(Fragment, bool)> {
    // Exact name first.
    if let Some(frag) = config.resolve_fragment(label) {
        return Some((frag, false));
    }

    let plain = condensed::plain(label);
    let read = |text: &str, element_first: bool| {
        let named = condensed::fragment_named(config, text).map(|frag| (frag, false));
        named.or_else(|| condensed::read(config, text, bonds, charge, element_first))
    };
    let (mut frag, element) =
        read(&plain, false).or_else(|| condensed::reversed(config, &plain).and_then(|text| read(&text, true)))?;
    frag.name = label.to_string();
    Some((frag, element))
}

/// Why a label is not expanded where it stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unexpanded {
    /// It stands for no structure, or not with so few bonds.
    Unknown,
    /// It is known, but its atom has no room for the bonds.
    NoRoom,
    /// It is known and has room, but not with its charge.
    Charge,
}

/// What Expand puts in the place of `label` on an atom of `charge` whose bonds to the rest of the structure come
/// to `bonds`. They all go to the fragment's attachment atom. When that has no room for them (`Ph` written
/// between two carbons: the ipso carbon already has three bond orders in the ring), the expansion would
/// be over-valent, so the label is left as it is, like a label with no reading. The fragment's own
/// hydrogens do not count: one too many is dropped (`SiH3` on a silicon with two bonds).
///
/// The charge is added to the attachment atom's, and is in the fragment given back. It must have its place
/// there: with it the atom has the valence for all its bonds (`NMe2` between two atoms has it only as
/// N+), and the hydrogens the label says, no more (`NH2` as N+ on one bond would be NH3). A fragment that
/// has a net charge of its own is as it is with that charge drawn on the label or none.
///
/// Both the command and the formula of a label ([`expanded`]) go by this.
pub(crate) fn expansion(config: &Config, label: &str, bonds: i16, charge: i8) -> Result<Fragment, Unexpanded> {
    if charge == 0 {
        return with_room(resolve_label_on(config, label, Some(bonds)), bonds);
    }
    match expansion_as_typed(config, label, Some(bonds), charge) {
        Err(Unexpanded::Unknown) => charged(but_for_case(config, label).ok_or(Unexpanded::Unknown)?, bonds, charge),
        read => read,
    }
}

/// [`expansion`] with the case of the letters as it is, and also where it is not said how many `bonds` there
/// are (one, then).
pub(crate) fn expansion_as_typed(
    config: &Config,
    label: &str,
    bonds: Option<i16>,
    charge: i8,
) -> Result<Fragment, Unexpanded> {
    match read_as_typed(config, label, bonds, charge).ok_or(Unexpanded::Unknown)? {
        (frag, _) if charge == 0 => with_room(Some(frag), bonds.unwrap_or(1)),
        // The reading of a formula has made sure of its first atom.
        (frag, true) if as_the_neutral_one(config, label, &frag, bonds.unwrap_or(1)) => Ok(frag),
        (_, true) => Err(Unexpanded::Charge),
        (frag, false) => charged(frag, bonds.unwrap_or(1), charge),
    }
}

/// Whether `frag`, read of the formula `label` with a charge on an atom with `bonds`, is what the label is without
/// one, on as many bonds as the charge makes of its own: a charge only makes room for a bond or takes it. `COOH`
/// as C+ between two atoms would be a peroxide. Nor may there be hydrogens that are atoms on sulfur or
/// phosphorus, which would not show them all.
fn as_the_neutral_one(config: &Config, label: &str, frag: &Fragment, bonds: i16) -> bool {
    let root = &frag.atoms[frag.attach_idx];
    let valence = |charge| charged_valence(&root.element, charge);
    let (Some(ion), Some(neutral)) = (valence(root.charge), valence(0)) else { return true };
    let expands = charged_max_valence(&root.element, root.charge) != Some(ion);
    let its_own = bonds - (ion - neutral);
    let fits = |bonds| resolve_as_typed(config, label, Some(bonds)).is_some();
    !(expands && within(frag).1 > 0) && !(1..its_own).any(fits)
}

/// [`expansion`] where some of the bonds are to metals. A metal takes nothing of the hydrogens of what it is bonded
/// to beside another atom: `OH` between two palladiums is a hydroxide, not an oxide. There is no such atom to
/// put there with bonds that count, so a label that would lose a hydrogen to one stays.
pub(crate) fn expansion_with(config: &Config, label: &str, bonds: Bonds, charge: i8) -> Result<Fragment, Unexpanded> {
    let frag = expansion(config, label, bonds.valence, charge)?;
    if bonds.to_metal > 0 && bonds.valence > 1 {
        let without = (bonds.valence - bonds.to_metal).max(1);
        let hydrogens = |frag: &Fragment, bonds: i16| {
            let root = &frag.atoms[frag.attach_idx];
            charged_valence(&root.element, root.charge).map_or(0, |v| (v - within(frag).0 - bonds).max(0))
        };
        let there = expansion(config, label, without, charge);
        if there.is_ok_and(|other| hydrogens(&other, without) > hydrogens(&frag, bonds.valence)) {
            return Err(Unexpanded::NoRoom);
        }
    }
    Ok(frag)
}

/// Why [`expansion_with`] leaves `label` as it is, if it does.
pub(crate) fn why_not_expanded(config: &Config, label: &str, with: Bonds, charge: i8) -> Option<Unexpanded> {
    let why = expansion_with(config, label, with, charge).err()?;
    let bonds = with.valence;
    if expansion(config, label, bonds, charge).is_ok() {
        return Some(why);
    }
    let neutral = |bonds| expansion(config, label, bonds, 0);
    Some(match neutral(bonds) {
        Ok(_) => Unexpanded::Charge,
        Err(Unexpanded::Unknown) if !(1..bonds).any(|fewer| neutral(fewer).is_ok()) => Unexpanded::Unknown,
        Err(_) => Unexpanded::NoRoom,
    })
}

/// The bond orders to other atoms than hydrogen, and the hydrogens, that the attachment atom of `frag` has in it.
fn within(frag: &Fragment) -> (i16, i16) {
    let (mut heavy, mut hydrogens) = (0, 0);
    for b in &frag.bonds {
        let other = match frag.attach_idx {
            at if b.begin == at => b.end,
            at if b.end == at => b.begin,
            _ => continue,
        };
        match frag.atoms.get(other) {
            Some(a) if a.element == "H" => hydrogens += 1,
            Some(_) => heavy += b.order.valence(),
            None => {}
        }
    }
    (heavy, hydrogens)
}

fn with_room(frag: Option<Fragment>, bonds: i16) -> Result<Fragment, Unexpanded> {
    let frag = frag.ok_or(Unexpanded::Unknown)?;
    let root = &frag.atoms[frag.attach_idx];
    let (heavy, hydrogens) = within(&frag);
    let Some(limit) = charged_max_valence(&root.element, root.charge) else { return Ok(frag) };
    // Sulfur and phosphorus have valences two by two. They keep the hydrogens of the group with more bonds, which
    // must then come to one of these: `SH` between two atoms is none.
    let expands = charged_valence(&root.element, root.charge) != Some(limit);
    let odd = expands && hydrogens > 0 && bonds > 1 && (limit - bonds - heavy - hydrogens) % 2 != 0;
    if bonds + heavy > limit || odd { Err(Unexpanded::NoRoom) } else { Ok(frag) }
}

/// The fragment `frag` with `charge` on its attachment atom, on an atom with `bonds`; see [`expansion`].
fn charged(mut frag: Fragment, bonds: i16, charge: i8) -> Result<Fragment, Unexpanded> {
    let net: i32 = frag.atoms.iter().map(|a| a.charge as i32).sum();
    if net != 0 {
        return if net == charge as i32 { with_room(Some(frag), bonds) } else { Err(Unexpanded::Charge) };
    }
    let (heavy, hydrogens) = within(&frag);
    let alone = frag.atoms.len() == 1 && bonds == 0;
    let root = &mut frag.atoms[frag.attach_idx];
    let own = root.charge;
    root.charge = own.checked_add(charge).ok_or(Unexpanded::Charge)?;
    let (Some(valence), Some(most)) =
        (charged_valence(&root.element, root.charge), charged_max_valence(&root.element, root.charge))
    else {
        return Ok(frag);
    };
    // The hydrogens the label says, on one bond, and those the atom would have here.
    let said = charged_valence(&root.element, own).map_or(0, |v| (v - heavy - 1).max(hydrogens));
    let mut here = valence - bonds - heavy;
    // Sulfur and phosphorus have more valences, two by two.
    if here < 0 && here % 2 == 0 && bonds + heavy <= most {
        here = 0;
    }
    // One is dropped for each bond too many, as from a neutral group; but not from sulfur and phosphorus, which
    // would keep those that are atoms.
    let fewest = (said - (bonds - 1).max(0)).max(0);
    let kept = here >= hydrogens || most == valence;
    // An atom on its own shows no hydrogens.
    let shown = !alone || here == 0;
    if (fewest..=said).contains(&here) && kept && shown { Ok(frag) } else { Err(Unexpanded::Charge) }
}

// --- Tokenizer ---

/// Split `label` into a sequence of tokens — fragment names and element symbols — or `None` if
/// no split covers it exactly.
///
/// **Longest match first, with backtracking**: fragment names and element symbols
/// (`element_tokens`) are tried longest-first (ties lexicographic, so the result does not
/// depend on load order), falling back to shorter ones when the rest is unreadable. It runs
/// without recursion, in time linear in the label length: first mark which positions can be
/// read to the end (back to front), then take from the front the first candidate landing on
/// one.
///
/// Longest-first keeps names whole (`NO2` is nitro, not `N` + `O2`; `MgBr` is not `Mg` + `Br`).
/// Backtracking matters because fragment names are user data (`Xyz` against `{Xy, X, yz}`).
/// Matching is **case-sensitive**: `Ph` is not `PH2`, and `Co` is cobalt but `CO` is `C` + `O`.
/// A name that is both a fragment and a symbol (`H`, `Cl`) is the fragment.
///
/// A **hydrogen token** (`H`, `D`, or a fragment attached through one) may only be the first or
/// the last token. A symbol carries no count, so `LiAlH4`, `H2O` and `CH3` have no split.
pub fn tokenize(config: &Config, label: &str) -> Option<Vec<String>> {
    if label.is_empty() {
        return None;
    }
    let names = token_names(config);
    let hydrogens: Vec<&str> = names.iter().copied().filter(|n| is_hydrogen_token(config, n)).collect();
    let hydrogens = &hydrogens;
    let bytes = label.as_bytes();
    // A name matching at `pos`, compared as bytes (a name starts on a character boundary, so
    // it never matches inside a multi-byte character). A hydrogen token may only start or end
    // the chain.
    let matches = |pos: usize| {
        names.iter().copied().filter(move |n| {
            bytes[pos..].starts_with(n.as_bytes())
                && (pos == 0 || pos + n.len() == bytes.len() || !hydrogens.contains(n))
        })
    };

    // readable[pos]: the rest of the label from `pos` splits into tokens.
    let mut readable = vec![false; label.len() + 1];
    readable[label.len()] = true;
    for pos in (0..label.len()).rev() {
        readable[pos] = matches(pos).any(|n| readable[pos + n.len()]);
    }
    if !readable[0] {
        return None;
    }

    let mut out: Vec<String> = Vec::new();
    let mut pos = 0;
    while pos < label.len() {
        let name = matches(pos).find(|n| readable[pos + n.len()])?;
        out.push(name.to_string());
        pos += name.len();
    }
    Some(out)
}

/// Candidate token names: every fragment the config knows and every [element
/// symbol](element_tokens), longest first.
///
/// Generated names (`ring6`, …) are excluded: they are shortcuts, not label vocabulary.
fn token_names(config: &Config) -> Vec<&str> {
    let mut names: Vec<&str> = config.fragments.iter().map(|f| f.name.as_str()).filter(|n| !n.is_empty()).collect();
    // Pushed one by one: `extend` would demand the fragment names be `'static` as well.
    for symbol in element_tokens() {
        names.push(symbol);
    }
    names.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
    names.dedup();
    names
}

/// Whether the token `name` joins the chain through a hydrogen (`H`, `D`, `T`): the element
/// symbol `H`, or a fragment whose attach atom is a hydrogen isotope. Such a token holds one
/// bond, so it cannot be bonded to a token on each side.
fn is_hydrogen_token(config: &Config, name: &str) -> bool {
    let entry = match config.fragments.iter().find(|f| f.name == name) {
        Some(def) => def.atoms.get(def.attach_idx).map(|a| a.element.as_str()),
        None => Some(name),
    };
    matches!(entry, Some("H" | "D" | "T"))
}

/// Element symbols that may be a token: every element, except the symbols a label means as a
/// group — `Ac` (acetyl) and `Ts` (tosyl), the editor's [group
/// labels](crate::molecule::elements::GROUP_LABELS), and `Ar` (aryl) and `Pr` (propyl), the
/// [abbreviations](crate::reaction::formula::ABBREVIATION_SYMBOLS) arrow text refuses too.
/// So `OPr` stays unread rather than becoming praseodymium oxide.
fn element_tokens() -> impl Iterator<Item = &'static str> {
    use crate::molecule::elements;
    (1..=118)
        .filter_map(elements::symbol)
        .filter(|s| elements::element_of_label(s).is_some())
        .filter(|s| !crate::reaction::formula::ABBREVIATION_SYMBOLS.contains(s))
}

/// A lone atom of element `symbol`, as the fragment an element token stands for, or `None`
/// when `symbol` is not an [element token](element_tokens).
fn element_atom(symbol: &str) -> Option<Fragment> {
    element_tokens().any(|s| s == symbol).then(|| Fragment {
        name: symbol.to_string(),
        atoms: vec![FragAtom { element: symbol.to_string(), pos: [0.0, 0.0], charge: 0 }],
        bonds: Vec::new(),
        attach_idx: 0,
        next_attach_idx: None,
    })
}

// --- Exit atom ---

/// The atom the *next* fragment in a chain bonds to. See the module docs for the rule.
///
/// Always returns a valid index; for a fragment with no reachable non-hydrogen atom beyond its
/// entry (`Me`, `OH`) that is `attach_idx` itself.
pub fn exit_idx(frag: &Fragment) -> usize {
    let n = frag.atoms.len();
    let entry = frag.attach_idx.min(n.saturating_sub(1));
    if n <= 1 {
        return entry;
    }

    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n];
    for b in &frag.bonds {
        if b.begin < n && b.end < n && b.begin != b.end {
            adj[b.begin].push(b.end);
            adj[b.end].push(b.begin);
        }
    }

    // Breadth-first distance from the entry atom.
    let mut dist = vec![usize::MAX; n];
    dist[entry] = 0;
    let mut queue = std::collections::VecDeque::from([entry]);
    while let Some(i) = queue.pop_front() {
        for &j in &adj[i] {
            if dist[j] == usize::MAX {
                dist[j] = dist[i] + 1;
                queue.push_back(j);
            }
        }
    }

    let mut best = entry;
    let mut best_dist = 0usize;
    for (i, &d) in dist.iter().enumerate().take(n) {
        if i == entry || d == usize::MAX || frag.atoms[i].element == "H" {
            continue;
        }
        // Strictly greater keeps the lowest index on a tie.
        if d > best_dist {
            best_dist = d;
            best = i;
        }
    }
    best
}

// --- Composition ---

/// Weld fragments head-to-tail into one composite fragment: `parts[0]`'s entry atom becomes
/// the composite's `attach_idx`, and each later part's entry is single-bonded to the previous
/// part's [`exit_idx`].
///
/// Coordinates are re-laid out: each part is rotated so its entry→exit axis follows the chain,
/// and a part with no exit of its own (`OH`) has its body swung 90° off it. Overlapping atoms
/// would be merged by `Molecule::insert_fragment`'s `SNAP_RADIUS`.
pub fn compose(parts: &[Fragment]) -> Option<Fragment> {
    if parts.is_empty() || parts.iter().any(|f| f.atoms.is_empty()) {
        return None;
    }

    let mut atoms: Vec<FragAtom> = Vec::new();
    let mut bonds: Vec<FragBond> = Vec::new();
    let mut attach_idx = 0usize;
    let mut prev_exit: Option<usize> = None;
    let mut cursor = [0.0f32, 0.0f32];

    for (k, part) in parts.iter().enumerate() {
        let base = atoms.len();
        let entry = part.attach_idx.min(part.atoms.len() - 1);
        let exit = exit_idx(part);
        let dir = link_direction(k);

        // Rotation that puts this part's own axis onto the chain.
        let rot = match axis_angle(part, entry, exit) {
            Some(local) if exit != entry => dir - local,
            // Nothing downstream: swing the body clear of where the next link will go.
            Some(local) => dir + std::f32::consts::FRAC_PI_2 - local,
            None => 0.0, // a lone atom — rotation is a no-op
        };

        let (sin, cos) = rot.sin_cos();
        let origin = part.atoms[entry].pos;
        for a in &part.atoms {
            let (dx, dy) = (a.pos[0] - origin[0], a.pos[1] - origin[1]);
            atoms.push(FragAtom {
                element: a.element.clone(),
                pos: [cursor[0] + dx * cos - dy * sin, cursor[1] + dx * sin + dy * cos],
                charge: a.charge,
            });
        }
        for b in &part.bonds {
            if b.begin < part.atoms.len() && b.end < part.atoms.len() {
                bonds.push(FragBond { begin: base + b.begin, end: base + b.end, order: b.order.clone() });
            }
        }

        match prev_exit {
            None => attach_idx = base + entry,
            Some(prev) => bonds.push(FragBond { begin: prev, end: base + entry, order: BondOrder::Single }),
        }

        prev_exit = Some(base + exit);
        let exit_pos = atoms[base + exit].pos;
        let next = link_direction(k + 1);
        cursor = [exit_pos[0] + LINK_LENGTH * next.cos(), exit_pos[1] + LINK_LENGTH * next.sin()];
    }

    Some(Fragment { name: String::new(), atoms, bonds, attach_idx, next_attach_idx: None })
}

/// Direction of the `k`-th link of the zigzag backbone.
fn link_direction(k: usize) -> f32 {
    if k.is_multiple_of(2) { -ZIGZAG } else { ZIGZAG }
}

/// The fragment's own "forward" direction: entry→exit, or entry→body-centroid when the exit is
/// the entry. `None` for a fragment whose atoms all sit on the entry (a lone atom), where any
/// rotation is a no-op.
fn axis_angle(frag: &Fragment, entry: usize, exit: usize) -> Option<f32> {
    let origin = frag.atoms[entry].pos;
    let (dx, dy) = if exit != entry {
        let p = frag.atoms[exit].pos;
        (p[0] - origin[0], p[1] - origin[1])
    } else {
        let others = frag.atoms.len().checked_sub(1).filter(|n| *n > 0)? as f32;
        let (mut sx, mut sy) = (0.0f32, 0.0f32);
        for (i, a) in frag.atoms.iter().enumerate() {
            if i == entry {
                continue;
            }
            sx += a.pos[0] - origin[0];
            sy += a.pos[1] - origin[1];
        }
        (sx / others, sy / others)
    };
    (dx.hypot(dy) > 1e-6).then(|| dy.atan2(dx))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{FragAtomDef, FragBondDef, FragmentDef};
    use crate::molecule::Molecule;
    use crate::molecule::canonical::is_isomorphic;

    fn cfg() -> Config {
        // Never `Config::load` — that reads the developer's own `fragments/` directory.
        Config::embedded()
    }

    fn frag(name: &str) -> Fragment {
        cfg().resolve_fragment(name).unwrap_or_else(|| panic!("fragment {name} must exist"))
    }

    fn split(label: &str) -> Option<Vec<String>> {
        tokenize(&cfg(), label)
    }

    fn names(label: &str) -> Vec<String> {
        split(label).unwrap_or_else(|| panic!("{label} should tokenize"))
    }

    /// Elements of a molecule, sorted — a cheap composition fingerprint for messages.
    fn formula(mol: &Molecule) -> Vec<String> {
        let mut v: Vec<String> = mol.atoms.iter().map(|a| a.element.clone()).collect();
        v.sort();
        v
    }

    // --- Tokenizer ---

    #[test]
    fn splits_the_users_example() {
        assert_eq!(names("MeOPh"), ["Me", "O", "Ph"]);
    }

    /// Longest-match keeps every multi-character fragment name whole, alone and in a chain.
    #[test]
    fn longest_match_keeps_existing_names_whole() {
        for (label, want) in [
            ("NO2", vec!["NO2"]),
            ("OMe", vec!["OMe"]),
            ("CO2Me", vec!["CO2Me"]),
            ("SiH3", vec!["SiH3"]),
            ("CF3", vec!["CF3"]),
            ("TMS", vec!["TMS"]),
            ("TBS", vec!["TBS"]),
            ("MeNO2", vec!["Me", "NO2"]),
            ("MeCO2Me", vec!["Me", "CO2Me"]),
            ("MeSiH3", vec!["Me", "SiH3"]),
            ("MeCF3", vec!["Me", "CF3"]),
            ("MeTMS", vec!["Me", "TMS"]),
            ("MeTBS", vec!["Me", "TBS"]),
            ("PhOMe", vec!["Ph", "OMe"]),
        ] {
            assert_eq!(names(label), want, "{label}");
        }
    }

    /// A label with no reading is left completely alone — no partial expansion, no guessing.
    #[test]
    fn an_unreadable_label_has_no_split() {
        for label in ["", "Qq", "MeQq", "QqMe", "Benzene", "H2O", "CH3"] {
            assert!(split(label).is_none(), "{label:?} must not tokenize");
        }
        for label in ["", "Qq", "MeQq", "QqMe", "H2O"] {
            assert!(resolve_label(&cfg(), label).is_none(), "{label:?} must not expand",);
        }
    }

    /// Bare element labels a user types by hand stay bare (`P` and `Si` build `phosphate` and
    /// `tms_ether` through the label editor).
    #[test]
    fn bare_element_labels_do_not_expand() {
        for label in ["C", "P", "Si", "S", "B", "Mg", "Na"] {
            assert!(resolve_label(&cfg(), label).is_none(), "{label:?} is a plain element label and must not expand",);
        }
    }

    /// Case matters: `Ph` (phenyl) and `PH2` (phosphino) differ only in case, and both exist.
    #[test]
    fn resolution_is_case_sensitive() {
        assert_eq!(names("MePh"), ["Me", "Ph"]);
        assert_eq!(names("MePH2"), ["Me", "PH2"]);
        assert!(split("ME").is_none(), "ME is not Me");
        assert!(split("mePh").is_none(), "me is not Me");
    }

    /// Longest-match backtracks when a long first token strands the rest of the label (with
    /// synthetic names: fragment names are user data).
    #[test]
    fn a_dead_end_longest_match_backtracks() {
        let mut config = cfg();
        config.fragments = ["Xy", "X", "yz"].iter().map(|n| lone_atom_def(n)).collect();

        // Greedy takes "Xy", leaves "z", and dies; the split that works is "X" + "yz".
        assert_eq!(tokenize(&config, "Xyz").as_deref(), Some(["X".to_string(), "yz".to_string()].as_slice()),);
        // And a label that really has no split still reports none.
        assert!(tokenize(&config, "Xyq").is_none());
    }

    fn lone_atom_def(name: &str) -> FragmentDef {
        FragmentDef {
            name: name.to_string(),
            atoms: vec![FragAtomDef { element: "C".into(), pos: [0.0, 0.0], charge: 0 }],
            bonds: Vec::<FragBondDef>::new(),
            attach_idx: 0,
            next_attach_idx: None,
        }
    }

    // --- Exit atom ---

    #[test]
    fn the_exit_is_the_farthest_heavy_atom() {
        // Lone atoms: entry is exit.
        for name in ["Me", "O", "H", "Cl", "F"] {
            let f = frag(name);
            assert_eq!(exit_idx(&f), f.attach_idx, "{name}");
        }
        // OMe: O in, methyl carbon out.
        let ome = frag("OMe");
        assert_eq!(exit_idx(&ome), 1);
        assert_eq!(ome.atoms[exit_idx(&ome)].element, "C");
        // Et: the terminal CH3.
        assert_eq!(exit_idx(&frag("Et")), 1);
        // Ph: the para carbon, three bonds from the ipso one.
        assert_eq!(exit_idx(&frag("Ph")), 3);
        // N3: the terminal nitrogen.
        assert_eq!(exit_idx(&frag("N3")), 2);
    }

    /// A chain must never be routed *through* a hydrogen — that would leave the H divalent.
    #[test]
    fn hydrogens_are_never_an_exit() {
        for name in ["OH", "NH2", "SH", "PH2", "SiH3", "BH2"] {
            let f = frag(name);
            let exit = exit_idx(&f);
            assert_ne!(f.atoms[exit].element, "H", "{name}: exit landed on a hydrogen");
        }
        // With nothing but hydrogens beyond it, the chain continues from the entry atom.
        assert_eq!(exit_idx(&frag("OH")), frag("OH").attach_idx);
    }

    // --- Composition ---

    /// `OMe` and `O` + `Me` describe the same thing, so they must build the same thing.
    #[test]
    fn ome_and_o_plus_me_are_the_same_structure() {
        let joined = compose(&[frag("O"), frag("Me")]).expect("O + Me composes");
        let direct = frag("OMe");
        assert!(
            is_isomorphic(&joined.to_molecule(), &direct.to_molecule()),
            "O+Me built {:?}, OMe is {:?}",
            formula(&joined.to_molecule()),
            formula(&direct.to_molecule()),
        );
        // Both join the rest of the structure through their oxygen.
        assert_eq!(joined.atoms[joined.attach_idx].element, "O");
        assert_eq!(direct.atoms[direct.attach_idx].element, "O");
    }

    /// The same equivalence one level up: however `MeOMe` is split, it is dimethyl ether.
    #[test]
    fn a_chain_is_independent_of_how_the_middle_is_split() {
        let three = compose(&[frag("Me"), frag("O"), frag("Me")]).unwrap();
        let two = compose(&[frag("Me"), frag("OMe")]).unwrap();
        assert!(is_isomorphic(&three.to_molecule(), &two.to_molecule()));
        assert!(is_isomorphic(&three.to_molecule(), &crate::testkit::load_fixture("dimethyl_ether"),));
    }

    #[test]
    fn the_chain_is_bonded_head_to_tail() {
        let chain = resolve_label(&cfg(), "MeOPh").expect("MeOPh expands");
        assert_eq!(chain.atoms.len(), 8, "CH3 + O + C6H5");
        assert_eq!(chain.bonds.len(), 8, "6 ring + ring–O + O–CH3");
        assert_eq!(chain.atoms[chain.attach_idx].element, "C", "the methyl leads");
        assert_eq!(formula(&chain.to_molecule()), ["C", "C", "C", "C", "C", "C", "C", "O"]);
        assert!(is_isomorphic(&chain.to_molecule(), &crate::testkit::load_fixture("anisole")), "Me–O–Ph is anisole",);
    }

    /// Reading the same molecule from the other end must give the same molecule.
    #[test]
    fn a_chain_reads_the_same_from_either_end() {
        let a = resolve_label(&cfg(), "MeOPh").unwrap();
        let b = resolve_label(&cfg(), "PhOMe").unwrap();
        assert!(is_isomorphic(&a.to_molecule(), &b.to_molecule()), "MeOPh and PhOMe are both anisole",);
    }

    /// Nothing may be lost to `insert_fragment`'s snap radius, which silently merges atoms that
    /// land within `SNAP_RADIUS` of one another.
    #[test]
    fn composed_atoms_stay_far_enough_apart_to_survive_insertion() {
        let min_gap = crate::molecule::Molecule::SNAP_RADIUS;
        for label in ["MeOPh", "PhOMe", "MeOMe", "EtOEt", "PhPh", "PhOPhOPh", "MeCF3", "MeNO2", "MeTMS"] {
            let f = resolve_label(&cfg(), label).unwrap_or_else(|| panic!("{label} expands"));
            for i in 0..f.atoms.len() {
                for j in (i + 1)..f.atoms.len() {
                    let (p, q) = (f.atoms[i].pos, f.atoms[j].pos);
                    let d = (p[0] - q[0]).hypot(p[1] - q[1]);
                    assert!(d > min_gap, "{label}: atoms {i} and {j} are {d:.3} apart (snap radius {min_gap})",);
                }
            }
        }
    }

    /// Charges and bond orders inside a token are carried over verbatim.
    #[test]
    fn a_token_keeps_its_own_charges_and_bond_orders() {
        let f = resolve_label(&cfg(), "MeNO2").expect("MeNO2 expands");
        let nitro = frag("NO2");
        let charges: i32 = f.atoms.iter().map(|a| a.charge as i32).sum();
        assert_eq!(charges, nitro.atoms.iter().map(|a| a.charge as i32).sum::<i32>());
        assert_eq!(f.bonds.iter().filter(|b| b.order == BondOrder::Double).count(), 1, "the N=O survives",);
    }

    // --- Element symbols as tokens ---

    /// A label spelled from element symbols is a single-bonded chain of those atoms: `NaH`
    /// is Na–H, the reagent written over an arrow.
    #[test]
    fn element_symbols_are_tokens_too() {
        assert_eq!(names("NaH"), ["Na", "H"]);
        let f = resolve_label(&cfg(), "NaH").expect("NaH expands");
        assert_eq!(f.atoms.iter().map(|a| a.element.as_str()).collect::<Vec<_>>(), ["Na", "H"]);
        assert_eq!(f.atoms[f.attach_idx].element, "Na", "the leftmost token leads");
        assert_eq!(f.bonds.len(), 1);
        assert_eq!(f.bonds[0].order, BondOrder::Single);
        let mw = crate::reaction::MolecularFormula::of(&f.to_molecule()).weight().unwrap();
        assert!((mw - 24.00).abs() < 0.01, "Na–H weighs {mw:.2}");
    }

    /// Element symbols and fragment names mix freely in one chain.
    #[test]
    fn elements_and_fragments_mix_in_one_chain() {
        assert_eq!(names("NaOMe"), ["Na", "OMe"]);
        let f = resolve_label(&cfg(), "NaOMe").expect("NaOMe expands");
        assert_eq!(formula(&f.to_molecule()), ["C", "Na", "O"]);
        assert_eq!(f.bonds.len(), 2, "Na–O–C");
        assert!(f.bonds.iter().all(|b| b.order == BondOrder::Single));
        assert_eq!(f.atoms[f.attach_idx].element, "Na");

        assert_eq!(names("MeMgBr"), ["Me", "MgBr"]);
        assert_eq!(names("LiAlH"), ["Li", "Al", "H"]);
    }

    /// A count is not a token, so `LiAlH4` has no split; a whole formula has no reading as a
    /// group either.
    #[test]
    fn counted_element_labels_still_have_no_split() {
        for label in ["LiAlH4", "NaBH4", "H2O", "CH3", "K2CO3"] {
            assert!(split(label).is_none(), "{label:?} must not tokenize");
        }
        for label in ["LiAlH4", "NaBH4", "H2O", "K2CO3", "CH4", "NH3", "CO2", "PPh3"] {
            assert!(resolve_label(&cfg(), label).is_none(), "{label:?} must not expand");
        }
    }

    /// The ambiguity rules. Longest match first, as for fragments; a name that is both a
    /// fragment and an element symbol is the fragment; matching stays case-sensitive.
    #[test]
    fn element_and_fragment_ambiguity_is_settled_consistently() {
        // Longest first: the fragment `MgBr` beats `Mg` + `Br`, `OMe` beats `O` + `Me`, and the
        // two-letter symbol `Co` (cobalt) beats nothing shorter, since `o` is no token.
        assert_eq!(names("MgBr"), ["MgBr"]);
        assert_eq!(names("Co"), ["Co"]);
        // Case decides `Co` (cobalt) against `CO` (C + O).
        assert_eq!(names("CO"), ["C", "O"]);
        assert_eq!(names("MeCo"), ["Me", "Co"]);
        // `Ac` and `Ts` are acetyl and tosyl, never actinium and tennessine.
        let ac = resolve_label(&cfg(), "MeAc").expect("MeAc expands");
        assert!(ac.atoms.len() > 2, "Ac is the acetyl fragment, not one actinium atom");
        let mut config = cfg();
        config.fragments.clear();
        assert!(tokenize(&config, "Ac").is_none(), "Ac is a group label even with no fragment");
        assert!(tokenize(&config, "Ts").is_none(), "Ts is a group label even with no fragment");
        // `Ar` is aryl in a label, as `MolecularFormula::parse` reads it, and `Pr` is the propyl
        // fragment, never praseodymium.
        for label in ["OAr", "ArH"] {
            assert!(split(label).is_none(), "{label:?}: Ar is an abbreviation, not an element");
        }
        assert_eq!(names("OPr"), ["O", "Pr"]);
        assert_eq!(resolve_label(&cfg(), "OPr").unwrap().atoms.len(), 4, "O and three carbons");
        // `B` + `u` is no reading of `Bu`: it is the butyl fragment.
        assert_eq!(names("Bu"), ["Bu"]);
    }

    /// A hydrogen token (`H`, `D`) has one bond to give. Inside a chain it would need two, so
    /// it may only start or end one: `DDP` is no D–D–P, `MeHMe` no Me–H–Me.
    #[test]
    fn a_hydrogen_token_never_stands_inside_a_chain() {
        for label in ["DDP", "MeHMe", "MeDOMe", "PhDPh"] {
            assert!(split(label).is_none(), "{label:?} must not tokenize");
            assert!(resolve_label(&cfg(), label).is_none(), "{label:?} must not expand");
        }
        // At either end it is the hydrogen it always was.
        assert_eq!(names("NaH"), ["Na", "H"]);
        assert_eq!(names("LiAlH"), ["Li", "Al", "H"]);
        assert_eq!(names("HCl"), ["H", "Cl"]);
        assert_eq!(names("DCl"), ["D", "Cl"]);
        assert_eq!(names("DD"), ["D", "D"]);
        // The hydrogens of a fragment (`OH`, `NH2`) are not tokens of their own.
        assert_eq!(names("MeOHMe"), ["Me", "OH", "Me"]);
    }

    /// A label that is a fragment name is still never split, element symbols or not.
    #[test]
    fn exact_fragment_labels_are_not_split_into_elements() {
        for label in ["NO2", "OMe", "CO2Me", "OH", "NH2", "SiH3", "CF3", "MgBr", "Cl"] {
            assert_eq!(names(label), [label], "{label}");
            let before = cfg().resolve_fragment(label).unwrap();
            let after = resolve_label(&cfg(), label).unwrap();
            assert_eq!(after.atoms.len(), before.atoms.len(), "{label}");
            assert_eq!(after.bonds.len(), before.bonds.len(), "{label}");
        }
    }

    /// A very long label tokenizes without recursion — on a thread with a small stack — and
    /// in time linear in its length, even when every prefix is ambiguous (`C`/`Co`/`CO…`).
    #[test]
    fn long_labels_tokenize_without_recursion_in_linear_time() {
        let start = std::time::Instant::now();
        let (na, mixed, dead) = std::thread::Builder::new()
            .stack_size(64 * 1024)
            .spawn(|| {
                let config = cfg();
                let na = tokenize(&config, &"Na".repeat(20_000)).map(|t| t.len());
                let mixed = tokenize(&config, &"CoCOCNOMe".repeat(2_000)).map(|t| t.len());
                // Readable up to the very end, then a dead end: every split must fail.
                let dead = tokenize(&config, &format!("{}q", "CO".repeat(10_000)));
                (na, mixed, dead)
            })
            .unwrap()
            .join()
            .unwrap();
        assert_eq!(na, Some(20_000));
        assert!(mixed.is_some());
        assert_eq!(dead, None);
        assert!(start.elapsed() < std::time::Duration::from_secs(30), "{:?}", start.elapsed());
    }

    // --- Non-regression ---

    /// Every fragment name resolves to the identical fragment.
    #[test]
    fn every_existing_fragment_name_resolves_unchanged() {
        let config = cfg();
        for def in &config.fragments {
            let before = config.resolve_fragment(&def.name).expect("name resolves");
            let after = resolve_label(&config, &def.name).expect("name still resolves");
            assert_eq!(after.name, before.name, "{}", def.name);
            assert_eq!(after.attach_idx, before.attach_idx, "{}", def.name);
            assert_eq!(after.atoms.len(), before.atoms.len(), "{}", def.name);
            assert_eq!(after.bonds.len(), before.bonds.len(), "{}", def.name);
            for (a, b) in after.atoms.iter().zip(&before.atoms) {
                assert_eq!((&a.element, a.pos, a.charge), (&b.element, b.pos, b.charge));
            }
        }
        // The generated names `resolve_fragment` also understands.
        for name in ["benzene", "ring3", "ring6", "ring12"] {
            let before = config.resolve_fragment(name).expect("name resolves");
            let after = resolve_label(&config, name).expect("name still resolves");
            assert_eq!(after.atoms.len(), before.atoms.len(), "{name}");
        }
    }

    // --- Condensed formulas ---

    /// The molecule a spec such as `"C0=O1 C0-O2"` spells: atoms named element + index, joined
    /// by `-`, `=` or `#`. Atom 0 is the attachment atom.
    fn graph(spec: &str) -> Molecule {
        let mut mol = Molecule::default();
        let mut ids: std::collections::BTreeMap<String, u32> = Default::default();
        let mut atom = |mol: &mut Molecule, name: &str| {
            let element = name.trim_end_matches(|c: char| c.is_ascii_digit()).to_string();
            *ids.entry(name.to_string()).or_insert_with(|| mol.add_atom(element, [0.0, 0.0], 0))
        };
        for part in spec.split_whitespace() {
            match part.find(['-', '=', '#']) {
                None => {
                    atom(&mut mol, part);
                }
                Some(at) => {
                    let order = match &part[at..=at] {
                        "=" => BondOrder::Double,
                        "#" => BondOrder::Triple,
                        _ => BondOrder::Single,
                    };
                    let (a, b) = (atom(&mut mol, &part[..at]), atom(&mut mol, &part[at + 1..]));
                    mol.add_bond(a, b, order);
                }
            }
        }
        mol
    }

    /// `frag` without the hydrogens a fragment such as `OH` carries as atoms, and the index its
    /// attachment atom has in the result.
    fn heavy(frag: &Fragment) -> (Molecule, u32) {
        let mut mol = Molecule::default();
        let ids: Vec<Option<u32>> = frag
            .atoms
            .iter()
            .map(|a| (a.element != "H").then(|| mol.add_atom(a.element.clone(), a.pos, a.charge)))
            .collect();
        for b in &frag.bonds {
            if let (Some(a), Some(c)) = (ids[b.begin], ids[b.end]) {
                mol.add_bond(a, c, b.order.clone());
            }
        }
        (mol, ids[frag.attach_idx].expect("the attachment atom is no hydrogen"))
    }

    /// Assert that `label` reads as `spec`, attached through the spec's atom 0.
    #[track_caller]
    fn reads_on(label: &str, bonds: Option<i16>, spec: &str) {
        let frag = resolve_label_on(&cfg(), label, bonds).unwrap_or_else(|| panic!("{label} has a reading"));
        let (got, attach) = heavy(&frag);
        let want = graph(spec);
        assert!(
            is_isomorphic(&got, &want),
            "{label} read as {}, want {spec}",
            crate::molecule::smiles::to_smiles(&got),
        );
        let root = &want.atoms[0];
        let at = got.atom_by_id(attach).unwrap();
        assert_eq!(at.element, root.element, "{label}: attachment atom");
        assert_eq!(got.bond_order_sum(attach), want.bond_order_sum(root.id), "{label}: bonds of the attachment atom",);
        // Nothing may be lost to `insert_fragment`'s snap radius.
        for (i, a) in frag.atoms.iter().enumerate() {
            for b in &frag.atoms[i + 1..] {
                let d = (a.pos[0] - b.pos[0]).hypot(a.pos[1] - b.pos[1]);
                assert!(d > Molecule::SNAP_RADIUS, "{label}: two atoms {d:.2} apart");
            }
        }
        for b in &frag.bonds {
            let (p, q) = (frag.atoms[b.begin].pos, frag.atoms[b.end].pos);
            let d = (p[0] - q[0]).hypot(p[1] - q[1]);
            assert!((d - 1.5).abs() < 0.05, "{label}: a bond {d:.2} long");
        }
    }

    #[track_caller]
    fn reads(label: &str, spec: &str) {
        reads_on(label, None, spec);
        reads_on(label, Some(1), spec);
    }

    const PH: &str = "C1-C2 C2=C3 C3-C4 C4=C5 C5-C6 C6=C1";

    /// `CN`, `CHO` and `COOH` read with their multiple bonds, not as single-bonded chains.
    #[test]
    fn cn_cho_and_cooh_are_not_single_bonded_chains() {
        reads("CN", "C0#N1");
        reads("CHO", "C0=O1");
        reads("COOH", "C0=O1 C0-O2");
        reads("CO2H", "C0=O1 C0-O2");
        // With the markup the label editor accepts for a subscript.
        reads("CO_2H", "C0=O1 C0-O2");
    }

    /// Bond orders and branches come from the valences: a carbon keeps its four bonds, an
    /// oxygen its two, whatever the label makes of them.
    #[test]
    fn condensed_formulas_read_with_the_bonds_their_valences_demand() {
        for (label, spec) in [
            ("CH3", "C0"),
            ("CH2CH3", "C0-C1"),
            ("CCl3", "C0-Cl1 C0-Cl2 C0-Cl3"),
            ("CHCl2", "C0-Cl1 C0-Cl2"),
            ("CD3", "C0-D1 C0-D2 C0-D3"),
            ("CH2OH", "C0-O1"),
            ("CH2OMe", "C0-O1 O1-C2"),
            ("OCH3", "O0-C1"),
            ("OCF3", "O0-C1 C1-F2 C1-F3 C1-F4"),
            ("CO2Et", "C0=O1 C0-O2 O2-C3 C3-C4"),
            ("COOMe", "C0=O1 C0-O2 O2-C3"),
            ("COOEt", "C0=O1 C0-O2 O2-C3 C3-C4"),
            ("COOtBu", "C0=O1 C0-O2 O2-C3 C3-C4 C3-C5 C3-C6"),
            ("COMe", "C0=O1 C0-C2"),
            ("COCl", "C0=O1 C0-Cl2"),
            ("CONH2", "C0=O1 C0-N2"),
            ("CONMe2", "C0=O1 C0-N2 N2-C3 N2-C4"),
            ("OAc", "O0-C1 C1=O2 C1-C3"),
            ("OCOMe", "O0-C1 C1=O2 C1-C3"),
            ("NMe2", "N0-C1 N0-C2"),
            ("NEt2", "N0-C1 C1-C2 N0-C3 C3-C4"),
            ("NHMe", "N0-C1"),
            ("NHAc", "N0-C1 C1=O2 C1-C3"),
            ("NHCOMe", "N0-C1 C1=O2 C1-C3"),
            ("NHBoc", "N0-C1 C1=O2 C1-O3 O3-C4 C4-C5 C4-C6 C4-C7"),
            ("NCO", "N0=C1 C1=O2"),
            ("NCS", "N0=C1 C1=S2"),
            ("SCN", "S0-C1 C1#N2"),
            ("SMe", "S0-C1"),
            ("SSMe", "S0-S1 S1-C2"),
            ("SOMe", "S0=O1 S0-C2"),
            ("SO2Me", "S0=O1 S0=O2 S0-C3"),
            ("SO2NH2", "S0=O1 S0=O2 S0-N3"),
            ("SO3H", "S0=O1 S0=O2 S0-O3"),
            ("OMs", "O0-S1 S1=O2 S1=O3 S1-C4"),
            ("OSO2Me", "O0-S1 S1=O2 S1=O3 S1-C4"),
            ("OTf", "O0-S1 S1=O2 S1=O3 S1-C4 C4-F5 C4-F6 C4-F7"),
            ("SiMe3", "Si0-C1 Si0-C2 Si0-C3"),
            ("OSiMe3", "O0-Si1 Si1-C2 Si1-C3 Si1-C4"),
            ("OTMS", "O0-Si1 Si1-C2 Si1-C3 Si1-C4"),
            ("OtBu", "O0-C1 C1-C2 C1-C3 C1-C4"),
            ("CCH", "C0#C1"),
            ("CHCH2", "C0=C1"),
            ("CH2CHCH2", "C0-C1 C1=C2"),
            ("CH2CN", "C0-C1 C1#N2"),
            ("CH2CO2Et", "C0-C1 C1=O2 C1-O3 O3-C4 C4-C5"),
            ("PPh2", &format!("P0-C1 {PH} P0-C7 C7-C8 C8=C9 C9-C10 C10=C11 C11-C12 C12=C7")),
            ("POPh2", &format!("P0=O20 P0-C1 {PH} P0-C7 C7-C8 C8=C9 C9-C10 C10=C11 C11-C12 C12=C7")),
            ("CH2Ph", &format!("C0-C1 {PH}")),
            ("OCH2Ph", &format!("O0-C7 C7-C1 {PH}")),
            ("OPh", &format!("O0-C1 {PH}")),
        ] {
            reads(label, spec);
        }
    }

    /// A parenthesised group hangs as a whole from the atom it is attached to.
    #[test]
    fn parenthesised_groups_branch() {
        reads("CH(CH3)2", "C0-C1 C0-C2");
        reads("C(CH3)3", "C0-C1 C0-C2 C0-C3");
        reads("N(CH3)2", "N0-C1 N0-C2");
        reads("B(OH)2", "B0-O1 B0-O2");
        reads("C(O)Me", "C0=O1 C0-C2");
        reads("OC(O)Me", "O0-C1 C1=O2 C1-C3");
        reads("PO(OEt)2", "P0=O1 P0-O2 O2-C3 C3-C4 P0-O5 O5-C6 C6-C7");
        reads("P(O)(OEt)2", "P0=O1 P0-O2 O2-C3 C3-C4 P0-O5 O5-C6 C6-C7");
        reads("Si(iPr)3", "Si0-C1 C1-C2 C1-C3 Si0-C4 C4-C5 C4-C6 Si0-C7 C7-C8 C7-C9");
        for label in ["C(CH3", "CCH3)", "C()", "(CH3)2", "CH((CH3))2"] {
            assert!(resolve_label(&cfg(), label).is_none(), "{label:?} must not expand");
        }
    }

    /// Common abbreviations are built in, each attached through the atom its name implies.
    #[test]
    fn the_common_abbreviations_are_built_in() {
        let ring = |first: usize| {
            let c = |k: usize| format!("C{}", first + k);
            (0..6)
                .map(|k| format!("{}{}{}", c(k), if k % 2 == 0 { "-" } else { "=" }, c((k + 1) % 6)))
                .collect::<Vec<_>>()
                .join(" ")
        };
        for (label, spec) in [
            ("Pr", "C0-C1 C1-C2".to_string()),
            ("iPr", "C0-C1 C0-C2".to_string()),
            ("Bu", "C0-C1 C1-C2 C2-C3".to_string()),
            ("iBu", "C0-C1 C1-C2 C1-C3".to_string()),
            ("sBu", "C0-C1 C1-C2 C0-C3".to_string()),
            ("tBu", "C0-C1 C0-C2 C0-C3".to_string()),
            ("Cy", "C0-C1 C1-C2 C2-C3 C3-C4 C4-C5 C5-C0".to_string()),
            ("Bn", format!("C0-C10 {}", ring(10))),
            ("Bz", format!("C0=O1 C0-C10 {}", ring(10))),
            ("PMB", format!("C0-C10 {} C13-O2 O2-C3", ring(10))),
            ("Tr", format!("C0-C10 {} C0-C20 {} C0-C30 {}", ring(10), ring(20), ring(30))),
            ("Piv", "C0=O1 C0-C2 C2-C3 C2-C4 C2-C5".to_string()),
            ("Ms", "S0=O1 S0=O2 S0-C3".to_string()),
            ("Tf", "S0=O1 S0=O2 S0-C3 C3-F4 C3-F5 C3-F6".to_string()),
            ("Ts", format!("S0=O1 S0=O2 S0-C10 {} C13-C3", ring(10))),
            ("TES", "Si0-C1 C1-C2 Si0-C3 C3-C4 Si0-C5 C5-C6".to_string()),
            ("TIPS", "Si0-C1 C1-C2 C1-C3 Si0-C4 C4-C5 C4-C6 Si0-C7 C7-C8 C7-C9".to_string()),
            ("TBDPS", format!("Si0-C1 C1-C2 C1-C3 C1-C4 Si0-C10 {} Si0-C20 {}", ring(10), ring(20))),
            (
                "Fmoc",
                // C(=O)–O–CH2–C9 of fluorene: C9, C9a, C4a, C4b, C8a and the two benzo rings.
                "C0=O1 C0-O2 O2-C3 C3-C9 C9-C10 C10-C11 C11-C12 C12-C13 C13-C9 \
                 C10=C20 C20-C21 C21=C22 C22-C23 C23=C11 C12=C30 C30-C31 C31=C32 C32-C33 C33=C13"
                    .to_string(),
            ),
            ("BPin", "B0-O1 O1-C2 C2-C3 C3-O4 O4-B0 C2-C5 C2-C6 C3-C7 C3-C8".to_string()),
        ] {
            let exact = cfg().resolve_fragment(label).unwrap_or_else(|| panic!("{label} is built in"));
            assert_eq!(exact.attach_idx, 0, "{label}");
            reads(label, &spec);
        }
        // Groups hung from a heteroatom, as they are mostly written.
        reads("OTs", &format!("O0-S1 S1=O2 S1=O3 S1-C10 {} C13-C4", ring(10)));
        reads("OBn", &format!("O0-C1 C1-C10 {}", ring(10)));
        reads("OBz", &format!("O0-C1 C1=O2 C1-C10 {}", ring(10)));
        reads("NHTs", &format!("N0-S1 S1=O2 S1=O3 S1-C10 {} C13-C4", ring(10)));
        reads("OTBS", "O0-Si1 Si1-C2 Si1-C3 Si1-C4 C4-C5 C4-C6 C4-C7");
        reads("OTIPS", "O0-Si1 Si1-C2 C2-C3 C2-C4 Si1-C5 C5-C6 C5-C7 Si1-C8 C8-C9 C8-C10");
        reads("NBn2", &format!("N0-C1 C1-C10 {} N0-C2 C2-C20 {}", ring(10), ring(20)));
    }

    /// Other spellings of a built-in name, alone and inside a formula.
    #[test]
    fn other_spellings_resolve_to_the_same_fragment() {
        for (spelled, name) in [
            ("t-Bu", "tBu"),
            ("t\u{2011}Bu", "tBu"),
            ("//t//Bu", "tBu"),
            ("i-Pr", "iPr"),
            ("n-Bu", "Bu"),
            ("nBu", "Bu"),
            ("n-Pr", "Pr"),
            ("s-Bu", "sBu"),
            ("i-Bu", "iBu"),
            ("Bpin", "BPin"),
            ("TBDMS", "TBS"),
            ("C6H5", "Ph"),
            ("SiMe3", "TMS"),
            ("Ot-Bu", "OtBu"),
            ("OTBDMS", "OTBS"),
            ("CO2t-Bu", "COOtBu"),
        ] {
            let a = resolve_label(&cfg(), spelled).unwrap_or_else(|| panic!("{spelled} has a reading"));
            let b = resolve_label(&cfg(), name).unwrap_or_else(|| panic!("{name} has a reading"));
            assert!(is_isomorphic(&a.to_molecule(), &b.to_molecule()), "{spelled} is {name}");
            assert_eq!(a.atoms[a.attach_idx].element, b.atoms[b.attach_idx].element, "{spelled}");
        }
        // A fragment the user saved under such a spelling is the one found.
        let mut config = cfg();
        config.fragments.push(lone_atom_def("t-Bu"));
        assert_eq!(resolve_label(&config, "t-Bu").unwrap().atoms.len(), 1);
    }

    /// A label typed the way it is drawn on the left of a structure reads as its mirror image.
    #[test]
    fn a_label_written_toward_the_left_reads_reversed() {
        for (reversed, forward) in [
            ("HOOC", "COOH"),
            ("HO2C", "CO2H"),
            ("NC", "CN"),
            ("O2N", "NO2"),
            ("MeO", "OMe"),
            ("HO", "OH"),
            ("H2N", "NH2"),
            ("H3C", "CH3"),
            ("F3C", "CF3"),
            ("Cl3C", "CCl3"),
            ("EtO2C", "CO2Et"),
            ("MeO2C", "CO2Me"),
            ("HOH2C", "CH2OH"),
            ("Me2N", "NMe2"),
            ("Me3Si", "SiMe3"),
            ("BocHN", "NHBoc"),
            ("AcO", "OAc"),
            ("TsO", "OTs"),
            ("tBuO", "OtBu"),
            ("(CH3)2N", "N(CH3)2"),
        ] {
            let a = resolve_label_on(&cfg(), reversed, Some(1)).unwrap_or_else(|| panic!("{reversed} has a reading"));
            let b = resolve_label_on(&cfg(), forward, Some(1)).unwrap();
            assert!(is_isomorphic(&a.to_molecule(), &b.to_molecule()), "{reversed} is {forward}");
            assert_eq!(a.atoms[a.attach_idx].element, b.atoms[b.attach_idx].element, "{reversed}");
        }
        // A label that reads as written is not turned round: both of these are anisole, the
        // first attached through its methyl carbon.
        let chain = resolve_label(&cfg(), "MeOPh").unwrap();
        assert_eq!(chain.atoms.len(), 8);
        // Only a label that then starts with an element is read backwards.
        for label in ["AcOMe", "ClAc"] {
            assert!(resolve_label(&cfg(), label).is_none(), "{label:?} must not expand");
        }
    }

    /// The first atom of a formula keeps exactly the valences the labelled atom's bonds take.
    #[test]
    fn a_formula_must_fit_the_bonds_of_its_atom() {
        // `CO` between two atoms is a ketone carbon; at a chain end it would be an aldehyde,
        // which is not what it says.
        reads_on("CO", Some(2), "C0=O1");
        assert!(resolve_label_on(&cfg(), "CO", Some(1)).is_none());
        reads_on("NMe", Some(2), "N0-C1");
        assert!(resolve_label_on(&cfg(), "NMe", Some(1)).is_none());
        reads_on("COH", Some(3), "C0-O1");
        assert!(resolve_label_on(&cfg(), "COH", Some(1)).is_none());
        reads_on("CH2", Some(2), "C0");
        reads_on("SO2", Some(2), "S0=O1 S0=O2");
        assert!(resolve_label_on(&cfg(), "CH3", Some(2)).is_none());
        assert!(resolve_label_on(&cfg(), "CN", Some(2)).is_none());
        // The same label reads differently where the atom's bonds leave only the other reading:
        // a carbon with three bonds labelled `COMe` carries a methoxy group.
        reads_on("COMe", Some(1), "C0=O1 C0-C2");
        reads_on("COMe", Some(3), "C0-O1 O1-C2");
        // An atom with no bonds yet takes the group as if it had one.
        reads_on("CO2Et", Some(0), "C0=O1 C0-O2 O2-C3 C3-C4");
    }

    /// Nothing is expanded on a guess. Each of these splits into names, and none has a reading
    /// in which every valence comes out exact.
    #[test]
    fn a_label_whose_valences_do_not_come_out_is_left_alone() {
        for label in [
            // No way to bond these as written (a nitrile cannot be entered at N, …).
            "CC", "CCC", "OO", "NN", "CF4", "OMe2", "NMe3", "CH5", "OH2", "ClMe", "CON",
            // Charged groups are not spelled by a neutral formula.
            "CO2", "SO3", "PPh3",
            // A formula of a compound, not a group: more than one first atom, or none left over.
            "H2O", "K2CO3", "CH4", "Me2", "O2",
            // A group with one point of attachment ends its branch; nothing continues from it.
            "AcCl", "TsCl", "MsCl", "BnBr", "BocOMe", "TMSCl", "MeOHMe", "MeNH2Me",
            // Hydrogens are counted, never passed through.
            "MeHMe", "DDP", "NHH", "LiAlH4", "NaBH4",
            // Case is not relaxed for a label that reads as elements.
            "BN", "BOC", "PH3", "CO2ET",
        ] {
            for bonds in [None, Some(0), Some(1)] {
                assert!(
                    resolve_label_on(&cfg(), label, bonds).is_none(),
                    "{label:?} must not expand (bonds {bonds:?})",
                );
            }
        }
    }

    /// Elements with no standard valence bond singly.
    #[test]
    fn metals_keep_their_single_bonds() {
        let nah = resolve_label_on(&cfg(), "NaH", Some(0)).unwrap();
        assert!(is_isomorphic(&nah.to_molecule(), &graph("Na0-H1")));
        reads_on("NaOMe", Some(0), "Na0-O1 O1-C2");
        reads_on("NaOEt", Some(0), "Na0-O1 O1-C2 C2-C3");
        reads_on("SnBu3", Some(1), "Sn0-C1 C1-C2 C2-C3 C3-C4 Sn0-C5 C5-C6 C6-C7 C7-C8 Sn0-C9 C9-C10 C10-C11 C11-C12");
        let hcl = resolve_label_on(&cfg(), "HCl", Some(0)).unwrap();
        assert!(is_isomorphic(&hcl.to_molecule(), &graph("H0-Cl1")));
        assert!(resolve_label_on(&cfg(), "HCl", Some(1)).is_none(), "HCl is no substituent");
        assert!(resolve_label(&cfg(), "SeO2").is_none(), "no double bond to an unknown valence");
    }

    /// A name matches whatever its case only when the label has no other reading at all and the
    /// name is the only one it could be.
    #[test]
    fn case_is_relaxed_only_where_nothing_else_reads() {
        for (typed, name) in [
            ("ph", "Ph"),
            ("me", "Me"),
            ("boc", "Boc"),
            ("tbs", "TBS"),
            ("bn", "Bn"),
            ("bpin", "BPin"),
            ("tbu", "tBu"),
            ("OME", "OMe"),
            ("Benzene", "benzene"),
        ] {
            let a = resolve_label(&cfg(), typed).unwrap_or_else(|| panic!("{typed} has a reading"));
            let b = cfg().resolve_fragment(name).unwrap();
            assert!(is_isomorphic(&a.to_molecule(), &b.to_molecule()), "{typed} is {name}");
        }
        // These read as element symbols, so they are never a name in another case: cobalt,
        // nobelium and copernicium stay atoms, `PH` a phosphorus with a hydrogen.
        for label in ["Co", "No", "Cn", "Cs", "Hf", "Os", "Nb"] {
            assert!(resolve_label(&cfg(), label).is_none(), "{label:?} is an element");
        }
        for label in ["co", "cn", "no", "qq"] {
            assert!(resolve_label(&cfg(), label).is_none(), "{label:?} is no name");
        }
        assert_eq!(resolve_label_on(&cfg(), "PH", Some(2)).unwrap().atoms.len(), 1);
        assert!(resolve_label_on(&cfg(), "PH", Some(1)).is_none(), "PH is not Ph");
        // Two names that differ only in case leave the label unread.
        let mut config = cfg();
        config.fragments.push(lone_atom_def("PH"));
        config.fragments.retain(|f| f.name != "PH2");
        assert!(resolve_label(&config, "ph").is_none());
    }

    /// A long or deeply ambiguous label is given up on, not searched without end.
    #[test]
    fn hopeless_labels_are_given_up_quickly() {
        let start = std::time::Instant::now();
        for label in ["CO".repeat(30), "C".repeat(64), "(C".repeat(30), "CoCOCNOMe".repeat(7), "Na".repeat(5_000)] {
            let _ = resolve_label(&cfg(), &label);
        }
        assert!(start.elapsed() < std::time::Duration::from_secs(10), "{:?}", start.elapsed());
    }
}
