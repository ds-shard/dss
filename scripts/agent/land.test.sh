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

[ "$fail" -eq 0 ] && echo "land: all cases pass"
exit "$fail"
