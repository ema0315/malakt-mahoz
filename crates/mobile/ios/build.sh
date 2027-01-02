#!/bin/sh
set -eu
cd "$(dirname "$0")/../../.."
case "${1:-simulator}" in
    simulator|simulator-test)
        sdk=iphonesimulator; place=ios-simulator; rust=aarch64-apple-ios-sim; least=16.0; triple=arm64-apple-ios$least-simulator; profile=dev; made=debug; speed=-Onone ;;
    device) sdk=iphoneos; place=aarch64-apple-ios; rust=aarch64-apple-ios; least=16.0; triple=arm64-apple-ios$least; profile=phone; made=phone; speed=-O ;;
    *) exit 2 ;;
esac
if [ "${1:-simulator}" = simulator-test ]; then
    least=$(cat crates/mobile/ios/least)
    triple=arm64-apple-ios$least-simulator
fi
export IPHONEOS_DEPLOYMENT_TARGET=$least
features=
if [ "${1:-simulator}" = simulator-test ]; then features=stage; fi
cargo rustc --locked --lib -p malakt-mobile --target "$rust" --profile "$profile" --features "$features" --crate-type staticlib
gh="$PWD/target/$rust/libgh.a"
flags="-isysroot $(xcrun --sdk "$sdk" --show-sdk-path) -target $triple"
(cd crates/mobile/gh && CGO_ENABLED=1 GOOS=ios GOARCH=arm64 CC=$(xcrun --sdk "$sdk" --find clang) CGO_CFLAGS=$flags CGO_LDFLAGS=$flags \
    go build -trimpath -ldflags '-s -w' -buildmode=c-archive -o "$gh" .)
out="target/$place/Malakt.app"
if [ "${1:-simulator}" = simulator-test ]; then
    out="target/$place/NavigationTests.app"
    set -- -D NAVIGATION_TEST crates/mobile/tests/NavigationTest.swift crates/mobile/tests/Stutter.swift
else
    set --
fi
mkdir -p "$out"
rm -rf "$out/ui" "$out"/*.lproj
cp crates/app/assets/icon/icon.png "$out/"
cp crates/app/assets/scenes/*.jpg crates/app/assets/fonts/*.ttf "$out/"
for size in 120:60x60@2x 180:60x60@3x 152:76x76@2x~ipad 167:83.5x83.5@2x~ipad; do
    sips -z "${size%%:*}" "${size%%:*}" crates/app/assets/icon/icon.png --out "$out/AppIcon${size#*:}.png" >/dev/null
done
version=$(sh scripts/version.sh current)
sed "s/@VERSION@/$version/; s/@BUILD@/${version##*.}/; s/@LEAST@/$least/" crates/mobile/ios/Info.plist > "$out/Info.plist"
cp -R crates/mobile/ios/*.lproj "$out/"
plutil -insert CFBundleDevelopmentRegion -string ja "$out/Info.plist"
plutil -insert CFBundleLocalizations -json '["ja","en","ko","zh-Hans","zh-Hant"]' "$out/Info.plist"
cargo run --locked -p malakt-home-icons -- ios "$out"
plutil -insert CFBundleIcons.CFBundleAlternateIcons -json "$(cat "${out%.app}.phone.json")" "$out/Info.plist"
plutil -insert 'CFBundleIcons~ipad.CFBundleAlternateIcons' -json "$(cat "${out%.app}.pad.json")" "$out/Info.plist"
if [ "$out" = "target/$place/NavigationTests.app" ]; then cp crates/app/tests/fixtures/legacy.p12 "$out"; fi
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
work="${out%.app}.intents"
rm -rf "$work" "$out/Metadata.appintents"
mkdir -p "$work"
echo '["AppIntent","AppEntity","AppEnum","AppShortcutsProvider","AppShortcutProviding","AppIntentsPackage","AnyResolverProviding","DynamicOptionsProvider","EntityQuery","Resolver","TransientEntity"]' > "$work/protocols.json"
xcrun --sdk "$sdk" swiftc -parse-as-library -module-name Malakt -whole-module-optimization "$speed" \
    -emit-const-values-path "$work/Malakt.swiftconstvalues" \
    -Xfrontend -const-gather-protocols-file -Xfrontend "$work/protocols.json" -swift-version 5 -target "$triple" \
    -sdk "$(xcrun --sdk "$sdk" --show-sdk-path)" \
    -import-objc-header crates/mobile/ios/Bridge.h crates/mobile/ios/*.swift "$@" \
    "target/$rust/$made/libmalakt_mobile.a" "$gh" -framework AppIntents -Xlinker -weak_framework -Xlinker FoundationModels -Xlinker -weak_framework -Xlinker ActivityKit -Xlinker -weak_framework -Xlinker Translation -Xlinker -weak_framework -Xlinker _Translation_SwiftUI -framework AVFoundation -framework BackgroundTasks -framework UIKit -framework PhotosUI -framework ImageIO -framework SafariServices -framework SwiftUI -framework WebKit \
    -framework MediaPlayer -framework EventKit -framework LocalAuthentication -framework UserNotifications -framework Security -framework SystemConfiguration -framework CoreFoundation \
    -liconv -lz -lc++ -lresolv -o "$out/Malakt"
ls crates/mobile/ios/*.swift > "$work/sources"
echo "$work/Malakt.swiftconstvalues" > "$work/values"
xcrun appintentsmetadataprocessor --output "$out" --module-name Malakt --binary-file "$out/Malakt" \
    --toolchain-dir "$(xcode-select -p)/Toolchains/XcodeDefault.xctoolchain" --sdk-root "$(xcrun --sdk "$sdk" --show-sdk-path)" \
    --xcode-version "$(xcodebuild -version | awk '/Build version/ { print $3 }')" --platform-family iOS --deployment-target "$least" \
    --bundle-identifier "$(/usr/libexec/PlistBuddy -c "Print :CFBundleIdentifier" "$out/Info.plist")" --target-triple "$triple" \
    --source-file-list "$work/sources" --swift-const-vals-list "$work/values" --compile-time-extraction
if ! grep -q AskBot "$out/Metadata.appintents/extract.actionsdata"; then
    echo "ショートカットのアクションがアプリに入っていません" >&2
    exit 1
fi
if xcrun otool -L "$out/Malakt" | grep libswiftWebKit | grep -v weak; then
    echo "iOS 18 にないライブラリを必須で読み込んでいます" >&2
fi
appex="$out/PlugIns/MalaktActivity.appex"
rm -rf "$out/PlugIns"
mkdir -p "$appex"
sed "s/@VERSION@/$version/; s/@BUILD@/${version##*.}/" crates/mobile/ios/activity/Info.plist > "$appex/Info.plist"
cp crates/app/assets/fonts/LINESeedJP-*.ttf "$appex/"
sips -z 60 60 crates/app/assets/icon/icon.png --out "$appex/icon.png" >/dev/null
xcrun --sdk "$sdk" swiftc -parse-as-library -application-extension -module-name MalaktActivity "$speed" -swift-version 5 \
    -target "$(echo "$triple" | sed "s/ios$least/ios17.0/")" -sdk "$(xcrun --sdk "$sdk" --show-sdk-path)" \
    crates/mobile/ios/Activity.swift crates/mobile/ios/activity/Widget.swift -Xlinker -e -Xlinker _NSExtensionMain -o "$appex/MalaktActivity"
if [ "$sdk" = iphonesimulator ]; then
    codesign --force --sign - "$appex"
    codesign --force --sign - "$out"
fi
