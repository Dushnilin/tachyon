#!/usr/bin/env bash
. "$(dirname "${BASH_SOURCE[0]}")/lib/harness.sh"
set -eo pipefail

# Reload reconfigures dnsmasq only when the dnsmasq signature changes. Only the
# cache size dnsmasq already had was signed, not the size Tachyon's settings ask
# for, so changing "Local DNS cache" or its size logged "Reload skipped" and
# dnsmasq kept the old cache.

STATE_UC="$TACHYON_LIB/service/state.uc"

sig() {
  # $1 dns_local_cache, $2 dns_cache_size, $3 extra settings members
  printf '{"settings":{".name":"settings",".type":"settings","dns_local_cache":"%s","dns_cache_size":"%s"%s},"dhcp_dnsmasq":{"server":"127.0.0.42","noresolv":"1","cachesize":"10000"}}\n' \
    "$1" "$2" "${3:-}" >"$WORK_DIR/f.json"
  ucode -L "$TACHYON_LIB" "$STATE_UC" dnsmasq-signature-fixture "$WORK_DIR/f.json"
}

base="$(sig 1 10000)"
[ -n "$base" ] || fail "dnsmasq-signature-fixture produced no output"

[ "$(sig 1 20000)" != "$base" ] || fail "changing dns_cache_size must change the dnsmasq signature"
[ "$(sig 0 10000)" != "$base" ] || fail "turning dns_local_cache off must change the dnsmasq signature"
[ "$(sig 1 '')" = "$base" ] || fail "an empty dns_cache_size is the 10000 default, as dns/apply.uc writes it"
[ "$(sig 0 20000)" = "$(sig 0 10000)" ] || fail "with the cache off the size is irrelevant (dnsmasq gets 0)"
[ "$(sig 1 10000 ', "dns_check_interval": "30s"')" = "$base" ] || fail "an unrelated setting must not reconfigure dnsmasq"

echo "PASS: dnsmasq reload cache signature"
