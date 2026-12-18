use crate::molecule::fragment::{FragAtom, FragBond, Fragment, ring_positions};
use crate::molecule::{BondOrder, BondStereo};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};

// ─── JSON-serializable shortcut/action types ──────────────────────────────────

/// Action that applies to a hovered atom.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum AtomAction {
    Fragment { fragment: String },
    Ring { ring: usize },
    Chain { chain: usize },
    Zigzag { zigzag: usize },
    Charge { charge: i8 },
}

/// Action that applies to a hovered bond.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum BondAction {
    Stereo { stereo: BondStereo },
    Order { order: BondOrder },
    Ring { ring: usize },
    Fragment { fragment: String },
}

/// Action for the select tool's arrow-key operations.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum SelectionAction {
    MoveUp,
    MoveDown,
    MoveLeft,
    MoveRight,
    RotateCW,
    RotateCCW,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AtomShortcut {
    pub key: String,
    #[serde(default)]
    pub ctrl: bool,
    #[serde(default)]
    pub alt: bool,
    #[serde(flatten)]
    pub action: AtomAction,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BondShortcut {
    pub key: String,
    #[serde(default)]
    pub ctrl: bool,
    #[serde(default)]
    pub alt: bool,
    #[serde(flatten)]
    pub action: BondAction,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SelectionShortcut {
    pub key: String,
    #[serde(default)]
    pub ctrl: bool,
    #[serde(default)]
    pub shift: bool,
    #[serde(default)]
    pub alt: bool,
    pub action: SelectionAction,
}

// ─── Fragment definition (JSON-portable mirror of fragment.rs) ────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FragmentDef {
    pub name: String,
    pub atoms: Vec<FragAtomDef>,
    pub bonds: Vec<FragBondDef>,
    pub attach_idx: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FragAtomDef {
    pub element: String,
    pub pos: [f32; 2],
    #[serde(default)]
    pub charge: i8,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FragBondDef {
    pub begin: usize,
    pub end: usize,
    pub order: BondOrder,
}

impl FragmentDef {
    pub fn to_fragment(&self) -> Fragment {
        Fragment {
            name: self.name.clone(),
            atoms: self
                .atoms
                .iter()
                .map(|a| FragAtom { element: a.element.clone(), pos: a.pos, charge: a.charge })
                .collect(),
            bonds: self.bonds.iter().map(|b| FragBond { begin: b.begin, end: b.end, order: b.order.clone() }).collect(),
            attach_idx: self.attach_idx,
        }
    }

    /// [`Fragment::validate`] for this definition — the same check, not a second copy of it.
    pub fn validate(&self) -> Result<(), String> {
        self.to_fragment().validate()
    }
}

// ─── Drawing style (user-tunable appearance) ──────────────────────────────────

/// All values are in screen pixels. Every field has a `#[serde(default)]`, so a user
/// config may set only the parameters they care about (or omit the whole `style` block).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StyleConfig {
    /// Atom label font size: the document's, which a label with a size of its own
    /// ([`LabelStyle::size`](crate::molecule::LabelStyle::size)) scales.
    #[serde(default = "def_label_size")]
    pub label_size: f32,
    /// Bond line thickness.
    #[serde(default = "def_bond_width")]
    pub bond_width: f32,
    /// Perpendicular spacing between the lines of a double/triple bond.
    #[serde(default = "def_double_bond_offset")]
    pub double_bond_offset: f32,
    /// Base radius of the hover/selection/hotspot rings drawn around atoms.
    /// (Label backgrounds are now tight rectangles; see `label_bg_pad`.)
    #[serde(default = "def_atom_bg_radius")]
    pub atom_bg_radius: f32,
    /// Half-width of the wide end of a stereo wedge (solid/hash).
    #[serde(default = "def_wedge_width")]
    pub wedge_width: f32,
    /// Thickness of a bold/heavy bond.
    #[serde(default = "def_bold_width")]
    pub bold_width: f32,
    /// Dash length for dashed bonds.
    #[serde(default = "def_dash_len")]
    pub dash_len: f32,
    /// Gap length between dashes for dashed bonds.
    #[serde(default = "def_dash_gap")]
    pub dash_gap: f32,
    /// Amplitude of a wavy bond.
    #[serde(default = "def_wavy_amplitude")]
    pub wavy_amplitude: f32,
    /// Gap left between a trimmed bond tip and the label's bounding box.
    #[serde(default = "def_label_trim_pad")]
    pub label_trim_pad: f32,
    /// Padding of the white rectangle painted behind an atom label. Kept below
    /// `label_trim_pad` so the background never overpaints a trimmed bond tip.
    #[serde(default = "def_label_bg_pad")]
    pub label_bg_pad: f32,
}

/// One point of a ChemDraw document in the editor's pixels at zoom 1: a document's bond is
/// 14.4 pt and the editor's [`DEFAULT_BOND_LENGTH`](crate::widget::DEFAULT_BOND_LENGTH) units
/// at [`SCALE_FACTOR`](crate::widget::SCALE_FACTOR) pixels each, the scale `molecule::cdx`
/// reads and writes coordinates at.
const PT: f32 = crate::widget::SCALE_FACTOR * crate::widget::DEFAULT_BOND_LENGTH / 14.4;

// ChemDraw's drawing style (its ACS-like default: 10 pt labels and 0.6 pt lines on a 14.4 pt
// bond). Text, lines and arrowheads are written to a document at ChemDraw's sizes, and
// ChemDraw's own documents are drawn in them; drawn in these, a structure looks the same here
// and in ChemDraw.
fn def_label_size() -> f32 {
    10.0 * PT
}
fn def_bond_width() -> f32 {
    0.6 * PT
}
fn def_double_bond_offset() -> f32 {
    2.6 * PT
}
fn def_atom_bg_radius() -> f32 {
    9.0
}
fn def_wedge_width() -> f32 {
    1.3 * PT
}
fn def_bold_width() -> f32 {
    2.0 * PT
}
fn def_dash_len() -> f32 {
    0.8 * PT
}
fn def_dash_gap() -> f32 {
    1.2 * PT
}
fn def_wavy_amplitude() -> f32 {
    1.2 * PT
}
fn def_label_trim_pad() -> f32 {
    1.2 * PT
}
fn def_label_bg_pad() -> f32 {
    0.8 * PT
}

impl StyleConfig {
    /// ChemDraw's drawing style (its ACS-like default: 10 pt labels and 0.6 pt lines on a
    /// 14.4 pt bond), in the editor's pixels: how a structure is drawn for a document, so it
    /// sits beside ones drawn in ChemDraw. It is the default style.
    pub fn chemdraw() -> Self {
        Self::default()
    }
}

impl Default for StyleConfig {
    fn default() -> Self {
        Self {
            label_size: def_label_size(),
            bond_width: def_bond_width(),
            double_bond_offset: def_double_bond_offset(),
            atom_bg_radius: def_atom_bg_radius(),
            wedge_width: def_wedge_width(),
            bold_width: def_bold_width(),
            dash_len: def_dash_len(),
            dash_gap: def_dash_gap(),
            wavy_amplitude: def_wavy_amplitude(),
            label_trim_pad: def_label_trim_pad(),
            label_bg_pad: def_label_bg_pad(),
        }
    }
}

// ─── Top-level Config ─────────────────────────────────────────────────────────

/// The name of the file, inside a config directory, that holds the shortcuts and the drawing
/// style ([`Config::load_from`], [`Config::save_to`]).
pub const CONFIG_FILE_NAME: &str = "chembuilder_config.json";
/// The name of the directory, inside a config directory, that holds the user's fragments, one
/// `<name>.json` file each ([`Config::load_from`], [`Config::save_to`]).
pub const FRAGMENTS_DIR_NAME: &str = "fragments";

/// The shortcuts, drawing style and fragments the editor works with.
///
/// Read from a saved `chembuilder_config.json`, each list (`atom_shortcuts`,
/// `bond_shortcuts`, `selection_shortcuts`, `fragments`) keeps the entries this version reads
/// and skips, with a warning on stderr, each one it does not: a shortcut with an action, a
/// selection action, a bond order or a stereo that a newer version added (or a typo), an
/// inline fragment with a bond order it does not know. So a config saved by a newer version
/// still loads, short of what this one cannot do, instead of falling back to the defaults
/// whole. Saving such a config again writes only the entries that were read.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    #[serde(default, deserialize_with = "skip_unreadable")]
    pub atom_shortcuts: Vec<AtomShortcut>,
    #[serde(default, deserialize_with = "skip_unreadable")]
    pub bond_shortcuts: Vec<BondShortcut>,
    #[serde(default, deserialize_with = "skip_unreadable")]
    pub selection_shortcuts: Vec<SelectionShortcut>,
    /// User-tunable drawing appearance (label size, bond width, …).
    #[serde(default)]
    pub style: StyleConfig,
    /// Inline fragments (legacy / override). Normally empty; loaded from fragments/ dir.
    #[serde(default, deserialize_with = "skip_unreadable")]
    pub fragments: Vec<FragmentDef>,
}

/// A list of a config read entry by entry: each entry that does not read as a `T` is skipped,
/// with a warning on stderr, instead of failing the whole config. The list itself must still be
/// a list.
///
/// This is what lets a config written by a newer version load: a shortcut whose action (or
/// whose [`SelectionAction`], [`BondOrder`] or [`BondStereo`]) is new is left out rather than
/// bound to some other action, which no fallback value could do correctly.
fn skip_unreadable<'de, D, T>(de: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned,
{
    let entries = Vec::<serde_json::Value>::deserialize(de)?;
    Ok(entries
        .into_iter()
        .filter_map(|entry| match serde_json::from_value(entry.clone()) {
            Ok(read) => Some(read),
            Err(e) => {
                eprintln!("Warning: skip {entry} in {CONFIG_FILE_NAME}, which this version does not read: {e}");
                None
            }
        })
        .collect())
}

impl Default for Config {
    /// The built-in defaults compiled into the crate — shortcuts and fragments, but **no file
    /// I/O**. This is what [`ChemStructEditor`](crate::ChemStructEditor) uses unless you assign
    /// it a config of your own. Use [`Config::load`] to additionally read user files from disk.
    fn default() -> Self {
        Self::embedded()
    }
}

impl Config {
    /// Built-in shortcuts and fragments compiled into the crate. Does not touch the filesystem.
    pub fn embedded() -> Self {
        let mut cfg: Config = serde_json::from_str(DEFAULT_SHORTCUTS).expect("embedded shortcuts valid");
        cfg.fragments = builtin_fragments();
        cfg
    }

    /// [`Config::load_from`] the current working directory: `./chembuilder_config.json` and
    /// `./fragments/`.
    ///
    /// What it reads depends on where the program was started. A program that keeps the
    /// user's settings in a directory of its own should call [`Config::load_from`] with that
    /// directory instead (and [`Config::save_to`] to save there).
    pub fn load() -> Self {
        Self::load_from(std::path::Path::new("."))
    }

    /// Load the config saved in `dir`: the shortcuts and drawing style from
    /// `dir/chembuilder_config.json` ([`CONFIG_FILE_NAME`]), then the fragments from
    /// `dir/fragments/` ([`FRAGMENTS_DIR_NAME`]), the same layout [`Config::save_to`] writes.
    ///
    /// Nothing here fails. Without a readable `chembuilder_config.json` the shortcuts and style
    /// are the embedded defaults; one that does not parse is reported on stderr and the
    /// embedded defaults are used instead. The built-in fragments are always there, overridden
    /// by name by the fragments inline in the config file and then by those in `fragments/`; a
    /// fragment file that does not read, or a fragment that does not validate, is skipped with
    /// a warning. Use [`Config::is_saved_in`] to tell whether `dir` holds a config at all, for
    /// example to fall back to another directory when it does not.
    pub fn load_from(dir: &std::path::Path) -> Self {
        // ── Shortcuts ────────────────────────────────────────────────────────
        let path = dir.join(CONFIG_FILE_NAME);
        let mut cfg: Config = if let Ok(text) = std::fs::read_to_string(&path) {
            Self::from_saved(&text).unwrap_or_else(|e| {
                eprintln!("Warning: failed to parse {}: {e}", path.display());
                serde_json::from_str(DEFAULT_SHORTCUTS).expect("embedded shortcuts valid")
            })
        } else {
            serde_json::from_str(DEFAULT_SHORTCUTS).expect("embedded shortcuts valid")
        };

        // ── Fragments ────────────────────────────────────────────────────────
        // Priority: fragments/ directory > inline fragments in JSON > embedded defaults
        let inline = std::mem::take(&mut cfg.fragments);
        cfg.fragments = load_fragments(inline, &dir.join(FRAGMENTS_DIR_NAME));
        cfg
    }

    /// Whether `dir` holds a saved config: a `chembuilder_config.json` ([`CONFIG_FILE_NAME`])
    /// file, which [`Config::load_from`] reads. A `fragments/` directory alone does not count,
    /// since [`Config::save_to`] always writes the config file.
    pub fn is_saved_in(dir: &std::path::Path) -> bool {
        dir.join(CONFIG_FILE_NAME).is_file()
    }

    /// The text of a saved `chembuilder_config.json` as a config, brought up to date.
    pub(crate) fn from_saved(text: &str) -> serde_json::Result<Self> {
        let mut cfg: Config = serde_json::from_str(text)?;
        cfg.add_shift_a_on_bonds();
        cfg.make_3_on_atoms_benzene();
        Ok(cfg)
    }

    /// Give a config saved while `3` on an atom added three carbons the benzene `3` draws now,
    /// the same as `a`.
    ///
    /// A saved config replaces the defaults whole, so without this `3` would go on adding a chain
    /// for anyone who had ever saved. Only the old default itself, a plain `3` bound to a chain of
    /// three, is changed: any other binding of `3` on an atom is the user's own and stays. There
    /// is no telling the old default kept on purpose from one never touched, so to keep the chain
    /// bind it to another key. `3` on a bond (a triple bond) is not touched.
    fn make_3_on_atoms_benzene(&mut self) {
        for s in &mut self.atom_shortcuts {
            if s.key == "3" && !s.ctrl && !s.alt && matches!(s.action, AtomAction::Chain { chain: 3 }) {
                s.action = AtomAction::Fragment { fragment: "benzene".into() };
            }
        }
    }

    /// Give a config saved before `A` drew a benzene on a bond that binding.
    ///
    /// A saved config replaces the defaults whole, so without this `A` on a bond would do nothing
    /// for anyone who had ever saved. Only a config that still has the default `a` gets it: `A` is
    /// the same press as `a`, and with `a` rebound or `A` taken the keys are the user's own. There
    /// is no telling a binding that was never there from one deleted by hand, so deleting this one
    /// from the file does not stick; bind `A` to something else instead.
    fn add_shift_a_on_bonds(&mut self) {
        let plain = |s: &&BondShortcut, key: &str| s.key == key && !s.ctrl && !s.alt;
        if self.bond_shortcuts.iter().any(|s| plain(&s, "A")) {
            return;
        }
        let Some(lower) = self.bond_shortcuts.iter().find(|s| plain(s, "a")) else {
            return;
        };
        if matches!(&lower.action, BondAction::Fragment { fragment } if fragment == "benzene") {
            let upper = BondShortcut { key: "A".into(), ..lower.clone() };
            self.bond_shortcuts.push(upper);
        }
    }

    /// [`Config::save_to`] the current working directory: `./chembuilder_config.json` and
    /// `./fragments/`, what [`Config::load`] reads.
    pub fn save(&self) -> std::io::Result<()> {
        self.save_to(std::path::Path::new("."))
    }

    /// Save the shortcuts and drawing style to `dir/chembuilder_config.json`
    /// ([`CONFIG_FILE_NAME`]) and each fragment to `dir/fragments/<name>.json`
    /// ([`FRAGMENTS_DIR_NAME`]): what [`Config::load_from`] reads back. `dir` is created if it
    /// does not exist yet.
    ///
    /// Fails with [`InvalidInput`](std::io::ErrorKind::InvalidInput), before writing anything,
    /// if a fragment's name is not a plain file name ([`Fragment::validate_name`]): a name like
    /// `../x` would otherwise write outside `fragments/`. Refusing the whole save (rather than
    /// skipping that fragment) tells the caller, and leaves the files on disk as they were.
    pub fn save_to(&self, dir: &std::path::Path) -> std::io::Result<()> {
        for frag in &self.fragments {
            Fragment::validate_name(&frag.name)
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidInput, e))?;
        }
        std::fs::create_dir_all(dir)?;

        // Shortcuts + style (fragments live in their own files)
        let shortcuts = Config {
            atom_shortcuts: self.atom_shortcuts.clone(),
            bond_shortcuts: self.bond_shortcuts.clone(),
            selection_shortcuts: self.selection_shortcuts.clone(),
            style: self.style.clone(),
            fragments: Vec::new(),
        };
        std::fs::write(dir.join(CONFIG_FILE_NAME), serde_json::to_string_pretty(&shortcuts)?)?;

        // Individual fragment files (names checked above)
        let frag_dir = dir.join(FRAGMENTS_DIR_NAME);
        std::fs::create_dir_all(&frag_dir)?;
        for frag in &self.fragments {
            let path = frag_dir.join(format!("{}.json", frag.name));
            std::fs::write(path, serde_json::to_string_pretty(frag)?)?;
        }
        Ok(())
    }

    /// Resolve a fragment name to a Fragment struct.
    pub fn resolve_fragment(&self, name: &str) -> Option<Fragment> {
        if let Some(def) = self.fragments.iter().find(|f| f.name == name) {
            return Some(def.to_fragment());
        }
        if let Some(ring) = name.strip_prefix("ring").and_then(|s| s.parse::<usize>().ok()).and_then(ring_of_size) {
            return Some(ring);
        }
        if name == "benzene" {
            return Some(Fragment::benzene());
        }
        None
    }

    pub fn atom_action_to_fragment(&self, action: &AtomAction) -> Option<ResolvedAtomAction> {
        match action {
            AtomAction::Fragment { fragment } => {
                self.resolve_fragment(fragment).map(ResolvedAtomAction::InsertFragment)
            }
            AtomAction::Ring { ring } => ring_of_size(*ring).map(ResolvedAtomAction::InsertFragment),
            AtomAction::Chain { chain } => Some(ResolvedAtomAction::ExtendChain(*chain, false)),
            AtomAction::Zigzag { zigzag } => Some(ResolvedAtomAction::ExtendChain(*zigzag, true)),
            AtomAction::Charge { charge } => Some(ResolvedAtomAction::ModifyCharge(*charge)),
        }
    }
}

