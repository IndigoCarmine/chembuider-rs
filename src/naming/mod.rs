//! Structure → IUPAC name: substitutive nomenclature (IUPAC 2013) for organic compounds,
//! compositional nomenclature (Red Book, IUPAC 2005) for inorganic ones.
//!
//! [`iupac_name`] names every connected structure of a drawing. The namer covers a narrow set
//! of classes and refuses everything else with a reason ([`NameResult::Unsupported`]) rather
//! than guess.
//!
//! Supported:
//!
//! - acyclic hydrocarbons up to 9999 carbons (P-14.2.1) and hydrocarbons with separate
//!   carbocycles, the senior ring as parent (P-44.2, P-44.4.1.1): "cyclohexylbenzene";
//! - ring assemblies of identical rings (P-28): "1,1'-biphenyl" (ASCII apostrophes);
//! - monocyclic N/O/S heterocycles of the table in `hetero.rs`, senior to carbocycles
//!   (P-44.2.1.2): "2-phenylpyridine";
//! - von Baeyer bicycles and monospiro systems (P-23.2, P-24.2.1): "bicyclo[2.2.1]heptane";
//! - fused systems with a name of their own (P-25.1, P-25.2; the table in `fused.rs`), with their
//!   "hydro" prefixes, indicated and added hydrogen (P-31.2.3.3, P-58.2): "naphthalen-1-ol",
//!   "2,3-dihydro-1H-indole", "3,4-dihydronaphthalen-1(2H)-one";
//! - lactones, lactams, cyclic anhydrides and imides as pseudoketones (P-64.3.1, P-64.7.2):
//!   "oxepan-2-one";
//! - principal characteristic groups as suffixes, junior ones as prefixes (P-41);
//! - halogen, nitro, alkoxy and acylamino prefixes (P-66.1.1.4.3): "acetamido";
//! - functional class names of esters, acyl halides (P-65.5.1) and anhydrides (P-65.7);
//! - salts of carboxylic acids drawn as ions (P-65.6.2): "potassium propanoate";
//! - inorganic elements and simple salts (IR-3.4.3, IR-5.4; `inorganic.rs`): "calcium dichloride";
//! - substituent groups drawn with attachment points (P-29): "propane-1,3-diyl";
//! - R/S and E/Z descriptors (P-9, P-93; `stereo.rs`, ranked in `cip.rs`): "(2R)-butan-2-ol".
//!
//! Not supported: fused systems outside the table, whose names are built from components
//! ("benzo[a]pyrene"), and other ring systems of three or more rings; monocyclic heterocycles
//! outside the table or partly hydrogenated; sulfur other than in thiols; elements other than C, H, N,
//! O, S and the halogens in organic structures; most charged species and organometallics;
//! salts of metals of more than one common charge (they need an oxidation number,
//! IR-5.4.2.2), coordination compounds, hydrates and molecular inorganic compounds; functional
//! groups outside the list above (imines, azo, ureas…).
//!
//! Constraints worth knowing:
//!
//! - A salt drawn with bonds ("Na–Cl") is one formula unit, named on its own; only the charged
//!   structures of a drawing are named together as one salt.
//! - Wedges are read as absolute configuration. A stereogenic unit the drawing does not fix,
//!   or that sits in a prefix, gets no descriptor; [`iupac_name_with_notes`] says why.
//!
//! Naming choices (where IUPAC 2013 offers several names or PubChem differs):
//!
//! - propan-2-yl, not isopropyl; ethenyl, not vinyl; ethane-1,2-diyl, not ethylene (P-29.6)
//! - retained acetic acid, phenol, aniline, toluene… (P-22.1.3, P-63.2.3); "chloroacetic acid"
//!   without a locant (P-65.1.1.1)
//! - multiplying prefixes, not "per": "hexabromoethane" (P-14.3.4.5)
//! - locants omitted only where P-31.1.4.2.4 allows: "propan-2-one"
//! - enclosing marks per P-16.5: "4-(propan-2-yl)benzoic acid"
//! - Hantzsch–Widman names: oxolane, not tetrahydrofuran; every heterocycle locant cited
//! - cycloalkapolyene, not \[n\]annulene (P-22.1.2)
//! - lactones and lactams as pseudoketones, not "hexano-6-lactone" (P-65.6.3.5.1)
//! - "acetamido", not "acetylamino" (P-66.1.1.4.3)
//! - "hydrogencarbonate" in one word (IR-8.5); "calcium dichloride", not "calcium chloride"
//!   (IR-5.4.2.1)
//! - no multiplicative names or amino-acid retained names: the substitutive name instead
//!
//! [`iupac_alternatives`] gives the other names IUPAC 2013 accepts ([`NameKind`]), built from
//! the structure (another engine `Style`, or recognisers of exact structures in
//! `alternatives.rs`), never by rewriting the PIN's text, and only for exact structures.
//!
//! `docs/naming_wikipedia_coverage.md` maps every example of Wikipedia (ja) "IUPAC命名法" to
//! its test.

