#!/bin/sh
# shellcheck shell=dash
# Keenetic NDM netfilter.d hook: re-applies Tachyon iptables/ipset/policy rules
# after firmware netfilter reloads.
#
# NDMS calls the hook once per table/family, often several times per reload. The
# fingerprint of Tachyon's own chains tells whether the rules were really
# flushed: unchanged rules mean nothing to rebuild.

set -u

[ "${type:-}" = "iptables" ] || [ "${type:-}" = "ip6tables" ] || exit 0
case "${table:-}" in
    ''|mangle|nat|filter) ;;
    *) exit 0 ;;
esac

TACHYON_ROOT="${TACHYON_ROOT:-/opt}"
TACHYON_DATA_DIR="${TACHYON_DATA_DIR:-${TACHYON_ROOT}/etc/tachyon}"
PROG="${TACHYON_ROOT}/bin/tachyon"
RUN_DIR="/tmp/tachyon-rs"
LOCK_DIR="${RUN_DIR}/ndm-netfilter.lock"
PENDING_FLAG="${RUN_DIR}/ndm-netfilter.pending"
FINGERPRINT_FILE="${RUN_DIR}/ndm-netfilter.fingerprint"

PATH="${TACHYON_ROOT}/sbin:${TACHYON_ROOT}/bin:/opt/sbin:/opt/bin:${PATH:-/usr/sbin:/usr/bin:/sbin:/bin}"
export PATH TACHYON_ROOT TACHYON_DATA_DIR

[ -x "$PROG" ] || exit 0
[ -e "${RUN_DIR}/manual_stop" ] || [ -e /var/run/tachyon/manual_stop ] && exit 0

_resolve_ip_bin() {
    for _cand in /usr/libexec/ip-full /usr/sbin/ip-full /sbin/ip-full /opt/sbin/ip-full /usr/libexec/ip-tiny; do
        if [ -x "$_cand" ]; then
            printf '%s' "$_cand"
            return 0
        fi
    done
    command -v ip 2>/dev/null || return 1
}

# A pid file alone is not proof: verify the process is still Tachyon.
_daemon_running() {
    for _pf in "${RUN_DIR}/tachyon.pid" "${RUN_DIR}/daemon.pid" /var/run/tachyon/daemon.pid /var/run/tachyon/tachyon.pid; do
        [ -r "$_pf" ] || continue
        _p="$(head -n 1 "$_pf" 2>/dev/null | tr -d ' \t\r\n')"
        case "$_p" in
            ''|*[!0-9]*) continue ;;
        esac
        _cmd="$(tr '\0' ' ' <"/proc/${_p}/cmdline" 2>/dev/null || true)"
        case "$_cmd" in
            *"${PROG}"*|*"/tachyon daemon"*|*"tachyon daemon"*) return 0 ;;
        esac
    done
    return 1
}

