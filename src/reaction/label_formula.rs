//! The formula an atom label spells when it names groups as well as elements: `Pd(OAc)2`,
//! `[(TMEDA)Zn(OH)(OTf)]3`. Unlike [`MolecularFormula::parse`] (arrow text, elements only), an
//! atom label stands for a compound, so its weight must come out even when it is written with
//! abbreviations.
//!
//! # Groups
//!
//! The abbreviations are [`FormulaGroup`]s. They are process-wide ([`set_fragments`])
//! because [`MolecularFormula::of`] is called with nothing but a molecule. Until the app sets
//! its own, they are the built-in fragments, counted as the substituent each expands into, down
//! to the labels a fragment holds itself (the three `OC12H25` of `TDP`).
//!
//! # Grammar
//!
//! ```text
//! label := part ( '·' part )*            an adduct or hydrate: CuSO4·5H2O
//! part  := [count] item+
//! item  := ( '(' item+ ')' | '[' item+ ']' | '{' item+ '}' | element | group ) [count]
//! ```
//!
//! Brackets nest in any mix, each closed by its own kind, else
//! [`LabelFormulaError::UnbalancedBrackets`]. Full-width forms (`（`, `３`, `・` for the dot)
//! read as their ASCII equivalents, as typed by an input method left in full-width mode.
//!
//! # Which reading wins
//!
//! A *unit* is a whole part, or everything inside one pair of brackets.
//!
//! Everything is matched exactly as written, case included: `tmeda` is a group only if a group
//! lists that spelling, and `Cod` is nothing.
//!
//! 1. A unit that is exactly a group's spelling is that group, even when its letters also
//!    spell elements (`Ni(COD)2` holds cyclooctadiene).
//! 2. Otherwise the unit is read token by token, the longest first (`Co` is cobalt, `CO` carbon
//!    and oxygen), a group before an element of the same length (`Pr` is propyl), backing off
//!    to a shorter token when the rest cannot be read. A group whose spelling reads as elements
//!    (`COD`) is no token, so `CH3COD` stays acetaldehyde-d.
//!
//! A label with no reading has no formula and no weight, never a partial one. When one unit of
//! an otherwise well-formed formula cannot be read, [`LabelFormulaError::UnknownGroup`] names it.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock, RwLock};

use super::formula::{
    ABBREVIATION_SYMBOLS, ABBREVIATIONS, MAX_GROUP_DEPTH, MolecularFormula, add, atomic_weight, counts_in, is_parsable,
};
use super::written_formula::has_metal;
use crate::config::{Config, FragmentDef};
use crate::label_chain::expanded::{Bonds, Expanded, Expansion, expanded};
use crate::label_chain::{Unexpanded, expansion_as_typed};
use crate::molecule::elements::{GROUP_LABELS, atomic_number};
use crate::molecule::{BondOrder, Molecule};
use crate::widget::rich_text::RichText;

/// An abbreviation a written formula may hold, and what it counts as.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FormulaGroup {
    /// The name as it is usually written: `Ph`, `dppf`, `Cp*`.
    pub name: String,
    /// Other spellings read as the same group (`t-Bu` for `tBu`, `COD` for `cod`). Names are
    /// matched exactly, so a spelling in another case counts only when it is listed.
    pub aliases: Vec<String>,
    /// The atoms the group stands for, as it is written in a compound: `OAc` is C2H3O2.
    pub formula: MolecularFormula,
    /// Given by its formula ([`FormulaGroup::written`]) rather than drawn as a fragment.
    pub written: bool,
}

impl FormulaGroup {
    /// A group given by its formula (elements only, as [`MolecularFormula::parse`] reads them):
    /// a ligand or a reagent with no structure to draw. `None` when the name cannot be written
    /// in a formula (see [`valid_name`]) or the formula does not read.
    pub fn written(name: &str, aliases: &[&str], formula: &str) -> Option<Self> {
        if !valid_name(name) || !aliases.iter().all(|a| valid_name(a)) {
            return None;
        }
        Some(Self {
            name: name.to_string(),
            aliases: aliases.iter().map(|a| a.to_string()).collect(),
            formula: MolecularFormula::parse(formula)?,
            written: true,
        })
    }
}

/// Whether `name` can be a group's name in a formula: not empty, starting with a letter, and
/// free of what the grammar itself uses (brackets, the adduct dot, spaces, markup).
pub fn valid_name(name: &str) -> bool {
    name.chars().next().is_some_and(|c| c.is_alphabetic())
        && !name
            .chars()
            .any(|c| is_open(c) || is_close(c) || is_adduct_dot(c) || c.is_whitespace() || "^_{}".contains(c))
}

/// The groups of `fragments`, for labels that name nothing but fragments: see
/// [`fragment_groups_with`].
pub fn fragment_groups(fragments: &[FragmentDef]) -> Vec<FormulaGroup> {
    fragment_groups_with(fragments, &[])
}

