#!/bin/sh
set -eu

refs=$(git ls-remote origin refs/heads/stack 'refs/heads/stack-*')
names=$(printf '%s\n' "$refs" | sed -nE 's#^[^[:space:]]+[[:space:]]+refs/heads/(stack(-[0-9a-f]{8})?)$#\1#p')
if [ "${1:-}" = --all ]; then
  if [ -n "$names" ]; then printf '%s\n' "$names"; fi
  exit 0
fi
case "$names" in
'')
  echo "スタックのブランチがありません。" >&2
  exit 1
  ;;
*"
"*)
  echo "スタックのブランチが 2 本以上あります。スタックを main に入れる途中です。" >&2
  printf '%s\n' "$names" >&2
  exit 1
  ;;
esac
printf '%s\n' "$names"
