#!/usr/bin/env bash
# SessionStart hook (outl pattern): re-inject invariants and live swarm state so long
# sessions and freshly spawned agents never drift from AGENTS.md or collide with peers.

set -uo pipefail
cd "${CLAUDE_PROJECT_DIR:-.}" 2>/dev/null || exit 0

branch=$(git branch --show-current 2>/dev/null || echo '?')
git_dir=$(git rev-parse --git-dir 2>/dev/null)
common_dir=$(git rev-parse --git-common-dir 2>/dev/null)
if [ -n "$git_dir" ] && [ "$(cd "$git_dir" && pwd)" = "$(cd "$common_dir" && pwd)" ]; then
  where="SHARED ROOT checkout"
else
  where="own worktree"
fi

cat <<EOF
# notatree-uo session context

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

others=$(git worktree list --porcelain 2>/dev/null | awk '
  /^worktree / { path = substr($0, 10); branch = "(detached)"; lock = "" }
  /^branch /   { branch = substr($0, 19) }
  /^locked/    { lock = " [locked]" }
  /^$/         { if (path ~ /\/\.claude\/worktrees\//) print "- `" branch "`" lock " " path }
  END          { if (path ~ /\/\.claude\/worktrees\//) print "- `" branch "`" lock " " path }' | sort -u)
if [ -n "$others" ]; then
  printf '\n## Active worktrees (other agents may own these; do not edit them)\n%s\n' "$others"
fi

if command -v gh >/dev/null 2>&1; then
  prs=$(timeout 6 gh pr list --limit 15 --json number,title,headRefName,labels \
    --template '{{range .}}- #{{.number}} [{{.headRefName}}] {{.title}}{{range .labels}} ({{.name}}){{end}}{{"\n"}}{{end}}' 2>/dev/null)
  [ -n "$prs" ] && printf '\n## Open PRs (claim nothing already in flight)\n%s' "$prs"
fi

exit 0
