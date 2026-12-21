#!/bin/bash
set -euo pipefail

: "${EXTBUILD_OUTPUT_DIR:?Use an extbuild scratch allocation.}"
admission="$(extbuild storage check --consumer orbstack --format json)"
registered="$(jq -er 'select(.status == "ok" and .data.exists) | .data.path' <<<"$admission")"
test "$(orb config get data_dir)" = "$registered"

image='docker.io/library/rust:1.99.0-slim-bookworm@sha256:2c3a22f0a5533ea2dd5a16627bc841228151faa2d4de2644ac9987e4a2f1f2fa'
docker --context orbstack run --rm \
    --mount "type=bind,src=$PWD,dst=/review,readonly" \
    --mount "type=bind,src=$EXTBUILD_OUTPUT_DIR,dst=/output" \
    --env CARGO_HOME=/output/cargo --env CARGO_TARGET_DIR=/output/target \
    --workdir /review "$image" bash tools/check-rust-build.sh
