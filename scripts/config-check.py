"""Validate one runtime against an explicit protected environment profile."""

import argparse
import json
from pathlib import Path
import sys

from scheduled_config.runtime import (
    ConfigError,
    ENVIRONMENTS,
    SERVICES,
    dotenv,
    resolve,
)

ROOT = Path(__file__).resolve().parents[1]


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("owner", choices=SERVICES)
    parser.add_argument("--profile", required=True, choices=ENVIRONMENTS)
    options = parser.parse_args()
    profile = Path.home() / ".config" / "scheduled-dev" / options.profile
    registry = json.loads((ROOT / "config/registry.json").read_text())
    try:
        configuration = resolve(
            options.owner, dotenv(profile / "env"), profile, registry
        )
        if configuration.environment != options.profile:
            raise ConfigError("SCHEDULED_ENVIRONMENT", "profile and environment differ")
    except ConfigError as error:
        print(error, file=sys.stderr)
        return 2
    print(f"{options.profile} {options.owner}: configuration accepted")
    return 0


if __name__ == "__main__":
    sys.exit(main())
