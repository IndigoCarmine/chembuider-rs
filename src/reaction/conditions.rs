//! The text over or under an arrow, read as a chemist does: which substances it names, how much of
//! each, and what in it is no substance but a condition (`80 °C`, `overnight`, `N2 atmosphere`).
//!
//! # Items
//!
//! [`split_items`] cuts the text at commas (`,`, `，`, `、`), semicolons and line breaks; never
//! inside brackets, between the locants of a name (`1,2-dichloroethane`, `N,N-dimethylformamide`)
//! or in a decimal number (`1,5 eq`).
//!
//! # What an item is
//!
//! [`read_conditions`] takes the amounts, the conditions and the words that only qualify (`dry`,
//! `aq.`, `cat.`) out of an item. What is left is a name:
//!
//! * A substance of the [table](super::reagents), or a formula ([`MolecularFormula::of_label`]) that
//!   can stand by itself: not a lone group (`Ph`), a radical (`OAc`), or an abbreviation that happens
//!   to spell elements (`DIBS`).
//! * A mixture (`dioxane/H2O (4:1)`, `THF-H2O`) if all of its parts are such: an entry for each.
//! * `X in Y` is two entries, except that what a stock solution is made up in (`2.5 M nBuLi in
//!   hexanes`) is none.
//! * Anything else is a substance of that name with no formula: never a guess, and never dropped.
//!
//! An inert gas or air is a condition however it is written, a gas that reacts (`H2`, `O2`, `CO`) a
//! substance, its `atmosphere` or not.
//!
//! An item of amounts alone (`2 eq` after a comma or on a line of its own) is of the substance before
//! it. An amount that is a range, or for which a table has no field (mmol), is left out.

use super::formula::{MolecularFormula, atomic_weight};
use super::label_formula::formula_groups;
use super::reagents::{Kind, known};
use crate::molecule::PageText;
use crate::molecule::elements::GROUP_LABELS;
use crate::widget::fonts::display_text;

/// What is written of an item's quantity, in the units of [`Reactant`](super::Reactant).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Amounts {
    pub equivalents: Option<f64>,
    /// g.
    pub sample_mass: Option<f64>,
    pub percent_weight: Option<f64>,
    /// mol/L.
    pub molarity: Option<f64>,
    /// mL.
    pub volume: Option<f64>,
}

impl Amounts {
    fn fields(&mut self) -> [&mut Option<f64>; 5] {
        [&mut self.equivalents, &mut self.sample_mass, &mut self.percent_weight, &mut self.molarity, &mut self.volume]
    }

    /// Take from `other` what is not there yet.
    fn fill(&mut self, mut other: Amounts) {
        for (own, new) in self.fields().into_iter().zip(other.fields()) {
            *own = own.or(*new);
        }
    }

    /// Whether the two say nothing different of the same quantity.
    fn agree(mut self, mut other: Amounts) -> bool {
        self.fields().iter().zip(other.fields()).all(|(a, b)| a.is_none() || b.is_none() || **a == *b)
    }
}

/// A substance written over or under an arrow.
#[derive(Clone, Debug, PartialEq)]
pub struct WrittenReagent {
    /// As it is written, without its amounts.
    pub name: String,
    /// `None` when the name is not one that is known.
    pub formula: Option<MolecularFormula>,
    pub kind: Kind,
    pub amounts: Amounts,
}

impl WrittenReagent {
    fn unknown(name: String) -> Self {
        Self { name, formula: None, kind: Kind::Reagent, amounts: Amounts::default() }
    }
}

/// What `name` is told apart by: the same for every name of one substance (`EtOH`, `ethanol`).
pub fn identity(name: &str) -> &str {
    known(name).map_or(name, |k| k.name)
}

/// The characters of a page text as they are shown: no markup, Symbol text as Unicode.
pub fn plain_text(text: &PageText) -> String {
    let line = |line: crate::widget::rich_text::RichText| -> String {
        line.spans.iter().map(|s| display_text(s.style.font, &s.text).into_owned()).collect()
    };
    text.lines().into_iter().map(line).collect::<Vec<_>>().join("\n")
}

// --- Characters ---

/// `text` with one spelling for what is typed in several: full-width forms, subscript digits, the
/// dashes, primes, degree signs and the dots of an adduct.
fn normalized(text: &str) -> Vec<char> {
    let mut out = Vec::with_capacity(text.len());
    for c in text.chars() {
        if c == '\u{2103}' {
            out.extend(['°', 'C']);
            continue;
        }
        out.push(match c {
            '\u{ff01}'..='\u{ff5e}' => char::from_u32(c as u32 - 0xfee0).unwrap_or(c),
            '\u{2080}'..='\u{2089}' => char::from(b'0' + (c as u32 - 0x2080) as u8),
            '\u{2010}'..='\u{2015}' | '\u{2212}' => '-',
            '\u{2018}' | '\u{2019}' | '\u{2032}' | '\u{b4}' => '\'',
            '\u{2022}' | '\u{22c5}' | '\u{30fb}' | '\u{ff65}' | '\u{2219}' => '\u{b7}',
            '\u{2da}' | '\u{ba}' => '°',
            '\u{b5}' => 'μ',
            '\u{212b}' => 'Å',
            '\u{2206}' | '\u{25b3}' => 'Δ',
            '\r' | '\u{2028}' => '\n',
            c if c != '\n' && c.is_whitespace() => ' ',
            c => c,
        });
    }
    out
}

/// For each bracket that is closed by its own kind, where; other brackets are characters like any.
fn closers(chars: &[char]) -> Vec<Option<usize>> {
    let mut close = vec![None; chars.len()];
    let mut open: Vec<usize> = Vec::new();
    for (i, c) in chars.iter().enumerate() {
        let kind = match c {
            '(' | '[' | '{' => {
                open.push(i);
                continue;
            }
            ')' => '(',
            ']' => '[',
            '}' => '{',
            _ => continue,
        };
        if let Some(k) = open.iter().rposition(|&o| chars[o] == kind) {
            close[open[k]] = Some(i);
            open.truncate(k);
        }
    }
    close
}

