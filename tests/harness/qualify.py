"""Check serial/sharded equality and a focused negative assertion."""

from pathlib import Path
import json
import os
import subprocess
import sys


ROOT = Path(__file__).resolve().parents[2]


def main():
    destination = Path(sys.argv[1] if len(sys.argv) == 2 else os.environ.get("EXTBUILD_OUTPUT_DIR", ROOT / "target/harness"))
    destination.mkdir(parents=True, exist_ok=True)
    command = [sys.executable, "-B", str(ROOT / "tests/harness/runner.py")]
    serial = subprocess.check_output([*command, "--jobs", "1"])
    sharded = subprocess.check_output([*command, "--jobs", "4"])
    if serial != sharded:
        raise SystemExit("Serial and sharded fixture reports differ")
    (destination / "fixture-harness.json").write_bytes(serial)

    expected = json.loads((ROOT / "fixtures/harness/expected.json").read_text())
    expected["harness/blocked-destination"]["accepted"] = True
    mutation = destination / "mutated-expected.json"
    mutation.write_text(json.dumps(expected))
    result = subprocess.run(
        [*command, "--expected", str(mutation)],
        capture_output=True,
        text=True,
        check=False,
    )
    diagnostic = "harness/blocked-destination/accepted: observed value differs\n"
    if result.returncode != 1 or result.stdout or result.stderr != diagnostic:
        raise SystemExit("Expected one named assertion failure")
    print(serial.decode().rstrip())
    print(result.stderr.rstrip())


if __name__ == "__main__":
    main()
