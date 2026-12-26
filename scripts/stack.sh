#!/bin/sh
set -eu

here=$(cd "$(dirname "$0")" && pwd)
number=${1:?プルリクエストの番号を渡してください}
kind=${2:-}
case "$kind" in
機能 | 改善 | 修正) ;;
*)
  echo "番号のあとに「機能」「改善」「修正」のどれかを付けてください。前のバージョンに戻したときに DB などの保存したデータに影響がある変更は「機能」、影響がない追加や変更は「改善」、影響がない不具合の直しは「修正」です。" >&2
  exit 1
  ;;
esac
repo=${MALAKT_REPO:-$(git remote get-url origin | sed -E 's#\.git$##; s#^.*[/:]([^/:]+/[^/:]+)$#\1#')}
pull="repos/$repo/pulls/$number"
branch=$(git branch --show-current)
if [ "$(gh api "$pull" --jq .head.ref)" != "$branch" ]; then
  echo "プルリクエスト $number のブランチを開いてから実行してください。" >&2
  exit 1
fi
gh api -X PUT "repos/$repo/issues/$number/labels" -f "labels[]=$kind" --jq '.[].name' >/dev/null

tries=0
while [ "$tries" -lt 5 ]; do
  tries=$((tries + 1))
  stack=$(sh "$here/stack-name.sh")
  git fetch -q origin +refs/heads/main:refs/remotes/origin/main "+refs/heads/$stack:refs/remotes/origin/$stack"
  method=squash
  behind=
  if ! git merge-base --is-ancestor origin/main "origin/$stack"; then
    method=merge
    behind=origin/main
  fi
  if ! git merge --no-edit -m "スタックを取り込む" "origin/$stack" ||
    { [ -n "$behind" ] && ! git merge --no-edit -m "main を取り込む" "$behind"; }; then
    echo "スタックか main と衝突しました。直してコミットしてから、もう一度実行してください。" >&2
    exit 1
  fi
  git push --no-verify origin "HEAD:refs/heads/$branch"
  if [ "$(sh "$here/stack-name.sh")" != "$stack" ]; then continue; fi
  top=$(gh api "repos/$repo/git/ref/heads/$stack" --jq .object.sha)
  if [ "$top" != "$(git rev-parse "origin/$stack")" ]; then continue; fi
  title=$(gh api "$pull" --jq .title)
  gh api -X PATCH "$pull" -f base="$stack" --jq .number >/dev/null
  sleep "${MALAKT_STACK_WAIT:-5}"
  if gh api -X PUT "$pull/merge" -f merge_method="$method" -f sha="$(git rev-parse HEAD)" \
    -f commit_title="$title (#$number)" -f commit_message= --jq .message; then
    echo "プルリクエスト $number を $stack にスタックしました。"
    exit 0
  fi
done
echo "プルリクエスト $number をスタックできませんでした。" >&2
exit 1
