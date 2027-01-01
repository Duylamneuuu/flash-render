"""Exercise the review gate without contacting GitHub."""
import json
import sys
import unittest
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
import ship


class ReviewGate(unittest.TestCase):
    def setUp(self):
        self.check = dict(context="Devin Review", state="SUCCESS",
                          targetUrl="https://app.devin.ai/review/duylamneuuu/flash-render/pull/98")
        self.summary = dict(author=dict(login="app/devin-ai-integration"), createdAt="2027-01-01",
                            body="## ✅ Devin Review: No Issues Found\n<!-- devin-review-summary -->")
        self.pr = dict(number=98, author=dict(login="app/devin-ai-integration"),
                       comments=[self.summary], statusCheckRollup=[self.check])

    def test_no_findings(self):
        self.assertTrue(ship.reviewed(self.pr))

    def test_success_with_finding_or_missing_summary(self):
        self.pr["comments"].append(dict(self.summary, createdAt="2027-01-02",
            body="Found 1 potential issue.\n<!-- devin-review-summary -->"))
        self.assertFalse(ship.reviewed(self.pr))
        self.pr["comments"] = []
        self.assertFalse(ship.reviewed(self.pr))

    def test_untrusted_author_or_pending_check(self):
        self.assertFalse(ship.reviewed(dict(self.pr, author=dict(login="outside"))))
        self.check["state"] = "PENDING"
        self.assertFalse(ship.reviewed(self.pr))
        self.check["state"] = "SUCCESS"
        self.summary["author"]["login"] = "outside"
        self.assertFalse(ship.reviewed(self.pr))

    @patch("ship.subprocess.check_output")
    def test_threads_and_head(self, command):
        for sha, more, resolved, expected in [
                ("a", False, True, True), ("a", False, False, False),
                ("b", False, True, False), ("a", True, True, False)]:
            threads = dict(pageInfo=dict(hasNextPage=more), nodes=[dict(isResolved=resolved)])
            pr = dict(headRefOid=sha, reviewThreads=threads)
            command.return_value = json.dumps(dict(data=dict(repository=dict(pullRequest=pr))))
            self.assertEqual(ship.threads_clear(98, "a"), expected)
