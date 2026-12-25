#!/bin/sh
set -eu

job=$PPID
while [ "$job" -gt 1 ]; do
  name=$(ps -o comm= -p "$job")
  if [ "${name##*/}" = Runner.Worker ]; then
    caffeinate -ims -w "$job" >/dev/null 2>&1 &
    exit 0
  fi
  job=$(ps -o ppid= -p "$job" | tr -d ' ')
done
echo "::error::ジョブのプロセスが見つからないため、Mac のスリープを止められません。"
exit 1
