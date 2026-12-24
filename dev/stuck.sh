#!/usr/bin/env bash
# The stuck test site, for real (update 110): a simulated site whose node stops answering pages,
# then the creator's Skip ahead in a real browser. About seven minutes, so it is not part of
# dev/check.sh; run it whenever the chain reader, the watchdog or Skip ahead changes.
# See dev/stuck.js and dev/README.md.
set -euo pipefail
cd "$(dirname "$0")/.."
PORT="${PORT:-8790}"
SITE="$(node -e 'console.log(require("os").tmpdir())')/kaspass-sim-telegram"
HANG="$(node -e 'console.log(require("os").tmpdir())')/kaspass-sim-hang"

cargo build --release --quiet
pkill -f "membership-cli simulate" 2>/dev/null || true
rm -rf "$SITE" && mkdir -p "$SITE"
rm -f "$HANG"
echo '{"kas_usd":0.2,"usd_cad":1.38,"eur_usd":1.08}' > "$SITE/sim-rates.json"
KASPASS_SIM_HANG="$HANG" KASPASS_SIM_SERVE="$PORT" KASPASS_SIM_V5=1 KASPASS_HOME_HOSTS=127.0.0.1 \
  ./target/release/membership-cli simulate > /tmp/kaspass-stuck.log 2>&1 &
SIM=$!
trap 'kill $SIM 2>/dev/null || true; rm -f "$HANG"' EXIT
for _ in $(seq 1 100); do curl -sf -o /dev/null "http://127.0.0.1:$PORT/" && break; sleep 3; done
sleep 8
node dev/stuck.js "http://127.0.0.1:$PORT" "$HANG"
