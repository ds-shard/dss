#!/usr/bin/env bash
# PostToolUse(Edit|Write / edit_file|write_file) fast local ratchet
# mirrored identically in `cargo xtask guards` and `.github/workflows/ci.yml`.
# Supports both Claude Code and Antigravity (`agy`).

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

parsed=$(printf '%s' "$input" | python3 -I "$(dirname "$0")/hook_io.py" basic "$fmt_arg" 2>/dev/null) || parsed="${fmt_arg:-claude}"$'\n:\n:'

{
  IFS= read -r fmt
  IFS= read -r cwd_b64
  IFS= read -r ws_b64
} <<< "$parsed"

fmt="${fmt:-claude}"
dec_b64() {
  local val="${1#:}"
  [ -n "$val" ] || return 0
  printf '%s' "$val" | python3 -I -c 'import base64,sys; sys.stdout.write(base64.b64decode(sys.stdin.read()).decode("utf-8"))'
}

cwd=$(dec_b64 "${cwd_b64:-:}")
workspace=$(dec_b64 "${ws_b64:-:}")

start_dir="${cwd:-${workspace:-${CLAUDE_PROJECT_DIR:-.}}}"
top=$(git -C "$start_dir" rev-parse --show-toplevel 2>/dev/null || printf '%s' "$start_dir")
cd "$top" 2>/dev/null || {
  if [ "$fmt" = "agy" ]; then
    printf '{}\n'
  fi
  exit 0
}

fail_msg=""
append_fail() {
  if [ -n "$fail_msg" ]; then
    fail_msg="${fail_msg}"$'\n'"$1"
  else
    fail_msg="$1"
  fi
}

if [ -f "CLAUDE.md" ]; then
  content="$(tr -d '\r\n' < CLAUDE.md)"
  if [ "$content" != "@AGENTS.md" ]; then
    append_fail "[post-edit-guard] FAIL: CLAUDE.md must contain strictly '@AGENTS.md'"
  fi
fi

if [ -f "AGENTS.md" ]; then
  bytes="$(wc -c < AGENTS.md)"
  if [ "$bytes" -gt 20480 ]; then
    append_fail "[post-edit-guard] FAIL: root AGENTS.md exceeds 20 KiB ($bytes bytes). Move rationale to docs/rfcs/."
  fi
fi

if [ -d "crates" ]; then
  for crate_agents in crates/*/AGENTS.md; do
    [ -f "$crate_agents" ] || continue
    bytes="$(wc -c < "$crate_agents")"
    if [ "$bytes" -gt 9011 ]; then
      append_fail "[post-edit-guard] FAIL: $crate_agents exceeds 8.8 KiB ($bytes bytes). Move rationale to docs/rfcs/."
    fi
  done
fi

if [ -n "$fail_msg" ]; then
  if [ "$fmt" = "agy" ]; then
    python3 -I -c 'import json,sys; print(json.dumps({"overwriteResult":sys.argv[1]}))' "$fail_msg"
    exit 0
  fi
  printf '%s\n' "$fail_msg" >&2
  exit 1
fi

if [ "$fmt" = "agy" ]; then
  printf '{}\n'
fi
exit 0