/// Ring sizes a config value may ask for, whether as a `"ringN"` fragment name or a
/// `{"ring": N}` atom shortcut. Both come from user-editable files, so anything outside this
/// range resolves to nothing instead of reaching [`Fragment::ring`], which asserts `n >= 3`.
const RING_SIZES: std::ops::RangeInclusive<usize> = 3..=12;

/// The n-membered carbocycle, if `n` is a ring size config values may ask for.
fn ring_of_size(n: usize) -> Option<Fragment> {
    RING_SIZES.contains(&n).then(|| Fragment::ring(n))
}

/// Resolved atom action ready for the editor to execute.
pub enum ResolvedAtomAction {
    InsertFragment(Fragment),
    ExtendChain(usize, bool),
    ModifyCharge(i8),
}

// ─── Fragment loading ─────────────────────────────────────────────────────────

/// Embedded fragment JSON strings (compile-time, one per file in assets/fragments/).
const BUILTIN_FRAGMENT_STRS: &[&str] = &[
    include_str!("../assets/fragments/Oxo.json"),
    include_str!("../assets/fragments/N.json"),
    include_str!("../assets/fragments/O.json"),
    include_str!("../assets/fragments/OH.json"),
    include_str!("../assets/fragments/OMe.json"),
    include_str!("../assets/fragments/NH2.json"),
    include_str!("../assets/fragments/NO2.json"),
    include_str!("../assets/fragments/SH.json"),
    include_str!("../assets/fragments/SiH3.json"),
    include_str!("../assets/fragments/PH2.json"),
    include_str!("../assets/fragments/F.json"),
    include_str!("../assets/fragments/CF3.json"),
    include_str!("../assets/fragments/Cl.json"),
    include_str!("../assets/fragments/Br.json"),
    include_str!("../assets/fragments/I.json"),
    include_str!("../assets/fragments/H.json"),
    include_str!("../assets/fragments/D.json"),
    include_str!("../assets/fragments/Li.json"),
    include_str!("../assets/fragments/Me.json"),
    include_str!("../assets/fragments/Et.json"),
    include_str!("../assets/fragments/MgBr.json"),
    include_str!("../assets/fragments/BH2.json"),
    include_str!("../assets/fragments/Ac.json"),
    include_str!("../assets/fragments/CO2Me.json"),
    include_str!("../assets/fragments/N3.json"),
    include_str!("../assets/fragments/Boc.json"),
    include_str!("../assets/fragments/Cbz.json"),
    include_str!("../assets/fragments/benzene.json"),
    include_str!("../assets/fragments/BPin.json"),
    include_str!("../assets/fragments/TMS.json"),
    include_str!("../assets/fragments/TBS.json"),
    include_str!("../assets/fragments/Ts.json"),
    include_str!("../assets/fragments/Benz.json"),
    include_str!("../assets/fragments/TEG.json"),
    include_str!("../assets/fragments/TDP.json"),
    include_str!("../assets/fragments/TTP.json"),
    include_str!("../assets/fragments/C2H5.json"),
    include_str!("../assets/fragments/C3H7.json"),
    include_str!("../assets/fragments/C4H9.json"),
    include_str!("../assets/fragments/C5H11.json"),
    include_str!("../assets/fragments/C6H13.json"),
    include_str!("../assets/fragments/C7H15.json"),
    include_str!("../assets/fragments/C8H17.json"),
    include_str!("../assets/fragments/C9H19.json"),
    include_str!("../assets/fragments/C10H21.json"),
    include_str!("../assets/fragments/C11H23.json"),
    include_str!("../assets/fragments/C12H25.json"),
    include_str!("../assets/fragments/Ph.json"),
    include_str!("../assets/fragments/Pr.json"),
    include_str!("../assets/fragments/iPr.json"),
    include_str!("../assets/fragments/Bu.json"),
    include_str!("../assets/fragments/iBu.json"),
    include_str!("../assets/fragments/sBu.json"),
    include_str!("../assets/fragments/tBu.json"),
    include_str!("../assets/fragments/Cy.json"),
    include_str!("../assets/fragments/Bn.json"),
    include_str!("../assets/fragments/PMB.json"),
    include_str!("../assets/fragments/Tr.json"),
    include_str!("../assets/fragments/Bz.json"),
    include_str!("../assets/fragments/Piv.json"),
    include_str!("../assets/fragments/Ms.json"),
    include_str!("../assets/fragments/Tf.json"),
    include_str!("../assets/fragments/TES.json"),
    include_str!("../assets/fragments/TIPS.json"),
    include_str!("../assets/fragments/TBDPS.json"),
    include_str!("../assets/fragments/Fmoc.json"),
];

