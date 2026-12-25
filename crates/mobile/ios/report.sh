#!/bin/sh
set -eu
log=$(mktemp)
code=0
"$@" > "$log" 2>&1 || code=$?
cat "$log"
if [ "$code" -ne 0 ]; then
  grep -E '(^|[[:space:]])(error|error\[[A-Z0-9]+\]):' "$log" | grep -v '`- error:\|- error:' | awk '!seen[$0]++' | head -n 10 | sed 's/%/%25/g; s/^/::error::/' || true
fi
rm -f "$log"
exit "$code"
