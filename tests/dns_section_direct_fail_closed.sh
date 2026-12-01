#!/usr/bin/env bash
. "$(dirname "${BASH_SOURCE[0]}")/lib/harness.sh"
set -eo pipefail

# A DNS section's direct rule is emitted before every connection section. It must
# not outrank a Fail-Closed section's explicit domains: a domain listed in both
# would otherwise go direct, also while that section's tunnel is down.

GENERATOR_UC="$TACHYON_LIB/tachyon_core/generator.uc"

cat >"$WORK_DIR/fixture.json" <<'JSON'
{
  "settings": {
    ".name": "settings",
    ".type": "settings",
    "enabled": "1",
    "dns_type": "udp",
    "dns_server": "1.1.1.1",
    "bootstrap_dns_server": "77.88.8.8",
    "service_listen_address": "127.0.0.1",
    "routing_strategy": "split"
  },
  "section": [
    {
      ".name": "AI",
      ".type": "section",
      "enabled": "1",
      "action": "connection",
      "fail_policy": "block",
      "user_domains": [ "chatgpt.com" ],
      "ip_cidr": [ "203.0.113.50/32" ],
      "outbound_jsons": [ "{\"type\":\"socks\",\"tag\":\"AI-out\",\"server\":\"198.51.100.20\",\"server_port\":1080}" ]
    },
    {
      ".name": "Keep",
      ".type": "section",
      "enabled": "1",
      "action": "connection",
      "fail_policy": "keep",
      "user_domains": [ "keep.example" ],
      "outbound_jsons": [ "{\"type\":\"socks\",\"tag\":\"Keep-out\",\"server\":\"198.51.100.30\",\"server_port\":1080}" ]
    },
    {
      ".name": "OldBlock",
      ".type": "section",
      "enabled": "0",
      "action": "connection",
      "fail_policy": "block",
      "user_domains": [ "disabled.example" ],
      "outbound_jsons": [ "{\"type\":\"socks\",\"tag\":\"Old-out\",\"server\":\"198.51.100.40\",\"server_port\":1080}" ]
    },
    {
      ".name": "VPN",
      ".type": "section",
      "enabled": "1",
      "action": "connection",
      "match_all": "1",
      "outbound_jsons": [ "{\"type\":\"socks\",\"tag\":\"VPN-out\",\"server\":\"198.51.100.10\",\"server_port\":1080}" ]
    },
    {
      ".name": "RuDNS",
      ".type": "section",
      "enabled": "1",
      "action": "dns",
      "dns_type": "udp",
      "dns_server": [ "77.88.8.8" ],
      "user_domains": [ "vkuserphoto.ru", "chatgpt.com", "keep.example", "disabled.example" ]
    }
  ]
}
JSON

OUTPUT="$WORK_DIR/out.json"
mkdir -p "$OUTPUT.section-cache" "$OUTPUT.rulesets"
TACHYON_LIB="$TACHYON_LIB" \
TACHYON_DNS_FAILOVER_STATE_FILE="$WORK_DIR/missing.json" \
ucode -L "$TACHYON_LIB" "$GENERATOR_UC" generate-config-fixture \
  "$WORK_DIR/fixture.json" "$OUTPUT" "127.0.0.1" "0" "1"

# 1. Generator: the DNS direct rule excludes what the Fail-Closed section matches.
ucode -L "$TACHYON_LIB" -e '
let fs = require("fs");
let cfg = json(fs.readfile(ARGV[0]));

function assert(cond, msg) {
    if (!cond) {
        warn("FAIL: " + msg + "\n");
        exit(1);
    }
}
function as_arr(v) {
    if (v == null) return [];
    return type(v) == "array" ? v : [ v ];
}
function has(arr, item) {
    for (let x in as_arr(arr))
        if (x == item) return true;
    return false;
}
function parts(rule) {
    return rule.type == "logical" ? as_arr(rule.rules) : [ rule ];
}