mod alternatives;
mod cip;
mod engine;
mod fused;
pub(crate) mod graph;
mod hetero;
mod inorganic;
mod ions;
mod stereo;
mod words;

#[cfg(test)]
mod alternatives_tests;
#[cfg(test)]
mod fused_tests;
#[cfg(test)]
mod inorganic_tests;
#[cfg(test)]
mod stereo_tests;
#[cfg(test)]
mod tests;

use crate::config::Config;
use crate::molecule::{BondStereo, Molecule};
use engine::Style;

/// The outcome of naming.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NameResult {
    /// The IUPAC name (several structures: their names joined by "; ").
    Ok(String),
    /// The structure is outside the supported classes; the reason, in English.
    Unsupported(String),
}

impl NameResult {
    pub fn name(&self) -> Option<&str> {
        match self {
            NameResult::Ok(n) => Some(n),
            NameResult::Unsupported(_) => None,
        }
    }
}

/// The kind of an alternative name ([`iupac_alternatives`]), in the order alternatives are
/// listed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum NameKind {
    /// A retained name accepted in general nomenclature: "glycerol", "succinic acid", "ozone".
    Retained,
    /// A functional class name: "methyl alcohol"; also "methylamine" (P-62.2.1.2 method (3)),
    /// which is formed the same way though IUPAC counts it as substitutive.
    Radicofunctional,
    /// An additive name: "tetrahydrofuran".
    Additive,
    /// A conjunctive name: "cyclohexanemethanol".
    Conjunctive,
    /// A systematic name other than the PIN: "methanal", "trans-but-2-ene".
    Systematic,
    /// A name IUPAC 2013 no longer recommends but still met: "ε-caprolactone" (P-65.6.3.5),
    /// "propylene" for –CH(CH3)–CH2– (P-29.6.2.3), "perbromoethane" (P-14.3.4.5).
    Traditional,
    /// Reserved; never produced.
    Japanese,
}

impl NameKind {
    /// Every kind, in the order alternatives are listed.
    pub const ALL: [NameKind; 7] = [
        NameKind::Retained,
        NameKind::Radicofunctional,
        NameKind::Additive,
        NameKind::Conjunctive,
        NameKind::Systematic,
        NameKind::Traditional,
        NameKind::Japanese,
    ];

    /// The kind in English words ("retained name"), for reports; the panel shows it localised.
    pub fn label(self) -> &'static str {
        match self {
            NameKind::Retained => "retained name",
            NameKind::Radicofunctional => "functional class name",
            NameKind::Additive => "additive name",
            NameKind::Conjunctive => "conjunctive name",
            NameKind::Systematic => "systematic name",
            NameKind::Traditional => "traditional name",
            NameKind::Japanese => "Japanese name",
        }
    }
}

/// Everything naming says about a drawing: the IUPAC name ([`iupac_name`]), the notes of
/// [`iupac_name_with_notes`] and the alternative names of [`iupac_alternatives`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Naming {
    pub name: NameResult,
    pub notes: Vec<String>,
    pub alternatives: Vec<(NameKind, String)>,
}

