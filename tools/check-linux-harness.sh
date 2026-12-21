#!/bin/bash
set -euo pipefail

if [[ $(uname -s) == Linux ]]; then
    just test-harness
    exit 0
fi

: "${EXTBUILD_OUTPUT_DIR:?Use an extbuild scratch allocation.}"
admission=$(extbuild storage check --consumer orbstack --format json)
registered=$(jq -er 'select(.status == "ok" and .data.exists) | .data.path' <<<"$admission")
test "$(orb config get data_dir)" = "$registered"

image='docker.io/library/python:3.12.13-slim-bookworm@sha256:4766d8b510c428e595d74b9cc5bbb2fae8e26316fffb4adc89908d79aacd58a2'
docker --context orbstack run --rm --network none --read-only \
    --mount "type=bind,src=$PWD,dst=/review,readonly" \
    --mount "type=bind,src=$EXTBUILD_OUTPUT_DIR,dst=/output" \
    --workdir /review "$image" python -B tests/harness/qualify.py /output
