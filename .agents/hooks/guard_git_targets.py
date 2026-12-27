"""Print the directory each tree-switching git command in a shell command runs in.

Used by guard-git.sh. Reads the command on stdin, the session cwd as argv[1] and
the guarded project directory as argv[2].
Follows `cd <dir>`, `git -C <dir>` and plain `NAME=value` variables so the guard judges
the repository the command really touches, not the session's working directory. One line
per tree-switching invocation: checkout, switch, restore, reset --hard, clean -f,
rebase, pull --rebase.

It fails closed: whenever it cannot positively resolve a command, it prints the
directory it would run in if known, else both the session cwd and the guarded
project directory. That covers git behind
a wrapper (`bash -c`, `eval`, `env`, `xargs`, `then`, `do`, `{`), targets built
from substitutions or variables it cannot be sure of (`git -C "$(...)"`), a `cd` that
may not run or may fail, and repository options it does not follow (`--git-dir`,
`--work-tree`).
Exit 3 when the command cannot be tokenized (the caller then falls back to a pattern
match on the session cwd).
Tests: guard_git_targets.test.py.
"""

import os
import re
import shlex
import sys

PUNCTUATION = ";&|()<>"
# A run of punctuation, split into redirections, parentheses and separators.
PARTS = re.compile(r"&>>?|[<>]+[&|]?|\(|\)|[;&|]+")
PIPES = {"|", "|&"}
# After these the command goes on, even on the next line.
CONTINUES = PIPES | {"&&", "||"}
# After these the next command runs whatever the one before did.
STARTS = {";", "&", "("}
# Words that may precede the command itself in a segment.
PREFIXES = {"then", "do", "else", "elif", "{", "}", "!", "time", "nohup", "command", "exec"}
OPENERS = {"if", "while", "until", "for", "case", "select"}
CLOSERS = {"fi", "done", "esac"}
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
HEREDOC = re.compile(r"(?<!<)<<(?!<)-?\s*(['\"]?)([A-Za-z_][A-Za-z0-9_]*)\1")
# A command that runs what it reads (`bash <<EOF`), not a file named x.sh.
RUNS_ITS_INPUT = re.compile(r"(?:^|[\s;&|(/\"'])(?:(?:ba|z|da|s)?sh|eval|source|xargs)(?=[\s<]|$)")
SUBSTITUTED_GIT = re.compile(r"(?:\$\(|`)[^)`]*\bgit\s")
ASSIGNMENT = re.compile(r"^([A-Za-z_][A-Za-z0-9_]*)=(.*)$", re.S)
VARIABLE = re.compile(r"\$(?:([A-Za-z_]\w*)|\{([A-Za-z_]\w*)\})")
MID_WORD_HASH = "\ue000"


class Unbalanced(ValueError):
    """The command has a quote that never closes; holds the text from its line on."""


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


def can_enter(path):
    return path is not None and os.path.isdir(path) and os.access(path, os.X_OK)


def strip_heredocs(lines):
    """Drop heredoc bodies: they are data, unless a shell reads them."""
    out, i = [], 0
    while i < len(lines):
        line = lines[i]
        out.append(line)
        i += 1
        if RUNS_ITS_INPUT.search(line):
            continue
        for match in HEREDOC.finditer(line):
            end = next((j for j in range(i, len(lines)) if lines[j].strip() == match[2]), None)
            if end is None:  # not a heredoc after all: drop nothing
                break
            # Without quotes around the delimiter, the shell runs `$(...)` in the body.
            if not match[1] and any(SUBSTITUTED_GIT.search(b) and SWITCHING.search(b) for b in lines[i:end]):
                out.append("eval git switch")
            i = end + 1
    return out


def lex(text):
    # shlex takes any `#` for a comment; the shell only one that starts a word (`.#pkg` does not).
    text = re.sub(r"(?<=[^\s;&|()])#", MID_WORD_HASH, text)
    lexer = shlex.shlex(text, posix=True, punctuation_chars=PUNCTUATION)
    lexer.whitespace_split = True
    return [tok.replace(MID_WORD_HASH, "#") for tok in lexer]


def is_continued(text):
    """Whether a backslash at the end of `text` (already cut) joins the next line: not in a comment."""
    try:
        return lex(text + " _")[-1:] == ["_"]
    except ValueError:
        return True


def logical_lines(lines):
    """Yield the tokens of each line, joined with those a quote or a backslash continues it on."""
    text, in_quote = "", False
    for line in lines:
        text += line
        if (len(text) - len(text.rstrip("\\"))) % 2 and is_continued(text[:-1]):
            text, in_quote = text[:-1], False
            continue
        if in_quote and "'" not in line and '"' not in line:
            text += "\n"
            continue
        try:
            tokens = lex(text)
        except ValueError:
            text, in_quote = text + "\n", True
            continue
        yield tokens
        text, in_quote = "", False
    if text.strip():
        raise Unbalanced(text)


def lines_that_matter(lines):
    """The logical lines, without an unreadable end that never mentions git."""
    try:
        yield from logical_lines(lines)
    except Unbalanced as rest:
        if "git" in str(rest):
            raise


def tokenize(lines):
    """The (words, separator) of each simple command, without redirections; separators include "(" and ")"."""
    items = []
    for tokens in lines_that_matter(lines):
        words, is_file = [], False
        for tok in tokens:
            if tok and set(tok) <= set(PUNCTUATION):
                for part in PARTS.findall(tok):
                    if part[0] in "<>" or part.startswith("&>"):
                        if words and words[-1].isdigit():  # the 2 of `2>&1`
                            words.pop()
                        is_file = True
                    else:
                        items.append((words, part))
                        words, is_file = [], False
            elif is_file:
                is_file = False
            else:
                words.append(tok)
        if words or not items or items[-1][1] not in CONTINUES:
            items.append((words, ";"))
    return items


