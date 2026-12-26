#!/usr/bin/env bash
# catch-up.sh runs a missed or failed daily/weekly job once, leaves the slot to
# the scheduled run during the grace period, spaces retries, and never waits
# behind another refine job.
set -euo pipefail

SCRIPT_DIR=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
TEST_ROOT=$(mktemp -d "${TMPDIR:-/tmp}/refine-catch-up-test.XXXXXX")
TEST_ROOT=$(cd "$TEST_ROOT" && pwd -P)
trap 'rm -rf "$TEST_ROOT"' EXIT

STATE="${TEST_ROOT}/state"
CALLS="${TEST_ROOT}/calls"
LOCK="${TEST_ROOT}/lock/runtime.lock"
mkdir -p "$STATE" "$(dirname "$LOCK")"

for job in daily weekly; do
  cat > "${TEST_ROOT}/${job}.sh" <<EOF
#!/usr/bin/env bash
echo ${job} >> "${CALLS}"
exit "\${STUB_EXIT:-1}"
EOF
done

fail() {
  echo "FAIL: $*" >&2
  exit 1
}

epoch() {
  perl -MTime::Local=timegm -e 'my @p = split /[-T:]/, $ARGV[0]; print timegm($p[5], $p[4], $p[3], $p[2], $p[1] - 1, $p[0])' "$1"
}

run_at() {
  : > "$CALLS"
  env TZ=UTC HOME="$TEST_ROOT" \
    REFINE_STATE_DIR="$STATE" \
    REFINE_RUNTIME_JOB_LOCK_FILE="$LOCK" \
    REFINE_CATCH_UP_DAILY_SCRIPT="${TEST_ROOT}/daily.sh" \
    REFINE_CATCH_UP_WEEKLY_SCRIPT="${TEST_ROOT}/weekly.sh" \
    REFINE_CATCH_UP_DAILY_LOG="${TEST_ROOT}/daily.log" \
    REFINE_CATCH_UP_WEEKLY_LOG="${TEST_ROOT}/weekly.log" \
    REFINE_CATCH_UP_NOW="$(epoch "$1")" \
    bash "${SCRIPT_DIR}/catch-up.sh" > "${TEST_ROOT}/out" 2>&1 \
    || fail "catch-up exited non-zero at $1: $(cat "${TEST_ROOT}/out")"
}

expect_calls() {
  local got
  got=$(tr '\n' ' ' < "$CALLS" | sed 's/ *$//')
  [[ "$got" == "$1" ]] || fail "at $2 expected calls [$1], got [$got]: $(cat "${TEST_ROOT}/out")"
}

reset_state() {
  rm -f "$STATE"/*
  printf '%s\n' "$1" > "${STATE}/last-refresh-ok"
  printf '%s\n' "$2" > "${STATE}/last-weekly-ok"
}

# 2026-12-13 is a Sunday. The machine starts on Monday 10:35, after both slots.
reset_state 2026-12-12T08:03:00Z 2026-12-06T09:05:00Z
run_at 2026-12-14T10:35:00
expect_calls "daily weekly" "first start after missed slots"

# Failed attempts are not retried within the retry spacing...
run_at 2026-12-14T11:35:00
expect_calls "" "one hour after a failed attempt"
# ...and are retried after it.
run_at 2026-12-14T16:40:00
expect_calls "daily weekly" "six hours after a failed attempt"

# A success after the slot settles the job.
reset_state 2026-12-14T08:03:00Z 2026-12-13T09:05:00.123Z
run_at 2026-12-14T18:00:00
expect_calls "" "both jobs succeeded after their slots"

# Within the grace period the slot belongs to the scheduled run.
reset_state 2026-12-13T08:03:00Z 2026-12-13T09:05:00Z
run_at 2026-12-14T08:30:00
expect_calls "" "daily slot still within grace"
run_at 2026-12-14T10:01:00
expect_calls "daily" "daily slot past grace"

# Before Sunday 09:00 the latest weekly slot is the previous Sunday.
reset_state 2026-12-13T08:03:00Z 2026-12-06T09:05:00Z
run_at 2026-12-13T08:59:00
expect_calls "" "Sunday before the weekly slot"

# A missing or malformed marker counts as never run.
reset_state 2026-12-14T08:03:00Z "not a time"
run_at 2026-12-14T12:00:00
expect_calls "weekly" "malformed weekly marker"

# Date-shaped but impossible marker values must not abort this job or its sibling.
reset_state 2026-02-29T08:03:00Z 2026-12-06T09:05:00Z
run_at 2026-12-14T12:00:00
expect_calls "daily weekly" "invalid daily date does not block either missed job"

reset_state 2026-12-14T08:03:00Z 2026-13-13T09:05:00Z
run_at 2026-12-14T12:00:00
expect_calls "weekly" "invalid weekly month is treated as no success"

# A valid leap-day timestamp (including fractional seconds) still settles the slot.
reset_state 2024-02-29T08:00:00.123Z 2024-02-25T09:00:00Z
run_at 2024-02-29T12:00:00
expect_calls "" "valid leap-day marker at the daily slot"

# Another refine job holding the runtime lock: skip without waiting.
reset_state 2026-12-12T08:03:00Z 2026-12-06T09:05:00Z
(
  # shellcheck source=scripts/runtime-job-lock.sh
  source "${SCRIPT_DIR}/runtime-job-lock.sh"
  REFINE_RUNTIME_JOB_LOCK_FILE="$LOCK" run_refine_runtime_job_locked sleep 5
) &
holder=$!
for _ in $(seq 1 50); do
  perl -MFcntl=:flock -e 'open(my $f, "<", $ARGV[0]) or exit 1; exit(flock($f, LOCK_EX | LOCK_NB) ? 1 : 0)' "$LOCK" && break
  sleep 0.1
done
started=$(date +%s)
run_at 2026-12-14T10:35:00
(( $(date +%s) - started < 4 )) || fail "catch-up waited behind the runtime lock"
expect_calls "" "runtime lock held"
grep -q "SKIP: another refine job holds the runtime lock" "${TEST_ROOT}/out" || fail "no skip message"
wait "$holder"

echo "catch-up tests passed"
