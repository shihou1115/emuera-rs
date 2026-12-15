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
        Condvar, Mutex,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    },
    thread::ThreadId,
    time::{Duration, Instant},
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

/// Places an `emuera.config` window (`SetWindowPos=YES`) given in logical pixels: converts the
/// position and size with `scale_factor`, keeps it on the monitor work area it overlaps most (or
/// the primary one, `monitors[0]`, when it would be offscreen) and returns the clamped *physical*
/// outer position. `None` when no usable monitor is known (the caller then keeps the raw value).
pub fn clamp_config_window_position(
    x: i32,
    y: i32,
    width: f64,
    height: f64,
    scale_factor: f64,
    monitors: &[MonitorRect],
) -> Option<(i32, i32)> {
    let scale = if scale_factor.is_finite() && scale_factor > 0.0 { scale_factor } else { 1.0 };
    let to_phys = |v: f64| -> i64 {
        let v = (v * scale).round();
        if v.is_finite() { v.clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i64 } else { 0 }
    };
    let monitors: Vec<&MonitorRect> = monitors.iter().filter(|m| m.width > 0 && m.height > 0).collect();
    let primary = *monitors.first()?;
    let (px, py) = (to_phys(f64::from(x)), to_phys(f64::from(y)));
    let (pw, ph) = (to_phys(width.max(1.0)).max(1), to_phys(height.max(1.0)).max(1));
    let need_w = MIN_VISIBLE_WIDTH.min(pw);
    let need_h = MIN_VISIBLE_HEIGHT.min(ph);
    let target = monitors.iter()
        .map(|m| (*m, overlap(px, py, pw, ph, m)))
        .filter(|(_, (ow, oh))| *ow >= need_w && *oh >= need_h)
        .max_by_key(|(_, (ow, oh))| ow * oh)
        .map_or(primary, |(m, _)| m);
    Some((clamp_axis(px, pw, target.x, target.width), clamp_axis(py, ph, target.y, target.height)))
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

/// How long OS window-event recording stays suppressed after a programmatic frame update, so
/// delayed `Resized` / `Moved` events cannot write back cleared config geometry.
const TRACKING_POST_APPLY_GRACE: Duration = Duration::from_millis(250);

#[derive(Default)]
struct ReentrantLockState {
    owner: Option<ThreadId>,
    depth: usize,
}

#[derive(Default)]
struct ReentrantLock {
    state: Mutex<ReentrantLockState>,
    cvar: Condvar,
}

struct ReentrantGuard<'a> {
    lock: &'a ReentrantLock,
}

impl ReentrantLock {
    fn lock(&self) -> ReentrantGuard<'_> {
        let me = std::thread::current().id();
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        while state.owner.is_some() && state.owner != Some(me) {
            state = self.cvar.wait(state).unwrap_or_else(|e| e.into_inner());
        }
        state.owner = Some(me);
        state.depth += 1;
        ReentrantGuard { lock: self }
    }
}

impl Drop for ReentrantGuard<'_> {
    fn drop(&mut self) {
        let mut state = self.lock.state.lock().unwrap_or_else(|e| e.into_inner());
        state.depth = state.depth.saturating_sub(1);
        if state.depth == 0 {
            state.owner = None;
            self.lock.cvar.notify_one();
        }
    }
}

/// In-memory UI state shared by the window-event hook and the two commands.
#[derive(Default)]
pub struct UiStateStore {
    dir: Mutex<Option<PathBuf>>,
    state: Mutex<UiPersistedState>,
    /// False until the startup restore ran, so creation-time resize events cannot overwrite the file.
    tracking: AtomicBool,
    pause_count: AtomicUsize,
    apply_lock: ReentrantLock,
    suppress_until: Mutex<Option<Instant>>,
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

    /// True when the player's own window size (or maximized state) is remembered. While it is,
    /// `emuera.config` only supplies the title and the resize constraints (precedence plan 1).
    pub fn has_saved_geometry(&self) -> bool {
        self.state.lock()
            .map(|s| (s.width.is_some() && s.height.is_some()) || s.maximized)
            .unwrap_or(false)
    }

