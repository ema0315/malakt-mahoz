#!/bin/bash
set -euo pipefail
. crates/mobile/ios/simulator.sh
if [ "${2:-}" = build ]; then
  if [ -n "${MALAKT_ENGLISH:-}" ]; then exit 0; fi
  project=target/Fingers.xcodeproj
  mkdir -p "$project/xcshareddata/xcschemes"
  plutil -convert xml1 -o "$project/project.pbxproj" crates/mobile/tests/fingers.json
  cp crates/mobile/tests/fingers.xcscheme "$project/xcshareddata/xcschemes/Fingers.xcscheme"
  stage "Build"
  xcodebuild build-for-testing -project "$project" -scheme Fingers -destination "generic/platform=iOS Simulator" -derivedDataPath target/fingers > fingers.log || {
    grep 'error:' fingers.log | sort -u || true
    tail -60 fingers.log
    exit 1
  }
  exit 0
fi
built=Malakt.app
only=()
for name in "${@:2}"; do
  case "$name" in testTheEndOfALongChatIsReachedByTheFinger | testTheNextMessageIsTakenByTheFinger | testTheTerminalOfAPcFollowsTheFinger | testTheModelListOfAPcFollowsTheFinger | testTheLastEntryOfTheModelSheetIsReachedByTheFinger | testTheUsageOfAPcPutsTheKeyboardAway | testTheNoticeIsFlickedAwayByTheFinger) built=NavigationTests.app ;; esac
  only+=("-only-testing:Fingers/FingerTest/$name")
done
told() {
  lines=$(wc -l < fingers.log)
  if [ "$lines" -gt "$printed" ]; then
    sed -n "$((printed + 1)),${lines}p" fingers.log | grep -E 'error:|FINGER|Test Case|\*\* TEST' || true
  fi
  printed=$lines
}
passed=0
printed=0
: > fingers.log
stage "Boot iOS $version"
software_keyboard
xcrun simctl bootstatus "$device" -b
xcrun simctl ui "$device" appearance light
xcrun simctl uninstall "$device" "$app" || true
xcrun simctl keychain "$device" reset
xcrun simctl install "$device" "target/ios-simulator/$built"
calm 90
stage "Move the fingers: ${*:2}"
rm -rf finger-shots
mkdir finger-shots
export TEST_RUNNER_MALAKT_SHOTS="$PWD/finger-shots"
xcodebuild test-without-building -xctestrun "$(ls target/fingers/Build/Products/*.xctestrun)" -destination "id=$device" \
  -derivedDataPath "target/fingers-lane${MALAKT_LANE:-}" "${only[@]}" >> fingers.log &
run=$!
still=0
size=
while kill -0 "$run" 2>/dev/null; do
  sleep 5
  told
  now=$(wc -c < fingers.log)
  if [ "$now" != "$size" ]; then
    size=$now
    still=0
    continue
  fi
  still=$((still + 5))
  if [ "$still" -ge 150 ]; then
    stage "Stuck"
    uptime
    pid=$(running)
    if [ -n "$pid" ]; then sample "$pid" 2 -mayDie 2>/dev/null | grep -A70 'com.apple.main-thread' || true; fi
    pkill -9 -P "$run" -x xcodebuild || kill -9 "$run" || true
    break
  fi
done
wait "$run" || passed=$?
told
data=$(xcrun simctl get_app_container "$device" "$app" data || true)
if [ -s "$data/tmp/fingers.txt" ]; then worst "$data/tmp/fingers.txt"; fi
if [ "$passed" != 0 ] && [ -s "$data/tmp/touches.txt" ]; then tail -60 "$data/tmp/touches.txt"; fi
if ! grep -q 'Test Case' fingers.log; then tail -60 fingers.log; fi
xcrun simctl uninstall "$device" "$app" || true
exit "$passed"
