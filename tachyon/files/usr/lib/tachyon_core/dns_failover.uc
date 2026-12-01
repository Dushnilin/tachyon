#!/usr/bin/env ucode

let fs = require("fs");
let uci_core = require("core.uci");
let common = require("core.common");
let core_ip = require("core.ip");
let runtime_dns = require("tachyon_core.dns");

const CONFIG_NAME = getenv("TACHYON_CONFIG_NAME") || "tachyon";
const LIB_DIR = getenv("TACHYON_LIB") || "/usr/lib/tachyon";
const RUNTIME_STATE_DIR = getenv("TACHYON_RUNTIME_STATE_DIR") || "/var/run/tachyon";
const STATE_FILE = getenv("TACHYON_DNS_FAILOVER_STATE_FILE") || RUNTIME_STATE_DIR + "/dns-failover.json";
const PID_FILE = getenv("TACHYON_DNS_FAILOVER_PID_FILE") || RUNTIME_STATE_DIR + "/dns-failover.pid";
const DNS_FAILOVER_UC = getenv("TACHYON_DNS_FAILOVER_UC") || LIB_DIR + "/tachyon_core/dns_failover.uc";
const SERVICE_BIN = getenv("TACHYON_BIN") || "/usr/bin/tachyon";
const CHECK_DOMAIN = "example.com";

let as_string = common.as_string;
let shell_quote = common.shell_quote;
let command_from_args = common.command_from_args;
let command_status = common.command_status;
let command_success_from_args = common.command_success_from_args;
let command_output_from_args = common.command_output_from_args;
let remove_file = common.remove_file;
let file_first_line = common.file_first_line;

function settings() {
    return common.object_or_empty(uci_core.get_all(CONFIG_NAME, "settings"));
}

let ensure_dir = common.ensure_dir;

function write_state(path, value) {
    if (!ensure_dir(RUNTIME_STATE_DIR))
        return false;
    let stamp = clock();
    let temporary = as_string(path) + ".tmp." + as_string(stamp[0]) + "." + as_string(stamp[1]);
    if (!common.write_json_file(temporary, value))
        return false;
    if (!fs.rename(temporary, path)) {
        remove_file(temporary);
        return false;
    }
    return true;
}

function log_message(message, level) {
    command_success_from_args([ "logger", "-t", "tachyon", "[" + as_string(level || "info") + "] DNS failover: " + as_string(message) ]);
}

function duration_milliseconds(value, fallback) {
    let rest = as_string(value);
    let total = 0.0;
    let units = { ns: 0.000001, us: 0.001, ms: 1, s: 1000, m: 60000, h: 3600000, d: 86400000 };
    while (rest != "") {
        let matched = match(rest, /^([0-9]+(\.[0-9]+)?)(ns|us|ms|s|m|h|d)/);
        if (!matched)
            return fallback;
        total += (matched[1] * 1) * units[matched[3]];
        rest = substr(rest, length(matched[0]));
    }
    return total > 0 ? int(total + 0.5) : fallback;
}

function duration_seconds(value, fallback) {
    let milliseconds = duration_milliseconds(value, fallback * 1000);
    return int((milliseconds + 999) / 1000);
}

// What the probe saw on its last failed attempt, per kind. Kept so the
// "servers are unavailable" warning can say *why* instead of leaving a report
// with nothing to act on (issue #84).
let PROBE_DETAIL = { bootstrap: "", main: "" };

function probe_timeout(settings_value) {
    // 5s, not 2s. The health inbound resolves a DoH server through the proxy
    // transport, so this budget is really "how long the transport gets to
    // answer". A 2s one-shot budget reported a merely slow path as a dead
    // resolver, and since strikes are reset on any success that false failure
    // still had to repeat before it counted - which is exactly the shape issue
    // #84 reported.
    let t = duration_seconds(settings_value, 5);
    return t < 3 ? 3 : t;
}

// Keeps a probe failure readable: the raw dig output can be several lines and a
// warning has to stay one line long. Declared before its caller because ucode
// resolves a call target when the callee is defined, not when the caller is.
function probe_output_digest(value) {
    let text = trim(as_string(value == null ? "" : value));
    if (text == "") return "(empty)";
    text = replace(text, /\r?\n/, " | ");
    if (length(text) > 200) text = substr(text, 0, 200) + "...";
    return text;
}

