#!/bin/sh
set -eu
cd "$(dirname "$0")/../../.."
: "${ANDROID_HOME:?}" "${ANDROID_NDK_HOME:?}"
host=$(uname -s | tr '[:upper:]' '[:lower:]')
bin=$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/$host-x86_64/bin
kind=${1:-device}
case "$kind" in
    device | release) rust=aarch64-linux-android; abi=arm64-v8a; go=arm64; features=; profile=phone; made=phone ;;
    emulator) rust=x86_64-linux-android; abi=x86_64; go=amd64; features=stage; profile=dev; made=debug ;;
    *) exit 2 ;;
esac
target=$(echo "$rust" | tr - _)
linker=$(echo "$target" | tr '[:lower:]' '[:upper:]')
export "CC_$target=$bin/${rust}35-clang" "AR_$target=$bin/llvm-ar"
export "CARGO_TARGET_${linker}_LINKER=$bin/${rust}35-clang"
cargo rustc --locked -p malakt-mobile --lib --target "$rust" --profile "$profile" --features "$features" -- -C link-arg=-Wl,-z,max-page-size=16384
out=target/mobile-android
mkdir -p "$out/jniLibs/$abi" "$out/res/drawable" target/gh
(cd crates/mobile/gh && CGO_ENABLED=1 GOOS=android GOARCH=$go CC=$bin/${rust}35-clang \
    go build -trimpath -ldflags '-s -w -extldflags=-Wl,-z,max-page-size=16384,-soname,libgh.so' -buildmode=c-shared -o "../../../target/gh/$abi.so" .)
cp "target/gh/$abi.so" "$out/jniLibs/$abi/libgh.so"
cp crates/app/assets/icon/icon.png "$out/res/drawable/"
cargo run --locked -p malakt-home-icons -- android "$out"
"$bin/llvm-strip" -o "$out/jniLibs/$abi/libmalakt_mobile.so" "target/$rust/$made/libmalakt_mobile.so"
version=$(sh scripts/version.sh current)
if [ "$kind" = release ]; then
    gradle -p crates/mobile/android -Pabi="$abi" -PappVersion="$version" assembleRelease
    cp "$out/build/outputs/apk/release/Malakt-release-unsigned.apk" target/malakt-unsigned.apk
    exit
fi
gradle -p crates/mobile/android -Pabi="$abi" -PappVersion="$version" assembleDebug
cp "$out/build/outputs/apk/debug/Malakt-debug.apk" "target/malakt-$abi-debug.apk"
"${BUILD_TOOLS:-$ANDROID_HOME/build-tools/37.0.0}/apksigner" verify --verbose "target/malakt-$abi-debug.apk"
if [ "$abi" = arm64-v8a ]; then
    cp "target/malakt-$abi-debug.apk" target/malakt-debug.apk
fi
