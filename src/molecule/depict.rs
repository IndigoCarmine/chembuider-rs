//! Display rules for a molecule drawing, independent of any UI or rendering backend: which atoms
//! get a label, what the label says (folded hydrogens, implicit-H count, charge, the side the
//! hydrogens go on), and which atoms are over-bonded. The editor and the file writers all draw
//! from these rules.

use super::lookup::AtomLookup;
use super::{charged_max_valence, charged_valence};
use crate::widget::rich_text::{RichText, Script, SpanStyle};

/// Which side of the element symbol the displayed hydrogens go on.
/// `Right` is the normal reading order ("OH", "NH2"); `Left` mirrors it ("HO", "H2N")
/// so the hydrogens point into free space when the bonds come from the right.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HSide {
    Right,
    Left,
}

/// Averages the unit directions from the atom toward its (non-folded) neighbors: when they
/// point right (x-sum above a small deadzone) the hydrogens flip to the left. Near-vertical
/// sums and unbonded atoms keep the default `Right`.
pub(crate) fn h_side(mol: &impl AtomLookup, atom_id: u32) -> HSide {
    const H_FLIP_DEADZONE: f32 = 0.1;
    let Some(atom) = mol.atom_by_id(atom_id) else { return HSide::Right };
    let mut sum_x = 0.0_f32;
    for nid in mol.neighbor_atom_ids(atom_id) {
        if folded_h(mol, nid) {
            continue;
        }
        let Some(n) = mol.atom_by_id(nid) else { continue };
        let dx = n.pos[0] - atom.pos[0];
        let dy = n.pos[1] - atom.pos[1];
        let len = (dx * dx + dy * dy).sqrt();
        if len > 1e-6 {
            sum_x += dx / len;
        }
    }
    if sum_x > H_FLIP_DEADZONE { HSide::Left } else { HSide::Right }
}

/// A styled atom label plus the char range (over the flattened text) of the element
/// symbol — the part that gets centered on the atom position.
pub struct AtomLabel {
    pub rich: RichText,
    pub anchor_chars: std::ops::Range<usize>,
    /// The label is written mirrored, toward the left ("HO", `C₂H₅O`): it ends on the atom
    /// instead of starting there, which a file writer records as right alignment.
    pub mirrored: bool,
}

/// Length in chars of the leading element token of a parsed label's flat text: the first
/// `[A-Z][a-z]*` run ("CO2Et" → "C", "Cl" → "Cl", "OTf" → "O"), falling back to a single
/// char for labels that start otherwise (e.g. italic "tBu").
fn element_token_len(flat: &str) -> usize {
    let mut chars = flat.chars();
    let Some(first) = chars.next() else { return 0 };
    if !first.is_ascii_uppercase() {
        return 1;
    }
    1 + chars.take_while(|c| c.is_ascii_lowercase()).count()
}

