//! Reading a SMILES string into a [`Molecule`].
//!
//! [`parse`] accepts the part of [OpenSMILES](http://opensmiles.org/opensmiles.html) that real
//! data is written in: the organic subset, bracket atoms with isotope, charge and an explicit
//! hydrogen count, lower-case aromatic atoms, ring-closure bonds (`%nn` included), dot-separated
//! components, the wildcard `*`, tetrahedral `@`/`@@`, double-bond geometry `/` and `\`, and
//! reaction atom maps (`[C:12]`).
//!
//! A [`Molecule`] is a *drawing*, so it has nowhere to put most of that: no aromatic flag (the
//! editor keeps rings in Kekulé form), no isotope outside the `D`/`T` labels, no atom map and no
//! stereo that is not a wedge on 2D coordinates. Everything the string said therefore comes back
//! beside the molecule in [`Parsed`], indexed by the atom's position in the string, and the
//! molecule itself is the plain chemical graph:
//!
//! - **Aromatic rings are kekulised** (maximum matching over the atoms that still want a double
//!   bond, the same blossom search a ring press uses). A system with no perfect matching —
//!   `c1ccc1`, a mis-typed ring — is [`SmilesError::Kekulization`] rather than a wrong molecule.
//! - **Hydrogens a bracket atom states** become atoms of their own, marked
//!   [`group_h`](crate::molecule::Atom::group_h) so they are drawn as part of the label.
//!   Hydrogens the organic subset only implies are left to be inferred, as a drawn structure
//!   leaves them; [`Parsed::total_h`] has the count either way.
//! - **`[2H]` and `[3H]` are the element labels `D` and `T`**, which is how the editor spells
//!   them and how [`to_smiles`](super::to_smiles) writes them back.
//! - **Atoms are laid out in a line.** [`parse_laid_out`] runs the 2D clean-up over the result
//!   instead, for a molecule that is going to be shown.
//!
//! Nothing here reads a *reaction* SMILES (`a>b>c`): split it on `>` first.

use super::{ELEMENT_SYMBOLS, smiles_implicit_h};
use crate::molecule::kekule::{NONE, augment};
use crate::molecule::{BondOrder, Molecule, charged_valence};
use std::collections::HashMap;
use std::fmt;

/// A tetrahedral centre's sense, as written: `@` is anticlockwise, `@@` clockwise, both seen
/// looking from the first neighbour towards the atom.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Chirality {
    /// `@`
    AntiClockwise,
    /// `@@`
    Clockwise,
}

/// Which way a `/` or `\` bond leans, written from the atom before it to the atom after it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    /// `/`
    Up,
    /// `\`
    Down,
}

/// A `/` or `\` bond: the two atoms' positions in the string, in the order the string wrote
/// them, and the lean. Double-bond geometry is the pair of these around the double bond.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DirectedBond {
    pub from: usize,
    pub to: usize,
    pub direction: Direction,
}

/// What a SMILES string said, as [`parse`] read it.
///
/// Every `Vec` but [`directions`](Self::directions) has one entry per atom of the string, in the
/// order the string wrote them; [`atom_ids`](Self::atom_ids) gives that atom's id in
/// [`mol`](Self::mol). Hydrogens the parser materialised are *not* in these vectors: they are
/// atoms of the molecule only.
#[derive(Debug, Clone, PartialEq)]
pub struct Parsed {
    /// The chemical graph: aromatic rings kekulised, stated hydrogens as atoms, no stereo.
    pub mol: Molecule,
    /// Atom id in [`mol`](Self::mol) of each atom of the string.
    pub atom_ids: Vec<u32>,
    /// Whether the atom was written lower-case (or in brackets as a lower-case symbol).
    pub aromatic: Vec<bool>,
    /// The isotope a bracket atom stated, if any. `D` and `T` carry 2 and 3.
    pub isotopes: Vec<Option<u16>>,
    /// The atom map of `[C:12]`, which a reaction template matches on.
    pub map_numbers: Vec<Option<u16>>,
    /// The hydrogen count a bracket atom stated — `Some(0)` for a bracket atom that stated none,
    /// since brackets imply no hydrogen — and `None` for an organic-subset atom, whose count is
    /// inferred.
    pub explicit_h: Vec<Option<u32>>,
    /// Hydrogens on the atom however they arrived, stated or inferred.
    pub total_h: Vec<u32>,
    /// The tetrahedral sense of `@`/`@@`, for the atoms that carried one.
    pub tetrahedral: Vec<Option<Chirality>>,
    /// The `/` and `\` bonds, in the order the string wrote them.
    pub directions: Vec<DirectedBond>,
}