/// The IUPAC name of everything drawn in `mol` (every connected structure, joined by "; "),
/// expanding abbreviations with the built-in fragment set. The label of a compound is its structure.
pub fn iupac_name(mol: &Molecule) -> NameResult {
    iupac_name_with_config(mol, &Config::default())
}

/// [`iupac_name`] with the abbreviations of `config`.
pub fn iupac_name_with_config(mol: &Molecule, config: &Config) -> NameResult {
    name_and_notes(mol, config).0
}

/// [`iupac_name`], with a note on every stereogenic unit the name leaves without a descriptor
/// and why (in English): "C2: stereocentre drawn without a wedge or hash bond starting at it".
pub fn iupac_name_with_notes(mol: &Molecule) -> (NameResult, Vec<String>) {
    name_and_notes(mol, &Config::default())
}

fn name_and_notes(mol: &Molecule, config: &Config) -> (NameResult, Vec<String>) {
    let mol = &*mol.resolve_compounds().molecule;
    if let Some(refused) = refused_brackets(mol) {
        return (refused, vec![]);
    }
    let (names, notes) = names_and_notes(mol, config);
    (joined(names), notes)
}

/// Brackets (a polymer's repeat unit, a multiple group) change what the atoms stand for;
/// naming the atoms as drawn would name the wrong compound.
fn refused_brackets(mol: &Molecule) -> Option<NameResult> {
    mol.brackets().next().is_some().then(|| NameResult::Unsupported("brackets (polymers, multiple groups)".into()))
}

/// The other names of everything drawn in `mol` beside its IUPAC name, each with its kind,
/// without duplicates, ordered by kind ([`NameKind::ALL`]). In a drawing of several compounds
/// each alternative replaces one compound's name, the others keep their IUPAC names ("methyl
/// alcohol; formaldehyde"). Empty if the drawing cannot be named; never a retained name with
/// substituents (P-65.1.1.2), so most structures have none.
pub fn iupac_alternatives(mol: &Molecule) -> Vec<(NameKind, String)> {
    iupac_naming(mol).alternatives
}

/// The IUPAC name, its notes and the alternatives of `mol` at once.
pub fn iupac_naming(mol: &Molecule) -> Naming {
    iupac_naming_with_config(mol, &Config::default())
}

/// [`iupac_naming`] with the abbreviations of `config`.
pub fn iupac_naming_with_config(mol: &Molecule, config: &Config) -> Naming {
    let mol = &*mol.resolve_compounds().molecule;
    if let Some(name) = refused_brackets(mol) {
        return Naming { name, notes: vec![], alternatives: vec![] };
    }
    // One preferred naming gives the name, its notes and the structures' alternatives.
    let preferred = compounds(mol, config, Style::Preferred, true);
    let name = joined(preferred.names.clone());
    let notes = preferred.notes.clone();
    let alternatives = match &name {
        NameResult::Ok(_) => alternatives_of(mol, config, preferred),
        NameResult::Unsupported(_) => vec![],
    };
    Naming { name, notes, alternatives }
}

/// The styles of the engine that give alternatives, and their kind.
const STYLES: [(Style, NameKind); 4] = [
    (Style::Retained, NameKind::Retained),
    (Style::Systematic, NameKind::Systematic),
    (Style::AddedHydrogen, NameKind::Systematic),
    (Style::Per, NameKind::Traditional),
];

/// [`iupac_alternatives`] of a drawing whose every compound is named, `preferred` its compounds
/// named in [`Style::Preferred`] with their alternatives.
fn alternatives_of(mol: &Molecule, config: &Config, preferred: Compounds) -> Vec<(NameKind, String)> {
    let Some(pins) = preferred.names.iter().map(|n| n.name().map(str::to_string)).collect::<Option<Vec<String>>>()
    else {
        return vec![];
    };
    let mut each = preferred.alternatives;
    for (style, kind) in STYLES {
        let styled = compounds(mol, config, style, false);
        for (i, name) in styled.names.into_iter().enumerate() {
            if let NameResult::Ok(n) = name
                && n != pins[i]
            {
                each[i].push((kind, n));
            }
        }
    }
    let pin = pins.join("; ");
    let mut out: Vec<(NameKind, String)> = Vec::new();
    for (i, alternatives) in each.into_iter().enumerate() {
        for (kind, alternative) in alternatives {
            let mut names = pins.clone();
            names[i] = alternative;
            let whole = names.join("; ");
            if whole != pin && !out.iter().any(|(_, n)| *n == whole) {
                out.push((kind, whole));
            }
        }
    }
    out.sort_by_key(|&(kind, _)| kind);
    out
}

