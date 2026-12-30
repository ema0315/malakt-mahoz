#!/usr/bin/env bash
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
trap 'rm -rf "${work}"' EXIT
stable='^v[0-9]+\.[0-9]+\.[0-9]{8}$'

gh api --paginate "repos/${GITHUB_REPOSITORY}/releases?per_page=100" \
  --jq '.[] | select(.draft | not) | [.tag_name, .target_commitish, ([.assets[].name] | join(" "))] | @tsv' |
  tr -d '\r' > "$work/releases"

newest=$(cut -f1 "$work/releases" | grep -E "$stable" | sort -t. -k3,3n | tail -n 1)
checked="$work/check/malakt-mahoz-${newest}-windows-x86_64.zip"
gh release download "$newest" -p "$(basename "$checked")" -D "$work/check"
bash "$here/msi.sh" "$checked" 1.0.20261201 "$work/check/old.msi"
bash "$here/msi.sh" "$checked" 1.0.20261202 "$work/check/new.msi"
pwsh -NoProfile -File "$(cygpath -w "$here/msi-check.ps1")" \
  -Zip "$(cygpath -w "$checked")" \
  -Old "$(cygpath -w "$work/check/old.msi")" \
  -New "$(cygpath -w "$work/check/new.msi")"

failed=
while IFS=$'\t' read -r tag commit assets; do
  for zip in $assets; do
    case "$zip" in
    malakt-mahoz*-windows-x86_64.zip) ;;
    *) continue ;;
    esac
    msi=${zip%.zip}.msi
    case " $assets " in *" $msi "*) continue ;; esac
    if [[ $tag =~ $stable ]]; then
      version=${tag#v}
    else
      case "$tag" in early-*) commit=${tag#early-} ;; esac
      version=$(git tag --merged "$commit" | grep -E "$stable" | sort -t. -k3,3n | tail -n 1) || version=
      version=${version#v}
    fi
    dir="$work/$tag"
    if ! { gh release download "$tag" -p "$zip" -D "$dir" && bash "$here/msi.sh" "$dir/$zip" "$version"; }; then
      failed="${failed} ${tag}"
      continue
    fi
    (cd "$dir" && sum=$(sha256sum "$msi") && printf '%s  %s\n' "${sum%% *}" "$msi" > "$msi.sha256")
    if [ "${UPLOAD:-false}" = true ]; then
      gh release upload "$tag" "$dir/$msi" "$dir/$msi.sha256" --clobber || failed="${failed} ${tag}"
    else
      echo "${tag}: ${msi}"
    fi
  done
done < "$work/releases"

if [ -n "$failed" ]; then
  echo "::error::msi を用意できなかったリリース:${failed}"
  exit 1
fi
