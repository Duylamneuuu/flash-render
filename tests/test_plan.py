from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
from queue_lib import read_plan


class Plan(unittest.TestCase):
    def test_dispatch(self):
        cards = read_plan()
        self.assertEqual(len(cards), 90)
        self.assertEqual(len([c for c in cards.values() if not c.deps]), 15)
        self.assertTrue(all(Path(c.path).is_file() for c in cards.values()))
        reachable = set()
        stack = ["6-bench"]
        while stack:
            card = stack.pop()
            if card not in reachable:
                reachable.add(card)
                stack.extend(cards[card].deps)
        self.assertEqual(reachable, set(cards))

    def test_scope(self):
        from ship import narrow
        paths = [".flash/done/1-text", "src/text.rs", "tests/text_lines.rs"]
        self.assertTrue(narrow("1-text", "text", paths))
        for other in ("src/cli.rs","Cargo.toml",".github/workflows/ci.yml","scripts/worker.py",".flash/done/1-cli"):
            self.assertFalse(narrow("1-text", "text", paths+[other]))
