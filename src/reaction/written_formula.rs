//! The formula of a substance written over an arrow (`Fe(acac)3`, `[Ir(COD)Cl]2`, `iPrMgCl`), or none.
//!
//! A label's reader ([`of_label`](MolecularFormula::of_label)) takes the likeliest reading, and its
//! groups are what is bonded to the rest of a drawing. Here a wrong mass would be weighed out, so a name
//! has a formula only when there is one way to read it:
//!
//! * Every way to cut the name into elements and [groups](TABLE) is tried. Two that differ
//!   (`PtBu2Me`: platinum, or phosphorus with *tert*-butyls) make none.
//! * Where a ligand's name stands, it is the ligand: the whole content of a bracket (`(COD)`), or the
//!   longest that begins there (`IPrCuCl` is no iodine). It is a whole molecule, so it counts only beside a
//!   metal.
//! * Bare capitals in a row are an abbreviation, whatever elements they spell (`(NHC)`, `MoOPH`), but
//!   for those organic formulas have (`HCO`, `NCO`). So are capitals alone in a bracket, and a number in Roman
//!   ones (`Pd(II)`).
//! * What no molecule can be (an open bond, too many hydrogens, `MgBr`) is a slip or a part of something.

use std::collections::{BTreeMap, HashMap};
use std::sync::OnceLock;

use super::formula::{MolecularFormula, atomic_weight};
use super::label_formula::formula_groups;

type Counts = BTreeMap<String, usize>;

/// What a group is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Role {
    /// Bonded or an anion: `Ph`, `Ac`, `acac`.
    Part,
    /// A molecule of its own: `cod`, `THF`.
    Ligand,
    /// Counts only behind boron: `Bpin`, `HBcat`.
    OnBoron,
}

/// `role formula names`: `s` bonded, `l` a ligand, `b` on boron; in capitals only where it is all there is in
/// a bracket.
const TABLE: &str = "\
s CH3 Me
s C2H5 Et
s C3H7 Pr|nPr|n-Pr|iPr|i-Pr
s C4H9 Bu|nBu|n-Bu|iBu|i-Bu|sBu|s-Bu|tBu|t-Bu
s C5H11 tAm|t-Am
s C6H11 Cy
s C10H15 Ad|Cp*
s C6H5 Ph
s C7H7 Bn|Tol|o-tol|o-Tol|p-tol|p-Tol|m-tol|m-Tol
s C9H11 Mes
s C2H3 vinyl
s C3H5 allyl
s C9H9 cinnamyl
s C7H5O Bz
s C2H3O Ac
s C5H9O Piv
s C7H7O2S Ts
s CH3O2S Ms
s CF3O2S Tf
s C6H4NO4S Ns
s C5H9O2 Boc
s C8H7O2 Cbz
s C15H11O2 Fmoc
s C4H5O2 Alloc
s C3H2Cl3O2 Troc
s C4H4NO2 Su
s C3H9Si TMS
s C6H15Si TES|TBS|TBDMS
s C9H21Si TIPS
s C16H19Si TBDPS
s C2H5O MOM
s C4H9O2 MEM
s C6H15OSi SEM
s C8H9O PMB
s C19H15 Tr|Trt
s C21H19O2 DMTr
s C5H7O2 acac
s C5H5 Cp
s C16H20O4 esp
s C11H8N ppy
s C6H18NSi2 HMDS|hmds
s C32H16N8 Pc
s C12H27P PtBu3
S C2F3O2 TFA
b C6H12O2 pin|Pin
b C6H4O2 cat
L C8H12 COD
l C8H12 cod
L C8H14 COE|coe
L C7H8 NBD|nbd
l C17H14O dba|DBA
L C25H22P2 DPPM
l C25H22P2 dppm
L C26H24P2 DPPE
l C26H24P2 dppe
L C27H26P2 DPPP
l C27H26P2 dppp
L C28H28P2 DPPB
l C28H28P2 dppb
L C34H28FeP2 DPPF
l C34H28FeP2 dppf
l C30H24P2 dppbz
l C26H44FeP2 dtbpf
l C22H36FeP2 dippf
l C6H16P2 dmpe
l C10H24P2 depe
l C26H48P2 dcpe|dcype
l C44H32P2 BINAP|binap|Binap
l C39H32OP2 Xantphos|XantPhos|xantphos
l C33H49P XPhos|Xphos
l C26H35O2P SPhos|Sphos
l C30H43O2P RuPhos|Ruphos
l C29H45P tBuXPhos|t-BuXPhos
l C35H53O2P BrettPhos
l C31H49O2P tBuBrettPhos|t-BuBrettPhos
l C20H27P JohnPhos
l C26H36NP DavePhos
l C24H31P CyJohnPhos
l C36H28OP2 DPEPhos|DPEphos
l C36H27NOP2 NiXantphos
l C16H28NP amphos|AmPhos|Amphos
l C10H8N2 bpy|bipy|Bpy
l C18H24N2 dtbbpy|dtbpy
l C12H12N2 dmbpy
l C15H11N3 terpy|tpy
l C12H8N2 phen
L C5H5N py|Py|pyr|pyridine
L C2H8N2 en
l C6H16N2 TMEDA|tmeda
l C7H10N2 DMAP
l C6H12N2 DABCO|dabco
L C9H16N2 DBU
l C4H8O THF|thf
l C3H7NO DMF|dmf
l C2H6OS DMSO|dmso
L C4H9NO DMA
L C5H9NO NMP
l C4H10O2 DME|dme|glyme
l C6H14O3 diglyme
L C2H6S DMS|dms
L C10H14 p-cymene|cymene
L C6H6 benzene
l C27H36N2 IPr
l C27H38N2 SIPr
l C21H24N2 IMes
l C21H26N2 SIMes
l C15H24N2 ICy
l C11H20N2 ItBu
l C23H32N2 IAd
";

