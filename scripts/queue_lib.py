"""One source of truth for the issue board, dispatch and dependency tests."""
from dataclasses import dataclass
from pathlib import Path


@dataclass(frozen=True)
class Card:
    lane: str
    goal: str
    test: str
    deps: tuple

    @property
    def path(self):
        return "src/" + self.lane + ".rs"


def read_plan(path=Path("plan/tasks.txt")):
    cards = {}
    last = {}
    for line in path.read_text().splitlines():
        if line.startswith("#"):
            stage = int(line[1])
            continue
        if not line.strip():
            continue
        lane, goal, test, extra = line.split("|")
        key = f"{stage}-{lane}"
        deps = ([last[lane]] if lane in last else []) + extra.split()
        if key in cards or any(d not in cards for d in deps) or not lane.isalpha():
            raise ValueError(key)
        if stage != (int(last[lane][0])+1 if lane in last else 1) or not goal or not test:
            raise ValueError(key)
        cards[key] = Card(lane, goal, test, tuple(deps))
        last[lane] = key
    if len(last) != 15 or len(cards) != 90:
        raise ValueError("expected 6 rounds across 15 lanes")
    return cards
