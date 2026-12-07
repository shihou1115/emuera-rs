//! Recently played games (launcher list) and game-folder resolution for drag & drop.
//! Pure functions over a JSON file so they can be tested without Tauri.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

use serde::{Deserialize, Serialize};

pub const MAX_RECENT: usize = 12;
pub const RECENT_FILE_NAME: &str = "recent_games.json";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecentGame {
    pub path: PathBuf,
    pub title: String,
    /// Unix time in seconds.
    pub last_played: u64,
}

/// What the launcher shows: the stored entry plus whether the folder still exists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RecentGameView {
    pub path: PathBuf,
    pub title: String,
    pub last_played: u64,
    pub exists: bool,
}

fn normalize_path_key(path: &Path, windows: bool) -> String {
    let mut s = path.to_string_lossy().into_owned();
    if windows {
        s = s.replace('/', "\\");
        if let Some(rest) = s.strip_prefix(r"\\?\") {
            if rest.as_bytes().get(1) == Some(&b':') {
                s = rest.to_owned();
            } else if rest.get(..4).is_some_and(|unc| unc.eq_ignore_ascii_case(r"UNC\")) {
                // `\\?\UNC\server\share\...` is the verbatim form of `\\server\share\...`.
                s = format!(r"\\{}", &rest[4..]);
            }
        }
        let is_unc = s.starts_with(r"\\");
        let mut collapsed = String::with_capacity(s.len());
        let mut prev_sep = false;
        for (idx, ch) in s.chars().enumerate() {
            if ch == '\\' {
                if !prev_sep || (is_unc && idx == 1) {
                    collapsed.push(ch);
                }
                prev_sep = true;
            } else {
                collapsed.push(ch);
                prev_sep = false;
            }
        }
        s = collapsed;
        while s.ends_with('\\') && s.len() > 1 && !(s.len() == 3 && s.as_bytes()[1] == b':') {
            s.pop();
        }
        s.to_lowercase()
    } else {
        while s.ends_with('/') && s.len() > 1 {
            s.pop();
        }
        s
    }
}

fn same_path(a: &Path, b: &Path) -> bool {
    normalize_path_key(a, cfg!(windows)) == normalize_path_key(b, cfg!(windows))
}

pub fn load(file: &Path) -> Vec<RecentGame> {
    fs::read(file)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Vec<RecentGame>>(&bytes).ok())
        .unwrap_or_default()
}

pub fn save(file: &Path, list: &[RecentGame]) -> Result<(), String> {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    if let Some(dir) = file.parent() {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let json = serde_json::to_vec_pretty(list).map_err(|e| e.to_string())?;
    let file_name = file
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| RECENT_FILE_NAME.to_owned());
    let temp = file.with_file_name(format!(
        "{file_name}-{}-{}.tmp",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    let result = fs::write(&temp, &json).and_then(|()| fs::rename(&temp, file));
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result.map_err(|e| e.to_string())
}

/// Moves (or inserts) `path` to the front, newest first, capped at [`MAX_RECENT`].
pub fn record(mut list: Vec<RecentGame>, path: &Path, title: &str, now: u64) -> Vec<RecentGame> {
    list.retain(|g| !same_path(&g.path, path));
    let title = if title.trim().is_empty() {
        path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
    } else {
        title.to_owned()
    };
    list.insert(0, RecentGame { path: path.to_path_buf(), title, last_played: now });
    list.truncate(MAX_RECENT);
    list
}

pub fn remove(mut list: Vec<RecentGame>, path: &Path) -> Vec<RecentGame> {
    list.retain(|g| !same_path(&g.path, path));
    list
}

pub fn views(list: &[RecentGame]) -> Vec<RecentGameView> {
    list.iter()
        .map(|g| RecentGameView {
            path: g.path.clone(),
            title: g.title.clone(),
            last_played: g.last_played,
            exists: is_game_dir(&g.path),
        })
        .collect()
}

pub fn is_game_dir(dir: &Path) -> bool {
    let dir = emuera_core::resolve_game_dir(dir);
    emuera_core::ci_join(&dir, "csv").is_dir() && emuera_core::ci_join(&dir, "erb").is_dir()
}

/// Accepts a dropped path and returns the game folder it belongs to: the folder itself,
/// the folder containing a dropped file (e.g. `Emuera.exe`), or the parent of a dropped
/// `csv` / `erb` folder.
pub fn resolve_game_dir(path: &Path) -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if path.is_dir() {
        candidates.push(path.to_path_buf());
    }
    if let Some(parent) = path.parent() {
        candidates.push(parent.to_path_buf());
    }
    candidates.into_iter().find(|dir| is_game_dir(dir))
}


/// Relative location of the bundled demo variant inside a checkout / install tree.
const BUNDLED_DEMO_REL: &str = "examples/llm-demo";

/// Finds the bundled demo variant (`examples/llm-demo`) relative to the running executable.
pub fn find_bundled_demo() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok();
    find_bundled_demo_from(exe.as_deref().and_then(Path::parent))
}

