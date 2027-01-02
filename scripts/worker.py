"""Devin workers share only Git. A normal non-force push is the claim lock."""
import argparse
import datetime as dt
import json
from pathlib import Path
import random
import subprocess
import time
import uuid

from queue_lib import read_plan

MAIN = "refs/remotes/origin/main"
PREFIX = "refs/remotes/origin/flash/"
TTL = 3 * 3600
END = dt.datetime.fromisoformat("2027-01-29T23:59:59+07:00").timestamp()


def git(*args, check=True):
    p = subprocess.run(["git", *args], capture_output=True, text=True)
    if check and p.returncode:
        raise SystemExit(p.stderr.strip() or "git failed: " + args[0])
    return p.stdout.strip()


def sync():
    git("fetch", "-q", "--prune", "origin",
        "+refs/heads/main:" + MAIN, "+refs/heads/flash/*:" + PREFIX + "*")
    paths = set(git("ls-tree", "-r", "--name-only", MAIN, "--", ".flash").splitlines())
    if ".flash/PAUSE" in paths or time.time() >= END:
        raise SystemExit("Dispatch paused or 30-day window ended.")
    refs = {}
    for line in git("for-each-ref", "--format=%(refname) %(objectname) %(committerdate:unix) %(subject)", PREFIX).splitlines():
        ref, sha, epoch, subject = line.split(" ", 3)
        refs[ref[len(PREFIX):]] = (sha, int(epoch), subject)
    return paths, refs


def state(cards, paths, refs, now):
    done = {k for k in cards if ".flash/done/" + k in paths}
    result = {}
    for k, card in cards.items():
        if k in done:
            value = "done"
        elif ".flash/hold/" + k in paths:
            value = "held"
        elif not done.issuperset(card.deps):
            value = "waiting"
        elif k not in refs:
            value = "ready"
        elif refs[k][2].startswith("[blocked]"):
            value = "blocked"
        elif now - refs[k][1] >= TTL:
            # A finished branch can wait for review longer than its claim TTL.
            # Inspect the fetched tree, never PR code or a personal API token.
            marker = ".flash/done/" + k
            files = git("ls-tree", "--name-only", refs[k][0], "--", marker)
            value = "review" if marker in files.splitlines() else "recover"
        else:
            value = "busy"
        result[k] = value
    return result


def claim(cards, lane):
    if git("status", "--porcelain"):
        raise SystemExit("Commit or preserve local work first.")
    if lane and lane not in {t.lane for t in cards.values()}:
        raise SystemExit("Unknown preferred lane")
    paths, refs = sync()
    statuses = state(cards, paths, refs, time.time())
    choices = [k for k in cards if statuses[k] in ("ready", "recover")]
    random.shuffle(choices)
    choices.sort(key=lambda k: (int(k[0]), cards[k].lane != lane))
    for key in choices:
        branch = "flash/" + key
        old = refs[key][0] if key in refs else git("rev-parse", MAIN)
        token = uuid.uuid4().hex
        tip = git("commit-tree", old + "^{tree}", "-p", old, "-m", f"[claim] {key} {token}")
        # Siblings cannot both fast-forward the same branch.
        p = subprocess.run(["git", "push", "--quiet", "origin", tip + ":refs/heads/" + branch],
                           capture_output=True, text=True)
        if p.returncode:
            actual = git("ls-remote", "--heads", "origin", "refs/heads/" + branch).split()
            if actual and actual[0] != old and actual[0] != tip:
                continue
            if not actual or actual[0] != tip:
                raise SystemExit(p.stderr)
        git("switch", "--detach", tip)
        Path(git("rev-parse", "--git-path", "flash-worker")).write_text(key+" "+tip)
        print(json.dumps(dict(card=key, branch=branch, recovered=key in refs,
                              goal=cards[key].goal, acceptance=cards[key].test,
                              path=cards[key].path, marker=".flash/done/"+key), indent=2))
        return
    print("IDLE: no available card. Check back on the next scheduled run.")


def current():
    track = Path(git("rev-parse", "--git-path", "flash-worker"))
    if not track.exists():
        raise SystemExit("No local claim")
    key, tip = track.read_text().split()
    paths, refs = sync()
    if key not in refs or ".flash/done/"+key in paths or ".flash/hold/"+key in paths:
        raise SystemExit("Claim missing, completed or held")
    remote = refs[key][0]
    for ancestor in (tip, remote):
        if git("merge-base", ancestor, "HEAD") != ancestor:
            raise SystemExit("Claim lost. Preserve work locally. Do not force push.")
    if git("rev-list", "--grep=^\\[claim\\]", "-1", tip+"..HEAD", "--first-parent"):
        raise SystemExit("Another worker owns this claim")
    return key


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("action", choices=["status", "claim", "push", "heartbeat", "block", "finish"])
    ap.add_argument("--lane")
    args = ap.parse_args()
    cards = read_plan()
    if args.action == "status":
        paths, refs = sync()
        print(json.dumps(state(cards, paths, refs, time.time()), indent=2))
    elif args.action == "claim":
        claim(cards, args.lane)
    else:
        key = current()
        if args.action in ("heartbeat", "block"):
            tag = "blocked" if args.action == "block" else "heartbeat"
            git("commit", "--allow-empty", "--only", "-m", f"[{tag}] {key}")
        if args.action == "finish":
            if git("status", "--porcelain"):
                raise SystemExit("Commit your work first")
            marker = Path(".flash/done", key)
            marker.parent.mkdir(parents=True, exist_ok=True)
            if not marker.exists():
                marker.write_text(key+"\n")
                git("add", str(marker))
                git("commit", "-m", "Record completion of "+key)
        git("push", "origin", "HEAD:refs/heads/flash/"+key)
        print("Pushed flash/"+key)


if __name__ == "__main__":
    main()