/// A condensed label written mirrored, for when its bonds come from the right: its formula
/// units in reverse, so the attachment atom ends on the atom, as ChemDraw writes them. A unit
/// is an element token, its count and the hydrogens after it; one heavy atom with hydrogens is
/// mirrored too (`OC_2H_5` → `C₂H₅O`, `CH_2OH` → `HOH₂C`). Characters keep their style.
///
/// A name is one unit too, unless it is made of the pieces of what it stands for (`OMe`): `OTBS`
/// is `TBSO`, and `TDP` stays `TDP`, its last letter on the atom, where ChemDraw has it.
///
/// Returns the mirrored text and the chars of it that are the attachment atom's symbol, or
/// `None` when there is nothing to mirror (a single symbol: `Ph`, `Cl`) or the label is not a
/// plain run of element tokens and counts (italic `tBu`, `N(CH_3)_2`): those are kept as typed.
fn mirrored_condensed_label(element: &RichText) -> Option<(RichText, std::ops::Range<usize>)> {
    type Run = Vec<(char, SpanStyle)>;
    #[derive(Default)]
    struct Unit {
        symbol: Run,
        count: Run,
        hydrogens: Run,
        /// The symbol in it the bond goes to: all of an element's, the last capital and what
        /// follows it of a name.
        anchor: std::ops::Range<usize>,
    }
    let chars: Run = element.spans.iter().flat_map(|s| s.text.chars().map(|c| (c, s.style))).collect();
    let normal = |style: &SpanStyle| style.script == Script::Normal;
    let text: Vec<char> = chars.iter().map(|(c, _)| *c).collect();
    // One symbol is no name to look up.
    let groups = (text.iter().filter(|c| c.is_ascii_uppercase()).count() > 1).then(crate::reaction::formula_groups);
    let mut units: Vec<Unit> = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let (c, style) = chars[i];
        if !(c.is_ascii_uppercase() && normal(&style)) {
            return None;
        }
        let start = i;
        i += 1;
        while i < chars.len() && chars[i].0.is_ascii_lowercase() && normal(&chars[i].1) {
            i += 1;
        }
        if let Some(name) = groups.as_ref().and_then(|g| g.whole_name(&text, start)) {
            i = i.max(start + name);
        }
        let symbol = chars[start..i].to_vec();
        let last = text[start..i].iter().rposition(|c| c.is_ascii_uppercase()).unwrap_or(0);
        let anchor = last..last + element_token_len(&text[start + last..i].iter().collect::<String>());
        let mut count = Vec::new();
        while i < chars.len() && chars[i].0.is_ascii_digit() {
            count.push(chars[i]);
            i += 1;
        }
        let is_h = symbol.len() == 1 && symbol[0].0 == 'H';
        match units.last_mut() {
            // Hydrogens belong to the heavy atom (or group) before them: CH₃, C₂H₅, OH.
            Some(unit) if is_h && unit.hydrogens.is_empty() => {
                unit.hydrogens = symbol;
                unit.hydrogens.extend(count);
            }
            _ => units.push(Unit { symbol, count, hydrogens: Vec::new(), anchor }),
        }
    }
    if units.len() < 2 && units.first()?.anchor.start == 0 {
        return None;
    }

    let mut out: Run = Vec::new();
    let mut anchor = 0..0;
    for (k, unit) in units.iter().enumerate().rev() {
        // One heavy atom and its hydrogens reads mirrored too (H₃C, HO); a counted formula
        // (C₂H₅) is kept as written.
        let h_first = !unit.hydrogens.is_empty() && unit.count.is_empty();
        if h_first {
            out.extend(&unit.hydrogens);
        }
        if k == 0 {
            anchor = out.len() + unit.anchor.start..out.len() + unit.anchor.end;
        }
        out.extend(&unit.symbol);
        out.extend(&unit.count);
        if !h_first {
            out.extend(&unit.hydrogens);
        }
    }
    let rich = out.into_iter().fold(RichText::new(), |rich, (c, style)| rich.span(c.to_string(), style));
    Some((rich, anchor))
}

/// Build the styled atom label: hydrogen count as a subscript (CH₃), the charge as a trailing
/// superscript (N⁺), and the label mirrored toward the free side when the bonds come from the
/// right ("H₂N", [`mirrored_condensed_label`]). The element text is rich-text markup
/// (`CO_2Et`, `//t//Bu`).
pub(crate) fn atom_label(mol: &impl AtomLookup, atom: &crate::molecule::Atom) -> AtomLabel {
    let element = RichText::parse(&atom.element);
    let element_flat: String = element.spans.iter().map(|s| s.text.as_str()).collect();
    let h = displayed_h_count(mol, atom.id);
    // A condensed label (no hydrogens of its own) is mirrored when it has units to move.
    let mirror = if h == 0 { mirrored_condensed_label(&element) } else { None };
    let side = if h >= 1 || mirror.is_some() { h_side(mol, atom.id) } else { HSide::Right };

    let mut rich = RichText::new();
    // Anchor on the element token; degenerate labels fall back to the first char.
    let mut anchor_chars = 0..element_token_len(&element_flat).max(1);
    match (side, mirror) {
        (HSide::Left, Some((mirrored, anchor))) => {
            rich = mirrored;
            anchor_chars = anchor;
        }
        _ => {
            if side == HSide::Left {
                // Hydrogens first: "H", then the count subscript ("H₂N").
                rich = rich.text("H");
                let mut before = 1;
                if h > 1 {
                    let count = h.to_string();
                    before += count.chars().count();
                    rich = rich.subscript(count);
                }
                anchor_chars = anchor_chars.start + before..anchor_chars.end + before;
            }
            for span in element.spans {
                rich = rich.span(span.text, span.style);
            }
        }
    }
    if side == HSide::Right && h >= 1 {
        rich = rich.text("H");
        if h > 1 {
            rich = rich.subscript(h.to_string());
        }
    }
    // The charge stays a trailing superscript in both orders.
    match atom.charge {
        0 => {}
        1 => rich = rich.superscript("+"),
        -1 => rich = rich.superscript("-"),
        c if c > 0 => rich = rich.superscript(format!("{c}+")),
        c => rich = rich.superscript(format!("{}-", -c)),
    }

    // The atom's own style covers the whole label, hydrogens and charge included; its font and
    // size apply where the markup sets none (a Greek letter stays in Symbol).
    let style = atom.label_style;
    if !style.is_plain() {
        for span in &mut rich.spans {
            span.style.bold |= style.bold;
            span.style.italic |= style.italic;
            span.style.font = span.style.font.or(style.font);
            span.style.size = span.style.size.or(style.size);
        }
    }

    AtomLabel { rich, anchor_chars, mirrored: side == HSide::Left }
}

