#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

PORT=18420
RUN_TAG="e2e-$$-$RANDOM"
TEST_NOTE="evil-note-${RUN_TAG}.txt"
TEST_BIN="e2e-3mb-${RUN_TAG}.bin"
ORIG_HOME="$HOME"
TMP_HOME="$(mktemp -d /tmp/slatelink-e2e-home.XXXXXX)"
DL_DIR="${TMP_HOME}/Downloads/SlateLink"

echo "[1/5] Running Rust unit tests..."
CARGO_HOME="${CARGO_HOME:-$ORIG_HOME/.cargo}" RUSTUP_HOME="${RUSTUP_HOME:-$ORIG_HOME/.rustup}" cargo test --offline

echo "[2/5] Starting headless SlateLink CLI on 127.0.0.1:${PORT} (isolated HOME)..."
HOME="$TMP_HOME" ./target/release/slatelink --port "$PORT" --usb-only --auto-approve-local > /tmp/slatelink-e2e.log 2>&1 &
PID=$!
cleanup() {
  kill "$PID" 2>/dev/null || true
  wait "$PID" 2>/dev/null || true
  rm -rf "$TMP_HOME"
}
trap cleanup EXIT

for _ in $(seq 1 30); do
  if curl -sf "http://127.0.0.1:${PORT}/api/health" > /dev/null; then
    break
  fi
  sleep 0.1
done

echo "[3/5] Checking static PWA assets, CSP header, icons & host info..."
BODY_HTML="$(curl -sf "http://127.0.0.1:${PORT}/")"
grep -q "SlateLink" <<< "$BODY_HTML"
grep -q "pill-dock" <<< "$BODY_HTML"
grep -q "sheet-displays" <<< "$BODY_HTML"
HEADERS="$(curl -sI "http://127.0.0.1:${PORT}/")"
grep -iq "content-security-policy:" <<< "$HEADERS"
FONT_CSS="$(curl -sf "http://127.0.0.1:${PORT}/font.css")"
grep -q "Figtree" <<< "$FONT_CSS"
SW_JS="$(curl -sf "http://127.0.0.1:${PORT}/sw.js")"
grep -q "slatelink-shell" <<< "$SW_JS"
test "$(curl -s -o /dev/null -w "%{http_code}" "http://127.0.0.1:${PORT}/icon-192.png")" = "200"
test "$(curl -s -o /dev/null -w "%{http_code}" "http://127.0.0.1:${PORT}/icon-512.png")" = "200"
test "$(curl -s -o /dev/null -w "%{http_code}" "http://127.0.0.1:${PORT}/apple-touch-icon.png")" = "200"
QR_SVG="$(curl -sf "http://127.0.0.1:${PORT}/api/qr.svg")"
grep -q "<svg" <<< "$QR_SVG"
curl -sf "http://127.0.0.1:${PORT}/api/info" | python3 -m json.tool

echo "[4/5] Verifying pairing/SAS, QR rotation, path-traversal sanitization, and running apps..."
PAIR_JSON=$(curl -sf -X POST "http://127.0.0.1:${PORT}/api/pair/request" \
  -H "Content-Type: application/json" \
  -d '{"device_name":"iPad Test","client_nonce":"testnonce123"}')