struct Group {
    counts: Counts,
    role: Role,
    /// Only as all there is in a bracket.
    alone: bool,
}

fn table() -> &'static HashMap<&'static str, Group> {
    static GROUPS: OnceLock<HashMap<&'static str, Group>> = OnceLock::new();
    GROUPS.get_or_init(|| {
        let mut groups = HashMap::new();
        for line in TABLE.lines() {
            let mut fields = line.splitn(3, ' ');
            let (Some(role), Some(formula), Some(names)) = (fields.next(), fields.next(), fields.next()) else {
                continue;
            };
            let Some(formula) = MolecularFormula::parse(formula) else { continue };
            for name in names.split('|') {
                let counts = formula.counts.iter().cloned().collect();
                let role = match role {
                    "s" | "S" => Role::Part,
                    "b" => Role::OnBoron,
                    _ => Role::Ligand,
                };
                groups.insert(name, Group { counts, role, alone: line.starts_with(['S', 'L']) });
            }
        }
        groups
    })
}

/// The longest name of a group, in characters.
const LONGEST: usize = 13;

const NONMETALS: [&str; 16] = ["H", "D", "B", "C", "N", "O", "F", "Si", "P", "S", "Cl", "As", "Se", "Br", "Te", "I"];

pub(super) fn is_metal(element: &str) -> bool {
    atomic_weight(element).is_some() && !NONMETALS.contains(&element) && !GASES.contains(&element)
}

const GASES: [&str; 5] = ["He", "Ne", "Ar", "Kr", "Xe"];

/// Whether `formula` has a metal in it.
pub(super) fn has_metal(formula: &MolecularFormula) -> bool {
    formula.counts.iter().any(|(el, _)| is_metal(el))
}

fn is_element(symbol: &str) -> bool {
    // `Pr` is propyl here; see `may_be_praseodymium`.
    symbol != "Pr" && atomic_weight(symbol).is_some() && (symbol == "Xe" || !GASES.contains(&symbol))
}

/// One way to read a piece of a name.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Default)]
struct Reading {
    counts: Counts,
    /// It holds a ligand, or something else only a metal holds.
    of_metal: bool,
    of_boron: bool,
}

