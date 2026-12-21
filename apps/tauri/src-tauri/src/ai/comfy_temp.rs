use super::*;

pub const COMFY_TEMP_DIR_NAME: &str = "temp_images";

pub(super) fn cargo_workspace_root_from_exe_dir(exe_dir: &Path) -> Option<PathBuf> {
    let profile = exe_dir.file_name()?.to_str()?;
    if !matches!(profile, "debug" | "release") {
        return None;
    }
    let parent = exe_dir.parent()?;
    let target_parent = if parent.file_name().and_then(|s| s.to_str()) == Some("target") {
        parent.parent()?
    } else {
        let gp = parent.parent()?;
        if gp.file_name().and_then(|s| s.to_str()) == Some("target") {
            gp.parent()?
        } else {
            return None;
        }
    };
    target_parent
        .join("Cargo.toml")
        .is_file()
        .then(|| target_parent.to_owned())
}

pub fn resolve_comfy_temp_dir(
    exe_path: Option<&Path>,
    fallback_app_data: Option<&Path>,
) -> (Option<PathBuf>, Option<PathBuf>) {
    let exe_dir = exe_path.and_then(Path::parent);
    let base = exe_dir.and_then(|dir| {
        cargo_workspace_root_from_exe_dir(dir).or_else(|| Some(dir.to_owned()))
    });
    let primary = base.map(|b| b.join(COMFY_TEMP_DIR_NAME));
    let fallback = fallback_app_data.map(|d| d.join(COMFY_TEMP_DIR_NAME));
    (primary, fallback)
}

pub(super) fn sanitize_path_segment(raw: &str, max_chars: usize) -> String {
    let mut out = String::new();
    for ch in raw.trim().chars().take(max_chars) {
        if (ch as u32) < 0x20 || matches!(ch, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') {
            out.push('_');
        } else {
            out.push(ch);
        }
    }
    let trimmed = out.trim().trim_matches('.');
    if trimmed.is_empty() || matches!(trimmed, "." | "..") {
        return String::new();
    }
    let stem = trimmed.split('.').next().unwrap_or("").to_ascii_uppercase();
    let is_reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ((stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.len() == 4
            && matches!(stem.as_bytes()[3], b'1'..=b'9'));
    if is_reserved {
        format!("_{trimmed}")
    } else {
        trimmed.to_owned()
    }
}

pub fn variant_folder_name(game_dir: Option<&Path>, game_title: &str) -> String {
    if let Some(name) = game_dir
        .and_then(Path::file_name)
        .map(|s| s.to_string_lossy())
    {
        let clean = sanitize_path_segment(&name, 64);
        if !clean.is_empty() {
            return clean;
        }
    }
    let trimmed_title = game_title.trim();
    if !trimmed_title.is_empty() && !trimmed_title.eq_ignore_ascii_case("emuera") {
        let clean = sanitize_path_segment(trimmed_title, 64);
        if !clean.is_empty() {
            return clean;
        }
    }
    "_default".to_owned()
}

pub(super) fn format_utc_timestamp_ms(now: SystemTime) -> String {
    let dur = now.duration_since(UNIX_EPOCH).unwrap_or_default();
    let total_secs = dur.as_secs() as i64;
    let millis = dur.subsec_millis();
    let days = total_secs.div_euclid(86_400);
    let secs_of_day = total_secs.rem_euclid(86_400);
    let hour = secs_of_day / 3600;
    let minute = (secs_of_day % 3600) / 60;
    let second = secs_of_day % 60;

    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i64::from(month <= 2);

    format!("{year:04}{month:02}{day:02}_{hour:02}{minute:02}{second:02}_{millis:03}")
}

#[allow(clippy::too_many_arguments)]
pub fn persist_comfy_temp_image(
    primary_root: Option<&Path>,
    fallback_root: Option<&Path>,
    variant: &str,
    tag: &str,
    seed: u64,
    mime_type: &str,
    bytes: &[u8],
) -> Option<PathBuf> {
    if primary_root.is_none() && fallback_root.is_none() {
        return None;
    }
    let ext = match mime_type.trim() {
        "image/webp" => "webp",
        "image/jpeg" => "jpg",
        "image/gif" => "gif",
        _ => "png",
    };
    let safe_variant = match sanitize_path_segment(variant, 64) {
        s if s.is_empty() => "_default".to_owned(),
        s => s,
    };
    let safe_tag = match sanitize_path_segment(tag, 32) {
        s if s.is_empty() => "img".to_owned(),
        s => s,
    };
    let base = format!("{}_{safe_tag}_seed{seed}", format_utc_timestamp_ms(SystemTime::now()));

    let mut roots: Vec<&Path> = Vec::with_capacity(2);
    if let Some(p) = primary_root {
        roots.push(p);
    }
    if let Some(f) = fallback_root
        && Some(f) != primary_root
    {
        roots.push(f);
    }

    let mut last_err: Option<std::io::Error> = None;
    for root in roots {
        let dir = root.join(&safe_variant);
        if let Err(err) = fs::create_dir_all(&dir) {
            last_err = Some(err);
            continue;
        }
        for suffix in 0..1000u32 {
            let name = if suffix == 0 {
                format!("{base}.{ext}")
            } else {
                format!("{base}_{suffix}.{ext}")
            };
            let path = dir.join(name);
            match OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(mut file) => match file.write_all(bytes) {
                    Ok(()) => return Some(path),
                    Err(err) => {
                        let _ = fs::remove_file(&path);
                        last_err = Some(err);
                        break;
                    }
                },
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(err) => {
                    last_err = Some(err);
                    break;
                }
            }
        }
    }
    if let Some(err) = last_err {
        eprintln!("emuera-tauri: ComfyUI 一時画像の保存に失敗しました: {err}");
    }
    None
}

