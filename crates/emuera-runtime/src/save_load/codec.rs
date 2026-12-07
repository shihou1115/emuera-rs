use super::*;

// ---------------------------------------------------------------------------------------------
// whole-file encoders / decoders
// ---------------------------------------------------------------------------------------------

pub(super) fn binary_reader<'a>(
    bytes: &'a [u8],
    decompressed: &'a mut Vec<u8>,
) -> Result<Option<BinReader<'a>>, EmueraError> {
    if !bytes.starts_with(&BD_HEADER_ZIP.to_le_bytes()) {
        return BinReader::create(bytes);
    }
    if bytes.len() < 16 {
        return Err(file_err(MSG_BROKEN));
    }
    let mut header = BinReader { buf: bytes, pos: 8 };
    if header.u32()? != BD_VERSION_1808 || header.u32()? != 0 {
        return Err(file_err(MSG_BROKEN));
    }
    GzDecoder::new(&bytes[header.pos..])
        .take((MAX_DECOMPRESSED + 1) as u64)
        .read_to_end(decompressed)?;
    if decompressed.len() > MAX_DECOMPRESSED {
        return Err(file_err("Compressed save exceeds 256 MiB"));
    }
    Ok(Some(BinReader { buf: decompressed, pos: 0 }))
}

pub(super) fn write_em_section(
    w: &mut BinWriter,
    cfg: &VarExtConfig,
    ext: &EmExtData,
    global: bool,
) -> Result<(), EmueraError> {
    let (maps, xmls, tables) = if global {
        (&cfg.global_maps, &cfg.global_xmls, &cfg.global_dts)
    } else {
        (&cfg.save_maps, &cfg.save_xmls, &cfg.save_dts)
    };
    for id in maps {
        if let Some(map) = ext.maps.get(id) {
            w.u8(T_EM_MAP);
            w.string(id);
            w.i32(i32::try_from(map.len()).map_err(|_| file_err("EM map has too many entries"))?);
            for key in map.keys() {
                w.string(&key);
                w.string(map.get(&key).expect("existing map key"));
            }
        }
    }
    for id in xmls {
        if let Some(doc) = ext.xmls.get(id) {
            w.u8(T_EM_XML);
            w.string(id);
            w.string(&doc.outer_xml((0, None)));
        }
    }
    for id in tables {
        if let Some(table) = ext.data_tables.get(id) {
            let (schema, data) = table.to_xml_pair();
            w.u8(T_EM_DT);
            w.string(id);
            w.string(&schema);
            w.string(&data);
        }
    }
    // Emuera's SaveToStreamBinary writes this EOF even when the section is empty
    // (`SaveEMDataToStreamBinary` then `WriteEOF`), so the files stay byte-identical.
    w.u8(T_EOF);
    Ok(())
}

pub(super) fn read_em_section(
    r: &mut BinReader<'_>,
    cfg: &VarExtConfig,
    ext: &mut EmExtData,
    global: bool,
) -> Result<(), EmueraError> {
    while r.remaining() > 0 {
        match r.u8()? {
            T_EOF => break,
            T_EM_MAP => {
                let id = r.string()?;
                let count = usize::try_from(r.i32()?).map_err(|_| file_err(MSG_BROKEN))?;
                if count > r.remaining() / 2 {
                    return Err(file_err(MSG_BROKEN));
                }
                // Grow only as records are decoded, without preallocating from the file count.
                let mut map = EmMap::new();
                for _ in 0..count {
                    map.set(r.string()?, r.string()?);
                }
                if if global { cfg.is_global_map(&id) } else { cfg.is_save_map(&id) } {
                    ext.maps.insert(id, map);
                }
            }
            T_EM_XML => {
                let id = r.string()?;
                let xml = r.string()?;
                if if global { cfg.is_global_xml(&id) } else { cfg.is_save_xml(&id) } {
                    let doc = EmXmlDoc::parse(&xml).map_err(|e| file_err(e.to_string()))?;
                    ext.xmls.insert(id, doc);
                }
            }
            T_EM_DT => {
                let id = r.string()?;
                let schema = r.string()?;
                let data = r.string()?;
                if if global { cfg.is_global_dt(&id) } else { cfg.is_save_dt(&id) } {
                    let table = EmDataTable::from_xml_pair(&id, &schema, &data)
                        .map_err(|e| file_err(e.to_string()))?;
                    ext.data_tables.insert(id, table);
                }
            }
            _ => return Err(file_err(MSG_BROKEN)),
        }
    }
    Ok(())
}

