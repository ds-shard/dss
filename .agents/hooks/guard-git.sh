#!/usr/bin/env bash
# PreToolUse(Bash / run_command) guard for parallel agents (Claude Code & Antigravity agy).
#
# Blocks unsafe shell commands that corrupt other agents' work or rewrite shared history:
#   1. Branch/tree-switching commands run in a SHARED ROOT checkout (resolved through
#      `cd` and `git -C`, see guard_git_targets.py) while a swarm is active (any linked
#      worktree exists under .agents/worktrees/, .claude/worktrees/, or .gemini/; one whose
#      directory is gone, which git calls prunable, does not count).
#   2. Force pushes and pushes to main (merge origin/main into the branch instead).
#   3. `git push` piped through head/tail (truncation hides rejection reasons).
#   4. Pattern kills (`pkill -f`, `killall`) that can kill other agents' cargo/tests.
#   5. Bare `git stash` / `git stash pop` (the stash stack is shared by all worktrees).
#   6. In agy mode, mirrors `.claude/settings.json` deny (`sudo`, `rm -rf /`) and
#      `force_ask` (`cargo add/remove/update`, `gh pr merge/close`, `gh issue close`,
#      `git worktree remove`, `git branch -D`).
#
# Opt out for one session: NOTATREE_AGENT_GUARDS=0.
# Table tests:
#   bash .agents/hooks/guard-git.test.sh
#   bash .agents/hooks/test-guard-git.sh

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

parsed=$(printf '%s' "$input" | python3 -I "$(dirname "$0")/hook_io.py" guard "$fmt_arg" 2>/dev/null) || {
  if [ "$fmt_arg" = "agy" ]; then
    printf '{}\n'
  fi
  exit 0
}

{
  IFS= read -r fmt
  IFS= read -r cmd_b64
  IFS= read -r cwd_b64
  IFS= read -r ws_b64
} <<< "$parsed"

fmt="${fmt:-claude}"
dec_b64() {
  local val="${1#:}"
  [ -n "$val" ] || return 0
  printf '%s' "$val" | python3 -I -c 'import base64,sys; sys.stdout.write(base64.b64decode(sys.stdin.read()).decode("utf-8"))'
}

cmd=$(dec_b64 "${cmd_b64:-:}")
cwd=$(dec_b64 "${cwd_b64:-:}")
workspace=$(dec_b64 "${ws_b64:-:}")

allow_exit() {
  if [ "$fmt" = "agy" ]; then
    printf '{}\n'
  fi
  exit 0
}

deny_exit() {
  local reason="$1"
  if [ "$fmt" = "agy" ]; then
    local msg="[guard-git] BLOCKED: ${reason} (see .agents/guides/parallel-agents.md)"
    python3 -I -c 'import json,sys; print(json.dumps({"decision":"deny","reason":sys.argv[1]}))' "$msg"
    exit 0
  fi
  printf '[guard-git] BLOCKED: %s\n  command: %s\n  see .agents/guides/parallel-agents.md\n' "$reason" "$cmd" >&2
  exit 2
}

ask_exit() {
  local reason="$1"
  if [ "$fmt" = "agy" ]; then
    local msg="[guard-git] CONFIRMATION REQUIRED: ${reason}"
    python3 -I -c 'import json,sys; print(json.dumps({"decision":"force_ask","reason":sys.argv[1]}))' "$msg"
    exit 0
  fi
  exit 0
}

[ "${NOTATREE_AGENT_GUARDS:-1}" = "0" ] && allow_exit
[ -z "$cmd" ] && allow_exit

has() { printf '%s' "$cmd" | grep -Eq -- "$1"; }