/// The groups the names of `fragments` stand for, under the other spellings Expand reads for the
/// built-in ones (`t-Bu`): the atoms Expand puts on a singly bonded atom, i.e. one hydrogen less
/// on the attachment atom (`Ph` is C6H5).
///
/// An atom of a fragment may itself be a label (the `TEG` of `TTP`): it counts as it does in a
/// drawing, by the other fragments and `others`. One that stands for nothing (`R`), or for a
/// fragment that holds this one, stays a symbol in the formula, which then has no weight; the
/// group is there all the same, so its name is not read as anything else.
///
/// A fragment named like an element is none, and neither is one whose name spells its own formula
/// (`OH`, `CF3`).
pub fn fragment_groups_with(fragments: &[FragmentDef], others: &[FormulaGroup]) -> Vec<FormulaGroup> {
    // What fragments count as, while they are not known: a symbol of their own (no label has it).
    let unknown = |k: usize| format!("\0{k}");
    let of_unknown = |symbol: &str| symbol.strip_prefix('\0').and_then(|k| k.parse::<usize>().ok());
    let is_element = |name: &str| atomic_number(name).is_some() && !GROUP_LABELS.contains(&name);
    let named = |k: usize, formula: MolecularFormula| FormulaGroup {
        name: fragments[k].name.clone(),
        aliases: Vec::new(),
        formula,
        written: false,
    };

    let own: Vec<usize> = (0..fragments.len())
        .filter(|&k| {
            !fragments[k].name.is_empty() && !is_element(&fragments[k].name) && fragments[k].validate().is_ok()
        })
        .collect();
    let symbol = |k: usize| named(k, MolecularFormula { counts: vec![(unknown(k), 1)] });
    let table = GroupTable::new(
        others.iter().cloned().chain(with_aliases(own.iter().map(|&k| symbol(k)))).collect(),
        fragments,
    );

    // Each fragment in the symbols of those it holds; then these, from the inside out.
    let mut formulas: Vec<Option<MolecularFormula>> = vec![None; fragments.len()];
    let mut waiting: Vec<(usize, MolecularFormula)> =
        own.iter().filter_map(|&k| Some((k, substituent(&fragments[k], &table)?))).collect();
    loop {
        let before = waiting.len();
        waiting.retain(|(k, formula)| {
            let mut counts = Counts::new();
            for (symbol, n) in &formula.counts {
                let inner = match of_unknown(symbol) {
                    None => Counts::from([(symbol.clone(), 1)]),
                    Some(inner) => match &formulas[inner] {
                        Some(f) => f.counts.iter().cloned().collect(),
                        None => return true,
                    },
                };
                if merge(&mut counts, inner, *n).is_err() {
                    return true;
                }
            }
            formulas[*k] = Some(MolecularFormula::from_counts(counts));
            false
        });
        if waiting.len() == before {
            break;
        }
    }
    // Those left hold themselves, or more than can be counted.
    for (k, _) in waiting {
        let name = &fragments[k].name;
        // (`Ts` is no tennessine.)
        let symbol = if atomic_weight(name).is_some() { format!("[{name}]") } else { name.clone() };
        formulas[k] = Some(MolecularFormula { counts: vec![(symbol, 1)] });
    }
    let groups = own.into_iter().filter_map(|k| Some(named(k, formulas[k].take()?)));
    with_aliases(groups.filter(|g| MolecularFormula::parse(&g.name).as_ref() != Some(&g.formula)))
}

/// The formula of the fragment `def` on a singly bonded atom, its labels read with `table`.
fn substituent(def: &FragmentDef, table: &GroupTable) -> Option<MolecularFormula> {
    let mut mol = def.to_fragment().to_molecule();
    let attach = mol.atoms.get(def.attach_idx)?.id;
    // The bond the label's atom has to the rest of the structure.
    let rest = mol.add_atom("C".to_string(), [0.0, 0.0], 0);
    mol.add_bond(attach, rest, BondOrder::Single);
    Some(counts_in(&mol, |id| id != rest, table))
}

/// `groups` with the other spellings of the built-in fragments among their aliases.
fn with_aliases(groups: impl Iterator<Item = FormulaGroup>) -> Vec<FormulaGroup> {
    let mut groups: Vec<FormulaGroup> = groups.collect();
    for (alias, name) in crate::label_chain::ALIASES {
        // A fragment saved under the spelling itself is the one meant.
        if groups.iter().any(|g| g.name == alias) {
            continue;
        }
        if let Some(group) = groups.iter_mut().find(|g| g.name == name) {
            group.aliases.push(alias.to_string());
        }
    }
    groups
}

/// Why a label has no formula.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LabelFormulaError {
    /// The label is not a written formula: a plain element, a charge, free text.
    NotAFormula,
    /// The label is a formula but for this unit, which is no element and no known group.
    UnknownGroup(String),
    /// A bracket is never closed, closed without being opened, or closed by another kind.
    UnbalancedBrackets,
}

impl std::fmt::Display for LabelFormulaError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotAFormula => f.write_str("not a formula"),
            Self::UnknownGroup(name) => write!(f, "unknown group: {name}"),
            Self::UnbalancedBrackets => f.write_str("the brackets do not match"),
        }
    }
}

// --- The process-wide table ---

/// Groups indexed for reading.
#[derive(Debug)]
pub struct GroupTable {
    groups: Vec<FormulaGroup>,
    /// Spelling → group. A later group takes a spelling an earlier one had.
    exact: HashMap<String, usize>,
    /// The spellings that also read as a formula of elements (`COD`, `DBU`), or that the grammar
    /// cannot hold (see [`valid_name`]; a fragment may have any name): groups only on their own.
    spelled: HashSet<String>,
    /// The spellings that are not made of the pieces of what they stand for: `TDP` holds no T, D
    /// and P, while `OMe` is an O and a Me. See [`GroupTable::whole_name`].
    whole: HashSet<String>,
    /// The longest spelling, in characters.
    longest: usize,
    /// The fragments labels are expanded with.
    names: Config,
    /// What labels came to with so many bonds (`None`: not said how many) and a charge. Reading one is slow, and formulas
    /// are asked for in every frame.
    read: Mutex<HashMap<ReadAs, Expansion>>,
}

/// A label with what its bonds come to and its charge.
type ReadAs = (String, Option<i16>, i8);

/// The most labels remembered.
const MOST_READ: usize = 4096;

