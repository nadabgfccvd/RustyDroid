#!/usr/bin/env bash
# Hermetic self-tests for golden-apks/perf-gate.sh budget classification.
# Verifies deterministic memory budgets (rss_peak, app_heap_peak) and rd perf
# execution errors block while startup_cold_emulated_max is advisory unless
# PERF_STRICT_STARTUP=1 is set.
#
#   bash tests/scripts/perf_gate_test.sh
set -euo pipefail

ROOT="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.." && pwd)"
SCRIPT="$ROOT/golden-apks/perf-gate.sh"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

write_report() {
  local path="$1" pass="$2" startup_pass="$3" rss_pass="$4" heap_pass="$5"
  cat > "$path" <<JSON
{
  "pass": ${pass},
  "budgets": [
    {"name": "startup_cold_emulated_max", "actual": 1520.0, "limit": 1500.0, "unit": "ms", "pass": ${startup_pass}},
    {"name": "rss_peak", "actual": 80.0, "limit": 120.0, "unit": "MiB", "pass": ${rss_pass}},
    {"name": "app_heap_peak", "actual": 40.0, "limit": 64.0, "unit": "MiB", "pass": ${heap_pass}}
  ],
  "cold": [{"emulated_ms": 1410.0}, {"emulated_ms": 1520.0}],
  "warm": [{"emulated_ms": 620.0}]
}
JSON
}

# 1. All budgets pass -> exit 0.
write_report "$TMP/all_pass.json" true true true true
bash "$SCRIPT" --eval "$TMP/all_pass.json" 0 >/dev/null

# 2. Startup budget fails alone -> advisory pass (exit 0) by default.
write_report "$TMP/startup_fail.json" false false true true
out="$(bash "$SCRIPT" --eval "$TMP/startup_fail.json" 1)"
grep -q "AVISO (advisory)" <<<"$out"

# 3. Startup budget fails with PERF_STRICT_STARTUP=1 -> blocking fail (exit 1).
if PERF_STRICT_STARTUP=1 bash "$SCRIPT" --eval "$TMP/startup_fail.json" 1 >/dev/null 2>&1; then
  echo "FAIL: PERF_STRICT_STARTUP=1 should block on startup_cold_emulated_max" >&2
  exit 1
fi

# 4. rss_peak fails -> blocking fail (exit 1).
write_report "$TMP/rss_fail.json" false true false true
if bash "$SCRIPT" --eval "$TMP/rss_fail.json" 1 >/dev/null 2>&1; then
  echo "FAIL: rss_peak failure must block" >&2
  exit 1
fi

# 5. app_heap_peak fails -> blocking fail (exit 1).
write_report "$TMP/heap_fail.json" false true true false
if bash "$SCRIPT" --eval "$TMP/heap_fail.json" 1 >/dev/null 2>&1; then
  echo "FAIL: app_heap_peak failure must block" >&2
  exit 1
fi

# 6. rd perf exits non-zero (e.g. crash/signal) even if JSON looks old -> blocking fail.
if bash "$SCRIPT" --eval "$TMP/all_pass.json" 2 >/dev/null 2>&1; then
  echo "FAIL: non-budget rd perf exit code must block" >&2
  exit 1
fi

# 7. Corrupt or empty JSON -> blocking fail.
printf '{invalid' > "$TMP/bad.json"
if bash "$SCRIPT" --eval "$TMP/bad.json" 1 >/dev/null 2>&1; then
  echo "FAIL: invalid JSON must block" >&2
  exit 1
fi

# 8. Missing required blocking budget name -> blocking fail.
cat > "$TMP/missing_budget.json" <<'JSON'
{
  "pass": true,
  "budgets": [
    {"name": "startup_cold_emulated_max", "actual": 1200.0, "limit": 1500.0, "unit": "ms", "pass": true}
  ],
  "cold": [],
  "warm": []
}
JSON
if bash "$SCRIPT" --eval "$TMP/missing_budget.json" 0 >/dev/null 2>&1; then
  echo "FAIL: missing rss_peak/app_heap_peak must block" >&2
  exit 1
fi

echo "perf_gate_test.sh: all 8 assertions passed"
