"""Drive a local tauri-driver session for the GUI soak test (W3C WebDriver)."""

import http.client
import ipaddress
import json
import math
import os
from pathlib import Path
import subprocess
import sys
import time
from urllib.parse import quote, urlsplit


class DriverError(RuntimeError):
    def __init__(self, message, code=None):
        super().__init__(message)
        self.code = code


class Driver:
    def __init__(self, endpoint, timeout=10):
        url = urlsplit(endpoint)
        if (url.scheme != "http" or not url.hostname or url.username is not None
                or url.password is not None or url.query or url.fragment or url.path not in ("", "/")):
            raise ValueError("Expected a local tauri-driver URL such as http://127.0.0.1:4444")
        # Pin localhost to a loopback address; do not resolve arbitrary hostnames.
        host = "127.0.0.1" if url.hostname == "localhost" else url.hostname
        address = ipaddress.ip_address(host)
        if not address.is_loopback or "%" in host:
            raise ValueError("tauri-driver must run on a loopback address")
        self.host = str(address)
        self.port = url.port if url.port is not None else 80
        if self.port == 0 or not math.isfinite(timeout) or timeout <= 0:
            raise ValueError("Expected a nonzero port and a positive finite timeout")
        self.timeout = timeout
        self.session_id = None
        self.app_process = None
        self.devtools_port = None  # Windows only: the WebView's private DevTools port

    def _request(self, method, path, payload=None, timeout=None):
        body = json.dumps(payload, allow_nan=False).encode("utf-8") if payload is not None else None
        # A direct HTTPConnection never follows a redirect or uses a system proxy.
        conn = http.client.HTTPConnection(self.host, self.port, timeout=timeout or self.timeout)
        try:
            conn.request(method, path, body=body, headers={"Content-Type": "application/json"})
            response = conn.getresponse()
            status = response.status
            raw = response.read()
        except (OSError, http.client.HTTPException) as exc:
            raise DriverError(f"Local WebDriver {method} {path} failed: {exc}") from exc
        finally:
            conn.close()

        if method == "DELETE" and status == 204 and not raw:
            return None
        try:
            result = json.loads(raw)
        except (ValueError, UnicodeError):
            result = None
        if not 200 <= status < 300:
            value = result.get("value") if isinstance(result, dict) else None
            if isinstance(value, dict):
                code = value.get("error")
                message = str(value.get("message") or code or "WebDriver error")
            else:
                code = None
                message = raw[:300].decode("utf-8", errors="replace").strip()
            raise DriverError(f"WebDriver {method} {path}: HTTP {status} {message[:500]}", code)
        if not isinstance(result, dict) or "value" not in result:
            raise DriverError(f"WebDriver {method} {path} returned an invalid W3C response")
        return result["value"]

    def check_ready(self):
        status = self._request("GET", "/status")
        if not isinstance(status, dict) or not status.get("ready"):
            raise DriverError("Local WebDriver is not ready for a new GUI session")

    def _launch_windows(self, app, args, out):
        from soak_windows_profile import isolated_environment

        # EdgeDriver normalizes application arguments as browser switches. Launch
        # the host directly to preserve paths, spaces and the --save-dir value.
        profile = out / "webview2-profile"
        profile.mkdir()
        env = isolated_environment(out)
        env["WEBVIEW2_USER_DATA_FOLDER"] = str(profile)
        env["WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS"] = (
            env.get("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS", "")
            + " --remote-debugging-address=127.0.0.1 --remote-debugging-port=0"
        ).strip()
        self.app_process = subprocess.Popen([str(app), *args], env=env, cwd=app.parent)
        # Chromium publishes its OS-assigned port in this new private profile.
        # WebView2 runtimes may nest the Chromium data under EBWebView.
        files = [profile / "DevToolsActivePort", profile / "EBWebView" / "DevToolsActivePort"]
        deadline = time.monotonic() + max(60, self.timeout)
        while time.monotonic() < deadline:
            if self.app_process.poll() is not None:
                raise DriverError(f"GUI exited before WebView2 was ready (code {self.app_process.returncode})")
            for port_file in files:
                try:
                    lines = port_file.read_text(encoding="ascii").splitlines()
                except (FileNotFoundError, PermissionError):
                    continue
                if (len(lines) >= 2 and lines[1].startswith("/devtools/browser/")
                        and lines[0].isdecimal() and 0 < int(lines[0]) <= 65535):
                    self.devtools_port = int(lines[0])
                    return {"browserName": "webview2",
                            "ms:edgeOptions": {"debuggerAddress": f"127.0.0.1:{lines[0]}"}}
            time.sleep(0.1)
        raise DriverError("Timed out waiting for WebView2's private debugging port")

    def start(self, app, game_dir, save_dir, work_dir=None):
        """Launch the GUI on `game_dir`, or on its launcher when `game_dir` is None.

        Without a game and save directory, `work_dir` holds the isolated Windows profile.
        """
        if self.session_id is not None or self.app_process is not None:
            raise DriverError("A WebDriver session is already open")
        app = Path(app).resolve()
        args = []
        if game_dir is not None:
            args.append(str(Path(game_dir).resolve()))
        if save_dir is not None:
            args += ["--save-dir", str(Path(save_dir).resolve())]
        work = Path(work_dir).resolve() if work_dir is not None else Path(save_dir).resolve().parent
        try:
            if sys.platform == "win32":
                caps = self._launch_windows(app, args, work)
            else:
                caps = {"browserName": "wry", "tauri:options": {"application": str(app), "args": args}}
            self._open_session(caps)
        except BaseException:
            self._stop_app()
            raise

    def _open_session(self, caps):
        value = self._request("POST", "/session", {"capabilities": {"alwaysMatch": caps}},
                              timeout=max(60, self.timeout))
        session_id = value.get("sessionId") if isinstance(value, dict) else None
        if not isinstance(session_id, str) or not session_id or session_id in (".", ".."):
            raise DriverError("WebDriver did not return a session ID")
        self.session_id = session_id

    def _session_path(self):
        if self.session_id is None:
            raise DriverError("No WebDriver session is open")
        return "/session/" + quote(self.session_id, safe="")

    def execute(self, script, args=()):
        return self._request("POST", self._session_path() + "/execute/sync",
                             {"script": script, "args": list(args)})

    def close(self):
        try:
            if self.session_id is not None:
                try:
                    self._request("DELETE", self._session_path())
                except DriverError as exc:
                    if exc.code != "invalid session id":
                        raise
                self.session_id = None
        finally:
            self._stop_app()

    def _stop_app(self):
        process = self.app_process
        if process is None:
            return
        if process.poll() is None:
            # An attached WebView can survive DELETE /session. Target only the
            # process tree we launched, keeping the caller's driver running.
            taskkill = Path(os.environ["SystemRoot"]) / "System32" / "taskkill.exe"
            try:
                subprocess.run([str(taskkill), "/PID", str(process.pid), "/T", "/F"],
                               capture_output=True, timeout=10, creationflags=subprocess.CREATE_NO_WINDOW)
            finally:
                if process.poll() is None:
                    process.kill()
                process.wait(timeout=10)
        self.app_process = None