/// The places of `chars` that are in no brackets, in order.
fn outside(chars: &[char]) -> Vec<usize> {
    let close = closers(chars);
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        out.push(i);
        i = close[i].map_or(i + 1, |c| c + 1);
    }
    out
}

fn string(chars: &[char]) -> String {
    chars.iter().collect::<String>().trim().to_string()
}

// --- Splitting ---

/// Letters and words that say where in a molecule something is, or how it lies.
const PLACES: [&str; 22] = [
    "N", "O", "S", "P", "R", "E", "Z", "D", "L", "o", "m", "p", "α", "β", "γ", "cis", "trans", "syn", "anti", "endo",
    "exo", "rac",
];

/// The run of letters, digits and primes from `from` on, and its end.
fn run(chars: &[char], from: usize) -> (String, usize) {
    let end = chars[from..].iter().position(|c| !c.is_alphanumeric() && *c != '\'').map_or(chars.len(), |n| from + n);
    (chars[from..end].iter().collect(), end)
}

/// Whether `run` is a locant: `2`, `4'`, `1H`, `3a`, `N`, `cis`. (`N2` is dinitrogen; see `on_atom`.)
fn is_locant(run: &str) -> bool {
    let run = run.trim_end_matches('\'');
    let digits = run.chars().take_while(char::is_ascii_digit).count();
    let rest = &run[digits..];
    PLACES.contains(&run) || ((1..=2).contains(&digits) && (rest.is_empty() || matches!(rest, "H" | "a" | "b" | "c")))
}

/// `N1`, `O2`: a locant only beside another (`N1,N3-dimethylurea`).
fn on_atom(run: &str) -> bool {
    let mut c = run.trim_end_matches('\'').chars();
    matches!(c.next(), Some('N' | 'O')) && c.next().is_some_and(|c| c.is_ascii_digit()) && c.next().is_none()
}

/// Whether the comma at `at` belongs to the name or number it is in, of the item from `start` on.
fn comma_within(chars: &[char], start: usize, at: usize) -> bool {
    let from = (start..at).rev().take_while(|&k| chars[k].is_alphanumeric() || chars[k] == '\'').last();
    let Some(from) = from else { return false };
    let left: String = chars[from..at].iter().collect();
    let spaces = chars[at + 1..].iter().take_while(|c| **c == ' ').count();
    let mut next = at + 1 + spaces;
    let number = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit());
    let (right, after) = run(chars, next);
    let atoms = on_atom(&left) && on_atom(&right);
    if !(is_locant(&left) || atoms) {
        let digits = right.chars().take_while(char::is_ascii_digit).count();
        // `125,5 mg`.
        return spaces == 0 && number(&left) && digits > 0 && chars.get(after) != Some(&'-');
    }
    if spaces > 0 {
        // With a space it may as well be the end of an item: only a name that begins so is one.
        let begins = chars[start..from].iter().all(|c| c.is_whitespace());
        let goes_on = from >= start + 2 && chars[from - 1] == '-' && chars[from - 2].is_alphabetic();
        if !begins && !goes_on {
            return false;
        }
    }
    loop {
        let (word, end) = run(chars, next);
        if !(is_locant(&word) || (atoms && on_atom(&word))) {
            // `1,5 eq`, `0,5mmol`.
            let digits = word.chars().take_while(char::is_ascii_digit).count();
            return next == at + 1 && number(&left) && digits > 0;
        }
        match chars.get(end) {
            Some(',' | ':') => next = end + 1 + chars[end + 1..].iter().take_while(|c| **c == ' ').count(),
            Some('-') => return chars.get(end + 1).is_some_and(|c| c.is_alphanumeric() || "([{".contains(*c)),
            _ => return next == at + 1 && number(&left) && number(&word),
        }
    }
}

fn split(chars: &[char]) -> Vec<Vec<char>> {
    let mut items = Vec::new();
    let mut start = 0;
    for i in outside(chars) {
        let ends = match chars[i] {
            ';' | '\n' => true,
            ',' | '、' => !comma_within(chars, start, i),
            _ => false,
        };
        if ends {
            items.push(chars[start..i].to_vec());
            start = i + 1;
        }
    }
    items.push(chars[start..].to_vec());
    items.retain(|item| item.iter().any(|c| !c.is_whitespace()));
    for c in items.iter_mut().flatten().filter(|c| **c == '\n') {
        *c = ' ';
    }
    items
}

/// The items of `text` (plain text, no markup), each trimmed; see the [module docs](self).
pub fn split_items(text: &str) -> Vec<String> {
    split(&normalized(text)).iter().map(|item| string(item)).collect()
}

// --- Words ---

/// Conditions, in small letters.
const CONDITIONS: &[&str] = &[
    "ambient temperature",
    "ambient temp.",
    "ambient temp",
    "ambient pressure",
    "ambient",
    "atmosphere",
    "atmospheric pressure",
    "atmospheric",
    "atm.",
    "atm",
    "air",
    "argon",
    "balloon",
    "blue leds",
    "blue led",
    "blue light",
    "brsm",
    "conv.",
    "conversion",
    "cooled",
    "cooling",
    "cycles",
    "dark",
    "dr",
    "dropwise",
    "dry ice",
    "ee",
    "electrolysis",
    "er",
    "flow",
    "glove box",
    "glovebox",
    "green leds",
    "green led",
    "heat gun",
    "heat",
    "heated",
    "heating",
    "helium",
    "high pressure",
    "ice bath",
    "ice-bath",
    "ice",
    "in situ",
    "in the dark",
    "in vacuo",
    "in vacuum",
    "inert atmosphere",
    "inert gas",
    "inert",
    "irradiated",
    "irradiation",
    "isolated yield",
    "led",
    "leds",
    "light",
    "microwave irradiation",
    "microwave",
    "microwaves",
    "mw",
    "μw",
    "neat",
    "nitrogen",
    "no solvent",
    "o.n.",
    "o/n",
    "oil bath",
    "one pot",
    "one-pot",
    "open air",
    "open flask",
    "over night",
    "overnight",
    "pressure tube",
    "pressure",
    "purple leds",
    "purple led",
    "quant.",
    "quant",
    "quantitative",
    "quench",
    "quenched",
    "r. t.",
    "r.t.",
    "reduced pressure",
    "reflux",
    "refluxed",
    "refluxing",
    "room temp.",
    "room temp",
    "room temperature",
    "rt",
    "sealed tube",
    "sealed vial",
    "sealed",
    "shaking",
    "slow addition",
    "slowly",
    "solvent free",
    "solvent-free",
    "sonicated",
    "sonication",
    "steps",
    "stirred",
    "stirring",
    "stir",
    "sunlight",
    "temp.",
    "temp",
    "temperature",
    "time",
    "ultrasonication",
    "ultrasound",
    "uv light",
    "uv",
    "vacuum",
    "visible light",
    "warming",
    "warmed",
    "water bath",
    "white leds",
    "white led",
    "work up",
    "work-up",
    "workup",
    "yield",
    "yields",
];

