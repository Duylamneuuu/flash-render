"""Run only from trusted main. PR trees and reports are data, never executed."""
import base64
import json
import os
import re
import subprocess
import time
from pathlib import Path

from flash_receipt import decision, RELAY
from queue_lib import read_plan
from worker import END

REPO = "Duylamneuuu/flash-render"
APP = 376420759
REVIEWER = 158243242


def require(ok, reason):
    if not ok:
        raise SystemExit(reason)


def api(path, method="GET", **body):
    cmd = ["gh", "api", f"repos/{REPO}/{path}", "-X", method]
    if body:
        cmd += ["--input", "-"]
    result = subprocess.run(cmd, input=json.dumps(body) if body else None,
                            text=True, encoding="utf-8", stdout=subprocess.PIPE, check=True)
    return json.loads(result.stdout)


def scope(key, base, head):
    card = read_plan()[key]
    marker = ".flash/done/" + key
    require(time.time() < END and not any(Path(p).exists() for p in
            [marker, ".flash/PAUSE", ".flash/hold/" + key]), "Stopped or completed")
    require(all(Path(".flash/done", dep).is_file() for dep in card.deps), "Missing dependency")
    diff = api(f"compare/{base}...{head}")
    require(diff["status"] == "ahead" and diff["merge_base_commit"]["sha"] == base,
            "Sync latest main and rerun checks before dispatch")
    files = diff["files"]
    require(2 <= len(files) < 100, "Unexpected diff size")
    paths = set()
    for f in files:
        p = f["filename"]
        require(f["status"] in ("modified", "added") and
                (p in (marker, card.path) or re.fullmatch(rf"tests/{card.lane}_[A-Za-z0-9_]+\.rs", p)),
                "Outside authorized lane")
        paths.add(p)
    require(marker in paths and card.path in paths, "Missing implementation or marker")
    tree = api(f"git/trees/{head}?recursive=1")
    require(not tree["truncated"], "Incomplete tree")
    regular = {f["path"] for f in tree["tree"] if f["mode"] == "100644"}
    require(paths <= regular, "Non-regular path")
    value = api(f"contents/{marker}?ref={head}")
    require(base64.b64decode(value["content"]) == (key + "\n").encode(), "Invalid marker")
    return f"[FLASH {key}] {card.goal}"


def clean_review(reviews, statuses, head, number):
    latest = next((s for s in statuses if s["context"] == "Devin Review"), None)
    if not latest or latest["state"] != "success":
        return False
    url = f"https://app.devin.ai/review/{REPO}/pull/{number}"
    require(latest["creator"]["id"] == REVIEWER and latest["target_url"].lower().rstrip("/") == url.lower(),
            "Untrusted review status")
    require(len(reviews) < 100, "Review page incomplete")
    current = [r for r in reviews if r["user"]["id"] == REVIEWER and r["commit_id"] == head]
    return bool(current) and all(
        r["state"] in ("COMMENTED", "APPROVED")
        and r["body"].startswith("## ✅ Devin Review: No Issues Found\n")
        and "<!-- devin-review-summary -->" in r["body"] for r in current)


def owner_review(reviews, statuses, head):
    # Positive approval must be bound by GitHub to this head. Never override
    # a missing, pending or negative report from an active Devin Review.
    if len(reviews) >= 100 or len(statuses) >= 100:
        return False
    if any(s["context"] == "Devin Review" for s in statuses):
        return False
    if any(r["state"] == "CHANGES_REQUESTED" for r in reviews):
        return False
    current = [r for r in reviews if r["commit_id"] == head]
    if any(r["user"]["id"] == REVIEWER for r in current):
        return False
    owners = [r for r in current if r["user"]["id"] == 241148414]
    if not owners or owners[-1]["state"] != "APPROVED":
        return False
    return owners[-1]["body"].startswith(f"FLASH independent review: {head}\n")


