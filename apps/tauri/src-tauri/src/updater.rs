use std::{
    cmp::Ordering,
    collections::HashSet,
    fs,
    io::Read,
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use emuera_llm::CancelToken;
use flate2::read::DeflateDecoder;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const GITHUB_REPO_URL: &str = "https://github.com/shihou1115/emuera-rs";
pub const DEFAULT_LATEST_RELEASE_URL: &str =
    "https://api.github.com/repos/shihou1115/emuera-rs/releases/latest";

const TRUSTED_HOSTS: &[&str] = &[
    "api.github.com",
    "github.com",
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
];

const MAX_ZIP_BYTES: u64 = 256 * 1024 * 1024;
const MAX_ENTRY_BYTES: usize = 128 * 1024 * 1024;
const MAX_TOTAL_EXTRACTED_BYTES: usize = 256 * 1024 * 1024;
const MAX_ZIP_ENTRIES: usize = 64;
const PROGRESS_EMIT_BYTES: u64 = 32 * 1024;
const WINDOWS_ASSET_SUFFIX: &str = "-windows-x64.zip";
const LINUX_ASSET_SUFFIX: &str = "-linux-x64.tar.gz";

/// Release-asset suffix for `target_os` (`std::env::consts::OS` values); `None` when no build is
/// published for that platform.
pub fn target_asset_suffix_for_os(os: &str) -> Option<&'static str> {
    match os {
        "windows" => Some(WINDOWS_ASSET_SUFFIX),
        "linux" => Some(LINUX_ASSET_SUFFIX),
        _ => None,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateCheckResult {
    pub current_version: String,
    pub latest_version: String,
    pub tag_name: String,
    pub update_available: bool,
    pub release_name: String,
    pub release_notes: String,
    pub release_url: String,
    pub published_at: Option<String>,
    pub asset_name: Option<String>,
    pub download_url: Option<String>,
    pub asset_size: Option<u64>,
    pub expected_sha256: Option<String>,
    pub can_self_update: bool,
    pub self_update_block_reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateProgressEvent {
    pub stage: String,
    pub message: String,
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApplyUpdateResult {
    pub updated_version: String,
    pub replaced_files: Vec<String>,
    pub restarting: bool,
}

#[derive(Debug, Clone)]
pub struct VerifiedRelease {
    pub tag_name: String,
    pub latest_version: String,
    pub download_url: String,
    pub expected_sha256: String,
    pub asset_size: Option<u64>,
}

#[derive(Default)]
struct UpdaterInner {
    verified_release: Option<VerifiedRelease>,
    active_cancel: Option<CancelToken>,
    applying_locked: bool,
}

#[derive(Default)]
pub struct UpdaterState {
    inner: Mutex<UpdaterInner>,
}

struct OperationGuard<'a>(&'a UpdaterState);

impl Drop for OperationGuard<'_> {
    fn drop(&mut self) {
        if let Ok(mut inner) = self.0.inner.lock() {
            inner.active_cancel = None;
            inner.applying_locked = false;
        }
    }
}

struct StagingDirGuard(PathBuf);

impl Drop for StagingDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl UpdaterState {
    fn try_begin_operation(&self) -> Result<(CancelToken, OperationGuard<'_>), String> {
        let mut inner = self
            .inner
            .lock()
            .map_err(|_| "アップデータの状態ロックに失敗しました。".to_owned())?;
        if inner.active_cancel.is_some() {
            return Err("すでにアップデートの確認または適用を実行中です。".to_owned());
        }
        let token = CancelToken::new();
        inner.active_cancel = Some(token.clone());
        inner.applying_locked = false;
        Ok((token, OperationGuard(self)))
    }

    fn set_applying_locked(&self, locked: bool) {
        if let Ok(mut inner) = self.inner.lock() {
            inner.applying_locked = locked;
        }
    }

    pub fn cancel_active(&self) -> bool {
        let Ok(inner) = self.inner.lock() else {
            return false;
        };
        if inner.applying_locked {
            return false;
        }
        if let Some(token) = &inner.active_cancel {
            token.cancel();
            true
        } else {
            false
        }
    }

    fn store_verified(&self, release: Option<VerifiedRelease>) {
        if let Ok(mut inner) = self.inner.lock() {
            inner.verified_release = release;
        }
    }

    fn get_verified(&self, tag_name: &str) -> Option<VerifiedRelease> {
        let inner = self.inner.lock().ok()?;
        inner
            .verified_release
            .as_ref()
            .filter(|r| r.tag_name == tag_name)
            .cloned()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum PreIdent {
    Numeric(u64),
    Alpha(String),
}

impl Ord for PreIdent {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Self::Numeric(a), Self::Numeric(b)) => a.cmp(b),
            (Self::Alpha(a), Self::Alpha(b)) => a.cmp(b),
            // SemVer 2.0: numeric identifiers always have lower precedence than non-numeric.
            (Self::Numeric(_), Self::Alpha(_)) => Ordering::Less,
            (Self::Alpha(_), Self::Numeric(_)) => Ordering::Greater,
        }
    }
}

impl PartialOrd for PreIdent {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct SemVer {
    major: u64,
    minor: u64,
    patch: u64,
    pre: Vec<PreIdent>,
}

impl Ord for SemVer {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(other.major, other.minor, other.patch))
            .then_with(|| match (self.pre.is_empty(), other.pre.is_empty()) {
                (true, true) => Ordering::Equal,
                // Normal version > pre-release version.
                (true, false) => Ordering::Greater,
                (false, true) => Ordering::Less,
                (false, false) => self.pre.cmp(&other.pre),
            })
    }
}

impl PartialOrd for SemVer {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

fn parse_semver(raw: &str) -> Result<SemVer, String> {
    let trimmed = raw.trim();
    let no_v = trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed);
    let no_build = no_v.split('+').next().unwrap_or("");
    let (core, pre_str) = match no_build.split_once('-') {
        Some((c, p)) => (c, Some(p)),
        None => (no_build, None),
    };
    let mut parts = core.split('.');
    let major = parts
        .next()
        .and_then(|p| p.parse::<u64>().ok())
        .ok_or_else(|| format!("バージョン形式が不正です: {raw}"))?;
    let minor = parts
        .next()
        .and_then(|p| p.parse::<u64>().ok())
        .ok_or_else(|| format!("バージョン形式が不正です: {raw}"))?;
    let patch = parts
        .next()
        .and_then(|p| p.parse::<u64>().ok())
        .ok_or_else(|| format!("バージョン形式が不正です: {raw}"))?;
    if parts.next().is_some() {
        return Err(format!("バージョン形式が不正です: {raw}"));
    }
    let pre = match pre_str {
        None => Vec::new(),
        Some("") => return Err(format!("バージョン形式が不正です: {raw}")),
        Some(rest) => rest
            .split('.')
            .map(|seg| {
                if seg.is_empty() {
                    return Err(format!("バージョン形式が不正です: {raw}"));
                }
                if seg.bytes().all(|b| b.is_ascii_digit()) {
                    seg.parse::<u64>()
                        .map(PreIdent::Numeric)
                        .map_err(|_| format!("バージョン形式が不正です: {raw}"))
                } else {
                    Ok(PreIdent::Alpha(seg.to_owned()))
                }
            })
            .collect::<Result<Vec<_>, _>>()?,
    };
    Ok(SemVer {
        major,
        minor,
        patch,
        pre,
    })
}

pub fn normalize_version(raw: &str) -> String {
    let trimmed = raw.trim();
    trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed)
        .to_owned()
}

pub fn is_newer_version(current: &str, latest: &str) -> Result<bool, String> {
    let cur = parse_semver(current)?;
    let lat = parse_semver(latest)?;
    Ok(lat > cur)
}

pub fn extract_expected_sha256(asset_digest: Option<&str>, release_body: &str) -> Option<String> {
    extract_expected_sha256_for_asset(asset_digest, release_body, None)
}

fn sha256_tokens(line: &str) -> impl Iterator<Item = &str> {
    line.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|token| token.len() == 64 && token.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// Platform / archive words that tell release-note checksum lines apart.
const ASSET_KIND_TAGS: &[&str] = &["windows", "linux", "macos", "tar.gz", "zip"];

fn asset_kind_tags(asset_name: &str) -> Vec<&'static str> {
    let lower = asset_name.to_ascii_lowercase();
    ASSET_KIND_TAGS.iter().copied().filter(|tag| lower.contains(tag)).collect()
}

