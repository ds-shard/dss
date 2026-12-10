#!/usr/bin/env bash
# Self-test for guard-git.sh (run by `cargo xtask guards`). Builds throwaway repos
# under the temp dir: `swarm` has a linked worktree under .claude/worktrees/ (so its
# root is guarded), `other` has none.
set -uo pipefail
hook="$(cd "$(dirname "$0")" && pwd)/guard-git.sh"
tmp=$(mktemp -d "${TMPDIR:-/tmp}/guard-git-test.XXXXXX")
trap 'rm -rf "$tmp"' EXIT
export HOME="$tmp" GIT_CONFIG_NOSYSTEM=1 NOTATREE_AGENT_GUARDS=1
g() { git -c user.name=t -c user.email=t@t -c init.defaultBranch=main "$@" >/dev/null 2>&1; }
for r in swarm other; do g init "$tmp/$r" && g -C "$tmp/$r" commit --allow-empty -m init; done
g -C "$tmp/swarm" worktree add "$tmp/swarm/.claude/worktrees/w" -b w

fails=0
expect() { # expect <allow|block> <cwd> <command>
  local want=$1 cwd=$2 cmd=$3 got
  printf '%s' "$(python3 -c 'import json,sys; print(json.dumps({"cwd":sys.argv[1],"tool_input":{"command":sys.argv[2]}}))' "$cwd" "$cmd")" \
    | bash "$hook" 2>/dev/null
  case $? in 0) got=allow ;; 2) got=block ;; *) got=error ;; esac
  if [ "$got" != "$want" ]; then
    printf 'guard-git.test: expected %s, got %s: (cwd %s) %s\n' "$want" "$got" "$cwd" "$cmd" >&2
    fails=$((fails + 1))
  fi
}

S="$tmp/swarm" O="$tmp/other"
expect block "$S" 'git switch main'
expect block "$S" 'git checkout -b x'
expect block "$S" 'git reset --hard HEAD'
expect block "$S" 'git clean -fdx'
expect block "$S" 'git pull --rebase'
expect block "$O" "git -C $S switch main"
expect block "$O" "cd $S && git checkout main"
expect block "$S" "cd $O; cd $S; git switch main"
expect allow "$S" 'git status && git log --oneline'
expect allow "$S" 'git reset --soft HEAD~1'
expect allow "$S" "cd $O; git switch -c x"
expect allow "$S" "git -C $O checkout main"
expect allow "$S" "cd $S/.claude/worktrees/w && git switch -c y"
expect allow "$S" 'echo "git checkout is blocked"'
expect allow "$O" 'git switch main'
expect block "$S" 'git push --force origin x'
expect block "$O" 'git push origin main'
expect block "$S" 'git stash'
expect block "$S" $'cat <<EOF\nit\'s git\nEOF\ngit checkout main'

[ "$fails" -eq 0 ] && echo "guard-git.test: all cases pass" && exit 0
exit 1
