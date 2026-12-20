#!/bin/sh
set -eu
cd "$(dirname "$0")/../../.."
: "${ANDROID_HOME:?}" "${ANDROID_NDK_HOME:?}"
tools=${BUILD_TOOLS:-$ANDROID_HOME/build-tools/35.0.0}
platform=${ANDROID_JAR:-$ANDROID_HOME/platforms/android-35/android.jar}
host=$(uname -s | tr '[:upper:]' '[:lower:]')
bin=$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/$host-x86_64/bin
export CC_aarch64_linux_android=$bin/aarch64-linux-android26-clang
export AR_aarch64_linux_android=$bin/llvm-ar
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER=$CC_aarch64_linux_android
cargo rustc --locked -p malakt-mobile --lib --target aarch64-linux-android -- -C link-arg=-Wl,-z,max-page-size=16384
out=$(mktemp -d "$PWD/target/mobile.XXXXXX")
mkdir -p "$out/classes" "$out/lib/arm64-v8a" "$out/res/drawable" "$out/assets"
cp crates/mobile/ui/* crates/app/assets/icon/icon.png "$out/assets/"
cp crates/app/assets/icon/icon.png "$out/res/drawable/"
"$bin/llvm-strip" -o "$out/lib/arm64-v8a/libmalakt_mobile.so" target/aarch64-linux-android/debug/libmalakt_mobile.so
"$tools/aapt2" compile --dir "$out/res" -o "$out/res.zip"
"$tools/aapt2" link -I "$platform" --manifest crates/mobile/android/AndroidManifest.xml -A "$out/assets" -o "$out/app.apk" "$out/res.zip"
"${JAVAC:-javac}" -encoding UTF-8 -source 8 -target 8 -bootclasspath "$platform:$tools/core-lambda-stubs.jar" -d "$out/classes" crates/mobile/android/Main.java
"$tools/d8" --lib "$platform" --min-api 26 --output "$out" "$out"/classes/app/malakt/mobile/*.class
(cd "$out" && zip -q app.apk classes.dex lib/arm64-v8a/libmalakt_mobile.so)
"$tools/zipalign" -p 4 "$out/app.apk" "$out/aligned.apk"
key=target/mobile-debug.p12
if [ ! -f "$key" ]; then
    keytool -genkeypair -storetype PKCS12 -keystore "$key" -storepass android -alias debug -keyalg RSA -keysize 3072 -validity 3650 -dname "CN=Debug"
fi
"$tools/apksigner" sign --ks "$key" --ks-pass pass:android --out target/malakt-debug.apk "$out/aligned.apk"
"$tools/apksigner" verify --verbose target/malakt-debug.apk
