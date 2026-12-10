"""Print the directory each tree-switching git command in a shell command runs in.

Used by guard-git.sh. Reads the command on stdin, the session cwd as argv[1] and
the guarded project directory as argv[2].
Follows `cd <dir>` and `git -C <dir>` so the guard judges the repository the
command really touches, not the session's working directory. One line per
tree-switching invocation: checkout, switch, restore, reset --hard, clean -f,
rebase, pull --rebase.

It fails closed: whenever it cannot positively resolve a command, it prints the
directory it would run in if known, else both the session cwd and the guarded
project directory. That covers git behind
a wrapper (`bash -c`, `eval`, `env`, `xargs`, `then`, `do`, `{`), targets built
from variables or substitutions (`cd $X`, `git -C "$(...)"`), and repository
options it does not follow (`--git-dir`, `--work-tree`).
Exit 3 when a line cannot be tokenized (the caller then falls back to a pattern
match on the session cwd).
"""

import os
import re
import shlex
import sys

SEPARATORS = {";", "&&", "||", "|", "&", "(", ")"}
# Words that may precede the command itself in a segment.
PREFIXES = {"then", "do", "else", "elif", "{", "}", "!", "time", "nohup", "command", "exec"}
# Commands whose arguments are data, not commands that run.
DATA_COMMANDS = {"echo", "printf", "grep", "rg", "printenv", "true", "false", "#"}
# Global git options that take a separate value.
VALUE_OPTS = {"-c", "--namespace", "--config-env", "--super-prefix", "--list-cmds", "--attr-source"}
# Global git options that pick another repository: the target is unknown.
REPO_OPTS = {"--git-dir", "--work-tree"}
SWITCHING = re.compile(
    r"\b(checkout|switch|restore|rebase)\b|\breset\b.*--hard|\bclean\b.*(\s-[a-zA-Z]*f|--force)|\bpull\b.*(--rebase|\s-r\b)"
)
UNRESOLVED = re.compile(r"[$`*?~]")
# `git` as a word of its own (not git-rebase.md), possibly a path (/usr/bin/git).
GIT_WORD = re.compile(r"(?:^|[\s'\"`/(])git\s")


def is_switching(sub, args):
    if sub in ("checkout", "switch", "restore", "rebase"):
        return True
    if sub == "reset":
        return "--hard" in args
    if sub == "clean":
        return any(a.startswith("-") and not a.startswith("--") and "f" in a for a in args) or "--force" in args
    if sub == "pull":
        return "--rebase" in args or "-r" in args or any(a.startswith("--rebase=") for a in args)
    return False


def resolve(base, path):
    """The absolute directory, or None when it depends on the shell at run time."""
    if base is None:
        return None
    if path.startswith("~/") or path == "~":
        path = os.path.expanduser(path)
    if UNRESOLVED.search(path):
        return None
    return os.path.normpath(os.path.join(base, path))


def tokenize(cmd):
    """Yield (words, separator) per simple command; separators include "(" and ")"."""
    items = []
    for line in cmd.splitlines():
        try:
            lex = shlex.shlex(line, posix=True, punctuation_chars=";&|()")
            lex.whitespace_split = True
            tokens = list(lex)
        except ValueError:
            # Heredoc bodies and multi-line quotes do not tokenize per line. They are
            # data unless they mention git, in which case let the caller decide.
            if "git" in line:
                sys.exit(3)
            continue
        current = []
        for tok in tokens:
            if tok in SEPARATORS or set(tok) <= set(";&|()"):
                # "((" or ");" arrive as one token: split parentheses out.
                for part in re.findall(r"\(|\)|[;&|]+", tok):
                    items.append((current, part))
                    current = []
            else:
                current.append(tok)
        items.append((current, ";"))
    return items


def main():
    cmd = sys.stdin.read()
    cwd = sys.argv[1] if len(sys.argv) > 1 else os.getcwd()
    project = sys.argv[2] if len(sys.argv) > 2 and sys.argv[2] else cwd
    # Every directory the shell may be in at this point; None means unknown.
    here = [cwd]
    stack = []  # saved `here` at each "(" (subshell `cd` does not leak out)
    chain_base = None  # `here` before a `cd x && ...` chain narrowed it
    out = []

    def emit(targets):
        for t in targets:
            out.extend([t] if t is not None else [cwd, project])

    for words, sep in tokenize(cmd):
        i = 0
        while i < len(words) and (words[i] in PREFIXES or re.match(r"^[A-Za-z_][A-Za-z0-9_]*=", words[i])):
            i += 1
        words = words[i:]
        head = words[0] if words else ""
        if head == "env":  # env [-i] [NAME=value]... git ...
            j = 1
            while j < len(words) and (words[j].startswith("-") or "=" in words[j]):
                j += 1
            words, head = words[j:], (words[j] if j < len(words) else "")
        if head == "cd":
            arg = words[1] if len(words) > 1 else "~"
            moved = [None if arg == "-" else resolve(d, arg) for d in here]
            # Only `cd x && ...` is sure to run the next command in x; after `;`, `||`
            # or `&` a failed cd leaves the shell where it was.
            if sep == "&&":
                if chain_base is None:
                    chain_base = list(here)
                here = moved
            else:
                here = here + moved
        elif head in ("pushd", "popd"):
            here = [None]
        elif head == "git":
            targets, j, known = list(here), 1, True
            while j < len(words) and words[j].startswith("-"):
                opt = words[j].split("=", 1)[0]
                takes_value = "=" not in words[j]
                if opt == "-C" and j + 1 < len(words):
                    targets = [resolve(t, words[j + 1]) for t in targets]
                    j += 2
                elif opt in REPO_OPTS:
                    known = False
                    j += 2 if takes_value else 1
                elif opt in VALUE_OPTS and takes_value:
                    j += 2
                else:
                    j += 1
            if j < len(words) and is_switching(words[j], words[j + 1 :]):
                emit(targets if known else [None])
        elif head == "gh":
            # gh pr checkout / gh co / gh repo sync run git checkout in the cwd.
            rest = words[1:3]
            if rest[:2] == ["pr", "checkout"] or rest[:1] == ["co"] or rest[:2] == ["repo", "sync"]:
                emit(here)
        elif head and head not in DATA_COMMANDS:
            # git behind a wrapper (bash -c, eval, xargs, sudo, ssh, ...): judge it by its text.
            text = " ".join(words)
            if GIT_WORD.search(text) and SWITCHING.search(text):
                emit(here)
        if sep == "(":
            stack.append(list(here))
        elif sep == ")" and stack:
            here = stack.pop()
        elif sep != "&&" and chain_base is not None:
            # The `&&` chain ends here; the `cd` that narrowed it may have failed.
            here = chain_base + here
            chain_base = None

    print("\n".join(dict.fromkeys(out)))


if __name__ == "__main__":
    main()
