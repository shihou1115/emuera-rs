"""Play the bundled demo with a local LM Studio server through the packaged GUI.

The scenario is a gui_steps.py step list with action entries between the steps:

- `{"action": "configure_llm"}` opens Settings > LLM connection settings through the menu
  event, enters the endpoint and model, runs the dialog's connection test and saves.
- `{"action": "cancel_async", "min_streamed_chars": N}` waits until N characters of the
  streamed reply are shown (0: no wait), presses the pending request's cancel button and
  checks that the partial stream is cleared.
- `{"action": "server_stop"}` / `{"action": "server_start"}` stop and restart the LM Studio
  HTTP server with `lms`, then confirm the endpoint is down / up.

The GUI is started on its launcher with an isolated profile, so the user's own LLM settings
are never read or changed.
"""

import argparse
from datetime import datetime, timezone
import hashlib
import json
from pathlib import Path
import re
import shlex
import shutil
import subprocess
import sys
import time
import urllib.error
import urllib.request

from gui_soak import DOM, positive, steps
from gui_steps import open_bundled_demo, run
from soak_webdriver import Driver

OPEN_LLM_DIALOG = """
const tauri = window.__TAURI__;
if (!tauri || !tauri.event) return false;
tauri.event.emit("menu-action", "llm");
return true;
"""

FILL_LLM_DIALOG = """
const [baseUrl, model] = arguments;
const get = (id) => document.getElementById(id);
const enabled = get("llm-enabled"), url = get("llm-base-url"), name = get("llm-model");
if (!enabled || !url || !name) return false;
const type = (input, value) => {
  input.value = value;
  input.dispatchEvent(new Event("input", { bubbles: true }));
  input.dispatchEvent(new Event("change", { bubbles: true }));
};
type(url, baseUrl);
type(name, model);
if (!enabled.checked) enabled.click();
return enabled.checked && url.value === baseUrl && name.value === model;
"""

DIALOG_STATE = """
const get = (id) => document.getElementById(id);
const box = get("llm-test-result");
const head = box && !box.classList.contains("hidden") ? box.firstElementChild : null;
return {
  open: Boolean(get("llm-enabled")),
  busy: Boolean(get("llm-test-btn")?.disabled),
  // Only the status line (success, time, model, token counts), not the model's reply.
  result: head ? head.textContent.trim().slice(0, 300) : null,
  invalid: [...document.querySelectorAll(".modal .invalid")].map((e) => e.id || e.tagName),
};
"""

# Length of the live LLM stream line under the console (not its text).
STREAM_LENGTH = """
const line = [...document.querySelectorAll("#console-viewport > div.line")]
  .find((node) => node.style.whiteSpace === "pre-wrap");
return line && !line.hidden ? line.textContent.length : 0;
"""

CLICK = """
const node = document.querySelector(arguments[0]);
if (!node || node.disabled || node.offsetParent === null) return false;
node.click();
return true;
"""


def wait_for(probe, timeout, what, sleep=time.sleep, clock=time.monotonic, poll=0.2):
    deadline = clock() + timeout
    while clock() < deadline:
        value = probe()
        if value:
            return value
        sleep(poll)
    raise RuntimeError(f"Timed out waiting for {what}")


def endpoint_up(base_url):
    try:
        with urllib.request.urlopen(base_url.rstrip("/") + "/models", timeout=3) as response:
            return response.status == 200
    except (urllib.error.URLError, OSError):
        return False


