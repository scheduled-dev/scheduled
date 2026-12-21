"""Run both entry points and exercise the workflow without the processor."""

from pathlib import Path
import subprocess
import sys


ROOT = Path(__file__).resolve().parents[1]
WORKFLOWS = ROOT / "services" / "workflows"
INTELLIGENCE = ROOT / "services" / "intelligence"


def check_version(service: Path) -> None:
    result = subprocess.run(
        [sys.executable, "-I", "-B", str(service), "--version"],
        check=True,
        capture_output=True,
        text=True,
    )
    expected = f"scheduled-{service.name} 0.1.0"
    if result.stdout.strip() != expected:
        raise SystemExit(f"Expected {expected!r}, got {result.stdout.strip()!r}")


def main() -> None:
    expected_version = (ROOT / ".python-version").read_text().strip()
    actual_version = ".".join(map(str, sys.version_info[:3]))
    if actual_version != expected_version:
        raise SystemExit(f"Expected Python {expected_version}, got {actual_version}")

    check_version(WORKFLOWS)
    check_version(INTELLIGENCE)
    # Isolated mode keeps both the repository and the environment's packages
    # off the script's import path. An accidental cross-service import fails.
    subprocess.run(
        [sys.executable, "-I", "-S", "-B", str(WORKFLOWS / "__main__.py"), "--version"],
        check=True,
    )
    print(f"Python {actual_version}: both entry points and isolated workflow passed")


if __name__ == "__main__":
    main()
