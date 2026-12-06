#!/bin/sh
# Emuera (Rust/Tauri) - normal launch on Linux / macOS (counterpart of launch.bat)
# Usage: ./launch.sh [game_dir] [--save-dir DIR]
#        ./launch.sh --debug [game_dir] [--save-dir DIR]   (debug build, like launch-debug.bat)
ROOT=$(cd "$(dirname "$0")" && pwd)
PROFILE=release
BUILD_FLAGS=--release
if [ "$1" = "--debug" ]; then
    shift
    PROFILE=debug
    BUILD_FLAGS=
    export RUST_BACKTRACE=1
    export RUST_LOG="${RUST_LOG:-debug}"
fi

TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
EXE="$TARGET_DIR/$PROFILE/emuera-tauri"

if [ ! -x "$EXE" ]; then
    echo "[Emuera] $PROFILE binary not found. Building..."
    (cd "$ROOT" && cargo build $BUILD_FLAGS -p emuera-tauri) || {
        echo "[Emuera] Build failed." >&2
        exit 1
    }
fi

if [ "$PROFILE" = debug ]; then
    exec "$EXE" --debug "$@"
fi
exec "$EXE" "$@"
