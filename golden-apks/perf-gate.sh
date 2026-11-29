#!/usr/bin/env bash
# M7 golden perf gate (PRF-06, Apêndice A2): a pinned, launchable real APK
# (org.primftpd 8.2, versionCode 71) must meet the moto-e5 budgets via
# `rd perf`. This is the golden gate the ROADMAP M7 DoD asks for — the
# trivial-app gate lives in crates/rd-cli/tests/perf_cli.rs.
# APK is cached under golden-apks/cache/ (never committed, GH-05).
# Requires: curl, sha256sum, python3. Output: target/m7-golden-perf.json;
# exit 0 = blocking budgets ok · non-zero = blocking budget failed or PERF_FAILED.
#
# Deterministic memory budgets (`rss_peak`, `app_heap_peak`) and `rd perf`
# execution errors always block CI/release. Shared-runner timing jitter on
# `startup_cold_emulated_max` is advisory by default; set PERF_STRICT_STARTUP=1
# to enforce the startup timing budget as blocking too.
set -euo pipefail
cd "$(dirname "$0")/.."

REPORT_JSON="target/m7-golden-perf.json"
rc=0
if [ "${1:-}" = "--eval" ]; then
  REPORT_JSON="${2:?usage: perf-gate.sh --eval <report.json> <rc>}"
  rc="${3:?usage: perf-gate.sh --eval <report.json> <rc>}"
else
  CACHE=golden-apks/cache; mkdir -p "$CACHE" target
  # RD_BIN: binário `rd` a medir (o workflow de release aponta para o binário
  # que será publicado). Padrão: constrói o release do rd-cli.
  RD="${RD_BIN:-}"
  if [ -z "$RD" ]; then
    cargo build --release -q -p rd-cli
    RD=target/release/rd
  fi

  fetch() { # file sha256 (F-Droid moves superseded versions from repo/ to archive/)
    local f="$CACHE/$1"
    if [ ! -f "$f" ] || ! echo "$2  $f" | sha256sum -c --quiet - 2>/dev/null; then
      curl -fsSL -o "$f" "https://f-droid.org/repo/$1" || curl -fsSL -o "$f" "https://f-droid.org/archive/$1"
    fi
    echo "$2  $f" | sha256sum -c --quiet -
  }
  fetch org.primftpd_71.apk d36566e774e2d0446dcbb41438d22e62d198688aac2711ba7afaa6ea2fdd577d

  # O relatório JSON sai no stdout mesmo quando o orçamento falha (exit 1);
  # guardamos o rc, avaliamos orçamentos determinísticos vs advisory e propagamos falhas bloqueantes.
  set +e
  "$RD" perf "$CACHE/org.primftpd_71.apk" \
    --device moto-e5 --runs 3 --json > "$REPORT_JSON"
  rc=$?
  set -e
fi

python3 - "$REPORT_JSON" "$rc" <<'PY'
import json, os, sys

report_path = sys.argv[1]
rc = int(sys.argv[2])
strict_startup = os.environ.get("PERF_STRICT_STARTUP", "0") == "1"
advisory_names = set() if strict_startup else {"startup_cold_emulated_max"}
required_blocking = {"rss_peak", "app_heap_peak"}

try:
    with open(report_path, encoding="utf-8") as fh:
        d = json.load(fh)
except Exception as exc:
    print(f"ERRO: relatório JSON inválido em {report_path}: {exc}", file=sys.stderr)
    sys.exit(rc if rc != 0 else 1)

budgets = d.get("budgets")
if not isinstance(budgets, list) or not budgets:
    print(f"ERRO: relatório em {report_path} não contém orçamentos (rc={rc})", file=sys.stderr)
    sys.exit(rc if rc != 0 else 1)

present = {b.get("name") for b in budgets}
missing = sorted(required_blocking - present)
if missing:
    print(f"ERRO: orçamentos bloqueantes ausentes no relatório: {', '.join(missing)}", file=sys.stderr)
    sys.exit(1)

print(f"org.primftpd 8.2 vs moto-e5 budgets: {'PASS' if d.get('pass') else 'FAIL'}")
blocking_failures = []
advisory_failures = []
for b in budgets:
    name = b["name"]
    actual = "não medido" if b["actual"] is None else f"{b['actual']} {b['unit']}"
    if b["pass"]:
        mark = "ok"
    elif name in advisory_names:
        mark = "AVISO (advisory)"
        advisory_failures.append(b)
    else:
        mark = "FALHOU (bloqueante)"
        blocking_failures.append(b)
    print(f"  {name:30s} {actual:>14} / {b['limit']} {b['unit']}  {mark}")

cold = [round(r["emulated_ms"]) for r in d.get("cold", [])]
warm = [round(r["emulated_ms"]) for r in d.get("warm", [])]
print(f"  cold emulado (ms): {cold}")
print(f"  warm emulado (ms): {warm}")

if rc not in (0, 1):
    print(f"resultado do gate: FALHOU (rd perf encerrou com código {rc})")
    sys.exit(rc)
if blocking_failures:
    names = ", ".join(b["name"] for b in blocking_failures)
    print(f"resultado do gate: FALHOU (orçamentos bloqueantes: {names})")
    sys.exit(1)
if rc != 0 and not advisory_failures:
    print(f"resultado do gate: FALHOU (rd perf falhou com código {rc} sem orçamento advisory)")
    sys.exit(rc)
if advisory_failures:
    names = ", ".join(b["name"] for b in advisory_failures)
    print(
        f"::warning::golden-perf advisory budget exceeded ({names}); "
        "blocking memory budgets (rss_peak, app_heap_peak) passed. "
        "Set PERF_STRICT_STARTUP=1 to enforce startup timing."
    )
    print("resultado do gate: PASSOU (bloqueantes ok; startup advisory)")
    sys.exit(0)
print("resultado do gate: PASSOU")
sys.exit(0)
PY