/// A hydrogen that is drawn inside its heavy neighbour's label instead of on the canvas,
/// so it gets no vertex of its own and its bond is suppressed (N–H renders as "NH2").
///
/// It must have exactly one bond, to a heavy atom (deuterium is never folded); have come in
/// with a group ([`Atom::group_h`](crate::molecule::Atom::group_h)), not be placed by hand; and
/// still fit in its neighbour's label, whose hydrogens `displayed_h_count` derives from the
/// heavy bond sum (otherwise it would be an invisible cause of an over-valence warning).
pub fn is_folded_h(mol: &crate::molecule::Molecule, atom_id: u32) -> bool {
    folded_h(mol, atom_id)
}

/// [`is_folded_h`] over any [`AtomLookup`], so a per-atom pass can answer it from an index.
pub(crate) fn folded_h(mol: &impl AtomLookup, atom_id: u32) -> bool {
    let Some(atom) = mol.atom_by_id(atom_id) else { return false };
    if atom.element != "H" || !atom.group_h {
        return false;
    }
    let bonds = mol.bonds_for_atom(atom_id);
    if bonds.len() != 1 {
        return false;
    }
    let b = bonds[0];
    let other = if b.begin == atom_id { b.end } else { b.begin };
    let Some(heavy) = mol.atom_by_id(other) else { return false };
    if heavy.element == "H" {
        return false;
    }
    // The same valence `displayed_h_count` fills, so "room" means room in the label.
    let Some(valence) = charged_valence(&heavy.element, heavy.charge) else { return false };

    // Room left on the neighbour: its valence, minus every bond that is not a group hydrogen,
    // minus the group hydrogens folded ahead of this one (by id, so the choice is stable).
    let used: i16 = mol
        .bonds_for_atom(other)
        .iter()
        .map(|nb| {
            let n = if nb.begin == other { nb.end } else { nb.begin };
            match mol.atom_by_id(n) {
                Some(a) if a.element == "H" && a.group_h => (n < atom_id) as i16,
                _ => nb.valence(),
            }
        })
        .sum();
    used < valence
}

pub(crate) fn should_show_label(mol: &impl AtomLookup, atom_id: u32) -> bool {
    let Some(atom) = mol.atom_by_id(atom_id) else { return false };
    if folded_h(mol, atom_id) {
        return false;
    }
    if atom.element == "C" {
        // Carbon: only show when completely isolated (no bonds) so the atom stays visible
        return atom.charge != 0 || mol.bonds_for_atom(atom_id).is_empty();
    }
    true
}

/// True when an atom is over-bonded (marked with a red dashed warning ring): its bond-order
/// sum exceeds `charged_max_valence`, the element's highest common valence moved by its
/// charge, so sulfones and borates are not flagged. Elements with no standard valence aren't
/// checked.
pub fn is_valence_invalid(mol: &crate::molecule::Molecule, atom_id: u32) -> bool {
    let Some(atom) = mol.atom_by_id(atom_id) else { return false };
    let Some(limit) = charged_max_valence(&atom.element, atom.charge) else { return false };
    mol.bond_order_sum(atom_id) > limit
}

