use crate::var_code::{
    COUNT_CHARACTER_INTEGER_ARRAY, COUNT_CHARACTER_INTEGER_ARRAY_2D, COUNT_CHARACTER_STRING_ARRAY,
    COUNT_CHARACTER_STRING_ARRAY_2D, COUNT_CSV_STRING_ARRAY_1D, COUNT_INTEGER_ARRAY,
    COUNT_INTEGER_ARRAY_2D, COUNT_INTEGER_ARRAY_3D, COUNT_STRING_ARRAY, COUNT_STRING_ARRAY_2D,
    COUNT_STRING_ARRAY_3D, VariableCode,
};
use emuera_core::stream::skip_line_white_space;
use emuera_core::{
    Config, DiagnosticSink, EmueraError, EraStreamReader, LexOptions, LexicalAnalyzer,
    RenameMap, ScriptPosition, StringStream, WarningLevel, discover_files,
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::Path;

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

    fn from_sorted_dedup(entries: Vec<(u32, V)>) -> Self {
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
struct IndexMapBuilder<V>(Vec<(u32, V)>);

impl<V> IndexMapBuilder<V> {
    fn insert(&mut self, idx: usize, val: V) -> bool {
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

    fn finish(self) -> CompactIndexMap<V> {
        CompactIndexMap::from_sorted_dedup(self.0)
    }
}

#[derive(Debug)]
struct CharacterTemplateBuilder {
    no: i64,
    csv_no: i64,
    name: Option<Box<str>>,
    callname: Option<Box<str>>,
    nickname: Option<Box<str>>,
    mastername: Option<Box<str>>,
    maxbase: IndexMapBuilder<i64>,
    mark: IndexMapBuilder<i64>,
    exp: IndexMapBuilder<i64>,
    abl: IndexMapBuilder<i64>,
    talent: IndexMapBuilder<i64>,
    relation: IndexMapBuilder<i64>,
    cflag: IndexMapBuilder<i64>,
    equip: IndexMapBuilder<i64>,
    juel: IndexMapBuilder<i64>,
    cstr: IndexMapBuilder<Box<str>>,
}

impl CharacterTemplateBuilder {
    fn new(no: i64) -> Self {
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

    fn build(self) -> CharacterTemplate {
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConstantData {
    pub max_data_list: [usize; COUNT_CSV_STRING_ARRAY_1D],
    pub variable_int_array_length: Vec<usize>,
    pub variable_str_array_length: Vec<usize>,
    pub variable_int_array_2d_length: Vec<(usize, usize)>,
    pub variable_str_array_2d_length: Vec<(usize, usize)>,
    pub variable_int_array_3d_length: Vec<(usize, usize, usize)>,
    pub variable_str_array_3d_length: Vec<(usize, usize, usize)>,
    pub character_int_array_length: Vec<usize>,
    pub character_str_array_length: Vec<usize>,
    pub character_int_array_2d_length: Vec<(usize, usize)>,
    pub character_str_array_2d_length: Vec<(usize, usize)>,

    pub names: Vec<Vec<Option<String>>>,
    pub name_to_int_dics: Vec<HashMap<String, usize>>,
    pub relation_dic: HashMap<String, i64>,
    pub item_price: Vec<i64>,
    pub character_templates: Vec<CharacterTemplate>,
    #[serde(default)]
    pub erd: ErdStore,
    /// キャラ番号 → character_templates の添字 (登録順)。CSV 系関数の線形探索を避けるための遅延索引。
    #[serde(skip)]
    pub template_index: TemplateIndexCache,
    /// Configured persistence scopes for extension variables.
    #[serde(default)]
    pub var_ext: VarExtConfig,
}

impl ConstantData {
    pub fn new() -> Self {
        let mut max_data_list = [0usize; COUNT_CSV_STRING_ARRAY_1D];
        max_data_list[CsvNameTable::Abl as usize] = 100;
        max_data_list[CsvNameTable::Talent as usize] = 1000;
        max_data_list[CsvNameTable::Exp as usize] = 100;
        max_data_list[CsvNameTable::Mark as usize] = 100;
        max_data_list[CsvNameTable::Train as usize] = 1000;
        max_data_list[CsvNameTable::Palam as usize] = 200;
        max_data_list[CsvNameTable::Item as usize] = 1000;
        max_data_list[CsvNameTable::Base as usize] = 100;
        max_data_list[CsvNameTable::Source as usize] = 1000;
        max_data_list[CsvNameTable::Ex as usize] = 100;
        max_data_list[CsvNameTable::Equip as usize] = 100;
        max_data_list[CsvNameTable::Tequip as usize] = 100;
        max_data_list[CsvNameTable::Flag as usize] = 10000;
        max_data_list[CsvNameTable::Tflag as usize] = 1000;
        max_data_list[CsvNameTable::Cflag as usize] = 1000;
        max_data_list[CsvNameTable::Tcvar as usize] = 100;
        max_data_list[CsvNameTable::Cstr as usize] = 100;
        max_data_list[CsvNameTable::Stain as usize] = 1000;
        max_data_list[CsvNameTable::Str as usize] = 20000;
        max_data_list[CsvNameTable::Cdflag1 as usize] = 1;
        max_data_list[CsvNameTable::Cdflag2 as usize] = 1;
        max_data_list[CsvNameTable::StrName as usize] = 20000;
        max_data_list[CsvNameTable::TstrName as usize] = 100;
        max_data_list[CsvNameTable::SaveStrName as usize] = 100;
        max_data_list[CsvNameTable::Global as usize] = 1000;
        max_data_list[CsvNameTable::Globals as usize] = 100;
        max_data_list[CsvNameTable::Day as usize] = 1000;
        max_data_list[CsvNameTable::Time as usize] = 1000;
        max_data_list[CsvNameTable::Money as usize] = 1000;

        let mut variable_int_array_length = vec![1000usize; COUNT_INTEGER_ARRAY];
        variable_int_array_length[VariableCode::FLAG.slot_index()] = 10000;
        variable_int_array_length[VariableCode::ITEMPRICE.slot_index()] =
            max_data_list[CsvNameTable::Item as usize];
        variable_int_array_length[VariableCode::RANDDATA.slot_index()] = 625;

        let mut variable_str_array_length = vec![100usize; COUNT_STRING_ARRAY];
        variable_str_array_length[VariableCode::STR.slot_index()] =
            max_data_list[CsvNameTable::Str as usize];

        let variable_int_array_2d_length = vec![(100usize, 100usize); COUNT_INTEGER_ARRAY_2D];
        let variable_str_array_2d_length = vec![(100usize, 100usize); COUNT_STRING_ARRAY_2D];
        let variable_int_array_3d_length =
            vec![(100usize, 100usize, 100usize); COUNT_INTEGER_ARRAY_3D];
        let variable_str_array_3d_length =
            vec![(100usize, 100usize, 100usize); COUNT_STRING_ARRAY_3D];

        let mut character_int_array_length = vec![100usize; COUNT_CHARACTER_INTEGER_ARRAY];
        character_int_array_length[VariableCode::TALENT.slot_index()] = 1000;
        character_int_array_length[VariableCode::CFLAG.slot_index()] = 1000;
        character_int_array_length[VariableCode::JUEL.slot_index()] = 200;
        character_int_array_length[VariableCode::GOTJUEL.slot_index()] = 200;

        let character_str_array_length = vec![100usize; COUNT_CHARACTER_STRING_ARRAY];
        let character_int_array_2d_length = vec![(1usize, 1usize); COUNT_CHARACTER_INTEGER_ARRAY_2D];
        let character_str_array_2d_length = vec![(1usize, 1usize); COUNT_CHARACTER_STRING_ARRAY_2D];

        let names = (0..COUNT_CSV_STRING_ARRAY_1D)
            .map(|i| vec![None; max_data_list[i]])
            .collect();
        let name_to_int_dics = vec![HashMap::new(); COUNT_CSV_STRING_ARRAY_1D];
        let item_price = vec![0i64; max_data_list[CsvNameTable::Item as usize]];

        Self {
            var_ext: VarExtConfig::default(),
            max_data_list,
            variable_int_array_length,
            variable_str_array_length,
            variable_int_array_2d_length,
            variable_str_array_2d_length,
            variable_int_array_3d_length,
            variable_str_array_3d_length,
            character_int_array_length,
            character_str_array_length,
            character_int_array_2d_length,
            character_str_array_2d_length,
            names,
            name_to_int_dics,
            relation_dic: HashMap::new(),
            item_price,
            character_templates: Vec::new(),
            erd: ErdStore::default(),
            template_index: TemplateIndexCache::default(),
        }
    }

    pub fn load_data(
        csv_dir: &Path,
        config: &Config,
        diag: &mut DiagnosticSink,
    ) -> Result<Self, EmueraError> {
        Self::load_data_with_rename(csv_dir, config, None, diag)
    }

    pub fn load_data_with_rename(
        csv_dir: &Path,
        config: &Config,
        rename: Option<&RenameMap>,
        diag: &mut DiagnosticSink,
    ) -> Result<Self, EmueraError> {
        let mut data = Self::new();
        data.load_variable_size_data(&emuera_core::ci_join(csv_dir, "VariableSize.CSV"), config, diag)?;

        for i in 0..COUNT_CSV_STRING_ARRAY_1D {
            data.names[i] = vec![None; data.max_data_list[i]];
            data.name_to_int_dics[i] = HashMap::new();
        }
        data.item_price = vec![0i64; data.max_data_list[CsvNameTable::Item as usize]];

        let tables: &[(&str, CsvNameTable, bool)] = &[
            ("ABL.CSV", CsvNameTable::Abl, false),
            ("EXP.CSV", CsvNameTable::Exp, false),
            ("TALENT.CSV", CsvNameTable::Talent, false),
            ("PALAM.CSV", CsvNameTable::Palam, false),
            ("TRAIN.CSV", CsvNameTable::Train, false),
            ("MARK.CSV", CsvNameTable::Mark, false),
            ("ITEM.CSV", CsvNameTable::Item, true),
            ("BASE.CSV", CsvNameTable::Base, false),
            ("SOURCE.CSV", CsvNameTable::Source, false),
            ("EX.CSV", CsvNameTable::Ex, false),
            ("STR.CSV", CsvNameTable::Str, false),
            ("EQUIP.CSV", CsvNameTable::Equip, false),
            ("TEQUIP.CSV", CsvNameTable::Tequip, false),
            ("FLAG.CSV", CsvNameTable::Flag, false),
            ("TFLAG.CSV", CsvNameTable::Tflag, false),
            ("CFLAG.CSV", CsvNameTable::Cflag, false),
            ("TCVAR.CSV", CsvNameTable::Tcvar, false),
            ("CSTR.CSV", CsvNameTable::Cstr, false),
            ("STAIN.CSV", CsvNameTable::Stain, false),
            ("CDFLAG1.CSV", CsvNameTable::Cdflag1, false),
            ("CDFLAG2.CSV", CsvNameTable::Cdflag2, false),
            ("STRNAME.CSV", CsvNameTable::StrName, false),
            ("TSTR.CSV", CsvNameTable::TstrName, false),
            ("SAVESTR.CSV", CsvNameTable::SaveStrName, false),
            ("GLOBAL.CSV", CsvNameTable::Global, false),
            ("GLOBALS.CSV", CsvNameTable::Globals, false),
            ("DAY.CSV", CsvNameTable::Day, false),
            ("TIME.CSV", CsvNameTable::Time, false),
            ("MONEY.CSV", CsvNameTable::Money, false),
        ];

        for &(filename, table, load_price) in tables {
            data.load_data_to(&emuera_core::ci_join(csv_dir, filename), table, load_price, config, diag)?;
        }

        // Reverse lookup dictionaries (skipping index 10 = STR.CSV; STR uses STRNAME.CSV at index 0x15).
        for i in 0..COUNT_CSV_STRING_ARRAY_1D {
            if i == CsvNameTable::Str as usize {
                continue;
            }
            for (j, opt_name) in data.names[i].iter().enumerate() {
                if let Some(name) = opt_name
                    && !name.is_empty()
                {
                    data.name_to_int_dics[i].entry(name.clone()).or_insert(j);
                }
            }
        }

        for (filename, path) in discover_files(csv_dir, "als", None, false, true)? {
            let stem = Path::new(&filename).file_stem();
            if let Some(&(_, table, _)) = tables.iter().find(|&&(csv_name, table, _)| {
                table != CsvNameTable::Str
                    && stem.is_some_and(|stem| {
                        stem.eq_ignore_ascii_case(Path::new(csv_name).file_stem().unwrap_or_default())
                    })
            }) {
                let target = table as usize;
                read_indexed_names(
                    &path, data.names[target].len(), true, config, diag,
                    |index, alias, _, _| {
                        data.name_to_int_dics[target].entry(alias.to_string()).or_insert(index);
                        Ok(())
                    },
                )?;
            }
        }

        data.load_character_data(csv_dir, config, rename, diag)?;
        data.load_var_ext(csv_dir, config, diag)?;

        for tmpl in &data.character_templates {
            for name_opt in [&tmpl.name, &tmpl.callname, &tmpl.nickname, &tmpl.mastername] {
                if let Some(n) = name_opt.as_deref()
                    && !n.is_empty()
                    && !data.relation_dic.contains_key(n)
                {
                    data.relation_dic.insert(n.to_owned(), tmpl.no);
                }
            }
        }

        Ok(data)
    }

    pub fn load_erd_data(
        &mut self,
        csv_dir: &Path,
        erb_dir: &Path,
        user_vars: &[(&str, &[usize], bool)],
        config: &Config,
        diag: &mut DiagnosticSink,
    ) -> Result<(), EmueraError> {
        self.erd = ErdStore {
            ic_variable: config.ic_variable,
            ..ErdStore::default()
        };
        if !config.use_erd {
            return Ok(());
        }

        let mut erd = ErdStore {
            ic_variable: config.ic_variable,
            ..ErdStore::default()
        };
        let norm = |name: &str| normalize_erd(name, config.ic_variable);
        let var_map: HashMap<_, _> = user_vars.iter()
            .map(|&(name, lengths, _)| (norm(name), (name, lengths)))
            .collect();
        for (dir, extension) in [(csv_dir, "csv"), (erb_dir, "erd")] {
            for (rel, path) in discover_files(dir, extension, None, config.search_subdirectory, true)? {
                let Some(stem) = Path::new(&rel).file_stem().and_then(|stem| stem.to_str()) else {
                    continue;
                };
                let (name, dim, qualified) = match stem.rsplit_once('@') {
                    Some((name, suffix)) => match suffix.parse::<u8>() {
                        Ok(dim @ 1..=3) => (name, dim, true),
                        _ => (stem, 1, false),
                    },
                    None => (stem, 1, false),
                };
                let key = norm(name);
                let Some(&(original, lengths)) = var_map.get(&key) else {
                    continue;
                };
                if (qualified && lengths.len() < 2) || (!qualified && lengths.len() != 1) {
                    continue;
                }
                let Some(&length) = lengths.get(usize::from(dim - 1)) else {
                    continue;
                };

                let dim_map = erd.dims.entry((key, dim)).or_default();
                read_indexed_names(&path, length, false, config, diag, |index, ident, pos, diag| {
                    let ident_key = norm(ident);
                    if dim_map.name_to_int.contains_key(&ident_key) {
                        let message = format!("ERD変数{original}の識別子\"{ident}\"が重複定義されています");
                        diag.warn(message.clone(), Some(pos.clone()), WarningLevel::Error);
                        return Err(EmueraError::code_at(message, pos));
                    }
                    dim_map.name_to_int.insert(ident_key.clone(), index as i64);
                    dim_map.int_to_name.entry(index).or_insert_with(|| ident.to_string());
                    erd.all_identifiers.insert(ident_key);
                    Ok(())
                })?;
            }
        }
        self.erd = erd;
        Ok(())
    }

    pub fn is_erd_defined(&self, var_name: &str, key: &str) -> bool {
        (1..=3).any(|dim| self.erd_keyword_to_int(var_name, dim, key).is_some())
    }

    /// Some CHARADATA scripts count the character selector as the first
    /// subscript and supply only @2 for the first data axis. Keep explicit
    /// GETNUM/ERDNAME dimensions and existing @1 tables authoritative.
    pub fn erd_chara_first_axis(&self, var_name: &str) -> u8 {
        let mut key = (normalize_erd(var_name, self.erd.ic_variable), 1);
        if self.erd.dims.contains_key(&key) {
            return 1;
        }
        key.1 = 2;
        if self.erd.dims.contains_key(&key) { 2 } else { 1 }
    }

    pub fn erd_keyword_to_int(&self, var_name: &str, dim: u8, key: &str) -> Option<i64> {
        let normalize = |name: &str| normalize_erd(name, self.erd.ic_variable);
        self.erd.dims.get(&(normalize(var_name), dim))?.name_to_int.get(&normalize(key)).copied()
    }

    pub fn erd_int_to_name(&self, var_name: &str, dim: u8, index: usize) -> Option<&str> {
        let key = (normalize_erd(var_name, self.erd.ic_variable), dim);
        self.erd.dims.get(&key)?.int_to_name.get(&index).map(String::as_str)
    }

    pub fn is_any_erd_identifier(&self, ident: &str) -> bool {
        self.erd.all_identifiers.contains(&normalize_erd(ident, self.erd.ic_variable))
    }

    pub fn csv_name_list(&self, table: CsvNameTable) -> &[Option<String>] {
        &self.names[table as usize]
    }

    fn load_variable_size_data(
        &mut self,
        csv_path: &Path,
        config: &Config,
        diag: &mut DiagnosticSink,
    ) -> Result<(), EmueraError> {
        if !csv_path.exists() {
            return Ok(());
        }
        let mut reader = EraStreamReader::open(csv_path, None, config.use_language, false)?;
        let lex_opts = LexOptions {
            system_allow_full_space: config.system_allow_full_space,
            ..LexOptions::default()
        };
        let mut changed_code = HashSet::new();

        while let Some(st) = reader.read_enabled_line(false, None, &lex_opts)? {
            let pos = ScriptPosition::new(reader.filename(), reader.line_no());
            let line = st.substring_from_current();
            self.change_variable_size_data(&line, &pos, config, &mut changed_code, diag);
        }

        let end_pos = ScriptPosition::file_only(reader.filename());
        self.decide_actual_array_size(&end_pos, &mut changed_code, diag)?;
        Ok(())
    }

    fn change_variable_size_data(
        &mut self,
        line: &str,
        position: &ScriptPosition,
        config: &Config,
        changed_code: &mut HashSet<VariableCode>,
        diag: &mut DiagnosticSink,
    ) {
        let tokens: Vec<&str> = line.split(',').collect();
        if tokens.len() < 2 {
            diag.warn("\",\"が必要です", Some(position.clone()), WarningLevel::Warn);
            return;
        }
        let id_token = tokens[0].trim();
        let Some(code) = VariableCode::from_name(id_token, config.ic_variable) else {
            diag.warn(
                "一つ目の値を変数名として認識できません",
                Some(position.clone()),
                WarningLevel::Warn,
            );
            return;
        };
        if !code.is_array_1d() && !code.is_array_2d() && !code.is_array_3d() {
            diag.warn(
                format!(
                    "配列変数でない変数{}のサイズを変更できません",
                    code.canonical_name()
                ),
                Some(position.clone()),
                WarningLevel::Warn,
            );
            return;
        }
        if code.is_calc() || code == VariableCode::RANDDATA {
            diag.warn(
                format!("{}のサイズは変更できません", code.canonical_name()),
                Some(position.clone()),
                WarningLevel::Warn,
            );
            return;
        }
        let Ok(mut length) = tokens[1].trim().parse::<i32>() else {
            diag.warn(
                "二つ目の値を整数値として認識できません",
                Some(position.clone()),
                WarningLevel::Warn,
            );
            return;
        };

        let mut length2: i32 = 0;
        let mut length3: i32 = 0;

        if length <= 0 {
            if length == 0 {
                diag.warn(
                    "配列長に0は指定できません（変数を使用禁止にするには配列長に負の値を指定してください）",
                    Some(position.clone()),
                    WarningLevel::Error,
                );
                return;
            }
            if !code.can_forbid() {
                diag.warn(
                    "使用禁止にできない変数に対して負の配列長が指定されています",
                    Some(position.clone()),
                    WarningLevel::Error,
                );
                return;
            }
            if tokens.get(2).is_some_and(|t| {
                t.trim()
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_ascii_digit())
            }) {
                diag.warn(
                    "一次元配列のサイズ指定に不必要なデータは無視されます",
                    Some(position.clone()),
                    WarningLevel::Info,
                );
            }
            length = 0;
        } else if code.is_array_1d() {
            if tokens.get(2).is_some_and(|t| {
                t.trim()
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_ascii_digit())
            }) {
                diag.warn(
                    "一次元配列のサイズ指定に不必要なデータは無視されます",
                    Some(position.clone()),
                    WarningLevel::Info,
                );
            }
            if !code.is_local() && length < 100 {
                diag.warn(
                    "ローカル変数でない一次元配列のサイズを100未満にはできません",
                    Some(position.clone()),
                    WarningLevel::Warn,
                );
                return;
            }
            if length > 1_000_000 {
                diag.warn(
                    "一次元配列のサイズを1000000より大きくすることはできません",
                    Some(position.clone()),
                    WarningLevel::Warn,
                );
                return;
            }
        } else if code.is_array_2d() {
            if tokens.len() < 3 {
                diag.warn(
                    "二次元配列のサイズ指定には2つの数値が必要です",
                    Some(position.clone()),
                    WarningLevel::Warn,
                );
                return;
            }
            if tokens.get(3).is_some_and(|t| {
                t.trim()
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_ascii_digit())
            }) {
                diag.warn(
                    "二次元配列のサイズ指定に不必要なデータは無視されます",
                    Some(position.clone()),
                    WarningLevel::Info,
                );
            }
            let Ok(l2) = tokens[2].trim().parse::<i32>() else {
                diag.warn(
                    "三つ目の値を整数値として認識できません",
                    Some(position.clone()),
                    WarningLevel::Warn,
                );
                return;
            };
            length2 = l2;
            if length < 1 || length2 < 1 {
                diag.warn(
                    "配列サイズを1未満にはできません",
                    Some(position.clone()),
                    WarningLevel::Warn,
                );
                return;
            }
            if length > 1_000_000 || length2 > 1_000_000 {
                diag.warn(
                    "配列サイズを1000000より大きくすることはできません",
                    Some(position.clone()),
                    WarningLevel::Warn,
                );
                return;
            }
            if (length as i64) * (length2 as i64) > 1_000_000 {
                diag.warn(
                    "二次元配列の要素数は最大で100万個までです",
                    Some(position.clone()),
                    WarningLevel::Warn,
                );
                return;
            }
        } else if code.is_array_3d() {
            if tokens.len() < 4 {
                diag.warn(
                    "三次元配列のサイズ指定には3つの数値が必要です",
                    Some(position.clone()),
                    WarningLevel::Warn,
                );
                return;
            }
            if tokens.get(4).is_some_and(|t| {
                t.trim()
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_ascii_digit())
            }) {
                diag.warn(
                    "三次元配列のサイズ指定に不必要なデータは無視されます",
                    Some(position.clone()),
                    WarningLevel::Info,
                );
            }
            let Ok(l2) = tokens[2].trim().parse::<i32>() else {
                diag.warn(
                    "三つ目の値を整数値として認識できません",
                    Some(position.clone()),
                    WarningLevel::Warn,
                );
                return;
            };
            let Ok(l3) = tokens[3].trim().parse::<i32>() else {
                diag.warn(
                    "四つ目の値を整数値として認識できません",
                    Some(position.clone()),
                    WarningLevel::Warn,
                );
                return;
            };
            length2 = l2;
            length3 = l3;
            if length < 1 || length2 < 1 || length3 < 1 {
                diag.warn(
                    "配列サイズを1未満にはできません",
                    Some(position.clone()),
                    WarningLevel::Warn,
                );
                return;
            }
            if length > 1_000_000 || length2 > 1_000_000 || length3 > 1_000_000 {
                diag.warn(
                    "配列サイズを1000000より大きくすることはできません",
                    Some(position.clone()),
                    WarningLevel::Warn,
                );
                return;
            }
            if (length as i64) * (length2 as i64) * (length3 as i64) > 10_000_000 {
                diag.warn(
                    "三次元配列の要素数は最大で1000万個までです",
                    Some(position.clone()),
                    WarningLevel::Warn,
                );
                return;
            }
        }

        let len = length as usize;
        let len2 = length2 as usize;
        let len3 = length3 as usize;

        match code {
            VariableCode::ITEMNAME | VariableCode::ITEMPRICE => {
                self.variable_int_array_length[VariableCode::ITEMPRICE.slot_index()] = len;
                self.max_data_list[CsvNameTable::Item as usize] = len;
            }
            VariableCode::STR => {
                self.variable_str_array_length[VariableCode::STR.slot_index()] = len;
                self.max_data_list[CsvNameTable::Str as usize] = len;
            }
            _ if CsvNameTable::from_var_code(code).is_some() => {
                let table = CsvNameTable::from_var_code(code).unwrap();
                self.max_data_list[table as usize] = len;
            }
            _ if code.is_chara() => {
                if code.is_array_2d() {
                    if code.is_int() {
                        self.character_int_array_2d_length[code.slot_index()] = (len, len2);
                    } else {
                        self.character_str_array_2d_length[code.slot_index()] = (len, len2);
                    }
                } else if code.is_int() {
                    self.character_int_array_length[code.slot_index()] = len;
                } else {
                    self.character_str_array_length[code.slot_index()] = len;
                }
            }
            _ if code.is_array_2d() => {
                if code.is_int() {
                    self.variable_int_array_2d_length[code.slot_index()] = (len, len2);
                } else {
                    self.variable_str_array_2d_length[code.slot_index()] = (len, len2);
                }
            }
            _ if code.is_array_3d() => {
                if code.is_int() {
                    self.variable_int_array_3d_length[code.slot_index()] = (len, len2, len3);
                } else {
                    self.variable_str_array_3d_length[code.slot_index()] = (len, len2, len3);
                }
            }
            _ => {
                if code.is_int() {
                    self.variable_int_array_length[code.slot_index()] = len;
                } else {
                    self.variable_str_array_length[code.slot_index()] = len;
                }
            }
        }

        if !changed_code.insert(code) {
            diag.warn(
                format!(
                    "{}の要素数は既に定義されています（上書きします）",
                    code.canonical_name()
                ),
                Some(position.clone()),
                WarningLevel::Warn,
            );
        }
    }

    fn sync_pair(
        max_data_list: &mut [usize; COUNT_CSV_STRING_ARRAY_1D],
        array_len: &mut [usize],
        main_code: VariableCode,
        name_code: VariableCode,
        changed_code: &HashSet<VariableCode>,
        position: &ScriptPosition,
        diag: &mut DiagnosticSink,
    ) {
        let name_idx = name_code.slot_index();
        let main_idx = main_code.slot_index();
        let has_name = changed_code.contains(&name_code);
        let has_main = changed_code.contains(&main_code);

        if has_name && has_main {
            if max_data_list[name_idx] != array_len[main_idx] {
                let bigger = max_data_list[name_idx].max(array_len[main_idx]);
                let had_zero = max_data_list[name_idx] == 0 || array_len[main_idx] == 0;
                max_data_list[name_idx] = bigger;
                array_len[main_idx] = bigger;
                if had_zero {
                    diag.warn(
                        format!(
                            "{}と{}の禁止設定が異なります（使用禁止を解除します）",
                            main_code.canonical_name(),
                            name_code.canonical_name()
                        ),
                        Some(position.clone()),
                        WarningLevel::Warn,
                    );
                } else {
                    diag.warn(
                        format!(
                            "{}と{}の要素数が異なります（大きい方に合わせます）",
                            main_code.canonical_name(),
                            name_code.canonical_name()
                        ),
                        Some(position.clone()),
                        WarningLevel::Warn,
                    );
                }
            }
        } else if has_name && !has_main {
            array_len[main_idx] = max_data_list[name_idx];
        } else if !has_name && has_main {
            max_data_list[name_idx] = array_len[main_idx];
        }
    }

    fn decide_actual_array_size(
        &mut self,
        position: &ScriptPosition,
        changed_code: &mut HashSet<VariableCode>,
        diag: &mut DiagnosticSink,
    ) -> Result<(), EmueraError> {
        let char_int_pairs = [
            (VariableCode::ABL, VariableCode::ABLNAME),
            (VariableCode::TALENT, VariableCode::TALENTNAME),
            (VariableCode::EXP, VariableCode::EXPNAME),
            (VariableCode::MARK, VariableCode::MARKNAME),
            (VariableCode::BASE, VariableCode::BASENAME),
            (VariableCode::SOURCE, VariableCode::SOURCENAME),
            (VariableCode::EX, VariableCode::EXNAME),
            (VariableCode::EQUIP, VariableCode::EQUIPNAME),
            (VariableCode::TEQUIP, VariableCode::TEQUIPNAME),
            (VariableCode::CFLAG, VariableCode::CFLAGNAME),
            (VariableCode::TCVAR, VariableCode::TCVARNAME),
            (VariableCode::STAIN, VariableCode::STAINNAME),
        ];
        for (main_c, name_c) in char_int_pairs {
            Self::sync_pair(
                &mut self.max_data_list,
                &mut self.character_int_array_length,
                main_c,
                name_c,
                changed_code,
                position,
                diag,
            );
        }

        Self::sync_pair(
            &mut self.max_data_list,
            &mut self.character_str_array_length,
            VariableCode::CSTR,
            VariableCode::CSTRNAME,
            changed_code,
            position,
            diag,
        );

        let var_int_pairs = [
            (VariableCode::FLAG, VariableCode::FLAGNAME),
            (VariableCode::TFLAG, VariableCode::TFLAGNAME),
            (VariableCode::GLOBAL, VariableCode::GLOBALNAME),
            (VariableCode::DAY, VariableCode::DAYNAME),
            (VariableCode::TIME, VariableCode::TIMENAME),
            (VariableCode::MONEY, VariableCode::MONEYNAME),
        ];
        for (main_c, name_c) in var_int_pairs {
            Self::sync_pair(
                &mut self.max_data_list,
                &mut self.variable_int_array_length,
                main_c,
                name_c,
                changed_code,
                position,
                diag,
            );
        }

        let var_str_pairs = [
            (VariableCode::STR, VariableCode::STRNAME),
            (VariableCode::TSTR, VariableCode::TSTRNAME),
            (VariableCode::SAVESTR, VariableCode::SAVESTRNAME),
            (VariableCode::GLOBALS, VariableCode::GLOBALSNAME),
        ];
        for (main_c, name_c) in var_str_pairs {
            Self::sync_pair(
                &mut self.max_data_list,
                &mut self.variable_str_array_length,
                main_c,
                name_c,
                changed_code,
                position,
                diag,
            );
        }

        // PALAM / JUEL / PALAMNAME synchronization
        let param_idx = CsvNameTable::Palam as usize;
        let palam_slot = VariableCode::PALAM.slot_index();
        let juel_slot = VariableCode::JUEL.slot_index();
        if changed_code.contains(&VariableCode::PALAM)
            || changed_code.contains(&VariableCode::JUEL)
        {
            let pj_max = self.character_int_array_length[palam_slot]
                .max(self.character_int_array_length[juel_slot]);
            if changed_code.contains(&VariableCode::PALAMNAME) {
                if self.max_data_list[param_idx] != pj_max {
                    let bigger = self.max_data_list[param_idx].max(pj_max);
                    self.max_data_list[param_idx] = bigger;
                    if self.character_int_array_length[palam_slot] == pj_max {
                        self.character_int_array_length[palam_slot] = bigger;
                    }
                    if self.character_int_array_length[juel_slot] == pj_max {
                        self.character_int_array_length[juel_slot] = bigger;
                    }
                    diag.warn(
                        "PALAMとJUELとPALAMNAMEの要素数が不適切です",
                        Some(position.clone()),
                        WarningLevel::Warn,
                    );
                }
            } else {
                self.max_data_list[param_idx] = pj_max;
            }
        } else if changed_code.contains(&VariableCode::PALAMNAME) {
            self.character_int_array_length[palam_slot] = self.max_data_list[param_idx];
            if self.max_data_list[param_idx] < self.character_int_array_length[juel_slot] {
                diag.warn(
                    "PALAMNAMEの要素数がJUELより少なくなっています（JUELに合わせます）",
                    Some(position.clone()),
                    WarningLevel::Warn,
                );
                self.max_data_list[param_idx] = self.character_int_array_length[juel_slot];
            }
        }

        // CDFLAG / CDFLAGNAME1 / CDFLAGNAME2 synchronization
        let cd1_idx = CsvNameTable::Cdflag1 as usize;
        let cd2_idx = CsvNameTable::Cdflag2 as usize;
        let cd_slot = VariableCode::CDFLAG.slot_index();
        let cdflag_name_changed = changed_code.contains(&VariableCode::CDFLAGNAME1)
            || changed_code.contains(&VariableCode::CDFLAGNAME2);
        let (mut l1, mut l2) = self.character_int_array_2d_length[cd_slot];
        if changed_code.contains(&VariableCode::CDFLAG) && cdflag_name_changed {
            if l1 != self.max_data_list[cd1_idx] || l2 != self.max_data_list[cd2_idx] {
                return Err(EmueraError::code_at(
                    "CDFLAGの要素数とCDFLAGNAME1及びCDFLAGNAME2の要素数が一致していません",
                    position.clone(),
                ));
            }
        } else if cdflag_name_changed && !changed_code.contains(&VariableCode::CDFLAG) {
            l1 = self.max_data_list[cd1_idx];
            l2 = self.max_data_list[cd2_idx];
            if l1.saturating_mul(l2) > 1_000_000 {
                return Err(EmueraError::code_at(
                    "CDFLAGの要素数が多すぎます（CDFLAGNAME1とCDFLAGNAME2の要素数の積が100万を超えています）",
                    position.clone(),
                ));
            }
            self.character_int_array_2d_length[cd_slot] = (l1, l2);
        } else if !cdflag_name_changed && changed_code.contains(&VariableCode::CDFLAG) {
            self.max_data_list[cd1_idx] = l1;
            self.max_data_list[cd2_idx] = l2;
        }

        changed_code.clear();
        Ok(())
    }

    fn load_data_to(
        &mut self,
        csv_path: &Path,
        table: CsvNameTable,
        load_price: bool,
        config: &Config,
        diag: &mut DiagnosticSink,
    ) -> Result<(), EmueraError> {
        if !csv_path.exists() {
            return Ok(());
        }
        let mut reader = EraStreamReader::open(csv_path, None, config.use_language, false)?;
        let lex_opts = LexOptions {
            system_allow_full_space: config.system_allow_full_space,
            ..LexOptions::default()
        };
        let target_idx = table as usize;
        let target_len = self.names[target_idx].len();
        let mut defined = HashSet::new();

        while let Some(st) = reader.read_enabled_line(false, None, &lex_opts)? {
            let pos = ScriptPosition::new(reader.filename(), reader.line_no());
            let line = st.substring_from_current();
            let tokens: Vec<&str> = line.split(',').collect();
            if tokens.len() < 2 {
                diag.warn("\",\"が必要です", Some(pos), WarningLevel::Warn);
                continue;
            }
            let Ok(index) = tokens[0].trim().parse::<i32>() else {
                diag.warn(
                    "一つ目の値を整数値に変換できません",
                    Some(pos),
                    WarningLevel::Warn,
                );
                continue;
            };
            if target_len == 0 {
                diag.warn(
                    "禁止設定された名前配列です",
                    Some(pos),
                    WarningLevel::Error,
                );
                break;
            }
            if index < 0 || (index as usize) >= target_len {
                diag.warn(
                    format!("{index}は配列の範囲外です"),
                    Some(pos),
                    WarningLevel::Warn,
                );
                continue;
            }
            let idx = index as usize;
            if !defined.insert(idx) {
                diag.warn(
                    format!("{index}番目の要素はすでに定義されています（新しい値で上書きします）"),
                    Some(pos.clone()),
                    WarningLevel::Warn,
                );
            }
            self.names[target_idx][idx] = Some(tokens[1].to_string());
            if load_price && tokens.len() >= 3 {
                match tokens[2].trim_end().trim_start().parse::<i64>() {
                    Ok(price) => self.item_price[idx] = price,
                    Err(_) => diag.warn("金額が読み取れません", Some(pos), WarningLevel::Warn),
                }
            }
        }
        Ok(())
    }

    fn load_var_ext(
        &mut self,
        csv_dir: &Path,
        config: &Config,
        diag: &mut DiagnosticSink,
    ) -> Result<(), EmueraError> {
        let mut files = discover_files(csv_dir, "CSV", Some("VarExt"), false, true)?;
        files.sort_by_cached_key(|(name, _)| (name.to_lowercase(), name.clone()));
        for (name, path) in files {
            let mut reader = EraStreamReader::open(&path, Some(&name), config.use_language, false)?;
            while let Some(line) = reader.read_line() {
                let line = line.trim_start_matches('\u{feff}').trim();
                if line.is_empty() || line.starts_with(';') {
                    continue;
                }
                let mut tokens = line.split(',').map(str::trim);
                let directive = tokens.next().unwrap_or_default();
                let ids = match directive.to_ascii_uppercase().as_str() {
                    "GLOBAL_MAPS" => &mut self.var_ext.global_maps,
                    "SAVE_MAPS" => &mut self.var_ext.save_maps,
                    "STATIC_MAPS" => &mut self.var_ext.static_maps,
                    "GLOBAL_XMLS" => &mut self.var_ext.global_xmls,
                    "SAVE_XMLS" => &mut self.var_ext.save_xmls,
                    "STATIC_XMLS" => &mut self.var_ext.static_xmls,
                    "GLOBAL_DTS" => &mut self.var_ext.global_dts,
                    "SAVE_DTS" => &mut self.var_ext.save_dts,
                    "STATIC_DTS" => &mut self.var_ext.static_dts,
                    _ => {
                        diag.warn(
                            format!("Unknown VarExt directive: {directive}"),
                            Some(ScriptPosition::new(reader.filename(), reader.line_no())),
                            WarningLevel::Warn,
                        );
                        continue;
                    }
                };
                for id in tokens.filter(|id| !id.is_empty()) {
                    if !ids.iter().any(|entry| entry == id) {
                        ids.push(id.to_owned());
                    }
                }
            }
        }
        Ok(())
    }

    fn load_character_data(
        &mut self,
        csv_dir: &Path,
        config: &Config,
        rename: Option<&RenameMap>,
        diag: &mut DiagnosticSink,
    ) -> Result<(), EmueraError> {
        if !csv_dir.is_dir() {
            return Ok(());
        }
        let csv_paths = discover_files(
            csv_dir,
            "CSV",
            Some("CHARA"),
            config.search_subdirectory,
            config.sort_with_filename,
        )?;
        // Opening and decoding the files takes most of the time on variants with thousands of
        // them (eraMegaten: 2298): do that on worker threads and parse them here in file order.
        let lang = config.use_language;
        let use_rename = rename.is_some_and(|map| !map.is_empty());
        let mut first_err = None;
        emuera_core::parallel::for_each_ordered(
            &csv_paths,
            |(rel_name, full_path)| EraStreamReader::open(full_path, Some(rel_name), lang, use_rename),
            |index, reader| {
                if first_err.is_none()
                    && let Err(e) = reader
                        .and_then(|reader| self.load_character_data_file(reader, &csv_paths[index].0, config, rename, diag))
                {
                    first_err = Some(e);
                }
            },
        );
        if let Some(e) = first_err {
            return Err(e);
        }

        if config.compati_callname {
            for tmpl in &mut self.character_templates {
                if tmpl.callname.as_deref().unwrap_or("").is_empty() {
                    tmpl.callname = tmpl.name.clone();
                }
            }
        }
        for tmpl in &mut self.character_templates {
            tmpl.set_sp_flag();
        }
        self.template_index = TemplateIndexCache::default();

        let mut normal_map: HashMap<i64, bool> = HashMap::new();
        let mut sp_map: HashMap<i64, bool> = HashMap::new();
        for tmpl in &self.character_templates {
            let map = if config.compati_sp_chara && tmpl.is_sp_chara {
                &mut sp_map
            } else {
                &mut normal_map
            };
            if let Some(&prev_is_sp) = map.get(&tmpl.no) {
                if !config.compati_sp_chara && tmpl.is_sp_chara != prev_is_sp {
                    diag.warn(
                        format!(
                            "番号{}のキャラが複数回定義されています(SPキャラとして定義するには互換性オプション「SPキャラを使用する」をONにしてください)",
                            tmpl.no
                        ),
                        None,
                        WarningLevel::Warn,
                    );
                } else {
                    diag.warn(
                        format!("番号{}のキャラが複数回定義されています", tmpl.no),
                        None,
                        WarningLevel::Warn,
                    );
                }
            } else {
                map.insert(tmpl.no, tmpl.is_sp_chara);
            }
        }
        Ok(())
    }

    fn load_character_data_file(
        &mut self,
        mut reader: EraStreamReader,
        csv_name: &str,
        config: &Config,
        rename: Option<&RenameMap>,
        diag: &mut DiagnosticSink,
    ) -> Result<(), EmueraError> {
        let lex_opts = LexOptions {
            system_allow_full_space: config.system_allow_full_space,
            ..LexOptions::default()
        };
        let mut tmpl: Option<CharacterTemplateBuilder> = None;

        while let Some((line_no, raw_line)) = reader.read_enabled_line_numbered(false, rename, &lex_opts)? {
            let line = skip_line_white_space(&raw_line, &lex_opts);
            let mut parts = line.split(',');
            let t0 = parts.next().unwrap_or("");
            let Some(t1) = parts.next() else {
                diag.warn(
                    "\",\"が必要です",
                    Some(ScriptPosition::new(csv_name, line_no)),
                    WarningLevel::Warn,
                );
                continue;
            };
            let t2 = parts.next();
            if t0.is_empty() {
                diag.warn(
                    "\",\"で始まっています",
                    Some(ScriptPosition::new(csv_name, line_no)),
                    WarningLevel::Warn,
                );
                continue;
            }
            let is_no = if config.ic_variable {
                t0.eq_ignore_ascii_case("NO") || t0 == "番号"
            } else {
                t0 == "NO" || t0 == "番号"
            };
            if is_no {
                if tmpl.is_some() {
                    diag.warn(
                        "番号が二重に定義されました",
                        Some(ScriptPosition::new(csv_name, line_no)),
                        WarningLevel::Warn,
                    );
                    continue;
                }
                let Ok(index) = t1.trim_end().trim_start().parse::<i64>() else {
                    diag.warn(
                        format!("{t1}を整数値に変換できません"),
                        Some(ScriptPosition::new(csv_name, line_no)),
                        WarningLevel::Warn,
                    );
                    continue;
                };
                let mut t = CharacterTemplateBuilder::new(index);
                if let Some(idx) = csv_name.as_bytes().windows(5).position(|w| w.eq_ignore_ascii_case(b"CHARA")) {
                    let rest = &csv_name[idx + 5..];
                    let end = rest.bytes().position(|b| !b.is_ascii_digit()).unwrap_or(rest.len());
                    t.csv_no = if end == 0 {
                        0
                    } else {
                        rest[..end].parse().unwrap_or(0)
                    };
                }
                tmpl = Some(t);
                continue;
            }
            let Some(ref mut t) = tmpl else {
                diag.warn(
                    "番号が定義される前に他のデータが始まりました",
                    Some(ScriptPosition::new(csv_name, line_no)),
                    WarningLevel::Warn,
                );
                continue;
            };
            self.apply_character_template_line(t, t0, t1, t2, csv_name, line_no, diag);
        }

        if let Some(t) = tmpl {
            self.character_templates.push(t.build());
            self.template_index = TemplateIndexCache::default();
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_character_template_line(
        &self,
        chara: &mut CharacterTemplateBuilder,
        t0: &str,
        t1: &str,
        t2: Option<&str>,
        csv_name: &str,
        line_no: i32,
        diag: &mut DiagnosticSink,
    ) {
        enum Target<'a> {
            Int {
                map: &'a mut IndexMapBuilder<i64>,
                length: usize,
                names: Option<&'a HashMap<String, usize>>,
                err_pos: &'static str,
            },
            Str {
                map: &'a mut IndexMapBuilder<Box<str>>,
                length: usize,
                names: Option<&'a HashMap<String, usize>>,
                err_pos: &'static str,
            },
        }

        let target = if t0.eq_ignore_ascii_case("NAME") || t0 == "名前" {
            chara.name = Some(Box::from(t1));
            return;
        } else if t0.eq_ignore_ascii_case("CALLNAME") || t0 == "呼び名" {
            chara.callname = Some(Box::from(t1));
            return;
        } else if t0.eq_ignore_ascii_case("NICKNAME") || t0 == "あだ名" {
            chara.nickname = Some(Box::from(t1));
            return;
        } else if t0.eq_ignore_ascii_case("MASTERNAME") || t0 == "主人の呼び方" {
            chara.mastername = Some(Box::from(t1));
            return;
        // Private mod v16: ISASSI / 助手 in Chara*.csv is silently ignored.
        } else if t0.eq_ignore_ascii_case("ISASSI") || t0 == "助手" {
            return;
        } else if t0.eq_ignore_ascii_case("MARK") || t0 == "刻印" {
            Target::Int {
                map: &mut chara.mark,
                length: self.character_int_array_length[VariableCode::MARK.slot_index()],
                names: Some(&self.name_to_int_dics[CsvNameTable::Mark as usize]),
                err_pos: "mark.csv",
            }
        } else if t0.eq_ignore_ascii_case("EXP") || t0 == "経験" {
            Target::Int {
                map: &mut chara.exp,
                length: self.character_int_array_length[VariableCode::EXP.slot_index()],
                names: Some(&self.name_to_int_dics[CsvNameTable::Exp as usize]),
                err_pos: "exp.csv",
            }
        } else if t0.eq_ignore_ascii_case("ABL") || t0 == "能力" {
            Target::Int {
                map: &mut chara.abl,
                length: self.character_int_array_length[VariableCode::ABL.slot_index()],
                names: Some(&self.name_to_int_dics[CsvNameTable::Abl as usize]),
                err_pos: "abl.csv",
            }
        } else if t0.eq_ignore_ascii_case("BASE") || t0 == "基礎" {
            Target::Int {
                map: &mut chara.maxbase,
                length: self.character_int_array_length[VariableCode::MAXBASE.slot_index()],
                names: Some(&self.name_to_int_dics[CsvNameTable::Base as usize]),
                err_pos: "base.csv",
            }
        } else if t0.eq_ignore_ascii_case("TALENT") || t0 == "素質" {
            Target::Int {
                map: &mut chara.talent,
                length: self.character_int_array_length[VariableCode::TALENT.slot_index()],
                names: Some(&self.name_to_int_dics[CsvNameTable::Talent as usize]),
                err_pos: "talent.csv",
            }
        } else if t0.eq_ignore_ascii_case("RELATION") || t0 == "相性" {
            Target::Int {
                map: &mut chara.relation,
                length: self.character_int_array_length[VariableCode::RELATION.slot_index()],
                names: None,
                err_pos: "",
            }
        } else if t0.eq_ignore_ascii_case("CFLAG") || t0 == "フラグ" {
            Target::Int {
                map: &mut chara.cflag,
                length: self.character_int_array_length[VariableCode::CFLAG.slot_index()],
                names: Some(&self.name_to_int_dics[CsvNameTable::Cflag as usize]),
                err_pos: "cflag.csv",
            }
        } else if t0.eq_ignore_ascii_case("EQUIP") || t0 == "装着物" {
            Target::Int {
                map: &mut chara.equip,
                length: self.character_int_array_length[VariableCode::EQUIP.slot_index()],
                names: Some(&self.name_to_int_dics[CsvNameTable::Equip as usize]),
                err_pos: "equip.csv",
            }
        } else if t0.eq_ignore_ascii_case("JUEL") || t0 == "珠" {
            Target::Int {
                map: &mut chara.juel,
                length: self.character_int_array_length[VariableCode::JUEL.slot_index()],
                names: Some(&self.name_to_int_dics[CsvNameTable::Palam as usize]),
                err_pos: "palam.csv",
            }
        } else if t0.eq_ignore_ascii_case("CSTR") {
            Target::Str {
                map: &mut chara.cstr,
                length: self.character_str_array_length[VariableCode::CSTR.slot_index()],
                names: Some(&self.name_to_int_dics[CsvNameTable::Cstr as usize]),
                err_pos: "cstr.csv",
            }
        } else {
            diag.warn(
                format!("\"{t0}\"は解釈できない識別子です"),
                Some(ScriptPosition::new(csv_name, line_no)),
                WarningLevel::Warn,
            );
            return;
        };

        let (length, names, err_pos) = match &target {
            Target::Int {
                length,
                names,
                err_pos,
                ..
            } => (*length, *names, *err_pos),
            Target::Str {
                length,
                names,
                err_pos,
                ..
            } => (*length, *names, *err_pos),
        };

        if length == 0 {
            diag.warn(
                format!("{}は禁止設定された変数です", t0.to_ascii_uppercase()),
                Some(ScriptPosition::new(csv_name, line_no)),
                WarningLevel::Error,
            );
            return;
        }

        let p1_opt = try_csv_int64(t1.trim_end());
        let mut index: Option<usize> = None;
        if let Some(p1) = p1_opt {
            if p1 < 0 || (p1 as usize) >= length {
                diag.warn(
                    format!("{p1}は配列の範囲外です"),
                    Some(ScriptPosition::new(csv_name, line_no)),
                    WarningLevel::Warn,
                );
                return;
            }
            index = Some(p1 as usize);
        } else if let Some(name_dic) = names {
            let Some(&resolved) = name_dic.get(t1) else {
                diag.warn(
                    format!("{err_pos}の中に\"{t1}\"の定義がありません"),
                    Some(ScriptPosition::new(csv_name, line_no)),
                    WarningLevel::Warn,
                );
                return;
            };
            if resolved >= length {
                diag.warn(
                    format!("\"{t1}\"は配列の範囲外です"),
                    Some(ScriptPosition::new(csv_name, line_no)),
                    WarningLevel::Warn,
                );
                return;
            }
            index = Some(resolved);
        }

        let Some(idx) = index else {
            if t1.is_empty() {
                diag.warn(
                    "二つ目の識別子がありません",
                    Some(ScriptPosition::new(csv_name, line_no)),
                    WarningLevel::Warn,
                );
            } else {
                diag.warn(
                    format!("\"{t1}\"は解釈できない識別子です"),
                    Some(ScriptPosition::new(csv_name, line_no)),
                    WarningLevel::Warn,
                );
            }
            return;
        };

        match target {
            Target::Str { map, .. } => {
                let val = if let Some(v) = t2 {
                    v
                } else {
                    diag.warn(
                        "三つ目の識別子がありません",
                        Some(ScriptPosition::new(csv_name, line_no)),
                        WarningLevel::Warn,
                    );
                    ""
                };
                if map.insert(idx, Box::from(val)) {
                    diag.warn(
                        format!(
                            "{}の{idx}番目の要素は既に定義されています(上書きします)",
                            t0.to_ascii_uppercase()
                        ),
                        Some(ScriptPosition::new(csv_name, line_no)),
                        WarningLevel::Warn,
                    );
                }
            }
            Target::Int { map, .. } => {
                let p2 = t2.and_then(try_csv_int64).unwrap_or(1);
                if map.insert(idx, p2) {
                    diag.warn(
                        format!(
                            "{}の{idx}番目の要素は既に定義されています(上書きします)",
                            t0.to_ascii_uppercase()
                        ),
                        Some(ScriptPosition::new(csv_name, line_no)),
                        WarningLevel::Warn,
                    );
                }
            }
        }
    }

    pub fn is_defined(&self, code: VariableCode, key: &str) -> bool {
        if key.is_empty() {
            return false;
        }
        if code == VariableCode::CDFLAG {
            return self.name_to_int_dics[CsvNameTable::Cdflag1 as usize].contains_key(key)
                || self.name_to_int_dics[CsvNameTable::Cdflag2 as usize].contains_key(key);
        }
        if matches!(
            code,
            VariableCode::RELATION
                | VariableCode::NAME
                | VariableCode::CALLNAME
                | VariableCode::NICKNAME
                | VariableCode::MASTERNAME
        ) {
            return self.relation_dic.contains_key(key);
        }
        self.keyword_table_for(code, -1)
            .ok()
            .is_some_and(|(dic, _)| dic.contains_key(key))
    }

    pub fn try_keyword_to_int(&self, code: VariableCode, key: &str, index: i32) -> Option<i64> {
        if key.is_empty() {
            return None;
        }
        if matches!(
            code,
            VariableCode::RELATION
                | VariableCode::NAME
                | VariableCode::CALLNAME
                | VariableCode::NICKNAME
                | VariableCode::MASTERNAME
        ) {
            if index >= 0 && code != VariableCode::RELATION {
                return None;
            }
            if index >= 0 && index != 1 {
                return None;
            }
            return self.relation_dic.get(key).copied();
        }
        self.keyword_table_for(code, index)
            .ok()
            .and_then(|(dic, _)| dic.get(key).map(|&v| v as i64))
    }

    pub fn keyword_to_int(
        &self,
        code: VariableCode,
        key: &str,
        index: i32,
    ) -> Result<i64, EmueraError> {
        if key.is_empty() {
            return Err(EmueraError::code("キーワードを空には出来ません"));
        }
        if matches!(
            code,
            VariableCode::RELATION
                | VariableCode::NAME
                | VariableCode::CALLNAME
                | VariableCode::NICKNAME
                | VariableCode::MASTERNAME
        ) {
            if index >= 0 {
                if code != VariableCode::RELATION {
                    return Err(EmueraError::code(format!(
                        "配列変数{}の要素を文字列で指定することはできません",
                        code.canonical_name()
                    )));
                }
                if index != 1 {
                    return Err(EmueraError::code(format!(
                        "配列変数{}の{}番目の要素を文字列で指定することはできません",
                        code.canonical_name(),
                        index + 1
                    )));
                }
            }
            return self.relation_dic.get(key).copied().ok_or_else(|| {
                EmueraError::code(format!("chara*.csvの中に\"{key}\"の定義がありません"))
            });
        }

        let (dic, err_pos) = self.keyword_table_for(code, index)?;
        dic.get(key)
            .map(|&v| v as i64)
            .ok_or_else(|| EmueraError::code(format!("{err_pos}の中に\"{key}\"の定義がありません")))
    }

    fn keyword_table_for(
        &self,
        code: VariableCode,
        index: i32,
    ) -> Result<(&HashMap<String, usize>, &'static str), EmueraError> {
        let (table, err_pos, allow_index): (CsvNameTable, &'static str, i32) = match code {
            VariableCode::ABL => (CsvNameTable::Abl, "abl.csv", 1),
            VariableCode::DAY => (CsvNameTable::Day, "day.csv", 0),
            VariableCode::TIME => (CsvNameTable::Time, "time.csv", 0),
            VariableCode::MONEY => (CsvNameTable::Money, "money.csv", 0),
            VariableCode::EXP => (CsvNameTable::Exp, "exp.csv", 1),
            VariableCode::TALENT => (CsvNameTable::Talent, "talent.csv", 1),
            VariableCode::UP | VariableCode::DOWN => (CsvNameTable::Palam, "palam.csv", 0),
            VariableCode::PALAM
            | VariableCode::JUEL
            | VariableCode::GOTJUEL
            | VariableCode::CUP
            | VariableCode::CDOWN => (CsvNameTable::Palam, "palam.csv", 1),
            VariableCode::TRAINNAME => (CsvNameTable::Train, "train.csv", 0),
            VariableCode::MARK => (CsvNameTable::Mark, "mark.csv", 1),
            VariableCode::ITEM | VariableCode::ITEMSALES | VariableCode::ITEMPRICE => {
                (CsvNameTable::Item, "Item.csv", 0)
            }
            VariableCode::LOSEBASE => (CsvNameTable::Base, "base.csv", 0),
            VariableCode::BASE | VariableCode::MAXBASE | VariableCode::DOWNBASE => {
                (CsvNameTable::Base, "base.csv", 1)
            }
            VariableCode::SOURCE => (CsvNameTable::Source, "source.csv", 1),
            VariableCode::EX | VariableCode::NOWEX => (CsvNameTable::Ex, "ex.csv", 1),
            VariableCode::EQUIP => (CsvNameTable::Equip, "equip.csv", 1),
            VariableCode::TEQUIP => (CsvNameTable::Tequip, "tequip.csv", 1),
            VariableCode::FLAG => (CsvNameTable::Flag, "flag.csv", 0),
            VariableCode::TFLAG => (CsvNameTable::Tflag, "tflag.csv", 0),
            VariableCode::CFLAG => (CsvNameTable::Cflag, "cflag.csv", 1),
            VariableCode::TCVAR => (CsvNameTable::Tcvar, "tcvar.csv", 1),
            VariableCode::CSTR => (CsvNameTable::Cstr, "cstr.csv", 1),
            VariableCode::STAIN => (CsvNameTable::Stain, "stain.csv", 1),
            VariableCode::CDFLAGNAME1 => (CsvNameTable::Cdflag1, "cdflag1.csv", 0),
            VariableCode::CDFLAGNAME2 => (CsvNameTable::Cdflag2, "cdflag2.csv", 0),
            VariableCode::CDFLAG => {
                return match index {
                    1 => Ok((
                        &self.name_to_int_dics[CsvNameTable::Cdflag1 as usize],
                        "cdflag1.csv",
                    )),
                    2 => Ok((
                        &self.name_to_int_dics[CsvNameTable::Cdflag2 as usize],
                        "cdflag2.csv",
                    )),
                    i if i >= 0 => Err(EmueraError::code(format!(
                        "配列変数CDFLAGの{}番目の要素を文字列で指定することはできません",
                        i + 1
                    ))),
                    _ => Err(EmueraError::code(
                        "CDFLAGの要素の取得にはCDFLAGNAME1又はCDFLAGNAME2を使用します",
                    )),
                };
            }
            VariableCode::STR => (CsvNameTable::StrName, "strname.csv", 0),
            VariableCode::TSTR => (CsvNameTable::TstrName, "tstr.csv", 0),
            VariableCode::SAVESTR => (CsvNameTable::SaveStrName, "savestr.csv", 0),
            VariableCode::GLOBAL => (CsvNameTable::Global, "global.csv", 0),
            VariableCode::GLOBALS => (CsvNameTable::Globals, "globals.csv", 0),
            _ => {
                return Err(EmueraError::code(format!(
                    "配列変数{}の要素を文字列で指定することはできません",
                    code.canonical_name()
                )));
            }
        };

        if index >= 0 && index != allow_index {
            return Err(EmueraError::code(format!(
                "配列変数{}の{}番目の要素を文字列で指定することはできません",
                code.canonical_name(),
                index + 1
            )));
        }
        Ok((&self.name_to_int_dics[table as usize], err_pos))
    }

    pub fn get_character_template(&self, no: i64) -> Option<&CharacterTemplate> {
        self.character_templates.iter().find(|c| c.no == no)
    }

    pub fn get_character_template_use_sp(
        &self,
        no: i64,
        sp: bool,
        compati_sp_chara: bool,
    ) -> Option<&CharacterTemplate> {
        // 以前は呼び出しのたびに全テンプレートを線形探索していた (CSVTALENT 等で数千件 × 数百万回)。
        let index = self.template_index.0.get_or_init(|| {
            let mut m: HashMap<i64, Vec<usize>> = HashMap::new();
            for (i, c) in self.character_templates.iter().enumerate() {
                m.entry(c.no).or_default().push(i);
            }
            m
        });
        index
            .get(&no)?
            .iter()
            .map(|&i| &self.character_templates[i])
            .find(|c| !compati_sp_chara || c.is_sp_chara == sp)
    }

    pub fn get_character_template_from_csv_no(&self, csv_no: i64) -> Option<&CharacterTemplate> {
        self.character_templates.iter().find(|c| c.csv_no == csv_no)
    }
}

impl Default for ConstantData {
    fn default() -> Self {
        Self::new()
    }
}

fn normalize_erd(name: &str, ic_variable: bool) -> String {
    if ic_variable {
        name.to_ascii_uppercase()
    } else {
        name.to_string()
    }
}

fn read_indexed_names(
    path: &Path,
    target_len: usize,
    forbid_empty: bool,
    config: &Config,
    diag: &mut DiagnosticSink,
    mut insert: impl FnMut(usize, &str, ScriptPosition, &mut DiagnosticSink) -> Result<(), EmueraError>,
) -> Result<(), EmueraError> {
    let mut reader = EraStreamReader::open(path, None, config.use_language, false)?;
    let lex_opts = LexOptions {
        system_allow_full_space: config.system_allow_full_space,
        ..LexOptions::default()
    };
    while let Some(line) = reader.read_enabled_line(false, None, &lex_opts)? {
        let pos = ScriptPosition::new(reader.filename(), reader.line_no());
        let line = line.substring_from_current();
        let mut tokens = line.split(',');
        let index = tokens.next().unwrap_or_default();
        let Some(name) = tokens.next() else {
            diag.warn(r#"","が必要です"#, Some(pos), WarningLevel::Warn);
            continue;
        };
        let Ok(index) = index.trim().parse::<i32>() else {
            diag.warn("一つ目の値を整数値に変換できません", Some(pos), WarningLevel::Warn);
            continue;
        };
        if forbid_empty && target_len == 0 {
            diag.warn("禁止設定された名前配列です", Some(pos), WarningLevel::Warn);
            break;
        }
        if index < 0 || index as usize >= target_len {
            diag.warn(format!("{index}は配列の範囲外です"), Some(pos), WarningLevel::Warn);
            continue;
        }
        let name = name.trim();
        if !name.is_empty() {
            insert(index as usize, name, pos, diag)?;
        }
    }
    Ok(())
}

fn try_csv_int64(raw: &str) -> Option<i64> {
    // Plain decimal digits (nearly every CSV value) parse directly; a radix prefix or an exponent
    // goes through the lexer. Like the lexer, anything after the number is ignored.
    let (sign, unsigned) = match raw.as_bytes().first()? {
        b'-' => (-1i64, &raw[1..]),
        b'+' => (1, &raw[1..]),
        _ => (1, raw),
    };
    let digits = unsigned.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 {
        return None;
    }
    let next = unsigned.as_bytes().get(digits);
    let radix_prefix = digits == 1 && unsigned.starts_with('0') && matches!(next, Some(b'x' | b'X' | b'b' | b'B'));
    if !radix_prefix && !matches!(next, Some(b'e' | b'E' | b'p' | b'P')) {
        return unsigned[..digits].parse::<i64>().ok().map(|v| v.wrapping_mul(sign));
    }
    let mut st = StringStream::new(raw);
    let mut sign = 1i64;
    if st.current() == '+' {
        st.shift_next();
    } else if st.current() == '-' {
        sign = -1;
        st.shift_next();
    }
    if !st.current().is_ascii_digit() {
        return None;
    }
    LexicalAnalyzer::read_int64(&mut st, false)
        .ok()
        .map(|v| v.wrapping_mul(sign))
}


#[cfg(test)]
mod var_ext_tests {
    use super::*;

    #[test]
    fn csv_integers_parse_like_the_lexer() {
        fn by_lexer(raw: &str) -> Option<i64> {
            let mut st = StringStream::new(raw);
            let mut sign = 1i64;
            if st.current() == '+' {
                st.shift_next();
            } else if st.current() == '-' {
                sign = -1;
                st.shift_next();
            }
            if !st.current().is_ascii_digit() {
                return None;
            }
            LexicalAnalyzer::read_int64(&mut st, false).ok().map(|v| v.wrapping_mul(sign))
        }
        for raw in [
            "", "+", "-", "0", "7", "-12", "+34", "0012", "12abc", "5 ", "12 34", "1e3", "2E2", "3p2", "5e",
            "0x1F", "-0x10", "0b101", "0b102", "00x5", "0e5", "9223372036854775807", "9223372036854775808",
            "-9223372036854775808", "99999999999999999999", "１２", "12３", "x12", " 12", "-+1", "1.5",
        ] {
            assert_eq!(try_csv_int64(raw), by_lexer(raw), "{raw:?}");
        }
    }

    #[test]
    fn loads_optional_sorted_varext_files() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target")
            .join(format!("varext-test-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let config = Config::default();
        let mut diagnostics = DiagnosticSink::default();
        let constants = ConstantData::load_data(&root.join("missing"), &config, &mut diagnostics)
            .unwrap();
        assert_eq!(constants.var_ext, VarExtConfig::default());
        std::fs::write(root.join("VarExtZ.csv"), "global_maps, Z, first, FIRST\n").unwrap();
        std::fs::write(root.join("Other.csv"), "GLOBAL_MAPS, ignored\n").unwrap();
        std::fs::write(
            root.join("varextA.CSV"),
            "\u{feff} ; comment\r\n\r\n global_maps, first, , second\n\
             SAVE_MAPS, slot\nSTATIC_MAPS, cache\nGLOBAL_XMLS, xml\nSAVE_XMLS, slot\n\
             STATIC_XMLS, cache\nGLOBAL_DTS, DT_TEST\nSAVE_DTS, slot\nSTATIC_DTS, cache\nUNKNOWN, ignored",
        )
        .unwrap();
        let constants = ConstantData::load_data(&root, &config, &mut diagnostics).unwrap();
        for name in ["VarExtZ.csv", "Other.csv", "varextA.CSV"] {
            std::fs::remove_file(root.join(name)).unwrap();
        }
        std::fs::remove_dir(&root).unwrap();
        let cfg = constants.var_ext;
        assert_eq!(cfg.global_maps, ["first", "second", "Z", "FIRST"]);
        assert!(!cfg.is_global_map("First"));
        assert!(cfg.is_global_map(" first "));
        assert!(cfg.is_save_map("slot") && cfg.is_static_map("cache"));
        assert!(cfg.is_global_xml("xml") && cfg.is_save_xml("slot") && cfg.is_static_xml("cache"));
        assert!(cfg.is_global_dt("DT_TEST") && cfg.is_save_dt("slot") && cfg.is_static_dt("cache"));
        assert_eq!(diagnostics.warnings().len(), 1);
        assert!(diagnostics.warnings()[0].message.contains("UNKNOWN"));
    }

    #[test]
    fn loads_character_csv_with_optional_rename_expansion() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target")
            .join(format!("chara-rename-test-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("ABL.CSV"), "0,スキル1\n").unwrap();
        std::fs::write(root.join("_Rename.csv"), "401,スキル:ディア\n").unwrap();
        std::fs::write(
            root.join("Chara0.csv"),
            "番号,0\n名前,ピクシー\n能力,0,[[スキル:ディア]]\n",
        )
        .unwrap();

        let config = Config::default();
        let mut diag = DiagnosticSink::default();
        let rename = RenameMap::load_from_file(&root.join("_Rename.csv"), config.use_language).unwrap();

        let without_rename = ConstantData::load_data(&root, &config, &mut diag).unwrap();
        assert_eq!(without_rename.character_templates[0].abl.get(&0), Some(&1));

        let with_rename = ConstantData::load_data_with_rename(&root, &config, Some(&rename), &mut diag).unwrap();
        assert_eq!(with_rename.character_templates[0].abl.get(&0), Some(&401));

        std::fs::remove_dir_all(&root).unwrap();
    }
}

/// [`ConstantData::template_index`] の中身。比較・複製では空として扱う (内容は character_templates から再構築できる)。
#[derive(Debug, Default)]
pub struct TemplateIndexCache(std::sync::OnceLock<HashMap<i64, Vec<usize>>>);

impl Clone for TemplateIndexCache {
    fn clone(&self) -> Self {
        Self::default()
    }
}

#[cfg(test)]
mod compact_template_tests {
    use super::*;

    #[test]
    fn character_template_size_and_compact_map() {
        assert!(
            std::mem::size_of::<CharacterTemplate>() <= 256,
            "CharacterTemplate size {} exceeded 256 bytes",
            std::mem::size_of::<CharacterTemplate>()
        );

        let empty = CompactIndexMap::<i64>::new();
        assert!(empty.is_empty());
        assert_eq!(empty.get(&0), None);
        assert_eq!(empty.iter().count(), 0);

        let mut builder = IndexMapBuilder::default();
        assert!(!builder.insert(0, 10));
        assert!(!builder.insert(5, 50));
        assert!(!builder.insert(2, 20)); // out-of-order insert
        assert!(builder.insert(5, 99)); // duplicate overwrite (last-wins)
        assert!(builder.insert(0, 11)); // overwrite first element

        let map = builder.finish();
        assert_eq!(map.len(), 3);
        assert_eq!(map.get(&0), Some(&11));
        assert_eq!(map.get(&2), Some(&20));
        assert_eq!(map.get(&5), Some(&99));
        assert_eq!(map.get(&3), None);
        let collected: Vec<(usize, i64)> = map.iter().map(|(k, &v)| (k, v)).collect();
        assert_eq!(collected, vec![(0, 11), (2, 20), (5, 99)]);
    }
}
