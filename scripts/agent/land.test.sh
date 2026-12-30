#!/usr/bin/env bash
# Self-test for scripts/agent/land verdict() with GitHub Merge Queue.
# Uses a stub `gh` on PATH in a throwaway temp dir; makes no network calls.

set -euo pipefail

script="$(cd "$(dirname "$0")" && pwd)/land"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

mkdir -p "$tmp/bin"
cat >"$tmp/bin/gh" <<'STUB'
#!/usr/bin/env bash
set -euo pipefail
state_dir="${STUB_STATE_DIR:?}"
echo "$*" >>"$state_dir/calls"

case "${1:-} ${2:-}" in
  "pr view")
    printf '%s\n' "$STUB_PR_VIEW_1"
    exit "${STUB_PR_VIEW_1_RC:-0}"
    ;;
  "pr list") printf '%s\n' "$STUB_PR_LIST" ;;
  "pr edit")
    while [ $# -gt 0 ]; do
      [ "$1" != --body-file ] || cat "$2" >"$state_dir/body"
      shift
    done
    ;;
  "pr create")
    while [ $# -gt 0 ]; do
      [ "$1" != --body-file ] || cat "$2" >"$state_dir/body"
      shift
    done
    echo "https://github.com/ds-shard/dss/pull/999"
    ;;
  "pr comment") ;;
  "pr close") ;;
  "api graphql")
    default_gql='{}'
    printf '%s\n' "${STUB_GRAPHQL:-$default_gql}"
    ;;
  "api repos/{owner}/{repo}/compare/"*) echo "${STUB_BEHIND_BY:-0}" ;;
  *)
    echo "unexpected gh call: $*" >&2
    exit 99
    ;;
esac
STUB
chmod +x "$tmp/bin/gh"

pr_json() {
  local state=$1 mergeable=${2:-MERGEABLE}
  printf '{"state":"%s","isDraft":false,"mergeable":"%s","labels":[{"name":"land"}],"statusCheckRollup":[{"name":"check","status":"COMPLETED","conclusion":"SUCCESS"}],"baseRefName":"main","headRefOid":"deadbeef"}' "$state" "$mergeable"
}

fail=0
run_case() {
  local name=$1 mode=$2 want_rc=$3 want_sub=$4
  local want_compare=$5 want_views=$6
  local cdir="$tmp/case_$RANDOM$RANDOM"
  mkdir -p "$cdir"

  local out rc=0
  out=$(
    PATH="$tmp/bin:$PATH" \
    STUB_STATE_DIR="$cdir" \
    bash "$script" "$mode" 225 --deadline 0 2>&1
  ) || rc=$?

  local compare_calls view_calls
  compare_calls=$(grep -c '^api repos/{owner}/{repo}/compare/' "$cdir/calls" 2>/dev/null || true)
  view_calls=$(grep -c '^pr view ' "$cdir/calls" 2>/dev/null || true)

  if [ "$rc" -ne "$want_rc" ] || [[ "$out" != *"$want_sub"* ]] \
    || [ "$compare_calls" -ne "$want_compare" ] || [ "$view_calls" -ne "$want_views" ]; then
    printf 'FAIL [%s]: rc=%s (want %s) compare=%s (want %s) views=%s (want %s) out=%q (want substr %q)\n' \
      "$name" "$rc" "$want_rc" "$compare_calls" "$want_compare" "$view_calls" "$want_views" "$out" "$want_sub"
    fail=1
  fi
}

# 1. Already MERGED
STUB_PR_VIEW_1=$(pr_json MERGED) \
  run_case "watch already merged" --watch 0 "merged" 0 1

# 2. CLOSED without landing
STUB_PR_VIEW_1=$(pr_json CLOSED) \
  run_case "watch closed without landing" --watch 4 "closed without landing" 0 1

# 3. OPEN waiting on land.yml / merge queue (never calls compare)
STUB_PR_VIEW_1=$(pr_json OPEN) \
  run_case "status open waiting" --status 0 "1 waiting on: land.yml / merge queue" 0 1

