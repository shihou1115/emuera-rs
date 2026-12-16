use crate::var_code::{
    VariableCode,
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(usize)]
pub enum CsvNameTable {
    Abl = 0x00,
    Exp = 0x01,
    Talent = 0x02,
    Palam = 0x03,
    Train = 0x04,
    Mark = 0x05,
    Item = 0x06,
    Base = 0x07,
    Source = 0x08,
    Ex = 0x09,
    Str = 0x0A,
    Equip = 0x0B,
    Tequip = 0x0C,
    Flag = 0x0D,
    Tflag = 0x0E,
    Cflag = 0x0F,
    Tcvar = 0x10,
    Cstr = 0x11,
    Stain = 0x12,
    Cdflag1 = 0x13,
    Cdflag2 = 0x14,
    StrName = 0x15,
    TstrName = 0x16,
    SaveStrName = 0x17,
    Global = 0x18,
    Globals = 0x19,
    Day = 0x1A,
    Time = 0x1B,
    Money = 0x1C,
}

impl CsvNameTable {
    pub fn from_var_code(code: VariableCode) -> Option<Self> {
        match code {
            VariableCode::ABLNAME => Some(Self::Abl),
            VariableCode::EXPNAME => Some(Self::Exp),
            VariableCode::TALENTNAME => Some(Self::Talent),
            VariableCode::PALAMNAME => Some(Self::Palam),
            VariableCode::TRAINNAME => Some(Self::Train),
            VariableCode::MARKNAME => Some(Self::Mark),
            VariableCode::ITEMNAME => Some(Self::Item),
            VariableCode::BASENAME => Some(Self::Base),
            VariableCode::SOURCENAME => Some(Self::Source),
            VariableCode::EXNAME => Some(Self::Ex),
            VariableCode::EQUIPNAME => Some(Self::Equip),
            VariableCode::TEQUIPNAME => Some(Self::Tequip),
            VariableCode::FLAGNAME => Some(Self::Flag),
            VariableCode::TFLAGNAME => Some(Self::Tflag),
            VariableCode::CFLAGNAME => Some(Self::Cflag),
            VariableCode::TCVARNAME => Some(Self::Tcvar),
            VariableCode::CSTRNAME => Some(Self::Cstr),
            VariableCode::STAINNAME => Some(Self::Stain),
            VariableCode::CDFLAGNAME1 => Some(Self::Cdflag1),
            VariableCode::CDFLAGNAME2 => Some(Self::Cdflag2),
            VariableCode::STRNAME => Some(Self::StrName),
            VariableCode::TSTRNAME => Some(Self::TstrName),
            VariableCode::SAVESTRNAME => Some(Self::SaveStrName),
            VariableCode::GLOBALNAME => Some(Self::Global),
            VariableCode::GLOBALSNAME => Some(Self::Globals),
            VariableCode::DAYNAME => Some(Self::Day),
            VariableCode::TIMENAME => Some(Self::Time),
            VariableCode::MONEYNAME => Some(Self::Money),
            _ => None,
        }
    }
}

/// Compact sorted `(index, value)` map for sparse character CSV tables.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompactIndexMap<V> {
    entries: Box<[(u32, V)]>,
}

impl<V> CompactIndexMap<V> {
    pub fn new() -> Self {
        Self { entries: Box::new([]) }
    }

    pub(super) fn from_sorted_dedup(entries: Vec<(u32, V)>) -> Self {
        Self { entries: entries.into_boxed_slice() }
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    #[inline]
    pub fn get(&self, key: &usize) -> Option<&V> {
        let k = u32::try_from(*key).ok()?;
        let idx = self.entries.binary_search_by_key(&k, |&(ek, _)| ek).ok()?;
        Some(&self.entries[idx].1)
    }

    #[inline]
    pub fn iter(&self) -> impl Iterator<Item = (usize, &V)> {
        self.entries.iter().map(|(k, v)| (*k as usize, v))
    }
}

#[derive(Debug, Default)]
pub(super) struct IndexMapBuilder<V>(Vec<(u32, V)>);

impl<V> IndexMapBuilder<V> {
    pub(super) fn insert(&mut self, idx: usize, val: V) -> bool {
        let key = u32::try_from(idx).expect("CSV index fits in u32");
        if self.0.last().is_none_or(|&(last, _)| key > last) {
            self.0.push((key, val));
            return false;
        }
        match self.0.binary_search_by_key(&key, |&(k, _)| k) {
            Ok(pos) => {
                self.0[pos].1 = val;
                true
            }
            Err(pos) => {
                self.0.insert(pos, (key, val));
                false
            }
        }
    }

