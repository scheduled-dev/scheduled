#!/bin/sh
set -eu

case "$(uname -s)" in
    Darwin) ;;
    *) printf '%s\n' 'The Mac build requires macOS.' >&2; exit 1 ;;
esac

: "${EXTBUILD_OUTPUT_DIR:?Select an output directory for the native build.}"
swift build --package-path apps/macos --scratch-path "$EXTBUILD_OUTPUT_DIR/swift"
