#!/bin/sh
set -eu

case "$(uname -s)" in
    Darwin) ;;
    *) printf '%s\n' 'The Mac build requires macOS.' >&2; exit 3 ;;
esac

swift build --package-path apps/macos --scratch-path "${EXTBUILD_OUTPUT_DIR:-target}/swift"