/// The names of the compounds of a drawing as one result.
fn joined(names: Vec<NameResult>) -> NameResult {
    if names.is_empty() {
        return NameResult::Unsupported("nothing drawn".into());
    }
    let several = names.len() > 1;
    let mut ok = Vec::new();
    for (i, n) in names.into_iter().enumerate() {
        match n {
            NameResult::Ok(s) => ok.push(s),
            NameResult::Unsupported(r) if several => {
                return NameResult::Unsupported(format!("structure {}: {r}", i + 1));
            }
            unsupported => return unsupported,
        }
    }
    NameResult::Ok(ok.join("; "))
}

/// One name per compound drawn in `mol`, in drawing order: each neutral connected structure (a
/// salt drawn with bonds, "Cl–Ca–Cl", among them), and all the charged structures together as
/// one salt ("potassium propanoate"), in the place of the first.
pub fn iupac_names(mol: &Molecule) -> Vec<NameResult> {
    iupac_names_with_config(mol, &Config::default())
}

/// [`iupac_names`] with the abbreviations of `config`.
pub fn iupac_names_with_config(mol: &Molecule, config: &Config) -> Vec<NameResult> {
    names_and_notes(mol, config).0
}

/// [`iupac_names_with_config`], with the notes of [`iupac_name_with_notes`].
fn names_and_notes(mol: &Molecule, config: &Config) -> (Vec<NameResult>, Vec<String>) {
    let c = compounds(&mol.resolve_compounds().molecule, config, Style::Preferred, false);
    (c.names, c.notes)
}

/// The compounds of a drawing as named in one style: each one's name, with the alternatives
/// that come from its structure when `alternatives` is set; and the notes on the stereogenic
/// units.
struct Compounds {
    names: Vec<NameResult>,
    notes: Vec<String>,
    alternatives: Vec<Vec<(NameKind, String)>>,
}

/// [`iupac_names_with_config`] in `style`.
fn compounds(mol: &Molecule, config: &Config, style: Style, alternatives: bool) -> Compounds {
    let mut names = Vec::new();
    let mut each = Vec::new();
    let mut notes = Vec::new();
    let mut ions = Vec::new();
    let mut salt_at = None;
    // The reason a charged structure was refused: the reason the salt it belongs to is.
    let mut refused_ion = None;
    for atoms in graph::components(mol) {
        let mut alts = alternatives.then(Vec::new);
        let nameless = atoms.iter().map(|&i| &mol.atoms[i]).find(|a| a.compound.is_some());
        let named = match nameless {
            Some(label) => Err(format!("unknown label \u{201c}{}\u{201d}", label.element)),
            None => name_component(mol, &atoms, config, style, &mut notes, alts.as_mut()),
        };
        match named {
            Ok(Component::Ions(found)) => {
                if salt_at.is_none() {
                    salt_at = Some(names.len());
                    names.push(NameResult::Unsupported(String::new()));
                    each.push(Vec::new());
                }
                ions.extend(found);
            }
            Ok(Component::Neutral(name)) => {
                names.push(NameResult::Ok(name));
                each.push(alts.unwrap_or_default());
            }
            Err(r) => {
                let charge: i32 = atoms.iter().map(|&i| mol.atoms[i].charge as i32).sum();
                if refused_ion.is_none() && charge != 0 {
                    refused_ion = Some(r.clone());
                }
                names.push(NameResult::Unsupported(r));
                each.push(Vec::new());
            }
        }
    }
    if let Some(i) = salt_at {
        if alternatives && let Some(n) = ions::salt_name_unmultiplied(&ions) {
            each[i].push((NameKind::Systematic, n));
        }
        names[i] = match (ions::salt_name(&ions), refused_ion) {
            (Ok(n), _) => NameResult::Ok(n),
            (Err(_), Some(r)) | (Err(r), None) => NameResult::Unsupported(r),
        };
    }
    Compounds { names, notes, alternatives: each }
}