/// Conditions whose case tells them from something else.
const CONDITIONS_AS_WRITTEN: &[&str] = &["N2", "Ar", "He", "hv"];

/// Conditions in scripts without spaces between words, the longest first.
const CONDITIONS_ANYWHERE: &[&str] = &[
    "アルゴン雰囲気下",
    "アルゴン雰囲気",
    "アルゴン気流下",
    "アルゴン下",
    "アルゴン",
    "マイクロ波照射",
    "マイクロ波",
    "窒素雰囲気下",
    "窒素雰囲気",
    "窒素気流下",
    "窒素下",
    "窒素",
    "不活性雰囲気下",
    "不活性雰囲気",
    "雰囲気下",
    "雰囲気",
    "加熱還流",
    "加熱",
    "還流",
    "室温",
    "室溫",
    "常温",
    "常圧",
    "終夜",
    "一晩",
    "一夜",
    "過夜",
    "过夜",
    "光照射",
    "可視光",
    "青色LED",
    "青色光",
    "暗所",
    "遮光",
    "空気中",
    "空気下",
    "空気",
    "大気下",
    "大気中",
    "減圧下",
    "減圧",
    "真空",
    "封管中",
    "封管",
    "超音波",
    "撹拌",
    "攪拌",
    "搅拌",
    "収率",
    "收率",
    "产率",
    "產率",
    "定量的",
    "氷冷下",
    "氷冷",
    "氷浴",
    "冷却",
    "無溶媒",
    "回流",
    "加热",
    "氮气",
    "氩气",
    "환류",
    "실온",
    "상온",
    "가열",
    "밤새",
    "질소",
    "아르곤",
    "교반",
    "수율",
    "Δ",
    "hν",
    "hυ",
];

/// What says something of a substance, or joins two words, and is no name itself.
const FILLERS: &[&str] = &[
    "abs.",
    "absolute",
    "activated",
    "an",
    "anhydrous",
    "approx.",
    "about",
    "aq.",
    "aq",
    "aqueous",
    "at",
    "by",
    "ca.",
    "ca",
    "cat.",
    "cat",
    "catalytic",
    "commercial",
    "conc.",
    "concd",
    "concentrated",
    "degassed",
    "deionized",
    "dil.",
    "dilute",
    "dispersion",
    "distilled",
    "dry",
    "dust",
    "each",
    "excess",
    "for",
    "fresh",
    "freshly",
    "from",
    "gas",
    "gaseous",
    "liquid",
    "loading",
    "of",
    "pellets",
    "portionwise",
    "powder",
    "powdered",
    "sat.",
    "satd.",
    "satd",
    "saturated",
    "solid",
    "soln.",
    "soln",
    "solution",
    "stoichiometric",
    "suspension",
    "the",
    "to",
    "turnings",
    "under",
    "until",
    "using",
    "v/v",
    "v:v",
    "via",
    "vol.",
    "vol",
    "volumes",
    "w/v",
    "w/w",
    "wet",
];

const FILLERS_ANYWHERE: &[&str] = &["触媒量の", "触媒量", "過剰量の", "過剰量", "過剰", "飽和", "無水", "濃"];

/// Between two substances.
const JOINERS: &[&str] = &["and", "&", "+", "with", "plus", "then", "followed by"];

/// An item that ends so names a step, not a substance.
const PROCESSES: &[&str] = &[
    "acylation",
    "alkylation",
    "amination",
    "coupling",
    "cyclization",
    "deprotection",
    "esterification",
    "filtration",
    "hydrogenation",
    "hydrolysis",
    "oxidation",
    "protection",
    "purification",
    "reaction",
    "recrystallization",
    "reduction",
    "カップリング",
    "加水分解",
    "後処理",
    "再結晶",
    "反応",
    "精製",
    "脱保護",
    "酸化反応",
    "還元反応",
];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Unit {
    Equivalents,
    MolPercent,
    Percent,
    /// In mL.
    Volume(f64),
    /// In g.
    Mass(f64),
    /// In mol/L.
    Molar(f64),
    Normal,
    /// A condition, or an amount the table has no field for.
    Other,
}