impl Reading {
    fn of(group: &Group) -> Self {
        Self {
            counts: group.counts.clone(),
            of_metal: group.role == Role::Ligand,
            of_boron: group.role == Role::OnBoron,
        }
    }

    fn add(&mut self, other: &Reading, times: usize) -> Option<()> {
        for (el, n) in &other.counts {
            let total = self.counts.entry(el.clone()).or_default();
            *total = total.checked_add(n.checked_mul(times)?)?;
        }
        self.of_metal |= other.of_metal;
        self.of_boron |= other.of_boron;
        Some(())
    }
}

/// More ways than this to read a name are no reading.
const MOST: usize = 64;
/// Names longer than this, in characters, are none of a substance.
const LONGEST_NAME: usize = 100;
const DEEPEST: usize = 6;

/// The formula of `name`, one substance without the dots of an adduct; see the [module docs](self).
pub(super) fn written_formula(name: &str) -> Option<MolecularFormula> {
    let chars: Vec<char> = name.chars().filter(|c| !matches!(c, '=' | '≡')).collect();
    if chars.is_empty() || chars.len() > LONGEST_NAME || is_misspelt(name) || may_be_praseodymium(name) {
        return None;
    }
    if let Some(group) = table().get(name) {
        let formula = MolecularFormula::from_counts(group.counts.clone());
        return (group.role == Role::Ligand).then_some(formula);
    }
    // Those the app adds; written by their formulas, not drawn.
    let groups = formula_groups();
    let own = |g: &&super::FormulaGroup| g.written && (g.name == name || g.aliases.iter().any(|a| a == name));
    if let Some(group) = groups.groups().iter().rfind(own) {
        return Some(group.formula.clone()).filter(whole);
    }
    let mut readings = unit(&chars, 0)?;
    readings.retain(|r| {
        let metal = r.counts.keys().any(|el| is_metal(el));
        (!r.of_metal || metal) && (!r.of_boron || r.counts.contains_key("B"))
    });
    let mut formulas: Vec<Counts> = readings.into_iter().map(|r| r.counts).collect();
    formulas.sort();
    formulas.dedup();
    let [counts] = <[Counts; 1]>::try_from(formulas).ok()?;
    let hacac = matches!(name, "Hacac" | "acacH");
    if name.contains("acac") && !hacac && !counts.keys().any(|el| is_metal(el)) {
        return None;
    }
    Some(MolecularFormula::from_counts(counts)).filter(whole)
}

/// Capitals where a small letter was meant: `CO(OAc)2` for cobalt's, `CS2CO3`, `HC1`.
fn is_misspelt(name: &str) -> bool {
    /// What a carbonyl between brackets holds.
    const ON_CARBONYL: [&str; 7] = ["NH2", "NHNH2", "OMe", "OEt", "OPh", "OCH3", "OCCl3"];
    if let Some(rest) = name.strip_prefix("CO(") {
        return !ON_CARBONYL.iter().any(|on| rest == format!("{on})2"));
    }
    // Supercritical, too.
    name.starts_with("SCCO")
        || name.starts_with("CS2C")
        || name.starts_with("CSC")
        || name.starts_with("COCO")
        || name.starts_with("COSO")
}

/// Whether the `Pr` that `name` begins with may be the metal: `Pr(OTf)3`, `PrCl3`, `Pr6O11`.
fn may_be_praseodymium(name: &str) -> bool {
    let digit = |c: char| c.is_ascii_digit();
    let Some(rest) = name.strip_prefix("Pr").map(|rest| rest.trim_start_matches(digit)) else { return false };
    // One element and how many of it.
    let element = rest.trim_end_matches(digit);
    let n: usize = rest[element.len()..].parse().unwrap_or(1);
    rest.starts_with(['(', '[']) || (is_element(element) && n >= if element == "O" { 2 } else { 3 })
}