let rules = cfg.route.rules || [];
let direct = null, direct_idx = -1, catchall_idx = -1, ai_idx = -1;
for (let i = 0; i < length(rules); i++) {
    let r = rules[i];
    if (r.outbound == "direct-out") {
        for (let p in parts(r))
            if (!p.invert && has(p.domain_suffix, "vkuserphoto.ru")) {
                direct = r;
                direct_idx = i;
            }
    }
    if (r.outbound == "AI-out" && has(r.domain_suffix, "chatgpt.com") && ai_idx < 0)
        ai_idx = i;
    if (r.outbound == "VPN-out" && r.domain == null && r.domain_suffix == null &&
        r.domain_keyword == null && r.domain_regex == null && r.ip_cidr == null && r.rule_set == null && catchall_idx < 0)
        catchall_idx = i;
}

assert(direct != null, "expected a direct-out rule for the RuDNS domains");
assert(ai_idx >= 0, "expected the AI section to route chatgpt.com through AI-out");
assert(catchall_idx >= 0, "expected the VPN catch-all rule");
assert(direct_idx < catchall_idx, "the DNS direct rule must still outrank the catch-all section");

let excludes_ai = false, excludes_ai_ip = false, combined_and_bug = false, excludes_keep = false, excludes_disabled = false;
for (let p in parts(direct)) {
    if (!p.invert)
        continue;
    if (has(p.domain_suffix, "chatgpt.com")) {
        excludes_ai = true;
        if (p.ip_cidr != null)
            combined_and_bug = true;
    }
    if (has(p.ip_cidr, "203.0.113.50/32")) {
        excludes_ai_ip = true;
        if (p.domain != null || p.domain_suffix != null || p.rule_set != null)
            combined_and_bug = true;
    }
    if (has(p.domain_suffix, "keep.example")) excludes_keep = true;
    if (has(p.domain_suffix, "disabled.example")) excludes_disabled = true;
}
assert(excludes_ai, sprintf("DNS direct rule must exclude the Fail-Closed section domain chatgpt.com: %J", direct));
assert(excludes_ai_ip, sprintf("DNS direct rule must exclude the Fail-Closed section ip 203.0.113.50/32 in a separate inverted subrule: %J", direct));
assert(!combined_and_bug, sprintf("DNS direct rule must NOT merge domain* and ip_cidr into one AND-inverted subrule: %J", direct));
assert(!excludes_keep, "a section without Fail-Closed keeps the existing DNS-direct precedence");
assert(!excludes_disabled, "a disabled Fail-Closed section must not change the DNS direct rule");
' -- "$OUTPUT"

# 2. route_explain agrees with the generated rules.
ucode -L "$TACHYON_LIB" -e '
let fs = require("fs");
let route_explain = require("diagnostics.route_explain");
let fixture = json(fs.readfile(ARGV[0]));

function assert(cond, msg) {
    if (!cond) {
        warn("FAIL: " + msg + "\n");
        exit(1);
    }
}

let uci_cfg = {
    settings: fixture.settings,
    sections: fixture.section,
    conditions: {},
    outbound_sources: {},
    outbound_groups: {},
    balancers: {},
    nodes: [],
    dns_hosts: []
};

let ai = route_explain.explain_route("192.168.1.50", "chatgpt.com", 443, "tcp", { uci_cfg });
assert(ai.success == true, "explain_route failed for chatgpt.com");
assert(ai.matched_section == "AI", sprintf("chatgpt.com must be explained by the Fail-Closed AI section, got %s (verdict %s)", ai.matched_section, ai.verdict));

let ru = route_explain.explain_route("192.168.1.50", "sun1-83.vkuserphoto.ru", 443, "tcp", { uci_cfg });
assert(ru.matched_section == "RuDNS" && ru.verdict == "dns", sprintf("vkuserphoto.ru must stay on RuDNS, got %s/%s", ru.matched_section, ru.verdict));

let keep = route_explain.explain_route("192.168.1.50", "keep.example", 443, "tcp", { uci_cfg });
assert(keep.matched_section == "RuDNS", sprintf("keep.example keeps the existing DNS precedence, got %s", keep.matched_section));
' -- "$WORK_DIR/fixture.json"

echo "PASS: dns_section_direct_fail_closed"
