"""Publish a claimed PR. Optional --land only for narrow, green, own-lane changes."""
import argparse
import datetime as dt
import json
from pathlib import Path
import re
import subprocess
import time

from queue_lib import read_plan
from worker import current, git, MAIN, PREFIX

REPO = "Duylamneuuu/flash-render"


def gh(*args):
    return subprocess.check_output(["gh", *args, "--repo", REPO], text=True).strip()


def narrow(key, lane, paths):
    marker = ".flash/done/" + key
    return marker in paths and ("src/" + lane + ".rs" in paths or
        any(p.startswith("tests/" + lane + "_") for p in paths)) and all(
        p in {marker, "src/" + lane + ".rs"} or
        re.fullmatch(rf"tests/{lane}_[a-zA-Z0-9_]+\.rs", p) or
        re.fullmatch(rf"(examples|docs|fixtures)/{lane}/[A-Za-z0-9_./-]+", p)
        for p in paths)


def reviewed(pr, head_time):
    """A successful status alone can still mean Devin reported a bug."""
    if pr["author"]["login"] not in {"app/devin-ai-integration", "devin-ai-integration[bot]"}:
        return False
    url = f"https://app.devin.ai/review/{REPO}/pull/{pr['number']}".lower()
    if not any(c.get("context") == "Devin Review" and c.get("state") == "SUCCESS"
               and (c.get("targetUrl") or "").lower().rstrip("/") == url
               for c in pr["statusCheckRollup"]):
        return False
    comments = json.loads(subprocess.check_output(
        ["gh", "api", f"repos/{REPO}/issues/{pr['number']}/comments?per_page=100"],
        text=True))
    if len(comments) >= 100:
        return False
    summaries = [c for c in comments if (c.get("user") or {}).get("id") == 158243242
                 and "<!-- devin-review-summary -->" in c["body"]]
    if not summaries:
        return False
    last = max(summaries, key=lambda c: c["updated_at"])
    if int(dt.datetime.fromisoformat(last["updated_at"].replace("Z", "+00:00")).timestamp()) < head_time:
        return False
    return last["body"].startswith("## ✅ Devin Review: No Issues Found\n")


def threads_clear(number, head):
    query = """query($number:Int!) {
      repository(owner:"Duylamneuuu", name:"flash-render") {
        pullRequest(number:$number) {
          headRefOid
          reviewThreads(first:100) { pageInfo { hasNextPage } nodes { isResolved } }
        }
      }
    }"""
    raw = subprocess.check_output(["gh", "api", "graphql", "-f", "query=" + query,
                                   "-F", f"number={number}"], text=True)
    pr = json.loads(raw)["data"]["repository"]["pullRequest"]
    threads = pr["reviewThreads"]
    return (pr["headRefOid"] == head and not threads["pageInfo"]["hasNextPage"]
            and all(t["isResolved"] for t in threads["nodes"]))


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--report", required=True, type=Path, help="PR body in a file outside the checkout")
    ap.add_argument("--land", action="store_true", help="only when the campaign owner authorizes it")
    args = ap.parse_args()
    key = current()
    card = read_plan()[key]
    head = git("rev-parse", "HEAD")
    if head != git("rev-parse", PREFIX + key) or git("status", "--porcelain"):
        raise SystemExit("Finish and push first")
    branch = "flash/" + key
    marker = ".flash/done/" + key
    if Path(marker).read_text().strip() != key:
        raise SystemExit("Missing completion marker")
    issues = json.loads(gh("issue", "list", "--state", "open", "--limit", "200", "--json", "number,title,author"))
    title = f"[FLASH {key}] {card.goal}"
    ids = [i["number"] for i in issues if i["title"] == title and
           i["author"]["login"] in ("app/github-actions", "github-actions[bot]", "github-actions")]
    if len(ids) != 1:
        raise SystemExit("Expected exactly one official issue. Use the native PR flow.")
    report = args.report.read_text().strip()
    if not report:
        raise SystemExit("Provide acceptance evidence")
    body = report + f"\n\nCloses #{ids[0]}"
    matches = json.loads(gh("pr","list","--head",branch,"--base","main","--json","number,isCrossRepository"))
    own = [p["number"] for p in matches if not p["isCrossRepository"]]
    if not own:
        print(gh("pr","create","--head",branch,"--base","main","--title",title,"--body",body))
    else:
        print("Reusing PR", own[0])
    paths = git("diff","--name-only",MAIN+"...HEAD").splitlines()
    if not args.land or not narrow(key,card.lane,paths):
        print("REVIEW: leave this PR open for an integrator")
        return
    head_time = int(git("show", "-s", "--format=%ct", head))
    for _ in range(45):
        p = json.loads(gh("pr","view",branch,"--json",
            "number,author,baseRefName,headRefOid,isCrossRepository,isDraft,reviewDecision,state,mergeStateStatus,statusCheckRollup"))
        if p["state"] == "MERGED":
            return
        if (p["state"] != "OPEN" or p["headRefOid"] != head or p["baseRefName"] != "main"
            or p["isCrossRepository"] or p["isDraft"] or p["reviewDecision"] in ("CHANGES_REQUESTED","REVIEW_REQUIRED")):
            raise SystemExit("PR requires review or head changed")
        checks = p["statusCheckRollup"]
        passed = any(c.get("workflowName")=="FLASH CI" and c.get("name")=="verify"
                     and c.get("conclusion")=="SUCCESS" for c in checks)
        if any(c.get("conclusion") in ("FAILURE","CANCELLED","TIMED_OUT") for c in checks):
            raise SystemExit("CI failed. Inspect and repair this PR.")
        if passed and p["mergeStateStatus"] == "CLEAN" and reviewed(p, head_time):
            if not threads_clear(p["number"], head):
                raise SystemExit("Review threads pending or head changed. Leave open.")
            if current() != key or git("rev-parse", PREFIX+key) != head:
                raise SystemExit("Lost lease")
            if git("merge-base",MAIN,head) != git("rev-parse",MAIN):
                raise SystemExit("Base advanced. Merge origin/main, rerun checks, push and retry.")
            print(gh("pr","merge",str(p["number"]),"--squash","--match-head-commit",head))
            return
        time.sleep(15)
    raise SystemExit("No clean verified result in time. Keep PR open.")


if __name__ == "__main__":
    main()