impl GroupTable {
    /// Index `groups`. Where two share a spelling, the later one has it.
    pub fn new(groups: Vec<FormulaGroup>, fragments: &[FragmentDef]) -> Self {
        let mut exact: HashMap<String, usize> = HashMap::new();
        for (i, group) in groups.iter().enumerate() {
            for spelling in std::iter::once(&group.name).chain(&group.aliases) {
                exact.insert(spelling.clone(), i);
            }
        }
        let longest = exact.keys().map(|spelling| spelling.chars().count()).max().unwrap_or(0);
        let spelled = exact.keys().filter(|s| spells_elements(s) || !valid_name(s)).cloned().collect();
        let mut table = Self {
            groups,
            exact,
            spelled,
            whole: HashSet::new(),
            longest,
            names: Config::of_fragments(fragments.to_vec()),
            read: Mutex::default(),
        };
        let whole = |(spelling, &i): (&String, &usize)| {
            (!table.is_made_of_pieces(spelling, &table.groups[i].formula)).then(|| spelling.clone())
        };
        table.whole = table.exact.iter().filter_map(whole).collect();
        table
    }

    /// [`expansion_as_typed`], remembered. The name of a ligand is not taken apart: `COD` is no C, O and D.
    fn expansion(&self, label: &str, bonds: Option<i16>, charge: i8) -> Expansion {
        let key = (label.to_string(), bonds, charge);
        if let Some(known) = self.read.lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
            return known.clone();
        }
        let expansion = Expansion::new(match !is_parsable(label) || self.is_ligand(label) {
            true => Err(Unexpanded::Unknown),
            false => expansion_as_typed(&self.names, label, bonds, charge),
        });
        let mut read = self.read.lock().unwrap_or_else(|e| e.into_inner());
        if read.len() >= MOST_READ {
            read.clear();
        }
        read.insert(key, expansion.clone());
        expansion
    }

    /// Whether `label` is the name of a group that is a formula only.
    fn is_ligand(&self, label: &str) -> bool {
        let plain: String = RichText::parse(label).spans.iter().map(|s| s.text.as_str()).collect();
        self.exact(&plain).is_some_and(|g| g.written)
    }

    /// `mol` with its labels expanded.
    pub(super) fn expanded<'a>(&self, mol: &'a Molecule) -> Expanded<'a> {
        expanded(mol, |label, Bonds { valence: bonds, to_metal }, charge| {
            // A label with no bonds is what it says, and a metal takes nothing of the hydrogens of one that it
            // shares with something else.
            if bonds == 0 || (to_metal > 0 && bonds > 1) {
                return Expansion::new(Err(Unexpanded::Unknown));
            }
            let expansion = self.expansion(label, Some(bonds), charge);
            // A charge with no place takes nothing from what the label says without it: on one bond, or on as few
            // as it has any reading for (`NMe` between two atoms).
            let fits = |bonds| self.expansion(label, Some(bonds), 0).is_ok();
            match charge != 0 && expansion.is_err() && !(1..bonds).any(fits) {
                true => self.expansion(label, Some(bonds), 0),
                false => expansion,
            }
        })
    }

    /// Whether `formula`, which is how `label` reads, is what a label that is not expanded stands for on an
    /// atom of `charge` with `bonds`: never one with a hydrogen too many or too few.
    ///
    /// A bond to a metal takes nothing from it (`OAc` between two palladiums), nor has a label with a metal in
    /// it a valence to go by. On one single bond it is as it is written, and with fewer bonds than there is
    /// room for (a radical, `CH` with two). With more, or a double one, a ligand of the table or a known group
    /// that has no room for them is not what the drawing says; what else there is must come to a closed
    /// shell (`CH2CH2` does between two atoms, `C14H29` not).
    pub(super) fn holds(&self, label: &str, formula: &MolecularFormula, charge: i8, bonds: Bonds) -> bool {
        let open = bonds.valence - bonds.to_metal;
        if open <= 0 {
            return true;
        }
        let no_room = matches!(*self.expansion(label, Some(open), 0), Err(Unexpanded::NoRoom));
        if open == 1 && !no_room {
            return true;
        }
        if self.is_ligand(label) {
            return false;
        }
        if has_metal(formula) {
            return true;
        }
        let plain: String = RichText::parse(label).spans.iter().map(|s| s.text.as_str()).collect();
        let elements = MolecularFormula::parse(&plain).as_ref() == Some(formula);
        let charge = self.making_room(label, charge);
        if charge == 0 {
            let fits = |bonds| self.expansion(label, Some(bonds), 0).is_ok();
            let too_many = no_room || (1..open).any(fits);
            if !too_many && (open + 1..=MOST_BONDS).any(fits) {
                return true;
            }
            if too_many && (no_room || !elements) {
                return false;
            }
        }
        match is_closed(formula, charge, open) {
            Some(closed) => closed || (charge != 0 && elements && has_room(formula, charge, open)),
            None => true,
        }
    }

    /// `charge` where it gives the atom of `label` one more bond (N+, O+, B−), else 0.
    fn making_room(&self, label: &str, charge: i8) -> i8 {
        let first = match &*self.expansion(label, None, 0) {
            Ok(frag) => frag.atoms[frag.attach_idx].element.clone(),
            Err(_) => label.chars().take(1).collect(),
        };
        let more = if charge > 0 { ["N", "O", "P", "S"].contains(&first.as_str()) } else { first == "B" };
        if more { charge } else { 0 }
    }

    /// Whether `spelling` says what `formula` is made of: as shorter names and elements that come
    /// to it (`CO2Me`), or, where a piece is no known name (the `Pin` of `BPin`), with every
    /// element it names there.
    fn is_made_of_pieces(&self, spelling: &str, formula: &MolecularFormula) -> bool {
        let chars: Vec<char> = spelling.chars().collect();
        let read = read_run_of(&chars, self, chars.len().saturating_sub(1));
        if read.is_ok_and(|counts| MolecularFormula::from_counts(counts) == *formula) {
            return true;
        }
        let mut at = 0;
        while at < chars.len() {
            let small = chars[at + 1..].iter().take_while(|c| c.is_ascii_lowercase()).count();
            let piece: String = chars[at..=at + small].iter().collect();
            let named = small > 0 && atomic_weight(&piece).is_none();
            if !chars[at].is_ascii_uppercase() || !(named || formula.counts.iter().any(|(el, _)| *el == piece)) {
                return false;
            }
            at += 1 + small;
            at += chars[at..].iter().take_while(|c| c.is_ascii_digit()).count();
        }
        true
    }

    /// How many characters of `label` from `at` on are a name that is one unit, not to be taken
    /// apart where a label is written the other way round: the longest there is.
    pub(crate) fn whole_name(&self, label: &[char], at: usize) -> Option<usize> {
        (1..=self.longest.min(label.len() - at)).rev().find(|&len| {
            let text: String = label[at..at + len].iter().collect();
            let ends = label.get(at + len).is_none_or(|c| !c.is_ascii_lowercase());
            ends && self.whole.contains(&text) && (len == label.len() || !self.spelled.contains(&text))
        })
    }

    pub fn groups(&self) -> &[FormulaGroup] {
        &self.groups
    }

    fn exact(&self, text: &str) -> Option<&FormulaGroup> {
        self.exact.get(text).map(|&i| &self.groups[i])
    }

    /// The group the token `text` stands for inside a run: one of that spelling which does not
    /// read as elements.
    fn token(&self, text: &str) -> Option<&FormulaGroup> {
        if self.spelled.contains(text) { None } else { self.exact(text) }
    }
}

