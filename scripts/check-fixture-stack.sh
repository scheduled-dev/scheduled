#!/bin/bash
set -euo pipefail

lane=${1:-foundation}
coverage=${2:-off}
case "$lane" in
    foundation | tenant | enrollment | authority | four-company) ;;
    *) printf '%s\n' 'Select foundation, tenant, enrollment, authority or four-company.' >&2; exit 2 ;;
esac
if [[ "$coverage" != off && ( "$coverage" != coverage || "$lane" != authority ) ]]; then
    printf '%s\n' 'Coverage requires the authority fixture.' >&2
    exit 2
fi

out="${EXTBUILD_OUTPUT_DIR:-$PWD/target/local-stack}"
context="${SCHEDULED_FIXTURE_DOCKER_CONTEXT:-$(docker context show)}"
endpoint=$(docker context inspect "$context" --format '{{.Endpoints.docker.Host}}')
case "$endpoint" in
    unix://*) ;;
    *) printf '%s\n' 'The fixture stack requires a local Unix Docker endpoint.' >&2; exit 3 ;;
esac
if [[ "$context" == orbstack ]] && command -v extbuild >/dev/null 2>&1; then
    admission=$(extbuild storage check --consumer orbstack --format json)
    registered=$(jq -er 'select(.status == "ok" and .data.exists) | .data.path' <<<"$admission")
    test "$(orb config get data_dir)" = "$registered"
fi

umask 077
base="$HOME/.config/scheduled-dev/test"
mkdir -p "$base" "$out"
run=$(mktemp -d "$base/fixture.XXXXXXXX")
suffix=$(printf '%s' "${run##*.}" | tr '[:upper:]' '[:lower:]')
project="scheduled-fixture-$suffix"
compose=(env -i "PATH=$PATH" "HOME=$HOME" "DOCKER_CONFIG=${DOCKER_CONFIG:-$HOME/.docker}" docker --context "$context" compose --project-name "$project" --env-file "$run/env" -f infra/local/compose.yml)
cleanup() {
    if [[ -f "$run/env" ]]; then
        "${compose[@]}" --profile optional --profile probe --profile enrollment down --volumes --remove-orphans
    fi
    rm -f -- "$run/env" "$run/database_password" "$run/application_password" "$run/application_url" "$run/enrollment_password" "$run/enrollment_url" "$run/note_encryption_key"
    rmdir -- "$run"
}
trap cleanup EXIT

image='docker.io/library/rust:1.99.0-slim-bookworm@sha256:2c3a22f0a5533ea2dd5a16627bc841228151faa2d4de2644ac9987e4a2f1f2fa'
docker --context "$context" run --rm \
    --mount "type=bind,src=$PWD,dst=/review,readonly" \
    --mount "type=bind,src=$out,dst=/output" \
    --env CARGO_HOME=/output/cargo --env CARGO_TARGET_DIR=/output/target \
    --workdir /review "$image" cargo build --locked -p scheduled-api -p scheduled-connectors
if [[ "$lane" != foundation ]]; then
    case "$lane" in
        tenant | authority) tests=(-p scheduled-postgres -p scheduled-api); artifacts=(tenant scheduled-api) ;;
        enrollment | four-company) tests=(-p scheduled-api --bin scheduled-api); artifacts=(scheduled-api) ;;
    esac
    rustflags=
    build_profile=/dev/null
    if [[ "$coverage" == coverage ]]; then
        rustflags=-Cinstrument-coverage
        mkdir "$out/profiles" "$out/build-profiles"
        build_profile='/output/build-profiles/%m-%p.profraw'
    fi
    docker --context "$context" run --rm \
        --mount "type=bind,src=$PWD,dst=/review,readonly" \
        --mount "type=bind,src=$out,dst=/output" \
        --env CARGO_HOME=/output/cargo --env CARGO_TARGET_DIR=/output/target --env "RUSTFLAGS=$rustflags" \
        --env "LLVM_PROFILE_FILE=$build_profile" \
        --workdir /review "$image" \
        cargo test --locked "${tests[@]}" --no-run --message-format=json > "$out/test-build.jsonl"
    for artifact in "${artifacts[@]}"; do
        executable=$(jq -er -s --arg artifact "$artifact" '[.[]|select(.reason=="compiler-artifact" and .target.name==$artifact and .profile.test and .executable!=null)|.executable] | if length==1 then .[0] else error("Missing fixture test executable") end' "$out/test-build.jsonl")
        name=$artifact
        if [[ "$artifact" == scheduled-api ]]; then name=enrollment; fi
        cp "$out/${executable#/output/}" "$out/target/debug/scheduled-test-$name"
    done
fi

