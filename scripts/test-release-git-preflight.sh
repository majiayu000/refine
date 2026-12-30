#!/usr/bin/env bash
# Git preflight must reject failed inspections before any build or install.
set -euo pipefail
dir=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
release=${1:-"$dir/release-local.sh"}
export REFINE_TEST_PORT=${2:-"$dir/check_port_contract.sh"}

git() {
  case "$1:$REFINE_TEST_CASE" in
    status:status-error|grep:scan-error)
      GIT_DIR=/dev/null/refine-test command git "$@" ;;
    status:dirty) printf ' M synthetic.txt\n' ;;
    grep:stale) printf 'docs/synthetic.md:1:localhost:8787\n' ;;
    status:*) return 0 ;;
    grep:*) return 1 ;;
    *) return 76 ;;
  esac
}
# The targeted literal checks all pass. Stop the release when it reaches cargo.
grep() { [[ "$1" == '-q' ]]; }
cargo() { return 42; }
bash() {
  [[ "$1" == scripts/check_port_contract.sh ]] || return 76
  "$BASH" "$REFINE_TEST_PORT"
}
export -f git grep cargo bash

expect() {
  local want=$1 scenario=$2 entry=$3 rc=0 output
  shift 3
  if [[ "$entry" == "$release" ]]; then
    set -- --skip-install --skip-tests --skip-clippy --skip-ui "$@"
  fi
  output=$(REFINE_TEST_CASE="$scenario" "$BASH" "$entry" "$@" 2>&1) || rc=$?
  if [[ "$rc" != "$want" ]]; then
    printf '%s: expected exit %s, got %s: %s\n' "$scenario" "$want" "$rc" "$output" >&2
    return 1
  fi
}

expect 42 clean "$release"
expect 1 dirty "$release"
expect 42 dirty "$release" --allow-dirty
expect 1 status-error "$release"
expect 42 status-error "$release" --allow-dirty
expect 0 clean "$REFINE_TEST_PORT"
expect 1 stale "$REFINE_TEST_PORT"
expect 128 scan-error "$REFINE_TEST_PORT"
expect 128 scan-error "$release" --allow-dirty
echo 'Release Git preflight tests passed.'
