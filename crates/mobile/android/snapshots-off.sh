#!/bin/sh
set -eu
adb root
adb wait-for-device
adb shell cmd overlay fabricate --target android --name snapshotsOff android:bool/config_disableTaskSnapshots 0x12 0xffffffff
adb shell cmd overlay enable --user 0 com.android.shell:snapshotsOff
adb shell cmd overlay lookup --user 0 android android:bool/config_disableTaskSnapshots
adb shell 'stop; setprop sys.boot_completed 0; start'
timeout 180 adb shell 'until [ "$(getprop sys.boot_completed)" = 1 ] && pm path android >/dev/null 2>&1; do sleep 1; done'
