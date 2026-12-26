#!/bin/bash
app=app.malakt.mobile
version=$1
least=$(cat "$(dirname "${BASH_SOURCE[0]}")/least")
parts='def parts: split(".") | map(tonumber); def fits: (split(".") | .[0:1]) == [$version] and parts >= ($least | parts);
  def held: .devices | to_entries[] | select(.key | contains(".iOS-")) | select(.key | split(".iOS-")[1] | gsub("-"; ".") | fits) | .value[];'
own() {
  [ "${RUNNER_ENVIRONMENT:-}" = self-hosted ]
}
if own; then
  name=malakt-ci-$version${MALAKT_LANE:+-$MALAKT_LANE}
  device=$(xcrun simctl list devices available -j | jq -r --arg version "$version" --arg least "$least" --arg name "$name" "$parts"'
    [held | select(.name == $name) | .udid][0] // empty')
  if [ -z "$device" ]; then
    read -r runtime kind < <(xcrun simctl list runtimes available -j | jq -er --arg version "$version" --arg least "$least" "$parts"'
      [.runtimes[] | select(.platform == "iOS" and (.version | fits))] | max_by(.version | parts)
        | .identifier + " " + ([.supportedDeviceTypes[] | select(.productFamily == "iPhone")] | reverse
          | sort_by(if .name | test(" [0-9]+e$") then 0 elif .name | test("Pro|Max|Plus|Air|SE|mini") then 2 else 1 end)
          | .[0].identifier)')
    device=$(xcrun simctl create "$name" "$kind" "$runtime")
  fi
else
  device=$(xcrun simctl list devices available -j | jq -er --arg version "$version" --arg least "$least" "$parts"'
  [held | select(.name | startswith("iPhone"))]
    | sort_by(if .name | test(" [0-9]+e$") then 0 elif .name | test("Pro|Max|Plus|Air") then 2 else 1 end)
    | .[0].udid')
fi
stage() {
  echo "$(date -u '+%T')  $*"
}
running() {
  pgrep -f "/Devices/$device/.*/Malakt.app/Malakt" | tail -1 || true
}
crashes() {
  find ~/Library/Logs/DiagnosticReports -name 'Malakt*.ips' -mmin -15 -exec grep -lF "$device" {} + 2>/dev/null | tail -1 || true
}
worst() {
  local kind
  for kind in Hitch Jump; do
    echo "$kind: $(grep -c "^$kind " "$1" || true)"
    grep "^$kind " "$1" | sort -k2,2nr | awk '{ name = $0; sub(/^[^ ]+ [0-9]+ [a-z]+ /, "", name); sub(/ \| [0-9]+ (stops|parts).*$/, "", name) } !seen[name]++' | head -80 || true
  done
}
software_keyboard() {
  defaults write com.apple.iphonesimulator DevicePreferences -dict-add "$device" '<dict><key>ConnectHardwareKeyboard</key><false/></dict>'
}
calm() {
  if [ -n "${MALAKT_BUSY:-}" ]; then return 0; fi
  local end=$((SECONDS + ${1:-240})) load idle
  while :; do
    load=$(top -l 2 -s 2 -n 6 -o cpu -stats pid,command,cpu,mem | awk '/^Processes:/ { text = "" } { text = text $0 "\n" } END { printf "%s", text }')
    idle=$(printf '%s\n' "$load" | awk '/^CPU usage:/ { print int($7) }')
    stage "Idle ${idle:-0}%"
    if ! own; then printf '%s\n' "$load" | grep -E '^(Load|PhysMem)|^[0-9]+ ' || true; fi
    if [ "${idle:-0}" -ge 50 ] || [ "$SECONDS" -ge "$end" ]; then return 0; fi
    sleep 10
  done
}
