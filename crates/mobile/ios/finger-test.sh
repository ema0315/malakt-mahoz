#!/bin/bash
set -euo pipefail
. crates/mobile/ios/simulator.sh
project=target/Fingers.xcodeproj
mkdir -p "$project/xcshareddata/xcschemes"
plutil -convert xml1 -o "$project/project.pbxproj" crates/mobile/tests/fingers.json
cp crates/mobile/tests/fingers.xcscheme "$project/xcshareddata/xcschemes/Fingers.xcscheme"
fingers() {
  local action=$1 place=$2
  shift 2
  xcodebuild "$action" -project "$project" -scheme Fingers -destination "$place" -derivedDataPath target/fingers "$@"
}
long_chat=Fingers/FingerTest/testTheEndOfALongChatIsReachedByTheFinger
move() {
  local run now still size pid
  fingers test-without-building "id=$device" "$@" >> fingers.log &
  run=$!
  still=0
  size=
  while kill -0 "$run" 2>/dev/null; do
    sleep 5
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
      pid=$(pgrep -x Malakt | tail -1 || true)
      if [ -n "$pid" ]; then sample "$pid" 2 -mayDie 2>/dev/null | grep -A70 'com.apple.main-thread' || true; fi
      pkill -9 -x xcodebuild || true
      break
    fi
  done
  wait "$run" || passed=$?
}
if [ "${2:-}" = build ]; then
  stage "Build"
  fingers build-for-testing "generic/platform=iOS Simulator" > fingers.log || {
    tail -60 fingers.log
    exit 1
  }
  exit 0
fi
stage "Boot iOS $version"
defaults write com.apple.iphonesimulator ConnectHardwareKeyboard -bool false
xcrun simctl bootstatus "$device" -b
xcrun simctl ui "$device" appearance light
xcrun simctl uninstall "$device" "$app" || true
xcrun simctl install "$device" target/ios-simulator/Malakt.app
calm 90
stage "Move the fingers"
film=
if [ "$version" -lt 27 ]; then
  xcrun simctl io "$device" recordVideo --codec h264 --force fingers.mp4 &
  film=$!
fi
passed=0
: > fingers.log
move "-skip-testing:$long_chat"
stage "Move the fingers over a long chat"
xcrun simctl uninstall "$device" "$app"
xcrun simctl install "$device" target/ios-simulator/NavigationTests.app
move "-only-testing:$long_chat"
if [ -n "$film" ]; then
  kill -INT "$film" 2>/dev/null || true
  wait "$film" || true
fi
grep -E 'error:|FINGER|Test Case|\*\* TEST' fingers.log || tail -60 fingers.log
xcrun simctl uninstall "$device" "$app"
exit "$passed"