/// Total hydrogens to display on a heavy atom = explicit folded-H neighbors +
/// implicit H needed to satisfy valence. Computed as the [`charged_valence`] minus the
/// bond-order sum to *non-folded* neighbors, which naturally includes both.
pub(crate) fn displayed_h_count(mol: &impl AtomLookup, atom_id: u32) -> u8 {
    let Some(atom) = mol.atom_by_id(atom_id) else { return 0 };
    let Some(effective) = charged_valence(&atom.element, atom.charge) else { return 0 };
    // A neutral lone atom (no bonds yet) shows just its symbol — placing "O"/"N"/"S" at the
    // cursor should read as O/N/S, not OH2/NH3/SH2. Implicit H appears once it gets a bond or a
    // charge: a lone N⁺ is ammonium, NH4+.
    if atom.charge == 0 && mol.bonds_for_atom(atom_id).is_empty() {
        return 0;
    }
    let bond_sum_heavy: i16 = mol
        .bonds_for_atom(atom_id)
        .iter()
        .filter(|b| {
            let other = if b.begin == atom_id { b.end } else { b.begin };
            !folded_h(mol, other)
        })
        .map(|b| b.valence())
        .sum();
    (effective - bond_sum_heavy).max(0) as u8
}

/// A label as typed into the label box, its counts made subscripts: a run of digits after a
/// letter or a closing bracket (`CH2OH`, `(CH3)3`) becomes `_2` or `_{12}`, and a trailing
/// charge a superscript (`NH4+` → `NH_4^+`). Digits the markup already places (`SO_4^{2-}`,
/// `R\1`) or that count nothing (`13C`, `2,4-DNP`) stay, so markup comes back unchanged. A
/// lone ion (`Fe2+`) is an atom with a charge: see [`typed_ion`].
pub fn subscript_counts(typed: &str) -> String {
    let chars: Vec<char> = typed.chars().collect();
    // The index of the `}` closing the group whose `{` is at `open`, escapes skipped.
    let closing = |open: usize| {
        let mut depth = 0usize;
        let mut k = open;
        while k < chars.len() {
            match chars[k] {
                '\\' => k += 1,
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(k);
                    }
                }
                _ => {}
            }
            k += 1;
        }
        None
    };
    let mut out = String::with_capacity(typed.len() + 4);
    // Whether a digit here counts what comes before it.
    let mut counts = false;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match c {
            '\\' => {
                out.extend(chars.get(i..(i + 2).min(chars.len())).unwrap_or_default());
                i += 2;
                counts = false;
                continue;
            }
            // A script, copied as it is: one character, or a braced group.
            '_' | '^' if i + 1 < chars.len() => {
                let end = if chars[i + 1] == '{' { closing(i + 1) } else { Some(i + 1) };
                if let Some(end) = end {
                    out.extend(&chars[i..=end]);
                    i = end + 1;
                    counts = false;
                    continue;
                }
                counts = false;
            }
            // A font group's head (`{@Symbol:`), copied as it is; its text goes on below.
            '{' if chars.get(i + 1) == Some(&'@') => {
                let mut k = i + 2;
                while k < chars.len() && chars[k] != ':' {
                    k += if chars[k] == '\\' { 2 } else { 1 };
                }
                if k < chars.len() {
                    out.extend(&chars[i..=k]);
                    i = k + 1;
                    counts = false;
                    continue;
                }
                counts = false;
            }
            '0'..='9' if counts => {
                let run: String = chars[i..].iter().take_while(|c| c.is_ascii_digit()).collect();
                i += run.len();
                if run.len() == 1 {
                    out.push('_');
                    out.push_str(&run);
                } else {
                    out.push_str(&format!("_{{{run}}}"));
                }
                counts = false;
                continue;
            }
            // A charge ending the label: `NH4+`, `SO4--`.
            '+' | '-' if i > 0 && chars[i..].iter().all(|c| matches!(c, '+' | '-')) => {
                let signs: String = chars[i..].iter().collect();
                if signs.len() == 1 {
                    out.push('^');
                    out.push_str(&signs);
                } else {
                    out.push_str(&format!("^{{{signs}}}"));
                }
                break;
            }
            // Bold and italic markers change no count.
            '*' | '/' => {}
            c => counts = c.is_alphabetic() || matches!(c, ')' | ']'),
        }
        out.push(c);
        i += 1;
    }
    out
}

