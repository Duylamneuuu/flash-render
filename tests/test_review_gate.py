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
        self.check = dict(context="Devin Review", state="success", creator=dict(id=158243242),
                          target_url="https://app.devin.ai/review/duylamneuuu/flash-render/pull/98")
        self.summary = dict(user=dict(id=158243242), state="COMMENTED", commit_id="head",
                            body="## \u2705 Devin Review: No Issues Found\n<!-- devin-review-summary -->")
        self.pr = dict(number=98, author=dict(login="app/devin-ai-integration"), headRefOid="head", baseRefOid="base")

    def check_review(self, reviews, pr=None):
        with patch("ship.api", side_effect=[[self.check], reviews]) as api:
            result = ship.reviewed(pr or self.pr, "head")
            if api.called:
                self.assertEqual([c.args[0] for c in api.call_args_list],
                                 ["commits/head/statuses?per_page=100", "pulls/98/reviews?per_page=100"])
            return result

    def test_reject_stale_summary(self):
        self.assertFalse(self.check_review([dict(self.summary, commit_id="old")]))
        self.assertFalse(self.check_review([self.summary], dict(self.pr, headRefOid="new")))

    def test_no_findings(self):
        self.assertTrue(self.check_review([self.summary]))

    def test_success_with_finding_or_missing_summary(self):
        self.assertFalse(self.check_review([self.summary, dict(self.summary, body="Found a bug")]))
        self.assertFalse(self.check_review([self.summary, dict(self.summary, state="CHANGES_REQUESTED")]))
        self.assertFalse(self.check_review([dict(self.summary, body="")]))
        self.assertFalse(self.check_review([]))
        self.assertFalse(self.check_review([self.summary] * 100))

    def test_untrusted_author_or_pending_check(self):
        self.assertFalse(self.check_review([self.summary], dict(self.pr, author=dict(login="other"))))
        self.check["state"] = "pending"
        self.assertFalse(self.check_review([self.summary]))
        self.check["state"] = "success"
        self.assertFalse(self.check_review([dict(self.summary, user=dict(id=42))]))

    def test_poll_bound(self):
        self.assertLessEqual(len(ship.CHECK_DELAYS), 4)
        self.assertLessEqual(sum(ship.CHECK_DELAYS), 180)

    def test_shared_fixture_requires_integration(self):
        paths = [".flash/done/3-scene", "src/scene.rs", "tests/scene_nodes.rs"]
        self.assertFalse(ship.narrow("3-scene", "scene", paths + ["tests/bench_fixtures.rs"]))
        self.assertTrue(ship.narrow("3-scene", "scene", paths))

    def test_signed_veto_also_applies_to_ship(self):
        for verdict in ("HOLD", "BLOCK"):
            with patch("ship.decision", return_value=verdict):
                self.assertFalse(self.check_review([self.summary]))
        with patch("ship.decision", return_value="PASS"):
            self.assertFalse(self.check_review([]))

    @patch("ship.subprocess.check_output")
    def test_threads_and_head(self, command):
        for sha, more, resolved, expected in [
                ("a", False, True, True), ("a", False, False, False),
                ("b", False, True, False), ("a", True, True, False)]:
            threads = dict(pageInfo=dict(hasNextPage=more), nodes=[dict(isResolved=resolved)])
            pr = dict(headRefOid=sha, reviewThreads=threads)
            command.return_value = json.dumps(dict(data=dict(repository=dict(pullRequest=pr))))
            self.assertEqual(ship.threads_clear(98, "a"), expected)
