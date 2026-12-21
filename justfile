default:
    @just --list

verify:
    python3 -B tools/check-layout.py
    cargo fmt --all -- --check
    cargo test --locked --workspace
    cargo clippy --locked --workspace --all-targets -- -D warnings

build-macos:
    sh tools/build-macos.sh
