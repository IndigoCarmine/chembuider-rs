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
//! * A substance of the [table](super::reagents), or a formula that can be read in one way only
//!   (`written_formula.rs`).
//! * A hydrate, also with a space for its dot (`CuSO4 5H2O`).
//! * A mixture (`dioxane/H2O (4:1)`, `THF-H2O`): an entry for each part. With a slash one known part is
//!   enough, and the others are there by their names.
//! * `X in Y` is two entries, except that what a stock solution is made up in (`2.5 M nBuLi in
//!   hexanes`) is none.
//! * The number of a compound of the scheme with an amount behind it (`2 (1.2 eq)`, `3h (1 eq)`); found before
//!   times and amounts are read.
//! * Anything else is a substance of that name with no formula: never a guess, and never dropped.
//!
//! An inert gas or air is a condition however it is written, a gas that reacts (`H2`, `O2`, `CO`) a
//! substance, its `atmosphere` or not.
//!
//! # Whose an amount is
//!
//! A wrong amount is weighed out, so one is given to a substance only if it is that one's beyond doubt. All that
//! is said of it is gathered here, and `written_amounts.rs` makes the amounts of it:
//!
//! * In the item of its substance, but not behind a condition or as a yield (`NaOH, rt, 95%`,
//!   `NaOH (95% yield)`).
//! * Behind the solvent, where it can only be of what is in it: `nBuLi in hexanes (2.5 M, 1.1 eq)`.
//! * But a solution that is described to its end stands in the reaction's solvent: `nBuLi (2.5 M in hexanes,
//!   1.1 eq) in THF (5 mL)`.
//! * An item of amounts alone (`2 eq` after a comma or on a line of its own) is of the substance of the item
//!   just before it; but not of the last of a list, nor of a line with several, nor in a list that begins with
//!   an amount.
//! * In a mixture, what only one part can have (`4 M HCl/dioxane`), or a number for each
//!   (`Pd(OAc)2/PPh3 (5 mol%/10 mol%)`). `CuI/phen (10 mol%)` does not say of which.
//! * One number: no range, bound, sum or product (`2-3 eq`, `>2 eq`, `2 x 1.5 eq`), and no `1,125`.
//! * What is not understood, or contradicts, leaves all of them blank.
//!
//! An amount for which a table has no field (mmol) is left out.

use serde::{Deserialize, Serialize};

use super::formula::{MolecularFormula, atomic_weight};
use super::reagents::{Kind, known};
use super::written_amounts::{self, OILS, Say, settle};
use super::written_formula::{is_metal, written_formula};
use crate::molecule::PageText;
use crate::widget::fonts::display_text;

/// The names of the drawing's own compounds, which go before what is read here.
#[path = "written_names.rs"]
mod names;
#[cfg(test)]
pub(crate) use names::A_TIME_ALONE_IS_THE_NAME;
pub use names::{Named, read_conditions_with};
pub(crate) use names::{Spelled, mentions, rewritten};

/// What is written of an item's quantity, in the units of [`Reactant`](super::Reactant).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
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
    /// Its content or concentration is stated, but not so that it can be used: what of it there is to weigh
    /// out is not known, however much of the substance is meant.
    pub unclear: bool,
    /// The compound of the drawing that it is, by [`Named::id`].
    pub compound: Option<u32>,
}

