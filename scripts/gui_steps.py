"""Run a fixed list of inputs once through the packaged Emuera GUI and report the diagnostics.

Unlike gui_soak.py there is no repeating cycle or progress counter: each step waits for its
screen, sends its input and the run ends after the last step. The scenario JSON has
`name`, `steps` (the same step fields as gui_soak.py), optional `auto_wait` and optional
`allowed_diagnostics`, a list of regular expressions for known `position message` rows.
"""

import argparse
from datetime import datetime, timezone
import hashlib
import json
from pathlib import Path
import re
import shutil
import sys
import time

from gui_soak import DOM, WAIT_KEYS, copy_game, positive, steps
from soak_webdriver import Driver


def run(driver, plan, auto_wait, pace, stall, settle, emit, clock=time.monotonic, sleep=time.sleep, poll=0.2):
    """Play every step once. Returns the number of inputs sent."""
    index, inputs = 0, 0
    last_revision, sent_at = None, None
    deadline = clock() + stall
    while index < len(plan):
        sleep(poll)
        step = plan[index]
        try:
            state = driver.execute(DOM, [{"op": "observe"}])
        except RuntimeError as exc:
            if "timed out" not in str(exc) or clock() >= deadline:
                raise
            continue
        now = clock()
        if now >= deadline:
            tail = driver.execute(DOM, [{"op": "tail"}])
            emit("stopped", step=step.label, wait=state["wait"], kind=state["kind"], screen_tail=tail)
            raise RuntimeError(f"Timed out at {step.label} (wait={state['wait']}, kind={state['kind']})")
        if state["kind"] in {"quit", "error"}:
            raise RuntimeError(f"Game {state['kind']} at {step.label}")
        if state["dialog"] == "language":
            driver.execute(DOM, [{"op": "language"}])
            continue
        if state["dialog"]:
            raise RuntimeError(f"Unexpected dialog at {step.label}: {state['dialog']}")
        if not state["loaded"] or state["kind"] not in {"enter", "key", "int", "str"}:
            continue
        if sent_at is not None and now < sent_at + pace:
            continue
        # A screen redrawn with identical text keeps its revision. Accept it once the
        # previous input has had time to be processed.
        if state["revision"] == last_revision and (sent_at is None or now < sent_at + settle):
            continue
        result = driver.execute(DOM, [{"op": "match", "expect": step.js, "counter": None}])
        if result["revision"] != state["revision"]:
            continue
        matched = state["wait"] in step.waits and result["matched"]
        advance_wait = auto_wait and state["wait"] in WAIT_KEYS and not (step.waits & WAIT_KEYS)
        if not matched and not advance_wait:
            continue
        if state["revision"] == last_revision:
            # Same revision as the last submit: the page refuses a second submit of it, so
            # mark the screen as new by forcing a fresh observation key.
            driver.execute("window[Symbol.for('emuera-rs.soak.observed-screen')].submitted = -1;")
        request = {"op": "submit", "value": step.value if matched else "",
                   "wait": state["wait"], "revision": state["revision"]}
        if not driver.execute(DOM, [request]):
            continue
        inputs += 1
        emit("input", step=step.label if matched else "WAIT", wait=state["wait"],
             seconds_since_last=None if sent_at is None else round(now - sent_at, 3))
        last_revision, sent_at = state["revision"], now
        if matched:
            index += 1
            deadline = now + stall
    return inputs


CLICK_DEMO = """
const button = document.getElementById("launcher-demo-btn");
if (!button || button.disabled) return false;
button.click();
return true;
"""


