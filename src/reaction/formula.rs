//! Molecular formula (Hill notation) and molecular weight, **derived from the drawn
//! structure**.
//!
//! The hydrogen count is the one the renderer displays
//! (`displayed_h_count`), so formula and picture never disagree.
//!
//! Element ordering is [Hill notation](https://en.wikipedia.org/wiki/Chemical_formula#Hill_system):
//! C, H, then the rest alphabetically; with no carbon, *all* elements go alphabetically. That
//! is what ChemDraw prints, so potassium carbonate reads `CK2O3`.

use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::label_chain::expanded::{bonds_of, is_label};
use crate::molecule::Molecule;
use crate::molecule::depict::{displayed_h_count, folded_h};
use crate::molecule::lookup::{AtomLookup, MolIndex};
use crate::widget::rich_text::{RichText, Script, SpanStyle};

use super::label_formula::{GroupTable, LabelFormulaError, formula_groups};

/// Standard atomic weight in g/mol (IUPAC conventional values, 2021), or `None` for a symbol
/// that is not a plain element (a group label such as `OMe`).
///
/// `D` (deuterium) is included as its own element. Elements with no standard atomic weight
/// (Tc, Pm, Po–Ac, …) are absent; `Ac` and `Ts` would clash with the acetyl and tosyl labels.
pub fn atomic_weight(element: &str) -> Option<f64> {
    Some(match element {
        "H" => 1.008,
        "D" => 2.0141,
        "He" => 4.0026,
        "Li" => 6.94,
        "Be" => 9.0122,
        "B" => 10.81,
        "C" => 12.011,
        "N" => 14.007,
        "O" => 15.999,
        "F" => 18.998,
        "Ne" => 20.180,
        "Na" => 22.990,
        "Mg" => 24.305,
        "Al" => 26.982,
        "Si" => 28.085,
        "P" => 30.974,
        "S" => 32.06,
        "Cl" => 35.45,
        "Ar" => 39.95,
        "K" => 39.0983,
        "Ca" => 40.078,
        "Sc" => 44.956,
        "Ti" => 47.867,
        "V" => 50.942,
        "Cr" => 51.996,
        "Mn" => 54.938,
        "Fe" => 55.845,
        "Co" => 58.933,
        "Ni" => 58.693,
        "Cu" => 63.546,
        "Zn" => 65.38,
        "Ga" => 69.723,
        "Ge" => 72.630,
        "As" => 74.922,
        "Se" => 78.971,
        "Br" => 79.904,
        "Kr" => 83.798,
        "Rb" => 85.468,
        "Sr" => 87.62,
        "Y" => 88.906,
        "Zr" => 91.224,
        "Nb" => 92.906,
        "Mo" => 95.95,
        "Ru" => 101.07,
        "Rh" => 102.91,
        "Pd" => 106.42,
        "Ag" => 107.87,
        "Cd" => 112.41,
        "In" => 114.82,
        "Sn" => 118.71,
        "Sb" => 121.76,
        "Te" => 127.60,
        "I" => 126.90447,
        "Xe" => 131.29,
        "Cs" => 132.91,
        "Ba" => 137.33,
        "La" => 138.91,
        "Ce" => 140.12,
        "Pr" => 140.91,
        "Nd" => 144.24,
        "Sm" => 150.36,
        "Eu" => 151.96,
        "Gd" => 157.25,
        "Tb" => 158.93,
        "Dy" => 162.50,
        "Ho" => 164.93,
        "Er" => 167.26,
        "Tm" => 168.93,
        "Yb" => 173.05,
        "Lu" => 174.97,
        "Hf" => 178.49,
        "Ta" => 180.95,
        "W" => 183.84,
        "Re" => 186.21,
        "Os" => 190.23,
        "Ir" => 192.22,
        "Pt" => 195.08,
        "Au" => 196.97,
        "Hg" => 200.59,
        "Tl" => 204.38,
        "Pb" => 207.2,
        "Bi" => 208.98,
        "Th" => 232.04,
        "Pa" => 231.04,
        "U" => 238.03,
        _ => return None,
    })
}

/// A molecular formula: element symbols with their counts, already in Hill order.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MolecularFormula {
    /// `(symbol, count)` pairs in Hill order. Counts are never zero.
    pub counts: Vec<(String, usize)>,
}

impl MolecularFormula {
    /// Count the atoms of `mol`, including the hydrogens the renderer displays. Folded
    /// terminal hydrogens (the `H` of an `OH` label) are counted once, not twice.
    ///
    /// Brackets ([`crate::molecule::bracket`]) count as they read: a multiple group or a repeat
    /// unit labelled with a number as many times as it repeats; a unit labelled `n` once, so
    /// the formula is that of `n = 1` (see [`PolymerFormula`]). End groups always count.
    ///
    /// A label counts as what Expand puts in its place, with the bonds it has: `Bn` between two atoms is
    /// PhCH. One that Expand does not read counts as the atoms it spells ([`MolecularFormula::of_label`]) if
    /// it can have its bonds. Any other label is a symbol with no weight (`Ph` between two atoms is
    /// `[Ph]`), as is a whole formula whose counts overflow.
    ///
    /// The label of a compound ([`crate::molecule::compound`]) counts as its structure does.
    pub fn of(mol: &Molecule) -> Self {
        counts_of(&mol.resolve_compounds().molecule, |_| true)
    }