/// SHA-256 for a release asset: the GitHub `digest` (`sha256:<hex>`) when present, otherwise a
/// 64-hex token from the release notes. With `asset_name`, a line naming that asset
/// (`SHA256SUMS`-style `<hex>  <name>` or a Markdown table row) wins, and a generic
/// `SHA-256 ...` line that only mentions another platform / archive (e.g. `(zip)` when looking
/// for the Linux `.tar.gz`) is skipped, so a body listing several assets never yields the wrong hash.
pub fn extract_expected_sha256_for_asset(
    asset_digest: Option<&str>,
    release_body: &str,
    asset_name: Option<&str>,
) -> Option<String> {
    if let Some(digest) = asset_digest {
        let trimmed = digest.trim();
        let hex = trimmed
            .strip_prefix("sha256:")
            .or_else(|| trimmed.strip_prefix("SHA256:"))?;
        if hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Some(hex.to_ascii_lowercase());
        }
        return None;
    }

    let name_lower = asset_name.map(str::to_ascii_lowercase).filter(|n| !n.is_empty());
    if let Some(name) = &name_lower {
        for line in release_body.lines() {
            if line.to_ascii_lowercase().contains(name.as_str())
                && let Some(token) = sha256_tokens(line).next()
            {
                return Some(token.to_ascii_lowercase());
            }
        }
    }
    let ours = asset_name.map(asset_kind_tags).unwrap_or_default();
    let mut explicit_matches: Vec<String> = Vec::new();
    let mut generic_matches: Vec<String> = Vec::new();
    for line in release_body.lines() {
        let lower = line.to_ascii_lowercase();
        if !lower.contains("sha-256") && !lower.contains("sha256") {
            continue;
        }
        let mentions = |tag: &&str| lower.contains(*tag);
        let mentions_any_tag = ASSET_KIND_TAGS.iter().any(mentions);
        let mentions_ours = !ours.is_empty() && ours.iter().any(mentions);
        let mentions_other = !ours.is_empty()
            && ASSET_KIND_TAGS.iter().filter(|t| !ours.contains(t)).any(mentions);
        if mentions_other && !mentions_ours {
            continue;
        }
        for token in sha256_tokens(line) {
            let hex = token.to_ascii_lowercase();
            if mentions_ours {
                if !explicit_matches.contains(&hex) {
                    explicit_matches.push(hex);
                }
            } else if (ours.is_empty() || !mentions_any_tag) && !generic_matches.contains(&hex) {
                generic_matches.push(hex);
            }
        }
    }
    if explicit_matches.len() == 1 {
        return explicit_matches.into_iter().next();
    }
    if explicit_matches.is_empty() && generic_matches.len() == 1 {
        return generic_matches.into_iter().next();
    }
    None
}

pub fn validate_trusted_https_url(raw: &str) -> Result<reqwest::Url, String> {
    let url = reqwest::Url::parse(raw).map_err(|e| format!("URL が不正です: {e}"))?;
    if url.scheme() != "https" {
        return Err(format!("HTTPS 以外の URL は許可されていません: {raw}"));
    }
    let Some(host) = url.host_str() else {
        return Err(format!("URL にホストがありません: {raw}"));
    };
    if !TRUSTED_HOSTS.iter().any(|h| host.eq_ignore_ascii_case(h)) {
        return Err(format!("信頼されていないホストです: {host}"));
    }
    Ok(url)
}

fn validate_loopback_http_url(raw: &str) -> Result<reqwest::Url, String> {
    let url = reqwest::Url::parse(raw).map_err(|e| format!("URL が不正です: {e}"))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(format!("http/https 以外の URL は許可されていません: {raw}"));
    }
    let Some(host) = url.host_str() else {
        return Err(format!("URL にホストがありません: {raw}"));
    };
    if host.eq_ignore_ascii_case("localhost") {
        return Ok(url);
    }
    let stripped = host.trim_start_matches('[').trim_end_matches(']');
    if let Ok(ip) = stripped.parse::<std::net::IpAddr>()
        && ip.is_loopback()
    {
        return Ok(url);
    }
    Err(format!("ループバック以外の URL は許可されていません: {raw}"))
}

pub fn validate_release_page_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("リリース URL が不正です。".to_owned());
    }
    let parsed = reqwest::Url::parse(trimmed).map_err(|e| format!("リリース URL が不正です: {e}"))?;
    if parsed.scheme() != "https"
        || parsed.port().is_some()
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || !parsed
            .host_str()
            .is_some_and(|h| h.eq_ignore_ascii_case("github.com"))
    {
        return Err("許可されていないリリース URL です。".to_owned());
    }
    let normalized = parsed.as_str();
    let expected_prefix = format!("{GITHUB_REPO_URL}/");
    if !normalized.starts_with(&expected_prefix) && normalized != GITHUB_REPO_URL {
        return Err("許可されていないリリース URL です。".to_owned());
    }
    Ok(parsed.into())
}

pub fn open_release_page_in_browser(url: &str) -> Result<(), String> {
    let validated = validate_release_page_url(url)?;
    #[cfg(target_os = "windows")]
    let spawn_res = {
        let system_root = std::env::var_os("SystemRoot")
            .or_else(|| std::env::var_os("WINDIR"))
            .unwrap_or_else(|| std::ffi::OsString::from(r"C:\Windows"));
        let rundll32 = PathBuf::from(system_root)
            .join("System32")
            .join("rundll32.exe");
        std::process::Command::new(rundll32)
            .args(["url.dll,FileProtocolHandler", &validated])
            .spawn()
    };
    #[cfg(target_os = "macos")]
    let spawn_res = std::process::Command::new("open").arg(&validated).spawn();
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    let spawn_res = std::process::Command::new("xdg-open").arg(&validated).spawn();

    spawn_res
        .map(|_| ())
        .map_err(|e| format!("ブラウザの起動に失敗しました: {e}"))
}

#[derive(Clone)]
pub struct UpdaterClient {
    latest_release_url: String,
    loopback_only: bool,
    retry_delay: Duration,
}

impl UpdaterClient {
    pub fn production() -> Self {
        Self {
            latest_release_url: DEFAULT_LATEST_RELEASE_URL.to_owned(),
            loopback_only: false,
            retry_delay: Duration::from_millis(250),
        }
    }

    pub fn for_test_loopback(latest_release_url: String) -> Result<Self, String> {
        let _ = validate_loopback_http_url(&latest_release_url)?;
        Ok(Self {
            latest_release_url,
            loopback_only: true,
            retry_delay: Duration::ZERO,
        })
    }

    fn validate_url(&self, raw: &str) -> Result<reqwest::Url, String> {
        if self.loopback_only {
            validate_loopback_http_url(raw)
        } else {
            validate_trusted_https_url(raw)
        }
    }

    fn build_http_client(&self, timeout: Duration) -> Result<reqwest::Client, String> {
        let loopback_only = self.loopback_only;
        let user_agent = format!("emuera-rs/{}", env!("CARGO_PKG_VERSION"));
        let policy = reqwest::redirect::Policy::custom(move |attempt| {
            if attempt.previous().len() > 5 {
                return attempt.error("リダイレクト回数が上限を超えました。");
            }
            let valid = if loopback_only {
                validate_loopback_http_url(attempt.url().as_str())
            } else {
                validate_trusted_https_url(attempt.url().as_str())
            };
            if let Err(err) = valid {
                attempt.error(err)
            } else {
                attempt.follow()
            }
        });
        let mut builder = reqwest::Client::builder()
            .user_agent(user_agent)
            .connect_timeout(Duration::from_secs(15))
            .timeout(timeout)
            .redirect(policy);
        if loopback_only {
            builder = builder.no_proxy();
        }
        builder
            .build()
            .map_err(|e| format!("HTTP クライアントの初期化に失敗しました: {e}"))
    }
}

#[derive(Deserialize)]
struct GitHubRelease {
    tag_name: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    html_url: Option<String>,
    #[serde(default)]
    published_at: Option<String>,
    #[serde(default)]
    assets: Vec<GitHubAsset>,
}

#[derive(Deserialize)]
struct GitHubAsset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: Option<u64>,
    #[serde(default)]
    digest: Option<String>,
}

fn probe_dir_writable(dir: &Path) -> Result<(), String> {
    let pid = std::process::id();
    let probe = dir.join(format!(".emuera-update-probe-{pid}.tmp"));
    fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(&probe)
        .map_err(|e| format!("書き込み権限確認に失敗しました: {e}"))?;
    let _ = fs::remove_file(&probe);
    Ok(())
}

// IPC errors remain strings for compatibility. The dialog consumes this marker.
const RETRYABLE: &str = "[retryable] ";

fn network_error(message: String, retryable: bool) -> String {
    if retryable { format!("{RETRYABLE}{message}") } else { message }
}

