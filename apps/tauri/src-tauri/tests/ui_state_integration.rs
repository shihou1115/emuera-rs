//! v0.1.8 Track E: window geometry / zoom persistence (`ui_state.json`).

use std::fs;
use std::path::PathBuf;

use emuera_tauri::ui_state::{
    MonitorRect, RestoredGeometry, UI_STATE_FILE, UiPersistedState, UiStateStore, UiStateUpdate,
    clamp_config_window_position, clamp_framed_window, clamp_window_geometry, clamp_zoom,
    load_ui_state, store_ui_state,
};

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("emuera-ui-state-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

const PRIMARY: MonitorRect = MonitorRect { x: 0, y: 0, width: 1920, height: 1080 };
const RIGHT: MonitorRect = MonitorRect { x: 1920, y: 0, width: 2560, height: 1440 };
const LEFT_HIGH: MonitorRect = MonitorRect { x: -1280, y: -200, width: 1280, height: 1024 };

fn saved(x: i32, y: i32, width: u32, height: u32) -> UiPersistedState {
    UiPersistedState { x: Some(x), y: Some(y), width: Some(width), height: Some(height), maximized: false, zoom: None }
}

#[test]
fn atomic_round_trip_keeps_every_field_and_leaves_no_temp_file() {
    let dir = temp_dir("roundtrip");
    let state = UiPersistedState { x: Some(-1200), y: Some(40), width: Some(1280), height: Some(800), maximized: true, zoom: Some(1.25) };
    store_ui_state(&dir, &state).unwrap();
    assert_eq!(load_ui_state(&dir), state);
    // Overwriting an existing file works (rename over the target).
    let next = UiPersistedState { zoom: Some(2.0), maximized: false, ..state.clone() };
    store_ui_state(&dir, &next).unwrap();
    assert_eq!(load_ui_state(&dir), next);
    let leftovers: Vec<_> = fs::read_dir(&dir).unwrap().filter_map(Result::ok)
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|name| name != UI_STATE_FILE).collect();
    assert!(leftovers.is_empty(), "temp files left: {leftovers:?}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn missing_corrupt_or_partial_files_fall_back_cleanly() {
    let dir = temp_dir("corrupt");
    assert_eq!(load_ui_state(&dir), UiPersistedState::default());
    fs::write(dir.join(UI_STATE_FILE), b"{ not json").unwrap();
    assert_eq!(load_ui_state(&dir), UiPersistedState::default());
    fs::write(dir.join(UI_STATE_FILE), b"\"text\"").unwrap();
    assert_eq!(load_ui_state(&dir), UiPersistedState::default());
    // Unknown and missing fields are tolerated; a bad zoom is dropped.
    fs::write(dir.join(UI_STATE_FILE), br#"{ "width": 900, "height": 700, "zoom": 99, "future": true }"#).unwrap();
    let loaded = load_ui_state(&dir);
    assert_eq!((loaded.width, loaded.height, loaded.x, loaded.maximized), (Some(900), Some(700), None, false));
    assert_eq!(loaded.zoom, Some(3.0));
    // An oversized file is ignored.
    fs::write(dir.join(UI_STATE_FILE), vec![b' '; 70 * 1024]).unwrap();
    assert_eq!(load_ui_state(&dir), UiPersistedState::default());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn size_is_clamped_between_the_minimum_and_the_monitor() {
    let small = clamp_window_geometry(&saved(100, 100, 200, 100), &[PRIMARY]).unwrap();
    assert_eq!((small.width, small.height), (480, 360));
    let huge = clamp_window_geometry(&saved(0, 0, 5000, 4000), &[PRIMARY]).unwrap();
    assert_eq!(huge, RestoredGeometry { position: Some((0, 0)), width: 1920, height: 1080 });
    // A monitor smaller than the minimum wins over the minimum.
    let tiny = MonitorRect { x: 0, y: 0, width: 400, height: 300 };
    let fit = clamp_window_geometry(&saved(0, 0, 800, 600), &[tiny]).unwrap();
    assert_eq!(fit, RestoredGeometry { position: Some((0, 0)), width: 400, height: 300 });
    // No saved size: nothing to restore.
    assert_eq!(clamp_window_geometry(&UiPersistedState::default(), &[PRIMARY]), None);
}

#[test]
fn a_visible_window_stays_on_its_monitor_and_is_pulled_fully_inside() {
    // Fully on the secondary monitor: unchanged.
    let on_right = clamp_window_geometry(&saved(2100, 100, 1200, 800), &[PRIMARY, RIGHT]).unwrap();
    assert_eq!(on_right, RestoredGeometry { position: Some((2100, 100)), width: 1200, height: 800 });
    // Hanging off the bottom-right of the secondary monitor: moved inside it, not to the primary.
    let hanging = clamp_window_geometry(&saved(4000, 1000, 1200, 800), &[PRIMARY, RIGHT]).unwrap();
    assert_eq!(hanging.position, Some((1920 + 2560 - 1200, 1440 - 800)));
    // Monitor with negative coordinates (left of and above the primary).
    let left = clamp_window_geometry(&saved(-1300, -250, 800, 600), &[PRIMARY, LEFT_HIGH]).unwrap();
    assert_eq!(left.position, Some((-1280, -200)));
    // Straddling two monitors: the one with the larger overlap wins.
    let straddle = clamp_window_geometry(&saved(1700, 100, 1000, 700), &[PRIMARY, RIGHT]).unwrap();
    assert_eq!(straddle.position, Some((1920, 100)));
    // Size is limited by the chosen monitor, not the primary.
    let big = clamp_window_geometry(&saved(2000, 0, 2400, 1400), &[PRIMARY, RIGHT]).unwrap();
    assert_eq!((big.width, big.height), (2400, 1400));
    assert_eq!(big.position, Some((2000, 0)));
}

#[test]
fn a_window_on_a_disconnected_monitor_is_centered_on_the_primary() {
    // Saved on the (now unplugged) right monitor.
    let lost = clamp_window_geometry(&saved(2500, 200, 1200, 800), &[PRIMARY]).unwrap();
    assert_eq!(lost, RestoredGeometry { position: Some(((1920 - 1200) / 2, (1080 - 800) / 2)), width: 1200, height: 800 });
    // Only a sliver (< 100×50 px) visible counts as offscreen.
    let sliver = clamp_window_geometry(&saved(1880, 100, 1000, 700), &[PRIMARY]).unwrap();
    assert_eq!(sliver.position, Some(((1920 - 1000) / 2, (1080 - 700) / 2)));
    // Far away and huge: size clamped to the primary, then centered.
    let far = clamp_window_geometry(&saved(i32::MAX - 10, i32::MIN + 10, 4000, 3000), &[PRIMARY, RIGHT]).unwrap();
    assert_eq!(far, RestoredGeometry { position: Some((0, 0)), width: 1920, height: 1080 });
    // No monitors reported: size only, the OS picks the position.
    let none = clamp_window_geometry(&saved(2500, 200, 300, 200), &[]).unwrap();
    assert_eq!(none, RestoredGeometry { position: None, width: 480, height: 360 });
    // Saved size without position.
    let unplaced = UiPersistedState { width: Some(1000), height: Some(700), ..Default::default() };
    assert_eq!(clamp_window_geometry(&unplaced, &[PRIMARY]).unwrap().position, None);
}

#[test]
fn zoom_is_clamped_and_non_finite_values_are_dropped() {
    assert_eq!(clamp_zoom(Some(1.25)), Some(1.25));
    assert_eq!(clamp_zoom(Some(0.1)), Some(0.5));
    assert_eq!(clamp_zoom(Some(10.0)), Some(3.0));
    assert_eq!(clamp_zoom(Some(f64::NAN)), None);
    assert_eq!(clamp_zoom(Some(f64::INFINITY)), None);
    assert_eq!(clamp_zoom(None), None);
}

#[test]
fn store_records_normal_geometry_keeps_it_while_maximized_and_merges_zoom() {
    let dir = temp_dir("store");
    store_ui_state(&dir, &saved(10, 20, 800, 600)).unwrap();
    let store = UiStateStore::default();
    assert_eq!(store.init(dir.clone()), saved(10, 20, 800, 600));

    // Before tracking starts (window creation), events are ignored.
    store.record(Some((0, 0)), Some((1097, 720)), false, false);
    assert_eq!(store.snapshot(), saved(10, 20, 800, 600));

    store.start_tracking();
    store.record(Some((50, 60)), Some((1000, 700)), false, false);
    assert_eq!(store.snapshot(), saved(50, 60, 1000, 700));
    // Maximized: only the flag changes, so un-maximizing later restores the normal rect.
    store.record(Some((-8, -8)), Some((1936, 1048)), true, false);
    assert_eq!(store.snapshot(), UiPersistedState { maximized: true, ..saved(50, 60, 1000, 700) });
    // Minimized (Windows reports -32000 and 0×0): ignored.
    store.record(Some((-32000, -32000)), Some((0, 0)), false, true);
    assert!(store.snapshot().maximized);

    store.flush().unwrap();
    assert_eq!(load_ui_state(&dir), UiPersistedState { maximized: true, ..saved(50, 60, 1000, 700) });

    // A zoom-only update merges with the geometry and is written immediately; bad zoom is ignored.
    let merged = store.update(&UiStateUpdate { zoom: Some(1.5), ..Default::default() }).unwrap();
    assert_eq!(merged.zoom, Some(1.5));
    assert_eq!(merged.width, Some(1000));
    store.update(&UiStateUpdate { zoom: Some(f64::NAN), ..Default::default() }).unwrap();
    assert_eq!(load_ui_state(&dir), UiPersistedState { maximized: true, zoom: Some(1.5), ..saved(50, 60, 1000, 700) });
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn ui_state_json_uses_the_documented_field_names() {
    let json = serde_json::to_value(saved(1, 2, 3, 4)).unwrap();
    for key in ["x", "y", "width", "height", "maximized", "zoom"] {
        assert!(json.get(key).is_some(), "missing {key}");
    }
    let update: UiStateUpdate = serde_json::from_str(r#"{ "zoom": 1.1 }"#).unwrap();
    assert_eq!(update, UiStateUpdate { zoom: Some(1.1), ..Default::default() });
}

#[test]
fn multi_monitor_negative_offsets_taskbar_and_boundary_overlap() {
    const FAR_LEFT: MonitorRect = MonitorRect { x: -3840, y: 0, width: 1920, height: 1032 };
    const MID_LEFT: MonitorRect = MonitorRect { x: -1920, y: 0, width: 1920, height: 1032 };
    const CENTER: MonitorRect = MonitorRect { x: 0, y: 0, width: 1920, height: 1032 };
    let monitors = [CENTER, MID_LEFT, FAR_LEFT];

    // Window positioned on the far-left negative monitor stays clamped to its work area.
    let far_left = clamp_framed_window(&saved(-3800, 900, 900, 650), &monitors, (16, 59)).unwrap();
    assert_eq!(far_left, RestoredGeometry { position: Some((-3800, 1032 - 650 - 59)), width: 900, height: 650 });

    // Exact 100x50 visible overlap keeps window on FAR_LEFT; 99x50 falls back centered on primary.
    let exact = clamp_framed_window(&saved(-3840 - (900 + 16) + 100, 1032 - 50, 900, 650), &monitors, (16, 59)).unwrap();
    assert_eq!(exact.position, Some((-3840, 1032 - 650 - 59)), "100x50 visible overlap must keep window on FAR_LEFT");

    let one_short = clamp_framed_window(&saved(-3840 - (900 + 16) + 99, 1032 - 50, 900, 650), &monitors, (16, 59)).unwrap();
    let expected_cx = (1920 - (900 + 16)) / 2;
    let expected_cy = (1032 - (650 + 59)) / 2;
    assert_eq!(one_short.position, Some((expected_cx, expected_cy)));

    // Tiny monitor smaller than frame saturates client size cleanly to >= 1 instead of underflowing.
    let tiny = MonitorRect { x: 0, y: 0, width: 100, height: 80 };
    let squeezed = clamp_framed_window(&saved(0, 0, 800, 600), &[tiny], (120, 90)).unwrap();
    assert_eq!(squeezed, RestoredGeometry { position: Some((0, 0)), width: 1, height: 1 });

    // Mixed-DPI logical config window targeting secondary scaled monitor clamps within its work area.
    let scaled_right = MonitorRect { x: 1920, y: 0, width: 2560, height: 1380 };
    assert_eq!(
        clamp_config_window_position(2800, 850, 900.0, 600.0, 1.5, &[CENTER, scaled_right]),
        Some((1920 + 2560 - 1350, 1380 - 900)),
    );
}

#[test]
fn zero_sized_or_minimized_updates_do_not_clobber_saved_geometry() {
    let store = UiStateStore::default();
    store.start_tracking();
    store.record(Some((-1500, 120)), Some((960, 720)), false, false);
    assert_eq!(store.snapshot(), saved(-1500, 120, 960, 720));
    store.record(Some((-32000, -32000)), Some((0, 0)), false, false);
    assert_eq!(store.snapshot(), saved(-1500, 120, 960, 720));
    store.record(Some((-32000, -32000)), Some((960, 720)), false, true);
    assert_eq!(store.snapshot(), saved(-1500, 120, 960, 720));
}
