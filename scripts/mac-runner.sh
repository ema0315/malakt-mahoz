#!/bin/sh
set -eu

phone=${1:-}
kept=${RUNNER_TOOL_CACHE:?}/malakt
cd "${GITHUB_WORKSPACE:?}"
least=$(cat crates/mobile/ios/least)

missing=0
need() {
  echo "::error::$1"
  missing=1
}
simulators() {
  xcrun simctl list runtimes available -j 2>/dev/null |
    jq -e --arg version "$1" --arg least "$least" 'def parts: split(".") | map(tonumber);
      any(.runtimes[]; .platform == "iOS" and (.version | split(".")[0]) == $version and (.version | parts) >= ($least | parts))' >/dev/null
}

if [ "$(uname -m)" != arm64 ]; then need "Apple シリコンの Mac ではありません。"; fi
if [ "$(launchctl managername)" != Aqua ]; then
  need "ランナーがログイン中の画面で動いていません。Mac にログインし、ランナーのフォルダで ./svc.sh install と ./svc.sh start を実行してください。"
fi
if ! command -v jq >/dev/null; then need "jq がありません。brew install jq を実行してください。"; fi

xcode=
for place in "$(xcode-select -p 2>/dev/null || true)" /Applications/Xcode*.app/Contents/Developer; do
  major=$(DEVELOPER_DIR=$place xcodebuild -version 2>/dev/null | sed -n 's/^Xcode \([0-9]*\).*/\1/p')
  if [ "${major:-0}" -ge 27 ]; then
    xcode=$place
    break
  fi
done
if [ -z "$xcode" ]; then
  need "Xcode 27 がありません。App Store から入れてください。"
else
  export DEVELOPER_DIR="$xcode"
  if ! xcodebuild -checkFirstLaunchStatus >/dev/null 2>&1; then
    need "Xcode の初回の準備が終わっていません。sudo DEVELOPER_DIR='$xcode' xcodebuild -runFirstLaunch を実行してください。"
  fi
  case "$phone" in
  '' | device) ;;
  *)
    if ! simulators "$phone"; then
      need "iOS $least 以降の iOS $phone のシミュレーターがありません。Xcode の設定の Components から入れてください。"
    fi
    ;;
  esac
fi

free() {
  df -g . | awk 'NR == 2 { print $4 }'
}
if [ "$(free)" -lt 40 ]; then
  echo "空き容量が 40GB 未満なので、CI のビルドを作り直します。"
  rm -rf target
fi
if [ "$(free)" -lt 25 ]; then need "空き容量が $(free)GB です。25GB 以上空けてください。"; fi
if [ "$missing" != 0 ]; then exit 1; fi

git clean -ffdxq -e /target
rm -rf target/ios-simulator target/aarch64-apple-ios/Malakt.app target/fingers target/fingers-lane* target/phone-tests target/Fingers.xcodeproj "$kept/home"
mkdir -p "$kept/home/Downloads" "$kept/home/Library" "$kept/cargo/bin"
touch "$kept/home/.zshrc"

cat >>"$GITHUB_ENV" <<END
DEVELOPER_DIR=$xcode
MAC_HOME=$kept/home
MALAKT_FAILED_TESTS=$kept/failed-phone-tests${MALAKT_ENGLISH:+-english}
CARGO_HOME=$kept/cargo
RUSTUP_HOME=$kept/rustup
CARGO_INCREMENTAL=0
MISE_DATA_DIR=$kept/mise
MISE_CACHE_DIR=$kept/mise-cache
MISE_STATE_DIR=$kept/mise-state
MISE_CONFIG_DIR=$kept/mise-config
MISE_CEILING_PATHS=$(dirname "$GITHUB_WORKSPACE")
GOPATH=$kept/go
GOMODCACHE=$kept/go/mod
GOCACHE=$kept/go-build
END
echo "$kept/cargo/bin" >>"$GITHUB_PATH"

sh scripts/mac-awake.sh
