#!/bin/bash
app=app.malakt.mobile
version=$1
device=$(xcrun simctl list devices available -j | jq -er --argjson version "$version" '
  [.devices | to_entries[] | select(.key | contains(".iOS-"))
    | select((.key | split(".iOS-")[1] | split("-")[0] | tonumber) == $version)
    | .value[] | select(.name | startswith("iPhone"))]
    | sort_by(if .name | test(" [0-9]+e$") then 0 elif .name | test("Pro|Max|Plus|Air") then 2 else 1 end)
    | .[0].udid')
stage() {
  echo "$(date -u '+%T')  $*"
}