function probe_port(kind, index_value, timeout_seconds) {
    let port = as_string(runtime_dns.health_port(kind, index_value));
    let t_sec = int(timeout_seconds || 5);
    if (t_sec < 1) t_sec = 1;
    let bound_sec = t_sec * 2 + 2;
    let prefix = common.timeout_prefix();
    let prefix_str = length(prefix) > 0 ? join(" ", prefix) + " " + as_string(bound_sec) + " " : "";
    let dig_cmd = prefix_str + "dig -p " + port + " @" + runtime_dns.DNS_HEALTH_ADDRESS +
        " " + CHECK_DOMAIN + " A +short +time=" + as_string(t_sec) + " +timeout=" + as_string(t_sec) + " +tries=2 </dev/null 2>/dev/null";
    let output = common.command_output(dig_cmd);
    for (let line in split(output, "\n"))
        if (core_ip.valid_ipv4(trim(as_string(line)))) {
            PROBE_DETAIL[kind] = "ok";
            return true;
        }
    // Two attempts, because one lost packet is not a dead resolver.
    PROBE_DETAIL[kind] = "port " + port + " no A for " + CHECK_DOMAIN + " in " +
        as_string(t_sec) + "s x2; dig said: " + probe_output_digest(output);
    return false;
}

function probe_canonical_main(timeout_seconds) {
    let port = as_string(runtime_dns.health_port("active", 0));
    let t_sec = int(timeout_seconds || 5);
    if (t_sec < 1) t_sec = 1;
    let bound_sec = t_sec * 2 + 2;
    let prefix = common.timeout_prefix();
    let prefix_str = length(prefix) > 0 ? join(" ", prefix) + " " + as_string(bound_sec) + " " : "";
    let dig_cmd = prefix_str + "dig -p " + port + " @" + runtime_dns.DNS_HEALTH_ADDRESS +
        " " + CHECK_DOMAIN + " A +short +time=" + as_string(t_sec) + " +timeout=" + as_string(t_sec) + " +tries=2 </dev/null 2>/dev/null";
    let output = common.command_output(dig_cmd);
    for (let line in split(output, "\n"))
        if (core_ip.valid_ipv4(trim(as_string(line))))
            return true;
    return false;
}

function verification_plan(previous, candidate) {
    previous = common.object_or_empty(previous);
    candidate = common.object_or_empty(candidate);
    return {
        main: int(candidate.main_index || 0) != int(previous.main_index || 0),
        bootstrap: int(candidate.bootstrap_index || 0) != int(previous.bootstrap_index || 0) &&
            length(candidate.bootstrap_servers || []) > 1
    };
}

function verify_state(path) {
    let cfg = settings();
    let state = common.read_json_file(path);
    let expected = runtime_dns.state_template(cfg);
    if (!runtime_dns.state_matches(expected, state))
        return false;

    state = runtime_dns.normalize_state(cfg, state);
    let previous = runtime_dns.normalize_state(cfg, common.read_json_file(STATE_FILE));
    let plan = verification_plan(previous, state);
    let timeout_seconds = probe_timeout(common.option(cfg, "dns_check_timeout", "2s"));
    if (plan.main && !probe_canonical_main(timeout_seconds))
        return false;
    if (plan.bootstrap && !probe_port("bootstrap", state.bootstrap_index, timeout_seconds))
        return false;
    return true;
}

function commit_state(path) {
    let cfg = settings();
    let state = common.read_json_file(path);
    if (!runtime_dns.state_matches(runtime_dns.state_template(cfg), state))
        return false;
    return fs.rename(path, STATE_FILE);
}

function now_seconds() {
    return int(clock()[0]);
}

function own_pid() {
    return trim(as_string(fs.readlink("/proc/self") || ""));
}

function process_running(pid) {
    return match(as_string(pid), /^[0-9]+$/) != null && command_success_from_args([ "kill", "-0", pid ]);
}

