//! Save/load of `.sav` and `.dat` data (`EraBinaryDataReader/Writer.cs`, `EraDataStream.cs`,
//! `VariableEvaluator.cs`).
//!
//! Two on-disk formats are supported:
//!
//! * the Emuera binary 1808 format (`EraBinaryDataWriter` / `EraBinaryDataReader`): a PNG-like
//!   header, UTF-16LE length-prefixed strings, byte-packed integers and zero-run compressed
//!   arrays, written when `Config::system_save_in_binary` is set (and always for `.dat` files);
//! * the legacy eramaker/Emuera text format (`EraDataReader` / `EraDataWriter`), line oriented,
//!   with the `__EMUERA_1808_STRAT__` extension section.
//!
//! Reading auto-detects the format from the header. Every path is built from
//! `resolve_sav_dir(base_dir, config)` / `resolve_dat_dir(base_dir)`, never from anything else.
//!
//! Deliberate hardening vs. C# reference: corrupt headers/counts (odd UTF-16 byte lengths,
//! negative run/character counts, invalid `.dat` characters) are rejected rather than clamped,
//! loads stage into a clone so failed loads never partially mutate live state, and non-`SAVEDATA`
//! keys in binary files are discarded.

use emuera_core::{
    Config, EmueraError, ReplaceConfig, UseLanguage, decode_era_bytes, encode_era_str,
};
use emuera_data::constant::VarExtConfig;
use emuera_data::em_ext::{EmDataTable, EmExtData, EmMap, EmXmlDoc};
use emuera_data::var_code::{
    COUNT_SAVE_CHARACTER_INTEGER, COUNT_SAVE_CHARACTER_INTEGER_ARRAY, COUNT_SAVE_CHARACTER_STRING,
    COUNT_SAVE_CHARACTER_STRING_ARRAY, COUNT_SAVE_INTEGER, COUNT_SAVE_INTEGER_ARRAY,
    COUNT_SAVE_STRING, COUNT_SAVE_STRING_ARRAY,
};
use emuera_data::{
    Array2D, Array3D, CharacterData, ConstantData, GameBase, UserDefCharaArray, UserDefinedVarDef,
    UserDefinedVarStorage, VariableCode, VariableData, ZeroDefault, ext_save_codes,
};
use emuera_script::{IdentifierDictionary, ResolvedVariable};
use serde::{Deserialize, Serialize};
use flate2::{Compression, read::GzDecoder, write::GzEncoder};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

mod binary;
mod vars;
mod text;
mod codec;
mod check;
mod api;

use self::binary::*;
use self::vars::*;
use self::text::*;
use self::codec::*;
#[cfg(test)]
use self::check::error_message;
pub use self::check::{check_data, check_chara_data};
pub use self::api::{save_to, load_from, del_data, save_global, load_global, save_chara, load_chara, get_dat_files, check_dat_filename};

/// Validity of a save slot (`EraDataState`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EraDataState {
    Ok,
    FileNotFound,
    GameCodeMismatch,
    VersionMismatch,
    InvalidFile,
}

/// Probe result for one slot (`EraDataResult`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EraDataResult {
    pub state: EraDataState,
    pub data_message: String,
}

/// File kind in the save stream header (`EraSaveFileType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EraSaveFileType {
    Normal,
    Global,
    Var,
    Chara,
}

impl EraSaveFileType {
    fn from_byte(b: u8) -> Option<Self> {
        match b {
            0 => Some(Self::Normal),
            1 => Some(Self::Global),
            2 => Some(Self::Var),
            3 => Some(Self::Chara),
            _ => None,
        }
    }

    fn to_byte(self) -> u8 {
        match self {
            Self::Normal => 0,
            Self::Global => 1,
            Self::Var => 2,
            Self::Chara => 3,
        }
    }
}

pub fn resolve_sav_dir(base_dir: &Path, config: &Config) -> PathBuf {
    if config.use_save_folder {
        emuera_core::ci_join(base_dir, "sav")
    } else {
        base_dir.to_path_buf()
    }
}

pub fn resolve_dat_dir(base_dir: &Path) -> PathBuf {
    emuera_core::ci_join(base_dir, "dat")
}

fn file_err(message: impl Into<String>) -> EmueraError {
    EmueraError::File {
        message: message.into(),
    }
}

fn eof_err() -> EmueraError {
    file_err("予期しないセーブデータの終端です")
}

const MSG_OTHER_GAME: &str = "異なるゲームのセーブデータです";
const MSG_VERSION: &str = "セーブデータのバーションが異なります";
const MSG_BROKEN: &str = "セーブデータが壊れています";
const MSG_READ_ERROR: &str = "読み込み中にエラーが発生しました";

// ---------------------------------------------------------------------------------------------
// paths
// ---------------------------------------------------------------------------------------------

fn slot_file_name(slot: i64) -> Result<String, EmueraError> {
    if !(0..=i64::from(i32::MAX)).contains(&slot) {
        return Err(EmueraError::code(format!(
            "セーブデータ番号({slot})が範囲外です"
        )));
    }
    Ok(format!("save{slot:02}.sav"))
}

pub fn save_file_path(base_dir: &Path, config: &Config, slot: i64) -> Result<PathBuf, EmueraError> {
    Ok(resolve_sav_dir(base_dir, config).join(slot_file_name(slot)?))
}

fn global_path(base_dir: &Path, config: &Config) -> PathBuf {
    resolve_sav_dir(base_dir, config).join("global.sav")
}

fn chara_path(base_dir: &Path, name: &str) -> Result<PathBuf, EmueraError> {
    check_dat_filename(name)?;
    Ok(resolve_dat_dir(base_dir).join(format!("chara_{name}.dat")))
}

fn ensure_dir(dir: &Path) -> Result<(), EmueraError> {
    if !dir.is_dir() {
        std::fs::create_dir_all(dir)?;
    }
    Ok(())
}

fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), EmueraError> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("save");
    let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp_path = parent.join(format!(".{file_name}.tmp.{}.{seq}", std::process::id()));
    let write_res = (|| -> std::io::Result<()> {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp_path)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        Ok(())
    })();
    if let Err(err) = write_res {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(err.into());
    }
    // `rename` replaces an existing destination on every platform (Windows: `MoveFileExW` with
    // `MOVEFILE_REPLACE_EXISTING`). On Windows it can transiently fail with a sharing violation
    // while an antivirus/indexer briefly holds the old `.sav`, so retry a few times first.
    let mut attempt = 0;
    loop {
        match std::fs::rename(&tmp_path, path) {
            Ok(()) => return Ok(()),
            Err(err) if attempt < 4 && err.kind() == std::io::ErrorKind::PermissionDenied => {
                attempt += 1;
                std::thread::sleep(std::time::Duration::from_millis(25 * attempt));
            }
            Err(err) => {
                let _ = std::fs::remove_file(&tmp_path);
                return Err(err.into());
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// binary format constants
// ---------------------------------------------------------------------------------------------

const BD_HEADER_ZIP: u64 = 0x0A50_495A_4152_4589;
const MAX_DECOMPRESSED: usize = 256 * 1024 * 1024;
const T_EM_MAP: u8 = 0x20;
const T_EM_XML: u8 = 0x21;
const T_EM_DT: u8 = 0x22;
const BD_HEADER: u64 = 0x0A1A_0A0D_4152_4589;
const BD_VERSION_1808: u32 = 1808;

const T_INT: u8 = 0x00;
const T_INT_ARRAY: u8 = 0x01;
const T_INT_ARRAY_2D: u8 = 0x02;
const T_INT_ARRAY_3D: u8 = 0x03;
const T_STR: u8 = 0x10;
const T_STR_ARRAY: u8 = 0x11;
const T_STR_ARRAY_2D: u8 = 0x12;
const T_STR_ARRAY_3D: u8 = 0x13;
const T_SEPARATOR: u8 = 0xFD;
const T_EOC: u8 = 0xFE;
const T_EOF: u8 = 0xFF;

const EB_BYTE: u8 = 0xCF;
const EB_INT16: u8 = 0xD0;
const EB_INT32: u8 = 0xD1;
const EB_INT64: u8 = 0xD2;
const EB_STRING: u8 = 0xD8;
const EB_EOA1: u8 = 0xE0;
const EB_EOA2: u8 = 0xE1;
const EB_ZERO: u8 = 0xF0;
const EB_ZEROA1: u8 = 0xF1;
const EB_ZEROA2: u8 = 0xF2;
const EB_EOD: u8 = 0xFF;

#[cfg(test)]
mod tests {
    use super::*;
    use emuera_data::{UserDefScope, UserDefinedVarDef};

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos());
            let p = std::env::temp_dir().join(format!(
                "emuera_rs_save_{tag}_{}_{nanos}",
                std::process::id()
            ));
            std::fs::create_dir_all(&p).unwrap();
            Self(p)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn atomic_write_replaces_existing_file_and_leaves_no_temp() {
        let dir = TempDir::new("atomic");
        let path = dir.0.join("save00.sav");
        atomic_write(&path, b"first").unwrap();
        // Replacing an existing destination must work on Windows (MoveFileEx REPLACE_EXISTING).
        atomic_write(&path, b"second, longer").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"second, longer");
        let names: Vec<_> = std::fs::read_dir(&dir.0)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        assert_eq!(names, ["save00.sav"]);
        // A missing parent directory is an error and must not leave anything behind.
        assert!(atomic_write(&dir.0.join("missing").join("x.sav"), b"x").is_err());
    }

    #[test]
    fn zipped_binary_roundtrip_and_header() {
        for zip in [false, true] {
            let dir = TempDir::new("zip");
            let mut w = make_world(true, true);
            fill(&mut w);
            w.config.zip_save_data = zip;
            w.constant.var_ext.save_maps.push("saved".into());
            w.constant.var_ext.global_maps.push("global".into());
            for id in ["saved", "global", "ignored"] {
                w.vars.em_ext.maps.entry(id.into()).or_default().set("key".into(), id.into());
            }
            save_to(&dir.0, 0, "memo", &w.config, &w.constant, &w.vars).unwrap();
            save_global(&dir.0, &w.config, &w.constant, &w.vars).unwrap();
            save_chara(&dir.0, "party", "party", &[0], &w.config, &w.vars).unwrap();
            let path = save_file_path(&dir.0, &w.config, 0).unwrap();
            let bytes = std::fs::read(&path).unwrap();
            if zip {
                assert_eq!(&bytes[..18], b"\x89ERAZIP\n\x10\x07\0\0\0\0\0\0\x1f\x8b");
            } else {
                assert_eq!(&bytes[..8], &BD_HEADER.to_le_bytes());
            }
            assert_eq!(check_data(&dir.0, 0, &w.config, &w.vars).state, EraDataState::Ok);
            let mut target = make_world(true, true);
            target.constant.var_ext = w.constant.var_ext.clone();
            assert_eq!(check_chara_data(&dir.0, "party", &target.config, &target.vars).state, EraDataState::Ok);
            assert!(load_chara(&dir.0, "party", &target.config, &target.constant, &target.idents, &mut target.vars).unwrap());
            load_from(&dir.0, 0, &target.config, &target.replace, &target.constant, &target.idents, &mut target.vars).unwrap();
            assert_same_core(&w.vars, &target.vars, true);
            assert_eq!(target.vars.em_ext.maps.len(), 1);
            assert_eq!(target.vars.em_ext.maps["saved"].get("key"), Some("saved"));
            assert!(load_global(&dir.0, &target.config, &target.constant, &target.idents, &mut target.vars).unwrap());
            assert_eq!(target.vars.em_ext.maps.len(), 2);
            assert_eq!(target.vars.em_ext.maps["global"].get("key"), Some("global"));
        }
    }

    #[test]
    fn em_section_order_filter_and_invalid_counts() {
        let mut cfg = VarExtConfig {
            save_maps: vec!["ignored".into(), "kept".into(), "absent".into()],
            save_xmls: vec!["xml".into()],
            save_dts: vec!["table".into()],
            ..VarExtConfig::default()
        };
        let mut ext = EmExtData::default();
        ext.maps.entry("ignored".into()).or_default();
        ext.maps.entry("kept".into()).or_default().set("キー".into(), "値".into());
        ext.maps.entry("unregistered".into()).or_default();
        ext.xmls.insert("xml".into(), EmXmlDoc::parse("<r><x/></r>").unwrap());
        use emuera_data::em_ext::datatable::{DtCell, DtColumnType};
        let mut table = EmDataTable::new("table");
        table.add_column("number", DtColumnType::Int16).unwrap();
        table.add_column("text", DtColumnType::Str).unwrap();
        table.add_row(&[
            ("number".into(), Some(DtCell::Int(42))),
            ("text".into(), Some(DtCell::Str("<&>".into()))),
        ]).unwrap();
        ext.data_tables.insert("table".into(), table);

        let mut w = BinWriter::new();
        w.u8(T_EOF);
        write_em_section(&mut w, &cfg, &EmExtData::default(), false).unwrap();
        assert_eq!(w.buf, [T_EOF, T_EOF], "an empty EM section still ends with EOF, as in Emuera");
        write_em_section(&mut w, &cfg, &ext, false).unwrap();
        assert_eq!(w.buf[2], T_EM_MAP);
        cfg.save_maps.remove(0);
        let mut restored = EmExtData::default();
        let mut reader = BinReader { buf: &w.buf, pos: 2 };
        read_em_section(&mut reader, &cfg, &mut restored, false).unwrap();
        assert_eq!(reader.remaining(), 0);
        assert_eq!(restored.maps.len(), 1);
        assert_eq!(restored.maps["kept"], ext.maps["kept"]);
        assert_eq!(restored.xmls["xml"].outer_xml((0, None)), ext.xmls["xml"].outer_xml((0, None)));
        assert_eq!(restored.data_tables["table"].to_xml_pair(), ext.data_tables["table"].to_xml_pair());

        for count in [-1, i32::MAX] {
            let mut w = BinWriter::new();
            w.u8(T_EM_MAP);
            w.string("kept");
            w.i32(count);
            assert!(read_em_section(&mut BinReader { buf: &w.buf, pos: 0 }, &cfg, &mut restored, false).is_err());
        }
    }

    #[test]
    fn invalid_and_oversized_gzip_are_rejected() {
        let mut w = BinWriter::new();
        w.header();
        w.u8(T_EOF);
        let config = Config { system_save_in_binary: true, zip_save_data: true, ..Config::default() };
        let valid = w.finish(&config).unwrap();
        let mut corrupt = valid.clone();
        corrupt[18] = 0;
        assert!(binary_reader(&corrupt, &mut Vec::new()).is_err());
        assert!(binary_reader(&valid[..valid.len() - 1], &mut Vec::new()).is_err());

        let mut encoder = GzEncoder::new(valid[..16].to_vec(), Compression::fast());
        std::io::copy(&mut std::io::repeat(0).take((MAX_DECOMPRESSED + 1) as u64), &mut encoder).unwrap();
        let oversized = encoder.finish().unwrap();
        assert!(binary_reader(&oversized, &mut Vec::new()).is_err());
    }

    struct World {
        config: Config,
        replace: ReplaceConfig,
        constant: ConstantData,
        idents: IdentifierDictionary,
        vars: VariableData,
    }

    fn user_def(name: &str, is_str: bool, global: bool, chara: bool, lengths: &[usize]) -> UserDefinedVarDef {
        UserDefinedVarDef {
            name: name.to_string(),
            is_str,
            is_savedata: true,
            is_global: global,
            is_const: false,
            is_ref: false,
            chara_data: chara,
            scope: if global { UserDefScope::Global } else { UserDefScope::Static },
            lengths: lengths.to_vec(),
            default_int: Vec::new(),
            default_str: Vec::new(),
        }
    }

    fn make_world(binary: bool, utf8: bool) -> World {
        let config = Config {
            system_save_in_binary: binary,
            system_save_in_utf8: utf8,
            use_save_folder: true,
            ..Config::default()
        };
        let replace = ReplaceConfig::default();
        let constant = ConstantData::new();
        let gb = GameBase {
            unique_code: 4242,
            version: 1001,
            version_defined: true,
            ..GameBase::default()
        };
        let mut vars = VariableData::new(gb, &constant, &replace);
        let mut idents = IdentifierDictionary::new(&config, &constant);
        idents
            .add_user_var(user_def("UGLOBAL", false, true, false, &[4]), &mut vars)
            .unwrap();
        idents
            .add_user_var(user_def("USTATIC", false, false, false, &[3, 3]), &mut vars)
            .unwrap();
        idents
            .add_user_var(user_def("USTATICS", true, false, false, &[3]), &mut vars)
            .unwrap();
        idents
            .add_user_var(user_def("UCHARA", false, false, true, &[5]), &mut vars)
            .unwrap();
        World {
            config,
            replace,
            constant,
            idents,
            vars,
        }
    }

    fn fill(w: &mut World) {
        let (c, r) = (&w.constant, &w.replace);
        let v = &mut w.vars;
        v.set_money(123_456_789_012);
        v.set_target(-77);
        v.int_1d_mut(VariableCode::FLAG)[0] = 5;
        v.int_1d_mut(VariableCode::FLAG)[3] = 300;
        v.int_1d_mut(VariableCode::FLAG)[40] = -70_000;
        v.int_1d_mut(VariableCode::GLOBAL)[1] = 9;
        v.str_1d_mut(VariableCode::SAVESTR)[2] = Some("セーブ文字列♥".to_string());
        v.str_1d_mut(VariableCode::GLOBALS)[0] = Some("glob".to_string());
        if let Some(x) = v.data_integer_array_2d[VariableCode::DA.slot_index()].get_mut(2, 3) {
            *x = 42;
        }
        if let Some(UserDefinedVarStorage::Int1D(a)) = v.user_def_storage.get_mut("UGLOBAL") {
            a[2] = 77;
        }
        if let Some(UserDefinedVarStorage::Int2D(a)) = v.user_def_storage.get_mut("USTATIC") {
            a.set(1, 1, -5);
        }
        if let Some(UserDefinedVarStorage::Str1D(a)) = v.user_def_storage.get_mut("USTATICS") {
            a[1] = Some("ユーザー".to_string());
        }
        for i in 0..3 {
            let idx = v.add_pseudo_character(c, r);
            let ch = &mut v.characters[idx];
            ch.data_integer[VariableCode::NO.slot_index()] = 100 + i as i64;
            ch.data_string[VariableCode::NAME.slot_index()] = Some(format!("キャラ{i}"));
            ch.data_string[VariableCode::CALLNAME.slot_index()] = Some(format!("call{i}"));
            ch.data_integer_array[VariableCode::CFLAG.slot_index()][i] = 1000 + i as i64;
            ch.data_integer_array[VariableCode::CFLAG.slot_index()][500] = 31;
            ch.data_integer_array[VariableCode::TALENT.slot_index()][7] = 1;
            if let Some(UserDefCharaArray::Int1D(a)) = ch.user_def_vars.first_mut() {
                a[1] = 2000 + i as i64;
            }
        }
    }

    fn assert_same_core(a: &VariableData, b: &VariableData, binary: bool) {
        assert_eq!(a.money(), b.money());
        assert_eq!(a.target(), b.target());
        assert_eq!(a.int_1d(VariableCode::FLAG), b.int_1d(VariableCode::FLAG));
        assert_eq!(a.str_1d(VariableCode::SAVESTR), b.str_1d(VariableCode::SAVESTR));
        // GLOBAL data lives in global.sav only, so a normal save must not carry it.
        assert_eq!(b.int_1d(VariableCode::GLOBAL)[1], 0);
        assert_eq!(
            a.data_integer_array_2d[VariableCode::DA.slot_index()],
            b.data_integer_array_2d[VariableCode::DA.slot_index()]
        );
        for name in ["USTATIC", "USTATICS"] {
            assert_eq!(a.user_def_storage.get(name), b.user_def_storage.get(name));
        }
        assert_eq!(b.user_def_storage.get("UGLOBAL"), Some(&UserDefinedVarStorage::Int1D(vec![0; 4])));
        assert_eq!(a.characters.len(), b.characters.len());
        for (ca, cb) in a.characters.iter().zip(&b.characters) {
            assert_eq!(ca.data_integer, cb.data_integer);
            assert_eq!(ca.data_string, cb.data_string);
            for (i, (x, y)) in ca.data_integer_array.iter().zip(&cb.data_integer_array).enumerate() {
                assert_eq!(x, y, "chara int array slot {i}");
            }
            for (i, (x, y)) in ca.data_string_array.iter().zip(&cb.data_string_array).enumerate() {
                assert_eq!(x, y, "chara str array slot {i}");
            }
            assert_eq!(ca.data_integer_array_2d, cb.data_integer_array_2d);
            if binary {
                // the legacy text format has no slot for #DIM CHARADATA variables
                assert_eq!(ca.user_def_vars, cb.user_def_vars);
            }
        }
    }

    fn roundtrip(binary: bool, utf8: bool) {
        let dir = TempDir::new(if binary { "bin" } else { "txt" });
        let mut w = make_world(binary, utf8);
        fill(&mut w);

        // slot save / check / load
        save_to(&dir.0, 3, "memo 日本語", &w.config, &w.constant, &w.vars).unwrap();
        assert!(dir.0.join("sav").join("save03.sav").is_file());
        let chk = check_data(&dir.0, 3, &w.config, &w.vars);
        assert_eq!(chk.state, EraDataState::Ok);
        assert_eq!(chk.data_message, "memo 日本語");
        assert_eq!(check_data(&dir.0, 4, &w.config, &w.vars).state, EraDataState::FileNotFound);

        let mut other = make_world(binary, utf8);
        other.vars.set_money(1);
        load_from(
            &dir.0,
            3,
            &other.config,
            &other.replace,
            &other.constant,
            &other.idents,
            &mut other.vars,
        )
        .unwrap();
        assert_same_core(&w.vars, &other.vars, binary);
        assert_eq!(other.vars.last_load_no, 3);
        assert_eq!(other.vars.last_load_text, "memo 日本語");
        assert_eq!(other.vars.last_load_version, 1001);

        // wrong game
        let mut wrong = make_world(binary, utf8);
        wrong.vars.game_base.unique_code = 1;
        assert_eq!(
            check_data(&dir.0, 3, &wrong.config, &wrong.vars).state,
            EraDataState::GameCodeMismatch
        );
        assert!(
            load_from(
                &dir.0, 3, &wrong.config, &wrong.replace, &wrong.constant, &wrong.idents,
                &mut wrong.vars
            )
            .is_err()
        );

        // global
        save_global(&dir.0, &w.config, &w.constant, &w.vars).unwrap();
        assert!(dir.0.join("sav").join("global.sav").is_file());
        let mut g = make_world(binary, utf8);
        assert!(load_global(&dir.0, &g.config, &g.constant, &g.idents, &mut g.vars).unwrap());
        assert_eq!(g.vars.int_1d(VariableCode::GLOBAL), w.vars.int_1d(VariableCode::GLOBAL));
        assert_eq!(g.vars.str_1d(VariableCode::GLOBALS), w.vars.str_1d(VariableCode::GLOBALS));
        assert_eq!(g.vars.user_def_storage.get("UGLOBAL"), w.vars.user_def_storage.get("UGLOBAL"));
        // non-global data untouched
        assert_eq!(g.vars.money(), 0);

        // delete
        del_data(&dir.0, 3, &w.config).unwrap();
        assert_eq!(check_data(&dir.0, 3, &w.config, &w.vars).state, EraDataState::FileNotFound);
        del_data(&dir.0, 3, &w.config).unwrap();
    }

    #[test]
    fn binary_character_defaults_stay_lazy_and_match_dense_encoding() {
        let world = make_world(true, false);
        let empty = || CharacterData::empty(&world.constant, &world.vars.user_def_chara_defs);
        let ints = VariableCode::CFLAG.slot_index();
        let strs = VariableCode::CSTR.slot_index();
        let lazy = CharacterData::empty(&world.constant, &[]);
        let dense = CharacterData::empty(&world.constant, &[]);
        for _ in dense.data_integer_array.iter() {}
        for _ in dense.data_string_array.iter() {}
        let encode = |ch: &CharacterData| {
            let mut writer = BinWriter::new();
            write_chara_binary(&mut writer, ch, &world.vars);
            writer.buf
        };
        let bytes = encode(&lazy);
        assert_eq!(bytes, encode(&dense));
        let mut loaded = empty();
        let mut reader = BinReader { buf: &bytes, pos: 0 };
        load_chara_binary(&mut reader, &world.idents, &mut loaded).unwrap();
        for ch in [&lazy, &loaded] {
            assert!(ch.data_integer_array.unallocated_len_1d(ints).is_some());
            assert!(ch.data_string_array.unallocated_len_1d(strs).is_some());
        }

        // A default array following another value for the same key must clear it.
        let mut w = BinWriter::new();
        w.with_key("CFLAG", &SaveVal::I1(&[42]));
        w.default_arr1_with_key("CFLAG", true, 1);
        w.u8(T_EOC);
        let mut r = BinReader { buf: &w.buf, pos: 0 };
        load_chara_binary(&mut r, &world.idents, &mut loaded).unwrap();
        assert_eq!(loaded.data_integer_array[ints][0], 0);
    }

    #[test]
    fn binary_compact_character_resaves_identically() {
        let world = make_world(true, false);
        let empty = || CharacterData::empty(&world.constant, &world.vars.user_def_chara_defs);
        let encode = |ch: &CharacterData| {
            let mut writer = BinWriter::new();
            write_chara_binary(&mut writer, ch, &world.vars);
            writer.buf
        };
        let slot = VariableCode::CFLAG.slot_index();
        let mut dense = empty();
        dense.data_integer_array[slot][3] = -42;
        let _ = &dense.user_def_vars[0];
        let bytes = encode(&dense);
        let mut loaded = empty();
        let mut reader = BinReader { buf: &bytes, pos: 0 };
        load_chara_binary(&mut reader, &world.idents, &mut loaded).unwrap();
        assert_eq!(encode(&loaded), bytes);
        assert_eq!(loaded.user_def_vars.unallocated_len_1d(0), Some(5));
        assert_eq!(loaded.data_integer_array.compact_prefix(slot).unwrap().0, &[0, 0, 0, -42]);
    }

    #[test]
    fn binary_default_global_stays_lazy() {
        let mut world = make_world(true, false);
        let encode = |vars: &VariableData| {
            let mut writer = BinWriter::new();
            write_vars_binary(&mut writer, vars, true);
            writer.u8(T_EOF);
            writer.buf
        };
        let bytes = encode(&world.vars);
        let mut reader = BinReader { buf: &bytes, pos: 0 };
        while load_variable_binary(&mut reader, &world.idents, &mut world.vars, true).unwrap() {}
        assert_eq!(world.vars.user_def_storage.untouched_default_len(u32::MAX, "UGLOBAL", false), Some(4));
        let _ = world.vars.user_def_storage.get("UGLOBAL");
        assert_eq!(encode(&world.vars), bytes);
    }

    #[test]
    fn binary_roundtrip() {
        roundtrip(true, false);
    }

    #[test]
    fn text_roundtrip_sjis_and_utf8() {
        roundtrip(false, true);
        // Shift-JIS cannot hold the heart mark, so use a Latin-only fixture for that encoding.
        let dir = TempDir::new("sjis");
        let mut w = make_world(false, false);
        w.vars.set_money(55);
        w.vars.int_1d_mut(VariableCode::FLAG)[2] = 8;
        w.vars.str_1d_mut(VariableCode::SAVESTR)[1] = Some("セーブ".to_string());
        save_to(&dir.0, 0, "日本語", &w.config, &w.constant, &w.vars).unwrap();
        let mut o = make_world(false, false);
        load_from(&dir.0, 0, &o.config, &o.replace, &o.constant, &o.idents, &mut o.vars).unwrap();
        assert_eq!(o.vars.money(), 55);
        assert_eq!(o.vars.int_1d(VariableCode::FLAG)[2], 8);
        assert_eq!(o.vars.str_1d(VariableCode::SAVESTR)[1].as_deref(), Some("セーブ"));
        assert_eq!(o.vars.last_load_text, "日本語");
    }

    #[test]
    fn chara_dat_roundtrip_and_listing() {
        let dir = TempDir::new("chara");
        let mut w = make_world(true, false);
        fill(&mut w);
        save_chara(&dir.0, "party1", "my party", &[0, 2], &w.config, &w.vars).unwrap();
        save_chara(&dir.0, "party2", "x", &[1], &w.config, &w.vars).unwrap();
        assert!(dir.0.join("dat").join("chara_party1.dat").is_file());

        let chk = check_chara_data(&dir.0, "party1", &w.config, &w.vars);
        assert_eq!(chk.state, EraDataState::Ok);
        assert_eq!(chk.data_message, "my party");
        assert_eq!(
            check_chara_data(&dir.0, "nope", &w.config, &w.vars).state,
            EraDataState::FileNotFound
        );
        assert_eq!(
            check_chara_data(&dir.0, "..\\x", &w.config, &w.vars).state,
            EraDataState::FileNotFound
        );

        let mut o = make_world(true, false);
        assert!(load_chara(&dir.0, "party1", &o.config, &o.constant, &o.idents, &mut o.vars).unwrap());
        assert_eq!(o.vars.characters.len(), 2);
        assert_eq!(o.vars.characters[0], w.vars.characters[0]);
        assert_eq!(o.vars.characters[1], w.vars.characters[2]);
        assert!(!load_chara(&dir.0, "missing", &o.config, &o.constant, &o.idents, &mut o.vars).unwrap());

        assert_eq!(get_dat_files(&dir.0, true, "*").unwrap(), vec!["party1", "party2"]);
        assert_eq!(get_dat_files(&dir.0, true, "party?").unwrap(), vec!["party1", "party2"]);
        assert_eq!(get_dat_files(&dir.0, true, "party1").unwrap(), vec!["party1"]);
        assert!(get_dat_files(&dir.0, false, "*").unwrap().is_empty());
        assert!(get_dat_files(&dir.0, true, "../*").is_err());
        assert!(save_chara(&dir.0, "a/b", "x", &[0], &w.config, &w.vars).is_err());
    }

    #[test]
    fn corrupt_files_are_reported() {
        let dir = TempDir::new("corrupt");
        let w = make_world(true, false);
        let sav = dir.0.join("sav");
        std::fs::create_dir_all(&sav).unwrap();
        std::fs::write(sav.join("save01.sav"), b"garbage").unwrap();
        assert_eq!(check_data(&dir.0, 1, &w.config, &w.vars).state, EraDataState::InvalidFile);
        // truncated binary file
        save_to(&dir.0, 2, "t", &w.config, &w.constant, &w.vars).unwrap();
        let p = sav.join("save02.sav");
        let bytes = std::fs::read(&p).unwrap();
        std::fs::write(&p, &bytes[..bytes.len() - 3]).unwrap();
        let mut o = make_world(true, false);
        assert!(load_from(&dir.0, 2, &o.config, &o.replace, &o.constant, &o.idents, &mut o.vars).is_err());
        // negative slots never touch the file system
        assert!(save_to(&dir.0, -1, "t", &w.config, &w.constant, &w.vars).is_err());
    }

    #[test]
    fn binary_array_encoding_roundtrip() {
        let mut w = BinWriter::new();
        let one: Vec<i64> = vec![0, 0, 5, 0, 300, -70_000, 1 << 40, 0, 0];
        w.arr1(&one);
        let two: Vec<i64> = vec![0, 0, 0, 0, 0, 0, 1, 0, 2, 0, 0, 0, 0, 0, 0];
        w.arr2(5, 3, &two);
        let three: Vec<i64> = (0..24).map(|i| if i == 13 || i == 20 { i + 1 } else { 0 }).collect();
        w.arr3(2, 3, 4, &three);
        let strs: Vec<Option<String>> = vec![None, Some("あ".into()), None, None, Some("b".into()), None];
        w.arr1(&strs);
        w.string("終わり");
        let mut r = BinReader { buf: &w.buf, pos: 0 };
        let mut one_out = [0; 9];
        let mut two_out = Array2D::new(5, 3, 0i64);
        let mut three_out = Array3D::new(2, 3, 4, 0i64);
        let mut strs_out = [const { None }; 6];
        r.read_arr1(Some(&mut one_out)).unwrap();
        r.read_arr2(Some(&mut two_out)).unwrap();
        r.read_arr3(Some(&mut three_out)).unwrap();
        r.read_arr1(Some(&mut strs_out)).unwrap();
        assert_eq!(one_out.as_slice(), one);
        assert_eq!(two_out.as_raw_slice(), two);
        assert_eq!(three_out.as_raw_slice(), three);
        assert_eq!(strs_out.as_slice(), strs);
        assert_eq!(r.string().unwrap(), "終わり");
    }


    #[test]
    fn csharp_1808_wire_bytes() {
        let golden = [
            0x89, 0x45, 0x52, 0x41, 0x0d, 0x0a, 0x1a, 0x0a,
            0x10, 0x07, 0, 0, 0, 0, 0, 0,
            3, 4, 0x42, 0x30, 0x41, 0,
            0, 207, 0xd0, 208, 0, 0xd0, 255, 255,
            0xd0, 0, 128, 0xd0, 255, 127,
            0xd1, 0, 0, 0, 128, 0xd1, 255, 255, 255, 127,
            0xd2, 0, 0, 0, 0, 0, 0, 0, 128,
            0xd2, 255, 255, 255, 255, 255, 255, 255, 127,
            3, 0, 0, 0, 0xf0, 1, 5, 0xff,
            2, 0, 0, 0, 2, 0, 0, 0, 0xf1, 1, 0xf0, 1, 6, 0xe0, 0xff,
            2, 0, 0, 0, 2, 0, 0, 0, 2, 0, 0, 0,
            0xf2, 1, 0xf1, 1, 0xf0, 1, 7, 0xe0, 0xe1, 0xff,
            // 128 UTF-16LE bytes, with a two-byte 7-bit length.
            0x80, 0x01,
        ];
        let golden: Vec<u8> = golden.into_iter().chain([0x41, 0].repeat(64)).collect();
        let values = [
            0, 207, 208, -1, i64::from(i16::MIN), i64::from(i16::MAX),
            i64::from(i32::MIN), i64::from(i32::MAX), i64::MIN, i64::MAX,
        ];
        let mut w = BinWriter::new();
        w.header();
        w.file_type(EraSaveFileType::Chara);
        w.string("あA");
        for v in values {
            w.m_int(v);
        }
        w.arr1(&[0, 5, 0]);
        w.arr2(2, 2, &[0, 0, 0, 6]);
        w.arr3(2, 2, 2, &[0, 0, 0, 0, 0, 0, 0, 7]);
        w.string(&"A".repeat(64));
        assert_eq!(w.buf, golden);

        let mut r = BinReader::create(&golden).unwrap().unwrap();
        assert_eq!(r.file_type().unwrap(), EraSaveFileType::Chara);
        assert_eq!(r.string().unwrap(), "あA");
        for v in values {
            assert_eq!(r.read_int().unwrap(), v);
        }
        let mut one = [99i64; 4];
        r.read_arr1(Some(&mut one)).unwrap();
        assert_eq!(one, [0, 5, 0, 0]);
        let mut two = Array2D::new(3, 1, 99i64);
        r.read_arr2(Some(&mut two)).unwrap();
        assert_eq!(two.as_raw_slice(), [0, 0, 99]);
        let mut three = Array3D::new(2, 2, 2, 99i64);
        r.read_arr3(Some(&mut three)).unwrap();
        assert_eq!(three.as_raw_slice(), [0, 0, 0, 0, 0, 0, 0, 7]);
        assert_eq!(r.string().unwrap(), "A".repeat(64));
        assert_eq!(r.remaining(), 0);
    }

    #[test]
    fn sparse_and_discarded_binary_arrays() {
        let mut world = make_world(true, false);
        let mut w = BinWriter::new();
        for (key, rows) in [("UNKNOWN_ARRAY", 2000), ("CFLAG", i32::MAX)] {
            w.u8(T_INT_ARRAY_2D);
            w.string(key);
            w.i32(rows);
            w.i32(1000);
            w.u8(EB_ZEROA1);
            w.m_int(i64::from(rows) - 1);
            w.u8(3);
            w.u8(EB_EOA1);
            w.u8(EB_EOD);
        }
        w.with_key("MONEY", &SaveVal::I1(&[42]));
        w.u8(T_EOF);
        let mut r = BinReader { buf: &w.buf, pos: 0 };
        while load_variable_binary(&mut r, &world.idents, &mut world.vars, false).unwrap() {}
        assert_eq!(world.vars.money(), 42);

        // A huge saved shape may still contain a value in the target's overlap.
        let mut w = BinWriter::new();
        w.i32(i32::MAX);
        w.i32(i32::MAX);
        w.u8(9);
        w.u8(EB_EOD);
        let mut r = BinReader { buf: &w.buf, pos: 0 };
        let mut target = Array2D::new(1, 1, 0i64);
        r.read_arr2(Some(&mut target)).unwrap();
        assert_eq!(target.as_raw_slice(), [9]);
    }

    #[test]
    fn malformed_binary_arrays_and_strings() {
        for tail in [&[0xf0, 2, 0xff][..], &[0xf0, 1, 7, 0xff], &[7, 7, 0xff]] {
            let mut bytes = vec![1, 0, 0, 0];
            bytes.extend_from_slice(tail);
            let mut r = BinReader { buf: &bytes, pos: 0 };
            assert!(r.read_arr1::<i64>(None).is_err());
        }
        let mut r = BinReader { buf: &[0x80, 0x80, 0x80, 0x80, 0x10], pos: 0 };
        assert!(r.string().is_err());
        assert_eq!(r.pos, 5);
    }

    #[test]
    fn chara_rejects_3d_arrays_in_both_sections() {
        let world = make_world(true, false);
        for ty in [T_INT_ARRAY_3D, T_STR_ARRAY_3D] {
            for user_section in [false, true] {
                let mut w = BinWriter::new();
                if user_section {
                    w.u8(T_SEPARATOR);
                }
                w.u8(ty);
                w.string(if user_section { "UCHARA" } else { "CDFLAG" });
                for _ in 0..3 {
                    w.i32(0);
                }
                w.u8(EB_EOD);
                w.u8(T_EOC);
                let mut r = BinReader { buf: &w.buf, pos: 0 };
                let defs = &world.vars.user_def_chara_defs;
                let mut ch = CharacterData::empty(&world.constant, defs);
                let error = load_chara_binary(&mut r, &world.idents, &mut ch).unwrap_err();
                assert_eq!(error_message(&error), "データ異常");
            }
        }
    }

    #[test]
    fn legacy_text_eras() {
        for (marker, era) in [
            (None, -1),
            (Some("__EMUERA_STRAT__"), 1700),
            (Some("__EMUERA_1708_STRAT__"), 1708),
            (Some("__EMUERA_1729_STRAT__"), 1729),
            (Some("__EMUERA_1803_STRAT__"), 1803),
            (Some("__EMUERA_1808_STRAT__"), 1808),
        ] {
            let mut world = make_world(false, true);
            world.constant.character_int_array_2d_length[VariableCode::CDFLAG.slot_index()] = (1, 2);
            world.vars.set_money(123);
            let mut w = TextWriter::new();
            w.int(4242);
            w.int(1001);
            w.line("legacy");
            w.int(1);
            let mut ch = CharacterData::empty(&world.constant, &world.vars.user_def_chara_defs);
            ch.data_integer[VariableCode::NO.slot_index()] = 17;
            text_write_chara_legacy(&mut w, &ch);
            text_write_vars_legacy(&mut w, &world.vars);
            if let Some(marker) = marker {
                w.line(marker);
                for _ in 0..4 {
                    w.separator();
                }
                if era >= 1803 {
                    w.separator();
                    w.ext_int_2d("CDFLAG", 1, 2, &[0, 73]);
                    w.separator();
                }
                let groups = if era < 1708 { 4 } else if era < 1729 { 6 } else { 8 };
                for _ in 0..groups {
                    w.separator();
                }
                if era >= 1808 {
                    for _ in 0..3 {
                        w.separator();
                    }
                    w.ext_int_2d("USTATIC", 1, 2, &[0, 29]);
                    for _ in 0..3 {
                        w.separator();
                    }
                }
            }
            let mut r = TextReader::new(w.out.as_bytes(), &world.config);
            decode_normal_text(&mut r, &world.replace, &world.constant, &mut world.vars)
                .unwrap_or_else(|error| panic!("era {era}: {error:?}"));
            assert_eq!(r.emu_version, era);
            assert_eq!(r.pos, r.lines.len());
            assert_eq!(world.vars.money(), 123);
            let ch = &world.vars.characters[0];
            assert_eq!(ch.data_integer[VariableCode::NO.slot_index()], 17);
            assert_eq!(
                ch.data_integer_array_2d[VariableCode::CDFLAG.slot_index()]
                    .get(0, 1)
                    .copied()
                    .unwrap_or(0),
                if era >= 1803 { 73 } else { 0 }
            );
            let UserDefinedVarStorage::Int2D(a) = &world.vars.user_def_storage["USTATIC"] else {
                panic!("expected #DIM SAVEDATA 2D storage");
            };
            assert_eq!(a.get(0, 1).copied().unwrap_or(0), if era >= 1808 { 29 } else { 0 });
        }
    }

    #[test]
    fn text_encoding_follows_bom_or_shift_jis() {
        let mut world = make_world(false, false);
        world.config.use_language = emuera_core::UseLanguage::Korean;
        let sjis = encode_text_file("セーブ♥", &world.config);
        assert_eq!(sjis, [0x83, 0x5a, 0x81, 0x5b, 0x83, 0x75, b'?']);
        world.config.system_save_in_utf8 = true;
        assert_eq!(
            TextReader::new(&sjis, &world.config).read_string().unwrap(),
            "セーブ?"
        );
        let utf8 = encode_text_file("セーブ♥", &world.config);
        assert!(utf8.starts_with(&[0xef, 0xbb, 0xbf]));
        world.config.system_save_in_utf8 = false;
        assert_eq!(
            TextReader::new(&utf8, &world.config).read_string().unwrap(),
            "セーブ♥"
        );
    }

    #[test]
    fn binary_2d_3d_partial_overlap_preserves_unoverlapped_cells() {
        let mut w = BinWriter::new();
        // Saved 2D (2x3) -> Target (3x2): target.0 >= saved.0, target.1 < saved.1, so only [0..2, 0..2] clears.
        w.arr2(2, 3, &[10, 0, 12, 20, 21, 0]);
        // Saved 3D (2x2x3) -> Target (2x3x2): overlap is (0..2, 0..2, 0..2).
        let mut src3 = vec![0i64; 12];
        src3[10] = 88;
        w.arr3(2, 2, 3, &src3);

        let mut r = BinReader { buf: &w.buf, pos: 0 };
        let mut dst2 = Array2D::new(3, 2, 77i64);
        r.read_arr2(Some(&mut dst2)).unwrap();
        assert_eq!(dst2.as_raw_slice(), [10, 0, 20, 21, 77, 77]);

        let mut dst3 = Array3D::new(2, 3, 2, 55i64);
        r.read_arr3(Some(&mut dst3)).unwrap();
        assert_eq!(dst3.as_raw_slice()[9], 88);
        assert_eq!(dst3.as_raw_slice()[0], 0);
        // (0, 2, 0) is outside overlap d1 = 2, so it retains 55.
        assert_eq!(dst3.as_raw_slice()[4], 55);
    }

    #[test]
    fn binary_savedata_dims_2d_and_3d() {
        let mut source = make_world(true, false);
        let mut target = make_world(true, false);
        for (name, lengths) in [("STR2", &[2, 3][..]), ("STR3", &[2, 2, 3][..])] {
            for world in [&mut source, &mut target] {
                world.idents.add_user_var(
                    user_def(name, true, false, false, lengths), &mut world.vars,
                ).unwrap();
            }
            let cells = match source.vars.user_def_storage.get_mut(name).unwrap() {
                UserDefinedVarStorage::Str2D(a) => a.ensure_data_mut(),
                UserDefinedVarStorage::Str3D(a) => a.ensure_data_mut(),
                _ => panic!("expected #DIMS SAVEDATA storage"),
            };
            *cells.last_mut().unwrap() = Some("日本語♥".to_owned());
        }
        let bytes = encode_normal_binary(&source.vars, "", &source.config, &source.constant).unwrap();
        let mut r = BinReader::create(&bytes).unwrap().unwrap();
        decode_normal_binary(&mut r, &target.replace, &target.constant, &target.idents, &mut target.vars)
            .unwrap();
        for name in ["STR2", "STR3"] {
            assert_eq!(target.vars.user_def_storage[name], source.vars.user_def_storage[name]);
        }
    }

    #[test]
    fn dat_filename_rules() {
        assert!(check_dat_filename("chara1").is_ok());
        assert!(check_dat_filename("a..b").is_ok());
        for name in ["", "a*", "a?"] {
            assert!(check_dat_filename(name).is_err(), "{name:?}");
        }
        let dir = TempDir::new("filename");
        let mut w = make_world(true, false);
        for ch in ('\0'..'\x20').chain(['/', '\\', ':', '"', '<', '>', '|']) {
            let name = format!("a{ch}b");
            assert!(check_dat_filename(&name).is_err(), "{name:?}");
            assert!(get_dat_files(&dir.0, true, &name).is_err(), "{name:?}");
            let chk = check_chara_data(&dir.0, &name, &w.config, &w.vars);
            assert_eq!(chk.state, EraDataState::FileNotFound);
            assert_eq!(chk.data_message, "----");
            assert!(!load_chara(&dir.0, &name, &w.config, &w.constant, &w.idents, &mut w.vars).unwrap());
        }
        assert!(check_chara_data(&dir.0, "", &w.config, &w.vars).state == EraDataState::FileNotFound);
        assert!(!load_chara(&dir.0, "", &w.config, &w.constant, &w.idents, &mut w.vars).unwrap());
        let dat = resolve_dat_dir(&dir.0);
        std::fs::create_dir_all(&dat).unwrap();
        std::fs::write(dat.join("chara_Alpha1.dat"), []).unwrap();
        std::fs::write(dat.join("chara_Alpha12.dat"), []).unwrap();
        std::fs::write(dat.join("chara_a..b.dat"), []).unwrap();
        assert_eq!(get_dat_files(&dir.0, true, "a*?1").unwrap(), ["Alpha1"]);
        assert_eq!(get_dat_files(&dir.0, true, "alpha*").unwrap(), ["Alpha1", "Alpha12"]);
        assert_eq!(get_dat_files(&dir.0, true, "a..b").unwrap(), ["a..b"]);
    }

    #[test]
    fn lazy_array_save_load_equivalence() {
        // 1. Binary writer equivalence for unallocated vs allocated all-zero 2D/3D int & str arrays
        for (d0, d1) in [(3usize, 4usize), (2, 0), (0, 3)] {
            let unalloc_i2 = Array2D::new(d0, d1, 0i64);
            assert!(!unalloc_i2.is_allocated());
            let mut w_unalloc = BinWriter::new();
            w_unalloc.arr2(unalloc_i2.d0, unalloc_i2.d1, unalloc_i2.as_raw_slice());

            let zeros_i2 = vec![0i64; d0 * d1];
            let mut w_alloc = BinWriter::new();
            w_alloc.arr2(d0, d1, &zeros_i2);
            assert_eq!(w_unalloc.buf, w_alloc.buf);

            let unalloc_s2 = Array2D::<Option<String>>::new(d0, d1, None);
            let mut ws_unalloc = BinWriter::new();
            ws_unalloc.arr2(unalloc_s2.d0, unalloc_s2.d1, unalloc_s2.as_raw_slice());

            let zeros_s2: Vec<Option<String>> = vec![None; d0 * d1];
            let mut ws_alloc = BinWriter::new();
            ws_alloc.arr2(d0, d1, &zeros_s2);
            assert_eq!(ws_unalloc.buf, ws_alloc.buf);
        }

        for (d0, d1, d2) in [(2usize, 3usize, 2usize), (2, 0, 3), (0, 2, 2)] {
            let unalloc_i3 = Array3D::new(d0, d1, d2, 0i64);
            assert!(!unalloc_i3.is_allocated());
            let mut w_unalloc = BinWriter::new();
            w_unalloc.arr3(unalloc_i3.d0, unalloc_i3.d1, unalloc_i3.d2, unalloc_i3.as_raw_slice());

            let zeros_i3 = vec![0i64; d0 * d1 * d2];
            let mut w_alloc = BinWriter::new();
            w_alloc.arr3(d0, d1, d2, &zeros_i3);
            assert_eq!(w_unalloc.buf, w_alloc.buf);

            let unalloc_s3 = Array3D::<Option<String>>::new(d0, d1, d2, None);
            let mut ws_unalloc = BinWriter::new();
            ws_unalloc.arr3(unalloc_s3.d0, unalloc_s3.d1, unalloc_s3.d2, unalloc_s3.as_raw_slice());

            let zeros_s3: Vec<Option<String>> = vec![None; d0 * d1 * d2];
            let mut ws_alloc = BinWriter::new();
            ws_alloc.arr3(d0, d1, d2, &zeros_s3);
            assert_eq!(ws_unalloc.buf, ws_alloc.buf);
        }

        // 2. Binary reader on all-zero saves keeps unallocated target unallocated & frees allocated target
        let mut w_zero = BinWriter::new();
        let a2 = Array2D::new(3, 4, 0i64);
        let a3 = Array3D::new(2, 3, 2, 0i64);
        w_zero.arr2(a2.d0, a2.d1, a2.as_raw_slice());
        w_zero.arr3(a3.d0, a3.d1, a3.d2, a3.as_raw_slice());

        let mut r = BinReader { buf: &w_zero.buf, pos: 0 };
        let mut t2_unalloc = Array2D::new(3, 4, 0i64);
        r.read_arr2(Some(&mut t2_unalloc)).unwrap();
        assert!(!t2_unalloc.is_allocated());
        let mut t3_unalloc = Array3D::new(2, 3, 2, 0i64);
        r.read_arr3(Some(&mut t3_unalloc)).unwrap();
        assert!(!t3_unalloc.is_allocated());

        let mut r2 = BinReader { buf: &w_zero.buf, pos: 0 };
        let mut t2_alloc = Array2D::new(4, 4, 9i64);
        assert!(t2_alloc.is_allocated());
        r2.read_arr2(Some(&mut t2_alloc)).unwrap();
        assert!(!t2_alloc.is_allocated());
        let mut t3_alloc = Array3D::new(2, 3, 2, 7i64);
        assert!(t3_alloc.is_allocated());
        r2.read_arr3(Some(&mut t3_alloc)).unwrap();
        assert!(!t3_alloc.is_allocated());

        // 3. Text writer equivalence for unallocated vs allocated all-zero arrays
        let mut tw_unalloc = TextWriter::new();
        tw_unalloc.ext_int_2d("DA", a2.d0, a2.d1, a2.as_raw_slice());
        tw_unalloc.ext_int_3d("TA", a3.d0, a3.d1, a3.d2, a3.as_raw_slice());
        assert!(tw_unalloc.out.is_empty());

        let mut tw_alloc = TextWriter::new();
        let z2 = vec![0i64; 12];
        let z3 = vec![0i64; 12];
        tw_alloc.ext_int_2d("DA", 3, 4, &z2);
        tw_alloc.ext_int_3d("TA", 2, 3, 2, &z3);
        assert_eq!(tw_unalloc.out, tw_alloc.out);
    }

    #[test]
    fn empty_chara_file_reports_the_text_reader_error() {
        // C# CheckDataByFilename falls back to the eramaker text reader for any non-binary file
        // (Survey CHARQUERY_CORRUPT).
        let dir = TempDir::new("emptychara");
        let w = make_world(true, true);
        let path = chara_path(&dir.0, "broken").unwrap();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"").unwrap();
        let result = check_chara_data(&dir.0, "broken", &w.config, &w.vars);
        assert_eq!(result.state, EraDataState::InvalidFile);
        assert_eq!(result.data_message, "読み取るべき数値がありません");
    }
}
