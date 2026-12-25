#!/bin/sh
set -eu

run="repos/$GITHUB_REPOSITORY/actions/runs/$RUN_ID"
workflow=$(gh api "$run" --jq .workflow_id)
latest=$(gh api "repos/$GITHUB_REPOSITORY/actions/workflows/$workflow/runs?branch=main&per_page=1" --jq '.workflow_runs[0].id')
if [ "$latest" != "$RUN_ID" ]; then exit 0; fi
attempt=$(gh api "$run" --jq .run_attempt)
if [ "$attempt" -ge 5 ]; then exit 0; fi
for job in $(gh api "$run/attempts/$attempt/jobs?per_page=50" \
  --jq '.jobs[] | select(.conclusion == "cancelled" and (.runner_name // "") == "" and (.labels | index("self-hosted") | not)) | .id'); do
  if gh api "repos/$GITHUB_REPOSITORY/check-runs/$job/annotations" --jq '.[].message' | grep -q 'was not acquired by Runner'; then
    gh api -X POST "repos/$GITHUB_REPOSITORY/actions/jobs/$job/rerun"
    echo "Mac が割り当てられなかったジョブをやり直します。"
    exit 0
  fi
done