/// Parse one fragment's JSON and reject it if [`check_loaded`] fails. Used for the built-in
/// strings and `fragments/*.json`; inline fragments arrive already parsed with the config and
/// are checked in [`load_fragments`].
fn parse_fragment_def(text: &str) -> Result<FragmentDef, String> {
    let def = serde_json::from_str::<FragmentDef>(text).map_err(|e| format!("{e}"))?;
    check_loaded(&def)?;
    Ok(def)
}

/// What a loaded fragment must pass to enter the config: [`FragmentDef::validate`] (its
/// indices fit), and a name that [`Config::save`] can write as `fragments/<name>.json`
/// ([`Fragment::validate_name`]) — so a shared file with `"name": "../x"` is turned away here
/// instead of being written back outside `fragments/` on the next save.
fn check_loaded(def: &FragmentDef) -> Result<(), String> {
    def.validate()?;
    Fragment::validate_name(&def.name)
}

/// Parse the compile-time built-in fragments. No file I/O.
fn builtin_fragments() -> Vec<FragmentDef> {
    BUILTIN_FRAGMENT_STRS.iter().filter_map(|s| parse_fragment_def(s).ok()).collect()
}

/// Load fragments: embedded defaults as base, then merge inline + runtime dir (override by name).
/// This ensures built-in fragments are always available even when a runtime `fragments/` dir exists.
fn load_fragments(inline: Vec<FragmentDef>, dir: &std::path::Path) -> Vec<FragmentDef> {
    let mut frags = builtin_fragments();
    let inline = inline
        .into_iter()
        .filter(|f| match check_loaded(f) {
            Ok(()) => true,
            Err(e) => {
                eprintln!("Warning: skip fragment {:?} in chembuilder_config.json: {e}", f.name);
                false
            }
        })
        .collect();
    merge_fragments(&mut frags, inline);
    merge_fragments(&mut frags, load_fragments_from_dir(dir));
    frags
}