pub(super) fn encode_normal_binary(
    vars: &VariableData,
    text: &str,
    config: &Config,
    constant: &ConstantData,
) -> Result<Vec<u8>, EmueraError> {
    let gb = &vars.game_base;
    let mut w = BinWriter::new();
    w.header();
    w.file_type(EraSaveFileType::Normal);
    w.int64(gb.unique_code);
    w.int64(gb.version);
    w.string(text);
    w.int64(vars.characters.len() as i64);
    for ch in &vars.characters {
        write_chara_binary(&mut w, ch, vars);
    }
    for (key, v) in collect_vars(vars, false) {
        w.with_key(&key, &v);
    }
    w.u8(T_EOF);
    write_em_section(&mut w, &constant.var_ext, &vars.em_ext, false)?;
    w.finish(config)
}

pub(super) fn encode_normal_text(vars: &VariableData, text: &str, config: &Config) -> Vec<u8> {
    let gb = &vars.game_base;
    let mut w = TextWriter::new();
    w.int(gb.unique_code);
    w.int(gb.version);
    w.string_value(text);
    w.int(vars.characters.len() as i64);
    for ch in &vars.characters {
        text_write_chara_legacy(&mut w, ch);
    }
    text_write_vars_legacy(&mut w, vars);
    w.line(EMU_1808_START);
    for ch in &vars.characters {
        text_write_chara_ext(&mut w, ch);
    }
    text_write_vars_ext(&mut w, vars);
    encode_text_file(&w.out, config)
}

pub(super) fn encode_text_file(text: &str, config: &Config) -> Vec<u8> {
    if config.system_save_in_utf8 {
        let mut out = vec![0xEF, 0xBB, 0xBF];
        out.extend_from_slice(text.as_bytes());
        out
    } else {
        encode_era_str(text, false, UseLanguage::Japanese)
    }
}

pub(super) fn check_header_game(gb: &GameBase, unique: i64, version: i64) -> Result<(), EmueraError> {
    if !gb.unique_code_equal_to(unique) {
        return Err(file_err(MSG_OTHER_GAME));
    }
    if !gb.check_version(version) {
        return Err(file_err(MSG_VERSION));
    }
    Ok(())
}

pub(super) fn reset_for_load(
    vars: &mut VariableData,
    constant: &ConstantData,
    replace: &ReplaceConfig,
    version: i64,
    text: String,
) {
    vars.reset_to_default(constant, replace);
    vars.reset_local();
    vars.last_load_version = version;
    vars.last_load_text = text;
}

pub(super) fn decode_normal_binary(
    r: &mut BinReader<'_>,
    replace: &ReplaceConfig,
    constant: &ConstantData,
    idents: &IdentifierDictionary,
    vars: &mut VariableData,
) -> Result<(), EmueraError> {
    vars.em_ext.prepare_for_load_save(&constant.var_ext);
    if r.file_type()? != EraSaveFileType::Normal {
        return Err(file_err(MSG_BROKEN));
    }
    let unique = r.i64()?;
    let version = r.i64()?;
    check_header_game(&vars.game_base, unique, version)?;
    let text = r.string()?;
    reset_for_load(vars, constant, replace, version, text);
    let n = usize::try_from(r.i64()?).map_err(|_| file_err("バイナリデータの異常"))?;
    if n > r.remaining() {
        return Err(file_err("バイナリデータの異常"));
    }
    vars.characters.clear();
    for _ in 0..n {
        let mut ch = CharacterData::empty(constant, &vars.user_def_chara_defs);
        load_chara_binary(r, idents, &mut ch)?;
        vars.characters.push(ch);
    }
    while load_variable_binary(r, idents, vars, false)? {}
    read_em_section(r, &constant.var_ext, &mut vars.em_ext, false)
}

pub(super) fn decode_normal_text(
    r: &mut TextReader,
    replace: &ReplaceConfig,
    constant: &ConstantData,
    vars: &mut VariableData,
) -> Result<(), EmueraError> {
    let unique = r.read_i64()?;
    let version = r.read_i64()?;
    check_header_game(&vars.game_base, unique, version)?;
    let text = r.read_string()?;
    reset_for_load(vars, constant, replace, version, text);
    vars.em_ext.prepare_for_load_save(&constant.var_ext);
    let n = usize::try_from(r.read_i64()?).map_err(|_| file_err("数値として認識できません"))?;
    if n > r.lines.len().saturating_sub(r.pos) {
        return Err(eof_err());
    }
    vars.characters.clear();
    for _ in 0..n {
        let mut ch = CharacterData::empty(constant, &vars.user_def_chara_defs);
        text_read_chara_legacy(r, &mut ch)?;
        vars.characters.push(ch);
    }
    text_read_vars_legacy(r, vars)?;
    if r.seek_emu_start() {
        let old = r.emu_version < 1803;
        for ch in vars.characters.iter_mut().take(n) {
            text_read_chara_ext(r, ch, old)?;
        }
        text_read_vars_ext(r, vars)?;
    }
    Ok(())
}
