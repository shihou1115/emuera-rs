//! Opt-in compatibility scan: loads every existing `saveNN.sav` of real games.
//!
//! The saves usually come from the original Emuera, so this checks that their slot header
//! and variables decode here. Nothing is written: the game folders are only read.
//!
//! ```powershell
//! $env:EMUERA_SAVE_SCAN = "E:\games\eraTW;E:\games\eratohoK"
//! cargo test -p emuera-runtime --test existing_saves_scan -- --ignored --nocapture
//! ```

use std::path::{Path, PathBuf};

use emuera_runtime::RuntimeGame;
use emuera_runtime::save_load::{check_data, load_from, save_file_path};

#[test]
#[ignore = "needs EMUERA_SAVE_SCAN with real game folders"]
fn existing_saves_load() {
    // Large games recurse deeply while loading in debug builds; the GUI and CLI also run
    // games on a thread with a large stack.
    std::thread::Builder::new()
        .stack_size(256 * 1024 * 1024)
        .spawn(scan)
        .unwrap()
        .join()
        .unwrap();
}

fn scan() {
    let dirs = std::env::var("EMUERA_SAVE_SCAN").expect("set EMUERA_SAVE_SCAN to game folders separated by ';'");
    let mut failures = Vec::new();
    let mut loaded = 0;
    for dir in dirs.split(';').filter(|d| !d.trim().is_empty()) {
        let root = PathBuf::from(dir.trim());
        let mut game = match RuntimeGame::load_from_dir(&root, None, false, false) {
            Ok(game) => game,
            Err(error) => {
                failures.push(format!("{}: game load failed: {error}", root.display()));
                continue;
            }
        };
        let pristine = game.var_data.clone();
        for slot in 0..=99_i64 {
            let Ok(path) = save_file_path(&root, &game.config, slot) else { continue };
            if !path.is_file() {
                continue;
            }
            let check = check_data(&root, slot, &game.config, &game.var_data);
            let label = format!("{} slot {slot:02}", name(&root));
            if format!("{:?}", check.state) != "Ok" {
                println!("{label}: header {:?} ({})", check.state, check.data_message);
                failures.push(format!("{label}: header {:?}", check.state));
                continue;
            }
            game.var_data = pristine.clone();
            match load_from(&root, slot, &game.config, &game.replace, &game.constant, &game.idents, &mut game.var_data) {
                Ok(()) => {
                    loaded += 1;
                    let text: String = check.data_message.chars().take(60).collect();
                    println!("{label}: OK  {text}");
                }
                Err(error) => {
                    println!("{label}: LOAD FAILED {error}");
                    failures.push(format!("{label}: {error}"));
                }
            }
        }
    }
    println!("loaded {loaded} saves, {} failures", failures.len());
    assert!(failures.is_empty(), "{failures:#?}");
}

fn name(root: &Path) -> String {
    root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}
