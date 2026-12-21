"""Check gateway JSON and protobuf golden records with the Python bindings."""

import json
from pathlib import Path
import sys
from typing import cast

from jsonschema import Draft202012Validator, ValidationError

from gateway import CommandResult, Problem
from scheduled.v1.common_pb2 import Applied


ROOT = Path(__file__).resolve().parents[2]


def pairs(values):
    result = dict(values)
    if len(result) != len(values):
        raise ValueError("Duplicate JSON key")
    return result


def fixture(schema, name):
    validator = Draft202012Validator(json.loads((ROOT / "contracts/schemas" / schema).read_text()))
    source = json.loads((ROOT / "fixtures/contracts" / name).read_text(), object_pairs_hook=pairs)
    validator.validate(source)
    decoded = json.loads(json.dumps(source), object_pairs_hook=pairs)
    validator.validate(decoded)
    assert decoded == source
    return decoded, validator


def main():
    result, _ = fixture("PlanReply.schema.json", "command-result.json")
    command = cast(CommandResult, result)
    assert command["operation"] == "op9" and command["version"] == 5
    error, validator = fixture("Problem.schema.json", "problem.json")
    problem = cast(Problem, error)
    assert problem["code"] == "stale" and problem["remedy"] == "refresh"
    try:
        validator.validate(dict(problem, code="unknown"))
    except ValidationError as failure:
        assert list(failure.path) == ["code"]
    else:
        sys.exit("Unknown problem enum passed validation")

    data = bytes.fromhex("0a036f703912060a02723910051a026339")
    applied = Applied.FromString(data)
    assert applied.operation_id == "op9" and applied.resource.version == 5
    assert applied.SerializeToString(deterministic=True) == data
    print("Python gateway and protobuf round trips passed")


if __name__ == "__main__":
    main()
