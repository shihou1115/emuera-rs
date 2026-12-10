import json
from pathlib import Path
import unittest

import gui_llm_demo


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
