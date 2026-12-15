import io
import json
import tempfile
import unittest
from pathlib import Path
from subprocess import CompletedProcess
from unittest.mock import patch

import variant_smoke as smoke


class VariantSmokeTest(unittest.TestCase):
    def test_resume_copies_only_requested_slot_and_shared_data(self):
        with tempfile.TemporaryDirectory() as tmp:
            source = Path(tmp) / "source"
            dest = Path(tmp) / "resume" / "sav"
            (source / "sav").mkdir(parents=True)
            for name in ("save00.sav", "save05.sav", "global.sav", "notes.txt"):
                (source / "sav" / name).write_bytes(b"original")
            smoke.copy_slot(source, dest, 0)
            self.assertEqual({p.name for p in dest.iterdir()}, {"save00.sav", "global.sav"})
            (dest / "save00.sav").write_bytes(b"changed")
            self.assertEqual((source / "sav/save00.sav").read_bytes(), b"original")
            with self.assertRaisesRegex(ValueError, "Missing save99"):
                smoke.copy_slot(source, Path(tmp) / "other", 99)

    @patch("variant_smoke.subprocess.run")
    def test_regression_only_checks_each_count_after_play(self, run):
        screen = {"outcome": "WaitInput", "pending_input": {"id": 1}, "error": None,
                  "steps": 100, "lines": ["あなたの体型は"]}
        for errors, warnings in [(9, 9), (10, 8), (8, 10)]:
            check = {"game_title": "eraMegaten", "error_count": errors, "warning_count": warnings}
            run.side_effect = [CompletedProcess([], 1, json.dumps(check)),
                               CompletedProcess([], 0, json.dumps(screen))]
            if (errors, warnings) == (9, 9):
                self.assertEqual(smoke.probe("cli", Path("work")), "eraMegaten")
            else:
                with self.assertRaisesRegex(RuntimeError, "diagnostics increased"):
                    smoke.probe("cli", Path("work"))

    def test_nested_data_is_copied_without_installation_or_saves(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp) / "variants"
            game = root / "package" / "Data"
            for name in ("CSV", "erb", "resources", "sav", "plugins"):
                (game / name).mkdir(parents=True)
            for name in ("setting.json", "Emuera.exe", "sav/save01.sav", "erb/start.erb"):
                (game / name).write_bytes(b"original")
            self.assertEqual(list(smoke.discover(root)), [game])
            dest = Path(tmp) / "out" / "game"
            smoke.stage(game, dest)
            self.assertEqual({p.name for p in dest.iterdir()}, {"CSV", "erb", "resources", "setting.json"})
            (dest / "erb/start.erb").write_bytes(b"modified")
            self.assertEqual((game / "erb/start.erb").read_bytes(), b"original")

    @patch("variant_smoke.subprocess.run")
    def test_waiting_at_title_is_not_a_pass(self, run):
        check = {"game_title": "eratohoK", "error_count": 1, "warning_count": 0}
        title = {"outcome": "WaitInput", "pending_input": {"id": 1}, "error": None, "lines": ["最初から"]}
        run.side_effect = [CompletedProcess([], status, json.dumps(data))
                           for status, data in [(1, check), (0, title)]]
        with self.assertRaisesRegex(RuntimeError, "missing"):
            smoke.probe("cli", Path("work"))

    @patch("variant_smoke.subprocess.run")
    def test_probe_tolerates_cp1252_stdout(self, run):
        check = {"game_title": "eraMegaten", "error_count": 9, "warning_count": 9}
        screen = {"outcome": "WaitInput", "pending_input": {"id": 1}, "error": None,
                  "steps": 100, "lines": ["あなたの体型は"]}
        run.side_effect = [CompletedProcess([], 1, json.dumps(check)),
                           CompletedProcess([], 0, json.dumps(screen))]
        buf = io.BytesIO()
        cp1252_out = io.TextIOWrapper(buf, encoding="cp1252")
        with patch.object(smoke.sys, "stdout", cp1252_out):
            self.assertEqual(smoke.probe("cli", Path("work")), "eraMegaten")
        cp1252_out.flush()
        output = buf.getvalue().decode("cp1252")
        self.assertIn("[regression only] eraMegaten", output)
        self.assertIn("(100 steps)", output)
