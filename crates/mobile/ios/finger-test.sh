#!/bin/bash
set -euo pipefail
. crates/mobile/ios/simulator.sh
project=target/Fingers.xcodeproj
mkdir -p "$project/xcshareddata/xcschemes"
plutil -convert xml1 -o "$project/project.pbxproj" crates/mobile/tests/fingers.json
cp crates/mobile/tests/fingers.xcscheme "$project/xcshareddata/xcschemes/Fingers.xcscheme"
stage "Boot iOS $version"
defaults write com.apple.iphonesimulator ConnectHardwareKeyboard -bool false
xcrun simctl bootstatus "$device" -b
xcrun simctl ui "$device" appearance light
xcrun simctl install "$device" target/aarch64-apple-ios-sim/Malakt.app
stage "Build"
fingers() {
  xcodebuild "$1" -project "$project" -scheme Fingers -destination "id=$device" -derivedDataPath target/fingers
}
fingers build-for-testing > fingers.log || {
  tail -60 fingers.log
  exit 1
}
stage "Move the fingers"
xcrun simctl io "$device" recordVideo --codec h264 --force fingers.mp4 &
film=$!
passed=0
fingers test-without-building > fingers.log || passed=$?
kill -INT "$film" 2>/dev/null || true
wait "$film" || true
grep -E 'error:|FINGER|Test Case|\*\* TEST' fingers.log || tail -60 fingers.log
xcrun simctl uninstall "$device" "$app"
exit "$passed"
