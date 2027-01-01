#!/bin/sh
# shellcheck shell=dash
# Tachyon 2.0 OpenWrt & Entware Installer (with OpenWrt 1.x -> 2.0 Migration)

set -u

INSTALLER_USER_AGENT="Tachyon-Installer/2.0"
REPO_OWNER="Dushnilin"
REPO_NAME="tachyon"
CORE_REPO="Dushnilin/tachyon-core"
LOG_FILE="/tmp/tachyon-install.log"
TMP_DIR=""
FETCHER=""
PKG_MANAGER=""
PKG_IS_APK=0
GH_MIRRORS="https://ghfast.top/ https://gh-proxy.com/ https://gh-proxy.org/ https://gh.nxnow.top/ https://ghproxy.net/ https://edgeone.gh-proxy.org/"
JSDELIVR_CDN_HOSTS="https://cdn.jsdelivr.net https://gcore.jsdelivr.net https://fastly.jsdelivr.net"
_WORKING_GH_MIRROR=""
_DIRECT_FAILED=0
_WGET_SUPPORTS_IPV4=""
PROXY_URL_REQUESTED="${TACHYON_PROXY:-}"
CUSTOM_MIRROR="${TACHYON_MIRROR:-}"

ASSUME_YES=0
DRY_RUN=0
QUIET=0
TAG_REQUESTED=""
CHANNEL="auto"
PKG_FORMAT="auto"
ARCH_OVERRIDE=""
PLATFORM_OVERRIDE="auto"
EDITION="${TACHYON_EDITION:-full}"
EDITION_EXPLICIT=0
case "$EDITION" in
    light|full) ;;
    *) EDITION="full" ;;
esac
ENTWARE_ROOT="/opt"
ENTWARE_ENV=""
ENTWARE_STORAGE_FS=""
ENTWARE_STORAGE_MOUNT=""
ENTWARE_FREE_MB=0
ENTWARE_HAS_TPROXY=0
ENTWARE_HAS_TUN=0
ENTWARE_CONFIG_CREATED=0
FORCE_REINSTALL=0
SKIP_CORE=0
PREPARED_CORE_BIN=""
PREPARED_CORE_VER=""
PREPARED_CORE_PKG=""

CONNECT_TIMEOUT=15
METADATA_TIMEOUT=60
DOWNLOAD_TIMEOUT=600

log_line() {
    printf '[%s] %s\n' "$(date '+%Y-%m-%d %H:%M:%S' 2>/dev/null || echo '---')" "$1" >>"$LOG_FILE" 2>/dev/null || true
}

msg() {
    log_line "INFO $1"
    [ "$QUIET" -eq 1 ] || printf '[INFO] %s\n' "$1"
}

ok() {
    log_line "OK   $1"
    [ "$QUIET" -eq 1 ] || printf '[OK]   %s\n' "$1"
}

warn() {
    log_line "WARN $1"
    printf '[WARN] %s\n' "$1" >&2
}

err() {
    log_line "ERR  $1"
    printf '[ERR]  %s\n' "$1" >&2
}

cleanup() {
    [ -n "$TMP_DIR" ] && rm -rf "$TMP_DIR" 2>/dev/null || true
}
trap cleanup EXIT INT TERM

usage() {
    cat <<EOF
Tachyon 2.0 OpenWrt & Entware Installer

Usage: $0 [options]

  -y, --yes             Install without interactive prompts
  -n, --dry-run         Resolve release and print plan without modifying router
  -q, --quiet           Suppress informational messages
      --platform MODE   Target platform: auto, openwrt, entware (default: auto)
      --root DIR        Entware root directory (default: /opt)
      --edition ED      Package edition: full, light (default: full)
      --light           Alias for --edition light
      --channel CH      Release channel: auto, stable, beta (default: auto)
      --prerelease      Include beta/rc releases (alias for --channel beta)
      --tag VERSION     Install exact tag (e.g. v2.0.0-beta.1 or v2.0.0)
      --format FMT      Package format: auto, apk, ipk (default: auto)
      --arch ARCH       Override target arch (x86_64, i386_pentium4, aarch64,
                        armv7, armv6, riscv64, mipsel, mips)
      --proxy URL       Use HTTP/HTTPS/SOCKS5 proxy for downloads
      --mirror URL      Try custom GitHub mirror prefix first
      --reinstall       Force package reinstall over existing files
      --repair          Repair services, scripts, and package files in place
      --tachyon-core    Compatible flag (tachyon-core is the built-in engine)
      --repo OWNER/REPO Override GitHub repository (default: ${REPO_OWNER}/${REPO_NAME})
      --skip-core       Do not download/update tachyon-core
  -h, --help            Show this help

Log file: ${LOG_FILE}
EOF
}

_normalize_root_dir() {
    _nrd_val="$1"
    while [ "$_nrd_val" != "/" ]; do
        case "$_nrd_val" in
            */) _nrd_val="${_nrd_val%/}" ;;
            *) break ;;
        esac
    done
    [ -n "$_nrd_val" ] || _nrd_val="/"
    printf '%s' "$_nrd_val"
}

parse_args() {
    while [ "$#" -gt 0 ]; do
        case "$1" in
            -y|--yes) ASSUME_YES=1 ;;
            -n|--dry-run) DRY_RUN=1 ;;
            -q|--quiet) QUIET=1 ;;
            --skip-core) SKIP_CORE=1 ;;
            --tachyon-core) ;;
            --reinstall|--repair) FORCE_REINSTALL=1 ;;
            --prerelease) CHANNEL="beta" ;;
            --platform)
                shift
                [ "$#" -gt 0 ] || { err "--platform requires auto, openwrt, or entware"; return 2; }
                case "$1" in
                    auto|openwrt|entware) PLATFORM_OVERRIDE="$1" ;;
                    *) err "Invalid --platform value: $1 (expected auto, openwrt, or entware)"; return 2 ;;
                esac
                ;;
            --root)
                shift
                [ "$#" -gt 0 ] && [ -n "$1" ] || { err "--root requires a directory path"; return 2; }
                ENTWARE_ROOT="$(_normalize_root_dir "$1")"
                ;;
            --edition)
                shift
                [ "$#" -gt 0 ] || { err "--edition requires full or light"; return 2; }
                case "$1" in
                    full|light) EDITION="$1"; EDITION_EXPLICIT=1 ;;
                    *) err "Invalid --edition value: $1 (expected full or light)"; return 2 ;;
                esac
                ;;
            --light)
                EDITION="light"
                EDITION_EXPLICIT=1
                ;;
            --channel)
                shift
                [ "$#" -gt 0 ] || { err "--channel requires auto, stable, or beta"; return 2; }
                case "$1" in
                    auto|stable|beta) CHANNEL="$1" ;;
                    *) err "Invalid --channel value: $1 (expected auto, stable, or beta)"; return 2 ;;
                esac
                ;;
            --format)
                shift
                [ "$#" -gt 0 ] || { err "--format requires auto, apk, or ipk"; return 2; }
                case "$1" in
                    auto|apk|ipk)
                        PKG_FORMAT="$1"
                        ;;
                    *) err "Invalid --format value: $1 (expected auto, apk, or ipk)"; return 2 ;;
                esac
                ;;
            --arch)
                shift
                [ "$#" -gt 0 ] || { err "--arch requires a value"; return 2; }
                ARCH_OVERRIDE="$1"
                ;;
            --proxy)
                shift
                [ "$#" -gt 0 ] && [ -n "$1" ] || { err "--proxy requires a URL"; return 2; }
                PROXY_URL_REQUESTED="$1"
                ;;
            --mirror)
                shift
                [ "$#" -gt 0 ] && [ -n "$1" ] || { err "--mirror requires a URL"; return 2; }
                CUSTOM_MIRROR="$1"
                ;;
            --tag)
                shift
                [ "$#" -gt 0 ] || { err "--tag requires a value"; return 2; }
                TAG_REQUESTED="$1"
                ;;
            --repo)
                shift
                [ "$#" -gt 0 ] || { err "--repo requires OWNER/REPO"; return 2; }
                REPO_OWNER="${1%%/*}"
                REPO_NAME="${1#*/}"
                if [ -z "$REPO_OWNER" ] || [ -z "$REPO_NAME" ] || [ "$REPO_OWNER" = "$1" ]; then
                    err "Invalid --repo format: $1"
                    return 2
                fi
                ;;
            -h|--help) usage; exit 0 ;;
            *) err "Unknown option: $1"; usage >&2; return 2 ;;
        esac
        shift
    done
    [ -n "${CUSTOM_MIRROR:-}" ] && CUSTOM_MIRROR="$(_normalize_mirror_prefix "$CUSTOM_MIRROR")"
    return 0
}

command_exists() { command -v "$1" >/dev/null 2>&1; }

detect_fetcher() {
    if command_exists curl; then
        FETCHER="curl"
        return 0
    fi
    if command_exists wget; then
        FETCHER="wget"
        return 0
    fi
    err "curl or wget is required."
    return 1
}

curl_supports_doh() {
    curl --help all 2>/dev/null | grep -q -- '--doh-url' && return 0
    curl --help 2>/dev/null | grep -q -- '--doh-url' && return 0
    return 1
}

_curl_is_network_retryable_rc() {
    case "$1" in
        6|7|28|35|52|56|60) return 0 ;;
        *) return 1 ;;
    esac
}

_resolve_effective_proxy() {
    if [ -n "${PROXY_URL_REQUESTED:-}" ]; then
        printf '%s' "$PROXY_URL_REQUESTED"
    elif [ -n "${TACHYON_PROXY:-}" ]; then
        printf '%s' "$TACHYON_PROXY"
    elif [ -n "${HTTPS_PROXY:-}" ]; then
        printf '%s' "$HTTPS_PROXY"
    elif [ -n "${https_proxy:-}" ]; then
        printf '%s' "$https_proxy"
    elif [ -n "${ALL_PROXY:-}" ]; then
        printf '%s' "$ALL_PROXY"
    elif [ -n "${all_proxy:-}" ]; then
        printf '%s' "$all_proxy"
    elif [ -n "${HTTP_PROXY:-}" ]; then
        printf '%s' "$HTTP_PROXY"
    elif [ -n "${http_proxy:-}" ]; then
        printf '%s' "$http_proxy"
    fi
}

_curl_proxy_url() {
    _cpu_raw="$1"
    case "$_cpu_raw" in
        socks5://*) printf 'socks5h://%s' "${_cpu_raw#socks5://}" ;;
        socks4://*) printf 'socks4a://%s' "${_cpu_raw#socks4://}" ;;
        *) printf '%s' "$_cpu_raw" ;;
    esac
}

_export_proxy_env() {
    _epe_raw="${PROXY_URL_REQUESTED:-${TACHYON_PROXY:-}}"
    [ -n "$_epe_raw" ] || return 0
    _epe_norm="$(_curl_proxy_url "$_epe_raw")"
    ALL_PROXY="$_epe_norm"
    all_proxy="$_epe_norm"
    export ALL_PROXY all_proxy
    case "$_epe_raw" in
        http://*|https://*)
            http_proxy="$_epe_raw"
            https_proxy="$_epe_raw"
            HTTP_PROXY="$_epe_raw"
            HTTPS_PROXY="$_epe_raw"
            export http_proxy https_proxy HTTP_PROXY HTTPS_PROXY
            ;;
    esac
}

_get_working_gh_mirror() {
    if [ -n "${_WORKING_GH_MIRROR:-}" ]; then
        printf '%s' "$_WORKING_GH_MIRROR"
    elif [ -n "${TMP_DIR:-}" ] && [ -r "$TMP_DIR/working_gh_mirror" ]; then
        cat "$TMP_DIR/working_gh_mirror" 2>/dev/null || true
    fi
}

_set_working_gh_mirror() {
    _WORKING_GH_MIRROR="$1"
    if [ -n "${TMP_DIR:-}" ] && [ -d "$TMP_DIR" ]; then
        if [ -n "$1" ]; then
            printf '%s' "$1" >"$TMP_DIR/working_gh_mirror" 2>/dev/null || true
        else
            rm -f "$TMP_DIR/working_gh_mirror" 2>/dev/null || true
        fi
    fi
}

_get_direct_failed() {
    if [ "${_DIRECT_FAILED:-0}" = "1" ]; then
        printf '1'
    elif [ -n "${TMP_DIR:-}" ] && [ -r "$TMP_DIR/direct_failed" ]; then
        cat "$TMP_DIR/direct_failed" 2>/dev/null || printf '0'
    else
        printf '0'
    fi
}

_set_direct_failed() {
    _DIRECT_FAILED="$1"
    if [ -n "${TMP_DIR:-}" ] && [ -d "$TMP_DIR" ]; then
        if [ "$1" = "1" ]; then
            printf '1' >"$TMP_DIR/direct_failed" 2>/dev/null || true
        else
            rm -f "$TMP_DIR/direct_failed" 2>/dev/null || true
        fi
    fi
}

_wget_supports_ipv4() {
    if [ -z "${_WGET_SUPPORTS_IPV4:-}" ]; then
        if wget --help 2>&1 | grep -q -- '-4'; then
            _WGET_SUPPORTS_IPV4=1
        else
            _WGET_SUPPORTS_IPV4=0
        fi
    fi
    [ "$_WGET_SUPPORTS_IPV4" = "1" ]
}

_normalize_mirror_prefix() {
    _nmp_val="$1"
    while :; do
        case "$_nmp_val" in
            */) _nmp_val="${_nmp_val%/}" ;;
            *) break ;;
        esac
    done
    [ -n "$_nmp_val" ] && printf '%s/' "$_nmp_val"
}

_append_unique_candidate() {
    _auc_list="$1"
    _auc_item="$2"
    [ -n "$_auc_item" ] || { printf '%s' "$_auc_list"; return 0; }
    case " $_auc_list " in
        *" $_auc_item "*) printf '%s' "$_auc_list" ;;
        *)
            if [ -n "$_auc_list" ]; then
                printf '%s %s' "$_auc_list" "$_auc_item"
            else
                printf '%s' "$_auc_item"
            fi
            ;;
    esac
}

_build_gh_candidates() {
    _bgc_pref="$(_get_working_gh_mirror)"
    _bgc_custom=""
    [ -n "${CUSTOM_MIRROR:-}" ] && _bgc_custom="$(_normalize_mirror_prefix "$CUSTOM_MIRROR")"
    _bgc_proxy="$(_resolve_effective_proxy)"
    _bgc_df="$(_get_direct_failed)"
    _bgc_list=""

    if [ -n "$_bgc_custom" ]; then
        _bgc_list="$(_append_unique_candidate "$_bgc_list" "$_bgc_custom")"
        _bgc_list="$(_append_unique_candidate "$_bgc_list" "direct")"
        _bgc_list="$(_append_unique_candidate "$_bgc_list" "$_bgc_pref")"
    elif [ -n "$_bgc_proxy" ]; then
        _bgc_list="$(_append_unique_candidate "$_bgc_list" "direct")"
        _bgc_list="$(_append_unique_candidate "$_bgc_list" "$_bgc_pref")"
    elif [ -n "$_bgc_pref" ] && [ "$_bgc_df" = "1" ]; then
        _bgc_list="$(_append_unique_candidate "$_bgc_list" "$_bgc_pref")"
        for _bgc_m in $GH_MIRRORS; do
            _bgc_list="$(_append_unique_candidate "$_bgc_list" "$_bgc_m")"
        done
        _bgc_list="$(_append_unique_candidate "$_bgc_list" "direct")"
        printf '%s' "$_bgc_list"
        return 0
    else
        _bgc_list="$(_append_unique_candidate "$_bgc_list" "direct")"
        _bgc_list="$(_append_unique_candidate "$_bgc_list" "$_bgc_pref")"
    fi

    for _bgc_m in $GH_MIRRORS; do
        _bgc_list="$(_append_unique_candidate "$_bgc_list" "$_bgc_m")"
    done
    printf '%s' "$_bgc_list"
}

