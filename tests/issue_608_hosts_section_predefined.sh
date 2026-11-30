#!/usr/bin/env bash
# issue #608: manual records on the Hosts section (action=hosts) were saved to
# UCI but never made it into dns.rules, so the core answered NXDOMAIN.
. "$(dirname "${BASH_SOURCE[0]}")/lib/harness.sh"
set -eo pipefail

GENERATOR_UC="$TACHYON_LIB/tachyon_core/generator.uc"

printf 'v0.5.7\n' > "$WORK_DIR/core_ver"

cat > "$WORK_DIR/fixture_hosts_section.json" << 'EOF'
{
  "settings": {
    ".name": "settings",
    ".type": "settings",
    "enabled": "1",
    "dns_type": "udp",
    "dns_server": "1.1.1.1",
    "service_listen_address": "127.0.0.1",
    "dns_hosts": "global.local 192.168.1.50"
  },
  "section": [
    {
      ".name": "hosts",
      ".type": "section",
      "label": "Hosts",
      "enabled": "1",
      "action": "hosts",
      "dns_hosts": "test.local 192.168.1.100\n192.168.1.101 other.test"
    },
    {
      ".name": "hosts_off",
      ".type": "section",
      "label": "Hosts (disabled)",
      "enabled": "0",
      "action": "hosts",
      "dns_hosts": "disabled.local 192.168.1.102"
    },
    {
      ".name": "sec_conn",
      ".type": "section",
      "enabled": "1",
      "action": "connection",
      "outbound_jsons": [ "{\"type\":\"direct\",\"tag\":\"sec_conn-out\"}" ],
      "dns_hosts": "stray.local 192.168.1.103"
    }
  ]
}
EOF

output="$WORK_DIR/out_hosts_section.json"
mkdir -p "$output.section-cache" "$output.rulesets"
TACHYON_CORE_VERSION_FILE="$WORK_DIR/core_ver" \
ucode -L "$TACHYON_LIB" "$GENERATOR_UC" generate-config-fixture \
  "$WORK_DIR/fixture_hosts_section.json" "$output" "127.0.0.1" "0" "1"

ucode -e '
let fs = require("fs");
let cfg = json(fs.readfile(ARGV[0]));
let answers = {};

for (let r in cfg.dns.rules || []) {
    if (r.action != "predefined")
        continue;
    let domains = type(r.domain) == "array" ? r.domain : (r.domain ? [ r.domain ] : []);
    for (let d in domains) {
        for (let a in r.answer || []) {
            if (a && a.name == d)
                answers[d] = a.value;
        }
    }
}

let expected = {
    "global.local": "192.168.1.50",
    "test.local": "192.168.1.100",
    "other.test": "192.168.1.101"
};
for (let d in expected) {
    if (answers[d] == null) {
        warn("missing predefined answer for " + d + "\n");
        exit(1);
    }
    if (answers[d] != expected[d]) {
        warn(d + " answers " + answers[d] + ", expected " + expected[d] + "\n");
        exit(2);
    }
}
for (let d in [ "disabled.local", "stray.local" ]) {
    if (answers[d] != null) {
        warn(d + " must not become a predefined answer\n");
        exit(3);
    }
}
' "$output" || fail "hosts section records are missing from dns.rules"

echo "issue #608 static hosts tests passed"
