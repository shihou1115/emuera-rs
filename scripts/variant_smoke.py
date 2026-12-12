"""Opt-in Windows smoke tests for local variants. Never run the bundled executables."""
import argparse
import json
import shutil
import stat
import subprocess
from pathlib import Path

# GameBase title -> (inputs, final screen marker) per process. Each game gets fresh saves.
PROBES = {
    "era悪魔でメイド": [([0, 0, "キャラメイクを完了する", 0, 0, 0, "Enter"], "[999]就寝する")],
    "erablue_resort": [([0, 0, 0, "変更しない", "変更しない", 0, 999], "どの口上を適用")],
    "eraFGO K plus": [([0, 1, 0, 1000], "都市をクリック")],
    "eraFL": [([0, 2, 5, 81, 92, 5], "第2期"), ([1, 5, 81], "第3期")],
    "eraGVT 社会派ニュース版(勝手版)": [([0, 1, 1000, 0, 0], "スケジュール設定")],
    "eraMegaten": [([0, 99, 0], "あなたの体型は")],
    "eraOCGⅡ": [([0, 0, 0, 0, "変更しない", "変更しない", 1000], "この設定でよろしいですか")],
    "eratohoK": [([0, 1, 0], "都市をクリック")],
    "eraThe World": [([0] + [1] * 12 + [1999], "納戸（デフォルト設定）")],
    "era_inSchool (Emuera Edition)": [([0, 0, 1, 0, 1, "E", "E", "E", "E", 0], "学校選択一覧")],
    "ShinEraTenseiP": [([0, 0, 1, 2, 1, 0, 0], "【RPG・進行】")],
}
# Discontinued variants at e90b10e. Keep exercising their existing routes
# and flag increases over the observed (errors, warnings).
REGRESSION_ONLY = {
    "eraGVT 社会派ニュース版(勝手版)": (43, 1),
    "eraMegaten": (9, 9),
    "eratohoK": (0, 2),
}
DATA = {"csv", "erb", "resources", "font", "xml", "gamedata", "mapdata", "dat"}
CONFIG = {"emuera.config", "setting.json", "flconfig.xml"}


def is_directory(path):
    info = path.lstat()
    if (getattr(info, "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT
            or not (stat.S_ISDIR(info.st_mode) or stat.S_ISREG(info.st_mode))):
        raise ValueError(f"Link or special file: {path}")
    return stat.S_ISDIR(info.st_mode)


def discover(root):
    dirs = sorted(p for p in root.iterdir() if is_directory(p))
    if {"csv", "erb"} <= {p.name.lower() for p in dirs}:
        yield root
    else:
        for sub in dirs:
            yield from discover(sub)


def stage(source, dest):
    def exclude(directory, names):
        skip = []
        for name in names:
            path = Path(directory) / name
            folder = is_directory(path)
            if path.parent == source and name.lower() not in (DATA if folder else CONFIG):
                skip.append(name)
        return skip

    shutil.copytree(source, dest, ignore=exclude, copy_function=shutil.copyfile)


def probe(cli, work):
    def invoke(cmd, *args):
        result = subprocess.run([cli, cmd, work / "game", "--json", *args],
                                cwd=work, timeout=180, capture_output=True)
        if not result.stdout:
            raise RuntimeError(f"{cmd} exited {result.returncode}: {result.stderr[:200]!r}")
        data = json.loads(result.stdout)
        if result.returncode and not (cmd == "check" and result.returncode == 1 and data["error_count"]):
            raise RuntimeError(data.get("error") or f"{cmd} exited {result.returncode}")
        return data

    check = invoke("check")
    title = check["game_title"]
    baseline = REGRESSION_ONLY.get(title)
    group = "regression only" if baseline else "compatibility"
    errors, warnings = check["error_count"], check["warning_count"]
    print(f'[{group}] {title}  errors={errors} warnings={warnings}', flush=True)
    if title not in PROBES:
        raise ValueError(f"No input sequence for {title}")
    for inputs, marker in PROBES[title]:
        args = [part for value in inputs for part in ("--input", str(value))]
        # The FGO intro polls GETMILLISECOND even when AWAIT is skipped.
        limit = "120000000" if title == "eraFGO K plus" else "8000000"
        run = invoke("run", "--auto-wait", "--seed", "1", "--max-steps", limit,
                     "--save-dir", work / "saves", *args)
        if (run["outcome"] != "WaitInput" or run["error"] or not run["pending_input"]
                or not any(marker in line for line in run["lines"][-64:])):
            raise RuntimeError(f'{run["outcome"]} {run["error"]} missing {marker}')
        print(f'  OK {marker} ({run["steps"]} steps)', flush=True)
    if baseline and (errors > baseline[0] or warnings > baseline[1]):
        raise RuntimeError(f"diagnostics increased from {baseline} to {(errors, warnings)}")
    return title


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("out", type=Path, help="new work directory outside the source tree")
    parser.add_argument("--cli", type=Path, default=Path("target/release/emuera-cli.exe"))
    opts = parser.parse_args()
    is_directory(opts.root)
    root, out, cli = opts.root.resolve(), opts.out.resolve(), opts.cli.resolve(strict=True)
    if out == root or root in out.parents:
        parser.error("output must be outside the source tree")
    games = list(discover(root))
    out.mkdir(parents=True, exist_ok=False)
    passed = set()
    failed = 0
    for index, game in enumerate(games):
        work = out / str(index)
        print(index, game.relative_to(root), flush=True)
        try:
            stage(game, work / "game")
            passed.add(probe(cli, work))
        except (OSError, ValueError, RuntimeError, subprocess.TimeoutExpired) as exc:
            failed += 1
            print(f"  FAIL {exc}", flush=True)
    missing = PROBES.keys() - passed
    print(f"{len(games) - failed}/{len(games)} passed, missing or failed: {sorted(missing)}")
    return int(bool(failed or missing))


if __name__ == "__main__":
    raise SystemExit(main())
