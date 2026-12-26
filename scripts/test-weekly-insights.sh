#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
TEST_ROOT=$(mktemp -d)
trap 'rm -rf "$TEST_ROOT"' EXIT

CALLS_FILE="${TEST_ROOT}/calls"
REMEM_PATH_FILE="${TEST_ROOT}/remem-path"
RUNTIME_PATH_FILE="${TEST_ROOT}/runtime-path"
FAKE_REFINE="${TEST_ROOT}/refine"
FAKE_REMEM="${TEST_ROOT}/.cargo/bin/remem"

mkdir -p "$(dirname "$FAKE_REMEM")"

cat > "$FAKE_REMEM" <<'EOF'
#!/usr/bin/env bash
exit 0
EOF
chmod +x "$FAKE_REMEM"

cat > "$FAKE_REFINE" <<'EOF'
#!/usr/bin/env bash
printf '%s\n' "$*" >> "$REFINE_TEST_CALLS"
if [[ "${1:-}" == "ingest-sessions" ]]; then
  command -v remem > "$REFINE_TEST_REMEM_PATH"
  printf '%s\n' "$PATH" > "$REFINE_TEST_RUNTIME_PATH"
fi
EOF
chmod +x "$FAKE_REFINE"

env \
  HOME="$TEST_ROOT" \
  PATH="/usr/bin:/bin" \
  REFINE_BIN="$FAKE_REFINE" \
  REFINE_TEST_CALLS="$CALLS_FILE" \
  REFINE_TEST_REMEM_PATH="$REMEM_PATH_FILE" \
  REFINE_TEST_RUNTIME_PATH="$RUNTIME_PATH_FILE" \
  REFINE_RUNTIME_LOCK_ACTIVE=1 \
  ANTHROPIC_API_KEY="test-only-key" \
  bash "${SCRIPT_DIR}/weekly-insights.sh" >/dev/null

resolved_remem="$(cat "$REMEM_PATH_FILE")"
case "$resolved_remem" in
  /opt/homebrew/bin/remem|/usr/local/bin/remem|"$FAKE_REMEM") ;;
  *)
    printf 'FAIL: weekly insights launchd PATH resolved Remem outside trusted Homebrew/Cargo locations\n' >&2
    exit 1
    ;;
esac

[[ "$(cat "$RUNTIME_PATH_FILE")" == "/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:${TEST_ROOT}/.cargo/bin:/usr/bin:/bin" ]] || {
  printf 'FAIL: weekly insights did not export the trusted Homebrew/Cargo PATH\n' >&2
  exit 1
}

grep -Fxq 'insights --period 7 --prescription --ingest-failed 0 --ingest-quarantined 0' "$CALLS_FILE" || {
  printf 'FAIL: weekly insights did not use an explicit 7-day delta window with a clean ingest status\n' >&2
  exit 1
}

if grep -Fxq 'insights --prescription' "$CALLS_FILE"; then
  printf 'FAIL: weekly insights silently requested a full-history report\n' >&2
  exit 1
fi

printf 'PASS weekly insights uses an explicit 7-day delta window\n'

# A weekly LLM command replaces API credentials for this job only.
COMMAND_ENV_FILE="${TEST_ROOT}/command-env"
mkdir -p "${TEST_ROOT}/.refine/bin"
printf '#!/usr/bin/env bash\ncat\n' > "${TEST_ROOT}/.refine/bin/weekly-llm"
chmod +x "${TEST_ROOT}/.refine/bin/weekly-llm"
cat > "$FAKE_REFINE" <<'EOF'
#!/usr/bin/env bash
printf '%s %s\n' "${REFINE_LLM_COMMAND:-}" "${REFINE_INGEST_CONCURRENCY:-}" > "$REFINE_TEST_COMMAND_ENV"
EOF
env -u ANTHROPIC_API_KEY -u BASE_API_KEY -u OPENAI_API_KEY \
  HOME="$TEST_ROOT" \
  PATH="/usr/bin:/bin" \
  REFINE_BIN="$FAKE_REFINE" \
  REFINE_TEST_COMMAND_ENV="$COMMAND_ENV_FILE" \
  REFINE_RUNTIME_LOCK_ACTIVE=1 \
  REFINE_LLM_ENV_FILE="${TEST_ROOT}/missing.env" \
  bash "${SCRIPT_DIR}/weekly-insights.sh" >/dev/null

