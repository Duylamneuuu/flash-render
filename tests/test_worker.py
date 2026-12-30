"""Exercise real Git ref contention against an isolated, throwaway bare remote."""
import concurrent.futures as futures
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest
import sys

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))
import worker


class Worker(unittest.TestCase):
    def test_lease(self):
        cards = worker.read_plan(ROOT / "plan/tasks.txt")
        refs = {"1-text": ("sha", 1, "[blocked]"), "1-color": ("sha", 2, "wip")}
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
            call(0,"finish")
            self.assertIn("IDLE",call("base","claim"))
            run(base,"git","fetch","origin")
            run(base,"git","merge","--ff-only","origin/flash/"+keys[0])
            run(base,"git","push","origin","main")
            self.assertEqual(json.loads(call("base","status"))[keys[0]],"done")
            call(1,"block")
            self.assertEqual(json.loads(call("base","status"))[keys[1]],"blocked")