_raw_github_to_jsdelivr_urls() {
    _rgj_url="$1"
    case "$_rgj_url" in
        https://raw.githubusercontent.com/*)
            _rgj_tail="${_rgj_url#https://raw.githubusercontent.com/}"
            _rgj_tail="${_rgj_tail%%\?*}"
            _rgj_tail="${_rgj_tail%%#*}"
            case "$_rgj_tail" in */*) ;; *) return 0 ;; esac
            _rgj_owner="${_rgj_tail%%/*}"
            _rgj_rest="${_rgj_tail#*/}"
            case "$_rgj_rest" in */*) ;; *) return 0 ;; esac
            _rgj_repo="${_rgj_rest%%/*}"
            _rgj_rest="${_rgj_rest#*/}"
            case "$_rgj_rest" in */*) ;; *) return 0 ;; esac
            _rgj_ref="${_rgj_rest%%/*}"
            _rgj_file="${_rgj_rest#*/}"
            if [ -n "$_rgj_owner" ] && [ -n "$_rgj_repo" ] && [ -n "$_rgj_ref" ] && [ -n "$_rgj_file" ]; then
                for _rgj_host in $JSDELIVR_CDN_HOSTS; do
                    printf '%s/gh/%s/%s@%s/%s\n' "$_rgj_host" "$_rgj_owner" "$_rgj_repo" "$_rgj_ref" "$_rgj_file"
                done
            fi
            ;;
    esac
}

_file_looks_like_html() {
    _flh_head="$(head -c 512 "$1" 2>/dev/null | tr -d '\000' | tr 'A-Z' 'a-z')"
    case "$_flh_head" in
        *'<!doctype'*|*'<html'*|*'<head'*|*'error code:'*) return 0 ;;
        *) return 1 ;;
    esac
}

_body_looks_like_html() {
    _blh_head="$(printf '%s' "$1" | head -c 512 2>/dev/null | tr -d '\000' | tr 'A-Z' 'a-z')"
    case "$_blh_head" in
        *'<!doctype'*|*'<html'*|*'<head'*|*'error code:'*) return 0 ;;
        *) return 1 ;;
    esac
}

_is_valid_release_json() {
    _vrj_body="$1"
    [ -n "$_vrj_body" ] || return 1
    _body_looks_like_html "$_vrj_body" && return 1
    case "$_vrj_body" in
        *'"tag_name"'*|*'"assets"'*) return 0 ;;
        *) return 1 ;;
    esac
}

_is_valid_atom_feed() {
    _vaf_body="$1"
    [ -n "$_vaf_body" ] || return 1
    _body_looks_like_html "$_vaf_body" && return 1
    case "$_vaf_body" in
        *'<feed'*|*'<entry'*|*'/releases/tag/'*) return 0 ;;
        *) return 1 ;;
    esac
}

_validate_downloaded_payload() {
    _vdp_file="$1"
    _vdp_kind="${2:-generic}"
    [ -s "$_vdp_file" ] || return 1
    if _file_looks_like_html "$_vdp_file"; then
        return 1
    fi
    case "$_vdp_kind" in
        sha256)
            _vdp_tab="$(printf '\t')"
            grep -qE "^[0-9a-fA-F]{64}[ ${_vdp_tab}]+" "$_vdp_file" 2>/dev/null || return 1
            ;;
        pkg)
            _vdp_sz="$(wc -c < "$_vdp_file" 2>/dev/null | tr -d ' \t\r\n' || echo 0)"
            case "$_vdp_sz" in ''|*[!0-9]*) _vdp_sz=0 ;; esac
            [ "$_vdp_sz" -gt 1024 ] 2>/dev/null || return 1
            _vdp_magic4="$(head -c 4 "$_vdp_file" 2>/dev/null | tr -d '\000' || true)"
            _vdp_magic2="$(head -c 2 "$_vdp_file" 2>/dev/null | tr -d '\000' || true)"
            _vdp_gz="$(printf '\037\213')"
            case "$_vdp_magic4" in
                ADBd*|"!<ar"*) return 0 ;;
            esac
            [ "$_vdp_magic2" = "$_vdp_gz" ] && return 0
            tar -ztf "$_vdp_file" >/dev/null 2>&1 && return 0
            return 1
            ;;
    esac
    return 0
}

http_get_once() {
    _try="$1"
    case "$FETCHER" in
        curl)
            _hgo_proxy="$(_resolve_effective_proxy)"
            _hgo_rc=0
            if [ -n "$_hgo_proxy" ]; then
                _hgo_cp="$(_curl_proxy_url "$_hgo_proxy")"
                _hgo_res="$(curl -x "$_hgo_cp" -A "$INSTALLER_USER_AGENT" --connect-timeout "$CONNECT_TIMEOUT" --speed-limit 1024 --speed-time 15 --max-time "$METADATA_TIMEOUT" -fsSL "$_try" 2>/dev/null)" || _hgo_rc=$?
                if [ "$_hgo_rc" -ne 0 ] && _curl_is_network_retryable_rc "$_hgo_rc"; then
                    _hgo_rc=0
                    _hgo_res="$(curl -4 -x "$_hgo_cp" -A "$INSTALLER_USER_AGENT" --connect-timeout "$CONNECT_TIMEOUT" --speed-limit 1024 --speed-time 15 --max-time "$METADATA_TIMEOUT" -fsSL "$_try" 2>/dev/null)" || _hgo_rc=$?
                fi
                [ "$_hgo_rc" -eq 0 ] || return "$_hgo_rc"
                printf '%s' "$_hgo_res"
                return 0
            fi
            _hgo_res="$(curl -A "$INSTALLER_USER_AGENT" --connect-timeout "$CONNECT_TIMEOUT" --speed-limit 1024 --speed-time 15 --max-time "$METADATA_TIMEOUT" -fsSL "$_try" 2>/dev/null)" || _hgo_rc=$?
            if [ "$_hgo_rc" -ne 0 ] && _curl_is_network_retryable_rc "$_hgo_rc"; then
                _hgo_rc=0
                _hgo_res="$(curl -4 -A "$INSTALLER_USER_AGENT" --connect-timeout "$CONNECT_TIMEOUT" --speed-limit 1024 --speed-time 15 --max-time "$METADATA_TIMEOUT" -fsSL "$_try" 2>/dev/null)" || _hgo_rc=$?
            fi
            if [ "$_hgo_rc" -ne 0 ] && _curl_is_network_retryable_rc "$_hgo_rc" && curl_supports_doh; then
                for _hgo_doh in "https://dns.google/dns-query" "https://1.1.1.1/dns-query"; do
                    _hgo_rc=0
                    _hgo_res="$(curl -4 -A "$INSTALLER_USER_AGENT" --doh-url "$_hgo_doh" --connect-timeout "$CONNECT_TIMEOUT" --speed-limit 1024 --speed-time 15 --max-time "$METADATA_TIMEOUT" -fsSL "$_try" 2>/dev/null)" || _hgo_rc=$?
                    [ "$_hgo_rc" -eq 0 ] && break
                    _curl_is_network_retryable_rc "$_hgo_rc" || break
                done
            fi
            [ "$_hgo_rc" -eq 0 ] || return "$_hgo_rc"
            printf '%s' "$_hgo_res"
            ;;
        wget)
            _hgo_t0="$(date +%s 2>/dev/null || echo 0)"
            _hgo_rc=0
            _hgo_res="$(wget -U "$INSTALLER_USER_AGENT" -T "$CONNECT_TIMEOUT" -qO- "$_try" 2>/dev/null)" || _hgo_rc=$?
            if [ "$_hgo_rc" -ne 0 ] || [ -z "$_hgo_res" ]; then
                _hgo_t1="$(date +%s 2>/dev/null || echo "$_hgo_t0")"
                _hgo_el=$((_hgo_t1 - _hgo_t0))
                if [ "$_hgo_el" -lt $((CONNECT_TIMEOUT - 1)) ]; then
                    if _wget_supports_ipv4; then
                        _hgo_res="$(wget -4 -U "$INSTALLER_USER_AGENT" --no-check-certificate -T "$CONNECT_TIMEOUT" -qO- "$_try" 2>/dev/null)" || true
                    else
                        _hgo_res="$(wget -U "$INSTALLER_USER_AGENT" --no-check-certificate -T "$CONNECT_TIMEOUT" -qO- "$_try" 2>/dev/null)" || true
                    fi
                fi
            fi
            [ -n "$_hgo_res" ] || return 1
            printf '%s' "$_hgo_res"
            ;;
        *)
            return 1
            ;;
    esac
}

http_get() {
    _url="$1"
    case "$_url" in
        https://api.github.com/*|https://github.com/*/releases.atom|https://github.com/*)
            _hg_candidates="$(_build_gh_candidates)"
            for _hg_c in $_hg_candidates; do
                if [ "$_hg_c" = "direct" ]; then
                    _hg_try="$_url"
                else
                    _hg_try="${_hg_c}${_url}"
                fi
                _hg_body="$(http_get_once "$_hg_try" 2>/dev/null || true)"
                _hg_valid=0
                case "$_url" in
                    https://api.github.com/*)
                        _is_valid_release_json "$_hg_body" && _hg_valid=1
                        ;;
                    https://github.com/*/releases.atom)
                        _is_valid_atom_feed "$_hg_body" && _hg_valid=1
                        ;;
                    *)
                        [ -n "$_hg_body" ] && ! _body_looks_like_html "$_hg_body" && _hg_valid=1
                        ;;
                esac
                if [ "$_hg_valid" -eq 1 ]; then
                    if [ "$_hg_c" = "direct" ]; then
                        _set_direct_failed 0
                        _set_working_gh_mirror ""
                    else
                        _set_working_gh_mirror "$_hg_c"
                    fi
                    printf '%s' "$_hg_body"
                    return 0
                elif [ "$_hg_c" = "direct" ]; then
                    _set_direct_failed 1
                fi
            done
            return 1
            ;;
        https://raw.githubusercontent.com/*)
            _hg_jsd="$(_raw_github_to_jsdelivr_urls "$_url")"
            _hg_raw_candidates=""
            [ -n "${CUSTOM_MIRROR:-}" ] && _hg_raw_candidates="${CUSTOM_MIRROR}${_url}"
            if [ "$(_get_direct_failed)" != "1" ] || [ -n "$(_resolve_effective_proxy)" ]; then
                _hg_raw_candidates="${_hg_raw_candidates:+$_hg_raw_candidates }${_url}"
            fi
            for _hg_j in $_hg_jsd; do
                _hg_raw_candidates="${_hg_raw_candidates:+$_hg_raw_candidates }${_hg_j}"
            done
            _hg_pref="$(_get_working_gh_mirror)"
            [ -n "$_hg_pref" ] && _hg_raw_candidates="${_hg_raw_candidates:+$_hg_raw_candidates }${_hg_pref}${_url}"
            for _hg_m in $GH_MIRRORS; do
                [ "$_hg_m" = "$_hg_pref" ] && continue
                _hg_raw_candidates="${_hg_raw_candidates:+$_hg_raw_candidates }${_hg_m}${_url}"
            done
            for _hg_try in $_hg_raw_candidates; do
                _hg_body="$(http_get_once "$_hg_try" 2>/dev/null || true)"
                if [ -n "$_hg_body" ] && ! _body_looks_like_html "$_hg_body"; then
                    printf '%s' "$_hg_body"
                    return 0
                fi
            done
            return 1
            ;;
        *)
            http_get_once "$_url"
            ;;
    esac
}

download_file_once() {
    _dfo_url="$1"; _dfo_dst="$2"
    case "$FETCHER" in
        curl)
            _dfo_proxy="$(_resolve_effective_proxy)"
            _dfo_rc=0
            if [ -n "$_dfo_proxy" ]; then
                _dfo_cp="$(_curl_proxy_url "$_dfo_proxy")"
                curl -x "$_dfo_cp" -A "$INSTALLER_USER_AGENT" --connect-timeout "$CONNECT_TIMEOUT" --speed-limit 1024 --speed-time 15 --max-time "$DOWNLOAD_TIMEOUT" -fsSL "$_dfo_url" -o "$_dfo_dst" || _dfo_rc=$?
                _dfo_partial=0
                [ -s "$_dfo_dst" ] && _dfo_partial=1
                [ "$_dfo_rc" -eq 0 ] && [ "$_dfo_partial" -eq 1 ] && return 0
                rm -f "$_dfo_dst"
                if [ "$_dfo_partial" -eq 0 ] && _curl_is_network_retryable_rc "$_dfo_rc"; then
                    _dfo_rc=0
                    curl -4 -x "$_dfo_cp" -A "$INSTALLER_USER_AGENT" --connect-timeout "$CONNECT_TIMEOUT" --speed-limit 1024 --speed-time 15 --max-time "$DOWNLOAD_TIMEOUT" -fsSL "$_dfo_url" -o "$_dfo_dst" || _dfo_rc=$?
                    [ "$_dfo_rc" -eq 0 ] && [ -s "$_dfo_dst" ] && return 0
                    rm -f "$_dfo_dst"
                fi
                return "${_dfo_rc:-1}"
            fi

            curl -A "$INSTALLER_USER_AGENT" --connect-timeout "$CONNECT_TIMEOUT" --speed-limit 1024 --speed-time 15 --max-time "$DOWNLOAD_TIMEOUT" -fsSL "$_dfo_url" -o "$_dfo_dst" || _dfo_rc=$?
            _dfo_partial=0
            [ -s "$_dfo_dst" ] && _dfo_partial=1
            [ "$_dfo_rc" -eq 0 ] && [ "$_dfo_partial" -eq 1 ] && return 0
            rm -f "$_dfo_dst"
            if [ "$_dfo_rc" -eq 28 ] && [ "$_dfo_partial" -eq 1 ]; then
                return 28
            fi
            if _curl_is_network_retryable_rc "$_dfo_rc"; then
                if [ "$_dfo_partial" -eq 0 ]; then
                    _dfo_rc=0
                    curl -4 -A "$INSTALLER_USER_AGENT" --connect-timeout "$CONNECT_TIMEOUT" --speed-limit 1024 --speed-time 15 --max-time "$DOWNLOAD_TIMEOUT" -fsSL "$_dfo_url" -o "$_dfo_dst" || _dfo_rc=$?
                    _dfo_partial=0
                    [ -s "$_dfo_dst" ] && _dfo_partial=1
                    [ "$_dfo_rc" -eq 0 ] && [ "$_dfo_partial" -eq 1 ] && return 0
                    rm -f "$_dfo_dst"
                    if [ "$_dfo_rc" -eq 28 ] && [ "$_dfo_partial" -eq 1 ]; then
                        return 28
                    fi
                fi
                if _curl_is_network_retryable_rc "$_dfo_rc" && curl_supports_doh; then
                    for _dfo_doh in "https://dns.google/dns-query" "https://1.1.1.1/dns-query"; do
                        rm -f "$_dfo_dst"
                        _dfo_rc=0
                        curl -4 -A "$INSTALLER_USER_AGENT" --doh-url "$_dfo_doh" --connect-timeout "$CONNECT_TIMEOUT" --speed-limit 1024 --speed-time 15 --max-time "$DOWNLOAD_TIMEOUT" -fsSL "$_dfo_url" -o "$_dfo_dst" || _dfo_rc=$?
                        [ "$_dfo_rc" -eq 0 ] && [ -s "$_dfo_dst" ] && return 0
                        rm -f "$_dfo_dst"
                        _curl_is_network_retryable_rc "$_dfo_rc" || break
                    done
                fi
            fi
            return "${_dfo_rc:-1}"
            ;;
        wget)
            _dfo_t0="$(date +%s 2>/dev/null || echo 0)"
            if wget -U "$INSTALLER_USER_AGENT" -T "$CONNECT_TIMEOUT" -q -O "$_dfo_dst" "$_dfo_url" 2>/dev/null && [ -s "$_dfo_dst" ]; then
                return 0
            fi
            _dfo_partial=0
            [ -s "$_dfo_dst" ] && _dfo_partial=1
            rm -f "$_dfo_dst"
            [ "$_dfo_partial" -eq 1 ] && return 1
            _dfo_t1="$(date +%s 2>/dev/null || echo "$_dfo_t0")"
            _dfo_el=$((_dfo_t1 - _dfo_t0))
            if [ "$_dfo_el" -lt $((CONNECT_TIMEOUT - 1)) ]; then
                if _wget_supports_ipv4; then
                    wget -4 -U "$INSTALLER_USER_AGENT" --no-check-certificate -T "$CONNECT_TIMEOUT" -q -O "$_dfo_dst" "$_dfo_url" 2>/dev/null && [ -s "$_dfo_dst" ] && return 0
                else
                    wget -U "$INSTALLER_USER_AGENT" --no-check-certificate -T "$CONNECT_TIMEOUT" -q -O "$_dfo_dst" "$_dfo_url" 2>/dev/null && [ -s "$_dfo_dst" ] && return 0
                fi
                rm -f "$_dfo_dst"
            fi
            return 1
            ;;
        *) return 1 ;;
    esac
}