// probe_fn is optional and exists so the test fixture can drive the real
// decision instead of reimplementing it. Defaults to the live dig probe.
function choose_index(kind, state, current_index, timeout_seconds, recovery, strikes, failure_threshold, recovery_threshold, probe_fn) {
    let values = kind == "main" ? state.main_servers : state.bootstrap_servers;
    if (recovery && (length(values) <= 1 || current_index <= 0))
        return { index: current_index > 0 ? current_index : 0, reason: "unchanged", alive: true };
    if (length(values) <= 1) {
        // Nothing to fail over to, but "nothing to switch to" is not the same as
        // "working": with a single server the caller decides whether to warn the
        // user from this flag, and a dead resolver reported as alive is a
        // silent black hole. So probe it, keep the index, and tell the truth.
        let only = probe_fn || function(i) { return probe_port(kind, i, timeout_seconds); };
        let ok = only(0);
        return { index: 0, reason: ok ? "single" : "single_down", alive: ok };
    }

    let is_probe_ok = function(i) {
        let ok = (probe_fn || function(n) { return probe_port(kind, n, timeout_seconds); })(i);
        if (ok) {
            strikes[kind][i] = 0;
            if (strikes.recovery_successes && strikes.recovery_successes[kind]) {
                // Do not reset recovery successes on success, we count them!
            }
        } else {
            strikes[kind][i] = (strikes[kind][i] || 0) + 1;
            if (strikes.recovery_successes && strikes.recovery_successes[kind]) {
                strikes.recovery_successes[kind][i] = 0;
            }
        }
        return ok;
    };

    if (recovery && current_index > 0) {
        for (let i = 0; i < current_index; i++) {
            if (is_probe_ok(i)) {
                let succ = (strikes.recovery_successes[kind][i] || 0) + 1;
                strikes.recovery_successes[kind][i] = succ;
                if (succ >= recovery_threshold) {
                    strikes.recovery_successes[kind][i] = 0;
                    return { index: i, reason: "recovery", alive: true };
                }
            } else {
                if (strikes.recovery_successes && strikes.recovery_successes[kind]) {
                    strikes.recovery_successes[kind][i] = 0;
                }
            }
        }
        return { index: current_index, reason: "unchanged", alive: true };
    }

    let current_ok = is_probe_ok(current_index);
    if (current_ok || (strikes[kind][current_index] || 0) < failure_threshold)
        return { index: current_index, reason: "alive", alive: true };
    // Kept before the candidates are probed: a candidate that answers overwrites
    // PROBE_DETAIL with "ok", and the switch would be logged without its cause.
    let failure_detail = PROBE_DETAIL[kind];

    let failed_candidates = 0;
    for (let i = 0; i < length(values); i++) {
        if (i == current_index)
            continue;
        if (is_probe_ok(i)) {
            if (i > current_index && failed_candidates > 0) {
                if (current_index > 0 && is_probe_ok(0))
                    return { index: 0, reason: "recovery", alive: true };
                if (is_probe_ok(current_index))
                    return { index: current_index, reason: "alive", alive: true };
            }
            return { index: i, reason: i < current_index ? "recovery" : "active_dead", alive: true, detail: failure_detail };
        }
        failed_candidates++;
    }
    return { index: current_index, reason: "all_down", alive: false, detail: failure_detail };
}

// The Telegram notice for one applied switch, or null. Before this, leaving a
// configured server for the next configured one sent nothing while the return
// sent "restored", so a flapping resolver showed up only as a stream of
// "restored" messages with no failure in between.
function switch_notice(kind, selected, previous_index, values, configured_len, fallback_len) {
    let index_value = int(selected.index);
    let target = as_string(values[index_value]);
    if (kind == "main" && index_value >= configured_len + fallback_len)
        return "⚠️ Все основные " + kind + " DNS недоступны. Включен аварийный DNS провайдера (" + target + ")! Запросы теперь видит ваш провайдер.";
    if (kind == "main" && index_value >= configured_len)
        return "⚠️ Основные DNS недоступны. Переключение на резервный DNS: " + target + ". Трафик зашифрован, но адрес указан вручную.";
    if (selected.reason == "recovery" && index_value < configured_len)
        return "✅ " + kind + " DNS восстановлен. Возврат на безопасный сервер: " + target;
    if (selected.reason == "active_dead" && index_value > int(previous_index))
        return "⚠️ " + kind + " DNS " + as_string(values[int(previous_index)]) + " не отвечает. Переключение на следующий по приоритету: " +
            target + " (приоритет " + as_string(index_value + 1) + ").";
    return null;
}

function clone_state(value) {
    return json(sprintf("%J", value));
}

