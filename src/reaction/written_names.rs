//! The names of the drawing's own compounds in the text at an arrow ([`crate::molecule::compound`]): `1
//! (1.2 eq)`, `NaH and 2a`.
//!
//! Where a name stands is found first ([`find`]), and one letter that no text has is put in its place. The text
//! is then read as any other, that letter being a substance with the formula of the structure: its amounts are
//! worked out in the same way as those of anything else, and a text that names nothing is read exactly as
//! without names.
//!
//! # Where a name stands
//!
//! The parts of an item are what is joined in it by `and`, `+`, `in`, `/`, …. A name stands where a part is
//! nothing but it, its amounts and the words that only qualify:
//!
//! * It goes before a formula (`C1`, `S2`) and before the same name in the table of reagents. But a longer
//!   name that is known is that substance: `C` and `Pd` are not in `Pd/C`.
//! * A number has only amounts beside it (`5 mol% 1`, `1 (1.2 eq)`), or is joined to other substances. Beside a
//!   condition or another number it is shown as a name that is not known, rather than left out.
//! * One that could be a time or a mass (`3h`, `1g`) is that where something else is said with it, and see
//!   [`A_TIME_ALONE_IS_THE_NAME`].
//!
//! What the reader then does not take for a substance by itself was no name.

use std::cell::RefCell;
use std::ops::Range;

use super::*;
use crate::widget::rich_text::{RichText, Script};

/// Whether `3h`, `1d` or `1g` as all of an item is the compound of that name, where the drawing has one; or else
/// the time or the mass. With an amount (`3h (1.2 eq)`) it is the compound either way.
///
/// **To be decided by the user**: this is what was there first. The one place it is decided.
pub(super) const A_TIME_ALONE_IS_THE_NAME: bool = true;

/// The letters that stand for names: of a script (Canadian syllabics) in which no reaction is written, and that
/// is read as words are, with spaces.
const LETTERS: std::ops::RangeInclusive<u32> = 0x1401..=0x166c;

/// A compound of the drawing that a text may name.
#[derive(Clone, Debug)]
pub struct Named {
    pub id: u32,
    pub formula: MolecularFormula,
    /// As it is told in a text, and as it is shown.
    chars: Vec<char>,
    name: String,
    number: bool,
    /// The name could be a time or a mass.
    quantity: bool,
}

impl Named {
    pub fn new(id: u32, name: &str, formula: MolecularFormula) -> Self {
        let chars = normalized(name);
        Self {
            id,
            formula,
            number: chars.iter().all(|c| c.is_ascii_digit()),
            quantity: quantity(&chars, 0).is_some_and(|said| said.end == chars.len()),
            chars,
            name: name.to_string(),
        }
    }

    /// Where the name ends that stands at `at` as a word of its own.
    fn at(&self, chars: &[char], at: usize) -> Option<usize> {
        let end = at + self.chars.len();
        let fits = chars.get(at..end)? == self.chars.as_slice();
        let next = chars.get(end);
        let apart = next.is_none_or(|c| c.is_whitespace() || "([/+&".contains(*c))
            || (next == Some(&'.') && chars[end + 1..].iter().all(|c| c.is_whitespace()));
        let before = at.checked_sub(1).is_none_or(|k| chars[k].is_whitespace() || ")]/+&".contains(chars[k]));
        (fits && apart && before).then_some(end)
    }
}

/// A name found in a text.
#[derive(Clone, Debug, PartialEq)]
struct Place {
    /// Its place among the names given.
    named: usize,
    /// The name, in the characters of the text.
    span: Range<usize>,
    /// It with the brackets it stands alone in: `(1)`.
    whole: Range<usize>,
    /// It may be something else.
    unsure: bool,
}

/// What a letter stands for.
#[derive(Clone)]
struct Stands {
    name: String,
    compound: Option<(u32, MolecularFormula)>,
}

thread_local! {
    /// The letters in the text being read: what is to be known of a name is asked in many places, and all but this
    /// is the same for every text.
    static STANDS: RefCell<Vec<Stands>> = const { RefCell::new(Vec::new()) };
}