def open_bundled_demo(driver, stall, clock=time.monotonic, sleep=time.sleep):
    """Wait for the launcher and press its "play the bundled demo" button."""
    deadline = clock() + stall
    while clock() < deadline:
        sleep(0.5)
        try:
            state = driver.execute(DOM, [{"op": "observe"}])
        except RuntimeError as exc:
            if "timed out" in str(exc):
                continue
            raise
        if state["dialog"] == "language":
            driver.execute(DOM, [{"op": "language"}])
        # Before a game loads the launcher is the page itself, not a dialog.
        elif state["dialog"] in (None, "launcher") and driver.execute(CLICK_DEMO):
            return
    raise RuntimeError("The launcher did not offer the bundled demo")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--app", type=Path, required=True, help="packaged GUI executable")
    parser.add_argument("--game", type=Path, help="game directory to copy (not with --launcher-demo)")
    parser.add_argument("--launcher-demo", action="store_true",
                        help="start on the launcher and open the bundled demo; --app must be the GUI "
                             "inside an extracted release, which is run in place")
    parser.add_argument("--scenario", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True, help="new directory for the copy, saves and report")
    parser.add_argument("--pace", type=positive, default=1, help="minimum seconds between inputs (default: 1)")
    parser.add_argument("--stall", type=positive, default=90, help="maximum seconds to reach the next step")
    parser.add_argument("--settle", type=positive, default=3,
                        help="seconds after an input before an unchanged screen counts as the next one")
    parser.add_argument("--endpoint", default="http://127.0.0.1:4444", help="local tauri-driver URL")
    args = parser.parse_args()
    try:
        app = args.app.resolve(strict=True)
        out = args.out.resolve()
        if args.launcher_demo == (args.game is not None):
            raise ValueError("Give either --game or --launcher-demo")
        source = None if args.launcher_demo else args.game.resolve(strict=True)
        if not app.is_file() or (source is not None and (
                not source.is_dir() or out == source or source in out.parents)):
            raise ValueError("Select a GUI executable, a game directory and an output outside the game")
        data = json.loads(args.scenario.read_text(encoding="utf-8-sig"))
        plan = steps(data["steps"])
        allowed = [re.compile(p) for p in data.get("allowed_diagnostics", [])]
        auto_wait = bool(data.get("auto_wait", False))
        driver = Driver(args.endpoint)
        out.mkdir(parents=True, exist_ok=False)
    except (OSError, ValueError, TypeError, KeyError, re.error) as exc:
        parser.exit(2, f"Cannot start: {exc}\n")

    summary = {"status": "failed", "scenario": data["name"], "steps": len(plan), "inputs": 0,
               "started_at": datetime.now(timezone.utc).isoformat(), "platform": sys.platform}
    start = time.monotonic()
    with (out / "events.jsonl").open("x", encoding="utf-8", buffering=1) as events:
        def emit(event, **fields):
            row = {"elapsed_seconds": round(time.monotonic() - start, 3), "event": event, **fields}
            print(json.dumps(row, ensure_ascii=False), file=events)

        try:
            driver.check_ready()
            if args.launcher_demo:
                summary["gui_sha256"] = hashlib.sha256(app.read_bytes()).hexdigest()
                driver.start(app, None, None, work_dir=out)
                open_bundled_demo(driver, args.stall)
            else:
                bin_dir = out / "bin"
                bin_dir.mkdir()
                binary = Path(shutil.copy2(app, bin_dir))
                summary["gui_sha256"] = hashlib.sha256(binary.read_bytes()).hexdigest()
                copy_game(source, out / "game")
                saves = out / "saves"
                saves.mkdir()
                driver.start(binary, out / "game", saves)
            summary["inputs"] = run(driver, plan, auto_wait, args.pace, args.stall, args.settle, emit)
            time.sleep(1)
            diagnostics = driver.execute(DOM, [{"op": "diagnostics"}])
            summary["diagnostics"] = diagnostics
            unexpected = [d for d in diagnostics
                          if not any(p.search(f"{d['position']} {d['message']}") for p in allowed)]
            summary["unexpected_diagnostics"] = unexpected
            summary["status"] = "passed" if not unexpected else "failed"
            if unexpected:
                summary["error"] = f"{len(unexpected)} unexpected diagnostic row(s)"
        except (OSError, ValueError, RuntimeError, KeyboardInterrupt) as exc:
            summary["error"] = str(exc) or "Interrupted"
            try:
                summary["diagnostics"] = driver.execute(DOM, [{"op": "diagnostics"}])
            except (OSError, RuntimeError):
                pass
        finally:
            try:
                driver.close()
            except RuntimeError as exc:
                summary["status"] = "failed"
                summary["close_error"] = str(exc)
            summary["seconds"] = round(time.monotonic() - start, 1)
            emit("finish", status=summary["status"])
            (out / "summary.json").write_text(json.dumps(summary, ensure_ascii=False, indent=2) + "\n",
                                              encoding="utf-8")
    print(f"{summary['status']}: {out / 'summary.json'}")
    if summary.get("error"):
        print(summary["error"], file=sys.stderr)
    return 0 if summary["status"] == "passed" else 1


if __name__ == "__main__":
    sys.exit(main())