function apply_selections(state, selections) {
    let candidate = clone_state(state);
    let changed = [];
    for (let kind in [ "bootstrap", "main" ]) {
        let selected = common.object_or_empty(common.object_or_empty(selections)[kind]);
        if (selected.index == null)
            continue;
        let key = kind == "main" ? "main_index" : "bootstrap_index";
        if (int(candidate[key]) == int(selected.index))
            continue;
        let previous_index = int(candidate[key]);
        candidate[key] = int(selected.index);
        push(changed, { kind, selected, previous_index });
    }
    if (length(changed) == 0)
        return true;

    let stamp = clock();
    let candidate_path = STATE_FILE + ".candidate." + as_string(stamp[0]) + "." + as_string(stamp[1]);
    if (!write_state(candidate_path, candidate))
        return false;

    let status = command_status(command_from_args([ "timeout", "90", SERVICE_BIN, "dns_failover_apply", candidate_path ]) + " >/dev/null 2>&1");
    remove_file(candidate_path);
    if (status == 2) {
        log_message("dns_failover_apply deferred: reload lock is busy", "info");
        return false;
    }
    if (status != 0) {
        log_message("dns_failover_apply failed with status " + as_string(status), "warn");
        return false;
    }

    state.main_index = candidate.main_index;
    state.bootstrap_index = candidate.bootstrap_index;
    for (let item in changed) {
        let values = item.kind == "main" ? state.main_servers : state.bootstrap_servers;
        let selected = item.selected;
        let cause = (selected.detail != null && selected.detail != "") ? "; " + values[item.previous_index] + ": " + selected.detail : "";
        log_message("switched " + item.kind + " DNS to priority " + as_string(selected.index + 1) + " (" + values[selected.index] + ", " + selected.reason + cause + ")", "info");

        let tcfg = common.object_or_empty(uci_core.get_all(CONFIG_NAME, "telegram"));
        if (tcfg.enabled == "1" && tcfg.bot_token && tcfg.admin_ids && tcfg.notify_dns_leak != "0") {
            let cfg = settings();
            let configured_len = length(common.list_option(cfg, "dns_server"));
            if (configured_len == 0) configured_len = 1;
            let notice = switch_notice(item.kind, selected, item.previous_index, values,
                configured_len, runtime_dns.explicit_fallback_count(cfg));
            if (notice != null)
                system(common.background_command(command_from_args([ "/usr/bin/tachyon", "telegram", "send", notice ])));
        }
    }
    return true;
}

// Seconds since the tachyon-core process started, or null if it is not running.
// Probing a core that is still loading rule sets and 60 outbounds counts its
// silence as a dead resolver; three such strikes switch the DNS server, which
// rewrites the config, which restarts the core, which is silent again.
function core_age_seconds() {
    let pid = split(trim(as_string(common.command_output("pidof tachyon-core 2>/dev/null"))), " ")[0];
    if (match(as_string(pid), /^[0-9]+$/) == null)
        return null;
    let stat = fs.readfile("/proc/" + pid + "/stat");
    let uptime = fs.readfile("/proc/uptime");
    if (stat == null || uptime == null)
        return null;
    // fields after the parenthesised name; starttime is field 22 overall
    let tail = split(trim(substr(stat, rindex(stat, ")") + 1)), " ");
    let started = int(tail[19]) / 100;
    let proc_age = int(split(uptime, " ")[0]) - started;

    // SIGHUP in-place reload protection: tachyon-core reloads its
    // configuration in-place without restarting the process (PID and stat
    // starttime remain unchanged). During ruleset loading and outbound
    // re-initialization (which takes 2-8 seconds on router CPU), DNS probes
    // to health ports must not count as dead upstream resolvers.
    // Check config mtime, reload stamp file, or reload hash mtime so the
    // CORE_GRACE_SECONDS window protects restarts, config changes, and in-place reloads.
    let cfg = settings();
    let min_age = proc_age;

    let config_path = trim(as_string(cfg.config_path || "")) || "/etc/tachyon-core/config.json";
    let config_stat = fs.stat(config_path);
    if (config_stat != null && config_stat.mtime > 0) {
        let config_age = int(time()) - int(config_stat.mtime);
        if (config_age >= 0 && config_age < min_age)
            min_age = config_age;
    }

    for (let stamp_file in [
        RUNTIME_STATE_DIR + "/tachyon-core-reload.timestamp",
        RUNTIME_STATE_DIR + "/reload.timestamp",
        RUNTIME_STATE_DIR + "/reload.hash",
        RUNTIME_STATE_DIR + "/reload-state",
        RUNTIME_STATE_DIR + "/wan-event.timestamp"
    ]) {
        let stamp_stat = fs.stat(stamp_file);
        if (stamp_stat != null && stamp_stat.mtime > 0) {
            let stamp_age = int(time()) - int(stamp_stat.mtime);
            if (stamp_age >= 0 && stamp_age < min_age)
                min_age = stamp_age;
        }
    }

    return min_age;
}

