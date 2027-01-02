#!/bin/sh
set -eu

here=$(cd "$(dirname "$0")" && pwd)
tested=${1:-}
names=$(sh "$here/stack-name.sh" --all)
refs=
heads=
for name in main $names; do
  refs="$refs +refs/heads/$name:refs/remotes/origin/$name"
  heads="$heads refs/remotes/origin/$name"
done
git fetch -q --no-tags origin $refs
shas=$(git rev-parse $heads)
set -- $shas
old=$1
shift
combined=$old
merged=

within() {
  git merge-base --is-ancestor "$1" "$2"
}
take() {
  base=$(git merge-base "$1" "$combined") || base=
  if [ "$base" = "$1" ]; then return; fi
  if [ "$base" = "$combined" ]; then
    combined=$1
    return
  fi
  git checkout -q --detach "$1"
  git -c user.name=github-actions -c user.email=github-actions@users.noreply.github.com \
    merge -q --no-edit -m "main を取り込む" "$combined"
  combined=$(git rev-parse HEAD)
  merged=1
}

stacks=
for name in $names; do
  tip=$1
  shift
  stacks="$stacks $name:$tip"
  take "$tip"
done

land=
missed=
if [ -n "$tested" ]; then
  if [ "$tested" != "$old" ] && within "$old" "$tested" && within "$tested" "$combined"; then
    land=$tested
  fi
else
  commits=$(git rev-list --topo-order --ancestry-path "$old..$combined")
  for sha in $commits; do
    passed=$(gh api -X GET "repos/$GITHUB_REPOSITORY/commits/$sha/check-runs" -f check_name=ビルドと単体テスト \
      --jq '[.check_runs[] | select(.conclusion == "success")] | length')
    if [ "$passed" -gt 0 ]; then
      land=$sha
      break
    fi
  done
fi

case "$names" in
stack-????????)
  if [ -z "$land$merged" ]; then
    echo "main に入れる、CI が通った変更はありません。"
    exit 0
  fi
  ;;
esac

bytes=$(od -An -N4 -tx1 /dev/urandom)
set -- $bytes
next=stack-$1$2$3$4
git push -q origin "$combined:refs/heads/$next"
echo "次のスタックは $next です。"

for stack in $stacks; do
  name=${stack%%:*}
  tip=${stack#*:}
  tries=0
  while :; do
    pulls=$(gh api "repos/$GITHUB_REPOSITORY/pulls?state=open&base=$name&per_page=100" --jq '.[].number')
    for number in $pulls; do
      gh api -X PATCH "repos/$GITHUB_REPOSITORY/pulls/$number" -f base="$next" --jq .number >/dev/null
    done
    if git push -q --force-with-lease="refs/heads/$name:$tip" origin ":refs/heads/$name"; then break; fi
    tries=$((tries + 1))
    if [ "$tries" -ge 5 ]; then
      echo "$name を消せませんでした。もう一度実行してください。" >&2
      exit 1
    fi
    git fetch -q --no-tags origin "+refs/heads/$name:refs/remotes/origin/$name"
    tip=$(git rev-parse "refs/remotes/origin/$name")
    take "$tip"
    git push -q origin "$combined:refs/heads/$next"
  done
done

retry() {
  for _ in 1 2 3 4 5; do
    if out=$("$@"); then
      printf '%s\n' "$out"
      return
    fi
    sleep "${MALAKT_STACK_WAIT:-3}"
  done
  return 1
}
start() {
  if ! retry gh api -X POST "repos/$GITHUB_REPOSITORY/actions/workflows/$1/dispatches" -f ref="${2:-main}" >/dev/null; then
    echo "$1 を ${2:-main} で起動できませんでした。" >&2
    missed=1
  fi
}
start_on_main() {
  for _ in 1 2 3 4 5; do
    run=$(retry gh api -X POST "repos/$GITHUB_REPOSITORY/actions/workflows/$1/dispatches" \
      -f ref=main -F return_run_details=true --jq .workflow_run_id) || break
    head=$(retry gh api "repos/$GITHUB_REPOSITORY/actions/runs/$run" --jq .head_sha) || break
    if within "$land" "$head"; then return; fi
    echo "$1 が前の main の ${head} で起動したので、起動し直します。"
    gh api -X POST "repos/$GITHUB_REPOSITORY/actions/runs/$run/cancel" >/dev/null ||
      echo "${head} の実行を取り消せませんでした。" >&2
    sleep "${MALAKT_STACK_WAIT:-3}"
  done
  echo "$1 を main の ${land} で起動できませんでした。" >&2
  missed=1
}
changed() {
  ! git diff --quiet "$old" "$land" -- "$@"
}

if [ -z "$land" ]; then
  echo "main に入れる、CI が通った変更はありません。"
else
  git push -q origin "$land:refs/heads/main"
  git log --first-parent --format='main に入れました: %s' "$old..$land"
  start_on_main ci.yml
  phone="crates/mobile crates/ai crates/core crates/link crates/screens crates/update crates/home-icons crates/words crates/caldav crates/plugins crates/reminders crates/app/assets crates/app/plugins api/generated Cargo.toml Cargo.lock rust-toolchain.toml"
  if changed $phone .github/workflows/mobile.yml; then start_on_main mobile.yml; fi
  if changed $phone .github/workflows/ios.yml; then start_on_main ios.yml; fi
fi
if [ "$combined" != "${land:-$old}" ]; then start stack-ci.yml "$next"; fi
if [ -n "$missed" ]; then exit 1; fi
