"""End-to-end Ed25519 receipt checks. All test keys are temporary."""
import base64
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
import flash_receipt as r


class Receipts(unittest.TestCase):
    base, head = "a" * 40, "b" * 40
    now = 1800000000

    @classmethod
    def setUpClass(cls):
        tmp = tempfile.TemporaryDirectory()
        cls.addClassCleanup(tmp.cleanup)
        cls.path = Path(tmp.name)
        subprocess.run(["openssl", "genpkey", "-algorithm", "ED25519", "-out", "test-key"],
                       cwd=cls.path, check=True, capture_output=True)
        public = subprocess.check_output(["openssl", "pkey", "-in", "test-key",
                                         "-pubout", "-outform", "DER"], cwd=cls.path)
        cls.public = base64.b64encode(public).decode()

    def setUp(self):
        key = patch.object(r, "KEY", self.public)
        key.start()
        self.addCleanup(key.stop)

    def comment(self, verdict="PASS", stamp=now):
        msg = f"FLASH-V1 {r.REPO_ID} 145 {self.base} {self.head} {verdict} {stamp} Tested exact clipping"
        (self.path / "msg").write_bytes(msg.encode())
        signature = subprocess.check_output(
            ["openssl", "pkeyutl", "-sign", "-rawin", "-inkey", "test-key", "-in", "msg"],
            cwd=self.path)
        return dict(body=msg + "\n" + base64.b64encode(signature).decode(),
                    user=dict(id=r.RELAY), commit_id=self.head, state="COMMENTED")

    def decide(self, *rows):
        return r.decision(rows, 145, self.base, self.head, self.now)

    def test_verified(self):
        row = self.comment()
        self.assertEqual("PASS", self.decide(row))
        self.assertEqual("PASS", self.decide(dict(row, body=row["body"].replace("\n", "\r\n"))))
        self.assertIsNone(self.decide(self.comment("PROBE")))
        self.assertIsNone(self.decide(dict(row, user=dict(id=42))))
        self.assertIsNone(self.decide(dict(row, commit_id=self.base)))
        self.assertEqual("HOLD", self.decide(dict(row, state="DISMISSED")))
        self.assertEqual("HOLD", self.decide(*([row] * 100)))

    def test_wrong_key_signature_and_context(self):
        row = self.comment()
        with patch.object(r, "KEY", "MCowBQYDK2VwAyEArMaHM6CRCajqOttxQF5pzVtblJ4j3t2EGLn2QwCWAHQ="):
            self.assertNotEqual("PASS", self.decide(row))
        for src, dst in [("145", "146"), (str(r.REPO_ID), "10"), (self.base, self.head),
                         (self.head, self.base), ("clipping", "rendering"),
                         ("1800000000", "1799999999")]:
            self.assertNotEqual("PASS", self.decide(dict(row, body=row["body"].replace(src, dst))))
        for suffix in ["", "!", "\n", "invalid", "a" * 900]:
            self.assertNotEqual("PASS", self.decide(dict(row, body=row["body"][:-3] + suffix)))
        self.assertNotEqual("PASS", r.decision([row], 146, self.base, self.head, self.now))
        self.assertNotEqual("PASS", r.decision([row], 145, self.head, self.base, self.now))

    def test_expiry_and_veto(self):
        self.assertNotEqual("PASS", self.decide(self.comment(stamp=self.now - r.LIFETIME - 1)))
        self.assertNotEqual("PASS", self.decide(self.comment(stamp=self.now + 120)))
        block, good = self.comment("BLOCK"), self.comment()
        self.assertEqual("BLOCK", self.decide(good, block))
        self.assertEqual("BLOCK", self.decide(block, good))
        self.assertNotEqual("PASS", self.decide(dict(block, body=block["body"].replace("BLOCK", "PASS"))))

    def test_signed_fallback_only_without_native_review(self):
        import flash_cloud
        owner = dict(user=dict(id=r.RELAY), state="APPROVED", commit_id=self.head,
                     body=f"FLASH independent review: {self.head}\nReviewed")
        def ready(*rows):
            with patch("flash_cloud.time.time", return_value=self.now):
                return flash_cloud.review_ready(rows, [], self.head, self.base, 145)
        good = self.comment()
        self.assertTrue(ready(good))
        self.assertFalse(ready())
        self.assertFalse(ready(self.comment("PROBE")))
        self.assertFalse(ready(self.comment(stamp=self.now - r.LIFETIME - 1)))
        self.assertFalse(ready(good, self.comment("BLOCK")))
        self.assertFalse(ready(dict(good, user=dict(id=42))))
        self.assertFalse(ready(dict(good, body=good["body"][:-1])))
        self.assertFalse(ready(good, dict(good, state="DISMISSED")))
        self.assertFalse(ready(good, dict(good, body="hold")))
        self.assertFalse(ready(good, dict(good, user=dict(id=flash_cloud.REVIEWER), body="")))
        with patch("flash_cloud.time.time", return_value=self.now):
            for status in ([], [dict(context="Devin Review", state="pending")]):
                base = self.head if not status else self.base
                self.assertFalse(flash_cloud.review_ready([good], status, self.head, base, 145))
        self.assertTrue(ready(owner))
        self.assertFalse(ready(self.comment("BLOCK"), owner))
        self.assertFalse(ready(owner, self.comment("BLOCK")))
        self.assertFalse(ready(dict(owner, state="CHANGES_REQUESTED"), owner))

    def test_relay_and_inbox(self):
        import relay_review as relay
        import review_inbox
        repo = dict(id=r.REPO_ID)
        p = dict(state="open", draft=False, user=dict(id=376420759),
                 base=dict(ref="main", repo=repo, sha=self.base),
                 head=dict(ref="flash/1-color", repo=repo, sha=self.head))
        reviews, posts, files = [], [], []
        run = dict(head_sha=self.head, head_branch=p["head"]["ref"], head_repository=repo,
                   pull_requests=[dict(number=145)], conclusion="success")

        def api(path, method="GET", **kwargs):
            if method == "POST":
                self.assertEqual(path, "pulls/145/reviews")
                self.assertEqual(kwargs["event"], "COMMENT")
                self.assertEqual(kwargs["commit_id"], self.head)
                posts.append(kwargs["body"])
                review = dict(user=dict(id=r.RELAY), commit_id=self.head, state="COMMENTED",
                              body=kwargs["body"], html_url="test")
                reviews.append(review)
                return review
            if path == "pulls/145":
                return p
            if path == "branches/main":
                return dict(commit=dict(sha=self.base))
            if path == f"git/trees/{self.base}?recursive=1":
                return dict(truncated=False, tree=[dict(path=f) for f in files])
            if path == f"compare/{self.base}...{self.head}":
                return dict(status="ahead", merge_base_commit=dict(sha=self.base))
            if path == "pulls/145/reviews?per_page=100":
                return reviews
            if path.startswith("actions/workflows/474564731/runs?"):
                return dict(workflow_runs=[run])
            self.fail(path)

        with patch.object(relay, "api", api), patch.object(review_inbox, "api", api), \
                patch.object(relay.time, "time", return_value=self.now), \
                patch.object(relay, "END", self.now + 1):
            report = self.comment()["body"]
            relay.relay(report)
            self.assertFalse(posts)
            files.append(".flash/PAUSE")
            with self.assertRaisesRegex(SystemExit, "Paused"):
                relay.relay(report, True)
            files.clear()
            run["conclusion"] = "failure"
            with self.assertRaisesRegex(SystemExit, "CI"):
                relay.relay(report, True)
            run["conclusion"] = "success"
            p["draft"] = True
            with self.assertRaisesRegex(SystemExit, "eligible"):
                relay.relay(report, True)
            p["draft"] = False
            self.assertFalse(posts)
            relay.relay(report, True)
            relay.relay(report, True)
            self.assertEqual(posts, [report])
            block = self.comment("BLOCK")["body"]
            relay.relay(block, True)
            self.assertEqual(posts, [report, block])
            self.assertEqual(review_inbox.inbox(145)["finding"], "Tested exact clipping")
            with self.assertRaisesRegex(SystemExit, "blocked"):
                relay.relay(report, True)