    pub(super) fn finish(self) -> CompactIndexMap<V> {
        CompactIndexMap::from_sorted_dedup(self.0)
    }
}

#[derive(Debug)]
pub(super) struct CharacterTemplateBuilder {
    pub(super) no: i64,
    pub(super) csv_no: i64,
    pub(super) name: Option<Box<str>>,
    pub(super) callname: Option<Box<str>>,
    pub(super) nickname: Option<Box<str>>,
    pub(super) mastername: Option<Box<str>>,
    pub(super) maxbase: IndexMapBuilder<i64>,
    pub(super) mark: IndexMapBuilder<i64>,
    pub(super) exp: IndexMapBuilder<i64>,
    pub(super) abl: IndexMapBuilder<i64>,
    pub(super) talent: IndexMapBuilder<i64>,
    pub(super) relation: IndexMapBuilder<i64>,
    pub(super) cflag: IndexMapBuilder<i64>,
    pub(super) equip: IndexMapBuilder<i64>,
    pub(super) juel: IndexMapBuilder<i64>,
    pub(super) cstr: IndexMapBuilder<Box<str>>,
}

impl CharacterTemplateBuilder {
    pub(super) fn new(no: i64) -> Self {
        Self {
            no,
            csv_no: 0,
            name: None,
            callname: None,
            nickname: None,
            mastername: None,
            maxbase: IndexMapBuilder(Vec::new()),
            mark: IndexMapBuilder(Vec::new()),
            exp: IndexMapBuilder(Vec::new()),
            abl: IndexMapBuilder(Vec::new()),
            talent: IndexMapBuilder(Vec::new()),
            relation: IndexMapBuilder(Vec::new()),
            cflag: IndexMapBuilder(Vec::new()),
            equip: IndexMapBuilder(Vec::new()),
            juel: IndexMapBuilder(Vec::new()),
            cstr: IndexMapBuilder(Vec::new()),
        }
    }

