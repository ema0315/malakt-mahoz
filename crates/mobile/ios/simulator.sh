#!/bin/bash
app=app.malakt.mobile
version=$1
device=$(xcrun simctl list devices available -j | jq -er --argjson version "$version" '
  [.devices | to_entries[] | select(.key | contains(".iOS-"))
    | select((.key | split(".iOS-")[1] | split("-")[0] | tonumber) == $version)
    | .value[] | select(.name | startswith("iPhone"))]
    | sort_by(if .name | test(" [0-9]+e$") then 0 elif .name | test("Pro|Max|Plus|Air") then 2 else 1 end)
    | .[0].udid')
stage() {
  echo "$(date -u '+%T')  $*"
}
calm() {
  local end=$((SECONDS + ${1:-240})) load idle
  while :; do
    load=$(top -l 2 -s 2 -n 6 -o cpu -stats pid,command,cpu,mem | awk '/^Processes:/ { text = "" } { text = text $0 "\n" } END { printf "%s", text }')
    idle=$(printf '%s\n' "$load" | awk '/^CPU usage:/ { print int($7) }')
    stage "Idle ${idle:-0}%"
    printf '%s\n' "$load" | grep -E '^(Load|PhysMem)|^[0-9]+ ' || true
    if [ "${idle:-0}" -ge 50 ] || [ "$SECONDS" -ge "$end" ]; then return 0; fi
    sleep 10
  done
}
