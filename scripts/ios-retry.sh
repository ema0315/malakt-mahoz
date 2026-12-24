#!/bin/sh
set -eu

run="repos/$GITHUB_REPOSITORY/actions/runs/$RUN_ID"
if [ "$RUN_ATTEMPT" -ge 5 ]; then exit 0; fi
for job in $(gh api "$run/attempts/$RUN_ATTEMPT/jobs?per_page=50" \
  --jq '.jobs[] | select(.conclusion == "cancelled" and (.runner_name // "") == "") | .id'); do
  if gh api "repos/$GITHUB_REPOSITORY/check-runs/$job/annotations" --jq '.[].message' | grep -q 'was not acquired by Runner'; then
    gh api -X POST "repos/$GITHUB_REPOSITORY/actions/jobs/$job/rerun"
    echo "Mac が割り当てられなかったジョブをやり直します。"
    exit 0
  fi
done
