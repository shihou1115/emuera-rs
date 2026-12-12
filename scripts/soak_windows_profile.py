"""Keep the packaged Windows GUI's native settings inside the current soak run."""

import os
from pathlib import Path
import subprocess
import sys
import tempfile


def isolated_environment(run_dir):
    profile = Path(tempfile.mkdtemp(prefix="windows-profile-", dir=run_dir)).resolve()
    env = os.environ.copy()
    local = profile / "AppData" / "Local"
    for name, path in {
        "USERPROFILE": profile,
        "APPDATA": profile / "AppData" / "Roaming",
        "LOCALAPPDATA": local,
        "TEMP": local / "Temp",
        "TMP": local / "Temp",
    }.items():
        path.mkdir(parents=True, exist_ok=True)
        env[name] = str(path)
    env.update(HOMEDRIVE=profile.drive, HOMEPATH=str(profile)[len(profile.drive):])
    # Tauri queries Known Folders. A machine with redirected folders can ignore
    # these variables, so check in a fresh process before opening the actual GUI.
    try:
        check = subprocess.run([sys.executable, "-I", "-B", str(Path(__file__).resolve())],
                               env=env, capture_output=True, text=True, timeout=15,
                               creationflags=subprocess.CREATE_NO_WINDOW)
    except subprocess.TimeoutExpired as exc:
        raise RuntimeError("Windows timed out while verifying the test profile") from exc
    if check.returncode:
        raise RuntimeError(check.stderr.strip() or "Could not verify the Windows test profile")
    return env


def verify_known_folders():
    import ctypes
    from ctypes import wintypes
    import uuid

    for name, folder_id in (
        ("APPDATA", "3EB685DB-65F9-4CF6-A03A-E3EF65729F3D"),
        ("LOCALAPPDATA", "F1B32785-6FBA-4FCF-9D55-7B8E7F157091"),
    ):
        guid = (ctypes.c_byte * 16).from_buffer_copy(uuid.UUID(folder_id).bytes_le)
        result = wintypes.LPWSTR()
        status = ctypes.windll.shell32.SHGetKnownFolderPath(ctypes.byref(guid), 0, None,
                                                            ctypes.byref(result))
        try:
            if status != 0 or not result.value or Path(result.value) != Path(os.environ[name]):
                raise SystemExit(f"Windows did not redirect {name} into the test profile.")
        finally:
            ctypes.windll.ole32.CoTaskMemFree(result)


if __name__ == "__main__":
    verify_known_folders()
