//! v0.1.8 Track B: opens a game source file at a line in the configured external editor
//! (`docs/V0_1_8_CONTRACTS.md` §2.3–§2.5).
//!
//! The command template is tokenized *before* placeholders are substituted, so a substituted path can
//! never create, split or merge arguments. There is no shell anywhere in this module: no `cmd /C`, no
//! `sh -c`, no composed command line and no `Command::raw_arg`.

// `IpcError` is the contract envelope (docs/V0_1_8_CONTRACTS.md §0); its size is fixed by that contract.
#![allow(clippy::result_large_err)]

use std::{
    fs, io,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicU64, Ordering},
};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, State};

use crate::commands::SessionHost;
use crate::patch_apply::{ResolveMode, resolve_source_path};
use crate::session::AppSession;
use crate::ui_error::IpcError;

/// Longest accepted template, in bytes.
pub const MAX_TEMPLATE_BYTES: usize = 1024;
const SETTINGS_FILE: &str = "editor.json";

/// Program stems that are shells or script hosts (checked case-insensitively, before and after PATH resolution).
pub const SHELL_DENY_LIST: &[&str] = &[
    "cmd", "powershell", "powershell_ise", "pwsh", "sh", "bash", "zsh", "fish", "dash", "csh",
    "tcsh", "ksh", "mksh", "busybox", "wsl", "conhost", "wscript", "cscript", "mshta", "rundll32",
    "regsvr32", "osascript", "env", "start", "xargs", "python", "python2", "python3", "pythonw",
    "py", "node", "nodejs", "deno", "bun", "perl", "ruby", "php", "lua", "luajit", "awk", "gawk",
    "nawk", "mawk", "sed", "tclsh", "wish",
];
/// Characters rejected in arguments to `.cmd` / `.bat` programs.
pub const BATCH_METACHARACTERS: &[char] = &['"', '%', '!', '^', '&', '|', '<', '>', '\r', '\n'];
const WINDOWS_EXTENSIONS: &[&str] = &["exe", "com", "cmd", "bat"];

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EditorSettings {
    /// e.g. `code -g "{file}:{line}:{column}"`. `None`/empty = OS default.
    #[serde(default)]
    pub command_template: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OpenSourceLocationRequest {
    pub epoch: u64,
    /// Game-relative path, as shown in `file:line`.
    pub file: String,
    #[serde(default)]
    pub line: Option<u32>,
    #[serde(default)]
    pub column: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OpenerKind { Template, OsDefault }

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OpenSourceLocationResult {
    pub opener: OpenerKind,
    /// False for `OsDefault`: OS associations cannot jump to a line.
    pub line_honored: bool,
}

// ------------------------------------------------------------------------------------------------
// Template parsing (§2.4)

/// One piece of a template argument.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TemplatePart {
    Literal(String),
    File,
    Line,
    Column,
    Dir,
}

/// A tokenized template: the program and the arguments (each a sequence of parts).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedTemplate {
    pub program: String,
    pub args: Vec<Vec<TemplatePart>>,
}

/// Values substituted into the placeholders.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Substitutions {
    pub file: String,
    pub line: u32,
    pub column: u32,
    pub dir: String,
}

fn template_invalid(reason: &str) -> IpcError {
    IpcError::new("editor.template_invalid", vec![reason.to_owned()], format!("エディタのコマンド設定が不正です: {reason}"))
}

/// Splits the template into raw tokens: whitespace separates, `"…"` groups, `""` inside quotes is `"`.
fn tokenize(template: &str) -> Result<Vec<String>, IpcError> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut started = false;
    let mut quoted = false;
    let mut chars = template.chars().peekable();
    while let Some(ch) = chars.next() {
        if quoted {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    current.push('"');
                } else {
                    quoted = false;
                }
            } else {
                current.push(ch);
            }
        } else if ch == '"' {
            quoted = true;
            started = true;
        } else if ch.is_whitespace() {
            if started {
                tokens.push(std::mem::take(&mut current));
                started = false;
            }
        } else {
            current.push(ch);
            started = true;
        }
    }
    if quoted {
        return Err(template_invalid("引用符が閉じていません"));
    }
    if started {
        tokens.push(current);
    }
    Ok(tokens)
}

