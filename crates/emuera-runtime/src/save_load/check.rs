use super::*;

// ---------------------------------------------------------------------------------------------
// CheckData
// ---------------------------------------------------------------------------------------------

pub(super) fn error_message(e: &EmueraError) -> String {
    match e {
        EmueraError::File { message } | EmueraError::Code { message, .. } => message.clone(),
        _ => MSG_READ_ERROR.to_string(),
    }
}

pub(super) fn check_file(
    path: &Path,
    kind: EraSaveFileType,
    config: &Config,
    gb: &GameBase,
) -> EraDataResult {
    let result = |state, msg: &str| EraDataResult {
        state,
        data_message: msg.to_string(),
    };
    if !path.is_file() {
        return result(EraDataState::FileNotFound, "----");
    }
    let Ok(bytes) = std::fs::read(path) else {
        return result(EraDataState::InvalidFile, MSG_READ_ERROR);
    };
    let outcome: Result<EraDataResult, EmueraError> = (|| {
        let mut decompressed = Vec::new();
        if let Some(mut r) = binary_reader(&bytes, &mut decompressed)? {
            if r.file_type()? != kind {
                return Ok(result(EraDataState::InvalidFile, MSG_BROKEN));
            }
            let unique = r.i64()?;
            if !gb.unique_code_equal_to(unique) {
                return Ok(result(EraDataState::GameCodeMismatch, MSG_OTHER_GAME));
            }
            let version = r.i64()?;
            if !gb.check_version(version) {
                return Ok(result(EraDataState::VersionMismatch, MSG_VERSION));
            }
            Ok(result(EraDataState::Ok, &r.string()?))
        } else {
            // C# CheckDataByFilename reads every non-binary file with the eramaker text reader,
            // whatever the requested type, so an empty CHKCHARADATA file reports the reader's
            // "読み取るべき数値がありません" (Survey CHARQUERY_CORRUPT).
            let mut r = TextReader::new(&bytes, config);
            let unique = r.read_i64()?;
            if !gb.unique_code_equal_to(unique) {
                return Ok(result(EraDataState::GameCodeMismatch, MSG_OTHER_GAME));
            }
            let version = r.read_i64()?;
            if !gb.check_version(version) {
                return Ok(result(EraDataState::VersionMismatch, MSG_VERSION));
            }
            Ok(result(EraDataState::Ok, &r.read_string()?))
        }
    })();
    outcome.unwrap_or_else(|e| result(EraDataState::InvalidFile, &error_message(&e)))
}

/// `CheckData`: inspects save slot `slot` under `base_dir`.
pub fn check_data(base_dir: &Path, slot: i64, config: &Config, vars: &VariableData) -> EraDataResult {
    match save_file_path(base_dir, config, slot) {
        Ok(path) => check_file(&path, EraSaveFileType::Normal, config, &vars.game_base),
        Err(_) => EraDataResult {
            state: EraDataState::FileNotFound,
            data_message: "----".to_string(),
        },
    }
}

/// `CheckData` for character/extended `.dat` file (`CHKCHARADATA`).
pub fn check_chara_data(
    base_dir: &Path,
    name: &str,
    config: &Config,
    vars: &VariableData,
) -> EraDataResult {
    match chara_path(base_dir, name) {
        Ok(path) => check_file(&path, EraSaveFileType::Chara, config, &vars.game_base),
        Err(_) => EraDataResult {
            state: EraDataState::FileNotFound,
            data_message: "----".to_string(),
        },
    }
}
