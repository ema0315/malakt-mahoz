#!/bin/bash
app=app.malakt.mobile
version=$1
own() {
  [ "${RUNNER_ENVIRONMENT:-}" = self-hosted ]
}
if own; then
  name=malakt-ci-$version
  device=$(xcrun simctl list devices available -j | jq -r --arg name "$name" '[.devices[][] | select(.name == $name) | .udid][0] // empty')
  if [ -z "$device" ]; then
    read -r runtime kind < <(xcrun simctl list runtimes available -j | jq -er --arg version "$version" '
      [.runtimes[] | select(.platform == "iOS" and (.version | split(".")[0]) == $version)] | last
        | .identifier + " " + ([.supportedDeviceTypes[] | select(.productFamily == "iPhone")] | reverse
          | sort_by(if .name | test(" [0-9]+e$") then 0 elif .name | test("Pro|Max|Plus|Air|SE|mini") then 2 else 1 end)
          | .[0].identifier)')
    device=$(xcrun simctl create "$name" "$kind" "$runtime")
  fi
else
  device=$(xcrun simctl list devices available -j | jq -er --argjson version "$version" '
  [.devices | to_entries[] | select(.key | contains(".iOS-"))
    | select((.key | split(".iOS-")[1] | split("-")[0] | tonumber) == $version)
    | .value[] | select(.name | startswith("iPhone"))]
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
software_keyboard() {
  defaults write com.apple.iphonesimulator DevicePreferences -dict-add "$device" '<dict><key>ConnectHardwareKeyboard</key><false/></dict>'
}
calm() {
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