run_probe() {
    if [[ "$coverage" == coverage ]]; then
        "${compose[@]}" run --rm -T --no-deps -e 'LLVM_PROFILE_FILE=/coverage/%m-%p.profraw' \
            -v "$out/profiles:/coverage" "$@"
    else
        "${compose[@]}" run --rm -T --no-deps "$@"
    fi
}
python3 -B scripts/fixture-profile.py "$run" "$out/target/debug"
"${compose[@]}" --profile optional --profile probe --profile enrollment config --quiet
status=0
result=$("${compose[@]}" run --rm -T --no-deps api 2>&1) || status=$?
if [[ "$status" -ne 3 || "$result" != *'{"core":"unready"}'* ]]; then
    printf '%s\n' "$result" >&2
    exit 1
fi
printf '%s\n' '{"core":"unready","case":"before-store-initialization"}'

"${compose[@]}" up -d --wait --wait-timeout 90 database temporal
if [[ "$lane" != foundation ]]; then
    sql=("${compose[@]}" exec -T database psql --no-psqlrc --set ON_ERROR_STOP=1 --username scheduled_fixture --dbname scheduled)
    "${sql[@]}" < db/roles.sql
    for migration in db/migrations/*.sql; do
        { printf '%s\n' 'SET SESSION AUTHORIZATION scheduled_migrator;'; cat "$migration"; } | "${sql[@]}"
    done
    "${sql[@]}" < tests/authority/tenant-seed.sql
    "${sql[@]}" < tests/authority/actor-seed.sql
    "${sql[@]}" < tests/authority/share-seed.sql
    "${sql[@]}" < tests/authority/processor-seed.sql
    "${sql[@]}" < tests/authority/budget-seed.sql
    four_company=false
    seed_rows=11
    if [[ "$lane" == four-company ]]; then
        "${sql[@]}" < tests/authority/four-company-seed.sql
        four_company=true
        seed_rows=19
    fi
    "${compose[@]}" run --rm -T --no-deps -e "SCHEDULED_FIXTURE_FOUR_COMPANY=$four_company" \
        -e LLVM_PROFILE_FILE=/dev/null enrollment_probe /fixture/scheduled-test-enrollment \
        --ignored --nocapture --exact qualification::seed_payloads::render_encrypted_fixtures \
        | sed -n 's/^SCHEDULED_FIXTURE_SQL //p' > "$out/encrypted-fixture-seed.sql"
    test "$(wc -l < "$out/encrypted-fixture-seed.sql" | tr -d ' ')" -eq "$seed_rows"
    "${sql[@]}" < "$out/encrypted-fixture-seed.sql"
    if [[ "$lane" == tenant || "$lane" == authority ]]; then
        "${sql[@]}" < tests/authority/audit-retention.sql
        run_probe api /fixture/scheduled-test-tenant --ignored
    fi
    if [[ "$lane" != tenant ]]; then
        selectors=(--include-ignored --skip four_company --skip render_encrypted_fixtures)
        if [[ "$lane" == four-company ]]; then
            selectors=(--ignored --exact qualification::four_company::companies_keep_authority_separate)
        fi
        status=0
        run_probe enrollment_probe \
            /fixture/scheduled-test-enrollment --nocapture "${selectors[@]}" > "$out/enrollment.log" 2>&1 || status=$?
        if ! rg -q '^running [1-9][0-9]* tests?$' "$out/enrollment.log"; then
            printf '%s\n' 'The enrollment selector collected no tests.' >&2
            exit 1
        fi
        "${compose[@]}" logs --no-color database > "$out/database.log"
        if rg -q 'fixture-rejected-(message|secret)-canary|fixture-provider-stack|fixture-raw-payload' \
            "$out/enrollment.log" "$out/database.log"; then
            printf '%s\n' 'Rejected content reached a service log.' >&2
            exit 1
        fi
        cat "$out/enrollment.log"
        test "$status" -eq 0
        printf '%s\n' '{"case":"rejected-content-log-canaries","result":"absent"}'
    fi
    if [[ "$coverage" == coverage ]]; then
        docker --context "$context" run --rm \
            --mount "type=bind,src=$PWD,dst=/review,readonly" \
            --mount "type=bind,src=$out,dst=/output" \
            --env CARGO_HOME=/output/cargo --workdir /review "$image" \
            bash tools/report-linux-coverage.sh > "$out/coverage.json"
    fi
    exit 0
fi
for attempt in {1..30}; do
    if "${compose[@]}" exec -T temporal temporal operator cluster health --address 127.0.0.1:7233; then
        break
    fi
    if [[ "$attempt" -eq 30 ]]; then
        exit 3
    fi
    sleep 1
done
"${compose[@]}" run --rm -T --no-deps api
"${compose[@]}" run --rm -T --no-deps workflows
"${compose[@]}" run --rm -T --no-deps connectors

"${compose[@]}" up -d --wait --wait-timeout 60 redis qdrant objects
"${compose[@]}" run --rm -T --no-deps intelligence
"${compose[@]}" exec -T redis redis-cli ping
"${compose[@]}" stop redis qdrant objects
"${compose[@]}" run --rm -T --no-deps api
printf '%s\n' '{"case":"optional-services-unavailable","core":"ready"}'
