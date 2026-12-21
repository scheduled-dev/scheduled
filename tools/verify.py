"""Run or compare the development qualification jobs for one build."""

import argparse
from hashlib import sha256
import json
import os
from pathlib import Path
import platform
import subprocess
import sys
import tempfile


ROOT = Path(__file__).resolve().parents[1]
BASELINE = "06dbe945b85ba402edaa4f7f5b0d1cbd50073a7f"
LANES = {
    "core": {
        "wire": ["bash", "contracts/tooling/check-wire-tools.sh", BASELINE],
        "foundation": ["just", "verify-foundation"],
        "bindings": ["bash", "contracts/tooling/check-bindings.sh", "core"],
        "inventory": ["just", "inventory"],
        "coverage": [
            "cargo",
            "llvm-cov",
            "--locked",
            "--workspace",
            "--json",
            "--output-path",
            "{coverage}",
        ],
    },
    "native": {
        "macos-doctor": ["just", "doctor-macos"],
        "macos-build": ["just", "build-macos"],
        "swift-bindings": ["bash", "contracts/tooling/check-bindings.sh", "macos"],
    },
    "linux-fixture": {
        "linux-doctor": ["bash", "tools/check-linux-doctor.sh"],
        "linux-harness": ["bash", "tools/check-linux-harness.sh"],
        "linux-topology": ["just", "test-integration"],
        "linux-authority-coverage": ["just", "test-authority-coverage"],
        "linux-four-company": ["just", "test-e2e"],
    },
}


class Blocked(ValueError):
    pass


def git(*args):
    return subprocess.check_output(["git", *args], cwd=ROOT, text=True).strip()


def digest(file):
    return sha256(file.read_bytes()).hexdigest()


def expected_artifacts(directory, stage):
    artifacts = {f"{stage}/output.log"}
    if stage in {"coverage", "linux-authority-coverage"}:
        artifacts.add(f"{stage}/coverage.json")
    if stage == "inventory":
        artifacts.add("inventory/inventory.json")
        boms = json.loads((directory / "inventory/inventory.json").read_text())["sboms"]
        if "python.cdx.json" not in boms or len(boms) < 2:
            raise Blocked("inventory: required SBOMs are missing")
        for name, checksum in boms.items():
            if Path(name).name != name or not name.endswith(".cdx.json"):
                raise Blocked("inventory: invalid SBOM filename")
            artifact = f"inventory/{name}"
            if digest(directory / artifact) != checksum:
                raise Blocked("inventory: SBOM digest did not match")
            artifacts.add(artifact)
    return artifacts


def record(lane, directory):
    try:
        directory.mkdir(parents=True)
    except FileExistsError:
        directory = Path(tempfile.mkdtemp(prefix=lane + ".", dir=directory.parent))
    revision, tree = git("rev-parse", "HEAD", "HEAD^{tree}").splitlines()
    dirty = bool(git("status", "--porcelain"))
    results = {}
    for stage, invocation in LANES[lane].items():
        stage_path = directory / stage
        stage_path.mkdir(exist_ok=True)
        coverage = stage_path / "coverage.json"
        command = [
            str(coverage) if word == "{coverage}" else word for word in invocation
        ]
        log = stage_path / "output.log"
        environment = dict(os.environ, EXTBUILD_OUTPUT_DIR=str(stage_path))
        if lane == "core" and stage in {"foundation", "coverage"}:
            environment["PROTOC"] = str(directory / "wire/bin/protoc")
        with log.open("wb") as transcript:
            try:
                result = subprocess.run(
                    command,
                    cwd=ROOT,
                    env=environment,
                    stdout=transcript,
                    stderr=subprocess.STDOUT,
                    check=False,
                )
                status = result.returncode
            except FileNotFoundError:
                transcript.write(
                    f"Required command unavailable: {command[0]}\n".encode()
                )
                status = 3
        artifacts = {str(log.relative_to(directory)): digest(log)}
        if not status:
            try:
                artifacts = {
                    name: digest(directory / name)
                    for name in expected_artifacts(directory, stage)
                }
            except (Blocked, OSError, KeyError, TypeError, json.JSONDecodeError) as error:
                print(f"{lane}/{stage}: {error}", file=sys.stderr)
                status = 3
        results[stage] = {"command": invocation, "exit": status, "artifacts": artifacts}
        print(f"{lane}/{stage} exit {status}", flush=True)
        if status:
            print(
                "\n".join(log.read_text(errors="replace").splitlines()[-8:]),
                file=sys.stderr,
            )
    dirty |= bool(git("status", "--porcelain")) or git("rev-parse", "HEAD") != revision
    data = {
        "version": 1,
        "lane": lane,
        "revision": revision,
        "tree": tree,
        "dirty": dirty,
        "host": platform.system(),
        "architecture": platform.machine(),
        "results": results,
    }
    receipt = directory / "receipt.json"
    receipt.write_text(
        json.dumps(data, indent=2, sort_keys=True) + "\n"
    )
    print(f"Receipt: {receipt}")
    return 0 if all(result["exit"] == 0 for result in results.values()) else 1


def compare(receipts, revision, tree):
    seen = set()
    for path in receipts:
        data = json.loads(path.read_text())
        lane = data["lane"]
        if lane not in LANES or lane in seen:
            raise Blocked("unexpected or duplicate verification lane")
        if (
            data["version"] != 1
            or data["revision"] != revision
            or data["tree"] != tree
            or data["dirty"] is not False
        ):
            raise Blocked(f"{lane}: receipt does not match the clean candidate")
        if lane == "native" and data["host"] != "Darwin":
            raise Blocked("native: a macOS receipt is required")
        if data["results"].keys() != LANES[lane].keys():
            raise Blocked(f"{lane}: missing or unexpected stage")
        for stage, invocation in LANES[lane].items():
            result = data["results"][stage]
            if (
                type(result["exit"]) is not int
                or result["exit"] != 0
                or result["command"] != invocation
            ):
                raise Blocked(f"{lane}/{stage}: required stage did not pass")
            expected = expected_artifacts(path.parent, stage)
            if result["artifacts"].keys() != expected:
                raise Blocked(f"{lane}/{stage}: evidence artifacts are incomplete")
            for name, checksum in result["artifacts"].items():
                file = path.parent / name
                if not file.is_file() or digest(file) != checksum:
                    raise Blocked(f"{lane}/{stage}: evidence artifact changed")
        seen.add(lane)
    if seen != LANES.keys():
        raise Blocked(
            f"missing required lanes: {', '.join(sorted(LANES.keys() - seen))}"
        )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    run = commands.add_parser("run")
    run.add_argument("lane", choices=LANES)
    run.add_argument(
        "--out",
        type=Path,
        default=Path(os.environ.get("EXTBUILD_OUTPUT_DIR", ROOT / "target/verify")),
    )
    check = commands.add_parser("check")
    check.add_argument("receipt", nargs="*")
    args = parser.parse_args()
    if args.command == "run":
        return record(args.lane, args.out.resolve() / args.lane)
    try:
        revision, tree = git("rev-parse", "HEAD", "HEAD^{tree}").splitlines()
        if git("status", "--porcelain"):
            raise Blocked("candidate checkout has uncommitted changes")
        compare([Path(value) for value in args.receipt if value], revision, tree)
    except (Blocked, OSError, KeyError, TypeError, json.JSONDecodeError) as error:
        print(error, file=sys.stderr)
        return 3
    print("Development verification complete")
    return 0


if __name__ == "__main__":
    sys.exit(main())