    /// A formula from per-element counts, put into Hill order. Zero counts are dropped.
    pub fn from_counts(mut counts: BTreeMap<String, usize>) -> Self {
        counts.retain(|_, n| *n > 0);
        // Hill order: C, H, then the rest alphabetically — unless there is no carbon, in
        // which case everything (hydrogen included) goes alphabetically.
        let mut out: Vec<(String, usize)> = Vec::with_capacity(counts.len());
        if counts.contains_key("C") {
            for lead in ["C", "H"] {
                if let Some(n) = counts.remove(lead) {
                    out.push((lead.to_string(), n));
                }
            }
        }
        out.extend(counts); // BTreeMap iterates alphabetically
        Self { counts: out }
    }

    /// Read a written formula such as `K2CO3` or `Ca(OH)2` (a reagent written over an arrow)
    /// into Hill order. `None` unless the whole string is element symbols with a weight,
    /// counts and parenthesised groups, so `rt` or `Et3N` are not formulas. Reagent
    /// abbreviations that happen to spell element symbols (`NBS`, `Ar`) are refused too.
    pub fn parse(text: &str) -> Option<Self> {
        if ABBREVIATIONS.contains(&text) || ABBREVIATION_SYMBOLS.contains(&text) {
            return None;
        }
        let chars: Vec<char> = text.chars().collect();
        let mut pos = 0;
        let counts = parse_group(&chars, &mut pos)?;
        if pos != chars.len() || counts.is_empty() {
            return None;
        }
        Some(Self::from_counts(counts))
    }

    /// The formula an atom label spells, when it is a written formula rather than an element
    /// symbol: `NaH` → HNa, `CH_3` → CH3, and with the [groups](super::label_formula),
    /// `Pd(OAc)_2` → C4H6O4Pd.
    ///
    /// No implicit hydrogens are added: a label writes its hydrogens out. That keeps `CN` a
    /// nitrile and `CHO` a formyl group instead of chains with valences filled.
    ///
    /// [`LabelFormulaError::NotAFormula`] for a plain element, a label with a superscript (a
    /// charge), anything that is not a formula, or a label with more than `MAX_GROUP_DEPTH`
    /// braces (bounds the rich-text parser's work). [`LabelFormulaError::UnknownGroup`] when a
    /// unit is neither an element nor a known group; [`LabelFormulaError::UnbalancedBrackets`]
    /// when the brackets do not match.
    pub fn of_label(label: &str) -> Result<Self, LabelFormulaError> {
        Self::of_label_in(label, &formula_groups())
    }

    /// [`MolecularFormula::of_label`] with the groups of `table`.
    pub(super) fn of_label_in(label: &str, table: &GroupTable) -> Result<Self, LabelFormulaError> {
        use crate::molecule::elements::GROUP_LABELS;
        // `Ac`, `Pr` and `Ts` are acetyl, propyl and tosyl in a label, never the elements.
        let element = atomic_weight(label).is_some() && !GROUP_LABELS.contains(&label);
        if element || !is_parsable(label) {
            return Err(LabelFormulaError::NotAFormula);
        }
        let rich = RichText::parse(label);
        if rich.spans.iter().any(|s| s.style.script == Script::Super) {
            return Err(LabelFormulaError::NotAFormula);
        }
        let plain: String = rich.spans.iter().map(|s| s.text.as_str()).collect();
        super::label_formula::parse_with_groups(&plain, table)
    }

    pub fn is_empty(&self) -> bool {
        self.counts.is_empty()
    }

    /// Flat text, counts inline: `C6H6O`, `CK2O3`.
    pub fn plain(&self) -> String {
        let mut s = String::new();
        for (el, n) in &self.counts {
            s.push_str(el);
            if *n > 1 {
                s.push_str(&n.to_string());
            }
        }
        s
    }

    /// Styled text with the counts as true subscripts (`C₆H₆O`). `style` is applied to the
    /// element symbols; the counts get the same style plus [`Script::Sub`].
    pub fn rich_styled(&self, style: SpanStyle) -> RichText {
        let sub = SpanStyle { script: Script::Sub, ..style };
        let mut rich = RichText::new();
        for (el, n) in &self.counts {
            rich = rich.span(el.clone(), style);
            if *n > 1 {
                rich = rich.span(n.to_string(), sub);
            }
        }
        rich
    }

    pub fn rich(&self) -> RichText {
        self.rich_styled(SpanStyle::default())
    }

    /// Molecular weight in g/mol, or `None` when the structure carries a symbol that is not a
    /// plain element (see [`unknown_elements`](Self::unknown_elements)).
    pub fn weight(&self) -> Option<f64> {
        let mut sum = 0.0;
        for (el, n) in &self.counts {
            sum += atomic_weight(el)? * *n as f64;
        }
        Some(sum)
    }

    /// Symbols with no atomic weight, such as unknown group labels.
    pub fn unknown_elements(&self) -> Vec<&str> {
        self.counts.iter().filter(|(el, _)| atomic_weight(el).is_none()).map(|(el, _)| el.as_str()).collect()
    }
}

/// The symbol a formula holds in place of its counts when they do not fit in a `usize`
/// (labels such as `C18446744073709551615C`): no element, so the formula has no weight.
const UNCOUNTABLE: &str = "?";

/// Add `n` atoms of `el` to `counts`; `None` when the total overflows.
pub(super) fn add(counts: &mut BTreeMap<String, usize>, el: String, n: usize) -> Option<()> {
    let total = counts.entry(el).or_default();
    *total = total.checked_add(n)?;
    Some(())
}

/// How many times atom `id` counts: once, times the repeat count of every bracket around it
/// that has one (a multiple group, a repeat unit labelled with a number). `None` on overflow.
fn multiplicity(mol: &Molecule, id: u32) -> Option<usize> {
    mol.brackets()
        .filter(|b| b.atoms.contains(&id))
        .filter_map(|b| b.repeat_count())
        .try_fold(1usize, |n, k| n.checked_mul(k))
}