impl WrittenReagent {
    fn unknown(name: String) -> Self {
        let amounts = Amounts::default();
        Self { name, formula: None, kind: Kind::Reagent, amounts, unclear: false, compound: None }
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
            '\u{301c}' | '\u{2053}' | '\u{223c}' => '~',
            '\u{2da}' | '\u{ba}' => '°',
            '\u{b5}' => 'μ',
            '\u{212b}' => 'Å',
            '\u{2206}' | '\u{25b3}' => 'Δ',
            '\u{ae}' | '\u{2122}' => continue,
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
    // No name has more locants in a row than a few.
    for _ in 0..16 {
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
    false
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

/// [`split`], and in which line each begins.
fn split_in_lines(chars: &[char]) -> Vec<(usize, Vec<char>)> {
    let mut items = Vec::new();
    let mut start = 0;
    let outside = outside(chars);
    let ends = outside.into_iter().filter(|&i| chars[i] == '\n').chain([chars.len()]);
    for (line, end) in ends.enumerate() {
        items.extend(split(&chars[start..end]).into_iter().map(|item| (line, item)));
        start = (end + 1).min(chars.len());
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
    "bulk",
    "conv.",
    "conversion",
    "cooled",
    "cooling",
    "cycles",
    "dark",
    "d.e.",
    "d.r.",
    "dean-stark trap",
    "dean-stark apparatus",
    "dean-stark",
    "de",
    "dr",
    "dropwise",
    "dry ice",
    "ee",
    "electrolysis",
    "e.e.",
    "e.r.",
    "er",
    "freeze-pump-thaw",
    "flow",
    "glove box",
    "glovebox",
    "gram scale",
    "gram",
    "green leds",
    "green led",
    "heat gun",
    "heat",
    "heated",
    "heating",
    "helium",
    "high pressure",
    "high vacuum",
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
    "open to air",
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
    "scale",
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
    "warm",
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
    "超音波照射",
    "超音波",
    "脱気",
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
    "approx",
    "approximately",
    "circa",
    "about",
    "aq.",
    "aq",
    "aqueous",
    "at",
    "by weight",
    "by volume",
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
    "xs",
];

const FILLERS_ANYWHERE: &[&str] =
    &["触媒量の", "触媒量", "各", "約", "過剰量の", "過剰量", "過剰", "飽和", "無水", "脱水", "乾燥", "濃", "希"];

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
pub(super) enum Unit {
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
    /// A percentage that says it is by weight.
    WeightPercent,
    /// One that says it is by volume, or weight in a volume.
    Content,
    /// So much in so much: `300 mg/mL`.
    Concentration,
    /// So often: what is said beside it is a part only.
    Times,
    /// An amount the table has no field for.
    Amount,
    /// A condition.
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
    ("wt. %", Unit::WeightPercent, true),
    ("wt.%", Unit::WeightPercent, true),
    ("wt-%", Unit::WeightPercent, true),
    ("wt %", Unit::WeightPercent, true),
    ("wt%", Unit::WeightPercent, true),
    ("% by weight", Unit::WeightPercent, true),
    ("mass%", Unit::WeightPercent, true),
    ("重量%", Unit::WeightPercent, true),
    ("質量%", Unit::WeightPercent, true),
    ("% by volume", Unit::Content, true),
    ("% w/v", Unit::Content, true),
    ("% (w/v)", Unit::Content, true),
    ("%w/v", Unit::Content, true),
    ("% v/v", Unit::Content, true),
    ("% (v/v)", Unit::Content, true),
    ("%v/v", Unit::Content, true),
    ("体積%", Unit::Content, true),
    ("%w/w", Unit::WeightPercent, true),
    ("% w/w", Unit::WeightPercent, true),
    ("% (w/w)", Unit::WeightPercent, true),
    ("vol%", Unit::Content, true),
    ("vol %", Unit::Content, true),
    ("%", Unit::Percent, true),
    ("mmol/L", Unit::Molar(1e-3), false),
    ("mol/L", Unit::Molar(1.0), false),
    ("mg/mL", Unit::Concentration, false),
    ("g/mL", Unit::Concentration, false),
    ("g/L", Unit::Concentration, false),
    ("mM", Unit::Molar(1e-3), false),
    ("M", Unit::Molar(1.0), false),
    ("N", Unit::Normal, false),
    ("mmol", Unit::Amount, true),
    ("μmol", Unit::Amount, true),
    ("umol", Unit::Amount, true),
    ("nmol", Unit::Amount, true),
    ("drops", Unit::Amount, true),
    ("drop", Unit::Amount, true),
    ("moles", Unit::Amount, true),
    ("mol", Unit::Amount, true),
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
    ("degrees", Unit::Other, true),
    ("degree", Unit::Other, true),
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
    ("ppm", Unit::Concentration, true),
    ("cycles", Unit::Other, true),
    ("times", Unit::Times, true),
    ("portions", Unit::Times, true),
    ("steps", Unit::Other, true),
    ("volumes", Unit::Amount, true),
    ("vol.", Unit::Amount, true),
    ("vol", Unit::Amount, true),
    ("Å", Unit::Other, false),
    ("x", Unit::Times, false),
    ("×", Unit::Times, false),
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
        // `Ca(OH)2` is no `ca.`, `reflux(12 h)` reflux.
        Some('(' | '[') if last.is_alphanumeric() => says_how(chars, end + 1),
        Some(_) => true,
    }
}

/// Whether a bracket that begins before `at` begins with an amount, a condition or a word.
fn says_how(chars: &[char], at: usize) -> bool {
    let at = at + chars[at..].iter().take_while(|c| " ~<>≥≤".contains(**c)).count();
    let over = |end: usize| chars.get(end).is_none_or(|c| !c.is_alphanumeric() && *c != '-');
    let unit = |at: usize| UNITS.iter().any(|&(word, _, any_case)| ends(chars, at, word, any_case).is_some_and(over));
    let word = |words: &[&str]| words.iter().any(|w| ends(chars, at, w, true).is_some_and(over));
    number(chars, at).is_some_and(|(_, end)| unit(skip_spaces(chars, end)))
        || word(FILLERS)
        || word(CONDITIONS)
        || word(&["s", "l", "g"])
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
    phrase(chars, at, CONDITIONS, true)
        .or_else(gas)
        .or_else(|| anywhere(chars, at, CONDITIONS_ANYWHERE))
        .or_else(|| numbered_condition(chars, at))
}

/// `2 steps`, `two steps`.
fn steps(chars: &[char], at: usize) -> Option<usize> {
    const NUMBERS: &[&str] = &["two", "three", "four", "five", "six", "seven", "eight", "nine", "ten"];
    let end = number(chars, at).map(|(_, end)| end).or_else(|| phrase(chars, at, NUMBERS, true))?;
    phrase(chars, skip_spaces(chars, end), &["steps", "step"], true)
}

/// `pH 7`, `over 2 steps`, `三日間`.
fn numbered_condition(chars: &[char], at: usize) -> Option<usize> {
    if let Some(end) = phrase(chars, at, &["pH"], false).or_else(|| anywhere(chars, at, &["pH"])) {
        let end = end + chars[end..].iter().take_while(|c| " =:~<>".contains(**c)).count();
        let (_, end) = number(chars, end)?;
        let range = chars.get(end).filter(|c| "-~".contains(**c)).and_then(|_| number(chars, end + 1));
        return Some(range.map_or(end, |(_, end)| end));
    }
    if let Some(end) = phrase(chars, at, &["over"], true) {
        return steps(chars, skip_spaces(chars, end));
    }
    if chars.get(at).is_some_and(|c| c.is_alphabetic())
        && let Some(end) = steps(chars, at)
    {
        return Some(end);
    }
    let digits = chars[at..].iter().take_while(|c| "一二三四五六七八九十数半".contains(**c)).count();
    (digits > 0).then(|| anywhere(chars, at + digits, &["時間", "分間", "分", "日間", "日", "週間", "晩"])).flatten()
}

fn skip_spaces(chars: &[char], mut at: usize) -> usize {
    while chars.get(at).is_some_and(|c| c.is_whitespace()) {
        at += 1;
    }
    at
}

/// The number at `at` (`2`, `-78`, `1.5`, `1,5`, `.5`), and where it ends. NaN of one that can be read in two
/// ways (`1,125`).
fn number(chars: &[char], at: usize) -> Option<(f64, usize)> {
    let half = |c: &char| {
        Some(match c {
            '½' => 0.5,
            '¼' => 0.25,
            '¾' => 0.75,
            _ => return None,
        })
    };
    if let Some(value) = chars.get(at).and_then(half) {
        return Some((value, at + 1));
    }
    let mut end = at;
    let mut text = String::new();
    if matches!(chars.get(end), Some('-' | '+')) {
        text.push(chars[end]);
        end += 1;
    }
    let digits = |from: usize| chars[from..].iter().take_while(|c| c.is_ascii_digit()).count();
    let whole = digits(end);
    if whole == 0 {
        // `.5`, but not the end of something else.
        let more = if chars.get(end) == Some(&'.') { digits(end + 1) } else { 0 };
        if more == 0 || (at > 0 && chars[at - 1].is_alphanumeric()) {
            return None;
        }
        text.push('0');
        text.extend(&chars[end..end + 1 + more]);
        return Some((text.parse().ok()?, end + 1 + more));
    }
    text.extend(&chars[end..end + whole]);
    end += whole;
    if matches!(chars.get(end), Some('.' | ',')) {
        let more = digits(end + 1);
        if more > 0 {
            // `1,000 mL` is a thousand or one, `1,5 eq` one and a half.
            if chars[end] == ',' && more == 3 && text.trim_start_matches(['-', '+']) != "0" {
                return Some((f64::NAN, end + 1 + more));
            }
            text.push('.');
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

/// An amount or a condition with a number, and where it ends.
struct Said {
    /// `None` of a range, a sum or a product: which number is meant is not said.
    value: Option<f64>,
    unit: Unit,
    /// `5 mol%/10 mol%`, `0.1/2 eq`: of each part of a mixture its own.
    each: Vec<f64>,
    /// `1 g / 5 mL`: so much of one in so much of another.
    mixed: bool,
    end: usize,
}

/// A number with its unit at `at`.
fn quantity(chars: &[char], at: usize) -> Option<Said> {
    /// Between two numbers that are one amount together.
    const RANGE: [&str; 11] = ["->", "→", "-", "~", "to ", "or ", "then ", "±", "+", ":", "/"];
    const PRODUCT: [&str; 3] = ["x", "×", "*"];
    let after = |at: usize, words: &[&'static str]| {
        let at = skip_spaces(chars, at);
        words.iter().find_map(|w| Some((*w, skip_spaces(chars, ends(chars, at, w, true)?))))
    };
    let (first, mut end) = number(chars, at)?;
    let mut numbers = vec![first];
    let mut parted = true;
    let (unit_of, mut end) = loop {
        if let Some(found) = unit(chars, end) {
            // `2 x 1.5 eq`: the `x` is no unit.
            let times = PRODUCT.iter().any(|p| ends(chars, skip_spaces(chars, end), p, true) == Some(found.1));
            if !(times && number(chars, skip_spaces(chars, found.1)).is_some()) {
                break found;
            }
        }
        let (sep, next) = after(end, &RANGE).or_else(|| after(end, &PRODUCT))?;
        let (value, to) = number(chars, next)?;
        parted &= sep == "/";
        numbers.push(value);
        end = to;
        if numbers.len() > 8 {
            return None;
        }
    };
    // `5 mL/min`: a rate.
    const TIMES: &[&str] = &["min", "h", "hr", "s", "day"];
    const PER: &[&str] = &["mmol", "mol", "kg", "g", "L", "mL", "eq"];
    if chars.get(end) == Some(&'/') {
        let per = |words, unit| {
            let end = phrase(chars, end + 1, words, true)?;
            Some(Said { value: None, unit, each: Vec::new(), mixed: false, end })
        };
        if let Some(said) = per(TIMES, Unit::Amount).or_else(|| per(PER, Unit::Concentration)) {
            return Some(said);
        }
    }
    let (mut sure, mut mixed) = (true, false);
    if let Some(to) = anywhere(chars, end, &["以上", "以下", "未満", "超"]) {
        sure = false;
        end = to;
    }
    // What goes on behind the unit.
    while numbers.len() <= 8 {
        if let Some((_, next)) = after(end, &PRODUCT)
            && let Some((_, to)) = number(chars, next)
        {
            sure = false;
            end = to;
        } else if let Some((sep, next)) = after(end, &RANGE)
            && let Some((value, to)) = number(chars, next)
            && let Some((unit, to)) = unit(chars, to)
            && (unit == unit_of || (sep == "/" && unit != Unit::Other && unit_of != Unit::Other))
            // `MeI 2 eq + 3 eq NaH` is no sum: more is said, of the next one.
            && !(["+", "/", "or ", "then "].contains(&sep)
                && chars[skip_spaces(chars, to)..].first().is_some_and(|c| c.is_alphanumeric() || "([".contains(*c)))
        {
            mixed |= unit != unit_of;
            parted &= sep == "/";
            numbers.push(value);
            end = to;
        } else {
            break;
        }
    }
    let each = if numbers.len() > 1 && parted && sure && !mixed && numbers.iter().all(|n| n.is_finite()) {
        numbers.clone()
    } else {
        Vec::new()
    };
    Some(Said {
        value: (sure && numbers.len() == 1).then_some(first).filter(|n| n.is_finite()),
        unit: unit_of,
        each,
        mixed,
        end,
    })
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
    /// All that is said of it that is no name and no condition.
    says: Vec<Say>,
    /// Of each part of a mixture its own.
    each: Option<(Vec<f64>, Unit)>,
    /// Something was said of it behind its name. A word that comes then is not of the name.
    said: bool,
    /// An amount in brackets stands behind the name. What comes then is another's name.
    closed: bool,
    ratio: Option<Vec<f64>>,
    /// Written after an "in".
    within: bool,
    /// Written after an "and" or a "+".
    joined: bool,
    /// "cat." stands there.
    catalyst: bool,
    /// The name is the number of a compound.
    numbered: bool,
    /// A condition was read. An amount after it is of the reaction (`NaOH, rt, 95%`), or nobody knows of what.
    condition: bool,
    /// Something was read that is no name.
    read: bool,
}

impl Segment {
    fn put(&mut self, said: &Said) {
        self.read = true;
        if said.unit == Unit::Other {
            self.condition = true;
            return;
        }
        if self.condition && !self.words.is_empty() {
            return;
        }
        // `KOH (3 eq) 90%`: the yield, as in an item of its own.
        let apart = self.said && said.unit == Unit::Percent;
        self.said |= !self.words.is_empty();
        if said.mixed || said.unit == Unit::Times {
            self.says.push(Say::Junk);
        } else if !said.each.is_empty() {
            self.each = Some((said.each.clone(), said.unit));
        } else {
            self.says.push(Say::Amount { unit: said.unit, value: said.value, before: self.words.is_empty(), apart });
        }
    }

    /// Take a word of the name.
    fn name(&mut self, word: String) {
        if self.said {
            self.says.push(Say::Junk);
        }
        self.words.push(word);
    }

    /// Take over what a bracket says.
    fn absorb(&mut self, inner: Segment) {
        let before = self.words.is_empty();
        self.says.extend(inner.says.into_iter().map(|say| match say {
            Say::Amount { unit, value, apart, .. } => Say::Amount { unit, value, before, apart },
            say => say,
        }));
        self.said |= !before;
        self.each = self.each.take().or(inner.each);
        self.ratio = self.ratio.take().or(inner.ratio);
        self.read = true;
    }

    /// Whether it says how much there is of something.
    fn has_amount(&self) -> bool {
        self.each.is_some() || self.says.iter().any(|s| s.unit().is_some() || *s == Say::Junk)
    }

    fn is_solution(&self) -> bool {
        self.says.iter().any(Say::is_concentration)
    }
}

/// The end of the longest name of the table at `at`, at most five words long.
fn known_at(chars: &[char], close: &[Option<usize>], at: usize) -> Option<usize> {
    /// Longer than any of the table's names.
    const LONGEST: usize = 80;
    let mut found = None;
    let mut end = at;
    for _ in 0..5 {
        while end < chars.len() && !chars[end].is_whitespace() {
            if end > at + LONGEST {
                return found;
            }
            // A bracket right behind a name is no part of it if it says how much: `NaH(60%)`. Any other is:
            // `Fe(acac)3`.
            if chars[end] == '(' && end > at && says_how(chars, end + 1) && known(&string(&chars[at..end])).is_some() {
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

/// The end of the number a compound of the scheme goes by, where a name may begin: `2 (1.2 eq)`, `3h (1 eq)`.
/// Without such an amount behind it, it is a number or a time.
///
/// What else is to be found by a name before times and amounts are read belongs here.
fn compound_at(chars: &[char], close: &[Option<usize>], at: usize) -> Option<usize> {
    let (word, end) = run(chars, at);
    if !is_compound_number(&word) {
        return None;
    }
    let open = skip_spaces(chars, end);
    let inner = &chars[open + 1..close.get(open).copied().flatten()?];
    let how_much = |item: &Vec<char>| {
        let said = quantity(item, skip_spaces(item, 0));
        said.is_some_and(|s| matches!(s.unit, Unit::Equivalents | Unit::MolPercent | Unit::Mass(_) | Unit::Amount))
    };
    (chars[open] == '(' && split(inner).iter().any(how_much)).then_some(end)
}

/// The end of the number of a catalyst, behind its "cat.": `cat. 3`, `cat. 3a (5 mol%)`.
fn catalyst_at(chars: &[char], at: usize) -> Option<usize> {
    let (word, end) = run(chars, at);
    let over = chars[skip_spaces(chars, end)..].first().is_none_or(|c| "([,;/".contains(*c));
    (is_compound_number(&word) && over && quantity(chars, at).is_none_or(|said| said.end <= end)).then_some(end)
}

/// `2`, `12a`, `3h'`.
fn is_compound_number(word: &str) -> bool {
    let rest = word.trim_end_matches('\'').trim_start_matches(|c: char| c.is_ascii_digit());
    let digits = word.chars().take_while(char::is_ascii_digit).count();
    (1..=3).contains(&digits)
        && (rest.is_empty() || (rest.len() == 1 && rest.starts_with(|c: char| c.is_ascii_lowercase())))
}

/// `Ca`, `In`, `Er` as all there is before the amounts: the metal, not "ca.", "in", "er".
fn metal_at(chars: &[char], at: usize) -> Option<usize> {
    let end = ["Ca", "In", "Er"].iter().find_map(|m| ends(chars, at, m, false))?;
    let next = skip_spaces(chars, end);
    let amount = || {
        let unit = quantity(chars, next).map(|s| s.unit);
        matches!(unit, Some(Unit::Equivalents | Unit::MolPercent | Unit::Mass(_)))
    };
    let over = next >= chars.len()
        || chars[next] == '/'
        || (chars[next] == '(' && says_how(chars, next + 1))
        || (next > end && amount());
    over.then_some(end)
}

/// Brackets in brackets that are looked into for amounts.
const DEEPEST: usize = 4;

/// What the brackets with `content` say of the substance before them; `None` if that is no amount and
/// no condition, and so part of a name.
fn bracketed(content: &[char], depth: usize) -> Option<Segment> {
    if depth > DEEPEST {
        return None;
    }
    match string(content).as_str() {
        "aq" | "aq." => return Some(Segment { read: true, says: vec![Say::Aqueous], ..Segment::default() }),
        "s" | "l" | "g" => return Some(Segment { read: true, ..Segment::default() }),
        _ => {}
    }
    let mut all = Segment::default();
    let mut condition = false;
    for item in split(content) {
        for (k, mut segment) in scan(&item, depth).into_iter().enumerate() {
            if !segment.words.is_empty() {
                let solvent = segment.words.join(" ");
                // `1.6 M in hexanes`: what is said behind that is of the solution.
                let dissolved = all.says.iter().any(|s| s.is_concentration() || s.is_percent());
                let named = known(&solvent).is_some() || OILS.contains(&solvent.as_str());
                if !(segment.within && dissolved && named) {
                    // Of what else it is a solution, nobody knows.
                    let solution = segment.within && dissolved;
                    if !(solution && segment.says.is_empty()) {
                        return None;
                    }
                }
                all.says.push(Say::In(solvent));
                if segment.says.iter().any(|s| s.is_concentration() || s.is_percent()) {
                    // `12% in NaOH (14 M)`.
                    all.says.push(Say::Junk);
                }
            } else if segment.within && segment.has_amount() {
                // `1 g in 5 mL`.
                all.says.push(Say::Junk);
            } else if k > 0 && segment.has_amount() {
                // `0.5 eq, then 0.5 eq`.
                all.says.push(Say::Junk);
            }
            if condition {
                segment.says.retain(|s| !s.is_percent());
            }
            condition |= segment.condition;
            if segment.read {
                all.absorb(segment);
            }
        }
    }
    all.read.then_some(all)
}

/// Read an item, or with a `depth` what a bracket holds.
fn scan(chars: &[char], depth: usize) -> Vec<Segment> {
    /// Before a number that is only a bound.
    const BOUNDS: &[&str] = &["at least", "at most", "up to", "less than", "more than", "over", "max.", "min.", "max"];
    let in_brackets = depth > 0;
    let close = closers(chars);
    let mut done: Vec<Segment> = Vec::new();
    let mut now = Segment::default();
    let mut at = 0;
    let mut equals = false;
    let mut bound = false;
    while at < chars.len() {
        let c = chars[at];
        if c.is_whitespace() {
            at += 1;
            continue;
        }
        let bounded = std::mem::take(&mut bound);
        if !in_brackets && let Some(end) = step(chars, at) {
            // The next one, though nothing parts it from the one before.
            if !now.words.is_empty() || now.read {
                done.push(std::mem::take(&mut now));
            }
            at = end;
            continue;
        }
        if !in_brackets && now.words.is_empty() && !now.read {
            if let Some(end) = compound_at(chars, &close, at) {
                now.numbered = true;
                now.name(string(&chars[at..end]));
                at = end;
                continue;
            }
            if let Some(end) = metal_at(chars, at) {
                now.name(string(&chars[at..end]));
                at = end;
                continue;
            }
        }
        if !in_brackets
            && now.catalyst
            && now.words.is_empty()
            && !now.condition
            && let Some(end) = catalyst_at(chars, at)
        {
            now.numbered = true;
            now.name(format!("cat. {}", string(&chars[at..end])));
            at = end;
            continue;
        }
        if let Some(end) = known_at(chars, &close, at) {
            // `K2CO3 (2 eq) DMF (5 mL)`: the comma forgotten.
            if now.closed {
                done.push(std::mem::take(&mut now));
            }
            let word = string(&chars[at..end]);
            if in_brackets && now.is_solution() && now.words.is_empty() && is_solvent(&word) {
                // `(1.6 M hexanes)`.
                now.says.push(Say::In(word));
            } else {
                now.name(word);
            }
            at = end;
            continue;
        }
        if let Some(mut said) = quantity(chars, at) {
            at = said.end;
            // `95% yield`, `5 g scale`.
            const OUTCOMES: &[&str] = &[
                "yields",
                "yield",
                "isolated",
                "ee",
                "e.e.",
                "de",
                "d.e.",
                "conversion",
                "conv.",
                "conv",
                "brsm",
                "selectivity",
                "scale",
            ];
            /// The content of what is pure but for a rest: not of what is sold by it.
            const PURITY: &[&str] = &["purity", "pure", "assay", "active"];
            if let Some(end) = phrase(chars, skip_spaces(chars, at), OUTCOMES, true) {
                now.read = true;
                now.condition = true;
                at = end;
                continue;
            }
            // `81% (two steps)`.
            let next = skip_spaces(chars, at);
            if chars.get(next) == Some(&'(')
                && let Some(end) = steps(chars, next + 1)
            {
                now.read = true;
                now.condition = true;
                at = end;
                continue;
            }
            if let Some(end) = phrase(chars, skip_spaces(chars, at), PURITY, true) {
                said.value = None;
                at = end;
            }
            if bounded {
                said.value = None;
                said.each.clear();
            }
            now.put(&said);
            continue;
        }
        let slashes = in_brackets || equals || now.words.last().is_some_and(|w| w.contains('/'));
        if let Some((parts, end)) = ratio(chars, at, slashes) {
            now.ratio = now.ratio.take().or(Some(parts));
            now.read = true;
            at = end;
            continue;
        }
        if let Some(end) = condition(chars, at) {
            now.read = true;
            now.condition = true;
            at = end;
            continue;
        }
        if let Some(end) = phrase(chars, at, BOUNDS, true)
            && number(chars, skip_spaces(chars, end)).is_some()
        {
            bound = true;
            at = end;
            continue;
        }
        let filler = phrase(chars, at, FILLERS, true).or_else(|| {
            let end = anywhere(chars, at, FILLERS_ANYWHERE)?;
            (!is_anhydride(chars, at)).then_some(end)
        });
        if let Some(end) = filler {
            let word = string(&chars[at..end]).to_lowercase();
            now.read = true;
            now.catalyst |= matches!(word.as_str(), "cat" | "cat.");
            now.says.extend(match word.as_str() {
                "aq" | "aq." | "aqueous" => Some(Say::Aqueous),
                "solution" | "soln" | "soln." => Some(Say::Solution),
                "conc." | "concd" | "concentrated" | "dil." | "dilute" | "sat." | "satd" | "satd." | "saturated"
                | "dispersion" | "suspension" | "飽和" | "濃" | "希" => Some(Say::Strength),
                "v/v" | "v:v" | "w/v" | "by volume" => Some(Say::ByVolume),
                "w/w" | "by weight" => Some(Say::ByWeight),
                "each" | "各" => Some(Say::Each),
                _ => None,
            });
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
            now.joined = ["and", "&", "+", "plus"].contains(&string(&chars[at..end]).to_lowercase().as_str());
            at = end;
            continue;
        }
        if let Some(end) = close[at]
            && let Some(inner) = bracketed(&chars[at + 1..end], depth + 1)
        {
            now.closed = !in_brackets && !now.words.is_empty() && inner.has_amount();
            now.absorb(inner);
            at = end + 1;
            continue;
        }
        if !c.is_alphanumeric() && close[at].is_none() {
            // `NaI (0.1 eq)/K2CO3 (2 eq)`.
            if c == '/' && !in_brackets && !now.words.is_empty() && now.has_amount() {
                done.push(std::mem::take(&mut now));
            }
            // `(1 M/THF)`.
            if c == '/' && in_brackets && now.is_solution() {
                done.push(std::mem::take(&mut now));
                now.within = true;
            }
            // Arrows, slashes, equals signs, a bracket never closed; but `2 eq?` is not sure.
            if !"-~≈≅≃=/:.,、;*+→<>≥≤≦≧±×&^'()[]{}·°".contains(c) && (in_brackets || !now.words.is_empty())
            {
                now.says.push(Say::Junk);
                now.read = true;
            }
            equals = c == '=';
            bound = "<>≥≤≦≧±×*^".contains(c) || (bounded && c == '=');
            at += 1;
            continue;
        }
        let (word, end) = name_word(chars, &close, at);
        if in_brackets && word.contains(':') && word.chars().all(|c| c.is_ascii_digit() || ".,:/-+~".contains(c)) {
            // `8-9:1`.
            now.says.push(Say::Junk);
            now.read = true;
            at = end;
            continue;
        }
        if now.closed && substance(&word).is_some() {
            done.push(std::mem::take(&mut now));
        }
        now.name(word);
        at = end;
        // A bracket right behind it that says how much.
        if let Some(open) =
            (at > 0 && chars[at - 1] == ')').then(|| (0..at).find(|&o| close[o] == Some(at - 1))).flatten()
            && let Some(name) = now.words.last_mut()
            && name.starts_with(|c| c != '(')
            && let Some(inner) = bracketed(&chars[open + 1..at - 1], depth + 1)
        {
            let own = name.chars().count() - (at - open);
            *name = name.chars().take(own).collect();
            now.absorb(inner);
        }
    }
    done.push(now);
    done
}

fn is_solvent(name: &str) -> bool {
    known(name).is_some_and(|k| k.kind == Kind::Solvent)
}

/// `無水マレイン酸`: the anhydride of an acid, no acid without water.
fn is_anhydride(chars: &[char], at: usize) -> bool {
    let word: String = chars[at..].iter().take_while(|c| is_cjk(**c)).collect();
    word.starts_with("無水") && word.ends_with('酸')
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
            if is_cjk(chars[end - 1])
                && (anywhere(chars, end, CONDITIONS_ANYWHERE).is_some()
                    || (chars[end].is_ascii_digit() && quantity(chars, end).is_some()))
            {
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

/// The formula `name` writes, if it can be that of a substance and of one only.
fn formula(name: &str) -> Option<MolecularFormula> {
    if atomic_weight(name).is_some() {
        // A metal by its symbol; one letter is as often a compound's, `Pr` propyl.
        let bare = is_metal(name) && name.len() == 2 && name != "Pr";
        return if bare { MolecularFormula::parse(name) } else { None };
    }
    let formula = written_formula(name)?;
    let capitals = name.chars().all(|c| c.is_ascii_uppercase()) && !IN_CAPITALS.contains(&name);
    let ion = ["SO4", "CO3", "CH2"].contains(&name);
    // Of the names in capitals only ligands: `DBU`, `COD`.
    let spelled = || MolecularFormula::parse(name).as_ref() == Some(&formula);
    (!ion && !(capitals && spelled())).then_some(formula)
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

/// The formula of `parts` together, each so many times.
fn sum(parts: Vec<(usize, MolecularFormula)>) -> Option<MolecularFormula> {
    let mut sum = std::collections::BTreeMap::new();
    for (times, formula) in parts {
        for (el, n) in formula.counts {
            let total = sum.entry(el).or_insert(0usize);
            *total = total.checked_add(n.checked_mul(times)?)?;
        }
    }
    Some(MolecularFormula::from_counts(sum))
}

/// The one substance `name` is, if that is known.
fn substance(name: &str) -> Option<WrittenReagent> {
    if let Some(own) = names::substance(name) {
        return Some(own);
    }
    let written = |formula, kind| WrittenReagent { formula, kind, ..WrittenReagent::unknown(name.to_string()) };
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
        let whole = sum(parts.into_iter().map(|(n, _, formula)| (n, formula)).collect())?;
        return Some(written(Some(whole), Kind::Reagent));
    }
    formula(name).map(|f| written(Some(f), Kind::Reagent))
}

fn substance_formula(name: &str) -> Option<MolecularFormula> {
    known(name).map_or_else(|| formula(name), |k| k.formula.clone())
}

/// The formula of a hydrate that is not written with a dot: `CuSO4 5H2O`, `CuSO4 pentahydrate`. `None` if
/// `name` is none; `Some(None)` if it is not said how much water there is, or whether it is in the salt or
/// beside it (`LiOH H2O`).
fn hydrate(name: &str) -> Option<Option<MolecularFormula>> {
    const HYDRATES: [(&str, usize); 18] = [
        ("monohydrate", 1),
        ("dihydrate", 2),
        ("trihydrate", 3),
        ("tetrahydrate", 4),
        ("pentahydrate", 5),
        ("hexahydrate", 6),
        ("heptahydrate", 7),
        ("octahydrate", 8),
        ("nonahydrate", 9),
        ("decahydrate", 10),
        ("一水和物", 1),
        ("二水和物", 2),
        ("三水和物", 3),
        ("四水和物", 4),
        ("五水和物", 5),
        ("六水和物", 6),
        ("七水和物", 7),
        ("九水和物", 9),
    ];
    // What takes up water, or is only wet with it.
    let wet = |s: &WrittenReagent| s.kind != Kind::Reagent || ["AcOH", "TFA", "HCO2H"].contains(&identity(&s.name));
    let salt = |name: &str| {
        let name = name.trim_end_matches([' ', '\u{b7}', '-']);
        let one = substance(name).filter(|s| s.kind != Kind::Solvent)?;
        one.formula.filter(|f| f.counts.len() > 1)
    };
    let with = |salt: MolecularFormula, n: usize| sum(vec![(1, salt), (n, MolecularFormula::parse("H2O")?)]);
    for (word, n) in HYDRATES {
        if let Some(name) = name.strip_suffix(word) {
            return Some(salt(name).and_then(|s| with(s, n)));
        }
    }
    let water = name.strip_suffix("H2O")?;
    let number = water.trim_end();
    let before = number.trim_end_matches(|c: char| c.is_ascii_digit());
    let salt = salt(before)?;
    let n: Option<usize> = number[before.len()..].parse().ok();
    match before.chars().next_back()? {
        '\u{b7}' => Some(with(salt, n.unwrap_or(1))),
        ' ' | '-' if n.is_some() && number.len() == water.len() => Some(with(salt, n?)),
        ' ' | '-' if substance(before.trim_end_matches([' ', '-'])).is_some_and(|s| wet(&s)) => None,
        ' ' | '-' => Some(None),
        _ => (number.len() < water.len()).then_some(None),
    }
}

/// The parts of a mixture (`dioxane/H2O`, `THF-H2O`, `NaH + DMF`); `None` if it is not one of known
/// substances. Of one with a slash it is enough that one part is known.
fn mixture(name: &str) -> Option<Vec<WrittenReagent>> {
    /// What a catalyst is on, or a name with a slash is not two substances.
    const SUPPORTS: [&str; 9] = ["C", "Al2O3", "BaSO4", "CaCO3", "SiO2", "TiO2", "CeO2", "alumina", "SrCO3"];
    /// The metals that are.
    const ON_SUPPORTS: [&str; 13] = ["Pd", "Pt", "Rh", "Ru", "Ir", "Ni", "Au", "Ag", "Os", "Re", "Co", "Cu", "Mo"];
    for (sep, solvents_only) in [("/", false), ("+", false), ("&", false), (":", true), ("-", true), ("\u{b7}", true)] {
        let mut parts = parts(name, sep);
        if sep == "-" && parts.len() > 2 {
            // `1,4-dioxane-H2O`: of the hyphens the one between two names.
            let two = |k: usize| [parts[..k].join(sep), parts[k..].join(sep)];
            if let Some(two) = (1..parts.len()).map(two).find(|two| two.iter().all(|p| known(p).is_some())) {
                parts = two.to_vec();
            }
        }
        if parts.len() < 2 || (sep == "/" && SUPPORTS.contains(&parts[parts.len() - 1].as_str())) {
            continue;
        }
        // Of a condition among them there is nothing to enter.
        let is_condition = |p: &String| {
            let chars: Vec<char> = p.chars().collect();
            condition(&chars, 0) == Some(chars.len())
        };
        let parts: Vec<&String> = parts.iter().filter(|p| !is_condition(p)).collect();
        let read: Vec<Option<WrittenReagent>> = parts.iter().map(|p| substance(p)).collect();
        let is_metal_of = |r: &Option<WrittenReagent>, metals: &dyn Fn(&str) -> bool| {
            let formula = r.as_ref().and_then(|r| r.formula.as_ref());
            formula.is_some_and(|f| f.counts.len() == 1 && metals(&f.counts[0].0))
        };
        if parts.is_empty() || (parts.len() > 1 && read.iter().all(|r| is_metal_of(r, &is_metal))) {
            // An alloy, `Zn/Cu`.
            continue;
        }
        let unknown = |r: &Option<WrittenReagent>| r.is_none();
        if solvents_only {
            // A salt or an adduct is written so too: `pyridine-HCl`, `BF3-MeOH`.
            let in_table = parts.iter().all(|p| known(p).is_some_and(|k| !["HF", "pyridine"].contains(&k.name)));
            let solvent = |r: &Option<WrittenReagent>| r.as_ref().is_some_and(|r| r.kind == Kind::Solvent);
            let all = read.iter().all(solvent);
            if !(all || (sep != "\u{b7}" && in_table && read.iter().any(solvent))) {
                continue;
            }
        } else if read.iter().any(unknown) {
            let names = parts.iter().all(|p| p.contains(char::is_alphabetic));
            let supported = is_metal_of(&read[0], &|el| ON_SUPPORTS.contains(&el));
            if sep != "/" || !names || supported || read.iter().all(unknown) {
                continue;
            }
        }
        let own =
            |(p, r): (&&String, Option<WrittenReagent>)| r.unwrap_or_else(|| WrittenReagent::unknown(p.to_string()));
        return Some(parts.iter().zip(read).map(own).collect());
    }
    None
}

/// The substances a segment names, and what else its words say of them.
fn substances(segment: &Segment) -> (Vec<WrittenReagent>, Vec<Say>) {
    let name = segment.words.join(" ");
    // The sign of an ion stays: `Cl-`.
    let name = name.trim_matches(|c: char| c.is_whitespace() || ".:=*".contains(c));
    let name = name.trim_start_matches('-').trim_end_matches(" -").trim();
    let digits = |w: &str| w.chars().all(|c| c.is_ascii_digit() || "().,-+ ".contains(c));
    let one = |one: WrittenReagent| (vec![one], Vec::new());
    if segment.numbered {
        return one(WrittenReagent::unknown(name.to_string()));
    }
    if !name.contains(char::is_alphanumeric) || digits(name) {
        return Default::default();
    }
    let lower = name.to_lowercase();
    let english = |p: &&&str| lower.strip_suffix(**p).is_some_and(|rest| rest.is_empty() || rest.ends_with([' ', '-']));
    if PROCESSES.iter().any(|p| english(&p) || (p.chars().all(is_cjk) && name.ends_with(p))) {
        return Default::default();
    }
    if let Some(known) = substance(name) {
        // `Cu cat.` is some compound of it.
        let element = known.formula.as_ref().is_some_and(|f| f.counts.len() == 1 && is_metal(&f.counts[0].0));
        return one(if segment.catalyst && element { WrittenReagent::unknown(format!("{name} cat.")) } else { known });
    }
    if let Some(known) = name.strip_suffix("水溶液").and_then(substance) {
        return (vec![known], vec![Say::Aqueous]);
    }
    if let Some(formula) = hydrate(name) {
        return one(WrittenReagent { formula, ..WrittenReagent::unknown(name.to_string()) });
    }
    // `2 NaOH`, as in an equation; but `13CO2` is an isotope, and `1O2` a state.
    if let Some((n, rest)) = counted(name)
        && let Some(known) = substance(rest)
        && (name.contains(' ') || ((2..7).contains(&n) && rest != "O2"))
    {
        // Or it is the number of a step or a compound.
        return one(known);
    }
    if let Some((last, rest)) =
        segment.words.split_last().filter(|(last, rest)| last.starts_with('(') && !rest.is_empty())
        && let Some(known) = substance(&rest.join(" "))
    {
        return one(if only_says_again(&known, last) { known } else { WrittenReagent::unknown(name.to_string()) });
    }
    // `DMF中`.
    if let Some(known) = name.strip_suffix('中').and_then(substance) {
        return one(known);
    }
    if let Some(mixed) = mixture(name) {
        return (mixed, Vec::new());
    }
    // `K2CO3 DMF`: the commas forgotten; but `Et3N HCl` may be a salt.
    if segment.words.len() > 1
        && !["HCl", "HBr", "HBF4", "SMe2", "Me2S", "DMS", "glyme", "diglyme"]
            .contains(&segment.words[segment.words.len() - 1].as_str())
        && let Some(all) = segment.words.iter().map(|w| substance(w)).collect::<Option<Vec<_>>>()
    {
        // Whose the amounts are is not said.
        return (all, vec![Say::Junk]);
    }
    one(WrittenReagent::unknown(name.to_string()))
}

/// Whether `bracket`, behind the name of `one`, says nothing that would make it another substance: another
/// name of it (`Et3N (TEA)`), what it is called in the scheme (`XPhos (L1)`), or words.
fn only_says_again(one: &WrittenReagent, bracket: &str) -> bool {
    let inner = bracket.trim_start_matches('(').trim_end_matches(')').trim();
    if let Some(other) = substance(inner) {
        return other.formula.is_some() && other.formula == one.formula;
    }
    let words = inner.chars().all(|c| c.is_lowercase() || c == ' ') && inner.contains(' ');
    let called = inner.len() <= 3
        && inner.starts_with(|c: char| c.is_ascii_uppercase())
        && inner.ends_with(|c: char| c.is_ascii_digit());
    words || called || is_compound_number(inner)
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

/// `item` with the dot of an adduct as it is meant: without the spaces round it (`CuSO4 · 5 H2O`), and also
/// where a star stands for it (`CuSO4*5H2O`; but `Cp*`).
fn with_dots(item: &[char]) -> Vec<char> {
    let water = |at: usize| ends(item, skip_spaces(item, at), "H2O", false).is_some();
    let digits = |at: usize| at + item[at..].iter().take_while(|c| c.is_ascii_digit()).count();
    let mut out: Vec<char> = Vec::with_capacity(item.len());
    let mut at = 0;
    while at < item.len() {
        let star = item[at] == '*' && !out.ends_with(&['C', 'p']) && water(digits(at + 1));
        if star || item[at] == '\u{b7}' {
            while out.last() == Some(&' ') {
                out.pop();
            }
            out.push('\u{b7}');
            at = skip_spaces(item, at + 1);
            let number = digits(at);
            if number > at && water(number) {
                out.extend(&item[at..number]);
                at = skip_spaces(item, number);
            }
            continue;
        }
        out.push(item[at]);
        at += 1;
    }
    out
}

/// What one name, or a mixture of several, says together with what is said of it.
#[derive(Default)]
struct Entry {
    names: Vec<WrittenReagent>,
    says: Vec<Say>,
    ratio: Option<Vec<f64>>,
    each: Option<(Vec<f64>, Unit)>,
    line: usize,
    /// A condition stands before it: it is none of the list before that.
    parted: bool,
    /// It is what the one before is in.
    within: bool,
}

impl Entry {
    fn new(names: Vec<WrittenReagent>, says: Vec<Say>, line: usize) -> Self {
        Self { names, says, line, ..Self::default() }
    }

    fn has_amount(&self) -> bool {
        self.each.is_some() || self.says.iter().any(|s| s.unit().is_some())
    }

    /// The substances with their amounts.
    fn settled(self) -> Vec<WrittenReagent> {
        let Self { mut names, says, ratio, each, .. } = self;
        let own = if names.len() == 1 {
            // A ratio is of several, `K2CO3 (1 M aq.)/DMF (1:5, 6 mL)`: the amounts are, too.
            let amounts = says.iter().any(|s| s.unit().is_some());
            vec![if ratio.is_some() && amounts { [says, vec![Say::Junk]].concat() } else { says }]
        } else {
            written_amounts::share(&names, &says, ratio.as_deref(), each.as_ref())
        };
        for (one, says) in names.iter_mut().zip(&own) {
            let settled = settle(one, says);
            (one.amounts, one.unclear) = (settled.amounts, settled.unclear);
        }
        names
    }

    /// Take what is said behind the solvent `solvent` that this is in: `nBuLi in hexanes (2.5 M, 1.1 eq)`.
    /// What of it is the solvent's is given back; `None` if that is only what a stock solution is in.
    fn dissolve(&mut self, solvent: &[WrittenReagent], tail: Vec<Say>) -> Option<Vec<Say>> {
        let [own] = &self.names[..] else {
            // Of several, only what is a volume and nothing else is not theirs.
            return Some(if tail.iter().all(Say::is_volume) { tail } else { Vec::new() });
        };
        let own = own.clone();
        let name = match solvent {
            [one] if OILS.contains(&one.name.as_str()) => {
                self.says.push(Say::In(one.name.clone()));
                self.says.extend(tail);
                return None;
            }
            [one] => one.name.clone(),
            _ => String::new(),
        };
        let of_solution = |s: &Say| s.is_concentration() || s.is_percent();
        let solvents = solvent.iter().all(|s| s.kind == Kind::Solvent);
        let acid = matches!(solvent, [one] if identity(&one.name) == "AcOH");
        if !(solvents || acid) || self.within || tail.iter().any(|s| matches!(s, Say::In(_))) {
            // What is behind an "in" and no solvent, or in another itself: nobody knows whose the amounts are.
            if tail.iter().any(|s| of_solution(s) || *s == Say::Junk) {
                self.says.push(Say::Amount { unit: Unit::Molar(1.0), value: None, before: false, apart: false });
            }
            return Some(Vec::new());
        }
        if tail.contains(&Say::Junk) {
            self.says.push(Say::Junk);
            return Some(Vec::new());
        }
        if self.says.iter().any(of_solution) {
            // `nBuLi (2.5 M in hexanes, 1.1 eq) in THF (5 mL)`: a solution that is described to its end, in the
            // solvent of the reaction. Without a solvent or an amount of its own this may be what it is in.
            let named = |s: &Say| matches!(s, Say::In(_) | Say::Aqueous | Say::Solution);
            let measured = |s: &Say| s.is_equivalents() || matches!(s.unit(), Some(Unit::Mass(_)));
            let volumes = [&self.says, &tail].iter().all(|says| says.iter().any(Say::is_volume));
            // `NaOMe (2 eq) 25% in MeOH` goes on about the solution.
            let goes_on = matches!(self.says.last(), Some(Say::Amount { unit: Unit::Percent, apart: true, .. }));
            if !goes_on && (self.says.iter().any(|s| named(s) || measured(s)) || volumes) {
                let equivalents = self.says.iter().any(Say::is_equivalents);
                let only_volume = tail.iter().all(|s| s.is_volume() || s.is_concentration() || s.unit().is_none());
                let (theirs, others): (Vec<Say>, Vec<Say>) = tail.into_iter().partition(Say::is_volume);
                self.says.extend(others.into_iter().filter(|s| s.is_equivalents() && !equivalents));
                return Some(if only_volume { theirs } else { Vec::new() });
            }
        }
        let before = |s: &Say| s.is_concentration() && matches!(s, Say::Amount { before: true, .. });
        if self.says.iter().any(Say::is_concentration)
            && !self.says.iter().any(before)
            && tail.iter().any(Say::is_volume)
        {
            // `nBuLi (2.5 M) in THF (5 mL)`: so much of either.
            return Some(Vec::new());
        }
        if self.says.iter().any(Say::is_concentration) {
            self.says.push(Say::In(name));
            self.says.extend(tail);
            return None;
        }
        let had_amount = self.has_amount();
        let content_before = self.says.iter().any(Say::is_percent);
        let behind = Say::Behind(name);
        let molarity = tail.iter().find_map(molarity_of);
        let takes = |m: f64| written_amounts::takes_molarity(&own, m, std::slice::from_ref(&behind), false);
        if molarity.is_some_and(takes) {
            self.says.push(behind);
            self.says.extend(tail);
            return None;
        }
        if tail.iter().any(Say::is_percent) {
            self.says.push(behind);
            let (volumes, others): (Vec<Say>, Vec<Say>) = tail.into_iter().partition(Say::is_volume);
            self.says.extend(others);
            // Of the solution, if this is one.
            if settle(&own, &self.says).amounts.percent_weight.is_some() {
                self.says.extend(volumes);
            }
            return Some(Vec::new());
        }
        let mut theirs = Vec::new();
        let only_volume = tail.iter().all(|s| s.is_volume() || (had_amount && of_solution(s)) || s.unit().is_none());
        let equivalents = self.says.iter().any(Say::is_equivalents);
        if content_before {
            self.says.push(behind);
        }
        for say in tail {
            if say.is_equivalents() && !equivalents {
                self.says.push(say);
            } else if say.is_volume() && only_volume && !content_before {
                theirs.push(say);
            } else if say.is_concentration() && !(had_amount && molarity.is_some()) {
                // The reaction's, or this one's.
                self.says.push(Say::Amount { unit: Unit::Molar(1.0), value: None, before: false, apart: false });
            }
        }
        Some(theirs)
    }
}

/// `K2CO3 and KI (2 eq each)`, `2 eq each of K2CO3 and KI`: of both, if the other has no amount of its own.
fn share_each(entries: &mut [Entry], entry: &mut Entry, line: usize) {
    let Some(other) = entries.last_mut().filter(|e| e.line == line && !e.within) else { return };
    let (from, to) = if entry.says.contains(&Say::Each) { (entry, other) } else { (other, entry) };
    if from.says.contains(&Say::Each) && !to.has_amount() && !to.says.contains(&Say::Junk) {
        let theirs = |s: &&Say| !(s.is_concentration() || s.is_percent()) && (s.unit().is_some() || **s == Say::Each);
        to.says.extend(from.says.iter().filter(theirs).cloned());
    }
}

/// So many moles, or equivalents of them, in a litre.
fn molarity_of(say: &Say) -> Option<f64> {
    match say {
        Say::Amount { unit: Unit::Molar(m), value: Some(v), .. } => Some(m * v),
        Say::Amount { unit: Unit::Normal, value: Some(v), .. } => Some(*v),
        _ => None,
    }
}

/// Items of amounts alone, one behind another, and the entry they would be of.
#[derive(Default)]
struct Apart {
    items: Vec<Vec<Say>>,
    line: usize,
    /// The list began with an amount: each may stand before its substance.
    first: bool,
}

impl Apart {
    /// Give them to the last of `entries`, if it is that one's: what stands in a line of its own is of a
    /// line with one substance, and a list of amounts is not of the last of a list of substances.
    fn give(&mut self, entries: &mut [Entry]) {
        let mut items = std::mem::take(&mut self.items);
        if self.first {
            items.clear();
        }
        let Some(last) = entries.last().filter(|_| !items.is_empty()) else { return };
        let line = last.line;
        let in_line = entries.iter().rev().take_while(|e| e.line == line).count();
        let mut without = 0;
        for entry in entries.iter().rev().take_while(|e| e.line == line && !e.has_amount()) {
            without += 1;
            if entry.parted {
                break;
            }
        }
        if (self.line != line && in_line > 1) || (items.len() > 1 && without > 1) {
            return;
        }
        if let Some(last) = entries.last_mut().filter(|e| e.names.len() == 1) {
            // `K2CO3, DMF, 2 eq` counts no solvent.
            let listed = last.within || (last.names[0].kind == Kind::Solvent && without > 1);
            let says = items.into_iter().flatten().filter(|s| !(listed && !s.is_volume()));
            last.says.extend(says);
        }
    }
}

/// The substances `text` (plain text; [`plain_text`]) names, in the order they are written, each once unless
/// its amounts differ; see the [module docs](self).
pub fn read_conditions(text: &str) -> Vec<WrittenReagent> {
    /// Longer than any item, in characters: this is no list of conditions.
    const LONGEST_ITEM: usize = 1000;
    let mut entries: Vec<Entry> = Vec::new();
    // Whether an item of amounts alone would be of the last entry: only right behind it.
    let mut open = false;
    let mut parted = false;
    let mut apart = Apart::default();
    // The item before was a number: a compound's, if an amount follows.
    let mut number: Option<String> = None;
    for (line, item) in split_in_lines(&normalized(text)) {
        if item.len() > LONGEST_ITEM {
            apart.give(&mut entries);
            entries.push(Entry::new(vec![WrittenReagent::unknown(string(&item[..40]) + "…")], Vec::new(), line));
            (open, number) = (false, None);
            continue;
        }
        let item = with_dots(&item);
        let word = string(&item);
        if is_compound_number(&word) && word.chars().all(|c| c.is_ascii_digit()) {
            apart.give(&mut entries);
            (open, number) = (false, Some(word));
            continue;
        }
        let mut segments = scan(&item, 0);
        // `NaH, 60% in oil`.
        if let [content, oil] = &mut segments[..]
            && content.words.is_empty()
            && content.says.iter().any(Say::is_percent)
            && oil.within
            && OILS.contains(&oil.words.join(" ").as_str())
        {
            content.says.push(Say::In(oil.words.join(" ")));
            content.says.append(&mut oil.says);
            segments.truncate(1);
        }
        if segments.iter().all(|s| s.words.is_empty()) {
            let catalyst = segments.iter().any(|s| s.catalyst);
            let condition = segments.iter().any(|s| s.condition);
            let mut said = Segment::default();
            segments.into_iter().for_each(|s| said.absorb(s));
            let name = number.take().or_else(|| catalyst.then(|| "cat.".to_string()));
            let how_much = said.says.iter().any(|s| s.is_equivalents() || matches!(s.unit(), Some(Unit::Mass(_))));
            if let Some(name) = name.filter(|_| how_much && !condition) {
                apart.give(&mut entries);
                entries.push(Entry::new(vec![WrittenReagent::unknown(name)], said.says, line));
                open = false;
                continue;
            }
            // `1) NaH; 2) 5 g`: of another step.
            open &= step(&item, skip_spaces(&item, 0)).is_none();
            // `2h` is a time, unless an amount follows.
            number = is_compound_number(&word).then_some(word);
            if condition {
                apart.give(&mut entries);
                (open, parted, apart.first) = (false, true, false);
            } else if !open && (parted || entries.is_empty()) {
                // `1.2 eq, HATU, 3 eq, DIPEA`; but how concentrated the reaction is may stand anywhere.
                let measured = |s: &Say| s.is_equivalents() || s.is_volume() || matches!(s.unit(), Some(Unit::Mass(_)));
                apart.first |= said.each.is_some() || said.says.iter().any(measured);
            } else if open && said.has_amount() {
                if apart.items.is_empty() {
                    apart.line = line;
                }
                let says = said.says.into_iter().map(|say| match say {
                    Say::Amount { unit, value, .. } => Say::Amount { unit, value, before: false, apart: true },
                    say => say,
                });
                // A number for each of several, and it is one.
                apart.items.push(says.chain(said.each.map(|_| Say::Junk)).collect());
            }
            continue;
        }
        apart.give(&mut entries);
        // `nBuLi, 1.1 eq, 2.5 M in hexanes`: as often its own concentration as another solution's.
        if open
            && let [content, solvent, ..] = &segments[..]
            && content.words.is_empty()
            && solvent.within
            && let Some(last) = entries.last_mut()
            && let [own] = &last.names[..]
        {
            let behind = Say::Behind(solvent.words.join(" "));
            let theirs = |s: &&Say| {
                s.is_percent()
                    || (s.is_concentration() && {
                        // A range is as much its own as a number would be.
                        let molarity = molarity_of(s).unwrap_or(1.0);
                        written_amounts::takes_molarity(own, molarity, std::slice::from_ref(&behind), false)
                    })
            };
            if let Some(Say::Amount { unit, .. }) = content.says.iter().find(theirs) {
                last.says.push(Say::Amount { unit: *unit, value: None, before: false, apart: false });
            }
        }
        (open, number) = (false, None);
        // The segment before named something, and is the last entry.
        let mut before = false;
        // `0.1 M in DMF`, `5 mL in DMF`: what is said behind that is not clear of what.
        let mut within_solvent = false;
        for segment in segments {
            if segment.words.is_empty() {
                before = false;
                within_solvent = segment.has_amount();
                continue;
            }
            let (within, condition, solution) = (segment.within, segment.condition, within_solvent && segment.within);
            within_solvent = false;
            let (names, more) = substances(&segment);
            // An oil is no name of the table.
            let in_oil = within && OILS.contains(&segment.words.join(" ").as_str());
            if names.is_empty() {
                before = false;
                continue;
            }
            let mut says = segment.says;
            says.extend(more);
            let parted = std::mem::take(&mut parted);
            let mut entry = Entry { parted, ratio: segment.ratio, each: segment.each, ..Entry::new(names, says, line) };
            if within
                && before
                && let Some(dissolved) = entries.last_mut()
            {
                let tail = std::mem::take(&mut entry.says);
                match dissolved.dissolve(&entry.names, tail) {
                    Some(own) => entry.says = own,
                    None => {
                        open = !condition;
                        continue;
                    }
                }
            } else if segment.joined && before {
                share_each(&mut entries, &mut entry, line);
            } else if in_oil {
                continue;
            } else if solution {
                // `LiHMDS, 1.0 M in THF (1.2 eq)`.
                entry.says.retain(Say::is_volume);
            }
            open = entry.names.len() == 1 && !condition && !solution;
            before = true;
            entry.within = within;
            entries.push(entry);
        }
    }
    apart.give(&mut entries);
    let mut found: Vec<WrittenReagent> = Vec::new();
    for one in entries.into_iter().flat_map(Entry::settled) {
        let same = |f: &&mut WrittenReagent| {
            identity(&f.name) == identity(&one.name)
                && (f.amounts == one.amounts || [f.amounts, one.amounts].contains(&Amounts::default()))
        };
        match found.iter_mut().find(same) {
            Some(at) => {
                at.amounts.fill(one.amounts);
                at.unclear |= one.unclear;
            }
            None => found.push(one),
        }
    }
    found
}

/// Whether `text`, which stands where the caption of a drawn structure would, is a list of conditions and none:
/// it has two entries or more, substances, temperatures and times, one of them a substance that is known, and
/// none that is unknown or may be the structure itself, of the formula `drawn`.
pub fn is_list(text: &str, drawn: &MolecularFormula, names: &[Named]) -> bool {
    let read = read_conditions_with(text, names);
    let others = read.iter().all(|r| r.formula.as_ref().is_some_and(|f| f != drawn));
    // A yield is found in a caption, too.
    let condition = |item: &Vec<char>| {
        let segments = scan(item, 0);
        segments.iter().all(|s| s.words.is_empty()) && segments.iter().any(|s| s.condition) && !item.contains(&'%')
    };
    let conditions = split(&normalized(text)).iter().filter(|item| condition(item)).count();
    !read.is_empty() && others && read.len() + conditions >= 2
}

#[cfg(test)]
#[path = "conditions_tests.rs"]
mod tests;
