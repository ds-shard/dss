#!/usr/bin/env bash
# Self-test for agent hooks (run by `cargo xtask guards`). Builds throwaway repos
# under the temp dir: `swarm` has a linked worktree under .claude/worktrees/,
# `agy_swarm` has one under .agents/worktrees/, and `other` has none.
# Exercises both Claude Code and Antigravity (`agy`) JSON hook contracts.
set -uo pipefail
# stop-gate.sh runs `cargo xtask guards` (and so this test) with this set to
# avoid recursing; left set, every stop-gate case below would short-circuit to allow.
unset NOTATREE_STOP_GATE_ACTIVE
hooks_dir="$(cd "$(dirname "$0")" && pwd)"
hook="$hooks_dir/guard-git.sh"
post_edit="$hooks_dir/post-edit-guard.sh"
session_hook="$hooks_dir/session-context.sh"
stop_hook="$hooks_dir/stop-gate.sh"
agents_dir="$(cd "$hooks_dir/.." && pwd)"

tmp=$(mktemp -d "${TMPDIR:-/tmp}/guard-git-test.XXXXXX")
trap 'rm -rf "$tmp"' EXIT
unset GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE GIT_COMMON_DIR
export HOME="$tmp" XDG_CONFIG_HOME="$tmp" GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1 NOTATREE_AGENT_GUARDS=1
g() { git -c user.name=t -c user.email=t@t -c init.defaultBranch=main "$@" >/dev/null 2>&1; }
for r in swarm agy_swarm other; do g init "$tmp/$r" && g -C "$tmp/$r" commit --allow-empty -m init; done
g -C "$tmp/swarm" worktree add "$tmp/swarm/.claude/worktrees/w" -b w
g -C "$tmp/agy_swarm" worktree add "$tmp/agy_swarm/.agents/worktrees/w" -b w

fails=0
expect() { # expect <allow|block> <cwd> <command>
  local want=$1 cwd=$2 cmd=$3 got
  printf '%s' "$(python3 -I -c 'import json,sys; print(json.dumps({"cwd":sys.argv[1],"tool_input":{"command":sys.argv[2]}}))' "$cwd" "$cmd")" \
    | bash "$hook" 2>/dev/null
  case $? in 0) got=allow ;; 2) got=block ;; *) got=error ;; esac
  if [ "$got" != "$want" ]; then
    printf 'guard-git.test: expected %s, got %s: (cwd %s) %s\n' "$want" "$got" "$cwd" "$cmd" >&2
    fails=$((fails + 1))
  fi
}

expect_agy() { # expect_agy <allow|deny|force_ask> <cwd> <workspace> <command> [extra_env]
  local want=$1 cwd=$2 ws=$3 cmd=$4 extra_env=${5:-}
  local payload out rc got
  payload=$(python3 -I -c 'import json,sys; print(json.dumps({"hookEventName":"PreToolUse","cwd":sys.argv[1],"workspacePaths":[sys.argv[2]],"toolCall":{"id":"t1","name":"run_command","args":{"CommandLine":sys.argv[3]}}}))' "$cwd" "$ws" "$cmd")
  if [ -n "$extra_env" ]; then
    out=$(printf '%s' "$payload" | env "$extra_env" bash "$hook" --format agy 2>/dev/null)
  else
    out=$(printf '%s' "$payload" | bash "$hook" --format agy 2>/dev/null)
  fi
  rc=$?
  if [ "$rc" -ne 0 ]; then
    printf 'guard-git.test (agy): non-zero exit %d for %s\n' "$rc" "$cmd" >&2
    fails=$((fails + 1))
    return
  fi
  got=$(printf '%s' "$out" | python3 -I -c 'import json,sys; d=json.loads(sys.stdin.read()); print(d.get("decision","allow") if isinstance(d,dict) else "invalid")' 2>/dev/null || echo "invalid")
  if [ "$got" != "$want" ]; then
    printf 'guard-git.test (agy): expected %s, got %s (out=%s) for %s\n' "$want" "$got" "$out" "$cmd" >&2
    fails=$((fails + 1))
  fi
}

