"""Validate the standalone Scheduled workspace identity and member paths."""

import sys
import tomllib
from pathlib import Path


def read(path: Path) -> dict:
    with path.open("rb") as source:
        return tomllib.load(source)


def verify(root: Path) -> None:
    cargo = read(root / "Cargo.toml")
    if cargo["workspace"]["package"]["repository"] != "https://github.com/scheduled-dev/scheduled":
        raise ValueError("unexpected Scheduled repository identity")
    python = read(root / "pyproject.toml")["tool"]["uv"]["workspace"]
    for layout, manifest, section in (
        (cargo["workspace"], "Cargo.toml", "package"),
        (python, "pyproject.toml", "project"),
    ):
        for path in layout["members"]:
            member = (root / path).resolve()
            if not member.is_relative_to(root) or member == root:
                raise ValueError("workspace member escapes the repository")
            entry = read(member / manifest)[section]
            if not entry["name"].startswith("scheduled-"):
                raise ValueError("unexpected workspace package identity")


if __name__ == "__main__":
    try:
        verify(Path(sys.argv[1]).resolve() if len(sys.argv) > 1 else Path.cwd())
    except (OSError, ValueError, KeyError) as error:
        raise SystemExit(str(error)) from error