    /// Forgets the saved window rect and maximized flag (zoom is kept) and writes the file
    /// best-effort, so the `emuera.config` geometry the player just saved becomes authoritative.
    pub fn clear_window_geometry(&self) {
        if let Ok(mut state) = self.state.lock() {
            state.x = None;
            state.y = None;
            state.width = None;
            state.height = None;
            state.maximized = false;
        }
        self.dirty.store(true, Ordering::SeqCst);
        let _ = self.flush();
    }

    /// Runs `f` serially with event tracking paused (reference-counted so nested calls never leave
    /// tracking stuck off, and panic-safe), followed by a brief suppression window so late OS
    /// `Resized` / `Moved` notifications triggered by `f` do not resurrect cleared geometry.
    pub fn with_tracking_paused<R>(&self, f: impl FnOnce() -> R) -> R {
        self.with_tracking_paused_with_grace(TRACKING_POST_APPLY_GRACE, f)
    }

    fn with_tracking_paused_with_grace<R>(&self, grace: Duration, f: impl FnOnce() -> R) -> R {
        struct Guard<'a> {
            store: &'a UiStateStore,
            grace: Duration,
            _apply: ReentrantGuard<'a>,
        }
        impl Drop for Guard<'_> {
            fn drop(&mut self) {
                if !self.grace.is_zero() {
                    let mut until = self.store.suppress_until.lock().unwrap_or_else(|e| e.into_inner());
                    let target = Instant::now() + self.grace;
                    *until = Some(until.map_or(target, |prev| prev.max(target)));
                }
                self.store.pause_count.fetch_sub(1, Ordering::SeqCst);
            }
        }
        let apply = self.apply_lock.lock();
        self.pause_count.fetch_add(1, Ordering::SeqCst);
        let _guard = Guard { store: self, grace, _apply: apply };
        f()
    }

    fn is_suppressed(&self) -> bool {
        let Ok(mut until) = self.suppress_until.lock() else { return false };
        match *until {
            Some(deadline) if Instant::now() < deadline => true,
            Some(_) => {
                *until = None;
                false
            }
            None => false,
        }
    }

    /// Whether window events are actively being recorded.
    pub fn is_tracking(&self) -> bool {
        self.tracking.load(Ordering::SeqCst) && self.pause_count.load(Ordering::SeqCst) == 0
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
        if !self.is_tracking()
            || self.is_suppressed()
            || minimized
            || size.is_some_and(|(w, h)| w == 0 || h == 0)
        {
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
        let Some(dir) = self.dir.lock().unwrap_or_else(|e| e.into_inner()).clone() else {
            return Ok(());
        };
        if !self.dirty.swap(false, Ordering::SeqCst) {
            return Ok(());
        }
        let state = self.snapshot();
        store_ui_state(&dir, &state).inspect_err(|_| self.dirty.store(true, Ordering::SeqCst))
    }
}

/// The usable rectangle of a monitor: its work area (excluding the taskbar / panels), or the full
/// monitor when the platform reports an empty work area.
pub fn monitor_work_rect(m: &tauri::Monitor) -> MonitorRect {
    let area = m.work_area();
    if area.size.width > 0 && area.size.height > 0 {
        MonitorRect { x: area.position.x, y: area.position.y, width: area.size.width, height: area.size.height }
    } else {
        MonitorRect { x: m.position().x, y: m.position().y, width: m.size().width, height: m.size().height }
    }
}

/// Work-area rects of `monitors`, with `primary` moved (or inserted) first.
pub fn monitor_rects_from(monitors: &[tauri::Monitor], primary: Option<&tauri::Monitor>) -> Vec<MonitorRect> {
    let mut rects: Vec<MonitorRect> = monitors.iter().map(monitor_work_rect).collect();
    if let Some(primary) = primary {
        let primary = monitor_work_rect(primary);
        if let Some(index) = rects.iter().position(|m| *m == primary) {
            rects.swap(0, index);
        } else {
            rects.insert(0, primary);
        }
    }
    rects
}

