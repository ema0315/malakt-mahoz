#!/bin/sh
set -eu
: > android-test.log
resume=false
for attempt in 1 2 3 4 5 6 7 8; do
    adb shell am instrument -w --no-hidden-api-checks -e resume "$resume" -e numShards 8 -e shardIndex "$1" app.malakt.mobile.test/androidx.test.runner.AndroidJUnitRunner | tee android-last.log
    cat android-last.log >> android-test.log
    if grep -Eq '^(OK \(|FAILURES!!!)' android-last.log; then break; fi
    if grep -q 'System has crashed' android-last.log; then
        adb logcat -d -b crash | tail -80
        timeout 180 adb shell 'sleep 5; until am get-current-user >/dev/null 2>&1 && pm path app.malakt.mobile >/dev/null 2>&1 && am get-started-user-state 0 2>/dev/null | grep -q RUNNING_UNLOCKED; do sleep 1; done; am wait-for-broadcast-idle' || true
    fi
    resume=true
done