/// The units, longer spellings before those they begin with; the flag for those that are read in any
/// case.
const UNITS: &[(&str, Unit, bool)] = &[
    ("equivalents", Unit::Equivalents, true),
    ("equivalent", Unit::Equivalents, true),
    ("equivs.", Unit::Equivalents, true),
    ("equivs", Unit::Equivalents, true),
    ("equiv.", Unit::Equivalents, true),
    ("equiv", Unit::Equivalents, true),
    ("eqs.", Unit::Equivalents, true),
    ("eqs", Unit::Equivalents, true),
    ("eq.", Unit::Equivalents, true),
    ("eq", Unit::Equivalents, true),
    ("当量", Unit::Equivalents, true),
    ("mol percent", Unit::MolPercent, true),
    ("mole %", Unit::MolPercent, true),
    ("mole%", Unit::MolPercent, true),
    ("mol. %", Unit::MolPercent, true),
    ("mol.%", Unit::MolPercent, true),
    ("mol-%", Unit::MolPercent, true),
    ("mol %", Unit::MolPercent, true),
    ("mol%", Unit::MolPercent, true),
    ("wt. %", Unit::Percent, true),
    ("wt.%", Unit::Percent, true),
    ("wt-%", Unit::Percent, true),
    ("wt %", Unit::Percent, true),
    ("wt%", Unit::Percent, true),
    ("% w/w", Unit::Percent, true),
    ("% (w/w)", Unit::Percent, true),
    ("vol%", Unit::Other, true),
    ("vol %", Unit::Other, true),
    ("%", Unit::Percent, true),
    ("mmol/L", Unit::Molar(1e-3), false),
    ("mol/L", Unit::Molar(1.0), false),
    ("mg/mL", Unit::Other, false),
    ("g/mL", Unit::Other, false),
    ("g/L", Unit::Other, false),
    ("mM", Unit::Molar(1e-3), false),
    ("M", Unit::Molar(1.0), false),
    ("N", Unit::Normal, false),
    ("mmol", Unit::Other, true),
    ("μmol", Unit::Other, true),
    ("umol", Unit::Other, true),
    ("nmol", Unit::Other, true),
    ("moles", Unit::Other, true),
    ("mol", Unit::Other, true),
    ("μL", Unit::Volume(1e-3), true),
    ("uL", Unit::Volume(1e-3), true),
    ("mL", Unit::Volume(1.0), true),
    ("cc", Unit::Volume(1.0), false),
    ("L", Unit::Volume(1e3), true),
    ("μg", Unit::Mass(1e-6), false),
    ("ug", Unit::Mass(1e-6), false),
    ("mg", Unit::Mass(1e-3), false),
    ("kg", Unit::Mass(1e3), false),
    ("g", Unit::Mass(1.0), false),
    ("° C", Unit::Other, false),
    ("°C", Unit::Other, false),
    ("°F", Unit::Other, false),
    ("oC", Unit::Other, false),
    ("deg C", Unit::Other, true),
    ("deg", Unit::Other, true),
    ("°", Unit::Other, false),
    ("C", Unit::Other, false),
    ("K", Unit::Other, false),
    ("hours", Unit::Other, true),
    ("hour", Unit::Other, true),
    ("hrs", Unit::Other, true),
    ("hr", Unit::Other, true),
    ("h", Unit::Other, false),
    ("minutes", Unit::Other, true),
    ("minute", Unit::Other, true),
    ("mins", Unit::Other, true),
    ("min.", Unit::Other, true),
    ("min", Unit::Other, true),
    ("seconds", Unit::Other, true),
    ("secs", Unit::Other, true),
    ("sec", Unit::Other, true),
    ("s", Unit::Other, false),
    ("days", Unit::Other, true),
    ("day", Unit::Other, true),
    ("d", Unit::Other, false),
    ("weeks", Unit::Other, true),
    ("week", Unit::Other, true),
    ("wk", Unit::Other, true),
    ("months", Unit::Other, true),
    ("atm", Unit::Other, true),
    ("bar", Unit::Other, true),
    ("psi", Unit::Other, true),
    ("MPa", Unit::Other, false),
    ("kPa", Unit::Other, false),
    ("Pa", Unit::Other, false),
    ("Torr", Unit::Other, true),
    ("mmHg", Unit::Other, true),
    ("nm", Unit::Other, false),
    ("kW", Unit::Other, false),
    ("W", Unit::Other, false),
    ("mV", Unit::Other, false),
    ("V", Unit::Other, false),
    ("mA", Unit::Other, false),
    ("F/mol", Unit::Other, false),
    ("rpm", Unit::Other, true),
    ("GHz", Unit::Other, false),
    ("MHz", Unit::Other, false),
    ("kHz", Unit::Other, false),
    ("ppm", Unit::Other, true),
    ("cycles", Unit::Other, true),
    ("times", Unit::Other, true),
    ("steps", Unit::Other, true),
    ("volumes", Unit::Other, true),
    ("vol.", Unit::Other, true),
    ("vol", Unit::Other, true),
    ("Å", Unit::Other, false),
    ("x", Unit::Other, false),
    ("×", Unit::Other, false),
    ("時間", Unit::Other, false),
    ("分間", Unit::Other, false),
    ("分钟", Unit::Other, false),
    ("分", Unit::Other, false),
    ("秒間", Unit::Other, false),
    ("秒", Unit::Other, false),
    ("日間", Unit::Other, false),
    ("日", Unit::Other, false),
    ("週間", Unit::Other, false),
    ("週", Unit::Other, false),
    ("気圧", Unit::Other, false),
    ("度", Unit::Other, false),
    ("小时", Unit::Other, false),
    ("小時", Unit::Other, false),
    ("天", Unit::Other, false),
    ("시간", Unit::Other, false),
    ("분", Unit::Other, false),
    ("일", Unit::Other, false),
];

fn same_letter(a: char, b: char, any_case: bool) -> bool {
    a == b || (any_case && a.to_lowercase().eq(b.to_lowercase()))
}

/// Where `word` ends, if it is what `chars` has at `at`.
fn ends(chars: &[char], at: usize, word: &str, any_case: bool) -> Option<usize> {
    let mut end = at;
    for c in word.chars() {
        if !chars.get(end).is_some_and(|&own| same_letter(own, c, any_case)) {
            return None;
        }
        end += 1;
    }
    Some(end)
}

fn is_cjk(c: char) -> bool {
    c as u32 >= 0x3040
}

/// Whether a word that ends in `last` is over at `end`: nothing of a name goes on there.
fn word_over(chars: &[char], end: usize) -> bool {
    let last = chars[end - 1];
    match chars.get(end) {
        None => true,
        Some(&c) if c.is_alphanumeric() => is_cjk(last) || is_cjk(c) || !last.is_alphanumeric(),
        Some('-') => !chars.get(end + 1).is_some_and(|c| c.is_alphabetic()),
        Some('\'') => false,
        Some(_) => true,
    }
}

/// The end of the longest of `words` that `chars` has at `at`, whole.
fn phrase(chars: &[char], at: usize, words: &[&str], any_case: bool) -> Option<usize> {
    words.iter().filter_map(|w| ends(chars, at, w, any_case)).filter(|&end| word_over(chars, end)).max()
}

