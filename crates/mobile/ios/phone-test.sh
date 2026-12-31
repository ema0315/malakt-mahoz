#!/bin/bash
set -euo pipefail
version=$1
phase=$2
lanes=${MALAKT_SIMULATORS:-1}
case "$lanes" in [1-5]) ;; *) echo "::error::シミュレーターは 1〜5 台です。"; exit 2 ;; esac
room=target/phone-tests
results=phone-results
ios=crates/mobile/ios
long_chat=testTheEndOfALongChatIsReachedByTheFinger
terminal=testTheTerminalOfAPcFollowsTheFinger
picker=testTheModelListOfAPcFollowsTheFinger
model_sheet=testTheLastEntryOfTheModelSheetIsReachedByTheFinger
usage=testTheUsageOfAPcPutsTheKeyboardAway
next_message=testTheNextMessageIsTakenByTheFinger
notice=testTheNoticeIsFlickedAwayByTheFinger
many_tasks=testScreensFollowTheFingerInTheList
many_tabs=testTheRowOfBotsRolls
long_stop=testTheChoiceFollowsTheFingerOverALongName
screens="home menu list detail detail-2 comments status date notices stats history chat chats run-failed runs bot artifacts artifact terminal browser
  timer pomodoro sync scene tabs lock home-dark detail-dark chat-dark settings-appearance-dark
  pc-joining pc-code settings-pcs pc-places pc-typing pc-terminal pc-needs-lock pc-ask pc-steps"
for page in appearance general tasks workspaces ai notices people sync security keys plugins; do screens="$screens settings-$page"; done
if command -v node >/dev/null; then node=node; else node="mise exec -- node"; fi

lane() {
  if [ "$1" = 1 ]; then export MALAKT_LANE=; else export MALAKT_LANE=$1; fi
}
each_lane() {
  local number failed=0 pids=
  for number in $(seq "$lanes"); do
    (lane "$number" && "$@") &
    pids="$pids $!"
    sleep "${MALAKT_LANE_GAP:-1}"
  done
  for number in $pids; do wait "$number" || failed=1; done
  return "$failed"
}

boot() { bash "$ios/simulator-test.sh" "$version" boot; }
prepare() { MALAKT_BUSY=1 GITHUB_ENV=/dev/null bash "$ios/simulator-test.sh" "$version" prepare; }
stop() {
  . "$ios/simulator.sh" "$version"
  xcrun simctl shutdown "$device" || true
}

measure() {
  while :; do
    top -l 2 -s 4 -n 0 | awk -v free="$(memory_pressure -Q | awk '/free percentage/ { print int($NF) }')" \
      -v swap="$(sysctl -n vm.swapusage | awk '{ print int($6) }')" \
      '/^CPU usage:/ { idle = $7 } END { print 100 - idle, 100 - free, swap }' >> "$room/load" || true
    sleep 5
  done
}
measured() {
  if [ ! -s "$room/load" ]; then return 0; fi
  echo "Mac: $(sysctl -n hw.perflevel0.physicalcpu) + $(sysctl -n hw.perflevel1.physicalcpu) コア、メモリ $(($(sysctl -n hw.memsize) / 1073741824))GB"
  awk -v lanes="$lanes" '{ cpu += $1; mem += $2; if ($1 > c) c = $1; if ($2 > m) m = $2; if ($3 > s) s = $3 }
    END { printf "シミュレーター %d 台: CPU 平均 %d%% 最大 %d%%、メモリ 平均 %d%% 最大 %d%%、スワップ 最大 %dMB\n", lanes, cpu / NR, c, mem / NR, m, s }' "$room/load"
}

unit() { printf '%s|%s|%s\n' "$1" "$2" "$3" >> "$room/units"; }
finger_units() {
  local left count=0 size name group=
  for name in $1; do unit "finger-$name" finger "$name"; done
  left=$(sed -n 's/^    func \(test[A-Za-z0-9]*\)().*/\1/p' crates/mobile/tests/FingerTest.swift)
  for name in $1; do left=$(printf '%s\n' "$left" | grep -vx "$name" || true); done
  for name in "$long_chat" "$next_message" "$terminal" "$picker" "$model_sheet" "$usage" "$notice" "$many_tasks" "$many_tabs" "$long_stop"; do
    if printf '%s\n' "$left" | grep -qx "$name"; then
      unit "finger-$name" finger "$name"
      left=$(printf '%s\n' "$left" | grep -vx "$name" || true)
    fi
  done
  size=$((($(printf '%s\n' "$left" | grep -c . || true) + lanes - 1) / lanes))
  for name in $left; do
    group="$group $name"
    count=$((count + 1))
    if [ $((count % size)) = 0 ]; then
      unit "fingers-$count" finger "${group# }"
      group=
    fi
  done
  if [ -n "$group" ]; then unit "fingers-$count" finger "${group# }"; fi
}
navigation_units() {
  local part
  for part in $(seq 0 $(($1 - 1))); do unit "navigation-$part" part "$part/$1"; done
}
plan() {
  local navigation fingers round name chosen=
  : > "$room/units"
  if [ -n "${MALAKT_ONLY:-}" ]; then
    navigation=$(printf '%s\n' "$MALAKT_ONLY" | tr ';' '\n' | grep -v '^test' | grep . || true)
    fingers=$(printf '%s\n' "$MALAKT_ONLY" | tr ';' '\n' | grep '^test' || true)
    for round in $(seq "${MALAKT_TIMES:-10}"); do
      if [ -n "$navigation" ]; then chosen="$chosen;$(printf '%s\n' "$navigation" | paste -sd ';' -)"; fi
      for name in $fingers; do unit "finger-$name-$round" finger "$name"; done
    done
    if [ -n "$chosen" ]; then unit chosen only "${chosen#;}"; fi
    return
  fi
  if [ "$phase" = first ]; then
    if [ -z "${MALAKT_ENGLISH:-}" ]; then
      if [ -s "$room/order/navigation" ]; then unit chosen only "$(cat "$room/order/navigation")"; fi
      finger_units "$(tr ';' ' ' < "$room/order/fingers" || true)"
    fi
  elif [ "$lanes" = 1 ]; then
    navigation_units 1
  else
    navigation_units $((lanes * 2))
  fi
}

