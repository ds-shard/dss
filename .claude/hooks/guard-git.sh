#!/usr/bin/env bash
# PreToolUse(Bash) guard for parallel agents (Ardia `guard-git` pattern).
#
# Blocks (exit 2, reason on stderr) shell commands that corrupt other agents' work:
#   1. Branch/tree-switching commands run in a SHARED ROOT checkout (resolved through
#      `cd` and `git -C`, see guard_git_targets.py) while a swarm is
#      active (any linked worktree exists under .claude/worktrees/). Another agent's
#      session is reading that tree; switch branches in your own worktree instead.
#   2. Force pushes and pushes to main (history rewrites are never allowed; after a
#      squash-merged base, merge origin/main into the branch instead of rebasing).
#   3. `git push` piped through head/tail (truncation hides rejection reasons).
#   4. Pattern kills (`pkill -f`, `killall`) that can kill other agents' cargo/tests.
#   5. Bare `git stash` / `git stash pop` (the stash stack is shared by all worktrees).
#
# Opt out for one session: NOTATREE_AGENT_GUARDS=0.
# Table test (run after any change here): bash .claude/hooks/test-guard-git.sh

set -uo pipefail

[ "${NOTATREE_AGENT_GUARDS:-1}" = "0" ] && exit 0

input=$(cat)
cmd=$(printf '%s' "$input" | python3 -c 'import json,sys; print(json.load(sys.stdin).get("tool_input",{}).get("command",""))' 2>/dev/null) || exit 0
cwd=$(printf '%s' "$input" | python3 -c 'import json,sys; print(json.load(sys.stdin).get("cwd") or "")' 2>/dev/null)
[ -z "$cmd" ] && exit 0

block() {
  printf '[guard-git] BLOCKED: %s\n  command: %s\n  see .agents/guides/parallel-agents.md\n' "$1" "$cmd" >&2
  exit 2
}

has() { printf '%s' "$cmd" | grep -Eq -- "$1"; }

# Push rules work on shell tokens, not on the raw string, so that:
#   - flags are judged only inside a real `git push` command (`rm -f x && git push` is
#     not a force push), and redirections (`2>&1`, `&>log`) do not end that command;
#   - text inside quotes or heredoc bodies (PR bodies, commit messages) is never taken
#     for a command;
#   - `sh -c '...'`, `bash -c '...'` and `eval ...` are checked recursively.
# If the command cannot be tokenized (unbalanced quotes), the old whole-string regex
# rules apply, so a parse failure can only make the guard stricter.
push_verdict=$(python3 - "$cmd" <<'PY'
import re, shlex, sys

SEPARATORS = {";", "&", "&&", "|", "||", "|&", ";;", "\n", "(", ")"}
SHELLS = {"sh", "bash", "zsh", "dash"}

def strip_heredocs(text):
    out, pending = [], []
    for line in text.split("\n"):
        if pending:
            if line.strip() == pending[0]:
                pending.pop(0)
            continue
        out.append(line)
        pending += [m.group(2) for m in re.finditer(r"<<-?\s*(['\"]?)([A-Za-z_][A-Za-z0-9_]*)\1", line)]
    return "\n".join(out)

def tokens(text):
    lex = shlex.shlex(strip_heredocs(text), posix=True, punctuation_chars="();<>|&\n")
    lex.whitespace = " \t\r"
    lex.whitespace_split = True
    return list(lex)

def is_sep(tok):
    return tok in SEPARATORS or (tok and set(tok) <= set(";&|\n") and "<" not in tok and ">" not in tok)

def is_redirect(tok):
    return tok and set(tok) <= set("<>&|") and ("<" in tok or ">" in tok)

def segments(toks):
    seg = []
    for i, tok in enumerate(toks):
        if is_sep(tok):
            yield seg, tok, toks[i + 1:]
            seg = []
        else:
            seg.append(tok)
    yield seg, None, []

def push_args(seg):
    """Arguments of `git [-C dir|-c k=v]... push ...` in this segment, or None."""
    for i, tok in enumerate(seg):
        if tok != "git":
            continue
        j = i + 1
        while j + 1 < len(seg) and seg[j] in ("-C", "-c"):
            j += 2
        if j < len(seg) and seg[j] == "push":
            args, k = [], j + 1
            while k < len(seg):
                t = seg[k]
                if is_redirect(t):
                    k += 2  # the operator and its target
                    continue
                if t.isdigit() and k + 1 < len(seg) and is_redirect(seg[k + 1]):
                    k += 1  # the fd number before `>&`
                    continue
                args.append(t)
                k += 1
            return args
    return None

def check(text, depth=0):
    toks = tokens(text)
    for seg, sep, rest in segments(toks):
        if depth < 3:
            for i, tok in enumerate(seg):
                if tok in SHELLS and i + 2 < len(seg) and seg[i + 1] == "-c":
                    reason = check(seg[i + 2], depth + 1)
                    if reason:
                        return reason
                if tok == "eval" and i + 1 < len(seg):
                    reason = check(" ".join(seg[i + 1:]), depth + 1)
                    if reason:
                        return reason
        args = push_args(seg)
        if args is None:
            continue
        for a in args:
            if a in ("--force", "--force-if-includes", "--mirror") or a.startswith("--force-with-lease") \
               or re.fullmatch(r"-[A-Za-z]*f[A-Za-z]*", a) or a.startswith("+"):
                return "force push rewrites shared history; merge origin/main into your branch instead"
        positional = [a for a in args if not a.startswith("-")]
        for ref in positional[1:]:
            dst = ref.split(":")[-1]
            if dst in ("main", "refs/heads/main"):
                return "never push to main; open a PR and label it 'land'"
        if sep in ("|", "|&") and rest and rest[0] in ("head", "tail"):
            return "never truncate git push output; run it bare or tee to a log"
    return ""

try:
    print(check(sys.argv[1]))
except ValueError:
    print("PARSE_ERROR")
PY
)
if [ "$push_verdict" = "PARSE_ERROR" ]; then
  if has '(^|[;&|[:space:]])git([[:space:]]+-[cC][[:space:]]+[^[:space:]]+)*[[:space:]]+push([[:space:];&|]|$)'; then
    has '[[:space:]](-f|--force|--force-with-lease|--mirror)([=[:space:]]|$)|[[:space:]]\+[^[:space:]]+' \
      && block "force push rewrites shared history; merge origin/main into your branch instead"
    has 'push([[:space:]]+-[^[:space:]]+)*[[:space:]]+[^[:space:]-]+[[:space:]]+(HEAD:)?(refs/heads/)?main([[:space:]]|$)' \
      && block "never push to main; open a PR and label it 'land'"
    has 'push[^|]*\|[[:space:]]*(head|tail)' \
      && block "never truncate git push output; run it bare or tee to a log"
  fi
