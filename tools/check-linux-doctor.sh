#!/bin/bash
set -euo pipefail

if [[ $(uname -s) == Linux ]]; then
    just --list
    just doctor
    status=0
    result=$(just doctor-macos 2>&1) || status=$?
    if [[ "$status" != 3 || "$result" != *"This check requires macOS."* ]]; then
        printf '%s\n' "$result" >&2
        exit 1
    fi
    printf '%s\n' "$result"
    exit 0
fi

: "${EXTBUILD_OUTPUT_DIR:?Use an extbuild scratch allocation.}"
admission="$(extbuild storage check --consumer orbstack --format json)"
registered="$(jq -er 'select(.status == "ok" and .data.exists) | .data.path' <<<"$admission")"
test "$(orb config get data_dir)" = "$registered"

docker --context orbstack build --iidfile "$EXTBUILD_OUTPUT_DIR/image" - < tools/linux-toolchain.Dockerfile
docker --context orbstack run --rm \
    --mount "type=bind,src=$PWD,dst=/review,readonly" \
    --workdir /review "$(cat "$EXTBUILD_OUTPUT_DIR/image")" bash -euc '
        just --list
        just doctor
        status=0
        result=$(just doctor-macos 2>&1) || status=$?
        if [[ "$status" != 3 || "$result" != *"This check requires macOS."* ]]; then
            printf "%s\n" "$result" >&2
            exit 1
        fi
        printf "%s\n" "$result"
    '
