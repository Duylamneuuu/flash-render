"""Add missing milestones and cards. Never delete, reopen or overwrite edits."""
import json
import os
from pathlib import Path
import subprocess
import time

PLAN = [
    ("M1 · Contracts and primitives", "2027-01-04", "Fifteen tested modules with small public interfaces and fixtures."),
    ("M2 · First motion", "2027-01-09", "Render moving shapes and text from a validated scene through one CLI."),
    ("M3 · Composition", "2027-01-14", "Layered scenes, easing, assets, alpha and encoded video pass end-to-end tests."),
    ("M4 · Incremental builds", "2027-01-19", "Edit one shot. Reuse unchanged work. Match a clean render."),
    ("M5 · Agent workflow", "2027-01-24", "Machine diagnostics, preview, benchmarks and bounded resource usage."),
    ("M6 · Release candidate", "2027-01-29", "Reproducible CLI demo, compatibility report and measured performance. No automatic release."),
]


def api(path, **data):
    args = ["gh", "api", "repos/" + os.environ["GITHUB_REPOSITORY"] + "/" + path]
    if data:
        args += ["--method", "POST", "--input", "-"]
        time.sleep(2)
    else:
        args += ["--paginate", "--slurp"]
    out = subprocess.check_output(args, input=json.dumps(data) if data else None, text=True)
    return json.loads(out) if data else [item for page in json.loads(out) for item in page]


def sync():
    items = {m["title"]: m["number"] for m in api("milestones?state=all&per_page=100")}
    for title, day, summary in PLAN:
        if title not in items:
            items[title] = api("milestones", title=title, description=summary,
                               due_on=day+"T16:59:59Z")["number"]
        print(title, items[title], flush=True)
    path = Path("plan/tasks.txt")
    if not path.exists():
        return
    from queue_lib import read_plan
    tasks = read_plan(path)
    existing = {i["title"].split("]")[0] for i in api("issues?state=all&per_page=100")
                if "pull_request" not in i}
    for k, t in tasks.items():
        if "[FLASH " + k in existing:
            continue
        body = f"""**{t.lane}** · {k} · M{k[0]}

{t.goal}

### Acceptance
- [ ] {t.test}
- [ ] Add a regression test or executable fixture, including a boundary case.
- [ ] Run `bash scripts/check.sh` and record results, scope and limitations in the PR.

### Dispatch
Requires merged cards: {', '.join(t.deps) or 'none'}.
Primary path: `{t.path}`. Test files go under `tests/{t.lane}_*.rs`.
Claim through `python3 scripts/worker.py claim` in a clean clone. Do not assign yourself by comment.
See [worker contract](../blob/main/AGENTS.md). Link this issue with Closes in the PR.
"""
        body = body.replace("../blob/main/", "https://github.com/"+os.environ["GITHUB_REPOSITORY"]+"/blob/main/")
        item = api("issues", title=f"[FLASH {k}] {t.goal}", body=body,
                   milestone=items[PLAN[int(k[0])-1][0]])
        print(k, item["html_url"], flush=True)


if __name__ == "__main__":
    sync()