/// Testable core of [`find_bundled_demo`]: probes the install layouts under `exe_dir`
/// (`examples/llm-demo`, `llm-demo`, `resources/examples/llm-demo`), then every ancestor
/// (dev builds under `target/debug`), then the source checkout of this crate.
pub fn find_bundled_demo_from(exe_dir: Option<&Path>) -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(dir) = exe_dir {
        candidates.push(dir.join(BUNDLED_DEMO_REL));
        candidates.push(dir.join("llm-demo"));
        candidates.push(dir.join("resources").join(BUNDLED_DEMO_REL));
        candidates.extend(dir.ancestors().skip(1).map(|a| a.join(BUNDLED_DEMO_REL)));
    }
    if let Some(root) = Path::new(env!("CARGO_MANIFEST_DIR")).parent().and_then(Path::parent) {
        candidates.push(root.join(BUNDLED_DEMO_REL));
    }
    candidates.into_iter().find(|dir| is_game_dir(dir))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(path: &str, t: u64) -> RecentGame {
        RecentGame { path: PathBuf::from(path), title: path.into(), last_played: t }
    }

    #[test]
    fn path_keys_normalize_separators_verbatim_prefix_and_trailing_slashes() {
        let key = |p: &str| normalize_path_key(Path::new(p), true);
        assert_eq!(key(r"C:\Games\Era\"), key("c:/games//era"));
        assert_eq!(key(r"\\?\C:\Games\Era"), key(r"C:\Games\Era"));
        assert_eq!(key(r"C:\"), r"c:\");
        assert_eq!(key(r"\\server\share\x"), r"\\server\share\x");
        assert_eq!(key(r"\\?\UNC\Server\Share\Game"), key(r"\\server\share\game"));
        assert_eq!(key(r"\\?\unc\Server\Share//Game/"), key(r"\\server\share\game"));
        assert_eq!(key(r"\\?\UNC\Server\Share\Game"), r"\\server\share\game");
        assert_ne!(key(r"C:\Games\Era"), key(r"C:\Games\Era2"));
        let unix = |p: &str| normalize_path_key(Path::new(p), false);
        assert_eq!(unix("/games/era/"), "/games/era");
        assert_eq!(unix("/"), "/");
        assert_ne!(unix("/Games/Era"), unix("/games/era"));
    }

    #[test]
    fn record_moves_existing_entry_to_front_and_caps_length() {
        let list: Vec<_> = (0..MAX_RECENT as u64).map(|i| entry(&format!("g{i}"), i)).collect();
        let list = record(list, Path::new("g5"), "Five", 100);
        assert_eq!(list.len(), MAX_RECENT);
        assert_eq!(list[0], RecentGame { path: "g5".into(), title: "Five".into(), last_played: 100 });
        assert_eq!(list.iter().filter(|g| g.path == Path::new("g5")).count(), 1);
        let list = record(list, Path::new("new"), "", 101);
        assert_eq!(list.len(), MAX_RECENT);
        assert_eq!(list[0].title, "new", "empty title falls back to the folder name");
    }

    #[test]
    fn save_load_roundtrip_and_remove() {
        let dir = std::env::temp_dir().join(format!("emuera-recent-{}", std::process::id()));
        let file = dir.join(RECENT_FILE_NAME);
        let list = record(Vec::new(), Path::new("a"), "A", 1);
        save(&file, &list).unwrap();
        assert_eq!(load(&file), list);
        assert!(remove(load(&file), Path::new("a")).is_empty());
        let _ = fs::remove_dir_all(&dir);
        assert!(load(&file).is_empty(), "missing file loads as empty");
    }

    #[test]
    fn resolve_game_dir_accepts_folder_file_or_subfolder() {
        let root = std::env::temp_dir().join(format!("emuera-resolve-{}", std::process::id()));
        fs::create_dir_all(root.join("csv")).unwrap();
        fs::create_dir_all(root.join("erb")).unwrap();
        fs::write(root.join("Emuera.exe"), b"").unwrap();
        assert_eq!(resolve_game_dir(&root), Some(root.clone()));
        assert_eq!(resolve_game_dir(&root.join("Emuera.exe")), Some(root.clone()));
        assert_eq!(resolve_game_dir(&root.join("erb")), Some(root.clone()));
        assert_eq!(resolve_game_dir(&std::env::temp_dir()), None);
        // Emuera.NET 配置: exe の隣の Data/ に csv と erb がある。
        let net = root.join("net");
        fs::create_dir_all(net.join("Data").join("csv")).unwrap();
        fs::create_dir_all(net.join("Data").join("erb")).unwrap();
        fs::write(net.join("Emuera.exe"), b"").unwrap();
        assert_eq!(resolve_game_dir(&net), Some(net.clone()));
        assert_eq!(resolve_game_dir(&net.join("Emuera.exe")), Some(net.clone()));
        assert_eq!(emuera_core::resolve_game_dir(&net), net.join("Data"));
        let _ = fs::remove_dir_all(&root);
    }

    fn make_game(dir: &Path) {
        fs::create_dir_all(dir.join("CSV")).unwrap();
        fs::create_dir_all(dir.join("ERB")).unwrap();
    }

    #[test]
    fn find_bundled_demo_from_detects_install_layouts() {
        let root = std::env::temp_dir().join(format!("emuera-demo-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        for rel in ["examples/llm-demo", "llm-demo", "resources/examples/llm-demo"] {
            let exe_dir = root.join(rel.replace('/', "_")).join("bin");
            let demo = exe_dir.join(rel);
            make_game(&demo);
            assert_eq!(find_bundled_demo_from(Some(&exe_dir)), Some(demo), "{rel}");
        }
        // Dev layout: the demo lives in an ancestor of the executable directory.
        let dev = root.join("dev");
        make_game(&dev.join("examples/llm-demo"));
        let exe_dir = dev.join("target").join("debug");
        fs::create_dir_all(&exe_dir).unwrap();
        assert_eq!(find_bundled_demo_from(Some(&exe_dir)), Some(dev.join("examples/llm-demo")));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn find_bundled_demo_from_ignores_invalid_candidates() {
        let root = std::env::temp_dir().join(format!("emuera-demo-none-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        // An empty folder is not a game folder, so it must not be returned.
        let exe_dir = root.join("bin");
        fs::create_dir_all(exe_dir.join("examples/llm-demo")).unwrap();
        let found = find_bundled_demo_from(Some(&exe_dir));
        assert!(found.as_deref().is_none_or(|p| !p.starts_with(&root)));
        // Without an exe dir only the source-checkout fallback may answer, and only when valid.
        assert!(find_bundled_demo_from(None).is_none_or(|p| is_game_dir(&p)));
        let _ = fs::remove_dir_all(&root);
    }
}
