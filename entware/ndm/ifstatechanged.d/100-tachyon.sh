#!/bin/sh
# shellcheck shell=dash
# Keenetic NDM ifstatechanged.d hook: reloads Tachyon only when the uplink
# actually changed (new default route, new address, other interface). NDM sends
# link/ip/connected events on every renew, RA and flap; reloading on each of
# them recompiles the core config and re-applies the whole network stack.

set -u

[ "${change:-}" = "link" ] || [ "${change:-}" = "ip" ] || [ "${change:-}" = "connected" ] || exit 0

# Ignore loopback and Tachyon's own TUN interface to prevent reload feedback loops.
case "${system_name:-${id:-}}" in
    lo|tun*|tachyon*) exit 0 ;;
esac

TACHYON_ROOT="${TACHYON_ROOT:-/opt}"
TACHYON_DATA_DIR="${TACHYON_DATA_DIR:-${TACHYON_ROOT}/etc/tachyon}"
PROG="${TACHYON_ROOT}/bin/tachyon"
RUN_DIR="/tmp/tachyon-rs"
LOCK_DIR="${RUN_DIR}/ndm-ifstate.lock"
STATE_FILE="${RUN_DIR}/ndm-ifstate.state"

PATH="${TACHYON_ROOT}/sbin:${TACHYON_ROOT}/bin:/opt/sbin:/opt/bin:${PATH:-/usr/sbin:/usr/bin:/sbin:/bin}"
export PATH TACHYON_ROOT TACHYON_DATA_DIR

[ -x "$PROG" ] || exit 0
[ -e "${RUN_DIR}/manual_stop" ] || [ -e /var/run/tachyon/manual_stop ] && exit 0

# A pid file alone is not proof: verify the process is still Tachyon.
_daemon_running() {
    for _pf in "${RUN_DIR}/tachyon.pid" "${RUN_DIR}/daemon.pid" /var/run/tachyon/daemon.pid; do
        [ -r "$_pf" ] || continue
        _p="$(head -n 1 "$_pf" 2>/dev/null | tr -d ' \t\r\n')"
        case "$_p" in
            ''|*[!0-9]*) continue ;;
        esac
        _cmd="$(tr '\0' ' ' <"/proc/${_p}/cmdline" 2>/dev/null || true)"
        case "$_cmd" in
            *"${PROG}"*|*"/tachyon daemon"*) return 0 ;;
        esac
    done
    return 1
}

# Default routes plus global addresses of every non-tunnel interface. Tachyon's
# own interfaces are excluded so a reload cannot trigger the next one.
_uplink_fingerprint() {
    command -v ip >/dev/null 2>&1 || return 0
    {
        ip -4 route show default 2>/dev/null
        ip -6 route show default 2>/dev/null
        ip -4 -o addr show scope global 2>/dev/null | awk '$2 !~ /^(tun|utun|tap|wg|awg|tailscale|tachyon)/ { print $2, $4 }'
        ip -6 -o addr show scope global 2>/dev/null | awk '$2 !~ /^(tun|utun|tap|wg|awg|tailscale|tachyon)/ { print $2, $4 }'
    } | md5sum 2>/dev/null | cut -d' ' -f1
}

_daemon_running || exit 0

mkdir -p "$RUN_DIR" 2>/dev/null || exit 0

_fp="$(_uplink_fingerprint)"
if [ -n "$_fp" ] && [ "$_fp" = "$(cat "$STATE_FILE" 2>/dev/null || true)" ]; then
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
        exit 0
    fi
fi

date +%s >"${LOCK_DIR}/ts" 2>/dev/null || true

(
    # Settle first: a down/up pair inside this window collapses into one reload.
    sleep 2
    _pass=0
    while [ "$_pass" -lt 3 ]; do
        _cur="$(_uplink_fingerprint)"
        if [ -n "$_cur" ] && [ "$_cur" = "$(cat "$STATE_FILE" 2>/dev/null || true)" ]; then
            break
        fi
        if [ ! -e "${RUN_DIR}/manual_stop" ] && [ ! -e /var/run/tachyon/manual_stop ] && _daemon_running; then
            # Only a successful reload marks this uplink as applied; otherwise the
            # next event retries instead of being skipped.
            if ! TACHYON_RELOAD_REASON="ndm_ifstate_${change:-event}" "$PROG" reload >/dev/null 2>&1; then
                break
            fi
            if [ -z "$_cur" ]; then
                break
            fi
            _post="$(_uplink_fingerprint)"
            [ -n "$_post" ] && printf '%s\n' "$_post" >"$STATE_FILE" 2>/dev/null
            [ "$_post" = "$_cur" ] && break
            _pass=$((_pass + 1))
            sleep 1
            continue
        fi
        break
    done
    rm -rf "$LOCK_DIR" 2>/dev/null || true
) >/dev/null 2>&1 &

exit 0