fn letter(k: usize) -> Option<char> {
    char::from_u32(LETTERS.start() + u32::try_from(k).ok()?).filter(|c| LETTERS.contains(&(*c as u32)))
}

fn index(c: char) -> Option<usize> {
    LETTERS.contains(&(c as u32)).then(|| (c as u32 - LETTERS.start()) as usize)
}

/// The compound that `name` is, in a text that is being read with names.
pub(super) fn substance(name: &str) -> Option<WrittenReagent> {
    let mut chars = name.chars();
    let (Some(k), None) = (index(chars.next()?), chars.next()) else { return None };
    STANDS.with_borrow(|all| {
        let stands = all.get(k)?;
        let formula = stands.compound.as_ref().map(|(_, formula)| formula.clone());
        Some(WrittenReagent { formula, ..WrittenReagent::unknown(name.to_string()) })
    })
}

/// [`read_conditions`] of `chars` with the letters of `stands` in it.
fn read_standing(chars: &[char], stands: Vec<Stands>) -> Vec<WrittenReagent> {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            STANDS.take();
        }
    }
    let _reset = Reset;
    STANDS.set(stands);
    read_conditions(&chars.iter().collect::<String>())
}

/// `chars` with a letter for each of `places`, `of` telling which.
fn put(chars: &[char], places: &[Place], of: impl Fn(usize) -> Option<char>) -> Vec<char> {
    let mut out = chars.to_vec();
    for (k, place) in places.iter().enumerate().rev() {
        if let Some(c) = of(k) {
            out.splice(place.whole.clone(), [c]);
        }
    }
    out
}

fn stands_of(place: &Place, names: &[Named]) -> Stands {
    let named = &names[place.named];
    Stands { name: named.name.clone(), compound: (!place.unsure).then(|| (named.id, named.formula.clone())) }
}

/// The places in `chars` that are read as the names they are.
fn sure_places(chars: &[char], names: &[Named]) -> Vec<Place> {
    if names.is_empty() || chars.iter().any(|c| index(*c).is_some()) {
        return Vec::new();
    }
    let mut places = find(chars, names);
    places.truncate(LETTERS.count());
    // One that the reader makes part of a longer name was none; without it others may be told apart better.
    for _ in 0..4 {
        if places.is_empty() {
            break;
        }
        let read = read_standing(&put(chars, &places, letter), places.iter().map(|p| stands_of(p, names)).collect());
        let alone = |k: usize| read.iter().any(|r| r.name.chars().eq(letter(k)));
        let before = places.len();
        let mut k = 0;
        places.retain(|_| {
            k += 1;
            alone(k - 1)
        });
        if places.len() == before {
            break;
        }
    }
    places
}

/// [`read_conditions`] at an arrow of a drawing whose compounds are `names`: one named is that structure, before
/// anything else the name could be.
pub fn read_conditions_with(text: &str, names: &[Named]) -> Vec<WrittenReagent> {
    let chars = normalized(text);
    let places = sure_places(&chars, names);
    if places.is_empty() {
        return read_conditions(text);
    }
    // A letter for each name now, so that one written twice is one.
    let mut kinds: Vec<(usize, bool)> = places.iter().map(|p| (p.named, p.unsure)).collect();
    kinds.sort_unstable();
    kinds.dedup();
    let of = |k: usize| letter(kinds.binary_search(&(places[k].named, places[k].unsure)).ok()?);
    let one = |kind: &(usize, bool)| places.iter().find(|p| (p.named, p.unsure) == *kind).map(|p| stands_of(p, names));
    let stands: Vec<Stands> = kinds.iter().filter_map(one).collect();
    let mut read = read_standing(&put(&chars, &places, of), stands.clone());
    for reagent in &mut read {
        let stands_for = |c: char| index(c).and_then(|k| stands.get(k));
        let mut chars = reagent.name.chars();
        if let (Some(own), None) = (chars.next().and_then(stands_for), chars.next()) {
            reagent.compound = own.compound.as_ref().map(|(id, _)| *id);
        }
        reagent.name =
            reagent.name.chars().map(|c| stands_for(c).map_or_else(|| c.to_string(), |s| s.name.clone())).collect();
    }
    read
}