# 4. Merge conflict still stops the watcher
STUB_PR_VIEW_1=$(pr_json OPEN CONFLICTING) \
  run_case "watch conflicting" --watch 3 "conflict" 0 1

# 5. GitHub does not answer, or answers nothing: --watch waits on, here to its deadline
for rc in 0 1; do
  answer=""
  [ "$rc" -ne 0 ] && answer="not json"
  STUB_PR_VIEW_1=$answer STUB_PR_VIEW_1_RC=$rc \
    run_case "watch no answer rc=$rc" --watch 124 "waiting on: GitHub" 0 1
done

# 6. A report that fails or is cancelled holds nothing back; a gate does, by its last run
checks_json() {
  local json
  json=$(pr_json OPEN)
  printf '%s' "${json/\[\{\"name\":\"check\"*\}\],\"base/[$1],\"base}"
}
check() { printf '{"name":"%s","status":"COMPLETED","conclusion":"%s","startedAt":"%s"}' "$1" "$2" "$3"; }
gate="Structural Ratchets (xtask guards)"
STUB_PR_VIEW_1=$(checks_json "$(check "Compare base and head (uo-bench)" CANCELLED 1)") \
  run_case "a cancelled report" --status 0 "1 waiting on: land.yml / merge queue" 0 1
STUB_PR_VIEW_1=$(checks_json "$(check "$gate" FAILURE 1)") \
  run_case "a failed gate" --watch 3 "failed checks: $gate" 0 1
STUB_PR_VIEW_1=$(checks_json "$(check "$gate" SUCCESS 2),$(check "$gate" CANCELLED 1)") \
  run_case "a gate run again" --status 0 "1 waiting on: land.yml / merge queue" 0 1

# 7. The watcher knows every check land.yml asks for: it reads them as `statusOf('<name>')`
land_yml="$(dirname "$script")/../../.github/workflows/land.yml"
asked=$(grep -o "statusOf(" "$land_yml" | wc -l)
known=$(grep -oE "statusOf\('[^']+'\)" "$land_yml" | wc -l)
if [ "$asked" -eq 0 ] || [ "$asked" -ne "$known" ]; then
  echo "FAIL [gates of land.yml]: it asks for $asked checks, scripts/agent/land reads $known"
  fail=1
fi

# 7b. What land.yml does with a PR that left the queue. The runners of GitHub have node.
if command -v node >/dev/null; then
  node "$(dirname "$script")/land_yml.test.mjs" "$land_yml" || fail=1
else
  echo "land: no node here, so the cases of land.yml did not run"
fi

# 8. A stack lands by its last PR, or nothing changes
item() { # number head base [body] [label] [draft]
  local label=""
  [ -z "${5:-}" ] || label="{\"name\":\"$5\"}"
  printf '{"number":%s,"title":"Part %s","body":"%s","isDraft":%s,"labels":[%s],"headRefName":"%s","headRefOid":"sha%s","baseRefName":"%s","isCrossRepository":false}' \
    "$1" "$1" "${4:-}" "${6:-false}" "$label" "$2" "$1" "$3"
}
cdir=""
stack_case() { # name list behind_by want_rc want_sub want_edits
  local name=$1 want_rc=$4 want_sub=$5 want_edits=$6 out rc=0 edits
  cdir="$tmp/stack_$RANDOM$RANDOM"
  mkdir -p "$cdir"
  out=$(PATH="$tmp/bin:$PATH" STUB_STATE_DIR="$cdir" STUB_PR_LIST="[$2]" STUB_BEHIND_BY="$3" \
    bash "$script" --stack 225 2>&1) || rc=$?
  edits=$(sed -n '/^pr edit /{s/--body-file [^ ]*/--body-file F/;p}' "$cdir/calls" | paste -sd'|')
  if [ "$rc" -ne "$want_rc" ] || [[ "$out" != *"$want_sub"* ]] || [ "$edits" != "$want_edits" ]; then
    printf 'FAIL [%s]: rc=%s (want %s) edits=%q (want %q) out=%q (want substr %q)\n' \
      "$name" "$rc" "$want_rc" "$edits" "$want_edits" "$out" "$want_sub"
    fail=1
  fi
}
top=$(item 225 c b "Mine.\n\nCloses #9")
middle=$(item 224 b a "Fixes #8, resolves #7")
bottom=$(item 223 a main "See #6")
labelled="pr edit 225 --add-label land"
stack_case "a stack of three" "$top,$middle,$bottom" 0 0 "stands for: #224 #223" \
  "pr edit 225 --base main --body-file F|$labelled"