function wan_transport_down() {
    let state_files = fs.glob(RUNTIME_STATE_DIR + "/wan_transport_*") || [];
    if (length(state_files) == 0)
        state_files = fs.glob(RUNTIME_STATE_DIR + "/wan_state_*") || [];
    if (length(state_files) > 0) {
        let any_up = false;
        let any_down = false;
        for (let path in state_files) {
            let st = trim(as_string(fs.readfile(path) || ""));
            if (st == "up")
                any_up = true;
            else if (st == "down")
                any_down = true;
        }
        if (any_down && !any_up)
            return true;
    }

    let routes = fs.readfile("/proc/net/route");
    if (routes != null && routes != "") {
        let has_default = false;
        let line_idx = 0;
        for (let line in split(as_string(routes), "\n")) {
            line_idx++;
            if (line_idx == 1)
                continue;
            let fields = split(trim(line), "\t");
            if (length(fields) < 4)
                fields = split(trim(line), " ");
            if (length(fields) >= 4 && fields[1] == "00000000") {
                let flags = int(fields[3], 16);
                if ((flags & 1) != 0) {
                    has_default = true;
                    break;
                }
            }
        }
        if (!has_default)
            return true;
    }

    return false;
}

const CORE_GRACE_SECONDS = 90;

const TMPFS_LOG_MAX_BYTES = 524288;
const TMPFS_LOG_KEEP_BYTES = 102400;

function trim_tmpfs_log(path) {
    let st = fs.stat(path);
    if (st == null || st.type != "file" || st.size <= TMPFS_LOG_MAX_BYTES)
        return false;
    let f = fs.open(path, "r");
    if (!f)
        return false;
    f.seek(-TMPFS_LOG_KEEP_BYTES, 2);
    let tail = f.read(TMPFS_LOG_KEEP_BYTES);
    f.close();
    if (tail == null)
        return false;
    let nl = index(tail, "\n");
    if (nl >= 0 && nl + 1 < length(tail))
        tail = substr(tail, nl + 1);
    return fs.writefile(path, tail) != null;
}

function trim_runtime_logs() {
    trim_tmpfs_log("/tmp/tachyon-core/tachyon-core.log");
}

function record_all_down_status(kind, alive, all_down) {
    if (!alive && !all_down[kind]) {
        if (kind == "bootstrap")
            log_message("all configured bootstrap DNS servers are unavailable (PROBE_DETAIL: " +
                PROBE_DETAIL.bootstrap + ")", "warn");
        else
            log_message("all configured main DNS servers are unavailable (PROBE_DETAIL: " +
                PROBE_DETAIL.main + ")", "warn");
    }
    all_down[kind] = !alive;
}