download_file() {
    _url="$1"
    _dst="$2"
    _label="$3"
    _kind="${4:-}"
    if [ -z "$_kind" ]; then
        case "$_dst:$_label" in
            *SHA256SUMS*|*sha256sums*) _kind="sha256" ;;
            *.apk*|*.ipk*|*.tar.gz*) _kind="pkg" ;;
            *) _kind="generic" ;;
        esac
    fi
    _df_candidates="$(_build_gh_candidates)"
    _df_total=0
    for _df_c in $_df_candidates; do _df_total=$((_df_total + 1)); done
    _df_attempt=1
    for _df_c in $_df_candidates; do
        if [ "$_df_c" = "direct" ]; then
            _try="$_url"
        else
            _try="${_df_c}${_url}"
        fi
        msg "Downloading ${_label} (attempt ${_df_attempt}/${_df_total})..."
        rm -f "$_dst"
        if download_file_once "$_try" "$_dst" && _validate_downloaded_payload "$_dst" "$_kind"; then
            if [ "$_df_c" = "direct" ]; then
                _set_direct_failed 0
                _set_working_gh_mirror ""
            else
                _set_working_gh_mirror "$_df_c"
            fi
            return 0
        elif [ "$_df_c" = "direct" ]; then
            _set_direct_failed 1
        fi
        rm -f "$_dst"
        _df_attempt=$((_df_attempt + 1))
        [ "$_df_attempt" -le "$_df_total" ] && sleep 1
    done
    return 1
}

_arm_cpuinfo_lacks_vfp() {
    _ci="${TACHYON_PROC_CPUINFO:-/proc/cpuinfo}"
    [ -r "$_ci" ] || return 1
    awk '
        tolower($0) ~ /^features[[:space:]]*:/ {
            has_features = 1
            for (i = 1; i <= NF; i++) {
                f = tolower($i)
                if (f == "vfp" || f == "neon" || f == "vfpd32" || f ~ /^vfpv[0-9]/) {
                    has_vfp = 1
                }
            }
        }
        END { exit (has_features && !has_vfp) ? 0 : 1 }
    ' "$_ci" 2>/dev/null
}

detect_arch() {
    if [ -n "$ARCH_OVERRIDE" ]; then
        case "$ARCH_OVERRIDE" in
            aarch64|x86_64|i386_pentium4|armv7|armv6|riscv64|mipsel|mips)
                echo "$ARCH_OVERRIDE"
                return 0
                ;;
            *)
                err "Unsupported --arch '${ARCH_OVERRIDE}'. Supported: x86_64, i386_pentium4, aarch64, armv7, armv6, riscv64, mipsel, mips"
                return 1
                ;;
        esac
    fi
    _dist_arch=""
    if [ -r /etc/openwrt_release ]; then
        _dist_arch="$(sed -n "s/^DISTRIB_ARCH=['\"]\{0,1\}\([^'\"]*\)['\"]\{0,1\}.*/\1/p" /etc/openwrt_release 2>/dev/null | head -n 1)"
    fi
    _apk_arch=""
    if [ -r /etc/apk/arch ]; then
        _apk_arch="$(tr '\r\n' '  ' < /etc/apk/arch 2>/dev/null || true)"
    fi
    if command_exists apk; then
        _apk_print="$(apk --print-arch 2>/dev/null || true)"
        [ -n "$_apk_print" ] && _apk_arch="${_apk_arch} ${_apk_print}"
    fi
    _opkg_arch=""
    if command_exists opkg; then
        _opkg_arch="$(opkg print-architecture 2>/dev/null | awk '$1 == "arch" && $2 != "all" && $2 != "noarch" {printf "%s ", $2}' || true)"
    fi
    _uname="$(uname -m 2>/dev/null || echo unknown)"
    _raw="${_dist_arch} ${_apk_arch} ${_opkg_arch} ${_uname}"
    case "$_raw" in
        *aarch64*|*arm64*) echo "aarch64" ;;
        *x86_64*|*amd64*) echo "x86_64" ;;
        *riscv64*) echo "riscv64" ;;
        *mips64*)
            err "64-bit MIPS (${_raw}) is not supported; supported targets: x86_64, i386_pentium4, aarch64, armv7, armv6, riscv64, mipsel, mips"
            return 1
            ;;
        *mipsel*|*mips32el*) echo "mipsel" ;;
        *mips*) echo "mips" ;;
        *arm_cortex*|*armv7*)
            if _arm_cpuinfo_lacks_vfp; then
                echo "armv6"
            else
                echo "armv7"
            fi
            ;;
        *arm*) echo "armv6" ;;
        *i386_pentium4*|*i686*|*i586*|*i386*) echo "i386_pentium4" ;;
        *)
            err "Unsupported architecture: ${_raw}"
            return 1
            ;;
    esac
}

detect_pkg_manager() {
    if command_exists apk && [ -d /lib/apk/db ]; then
        PKG_MANAGER="apk"
        PKG_IS_APK=1
        return 0
    fi
    if command_exists opkg; then
        PKG_MANAGER="opkg"
        PKG_IS_APK=0
        return 0
    fi
    warn "Neither apk nor opkg found; dependency installation will be skipped."
    return 0
}

resolve_pkg_format() {
    if [ "$PKG_FORMAT" != "auto" ]; then
        echo "$PKG_FORMAT"
        return 0
    fi
    if [ "$PKG_IS_APK" -eq 1 ]; then
        echo "apk"
    elif [ "$PKG_MANAGER" = "opkg" ]; then
        echo "ipk"
    else
        err "OpenWrt apk or opkg package manager not found; specify --format apk or --format ipk"
        return 1
    fi
}

pkg_installed() {
    _p="$1"
    if [ "$PKG_IS_APK" -eq 1 ]; then
        apk info -e "$_p" >/dev/null 2>&1
    elif [ "$PKG_MANAGER" = "opkg" ]; then
        opkg status "$_p" 2>/dev/null | grep -q '^Status: .* installed'
    else
        return 1
    fi
}

kernel_module_present() {
    _mod="$1"
    _krel="${TACHYON_UNAME_R:-$(uname -r 2>/dev/null || true)}"
    _mod_root="${TACHYON_MODULES_ROOT:-/lib/modules}"
    _sys_root="${TACHYON_SYS_MODULES_ROOT:-/sys/module}"

    [ -d "${_sys_root}/${_mod}" ] && return 0
    if [ -n "$_krel" ] && [ -r "${_mod_root}/${_krel}/modules.builtin" ] && \
       grep -qE "(^|/)${_mod}\\.ko(\\.|$)" "${_mod_root}/${_krel}/modules.builtin" 2>/dev/null; then
        return 0
    fi
    if [ -n "$_krel" ] && [ -d "${_mod_root}/${_krel}" ] && \
       find "${_mod_root}/${_krel}" -type f \( -name "${_mod}.ko" -o -name "${_mod}.ko.gz" -o -name "${_mod}.ko.xz" -o -name "${_mod}.ko.zst" \) 2>/dev/null | grep -q .; then
        return 0
    fi
    return 1
}

ensure_inet_diag_autoload() {
    if [ "${DRY_RUN:-0}" -eq 0 ]; then
        _mod_d="${TACHYON_MODULES_D_DIR:-/etc/modules.d}"
        if [ -d "$_mod_d" ] && [ -w "$_mod_d" ] && [ ! -f "${_mod_d}/55-tachyon-inet-diag" ]; then
            printf 'inet_diag\ntcp_diag\nudp_diag\n' > "${_mod_d}/55-tachyon-inet-diag" 2>/dev/null || true
        fi
        if [ "${TACHYON_INSTALLER_TEST:-0}" != "1" ] && command_exists modprobe; then
            modprobe inet_diag >/dev/null 2>&1 || true
            modprobe tcp_diag >/dev/null 2>&1 || true
            modprobe udp_diag >/dev/null 2>&1 || true
        fi
    fi
}

kmod_pkg_satisfied() {
    _p="$1"
    if pkg_installed "$_p"; then
        return 0
    fi
    case "$_p" in
        kmod-inet-diag)
            if kernel_module_present inet_diag && kernel_module_present tcp_diag && kernel_module_present udp_diag; then
                ensure_inet_diag_autoload
                return 0
            fi
            ;;
        kmod-tun)
            if kernel_module_present tun || [ -c /dev/net/tun ]; then
                return 0
            fi
            ;;
        kmod-nft-tproxy)
            if kernel_module_present nft_tproxy; then
                return 0
            fi
            ;;
    esac
    return 1
}

install_system_deps() {
    [ -n "$PKG_MANAGER" ] || return 0
    _deps="ca-bundle curl nftables ip-full kmod-nft-tproxy kmod-tun kmod-inet-diag"
    _missing=""
    for _d in $_deps; do
        case "$_d" in
            kmod-*)
                if ! pkg_installed "$_d"; then
                    if kmod_pkg_satisfied "$_d"; then
                        ok "Kernel module ${_d} is already provided by the current kernel"
                    else
                        _missing="${_missing} ${_d}"
                    fi
                fi
                ;;
            *)
                if ! pkg_installed "$_d"; then
                    _missing="${_missing} ${_d}"
                fi
                ;;
        esac
    done
    [ -n "$_missing" ] || { ok "System runtime packages already present"; detect_fetcher || true; return 0; }

    msg "Installing required system packages:${_missing}"
    if [ "$PKG_IS_APK" -eq 1 ]; then
        apk update >/dev/null 2>&1 || true
        # shellcheck disable=SC2086
        if ! apk add --no-cache $_missing >>"$LOG_FILE" 2>&1; then
            for _d in $_missing; do
                apk add --no-cache "$_d" >>"$LOG_FILE" 2>&1 || warn "Package failed to install: ${_d}"
            done
        fi
    else
        opkg update >/dev/null 2>&1 || true
        # shellcheck disable=SC2086
        opkg install $_missing >>"$LOG_FILE" 2>&1 || warn "Some packages failed to install:${_missing}"
    fi
    detect_fetcher || true
}

ensure_bootstrap_fetcher() {
    [ "$DRY_RUN" -eq 1 ] && return 0
    [ -n "$PKG_MANAGER" ] || return 0
    _ebf_missing=""
    command_exists curl || _ebf_missing="${_ebf_missing} curl"
    pkg_installed ca-bundle || _ebf_missing="${_ebf_missing} ca-bundle"
    if [ -n "$_ebf_missing" ]; then
        msg "Bootstrapping TLS and download tools:${_ebf_missing}"
        _ebf_saved_ap="${ALL_PROXY-__UNSET__}"
        _ebf_saved_apl="${all_proxy-__UNSET__}"
        _ebf_saved_hp="${http_proxy-__UNSET__}"
        _ebf_saved_hps="${https_proxy-__UNSET__}"
        _ebf_saved_HP="${HTTP_PROXY-__UNSET__}"
        _ebf_saved_HPS="${HTTPS_PROXY-__UNSET__}"
        unset ALL_PROXY all_proxy
        case "${http_proxy:-}" in socks*) unset http_proxy ;; esac
        case "${https_proxy:-}" in socks*) unset https_proxy ;; esac
        case "${HTTP_PROXY:-}" in socks*) unset HTTP_PROXY ;; esac
        case "${HTTPS_PROXY:-}" in socks*) unset HTTPS_PROXY ;; esac

        if [ "$PKG_IS_APK" -eq 1 ]; then
            apk update >/dev/null 2>&1 || true
            # shellcheck disable=SC2086
            apk add --no-cache $_ebf_missing >>"$LOG_FILE" 2>&1 || warn "Could not preinstall${_ebf_missing}; continuing with $FETCHER"
        else
            opkg update >/dev/null 2>&1 || true
            # shellcheck disable=SC2086
            opkg install $_ebf_missing >>"$LOG_FILE" 2>&1 || warn "Could not preinstall${_ebf_missing}; continuing with $FETCHER"
        fi

        [ "$_ebf_saved_ap" = "__UNSET__" ] && unset ALL_PROXY || { ALL_PROXY="$_ebf_saved_ap"; export ALL_PROXY; }
        [ "$_ebf_saved_apl" = "__UNSET__" ] && unset all_proxy || { all_proxy="$_ebf_saved_apl"; export all_proxy; }
        [ "$_ebf_saved_hp" = "__UNSET__" ] && unset http_proxy || { http_proxy="$_ebf_saved_hp"; export http_proxy; }
        [ "$_ebf_saved_hps" = "__UNSET__" ] && unset https_proxy || { https_proxy="$_ebf_saved_hps"; export https_proxy; }
        [ "$_ebf_saved_HP" = "__UNSET__" ] && unset HTTP_PROXY || { HTTP_PROXY="$_ebf_saved_HP"; export HTTP_PROXY; }
        [ "$_ebf_saved_HPS" = "__UNSET__" ] && unset HTTPS_PROXY || { HTTPS_PROXY="$_ebf_saved_HPS"; export HTTPS_PROXY; }

        detect_fetcher || true
    fi
    if [ "$FETCHER" = "wget" ]; then
        case "$(_resolve_effective_proxy)" in
            socks*)
                warn "Configured SOCKS proxy requires curl, but only wget/uclient-fetch is available"
                ;;
        esac
    fi
    return 0
}

write_if_changed() {
    _wic_path="$1"
    _wic_content="$2"
    [ "$DRY_RUN" -eq 1 ] && return 0
    _wic_dir="$(dirname "$_wic_path")"
    [ -d "$_wic_dir" ] || mkdir -p "$_wic_dir" 2>/dev/null || return 1
    _wic_tmp="${_wic_path}.tmp.$$"
    printf '%s' "$_wic_content" >"$_wic_tmp" || { rm -f "$_wic_tmp" 2>/dev/null || true; return 1; }
    if [ -f "$_wic_path" ] && cmp -s "$_wic_path" "$_wic_tmp" 2>/dev/null; then
        rm -f "$_wic_tmp" 2>/dev/null || true
        return 0
    fi
    mv -f "$_wic_tmp" "$_wic_path"
}