/// Monitors of a `WebviewWindow` (work areas, physical pixels), primary first.
pub fn monitor_rects<R: Runtime>(window: &WebviewWindow<R>) -> Vec<MonitorRect> {
    let primary = window.primary_monitor().ok().flatten();
    monitor_rects_from(&window.available_monitors().unwrap_or_default(), primary.as_ref())
}

/// Monitors of a `Window` (work areas, physical pixels), primary first.
pub fn window_monitor_rects<R: Runtime>(window: &Window<R>) -> Vec<MonitorRect> {
    let primary = window.primary_monitor().ok().flatten();
    monitor_rects_from(&window.available_monitors().unwrap_or_default(), primary.as_ref())
}

// Saved dimensions are client pixels, but the work area must contain the
// entire window, including the native menu, title bar and resize borders.
pub fn clamp_framed_window(saved: &UiPersistedState, monitors: &[MonitorRect], frame: (u32, u32)) -> Option<RestoredGeometry> {
    let outer = UiPersistedState {
        width: Some(saved.width?.max(MIN_WINDOW_WIDTH).saturating_add(frame.0)),
        height: Some(saved.height?.max(MIN_WINDOW_HEIGHT).saturating_add(frame.1)),
        ..saved.clone()
    };
    let mut geometry = clamp_window_geometry(&outer, monitors)?;
    geometry.width = geometry.width.saturating_sub(frame.0).max(1);
    geometry.height = geometry.height.saturating_sub(frame.1).max(1);
    Some(geometry)
}

trait RestoreWindowOps {
    fn monitors(&self) -> Vec<MonitorRect>;
    fn frame_size(&self) -> (u32, u32);
    fn scale_factor(&self) -> f64;
    fn outer_position(&self) -> Option<(i32, i32)>;
    fn inner_size(&self) -> Option<(u32, u32)>;
    fn set_size(&self, width: u32, height: u32);
    fn set_position(&self, x: i32, y: i32);
    fn maximize(&self);
    fn show(&self);
    fn sync_events(&self);
}

struct WebviewRestoreOps<'a, R: Runtime>(&'a WebviewWindow<R>);

impl<R: Runtime> RestoreWindowOps for WebviewRestoreOps<'_, R> {
    fn monitors(&self) -> Vec<MonitorRect> {
        monitor_rects(self.0)
    }

    fn frame_size(&self) -> (u32, u32) {
        self.0.outer_size().ok().zip(self.0.inner_size().ok())
            .map(|(outer, inner)| (outer.width.saturating_sub(inner.width), outer.height.saturating_sub(inner.height)))
            .unwrap_or_default()
    }

    fn scale_factor(&self) -> f64 {
        self.0.scale_factor().unwrap_or(1.0)
    }

    fn outer_position(&self) -> Option<(i32, i32)> {
        self.0.outer_position().ok().map(|p| (p.x, p.y))
    }

    fn inner_size(&self) -> Option<(u32, u32)> {
        self.0.inner_size().ok().map(|s| (s.width, s.height))
    }

    fn set_size(&self, width: u32, height: u32) {
        let _ = self.0.set_size(PhysicalSize::new(width, height));
    }

    fn set_position(&self, x: i32, y: i32) {
        let _ = self.0.set_position(PhysicalPosition::new(x, y));
    }

    fn maximize(&self) {
        let _ = self.0.maximize();
    }

    fn show(&self) {
        let _ = self.0.show();
    }

    fn sync_events(&self) {
        let _ = self.0.is_maximized();
    }
}

