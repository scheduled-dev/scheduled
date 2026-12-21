"""Discover and verify the synthetic runner before binding product cases."""

import argparse
from concurrent.futures import ThreadPoolExecutor
from contextlib import closing
from dataclasses import dataclass
from datetime import datetime, timedelta
from hashlib import sha256
import json
from pathlib import Path
import sqlite3
import sys


ROOT = Path(__file__).resolve().parents[2]
FIXTURES = ROOT / "fixtures/harness"


class FixtureError(ValueError):
    pass


def unique_pairs(items):
    result = dict(items)
    if len(result) != len(items):
        raise FixtureError("duplicate JSON key")
    return result


def reject_constant(value):
    raise FixtureError(f"non-finite numerical constant: {value}")


def read_json(raw):
    return json.loads(
        raw, object_pairs_hook=unique_pairs, parse_constant=reject_constant
    )


@dataclass
class Context:
    clock: datetime
    identifier: int

    def now(self):
        return self.clock.isoformat().replace("+00:00", "Z")

    def next_id(self):
        self.identifier += 1
        return self.identifier


def clock_case(context, seconds):
    before = context.now()
    first = context.next_id()
    context.clock += timedelta(seconds=seconds)
    return {
        "before": before,
        "after": context.now(),
        "firstId": first,
        "secondId": context.next_id(),
    }


def store_case(context, name):
    with closing(sqlite3.connect(":memory:")) as store:
        store.execute(
            "CREATE TABLE fixture (id integer primary key, name text NOT NULL)"
        )

        def count():
            return store.execute("SELECT count(*) FROM fixture").fetchone()[0]

        before = count()
        store.execute("INSERT INTO fixture VALUES (?, ?)", (context.next_id(), name))
        store.rollback()
        after_rollback = count()
        with store:
            store.execute(
                "INSERT INTO fixture VALUES (?, ?)", (context.next_id(), name)
            )
        return {
            "before": before,
            "afterRollback": after_rollback,
            "afterCommit": count(),
        }


def destination_case(_context, destination):
    sink = []
    accepted = destination == "local-sink.invalid"
    if accepted:
        sink.append(destination)
    return {"accepted": accepted, "captured": sink}


CASES = {
    "harness/frozen-clock": (clock_case, "seconds", int),
    "harness/isolated-store": (store_case, "name", str),
    "harness/blocked-destination": (destination_case, "destination", str),
    "harness/synthetic-destination": (destination_case, "destination", str),
}


def compare(expected, actual, path):
    if type(expected) is not type(actual):
        raise FixtureError(f"{path}: type mismatch")
    if isinstance(expected, dict):
        if expected.keys() != actual.keys():
            raise FixtureError(f"{path}: observed keys differ")
        for key, value in expected.items():
            compare(value, actual[key], f"{path}/{key}")
    elif isinstance(expected, list):
        if len(expected) != len(actual):
            raise FixtureError(f"{path}: array length mismatch")
        for index, (a, b) in enumerate(zip(expected, actual, strict=True)):
            compare(a, b, f"{path}/{index}")
    elif expected != actual:
        raise FixtureError(f"{path}: observed value differs")


def run(options):
    raw = (FIXTURES / "inputs.json").read_bytes()
    fixture = read_json(raw)
    expected = read_json(options.expected.read_bytes())
    incoming = {case["id"]: case for case in fixture["cases"]}
    if (
        len(incoming) != len(fixture["cases"])
        or incoming.keys() != CASES.keys()
        or expected.keys() != CASES.keys()
    ):
        raise FixtureError("fixture, discovery and expectation IDs differ")
    ids = sorted(options.case or CASES)
    if len(set(ids)) != len(ids):
        raise FixtureError("duplicate case selection")
    clock = datetime.fromisoformat(fixture["time"])
    if not fixture["time"].endswith("Z") or type(fixture["seed"]) is not int:
        raise FixtureError("expected UTC clock and integer seed")

    def execute(case_id):
        adapter, argument, kind = CASES[case_id]
        stimulus = incoming[case_id]
        if stimulus.keys() != {"id", argument} or type(stimulus[argument]) is not kind:
            raise FixtureError(f"{case_id}: invalid stimulus")
        observations = adapter(Context(clock, fixture["seed"]), stimulus[argument])
        compare(expected[case_id], observations, case_id)
        return {"case": case_id, "observations": observations}

    with ThreadPoolExecutor(max_workers=options.jobs) as executor:
        return {
            "suite": "fixture-harness",
            "fixtureSha256": sha256(raw).hexdigest(),
            "seed": fixture["seed"],
            "results": list(executor.map(execute, ids)),
        }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--list", action="store_true")
    parser.add_argument("--case", choices=sorted(CASES), action="append")
    parser.add_argument("--jobs", type=int, choices=range(1, 9), default=1)
    parser.add_argument("--expected", type=Path, default=FIXTURES / "expected.json")
    options = parser.parse_args()
    if options.list:
        print("\n".join(sorted(CASES)))
        return 0
    try:
        print(json.dumps(run(options), sort_keys=True, allow_nan=False))
    except (FixtureError, OSError) as error:
        print(error, file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
