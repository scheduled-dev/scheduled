"""Scheduled intelligence service entry point."""

import argparse


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--version", action="version", version="scheduled-intelligence 0.1.0")
    parser.parse_args()
    parser.error("select --help for available commands")


if __name__ == "__main__":
    main()