fn apply_restored_window_geometry<W: RestoreWindowOps>(window: &W, saved: &UiPersistedState) {
    let scale0 = window.scale_factor();
    let frame0 = window.frame_size();
    let monitors0 = window.monitors();
    if let Some(initial) = clamp_framed_window(saved, &monitors0, frame0) {
        window.set_size(initial.width, initial.height);
        if let Some((x0, y0)) = initial.position {
            window.set_position(x0, y0);
        }
        // Moving across mixed-DPI monitors triggers WM_DPICHANGED (rescaling the physical size and
        // altering non-client frame thickness), so re-clamp and correct size/position on arrival.
        let scale1 = window.scale_factor();
        let frame1 = window.frame_size();
        let monitors1 = window.monitors();
        let final_geom = clamp_framed_window(saved, &monitors1, frame1).unwrap_or(initial);
        if window.inner_size() != Some((final_geom.width, final_geom.height))
            || frame1 != frame0
            || (scale1 - scale0).abs() > 0.001
        {
            window.set_size(final_geom.width, final_geom.height);
        }
        if let Some((fx, fy)) = final_geom.position
            && (window.outer_position() != Some((fx, fy)) || Some((fx, fy)) != initial.position)
        {
            window.set_position(fx, fy);
        }
    }
    if saved.maximized {
        window.maximize();
    }
    window.show();
    window.sync_events();
}

/// Startup: loads `ui_state.json` and applies the clamped geometry while the window is still hidden
/// (`"visible": false` in `tauri.conf.json`). Request maximization before showing the window
/// so the restored normal rectangle is not briefly visible on startup.
///
/// Units match the tracker: `Resized` reports the inner size, which `set_size(PhysicalSize)` sets,
/// and `outer_position()` / `Moved` report the outer position, which `set_position` sets.
pub fn restore_main_window<R: Runtime>(window: &WebviewWindow<R>, store: &UiStateStore, dir: PathBuf) {
    let saved = store.init(dir);
    store.with_tracking_paused(|| {
        apply_restored_window_geometry(&WebviewRestoreOps(window), &saved);
        store.start_tracking();
    });
}

