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
        if command -v ip >/dev/null 2>&1; then
            ip -4 rule show 2>/dev/null | grep -E '0x0?4000000|0x10000000|lookup (100|tachyon)' || true
            ip -4 route show table 100 2>/dev/null || true
            ip -6 rule show 2>/dev/null | grep -E '0x0?4000000|0x10000000|lookup (100|tachyon)' || true
            ip -6 route show table 100 2>/dev/null || true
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
                if ! ip -4 rule show 2>/dev/null | grep -qE '0x0?4000000.*lookup (100|tachyon)'; then
                    return 0
                fi
            fi
            ;;
    esac
    return 1
}

_daemon_running || exit 0

mkdir -p "$RUN_DIR" 2>/dev/null || exit 0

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

if "$PROG" reconcile-net >/dev/null 2>&1; then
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
    if "$PROG" reconcile-net >/dev/null 2>&1; then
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
