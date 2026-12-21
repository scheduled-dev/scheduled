#!/bin/sh
set -eu

: "${EXTBUILD_OUTPUT_DIR:?Use an extbuild scratch allocation.}"
fixture="$EXTBUILD_OUTPUT_DIR/foreign"
mkdir "$fixture"
sed 's@github.com/scheduled-dev/scheduled@github.com/example/foreign@' Cargo.toml >"$fixture/Cargo.toml"
if python3 -B tools/check-layout.py "$fixture" >"$fixture/result" 2>&1; then
    printf '%s\n' 'Foreign repository identity accepted.' >&2
    exit 1
fi
grep -F 'unexpected Scheduled repository identity' "$fixture/result"
