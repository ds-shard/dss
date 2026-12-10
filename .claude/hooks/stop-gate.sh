#!/usr/bin/env bash
# Stop / TaskCompleted / SubagentStop gate: an agent cannot report "done" while the
# tree it touched breaks rustfmt or the structural ratchets (`cargo xtask guards`).
# Full `cargo xtask check` stays with /check and CI; this gate must stay fast.
#
# Exit 2 feeds the failure back to the agent so it fixes the root cause.
# Skips when the worktree is clean and has no commits beyond origin/main,
# and when the hook already fired once for this stop (stop_hook_active).

set -uo pipefail

input=$(cat)
read -r active cwd < <(printf '%s' "$input" | python3 -c 'import json,sys; d=json.load(sys.stdin); print(d.get("stop_hook_active", False), d.get("cwd") or ".")' 2>/dev/null)
[ "${active:-}" = "True" ] && exit 0

cd "${cwd:-${CLAUDE_PROJECT_DIR:-.}}" 2>/dev/null || exit 0
top=$(git rev-parse --show-toplevel 2>/dev/null) || exit 0
cd "$top"

dirty=$(git status --porcelain --untracked-files=no 2>/dev/null | head -1)
ahead=$(git rev-list --count origin/main..HEAD 2>/dev/null || echo 0)
[ -z "$dirty" ] && [ "${ahead:-0}" = "0" ] && exit 0

changed=$( { git diff --name-only origin/main...HEAD; git diff --name-only HEAD; } 2>/dev/null | sort -u)
printf '%s\n' "$changed" | grep -Eq '\.rs$|Cargo\.toml$|AGENTS\.md$|CLAUDE\.md$' || exit 0

[ -x scripts/agent/run ] || exit 0
out=$(scripts/agent/run sh -c 'cargo fmt --all && cargo xtask guards' 2>&1)
status=$?
if [ $status -ne 0 ]; then
  printf '[stop-gate] cargo fmt / cargo xtask guards failed; fix before finishing:\n%s\n' "$(printf '%s' "$out" | tail -40)" >&2
  exit 2
fi
exit 0
