//! How much of a substance there is, by what is written of it: `2.5 M in hexanes, 1.1 eq`.
//!
//! Everything said of one substance is gathered as [`Say`]s, in the order it stands there, and
//! [`settle`] makes of them the amounts of the table. It gives a value only where all that is said can be
//! meant in one way:
//!
//! * What is not understood, or two different values of one kind, leaves every amount blank.
//! * A range or a bound leaves its own value blank.
//! * A percentage is the content by weight if it says so, or if the substance is sold by it. Any other may be
//!   a purity, by volume, or a yield.
//! * A molarity is the substance's if it is used as a solution, or if what it is dissolved in is
//!   said. Any other is how concentrated the reaction is.
//!
//! A content or a concentration that is stated and not used is told of ([`Settled::unclear`]): what there is
//! to weigh out is then not the pure substance, and nobody knows how much else.

use super::conditions::{Amounts, Unit, WrittenReagent, identity};
use super::reagents::Kind;
use super::written_formula::{has_metal, is_metal};

/// One thing said of a substance.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Say {
    Amount {
        unit: Unit,
        /// `None` where it is not said which number is meant.
        value: Option<f64>,
        /// It stands before the name.
        before: bool,
        /// It stands in an item of its own.
        apart: bool,
    },
    /// What it is dissolved in, right behind the concentration: `2.5 M in hexanes`.
    In(String),
    /// What it is dissolved in, before the concentration: `nBuLi in hexanes (2.5 M)`.
    Behind(String),
    Aqueous,
    /// "Solution".
    Solution,
    /// "Conc.", "sat.", "dil.", "dispersion".
    Strength,
    ByVolume,
    ByWeight,
    /// "Each".
    Each,
    /// Something that is not understood.
    Junk,
}

impl Say {
    pub(super) fn unit(&self) -> Option<Unit> {
        if let Say::Amount { unit, .. } = self { Some(*unit) } else { None }
    }

    pub(super) fn is_equivalents(&self) -> bool {
        matches!(self.unit(), Some(Unit::Equivalents | Unit::MolPercent))
    }

    pub(super) fn is_concentration(&self) -> bool {
        matches!(self.unit(), Some(Unit::Molar(_) | Unit::Normal))
    }

    pub(super) fn is_percent(&self) -> bool {
        matches!(self.unit(), Some(Unit::Percent | Unit::WeightPercent | Unit::Content))
    }

    pub(super) fn is_volume(&self) -> bool {
        matches!(self.unit(), Some(Unit::Volume(_)))
    }
}

/// What the statements come to.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Settled {
    pub amounts: Amounts,
    /// It is diluted by it is not known how much.
    pub unclear: bool,
}

/// A value that is said once, or more than once and always the same.
#[derive(Default)]
struct Slot {
    said: bool,
    value: Option<f64>,
}

impl Slot {
    /// `false` if it contradicts what was said before.
    fn put(&mut self, value: Option<f64>) -> bool {
        let near = |a: f64, b: f64| (a - b).abs() <= 1e-9 * a.abs().max(b.abs());
        let same = match (self.value, value) {
            (Some(a), Some(b)) => near(a, b),
            (a, b) => a == b,
        };
        let agrees = !self.said || same;
        self.said = true;
        self.value = value;
        agrees
    }
}

/// Names of oils a hydride is sold in.
pub(super) const OILS: [&str; 6] = ["oil", "mineral oil", "paraffin oil", "paraffin", "ミネラルオイル", "鉱油"];

fn is_water(name: &str) -> bool {
    identity(name) == "H2O"
}

/// A salt or base of the first two groups, which nobody measures by its own volume.
fn is_salt(of: &WrittenReagent) -> bool {
    const SALTS: [&str; 9] = ["Li", "Na", "K", "Rb", "Cs", "Mg", "Ca", "Sr", "Ba"];
    of.kind != Kind::Solvent
        && of.formula.as_ref().is_some_and(|f| f.counts.iter().any(|(el, _)| SALTS.contains(&el.as_str())))
}