keep() {
  local name=$1 kind=$2 place=$3 picture
  if [ "$kind" = finger ]; then
    cp "$place/fingers.log" "$results/$name.log" || true
    $node scripts/phone-tests.mjs record "${GITHUB_RUN_ID:-0}" fingers "$place/fingers.log"
    for picture in "$place"/finger-shots/*.png; do
      if [ -f "$picture" ]; then cp "$picture" "$results/$name-${picture##*/}"; fi
    done
    return
  fi
  cp "$place/navigation.log" "$results/$name.log" || true
  cp "$place/navigation-errors.log" "$results/$name-errors.log" || true
  $node scripts/phone-tests.mjs record "${GITHUB_RUN_ID:-0}" navigation "$place/navigation.log"
  for picture in "$place"/screen-*.png; do
    if [ ! -f "$picture" ]; then continue; fi
    case "${picture##*/}" in
    screen-flaw-* | screen-stuck*) cp "$picture" "$results/$name-${picture##*/}" ;;
    *) if [ "$kind" = part ]; then cp "$picture" "$results/"; fi ;;
    esac
  done
}
run() {
  local name=$1 kind=$2 what=$3 place=$room/$1 code=0 began=$SECONDS
  mkdir -p "$place"
  ln -sfn "$PWD/crates" "$place/crates"
  ln -sfn "$PWD/target" "$place/target"
  (
    cd "$place"
    export MALAKT_ONLY= MALAKT_PART= MALAKT_BUSY=1
    case "$kind" in
    finger) bash "$ios/finger-test.sh" "$version" $what ;;
    only) MALAKT_ONLY=$what bash "$ios/simulator-test.sh" "$version" navigation ;;
    part) MALAKT_PART=$what bash "$ios/simulator-test.sh" "$version" navigation ;;
    esac
  ) > "$place/output" 2>&1 || code=$?
  if [ "$kind" = only ] && [ -n "${MALAKT_ONLY:-}" ] && grep '^No test named' "$place/navigation.log"; then code=1; fi
  {
    echo "::group::$name: $((SECONDS - began)) 秒、結果 ${code}、開始から $((SECONDS / 60)) 分 $((SECONDS % 60)) 秒"
    cat "$place/output"
    echo "::endgroup::"
    keep "$name" "$kind" "$place" || true
  } > "$place/shown" 2>&1
  cat "$place/shown"
  if [ "$code" != 0 ]; then
    echo "$name" >> "$room/failed"
    echo "::error::$name が落ちました。"
  fi
}
work() {
  local name kind what
  while IFS='|' read -r name kind what; do
    if mkdir "$room/taken/$name" 2>/dev/null; then run "$name" "$kind" "$what" < /dev/null; fi
  done < "$room/units"
}

case "$phase" in
boot) each_lane boot ;;
prepare)
  rm -rf "$room" "$results"
  mkdir -p "$room/order" "$room/taken" "$results"
  each_lane prepare
  . "$ios/simulator.sh" "$version"
  calm
  bash "$ios/simulator-test.sh" "$version" launch
  mv launch.png dark.png "$results/"
  $node scripts/phone-tests.mjs first "$room/order"
  ;;
first | rest)
  plan
  rm -f "$room/failed" "$room/load"
  cut -d '|' -f 1 "$room/units"
  measuring=
  trap 'if [ -n "$measuring" ]; then kill "$measuring" 2>/dev/null || true; fi' EXIT
  if command -v memory_pressure >/dev/null; then
    measure > /dev/null 2>&1 &
    measuring=$!
  fi
  broken=0
  each_lane work || broken=1
  measured
  echo "テスト: $((SECONDS / 60)) 分 $((SECONDS % 60)) 秒"
  if [ "$broken" = 1 ] || [ -s "$room/failed" ]; then exit 1; fi
  if grep -q '|part|' "$room/units"; then
    missing=
    for screen in $screens; do
      if [ ! -s "$results/screen-$screen.png" ]; then missing="$missing $screen"; fi
    done
    if [ -n "$missing" ]; then
      echo "::error::画面の画像がありません:$missing"
      exit 1
    fi
  fi
  ;;
pictures)
  find "$results" -name '*.png' -print0 | xargs -0 -n 8 -P 4 sips -s format jpeg -s formatOptions 85 --out "$results" >/dev/null
  find "$results" -name '*.png' -exec rm {} +
  ;;
stop) each_lane stop ;;
*) exit 2 ;;
esac
