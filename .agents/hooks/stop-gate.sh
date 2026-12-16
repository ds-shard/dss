#!/usr/bin/env bash
# Stop / TaskCompleted / SubagentStop gate: an agent cannot report "done" while the
# tree it touched breaks rustfmt or the structural ratchets (`cargo xtask guards`).
# Full `cargo xtask check` stays with /check and CI; this gate must stay fast.
# Supports both Claude Code (exit 2 blocks) and Antigravity `agy` (`decision: "continue"`, exit 0).

set -uo pipefail

fmt_arg=""
while [ $# -gt 0 ]; do
  case "$1" in
    --format)
      fmt_arg="${2:-}"
      shift 2
      ;;
    --format=*)
      fmt_arg="${1#*=}"
      shift
      ;;
    *)
      shift
      ;;
  esac
done

if [ ! -t 0 ]; then
  input=$(cat)
else
  input=""
fi

parsed=$(printf '%s' "$input" | python3 -I "$(dirname "$0")/hook_io.py" stop "$fmt_arg" 2>/dev/null) || parsed="${fmt_arg:-claude}"$'\n0\n:\n:\n:'

{
  IFS= read -r fmt
  IFS= read -r active
  IFS= read -r term_b64
  IFS= read -r cwd_b64
  IFS= read -r ws_b64
} <<< "$parsed"

fmt="${fmt:-claude}"
dec_b64() {
  local val="${1#:}"
  [ -n "$val" ] || return 0
  printf '%s' "$val" | python3 -I -c 'import base64,sys; sys.stdout.write(base64.b64decode(sys.stdin.read()).decode("utf-8"))'
}

term_reason=$(dec_b64 "${term_b64:-:}")
cwd=$(dec_b64 "${cwd_b64:-:}")
workspace=$(dec_b64 "${ws_b64:-:}")

allow_stop() {
  if [ "$fmt" = "agy" ]; then
    printf '{"decision":"allow"}\n'
  fi
  exit 0
}

[ "${NOTATREE_STOP_GATE_ACTIVE:-0}" = "1" ] && allow_stop

block_stop() {
  local reason="$1"
  if [ "$fmt" = "agy" ]; then
    python3 -I -c 'import json,sys; print(json.dumps({"decision":"continue","reason":sys.argv[1]}))' "$reason"
    exit 0
  fi
  printf '%s\n' "$reason" >&2
  exit 2
}

[ "${active:-0}" = "1" ] && allow_stop

if [ "$fmt" = "agy" ] && [ -n "$term_reason" ] && [ "$term_reason" != "NO_TOOL_CALL" ]; then
  allow_stop
fi

start_dir="${cwd:-${workspace:-${CLAUDE_PROJECT_DIR:-.}}}"
top=$(git -C "$start_dir" rev-parse --show-toplevel 2>/dev/null) || allow_stop
cd "$top" || allow_stop

dirty=$(git status --porcelain --untracked-files=no 2>/dev/null | head -1)
ahead=$(git rev-list --count origin/main..HEAD 2>/dev/null || echo 0)
[ -z "$dirty" ] && [ "${ahead:-0}" = "0" ] && allow_stop

changed=$( { git diff --name-only origin/main...HEAD; git diff --name-only HEAD; } 2>/dev/null | sort -u)
printf '%s\n' "$changed" | grep -Eq '\.rs$|Cargo\.toml$|AGENTS\.md$|CLAUDE\.md$|\.agents/hooks\.json$|\.claude/settings\.json$|\.agents/agents/|\.claude/agents/' || allow_stop

[ -x scripts/agent/run ] || allow_stop
out=$(NOTATREE_STOP_GATE_ACTIVE=1 scripts/agent/run sh -c 'cargo fmt --all && cargo xtask guards' 2>&1)
status=$?
if [ $status -ne 0 ]; then
  tail_out=$(printf '%s' "$out" | tail -40)
  block_stop "[stop-gate] cargo fmt / cargo xtask guards failed; fix before finishing:"$'\n'"${tail_out}"
fi
allow_stop
