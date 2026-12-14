"""Run emuera-cli under the Emuera Compatibility Survey replay harness.

Invoked by the survey's ``--adapter`` JSON with the working directory set to the
staged fixture. Usage: ``runner.py <emuera-cli> <survey arguments...>``.

* Inputs come from ``--inputs FILE`` when given, otherwise from stdin, one per line.
* Console lines go to stdout (UTF-8). OUTPUTLOG writes ``emuera.log`` itself.
* The stop diagnostic is written to ``.survey-diagnostic.json`` (survey-json format).
"""

import json
import re
import subprocess
import sys
from pathlib import Path

DIAGNOSTIC = Path(".survey-diagnostic.json")
SCRIPT_END = "予期しないスクリプト終端です"
# Exceptions the engine raises as EmueraError::Unexpected; System.OverflowException stays a
# CodeEE-style runtime stop, which is how the C# evidence records it.
UNEXPECTED = re.compile(r"System\.(IndexOutOfRange|NullReference)Exception:")
POSITION = re.compile(r"^(?P<message>.*) \((?P<file>[^():]+\.(?:ERB|ERH)):(?P<line>\d+)\)$", re.I | re.S)


def read_lines(raw):
    text = raw.decode("utf-8-sig", errors="replace").replace("\r\n", "\n").replace("\r", "\n")
    lines = text.split("\n")
    if lines and lines[-1] == "":
        lines.pop()
    return lines


def main():
    engine, *args = sys.argv[1:]
    game = Path.cwd()
    debug = False
    tape = None
    rest = iter(args)
    for arg in rest:
        if arg == "--debug":
            debug = True
        elif arg == "--inputs":
            tape = read_lines((game / next(rest)).read_bytes())
        elif arg in ("--layout", "--encoding", "--save-format"):
            next(rest)
    if tape is None:
        tape = read_lines(sys.stdin.buffer.read())

    command = [engine, "run", str(game), "--json", "--auto-wait", "--typed-ahead", "--max-steps", "50000000"]
    if debug:
        command.append("--debug")
    for value in tape:
        command += ["--input", value]
    result = subprocess.run(command, capture_output=True)
    try:
        data = json.loads(result.stdout.decode("utf-8"))
    except ValueError:
        sys.stderr.buffer.write(result.stdout + result.stderr)
        return 2

    out = "".join(line + "\n" for line in data.get("lines", []))
    sys.stdout.buffer.write(out.encode("utf-8"))
    sys.stdout.flush()

    stop = None
    error = data.get("error")
    load_error = data.get("erb_load_error")
    header_error = data.get("erh_load_error")
    if error and header_error:
        # Start-up refused because the ERH header load failed (C# LoadHeaderFiles == false).
        name = Path(header_error["file"].replace("\\", "/")).name
        stop = {"kind": "header_load", "file": name, "line": int(header_error["line_no"]), "message": header_error["message"]}
        DIAGNOSTIC.write_text(json.dumps({"stop": stop}, ensure_ascii=False), encoding="utf-8")
        sys.stderr.write(error + "\n")
    elif error and load_error:
        # Start-up refused because the ERB load had errors (C# ErbLoader noError == false).
        name = Path(load_error["file"].replace("\\", "/")).name
        stop = {"kind": "erb_load", "file": name, "line": int(load_error["line_no"]), "message": load_error["message"]}
        DIAGNOSTIC.write_text(json.dumps({"stop": stop}, ensure_ascii=False), encoding="utf-8")
        sys.stderr.write(error + "\n")
    elif error:
        match = POSITION.match(error.strip())
        if match:
            name = Path(match["file"].replace("\\", "/")).name
            message = match["message"].strip()
            for prefix in ("Error: ", "Code error: "):
                message = message.removeprefix(prefix)
            stop = {"file": name, "line": int(match["line"]), "message": message}
            if UNEXPECTED.match(message):
                # A .NET exception C# does not catch as CodeEE (EmueraError::Unexpected).
                stop["kind"] = "unexpected_runtime"
            DIAGNOSTIC.write_text(json.dumps({"stop": stop}, ensure_ascii=False), encoding="utf-8")
        elif error.strip() == SCRIPT_END:
            # C# handleExceptionInSystemProc: the script ran off its end ("関数の終端でエラー").
            stop = {"kind": "script_end", "message": SCRIPT_END}
            DIAGNOSTIC.write_text(json.dumps({"stop": stop}, ensure_ascii=False), encoding="utf-8")
        sys.stderr.write(error + "\n")
    else:
        DIAGNOSTIC.write_text(json.dumps({"stop": None}), encoding="utf-8")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