/// Whether the markup of `label` is one to parse: no more braces than any label has, for the work of the parser
/// grows with them.
pub(crate) fn is_parsable(label: &str) -> bool {
    label.matches('{').count() <= MAX_GROUP_DEPTH
}

/// The symbol of a name that stands for nothing: itself, unless it is an element's.
fn unknown(name: &str) -> String {
    if atomic_weight(name).is_some() { bracketed(name) } else { name.to_string() }
}

/// The symbol of a name that is known, but not what it is here: `[Ph]`.
fn bracketed(label: &str) -> String {
    if !is_parsable(label) {
        return format!("[{label}]");
    }
    let plain: String = RichText::parse(label).spans.iter().map(|s| s.text.as_str()).collect();
    format!("[{plain}]")
}

/// Element counts of the atoms of `mol` that `keep` accepts (each with its hydrogens), its labels
/// expanded with the bonds they have ([`expanded`](crate::label_chain::expanded)), the brackets taken into account as [`MolecularFormula::of`] says, already as a formula. When
/// a count overflows, the formula is just [`UNCOUNTABLE`] — unknown, with no weight.
fn counts_of(mol: &Molecule, keep: impl Fn(u32) -> bool) -> MolecularFormula {
    counts_in(mol, keep, &formula_groups())
}

/// [`counts_of`] with labels read by the groups of `table`.
pub(super) fn counts_in(mol: &Molecule, keep: impl Fn(u32) -> bool, table: &GroupTable) -> MolecularFormula {
    let expanded = table.expanded(mol);
    let full = MolIndex::new(&expanded.molecule);
    let counts = (|| {
        let has_brackets = mol.brackets().next().is_some();
        let mut counts: BTreeMap<String, usize> = BTreeMap::new();
        let mut bonds = None;
        // The labels that are not expanded.
        let left = || {
            let labels = expanded.molecule.atoms.iter().filter(|a| is_label(&a.element));
            labels.map(|a| a.id).collect::<HashSet<u32>>()
        };
        for atom in &expanded.molecule.atoms {
            let drawn = expanded.in_drawing(atom.id);
            // Folded H is part of its neighbour's label; `displayed_h_count` already has it.
            if folded_h(&full, atom.id) || !keep(drawn) {
                continue;
            }
            let times = if has_brackets { multiplicity(mol, drawn)? } else { 1 };
            // A label that stands for nothing is not what its name spells (`C1`, `S2`).
            if atom.compound.is_some() {
                add(&mut counts, unknown(&atom.element), times)?;
                continue;
            }
            if is_label(&atom.element) && expanded.endless.contains(&atom.id) {
                add(&mut counts, bracketed(&atom.element), times)?;
                continue;
            }
            match MolecularFormula::of_label_in(&atom.element, table) {
                Ok(label) => {
                    let bonds = bonds.get_or_insert_with(|| bonds_of(&expanded.molecule, &left()));
                    let own = bonds.get(&atom.id).copied().unwrap_or_default();
                    if !table.holds(&atom.element, &label, atom.charge, own) {
                        add(&mut counts, bracketed(&atom.element), times)?;
                        continue;
                    }
                    for (el, n) in label.counts {
                        add(&mut counts, el, n.checked_mul(times)?)?;
                    }
                    continue;
                }
                // The formula has a hole: it is unknown, and what is unknown is the group. (A
                // name that is also an element's must not pass for the element.)
                Err(LabelFormulaError::UnknownGroup(group)) if atomic_weight(&group).is_none() => {
                    add(&mut counts, group, times)?;
                    continue;
                }
                Err(_) => {}
            }
            // Argon has no bonds: this is aryl, of which no weight is known.
            if atom.element == "Ar" && !full.bonds_for_atom(atom.id).is_empty() {
                add(&mut counts, bracketed("Ar"), times)?;
                continue;
            }
            add(&mut counts, atom.element.clone(), times)?;
            let h = displayed_h_count(&full, atom.id) as usize;
            if h > 0 {
                add(&mut counts, "H".to_string(), h.checked_mul(times)?)?;
            }
        }
        Some(counts)
    })();
    match counts {
        Some(counts) => MolecularFormula::from_counts(counts),
        None => MolecularFormula { counts: vec![(UNCOUNTABLE.to_string(), 1)] },
    }
}

/// The formula of a drawing with polymer brackets labelled `n` (no number) as it is written:
/// what lies outside those repeat units — the end groups — then each unit in parentheses with
/// its label: `(C2H4)n`, `C2H6(C2H4)n`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PolymerFormula {
    /// Everything outside the repeat units: the end groups, and units with a number written out.
    pub rest: MolecularFormula,
    /// Each repeat unit's formula and label (`n`), in page order.
    pub units: Vec<(MolecularFormula, String)>,
}

impl PolymerFormula {
    /// The formula of `mol` written with its repeat units, or `None` when it has no polymer
    /// brackets whose count is not a number (its formula is then [`MolecularFormula::of`]'s,
    /// a numbered unit written out).
    pub fn of(mol: &Molecule) -> Option<Self> {
        let mol = &*mol.resolve_compounds().molecule;
        let units: Vec<_> =
            mol.brackets().filter(|b| b.usage.is_polymer_unit() && b.repeat_count().is_none()).collect();
        if units.is_empty() {
            return None;
        }
        let inside: HashSet<u32> = units.iter().flat_map(|b| b.atoms.iter().copied()).collect();
        let rest = counts_of(mol, |id| !inside.contains(&id));
        let units = units
            .iter()
            .map(|b| {
                let mine: HashSet<u32> = b.atoms.iter().copied().collect();
                (counts_of(mol, |id| mine.contains(&id)), b.label.trim().to_string())
            })
            .filter(|(f, _)| !f.is_empty())
            .collect();
        Some(Self { rest, units })
    }

