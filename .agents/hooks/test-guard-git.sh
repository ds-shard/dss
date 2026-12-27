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
  cmd=${cmd//\\n/$'\n'}  # `\n` in a case stands for a newline
  json=$(python3 -c 'import json,sys; print(json.dumps({"tool_input":{"command":sys.argv[1]},"cwd":sys.argv[2]}))' "$cmd" "$tmp")
  if printf '%s' "$json" | DSS_AGENT_GUARDS=1 bash "$hook" 2>/dev/null; then got=allow; else got=block; fi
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
# redirections do not end the push command (review of #26)
block	git push origin feat/x 2>&1 --force
block	git push origin feat/x &>log --force
block	git push origin feat/x 2>&1 +feat/x
block	git push 2>&1 --force origin feat/x
block	git push 2>&1 origin main
block	git push origin feat/x >push.log 2>&1 --force-with-lease
allow	git push -u origin feat/x 2>&1 | tee push.log
block	git push origin feat/x 2>&1 | tail -2
# other force and main forms
block	git push -fu origin feat/x
block	git push --mirror
block	git push origin :main
block	git push origin feat/x:refs/heads/main
block	cd /x\ngit push -f origin feat/x
# shells and eval are checked recursively
block	bash -c 'git push --force origin feat/x'
block	sh -c "cd /x && git push origin main"
block	eval git push -f
# quoted text and heredoc bodies are not commands
allow	gh pr create --body 'Explain why git push --force origin feat/x is forbidden'
allow	git commit -m "never run git push origin main"
allow	git commit -F - <<'EOF'\ngit push --force is forbidden\nEOF\ngit push -u origin feat/x
block	git commit -F - <<'EOF'\nmsg\nEOF\ngit push --force origin feat/x
# what only looks like a heredoc hides nothing, and a shell runs the one it reads
block	cat <<< x\ngit push --force origin feat/x
block	cat <<< "x"\ngit push origin main
block	grep "<<EOF" f\ngit push --force origin feat/x
block	bash <<'EOF'\ngit push --force origin feat/x\nEOF
allow	python3 - <<'EOF'\ns = "git push --force"\nEOF\ngit push -u origin feat/x
# only a `#` that starts a word is a comment; a backslash joins lines
block	nix build .#pkg && git push --force origin feat/x
block	git push \\n --force origin feat/x
allow	git push -u origin feat/x # not --force
allow	# git push --force\ngit push -u origin feat/x
# unparseable commands fall back to the strict whole-string rules
block	git push --force origin "feat/x
# other rules still hold
block	pkill -f cargo
block	git stash
block	git stash pop
allow	git stash push -u -m my-tag
CASES

[ "$fail" -eq 0 ] && echo "guard-git: all cases pass"
exit "$fail"
