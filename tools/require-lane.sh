#!/bin/sh
set -eu
printf '%s is unavailable.\n' "$1" >&2
exit 3
