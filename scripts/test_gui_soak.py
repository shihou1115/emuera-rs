"""Exercise the real Hidamari soak scenario with a simulated clock and GUI."""

import json
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest

import gui_soak as soak


class ResumeTests(unittest.TestCase):
    def test_save_layouts(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "sav").mkdir()
            (root / "sav/save05.sav").touch()
            (root / "sav/other.txt").touch()
            self.assertEqual(soak.save_files(root), [Path("sav/save05.sav")])
            (root / "save05.sav").touch()
            self.assertEqual(soak.save_files(root), [Path("save05.sav"), Path("sav/save05.sav")])

    def test_erafl_uses_cumulative_period(self):
        _, _, cycle, counter, _ = soak.scenario(soak.HERE / "soak-scenarios" / "erafl-resume.json")
        self.assertEqual(counter.search("冬季　第6期　　62期目　『名もなき領地』").group(1), "62")
        self.assertEqual(cycle[0].value, "81")


class Clock:
    def __init__(self):
        self.now = 0.0

    def __call__(self):
        return self.now

    def sleep(self, seconds):
        self.now += seconds


class HidamariGUI:
    """The screen advances only after the expected input has been accepted."""

    def __init__(self, clock, load_seconds=0, fault=None):
        self.clock = clock
        self.ready_at = clock() + load_seconds
        self.fault = fault
        self.inputs = []
        self.first_day_at = None

    def screen(self):
        revision = len(self.inputs)
        day = 1 + max(0, (revision - 2) // 2)
        if self.fault == "same day":
            day = 1
        if revision == 0:
            wait, text, expected = "IntButton", "[0] 最初からはじめる", "0"
        elif revision == 1:
            wait, text, expected = "EnterKey", "顔ぶれカード", ""
        elif revision % 2 == 0:
            wait, text, expected = "IntValue", f"{day}日目　喫茶ひだまり\n[108] 店を出る", "108"
        else:
            wait, text, expected = "EnterKey", "全員の体力・気力が回復しました", ""
        kind = "int" if wait.startswith("Int") else "key"
        if revision >= 4:
            if self.fault == "unknown":
                text, expected = "想定外の画面", None
            elif self.fault in {"quit", "error"}:
                kind = self.fault
        return {
            "revision": revision, "loaded": self.clock() >= self.ready_at, "dialog": None,
            "kind": kind, "wait": wait, "text": text, "island": "",
            "diagnostic": "Fatal" if revision >= 4 and self.fault == "fatal" else None,
        }, expected

    patterns = {}  # JavaScript source -> the scenario's Python pattern

    def execute(self, script, args):
        state, expected = self.screen()
        request, = args
        if request["op"] == "observe":
            return {key: value for key, value in state.items() if key not in {"text", "island"}}
        if request["op"] == "tail":
            return state["text"]
        if request["op"] == "match":
            screen = state["text"] + "\n" + state["island"]
            matched = self.patterns[request["expect"]].search(screen) is not None
            found = (list(self.patterns[request["counter"]].finditer(screen))
                     if matched and request["counter"] else [])
            return {"revision": state["revision"], "matched": matched,
                    "counter": found[-1].group(1) if found else None}
        if request["op"] != "submit" or not state["loaded"] or state["kind"] in {"quit", "error"}:
            raise AssertionError(f"Invalid operation on {state}: {request}")
        if (request["revision"], request["wait"], request["value"]) != (
                state["revision"], state["wait"], expected):
            raise AssertionError(f"Wrong input for {state}: {request}")
        if len(self.inputs) == 2:
            self.first_day_at = self.clock()
        self.inputs.append(request["value"])
        return True


class SoakTests(unittest.TestCase):
    def setUp(self):
        self.plan = soak.scenario(soak.HERE / "soak-scenarios" / "hidamari.json")
        _, startup, cycle, counter, _ = self.plan
        HidamariGUI.patterns = {step.js: step.expect for step in startup + cycle}
        HidamariGUI.patterns[soak.js_pattern(counter.pattern)] = counter
        self.clock = Clock()
        self.summary = {
            "cycles": 0, "inputs": 0, "play_seconds": 0, "rss_samples": 0,
            "peak_sampled_rss_bytes": None, "max_observed_response_seconds": 0,
        }

    def run_scenario(self, driver, duration, pace=1, stall=8):
        soak.play(driver, self.plan, duration, pace, stall, lambda *args, **kwargs: None,
                  lambda: None, self.summary, clock=self.clock, sleep=self.clock.sleep)

    def test_30_minutes_of_play_after_copy_loading_and_startup(self):
        self.clock.sleep(2400)  # The game copy and driver launch happened before play().
        gui = HidamariGUI(self.clock, load_seconds=12)
        self.run_scenario(gui, 1800, pace=30, stall=80)
        self.assertGreaterEqual(gui.first_day_at, 2400 + 12)
        self.assertGreaterEqual(self.summary["play_seconds"], 1800)
        self.assertAlmostEqual(self.summary["play_seconds"], self.clock() - gui.first_day_at)
        self.assertEqual(self.summary["first_counter"], 1)
        self.assertGreater(self.summary["last_counter"], 1)
        self.assertEqual(self.summary["cycles"], self.summary["last_counter"] - 1)
        self.assertEqual(self.summary["inputs"], len(gui.inputs))

    def test_elapsed_time_cannot_substitute_for_an_advancing_day(self):
        gui = HidamariGUI(self.clock, fault="same day")
        with self.assertRaisesRegex(RuntimeError, "(?i)counter"):
            self.run_scenario(gui, 1)
        self.assertEqual(self.summary["cycles"], 0)

    def test_unknown_screen_times_out_without_further_input(self):
        gui = HidamariGUI(self.clock, fault="unknown")
        with self.assertRaisesRegex(RuntimeError, "(?i)timed out"):
            self.run_scenario(gui, 1)
        self.assertEqual(gui.inputs, ["0", "", "108", ""])

    def test_quit_and_error_on_checkpoint_screen_fail(self):
        for kind in ("quit", "error"):
            with self.subTest(kind=kind):
                gui = HidamariGUI(self.clock, fault=kind)
                with self.assertRaisesRegex(RuntimeError, kind):
                    self.run_scenario(gui, 1)
                self.assertEqual(gui.inputs, ["0", "", "108", ""])

    def test_fatal_diagnostic_fails_even_when_input_is_still_available(self):
        gui = HidamariGUI(self.clock, fault="fatal")
        with self.assertRaisesRegex(RuntimeError, "Fatal"):
            self.run_scenario(gui, 1)
        self.assertEqual(self.summary["cycles"], 0)

    def test_koumakan_season_change_and_level_up_on_day_confirmation(self):
        _, _, cycle, counter, _ = soak.scenario(soak.HERE / "soak-scenarios" / "koumakan.json")
        self.assertEqual(counter.search("夏季上旬1日[31日目]").group(1), "31")
        self.assertRegex("一日が終わりました\n能力LVUP (テスト)\n[100] - 確認", cycle[-1].expect)
        self.assertNotRegex("一日が終わりました\n[0] 別の選択\n[100] - 確認", cycle[-1].expect)

    def test_heap_probe_runs_on_schedule_between_inputs_and_survives_failures(self):
        gui = HidamariGUI(self.clock)
        events, calls = [], []

        def heap():
            calls.append(self.clock())
            if len(calls) == 2:
                raise RuntimeError("DevTools unavailable")
            return {"heap_used_bytes": 1, "dom_nodes": 2}

        soak.play(gui, self.plan, 600, 3, 30, lambda event, **fields: events.append((event, fields)),
                  lambda: None, self.summary, clock=self.clock, sleep=self.clock.sleep,
                  heap=heap, heap_interval=120)
        names = [event for event, _ in events]
        self.assertEqual(names.count("heap") + names.count("heap_error"), len(calls))
        self.assertEqual(names.count("heap_error"), 1)
        self.assertGreaterEqual(len(calls), 5)
        self.assertTrue(all(b - a >= 120 for a, b in zip(calls, calls[1:])))
        self.assertGreater(self.summary["last_counter"], 1)

    def test_python_only_syntax_is_rejected_for_page_matching(self):
        self.assertEqual(soak.js_pattern(r"確認\s*\Z"), r"確認\s*$")
        self.assertEqual(soak.js_pattern(r"\[(\d+)日目\]"), r"\[(\p{Nd}+)日目\]")
        self.assertEqual(soak.js_pattern(r"\\Z"), r"\\Z")
        for source in (r"\A開始", r"(?P<day>\d+)", r"(?i)start", r"終了$\n次", r"末尾\z"):
            with self.subTest(source=source), self.assertRaises(ValueError):
                soak.js_pattern(source)


@unittest.skipUnless(shutil.which("node"), "node is required to run the page's regular expressions")
class PageMatchTests(unittest.TestCase):
    """The page must reach the same verdicts as the Python patterns on real screen shapes."""

    def test_translated_patterns_match_like_python(self):
        cases = []
        for name in ("hidamari.json", "koumakan.json", "erafl-resume.json"):
            _, startup, cycle, counter, _ = soak.scenario(soak.HERE / "soak-scenarios" / name)
            samples = [
                "続きから", "夏季　第6期　　302期目　『名もなき領地』　[81] 休憩",
                "[0] 最初からはじめる", "顔ぶれカード", "12日目　喫茶ひだまり\n[108] 店を出る",
                "喫茶ひだまり ｜ １２日目 ｜ 相手", "全員の体力・気力が回復しました",
                "夏季上旬1日 [31日目]", "一日が終わりました\n能力LVUP (テスト)\n[100] - 確認",
                "一日が終わりました\n[0] 別の選択\n[100] - 確認", "1日の終了 [888]\n", "1日の終了 [888]\nX",
                "[0] 最初からはじめる [1] ロードしてはじめる",
            ]
            for step in startup + cycle:
                for text in samples:
                    cases.append({"js": step.js, "text": text,
                                  "expected": step.expect.search(text) is not None, "group": None})
            for text in samples:
                found = list(counter.finditer(text))
                cases.append({"js": soak.js_pattern(counter.pattern), "text": text, "expected": bool(found),
                              "group": str(int(found[-1].group(1))) if found else None})
        script = (
            "const cases = JSON.parse(require('fs').readFileSync(0, 'utf8'));"
            "const out = cases.map(c => { const m = [...c.text.matchAll(new RegExp(c.js, 'gu'))];"
            " return [m.length > 0, m.length ? String(parseInt(m[m.length - 1][1]?.normalize('NFKC'), 10)) : null]; });"
            "process.stdout.write(JSON.stringify(out));")
        run = subprocess.run(["node", "-e", script], input=json.dumps(cases), capture_output=True,
                             text=True, encoding="utf-8", check=True)
        for case, (matched, group) in zip(cases, json.loads(run.stdout)):
            with self.subTest(pattern=case["js"], text=case["text"]):
                self.assertEqual(matched, case["expected"])
                if case["group"] is not None:
                    self.assertEqual(group, case["group"])


if __name__ == "__main__":
    unittest.main()
