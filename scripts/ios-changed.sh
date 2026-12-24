#!/bin/sh
set -eu

changed=true
if [ "$EVENT" = schedule ]; then
  last=$(gh api "repos/$GITHUB_REPOSITORY/actions/workflows/ios.yml/runs?branch=main&status=completed&per_page=50" \
    --jq '[.workflow_runs[] | select(.conclusion != "cancelled")][0].head_sha // empty')
  if [ -n "$last" ] && git diff --quiet "$last" HEAD -- crates/mobile crates/core crates/home-icons Cargo.lock .github/workflows/ios.yml; then
    echo "$last から iPhone 版も共通部分も変わっていません。何もしません。"
    changed=false
  fi
fi
echo "changed=$changed" >> "$GITHUB_OUTPUT"
