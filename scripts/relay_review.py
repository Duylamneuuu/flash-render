"""Relay or inspect an independent signed report, never a GitHub approval."""
import argparse
import sys
import time

from flash_cloud import APP, REVIEWER, REPO, api, require
from flash_receipt import FORMAT, LIFETIME, RELAY, REPO_ID, decision, parse
from queue_lib import read_plan
from worker import END


def target(number, base, head, now):
    require(now < END, "Campaign ended")
    p = api(f"pulls/{number}")
    require(p["state"] == "open" and not p["draft"] and p["user"]["id"] in (APP, REVIEWER)
            and p["base"]["ref"] == "main" and p["base"]["sha"] == base
            and p["base"]["repo"]["id"] == p["head"]["repo"]["id"] == REPO_ID
            and p["head"]["sha"] == head, "Not an eligible live PR")
    key = p["head"]["ref"].removeprefix("flash/")
    require(p["head"]["ref"] == "flash/" + key and key in read_plan(), "Invalid card")
    require(api("branches/main")["commit"]["sha"] == base, "main advanced")
    tree = api(f"git/trees/{base}?recursive=1")
    require(not tree["truncated"], "Incomplete tree")
    files = {row["path"] for row in tree["tree"]}
    require(not files.intersection({".flash/PAUSE", ".flash/hold/" + key, ".flash/done/" + key}),
            "Paused, held or already done")
    diff = api(f"compare/{base}...{head}")
    require(diff["status"] == "ahead" and diff["merge_base_commit"]["sha"] == base,
            "Sync latest main, then review again")
    return key


def relay(body, post=False):
    body = body.replace("\r\n", "\n").removesuffix("\n")
    match = FORMAT.fullmatch(body.partition("\n")[0])
    require(match is not None, "Invalid receipt syntax")
    number = int(match[1])
    base, head = match[2], match[3]
    now = time.time()
    row = parse(body, number, base, head, now)
    require(row is not None and row.verdict in ("PASS", "BLOCK")
            and 0 <= now - row.issued <= LIFETIME, "Invalid, expired or future receipt")
    key = target(number, base, head, now)
    path = f"pulls/{number}/reviews"
    reviews = api(path + "?per_page=100")
    prior = decision(reviews, number, base, head, now)
    require(prior != "HOLD", "Insufficient or ambiguous review history")
    if prior == row.verdict:
        print(f"Already delivered #{number} {head}")
        return
    require(prior != "BLOCK", "A blocked revision requires a new commit")
    if row.verdict == "PASS":
        runs = api(f"actions/workflows/474564731/runs?event=pull_request&head_sha={head}&per_page=100")
        ci = next((run for run in runs["workflow_runs"] if run["head_sha"] == head
                   and run["head_branch"] == "flash/" + key
                   and run["head_repository"]["id"] == REPO_ID
                   and any(p["number"] == number for p in run["pull_requests"])), None)
        require(ci and ci["conclusion"] == "success", "Waiting for FLASH CI")
    print(f"{REPO} #{number} {key} {head}: verified {row.verdict}")
    if not post:
        print("Dry run only")
        return
    require(api(f"pulls/{number}")["head"]["sha"] == head
            and api("branches/main")["commit"]["sha"] == base and time.time() < END,
            "Revision changed before delivery")
    result = api(path, "POST", body=body, commit_id=head, event="COMMENT")
    require(result["user"]["id"] == RELAY and result["state"] == "COMMENTED"
            and result["commit_id"] == head and result["body"].replace("\r\n", "\n") == body,
            "Check delivery on GitHub. Do not retry automatically")
    print(result["html_url"])


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--post", action="store_true")
    args = parser.parse_args()
    if args.post:
        import json
        import subprocess
        user = json.loads(subprocess.check_output(["gh", "api", "user"], text=True))
        require(user["id"] == RELAY, "Incorrect relay identity")
    relay(sys.stdin.read(650), post=args.post)