// Windows can deliver Moved for the maximized frame before Resized updates
// is_maximized(). Don't replace the restore position with the invisible borders.
#[cfg(any(windows, test))]
fn maximized_move(pos: PhysicalPosition<i32>, size: PhysicalSize<u32>, work: MonitorRect) -> bool {
    let (x, y) = (i64::from(pos.x), i64::from(pos.y));
    let (left, top) = (i64::from(work.x), i64::from(work.y));
    x < left && y < top
        && x + i64::from(size.width) > left + i64::from(work.width)
        && y + i64::from(size.height) > top + i64::from(work.height)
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
            #[cfg(windows)]
            if !maximized && !minimized
                && let Ok(Some(monitor)) = window.current_monitor()
                && let Ok(size) = window.outer_size()
                && maximized_move(*pos, size, monitor_work_rect(&monitor))
            {
                return;
            }
            store.record(Some((pos.x, pos.y)), None, maximized, minimized);
        }
        WindowEvent::Resized(size) => {
            if size.width == 0 || size.height == 0 {
                return;
            }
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

#[cfg(test)]
mod tests {
    use super::*;

    const PRIMARY: MonitorRect = MonitorRect { x: 0, y: 0, width: 1920, height: 1040 };
    const RIGHT: MonitorRect = MonitorRect { x: 1920, y: 0, width: 2560, height: 1400 };

    #[test]
    fn config_position_inside_work_area_is_kept() {
        assert_eq!(clamp_config_window_position(100, 50, 800.0, 600.0, 1.0, &[PRIMARY]), Some((100, 50)));
    }

    #[test]
    fn config_position_is_scaled_to_physical_pixels() {
        assert_eq!(clamp_config_window_position(100, 50, 800.0, 600.0, 1.5, &[PRIMARY]), Some((150, 75)));
    }

    #[test]
    fn config_window_behind_taskbar_is_pulled_up() {
        // The work area ends at y = 1040 (taskbar below); a 600 px window at y = 900 would hide.
        assert_eq!(clamp_config_window_position(10, 900, 800.0, 600.0, 1.0, &[PRIMARY]), Some((10, 440)));
    }

    #[test]
    fn config_window_offscreen_moves_to_primary() {
        assert_eq!(clamp_config_window_position(-5000, -5000, 800.0, 600.0, 1.0, &[PRIMARY, RIGHT]), Some((0, 0)));
        assert_eq!(clamp_config_window_position(9000, 100, 800.0, 600.0, 1.0, &[PRIMARY, RIGHT]), Some((1120, 100)));
    }

    #[test]
    fn config_window_stays_on_the_monitor_it_overlaps_most() {
        // Mostly on the right monitor, hanging off its right edge.
        assert_eq!(clamp_config_window_position(4200, 100, 800.0, 600.0, 1.0, &[PRIMARY, RIGHT]), Some((3680, 100)));
    }

    #[test]
    fn config_window_larger_than_work_area_snaps_to_origin() {
        assert_eq!(clamp_config_window_position(300, 300, 3000.0, 2000.0, 1.0, &[PRIMARY]), Some((0, 0)));
    }

    #[test]
    fn config_position_without_monitors_is_none() {
        assert_eq!(clamp_config_window_position(1, 2, 800.0, 600.0, 1.0, &[]), None);
        let empty = MonitorRect { x: 0, y: 0, width: 0, height: 0 };
        assert_eq!(clamp_config_window_position(1, 2, 800.0, 600.0, 1.0, &[empty]), None);
    }

    #[test]
    fn config_position_ignores_bad_scale_factor() {
        assert_eq!(clamp_config_window_position(10, 20, 800.0, 600.0, f64::NAN, &[PRIMARY]), Some((10, 20)));
        assert_eq!(clamp_config_window_position(10, 20, 800.0, 600.0, 0.0, &[PRIMARY]), Some((10, 20)));
    }

    #[test]
    fn has_saved_geometry_requires_size_or_maximized() {
        let store = UiStateStore::default();
        assert!(!store.has_saved_geometry());
        store.update(&UiStateUpdate { width: Some(800), ..Default::default() }).unwrap();
        assert!(!store.has_saved_geometry());
        store.update(&UiStateUpdate { height: Some(600), ..Default::default() }).unwrap();
        assert!(store.has_saved_geometry());
        store.clear_window_geometry();
        assert!(!store.has_saved_geometry());
        store.update(&UiStateUpdate { maximized: Some(true), ..Default::default() }).unwrap();
        assert!(store.has_saved_geometry());
    }

    #[test]
    fn restored_client_and_frame_fit_above_taskbar() {
        let mut saved = UiPersistedState {
            x: Some(299), y: Some(433), width: Some(1007), height: Some(670), ..Default::default()
        };
        let restored = clamp_framed_window(&saved, &[PRIMARY], (16, 59)).unwrap();
        assert_eq!(restored.position, Some((299, 311)));
        assert_eq!((restored.width, restored.height), (1007, 670));
        saved.width = Some(2500);
        saved.height = Some(1400);
        let large = clamp_framed_window(&saved, &[PRIMARY], (16, 59)).unwrap();
        assert_eq!(large.position, Some((0, 0)));
        assert_eq!((large.width, large.height), (1904, 981));
    }

    #[test]
    fn maximized_move_distinguishes_borders_from_a_normal_move() {
        let covers = |x, y, w, h, work| maximized_move(PhysicalPosition::new(x, y), PhysicalSize::new(w, h), work);
        assert!(covers(-8, -8, 1936, 1056, PRIMARY));
        let left = MonitorRect { x: -1920, y: 40, ..PRIMARY };
        assert!(covers(-1932, 28, 1944, 1064, left));
        assert!(!covers(-8, -8, 800, 600, PRIMARY));
        // Covers 150% (-12) and 200% (-16) DPI invisible frame borders as well as top-taskbar negative monitors.
        let hidpi_top = MonitorRect { x: -2560, y: 60, width: 2560, height: 1380 };
        assert!(covers(-2572, 48, 2584, 1404, hidpi_top));
        assert!(covers(-2576, 44, 2592, 1412, hidpi_top));
        assert!(!covers(0, 0, 1920, 1040, PRIMARY));
    }

    #[test]
    fn clear_window_geometry_keeps_zoom_and_writes_file() {
        let dir = std::env::temp_dir().join(format!("emuera-ui-state-clear-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let store = UiStateStore::default();
        store.init(dir.clone());
        store.update(&UiStateUpdate {
            x: Some(1), y: Some(2), width: Some(800), height: Some(600), maximized: Some(true), zoom: Some(1.25),
        }).unwrap();
        store.clear_window_geometry();
        let expected = UiPersistedState { zoom: Some(1.25), ..Default::default() };
        assert_eq!(store.snapshot(), expected);
        assert_eq!(load_ui_state(&dir), expected);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn tracking_pause_blocks_records_and_restores_flag() {
        let store = UiStateStore::default();
        store.start_tracking();
        store.with_tracking_paused(|| {
            assert!(!store.is_tracking());
            store.record(Some((5, 5)), Some((900, 700)), false, false);
        });
        assert!(store.is_tracking());
        assert!(!store.has_saved_geometry());
        // A paused section while tracking was already off leaves it off.
        let idle = UiStateStore::default();
        idle.with_tracking_paused(|| ());
        assert!(!idle.is_tracking());
    }

    #[test]
    fn tracking_pause_is_panic_safe() {
        let store = UiStateStore::default();
        store.start_tracking();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            store.with_tracking_paused(|| panic!("boom"));
        }));
        assert!(result.is_err());
        assert!(store.is_tracking());
        // Post-apply grace blocks late OS resize events right after with_tracking_paused.
        store.record(Some((12, 12)), Some((1000, 800)), false, false);
        assert!(!store.has_saved_geometry());
    }

    #[test]
    fn concurrent_tracking_pauses_restore_tracking_after_last_release() {
        let store = std::sync::Arc::new(UiStateStore::default());
        store.start_tracking();
        let s1 = std::sync::Arc::clone(&store);
        let s2 = std::sync::Arc::clone(&store);
        let t1 = std::thread::spawn(move || s1.with_tracking_paused_with_grace(Duration::ZERO, || {
            assert!(!s1.is_tracking());
        }));
        let t2 = std::thread::spawn(move || s2.with_tracking_paused_with_grace(Duration::ZERO, || {
            assert!(!s2.is_tracking());
        }));
        t1.join().unwrap();
        t2.join().unwrap();
        assert!(store.is_tracking());
        store.record(Some((20, 30)), Some((900, 700)), false, false);
        assert!(store.has_saved_geometry());
    }

    #[derive(Debug, Clone, Copy)]
    struct ScaledMonitor {
        rect: MonitorRect,
        scale: f64,
        frame: (u32, u32),
    }

    #[derive(Debug, PartialEq, Eq)]
    enum OpCall {
        SetSize(u32, u32),
        SetPosition(i32, i32),
        Maximize,
        Show,
        SyncEvents,
    }

    struct FakeMixedDpiWindow {
        monitors: Vec<ScaledMonitor>,
        pos: std::cell::Cell<(i32, i32)>,
        inner: std::cell::Cell<(u32, u32)>,
        scale: std::cell::Cell<f64>,
        frame: std::cell::Cell<(u32, u32)>,
        calls: std::cell::RefCell<Vec<OpCall>>,
    }

    impl FakeMixedDpiWindow {
        fn new(monitors: Vec<ScaledMonitor>, pos: (i32, i32), inner: (u32, u32)) -> Self {
            let current = Self::pick_monitor(&monitors, pos, inner, monitors[0].frame);
            Self {
                monitors,
                pos: std::cell::Cell::new(pos),
                inner: std::cell::Cell::new(inner),
                scale: std::cell::Cell::new(current.scale),
                frame: std::cell::Cell::new(current.frame),
                calls: std::cell::RefCell::new(Vec::new()),
            }
        }

        fn pick_monitor(monitors: &[ScaledMonitor], pos: (i32, i32), inner: (u32, u32), frame: (u32, u32)) -> ScaledMonitor {
            let ow = i64::from(inner.0 + frame.0);
            let oh = i64::from(inner.1 + frame.1);
            monitors.iter()
                .max_by_key(|m| {
                    let (w, h) = overlap(i64::from(pos.0), i64::from(pos.1), ow, oh, &m.rect);
                    w * h
                })
                .copied()
                .unwrap_or(monitors[0])
        }
    }

    impl RestoreWindowOps for FakeMixedDpiWindow {
        fn monitors(&self) -> Vec<MonitorRect> {
            self.monitors.iter().map(|m| m.rect).collect()
        }

        fn frame_size(&self) -> (u32, u32) {
            self.frame.get()
        }

        fn scale_factor(&self) -> f64 {
            self.scale.get()
        }

        fn outer_position(&self) -> Option<(i32, i32)> {
            Some(self.pos.get())
        }

        fn inner_size(&self) -> Option<(u32, u32)> {
            Some(self.inner.get())
        }

        fn set_size(&self, width: u32, height: u32) {
            self.calls.borrow_mut().push(OpCall::SetSize(width, height));
            self.inner.set((width, height));
        }

        fn set_position(&self, x: i32, y: i32) {
            self.calls.borrow_mut().push(OpCall::SetPosition(x, y));
            self.pos.set((x, y));
            let old_scale = self.scale.get();
            let next = Self::pick_monitor(&self.monitors, (x, y), self.inner.get(), self.frame.get());
            if (next.scale - old_scale).abs() > 0.001 {
                // Simulate Win32 WM_DPICHANGED rescaling physical client size on DPI transition.
                let ratio = next.scale / old_scale;
                let (w, h) = self.inner.get();
                let scaled_w = (f64::from(w) * ratio).round().max(1.0) as u32;
                let scaled_h = (f64::from(h) * ratio).round().max(1.0) as u32;
                self.inner.set((scaled_w, scaled_h));
                self.scale.set(next.scale);
                self.frame.set(next.frame);
            }
        }

        fn maximize(&self) {
            self.calls.borrow_mut().push(OpCall::Maximize);
        }

        fn show(&self) {
            self.calls.borrow_mut().push(OpCall::Show);
        }

        fn sync_events(&self) {
            self.calls.borrow_mut().push(OpCall::SyncEvents);
        }
    }

    #[test]
    fn mixed_dpi_restore_corrects_os_rescale_and_frame_thickness() {
        let primary_100 = ScaledMonitor {
            rect: MonitorRect { x: 0, y: 0, width: 1920, height: 1032 },
            scale: 1.0,
            frame: (16, 59),
        };
        let right_150 = ScaledMonitor {
            rect: MonitorRect { x: 1920, y: 0, width: 2560, height: 1380 },
            scale: 1.5,
            frame: (24, 88),
        };
        let win = FakeMixedDpiWindow::new(vec![primary_100, right_150], (0, 0), (1097, 720));
        let saved = UiPersistedState {
            x: Some(2100), y: Some(120), width: Some(1000), height: Some(700), ..Default::default()
        };
        apply_restored_window_geometry(&win, &saved);
        assert_eq!(win.inner.get(), (1000, 700));
        assert_eq!(win.pos.get(), (2100, 120));
        assert_eq!(*win.calls.borrow(), vec![
            OpCall::SetSize(1000, 700),
            OpCall::SetPosition(2100, 120),
            OpCall::SetSize(1000, 700),
            OpCall::Show,
            OpCall::SyncEvents,
        ]);
    }

    #[test]
    fn mixed_dpi_left_negative_monitor_avoids_straddle_and_clamps_bottom_taskbar() {
        let primary_100 = ScaledMonitor {
            rect: MonitorRect { x: 0, y: 0, width: 1920, height: 1032 },
            scale: 1.0,
            frame: (16, 59),
        };
        let left_150 = ScaledMonitor {
            rect: MonitorRect { x: -1920, y: 0, width: 1920, height: 1032 },
            scale: 1.5,
            frame: (24, 88),
        };
        // Saved bottom edge fits 100% frame (y=573 + h=400 + 59 = 1032), but overflows 150% frame (88) by 29px.
        let win = FakeMixedDpiWindow::new(vec![primary_100, left_150], (0, 0), (1097, 720));
        let saved = UiPersistedState {
            x: Some(-510), y: Some(573), width: Some(500), height: Some(400), ..Default::default()
        };
        apply_restored_window_geometry(&win, &saved);
        assert_eq!(win.inner.get(), (500, 400));
        assert_eq!(win.pos.get(), (-524, 544));
        assert_eq!(win.scale.get(), 1.5);
    }

    #[test]
    fn mixed_dpi_downscale_200_to_100_and_maximized_order() {
        let primary_200 = ScaledMonitor {
            rect: MonitorRect { x: 0, y: 0, width: 3840, height: 2064 },
            scale: 2.0,
            frame: (32, 118),
        };
        let right_100 = ScaledMonitor {
            rect: MonitorRect { x: 3840, y: 0, width: 1920, height: 1032 },
            scale: 1.0,
            frame: (16, 59),
        };
        let win = FakeMixedDpiWindow::new(vec![primary_200, right_100], (0, 0), (1097, 720));
        let saved = UiPersistedState {
            x: Some(4000), y: Some(100), width: Some(1200), height: Some(800), maximized: true, zoom: None
        };
        apply_restored_window_geometry(&win, &saved);
        assert_eq!(win.inner.get(), (1200, 800));
        assert_eq!(win.pos.get(), (4000, 100));
        let calls = win.calls.borrow();
        let max_idx = calls.iter().position(|c| *c == OpCall::Maximize).unwrap();
        let show_idx = calls.iter().position(|c| *c == OpCall::Show).unwrap();
        assert!(max_idx < show_idx, "maximize must happen before show on the destination monitor");
    }

    #[test]
    fn same_dpi_restore_skips_redundant_pass_two_calls() {
        let primary_100 = ScaledMonitor {
            rect: MonitorRect { x: 0, y: 0, width: 1920, height: 1032 },
            scale: 1.0,
            frame: (16, 59),
        };
        let left_100 = ScaledMonitor {
            rect: MonitorRect { x: -1920, y: 0, width: 1920, height: 1032 },
            scale: 1.0,
            frame: (16, 59),
        };
        let win = FakeMixedDpiWindow::new(vec![primary_100, left_100], (0, 0), (1097, 720));
        let saved = UiPersistedState {
            x: Some(-1600), y: Some(120), width: Some(900), height: Some(650), ..Default::default()
        };
        apply_restored_window_geometry(&win, &saved);
        assert_eq!(*win.calls.borrow(), vec![
            OpCall::SetSize(900, 650),
            OpCall::SetPosition(-1600, 120),
            OpCall::Show,
            OpCall::SyncEvents,
        ]);
    }

    #[test]
    fn startup_tracking_grace_suppresses_delayed_default_resize() {
        let store = UiStateStore::default();
        let saved = UiPersistedState::default();
        let primary_100 = ScaledMonitor {
            rect: MonitorRect { x: 0, y: 0, width: 1920, height: 1032 },
            scale: 1.0,
            frame: (16, 59),
        };
        let win = FakeMixedDpiWindow::new(vec![primary_100], (0, 0), (1097, 720));
        store.with_tracking_paused(|| {
            apply_restored_window_geometry(&win, &saved);
            store.start_tracking();
        });
        assert!(store.is_tracking());
        // Delayed startup resize / WM_DPICHANGED inside grace must not clobber unconfigured state.
        store.record(Some((0, 0)), Some((1097, 720)), false, false);
        assert!(!store.has_saved_geometry());
    }
}
