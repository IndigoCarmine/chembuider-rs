//! Common reagents and solvents by name: what a written `DMF`, `Et3N` or `酢酸エチル` is.
//!
//! Only what cannot be read as a formula, or would be read as a wrong one, has to be here: an
//! abbreviation with a drawn fragment (`DMF`, `THF`) spells the *substituent* in a label, a hydrogen
//! short of the substance, and `NFSI` or `DBN` read as elements. The rest of what is written over an
//! arrow goes through `written_formula.rs`, which has the groups and ligands.
//! `reagents_sweep.txt` has the masses of many more names than are here, to check the two against.

use std::collections::HashMap;
use std::sync::OnceLock;

use super::formula::MolecularFormula;

/// How a substance is sold or used, where that decides what is written of it means.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Reagent,
    /// A volume is of itself, and a molarity written beside it is of the reaction in it.
    Solvent,
    /// Bought as a solution or a dispersion: a percentage beside it is its content.
    Diluted,
}

/// A substance the table knows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Known {
    /// The first of its names: the same whichever of them is written.
    pub name: &'static str,
    /// `None` for a material of no one formula (`Pd/C`, brine).
    pub formula: Option<MolecularFormula>,
    pub kind: Kind,
}

/// `kind formula names`: `s` a solvent, `d` a diluted reagent, `r` any other; `-` for no formula; the
/// names separated by `|`. Of a name all in small letters the case does not matter.
const TABLE: &str = "\
s H2O H2O|water|水
s D2O D2O|deuterium oxide|重水
s CH4O MeOH|methanol|CH3OH|メタノール|甲醇
s C2H6O EtOH|ethanol|C2H5OH|エタノール|乙醇
s C3H8O iPrOH|i-PrOH|IPA|isopropanol|2-propanol|propan-2-ol|isopropyl alcohol|イソプロパノール|2-プロパノール
s C3H8O nPrOH|n-PrOH|1-propanol|propan-1-ol|n-propanol
s C4H10O nBuOH|n-BuOH|1-butanol|butan-1-ol|n-butanol
s C4H10O tBuOH|t-BuOH|tert-butanol|t-butanol|tert-butyl alcohol
s C4H10O Et2O|diethyl ether|ether|ジエチルエーテル|エーテル
s C4H8O THF|tetrahydrofuran|thf|テトラヒドロフラン
s C5H10O 2-MeTHF|MeTHF|2-methyltetrahydrofuran|2-methylTHF
s C4H8O2 1,4-dioxane|dioxane|p-dioxane|ジオキサン|1,4-ジオキサン
s C4H8O2 EtOAc|AcOEt|ethyl acetate|酢酸エチル|乙酸乙酯
s C3H6O acetone|アセトン|丙酮
s C4H8O 2-butanone|butanone|MEK|methyl ethyl ketone
s C2H3N MeCN|CH3CN|ACN|acetonitrile|アセトニトリル|乙腈
s C3H7NO DMF|dmf|N,N-dimethylformamide|dimethylformamide|N,N-ジメチルホルムアミド|ジメチルホルムアミド
s C4H9NO DMA|DMAc|DMAC|N,N-dimethylacetamide|dimethylacetamide
s C2H6OS DMSO|dmso|dimethyl sulfoxide|dimethylsulfoxide|dimethyl sulphoxide|ジメチルスルホキシド
s C5H9NO NMP|N-methylpyrrolidone|N-methyl-2-pyrrolidone|N-methylpyrrolidinone|N-methyl-2-pyrrolidinone
s CH2Cl2 CH2Cl2|DCM|dichloromethane|methylene chloride|ジクロロメタン|塩化メチレン
s CHCl3 CHCl3|chloroform|クロロホルム
s CCl4 CCl4|carbon tetrachloride|四塩化炭素
s C2H4Cl2 DCE|1,2-DCE|1,2-dichloroethane|ClCH2CH2Cl|1,2-ジクロロエタン
s C7H8 toluene|PhMe|Tol|tol|トルエン|甲苯
s C8H10 xylene|xylenes|o-xylene|m-xylene|p-xylene|キシレン
s C9H12 mesitylene|1,3,5-trimethylbenzene
s C6H6 benzene|PhH|ベンゼン
s C6H5Cl PhCl|chlorobenzene|クロロベンゼン
s C6H4Cl2 o-DCB|ODCB|1,2-DCB|o-dichlorobenzene|1,2-dichlorobenzene
s C6H14 hexane|hexanes|n-hexane|ヘキサン|n-ヘキサン
s C5H12 pentane|n-pentane|ペンタン
s C7H16 heptane|n-heptane|ヘプタン
s C6H12 cyclohexane|シクロヘキサン
s C4H10O2 DME|dme|1,2-dimethoxyethane|dimethoxyethane|glyme
s C6H14O3 diglyme
s C5H12O MTBE|TBME|methyl tert-butyl ether|tert-butyl methyl ether
s C6H12O CPME|cyclopentyl methyl ether
s C2H6O2 ethylene glycol|エチレングリコール
s C3H8O3 glycerol|グリセリン
s CH3NO2 MeNO2|nitromethane|ニトロメタン
s C3H2F6O HFIP|hexafluoroisopropanol
s C2H3F3O TFE|2,2,2-trifluoroethanol|trifluoroethanol
s CH3NO formamide
s CS2 CS2|carbon disulfide
s C6H18N3OP HMPA
s C4H8O2S sulfolane
s C5H5N pyridine|py|Py|pyr|ピリジン|吡啶
r C2H4O2 AcOH|HOAc|acetic acid|glacial acetic acid|CH3COOH|CH3CO2H|酢酸|乙酸
r C2HF3O2 TFA|trifluoroacetic acid|CF3COOH|CF3CO2H|トリフルオロ酢酸
r CH2O2 HCO2H|HCOOH|formic acid|ギ酸|甲酸
d HCl HCl|hydrochloric acid|hydrogen chloride|塩酸|塩化水素|盐酸
d HBr HBr|hydrobromic acid|hydrogen bromide
d HI HI|hydroiodic acid|hydriodic acid|hydrogen iodide|ヨウ化水素酸|ヨウ化水素
d HBF4 HBF4|fluoroboric acid|tetrafluoroboric acid|テトラフルオロホウ酸
d HF HF|hydrofluoric acid|hydrogen fluoride
d H2SO4 H2SO4|sulfuric acid|sulphuric acid|硫酸|濃硫酸
d HNO3 HNO3|nitric acid|硝酸
d H3PO4 H3PO4|phosphoric acid|リン酸
d HClO4 HClO4|perchloric acid
r C7H8O3S TsOH|p-TsOH|pTsOH|PTSA|p-toluenesulfonic acid|p-toluenesulphonic acid|tosic acid
r C10H16O4S CSA|camphorsulfonic acid|10-camphorsulfonic acid
r CH4O3S MsOH|MeSO3H|methanesulfonic acid
r CHF3O3S TfOH|CF3SO3H|triflic acid|trifluoromethanesulfonic acid
r C12H13NO3S PPTS|pyridinium p-toluenesulfonate
r C5H10O2 PivOH|pivalic acid
r C6H8O7 citric acid|クエン酸
r C2H2O4 oxalic acid|(COOH)2|(CO2H)2
r H4ClN NH4Cl|ammonium chloride|塩化アンモニウム
d H3N NH3|ammonia|アンモニア
d H5NO NH4OH|ammonium hydroxide|アンモニア水
r H4N2 N2H4|hydrazine|ヒドラジン
d H3NO NH2OH|hydroxylamine
r C6H15N Et3N|NEt3|TEA|triethylamine|トリエチルアミン|三乙胺
r C6H18F3N Et3N·3HF|NEt3·3HF|Et3N(HF)3|NEt3(HF)3|triethylamine trihydrofluoride
r C5H13NO2 DMF-DMA|DMF·DMA|DMFDMA|N,N-dimethylformamide dimethyl acetal
r C8H19N DIPEA|DIEA|iPr2NEt|i-Pr2NEt|iPr2EtN|EtNiPr2|Hünig's base|Hunig's base|diisopropylethylamine|N,N-diisopropylethylamine
r C6H15N iPr2NH|i-Pr2NH|HNiPr2|HN(iPr)2|diisopropylamine
r C4H11N Et2NH|diethylamine
r C9H16N2 DBU
r C7H12N2 DBN
r C6H12N2 DABCO
r C7H10N2 DMAP|4-DMAP|4-dimethylaminopyridine|4-(dimethylamino)pyridine
r C7H9N 2,6-lutidine|lutidine|2,6-dimethylpyridine|2,6-ルチジン
r C8H11N 2,4,6-collidine|collidine
r C3H4N2 imidazole|イミダゾール
r C4H6N2 NMI|N-methylimidazole|1-methylimidazole
r C5H11NO NMM|N-methylmorpholine|4-methylmorpholine
r C4H9NO morpholine|モルホリン
r C5H11N piperidine|ピペリジン
r C4H9N pyrrolidine|ピロリジン
r C6H16N2 TMEDA|tmeda|N,N,N',N'-tetramethylethylenediamine
r C7H13N quinuclidine
r C6H14LiN LDA|lithium diisopropylamide|LiNiPr2|LiN(iPr)2
r C6H18LiNSi2 LiHMDS|LHMDS|LiN(TMS)2|lithium bis(trimethylsilyl)amide
r C6H18NNaSi2 NaHMDS|NaN(TMS)2|sodium bis(trimethylsilyl)amide
r C6H18KNSi2 KHMDS|KN(TMS)2|potassium bis(trimethylsilyl)amide
r C6H19NSi2 HMDS|hexamethyldisilazane
r C4H9Li nBuLi|n-BuLi|BuLi|n-butyllithium|butyllithium|n-ブチルリチウム
r C4H9Li sBuLi|s-BuLi|sec-BuLi|sec-butyllithium
r C4H9Li tBuLi|t-BuLi|tert-BuLi|tert-butyllithium
r C4H9KO KOtBu|KOt-Bu|KO-t-Bu|tBuOK|t-BuOK|KTB|potassium tert-butoxide|カリウムtert-ブトキシド
r C4H9NaO NaOtBu|NaOt-Bu|NaO-t-Bu|tBuONa|t-BuONa|sodium tert-butoxide
r C4H9LiO LiOtBu|LiOt-Bu|LiO-t-Bu|tBuOLi|t-BuOLi|lithium tert-butoxide
r CH3NaO NaOMe|MeONa|sodium methoxide|ナトリウムメトキシド
r C2H5NaO NaOEt|EtONa|sodium ethoxide|ナトリウムエトキシド
r C2H3KO2 KOAc|AcOK|potassium acetate|酢酸カリウム
r C2H3NaO2 NaOAc|AcONa|sodium acetate|酢酸ナトリウム
r C2H7NO2 NH4OAc|AcONH4|ammonium acetate|酢酸アンモニウム
r K2CO3 K2CO3|potassium carbonate|炭酸カリウム|碳酸钾
r Na2CO3 Na2CO3|sodium carbonate|炭酸ナトリウム|碳酸钠
r Cs2CO3 Cs2CO3|cesium carbonate|caesium carbonate|炭酸セシウム|碳酸铯
r NaHCO3 NaHCO3|sodium bicarbonate|sodium hydrogen carbonate|sodium hydrogencarbonate|炭酸水素ナトリウム|重曹
r KHCO3 KHCO3|potassium bicarbonate
r K3PO4 K3PO4|potassium phosphate|リン酸カリウム
d NaOH NaOH|sodium hydroxide|水酸化ナトリウム|氢氧化钠
d KOH KOH|potassium hydroxide|水酸化カリウム|氢氧化钾
r LiOH LiOH|lithium hydroxide|水酸化リチウム
d NaH NaH|sodium hydride|水素化ナトリウム
d KH KH|potassium hydride
r CsF CsF|cesium fluoride|caesium fluoride
r KF KF|potassium fluoride
r C16H36FN TBAF|Bu4NF|nBu4NF|tetrabutylammonium fluoride
r C16H36ClN TBAC|Bu4NCl|nBu4NCl
r C16H36BrN TBAB|TBABr|Bu4NBr|nBu4NBr|tetrabutylammonium bromide
r C16H36IN TBAI|Bu4NI|nBu4NI|tetrabutylammonium iodide
r Na2SO4 Na2SO4|sodium sulfate|硫酸ナトリウム
r MgSO4 MgSO4|magnesium sulfate|硫酸マグネシウム
r NaCl NaCl|sodium chloride|塩化ナトリウム
r NaI NaI|sodium iodide|ヨウ化ナトリウム
r KI KI|potassium iodide|ヨウ化カリウム
r LiCl LiCl|lithium chloride|塩化リチウム
r CKN KCN|potassium cyanide
r CNNa NaCN|sodium cyanide
r CKNS KSCN|potassium thiocyanate
r CHN HCN|hydrogen cyanide
r N3Na NaN3|sodium azide|アジ化ナトリウム
r NNaO2 NaNO2|sodium nitrite|亜硝酸ナトリウム
r Na2O3S2 Na2S2O3|sodium thiosulfate|チオ硫酸ナトリウム
r Na2O3S Na2SO3|sodium sulfite
r HNaO3S NaHSO3|sodium bisulfite
r CuI CuI|copper iodide|copper(I) iodide|cuprous iodide|ヨウ化銅
r FeCl3 FeCl3|iron(III) chloride|ferric chloride|塩化鉄(III)
r AlCl3 AlCl3|aluminum chloride|aluminium chloride|塩化アルミニウム
r ZnCl2 ZnCl2|zinc chloride|塩化亜鉛
r C4H10BF3O BF3·OEt2|BF3·Et2O|BF3-OEt2|BF3-Et2O|BF3OEt2|BF3.OEt2|BF3.Et2O|boron trifluoride etherate
r BBr3 BBr3|boron tribromide
r TiCl4 TiCl4|titanium tetrachloride
r BH4Na NaBH4|sodium borohydride|水素化ホウ素ナトリウム|硼氢化钠
r BH4Li LiBH4|lithium borohydride
r CH3BNNa NaBH3CN|NaCNBH3|sodium cyanoborohydride
r C6H10BNaO6 NaBH(OAc)3|STAB|sodium triacetoxyborohydride
r AlH4Li LiAlH4|LAH|lithium aluminum hydride|lithium aluminium hydride|水素化アルミニウムリチウム
r C8H19Al DIBAL|DIBAL-H|DIBALH|DIBAl-H|iBu2AlH|i-Bu2AlH|diisobutylaluminum hydride|diisobutylaluminium hydride
r C4H11BO BH3·THF|BH3-THF|BH3.THF|borane tetrahydrofuran complex
r C2H9BS BH3·SMe2|BH3·DMS|BH3-SMe2|BH3.SMe2|BH3·Me2S|BMS
r C8H15B 9-BBN
r C6H16AlNaO4 Red-Al
r C6H16Si Et3SiH|triethylsilane
r C12H28Sn Bu3SnH|nBu3SnH|TBTH|tributyltin hydride
r I2Sm SmI2|samarium iodide
r H2 H2|hydrogen|水素|氢气
r O2 O2|oxygen|酸素
r O3 O3|ozone|オゾン
r CO CO|carbon monoxide|一酸化炭素
r CO2 CO2|carbon dioxide|二酸化炭素
r NO NO|nitric oxide
r NO2 NO2|nitrogen dioxide
r C2H4 ethylene|エチレン
r S8 S8
r S S|sulfur|sulphur|硫黄
r I2 I2|iodine|ヨウ素
r Br2 Br2|bromine|臭素
r Cl2 Cl2|chlorine|塩素
r Mg Mg|magnesium|マグネシウム
r Zn Zn|zinc|亜鉛
r Fe Fe|iron|鉄
d H2O2 H2O2|hydrogen peroxide|過酸化水素|過酸化水素水
d C4H10O2 TBHP|tBuOOH|t-BuOOH|tert-butyl hydroperoxide
r C14H10O4 BPO|benzoyl peroxide|dibenzoyl peroxide
d ClNaO NaOCl|sodium hypochlorite|bleach
d C7H5ClO3 mCPBA|m-CPBA|MCPBA|3-chloroperbenzoic acid
r C13H13IO8 Dess-Martin periodinane|dess-martin periodinane
r C7H5IO4 IBX|2-iodoxybenzoic acid
r C5H6ClCrNO3 PCC|pyridinium chlorochromate
r C10H12Cr2N2O7 PDC|pyridinium dichromate
r C5H11NO2 NMO|N-methylmorpholine N-oxide
r C12H28NO4Ru TPAP
r C8Cl2N2O2 DDQ
r C9H18NO TEMPO
r C8H12N4 AIBN|azobisisobutyronitrile
r C4H4BrNO2 NBS|N-bromosuccinimide
r C4H4ClNO2 NCS|N-chlorosuccinimide
r C4H4INO2 NIS|N-iodosuccinimide
r C4H5NO3 NHS|HOSu|N-hydroxysuccinimide
r C12H10FNO4S2 NFSI|N-fluorobenzenesulfonimide
r C7H14B2ClF9N2 Selectfluor|selectfluor
r C10H11IO4 PIDA|BAIB|PhI(OAc)2|DIB|(diacetoxyiodo)benzene
r C10H5F6IO4 PIFA|PhI(OCOCF3)2|PhI(TFA)2
r H8CeN8O18 CAN|(NH4)2Ce(NO3)6|ceric ammonium nitrate
r KMnO4 KMnO4|potassium permanganate|過マンガン酸カリウム
r MnO2 MnO2|manganese dioxide|二酸化マンガン
r OsO4 OsO4|osmium tetroxide|四酸化オスミウム
r INaO4 NaIO4|sodium periodate
r C13H22N2 DCC|dicyclohexylcarbodiimide|N,N'-dicyclohexylcarbodiimide
r C7H14N2 DIC|diisopropylcarbodiimide|N,N'-diisopropylcarbodiimide
r C8H17N3 EDC|EDCI|WSC
r C8H18ClN3 EDC·HCl|EDCI·HCl|EDC.HCl|EDC-HCl|EDCl·HCl|WSC·HCl|WSCI·HCl|EDC HCl|EDCI HCl|EDC hydrochloride
r C7H6N4O CDI|1,1'-carbonyldiimidazole|carbonyldiimidazole
r C6H5N3O HOBt|HOBT|1-hydroxybenzotriazole
r C5H4N4O HOAt|HOAT
r C10H15F6N6OP HATU
r C11H16F6N5OP HBTU
r C11H16BF4N5O TBTU
r C18H28F6N6OP2 PyBOP
r C9H21O6P3 T3P
r C6H10N2O4 DEAD|diethyl azodicarboxylate
r C8H14N2O4 DIAD|diisopropyl azodicarboxylate
r C12H10N3O3P DPPA|diphenylphosphoryl azide
r Cl2OS SOCl2|thionyl chloride|塩化チオニル
r C2Cl2O2 (COCl)2|oxalyl chloride|塩化オキサリル
r Cl3OP POCl3|phosphorus oxychloride|オキシ塩化リン
r CCl2O COCl2|phosgene
r C3Cl6O3 triphosgene
r CH3I MeI|CH3I|methyl iodide|iodomethane|ヨウ化メチル
r C7H7Br BnBr|benzyl bromide|臭化ベンジル
r C7H7Cl BnCl|benzyl chloride|塩化ベンジル
r C3H5Br allyl bromide|3-bromopropene|臭化アリル
d C2H4O3 AcOOH|CH3CO3H|peracetic acid|peroxyacetic acid|過酢酸
r C4H2O3 maleic anhydride|無水マレイン酸
r C8H4O3 phthalic anhydride|無水フタル酸
r C4H4O3 succinic anhydride|無水コハク酸
r C4F6O3 TFAA|(CF3CO)2O|trifluoroacetic anhydride|無水トリフルオロ酢酸
r C4H6O3 Ac2O|acetic anhydride|無水酢酸|醋酐
r C2H3ClO AcCl|acetyl chloride|塩化アセチル
r C7H5ClO BzCl|benzoyl chloride|塩化ベンゾイル
r CH3ClO2S MsCl|methanesulfonyl chloride|mesyl chloride
r C7H7ClO2S TsCl|p-TsCl|tosyl chloride|p-toluenesulfonyl chloride
r C2F6O5S2 Tf2O|triflic anhydride|無水トリフル酸|trifluoromethanesulfonic anhydride
r C3H9ClSi TMSCl|TMS-Cl|chlorotrimethylsilane|trimethylsilyl chloride
r C6H15ClSi TBSCl|TBS-Cl|TBDMSCl|TBDMS-Cl|tert-butyldimethylsilyl chloride
r C16H19ClSi TBDPSCl|TBDPS-Cl
r C9H21ClSi TIPSCl|TIPS-Cl
r C6H15ClSi TESCl|TES-Cl
r C7H15F3O3SSi TBSOTf|TBDMSOTf
r C4H9F3O3SSi TMSOTf
r C4H9NSi TMSCN|trimethylsilyl cyanide
r C3H9N3Si TMSN3|trimethylsilyl azide
r C10H18O5 Boc2O|(Boc)2O|di-tert-butyl dicarbonate
r C8H7ClO2 CbzCl|Cbz-Cl|benzyl chloroformate
r C15H11ClO2 FmocCl|Fmoc-Cl
r C2H5ClO MOMCl|MOM-Cl|chloromethyl methyl ether
r C8H9ClO PMBCl|PMB-Cl
r C5H8O DHP|3,4-dihydro-2H-pyran|dihydropyran
d CH2O HCHO|formaldehyde|formalin|ホルムアルデヒド
r C12H24B2O4 B2pin2|B2Pin2|B2(pin)2|(Bpin)2|bis(pinacolato)diboron
r C6H13BO2 HBpin|HBPin|pinacolborane
r C18H15P PPh3|Ph3P|triphenylphosphine|トリフェニルホスフィン|三苯基膦
r C18H33P PCy3|Cy3P|tricyclohexylphosphine
r C12H27P PtBu3|P(tBu)3|P(t-Bu)3|tBu3P|t-Bu3P
r C21H21P P(o-tol)3|P(o-Tol)3|P(o-tolyl)3
r C33H49P XPhos|Xphos
r C26H35O2P SPhos|Sphos
r C30H43O2P RuPhos|Ruphos
r C39H32OP2 Xantphos|XantPhos|xantphos
r C44H32P2 BINAP|rac-BINAP|(R)-BINAP|(S)-BINAP|(±)-BINAP
r C34H28FeP2 dppf|DPPF
r C10H8N2 bpy|bipy|2,2'-bipyridine|2,2'-bipyridyl
r C12H8N2 phen|1,10-phenanthroline
r C4H6O4Pd Pd(OAc)2|palladium acetate|palladium(II) acetate|酢酸パラジウム
r C72H60P4Pd Pd(PPh3)4|tetrakis(triphenylphosphine)palladium|tetrakis(triphenylphosphine)palladium(0)
r C51H42O3Pd2 Pd2(dba)3|Pd2dba3
r C34H28O2Pd Pd(dba)2
r C36H30Cl2P2Pd PdCl2(PPh3)2|Pd(PPh3)2Cl2
r C34H28Cl2FeP2Pd Pd(dppf)Cl2|PdCl2(dppf)|PdCl2dppf
r C35H30Cl4FeP2Pd Pd(dppf)Cl2·CH2Cl2|PdCl2(dppf)·CH2Cl2|Pd(dppf)Cl2·DCM|PdCl2(dppf)·DCM
r C16H24Ni Ni(cod)2|Ni(COD)2
r C54H45ClP3Rh RhCl(PPh3)3|Rh(PPh3)3Cl
r C43H72Cl2P2Ru Grubbs I|Grubbs 1|Grubbs 1st
r C46H65Cl2N2PRu Grubbs II|Grubbs 2|Grubbs 2nd
r C31H38Cl2N2ORu Hoveyda-Grubbs II|HG-II|HGII
r - Pd/C|Pd-C|palladium on carbon|パラジウム炭素|パラジウム/炭素
r - Pt/C|Pt-C
r - Rh/C
r - Rh/Al2O3
r - Pd(OH)2/C|Pearlman's catalyst
r - HF·pyridine|HF-pyridine|HF·py|HF-py
r - Raney Ni|Raney nickel|raney nickel|Ra-Ni|ラネーニッケル
r - Lindlar|Lindlar catalyst|Lindlar cat.|Lindlar's catalyst
r - molecular sieves|MS|4 Å MS|4Å MS|4A MS|4 A MS|MS 4Å|MS 4 Å|MS4Å|MS 4A|MS4A|3 Å MS|3Å MS|3A MS|MS 3Å|MS3Å|MS 3A|MS3A|5 Å MS|5Å MS|MS 5Å|MS5A|モレキュラーシーブス
r - DMP
r - Celite|celite|セライト
r - silica gel|silica|シリカゲル
r - Oxone|oxone
r - brine|飽和食塩水|食塩水
r - petroleum ether|石油エーテル
";

