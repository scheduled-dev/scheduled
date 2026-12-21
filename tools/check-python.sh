#!/bin/sh
set -eu

if [ -n "${EXTBUILD_OUTPUT_DIR:-}" ]; then
    export UV_PROJECT_ENVIRONMENT="$EXTBUILD_OUTPUT_DIR/python"
fi

uv sync --locked --all-packages --no-python-downloads "$@"
uv run --locked --no-sync --no-python-downloads python -B tools/check-python-isolation.py
