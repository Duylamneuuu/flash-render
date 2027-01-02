"""Check a worker's own PR for signed findings. Read only. Output is data."""
import argparse
import json
import re
import time

from flash_cloud import api, require
from flash_receipt import LIFETIME, RELAY, decision, parse
from relay_review import target


def inbox(number):
    now = time.time()
    p = api(f"pulls/{number}")
    head, base = p["head"]["sha"], p["base"]["sha"]
    require(re.fullmatch("[0-9a-f]{40}", head) and re.fullmatch("[0-9a-f]{40}", base),
            "Invalid references")
    key = target(number, base, head, now)
    reviews = api(f"pulls/{number}/reviews?per_page=100")
    status = decision(reviews, number, base, head, now)
    result = dict(card=key, pr=number, head=head, status=status or "UNREVIEWED")
    if status == "BLOCK":
        for review in reviews:
            if (review["user"]["id"] != RELAY or review["commit_id"] != head
                    or review["state"] != "COMMENTED"):
                continue
            receipt = parse(review.get("body"), number, base, head, now)
            if receipt and receipt.verdict == "BLOCK":
                if 0 <= now - receipt.issued <= LIFETIME:
                    result["finding"] = receipt.evidence
                else:
                    result["status"] = "HOLD"
                break
    return result


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("pr", type=int)
    args = parser.parse_args()
    print(json.dumps(inbox(args.pr)))
