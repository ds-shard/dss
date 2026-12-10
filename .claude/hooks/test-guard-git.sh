#!/usr/bin/env bash
# Table test for guard-git.sh: `bash .claude/hooks/test-guard-git.sh` (exit 0 = all pass).
# Each case: expected (block|allow) <TAB> command. Run from any directory with no swarm
# side effects: only the push / kill / stash rules are exercised.

set -uo pipefail
hook="$(cd "$(dirname "$0")" && pwd)/guard-git.sh"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

fail=0
while IFS=$'\t' read -r want cmd; do
  [ -z "$want" ] && continue
  case "$want" in \#*) continue ;; esac
  json=$(python3 -c 'import json,sys; print(json.dumps({"tool_input":{"command":sys.argv[1]},"cwd":sys.argv[2]}))' "$cmd" "$tmp")
  if printf '%s' "$json" | NOTATREE_AGENT_GUARDS=1 bash "$hook" 2>/dev/null; then got=allow; else got=block; fi
  if [ "$got" != "$want" ]; then
    printf 'FAIL want=%s got=%s: %s\n' "$want" "$got" "$cmd"
    fail=1
  fi
done <<'CASES'
# force pushes
block	git push -f origin feat/x
block	git push --force origin feat/x
block	git push --force-with-lease
block	git push origin +feat/x
block	cd /x && git push -f
block	git -C /repo push --force origin feat/x
# pushes to main
block	git push origin main
block	git push origin HEAD:main
# truncated push output
block	git push origin feat/x | tail -2
block	git push 2>&1 | head
# not force pushes: the flag or plus sign belongs to another command
allow	rm -f log.txt && git push -u origin feat/x
allow	git push -u origin feat/x && rm -f log.txt
allow	git commit -m "a +b" ; git push
allow	git push -u origin feat/x; ls | tail -1
allow	git push
allow	git push -u origin fix/ci-land-close-linked-issues
# other rules still hold
block	pkill -f cargo
block	git stash
block	git stash pop
allow	git stash push -u -m my-tag
CASES

[ "$fail" -eq 0 ] && echo "guard-git: all cases pass"
exit "$fail"
