#!/bin/bash
set -euo pipefail

out=${EXTBUILD_OUTPUT_DIR:-$PWD/target/contracts}
bin="$out/bin"
root=$PWD
package=apps/macos/Packages/ScheduledCoreBindings
proto=(contracts/protobuf/scheduled/v1/*.proto)
bash contracts/tooling/pinned-tools.sh "$bin"

generation=$(mktemp -d "$out/generate.XXXXXXXX")
python3 -B contracts/tooling/generate-gateway.py --output "$generation/first"
python3 -B contracts/tooling/generate-gateway.py --output "$generation/second"
diff -qr "$generation/first" "$generation/second"
git diff --no-index -- "$generation/first/crates/support/scheduled-contracts/src/gateway.rs" crates/support/scheduled-contracts/src/gateway.rs
git diff --no-index -- "$generation/first/python/packages/scheduled_contracts/gateway.py" python/packages/scheduled_contracts/gateway.py
git diff --no-index -- "$generation/first/$package/Sources/ScheduledCoreBindings/Gateway.swift" "$package/Sources/ScheduledCoreBindings/Gateway.swift"

case "${1:-core}" in
    core)
        export PROTOC="$bin/protoc"
        cargo test --locked -p scheduled-contracts
        mkdir -p "$generation/python"
        "$PROTOC" -I contracts/protobuf --python_out="$generation/python" "${proto[@]}"
        export PYTHONPATH="$generation/python:$PWD/python/packages/scheduled_contracts"
        uv run --locked --package scheduled-contracts --no-python-downloads python -B tests/contracts/check_python.py
        ;;
    macos)
        if [[ $(uname -s) != Darwin ]]; then
            printf '%s\n' 'Native contract checks require macOS.' >&2
            exit 3
        fi
        export PROTOBUF_NO_PROTOC=true
        export SCHEDULED_WIRE_FIXTURES="$root/fixtures/contracts"
        swift_package="$generation/first/$package"
        cp "$package/Package.swift" "$package/Package.resolved" "$swift_package/"
        cp -R "$package/Tests" "$swift_package/"
        swift build --package-path "$swift_package" --scratch-path "$out/swift-build" --force-resolved-versions --product protoc-gen-swift
        plugin=$(swift build --package-path "$swift_package" --scratch-path "$out/swift-build" --show-bin-path)/protoc-gen-swift
        swift_sources="$swift_package/Sources/ScheduledCoreBindings"
        "$bin/protoc" -I contracts/protobuf --plugin="protoc-gen-swift=$plugin" \
            --swift_opt=Visibility=Public --swift_out="$swift_sources" "${proto[@]}"
        diff -qr "$package/Sources/ScheduledCoreBindings/scheduled" "$swift_sources/scheduled"
        swift test --package-path "$swift_package" --scratch-path "$out/swift-build" --force-resolved-versions
        ;;
    *) printf '%s\n' 'Expected core or macos.' >&2; exit 2 ;;
esac
