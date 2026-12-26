#!/bin/sh
set -eu

here=$(cd "$(dirname "$0")" && pwd)
names=$(sh "$here/stack-name.sh" --all)
refs=
for name in main $names; do refs="$refs +refs/heads/$name:refs/remotes/origin/$name"; done
git fetch -q --no-tags origin $refs
old=$(git rev-parse refs/remotes/origin/main)
new=$old
stacks=
for name in $names; do
  tip=$(git rev-parse "refs/remotes/origin/$name")
  stacks="$stacks $name:$tip"
  if git merge-base --is-ancestor "$tip" "$new"; then continue; fi
  if git merge-base --is-ancestor "$new" "$tip"; then
    new=$tip
    continue
  fi
  git checkout -q --detach "$tip"
  git -c user.name=github-actions -c user.email=github-actions@users.noreply.github.com \
    merge -q --no-edit -m "main を取り込む" "$new"
  new=$(git rev-parse HEAD)
done

next=stack-$(od -An -N4 -tx1 /dev/urandom | tr -d ' \n')
git push -q --atomic origin "$new:refs/heads/main" "$new:refs/heads/$next"
echo "次のスタックは $next です。"

start() {
  gh api -X POST "repos/$GITHUB_REPOSITORY/actions/workflows/$1/dispatches" -f ref=main
}
changed() {
  ! git diff --quiet "$old" "$new" -- "$@"
}

if [ "$new" = "$old" ]; then
  echo "スタックした変更はありません。"
else
  git log --first-parent --format='main に入れました: %s' "$old..$new"
  start ci.yml
  phone="crates/mobile crates/ai crates/core crates/link crates/screens crates/home-icons crates/words crates/caldav crates/plugins crates/reminders crates/app/assets crates/app/plugins api/generated Cargo.toml Cargo.lock rust-toolchain.toml"
  if changed $phone .github/workflows/mobile.yml; then start mobile.yml; fi
  if changed $phone .github/workflows/ios.yml; then start ios.yml; fi
fi

for stack in $stacks; do
  name=${stack%%:*}
  tip=${stack#*:}
  pulls=$(gh api "repos/$GITHUB_REPOSITORY/pulls?state=open&base=$name&per_page=100" --jq '.[].number')
  for number in $pulls; do
    gh api -X PATCH "repos/$GITHUB_REPOSITORY/pulls/$number" -f base="$next" --jq .number >/dev/null
  done
  if ! git push -q --force-with-lease="refs/heads/$name:$tip" origin ":refs/heads/$name"; then
    echo "$name を消せませんでした。main に入れている間に変更が入ったときは、もう一度実行すると main に入ります。" >&2
    exit 1
  fi
done