/// Why a string is not a molecule. The position is a byte offset into the string.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SmilesError {
    /// The string holds no atom.
    Empty,
    /// A character that may not stand there.
    Unexpected { position: usize, found: char },
    /// A `[` with no `]`.
    UnterminatedBracket { position: usize },
    /// A bracket atom whose symbol is no element.
    UnknownElement { position: usize, symbol: String },
    /// Bracket syntax this reader does not accept (`@TH1`, `@OH3`, a `[C@H]` variant it cannot
    /// place), kept out rather than read as something else.
    Unsupported { position: usize, what: String },
    /// A ring-closure digit before any atom, or a `)` with no `(`.
    Misplaced { position: usize, what: String },
    /// A ring-closure number that was opened and never closed.
    UnclosedRingBond { number: u16 },
    /// The two ends of a ring closure asked for different bond orders.
    RingBondOrderMismatch { number: u16 },
    /// The same pair of atoms was bonded twice (a ring closure onto a neighbour).
    DuplicateBond { number: u16 },
    /// An aromatic system with no Kekulé structure: no way to give every atom that wants a
    /// double bond one. `atoms` are the positions in the string of the atoms left over.
    Kekulization { atoms: Vec<usize> },
}

impl fmt::Display for SmilesError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => write!(f, "the string holds no atom"),
            Self::Unexpected { position, found } => write!(f, "unexpected {found:?} at byte {position}"),
            Self::UnterminatedBracket { position } => write!(f, "unterminated bracket atom at byte {position}"),
            Self::UnknownElement { position, symbol } => {
                write!(f, "{symbol:?} at byte {position} is no element")
            }
            Self::Unsupported { position, what } => write!(f, "unsupported {what} at byte {position}"),
            Self::Misplaced { position, what } => write!(f, "{what} at byte {position}"),
            Self::UnclosedRingBond { number } => write!(f, "ring bond {number} was never closed"),
            Self::RingBondOrderMismatch { number } => {
                write!(f, "the two ends of ring bond {number} ask for different bond orders")
            }
            Self::DuplicateBond { number } => write!(f, "ring bond {number} bonds a pair that is bonded already"),
            Self::Kekulization { atoms } => {
                write!(f, "no Kekulé structure for the aromatic system at atom(s) {atoms:?}")
            }
        }
    }
}

impl std::error::Error for SmilesError {}

/// Read `s`, with the atoms laid out in a line (`x = 0, 1, 2, …`).
///
/// The layout is a placeholder: use [`parse_laid_out`] for a molecule that will be drawn, or run
/// [`cleanup_2d`](crate::molecule::cleanup::cleanup_2d) over `mol` yourself.
pub fn parse(s: &str) -> Result<Parsed, SmilesError> {
    let atoms_and_bonds = lex(s)?;
    build(atoms_and_bonds)
}

/// [`parse`], and then the 2D clean-up, so the molecule has sensible coordinates.
pub fn parse_laid_out(s: &str) -> Result<Parsed, SmilesError> {
    let mut parsed = parse(s)?;
    crate::molecule::cleanup::cleanup_2d(&mut parsed.mol);
    Ok(parsed)
}

// --- What the string says, before any chemistry ---

/// A bond as written: `Unspecified` is the bond a string leaves out, which is aromatic between
/// two aromatic atoms and single everywhere else.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RawOrder {
    Unspecified,
    Single,
    Double,
    Triple,
    Quadruple,
    Aromatic,
    Up,
    Down,
}

impl RawOrder {
    /// What the bond contributes to an atom's valence. An aromatic bond counts as one: the
    /// double bonds are what kekulisation adds on top.
    fn valence(self) -> i16 {
        match self {
            Self::Double => 2,
            Self::Triple => 3,
            Self::Quadruple => 4,
            _ => 1,
        }
    }

    fn drawn(self) -> BondOrder {
        match self {
            Self::Double => BondOrder::Double,
            Self::Triple => BondOrder::Triple,
            Self::Quadruple => BondOrder::Quadruple,
            _ => BondOrder::Single,
        }
    }
}

struct RawAtom {
    /// The element label a [`Molecule`] uses: `D`/`T` for hydrogen's isotopes, `*` for the
    /// wildcard.
    element: String,
    /// The symbol SMILES spelled it with, which is what the valence rules are keyed on.
    symbol: String,
    aromatic: bool,
    charge: i8,
    isotope: Option<u16>,
    explicit_h: Option<u32>,
    map: Option<u16>,
    chirality: Option<Chirality>,
}

struct RawBond {
    a: usize,
    b: usize,
    order: RawOrder,
}

struct Lexed {
    atoms: Vec<RawAtom>,
    bonds: Vec<RawBond>,
}

/// One open ring-closure number: the atom that opened it and the order it asked for.
struct OpenRing {
    atom: usize,
    order: RawOrder,
}

