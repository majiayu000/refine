#!/usr/bin/env bash
# Run the scheduled refine jobs that a calendar slot missed.
#
# launchd skips a StartCalendarInterval slot that passes while the machine is
# off, and nothing retried a failed run: a Sunday that was missed or failed
# meant no weekly report that week. This job runs at login and hourly. For the
# daily refresh (08:00) and the weekly report (Sunday 09:00) it compares the
# latest slot with the job's success marker, and runs the job once when the
# slot passed more than a grace period ago without a success after it. The
# grace leaves the slot to the scheduled job; attempts are spaced apart so a
# failing job does not spend LLM quota every hour.
set -euo pipefail

SCRIPT_DIR=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
STATE_DIR="${REFINE_STATE_DIR:-${HOME}/.refine}"
DAILY_SCRIPT="${REFINE_CATCH_UP_DAILY_SCRIPT:-${SCRIPT_DIR}/daily-refresh.sh}"
WEEKLY_SCRIPT="${REFINE_CATCH_UP_WEEKLY_SCRIPT:-${SCRIPT_DIR}/weekly-insights.sh}"
DAILY_LOG="${REFINE_CATCH_UP_DAILY_LOG:-${HOME}/Library/Logs/refine-daily-ingest.log}"
WEEKLY_LOG="${REFINE_CATCH_UP_WEEKLY_LOG:-${HOME}/Library/Logs/refine-insights.log}"
GRACE_SECONDS="${REFINE_CATCH_UP_GRACE_SECONDS:-7200}"
RETRY_SECONDS="${REFINE_CATCH_UP_RETRY_SECONDS:-21600}"

log() {
  echo "[refine-catch-up] $(date '+%Y-%m-%d %H:%M:%S') $*"
}

# Never wait behind another refine job: it is the slot itself or a long
# backlog, and the next hourly run checks again.
# shellcheck source=scripts/runtime-job-lock.sh
source "${SCRIPT_DIR}/runtime-job-lock.sh"
if [[ "${REFINE_RUNTIME_LOCK_ACTIVE:-}" != "1" ]]; then
  rc=0
  REFINE_RUNTIME_JOB_LOCK_WAIT_SECONDS=0 \
    run_refine_runtime_job_locked /bin/bash "${SCRIPT_DIR}/catch-up.sh" "$@" || rc=$?
  if [[ "$rc" -eq 75 ]]; then
    log "SKIP: another refine job holds the runtime lock"
    exit 0
  fi
  exit "$rc"
fi

now="${REFINE_CATCH_UP_NOW:-$(date +%s)}"

# Latest local `hour`:00 at or before now; with a weekday (0 = Sunday), the
# latest such time on that weekday. mktime normalizes day arithmetic across
# month ends and DST.
latest_slot() {
  perl -MPOSIX=mktime -e '
    my ($now, $hour, $wday) = @ARGV;
    my @t = localtime($now);
    my $back = defined $wday ? ($t[6] - $wday) % 7 : 0;
    my $step = defined $wday ? 7 : 1;
    my $slot = mktime(0, 0, $hour, $t[3] - $back, $t[4], $t[5]);
    if ($slot > $now) {
      my @s = localtime($slot);
      $slot = mktime(0, 0, $hour, $s[3] - $step, $s[4], $s[5]);
    }
    print $slot;
  ' "$now" "$@"
}

# Epoch of a marker holding one UTC timestamp (2026-12-16T00:03:47Z); 0 when
# missing or malformed, so the job counts as not yet run.
marker_epoch() {
  [[ -f "$1" ]] || { echo 0; return; }
  perl -MTime::Local=timegm -ne '
    if (/^(\d{4})-(\d\d)-(\d\d)T(\d\d):(\d\d):(\d\d)(?:\.\d+)?Z\s*$/) {
      # A timestamp can match the shape above but still contain an impossible date.
      my $epoch = eval { timegm($6, $5, $4, $3, $2 - 1, $1) };
      next unless defined $epoch;
      print $epoch; $found = 1; last;
    }
    END { print 0 unless $found }
  ' "$1"
}

local_time() {
  perl -MPOSIX=strftime -e 'print strftime("%Y-%m-%d %H:%M", localtime($ARGV[0]))' "$1"
}

catch_up() {
  local name="$1" slot="$2" marker="$3" script="$4" job_log="$5"
  local attempt_file="${STATE_DIR}/catch-up-${name}.attempt"
  local last_ok last_attempt rc
  last_ok=$(marker_epoch "$marker")
  if (( last_ok >= slot )); then
    return 0
  fi
  if (( now < slot + GRACE_SECONDS )); then
    log "WAIT: ${name} slot $(local_time "$slot") is left to the scheduled run"
    return 0
  fi
  last_attempt=$(cat "$attempt_file" 2>/dev/null || echo 0)
  [[ "$last_attempt" =~ ^[0-9]+$ ]] || last_attempt=0
  if (( now - last_attempt < RETRY_SECONDS )); then
    log "WAIT: ${name} catch-up already tried at $(local_time "$last_attempt")"
    return 0
  fi
  printf '%s\n' "$now" > "$attempt_file"
  log "RUN: ${name} missed slot $(local_time "$slot"); last success $(local_time "$last_ok"); output in ${job_log}"
  rc=0
  /bin/bash "$script" >> "$job_log" 2>&1 || rc=$?
  if [[ "$rc" -eq 0 ]]; then
    log "DONE: ${name} catch-up succeeded"
  else
    log "ERROR: ${name} catch-up failed with exit code ${rc}; next try after $(local_time $((now + RETRY_SECONDS)))"
  fi
}

mkdir -p "$STATE_DIR"
catch_up daily "$(latest_slot 8)" "${STATE_DIR}/last-refresh-ok" "$DAILY_SCRIPT" "$DAILY_LOG"
catch_up weekly "$(latest_slot 9 0)" "${STATE_DIR}/last-weekly-ok" "$WEEKLY_SCRIPT" "$WEEKLY_LOG"
