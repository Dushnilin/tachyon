#!/usr/bin/env bash
. "$(dirname "${BASH_SOURCE[0]}")/lib/harness.sh"
set -eo pipefail

# Reload rebuilds nftables only when service/state.uc's nft signature changes.
# nft/apply.uc keeps its own copy of that signature, and the two drifted: the
# reload copy missed routing_strategy and default_tunnel_section, so switching to
# full tunnel kept the split-mode rules - no catch-all interception and no
# Fail-Closed drop for non-TCP/UDP - and traffic outside the section lists went
# direct while the UI said "full tunnel". A setting change that alters one
# signature must alter the other; this test fails on the next one forgotten.

STATE_UC="$TACHYON_LIB/service/state.uc"
NFT_UC="$TACHYON_LIB/nft/apply.uc"

fixture() {
  # $1 settings extras (JSON members), $2 extra sections (JSON array members)
  cat <<JSON
{
  "settings": { ".name": "settings", ".type": "settings", "proxy_mode": "tproxy"$1 },
  "section": [
    { ".name": "VPN", ".type": "section", "enabled": "1", "action": "connection", "fail_policy": "block",
      "user_subnets": [ "203.0.113.0/24" ] },
    { ".name": "AI", ".type": "section", "enabled": "1", "action": "connection" }$2
  ]
}
JSON
}

sig_state() { ucode -L "$TACHYON_LIB" "$STATE_UC" nft-signature-fixture "$1"; }
sig_nft() { ucode -L "$TACHYON_LIB" "$NFT_UC" nft-runtime-signature-fixture "$1"; }

fixture '' '' >"$WORK_DIR/base.json"
base_state="$(sig_state "$WORK_DIR/base.json")"
base_nft="$(sig_nft "$WORK_DIR/base.json")"
[ -n "$base_state" ] && [ -n "$base_nft" ] || fail "signature commands produced no output"

check() {
  local label="$1" must_change="$2"
  local s n
  s="$(sig_state "$WORK_DIR/case.json")"
  n="$(sig_nft "$WORK_DIR/case.json")"
  local state_changed=0 nft_changed=0
  [ "$s" != "$base_state" ] && state_changed=1
  [ "$n" != "$base_nft" ] && nft_changed=1
  [ "$state_changed" = "$nft_changed" ] ||
    fail "$label: reload signature changed=$state_changed but nft/apply.uc signature changed=$nft_changed"
  if [ "$must_change" = 1 ] && [ "$state_changed" != 1 ]; then
    fail "$label: reload would skip the nftables rebuild"
  fi
}

fixture ', "routing_strategy": "full_tunnel", "default_tunnel_section": "VPN"' '' >"$WORK_DIR/case.json"
check "split -> full tunnel" 1

fixture ', "routing_strategy": "full_tunnel", "default_tunnel_section": "AI"' '' >"$WORK_DIR/full-ai.json"
cp "$WORK_DIR/full-ai.json" "$WORK_DIR/case.json"
fixture ', "routing_strategy": "full_tunnel", "default_tunnel_section": "VPN"' '' >"$WORK_DIR/full-vpn.json"
[ "$(sig_state "$WORK_DIR/full-ai.json")" != "$(sig_state "$WORK_DIR/full-vpn.json")" ] ||
  fail "full tunnel: changing default_tunnel_section must change the reload signature"

fixture ', "global_routing_mode": "full_tunnel"' '' >"$WORK_DIR/case.json"
check "legacy global_routing_mode full tunnel" 1

fixture ', "proxy_mode": "tun", "tun_interface": "tun0"' '' >"$WORK_DIR/tun0.json"
fixture ', "proxy_mode": "tun", "tun_interface": "tun7"' '' >"$WORK_DIR/tun7.json"
[ "$(sig_state "$WORK_DIR/tun0.json")" != "$(sig_state "$WORK_DIR/tun7.json")" ] ||
  fail "TUN: changing tun_interface must change the reload signature (Fail-Closed guard names it)"
[ "$(sig_nft "$WORK_DIR/tun0.json")" != "$(sig_nft "$WORK_DIR/tun7.json")" ] ||
  fail "TUN: nft/apply.uc signature must follow tun_interface too"

fixture '' ', { ".name": "F", ".type": "section", "enabled": "1", "action": "fptn", "fptn_server_host": "198.51.100.77", "fptn_token": "t" }' >"$WORK_DIR/case.json"
check "FPTN server host added" 1

# Settings both copies already covered keep agreeing.
for extra in ', "block_doh": "1"' ', "emergency_direct_bypass": "0"' ', "dns_intercept_all": "0"' \
             ', "excluded_ips": "192.168.1.9"' ', "route_router_traffic": "1"' ', "lite_mode": "1"'; do
  fixture "$extra" '' >"$WORK_DIR/case.json"
  check "setting$extra" 1
done

# A change nftables does not depend on must not force a rebuild in either copy.
fixture ', "dns_check_interval": "30s"' '' >"$WORK_DIR/case.json"
check "dns_check_interval only" 0

echo "PASS: nft reload signature parity"