/// Whether `spelling` reads, from end to end, as element symbols with counts: `COD` does;
/// `IPr` does not, `Pr` being propyl in a label.
fn spells_elements(spelling: &str) -> bool {
    let chars: Vec<char> = spelling.chars().collect();
    let mut readable = vec![false; chars.len() + 1];
    readable[chars.len()] = true;
    for pos in (0..chars.len()).rev() {
        readable[pos] = (1..=2usize.min(chars.len() - pos)).any(|len| {
            let symbol: String = chars[pos..pos + len].iter().collect();
            let digits = chars[pos + len..].iter().take_while(|c| c.is_ascii_digit()).count();
            is_element_token(&symbol) && readable[pos + len + digits]
        });
    }
    !chars.is_empty() && readable[0]
}

/// Whether `symbol` is an element in a label: one with a weight, and not `Ar` (aryl) or `Pr`
/// (propyl).
fn is_element_token(symbol: &str) -> bool {
    atomic_weight(symbol).is_some() && !ABBREVIATION_SYMBOLS.contains(&symbol)
}

static GROUPS: RwLock<Option<Arc<GroupTable>>> = RwLock::new(None);

/// The groups labels are read with: those last given to [`set_fragments`], or the
/// built-in fragments ([`fragment_groups`]) when none were.
pub fn formula_groups() -> Arc<GroupTable> {
    if let Some(table) = GROUPS.read().unwrap_or_else(|e| e.into_inner()).as_ref() {
        return table.clone();
    }
    static BUILT_IN: OnceLock<Arc<GroupTable>> = OnceLock::new();
    BUILT_IN
        .get_or_init(|| {
            let fragments = Config::embedded().fragments;
            Arc::new(GroupTable::new(fragment_groups(&fragments), &fragments))
        })
        .clone()
}

/// Replace what every label is read with, for the whole process: an app calls this with its
/// fragments, the user's too, and its formula-only groups ([`FormulaGroup::written`]) whenever they
/// change. A fragment has a spelling both have.
pub fn set_fragments(fragments: &[FragmentDef], mut written: Vec<FormulaGroup>) {
    written.extend(fragment_groups_with(fragments, &written));
    let table = Arc::new(GroupTable::new(written, fragments));
    *GROUPS.write().unwrap_or_else(|e| e.into_inner()) = Some(table);
}

/// The most bonds of an atom that are tried for a label.
const MOST_BONDS: i16 = 4;

/// The valence of a non-metal, as far as pairs of electrons and hydrogens go.
fn valence(element: &str) -> Option<i128> {
    Some(match element {
        "H" | "D" | "F" | "Cl" | "Br" | "I" => 1,
        "O" | "S" | "Se" | "Te" => 2,
        "B" | "N" | "P" | "As" => 3,
        "C" | "Si" | "Ge" => 4,
        _ => return None,
    })
}

/// Whether the electrons of `formula` with `open` bond orders to something else and `charge` (one that
/// makes room for a bond) pair up, and there is [room](has_room) for its hydrogens. `None` where there is
/// an element without a valence to go by.
fn is_closed(formula: &MolecularFormula, charge: i8, open: i16) -> Option<bool> {
    let mut odd = open as i128 + charge as i128;
    for (el, n) in &formula.counts {
        odd += valence(el)? * (*n as i128 % 2);
    }
    Some(odd % 2 == 0 && has_room(formula, charge, open))
}

/// Whether `formula` has no more hydrogens and bonds than its atoms can have.
fn has_room(formula: &MolecularFormula, charge: i8, open: i16) -> bool {
    // Twice the rings and double bonds.
    let mut room = 2 - open as i128 + (charge as i128).abs();
    for (el, n) in &formula.counts {
        room += (valence(el).unwrap_or(2) - 2) * *n as i128;
    }
    room >= 0
}

// --- Reading ---

fn is_open(c: char) -> bool {
    matches!(c, '(' | '[' | '{')
}

fn is_close(c: char) -> bool {
    matches!(c, ')' | ']' | '}')
}

fn closer(open: char) -> char {
    match open {
        '(' => ')',
        '[' => ']',
        _ => '}',
    }
}

/// The dot between the parts of an adduct or hydrate: `·` (middle dot), `•`, `⋅`, or the
/// katakana middle dot `・` a Japanese input method types for it (`･` when half-width).
fn is_adduct_dot(c: char) -> bool {
    matches!(c, '\u{b7}' | '\u{2022}' | '\u{22c5}' | '\u{30fb}' | '\u{ff65}')
}

