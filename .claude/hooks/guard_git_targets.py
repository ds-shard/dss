"""Print the directory each tree-switching git command in a shell command runs in.

Used by guard-git.sh. Reads the command on stdin and the session cwd as argv[1].
Follows `cd <dir>` and `git -C <dir>` so the guard judges the repository the
command really touches, not the session's working directory. One line per
tree-switching invocation: checkout, switch, restore, reset --hard, clean -f,
rebase, pull --rebase. Exit 3 when the command cannot be tokenized (the caller
then falls back to a conservative pattern match on the session cwd).
"""

import os
import shlex
import sys

SEPARATORS = {";", "&&", "||", "|", "&", "(", ")", "\n"}


def is_switching(sub, args):
    if sub in ("checkout", "switch", "restore", "rebase"):
        return True
    if sub == "reset":
        return "--hard" in args
    if sub == "clean":
        return any(a.startswith("-") and not a.startswith("--") and "f" in a for a in args) or "--force" in args
    if sub == "pull":
        return "--rebase" in args or "-r" in args
    return False


def resolve(base, path):
    return os.path.normpath(os.path.join(base, os.path.expanduser(path)))


def main():
    cmd = sys.stdin.read()
    cwd = sys.argv[1] if len(sys.argv) > 1 else os.getcwd()
    segments = []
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
                if current:
                    segments.append(current)
                current = []
            else:
                current.append(tok)
        if current:
            segments.append(current)

    here = cwd
    for seg in segments:
        # Skip leading env assignments (FOO=1 git ...).
        i = 0
        while i < len(seg) and "=" in seg[i] and not seg[i].startswith("-") and seg[i].split("=", 1)[0].isidentifier():
            i += 1
        words = seg[i:]
        if not words:
            continue
        if words[0] == "cd":
            here = resolve(here, words[1]) if len(words) > 1 else os.path.expanduser("~")
            continue
        if words[0] != "git":
            continue
        target, j = here, 1
        while j < len(words) and words[j].startswith("-"):
            opt = words[j]
            if opt == "-C" and j + 1 < len(words):
                target = resolve(target, words[j + 1])
                j += 2
            elif opt == "-c" and j + 1 < len(words):
                j += 2
            else:
                j += 1
        if j < len(words) and is_switching(words[j], words[j + 1 :]):
            print(target)


if __name__ == "__main__":
    main()