install_pkg_best_effort() {
    _pkg="$1"
    [ -n "$PKG_MANAGER" ] || return 1
    pkg_installed "$_pkg" && return 0
    if [ "$PKG_IS_APK" -eq 1 ]; then
        apk add --no-cache "$_pkg" >>"$LOG_FILE" 2>&1 && return 0
        apk update >/dev/null 2>&1 || true
        apk add --no-cache "$_pkg" >>"$LOG_FILE" 2>&1 && return 0
    elif [ "$PKG_MANAGER" = "opkg" ]; then
        opkg install "$_pkg" >>"$LOG_FILE" 2>&1 && return 0
        opkg update >/dev/null 2>&1 || true
        opkg install "$_pkg" >>"$LOG_FILE" 2>&1 && return 0
    fi
    return 1
}

ensure_tcp_bbr_best_effort() {
    if [ "$DRY_RUN" -eq 1 ]; then
        msg "[dry-run] would probe/install kmod-tcp-bbr best-effort and configure TCP BBR if supported"
        return 0
    fi
    _bbr_uci="1"
    if command_exists uci; then
        _bbr_uci="$(uci -q get tachyon.settings.tcp_bbr 2>/dev/null || echo '1')"
    fi
    [ "$_bbr_uci" = "0" ] && return 0

    _avail_cc="${TACHYON_PROC_TCP_AVAIL_CC:-/proc/sys/net/ipv4/tcp_available_congestion_control}"
    _conf_file="${TACHYON_SYSCTL_BBR_CONF:-/etc/sysctl.d/99-tachyon-bbr.conf}"

    if ! grep -qw bbr "$_avail_cc" 2>/dev/null; then
        modprobe tcp_bbr >/dev/null 2>&1 || true
    fi
    if ! grep -qw bbr "$_avail_cc" 2>/dev/null; then
        if install_pkg_best_effort kmod-tcp-bbr; then
            modprobe tcp_bbr >/dev/null 2>&1 || true
        else
            warn "kmod-tcp-bbr is unavailable for the current kernel; skipping kernel TCP BBR (userspace BBR remains active)"
        fi
    fi
    if ! grep -qw bbr "$_avail_cc" 2>/dev/null; then
        msg "Kernel TCP BBR is unavailable; skipping 99-tachyon-bbr.conf (userspace BBR remains active)"
        return 0
    fi

    modprobe sch_fq >/dev/null 2>&1 || true
    _qdisc="fq_codel"
    if sysctl -w net.core.default_qdisc=fq >/dev/null 2>&1; then
        _qdisc="fq"
    else
        sysctl -w net.core.default_qdisc=fq_codel >/dev/null 2>&1 || true
    fi
    sysctl -w net.ipv4.tcp_congestion_control=bbr >/dev/null 2>&1 || true

    _desired="$(printf 'net.core.default_qdisc=%s\nnet.ipv4.tcp_congestion_control=bbr\n' "$_qdisc")"
    write_if_changed "$_conf_file" "$_desired" || warn "Could not write $_conf_file"
    return 0
}

verify_sha256_file() {
    _file="$1"
    _sums="$2"
    _asset_name="$3"

    if ! command_exists sha256sum; then
        warn "sha256sum not available; skipping checksum verification for ${_asset_name}"
        return 0
    fi

    _expected="$(awk -v name="$_asset_name" '
        {
            f = $2;
            gsub(/^\*/, "", f);
            sub(/^.*\//, "", f);
            if (f == name) { print tolower($1); exit }
        }
    ' "$_sums" 2>/dev/null)"

    if [ -z "$_expected" ]; then
        err "Checksum entry for ${_asset_name} not found in SHA256SUMS"
        return 1
    fi

    _actual="$(sha256sum "$_file" | awk '{print tolower($1)}')"
    if [ "$_actual" != "$_expected" ]; then
        err "SHA-256 mismatch for ${_asset_name}: expected ${_expected}, got ${_actual}"
        return 1
    fi
    ok "SHA-256 verified for ${_asset_name}"
}

is_v2_tag() {
    printf '%s' "$1" | grep -Eq '^v?([2-9]|[1-9][0-9]+)[.]'
}

is_prerelease_tag() {
    case "$1" in
        *-*) return 0 ;;
        *) return 1 ;;
    esac
}

resolve_core_release_tag() {
    _repo="$1"
    _api_url="https://api.github.com/repos/${_repo}/releases/latest"
    _json="$(http_get "$_api_url" || true)"
    _tag="$(printf '%s' "$_json" | tr '\n' ' ' | sed -n 's/.*"tag_name"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' | head -n 1)"
    if [ -n "$_tag" ]; then
        echo "$_tag"
        return 0
    fi
    _atom="$(http_get "https://github.com/${_repo}/releases.atom" || true)"
    _tag="$(printf '%s' "$_atom" | sed -n 's|.*/releases/tag/\([^"/?<]*\)".*|\1|p' | head -n 1)"
    [ -n "$_tag" ] || return 1
    echo "$_tag"
}

parse_releases_json_tags() {
    tr ',' '\n' | awk '
    function flush_rel() {
        if (tag != "" && draft != 1) {
            print tag
        }
        tag = ""; draft = 0
    }
    {
        if ($0 ~ /"draft"[[:space:]]*:[[:space:]]*true/) draft = 1
        if (match($0, /"tag_name"[[:space:]]*:[[:space:]]*"[^"]+"/)) {
            s = substr($0, RSTART, RLENGTH)
            sub(/^.*"tag_name"[[:space:]]*:[[:space:]]*"/, "", s)
            sub(/".*$/, "", s)
            tag = s
        }
        if ($0 ~ /"published_at"[[:space:]]*:/) {
            flush_rel()
        }
    }
    END { flush_rel() }
    '
}

pick_best_v2_tag() {
    _tags="$1"
    _first_pre=""
    for _t in $_tags; do
        is_v2_tag "$_t" || continue
        if [ "$CHANNEL" = "beta" ]; then
            echo "$_t"
            return 0
        fi
        if is_prerelease_tag "$_t"; then
            [ -n "$_first_pre" ] || _first_pre="$_t"
        else
            echo "$_t"
            return 0
        fi
    done
    if [ "$CHANNEL" = "auto" ] && [ -n "$_first_pre" ]; then
        echo "$_first_pre"
        return 0
    fi
    return 1
}

resolve_tachyon_release_tag() {
    _repo="$1"
    _req="$2"
    if [ -n "$_req" ]; then
        echo "v${_req#[vV]}"
        return 0
    fi

    if [ "$CHANNEL" != "beta" ]; then
        _latest_json="$(http_get "https://api.github.com/repos/${_repo}/releases/latest" || true)"
        _latest_tag="$(printf '%s' "$_latest_json" | tr '\n' ' ' | sed -n 's/.*"tag_name"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' | head -n 1)"
        if [ -n "$_latest_tag" ] && is_v2_tag "$_latest_tag"; then
            echo "$_latest_tag"
            return 0
        fi
    fi

    _list_json="$(http_get "https://api.github.com/repos/${_repo}/releases?per_page=100" || true)"
    _tags=""
    if [ -n "$_list_json" ]; then
        _tags="$(printf '%s' "$_list_json" | parse_releases_json_tags || true)"
    fi
    if [ -z "$_tags" ]; then
        _atom="$(http_get "https://github.com/${_repo}/releases.atom" || true)"
        _tags="$(printf '%s' "$_atom" | sed -n 's|.*/releases/tag/\([^"/?<]*\)".*|\1|p' || true)"
    fi
    [ -n "$_tags" ] || return 1
    pick_best_v2_tag "$_tags"
}

_timeout_cmd() {
    if command_exists timeout; then
        if timeout 1 /bin/true >/dev/null 2>&1; then
            echo "timeout 15"
            return 0
        elif timeout -t 1 /bin/true >/dev/null 2>&1; then
            echo "timeout -t 15"
            return 0
        fi
    fi
    echo ""
}

_collect_ancestor_pids() {
    __anc=" $$ "
    if [ -n "${PPID:-}" ]; then
        __anc="$__anc$PPID "
    fi
    __p=$$
    while [ -n "$__p" ] && [ "$__p" -gt 1 ] 2>/dev/null; do
        __anc="$__anc$__p "
        __p=$(awk '{ sub(/.*\) /, ""); print $2 }' "/proc/$__p/stat" 2>/dev/null || true)
    done
}

_kill_tachyon_init_waiters() {
    _collect_ancestor_pids
    for __pdir in /proc/[0-9]*; do
        __pid="${__pdir##*/}"
        case "$__anc" in *" $__pid "*) continue;; esac
        if [ -r "$__pdir/cmdline" ]; then
            __a0="$(head -c 512 "$__pdir/cmdline" 2>/dev/null | tr '\0' '\n' | sed -n '1p')"
            __a1="$(head -c 512 "$__pdir/cmdline" 2>/dev/null | tr '\0' '\n' | sed -n '2p')"
            case "$__a0:$__a1" in
                *sh:-*c*) continue;;
            esac
            __cmd="$(head -c 512 "$__pdir/cmdline" 2>/dev/null | tr '\0' ' ' || true)"
            case "$__cmd" in
                *99-tachyon-wan*|*"flock 1000"*|*"/etc/init.d/tachyon"*)
                    kill -9 "$__pid" >/dev/null 2>&1 || true
                    continue
                    ;;
            esac
        fi
        if [ -e "$__pdir/fd/1000" ]; then
            case "$(readlink "$__pdir/fd/1000" 2>/dev/null || true)" in
                *procd_tachyon*) kill -9 "$__pid" >/dev/null 2>&1 || true ;;
            esac
        fi
    done
}

_kill_legacy_v1_processes() {
    _collect_ancestor_pids
    for __pdir in /proc/[0-9]*; do
        __pid="${__pdir##*/}"
        case "$__anc" in *" $__pid "*) continue;; esac
        [ -r "$__pdir/cmdline" ] || continue
        __a0="$(head -c 512 "$__pdir/cmdline" 2>/dev/null | tr '\0' '\n' | sed -n '1p')"
        __a1="$(head -c 512 "$__pdir/cmdline" 2>/dev/null | tr '\0' '\n' | sed -n '2p')"
        case "$__a0:$__a1" in
            *sh:-*c*) continue;;
        esac
        __cmd="$(head -c 512 "$__pdir/cmdline" 2>/dev/null | tr '\0' ' ' || true)"
        case "$__cmd" in
            *"/usr/lib/tachyon/"*|*"/usr/bin/tachyon-core"*)
                kill -9 "$__pid" >/dev/null 2>&1 || true
                ;;
        esac
    done
}