/// `c` as its ASCII equivalent when it is a full-width form (`（`, `３`, the ideographic space).
fn narrow(c: char) -> char {
    match c {
        '\u{ff01}'..='\u{ff5e}' => char::from_u32(c as u32 - 0xfee0).unwrap_or(c),
        '\u{3000}' => ' ',
        _ => c,
    }
}

type Counts = BTreeMap<String, usize>;

/// Why a unit did not read.
enum Unread {
    /// No formula at all (a syntax error, an overflowing count).
    Malformed,
    /// This run of text is no element and no group.
    Unknown(String),
}

/// Read `text` (plain, no markup) as a formula of elements and `table`'s groups; see the
/// [module docs](self).
pub fn parse_with_groups(text: &str, table: &GroupTable) -> Result<MolecularFormula, LabelFormulaError> {
    let chars: Vec<char> = text.chars().map(narrow).collect();
    let text: String = chars.iter().collect();
    let text = text.as_str();
    // A fragment's own name, whatever it looks like (`4-FC6H4` begins with no count).
    if let Some(group) = table.exact(text.trim()) {
        return Ok(group.formula.clone());
    }
    // Brackets are matched, and their nesting bounded, before anything recurses: labels are
    // user input.
    let mut open: Vec<char> = Vec::new();
    let mut deepest = 0usize;
    for &c in &chars {
        if is_open(c) {
            open.push(c);
            deepest = deepest.max(open.len());
        } else if is_close(c) && open.pop().map(closer) != Some(c) {
            return Err(LabelFormulaError::UnbalancedBrackets);
        }
    }
    if !open.is_empty() {
        return Err(LabelFormulaError::UnbalancedBrackets);
    }
    if deepest > MAX_GROUP_DEPTH || chars.is_empty() {
        return Err(LabelFormulaError::NotAFormula);
    }
    // Reagent abbreviations that happen to spell elements (`NBS`); no group has the name.
    if ABBREVIATIONS.contains(&text) {
        return Err(LabelFormulaError::NotAFormula);
    }
    // A hole can be named only in a label with some structure around it; a label that is one
    // unreadable run is just no formula.
    let structured = chars.iter().any(|&c| is_open(c) || is_adduct_dot(c));
    let whole = || -> Result<Counts, Unread> {
        let mut counts = Counts::new();
        for part in chars.split(|&c| is_adduct_dot(c)) {
            let part = trim(part);
            let digits = part.iter().take_while(|c| c.is_ascii_digit()).count();
            let times = if digits == 0 { 1 } else { number(&part[..digits]).ok_or(Unread::Malformed)? };
            merge(&mut counts, read_unit(trim(&part[digits..]), table)?, times)?;
        }
        Ok(counts)
    };
    let counts = whole().map_err(|unread| match unread {
        Unread::Unknown(run) if structured => LabelFormulaError::UnknownGroup(run),
        _ => LabelFormulaError::NotAFormula,
    })?;
    if counts.is_empty() {
        return Err(LabelFormulaError::NotAFormula);
    }
    Ok(MolecularFormula::from_counts(counts))
}

fn trim(mut chars: &[char]) -> &[char] {
    while let [first, rest @ ..] = chars {
        if !first.is_whitespace() {
            break;
        }
        chars = rest;
    }
    while let [rest @ .., last] = chars {
        if !last.is_whitespace() {
            break;
        }
        chars = rest;
    }
    chars
}

/// The count `digits` write; `None` for zero or one too large.
fn number(digits: &[char]) -> Option<usize> {
    let mut n = 0usize;
    for d in digits {
        n = n.checked_mul(10)?.checked_add(d.to_digit(10)? as usize)?;
    }
    (n > 0).then_some(n)
}

/// Add `times` × `group` to `counts`.
fn merge(counts: &mut Counts, group: Counts, times: usize) -> Result<(), Unread> {
    for (el, n) in group {
        let n = n.checked_mul(times).ok_or(Unread::Malformed)?;
        add(counts, el, n).ok_or(Unread::Malformed)?;
    }
    Ok(())
}

fn group_counts(group: &FormulaGroup) -> Counts {
    group.formula.counts.iter().cloned().collect()
}

/// Read one unit: a group by its whole name, or its items one after another.
fn read_unit(unit: &[char], table: &GroupTable) -> Result<Counts, Unread> {
    if unit.is_empty() {
        return Err(Unread::Malformed);
    }
    let text: String = unit.iter().collect();
    if let Some(group) = table.exact(&text) {
        return Ok(group_counts(group));
    }
    let mut counts = Counts::new();
    let mut pos = 0;
    while pos < unit.len() {
        let item = if is_open(unit[pos]) {
            let close = closing(unit, pos).ok_or(Unread::Malformed)?;
            let inner = read_unit(&unit[pos + 1..close], table)?;
            pos = close + 1;
            let digits = unit[pos..].iter().take_while(|c| c.is_ascii_digit()).count();
            let times = if digits == 0 { 1 } else { number(&unit[pos..pos + digits]).ok_or(Unread::Malformed)? };
            pos += digits;
            (inner, times)
        } else if is_close(unit[pos]) {
            return Err(Unread::Malformed);
        } else {
            // A run of tokens, up to the next bracket.
            let end = unit[pos..].iter().position(|&c| is_open(c) || is_close(c)).map_or(unit.len(), |n| pos + n);
            let run = read_run(&unit[pos..end], table)?;
            pos = end;
            (run, 1)
        };
        merge(&mut counts, item.0, item.1)?;
    }
    Ok(counts)
}

