"""Write or verify the safe defaults shared by the environment examples."""

import argparse
import json
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]
EXAMPLES = {
    "development": ".env.example",
    "test": ".env.test.example",
    "production": ".env.production.example",
}
SETTINGS = (
    "SCHEDULED_EXTERNAL_EGRESS_ENABLED",
    "SCHEDULED_SYNC_ENABLED",
    "SCHEDULED_WRITES_ENABLED",
    "SCHEDULED_MODEL_ENABLED",
    "SCHEDULED_JEV_ENABLED",
    "SCHEDULED_VOICE_ENABLED",
)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    registry = json.loads((ROOT / "config/registry.json").read_text())
    rows = {row["name"]: row for row in registry["settings"]}
    for environment, path in EXAMPLES.items():
        output = [f"SCHEDULED_ENVIRONMENT={environment}"]
        for name in SETTINGS:
            row = rows[name]
            if (
                row["default"] is not False
                or row["type"] != "boolean"
                or row["file_key"]
            ):
                raise SystemExit(f"Unsafe example default for {name}")
            output.append(f"{name}=false")
        content = "\n".join(output) + "\n"
        file = ROOT / path
        if args.check:
            if file.read_text() != content:
                raise SystemExit(f"Regenerate {path}")
        else:
            file.write_text(content)


if __name__ == "__main__":
    main()
