#!/bin/sh
set -eu

git fetch -q origin main
old=$(git rev-parse FETCH_HEAD)
if ! git ls-remote --exit-code origin refs/heads/stack >/dev/null; then
  git push -q origin "$old:refs/heads/stack"
  echo "main から stack を作りました。"
  exit 0
fi
git fetch -q origin stack
new=$(git rev-parse FETCH_HEAD)

if git merge-base --is-ancestor "$new" "$old"; then
  if [ "$new" != "$old" ]; then git push -q origin "$old:refs/heads/stack"; fi
  echo "スタックした変更はありません。"
  exit 0
fi

running=$(gh api "repos/$GITHUB_REPOSITORY/actions/workflows/ios.yml/runs?branch=main&per_page=30" \
  --jq '[.workflow_runs[] | select(.status != "completed")] | length')
if [ "$running" != 0 ]; then
  echo "iPhone のテストが走っています。終わったら main に入れます。"
  exit 0
fi

if ! git merge-base --is-ancestor "$old" "$new"; then
  git checkout -q --detach "$new"
  git -c user.name=github-actions -c user.email=github-actions@users.noreply.github.com \
    merge -q --no-edit -m "main を取り込む" "$old"
  new=$(git rev-parse HEAD)
fi
git push -q --atomic origin "$new:refs/heads/main" "$new:refs/heads/stack"
git log --first-parent --format='main に入れました: %s' "$old..$new"

start() {
  gh api -X POST "repos/$GITHUB_REPOSITORY/actions/workflows/$1/dispatches" -f ref=main
}
changed() {
  ! git diff --quiet "$old" "$new" -- "$@"
}
version() {
  git show "$1:Cargo.toml" | sed -n '/^\[workspace.package\]/,/^\[/s/^version = //p'
}

start ci.yml
if changed crates/mobile crates/core crates/home-icons Cargo.lock .github/workflows/mobile.yml; then start mobile.yml; fi
if changed crates/mobile crates/core crates/home-icons Cargo.lock .github/workflows/ios.yml; then
  start ios.yml
  echo "phone=started" >> "$GITHUB_OUTPUT"
fi
if [ "$(version "$old")" != "$(version "$new")" ]; then start release.yml; fi