fn anywhere(chars: &[char], at: usize, words: &[&str]) -> Option<usize> {
    words.iter().filter_map(|w| ends(chars, at, w, false)).max()
}

fn condition(chars: &[char], at: usize) -> Option<usize> {
    let gas = || {
        let end = phrase(chars, at, CONDITIONS_AS_WRITTEN, false)?;
        // `Ar(OH)`: aryl.
        (chars.get(end) != Some(&'(') || chars[at] == 'N').then_some(end)
    };
    phrase(chars, at, CONDITIONS, true).or_else(gas).or_else(|| anywhere(chars, at, CONDITIONS_ANYWHERE))
}

fn skip_spaces(chars: &[char], mut at: usize) -> usize {
    while chars.get(at).is_some_and(|c| c.is_whitespace()) {
        at += 1;
    }
    at
}

/// The number at `at` (`2`, `-78`, `1.5`, `1,5`), and where it ends.
fn number(chars: &[char], at: usize) -> Option<(f64, usize)> {
    let mut end = at;
    let mut text = String::new();
    if matches!(chars.get(end), Some('-' | '+')) {
        text.push(chars[end]);
        end += 1;
    }
    let digits = |from: usize| chars[from..].iter().take_while(|c| c.is_ascii_digit()).count();
    let whole = digits(end);
    if whole == 0 {
        return None;
    }
    text.extend(&chars[end..end + whole]);
    end += whole;
    if matches!(chars.get(end), Some('.' | ',')) {
        let more = digits(end + 1);
        if more > 0 {
            // `1,000 mL` is a thousand, `1,5 eq` one and a half.
            if chars[end] == '.' || more != 3 || text.trim_start_matches(['-', '+']) == "0" {
                text.push('.');
            }
            text.extend(&chars[end + 1..end + 1 + more]);
            end += 1 + more;
        }
    }
    Some((text.parse().ok()?, end))
}

fn unit(chars: &[char], at: usize) -> Option<(Unit, usize)> {
    let at = skip_spaces(chars, at);
    UNITS.iter().find_map(|&(word, unit, any_case)| {
        let end = ends(chars, at, word, any_case).filter(|&end| word_over(chars, end))?;
        Some((unit, end))
    })
}

/// A number with its unit at `at`, and where it ends. The number is `None` of a range.
fn quantity(chars: &[char], at: usize) -> Option<(Option<f64>, Unit, usize)> {
    let (value, end) = number(chars, at)?;
    if let Some((unit, end)) = unit(chars, end) {
        return Some((Some(value), unit, end));
    }
    let mut next = skip_spaces(chars, end);
    next = ["->", "-", "~", "to ", "→", "±"].iter().find_map(|sep| ends(chars, next, sep, true))?;
    let (_, end) = number(chars, skip_spaces(chars, next))?;
    let (unit, end) = unit(chars, end)?;
    Some((None, unit, end))
}

/// `4:1`, `3:1:1`, and with `slashes` `4/1`.
fn ratio(chars: &[char], at: usize, slashes: bool) -> Option<(Vec<f64>, usize)> {
    let (first, mut end) = number(chars, at)?;
    let mut parts = vec![first];
    loop {
        let next = skip_spaces(chars, end);
        if !(chars.get(next) == Some(&':') || (slashes && chars.get(next) == Some(&'/'))) {
            break;
        }
        let Some((part, to)) = number(chars, skip_spaces(chars, next + 1)) else { break };
        parts.push(part);
        end = to;
    }
    (parts.len() > 1 && word_over(chars, end) && parts.iter().all(|p| *p > 0.0)).then_some((parts, end))
}

// --- Reading an item ---

/// One substance's worth of an item: its name's words, and what is written of it.
#[derive(Clone, Debug, Default)]
struct Segment {
    words: Vec<String>,
    amounts: Amounts,
    /// Kept apart until the substance is known: of its content, or of nothing in a table.
    percent: Option<f64>,
    normal: Option<f64>,
    aqueous: bool,
    ratio: Option<Vec<f64>>,
    /// Written after an "in".
    within: bool,
    /// Something was read that is no name.
    read: bool,
}

impl Segment {
    fn put(&mut self, value: Option<f64>, unit: Unit) {
        self.read = true;
        let Some(value) = value.filter(|v| *v >= 0.0) else { return };
        // Of two different ones neither is known to be the substance's.
        let set = |slot: &mut Option<f64>, v: f64| {
            *slot = match *slot {
                Some(old) if old != v => Some(f64::NAN),
                _ => Some(v),
            }
        };
        match unit {
            Unit::Equivalents => set(&mut self.amounts.equivalents, value),
            Unit::MolPercent => set(&mut self.amounts.equivalents, value / 100.0),
            Unit::Percent => set(&mut self.percent, value),
            Unit::Volume(ml) => set(&mut self.amounts.volume, value * ml),
            Unit::Mass(g) => set(&mut self.amounts.sample_mass, value * g),
            Unit::Molar(m) => set(&mut self.amounts.molarity, value * m),
            Unit::Normal => set(&mut self.normal, value),
            Unit::Other => {}
        }
    }

    /// Take over what a bracket says.
    fn absorb(&mut self, inner: Segment) {
        self.amounts.fill(inner.amounts);
        self.percent = self.percent.or(inner.percent);
        self.normal = self.normal.or(inner.normal);
        self.aqueous |= inner.aqueous;
        self.ratio = self.ratio.take().or(inner.ratio);
        self.read = true;
    }

    /// The amounts, once it is known of what they are.
    fn amounts_of(&self, of: &WrittenReagent) -> Amounts {
        /// One proton or hydroxide each, so normal is molar.
        const MONOBASIC: [&str; 10] = ["HCl", "HBr", "HF", "HNO3", "HClO4", "NaOH", "KOH", "LiOH", "NH3", "NH4OH"];
        let mut amounts = self.amounts;
        if of.kind == Kind::Solvent {
            // `DMF (0.1 M)`: how concentrated the reaction is.
            amounts.molarity = None;
        } else if MONOBASIC.contains(&identity(&of.name)) {
            amounts.molarity = amounts.molarity.or(self.normal);
        }
        if of.kind == Kind::Diluted || (self.aqueous && of.kind == Kind::Reagent) {
            amounts.percent_weight = self.percent.filter(|p| *p <= 100.0);
        }
        for field in amounts.fields() {
            *field = field.filter(|v| v.is_finite());
        }
        amounts
    }
}