fn lex(s: &str) -> Result<Lexed, SmilesError> {
    let src = s.as_bytes();
    let mut atoms: Vec<RawAtom> = Vec::new();
    let mut bonds: Vec<RawBond> = Vec::new();
    let mut previous: Option<usize> = None;
    let mut pending: Option<RawOrder> = None;
    let mut branches: Vec<Option<usize>> = Vec::new();
    let mut open: HashMap<u16, OpenRing> = HashMap::new();

    let mut i = 0usize;
    while i < src.len() {
        let c = src[i] as char;

        if c == '[' {
            let Some(close) = src[i..].iter().position(|&b| b == b']').map(|k| i + k) else {
                return Err(SmilesError::UnterminatedBracket { position: i });
            };
            let atom = bracket_atom(&s[i + 1..close], i)?;
            attach(&mut bonds, &mut previous, &mut pending, atoms.len());
            atoms.push(atom);
            i = close + 1;
            continue;
        }

        if let Some(symbol) = organic_symbol(&src[i..]) {
            let aromatic = symbol.as_bytes()[0].is_ascii_lowercase();
            let element = capitalised(symbol);
            attach(&mut bonds, &mut previous, &mut pending, atoms.len());
            atoms.push(RawAtom {
                element,
                symbol: capitalised(symbol),
                aromatic,
                charge: 0,
                isotope: None,
                explicit_h: None,
                map: None,
                chirality: None,
            });
            i += symbol.len();
            continue;
        }

        match c {
            '*' => {
                attach(&mut bonds, &mut previous, &mut pending, atoms.len());
                atoms.push(RawAtom {
                    element: "*".to_string(),
                    symbol: "*".to_string(),
                    aromatic: false,
                    charge: 0,
                    isotope: None,
                    explicit_h: Some(0),
                    map: None,
                    chirality: None,
                });
            }
            '-' => pending = Some(RawOrder::Single),
            '=' => pending = Some(RawOrder::Double),
            '#' => pending = Some(RawOrder::Triple),
            '$' => pending = Some(RawOrder::Quadruple),
            ':' => pending = Some(RawOrder::Aromatic),
            '/' => pending = Some(RawOrder::Up),
            '\\' => pending = Some(RawOrder::Down),
            '(' => branches.push(previous),
            ')' => {
                previous = branches
                    .pop()
                    .ok_or_else(|| SmilesError::Misplaced { position: i, what: "')' with no '('".to_string() })?;
            }
            '.' => previous = None,
            '%' | '0'..='9' => {
                let (number, width) = ring_number(src, i)?;
                let here = previous.ok_or_else(|| SmilesError::Misplaced {
                    position: i,
                    what: "ring bond before any atom".to_string(),
                })?;
                close_or_open_ring(&mut open, &mut bonds, &mut pending, number, here)?;
                i += width;
                continue;
            }
            other => return Err(SmilesError::Unexpected { position: i, found: other }),
        }
        i += 1;
    }

    if let Some(&number) = open.keys().min() {
        return Err(SmilesError::UnclosedRingBond { number });
    }
    if atoms.is_empty() {
        return Err(SmilesError::Empty);
    }
    Ok(Lexed { atoms, bonds })
}

/// Bond the atom about to be pushed to the one before it, and make it the one before.
fn attach(bonds: &mut Vec<RawBond>, previous: &mut Option<usize>, pending: &mut Option<RawOrder>, next: usize) {
    if let Some(p) = *previous {
        bonds.push(RawBond { a: p, b: next, order: pending.take().unwrap_or(RawOrder::Unspecified) });
    }
    *pending = None;
    *previous = Some(next);
}

/// The ring-closure number at `i` and how many bytes it took: one digit, or three for `%nn`.
fn ring_number(src: &[u8], i: usize) -> Result<(u16, usize), SmilesError> {
    if src[i] != b'%' {
        return Ok(((src[i] - b'0') as u16, 1));
    }
    let digit = |k: usize| -> Result<u16, SmilesError> {
        src.get(k)
            .filter(|b| b.is_ascii_digit())
            .map(|b| (b - b'0') as u16)
            .ok_or(SmilesError::Unexpected { position: i, found: '%' })
    };
    Ok((digit(i + 1)? * 10 + digit(i + 2)?, 3))
}

fn close_or_open_ring(
    open: &mut HashMap<u16, OpenRing>,
    bonds: &mut Vec<RawBond>,
    pending: &mut Option<RawOrder>,
    number: u16,
    here: usize,
) -> Result<(), SmilesError> {
    let asked = pending.take().unwrap_or(RawOrder::Unspecified);
    match open.remove(&number) {
        Some(OpenRing { atom, order }) => {
            let order = match (order, asked) {
                (RawOrder::Unspecified, other) | (other, RawOrder::Unspecified) => other,
                // `/` and `\` lean the opposite way seen from the other end, so a pair that
                // disagrees there is the *same* bond, not a mismatch.
                (RawOrder::Up, RawOrder::Down) | (RawOrder::Down, RawOrder::Up) => RawOrder::Up,
                (a, b) if a == b => a,
                _ => return Err(SmilesError::RingBondOrderMismatch { number }),
            };
            if atom == here || bonds.iter().any(|b| (b.a == atom && b.b == here) || (b.a == here && b.b == atom)) {
                return Err(SmilesError::DuplicateBond { number });
            }
            bonds.push(RawBond { a: atom, b: here, order });
        }
        None => {
            open.insert(number, OpenRing { atom: here, order: asked });
        }
    }
    Ok(())
}