def configure_llm(driver, base_url, model, emit):
    if not driver.execute(OPEN_LLM_DIALOG):
        raise RuntimeError("The page has no Tauri event API to open the LLM settings")
    wait_for(lambda: driver.execute(DIALOG_STATE)["open"], 15, "the LLM settings dialog")
    if not driver.execute(FILL_LLM_DIALOG, [base_url, model]):
        raise RuntimeError("Could not fill the LLM settings dialog")
    if not driver.execute(CLICK, ["#llm-test-btn"]):
        raise RuntimeError("The connection test button is not available")

    def finished():
        state = driver.execute(DIALOG_STATE)
        return state if state["result"] and not state["busy"] and "実行中" not in state["result"] else None

    state = wait_for(finished, 120, "the connection test")
    emit("llm_connection_test", result=state["result"], invalid=state["invalid"])
    if not state["result"].startswith("成功"):
        raise RuntimeError(f"Connection test failed: {state['result']}")
    if not driver.execute(CLICK, ["#llm-save"]):
        raise RuntimeError("The save button is not available")
    wait_for(lambda: not driver.execute(DIALOG_STATE)["open"], 15, "the LLM settings dialog to close")
    return state["result"]


def cancel_async(driver, emit, min_streamed=0):
    """Press the pending request's cancel button, optionally once streamed text is shown."""
    started = time.monotonic()
    streamed = 0
    if min_streamed:
        streamed = wait_for(lambda: driver.execute(STREAM_LENGTH) >= min_streamed and driver.execute(STREAM_LENGTH),
                            60, "streamed LLM text", poll=0.05)
    wait_for(lambda: driver.execute(CLICK, ["#wait-chip button"]), 60, "the LLM cancel button", poll=0.05)
    emit("llm_cancel_clicked", seconds_waited=round(time.monotonic() - started, 3), streamed_chars=streamed)
    # The partial stream must not stay on screen once the request is cancelled.
    wait_for(lambda: driver.execute(STREAM_LENGTH) == 0, 15, "the cancelled stream to clear")


def lms(lms_path, *args):
    result = subprocess.run([lms_path, *args], capture_output=True, text=True, encoding="utf-8",
                            errors="replace", timeout=120)
    if result.returncode:
        raise RuntimeError(f"lms {' '.join(args)} failed: {result.stderr.strip() or result.stdout.strip()}")


def split_plan(entries):
    """Return a list of ("steps", [Step]) and ("action", dict) segments."""
    segments, pending = [], []
    for item in entries:
        if "action" in item:
            if pending:
                segments.append(("steps", steps(pending)))
                pending = []
            if item["action"] not in {"configure_llm", "cancel_async", "server_stop", "server_start"}:
                raise ValueError(f"Unknown action {item['action']!r}")
            segments.append(("action", item))
        else:
            pending.append(item)
    if pending:
        segments.append(("steps", steps(pending)))
    return segments