fn transient_connection(error: &reqwest::Error) -> bool {
    use std::error::Error;
    use std::io::ErrorKind;

    if error.is_redirect() {
        return false;
    }
    if error.is_connect() || error.is_timeout() {
        return true;
    }
    let mut source = error.source();
    while let Some(cause) = source {
        if let Some(io) = cause.downcast_ref::<std::io::Error>()
            && matches!(io.kind(), ErrorKind::ConnectionReset | ErrorKind::ConnectionAborted
                | ErrorKind::UnexpectedEof | ErrorKind::BrokenPipe)
        {
            return true;
        }
        source = cause.source();
    }
    false
}

fn transient_http(resp: &reqwest::Response) -> bool {
    let status = resp.status();
    resp.headers().get("x-ratelimit-remaining").is_none_or(|v| v != "0")
        && (status.is_server_error() || matches!(status.as_u16(), 408 | 429))
}

pub async fn check_for_updates_with(
    client: &UpdaterClient,
    state: &UpdaterState,
    current_version: &str,
    exe_path: &Path,
) -> Result<UpdateCheckResult, String> {
    check_for_updates_for_os(client, state, current_version, exe_path, std::env::consts::OS).await
}

/// [`check_for_updates_with`] for an explicit `target_os` (`"windows"`, `"linux"`, ...), so every
/// platform's asset selection is testable on any host. Only the Windows build can replace itself;
/// Linux reports the `.tar.gz` asset and its checksum for a manual download.
pub async fn check_for_updates_for_os(
    client: &UpdaterClient,
    state: &UpdaterState,
    current_version: &str,
    exe_path: &Path,
    target_os: &str,
) -> Result<UpdateCheckResult, String> {
    let (cancel, _guard) = state.try_begin_operation()?;
    let url = client.validate_url(&client.latest_release_url)?;
    let http = client.build_http_client(Duration::from_secs(30))?;

    let send_fut = http
        .get(url)
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28")
        .send();

    let resp = tokio::select! {
        _ = cancel.cancelled() => return Err("更新の確認を中断しました。".to_owned()),
        res = send_fut => res.map_err(|e| network_error(format!("GitHub Releases への接続に失敗しました: {e}"), transient_connection(&e)))?,
    };

    let status = resp.status();
    if status == reqwest::StatusCode::NOT_FOUND {
        return Err("公開済みのリリースが見つかりませんでした。".to_owned());
    }
    if status == reqwest::StatusCode::FORBIDDEN
        && resp
            .headers()
            .get("x-ratelimit-remaining")
            .and_then(|v| v.to_str().ok())
            == Some("0")
    {
        return Err("GitHub API のレート制限に達しました。しばらく時間をおいてから再試行してください。".to_owned());
    }
    if !status.is_success() {
        return Err(network_error(format!(
            "リリース情報の取得に失敗しました (HTTP {})。",
            status.as_u16()
        ), transient_http(&resp)));
    }

    let release_bytes = tokio::select! {
        _ = cancel.cancelled() => return Err("更新の確認を中断しました。".to_owned()),
        res = resp.bytes() => res.map_err(|e| network_error(format!("GitHub Releases への接続に失敗しました: {e}"), true))?,
    };

    let release: GitHubRelease = serde_json::from_slice(&release_bytes)
        .map_err(|e| format!("リリース情報の JSON 解析に失敗しました: {e}"))?;
    let latest_version = normalize_version(&release.tag_name);
    let current_norm = normalize_version(current_version);
    let update_available = is_newer_version(&current_norm, &release.tag_name)?;
    let release_notes = release.body.unwrap_or_default();
    let release_name = release
        .name
        .filter(|n| !n.trim().is_empty())
        .unwrap_or_else(|| release.tag_name.clone());
    let release_url = release
        .html_url
        .filter(|u| validate_release_page_url(u).is_ok())
        .unwrap_or_else(|| format!("{GITHUB_REPO_URL}/releases"));

    let suffix = target_asset_suffix_for_os(target_os);
    let asset = suffix.and_then(|suffix| {
        release.assets.into_iter().find(|a| a.name.to_ascii_lowercase().ends_with(suffix))
    });

    let (asset_name, download_url, asset_size, expected_sha256) = match asset {
        Some(a) => {
            let sha = extract_expected_sha256_for_asset(a.digest.as_deref(), &release_notes, Some(&a.name));
            (Some(a.name), Some(a.browser_download_url), a.size, sha)
        }
        None => (None, None, None, None),
    };

    let exe_dir = exe_path
        .parent()
        .ok_or_else(|| "実行ファイルのフォルダが特定できません。".to_owned())?;

    let (can_self_update, self_update_block_reason) = if target_os == "linux" {
        (
            false,
            Some(if download_url.is_some() {
                "Linux 版はアプリ内の自動置換アップデートに対応していません。リリースページから .tar.gz をダウンロードし、SHA-256 チェックサムを確認してから展開・置き換えてください。".to_owned()
            } else {
                "このリリースに Linux x64 用 .tar.gz アセットが含まれていません。リリースページを確認してください。".to_owned()
            }),
        )
    } else if target_os != "windows" || !cfg!(target_os = "windows") {
        (
            false,
            Some("自動置換アップデートは Windows x64 版のみ対応しています。リリースページから手動でダウンロードしてください。".to_owned()),
        )
    } else if download_url.is_none() {
        (
            false,
            Some("このリリースに Windows x64 用 ZIP アセットが含まれていません。".to_owned()),
        )
    } else if expected_sha256.is_none() {
        (
            false,
            Some("リリースの SHA-256 チェックサムが見つからないため自動適用できません。リリースページから手動でダウンロードしてください。".to_owned()),
        )
    } else if let Some(dl) = &download_url
        && client.validate_url(dl).is_err()
    {
        (
            false,
            Some("ダウンロード URL が信頼されたホストではありません。".to_owned()),
        )
    } else if probe_dir_writable(exe_dir).is_err() {
        (
            false,
            Some("インストール先フォルダへの書き込み権限がありません。書き込み可能なフォルダへ移動するか、手動で更新してください。".to_owned()),
        )
    } else {
        (true, None)
    };

    if update_available
        && can_self_update
        && let (Some(dl), Some(sha)) = (download_url.clone(), expected_sha256.clone())
    {
        state.store_verified(Some(VerifiedRelease {
            tag_name: release.tag_name.clone(),
            latest_version: latest_version.clone(),
            download_url: dl,
            expected_sha256: sha,
            asset_size,
        }));
    } else {
        state.store_verified(None);
    }

    Ok(UpdateCheckResult {
        current_version: current_norm,
        latest_version,
        tag_name: release.tag_name,
        update_available,
        release_name,
        release_notes,
        release_url,
        published_at: release.published_at,
        asset_name,
        download_url,
        asset_size,
        expected_sha256,
        can_self_update,
        self_update_block_reason,
    })
}

fn read_le_u16(buf: &[u8], offset: usize) -> Result<u16, String> {
    let bytes: [u8; 2] = buf
        .get(offset..offset + 2)
        .and_then(|s| s.try_into().ok())
        .ok_or_else(|| "ZIP ファイルが破損しています (u16 範囲外)。".to_owned())?;
    Ok(u16::from_le_bytes(bytes))
}

fn read_le_u32(buf: &[u8], offset: usize) -> Result<u32, String> {
    let bytes: [u8; 4] = buf
        .get(offset..offset + 4)
        .and_then(|s| s.try_into().ok())
        .ok_or_else(|| "ZIP ファイルが破損しています (u32 範囲外)。".to_owned())?;
    Ok(u32::from_le_bytes(bytes))
}

fn normalize_zip_entry_path(raw: &str) -> Result<Option<String>, String> {
    if raw.contains('\0') || raw.contains(':') {
        return Err(format!("ZIP 内のパスが不正です: {raw}"));
    }
    let normalized = raw.replace('\\', "/");
    if normalized.starts_with('/') {
        return Err(format!("ZIP 内の絶対パスは許可されていません: {raw}"));
    }
    if normalized.ends_with('/') {
        return Ok(None);
    }
    let segments: Vec<&str> = normalized.split('/').collect();
    if segments.is_empty() || segments.iter().any(|s| s.is_empty() || *s == "." || *s == "..") {
        return Err(format!("ZIP 内の相対パスが不正です: {raw}"));
    }
    Ok(Some(normalized))
}