/// The end of the longest name of the table at `at`, at most five words long.
fn known_at(chars: &[char], at: usize) -> Option<usize> {
    let mut found = None;
    let mut end = at;
    let close = closers(chars);
    for _ in 0..5 {
        while end < chars.len() && !chars[end].is_whitespace() {
            // A bracket right behind a name is no part of it if the name is whole without:
            // `NaH(60%)`; the longest wins where it is.
            if chars[end] == '(' && end > at && known(&string(&chars[at..end])).is_some() {
                found = Some(end);
            }
            end = close[end].map_or(end + 1, |c| c + 1);
        }
        if known(&string(&chars[at..end])).is_some() {
            found = Some(end);
        }
        end = skip_spaces(chars, end);
        if end >= chars.len() {
            break;
        }
    }
    found
}

/// What the brackets with `content` say of the substance before them; `None` if that is no amount and
/// no condition, and so part of a name.
fn bracketed(content: &[char]) -> Option<Segment> {
    if matches!(string(content).as_str(), "aq" | "aq." | "s" | "l" | "g") {
        return Some(Segment { read: true, aqueous: content[0] == 'a', ..Segment::default() });
    }
    let mut all = Segment::default();
    for item in split(content) {
        for segment in scan(&item, true) {
            if !segment.words.is_empty() {
                // `1.6 M in hexanes`.
                if segment.within && all.read {
                    continue;
                }
                return None;
            }
            if segment.read {
                all.absorb(segment);
            }
        }
    }
    all.read.then_some(all)
}

fn scan(chars: &[char], in_brackets: bool) -> Vec<Segment> {
    let close = closers(chars);
    let mut done: Vec<Segment> = Vec::new();
    let mut now = Segment::default();
    let mut at = 0;
    let mut equals = false;
    while at < chars.len() {
        let c = chars[at];
        if c.is_whitespace() {
            at += 1;
            continue;
        }
        if !in_brackets && let Some(end) = step(chars, at) {
            // The next one, though nothing parts it from the one before.
            if !now.words.is_empty() || now.read {
                done.push(std::mem::take(&mut now));
            }
            at = end;
            continue;
        }
        if let Some(end) = known_at(chars, at) {
            now.words.push(string(&chars[at..end]));
            at = end;
            continue;
        }
        if let Some((value, unit, end)) = quantity(chars, at) {
            now.put(value, unit);
            at = end;
            continue;
        }
        if let Some((parts, end)) = ratio(chars, at, in_brackets || equals) {
            now.ratio = now.ratio.take().or(Some(parts));
            now.read = true;
            at = end;
            continue;
        }
        if let Some(end) = condition(chars, at) {
            now.read = true;
            at = end;
            continue;
        }
        let filler = phrase(chars, at, FILLERS, true).or_else(|| anywhere(chars, at, FILLERS_ANYWHERE));
        if let Some(end) = filler {
            now.read = true;
            now.aqueous |= chars[at].eq_ignore_ascii_case(&'a') && chars.get(at + 1).is_some_and(|c| *c == 'q');
            at = end;
            continue;
        }
        let within = phrase(chars, at, &["in"], true);
        if let Some(end) = within.or_else(|| phrase(chars, at, JOINERS, true)) {
            // "in" with nothing before it joins nothing.
            if !now.words.is_empty() || within.is_none() || now.read {
                done.push(std::mem::take(&mut now));
            }
            now.within = within.is_some();
            at = end;
            continue;
        }
        if let Some(end) = close[at]
            && c == '('
            && let Some(inner) = bracketed(&chars[at + 1..end])
        {
            now.absorb(inner);
            at = end + 1;
            continue;
        }
        if !c.is_alphanumeric() && close[at].is_none() {
            // Arrows, slashes, equals signs, a bracket never closed.
            equals = c == '=';
            at += 1;
            continue;
        }
        let (word, end) = name_word(chars, &close, at);
        now.words.push(word);
        at = end;
        // A bracket right behind it that says how much.
        if let Some(open) =
            (at > 0 && chars[at - 1] == ')').then(|| (0..at).find(|&o| close[o] == Some(at - 1))).flatten()
            && let Some(name) = now.words.last_mut()
            && name.starts_with(|c| c != '(')
            && let Some(inner) = bracketed(&chars[open + 1..at - 1])
        {
            let own = name.chars().count() - (at - open);
            *name = name.chars().take(own).collect();
            now.absorb(inner);
        }
    }
    done.push(now);
    done
}

/// The word of a name at `at`: up to a space outside brackets, or a slash or an arrow with a condition
/// behind it.
fn name_word(chars: &[char], close: &[Option<usize>], at: usize) -> (String, usize) {
    let mut end = at;
    while end < chars.len() && !chars[end].is_whitespace() {
        if end > at {
            let ahead = skip_spaces(chars, end + 1);
            if matches!(chars[end], '/' | '→' | '=')
                && (quantity(chars, ahead).is_some() || condition(chars, ahead).is_some())
            {
                break;
            }
            // No spaces in Japanese: `エタノール還流`.
            if is_cjk(chars[end - 1]) && anywhere(chars, end, CONDITIONS_ANYWHERE).is_some() {
                break;
            }
        }
        end = close[end].map_or(end + 1, |c| c + 1);
    }
    (chars[at..end].iter().collect(), end)
}

// --- Substances ---

/// Formulas in capitals alone. Any other word in capitals is an abbreviation, whatever elements it
/// spells: `DIBS`, `BSI`.
const IN_CAPITALS: [&str; 21] = [
    "HF", "KF", "KI", "KH", "HI", "DF", "HD", "KOH", "KOD", "HOD", "DOH", "KCN", "HCN", "KSH", "KSCN", "KNCS", "KOCN",
    "KNCO", "HNCO", "HSCN", "HOOH",
];