S="$tmp/swarm" A="$tmp/agy_swarm" O="$tmp/other"
export CLAUDE_PROJECT_DIR="$S"  # the project the hook guards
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
expect allow "$S" "cd $O && git switch -c x"
expect allow "$S" "cd $O; git switch -c x"
expect allow "$S" "git -C $O checkout main"
expect allow "$S" "cd $S/.claude/worktrees/w && git switch -c y"
expect allow "$S" 'echo "git checkout is blocked"'
expect allow "$O" 'git switch main'
# .agents/worktrees/ also guards the shared root
expect block "$A" 'git switch main'
expect allow "$A" "cd $A/.agents/worktrees/w && git switch -c y2"
# Fail closed: wrappers, compound commands, unresolved targets, repo options.
expect block "$S" "bash -c 'git switch main'"
expect block "$S" 'eval "git switch main"'
expect block "$S" 'env FOO=1 git switch main'
expect block "$S" 'command git switch main'
expect block "$S" 'sudo git switch main'
expect block "$S" 'echo x | xargs git switch'
expect block "$S" 'if true; then git switch main; fi'
expect block "$S" 'for i in 1; do git switch main; done'
expect block "$S" '{ git switch main; }'
expect block "$S" 'git -C "$PWD" switch main'
expect block "$O" "R=$S; git -C \$R switch main"
expect block "$O" 'cd "$(git rev-parse --show-toplevel)" && git switch main'
expect block "$S" 'git --git-dir .git switch main'
expect block "$S" 'git --no-pager checkout main'
expect block "$S" 'git checkout -- .'
expect allow "$S" "bash -c 'git status'"
expect allow "$S" 'git --git-dir .git log'
# A cd that may fail, or runs in a subshell, does not move the target.
expect block "$S" "(cd $O && git status); git switch main"
expect allow "$S" "cd $O || true; git switch main"
expect block "$S" "cd $O/gone || true; git switch main"
expect block "$S" 'cd /nonexistent/zz; git switch main'
expect block "$S" "cd $O && git status; cd -; git switch main"
expect allow "$S" "(cd $O && git switch -c z)"
expect allow "$S" "cd $O && git status; git switch main"
expect block "$S" "cd $O/gone && git status; git switch main"
expect block "$S" "{ cd $O && ls; }; git switch main"
expect allow "$S" "cd $O && git status && git switch -c w2"
expect block "$S" 'gh pr checkout 5'
expect allow "$S" 'gh pr view 5 && gh pr list'
expect allow "$S" 'cat docs/git-rebase.md'
expect allow "$S" 'echo hi | tee git-restore.log'
expect block "$S" 'ssh h "git checkout x"'
expect block "$S" 'git push --force origin x'
expect block "$O" 'git push origin main'
expect block "$S" 'git stash'
expect block "$S" $'cat <<EOF\nit\'s git\nEOF\ngit checkout main'
# How a command's directory is worked out has its own, much faster, table.
python3 -I "$hooks_dir/guard_git_targets.test.py" || fails=$((fails + 1))
# A worktree whose directory is gone (removed, or its repository moved) is no swarm.
g -C "$tmp/other" worktree add "$tmp/other/.claude/worktrees/gone" -b gone
expect block "$O" 'git switch main'
rm -rf "$tmp/other/.claude/worktrees/gone"
expect allow "$O" 'git switch main'

# Antigravity (agy) contract tests (always exit 0 with strict JSON stdout)
unset CLAUDE_PROJECT_DIR
expect_agy allow "$S" "$S" 'git status'
expect_agy allow "$S" "$S" 'git commit -m "mentions gh pr merge and sudo"'
expect_agy allow "$S" "$S" 'rm -rf /tmp/scratch-dir'
expect_agy deny "$S" "$S" 'git switch main'
expect_agy deny "$A" "$A" 'git switch main'
expect_agy deny "$S" "$S" 'git push --force origin feat/x'
expect_agy deny "$S" "$S" 'git push origin main'
expect_agy deny "$S" "$S" 'pkill -f cargo'
expect_agy deny "$S" "$S" 'git stash'
expect_agy deny "$S" "$S" 'sudo ls'
expect_agy deny "$S" "$S" 'rm -rf /'
expect_agy deny "$S" "$S" 'rm --recursive --force /'
expect_agy deny "$S" "$S" 'sudo cargo add foo'
expect_agy force_ask "$S" "$S" 'gh pr merge 1'
expect_agy force_ask "$S" "$S" 'gh pr close 1'
expect_agy force_ask "$S" "$S" 'gh issue close 1'
expect_agy force_ask "$S" "$S" 'cargo add serde'
expect_agy force_ask "$S" "$S" 'scripts/agent/run cargo add serde'
expect_agy force_ask "$S" "$S" 'cargo update'
expect_agy force_ask "$S" "$S" 'git worktree remove w'
expect_agy force_ask "$S" "$S" 'git branch -D x'
expect_agy allow "$S" "$S" 'git branch -d x'
expect_agy allow "$S" "$S" 'sudo ls' 'NOTATREE_AGENT_GUARDS=0'

# post-edit-guard.sh (agy mode, executed from .agents/ cwd as Antigravity does)
printf '@AGENTS.md\n' > "$tmp/other/CLAUDE.md"
printf '# rules\n' > "$tmp/other/AGENTS.md"
pe_ok=$(cd "$agents_dir" && printf '%s' "{\"hookEventName\":\"PostToolUse\",\"cwd\":\"$O\",\"workspacePaths\":[\"$O\"]}" | bash "$post_edit" --format agy)
pe_ok_rc=$?
if [ "$pe_ok_rc" -ne 0 ] || [ "$pe_ok" != "{}" ]; then
  printf 'post-edit-guard (agy pass): unexpected rc=%d out=%s\n' "$pe_ok_rc" "$pe_ok" >&2
  fails=$((fails + 1))
