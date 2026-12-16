use crate::var_code::{
    COUNT_CHARACTER_INTEGER_ARRAY, COUNT_CHARACTER_INTEGER_ARRAY_2D, COUNT_CHARACTER_STRING_ARRAY, COUNT_CHARACTER_STRING_ARRAY_2D, COUNT_CSV_STRING_ARRAY_1D, COUNT_INTEGER_ARRAY, COUNT_INTEGER_ARRAY_2D, COUNT_INTEGER_ARRAY_3D, COUNT_STRING_ARRAY, COUNT_STRING_ARRAY_2D, COUNT_STRING_ARRAY_3D, VariableCode,
};
use emuera_core::{
    Config, DiagnosticSink, EmueraError, RenameMap, WarningLevel, discover_files,
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap};
use std::path::Path;
use super::*;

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

    pub(super) fn keyword_table_for(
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
