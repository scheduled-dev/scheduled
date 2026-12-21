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
    bash scripts/check-fixture-stack.sh

dev-macos:
    @sh tools/require-lane.sh 'Mac test API'

config-check owner profile:
    uv run --locked --package scheduled-config --no-python-downloads python -B scripts/config-check.py {{quote(owner)}} --profile {{quote(profile)}}

generate:
    uv run --locked --no-python-downloads python -B contracts/tooling/generate-gateway.py
    uv run --locked --no-python-downloads python -B config/generate-examples.py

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

test-integration lane='foundation':
    bash scripts/check-fixture-stack.sh {{quote(lane)}}

test-e2e:
    bash scripts/check-fixture-stack.sh four-company

test-authority-coverage:
    bash scripts/check-fixture-stack.sh authority coverage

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

verify lane='core':
    uv run --locked --no-python-downloads python -B tools/verify.py run {{quote(lane)}}

inventory:
    uv run --locked --all-packages --no-python-downloads python -B tools/inventory.py

verify-foundation: format lint test
    uv run --locked --no-python-downloads python -B tools/check-layout.py
    python3 -B -m unittest discover -s tests/verification

build:
    @sh tools/require-lane.sh 'Release artifact set'

build-rust:
    cargo build --locked --release --workspace

build-macos:
    sh tools/build-macos.sh

check-receipts core='' native='' linux='':
    uv run --locked --no-python-downloads python -B tools/verify.py check {{quote(core)}} {{quote(native)}} {{quote(linux)}}

release-check core='' native='' linux='': (check-receipts core native linux)
    @sh tools/require-lane.sh 'Release qualification'