/// An organic-subset atom at the head of `rest`: two-letter symbols first, or `Cl` would be read
/// as a chlorine-less carbon.
fn organic_symbol(rest: &[u8]) -> Option<&'static str> {
    match rest.first()? {
        b'C' if rest.get(1) == Some(&b'l') => return Some("Cl"),
        b'B' if rest.get(1) == Some(&b'r') => return Some("Br"),
        _ => {}
    }
    match rest[0] {
        b'B' => Some("B"),
        b'C' => Some("C"),
        b'N' => Some("N"),
        b'O' => Some("O"),
        b'P' => Some("P"),
        b'S' => Some("S"),
        b'F' => Some("F"),
        b'I' => Some("I"),
        b'b' => Some("b"),
        b'c' => Some("c"),
        b'n' => Some("n"),
        b'o' => Some("o"),
        b'p' => Some("p"),
        b's' => Some("s"),
        _ => None,
    }
}

fn capitalised(symbol: &str) -> String {
    let mut c = symbol.chars();
    match c.next() {
        Some(first) => first.to_ascii_uppercase().to_string() + c.as_str(),
        None => String::new(),
    }
}

/// The inside of a `[...]`: `isotope? symbol chirality? H<count>? charge? (:map)?`.
fn bracket_atom(body: &str, position: usize) -> Result<RawAtom, SmilesError> {
    let b = body.as_bytes();
    let mut i = 0usize;

    let mut isotope: Option<u16> = None;
    while i < b.len() && b[i].is_ascii_digit() {
        isotope = Some(isotope.unwrap_or(0) * 10 + (b[i] - b'0') as u16);
        i += 1;
    }

    // The symbol: `*`, or one upper-case letter and, when the two together are an element, a
    // lower-case one — which is what tells `[Si]` from the `S` of `[SH-]`. A lower-case first
    // letter is an aromatic atom.
    let start = i;
    let (symbol, aromatic) = if b.get(i) == Some(&b'*') {
        i += 1;
        ("*".to_string(), false)
    } else if b.get(i).is_some_and(|c| c.is_ascii_lowercase()) {
        let two = body[i..].get(..2).unwrap_or("");
        let capitalised_two = capitalised(two);
        if two.len() == 2 && b[i + 1].is_ascii_lowercase() && ELEMENT_SYMBOLS.contains(&capitalised_two.as_str()) {
            i += 2;
            (two.to_string(), true)
        } else {
            i += 1;
            (body[start..i].to_string(), true)
        }
    } else if b.get(i).is_some_and(|c| c.is_ascii_uppercase()) {
        i += 1;
        if b.get(i).is_some_and(|c| c.is_ascii_lowercase()) && ELEMENT_SYMBOLS.contains(&&body[start..i + 1]) {
            i += 1;
        }
        (body[start..i].to_string(), false)
    } else {
        return Err(SmilesError::UnknownElement { position, symbol: body.to_string() });
    };

    let element_symbol = capitalised(&symbol);
    if symbol != "*" && !ELEMENT_SYMBOLS.contains(&element_symbol.as_str()) {
        return Err(SmilesError::UnknownElement { position, symbol });
    }

    let mut chirality = None;
    if b.get(i) == Some(&b'@') {
        i += 1;
        if b.get(i) == Some(&b'@') {
            i += 1;
            chirality = Some(Chirality::Clockwise);
        } else if b.get(i).is_some_and(|c| c.is_ascii_uppercase())
            && b.get(i + 1).is_some_and(|c| c.is_ascii_uppercase())
        {
            // @TH1, @AL2, @SP1, @TB5, @OH9: a sense this reader cannot place on two axes. Two
            // upper-case letters, which is what tells a class from the `H` of `[C@H]`.
            return Err(SmilesError::Unsupported { position, what: format!("chirality class in [{body}]") });
        } else {
            chirality = Some(Chirality::AntiClockwise);
        }
    }

    let mut explicit_h = 0u32;
    if b.get(i) == Some(&b'H') {
        i += 1;
        let mut count = 0u32;
        let mut stated = false;
        while i < b.len() && b[i].is_ascii_digit() {
            count = count * 10 + (b[i] - b'0') as u32;
            stated = true;
            i += 1;
        }
        explicit_h = if stated { count } else { 1 };
    }

    let mut charge = 0i32;
    while let Some(&sign) = b.get(i).filter(|c| matches!(c, b'+' | b'-')) {
        i += 1;
        let step: i32 = if sign == b'+' { 1 } else { -1 };
        let mut count = 0i32;
        let mut stated = false;
        while i < b.len() && b[i].is_ascii_digit() {
            count = count * 10 + (b[i] - b'0') as i32;
            stated = true;
            i += 1;
        }
        // `+2` states the charge, `++` repeats the sign.
        charge += if stated { step * count } else { step };
    }

    let mut map = None;
    if b.get(i) == Some(&b':') {
        i += 1;
        let mut number = 0u16;
        while i < b.len() && b[i].is_ascii_digit() {
            number = number.saturating_mul(10).saturating_add((b[i] - b'0') as u16);
            i += 1;
        }
        map = Some(number);
    }

    if i != b.len() {
        return Err(SmilesError::Unsupported { position, what: format!("bracket atom [{body}]") });
    }

    // D and T are how the editor spells hydrogen's isotopes, and how `to_smiles` writes them.
    let element = match (element_symbol.as_str(), isotope) {
        ("H", Some(2)) => "D".to_string(),
        ("H", Some(3)) => "T".to_string(),
        _ => element_symbol.clone(),
    };

    Ok(RawAtom {
        element,
        symbol: element_symbol,
        aromatic,
        charge: charge.clamp(i8::MIN as i32, i8::MAX as i32) as i8,
        isotope,
        explicit_h: Some(explicit_h),
        map,
        chirality,
    })
}

