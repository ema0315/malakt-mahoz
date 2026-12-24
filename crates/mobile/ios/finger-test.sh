#!/bin/bash
set -euo pipefail
. crates/mobile/ios/simulator.sh
project=target/Fingers.xcodeproj
mkdir -p "$project/xcshareddata/xcschemes"
plutil -convert xml1 -o "$project/project.pbxproj" crates/mobile/tests/fingers.json
cp crates/mobile/tests/fingers.xcscheme "$project/xcshareddata/xcschemes/Fingers.xcscheme"
fingers() {
  xcodebuild "$1" -project "$project" -scheme Fingers -destination "$2" -derivedDataPath target/fingers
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
fingers test-without-building "id=$device" > fingers.log &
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
    top -l 1 -n 8 -o cpu -stats pid,command,cpu,mem | tail -9 || true
    pid=$(pgrep -x Malakt | tail -1 || true)
    if [ -n "$pid" ]; then sample "$pid" 2 -mayDie 2>/dev/null | grep -A70 'com.apple.main-thread' || true; fi
    kill "$run" 2>/dev/null || true
    break
  fi
done
wait "$run" || passed=$?
if [ -n "$film" ]; then
  kill -INT "$film" 2>/dev/null || true
  wait "$film" || true
fi
grep -E 'error:|FINGER|Test Case|\*\* TEST' fingers.log || tail -60 fingers.log
xcrun simctl uninstall "$device" "$app"
exit "$passed"
