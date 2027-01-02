#!/usr/bin/env bash
set -euo pipefail

every=${MALAKT_TURN_SECONDS:-60}
# https://docs.github.com/en/rest/actions/workflow-runs
actions="${GITHUB_API_URL:-https://api.github.com}/repos/${GITHUB_REPOSITORY:?}/actions"

get() {
  curl -fsS -H "Authorization: Bearer ${GH_TOKEN:?}" -H "Accept: application/vnd.github+json" "$actions/$1"
}

mac_jobs() {
  local wanted=$1 status runs run jobs
  for status in queued in_progress; do
    runs=$(get "runs?status=$status&per_page=50" |
      jq -r '.workflow_runs[] | select(.path | endswith("/early.yml") | not) | .id') || return 1
    for run in $runs; do
      jobs=$(get "runs/$run/jobs?per_page=100" |
        jq -r --arg wanted "$wanted" '.jobs[]
          | select((.labels | index("self-hosted")) and (.status | test($wanted))) | .id') || return 1
      if [ -n "$jobs" ]; then echo "$jobs"; fi
    done
  done
}

wait_for_the_mac() {
  local found
  until found=$(mac_jobs '^(queued|in_progress)$') && [ -z "$found" ]; do
    sleep "$every"
  done
}

run_until_wanted() {
  local found pid waited
  set -m
  "$@" &
  pid=$!
  waited=$every
  while kill -0 "$pid" 2>/dev/null; do
    if [ "$waited" -ge "$every" ]; then
      waited=0
      if found=$(mac_jobs '^queued$') && [ -n "$found" ]; then
        kill -TERM -- "-$pid" 2>/dev/null || true
        wait "$pid" 2>/dev/null || true
        echo "ほかのジョブが手元の Mac を待っているので、ビルドを止めます。"
        echo "yielded=true" >> "${GITHUB_OUTPUT:?}"
        return 0
      fi
    fi
    sleep 1
    waited=$((waited + 1))
  done
  wait "$pid"
}

case "${1:-}" in
wait) wait_for_the_mac ;;
run)
  shift
  run_until_wanted "$@"
  ;;
*)
  echo "wait か run を渡してください。" >&2
  exit 2
  ;;
esac