want=$'Mine.\n\nCloses #9\n\n<!-- stack -->\n## Lands this stack\n\n- #223 Part 223\n- #224 Part 224\n\nCloses #7, closes #8.\n<!-- /stack -->'
if [ "$(cat "$cdir/body")" != "$want" ]; then
  printf 'FAIL [description of a stack]: %q\n' "$(cat "$cdir/body")"
  fail=1
fi
stack_case "a PR on main has no stack" "$(item 225 c main)" 0 0 "labelled land" "$labelled"
stack_case "a PR below has new commits" "$top,$middle,$bottom" 2 3 "lacks 2 commit(s) of #224" ""
stack_case "a PR below is held" "$top,$middle,$(item 223 a main "" hold)" 0 3 "#223 is blocked by label: hold" ""
stack_case "a PR below is a draft" "$top,$(item 224 b main "" "" true)" 0 3 "#224 is a draft" ""
stack_case "a base with no PR" "$top" 0 3 "#225 is on b, which has no open PR" ""
stack_case "a circle" "$top,$(item 224 b c)" 0 3 "circle" ""
stack_case "too many" "$top,$middle,$(item 223 a z),$(item 222 z y),$(item 221 y main)" 0 3 "--stack 224" ""

# 9. A merge train bundles 2..N independent PRs onto a throwaway remote and handles conflicts & abort
train_tmp="$tmp/train_repo"
mkdir -p "$train_tmp/origin.git" "$train_tmp/work"
git init --bare -q "$train_tmp/origin.git"
git init -q -b main "$train_tmp/work"
git -C "$train_tmp/work" config user.name test
git -C "$train_tmp/work" config user.email test@example.com
git -C "$train_tmp/work" remote add origin "$train_tmp/origin.git"
echo "base" >"$train_tmp/work/shared.txt"
git -C "$train_tmp/work" add shared.txt
git -C "$train_tmp/work" commit -q -m init
git -C "$train_tmp/work" push -q -u origin main

# Copy scripts/agent/land and .github/workflows/land.yml into the throwaway repo so repo_root resolves there.
mkdir -p "$train_tmp/work/scripts/agent" "$train_tmp/work/.github/workflows"
cp "$script" "$train_tmp/work/scripts/agent/land"
cp "$land_yml" "$train_tmp/work/.github/workflows/land.yml"
git -C "$train_tmp/work" add scripts/agent/land .github/workflows/land.yml
git -C "$train_tmp/work" commit -q -m "add land"
git -C "$train_tmp/work" push -q origin main

make_pr_branch() { # branch file content
  git -C "$train_tmp/work" checkout -q -b "$1" origin/main
  printf '%s\n' "$3" >"$train_tmp/work/$2"
  git -C "$train_tmp/work" add "$2"
  git -C "$train_tmp/work" commit -q -m "add $1"
  git -C "$train_tmp/work" push -q origin "$1"
  git -C "$train_tmp/work" rev-parse HEAD
}
sha_a=$(make_pr_branch feat/a a.txt "hello a")
sha_b=$(make_pr_branch feat/b b.txt "hello b")
sha_c=$(make_pr_branch feat/c a.txt "conflict with a")
git -C "$train_tmp/work" checkout -q main

