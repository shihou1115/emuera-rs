//! Recently played games (launcher list) and game-folder resolution for drag & drop.
//! Pure functions over a JSON file so they can be tested without Tauri.

use std::{fs, path::{Path, PathBuf}};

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

fn same_path(a: &Path, b: &Path) -> bool {
    if cfg!(windows) {
        a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
    } else {
        a == b
    }
}

pub fn load(file: &Path) -> Vec<RecentGame> {
    fs::read(file)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Vec<RecentGame>>(&bytes).ok())
        .unwrap_or_default()
}

pub fn save(file: &Path, list: &[RecentGame]) -> Result<(), String> {
    if let Some(dir) = file.parent() {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let json = serde_json::to_vec_pretty(list).map_err(|e| e.to_string())?;
    fs::write(file, json).map_err(|e| e.to_string())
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

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(path: &str, t: u64) -> RecentGame {
        RecentGame { path: PathBuf::from(path), title: path.into(), last_played: t }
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
}