/// Whether this can be all there is of a molecule.
fn whole(formula: &MolecularFormula) -> bool {
    let counts = &formula.counts;
    let count = |el: &str| counts.iter().find(|(own, _)| own == el).map_or(0, |(_, n)| *n);
    if formula.weight().is_none() {
        return false;
    }
    let halogens = count("F") + count("Cl") + count("Br") + count("I");
    if counts.iter().all(|(el, _)| is_metal(el)) {
        // An alloy, `Zn(Hg)`; `[Pd]`, some compound of it.
        return false;
    }
    if count("Xe") > 0 {
        return formula.plain() == "F2Xe";
    }
    if has_metal(formula) {
        // A Grignard's end alone, a halide with one too many.
        let charge = |el: &str| match el {
            "Li" | "Na" | "K" | "Rb" | "Cs" => Some(1),
            "Mg" | "Ca" | "Sr" | "Ba" | "Zn" | "Cd" => Some(2),
            "F" | "Cl" | "Br" | "I" => Some(0),
            _ => None,
        };
        let charges = counts.iter().map(|(el, n)| Some(charge(el)? * n)).sum::<Option<usize>>();
        if counts.len() > 1 && charges.is_some_and(|sum| sum != halogens) {
            return false;
        }
        // `AlC13`: a one for an l.
        let carbide = counts.iter().all(|(el, _)| el == "C" || is_metal(el)) && count("C") > 0;
        return !carbide || matches!(formula.plain().as_str(), "C8K" | "C2Ca" | "CW" | "CMo2");
    }
    if counts.len() == 1 {
        // `C1`, `S2`: compounds of a scheme.
        return false;
    }
    if counts.iter().all(|(el, _)| el == "C" || el == "O") {
        return matches!((count("C"), count("O")), (1, 1 | 2) | (3, 2));
    }
    // The elements of odd valence come in pairs.
    let odd = counts.iter().filter(|(el, _)| !["C", "O", "Si", "S", "Se", "Te"].contains(&el.as_str()));
    if odd.fold(0usize, |sum, (_, n)| sum ^ (n & 1)) != 0 {
        return false;
    }
    let plain = |el: &str| ["C", "H", "D", "N", "O", "S", "Si", "F", "Cl", "Br", "I"].contains(&el);
    let ends = halogens + count("H") + count("D");
    !counts.iter().all(|(el, _)| plain(el)) || ends <= 2 * (count("C") + count("Si")) + 2 + 3 * count("N")
}

/// The number at `at`, and where it ends: 1 where there is none. `None` for a zero, a one (no formula has
/// it: `HC1`), or one no formula has.
fn times(chars: &[char], at: usize) -> Option<(usize, usize)> {
    let digits = chars[at..].iter().take_while(|c| c.is_ascii_digit()).count();
    if digits == 0 {
        return Some((1, at));
    }
    let n: usize = chars[at..at + digits].iter().collect::<String>().parse().ok()?;
    (chars[at] != '0' && (2..1000).contains(&n)).then_some((n, at + digits))
}

/// Every way to read `chars`, a whole name or what a bracket holds.
fn unit(chars: &[char], depth: usize) -> Option<Vec<Reading>> {
    if chars.is_empty() || depth > DEEPEST {
        return None;
    }
    if depth > 0 {
        let text: String = chars.iter().collect();
        if let Some(group) = table().get(text.as_str()) {
            return Some(vec![Reading::of(group)]);
        }
        let groups = formula_groups();
        let own = |g: &&super::FormulaGroup| g.written && (g.name == text || g.aliases.contains(&text));
        if let Some(group) = groups.groups().iter().rfind(own) {
            let counts = group.formula.counts.iter().cloned().collect();
            return Some(vec![Reading { counts, of_metal: true, of_boron: false }]);
        }
        /// Those that are no abbreviation, and no number.
        const IN_CAPITALS: [&str; 22] = [
            "O", "H", "F", "S", "CO", "CN", "NC", "OH", "OD", "NO", "SH", "NH", "CH", "HF", "OCN", "NCO", "SCN", "NCS",
            "CHO", "COOH", "CNO", "ONO",
        ];
        if chars.iter().all(char::is_ascii_uppercase) && !IN_CAPITALS.contains(&text.as_str()) {
            return None;
        }
    }
    let mut all = vec![Reading::default()];
    let mut at = 0;
    while at < chars.len() {
        let (pieces, n, end) = if let Some(close) = closing(chars, at) {
            let (n, end) = times(chars, close + 1)?;
            (unit(&chars[at + 1..close], depth + 1)?, n, end)
        } else {
            let end = chars[at..].iter().position(|c| "()[]{}".contains(*c)).map_or(chars.len(), |n| at + n);
            if end == at {
                return None;
            }
            (run(&chars[at..end], depth == 0 && end - at == chars.len())?, 1, end)
        };
        let mut next = Vec::new();
        for so_far in &all {
            for piece in &pieces {
                let mut sum = so_far.clone();
                sum.add(piece, n)?;
                next.push(sum);
            }
        }
        next.sort();
        next.dedup();
        if next.is_empty() || next.len() > MOST {
            return None;
        }
        all = next;
        at = end;
    }
    Some(all)
}

