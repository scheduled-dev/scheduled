#!/bin/sh
set -eu

baseline="$(cargo tree --locked -p scheduled-client --all-features --prefix none)"
combined="$(cargo tree --locked -p scheduled-client -p scheduled-postgres --all-features --prefix none)"
printf '%s\n' "$combined" | grep -F 'sqlx v' >/dev/null
changed="$(cargo tree --locked -p scheduled-client -p scheduled-postgres --features sqlx/json --invert sqlx --prefix none)"
printf '%s\n' "$changed" | grep -F 'scheduled-postgres v' >/dev/null
if printf '%s\n' "$changed" | grep -F 'scheduled-client v' >/dev/null; then
    printf '%s\n' 'Server feature changed the client graph.' >&2
    exit 1
fi
if printf '%s\n' "$baseline" | grep -E '^sqlx[- ]|^scheduled-(postgres|policy|adapters|api|connectors) ' >/dev/null; then
    printf '%s\n' 'Server dependency in the client graph.' >&2
    exit 1
fi
printf '%s\n' "$baseline"
