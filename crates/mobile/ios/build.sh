#!/bin/sh
set -eu
cd "$(dirname "$0")/../../.."
case "${1:-simulator}" in
    simulator|simulator-test)
        sdk=iphonesimulator; place=ios-simulator
        case "$(uname -m)" in
            x86_64) rust=x86_64-apple-ios; triple=x86_64-apple-ios16.0-simulator; go=amd64 ;;
            *) rust=aarch64-apple-ios-sim; triple=arm64-apple-ios16.0-simulator; go=arm64 ;;
        esac ;;
    device) sdk=iphoneos; place=aarch64-apple-ios; rust=aarch64-apple-ios; triple=arm64-apple-ios16.0; go=arm64 ;;
    *) exit 2 ;;
esac
export IPHONEOS_DEPLOYMENT_TARGET=16.0
features=
if [ "${1:-simulator}" = simulator-test ]; then features=stage; fi
cargo rustc --locked --lib -p malakt-mobile --target "$rust" --features "$features" --crate-type staticlib
gh="$PWD/target/$rust/libgh.a"
flags="-isysroot $(xcrun --sdk "$sdk" --show-sdk-path) -target $triple"
(cd crates/mobile/gh && CGO_ENABLED=1 GOOS=ios GOARCH=$go CC=$(xcrun --sdk "$sdk" --find clang) CGO_CFLAGS=$flags CGO_LDFLAGS=$flags \
    go build -trimpath -ldflags '-s -w' -buildmode=c-archive -o "$gh" .)
out="target/$place/Malakt.app"
if [ "${1:-simulator}" = simulator-test ]; then
    out="target/$place/NavigationTests.app"
    set -- -D NAVIGATION_TEST crates/mobile/tests/NavigationTest.swift
else
    set --
fi
mkdir -p "$out"
rm -rf "$out/ui"
cp crates/app/assets/icon/icon.png "$out/"
cp crates/app/assets/scenes/*.jpg crates/app/assets/fonts/*.ttf "$out/"
for size in 120:60x60@2x 180:60x60@3x 152:76x76@2x~ipad 167:83.5x83.5@2x~ipad; do
    sips -z "${size%%:*}" "${size%%:*}" crates/app/assets/icon/icon.png --out "$out/AppIcon${size#*:}.png" >/dev/null
done
cp crates/mobile/ios/Info.plist "$out"
cargo run --locked -p malakt-home-icons -- ios "$out"
plutil -insert CFBundleIcons.CFBundleAlternateIcons -json "$(cat "${out%.app}.phone.json")" "$out/Info.plist"
plutil -insert 'CFBundleIcons~ipad.CFBundleAlternateIcons' -json "$(cat "${out%.app}.pad.json")" "$out/Info.plist"
if [ "$out" = "target/$place/NavigationTests.app" ]; then cp crates/mobile/tests/fixtures/notice.html "$out"; fi
if [ "$sdk" = iphonesimulator ]; then
    entitlements="$out.entitlements"
    identifier=$(/usr/libexec/PlistBuddy -c "Print :CFBundleIdentifier" "$out/Info.plist")
    plutil -create xml1 "$entitlements"
    plutil -insert application-identifier -string "$identifier" "$entitlements"
    plutil -insert keychain-access-groups -json "[\"$identifier\"]" "$entitlements"
    set -- "$@" -Xlinker -sectcreate -Xlinker __TEXT -Xlinker __entitlements -Xlinker "$entitlements"
    if xcrun --find derq >/dev/null 2>&1; then
        xcrun derq query -f xml -i "$entitlements" -o "$entitlements.der" --raw
        set -- "$@" -Xlinker -sectcreate -Xlinker __TEXT -Xlinker __ents_der -Xlinker "$entitlements.der"
    fi
fi
xcrun --sdk "$sdk" swiftc -parse-as-library -swift-version 5 -target "$triple" \
    -sdk "$(xcrun --sdk "$sdk" --show-sdk-path)" \
    -import-objc-header crates/mobile/ios/Bridge.h crates/mobile/ios/*.swift "$@" \
    "target/$rust/debug/libmalakt_mobile.a" "$gh" -framework AVFoundation -framework BackgroundTasks -framework UIKit -framework PhotosUI -framework ImageIO -framework SafariServices -framework SwiftUI -framework WebKit \
    -framework MediaPlayer -framework EventKit -framework LocalAuthentication -framework UserNotifications -framework Security -framework SystemConfiguration -framework CoreFoundation \
    -liconv -lz -lc++ -lresolv -o "$out/Malakt"
if xcrun otool -L "$out/Malakt" | grep libswiftWebKit | grep -v weak; then
    echo "iOS 18 にないライブラリを必須で読み込んでいます" >&2
    exit 1
fi
if [ "$sdk" = iphonesimulator ]; then
    codesign --force --sign - "$out"
fi