fi

printf 'wrong\n' > "$tmp/other/CLAUDE.md"
pe_fail=$(cd "$agents_dir" && printf '%s' "{\"hookEventName\":\"PostToolUse\",\"cwd\":\"$O\",\"workspacePaths\":[\"$O\"]}" | bash "$post_edit" --format agy)
pe_rc=$?
if [ "$pe_rc" -ne 0 ] || ! printf '%s' "$pe_fail" | python3 -I -c 'import json,sys; d=json.loads(sys.stdin.read()); assert "FAIL" in d.get("overwriteResult","")' 2>/dev/null; then
  printf 'post-edit-guard (agy fail): unexpected rc=%d out=%s\n' "$pe_rc" "$pe_fail" >&2
  fails=$((fails + 1))
fi

# session-context.sh (agy mode, sees .agents/worktrees/w)
sc_out=$(cd "$agents_dir" && printf '%s' "{\"hookEventName\":\"SessionStart\",\"cwd\":\"$A\",\"workspacePaths\":[\"$A\"]}" | bash "$session_hook" --format agy)
sc_rc=$?
if [ "$sc_rc" -ne 0 ] || ! printf '%s' "$sc_out" | python3 -I -c 'import json,sys; d=json.loads(sys.stdin.read()); msg=d["injectSteps"][0]["systemMessage"]["systemMessage"]; assert ".agents/worktrees/w" in msg' 2>/dev/null; then
  printf 'session-context (agy): unexpected rc=%d out=%s\n' "$sc_rc" "$sc_out" >&2
  fails=$((fails + 1))
fi

# stop-gate.sh (agy mode)
for payload in \
  "{\"hookEventName\":\"Stop\",\"cwd\":\"$O\",\"workspacePaths\":[\"$O\"],\"continuationActive\":true,\"terminationReason\":\"NO_TOOL_CALL\"}" \
  "{\"hookEventName\":\"Stop\",\"cwd\":\"$O\",\"workspacePaths\":[\"$O\"],\"continuationActive\":false,\"terminationReason\":\"USER_CANCELED\"}" \
  "{\"hookEventName\":\"Stop\",\"cwd\":\"$O\",\"workspacePaths\":[\"$O\"],\"continuationActive\":false,\"terminationReason\":\"NO_TOOL_CALL\"}"
do
  sg_out=$(cd "$agents_dir" && printf '%s' "$payload" | timeout 15 bash "$stop_hook" --format agy)
  sg_rc=$?
  if [ "$sg_rc" -ne 0 ] || ! printf '%s' "$sg_out" | python3 -I -c 'import json,sys; assert json.loads(sys.stdin.read()).get("decision")=="allow"' 2>/dev/null; then
    printf 'stop-gate (agy): unexpected rc=%d out=%s payload=%s\n' "$sg_rc" "$sg_out" "$payload" >&2
    fails=$((fails + 1))
  fi
done

# stop-gate.sh (agy positive block test on dirty AGENTS.md with failing runner stub)
SF="$tmp/stop_fail"
g init "$SF"
mkdir -p "$SF/scripts/agent"
printf '# initial\n' > "$SF/AGENTS.md"
cat > "$SF/scripts/agent/run" <<'STUB'
#!/usr/bin/env bash
echo boom >&2
exit 1
STUB
chmod +x "$SF/scripts/agent/run"
g -C "$SF" add AGENTS.md scripts/agent/run
g -C "$SF" commit -m init
printf '# modified\n' >> "$SF/AGENTS.md"
sg_fail_out=$(cd "$agents_dir" && printf '%s' "{\"hookEventName\":\"Stop\",\"cwd\":\"$SF\",\"workspacePaths\":[\"$SF\"],\"continuationActive\":false,\"terminationReason\":\"NO_TOOL_CALL\"}" | timeout 15 bash "$stop_hook" --format agy)
sg_fail_rc=$?
if [ "$sg_fail_rc" -ne 0 ] || ! printf '%s' "$sg_fail_out" | python3 -I -c 'import json,sys; d=json.loads(sys.stdin.read()); assert d.get("decision")=="continue" and "boom" in d.get("reason","")' 2>/dev/null; then
  printf 'stop-gate (agy block): unexpected rc=%d out=%s\n' "$sg_fail_rc" "$sg_fail_out" >&2
  fails=$((fails + 1))
fi

[ "$fails" -eq 0 ] && echo "guard-git.test: all cases pass" && exit 0
exit 1
