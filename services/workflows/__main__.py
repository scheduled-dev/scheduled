"""Scheduled workflow service entry point."""

import argparse
import os
import socket


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--version", action="version", version="scheduled-workflows 0.1.0")
    parser.add_argument("--check-fixture-readiness", action="store_true")
    options = parser.parse_args()
    if options.check_fixture_readiness:
        if os.environ.get("SCHEDULED_ENVIRONMENT") != "test" or os.environ.get("SCHEDULED_EXTERNAL_EGRESS_ENABLED") != "false":
            parser.error("fixture workflows require test mode with external egress disabled")
        host, _, port = os.environ.get("SCHEDULED_TEMPORAL_ADDRESS", "").rpartition(":")
        try:
            with socket.create_connection((host, int(port)), timeout=3):
                print('{"workflows":"temporal-reachable"}')
        except (OSError, ValueError):
            parser.exit(3, "Temporal fixture is unreachable.\n")
        return
    parser.error("select --help for available commands")


if __name__ == "__main__":
    main()