// --- From what the string says to a molecule ---

fn build(lexed: Lexed) -> Result<Parsed, SmilesError> {
    let Lexed { atoms, mut bonds } = lexed;

    // A bond the string left out is aromatic exactly between two aromatic atoms.
    for bond in &mut bonds {
        if bond.order == RawOrder::Unspecified {
            bond.order =
                if atoms[bond.a].aromatic && atoms[bond.b].aromatic { RawOrder::Aromatic } else { RawOrder::Single };
        }
    }

    let sigma = valence_sums(&atoms, &bonds);
    let (total_h, wants_double) = hydrogens(&atoms, &sigma);
    let doubles = kekulise(&atoms, &bonds, &wants_double)?;

    let mut mol = Molecule::default();
    let atom_ids: Vec<u32> = atoms
        .iter()
        .enumerate()
        .map(|(k, a)| mol.add_atom(a.element.clone(), placeholder_position(k), a.charge))
        .collect();

    for (k, bond) in bonds.iter().enumerate() {
        let order = if doubles.contains(&k) { BondOrder::Double } else { bond.order.drawn() };
        mol.add_bond(atom_ids[bond.a], atom_ids[bond.b], order);
    }

    // Hydrogens the string stated become atoms, so the structure draws as `OH` / `NH₂` and so
    // `to_smiles` writes the same count back. Inferred ones stay inferred.
    for (k, atom) in atoms.iter().enumerate() {
        let Some(stated) = atom.explicit_h else { continue };
        if atom.element == "H" || atom.element == "D" || atom.element == "T" {
            continue;
        }
        for n in 0..stated {
            let [x, y] = placeholder_position(k);
            let id = mol.add_atom("H".to_string(), [x, y - (n as f32 + 1.0) * BOND], 0);
            if let Some(h) = mol.atoms.iter_mut().find(|a| a.id == id) {
                h.group_h = true;
            }
            mol.add_bond(atom_ids[k], id, BondOrder::Single);
        }
    }

    Ok(Parsed {
        mol,
        atom_ids,
        aromatic: atoms.iter().map(|a| a.aromatic).collect(),
        isotopes: atoms.iter().map(|a| a.isotope).collect(),
        map_numbers: atoms.iter().map(|a| a.map).collect(),
        explicit_h: atoms.iter().map(|a| a.explicit_h).collect(),
        total_h,
        tetrahedral: atoms.iter().map(|a| a.chirality).collect(),
        directions: bonds
            .iter()
            .filter_map(|b| match b.order {
                RawOrder::Up => Some(DirectedBond { from: b.a, to: b.b, direction: Direction::Up }),
                RawOrder::Down => Some(DirectedBond { from: b.a, to: b.b, direction: Direction::Down }),
                _ => None,
            })
            .collect(),
    })
}

/// The length the placeholder layout spaces atoms by: the editor's own bond length, so that a
/// parsed structure is already the right size next to a drawn one.
const BOND: f32 = crate::widget::DEFAULT_BOND_LENGTH;

/// Where the atom written `k`th goes before any clean-up: a zig-zag chain rather than a straight
/// line, because the clean-up relaxes from these coordinates and a perfectly collinear start is a
/// symmetric one, which no force breaks (a ring would stay a line).
fn placeholder_position(k: usize) -> [f32; 2] {
    [k as f32 * BOND * 0.866, if k.is_multiple_of(2) { 0.0 } else { BOND * 0.5 }]
}