# Only Tachyon's chains and jumps: firmware rules changing on their own must not
# trigger a rebuild. Empty output means no Tachyon rules or inspection failed —
# return empty string (never md5sum of empty input) so reconcile always runs.
_filter_tproxy_ip_rules() {
    awk '
        BEGIN {
            split("/etc/iproute2/rt_tables /opt/etc/iproute2/rt_tables /usr/share/iproute2/rt_tables", rt_files, " ")
            for (fi in rt_files) {
                fp_rt = rt_files[fi]
                while ((getline rline < fp_rt) > 0) {
                    sub(/#.*$/, "", rline)
                    sub(/^[ \t]+/, "", rline)
                    sub(/[ \t]+$/, "", rline)
                    if (rline == "") continue
                    rn = split(rline, rf, /[ \t]+/)
                    if (rn >= 2 && rf[1] == "100" && rf[2] != "") {
                        tbl100[tolower(rf[2])] = 1
                    }
                }
                close(fp_rt)
            }
        }
        {
            low = tolower($0)
            sub(/^[ \t]+/, "", low)
            sub(/[ \t]+$/, "", low)
            n = split(low, tok, /[ \t]+/)
            tbl_ok = 0
            mark_ok = 0
            for (i = 1; i <= n; i++) {
                if ((tok[i] == "lookup" || tok[i] == "table") && i < n) {
                    if (tok[i+1] == "100" || tok[i+1] == "tachyon" || (tok[i+1] in tbl100) || tok[i+1] == "main") {
                        tbl_ok = 1
                    }
                }
                if (tok[i] == "fwmark" && i < n) {
                    parts = split(tok[i+1], p, "/")
                    if (parts == 1 || parts == 2) {
                        val = p[1]
                        sub(/^0x/, "", val)
                        sub(/^0+/, "", val)
                        has_mask = (parts == 2)
                        mask = has_mask ? p[2] : ""
                        if (has_mask) {
                            sub(/^0x/, "", mask)
                            sub(/^0+/, "", mask)
                        }
                        if ((val == "20000000" || val == "10000000" || val == "4000000") && (!has_mask || mask == val)) {
                            mark_ok = 1
                        }
                    }
                }
            }
            if (tbl_ok && mark_ok) {
                print $0
            }
        }
    '
}

_ip4_tproxy_rpdb_healthy() {
    _hp_ip_bin="$(_resolve_ip_bin 2>/dev/null || true)"
    "${_hp_ip_bin:-ip}" -4 rule show 2>/dev/null | awk '
        BEGIN {
            lo_ok = 0; lan_ok = 0; router_ok = 0; legacy = 0; min_main = 32766
            split("/etc/iproute2/rt_tables /opt/etc/iproute2/rt_tables /usr/share/iproute2/rt_tables", rt_files, " ")
            for (fi in rt_files) {
                fp_rt = rt_files[fi]
                while ((getline rline < fp_rt) > 0) {
                    sub(/#.*$/, "", rline)
                    sub(/^[ \t]+/, "", rline)
                    sub(/[ \t]+$/, "", rline)
                    if (rline == "") continue
                    rn = split(rline, rf, /[ \t]+/)
                    if (rn >= 2 && rf[1] == "100" && rf[2] != "") {
                        tbl100[tolower(rf[2])] = 1
                    }
                }
                close(fp_rt)
            }
        }
        {
            low = tolower($0)
            sub(/^[ \t]+/, "", low)
            sub(/[ \t]+$/, "", low)
            n = split(low, tok, /[ \t]+/)
            # 1) Detect any leftover legacy 0x04000000 rule (either table 100/tachyon/rt_tables alias or iif lo -> main)
            leg_tbl = 0
            leg_main = 0
            leg_iif_lo = 0
            leg_mark = 0
            for (j = 1; j <= n; j++) {
                if ((tok[j] == "lookup" || tok[j] == "table") && j < n) {
                    if (tok[j+1] == "100" || tok[j+1] == "tachyon" || (tok[j+1] in tbl100)) leg_tbl = 1
                    if (tok[j+1] == "main") leg_main = 1
                }
                if (tok[j] == "iif" && j < n && tok[j+1] == "lo") {
                    leg_iif_lo = 1
                }
                if (tok[j] == "fwmark" && j < n) {
                    lp = split(tok[j+1], lv, "/")
                    if (lp == 1 || lp == 2) {
                        v = lv[1]
                        sub(/^0x/, "", v)
                        sub(/^0+/, "", v)
                        lm_has = (lp == 2)
                        lm = lm_has ? lv[2] : ""
                        if (lm_has) {
                            sub(/^0x/, "", lm)
                            sub(/^0+/, "", lm)
                        }
                        if (v == "4000000" && (!lm_has || lm == "4000000")) {
                            leg_mark = 1
                        }
                    }
                }
            }
            if (leg_mark && ((leg_tbl && !leg_iif_lo) || (leg_main && leg_iif_lo))) {
                legacy = 1
            }

            if (n < 1 || tok[1] !~ /^[0-9]+:$/) {
                next
            }
            pref_str = tok[1]
            sub(/:$/, "", pref_str)
            pref = pref_str + 0

            # 2) Track lowest priority of unconditional `from all (lookup|table) main [proto <p>]`
            m_ok = 1; m_from = 0; m_main = 0; m_proto = 0
            mi = 2
            while (mi <= n) {
                if (tok[mi] == "from") {
                    if (m_from || mi >= n || tok[mi+1] != "all") { m_ok = 0; break }
                    m_from = 1; mi += 2
                } else if (tok[mi] == "lookup" || tok[mi] == "table") {
                    if (m_main || mi >= n || tok[mi+1] != "main") { m_ok = 0; break }
                    m_main = 1; mi += 2
                } else if (tok[mi] == "proto") {
                    if (m_proto || mi >= n) { m_ok = 0; break }
                    m_proto = 1; mi += 2
                } else {
                    m_ok = 0; break
                }
            }
            if (m_ok && m_from && m_main && pref < min_main) {
                min_main = pref
            }

            # 3) Strict allowlist for pref 97 (`iif lo fwmark 0x20000000/0x20000000 lookup main`):
            l_ok = 1; l_from = 0; l_iif = 0; l_mark = 0; l_main = 0; l_proto = 0
            li = 2
            while (li <= n) {
                if (tok[li] == "from") {
                    if (l_from || li >= n || tok[li+1] != "all") { l_ok = 0; break }
                    l_from = 1; li += 2
                } else if (tok[li] == "iif") {
                    if (l_iif || li >= n || tok[li+1] != "lo") { l_ok = 0; break }
                    l_iif = 1; li += 2
                } else if (tok[li] == "fwmark") {
                    if (l_mark || li >= n) { l_ok = 0; break }
                    p = split(tok[li+1], fp, "/")
                    if (p != 2) { l_ok = 0; break }
                    fv = fp[1]; sub(/^0x/, "", fv); sub(/^0+/, "", fv)
                    fm = fp[2]; sub(/^0x/, "", fm); sub(/^0+/, "", fm)
                    if (fv != "20000000" || fm != "20000000") { l_ok = 0; break }
                    l_mark = 1; li += 2
                } else if (tok[li] == "lookup" || tok[li] == "table") {
                    if (l_main || li >= n || tok[li+1] != "main") { l_ok = 0; break }
                    l_main = 1; li += 2
                } else if (tok[li] == "proto") {
                    if (l_proto || li >= n) { l_ok = 0; break }
                    l_proto = 1; li += 2
                } else {
                    l_ok = 0; break
                }
            }
            if (l_ok && l_from && l_iif && l_mark && l_main && pref == 97) {
                lo_ok = 1
            }

            # 4) Strict allowlist for global unscoped bit-masked LAN (pref 98, 20000000) and router (pref 99, 10000000) rules:
            #    <pref>: from all fwmark <val>/<mask> (lookup|table) (100|tachyon|<rt_tables alias>) [proto <p>]
            i = 2
            strict_ok = 1
            saw_from = 0
            saw_tbl = 0
            saw_mark = 0
            saw_proto = 0
            mval = ""
            while (i <= n) {
                if (tok[i] == "from") {
                    if (saw_from || i >= n || tok[i+1] != "all") { strict_ok = 0; break }
                    saw_from = 1
                    i += 2
                } else if (tok[i] == "fwmark") {
                    if (saw_mark || i >= n) { strict_ok = 0; break }
                    p = split(tok[i+1], fp, "/")
                    if (p != 2) { strict_ok = 0; break }
                    fv = fp[1]
                    sub(/^0x/, "", fv)
                    sub(/^0+/, "", fv)
                    fm = fp[2]
                    sub(/^0x/, "", fm)
                    sub(/^0+/, "", fm)
                    if (fv == "" || fm != fv) { strict_ok = 0; break }
                    mval = fv
                    saw_mark = 1
                    i += 2
                } else if (tok[i] == "lookup" || tok[i] == "table") {
                    if (saw_tbl || i >= n || (tok[i+1] != "100" && tok[i+1] != "tachyon" && !(tok[i+1] in tbl100))) { strict_ok = 0; break }
                    saw_tbl = 1
                    i += 2
                } else if (tok[i] == "proto") {
                    if (saw_proto || i >= n) { strict_ok = 0; break }
                    saw_proto = 1
                    i += 2
                } else {
                    strict_ok = 0
                    break
                }
            }
            if (strict_ok && saw_from && saw_tbl && saw_mark) {
                if (mval == "20000000" && pref == 98) lan_ok = 1
                if (mval == "10000000" && pref == 99) router_ok = 1
            }
        }
        END { exit (lo_ok == 1 && lan_ok == 1 && router_ok == 1 && 97 < min_main && 98 < min_main && 99 < min_main && legacy == 0) ? 0 : 1 }
    '
}

_rules_fingerprint() {
    if ! command -v iptables >/dev/null 2>&1 && ! command -v ip6tables >/dev/null 2>&1 && ! command -v nft >/dev/null 2>&1; then
        return 0
    fi
    _rules="$(
        for _ipt in iptables ip6tables; do
            command -v "$_ipt" >/dev/null 2>&1 || continue
            for _tbl in mangle nat filter; do
                # Omit numeric `-w <sec>`: Keenetic iptables v1.4.21 rejects `-w 2`.
                "$_ipt" -t "$_tbl" -S 2>/dev/null | grep -E 'TACHYON_|Tachyon' || true
            done
        done
        if command -v nft >/dev/null 2>&1; then
            nft list table inet TachyonTable 2>/dev/null || true
        fi
        _ip_bin="$(_resolve_ip_bin 2>/dev/null || true)"
        if [ -n "$_ip_bin" ]; then
            "$_ip_bin" -4 rule show 2>/dev/null | _filter_tproxy_ip_rules || true
            "$_ip_bin" -4 route show table 100 2>/dev/null || true
            "$_ip_bin" -6 rule show 2>/dev/null | _filter_tproxy_ip_rules || true
            "$_ip_bin" -6 route show table 100 2>/dev/null || true
        fi
    )"
    [ -n "$_rules" ] || return 0
    printf '%s\n' "$_rules" | md5sum 2>/dev/null | cut -d' ' -f1
}

# Detect partial firmware flushes where IPv4 mangle lost Tachyon chains while nat/ip6tables kept them.
_partial_flush_detected() {
    command -v iptables >/dev/null 2>&1 || return 1
    if [ -r "${TACHYON_DATA_DIR}/tachyon.json" ] && \
       grep -qE '"proxy_mode"[[:space:]]*:[[:space:]]*"(tun|socks)"' "${TACHYON_DATA_DIR}/tachyon.json" 2>/dev/null; then
        return 1
    fi
    case "${table:-}" in
        ''|mangle)
            if ! iptables -t mangle -S 2>/dev/null | grep -q 'TACHYON_'; then
                if iptables -t nat -S 2>/dev/null | grep -q 'TACHYON_' || \
                   (command -v ip6tables >/dev/null 2>&1 && ip6tables -t mangle -S 2>/dev/null | grep -q 'TACHYON_'); then
                    return 0
                fi
            fi
            if command -v ip >/dev/null 2>&1; then
                if ! _ip4_tproxy_rpdb_healthy; then
                    return 0
                fi
            fi
            ;;
    esac
    return 1
}