/// Whether it is bought or kept as a solution of a known molarity.
fn is_solution(of: &WrittenReagent) -> bool {
    const SOLUTIONS: [&str; 48] = [
        "OsO4",
        "AIBN",
        "LiCl",
        "nBuLi",
        "LDA",
        "LiHMDS",
        "NaHMDS",
        "KHMDS",
        "DIBAL",
        "Red-Al",
        "LiAlH4",
        "LiBH4",
        "9-BBN",
        "BH3·THF",
        "BH3·SMe2",
        "BBr3",
        "TiCl4",
        "TBAF",
        "SmI2",
        "TMSCHN2",
        "KOtBu",
        "NaOtBu",
        "LiOtBu",
        "NaOMe",
        "NaOEt",
        "ZnCl2",
        "(COCl)2",
        "AlCl3",
        "BCl3",
        "SnCl4",
        "Et2Zn",
        "ZnEt2",
        "Me2Zn",
        "ZnMe2",
        "Me3Al",
        "AlMe3",
        "Et3Al",
        "AlEt3",
        "Et2AlCl",
        "EtAlCl2",
        "Me2AlCl",
        "Et3B",
        "BEt3",
        "LiBHEt3",
        "MeNH2",
        "Me2NH",
        "CH2N2",
        "ICl",
    ];
    let name = identity(&of.name);
    // Of a metal and carbon: `MeMgBr`, `PhLi`.
    let organometallic = of.formula.as_ref().is_some_and(|f| f.counts.iter().any(|(el, _)| el == "C"))
        && ["Li", "MgBr", "MgCl", "MgI", "ZnBr", "ZnCl", "ZnI", "MgCl·LiCl"].iter().any(|end| name.ends_with(end));
    (of.kind == Kind::Diluted && !BY_WEIGHT.contains(&name))
        || SOLUTIONS.contains(&name)
        || ["sBuLi", "tBuLi"].contains(&name)
        || organometallic
}

/// Names that are of a solution, whatever is said of it.
fn is_diluted_by_name(name: &str) -> bool {
    const NAMES: [&str; 16] = [
        "formalin",
        "bleach",
        "塩酸",
        "盐酸",
        "アンモニア水",
        "過酸化水素水",
        "hydrochloric acid",
        "hydrobromic acid",
        "hydroiodic acid",
        "hydriodic acid",
        "hydrofluoric acid",
        "ammonium hydroxide",
        "NH4OH",
        "ヨウ化水素酸",
        "sodium hypochlorite",
        "NaOCl",
    ];
    NAMES.contains(&name) || NAMES.contains(&name.to_lowercase().as_str())
}

/// Whether it is a salt or a base that is said to be, or may be, in water.
fn in_water(of: &WrittenReagent, says: &[Say]) -> bool {
    let organic = says.iter().any(|s| matches!(s, Say::In(name) if !is_water(name)));
    is_salt(of) && !BY_WEIGHT.contains(&identity(&of.name)) && !organic
}

/// Sold by their content in another form than a solution of so many moles.
const BY_WEIGHT: [&str; 4] = ["NaH", "KH", "mCPBA", "HCHO"];

/// Whether so many moles in a litre are of the substance itself, by where they stand.
pub(super) fn takes_molarity(of: &WrittenReagent, molarity: f64, says: &[Say], before: bool) -> bool {
    if of.kind == Kind::Solvent || of.formula.is_none() || molarity <= 0.0 {
        return false;
    }
    // Weaker ones are as often the reaction's.
    let strong = molarity >= 0.5 || identity(&of.name) == "SmI2";
    let solution = is_solution(of);
    if says.iter().any(|s| matches!(s, Say::In(_) | Say::Aqueous | Say::Solution)) {
        // `HATU (1.2 eq, 0.2 M in DMF)`: how concentrated the reaction is.
        let organic = says.iter().any(|s| matches!(s, Say::In(name) if !is_water(name)));
        return solution || !organic || !says.iter().any(Say::is_equivalents);
    }
    let behind_water = says.iter().any(|s| matches!(s, Say::Behind(name) if is_water(name)));
    (before && (solution || is_salt(of))) || (solution && strong) || (behind_water && is_salt(of))
}

/// Whether a percentage that does not say of what is the content by weight.
fn is_content(of: &WrittenReagent, says: &[Say]) -> bool {
    let metal = of.formula.as_ref().is_some_and(has_metal);
    let solvent =
        says.iter().find_map(|s| if let Say::In(name) | Say::Behind(name) = s { Some(name.as_str()) } else { None });
    match (of.kind, solvent) {
        // Of a liquid in another it is as often by volume.
        (Kind::Diluted, Some(solvent)) => {
            metal || is_water(solvent) || OILS.contains(&solvent) || ["HBr", "HI", "HF"].contains(&identity(&of.name))
        }
        (Kind::Diluted, None) => true,
        (Kind::Reagent, Some(solvent)) => metal || is_water(solvent),
        (Kind::Reagent, None) => says.contains(&Say::Aqueous),
        (Kind::Solvent, _) => false,
    }
}