def review_ready(reviews, statuses, head, base, number):
    """Called only for scoped App PRs. Don't override a native report."""
    if (len(statuses) >= 100 or len(reviews) >= 100
            or any(r["state"] == "CHANGES_REQUESTED" for r in reviews)):
        return False
    verdict = decision(reviews, number, base, head, time.time())
    if verdict in ("BLOCK", "HOLD"):
        return False
    if any(s["context"] == "Devin Review" for s in statuses):
        return clean_review(reviews, statuses, head, number)
    current = [r for r in reviews if r["commit_id"] == head]
    if any(r["user"]["id"] == REVIEWER for r in current):
        return False
    if owner_review(reviews, statuses, head):
        return True
    # No silent override of an unrelated comment, dismissal or manual review.
    return verdict == "PASS" and all(
        r["user"]["id"] == RELAY and r["state"] == "COMMENTED"
        and (r.get("body") or "").startswith("FLASH-V1 ") for r in current)


def threads(number, head):
    query = """query($n:Int!) {repository(owner:"Duylamneuuu",name:"flash-render"){
      pullRequest(number:$n){headRefOid reviewDecision mergeStateStatus
        reviewThreads(first:100){pageInfo{hasNextPage} nodes{isResolved}}}}}"""
    data = json.loads(subprocess.check_output(
        ["gh","api","graphql","-f","query="+query,"-F",f"n={number}"], text=True))
    require(not data.get("errors"), "GraphQL incomplete")
    p = data["data"]["repository"]["pullRequest"]
    t = p["reviewThreads"]
    return (p["headRefOid"] == head and p["mergeStateStatus"] == "CLEAN"
            and p["reviewDecision"] in (None, "APPROVED") and not t["pageInfo"]["hasNextPage"]
            and all(x["isResolved"] for x in t["nodes"]))


def matches(pr, branch, head):
    return (pr["user"]["id"] == APP and pr["state"] == "open" and not pr["draft"]
            and pr["base"]["ref"] == "main" and pr["head"]["ref"] == branch
            and pr["head"]["repo"]["id"] == 1518313507 and pr["head"]["sha"] == head)


def submitted(run):
    return (run["event"] == "push" and run["actor"]["id"] == 241148414
            and run["path"] == ".github/workflows/flash-submit.yml"
            and run["head_repository"]["id"] == 1518313507
            and run["conclusion"] == "success")


def review_wakeup(run):
    # Notification only. Never take approval or credentials from the PR workflow.
    return (run["event"] == "pull_request_review"
            and run["path"] == ".github/workflows/flash-review.yml"
            and run["head_repository"]["id"] == 1518313507
            and run["conclusion"] == "success")


