import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

import gui_llm_demo


@unittest.skipUnless(sys.platform == "linux", "Linux WebKitWebDriver launcher")
class LinuxProfileTest(unittest.TestCase):
    def test_private_profile_and_quoted_paths(self):
        with tempfile.TemporaryDirectory(prefix="試験 ' $HOME ") as directory:
            out = Path(directory)
            app = out / "demo ' app"
            app.write_text('#!/bin/sh\nprintf "%s\\n" "$HOME" "$XDG_DATA_HOME" "$XDG_CONFIG_HOME" "$XDG_CACHE_HOME" "$1"\n',
                           encoding="utf-8")
            app.chmod(0o700)
            launcher = gui_llm_demo.linux_launcher(app, out)
            lines = subprocess.check_output([launcher, "game path"], encoding="utf-8").splitlines()
            home = out / "linux-profile"
            self.assertEqual(lines, [str(home), str(home / "data"), str(home / "config"),
                                     str(home / "cache"), "game path"])
            with self.assertRaises(FileExistsError):
                gui_llm_demo.linux_launcher(app, out)


class SplitPlanTest(unittest.TestCase):
    def test_actions_split_the_step_list(self):
        step = {"label": "a", "wait": "IntValue", "expect": "x", "input": "1"}
        segments = gui_llm_demo.split_plan([step, {"action": "configure_llm"}, step, step,
                                            {"action": "cancel_async", "min_streamed_chars": 8}])
        self.assertEqual([kind for kind, _ in segments], ["steps", "action", "steps", "action"])
        self.assertEqual(len(segments[2][1]), 2)
        self.assertEqual(segments[3][1]["min_streamed_chars"], 8)

    def test_unknown_action_is_rejected(self):
        with self.assertRaises(ValueError):
            gui_llm_demo.split_plan([{"action": "rm"}])

    def test_bundled_scenario_parses(self):
        path = Path(__file__).with_name("soak-scenarios") / "hidamari-llm.json"
        data = json.loads(path.read_text(encoding="utf-8"))
        kinds = [segment.get("action") for segment in data["steps"] if "action" in segment]
        self.assertEqual(kinds, ["configure_llm", "cancel_async", "cancel_async", "server_stop", "server_start"])
        gui_llm_demo.split_plan(data["steps"])


if __name__ == "__main__":
    unittest.main()
