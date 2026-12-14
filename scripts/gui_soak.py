"""Play a timed scenario through the packaged Emuera GUI and record its progress."""

import argparse
from dataclasses import dataclass
from datetime import datetime, timezone
import hashlib
import json
import math
import os
from pathlib import Path
import re
import shutil
import stat
import sys
import time

from soak_webdriver import Driver


HERE = Path(__file__).resolve().parent
WAIT_KEYS = {"AnyKey", "EnterKey"}
INPUT_TYPES = WAIT_KEYS | {"IntButton", "IntValue", "StrValue", "AnyValue"}
DOM = "return (" + (HERE / "soak_dom.js").read_text(encoding="utf-8") + ")(arguments[0]);"


@dataclass
class Step:
    label: str
    waits: set
    expect: re.Pattern
    value: str
    js: str = ""


def js_pattern(source):
    """Translate a scenario pattern so the page can match it without returning screen text.

    Without the m flag, JavaScript `$` matches only at the very end like Python `\\Z`.
    Python matches Unicode digits with `\\d` on str; `\\p{Nd}` keeps that in JavaScript.
    Python-only syntax (`\\A`, `\\z`, `(?P`, inline flags, a `$` before the end) is rejected.
    """
    out, i = [], 0
    while i < len(source):
        char = source[i]
        if char == "\\" and i + 1 < len(source):
            pair = source[i:i + 2]
            if pair in ("\\A", "\\z", "\\p", "\\P") or (pair == "\\Z" and i + 2 != len(source)):
                raise ValueError(f"Pattern cannot be matched in the page: {source!r}")
            out.append({"\\Z": "$", "\\d": "\\p{Nd}"}.get(pair, pair))
            i += 2
            continue
        if (char == "$" and i + 1 != len(source)) or (char == "(" and source.startswith("(?", i)
                                                       and not source.startswith(("(?:", "(?=", "(?!", "(?<=", "(?<!"), i)):
            raise ValueError(f"Pattern cannot be matched in the page: {source!r}")
        out.append(char)
        i += 1
    return "".join(out)


def steps(entries):
    if not isinstance(entries, list):
        raise ValueError("Expected a scenario step list")
    result = []
    for item in entries:
        waits = item["wait"]
        waits = [waits] if isinstance(waits, str) else waits
        if not isinstance(waits, list) or not waits or not set(waits) <= INPUT_TYPES:
            raise ValueError(f"Unknown wait type in {item!r}")
        if not all(isinstance(item[key], str) for key in ("label", "expect", "input")):
            raise ValueError("A step requires string label, expect and input fields")
        if not item["expect"] or not item["label"]:
            raise ValueError("A step requires a nonempty label and screen pattern")
        result.append(Step(item["label"], set(waits), re.compile(item["expect"]), item["input"],
                           js_pattern(item["expect"])))
    return result


def scenario(path):
    data = json.loads(path.read_text(encoding="utf-8-sig"))
    counter = re.compile(data["counter"])
    js_pattern(data["counter"])
    startup, cycle = steps(data["startup"]), steps(data["cycle"])
    auto_wait = data.get("auto_wait", False)
    if not isinstance(data["name"], str) or not cycle or counter.groups != 1 or not isinstance(auto_wait, bool):
        raise ValueError("A scenario needs a name, a cycle and one integer capture group in counter")
    return data["name"], startup, cycle, counter, auto_wait