[[ "$(cat "$COMMAND_ENV_FILE")" == "${TEST_ROOT}/.refine/bin/weekly-llm 4" ]] || {
  printf 'FAIL: weekly insights did not route through the weekly LLM command\n' >&2
  exit 1
}

printf 'PASS weekly insights prefers the weekly LLM command without API credentials\n'

# A partial ingest still produces the weekly report; a hard failure does not.
run_with_ingest() {
  cat > "$FAKE_REFINE" <<FAKE
#!/usr/bin/env bash
printf '%s\n' "\$*" >> "$CALLS_FILE"
if [[ "\${1:-}" == "ingest-sessions" ]]; then
  echo "$1" >&2
  exit 1
fi
FAKE
  : > "$CALLS_FILE"
  ingest_rc=0
  env HOME="$TEST_ROOT" PATH="/usr/bin:/bin" REFINE_BIN="$FAKE_REFINE" \
    REFINE_RUNTIME_LOCK_ACTIVE=1 \
    bash "${SCRIPT_DIR}/weekly-insights.sh" >/dev/null 2>&1 || ingest_rc=$?
}

run_with_ingest "Error: 摄入不完整: 瞬态失败 5, 本次相关隔离 3"
grep -Fxq 'insights --period 7 --prescription --ingest-failed 5 --ingest-quarantined 3' "$CALLS_FILE" || {
  printf 'FAIL: weekly insights skipped the report or dropped ingest counts after a partial ingest\n' >&2
  cat "$CALLS_FILE" >&2
  exit 1
}

run_with_ingest "Error: 摄入不完整（格式变化）"
grep -Fxq 'insights --period 7 --prescription --ingest-incomplete' "$CALLS_FILE" || {
  printf 'FAIL: weekly insights did not keep incomplete collection when counts were unreadable\n' >&2
  cat "$CALLS_FILE" >&2
  exit 1
}

run_with_ingest "Error: failed to load session summaries from remem"
if grep -Fq 'insights' "$CALLS_FILE"; then
  printf 'FAIL: weekly insights ran after ingest could not start\n' >&2
  exit 1
fi

printf 'PASS weekly insights tolerates partial ingest but not a failed one\n'

# Unrelated messages must never promote a hard failure or supply stale counts.
for failure in \
  "Error: failed to load /tmp/摄入不完整.log" \
  $'WARN: 摄入不完整: 瞬态失败 9, 本次相关隔离 2\nError: session read failed' \
  $'Error: 摄入不完整: 瞬态失败 9, 本次相关隔离 2\nError: session read failed'
do
  run_with_ingest "$failure"
  if [[ "$ingest_rc" -eq 0 ]] || grep -Fq 'insights' "$CALLS_FILE"; then
    printf 'FAIL: weekly insights treated a hard failure as a partial ingest\n' >&2
    exit 1
  fi
done

run_with_ingest $'WARN: 摄入不完整: 瞬态失败 9, 本次相关隔离 2\nError: 摄入不完整（格式变化）'
grep -Fxq 'insights --period 7 --prescription --ingest-incomplete' "$CALLS_FILE" || {
  printf 'FAIL: weekly insights reused counts from a previous diagnostic\n' >&2
  exit 1
}

run_with_ingest $'Error: 摄入不完整: 瞬态失败 0, 本次相关隔离 2（没有待处理会话）\nWARN: 摄入不完整: 瞬态失败 8, 本次相关隔离 5'
grep -Fxq 'insights --period 7 --prescription --ingest-failed 0 --ingest-quarantined 2' "$CALLS_FILE" || {
  printf 'FAIL: weekly insights replaced quarantine counts with a later warning\n' >&2
  exit 1
}

printf 'PASS weekly insights reads status and counts from the same terminal error\n'

python3 "${SCRIPT_DIR}/test-weekly-llm-cursor.py"