const NONMETALS: [&str; 15] = ["H", "D", "B", "C", "N", "O", "F", "Si", "P", "S", "Cl", "As", "Se", "Br", "I"];

/// The formula `name` writes, if it can be that of a substance.
fn formula(name: &str) -> Option<MolecularFormula> {
    if name.contains(|c: char| c.is_whitespace() || "^_".contains(c)) {
        return None;
    }
    // A metal by its symbol; one letter is as often a compound's.
    let metal = |el: &str| atomic_weight(el).is_some() && !NONMETALS.contains(&el);
    if atomic_weight(name).is_some() {
        let bare = metal(name) && name.len() == 2 && !GROUP_LABELS.contains(&name);
        let gas = ["He", "Ne", "Ar", "Kr", "Xe"].contains(&name);
        return if bare && !gas { MolecularFormula::parse(name) } else { None };
    }
    if name.chars().all(|c| c.is_ascii_uppercase()) && !IN_CAPITALS.contains(&name) {
        // Ligands of the app's list, `DBU`, `COD`.
        let groups = formula_groups();
        let group =
            groups.groups().iter().rfind(|g| g.written && (g.name == name || g.aliases.iter().any(|a| a == name)))?;
        return Some(group.formula.clone()).filter(whole);
    }
    let groups = formula_groups();
    if let Some(group) = groups.groups().iter().rfind(|g| g.name == name || g.aliases.iter().any(|a| a == name)) {
        // `Ph` is C6H5: no substance. Pinacolato lacks two hydrogens, which does not show.
        return (group.written && name != "pin").then(|| group.formula.clone()).filter(whole);
    }
    let formula = MolecularFormula::of_label(name).ok()?;
    let ion = ["SO4", "CO3", "CH2"].contains(&name);
    // `C1`, `S2` are compounds of a scheme.
    let one_element = formula.counts.len() == 1 && !metal(&formula.counts[0].0);
    (!ion && !one_element && whole(&formula)).then_some(formula)
}

/// Whether no bond is left open: with nonmetals alone, the elements of odd valence come in pairs.
fn whole(formula: &MolecularFormula) -> bool {
    let counts = &formula.counts;
    if formula.weight().is_none() || counts.iter().any(|(el, _)| !NONMETALS.contains(&el.as_str())) {
        return formula.weight().is_some();
    }
    let odd = counts.iter().filter(|(el, _)| !["C", "O", "Si", "S", "Se"].contains(&el.as_str()));
    odd.fold(0usize, |sum, (_, n)| sum ^ (n & 1)) == 0
}

/// `2NaOH`, `5H2O`: the number, and what there are so many of.
fn counted(name: &str) -> Option<(usize, &str)> {
    let digits = name.chars().take_while(char::is_ascii_digit).count();
    let rest = name[digits..].trim_start();
    let formula = rest.starts_with(|c: char| c.is_ascii_uppercase() || c == '(');
    (digits > 0 && formula).then(|| Some((name[..digits].parse().ok()?, rest))).flatten()
}

/// `name` cut at each `sep` outside brackets.
fn parts(name: &str, sep: &str) -> Vec<String> {
    let chars: Vec<char> = name.chars().collect();
    let mut out = Vec::new();
    let mut start = 0;
    for i in outside(&chars) {
        if i >= start
            && i > 0
            && let Some(end) = ends(&chars, i, sep, false)
        {
            out.push(string(&chars[start..i]));
            start = end;
        }
    }
    out.push(string(&chars[start..]));
    out
}

/// The one substance `name` is, if that is known.
fn substance(name: &str) -> Option<WrittenReagent> {
    let written = |formula, kind| WrittenReagent { name: name.to_string(), formula, kind, amounts: Amounts::default() };
    if let Some(k) = known(name) {
        return Some(written(k.formula.clone(), k.kind));
    }
    // An adduct or hydrate: the sum of its parts, each as the substance it is.
    for dot in ["\u{b7}", "."] {
        let parts = parts(name, dot);
        if parts.len() < 2 || name.contains(char::is_whitespace) {
            continue;
        }
        let part = |p: &String| {
            let (n, rest) = if substance_formula(p).is_some() { (1, p.as_str()) } else { counted(p)? };
            Some((n, known(rest).is_some_and(|k| k.kind == Kind::Solvent), substance_formula(rest)?))
        };
        let Some(parts) = parts.iter().map(part).collect::<Option<Vec<_>>>() else { continue };
        if parts.iter().all(|(n, solvent, _)| *n == 1 && *solvent) {
            // `トルエン・水`.
            return None;
        }
        let mut sum = std::collections::BTreeMap::new();
        for (times, _, formula) in parts {
            for (el, n) in formula.counts {
                *sum.entry(el).or_insert(0usize) += n.checked_mul(times)?;
            }
        }
        return Some(written(Some(MolecularFormula::from_counts(sum)), Kind::Reagent));
    }
    formula(name).map(|f| written(Some(f), Kind::Reagent))
}

fn substance_formula(name: &str) -> Option<MolecularFormula> {
    known(name).map_or_else(|| formula(name), |k| k.formula.clone())
}

/// The parts of a mixture (`dioxane/H2O`, `THF-H2O`, `NaH + DMF`); `None` if it is not one of known
/// substances.
fn mixture(name: &str) -> Option<Vec<WrittenReagent>> {
    /// What a catalyst is on, or a name with a slash is not two substances.
    const SUPPORTS: [&str; 9] = ["C", "Al2O3", "BaSO4", "CaCO3", "SiO2", "TiO2", "CeO2", "alumina", "SrCO3"];
    for (sep, solvents_only) in [("/", false), ("+", false), ("&", false), (":", true), ("-", true), ("\u{b7}", true)] {
        let parts = parts(name, sep);
        if parts.len() < 2 || (sep == "/" && SUPPORTS.contains(&parts[parts.len() - 1].as_str())) {
            continue;
        }
        // Of a condition among them there is nothing to enter.
        let parts = parts.iter().filter(|p| condition(&p.chars().collect::<Vec<_>>(), 0) != Some(p.chars().count()));
        let parts: Option<Vec<_>> = parts.map(|p| substance(p)).collect();
        if let Some(parts) = parts
            && !parts.is_empty()
            && (!solvents_only || parts.iter().all(|p| p.kind == Kind::Solvent))
        {
            return Some(parts);
        }
    }
    None
}