/// The amounts of `of` by all that is said of it.
pub(super) fn settle(of: &WrittenReagent, says: &[Say]) -> Settled {
    /// One proton or hydroxide each, so normal is molar.
    const MONOBASIC: [&str; 12] =
        ["HCl", "HBr", "HI", "HF", "HNO3", "HClO4", "NaOH", "KOH", "LiOH", "CsOH", "NH3", "NH4OH"];
    const GASES: [&str; 6] = ["H2", "O2", "O3", "CO", "CO2", "ethylene"];
    let name = identity(&of.name);
    let solvent = of.kind == Kind::Solvent;
    let [mut equivalents, mut mass, mut volume, mut molarity, mut percent] = [(); 5].map(|()| Slot::default());
    let mut agrees = !says.contains(&Say::Junk);
    let (mut before, mut apart, mut percent_apart) = (false, false, false);
    let own_percent = says.iter().any(|s| s.is_percent() && !matches!(s, Say::Amount { apart: true, .. }));
    let mut loading = false;
    let mut by_weight = says.contains(&Say::ByWeight);
    let mut by_volume = says.contains(&Say::ByVolume);
    let mut other_content = false;
    // A yield is said last.
    let mut said_behind_percent = false;
    for say in says {
        let Say::Amount { unit, value, before: first, apart: alone } = say else { continue };
        let value = value.filter(|v| v.is_finite() && *v > 0.0);
        said_behind_percent |= percent.said;
        agrees &= match unit {
            Unit::Equivalents => equivalents.put(value),
            Unit::MolPercent => {
                loading = true;
                // Divided, 5 mol% is 0.05 to the last digit.
                equivalents.put(value.map(|v| v / 100.0))
            }
            Unit::Mass(g) => (*alone && GASES.contains(&name)) || mass.put(value.map(|v| v * g)),
            Unit::Volume(ml) => volume.put(value.map(|v| v * ml)),
            Unit::Molar(m) => {
                before |= *first;
                apart |= *alone;
                molarity.put(value.map(|v| v * m))
            }
            Unit::Normal => {
                before |= *first;
                apart |= *alone;
                molarity.put(value.filter(|_| MONOBASIC.contains(&name)))
            }
            // Its content is said, and this the yield.
            Unit::Percent if *alone && own_percent => true,
            Unit::Percent | Unit::WeightPercent | Unit::Content => {
                by_weight |= *unit == Unit::WeightPercent;
                by_volume |= *unit == Unit::Content;
                percent_apart |= *alone;
                percent.put(value.filter(|v| *v <= 100.0))
            }
            Unit::Amount => true,
            Unit::Concentration => {
                other_content = true;
                true
            }
            Unit::Other | Unit::Times => true,
        };
    }
    let known = of.formula.is_some() && !solvent;
    let strength = says.iter().any(|s| match s {
        Say::Aqueous | Say::Solution | Say::Strength => true,
        Say::In(name) | Say::Behind(name) => OILS.contains(&name.as_str()),
        _ => false,
    });
    if !agrees {
        let content = strength || molarity.said || percent.said || other_content || says.contains(&Say::Junk);
        return Settled { amounts: Amounts::default(), unclear: known && content };
    }

    let own_molarity = molarity.value.filter(|m| !apart && takes_molarity(of, *m, says, before));
    let amount = equivalents.said || mass.said;
    let dissolved = says.iter().any(|s| matches!(s, Say::In(_) | Say::Behind(_) | Say::Aqueous | Say::Solution));
    let content = if by_volume || !known {
        None
    } else if by_weight {
        // `TsOH (10 wt%)` may be how much is used.
        percent.value.filter(|_| dissolved || amount || volume.said || of.kind == Kind::Diluted)
    } else {
        let in_oil = says.iter().any(|s| matches!(s, Say::In(name) if OILS.contains(&name.as_str())));
        percent.value.filter(|_| (!percent_apart || in_oil) && is_content(of, says))
    };
    let mut unclear = known && other_content;
    if known && percent.said && content.is_none() {
        // Alone at the end it is the yield, but of what is sold by its content.
        let content = of.kind == Kind::Diluted && own_molarity.is_none();
        unclear |= !percent_apart || said_behind_percent || content || dissolved || percent.value.is_none();
    }
    if known && molarity.said && own_molarity.is_none() {
        // Of anything else it is the reaction's.
        let metal = of.formula.as_ref().is_some_and(|f| f.counts.iter().any(|(el, _)| is_metal(el)));
        unclear |= if equivalents.said {
            is_solution(of) || in_water(of, says)
        } else {
            metal || of.kind == Kind::Diluted || is_solution(of) || amount
        };
    }
    if known && (strength || is_diluted_by_name(&of.name)) && content.is_none() && own_molarity.is_none() {
        unclear = true;
    }
    if solvent && percent.said && amount {
        unclear = true;
    }
    // `5 mol% Pd` is of some compound of it.
    let element = of.formula.as_ref().is_some_and(|f| f.counts.len() == 1 && is_metal(&f.counts[0].0));
    unclear |= element && loading;
    let measured =
        !GASES.contains(&name) && (!is_salt(of) || is_solution(of) || own_molarity.is_some() || strength || dissolved);
    let amounts = Amounts {
        equivalents: equivalents.value,
        sample_mass: mass.value,
        percent_weight: content,
        molarity: own_molarity,
        volume: volume.value.filter(|_| measured),
    };
    Settled { amounts, unclear }
}