function worker() {
    let cfg = settings();
    let state = runtime_dns.normalize_state(cfg, common.read_json_file(STATE_FILE));
    if (length(state.main_servers) <= 1 && length(state.bootstrap_servers) <= 1)
        return 0;
    if (!write_state(STATE_FILE, state))
        return 1;

    let mode = common.option(cfg, "dns_upstream_mode", "sequential");
    let is_parallel = (mode == "parallel");

    let active_interval = duration_seconds(common.option(cfg, "dns_check_interval", "30s"), 30);
    let recovery_interval = duration_seconds(common.option(cfg, "dns_recovery_check_interval", is_parallel ? "30s" : "60s"), is_parallel ? 30 : 60);
    let timeout_seconds = probe_timeout(common.option(cfg, "dns_check_timeout", is_parallel ? "3s" : "2s"));
    let next_active = now_seconds() + active_interval;
    let next_recovery = now_seconds() + recovery_interval;
    let all_down = { main: false, bootstrap: false };
    let strikes = { main: {}, bootstrap: {}, recovery_successes: { main: {}, bootstrap: {} } };
    let one_main = length(state.main_servers) <= 1;
    let one_bootstrap = length(state.bootstrap_servers) <= 1;
    let my_pid = own_pid();
    let pid_saw_self = false;

    let sleep_interval = active_interval < recovery_interval ? active_interval : recovery_interval;
    if (sleep_interval < 2) sleep_interval = 2;

    let last_log_trim = 0;
    let last_gc = 0;

    while (true) {
        if (my_pid != "") {
            let file_pid = trim(as_string(file_first_line(PID_FILE) || ""));
            if (file_pid == my_pid)
                pid_saw_self = true;
            else if (pid_saw_self || (file_pid != "" && process_running(file_pid)))
                return 0;
        }
        let now = now_seconds();
        if (now - last_log_trim >= 60) {
            trim_runtime_logs();
            last_log_trim = now;
        }
        if (now - last_gc >= 300) {
            last_gc = now;
            if (type(gc) == "function")
                gc();
        }
        if (type(uci_core.reload) == "function")
            uci_core.reload(CONFIG_NAME);
        let current_cfg = settings();
        if (!runtime_dns.state_matches(runtime_dns.state_template(current_cfg), state))
            return 0;

        let failure_threshold = int(common.option(current_cfg, "dns_failure_threshold", common.option(current_cfg, "dns_failover_failure_threshold", is_parallel ? "3" : "3")));
        let recovery_threshold = int(common.option(current_cfg, "dns_recovery_threshold", is_parallel ? "3" : "3"));

        if (now >= next_active) {
            if (wan_transport_down()) {
                if (!all_down.wan) {
                    log_message("WAN/transport is down, deferring DNS failover", "warn");
                    all_down.wan = true;
                }
                strikes = { main: {}, bootstrap: {}, recovery_successes: { main: {}, bootstrap: {} } };
                next_active = now_seconds() + active_interval;
                next_recovery = now_seconds() + recovery_interval;
                sleep(sleep_interval * 1000);
                continue;
            }
            all_down.wan = false;
            let age = core_age_seconds();
            if (age == null || age < CORE_GRACE_SECONDS) {
                strikes = { main: {}, bootstrap: {}, recovery_successes: { main: {}, bootstrap: {} } };
                next_active = now_seconds() + active_interval;
                next_recovery = now_seconds() + recovery_interval;
                sleep(sleep_interval * 1000);
                continue;
            }
            if (one_bootstrap) {
                let main = choose_index("main", state, int(state.main_index), timeout_seconds, false, strikes, failure_threshold, recovery_threshold);
                record_all_down_status("main", main.alive, all_down);
                apply_selections(state, { main });
                next_active = now_seconds() + active_interval;
            }
            else {
                let bootstrap = choose_index("bootstrap", state, int(state.bootstrap_index), timeout_seconds, false, strikes, failure_threshold, recovery_threshold);
                record_all_down_status("bootstrap", bootstrap.alive, all_down);

                if (!bootstrap.alive && length(state.bootstrap_servers) > 0) {
                    // Direct bootstrap resolvers are all unreachable -> WAN/transport outage;
                    // do not switch main DNS to lower-priority or ISP fallback servers.
                    strikes.main = {};
                    next_active = now_seconds() + active_interval;
                }
                else if (one_main) {
                    apply_selections(state, { bootstrap });
                    next_active = now_seconds() + active_interval;
                }
                else {
                    let main = choose_index("main", state, int(state.main_index), timeout_seconds, false, strikes, failure_threshold, recovery_threshold);
                    record_all_down_status("main", main.alive, all_down);
                    let selections = (bootstrap.index != int(state.bootstrap_index))
                        ? (main.alive ? { bootstrap, main } : { bootstrap })
                        : { main };
                    apply_selections(state, selections);
                    next_active = now_seconds() + active_interval;
                }
            }
        }

        if (now >= next_recovery) {
            let age = core_age_seconds();
            if (age == null || age < CORE_GRACE_SECONDS) {
                strikes = { main: {}, bootstrap: {}, recovery_successes: { main: {}, bootstrap: {} } };
                next_recovery = now_seconds() + recovery_interval;
                sleep(sleep_interval * 1000);
                continue;
            }
            let bootstrap = choose_index("bootstrap", state, int(state.bootstrap_index), timeout_seconds, true, strikes, failure_threshold, recovery_threshold);
            let main = choose_index("main", state, int(state.main_index), timeout_seconds, true, strikes, failure_threshold, recovery_threshold);
            let has_changes = bootstrap.index != int(state.bootstrap_index) || main.index != int(state.main_index);
            let applied = apply_selections(state, { bootstrap, main });
            let completed = now_seconds();
            if (has_changes && applied)
                next_active = completed + active_interval;
            next_recovery = completed + recovery_interval;
        }

        sleep(sleep_interval * 1000);
    }
}

