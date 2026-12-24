#!/bin/sh
set -eu

number=${1:?プルリクエストの番号を渡してください}
repo=${MALAKT_REPO:-$(git remote get-url origin | sed -E 's#\.git$##; s#^.*[/:]([^/:]+/[^/:]+)$#\1#')}
pull="repos/$repo/pulls/$number"
branch=$(git branch --show-current)
if [ "$(gh api "$pull" --jq .head.ref)" != "$branch" ]; then
  echo "プルリクエスト $number のブランチを開いてから実行してください。" >&2
  exit 1
fi

tries=0
while [ "$tries" -lt 5 ]; do
  tries=$((tries + 1))
  git fetch -q origin +refs/heads/main:refs/remotes/origin/main +refs/heads/stack:refs/remotes/origin/stack
  if ! git merge --no-edit -m "スタックを取り込む" origin/stack; then
    echo "スタックと衝突しました。直してコミットしてから、もう一度実行してください。" >&2
    exit 1
  fi
  git push origin "HEAD:refs/heads/$branch"
  top=$(gh api "repos/$repo/git/ref/heads/stack" --jq .object.sha)
  if [ "$top" != "$(git rev-parse origin/stack)" ]; then continue; fi
  title=$(gh api "$pull" --jq .title)
  gh api -X PATCH "$pull" -f base=stack --jq .number >/dev/null
  sleep "${MALAKT_STACK_WAIT:-5}"
  if gh api -X PUT "$pull/merge" -f merge_method=squash -f sha="$(git rev-parse HEAD)" \
    -f commit_title="$title (#$number)" -f commit_message= --jq .message; then
    echo "プルリクエスト $number をスタックしました。"
    exit 0
  fi
done
echo "プルリクエスト $number をスタックできませんでした。" >&2
exit 1