fn parse_parts(token: &str) -> Result<Vec<TemplatePart>, IpcError> {
    let mut parts = Vec::new();
    let mut literal = String::new();
    let mut chars = token.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '{' if chars.peek() == Some(&'{') => {
                chars.next();
                literal.push('{');
            }
            '}' if chars.peek() == Some(&'}') => {
                chars.next();
                literal.push('}');
            }
            '{' => {
                let mut name = String::new();
                loop {
                    match chars.next() {
                        Some('}') => break,
                        Some(c) => name.push(c),
                        None => return Err(template_invalid("{ が閉じていません")),
                    }
                }
                let part = match name.as_str() {
                    "file" => TemplatePart::File,
                    "line" => TemplatePart::Line,
                    "column" => TemplatePart::Column,
                    "dir" => TemplatePart::Dir,
                    _ => return Err(template_invalid(&format!("不明なプレースホルダ {{{name}}}"))),
                };
                if !literal.is_empty() {
                    parts.push(TemplatePart::Literal(std::mem::take(&mut literal)));
                }
                parts.push(part);
            }
            '}' => return Err(template_invalid("対応する { のない }")),
            _ => literal.push(ch),
        }
    }
    if !literal.is_empty() || parts.is_empty() {
        parts.push(TemplatePart::Literal(literal));
    }
    Ok(parts)
}

/// Tokenizes the template (never substituted text) and parses its placeholders.
pub fn parse_template(template: &str) -> Result<ParsedTemplate, IpcError> {
    if template.len() > MAX_TEMPLATE_BYTES {
        return Err(template_invalid("長すぎます"));
    }
    let tokens = tokenize(template)?;
    let Some((program, args)) = tokens.split_first() else { return Err(template_invalid("プログラムがありません")) };
    let program_parts = parse_parts(program)?;
    let program = match program_parts.as_slice() {
        [TemplatePart::Literal(text)] if !text.trim().is_empty() => text.clone(),
        _ => return Err(template_invalid("プログラム名にプレースホルダは使えません")),
    };
    let args = args.iter().map(|token| parse_parts(token)).collect::<Result<_, _>>()?;
    Ok(ParsedTemplate { program, args })
}

impl ParsedTemplate {
    /// Substitutes inside the already-split arguments; one template argument is always one argv element.
    pub fn expand(&self, values: &Substitutions) -> Vec<String> {
        self.args.iter().map(|parts| parts.iter().map(|part| match part {
            TemplatePart::Literal(text) => text.clone(),
            TemplatePart::File => values.file.clone(),
            TemplatePart::Line => values.line.to_string(),
            TemplatePart::Column => values.column.to_string(),
            TemplatePart::Dir => values.dir.clone(),
        }).collect()).collect()
    }

    fn literal_text(&self) -> impl Iterator<Item = &str> {
        self.args.iter().flatten().filter_map(|part| match part {
            TemplatePart::Literal(text) => Some(text.as_str()),
            _ => None,
        })
    }
}

fn shell_forbidden(program: &str) -> IpcError {
    IpcError::new("editor.shell_forbidden", vec![program.to_owned()],
        format!("シェルやスクリプト実行環境はエディタとして指定できません: {program}"))
}

fn is_denied_stem(stem: &str) -> bool {
    if SHELL_DENY_LIST.contains(&stem) {
        return true;
    }
    const VERSIONED_PREFIXES: &[&str] = &["python", "pythonw", "perl", "ruby", "php", "lua", "node"];
    VERSIONED_PREFIXES.iter().any(|prefix| {
        stem.strip_prefix(prefix)
            .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit() || b == b'.'))
    })
}

