#!/usr/bin/env python3
"""Table test of guard_git_targets.py, run by guard-git.test.sh.

Each command starts in the shared checkout {S}. `stays` means a tree-switching git command
runs there or may run there, so the guard must judge it; `leaves` means none can.
{O} is another repository, {N} does not exist.
"""

import importlib.util
import os
import sys
import tempfile

spec = importlib.util.spec_from_file_location(
    "targets", os.path.join(os.path.dirname(os.path.abspath(__file__)), "guard_git_targets.py")
)
targets = importlib.util.module_from_spec(spec)
sys.dont_write_bytecode = True
spec.loader.exec_module(targets)

LEAVES = [
    # a `cd` to a directory that is there holds for all that follows
    "cd {O}; git switch x",
    "cd {O}\ngit switch x",
    "cd {O} && git status | head -3; git switch x",
    "cd {O} && git status && git log; git switch x",
    "cd {O} && ls || git switch x",
    "cd {O} && (git status); git switch x",
    "cd {O} 2>/dev/null || exit 1; git switch x",
    "rm -f log; cd {O}; git switch x",
    "cd {O}; rm -rf target; git checkout -q f",
    "(cd {O}; git switch x)",
    # a chain goes on over a redirection and a line break
    "test -d x && cd {O} && make 2>&1 && git switch x",
    "test -d x && cd {O} &&\n  git switch x",
    # variables
    "W={O}; git -C $W switch x",
    'W={O}\ncd "$W" && git switch x',
    "R={T}; W=${{R}}/other; git -C $W checkout -- f",
    "W={O}; for f in $W/*; do echo $f; done; git -C $W switch x",
    # data that mentions git, or that no line-by-line reader can tokenize
    "cd {O}\ncat > s.sh <<'EOF'\ncd \"$(dirname \"$0\")/..\"\nit's git checkout main\nEOF\ngit switch x",
    "cd {O}\npython3 - <<'EOF'\ns = 'git checkout main'\nEOF\ngit switch x",
    "cd {O} && git commit -m \"it's git\n\nover some lines\" && git checkout -q f",
    "cd {O} && git commit -m \"$(cat <<'EOF'\nit's done\nEOF\n)\" && git checkout -q f",
    "cd {O} # it's git's\ngit switch x",
    "cd {O} && nix build .#pkg && git switch x",
    "echo 'git switch x'",
]
STAYS = [
    "git switch x",
    # a `cd` that fails, may not run, or runs in a shell of its own
    "cd {N}; git switch x",
    "cd {N} && ls; git switch x",
    "cd {N} && ls || git switch x",
    "cd {N} && (cd {O}; ls); git switch x",
    "[ -d x ] && cd {O}; git switch x",
    "true || cd {O}; git switch x",
    "if false; then cd {O}; fi; git switch x",
    "for i in $(ls); do cd {O}; done; git switch x",
    "f() {{ cd {O}; }}; git switch x",
    "{{ cd {O} && ls; }}; git switch x",
    "cd {O} | cat; git switch x",
    "cd {O} & git switch x",
    "(cd {O}); git switch x",
    "(cd {O} && git status) && git switch x",
    "rm -rf {O}; cd {O}; git switch x",
    "git worktree remove {O}; cd {O}; git switch x",
    "cd {O}; cd -; git switch x",
    "cd {O}; cd {S}; git switch x",
    # variables that may hold something else
    "W={S}; cd {O} && git -C $W switch x",
    "W={O}; W={S}; git -C $W switch x",
    "W={O} git -C $W switch x",
    "W={O}; for W in a b; do git -C $W switch x; done",
    "W={O}; read -r W; git -C $W switch x",
    "[ -d x ] && W={O}; git -C $W switch x",
    "(W={O}); git -C $W switch x",
    "W={O}; . ./env.sh; git -C $W switch x",
    "W=$(pwd); git -C $W switch x",
    "W={O}; cd '$W'; git switch x",
    "git -C $UNSET switch x",
    # heredocs that a shell runs, and what only looks like one
    "bash <<'EOF'\ngit switch x\nEOF",
    "cat <<'EOF' | sh\ngit switch x\nEOF",
    "cat <<EOF\n$(git switch x)\nEOF",
    "cat <<< word\ngit switch x",
    'grep "<<EOF" f\ngit switch x',
    # lines
    "git \\\n switch x",
    "# a note \\\ngit switch x",
    "ls # a note\ngit switch x",
    "nix build .#pkg && git switch x",
    "git commit -m \"it's\nlong\"\ngit switch x",
    "git status 2>&1; git switch x",
]


def main():
    fails = 0
    with tempfile.TemporaryDirectory() as tmp:
        dirs = {"T": tmp, "S": f"{tmp}/shared", "O": f"{tmp}/other", "N": f"{tmp}/nowhere"}
        os.mkdir(dirs["S"])
        os.mkdir(dirs["O"])
        for want, cases in (("leaves", LEAVES), ("stays", STAYS)):
            for case in cases:
                cmd = case.format(**dirs)
                try:
                    found = targets.switch_targets(cmd, dirs["S"], dirs["S"])
                    got = "stays" if dirs["S"] in found else "leaves"
                except targets.Unbalanced:
                    got = "unbalanced"
                if got != want:
                    print(f"guard_git_targets.test: expected {want}, got {got}: {cmd!r}", file=sys.stderr)
                    fails += 1
    return min(fails, 1)


if __name__ == "__main__":
    sys.exit(main())
