import hashlib
import tempfile
import unittest
from pathlib import Path

from variant_fixes import corrected, patch_copy


class VariantFixesTest(unittest.TestCase):
    def test_preserves_bom_line_endings_and_original_line_numbers(self):
        data = "先頭\r\n\tBREAK\r\n末尾\r\n".encode("utf-8-sig")
        edits = {2: ("BREAK", ""), 3: ("末尾", "末尾\nENDIF")}
        result = corrected(data, hashlib.sha256(data).hexdigest(), edits)
        self.assertEqual(result, "先頭\r\n末尾\r\nENDIF\r\n".encode("utf-8-sig"))

    def test_version_mismatch_leaves_entire_game_unchanged(self):
        with tempfile.TemporaryDirectory() as tmp:
            game = Path(tmp)
            (game / "ERB").mkdir()
            before = b"original"
            patch = (hashlib.sha256(before).hexdigest(), {1: ("original", "fixed")})
            first = game / "ERB/first.erb"
            first.write_bytes(before)
            (game / "ERB/second.erb").write_bytes(b"other version")
            with self.assertRaisesRegex(ValueError, "unexpected source version"):
                patch_copy(game, {"first.erb": patch, "second.erb": patch})
            self.assertEqual(first.read_bytes(), before)
