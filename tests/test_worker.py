"""Exercise real Git ref contention against an isolated, throwaway bare remote."""
import concurrent.futures as futures
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest
from unittest.mock import patch
import sys

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))
import worker


class Worker(unittest.TestCase):
    def test_lease(self):
        cards = worker.read_plan(ROOT / "plan/tasks.txt")
        refs = {"1-text": ("sha", 1, "[blocked]"), "1-color": ("sha", 2, "wip")}
        with patch.object(worker, "git", return_value=""):
            s = worker.state(cards, {".flash/done/1-motion", ".flash/hold/1-bench"}, refs, 20000)
        for k, v in {"1-text":"blocked","1-color":"recover","1-motion":"done",
                     "2-motion":"ready","2-color":"waiting","1-bench":"held"}.items():
            self.assertEqual(s[k], v)

    def test_concurrent_claims(self):
        env = {k:v for k,v in os.environ.items() if not k.startswith("GIT_")}
        env.update(GIT_AUTHOR_NAME="test", GIT_AUTHOR_EMAIL="test@example.org",
                   GIT_COMMITTER_NAME="test", GIT_COMMITTER_EMAIL="test@example.org",
                   PYTHONDONTWRITEBYTECODE="1")
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            def run(folder,*args):
                p = subprocess.run(args, cwd=folder, env=env, capture_output=True, text=True)
                self.assertEqual(p.returncode,0,p.stderr+p.stdout)
                return p.stdout

            run(root,"git","init","--bare","-b","main","remote")
            run(root,"git","clone","remote","base")
            base = root/"base"
            for name in ["scripts/worker.py","scripts/queue_lib.py","plan/tasks.txt"]:
                (base/name).parent.mkdir(exist_ok=True)
                shutil.copy(ROOT/name,base/name)
            run(base,"git","add",".")
            run(base,"git","commit","-m","seed")
            run(base,"git","push","origin","main")
            def call(i,*args):
                # Only the isolated fixture clock ignores the campaign deadline.
                return run(root/str(i),sys.executable,"-c",
                           "import sys;sys.path.insert(0,'scripts');import worker;worker.END=float('inf');worker.main()",*args)
            def claim(i):
                run(root,"git","clone","remote",str(i))
                return json.loads(call(i,"claim","--lane","canvas"))["card"]
            with futures.ThreadPoolExecutor(15) as pool:
                keys = list(pool.map(claim,range(15)))
            self.assertEqual(len(set(keys)),15)
            self.assertTrue(all(k.startswith("1-") for k in keys))
            self.assertIn("IDLE",call("base","claim"))
            call(0,"heartbeat")
            env["GIT_COMMITTER_DATE"]="2020-01-01T00:00:00Z"
            call(0,"finish")
            del env["GIT_COMMITTER_DATE"]
            self.assertEqual(json.loads(call("base","status"))[keys[0]], "review")
            self.assertIn("IDLE",call("base","claim"))
            run(base,"git","fetch","origin")
            run(base,"git","merge","--ff-only","origin/flash/"+keys[0])
            run(base,"git","push","origin","main")
            self.assertEqual(json.loads(call("base","status"))[keys[0]],"done")
            call(1,"block")
            self.assertEqual(json.loads(call("base","status"))[keys[1]],"blocked")
            # Age one worker's last push, recover the exact tip in a different clone,
            # then verify that the old worker can no longer advance the remote.
            prior = root/"2"
            run(prior,"git","commit","--allow-empty","-m","work in progress")
            env["GIT_COMMITTER_DATE"]="2020-01-01T00:00:00Z"
            run(prior,"git","commit","--allow-empty","-m","checkpoint")
            del env["GIT_COMMITTER_DATE"]
            saved = run(prior,"git","rev-parse","HEAD").strip()
            call(2,"push")
            recovered = json.loads(call("base","claim"))
            self.assertEqual(recovered["card"],keys[2])
            self.assertTrue(recovered["recovered"])
            self.assertEqual(run(base,"git","rev-parse","HEAD^").strip(),saved)
            old = subprocess.run([sys.executable,"-c",
                "import sys;sys.path.insert(0,'scripts');import worker;worker.END=float('inf');worker.main()",
                "push"],env=env,cwd=prior,text=True,capture_output=True)
            self.assertNotEqual(old.returncode,0)
            self.assertIn("Claim lost",old.stderr)