fn merge_fragments(base: &mut Vec<FragmentDef>, additions: Vec<FragmentDef>) {
    for frag in additions {
        match base.iter_mut().find(|f| f.name == frag.name) {
            Some(slot) => *slot = frag,
            None => base.push(frag),
        }
    }
}

/// Scan a directory for `*.json` fragment files, sorted alphabetically.
fn load_fragments_from_dir(dir: &std::path::Path) -> Vec<FragmentDef> {
    if !dir.is_dir() {
        return Vec::new();
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut paths: Vec<_> =
        entries.flatten().filter(|e| e.path().extension().is_some_and(|x| x == "json")).map(|e| e.path()).collect();
    paths.sort();
    let mut out = Vec::with_capacity(paths.len());
    for path in paths {
        match std::fs::read_to_string(&path).map_err(|e| format!("{e}")).and_then(|s| parse_fragment_def(&s)) {
            Ok(frag) => out.push(frag),
            Err(e) => eprintln!("Warning: skip {:?}: {e}", path),
        }
    }
    out
}

// ─── Embedded default shortcuts (no fragments section) ────────────────────────

const DEFAULT_SHORTCUTS: &str = include_str!("../assets/default_config.json");

// ─── Helper ───────────────────────────────────────────────────────────────────

#[allow(dead_code)]
pub fn ring_fragment_def(n: usize) -> FragmentDef {
    let positions = ring_positions(n);
    let atoms = positions.iter().map(|&p| FragAtomDef { element: "C".into(), pos: p, charge: 0 }).collect();
    let bonds = (0..n).map(|k| FragBondDef { begin: k, end: (k + 1) % n, order: BondOrder::Single }).collect();
    FragmentDef { name: format!("ring{n}"), atoms, bonds, attach_idx: 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> Config {
        // Never `Config::load` — that reads the developer's own config and `fragments/`.
        Config::embedded()
    }

    /// Every label in a built-in fragment is written the way the label box writes a typed one
    /// ([`subscript_counts`](crate::molecule::depict::subscript_counts): `OC_{12}H_{25}`, not
    /// `OC12H25`), so once the fragment is put into a drawing its counts are drawn as
    /// subscripts, as a typed label's are.
    #[test]
    fn built_in_fragment_labels_have_subscript_counts() {
        use crate::molecule::depict::subscript_counts;
        let mut plain = Vec::new();
        for text in BUILTIN_FRAGMENT_STRS {
            let def: FragmentDef = serde_json::from_str(text).unwrap();
            for atom in &def.atoms {
                if subscript_counts(&atom.element) != atom.element {
                    plain.push(format!("{}: {}", def.name, atom.element));
                }
            }
        }
        assert!(plain.is_empty(), "labels with counts on the baseline: {plain:?}");
    }

    fn ring_action(ring: usize) -> Option<ResolvedAtomAction> {
        cfg().atom_action_to_fragment(&AtomAction::Ring { ring })
    }

    /// The shipped shortcuts as a config saved before `A` on a bond existed holds them.
    fn saved_without_bond_a() -> serde_json::Value {
        let mut saved: serde_json::Value = serde_json::from_str(DEFAULT_SHORTCUTS).unwrap();
        let bonds = saved["bond_shortcuts"].as_array_mut().unwrap();
        let before = bonds.len();
        bonds.retain(|b| b["key"] != "A");
        assert_eq!(bonds.len(), before - 1, "the defaults bind `A` on a bond");
        saved
    }

    fn bond_actions(cfg: &Config, key: &str) -> Vec<String> {
        cfg.bond_shortcuts.iter().filter(|s| s.key == key).map(|s| format!("{:?}", s.action)).collect()
    }

    /// A saved config replaces the defaults whole, so a binding added to them after it was saved
    /// would never reach whoever saved it. `A` on a bond is `a` for them too.
    #[test]
    fn a_config_saved_before_shift_a_gets_it() {
        let saved = Config::from_saved(&saved_without_bond_a().to_string()).unwrap();
        assert_eq!(bond_actions(&saved, "A").len(), 1);
        assert_eq!(bond_actions(&saved, "A"), bond_actions(&saved, "a"));
    }

    /// `A` already bound to something else on a bond is a choice, and it stands.
    #[test]
    fn a_custom_shift_a_on_a_bond_stays() {
        let mut saved = saved_without_bond_a();
        saved["bond_shortcuts"].as_array_mut().unwrap().push(serde_json::json!({ "key": "A", "ring": 5 }));
        let saved = Config::from_saved(&saved.to_string()).unwrap();
        assert_eq!(bond_actions(&saved, "A"), vec![format!("{:?}", BondAction::Ring { ring: 5 })]);
    }

    /// With `a` on a bond rebound or removed the config is not the old default, and what `A`
    /// should do there is not ours to guess.
    #[test]
    fn a_customised_a_on_a_bond_gets_no_shift_a() {
        let mut rebound = saved_without_bond_a();
        for b in rebound["bond_shortcuts"].as_array_mut().unwrap() {
            if b["key"] == "a" {
                *b = serde_json::json!({ "key": "a", "ring": 5 });
            }
        }
        let rebound = Config::from_saved(&rebound.to_string()).unwrap();
        assert!(bond_actions(&rebound, "A").is_empty());

        let mut removed = saved_without_bond_a();
        removed["bond_shortcuts"].as_array_mut().unwrap().retain(|b| b["key"] != "a");
        let removed = Config::from_saved(&removed.to_string()).unwrap();
        assert!(bond_actions(&removed, "A").is_empty());
    }

    /// A chord on `A` is a different binding, and leaves plain `A` as free as it was.
    #[test]
    fn a_chord_on_shift_a_does_not_count_as_shift_a() {
        let mut saved = saved_without_bond_a();
        saved["bond_shortcuts"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({ "key": "A", "ctrl": true, "ring": 5 }));
        let saved = Config::from_saved(&saved.to_string()).unwrap();
        let plain = saved.bond_shortcuts.iter().filter(|s| s.key == "A" && !s.ctrl && !s.alt).count();
        assert_eq!(plain, 1);
    }

    /// The shipped shortcuts as a config saved while `3` on an atom added three carbons holds
    /// them, with `3` on atoms bound to `action` instead of the old chain if one is given.
    fn saved_with_old_3_on_atoms(action: Option<serde_json::Value>) -> serde_json::Value {
        let mut saved: serde_json::Value = serde_json::from_str(DEFAULT_SHORTCUTS).unwrap();
        let atoms = saved["atom_shortcuts"].as_array_mut().unwrap();
        let three = atoms.iter_mut().find(|s| s["key"] == "3").expect("the defaults bind `3` on an atom");
        *three = action.unwrap_or_else(|| serde_json::json!({ "key": "3", "chain": 3 }));
        saved
    }

    fn atom_actions(cfg: &Config, key: &str) -> Vec<String> {
        cfg.atom_shortcuts
            .iter()
            .filter(|s| s.key == key && !s.ctrl && !s.alt)
            .map(|s| format!("{:?}", s.action))
            .collect()
    }

    /// `3` on an atom ships as the benzene `a` draws, and on a bond still as a triple bond.
    #[test]
    fn the_shipped_3_on_an_atom_is_a() {
        let cfg = cfg();
        assert_eq!(atom_actions(&cfg, "3"), atom_actions(&cfg, "a"));
        assert_eq!(bond_actions(&cfg, "3"), vec![format!("{:?}", BondAction::Order { order: BondOrder::Triple })]);
    }

    /// A config saved while `3` on an atom was a chain of three gets the benzene, like the
    /// defaults, and nothing else in it changes.
    #[test]
    fn a_config_saved_with_the_old_3_gets_benzene() {
        let old = saved_with_old_3_on_atoms(None);
        let saved = Config::from_saved(&old.to_string()).unwrap();
        assert_eq!(atom_actions(&saved, "3"), atom_actions(&saved, "a"));
        assert_eq!(atom_actions(&saved, "3"), atom_actions(&cfg(), "3"));

        let shipped = cfg();
        let all = |c: &Config| {
            let atoms = c.atom_shortcuts.iter().map(|s| format!("{} {} {} {:?}", s.key, s.ctrl, s.alt, s.action));
            let bonds = c.bond_shortcuts.iter().map(|s| format!("{} {} {} {:?}", s.key, s.ctrl, s.alt, s.action));
            atoms.chain(bonds).collect::<Vec<_>>()
        };
        assert_eq!(all(&saved), all(&shipped), "the rest is the defaults as they were");
    }

    /// Any other binding of `3` on an atom is the user's own, and stays as it is; so does a
    /// chain of three on a chord of `3`, or on another key.
    #[test]
    fn a_custom_3_on_an_atom_stays() {
        for custom in [
            serde_json::json!({ "key": "3", "ring": 5 }),
            serde_json::json!({ "key": "3", "chain": 2 }),
            serde_json::json!({ "key": "3", "fragment": "OMe" }),
            serde_json::json!({ "key": "3", "ctrl": true, "chain": 3 }),
        ] {
            let saved = saved_with_old_3_on_atoms(Some(custom.clone()));
            let ours: Config = serde_json::from_value(saved.clone()).unwrap();
            let saved = Config::from_saved(&saved.to_string()).unwrap();
            let three = |c: &Config| {
                c.atom_shortcuts
                    .iter()
                    .filter(|s| s.key == "3")
                    .map(|s| format!("{} {} {:?}", s.ctrl, s.alt, s.action))
                    .collect::<Vec<_>>()
            };
            assert_eq!(three(&saved), three(&ours), "{custom}");
        }

        let mut elsewhere = saved_with_old_3_on_atoms(Some(serde_json::json!({ "key": "3", "ring": 5 })));
        elsewhere["atom_shortcuts"].as_array_mut().unwrap().push(serde_json::json!({ "key": "t", "chain": 3 }));
        let saved = Config::from_saved(&elsewhere.to_string()).unwrap();
        assert_eq!(atom_actions(&saved, "t"), vec![format!("{:?}", AtomAction::Chain { chain: 3 })]);
    }

    /// The editor draws in ChemDraw's proportions — what a ChemDraw document holds: 10 pt
    /// labels and 0.6 pt lines on a 14.4 pt bond — so a structure looks the same in both, and
    /// the shipped config draws in the same style as the code's default.
    #[test]
    fn the_default_style_is_chemdraws_proportions() {
        let s = StyleConfig::default();
        let bond_px = crate::widget::DEFAULT_BOND_LENGTH * crate::widget::SCALE_FACTOR;
        let in_bonds = |v: f32| v / bond_px;
        assert!((in_bonds(s.label_size) - 10.0 / 14.4).abs() < 1e-6, "{}", s.label_size);
        assert!((in_bonds(s.bond_width) - 0.6 / 14.4).abs() < 1e-6, "{}", s.bond_width);
        assert!((in_bonds(s.bold_width) - 2.0 / 14.4).abs() < 1e-6);
        assert!((in_bonds(s.double_bond_offset) - 2.6 / 14.4).abs() < 1e-6);
        let json = |s: &StyleConfig| serde_json::to_value(s).unwrap();
        assert_eq!(json(&cfg().style), json(&s), "the shipped config");
        assert_eq!(json(&StyleConfig::chemdraw()), json(&s));
    }

    /// `ring` comes from the user-editable `chembuilder_config.json`; an out-of-range size
    /// must resolve to no action rather than reach `Fragment::ring`'s `assert!(n >= 3)`.
    #[test]
    fn ring_shortcut_outside_valid_sizes_resolves_to_none() {
        for ring in [0, 1, 2, 13, 1000] {
            assert!(ring_action(ring).is_none(), "ring {ring}");
        }
    }

    /// The `{"ring": N}` shortcut and the `"ringN"` fragment name accept the same sizes.
    #[test]
    fn ring_shortcut_and_ring_name_accept_the_same_sizes() {
        for n in 0..=20 {
            let by_action = match ring_action(n) {
                Some(ResolvedAtomAction::InsertFragment(f)) => Some(f.atoms.len()),
                Some(_) => panic!("ring {n} must insert a fragment"),
                None => None,
            };
            let by_name = cfg().resolve_fragment(&format!("ring{n}")).map(|f| f.atoms.len());
            assert_eq!(by_action, by_name, "ring {n}");
        }
    }

    /// A C–O fragment named `name` whose attach index and bond endpoints are the caller's.
    fn two_atom_def(name: &str, attach_idx: usize, begin: usize, end: usize) -> FragmentDef {
        let atom = |element: &str, x: f32| FragAtomDef { element: element.into(), pos: [x, 0.0], charge: 0 };
        FragmentDef {
            name: name.into(),
            atoms: vec![atom("C", 0.0), atom("O", 1.5)],
            bonds: vec![FragBondDef { begin, end, order: BondOrder::Single }],
            attach_idx,
        }
    }

    /// A fresh `fragments/`-style directory holding `defs`, one `<name>.json` each.
    fn fragment_dir(tag: &str, defs: &[FragmentDef]) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("chembuilder-fragments-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for def in defs {
            let text = serde_json::to_string_pretty(def).unwrap();
            std::fs::write(dir.join(format!("{}.json", def.name)), text).unwrap();
        }
        dir
    }

    /// A hand-edited `fragments/*.json` with an index past its atoms is skipped by the loader.
    #[test]
    fn fragment_dir_loader_skips_out_of_range_indices() {
        let dir = fragment_dir(
            "skip",
            &[
                two_atom_def("BadAttach", 5, 0, 1),
                two_atom_def("BadBond", 0, 0, 99),
                two_atom_def("Good", 0, 0, 1),
                two_atom_def("SelfBond", 0, 1, 1),
            ],
        );
        let names: Vec<String> = load_fragments_from_dir(&dir).into_iter().map(|f| f.name).collect();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(names, ["Good"]);
    }

    /// Whatever the user puts in `fragments/` or inline in `chembuilder_config.json`, every
    /// fragment the config can hand out indexes safely — so `insert_fragment`, `to_molecule`
    /// and the editor's `frag.atoms[frag.attach_idx]` never see an out-of-range index.
    #[test]
    fn invalid_user_fragments_never_reach_insertion() {
        let dir = fragment_dir("insert", &[two_atom_def("BadBond", 0, 0, 99), two_atom_def("OH", 7, 0, 1)]);
        let inline = vec![two_atom_def("InlineBad", 3, 0, 1), two_atom_def("Me", 0, 0, 42)];
        let cfg = Config { fragments: load_fragments(inline, &dir), ..Config::embedded() };
        std::fs::remove_dir_all(&dir).unwrap();

        for name in ["BadBond", "InlineBad"] {
            assert!(cfg.resolve_fragment(name).is_none(), "{name}");
        }
        // A bad override leaves the built-in of the same name in place.
        for name in ["OH", "Me"] {
            assert_eq!(cfg.resolve_fragment(name).unwrap().attach_idx, 0, "{name}");
        }
        for def in &cfg.fragments {
            let action = AtomAction::Fragment { fragment: def.name.clone() };
            let Some(ResolvedAtomAction::InsertFragment(frag)) = cfg.atom_action_to_fragment(&action) else {
                panic!("{} must resolve to a fragment", def.name);
            };
            assert!(frag.atoms.get(frag.attach_idx).is_some(), "{}", def.name);
            assert_eq!(frag.to_molecule().atoms.len(), frag.atoms.len(), "{}", def.name);
            let mut mol = crate::molecule::Molecule::default();
            let anchor = mol.add_atom("C".into(), [0.0, 0.0], 0);
            mol.insert_fragment(&frag, anchor, 0.0, false);
        }
    }

    /// A fragment named `../evil` (e.g. from a shared JSON file) must not make `save` write
    /// `<dir>/evil.json`; the save is refused before anything is written.
    #[test]
    fn save_refuses_a_fragment_name_that_leaves_fragments_dir() {
        let root = fragment_dir("save-escape", &[]);
        let cfg = Config {
            fragments: vec![two_atom_def("Good", 0, 0, 1), two_atom_def("../evil", 0, 0, 1)],
            ..Config::embedded()
        };
        let result = cfg.save_to(&root);
        let written = walk(&root);
        std::fs::remove_dir_all(&root).unwrap();

        assert_eq!(result.unwrap_err().kind(), std::io::ErrorKind::InvalidInput);
        assert!(written.is_empty(), "a refused save wrote {written:?}");
    }

    /// Every file under `dir`, recursively.
    fn walk(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
        let mut out = Vec::new();
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                out.extend(walk(&path));
            } else {
                out.push(path);
            }
        }
        out
    }

    /// With valid names, `save` writes each fragment as `fragments/<name>.json` under `dir`,
    /// and loading that directory back yields the same fragments.
    #[test]
    fn save_writes_each_fragment_into_fragments_dir() {
        let root = fragment_dir("save-ok", &[]);
        let cfg = Config { fragments: vec![two_atom_def("Good", 0, 0, 1)], ..Config::embedded() };
        cfg.save_to(&root).unwrap();
        let names: Vec<String> = load_fragments_from_dir(&root.join("fragments")).into_iter().map(|f| f.name).collect();
        let config_written = root.join("chembuilder_config.json").is_file();
        std::fs::remove_dir_all(&root).unwrap();

        assert!(config_written);
        assert_eq!(names, ["Good"]);
    }

    /// The shortcuts of `cfg`, each as one line of text, for comparing two configs.
    fn shortcut_lines(cfg: &Config) -> Vec<String> {
        let atoms = cfg.atom_shortcuts.iter().map(|s| format!("{} {} {} {:?}", s.key, s.ctrl, s.alt, s.action));
        let bonds = cfg.bond_shortcuts.iter().map(|s| format!("{} {} {} {:?}", s.key, s.ctrl, s.alt, s.action));
        let selection = cfg
            .selection_shortcuts
            .iter()
            .map(|s| format!("{} {} {} {} {:?}", s.key, s.ctrl, s.shift, s.alt, s.action));
        atoms.chain(bonds).chain(selection).collect()
    }

    /// What `save_to` writes into a directory, `load_from` reads back from it: the shortcuts,
    /// the style and the fragments, wherever the program was started. A directory that does not
    /// exist yet is created.
    #[test]
    fn load_from_reads_what_save_to_wrote() {
        let root = fragment_dir("load-from", &[]);
        let dir = root.join("not").join("there");
        let mut cfg = Config { fragments: vec![two_atom_def("Mine", 0, 0, 1)], ..Config::embedded() };
        cfg.atom_shortcuts.retain(|s| s.key != "3");
        cfg.style.bond_width = 7.5;
        assert!(!Config::is_saved_in(&dir));
        cfg.save_to(&dir).unwrap();
        assert!(Config::is_saved_in(&dir));
        let back = Config::load_from(&dir);
        std::fs::remove_dir_all(&root).unwrap();

        assert_eq!(shortcut_lines(&back), shortcut_lines(&cfg));
        assert_eq!(back.style.bond_width, 7.5);
        assert!(back.resolve_fragment("Mine").is_some());
        assert!(back.resolve_fragment("OMe").is_some(), "the built-in fragments are still there");
    }

    /// A directory without a config, or with one that does not parse, gives the embedded
    /// defaults, as `load` always has; its `fragments/` still count.
    #[test]
    fn load_from_falls_back_to_the_embedded_defaults() {
        let empty = fragment_dir("load-empty", &[]);
        let loaded = Config::load_from(&empty);
        assert!(!Config::is_saved_in(&empty));
        assert_eq!(shortcut_lines(&loaded), shortcut_lines(&cfg()));
        assert_eq!(loaded.fragments.len(), cfg().fragments.len());

        std::fs::write(empty.join(CONFIG_FILE_NAME), "{ not json").unwrap();
        let frags = empty.join(FRAGMENTS_DIR_NAME);
        std::fs::create_dir_all(&frags).unwrap();
        let text = serde_json::to_string_pretty(&two_atom_def("Mine", 0, 0, 1)).unwrap();
        std::fs::write(frags.join("Mine.json"), text).unwrap();
        let broken = Config::load_from(&empty);
        std::fs::remove_dir_all(&empty).unwrap();
        assert_eq!(shortcut_lines(&broken), shortcut_lines(&cfg()));
        assert!(broken.resolve_fragment("Mine").is_some());
    }

    /// A fragment whose name `save` would refuse is skipped on load, from `fragments/*.json`
    /// and inline alike, so it never enters the config.
    #[test]
    fn loader_skips_fragments_whose_name_is_not_a_file_name() {
        let dir = fragment_dir("bad-name", &[two_atom_def("Good", 0, 0, 1)]);
        let text = serde_json::to_string_pretty(&two_atom_def("../evil", 0, 0, 1)).unwrap();
        std::fs::write(dir.join("shared.json"), text).unwrap();
        let inline = vec![two_atom_def("a/b", 0, 0, 1), two_atom_def("NUL", 0, 0, 1)];
        let frags = load_fragments(inline, &dir);
        std::fs::remove_dir_all(&dir).unwrap();

        let names: Vec<&str> = frags.iter().map(|f| f.name.as_str()).collect();
        assert!(names.contains(&"Good"));
        for bad in ["../evil", "a/b", "NUL"] {
            assert!(!names.contains(&bad), "{bad} must be skipped");
        }
    }

    /// The shipped config with `entry` added to its list `list`, read as a saved config.
    fn saved_with(list: &str, entry: serde_json::Value) -> Config {
        let mut saved: serde_json::Value = serde_json::from_str(DEFAULT_SHORTCUTS).unwrap();
        match saved.get_mut(list).and_then(|l| l.as_array_mut()) {
            Some(entries) => entries.push(entry),
            None => saved[list] = serde_json::json!([entry]),
        }
        Config::from_saved(&saved.to_string()).unwrap()
    }

    /// A selection shortcut whose action a newer version added is left out; the rest of the
    /// config reads as it is.
    #[test]
    fn a_selection_action_this_version_does_not_know_is_skipped() {
        let saved = saved_with("selection_shortcuts", serde_json::json!({ "key": "f", "action": "Flip" }));
        assert_eq!(shortcut_lines(&saved), shortcut_lines(&cfg()));
        let known = saved_with("selection_shortcuts", serde_json::json!({ "key": "f", "action": "RotateCW" }));
        assert_eq!(known.selection_shortcuts.len(), cfg().selection_shortcuts.len() + 1);
    }

    /// An atom shortcut whose action a newer version added (no action this version knows fits
    /// its fields) is left out.
    #[test]
    fn an_atom_action_this_version_does_not_know_is_skipped() {
        let saved = saved_with("atom_shortcuts", serde_json::json!({ "key": "F9", "polymer": 3 }));
        assert_eq!(shortcut_lines(&saved), shortcut_lines(&cfg()));
        let known = saved_with("atom_shortcuts", serde_json::json!({ "key": "F9", "ring": 5 }));
        assert_eq!(atom_actions(&known, "F9"), vec![format!("{:?}", AtomAction::Ring { ring: 5 })]);
    }

    /// A bond shortcut with an action, a stereo or an order a newer version added is left out.
    #[test]
    fn a_bond_action_this_version_does_not_know_is_skipped() {
        for entry in [
            serde_json::json!({ "key": "F9", "polymer": 3 }),
            serde_json::json!({ "key": "F9", "stereo": "Squiggle" }),
            serde_json::json!({ "key": "F9", "order": "Quintuple" }),
        ] {
            let saved = saved_with("bond_shortcuts", entry.clone());
            assert_eq!(shortcut_lines(&saved), shortcut_lines(&cfg()), "{entry}");
        }
        let known = saved_with("bond_shortcuts", serde_json::json!({ "key": "F9", "stereo": "Wavy" }));
        assert_eq!(bond_actions(&known, "F9"), vec![format!("{:?}", BondAction::Stereo { stereo: BondStereo::Wavy })]);
    }

    /// An inline fragment with a bond order a newer version added is left out, and the
    /// built-in fragments and the shortcuts are all there.
    #[test]
    fn an_inline_fragment_with_an_order_this_version_does_not_know_is_skipped() {
        let mut fragment = serde_json::to_value(two_atom_def("Mine", 0, 0, 1)).unwrap();
        fragment["bonds"][0]["order"] = serde_json::json!("Quintuple");
        let saved = saved_with("fragments", fragment);
        assert!(saved.fragments.is_empty());
        assert_eq!(shortcut_lines(&saved), shortcut_lines(&cfg()));
        let known = saved_with("fragments", serde_json::to_value(two_atom_def("Mine", 0, 0, 1)).unwrap());
        assert_eq!(known.fragments.len(), 1);
    }

    /// Every compiled-in fragment survives the same parse-and-validate step as a user file.
    #[test]
    fn every_builtin_fragment_is_valid() {
        for text in BUILTIN_FRAGMENT_STRS {
            let def: FragmentDef = serde_json::from_str(text).unwrap();
            def.validate().unwrap_or_else(|e| panic!("{}: {e}", def.name));
        }
        assert_eq!(builtin_fragments().len(), BUILTIN_FRAGMENT_STRS.len());
    }

    /// The element symbols the writers treat as group labels are exactly the built-in fragments
    /// named by an element symbol that are not that element on its own ("Ac" is acetyl; "Br" is
    /// bromine).
    #[test]
    fn group_labels_are_the_fragments_named_like_an_element() {
        use crate::molecule::elements::{GROUP_LABELS, atomic_number};
        let mut groups: Vec<String> = builtin_fragments()
            .iter()
            .filter(|def| atomic_number(&def.name).is_some())
            .filter(|def| {
                let frag = def.to_fragment();
                !(frag.atoms.len() == 1 && frag.atoms[0].element == def.name)
            })
            .map(|def| def.name.clone())
            .collect();
        groups.sort();
        assert_eq!(groups, GROUP_LABELS);
    }
}
