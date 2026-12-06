//! v0.1.8 Track E: window geometry and zoom persistence (`app_data_dir()/ui_state.json`).
//!
//! Geometry is kept in physical pixels end to end: `Moved` / `Resized` deliver `PhysicalPosition` /
//! `PhysicalSize`, `available_monitors()` reports physical rects in the same virtual-screen space, and
//! the restore uses `set_size(PhysicalSize)` / `set_position(PhysicalPosition)`. Window events only
//! update the in-memory copy; the file is written on close (and whenever the frontend saves the zoom),
//! so dragging the window never blocks the event loop on disk I/O.

use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};

use serde::{Deserialize, Serialize};
use tauri::{Manager, PhysicalPosition, PhysicalSize, Runtime, State, WebviewWindow, Window, WindowEvent};

/// File name under `app_data_dir()`.
pub const UI_STATE_FILE: &str = "ui_state.json";
/// Smallest window restored (physical pixels).
pub const MIN_WINDOW_WIDTH: u32 = 480;
pub const MIN_WINDOW_HEIGHT: u32 = 360;
/// A saved window must show at least this much of itself on a monitor to stay there.
pub const MIN_VISIBLE_WIDTH: i64 = 100;
pub const MIN_VISIBLE_HEIGHT: i64 = 50;
pub const MIN_ZOOM: f64 = 0.5;
pub const MAX_ZOOM: f64 = 3.0;
const MAX_FILE_BYTES: u64 = 64 * 1024;

/// What `ui_state.json` holds. Every field is optional so older or partial files still load.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiPersistedState {
    pub x: Option<i32>,
    pub y: Option<i32>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub maximized: bool,
    pub zoom: Option<f64>,
}

/// A partial update from the frontend (`save_ui_state`). `None` keeps the stored value.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiStateUpdate {
    pub x: Option<i32>,
    pub y: Option<i32>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub maximized: Option<bool>,
    pub zoom: Option<f64>,
}

impl UiPersistedState {
    /// Applies `update` (zoom is clamped; a non-finite zoom is ignored).
    pub fn merge(&mut self, update: &UiStateUpdate) {
        if let Some(x) = update.x { self.x = Some(x); }
        if let Some(y) = update.y { self.y = Some(y); }
        if let Some(width) = update.width { self.width = Some(width); }
        if let Some(height) = update.height { self.height = Some(height); }
        if let Some(maximized) = update.maximized { self.maximized = maximized; }
        if let Some(zoom) = clamp_zoom(update.zoom) { self.zoom = Some(zoom); }
    }

    /// Drops values that can never be valid (non-finite / out-of-range zoom).
    #[must_use]
    pub fn sanitized(mut self) -> Self {
        self.zoom = clamp_zoom(self.zoom);
        self
    }
}

/// A monitor's rectangle in physical virtual-screen pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MonitorRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// Geometry to apply at startup. `position: None` lets the OS place the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RestoredGeometry {
    pub position: Option<(i32, i32)>,
    pub width: u32,
    pub height: u32,
}

/// `Some(zoom)` clamped to `0.5..=3.0`, or `None` for a missing / non-finite value.
pub fn clamp_zoom(zoom: Option<f64>) -> Option<f64> {
    zoom.filter(|z| z.is_finite()).map(|z| z.clamp(MIN_ZOOM, MAX_ZOOM))
}

fn clamp_size(width: u32, height: u32, monitor: Option<&MonitorRect>) -> (u32, u32) {
    let mut w = width.max(MIN_WINDOW_WIDTH);
    let mut h = height.max(MIN_WINDOW_HEIGHT);
    if let Some(m) = monitor {
        if m.width > 0 { w = w.min(m.width); }
        if m.height > 0 { h = h.min(m.height); }
    }
    (w, h)
}

/// Visible overlap (width, height) of a window rect with a monitor.
fn overlap(x: i64, y: i64, w: i64, h: i64, m: &MonitorRect) -> (i64, i64) {
    let (mx, my) = (i64::from(m.x), i64::from(m.y));
    let (mr, mb) = (mx + i64::from(m.width), my + i64::from(m.height));
    let ow = (x + w).min(mr) - x.max(mx);
    let oh = (y + h).min(mb) - y.max(my);
    (ow.max(0), oh.max(0))
}

/// Keeps a `len`-long span starting at `pos` inside `[start, start + extent)`.
fn clamp_axis(pos: i64, len: i64, start: i32, extent: u32) -> i32 {
    let start = i64::from(start);
    let max = start + i64::from(extent) - len;
    let value = if max < start { start } else { pos.clamp(start, max) };
    i32::try_from(value).unwrap_or(if value < 0 { i32::MIN } else { i32::MAX })
}

