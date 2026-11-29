#!/usr/bin/env bash
. "$(dirname "${BASH_SOURCE[0]}")/lib/harness.sh"
set -eo pipefail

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
      "user_domains": [ "vkuserphoto.ru" ],
      "condition_refs": [ "cond_dns_extra" ]
    },
    {
      ".name": "RuDNS_NoFake",
      ".type": "section",
      "enabled": "1",
      "action": "dns",
      "disable_fakeip": "1",
      "dns_type": "udp",
      "dns_server": [ "77.88.8.8" ],
      "user_domains": [ "direct-only.example" ]
    },
    {
      ".name": "RuDNS_CommunityOnly",
      ".type": "section",
      "enabled": "1",
      "action": "dns",
      "dns_type": "udp",
      "dns_server": [ "77.88.8.8" ],
      "community_lists": [ "russia_outside" ]
    }
  ],
  "condition": [
    {
      ".name": "cond_dns_extra",
      ".type": "condition",
      "enabled": "1",
      "condition_type": "atomic",
      "user_domains": [ "cond-dns.example" ]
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

# 1. Verify generator emits direct-out route rule BEFORE catch-all proxy rule, without duplicates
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

let route_rules = cfg.route.rules || [];
let rudns_direct_idx = -1;
let vpn_catchall_idx = -1;
let nofake_direct_count = 0;

for (let i = 0; i < length(route_rules); i++) {
    let r = route_rules[i];
    if (r.outbound == "direct-out" &&
        has(r.domain_suffix, "vkuserphoto.ru") &&
        has(r.domain_suffix, "cond-dns.example")) {
        if (rudns_direct_idx < 0)
            rudns_direct_idx = i;
    }
    if (r.outbound == "direct-out" && has(r.domain_suffix, "direct-only.example"))
        nofake_direct_count++;
    if (r.outbound == "VPN-out" && r.domain == null && r.domain_suffix == null &&
        r.domain_keyword == null && r.domain_regex == null && r.ip_cidr == null && r.rule_set == null) {
        if (vpn_catchall_idx < 0)
            vpn_catchall_idx = i;
    }
    if (r.rule_set != null) {
        for (let rs in as_arr(r.rule_set))
            assert(index(rs, "RuDNS_CommunityOnly") < 0, "Community-only DNS section must not emit route rule");
    }
}

assert(rudns_direct_idx >= 0, "Expected direct-out route rule for RuDNS domains (vkuserphoto.ru and cond-dns.example)");
assert(vpn_catchall_idx >= 0, "Expected VPN catch-all route rule");
assert(rudns_direct_idx < vpn_catchall_idx,
    sprintf("RuDNS direct-out rule (%d) must precede VPN catch-all (%d)", rudns_direct_idx, vpn_catchall_idx));
assert(nofake_direct_count == 1,
    sprintf("disable_fakeip DNS section must emit direct-out rule exactly once, got %d", nofake_direct_count));
' -- "$OUTPUT"

# 2. Verify trace_rules exposes dns_sections and excludes action=dns from exact_sections/winning_section
ucode -L "$TACHYON_LIB" -e '
let fs = require("fs");
let connections = require("config.connections");
let fixture = json(fs.readfile(ARGV[0]));

function assert(cond, msg) {
    if (!cond) {
        warn("FAIL: " + msg + "\n");
        exit(1);
    }
}

connections.set_item_sections_from_data(fixture);
let tr = connections.trace_rules({ mode: "exact", domain: "sun1-83.vkuserphoto.ru" }, fixture.section);

assert(type(tr.dns_sections) == "array" && length(tr.dns_sections) == 1,
    sprintf("Expected 1 entry in dns_sections, got: %J", tr.dns_sections));
assert(tr.dns_sections[0].id == "RuDNS" && tr.dns_sections[0].action == "dns",
    sprintf("Expected RuDNS in dns_sections, got: %J", tr.dns_sections[0]));
assert(tr.dns_sections[0].dns_server != "" && length(tr.dns_sections[0].hits) > 0,
    sprintf("Expected non-empty dns_server and hits in dns_sections[0], got: %J", tr.dns_sections[0]));

for (let es in (tr.exact_sections || []))
    assert(es.id != "RuDNS", "action=dns section must not appear in exact_sections");
assert(tr.winning_section == null || tr.winning_section.id != "RuDNS",
    "action=dns section must not be winning_section");
' -- "$WORK_DIR/fixture.json"

# 3. Verify route_explain prioritizes DNS section domain match before earlier catch-all VPN section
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

let cond_map = {};
for (let c in fixture.condition)
    cond_map[c[".name"]] = c;

let uci_cfg = {
    settings: fixture.settings,
    sections: fixture.section,
    conditions: cond_map,
    outbound_sources: {},
    outbound_groups: {},
    balancers: {},
    nodes: [],
    dns_hosts: []
};

let r1 = route_explain.explain_route("192.168.1.50", "sun1-83.vkuserphoto.ru", 443, "tcp", { uci_cfg });
assert(r1.success == true, "explain_route failed for vkuserphoto.ru");
assert(r1.verdict == "dns", sprintf("Expected verdict dns for vkuserphoto.ru, got %s (section=%s)", r1.verdict, r1.matched_section));
assert(r1.matched_section == "RuDNS", sprintf("Expected matched_section RuDNS, got %s", r1.matched_section));
assert(r1.matched_rule.action == "dns", sprintf("Expected matched_rule.action dns, got %s", r1.matched_rule.action));

let r2 = route_explain.explain_route("192.168.1.50", "sub.cond-dns.example", 443, "tcp", { uci_cfg });
assert(r2.success == true, "explain_route failed for sub.cond-dns.example");
assert(r2.verdict == "dns", sprintf("Expected verdict dns for sub.cond-dns.example, got %s (section=%s)", r2.verdict, r2.matched_section));
assert(r2.matched_section == "RuDNS", sprintf("Expected matched_section RuDNS for cond-dns, got %s", r2.matched_section));
' -- "$WORK_DIR/fixture.json"

echo "All dns_section_direct_route checks passed!"