/// A text to look for names in, before what they stand for is worked out.
pub(crate) struct Spelled(Vec<char>);

impl Spelled {
    pub(crate) fn new(text: &str) -> Self {
        Self(normalized(text))
    }

    /// Whether `name` is in it as a word: a compound of it may be named there, or not.
    pub(crate) fn has(&self, name: &str) -> bool {
        let name = normalized(name);
        let over = |end: usize| self.0.get(end).is_none_or(|c| !c.is_alphanumeric());
        let ends = |at: usize| at + name.len();
        !name.is_empty()
            && (0..self.0.len()).any(|at| starts_word(&self.0, at) && self.0[at..].starts_with(&name) && over(ends(at)))
    }
}

/// Where `text` (plain) names the compounds `names`: the id of each and where it stands, in characters.
pub(crate) fn mentions(text: &str, names: &[Named]) -> Vec<(u32, Range<usize>)> {
    // Of the characters some are written with two here.
    let from: Vec<usize> =
        text.chars().enumerate().flat_map(|(k, c)| vec![k; if c == '\u{2103}' { 2 } else { 1 }]).collect();
    let sure = sure_places(&normalized(text), names).into_iter().filter(|p| !p.unsure);
    sure.filter_map(|p| Some((names[p.named].id, from[p.span.start]..from.get(p.span.end - 1)? + 1))).collect()
}

/// The markup `markup` with `new` in the place of what `spans` are of its plain text (the lines parted by a
/// line break). A name set in several ways (`**2**a`) is then set as its first letter is.
pub(crate) fn rewritten(markup: &str, spans: &[Range<usize>], new: &str) -> String {
    let mut from = 0;
    let line = |line: &str| {
        let count = RichText::parse(line).char_count();
        let own = from..from + count;
        from += count + 1;
        let mut line = line.to_string();
        let mut own: Vec<Range<usize>> = spans
            .iter()
            .filter(|s| own.start <= s.start && s.end <= own.end)
            .map(|s| s.start - own.start..s.end - own.start)
            .collect();
        own.sort_by_key(|s| std::cmp::Reverse(s.start));
        for span in own {
            let (rich, map) = RichText::parse_mapped(&line);
            let (first, last) = (map[span.start], map[span.end - 1]);
            let plain = rich.styles_in(span.clone()).iter().all(|s| s.script == Script::Normal);
            line = if plain && last - first + 1 == span.len() {
                let escaped = RichText::plain(new).to_compact_markup();
                let chars: Vec<char> = line.chars().collect();
                chars[..first].iter().chain(&escaped.chars().collect::<Vec<_>>()).chain(&chars[last + 1..]).collect()
            } else {
                let mut told = false;
                rich.map_range(span, |_, _| if std::mem::replace(&mut told, true) { String::new() } else { new.into() })
                    .to_compact_markup()
            };
        }
        line
    };
    markup.split('\n').map(line).collect::<Vec<_>>().join("\n")
}

// --- Where a name stands ---

fn find(chars: &[char], names: &[Named]) -> Vec<Place> {
    let mut places = Vec::new();
    let mut from = 0;
    for (_, item) in split_in_lines(chars) {
        let same = |a: &char, b: &char| a == b || (*a == '\n' && *b == ' ');
        let here = |at: &usize| chars[*at..*at + item.len()].iter().zip(&item).all(|(a, b)| same(a, b));
        let Some(at) = (from..=chars.len().saturating_sub(item.len())).find(here) else { continue };
        from = at + item.len();
        let moved = |r: Range<usize>| r.start + at..r.end + at;
        places.extend(in_item(&item, names).into_iter().map(|p| Place {
            span: moved(p.span),
            whole: moved(p.whole),
            ..p
        }));
    }
    places
}