# Tokenized shell analysis (handles quotes, heredocs, sh -c / bash -c / eval).
# Outputs two lines:
#   line 1: hard-deny reason (if any)
#   line 2: force-ask reason (if any, agy mode)
# Or single line "PARSE_ERROR" when unbalanced quotes/tokens prevent parsing.
verdicts=$(python3 -I - "$cmd" "$fmt" <<'PY'
import os, re, shlex, sys

SEPARATORS = {";", "&", "&&", "|", "||", "|&", ";;", "\n", "(", ")"}
SHELLS = {"sh", "bash", "zsh", "dash"}
PREFIXES = {"then", "do", "else", "elif", "{", "}", "!", "time", "nohup", "command", "exec"}
ENV_ASSIGN = re.compile(r"^[A-Za-z_][A-Za-z0-9_]*=")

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

def strip_redirects(seg):
    out, k = [], 0
    while k < len(seg):
        t = seg[k]
        if is_redirect(t):
            k += 2
            continue
        if t.isdigit() and k + 1 < len(seg) and is_redirect(seg[k + 1]):
            k += 1
            continue
        out.append(t)
        k += 1
    return out

def unwrap_head(seg):
    """Strip shell prefixes, env assignments, and transparent wrappers to find command words."""
    words = strip_redirects(seg)
    i = 0
    while i < len(words):
        w = words[i]
        if w in PREFIXES or ENV_ASSIGN.match(w):
            i += 1
            continue
        base = os.path.basename(w)
        if base == "env":
            i += 1
            while i < len(words) and (words[i].startswith("-") or ENV_ASSIGN.match(words[i])):
                i += 1
            continue
        if w == "scripts/agent/run" or w.endswith("/scripts/agent/run"):
            i += 1
            continue
        if base == "timeout":
            i += 1
            while i < len(words) and words[i].startswith("-"):
                if words[i] in ("-s", "--signal", "-k", "--kill-after") and i + 1 < len(words):
                    i += 2
                else:
                    i += 1
            if i < len(words):
                i += 1  # duration
            continue
        if base == "nix" and i + 1 < len(words) and words[i + 1] == "develop":
            j = i + 2
            while j < len(words):
                if words[j] in ("--command", "-c"):
                    i = j + 1
                    break
                j += 1
            else:
                break
            continue
        break
    return words[i:]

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
                    k += 2
                    continue
                if t.isdigit() and k + 1 < len(seg) and is_redirect(seg[k + 1]):
                    k += 1
                    continue
                args.append(t)
                k += 1
            return args
    return None

def git_subcmd(words):
    """Return (subcommand, remaining_args) for a `git ...` command, or (None, [])."""
    if not words or os.path.basename(words[0]) != "git":
        return None, []
    j = 1
    val_opts = {"-C", "-c", "--git-dir", "--work-tree", "--namespace", "--config-env", "--super-prefix", "--attr-source"}
    while j < len(words) and words[j].startswith("-"):
        opt = words[j].split("=", 1)[0]
        if opt in val_opts and "=" not in words[j] and j + 1 < len(words):
            j += 2
        else:
            j += 1
    if j >= len(words):
        return None, []
    return words[j], words[j + 1:]

def is_rm_root(words):
    if not words or os.path.basename(words[0]) != "rm":
        return False
    recursive = False
    force = False
    targets = []
    after_dd = False
    for a in words[1:]:
        if not after_dd and a == "--":
            after_dd = True
            continue
        if not after_dd and a.startswith("--"):
            if a == "--recursive":
                recursive = True
            elif a == "--force":
                force = True
            continue
        if not after_dd and a.startswith("-") and len(a) > 1:
            if "r" in a or "R" in a:
                recursive = True
            if "f" in a:
                force = True
            continue
        targets.append(a)
    if not (recursive and force):
        return False
    for t in targets:
        if t.startswith("/") and (os.path.normpath(t) == "/" or t.rstrip("/") == "/*"):
            return True
    return False

def check_ask(words):
    if not words:
        return ""
    head = os.path.basename(words[0])
    if head == "cargo":
        j = 1
        val_opts = {"-C", "--manifest-path", "--target-dir", "--color", "--config", "-Z", "--package", "-p"}
        while j < len(words):
            w = words[j]
            if w.startswith("+"):
                j += 1
                continue
            if w.startswith("-"):
                opt = w.split("=", 1)[0]
                if opt in val_opts and "=" not in w and j + 1 < len(words):
                    j += 2
                else:
                    j += 1
                continue
            if w in ("add", "remove", "update"):
                return f"`cargo {w}` changes Cargo dependencies/lockfile"
            break
    elif head == "gh":
        pos = []
        j = 1
        val_opts = {"-R", "--repo"}
        while j < len(words):
            w = words[j]
            if w.startswith("-"):
                opt = w.split("=", 1)[0]
                if opt in val_opts and "=" not in w and j + 1 < len(words):
                    j += 2
                else:
                    j += 1
                continue
            pos.append(w)
            j += 1
        if len(pos) >= 2 and (pos[0], pos[1]) in (("pr", "merge"), ("pr", "close"), ("issue", "close")):
            return f"`gh {pos[0]} {pos[1]}` mutates PR/issue state"
    elif head == "git":
        sub, args = git_subcmd(words)
        if sub == "worktree":
            pos = [a for a in args if not a.startswith("-")]
            if pos and pos[0] == "remove":
                return "`git worktree remove` deletes a worktree"
        elif sub == "branch":
            flags = []
            for a in args:
                if a == "--":
                    break
                if a.startswith("-"):
                    flags.append(a)
            has_D = any(
                f == "-D" or (f.startswith("-") and not f.startswith("--") and "D" in f)
                for f in flags
            )
            has_del = any(
                f == "--delete" or (f.startswith("-") and not f.startswith("--") and "d" in f)
                for f in flags
            )
            has_force = any(
                f == "--force" or (f.startswith("-") and not f.startswith("--") and "f" in f)
                for f in flags
            )
            if has_D or (has_del and has_force):
                return "`git branch -D` force-deletes a branch"
    return ""

def check(text, fmt, depth=0):
    toks = tokens(text)
    deny_reason = ""
    ask_reason = ""
    for seg, sep, rest in segments(toks):
        if depth < 3:
            for i, tok in enumerate(seg):
                if os.path.basename(tok) in SHELLS and i + 2 < len(seg) and (
                    seg[i + 1] == "-c"
                    or (seg[i + 1].startswith("-") and not seg[i + 1].startswith("--") and seg[i + 1].endswith("c"))
                ):
                    d, a = check(seg[i + 2], fmt, depth + 1)
                    if d and not deny_reason:
                        deny_reason = d
                    if a and not ask_reason:
                        ask_reason = a
                if tok == "eval" and i + 1 < len(seg):
                    d, a = check(" ".join(seg[i + 1:]), fmt, depth + 1)
                    if d and not deny_reason:
                        deny_reason = d
                    if a and not ask_reason:
                        ask_reason = a
        args = push_args(seg)
        if args is not None:
            for a in args:
                if a in ("--force", "--force-if-includes", "--mirror") or a.startswith("--force-with-lease") \
                   or re.fullmatch(r"-[A-Za-z]*f[A-Za-z]*", a) or a.startswith("+"):
                    if not deny_reason:
                        deny_reason = "force push rewrites shared history; merge origin/main into your branch instead"
            positional = [a for a in args if not a.startswith("-")]
            for ref in positional[1:]:
                dst = ref.split(":")[-1]
                if dst in ("main", "refs/heads/main") and not deny_reason:
                    deny_reason = "never push to main; open a PR and label it 'land'"
            if sep in ("|", "|&") and rest and rest[0] in ("head", "tail") and not deny_reason:
                deny_reason = "never truncate git push output; run it bare or tee to a log"

        if fmt == "agy":
            words = unwrap_head(seg)
            if words:
                head = os.path.basename(words[0])
                if head == "sudo" and not deny_reason:
                    deny_reason = "sudo is not permitted by agent policy"
                if is_rm_root(words) and not deny_reason:
                    deny_reason = "rm with recursive+force targeting / is forbidden"
                if not ask_reason:
                    ask_reason = check_ask(words)
    return deny_reason, ask_reason

try:
    d, a = check(sys.argv[1], sys.argv[2])
    print(d)
    print(a)
except ValueError:
    print("PARSE_ERROR")
PY
)