def linux_launcher(app, out):
    # WebKitWebDriver launches the application from the driver's environment.
    # Set the profile in the child, without changing the driver or LM Studio.
    home = out / "linux-profile"
    home.mkdir(mode=0o700)
    launcher = home / "launch"
    launcher.write_text(
        "#!/bin/sh\n"
        f"export HOME={shlex.quote(str(home))}\n"
        'export XDG_DATA_HOME="$HOME/data" XDG_CONFIG_HOME="$HOME/config" XDG_CACHE_HOME="$HOME/cache"\n'
        f'exec {shlex.quote(str(app))} "$@"\n',
        encoding="utf-8",
    )
    launcher.chmod(0o700)
    return launcher


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--app", type=Path, required=True,
                        help="GUI inside an extracted release that ships examples/llm-demo (run in place)")
    parser.add_argument("--scenario", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True, help="new directory for the profile and report")
    parser.add_argument("--base-url", default="http://127.0.0.1:1234/v1", help="loopback OpenAI-compatible URL")
    parser.add_argument("--model", required=True, help="model ID loaded in LM Studio")
    parser.add_argument("--lms", default=shutil.which("lms") or "lms", help="LM Studio CLI")
    parser.add_argument("--pace", type=positive, default=1)
    parser.add_argument("--stall", type=positive, default=120)
    parser.add_argument("--settle", type=positive, default=3)
    parser.add_argument("--endpoint", default="http://127.0.0.1:4444", help="local tauri-driver URL")
    args = parser.parse_args()
    try:
        app = args.app.resolve(strict=True)
        out = args.out.resolve()
        data = json.loads(args.scenario.read_text(encoding="utf-8-sig"))
        segments = split_plan(data["steps"])
        allowed = [re.compile(p) for p in data.get("allowed_diagnostics", [])]
        auto_wait = bool(data.get("auto_wait", False))
        # The launcher runs the bundled demo in place, so its saves land next to the game.
        leftovers = sorted(p.name for p in (app.parent / "examples" / "llm-demo").glob("save*.sav*"))
        if leftovers:
            raise ValueError(f"Remove earlier saves from the bundled demo first: {', '.join(leftovers)}")
        if not endpoint_up(args.base_url):
            raise ValueError(f"{args.base_url} does not answer; start the LM Studio server first")
        driver = Driver(args.endpoint)
        out.mkdir(parents=True, exist_ok=False)
    except (OSError, ValueError, TypeError, KeyError, re.error) as exc:
        parser.exit(2, f"Cannot start: {exc}\n")

    summary = {"status": "failed", "scenario": data["name"], "model": args.model, "inputs": 0,
               "started_at": datetime.now(timezone.utc).isoformat(), "platform": sys.platform,
               "gui_sha256": hashlib.sha256(app.read_bytes()).hexdigest()}
    start = time.monotonic()
    server_stopped = False
    with (out / "events.jsonl").open("x", encoding="utf-8", buffering=1) as events:
        def emit(event, **fields):
            row = {"elapsed_seconds": round(time.monotonic() - start, 3), "event": event, **fields}
            print(json.dumps(row, ensure_ascii=False), file=events)

        try:
            driver.check_ready()
            executable = linux_launcher(app, out) if sys.platform == "linux" else app
            driver.start(executable, None, None, work_dir=out)
            open_bundled_demo(driver, args.stall)
            for kind, segment in segments:
                if kind == "steps":
                    summary["inputs"] += run(driver, segment, auto_wait, args.pace, args.stall, args.settle, emit)
                    continue
                action = segment["action"]
                emit("action", action=action)
                if action == "configure_llm":
                    summary["connection_test"] = configure_llm(driver, args.base_url, args.model, emit)
                    if sys.platform == "linux":
                        configs = [out / "linux-profile/data/org.emuera.desktop/llm_config.json"]
                    else:
                        configs = list(out.glob("windows-profile-*/AppData/Roaming/org.emuera.desktop/llm_config.json"))
                    saved = json.loads(configs[0].read_text(encoding="utf-8")) if len(configs) == 1 else {}
                    if not (saved.get("enabled") and saved.get("model") == args.model):
                        raise RuntimeError("The saved profile has no enabled LLM configuration")
                elif action == "cancel_async":
                    cancel_async(driver, emit, int(segment.get("min_streamed_chars", 0)))
                elif action == "server_stop":
                    lms(args.lms, "server", "stop")
                    server_stopped = True
                    wait_for(lambda: not endpoint_up(args.base_url), 30, "the LM Studio server to stop")
                else:
                    lms(args.lms, "server", "start")
                    wait_for(lambda: endpoint_up(args.base_url), 60, "the LM Studio server to start")
                    server_stopped = False
            time.sleep(1)
            diagnostics = driver.execute(DOM, [{"op": "diagnostics"}])
            summary["diagnostics"] = diagnostics
            unexpected = [d for d in diagnostics
                          if not any(p.search(f"{d['position']} {d['message']}") for p in allowed)]
            summary["unexpected_diagnostics"] = unexpected
            summary["status"] = "passed" if not unexpected else "failed"
            if unexpected:
                summary["error"] = f"{len(unexpected)} unexpected diagnostic row(s)"
        except (OSError, ValueError, RuntimeError, subprocess.SubprocessError, KeyboardInterrupt) as exc:
            summary["error"] = str(exc) or "Interrupted"
            try:
                summary["diagnostics"] = driver.execute(DOM, [{"op": "diagnostics"}])
            except (OSError, RuntimeError):
                pass
        finally:
            if server_stopped:
                try:
                    lms(args.lms, "server", "start")
                except (OSError, RuntimeError, subprocess.SubprocessError) as exc:
                    summary["restart_error"] = str(exc)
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
