"""Publish a claimed PR. Optional --land only for narrow, green, own-lane changes."""
import argparse
import json
from pathlib import Path
import re
import subprocess
import time

from flash_cloud import api, clean_review
from flash_receipt import decision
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


# Bound the number of gh calls even if a reviewer never responds. A completed
# review without an exact-head clean report goes to integration, not a retry loop.
CHECK_DELAYS = (0, 30, 60, 90)


def reviewed(pr, head):
    if (pr["author"]["login"] not in {"app/devin-ai-integration", "devin-ai-integration[bot]"}
            or pr["headRefOid"] != head):
        return False
    number = pr["number"]
    statuses = api(f"commits/{head}/statuses?per_page=100")
    reviews = api(f"pulls/{number}/reviews?per_page=100")
    return (len(statuses) < 100 and len(reviews) < 100
            and not any(row["state"] == "CHANGES_REQUESTED" for row in reviews)
            and decision(reviews, number, pr["baseRefOid"], head, time.time()) not in ("BLOCK", "HOLD")
            and clean_review(reviews, statuses, head, number))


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
    for delay in CHECK_DELAYS:
        time.sleep(delay)
        p = json.loads(gh("pr","view",branch,"--json",
            "number,author,baseRefName,baseRefOid,headRefOid,isCrossRepository,isDraft,reviewDecision,state,mergeStateStatus,statusCheckRollup"))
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
        finished = any(c.get("context") == "Devin Review" and c.get("state") == "SUCCESS"
                       for c in checks)
        if passed and finished and p["mergeStateStatus"] == "CLEAN":
            if not reviewed(p, head):
                raise SystemExit("No clean report for this SHA. Hand off to integration.")
            if not threads_clear(p["number"], head):
                raise SystemExit("Review threads pending or head changed. Leave open.")
            if current() != key or git("rev-parse", PREFIX+key) != head:
                raise SystemExit("Lost lease")
            if (p["baseRefOid"] != git("rev-parse", MAIN)
                    or git("merge-base", MAIN, head) != p["baseRefOid"]):
                raise SystemExit("Base advanced. Merge origin/main, rerun checks, push and retry.")
            if not reviewed(p, head):
                raise SystemExit("Review changed before merge. Leave open.")
            print(gh("pr","merge",str(p["number"]),"--squash","--match-head-commit",head))
            return
    raise SystemExit("No clean verified result in time. Keep PR open.")


if __name__ == "__main__":
    main()