fn check_single_path_allowed(program: &Path, report_as: &str) -> Result<(), IpcError> {
    let raw = program.to_string_lossy();
    let basename = raw.rsplit(['/', '\\']).next().unwrap_or(raw.as_ref());
    let lower_base = basename.to_ascii_lowercase();
    let stem = Path::new(basename)
        .file_stem()
        .map(|s| s.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    if is_denied_stem(&stem) || is_denied_stem(&lower_base) {
        return Err(shell_forbidden(report_as));
    }
    Ok(())
}

/// Rejects shells and script hosts by file stem (case-insensitive), including symlink targets.
pub fn check_program_allowed(program: &Path) -> Result<(), IpcError> {
    let raw = program.to_string_lossy();
    check_single_path_allowed(program, &raw)?;
    if let Ok(canonical) = fs::canonicalize(program)
        && canonical != program
    {
        check_single_path_allowed(&canonical, &raw)?;
    }
    Ok(())
}

/// True for `.cmd` / `.bat` programs (run through `cmd.exe` batch quoting by std).
pub fn is_batch_program(program: &Path) -> bool {
    program.extension().and_then(|ext| ext.to_str()).is_some_and(|ext| ext.eq_ignore_ascii_case("cmd") || ext.eq_ignore_ascii_case("bat"))
}

/// Rejects batch metacharacters in arguments to `.cmd` / `.bat` programs.
pub fn check_batch_args<'a>(args: impl IntoIterator<Item = &'a str>) -> Result<(), IpcError> {
    for arg in args {
        if let Some(ch) = arg.chars().find(|ch| BATCH_METACHARACTERS.contains(ch)) {
            return Err(IpcError::new("editor.unsafe_argument", vec![arg.to_owned(), ch.to_string()],
                format!(".cmd / .bat のエディタには使えない文字が引数に含まれています（{ch}）。Code.exe などの実行ファイルを直接指定してください")));
        }
    }
    Ok(())
}