pub fn extract_release_zip(zip_bytes: &[u8]) -> Result<Vec<(String, Vec<u8>)>, String> {
    if zip_bytes.len() < 22 {
        return Err("ZIP ファイルサイズが小さすぎます。".to_owned());
    }
    let search_start = zip_bytes.len().saturating_sub(65_557);
    let eocd_pos = (search_start..=zip_bytes.len() - 22)
        .rev()
        .find(|&i| &zip_bytes[i..i + 4] == b"PK\x05\x06")
        .ok_or_else(|| "ZIP End of Central Directory が見つかりません。".to_owned())?;

    let disk_num = read_le_u16(zip_bytes, eocd_pos + 4)?;
    let cd_disk = read_le_u16(zip_bytes, eocd_pos + 6)?;
    let entries_on_disk = read_le_u16(zip_bytes, eocd_pos + 8)?;
    let total_entries = read_le_u16(zip_bytes, eocd_pos + 10)?;
    let cd_size = read_le_u32(zip_bytes, eocd_pos + 12)?;
    let cd_offset = read_le_u32(zip_bytes, eocd_pos + 16)?;

    if disk_num != 0
        || cd_disk != 0
        || entries_on_disk != total_entries
        || total_entries == u16::MAX
        || cd_size == u32::MAX
        || cd_offset == u32::MAX
    {
        return Err("ZIP64 または分割 ZIP 形式には対応していません。".to_owned());
    }
    let total_entries = usize::from(total_entries);
    if total_entries == 0 {
        return Err("ZIP ファイルが空です。".to_owned());
    }
    if total_entries > MAX_ZIP_ENTRIES {
        return Err(format!(
            "ZIP 内のエントリ数が上限 ({MAX_ZIP_ENTRIES}) を超えています。"
        ));
    }

    let cd_start = usize::try_from(cd_offset).map_err(|_| "ZIP オフセット超過".to_owned())?;
    let cd_end = cd_start
        .checked_add(usize::try_from(cd_size).map_err(|_| "ZIP サイズ超過".to_owned())?)
        .filter(|&end| end <= eocd_pos)
        .ok_or_else(|| "ZIP Central Directory の範囲が不正です。".to_owned())?;

    let mut pos = cd_start;
    let mut total_extracted = 0usize;
    let mut raw_entries: Vec<(String, Vec<u8>)> = Vec::with_capacity(total_entries);

    for _ in 0..total_entries {
        if pos + 46 > cd_end || &zip_bytes[pos..pos + 4] != b"PK\x01\x02" {
            return Err("ZIP Central Directory ヘッダが破損しています。".to_owned());
        }
        let flags = read_le_u16(zip_bytes, pos + 8)?;
        if flags & 1 != 0 {
            return Err("暗号化された ZIP エントリには対応していません。".to_owned());
        }
        let method = read_le_u16(zip_bytes, pos + 10)?;
        let expected_crc = read_le_u32(zip_bytes, pos + 16)?;
        let comp_size = read_le_u32(zip_bytes, pos + 20)? as usize;
        let uncomp_size = read_le_u32(zip_bytes, pos + 24)? as usize;
        let name_len = usize::from(read_le_u16(zip_bytes, pos + 28)?);
        let extra_len = usize::from(read_le_u16(zip_bytes, pos + 30)?);
        let comment_len = usize::from(read_le_u16(zip_bytes, pos + 32)?);
        let lfh_offset = usize::try_from(read_le_u32(zip_bytes, pos + 42)?)
            .map_err(|_| "ZIP LFH オフセット超過".to_owned())?;

        let name_end = pos + 46 + name_len;
        let next_pos = name_end + extra_len + comment_len;
        if next_pos > cd_end {
            return Err("ZIP Central Directory エントリが範囲外です。".to_owned());
        }
        let raw_name = std::str::from_utf8(&zip_bytes[pos + 46..name_end])
            .map_err(|_| "ZIP 内のファイル名が有効な UTF-8 ではありません。".to_owned())?;
        pos = next_pos;

        let Some(clean_path) = normalize_zip_entry_path(raw_name)? else {
            continue;
        };

        if uncomp_size > MAX_ENTRY_BYTES {
            return Err(format!(
                "ZIP エントリ '{clean_path}' がサイズ上限を超えています。"
            ));
        }
        total_extracted = total_extracted
            .checked_add(uncomp_size)
            .filter(|&sum| sum <= MAX_TOTAL_EXTRACTED_BYTES)
            .ok_or_else(|| "ZIP 展開後の合計サイズが上限を超えています。".to_owned())?;

        if lfh_offset + 30 > cd_start || &zip_bytes[lfh_offset..lfh_offset + 4] != b"PK\x03\x04" {
            return Err(format!("ZIP ローカルヘッダが破損しています: {clean_path}"));
        }
        let lfh_name_len = usize::from(read_le_u16(zip_bytes, lfh_offset + 26)?);
        let lfh_extra_len = usize::from(read_le_u16(zip_bytes, lfh_offset + 28)?);
        let data_start = lfh_offset + 30 + lfh_name_len + lfh_extra_len;
        let data_end = data_start
            .checked_add(comp_size)
            .filter(|&end| end <= cd_start)
            .ok_or_else(|| format!("ZIP データ範囲が不正です: {clean_path}"))?;
        let comp_slice = &zip_bytes[data_start..data_end];

        let out = match method {
            0 => {
                if comp_size != uncomp_size {
                    return Err(format!("無圧縮エントリのサイズが一致しません: {clean_path}"));
                }
                comp_slice.to_vec()
            }
            8 => {
                let mut dec = DeflateDecoder::new(comp_slice).take(uncomp_size as u64 + 1);
                let mut buf = Vec::with_capacity(uncomp_size);
                dec.read_to_end(&mut buf)
                    .map_err(|e| format!("ZIP 展開エラー ({clean_path}): {e}"))?;
                if buf.len() != uncomp_size {
                    return Err(format!("展開サイズが一致しません: {clean_path}"));
                }
                buf
            }
            other => {
                return Err(format!(
                    "未対応の ZIP 圧縮方式 ({other}) です: {clean_path}"
                ));
            }
        };

        let actual_crc = crc32fast::hash(&out);
        if actual_crc != expected_crc {
            return Err(format!("ZIP CRC-32 が一致しません: {clean_path}"));
        }
        raw_entries.push((clean_path, out));
    }

    if raw_entries.is_empty() {
        return Err("ZIP 内にファイルが含まれていません。".to_owned());
    }

    // Strip single shared top-level directory prefix if all entries are inside it.
    let shared_prefix = raw_entries.first().and_then(|(p, _)| p.split_once('/')).and_then(|(first, _)| {
        let prefix = format!("{first}/");
        raw_entries
            .iter()
            .all(|(p, _)| p.starts_with(&prefix))
            .then_some(prefix)
    });

    let mut seen = HashSet::new();
    let mut normalized_entries = Vec::with_capacity(raw_entries.len());
    for (path, bytes) in raw_entries {
        let rel = match &shared_prefix {
            Some(prefix) => path.strip_prefix(prefix).unwrap_or(&path),
            None => &path,
        };
        if rel.is_empty() || rel.contains('/') {
            continue;
        }
        if !seen.insert(rel.to_ascii_lowercase()) {
            return Err(format!("ZIP 内に重複するファイルがあります: {rel}"));
        }
        normalized_entries.push((rel.to_owned(), bytes));
    }
    Ok(normalized_entries)
}

fn is_game_dir(dir: &Path) -> bool {
    let Ok(entries) = fs::read_dir(dir) else {
        return false;
    };
    let mut has_csv = false;
    let mut has_erb = false;
    for entry in entries.flatten() {
        if !entry.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        let name = entry.file_name();
        let s = name.to_string_lossy();
        if s.eq_ignore_ascii_case("csv") {
            has_csv = true;
        } else if s.eq_ignore_ascii_case("erb") {
            has_erb = true;
        }
    }
    has_csv && has_erb
}

