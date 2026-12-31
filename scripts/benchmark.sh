#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

PORT=18425
./target/release/slatelink --port "$PORT" --usb-only --auto-approve-local > /tmp/slatelink-bench.log 2>&1 &
PID=$!
trap 'kill $PID 2>/dev/null || true' EXIT

for _ in $(seq 1 30); do
  if curl -sf "http://127.0.0.1:${PORT}/api/health" > /dev/null; then
    break
  fi
  sleep 0.1
done

python3 - "$PORT" <<'PY'
import json, statistics, sys, time, urllib.request

port = int(sys.argv[1])
times = []
for _ in range(30):
    t0 = time.perf_counter()
    urllib.request.urlopen(f"http://127.0.0.1:{port}/api/health").read()
    times.append((time.perf_counter() - t0) * 1000.0)

snap = json.loads(urllib.request.urlopen(f"http://127.0.0.1:{port}/api/host/snapshot").read())
times.sort()
p50 = statistics.median(times)
p95 = times[int(len(times) * 0.95) - 1]
rss = snap["metrics"]["rss_mb"]
print(f"HTTP /api/health RTT: p50={p50:.2f} ms | p95={p95:.2f} ms")
print(f"Host Process RSS (Mach task_info): {rss:.2f} MB (SLO idle <= {snap['metrics']['idle_rss_slo_mb']} MB, active <= {snap['metrics']['active_rss_slo_mb']} MB)")
print(f"Trial days remaining: {snap['trial_days_remaining']} | Virtual display probe: {snap['virtual_display_probe']['supported']} | Audio Process Tap: {snap['audio_capability']['process_tap_supported']}")
PY

if [[ -d "$ROOT/dist/SlateLink.app" ]]; then
  echo "App bundle size: $(du -sh "$ROOT/dist/SlateLink.app" | cut -f1) (SLO <= 15 MB)"
fi
DMG_FILE="$(ls -t "$ROOT"/dist/SlateLink-*.dmg 2>/dev/null | head -n 1 || true)"
if [[ -n "$DMG_FILE" ]]; then
  echo "DMG size ($DMG_FILE): $(du -sh "$DMG_FILE" | cut -f1) (SLO <= 15 MB)"
fi
