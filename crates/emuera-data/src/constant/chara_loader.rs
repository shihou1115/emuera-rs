use crate::var_code::{
    VariableCode,
};
use emuera_core::stream::skip_line_white_space;
use emuera_core::{
    Config, DiagnosticSink, EmueraError, EraStreamReader, LexOptions, RenameMap, ScriptPosition, WarningLevel, discover_files,
};
use std::collections::{HashMap};
use std::path::Path;
use super::*;

impl ConstantData {
    pub(super) fn load_character_data(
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

    pub(super) fn load_character_data_file(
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
    pub(super) fn apply_character_template_line(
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
}
