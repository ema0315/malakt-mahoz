#!/bin/sh
set -eu
: > android-test.log
resume=false
for attempt in 1 2 3 4 5 6 7 8; do
    adb shell am instrument -w -e resume "$resume" -e numShards 4 -e shardIndex "$1" app.malakt.mobile.test/androidx.test.runner.AndroidJUnitRunner | tee android-last.log
    cat android-last.log >> android-test.log
    if grep -Eq '^(OK \(|FAILURES!!!)' android-last.log; then break; fi
    resume=true
done