pub fn plan_replacements(
    exe_path: &Path,
    extracted: Vec<(String, Vec<u8>)>,
) -> Result<Vec<(String, PathBuf, Vec<u8>)>, String> {
    let exe_dir = exe_path
        .parent()
        .ok_or_else(|| "実行ファイルのフォルダが特定できません。".to_owned())?;
    let exe_label = exe_path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "emuera-rs.exe".to_owned());
    let game_dir = is_game_dir(exe_dir);

    let mut main_new: Option<Vec<u8>> = None;
    let mut main_legacy: Option<Vec<u8>> = None;
    let mut planned = Vec::new();

    for (name, bytes) in extracted {
        if name.eq_ignore_ascii_case("emuera-rs.exe") {
            if !bytes.starts_with(b"MZ") {
                return Err("更新アーカイブ内の emuera-rs.exe が有効な実行ファイルではありません。".to_owned());
            }
            main_new = Some(bytes);
        } else if name.eq_ignore_ascii_case("emuera-tauri.exe") {
            if !bytes.starts_with(b"MZ") {
                return Err("更新アーカイブ内の emuera-tauri.exe が有効な実行ファイルではありません。".to_owned());
            }
            main_legacy = Some(bytes);
        } else if name.eq_ignore_ascii_case("emuera-cli.exe") {
            if !bytes.starts_with(b"MZ") {
                return Err("更新アーカイブ内の emuera-cli.exe が有効な実行ファイルではありません。".to_owned());
            }
            let target = exe_dir.join("emuera-cli.exe");
            if !game_dir || target.exists() {
                planned.push(("emuera-cli.exe".to_owned(), target, bytes));
            }
        } else if name.eq_ignore_ascii_case("LLM_GUIDE.md") {
            let target = exe_dir.join("LLM_GUIDE.md");
            if !game_dir || target.exists() {
                planned.push(("LLM_GUIDE.md".to_owned(), target, bytes));
            }
        } else if name.eq_ignore_ascii_case("COMFYUI_GUIDE.md") {
            let target = exe_dir.join("COMFYUI_GUIDE.md");
            if !game_dir || target.exists() {
                planned.push(("COMFYUI_GUIDE.md".to_owned(), target, bytes));
            }
        } else if name.eq_ignore_ascii_case("CPU_IMAGE_GUIDE.md") {
            let target = exe_dir.join("CPU_IMAGE_GUIDE.md");
            if !game_dir || target.exists() {
                planned.push(("CPU_IMAGE_GUIDE.md".to_owned(), target, bytes));
            }
        } else if name.eq_ignore_ascii_case("README.md") {
            if !game_dir {
                planned.push(("README.md".to_owned(), exe_dir.join("README.md"), bytes));
            }
        } else if name.eq_ignore_ascii_case("README.ja.md") {
            if !game_dir {
                planned.push(("README.ja.md".to_owned(), exe_dir.join("README.ja.md"), bytes));
            }
        } else if name.eq_ignore_ascii_case("LICENSE") && !game_dir {
            planned.push(("LICENSE".to_owned(), exe_dir.join("LICENSE"), bytes));
        }
    }

    let main_bytes = main_new
        .or(main_legacy)
        .ok_or_else(|| "更新アーカイブに emuera-rs.exe が含まれていません。".to_owned())?;
    planned.insert(0, (exe_label, exe_path.to_path_buf(), main_bytes));
    Ok(planned)
}

fn allocate_backup_path(dst: &Path) -> PathBuf {
    let base_name = dst
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let parent = dst.parent().unwrap_or_else(|| Path::new("."));
    let primary = parent.join(format!("{base_name}.old"));
    if !primary.exists() || fs::remove_file(&primary).is_ok() {
        return primary;
    }
    let pid = std::process::id();
    for idx in 1..=64 {
        let candidate = parent.join(format!("{base_name}.old.{pid}.{idx}"));
        if !candidate.exists() {
            return candidate;
        }
    }
    parent.join(format!("{base_name}.old.{pid}"))
}

fn replace_staged_files(items: &[(PathBuf, PathBuf)]) -> Result<(), String> {
    let mut applied: Vec<(PathBuf, Option<PathBuf>)> = Vec::with_capacity(items.len());
    for (src, dst) in items {
        let backup = if dst.exists() {
            let bak = allocate_backup_path(dst);
            if let Err(err) = fs::rename(dst, &bak) {
                rollback_replacements(applied);
                return Err(format!(
                    "既存ファイル '{}' の退避に失敗しました: {err}",
                    dst.display()
                ));
            }
            Some(bak)
        } else {
            None
        };
        if let Err(err) = fs::rename(src, dst) {
            if let Some(bak) = &backup {
                let _ = fs::rename(bak, dst);
            }
            rollback_replacements(applied);
            return Err(format!(
                "ファイル '{}' の配置に失敗しました: {err}",
                dst.display()
            ));
        }
        applied.push((dst.clone(), backup));
    }
    Ok(())
}

fn rollback_replacements(applied: Vec<(PathBuf, Option<PathBuf>)>) {
    for (dst, backup) in applied.into_iter().rev() {
        let _ = fs::remove_file(&dst);
        if let Some(bak) = backup {
            let _ = fs::rename(&bak, &dst);
        }
    }
}

async fn download_once(
    http: &reqwest::Client,
    dl_url: &reqwest::Url,
    verified: &VerifiedRelease,
    zip_path: &Path,
    cancel: &CancelToken,
    emit: &impl Fn(UpdateProgressEvent),
) -> Result<String, String> {
    emit(UpdateProgressEvent {
        stage: "downloading".to_owned(),
        message: "アップデートをダウンロード中…".to_owned(),
        downloaded_bytes: 0,
        total_bytes: verified.asset_size,
    });

    let mut resp = tokio::select! {
        _ = cancel.cancelled() => return Err("アップデートを中断しました。".to_owned()),
        res = http.get(dl_url.clone()).send() => res.map_err(|e| network_error(format!("ダウンロード接続エラー: {e}"), transient_connection(&e)))?,
    };
    if !resp.status().is_success() {
        return Err(network_error(format!(
            "アップデートのダウンロードに失敗しました (HTTP {})。",
            resp.status().as_u16()
        ), transient_http(&resp)));
    }

    let total_bytes = resp.content_length().or(verified.asset_size);
    if let Some(len) = total_bytes
        && len > MAX_ZIP_BYTES
    {
        return Err("リリースアーカイブが上限サイズ (256 MiB) を超えています。".to_owned());
    }

    {
        use std::io::Write;
        let mut out = fs::File::create(zip_path)
            .map_err(|e| format!("ダウンロード一時ファイルの作成に失敗しました: {e}"))?;
        let mut hasher = Sha256::new();
        let mut downloaded = 0u64;
        let mut next_emit = PROGRESS_EMIT_BYTES;

        loop {
            let chunk = tokio::select! {
                _ = cancel.cancelled() => return Err("アップデートを中断しました。".to_owned()),
                res = resp.chunk() => res.map_err(|e| network_error(format!("ダウンロード受信エラー: {e}"), true))?,
            };
            let Some(bytes) = chunk else { break };
            downloaded = downloaded.saturating_add(bytes.len() as u64);
            if downloaded > MAX_ZIP_BYTES {
                return Err("ダウンロードサイズが上限 (256 MiB) を超えました。".to_owned());
            }
            out.write_all(&bytes)
                .map_err(|e| format!("一時ファイルへの書き込みに失敗しました: {e}"))?;
            hasher.update(&bytes);
            if downloaded >= next_emit {
                next_emit = downloaded + PROGRESS_EMIT_BYTES;
                emit(UpdateProgressEvent {
                    stage: "downloading".to_owned(),
                    message: "アップデートをダウンロード中…".to_owned(),
                    downloaded_bytes: downloaded,
                    total_bytes,
                });
            }
        }
        out.flush()
            .map_err(|e| format!("一時ファイルのフラッシュに失敗しました: {e}"))?;

        emit(UpdateProgressEvent {
            stage: "downloading".to_owned(),
            message: "アップデートをダウンロード中…".to_owned(),
            downloaded_bytes: downloaded,
            total_bytes: Some(downloaded),
        });
        emit(UpdateProgressEvent {
            stage: "verifying".to_owned(),
            message: "SHA-256 チェックサムを検証中…".to_owned(),
            downloaded_bytes: downloaded,
            total_bytes: total_bytes.or(Some(downloaded)),
        });

        Ok(format!("{:x}", hasher.finalize()))
    }
}

