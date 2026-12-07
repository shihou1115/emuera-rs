use std::{fs, path::Path};
use emuera_tauri::session::{AppSession, handle_emuera_asset_request};

#[test]
fn only_current_static_assets_are_immutable() {
    let game = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../../../target/asset-test-{}", std::process::id()));
    for dir in ["csv", "erb", "resources"] { fs::create_dir_all(game.join(dir)).unwrap(); }
    fs::write(game.join("csv/GAMEBASE.CSV"), "\u{feff}\u{30b3}\u{30fc}\u{30c9},12345").unwrap();
    fs::write(game.join("erb/title.erb"), "@SYSTEM_TITLE\nGCREATE(1,1,1)\nSPRITECREATE(\"dynamic\",1)\nWAIT").unwrap();
    fs::write(game.join("resources/sprites.csv"), "still,s.png\nwalk,ANIME,1,1\nwalk,s.png").unwrap();
    fs::write(game.join("resources/s.png"), [137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0, 0, 0, 31, 21, 196, 137, 0, 0, 0, 11, 73, 68, 65, 84, 120, 156, 99, 96, 0, 2, 0, 0, 5, 0, 1, 122, 94, 171, 63, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130]).unwrap();
    let mut app = AppSession::new();
    let state = app.load_game(game.clone(), None, false);
    assert!(state.loaded, "{:?}", state.error);
    for (path, status, immutable) in [
        (format!("/sprite/still?t=99&v={}", state.asset_version), 200, true),
        (format!("/sprite/still?v={}", state.asset_version + 1), 200, false),
        ("/sprite/still".into(), 200, false),
        (format!("/sprite/walk?v={}", state.asset_version), 200, false),
        (format!("/sprite/dynamic?v={}", state.asset_version), 200, false),
        (format!("/graphics/1?v={}", state.asset_version), 200, false),
        (format!("/sprite/missing?v={}", state.asset_version), 404, false),
    ] {
        let asset = handle_emuera_asset_request(&mut app, &path, 99);
        assert_eq!(asset.status, status, "{path}");
        assert_eq!(asset.cache_control, if immutable { "private, max-age=31536000, immutable" } else { "no-store" }, "{path}");
    }
    fs::remove_dir_all(game).unwrap();
}