verdict_first=${verdicts%%$'\n'*}
if [ "$verdict_first" = "PARSE_ERROR" ]; then
  if has '(^|[;&|[:space:]])git([[:space:]]+-[cC][[:space:]]+[^[:space:]]+)*[[:space:]]+push([[:space:];&|]|$)'; then
    has '[[:space:]](-f|--force|--force-with-lease|--mirror)([=[:space:]]|$)|[[:space:]]\+[^[:space:]]+' \
      && deny_exit "force push rewrites shared history; merge origin/main into your branch instead"
    has 'push([[:space:]]+-[^[:space:]]+)*[[:space:]]+[^[:space:]-]+[[:space:]]+(HEAD:)?(refs/heads/)?main([[:space:]]|$)' \
      && deny_exit "never push to main; open a PR and label it 'land'"
    has 'push[^|]*\|[[:space:]]*(head|tail)' \
      && deny_exit "never truncate git push output; run it bare or tee to a log"
  fi
  if [ "$fmt" = "agy" ]; then
    has '(^|[;&|[:space:]])sudo([[:space:];&|]|$)' && deny_exit "sudo is not permitted by agent policy"
  fi
  ask_verdict=""
else
  deny_verdict="$verdict_first"
  ask_verdict=${verdicts#*$'\n'}
  [ "$ask_verdict" = "$verdict_first" ] && ask_verdict=""
  if [ -n "$deny_verdict" ]; then
    deny_exit "$deny_verdict"
  fi
fi

has '(^|[;&|[:space:]])(pkill[[:space:]]+(-[a-zA-Z]*f|--full)|killall[[:space:]])' \
  && deny_exit "pattern kills hit other agents' processes; record and kill only your own PIDs"

if has '(^|[;&|[:space:]])git[[:space:]]+stash([[:space:]]*($|[;&|])|[[:space:]]+pop)'; then
  deny_exit "the stash stack is shared across worktrees; commit WIP or use 'git stash push -u -m <unique-tag>' + 'git stash apply <sha>'"
fi

# Rule 1 judges the repository each tree-switching git command really runs in:
# guard_git_targets.py follows `cd <dir>` and `git -C <dir>`.
fallback_root=$(cd "$(dirname "$0")/../.." && pwd -P)
project_dir="${CLAUDE_PROJECT_DIR:-${workspace:-${cwd:-$fallback_root}}}"
base="${cwd:-$project_dir}"
targets=$(printf '%s' "$cmd" | python3 -I "$(dirname "$0")/guard_git_targets.py" "$base" "$project_dir")
status=$?
if [ "$status" -ne 0 ]; then
  if has '(^|[;&|[:space:]])git([[:space:]]+-[^[:space:]]+([[:space:]]+[^-[:space:]][^[:space:]]*)?)*[[:space:]]+(checkout|switch|restore|reset[[:space:]]+--hard|clean[[:space:]]+-[a-zA-Z]*f|rebase|pull[[:space:]]+--rebase)([[:space:]]|$)'; then
    targets="$base"
  else
    targets=""
  fi
fi

while IFS= read -r dir; do
  [ -n "$dir" ] || continue
  git_dir=$(realpath "$(git -C "$dir" rev-parse --absolute-git-dir 2>/dev/null)" 2>/dev/null) || continue
  common_dir=$(cd "$dir" && realpath "$(git rev-parse --git-common-dir)") || continue
  [ "$git_dir" != "$common_dir" ] && continue
  swarm_active=$(git -C "$dir" worktree list --porcelain 2>/dev/null | awk '
    /^worktree / { linked = $0 ~ /\/(\.agents\/worktrees|\.claude\/worktrees|\.gemini)\//; gone = 0 }
    /^prunable/ { gone = 1 }
    /^$/ { n += linked && !gone; linked = 0 }
    END { print n + 0 }')
  [ "${swarm_active:-0}" -eq 0 ] && continue
  deny_exit "a swarm is active in $dir (${swarm_active} worktrees); never switch or reset the shared root checkout. Use scripts/agent/wt <name> and work there"
done <<< "$targets"

if [ "$fmt" = "agy" ] && [ -n "${ask_verdict:-}" ]; then
  ask_exit "$ask_verdict"
fi

allow_exit
