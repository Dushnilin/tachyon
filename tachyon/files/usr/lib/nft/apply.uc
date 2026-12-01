#!/usr/bin/env ucode

let fs = require("fs");
let common = require("core.common");
let helpers = require("core.helpers");
let core_ip = require("core.ip");
let uci_core = require("core.uci");
let kill_switch = require("service.kill_switch");
let rule_config = require("config.rule");
let domain_config = require("config.domain");
let connections = require("config.connections");
let routing_rulesets = require("routing.rulesets");
let core_rulesets = require("tachyon_core.rulesets");
let runtime_constants = require("tachyon_core.constants");
const CONFIG_NAME = getenv("TACHYON_CONFIG_NAME") || "tachyon";
const DNS_BLOCK_PORT = int(getenv("TACHYON_CORE_DNS_BLOCK_INBOUND_PORT") || runtime_constants.DNS_BLOCK_INBOUND_PORT);
const DNS_BLOCK_TARGET = ":" + DNS_BLOCK_PORT;
const DNS_SOURCE_SET = runtime_constants.DNS_SOURCE_SET;
const DNS_SOURCE6_SET = runtime_constants.DNS_SOURCE6_SET;
const DEFAULT_FAKEIP_MARK = getenv("NFT_FAKEIP_MARK") || runtime_constants.FAKEIP_MARK || "0x04000000";

let common_read_json_file = common.read_json_file;
let list_option = common.list_option;
let bool_option = common.bool_option;
let as_string = common.as_string;
let array_or_empty = common.array_or_empty;
let object_or_empty = common.object_or_empty;
let option = common.option;
let disable_quic_mode = common.disable_quic_mode;
let write_compact_string_array = common.write_compact_string_array;
let unlink_file = common.unlink_file;
let shell_quote = common.shell_quote;
let command_from_args = common.command_from_args;
let command_output_from_args = common.command_output_from_args;

function arg_bool(value) {
    value = lc(as_string(value));
    return value == "1" || value == "true" || value == "yes";
}

let _tachyon_uci_all = null;
let _tachyon_uci_by_type = null;
let _section_cond_csv_cache = {};
let _section_ports_csv_cache = {};
let _runtime_fail_cache = null;
let _community_subnet_file_cache = {};
let _file_chunks_cache = {};
let _server_firewall_synced_in_proc = false;

function ensure_tachyon_uci_cache() {
    if (_tachyon_uci_all != null)
        return;
    let all = object_or_empty(uci_core.get_all(CONFIG_NAME));
    let by_type = {};
    for (let _name, sec in all) {
        if (type(sec) != "object")
            continue;
        let t = as_string(sec[".type"] || "");
        if (t == "")
            continue;
        if (by_type[t] == null)
            by_type[t] = [];
        push(by_type[t], sec);
    }
    _tachyon_uci_all = all;
    _tachyon_uci_by_type = by_type;
    connections.set_item_sections_from_data(by_type);
}

function uci_section(section_name) {
    ensure_tachyon_uci_cache();
    let sname = as_string(section_name);
    if (_tachyon_uci_all[sname] != null)
        return object_or_empty(_tachyon_uci_all[sname]);
    if (sname == "settings" || sname == "telegram" || sname == "guest_mode") {
        let typed = _tachyon_uci_by_type[sname];
        if (type(typed) == "array" && length(typed) > 0)
            return object_or_empty(typed[0]);
    }
    return object_or_empty(uci_core.get_all(CONFIG_NAME, section_name));
}

function uci_sections(type_name) {
    ensure_tachyon_uci_cache();
    let list = _tachyon_uci_by_type[as_string(type_name)];
    return type(list) == "array" ? list : [];
}

function uci_settings() {
    return uci_section("settings");
}

const CT_LITE_PROXY_MARK = "0x00400000";
const CT_LITE_DIRECT_MARK = "0x00800000";

function lite_mode_enabled(settings) {
    if (type(settings) != "object")
        settings = uci_settings();
    return bool_option(settings, "lite_mode", false);
}

// True only in tproxy mode.
//
// The intercept rules below hand marked packets to a tproxy socket. In socks mode
// there is no such socket, and in tun mode the core owns the routes - leaving the
// redirect in place would send every packet to a listener nothing is steering
// towards, and the two would fight over the same traffic. The rules are skipped
// whole rather than made conditional one by one: marking without redirect is
// harmless, redirect without a listener is not.
function tproxy_intercept_enabled() {
    let mode = lc(trim(as_string(option(uci_settings(), "proxy_mode", "tproxy"))));
    return mode != "socks" && mode != "tun";
}

// The tun device in tun mode, null otherwise (forward guard, inbound replies,
// bypass marking). Declared up here: ucode resolves a function name where the
// caller is compiled, so every user must come after it.
function fail_closed_guard_tun_if() {
    let settings = uci_settings();
    if (lc(trim(as_string(option(settings, "proxy_mode", "tproxy")))) != "tun")
        return null;
    return trim(as_string(option(settings, "tun_interface", runtime_constants.TUN_INTERFACE))) || runtime_constants.TUN_INTERFACE;
}

function fail_closed_guard_enabled() {
    return lc(trim(as_string(option(uci_settings(), "proxy_mode", "tproxy")))) != "socks";
}

function embedded_tailscale_enabled(sections, servers) {
    if (sections == null)
        sections = uci_sections("section");
    if (servers == null)
        servers = uci_sections("server");
    for (let srv in array_or_empty(servers)) {
        srv = object_or_empty(srv);
        if (!bool_option(srv, "enabled", true))
            continue;
        if (lc(trim(option(srv, "protocol", ""))) == "tailscale")
            return true;
    }
    for (let sec in array_or_empty(sections)) {
        sec = object_or_empty(sec);
        if (!bool_option(sec, "enabled", true))
            continue;
        if (lc(trim(option(sec, "action", ""))) == "tailscale")
            return true;
        if (length(connections.embedded_tailscale_sources(sec)) > 0)
            return true;
        for (let uri in list_option(sec, "connection_uris")) {
            let u = lc(trim(as_string(uri)));
            if (index(u, "tailscale://") == 0)
                return true;
        }
        for (let j_str in connections.outbound_jsons(sec)) {
            try {
                let parsed = json(as_string(j_str));
                let items = type(parsed) == "array" ? parsed : [ parsed ];
                for (let item in items) {
                    if (type(item) == "object" && lc(trim(as_string(item.type || ""))) == "tailscale")
                        return true;
                }
            } catch (e) {}
        }
    }
    return false;
}

function tailscale_nft_signature_value(sections, servers) {
    let parts = [];
    for (let srv in array_or_empty(servers)) {
        srv = object_or_empty(srv);
        if (!bool_option(srv, "enabled", true))
            continue;
        if (lc(trim(option(srv, "protocol", ""))) != "tailscale")
            continue;
        let name = as_string(srv[".name"] || "");
        push(parts, "srv:" + name + ":tachyon-core");
    }
    for (let sec in array_or_empty(sections)) {
        sec = object_or_empty(sec);
        if (!bool_option(sec, "enabled", true))
            continue;
        let name = as_string(sec[".name"] || "");
        let act = lc(trim(option(sec, "action", "")));
        if (act == "tailscale")
            push(parts, "sec:" + name + ":embedded");
        for (let src in connections.embedded_tailscale_sources(sec)) {
            src = object_or_empty(src);
            let src_name = as_string(src[".name"] || option(src, "id", ""));
            push(parts, "src:" + name + ":" + src_name);
        }
        for (let uri in list_option(sec, "connection_uris")) {
            let u = lc(trim(as_string(uri)));
            if (index(u, "tailscale://") == 0)
                push(parts, "uri:" + name + ":" + u);
        }
        for (let j_str in connections.outbound_jsons(sec)) {
            try {
                let parsed = json(as_string(j_str));
                let items = type(parsed) == "array" ? parsed : [ parsed ];
                for (let item in items) {
                    if (type(item) == "object" && lc(trim(as_string(item.type || ""))) == "tailscale")
                        push(parts, "json:" + name + ":" + as_string(item.tag || ""));
                }
            } catch (e) {}
        }
    }
    if (length(parts) == 0)
        return "";
    sort(parts);
    return join("|", parts);
}

// Marks used for tunnel forwarding inside 0x00ff0000:
//  - 0x00200000: Tailscale native exit-node mark (providers/tailscale/runtime.uc)
//  - 0x00040000: Standalone tailscaled subnet-router forward mark
// tailscaled uses 0x00080000 for its own outer sockets, not ordinary LAN
// packets. Protect those sockets separately in output so IP-list rules cannot
// recapture the transport that carries the tunnel (#318).
const TAILSCALE_TUNNEL_BYPASS_MARK_MASK = "0x00240000";
const TAILSCALE_DAEMON_BYPASS_MARK = "0x00080000";

function tailscale_bypass_active() {
    return fs.stat("/sys/class/net/tailscale0") != null;
}

let _fptn_state_cache = null;

function decode_fptn_token_hosts(raw_token) {
    let token = trim(as_string(raw_token || ""));
    if (token == "")
        return [];
    let hash_idx = index(token, "#");
    if (hash_idx >= 0)
        token = substr(token, 0, hash_idx);

    let body = "";
    let compressed = false;
    if (substr(token, 0, 8) == "fptnb://") {
        body = substr(token, 8);
        compressed = true;
    } else if (substr(token, 0, 6) == "fptnb:") {
        body = substr(token, 6);
        if (substr(body, 0, 2) == "//")
            body = substr(body, 2);
        compressed = true;
    } else if (substr(token, 0, 7) == "fptnb//") {
        body = substr(token, 7);
        compressed = true;
    } else if (substr(token, 0, 7) == "fptn://") {
        body = substr(token, 7);
    } else if (substr(token, 0, 5) == "fptn:") {
        body = substr(token, 5);
        if (substr(body, 0, 2) == "//")
            body = substr(body, 2);
    } else {
        return [];
    }

    let payload = null;
    if (compressed) {
        let core_bin = getenv("TACHYON_CORE_BIN") || "/usr/bin/tachyon-core";
        if (fs.stat(core_bin) != null) {
            let out = command_output_from_args([ core_bin, "fptn", "decode", "fptnb:" + body ]);
            if (out != "") {
                try { payload = json(out); } catch (e) {}
            }
        }
    } else {
        let norm = replace(replace(replace(body, /[ \t\r\n]+/g, ""), /-/g, "+"), /_/g, "/");
        while (length(norm) % 4 != 0)
            norm += "=";
        let raw = b64dec(norm);
        if (raw != null && raw != "") {
            try { payload = json(raw); } catch (e) {}
        }
    }
    if (type(payload) != "object")
        return [];

    let hosts = [];
    for (let key in [ "servers", "censorship_zone_servers" ]) {
        for (let srv in array_or_empty(payload[key])) {
            if (type(srv) == "object") {
                let h = trim(as_string(srv.host || ""));
                if (h != "")
                    push(hosts, h);
            }
        }
    }
    return hosts;
}

function collect_fptn_bypass_state() {
    if (_fptn_state_cache != null)
        return _fptn_state_cache;

    let active = false;
    let seen_v4 = {};
    let seen_v6 = {};
    let v4 = [];
    let v6 = [];
    let add_host = function(raw_h) {
        let h = trim(as_string(raw_h || ""));
        if (h == "")
            return;
        let fam = core_ip.ip_family(h);
        if (fam == 4) {
            if (!seen_v4[h]) { seen_v4[h] = true; push(v4, h); }
        } else if (fam == 6) {
            if (!seen_v6[h]) { seen_v6[h] = true; push(v6, h); }
        }
    };

    for (let sec in uci_sections("section")) {
        if (!bool_option(sec, "enabled", true))
            continue;
        let act = lc(trim(option(sec, "action", "")));
        if (act == "fptn") {
            active = true;
            add_host(option(sec, "fptn_server_host", ""));
            add_host(option(sec, "preferred_server", ""));
            let tok = connections && connections.fptn_section_token ? connections.fptn_section_token(sec) : option(sec, "fptn_token", "");
            for (let h in decode_fptn_token_hosts(tok))
                add_host(h);
        }
        for (let uri in list_option(sec, "connection_uris")) {
            let u = trim(as_string(uri));
            if (index(u, "fptn:") == 0 || index(u, "fptnb:") == 0 || index(u, "fptn://") == 0 || index(u, "fptnb://") == 0) {
                active = true;
                for (let h in decode_fptn_token_hosts(u))
                    add_host(h);
            }
        }
    }

    for (let src in uci_sections("outbound_source")) {
        if (!bool_option(src, "enabled", true))
            continue;
        let stype = lc(trim(option(src, "source_type", "")));
        let suri = trim(option(src, "access_token", option(src, "uri", option(src, "fptn_token", ""))));
        if (stype == "fptn" || index(suri, "fptn:") == 0 || index(suri, "fptnb:") == 0 || index(suri, "fptn://") == 0 || index(suri, "fptnb://") == 0) {
            active = true;
            add_host(option(src, "server", ""));
            add_host(option(src, "preferred_server", ""));
            for (let h in decode_fptn_token_hosts(suri))
                add_host(h);
        }
    }

    let core_cfg = common_read_json_file(common.core_config_path());
    if (type(core_cfg) == "object" && type(core_cfg.outbounds) == "array") {
        for (let ob in core_cfg.outbounds) {
            if (type(ob) == "object" && as_string(ob.type || "") == "fptn") {
                active = true;
                add_host(ob.server);
                for (let h in decode_fptn_token_hosts(ob.token))
                    add_host(h);
            }
        }
    }

    _fptn_state_cache = { active: active, v4: v4, v6: v6 };
    return _fptn_state_cache;
}

function fptn_bypass_active() {
    return collect_fptn_bypass_state().active;
}

function section_by_name(sections, section_name) {
    section_name = as_string(section_name);
    for (let section in sections)
        if (as_string(section[".name"]) == section_name)
            return section;
    return null;
}

function write_text_file(path, text) {
    let result = fs.writefile(path, as_string(text));
    if (result == null)
        return false;
    if (type(result) == "boolean" && !result)
        return false;
    return true;
}

function file_executable(path) {
    let stat = fs.stat(as_string(path));
    if (stat == null || stat.mode == null)
        return false;

    return (int(stat.mode) & 73) != 0;
}

function nft_csv_values(csv) {
    let result = [];

    for (let item in split(as_string(csv), ",")) {
        item = trim(replace(as_string(item), /\r/g, ""));
        if (item != "")
            push(result, item);
    }

    return result;
}

const NFT_BATCH_FILE = getenv("TACHYON_NFT_BATCH_FILE") || "";
let memory_batch_lines = null;
let memory_batch_mode = "";

function batch_active() {
    return NFT_BATCH_FILE != "" || memory_batch_lines != null;
}

function can_use_internal_nft_batch() {
    if (NFT_BATCH_FILE != "")
        return false;
    if (getenv("TACHYON_FORCE_NFT_BATCH") == "1")
        return true;
    if (getenv("TACHYON_DISABLE_NFT_BATCH") == "1")
        return false;
    if (getenv("NFT_LOG") != null || getenv("NFT_LOG_PATH") != null ||
        getenv("TACHYON_UCI_STATE_FILE") != null || getenv("UCI_STATE") != null)
        return false;
    return true;
}

function nft_batch_append(text) {
    if (memory_batch_lines != null) {
        for (let line in split(as_string(text), "\n")) {
            if (line != "")
                push(memory_batch_lines, line);
        }
        return true;
    }
    let file = fs.open(NFT_BATCH_FILE, "a");
    if (!file)
        return false;
    let written = file.write(text);
    let closed = file.close();
    return written == length(text) && closed != false;
}

function run_args(args) {
    if (batch_active() && args[0] == "nft" && args[1] in [ "add", "insert", "delete", "flush", "replace" ])
        return nft_batch_append(join(" ", slice(args, 1)) + "\n");
    return system(command_from_args(args)) == 0;
}

function run_args_quiet(args) {
    if (batch_active() && args[0] == "nft" && args[1] in [ "add", "insert", "delete", "flush", "replace" ])
        return nft_batch_append(join(" ", slice(args, 1)) + "\n");
    return system(command_from_args(args) + " >/dev/null 2>&1") == 0;
}

function command_output_quiet_from_args(args) {
    let pipe = fs.popen(command_from_args(args) + " 2>/dev/null", "r");
    if (!pipe)
        return "";

    let data = pipe.read("all");
    let status = pipe.close();
    if (status != 0 || data == null)
        return "";

    return as_string(data);
}

function log_to_kmsg(message, level) {
    if (getenv("LOGGER_LOG") != null)
        return false;

    let priority = 6;
    let lvl = as_string(level || "info");
    if (lvl == "warn") priority = 4;
    else if (lvl == "fatal") priority = 3;
    else if (lvl == "debug") priority = 7;

    let kmsg = fs.open("/dev/kmsg", "w");
    if (kmsg) {
        kmsg.write(sprintf("<%d>tachyon: [%s] %s\n", priority, lvl, as_string(message)));
        kmsg.close();
        return true;
    }
    return false;
}

function log_debug(message) {
    if (!log_to_kmsg(message, "debug"))
        run_args([ "logger", "-t", "tachyon", "[debug] " + as_string(message) ]);
}

function log_warn(message) {
    if (!log_to_kmsg(message, "warn"))
        run_args([ "logger", "-t", "tachyon", "[warn] " + as_string(message) ]);
}

function log_fatal(message) {
    if (!log_to_kmsg(message, "fatal"))
        run_args([ "logger", "-t", "tachyon", "[fatal] " + as_string(message) ]);
}

function strip_list_comment(line) {
    line = replace(as_string(line), /^(full|keyword|regex):[[:space:]]*\/\/.*$/, "");
    line = replace(line, /^(full|keyword|regex):[[:space:]]*#.*$/, "");
    line = replace(line, /[[:space:]]*\/\/.*$/, "");
    return replace(line, /[[:space:]]*#.*$/, "");
}

function print_csv(values) {
    for (let i = 0; i < length(values); i++) {
        if (i > 0)
            print(",");
        print(as_string(values[i]));
    }
    if (length(values) > 0)
        print("\n");
}

function text_list_values(value, separator_mode) {
    let result = [];
    separator_mode = as_string(separator_mode);

    for (let line in split(as_string(value), "\n")) {
        line = strip_list_comment(line);
        line = separator_mode == "comma-space"
            ? replace(line, /[ ,]/g, "\n")
            : replace(line, /,/g, "\n");

        for (let item in split(line, "\n")) {
            item = trim(replace(item, /\r/g, ""));
            if (item != "")
                push(result, item);
        }
    }

    return result;
}

function text_list_to_csv(value, separator_mode) {
    print_csv(text_list_values(value, separator_mode));
}

function csv_to_json_array(value) {
    value = as_string(value);
    if (value == "") {
        print("[]\n");
        return;
    }

    write_compact_string_array(split(value, ","));
}

function csv_list_contains(value, needle) {
    needle = as_string(needle);
    if (needle == "")
        return false;

    for (let item in split(as_string(value), ",")) {
        if (item == needle)
            return true;
    }

    return false;
}

function cache_key_is_safe(value) {
    value = as_string(value);
    return value != "" && match(value, /^[A-Za-z0-9_]+$/) != null;
}

function cache_path(enabled, cache_dir, namespace, section, key, kind) {
    if (as_string(enabled) != "1")
        exit(1);

    cache_dir = as_string(cache_dir);
    if (cache_dir == "")
        exit(1);

    if (!cache_key_is_safe(namespace) || !cache_key_is_safe(section) ||
        !cache_key_is_safe(key) || !cache_key_is_safe(kind))
        exit(1);

    print(cache_dir, "/", namespace, "_", section, "_", key, "_", kind, "\n");
}

function valid_ipv4(value) {
    return core_ip.valid_ipv4(value, false, false);
}

function valid_ipv4_cidr(value) {
    return core_ip.valid_ipv4_cidr(value, false);
}

function nft_ip_or_cidr(value) {
    return core_ip.nft_ip_or_cidr(value);
}

function domain_subnet_line_values(data) {
    let result = [];

    for (let line in split(as_string(data), "\n")) {
        line = trim(replace(strip_list_comment(line), /\r/g, ""));
        if (line != "")
            push(result, line);
    }

    return result;
}

function normalize_domain_subnet_value(value, kind) {
    kind = as_string(kind);
    if (kind == "domains") {
        if (core_ip.valid_ip_or_cidr(value))
            return null;
        return domain_config.suffix_to_ascii(value);
    }
    if (kind == "subnets")
        return core_ip.valid_ip_or_cidr(value) ? value : null;

    exit(1);
}

function filter_domain_subnet_values(values, kind) {
    let result = [];
    kind = as_string(kind);

    if (kind != "domains" && kind != "subnets")
        exit(1);

    for (let value in values) {
        let normalized = normalize_domain_subnet_value(value, kind);
        if (normalized != null)
            push(result, normalized);
    }

    return result;
}

function combined_domain_text_csv(value, requested_kind) {
    let result = rule_config.combined_domain_text_csv_value(value, requested_kind);
    if (result != "")
        print(result, "\n");
}

function combined_domain_csv(value, requested_kind) {
    let result = rule_config.combined_domain_csv_value(value, requested_kind);
    if (result != "")
        print(result, "\n");
}

function list_value_csv(value) {
    value = as_string(value);
    if (value != "")
        print(replace(value, / /g, ","), "\n");
}

function legacy_condition_csv_value(kind, text_mode, conditions_text_mode, text_value, list_value) {
    return rule_config.legacy_condition_csv_value(kind, text_mode, conditions_text_mode, text_value, list_value);
}

function rule_condition_csv_value(key, kind, text_mode, conditions_text_mode, text_value, list_value, combined_text_value, combined_list_value) {
    return rule_config.rule_condition_csv_value(key, kind, text_mode, conditions_text_mode, text_value, list_value, combined_text_value, combined_list_value);
}

function rule_condition_csv(key, kind, text_mode, conditions_text_mode, text_value, list_value, combined_text_value, combined_list_value) {
    let value = rule_condition_csv_value(key, kind, text_mode, conditions_text_mode, text_value, list_value, combined_text_value, combined_list_value);

    if (value != "")
        print(value, "\n");
}

function legacy_condition_csv(kind, text_mode, conditions_text_mode, text_value, list_value) {
    let value = legacy_condition_csv_value(kind, text_mode, conditions_text_mode, text_value, list_value);
    if (value != "")
        print(value, "\n");
}

function domain_subnet_text_csv(value, kind) {
    print_csv(filter_domain_subnet_values(text_list_values(value, "comma-space"), kind));
}

function domain_subnet_file_csv(path, kind) {
    let data = fs.readfile(path);
    if (data == null)
        exit(1);

    print_csv(filter_domain_subnet_values(domain_subnet_line_values(data), kind));
}

function split_domain_subnet_file(path, domains_path, subnets_path) {
    let data = fs.readfile(path);
    if (data == null)
        exit(1);

    let domains = [];
    let subnets = [];

    for (let value in domain_subnet_line_values(data)) {
        if (core_ip.valid_ip_or_cidr(value))
            push(subnets, value);
        else {
            let domain = normalize_domain_subnet_value(value, "domains");
            if (domain != null)
                push(domains, domain);
        }
    }

    if (!write_text_file(domains_path, length(domains) > 0 ? join("\n", domains) + "\n" : ""))
        exit(1);
    if (!write_text_file(subnets_path, length(subnets) > 0 ? join("\n", subnets) + "\n" : ""))
        exit(1);
}

function normalize_port_number_value(value) {
    return rule_config.normalize_port_number_value(value);
}

function normalize_port_condition_value(value) {
    return rule_config.normalize_port_condition_value(value);
}

function normalize_port_condition_for_nft(value) {
    let normalized = normalize_port_condition_value(value);
    if (normalized == null)
        exit(1);
    print(normalized, "\n");
}

function normalize_port_range_value(value) {
    return rule_config.normalize_port_range_value(value);
}

function rule_ports_csv_value(list_values, text_value) {
    return rule_config.rule_ports_csv_value(list_values, text_value);
}

function rule_ports_csv(list_values, text_value) {
    let value = rule_ports_csv_value(list_values, text_value);
    if (value != "")
        print(value, "\n");
}

function rule_port_values(csv) {
    let result = [];

    for (let item in split(as_string(csv), ",")) {
        if (index(item, "-") >= 0)
            continue;

        let port = normalize_port_number_value(item);
        if (port != null)
            push(result, port);
    }

    return result;
}

function rule_port_ranges(csv) {
    let result = [];

    for (let item in split(as_string(csv), ",")) {
        if (index(item, "-") < 0)
            continue;

        let range = normalize_port_range_value(item);
        if (range != null)
            push(result, range);
    }

    return result;
}

function csv_to_lines_file(csv, path) {
    if (!fs.writefile(path, replace(as_string(csv) + "\n", /,/g, "\n")))
        exit(1);
}

function nft_create_table(name) {
    return run_args([ "nft", "add", "table", "inet", name ]);
}

let NON_INTERVAL_PORT_SETS = {};
let NFT_BATCH_SET_METADATA = {};

function nft_create_set(table, name, definition) {
    if (NFT_BATCH_FILE != "" || memory_batch_mode == "populate") {
        if (NFT_BATCH_SET_METADATA[table] == null) {
            let metadata = null;
            try { metadata = json(command_output_quiet_from_args([ "nft", "-j", "-t", "list", "table", "inet", table ])); } catch (e) {}
            NFT_BATCH_SET_METADATA[table] = {};
            for (let item in array_or_empty(object_or_empty(metadata).nftables)) {
                let set = object_or_empty(item.set);
                if (set.name) NFT_BATCH_SET_METADATA[table][set.name] = set;
            }
        }
        let existing = NFT_BATCH_SET_METADATA[table][name];
        if (existing != null) {
            // Keep the actual kernel schema, including the established fallback
            // for systems without interval-concatenation support.
            if (index(as_string(definition), ". inet_service") >= 0 && !("interval" in array_or_empty(existing.flags)))
                NON_INTERVAL_PORT_SETS[as_string(table) + ":" + as_string(name)] = true;
            return true;
        }
    }
    return run_args([ "nft", "add", "set", "inet", table, name, definition ]);
}

function nft_create_ipv4_set(table, name) {
    return nft_create_set(table, name, "{ type ipv4_addr; flags interval; auto-merge; }");
}

function nft_create_ipv6_set(table, name) {
    return nft_create_set(table, name, "{ type ipv6_addr; flags interval; auto-merge; }");
}

function nft_create_inet_service_set(table, name) {
    return nft_create_set(table, name, "{ type inet_service; flags interval; auto-merge; }");
}

function nft_create_ipv4_port_set(table, name) {
    if (nft_create_set(table, name, "{ type ipv4_addr . inet_service; flags interval; }"))
        return true;
    log_warn("Kernel lacks nft_set_pipapo support for interval concat set " + as_string(name) + "; falling back to non-interval set");
    if (nft_create_set(table, name, "{ type ipv4_addr . inet_service; }")) {
        NON_INTERVAL_PORT_SETS[as_string(table) + ":" + as_string(name)] = true;
        return true;
    }
    return false;
}

function nft_create_ipv6_port_set(table, name) {
    if (nft_create_set(table, name, "{ type ipv6_addr . inet_service; flags interval; }"))
        return true;
    log_warn("Kernel lacks nft_set_pipapo support for interval concat set " + as_string(name) + "; falling back to non-interval set");
    if (nft_create_set(table, name, "{ type ipv6_addr . inet_service; }")) {
        NON_INTERVAL_PORT_SETS[as_string(table) + ":" + as_string(name)] = true;
        return true;
    }
    return false;
}

function nft_create_ifname_set(table, name) {
    return nft_create_set(table, name, "{ type ifname; flags interval; }");
}

function nft_create_ether_set(table, name) {
    return nft_create_set(table, name, "{ type ether_addr; flags interval; }");
}

function nft_filter_non_interval_elements(elements) {
    let kept = [];
    for (let item in split(as_string(elements), ",")) {
        item = trim(item);
        if (item == "")
            continue;
        if (index(item, "/") >= 0 || index(item, "-") >= 0)
            continue;
        push(kept, item);
    }
    return join(", ", kept);
}

function nft_add_set_elements(table, set_name, elements) {
    if (NON_INTERVAL_PORT_SETS[as_string(table) + ":" + as_string(set_name)]) {
        elements = nft_filter_non_interval_elements(elements);
        if (elements == "")
            return true;
    }
    if (batch_active())
        return nft_batch_append(sprintf("add element inet %s %s { %s }\n", table, set_name, as_string(elements)));
    let stamp = clock();
    let tmp_path = sprintf("/tmp/nft_elements.%d.%d.tmp", stamp[0], stamp[1]);
    let rules_content = sprintf("add element inet %s %s { %s }\n", table, set_name, as_string(elements));
    
    let write_stamp = clock();
    let real_tmp = sprintf("%s.write.%d.%d", tmp_path, write_stamp[0], write_stamp[1]);
    if (fs.writefile(real_tmp, rules_content) == null) {
        fs.unlink(real_tmp);
        return false;
    }
    if (!fs.rename(real_tmp, tmp_path)) {
        fs.unlink(real_tmp);
        return false;
    }

    let cmd_str = sprintf("nft -f %s", shell_quote(tmp_path));
    let res = system(cmd_str + " 2>/tmp/nft_err.log");
    fs.unlink(tmp_path);

    if (res != 0) {
        let err_msg = trim(as_string(fs.readfile("/tmp/nft_err.log") || ""));
        log_warn("nft add element failed: cmd='" + cmd_str + "', code=" + res + ", err='" + err_msg + "'");
    }
    fs.unlink("/tmp/nft_err.log");
    return res == 0;
}

function whitespace_values(value) {
    let result = [];

    for (let item in split(replace(as_string(value), /[[:space:]]+/g, " "), " ")) {
        item = trim(item);
        if (item != "")
            push(result, item);
    }

    return result;
}

function nft_create_chain(table, name, definition) {
    return run_args([ "nft", "add", "chain", "inet", table, name, definition ]);
}

function nft_add_rule(table, chain, args) {
    let command = [ "nft", "add", "rule", "inet", table, chain ];
    for (let arg in args)
        push(command, arg);
    return run_args(command);
}

function nft_insert_rule(table, chain, args) {
    let command = [ "nft", "insert", "rule", "inet", table, chain ];
    for (let arg in args)
        push(command, arg);
    return run_args(command);
}

function nft_try_create_chain(table, name, definition) {
    return run_args_quiet([ "nft", "add", "chain", "inet", table, name, definition ]);
}

function nft_try_add_rule(table, chain, args) {
    let command = [ "nft", "add", "rule", "inet", table, chain ];
    for (let arg in args)
        push(command, arg);
    return run_args_quiet(command);
}

let LOCALV4_RANGES = [
    "0.0.0.0/8",
    "10.0.0.0/8",
    "127.0.0.0/8",
    "169.254.0.0/16",
    "172.16.0.0/12",
    "192.0.0.0/24",
    "192.0.2.0/24",
    "192.88.99.0/24",
    "192.168.0.0/16",
    "198.51.100.0/24",
    "203.0.113.0/24",
    "224.0.0.0/4",
    "240.0.0.0-255.255.255.255"
];

let LOCALV6_RANGES = [
    "::/128",
    "::1/128",
    "64:ff9b::/96",
    "100::/64",
    "2001:db8::/32",
    "fc00::/7",
    "fe80::/10",
    "ff00::/8"
];

function default_arg(value, fallback) {
    value = as_string(value);
    return value == "" ? fallback : value;
}

function combined_domain_condition_text(section) {
    if (type(object_or_empty(section)["domain"]) != "array") {
        let value = option(section, "domain", "");
        if (value != "")
            return value;
    }

    return option(section, "domain_suffix_text", "");
}

function single_rule_condition_csv(section, key, kind) {
    return rule_condition_csv_value(
        key,
        kind,
        option(section, key + "_text_mode", "0"),
        option(section, "conditions_text_mode", "0"),
        option(section, key + "_text", ""),
        option(section, key, ""),
        combined_domain_condition_text(section),
        option(section, "domain_suffix", "")
    );
}

function section_rule_condition_csv(section, key, kind) {
    let sname = type(section) == "object" ? as_string(section[".name"] || "") : "";
    let cacheable = sname != "" && _tachyon_uci_all != null && _tachyon_uci_all[sname] == section;
    let ckey = cacheable ? (sname + "\t" + as_string(key) + "\t" + as_string(kind)) : "";
    if (ckey != "" && _section_cond_csv_cache[ckey] != null)
        return _section_cond_csv_cache[ckey];

    let parts = [];
    let base_csv = single_rule_condition_csv(section, key, kind);
    if (base_csv != "")
        push(parts, base_csv);
    for (let cond in connections.section_leaf_conditions(section)) {
        let cond_csv = single_rule_condition_csv(cond, key, kind);
        if (cond_csv != "")
            push(parts, cond_csv);
    }
    let res = join(",", parts);
    if (ckey != "")
        _section_cond_csv_cache[ckey] = res;
    return res;
}

function section_rule_ports_csv(section) {
    let sname = type(section) == "object" ? as_string(section[".name"] || "") : "";
    let cacheable = sname != "" && _tachyon_uci_all != null && _tachyon_uci_all[sname] == section;
    if (cacheable && _section_ports_csv_cache[sname] != null)
        return _section_ports_csv_cache[sname];

    let parts = [];
    let base_ports = rule_ports_csv_value(option(section, "ports", ""), option(section, "ports_text", ""));
    if (base_ports != "")
        push(parts, base_ports);
    for (let cond in connections.section_leaf_conditions(section)) {
        let cond_ports = rule_ports_csv_value(option(cond, "ports", ""), option(cond, "ports_text", ""));
        if (cond_ports != "")
            push(parts, cond_ports);
    }
    let res = join(",", parts);
    if (cacheable)
        _section_ports_csv_cache[sname] = res;
    return res;
}

function section_option_nonempty(section, key) {
    return option(section, key, "") != "";
}

function section_leaf_list_option(section, key) {
    let items = [];
    let seen = {};
    for (let v in list_option(section, key)) {
        v = as_string(v);
        if (v != "" && !seen[v]) {
            seen[v] = true;
            push(items, v);
        }
    }
    for (let cond in connections.section_leaf_conditions(section)) {
        for (let v in list_option(cond, key)) {
            v = as_string(v);
            if (v != "" && !seen[v]) {
                seen[v] = true;
                push(items, v);
            }
        }
    }
    return items;
}

function section_leaf_option_text(section, key) {
    let conds = connections.section_leaf_conditions(section);
    if (length(conds) == 0)
        return option(section, key, "");
    let parts = [];
    let base = option(section, key, "");
    if (base != "")
        push(parts, base);
    for (let cond in conds) {
        let val = option(cond, key, "");
        if (val != "")
            push(parts, val);
    }
    return join(" ", parts);
}

function section_has_destination_matchers(section) {
    return section_rule_condition_csv(section, "domain", "domains") != "" ||
        section_rule_condition_csv(section, "domain_suffix", "domains") != "" ||
        section_rule_condition_csv(section, "domain_keyword", "generic") != "" ||
        section_rule_condition_csv(section, "domain_regex", "generic") != "" ||
        section_rule_condition_csv(section, "ip_cidr", "subnets") != "" ||
        length(connections.community_lists(section)) > 0 ||
        length(connections.rule_sets(section)) > 0 ||
        length(connections.rule_sets_with_subnets(section)) > 0 ||
        length(connections.effective_domain_ip_lists(section)) > 0;
}

function section_action(section) {
    return option(section, "action", "");
}

function action_captures_traffic(action) {
    return action == "connection" || action == "proxy" || action == "outbound" || action == "vpn" ||
        action == "group" || action == "desync" ||
        action == "awg" || action == "warp" || action == "block" ||
        action == "wdtt" || action == "csqtt" || action == "fptn" ||
        action == "anytls" || action == "snell" || action == "mieru" || action == "naive" || action == "sudoku" ||
        action == "masque" || action == "openvpn" || action == "openconnect" ||
        action == "shadowtls" || action == "trusttunnel" || action == "tewfai";
}

function ensure_runtime_fail_cache() {
    if (_runtime_fail_cache != null)
        return _runtime_fail_cache;
    let fail_path = getenv("TACHYON_SECTION_FAIL_STATE_FILE") || "/var/run/tachyon/section-fail-state.json";
    let err_path = getenv("TACHYON_SECTION_ERRORS_FILE") || "/var/run/tachyon/section-errors.json";
    let deferred_path = getenv("TACHYON_SUBSCRIPTION_DEFERRED_SECTIONS_FILE") || "/var/run/tachyon/subscription-deferred-sections.state";
    let deferred_set = {};
    let deferred_raw = trim(as_string(fs.readfile(deferred_path) || ""));
    if (deferred_raw != "") {
        for (let item in split(deferred_raw, /[ \t\r\n]+/)) {
            if (item != "")
                deferred_set[item] = true;
        }
    }
    _runtime_fail_cache = {
        fail_state: common_read_json_file(fail_path),
        errors: common_read_json_file(err_path),
        deferred_set: deferred_set
    };
    return _runtime_fail_cache;
}

function section_is_failed_in_runtime(section_name) {
    section_name = as_string(section_name);
    if (section_name == "")
        return false;
    let cache = ensure_runtime_fail_cache();
    let fail_state = cache.fail_state;
    if (type(fail_state) == "object" && fail_state[section_name] != null) {
        let entry = fail_state[section_name];
        if (type(entry) == "object" ? arg_bool(entry.failed) : arg_bool(entry))
            return true;
    }
    let errors = cache.errors;
    if (type(errors) == "object" && as_string(errors[section_name] || "") != "")
        return true;
    if (cache.deferred_set[section_name])
        return true;
    return false;
}

function community_subnets_enabled(section) {
    let raw = lc(trim(option(section, "community_subnets", "1")));
    if (raw == "")
        return true;
    return raw != "0" && raw != "false" && raw != "no" && raw != "off";
}

function section_has_core_only_block_filters(section) {
    if (length(section_leaf_list_option(section, "protocol")) > 0 ||
        length(section_leaf_list_option(section, "excluded_protocol")) > 0 ||
        length(section_leaf_list_option(section, "excluded_domains")) > 0 ||
        trim(section_leaf_option_text(section, "excluded_domains_text")) != "" ||
        length(connections.geoip_country_list(section)) > 0)
        return true;
    for (let cond in array_or_empty(section.__inverted_conditions))
        if (type(cond) == "object")
            return true;
    for (let ref in list_option(section, "condition_refs"))
        if (substr(trim(as_string(ref)), 0, 1) == "!")
            return true;
    return false;
}

function section_priority_action(section) {
    let action = section_action(section);
    if (action == "bypass")
        return "bypass";
    if (action == "block" && !section_has_core_only_block_filters(section))
        return "block";
    if (action_captures_traffic(action)) {
        let fail_policy = lc(trim(option(section, "fail_policy", "keep")));
        if ((fail_policy == "block" || fail_policy == "direct") && section_is_failed_in_runtime(section[".name"]))
            return fail_policy == "block" ? "block" : "bypass";
        return "capture";
    }
    return "";
}

function section_priority_prefix(section) {
    return "tachyon_rule_" + as_string(section[".name"]);
}

// ip_ports / ip6_ports feed the TCP ip.port matchers, while udp_ip_ports /
// udp_ip6_ports feed the UDP ip.port matchers. Transport-neutral section
// ip+port entries populate both pairs; protocol-specific entries (such as
// Discord's Cloudflare Anycast UDP voice ports vs TCP media ports, or
// transport-scoped JSON rulesets) populate only their respective pair.
function section_priority_sets(section) {
    let prefix = section_priority_prefix(section);
    return {
        subnets: prefix + "_subnets",
        subnets6: prefix + "_subnets6",
        ports: prefix + "_ports",
        ip_ports: prefix + "_ip_ports",
        ip6_ports: prefix + "_ip6_ports",
        udp_ip_ports: prefix + "_udp_ip_ports",
        udp_ip6_ports: prefix + "_udp_ip6_ports",
        sources: prefix + "_sources",
        sources6: prefix + "_sources6"
    };
}

function section_source_ip_values(section) {
    let items = [];
    let raw = section_rule_condition_csv(section, "source_ip_cidr", "subnets");
    if (raw != "") {
        for (let v in nft_csv_values(raw))
            push(items, v);
    }
    for (let v in connections.resolved_source_ip_cidrs(section))
        push(items, v);
    for (let mac in list_option(section, "source_macs"))
        push(items, mac);
    for (let cond in connections.section_leaf_conditions(section)) {
        for (let mac in list_option(cond, "source_macs"))
            push(items, mac);
    }
    if (length(items) == 0)
        return "";
    let cidrs = core_ip.normalize_to_cidrs(items);
    return join(",", cidrs);
}

function section_has_source_ip_matchers(section) {
    return section_source_ip_values(section) != "";
}

function section_has_source_mac_matchers(section) {
    let seen = false;
    for (let m in list_option(section, "source_macs")) {
        let trimmed = lc(trim(replace(as_string(m || ""), /-/g, ":")));
        if (trimmed != "" && core_ip.valid_mac(trimmed)) {
            seen = true;
            break;
        }
    }
    if (seen)
        return true;
    for (let cond in connections.section_leaf_conditions(section)) {
        for (let m in list_option(cond, "source_macs")) {
            let trimmed = lc(trim(replace(as_string(m || ""), /-/g, ":")));
            if (trimmed != "" && core_ip.valid_mac(trimmed))
                return true;
        }
    }
    return false;
}

function section_plain_rule_sets(section) {
    let result = [];
    for (let ref in connections.rule_sets(section)) {
        if (core_rulesets.is_plain_list_reference(ref))
            push(result, ref);
    }
    for (let ref in connections.effective_domain_ip_lists(section)) {
        if (core_rulesets.is_plain_list_reference(ref) && index(result, ref) < 0)
            push(result, ref);
    }
    return result;
}

function section_has_subnet_update_sources(section) {
    let has_community = community_subnets_enabled(section) && rule_config.has_community_subnet_list(connections.community_lists_value(section));
    let sec_name = as_string(section[".name"]);
    return has_community ||
        length(connections.rule_sets_with_subnets(section)) > 0 ||
        length(section_plain_rule_sets(section)) > 0 ||
        length(connections.effective_domain_ip_lists(section)) > 0 ||
        helpers.file_is_usable("/tmp/tachyon-core/rulesets/" + sec_name + "-lists-ruleset.json", 10) ||
        helpers.file_is_usable("/etc/tachyon/rulesets/" + sec_name + "-lists-ruleset.json", 10) ||
        helpers.file_is_usable("/tmp/tachyon-core/rulesets/" + sec_name + "-remote-subnets-ruleset.json", 10) ||
        helpers.file_is_usable("/etc/tachyon/rulesets/" + sec_name + "-remote-subnets-ruleset.json", 10);
}

function section_has_nft_ip_matchers(section) {
    if (section_priority_action(section) == "bypass" && section_has_destination_matchers(section))
        return true;
    return section_rule_condition_csv(section, "ip_cidr", "subnets") != "" ||
        section_has_subnet_update_sources(section);
}

function section_has_nft_port_only_matchers(section) {
    return section_rule_ports_csv(section) != "" && !section_has_destination_matchers(section);
}

function section_priority_needs_plain_ip_rules(section) {
    if (section_has_nft_ip_matchers(section) && section_rule_ports_csv(section) == "")
        return true;

    if (community_subnets_enabled(section)) {
        for (let community in connections.community_lists(section)) {
            if (as_string(community) == "discord")
                return true;
        }
    }

    return false;
}

function section_priority_needs_ip_port_rules(section) {
    if (community_subnets_enabled(section)) {
        for (let community in connections.community_lists(section)) {
            if (as_string(community) == "discord")
                return true;
        }
    }
    return section_has_nft_ip_matchers(section) &&
        (section_rule_ports_csv(section) != "" || length(connections.rule_sets_with_subnets(section)) > 0);
}

function section_has_dscp_matchers(section) {
    return length(connections.dscp_list(section)) > 0;
}

function section_needs_priority_sets(section) {
    return section_priority_action(section) != "" &&
        (section_has_nft_ip_matchers(section) || section_has_nft_port_only_matchers(section) || section_has_dscp_matchers(section) || section_has_source_ip_matchers(section) || section_has_source_mac_matchers(section));
}

function nft_create_priority_chains(table) {
    return nft_create_chain(table, "priority_rules", "{ }") &&
        nft_create_chain(table, "priority_output_rules", "{ }") &&
        nft_add_rule(table, "priority_output_rules", [ "meta", "mark", "!=", "0", "return" ]);
}

function nft_create_priority_sets(table, sets) {
    return nft_create_ipv4_set(table, sets.subnets) &&
        nft_create_ipv6_set(table, sets.subnets6) &&
        nft_create_inet_service_set(table, sets.ports) &&
        nft_create_ipv4_port_set(table, sets.ip_ports) &&
        nft_create_ipv6_port_set(table, sets.ip6_ports) &&
        nft_create_ipv4_port_set(table, sets.udp_ip_ports) &&
        nft_create_ipv6_port_set(table, sets.udp_ip6_ports) &&
        nft_create_ipv4_set(table, sets.sources) &&
        nft_create_ipv6_set(table, sets.sources6);
}

function nft_priority_verdict_args(priority_action, mark, match_args) {
    let lite = lite_mode_enabled(null);
    if (priority_action == "bypass") {
        let verdict = lite ? [ "ct", "mark", "set", CT_LITE_DIRECT_MARK ] : [];
        // TUN: bypass is direct by definition, so it carries the core's own
        // mark and stays out of tun - the same path the core would pick, and
        // it keeps working (through the TUN kill-switch's 9499) when the
        // core is down.
        if (fail_closed_guard_tun_if() != null)
            push(verdict, "meta", "mark", "set", "0x00002022");
        push(verdict, "counter", "accept");
        return verdict;
    }
    if (priority_action == "block") {
        if (type(match_args) == "array") {
            for (let tok in match_args) {
                if (tok == "tcp")
                    return [ "counter", "reject", "with", "tcp", "reset" ];
                if (tok == "udp")
                    return [ "counter", "reject" ];
            }
        }
        return [ "counter", "drop" ];
    }
    if (lite)
        return [ "meta", "mark", "set", mark, "ct", "mark", "set", CT_LITE_PROXY_MARK, "counter", "accept" ];
    return [ "meta", "mark", "set", mark, "counter", "accept" ];
}

function append_array(target, additions) {
    for (let item in additions)
        push(target, item);
    return target;
}

function section_source_macs(section) {
    let macs = [];
    let seen = {};
    let add_mac = function(raw_mac) {
        let trimmed = lc(trim(replace(as_string(raw_mac || ""), /-/g, ":")));
        if (trimmed != "" && core_ip.valid_mac(trimmed) && !seen[trimmed]) {
            seen[trimmed] = true;
            push(macs, trimmed);
        }
    };
    for (let m in list_option(section, "source_macs"))
        add_mac(m);
    for (let cond in connections.section_leaf_conditions(section)) {
        for (let m in list_option(cond, "source_macs"))
            add_mac(m);
    }
    return macs;
}

function nft_source_match_args(section, family, sets) {
    if (!section_has_source_ip_matchers(section))
        return [];
    return family == 6
        ? [ "ip6", "saddr", "@" + as_string(sets.sources6) ]
        : [ "ip", "saddr", "@" + as_string(sets.sources) ];
}

// nft accepts: ip saddr != { addr1, addr2, ... }  as a single argument.
function nft_excluded_source_match_args(section, family) {
    let excluded = section_leaf_list_option(section, "excluded_ips");
    if (length(excluded) == 0)
        return [];
    let ip_key = family == 6 ? "ip6" : "ip";
    let addrs = [];
    for (let item in excluded) {
        let val = trim(as_string(item));
        if (val == "") continue;
        let is_mac = match(val, /^([0-9a-fA-F]{2}[:-]){5}[0-9a-fA-F]{2}$/) != null;
        if (is_mac) {
            for (let res_ip in core_ip.resolve_mac_to_ips(val))
                if (core_ip.ip_family(res_ip) == family)
                    push(addrs, res_ip);
        } else if (core_ip.ip_family(val) == family) {
            push(addrs, val);
        }
    }
    if (length(addrs) == 0)
        return [];
    return [ ip_key, "saddr", "!=", "{ " + join(", ", addrs) + " }" ];
}

function nft_priority_rule_args(section, family, local_set, match_args, mark) {
    let sets = section_priority_sets(section);
    let args = [];
    if (family == 4)
        append_array(args, nft_source_match_args(section, 4, sets));
    else
        append_array(args, nft_source_match_args(section, 6, sets));
    append_array(args, nft_excluded_source_match_args(section, family));
    append_array(args, [ family == 6 ? "ip6" : "ip", "daddr", "!=", "@" + as_string(local_set) ]);
    append_array(args, match_args);
    append_array(args, nft_priority_verdict_args(section_priority_action(section), mark, match_args));
    return args;
}


function nft_priority_mac_prerouting_args(section, family, interface_set, local_set, mac_expr, match_args, mark) {
    let args = [ "iifname", "@" + as_string(interface_set), "ether", "saddr", mac_expr ];
    append_array(args, nft_excluded_source_match_args(section, family));
    append_array(args, [ family == 6 ? "ip6" : "ip", "daddr", "!=", "@" + as_string(local_set) ]);
    append_array(args, match_args);
    append_array(args, nft_priority_verdict_args(section_priority_action(section), mark, match_args));
    return args;
}

function nft_priority_prerouting_args(section, family, interface_set, local_set, match_args, mark) {
    let args = [ "iifname", "@" + as_string(interface_set) ];
    append_array(args, nft_priority_rule_args(section, family, local_set, match_args, mark));
    return args;
}

function nft_add_priority_rule_pair(table, chain, section, interface_set, localv4_set, localv6_set, match4, match6, mark) {
    let has_ip_sources = section_has_source_ip_matchers(section);
    let macs = section_source_macs(section);
    let has_mac_sources = length(macs) > 0;

    if (chain == "priority_rules") {
        if (!has_mac_sources || has_ip_sources) {
            if (!nft_add_rule(table, chain, nft_priority_prerouting_args(section, 4, interface_set, localv4_set, match4, mark)) ||
                !nft_add_rule(table, chain, nft_priority_prerouting_args(section, 6, interface_set, localv6_set, match6, mark)))
                return false;
        }
        if (has_mac_sources) {
            let mac_expr = length(macs) == 1 ? macs[0] : "{ " + join(", ", macs) + " }";
            if (!nft_add_rule(table, chain, nft_priority_mac_prerouting_args(section, 4, interface_set, localv4_set, mac_expr, match4, mark)) ||
                !nft_add_rule(table, chain, nft_priority_mac_prerouting_args(section, 6, interface_set, localv6_set, mac_expr, match6, mark)))
                return false;
        }
        return true;
    }

    if (has_mac_sources && !has_ip_sources)
        return true;

    return nft_add_rule(table, chain, nft_priority_rule_args(section, 4, localv4_set, match4, mark)) &&
        nft_add_rule(table, chain, nft_priority_rule_args(section, 6, localv6_set, match6, mark));
}

// Fail-Closed section, tproxy mode: only TCP/UDP to its addresses is captured.
// Anything else (ping, traceroute, GRE, ESP) would be forwarded directly with
// the client's real address, so new flows of it are dropped. TUN carries it
// into the core, which answers echo itself.
function nft_add_fail_closed_other_l4_drop(table, section, interface_set, localv4_set, localv6_set, sets) {
    let tail = [ "meta", "l4proto", "!=", "{ tcp, udp }", "ct", "state", "new",
        "counter", "drop", "comment", "\"tachyon-fail-closed-other-l4\"" ];
    let macs = section_source_macs(section);
    let by_ip = length(macs) == 0 || section_has_source_ip_matchers(section);
    for (let family in [ 4, 6 ]) {
        let daddr = [ family == 6 ? "ip6" : "ip", "daddr", "!=", "@" + as_string(family == 6 ? localv6_set : localv4_set),
            family == 6 ? "ip6" : "ip", "daddr", "@" + as_string(family == 6 ? sets.subnets6 : sets.subnets) ];
        let heads = [];
        if (by_ip) {
            let h = [ "iifname", "@" + as_string(interface_set) ];
            append_array(h, nft_source_match_args(section, family, sets));
            push(heads, h);
        }
        if (length(macs) > 0)
            push(heads, [ "iifname", "@" + as_string(interface_set), "ether", "saddr", length(macs) == 1 ? macs[0] : "{ " + join(", ", macs) + " }" ]);
        for (let head in heads) {
            let rule = [];
            append_array(rule, head);
            append_array(rule, nft_excluded_source_match_args(section, family));
            append_array(rule, daddr);
            append_array(rule, tail);
            if (!nft_add_rule(table, "priority_rules", rule))
                return false;
        }
    }
    return true;
}

function nft_add_section_priority_rules(table, section, interface_set, localv4_set, localv6_set, mark) {
    if (!section_needs_priority_sets(section))
        return true;

    let sets = section_priority_sets(section);
    if (!nft_create_priority_sets(table, sets))
        return false;

    let needs_plain_ip_rules = section_priority_needs_plain_ip_rules(section);
    let needs_ip_port_rules = section_priority_needs_ip_port_rules(section);
    let has_port_only_matchers = section_has_nft_port_only_matchers(section);
    let p_action = section_priority_action(section);
    let match_ip4 = [ "ip", "daddr", "@" + as_string(sets.subnets) ];
    let match_ip6 = [ "ip6", "daddr", "@" + as_string(sets.subnets6) ];
    let match_ip4_tcp = [ "ip", "daddr", "@" + as_string(sets.subnets), "meta", "l4proto", "tcp" ];
    let match_ip4_udp = [ "ip", "daddr", "@" + as_string(sets.subnets), "meta", "l4proto", "udp" ];
    let match_ip6_tcp = [ "ip6", "daddr", "@" + as_string(sets.subnets6), "meta", "l4proto", "tcp" ];
    let match_ip6_udp = [ "ip6", "daddr", "@" + as_string(sets.subnets6), "meta", "l4proto", "udp" ];
    let match_ip_port4_tcp = [ "ip", "daddr", ".", "tcp", "dport", "@" + as_string(sets.ip_ports) ];
    let match_ip_port4_udp = [ "ip", "daddr", ".", "udp", "dport", "@" + as_string(sets.udp_ip_ports) ];
    let match_ip_port6_tcp = [ "ip6", "daddr", ".", "tcp", "dport", "@" + as_string(sets.ip6_ports) ];
    let match_ip_port6_udp = [ "ip6", "daddr", ".", "udp", "dport", "@" + as_string(sets.udp_ip6_ports) ];
    let match_port4_tcp = [ "tcp", "dport", "@" + as_string(sets.ports) ];
    let match_port4_udp = [ "udp", "dport", "@" + as_string(sets.ports) ];
    let match_port6_tcp = [ "tcp", "dport", "@" + as_string(sets.ports) ];
    let match_port6_udp = [ "udp", "dport", "@" + as_string(sets.ports) ];

    if (needs_plain_ip_rules) {
        if (p_action == "bypass") {
            if (!nft_add_priority_rule_pair(table, "priority_rules", section, interface_set, localv4_set, localv6_set, match_ip4, match_ip6, mark) ||
                !nft_add_priority_rule_pair(table, "priority_output_rules", section, interface_set, localv4_set, localv6_set, match_ip4, match_ip6, mark))
                return false;
        } else if (p_action == "block") {
            if (!nft_add_priority_rule_pair(table, "priority_rules", section, interface_set, localv4_set, localv6_set, match_ip4_tcp, match_ip6_tcp, mark) ||
                !nft_add_priority_rule_pair(table, "priority_rules", section, interface_set, localv4_set, localv6_set, match_ip4_udp, match_ip6_udp, mark) ||
                !nft_add_priority_rule_pair(table, "priority_rules", section, interface_set, localv4_set, localv6_set, match_ip4, match_ip6, mark) ||
                !nft_add_priority_rule_pair(table, "priority_output_rules", section, interface_set, localv4_set, localv6_set, match_ip4_tcp, match_ip6_tcp, mark) ||
                !nft_add_priority_rule_pair(table, "priority_output_rules", section, interface_set, localv4_set, localv6_set, match_ip4_udp, match_ip6_udp, mark) ||
                !nft_add_priority_rule_pair(table, "priority_output_rules", section, interface_set, localv4_set, localv6_set, match_ip4, match_ip6, mark))
                return false;
        } else {
            if (!nft_add_priority_rule_pair(table, "priority_rules", section, interface_set, localv4_set, localv6_set, match_ip4_tcp, match_ip6_tcp, mark) ||
                !nft_add_priority_rule_pair(table, "priority_rules", section, interface_set, localv4_set, localv6_set, match_ip4_udp, match_ip6_udp, mark) ||
                !nft_add_priority_rule_pair(table, "priority_output_rules", section, interface_set, localv4_set, localv6_set, match_ip4_tcp, match_ip6_tcp, mark) ||
                !nft_add_priority_rule_pair(table, "priority_output_rules", section, interface_set, localv4_set, localv6_set, match_ip4_udp, match_ip6_udp, mark))
                return false;
            if (p_action == "capture" && tproxy_intercept_enabled() &&
                lc(trim(option(section, "fail_policy", "keep"))) == "block" &&
                !nft_add_fail_closed_other_l4_drop(table, section, interface_set, localv4_set, localv6_set, sets))
                return false;
        }
    }

    let proto_filter = section_leaf_list_option(section, "protocol");
    let has_l4_filter = false;
    let allow_tcp = false;
    let allow_udp = false;
    for (let pf in proto_filter) {
        let lpf = lc(trim(as_string(pf)));
        if (lpf == "tcp") {
            has_l4_filter = true;
            allow_tcp = true;
        } else if (lpf == "udp") {
            has_l4_filter = true;
            allow_udp = true;
        }
    }
    if (!has_l4_filter) {
        allow_tcp = true;
        allow_udp = true;
    }

    if (needs_ip_port_rules) {
        if (allow_tcp &&
            (!nft_add_priority_rule_pair(table, "priority_rules", section, interface_set, localv4_set, localv6_set, match_ip_port4_tcp, match_ip_port6_tcp, mark) ||
                !nft_add_priority_rule_pair(table, "priority_output_rules", section, interface_set, localv4_set, localv6_set, match_ip_port4_tcp, match_ip_port6_tcp, mark)))
            return false;
        if (allow_udp &&
            (!nft_add_priority_rule_pair(table, "priority_rules", section, interface_set, localv4_set, localv6_set, match_ip_port4_udp, match_ip_port6_udp, mark) ||
                !nft_add_priority_rule_pair(table, "priority_output_rules", section, interface_set, localv4_set, localv6_set, match_ip_port4_udp, match_ip_port6_udp, mark)))
            return false;
    }

    if (has_port_only_matchers) {
        if (allow_tcp &&
            (!nft_add_priority_rule_pair(table, "priority_rules", section, interface_set, localv4_set, localv6_set, match_port4_tcp, match_port6_tcp, mark) ||
                !nft_add_priority_rule_pair(table, "priority_output_rules", section, interface_set, localv4_set, localv6_set, match_port4_tcp, match_port6_tcp, mark)))
            return false;
        if (allow_udp &&
            (!nft_add_priority_rule_pair(table, "priority_rules", section, interface_set, localv4_set, localv6_set, match_port4_udp, match_port6_udp, mark) ||
                !nft_add_priority_rule_pair(table, "priority_output_rules", section, interface_set, localv4_set, localv6_set, match_port4_udp, match_port6_udp, mark)))
            return false;
    }

    if (section_has_dscp_matchers(section)) {
        let dscp_vals = connections.dscp_list(section);
        let dscp_str = length(dscp_vals) == 1 ? as_string(dscp_vals[0]) : "{ " + join(", ", dscp_vals) + " }";
        let match_dscp4 = [ "ip", "dscp", dscp_str ];
        let match_dscp6 = [ "ip6", "dscp", dscp_str ];
        if (!nft_add_priority_rule_pair(table, "priority_rules", section, interface_set, localv4_set, localv6_set, match_dscp4, match_dscp6, mark) ||
            !nft_add_priority_rule_pair(table, "priority_output_rules", section, interface_set, localv4_set, localv6_set, match_dscp4, match_dscp6, mark))
            return false;
    }

    let has_source_only_matchers = (section_has_source_ip_matchers(section) || section_has_source_mac_matchers(section)) &&
        !section_has_destination_matchers(section) &&
        section_rule_ports_csv(section) == "" &&
        !needs_plain_ip_rules &&
        !needs_ip_port_rules &&
        !has_port_only_matchers &&
        !section_has_dscp_matchers(section) &&
        length(section_leaf_list_option(section, "protocol")) == 0 &&
        length(connections.geoip_country_list(section)) == 0;

    if (has_source_only_matchers) {
        if (p_action == "bypass") {
            if (!nft_add_priority_rule_pair(table, "priority_rules", section, interface_set, localv4_set, localv6_set, [], [], mark) ||
                !nft_add_priority_rule_pair(table, "priority_output_rules", section, interface_set, localv4_set, localv6_set, [], [], mark))
                return false;
        } else if (p_action == "block") {
            let match_tcp = [ "meta", "l4proto", "tcp" ];
            let match_udp = [ "meta", "l4proto", "udp" ];
            if (!nft_add_priority_rule_pair(table, "priority_rules", section, interface_set, localv4_set, localv6_set, match_tcp, match_tcp, mark) ||
                !nft_add_priority_rule_pair(table, "priority_rules", section, interface_set, localv4_set, localv6_set, match_udp, match_udp, mark) ||
                !nft_add_priority_rule_pair(table, "priority_rules", section, interface_set, localv4_set, localv6_set, [], [], mark) ||
                !nft_add_priority_rule_pair(table, "priority_output_rules", section, interface_set, localv4_set, localv6_set, match_tcp, match_tcp, mark) ||
                !nft_add_priority_rule_pair(table, "priority_output_rules", section, interface_set, localv4_set, localv6_set, match_udp, match_udp, mark) ||
                !nft_add_priority_rule_pair(table, "priority_output_rules", section, interface_set, localv4_set, localv6_set, [], [], mark))
                return false;
        } else {
            let match_tcp = [ "meta", "l4proto", "tcp" ];
            let match_udp = [ "meta", "l4proto", "udp" ];
            if (!nft_add_priority_rule_pair(table, "priority_rules", section, interface_set, localv4_set, localv6_set, match_tcp, match_tcp, mark) ||
                !nft_add_priority_rule_pair(table, "priority_rules", section, interface_set, localv4_set, localv6_set, match_udp, match_udp, mark) ||
                !nft_add_priority_rule_pair(table, "priority_output_rules", section, interface_set, localv4_set, localv6_set, match_tcp, match_tcp, mark) ||
                !nft_add_priority_rule_pair(table, "priority_output_rules", section, interface_set, localv4_set, localv6_set, match_udp, match_udp, mark))
                return false;
        }
    }

    return true;
}

function nft_add_section_priority_rules_from_sections(sections, table, interface_set, localv4_set, localv6_set, mark) {
    localv6_set = default_arg(localv6_set, "localv6");
    for (let section in sections) {
        section = object_or_empty(section);
        if (!bool_option(section, "enabled", true))
            continue;
        if (!nft_add_section_priority_rules(table, section, interface_set, localv4_set, localv6_set, mark))
            return false;
    }
    return true;
}

function normalize_schedule_day_name(day) {
    let d = lc(trim(as_string(day)));
    let map = {
        "mon": "Monday", "monday": "Monday", "1": "Monday",
        "tue": "Tuesday", "tuesday": "Tuesday", "2": "Tuesday",
        "wed": "Wednesday", "wednesday": "Wednesday", "3": "Wednesday",
        "thu": "Thursday", "thursday": "Thursday", "4": "Thursday",
        "fri": "Friday", "friday": "Friday", "5": "Friday",
        "sat": "Saturday", "saturday": "Saturday", "6": "Saturday",
        "sun": "Sunday", "sunday": "Sunday", "7": "Sunday", "0": "Sunday"
    };
    return map[d] || null;
}

function nft_schedule_days_match_args(schedule) {
    let raw_days = list_option(schedule, "days");
    if (length(raw_days) == 0)
        return [];
    
    let days_set = {};
    for (let day in raw_days) {
        let norm = normalize_schedule_day_name(day);
        if (norm) days_set[norm] = true;
    }
    let day_names = sort(keys(days_set));
    if (length(day_names) == 0 || length(day_names) == 7)
        return [];
    
    if (length(day_names) == 1)
        return [ "meta", "day", day_names[0] ];
    
    return [ "meta", "day", "{ " + join(", ", day_names) + " }" ];
}

function nft_schedule_time_intervals(start_time, end_time) {
    start_time = trim(as_string(start_time));
    end_time = trim(as_string(end_time));
    
    if (start_time == "" || end_time == "")
        return [];
    
    if (length(start_time) == 5) start_time += ":00";
    if (length(end_time) == 5) end_time += ":00";
    
    if (start_time > end_time) {
        // Crosses midnight, e.g. 22:00:00 to 08:00:00
        return [
            [ start_time, "23:59:59" ],
            [ "00:00:00", end_time ]
        ];
    }
    
    return [ [ start_time, end_time ] ];
}

function resolve_schedule_devices(schedule, profiles) {
    let raw_ips = list_option(schedule, "device_ip");
    if (length(raw_ips) == 0) {
        let single_ip = option(schedule, "device_ip", "");
        if (single_ip != "") raw_ips = [ single_ip ];
    }
    let result = [];
    for (let ip in raw_ips) {
        let clean = trim(as_string(ip));
        if (clean != "" && index(result, clean) < 0)
            push(result, clean);
    }
    let prof_names = list_option(schedule, "profile");
    if (length(prof_names) == 0) {
        let single_p = option(schedule, "profile", "");
        if (single_p != "") prof_names = [ single_p ];
    }
    if (profiles != null && length(prof_names) > 0) {
        for (let p_name in prof_names) {
            for (let profile in profiles) {
                profile = object_or_empty(profile);
                if (as_string(profile[".name"]) == p_name && bool_option(profile, "enabled", true)) {
                    let p_ips = list_option(profile, "device_ip");
                    if (length(p_ips) == 0) {
                        let single_p_ip = option(profile, "device_ip", "");
                        if (single_p_ip != "") p_ips = [ single_p_ip ];
                    }
                    for (let p_ip in p_ips) {
                        let clean_p = trim(as_string(p_ip));
                        if (clean_p != "" && index(result, clean_p) < 0)
                            push(result, clean_p);
                    }
                }
            }
        }
    }
    return result;
}

function resolve_schedule_quota_minutes(schedule, profiles) {
    let q = int(option(schedule, "daily_quota_minutes", 0));
    if (q > 0) return q;
    let prof_names = list_option(schedule, "profile");
    if (length(prof_names) == 0) {
        let single_p = option(schedule, "profile", "");
        if (single_p != "") prof_names = [ single_p ];
    }
    for (let p_name in prof_names) {
        for (let p in (profiles || [])) {
            if (as_string(object_or_empty(p)[".name"]) == p_name && bool_option(p, "enabled", true)) {
                let pq = int(option(p, "daily_quota_minutes", 0));
                if (pq > 0) return pq;
            }
        }
    }
    return 0;
}

function nft_add_profile_doh_block_rules(profiles, table) {
    if (!profiles || length(profiles) == 0)
        return true;

    for (let profile in profiles) {
        profile = object_or_empty(profile);
        if (!bool_option(profile, "enabled", true) || !bool_option(profile, "block_doh", false))
            continue;

        let raw_ips = list_option(profile, "device_ip");
        if (length(raw_ips) == 0) {
            let single_ip = option(profile, "device_ip", "");
            if (single_ip != "") raw_ips = [ single_ip ];
        }
        if (length(raw_ips) == 0)
            continue;

        let label = as_string(option(profile, "label", profile[".name"]));
        let comment = "tachyon-doh:" + label;

        for (let raw_ip in raw_ips) {
            let dev_str = trim(as_string(raw_ip));
            if (dev_str == "") continue;
            let is_mac = match(dev_str, /^([0-9a-fA-F]{2}[:-]){5}[0-9a-fA-F]{2}$/) != null;
            let family = is_mac ? 0 : core_ip.ip_family(dev_str);
            let saddr_key = family == 6 ? "ip6" : "ip";

            let tcp_rule = is_mac ?
                [ "ether", "saddr", lc(replace(dev_str, "-", ":")), "tcp", "dport", "853", "counter", "drop", "comment", "\"" + comment + "\"" ] :
                [ saddr_key, "saddr", dev_str, "tcp", "dport", "853", "counter", "drop", "comment", "\"" + comment + "\"" ];
            let udp_rule = is_mac ?
                [ "ether", "saddr", lc(replace(dev_str, "-", ":")), "udp", "dport", "853", "counter", "drop", "comment", "\"" + comment + "\"" ] :
                [ saddr_key, "saddr", dev_str, "udp", "dport", "853", "counter", "drop", "comment", "\"" + comment + "\"" ];

            if (!nft_add_rule(table, "parental_forward", tcp_rule) ||
                !nft_add_rule(table, "parental_forward", udp_rule) ||
                !nft_add_rule(table, "parental_control", tcp_rule) ||
                !nft_add_rule(table, "parental_control", udp_rule))
                log_debug("nft_add_profile_doh_block_rules: failed to add DoH block rule for " + dev_str);
        }
    }
    return true;
}

function nft_schedule_rule_base_match(dev_str, is_mac, family, days_args, time_args) {
    let base_match = is_mac ?
        [ "ether", "saddr", lc(replace(dev_str, "-", ":")) ] :
        [ (family == 6 ? "ip6" : "ip"), "saddr", dev_str ];
    append_array(base_match, days_args);
    if (time_args != null)
        append_array(base_match, time_args);
    return base_match;
}

function nft_add_schedule_rules_from_schedules(schedules, sections, table, profiles) {
    for (let schedule in schedules) {
        schedule = object_or_empty(schedule);
        if (!bool_option(schedule, "enabled", true))
            continue;
        
        let raw_ips = resolve_schedule_devices(schedule, profiles);
        if (length(raw_ips) == 0)
            continue;
        
        let start_time = option(schedule, "start_time", "");
        let end_time = option(schedule, "end_time", "");
        let intervals = nft_schedule_time_intervals(start_time, end_time);
        let days_args = nft_schedule_days_match_args(schedule);
        let target = option(schedule, "target", "all");
        let action = option(schedule, "action", "block");
        let verdict = action == "allow" ? "return" : "drop";
        let always_on = length(intervals) == 0;
        
        let target_sec_names = [];
        if (target == "sections" || (target != "all" && target != "domains" && target != "")) {
            let raw_secs = list_option(schedule, "sections");
            if (length(raw_secs) == 0) {
                let single_sec = option(schedule, "sections", "");
                if (single_sec != "") raw_secs = [ single_sec ];
                else if (target != "sections") raw_secs = [ target ];
            }
            target_sec_names = raw_secs;
        }

        for (let raw_ip in raw_ips) {
            let dev_str = trim(as_string(raw_ip));
            if (dev_str == "") continue;
            let is_mac = match(dev_str, /^([0-9a-fA-F]{2}[:-]){5}[0-9a-fA-F]{2}$/) != null;
            let family = is_mac ? 0 : core_ip.ip_family(dev_str);

            let rule_sets = always_on ? [null] : intervals;
            for (let interval in rule_sets) {
                let time_args = interval != null ?
                    [ "meta", "hour", sprintf("\"%s\"-\"%s\"", interval[0], interval[1]) ] : null;
                let base_match = nft_schedule_rule_base_match(dev_str, is_mac, family, days_args, time_args);
                
                let quota_minutes = resolve_schedule_quota_minutes(schedule, profiles);
                let has_sched_domains = length(list_option(schedule, "blocked_domains")) > 0 || option(schedule, "blocked_domains", "") != "";
                if ((target == "all" || (length(target_sec_names) == 0 && target != "sections" && target != "domains")) && !has_sched_domains && target != "domains") {
                    if (always_on && quota_minutes > 0)
                        continue;

                    let fwd_rule = [];
                    append_array(fwd_rule, base_match);
                    append_array(fwd_rule, [ "counter", verdict ]);
                    if (!nft_add_rule(table, "parental_forward", fwd_rule))
                        log_debug("nft_add_schedule_rules: failed to add parental_forward rule for " + dev_str);
                    
                    let ctrl_rule = [];
                    append_array(ctrl_rule, base_match);
                    append_array(ctrl_rule, [ "counter", verdict ]);
                    if (!nft_add_rule(table, "parental_control", ctrl_rule))
                        log_debug("nft_add_schedule_rules: failed to add parental_control rule for " + dev_str);
                } else if (length(target_sec_names) > 0) {
                    for (let sec_name in target_sec_names) {
                        let target_section = section_by_name(sections, sec_name);
                        if (!target_section) continue;
                        
                        let sets = section_priority_sets(target_section);
                        if (!sets) continue;

                        if (sets.subnets) {
                            let sub_rule = [];
                            append_array(sub_rule, base_match);
                            append_array(sub_rule, [ "ip", "daddr", "@" + as_string(sets.subnets), "counter", verdict ]);
                            nft_add_rule(table, "parental_control", sub_rule);
                            nft_add_rule(table, "parental_forward", sub_rule);
                        }
                        if (sets.subnets6 && (family == 6 || is_mac)) {
                            let sub6_rule = [];
                            append_array(sub6_rule, base_match);
                            append_array(sub6_rule, [ "ip6", "daddr", "@" + as_string(sets.subnets6), "counter", verdict ]);
                            nft_add_rule(table, "parental_control", sub6_rule);
                            nft_add_rule(table, "parental_forward", sub6_rule);
                        }
                        if (sets.ip_ports) {
                            let ipport_tcp = [];
                            append_array(ipport_tcp, base_match);
                            append_array(ipport_tcp, [ "ip", "daddr", ".", "tcp", "dport", "@" + as_string(sets.ip_ports), "counter", verdict ]);
                            nft_add_rule(table, "parental_control", ipport_tcp);
                            nft_add_rule(table, "parental_forward", ipport_tcp);

                            let ipport_udp = [];
                            append_array(ipport_udp, base_match);
                            append_array(ipport_udp, [ "ip", "daddr", ".", "udp", "dport", "@" + as_string(sets.ip_ports), "counter", verdict ]);
                            nft_add_rule(table, "parental_control", ipport_udp);
                            nft_add_rule(table, "parental_forward", ipport_udp);
                        }
                        if (sets.ports) {
                            let port_tcp = [];
                            append_array(port_tcp, base_match);
                            append_array(port_tcp, [ "tcp", "dport", "@" + as_string(sets.ports), "counter", verdict ]);
                            nft_add_rule(table, "parental_control", port_tcp);
                            nft_add_rule(table, "parental_forward", port_tcp);

                            let port_udp = [];
                            append_array(port_udp, base_match);
                            append_array(port_udp, [ "udp", "dport", "@" + as_string(sets.ports), "counter", verdict ]);
                            nft_add_rule(table, "parental_control", port_udp);
                            nft_add_rule(table, "parental_forward", port_udp);
                        }
                    }
                }
            }
        }
    }
    return true;
}

function nft_add_schedule_rules_from_uci(table, sections) {
    return nft_add_schedule_rules_from_schedules(uci_sections("schedule"), sections, table, uci_sections("profile"));
}

// ─── Content blocking DNS redirect ───────────────────────────────────────────
// Schedules with blocked_domains redirect the device's DNS queries (udp/tcp
// 53) to the dedicated tachyon-core dns-block-in inbound (127.0.0.43:1053) when
// the schedule's time window is active. Inside the window the block inbound
// rejects the blocked domains; outside it the query flows to the normal
// dns-in inbound as usual. MAC-address devices match via ether saddr, which
// also covers devices whose IP is DHCP-assigned.

function nft_add_dns_block_rules_from_schedules(schedules, table, profiles) {
    let added = false;
    for (let schedule in schedules) {
        schedule = object_or_empty(schedule);
        if (!bool_option(schedule, "enabled", true))
            continue;
        if (option(schedule, "dns_level", "1") == "0")
            continue;
        if (length(list_option(schedule, "blocked_domains")) == 0) {
            let single_domain = option(schedule, "blocked_domains", "");
            if (single_domain == "") continue;
        }

        let raw_ips = resolve_schedule_devices(schedule, profiles);
        if (length(raw_ips) == 0)
            continue;

        let label = as_string(option(schedule, "label", schedule[".name"]));
        let comment = "tachyon-block:" + label;

        let start_time = option(schedule, "start_time", "");
        let end_time = option(schedule, "end_time", "");
        let intervals = nft_schedule_time_intervals(start_time, end_time);
        let days_args = nft_schedule_days_match_args(schedule);
        let always_on = length(intervals) == 0;

        for (let raw_ip in raw_ips) {
            let dev_str = trim(as_string(raw_ip));
            if (dev_str == "") continue;
            let is_mac = match(dev_str, /^([0-9a-fA-F]{2}[:-]){5}[0-9a-fA-F]{2}$/) != null;
            let family = is_mac ? 0 : core_ip.ip_family(dev_str);
            if (!is_mac && family != 4 && family != 6)
                continue;

            let rule_sets = always_on ? [null] : intervals;
            for (let interval in rule_sets) {
                let match_args = [];
                if (is_mac) {
                    append_array(match_args, [ "ether", "saddr", lc(replace(dev_str, "-", ":")) ]);
                } else if (family == 6) {
                    append_array(match_args, [ "ip6", "saddr", dev_str ]);
                } else {
                    append_array(match_args, [ "ip", "saddr", dev_str ]);
                }
                if (!always_on && interval != null) {
                    append_array(match_args, [ "meta", "hour", sprintf("\"%s\"-\"%s\"", interval[0], interval[1]) ]);
                }
                append_array(match_args, days_args);
                append_array(match_args, [ "udp", "dport", "53", "counter", "redirect", "to", DNS_BLOCK_TARGET, "comment", "\"" + comment + "\"" ]);
                if (!nft_add_rule(table, "dns_block", match_args))
                    return false;
                added = true;

                let tcp_args = [];
                if (is_mac) {
                    append_array(tcp_args, [ "ether", "saddr", lc(replace(dev_str, "-", ":")) ]);
                } else if (family == 6) {
                    append_array(tcp_args, [ "ip6", "saddr", dev_str ]);
                } else {
                    append_array(tcp_args, [ "ip", "saddr", dev_str ]);
                }
                if (!always_on && interval != null) {
                    append_array(tcp_args, [ "meta", "hour", sprintf("\"%s\"-\"%s\"", interval[0], interval[1]) ]);
                }
                append_array(tcp_args, days_args);
                append_array(tcp_args, [ "tcp", "dport", "53", "counter", "redirect", "to", DNS_BLOCK_TARGET, "comment", "\"" + comment + "\"" ]);
                if (!nft_add_rule(table, "dns_block", tcp_args))
                    return false;
                added = true;
            }
        }
    }

    // Profiles with blocked_domains or safe_search also redirect DNS to tachyon-core block inbound
    if (profiles != null && length(profiles) > 0) {
        for (let profile in profiles) {
            profile = object_or_empty(profile);
            if (!bool_option(profile, "enabled", true))
                continue;
            let has_domains = length(list_option(profile, "blocked_domains")) > 0 || option(profile, "blocked_domains", "") != "";
            let has_safesearch = bool_option(profile, "safe_search", false);
            if (!has_domains && !has_safesearch)
                continue;

            let p_ips = list_option(profile, "device_ip");
            if (length(p_ips) == 0) {
                let single_p_ip = option(profile, "device_ip", "");
                if (single_p_ip != "") p_ips = [ single_p_ip ];
            }
            if (length(p_ips) == 0)
                continue;

            let label = as_string(option(profile, "label", profile[".name"]));
            let comment = "tachyon-profile:" + label;

            for (let raw_ip in p_ips) {
                let dev_str = trim(as_string(raw_ip));
                if (dev_str == "") continue;
                let is_mac = match(dev_str, /^([0-9a-fA-F]{2}[:-]){5}[0-9a-fA-F]{2}$/) != null;
                let family = is_mac ? 0 : core_ip.ip_family(dev_str);
                if (!is_mac && family != 4 && family != 6)
                    continue;

                let match_args = [];
                if (is_mac)
                    append_array(match_args, [ "ether", "saddr", lc(replace(dev_str, "-", ":")) ]);
                else if (family == 6)
                    append_array(match_args, [ "ip6", "saddr", dev_str ]);
                else
                    append_array(match_args, [ "ip", "saddr", dev_str ]);
                append_array(match_args, [ "udp", "dport", "53", "counter", "redirect", "to", DNS_BLOCK_TARGET, "comment", "\"" + comment + "\"" ]);
                if (!nft_add_rule(table, "dns_block", match_args))
                    return false;
                added = true;

                let tcp_args = [];
                if (is_mac)
                    append_array(tcp_args, [ "ether", "saddr", lc(replace(dev_str, "-", ":")) ]);
                else if (family == 6)
                    append_array(tcp_args, [ "ip6", "saddr", dev_str ]);
                else
                    append_array(tcp_args, [ "ip", "saddr", dev_str ]);
                append_array(tcp_args, [ "tcp", "dport", "53", "counter", "redirect", "to", DNS_BLOCK_TARGET, "comment", "\"" + comment + "\"" ]);
                if (!nft_add_rule(table, "dns_block", tcp_args))
                    return false;
                added = true;
            }
        }
    }

    return true;
}

function nft_add_dns_block_rules_from_uci(table) {
    return nft_add_dns_block_rules_from_schedules(uci_sections("schedule"), table, uci_sections("profile"));
}

// ─── Guest Mode (LAN Isolation & Protection) ─────────────────────────────────
// Guest devices can only access WAN (Internet). Access to local private subnets
// (RFC1918 & IPv6 local ranges) and router administration ports is blocked.
// Mode 'selected': explicitly listed guest_devices are restricted.
// Mode 'inverted': all LAN devices are guests EXCEPT trusted_devices.

function nft_add_guest_mode_rules(guest_sections, table, interface_set, localv4_set, localv6_set, fakeip_mark) {
    if (length(guest_sections) == 0)
        return true;
    let s = object_or_empty(guest_sections[0]);
    if (!bool_option(s, "enabled", false))
        return true;

    let mode = option(s, "mode", "selected");
    let isolate_lan = bool_option(s, "isolate_lan", true);
    let block_router_admin = bool_option(s, "block_router_admin", true);
    let allow_proxy = bool_option(s, "allow_proxy", true);
    let tproxy_mark = default_arg(fakeip_mark, DEFAULT_FAKEIP_MARK);

    // Create guest_input chain for router admin protection (hook input priority -140)
    if (!nft_create_chain(table, "guest_input", "{ type filter hook input priority -140; policy accept; }"))
        return false;

    // Essential network services: guests must be able to get DHCP and resolve DNS
    nft_add_rule(table, "guest_input", [ "udp", "dport", "{ 67, 68 }", "accept" ]);
    nft_add_rule(table, "guest_input", [ "udp", "dport", "53", "accept" ]);
    nft_add_rule(table, "guest_input", [ "tcp", "dport", "53", "accept" ]);
    nft_add_rule(table, "guest_input", [ "icmp", "type", "echo-request", "accept" ]);
    nft_add_rule(table, "guest_input", [ "icmpv6", "type", "{ echo-request, nd-router-solicit, nd-router-advert, nd-neighbor-solicit, nd-neighbor-advert }", "accept" ]);

    // TPROXY redirects marked guest packets into the local input hook. Returning
    // here does not weaken block_router_admin: direct traffic to router services
    // (LuCI/SSH/API) exits mangle prerouting via `fib daddr type local return`
    // before marking and never receives tproxy_mark, while LAN isolation,
    // schedules and quotas run in mangle (`guest_forward` / `parental_control`)
    // prior to marking.
    if (allow_proxy && tproxy_mark != "") {
        if (!nft_add_rule(table, "guest_input", [ "meta", "mark", "&", as_string(tproxy_mark), "==", as_string(tproxy_mark), "return" ]))
            return false;
    }

    let guest_macs = [];
    let guest_ips = [];
    let guest_ip6s = [];

    if (mode == "inverted") {
        // Mode 2: Inverted (All LAN devices are guests EXCEPT trusted devices)
        let trusted_devs = list_option(s, "trusted_devices");
        let trusted_macs = [];
        let trusted_ips = [];
        let trusted_ip6s = [];
        for (let dev in trusted_devs) {
            dev = trim(as_string(dev));
            if (dev == "") continue;
            if (match(dev, /^([0-9a-fA-F]{2}[:-]){5}[0-9a-fA-F]{2}$/)) {
                push(trusted_macs, lc(replace(dev, "-", ":")));
            } else if (core_ip.ip_family(dev) == 6) {
                push(trusted_ip6s, dev);
            } else {
                push(trusted_ips, dev);
            }
        }

        if (length(trusted_macs) > 0) {
            nft_create_ether_set(table, "tachyon_trusted_mac");
            nft_add_set_elements(table, "tachyon_trusted_mac", join(",", trusted_macs));
            nft_add_rule(table, "guest_input", [ "ether", "saddr", "@tachyon_trusted_mac", "return" ]);
            nft_add_rule(table, "guest_forward", [ "ether", "saddr", "@tachyon_trusted_mac", "return" ]);
        }
        if (length(trusted_ips) > 0) {
            nft_create_ipv4_set(table, "tachyon_trusted_ip");
            nft_add_set_elements(table, "tachyon_trusted_ip", join(",", trusted_ips));
            nft_add_rule(table, "guest_input", [ "ip", "saddr", "@tachyon_trusted_ip", "return" ]);
            nft_add_rule(table, "guest_forward", [ "ip", "saddr", "@tachyon_trusted_ip", "return" ]);
        }
        if (length(trusted_ip6s) > 0) {
            nft_create_ipv6_set(table, "tachyon_trusted_ip6");
            nft_add_set_elements(table, "tachyon_trusted_ip6", join(",", trusted_ip6s));
            nft_add_rule(table, "guest_input", [ "ip6", "saddr", "@tachyon_trusted_ip6", "return" ]);
            nft_add_rule(table, "guest_forward", [ "ip6", "saddr", "@tachyon_trusted_ip6", "return" ]);
        }

        // All non-trusted LAN devices:
        // 1. Block access to router management ports
        if (block_router_admin) {
            nft_add_rule(table, "guest_input", [ "iifname", "@" + as_string(interface_set), "counter", "drop", "comment", "\"tachyon-guest-admin-drop\"" ]);
        }
        // 2. Block access to private LAN subnets
        if (isolate_lan) {
            nft_add_rule(table, "guest_forward", [ "iifname", "@" + as_string(interface_set), "ip", "daddr", "@" + as_string(localv4_set), "counter", "drop", "comment", "\"tachyon-guest-lan-drop\"" ]);
            let lan6_drop = [ "iifname", "@" + as_string(interface_set), "ip6", "daddr", "@" + as_string(localv6_set) ];
            if (allow_proxy && tproxy_mark != "")
                append_array(lan6_drop, [ "meta", "mark", "&", as_string(tproxy_mark), "==", "0" ]);
            append_array(lan6_drop, [ "counter", "drop", "comment", "\"tachyon-guest-lan-drop\"" ]);
            nft_add_rule(table, "guest_forward", lan6_drop);
        }
        // 3. Traffic accounting
        nft_add_rule(table, "guest_forward", [ "iifname", "@" + as_string(interface_set), "counter", "comment", "\"tachyon-guest-traffic\"" ]);
    } else {
        // Mode 1: Selected (Explicitly listed guest devices)
        let guest_devs = list_option(s, "guest_devices");
        for (let dev in guest_devs) {
            dev = trim(as_string(dev));
            if (dev == "") continue;
            if (match(dev, /^([0-9a-fA-F]{2}[:-]){5}[0-9a-fA-F]{2}$/)) {
                push(guest_macs, lc(replace(dev, "-", ":")));
            } else if (core_ip.ip_family(dev) == 6) {
                push(guest_ip6s, dev);
            } else {
                push(guest_ips, dev);
            }
        }

        if (length(guest_macs) > 0) {
            nft_create_ether_set(table, "tachyon_guest_mac");
            nft_add_set_elements(table, "tachyon_guest_mac", join(",", guest_macs));
        }
        if (length(guest_ips) > 0) {
            nft_create_ipv4_set(table, "tachyon_guest_ip");
            nft_add_set_elements(table, "tachyon_guest_ip", join(",", guest_ips));
        }
        if (length(guest_ip6s) > 0) {
            nft_create_ipv6_set(table, "tachyon_guest_ip6");
            nft_add_set_elements(table, "tachyon_guest_ip6", join(",", guest_ip6s));
        }

        // 1. Block access to router management ports
        if (block_router_admin) {
            if (length(guest_macs) > 0)
                nft_add_rule(table, "guest_input", [ "ether", "saddr", "@tachyon_guest_mac", "counter", "drop", "comment", "\"tachyon-guest-admin-drop\"" ]);
            if (length(guest_ips) > 0)
                nft_add_rule(table, "guest_input", [ "ip", "saddr", "@tachyon_guest_ip", "counter", "drop", "comment", "\"tachyon-guest-admin-drop\"" ]);
            if (length(guest_ip6s) > 0)
                nft_add_rule(table, "guest_input", [ "ip6", "saddr", "@tachyon_guest_ip6", "counter", "drop", "comment", "\"tachyon-guest-admin-drop\"" ]);
        }

        // 2. Block access to local LAN subnets
        if (isolate_lan) {
            let v6_guard = (allow_proxy && tproxy_mark != "") ? [ "meta", "mark", "&", as_string(tproxy_mark), "==", "0" ] : [];
            if (length(guest_macs) > 0) {
                nft_add_rule(table, "guest_forward", [ "ether", "saddr", "@tachyon_guest_mac", "ip", "daddr", "@" + as_string(localv4_set), "counter", "drop", "comment", "\"tachyon-guest-lan-drop\"" ]);
                let r6_mac = [ "ether", "saddr", "@tachyon_guest_mac", "ip6", "daddr", "@" + as_string(localv6_set) ];
                append_array(r6_mac, v6_guard);
                append_array(r6_mac, [ "counter", "drop", "comment", "\"tachyon-guest-lan-drop\"" ]);
                nft_add_rule(table, "guest_forward", r6_mac);
            }
            if (length(guest_ips) > 0) {
                nft_add_rule(table, "guest_forward", [ "ip", "saddr", "@tachyon_guest_ip", "ip", "daddr", "@" + as_string(localv4_set), "counter", "drop", "comment", "\"tachyon-guest-lan-drop\"" ]);
                let r6_ip = [ "ip", "saddr", "@tachyon_guest_ip", "ip6", "daddr", "@" + as_string(localv6_set) ];
                append_array(r6_ip, v6_guard);
                append_array(r6_ip, [ "counter", "drop", "comment", "\"tachyon-guest-lan-drop\"" ]);
                nft_add_rule(table, "guest_forward", r6_ip);
            }
            if (length(guest_ip6s) > 0) {
                let r6_ip6 = [ "ip6", "saddr", "@tachyon_guest_ip6", "ip6", "daddr", "@" + as_string(localv6_set) ];
                append_array(r6_ip6, v6_guard);
                append_array(r6_ip6, [ "counter", "drop", "comment", "\"tachyon-guest-lan-drop\"" ]);
                nft_add_rule(table, "guest_forward", r6_ip6);
            }
        }

        // 3. Per-device accounting counter rules for quota tracking
        for (let m in guest_macs) {
            nft_add_rule(table, "guest_forward", [ "ether", "saddr", m, "counter", "comment", "\"tachyon-guest-byte:" + m + "\"" ]);
        }
        for (let ip in guest_ips) {
            nft_add_rule(table, "guest_forward", [ "ip", "saddr", ip, "counter", "comment", "\"tachyon-guest-byte:" + ip + "\"" ]);
        }
    }

    // Schedule restriction (time window / days)
    let start_time = option(s, "start_time", "");
    let end_time = option(s, "end_time", "");
    if (start_time != "" && end_time != "" && (start_time != "00:00" || end_time != "23:59")) {
        let intervals = nft_schedule_time_intervals(start_time, end_time);
        let days_args = nft_schedule_days_match_args(s);
        for (let interval in intervals) {
            let win_rule = [ "meta", "hour", sprintf("\"%s\"-\"%s\"", interval[0], interval[1]) ];
            append_array(win_rule, days_args);
            append_array(win_rule, [ "return" ]);
            nft_add_rule(table, "guest_forward", win_rule);
        }
        if (mode == "inverted") {
            nft_add_rule(table, "guest_forward", [ "iifname", "@" + as_string(interface_set), "counter", "drop", "comment", "\"guest-time-window-closed\"" ]);
        } else {
            if (length(guest_macs) > 0)
                nft_add_rule(table, "guest_forward", [ "ether", "saddr", "@tachyon_guest_mac", "counter", "drop", "comment", "\"guest-time-window-closed\"" ]);
            if (length(guest_ips) > 0)
                nft_add_rule(table, "guest_forward", [ "ip", "saddr", "@tachyon_guest_ip", "counter", "drop", "comment", "\"guest-time-window-closed\"" ]);
            if (length(guest_ip6s) > 0)
                nft_add_rule(table, "guest_forward", [ "ip6", "saddr", "@tachyon_guest_ip6", "counter", "drop", "comment", "\"guest-time-window-closed\"" ]);
        }
    }

    return true;
}

function nft_add_guest_mode_rules_from_uci(table, interface_set, localv4_set, localv6_set, fakeip_mark) {
    return nft_add_guest_mode_rules(uci_sections("guest_mode"), table, interface_set, localv4_set, localv6_set, default_arg(fakeip_mark, DEFAULT_FAKEIP_MARK));
}

function nft_add_doh_block_marking_rules(table, interface_set, fakeip_mark, ipv6_active) {
    if (ipv6_active == null)
        ipv6_active = true;
    let result = true;
    for (let cidr in runtime_constants.DOH_BLOCK_IPV4_CIDRS)
        result = nft_add_rule(table, "mangle", [ "iifname", "@" + as_string(interface_set), "ip", "daddr", cidr, "meta", "mark", "set", fakeip_mark, "counter" ]) && result;
    if (ipv6_active) {
        for (let cidr in runtime_constants.DOH_BLOCK_IPV6_CIDRS)
            result = nft_add_rule(table, "mangle", [ "iifname", "@" + as_string(interface_set), "ip6", "daddr", cidr, "meta", "mark", "set", fakeip_mark, "counter" ]) && result;
    }
    return result;
}

function sqm_service_enabled() {
    let queues = uci_core.section_objects("sqm", "queue");
    for (let q in queues) {
        if (q && (q.enabled == "1" || q.enabled == true))
            return true;
    }
    return false;
}

function nft_add_quic_block_rule(table, interface_set, fakeip_mark, mode) {
    // disable_quic forces clients to fall back from HTTP/3 (QUIC) to TCP.
    // "tunneled" rejects QUIC packets marked for proxy/tproxy, allowing direct
    // traffic to keep using QUIC. "all" rejects every incoming UDP/443 at the door.
    //
    // reject, not drop: a client whose QUIC is dropped waits for its own
    // timeout before falling back to TCP, while an ICMP port-unreachable makes
    // the fallback immediate.
    //
    // Clear the tproxy fwmark bit before rejecting: otherwise Linux's
    // icmp_route_lookup() inherits skb_in->mark, hits the `local 0.0.0.0/0`
    // route in table 105, and floods dmesg with
    // `icmp: detected local route for <client> during ICMP sending, src 198.18.x.x`.
    let mark_num = int(fakeip_mark, 0);
    let clear_mask = mark_num > 0 ? sprintf("0x%08x", (~mark_num) & 0xffffffff) : "0xfbffffff";
    let rule = [ "iifname", "@" + as_string(interface_set), "meta", "l4proto", "udp", "th", "dport", "443" ];
    if (mode == "tunneled")
        append_array(rule, [ "meta", "mark", "&", as_string(fakeip_mark), "==", as_string(fakeip_mark) ]);
    append_array(rule, [ "meta", "mark", "set", "meta", "mark", "&", clear_mask, "counter", "reject", "with", "icmpx", "type", "port-unreachable" ]);
    return nft_add_rule(table, "mangle", rule);
}

// Fail-Closed: a packet marked for the proxy must never leave via WAN.
// tproxy: it is delivered locally by the fwmark policy route and never
// forwarded, so one that reaches the forward hook (policy route or listener
// missing) is dropped. tun: the core's auto_route forwards it into the tun
// device; when the core dies its routes vanish and the packet would go out
// via WAN, so anything marked and not headed into tun is dropped.
function nft_add_fail_closed_forward_guard(table, interface_set, fakeip_mark, tun_if) {
    let mark = as_string(fakeip_mark);
    let rule = [ "iifname", "@" + as_string(interface_set), "meta", "mark", "&", mark, "==", mark ];
    if (tun_if != null)
        append_array(rule, [ "oifname", "!=", "\"" + as_string(tun_if) + "\"" ]);
    append_array(rule, [ "counter", "drop", "comment", "\"tachyon-fail-closed-forward\"" ]);
    return nft_create_chain(table, "fail_closed_forward", "{ type filter hook forward priority -200; policy accept; }") &&
        nft_add_rule(table, "fail_closed_forward", rule);
}

// Fail-Closed full tunnel: only TCP and UDP are captured. tproxy cannot carry
// anything else (ICMP, GRE, ESP), so it would be forwarded directly with the
// client's real address: drop it. tun carries it, so it is marked for the
// forward guard instead.
function nft_add_fail_closed_full_tunnel_rules(table, interface_set, localv4_set, localv6_set, fakeip_mark, v6_active) {
    let verdict = tproxy_intercept_enabled() ? [ "counter", "drop" ] : [ "meta", "mark", "set", as_string(fakeip_mark), "counter" ];
    let families = [ [ "ip", localv4_set ] ];
    if (v6_active)
        push(families, [ "ip6", localv6_set ]);
    for (let f in families) {
        let rule = [ "iifname", "@" + as_string(interface_set), f[0], "daddr", "!=", "@" + as_string(f[1]),
            "meta", "mark", "0", "meta", "l4proto", "!=", "{ tcp, udp }", "ct", "state", "new" ];
        append_array(rule, verdict);
        append_array(rule, [ "comment", "\"tachyon-fail-closed-full-tunnel\"" ]);
        if (!nft_add_rule(table, "mangle", rule))
            return false;
    }
    return true;
}

// dns_intercept_all: DNS-over-TLS (853) cannot be redirected to the router
// resolver, so it is refused and clients fall back to plain DNS, which is.
function nft_add_dot_block_rule(table, interface_set, fakeip_mark) {
    let mark_num = int(fakeip_mark, 0);
    let clear_mask = mark_num > 0 ? sprintf("0x%08x", (~mark_num) & 0xffffffff) : "0xfbffffff";
    return nft_add_rule(table, "mangle", [ "iifname", "@" + as_string(interface_set), "meta", "l4proto", "{ tcp, udp }", "th", "dport", "853",
        "meta", "mark", "set", "meta", "mark", "&", clear_mask, "counter", "reject", "with", "icmpx", "type", "port-unreachable",
        "comment", "\"tachyon-dns-intercept\"" ]);
}

const DNAT_FORWARDS_SIG_FILE = "/var/run/tachyon/dnat-forwards.sig";

function collect_firewall_dnat_forwards() {
    let tcp_v4 = [];
    let udp_v4 = [];
    let tcp_v6 = [];
    let udp_v6 = [];
    let seen_tcp_v4 = {};
    let seen_udp_v4 = {};
    let seen_tcp_v6 = {};
    let seen_udp_v6 = {};

    function add_dnat_entry(family, has_tcp, has_udp, dest_ip, port_val) {
        let p_norm = normalize_port_condition_value(replace(as_string(port_val), ":", "-"));
        if (p_norm == null)
            return;
        let item = sprintf("%s . %s", dest_ip, as_string(p_norm));
        if (family == 4) {
            if (has_tcp && !seen_tcp_v4[item]) {
                seen_tcp_v4[item] = true;
                push(tcp_v4, item);
            }
            if (has_udp && !seen_udp_v4[item]) {
                seen_udp_v4[item] = true;
                push(udp_v4, item);
            }
        } else if (family == 6) {
            if (has_tcp && !seen_tcp_v6[item]) {
                seen_tcp_v6[item] = true;
                push(tcp_v6, item);
            }
            if (has_udp && !seen_udp_v6[item]) {
                seen_udp_v6[item] = true;
                push(udp_v6, item);
            }
        }
    }

    let redirects = uci_core.section_objects("firewall", "redirect");
    if (type(redirects) == "array") {
        for (let r in redirects) {
            let enabled = as_string(r["enabled"] ?? "1");
            if (enabled == "0" || enabled == "false")
                continue;
            let target = uc(as_string(r["target"] || "DNAT"));
            if (target != "DNAT")
                continue;
            let dest_ip = trim(as_string(r["dest_ip"] || ""));
            if (dest_ip == "")
                continue;
            let family = core_ip.ip_family(dest_ip);
            if (family != 4 && family != 6)
                continue;

            let port_str = trim(as_string(r["dest_port"] || r["src_dport"] || ""));
            if (port_str == "")
                continue;

            let proto_val = lc(as_string(r["proto"] || "tcp"));
            let has_tcp = index(proto_val, "tcp") >= 0 || proto_val == "all";
            let has_udp = index(proto_val, "udp") >= 0 || proto_val == "all";

            for (let p in split(replace(port_str, /[, \t\r\n]+/g, " "), " ")) {
                if (p != "")
                    add_dnat_entry(family, has_tcp, has_udp, dest_ip, p);
            }
        }
    }

    let lease_paths = [];
    let env_lease = trim(as_string(getenv("TACHYON_UPNP_LEASES_FILE") || ""));
    if (env_lease != "")
        push(lease_paths, env_lease);
    let uci_lease = trim(as_string(uci_core.get("upnpd.config.upnp_lease_file") || ""));
    if (uci_lease != "" && uci_lease != env_lease)
        push(lease_paths, uci_lease);
    for (let def_path in [ "/var/run/miniupnpd.leases", "/tmp/upnp.leases" ]) {
        if (def_path != env_lease && def_path != uci_lease)
            push(lease_paths, def_path);
    }

    for (let lpath in lease_paths) {
        if (fs.stat(lpath) == null)
            continue;
        let content = as_string(fs.readfile(lpath) || "");
        for (let line in split(content, /\r?\n/)) {
            line = trim(line);
            if (line == "")
                continue;
            let fields = split(line, ":");
            if (length(fields) < 4)
                continue;
            let proto_lc = lc(trim(as_string(fields[0])));
            let int_ip = trim(as_string(fields[2]));
            let int_port = trim(as_string(fields[3]));
            let fam = core_ip.ip_family(int_ip);
            if (fam != 4 && fam != 6)
                continue;
            add_dnat_entry(fam, proto_lc == "tcp", proto_lc == "udp", int_ip, int_port);
        }
    }

    if (fs.stat("/var/run/miniupnpd.pid") != null || getenv("TACHYON_UPNP_SCAN_FW4") == "1") {
        let fw4_upnp = as_string(command_output_from_args([ "nft", "list", "chain", "inet", "fw4", "upnp_prerouting" ]) || "");
        for (let line in split(fw4_upnp, /\r?\n/)) {
            if (index(line, "dnat") < 0)
                continue;
            let m = match(line, /(^|[[:space:]])(tcp|udp)[[:space:]].*[[:space:]]dnat[[:space:]]+(ip[[:space:]]+|ip6[[:space:]]+)?to[[:space:]]+([0-9a-fA-F.:]+):([0-9]+(-[0-9]+)?)/);
            if (m != null) {
                let proto_m = lc(as_string(m[2]));
                let ip_m = as_string(m[4]);
                let port_m = as_string(m[5]);
                let fam_m = core_ip.ip_family(ip_m);
                if (fam_m == 4 || fam_m == 6)
                    add_dnat_entry(fam_m, proto_m == "tcp", proto_m == "udp", ip_m, port_m);
            }
        }
    }

    return { tcp_v4: tcp_v4, udp_v4: udp_v4, tcp_v6: tcp_v6, udp_v6: udp_v6 };
}

function nft_table_present(table) {
    return run_args_quiet([ "nft", "list", "table", "inet", table ]);
}

function nft_delete_table(table) {
    return run_args([ "nft", "delete", "table", "inet", table ]);
}

function dnat_forwards_signature(dnat_forwards) {
    if (type(dnat_forwards) != "object")
        return "";
    return join("|", [
        join(",", dnat_forwards.tcp_v4 || []),
        join(",", dnat_forwards.udp_v4 || []),
        join(",", dnat_forwards.tcp_v6 || []),
        join(",", dnat_forwards.udp_v6 || [])
    ]);
}

function nft_sync_dnat_sets(table) {
    table = default_arg(table, getenv("NFT_TABLE_NAME") || "TachyonTable");
    if (!nft_table_present(table))
        return true;

    let dnat_forwards = collect_firewall_dnat_forwards();
    let new_sig = dnat_forwards_signature(dnat_forwards);
    let old_sig = trim(as_string(fs.readfile(DNAT_FORWARDS_SIG_FILE) || ""));
    if (new_sig == old_sig)
        return true;

    run_args_quiet([ "nft", "flush", "set", "inet", table, "tachyon_dnat_tcp_v4" ]);
    run_args_quiet([ "nft", "flush", "set", "inet", table, "tachyon_dnat_udp_v4" ]);
    run_args_quiet([ "nft", "flush", "set", "inet", table, "tachyon_dnat_tcp_v6" ]);
    run_args_quiet([ "nft", "flush", "set", "inet", table, "tachyon_dnat_udp_v6" ]);

    if (length(dnat_forwards.tcp_v4) > 0)
        nft_add_set_elements(table, "tachyon_dnat_tcp_v4", join(", ", dnat_forwards.tcp_v4));
    if (length(dnat_forwards.udp_v4) > 0)
        nft_add_set_elements(table, "tachyon_dnat_udp_v4", join(", ", dnat_forwards.udp_v4));
    if (length(dnat_forwards.tcp_v6) > 0)
        nft_add_set_elements(table, "tachyon_dnat_tcp_v6", join(", ", dnat_forwards.tcp_v6));
    if (length(dnat_forwards.udp_v6) > 0)
        nft_add_set_elements(table, "tachyon_dnat_udp_v6", join(", ", dnat_forwards.udp_v6));

    common.write_file(DNAT_FORWARDS_SIG_FILE, new_sig + "\n");
    return true;
}

function ensure_kernel_module_quiet(mod_name) {
    if (getenv("NFT_LOG") == null && getenv("NFT_LOG_PATH") == null &&
        fs.stat("/sys/module/" + as_string(mod_name)) != null)
        return true;
    return run_args_quiet([ "modprobe", as_string(mod_name) ]);
}

const ESSENTIAL_ICMPV6_TYPES = "{ destination-unreachable, packet-too-big, time-exceeded, parameter-problem, nd-router-solicit, nd-router-advert, nd-neighbor-solicit, nd-neighbor-advert, nd-redirect, mld-listener-query, mld-listener-report, mld-listener-done, mld2-listener-report }";
const FORWARD_ICMPV6_ERROR_TYPES = "{ destination-unreachable, packet-too-big, time-exceeded, parameter-problem }";
const EXPLICIT_BYPASS_MARK = "0x10000000";

function extract_server_port_specs(s) {
    let proto = as_string(s["protocol"] || "vless");
    if (proto == "tailscale")
        return { proto: "", ports: [] };

    let raw_specs = [];
    let effective_proto = proto;
    if (proto == "json_inbound") {
        let obj = null;
        try {
            obj = json(as_string(s["inbound_json"] || ""));
        } catch (e) {
            obj = null;
        }
        if (type(obj) != "object")
            return { proto: "", ports: [] };
        effective_proto = lc(as_string(obj.type || ""));
        if (obj.listen_port != null)
            push(raw_specs, as_string(obj.listen_port));
        if (type(obj.listen_ports) == "array") {
            for (let lp in obj.listen_ports)
                push(raw_specs, as_string(lp));
        } else if (type(obj.listen_ports) == "string") {
            push(raw_specs, obj.listen_ports);
        }
        if (type(obj.server_ports) == "array") {
            for (let sp in obj.server_ports)
                push(raw_specs, as_string(sp));
        } else if (type(obj.server_ports) == "string") {
            push(raw_specs, obj.server_ports);
        }
        if (type(obj.port_bindings) == "array") {
            for (let pb in obj.port_bindings) {
                if (type(pb) == "object") {
                    if (pb.port != null)
                        push(raw_specs, as_string(pb.port));
                    if (pb.port_range != null)
                        push(raw_specs, as_string(pb.port_range));
                }
            }
        }
    } else if (proto == "awg") {
        push(raw_specs, as_string(s["awg_server_port"] || s["listen_port"] || 51820));
    } else {
        let lp = as_string(s["listen_port"] || "");
        if (lp != "")
            push(raw_specs, lp);
        if (type(s["listen_ports"]) == "array") {
            for (let item in s["listen_ports"])
                push(raw_specs, as_string(item));
        } else if (as_string(s["listen_ports"] || "") != "") {
            push(raw_specs, as_string(s["listen_ports"]));
        }
        if (type(s["mieru_server_ports"]) == "array") {
            for (let item in s["mieru_server_ports"])
                push(raw_specs, as_string(item));
        } else if (as_string(s["mieru_server_ports"] || "") != "") {
            push(raw_specs, as_string(s["mieru_server_ports"]));
        }
        if (length(raw_specs) == 0) {
            let defaults = { shadowsocks: 8388, socks: 1080, http: 8080, mixed: 8080, tuic: 8443, wdtt: 46000 };
            push(raw_specs, as_string(defaults[proto] || 443));
        }
        if (proto == "wdtt" && as_string(s["wdtt_raw_port"] || "") != "")
            push(raw_specs, as_string(s["wdtt_raw_port"]));
    }

    let ports = [];
    for (let spec in raw_specs) {
        for (let token in split(replace(as_string(spec), /[, \t\r\n]+/g, " "), " ")) {
            token = trim(replace(token, ":", "-"));
            if (token == "")
                continue;
            let norm = normalize_port_condition_value(token);
            if (norm != null)
                push(ports, as_string(norm));
        }
    }
    return { proto: effective_proto, ports: ports };
}

function collect_server_firewall_ports() {
    let tcp_ports = [];
    let udp_ports = [];
    let servers = uci_sections("server");
    if (!servers)
        return { tcp: tcp_ports, udp: udp_ports };

    for (let s in servers) {
        if (as_string(s["enabled"]) == "0" || as_string(s["enabled"]) == "false")
            continue;
        if (as_string(s["open_firewall_port"] ?? "1") == "0")
            continue;
        let extracted = extract_server_port_specs(s);
        if (length(extracted.ports) == 0)
            continue;
        let proto = extracted.proto;
        for (let port_spec in extracted.ports) {
            let port_val = index(port_spec, "-") >= 0 ? port_spec : int(port_spec);
            if (proto == "awg" || proto == "wireguard" || proto == "hysteria2" || proto == "tuic" || proto == "masque" || proto == "wdtt") {
                push(udp_ports, port_val);
            } else {
                push(tcp_ports, port_val);
                push(udp_ports, port_val);
            }
        }
    }
    return { tcp: tcp_ports, udp: udp_ports };
}

function nft_localv6_elements(source_interfaces, fakeip6_range) {
    let elements = [];
    let seen = {};
    for (let cidr in LOCALV6_RANGES) {
        if (!seen[cidr]) {
            seen[cidr] = true;
            push(elements, cidr);
        }
    }
    let iface_list = [];
    for (let raw_if in split(replace(as_string(source_interfaces || ""), /,/, " "), /[ \t]+/)) {
        let iface = trim(raw_if);
        if (iface != "")
            push(iface_list, iface);
    }
    let wan6 = common.wan6_live_status();
    if (type(wan6) == "object" && as_string(wan6.wan6_pd || "") != "") {
        let pd = trim(as_string(wan6.wan6_pd));
        if (index(pd, ":") >= 0 && core_ip.valid_ip_or_cidr(pd) &&
            (fakeip6_range == "" || !core_ip.cidrs_overlap(pd, fakeip6_range)) &&
            !seen[pd]) {
            seen[pd] = true;
            push(elements, pd);
        }
    }
    for (let pfx in core_ip.lan_ipv6_prefixes(length(iface_list) > 0 ? iface_list : null)) {
        let p = trim(as_string(pfx || ""));
        if (p != "" && index(p, ":") >= 0 && core_ip.valid_ip_or_cidr(p) &&
            (fakeip6_range == "" || !core_ip.cidrs_overlap(p, fakeip6_range)) &&
            !seen[p]) {
            seen[p] = true;
            push(elements, p);
        }
    }
    return elements;
}

function nft_add_tproxy_rules(table, fakeip_mark, tproxy_port, tproxy6_address, dnat_forwards) {
    if (!tproxy_intercept_enabled())
        return true;
    ensure_kernel_module_quiet("nft_tproxy");
    ensure_kernel_module_quiet("nft_fib_inet");
    let mark_num = int(fakeip_mark, 0);
    let clear_mask = mark_num > 0 ? sprintf("0x%08x", (~mark_num) & 0xffffffff) : "0xfbffffff";
    if (!nft_add_rule(table, "proxy", [ "ct", "status", "dnat", "meta", "mark", "set", "meta", "mark", "&", clear_mask, "return" ]))
        return false;
    nft_try_add_rule(table, "proxy", [ "fib", "daddr", "type", "local", "return" ]);
    if (!nft_add_rule(table, "proxy", [ "meta", "mark", "&", fakeip_mark, "==", "0", "return" ]))
        return false;
    if (!nft_add_rule(table, "proxy", [ "ip", "saddr", ".", "tcp", "sport", "@tachyon_dnat_tcp_v4", "meta", "mark", "set", "meta", "mark", "&", clear_mask, "return" ]) ||
        !nft_add_rule(table, "proxy", [ "ip", "daddr", ".", "tcp", "dport", "@tachyon_dnat_tcp_v4", "meta", "mark", "set", "meta", "mark", "&", clear_mask, "return" ]) ||
        !nft_add_rule(table, "proxy", [ "ip", "saddr", ".", "udp", "sport", "@tachyon_dnat_udp_v4", "meta", "mark", "set", "meta", "mark", "&", clear_mask, "return" ]) ||
        !nft_add_rule(table, "proxy", [ "ip", "daddr", ".", "udp", "dport", "@tachyon_dnat_udp_v4", "meta", "mark", "set", "meta", "mark", "&", clear_mask, "return" ]) ||
        !nft_add_rule(table, "proxy", [ "ip6", "saddr", ".", "tcp", "sport", "@tachyon_dnat_tcp_v6", "meta", "mark", "set", "meta", "mark", "&", clear_mask, "return" ]) ||
        !nft_add_rule(table, "proxy", [ "ip6", "daddr", ".", "tcp", "dport", "@tachyon_dnat_tcp_v6", "meta", "mark", "set", "meta", "mark", "&", clear_mask, "return" ]) ||
        !nft_add_rule(table, "proxy", [ "ip6", "saddr", ".", "udp", "sport", "@tachyon_dnat_udp_v6", "meta", "mark", "set", "meta", "mark", "&", clear_mask, "return" ]) ||
        !nft_add_rule(table, "proxy", [ "ip6", "daddr", ".", "udp", "dport", "@tachyon_dnat_udp_v6", "meta", "mark", "set", "meta", "mark", "&", clear_mask, "return" ]))
        return false;
    if (!nft_add_rule(table, "proxy", [ "meta", "mark", "&", fakeip_mark, "==", fakeip_mark, "meta", "l4proto", "tcp", "tproxy", "ip", "to", ":" + as_string(tproxy_port), "counter" ]) ||
        !nft_add_rule(table, "proxy", [ "meta", "mark", "&", fakeip_mark, "==", fakeip_mark, "meta", "l4proto", "udp", "tproxy", "ip", "to", ":" + as_string(tproxy_port), "counter" ])) {
        log_warn("Failed to apply tproxy nftables rule (is kmod-nft-tproxy installed? Run: apk add kmod-nft-tproxy or opkg install kmod-nft-tproxy)");
        return false;
    }
    if (trim(as_string(tproxy6_address || "")) != "") {
        let taddr6 = trim(as_string(tproxy6_address));
        if (!nft_add_rule(table, "proxy", [ "meta", "mark", "&", fakeip_mark, "==", fakeip_mark, "meta", "l4proto", "tcp", "tproxy", "ip6", "to", core_ip.format_ipv6_tproxy_target(taddr6, tproxy_port), "counter" ]) ||
            !nft_add_rule(table, "proxy", [ "meta", "mark", "&", fakeip_mark, "==", fakeip_mark, "meta", "l4proto", "udp", "tproxy", "ip6", "to", core_ip.format_ipv6_tproxy_target(taddr6, tproxy_port), "counter" ])) {
            log_warn("Failed to apply tproxy nftables rule (is kmod-nft-tproxy installed? Run: apk add kmod-nft-tproxy or opkg install kmod-nft-tproxy)");
            return false;
        }
    }
    return true;
}

function nft_add_webrtc_guard_rules(table, localv4_set, localv6_set, outbound_mark, fptn_state) {
    if (!nft_add_rule(table, "webrtc_guard", [ "meta", "l4proto", "!=", "udp", "return" ]) ||
        !nft_add_rule(table, "webrtc_guard", [ "udp", "dport", "!=", "{ 3478, 5349, 19302 }", "return" ]) ||
        !nft_add_rule(table, "webrtc_guard", [ "meta", "mark", "&", as_string(outbound_mark), "==", as_string(outbound_mark), "return" ]) ||
        !nft_add_rule(table, "webrtc_guard", [ "meta", "mark", "&", EXPLICIT_BYPASS_MARK, "==", EXPLICIT_BYPASS_MARK, "return" ]) ||
        !nft_add_rule(table, "webrtc_guard", [ "meta", "mark", "0x00002022", "return" ]))
        return false;
    if (tailscale_bypass_active()) {
        if (!nft_add_rule(table, "webrtc_guard", [ "meta", "mark", "&", TAILSCALE_TUNNEL_BYPASS_MARK_MASK, "!=", "0", "return" ]) ||
            !nft_add_rule(table, "webrtc_guard", [ "meta", "mark", "&", TAILSCALE_DAEMON_BYPASS_MARK, "!=", "0", "return" ]))
            return false;
    }
    if (type(fptn_state) == "object" && fptn_state.active) {
        if ((length(fptn_state.v4) > 0 && !nft_add_rule(table, "webrtc_guard", [ "ip", "daddr", "@tachyon_fptn_servers", "return" ])) ||
            (length(fptn_state.v6) > 0 && !nft_add_rule(table, "webrtc_guard", [ "ip6", "daddr", "@tachyon_fptn_servers6", "return" ])))
            return false;
    }
    let srv_ports = collect_server_firewall_ports();
    if (length(srv_ports.udp) > 0) {
        let port_expr = length(srv_ports.udp) == 1 ? as_string(srv_ports.udp[0]) : "{ " + join(", ", srv_ports.udp) + " }";
        if (!nft_add_rule(table, "webrtc_guard", [ "udp", "dport", port_expr, "return" ]) ||
            !nft_add_rule(table, "webrtc_guard", [ "udp", "sport", port_expr, "return" ]))
            return false;
    }
    return nft_add_rule(table, "webrtc_guard", [ "ip", "daddr", "@" + as_string(localv4_set), "return" ]) &&
        nft_add_rule(table, "webrtc_guard", [ "ip6", "daddr", "@" + as_string(localv6_set), "return" ]) &&
        nft_add_rule(table, "webrtc_guard", [ "meta", "l4proto", "udp", "udp", "dport", "{ 3478, 5349, 19302 }", "counter", "drop", "comment", "\"tachyon-webrtc-leak-guard\"" ]);
}

function nft_create_runtime_base(table, localv4_set, common_set, port_set, ip_port_set, interface_set, source_interfaces, fakeip_mark, outbound_mark, fakeip_range, tproxy_port, exclude_ntp, localv6_set, common6_set, ip_port6_set, fakeip6_range, tproxy6_address, block_doh, disable_quic, dns_intercept_all, leak_guard_active, webrtc_leak_protect, fakeip_enabled, fail_closed) {
    localv6_set = default_arg(localv6_set, "localv6");
    common6_set = default_arg(common6_set, "tachyon_subnets6");
    ip_port6_set = default_arg(ip_port6_set, "tachyon_ip6_ports");
    fakeip6_range = default_arg(fakeip6_range, "fc00::/18");
    tproxy6_address = (tproxy6_address == null) ? "" : trim(as_string(tproxy6_address));
    let tproxy6_lc = lc(tproxy6_address);
    if (tproxy6_lc == "off" || tproxy6_lc == "none" || tproxy6_lc == "disabled" || tproxy6_lc == "false" || tproxy6_lc == "0")
        tproxy6_address = "";
    else if (tproxy6_address == "")
        tproxy6_address = "::1";
    let quic_mode = disable_quic_mode(disable_quic);
    let is_full_tunnel = option(uci_settings(), "routing_strategy", option(uci_settings(), "global_routing_mode", "split")) == "full_tunnel";

    if (!nft_create_table(table) ||
        !nft_create_ipv4_set(table, localv4_set) ||
        !nft_add_set_elements(table, localv4_set, join(",", LOCALV4_RANGES)) ||
        !nft_create_ipv6_set(table, localv6_set) ||
        !nft_add_set_elements(table, localv6_set, join(",", nft_localv6_elements(source_interfaces, fakeip6_range))) ||
        !nft_create_ipv4_set(table, common_set) ||
        !nft_create_ipv6_set(table, common6_set) ||
        !nft_create_inet_service_set(table, port_set) ||
        !nft_create_ipv4_port_set(table, ip_port_set) ||
        !nft_create_ipv6_port_set(table, ip_port6_set) ||
        !nft_create_ipv4_set(table, DNS_SOURCE_SET) ||
        !nft_create_ipv6_set(table, DNS_SOURCE6_SET) ||
        !nft_create_ether_set(table, "tachyon_quota_block") ||
        !nft_create_ipv4_set(table, "tachyon_quota_block_ip") ||
        !nft_create_ifname_set(table, interface_set))
        return false;

    let dnat_forwards = collect_firewall_dnat_forwards();
    if (!nft_create_ipv4_port_set(table, "tachyon_dnat_tcp_v4") ||
        !nft_create_ipv4_port_set(table, "tachyon_dnat_udp_v4") ||
        !nft_create_ipv6_port_set(table, "tachyon_dnat_tcp_v6") ||
        !nft_create_ipv6_port_set(table, "tachyon_dnat_udp_v6"))
        return false;

    if (length(dnat_forwards.tcp_v4) > 0 && !nft_add_set_elements(table, "tachyon_dnat_tcp_v4", join(", ", dnat_forwards.tcp_v4)))
        return false;
    if (length(dnat_forwards.udp_v4) > 0 && !nft_add_set_elements(table, "tachyon_dnat_udp_v4", join(", ", dnat_forwards.udp_v4)))
        return false;
    if (length(dnat_forwards.tcp_v6) > 0 && !nft_add_set_elements(table, "tachyon_dnat_tcp_v6", join(", ", dnat_forwards.tcp_v6)))
        return false;
    if (length(dnat_forwards.udp_v6) > 0 && !nft_add_set_elements(table, "tachyon_dnat_udp_v6", join(", ", dnat_forwards.udp_v6)))
        return false;
    common.write_file(DNAT_FORWARDS_SIG_FILE, dnat_forwards_signature(dnat_forwards) + "\n");

    let base_settings = uci_settings();
    let eff_fakeip_enabled = (fakeip_enabled != null && fakeip_enabled != "") ? arg_bool(fakeip_enabled) : common.is_fakeip_enabled(base_settings);
    let eff_leak_guard = (leak_guard_active != null && leak_guard_active != "") ? arg_bool(leak_guard_active) : false;
    let eff_webrtc = (webrtc_leak_protect != null && webrtc_leak_protect != "") ? arg_bool(webrtc_leak_protect) :
        kill_switch.webrtc_protect_effective(base_settings, kill_switch.veto(base_settings, uci_sections("section")) != "");
    let eff_v6_active = (tproxy6_address != "");
    let eff_ipv6_mode = common.normalize_ipv6_mode(option(base_settings, "ipv6_mode", ""));
    let eff_off_strict = (!eff_v6_active && eff_ipv6_mode == "off");
    let mark_num = int(fakeip_mark, 0);
    let fakeip_clear_mask = mark_num > 0 ? sprintf("0x%08x", (~mark_num) & 0xffffffff) : "0xfbffffff";

    for (let interface in whitespace_values(source_interfaces))
        if (!nft_add_set_elements(table, interface_set, interface))
            return false;

    let has_predefrag = nft_try_create_chain(table, "predefrag", "{ type filter hook output priority -401; policy accept; }") &&
        nft_try_create_chain(table, "predefrag_prerouting", "{ type filter hook prerouting priority -401; policy accept; }");
    if (!nft_create_chain(table, "dns_redirect", "{ type nat hook prerouting priority -100; policy accept; }") ||
        !nft_create_chain(table, "mangle", "{ type filter hook prerouting priority -149; policy accept; }") ||
        !nft_create_chain(table, "mangle_output", "{ type route hook output priority -150; policy accept; }") ||
        !nft_create_priority_chains(table) ||
        !nft_create_chain(table, "parental_control", "{ }") ||
        !nft_create_chain(table, "parental_forward", "{ }") ||
        !nft_create_chain(table, "guest_forward", "{ }") ||
        !nft_create_chain(table, "output_tproxy6", "{ }") ||
        (eff_webrtc && !nft_create_chain(table, "webrtc_guard", "{ }")) ||
        (!eff_v6_active && !nft_create_chain(table, "lan_v6_guard_out", "{ type filter hook output priority -100; policy accept; }")) ||
        !nft_create_chain(table, "dns_block", "{ type nat hook prerouting priority -101; policy accept; }") ||
        !nft_create_chain(table, "proxy", "{ type filter hook prerouting priority -100; policy accept; }"))
        return false;

    ensure_kernel_module_quiet("nft_fib_inet");
    // Replies of connections opened from outside (port forwards, inbound IPv6)
    // are never intercepted: the peer itself chose the router's real address.
    // In TUN mode they also carry the core's own mark, so its auto_route rule
    // (not fwmark 0x2022 lookup 2022) leaves them in main instead of pulling
    // them into tun, and the TUN kill-switch (kill_switch.uc) lets them out.
    let reply_rule = [ "iifname", "@" + as_string(interface_set), "ct", "direction", "reply" ];
    if (fail_closed_guard_tun_if() != null)
        append_array(reply_rule, [ "meta", "mark", "set", "0x00002022" ]);
    append_array(reply_rule, [ "counter", "return", "comment", "\"tachyon-inbound-reply\"" ]);
    if (!nft_add_rule(table, "mangle", reply_rule) ||
        !nft_add_rule(table, "mangle", [ "ct", "status", "dnat", "return" ]))
        return false;
    if (!eff_v6_active) {
        if (!nft_add_rule(table, "mangle", [ "iifname", "@" + as_string(interface_set), "icmpv6", "type", "nd-router-solicit", "counter", "drop", "comment", "\"tachyon-lan-v6-off-rs\"" ]) ||
            !nft_add_rule(table, "mangle", [ "iifname", "@" + as_string(interface_set), "udp", "sport", "546", "udp", "dport", "547", "counter", "drop", "comment", "\"tachyon-lan-v6-off-dhcpv6\"" ]) ||
            !nft_add_rule(table, "lan_v6_guard_out", [ "oifname", "@" + as_string(interface_set), "icmpv6", "type", "nd-router-advert", "counter", "drop", "comment", "\"tachyon-lan-v6-off-ra\"" ]) ||
            !nft_add_rule(table, "lan_v6_guard_out", [ "oifname", "@" + as_string(interface_set), "udp", "sport", "547", "udp", "dport", "546", "counter", "drop", "comment", "\"tachyon-lan-v6-off-dhcpv6\"" ]))
            return false;
    }
    nft_try_add_rule(table, "mangle", [ "fib", "daddr", "type", "local", "return" ]);

    if (!nft_add_rule(table, "mangle", [ "ip", "saddr", ".", "tcp", "sport", "@tachyon_dnat_tcp_v4", "return" ]) ||
        !nft_add_rule(table, "mangle", [ "ip", "daddr", ".", "tcp", "dport", "@tachyon_dnat_tcp_v4", "return" ]) ||
        !nft_add_rule(table, "mangle", [ "ip", "saddr", ".", "udp", "sport", "@tachyon_dnat_udp_v4", "return" ]) ||
        !nft_add_rule(table, "mangle", [ "ip", "daddr", ".", "udp", "dport", "@tachyon_dnat_udp_v4", "return" ]) ||
        !nft_add_rule(table, "mangle", [ "ip6", "saddr", ".", "tcp", "sport", "@tachyon_dnat_tcp_v6", "return" ]) ||
        !nft_add_rule(table, "mangle", [ "ip6", "daddr", ".", "tcp", "dport", "@tachyon_dnat_tcp_v6", "return" ]) ||
        !nft_add_rule(table, "mangle", [ "ip6", "saddr", ".", "udp", "sport", "@tachyon_dnat_udp_v6", "return" ]) ||
        !nft_add_rule(table, "mangle", [ "ip6", "daddr", ".", "udp", "dport", "@tachyon_dnat_udp_v6", "return" ]))
        return false;

    if (has_predefrag) {
        nft_try_add_rule(table, "predefrag", [ "meta", "mark", "&", "0x60000000", "!=", "0", "notrack", "counter" ]);
        nft_try_add_rule(table, "predefrag_prerouting", [ "meta", "mark", "&", "0x60000000", "!=", "0", "notrack", "counter" ]);
    }

    if (!nft_add_rule(table, "parental_control", [ "ip", "daddr", "@" + as_string(localv4_set), "return" ]) ||
        !nft_add_rule(table, "parental_control", [ "ip6", "daddr", "@" + as_string(localv6_set), "return" ]) ||
        !nft_add_rule(table, "parental_forward", [ "ip", "daddr", "@" + as_string(localv4_set), "return" ]) ||
        !nft_add_rule(table, "parental_forward", [ "ip6", "daddr", "@" + as_string(localv6_set), "return" ]) ||
        !nft_add_rule(table, "parental_control", [ "ether", "saddr", "@tachyon_quota_block", "counter", "drop", "comment", "\"tachyon-quota-ether\"" ]) ||
        !nft_add_rule(table, "parental_control", [ "ip", "saddr", "@tachyon_quota_block_ip", "counter", "drop", "comment", "\"tachyon-quota-ip\"" ]) ||
        !nft_add_rule(table, "parental_forward", [ "ether", "saddr", "@tachyon_quota_block", "counter", "drop", "comment", "\"tachyon-quota-ether\"" ]) ||
        !nft_add_rule(table, "parental_forward", [ "ip", "saddr", "@tachyon_quota_block_ip", "counter", "drop", "comment", "\"tachyon-quota-ip\"" ]))
        return false;

    let exc_mac = [];
    let has_excluded6 = false;
    let excluded_clients_list = [];
    append_array(excluded_clients_list, list_option(base_settings, "excluded_clients"));
    append_array(excluded_clients_list, list_option(base_settings, "excluded_ips"));
    if (length(excluded_clients_list) > 0) {
        let exc_v4 = [];
        let exc_v6 = [];
        for (let item in excluded_clients_list) {
            let val = trim(as_string(item));
            if (val == "") continue;
            let is_mac = match(val, /^([0-9a-fA-F]{2}[:-]){5}[0-9a-fA-F]{2}$/) != null;
            if (is_mac) {
                push(exc_mac, lc(replace(val, "-", ":")));
                for (let res_ip in core_ip.resolve_mac_to_ips(val)) {
                    if (core_ip.ip_family(res_ip) == 4) push(exc_v4, res_ip);
                    else if (core_ip.ip_family(res_ip) == 6) push(exc_v6, res_ip);
                }
            } else if (core_ip.ip_family(val) == 4 || (core_ip.valid_ip_cidr(val) && index(val, ":") == -1)) {
                push(exc_v4, val);
            } else if (core_ip.ip_family(val) == 6 || (core_ip.valid_ip_cidr(val) && index(val, ":") != -1)) {
                push(exc_v6, val);
            }
        }
        for (let mac in exc_mac) {
            if (!nft_add_rule(table, "dns_redirect", [ "iifname", "@" + as_string(interface_set), "ether", "saddr", mac, "counter", "return" ]))
                return false;
            if (!nft_add_rule(table, "mangle", [ "iifname", "@" + as_string(interface_set), "ether", "saddr", mac, "counter", "return" ]))
                return false;
        }
        if (length(exc_v4) > 0) {
            if (!nft_create_ipv4_set(table, "tachyon_excluded") ||
                !nft_add_set_elements(table, "tachyon_excluded", join(",", exc_v4)) ||
                !nft_add_rule(table, "dns_redirect", [ "iifname", "@" + as_string(interface_set), "ip", "saddr", "@tachyon_excluded", "counter", "return" ]) ||
                !nft_add_rule(table, "mangle", [ "iifname", "@" + as_string(interface_set), "ip", "saddr", "@tachyon_excluded", "counter", "return" ]))
                return false;
        }
        if (length(exc_v6) > 0) {
            has_excluded6 = true;
            if (!nft_create_ipv6_set(table, "tachyon_excluded6") ||
                !nft_add_set_elements(table, "tachyon_excluded6", join(",", exc_v6)) ||
                !nft_add_rule(table, "dns_redirect", [ "iifname", "@" + as_string(interface_set), "ip6", "saddr", "@tachyon_excluded6", "counter", "return" ]) ||
                !nft_add_rule(table, "mangle", [ "iifname", "@" + as_string(interface_set), "ip6", "saddr", "@tachyon_excluded6", "counter", "return" ]))
                return false;
        }
    }

    if (!nft_add_rule(table, "dns_redirect", [ "iifname", "@" + as_string(interface_set), "ip", "saddr", "@" + DNS_SOURCE_SET, "tcp", "dport", "53", "counter", "redirect", "to", ":" + as_string(runtime_constants.SOURCE_DNS_INBOUND_PORT) ]) ||
        !nft_add_rule(table, "dns_redirect", [ "iifname", "@" + as_string(interface_set), "ip", "saddr", "@" + DNS_SOURCE_SET, "udp", "dport", "53", "counter", "redirect", "to", ":" + as_string(runtime_constants.SOURCE_DNS_INBOUND_PORT) ]) ||
        !nft_add_rule(table, "dns_redirect", [ "iifname", "@" + as_string(interface_set), "ip6", "saddr", "@" + DNS_SOURCE6_SET, "tcp", "dport", "53", "counter", "redirect", "to", ":" + as_string(runtime_constants.SOURCE_DNS_INBOUND_PORT) ]) ||
        !nft_add_rule(table, "dns_redirect", [ "iifname", "@" + as_string(interface_set), "ip6", "saddr", "@" + DNS_SOURCE6_SET, "udp", "dport", "53", "counter", "redirect", "to", ":" + as_string(runtime_constants.SOURCE_DNS_INBOUND_PORT) ]))
        return false;

    if (eff_v6_active || eff_leak_guard) {
        if (!nft_add_rule(table, "dns_redirect", [ "meta", "nfproto", "ipv6", "iifname", "@" + as_string(interface_set), "fib", "daddr", "type", "!=", "local", "tcp", "dport", "53", "counter", "redirect", "to", ":53" ]) ||
            !nft_add_rule(table, "dns_redirect", [ "meta", "nfproto", "ipv6", "iifname", "@" + as_string(interface_set), "fib", "daddr", "type", "!=", "local", "udp", "dport", "53", "counter", "redirect", "to", ":53" ]))
            return false;
    }

    // dns_intercept_all: a client with its own resolver (8.8.8.8:53) would get
    // real IPs instead of fakeip and walk past domain sections, so every other
    // LAN DNS query is answered by the router resolver (dnsmasq -> core).
    if (arg_bool(dns_intercept_all) &&
        (!nft_add_rule(table, "dns_redirect", [ "iifname", "@" + as_string(interface_set), "tcp", "dport", "53", "counter", "redirect", "to", ":53", "comment", "\"tachyon-dns-intercept\"" ]) ||
         !nft_add_rule(table, "dns_redirect", [ "iifname", "@" + as_string(interface_set), "udp", "dport", "53", "counter", "redirect", "to", ":53", "comment", "\"tachyon-dns-intercept\"" ])))
        return false;

    if (!nft_add_rule(table, "mangle", [ "iifname", "@" + as_string(interface_set), "icmpv6", "type", ESSENTIAL_ICMPV6_TYPES, "return" ]) ||
        !nft_add_rule(table, "mangle", [ "iifname", "@" + as_string(interface_set), "meta", "mark", "&", EXPLICIT_BYPASS_MARK, "==", EXPLICIT_BYPASS_MARK, "counter", "return" ]))
        return false;

    let is_tailscale_source = false;
    for (let interface in whitespace_values(source_interfaces)) {
        if (interface == "tailscale0")
            is_tailscale_source = true;
    }

    // Native / standalone Tailscale: tailnet-bound traffic and anything already
    // marked for exit-node / tunnel forwarding (TAILSCALE_TUNNEL_BYPASS_MARK_MASK,
    // subset of 0x00ff0000 excluding tailscaled's own socket mark) must not
    // be captured into tproxy unless it is addressed to
    // Tachyon's FakeIP range, which only tachyon-core can terminate (#318).
    if (tailscale_bypass_active()) {
        if (!nft_add_rule(table, "mangle", [ "ip", "daddr", "!=", fakeip_range, "meta", "mark", "&", TAILSCALE_TUNNEL_BYPASS_MARK_MASK, "!=", "0", "return" ]) ||
            !nft_add_rule(table, "mangle", [ "ip6", "daddr", "!=", fakeip6_range, "meta", "mark", "&", TAILSCALE_TUNNEL_BYPASS_MARK_MASK, "!=", "0", "return" ]))
            return false;
        if (!is_tailscale_source) {
            if (!nft_add_rule(table, "mangle", [ "iifname", "tailscale0", "ip", "daddr", "!=", fakeip_range, "return" ]) ||
                !nft_add_rule(table, "mangle", [ "iifname", "tailscale0", "ip6", "daddr", "!=", fakeip6_range, "return" ]))
                return false;
        }
        if (!nft_add_rule(table, "mangle", [ "ip", "daddr", "100.64.0.0/10", "return" ]) ||
            !nft_add_rule(table, "mangle", [ "ip6", "daddr", "fd7a:115c:a1e0::/48", "return" ]))
            return false;
        log_debug("Native Tailscale bypass rules added to mangle chain");
    }

    let fptn_state = collect_fptn_bypass_state();
    if (fptn_state.active) {
        if (length(fptn_state.v4) > 0) {
            if (!nft_create_ipv4_set(table, "tachyon_fptn_servers") ||
                !nft_add_set_elements(table, "tachyon_fptn_servers", join(",", fptn_state.v4)))
                return false;
        }
        if (length(fptn_state.v6) > 0) {
            if (!nft_create_ipv6_set(table, "tachyon_fptn_servers6") ||
                !nft_add_set_elements(table, "tachyon_fptn_servers6", join(",", fptn_state.v6)))
                return false;
        }
    }

    if (embedded_tailscale_enabled()) {
        if (!nft_add_rule(table, "mangle", [ "iifname", "@" + as_string(interface_set), "ip", "daddr", "100.64.0.0/10", "meta", "l4proto", "tcp", "meta", "mark", "set", fakeip_mark, "counter" ]) ||
            !nft_add_rule(table, "mangle", [ "iifname", "@" + as_string(interface_set), "ip", "daddr", "100.64.0.0/10", "meta", "l4proto", "udp", "meta", "mark", "set", fakeip_mark, "counter" ]))
            return false;
        if (eff_v6_active) {
            if (!nft_add_rule(table, "mangle", [ "iifname", "@" + as_string(interface_set), "ip6", "daddr", "fd7a:115c:a1e0::/48", "meta", "l4proto", "tcp", "meta", "mark", "set", fakeip_mark, "counter" ]) ||
                !nft_add_rule(table, "mangle", [ "iifname", "@" + as_string(interface_set), "ip6", "daddr", "fd7a:115c:a1e0::/48", "meta", "l4proto", "udp", "meta", "mark", "set", fakeip_mark, "counter" ]))
                return false;
        }
    }

    // FakeIP ranges MUST be marked before @localv6 return because fc00::/7 in
    // @localv6 encompasses fc00::/18; keep fakeip_mark unset on @localv6 return
    // so marked FakeIPv6 packets proceed to quic_block, lite mode and tproxy.
    if (eff_fakeip_enabled) {
        if (!nft_add_rule(table, "mangle", [ "iifname", "tailscale0", "ip", "daddr", fakeip_range, "meta", "l4proto", "{ tcp, udp }", "meta", "mark", "set", fakeip_mark, "counter" ]) ||
            !nft_add_rule(table, "mangle", [ "iifname", "@" + as_string(interface_set), "ip", "daddr", fakeip_range, "meta", "l4proto", "tcp", "meta", "mark", "set", fakeip_mark, "counter" ]) ||
            !nft_add_rule(table, "mangle", [ "iifname", "@" + as_string(interface_set), "ip", "daddr", fakeip_range, "meta", "l4proto", "udp", "meta", "mark", "set", fakeip_mark, "counter" ]))
            return false;
        if (eff_v6_active && fakeip6_range != "") {
            if (!nft_add_rule(table, "mangle", [ "iifname", "tailscale0", "ip6", "daddr", fakeip6_range, "meta", "l4proto", "{ tcp, udp }", "meta", "mark", "set", fakeip_mark, "counter" ]) ||
                !nft_add_rule(table, "mangle", [ "iifname", "@" + as_string(interface_set), "ip6", "daddr", fakeip6_range, "meta", "l4proto", "tcp", "meta", "mark", "set", fakeip_mark, "counter" ]) ||
                !nft_add_rule(table, "mangle", [ "iifname", "@" + as_string(interface_set), "ip6", "daddr", fakeip6_range, "meta", "l4proto", "udp", "meta", "mark", "set", fakeip_mark, "counter" ]))
                return false;
        }
    }

    if (!nft_add_rule(table, "mangle", [ "iifname", "@" + as_string(interface_set), "ip", "daddr", "@" + as_string(localv4_set), "return" ]) ||
        !nft_add_rule(table, "mangle", [ "iifname", "@" + as_string(interface_set), "ip6", "daddr", "@" + as_string(localv6_set), "meta", "mark", "&", fakeip_mark, "==", "0", "return" ]) ||
        !nft_add_rule(table, "mangle", [ "jump", "guest_forward" ]) ||
        !nft_add_rule(table, "mangle", [ "jump", "parental_control" ]))
        return false;

    // Everything below this point in prerouting is either guarded by
    // `iifname @interface_set` itself or jumps to a chain whose rules all are,
    // so a packet arriving on any other interface (WAN replies above all) can
    // no longer match anything and does not pay for the remaining set lookups.
    // Without it a large WAN download walked ~20 classification rules per
    // packet. #128
    //
    // Not on an empty set: `iifname != @empty` matches everything, and that
    // would take the whole chain with it.
    if (length(whitespace_values(source_interfaces)) > 0) {
        if (!nft_add_rule(table, "mangle", [ "iifname", "!=", "@" + as_string(interface_set), "return" ]))
            return false;
    }

    let console_ips_list = list_option(base_settings, "game_console_ips");
    if (bool_option(base_settings, "game_console_optimizer", false) && length(console_ips_list) > 0) {
        let v4_ips = [];
        let v6_ips = [];
        for (let ip in console_ips_list) {
            if (core_ip.ip_family(ip) == 4) push(v4_ips, ip);
            else if (core_ip.ip_family(ip) == 6) push(v6_ips, ip);
        }
        if (length(v4_ips) > 0) {
            if (!nft_create_ipv4_set(table, "tachyon_consoles") ||
                !nft_add_set_elements(table, "tachyon_consoles", join(",", v4_ips)) ||
                !nft_add_rule(table, "mangle", [ "iifname", "@" + as_string(interface_set), "ip", "saddr", "@tachyon_consoles", "meta", "l4proto", "udp", "counter", "return" ]))
                return false;
        }
        if (length(v6_ips) > 0) {
            if (!nft_create_ipv6_set(table, "tachyon_consoles6") ||
                !nft_add_set_elements(table, "tachyon_consoles6", join(",", v6_ips)) ||
                !nft_add_rule(table, "mangle", [ "iifname", "@" + as_string(interface_set), "ip6", "saddr", "@tachyon_consoles6", "meta", "l4proto", "udp", "counter", "return" ]))
                return false;
        }
    }

    if (eff_webrtc) {
        if (!nft_add_webrtc_guard_rules(table, localv4_set, localv6_set, outbound_mark, fptn_state) ||
            !nft_add_rule(table, "mangle", [ "iifname", "@" + as_string(interface_set), "jump", "webrtc_guard" ]))
            return false;
    }

    if (bool_option(base_settings, "wifi_calling_direct", false)) {
        if (!nft_add_rule(table, "mangle", [ "iifname", "@" + as_string(interface_set), "ip", "daddr", "!=", fakeip_range, "udp", "dport", "{ 500, 4500 }", "counter", "return", "comment", "\"tachyon-wifi-calling-direct\"" ]))
            return false;
        if (eff_v6_active) {
            if (!nft_add_rule(table, "mangle", [ "iifname", "@" + as_string(interface_set), "ip6", "daddr", "!=", fakeip6_range, "udp", "dport", "{ 500, 4500 }", "counter", "return", "comment", "\"tachyon-wifi-calling-direct\"" ]))
                return false;
        }
    }

    let is_lite_mode = lite_mode_enabled(base_settings);
    if (is_lite_mode) {
        if (!nft_add_rule(table, "mangle", [ "ct", "mark", CT_LITE_DIRECT_MARK, "counter", "return", "comment", "\"tachyon-lite-shortcircuit-direct\"" ]) ||
            !nft_add_rule(table, "mangle", [ "ct", "mark", CT_LITE_PROXY_MARK, "meta", "mark", "set", fakeip_mark, "counter", "return", "comment", "\"tachyon-lite-shortcircuit-proxy\"" ]))
            return false;
        if (memory_batch_mode != "rebuild" || fs.stat("/sys/module/nft_connlimit") != null) {
            run_args_quiet([ "nft", "add", "rule", "inet", as_string(table), "mangle", "iifname", "@" + as_string(interface_set), "ct", "state", "new", "tcp", "dport", "!=", "{ 53, 80, 443 }", "ct", "count", "over", "256", "counter", "drop", "comment", "\"tachyon-lite-connlimit\"" ]);
        }
    }

    if (!nft_add_rule(table, "mangle", [ "jump", "priority_rules" ]) ||
        !nft_add_rule(table, "mangle", [ "iifname", "@" + as_string(interface_set), "ip", "daddr", "@" + as_string(common_set), "meta", "l4proto", "tcp", "meta", "mark", "set", fakeip_mark, "counter" ]) ||
        !nft_add_rule(table, "mangle", [ "iifname", "@" + as_string(interface_set), "ip", "daddr", "@" + as_string(common_set), "meta", "l4proto", "udp", "meta", "mark", "set", fakeip_mark, "counter" ]) ||
        (eff_v6_active && (
            !nft_add_rule(table, "mangle", [ "iifname", "@" + as_string(interface_set), "ip6", "daddr", "@" + as_string(common6_set), "meta", "l4proto", "tcp", "meta", "mark", "set", fakeip_mark, "counter" ]) ||
            !nft_add_rule(table, "mangle", [ "iifname", "@" + as_string(interface_set), "ip6", "daddr", "@" + as_string(common6_set), "meta", "l4proto", "udp", "meta", "mark", "set", fakeip_mark, "counter" ])
        )) ||
        !nft_add_rule(table, "mangle", [ "iifname", "@" + as_string(interface_set), "ip", "daddr", ".", "tcp", "dport", "@" + as_string(ip_port_set), "meta", "mark", "set", fakeip_mark, "counter" ]) ||
        !nft_add_rule(table, "mangle", [ "iifname", "@" + as_string(interface_set), "ip", "daddr", ".", "udp", "dport", "@" + as_string(ip_port_set), "meta", "mark", "set", fakeip_mark, "counter" ]) ||
        (eff_v6_active && (
            !nft_add_rule(table, "mangle", [ "iifname", "@" + as_string(interface_set), "ip6", "daddr", ".", "tcp", "dport", "@" + as_string(ip_port6_set), "meta", "mark", "set", fakeip_mark, "counter" ]) ||
            !nft_add_rule(table, "mangle", [ "iifname", "@" + as_string(interface_set), "ip6", "daddr", ".", "udp", "dport", "@" + as_string(ip_port6_set), "meta", "mark", "set", fakeip_mark, "counter" ])
        )) ||
        !nft_add_rule(table, "mangle", [ "iifname", "@" + as_string(interface_set), "ip", "daddr", "!=", "@" + as_string(localv4_set), "tcp", "dport", "@" + as_string(port_set), "meta", "mark", "set", fakeip_mark, "counter" ]) ||
        !nft_add_rule(table, "mangle", [ "iifname", "@" + as_string(interface_set), "ip", "daddr", "!=", "@" + as_string(localv4_set), "udp", "dport", "@" + as_string(port_set), "meta", "mark", "set", fakeip_mark, "counter" ]) ||
        (eff_v6_active && (
            !nft_add_rule(table, "mangle", [ "iifname", "@" + as_string(interface_set), "ip6", "daddr", "!=", "@" + as_string(localv6_set), "tcp", "dport", "@" + as_string(port_set), "meta", "mark", "set", fakeip_mark, "counter" ]) ||
            !nft_add_rule(table, "mangle", [ "iifname", "@" + as_string(interface_set), "ip6", "daddr", "!=", "@" + as_string(localv6_set), "udp", "dport", "@" + as_string(port_set), "meta", "mark", "set", fakeip_mark, "counter" ])
        )) ||
        (is_full_tunnel && (
            !nft_add_rule(table, "mangle", [ "iifname", "@" + as_string(interface_set), "ip", "daddr", "!=", "@" + as_string(localv4_set), "meta", "mark", "0", "meta", "l4proto", "{ tcp, udp }", "meta", "mark", "set", fakeip_mark, "counter", "comment", "\"tachyon-full-tunnel\"" ]) ||
            (eff_v6_active &&
                !nft_add_rule(table, "mangle", [ "iifname", "@" + as_string(interface_set), "ip6", "daddr", "!=", "@" + as_string(localv6_set), "meta", "mark", "0", "meta", "l4proto", "{ tcp, udp }", "meta", "mark", "set", fakeip_mark, "counter", "comment", "\"tachyon-full-tunnel\"" ]))
        )) ||
        (quic_mode != "off" && !nft_add_quic_block_rule(table, interface_set, fakeip_mark, quic_mode)) ||
        (arg_bool(dns_intercept_all) && !nft_add_dot_block_rule(table, interface_set, fakeip_mark)) ||
        (arg_bool(fail_closed) && is_full_tunnel && !nft_add_fail_closed_full_tunnel_rules(table, interface_set, localv4_set, localv6_set, fakeip_mark, eff_v6_active)) ||
        (arg_bool(fail_closed) && fail_closed_guard_enabled() && !nft_add_fail_closed_forward_guard(table, interface_set, fakeip_mark, fail_closed_guard_tun_if())) ||
        (arg_bool(block_doh) && !nft_add_doh_block_marking_rules(table, interface_set, fakeip_mark, eff_v6_active)) ||
        !nft_add_tproxy_rules(table, fakeip_mark, tproxy_port, tproxy6_address, dnat_forwards) ||
        !nft_add_rule(table, "mangle_output", [ "meta", "mark", "&", "0x40000000", "==", "0x40000000", "counter", "return" ]) ||
        !nft_add_rule(table, "mangle_output", [ "meta", "mark", "&", "0x20000000", "==", "0x20000000", "counter", "return" ]) ||
        !nft_add_rule(table, "mangle_output", [ "meta", "skuid", "{ 2147483647, 65534 }", "counter", "return" ]) ||
        !nft_add_rule(table, "mangle_output", [ "meta", "mark", outbound_mark, "counter", "return" ]) ||
        !nft_add_rule(table, "mangle_output", [ "meta", "mark", "&", EXPLICIT_BYPASS_MARK, "==", EXPLICIT_BYPASS_MARK, "counter", "return" ]) ||
        !nft_add_rule(table, "mangle_output", [ "meta", "mark", "0x00002022", "counter", "return" ]) ||
        !nft_add_rule(table, "mangle_output", [ "icmpv6", "type", ESSENTIAL_ICMPV6_TYPES, "return" ]) ||
        !nft_add_rule(table, "mangle_output", [ "oifname", "lo", "return" ]) ||
        (embedded_tailscale_enabled() && (
            !nft_add_rule(table, "mangle_output", [ "meta", "l4proto", "{ tcp, udp }", "ip", "daddr", "100.64.0.0/10", "meta", "mark", "set", fakeip_mark, "accept" ]) ||
            (eff_v6_active &&
                !nft_add_rule(table, "mangle_output", [ "meta", "l4proto", "{ tcp, udp }", "ip6", "daddr", "fd7a:115c:a1e0::/48", "meta", "mark", "set", fakeip_mark, "accept" ]))
        )) ||
        (eff_fakeip_enabled && eff_v6_active && fakeip6_range != "" && (
            !nft_add_rule(table, "mangle_output", [ "ip6", "daddr", fakeip6_range, "meta", "l4proto", "tcp", "meta", "mark", "set", fakeip_mark, "counter" ]) ||
            !nft_add_rule(table, "mangle_output", [ "ip6", "daddr", fakeip6_range, "meta", "l4proto", "udp", "meta", "mark", "set", fakeip_mark, "counter" ])
        )) ||
        !nft_add_rule(table, "mangle_output", [ "ip", "daddr", "@" + as_string(localv4_set), "return" ]) ||
        !nft_add_rule(table, "mangle_output", (eff_fakeip_enabled && fakeip6_range != "")
            ? [ "ip6", "daddr", "!=", fakeip6_range, "ip6", "daddr", "@" + as_string(localv6_set), "return" ]
            : [ "ip6", "daddr", "@" + as_string(localv6_set), "return" ]) ||
        (fptn_state.active && (
            (length(fptn_state.v4) > 0 && !nft_add_rule(table, "mangle_output", [ "ip", "daddr", "@tachyon_fptn_servers", "counter", "return" ])) ||
            (length(fptn_state.v6) > 0 && !nft_add_rule(table, "mangle_output", [ "ip6", "daddr", "@tachyon_fptn_servers6", "counter", "return" ]))
        )) ||
        // Keep tailscaled's transport out of proxy/block IP lists, including
        // when the standalone service starts after this table was built.
        // FakeIP destinations still need the core to resolve their mapping.
        !nft_add_rule(table, "mangle_output", [ "ip", "daddr", "!=", fakeip_range, "meta", "mark", "&", TAILSCALE_DAEMON_BYPASS_MARK, "!=", "0", "counter", "return" ]) ||
        !nft_add_rule(table, "mangle_output", [ "ip6", "daddr", "!=", fakeip6_range, "meta", "mark", "&", TAILSCALE_DAEMON_BYPASS_MARK, "!=", "0", "counter", "return" ]) ||
        !nft_add_rule(table, "mangle_output", [ "jump", "priority_output_rules" ]))
        return false;

    // Unknown web destinations normally bypass tachyon-core entirely. Smart Detect
    // needs their progress counters, while the existing route.final stays Direct.
    // Keep this after exclusions, local/Tailscale bypass and priority rules, and
    // never intercept router output (including the independent Direct probes).
    if (bool_option(base_settings, "smart_detect", false) &&
        option(base_settings, "smart_detect_mode", "default") == "plus") {
        if (!nft_add_rule(table, "mangle", [ "iifname", "@" + as_string(interface_set), "ip", "daddr", "!=", "@" + as_string(localv4_set), "meta", "mark", "0", "tcp", "dport", "{ 80, 443 }", "meta", "mark", "set", fakeip_mark, "counter", "comment", "\"tachyon-smart-detect\"" ]))
            return false;
        if (eff_v6_active) {
            if (!nft_add_rule(table, "mangle", [ "iifname", "@" + as_string(interface_set), "ip6", "daddr", "!=", "@" + as_string(localv6_set), "meta", "mark", "0", "tcp", "dport", "{ 80, 443 }", "meta", "mark", "set", fakeip_mark, "counter", "comment", "\"tachyon-smart-detect\"" ]))
                return false;
        }
    }

    if (is_lite_mode) {
        if (!nft_add_rule(table, "mangle", [ "meta", "mark", "&", fakeip_mark, "==", fakeip_mark, "ct", "mark", "set", CT_LITE_PROXY_MARK, "comment", "\"tachyon-lite-mark-proxy\"" ]) ||
            !nft_add_rule(table, "mangle", [ "iifname", "@" + as_string(interface_set), "meta", "mark", "0", "ct", "state", "{ new, established }", "ct", "mark", "set", CT_LITE_DIRECT_MARK, "comment", "\"tachyon-lite-mark-direct\"" ]))
            return false;
    }

    if (tailscale_bypass_active()) {
        // The initial route may already point to a Tailscale exit node.
        // FakeIP must still be marked and rerouted to the local TPROXY table.
        if (!nft_add_rule(table, "mangle_output", [ "ip", "daddr", "!=", fakeip_range, "meta", "mark", "&", TAILSCALE_TUNNEL_BYPASS_MARK_MASK, "!=", "0", "return" ]) ||
            !nft_add_rule(table, "mangle_output", [ "ip6", "daddr", "!=", fakeip6_range, "meta", "mark", "&", TAILSCALE_TUNNEL_BYPASS_MARK_MASK, "!=", "0", "return" ]) ||
            !nft_add_rule(table, "mangle_output", [ "oifname", "tailscale0", "ip", "daddr", "!=", fakeip_range, "return" ]) ||
            !nft_add_rule(table, "mangle_output", [ "oifname", "tailscale0", "ip6", "daddr", "!=", fakeip6_range, "return" ]) ||
            !nft_add_rule(table, "mangle_output", [ "ip", "daddr", "100.64.0.0/10", "return" ]) ||
            !nft_add_rule(table, "mangle_output", [ "ip6", "daddr", "fd7a:115c:a1e0::/48", "return" ]))
            return false;
    }

    if (!nft_add_rule(table, "mangle_output", [ "jump", "output_tproxy6" ]))
        return false;

    if (eff_webrtc) {
        if (!nft_add_rule(table, "mangle_output", [ "meta", "nfproto", "ipv6", "oifname", "!=", "lo", "jump", "webrtc_guard" ]))
            return false;
    }

    if (eff_leak_guard) {
        if (length(whitespace_values(source_interfaces)) > 0) {
            if (!nft_add_rule(table, "mangle_output", [ "meta", "nfproto", "ipv6", "oifname", "@" + as_string(interface_set), "return" ]))
                return false;
        }
        if (!nft_add_rule(table, "mangle_output", [ "meta", "nfproto", "ipv6", "oifname", "!=", "lo", "meta", "mark", "set", "meta", "mark", "&", fakeip_clear_mask, "counter", "reject", "with", "icmpx", "type", "admin-prohibited", "comment", "\"tachyon-ipv6-leak-guard\"" ]))
            return false;
    }

    if (!nft_create_chain(table, "mangle_forward", "{ type filter hook forward priority -150; policy accept; }") ||
        !nft_add_rule(table, "mangle_forward", [ "ct", "status", "dnat", "return" ]) ||
        !nft_add_rule(table, "mangle_forward", [ "meta", "mark", "&", "0x40000000", "==", "0x40000000", "counter", "return" ]) ||
        !nft_add_rule(table, "mangle_forward", [ "meta", "mark", "&", "0x20000000", "==", "0x20000000", "counter", "return" ]) ||
        !nft_add_rule(table, "mangle_forward", [ "jump", "guest_forward" ]) ||
        !nft_add_rule(table, "mangle_forward", [ "jump", "parental_forward" ]))
        return false;

    if (!eff_v6_active) {
        if (!nft_add_rule(table, "mangle_forward", [ "iifname", "@" + as_string(interface_set), "icmpv6", "type", "{ nd-router-solicit, nd-router-advert }", "counter", "drop", "comment", "\"tachyon-fwd-v6-ra-rs\"" ]) ||
            !nft_add_rule(table, "mangle_forward", [ "oifname", "@" + as_string(interface_set), "icmpv6", "type", "{ nd-router-solicit, nd-router-advert }", "counter", "drop", "comment", "\"tachyon-fwd-v6-ra-rs\"" ]) ||
            !nft_add_rule(table, "mangle_forward", [ "iifname", "@" + as_string(interface_set), "udp", "sport", "546", "udp", "dport", "547", "counter", "drop", "comment", "\"tachyon-fwd-v6-dhcpv6\"" ]) ||
            !nft_add_rule(table, "mangle_forward", [ "iifname", "@" + as_string(interface_set), "udp", "sport", "547", "udp", "dport", "546", "counter", "drop", "comment", "\"tachyon-fwd-v6-dhcpv6\"" ]) ||
            !nft_add_rule(table, "mangle_forward", [ "oifname", "@" + as_string(interface_set), "udp", "sport", "546", "udp", "dport", "547", "counter", "drop", "comment", "\"tachyon-fwd-v6-dhcpv6\"" ]) ||
            !nft_add_rule(table, "mangle_forward", [ "oifname", "@" + as_string(interface_set), "udp", "sport", "547", "udp", "dport", "546", "counter", "drop", "comment", "\"tachyon-fwd-v6-dhcpv6\"" ]))
            return false;
    }

    if (tailscale_bypass_active()) {
        if (!nft_add_rule(table, "mangle_forward", [ "meta", "mark", "&", TAILSCALE_TUNNEL_BYPASS_MARK_MASK, "!=", "0", "return" ]) ||
            (!is_tailscale_source && !nft_add_rule(table, "mangle_forward", [ "iifname", "tailscale0", "return" ])) ||
            !nft_add_rule(table, "mangle_forward", [ "oifname", "tailscale0", "return" ]) ||
            !nft_add_rule(table, "mangle_forward", [ "ip", "daddr", "100.64.0.0/10", "return" ]) ||
            !nft_add_rule(table, "mangle_forward", [ "ip6", "daddr", "fd7a:115c:a1e0::/48", "return" ]))
            return false;
    }

    if (eff_webrtc) {
        if (!nft_add_rule(table, "mangle_forward", [ "meta", "nfproto", "ipv6", "iifname", "@" + as_string(interface_set), "jump", "webrtc_guard" ]))
            return false;
    }

    if (eff_leak_guard || eff_off_strict) {
        if (!nft_add_rule(table, "mangle_forward", [ "iifname", "@" + as_string(interface_set), "icmpv6", "type", FORWARD_ICMPV6_ERROR_TYPES, "return" ]) ||
            !nft_add_rule(table, "mangle_forward", [ "meta", "nfproto", "ipv6", "oifname", "@" + as_string(interface_set), "return" ]) ||
            !nft_add_rule(table, "mangle_forward", [ "meta", "nfproto", "ipv6", "ip6", "daddr", "@" + as_string(localv6_set), "return" ]) ||
            !nft_add_rule(table, "mangle_forward", [ "meta", "nfproto", "ipv6", "meta", "mark", "&", as_string(outbound_mark), "==", as_string(outbound_mark), "return" ]) ||
            !nft_add_rule(table, "mangle_forward", [ "meta", "nfproto", "ipv6", "meta", "mark", "&", EXPLICIT_BYPASS_MARK, "==", EXPLICIT_BYPASS_MARK, "return" ]) ||
            !nft_add_rule(table, "mangle_forward", [ "meta", "nfproto", "ipv6", "meta", "mark", "0x00002022", "return" ]))
            return false;
        for (let mac in exc_mac) {
            if (!nft_add_rule(table, "mangle_forward", [ "meta", "nfproto", "ipv6", "ether", "saddr", mac, "return" ]))
                return false;
        }
        if (has_excluded6 && !nft_add_rule(table, "mangle_forward", [ "ip6", "saddr", "@tachyon_excluded6", "return" ]))
            return false;
        if (fptn_state.active && length(fptn_state.v6) > 0) {
            if (!nft_add_rule(table, "mangle_forward", [ "ip6", "daddr", "@tachyon_fptn_servers6", "return" ]))
                return false;
        }
        if (!nft_add_rule(table, "mangle_forward", [ "iifname", "@" + as_string(interface_set), "meta", "nfproto", "ipv6", "meta", "mark", "set", "meta", "mark", "&", fakeip_clear_mask, "counter", "reject", "with", "icmpx", "type", "admin-prohibited", "comment", "\"tachyon-ipv6-leak-guard\"" ]))
            return false;
    }

    if (nft_try_add_rule(table, "mangle_forward", [ "tcp", "flags", "syn", "tcp", "option", "maxseg", "size", "set", "rt", "mtu" ])) {
        nft_try_add_rule(table, "mangle_output", [ "tcp", "flags", "syn", "tcp", "option", "maxseg", "size", "set", "rt", "mtu" ]);
    } else {
        if (!nft_add_rule(table, "mangle_forward", [ "tcp", "flags", "syn", "tcp", "option", "maxseg", "size", "set", "1400" ]) ||
            !nft_add_rule(table, "mangle_output", [ "tcp", "flags", "syn", "tcp", "option", "maxseg", "size", "set", "1400" ]))
            return false;
    }

    if (arg_bool(exclude_ntp) && !nft_insert_rule(table, "mangle", [ "udp", "dport", "123", "return" ]))
        return false;

    // QoS Low-Latency Gaming & Voice Acceleration Engine
    let qos_setting = base_settings.qos_priority_engine;
    let sqm_active = sqm_service_enabled();
    let qos_enabled = (qos_setting == "1" || qos_setting != "0");

    if (qos_enabled) {
        // Voice & Discord RTC (DSCP EF 0x2e)
        nft_add_rule(table, "mangle_forward", [ "udp", "dport", "{ 5000-5020, 3478, 19302 }", "ip", "dscp", "set", "0x2e" ]);
        nft_add_rule(table, "mangle_output", [ "udp", "dport", "{ 5000-5020, 3478, 19302 }", "ip", "dscp", "set", "0x2e" ]);

        // Gaming Traffic (Steam, CS, Dota, Valorant, Apex, PUBG, Roblox) (DSCP AF41 0x22)
        nft_add_rule(table, "mangle_forward", [ "udp", "dport", "{ 3074, 7000-9000, 27000-27050, 28960 }", "ip", "dscp", "set", "0x22" ]);
        nft_add_rule(table, "mangle_output", [ "udp", "dport", "{ 3074, 7000-9000, 27000-27050, 28960 }", "ip", "dscp", "set", "0x22" ]);

        // Pure TCP ACK Acceleration (DSCP CS2) - only small packets without payload.
        // When SQM (CAKE) is active, CAKE's built-in ack-filter handles ACKs natively,
        // and setting CS2 on ACKs pollutes CAKE's Video tin (Tin 2) in diffserv4.
        if (!sqm_active) {
            nft_add_rule(table, "mangle_forward", [ "tcp", "flags", "&", "(fin|syn|rst|ack)", "==", "ack", "meta", "length", "<=", "64", "ip", "dscp", "set", "cs2" ]);
        }
    }

    return true;
}

function nft_create_runtime_base_from_uci(table, localv4_set, common_set, port_set, ip_port_set, interface_set, fakeip_mark, outbound_mark, fakeip_range, tproxy_port, localv6_set, common6_set, ip_port6_set, fakeip6_range, tproxy6_address) {
    let settings = uci_settings();
    // Fail-Closed turns the LAN DNS intercept on by default (dns_intercept_all
    // "auto"; clients with their own resolver would get real IPs past domain
    // sections) and always adds the forward leak guard.
    let fail_closed = kill_switch.veto(settings, uci_sections("section")) != "";
    let dns_intercept = kill_switch.dns_intercept_effective(settings, fail_closed);
    let eff_v6 = common.resolve_effective_ipv6_state(settings);
    let eff_fakeip4 = trim(as_string(fakeip_range || "")) || trim(option(settings, "fakeip_inet4_range", "")) || "198.18.0.0/15";
    let eff_fakeip6 = trim(as_string(fakeip6_range || "")) || trim(option(settings, "fakeip_inet6_range", "")) || "fc00::/18";
    let eff_tproxy6 = eff_v6.ipv6_active
        ? ((tproxy6_address == null || trim(as_string(tproxy6_address)) == "")
            ? as_string(runtime_constants.TPROXY_INBOUND6_ADDRESS || "::1")
            : trim(as_string(tproxy6_address)))
        : "off";

    return nft_create_runtime_base(
        table,
        localv4_set,
        common_set,
        port_set,
        ip_port_set,
        interface_set,
        option(settings, "source_network_interfaces", "br-lan"),
        fakeip_mark,
        outbound_mark,
        eff_fakeip4,
        tproxy_port,
        option(settings, "exclude_ntp", "0"),
        localv6_set,
        common6_set,
        ip_port6_set,
        eff_fakeip6,
        eff_tproxy6,
        // The DNS intercept includes the DoH block.
        bool_option(settings, "block_doh", false) || dns_intercept ? "1" : "0",
        option(settings, "disable_quic", "0"),
        dns_intercept ? "1" : "0",
        eff_v6.leak_guard_active ? "1" : "0",
        kill_switch.webrtc_protect_effective(settings, fail_closed) ? "1" : "0",
        eff_v6.fakeip_enabled ? "1" : "0",
        fail_closed ? "1" : "0"
    );
}

function nft_create_runtime_output_rules(table, localv4_set, common_set, port_set, ip_port_set, fakeip_mark, fakeip_range, localv6_set, common6_set, ip_port6_set, fakeip6_range) {
    localv6_set = default_arg(localv6_set, "localv6");
    common6_set = default_arg(common6_set, "tachyon_subnets6");
    ip_port6_set = default_arg(ip_port6_set, "tachyon_ip6_ports");
    fakeip6_range = default_arg(fakeip6_range, "fc00::/18");

    let settings = uci_settings();
    let eff_v6 = common.resolve_effective_ipv6_state(settings);
    let ok = (
        nft_add_rule(table, "mangle_output", [ "ip", "daddr", "@" + as_string(common_set), "meta", "l4proto", "tcp", "meta", "mark", "set", fakeip_mark, "counter" ]) &&
        nft_add_rule(table, "mangle_output", [ "ip", "daddr", "@" + as_string(common_set), "meta", "l4proto", "udp", "meta", "mark", "set", fakeip_mark, "counter" ]) &&
        nft_add_rule(table, "mangle_output", [ "ip", "daddr", ".", "tcp", "dport", "@" + as_string(ip_port_set), "meta", "mark", "set", fakeip_mark, "counter" ]) &&
        nft_add_rule(table, "mangle_output", [ "ip", "daddr", ".", "udp", "dport", "@" + as_string(ip_port_set), "meta", "mark", "set", fakeip_mark, "counter" ]) &&
        nft_add_rule(table, "mangle_output", [ "tcp", "dport", "@" + as_string(port_set), "meta", "mark", "set", fakeip_mark, "counter" ]) &&
        nft_add_rule(table, "mangle_output", [ "udp", "dport", "@" + as_string(port_set), "meta", "mark", "set", fakeip_mark, "counter" ])
    );
    if (!ok)
        return false;
    if (eff_v6.fakeip_enabled) {
        if (!nft_add_rule(table, "mangle_output", [ "ip", "daddr", fakeip_range, "meta", "l4proto", "tcp", "meta", "mark", "set", fakeip_mark, "counter" ]) ||
            !nft_add_rule(table, "mangle_output", [ "ip", "daddr", fakeip_range, "meta", "l4proto", "udp", "meta", "mark", "set", fakeip_mark, "counter" ]))
            return false;
    }
    if (eff_v6.ipv6_active) {
        if (!nft_add_rule(table, "mangle_output", [ "ip6", "daddr", "@" + as_string(common6_set), "meta", "l4proto", "tcp", "meta", "mark", "set", fakeip_mark, "counter" ]) ||
            !nft_add_rule(table, "mangle_output", [ "ip6", "daddr", "@" + as_string(common6_set), "meta", "l4proto", "udp", "meta", "mark", "set", fakeip_mark, "counter" ]) ||
            !nft_add_rule(table, "mangle_output", [ "ip6", "daddr", ".", "tcp", "dport", "@" + as_string(ip_port6_set), "meta", "mark", "set", fakeip_mark, "counter" ]) ||
            !nft_add_rule(table, "mangle_output", [ "ip6", "daddr", ".", "udp", "dport", "@" + as_string(ip_port6_set), "meta", "mark", "set", fakeip_mark, "counter" ]))
            return false;
        if (eff_v6.fakeip_enabled && fakeip6_range != "") {
            if (!nft_add_rule(table, "mangle_output", [ "ip6", "daddr", fakeip6_range, "meta", "l4proto", "tcp", "meta", "mark", "set", fakeip_mark, "counter" ]) ||
                !nft_add_rule(table, "mangle_output", [ "ip6", "daddr", fakeip6_range, "meta", "l4proto", "udp", "meta", "mark", "set", fakeip_mark, "counter" ]))
                return false;
        }
    }
    return true;
}

let parse_mark_number = common.parse_number;

function nft_write_chunk(chunks, chunk) {
    if (length(chunk) > 0)
        push(chunks, "" + length(chunk) + "\t" + join(",", chunk));
}

function nft_push_chunk_value(chunks, chunk, value, chunk_size) {
    push(chunk, value);
    if (length(chunk) < chunk_size)
        return chunk;

    nft_write_chunk(chunks, chunk);
    return [];
}

function nft_invalid(invalid, value, message) {
    push(invalid, as_string(value) + "\t" + message);
}

function nft_trimmed_lines(path) {
    let data = fs.readfile(path);
    if (data == null)
        exit(1);

    let result = [];
    for (let line in split(as_string(data), "\n")) {
        line = trim(replace(strip_list_comment(line), /\r/g, ""));
        if (line != "")
            push(result, line);
    }

    return result;
}

function nft_chunk_size(value) {
    value = int(value || 5000);
    return value > 0 ? value : 5000;
}

function nft_build_chunks_from_values(values, kind, ports_csv, chunk_size_text, family_filter) {
    let chunk_size = nft_chunk_size(chunk_size_text);
    let chunks = [];
    let invalid = [];
    let chunk = [];
    let ports = split(as_string(ports_csv), ",");
    family_filter = int(family_filter || 0);
    let ipv6_enabled = core_ip.ipv6_supported();
    if (family_filter == 6 && !ipv6_enabled)
        return { chunks: chunks, invalid: invalid };

    // Validate shared ports once, including for IPv6-only lists that will be
    // skipped below. An empty list has no tuples to expand or validate.
    if (kind == "ip-port-from-ip" && length(values) > 0) {
        let normalized_ports = [];
        for (let port in ports) {
            if (port == "")
                continue;
            let normalized = normalize_port_condition_value(port);
            if (normalized == null)
                nft_invalid(invalid, port, "is not a valid port or port range");
            else
                push(normalized_ports, normalized);
        }
        ports = normalized_ports;
    }

    for (let line in values) {
        if (kind == "ports") {
            let port = normalize_port_condition_value(line);
            if (port == null) {
                nft_invalid(invalid, line, "is not a valid port or port range");
                continue;
            }
            chunk = nft_push_chunk_value(chunks, chunk, port, chunk_size);
            continue;
        }

        if (kind == "ip-ports") {
            let separator = index(line, " . ");
            let last_separator = rindex(line, " . ");
            if (separator < 0 || last_separator < 0) {
                nft_invalid(invalid, line, "is not an IP/CIDR and port nft tuple");
                continue;
            }

            let ip = substr(line, 0, separator);
            let port = substr(line, last_separator + 3);
            let original_port = port;
            if (!nft_ip_or_cidr(ip)) {
                nft_invalid(invalid, ip, "is not IP or CIDR");
                continue;
            }

            port = normalize_port_condition_value(port);
            if (port == null) {
                nft_invalid(invalid, original_port, "is not a valid port or port range");
                continue;
            }

            let ip_fam = index(ip, ":") >= 0 ? 6 : 4;
            if (!ipv6_enabled && ip_fam == 6)
                continue;
            if (family_filter != 0 && ip_fam != family_filter)
                continue;

            chunk = nft_push_chunk_value(chunks, chunk, ip + " . " + port, chunk_size);
            continue;
        }

        // Skip genuine IPv6 entries before nft validation and tuple expansion.
        // A colon alone can also be an invalid IPv4 endpoint: keep such errors
        // visible so an invalid list cannot replace the previous batch.
        if (!ipv6_enabled && index(line, ":") >= 0 && core_ip.ip_family(line) == 6)
            continue;
        if (!nft_ip_or_cidr(line)) {
            nft_invalid(invalid, line, "is not IP or CIDR");
            continue;
        }

        if (family_filter != 0 && (index(line, ":") >= 0 ? 6 : 4) != family_filter)
            continue;

        if (kind == "ip-port-from-ip") {
            for (let port in ports) {
                chunk = nft_push_chunk_value(chunks, chunk, line + " . " + port, chunk_size);
            }
        }
        else if (kind == "ips") {
            chunk = nft_push_chunk_value(chunks, chunk, line, chunk_size);
        }
        else {
            exit(1);
        }
    }

    nft_write_chunk(chunks, chunk);

    return {
        chunks: chunks,
        invalid: invalid
    };
}

function nft_build_chunks(path, kind, ports_csv, chunk_size_text) {
    return nft_build_chunks_from_values(nft_trimmed_lines(path), kind, ports_csv, chunk_size_text, 0);
}

function nft_prepare_chunks(path, kind, ports_csv, chunk_size_text, chunks_path, invalid_path) {
    let prepared = nft_build_chunks(path, kind, ports_csv, chunk_size_text);

    if (!write_text_file(chunks_path, length(prepared.chunks) > 0 ? join("\n", prepared.chunks) + "\n" : ""))
        exit(1);
    if (!write_text_file(invalid_path, length(prepared.invalid) > 0 ? join("\n", prepared.invalid) + "\n" : ""))
        exit(1);
}

function nft_log_invalid_elements(invalid) {
    for (let item in invalid) {
        let separator = index(item, "\t");
        if (separator < 0)
            continue;

        let value = substr(item, 0, separator);
        let message = substr(item, separator + 1);
        if (value != "")
            log_debug("'" + value + "' " + message);
    }
}

function nft_add_chunks_to_set(table, set_name, chunks, invalid) {
    nft_log_invalid_elements(invalid);
    if (NFT_BATCH_FILE != "" && length(invalid) > 0) {
        log_warn("Refusing nft set batch update for " + as_string(set_name) + ": " + length(invalid) + " invalid element(s)");
        return false;
    }

    for (let item in chunks) {
        let separator = index(item, "\t");
        if (separator < 0)
            continue;

        let count = substr(item, 0, separator);
        let elements = substr(item, separator + 1);
        if (elements == "")
            continue;

        log_debug("Adding " + count + " elements to nft set " + set_name);
        if (!nft_add_set_elements(table, set_name, elements))
            return false;
    }

    return true;
}

function nft_add_file_chunks_to_set(path, table, set_name, kind, ports_csv, chunk_size_text, family_filter) {
    let prepared = nft_build_chunks_from_values(nft_trimmed_lines(path), kind, ports_csv, chunk_size_text, family_filter);
    return nft_add_chunks_to_set(table, set_name, prepared.chunks, prepared.invalid);
}

function nft_add_csv_chunks_to_set(csv, table, set_name, kind, ports_csv, chunk_size_text, family_filter) {
    let prepared = nft_build_chunks_from_values(nft_csv_values(csv), kind, ports_csv, chunk_size_text, family_filter);
    return nft_add_chunks_to_set(table, set_name, prepared.chunks, prepared.invalid);
}

function nft_add_values_to_family_sets(values, table, ipv4_set, ipv6_set, kind, ports_csv, chunk_size_text) {
    let prep4 = nft_build_chunks_from_values(values, kind, ports_csv, chunk_size_text, 4);
    let ok4 = nft_add_chunks_to_set(table, ipv4_set, prep4.chunks, prep4.invalid);
    if (!ok4 || !core_ip.ipv6_supported())
        return ok4;
    let v6_values = values;
    if (length(prep4.invalid) == 0 && kind != "ports") {
        v6_values = [];
        for (let line in values)
            if (index(line, ":") >= 0)
                push(v6_values, line);
    }
    let prep6 = nft_build_chunks_from_values(v6_values, kind, ports_csv, chunk_size_text, 6);
    let ok6 = nft_add_chunks_to_set(table, ipv6_set, prep6.chunks, prep6.invalid);
    return ok4 && ok6;
}

function nft_cached_values_to_family_sets(cache_id, values, table, ipv4_set, ipv6_set, kind, ports_csv, chunk_size_text) {
    let key4 = cache_id != "" ? (cache_id + "\t4\t" + as_string(kind) + "\t" + as_string(ports_csv) + "\t" + as_string(chunk_size_text)) : "";
    let prep4 = (key4 != "" && _file_chunks_cache[key4] != null)
        ? _file_chunks_cache[key4]
        : nft_build_chunks_from_values(values, kind, ports_csv, chunk_size_text, 4);
    if (key4 != "" && _file_chunks_cache[key4] == null)
        _file_chunks_cache[key4] = prep4;
    let ok4 = nft_add_chunks_to_set(table, ipv4_set, prep4.chunks, prep4.invalid);
    if (!ok4 || !core_ip.ipv6_supported())
        return ok4;
    let key6 = cache_id != "" ? (cache_id + "\t6\t" + as_string(kind) + "\t" + as_string(ports_csv) + "\t" + as_string(chunk_size_text)) : "";
    let prep6 = (key6 != "" && _file_chunks_cache[key6] != null) ? _file_chunks_cache[key6] : null;
    if (prep6 == null) {
        let v6_values = values;
        if (length(prep4.invalid) == 0 && kind != "ports") {
            v6_values = [];
            for (let line in values)
                if (index(line, ":") >= 0)
                    push(v6_values, line);
        }
        prep6 = nft_build_chunks_from_values(v6_values, kind, ports_csv, chunk_size_text, 6);
        if (key6 != "")
            _file_chunks_cache[key6] = prep6;
    }
    let ok6 = nft_add_chunks_to_set(table, ipv6_set, prep6.chunks, prep6.invalid);
    return ok4 && ok6;
}

function nft_add_file_chunks_to_family_sets(path, table, ipv4_set, ipv6_set, kind, ports_csv, chunk_size_text) {
    let st = fs.stat(as_string(path));
    let cid = st != null ? ("file:" + as_string(path) + ":" + as_string(st.size) + ":" + as_string(st.mtime)) : "";
    let lines_key = cid != "" ? ("lines:" + cid) : "";
    let lines = (lines_key != "" && _file_chunks_cache[lines_key] != null)
        ? _file_chunks_cache[lines_key]
        : nft_trimmed_lines(path);
    if (lines_key != "" && _file_chunks_cache[lines_key] == null)
        _file_chunks_cache[lines_key] = lines;
    return nft_cached_values_to_family_sets(cid, lines, table, ipv4_set, ipv6_set, kind, ports_csv, chunk_size_text);
}

function nft_add_csv_chunks_to_family_sets(csv, table, ipv4_set, ipv6_set, kind, ports_csv, chunk_size_text) {
    return nft_add_values_to_family_sets(nft_csv_values(csv), table, ipv4_set, ipv6_set, kind, ports_csv, chunk_size_text);
}

function nft_community_subnet_lines(path, service, filter_mode) {
    let svc = as_string(service);
    let mode_key = filter_mode == null ? "exclude_cloudflare" : as_string(filter_mode);
    let st = as_string(path) != "" ? fs.stat(as_string(path)) : null;
    let ckey = (st != null ? (as_string(path) + ":" + as_string(st.size) + ":" + as_string(st.mtime)) : ("missing:" + as_string(path))) +
        "\t" + svc + "\t" + mode_key;
    if (_community_subnet_file_cache[ckey] != null)
        return _community_subnet_file_cache[ckey];

    let data = as_string(path) != "" ? fs.readfile(path) : null;
    if (data == null) {
        let fallback_res = [];
        if (svc == "discord") {
            if (filter_mode == "only_cloudflare")
                fallback_res = core_ip.DEFAULT_DISCORD_VOICE_SUBNETS || [ "104.16.0.0/12", "162.158.0.0/15", "172.64.0.0/13", "2606:4700::/32" ];
            else if (filter_mode == "exclude_cloudflare" || filter_mode == null)
                fallback_res = core_ip.DISCORD_DEDICATED_SUBNETS || [ "162.159.128.0/20" ];
        } else if (svc == "telegram") {
            for (let c in (core_ip.DEFAULT_TELEGRAM_SUBNETS || [])) push(fallback_res, c);
            for (let c in (core_ip.DEFAULT_TELEGRAM_SUBNETS6 || [])) push(fallback_res, c);
        }
        _community_subnet_file_cache[ckey] = fallback_res;
        return fallback_res;
    }

    if (svc == "discord" && st != null) {
        let base_prefix = as_string(path) + ":" + as_string(st.size) + ":" + as_string(st.mtime) + "\tdiscord\t";
        let non_cf = [];
        let only_cf = [];
        let all_lines = [];
        for (let line in split(as_string(data), "\n")) {
            line = trim(replace(as_string(line), /\r/g, ""));
            if (line == "" || substr(line, 0, 1) == "#")
                continue;
            push(all_lines, line);
            if (core_ip.is_cloudflare_shared_cidr(line))
                push(only_cf, line);
            else
                push(non_cf, line);
        }
        if (length(only_cf) == 0)
            only_cf = core_ip.DEFAULT_DISCORD_VOICE_SUBNETS || [ "104.16.0.0/12", "162.158.0.0/15", "172.64.0.0/13", "2606:4700::/32" ];
        if (length(non_cf) == 0)
            non_cf = core_ip.DISCORD_DEDICATED_SUBNETS || [ "162.159.128.0/20" ];
        _community_subnet_file_cache[base_prefix + "only_cloudflare"] = only_cf;
        _community_subnet_file_cache[base_prefix + "exclude_cloudflare"] = non_cf;
        _community_subnet_file_cache[base_prefix + "all"] = all_lines;
        if (filter_mode == "only_cloudflare")
            return only_cf;
        if (filter_mode == "exclude_cloudflare" || filter_mode == null)
            return non_cf;
        return all_lines;
    }

    let result = [];
    for (let line in split(as_string(data), "\n")) {
        line = trim(replace(as_string(line), /\r/g, ""));
        if (line == "" || substr(line, 0, 1) == "#")
            continue;
        let is_cf = core_ip.is_cloudflare_shared_cidr(line);
        if (filter_mode == "only_cloudflare") {
            if (svc == "discord" && is_cf)
                push(result, line);
        } else if (filter_mode == "exclude_cloudflare" || filter_mode == null) {
            if (svc == "discord" && is_cf)
                continue;
            push(result, line);
        } else {
            push(result, line);
        }
    }

    if (svc == "discord") {
        if (filter_mode == "only_cloudflare" && length(result) == 0)
            result = core_ip.DEFAULT_DISCORD_VOICE_SUBNETS || [ "104.16.0.0/12", "162.158.0.0/15", "172.64.0.0/13", "2606:4700::/32" ];
        else if ((filter_mode == "exclude_cloudflare" || filter_mode == null) && length(result) == 0)
            result = core_ip.DISCORD_DEDICATED_SUBNETS || [ "162.159.128.0/20" ];
    } else if (svc == "telegram" && length(result) == 0) {
        let res = [];
        for (let c in (core_ip.DEFAULT_TELEGRAM_SUBNETS || [])) push(res, c);
        for (let c in (core_ip.DEFAULT_TELEGRAM_SUBNETS6 || [])) push(res, c);
        result = res;
    }

    _community_subnet_file_cache[ckey] = result;
    return result;
}

function nft_add_values_to_section_port_sets(values, table, sets, ports_csv, chunk_size_text) {
    return nft_add_values_to_family_sets(values, table, sets.ip_ports, sets.ip6_ports, "ip-port-from-ip", ports_csv, chunk_size_text) &&
        nft_add_values_to_family_sets(values, table, sets.udp_ip_ports, sets.udp_ip6_ports, "ip-port-from-ip", ports_csv, chunk_size_text);
}

function nft_add_community_subnet_file_to_family_sets(path, table, ipv4_set, ipv6_set, service, chunk_size_text, ip_ports_v4, ip_ports_v6, udp_ports_v4, udp_ports_v6) {
    let st = as_string(path) != "" ? fs.stat(as_string(path)) : null;
    let base_cid = st != null ? ("comm:" + as_string(path) + ":" + as_string(st.size) + ":" + as_string(st.mtime) + ":" + as_string(service)) : "";
    let non_cf = nft_community_subnet_lines(path, service, "exclude_cloudflare");
    let ok = true;
    if (length(non_cf) > 0)
        ok = nft_cached_values_to_family_sets(base_cid != "" ? (base_cid + ":noncf") : "", non_cf, table, ipv4_set, ipv6_set, "ips", "", chunk_size_text);

    if (as_string(service) == "discord" && udp_ports_v4) {
        let cf = nft_community_subnet_lines(path, service, "only_cloudflare");
        if (length(cf) > 0) {
            let voice_ports = core_ip.DISCORD_VOICE_PORTS_NFT || "5000-5020, 3478, 19294-19344, 50000-65535";
            let cf_ok = nft_cached_values_to_family_sets(base_cid != "" ? (base_cid + ":cf") : "", cf, table, udp_ports_v4, udp_ports_v6, "ip-port-from-ip", voice_ports, chunk_size_text);
            ok = ok && cf_ok;
        }
    }

    // Same Cloudflare subnets, TCP side: media on the alternate edge ports. The
    // ip_port sets were already passed in and only the UDP branch used them, so
    // the section carried voice and dropped media. Protocol-specific on purpose -
    // voice is UDP, media is TCP, and merging them puts TCP ports in a UDP set.
    if (as_string(service) == "discord" && ip_ports_v4) {
        let cf = nft_community_subnet_lines(path, service, "only_cloudflare");
        if (length(cf) > 0) {
            let media_ports = core_ip.DISCORD_MEDIA_PORTS_NFT || "2053, 2083, 2087, 2096, 8443";
            let cf_media = nft_cached_values_to_family_sets(base_cid != "" ? (base_cid + ":cf") : "", cf, table, ip_ports_v4, ip_ports_v6, "ip-port-from-ip", media_ports, chunk_size_text);
            ok = ok && cf_media;
        }
    }

    return ok;
}

function nft_add_inline_ip_cidr_matchers(csv, ports_csv, table, common_set, ip_port_set, chunk_size_text, common6_set, ip_port6_set, udp_ip_port_set, udp_ip_port6_set) {
    if (as_string(csv) == "")
        return true;

    if (as_string(ports_csv) != "") {
        let ok = nft_add_csv_chunks_to_family_sets(csv, table, ip_port_set, default_arg(ip_port6_set, "tachyon_ip6_ports"), "ip-port-from-ip", ports_csv, chunk_size_text);
        if (ok && as_string(udp_ip_port_set) != "")
            ok = nft_add_csv_chunks_to_family_sets(csv, table, udp_ip_port_set, default_arg(udp_ip_port6_set, ip_port6_set), "ip-port-from-ip", ports_csv, chunk_size_text);
        return ok;
    }

    return nft_add_csv_chunks_to_family_sets(csv, table, common_set, default_arg(common6_set, "tachyon_subnets6"), "ips", "", chunk_size_text);
}

function nft_insert_fully_routed_ip_rules(source_ip, table, interface_set, localv4_set, localv6_set, mark) {
    let family = core_ip.ip_family(source_ip);
    let ip_key = family == 6 ? "ip6" : "ip";
    let local_set = family == 6 ? default_arg(localv6_set, "localv6") : localv4_set;
    let is_bypass = as_string(mark) == "bypass";
    let is_block = as_string(mark) == "block";
    let lite = lite_mode_enabled(null);
    let tcp_verdict_args = is_bypass
        ? (lite ? [ "ct", "mark", "set", CT_LITE_DIRECT_MARK, "counter", "return" ] : [ "counter", "return" ])
        : (is_block
            ? [ "counter", "reject", "with", "tcp", "reset" ]
            : (lite
                ? [ "meta", "mark", "set", mark, "ct", "mark", "set", CT_LITE_PROXY_MARK, "counter" ]
                : [ "meta", "mark", "set", mark, "counter" ]));
    let udp_verdict_args = is_block ? [ "counter", "reject" ] : tcp_verdict_args;

    if (family == 0) {
        if (core_ip.valid_mac(source_ip)) {
            let mac = lc(replace(source_ip, "-", ":"));
            let localv4 = as_string(localv4_set);
            let localv6 = as_string(default_arg(localv6_set, "localv6"));
            let tcp_args = [ "nft", "insert", "rule", "inet", table, "mangle", "iifname", "@" + as_string(interface_set), "ether", "saddr", mac, "meta", "l4proto", "tcp" ];
            append_array(tcp_args, tcp_verdict_args);
            let udp_args = [ "nft", "insert", "rule", "inet", table, "mangle", "iifname", "@" + as_string(interface_set), "ether", "saddr", mac, "meta", "l4proto", "udp" ];
            append_array(udp_args, udp_verdict_args);
            let ok = run_args(tcp_args) &&
                     run_args(udp_args) &&
                     run_args([ "nft", "insert", "rule", "inet", table, "mangle", "ether", "saddr", mac, "ip", "saddr", ".", "tcp", "sport", "@tachyon_dnat_tcp_v4", "return" ]) &&
                     run_args([ "nft", "insert", "rule", "inet", table, "mangle", "ether", "saddr", mac, "ip", "saddr", ".", "udp", "sport", "@tachyon_dnat_udp_v4", "return" ]) &&
                     run_args([ "nft", "insert", "rule", "inet", table, "mangle", "ether", "saddr", mac, "ip", "daddr", "@" + localv4, "return" ]) &&
                     run_args([ "nft", "insert", "rule", "inet", table, "mangle", "ether", "saddr", mac, "ip6", "daddr", "@" + localv6, "return" ]) &&
                     (run_args_quiet([ "nft", "insert", "rule", "inet", table, "mangle", "ether", "saddr", mac, "fib", "daddr", "type", "local", "return" ]) || true) &&
                     run_args([ "nft", "insert", "rule", "inet", table, "mangle", "ether", "saddr", mac, "ct", "status", "dnat", "return" ]);
            for (let res_ip in core_ip.resolve_mac_to_ips(mac))
                nft_insert_fully_routed_ip_rules(res_ip, table, interface_set, localv4_set, localv6_set, mark);
            return ok;
        }
        return true;
    }

    let dnat_tcp_set = family == 6 ? "@tachyon_dnat_tcp_v6" : "@tachyon_dnat_tcp_v4";
    let dnat_udp_set = family == 6 ? "@tachyon_dnat_udp_v6" : "@tachyon_dnat_udp_v4";
    let tcp_rule = [ "nft", "insert", "rule", "inet", table, "mangle", "iifname", "@" + as_string(interface_set), ip_key, "saddr", source_ip, "meta", "l4proto", "tcp" ];
    append_array(tcp_rule, tcp_verdict_args);
    let udp_rule = [ "nft", "insert", "rule", "inet", table, "mangle", "iifname", "@" + as_string(interface_set), ip_key, "saddr", source_ip, "meta", "l4proto", "udp" ];
    append_array(udp_rule, udp_verdict_args);

    return (
        run_args(tcp_rule) &&
        run_args(udp_rule) &&
        run_args([ "nft", "insert", "rule", "inet", table, "mangle", ip_key, "saddr", source_ip, ip_key, "saddr", ".", "tcp", "sport", dnat_tcp_set, "return" ]) &&
        run_args([ "nft", "insert", "rule", "inet", table, "mangle", ip_key, "saddr", source_ip, ip_key, "saddr", ".", "udp", "sport", dnat_udp_set, "return" ]) &&
        run_args([ "nft", "insert", "rule", "inet", table, "mangle", ip_key, "saddr", source_ip, ip_key, "daddr", "@" + as_string(local_set), "return" ]) &&
        (run_args_quiet([ "nft", "insert", "rule", "inet", table, "mangle", ip_key, "saddr", source_ip, "fib", "daddr", "type", "local", "return" ]) || true) &&
        run_args([ "nft", "insert", "rule", "inet", table, "mangle", ip_key, "saddr", source_ip, "ct", "status", "dnat", "return" ])
    );
}

function nft_source_ip_display_value(source_ip) {
    source_ip = as_string(source_ip);
    let suffix = "/32";

    if (length(source_ip) > length(suffix) &&
        substr(source_ip, length(source_ip) - length(suffix), length(suffix)) == suffix) {
        let address = substr(source_ip, 0, length(source_ip) - length(suffix));
        if (valid_ipv4(address))
            return address;
    }

    suffix = "/128";
    if (length(source_ip) > length(suffix) &&
        substr(source_ip, length(source_ip) - length(suffix), length(suffix)) == suffix) {
        let address = substr(source_ip, 0, length(source_ip) - length(suffix));
        if (core_ip.valid_ipv6(address))
            return address;
    }

    return source_ip;
}

function nft_chain_has_source_ip(chain_text, source_ip) {
    chain_text = as_string(chain_text);
    source_ip = as_string(source_ip);

    if (core_ip.valid_mac(source_ip)) {
        let mac = lc(replace(source_ip, "-", ":"));
        return index(chain_text, "ether saddr " + mac) >= 0;
    }

    let ip_key = core_ip.ip_family(source_ip) == 6 ? "ip6" : "ip";

    if (index(chain_text, ip_key + " saddr " + source_ip) >= 0)
        return true;

    let display_source_ip = nft_source_ip_display_value(source_ip);
    return display_source_ip != source_ip && index(chain_text, ip_key + " saddr " + display_source_ip) >= 0;
}

function nft_ensure_fully_routed_ip_rules_from_chain(source_ip, table, interface_set, localv4_set, localv6_set, mark, chain_text, inserted) {
    source_ip = as_string(source_ip);
    if (source_ip == "")
        return true;

    if (inserted[source_ip] || nft_chain_has_source_ip(chain_text, source_ip))
        return true;

    if (!nft_insert_fully_routed_ip_rules(source_ip, table, interface_set, localv4_set, localv6_set, mark))
        return false;

    inserted[source_ip] = true;
    return true;
}

function normalized_fields(line) {
    line = trim(replace(as_string(line), /\r/g, ""));
    line = replace(line, /[[:space:]]+/g, " ");
    return line == "" ? [] : split(line, " ");
}

function rule_line_has_lookup_table(fields, table) {
    table = as_string(table);

    for (let i = 0; i + 1 < length(fields); i++)
        if (fields[i] == "lookup" && fields[i + 1] == table)
            return true;

    return false;
}

function rule_line_has_fwmark(fields, expected_mark) {
    for (let i = 0; i + 1 < length(fields); i++) {
        if (fields[i] != "fwmark")
            continue;

        let parts = split(fields[i + 1], "/");
        if (length(parts) != 2)
            continue;

        if (parse_mark_number(parts[0]) == expected_mark && parse_mark_number(parts[1]) == expected_mark)
            return true;
    }

    return false;
}

function has_tproxy_marking_rule_text(rule_list, table, mark) {
    let expected_mark = parse_mark_number(mark);
    let has_lookup = false;
    let has_fwmark = false;

    if (expected_mark == null)
        return false;

    for (let line in split(rule_list, "\n")) {
        let fields = normalized_fields(line);
        if (length(fields) == 0)
            continue;

        if (!has_lookup && rule_line_has_lookup_table(fields, table))
            has_lookup = true;
        if (!has_fwmark && rule_line_has_fwmark(fields, expected_mark))
            has_fwmark = true;

        if (has_lookup && has_fwmark)
            return true;
    }

    return false;
}

function has_local_default_route_text(route_list, family) {
    family = int(family || 4);

    for (let line in split(as_string(route_list), "\n")) {
        line = trim(replace(as_string(line), /\r/g, ""));
        line = replace(line, /[[:space:]]+/g, " ");
        if (family == 4 && index(line, "local default dev lo scope host") >= 0)
            return true;
        if (family == 6 && (index(line, "local ::") >= 0 || index(line, "local default") >= 0) && index(line, " dev lo") >= 0)
            return true;
    }

    return false;
}

function rt_table_has_entry(text, table_id, table_name) {
    table_id = as_string(table_id);
    table_name = as_string(table_name);

    for (let line in split(as_string(text), "\n")) {
        let fields = normalized_fields(line);
        if (length(fields) >= 2 && fields[0] == table_id && fields[1] == table_name)
            return true;
    }

    return false;
}

function ensure_rt_table_entry(path, table_id, table_name) {
    let data = fs.readfile(path);
    if (data != null && rt_table_has_entry(data, table_id, table_name))
        return true;

    data = data == null ? "" : as_string(data);
    let out = [];
    for (let line in split(data, "\n")) {
        let fields = normalized_fields(line);
        if (length(fields) >= 2 && fields[0] == as_string(table_id))
            continue;
        push(out, line);
    }
    
    while (length(out) > 0 && out[length(out) - 1] == "")
        pop(out);

    push(out, as_string(table_id) + " " + as_string(table_name));
    let content = join("\n", out) + "\n";
    if (common.content_unchanged(path, content))
        return true;
    return write_text_file(path, content);
}

function tproxy_route4_present(table) {
    return has_local_default_route_text(command_output_quiet_from_args([ "ip", "route", "list", "table", table ]), 4);
}

function tproxy_route6_present(table) {
    return has_local_default_route_text(command_output_quiet_from_args([ "ip", "-6", "route", "list", "table", table ]), 6);
}

function tproxy_route_present(table) {
    let ok = tproxy_route4_present(table);
    let eff_v6 = common.resolve_effective_ipv6_state(uci_settings());
    if (ok && eff_v6.ipv6_active && core_ip.ipv6_supported())
        ok = tproxy_route6_present(table);
    return ok;
}

function tproxy_marking_rule4_present(table, mark) {
    return has_tproxy_marking_rule_text(command_output_from_args([ "ip", "-4", "rule", "list" ]), table, mark);
}

function tproxy_marking_rule6_present(table, mark) {
    return has_tproxy_marking_rule_text(command_output_from_args([ "ip", "-6", "rule", "list" ]), table, mark);
}

function tproxy_marking_rule_present(table, mark) {
    let ok = tproxy_marking_rule4_present(table, mark);
    let eff_v6 = common.resolve_effective_ipv6_state(uci_settings());
    if (ok && eff_v6.ipv6_active && core_ip.ipv6_supported())
        ok = tproxy_marking_rule6_present(table, mark);
    return ok;
}

function tproxy_route_rule_present(table, mark) {
    return tproxy_route_present(table) && tproxy_marking_rule_present(table, mark);
}

function fw4_chain_has_dport(chain_text, proto, port) {
    let p = as_string(port);
    if (p == "")
        return true;
    let prefix = as_string(proto) + " dport ";
    for (let line in split(as_string(chain_text), "\n")) {
        let idx = index(line, prefix);
        if (idx < 0)
            continue;
        let rest = trim(substr(line, idx + length(prefix)));
        if (substr(rest, 0, 1) == "{") {
            let close = index(rest, "}");
            if (close > 1) {
                for (let tok in split(substr(rest, 1, close - 1), ",")) {
                    if (trim(tok) == p)
                        return true;
                }
            }
        } else {
            let sp = index(rest, " ");
            let tok = sp >= 0 ? substr(rest, 0, sp) : rest;
            if (trim(tok) == p)
                return true;
        }
    }
    return false;
}

function sync_server_firewall_uci_rules() {
    _server_firewall_synced_in_proc = true;
    let servers = uci_sections("server");
    let active_rule_names = {};
    let changed = false;

    let fw_rules = uci_core.section_objects("firewall", "rule");
    let fw_rule_by_name = {};
    if (type(fw_rules) == "array") {
        for (let r in fw_rules) {
            if (type(r) != "object")
                continue;
            let rn = as_string(r[".name"] || "");
            if (rn != "")
                fw_rule_by_name[rn] = r;
        }
    }

    if (servers) {
        for (let s in servers) {
            let section_name = as_string(s[".name"] || "");
            if (section_name == "")
                continue;

            let enabled = as_string(s["enabled"] ?? "1");
            if (enabled == "0" || enabled == "false")
                continue;

            let open_port = as_string(s["open_firewall_port"] ?? "1");
            if (open_port == "0" || open_port == "false")
                continue;

            let extracted = extract_server_port_specs(s);
            if (length(extracted.ports) == 0)
                continue;
            let proto = extracted.proto;

            let safe_name = replace(section_name, /[^A-Za-z0-9_]/g, "_");
            let rule_name = "tachyon_srv_" + safe_name;
            active_rule_names[rule_name] = true;

            let rule_proto = (proto == "awg" || proto == "wireguard" || proto == "hysteria2" || proto == "tuic" || proto == "masque") ? "udp" : "tcp udp";
            let port_str = join(" ", extracted.ports);

            let existing_rule = object_or_empty(fw_rule_by_name[rule_name]);
            let current_target = option(existing_rule, "target", "");
            let current_port = option(existing_rule, "dest_port", "");
            let current_proto = option(existing_rule, "proto", "");
            let current_enabled = option(existing_rule, "enabled", "");

            if (current_target != "ACCEPT" || current_port != port_str || current_proto != rule_proto || current_enabled != "1") {
                uci_core.set_section("firewall." + rule_name, "rule");
                uci_core.set("firewall." + rule_name + ".name", "Tachyon server " + section_name);
                uci_core.set("firewall." + rule_name + ".src", "wan");
                uci_core.set("firewall." + rule_name + ".dest_port", port_str);
                uci_core.set("firewall." + rule_name + ".proto", rule_proto);
                uci_core.set("firewall." + rule_name + ".target", "ACCEPT");
                uci_core.set("firewall." + rule_name + ".enabled", "1");
                changed = true;
            }
        }
    }

    if (type(fw_rules) == "array") {
        for (let r in fw_rules) {
            let r_name = as_string(r[".name"] || "");
            if (substr(r_name, 0, 12) == "tachyon_srv_" && !active_rule_names[r_name]) {
                uci_core.delete("firewall." + r_name);
                changed = true;
            }
        }
    }

    let settings = uci_settings();
    let mode = lc(trim(as_string(option(settings, "proxy_mode", "tproxy"))));
    let tun_if = trim(as_string(option(settings, "tun_interface", runtime_constants.TUN_INTERFACE)));
    if (tun_if == "")
        tun_if = runtime_constants.TUN_INTERFACE;
    let tun_zone = runtime_constants.TUN_FIREWALL_ZONE;
    if (mode == "tun") {
        let existing_tun = object_or_empty(uci_core.get_all("firewall", "tachyon_tun"));
        if (option(existing_tun, "name", "") != tun_zone ||
            option(existing_tun, "device", "") != tun_if ||
            option(existing_tun, "input", "") != "ACCEPT" ||
            option(existing_tun, "output", "") != "ACCEPT" ||
            option(existing_tun, "forward", "") != "ACCEPT") {
            uci_core.set_section("firewall.tachyon_tun", "zone");
            uci_core.set("firewall.tachyon_tun.name", tun_zone);
            uci_core.set("firewall.tachyon_tun.device", tun_if);
            uci_core.set("firewall.tachyon_tun.input", "ACCEPT");
            uci_core.set("firewall.tachyon_tun.output", "ACCEPT");
            uci_core.set("firewall.tachyon_tun.forward", "ACCEPT");
            uci_core.set("firewall.tachyon_tun.masq", "1");
            uci_core.set("firewall.tachyon_tun.mtu_fix", "1");
            changed = true;
        }
        let existing_fwd = object_or_empty(uci_core.get_all("firewall", "tachyon_lan_tun"));
        if (option(existing_fwd, "src", "") != "lan" ||
            option(existing_fwd, "dest", "") != tun_zone) {
            uci_core.set_section("firewall.tachyon_lan_tun", "forwarding");
            uci_core.set("firewall.tachyon_lan_tun.src", "lan");
            uci_core.set("firewall.tachyon_lan_tun.dest", tun_zone);
            changed = true;
        }
    } else {
        if (uci_core.exists("firewall.tachyon_tun")) {
            uci_core.delete("firewall.tachyon_tun");
            changed = true;
        }
        if (uci_core.exists("firewall.tachyon_lan_tun")) {
            uci_core.delete("firewall.tachyon_lan_tun");
            changed = true;
        }
    }

    let srv_ports = collect_server_firewall_ports();
    let fw4_include_dir = "/usr/share/nftables.d/chain-pre/input";
    let fw4_include_file = fw4_include_dir + "/10-tachyon-servers.nft";
    let include_changed = false;
    if (fs.stat("/usr/share/nftables.d") != null) {
        fs.mkdir("/usr/share/nftables.d/chain-pre");
        fs.mkdir(fw4_include_dir);
        let nft_content = "";
        if (length(srv_ports.tcp) > 0) {
            let ports_str = length(srv_ports.tcp) == 1 ? as_string(srv_ports.tcp[0]) : "{ " + join(", ", srv_ports.tcp) + " }";
            nft_content += sprintf("tcp dport %s accept comment \"Allow Tachyon server inbound TCP\"\n", ports_str);
        }
        if (length(srv_ports.udp) > 0) {
            let ports_str = length(srv_ports.udp) == 1 ? as_string(srv_ports.udp[0]) : "{ " + join(", ", srv_ports.udp) + " }";
            nft_content += sprintf("udp dport %s accept comment \"Allow Tachyon server inbound UDP\"\n", ports_str);
        }
        if (nft_content != "") {
            if (!common.content_unchanged(fw4_include_file, nft_content)) {
                write_text_file(fw4_include_file, nft_content);
                include_changed = true;
            }
        } else if (fs.stat(fw4_include_file) != null) {
            unlink_file(fw4_include_file);
            include_changed = true;
        }
    }

    if (changed) {
        uci_core.commit("firewall");
    }
    if (changed || include_changed) {
        run_args_quiet([ "/etc/init.d/firewall", "reload" ]);
    }

    let fw4_input_out = command_output_quiet_from_args([ "nft", "list", "chain", "inet", "fw4", "input" ]);
    if (fw4_input_out != "") {
        for (let p in srv_ports.tcp) {
            if (!fw4_chain_has_dport(fw4_input_out, "tcp", p))
                run_args_quiet([ "nft", "insert", "rule", "inet", "fw4", "input", "tcp", "dport", as_string(p), "accept", "comment", "\"Allow Tachyon server inbound TCP\"" ]);
        }
        for (let p in srv_ports.udp) {
            if (!fw4_chain_has_dport(fw4_input_out, "udp", p))
                run_args_quiet([ "nft", "insert", "rule", "inet", "fw4", "input", "udp", "dport", as_string(p), "accept", "comment", "\"Allow Tachyon server inbound UDP\"" ]);
        }
        if (mode == "tun" && index(fw4_input_out, "iifname \"" + tun_if + "\"") < 0) {
            run_args_quiet([ "nft", "insert", "rule", "inet", "fw4", "input", "iifname", tun_if, "accept", "comment", "\"Allow Tachyon TUN input\"" ]);
        }
    }
    if (mode == "tun") {
        let fw4_fwd_out = command_output_quiet_from_args([ "nft", "list", "chain", "inet", "fw4", "forward" ]);
        if (fw4_fwd_out != "") {
            if (index(fw4_fwd_out, "oifname \"" + tun_if + "\"") < 0)
                run_args_quiet([ "nft", "insert", "rule", "inet", "fw4", "forward", "oifname", tun_if, "accept", "comment", "\"Allow Tachyon TUN forward\"" ]);
            if (index(fw4_fwd_out, "iifname \"" + tun_if + "\"") < 0)
                run_args_quiet([ "nft", "insert", "rule", "inet", "fw4", "forward", "iifname", tun_if, "accept", "comment", "\"Allow Tachyon TUN forward\"" ]);
        }
    }
}

function cleanup_tproxy_route_rule(table, mark) {
    if (tproxy_marking_rule4_present(table, mark)) {
        run_args_quiet([ "ip", "-4", "rule", "del", "fwmark", as_string(mark) + "/" + as_string(mark), "table", table, "priority", "105" ]);
        run_args_quiet([ "ip", "-4", "rule", "del", "fwmark", as_string(mark) + "/" + as_string(mark), "table", table ]);
    }
    if (tproxy_marking_rule6_present(table, mark)) {
        run_args_quiet([ "ip", "-6", "rule", "del", "fwmark", as_string(mark) + "/" + as_string(mark), "table", table, "priority", "105" ]);
        run_args_quiet([ "ip", "-6", "rule", "del", "fwmark", as_string(mark) + "/" + as_string(mark), "table", table ]);
    }
    if (tproxy_route6_present(table)) {
        run_args_quiet([ "ip", "-6", "route", "flush", "table", table ]);
    }
    return true;
}

function ensure_tproxy_route_rule(table, mark, rt_tables_path) {
    rt_tables_path = as_string(rt_tables_path || "/etc/iproute2/rt_tables");

    if (!ensure_rt_table_entry(rt_tables_path, "105", table)) {
        log_warn("Failed to update route table registry. TPROXY routing may not work correctly.");
        return false;
    }

    if (!tproxy_route4_present(table)) {
        log_debug("Added IPv4 TPROXY route");
        if (!run_args([ "ip", "route", "add", "local", "0.0.0.0/0", "dev", "lo", "table", table ]) && !tproxy_route4_present(table)) {
            log_warn("Failed to add IPv4 route for tproxy. IPv4 TPROXY interception will not work.");
            return false;
        }
    }
    else {
        log_debug("IPv4 TPROXY route already exists");
    }

    if (!tproxy_marking_rule4_present(table, mark)) {
        log_debug("Creating IPv4 TPROXY marking rule");
        if (!run_args([ "ip", "-4", "rule", "add", "fwmark", as_string(mark) + "/" + as_string(mark), "table", table, "priority", "105" ]) && !tproxy_marking_rule4_present(table, mark)) {
            log_warn("Failed to create IPv4 marking rule. IPv4 TPROXY interception will not work.");
            return false;
        }
    }
    else {
        log_debug("IPv4 TPROXY marking rule already exists");
    }

    let eff_v6 = common.resolve_effective_ipv6_state(uci_settings());
    if (eff_v6.ipv6_active && core_ip.ipv6_supported()) {
        if (!tproxy_route6_present(table)) {
            log_debug("Added IPv6 TPROXY route");
            if (!run_args([ "ip", "-6", "route", "add", "local", "::/0", "dev", "lo", "table", table ]) && !tproxy_route6_present(table)) {
                log_warn("Failed to add IPv6 route for tproxy, skipping IPv6 routing");
            }
        }
        else {
            log_debug("IPv6 TPROXY route already exists");
        }

        if (!tproxy_marking_rule6_present(table, mark)) {
            log_debug("Creating IPv6 TPROXY marking rule");
            if (!run_args([ "ip", "-6", "rule", "add", "fwmark", as_string(mark) + "/" + as_string(mark), "table", table, "priority", "105" ]) && !tproxy_marking_rule6_present(table, mark)) {
                log_warn("Failed to create IPv6 marking rule, skipping IPv6 marking");
            }
        }
        else {
            log_debug("IPv6 TPROXY marking rule already exists");
        }
    }
    else {
        if (tproxy_marking_rule6_present(table, mark)) {
            run_args_quiet([ "ip", "-6", "rule", "del", "fwmark", as_string(mark) + "/" + as_string(mark), "table", table, "priority", "105" ]);
            run_args_quiet([ "ip", "-6", "rule", "del", "fwmark", as_string(mark) + "/" + as_string(mark), "table", table ]);
        }
        if (tproxy_route6_present(table)) {
            run_args_quiet([ "ip", "-6", "route", "flush", "table", table ]);
        }
        log_debug("IPv6 is disabled or in leak-guard mode, skipping IPv6 TPROXY route and marking rule");
    }

    let fw4_forward_out = command_output_quiet_from_args([ "nft", "-a", "list", "chain", "inet", "fw4", "forward" ]);
    let m = match(fw4_forward_out, /meta mark [^ \n]+ return # handle ([0-9]+)/);
    while (m && m[1]) {
        run_args_quiet([ "nft", "delete", "rule", "inet", "fw4", "forward", "handle", m[1] ]);
        fw4_forward_out = command_output_quiet_from_args([ "nft", "-a", "list", "chain", "inet", "fw4", "forward" ]);
        m = match(fw4_forward_out, /meta mark [^ \n]+ return # handle ([0-9]+)/);
    }

    let srv_ports = collect_server_firewall_ports();
    let fw4_include_dir = "/usr/share/nftables.d/chain-pre/input";
    let fw4_include_file = fw4_include_dir + "/10-tachyon.nft";
    if (fs.stat("/usr/share/nftables.d") != null) {
        fs.mkdir("/usr/share/nftables.d/chain-pre");
        fs.mkdir(fw4_include_dir);
        let nft_content = sprintf("meta mark & %s == %s accept comment \"Allow Tachyon TPROXY marked traffic\"\n", as_string(mark), as_string(mark));
        if (length(srv_ports.tcp) > 0) {
            let ports_str = length(srv_ports.tcp) == 1 ? as_string(srv_ports.tcp[0]) : "{ " + join(", ", srv_ports.tcp) + " }";
            nft_content += sprintf("tcp dport %s accept comment \"Allow Tachyon server inbound TCP\"\n", ports_str);
        }
        if (length(srv_ports.udp) > 0) {
            let ports_str = length(srv_ports.udp) == 1 ? as_string(srv_ports.udp[0]) : "{ " + join(", ", srv_ports.udp) + " }";
            nft_content += sprintf("udp dport %s accept comment \"Allow Tachyon server inbound UDP\"\n", ports_str);
        }
        if (!common.content_unchanged(fw4_include_file, nft_content))
            write_text_file(fw4_include_file, nft_content);
    }
    if (!_server_firewall_synced_in_proc)
        sync_server_firewall_uci_rules();

    let fw4_input_out = command_output_quiet_from_args([ "nft", "list", "chain", "inet", "fw4", "input" ]);
    if (fw4_input_out != "") {
        if (index(fw4_input_out, "meta mark & " + as_string(mark)) < 0 && index(fw4_input_out, "meta mark " + as_string(mark)) < 0) {
            run_args_quiet([ "nft", "insert", "rule", "inet", "fw4", "input", "meta", "mark", "&", as_string(mark), "==", as_string(mark), "accept", "comment", "\"Allow Tachyon TPROXY marked traffic\"" ]);
        }

        for (let p in srv_ports.tcp) {
            if (!fw4_chain_has_dport(fw4_input_out, "tcp", p)) {
                run_args_quiet([ "nft", "insert", "rule", "inet", "fw4", "input", "tcp", "dport", as_string(p), "accept", "comment", "\"Allow Tachyon server inbound TCP\"" ]);
            }
        }
        for (let p in srv_ports.udp) {
            if (!fw4_chain_has_dport(fw4_input_out, "udp", p)) {
                run_args_quiet([ "nft", "insert", "rule", "inet", "fw4", "input", "udp", "dport", as_string(p), "accept", "comment", "\"Allow Tachyon server inbound UDP\"" ]);
            }
        }
    }
    return true;
}

function is_sysctl_mock_env() {
    return getenv("SYSCTL_LOG") != null || getenv("SYSCTL_LOG_PATH") != null ||
        getenv("NFT_LOG") != null || getenv("NFT_LOG_PATH") != null ||
        getenv("TACHYON_UCI_STATE_FILE") != null || getenv("UCI_STATE") != null;
}

function read_sysctl_fast(key) {
    if (!is_sysctl_mock_env() && fs.stat("/proc/sys/net/ipv4/tcp_keepalive_time") != null) {
        let proc_path = "/proc/sys/" + replace(as_string(key), /\./g, "/");
        let val = fs.readfile(proc_path);
        return val != null ? trim(as_string(val)) : "";
    }
    return trim(command_output_from_args([ "sysctl", "-n", as_string(key) ]) || "");
}

function ensure_bridge_netfilter_disabled() {
    if (!is_sysctl_mock_env() && fs.stat("/proc/modules") != null &&
        fs.stat("/proc/sys/net/bridge/bridge-nf-call-iptables") == null &&
        fs.stat("/proc/sys/net/bridge/bridge-nf-call-ip6tables") == null)
        return true;

    if (index(command_output_from_args([ "lsmod" ]), "br_netfilter") < 0)
        return true;

    let v4 = read_sysctl_fast("net.bridge.bridge-nf-call-iptables");
    let v6 = read_sysctl_fast("net.bridge.bridge-nf-call-ip6tables");
    if (v4 != "1" && v6 != "1")
        return true;

    log_debug("br_netfilter is enabled; disabling it for transparent proxy routing");
    let ok = true;
    if ((is_sysctl_mock_env() || fs.stat("/proc/sys/net/bridge/bridge-nf-call-iptables") != null) &&
        !run_args([ "sysctl", "-w", "net.bridge.bridge-nf-call-iptables=0" ]))
        ok = false;

    if ((is_sysctl_mock_env() || fs.stat("/proc/sys/net/bridge/bridge-nf-call-ip6tables") != null) &&
        !run_args([ "sysctl", "-w", "net.bridge.bridge-nf-call-ip6tables=0" ]))
        ok = false;

    return ok;
}

function tcp_avail_cc_has(path, algo) {
    let data = fs.readfile(path);
    if (data == null)
        return false;
    for (let token in split(trim(as_string(data)), /[ \t\r\n]+/)) {
        if (token == algo)
            return true;
    }
    return false;
}

function apply_tcp_bbr_tuning(settings) {
    let enabled = common.is_tcp_bbr_enabled(settings);
    let conf_override = as_string(getenv("TACHYON_SYSCTL_BBR_CONF") || "");
    let conf_path = conf_override != "" ? conf_override : (is_sysctl_mock_env() ? "" : "/etc/sysctl.d/99-tachyon-bbr.conf");
    let avail_path = as_string(getenv("TACHYON_PROC_TCP_AVAIL_CC") || "/proc/sys/net/ipv4/tcp_available_congestion_control");

    if (!enabled) {
        if (conf_path != "" && fs.stat(conf_path) != null)
            fs.unlink(conf_path);
        let cur_cc = read_sysctl_fast("net.ipv4.tcp_congestion_control");
        if (cur_cc != "cubic" && (is_sysctl_mock_env() || fs.stat("/proc/sys/net/ipv4/tcp_congestion_control") != null))
            run_args_quiet([ "sysctl", "-w", "net.ipv4.tcp_congestion_control=cubic" ]);
        let cur_qdisc = read_sysctl_fast("net.core.default_qdisc");
        if (cur_qdisc != "fq_codel" && (is_sysctl_mock_env() || fs.stat("/proc/sys/net/core/default_qdisc") != null))
            run_args_quiet([ "sysctl", "-w", "net.core.default_qdisc=fq_codel" ]);
        return;
    }

    let has_bbr = tcp_avail_cc_has(avail_path, "bbr");
    if (!has_bbr) {
        run_args_quiet([ "modprobe", "tcp_bbr" ]);
        has_bbr = tcp_avail_cc_has(avail_path, "bbr");
    }
    if (!has_bbr) {
        if (conf_path != "" && fs.stat(conf_path) != null)
            fs.unlink(conf_path);
        log_debug("TCP BBR kernel module unavailable; skipping kernel sysctl (userspace BBR remains active)");
        return;
    }

    run_args_quiet([ "modprobe", "sch_fq" ]);
    let cur_qdisc = read_sysctl_fast("net.core.default_qdisc");
    let chosen_qdisc = "fq_codel";
    if (cur_qdisc == "fq" || run_args_quiet([ "sysctl", "-w", "net.core.default_qdisc=fq" ])) {
        chosen_qdisc = "fq";
    } else if (cur_qdisc != "fq_codel") {
        run_args_quiet([ "sysctl", "-w", "net.core.default_qdisc=fq_codel" ]);
    }

    let cur_cc = read_sysctl_fast("net.ipv4.tcp_congestion_control");
    if (cur_cc != "bbr")
        run_args_quiet([ "sysctl", "-w", "net.ipv4.tcp_congestion_control=bbr" ]);

    if (conf_path != "") {
        let slash = rindex(conf_path, "/");
        if (slash > 0)
            common.ensure_dir(substr(conf_path, 0, slash));
        common.write_file(
            conf_path,
            "net.core.default_qdisc=" + chosen_qdisc + "\nnet.ipv4.tcp_congestion_control=bbr\n"
        );
    }
}

// TCP keepalive: detect dead connections in ~90s instead of kernel default (hours).
// Conntrack: expire stale TCP entries in 10 min instead of 5 days.
// Buffers & TCP fastopen: accelerate QUIC/Hysteria2 and reduce TLS handshake RTT.
// In Tachyon Lite mode: aggressively cap conntrack table, UDP timeouts and
// socket buffers to protect single-core MIPS/MIPSEL CPUs from SoftIRQ saturation.
function apply_connection_tuning() {
    let settings = uci_settings();
    let lite = lite_mode_enabled(settings);
    let sysctls = [
        [ "net.ipv4.tcp_keepalive_time", "60" ],
        [ "net.ipv4.tcp_keepalive_intvl", "10" ],
        [ "net.ipv4.tcp_keepalive_probes", "3" ],
        [ "net.ipv4.tcp_fastopen", "3" ],
        [ "net.netfilter.nf_conntrack_tcp_timeout_established", "600" ],
        [ "net.netfilter.nf_conntrack_tcp_timeout_time_wait", lite ? "15" : "30" ]
    ];
    if (lite) {
        push(sysctls, [ "net.netfilter.nf_conntrack_tcp_timeout_close_wait", "15" ]);
        push(sysctls, [ "net.netfilter.nf_conntrack_tcp_timeout_fin_wait", "30" ]);
        push(sysctls, [ "net.netfilter.nf_conntrack_udp_timeout", "15" ]);
        push(sysctls, [ "net.netfilter.nf_conntrack_udp_timeout_stream", "60" ]);
    }
    let ok = true;
    for (let pair in sysctls) {
        let current = read_sysctl_fast(pair[0]);
        if (current == pair[1]) continue;
        if (current == "" && !is_sysctl_mock_env() && fs.stat("/proc/sys/net/ipv4/tcp_keepalive_time") != null)
            continue;
        if (!run_args_quiet([ "sysctl", "-w", pair[0] + "=" + pair[1] ]))
            ok = false;
    }

    let ct_max = int(read_sysctl_fast("net.netfilter.nf_conntrack_max") || "0");
    if (lite) {
        if (ct_max > 8192)
            run_args_quiet([ "sysctl", "-w", "net.netfilter.nf_conntrack_max=8192" ]);
    } else if (ct_max > 0 && ct_max < 65536) {
        run_args_quiet([ "sysctl", "-w", "net.netfilter.nf_conntrack_max=65536" ]);
    }

    let target_buf = lite ? 262144 : 2621440;
    let rmem_max = int(read_sysctl_fast("net.core.rmem_max") || "0");
    if (lite ? (rmem_max > target_buf) : (rmem_max > 0 && rmem_max < target_buf))
        run_args_quiet([ "sysctl", "-w", "net.core.rmem_max=" + as_string(target_buf) ]);

    let wmem_max = int(read_sysctl_fast("net.core.wmem_max") || "0");
    if (lite ? (wmem_max > target_buf) : (wmem_max > 0 && wmem_max < target_buf))
        run_args_quiet([ "sysctl", "-w", "net.core.wmem_max=" + as_string(target_buf) ]);

    apply_tcp_bbr_tuning(settings);

    if (ok)
        log_debug("Connection tuning applied (lite=" + (lite ? "1" : "0") + "): tcp_keepalive=60/10/3, tcp_fastopen=3, conntrack_established=600");
    return ok;
}

function community_service_has_subnet_list(value) {
    return rule_config.community_service_has_subnet_list(value);
}

function filter_community_subnet_lists_value(value) {
    return rule_config.filter_community_subnet_lists_value(value);
}

function signature_add_value(body, key, value) {
    return body + "[" + as_string(key) + "]\n" + as_string(value) + "\n";
}

function signature_hash(body) {
    let path = trim(command_output_from_args([ "mktemp", "/tmp/tachyon-XXXXXX" ]));
    if (path == "")
        return "";

    if (!write_text_file(path, body)) {
        unlink_file(path);
        return "";
    }

    let hash_line = command_output_from_args([ "md5sum", path ]);
    unlink_file(path);
    hash_line = trim(hash_line);

    return length(hash_line) >= 32 ? substr(hash_line, 0, 32) : "";
}

function nft_rule_signature_body(body, section) {
    let section_name = as_string(section[".name"]);

    if (section_name == "" || !bool_option(section, "enabled", true))
        return body;

    let action = option(section, "action", "");
    body = signature_add_value(body, "rule." + section_name + ".action", action);
    if (action == "hosts")
        return body;
    if (action == "dns") {
        body = signature_add_value(body, "rule." + section_name + ".source_ip_cidr", section_rule_condition_csv(section, "source_ip_cidr", "subnets"));
        body = signature_add_value(body, "rule." + section_name + ".source_aware_dns", connections.has_dns_matchers(section) ? "1" : "0");
        body = signature_add_value(body, "rule." + section_name + ".fully_routed_ips", section_leaf_option_text(section, "fully_routed_ips"));
        return body;
    }
    body = signature_add_value(body, "rule." + section_name + ".ip_cidr", section_rule_condition_csv(section, "ip_cidr", "subnets"));
    body = signature_add_value(body, "rule." + section_name + ".source_ip_cidr", section_rule_condition_csv(section, "source_ip_cidr", "subnets"));
    body = signature_add_value(body, "rule." + section_name + ".source_aware_dns", connections.has_dns_matchers(section) ? "1" : "0");
    body = signature_add_value(body, "rule." + section_name + ".ports", section_rule_ports_csv(section));
    body = signature_add_value(body, "rule." + section_name + ".fully_routed_ips", section_leaf_option_text(section, "fully_routed_ips"));
    body = signature_add_value(body, "rule." + section_name + ".excluded_ips", section_leaf_option_text(section, "excluded_ips"));
    let excl_domains = trim(section_leaf_option_text(section, "excluded_domains"));
    let excl_domains_text = trim(section_leaf_option_text(section, "excluded_domains_text"));
    if (excl_domains != "" || excl_domains_text != "")
        body = signature_add_value(body, "rule." + section_name + ".excluded_domains", excl_domains + "\n" + excl_domains_text);
    body = signature_add_value(body, "rule." + section_name + ".excluded_protocol", section_leaf_option_text(section, "excluded_protocol"));
    body = signature_add_value(body, "rule." + section_name + ".routed_dns_enabled", bool_option(section, "routed_dns_enabled", false) ? "1" : "0");
    body = signature_add_value(body, "rule." + section_name + ".routed_dns_type", option(section, "routed_dns_type", ""));
    body = signature_add_value(body, "rule." + section_name + ".routed_dns_server", option(section, "routed_dns_server", ""));
    body = signature_add_value(body, "rule." + section_name + ".protocol", section_leaf_option_text(section, "protocol"));
    let comm_subnets = community_subnets_enabled(section) ? filter_community_subnet_lists_value(connections.community_lists_value(section)) : "";
    body = signature_add_value(body, "rule." + section_name + ".community_subnet_lists", comm_subnets);
    body = signature_add_value(body, "rule." + section_name + ".remote_subnet_lists", section_leaf_option_text(section, "remote_subnet_lists"));
    body = signature_add_value(body, "rule." + section_name + ".rule_set_with_subnets", connections.rule_sets_with_subnets_value(section));
    body = signature_add_value(body, "rule." + section_name + ".domain_ip_lists", section_leaf_option_text(section, "domain_ip_lists"));
    body = signature_add_value(body, "rule." + section_name + ".dscp", connections.dscp_value(section));
    let geo_val = connections.geoip_country_value(section);
    if (geo_val != "")
        body = signature_add_value(body, "rule." + section_name + ".geoip_country", connections.geoip_country_mode(section) + ":" + geo_val);
    if (length(connections.section_condition_refs(section)) > 0 || option(section, "condition_expression", "") != "")
        body = signature_add_value(body, "rule." + section_name + ".condition_clauses", sprintf("%J", connections.section_effective_clauses(section)));
    let fail_policy = lc(trim(option(section, "fail_policy", "")));
    if (fail_policy == "block" || fail_policy == "direct") {
        body = signature_add_value(body, "rule." + section_name + ".fail_policy", fail_policy);
        if (section_is_failed_in_runtime(section_name))
            body = signature_add_value(body, "rule." + section_name + ".fail_active", "1");
    }

    return body;
}

function nft_schedule_signature_body(body, schedule) {
    let name = as_string(schedule[".name"]);
    body = signature_add_value(body, "schedule." + name + ".enabled", bool_option(schedule, "enabled", true) ? "1" : "0");
    let dev_ips = join(",", list_option(schedule, "device_ip"));
    if (dev_ips == "") dev_ips = option(schedule, "device_ip", "");
    body = signature_add_value(body, "schedule." + name + ".device_ip", dev_ips);
    body = signature_add_value(body, "schedule." + name + ".profile", join(",", list_option(schedule, "profile")));
    body = signature_add_value(body, "schedule." + name + ".target", option(schedule, "target", "all"));
    body = signature_add_value(body, "schedule." + name + ".sections", join(",", list_option(schedule, "sections")));
    body = signature_add_value(body, "schedule." + name + ".action", option(schedule, "action", "block"));
    body = signature_add_value(body, "schedule." + name + ".start_time", option(schedule, "start_time", ""));
    body = signature_add_value(body, "schedule." + name + ".end_time", option(schedule, "end_time", ""));
    body = signature_add_value(body, "schedule." + name + ".days", join(",", list_option(schedule, "days")));
    body = signature_add_value(body, "schedule." + name + ".blocked_domains", join(",", list_option(schedule, "blocked_domains")));
    body = signature_add_value(body, "schedule." + name + ".mode", option(schedule, "mode", "block"));
    body = signature_add_value(body, "schedule." + name + ".dns_level", option(schedule, "dns_level", "1"));
    return body;
}

function nft_profile_signature_body(body, profile) {
    let name = as_string(profile[".name"]);
    body = signature_add_value(body, "profile." + name + ".enabled", bool_option(profile, "enabled", true) ? "1" : "0");
    let dev_ips = join(",", list_option(profile, "device_ip"));
    if (dev_ips == "") dev_ips = option(profile, "device_ip", "");
    body = signature_add_value(body, "profile." + name + ".device_ip", dev_ips);
    body = signature_add_value(body, "profile." + name + ".safe_search", option(profile, "safe_search", "0"));
    body = signature_add_value(body, "profile." + name + ".block_doh", option(profile, "block_doh", "0"));
    body = signature_add_value(body, "profile." + name + ".blocked_domains", join(",", list_option(profile, "blocked_domains")));
    body = signature_add_value(body, "profile." + name + ".daily_quota_minutes", option(profile, "daily_quota_minutes", "0"));
    return body;
}

function nft_guest_mode_signature_body(body, guest_mode) {
    if (!guest_mode) return body;
    let name = as_string(guest_mode[".name"] || "guest_mode");
    body = signature_add_value(body, "guest_mode." + name + ".enabled", bool_option(guest_mode, "enabled", false) ? "1" : "0");
    body = signature_add_value(body, "guest_mode." + name + ".mode", option(guest_mode, "mode", "selected"));
    body = signature_add_value(body, "guest_mode." + name + ".guest_devices", join(",", list_option(guest_mode, "guest_devices")));
    body = signature_add_value(body, "guest_mode." + name + ".trusted_devices", join(",", list_option(guest_mode, "trusted_devices")));
    body = signature_add_value(body, "guest_mode." + name + ".isolate_lan", bool_option(guest_mode, "isolate_lan", true) ? "1" : "0");
    body = signature_add_value(body, "guest_mode." + name + ".block_router_admin", bool_option(guest_mode, "block_router_admin", true) ? "1" : "0");
    body = signature_add_value(body, "guest_mode." + name + ".allow_proxy", bool_option(guest_mode, "allow_proxy", true) ? "1" : "0");
    body = signature_add_value(body, "guest_mode." + name + ".start_time", option(guest_mode, "start_time", ""));
    body = signature_add_value(body, "guest_mode." + name + ".end_time", option(guest_mode, "end_time", ""));
    body = signature_add_value(body, "guest_mode." + name + ".days", join(",", list_option(guest_mode, "days")));
    return body;
}

function router_output_intercept_enabled(settings) {
    if (type(settings) != "object")
        settings = uci_settings();
    return bool_option(settings, "route_router_traffic", false) &&
        option(settings, "route_router_traffic_section", "") != "";
}

function nft_disable_router_output_intercept(table) {
    run_args_quiet([ "nft", "delete", "chain", "inet", as_string(table), "output_redirect" ]);
    if (run_args_quiet([ "nft", "list", "chain", "inet", as_string(table), "output_tproxy6" ]))
        run_args_quiet([ "nft", "flush", "chain", "inet", as_string(table), "output_tproxy6" ]);
    return true;
}

function nft_enable_router_output_intercept(table, localv4_set, outbound_mark, exclude_ntp) {
    table = as_string(table);
    localv4_set = as_string(localv4_set || "localv4");
    outbound_mark = as_string(outbound_mark || runtime_constants.OUTBOUND_MARK);
    let port = as_string(runtime_constants.REDIRECT_INBOUND_PORT);

    if (!run_args_quiet([ "nft", "flush", "chain", "inet", table, "output_redirect" ])) {
        if (!nft_create_chain(table, "output_redirect", "{ type nat hook output priority -100; policy accept; }"))
            return false;
    }

    if (!nft_add_rule(table, "output_redirect", [ "ct", "status", "dnat", "return" ]))
        return false;
    if (!nft_add_rule(table, "output_redirect", [ "meta", "l4proto", "icmp", "return" ]))
        return false;
    if (!nft_add_rule(table, "output_redirect", [ "ip", "daddr", "@" + localv4_set, "return" ]))
        return false;
    if (!nft_add_rule(table, "output_redirect", [ "tcp", "dport", "53", "return" ]))
        return false;
    if (!nft_add_rule(table, "output_redirect", [ "udp", "dport", "53", "return" ]))
        return false;
    if (arg_bool(exclude_ntp) && !nft_add_rule(table, "output_redirect", [ "udp", "dport", "123", "return" ]))
        return false;
    if (outbound_mark != "" && !nft_add_rule(table, "output_redirect", [ "meta", "mark", outbound_mark, "return" ]))
        return false;
    if (!nft_add_rule(table, "output_redirect", [ "meta", "mark", "0x00002022", "return" ]))
        return false;
    if (tailscale_bypass_active()) {
        if (!nft_add_rule(table, "output_redirect", [ "meta", "mark", "&", TAILSCALE_DAEMON_BYPASS_MARK, "!=", "0", "return" ]) ||
            !nft_add_rule(table, "output_redirect", [ "meta", "mark", "&", TAILSCALE_TUNNEL_BYPASS_MARK_MASK, "!=", "0", "return" ]) ||
            !nft_add_rule(table, "output_redirect", [ "oifname", "tailscale0", "return" ]))
            return false;
    }
    let fptn_redirect_state = collect_fptn_bypass_state();
    if (fptn_redirect_state.active) {
        if ((length(fptn_redirect_state.v4) > 0 && !nft_add_rule(table, "output_redirect", [ "ip", "daddr", "{ " + join(", ", fptn_redirect_state.v4) + " }", "return" ])) ||
            (length(fptn_redirect_state.v6) > 0 && !nft_add_rule(table, "output_redirect", [ "ip6", "daddr", "{ " + join(", ", fptn_redirect_state.v6) + " }", "return" ])))
            return false;
    }
    if (!nft_add_rule(table, "output_redirect", [
        "meta", "nfproto", "ipv4", "meta", "l4proto", "tcp", "counter", "redirect", "to", ":" + port
    ]))
        return false;

    let eff_v6 = common.resolve_effective_ipv6_state(uci_settings());
    if (eff_v6.ipv6_active) {
        if (run_args_quiet([ "nft", "flush", "chain", "inet", table, "output_tproxy6" ]) ||
            nft_try_create_chain(table, "output_tproxy6", "{ }")) {
            let fmark = DEFAULT_FAKEIP_MARK;
            if (!nft_add_rule(table, "output_tproxy6", [ "meta", "nfproto", "!=", "ipv6", "return" ]) ||
                !nft_add_rule(table, "output_tproxy6", [ "oifname", "lo", "return" ]) ||
                !nft_add_rule(table, "output_tproxy6", [ "icmpv6", "type", ESSENTIAL_ICMPV6_TYPES, "return" ]) ||
                !nft_add_rule(table, "output_tproxy6", [ "ip6", "daddr", "@localv6", "return" ]) ||
                !nft_add_rule(table, "output_tproxy6", [ "tcp", "dport", "53", "return" ]) ||
                !nft_add_rule(table, "output_tproxy6", [ "udp", "dport", "53", "return" ]))
                return false;
            if (arg_bool(exclude_ntp) && !nft_add_rule(table, "output_tproxy6", [ "udp", "dport", "123", "return" ]))
                return false;
            if (outbound_mark != "" && !nft_add_rule(table, "output_tproxy6", [ "meta", "mark", outbound_mark, "return" ]))
                return false;
            if (!nft_add_rule(table, "output_tproxy6", [ "meta", "mark", "&", EXPLICIT_BYPASS_MARK, "==", EXPLICIT_BYPASS_MARK, "return" ]) ||
                !nft_add_rule(table, "output_tproxy6", [ "meta", "mark", "0x00002022", "return" ]))
                return false;
            if (tailscale_bypass_active()) {
                if (!nft_add_rule(table, "output_tproxy6", [ "meta", "mark", "&", TAILSCALE_DAEMON_BYPASS_MARK, "!=", "0", "return" ]) ||
                    !nft_add_rule(table, "output_tproxy6", [ "meta", "mark", "&", TAILSCALE_TUNNEL_BYPASS_MARK_MASK, "!=", "0", "return" ]) ||
                    !nft_add_rule(table, "output_tproxy6", [ "oifname", "tailscale0", "return" ]))
                    return false;
            }
            if (fptn_redirect_state.active && length(fptn_redirect_state.v6) > 0) {
                if (!nft_add_rule(table, "output_tproxy6", [ "ip6", "daddr", "{ " + join(", ", fptn_redirect_state.v6) + " }", "return" ]))
                    return false;
            }
            if (!nft_add_rule(table, "output_tproxy6", [ "meta", "l4proto", "tcp", "meta", "mark", "set", "meta", "mark", "|", fmark, "counter" ]))
                return false;
        }
    } else if (run_args_quiet([ "nft", "list", "chain", "inet", table, "output_tproxy6" ])) {
        run_args_quiet([ "nft", "flush", "chain", "inet", table, "output_tproxy6" ]);
    }
    return true;
}

function nft_sync_router_output_intercept(table, localv4_set, outbound_mark) {
    table = as_string(table || "tachyon");
    localv4_set = as_string(localv4_set || "localv4");
    outbound_mark = as_string(outbound_mark || runtime_constants.OUTBOUND_MARK);
    let settings = uci_settings();
    if (!router_output_intercept_enabled(settings))
        return nft_disable_router_output_intercept(table);
    return nft_enable_router_output_intercept(
        table,
        localv4_set,
        outbound_mark,
        option(settings, "exclude_ntp", "0")
    );
}

function nft_runtime_signature_from_settings_and_sections(settings, sections, schedules, profiles, guest_modes, servers) {
    let body = "";

    body = signature_add_value(body, "settings.source_network_interfaces", option(settings, "source_network_interfaces", "br-lan"));
    body = signature_add_value(body, "settings.exclude_ntp", bool_option(settings, "exclude_ntp", false) ? "1" : "0");
    body = signature_add_value(body, "settings.block_doh", bool_option(settings, "block_doh", false) ? "1" : "0");
    // The kill-switch gate follows this setting (service/kill_switch.uc).
    if (option(settings, "emergency_direct_bypass", "1") == "0")
        body = signature_add_value(body, "settings.emergency_direct_bypass", "0");
    let dns_intercept_mode = kill_switch.dns_intercept_mode(settings);
    if (dns_intercept_mode != "auto")
        body = signature_add_value(body, "settings.dns_intercept_all", dns_intercept_mode);
    let quic_mode = disable_quic_mode(option(settings, "disable_quic", "0"));
    if (quic_mode != "off")
        body = signature_add_value(body, "settings.disable_quic", quic_mode);
    let webrtc_mode = kill_switch.webrtc_protect_mode(settings);
    if (webrtc_mode != "auto")
        body = signature_add_value(body, "settings.webrtc_leak_protect", webrtc_mode);
    // The TUN kill-switch rules are synced on every nft rebuild.
    if (!bool_option(settings, "tun_kill_switch", true))
        body = signature_add_value(body, "settings.tun_kill_switch", "0");
    for (let kv in common.ipv6_signature_pairs(settings, false))
        body = signature_add_value(body, kv[0], kv[1]);
    if (option(settings, "qos_priority_engine", "1") == "0")
        body = signature_add_value(body, "settings.qos_priority_engine", "0");
    let proxy_mode = lc(trim(as_string(option(settings, "proxy_mode", "tproxy"))));
    if (proxy_mode != "" && proxy_mode != "tproxy")
        body = signature_add_value(body, "settings.proxy_mode", proxy_mode);
    if (bool_option(settings, "smart_detect", false) && option(settings, "smart_detect_mode", "default") == "plus")
        body = signature_add_value(body, "settings.smart_detect_plus", "1");
    body = signature_add_value(body, "settings.game_console_optimizer", option(settings, "game_console_optimizer", "0"));
    body = signature_add_value(body, "settings.game_console_ips", option(settings, "game_console_ips", ""));
    body = signature_add_value(body, "settings.excluded_clients", option(settings, "excluded_clients", ""));
    body = signature_add_value(body, "settings.excluded_ips", option(settings, "excluded_ips", ""));
    body = signature_add_value(body, "settings.route_router_traffic", bool_option(settings, "route_router_traffic", false) ? "1" : "0");
    body = signature_add_value(body, "settings.route_router_traffic_section", option(settings, "route_router_traffic_section", ""));
    if (option(settings, "routing_strategy", option(settings, "global_routing_mode", "split")) == "full_tunnel") {
        body = signature_add_value(body, "settings.routing_strategy", "full_tunnel");
        body = signature_add_value(body, "settings.default_tunnel_section", option(settings, "default_tunnel_section", ""));
    }
    // The Fail-Closed forward guard names the TUN interface it lets marked packets out to.
    if (proxy_mode == "tun")
        body = signature_add_value(body, "settings.tun_interface", option(settings, "tun_interface", "tun0"));
    if (bool_option(settings, "wifi_calling_direct", false))
        body = signature_add_value(body, "settings.wifi_calling_direct", "1");
    if (bool_option(settings, "lite_mode", false))
        body = signature_add_value(body, "settings.lite_mode", "1");
    if (!common.is_tcp_bbr_enabled(settings))
        body = signature_add_value(body, "settings.tcp_bbr", "0");
    let fptn_sig_hosts = [];
    for (let sec in array_or_empty(sections)) {
        sec = object_or_empty(sec);
        if (!bool_option(sec, "enabled", true))
            continue;
        let act = lc(trim(option(sec, "action", "")));
        if (act == "fptn") {
            let tok = connections && connections.fptn_section_token ? connections.fptn_section_token(sec) : option(sec, "fptn_token", "");
            push(fptn_sig_hosts, "fptn:" + as_string(sec[".name"] || "") + ":" + tok + ":" + option(sec, "fptn_server_host", ""));
        }
        for (let uri in list_option(sec, "connection_uris")) {
            let u = trim(as_string(uri));
            if (index(u, "fptn:") == 0 || index(u, "fptnb:") == 0 || index(u, "fptn://") == 0 || index(u, "fptnb://") == 0)
                push(fptn_sig_hosts, u);
        }
    }
    if (length(fptn_sig_hosts) > 0)
        body = signature_add_value(body, "fptn.sources", join("|", fptn_sig_hosts));

    for (let section in sections)
        body = nft_rule_signature_body(body, object_or_empty(section));

    for (let profile in profiles)
        body = nft_profile_signature_body(body, object_or_empty(profile));

    for (let schedule in schedules)
        body = nft_schedule_signature_body(body, object_or_empty(schedule));

    if (guest_modes) {
        for (let gm in guest_modes)
            body = nft_guest_mode_signature_body(body, object_or_empty(gm));
    }
    let ts_sig = tailscale_nft_signature_value(sections, servers);
    if (ts_sig != "")
        body = signature_add_value(body, "tailscale.nft", ts_sig);

    return signature_hash(body);
}

function print_nft_runtime_signature_from_settings_and_sections(settings, sections, schedules, profiles, guest_modes, servers) {
    let hash = nft_runtime_signature_from_settings_and_sections(settings, sections, schedules, profiles, guest_modes, servers);
    if (hash == "")
        return false;

    print(hash, "\n");
    return true;
}

function word_set(value) {
    let result = {};
    for (let item in whitespace_values(value))
        result[item] = true;
    return result;
}

function fixture_section_list(data, type_name) {
    let value = object_or_empty(data)[type_name];
    if (type(value) == "array")
        return value;
    if (type(value) == "object")
        return [ value ];

    let plural = object_or_empty(data)[type_name + "s"];
    return type(plural) == "array" ? plural : [];
}

function detect_low_ram_router() {
    let env_override = as_string(getenv("TACHYON_NFT_LOW_RAM") || "");
    if (env_override == "1")
        return true;
    if (env_override == "0")
        return false;
    let meminfo_path = getenv("TACHYON_PROC_MEMINFO") || "/proc/meminfo";
    let meminfo = as_string(fs.readfile(meminfo_path) || "");
    if (meminfo == "")
        return false;
    for (let line in split(meminfo, "\n")) {
        let m = match(trim(line), /^MemTotal:[ \t]*([0-9]+)[ \t]*kB$/);
        if (m) {
            let total_kb = int(m[1], 10);
            return total_kb > 0 && total_kb <= 393216;
        }
    }
    return false;
}

function effective_nft_chunk_size() {
    let raw = trim(as_string(getenv("TACHYON_NFT_CHUNK_SIZE") || ""));
    if (raw != "" && match(raw, /^[0-9]+$/) != null) {
        let parsed = int(raw, 10);
        if (parsed >= 100)
            return parsed;
    }
    return detect_low_ram_router() ? 1500 : 3000;
}

function is_ipv6_set_name(set_name) {
    return match(as_string(set_name), /(6|_ip6_ports|subnets6|localv6)$/) != null;
}

function apply_single_nft_batch_file(commands) {
    if (length(commands) == 0)
        return true;
    let stamp = clock();
    let tmp_path = sprintf("/tmp/tachyon_nft_batch.%d.%d.nft", stamp[0], stamp[1]);
    if (!write_text_file(tmp_path, join("\n", commands) + "\n")) {
        unlink_file(tmp_path);
        return false;
    }
    let ok = common.command_status_from_args([ "nft", "-f", tmp_path ]) == 0;
    unlink_file(tmp_path);
    return ok;
}

function split_array_chunks(items, chunk_size) {
    let chunks = [];
    if (chunk_size == null || chunk_size < 1)
        chunk_size = 1500;
    let total = length(items);
    for (let start = 0; start < total; start += chunk_size) {
        let chunk = [];
        let stop = start + chunk_size;
        if (stop > total)
            stop = total;
        for (let i = start; i < stop; i++)
            push(chunk, items[i]);
        push(chunks, chunk);
    }
    return chunks;
}

function ipv4_to_u32(addr) {
    let s = trim(as_string(addr));
    let m = match(s, /^([0-9]+)\.([0-9]+)\.([0-9]+)\.([0-9]+)$/);
    if (!m)
        return null;
    let o0 = int(m[1], 10);
    let o1 = int(m[2], 10);
    let o2 = int(m[3], 10);
    let o3 = int(m[4], 10);
    if (o0 < 0 || o0 > 255 || o1 < 0 || o1 > 255 || o2 < 0 || o2 > 255 || o3 < 0 || o3 > 255)
        return null;
    return (o0 * 16777216) + (o1 * 65536) + (o2 * 256) + o3;
}

function ipv4_entry_to_interval(entry) {
    let s = trim(as_string(entry));
    if (s == "" || index(s, " . ") >= 0 || index(s, ":") >= 0)
        return null;
    let m_range = match(s, /^([0-9]+\.[0-9]+\.[0-9]+\.[0-9]+)[ \t]*-[ \t]*([0-9]+\.[0-9]+\.[0-9]+\.[0-9]+)$/);
    if (m_range) {
        let u1 = ipv4_to_u32(m_range[1]);
        let u2 = ipv4_to_u32(m_range[2]);
        if (u1 == null || u2 == null || u1 > u2)
            return null;
        return [ u1, u2 ];
    }
    let m_cidr = match(s, /^([0-9]+\.[0-9]+\.[0-9]+\.[0-9]+)\/([0-9]+)$/);
    if (m_cidr) {
        let u = ipv4_to_u32(m_cidr[1]);
        let prefix = int(m_cidr[2], 10);
        if (u == null || prefix < 0 || prefix > 32)
            return null;
        if (prefix == 0)
            return [ 0, 4294967295 ];
        let span = 1;
        for (let b = 0; b < 32 - prefix; b++)
            span = span * 2;
        let start = int(u / span) * span;
        return [ start, start + span - 1 ];
    }
    let single = ipv4_to_u32(s);
    return single != null ? [ single, single ] : null;
}

function canonicalize_ipv4_intervals(intervals) {
    if (length(intervals) == 0)
        return "";
    let sorted = sort(intervals, function(a, b) {
        if (a[0] != b[0])
            return a[0] < b[0] ? -1 : 1;
        return a[1] < b[1] ? -1 : (a[1] > b[1] ? 1 : 0);
    });
    let merged = [];
    let cur_s = sorted[0][0];
    let cur_e = sorted[0][1];
    for (let i = 1; i < length(sorted); i++) {
        let nxt = sorted[i];
        if (nxt[0] <= cur_e + 1) {
            if (nxt[1] > cur_e)
                cur_e = nxt[1];
        } else {
            push(merged, sprintf("%d-%d", cur_s, cur_e));
            cur_s = nxt[0];
            cur_e = nxt[1];
        }
    }
    push(merged, sprintf("%d-%d", cur_s, cur_e));
    return join(",", merged);
}

function u32_to_ipv4(u) {
    let b0 = int(u / 16777216) % 256;
    let b1 = int(u / 65536) % 256;
    let b2 = int(u / 256) % 256;
    let b3 = u % 256;
    return sprintf("%d.%d.%d.%d", b0, b1, b2, b3);
}

function merge_ipv4_batch_entries(entries) {
    if (type(entries) != "array" || length(entries) <= 1)
        return entries;

    let intervals = [];
    for (let entry in entries) {
        let iv = ipv4_entry_to_interval(entry);
        if (iv == null)
            return entries;
        push(intervals, iv);
    }

    let sorted = sort(intervals, function(a, b) {
        if (a[0] != b[0])
            return a[0] < b[0] ? -1 : 1;
        return a[1] < b[1] ? -1 : (a[1] > b[1] ? 1 : 0);
    });

    let out = [];
    let cur_s = sorted[0][0];
    let cur_e = sorted[0][1];
    let had_overlap = false;
    for (let i = 1; i < length(sorted); i++) {
        let nxt = sorted[i];
        if (nxt[0] <= cur_e) {
            had_overlap = true;
            if (nxt[1] > cur_e)
                cur_e = nxt[1];
        } else {
            push(out, cur_s == cur_e ? u32_to_ipv4(cur_s) : (u32_to_ipv4(cur_s) + "-" + u32_to_ipv4(cur_e)));
            cur_s = nxt[0];
            cur_e = nxt[1];
        }
    }
    if (!had_overlap)
        return entries;
    push(out, cur_s == cur_e ? u32_to_ipv4(cur_s) : (u32_to_ipv4(cur_s) + "-" + u32_to_ipv4(cur_e)));
    return out;
}

function current_nft_ipv4_set_signature(table, set_name) {
    let raw = as_string(command_output_quiet_from_args([ "nft", "-j", "list", "set", "inet", table, set_name ]) || "");
    if (trim(raw) == "")
        return null;
    let parsed = null;
    try { parsed = json(raw); } catch (e) {}
    if (type(parsed) != "object" || type(parsed.nftables) != "array")
        return null;
    let set_obj = null;
    for (let item in parsed.nftables) {
        if (type(item) == "object" && type(item.set) == "object") {
            set_obj = item.set;
            break;
        }
    }
    if (set_obj == null || as_string(set_obj.type) != "ipv4_addr")
        return null;
    if (set_obj.elem == null)
        return "";
    if (type(set_obj.elem) != "array")
        return null;
    let intervals = [];
    for (let raw_el in set_obj.elem) {
        let el = raw_el;
        if (type(el) == "object" && type(el.elem) == "object") {
            if (el.elem.timeout != null || el.elem.expires != null)
                return null;
            el = el.elem.val;
        }
        let iv = null;
        if (type(el) == "string") {
            iv = ipv4_entry_to_interval(el);
        } else if (type(el) == "object" && type(el.prefix) == "object") {
            iv = ipv4_entry_to_interval(as_string(el.prefix.addr) + "/" + as_string(el.prefix.len));
        } else if (type(el) == "object" && type(el.range) == "array" && length(el.range) == 2) {
            let u1 = ipv4_to_u32(el.range[0]);
            let u2 = ipv4_to_u32(el.range[1]);
            if (u1 != null && u2 != null && u1 <= u2)
                iv = [ u1, u2 ];
        }
        if (iv == null)
            return null;
        push(intervals, iv);
    }
    return canonicalize_ipv4_intervals(intervals);
}

function parse_nft_batch_add_commands(lines, dedupe) {
    let other_cmds = [];
    let groups = {};
    let order = [];
    for (let raw_line in lines) {
        let line = trim(as_string(raw_line));
        if (line == "")
            continue;
        let found = match(line, /^add element inet ([^ ]+) ([^ ]+) \{ (.*) \}$/);
        if (!found) {
            push(other_cmds, line);
            continue;
        }
        let key = found[1] + " " + found[2];
        if (groups[key] == null) {
            groups[key] = { table: found[1], set: found[2], entries: [], seen: {} };
            push(order, key);
        }
        for (let entry in split(found[3], ",")) {
            entry = trim(entry);
            if (entry == "")
                continue;
            if (!dedupe || groups[key].seen[entry] != true) {
                groups[key].seen[entry] = true;
                push(groups[key].entries, entry);
            }
        }
    }
    return { other_cmds, groups, order };
}

function coalesce_nft_batch_commands(lines) {
    let commands = [];
    let groups = {};
    let order = [];
    for (let line in lines) {
        let found = match(line, /^add element inet ([^ ]+) ([^ ]+) \{ (.*) \}$/);
        if (!found) {
            if (line != "")
                push(commands, line);
            continue;
        }
        let key = found[1] + " " + found[2];
        if (groups[key] == null) {
            groups[key] = {};
            push(order, key);
        }
        for (let entry in split(found[3], ",")) {
            entry = trim(entry);
            if (entry != "")
                groups[key][entry] = true;
        }
    }
    for (let key in order)
        push(commands, "add element inet " + key + " { " + join(", ", keys(groups[key])) + " }");
    return commands;
}

function apply_memory_batch_lines(lines, coalesce) {
    if (length(lines) == 0)
        return true;
    if (!coalesce)
        return apply_single_nft_batch_file(lines);

    let parsed = parse_nft_batch_add_commands(lines, true);
    let total_entries = 0;
    for (let key in parsed.order)
        total_entries += length(parsed.groups[key].entries);

    let chunk_size = effective_nft_chunk_size();
    if (total_entries <= chunk_size) {
        let batch_cmds = [];
        for (let cmd in parsed.other_cmds)
            push(batch_cmds, cmd);
        for (let key in parsed.order) {
            let g = parsed.groups[key];
            if (length(g.entries) > 0)
                push(batch_cmds, "add element inet " + g.table + " " + g.set + " { " + join(", ", g.entries) + " }");
        }
        if (!apply_single_nft_batch_file(batch_cmds)) {
            log_warn("Batch apply failed for runtime firewall sets");
            return false;
        }
        return true;
    }

    if (length(parsed.other_cmds) > 0 && !apply_single_nft_batch_file(parsed.other_cmds)) {
        log_warn("Batch apply failed for base firewall commands");
        return false;
    }
    for (let key in parsed.order) {
        let g = parsed.groups[key];
        let entries = g.entries;
        if (length(entries) == 0)
            continue;
        if (!is_ipv6_set_name(g.set))
            entries = merge_ipv4_batch_entries(entries);
        if (!is_ipv6_set_name(g.set) && length(entries) > chunk_size) {
            let chunks = split_array_chunks(entries, chunk_size);
            let total_chunks = length(chunks);
            for (let i = 0; i < total_chunks; i++) {
                let chunk = chunks[i];
                if (!apply_single_nft_batch_file([ "add element inet " + g.table + " " + g.set + " { " + join(", ", chunk) + " }" ])) {
                    log_warn(sprintf("Batch apply failed for set inet %s %s (chunk %d/%d, chunk_entries=%d, total_entries=%d)", g.table, g.set, i + 1, total_chunks, length(chunk), length(entries)));
                    return false;
                }
            }
        } else {
            if (!apply_single_nft_batch_file([ "add element inet " + g.table + " " + g.set + " { " + join(", ", entries) + " }" ])) {
                log_warn(sprintf("Batch apply failed for set inet %s %s (entries=%d)", g.table, g.set, length(entries)));
                return false;
            }
        }
    }
    return true;
}

function nft_prepare_host_networking_from_uci(rt_table, fakeip_mark) {
    sync_server_firewall_uci_rules();

    // The ip rule / route table pair belongs to tproxy mode. In tun mode the
    // core's auto_route owns the policy routing, and writing a second "fwmark
    // table 105" rule on top of it left both fighting - the core's cleanup then
    // removed its own rules and ours outlived the process.
    return ensure_bridge_netfilter_disabled() &&
        apply_connection_tuning() &&
        (tproxy_intercept_enabled() || cleanup_tproxy_route_rule(rt_table, fakeip_mark)) &&
        (!tproxy_intercept_enabled() || ensure_tproxy_route_rule(rt_table, fakeip_mark));
}

function nft_build_table_rules_from_uci(table, localv4_set, common_set, port_set, ip_port_set, interface_set, fakeip_mark, outbound_mark, fakeip_range, tproxy_port, localv6_set, common6_set, ip_port6_set, fakeip6_range, tproxy6_address) {
    return nft_create_runtime_base_from_uci(table, localv4_set, common_set, port_set, ip_port_set, interface_set, fakeip_mark, outbound_mark, fakeip_range, tproxy_port, localv6_set, common6_set, ip_port6_set, fakeip6_range, tproxy6_address) &&
        nft_add_section_priority_rules_from_sections(uci_sections("section"), table, interface_set, localv4_set, localv6_set, fakeip_mark) &&
        nft_add_schedule_rules_from_uci(table, uci_sections("section")) &&
        nft_add_dns_block_rules_from_uci(table) &&
        nft_add_guest_mode_rules_from_uci(table, interface_set, localv4_set, localv6_set, fakeip_mark) &&
        nft_add_profile_doh_block_rules(uci_sections("profile"), table) &&
        nft_create_runtime_output_rules(table, localv4_set, common_set, port_set, ip_port_set, fakeip_mark, fakeip_range, localv6_set, common6_set, ip_port6_set, fakeip6_range);
}

function fw4_flow_offload_include_root() {
    let env_root = trim(as_string(getenv("TACHYON_FW4_INCLUDE_ROOT") || ""));
    return env_root != "" ? env_root : "/usr/share/nftables.d";
}

function fw4_flow_offload_include_path() {
    return fw4_flow_offload_include_root() + "/ruleset-post/10-tachyon-offload.nft";
}

function fw4_flow_offload_legacy_include_path() {
    return fw4_flow_offload_include_root() + "/chain-pre/forward/10-tachyon-offload.nft";
}

function sanitize_offload_ifname(raw, fallback) {
    let name = trim(as_string(raw || ""));
    return match(name, /^[A-Za-z0-9_.@-]{1,15}$/) != null ? name : fallback;
}

function format_nft_hex_mark(raw, fallback_hex) {
    let s = trim(as_string(raw || ""));
    if (match(s, /^0x[0-9a-fA-F]+$/) != null)
        return lc(s);
    if (match(s, /^[0-9]+$/) != null)
        return sprintf("0x%08x", int(s));
    return fallback_hex;
}

function build_fw4_flow_offload_guard_rules(settings) {
    settings = object_or_empty(settings);
    let eff_v6 = common.resolve_effective_ipv6_state(settings);
    let proxy_mode = lc(trim(as_string(option(settings, "proxy_mode", "tproxy"))));
    let fmark = format_nft_hex_mark(getenv("NFT_FAKEIP_MARK") || runtime_constants.FAKEIP_MARK, "0x04000000");
    let omark = format_nft_hex_mark(runtime_constants.OUTBOUND_MARK, "0x08000000");
    let fakeip4 = trim(as_string(option(settings, "fakeip_inet4_range", ""))) || as_string(runtime_constants.FAKEIP_INET4_RANGE || "198.18.0.0/15");
    if (!valid_ipv4_cidr(fakeip4))
        fakeip4 = "198.18.0.0/15";
    let fakeip6 = trim(as_string(option(settings, "fakeip_inet6_range", ""))) || as_string(runtime_constants.FAKEIP_INET6_RANGE || "fc00::/18");
    let comment = "\"Tachyon: skip flow offload\"";

    let marks = [];
    for (let m in [ fmark, omark, "0x10000000", "0x40000000" ]) {
        if (m != "" && index(marks, m) < 0)
            push(marks, m);
    }
    if (proxy_mode == "tun") {
        let tun_mark = format_nft_hex_mark(runtime_constants.TUN_AUTO_ROUTE_MARK, "0x00002022");
        if (index(marks, tun_mark) < 0)
            push(marks, tun_mark);
    }

    let rules = [];
    for (let m in marks)
        push(rules, "meta mark & " + m + " != 0 ct state established,related accept comment " + comment);

    if (bool_option(settings, "fakeip", true)) {
        push(rules, "ip daddr " + fakeip4 + " ct state established,related accept comment " + comment);
        push(rules, "ip saddr " + fakeip4 + " ct state established,related accept comment " + comment);
        if (eff_v6.ipv6_active && match(fakeip6, /^[0-9a-fA-F:]+\/[0-9]{1,3}$/) != null) {
            push(rules, "ip6 daddr " + fakeip6 + " ct state established,related accept comment " + comment);
            push(rules, "ip6 saddr " + fakeip6 + " ct state established,related accept comment " + comment);
        }
    }

    push(rules, "meta l4proto { tcp, udp } th dport 53 ct state established,related accept comment " + comment);
    push(rules, "meta l4proto { tcp, udp } th sport 53 ct state established,related accept comment " + comment);

    if (proxy_mode == "tun") {
        let tun_if = sanitize_offload_ifname(option(settings, "tun_interface", ""), as_string(runtime_constants.TUN_INTERFACE || "tun0"));
        push(rules, "iifname \"" + tun_if + "\" ct state established,related accept comment " + comment);
        push(rules, "oifname \"" + tun_if + "\" ct state established,related accept comment " + comment);
    }

    return rules;
}

function collect_live_fw4_flow_offload_handles_from_listing(listing) {
    let handles = [];
    for (let line in split(as_string(listing || ""), "\n")) {
        if (index(line, "Tachyon: skip flow offload") < 0)
            continue;
        let m = match(line, /# handle ([0-9]+)/);
        if (m)
            push(handles, m[1]);
    }
    return handles;
}

function apply_fw4_offload_batch_commands(commands) {
    if (length(commands) == 0)
        return true;
    let stamp = clock();
    let tmp_path = sprintf("/tmp/tachyon_fw4_offload.%d.%d.nft", stamp[0], stamp[1]);
    if (!write_text_file(tmp_path, join("\n", commands) + "\n")) {
        unlink_file(tmp_path);
        return false;
    }
    let ok = common.command_status_from_args([ "nft", "-f", tmp_path ]) == 0;
    unlink_file(tmp_path);
    return ok;
}

function compile_fw4_flow_offload_include_content(rules) {
    let lines = [ "# Managed by Tachyon - do not edit manually" ];
    // Reverse order because `ruleset-post` runs `insert rule` at chain index 0 sequentially.
    for (let i = length(rules) - 1; i >= 0; i--)
        push(lines, "insert rule inet fw4 forward " + rules[i]);
    return join("\n", lines) + "\n";
}

function fw4_forward_guard_ordered_before_offload(listing) {
    let lines = split(as_string(listing || ""), "\n");
    let flow_idx = -1;
    for (let i = 0; i < length(lines); i++) {
        let line = as_string(lines[i] || "");
        if (index(line, "flow add @ft") >= 0 || index(line, "flow offload @ft") >= 0) {
            flow_idx = i;
            break;
        }
    }
    if (flow_idx < 0)
        return true;

    let has_before = false;
    let has_after = false;
    for (let i = 0; i < length(lines); i++) {
        if (index(as_string(lines[i] || ""), "Tachyon: skip flow offload") < 0)
            continue;
        if (i < flow_idx)
            has_before = true;
        else if (i > flow_idx)
            has_after = true;
    }
    return has_before && !has_after;
}

function sync_fw4_flow_offload_guard_for_settings(settings) {
    let rules = build_fw4_flow_offload_guard_rules(settings);
    let content = compile_fw4_flow_offload_include_content(rules);
    let include_root = fw4_flow_offload_include_root();
    let include_path = fw4_flow_offload_include_path();
    if (getenv("TACHYON_FW4_INCLUDE_ROOT") != null || fs.stat(include_root) != null) {
        unlink_file(fw4_flow_offload_legacy_include_path());
        common.command_status_from_args([ "mkdir", "-p", common.parent_dir(include_path) ]);
        common.write_file(include_path, content);
    }
    let listing = command_output_quiet_from_args([ "nft", "-a", "list", "chain", "inet", "fw4", "forward" ]);
    if (index(listing, "chain forward") >= 0) {
        let commands = [];
        for (let h in collect_live_fw4_flow_offload_handles_from_listing(listing))
            push(commands, "delete rule inet fw4 forward handle " + h);
        for (let i = length(rules) - 1; i >= 0; i--)
            push(commands, "insert rule inet fw4 forward " + rules[i]);
        apply_fw4_offload_batch_commands(commands);
    }
    return true;
}

function sync_fw4_flow_offload_guard() {
    return sync_fw4_flow_offload_guard_for_settings(uci_settings());
}

function remove_fw4_flow_offload_guard() {
    unlink_file(fw4_flow_offload_include_path());
    unlink_file(fw4_flow_offload_legacy_include_path());
    let listing = command_output_quiet_from_args([ "nft", "-a", "list", "chain", "inet", "fw4", "forward" ]);
    if (index(listing, "chain forward") >= 0) {
        let commands = [];
        for (let h in collect_live_fw4_flow_offload_handles_from_listing(listing))
            push(commands, "delete rule inet fw4 forward handle " + h);
        apply_fw4_offload_batch_commands(commands);
    }
    return true;
}

function render_fw4_flow_offload_guard_fixture(path) {
    let data = object_or_empty(common_read_json_file(path));
    let settings = object_or_empty(data.settings);
    let rules = build_fw4_flow_offload_guard_rules(settings);
    print(join("\n", rules), "\n");
    return true;
}

function nft_create_full_runtime_from_uci(rt_table, table, localv4_set, common_set, port_set, ip_port_set, interface_set, fakeip_mark, outbound_mark, fakeip_range, tproxy_port, localv6_set, common6_set, ip_port6_set, fakeip6_range, tproxy6_address) {
    log_debug("Building nftables runtime model");

    if (!nft_prepare_host_networking_from_uci(rt_table, fakeip_mark))
        return false;

    if (can_use_internal_nft_batch()) {
        ensure_kernel_module_quiet("nft_fib_inet");
        if (tproxy_intercept_enabled())
            ensure_kernel_module_quiet("nft_tproxy");
        if (lite_mode_enabled(uci_settings()))
            ensure_kernel_module_quiet("nft_connlimit");
        memory_batch_lines = [];
        memory_batch_mode = "rebuild";
        let built = nft_build_table_rules_from_uci(table, localv4_set, common_set, port_set, ip_port_set, interface_set, fakeip_mark, outbound_mark, fakeip_range, tproxy_port, localv6_set, common6_set, ip_port6_set, fakeip6_range, tproxy6_address);
        let captured = memory_batch_lines;
        memory_batch_lines = null;
        memory_batch_mode = "";
        if (built && apply_memory_batch_lines(captured, false)) {
            sync_fw4_flow_offload_guard();
            return true;
        }
        if (nft_table_present(table))
            nft_delete_table(table);
        NON_INTERVAL_PORT_SETS = {};
    }

    let ok = nft_build_table_rules_from_uci(table, localv4_set, common_set, port_set, ip_port_set, interface_set, fakeip_mark, outbound_mark, fakeip_range, tproxy_port, localv6_set, common6_set, ip_port6_set, fakeip6_range, tproxy6_address);
    if (ok)
        sync_fw4_flow_offload_guard();
    return ok;
}

function nft_rebuild_runtime_from_uci(rt_table, table, localv4_set, common_set, port_set, ip_port_set, interface_set, fakeip_mark, outbound_mark, fakeip_range, tproxy_port, localv6_set, common6_set, ip_port6_set, fakeip6_range, tproxy6_address) {
    log_debug("Applying nftables runtime rules");
    // The table is deleted and rebuilt below; a fail-closed setup stays
    // blocked until the new one is in place.
    kill_switch.hold();

    if (can_use_internal_nft_batch()) {
        let tables_out = "\n" + command_output_quiet_from_args([ "nft", "list", "tables" ]) + "\n";
        if (index(tables_out, "\ntable inet " + as_string(table) + "\n") >= 0 && !nft_delete_table(table))
            return false;
    } else {
        if (nft_table_present(table) && !nft_delete_table(table))
            return false;
    }

    let built = nft_create_full_runtime_from_uci(rt_table, table, localv4_set, common_set, port_set, ip_port_set, interface_set, fakeip_mark, outbound_mark, fakeip_range, tproxy_port, localv6_set, common6_set, ip_port6_set, fakeip6_range, tproxy6_address);
    // The TUN guard follows proxy_mode and Fail-Closed on every rebuild, even
    // while the gate stays closed (stale rules would cut the LAN off in tproxy).
    kill_switch.tun_guard_sync();
    if (built)
        kill_switch.release_if_ready();
    return built;
}

function nft_runtime_signature_from_uci() {
    return print_nft_runtime_signature_from_settings_and_sections(
        uci_settings(),
        uci_sections("section"),
        uci_sections("schedule"),
        uci_sections("profile"),
        uci_sections("guest_mode"),
        uci_sections("server")
    );
}

function fixture_section(path, section_name) {
    let data = object_or_empty(common_read_json_file(path));
    connections.set_item_sections_from_data(data);
    return section_by_name(fixture_section_list(data, "section"), section_name);
}

function fixture_settings(data) {
    return object_or_empty(object_or_empty(data).settings);
}

function nft_runtime_signature_from_fixture(path) {
    let data = object_or_empty(common_read_json_file(path));
    connections.set_item_sections_from_data(data);
    return print_nft_runtime_signature_from_settings_and_sections(
        fixture_settings(data),
        fixture_section_list(data, "section"),
        fixture_section_list(data, "schedule"),
        fixture_section_list(data, "profile"),
        fixture_section_list(data, "guest_mode"),
        fixture_section_list(data, "server")
    );
}

function nft_mangle_chain_text(context, table) {
    if (context.text == null)
        context.text = command_output_from_args([ "nft", "list", "chain", "inet", table, "mangle" ]);
    return context.text;
}

function nft_add_section_source_matchers(section, table, chunk_size_text) {
    let source_values = section_source_ip_values(section);
    if (source_values == "")
        return true;

    let sets = section_priority_sets(section);
    return nft_add_csv_chunks_to_family_sets(source_values, table, sets.sources, sets.sources6, "ips", "", chunk_size_text);
}

// Loads cached community subnet files into nftables. The files are produced by
// the list update and persisted, so this has to work on a reload where /tmp is
// empty and only the /etc copy exists.
//
// This used to live inside the section_needs_priority_sets() branch. That made
// community subnets depend on an unrelated condition: a section with
// community_lists but no ip/port/dscp/source matcher loaded none at all, so the
// rules referenced a set that stayed empty - and nothing was logged, which is
// how it reached a user's router as an unexplained empty set. Per-section sets
// are used when they exist, the shared sets otherwise, exactly like
// nft_add_community_subnet_file_for_section() does further down.
function nft_load_community_subnets(section, table, common_set, common6_set, ip_port_set, ip_port6_set) {
    if (!community_subnets_enabled(section))
        return true;

    let priority = section_needs_priority_sets(section) ? section_priority_sets(section) : null;
    let v4_set = priority ? priority.subnets : default_arg(common_set, "tachyon_subnets");
    let v6_set = priority ? priority.subnets6 : default_arg(common6_set, "tachyon_subnets6");
    let ports_v4 = priority ? priority.ip_ports : ip_port_set;
    let ports_v6 = priority ? priority.ip6_ports : default_arg(ip_port6_set, "tachyon_ip6_ports");
    let udp_ports_v4 = priority ? priority.udp_ip_ports : "";
    let udp_ports_v6 = priority ? priority.udp_ip6_ports : "";

    let ok = true;
    for (let community in connections.community_lists(section)) {
        let service = as_string(community);
        if (service == "") continue;
        if (!rule_config.community_service_has_subnet_list(service)) continue;

        let canonical = (type(rule_config.canonical_community_subnet_service) == "function")
            ? rule_config.canonical_community_subnet_service(service)
            : service;
        let candidates = [
            "/tmp/tachyon-core/rulesets/community-subnets-" + service + ".lst"
        ];
        if (canonical != "" && canonical != service)
            push(candidates, "/tmp/tachyon-core/rulesets/community-subnets-" + canonical + ".lst");
        push(candidates, "/etc/tachyon/rulesets/community-subnets-" + service + ".lst");
        if (canonical != "" && canonical != service)
            push(candidates, "/etc/tachyon/rulesets/community-subnets-" + canonical + ".lst");

        let loaded = false;
        for (let path in candidates) {
            if (helpers.file_is_usable(path, 50)) {
                if (!nft_add_community_subnet_file_to_family_sets(
                        path, table, v4_set, v6_set, service, "5000", ports_v4, ports_v6, udp_ports_v4, udp_ports_v6)) {
                    log_warn("Failed applying community subnets from " + path + " for " + service);
                    ok = false;
                }
                loaded = true;
                break;
            }
        }

        if (!loaded) {
            if (service == "telegram") {
                let v4 = core_ip.DEFAULT_TELEGRAM_SUBNETS || [];
                let v6 = core_ip.DEFAULT_TELEGRAM_SUBNETS6 || [];
                if (length(v4) > 0 && !nft_add_values_to_family_sets(v4, table, v4_set, v6_set, "ips", "", "5000")) {
                    log_warn("Failed applying built-in IPv4 community subnets for telegram");
                    ok = false;
                }
                if (length(v6) > 0 && !nft_add_values_to_family_sets(v6, table, v4_set, v6_set, "ips", "", "5000")) {
                    log_warn("Failed applying built-in IPv6 community subnets for telegram");
                    ok = false;
                }
                loaded = true;
            } else if (service == "discord") {
                let lines = nft_community_subnet_lines("", service, "exclude_cloudflare");
                if (length(lines) > 0 && !nft_add_values_to_family_sets(lines, table, v4_set, v6_set, "ips", "", "5000")) {
                    log_warn("Failed applying built-in community subnets for discord");
                    ok = false;
                }
                if (udp_ports_v4) {
                    let cf_voice = nft_community_subnet_lines("", service, "only_cloudflare");
                    let voice_ports = core_ip.DISCORD_VOICE_PORTS_NFT || "5000-5020, 3478, 19294-19344, 50000-65535";
                    if (!nft_add_values_to_family_sets(cf_voice, table, udp_ports_v4, udp_ports_v6, "ip-port-from-ip", voice_ports, "5000")) {
                        log_warn("Failed applying built-in Discord voice subnets");
                        ok = false;
                    }
                }
                if (ports_v4) {
                    let cf_media = nft_community_subnet_lines("", service, "only_cloudflare");
                    let media_ports = core_ip.DISCORD_MEDIA_PORTS_NFT || "2053, 2083, 2087, 2096, 8443";
                    if (!nft_add_values_to_family_sets(cf_media, table, ports_v4, ports_v6, "ip-port-from-ip", media_ports, "5000")) {
                        log_warn("Failed applying built-in Discord media subnets");
                        ok = false;
                    }
                }
                loaded = true;
            }
        }

        // Out loud, because the failure mode is invisible: the section still
        // applies cleanly, its rules still point at the set, and only the
        // routing quietly stops matching anything.
        if (!loaded)
            log_warn("community subnets for " + service +
                " unavailable (no usable " + candidates[0] +
                " or " + candidates[1] +
                "); section " + as_string(section[".name"]) +
                " gets an empty set until the list update runs");
    }
    return ok;
}

function nft_populate_runtime_set_for_section(section, deferred_sections, table, common_set, port_set, ip_port_set, interface_set, localv4_set, mark, mangle_chain_context, inserted_fully_routed_ips, common6_set, ip_port6_set, localv6_set) {
    if (!bool_option(section, "enabled", true))
        return true;
    if (section_action(section) == "dns" || section_action(section) == "hosts")
        return true;

    let ports = section_rule_ports_csv(section);
    let ip_values = section_rule_condition_csv(section, "ip_cidr", "subnets");
    let sets = section_priority_sets(section);

    if (section_needs_priority_sets(section) &&
        (!nft_create_priority_sets(table, sets) || !nft_add_section_source_matchers(section, table, 5000)))
        return false;

    let fail_policy = lc(trim(option(section, "fail_policy", "keep")));
    if ((deferred_sections[as_string(section[".name"])] || section_is_failed_in_runtime(section[".name"])) && fail_policy != "block" && fail_policy != "direct")
        return true;

    if (section_needs_priority_sets(section)) {
        if (!nft_add_inline_ip_cidr_matchers(ip_values, ports, table, sets.subnets, sets.ip_ports, 5000, sets.subnets6, sets.ip6_ports, sets.udp_ip_ports, sets.udp_ip6_ports))
            return false;

        if (ports != "" && !section_has_destination_matchers(section) &&
            !nft_add_set_elements(table, sets.ports, ports))
            return false;

        // Community subnets are not loaded here. This branch only runs for
        // sections that have priority matchers; they are loaded
        // unconditionally by nft_load_community_subnets() further down.

        // Load subnets from domain_ip_lists into nftables (local files and compiled rulesets)
        let sec_name = as_string(section[".name"]);
        for (let ref in connections.effective_domain_ip_lists(section)) {
            ref = as_string(ref);
            if (ref == "" || substr(ref, 0, 1) != "/") continue;
            if (!helpers.file_is_usable(ref, 0)) continue;
            let data = fs.readfile(ref);
            if (data == null || data == "") continue;
            let subnets = [];
            for (let val in domain_subnet_line_values(data)) {
                if (core_ip.valid_ip_or_cidr(val))
                    push(subnets, val);
            }
            if (length(subnets) > 0) {
                let added = (ports != "")
                    ? nft_add_values_to_section_port_sets(subnets, table, sets, ports, "5000")
                    : nft_add_values_to_family_sets(subnets, table, sets.subnets, sets.subnets6, "ips", "", "5000");
                if (!added)
                    return false;
            }
        }
        let list_json_candidates = [
            "/tmp/tachyon-core/rulesets/" + sec_name + "-lists-ruleset.json",
            "/etc/tachyon/rulesets/" + sec_name + "-lists-ruleset.json",
            "/tmp/tachyon-core/rulesets/" + sec_name + "-remote-subnets-ruleset.json",
            "/etc/tachyon/rulesets/" + sec_name + "-remote-subnets-ruleset.json",
            "/tmp/tachyon-core/rulesets/lists-" + sec_name + ".json",
            "/etc/tachyon/rulesets/lists-" + sec_name + ".json"
        ];
        let processed_list_paths = {};
        for (let jpath in list_json_candidates) {
            if (helpers.file_is_usable(jpath, 10)) {
                let slash = rindex(jpath, "/");
                let bname = slash >= 0 ? substr(jpath, slash + 1) : jpath;
                if (processed_list_paths[bname]) continue;
                processed_list_paths[bname] = true;

                let jdata = fs.readfile(jpath);
                let jobj = null;
                try { jobj = json(jdata); } catch (e) {}
                if (type(jobj) == "object" && type(jobj.rules) == "array") {
                    let jsubnets = [];
                    for (let r in jobj.rules) {
                        if (type(r) == "object" && type(r.ip_cidr) == "array") {
                            for (let cidr in r.ip_cidr) {
                                if (core_ip.valid_ip_or_cidr(cidr))
                                    push(jsubnets, cidr);
                            }
                        }
                    }
                    if (length(jsubnets) > 0) {
                        let added = (ports != "")
                            ? nft_add_values_to_section_port_sets(jsubnets, table, sets, ports, "5000")
                            : nft_add_values_to_family_sets(jsubnets, table, sets.subnets, sets.subnets6, "ips", "", "5000");
                        if (!added)
                            return false;
                    }
                }
            }
        }

        // Load subnets from rule_sets_with_subnets and plain rule_sets into nftables (local JSON and cached rulesets)
        let subnet_refs = [];
        let seen_subnet_refs = {};
        for (let ref in connections.rule_sets_with_subnets(section)) {
            ref = as_string(ref);
            if (ref != "" && seen_subnet_refs[ref] != true) {
                seen_subnet_refs[ref] = true;
                push(subnet_refs, ref);
            }
        }
        for (let ref in section_plain_rule_sets(section)) {
            ref = as_string(ref);
            if (ref != "" && seen_subnet_refs[ref] != true) {
                seen_subnet_refs[ref] = true;
                push(subnet_refs, ref);
            }
        }
        for (let ref in subnet_refs) {
            ref = as_string(ref);
            if (ref == "") continue;
            let ref_hash = core_rulesets.hash12(ref);
            let check_paths = (substr(ref, 0, 1) == "/") ? [
                ref,
                "/tmp/tachyon-core/rulesets/inline-custom-" + ref_hash + "-ruleset.json",
                "/etc/tachyon/rulesets/inline-custom-" + ref_hash + "-ruleset.json"
            ] : [
                "/tmp/tachyon-core/rulesets/inline-custom-" + ref_hash + "-ruleset.json",
                "/etc/tachyon/rulesets/inline-custom-" + ref_hash + "-ruleset.json",
                "/tmp/tachyon-core/rulesets/community-subnets-" + ref + ".lst",
                "/etc/tachyon/rulesets/community-subnets-" + ref + ".lst",
                "/tmp/tachyon-core/rulesets/custom-" + sec_name + ".json",
                "/etc/tachyon/rulesets/custom-" + sec_name + ".json"
            ];
            for (let jpath in check_paths) {
                if (helpers.file_is_usable(jpath, 10)) {
                    if (match(jpath, /\.json$/) != null) {
                        let jdata = fs.readfile(jpath);
                        let jobj = null;
                        try { jobj = json(jdata); } catch (e) {}
                        if (type(jobj) == "object" && type(jobj.rules) == "array") {
                            let jsubnets = [];
                            for (let r in jobj.rules) {
                                if (type(r) == "object" && type(r.ip_cidr) == "array") {
                                    for (let cidr in r.ip_cidr) {
                                        if (core_ip.valid_ip_or_cidr(cidr))
                                            push(jsubnets, cidr);
                                    }
                                }
                            }
                            if (length(jsubnets) > 0) {
                                let added = (ports != "")
                                    ? nft_add_values_to_section_port_sets(jsubnets, table, sets, ports, "5000")
                                    : nft_add_values_to_family_sets(jsubnets, table, sets.subnets, sets.subnets6, "ips", "", "5000");
                                if (!added)
                                    return false;
                            }
                        }
                    } else if (match(jpath, /\.(lst|txt)$/) != null) {
                        let ldata = fs.readfile(jpath);
                        if (ldata != null && ldata != "") {
                            let lsubnets = [];
                            for (let val in domain_subnet_line_values(ldata)) {
                                if (core_ip.valid_ip_or_cidr(val))
                                    push(lsubnets, val);
                            }
                            if (length(lsubnets) > 0) {
                                let added = (ports != "")
                                    ? nft_add_values_to_section_port_sets(lsubnets, table, sets, ports, "5000")
                                    : nft_add_values_to_family_sets(lsubnets, table, sets.subnets, sets.subnets6, "ips", "", "5000");
                                if (!added)
                                    return false;
                            }
                        }
                    }
                    break;
                }
            }
        }

        // For bypass sections with domain matchers, resolve up to 64 configured domains
        // (and high-bandwidth sub-hosts such as speed.<domain> when an apex domain like
        // cloudflare.com is in the bypass list) into the section's priority nftables set.
        // Because bypass sections do not use FakeIP, resolving these domains into the
        // priority set lets their traffic accept directly in the kernel without traversing
        // userspace TProxy when a lower-priority section includes overlapping IP ranges
        // (e.g. community_subnets for cloudflare; Issue #341).
        if (section_priority_action(section) == "bypass") {
            let bypass_domains = [];
            let seen_bypass_doms = {};
            let add_bypass_dom = function(raw_d) {
                let d = lc(trim(as_string(raw_d)));
                if (substr(d, 0, 5) == "full:") d = trim(substr(d, 5));
                else if (substr(d, 0, 7) == "domain:") d = trim(substr(d, 7));
                while (substr(d, 0, 1) == "." || substr(d, 0, 1) == "*") d = substr(d, 1);
                if (d == "" || index(d, ".") < 0 || match(d, /^[a-z0-9.-]+$/) == null) return;
                if (!seen_bypass_doms[d] && length(bypass_domains) < 64) {
                    seen_bypass_doms[d] = true;
                    push(bypass_domains, d);
                }
                if (d == "cloudflare.com" && !seen_bypass_doms["speed.cloudflare.com"] && length(bypass_domains) < 64) {
                    seen_bypass_doms["speed.cloudflare.com"] = true;
                    push(bypass_domains, "speed.cloudflare.com");
                }
            };
            for (let d in nft_csv_values(section_rule_condition_csv(section, "domain", "domains")))
                add_bypass_dom(d);
            for (let d in nft_csv_values(section_rule_condition_csv(section, "domain_suffix", "domains")))
                add_bypass_dom(d);
            for (let d in section_leaf_list_option(section, "user_domains"))
                add_bypass_dom(d);
            for (let ref in connections.effective_domain_ip_lists(section)) {
                if (length(bypass_domains) >= 64) break;
                ref = as_string(ref);
                if (ref != "" && substr(ref, 0, 1) == "/" && helpers.file_is_usable(ref, 0)) {
                    let fdata = fs.readfile(ref);
                    if (fdata != null && fdata != "") {
                        for (let val in domain_subnet_line_values(fdata)) {
                            if (length(bypass_domains) >= 64) break;
                            if (!core_ip.valid_ip_or_cidr(val)) add_bypass_dom(val);
                        }
                    }
                }
            }
            for (let ref in subnet_refs) {
                if (length(bypass_domains) >= 64) break;
                ref = as_string(ref);
                if (ref == "") continue;
                let ref_hash = core_rulesets.hash12(ref);
                let dom_check_paths = (substr(ref, 0, 1) == "/") ? [
                    ref,
                    "/tmp/tachyon-core/rulesets/inline-custom-" + ref_hash + "-ruleset.json",
                    "/etc/tachyon/rulesets/inline-custom-" + ref_hash + "-ruleset.json"
                ] : [
                    "/tmp/tachyon-core/rulesets/inline-custom-" + ref_hash + "-ruleset.json",
                    "/etc/tachyon/rulesets/inline-custom-" + ref_hash + "-ruleset.json",
                    "/tmp/tachyon-core/rulesets/" + sec_name + "-lists-ruleset.json",
                    "/etc/tachyon/rulesets/" + sec_name + "-lists-ruleset.json"
                ];
                for (let dpath in dom_check_paths) {
                    if (!helpers.file_is_usable(dpath, 0)) continue;
                    let ddata = fs.readfile(dpath);
                    if (ddata == null || ddata == "") continue;
                    if (match(dpath, /\.json$/) != null) {
                        let dobj = null;
                        try { dobj = json(ddata); } catch (e) {}
                        if (type(dobj) == "object" && type(dobj.rules) == "array") {
                            for (let r in dobj.rules) {
                                if (length(bypass_domains) >= 64) break;
                                if (type(r) != "object") continue;
                                for (let d in array_or_empty(r.domain)) {
                                    if (length(bypass_domains) >= 64) break;
                                    add_bypass_dom(d);
                                }
                                for (let d in array_or_empty(r.domain_suffix)) {
                                    if (length(bypass_domains) >= 64) break;
                                    add_bypass_dom(d);
                                }
                            }
                        }
                    } else if (match(dpath, /\.(lst|txt)$/) != null) {
                        for (let val in domain_subnet_line_values(ddata)) {
                            if (length(bypass_domains) >= 64) break;
                            if (!core_ip.valid_ip_or_cidr(val)) add_bypass_dom(val);
                        }
                    }
                    break;
                }
            }
            if (length(bypass_domains) > 0 && getenv("TACHYON_SKIP_BYPASS_DNS_RESOLVE") != "1") {
                let resolved_ips = require("nft.bypass_resolve").resolve_bypass_domains(bypass_domains, { log: log_warn }).ips;
                if (length(resolved_ips) > 0) {
                    let added = (ports != "")
                        ? nft_add_values_to_section_port_sets(resolved_ips, table, sets, ports, "5000")
                        : nft_add_values_to_family_sets(resolved_ips, table, sets.subnets, sets.subnets6, "ips", "", "5000");
                    if (!added)
                        return false;
                }
            }
        }
    }


    // Outside the priority branch on purpose: community subnets must not
    // depend on whether the section happens to have priority matchers.
    let community_loaded = true;
    nft_load_community_subnets(section, table, common_set, common6_set, ip_port_set, ip_port6_set) || (community_loaded = false);
    if (!community_loaded)
        return false;
    if (section_action(section) != "dns") {
        let p_action = section_priority_action(section);
        let fr_verdict = p_action == "bypass" ? "bypass" : (p_action == "block" ? "block" : mark);
        for (let source_ip in section_leaf_list_option(section, "fully_routed_ips"))
            if (!nft_ensure_fully_routed_ip_rules_from_chain(source_ip, table, interface_set, localv4_set, localv6_set, fr_verdict, nft_mangle_chain_text(mangle_chain_context, table), inserted_fully_routed_ips))
                return false;
    }

    return true;
}

function nft_add_subnet_file_for_section(section, filepath, table, common_set, ip_port_set, chunk_size_text, common6_set, ip_port6_set) {
    let ports = section_rule_ports_csv(section);
    let sets = section_priority_sets(section);

    if (!section_needs_priority_sets(section))
        return true;

    if (!nft_create_priority_sets(table, sets))
        return false;

    if (ports != "") {
        return nft_add_file_chunks_to_family_sets(filepath, table, sets.ip_ports, sets.ip6_ports, "ip-port-from-ip", ports, chunk_size_text) &&
            nft_add_file_chunks_to_family_sets(filepath, table, sets.udp_ip_ports, sets.udp_ip6_ports, "ip-port-from-ip", ports, chunk_size_text);
    }

    return nft_add_file_chunks_to_family_sets(filepath, table, sets.subnets, sets.subnets6, "ips", "", chunk_size_text);
}

function file_nonempty(path) {
    return helpers.file_is_usable(path, 0);
}

function nft_add_extracted_ruleset_subnets(unscoped_path, scoped_path, label, table, common_set, ip_port_set, chunk_size_text, common6_set, ip_port6_set, udp_scoped_path, udp_ip_port_set, udp_ip_port6_set) {
    let has_entries = false;

    if (file_nonempty(unscoped_path)) {
        if (!nft_add_file_chunks_to_family_sets(unscoped_path, table, common_set, default_arg(common6_set, "tachyon_subnets6"), "ips", "", chunk_size_text))
            return false;
        has_entries = true;
    }

    if (file_nonempty(scoped_path)) {
        if (!nft_add_file_chunks_to_family_sets(scoped_path, table, ip_port_set, default_arg(ip_port6_set, "tachyon_ip6_ports"), "ip-ports", "", chunk_size_text))
            return false;
        has_entries = true;
    }

    if (udp_scoped_path != null && udp_scoped_path != "" && file_nonempty(udp_scoped_path)) {
        if (!nft_add_file_chunks_to_family_sets(udp_scoped_path, table, default_arg(udp_ip_port_set, ip_port_set), default_arg(udp_ip_port6_set, default_arg(ip_port6_set, "tachyon_ip6_ports")), "ip-ports", "", chunk_size_text))
            return false;
        has_entries = true;
    }

    if (!has_entries)
        log_warn(as_string(label) + " has no ip_cidr entries for nftables");

    return true;
}

function nft_valid_extracted_port(value, allow_open) {
    let text = as_string(value);
    let separator = index(text, ":") >= 0 ? ":" : "-";
    if (index(text, separator) < 0)
        return normalize_port_number_value(text) != null;
    let parts = split(text, separator);
    if (length(parts) != 2) return false;
    let first = parts[0] == "" && allow_open ? 1 : normalize_port_number_value(parts[0]);
    let last = parts[1] == "" && allow_open ? 65535 : normalize_port_number_value(parts[1]);
    return first != null && last != null && int(first) <= int(last);
}

function nft_valid_extracted_rule(rule) {
    if (type(rule) != "object") return false;
    for (let key in [ "ip_cidr", "source_ip_cidr", "port", "port_range", "network" ]) {
        if (rule[key] == null) continue;
        let values = type(rule[key]) == "array" ? rule[key] : [ rule[key] ];
        for (let value in values) {
            if (key == "ip_cidr" || key == "source_ip_cidr") {
                if (type(value) != "string" || !core_ip.valid_ip_or_cidr(value)) return false;
            } else if (key == "port" || key == "port_range") {
                if (!nft_valid_extracted_port(value, key == "port_range")) return false;
            } else if (value != "tcp" && value != "udp") {
                return false;
            }
        }
    }
    if (rule.invert != null && type(rule.invert) != "boolean") return false;
    if (rule.type != null && rule.type != "default" && rule.type != "logical") return false;
    if (rule.type == "logical") {
        if ((rule.mode != "and" && rule.mode != "or") || type(rule.rules) != "array") return false;
        for (let child in rule.rules)
            if (!nft_valid_extracted_rule(child)) return false;
    }
    return true;
}

function nft_add_json_ruleset_subnets_for_section(section, json_path, label, table, common_set, ip_port_set, unscoped_path, scoped_path, chunk_size_text, common6_set, ip_port6_set) {
    if (NFT_BATCH_FILE != "") {
        let source = common_read_json_file(json_path);
        if (type(source) != "object" || type(source.rules) != "array") {
            log_warn("Invalid JSON rule set for list replacement: " + as_string(json_path));
            return false;
        }
        for (let rule in source.rules) {
            if (!nft_valid_extracted_rule(rule)) {
                log_warn("Invalid IP/port rule for list replacement: " + as_string(json_path));
                return false;
            }
        }
    }
    let ports = section_rule_ports_csv(section);
    let sets = section_priority_sets(section);

    if (!section_needs_priority_sets(section))
        return true;

    if (!nft_create_priority_sets(table, sets))
        return false;

    let udp_scoped_path = as_string(scoped_path) + ".udp";
    routing_rulesets.extract_ip_cidr_nft_elements(
        json_path,
        unscoped_path,
        scoped_path,
        sprintf("%J", rule_port_values(ports)),
        sprintf("%J", rule_port_ranges(ports)),
        udp_scoped_path
    );

    let sec_proto = lc(trim(option(section, "protocol", "all")));
    let tcp_scoped = sec_proto == "udp" ? "" : scoped_path;
    let udp_scoped = sec_proto == "tcp" ? "" : udp_scoped_path;
    let ok = nft_add_extracted_ruleset_subnets(
        unscoped_path,
        tcp_scoped,
        label,
        table,
        sets.subnets,
        sets.ip_ports,
        chunk_size_text,
        sets.subnets6,
        sets.ip6_ports,
        udp_scoped,
        sets.udp_ip_ports,
        sets.udp_ip6_ports
    );
    unlink_file(udp_scoped_path);
    return ok;
}

function nft_add_community_subnet_file_for_section(section, service, filepath, table, common_set, ip_port_set, interface_set, discord_set, mark, chunk_size_text, common6_set, ip_port6_set, discord6_set) {
    if (!community_subnets_enabled(section))
        return true;

    let ports = section_rule_ports_csv(section);
    let sets = section_priority_sets(section);

    if (section_needs_priority_sets(section) && !nft_create_priority_sets(table, sets))
        return false;

    let common_v4 = section_needs_priority_sets(section) ? sets.subnets : common_set;
    let common_v6 = section_needs_priority_sets(section) ? sets.subnets6 : default_arg(common6_set, "tachyon_subnets6");
    let ip_port_v4 = section_needs_priority_sets(section) ? sets.ip_ports : ip_port_set;
    let ip_port_v6 = section_needs_priority_sets(section) ? sets.ip6_ports : default_arg(ip_port6_set, "tachyon_ip6_ports");

    if (section_needs_priority_sets(section) && ports != "" && !section_has_destination_matchers(section)) {
        let lines = nft_community_subnet_lines(filepath, service, "all");
        return nft_add_values_to_section_port_sets(lines, table, sets, ports, chunk_size_text);
    }

    let udp_port_v4 = section_needs_priority_sets(section) ? sets.udp_ip_ports : "";
    let udp_port_v6 = section_needs_priority_sets(section) ? sets.udp_ip6_ports : "";
    return nft_add_community_subnet_file_to_family_sets(filepath, table, common_v4, common_v6, service, chunk_size_text, ip_port_v4, ip_port_v6, udp_port_v4, udp_port_v6);
}

function nft_add_subnet_file_for_uci_section(section_name, filepath, table, common_set, ip_port_set, chunk_size_text, common6_set, ip_port6_set) {
    return nft_add_subnet_file_for_section(uci_section(section_name), filepath, table, common_set, ip_port_set, chunk_size_text, common6_set, ip_port6_set);
}

function nft_add_json_ruleset_subnets_for_uci_section(section_name, json_path, label, table, common_set, ip_port_set, unscoped_path, scoped_path, chunk_size_text, common6_set, ip_port6_set) {
    return nft_add_json_ruleset_subnets_for_section(uci_section(section_name), json_path, label, table, common_set, ip_port_set, unscoped_path, scoped_path, chunk_size_text, common6_set, ip_port6_set);
}

function nft_add_community_subnet_file_for_uci_section(section_name, service, filepath, table, common_set, ip_port_set, interface_set, discord_set, mark, chunk_size_text, common6_set, ip_port6_set, discord6_set) {
    return nft_add_community_subnet_file_for_section(uci_section(section_name), service, filepath, table, common_set, ip_port_set, interface_set, discord_set, mark, chunk_size_text, common6_set, ip_port6_set, discord6_set);
}

function nft_add_subnet_file_for_fixture_section(fixture_path, section_name, filepath, table, common_set, ip_port_set, chunk_size_text, common6_set, ip_port6_set) {
    return nft_add_subnet_file_for_section(fixture_section(fixture_path, section_name), filepath, table, common_set, ip_port_set, chunk_size_text, common6_set, ip_port6_set);
}

function nft_add_json_ruleset_subnets_for_fixture_section(fixture_path, section_name, json_path, label, table, common_set, ip_port_set, unscoped_path, scoped_path, chunk_size_text, common6_set, ip_port6_set) {
    return nft_add_json_ruleset_subnets_for_section(fixture_section(fixture_path, section_name), json_path, label, table, common_set, ip_port_set, unscoped_path, scoped_path, chunk_size_text, common6_set, ip_port6_set);
}

function nft_add_community_subnet_file_for_fixture_section(fixture_path, section_name, service, filepath, table, common_set, ip_port_set, interface_set, discord_set, mark, chunk_size_text, common6_set, ip_port6_set, discord6_set) {
    return nft_add_community_subnet_file_for_section(fixture_section(fixture_path, section_name), service, filepath, table, common_set, ip_port_set, interface_set, discord_set, mark, chunk_size_text, common6_set, ip_port6_set, discord6_set);
}

function source_aware_dns_values(sections, deferred_sections) {
    let seen = {};
    let values = [];

    for (let section in sections) {
        if (!bool_option(section, "enabled", true) ||
            deferred_sections[as_string(section[".name"])])
            continue;

        let action = section_action(section);

        if (connections.has_dns_matchers(section)) {
            for (let value in nft_csv_values(section_source_ip_values(section))) {
                if (!seen[value]) {
                    seen[value] = true;
                    push(values, value);
                }
            }
            for (let exc in core_ip.normalize_to_cidrs(section_leaf_list_option(section, "excluded_ips"))) {
                if (!seen[exc]) {
                    seen[exc] = true;
                    push(values, exc);
                }
            }
        }

        if (action == "dns" || connections.routed_dns_enabled(section)) {
            for (let value in section_leaf_list_option(section, "fully_routed_ips")) {
                value = trim(as_string(value));
                if (value == "") continue;
                if (core_ip.valid_mac(value)) {
                    for (let res_ip in core_ip.resolve_mac_to_ips(value)) {
                        if (!seen[res_ip]) {
                            seen[res_ip] = true;
                            push(values, res_ip);
                        }
                    }
                } else if (!seen[value]) {
                    seen[value] = true;
                    push(values, value);
                }
            }
            for (let value in nft_csv_values(section_source_ip_values(section))) {
                if (!seen[value]) {
                    seen[value] = true;
                    push(values, value);
                }
            }
        }
    }

    return values;
}

function nft_add_source_aware_dns_sources(sections, deferred_sections, table) {
    let values = source_aware_dns_values(sections, deferred_sections);
    if (length(values) == 0)
        return true;

    if (!nft_create_ipv4_set(table, DNS_SOURCE_SET) || !nft_create_ipv6_set(table, DNS_SOURCE6_SET))
        return false;

    return nft_add_csv_chunks_to_family_sets(
        join(",", values),
        table,
        DNS_SOURCE_SET,
        DNS_SOURCE6_SET,
        "ips",
        "",
        5000
    );
}

// Prepare only destination sets owned by list updates. Sources, manual ports,
// dynamic DNS sets, quotas and chains are deliberately left intact. All source
// importers append to the same transaction after these resets and inline rules.
function nft_prepare_list_refresh(sections, table, common_set, common6_set, ip_port_set, ip_port6_set) {
    if (NFT_BATCH_FILE == "" || !nft_table_present(table))
        return false;
    let names = [ common_set, common6_set, ip_port_set, ip_port6_set ];
    let metadata = null;
    try { metadata = json(command_output_quiet_from_args([ "nft", "-j", "-t", "list", "table", "inet", table ])); } catch (e) {}
    if (type(metadata) != "object" || type(metadata.nftables) != "array")
        return false;
    // Include existing destination sets even if their last source/section was
    // removed. Such sets may still be referenced by the current runtime rules.
    for (let item in metadata.nftables) {
        let name = as_string(object_or_empty(item.set).name);
        if (match(name, /^tachyon_rule_.*_(subnets|subnets6|ip_ports|ip6_ports|udp_ip_ports|udp_ip6_ports)$/))
            push(names, name);
    }
    for (let section in sections) {
        if (!bool_option(section, "enabled", true) || !section_needs_priority_sets(section))
            continue;
        let sets = section_priority_sets(section);
        if (!nft_create_priority_sets(table, sets))
            return false;
        for (let key in [ "subnets", "subnets6", "ip_ports", "ip6_ports", "udp_ip_ports", "udp_ip6_ports" ])
            push(names, sets[key]);
    }
    let seen = {};
    for (let name in names) {
        if (seen[name]) continue;
        seen[name] = true;
        if (!run_args([ "nft", "flush", "set", "inet", table, name ]))
            return false;
    }
    for (let section in sections) {
        if (!bool_option(section, "enabled", true) || !section_needs_priority_sets(section))
            continue;
        let sets = section_priority_sets(section);
        if (!nft_add_inline_ip_cidr_matchers(section_rule_condition_csv(section, "ip_cidr", "subnets"),
                section_rule_ports_csv(section), table, sets.subnets, sets.ip_ports, 5000,
                sets.subnets6, sets.ip6_ports, sets.udp_ip_ports, sets.udp_ip6_ports))
            return false;
    }
    return true;
}

function nft_commit_list_refresh(prefix, additions) {
    if (NFT_BATCH_FILE != "")
        return false;
    let reset = fs.readfile(prefix);
    let data = fs.readfile(additions);
    if (reset == null || data == null)
        return false;

    let lines = split(reset, "\n");
    for (let line in split(data, "\n"))
        push(lines, line);

    let parsed = parse_nft_batch_add_commands(lines, true);
    let setup_cmds = [];
    let target_order = [];
    let targets = {};
    let created_sets = {};
    let ensure_target = function(table, set_name) {
        let key = table + " " + set_name;
        if (targets[key] == null) {
            let g = parsed.groups[key];
            targets[key] = {
                table,
                set: set_name,
                has_flush: false,
                entries: g ? g.entries : []
            };
            push(target_order, key);
        }
        return targets[key];
    };

    for (let cmd in parsed.other_cmds) {
        let m_flush = match(cmd, /^flush set inet ([^ ]+) ([^ ]+)$/);
        if (m_flush) {
            let t = ensure_target(m_flush[1], m_flush[2]);
            t.has_flush = true;
            continue;
        }
        let m_create = match(cmd, /^(add|create) set inet ([^ ]+) ([^ ]+) /);
        if (m_create)
            created_sets[m_create[2] + " " + m_create[3]] = true;
        push(setup_cmds, cmd);
    }
    for (let key in parsed.order) {
        let g = parsed.groups[key];
        ensure_target(g.table, g.set);
    }

    // Verify every target set exists in its table before modifying any live set,
    // so an invalid target fails atomically without leaving partial flushes.
    let present_sets = {};
    let checked_tables = {};
    for (let key in target_order) {
        let t = targets[key];
        if (!checked_tables[t.table]) {
            checked_tables[t.table] = true;
            let raw_meta = as_string(command_output_quiet_from_args([ "nft", "-j", "-t", "list", "table", "inet", t.table ]) || "");
            let meta = null;
            try { meta = json(raw_meta); } catch (e) {}
            if (type(meta) != "object" || type(meta.nftables) != "array") {
                log_warn("List refresh aborted: table unavailable inet " + t.table);
                return false;
            }
            for (let item in meta.nftables) {
                let sname = as_string(object_or_empty(item.set).name);
                if (sname != "")
                    present_sets[t.table + " " + sname] = true;
            }
        }
        if (present_sets[key] != true && created_sets[key] != true) {
            log_warn("List refresh aborted: target set missing inet " + t.table + " " + t.set);
            return false;
        }
    }

    if (length(setup_cmds) > 0 && !apply_single_nft_batch_file(setup_cmds)) {
        log_warn("List refresh failed applying base setup commands");
        return false;
    }

    let chunk_size = effective_nft_chunk_size();
    let skip_enabled = as_string(getenv("TACHYON_NFT_SKIP_UNCHANGED") || "1") != "0";
    let skip_min_raw = trim(as_string(getenv("TACHYON_NFT_SKIP_UNCHANGED_MIN") || "1000"));
    let skip_min = match(skip_min_raw, /^[0-9]+$/) != null ? int(skip_min_raw, 10) : 1000;

    for (let key in target_order) {
        let t = targets[key];
        let entries = t.entries;

        if (skip_enabled && !is_ipv6_set_name(t.set) && length(entries) >= skip_min) {
            let desired = [];
            let all_ipv4 = true;
            for (let entry in entries) {
                let iv = ipv4_entry_to_interval(entry);
                if (iv == null) {
                    all_ipv4 = false;
                    break;
                }
                push(desired, iv);
            }
            if (all_ipv4) {
                let desired_sig = canonicalize_ipv4_intervals(desired);
                let live_sig = current_nft_ipv4_set_signature(t.table, t.set);
                if (live_sig != null && live_sig == desired_sig)
                    continue;
            }
        }

        if (length(entries) == 0) {
            if (t.has_flush && !apply_single_nft_batch_file([ "flush set inet " + t.table + " " + t.set ])) {
                log_warn("List refresh failed flushing set inet " + t.table + " " + t.set);
                return false;
            }
            continue;
        }

        if (!is_ipv6_set_name(t.set))
            entries = merge_ipv4_batch_entries(entries);

        if (!is_ipv6_set_name(t.set) && length(entries) > chunk_size) {
            let chunks = split_array_chunks(entries, chunk_size);
            for (let i = 0; i < length(chunks); i++) {
                let cmds = [];
                if (i == 0 && t.has_flush)
                    push(cmds, "flush set inet " + t.table + " " + t.set);
                push(cmds, "add element inet " + t.table + " " + t.set + " { " + join(", ", chunks[i]) + " }");
                if (!apply_single_nft_batch_file(cmds)) {
                    log_warn("List refresh failed for set inet " + t.table + " " + t.set);
                    return false;
                }
            }
        } else {
            let cmds = [];
            if (t.has_flush)
                push(cmds, "flush set inet " + t.table + " " + t.set);
            push(cmds, "add element inet " + t.table + " " + t.set + " { " + join(", ", entries) + " }");
            if (!apply_single_nft_batch_file(cmds)) {
                log_warn("List refresh failed for set inet " + t.table + " " + t.set);
                return false;
            }
        }
    }
    return true;
}

function nft_populate_runtime_sets_from_sections(sections, populate_enabled, deferred_section_names, table, common_set, port_set, ip_port_set, interface_set, localv4_set, mark, common6_set, ip_port6_set, localv6_set) {
    if (!arg_bool(populate_enabled))
        return true;

    let deferred_sections = word_set(deferred_section_names);
    let mangle_chain_context = {};
    let inserted_fully_routed_ips = {};

    if (!nft_add_source_aware_dns_sources(sections, deferred_sections, table))
        return false;

    for (let section in sections) {
        let p_action = section_priority_action(section);
        if (p_action != "bypass" && p_action != "block")
            continue;
        if (!nft_populate_runtime_set_for_section(section, deferred_sections, table, common_set, port_set, ip_port_set, interface_set, localv4_set, mark, mangle_chain_context, inserted_fully_routed_ips, common6_set, ip_port6_set, localv6_set))
            return false;
    }

    for (let section in sections) {
        let p_action = section_priority_action(section);
        if (p_action == "bypass" || p_action == "block")
            continue;
        if (!nft_populate_runtime_set_for_section(section, deferred_sections, table, common_set, port_set, ip_port_set, interface_set, localv4_set, mark, mangle_chain_context, inserted_fully_routed_ips, common6_set, ip_port6_set, localv6_set))
            return false;
    }

    return true;
}

function nft_populate_runtime_sets_from_uci(populate_enabled, deferred_section_names, table, common_set, port_set, ip_port_set, interface_set, localv4_set, mark, common6_set, ip_port6_set, localv6_set) {
    if (!arg_bool(populate_enabled))
        return true;

    let rebuild_table = function() {
        let rt_table = getenv("RT_TABLE_NAME") || "tachyon";
        let localv4 = default_arg(localv4_set, "localv4");
        let common_set_eff = default_arg(common_set, "tachyon_subnets");
        let port = default_arg(port_set, "tachyon_ports");
        let ip_port = default_arg(ip_port_set, "tachyon_ip_ports");
        let iface = default_arg(interface_set, "tachyon_interfaces");
        let fmark = default_arg(mark, DEFAULT_FAKEIP_MARK);
        let settings = uci_settings();
        let eff_v6 = common.resolve_effective_ipv6_state(settings);
        let omark = as_string(runtime_constants.OUTBOUND_MARK || "0x08000000");
        let frange4 = trim(option(settings, "fakeip_inet4_range", "")) || "198.18.0.0/15";
        let tport = as_string(runtime_constants.TPROXY_INBOUND_PORT);
        let localv6 = default_arg(localv6_set, "localv6");
        let common6 = default_arg(common6_set, "tachyon_subnets6");
        let ip_port6 = default_arg(ip_port6_set, "tachyon_ip6_ports");
        let frange6 = trim(option(settings, "fakeip_inet6_range", "")) || "fc00::/18";
        let taddr6 = eff_v6.ipv6_active ? as_string(runtime_constants.TPROXY_INBOUND6_ADDRESS || "::1") : "off";
        return nft_rebuild_runtime_from_uci(rt_table, table, localv4, common_set_eff, port, ip_port, iface, fmark, omark, frange4, tport, localv6, common6, ip_port6, frange6, taddr6);
    };

    let table_existed = nft_table_present(table);
    if (!table_existed) {
        log_warn("nft_populate_runtime_sets_from_uci: Table " + table + " does not exist. Rebuilding firewall rules dynamically.");
        rebuild_table();
    }

    let sections = uci_sections("section");
    if (can_use_internal_nft_batch()) {
        memory_batch_lines = [];
        memory_batch_mode = "populate";
        let pop_ok = nft_populate_runtime_sets_from_sections(sections, populate_enabled, deferred_section_names, table, common_set, port_set, ip_port_set, interface_set, localv4_set, mark, common6_set, ip_port6_set, localv6_set);
        let captured = memory_batch_lines;
        memory_batch_lines = null;
        memory_batch_mode = "";
        if (!pop_ok) {
            log_warn("nft_populate_runtime_sets_from_uci: failed preparing runtime sets; aborting batch apply");
            return false;
        }
        if (apply_memory_batch_lines(captured, true))
            return true;
        if (!table_existed) {
            log_warn("nft_populate_runtime_sets_from_uci: failed applying batched runtime sets");
            return false;
        }
        log_warn("nft_populate_runtime_sets_from_uci: batched set update failed on existing table " + table + "; rebuilding table and retrying once");
        NFT_BATCH_SET_METADATA = {};
        if (!rebuild_table())
            return false;
        memory_batch_lines = [];
        memory_batch_mode = "populate";
        let retry_ok = nft_populate_runtime_sets_from_sections(sections, populate_enabled, deferred_section_names, table, common_set, port_set, ip_port_set, interface_set, localv4_set, mark, common6_set, ip_port6_set, localv6_set);
        let captured_retry = memory_batch_lines;
        memory_batch_lines = null;
        memory_batch_mode = "";
        if (!retry_ok || !apply_memory_batch_lines(captured_retry, true)) {
            log_warn("nft_populate_runtime_sets_from_uci: failed applying batched runtime sets after table rebuild");
            return false;
        }
        return true;
    }

    if (nft_populate_runtime_sets_from_sections(sections, populate_enabled, deferred_section_names, table, common_set, port_set, ip_port_set, interface_set, localv4_set, mark, common6_set, ip_port6_set, localv6_set))
        return true;
    if (!table_existed)
        return false;
    log_warn("nft_populate_runtime_sets_from_uci: set update failed on existing table " + table + "; rebuilding table and retrying once");
    NFT_BATCH_SET_METADATA = {};
    if (!rebuild_table())
        return false;
    return nft_populate_runtime_sets_from_sections(sections, populate_enabled, deferred_section_names, table, common_set, port_set, ip_port_set, interface_set, localv4_set, mark, common6_set, ip_port6_set, localv6_set);
}

function nft_populate_runtime_sets_fixture(path, populate_enabled, deferred_section_names, table, common_set, port_set, ip_port_set, interface_set, localv4_set, mark, common6_set, ip_port6_set, localv6_set) {
    let data = object_or_empty(common_read_json_file(path));
    connections.set_item_sections_from_data(data);
    return nft_populate_runtime_sets_from_sections(fixture_section_list(data, "section"), populate_enabled, deferred_section_names, table, common_set, port_set, ip_port_set, interface_set, localv4_set, mark, common6_set, ip_port6_set, localv6_set);
}

let mode = ARGV[0] || "";

if (mode == "text-list-to-csv")
    text_list_to_csv(ARGV[1], ARGV[2]);
else if (mode == "csv-to-json-array")
    csv_to_json_array(ARGV[1]);
else if (mode == "cache-path")
    cache_path(ARGV[1], ARGV[2], ARGV[3], ARGV[4], ARGV[5], ARGV[6]);
else if (mode == "list-value-to-csv")
    list_value_csv(ARGV[1]);
else if (mode == "csv-list-contains")
    exit(csv_list_contains(ARGV[1], ARGV[2]) ? 0 : 1);
else if (mode == "domain-subnet-text-csv")
    domain_subnet_text_csv(ARGV[1], ARGV[2]);
else if (mode == "combined-domain-text-csv")
    combined_domain_text_csv(ARGV[1], ARGV[2]);
else if (mode == "combined-domain-csv")
    combined_domain_csv(ARGV[1], ARGV[2]);
else if (mode == "rule-condition-csv")
    rule_condition_csv(ARGV[1], ARGV[2], ARGV[3], ARGV[4], ARGV[5], ARGV[6], ARGV[7], ARGV[8]);
else if (mode == "legacy-condition-csv")
    legacy_condition_csv(ARGV[1], ARGV[2], ARGV[3], ARGV[4], ARGV[5]);
else if (mode == "domain-subnet-file-csv")
    domain_subnet_file_csv(ARGV[1], ARGV[2]);
else if (mode == "split-domain-subnet-file")
    split_domain_subnet_file(ARGV[1], ARGV[2], ARGV[3]);
else if (mode == "normalize-port-condition-for-nft")
    normalize_port_condition_for_nft(ARGV[1]);
else if (mode == "rule-ports-csv")
    rule_ports_csv(ARGV[1], ARGV[2]);
else if (mode == "csv-to-lines-file")
    csv_to_lines_file(ARGV[1], ARGV[2]);
else if (mode == "nft-create-runtime-base")
    exit(nft_create_runtime_base(ARGV[1], ARGV[2], ARGV[3], ARGV[4], ARGV[5], ARGV[6], ARGV[7], ARGV[8], ARGV[9], ARGV[10], ARGV[11], ARGV[12], ARGV[13], ARGV[14], ARGV[15], ARGV[16], ARGV[17], ARGV[18], ARGV[19] || "", ARGV[20] || "", ARGV[21] || "", ARGV[22] || "", ARGV[23] || "", ARGV[24] || "") ? 0 : 1);
else if (mode == "nft-create-runtime-base-from-uci")
    exit(nft_create_runtime_base_from_uci(ARGV[1], ARGV[2], ARGV[3], ARGV[4], ARGV[5], ARGV[6], ARGV[7], ARGV[8], ARGV[9], ARGV[10], ARGV[11], ARGV[12], ARGV[13], ARGV[14], ARGV[15]) ? 0 : 1);
else if (mode == "nft-create-runtime-output-rules")
    exit(nft_create_runtime_output_rules(ARGV[1], ARGV[2], ARGV[3], ARGV[4], ARGV[5], ARGV[6], ARGV[7], ARGV[8], ARGV[9], ARGV[10], ARGV[11]) ? 0 : 1);
else if (mode == "nft-add-section-priority-rules-fixture")
    exit(nft_add_section_priority_rules_from_sections(fixture_section_list(object_or_empty(common_read_json_file(ARGV[1])), "section"), ARGV[2], ARGV[3], ARGV[4], ARGV[5], ARGV[6]) ? 0 : 1);
else if (mode == "nft-add-schedule-rules-fixture")
    exit(nft_add_schedule_rules_from_schedules(fixture_section_list(object_or_empty(common_read_json_file(ARGV[1])), "schedule"), fixture_section_list(object_or_empty(common_read_json_file(ARGV[1])), "section"), ARGV[2], fixture_section_list(object_or_empty(common_read_json_file(ARGV[1])), "profile")) ? 0 : 1);
else if (mode == "nft-add-dns-block-rules-fixture")
    exit(nft_add_dns_block_rules_from_schedules(fixture_section_list(object_or_empty(common_read_json_file(ARGV[1])), "schedule"), ARGV[2], fixture_section_list(object_or_empty(common_read_json_file(ARGV[1])), "profile")) ? 0 : 1);
else if (mode == "nft-add-guest-mode-rules-from-uci")
    exit(nft_add_guest_mode_rules_from_uci(ARGV[1], ARGV[2], ARGV[3], ARGV[4], ARGV[5]) ? 0 : 1);
else if (mode == "nft-add-guest-mode-rules-fixture")
    exit(nft_add_guest_mode_rules(fixture_section_list(object_or_empty(common_read_json_file(ARGV[1])), "guest_mode"), ARGV[2], ARGV[3], ARGV[4], ARGV[5], ARGV[6]) ? 0 : 1);
else if (mode == "nft-create-full-runtime-from-uci") {
    let v6_off = length(ARGV) >= 22 ? 22 : 12;
    exit(nft_create_full_runtime_from_uci(ARGV[1], ARGV[2], ARGV[3], ARGV[4], ARGV[5], ARGV[6], ARGV[7], ARGV[8], ARGV[9], ARGV[10], ARGV[11], ARGV[v6_off], ARGV[v6_off + 1], ARGV[v6_off + 2], ARGV[v6_off + 3], ARGV[v6_off + 4]) ? 0 : 1);
}
else if (mode == "nft-rebuild-runtime-from-uci") {
    let v6_off = length(ARGV) >= 22 ? 22 : 12;
    exit(nft_rebuild_runtime_from_uci(ARGV[1], ARGV[2], ARGV[3], ARGV[4], ARGV[5], ARGV[6], ARGV[7], ARGV[8], ARGV[9], ARGV[10], ARGV[11], ARGV[v6_off], ARGV[v6_off + 1], ARGV[v6_off + 2], ARGV[v6_off + 3], ARGV[v6_off + 4]) ? 0 : 1);
}
else if (mode == "nft-prepare-chunks")
    nft_prepare_chunks(ARGV[1], ARGV[2], ARGV[3] || "", ARGV[4], ARGV[5], ARGV[6]);
else if (mode == "nft-add-file-chunks-to-set")
    exit(nft_add_file_chunks_to_set(ARGV[1], ARGV[2], ARGV[3], ARGV[4], ARGV[5] || "", ARGV[6]) ? 0 : 1);
else if (mode == "nft-add-subnet-file-for-uci-section")
    exit(nft_add_subnet_file_for_uci_section(ARGV[1], ARGV[2], ARGV[3], ARGV[4], ARGV[5], ARGV[6], ARGV[7], ARGV[8]) ? 0 : 1);
else if (mode == "nft-add-json-ruleset-subnets-for-uci-section")
    exit(nft_add_json_ruleset_subnets_for_uci_section(ARGV[1], ARGV[2], ARGV[3], ARGV[4], ARGV[5], ARGV[6], ARGV[7], ARGV[8], ARGV[9], ARGV[10], ARGV[11]) ? 0 : 1);
else if (mode == "nft-add-community-subnet-file-for-uci-section")
    exit(nft_add_community_subnet_file_for_uci_section(ARGV[1], ARGV[2], ARGV[3], ARGV[4], ARGV[5], ARGV[6], ARGV[7], ARGV[8], ARGV[9], ARGV[10], ARGV[11], ARGV[12], ARGV[13]) ? 0 : 1);
else if (mode == "nft-add-subnet-file-for-section-fixture")
    exit(nft_add_subnet_file_for_fixture_section(ARGV[1], ARGV[2], ARGV[3], ARGV[4], ARGV[5], ARGV[6], ARGV[7], ARGV[8], ARGV[9]) ? 0 : 1);
else if (mode == "nft-add-json-ruleset-subnets-for-section-fixture")
    exit(nft_add_json_ruleset_subnets_for_fixture_section(ARGV[1], ARGV[2], ARGV[3], ARGV[4], ARGV[5], ARGV[6], ARGV[7], ARGV[8], ARGV[9], ARGV[10], ARGV[11], ARGV[12]) ? 0 : 1);
else if (mode == "nft-add-community-subnet-file-for-section-fixture")
    exit(nft_add_community_subnet_file_for_fixture_section(ARGV[1], ARGV[2], ARGV[3], ARGV[4], ARGV[5], ARGV[6], ARGV[7], ARGV[8], ARGV[9], ARGV[10], ARGV[11], ARGV[12], ARGV[13], ARGV[14]) ? 0 : 1);
else if (mode == "nft-prepare-list-refresh")
    exit(nft_prepare_list_refresh(uci_sections("section"), ARGV[1], ARGV[2], ARGV[3], ARGV[4], ARGV[5]) ? 0 : 1);
else if (mode == "nft-prepare-list-refresh-fixture")
    exit(nft_prepare_list_refresh(fixture_section_list(object_or_empty(common_read_json_file(ARGV[1])), "section"), ARGV[2], ARGV[3], ARGV[4], ARGV[5], ARGV[6]) ? 0 : 1);
else if (mode == "nft-commit-list-refresh")
    exit(nft_commit_list_refresh(ARGV[1], ARGV[2]) ? 0 : 1);
else if (mode == "nft-populate-runtime-sets-from-uci")
    exit(nft_populate_runtime_sets_from_uci(ARGV[1], ARGV[2], ARGV[3], ARGV[4], ARGV[5], ARGV[6], ARGV[7], ARGV[8], ARGV[9], ARGV[10], ARGV[11], ARGV[12]) ? 0 : 1);
else if (mode == "nft-populate-runtime-sets-fixture")
    exit(nft_populate_runtime_sets_fixture(ARGV[1], ARGV[2], ARGV[3], ARGV[4], ARGV[5], ARGV[6], ARGV[7], ARGV[8], ARGV[9], ARGV[10], ARGV[11], ARGV[12], ARGV[13]) ? 0 : 1);
else if (mode == "nft-runtime-signature")
    exit(nft_runtime_signature_from_uci() ? 0 : 1);
else if (mode == "nft-runtime-signature-fixture")
    exit(nft_runtime_signature_from_fixture(ARGV[1]) ? 0 : 1);
else if (mode == "nft-table-present-fixture")
    exit(nft_table_present(ARGV[1]) ? 0 : 1);
else if (mode == "ensure-tproxy-route-rule")
    exit(ensure_tproxy_route_rule(ARGV[1], ARGV[2], ARGV[3]) ? 0 : 1);
else if (mode == "tproxy-route-present")
    exit(tproxy_route_present(ARGV[1]) ? 0 : 1);
else if (mode == "tproxy-route4-present")
    exit(tproxy_route4_present(ARGV[1]) ? 0 : 1);
else if (mode == "tproxy-route6-present")
    exit(tproxy_route6_present(ARGV[1]) ? 0 : 1);
else if (mode == "tproxy-marking-rule-present")
    exit(tproxy_marking_rule_present(ARGV[1], ARGV[2]) ? 0 : 1);
else if (mode == "tproxy-marking-rule4-present")
    exit(tproxy_marking_rule4_present(ARGV[1], ARGV[2]) ? 0 : 1);
else if (mode == "tproxy-marking-rule6-present")
    exit(tproxy_marking_rule6_present(ARGV[1], ARGV[2]) ? 0 : 1);
else if (mode == "tproxy-route-rule-present")
    exit(tproxy_route_rule_present(ARGV[1], ARGV[2]) ? 0 : 1);
else if (mode == "ensure-bridge-netfilter-disabled")
    exit(ensure_bridge_netfilter_disabled() ? 0 : 1);
else if (mode == "nft-enable-router-output-intercept")
    exit(nft_enable_router_output_intercept(ARGV[1], ARGV[2], ARGV[3], ARGV[4]) ? 0 : 1);
else if (mode == "nft-disable-router-output-intercept")
    exit(nft_disable_router_output_intercept(ARGV[1]) ? 0 : 1);
else if (mode == "nft-sync-router-output-intercept")
    exit(nft_sync_router_output_intercept(ARGV[1], ARGV[2], ARGV[3]) ? 0 : 1);
else if (mode == "nft-insert-fully-routed-ip-rules")
    exit(nft_insert_fully_routed_ip_rules(ARGV[1], ARGV[2], ARGV[3], ARGV[4], ARGV[5], ARGV[6]) ? 0 : 1);
else if (mode == "apply-connection-tuning")
    exit(apply_connection_tuning() ? 0 : 1);
else if (mode == "sync-server-firewall-uci-rules") {
    sync_server_firewall_uci_rules();
    exit(0);
}
else if (mode == "nft-sync-dnat-sets") {
    exit(nft_sync_dnat_sets(ARGV[1] || getenv("NFT_TABLE_NAME") || "TachyonTable") ? 0 : 1);
}
else if (mode == "sync-fw4-flow-offload-guard")
    exit(sync_fw4_flow_offload_guard() ? 0 : 1);
else if (mode == "remove-fw4-flow-offload-guard")
    exit(remove_fw4_flow_offload_guard() ? 0 : 1);
else if (mode == "render-fw4-flow-offload-guard-fixture")
    exit(render_fw4_flow_offload_guard_fixture(ARGV[1]) ? 0 : 1);
else if (mode == "check-fw4-flow-offload-order") {
    let listing_path = trim(as_string(ARGV[1] || ""));
    let listing = listing_path != ""
        ? as_string(fs.readfile(listing_path) || "")
        : command_output_quiet_from_args([ "nft", "-a", "list", "chain", "inet", "fw4", "forward" ]);
    exit(fw4_forward_guard_ordered_before_offload(listing) ? 0 : 1);
}
else {
    warn("Usage: nft/apply.uc <operation> ...\n");
    exit(1);
}
