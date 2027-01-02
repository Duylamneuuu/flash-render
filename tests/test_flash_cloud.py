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

    def test_review_signal(self):
        run = dict(event="pull_request_review", head_repository=dict(id=1518313507),
                   path=".github/workflows/flash-review.yml", conclusion="success")
        self.assertTrue(f.review_wakeup(run))
        self.assertFalse(f.submitted(run))
        for bad in [dict(event="pull_request"), dict(head_repository=dict(id=3)),
                    dict(path="other.yml"), dict(conclusion="failure")]:
            self.assertFalse(f.review_wakeup(dict(run, **bad)))

    @patch("flash_cloud.read_plan", return_value={"1-color": None})
    @patch.dict(f.os.environ, GITHUB_SHA="base", GITHUB_EVENT_PATH="event.json")
    @patch("flash_cloud.time.time", return_value=1)
    @patch("flash_cloud.time.sleep")
    @patch("flash_cloud.threads", return_value=True)
    @patch("flash_cloud.scope", return_value="card")
    @patch("flash_cloud.Path.read_text")
    @patch("flash_cloud.api")
    def test_review_wakeup_rechecks_live_state(self, api, read, scope, threads, *_):
        tip = "a" * 40
        branch = "flash/1-color"
        repo = dict(id=1518313507)
        run = dict(event="pull_request_review", head_repository=repo, head_sha=tip,
                   head_branch=branch, path=".github/workflows/flash-review.yml",
                   conclusion="success", pull_requests=[dict(number=111)])
        read.return_value = f.json.dumps(dict(workflow_run=run))
        pr = dict(number=111, user=dict(id=f.APP), state="open", draft=False,
                  base=dict(ref="main", sha="base"), mergeable_state="clean",
                  head=dict(ref=branch, repo=repo, sha=tip), created_at="01")
        pr["body"] = "App submission\n\nCloses #42"
        ci = dict(run, event="pull_request", created_at="02", id=9)
        reviews, merges = [], []

        def respond(path, method="GET", **kw):
            if path.startswith("pulls?"):
                return [pr]
            if path == "issues/42":
                return dict(user=dict(id=41898282), title="card")
            if path.startswith("actions/workflows/"):
                return dict(workflow_runs=[ci])
            if path == "actions/runs/9/jobs":
                return dict(jobs=[dict(name="verify", conclusion="success", head_sha=tip)])
            if "statuses?" in path:
                return []
            if "reviews?" in path:
                return reviews
            if path == "pulls/111":
                return pr
            if path == "branches/main":
                return dict(commit=dict(sha="base"))
            self.assertEqual((path, method), ("pulls/111/merge", "PUT"))
            self.assertEqual(kw["commit_message"], "Closes #42")
            merges.append(kw["sha"])
            return dict(merged=True, sha="merged")
        api.side_effect = respond
        f.main()
        reviews.append(dict(state="APPROVED", user=dict(id=241148414), commit_id=tip,
                            body=f"FLASH independent review: {tip}\nEvidence"))
        ci["conclusion"] = "failure"
        f.main()
        ci["conclusion"] = "success"
        pr["head"]["sha"] = "old"
        f.main()
        pr["head"]["sha"] = tip
        threads.return_value = False
        f.main()
        self.assertEqual(merges, [])
        threads.return_value = True
        f.main()
        self.assertEqual(merges, [tip])