/// Deletes oldest regular non-symlink image files in `dir` until `max_files` and `max_mb`
/// limits are satisfied (0 disables a limit). Never removes `keep_file`.
pub fn rotate_comfy_temp_dir(dir: &Path, keep_file: Option<&Path>, max_files: u32, max_mb: u32) -> usize {
    if max_files == 0 && max_mb == 0 {
        return 0;
    }
    let Ok(read_dir) = fs::read_dir(dir) else {
        return 0;
    };
    let mut entries: Vec<(String, PathBuf, u64)> = Vec::new();
    for entry in read_dir.flatten() {
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if !meta.file_type().is_file() || meta.file_type().is_symlink() {
            continue;
        }
        let is_image = path
            .extension()
            .and_then(|s| s.to_str())
            .is_some_and(|ext| matches!(ext.to_ascii_lowercase().as_str(), "png" | "webp" | "jpg" | "jpeg" | "gif"));
        if !is_image {
            continue;
        }
        let name = path.file_name().and_then(|s| s.to_str()).unwrap_or_default().to_owned();
        entries.push((name, path, meta.len()));
    }
    entries.sort_by(|a, b| a.0.cmp(&b.0));

    let max_bytes = (max_mb as u64).saturating_mul(1024 * 1024);
    let mut count = entries.len();
    let mut total_bytes: u64 = entries.iter().map(|(_, _, len)| *len).sum();
    let mut deleted = 0usize;
    for (_, path, len) in entries {
        let over_count = max_files > 0 && count > max_files as usize;
        let over_bytes = max_mb > 0 && total_bytes > max_bytes;
        if !over_count && !over_bytes {
            break;
        }
        if keep_file.is_some_and(|k| k == path.as_path()) {
            continue;
        }
        if fs::remove_file(&path).is_ok() {
            count = count.saturating_sub(1);
            total_bytes = total_bytes.saturating_sub(len);
            deleted += 1;
        }
    }
    deleted
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ComfyProgressEvent {
    pub request_id: String,
    pub stage: String,
    pub message: String,
    pub epoch: u64,
    #[serde(default)]
    pub step: Option<u32>,
    #[serde(default)]
    pub max_steps: Option<u32>,
}

pub(super) const MAX_COMFY_STORED_IMAGES: usize = 16;
pub(super) const MAX_COMFY_STORED_BYTES: usize = 64 * 1024 * 1024;

pub(super) struct StoredComfyImage {
    pub(super) view: ComfyImageResult,
    pub(super) bytes: Vec<u8>,
}

#[derive(Default)]
pub(super) struct ComfyImageStore {
    pub(super) entries: VecDeque<StoredComfyImage>,
    pub(super) total_bytes: usize,
    pub(super) seq: u64,
}

impl ComfyImageStore {
    pub(super) fn insert(&mut self, bytes: Vec<u8>, mut view: ComfyImageResult, epoch: u64) -> ComfyImageResult {
        self.seq = self.seq.saturating_add(1);
        let id = format!("cimg_{}_{}", epoch, self.seq);
        view.asset_path = format!("/comfy/{id}");
        view.id = id;
        let len = bytes.len();
        while !self.entries.is_empty()
            && (self.entries.len() >= MAX_COMFY_STORED_IMAGES
                || self.total_bytes.saturating_add(len) > MAX_COMFY_STORED_BYTES)
        {
            if let Some(evicted) = self.entries.pop_front() {
                self.total_bytes = self.total_bytes.saturating_sub(evicted.bytes.len());
            }
        }
        self.total_bytes = self.total_bytes.saturating_add(len);
        self.entries.push_back(StoredComfyImage { view: view.clone(), bytes });
        view
    }

    pub(super) fn get(&self, id: &str) -> Option<(Vec<u8>, String)> {
        self.entries
            .iter()
            .find(|item| item.view.id == id)
            .map(|item| (item.bytes.clone(), item.view.mime_type.clone()))
    }

    pub(super) fn list(&self) -> Vec<ComfyImageResult> {
        self.entries.iter().rev().map(|item| item.view.clone()).collect()
    }

    pub(super) fn clear(&mut self) {
        self.entries.clear();
        self.total_bytes = 0;
    }
}

