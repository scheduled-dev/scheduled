#!/bin/bash
set -euo pipefail

rustup component add llvm-tools-preview
host=$(rustc -vV | sed -n 's/^host: //p')
llvm="$(rustc --print sysroot)/lib/rustlib/$host/bin"
profiles=(/output/profiles/*.profraw)
test -f "${profiles[0]}"
"$llvm/llvm-profdata" merge -sparse "${profiles[@]}" -o /output/authority.profdata
"$llvm/llvm-cov" export -summary-only \
    -instr-profile /output/authority.profdata \
    -object /output/target/debug/scheduled-test-enrollment \
    -ignore-filename-regex '(^/output/|/(tests|target)/|/qualification\.rs$)' \
    /output/target/debug/scheduled-test-tenant