function stop_runtime() {
    let pid = file_first_line(PID_FILE);
    if (process_running(pid))
        command_success_from_args([ "kill", "-9", pid ]);
    remove_file(PID_FILE);
    for (let stale in (fs.glob(STATE_FILE + ".candidate.*") || []))
        remove_file(stale);
    for (let stale in (fs.glob(STATE_FILE + ".tmp.*") || []))
        remove_file(stale);
    command_status(common.kill_matching_command("-F " + shell_quote(DNS_FAILOVER_UC + " worker")));
    system(common.kill_matching_command("dig.*" + runtime_dns.DNS_HEALTH_ADDRESS));
    return 0;
}

function start_runtime() {
    let cfg = settings();
    stop_runtime();
    system(common.kill_matching_command("dig.*" + runtime_dns.DNS_HEALTH_ADDRESS));
    if (!runtime_dns.failover_enabled(cfg)) {
        remove_file(STATE_FILE);
        return 0;
    }
    if (!ensure_dir(RUNTIME_STATE_DIR))
        return 1;

    let command = common.background_command_with_pid(
        command_from_args([ "ucode", "-L", LIB_DIR, DNS_FAILOVER_UC, "worker" ]),
        ">/dev/null", ">" + shell_quote(PID_FILE));
    return command_status(command);
}

function select_fixture(state_path, alive_path, kind, recovery) {
    let state = common.object_or_empty(common.read_json_file(state_path));
    let alive = common.object_or_empty(common.read_json_file(alive_path));
    let key = kind == "main" ? "main_index" : "bootstrap_index";
    let current = int(state[key] || 0);
    let call_counts = {};
    let probe = function(index_value) {
        let k = as_string(index_value);
        let entry = alive[k];
        if (type(entry) == "array" && length(entry) > 0) {
            let idx = int(call_counts[k] || 0);
            call_counts[k] = idx + 1;
            let val = idx < length(entry) ? entry[idx] : entry[length(entry) - 1];
            return val === true || val == 1;
        }
        return entry === true || entry == 1;
    };

    // Drives the production decision. This used to be a second, simplified copy
    // of the same rule with no strikes and no thresholds, so the fixture could
    // agree with itself while production did something else - and it did: on a
    // single server the copy reported all_down where choose_index claimed alive
    // without probing at all. A fixture that reimplements what it tests is worse
    // than no fixture, because it looks like coverage.
    //
    // Threshold 1 keeps the fixture's old behaviour of acting on a single failed
    // probe; production uses 3, which is what stops it flapping.
    let strikes = { main: {}, bootstrap: {}, recovery_successes: { main: {}, bootstrap: {} } };
    common.write_json(choose_index(
        kind, state, current, 5, as_string(recovery) == "1",
        strikes, 1, 1, probe
    ));
}

let mode = ARGV[0] || "";

if (mode == "start-runtime")
    exit(start_runtime());
else if (mode == "stop-runtime")
    exit(stop_runtime());
else if (mode == "worker")
    exit(worker());
else if (mode == "verify-state")
    exit(verify_state(ARGV[1]) ? 0 : 1);
else if (mode == "commit-state")
    exit(commit_state(ARGV[1]) ? 0 : 1);
else if (mode == "select-fixture")
    select_fixture(ARGV[1], ARGV[2], ARGV[3], ARGV[4]);
else if (mode == "verification-plan-fixture")
    common.write_json(verification_plan(common.read_json_file(ARGV[1]), common.read_json_file(ARGV[2])));
else if (mode == "notice-fixture") {
    let input = common.object_or_empty(common.read_json_file(ARGV[1]));
    common.write_json({ notice: switch_notice(input.kind, input.selected, input.previous_index,
        input.values, input.configured_len, input.fallback_len) });
}
else {
    warn("Usage: tachyon_core/dns_failover.uc <start-runtime|stop-runtime|worker|verify-state|commit-state|select-fixture|verification-plan-fixture|notice-fixture> ...\n");
    exit(1);
}