all_green='[{"name":"Structural Ratchets (xtask guards)","status":"COMPLETED","conclusion":"SUCCESS","startedAt":"1"},{"name":"Rust Fmt, Clippy, Tests & Docs","status":"COMPLETED","conclusion":"SUCCESS","startedAt":"1"},{"name":"E2E TCP Handshake, Huffman & Movement Smoke","status":"COMPLETED","conclusion":"SUCCESS","startedAt":"1"}]'
train_item() { # number branch sha body [label]
  local lbl=""
  [ -z "${5:-}" ] || lbl="{\"name\":\"$5\"}"
  printf '{"number":%s,"title":"PR %s","body":"%s","isDraft":false,"labels":[%s],"headRefName":"%s","headRefOid":"%s","baseRefName":"main","isCrossRepository":false,"mergeable":"MERGEABLE","statusCheckRollup":%s}' \
    "$1" "$1" "$4" "$lbl" "$2" "$3" "$all_green"
}

pr_a=$(train_item 301 feat/a "$sha_a" "Closes #11" land)
pr_b=$(train_item 302 feat/b "$sha_b" "Fixes #12" land)
pr_c=$(train_item 303 feat/c "$sha_c" "Closes #13" land)

# 9a. --train --dry-run bundles compatible PRs and skips the conflicting one without pushing
cdir="$tmp/train_dry"
mkdir -p "$cdir"
rc=0
out=$(PATH="$tmp/bin:$PATH" STUB_STATE_DIR="$cdir" STUB_PR_LIST="[$pr_a,$pr_c,$pr_b]" \
  bash "$train_tmp/work/scripts/agent/land" --train --dry-run 2>&1) || rc=$?
if [ "$rc" -ne 0 ] \
  || [[ "$out" != *"DRY RUN — would open train/batch-"*"train: land #301, #302"* ]] \
  || [[ "$out" != *"Skipped: #303 (conflict)"* ]] \
  || [[ "$out" != *"Closes #11, closes #12."* ]] \
  || grep -q '^pr create ' "$cdir/calls"; then
  printf 'FAIL [train dry-run]: rc=%s out=%q calls=%q\n' "$rc" "$out" "$(cat "$cdir/calls")"
  fail=1
fi

# 9b. --train creates one train PR, removes land from bundled PRs, labels train PR land
cdir="$tmp/train_live"
mkdir -p "$cdir"
rc=0
out=$(PATH="$tmp/bin:$PATH" STUB_STATE_DIR="$cdir" STUB_PR_LIST="[$pr_a,$pr_b]" \
  bash "$train_tmp/work/scripts/agent/land" --train 2>&1) || rc=$?
if [ "$rc" -ne 0 ] \
  || [[ "$out" != *"Opened train PR #999"* ]] \
  || ! grep -q '^pr create --base main --head train/batch-' "$cdir/calls" \
  || ! grep -q '^pr edit 301 --remove-label land$' "$cdir/calls" \
  || ! grep -q '^pr edit 302 --remove-label land$' "$cdir/calls" \
  || ! grep -q '^pr edit 999 --add-label land$' "$cdir/calls" \
  || ! grep -qx '<!-- had-land: 301 302 -->' "$cdir/body"; then
  printf 'FAIL [train live]: rc=%s out=%q calls=%q\n' "$rc" "$out" "$(cat "$cdir/calls")"
  fail=1
fi

# 9b2. A PR named by hand may have no land: the train says so, keeps its label as it is, and an
# abort gives it none
cdir="$tmp/train_named"
mkdir -p "$cdir"
# A branch is named after the second it was made in, which may be that of the train above.
git -C "$train_tmp/origin.git" for-each-ref --format='delete %(refname)' refs/heads/train \
  | git -C "$train_tmp/origin.git" update-ref --stdin
rc=0
out=$(PATH="$tmp/bin:$PATH" STUB_STATE_DIR="$cdir" \
  STUB_PR_LIST="[$pr_a,$(train_item 302 feat/b "$sha_b" "Fixes #12")]" \
  bash "$train_tmp/work/scripts/agent/land" --train 302 301 2>&1) || rc=$?