/// Where the bracket that opens at `at` closes, each inside it closed by its own kind.
fn closing(chars: &[char], at: usize) -> Option<usize> {
    let mut open = Vec::new();
    for (i, c) in chars.iter().enumerate().skip(at) {
        match c {
            '(' => open.push(')'),
            '[' => open.push(']'),
            '{' => open.push('}'),
            ')' | ']' | '}' if open.pop() != Some(*c) => return None,
            _ => {}
        }
        if open.is_empty() {
            return (i > at).then_some(i);
        }
    }
    None
}

/// An element or a group with its number.
#[derive(Clone)]
struct Token {
    text: String,
    n: usize,
    /// `None`: an element.
    role: Option<Role>,
}

/// Every way to cut `chars`, which has no brackets, into tokens. `None` if there are too many. `all`: they are
/// all of a name.
fn run(chars: &[char], all: bool) -> Option<Vec<Reading>> {
    // From each place the ends that lead on, so that no way is begun that cannot be finished.
    let mut from: Vec<Vec<(Token, usize)>> = vec![Vec::new(); chars.len()];
    let mut ends = vec![false; chars.len() + 1];
    ends[chars.len()] = true;
    for at in (0..chars.len()).rev() {
        from[at] = tokens(chars, at).into_iter().filter(|(_, end)| ends[*end]).collect();
        ends[at] = !from[at].is_empty();
    }
    let mut readings = Vec::new();
    let mut ways: Vec<(Vec<Token>, usize)> = vec![(Vec::new(), 0)];
    let mut tried = 0;
    while let Some((way, at)) = ways.pop() {
        if at == chars.len() {
            tried += 1;
            if tried > MOST {
                return None;
            }
            if makes_sense(&way) && !(all && ends_open(&way)) {
                let mut sum = Reading::default();
                for token in &way {
                    let group = token.role.and_then(|_| table().get(token.text.as_str()));
                    let one = group.map_or_else(
                        || Reading { counts: Counts::from([(token.text.clone(), 1)]), ..Reading::default() },
                        Reading::of,
                    );
                    sum.add(&one, token.n)?;
                }
                readings.push(sum);
            }
            continue;
        }
        for (token, end) in &from[at] {
            let mut longer = way.clone();
            longer.push(token.clone());
            ways.push((longer, *end));
        }
    }
    Some(readings)
}

/// The tokens that can stand at `at`, each with where it and its number end.
fn tokens(chars: &[char], at: usize) -> Vec<(Token, usize)> {
    let mut found = Vec::new();
    let mut ligand = 0;
    for len in (1..=LONGEST.min(chars.len() - at)).rev() {
        if len < ligand {
            break;
        }
        let text: String = chars[at..at + len].iter().collect();
        let Some((n, end)) = times(chars, at + len) else { continue };
        if let Some(group) = table().get(text.as_str()).filter(|g| !g.alone) {
            // What ends in a digit is not half of another number.
            if text.ends_with(|c: char| c.is_ascii_digit()) && end > at + len {
                continue;
            }
            if group.role == Role::Ligand || text == "PtBu3" {
                ligand = len;
            }
            found.push((Token { text, n, role: Some(group.role) }, end));
        } else if len <= 2 && is_element(&text) {
            found.push((Token { text, n, role: None }, end));
        }
    }
    found
}