echo "Pair response: $PAIR_JSON"
TOKEN=$(echo "$PAIR_JSON" | python3 -c "import sys,json; print(json.load(sys.stdin)['token'])")
SAS=$(echo "$PAIR_JSON" | python3 -c "import sys,json; print(json.load(sys.stdin)['sas_code'])")
test ${#SAS} -eq 6
test -n "$TOKEN"

ROTATE_JSON=$(curl -sf -X POST "http://127.0.0.1:${PORT}/api/host/pair/rotate")
echo "$ROTATE_JSON" | python3 -c "import sys,json; d=json.load(sys.stdin); assert 'nonce=' in d['qr_payload'] and d['pairing_expires_in_secs'] <= 600, d"

UPLOAD_JSON=$(printf 'hello slatelink' | curl -sf -X POST \
  "http://127.0.0.1:${PORT}/api/files/upload?filename=../../${TEST_NOTE}" \
  -H "Authorization: Bearer ${TOKEN}" \
  -H "Content-Type: application/octet-stream" \
  --data-binary @-)
echo "Upload response: $UPLOAD_JSON"
echo "$UPLOAD_JSON" | python3 -c "import sys,json; d=json.load(sys.stdin); assert d['filename']=='${TEST_NOTE}', d"

curl -sf -X POST "http://127.0.0.1:${PORT}/api/host/active-app" \
  -H "Content-Type: application/json" \
  -d '{"app_name":"Visual Studio Code"}' > /dev/null

curl -sf -X POST "http://127.0.0.1:${PORT}/api/host/running-apps" \
  -H "Content-Type: application/json" \
  -d '[{"bundle_id":"com.apple.Safari","name":"Safari","pid":123,"is_active":true}]' > /dev/null

echo "[5/5] Checking host snapshot & security guards..."
curl -sf "http://127.0.0.1:${PORT}/api/host/snapshot" | python3 -c "
import sys, json
s = json.load(sys.stdin)
assert s['active_app'] == 'Visual Studio Code', s['active_app']
assert s['bind_mode'] == 'usb_only_loopback', s['bind_mode']
assert s['transport_security'] == 'loopback_usb', s['transport_security']
assert s['running_apps'] and s['running_apps'][0]['name'] == 'Safari', s['running_apps']
assert 'pairing_expires_in_secs' in s
assert len(s['trusted_devices']) >= 1
print('Snapshot OK:', s['host_name'], '| FP:', s['host_fingerprint'], '| Audio:', s['audio_capability']['backend'])
"
# Verify DNS rebinding / spoofed Host header is rejected on /api/host/snapshot
BAD_HOST_STATUS=$(curl -s -o /dev/null -w "%{http_code}" -H "Host: evil.example:${PORT}" "http://127.0.0.1:${PORT}/api/host/snapshot")
test "$BAD_HOST_STATUS" = "403"
# Verify /api/pair/status requires client nonce
PAIR_STATUS_CODE=$(curl -s -o /dev/null -w "%{http_code}" "http://127.0.0.1:${PORT}/api/pair/status?id=fake")
test "$PAIR_STATUS_CODE" = "400"
# Verify /api/pair/status works with matching nonce and rejects wrong nonce
REQ_ID=$(echo "$PAIR_JSON" | python3 -c "import sys,json; print(json.load(sys.stdin)['request_id'])")
WRONG_NONCE_CODE=$(curl -s -o /dev/null -w "%{http_code}" "http://127.0.0.1:${PORT}/api/pair/status?id=${REQ_ID}&nonce=wrong")
test "$WRONG_NONCE_CODE" = "404"
RIGHT_NONCE_CODE=$(curl -s -o /dev/null -w "%{http_code}" "http://127.0.0.1:${PORT}/api/pair/status?id=${REQ_ID}&nonce=testnonce123")
test "$RIGHT_NONCE_CODE" = "200"
# Verify cross-origin WebSocket upgrade is rejected
WS_ORIGIN_CODE=$(curl -s -o /dev/null -w "%{http_code}" \
  -H "Connection: Upgrade" \
  -H "Upgrade: websocket" \
  -H "Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==" \
  -H "Sec-WebSocket-Version: 13" \
  -H "Origin: https://attacker.example" \
  "http://127.0.0.1:${PORT}/ws?token=${TOKEN}")
test "$WS_ORIGIN_CODE" = "403"
# Verify streaming upload > 2 MB succeeds (regression check for Axum default limit)
BIG_UPLOAD_CODE=$(dd if=/dev/zero bs=1048576 count=3 2>/dev/null | curl -s -o /dev/null -w "%{http_code}" \
  -X POST "http://127.0.0.1:${PORT}/api/files/upload?filename=${TEST_BIN}" \
  -H "Authorization: Bearer ${TOKEN}" \
  -H "Content-Type: application/octet-stream" \
  --data-binary @-)
test "$BIG_UPLOAD_CODE" = "200"
# Verify pairing rate limit returns 429 after 6 requests/min from same IP
RL_HIT=0
for i in $(seq 1 8); do
  CODE=$(curl -s -o /dev/null -w "%{http_code}" -X POST "http://127.0.0.1:${PORT}/api/pair/request" \
    -H "Content-Type: application/json" \
    -d "{\"device_name\":\"Rate ${i}\",\"client_nonce\":\"n${i}\"}")
  if test "$CODE" = "429"; then RL_HIT=1; break; fi
done
test "$RL_HIT" = "1"
# Verify CLI flag order independence on --print-snapshot
SNAP_ORDER=$(HOME="$TMP_HOME" ./target/release/slatelink --print-snapshot --usb-only)
echo "$SNAP_ORDER" | python3 -c "import sys,json; assert json.load(sys.stdin)['bind_mode']=='usb_only_loopback'"
# Verify case-insensitive Bearer header (RFC 6750)
LOWER_BEARER=$(curl -s -o /dev/null -w "%{http_code}" -H "Authorization: bearer ${TOKEN}" "http://127.0.0.1:${PORT}/api/files")
test "$LOWER_BEARER" = "200"
echo "E2E verification passed."