/// Give what is said of a mixture to the parts it can only be of: for each part, what is said of it.
pub(super) fn share(
    parts: &[WrittenReagent],
    says: &[Say],
    ratio: Option<&[f64]>,
    each: Option<&(Vec<f64>, Unit)>,
) -> Vec<Vec<Say>> {
    /// Gases, sold in a solvent: a concentration behind the mixture is theirs too, and the volume is that of
    /// the solution.
    const DISSOLVED: [&str; 4] = ["HCl", "HBr", "HI", "NH3"];
    /// Those that are measured by volume as solvents are.
    const LIQUIDS: [&str; 12] =
        ["AcOH", "TFA", "HCO2H", "Et3N", "DIPEA", "piperidine", "morpholine", "Ac2O", "TFAA", "MsOH", "HFIP", "Et2NH"];
    let mut own = vec![Vec::new(); parts.len()];
    // `HCl/AcOH (4 M in dioxane)` is of a third.
    if says.iter().any(|s| matches!(s, Say::Junk | Say::In(_))) {
        return vec![vec![Say::Junk]; parts.len()];
    }
    let plain = |unit: Unit, value: Option<f64>| Say::Amount { unit, value, before: false, apart: false };
    if let Some((values, unit)) = each {
        if values.len() == parts.len() && !says.iter().any(|s| s.unit().is_some()) {
            for (own, value) in own.iter_mut().zip(values) {
                own.push(plain(*unit, Some(*value)));
            }
        }
        return own;
    }
    if says.contains(&Say::Each) {
        let theirs = |s: &&Say| s.is_equivalents() || s.is_volume() || matches!(s.unit(), Some(Unit::Mass(_)));
        return vec![says.iter().filter(theirs).cloned().collect(); parts.len()];
    }
    let concentration = says.iter().any(Say::is_concentration);
    let volume = match says.iter().filter(|s| s.is_volume()).collect::<Vec<_>>()[..] {
        [Say::Amount { unit: Unit::Volume(ml), value: Some(v), .. }] => Some(v * ml),
        _ => None,
    };
    let liquid = |p: &WrittenReagent| p.kind == Kind::Solvent || LIQUIDS.contains(&identity(&p.name));
    if let (Some(ratio), Some(volume)) = (ratio, volume)
        && ratio.len() == parts.len()
        && ratio.iter().all(|r| r.is_finite())
        && parts.iter().all(liquid)
        && !concentration
        && !says.contains(&Say::ByWeight)
    {
        let sum: f64 = ratio.iter().sum();
        for (own, share) in own.iter_mut().zip(ratio) {
            own.push(plain(Unit::Volume(1.0), Some(volume * share / sum)));
        }
    }
    let solutes: Vec<usize> = (0..parts.len()).filter(|&k| parts[k].kind != Kind::Solvent).collect();
    let gas = DISSOLVED.contains(&identity(&parts[0].name)) && parts.len() == 2;
    let solute = match solutes[..] {
        [one] => one,
        // `HBr/AcOH (33%)`.
        [0, 1] if gas && identity(&parts[1].name) == "AcOH" => 0,
        _ => return own,
    };
    for say in says {
        match say {
            Say::Amount { before, value, unit, .. } if say.is_concentration() || say.is_percent() => {
                let gas = gas && solute == 0;
                let theirs = solute == 0 && (*before || gas);
                own[solute].push(Say::Amount {
                    unit: *unit,
                    value: value.filter(|_| theirs),
                    before: *before,
                    apart: false,
                });
                if gas && say.is_concentration() && ratio.is_none() {
                    own[0].push(Say::In(parts[1].name.clone()));
                    if let Some(volume) = volume {
                        own[0].push(plain(Unit::Volume(1.0), Some(volume)));
                    }
                }
            }
            Say::Aqueous | Say::Solution | Say::Strength => own[solute].push(say.clone()),
            _ if say.is_equivalents() && solutes.len() == 1 => own[solute].push(say.clone()),
            _ => {}
        }
    }
    own
}
