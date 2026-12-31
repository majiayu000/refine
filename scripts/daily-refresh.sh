#!/usr/bin/env bash
# Daily refresh: ingest new sessions → update mirror score + advice
set -euo pipefail

SCRIPT_DIR=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
export PATH="/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:${HOME}/.cargo/bin:${PATH:-}"

# shellcheck source=scripts/runtime-job-lock.sh
source "${SCRIPT_DIR}/runtime-job-lock.sh"
if [[ "${REFINE_RUNTIME_LOCK_ACTIVE:-}" != "1" ]]; then
  run_refine_runtime_job_locked "${SCRIPT_DIR}/daily-refresh.sh" "$@"
  exit $?
fi

echo "=== $(date) ==="

FAILED_STEPS=()

# Unattended LLM work uses process credentials or the canonical secure user
# file. It does not depend on a project checkout or source ~/.zshrc.
# shellcheck source=scripts/load-llm-env.sh
source "${SCRIPT_DIR}/load-llm-env.sh"
if ! load_refine_llm_env; then
  echo "ERROR: unattended LLM credentials are unavailable; refusing to start ingest" >&2
  exit 1
fi

# shellcheck source=scripts/quota-time.sh
source "${SCRIPT_DIR}/quota-time.sh"

QUOTA_FILE="$HOME/.refine/quota_exhausted_until"
if [ -f "$QUOTA_FILE" ]; then
  UNTIL=$(cat "$QUOTA_FILE")
  NOW=$(date -u +%Y-%m-%dT%H:%M:%SZ)
  if ! UNTIL_KEY=$(quota_timestamp_sort_key "$UNTIL"); then
    echo "WARN: ignoring malformed quota marker: $QUOTA_FILE" >&2
  elif ! NOW_KEY=$(quota_timestamp_sort_key "$NOW"); then
    echo "ERROR: failed to normalize current UTC time" >&2
    exit 1
  elif [[ "$UNTIL_KEY" > "$NOW_KEY" ]]; then
    echo "LLM quota exhausted until $UNTIL — skipping refresh"
    if [[ ${#FAILED_STEPS[@]} -gt 0 ]]; then
      exit 1
    fi
    exit 0
  fi
fi

# Preflight: environment diagnostics for troubleshooting
echo "Preflight: PATH=$PATH"
echo "Preflight: refine=$(command -v refine) mirror=$(command -v mirror)"
echo "Preflight: cwd=$(pwd)"
echo "Preflight: LLM source=${REFINE_LLM_ENV_SOURCE:-none} $(refine_llm_env_status)"

# 1. Ingest a bounded set of eligible pending sessions from the sole Remem source.
echo "Step 1: ingest-sessions"
REFINE_INGEST_LATEST=${REFINE_INGEST_LATEST:-80}
if ! [[ "$REFINE_INGEST_LATEST" =~ ^[1-9][0-9]*$ ]]; then
  echo "ERROR: REFINE_INGEST_LATEST must be a positive integer" >&2
  exit 1
fi
# Size the per-run LLM budget to the batch: a session takes about 6–7 calls of
# ~8k tokens, so the library default (100 calls / 1M tokens) finishes only ~15
# of 80 sessions. Extraction runs 3-way parallel unless overridden.
export REFINE_LLM_MAX_ATTEMPTS=${REFINE_LLM_MAX_ATTEMPTS:-$((REFINE_INGEST_LATEST * 8))}
export REFINE_LLM_MAX_TOKENS=${REFINE_LLM_MAX_TOKENS:-$((REFINE_INGEST_LATEST * 100000))}
export REFINE_INGEST_CONCURRENCY=${REFINE_INGEST_CONCURRENCY:-3}
echo "Step 1: budget attempts=$REFINE_LLM_MAX_ATTEMPTS tokens=$REFINE_LLM_MAX_TOKENS concurrency=$REFINE_INGEST_CONCURRENCY"
ingest_output="$(mktemp)"
trap 'rm -f "$ingest_output"' EXIT
if refine ingest-sessions --latest "$REFINE_INGEST_LATEST" 2>&1 | tee "$ingest_output"; then
  echo "Step 1: ingest-sessions completed successfully"
else
  # Classify the terminal CLI error, not an earlier diagnostic in the same log.
  ingest_error="$(grep '^Error: ' "$ingest_output" | tail -n 1 || true)"
  case "$ingest_error" in
    "Error: 摄入不完整"|"Error: 摄入不完整:"*|"Error: 摄入不完整："*|"Error: 摄入不完整（"*) ;;
    *)
      echo "ERROR: ingest-sessions failed; refusing to refresh derived reports" >&2
      exit 1
      ;;
  esac
  echo "WARNING: ingest-sessions finished incomplete; refreshing stored observations only; coverage excludes failed/quarantined sessions" >&2
  FAILED_STEPS+=("ingest-sessions (incomplete)")
fi

# 2. Refresh local scores and advice after ingestion completes, including a
# partial batch. Its failure remains visible and prevents a success marker.
echo "Step 2: mirror score"
score_rc=0
mirror score --require-advice 2>&1 || score_rc=$?
if [ "$score_rc" -ne 0 ]; then
  echo "ERROR: Step 2 mirror score failed with exit code ${score_rc}" >&2
  FAILED_STEPS+=("mirror score")
fi

# 3. Weekly report on Sundays — generates ~/.mirror/last-weekly.md for Monday MOTD reminder.
# A missing weekly report is user-visible and must affect the final status.
DOW=$(date +%u)  # 1=Monday … 7=Sunday
if [ "$DOW" = "7" ]; then
  echo "Step 3: mirror weekly (Sunday)"
  weekly_rc=0
  mirror weekly 2>&1 || weekly_rc=$?
  if [ "$weekly_rc" -ne 0 ]; then
    echo "ERROR: Step 3 mirror weekly failed with exit code ${weekly_rc}" >&2
    FAILED_STEPS+=("mirror weekly")
  fi
fi

# The index check used to run on every database open, holding the write lock
# for a full index scan. Once a day it also compares the index with items.
echo "Step 3b: search index check"
index_rc=0
refine check-search-index 2>&1 || index_rc=$?
if [ "$index_rc" -ne 0 ]; then
  echo "ERROR: Step 3b search index check failed with exit code ${index_rc}" >&2
  FAILED_STEPS+=("search index check")
fi

echo "Step 4: wal checkpoint"
if [ -n "${REFINE_DB_PATH:-}" ]; then
  db_path="$REFINE_DB_PATH"
elif [ "$(uname -s)" = "Darwin" ]; then
  db_path="$HOME/Library/Application Support/refine/refine.db"
else
  db_path="${XDG_DATA_HOME:-$HOME/.local/share}/refine/refine.db"
fi
if command -v sqlite3 >/dev/null 2>&1 && [ -f "$db_path" ]; then
  if ! sqlite3 "$db_path" 'PRAGMA wal_checkpoint(TRUNCATE);' >/dev/null; then
    echo "WARN: WAL checkpoint failed: $db_path" >&2
  fi
else
  echo "WARN: WAL checkpoint skipped: sqlite3 or database missing" >&2
fi

echo "Done."

# This marker represents the complete scheduled refresh, not ingestion alone.
if [ ${#FAILED_STEPS[@]} -eq 0 ]; then
  state_dir="${REFINE_STATE_DIR:-${HOME}/.refine}"
  mkdir -p "$state_dir"
  date -u +%Y-%m-%dT%H:%M:%SZ > "${state_dir}/last-refresh-ok"
fi

# Propagate every user-visible failure to launchd/cron monitoring.
if [ ${#FAILED_STEPS[@]} -gt 0 ]; then
  echo "ERROR: run finished with failures: ${FAILED_STEPS[*]}" >&2
  exit 1
fi
