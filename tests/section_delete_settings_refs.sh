#!/usr/bin/env bash
. "$(dirname "${BASH_SOURCE[0]}")/lib/harness.sh"
set -eo pipefail

# Deleting a section must not leave settings pointing at it. A dangling
# download/tunnel reference is quarantined at runtime and, worse, the settings
# page showed the first offered section in its place.

ucode -L "$TACHYON_LIB" -e '
let connections = require("config.connections");

let data = {
    settings: {
        ".name": "settings", ".type": "settings",
        dns_detour_section: "Main",
        download_lists_via_proxy_section: "Main",
        download_components_via_proxy_section: "Main",
        warp_proxy_section: "Main",
        route_router_traffic_section: "Main",
        default_tunnel_section: "Main"
    },
    Main: { ".name": "Main", ".type": "section", action: "connection" },
    VPN: { ".name": "VPN", ".type": "section", action: "connection", outbound_detour_section: "Main" }
};

let cursor = {
    foreach: function(_pkg, type_name, cb) {
        for (let name in keys(data))
            if (data[name] && data[name][".type"] == type_name)
                cb(data[name]);
    },
    get: function(_pkg, sec, opt) { return data[sec] ? data[sec][opt] : null; },
    set: function(_pkg, sec, opt, val) { if (data[sec]) data[sec][opt] = val; return true; },
    delete: function(_pkg, sec, opt) {
        if (opt == null) delete data[sec];
        else if (data[sec]) delete data[sec][opt];
        return true;
    }
};

connections.cascade_delete_section(cursor, "tachyon", "Main");

let left = [];
for (let opt in [ "dns_detour_section", "download_lists_via_proxy_section", "download_components_via_proxy_section",
                  "warp_proxy_section", "route_router_traffic_section", "default_tunnel_section" ])
    if (data.settings[opt] == "Main")
        push(left, opt);
if (length(left) > 0) {
    warn("FAIL: settings still reference the deleted section: " + join(", ", left) + "\n");
    exit(1);
}
if (data.VPN.outbound_detour_section == "Main") {
    warn("FAIL: another section still detours through the deleted one\n");
    exit(1);
}
'

echo "PASS: section_delete_settings_refs"
