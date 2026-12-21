default:
    @just --list

bootstrap: doctor
    sh tools/check-python.sh
    cargo fetch --locked

doctor:
    sh tools/doctor.sh

doctor-macos:
    sh tools/doctor.sh macos

dev:
    @sh tools/require-lane.sh 'Synthetic service startup'

dev-macos:
    @sh tools/require-lane.sh 'Mac test API'

config-check owner profile:
    uv run --locked --package scheduled-config --no-python-downloads python -B scripts/config-check.py {{quote(owner)}} --profile {{quote(profile)}}

generate:
    @sh tools/require-lane.sh 'Contract generation'

migrate:
    @sh tools/require-lane.sh 'Database migrations'

seed:
    @sh tools/require-lane.sh 'Synthetic fixtures'

format:
    cargo fmt --all -- --check

lint:
    cargo clippy --locked --workspace --all-targets -- -D warnings
    sh tools/check-native-graph.sh

test:
    cargo test --locked --workspace
    sh tools/check-python.sh
    uv run --locked --package scheduled-config --no-python-downloads python -B -m unittest discover -s tests/config
    python3 -B config/generate-examples.py --check

test-integration:
    @sh tools/require-lane.sh 'Synthetic integration suite'

test-e2e:
    @sh tools/require-lane.sh 'End-to-end suite'

test-harness:
    uv run --locked --no-python-downloads python -B tests/harness/qualify.py

test-macos: doctor-macos
    @sh tools/require-lane.sh 'Mac test cohort'

test-stalwart:
    @sh tools/require-lane.sh 'Stalwart test cohort'

test-voice:
    @sh tools/require-lane.sh 'Voice test cohort'

eval:
    @sh tools/require-lane.sh 'Evaluation fixtures'

benchmark:
    bash tools/check-rust-build.sh

verify: verify-foundation
    @sh tools/require-lane.sh 'Complete verification suite'

verify-foundation: format lint test
    uv run --locked --no-python-downloads python -B tools/check-layout.py

build:
    @sh tools/require-lane.sh 'Release artifact set'

build-rust:
    cargo build --locked --release --workspace

build-macos:
    sh tools/build-macos.sh

release-check:
    @sh tools/require-lane.sh 'Release qualification'