    pub(super) fn build(self) -> CharacterTemplate {
        CharacterTemplate {
            no: self.no,
            csv_no: self.csv_no,
            is_sp_chara: false,
            name: self.name,
            callname: self.callname,
            nickname: self.nickname,
            mastername: self.mastername,
            maxbase: self.maxbase.finish(),
            mark: self.mark.finish(),
            exp: self.exp.finish(),
            abl: self.abl.finish(),
            talent: self.talent.finish(),
            relation: self.relation.finish(),
            cflag: self.cflag.finish(),
            equip: self.equip.finish(),
            juel: self.juel.finish(),
            cstr: self.cstr.finish(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CharacterTemplate {
    pub no: i64,
    pub csv_no: i64,
    pub is_sp_chara: bool,
    pub name: Option<Box<str>>,
    pub callname: Option<Box<str>>,
    pub nickname: Option<Box<str>>,
    pub mastername: Option<Box<str>>,
    pub maxbase: CompactIndexMap<i64>,
    pub mark: CompactIndexMap<i64>,
    pub exp: CompactIndexMap<i64>,
    pub abl: CompactIndexMap<i64>,
    pub talent: CompactIndexMap<i64>,
    pub relation: CompactIndexMap<i64>,
    pub cflag: CompactIndexMap<i64>,
    pub equip: CompactIndexMap<i64>,
    pub juel: CompactIndexMap<i64>,
    pub cstr: CompactIndexMap<Box<str>>,
}

impl CharacterTemplate {
    pub fn new(no: i64) -> Self {
        Self {
            no,
            csv_no: 0,
            is_sp_chara: false,
            name: None,
            callname: None,
            nickname: None,
            mastername: None,
            maxbase: CompactIndexMap::new(),
            mark: CompactIndexMap::new(),
            exp: CompactIndexMap::new(),
            abl: CompactIndexMap::new(),
            talent: CompactIndexMap::new(),
            relation: CompactIndexMap::new(),
            cflag: CompactIndexMap::new(),
            equip: CompactIndexMap::new(),
            juel: CompactIndexMap::new(),
            cstr: CompactIndexMap::new(),
        }
    }

    pub fn set_sp_flag(&mut self) {
        if let Some(&v) = self.cflag.get(&0)
            && v != 0
        {
            self.is_sp_chara = true;
        }
    }
}

/// Holds CSV constant tables, array sizes, and character templates (`ConstantData.cs`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ErdDimMap {
    pub name_to_int: HashMap<String, i64>,
    pub int_to_name: HashMap<usize, String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ErdStore {
    pub ic_variable: bool,
    pub dims: HashMap<(String, u8), ErdDimMap>,
    pub all_identifiers: HashSet<String>,
}

/// Extension variable IDs grouped by their persistence scope.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct VarExtConfig {
    /// IDs registered by the GLOBAL_MAPS directive.
    pub global_maps: Vec<String>,
    /// IDs registered by the SAVE_MAPS directive.
    pub save_maps: Vec<String>,
    /// IDs registered by the STATIC_MAPS directive.
    pub static_maps: Vec<String>,
    /// IDs registered by the GLOBAL_XMLS directive.
    pub global_xmls: Vec<String>,
    /// IDs registered by the SAVE_XMLS directive.
    pub save_xmls: Vec<String>,
    /// IDs registered by the STATIC_XMLS directive.
    pub static_xmls: Vec<String>,
    /// IDs registered by the GLOBAL_DTS directive.
    pub global_dts: Vec<String>,
    /// IDs registered by the SAVE_DTS directive.
    pub save_dts: Vec<String>,
    /// IDs registered by the STATIC_DTS directive.
    pub static_dts: Vec<String>,
}

impl VarExtConfig {
    /// Checks whether the ID belongs to the global scope.
    pub fn is_global_map(&self, id: &str) -> bool {
        self.global_maps.iter().any(|entry| entry == id.trim())
    }

    /// Checks whether the ID belongs to the save scope.
    pub fn is_save_map(&self, id: &str) -> bool {
        self.save_maps.iter().any(|entry| entry == id.trim())
    }

    /// Checks whether the ID belongs to the static scope.
    pub fn is_static_map(&self, id: &str) -> bool {
        self.static_maps.iter().any(|entry| entry == id.trim())
    }

    /// Checks whether the ID survives a data reset.
    pub fn is_persistent_map(&self, id: &str) -> bool {
        self.is_global_map(id) || self.is_static_map(id)
    }

    /// Checks whether the ID belongs to the global scope.
    pub fn is_global_xml(&self, id: &str) -> bool {
        self.global_xmls.iter().any(|entry| entry == id.trim())
    }

    /// Checks whether the ID belongs to the save scope.
    pub fn is_save_xml(&self, id: &str) -> bool {
        self.save_xmls.iter().any(|entry| entry == id.trim())
    }

    /// Checks whether the ID belongs to the static scope.
    pub fn is_static_xml(&self, id: &str) -> bool {
        self.static_xmls.iter().any(|entry| entry == id.trim())
    }

    /// Checks whether the ID survives a data reset.
    pub fn is_persistent_xml(&self, id: &str) -> bool {
        self.is_global_xml(id) || self.is_static_xml(id)
    }

    /// Checks whether the ID belongs to the global scope.
    pub fn is_global_dt(&self, id: &str) -> bool {
        self.global_dts.iter().any(|entry| entry == id.trim())
    }

    /// Checks whether the ID belongs to the save scope.
    pub fn is_save_dt(&self, id: &str) -> bool {
        self.save_dts.iter().any(|entry| entry == id.trim())
    }

    /// Checks whether the ID belongs to the static scope.
    pub fn is_static_dt(&self, id: &str) -> bool {
        self.static_dts.iter().any(|entry| entry == id.trim())
    }

    /// Checks whether the ID survives a data reset.
    pub fn is_persistent_dt(&self, id: &str) -> bool {
        self.is_global_dt(id) || self.is_static_dt(id)
    }
}

/// [`ConstantData::template_index`] の中身。比較・複製では空として扱う (内容は character_templates から再構築できる)。
#[derive(Debug, Default)]
pub struct TemplateIndexCache(pub(super) std::sync::OnceLock<HashMap<i64, Vec<usize>>>);

impl Clone for TemplateIndexCache {
    fn clone(&self) -> Self {
        Self::default()
    }
}
