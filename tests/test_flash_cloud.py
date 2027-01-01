import sys
import unittest
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
import flash_cloud as f


class Cloud(unittest.TestCase):
    def setUp(self):
        self.status = dict(context="Devin Review", state="success", creator=dict(id=f.REVIEWER),
                           target_url="https://app.devin.ai/review/duylamneuuu/flash-render/pull/111")
        self.review = dict(state="COMMENTED", user=dict(id=f.REVIEWER), commit_id="tip",
                           body="## ✅ Devin Review: No Issues Found\n<!-- devin-review-summary -->")

    def test_review(self):
        def ok(*rows):
            return f.clean_review(rows, [self.status], "tip", 111)
        self.assertTrue(ok(self.review))
        self.assertFalse(ok())
        for bad in [dict(commit_id="old"), dict(user=dict(id=1)), dict(state="DISMISSED"),
                    dict(body="Devin Review found issues")]:
            self.assertFalse(ok(dict(self.review, **bad)))
        self.assertFalse(ok(self.review, dict(self.review, body="bug")))
        self.status["creator"] = dict(id=42)
        with self.assertRaises(SystemExit):
            ok(self.review)

    def test_ownership(self):
        pr = dict(user=dict(id=f.APP), state="open", draft=False, base=dict(ref="main"),
                  head=dict(ref="flash/2-color", repo=dict(id=1518313507), sha="h"))
        self.assertTrue(f.matches(pr, "flash/2-color", "h"))
        self.assertFalse(f.matches(pr, "flash/2-color", "new"))
        for bad in [dict(user=dict(id=f.REVIEWER)), dict(draft=True), dict(state="closed")]:
            self.assertFalse(f.matches(dict(pr, **bad), "flash/2-color", "h"))

    @patch("flash_cloud.time.time", return_value=1)
    @patch("flash_cloud.Path.exists", return_value=False)
    @patch("flash_cloud.api")
    def test_shared_files_blocked(self, api, *_):
        api.return_value = dict(status="ahead", merge_base_commit=dict(sha="base"),
            files=[dict(filename=p, status="added") for p in
                   ["src/canvas.rs", ".flash/done/1-canvas", ".github/workflows/ci.yml"]])
        with self.assertRaisesRegex(SystemExit, "Outside authorized"):
            f.scope("1-canvas", "base", "tip")

    def test_signal(self):
        run = dict(event="push", actor=dict(id=241148414), head_repository=dict(id=1518313507),
                   path=".github/workflows/flash-submit.yml", conclusion="success")
        self.assertTrue(f.submitted(run))
        for bad in [dict(actor=dict(id=42)), dict(head_repository=dict(id=1)),
                    dict(event="pull_request"), dict(conclusion="skipped"), dict(path="wrong")]:
            self.assertFalse(f.submitted(dict(run, **bad)))

    def test_owner_attestation(self):
        owner = dict(state="APPROVED", user=dict(id=241148414), commit_id="tip",
                     body="FLASH independent review: tip\nEvidence")
        self.assertTrue(f.owner_review([owner], [], "tip"))
        for bad in [dict(state="COMMENTED"), dict(commit_id="old"), dict(user=dict(id=3)),
                    dict(body="LGTM"), dict(state="DISMISSED")]:
            self.assertFalse(f.owner_review([dict(owner, **bad)], [], "tip"))
        self.assertFalse(f.owner_review([owner], [self.status], "tip"))
        self.assertFalse(f.owner_review([owner, self.review], [], "tip"))
        self.assertFalse(f.owner_review([owner, dict(owner, state="CHANGES_REQUESTED")], [], "tip"))
