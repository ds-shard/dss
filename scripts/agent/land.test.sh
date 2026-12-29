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

[ "$fail" -eq 0 ] && echo "land: all cases pass"
exit "$fail"
