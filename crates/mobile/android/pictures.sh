#!/bin/sh
files=/data/data/app.malakt.mobile/files
rooted() {
    timeout 10 adb root &&
        timeout 20 adb wait-for-device &&
        [ "$(timeout 5 adb shell id -u | tr -d '\r')" = 0 ]
}
for attempt in 1 2 3 4 5; do
    if rooted; then
        for name in $(timeout 20 adb exec-out ls "$files" | tr -d '\r' | grep '^screen-.*jpg$'); do
            picture="android-${name#screen-}"
            timeout 20 adb exec-out cat "$files/$name" > "$picture" && continue
            rm -f "$picture"
            echo "::warning::画面の画像 $name を取り出せませんでした"
        done
        exit 0
    fi
    sleep "${MALAKT_PICTURE_WAIT:-3}"
done
echo "::warning::adb root につながらず、画面の画像を取り出せませんでした"
