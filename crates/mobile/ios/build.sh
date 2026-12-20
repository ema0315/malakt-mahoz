#!/bin/sh
set -eu
cd "$(dirname "$0")/../../.."
case "${1:-simulator}" in
    simulator) sdk=iphonesimulator; rust=aarch64-apple-ios-sim; triple=arm64-apple-ios16.0-simulator ;;
    device) sdk=iphoneos; rust=aarch64-apple-ios; triple=arm64-apple-ios16.0 ;;
    *) exit 2 ;;
esac
export IPHONEOS_DEPLOYMENT_TARGET=16.0
cargo build --locked --lib -p malakt-mobile --target "$rust"
out="target/$rust/Malakt.app"
mkdir -p "$out/ui"
cp crates/mobile/ui/* crates/app/assets/icon/icon.png "$out/ui/"
cp crates/mobile/ios/Info.plist "$out"
xcrun --sdk "$sdk" swiftc -parse-as-library -swift-version 5 -target "$triple" \
    -sdk "$(xcrun --sdk "$sdk" --show-sdk-path)" \
    -import-objc-header crates/mobile/ios/Bridge.h crates/mobile/ios/Main.swift \
    "target/$rust/debug/libmalakt_mobile.a" -framework UIKit -framework WebKit \
    -framework Security -framework SystemConfiguration -framework CoreFoundation \
    -liconv -lz -lc++ -o "$out/Malakt"
if [ "$sdk" = iphonesimulator ]; then
    codesign --force --sign - "$out"
fi
