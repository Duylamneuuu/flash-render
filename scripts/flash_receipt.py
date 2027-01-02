"""Verify evidence sent by a Free reviewer. No GitHub credentials or network calls."""
import base64
import binascii
from dataclasses import dataclass
from pathlib import Path
import re
import subprocess
import tempfile


# An Ed25519 PUBLIC key only. No access to GitHub. Rotation requires owner review.
KEY = "MCowBQYDK2VwAyEArMaHM6CRCajqOttxQF5pzVtblJ4j3t2EGLn2QwCWAHQ="
RELAY = 241148414
REPO_ID = 1518313507
LIFETIME = 4 * 3600
FORMAT = re.compile(
    rf"FLASH-V1 {REPO_ID} ([1-9][0-9]{{0,9}}) ([0-9a-f]{{40}}) ([0-9a-f]{{40}}) "
    r"(PASS|BLOCK|PROBE) ([1-9][0-9]{9}) ([A-Za-z0-9][a-zA-Z0-9 .,_:/+()=-]{11,350})"
)


@dataclass(frozen=True)
class Receipt:
    verdict: str
    issued: int
    evidence: str


def verified(message, signature):
    """Verify the exact bytes with the pinned key, never one supplied by the relay."""
    try:
        sig = base64.b64decode(signature, validate=True)
        if len(sig) != 64 or base64.b64encode(sig).decode() != signature:
            return False
    except (ValueError, binascii.Error):
        return False
    with tempfile.TemporaryDirectory() as d:
        directory = Path(d)
        (directory / "public.der").write_bytes(base64.b64decode(KEY, validate=True))
        (directory / "signature").write_bytes(sig)
        (directory / "message").write_bytes(message.encode("ascii"))
        proc = subprocess.run([
            "openssl", "pkeyutl", "-verify", "-pubin", "-rawin",
            "-keyform", "DER", "-inkey", "public.der", "-sigfile", "signature",
            "-in", "message",
        ], cwd=d, timeout=10, capture_output=True)
        return proc.returncode == 0


def parse(body, number, base, head, now):
    if not isinstance(body, str) or len(body) > 640:
        return None
    msg, _, signature = body.replace("\r\n", "\n").partition("\n")
    match = FORMAT.fullmatch(msg)
    if not match or match.groups()[:3] != (str(number), base, head):
        return None
    _, _, _, verdict, stamp, evidence = match.groups()
    issued = int(stamp)
    if issued > now + 60 or not verified(msg, signature):
        return None
    return Receipt(verdict, issued, evidence)


def decision(reviews, number, base, head, now):
    """The relay cannot certify a review. A signed BLOCK requires a new revision."""
    if len(reviews) >= 100:
        return "HOLD"
    result = None
    for c in reviews:
        if c["user"]["id"] != RELAY or c["commit_id"] != head:
            continue
        body = c.get("body") or ""
        if not body.startswith("FLASH-V1 "):
            continue
        if c["state"] != "COMMENTED":
            return "HOLD"
        receipt = parse(body, number, base, head, now)
        if receipt is None:
            # A malformed message claiming this version is not safe to ignore.
            if body.startswith(f"FLASH-V1 {REPO_ID} {number} {base} {head} "):
                return "HOLD"
            continue
        if receipt.verdict == "BLOCK":
            return "BLOCK"
        if receipt.verdict == "PASS" and 0 <= now - receipt.issued <= LIFETIME:
            result = "PASS"
    return result