/// What joins the part before it to the next.
#[derive(Clone, Copy, PartialEq)]
enum Joint {
    And,
    In,
    Slash,
}

fn in_item(item: &[char], names: &[Named]) -> Vec<Place> {
    let begins = skip_spaces(item, 0);
    // `(1) (1.2 eq)`: the number of a step has something behind it.
    let substance = |at: &usize| scan(&item[*at..], 0).iter().any(|s| !s.words.is_empty());
    let start = skip_spaces(item, step(item, begins).filter(substance).unwrap_or(begins));
    if !(start..item.len()).any(|at| starts_word(item, at) && names.iter().any(|n| n.at_or_in(item, at))) {
        return Vec::new();
    }
    // Longer names that are known, over which none of these goes.
    let close = closers(item);
    let known: Vec<Range<usize>> = (start..item.len())
        .filter(|&at| starts_word(item, at) && !item[at].is_whitespace())
        .filter_map(|at| Some(at..known_at(item, &close, at)?))
        .collect();
    let mut parts: Vec<(Range<usize>, Option<Joint>)> = Vec::new();
    let mut from = start;
    let mut joint = None;
    let mut past = start;
    for at in outside(item).into_iter().filter(|&at| at >= start) {
        if at < past {
            continue;
        }
        let word = |words: &[&str]| starts_word(item, at).then(|| phrase(item, at, words, true)).flatten();
        let cut = if item[at] == '/' {
            Some((at + 1, Joint::Slash))
        } else {
            word(&["in"]).map(|end| (end, Joint::In)).or_else(|| word(JOINERS).map(|end| (end, Joint::And)))
        };
        // The name of a compound is no "in" and no "+".
        if let Some((end, next)) = cut {
            parts.push((from..at, joint));
            (from, joint, past) = (end, Some(next), end);
        }
    }
    parts.push((from..item.len(), joint));

    let read: Vec<Option<Place>> =
        parts.iter().enumerate().map(|(k, (part, _))| in_part(item, part, k == 0, names, &known)).collect();
    let mut places = Vec::new();
    for (k, place) in read.iter().enumerate() {
        let Some(mut place) = place.clone() else { continue };
        if names[place.named].number && parts.len() > 1 {
            // Joined to substances it is one, too; `2 and 3 h`, `1/10` are something else, or may be.
            let bad = |o: usize| {
                let joint = parts[k.max(o)].1;
                let part = &item[parts[o].0.clone()];
                let digits =
                    part.iter().any(char::is_ascii_digit) && part.iter().all(|c| c.is_ascii_digit() || *c == ' ');
                let none = scan(part, 0).iter().all(|s| s.words.is_empty());
                read[o].is_none() && (none || (digits && joint != Some(Joint::And)))
            };
            let beside = [k.checked_sub(1), Some(k + 1).filter(|o| *o < parts.len())];
            place.unsure |= beside.into_iter().flatten().any(bad);
        }
        places.push(place);
    }
    places
}

impl Named {
    /// [`at`](Self::at), or in a bracket that begins there.
    fn at_or_in(&self, chars: &[char], at: usize) -> bool {
        self.at(chars, at).is_some() || (chars[at] == '(' && self.in_brackets(chars, at).is_some())
    }

    /// The name alone in the brackets that begin at `at`: where it begins, and where they end.
    fn in_brackets(&self, chars: &[char], at: usize) -> Option<(usize, usize)> {
        let from = skip_spaces(chars, at + 1);
        let end = from + self.chars.len();
        let own = chars.get(from..end)? == self.chars.as_slice();
        let close = skip_spaces(chars, end);
        (own && chars.get(close) == Some(&')')).then_some((from, close + 1))
    }
}

/// Whether a word can begin at `at`.
fn starts_word(chars: &[char], at: usize) -> bool {
    at.checked_sub(1).is_none_or(|k| !chars[k].is_alphanumeric())
}

