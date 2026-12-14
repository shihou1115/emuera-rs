"""Replay the Emuera Compatibility Survey playlists against emuera-cli.

Usage (from anywhere):
    python -B scripts/compat_survey/run_survey.py <survey_root> <emuera-cli.exe> <output_dir> [suite] [extra args...]

<survey_root> is the extracted Emuera-Compatibility-Survey release (it contains
tools/replay_survey.py). Copy emuera-cli.exe somewhere outside target/ first so
that a rebuild during the run does not change the engine under test. The adapter
JSON is written next to <output_dir> and points at runner.py in this folder.
"""

import json
import subprocess
import sys
from pathlib import Path


def main():
    root, engine, output, *rest = sys.argv[1:]
    suite = rest.pop(0) if rest and not rest[0].startswith("-") else "main"
    output = Path(output).resolve()
    adapter = output.parent / (output.name + "-adapter.json")
    runner = Path(__file__).with_name("runner.py").resolve()
    adapter.write_text(json.dumps({
        "argv": [sys.executable, "-I", "-B", str(runner), "{engine}", "{arguments}"],
        "stdout_encoding": "utf-8",
        "outputlog": "emuera.log",
        "outputlog_encoding": "utf-16",
        "diagnostics": "survey-json",
        "diagnostic_file": ".survey-diagnostic.json",
    }), encoding="utf-8")
    command = [sys.executable, "-B", "tools/replay_survey.py", suite, "--engine", str(Path(engine).resolve()),
               "--adapter", str(adapter), "--output", str(output), *rest]
    return subprocess.call(command, cwd=root)


if __name__ == "__main__":
    raise SystemExit(main())