migrate_from_v1() {
    _bin_is_script=0
    if [ -x /usr/bin/tachyon ] && head -c 2 /usr/bin/tachyon 2>/dev/null | grep -q '^#!'; then
        _bin_is_script=1
    fi

    if [ "$_bin_is_script" -eq 0 ]; then
        if [ -s /etc/tachyon/tachyon.yaml ] || [ -s /etc/tachyon/tachyon.json ]; then
            return 0
        fi
        if [ -s /etc/config/tachyon ] && grep -q -E "(config_version[[:space:]]+['\"]?2\.|legacy_uci_imported_v1)" /etc/config/tachyon 2>/dev/null; then
            return 0
        fi
    fi

    _is_v1=0
    for _marker in \
        /usr/lib/tachyon \
        /usr/libexec/rpcd/tachyon \
        /usr/bin/tachyon-read \
        /etc/init.d/tachyon-torrserver-direct
    do
        if [ -e "$_marker" ]; then
            _is_v1=1
            break
        fi
    done
    if [ "$_is_v1" -eq 0 ] && [ "$_bin_is_script" -eq 1 ]; then
        _is_v1=1
    fi

    if [ "$_is_v1" -eq 0 ]; then
        return 0
    fi

    msg "Detected legacy Tachyon 1.x installation; preparing 1.x -> 2.0 migration..."
    mkdir -p /etc/tachyon/backup-pre-2.0
    if [ -s /etc/config/tachyon ]; then
        cp -af /etc/config/tachyon /etc/tachyon/backup-pre-2.0/tachyon.uci 2>/dev/null || true
        chmod 600 /etc/tachyon/backup-pre-2.0/tachyon.uci 2>/dev/null || true
        ok "Backed up /etc/config/tachyon -> /etc/tachyon/backup-pre-2.0/tachyon.uci (kept for auto-import)"
    fi

    _kill_tachyon_init_waiters
    _to="$(_timeout_cmd)"
    if [ -x /usr/bin/tachyon ]; then
        $_to /usr/bin/tachyon stop >/dev/null 2>&1 || true
    fi
    for _old_svc in \
        /etc/init.d/tachyon \
        /etc/init.d/tachyon-torrserver-direct \
        /etc/init.d/tachyon-core
    do
        if [ -x "$_old_svc" ]; then
            $_to "$_old_svc" stop >/dev/null 2>&1 || true
            "$_old_svc" disable >/dev/null 2>&1 || true
        fi
    done

    _kill_legacy_v1_processes

    if command_exists crontab; then
        _tachyon_cron_re='#[[:space:]]*tachyon-(list-update|subscription-update|component-update-check|parental-quota)([[:space:]]|$)|/usr/bin/tachyon[[:space:]]+(list_update(_if_due)?|subscription_update(_if_due)?|component_updates_if_due|component_auto_update_apply|parental_quota_tick)([[:space:]]|$)'
        _cron_cur="$(mktemp /tmp/tachyon-cron-cur.XXXXXX 2>/dev/null || echo "/tmp/tachyon-cron-cur.$$")"
        _crontmp="$(mktemp /tmp/tachyon-cron.XXXXXX 2>/dev/null || echo "/tmp/tachyon-cron.$$")"
        if [ -r /etc/crontabs/root ]; then
            cat /etc/crontabs/root > "$_cron_cur" 2>/dev/null || true
        else
            crontab -l > "$_cron_cur" 2>/dev/null || true
        fi
        if grep -q -E "$_tachyon_cron_re" "$_cron_cur" 2>/dev/null; then
            grep -v -E "$_tachyon_cron_re" "$_cron_cur" > "$_crontmp" || true
            crontab "$_crontmp" 2>/dev/null || true
            if [ -s "$_crontmp" ] && [ -x /etc/init.d/cron ]; then
                pgrep crond >/dev/null 2>&1 || /etc/init.d/cron start >/dev/null 2>&1 || true
            fi
        fi
        rm -f "$_cron_cur" "$_crontmp" 2>/dev/null || true
    fi

    if command_exists nft; then
        nft delete table inet tachyon >/dev/null 2>&1 || true
        nft delete table inet TachyonTable >/dev/null 2>&1 || true
        nft delete table inet TachyonKillSwitch >/dev/null 2>&1 || true
        nft delete table ip tachyon >/dev/null 2>&1 || true
        nft delete table ip6 tachyon >/dev/null 2>&1 || true
        for _h in $(nft -a list chain inet fw4 forward 2>/dev/null | sed -n 's/.*Tachyon: skip flow offload.*# handle \([0-9][0-9]*\).*/\1/p'); do
            nft delete rule inet fw4 forward handle "$_h" >/dev/null 2>&1 || true
        done
    fi
    rm -f /usr/share/nftables.d/chain-pre/input/10-tachyon.nft /usr/share/nftables.d/ruleset-post/90-tachyon-kill-switch.nft /usr/share/nftables.d/ruleset-post/10-tachyon-offload.nft /usr/share/nftables.d/chain-pre/forward/10-tachyon-offload.nft 2>/dev/null || true

    if command_exists ip; then
        for _p in 99 105 9499 9500 9501; do
            for _fam in -4 -6; do
                while ip "$_fam" rule del pref "$_p" >/dev/null 2>&1; do :; done
            done
        done
        for _fam in -4 -6; do
            ip "$_fam" rule del fwmark 0x20000000/0x20000000 lookup 100 >/dev/null 2>&1 || true
            ip "$_fam" rule del fwmark 0x20000000 lookup 100 >/dev/null 2>&1 || true
            ip "$_fam" rule del fwmark 0x04000000/0x04000000 lookup 100 >/dev/null 2>&1 || true
            ip "$_fam" rule del fwmark 0x04000000 lookup 100 >/dev/null 2>&1 || true
            ip "$_fam" rule del fwmark 0x10000000/0x10000000 lookup 100 >/dev/null 2>&1 || true
            ip "$_fam" rule del fwmark 0x10000000 lookup 100 >/dev/null 2>&1 || true
            while ip "$_fam" rule del table tachyon >/dev/null 2>&1; do :; done
            ip "$_fam" route flush table 100 >/dev/null 2>&1 || true
            ip "$_fam" route flush table tachyon >/dev/null 2>&1 || true
        done
    fi

    if command_exists uci && [ -f /etc/config/dhcp ]; then
        _dont_touch="$(uci -q get tachyon.settings.dont_touch_dhcp 2>/dev/null || echo '0')"
        if [ "$_dont_touch" != "1" ]; then
            _had_v1_dns=0
            if uci -q get dhcp.@dnsmasq[0].server 2>/dev/null | grep -q '127\.0\.0\.42'; then
                _had_v1_dns=1
            fi
            if [ -n "$(uci -q get dhcp.@dnsmasq[0].tachyon_server 2>/dev/null || true)" ] || \
               [ -n "$(uci -q get dhcp.@dnsmasq[0].tachyon_noresolv 2>/dev/null || true)" ] || \
               [ -n "$(uci -q get dhcp.@dnsmasq[0].tachyon_cachesize 2>/dev/null || true)" ] || \
               [ -n "$(uci -q get dhcp.tachyon 2>/dev/null || true)" ]; then
                _had_v1_dns=1
            fi
            uci -q del_list dhcp.@dnsmasq[0].server="127.0.0.42" 2>/dev/null || true
            _orig_servers="$(uci -q get dhcp.@dnsmasq[0].tachyon_server 2>/dev/null || true)"
            if [ -n "$_orig_servers" ]; then
                uci -q delete dhcp.@dnsmasq[0].server 2>/dev/null || true
                for _srv in $_orig_servers; do
                    [ "$_srv" != "127.0.0.42" ] && uci -q add_list dhcp.@dnsmasq[0].server="$_srv" 2>/dev/null || true
                done
                uci -q delete dhcp.@dnsmasq[0].tachyon_server 2>/dev/null || true
            fi
            for _opt in noresolv cachesize rebind_protection localuse addn_hosts notinterface localservice; do
                _val="$(uci -q get "dhcp.@dnsmasq[0].tachyon_${_opt}" 2>/dev/null || true)"
                if [ -n "$_val" ]; then
                    if [ "$_val" = "__tachyon_unset__" ] || [ "$_val" = "__absent__" ] || [ "$_val" = "unset" ]; then
                        uci -q delete "dhcp.@dnsmasq[0].${_opt}" 2>/dev/null || true
                    else
                        uci -q set "dhcp.@dnsmasq[0].${_opt}=${_val}" 2>/dev/null || true
                    fi
                    uci -q delete "dhcp.@dnsmasq[0].tachyon_${_opt}" 2>/dev/null || true
                fi
            done
            _sf_bak="$(uci -q get dhcp.@dnsmasq[0].tachyon_serversfile 2>/dev/null || true)"
            if [ -n "$_sf_bak" ]; then
                if [ "$_sf_bak" = "1" ] || [ "$_sf_bak" = "__tachyon_unset__" ] || [ "$_sf_bak" = "__absent__" ] || [ "$_sf_bak" = "unset" ]; then
                    _cur_sf="$(uci -q get dhcp.@dnsmasq[0].serversfile 2>/dev/null || true)"
                    case "$_cur_sf" in
                        ""|"1"|*tachyon*) uci -q delete dhcp.@dnsmasq[0].serversfile 2>/dev/null || true ;;
                    esac
                else
                    uci -q set "dhcp.@dnsmasq[0].serversfile=${_sf_bak}" 2>/dev/null || true
                fi
                uci -q delete dhcp.@dnsmasq[0].tachyon_serversfile 2>/dev/null || true
            fi
            if [ "$_had_v1_dns" -eq 1 ]; then
                if [ "$(uci -q get dhcp.@dnsmasq[0].noresolv 2>/dev/null)" = "1" ]; then
                    uci -q set dhcp.@dnsmasq[0].noresolv="0" 2>/dev/null || true
                fi
                if [ "$(uci -q get dhcp.@dnsmasq[0].cachesize 2>/dev/null)" = "0" ]; then
                    uci -q set dhcp.@dnsmasq[0].cachesize="150" 2>/dev/null || true
                fi
            fi
            uci -q delete dhcp.tachyon 2>/dev/null || true
            uci -q commit dhcp 2>/dev/null || true
            if [ "$_had_v1_dns" -eq 1 ] && [ -x /etc/init.d/dnsmasq ]; then
                /etc/init.d/dnsmasq reload >/dev/null 2>&1 || /etc/init.d/dnsmasq restart >/dev/null 2>&1 || true
            fi
        fi
    fi

    if [ "$PKG_IS_APK" -eq 1 ]; then
        for _old_pkg in luci-i18n-tachyon-ru luci-app-tachyon tachyon; do
            if [ -f /etc/apk/world ]; then
                sed -i -E "/^${_old_pkg}([><= ].*)?$/d" /etc/apk/world 2>/dev/null || true
            fi
            if apk info -e "$_old_pkg" >/dev/null 2>&1; then
                apk del --no-network --repositories-file /dev/null "$_old_pkg" >/dev/null 2>&1 || true
            fi
        done
    elif [ "$PKG_MANAGER" = "opkg" ]; then
        for _old_pkg in luci-i18n-tachyon-ru luci-app-tachyon tachyon; do
            if opkg status "$_old_pkg" 2>/dev/null | grep -q '^Status: .* installed'; then
                opkg remove --force-depends "$_old_pkg" >/dev/null 2>&1 || true
            fi
        done
    fi

    if [ ! -s /etc/config/tachyon ] && [ -s /etc/tachyon/backup-pre-2.0/tachyon.uci ]; then
        cp -af /etc/tachyon/backup-pre-2.0/tachyon.uci /etc/config/tachyon 2>/dev/null || true
        chmod 600 /etc/config/tachyon 2>/dev/null || true
        ok "Restored /etc/config/tachyon from /etc/tachyon/backup-pre-2.0/tachyon.uci"
    fi

    rm -rf \
        /usr/lib/tachyon \
        /var/run/tachyon/section-cache \
        /var/run/tachyon/ui-state \
        2>/dev/null || true
    rm -f \
        /usr/libexec/rpcd/tachyon \
        /usr/bin/tachyon-read \
        /etc/init.d/tachyon-torrserver-direct \
        /etc/rc.d/*tachyon-torrserver-direct* \
        /www/cgi-bin/tachyon-agent \
        /usr/lib/cgi-bin/tachyon-agent \
        /etc/uci-defaults/50_luci-tachyon \
        /usr/share/luci/menu.d/luci-app-tachyon.json \
        /usr/share/rpcd/acl.d/luci-app-tachyon.json \
        /usr/lib/lua/luci/i18n/tachyon.ru.lmo \
        2>/dev/null || true
    ok "Legacy ucode/rpcd files removed; /etc/config/tachyon preserved for automatic import"
}

has_sha256_entry() {
    _sums="$1"
    _asset_name="$2"
    [ -s "$_sums" ] || return 1
    awk -v name="$_asset_name" '
        {
            f = $2;
            gsub(/^\*/, "", f);
            sub(/^.*\//, "", f);
            if (f == name && length($1) == 64) { found = 1; exit }
        }
        END { exit(found ? 0 : 1) }
    ' "$_sums" 2>/dev/null
}

prepare_tachyon_core() {
    _arch="$1"
    _fmt="${2:-}"
    PREPARED_CORE_BIN=""
    PREPARED_CORE_VER=""
    PREPARED_CORE_PKG=""
    PREPARED_CORE_EDITION=""
    [ "$SKIP_CORE" -eq 1 ] && return 0

    msg "Resolving latest tachyon-core release from ${CORE_REPO}..."
    _core_tag="$(resolve_core_release_tag "$CORE_REPO" || true)"
    if [ -z "$_core_tag" ]; then
        if [ -x /usr/bin/tachyon-core ]; then
            warn "Could not resolve latest tachyon-core release; keeping existing /usr/bin/tachyon-core"
            return 0
        fi
        err "Failed to resolve tachyon-core release from ${CORE_REPO}"
        return 1
    fi

    _core_ver="${_core_tag#v}"
    _need_core_update=1
    if [ -x /usr/bin/tachyon-core ]; then
        _cur_core="$(/usr/bin/tachyon-core version 2>/dev/null | awk 'NR==1 {print $NF}' | tr -d 'vV')"
        _cur_core_ed=""
        if /usr/bin/tachyon-core version --json >/dev/null 2>&1; then
            _cur_core_ed="$(/usr/bin/tachyon-core version --json 2>/dev/null | sed -n 's/.*"edition"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' | head -n 1)"
        fi
        if [ -z "$_cur_core_ed" ] && [ -r /etc/tachyon/tachyon-core-edition ]; then
            _cur_core_ed="$(head -n 1 /etc/tachyon/tachyon-core-edition 2>/dev/null | tr -d '[:space:]')"
        fi
        [ -n "$_cur_core_ed" ] || _cur_core_ed="full"
        if [ "$_cur_core" = "$_core_ver" ] && [ "$_cur_core_ed" = "$EDITION" ]; then
            if [ "$PKG_IS_APK" -eq 1 ] && command_exists apk; then
                _apk_core_ver="$(apk list -I tachyon-core 2>/dev/null | head -n 1 | sed -n 's/^tachyon-core-\([^ ]*\).*/\1/p')"
                if [ -z "$_apk_core_ver" ] || [ "${_apk_core_ver%%-r*}" = "$_core_ver" ]; then
                    _need_core_update=0
                fi
            else
                _need_core_update=0
            fi
        fi
    fi
    if [ "$_need_core_update" -eq 0 ]; then
        ok "tachyon-core ${_core_ver} (${EDITION}) is already up to date"
        return 0
    fi

    _sums_url="https://github.com/${CORE_REPO}/releases/download/${_core_tag}/SHA256SUMS"
    _has_sums=0
    if download_file "$_sums_url" "$TMP_DIR/core.SHA256SUMS" "tachyon-core SHA256SUMS"; then
        _has_sums=1
    fi

    _try_editions="$EDITION"
    [ "$EDITION" = "light" ] && _try_editions="light full"

    _core_base=""
    _core_asset=""
    _core_is_pkg=0
    _core_ext=""
    _prepared_core_ed="$EDITION"
    for _try_ed in $_try_editions; do
        _try_suffix=""
        [ "$_try_ed" = "light" ] && _try_suffix="_light"
        if [ "$_try_ed" != "$EDITION" ]; then
            warn "Light edition archive for tachyon-core (${_core_tag}) is unavailable; falling back to full edition binary"
        fi
        _core_base="tachyon-core-${_arch}-${_core_tag}${_try_suffix}"
        if [ "$_fmt" = "apk" ] || [ "$_fmt" = "ipk" ]; then
            _pkg_asset="${_core_base}.${_fmt}"
            _pkg_url="https://github.com/${CORE_REPO}/releases/download/${_core_tag}/${_pkg_asset}"
            if download_file "$_pkg_url" "$TMP_DIR/$_pkg_asset" "tachyon-core ${_core_tag} (.${_fmt})"; then
                _core_asset="$_pkg_asset"
                _core_is_pkg=1
                _core_ext="$_fmt"
                _prepared_core_ed="$_try_ed"
                break
            fi
        fi

        _tgz_asset="${_core_base}.tar.gz"
        _tgz_url="https://github.com/${CORE_REPO}/releases/download/${_core_tag}/${_tgz_asset}"
        if download_file "$_tgz_url" "$TMP_DIR/$_tgz_asset" "tachyon-core ${_core_tag} (.tar.gz)"; then
            _core_asset="$_tgz_asset"
            _core_ext="tar.gz"
            _prepared_core_ed="$_try_ed"
            break
        fi
    done

    if [ -z "$_core_asset" ]; then
        err "Failed to download tachyon-core (${_core_base})"
        return 1
    fi

    _verified_archive=0
    if [ "$_has_sums" -eq 1 ]; then
        if [ "$_core_is_pkg" -eq 1 ] || has_sha256_entry "$TMP_DIR/core.SHA256SUMS" "$_core_asset"; then
            verify_sha256_file "$TMP_DIR/$_core_asset" "$TMP_DIR/core.SHA256SUMS" "$_core_asset" || return 1
            _verified_archive=1
        fi
    fi

    rm -rf "$TMP_DIR/core_extract" "$TMP_DIR/core_ipk_outer"
    mkdir -p "$TMP_DIR/core_extract"
    case "$_core_ext" in
        apk)
            gzip -dc "$TMP_DIR/$_core_asset" | tar -x -C "$TMP_DIR/core_extract" || return 1
            ;;
        ipk)
            mkdir -p "$TMP_DIR/core_ipk_outer"
            tar -xzf "$TMP_DIR/$_core_asset" -C "$TMP_DIR/core_ipk_outer" || return 1
            if [ -f "$TMP_DIR/core_ipk_outer/data.tar.gz" ]; then
                tar -xzf "$TMP_DIR/core_ipk_outer/data.tar.gz" -C "$TMP_DIR/core_extract" || return 1
            else
                err "data.tar.gz not found inside ${_core_asset}"
                return 1
            fi
            rm -rf "$TMP_DIR/core_ipk_outer"
            ;;
        *)
            tar -xzf "$TMP_DIR/$_core_asset" -C "$TMP_DIR/core_extract" || return 1
            ;;
    esac

    if [ -f "$TMP_DIR/core_extract/usr/bin/tachyon-core" ]; then
        _core_bin="$TMP_DIR/core_extract/usr/bin/tachyon-core"
    else
        _core_bin="$(find "$TMP_DIR/core_extract" -type f -name 'tachyon-core*' ! -path '*/etc/*' | head -n 1)"
    fi
    if [ -z "$_core_bin" ] || [ ! -f "$_core_bin" ]; then
        err "tachyon-core binary not found in ${_core_asset}"
        return 1
    fi

    if [ "$_has_sums" -eq 1 ] && [ "$_verified_archive" -eq 0 ]; then
        verify_sha256_file "$_core_bin" "$TMP_DIR/core.SHA256SUMS" "$_core_base" || return 1
    fi

    chmod 755 "$_core_bin"
    if ! "$_core_bin" version >/dev/null 2>&1; then
        err "Downloaded tachyon-core failed smoke test"
        return 1
    fi

    PREPARED_CORE_BIN="$_core_bin"
    PREPARED_CORE_VER="$_core_ver"
    PREPARED_CORE_EDITION="$_prepared_core_ed"
    if [ "$_core_is_pkg" -eq 1 ]; then
        PREPARED_CORE_PKG="$TMP_DIR/$_core_asset"
    fi
}