/// The name that the part `part` of `item` is, if it is one with its amounts.
fn in_part(item: &[char], part: &Range<usize>, first: bool, names: &[Named], known: &[Range<usize>]) -> Option<Place> {
    let chars = &item[..part.end];
    outside(&item[part.clone()]).into_iter().map(|k| part.start + k).find_map(|at| {
        // The longest: `2` is no `2 a`.
        let here = names.iter().enumerate().filter_map(|(k, n)| {
            let bare = n.at(item, at).filter(|end| *end <= part.end).map(|end| (at..end, at..end));
            let bracket = || {
                let (from, end) = Some(at).filter(|&at| item[at] == '(').and_then(|at| n.in_brackets(chars, at))?;
                Some((from..from + n.chars.len(), at..end))
            };
            Some((k, bare.or_else(bracket)?))
        });
        let (named, (span, whole)) = here.max_by_key(|(_, (span, _))| span.len())?;
        let name = &names[named];
        let inside = |r: &&Range<usize>| r.start <= whole.start && whole.end <= r.end && r.len() > whole.len();
        if known.iter().any(|r| inside(&r)) || in_longer_name(item, &whole) {
            return None;
        }
        // The number of an amount or a condition: `1 eq`, `2 h`, `1:1`.
        let further = [quantity(item, at).map(|s| s.end), ratio(item, at, true).map(|r| r.1), condition(item, at)];
        if further.into_iter().flatten().any(|end| end > whole.end) {
            return None;
        }
        let one = |chars: &[char]| {
            let mut all = scan(chars, 0);
            (all.len() == 1).then(|| all.remove(0)).filter(|s| s.words.is_empty())
        };
        let blank = |chars: &[char]| chars.iter().all(|c| c.is_whitespace() || *c == '.');
        let (before, behind) = (&item[part.start..at], &item[whole.end..part.end]);
        let (ahead, own) = (one(before)?, one(behind)?);
        let junk = |s: &Segment| s.says.contains(&Say::Junk);
        let picky = name.number || name.quantity;
        let much = |s: &Segment| s.has_amount() && !junk(s);
        // `rt 1`, `1 reflux`.
        let beside = |s: &Segment| name.number && s.condition && !much(s);
        let ahead_fits = blank(before)
            || beside(&ahead)
            || (!ahead.condition && if picky { much(&ahead) || ahead.catalyst } else { ahead.read });
        if !ahead_fits || (name.number && junk(&own)) || !(blank(behind) || own.read) {
            return None;
        }
        if name.quantity {
            let told = much(&own) || !blank(before);
            let alone = first && !own.condition && A_TIME_ALONE_IS_THE_NAME;
            if own.condition && !much(&own) || !(told || alone) {
                return None;
            }
        }
        Some(Place { named, span, whole, unsure: beside(&ahead) || beside(&own) })
    })
}

/// Whether the word around `own` is one substance that is known, and not by this name: `Pd/C`, `CuI·SMe2`.
fn in_longer_name(item: &[char], own: &Range<usize>) -> bool {
    /// What a metal is on, in a catalyst.
    const SUPPORTS: [&str; 9] = ["C", "Al2O3", "BaSO4", "CaCO3", "SiO2", "TiO2", "CeO2", "alumina", "SrCO3"];
    let from = (0..own.start).rev().take_while(|&k| !item[k].is_whitespace()).last().unwrap_or(own.start);
    let to = (own.end..item.len()).find(|&k| item[k].is_whitespace()).unwrap_or(item.len());
    // Without the bracket behind it that says how much.
    let to = (own.end..to).find(|&k| item[k] == '(').unwrap_or(to);
    if from == own.start && to == own.end {
        return false;
    }
    let word = string(&item[from..to]);
    let on_support = word.split_once('/').is_some_and(|(metal, support)| {
        SUPPORTS.contains(&support)
            && super::formula(metal).is_some_and(|f| f.counts.len() == 1 && is_metal(&f.counts[0].0))
    });
    on_support || super::substance(&word).is_some()
}
