#!/usr/bin/env bash
set -eo pipefail
ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
TACHYON_LIB="$ROOT_DIR/tachyon/files/usr/lib"
WORK_DIR="$(mktemp -d)"
trap 'rm -rf "$WORK_DIR"' EXIT
mkdir -p "$WORK_DIR/bin" "$WORK_DIR/state"
cat > "$WORK_DIR/bin/curl" <<'SH'
#!/bin/sh
# GNU getopt otherwise treats curl's --disable/--next as ucode options.
exec ucode -- "$DNS_SPEED_CURL_FIXTURE" "$@"
SH
chmod +x "$WORK_DIR/bin/curl"
# Bootstrap resolver fixture: the first Bootstrap server is dead, the second
# answers for the DoH hostname. The router's own resolver is never consulted.
cat > "$WORK_DIR/bin/dig" <<'SH'
#!/bin/sh
echo "$*" >> "$DNS_SPEED_DIG_TRACE"
case "$*" in
    "@198.51.100.1 dns.example A "*) echo "192.0.2.53" ;;
esac
exit 0
SH
chmod +x "$WORK_DIR/bin/dig"
cat > "$WORK_DIR/uci.state" <<'UCI'
tachyon.settings=settings
tachyon.settings.bootstrap_dns_server=203.0.113.9
tachyon.settings.bootstrap_dns_server=198.51.100.1
UCI
export TACHYON_UCI_STATE_FILE="$WORK_DIR/uci.state"
export DNS_SPEED_DIG_TRACE="$WORK_DIR/dig-args.txt"
export PATH="$WORK_DIR/bin:$PATH" TACHYON_LIB
export TACHYON_UI_STATE_DIR="$WORK_DIR/state"
export DNS_SPEED_CURL_FIXTURE="$ROOT_DIR/tests/dns_speed_test_curl.uc"
export DNS_SPEED_FIXTURE_TRACE="$WORK_DIR/curl-args.json"
ucode -S -L "$TACHYON_LIB" -c -o /dev/null "$TACHYON_LIB/dns/speed_test.uc"
ucode -L "$TACHYON_LIB" "$ROOT_DIR/tests/dns_speed_test.uc"
