"""Opt-in Windows smoke tests for local variants. Never run the bundled executables."""
import argparse
import json
import shutil
import stat
import subprocess
import sys
from pathlib import Path


def _say(text):
    try:
        print(text, flush=True)
    except UnicodeEncodeError:
        encoding = getattr(sys.stdout, "encoding", None) or "utf-8"
        print(text.encode(encoding, errors="replace").decode(encoding), flush=True)

# GameBase title -> (inputs, final screen marker) per process. Each game gets fresh saves.
PROBES = {
    "era悪魔でメイド": [
        ([0, 0, "キャラメイクを完了する", 0, 0, 0, "Enter", 930, 5], "[999]就寝する"),
        ([1, 5, 999, 0], "[999]暇を潰す"),
        ([1, 5, 999, 0, 300, 100, 0, 0], "< 前回コマンド : 愛撫 >"),
    ],
    "erablue_resort": [([0, 0, 0, "変更しない", "変更しない", 0, 999], "どの口上を適用")],
    "eraFGO K plus": [([0, 1, 0, 1000, 97, 0, 30000, 0, 0, 100, 10002, 9999, 12], "本当に「いらない」")],
    "eraFL": [([0, 2, 5, 81, 92, 5], "第2期"), ([1, 5, 81], "第3期")],
    "eraGVT 社会派ニュース版(勝手版)": [([0, 1, 1000, 0, 0], "スケジュール設定")],
    "eraMegaten": [([0, 99, 0], "あなたの体型は")],
    "eraOCGⅡ": [
        ([0, 0, 0, 0, "変更しない", "変更しない", 1000, 0, 4, 0, 0, 1, 0, 1, 1, 0, 0, 200, 5], "起床設定"),
        ([1, 5, 100], "決闘者辞典[456]"),
        ([1, 5, 100, 412], "[前回調教コマンド: 勉強]"),
        ([1, 5, 100, 490, 1], "アナザー・ネオス"),
    ],
    "eratohoK": [([0, 1, 0], "都市をクリック")],
    "eraThe World": [([0] + [1] * 12 + [1999], "納戸（デフォルト設定）")],
    "era_inSchool (Emuera Edition)": [
        ([0, 0, 1, 0, 1, "E", "E", "E", "E", 0, 999, 999, 999, 0, 1, 1, 0, 99, "-1", 0, 999, 200, 5], "プロファイル"),
        ([1, 5, 102], "4月 7日(水) 夜"),
        ([1, 5, 102, 150, 1], "しばらく様子を見よう"),
    ],
    "ShinEraTenseiP": [([0, 0, 1, 2, 1, 0, 0], "【RPG・進行】")],
}
# Discontinued variants at e90b10e. Keep exercising their existing routes
# and flag increases over the observed (errors, warnings).
REGRESSION_ONLY = {
    "eraGVT 社会派ニュース版(勝手版)": (43, 1),
    "eraMegaten": (9, 9),
    "eratohoK": (0, 2),
}
# Local fixtures only. Copy the source slot, never the destination slot.
# Each input list starts a separate process with the same isolated save directory.
RESUME = {
    "erablue_resort": (99, 5, [
        ([1, 99, 0, 201, 5], "ゲームヘルプ"),
        ([1, 5], "ゲームヘルプ"),
        ([1, 5, 100, 406], "＜コマンド履歴:[暇を潰す]＞"),
    ]),
    "eraFL": (1000, 5, [
        ([1, 1000, 81, 92, 5], "第2期"),
        ([1, 5, 81], "第3期"),
        ([1, 1000, 15, 1, 1000, 3900, 150017, 150012, 150007, 150002, "[AUTO:1]"] + [""] * 28 + [92, 5, 0], "金:$13,700"),
        ([1, 5, 81, 0], "第3期"),
    ]),
    "eraThe World": (19, 4, [
        ([1, 19, 200, 4], "目を覚ます"), ([1, 4, 100], "移動[400]"),
        ([1, 4, 100, 410], "前回コマンド:掃除"),
        ([1, 4, 100, 410, 400, 601, 0], "前回コマンド:移動"),
    ]),
    "ShinEraTenseiP": (0, 5, [
        ([1, 0, 200, 5], "ターンエンド"), ([1, 5, 100], "2ターン目"),
        ([1, 5, 102, 99] + ["click"] * 4, "FIGHT"),
        ([1, 5, 102, 99] + ["click"] * 4 + [0, 0], "FIGHT"),
        ([1, 5, 102, 99] + ["click"] * 4 + [0, 0, 2], "[1008]表示情報切り替え"),
    ]),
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


def copy_slot(source, dest, slot):
    folder = source / "sav"
    if not is_directory(folder):
        raise ValueError(f"Expected save folder: {folder}")
    dest.mkdir(parents=True, exist_ok=False)
    filename = f"save{slot:02}.sav"
    for path in folder.iterdir():
        if path.name.lower() in (filename, "global.sav", "portrait_save.xml") and not is_directory(path):
            shutil.copyfile(path, dest / path.name.lower())
    if not (dest / filename).is_file():
        raise ValueError(f"Missing {filename}")


def probe(cli, work, save_source=None):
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
    _say(f'[{group}] {title}  errors={errors} warnings={warnings}')
    if title not in PROBES:
        raise ValueError(f"No input sequence for {title}")

    def play(inputs, marker, saves, limit):
        args = [part for value in inputs for part in ("--input", str(value))]
        run = invoke("run", "--auto-wait", "--seed", "1", "--max-steps", limit,
                     "--save-dir", saves, *args)
        if (run["outcome"] != "WaitInput" or run["error"] or not run["pending_input"]
                or not any(marker in line for line in run["lines"][-64:])):
            raise RuntimeError(f'{run["outcome"]} {run["error"]} missing {marker}')
        _say(f'  OK {marker} ({run["steps"]} steps)')

    # The FGO intro polls GETMILLISECOND even when AWAIT is skipped.
    for inputs, marker in PROBES[title]:
        play(inputs, marker, work / "saves", "120000000" if title == "eraFGO K plus" else "8000000")
    if save_source is not None and title in RESUME:
        slot, target, steps = RESUME[title]
        saves = work / "resume"
        copy_slot(save_source, saves / "sav", slot)
        for inputs, marker in steps:
            play(inputs, marker, saves, "32000000")
            if not (saves / "sav" / f"save{target:02}.sav").is_file():
                raise RuntimeError(f"Missing newly written slot {target}")
    if baseline and (errors > baseline[0] or warnings > baseline[1]):
        raise RuntimeError(f"diagnostics increased from {baseline} to {(errors, warnings)}")
    return title


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("out", type=Path, help="new work directory outside the source tree")
    parser.add_argument("--cli", type=Path, default=Path("target/release/emuera-cli.exe"))
    parser.add_argument("--existing-saves", action="store_true", help="also test local save fixtures")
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
        _say(f"{index} {game.relative_to(root)}")
        try:
            stage(game, work / "game")
            passed.add(probe(cli, work, game if opts.existing_saves else None))
        except (OSError, ValueError, RuntimeError, subprocess.TimeoutExpired) as exc:
            failed += 1
            _say(f"  FAIL {exc}")
    missing = PROBES.keys() - passed
    _say(f"{len(games) - failed}/{len(games)} passed, missing or failed: {sorted(missing)}")
    return int(bool(failed or missing))


if __name__ == "__main__":
    raise SystemExit(main())