fn program_not_found(program: &str) -> IpcError {
    IpcError::new("editor.program_not_found", vec![program.to_owned()], format!("エディタのプログラムが見つかりません: {program}"))
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn is_executable(path: &Path) -> bool {
    path.is_file()
}

/// Resolves the program through `PATH` (× `PATHEXT` on Windows, limited to `.exe/.com/.cmd/.bat`).
/// `windows` selects the Windows rules so they can be tested on every platform.
pub fn resolve_program_with(program: &str, path_var: Option<&std::ffi::OsStr>, pathext: Option<&str>, windows: bool) -> Option<PathBuf> {
    let program_path = Path::new(program);
    let allowed_ext = |path: &Path| path.extension().and_then(|e| e.to_str())
        .is_some_and(|ext| WINDOWS_EXTENSIONS.iter().any(|allowed| ext.eq_ignore_ascii_case(allowed)));
    let exts: Vec<String> = pathext.unwrap_or(".COM;.EXE;.BAT;.CMD").split(';')
        .map(|ext| ext.trim().trim_start_matches('.').to_ascii_lowercase())
        .filter(|ext| WINDOWS_EXTENSIONS.contains(&ext.as_str())).collect();
    let candidates_in = |base: &Path| -> Vec<PathBuf> {
        if !windows {
            return vec![base.to_owned()];
        }
        if program_path.extension().is_some() {
            return if allowed_ext(base) { vec![base.to_owned()] } else { Vec::new() };
        }
        exts.iter().map(|ext| {
            let mut name = base.as_os_str().to_owned();
            name.push(".");
            name.push(ext);
            PathBuf::from(name)
        }).collect()
    };
    let usable = |path: &Path| if windows { path.is_file() } else { is_executable(path) };
    if program_path.is_absolute() {
        return candidates_in(program_path).into_iter().find(|p| usable(p));
    }
    if program_path.components().count() != 1 {
        return None;
    }
    let path_var = path_var?;
    std::env::split_paths(path_var).filter(|dir| dir.is_absolute())
        .flat_map(|dir| candidates_in(&dir.join(program_path)))
        .find(|p| usable(p))
}

/// [`resolve_program_with`] for the current platform and environment.
pub fn resolve_program(program: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH");
    let pathext = std::env::var("PATHEXT").ok();
    resolve_program_with(program, path_var.as_deref(), pathext.as_deref(), cfg!(windows))
}

/// Validates a template the way `open_source_location` would (used by `save_editor_settings`).
pub fn validate_template(template: &str) -> Result<ParsedTemplate, IpcError> {
    let parsed = parse_template(template)?;
    check_program_allowed(Path::new(&parsed.program))?;
    let resolved = resolve_program(&parsed.program).ok_or_else(|| program_not_found(&parsed.program))?;
    check_program_allowed(&resolved)?;
    let canonical = fs::canonicalize(&resolved).ok();
    if let Some(canon) = canonical.as_deref() {
        check_program_allowed(canon)?;
    }
    if is_batch_program(&resolved) || canonical.as_deref().is_some_and(is_batch_program) {
        check_batch_args(parsed.literal_text())?;
    }
    Ok(parsed)
}

/// `\\?\C:\x` → `C:\x`, `\\?\UNC\s\x` → `\\s\x` when the simplified path still names the same file.
pub fn simplify_path(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    let simplified = if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{rest}"))
    } else if let Some(rest) = text.strip_prefix(r"\\?\")
        && rest.as_bytes().get(1) == Some(&b':')
    {
        PathBuf::from(rest)
    } else {
        return path.to_owned();
    };
    match simplified.canonicalize() {
        Ok(again) if again == path => simplified,
        _ => path.to_owned(),
    }
}

// ------------------------------------------------------------------------------------------------
// Spawning

/// Starts a process. The real implementation is [`SystemLauncher`]; tests record the calls.
pub trait Launcher {
    fn launch(&mut self, program: &Path, args: &[String], cwd: &Path) -> io::Result<()>;
}

/// Spawns detached with null stdio, no environment changes and without waiting.
pub struct SystemLauncher;

impl Launcher for SystemLauncher {
    fn launch(&mut self, program: &Path, args: &[String], cwd: &Path) -> io::Result<()> {
        let mut command = Command::new(program);
        command.args(args).current_dir(cwd).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            const DETACHED_PROCESS: u32 = 0x0000_0008;
            command.creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS);
        }
        command.spawn().map(drop)
    }
}

/// The OS "open with the associated program" launcher and its argument.
pub fn os_default_program() -> Option<PathBuf> {
    if cfg!(windows) {
        let root = std::env::var_os("SystemRoot").map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
        Some(root.join("explorer.exe"))
    } else if cfg!(target_os = "macos") {
        Some(PathBuf::from("/usr/bin/open"))
    } else {
        resolve_program("xdg-open")
    }
}