_daemon_running || exit 0

mkdir -p "$RUN_DIR" 2>/dev/null || exit 0

# RCI is served by NDM. Never query it synchronously from its own hook.
# The daemon coalesces events and verifies fresh marks and hook placement.
for _runtime in "${RUN_DIR}" /var/run/tachyon; do
    if [ -f "${_runtime}/keenetic-policy.enabled" ]; then
        : >"${_runtime}/keenetic-policy.pending"
        exit 0
    fi
done

_fp="$(_rules_fingerprint)"
if [ -n "$_fp" ] && [ "$_fp" = "$(cat "$FINGERPRINT_FILE" 2>/dev/null || true)" ] && ! _partial_flush_detected; then
    exit 0
fi

if ! mkdir "$LOCK_DIR" 2>/dev/null; then
    _now="$(date +%s 2>/dev/null || echo 0)"
    _ts="$(cat "${LOCK_DIR}/ts" 2>/dev/null || echo 0)"
    case "$_ts" in ''|*[!0-9]*) _ts=0 ;; esac
    if [ "$_now" -gt 0 ] && [ "$_ts" -gt 0 ] && [ $((_now - _ts)) -ge 15 ]; then
        rm -rf "$LOCK_DIR" 2>/dev/null || true
        mkdir "$LOCK_DIR" 2>/dev/null || exit 0
    else
        # Record pending request so table updates (mangle/nat arriving after raw/filter) are reconciled
        : >"$PENDING_FLAG" 2>/dev/null || true
        exit 0
    fi