/// The element and the charge of a lone ion typed into the label box: an element symbol and a
/// charge, as it is written (`Fe2+`, `Fe^{2+}`, `Cu+`, `Cl-`, `O2-`) or with the sign first
/// (`Fe+2`), or as repeated signs (`Fe++`). `None` for anything else: a label (`NH4+`, `Ph`),
/// a group label read as an element symbol (`Ac`), or an element with no charge (`Fe`).
pub fn typed_ion(typed: &str) -> Option<(String, i8)> {
    let plain: String = typed.chars().filter(|c| !matches!(c, '^' | '{' | '}')).collect();
    let symbol_len =
        plain.char_indices().skip(1).find(|(_, c)| !c.is_ascii_lowercase()).map_or(plain.len(), |(k, _)| k);
    let (symbol, charge) = plain.split_at(symbol_len);
    if !symbol.starts_with(|c: char| c.is_ascii_uppercase()) || super::elements::element_of_label(symbol).is_none() {
        return None;
    }
    let sign = |c: char| match c {
        '+' => Some(1i8),
        '-' => Some(-1),
        _ => None,
    };
    let digits = |d: &str| -> Option<i8> {
        if d.is_empty() { Some(1) } else { d.parse::<i8>().ok().filter(|n| (1..=8).contains(n)) }
    };
    let first = charge.chars().next()?;
    let last = charge.chars().last()?;
    let value = if charge.chars().all(|c| c == first) && sign(first).is_some() {
        // `Fe++`, `O--`.
        sign(first)? * i8::try_from(charge.len()).ok().filter(|n| *n <= 8)?
    } else if let Some(s) = sign(last) {
        // `Fe2+`.
        s * digits(&charge[..charge.len() - 1])?
    } else {
        // `Fe+2`.
        sign(first)? * digits(&charge[1..])?
    };
    Some((symbol.to_string(), value))
}

#[cfg(test)]
mod tests {
    use super::subscript_counts;

    #[test]
    fn typed_counts_become_subscripts() {
        for (typed, markup) in [
            ("CH3", "CH_3"),
            ("CH2OH", "CH_2OH"),
            ("CO2Et", "CO_2Et"),
            ("C12H25", "C_{12}H_{25}"),
            ("N(CH3)2", "N(CH_3)_2"),
            ("Ph3P", "Ph_3P"),
            ("R1", "R_1"),
            ("NH4+", "NH_4^+"),
            ("SO4--", "SO_4^{--}"),
            ("Me3N+", "Me_3N^+"),
            ("**Boc2**N", "**Boc_2**N"),
            ("//t//Bu3Sn", "//t//Bu_3Sn"),
            ("{@Arial,12:C6H5}", "{@Arial,12:C_6H_5}"),
        ] {
            assert_eq!(subscript_counts(typed), markup, "{typed}");
        }
    }

    #[test]
    fn digits_the_markup_places_or_that_count_nothing_stay() {
        for typed in [
            "C",
            "Ph",
            "CO_2Et",
            "C_{12}H_{25}",
            "SO_4^{2-}",
            "NH_4^+",
            "R\\1",
            "13C",
            "2,4-DNP",
            "Fe^{3+}",
            "a_",
            "x^{2",
            "{@Arial",
            "",
        ] {
            assert_eq!(subscript_counts(typed), typed, "{typed}");
        }
    }

    #[test]
    fn a_lone_ion_is_an_element_with_a_charge() {
        use super::typed_ion;
        for (typed, ion) in [
            ("Fe2+", ("Fe", 2)),
            ("Fe3+", ("Fe", 3)),
            ("Fe^{2+}", ("Fe", 2)),
            ("Fe+2", ("Fe", 2)),
            ("Fe++", ("Fe", 2)),
            ("Cu+", ("Cu", 1)),
            ("Cl-", ("Cl", -1)),
            ("O2-", ("O", -2)),
            ("N+", ("N", 1)),
        ] {
            assert_eq!(typed_ion(typed), Some((ion.0.to_string(), ion.1)), "{typed}");
        }
        for typed in ["Fe", "Fe2", "NH4+", "Ph+", "Ac+", "Fe2+3", "Fe+-", "Fe9+", "fe2+", "+", "", "Fe2+x"] {
            assert_eq!(typed_ion(typed), None, "{typed}");
        }
    }

    #[test]
    fn subscript_counts_is_idempotent() {
        for typed in ["CH3", "C12H25", "N(CH3)2", "R\\12", "SO4^{2-}"] {
            let once = subscript_counts(typed);
            assert_eq!(subscript_counts(&once), once, "{typed}");
        }
    }
}