pub async fn apply_update_with(
    client: &UpdaterClient,
    state: &UpdaterState,
    tag_name: &str,
    exe_path: &Path,
    emit: impl Fn(UpdateProgressEvent) + Send + Sync,
) -> Result<ApplyUpdateResult, String> {
    let (cancel, _guard) = state.try_begin_operation()?;
    let verified = state.get_verified(tag_name).ok_or_else(|| {
        "検証済みの更新情報がありません。先に「更新を確認」を実行してください。".to_owned()
    })?;

    let dl_url = client.validate_url(&verified.download_url)?;
    let exe_dir = exe_path
        .parent()
        .ok_or_else(|| "実行ファイルのフォルダが特定できません。".to_owned())?;
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or_default();
    let staging_dir = exe_dir.join(format!(
        ".emuera-update-staging-{}-{ts}",
        std::process::id()
    ));
    fs::create_dir_all(&staging_dir)
        .map_err(|e| format!("一時フォルダの作成に失敗しました: {e}"))?;
    let _staging_guard = StagingDirGuard(staging_dir.clone());

    let staged_files_dir = staging_dir.join("files");
    fs::create_dir_all(&staged_files_dir)
        .map_err(|e| format!("一時展開フォルダの作成に失敗しました: {e}"))?;
    let zip_path = staging_dir.join("update.zip");

    let http = client.build_http_client(Duration::from_secs(600))?;
    let mut retries = 0;
    let actual_sha256 = loop {
        match download_once(&http, &dl_url, &verified, &zip_path, &cancel, &emit).await {
            Err(err) if retries < 2 && err.starts_with(RETRYABLE) => {
                retries += 1;
                tokio::select! {
                    _ = cancel.cancelled() => return Err("アップデートを中断しました。".to_owned()),
                    _ = tokio::time::sleep(client.retry_delay * retries) => {}
                }
            }
            result => break result?,
        }
    };
    if actual_sha256 != verified.expected_sha256 {
        state.store_verified(None);
        return Err(format!(
            "SHA-256 チェックサムが一致しません (期待: {}, 実際: {actual_sha256})。",
            verified.expected_sha256
        ));
    }
    emit(UpdateProgressEvent {
        stage: "verified".to_owned(),
        message: "SHA-256 チェックサムを確認しました。".to_owned(),
        downloaded_bytes: 0,
        total_bytes: None,
    });

    if cancel.is_cancelled() {
        return Err("アップデートを中断しました。".to_owned());
    }

    emit(UpdateProgressEvent {
        stage: "extracting".to_owned(),
        message: "アーカイブを展開・検証中…".to_owned(),
        downloaded_bytes: 0,
        total_bytes: None,
    });

    let zip_bytes =
        fs::read(&zip_path).map_err(|e| format!("一時アーカイブの読み込みに失敗しました: {e}"))?;
    let reread_sha256 = format!("{:x}", Sha256::digest(&zip_bytes));
    if reread_sha256 != verified.expected_sha256 {
        state.store_verified(None);
        return Err(format!(
            "一時アーカイブの再検証で SHA-256 チェックサムが一致しません (期待: {}, 実際: {reread_sha256})。",
            verified.expected_sha256
        ));
    }
    let planned = extract_release_zip(&zip_bytes)
        .and_then(|files| plan_replacements(exe_path, files))
        .inspect_err(|_| state.store_verified(None))?;

    let mut staged_pairs = Vec::with_capacity(planned.len());
    let mut replaced_files = Vec::with_capacity(planned.len());
    for (idx, (label, dst, bytes)) in planned.into_iter().enumerate() {
        let src = staged_files_dir.join(format!("{idx}.bin"));
        fs::write(&src, &bytes)
            .map_err(|e| format!("一時ファイルの書き出しに失敗しました ({label}): {e}"))?;
        staged_pairs.push((src, dst));
        replaced_files.push(label);
    }

    if cancel.is_cancelled() {
        return Err("アップデートを中断しました。".to_owned());
    }

    state.set_applying_locked(true);
    emit(UpdateProgressEvent {
        stage: "applying".to_owned(),
        message: "新しいファイルを適用中…".to_owned(),
        downloaded_bytes: 0,
        total_bytes: None,
    });

    replace_staged_files(&staged_pairs)?;
    state.store_verified(None);

    Ok(ApplyUpdateResult {
        updated_version: verified.latest_version,
        replaced_files,
        restarting: false,
    })
}

pub fn cleanup_old_update_files_in(exe_path: &Path) {
    let Some(dir) = exe_path.parent() else {
        return;
    };
    let exe_name = exe_path
        .file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase());
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if entry.file_type().is_ok_and(|t| t.is_dir()) {
            if name.starts_with(".emuera-update-staging-") {
                let _ = fs::remove_dir_all(&path);
            }
            continue;
        }
        let is_backup_for = |base: &str| {
            let prefix = format!("{base}.old");
            name == prefix || name.starts_with(&format!("{prefix}."))
        };
        let should_clean = exe_name.as_deref().is_some_and(is_backup_for)
            || is_backup_for("emuera-rs.exe")
            || is_backup_for("emuera-tauri.exe")
            || is_backup_for("emuera-cli.exe")
            || is_backup_for("readme.md")
            || is_backup_for("readme.ja.md")
            || is_backup_for("license")
            || is_backup_for("llm_guide.md")
            || is_backup_for("comfyui_guide.md")
            || is_backup_for("cpu_image_guide.md");
        if should_clean {
            let _ = fs::remove_file(&path);
        }
    }
}

pub fn cleanup_old_update_files() {
    if let Ok(exe) = std::env::current_exe() {
        cleanup_old_update_files_in(&exe);
    }
}

