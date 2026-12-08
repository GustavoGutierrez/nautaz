#!/usr/bin/env bash
# Nautaz CI example (spec 044-B E05): run a Gherkin suite headless against a staging URL and
# leave JUnit, CTRF, JSON and the HTML evidence reports in an output folder, also when it fails.
#
#   examples/ci/run-qa.sh SUITE [--expect-exit N]
#   examples/ci/run-qa.sh --project FILE [--expect-exit N]
#
# SUITE is a feature file name in examples/ci/features without ".feature" (smoke,
# known-failure, flaky). Spec 044-C: --project runs a versioned nautaz.project/v1 profile
# (examples/ci/nautaz.project.json: suites x viewports, concurrency, retries, evidence policy);
# its run folder QA_OUT/<project>/<runId>/ holds summary.json, ctrf-report.json, the suite
# report.html and one folder per cell. Environment:
#   NAUTAZ_BIN      nautaz binary (default: nautaz in PATH)
#   STAGING_URL     site under test; empty = start the local fixture app (examples/ci/app.py)
#   READY_PATH      path polled until it answers 2xx (default /healthz); READY_TIMEOUT seconds (60)
#   QA_OUT          output folder (default ./qa-out/SUITE)
#   QA_RETRIES      re-runs of a scenario that failed an assertion or timed out (0..3, default 0)
#   QA_LOCALE       report language en|es (default en)
#   NAUTAZ_SECRET_PASSWORD  the secret the features use (a dummy value for the fixture)
#
# Exit code: the runner's (0 pass, 1 assertion, 2 usage, 3 infrastructure, 4 timeout,
# 5 cancelled), or 0/1 with --expect-exit N (whether the runner exited N).
set -uo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
project=""
if [[ "${1:-}" == "--project" ]]; then
  project="${2:?--project needs a profile}"
  [[ -f "$project" ]] || { echo "no project profile $project" >&2; exit 2; }
  project="$(cd "$(dirname "$project")" && pwd)/$(basename "$project")"
  shift 2
  suite="project"
else
  suite="${1:?usage: run-qa.sh SUITE|--project FILE [--expect-exit N]}"
  shift
  feature="$here/features/$suite.feature"
  [[ -f "$feature" ]] || { echo "no feature $feature" >&2; exit 2; }
fi
expect_exit=""
if [[ "${1:-}" == "--expect-exit" ]]; then
  expect_exit="${2:?--expect-exit needs a code}"
fi

nautaz="${NAUTAZ_BIN:-nautaz}"
out="$(mkdir -p "${QA_OUT:-qa-out/$suite}" && cd "${QA_OUT:-qa-out/$suite}" && pwd)"
# The socket lives in a private (0700) folder: nautaz refuses group/world-writable ones.
sockdir="$(mktemp -d)"
socket="$sockdir/nautaz.sock"
ready_path="${READY_PATH:-/healthz}"
ready_timeout="${READY_TIMEOUT:-60}"
export NAUTAZ_SECRET_PASSWORD="${NAUTAZ_SECRET_PASSWORD:-fixture-password}"
# The HTML reports of --evidence land in the daemon's artifacts folder.
export NAUTAZ_ARTIFACTS="$out/artifacts"

pids=()
cleanup() {
  "$nautaz" cli shutdown --socket "$socket" --connect-timeout 1 >/dev/null 2>&1 || true
  for pid in "${pids[@]}"; do kill "$pid" 2>/dev/null || true; done
  wait 2>/dev/null || true
  rm -rf "$sockdir"
}
trap cleanup EXIT

base="${STAGING_URL:-}"
if [[ -z "$base" ]]; then
  port="${FIXTURE_PORT:-8765}"
  python3 "$here/app.py" --port "$port" --ready-delay 1 >"$out/app.log" 2>&1 &
  pids+=($!)
  base="http://127.0.0.1:$port"
fi
base="${base%/}"

# Readiness wait: the site must answer 2xx before the browser starts testing it.
echo "waiting for $base$ready_path (up to ${ready_timeout}s)"
deadline=$((SECONDS + ready_timeout))
until python3 - "$base$ready_path" <<'PY'
import sys, urllib.request
try:
    with urllib.request.urlopen(sys.argv[1], timeout=3) as r:
        sys.exit(0 if 200 <= r.status < 300 else 1)
except Exception:
    sys.exit(1)
PY
do
  if (( SECONDS >= deadline )); then
    echo "staging not ready after ${ready_timeout}s: $base$ready_path" >&2
    exit 3
  fi
  sleep 1
done

# Headless browser daemon (no display needed); logs go to a file kept as an artifact.
NAUTAZ_LOG="${NAUTAZ_LOG:-warn}" "$nautaz" serve --headless --socket "$socket" >"$out/serve.log" 2>&1 &
pids+=($!)
"$nautaz" cli capabilities --socket "$socket" --connect-timeout 30 >/dev/null || {
  echo "nautaz serve did not start; see $out/serve.log" >&2
  exit 3
}

if [[ -n "$project" ]]; then
  # The profile validates before the browser is touched (exit 2 when invalid).
  "$nautaz" gherkin --project "$project" \
    --socket "$socket" \
    --base-url "$base" \
    --artifacts-dir "$out" | tee "$out/summary.txt"
  code=${PIPESTATUS[0]}
else
"$nautaz" gherkin "$feature" \
  --socket "$socket" \
  --base-url "$base" \
  --retries "${QA_RETRIES:-0}" \
  --evidence --report-locale "${QA_LOCALE:-en}" \
  --junit "$out/junit.xml" \
  --ctrf "$out/ctrf-report.json" \
  --json-report "$out/results.json" | tee "$out/summary.txt"
code=${PIPESTATUS[0]}
fi
echo "nautaz gherkin exited $code"

if [[ -n "$expect_exit" ]]; then
  [[ "$code" == "$expect_exit" ]] && exit 0
  echo "expected exit $expect_exit, got $code" >&2
  exit 1
fi
exit "$code"
