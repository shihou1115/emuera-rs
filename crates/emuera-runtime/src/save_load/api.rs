use super::*;

// ---------------------------------------------------------------------------------------------
// public save / load API
// ---------------------------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
pub fn save_to(
    base_dir: &Path,
    slot: i64,
    message: &str,
    config: &Config,
    constant: &ConstantData,
    vars: &VariableData,
) -> Result<(), EmueraError> {
    let path = save_file_path(base_dir, config, slot)?;
    let bytes = if config.system_save_in_binary {
        encode_normal_binary(vars, message, config, constant)?
    } else {
        encode_normal_text(vars, message, config)
    };
    ensure_dir(&resolve_sav_dir(base_dir, config))?;
    atomic_write(&path, &bytes)?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub fn load_from(
    base_dir: &Path,
    slot: i64,
    config: &Config,
    replace: &ReplaceConfig,
    constant: &ConstantData,
    idents: &IdentifierDictionary,
    vars: &mut VariableData,
) -> Result<(), EmueraError> {
    let path = save_file_path(base_dir, config, slot)?;
    if !path.is_file() {
        return Err(EmueraError::exe("存在しないパスを呼び出した"));
    }
    let bytes = std::fs::read(&path)?;
    let mut staging = vars.clone();
    let mut decompressed = Vec::new();
    if let Some(mut r) = binary_reader(&bytes, &mut decompressed)? {
        decode_normal_binary(&mut r, replace, constant, idents, &mut staging)?;
    } else {
        let mut r = TextReader::new(&bytes, config);
        decode_normal_text(&mut r, replace, constant, &mut staging)?;
    }
    *vars = staging;
    vars.last_load_no = slot;
    Ok(())
}

pub fn del_data(base_dir: &Path, slot: i64, config: &Config) -> Result<(), EmueraError> {
    let path = save_file_path(base_dir, config, slot)?;
    if !path.is_file() {
        return Ok(());
    }
    let meta = std::fs::metadata(&path)?;
    if meta.permissions().readonly() {
        return Err(EmueraError::code(format!(
            "指定されたファイル\"{}\"は読み込み専用のため削除できません",
            path.display()
        )));
    }
    std::fs::remove_file(path)?;
    Ok(())
}

pub fn save_global(
    base_dir: &Path,
    config: &Config,
    constant: &ConstantData,
    vars: &VariableData,
) -> Result<(), EmueraError> {
    let gb = &vars.game_base;
    let bytes = if config.system_save_in_binary {
        let mut w = BinWriter::new();
        w.header();
        w.file_type(EraSaveFileType::Global);
        w.int64(gb.unique_code);
        w.int64(gb.version);
        w.string("");
        for (key, v) in collect_vars(vars, true) {
            w.with_key(&key, &v);
        }
        w.u8(T_EOF);
        write_em_section(&mut w, &constant.var_ext, &vars.em_ext, true)?;
        w.finish(config)?
    } else {
        let mut w = TextWriter::new();
        w.int(gb.unique_code);
        w.int(gb.version);
        w.int_array(&vars.data_integer_array[VariableCode::GLOBAL.slot_index()]);
        w.str_array(&vars.data_string_array[VariableCode::GLOBALS.slot_index()]);
        w.line(EMU_1808_START);
        text_write_user_vars(&mut w, vars, true);
        encode_text_file(&w.out, config)
    };
    let write = || -> Result<(), EmueraError> {
        ensure_dir(&resolve_sav_dir(base_dir, config))?;
        atomic_write(&global_path(base_dir, config), &bytes)?;
        Ok(())
    };
    write().map_err(|_| EmueraError::code("グローバルデータの保存中にエラーが発生しました"))
}

pub fn load_global(
    base_dir: &Path,
    config: &Config,
    constant: &ConstantData,
    idents: &IdentifierDictionary,
    vars: &mut VariableData,
) -> Result<bool, EmueraError> {
    let path = global_path(base_dir, config);
    if !path.is_file() {
        return Ok(false);
    }
    let Ok(bytes) = std::fs::read(&path) else {
        return Ok(false);
    };
    let mut staging = vars.clone();
    let outcome: Result<bool, EmueraError> = (|| {
        let mut decompressed = Vec::new();
        if let Some(mut r) = binary_reader(&bytes, &mut decompressed)? {
            if r.file_type()? != EraSaveFileType::Global {
                return Ok(false);
            }
            let unique = r.i64()?;
            if !staging.game_base.unique_code_equal_to(unique) {
                return Ok(false);
            }
            let version = r.i64()?;
            if !staging.game_base.check_version(version) {
                return Ok(false);
            }
            r.string()?;
            staging.em_ext.clear_global_before_load(&constant.var_ext);
            while load_variable_binary(&mut r, idents, &mut staging, true)? {}
            read_em_section(&mut r, &constant.var_ext, &mut staging.em_ext, true)?;
        } else {
            let mut r = TextReader::new(&bytes, config);
            let unique = r.read_i64()?;
            if !staging.game_base.unique_code_equal_to(unique) {
                return Ok(false);
            }
            let version = r.read_i64()?;
            if !staging.game_base.check_version(version) {
                return Ok(false);
            }
            r.read_i64_array(&mut staging.data_integer_array[VariableCode::GLOBAL.slot_index()])?;
            r.read_str_array(&mut staging.data_string_array[VariableCode::GLOBALS.slot_index()])?;
            if r.seek_emu_start() {
                text_read_user_vars(&mut r, &mut staging, true)?;
            }
        }
        Ok(true)
    })();
    if matches!(outcome, Ok(true)) {
        *vars = staging;
        return Ok(true);
    }
    Ok(false)
}

pub fn save_chara(
    base_dir: &Path,
    file: &str,
    desc: &str,
    charas: &[usize],
    config: &Config,
    vars: &VariableData,
) -> Result<(), EmueraError> {
    let path = chara_path(base_dir, file)?;
    let gb = &vars.game_base;
    let mut w = BinWriter::new();
    w.header();
    w.file_type(EraSaveFileType::Chara);
    w.int64(gb.unique_code);
    w.int64(gb.version);
    w.string(desc);
    w.int64(charas.len() as i64);
    for &i in charas {
        let ch = vars
            .characters
            .get(i)
            .ok_or_else(|| EmueraError::code("存在しない登録キャラクタを参照しようとしました"))?;
        write_chara_binary(&mut w, ch, vars);
    }
    w.u8(T_EOF);
    ensure_dir(&resolve_dat_dir(base_dir))
        .map_err(|_| EmueraError::code("datフォルダーの作成に失敗しました"))?;
    let bytes = w.finish(config)?;
    atomic_write(&path, &bytes)?;
    Ok(())
}

pub fn load_chara(
    base_dir: &Path,
    file: &str,
    _config: &Config,
    constant: &ConstantData,
    idents: &IdentifierDictionary,
    vars: &mut VariableData,
) -> Result<bool, EmueraError> {
    let Ok(path) = chara_path(base_dir, file) else {
        return Ok(false);
    };
    if !path.is_file() {
        return Ok(false);
    }
    let bytes = std::fs::read(&path)?;
    let mut decompressed = Vec::new();
    let Some(mut r) = binary_reader(&bytes, &mut decompressed)? else {
        return Ok(false);
    };
    if r.file_type()? != EraSaveFileType::Chara {
        return Ok(false);
    }
    let unique = r.i64()?;
    if !vars.game_base.unique_code_equal_to(unique) {
        return Ok(false);
    }
    let version = r.i64()?;
    if !vars.game_base.check_version(version) {
        return Ok(false);
    }
    r.string()?;
    let n = usize::try_from(r.i64()?).map_err(|_| file_err("バイナリデータの異常"))?;
    if n > r.remaining() {
        return Err(file_err("バイナリデータの異常"));
    }
    let mut added = Vec::new();
    for _ in 0..n {
        let mut ch = CharacterData::empty(constant, &vars.user_def_chara_defs);
        load_chara_binary(&mut r, idents, &mut ch)?;
        added.push(ch);
    }
    vars.characters.extend(added);
    Ok(true)
}

/// Case-insensitive `*` / `?` wildcard match.
pub(super) fn wildcard_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.to_lowercase().chars().collect();
    let t: Vec<char> = text.to_lowercase().chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let mut star: Option<(usize, usize)> = None;
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some((pi, ti));
            pi += 1;
        } else if let Some((sp, st)) = star {
            pi = sp + 1;
            ti = st + 1;
            star = Some((sp, st + 1));
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

/// `GetDatFiles`: matching `.dat` stems under `dat/`.
pub fn get_dat_files(
    base_dir: &Path,
    is_chara: bool,
    pattern: &str,
) -> Result<Vec<String>, EmueraError> {
    if pattern.contains(['/', '\\', ':', '"', '<', '>', '|'])
        || pattern.chars().any(|ch| ch < '\x20')
    {
        return Err(EmueraError::code(format!("不正なファイル名です: {pattern}")));
    }
    let dir = resolve_dat_dir(base_dir);
    let mut files = Vec::new();
    if !dir.is_dir() {
        return Ok(files);
    }
    let prefix = if is_chara { "chara_" } else { "var_" };
    for entry in std::fs::read_dir(&dir)? {
        let entry = entry?;
        if !entry.file_type()?.is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(dot) = name.len().checked_sub(4) else {
            continue;
        };
        if !name.is_char_boundary(dot) || !name[dot..].eq_ignore_ascii_case(".dat") {
            continue;
        }
        let stem = &name[..dot];
        if stem.len() < prefix.len()
            || !stem.is_char_boundary(prefix.len())
            || !stem[..prefix.len()].eq_ignore_ascii_case(prefix)
        {
            continue;
        }
        let rest = &stem[prefix.len()..];
        if rest.is_empty() || !wildcard_match(pattern, rest) {
            continue;
        }
        files.push(rest.to_string());
    }
    files.sort();
    Ok(files)
}

/// `CheckDatFilename`: rejects invalid path characters.
pub fn check_dat_filename(name: &str) -> Result<(), EmueraError> {
    if name.is_empty()
        || name.contains(['/', '\\', ':', '"', '<', '>', '|', '*', '?'])
        || name.chars().any(|ch| ch < '\x20')
    {
        return Err(EmueraError::code(format!("不正なファイル名です: {name}")));
    }
    Ok(())
}
