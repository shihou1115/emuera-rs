"""Check the platform-specific launch contract without starting a GUI."""

from pathlib import Path
import sys
import tempfile
import types
import unittest
from unittest.mock import Mock, patch

import soak_webdriver as wd


class LaunchTests(unittest.TestCase):
    def test_windows_preserves_game_arguments_and_attaches_to_private_port(self):
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp).resolve()
            app = out / "bin" / "Emuera Test.exe"
            game, saves = out / "日本語 game", out / "saves"
            app.parent.mkdir()
            saves.mkdir()
            driver = wd.Driver("http://127.0.0.1:4444")
            env = {"WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS": "--disable-background-networking"}
            helper = types.SimpleNamespace(isolated_environment=Mock(return_value=env))

            def launch(argv, *, env, cwd):
                self.assertEqual(argv, [str(app), str(game), "--save-dir", str(saves)])
                self.assertEqual(cwd, app.parent)
                self.assertIn("--remote-debugging-port=0", env["WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS"])
                profile = Path(env["WEBVIEW2_USER_DATA_FOLDER"])
                self.assertEqual(profile, out / "webview2-profile")
                port_file = profile / "EBWebView" / "DevToolsActivePort"
                port_file.parent.mkdir()
                port_file.write_text("47123\n/devtools/browser/fake\n", encoding="ascii")
                return Mock(poll=Mock(return_value=None))

            with patch.dict(sys.modules, {"soak_windows_profile": helper}), \
                    patch.object(wd.sys, "platform", "win32"), \
                    patch.object(wd.subprocess, "Popen", side_effect=launch), \
                    patch.object(driver, "_request", return_value={"sessionId": "owned"}) as request:
                driver.start(app, game, saves)
            self.assertEqual(driver.session_id, "owned")
            helper.isolated_environment.assert_called_once_with(out)
            caps = request.call_args.args[2]["capabilities"]["alwaysMatch"]
            self.assertEqual(caps, {"browserName": "webview2",
                                    "ms:edgeOptions": {"debuggerAddress": "127.0.0.1:47123"}})

    def test_failed_attach_stops_owned_app(self):
        driver = wd.Driver("http://127.0.0.1:4444")
        owned = Mock(pid=31415)
        owned.poll.side_effect = [None, 1]

        def launch(app, args, out):
            driver.app_process = owned
            return {}

        with patch.object(wd.sys, "platform", "win32"), \
                patch.object(driver, "_launch_windows", side_effect=launch), \
                patch.object(driver, "_request", side_effect=wd.DriverError("attach failed")), \
                patch.object(wd.subprocess, "CREATE_NO_WINDOW", 0, create=True), \
                patch.dict(wd.os.environ, {"SystemRoot": "Windows"}), \
                patch.object(wd.subprocess, "run") as terminate:
            with self.assertRaisesRegex(wd.DriverError, "attach failed"):
                driver.start("app", "game", "saves")
            self.assertEqual(terminate.call_args.args[0][1:], ["/PID", "31415", "/T", "/F"])
            self.assertIsNone(driver.app_process)
            owned.wait.assert_called_once()

    def test_linux_leaves_launch_and_exit_to_tauri_driver(self):
        driver = wd.Driver("http://127.0.0.1:4444")
        with patch.object(wd.sys, "platform", "linux"), \
                patch.object(driver, "_request", return_value={"sessionId": "owned"}) as request:
            driver.start("app", "game", "saves")
            caps = request.call_args.args[2]["capabilities"]["alwaysMatch"]
            self.assertEqual(caps, {"browserName": "wry", "tauri:options": {
                "application": str(Path("app").resolve()),
                "args": [str(Path("game").resolve()), "--save-dir", str(Path("saves").resolve())]}})
            driver.close()
            request.assert_called_with("DELETE", "/session/owned")


if __name__ == "__main__":
    unittest.main()