/// What each atom's written bonds add up to, an aromatic bond counting as one.
fn valence_sums(atoms: &[RawAtom], bonds: &[RawBond]) -> Vec<i16> {
    let mut sigma = vec![0i16; atoms.len()];
    for bond in bonds {
        sigma[bond.a] += bond.order.valence();
        sigma[bond.b] += bond.order.valence();
    }
    sigma
}

/// The hydrogen count of every atom, and which aromatic atoms still want a double bond.
///
/// An aromatic atom's remaining valence is one double bond plus its hydrogens: a `c` with two
/// ring bonds has 4 − 2 = 2 left, so it takes the double bond and one hydrogen, while the `o`
/// of furan has 2 − 2 = 0 and takes neither. An atom that states its hydrogens (`[nH]`) spends
/// them first, and wants a double bond only if something is still left.
fn hydrogens(atoms: &[RawAtom], sigma: &[i16]) -> (Vec<u32>, Vec<bool>) {
    let mut total_h = vec![0u32; atoms.len()];
    let mut wants_double = vec![false; atoms.len()];

    for (k, atom) in atoms.iter().enumerate() {
        if !atom.aromatic {
            total_h[k] = match atom.explicit_h {
                Some(stated) => stated,
                None => smiles_implicit_h(&atom.symbol, sigma[k]),
            };
            continue;
        }
        let Some(valence) = charged_valence(&atom.symbol, atom.charge) else {
            total_h[k] = atom.explicit_h.unwrap_or(0);
            continue;
        };
        let left = valence - sigma[k] - atom.explicit_h.unwrap_or(0) as i16;
        wants_double[k] = left >= 1;
        total_h[k] = match atom.explicit_h {
            Some(stated) => stated,
            None => (left - 1).max(0) as u32,
        };
    }
    (total_h, wants_double)
}

/// Which bonds a Kekulé structure makes double: a maximum matching over the aromatic atoms that
/// [want a double bond](hydrogens), along the aromatic bonds between two of them.
///
/// Every such atom has to find a partner — one left over means the string describes no molecule
/// (`c1ccc1`), not a molecule with a radical.
fn kekulise(atoms: &[RawAtom], bonds: &[RawBond], wants_double: &[bool]) -> Result<Vec<usize>, SmilesError> {
    let places: Vec<usize> = (0..atoms.len()).filter(|&k| wants_double[k]).collect();
    if places.is_empty() {
        return Ok(Vec::new());
    }
    let index: HashMap<usize, usize> = places.iter().enumerate().map(|(i, &k)| (k, i)).collect();

    let mut adjacent = vec![Vec::new(); places.len()];
    let mut mate = vec![NONE; places.len()];
    // Bond index per pair of places, so the matching can be read back as bonds.
    let mut edges: HashMap<(usize, usize), usize> = HashMap::new();
    for (k, bond) in bonds.iter().enumerate() {
        if bond.order != RawOrder::Aromatic {
            continue;
        }
        let (Some(&i), Some(&j)) = (index.get(&bond.a), index.get(&bond.b)) else {
            continue;
        };
        adjacent[i].push(j);
        adjacent[j].push(i);
        edges.insert((i.min(j), i.max(j)), k);
    }

    for root in 0..places.len() {
        augment(&adjacent, &mut mate, root);
    }

    let left_over: Vec<usize> =
        places.iter().copied().enumerate().filter(|&(i, _)| mate[i] == NONE).map(|(_, k)| k).collect();
    if !left_over.is_empty() {
        return Err(SmilesError::Kekulization { atoms: left_over });
    }

    let mut doubles: Vec<usize> =
        mate.iter().enumerate().filter(|&(i, &j)| i < j).filter_map(|(i, &j)| edges.get(&(i, j)).copied()).collect();
    doubles.sort_unstable();
    Ok(doubles)
}

// --- Tests ---

#[cfg(test)]
mod tests {
    use super::*;
    use crate::molecule::smiles::to_smiles;
    use crate::testkit::all_fixtures;

    fn ok(s: &str) -> Parsed {
        parse(s).unwrap_or_else(|e| panic!("{s:?} should parse: {e}"))
    }

    fn doubles(p: &Parsed) -> usize {
        p.mol.bonds.iter().filter(|b| b.order == BondOrder::Double).count()
    }

    /// The heavy atoms of the string, hydrogens it stated not counted.
    fn heavy(p: &Parsed) -> usize {
        p.atom_ids.len()
    }

    // ── the organic subset ─────────────────────────────────────────────────────

    #[test]
    fn a_chain_carries_the_hydrogens_valence_implies() {
        let p = ok("CCO");
        assert_eq!(heavy(&p), 3);
        assert_eq!(p.total_h, vec![3, 2, 1]);
        assert_eq!(p.mol.bonds.len(), 2);
        assert!(p.aromatic.iter().all(|&a| !a));
    }