def copy_game(source, dest):
    # Do not follow game links or Windows junctions into other directories.
    def check_entries(directory, names):
        for name in names:
            info = (Path(directory) / name).lstat()
            if (not (stat.S_ISREG(info.st_mode) or stat.S_ISDIR(info.st_mode))
                    or getattr(info, "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT):
                raise ValueError(f"Game contains a link, reparse point or special file: {name}")
        return []

    shutil.copytree(source, dest, ignore=check_entries)


def save_files(root):
    """Preserve the game's flat or sav/ layout below --save-dir."""
    files = []
    for folder in (root, root / "sav"):
        if not folder.exists():
            continue
        info = folder.lstat()
        if not stat.S_ISDIR(info.st_mode) or getattr(info, "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT:
            raise ValueError(f"Expected a regular save directory: {folder}")
        for path in sorted(folder.glob("*.sav")):
            info = path.lstat()
            if not stat.S_ISREG(info.st_mode) or getattr(info, "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT:
                raise ValueError(f"Expected a regular save file: {path}")
            files.append(path.relative_to(root))
    return files


class MemorySampler:
    """Measure the private executable and its WebView descendants when psutil is available."""

    def __init__(self, executable):
        try:
            import psutil
        except ImportError:
            psutil = None
        self.psutil = psutil
        self.executable = os.path.normcase(str(executable))
        self.root = None

    def rss(self):
        """Return total RSS, total private bytes (Windows commit) and a per-process breakdown."""
        ps = self.psutil
        if ps is None:
            return None
        try:
            if self.root is None:
                self.root = next((p for p in ps.process_iter(["exe"])
                                  if os.path.normcase(p.info["exe"] or "") == self.executable), None)
            if self.root is None or not self.root.is_running():
                return None
            processes = []
            for process in [self.root, *self.root.children(recursive=True)]:
                try:
                    info = process.memory_info()
                    processes.append({"pid": process.pid, "name": process.name(), "rss": info.rss,
                                      "private": getattr(info, "private", None)})
                except (ps.NoSuchProcess, ps.AccessDenied):
                    continue
            private = [p["private"] for p in processes]
            return {"rss_bytes": sum(p["rss"] for p in processes),
                    "private_bytes": sum(private) if private and None not in private else None,
                    "processes": processes}
        except (ps.NoSuchProcess, ps.AccessDenied):
            return None


def play(driver, plan, duration, pace, stall, emit, sample, summary, clock=time.monotonic, sleep=time.sleep,
         heap=None, heap_interval=300, poll=0.2):
    _, startup, cycle, counter, auto_wait = plan
    counter_js = js_pattern(counter.pattern)
    sequence = startup or cycle
    index = 0
    last_revision = None
    last_counter = None
    play_start = None
    sent_at = None
    response_seconds = None
    match_cache = None
    next_heap = None
    next_sample = clock()
    deadline = clock() + stall

    def stop(reason):
        # Screen text crosses WebDriver only here, once, for the failure report.
        try:
            tail = driver.execute(DOM, [{"op": "tail"}])
        except (OSError, RuntimeError):
            tail = None
        emit("stopped", step=step.label, wait=state["wait"], kind=state["kind"], screen_tail=tail)
        raise RuntimeError(reason)

    while True:
        sleep(min(poll, pace))
        step = sequence[index]
        try:
            summary["polls"] = summary.get("polls", 0) + 1
            state = driver.execute(DOM, [{"op": "observe"}])
        except RuntimeError as exc:
            # The first scripts can wait for the WebView to finish loading. A page that
            # stays unresponsive still ends at the stall deadline below.
            if "timed out" not in str(exc) or clock() >= deadline:
                raise
            emit("driver_timeout", step=step.label)
            continue
        now = clock()

        if play_start is not None:
            summary["play_seconds"] = now - play_start
        if now >= deadline:
            stop(f"Timed out at {step.label} (wait={state['wait']}, kind={state['kind']})")
        if now >= next_sample:
            memory = sample()
            emit("sample", cycles=summary["cycles"], **(memory or {"rss_bytes": None}))
            if memory is not None:
                summary["rss_samples"] += 1
                summary["peak_sampled_rss_bytes"] = max(summary["peak_sampled_rss_bytes"] or 0, memory["rss_bytes"])
                if memory.get("private_bytes") is not None:
                    summary["peak_sampled_private_bytes"] = max(
                        summary.get("peak_sampled_private_bytes") or 0, memory["private_bytes"])
            next_sample = now + 10
        # Forced GC pauses the page, so sample only while no input awaits its response.
        if (heap is not None and play_start is not None and now >= next_heap
                and (sent_at is None or response_seconds is not None)):
            try:
                emit("heap", cycles=summary["cycles"], counter=last_counter, polls=summary.get("polls", 0),
                     **heap())
                summary["heap_samples"] = summary.get("heap_samples", 0) + 1
            except Exception as exc:  # A failed probe must not end the soak run.
                emit("heap_error", error=str(exc))
            next_heap = clock() + heap_interval
            continue
        if state["kind"] in {"quit", "error"}:
            stop(f"Game {state['kind']} at {step.label}")
        if state.get("diagnostic") in {"Error", "Fatal"}:
            stop(f"Game diagnostic {state['diagnostic']} at {step.label}")
        if state["dialog"] == "language":
            driver.execute(DOM, [{"op": "language"}])
            continue
        if state["dialog"]:
            stop(f"Unexpected dialog at {step.label}: {state['dialog']}")
        if not state["loaded"] or state["revision"] == last_revision or state["kind"] not in {"enter", "key", "int", "str"}:
            continue
        candidate = sequence is cycle and index == 0
        key = (state["revision"], id(sequence), index)
        if match_cache is None or match_cache[0] != key:
            match_cache = (key, driver.execute(DOM, [{"op": "match", "expect": step.js,
                                                       "counter": counter_js if candidate else None}]))
        result = match_cache[1]
        if result["revision"] != state["revision"]:
            match_cache = None  # The screen changed between the two calls; observe again.
            continue
        matched = state["wait"] in step.waits and result["matched"]
        advance_wait = auto_wait and state["wait"] in WAIT_KEYS and not (step.waits & WAIT_KEYS)
        if not matched and not advance_wait:
            continue
        if sent_at is not None:
            if response_seconds is None:
                response_seconds = now - sent_at
                summary["max_observed_response_seconds"] = max(summary["max_observed_response_seconds"], response_seconds)
                emit("response", seconds=response_seconds, next_step=step.label)
            if now < sent_at + pace:
                continue

        checkpoint = matched and candidate
        finish = checkpoint and play_start is not None and now - play_start >= duration
        if checkpoint:
            if result["counter"] is None:
                stop(f"Progress counter missing at {step.label}")
            observed = int(result["counter"])
            if last_counter is not None and observed <= last_counter:
                stop(f"Game counter did not advance: {last_counter} -> {observed}")
        if not finish:
            request = {"op": "submit", "value": step.value if matched else "",
                       "wait": state["wait"], "revision": state["revision"]}
            if not driver.execute(DOM, [request]):
                continue
        if checkpoint:
            if play_start is None:
                play_start = now
                next_heap = now
                summary["first_counter"] = observed
            else:
                summary["cycles"] += 1
            last_counter = observed
            summary["last_counter"] = observed
            emit("checkpoint", counter=observed, cycles=summary["cycles"])
        if finish:
            return
        summary["inputs"] += 1
        emit("input", step=step.label if matched else "WAIT", wait=state["wait"])
        last_revision = state["revision"]
        sent_at, response_seconds = now, None
        if matched:
            index += 1
            if index == len(sequence):
                sequence, index = cycle, 0
            deadline = now + stall


def positive(value):
    number = float(value)
    if not math.isfinite(number) or number <= 0:
        raise argparse.ArgumentTypeError("expected a positive finite number")
    return number


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--app", type=Path, required=True, help="packaged GUI executable")
    parser.add_argument("--game", type=Path, required=True, help="game directory to copy")
    parser.add_argument("--out", type=Path, required=True, help="new directory for the copy, saves and report")
    parser.add_argument("--scenario", type=Path, default=HERE / "soak-scenarios" / "hidamari.json")
    parser.add_argument("--minutes", type=positive, default=30, help="minimum active play duration")
    parser.add_argument("--pace", type=positive, default=3, help="minimum seconds between inputs (default: 3)")
    parser.add_argument("--stall", type=positive, default=60, help="maximum seconds to reach the next step")
    parser.add_argument("--endpoint", default="http://127.0.0.1:4444", help="local tauri-driver URL")
    parser.add_argument("--poll", type=positive, default=0.2,
                        help="seconds between screen-state checks (default: 0.2)")
    parser.add_argument("--heap-minutes", type=positive, default=None,
                        help="Windows: every N minutes, force GC and record heap and DOM counters over DevTools")
    parser.add_argument("--saves-from", type=Path, default=None,
                        help="copy the save files of an earlier run (its saves directory) before starting")
    args = parser.parse_args()
    try:
        app, source = args.app.resolve(strict=True), args.game.resolve(strict=True)
        out = args.out.resolve()
        if not app.is_file() or not source.is_dir() or out == source or source in out.parents:
            raise ValueError("Select a GUI executable, a game directory and an output outside the game")
        if not math.isfinite(args.minutes * 60):
            raise ValueError("--minutes is too large")
        if args.stall <= args.pace:
            raise ValueError("--stall must be greater than --pace")
        seed = save_files(args.saves_from.resolve(strict=True)) if args.saves_from else []
        if args.saves_from and not seed:
            raise ValueError("--saves-from has no .sav files")
        plan = scenario(args.scenario)
        driver = Driver(args.endpoint)
        out.mkdir(parents=True, exist_ok=False)
    except (OSError, ValueError, TypeError, KeyError, re.error) as exc:
        parser.exit(2, f"Cannot start soak test: {exc}\n")

    summary = {"status": "failed", "scenario": plan[0], "requested_minutes": args.minutes,
               "started_at": datetime.now(timezone.utc).isoformat(), "platform": sys.platform,
               "pace_seconds": args.pace, "stall_seconds": args.stall, "poll_seconds": args.poll,
               "cycles": 0, "inputs": 0, "play_seconds": 0, "rss_samples": 0,
               "peak_sampled_rss_bytes": None, "peak_sampled_private_bytes": None,
               "max_observed_response_seconds": 0}
    start = time.monotonic()
    with (out / "events.jsonl").open("x", encoding="utf-8", buffering=1) as events:
        def emit(event, **fields):
            row = {"elapsed_seconds": round(time.monotonic() - start, 3), "event": event, **fields}
            print(json.dumps(row, ensure_ascii=False), file=events)

        try:
            driver.check_ready()
            bin_dir = out / "bin"
            bin_dir.mkdir()
            binary = Path(shutil.copy2(app, bin_dir))
            summary["gui_sha256"] = hashlib.sha256(binary.read_bytes()).hexdigest()
            copy_game(source, out / "game")
            saves = out / "saves"
            saves.mkdir()
            for path in seed:
                (saves / path).parent.mkdir(exist_ok=True)
                shutil.copy2(args.saves_from / path, saves / path)
            if seed:
                summary["seeded_saves"] = [path.as_posix() for path in seed]
            driver.start(binary, out / "game", saves)
            sampler = MemorySampler(binary)
            heap = None
            if args.heap_minutes is not None:
                if driver.devtools_port is None:
                    raise ValueError("--heap-minutes needs the WebView's DevTools port (Windows only)")
                from soak_cdp import HeapProbe
                heap = HeapProbe(driver.devtools_port).sample
            play(driver, plan, args.minutes * 60, args.pace, args.stall, emit, sampler.rss, summary,
                 heap=heap, heap_interval=(args.heap_minutes or 5) * 60, poll=args.poll)
            summary["status"] = "passed"
        except (OSError, ValueError, RuntimeError, KeyboardInterrupt) as exc:
            summary["error"] = str(exc) or "Interrupted"
        finally:
            try:
                driver.close()
            except RuntimeError as exc:
                summary["status"] = "failed"
                summary["close_error"] = str(exc)
            emit("finish", status=summary["status"])
            (out / "summary.json").write_text(json.dumps(summary, ensure_ascii=False, indent=2) + "\n",
                                              encoding="utf-8")
    print(f"{summary['status']}: {out / 'summary.json'}")
    if summary.get("error"):
        print(summary["error"], file=sys.stderr)
    return 0 if summary["status"] == "passed" else 1


if __name__ == "__main__":
    sys.exit(main())