/// What one connected structure is.
enum Component {
    /// A neutral compound, by its name; a salt drawn with bonds ("Na–Cl") among them.
    Neutral(String),
    /// The ions of a charged structure: one ion drawn on its own, or a metal bonded to anions
    /// of more charge than its own ("Na–O–SO₃⁻"). The ions of a drawing make one salt.
    Ions(Vec<ions::Ion>),
}

/// The name of one connected structure in `style`: a table cation, an inorganic structure, or
/// one named by the substitutive engine. Stereo notes go to `notes`, structural alternatives to
/// `alternatives`.
fn name_component(
    mol: &Molecule,
    atoms: &[usize],
    config: &Config,
    style: Style,
    notes: &mut Vec<String>,
    alternatives: Option<&mut Vec<(NameKind, String)>>,
) -> Result<Component, String> {
    let raw = graph::expand(mol, atoms, config)?;
    if let Some(c) = ions::recognise_cation(&raw) {
        return Ok(Component::Ions(vec![ions::Ion {
            name: ions::IonName::Table { name: c.name, compound: false },
            charge: c.charge.into(),
        }]));
    }
    if let Some(found) = inorganic::name(&raw) {
        return Ok(match found? {
            inorganic::Inorganic::Element(e) => {
                // IR-3.4.3: "ozone", acceptable beside "trioxygen", for the open O–O–O molecule
                // (two bonds); a ring of three is another species (cyclo-, IR-3.4.3).
                if let Some(alts) = alternatives
                    && e.name == "oxygen"
                    && e.atoms == 3
                    && raw.bonds.len() == 2
                {
                    alts.push((NameKind::Retained, "ozone".into()));
                }
                Component::Neutral(e.english()?)
            }
            // A salt drawn with bonds is neutral and complete: one formula unit, named on its
            // own (IR-5.4), not pooled with the other structures' ions into a double salt.
            inorganic::Inorganic::Ions(ions) if ions.iter().map(|i| i.charge).sum::<i32>() == 0 => {
                if let Some(alts) = alternatives
                    && let Some(n) = ions::salt_name_unmultiplied(&ions)
                {
                    alts.push((NameKind::Systematic, n));
                }
                Component::Neutral(ions::salt_name(&ions)?)
            }
            inorganic::Inorganic::Ions(ions) => Component::Ions(ions),
        });
    }
    let g = graph::to_graph(&raw)?;
    let p = graph::perceive(&g)?;
    let units = stereo::units(&g);
    let namer = engine::Namer::new(&g, &p).with_stereo(&units).with_style(style);
    let name = namer.name()?;
    let unit_notes = namer.notes();
    let charge = g.net_charge();
    if let Some(alts) = alternatives
        && charge == 0
    {
        alts.extend(alternatives::of_structure(&g, &p, &units, &namer, unit_notes.is_empty()));
    }
    notes.extend(unit_notes);
    Ok(if charge == 0 {
        Component::Neutral(name)
    } else {
        Component::Ions(vec![ions::Ion { name: ions::IonName::Organic(name), charge }])
    })
}

/// Whether the drawing has stereo bonds (wedges, hashes, wavy bonds). The name cites the
/// configurations they fix where it can; [`iupac_name_with_notes`] lists those it leaves out.
pub fn has_stereo_marks(mol: &Molecule) -> bool {
    mol.bonds.iter().any(|b| {
        matches!(
            b.stereo,
            BondStereo::WedgeUp
                | BondStereo::WedgeDown
                | BondStereo::Hashed
                | BondStereo::HollowWedge
                | BondStereo::Wavy
        )
    })
}
