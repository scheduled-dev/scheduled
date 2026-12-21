#!/bin/bash
set -euo pipefail

out=${EXTBUILD_OUTPUT_DIR:-$PWD/target/contracts}
bin="$out/bin"
bash contracts/tooling/pinned-tools.sh "$bin"
"$bin/buf" lint contracts/protobuf
"$bin/protoc" --version
base="$out/baseline"
mkdir -p "$base"
if [[ $# -eq 1 ]]; then
    git archive "$1" contracts/openapi contracts/protobuf | tar -x -C "$base"
    base="$base/contracts"
else
    base=contracts
fi
"$bin/buf" breaking contracts/protobuf --against "$base/protobuf"
"$bin/oasdiff" breaking "$base/openapi/v1.json" contracts/openapi/v1.json --fail-on WARN

adverse=$(mktemp -d "$out/negative.XXXXXXXX")
cp -R "$base/protobuf" "$adverse/protobuf"
python3 -B contracts/tooling/mutate-wire.py "$base" "$adverse"

status=0
report=$("$bin/buf" breaking "$adverse/protobuf" --against "$base/protobuf" 2>&1) || status=$?
if [[ $status -eq 0 || "$report" != *"reserved"* ]]; then
    printf 'Expected a reserved-tag failure.\n%s\n' "$report" >&2
    exit 1
fi
printf '%s\n' "$report"

status=0
report=$("$bin/oasdiff" breaking "$base/openapi/v1.json" "$adverse/openapi.json" --format json --fail-on WARN 2>&1) || status=$?
if [[ $status -eq 0 || "$report" != *"request-property-enum-value-removed"* ]]; then
    printf 'Expected a request enum compatibility failure.\n%s\n' "$report" >&2
    exit 1
fi
printf '%s\n' "$report"
