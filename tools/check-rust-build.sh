#!/bin/bash
set -eu

if [ -n "${EXTBUILD_OUTPUT_DIR:-}" ]; then
    export CARGO_TARGET_DIR="$EXTBUILD_OUTPUT_DIR/rust-target"
fi

rustc --version
sh tools/check-native-graph.sh
time -p cargo check --locked --workspace
time -p cargo check --locked --workspace
