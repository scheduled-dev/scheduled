#!/bin/sh
set -eu

host=$(uname -s)
arch=$(uname -m)
case "${1:-host}:$host" in
    host:Darwin | macos:Darwin | host:Linux) ;;
    macos:*) printf '%s\n' 'This check requires macOS.' >&2; exit 3 ;;
    host:*) printf 'Unsupported host: %s\n' "$host" >&2; exit 3 ;;
    *) printf '%s\n' 'Expected host or macos.' >&2; exit 2 ;;
esac

require() {
    if ! command -v "$1" >/dev/null 2>&1; then
        printf 'Missing tool: %s\n' "$1" >&2
        exit 3
    fi
}

printf 'Host: %s %s\n' "$host" "$arch"
for tool in rustc cargo uv just; do
    require "$tool"
    "$tool" --version
done
if [ "$host" = Darwin ]; then
    require swift
    swift --version
fi
if command -v docker >/dev/null 2>&1; then
    docker compose version
else
    printf '%s\n' 'Compose unavailable. Disposable service checks require Compose.'
fi
df -Pk .