def is_settled(name, text):
    """Whether `name` has one value in the whole command: set once, by a plain assignment."""
    word = re.escape(name)
    return (
        len(re.findall(rf"(?<![\w$-]){word}\+?=", text)) == 1
        and not re.search(rf"\b(?:for|select)\s+{word}\b", text)
        and not re.search(rf"\b(?:read|unset|getopts|mapfile|readarray|printf\s+-v)\b[^;\n|&]*(?<![\w${{]){word}\b", text)
        and not re.search(rf"'\$\{{?{word}\b", text)  # quoted, it is no variable
    )


def expand(path, known):
    return VARIABLE.sub(lambda m: known.get(m[1] or m[2], m[0]), path)


def merge(*dirs):
    return list(dict.fromkeys(d for group in dirs for d in group))


def switch_targets(cmd, cwd, project):
    """The directories the tree-switching git commands of `cmd` run in, or may run in."""
    lines = strip_heredocs(cmd.split("\n"))
    text = "\n".join(lines)
    # Every directory the shell may be in at this point; None means unknown.
    here = [cwd]
    known = {}  # variables with a value that is sure
    chain_base = None  # `here` before a `cd x && ...` chain narrowed it
    stack = []  # the three above, saved at each "(": a subshell leaks nothing out
    depth = 0  # open `if`, loops, `case` and `{`: what they hold may not run
    removes = False  # a directory seen on disk now may be gone when `cd` runs
    before = ";"
    out = []

    def emit(targets):
        for t in targets:
            out.extend([t] if t is not None else [cwd, project])

    for words, sep in tokenize(lines):
        i = 0
        while i < len(words) and (words[i] in PREFIXES or ASSIGNMENT.match(words[i])):
            depth += {"{": 1, "}": -1}.get(words[i], 0)
            i += 1
        assigned, words = words[:i], words[i:]
        head = words[0] if words else ""
        # It runs whatever came before, and in this shell rather than in a subshell of its own.
        runs_here = before in STARTS and depth <= 0 and sep not in PIPES and sep != "&"
        if not words and runs_here and sep != "(":
            for match in filter(None, map(ASSIGNMENT.match, assigned)):
                value = expand(match[2], known)
                if "$" not in value and "`" not in value and is_settled(match[1], text):
                    known[match[1]] = value
        if head == "env":  # env [-i] [NAME=value]... git ...
            j = 1
            while j < len(words) and (words[j].startswith("-") or "=" in words[j]):
                j += 1
            words, head = words[j:], (words[j] if j < len(words) else "")
        if head == "cd":
            arg = expand(words[1], known) if len(words) > 1 else "~"
            moved = [None if arg == "-" else resolve(d, arg) for d in here]
            if runs_here and not removes and all(map(can_enter, moved)):
                here = merge(moved)
            # Any other `cd` may fail or not run at all: only `cd x && ...` is sure to run the
            # next command in x; after `;`, `||` or `&` the shell may still be where it was.
            elif sep == "&&":
                if chain_base is None:
                    chain_base = here
                here = merge(moved)
            else:
                here = merge(here, moved)
        elif head in ("pushd", "popd"):
            here = [None]
        elif head == "git":
            targets, j, resolvable = here, 1, True
            while j < len(words) and words[j].startswith("-"):
                opt = words[j].split("=", 1)[0]
                takes_value = "=" not in words[j]
                if opt == "-C" and j + 1 < len(words):
                    targets = [resolve(t, expand(words[j + 1], known)) for t in targets]
                    j += 2
                elif opt in REPO_OPTS:
                    resolvable = False
                    j += 2 if takes_value else 1
                elif opt in VALUE_OPTS and takes_value:
                    j += 2
                else:
                    j += 1
            if j < len(words) and is_switching(words[j], words[j + 1 :]):
                emit(targets if resolvable else [None])
            removes |= words[j : j + 2] in (["worktree", "remove"], ["worktree", "move"])
        elif head == "gh":
            # gh pr checkout / gh co / gh repo sync run git checkout in the cwd.
            rest = words[1:3]
            if rest[:2] == ["pr", "checkout"] or rest[:1] == ["co"] or rest[:2] == ["repo", "sync"]:
                emit(here)
        elif head and head not in DATA_COMMANDS:
            # git behind a wrapper (bash -c, eval, xargs, sudo, ssh, ...): judge it by its text.
            wrapped = " ".join(words)
            if GIT_WORD.search(wrapped) and SWITCHING.search(wrapped):
                emit(here)
            depth += (head in OPENERS) - (head in CLOSERS)
            removes |= head in ("rmdir", "mv") or (
                head == "rm" and any(re.match(r"-\w*[rR]|--recursive$", a) for a in words[1:])
            )
            if head in (".", "source", "eval"):  # may set any variable
                known = {}
        if sep == "(":
            stack.append((here, known, chain_base))
            known, chain_base = dict(known), None
        elif sep == ")" and stack:
            here, known, chain_base = stack.pop()
        elif sep != "&&" and chain_base is not None:
            # The `&&` chain ends here; the `cd` that narrowed it may have failed.
            here = merge(chain_base, here)
            chain_base = None
        before = sep

    return merge(out)


def main():
    cwd = sys.argv[1] if len(sys.argv) > 1 else os.getcwd()
    project = sys.argv[2] if len(sys.argv) > 2 and sys.argv[2] else cwd
    try:
        print("\n".join(switch_targets(sys.stdin.read(), cwd, project)))
    except Unbalanced:
        sys.exit(3)


if __name__ == "__main__":
    main()
