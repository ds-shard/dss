#!/usr/bin/env bash
set -euo pipefail

# Fast local ratchet mirrored identically in `cargo xtask guards` and `.github/workflows/ci.yml`.
if [ -f "CLAUDE.md" ]; then
  content="$(tr -d '\r\n' < CLAUDE.md)"
  if [ "$content" != "@AGENTS.md" ]; then
    echo "[post-edit-guard] FAIL: CLAUDE.md must contain strictly '@AGENTS.md'" >&2
    exit 1
  fi
fi

if [ -f "AGENTS.md" ]; then
  bytes="$(wc -c < AGENTS.md)"
  if [ "$bytes" -gt 14336 ]; then
    echo "[post-edit-guard] FAIL: root AGENTS.md exceeds 14 KiB ($bytes bytes). Move rationale to docs/rfcs/." >&2
    exit 1
  fi
fi