elif [ -n "$push_verdict" ]; then
  block "$push_verdict"
fi

has '(^|[;&|[:space:]])(pkill[[:space:]]+(-[a-zA-Z]*f|--full)|killall[[:space:]])' \
  && block "pattern kills hit other agents' processes; record and kill only your own PIDs"

if has '(^|[;&|[:space:]])git[[:space:]]+stash([[:space:]]*($|[;&|])|[[:space:]]+pop)'; then
  block "the stash stack is shared across worktrees; commit WIP or use 'git stash push -u -m <unique-tag>' + 'git stash apply <sha>'"
fi

# Rule 1 judges the repository each tree-switching git command really runs in:
# guard_git_targets.py follows `cd <dir>` and `git -C <dir>`, so a branch switch in
# another repository is not blocked by this one's swarm, and `git -C <root> switch`
# is not missed. A target it cannot resolve is checked in both the session cwd and
# $CLAUDE_PROJECT_DIR. If the command does not tokenize, fall back to a pattern match on
# the session cwd.
base="${cwd:-${CLAUDE_PROJECT_DIR:-.}}"
targets=$(printf '%s' "$cmd" | python3 -I "$(dirname "$0")/guard_git_targets.py" "$base" "${CLAUDE_PROJECT_DIR:-}")
status=$?
if [ "$status" -ne 0 ]; then
  has '(^|[;&|[:space:]])git([[:space:]]+-[^[:space:]]+([[:space:]]+[^-[:space:]][^[:space:]]*)?)*[[:space:]]+(checkout|switch|restore|reset[[:space:]]+--hard|clean[[:space:]]+-[a-zA-Z]*f|rebase|pull[[:space:]]+--rebase)([[:space:]]|$)' \
    || exit 0
  targets="$base"
fi

while IFS= read -r dir; do
  [ -n "$dir" ] || continue
  # A directory that does not exist yet cannot be a shared root.
  git_dir=$(realpath "$(git -C "$dir" rev-parse --absolute-git-dir 2>/dev/null)" 2>/dev/null) || continue
  common_dir=$(cd "$dir" && realpath "$(git rev-parse --git-common-dir)") || continue
  # A linked worktree (its own git dir) is where switching belongs.
  [ "$git_dir" != "$common_dir" ] && continue
  swarm_active=$(git -C "$dir" worktree list --porcelain 2>/dev/null | grep -c '^worktree .*/\.claude/worktrees/')
  [ "${swarm_active:-0}" -eq 0 ] && continue
  block "a swarm is active in $dir (${swarm_active} worktrees); never switch or reset the shared root checkout. Use scripts/agent/wt <name> and work there"
done <<< "$targets"

exit 0