fi

date +%s >"${LOCK_DIR}/ts" 2>/dev/null || true
trap 'rm -rf "$LOCK_DIR" 2>/dev/null || true' EXIT INT TERM

if TACHYON_NDM_HOOK=1 "$PROG" reconcile-net >/dev/null 2>&1; then
    if _partial_flush_detected; then
        rm -f "$FINGERPRINT_FILE" 2>/dev/null || true
    else
        _post="$(_rules_fingerprint)"
        [ -n "$_post" ] && printf '%s\n' "$_post" >"$FINGERPRINT_FILE" 2>/dev/null
    fi
else
    # Unknown ruleset state: let the next event retry instead of trusting a marker.
    rm -f "$FINGERPRINT_FILE" 2>/dev/null || true
fi

# Run follow-up passes if NDMS invoked subsequent tables while lock was held
_pass=0
while [ -f "$PENDING_FLAG" ] && [ "$_pass" -lt 4 ]; do
    rm -f "$PENDING_FLAG" 2>/dev/null || true
    sleep 1
    if TACHYON_NDM_HOOK=1 "$PROG" reconcile-net >/dev/null 2>&1; then
        if _partial_flush_detected; then
            rm -f "$FINGERPRINT_FILE" 2>/dev/null || true
        else
            _post="$(_rules_fingerprint)"
            [ -n "$_post" ] && printf '%s\n' "$_post" >"$FINGERPRINT_FILE" 2>/dev/null
        fi
    else
        rm -f "$FINGERPRINT_FILE" 2>/dev/null || true
    fi
    _pass=$((_pass + 1))
done

rm -rf "$LOCK_DIR" 2>/dev/null || true
trap - EXIT INT TERM
exit 0