/// `open_source_location` without Tauri.
pub fn open_location(
    session: &AppSession, settings: &EditorSettings, request: &OpenSourceLocationRequest, launcher: &mut dyn Launcher,
) -> Result<OpenSourceLocationResult, IpcError> {
    let Some(game_dir) = session.game_dir() else {
        return Err(IpcError::new("editor.not_found", Vec::new(), "ゲームが読み込まれていません"));
    };
    if request.epoch != session.session_epoch() {
        return Err(IpcError::new("editor.epoch_mismatch", Vec::new(), "ゲームが再読込または切り替えられたため、この操作は無効です"));
    }
    let resolved = resolve_source_path(game_dir, session.save_dir(), &request.file, ResolveMode::Read)?;
    let path = simplify_path(&resolved.path);
    let spawn_failed = |error: io::Error| IpcError::new("editor.spawn_failed", vec![error.to_string()],
        format!("エディタを起動できませんでした: {error}")).retryable();
    let template = settings.command_template.as_deref().map(str::trim).filter(|t| !t.is_empty());
    let Some(template) = template else {
        let program = os_default_program().ok_or_else(|| program_not_found("xdg-open"))?;
        launcher.launch(&program, &[path.to_string_lossy().into_owned()], game_dir).map_err(spawn_failed)?;
        return Ok(OpenSourceLocationResult { opener: OpenerKind::OsDefault, line_honored: false });
    };
    let parsed = parse_template(template)?;
    check_program_allowed(Path::new(&parsed.program))?;
    let program = resolve_program(&parsed.program).ok_or_else(|| program_not_found(&parsed.program))?;
    check_program_allowed(&program)?;
    let canonical = fs::canonicalize(&program).ok();
    if let Some(canon) = canonical.as_deref() {
        check_program_allowed(canon)?;
    }
    let values = Substitutions {
        file: path.to_string_lossy().into_owned(),
        line: request.line.filter(|l| *l > 0).unwrap_or(1),
        column: request.column.filter(|c| *c > 0).unwrap_or(1),
        dir: path.parent().map(|dir| dir.to_string_lossy().into_owned()).unwrap_or_default(),
    };
    let args = parsed.expand(&values);
    if is_batch_program(&program) || canonical.as_deref().is_some_and(is_batch_program) {
        check_batch_args(args.iter().map(String::as_str))?;
    }
    launcher.launch(&program, &args, game_dir).map_err(spawn_failed)?;
    Ok(OpenSourceLocationResult { opener: OpenerKind::Template, line_honored: true })
}

// ------------------------------------------------------------------------------------------------
// Settings (§2.3)

/// Reads `<app_data>/editor.json` (missing or malformed → defaults).
pub fn load_settings(app_data_dir: &Path) -> EditorSettings {
    fs::read(app_data_dir.join(SETTINGS_FILE)).ok()
        .filter(|bytes| bytes.len() <= 64 * 1024)
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

/// Validates and writes `<app_data>/editor.json` atomically; returns the normalized settings.
pub fn store_settings(app_data_dir: &Path, settings: &EditorSettings) -> Result<EditorSettings, IpcError> {
    let template = settings.command_template.as_deref().map(str::trim).filter(|t| !t.is_empty()).map(str::to_owned);
    if let Some(template) = &template {
        validate_template(template)?;
    }
    let normalized = EditorSettings { command_template: template };
    let bytes = serde_json::to_vec_pretty(&normalized).map_err(|e| IpcError::from(e.to_string()))?;
    fs::create_dir_all(app_data_dir).map_err(|e| IpcError::from(e.to_string()))?;
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let temp = app_data_dir.join(format!(
        "{SETTINGS_FILE}-{}-{}.tmp",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    fs::write(&temp, &bytes)
        .and_then(|()| fs::rename(&temp, app_data_dir.join(SETTINGS_FILE)))
        .map_err(|e| {
            let _ = fs::remove_file(&temp);
            IpcError::from(e.to_string())
        })?;
    Ok(normalized)
}

fn app_data(app: &AppHandle) -> Result<PathBuf, IpcError> {
    app.path().app_data_dir().map_err(|e| IpcError::from(e.to_string()))
}

#[tauri::command(rename_all = "snake_case")]
pub async fn get_editor_settings(app: AppHandle) -> Result<EditorSettings, IpcError> {
    Ok(load_settings(&app_data(&app)?))
}

#[tauri::command(rename_all = "snake_case")]
pub async fn save_editor_settings(app: AppHandle, settings: EditorSettings) -> Result<EditorSettings, IpcError> {
    store_settings(&app_data(&app)?, &settings)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn open_source_location(
    app: AppHandle, host: State<'_, SessionHost>, request: OpenSourceLocationRequest,
) -> Result<OpenSourceLocationResult, IpcError> {
    let settings = load_settings(&app_data(&app)?);
    host.call_await(move |session| Ok(open_location(session, &settings, &request, &mut SystemLauncher))).await.map_err(IpcError::from)?
}