    /// Flat text: `(C2H4)n`.
    pub fn plain(&self) -> String {
        let mut s = self.rest.plain();
        for (f, label) in &self.units {
            s.push_str(&format!("({}){label}", f.plain()));
        }
        s
    }

    /// Styled text, the counts and the labels as subscripts: `(C₂H₄)ₙ`.
    pub fn rich(&self) -> RichText {
        let mut rich = self.rest.rich();
        let sub = SpanStyle { script: crate::widget::rich_text::Script::Sub, ..SpanStyle::default() };
        for (f, label) in &self.units {
            rich = rich.span("(", SpanStyle::default());
            for span in f.rich().spans {
                rich = rich.span(span.text, span.style);
            }
            rich = rich.span(")", SpanStyle::default());
            if !label.is_empty() {
                rich = rich.span(label.clone(), sub);
            }
        }
        rich
    }
}

/// Element symbols that a reagent or an atom label means as a group, not an element: `Ar` is
/// aryl and `Pr` propyl. [`MolecularFormula::parse`] refuses them as a whole formula, and
/// [`label_chain`](crate::label_chain) never reads them as an element token.
pub(crate) const ABBREVIATION_SYMBOLS: [&str; 2] = ["Ar", "Pr"];

/// Reagent abbreviations that happen to spell valid element symbols: refused as a formula
/// rather than given a meaningless weight.
pub(super) const ABBREVIATIONS: [&str; 8] = ["NBS", "NCS", "NIS", "DCC", "DIC", "PCC", "PDC", "NMO"];

/// How deeply `( … )` groups may nest in a written formula. Real formulas nest two or three
/// levels; anything deeper is left unknown rather than read.
pub(super) const MAX_GROUP_DEPTH: usize = 64;

/// The counts [`MolecularFormula::parse`] reads: element symbols with counts, and `( … )n`
/// groups nested at most [`MAX_GROUP_DEPTH`] deep. Open groups are kept on an explicit stack
/// rather than the call stack, so no label, however long, can overflow it.
fn parse_group(chars: &[char], pos: &mut usize) -> Option<BTreeMap<String, usize>> {
    // The innermost open group is last; the bottom entry is the whole formula.
    let mut open: Vec<BTreeMap<String, usize>> = vec![BTreeMap::new()];
    while *pos < chars.len() {
        let c = chars[*pos];
        let group = if c == '(' {
            if open.len() > MAX_GROUP_DEPTH {
                return None;
            }
            *pos += 1;
            open.push(BTreeMap::new());
            continue;
        } else if c == ')' && open.len() > 1 {
            *pos += 1;
            let inner = open.pop()?;
            if inner.is_empty() {
                return None;
            }
            inner
        } else if c.is_ascii_uppercase() {
            // Prefer the two-letter symbol (`Co`, `Cs`) when it is an element; a lowercase
            // letter that does not complete one (`Me`, `Et`) is not a formula.
            let two: Option<String> =
                chars.get(*pos + 1).filter(|n| n.is_ascii_lowercase()).map(|n| [c, *n].iter().collect());
            let symbol = match two {
                Some(sym) if atomic_weight(&sym).is_some() => {
                    *pos += 2;
                    sym
                }
                Some(_) => return None,
                None => {
                    let sym = c.to_string();
                    atomic_weight(&sym)?;
                    *pos += 1;
                    sym
                }
            };
            BTreeMap::from([(symbol, 1)])
        } else {
            return None;
        };
        let mut n = 0usize;
        let start = *pos;
        while let Some(d) = chars.get(*pos).and_then(|c| c.to_digit(10)) {
            n = n.checked_mul(10)?.checked_add(d as usize)?;
            *pos += 1;
        }
        let n = if *pos == start { 1 } else { n };
        if n == 0 {
            return None;
        }
        let counts = open.last_mut()?;
        for (el, k) in group {
            add(counts, el, k.checked_mul(n)?)?;
        }
    }
    // A group still open at the end of the text is unclosed.
    if open.len() == 1 { open.pop() } else { None }
}

