#!/bin/bash
. crates/mobile/ios/simulator.sh
mkdir -p look
xcrun simctl bootstatus "$device" -b > /dev/null
xcrun simctl ui "$device" appearance light
xcrun simctl status_bar "$device" override --time 9:41
try() {
  name=${1:-none}
  xcrun simctl uninstall "$device" "$app" 2> /dev/null
  xcrun simctl install "$device" target/aarch64-apple-ios-sim/Malakt.app
  pid=$(SIMCTL_CHILD_TRY=$1 xcrun simctl launch --stdout="$PWD/look/$name.out" --stderr="$PWD/look/$name.err" "$device" "$app" | awk 'END{print $NF}')
  sleep 9
  xcrun simctl io "$device" screenshot "look/$name.png" 2> /dev/null
  echo "TRY $name size $(stat -f %z "look/$name.png") $(ps -o stat=,%cpu=,time= -p "$pid")"
  if [ -n "$2" ]; then
    sudo sample "$pid" 3 -mayDie -file "look/$name-$2.sample" > /dev/null 2>&1
    xcrun simctl spawn "$device" log show --last 40s --style compact --predicate 'process == "Malakt"' > "look/$name.log" 2> /dev/null
    sed -n '/Call graph/,/Thread_/p' "look/$name-$2.sample" | head -5
    grep -A60 'com.apple.main-thread' "look/$name-$2.sample" | cut -c1-220
    tail -30 "look/$name.err"
    sleep 15
    python3 .github/look/crash.py
    cp ~/Library/Logs/DiagnosticReports/Malakt*.ips look/ 2> /dev/null
  fi
  xcrun simctl terminate "$device" "$app"
}
try "" one
for part in b d g l f w k h p a c r t kh khp bdglfwkhpacrt; do try $part; done
exit 0