apply_tachyon_core() {
    [ -n "$PREPARED_CORE_BIN" ] || return 0
    mv -f "$PREPARED_CORE_BIN" /usr/bin/tachyon-core.new && mv -f /usr/bin/tachyon-core.new /usr/bin/tachyon-core
    chmod 755 /usr/bin/tachyon-core
    if [ -n "$PREPARED_CORE_PKG" ] && [ -f "$PREPARED_CORE_PKG" ]; then
        case "$PREPARED_CORE_PKG" in
            *.apk)
                if [ "$PKG_IS_APK" -eq 1 ] && command_exists apk; then
                    apk add --allow-untrusted --no-network --repositories-file /dev/null --force-overwrite --force-reinstall --scripts=no "$PREPARED_CORE_PKG" >>"$LOG_FILE" 2>&1 || true
                    rm -f /etc/tachyon-core/config.json.apk-new /etc/config/tachyon-core.apk-new 2>/dev/null || true
                fi
                ;;
            *.ipk)
                if [ "$PKG_MANAGER" = "opkg" ] && command_exists opkg; then
                    opkg install --force-reinstall --force-overwrite "$PREPARED_CORE_PKG" >>"$LOG_FILE" 2>&1 || true
                    rm -f /etc/tachyon-core/config.json-opkg /etc/config/tachyon-core-opkg 2>/dev/null || true
                    if [ -x /etc/init.d/tachyon-core ]; then
                        /etc/init.d/tachyon-core stop >/dev/null 2>&1 || true
                    fi
                fi
                ;;
        esac
    fi
    _core_ed_val="${PREPARED_CORE_EDITION:-$EDITION}"
    mkdir -p /etc/tachyon /etc/tachyon-core /var/run/tachyon
    printf '%s\n' "$PREPARED_CORE_VER" > /var/run/tachyon/tachyon-core-version
    printf '%s\n' "$_core_ed_val" > /var/run/tachyon/tachyon-core-edition
    printf '%s\n' "$_core_ed_val" > /etc/tachyon/tachyon-core-edition
    if [ -x /etc/init.d/tachyon-core ]; then
        /etc/init.d/tachyon-core disable >/dev/null 2>&1 || true
    fi
    rm -f /etc/rc.d/S*tachyon-core /etc/rc.d/K*tachyon-core 2>/dev/null || true
    ok "Installed tachyon-core ${PREPARED_CORE_VER} (${_core_ed_val}) -> /usr/bin/tachyon-core"
}

package_asset_name() {
    _arch="${1:-}"
    _ver="${2:-}"
    _fmt="${3:-}"
    _ed_suffix=""
    [ "$EDITION" = "light" ] && _ed_suffix="_light"
    if [ -z "$_arch" ] || [ -z "$_ver" ]; then
        err "Cannot build package asset name without target arch ('${_arch}') and version ('${_ver}')"
        return 1
    fi
    case "$_fmt" in
        apk) echo "tachyon-${_arch}-v${_ver}${_ed_suffix}.apk" ;;
        ipk) echo "tachyon-${_arch}-v${_ver}${_ed_suffix}.ipk" ;;
        *)
            err "Unsupported package format: ${_fmt} (expected apk or ipk)"
            return 1
            ;;
    esac
}

verify_bundle_checksum() {
    _asset="$1"
    _sums_url="$2"
    _tag="$3"
    if [ ! -f "$TMP_DIR/SHA256SUMS.fetched" ]; then
        if download_file "$_sums_url" "$TMP_DIR/SHA256SUMS" "SHA256SUMS"; then
            : > "$TMP_DIR/SHA256SUMS.fetched"
        else
            warn "SHA256SUMS not available for ${_tag}; continuing without checksum verification"
            return 0
        fi
    fi
    verify_sha256_file "$TMP_DIR/$_asset" "$TMP_DIR/SHA256SUMS" "$_asset"
}

download_tachyon_package() {
    _asset="$1"
    _url="$2"
    _sums_url="$3"
    _tag="$4"
    _fmt="$5"

    download_file "$_url" "$TMP_DIR/$_asset" "tachyon ${_tag} (.${_fmt})" || return 1
    verify_bundle_checksum "$_asset" "$_sums_url" "$_tag" || return 1
}

verify_apk_installed_package() {
    _pkg_name="$1"
    _expected_ver="${2#v}"
    _bin="${TACHYON_VERIFY_BIN:-/usr/bin/tachyon}"

    apk info -e "$_pkg_name" >/dev/null 2>&1 || return 1
    [ -x "$_bin" ] || return 1
    _ver_out="$("$_bin" --version 2>/dev/null || true)"
    [ -n "$_ver_out" ] || return 1
    if [ -n "$_expected_ver" ]; then
        printf '%s\n' "$_ver_out" | grep -Fq "$_expected_ver" || return 1
    fi
    return 0
}

install_local_apk_package() {
    _pkg="$1"
    _expected_ver="${2:-${VER:-}}"

    if apk add --allow-untrusted --no-network --repositories-file /dev/null --force-reinstall --force-overwrite "$_pkg" >>"$LOG_FILE" 2>&1; then
        return 0
    fi
    if verify_apk_installed_package "tachyon" "$_expected_ver"; then
        warn "apk exited with non-zero status, but tachyon ${_expected_ver} is installed and verified — continuing"
        return 0
    fi

    if apk add --allow-untrusted --force-reinstall --force-overwrite "$_pkg" >>"$LOG_FILE" 2>&1; then
        return 0
    fi
    if verify_apk_installed_package "tachyon" "$_expected_ver"; then
        warn "apk exited with non-zero status, but tachyon ${_expected_ver} is installed and verified — continuing"
        return 0
    fi

    if apk add --allow-untrusted --force-overwrite "$_pkg" >>"$LOG_FILE" 2>&1; then
        return 0
    fi
    if verify_apk_installed_package "tachyon" "$_expected_ver"; then
        warn "apk exited with non-zero status, but tachyon ${_expected_ver} is installed and verified — continuing"
        return 0
    fi

    if apk add --allow-untrusted "$_pkg" >>"$LOG_FILE" 2>&1; then
        return 0
    fi
    if verify_apk_installed_package "tachyon" "$_expected_ver"; then
        warn "apk exited with non-zero status, but tachyon ${_expected_ver} is installed and verified — continuing"
        return 0
    fi
    return 1
}

install_local_ipk_package() {
    _pkg="$1"

    if opkg install --force-reinstall --force-overwrite "$_pkg" >>"$LOG_FILE" 2>&1; then
        return 0
    fi
    return 1
}

detect_platform() {
    case "$PLATFORM_OVERRIDE" in
        openwrt) echo "openwrt"; return 0 ;;
        entware) echo "entware"; return 0 ;;
    esac
    if [ -r /etc/openwrt_release ]; then
        echo "openwrt"
        return 0
    fi
    if [ -r "${ENTWARE_ROOT}/etc/entware_release" ] || \
       [ -x "${ENTWARE_ROOT}/bin/opkg" ] || \
       [ -e /proc/ndm ] || \
       command_exists ndmc; then
        echo "entware"
        return 0
    fi
    echo "openwrt"
}

detect_entware_env() {
    if [ -e /proc/ndm ] || command_exists ndmc; then
        echo "keenetic"
    elif [ -d /jffs/scripts ]; then
        echo "merlin"
    elif [ -d /etc/storage ]; then
        echo "padavan"
    else
        echo "generic"
    fi
}

_entware_mount_info() {
    _emi_target="$1"
    [ -r /proc/mounts ] || return 1
    awk -v tgt="$_emi_target" '
        {
            mp = $2
            fs = $3
            opts = $4
            if (mp == "/" || mp == tgt || index(tgt, mp "/") == 1) {
                if (length(mp) >= best_len) {
                    best_len = length(mp)
                    best_mp = mp
                    best_fs = fs
                    best_opts = opts
                }
            }
        }
        END {
            if (best_mp != "") {
                printf "%s\t%s\t%s\n", best_fs, best_mp, best_opts
            }
        }
    ' /proc/mounts 2>/dev/null
}

_entware_mount_is_tmpfs() {
    _emit_info="$(_entware_mount_info "$1" || true)"
    _emit_fs="$(printf '%s' "$_emit_info" | awk -F'\t' '{print $1}')"
    [ "$_emit_fs" = "tmpfs" ] || [ "$_emit_fs" = "ramfs" ]
}

entware_preflight_storage() {
    if [ ! -d "$ENTWARE_ROOT" ]; then
        err "Entware root directory not found: ${ENTWARE_ROOT} (install Entware first or pass --root DIR)"
        return 1
    fi

    _minfo="$(_entware_mount_info "$ENTWARE_ROOT" || true)"
    ENTWARE_STORAGE_FS="$(printf '%s' "$_minfo" | awk -F'\t' '{print $1}')"
    ENTWARE_STORAGE_MOUNT="$(printf '%s' "$_minfo" | awk -F'\t' '{print $2}')"
    _mopts="$(printf '%s' "$_minfo" | awk -F'\t' '{print $3}')"

    case "$ENTWARE_STORAGE_FS" in
        vfat|fat|msdos|exfat|ntfs|ntfs3|fuseblk)
            err "${ENTWARE_ROOT} is mounted on non-POSIX filesystem '${ENTWARE_STORAGE_FS}' (${ENTWARE_STORAGE_MOUNT}). Entware requires a POSIX Linux filesystem (ext2, ext3, or ext4) for permissions, symlinks, and atomic updates."
            return 1
            ;;
    esac

    case ",${_mopts}," in
        *,noexec,*)
            err "${ENTWARE_ROOT} is mounted with 'noexec' (${ENTWARE_STORAGE_MOUNT}); binaries cannot be executed from this storage."
            return 1
            ;;
    esac

    _df_kb="$(df -kP "$ENTWARE_ROOT" 2>/dev/null | awk 'NR==2 {print $4}')"
    if [ -z "$_df_kb" ]; then
        _df_kb="$(df -k "$ENTWARE_ROOT" 2>/dev/null | awk 'NR>1 {val=$4} END {print val}')"
    fi
    case "$_df_kb" in
        ''|*[!0-9]*) _df_kb=0 ;;
    esac
    ENTWARE_FREE_MB=$((_df_kb / 1024))
    if [ "$_df_kb" -lt 25600 ] 2>/dev/null; then
        err "Insufficient free space on ${ENTWARE_ROOT}: ${ENTWARE_FREE_MB} MB available, at least 25 MB required."
        return 1
    fi

    if ! _entware_mount_is_tmpfs "/tmp" && ! _entware_mount_is_tmpfs "/var/run"; then
        warn "Neither /tmp nor /var/run is mounted as RAM tmpfs; runtime state will still stay in /tmp/tachyon-rs (never on ${ENTWARE_ROOT}/var)."
    fi

    ok "Entware storage OK: ${ENTWARE_ROOT} (${ENTWARE_STORAGE_FS:-unknown} on ${ENTWARE_STORAGE_MOUNT:-/}, ${ENTWARE_FREE_MB} MB free)"
    return 0
}

_entware_elf_endianness() {
    for _elf in "${ENTWARE_ROOT}/bin/opkg" "${ENTWARE_ROOT}/bin/sh" /bin/sh /bin/busybox; do
        [ -r "$_elf" ] || continue
        _byte=""
        if command_exists od; then
            _byte="$(od -An -tx1 -j5 -N1 "$_elf" 2>/dev/null | tr -d ' \t\r\n' | tr 'A-F' 'a-f')"
        elif command_exists hexdump; then
            _byte="$(hexdump -v -s 5 -n 1 -e '1/1 "%02x"' "$_elf" 2>/dev/null | tr -d ' \t\r\n' | tr 'A-F' 'a-f')"
        fi
        case "$_byte" in
            01) echo "le"; return 0 ;;
            02) echo "be"; return 0 ;;
        esac
    done
    echo ""
}

detect_entware_arch() {
    if [ -n "$ARCH_OVERRIDE" ]; then
        case "$ARCH_OVERRIDE" in
            aarch64|x86_64|i386_pentium4|armv7|armv6|riscv64|mipsel|mips)
                echo "$ARCH_OVERRIDE"
                return 0
                ;;
            *)
                err "Unsupported --arch '${ARCH_OVERRIDE}'. Supported: x86_64, i386_pentium4, aarch64, armv7, armv6, riscv64, mipsel, mips"
                return 1
                ;;
        esac
    fi

    _opkg_arch=""
    if [ -x "${ENTWARE_ROOT}/bin/opkg" ]; then
        _opkg_arch="$("${ENTWARE_ROOT}/bin/opkg" print-architecture 2>/dev/null | awk '$1 == "arch" && $2 != "all" && $2 != "noarch" {printf "%s ", $2}' || true)"
    elif command_exists opkg; then
        _opkg_arch="$(opkg print-architecture 2>/dev/null | awk '$1 == "arch" && $2 != "all" && $2 != "noarch" {printf "%s ", $2}' || true)"
    fi
    _uname="$(uname -m 2>/dev/null || echo unknown)"
    _raw="${_opkg_arch} ${_uname}"

    case "$_raw" in
        *aarch64*|*arm64*) echo "aarch64" ;;
        *x86_64*|*x64-*|*amd64*) echo "x86_64" ;;
        *riscv64*) echo "riscv64" ;;
        *mips64*)
            err "64-bit MIPS (${_raw}) is not supported; supported targets: x86_64, i386_pentium4, aarch64, armv7, armv6, riscv64, mipsel, mips"
            return 1
            ;;
        *mipsel*|*mips32el*) echo "mipsel" ;;
        *mips*)
            _end="$(_entware_elf_endianness)"
            if [ "$_end" = "le" ]; then
                echo "mipsel"
            else
                echo "mips"
            fi
            ;;
        *armv7*|*arm_cortex*)
            if _arm_cpuinfo_lacks_vfp; then
                echo "armv6"
            else
                echo "armv7"
            fi
            ;;
        *armv6*|*armv5*|*arm*) echo "armv6" ;;
        *i386*|*i686*|*i586*|*x86-32*) echo "i386_pentium4" ;;
        *)
            err "Unsupported Entware architecture: ${_raw}"
            return 1
            ;;
    esac
}

entware_try_load_kmod() {
    _mod="$1"
    [ "$DRY_RUN" -eq 0 ] || return 1
    if command_exists modprobe && modprobe "$_mod" >/dev/null 2>&1; then
        return 0
    fi
    if command_exists insmod; then
        _kver="$(uname -r 2>/dev/null || true)"
        for _base in "/lib/modules/${_kver}" "/lib/modules"; do
            [ -n "$_base" ] && [ -d "$_base" ] || continue
            _ko="$(find "$_base" -name "${_mod}.ko*" 2>/dev/null | head -n 1)"
            if [ -n "$_ko" ] && insmod "$_ko" >/dev/null 2>&1; then
                return 0
            fi
        done
    fi
    return 1
}

entware_probe_kernel_caps() {
    ENTWARE_HAS_TPROXY=0
    ENTWARE_HAS_TUN=0

    if [ ! -r /proc/net/ip_tables_targets ] || ! grep -qw TPROXY /proc/net/ip_tables_targets 2>/dev/null; then
        entware_try_load_kmod xt_socket >/dev/null 2>&1 || true
        entware_try_load_kmod xt_mark >/dev/null 2>&1 || true
        entware_try_load_kmod xt_TPROXY >/dev/null 2>&1 || true
    fi
    if [ -r /proc/net/ip_tables_targets ] && grep -qw TPROXY /proc/net/ip_tables_targets 2>/dev/null; then
        ENTWARE_HAS_TPROXY=1
    fi

    if [ ! -c /dev/net/tun ]; then
        entware_try_load_kmod tun >/dev/null 2>&1 || true
    fi
    if [ -c /dev/net/tun ] || [ -d /sys/module/tun ]; then
        ENTWARE_HAS_TUN=1
    fi

    msg "Kernel capabilities : xt_TPROXY=$([ "$ENTWARE_HAS_TPROXY" -eq 1 ] && echo yes || echo no), /dev/net/tun=$([ "$ENTWARE_HAS_TUN" -eq 1 ] && echo yes || echo no)"
    for _tool in iptables ipset ip; do
        if ! command_exists "$_tool"; then
            warn "Tool '${_tool}' is currently missing from PATH"
        fi
    done
}

entware_opkg_installed() {
    _eoi_opkg="${ENTWARE_ROOT}/bin/opkg"
    [ -x "$_eoi_opkg" ] || return 1
    "$_eoi_opkg" status "$1" 2>/dev/null | grep -q '^Status: .* installed'
}