fn centered(m: &MonitorRect, w: u32, h: u32) -> (i32, i32) {
    let x = i64::from(m.x) + (i64::from(m.width) - i64::from(w)).max(0) / 2;
    let y = i64::from(m.y) + (i64::from(m.height) - i64::from(h)).max(0) / 2;
    (clamp_axis(x, i64::from(w), m.x, m.width), clamp_axis(y, i64::from(h), m.y, m.height))
}

/// Pure placement rule (unit-tested without a window):
///
/// - no saved size → `None` (keep the configured default);
/// - the size is at least 480×360 and at most the target monitor;
/// - a saved position that shows ≥ 100×50 px on some monitor stays on the monitor it overlaps most,
///   clamped fully inside it;
/// - otherwise (monitor disconnected, rect offscreen) the window is centered on `monitors[0]`
///   (callers put the primary monitor first);
/// - with no monitors at all, only the size is restored and the OS chooses the position.
pub fn clamp_window_geometry(saved: &UiPersistedState, monitors: &[MonitorRect]) -> Option<RestoredGeometry> {
    let (width, height) = (saved.width?, saved.height?);
    let monitors: Vec<&MonitorRect> = monitors.iter().filter(|m| m.width > 0 && m.height > 0).collect();
    let Some(primary) = monitors.first().copied() else {
        let (w, h) = clamp_size(width, height, None);
        return Some(RestoredGeometry { position: None, width: w, height: h });
    };
    let (Some(x), Some(y)) = (saved.x, saved.y) else {
        let (w, h) = clamp_size(width, height, Some(primary));
        return Some(RestoredGeometry { position: None, width: w, height: h });
    };
    let (raw_w, raw_h) = clamp_size(width, height, None);
    let (x, y, rw, rh) = (i64::from(x), i64::from(y), i64::from(raw_w), i64::from(raw_h));
    let need_w = MIN_VISIBLE_WIDTH.min(rw);
    let need_h = MIN_VISIBLE_HEIGHT.min(rh);
    let best = monitors.iter()
        .map(|m| (*m, overlap(x, y, rw, rh, m)))
        .filter(|(_, (ow, oh))| *ow >= need_w && *oh >= need_h)
        .max_by_key(|(_, (ow, oh))| ow * oh)
        .map(|(m, _)| m);
    match best {
        Some(m) => {
            let (w, h) = clamp_size(width, height, Some(m));
            let px = clamp_axis(x, i64::from(w), m.x, m.width);
            let py = clamp_axis(y, i64::from(h), m.y, m.height);
            Some(RestoredGeometry { position: Some((px, py)), width: w, height: h })
        }
        None => {
            let (w, h) = clamp_size(width, height, Some(primary));
            Some(RestoredGeometry { position: Some(centered(primary, w, h)), width: w, height: h })
        }
    }
}

// ------------------------------------------------------------------------------------------------
// File I/O

/// Reads `<dir>/ui_state.json`; a missing, oversized or malformed file yields the defaults.
pub fn load_ui_state(dir: &Path) -> UiPersistedState {
    let path = dir.join(UI_STATE_FILE);
    if fs::metadata(&path).map(|m| m.len() > MAX_FILE_BYTES).unwrap_or(true) {
        return UiPersistedState::default();
    }
    fs::read(&path).ok()
        .and_then(|bytes| serde_json::from_slice::<UiPersistedState>(&bytes).ok())
        .map(UiPersistedState::sanitized)
        .unwrap_or_default()
}

