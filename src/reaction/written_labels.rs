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

thread_local! {
    /// The letters in the text being read, and what each stands for: what is to be known of a name is asked in
    /// many places, and all but this is the same for every text.
    static STANDS: RefCell<Vec<(char, Named)>> = const { RefCell::new(Vec::new()) };
}

/// The structure that `name` is, in a text that is being read with labels.
pub(super) fn substance(name: &str) -> Option<WrittenReagent> {
    let letter = Some(name.chars().next()?).filter(|c| name.len() == c.len_utf8() && LETTERS.contains(&(*c as u32)))?;
    STANDS.with_borrow(|all| {
        let (_, named) = all.iter().find(|(c, _)| *c == letter)?;
        Some(WrittenReagent { formula: Some(named.formula.clone()), ..WrittenReagent::unknown(name.to_string()) })
    })
}

/// [`read_conditions`] of the text at an arrow in which the characters `labels` (in order) are marked as those
/// of structures.
pub fn read_conditions_with(text: &str, labels: &[(Range<usize>, Named)]) -> Vec<WrittenReagent> {
    if labels.is_empty() {
        return read_conditions(text);
    }
    let mut free = LETTERS.filter_map(char::from_u32).filter(|c| !text.contains(*c));
    let mut stands: Vec<(char, Named)> = Vec::new();
    let chars: Vec<char> = text.chars().collect();
    let mut standing = String::new();
    let mut from = 0;
    for (range, named) in labels {
        if range.start < from || range.is_empty() || range.end > chars.len() {
            continue;
        }
        let known = stands.iter().find(|(_, s)| s.id == named.id).map(|(c, _)| *c);
        let Some(letter) = known.or_else(|| free.next()) else { break };
        if known.is_none() {
            stands.push((letter, named.clone()));
        }
        standing.extend(&chars[from..range.start]);
        standing.push(letter);
        // Of a name with a bracket right behind only the known ones are told by it.
        if chars.get(range.end) == Some(&'(') {
            standing.push(' ');
        }
        from = range.end;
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
        let own: Vec<&(char, Named)> = stands.iter().filter(|(c, _)| reagent.name.contains(*c)).collect();
        left.retain(|(c, _)| !reagent.name.contains(*c));
        if let [(letter, named)] = own[..] {
            reagent.compound = Some(named.id);
            reagent.formula = is_only(&reagent.name, *letter).then(|| named.formula.clone());
        }
        for (letter, named) in own {
            reagent.name = reagent.name.replace(*letter, &named.name);
        }
    }
    // What the text makes something else of (a solvent of a solution, say) is there all the same.
    read.extend(left.into_iter().map(|(_, named)| WrittenReagent {
        formula: Some(named.formula),
        compound: Some(named.id),
        ..WrittenReagent::unknown(named.name)
    }));
    read
}

/// Whether `name` is the substance `letter` with nothing but words that say what it is or looks like. `1·HCl`,
/// `Na-1` and `1 (TFA salt)` are others.
fn is_only(name: &str, letter: char) -> bool {
    let mut words = name.split(|c: char| c.is_whitespace() || "()[],:".contains(c)).filter(|w| !w.is_empty());
    words.all(|word| word.chars().eq([letter]) || QUALIFIERS.contains(&word.to_lowercase().as_str()))
}