entware_verify_required_tools() {
    _evrt_missing=""
    for _tool in iptables iptables-restore ipset ip; do
        if ! command_exists "$_tool"; then
            _evrt_missing="${_evrt_missing} ${_tool}"
        fi
    done
    if [ -n "$_evrt_missing" ]; then
        err "Required Entware networking tool(s) missing:${_evrt_missing}. Check opkg feeds/network and ${LOG_FILE}."
        return 1
    fi
    return 0
}

entware_opkg_update_retry() {
    _eour_opkg="$1"
    _eour_try=1
    while [ "$_eour_try" -le 3 ]; do
        if "$_eour_opkg" update >>"$LOG_FILE" 2>&1; then
            return 0
        fi
        warn "opkg update attempt ${_eour_try}/3 failed (see ${LOG_FILE})"
        [ "$_eour_try" -lt 3 ] && sleep 2
        _eour_try=$((_eour_try + 1))
    done
    return 1
}

entware_opkg_install_retry() {
    _eoir_opkg="$1"
    _eoir_pkg="$2"
    _eoir_try=1
    while [ "$_eoir_try" -le 3 ]; do
        if "$_eoir_opkg" install "$_eoir_pkg" >>"$LOG_FILE" 2>&1; then
            return 0
        fi
        warn "Entware package '${_eoir_pkg}' install attempt ${_eoir_try}/3 failed (see ${LOG_FILE})"
        if [ "$_eoir_try" -lt 3 ]; then
            [ "$_eoir_try" -eq 2 ] && "$_eoir_opkg" update >>"$LOG_FILE" 2>&1 || true
            sleep 2
        fi
        _eoir_try=$((_eoir_try + 1))
    done
    return 1
}

entware_install_deps() {
    _eid_opkg="${ENTWARE_ROOT}/bin/opkg"
    if [ ! -x "$_eid_opkg" ]; then
        if [ "$DRY_RUN" -eq 1 ]; then
            warn "Entware opkg not found at ${_eid_opkg}; skipping package installation in dry-run"
            return 0
        fi
        warn "Entware opkg not found at ${_eid_opkg}; checking required networking tools"
        entware_verify_required_tools || return 1
        return 0
    fi

    _eid_missing=""
    for _pkg in iptables ipset ip-full curl ca-bundle; do
        case "$_pkg" in
            iptables) command_exists iptables && command_exists iptables-restore && continue ;;
            ipset) command_exists ipset && continue ;;
            ip-full)
                if entware_opkg_installed ip-full; then
                    continue
                fi
                ;;
            curl) command_exists curl && entware_opkg_installed curl && continue ;;
            ca-bundle) entware_opkg_installed ca-bundle && continue ;;
        esac
        if ! entware_opkg_installed "$_pkg"; then
            _eid_missing="${_eid_missing} ${_pkg}"
        fi
    done

    if [ -z "$_eid_missing" ]; then
        if [ "$DRY_RUN" -eq 0 ]; then
            entware_verify_required_tools || return 1
        fi
        ok "Entware base packages already present"
        return 0
    fi

    if [ "$DRY_RUN" -eq 1 ]; then
        msg "[dry-run] would install via ${_eid_opkg}:${_eid_missing}"
        return 0
    fi

    msg "Installing missing Entware packages:${_eid_missing}"
    entware_opkg_update_retry "$_eid_opkg" || true
    _eid_failed_required=""
    for _pkg in $_eid_missing; do
        if ! entware_opkg_install_retry "$_eid_opkg" "$_pkg"; then
            case "$_pkg" in
                iptables|ipset|ip-full)
                    _eid_failed_required="${_eid_failed_required} ${_pkg}"
                    err "Required Entware package '${_pkg}' failed to install after 3 attempts (see ${LOG_FILE})"
                    ;;
                *)
                    warn "Entware package '${_pkg}' failed to install (see ${LOG_FILE})"
                    ;;
            esac
        fi
    done
    detect_fetcher || true
    if [ -n "$_eid_failed_required" ]; then
        err "Aborting installation: required Entware package(s) failed to install:${_eid_failed_required}"
        return 1
    fi
    entware_verify_required_tools || return 1
}

entware_prepare_tachyon_core() {
    _arch="$1"
    PREPARED_CORE_BIN=""
    PREPARED_CORE_VER=""
    PREPARED_CORE_PKG=""
    PREPARED_CORE_EDITION=""
    [ "$SKIP_CORE" -eq 1 ] && return 0

    msg "Resolving latest tachyon-core release from ${CORE_REPO}..."
    _core_tag="$(resolve_core_release_tag "$CORE_REPO" || true)"
    if [ -z "$_core_tag" ]; then
        if [ -x "${ENTWARE_ROOT}/bin/tachyon-core" ]; then
            warn "Could not resolve latest tachyon-core release; keeping existing ${ENTWARE_ROOT}/bin/tachyon-core"
            return 0
        fi
        err "Failed to resolve tachyon-core release from ${CORE_REPO}"
        return 1
    fi

    _core_ver="${_core_tag#v}"

    if [ "$FORCE_REINSTALL" -eq 0 ] && [ -x "${ENTWARE_ROOT}/bin/tachyon-core" ]; then
        _cur_core="$("${ENTWARE_ROOT}/bin/tachyon-core" version 2>/dev/null | awk 'NR==1 {print $NF}' | tr -d 'vV')"
        _cur_core_ed="$("${ENTWARE_ROOT}/bin/tachyon-core" version --json 2>/dev/null | sed -n 's/.*"edition"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' | head -n1)"
        if [ -z "$_cur_core_ed" ] && [ -f "${ENTWARE_ROOT}/etc/tachyon/tachyon-core-edition" ]; then
            _cur_core_ed="$(tr -d ' \r\n\t' < "${ENTWARE_ROOT}/etc/tachyon/tachyon-core-edition" 2>/dev/null)"
        fi
        case "$_cur_core_ed" in
            light|client) _cur_core_ed="light" ;;
            *) _cur_core_ed="full" ;;
        esac
        if [ "$_cur_core" = "$_core_ver" ] && [ "$_cur_core_ed" = "$EDITION" ]; then
            ok "tachyon-core ${_core_ver} (${EDITION}) is already up to date"
            return 0
        fi
    fi

    _sums_url="https://github.com/${CORE_REPO}/releases/download/${_core_tag}/SHA256SUMS"
    _has_sums=0
    if download_file "$_sums_url" "$TMP_DIR/core.SHA256SUMS" "tachyon-core SHA256SUMS"; then
        _has_sums=1
    fi

    _try_editions="$EDITION"
    [ "$EDITION" = "light" ] && _try_editions="light full"

    _core_asset=""
    _musl_asset=""
    _tag_asset=""
    _prepared_core_ed="$EDITION"
    for _try_ed in $_try_editions; do
        _try_suffix=""
        [ "$_try_ed" = "light" ] && _try_suffix="_light"
        if [ "$_try_ed" != "$EDITION" ]; then
            warn "Light edition archive for tachyon-core (${_core_tag}) is unavailable; falling back to full edition binary"
        fi

        _musl_asset="tachyon-core-${_arch}-musl${_try_suffix}.tar.gz"
        _tag_asset="tachyon-core-${_arch}-${_core_tag}${_try_suffix}.tar.gz"
        if [ "$_has_sums" -eq 1 ] && has_sha256_entry "$TMP_DIR/core.SHA256SUMS" "$_musl_asset"; then
            _core_candidates="${_musl_asset} ${_tag_asset}"
        elif [ "$_has_sums" -eq 1 ] && has_sha256_entry "$TMP_DIR/core.SHA256SUMS" "$_tag_asset"; then
            _core_candidates="${_tag_asset} ${_musl_asset}"
        else
            _core_candidates="${_musl_asset} ${_tag_asset}"
        fi

        for _cand in $_core_candidates; do
            _cand_url="https://github.com/${CORE_REPO}/releases/download/${_core_tag}/${_cand}"
            if download_file "$_cand_url" "$TMP_DIR/$_cand" "tachyon-core ${_core_tag} (${_cand})"; then
                _core_asset="$_cand"
                _prepared_core_ed="$_try_ed"
                break
            fi
        done
        [ -n "$_core_asset" ] && break
    done

    if [ -z "$_core_asset" ]; then
        err "Failed to download tachyon-core archive (${_musl_asset} / ${_tag_asset})"
        return 1
    fi

    _verified_archive=0
    if [ "$_has_sums" -eq 1 ] && has_sha256_entry "$TMP_DIR/core.SHA256SUMS" "$_core_asset"; then
        verify_sha256_file "$TMP_DIR/$_core_asset" "$TMP_DIR/core.SHA256SUMS" "$_core_asset" || return 1
        _verified_archive=1
    fi

    rm -rf "$TMP_DIR/core_extract"
    mkdir -p "$TMP_DIR/core_extract"
    tar -xzf "$TMP_DIR/$_core_asset" -C "$TMP_DIR/core_extract" || return 1

    if [ -f "$TMP_DIR/core_extract/usr/bin/tachyon-core" ]; then
        _core_bin="$TMP_DIR/core_extract/usr/bin/tachyon-core"
    elif [ -f "$TMP_DIR/core_extract/bin/tachyon-core" ]; then
        _core_bin="$TMP_DIR/core_extract/bin/tachyon-core"
    else
        _core_bin="$(find "$TMP_DIR/core_extract" -type f -name 'tachyon-core*' ! -path '*/etc/*' | head -n 1)"
    fi
    if [ -z "$_core_bin" ] || [ ! -f "$_core_bin" ]; then
        err "tachyon-core binary not found in ${_core_asset}"
        return 1
    fi

    if [ "$_has_sums" -eq 1 ] && [ "$_verified_archive" -eq 0 ]; then
        _core_base="${_core_asset%.tar.gz}"
        if has_sha256_entry "$TMP_DIR/core.SHA256SUMS" "$_core_base"; then
            verify_sha256_file "$_core_bin" "$TMP_DIR/core.SHA256SUMS" "$_core_base" || return 1
        fi
    fi

    chmod 755 "$_core_bin"
    if ! "$_core_bin" version >/dev/null 2>&1; then
        err "Downloaded tachyon-core failed smoke test"
        return 1
    fi

    PREPARED_CORE_BIN="$_core_bin"
    PREPARED_CORE_VER="$_core_ver"
    PREPARED_CORE_EDITION="$_prepared_core_ed"
}

entware_install_hooks() {
    _hooks_src="${ENTWARE_ROOT}/share/tachyon/hooks"
    case "$ENTWARE_ENV" in
        keenetic)
            for _sub in netfilter.d ifstatechanged.d fs.d; do
                _src="${_hooks_src}/ndm/${_sub}/100-tachyon.sh"
                _dst_dir="${ENTWARE_ROOT}/etc/ndm/${_sub}"
                _dst="${_dst_dir}/100-tachyon.sh"
                [ -f "$_src" ] || continue
                mkdir -p "$_dst_dir"
                if [ "$ENTWARE_ROOT" = "/opt" ]; then
                    cp -f "$_src" "$_dst"
                else
                    sed "s|/opt|${ENTWARE_ROOT}|g" "$_src" >"$_dst"
                fi
                chmod 755 "$_dst"
            done
            ok "Installed Keenetic NDM hooks in ${ENTWARE_ROOT}/etc/ndm/{netfilter.d,ifstatechanged.d,fs.d}/"
            ;;
        merlin)
            _snippet="${_hooks_src}/merlin/firewall-start.snippet"
            _fw_file="/jffs/scripts/firewall-start"
            if [ -f "$_snippet" ]; then
                mkdir -p /jffs/scripts
                if [ ! -f "$_fw_file" ]; then
                    printf '#!/bin/sh\n' >"$_fw_file"
                fi
                _clean_tmp="${TMP_DIR}/firewall-start.clean"
                awk '
                    /^# >>> tachyon-entware >>>/ { skip = 1; next }
                    /^# <<< tachyon-entware <<</ { skip = 0; next }
                    !skip { print }
                ' "$_fw_file" >"$_clean_tmp"
                if [ "$ENTWARE_ROOT" = "/opt" ]; then
                    cat "$_snippet" >>"$_clean_tmp"
                else
                    sed "s|/opt|${ENTWARE_ROOT}|g" "$_snippet" >>"$_clean_tmp"
                fi
                mv -f "$_clean_tmp" "$_fw_file"
                chmod 755 "$_fw_file"
                ok "Updated Asuswrt-Merlin hook in ${_fw_file}"
            fi
            ;;
        *)
            msg "Environment '${ENTWARE_ENV}': hooks stored in ${_hooks_src}"
            ;;
    esac
}

_entware_rand_hex() {
    _erh_bytes="$1"
    if [ -r /dev/urandom ] && command_exists od; then
        od -An -tx1 -N "$_erh_bytes" /dev/urandom 2>/dev/null | tr -d ' \t\r\n'
        return 0
    fi
    date +%s | awk '{printf "%016x%016x", $1, $1 * 2654435761}'
}

entware_ensure_initial_config() {
    _cfg_dir="${ENTWARE_ROOT}/etc/tachyon"
    _cfg_yaml="${_cfg_dir}/tachyon.yaml"
    _cfg_json="${_cfg_dir}/tachyon.json"
    mkdir -p "$_cfg_dir" "${ENTWARE_ROOT}/etc/tachyon-core" "${_cfg_dir}/rulesets"

    if [ -s "$_cfg_yaml" ]; then
        ok "Existing YAML configuration preserved: ${_cfg_yaml}"
        return 0
    fi

    if [ -s "$_cfg_json" ]; then
        if [ -x "${ENTWARE_ROOT}/bin/tachyon" ]; then
            TACHYON_ROOT="$ENTWARE_ROOT" TACHYON_DATA_DIR="$_cfg_dir" "${ENTWARE_ROOT}/bin/tachyon" config_plan >/dev/null 2>&1 || true
        fi
        if [ -s "$_cfg_yaml" ]; then
            chmod 600 "$_cfg_yaml" 2>/dev/null || true
            ok "Migrated Entware configuration to ${_cfg_yaml} (backup in backup-pre-yaml/tachyon.json)"
            return 0
        fi
        ok "Existing JSON configuration preserved: ${_cfg_json}"
        return 0
    fi

    _init_proxy_mode="tun"
    if [ "$ENTWARE_HAS_TPROXY" -eq 1 ]; then
        _init_proxy_mode="tproxy"
    fi

    # Prefer letting the tachyon binary generate its unified factory-default tachyon.yaml first.
    if [ -x "${ENTWARE_ROOT}/bin/tachyon" ]; then
        TACHYON_ROOT="$ENTWARE_ROOT" TACHYON_DATA_DIR="$_cfg_dir" "${ENTWARE_ROOT}/bin/tachyon" config_plan >/dev/null 2>&1 || true
    fi

    if [ -s "$_cfg_yaml" ]; then
        if [ "$_init_proxy_mode" != "tproxy" ]; then
            sed -i "s/^[[:space:]]*proxy_mode:[[:space:]]*.*/    proxy_mode: ${_init_proxy_mode}/" "$_cfg_yaml" 2>/dev/null || true
        fi
        sed -i 's/^[[:space:]]*panel_auth_mode:[[:space:]]*.*/    panel_auth_mode: custom/' "$_cfg_yaml" 2>/dev/null || true
        sed -i 's/^[[:space:]]*entware_dns_mode:[[:space:]]*.*/    entware_dns_mode: redirect/' "$_cfg_yaml" 2>/dev/null || true
        sed -i 's/^[[:space:]]*entware_dns_port:[[:space:]]*.*/    entware_dns_port: 1053/' "$_cfg_yaml" 2>/dev/null || true
        chmod 600 "$_cfg_yaml" 2>/dev/null || true
        ENTWARE_CONFIG_CREATED=1
        ok "Initialized ${_cfg_yaml} (proxy_mode=${_init_proxy_mode}, entware_dns_mode=redirect, entware_dns_port=1053)"
        return 0
    fi

    _lan_if="br0"
    if [ -d /sys/class/net/br-lan ]; then
        _lan_if="br-lan"
    fi
    _sec="$(_entware_rand_hex 32)"
    _clash_sec="$(_entware_rand_hex 12)"

    # `tachyon` seeds random salt and hash for default password `admin` on first start when hash/salt are empty.
    cat >"$_cfg_json" <<EOF
{
  "settings": {
    "config_version": "2.0.0",
    "listen_addr": "0.0.0.0",
    "listen_port": 1680,
    "web_base_path": "/",
    "admin_user": "admin",
    "admin_pass_hash": "",
    "admin_pass_salt": "",
    "session_secret": "${_sec}",
    "panel_auth_enabled": true,
    "panel_auth_mode": "custom",
    "core_bin_path": "${ENTWARE_ROOT}/bin/tachyon-core",
    "core_config_path": "${ENTWARE_ROOT}/etc/tachyon-core/config.json",
    "cache_path": "/tmp/tachyon-core/cache.db",
    "rulesets_dir": "${ENTWARE_ROOT}/etc/tachyon/rulesets",
    "clash_api_addr": "127.0.0.1:9090",
    "clash_api_secret": "${_clash_sec}",
    "proxy_mode": "${_init_proxy_mode}",
    "source_network_interfaces": ["${_lan_if}"],
    "dns_type": "udp",
    "dns_servers": ["77.88.8.8", "77.88.8.1", "9.9.9.9"],
    "bootstrap_dns_servers": ["77.88.8.8", "1.1.1.1"],
    "entware_dns_mode": "redirect",
    "entware_dns_port": 1053
  }
}
EOF
    chmod 600 "$_cfg_json" 2>/dev/null || true
    ENTWARE_CONFIG_CREATED=1
    ok "Created initial Entware config (auto-migrates to tachyon.yaml on first start): ${_cfg_json} (proxy_mode=${_init_proxy_mode}, entware_dns_mode=redirect, entware_dns_port=1053)"
}