/// Whether the tokens of a run can stand so.
fn makes_sense(way: &[Token]) -> bool {
    let element = |t: &Token| t.role.is_none();
    for (k, token) in way.iter().enumerate() {
        let before = k.checked_sub(1).map(|k| &way[k]);
        let next = way.get(k + 1);
        if token.role == Some(Role::OnBoron) && before.is_none_or(|b| b.text != "B") {
            return false;
        }
        if element(token)
            && token.n == 1
            && let Some(next) = next.filter(|n| n.role == Some(Role::Part))
        {
            // An iodide is written the other way round: `ICy` is no iodocyclohexane.
            if token.text == "I" {
                return false;
            }
            // `SnBu4` is no sulfur with four butyls.
            if ["O", "S"].contains(&token.text.as_str()) && next.n > 2 {
                return false;
            }
        }
    }
    // `PdII`: a number.
    if way.windows(2).any(|two| two.iter().all(|t| (t.text.as_str(), t.n) == ("I", 1))) {
        return false;
    }
    // Of a phthalocyanine with fluorine it is not said where the hydrogens are.
    if way.iter().any(|t| t.text == "Pc") && way.iter().any(|t| ["F", "H"].contains(&t.text.as_str())) {
        return false;
    }
    // `MeOD` is sold as CD3OD.
    if let [.., group, oxygen, last] = way
        && group.role == Some(Role::Part)
        && (oxygen.text.as_str(), last.text.as_str()) == ("O", "D")
    {
        return false;
    }
    // Bare capitals in a row.
    let single = |t: &Token| element(t) && t.text.len() == 1;
    let mut k = 0;
    while k < way.len() {
        let mut end = k;
        while end < way.len() && single(&way[end]) && way[end].n == 1 {
            end += 1;
        }
        let bare = &way[k..end];
        let tail = way.get(end).filter(|t| single(t));
        // The metal of a salt before them.
        let bare = if bare.first().is_some_and(|t| is_metal(&t.text)) { &bare[1..] } else { bare };
        let organic = |t: &Token| ["H", "C", "N", "O", "S"].contains(&t.text.as_str());
        let salt = matches!(way.iter().map(|t| t.text.as_str()).collect::<String>().as_str(), "NOBF" | "NOPF");
        if bare.len() >= 3 && !bare.iter().all(organic) && !salt {
            return false;
        }
        // Deuterium is written where hydrogen would be, never in a row of capitals.
        if bare.len() + usize::from(tail.is_some()) >= 3 && bare.iter().chain(tail).any(|t| t.text == "D") {
            return false;
        }
        k = end.max(k) + 1;
    }
    true
}

/// `BocON`: a nitrogen left with bonds open.
fn ends_open(way: &[Token]) -> bool {
    let [others @ .., last] = way else { return false };
    let Some(before) = others.last() else { return false };
    // `Bu3N`, `Et2MeN`.
    let three = others.iter().all(|t| t.role == Some(Role::Part)) && others.iter().map(|t| t.n).sum::<usize>() == 3;
    (last.text.as_str(), last.n) == ("N", 1)
        && before.text != "C"
        && !three
        && !way.iter().any(|t| is_metal(&t.text) || t.text == "B")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_reads_as_it_is_written() {
        let mut names = std::collections::HashSet::new();
        for line in TABLE.lines() {
            let fields: Vec<&str> = line.splitn(3, ' ').collect();
            assert!(matches!(fields[0], "s" | "S" | "b" | "l" | "L"), "{line}");
            assert_eq!(MolecularFormula::parse(fields[1]).unwrap().plain(), fields[1], "{line}");
            for name in fields[2].split('|') {
                assert!(names.insert(name), "{name} is written twice");
                assert!(name.chars().count() <= LONGEST, "{name}");
            }
        }
    }
}
