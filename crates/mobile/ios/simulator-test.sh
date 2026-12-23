#!/bin/bash
set -euo pipefail
app=app.malakt.mobile
version=$1
phase=${2:-all}
case "$phase" in all|prepare|launch|navigation) ;; *) exit 2 ;; esac
device=${MALAKT_TEST_DEVICE:-}
if [[ -z "$device" ]]; then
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
data=
finish() {
  test -z "$data" || cp "$data"/tmp/screen-*.png . || true
  stage "Shutdown"
  xcrun simctl shutdown "$device" || true
  if [ -f navigation.log ]; then tail -100 navigation.log; fi
}
trap finish EXIT
if [[ "$phase" == prepare || "$phase" == all ]]; then
  stage "Boot iOS $version"
  xcrun simctl bootstatus "$device" -b
  stage "Install"
  xcrun simctl ui "$device" appearance light
  xcrun simctl install "$device" target/aarch64-apple-ios-sim/Malakt.app
  if [[ "$phase" == prepare ]]; then
    printf 'MALAKT_TEST_DEVICE=%s\n' "$device" >> "$GITHUB_ENV"
    trap - EXIT
    exit 0
  fi
fi
if [[ "$phase" == launch || "$phase" == all ]]; then
  stage "Launch"
  pid=$(xcrun simctl launch "$device" "$app" | awk 'END{print $NF}')
  sleep 8
  kill -0 "$pid"
  xcrun simctl io "$device" screenshot launch.png
  stage "Dark appearance"
  xcrun simctl ui "$device" appearance dark
  for _ in {1..20}; do
      sleep 2
      kill -0 "$pid"
      xcrun simctl io "$device" screenshot dark.png
      if ! cmp -s launch.png dark.png; then break; fi
  done
  if cmp -s launch.png dark.png; then exit 1; fi
  test -s launch.png
  test -s dark.png
  xcrun simctl terminate "$device" "$app"
  if [[ "$phase" == launch ]]; then
    trap - EXIT
    exit 0
  fi
fi
stage "Install navigation tests"
xcrun simctl install "$device" target/aarch64-apple-ios-sim/NavigationTests.app
for service in calendar reminders; do xcrun simctl privacy "$device" grant "$service" "$app"; done
data=$(xcrun simctl get_app_container "$device" "$app" data)
export SIMCTL_CHILD_MALAKT_NAVIGATION_RUN="$GITHUB_RUN_ID-$GITHUB_RUN_ATTEMPT"
result="$data/tmp/navigation-result.txt"
stage "Launch navigation tests"
pid=$(xcrun simctl launch --stdout="$PWD/navigation.log" --stderr="$PWD/navigation-errors.log" "$device" "$app" | awk 'END{print $NF}')
[[ "$pid" =~ ^[0-9]+$ ]]
until grep -Fsxq "Navigation test passed $SIMCTL_CHILD_MALAKT_NAVIGATION_RUN" "$result"; do
  if ! kill -0 "$pid" 2>/dev/null; then break; fi
  sleep 5
  tail -2 navigation.log || true
done
grep -Fx "Navigation test passed $SIMCTL_CHILD_MALAKT_NAVIGATION_RUN" "$result"
for screen in home menu list detail detail-2 comments status date notices stats history chat chats checked bot artifacts artifact terminal browser \
    timer pomodoro sync scene tabs lock home-dark detail-dark chat-dark settings-appearance-dark \
    pc-add pc-digits settings-pcs pc-places pc-typing pc-terminal pc-locked pc-ask pc-steps \
    settings-{appearance,general,tasks,workspaces,ai,notices,people,sync,security,keys,plugins}; do
    test -s "$data/tmp/screen-$screen.png"
done