entware_detect_lan_ip() {
    _ip=""
    if command_exists ip; then
        for _iface in br0 br-lan lan0; do
            _ip="$(ip -4 -o addr show dev "$_iface" 2>/dev/null | awk '{print $4}' | cut -d/ -f1 | head -n 1)"
            [ -n "$_ip" ] && break
        done
    fi
    if [ -z "$_ip" ] && command_exists ndmc; then
        _ip="$(ndmc -c "show interface Bridge0" 2>/dev/null | awk '/address:/ {print $2; exit}')"
    fi
    [ -n "$_ip" ] || _ip="192.168.1.1"
    printf '%s' "$_ip"
}

run_entware_install() {
    PATH="${ENTWARE_ROOT}/sbin:${ENTWARE_ROOT}/bin:/opt/sbin:/opt/bin:${PATH:-/usr/sbin:/usr/bin:/sbin:/bin}"
    export PATH

    ENTWARE_ENV="$(detect_entware_env)"
    entware_preflight_storage || exit 1
    detect_fetcher || exit 1

    ARCH="$(detect_entware_arch)" || exit 1
    if [ -z "$ARCH" ]; then
        err "Failed to detect Entware target architecture"
        exit 1
    fi

    entware_probe_kernel_caps

    REPO="${REPO_OWNER}/${REPO_NAME}"
    TAG="$(resolve_tachyon_release_tag "$REPO" "$TAG_REQUESTED" || true)"
    if [ -z "$TAG" ]; then
        err "Failed to resolve Tachyon 2.x release tag for ${REPO}"
        exit 1
    fi
    VER="${TAG#[vV]}"
    _ed_suffix=""
    [ "$EDITION" = "light" ] && _ed_suffix="_light"
    BUNDLE="tachyon-entware-${ARCH}-v${VER}${_ed_suffix}.tar.gz"
    BUNDLE_URL="https://github.com/${REPO}/releases/download/${TAG}/${BUNDLE}"
    SUMS_URL="https://github.com/${REPO}/releases/download/${TAG}/SHA256SUMS"
    _planned_mode="tun"
    [ "$ENTWARE_HAS_TPROXY" -eq 1 ] && _planned_mode="tproxy"

    msg "Target platform     : entware (${ENTWARE_ENV})"
    msg "Entware root        : ${ENTWARE_ROOT}"
    msg "Storage             : ${ENTWARE_STORAGE_FS:-unknown} (${ENTWARE_STORAGE_MOUNT:-/}, ${ENTWARE_FREE_MB} MB free)"
    msg "Target architecture : ${ARCH}"
    msg "Edition             : ${EDITION}"
    msg "Initial proxy mode  : ${_planned_mode}"
    msg "Release channel     : ${CHANNEL}"
    msg "Repository          : ${REPO}"
    msg "Release version     : ${TAG}"
    msg "Package asset       : ${BUNDLE}"

    if [ "$DRY_RUN" -eq 1 ]; then
        entware_install_deps || exit 1
        msg "[dry-run] would download ${BUNDLE_URL} and verify SHA256SUMS"
        if [ "$SKIP_CORE" -eq 0 ]; then
            msg "[dry-run] would download tachyon-core (${ARCH}) from ${CORE_REPO} into ${ENTWARE_ROOT}/bin/tachyon-core"
        fi
        msg "[dry-run] would unpack bundle into ${ENTWARE_ROOT} and configure ${ENTWARE_ENV} hooks"
        msg "[dry-run] would initialize ${ENTWARE_ROOT}/etc/tachyon/tachyon.json if absent and run ${ENTWARE_ROOT}/etc/init.d/S99tachyon restart"
        ok "Dry-run complete; no changes made."
        exit 0
    fi

    if [ "$ASSUME_YES" -eq 0 ] && [ -t 0 ]; then
        printf 'Proceed with Tachyon %s Entware installation into %s (%s)? [Y/n]: ' "$TAG" "$ENTWARE_ROOT" "$ARCH"
        read -r _ans
        case "$_ans" in
            ""|y|Y|yes|Yes|YES) ;;
            *) msg "Installation cancelled."; exit 0 ;;
        esac
    fi

    entware_install_deps || exit 1

    download_tachyon_package "$BUNDLE" "$BUNDLE_URL" "$SUMS_URL" "$TAG" "tar.gz" || { err "Failed to download ${BUNDLE} (see ${LOG_FILE})"; exit 1; }
    entware_prepare_tachyon_core "$ARCH" || exit 1

    if [ -x "${ENTWARE_ROOT}/etc/init.d/S99tachyon" ]; then
        TACHYON_ROOT="$ENTWARE_ROOT" "${ENTWARE_ROOT}/etc/init.d/S99tachyon" stop >/dev/null 2>&1 || true
    fi

    tar -xzf "$TMP_DIR/$BUNDLE" -C "$ENTWARE_ROOT" || { err "Failed to extract ${BUNDLE} into ${ENTWARE_ROOT}"; exit 1; }
    chmod 755 "${ENTWARE_ROOT}/bin/tachyon" "${ENTWARE_ROOT}/etc/init.d/S99tachyon" 2>/dev/null || true

    if [ -n "$PREPARED_CORE_BIN" ] && [ -f "$PREPARED_CORE_BIN" ]; then
        _core_ed_val="${PREPARED_CORE_EDITION:-$EDITION}"
        mkdir -p "${ENTWARE_ROOT}/bin" "${ENTWARE_ROOT}/etc/tachyon-core" "${ENTWARE_ROOT}/etc/tachyon"
        mv -f "$PREPARED_CORE_BIN" "${ENTWARE_ROOT}/bin/tachyon-core.new" && \
            mv -f "${ENTWARE_ROOT}/bin/tachyon-core.new" "${ENTWARE_ROOT}/bin/tachyon-core"
        chmod 755 "${ENTWARE_ROOT}/bin/tachyon-core"
        printf '%s\n' "$_core_ed_val" > "${ENTWARE_ROOT}/etc/tachyon/tachyon-core-edition"
        ok "Installed tachyon-core ${PREPARED_CORE_VER} (${_core_ed_val}) -> ${ENTWARE_ROOT}/bin/tachyon-core"
    fi

    if [ ! -x "${ENTWARE_ROOT}/bin/tachyon" ] || ! "${ENTWARE_ROOT}/bin/tachyon" --version >/dev/null 2>&1; then
        err "Installed ${ENTWARE_ROOT}/bin/tachyon failed --version verification"
        exit 1
    fi

    entware_install_hooks
    entware_ensure_initial_config

    TACHYON_ROOT="$ENTWARE_ROOT" TACHYON_DATA_DIR="${ENTWARE_ROOT}/etc/tachyon" \
        "${ENTWARE_ROOT}/etc/init.d/S99tachyon" restart || { err "Failed to start ${ENTWARE_ROOT}/etc/init.d/S99tachyon"; exit 1; }

    sleep 1
    ok "Installed $("${ENTWARE_ROOT}/bin/tachyon" --version 2>/dev/null || echo "tachyon $VER")"
    _lan_ip="$(entware_detect_lan_ip)"
    ok "Tachyon panel: http://${_lan_ip}:1680/"
    if [ "${ENTWARE_CONFIG_CREATED:-0}" -eq 1 ]; then
        ok "Default panel login: admin / admin (change it in Settings -> Panel Login & Password)"
    fi
    return 0
}

main() {
    parse_args "$@" || exit $?
    _export_proxy_env

    if [ "$(id -u 2>/dev/null || echo 1)" -ne 0 ]; then
        err "Run this installer as root."
        exit 1
    fi

    TMP_DIR="$(mktemp -d /tmp/tachyon-install.XXXXXX 2>/dev/null || echo "/tmp/tachyon-install.$$")"
    mkdir -p "$TMP_DIR" || { err "Cannot create temporary directory"; exit 1; }

    TARGET_PLATFORM="$(detect_platform)"
    if [ "$TARGET_PLATFORM" = "entware" ]; then
        run_entware_install
        return $?
    fi

    detect_fetcher || exit 1
    ARCH="$(detect_arch)" || exit 1
    if [ -z "$ARCH" ]; then
        err "Failed to detect target architecture"
        exit 1
    fi
    detect_pkg_manager
    ensure_bootstrap_fetcher
    FMT="$(resolve_pkg_format)" || exit 1

    REPO="${REPO_OWNER}/${REPO_NAME}"
    TAG="$(resolve_tachyon_release_tag "$REPO" "$TAG_REQUESTED" || true)"
    if [ -z "$TAG" ]; then
        err "Failed to resolve Tachyon 2.x release tag for ${REPO}"
        exit 1
    fi
    VER="${TAG#[vV]}"
    BUNDLE="$(package_asset_name "$ARCH" "$VER" "$FMT")" || exit 1
    BUNDLE_URL="https://github.com/${REPO}/releases/download/${TAG}/${BUNDLE}"
    SUMS_URL="https://github.com/${REPO}/releases/download/${TAG}/SHA256SUMS"

    msg "Target architecture : ${ARCH}"
    msg "Package format      : ${FMT}"
    msg "Edition             : ${EDITION}"
    msg "Release channel     : ${CHANNEL}"
    msg "Repository          : ${REPO}"
    msg "Release version     : ${TAG}"
    msg "Package asset       : ${BUNDLE}"

    if [ "$DRY_RUN" -eq 1 ]; then
        ok "Dry-run complete; no changes made."
        exit 0
    fi

    if [ "$ASSUME_YES" -eq 0 ] && [ -t 0 ]; then
        if [ "$EDITION_EXPLICIT" -eq 0 ] && [ "$EDITION" = "full" ]; then
            _check_dir="/overlay"
            [ -d "$_check_dir" ] || _check_dir="/"
            _free_kb="$(df -k "$_check_dir" 2>/dev/null | awk 'NR==2 {print $4}')"
            case "$_free_kb" in
                ""|*[!0-9]*) ;;
                *)
                    if [ "$_free_kb" -lt 10240 ]; then
                        warn "Low flash space on ${_check_dir} (${_free_kb} KiB free). Consider installing the Light edition with --light if you do not need server inbound hosting or extra modules."
                    fi
                    ;;
            esac
        fi
        printf 'Proceed with Tachyon %s (%s) installation on %s? [Y/n]: ' "$TAG" "$FMT" "$ARCH"
        read -r _ans
        case "$_ans" in
            ""|y|Y|yes|Yes|YES) ;;
            *) msg "Installation cancelled."; exit 0 ;;
        esac
    fi

    install_system_deps
    # Download and verify all release artifacts before stopping or modifying any running 1.x/2.x services.
    download_tachyon_package "$BUNDLE" "$BUNDLE_URL" "$SUMS_URL" "$TAG" "$FMT" || { err "Failed to download ${BUNDLE} (see ${LOG_FILE})"; exit 1; }
    prepare_tachyon_core "$ARCH" "$FMT" || exit 1

    migrate_from_v1
    apply_tachyon_core

    if [ -x /etc/init.d/tachyon ]; then
        /etc/init.d/tachyon stop >/dev/null 2>&1 || true
    fi

    case "$FMT" in
        apk)
            if install_local_apk_package "$TMP_DIR/$BUNDLE" "$VER"; then
                ok "Installed package ${BUNDLE} via apk"
            else
                err "Failed to install ${BUNDLE} via apk (see ${LOG_FILE})"
                exit 1
            fi
            ;;
        ipk)
            if install_local_ipk_package "$TMP_DIR/$BUNDLE"; then
                ok "Installed package ${BUNDLE} via opkg"
            else
                err "Failed to install ${BUNDLE} via opkg (see ${LOG_FILE})"
                exit 1
            fi
            ;;
        *)
            err "Unsupported package format: ${FMT}"
            exit 1
            ;;
    esac

    if [ ! -x /usr/bin/tachyon ] || ! /usr/bin/tachyon --version >/dev/null 2>&1; then
        err "Installed /usr/bin/tachyon failed --version verification"
        exit 1
    fi

    rm -f /tmp/luci-indexcache* 2>/dev/null || true
    rm -rf /tmp/luci-modulecache /tmp/tachyon-rs/component-update-checks 2>/dev/null || true
    if [ -x /etc/init.d/rpcd ]; then
        /etc/init.d/rpcd reload >/dev/null 2>&1 || /etc/init.d/rpcd restart >/dev/null 2>&1 || true
    fi

    mkdir -p /etc/tachyon /etc/tachyon-core /tmp/dnsmasq.d
    ensure_tcp_bbr_best_effort
    /etc/init.d/tachyon enable >/dev/null 2>&1 || true
    _tachyon_up=0
    for _p in /proc/[0-9]*; do
        [ -r "$_p/comm" ] || continue
        [ "$(cat "$_p/comm" 2>/dev/null)" = "tachyon" ] || continue
        _cmd=" $(head -c 512 "$_p/cmdline" 2>/dev/null | tr '\0' ' ') "
        case "$_cmd" in
            *" daemon "*|*" serve "*|*" --daemon "*) _tachyon_up=1; break ;;
        esac
    done
    if [ "$_tachyon_up" -eq 0 ]; then
        /etc/init.d/tachyon start || { err "Failed to start /etc/init.d/tachyon"; exit 1; }
    fi

    sleep 1
    ok "Installed $(/usr/bin/tachyon --version 2>/dev/null || echo "tachyon $VER")"
    _lan_ip="$(uci -q get network.lan.ipaddr 2>/dev/null | cut -d/ -f1)"
    [ -n "$_lan_ip" ] || _lan_ip="192.168.1.1"
    ok "Tachyon panel: http://${_lan_ip}:1680/"
}

if [ "${TACHYON_INSTALLER_TEST:-0}" != "1" ]; then
    main "$@"
fi