    #[test]
    fn bond_symbols_and_branches_and_components_are_read() {
        let p = ok("CC(=O)OC");
        assert_eq!(doubles(&p), 1);
        assert_eq!(p.total_h, vec![3, 0, 0, 0, 3]);

        let p = ok("C#N");
        assert_eq!(p.total_h, vec![1, 0]);

        let p = ok("CC.O");
        assert_eq!(heavy(&p), 3);
        assert_eq!(p.mol.bonds.len(), 1);
    }

    #[test]
    fn ring_closures_count_as_bonds_two_digit_ones_too() {
        let plain = ok("C1CCCCC1");
        assert_eq!(heavy(&plain), 6);
        assert_eq!(plain.mol.bonds.len(), 6);
        assert_eq!(plain.total_h, vec![2; 6]);

        let escaped = ok("C%10CCCCC%10");
        assert_eq!(to_smiles(&escaped.mol), to_smiles(&plain.mol));

        // An order written at either end of the closure reaches the bond.
        assert_eq!(doubles(&ok("C=1CCCCC1")), 1);
        assert_eq!(doubles(&ok("C1CCCCC=1")), 1);
    }

    // ── aromatics ──────────────────────────────────────────────────────────────

    #[test]
    fn benzene_comes_back_as_a_kekule_ring() {
        let p = ok("c1ccccc1");
        assert_eq!(heavy(&p), 6);
        assert_eq!(doubles(&p), 3);
        assert_eq!(p.total_h, vec![1; 6]);
        assert!(p.aromatic.iter().all(|&a| a));
        assert_eq!(to_smiles(&p.mol), to_smiles(&ok("C1=CC=CC=C1").mol));
    }

    #[test]
    fn a_heteroatom_takes_a_double_bond_only_when_its_valence_is_free() {
        // Pyridine's N has a lone pair and two ring bonds: it is part of the alternation.
        let pyridine = ok("c1ccncc1");
        assert_eq!(doubles(&pyridine), 3);
        assert_eq!(pyridine.total_h, vec![1, 1, 1, 0, 1, 1]);

        // Pyrrole's NH, furan's O and thiophene's S donate a pair instead, so the ring has two
        // double bonds over four carbons.
        for (s, h) in [("c1cc[nH]c1", 1), ("c1ccoc1", 0), ("c1ccsc1", 0)] {
            let p = ok(s);
            assert_eq!(doubles(&p), 2, "{s}");
            assert_eq!(p.total_h[3], h, "{s}");
        }
    }

    #[test]
    fn fused_and_substituted_systems_kekulise() {
        assert_eq!(doubles(&ok("c1ccc2ccccc2c1")), 5); // naphthalene
        assert_eq!(doubles(&ok("c1ccc2c(c1)ccc1ccccc12")), 7); // phenanthrene
        assert_eq!(doubles(&ok("c1ccccc1-c1ccccc1")), 6); // biphenyl
        assert_eq!(doubles(&ok("Cc1ccccc1")), 3); // toluene
        assert_eq!(doubles(&ok("c1cnc[nH]1")), 2); // imidazole
    }

    #[test]
    fn an_exocyclic_double_bond_spends_the_ring_atoms_valence() {
        // 2-pyridone: the carbonyl carbon and the NH are both out of the alternation, leaving
        // two ring double bonds plus the C=O.
        let p = ok("O=c1cccc[nH]1");
        assert_eq!(doubles(&p), 3);
        assert_eq!(p.total_h, vec![0, 0, 1, 1, 1, 1, 1]);
    }

    #[test]
    fn a_charged_aromatic_nitrogen_follows_its_charge() {
        // N-methylpyridinium: the N+ has four bonds' worth of valence, so it still alternates.
        let p = ok("C[n+]1ccccc1");
        assert_eq!(doubles(&p), 3);
        assert_eq!(p.total_h[1], 0);
    }

    #[test]
    fn a_ring_with_no_kekule_structure_is_an_error() {
        // An odd number of atoms wanting a partner cannot all find one.
        assert!(matches!(parse("c1cc1"), Err(SmilesError::Kekulization { .. })));
        assert!(matches!(parse("c1ccccc1c"), Err(SmilesError::Kekulization { .. })));
        // Cyclobutadiene is not aromatic, but it does have a Kekulé structure, and reading is
        // not the place that judges aromaticity.
        assert_eq!(doubles(&ok("c1ccc1")), 2);
    }

    // ── bracket atoms ──────────────────────────────────────────────────────────

