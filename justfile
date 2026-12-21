default:
    @just --list

verify:
    cargo fmt --all -- --check
    cargo test --locked --workspace
    cargo clippy --locked --workspace --all-targets -- -D warnings

build-macos:
    sh tools/build-macos.sh
