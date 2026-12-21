"""Collect dependency checks and SBOMs for the locked development build."""

from hashlib import sha256
from importlib import metadata
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tarfile
import tempfile
import tomllib


ROOT = Path(__file__).resolve().parents[1]
LOCKS = (
    "Cargo.lock",
    "uv.lock",
    "rust-toolchain.toml",
    ".python-version",
    "apps/macos/Packages/ScheduledCoreBindings/Package.resolved",
)
PINNED_INPUTS = (
    "infra/local/compose.yml",
    "tools/linux-toolchain.Dockerfile",
    ".github/workflows/verify.yml",
)
IMAGE_PIN = re.compile(r"^\S+@sha256:[0-9a-f]{64}$")
ACTION_PIN = re.compile(r"^\S+@[0-9a-f]{40}$")
PYTHON_LICENSES = {"MIT", "BSD-3-Clause", "PSF-2.0"}


def digest(path):
    return sha256(path.read_bytes()).hexdigest()


def run(*command, directory=ROOT, environment=None, stdout=None):
    subprocess.run(command, cwd=directory, env=environment, stdout=stdout, check=True)


def python_dependencies():
    packages = tomllib.loads((ROOT / "uv.lock").read_text())["package"]
    report = []
    for package in packages:
        source = package["source"].get("registry")
        if source is None:
            if not (package["source"].keys() <= {"editable", "virtual"}):
                raise ValueError(f"Unreviewed Python source for {package['name']}")
            continue
        name, version = package["name"], package["version"]
        dist = metadata.distribution(name)
        license_id = dist.metadata.get("License-Expression")
        if license_id is None and dist.metadata.get("License") == "3-Clause BSD License":
            license_id = "BSD-3-Clause"
        if (
            source != "https://pypi.org/simple"
            or dist.version != version
            or license_id not in PYTHON_LICENSES
        ):
            raise ValueError(f"Unreviewed Python distribution or license for {name} {version}")
        report.append({"name": name, "version": version, "license": license_id})
    return report


def pins():
    pinned = {}
    for name in PINNED_INPUTS:
        values = []
        for line in (ROOT / name).read_text().splitlines():
            stripped = line.strip()
            if stripped.startswith("FROM "):
                value = stripped.split()[1]
                matcher = IMAGE_PIN
            elif stripped.startswith(("image:", "- uses:")):
                value = stripped.split(":", 1)[1].strip().strip("\"'")
                matcher = IMAGE_PIN if stripped.startswith("image:") else ACTION_PIN
            else:
                continue
            if not matcher.fullmatch(value):
                raise ValueError(f"Unpinned dependency in {name}")
            values.append(value)
        if not values:
            raise ValueError(f"No pinned dependencies in {name}")
        pinned[name] = sorted(set(values))
    return pinned


def rust_boms(output):
    with tempfile.TemporaryDirectory(prefix="package-source-", dir=output) as tmp:
        root = Path(tmp)
        archive = root / "source.tar"
        run("git", "archive", "--output", str(archive), "HEAD")
        with tarfile.open(archive) as package:
            package.extractall(root, filter="data")
        if digest(root / "Cargo.lock") != digest(ROOT / "Cargo.lock"):
            raise ValueError("Cargo.lock differs from the committed packaging input")
        environment = dict(os.environ, CARGO_NET_OFFLINE="true")
        for target in (
            "aarch64-apple-darwin",
            "aarch64-unknown-linux-gnu",
            "x86_64-unknown-linux-gnu",
        ):
            run(
                "cargo", "cyclonedx", "--target", target, "--target-in-filename",
                "--format", "json", "--spec-version", "1.5",
                directory=root, environment=environment,
            )
        reports = sorted(root.rglob("*.cdx.json"))
        if not reports:
            raise ValueError("Rust SBOM generation collected no products")
        if digest(root / "Cargo.lock") != digest(ROOT / "Cargo.lock"):
            raise ValueError("Rust SBOM generation changed the lockfile")
        return [Path(shutil.move(report, output / report.name)) for report in reports]


def main():
    output = Path(os.environ["EXTBUILD_OUTPUT_DIR"]).resolve()
    output.mkdir(parents=True, exist_ok=True)
    pinned = pins()
    licenses = python_dependencies()
    deny = output / "deny.toml"
    advisory_path = json.dumps(str(output / "advisories"))
    deny.write_text(
        (ROOT / "tools/deny.toml").read_text()
        + f"\n[advisories]\ndb-path = {advisory_path}\n"
    )
    run("cargo", "deny", "--locked", "-L", "error", "check", "--config", str(deny), "--show-stats")
    run("uv", "audit", "--locked", "--no-python-downloads")
    python_bom = output / "python.cdx.json"
    run(
        "uv", "export", "--locked", "--all-packages", "--no-python-downloads",
        "--format", "cyclonedx1.5", "--output-file", str(python_bom),
        stdout=subprocess.DEVNULL,
    )
    reports = [python_bom, *rust_boms(output)]
    manifest = {
        "version": 1,
        "inputs": {file: digest(ROOT / file) for file in LOCKS},
        "pinned": pinned,
        "python": licenses,
        "swift": json.loads((ROOT / LOCKS[-1]).read_text())["pins"],
        "sboms": {file.name: digest(file) for file in reports},
    }
    (output / "inventory.json").write_text(json.dumps(manifest, indent=2, sort_keys=True) + "\n")
    print(f"Verified {len(licenses)} Python licenses and emitted {len(reports)} SBOMs.")


if __name__ == "__main__":
    main()