def main():
    event = json.loads(Path(os.environ["GITHUB_EVENT_PATH"]).read_text())
    run = event.get("workflow_run")
    base = os.environ["GITHUB_SHA"]
    signal = run and submitted(run)
    wake = run and review_wakeup(run)
    if run:
        if not signal and not wake and (run["workflow_id"] != 474564731 or run["conclusion"] != "success"
                or run["event"] != "pull_request" or run["head_repository"]["id"] != 1518313507):
            return
        head, branch = run["head_sha"], run["head_branch"]
        key = branch.removeprefix("flash/")
    else:
        require(event["sender"]["id"] == 241148414, "Owner dispatch only")
        args = event["inputs"]
        head, key = args["head"], args["card"]
        branch = "flash/" + key
    require(branch == "flash/"+key and key in read_plan() and re.fullmatch("[0-9a-f]{40}", head),
            "Unknown card or head")
    prs = api(f"pulls?state=open&base=main&head=Duylamneuuu:{branch}")
    if run and not signal and (len(prs) != 1 or not matches(prs[0], branch, head)):
        print("No matching FLASH Worker PR. No changes.")
        return
    if wake and (prs[0]["base"]["sha"] != base or
                 any(p["number"] != prs[0]["number"] for p in run["pull_requests"])):
        print("Review notification no longer matches this PR.")
        return
    title = scope(key, base, head)
    if not prs:
        if signal:
            commit = api(f"commits/{head}")
            require(commit["commit"]["message"].strip() == "Record completion of "+key,
                    "Unexpected finish commit")
            ids = [i["number"] for i in api("issues?state=open&per_page=100")
                   if i["title"] == title and i["user"]["id"] == 41898282 and "pull_request" not in i]
            require(len(ids) == 1, "Ambiguous issue. Dispatch explicitly.")
            issue = ids[0]
        else:
            require(not run, "Owner dispatch required")
            issue = int(args["issue"])
        i = api(f"issues/{issue}")
        require(i["state"] == "open" and i["user"]["id"] == 41898282 and i["title"] == title
                and "pull_request" not in i, "Official issue mismatch")
        require(api("branches/main")["commit"]["sha"] == base and
                api(f"git/ref/heads/{branch}")["object"]["sha"] == head, "Refs changed")
        pr = api("pulls", "POST", title=title, head=branch, base="main",
                 body=f"Managed by FLASH Worker. Submitted head `{head}`.\n\n"
                      f"Acceptance: {read_plan()[key].test}\n\n"
                      f"Require FLASH CI and clean native review or, when absent, verified signed independent review or owner attestation.\n\nCloses #{issue}")
        require(matches(pr, branch, head), "PR head changed")
        print("Opened", pr["html_url"])
        return
    if signal:
        print("PR exists. CI completion handles the review.")
        return
    require(len(prs) == 1 and matches(prs[0], branch, head), "Not our exact PR")
    n = prs[0]["number"]
    # Only close a matching official queue issue. Never copy arbitrary PR text
    # (including external closing references) into a squash commit.
    close = {}
    footer = re.search(r"\n\nCloses #([1-9][0-9]{0,9})\s*\Z", prs[0].get("body") or "")
    if footer:
        issue = int(footer[1])
        item = api(f"issues/{issue}")
        require(item["user"]["id"] == 41898282 and item["title"] == title
                and "pull_request" not in item, "Official issue mismatch")
        close["commit_message"] = f"Closes #{issue}"
    runs = api(f"actions/workflows/474564731/runs?event=pull_request&head_sha={head}&per_page=100")
    ci = next((r for r in runs["workflow_runs"] if r["head_branch"] == branch
               and r["head_repository"]["id"] == 1518313507
               and r["head_sha"] == head and r["created_at"] >= prs[0]["created_at"]
               and (not r["pull_requests"] or any(p["number"] == n for p in r["pull_requests"]))), None)
    if wake and (not ci or ci["conclusion"] != "success"):
        print("Waiting for successful FLASH CI. Its completion will recheck.")
        return
    require(ci and ci["conclusion"] == "success", "Current FLASH CI required")
    jobs = api(f"actions/runs/{ci['id']}/jobs")
    require(any(j["name"] == "verify" and j["conclusion"] == "success" and j["head_sha"] == head
                for j in jobs["jobs"]), "Missing verify job")
    # A late signed report now emits its own review signal.
    for delay in (0, 12):
        time.sleep(delay)
        statuses = api(f"commits/{head}/statuses?per_page=100")
        reviews = api(f"pulls/{n}/reviews?per_page=100")
        approved = review_ready(reviews, statuses, head, base, n)
        if approved and threads(n, head):
            break
    else:
        print("Held open for exact-head review, resolved threads and clean checks.")
        return
    pr = api(f"pulls/{n}")
    require(matches(pr, branch, head) and pr["mergeable_state"] == "clean"
            and pr["base"]["sha"] == base and api("branches/main")["commit"]["sha"] == base
            and time.time() < END, "Refs or gates changed")
    final_reviews = api(f"pulls/{n}/reviews?per_page=100")
    final_statuses = api(f"commits/{head}/statuses?per_page=100")
    require(review_ready(final_reviews, final_statuses, head, base, n)
            and threads(n, head) and api("branches/main")["commit"]["sha"] == base
            and time.time() < END, "Review or base changed")
    result = api(f"pulls/{n}/merge", "PUT", sha=head, merge_method="squash",
                 commit_title=f"{title} (#{n})", **close)
    require(result["merged"], "GitHub declined merge")
    print("Merged", n, result["sha"])


if __name__ == "__main__":
    main()