    #[test]
    fn a_bracket_states_hydrogens_charge_isotope_and_map() {
        let p = ok("[NH4+]");
        assert_eq!(p.mol.atoms[0].charge, 1);
        assert_eq!(p.total_h, vec![4]);
        assert_eq!(p.explicit_h, vec![Some(4)]);
        // The stated hydrogens are atoms of their own, marked as part of the label.
        assert_eq!(p.mol.atoms.len(), 5);
        assert!(p.mol.atoms[1..].iter().all(|a| a.element == "H" && a.group_h));

        assert_eq!(ok("[O-]").mol.atoms[0].charge, -1);
        assert_eq!(ok("[Fe+3]").mol.atoms[0].charge, 3);
        assert_eq!(ok("[Fe+++]").mol.atoms[0].charge, 3);
        assert_eq!(ok("[13CH4]").isotopes, vec![Some(13)]);
        assert_eq!(ok("[Si](C)(C)C").total_h, vec![0, 3, 3, 3]);
        assert_eq!(ok("[C:1](=[O:2])[OH:3]").map_numbers, vec![Some(1), Some(2), Some(3)]);
    }

    #[test]
    fn hydrogen_isotopes_are_the_labels_the_editor_draws() {
        let p = ok("[2H]O[3H]");
        assert_eq!(p.mol.atoms[0].element, "D");
        assert_eq!(p.mol.atoms[2].element, "T");
        assert_eq!(p.isotopes, vec![Some(2), None, Some(3)]);
        // A bracket hydrogen is an atom, not a count on its neighbour.
        assert_eq!(p.mol.atoms.len(), 3);
        assert_eq!(p.total_h[1], 0);
    }

    #[test]
    fn the_wildcard_is_an_atom_with_nothing_said_about_it() {
        let p = ok("*CC");
        assert_eq!(p.mol.atoms[0].element, "*");
        assert_eq!(p.total_h, vec![0, 2, 3]);
    }

    // ── stereo, kept beside the molecule ───────────────────────────────────────

    #[test]
    fn stereo_is_recorded_rather_than_drawn() {
        let p = ok("N[C@@H](C)C(=O)O");
        assert_eq!(p.tetrahedral[1], Some(Chirality::Clockwise));
        assert_eq!(ok("N[C@H](C)C").tetrahedral[1], Some(Chirality::AntiClockwise));

        let p = ok("F/C=C/F");
        assert_eq!(
            p.directions,
            vec![
                DirectedBond { from: 0, to: 1, direction: Direction::Up },
                DirectedBond { from: 2, to: 3, direction: Direction::Up },
            ]
        );
        // A leaning bond is a single bond in the graph.
        assert_eq!(doubles(&p), 1);
        assert_eq!(p.mol.bonds.len(), 3);
    }

    // ── what is refused ────────────────────────────────────────────────────────

    #[test]
    fn a_broken_string_says_what_is_wrong_instead_of_panicking() {
        assert!(matches!(parse(""), Err(SmilesError::Empty)));
        assert!(matches!(parse("[C"), Err(SmilesError::UnterminatedBracket { position: 0 })));
        assert!(matches!(parse("[Xx]"), Err(SmilesError::UnknownElement { .. })));
        assert!(matches!(parse("[C@TH1]"), Err(SmilesError::Unsupported { .. })));
        assert!(matches!(parse("[CH3Q]"), Err(SmilesError::Unsupported { .. })));
        assert!(matches!(parse("C1CC"), Err(SmilesError::UnclosedRingBond { number: 1 })));
        assert!(matches!(parse("1CC"), Err(SmilesError::Misplaced { .. })));
        assert!(matches!(parse("CC)"), Err(SmilesError::Misplaced { .. })));
        assert!(matches!(parse("C&C"), Err(SmilesError::Unexpected { found: '&', .. })));
        assert!(matches!(parse("C11"), Err(SmilesError::DuplicateBond { number: 1 })));
        assert!(matches!(parse("C=1CCCCC#1"), Err(SmilesError::RingBondOrderMismatch { number: 1 })));
    }

    // ── against the writer ─────────────────────────────────────────────────────

    /// Everything [`to_smiles`] writes, this reads back as the molecule that wrote it: the
    /// string is a fixed point of write → read → write, hydrogen counts and all.
    #[test]
    fn every_fixture_reads_back_as_what_was_written() {
        for (name, m) in all_fixtures() {
            let s = to_smiles(&m);
            if s.is_empty() {
                continue;
            }
            let parsed = parse(&s).unwrap_or_else(|e| panic!("{name}: {s} did not read back: {e}"));
            assert_eq!(to_smiles(&parsed.mol), s, "{name}: {s} is not a fixed point");
        }
    }

    #[test]
    fn the_layout_pass_gives_the_atoms_room() {
        let p = parse_laid_out("c1ccccc1").expect("benzene");
        let flat = p.mol.atoms.iter().filter(|a| a.pos[1] == 0.0).count();
        assert!(flat < p.mol.atoms.len(), "the clean-up left every atom on one line");
    }
}