struct Table {
    known: Vec<Known>,
    exact: HashMap<&'static str, usize>,
    /// The names in small letters.
    lower: HashMap<&'static str, usize>,
}

fn table() -> &'static Table {
    static KNOWN: OnceLock<Table> = OnceLock::new();
    KNOWN.get_or_init(|| {
        let mut table = Table { known: Vec::new(), exact: HashMap::new(), lower: HashMap::new() };
        for line in TABLE.lines() {
            let mut parts = line.splitn(3, ' ');
            let (Some(kind), Some(formula), Some(names)) = (parts.next(), parts.next(), parts.next()) else { continue };
            let kind = match kind {
                "s" => Kind::Solvent,
                "d" => Kind::Diluted,
                _ => Kind::Reagent,
            };
            let index = table.known.len();
            for name in names.split('|') {
                table.exact.insert(name, index);
                if name.chars().count() > 3 && !name.chars().any(char::is_uppercase) {
                    table.lower.insert(name, index);
                }
            }
            let name = names.split('|').next().unwrap_or(names);
            table.known.push(Known { name, formula: MolecularFormula::parse(formula), kind });
        }
        table
    })
}

/// The substance `name` is written for, if it is one of the table's.
pub fn known(name: &str) -> Option<&'static Known> {
    let table = table();
    let index = table.exact.get(name).or_else(|| table.lower.get(name.to_lowercase().as_str()));
    index.map(|&i| &table.known[i])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    /// Molar masses as suppliers print them, g/mol: the formulas are checked against these.
    const MASSES: &str = include_str!("reagents_masses.txt");

    #[test]
    fn every_formula_has_the_mass_on_the_bottle() {
        let mut seen = HashSet::new();
        let mut wrong = Vec::new();
        for line in MASSES.lines() {
            let (name, mass) = line.rsplit_once(' ').expect(line);
            let mass: f64 = mass.parse().expect(line);
            let known = known(name).unwrap_or_else(|| panic!("{name} is not in the table"));
            let weight = known.formula.as_ref().and_then(MolecularFormula::weight).expect(line);
            if (weight - mass).abs() > 0.06 {
                wrong.push(format!("{name}: {weight} for {mass}"));
            }
            assert!(seen.insert(known.name), "{name} twice");
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
        for k in table().known.iter().filter(|k| k.formula.is_some()) {
            assert!(seen.contains(k.name), "{} has no mass to check it against", k.name);
        }
    }

    #[test]
    fn the_table_reads_as_it_is_written() {
        let mut names = HashSet::new();
        for line in TABLE.lines() {
            let parts: Vec<&str> = line.splitn(3, ' ').collect();
            assert!(matches!(parts[0], "s" | "d" | "r"), "{line}");
            assert!(parts[1] == "-" || MolecularFormula::parse(parts[1]).is_some(), "{line}");
            for name in parts[2].split('|') {
                assert!(names.insert(name), "{name} is written twice");
                assert_eq!(name.trim(), name, "{line}");
            }
        }
    }

    #[test]
    fn names_are_read_as_written_and_long_ones_in_any_case() {
        assert_eq!(known("Potassium Carbonate"), known("K2CO3"));
        assert_eq!(known("ETHANOL"), known("EtOH"));
        assert!(known("etoh").is_none(), "an abbreviation keeps its case");
        assert_eq!(known("COCl2").unwrap().name, "COCl2");
        assert!(known("CoCl2").is_none(), "cobalt chloride is no phosgene");
        // A fragment is a hydrogen short; the solvent is not.
        assert_eq!(known("DMF").unwrap().formula.as_ref().unwrap().plain(), "C3H7NO");
    }
}