pub fn spawn_restarted_exe_after_exit(exe_path: &Path) -> Result<(), String> {
    std::process::Command::new(exe_path)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("再起動に失敗しました: {e}"))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use flate2::{Compression, write::DeflateEncoder};
    use std::io::Write;

    pub(crate) fn build_test_zip(entries: &[(&str, &[u8], bool)]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut cd = Vec::new();
        for &(name, data, deflate) in entries {
            let lfh_offset = out.len() as u32;
            let crc = crc32fast::hash(data);
            let comp = if deflate {
                let mut enc = DeflateEncoder::new(Vec::new(), Compression::default());
                enc.write_all(data).unwrap();
                enc.finish().unwrap()
            } else {
                data.to_vec()
            };
            let method = if deflate { 8u16 } else { 0u16 };
            let name_bytes = name.as_bytes();
            // LFH
            out.extend_from_slice(b"PK\x03\x04");
            out.extend_from_slice(&20u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&method.to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes());
            out.extend_from_slice(&crc.to_le_bytes());
            out.extend_from_slice(&(comp.len() as u32).to_le_bytes());
            out.extend_from_slice(&(data.len() as u32).to_le_bytes());
            out.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(name_bytes);
            out.extend_from_slice(&comp);

            // CD
            cd.extend_from_slice(b"PK\x01\x02");
            cd.extend_from_slice(&20u16.to_le_bytes());
            cd.extend_from_slice(&20u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&method.to_le_bytes());
            cd.extend_from_slice(&0u32.to_le_bytes());
            cd.extend_from_slice(&crc.to_le_bytes());
            cd.extend_from_slice(&(comp.len() as u32).to_le_bytes());
            cd.extend_from_slice(&(data.len() as u32).to_le_bytes());
            cd.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u32.to_le_bytes());
            cd.extend_from_slice(&lfh_offset.to_le_bytes());
            cd.extend_from_slice(name_bytes);
        }
        let cd_offset = out.len() as u32;
        let cd_size = cd.len() as u32;
        out.extend_from_slice(&cd);
        // EOCD
        out.extend_from_slice(b"PK\x05\x06");
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        out.extend_from_slice(&cd_size.to_le_bytes());
        out.extend_from_slice(&cd_offset.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out
    }

    #[test]
    fn semver_comparison_handles_prefixes_and_prereleases() {
        assert!(is_newer_version("0.1.4", "v0.1.5").unwrap());
        assert!(is_newer_version("0.1.9", "v0.1.10").unwrap());
        assert!(is_newer_version("0.1.5-rc.1", "v0.1.5").unwrap());
        assert!(!is_newer_version("0.1.5", "v0.1.5-rc.1").unwrap());
        assert!(!is_newer_version("0.1.4", "v0.1.4").unwrap());
        assert!(!is_newer_version("0.1.5", "v0.1.4").unwrap());
        assert!(is_newer_version("0.1.4", "invalid").is_err());
    }

    #[test]
    fn sha256_extraction_prefers_digest_then_body_and_rejects_missing() {
        let hex = "555d73033f785cc1df6a0f32b9e41093820a224ad84ff5ce3545fcc183a2ce20";
        assert_eq!(
            extract_expected_sha256(Some(&format!("sha256:{}", hex.to_uppercase())), "").as_deref(),
            Some(hex)
        );
        assert_eq!(
            extract_expected_sha256(Some("sha256:bad"), "SHA-256 (zip): `abc`"),
            None
        );
        assert_eq!(
            extract_expected_sha256(
                None,
                &format!("### Checksum\nSHA-256 (zip): `{}`\n", hex.to_uppercase())
            )
            .as_deref(),
            Some(hex)
        );
        assert_eq!(extract_expected_sha256(None, "no checksum here"), None);
    }

    const WIN_HEX: &str = "1111111111111111111111111111111111111111111111111111111111111111";
    const LINUX_HEX: &str = "2222222222222222222222222222222222222222222222222222222222222222";

    #[test]
    fn target_asset_suffix_covers_windows_and_linux_only() {
        assert_eq!(target_asset_suffix_for_os("windows"), Some("-windows-x64.zip"));
        assert_eq!(target_asset_suffix_for_os("linux"), Some("-linux-x64.tar.gz"));
        assert_eq!(target_asset_suffix_for_os("macos"), None);
        assert_eq!(target_asset_suffix_for_os(""), None);
    }

    #[test]
    fn sha256_extraction_matches_the_named_asset_in_multi_asset_notes() {
        let win = "emuera-rs-v0.1.9-windows-x64.zip";
        let linux = "emuera-rs-v0.1.9-linux-x64.tar.gz";
        // SHA256SUMS.txt pasted into the notes.
        let sums = format!("```\n{WIN_HEX}  {win}\n{LINUX_HEX}  {linux}\n```");
        assert_eq!(extract_expected_sha256_for_asset(None, &sums, Some(win)).as_deref(), Some(WIN_HEX));
        assert_eq!(extract_expected_sha256_for_asset(None, &sums, Some(linux)).as_deref(), Some(LINUX_HEX));
        // Markdown table.
        let table = format!("| Asset | SHA-256 |\n|---|---|\n| `{win}` | `{WIN_HEX}` |\n| `{linux}` | `{LINUX_HEX}` |");
        assert_eq!(extract_expected_sha256_for_asset(None, &table, Some(linux)).as_deref(), Some(LINUX_HEX));
        assert_eq!(extract_expected_sha256_for_asset(None, &table, Some(win)).as_deref(), Some(WIN_HEX));
        // Generic per-archive lines without the file name.
        let generic = format!("SHA-256 (zip): `{WIN_HEX}`\nSHA-256 (tar.gz): `{LINUX_HEX}`");
        assert_eq!(extract_expected_sha256_for_asset(None, &generic, Some(linux)).as_deref(), Some(LINUX_HEX));
        assert_eq!(extract_expected_sha256_for_asset(None, &generic, Some(win)).as_deref(), Some(WIN_HEX));
        // A Windows-only checksum must not be used for the Linux archive.
        let only_win = format!("SHA-256 (zip): `{WIN_HEX}`");
        assert_eq!(extract_expected_sha256_for_asset(None, &only_win, Some(linux)), None);
        // A single untagged checksum still applies (older single-asset notes).
        let plain = format!("SHA-256: {LINUX_HEX}");
        assert_eq!(extract_expected_sha256_for_asset(None, &plain, Some(linux)).as_deref(), Some(LINUX_HEX));
        // Multiple unmarked checksums under section headings are ambiguous and must yield None.
        let ambiguous = format!("### Windows\nSHA-256: {WIN_HEX}\n\n### Linux\nSHA-256: {LINUX_HEX}");
        assert_eq!(extract_expected_sha256_for_asset(None, &ambiguous, Some(linux)), None);
        assert_eq!(extract_expected_sha256_for_asset(None, &ambiguous, Some(win)), None);
        // The asset digest always wins.
        assert_eq!(
            extract_expected_sha256_for_asset(Some(&format!("sha256:{LINUX_HEX}")), &sums, Some(win)).as_deref(),
            Some(LINUX_HEX)
        );
    }

    async fn serve_release_once(body: String) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = Vec::new();
            let mut chunk = [0u8; 1024];
            while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
                let n = sock.read(&mut chunk).await.unwrap();
                if n == 0 { break; }
                buf.extend_from_slice(&chunk[..n]);
            }
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            sock.write_all(head.as_bytes()).await.unwrap();
            sock.write_all(body.as_bytes()).await.unwrap();
            let _ = sock.shutdown().await;
        });
        format!("http://{addr}/repos/emuera/releases/latest")
    }

    fn multi_asset_release(base: &str, with_linux: bool) -> String {
        let mut assets = vec![serde_json::json!({
            "name": "emuera-rs-v0.1.9-windows-x64.zip",
            "browser_download_url": format!("{base}/dl/emuera-rs-v0.1.9-windows-x64.zip"),
            "size": 1234,
        })];
        if with_linux {
            assets.push(serde_json::json!({
                "name": "emuera-rs-v0.1.9-linux-x64.tar.gz",
                "browser_download_url": format!("{base}/dl/emuera-rs-v0.1.9-linux-x64.tar.gz"),
            }));
        }
        serde_json::json!({
            "tag_name": "v0.1.9",
            "name": "v0.1.9",
            "body": format!("## Checksums\n\n{WIN_HEX}  emuera-rs-v0.1.9-windows-x64.zip\n{LINUX_HEX}  emuera-rs-v0.1.9-linux-x64.tar.gz\n"),
            "html_url": "https://github.com/shihou1115/emuera-rs/releases/tag/v0.1.9",
            "assets": assets,
        }).to_string()
    }

    async fn check_on(target_os: &str, with_linux: bool) -> UpdateCheckResult {
        let base = "http://127.0.0.1:9";
        let url = serve_release_once(multi_asset_release(base, with_linux)).await;
        let client = UpdaterClient::for_test_loopback(url).unwrap();
        let state = UpdaterState::default();
        let exe_dir = std::env::temp_dir().join(format!("emuera-updater-os-{target_os}-{}", std::process::id()));
        std::fs::create_dir_all(&exe_dir).unwrap();
        let result = check_for_updates_for_os(&client, &state, "0.1.8", &exe_dir.join("emuera-tauri"), target_os)
            .await
            .unwrap();
        let _ = std::fs::remove_dir_all(&exe_dir);
        result
    }

    #[tokio::test]
    async fn check_for_updates_on_linux_reports_tar_gz_for_manual_download() {
        let r = check_on("linux", true).await;
        assert!(r.update_available);
        assert_eq!(r.asset_name.as_deref(), Some("emuera-rs-v0.1.9-linux-x64.tar.gz"));
        assert_eq!(r.download_url.as_deref(), Some("http://127.0.0.1:9/dl/emuera-rs-v0.1.9-linux-x64.tar.gz"));
        assert_eq!(r.asset_size, None);
        assert_eq!(r.expected_sha256.as_deref(), Some(LINUX_HEX));
        assert_eq!(r.release_url, "https://github.com/shihou1115/emuera-rs/releases/tag/v0.1.9");
        assert!(!r.can_self_update);
        let reason = r.self_update_block_reason.unwrap();
        assert!(reason.contains("Linux") && reason.contains(".tar.gz") && reason.contains("SHA-256"), "{reason}");
    }

    #[tokio::test]
    async fn check_for_updates_on_linux_without_tar_gz_explains_missing_asset() {
        let r = check_on("linux", false).await;
        assert_eq!(r.asset_name, None);
        assert_eq!(r.expected_sha256, None);
        assert!(!r.can_self_update);
        assert!(r.self_update_block_reason.unwrap().contains(".tar.gz"));
    }

    #[tokio::test]
    async fn check_for_updates_on_windows_picks_zip_and_its_checksum() {
        let r = check_on("windows", true).await;
        assert_eq!(r.asset_name.as_deref(), Some("emuera-rs-v0.1.9-windows-x64.zip"));
        assert_eq!(r.asset_size, Some(1234));
        assert_eq!(r.expected_sha256.as_deref(), Some(WIN_HEX));
        // Self-replace needs the real Windows build (and a writable install folder).
        assert_eq!(r.can_self_update, cfg!(target_os = "windows"), "{:?}", r.self_update_block_reason);
    }

    #[tokio::test]
    async fn check_for_updates_on_unsupported_os_offers_no_asset() {
        let r = check_on("macos", true).await;
        assert_eq!(r.asset_name, None);
        assert!(!r.can_self_update);
        assert!(r.self_update_block_reason.is_some());
    }

    #[test]
    fn url_validation_rejects_untrusted_hosts_and_http() {
        assert!(validate_trusted_https_url("https://api.github.com/repos/a/b").is_ok());
        assert!(validate_trusted_https_url("https://release-assets.githubusercontent.com/file").is_ok());
        assert!(validate_trusted_https_url("http://api.github.com/repos/a/b").is_err());
        assert!(validate_trusted_https_url("https://evil.example.com/emuera.zip").is_err());

        assert!(validate_release_page_url("https://github.com/shihou1115/emuera-rs/releases/tag/v0.1.5").is_ok());
        assert!(validate_release_page_url("https://github.com/other/repo/releases").is_err());
        assert!(validate_release_page_url("https://github.com/shihou1115/emuera-rs/releases bad").is_err());
        // Checked after URL normalization: dot segments, ports and userinfo cannot escape the repo.
        assert!(validate_release_page_url("https://github.com/shihou1115/emuera-rs/../../evil/repo").is_err());
        assert!(validate_release_page_url("https://github.com:8443/shihou1115/emuera-rs/releases").is_err());
        assert!(validate_release_page_url("https://x:y@github.com/shihou1115/emuera-rs/releases").is_err());
        assert!(validate_release_page_url("https://github.com/shihou1115/emuera-rs-evil/releases").is_err());
        assert!(validate_release_page_url("https://github.com/shihou1115/emuera-rs").is_ok());
    }

    #[test]
    fn zip_extraction_supports_store_deflate_strips_prefix_and_blocks_traversal() {
        let zip = build_test_zip(&[
            ("emuera-rs-v0.1.5-windows-x64/emuera-tauri.exe", b"MZ-new-tauri", true),
            ("emuera-rs-v0.1.5-windows-x64/README.md", b"# Emuera", false),
        ]);
        let files = extract_release_zip(&zip).unwrap();
        assert_eq!(files.len(), 2);
        assert_eq!(files[0], ("emuera-tauri.exe".to_owned(), b"MZ-new-tauri".to_vec()));
        assert_eq!(files[1], ("README.md".to_owned(), b"# Emuera".to_vec()));

        let bad_zip = build_test_zip(&[("../evil.exe", b"MZ", false)]);
        assert!(extract_release_zip(&bad_zip).is_err());

        let abs_zip = build_test_zip(&[("C:/evil.exe", b"MZ", false)]);
        assert!(extract_release_zip(&abs_zip).is_err());

        let mut bad_crc = build_test_zip(&[("emuera-tauri.exe", b"MZ-ok", false)]);
        let idx = bad_crc.windows(5).position(|w| w == b"MZ-ok").unwrap();
        bad_crc[idx + 3] = b'X';
        assert!(extract_release_zip(&bad_crc).is_err());
    }

    #[test]
    fn v0_1_7_release_zip_with_bundled_demo_extracts_and_plans_root_files() {
        let top = "emuera-rs-v0.1.7-windows-x64";
        let root_files: [(&str, &[u8]); 7] = [
            ("emuera-rs.exe", b"MZ-rs-v0.1.7"),
            ("emuera-cli.exe", b"MZ-cli-v0.1.7"),
            ("README.md", b"# emuera-rs"),
            ("README.ja.md", b"# emuera-rs ja"),
            ("LICENSE", b"license"),
            ("LLM_GUIDE.md", b"llm guide"),
            ("COMFYUI_GUIDE.md", b"comfyui guide"),
        ];
        let demo_files = [
            "README.md",
            "mock_playtest.json",
            "CSV/ABL.CSV",
            "CSV/BASE.CSV",
            "CSV/CFLAG.CSV",
            "CSV/CHARA0.CSV",
            "CSV/CHARA1.CSV",
            "CSV/CHARA2.CSV",
            "CSV/CHARA3.CSV",
            "CSV/CSTR.CSV",
            "CSV/GAMEBASE.CSV",
            "CSV/MARK.CSV",
            "CSV/TALENT.CSV",
            "ERB/00_LLM.ERH",
            "ERB/PARAM.ERB",
            "ERB/SYSTEM.ERB",
            "ERB/TALK.ERB",
            "ERB/UTIL.ERB",
        ];
        let mut names = Vec::new();
        for (name, _) in &root_files {
            names.push(format!("{top}/{name}"));
        }
        for rel in &demo_files {
            names.push(format!("{top}/examples/llm-demo/{rel}"));
        }
        let demo_data = b"demo file".as_slice();
        let entries: Vec<(&str, &[u8], bool)> = names
            .iter()
            .enumerate()
            .map(|(i, name)| {
                let data = root_files.get(i).map_or(demo_data, |(_, d)| *d);
                (name.as_str(), data, true)
            })
            .collect();
        assert_eq!(entries.len(), 25);
        assert!(entries.len() <= MAX_ZIP_ENTRIES);

        // Nested examples/llm-demo/* entries (including the demo README.md) are skipped
        // without clashing with the root README.md; only the 7 root files remain.
        let files = extract_release_zip(&build_test_zip(&entries)).unwrap();
        assert_eq!(files.len(), root_files.len());
        for ((name, data), (expected_name, expected_data)) in files.iter().zip(root_files.iter()) {
            assert_eq!(name, expected_name);
            assert_eq!(data.as_slice(), *expected_data);
        }
        assert!(files.iter().all(|(name, _)| !name.contains('/')));

        let base = std::env::temp_dir().join(format!("emuera-upd-v017-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        let plan = plan_replacements(&base.join("emuera-rs.exe"), files).unwrap();
        let planned: Vec<_> = plan.iter().map(|(n, _, _)| n.as_str()).collect();
        assert_eq!(
            planned,
            ["emuera-rs.exe", "emuera-cli.exe", "README.md", "README.ja.md", "LICENSE", "LLM_GUIDE.md", "COMFYUI_GUIDE.md"]
        );
        for (_, target, _) in &plan {
            assert_eq!(target.parent(), Some(base.as_path()));
        }
        assert_eq!(plan[2].2, b"# emuera-rs");
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn plan_replacements_protects_game_readme_and_cleanup_removes_backups() {
        let base = std::env::temp_dir().join(format!("emuera-upd-unit-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);

        // Standalone portable folder
        let portable = base.join("portable");
        fs::create_dir_all(&portable).unwrap();
        let main_exe = portable.join("emuera-rs.exe");
        let extracted = vec![
            ("emuera-cli.exe".into(), b"MZ2".to_vec()),
            ("emuera-rs.exe".into(), b"MZ1".to_vec()),
            ("README.md".into(), b"new readme".to_vec()),
            ("README.ja.md".into(), b"new readme ja".to_vec()),
            ("LICENSE".into(), b"new license".to_vec()),
            ("LLM_GUIDE.md".into(), b"new guide".to_vec()),
            ("COMFYUI_GUIDE.md".into(), b"new comfy guide".to_vec()),
            ("CPU_IMAGE_GUIDE.md".into(), b"new cpu guide".to_vec()),
            ("unexpected.dll".into(), b"ignored".to_vec()),
        ];
        let plan = plan_replacements(&main_exe, extracted.clone()).unwrap();
        let names: Vec<_> = plan.iter().map(|(n, _, _)| n.as_str()).collect();
        assert_eq!(names, ["emuera-rs.exe", "emuera-cli.exe", "README.md", "README.ja.md", "LICENSE", "LLM_GUIDE.md", "COMFYUI_GUIDE.md", "CPU_IMAGE_GUIDE.md"]);

        // Legacy archives containing emuera-tauri.exe still update an emuera-rs.exe install
        let legacy_plan = plan_replacements(
            &main_exe,
            vec![("emuera-tauri.exe".into(), b"MZ-legacy".to_vec())],
        )
        .unwrap();
        assert_eq!(legacy_plan.len(), 1);
        assert_eq!(legacy_plan[0].0, "emuera-rs.exe");
        assert_eq!(legacy_plan[0].1, main_exe);
        assert_eq!(legacy_plan[0].2, b"MZ-legacy");

        // Era game folder with renamed exe keeps game README / LICENSE untouched
        let game_dir = base.join("game");
        fs::create_dir_all(game_dir.join("CSV")).unwrap();
        fs::create_dir_all(game_dir.join("ERB")).unwrap();
        fs::write(game_dir.join("README.md"), b"game readme").unwrap();
        fs::write(game_dir.join("README.ja.md"), b"game readme ja").unwrap();
        let custom_exe = game_dir.join("Emuera.exe");
        let game_plan = plan_replacements(&custom_exe, extracted).unwrap();
        assert_eq!(game_plan.len(), 1);
        assert_eq!(game_plan[0].0, "Emuera.exe");
        assert_eq!(game_plan[0].1, custom_exe);

        // Rollback test when 2nd move fails
        fs::write(&custom_exe, b"MZ-old").unwrap();
        let src_ok = base.join("src1.bin");
        fs::write(&src_ok, b"MZ-new").unwrap();
        let src_missing = base.join("does-not-exist.bin");
        let err = replace_staged_files(&[
            (src_ok, custom_exe.clone()),
            (src_missing, game_dir.join("emuera-cli.exe")),
        ])
        .unwrap_err();
        assert!(!err.is_empty());
        assert_eq!(fs::read(&custom_exe).unwrap(), b"MZ-old");

        // Cleanup removes .old and staging dirs, keeps game README & user saves
        fs::write(game_dir.join("Emuera.exe.old"), b"old").unwrap();
        fs::write(game_dir.join("emuera-rs.exe.old"), b"old").unwrap();
        fs::write(game_dir.join("emuera-tauri.exe.old"), b"old").unwrap();
        fs::write(game_dir.join("README.ja.md.old"), b"old").unwrap();
        fs::create_dir_all(game_dir.join(".emuera-update-staging-123")).unwrap();
        fs::write(game_dir.join("save00.sav"), b"keep").unwrap();
        cleanup_old_update_files_in(&custom_exe);
        assert!(!game_dir.join("Emuera.exe.old").exists());
        assert!(!game_dir.join("emuera-rs.exe.old").exists());
        assert!(!game_dir.join("emuera-tauri.exe.old").exists());
        assert!(!game_dir.join("README.ja.md.old").exists());
        assert!(!game_dir.join(".emuera-update-staging-123").exists());
        assert_eq!(fs::read(game_dir.join("README.md")).unwrap(), b"game readme");
        assert_eq!(fs::read(game_dir.join("README.ja.md")).unwrap(), b"game readme ja");
        assert_eq!(fs::read(game_dir.join("save00.sav")).unwrap(), b"keep");

        let _ = fs::remove_dir_all(&base);
    }
}