/// The index of the bracket closing the one at `open` (their kinds were matched already).
fn closing(unit: &[char], open: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (i, &c) in unit.iter().enumerate().skip(open) {
        if is_open(c) {
            depth += 1;
        } else if is_close(c) {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

/// What a token stands for, and how many characters it takes.
struct Token {
    len: usize,
    counts: Counts,
}

/// The tokens of at most `longest` characters that can start at `run[pos]`, best first: the longest first, and a group before
/// an element of its length.
fn tokens_at(run: &[char], pos: usize, table: &GroupTable, longest: usize) -> Vec<Token> {
    let mut tokens: Vec<Token> = Vec::new();
    for len in (1..=longest.min(run.len() - pos)).rev() {
        let text: String = run[pos..pos + len].iter().collect();
        if let Some(group) = table.token(&text) {
            tokens.push(Token { len, counts: group_counts(group) });
        }
        if len <= 2 && is_element_token(&text) {
            tokens.push(Token { len, counts: Counts::from([(text, 1)]) });
        }
    }
    tokens
}

/// Read a run of tokens with their counts (`PdCl2`, `PPh3`, `CH2Cl2`): no brackets inside.
fn read_run(run: &[char], table: &GroupTable) -> Result<Counts, Unread> {
    read_run_of(run, table, table.longest.max(2))
}

/// [`read_run`] with tokens of at most `longest` characters.
fn read_run_of(run: &[char], table: &GroupTable, longest: usize) -> Result<Counts, Unread> {
    let unknown = || Unread::Unknown(run.iter().collect());
    // After a token, its count: all the digits that follow.
    let after = |pos: usize, token: &Token| {
        let digits_at = pos + token.len;
        digits_at + run[digits_at..].iter().take_while(|c| c.is_ascii_digit()).count()
    };
    // readable[pos]: the run from `pos` on splits into tokens. Filled from the end, so the walk
    // from the front never has to back out of a choice: linear, with no recursion.
    let mut readable = vec![false; run.len() + 1];
    readable[run.len()] = true;
    for pos in (0..run.len()).rev() {
        readable[pos] = tokens_at(run, pos, table, longest).iter().any(|t| readable[after(pos, t)]);
    }
    if !readable[0] {
        return Err(unknown());
    }
    let mut counts = Counts::new();
    let mut pos = 0;
    while pos < run.len() {
        let token =
            tokens_at(run, pos, table, longest).into_iter().find(|t| readable[after(pos, t)]).ok_or_else(unknown)?;
        let digits_at = pos + token.len;
        let end = after(pos, &token);
        let times = if end == digits_at { 1 } else { number(&run[digits_at..end]).ok_or(Unread::Malformed)? };
        merge(&mut counts, token.counts, times)?;
        pos = end;
    }
    Ok(counts)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The built-in fragments and a few ligands, as an app would register them.
    fn table() -> GroupTable {
        let mut groups = vec![
            FormulaGroup::written("cod", &["COD"], "C8H12").unwrap(),
            FormulaGroup::written("dppf", &[], "C34H28FeP2").unwrap(),
            FormulaGroup::written("amphos", &[], "C16H28NP").unwrap(),
            FormulaGroup::written("dba", &[], "C17H14O").unwrap(),
            FormulaGroup::written("TMEDA", &["tmeda"], "C6H16N2").unwrap(),
            FormulaGroup::written("DBU", &[], "C9H16N2").unwrap(),
            FormulaGroup::written("bpy", &["bipy"], "C10H8N2").unwrap(),
            FormulaGroup::written("Cp", &[], "C5H5").unwrap(),
            FormulaGroup::written("Cp*", &[], "C10H15").unwrap(),
            FormulaGroup::written("IPr", &[], "C27H36N2").unwrap(),
        ];
        groups.extend(fragment_groups(&Config::embedded().fragments));
        GroupTable::new(groups, &Config::embedded().fragments)
    }

    fn read(text: &str) -> Result<String, LabelFormulaError> {
        parse_with_groups(text, &table()).map(|f| f.plain())
    }

    fn weight(text: &str) -> String {
        format!("{:.2}", parse_with_groups(text, &table()).unwrap().weight().unwrap())
    }

    /// A fragment counts as the substituent it expands into.
    #[test]
    fn fragments_are_groups_with_the_formula_of_the_substituent() {
        let table = table();
        for (name, formula) in [
            ("Ph", "C6H5"),
            ("Me", "CH3"),
            ("OMe", "CH3O"),
            ("Ac", "C2H3O"),
            ("Tf", "CF3O2S"),
            ("Ts", "C7H7O2S"),
            ("Boc", "C5H9O2"),
            ("tBu", "C4H9"),
            ("Cy", "C6H11"),
            ("Pr", "C3H7"),
            ("Bn", "C7H7"),
            ("BPin", "C6H12BO2"),
            ("TMS", "C3H9Si"),
        ] {
            assert_eq!(table.exact(name).map(|g| g.formula.plain()).as_deref(), Some(formula), "{name}");
        }
        // A name that spells elements is read as it is spelled, not as the fragment.
        for name in ["N", "O", "Cl", "H", "D", "Li", "OH", "NH2", "CF3", "NO2", "N3", "MgBr", "C2H5"] {
            assert!(table.exact(name).is_none(), "{name}");
        }
        assert_eq!(table.exact("t-Bu").map(|g| g.name.as_str()), Some("tBu"));
    }

    /// Everything [`MolecularFormula::parse`] reads, reads the same.
    #[test]
    fn formulas_of_elements_read_as_before() {
        for text in [
            "K2CO3",
            "KHF2",
            "NaH",
            "NaOH",
            "KOH",
            "LiAlH4",
            "NaBH4",
            "Cs2CO3",
            "K3PO4",
            "Na2SO4",
            "MgSO4",
            "NaHCO3",
            "NH4Cl",
            "CuI",
            "H2O",
            "HCl",
            "Ca(OH)2",
            "Ca((OH)2)3",
            "CH3",
            "CN",
            "CHO",
            "CoCl2",
            "CO",
            "BN",
            "PH3",
            "NO",
            "Co",
            "SiCl4",
            "C6H12O6",
        ] {
            let before = MolecularFormula::parse(text).unwrap_or_else(|| panic!("{text} is a formula"));
            assert_eq!(parse_with_groups(text, &table()), Ok(before), "{text}");
        }
    }

    #[test]
    fn complexes_written_with_ligands_have_a_formula_and_a_weight() {
        for (text, formula, mw) in [
            ("Pd(OAc)2", "C4H6O4Pd", "224.51"),
            ("PdCl2(amphos)2", "C32H56Cl2N2P2Pd", "708.08"),
            ("Pd(dppf)Cl2", "C34H28Cl2FeP2Pd", "731.71"),
            ("[(TMEDA)Zn(OH)(OTf)]3", "C21H51F9N6O12S3Zn3", "1042.97"),
            ("Pd(PPh3)4", "C72H60P4Pd", "1155.59"),
            ("Pd2(dba)3", "C51H42O3Pd2", "915.73"),
            ("Ni(cod)2", "C16H24Ni", "275.06"),
            ("[Ir(cod)Cl]2", "C16H24Cl2Ir2", "671.71"),
            ("RuCl2(PPh3)3", "C54H45Cl2P3Ru", "958.85"),
            ("Cu(OTf)2", "C2CuF6O6S2", "361.67"),
            ("Pd(dppf)Cl2\u{b7}CH2Cl2", "C35H30Cl4FeP2Pd", "816.64"),
            ("CuSO4\u{b7}5H2O", "CuH10O9S", "249.68"),
            ("Cp2ZrCl2", "C10H10Cl2Zr", "292.31"),
            ("Cp*2Fe", "C20H30Fe", "326.30"),
            ("P(tBu)3", "C12H27P", "202.32"),
            ("PCy3", "C18H33P", "280.44"),
            ("NEt3", "C6H15N", "101.19"),
            ("MeCN", "C2H3N", "41.05"),
            ("KOtBu", "C4H9KO", "112.21"),
            ("NaOMe", "CH3NaO", "54.02"),
            ("n-BuLi", "C4H9Li", "64.06"),
        ] {
            assert_eq!(read(text).as_deref(), Ok(formula), "{text}");
            assert_eq!(weight(text), mw, "{text}");
        }
    }

    /// The precedence rules of the module docs.
    #[test]
    fn elements_and_groups_do_not_pass_for_each_other() {
        // 1: a whole unit that is a group's spelling is the group, even one that spells elements.
        assert_eq!(read("Ni(COD)2").as_deref(), Ok("C16H24Ni"));
        assert_eq!(read("COD").as_deref(), Ok("C8H12"));
        assert_eq!(read("DBU").as_deref(), Ok("C9H16N2"));
        assert_eq!(read("ZnCl2(tmeda)"), read("ZnCl2(TMEDA)"));
        // … but inside a run of tokens such a spelling is its elements.
        assert_eq!(read("CH3COD").as_deref(), Ok("C2H3DO"));
        assert_eq!(read("NaCOD").as_deref(), Ok("CDNaO"));
        // Case is part of the name: a spelling that is not listed is no group.
        assert_eq!(read("Ni(Cod)2"), Err(LabelFormulaError::UnknownGroup("Cod".into())));
        assert_eq!(read("Cod"), Err(LabelFormulaError::NotAFormula));
        // An upper-case spelling that is not listed reads as the elements its letters spell.
        assert_eq!(read("Pd(DPPF)Cl2").as_deref(), Ok("Cl2DFP2Pd"));
        assert_eq!(read("PdCl2(AmPhos)2"), Err(LabelFormulaError::UnknownGroup("AmPhos".into())));
        assert_eq!(read("Pd(Dba)2"), Err(LabelFormulaError::UnknownGroup("Dba".into())));
        assert_eq!(read("Zn(Tmeda)Cl2"), Err(LabelFormulaError::UnknownGroup("Tmeda".into())));
        assert_eq!(read("boc"), Err(LabelFormulaError::NotAFormula));
        assert_eq!(read("Ti(Oipr)4"), Err(LabelFormulaError::UnknownGroup("Oipr".into())));
        // These are formulas of elements, never benzyl, cobalt, phenyl or Boc.
        assert_eq!(read("BN").as_deref(), Ok("BN"));
        assert_eq!(read("CO").as_deref(), Ok("CO"));
        assert_eq!(read("Co").as_deref(), Ok("Co"));
        assert_eq!(read("PH3").as_deref(), Ok("H3P"));
        assert_eq!(read("BOC").as_deref(), Ok("CBO"));
        assert_eq!(read("Fe(CO)5").as_deref(), Ok("C5FeO5"));
        // 2: the longest token first; cobalt is never a piece of `cod`.
        assert_eq!(read("CoCl2").as_deref(), Ok("Cl2Co"));
        assert_eq!(read("Co(cod)2").as_deref(), Ok("C16H24Co"));
        assert_eq!(read("Co2(CO)8").as_deref(), Ok("C8Co2O8"));
        assert_eq!(read("CpCo(CO)2").as_deref(), Ok("C7H5CoO2"));
        assert_eq!(read("Zn(tmeda)(PH3)").as_deref(), Ok("C6H19N2PZn"));
        // `Pr` is propyl and `Ar` no element, as for Expand.
        assert_eq!(read("OPr").as_deref(), Ok("C3H7O"));
        assert_eq!(read("OAr"), Err(LabelFormulaError::NotAFormula));
        // `iPr` and `IPr` differ only in case: each is itself.
        assert_eq!(read("Zn(iPr)2").as_deref(), Ok("C6H14Zn"));
        assert_eq!(read("Pd(IPr)Cl2").as_deref(), Ok("C27H36Cl2N2Pd"));
        assert_eq!(read("IPrCuCl").as_deref(), Ok("C27H36ClCuN2"), "I and Pr are not its elements");
        assert_eq!(read("Ti(OiPr)4").as_deref(), Ok("C12H28O4Ti"));
    }

    #[test]
    fn what_cannot_be_read_has_no_formula_and_is_named() {
        assert_eq!(read("[(TEMDA)Zn(OH)(OTf)]3"), Err(LabelFormulaError::UnknownGroup("TEMDA".into())));
        assert_eq!(read("Pd(xyzphos)Cl2"), Err(LabelFormulaError::UnknownGroup("xyzphos".into())));
        assert_eq!(read("Pd(dppf)Qq2"), Err(LabelFormulaError::UnknownGroup("Qq2".into())));
        for text in ["", "Qq", "R", "cat.", "rt", "()", "Pd()2", "Pd(OAc)0", "24 h", "NH4+"] {
            assert_eq!(read(text), Err(LabelFormulaError::NotAFormula), "{text:?}");
        }
        let huge = format!("Pd(OAc){}", usize::MAX);
        assert_eq!(read(&huge), Err(LabelFormulaError::NotAFormula));
        let deep = format!("{}C{}", "(".repeat(MAX_GROUP_DEPTH + 1), ")".repeat(MAX_GROUP_DEPTH + 1));
        assert_eq!(read(&deep), Err(LabelFormulaError::NotAFormula));
    }

    #[test]
    fn brackets_nest_in_any_mix() {
        let trimer = Ok("C21H51F9N6O12S3Zn3".to_string());
        for text in [
            "((tmeda)Zn(OH)(OTf))3",
            "((TMEDA)Zn(OH)(OTf))3",
            "[(tmeda)Zn(OH)(OTf)]3",
            "[(TMEDA)Zn(OH)(OTf)]3",
            "{[(tmeda)Zn(OH)(OTf)]}3",
            "(((tmeda))Zn((OH))((OTf)))3",
        ] {
            assert_eq!(read(text), trimer, "{text}");
            assert_eq!(weight(text), "1042.97", "{text}");
        }
        assert_eq!(read("(Pd(dppf)Cl2)2").as_deref(), Ok("C68H56Cl4Fe2P4Pd2"));
        assert_eq!(weight("(Pd(dppf)Cl2)2"), "1463.42");
        assert_eq!(read("((cod)IrCl)2").as_deref(), Ok("C16H24Cl2Ir2"));
        assert_eq!(read("((COD)IrCl)2"), read("[Ir(cod)Cl]2"));
        assert_eq!(read("((Tmeda)Zn(OH)(OTf))3"), Err(LabelFormulaError::UnknownGroup("Tmeda".into())));
        assert_eq!(weight("((cod)IrCl)2"), "671.71");
        assert_eq!(read("(((((Pd(((dppf)))Cl2)))))").as_deref(), Ok("C34H28Cl2FeP2Pd"));
    }

    #[test]
    fn full_width_forms_read_as_ascii() {
        let wide = "\u{ff08}\u{ff08}tmeda\u{ff09}Zn\u{ff08}OH\u{ff09}\u{ff08}OTf\u{ff09}\u{ff09}\u{ff13}";
        assert_eq!(read(wide), read("((tmeda)Zn(OH)(OTf))3"));
        assert_eq!(weight(wide), "1042.97");
        assert_eq!(read("\u{ff3b}Ir\u{ff08}cod\u{ff09}Cl\u{ff3d}\u{ff12}"), read("[Ir(cod)Cl]2"));
        assert_eq!(read("\u{ff2b}\u{ff12}\u{ff23}\u{ff2f}\u{ff13}").as_deref(), Ok("CK2O3"), "Ｋ２ＣＯ３");
        assert_eq!(read("CuSO4\u{30fb}\u{ff15}H2O").as_deref(), Ok("CuH10O9S"));
        assert_eq!(read("\u{ff08}\u{ff08}tmeda\u{ff09}Zn"), Err(LabelFormulaError::UnbalancedBrackets));
    }

    #[test]
    fn unbalanced_brackets_are_refused_as_such() {
        for text in [
            "((tmeda)Zn(OH)(OTf)3",
            "(tmeda)Zn(OH)(OTf))3",
            "Pd(OAc",
            "Pd)OAc(",
            "[(tmeda)Zn(OH)(OTf))3",
            "(Pd[dppf)Cl2]",
            "Pd(OAc)2)",
            "(",
        ] {
            assert_eq!(read(text), Err(LabelFormulaError::UnbalancedBrackets), "{text:?}");
        }
    }

    #[test]
    fn names_the_grammar_uses_are_refused() {
        for name in ["", "2Me", "a(b)", "a[b", "a b", "a\u{b7}b", "a_b", "*"] {
            assert!(!valid_name(name), "{name:?}");
            assert!(FormulaGroup::written(name, &[], "C").is_none(), "{name:?}");
        }
        assert!(valid_name("Cp*") && valid_name("t-Bu") && valid_name("CO2Me"));
        assert!(FormulaGroup::written("x", &[], "Qq").is_none());
    }

    /// A long label is read in time linear in its length, on a small stack.
    #[test]
    fn long_labels_are_read_without_recursion() {
        let start = std::time::Instant::now();
        // (Made here: what is to need no stack is the reading.)
        let table = table();
        std::thread::Builder::new()
            .stack_size(64 * 1024)
            .spawn(move || {
                assert!(parse_with_groups(&"CoCOCNOMe".repeat(2_000), &table).is_ok());
                assert!(parse_with_groups(&format!("{}q", "CO".repeat(10_000)), &table).is_err());
                assert!(parse_with_groups(&"(".repeat(20_000), &table).is_err());
                let deep = format!("{}C{}", "(".repeat(20_000), ")".repeat(20_000));
                assert_eq!(parse_with_groups(&deep, &table), Err(LabelFormulaError::NotAFormula));
            })
            .unwrap()
            .join()
            .unwrap();
        assert!(start.elapsed() < std::time::Duration::from_secs(30), "{:?}", start.elapsed());
    }
}