/// Convenience: molecular weight of a drawn structure, in g/mol.
pub fn molecular_weight(mol: &Molecule) -> Option<f64> {
    MolecularFormula::of(mol).weight()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::molecule::BondOrder;
    use crate::reaction::demo;
    use crate::widget::rich_text::Script;

    fn plain(mol: &Molecule) -> String {
        MolecularFormula::of(mol).plain()
    }

    /// CH2–CH2 in brackets, a bond leaving each side to a bare carbon (the chain going on).
    fn polyethylene() -> (Molecule, Vec<u32>) {
        let mut m = Molecule::default();
        let ids: Vec<u32> =
            (0..4).map(|k| m.add_atom("C".into(), [k as f32 * 1.3, if k % 2 == 0 { 0.0 } else { -0.75 }], 0)).collect();
        for w in ids.windows(2) {
            m.add_bond(w[0], w[1], BondOrder::Single);
        }
        m.add_bracket(&[ids[1], ids[2]].into(), crate::molecule::BracketUsage::Sru);
        (m, ids)
    }

    /// `Ar` on a bond is aryl: no weight, rather than argon's. On its own it is argon.
    #[test]
    fn aryl_is_not_weighed_as_argon() {
        let mut m = Molecule::default();
        let ar = m.add_atom("Ar".into(), [0.0, 0.0], 0);
        assert_eq!(MolecularFormula::of(&m).weight(), Some(39.95));
        let c = m.add_atom("C".into(), [1.5, 0.0], 0);
        m.add_bond(ar, c, crate::molecule::BondOrder::Single);
        assert_eq!((MolecularFormula::of(&m).plain().as_str(), molecular_weight(&m)), ("CH3[Ar]", None));
    }

    #[test]
    fn a_repeat_unit_counts_once_with_its_end_groups() {
        // CH3–[CH2–CH2]n–CH3: the bare carbons are methyl end groups.
        let (m, _) = polyethylene();
        assert_eq!(plain(&m), "C4H10", "n = 1");
        let p = PolymerFormula::of(&m).unwrap();
        assert_eq!(p.plain(), "C2H6(C2H4)n");
        let rich = p.rich();
        assert_eq!(rich.spans.last().map(|s| (s.text.as_str(), s.style.script)), Some(("n", Script::Sub)));
        assert!(PolymerFormula::of(&demo::phenol()).is_none());
    }

    #[test]
    fn end_groups_stay_outside_the_unit() {
        // ClCH2–[CH2–CH2]n–CH3: the chloromethyl and the methyl are the end groups.
        let (mut m, ids) = polyethylene();
        let cl = m.add_atom("Cl".into(), [-1.3, -0.75], 0);
        m.add_bond(cl, ids[0], BondOrder::Single);
        assert_eq!(PolymerFormula::of(&m).unwrap().plain(), "C2H5Cl(C2H4)n");
        assert_eq!(plain(&m), "C4H9Cl");
    }

    #[test]
    fn a_numbered_repeat_unit_is_written_out_with_its_end_groups() {
        // CH3(CH2CH2O)3CH3.
        let m = crate::testkit::glyme("3");
        assert_eq!(plain(&m), "C8H18O3");
        assert!(PolymerFormula::of(&m).is_none(), "nothing left to write with n");
        assert_eq!(format!("{:.3}", MolecularFormula::of(&m).exact_mass().unwrap()), "162.126");
    }

    #[test]
    fn an_n_repeat_unit_keeps_its_end_groups() {
        let m = crate::testkit::glyme("n");
        let p = PolymerFormula::of(&m).unwrap();
        assert_eq!(p.plain(), "C2H6(C2H4O)n");
        assert_eq!(p.rest.plain(), "C2H6");
        assert_eq!(plain(&m), "C4H10O", "the values are those of n = 1");
    }

    #[test]
    fn a_multiple_group_multiplies() {
        // H3C–[CH2]3–CH3 drawn as one CH2 in brackets ×3: pentane.
        let mut m = Molecule::default();
        let ids: Vec<u32> = (0..3).map(|k| m.add_atom("C".into(), [k as f32 * 1.3, 0.0], 0)).collect();
        m.add_bond(ids[0], ids[1], BondOrder::Single);
        m.add_bond(ids[1], ids[2], BondOrder::Single);
        let id = m.add_bracket(&[ids[1]].into(), crate::molecule::BracketUsage::MultipleGroup).unwrap();
        if let Some(crate::molecule::PageObject::Bracket(b)) = m.object_by_id_mut(id) {
            b.label = "3".into();
        }
        assert_eq!(plain(&m), "C5H12");
        assert!(PolymerFormula::of(&m).is_none());
    }

    fn mw2(mol: &Molecule) -> String {
        format!("{:.2}", MolecularFormula::of(mol).weight().unwrap())
    }

    #[test]
    fn figure_species_formulas_and_weights() {
        for (mol, formula, mw) in [
            (demo::phenol(), "C6H6O", "94.11"),
            (demo::methyl_iodide(), "CH3I", "141.94"),
            (demo::potassium_carbonate(), "CK2O3", "138.20"),
            (demo::anisole(), "C7H8O", "108.14"),
        ] {
            assert_eq!(plain(&mol), formula);
            assert_eq!(mw2(&mol), mw, "MW of {formula}");
        }
    }

    #[test]
    fn parse_written_formulas() {
        let p = |t: &str| MolecularFormula::parse(t).map(|f| f.plain());
        assert_eq!(p("K2CO3").as_deref(), Some("CK2O3"));
        assert_eq!(p("Cs2CO3").as_deref(), Some("CCs2O3"));
        assert_eq!(p("NaHCO3").as_deref(), Some("CHNaO3"));
        assert_eq!(p("Ca(OH)2").as_deref(), Some("CaH2O2"));
        assert_eq!(p("H2O").as_deref(), Some("H2O"));
        assert_eq!(p("CO").as_deref(), Some("CO"));
        assert_eq!(p("Co").as_deref(), Some("Co"));
        assert_eq!(
            format!("{:.2}", MolecularFormula::parse("K2CO3").unwrap().weight().unwrap()),
            "138.20",
            "same MW as the drawn carbonate"
        );
        for text in ["", "cat.", "rt", "THF", "Et3N", "MeOH", "24", "h", "Ca(OH", "Ca)2", "()", "H0", "NBS", "Ar"] {
            assert_eq!(p(text), None, "{text:?} is not a formula");
        }
    }

    #[test]
    fn hill_order() {
        // Carbonate: C, then K before O. No hydrogens at all.
        assert_eq!(plain(&demo::potassium_carbonate()), "CK2O3");

        // Carbon-free: water is H2O, but KI/HI order alphabetically.
        let mut m = Molecule::default();
        let o = m.add_atom("O".into(), [0.0, 0.0], 0);
        let h = m.add_atom("H".into(), [1.5, 0.0], 0);
        m.add_bond(o, h, BondOrder::Single);
        assert_eq!(plain(&m), "H2O");

        let mut m = Molecule::default();
        let i = m.add_atom("I".into(), [0.0, 0.0], 0);
        let k = m.add_atom("K".into(), [1.5, 0.0], 0);
        m.add_bond(i, k, BondOrder::Single);
        assert_eq!(plain(&m), "IK", "no carbon → strictly alphabetical");

        // Halides sort alphabetically after H: CHBrClF.
        let mut m = Molecule::default();
        let c = m.add_atom("C".into(), [0.0, 0.0], 0);
        for (el, pos) in [("Br", [1.5, 0.0]), ("Cl", [-1.5, 0.0]), ("F", [0.0, 1.5])] {
            let x = m.add_atom(el.into(), pos, 0);
            m.add_bond(c, x, BondOrder::Single);
        }
        assert_eq!(plain(&m), "CHBrClF");
    }

    #[test]
    fn implicit_hydrogen_counting() {
        // A neutral lone atom carries no implicit H: the editor draws a bare "O".
        let mut m = Molecule::default();
        m.add_atom("O".into(), [0.0, 0.0], 0);
        assert_eq!(plain(&m), "O");

        // C-O: methanol drawn as two heavy atoms → CH3 + OH = CH4O.
        let mut m = Molecule::default();
        let c = m.add_atom("C".into(), [0.0, 0.0], 0);
        let o = m.add_atom("O".into(), [1.5, 0.0], 0);
        m.add_bond(c, o, BondOrder::Single);
        assert_eq!(plain(&m), "CH4O");

        // The same molecule with the hydroxyl H drawn explicitly must not double-count it.
        let h = m.add_atom("H".into(), [3.0, 0.0], 0);
        m.add_bond(o, h, BondOrder::Single);
        assert_eq!(plain(&m), "CH4O", "a folded H is counted once");

        // Multiple bonds consume valence: acetone C3H6O, acetonitrile C2H3N.
        let mut m = Molecule::default();
        let c1 = m.add_atom("C".into(), [0.0, 0.0], 0);
        let c2 = m.add_atom("C".into(), [1.5, 0.0], 0);
        let c3 = m.add_atom("C".into(), [3.0, 0.0], 0);
        let o = m.add_atom("O".into(), [1.5, -1.5], 0);
        m.add_bond(c1, c2, BondOrder::Single);
        m.add_bond(c2, c3, BondOrder::Single);
        m.add_bond(c2, o, BondOrder::Double);
        assert_eq!(plain(&m), "C3H6O");

        let mut m = Molecule::default();
        let c1 = m.add_atom("C".into(), [0.0, 0.0], 0);
        let c2 = m.add_atom("C".into(), [1.5, 0.0], 0);
        let n = m.add_atom("N".into(), [3.0, 0.0], 0);
        m.add_bond(c1, c2, BondOrder::Single);
        m.add_bond(c2, n, BondOrder::Triple);
        assert_eq!(plain(&m), "C2H3N");

        // Charge shifts the valence the same way the label does: an ammonium N takes 4 H.
        let mut m = Molecule::default();
        let c = m.add_atom("C".into(), [0.0, 0.0], 0);
        let n = m.add_atom("N".into(), [1.5, 0.0], 1);
        m.add_bond(c, n, BondOrder::Single);
        assert_eq!(plain(&m), "CH6N", "CH3-NH3+ (charge is not shown in the formula)");

        // ...but a cationic carbon loses one: the ethyl cation CH3-CH2+ is C2H5, not C2H7.
        let mut m = Molecule::default();
        let c1 = m.add_atom("C".into(), [0.0, 0.0], 0);
        let c2 = m.add_atom("C".into(), [1.5, 0.0], 1);
        m.add_bond(c1, c2, BondOrder::Single);
        assert_eq!(plain(&m), "C2H5", "CH3-CH2+ (a carbocation has valence 3)");

        // Elements with no standard valence take no implicit H (K in the carbonate).
        let mut m = Molecule::default();
        let k = m.add_atom("K".into(), [0.0, 0.0], 0);
        let o = m.add_atom("O".into(), [1.5, 0.0], 0);
        m.add_bond(k, o, BondOrder::Single);
        assert_eq!(plain(&m), "HKO", "only the O picks up an implicit H");
    }

    #[test]
    fn subscripts_are_real_subscript_spans() {
        let rich = MolecularFormula::of(&demo::phenol()).rich();
        let spans: Vec<(&str, Script)> = rich.spans.iter().map(|s| (s.text.as_str(), s.style.script)).collect();
        assert_eq!(
            spans,
            vec![
                ("C", Script::Normal),
                ("6", Script::Sub),
                ("H", Script::Normal),
                ("6", Script::Sub),
                ("O", Script::Normal),
            ]
        );
        // A count of 1 is not written out.
        let flat: String =
            MolecularFormula::of(&demo::methyl_iodide()).rich().spans.iter().map(|s| s.text.as_str()).collect();
        assert_eq!(flat, "CH3I");
    }

    /// Unknown labels (`R`) leave the MW unknown; known group labels count as what they expand into.
    #[test]
    fn group_labels_weigh_what_they_expand_into_and_unknown_ones_nothing() {
        let on_methyl = |label: &str| {
            let mut m = Molecule::default();
            let c = m.add_atom("C".into(), [0.0, 0.0], 0);
            let g = m.add_atom(label.into(), [1.5, 0.0], 0);
            m.add_bond(c, g, BondOrder::Single);
            MolecularFormula::of(&m)
        };
        for label in ["Xyz", "R", "OAr"] {
            let f = on_methyl(label);
            assert_eq!(f.weight(), None, "{label}");
            assert_eq!(f.unknown_elements(), vec![label]);
        }
        assert_eq!(on_methyl("OMe").plain(), "C2H6O", "dimethyl ether");
        assert_eq!(on_methyl("Ts").plain(), "C8H10O2S", "methyl tolyl sulfone");
        assert_eq!(on_methyl("Ph").plain(), "C7H8", "toluene");
        // `Pr` is propyl in a label, as it is for Expand: butane, not methylpraseodymium.
        assert_eq!(on_methyl("Pr").plain(), "C4H10");
        assert_eq!(on_methyl("OPr").plain(), "C4H10O");
    }

    /// Labels with ligand abbreviations count as what they spell; an unknown unit means no weight.
    #[test]
    fn complex_labels_count_their_groups() {
        let lone = |label: &str| {
            let mut m = Molecule::default();
            m.add_atom(label.into(), [0.0, 0.0], 0);
            MolecularFormula::of(&m)
        };
        assert_eq!(lone("Pd(OAc)2").plain(), "C4H6O4Pd");
        assert_eq!(format!("{:.2}", lone("Pd(OAc)_2").weight().unwrap()), "224.51");
        assert_eq!(lone("Pd(PPh_3)_4").plain(), "C72H60P4Pd");
        assert_eq!(lone("Cu(OTf)2").plain(), "C2CuF6O6S2");
        let unknown = lone("[(TEMDA)Zn(OH)(OTf)]3");
        assert_eq!(unknown.weight(), None, "never a partial weight");
        assert_eq!(unknown.unknown_elements(), vec!["TEMDA"]);
        assert_eq!(unknown.plain(), "TEMDA");
        assert_eq!(
            MolecularFormula::of_label("[(TEMDA)Zn(OH)(OTf)]3"),
            Err(LabelFormulaError::UnknownGroup("TEMDA".into()))
        );
        assert_eq!(MolecularFormula::of_label("C"), Err(LabelFormulaError::NotAFormula));
        // Nested parentheses, lower-case names and full-width brackets, as the label is typed.
        for label in
            ["((Ph3P)2Pd(OAc))2", "((Ph_3P)_2Pd(OAc))_2", "\u{ff08}\u{ff08}Ph3P\u{ff09}2Pd(OAc)\u{ff09}\u{ff12}"]
        {
            assert_eq!(lone(label).plain(), "C76H66O4P4Pd2", "{label}");
            assert_eq!(format!("{:.2}", lone(label).weight().unwrap()), "1380.10", "{label}");
        }
        // Unbalanced brackets: the whole label is unknown, with no weight.
        let open = lone("((Ph3P)2Pd(OAc)2");
        assert_eq!(open.weight(), None);
        assert_eq!(open.unknown_elements(), vec!["((Ph3P)2Pd(OAc)2"]);
        assert_eq!(MolecularFormula::of_label("((Ph3P)2Pd(OAc)2"), Err(LabelFormulaError::UnbalancedBrackets));
    }

    /// A formula label (`NaH`, `CN`) counts what it spells, with no implicit hydrogens.
    #[test]
    fn formula_labels_count_as_the_atoms_they_spell() {
        let lone = |label: &str| {
            let mut m = Molecule::default();
            m.add_atom(label.into(), [0.0, 0.0], 0);
            MolecularFormula::of(&m)
        };
        let on_methyl = |label: &str| {
            let mut m = Molecule::default();
            let c = m.add_atom("C".into(), [0.0, 0.0], 0);
            let g = m.add_atom(label.into(), [1.5, 0.0], 0);
            m.add_bond(c, g, BondOrder::Single);
            MolecularFormula::of(&m)
        };
        let weight = |f: &MolecularFormula| format!("{:.2}", f.weight().unwrap());

        let nah = lone("NaH");
        assert_eq!(nah.plain(), "HNa");
        assert_eq!(weight(&nah), "24.00");
        assert_eq!(weight(&lone("LiAlH4")), "37.95");
        // H3C–CN is acetonitrile and H3C–CHO acetaldehyde — not CH2–NH2 or C–H–OH.
        assert_eq!(on_methyl("CN").plain(), "C2H3N");
        assert_eq!(weight(&on_methyl("CN")), "41.05");
        assert_eq!(on_methyl("CHO").plain(), "C2H4O");
        assert_eq!(weight(&on_methyl("CHO")), "44.05");
        // Counts written as subscripts (the markup a CDX label is read into) count too.
        assert_eq!(on_methyl("CH_3").plain(), "C2H6");
        assert_eq!(on_methyl("CH3").plain(), "C2H6");
        // Group names count as their groups.
        assert_eq!(lone("NaOMe").plain(), "CH3NaO");
        assert_eq!(weight(&lone("NaOMe")), "54.02");
        assert_eq!(lone("NBS").weight(), None, "an abbreviation, as for arrow text");
    }

    /// Counts too large for `usize` make a formula unknown, without panicking or wrapping.
    #[test]
    fn overflowing_counts_are_unknown() {
        let lone = |label: &str| {
            let mut m = Molecule::default();
            m.add_atom(label.into(), [0.0, 0.0], 0);
            MolecularFormula::of(&m)
        };
        let max = usize::MAX;
        let half = usize::MAX / 2 + 1;
        let quarter = usize::MAX / 4 + 1;
        for text in [
            format!("C{max}C"),          // the same element twice
            format!("(C{max})2"),        // a group's count
            format!("((C{quarter})2)2"), // the outer of nested groups
            format!("(C{half}H)2"),      // one element of a group
        ] {
            assert_eq!(MolecularFormula::parse(&text), None, "{text}");
            let f = lone(&text);
            assert_eq!(f.weight(), None, "{text}");
            assert_eq!(f.unknown_elements(), vec![text.as_str()], "the label stays unknown");
        }

        // Each label alone is countable; together they are not.
        let mut m = Molecule::default();
        let a = m.add_atom(format!("C{half}"), [0.0, 0.0], 0);
        let b = m.add_atom(format!("C{half}"), [1.5, 0.0], 0);
        m.add_bond(a, b, BondOrder::Single);
        assert_eq!(MolecularFormula::of(&m).weight(), None);
        assert!(PolymerFormula::of(&m).is_none());
        // Nor is a huge label next to a drawn carbon (whose implicit hydrogens count).
        let mut m = Molecule::default();
        let a = m.add_atom(format!("C{max}"), [0.0, 0.0], 0);
        let c = m.add_atom("C".into(), [1.5, 0.0], 0);
        m.add_bond(a, c, BondOrder::Single);
        assert_eq!(molecular_weight(&m), None);
    }

    /// Parentheses nested far past [`MAX_GROUP_DEPTH`] leave the formula unknown without
    /// overflowing a small stack.
    #[test]
    fn deeply_nested_labels_are_unknown_without_recursion() {
        // (Made here: what is to need no stack is the reading.)
        formula_groups();
        let deep = format!("{}C{}", "(".repeat(20_000), ")".repeat(20_000));
        let just_deep = format!("{}C{}", "(".repeat(MAX_GROUP_DEPTH), ")".repeat(MAX_GROUP_DEPTH));
        let too_deep = format!("{}C{}", "(".repeat(MAX_GROUP_DEPTH + 1), ")".repeat(MAX_GROUP_DEPTH + 1));
        let result = std::thread::Builder::new()
            .stack_size(64 * 1024)
            .spawn(move || {
                let mut m = Molecule::default();
                m.add_atom(deep.as_str().into(), [0.0, 0.0], 0);
                let f = MolecularFormula::of(&m);
                (
                    f.weight(),
                    f.unknown_elements() == vec![deep.as_str()],
                    MolecularFormula::parse(&just_deep).map(|f| f.plain()),
                    MolecularFormula::parse(&too_deep),
                )
            })
            .unwrap()
            .join()
            .unwrap();
        assert_eq!(result.0, None, "no MW");
        assert!(result.1, "the label stays unknown");
        assert_eq!(result.2.as_deref(), Some("C"), "nesting up to the limit still counts");
        assert_eq!(result.3, None, "one level more is refused");
        assert_eq!(MolecularFormula::parse("Ca((OH)2)3").map(|f| f.plain()).as_deref(), Some("CaH6O6"));
    }

    /// The same of a label with bonds, which is read as Expand reads it, and of one next to a label: names
    /// from a file may be anything.
    #[test]
    fn hostile_labels_with_bonds_are_unknown_without_recursion() {
        formula_groups();
        let start = std::time::Instant::now();
        std::thread::Builder::new()
            .stack_size(256 * 1024)
            .spawn(|| {
                for text in [
                    format!("{}{}", "_{C".repeat(20_000), "}".repeat(20_000)),
                    format!("{}C{}", "(".repeat(20_000), ")".repeat(20_000)),
                    "CH2OMe".repeat(20_000) + "q",
                    "{".repeat(20_000),
                    "//".repeat(20_000),
                ] {
                    let mut m = Molecule::default();
                    let ids = [text.as_str(), "C", "q"].map(|l| m.add_atom(l.into(), [0.0, 0.0], 0));
                    for (a, b) in [(0, 1), (0, 2), (1, 2)] {
                        m.add_bond(ids[a], ids[b], BondOrder::Double);
                    }
                    assert_eq!(MolecularFormula::of(&m).weight(), None);
                }
            })
            .unwrap()
            .join()
            .unwrap();
        assert!(start.elapsed() < std::time::Duration::from_secs(5), "{:?}", start.elapsed());
    }

    /// Markup groups nested past [`MAX_GROUP_DEPTH`] (`_{C_{C…}}`) leave a label unknown.
    #[test]
    fn deeply_nested_markup_labels_are_unknown() {
        let lone = |label: &str| {
            let mut m = Molecule::default();
            m.add_atom(label.into(), [0.0, 0.0], 0);
            MolecularFormula::of(&m)
        };
        let nested = |n: usize| format!("{}{}", "_{C".repeat(n), "}".repeat(n));

        let deep = nested(16_000);
        let f = lone(&deep);
        assert_eq!(f.weight(), None, "no MW");
        assert_eq!(f.unknown_elements(), vec![deep.as_str()], "the label stays unknown");
        assert_eq!(lone(&nested(MAX_GROUP_DEPTH + 1)).weight(), None, "one level more is refused");
        assert_eq!(
            MolecularFormula::of_label(&nested(MAX_GROUP_DEPTH)).ok().map(|f| f.plain()),
            Some(format!("C{MAX_GROUP_DEPTH}")),
            "nesting up to the limit still counts"
        );
        assert_eq!(lone("H_{2}O").plain(), "H2O");
        assert_eq!(lone("CH_{3}").plain(), "CH3");
        assert_eq!(MolecularFormula::of_label("NH_{4}^{+}").ok(), None, "a charge is still refused");
    }

    /// Every element up to uranium with an IUPAC standard atomic weight is in the table.
    #[test]
    fn every_element_with_a_standard_weight_has_one() {
        const NO_STANDARD_WEIGHT: [&str; 8] = ["Tc", "Pm", "Po", "At", "Rn", "Fr", "Ra", "Ac"];
        for z in 1..=92 {
            let el = crate::molecule::elements::symbol(z).unwrap();
            if NO_STANDARD_WEIGHT.contains(&el) {
                continue;
            }
            assert!(atomic_weight(el).is_some(), "no atomic weight for {el} (Z = {z})");
        }
        assert_eq!(atomic_weight("Er").map(|w| format!("{w:.2}")).as_deref(), Some("167.26"));
        // `Ac` is the acetyl group label in this editor, `Ts` the tosyl one: never an element.
        assert_eq!(atomic_weight("Ac"), None);
        assert_eq!(atomic_weight("Ts"), None);
    }
}
