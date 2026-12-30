//! What is marked as a label in the text at an arrow ([`crate::molecule::compound`]): it is that structure,
//! whatever its name reads as otherwise (`S`, `3h`).
//!
//! One letter that the text does not have is put in the place of each. The text is then read as any other, that
//! letter being a substance with the formula of the structure, so that its amounts are worked out like those of
//! anything else. The rest of the text is read as without it.

use std::cell::RefCell;
use std::ops::Range;

use super::*;

/// The letters that stand for labels: of a script (Canadian syllabics) that is read as words are, with spaces.
const LETTERS: std::ops::RangeInclusive<u32> = 0x1401..=0x166c;

/// Words beside a label that do not make another substance of it: `compound 1`, `1 (white solid)`.
const QUALIFIERS: &[&str] = &[
    "acid",
    "alcohol",
    "aldehyde",
    "alkene",
    "alkyne",
    "amide",
    "amine",
    "and",
    "aryl",
    "azide",
    "bromide",
    "catalyst",
    "chloride",
    "colorless",
    "colourless",
    "compound",
    "crude",
    "crystalline",
    "crystals",
    "diene",
    "epoxide",
    "ester",
    "foam",
    "fresh",
    "freshly",
    "from",
    "gum",
    "halide",
    "intermediate",
    "iodide",
    "ketone",
    "ligand",
    "material",
    "monomer",
    "of",
    "oil",
    "olefin",
    "phenol",
    "pink",
    "powder",
    "prepared",
    "product",
    "pure",
    "purified",
    "racemic",
    "recrystallized",
    "red",
    "solid",
    "starting",
    "substrate",
    "the",
    "white",
    "yellow",
];

/// A structure of the drawing that a text has a label of.
#[derive(Clone, Debug, PartialEq)]
pub struct Named {
    pub id: u32,
    pub name: String,
    pub formula: MolecularFormula,
}

/// What a letter in the place of a label stands for.
#[derive(Clone)]
struct Stands {
    letter: char,
    id: u32,
    name: String,
    /// `None` where it is not surely the structure alone: `1*`.
    formula: Option<MolecularFormula>,
}

thread_local! {
    /// The letters in the text being read, and what each stands for: what is to be known of a name is asked in
    /// many places, and all but this is the same for every text.
    static STANDS: RefCell<Vec<Stands>> = const { RefCell::new(Vec::new()) };
}

/// The structure that `name` is, in a text that is being read with labels.
pub(super) fn substance(name: &str) -> Option<WrittenReagent> {
    let letter = Some(name.chars().next()?).filter(|c| name.len() == c.len_utf8() && LETTERS.contains(&(*c as u32)))?;
    STANDS.with_borrow(|all| {
        let stands = all.iter().find(|s| s.letter == letter)?;
        Some(WrittenReagent { formula: stands.formula.clone(), ..WrittenReagent::unknown(name.to_string()) })
    })
}

/// [`read_conditions`] of the text at an arrow in which the characters `labels` (in order) are marked as those
/// of structures.
pub fn read_conditions_with(text: &str, labels: &[(Range<usize>, Named)]) -> Vec<WrittenReagent> {
    if labels.is_empty() {
        return read_conditions(text);
    }
    let mut free = LETTERS.filter_map(char::from_u32).filter(|c| !text.contains(*c));
    let mut stands: Vec<Stands> = Vec::new();
    let chars: Vec<char> = text.chars().collect();
    let star = |at: Option<usize>| at.is_some_and(|at| chars.get(at) == Some(&'*'));
    let mut standing = String::new();
    let mut from = 0;
    for (range, named) in labels {
        if range.start < from || range.is_empty() || range.end > chars.len() {
            continue;
        }
        // The reader leaves out a star, which may say anything.
        let (before, behind) = (range.start > from && star(range.start.checked_sub(1)), star(Some(range.end)));
        let name = format!("{}{}{}", if before { "*" } else { "" }, named.name, if behind { "*" } else { "" });
        let known = stands.iter().find(|s| s.id == named.id && s.name == name).map(|s| s.letter);
        let Some(letter) = known.or_else(|| free.next()) else { break };
        if known.is_none() {
            let formula = (!before && !behind).then(|| named.formula.clone());
            stands.push(Stands { letter, id: named.id, name, formula });
        }
        let (start, end) = (range.start - usize::from(before), range.end + usize::from(behind));
        // Two side by side are two.
        if start == from && from > 0 {
            standing.push(' ');
        }
        standing.extend(&chars[from..start]);
        standing.push(letter);
        // Of a name with a bracket right behind only the known ones are told by it.
        if chars.get(end) == Some(&'(') {
            standing.push(' ');
        }
        from = end;
    }
    standing.extend(&chars[from..]);

    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            STANDS.take();
        }
    }
    let reset = Reset;
    STANDS.set(stands.clone());
    let mut read = read_conditions(&standing);
    drop(reset);

    let mut left = stands.clone();
    for reagent in &mut read {
        let own: Vec<&Stands> = stands.iter().filter(|s| reagent.name.contains(s.letter)).collect();
        left.retain(|s| !reagent.name.contains(s.letter));
        if let [one] = own[..] {
            reagent.compound = Some(one.id);
            reagent.formula = one.formula.clone().filter(|_| is_only(&reagent.name, one.letter));
        }
        for one in own {
            reagent.name = reagent.name.replace(one.letter, &one.name);
        }
    }
    // What the text makes something else of (a solvent of a solution, say) is there all the same.
    read.extend(left.into_iter().map(|one| WrittenReagent {
        formula: one.formula,
        compound: Some(one.id),
        ..WrittenReagent::unknown(one.name)
    }));
    read
}

/// Whether `name` is the substance `letter` with nothing but words that say what it is or looks like. `1·HCl`,
/// `Na-1` and `1 (TFA salt)` are others.
fn is_only(name: &str, letter: char) -> bool {
    let mut words = name.split(|c: char| c.is_whitespace() || "()[],:".contains(c)).filter(|w| !w.is_empty());
    words.all(|word| word.chars().eq([letter]) || QUALIFIERS.contains(&word.to_lowercase().as_str()))
}