/// What a segment names, with its amounts.
fn substances(segment: &Segment) -> Vec<WrittenReagent> {
    let name = segment.words.join(" ");
    let name = name.trim_matches(|c: char| c.is_whitespace() || ".:=-*".contains(c));
    let digits = |w: &str| w.chars().all(|c| c.is_ascii_digit() || "().,-+".contains(c));
    if !name.contains(char::is_alphanumeric) || digits(name) {
        return Vec::new();
    }
    let lower = name.to_lowercase();
    let english = |p: &&&str| lower.strip_suffix(**p).is_some_and(|rest| rest.is_empty() || rest.ends_with([' ', '-']));
    if PROCESSES.iter().any(|p| english(&p) || (p.chars().all(is_cjk) && name.ends_with(p))) {
        return Vec::new();
    }
    let with = |mut one: WrittenReagent, equivalents: Option<f64>| {
        one.amounts = segment.amounts_of(&one);
        one.amounts.equivalents = one.amounts.equivalents.or(equivalents);
        vec![one]
    };
    if let Some(one) = substance(name) {
        return with(one, None);
    }
    // `2 NaOH`, as in an equation.
    if let Some((n, rest)) = counted(name)
        && let Some(one) = substance(rest)
    {
        return with(one, Some(n as f64));
    }
    // `Et3N (TEA)`; `DMF中`.
    let shorter = segment.words.split_last().filter(|(last, rest)| last.starts_with('(') && !rest.is_empty());
    let shorter = shorter.map(|(_, rest)| rest.join(" ")).or_else(|| name.strip_suffix('中').map(str::to_string));
    if let Some(one) = shorter.as_deref().and_then(substance) {
        return with(one, None);
    }
    if let Some(mut mixed) = mixture(name) {
        // The volume is of the whole; with the ratio, each has its share.
        if let [one] = &mut mixed[..] {
            return with(one.clone(), None);
        }
        if let (Some(ratio), Some(volume)) = (&segment.ratio, segment.amounts.volume)
            && ratio.len() == mixed.len()
            && volume.is_finite()
        {
            let sum: f64 = ratio.iter().sum();
            for (one, share) in mixed.iter_mut().zip(ratio) {
                one.amounts.volume = Some(volume * share / sum);
            }
        }
        return mixed;
    }
    // `K2CO3 DMF`: the commas forgotten.
    if segment.words.len() > 1
        && let Some(all) = segment.words.iter().map(|w| substance(w)).collect::<Option<Vec<_>>>()
    {
        return all;
    }
    with(WrittenReagent::unknown(name.to_string()), None)
}

/// Where the number of a step at `at` ends: `1) `, `(ii) `, `b) `, `2. `, `Step 1: `, with something
/// behind it.
fn step(chars: &[char], at: usize) -> Option<usize> {
    let label = |from: usize| -> Option<usize> {
        let (word, end) = run(chars, from);
        let digits = word.len() <= 2 && word.chars().all(|c| c.is_ascii_digit());
        let roman = word.chars().all(|c| "ivx".contains(c));
        let letter = word.len() == 1 && ('a'..='h').contains(&word.chars().next()?);
        (!word.is_empty() && (digits || roman || letter)).then_some(end)
    };
    let space = |at: usize| chars.get(at).is_some_and(|c| c.is_whitespace());
    let end = if let Some(end) = ends(chars, at, "step ", true).and_then(label) {
        end + usize::from(matches!(chars.get(end), Some(':' | '.' | ')')))
    } else if chars.get(at) == Some(&'(') {
        label(at + 1).filter(|&end| chars[end..].first() == Some(&')') && space(end + 1))? + 1
    } else {
        let end = label(at)?;
        match chars.get(end) {
            Some(')') => end + 1,
            Some('.') if space(end + 1) => end + 1,
            _ => return None,
        }
    };
    chars[end..].iter().any(|c| !c.is_whitespace()).then_some(end)
}

/// The substances `text` (plain text; [`plain_text`]) names, each once, in the order they are written;
/// see the [module docs](self).
pub fn read_conditions(text: &str) -> Vec<WrittenReagent> {
    let mut found: Vec<WrittenReagent> = Vec::new();
    // The one an item of amounts alone would be of.
    let mut last: Option<usize> = None;
    for item in split(&normalized(text)) {
        let segments = scan(&item, false);
        if segments.iter().all(|s| s.words.is_empty()) {
            if let Some(of) = last {
                let mut said = Segment::default();
                segments.into_iter().for_each(|s| said.absorb(s));
                let amounts = said.amounts_of(&found[of]);
                found[of].amounts.fill(amounts);
            }
            continue;
        }
        for (k, segment) in segments.iter().enumerate() {
            // What a stock solution or a dispersion is in: `1 M in THF`, `60% in oil`.
            let stock = k > 0 && segment.within && !segments[k - 1].words.is_empty() && {
                let before = &segments[k - 1];
                let solvent = || known(&segment.words.join(" ")).is_some_and(|w| w.kind == Kind::Solvent);
                before.amounts.molarity.is_some() || before.normal.is_some() || (before.percent.is_some() && !solvent())
            };
            let new = if stock { Vec::new() } else { substances(segment) };
            if new.is_empty() {
                continue;
            }
            let single = new.len() == 1;
            for one in new {
                let same =
                    |f: &WrittenReagent| identity(&f.name) == identity(&one.name) && f.amounts.agree(one.amounts);
                let at = found.iter().position(same);
                match at {
                    Some(at) => found[at].amounts.fill(one.amounts),
                    None => found.push(one),
                }
                last = single.then(|| at.unwrap_or(found.len() - 1));
            }
        }
    }
    found
}

#[cfg(test)]
#[path = "conditions_tests.rs"]
mod tests;