if [ "$rc" -ne 0 ] || ! grep -qx '<!-- had-land: 301 -->' "$cdir/body" \
  || grep -q '^pr edit 302 ' "$cdir/calls"; then
  printf 'FAIL [train named]: rc=%s out=%q calls=%q\n' "$rc" "$out" "$(cat "$cdir/calls")"
  fail=1
fi
named_view=$(BODY="$cdir/body" python3 -c 'import json, os
print(json.dumps({"number": 999, "state": "OPEN", "headRefName": "train/batch-x", "body": open(os.environ["BODY"]).read()}))')
: >"$cdir/calls"
rc=0
out=$(PATH="$tmp/bin:$PATH" STUB_STATE_DIR="$cdir" STUB_PR_VIEW_1="$named_view" \
  STUB_PR_LIST='[{"number":301,"isDraft":false,"labels":[]},{"number":302,"isDraft":false,"labels":[]}]' \
  bash "$train_tmp/work/scripts/agent/land" --train-abort 999 2>&1) || rc=$?
if [ "$rc" -ne 0 ] || [[ "$out" != *"restored land on: #301" ]] \
  || ! grep -q '^pr edit 301 --add-label land$' "$cdir/calls" || grep -q '^pr edit 302 ' "$cdir/calls"; then
  printf 'FAIL [abort of a train named]: rc=%s out=%q calls=%q\n' "$rc" "$out" "$(cat "$cdir/calls")"
  fail=1
fi

# 9c. --train refuses fewer than 2 eligible PRs, duplicate explicit PRs, non-numeric args, and already-queued PRs
cdir="$tmp/train_one"
mkdir -p "$cdir"
rc=0
out=$(PATH="$tmp/bin:$PATH" STUB_STATE_DIR="$cdir" STUB_PR_LIST="[$pr_a]" \
  bash "$train_tmp/work/scripts/agent/land" --train 2>&1) || rc=$?
if [ "$rc" -ne 3 ] || [[ "$out" != *"need at least 2 eligible PRs"* ]]; then
  printf 'FAIL [train one PR]: rc=%s out=%q\n' "$rc" "$out"
  fail=1
fi

rc=0
out=$(PATH="$tmp/bin:$PATH" STUB_STATE_DIR="$cdir" STUB_PR_LIST="[$pr_a,$pr_b]" \
  bash "$train_tmp/work/scripts/agent/land" --train 301 301 2>&1) || rc=$?
if [ "$rc" -ne 3 ] || [[ "$out" != *"need at least 2 eligible PRs"* ]]; then
  printf 'FAIL [train duplicate explicit]: rc=%s out=%q\n' "$rc" "$out"
  fail=1
fi

rc=0
out=$(PATH="$tmp/bin:$PATH" STUB_STATE_DIR="$cdir" STUB_PR_LIST="[$pr_a,$pr_b]" \
  bash "$train_tmp/work/scripts/agent/land" --train nope 301 2>&1) || rc=$?
if [ "$rc" -ne 3 ] || [[ "$out" != *"invalid PR number: nope"* ]]; then
  printf 'FAIL [train non-numeric]: rc=%s out=%q\n' "$rc" "$out"
  fail=1
fi

queued_301='{"data":{"repository":{"mergeQueue":{"entries":{"nodes":[{"pullRequest":{"number":301}}]}}}}}'
rc=0
out=$(PATH="$tmp/bin:$PATH" STUB_STATE_DIR="$cdir" STUB_PR_LIST="[$pr_a,$pr_b]" STUB_GRAPHQL="$queued_301" \
  bash "$train_tmp/work/scripts/agent/land" --train 301 302 2>&1) || rc=$?
if [ "$rc" -ne 3 ] || [[ "$out" != *"#301 is already in the merge queue"* ]]; then
  printf 'FAIL [train already queued]: rc=%s out=%q\n' "$rc" "$out"
  fail=1
fi

# 9d. --train-abort closes open train PR, skips drafts/held members, refuses merged, and handles already-closed
cdir="$tmp/train_abort"
mkdir -p "$cdir"
train_view='{"number":999,"state":"OPEN","headRefName":"train/batch-20261230-060000","body":"<!-- train -->\n## Lands this train\n\n- #301 PR 301\n- #302 PR 302\n- #303 PR 303\n\n<!-- had-land: 301 302 303 -->\n<!-- /train -->"}'
open_members='[{"number":301,"isDraft":false,"labels":[]},{"number":302,"isDraft":false,"labels":[{"name":"hold"}]},{"number":303,"isDraft":true,"labels":[]}]'
rc=0
out=$(PATH="$tmp/bin:$PATH" STUB_STATE_DIR="$cdir" STUB_PR_VIEW_1="$train_view" STUB_PR_LIST="$open_members" \
  bash "$train_tmp/work/scripts/agent/land" --train-abort 999 2>&1) || rc=$?
if [ "$rc" -ne 0 ] \
  || [[ "$out" != *"Aborted train PR #999; restored land on: #301"* ]] \
  || ! grep -q '^pr close 999 --delete-branch' "$cdir/calls" \
  || ! grep -q '^pr edit 301 --add-label land$' "$cdir/calls" \
  || grep -q '^pr edit 302 --add-label land$' "$cdir/calls" \
  || grep -q '^pr edit 303 --add-label land$' "$cdir/calls"; then
  printf 'FAIL [train abort]: rc=%s out=%q calls=%q\n' "$rc" "$out" "$(cat "$cdir/calls")"
  fail=1
fi

cdir="$tmp/train_abort_merged"
mkdir -p "$cdir"
merged_view='{"number":999,"state":"MERGED","headRefName":"train/batch-20261230-060000","body":"<!-- train -->\n- #301 PR 301\n<!-- /train -->"}'
rc=0
out=$(PATH="$tmp/bin:$PATH" STUB_STATE_DIR="$cdir" STUB_PR_VIEW_1="$merged_view" \
  bash "$train_tmp/work/scripts/agent/land" --train-abort 999 2>&1) || rc=$?
if [ "$rc" -ne 3 ] || [[ "$out" != *"already merged"* ]]; then
  printf 'FAIL [train abort merged]: rc=%s out=%q\n' "$rc" "$out"
  fail=1
fi

cdir="$tmp/train_abort_closed"
mkdir -p "$cdir"
closed_view='{"number":999,"state":"CLOSED","headRefName":"train/batch-20261230-060000","body":"<!-- train -->\n- #301 PR 301\n<!-- had-land: 301 -->\n<!-- /train -->"}'
rc=0
out=$(PATH="$tmp/bin:$PATH" STUB_STATE_DIR="$cdir" STUB_PR_VIEW_1="$closed_view" STUB_PR_LIST="$open_members" \
  bash "$train_tmp/work/scripts/agent/land" --train-abort 999 2>&1) || rc=$?
if [ "$rc" -ne 0 ] \
  || grep -q '^pr close ' "$cdir/calls" \
  || ! grep -q '^pr edit 301 --add-label land$' "$cdir/calls"; then
  printf 'FAIL [train abort closed]: rc=%s out=%q calls=%q\n' "$rc" "$out" "$(cat "$cdir/calls")"
  fail=1
fi

# A train opened before it said who had land gives it to nobody
cdir="$tmp/train_abort_old"
mkdir -p "$cdir"
rc=0
out=$(PATH="$tmp/bin:$PATH" STUB_STATE_DIR="$cdir" STUB_PR_VIEW_1="${merged_view/MERGED/OPEN}" STUB_PR_LIST="$open_members" \
  bash "$train_tmp/work/scripts/agent/land" --train-abort 999 2>&1) || rc=$?
if [ "$rc" -ne 0 ] || [[ "$out" != *"label by hand those that did"* ]] \
  || ! grep -q '^pr close 999' "$cdir/calls" || grep -q '^pr edit ' "$cdir/calls"; then
  printf 'FAIL [abort of an old train]: rc=%s out=%q calls=%q\n' "$rc" "$out" "$(cat "$cdir/calls")"
  fail=1
fi

[ "$fail" -eq 0 ] && echo "land: all cases pass"
exit "$fail"
