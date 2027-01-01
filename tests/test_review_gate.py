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
        self.summary = dict(user=dict(id=158243242), updated_at="2027-01-01T00:00:00Z",
                            body="## ✅ Devin Review: No Issues Found\n<!-- devin-review-summary -->")
        self.pr = dict(number=98, author=dict(login="app/devin-ai-integration"),
                       comments=[self.summary], statusCheckRollup=[self.check])

    def check_review(self, pr, head_time=0):
        with patch("ship.subprocess.check_output", return_value=json.dumps(pr["comments"])):
            return ship.reviewed(pr, head_time)

    def test_reject_stale_summary(self):
        self.assertFalse(self.check_review(self.pr, 1800000000))

    def test_no_findings(self):
        self.assertTrue(self.check_review(self.pr))

    def test_success_with_finding_or_missing_summary(self):
        self.pr["comments"].append(dict(self.summary, updated_at="2027-01-02T00:00:00Z",
            body="Found 1 potential issue.\n<!-- devin-review-summary -->"))
        self.assertFalse(self.check_review(self.pr))
        self.pr["comments"] = []
        self.assertFalse(self.check_review(self.pr))

    def test_untrusted_author_or_pending_check(self):
        self.assertFalse(self.check_review(dict(self.pr, author=dict(login="outside"))))
        self.check["state"] = "PENDING"
        self.assertFalse(self.check_review(self.pr))
        self.check["state"] = "SUCCESS"
        self.summary["user"]["id"] = 42
        self.assertFalse(self.check_review(self.pr))

    @patch("ship.subprocess.check_output")
    def test_threads_and_head(self, command):
        for sha, more, resolved, expected in [
                ("a", False, True, True), ("a", False, False, False),
                ("b", False, True, False), ("a", True, True, False)]:
            threads = dict(pageInfo=dict(hasNextPage=more), nodes=[dict(isResolved=resolved)])
            pr = dict(headRefOid=sha, reviewThreads=threads)
            command.return_value = json.dumps(dict(data=dict(repository=dict(pullRequest=pr))))
            self.assertEqual(ship.threads_clear(98, "a"), expected)
