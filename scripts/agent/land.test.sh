#!/usr/bin/env bash
# Self-test for scripts/agent/land verdict() race handling.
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
    n=$(cat "$state_dir/pr_view_n" 2>/dev/null || echo 0)
    n=$((n + 1))
    echo "$n" >"$state_dir/pr_view_n"
    if [ "$n" -eq 1 ]; then
      printf '%s\n' "$STUB_PR_VIEW_1"
      exit "${STUB_PR_VIEW_1_RC:-0}"
    else
      if [[ " $* " == *" --jq .state "* ]]; then
        printf '%s\n' "$STUB_PR_VIEW_2_STATE"
      else
        printf '%s\n' "{\"state\":\"$STUB_PR_VIEW_2_STATE\"}"
      fi
    fi
    ;;
  "api repos/{owner}/{repo}/compare/"*)
    if [ "${STUB_COMPARE_RC:-0}" -ne 0 ]; then
      exit "$STUB_COMPARE_RC"
    fi
    printf '%s\n' "$STUB_COMPARE_OUT"
    ;;
  *)
    echo "unexpected gh call: $*" >&2
    exit 99
    ;;
esac
STUB
chmod +x "$tmp/bin/gh"

pr_json() {
  local state=$1
  printf '{"state":"%s","isDraft":false,"mergeable":"MERGEABLE","labels":[{"name":"land"}],"statusCheckRollup":[{"name":"check","status":"COMPLETED","conclusion":"SUCCESS"}],"baseRefName":"main","headRefOid":"deadbeef"}' "$state"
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

# 1. Self-merge race: OPEN -> compare ahead_by=1 -> re-fetch MERGED
STUB_PR_VIEW_1=$(pr_json OPEN) STUB_COMPARE_OUT=1 STUB_COMPARE_RC=0 STUB_PR_VIEW_2_STATE=MERGED \
  run_case "status self-merge ahead=1" --status 0 "0 merged" 1 2
STUB_PR_VIEW_1=$(pr_json OPEN) STUB_COMPARE_OUT=1 STUB_COMPARE_RC=0 STUB_PR_VIEW_2_STATE=MERGED \
  run_case "watch self-merge ahead=1" --watch 0 "merged" 1 2

# 2. Self-merge race with ahead_by=2
STUB_PR_VIEW_1=$(pr_json OPEN) STUB_COMPARE_OUT=2 STUB_COMPARE_RC=0 STUB_PR_VIEW_2_STATE=MERGED \
  run_case "watch self-merge ahead=2" --watch 0 "merged" 1 2

# 3. Closed during race
STUB_PR_VIEW_1=$(pr_json OPEN) STUB_COMPARE_OUT=1 STUB_COMPARE_RC=0 STUB_PR_VIEW_2_STATE=CLOSED \
  run_case "watch closed during race" --watch 4 "closed without landing" 1 2

# 4. Genuinely behind main: still OPEN on re-fetch
STUB_PR_VIEW_1=$(pr_json OPEN) STUB_COMPARE_OUT=2 STUB_COMPARE_RC=0 STUB_PR_VIEW_2_STATE=OPEN \
  run_case "watch genuinely behind" --watch 3 "behind main by 2 commit(s)" 1 2

# 5. Compare fails (e.g. head branch deleted on merge) -> re-fetch MERGED
STUB_PR_VIEW_1=$(pr_json OPEN) STUB_COMPARE_OUT="" STUB_COMPARE_RC=1 STUB_PR_VIEW_2_STATE=MERGED \
  run_case "watch compare fail merged" --watch 0 "merged" 1 2

# 6. Compare fails -> re-fetch CLOSED
STUB_PR_VIEW_1=$(pr_json OPEN) STUB_COMPARE_OUT="" STUB_COMPARE_RC=1 STUB_PR_VIEW_2_STATE=CLOSED \
  run_case "watch compare fail closed" --watch 4 "closed without landing" 1 2

# 7. Compare fails -> still OPEN (falls back to waiting)
STUB_PR_VIEW_1=$(pr_json OPEN) STUB_COMPARE_OUT="" STUB_COMPARE_RC=1 STUB_PR_VIEW_2_STATE=OPEN \
  run_case "status compare fail still open" --status 0 "1 waiting on: land.yml merge" 1 2

# 8. Compare returns non-numeric output -> re-fetch MERGED
STUB_PR_VIEW_1=$(pr_json OPEN) STUB_COMPARE_OUT="null" STUB_COMPARE_RC=0 STUB_PR_VIEW_2_STATE=MERGED \
  run_case "watch compare null merged" --watch 0 "merged" 1 2

# 9. Already MERGED on first view: skip compare and second view
STUB_PR_VIEW_1=$(pr_json MERGED) STUB_COMPARE_OUT=1 STUB_COMPARE_RC=0 STUB_PR_VIEW_2_STATE=MERGED \
  run_case "watch already merged" --watch 0 "merged" 0 1

# 10. OPEN and up to date (ahead_by=0): no second view
STUB_PR_VIEW_1=$(pr_json OPEN) STUB_COMPARE_OUT=0 STUB_COMPARE_RC=0 STUB_PR_VIEW_2_STATE=MERGED \
  run_case "status open up to date" --status 0 "1 waiting on: land.yml merge" 1 1

# 11. GitHub does not answer, or answers nothing: --watch waits on, here to its deadline
for rc in 0 1; do
  answer=""
  [ "$rc" -ne 0 ] && answer="not json"
  STUB_PR_VIEW_1=$answer STUB_PR_VIEW_1_RC=$rc STUB_COMPARE_OUT=0 STUB_PR_VIEW_2_STATE=OPEN \
    run_case "watch no answer rc=$rc" --watch 124 "waiting on: GitHub" 0 1
done

# 12. A report that fails or is cancelled holds nothing back; a gate does, by its last run
checks_json() {
  local json
  json=$(pr_json OPEN)
  printf '%s' "${json/\[\{\"name\":\"check\"*\}\],\"base/[$1],\"base}"
}
check() { printf '{"name":"%s","status":"COMPLETED","conclusion":"%s","startedAt":"%s"}' "$1" "$2" "$3"; }
gate="Structural Ratchets (xtask guards)"
STUB_PR_VIEW_1=$(checks_json "$(check "Compare base and head (uo-bench)" CANCELLED 1)") STUB_COMPARE_OUT=0 STUB_PR_VIEW_2_STATE=OPEN \
  run_case "a cancelled report" --status 0 "1 waiting on: land.yml merge" 1 1
STUB_PR_VIEW_1=$(checks_json "$(check "$gate" FAILURE 1)") STUB_COMPARE_OUT=0 STUB_PR_VIEW_2_STATE=OPEN \
  run_case "a failed gate" --watch 3 "failed checks: $gate" 1 1
STUB_PR_VIEW_1=$(checks_json "$(check "$gate" SUCCESS 2),$(check "$gate" CANCELLED 1)") STUB_COMPARE_OUT=0 STUB_PR_VIEW_2_STATE=OPEN \
  run_case "a gate run again" --status 0 "1 waiting on: land.yml merge" 1 1

# 13. The watcher knows every check land.yml asks for: it reads them as `statusOf('<name>')`
land_yml="$(dirname "$script")/../../.github/workflows/land.yml"
asked=$(grep -o "statusOf(" "$land_yml" | wc -l)
known=$(grep -oE "statusOf\('[^']+'\)" "$land_yml" | wc -l)
if [ "$asked" -eq 0 ] || [ "$asked" -ne "$known" ]; then
  echo "FAIL [gates of land.yml]: it asks for $asked checks, scripts/agent/land reads $known"
  fail=1
fi

[ "$fail" -eq 0 ] && echo "land: all cases pass"
exit "$fail"
