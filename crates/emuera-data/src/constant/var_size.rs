use crate::var_code::{
    COUNT_CSV_STRING_ARRAY_1D, VariableCode,
};
use emuera_core::{
    Config, DiagnosticSink, EmueraError, EraStreamReader, LexOptions, LexicalAnalyzer, ScriptPosition, StringStream, WarningLevel, discover_files,
};
use std::collections::{HashSet};
use std::path::Path;
use super::*;

impl ConstantData {
    pub(super) fn load_variable_size_data(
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

    pub(super) fn change_variable_size_data(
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

    pub(super) fn sync_pair(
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

    pub(super) fn decide_actual_array_size(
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

    pub(super) fn load_data_to(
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

    pub(super) fn load_var_ext(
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
}

pub(super) fn normalize_erd(name: &str, ic_variable: bool) -> String {
    if ic_variable {
        name.to_ascii_uppercase()
    } else {
        name.to_string()
    }
}

pub(super) fn read_indexed_names(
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

pub(super) fn try_csv_int64(raw: &str) -> Option<i64> {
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
