"""Scheduled intelligence service entry point."""

import argparse
import os


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--version", action="version", version="scheduled-intelligence 0.1.0")
    parser.add_argument("--check-fixture-readiness", action="store_true")
    options = parser.parse_args()
    if options.check_fixture_readiness:
        if os.environ.get("SCHEDULED_ENVIRONMENT") != "test" or any(
            os.environ.get(f"SCHEDULED_{name}_ENABLED") != "false"
            for name in ("EXTERNAL_EGRESS", "MODEL", "JEV", "VOICE")
        ):
            parser.error("fixture processors require test mode with external processing disabled")
        print('{"intelligence":"disabled"}')
        return
    parser.error("select --help for available commands")


if __name__ == "__main__":
    main()
