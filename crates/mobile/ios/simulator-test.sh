#!/bin/bash
set -euo pipefail
. crates/mobile/ios/simulator.sh
phase=${2:-all}
case "$phase" in all|prepare|launch|navigation) ;; *) exit 2 ;; esac
device=${MALAKT_TEST_DEVICE:-$device}
data=
picture() {
  for want in "$data"/tmp/want-*; do
    test -e "$want" || continue
    name=$(basename "$want" | cut -c6-)
    xcrun simctl io "$device" screenshot "$PWD/part.png" 2>picture-errors.log || continue
    mv part.png "$data/tmp/screen-$name.png"
    rm "$want"
  done
}
finish() {
  code=$?
  if [ "$code" != 0 ] && kill -0 "${pid:-}" 2>/dev/null; then sample "$pid" 2 -mayDie 2>/dev/null | grep -A70 'com.apple.main-thread' || true; fi
  test -z "$data" || cp "$data"/tmp/screen-*.png . || true
  for made in screen-*.png; do test ! -e "$made" || sips -Z 1748 "$made" >/dev/null || true; done
  if [ "$code" != 0 ]; then
    for report in $(find ~/Library/Logs/DiagnosticReports -name 'Malakt*.ips' -mmin -15 2>/dev/null | tail -1); do head -c 9000 "$report"; echo; done
    if [ "$phase" = launch ]; then
      xcrun simctl spawn "$device" log show --last 2m --style compact --predicate 'process == "Malakt" OR eventMessage CONTAINS "app.malakt.mobile"' 2>/dev/null | grep -iE 'terminat|exit|kill|crash|fatal|watchdog|cycle' | tail -40 | cut -c1-400 || true
    fi
  fi
  if [ "$phase" = navigation ]; then
    xcrun simctl terminate "$device" "$app" 2>/dev/null || true
  else
    stage "Shutdown"
    xcrun simctl shutdown "$device" || true
  fi
  if [ -f navigation.log ]; then grep -E '^(Took|Navigation times|  [0-9.]+ )' navigation.log || true; tail -100 navigation.log; fi
  if [ -f navigation-errors.log ]; then
    grep -m5 -F '*** ' navigation-errors.log | cut -c1-600 || true
    grep -v LaunchServicesMigrator navigation-errors.log | tail -20 || true
  fi
  if [ -f picture-errors.log ]; then tail -5 picture-errors.log; fi
}
trap finish EXIT
if [[ "$phase" == prepare || "$phase" == all ]]; then
  stage "Boot iOS $version"
  defaults write com.apple.iphonesimulator ConnectHardwareKeyboard -bool false
  xcrun simctl bootstatus "$device" -b
  stage "Install"
  xcrun simctl ui "$device" appearance light
  xcrun simctl status_bar "$device" override --time 9:41
  xcrun simctl install "$device" target/ios-simulator/Malakt.app
  calm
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
xcrun simctl install "$device" target/ios-simulator/NavigationTests.app
for service in calendar reminders media-library; do xcrun simctl privacy "$device" grant "$service" "$app"; done
data=$(xcrun simctl get_app_container "$device" "$app" data)
export SIMCTL_CHILD_MALAKT_NAVIGATION_RUN="$GITHUB_RUN_ID-$GITHUB_RUN_ATTEMPT"
result="$data/tmp/navigation-result.txt"
stage "Launch navigation tests"
pid=$(xcrun simctl launch --stdout="$PWD/navigation.log" --stderr="$PWD/navigation-errors.log" "$device" "$app" | awk 'END{print $NF}')
[[ "$pid" =~ ^[0-9]+$ ]]
began=$SECONDS
until grep -Fsxq "Navigation test passed $SIMCTL_CHILD_MALAKT_NAVIGATION_RUN" "$result"; do
  if ! kill -0 "$pid" 2>/dev/null; then break; fi
  sleep 0.05
  picture
  if [ $((SECONDS - began)) -gt 1740 ]; then
    stage "Out of time"
    break
  fi
  size=$(wc -c < navigation.log)
  if [ "$size" != "${seen:-}" ]; then
    seen=$size
    moved=$SECONDS
  elif [ $((SECONDS - moved)) -gt 180 ]; then
    stage "Stuck"
    xcrun simctl io "$device" screenshot screen-stuck.png || true
    break
  fi
  if [ $((SECONDS / 5)) != "${told:-}" ]; then
    told=$((SECONDS / 5))
    tail -2 navigation.log || true
  fi
done
grep -Fx "Navigation test passed $SIMCTL_CHILD_MALAKT_NAVIGATION_RUN" "$result"
for screen in home menu list detail detail-2 comments status date notices stats history chat chats checked bot artifacts artifact terminal browser \
    timer pomodoro sync scene tabs lock home-dark detail-dark chat-dark settings-appearance-dark \
    pc-joining pc-code settings-pcs pc-places pc-typing pc-terminal pc-needs-lock pc-ask pc-steps \
    settings-{appearance,general,tasks,workspaces,ai,notices,people,sync,security,keys,plugins}; do
    test -s "$data/tmp/screen-$screen.png"
done
