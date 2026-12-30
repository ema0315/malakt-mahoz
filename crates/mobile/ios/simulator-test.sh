#!/bin/bash
set -euo pipefail
. crates/mobile/ios/simulator.sh
phase=${2:-all}
case "$phase" in all|boot|prepare|launch|navigation) ;; *) exit 2 ;; esac
device=${MALAKT_TEST_DEVICE:-$device}
data=
printed=0
within() { perl -e 'alarm shift; exec @ARGV' "$@"; }
told() {
  lines=$(wc -l < navigation.log)
  if [ "$lines" -gt "$printed" ]; then sed -n "$((printed + 1)),${lines}p" navigation.log; fi
  printed=$lines
}
begun() { cat navigation-before.log navigation.log 2>/dev/null | grep -c '^Test ' || true; }
finish() {
  code=$?
  test -z "$data" || cp "$data"/tmp/screen-*.png . || true
  if [ -f navigation.log ]; then told || true; fi
  for log in navigation navigation-errors; do
    if [ -f "$log-before.log" ]; then
      cat "$log.log" >> "$log-before.log" || true
      mv "$log-before.log" "$log.log"
    fi
  done
  if [ "$code" != 0 ] && kill -0 "${pid:-}" 2>/dev/null; then within 30 sample "$pid" 2 -mayDie 2>/dev/null | grep -A70 'com.apple.main-thread' || true; fi
  if [ "$code" != 0 ]; then
    crashes | while IFS= read -r report; do head -c 9000 "$report"; echo; done
    if [ "$phase" = launch ]; then
      xcrun simctl spawn "$device" log show --last 2m --style compact --predicate 'process == "Malakt" OR eventMessage CONTAINS "app.malakt.mobile"' 2>/dev/null | grep -iE 'terminat|exit|kill|crash|fatal|watchdog|cycle' | tail -40 | cut -c1-400 || true
    fi
  fi
  if [ "$phase" = navigation ]; then
    within 30 xcrun simctl terminate "$device" "$app" 2>/dev/null || true
  else
    stage "Shutdown"
    xcrun simctl shutdown "$device" || true
  fi
  if [ -f navigation.log ]; then
    grep -E '^(Navigation times|  [0-9.]+ )' navigation.log || true
    worst navigation.log
  fi
  if [ -f navigation-errors.log ]; then
    grep -m5 -F '*** ' navigation-errors.log | cut -c1-600 || true
    grep -v LaunchServicesMigrator navigation-errors.log | tail -20 || true
  fi
}
fresh() {
  if own; then
    xcrun simctl shutdown "$device" 2>/dev/null || true
    xcrun simctl erase "$device"
  fi
  software_keyboard
}
if [[ "$phase" == boot ]]; then
  stage "Start iOS $version"
  fresh
  xcrun simctl boot "$device"
  exit 0
fi
trap finish EXIT
if [[ "$phase" == prepare || "$phase" == all ]]; then
  stage "Boot iOS $version"
  if [ -z "${MALAKT_BOOTED:-}" ]; then fresh; fi
  xcrun simctl bootstatus "$device" -b
  language=${MALAKT_ENGLISH:+en-US}
  language=${language:-ja-JP}
  xcrun simctl spawn "$device" defaults write -g AppleLanguages -array "$language"
  xcrun simctl spawn "$device" defaults write -g AppleLocale "${language/-/_}"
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
export SIMCTL_CHILD_MALAKT_NAVIGATION_RUN="$GITHUB_RUN_ID-$GITHUB_RUN_ATTEMPT"
export SIMCTL_CHILD_MALAKT_NAVIGATION_ONLY="${MALAKT_ONLY:-}" SIMCTL_CHILD_MALAKT_NAVIGATION_PART="${MALAKT_PART:-}"
xcrun simctl ui "$device" appearance dark
within 60 xcrun simctl uninstall "$device" "$app" || true
start() {
  export SIMCTL_CHILD_MALAKT_NAVIGATION_FROM=$1
  stage "Install navigation tests"
  within 120 xcrun simctl install "$device" target/ios-simulator/NavigationTests.app
  for service in calendar reminders media-library; do within 60 xcrun simctl privacy "$device" grant "$service" "$app"; done
  data=$(within 60 xcrun simctl get_app_container "$device" "$app" data)
  result="$data/tmp/navigation-result.txt"
  stage "Launch navigation tests"
  pid=$(within 120 xcrun simctl launch --stdout="$PWD/navigation.log" --stderr="$PWD/navigation-errors.log" "$device" "$app" | awk 'END{print $NF}')
  [[ "$pid" =~ ^[0-9]+$ ]]
  moved=$SECONDS
}
again() {
  if [ $((SECONDS - began)) -gt 1440 ]; then return 1; fi
  reached=$(begun)
  if [ "$reached" -le "$from" ] || grep -q '^Navigation times' navigation.log; then return 1; fi
  from=$reached
  within 30 xcrun simctl terminate "$device" "$app" 2>/dev/null || true
  told || true
  echo "Navigation test flaw: $(grep '^Test ' navigation.log | tail -1 | cut -c6-): $1" | tee -a navigation.log
  cp "$data"/tmp/screen-*.png . || true
  for screen in screen-flaw-[0-9]*.png; do
    if [ -f "$screen" ]; then mv "$screen" "screen-flaw-before-$from-${screen#screen-flaw-}"; fi
  done
  cat navigation.log >> navigation-before.log
  cat navigation-errors.log >> navigation-errors-before.log
  : > navigation.log
  printed=0
  whole=
  within 60 xcrun simctl uninstall "$device" "$app"
  start "$from"
}
from=0
whole=yes
rm -f navigation-before.log navigation-errors-before.log
start 0
began=$SECONDS
until grep -Fsxq "Navigation test passed $SIMCTL_CHILD_MALAKT_NAVIGATION_RUN" "$result"; do
  if ! kill -0 "$pid" 2>/dev/null; then
    if again "the app ended"; then continue; fi
    break
  fi
  sleep 1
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
    within 30 xcrun simctl io "$device" screenshot screen-stuck.png || true
    if again "stuck"; then continue; fi
    break
  fi
  if [ -z "${covered:-}" ] && grep -q ', not in front$' navigation.log; then
    covered=yes
    within 30 xcrun simctl io "$device" screenshot screen-flaw-front.png || true
  fi
  if [ $((SECONDS / 5)) != "${heard:-}" ]; then
    heard=$((SECONDS / 5))
    told || true
  fi
done
test -n "$whole"
grep -Fx "Navigation test passed $SIMCTL_CHILD_MALAKT_NAVIGATION_RUN" "$result"
