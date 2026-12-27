#!/usr/bin/env bash
# SessionStart hook: re-inject invariants and live swarm state so long sessions
# and freshly spawned agents never drift from AGENTS.md or collide with peers.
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

branch=$(git branch --show-current 2>/dev/null || echo '?')
git_dir=$(git rev-parse --git-dir 2>/dev/null || echo '')
common_dir=$(git rev-parse --git-common-dir 2>/dev/null || echo '')
if [ -n "$git_dir" ] && [ -n "$common_dir" ] && [ "$(cd "$git_dir" && pwd)" = "$(cd "$common_dir" && pwd)" ]; then
  where="SHARED ROOT checkout"
else
  where="own worktree"
fi

msg=$(cat <<EOF
# dss session context

You are in the **${where}** on branch \`${branch}\`.

## Non-negotiables (full list: AGENTS.md §3)
- Layer isolation: uo-net never sees uo-ecsr/uo-world; uo-ecsr never sees tokio/sockets; uo-protocol does no I/O.
- Packet lengths live ONLY in crates/uo-types/src/packet_table.rs.
- Huffman is S->C only, after 0x91. No unsafe. Dynamic lengths reject <3 and >65535.
- Domain structure is Flecs (Relationship, Target) pairs, never enum/trait trees.
- Build inside \`nix develop\` (scripts/agent/run wraps it). Gate: \`cargo xtask check\`.

## Parallel-agent protocol (.agents/guides/parallel-agents.md)
- One issue -> one branch -> one worktree -> one PR. Never switch branches in the shared root.
- Stage only your own hunks. No force-push, no bare git stash, no pattern kills.
- Land: \`scripts/agent/land <pr>\` only when check is green and review threads are resolved.
EOF
)

others=$(git worktree list --porcelain 2>/dev/null | awk '
  /^worktree / { path = substr($0, 10); branch = "(detached)"; lock = "" }
  /^branch /   { branch = substr($0, 19) }
  /^locked/    { lock = " [locked]" }
  /^$/         { if (path ~ /\/\.(agents|claude)\/worktrees\//) print "- `" branch "`" lock " " path }
  END          { if (path ~ /\/\.(agents|claude)\/worktrees\//) print "- `" branch "`" lock " " path }' | sort -u || true)
if [ -n "$others" ]; then
  msg="${msg}"$'\n\n'"## Active worktrees (other agents may own these; do not edit them)"$'\n'"${others}"
fi

if command -v gh >/dev/null 2>&1; then
  # Beside the PR list, not after it: this hook has 15 seconds in all.
  audit_out=""
  if [ -x "$top/scripts/agent/audit" ] && audit_out=$(mktemp 2>/dev/null); then
    timeout 6 "$top/scripts/agent/audit" monitor --brief >"$audit_out" 2>/dev/null &
    audit_pid=$!
  fi
  prs=$(timeout 6 gh pr list --limit 15 --json number,title,headRefName,labels \
    --template '{{range .}}- #{{.number}} [{{.headRefName}}] {{.title}}{{range .labels}} ({{.name}}){{end}}{{"\n"}}{{end}}' 2>/dev/null || true)
  if [ -n "$prs" ]; then
    msg="${msg}"$'\n\n'"## Open PRs (claim nothing already in flight)"$'\n'"${prs}"
  fi

  if [ -n "$audit_out" ]; then
    wait "$audit_pid" 2>/dev/null || true
    audit_alerts=$(head -n 12 "$audit_out")
    rm -f "$audit_out"
    if [ -n "$audit_alerts" ]; then
      msg="${msg}"$'\n\n'"## Audit monitoring (RFC-0054; the audit teams handle these, do not claim them)"$'\n'"${audit_alerts}"
    fi
  fi

  board_summary=""
  if [ -x "$top/scripts/agent/board" ]; then
    board_summary=$(timeout 4 "$top/scripts/agent/board" status --compact 2>/dev/null | head -n 12 || true)
  fi
  if [ -z "$board_summary" ]; then
    ready_fallback=$(timeout 4 gh issue list --label agent-ready --limit 5 --json number,title \
      --template '{{range .}}- #{{.number}} {{.title}}{{"\n"}}{{end}}' 2>/dev/null || true)
    if [ -n "$ready_fallback" ]; then
      board_summary="Ready (label fallback):"$'\n'"${ready_fallback}"
    fi
  fi
  if [ -n "$board_summary" ]; then
    msg="${msg}"$'\n\n'"## Project board (ds-shard #1)"$'\n'"${board_summary}"
  fi
fi

if [ "$fmt" = "agy" ]; then
  python3 -I -c 'import json,sys; print(json.dumps({"injectSteps":[{"systemMessage":{"systemMessage":sys.argv[1]}}]}))' "$msg"
  exit 0
fi

printf '%s\n' "$msg"
exit 0