/// Writes `<dir>/ui_state.json` atomically (temp file in the same folder, then rename).
pub fn store_ui_state(dir: &Path, state: &UiPersistedState) -> io::Result<()> {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let bytes = serde_json::to_vec_pretty(&state.clone().sanitized()).map_err(io::Error::other)?;
    fs::create_dir_all(dir)?;
    let temp = dir.join(format!(
        "{UI_STATE_FILE}-{}-{}.tmp", std::process::id(), SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    let result = fs::write(&temp, &bytes).and_then(|()| fs::rename(&temp, dir.join(UI_STATE_FILE)));
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

// ------------------------------------------------------------------------------------------------
// Managed state + window hooks

/// In-memory UI state shared by the window-event hook and the two commands.
#[derive(Default)]
pub struct UiStateStore {
    dir: Mutex<Option<PathBuf>>,
    state: Mutex<UiPersistedState>,
    /// False until the startup restore ran, so creation-time resize events cannot overwrite the file.
    tracking: AtomicBool,
    dirty: AtomicBool,
}

impl UiStateStore {
    /// Loads `<dir>/ui_state.json` and remembers `dir` for later writes. Returns the loaded state.
    pub fn init(&self, dir: PathBuf) -> UiPersistedState {
        let loaded = load_ui_state(&dir);
        if let Ok(mut slot) = self.dir.lock() { *slot = Some(dir); }
        if let Ok(mut state) = self.state.lock() { *state = loaded.clone(); }
        loaded
    }

    pub fn snapshot(&self) -> UiPersistedState {
        self.state.lock().map(|s| s.clone()).unwrap_or_default()
    }

    /// Starts recording window geometry changes.
    pub fn start_tracking(&self) {
        self.tracking.store(true, Ordering::SeqCst);
    }

    /// Merges a frontend update and writes the file immediately.
    pub fn update(&self, update: &UiStateUpdate) -> Result<UiPersistedState, String> {
        let merged = {
            let mut state = self.state.lock().map_err(|e| e.to_string())?;
            state.merge(update);
            state.clone()
        };
        self.dirty.store(true, Ordering::SeqCst);
        self.flush().map_err(|e| e.to_string())?;
        Ok(merged)
    }

    /// Records the normal (restored) geometry, or only the maximized flag while maximized.
    pub fn record(&self, position: Option<(i32, i32)>, size: Option<(u32, u32)>, maximized: bool, minimized: bool) {
        if !self.tracking.load(Ordering::SeqCst) || minimized {
            return;
        }
        let Ok(mut state) = self.state.lock() else { return };
        let before = state.clone();
        state.maximized = maximized;
        if !maximized {
            if let Some((x, y)) = position {
                state.x = Some(x);
                state.y = Some(y);
            }
            if let Some((w, h)) = size.filter(|(w, h)| *w > 0 && *h > 0) {
                state.width = Some(w);
                state.height = Some(h);
            }
        }
        if *state != before {
            self.dirty.store(true, Ordering::SeqCst);
        }
    }

    /// Writes the file when something changed since the last write.
    pub fn flush(&self) -> io::Result<()> {
        if !self.dirty.swap(false, Ordering::SeqCst) {
            return Ok(());
        }
        let Some(dir) = self.dir.lock().ok().and_then(|d| d.clone()) else { return Ok(()) };
        let state = self.snapshot();
        store_ui_state(&dir, &state).inspect_err(|_| self.dirty.store(true, Ordering::SeqCst))
    }
}

/// Monitors of `window` in physical pixels, primary first.
pub fn monitor_rects<R: Runtime>(window: &WebviewWindow<R>) -> Vec<MonitorRect> {
    let rect = |m: &tauri::Monitor| MonitorRect {
        x: m.position().x, y: m.position().y, width: m.size().width, height: m.size().height,
    };
    let mut rects: Vec<MonitorRect> = window.available_monitors().unwrap_or_default().iter().map(rect).collect();
    if let Ok(Some(primary)) = window.primary_monitor() {
        let primary = rect(&primary);
        if let Some(index) = rects.iter().position(|m| *m == primary) {
            rects.swap(0, index);
        } else {
            rects.insert(0, primary);
        }
    }
    rects
}

/// Startup: loads `ui_state.json`, applies the clamped geometry and the maximized flag, then starts
/// tracking window events.
pub fn restore_main_window<R: Runtime>(window: &WebviewWindow<R>, store: &UiStateStore, dir: PathBuf) {
    let saved = store.init(dir);
    if let Some(geometry) = clamp_window_geometry(&saved, &monitor_rects(window)) {
        let _ = window.set_size(PhysicalSize::new(geometry.width, geometry.height));
        if let Some((x, y)) = geometry.position {
            let _ = window.set_position(PhysicalPosition::new(x, y));
        }
    }
    if saved.maximized {
        let _ = window.maximize();
    }
    store.start_tracking();
}

/// `on_window_event` hook for the main window.
pub fn on_window_event<R: Runtime>(window: &Window<R>, event: &WindowEvent) {
    if window.label() != "main" {
        return;
    }
    let Some(store) = window.try_state::<UiStateStore>() else { return };
    let flags = || (window.is_maximized().unwrap_or(false), window.is_minimized().unwrap_or(false));
    match event {
        WindowEvent::Moved(pos) => {
            let (maximized, minimized) = flags();
            store.record(Some((pos.x, pos.y)), None, maximized, minimized);
        }
        WindowEvent::Resized(size) => {
            let (maximized, minimized) = flags();
            let position = window.outer_position().ok().map(|p| (p.x, p.y));
            store.record(position, Some((size.width, size.height)), maximized, minimized);
        }
        WindowEvent::CloseRequested { .. } | WindowEvent::Destroyed => {
            let _ = store.flush();
        }
        _ => {}
    }
}

#[tauri::command(rename_all = "snake_case")]
pub fn get_ui_state(store: State<'_, UiStateStore>) -> UiPersistedState {
    store.snapshot()
}

#[tauri::command(rename_all = "snake_case")]
pub fn save_ui_state(store: State<'_, UiStateStore>, state: UiStateUpdate) -> Result<UiPersistedState, String> {
    store.update(&state)
}
