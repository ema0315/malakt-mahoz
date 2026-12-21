#!/bin/bash
set -euo pipefail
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
data=
finish() {
  test -z "$data" || cp "$data"/tmp/screen-*.png . || true
  stage "Shutdown"
  xcrun simctl shutdown "$device" || true
  if [ -f navigation.log ]; then tail -100 navigation.log; fi
}
trap finish EXIT
stage "Boot iOS $version"
xcrun simctl bootstatus "$device" -b
stage "Install"
xcrun simctl ui "$device" appearance light
xcrun simctl install "$device" target/aarch64-apple-ios-sim/Malakt.app
stage "Launch"
pid=$(xcrun simctl launch "$device" "$app" | awk 'END{print $NF}')
sleep 8
kill -0 "$pid"
xcrun simctl io "$device" screenshot launch.png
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
stage "Install navigation tests"
xcrun simctl terminate "$device" "$app"
xcrun simctl install "$device" target/aarch64-apple-ios-sim/NavigationTests.app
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
test -s "$data/tmp/screen-08-preview.png"
test -s "$data/tmp/screen-09.png"
test -s "$data/tmp/screen-13-drafts.png"
test -s "$data/tmp/screen-14-console.png"
export LC_ALL=C
sections=("$data"/tmp/screen-06-[A-Z]*.png)
test "${#sections[@]}" -eq 34
