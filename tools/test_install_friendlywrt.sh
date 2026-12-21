#!/bin/sh
set -eu

WORKDIR="$(mktemp -d)"
trap 'rm -rf "$WORKDIR"' EXIT

export TACHYON_INSTALLER_TEST=1
mkdir -p "$WORKDIR/bin" "$WORKDIR/modules/6.1.141/kernel/net/ipv4" "$WORKDIR/modules.d" "$WORKDIR/sysmodule"
export PATH="$WORKDIR/bin:$PATH"
export TACHYON_UNAME_R="6.1.141"
export TACHYON_MODULES_ROOT="$WORKDIR/modules"
export TACHYON_MODULES_D_DIR="$WORKDIR/modules.d"
export TACHYON_SYS_MODULES_ROOT="$WORKDIR/sysmodule"

# Stub external commands for isolated testing
cat > "$WORKDIR/bin/curl" <<'EOF'
#!/bin/sh
exit 0
EOF
chmod +x "$WORKDIR/bin/curl"

touch "$WORKDIR/modules/6.1.141/kernel/net/ipv4/inet_diag.ko"
touch "$WORKDIR/modules/6.1.141/kernel/net/ipv4/tcp_diag.ko"
touch "$WORKDIR/modules/6.1.141/kernel/net/ipv4/udp_diag.ko"

# Test 1: kmod-inet-diag provided by firmware kernel modules skips apk add and writes autoload drop-in
cat > "$WORKDIR/bin/apk" <<EOF
#!/bin/sh
if [ "\${1:-}" = "info" ] && [ "\${2:-}" = "-e" ]; then
    case "\${3:-}" in
        kmod-inet-diag) exit 1 ;;
        ca-bundle|curl|nftables|ip-full|kmod-nft-tproxy|kmod-tun) exit 0 ;;
    esac
fi
if [ "\${1:-}" = "add" ]; then
    printf '%s\n' "\$*" >> "$WORKDIR/apk_add_calls.log"
    exit 0
fi
exit 0
EOF
chmod +x "$WORKDIR/bin/apk"

# shellcheck source=install.sh
. ./install.sh

PKG_MANAGER="apk"
PKG_IS_APK=1
DRY_RUN=0
LOG_FILE="$WORKDIR/install.log"
: > "$LOG_FILE"

install_system_deps

if [ -f "$WORKDIR/apk_add_calls.log" ] && grep -Fq "kmod-inet-diag" "$WORKDIR/apk_add_calls.log"; then
    echo "FAIL: install_system_deps invoked apk add for kmod-inet-diag despite firmware .ko modules" >&2
    exit 1
fi
if [ ! -f "$WORKDIR/modules.d/55-tachyon-inet-diag" ]; then
    echo "FAIL: 55-tachyon-inet-diag autoload file was not created" >&2
    exit 1
fi
echo "PASS: test 1 (FriendlyWrt firmware kmod-inet-diag detection + autoload)"

# Test 2: apk exits 1 even though package + target binary are installed -> succeeds on first check without reinstall loop
cat > "$WORKDIR/bin/mock-tachyon" <<'EOF'
#!/bin/sh
if [ "${1:-}" = "--version" ]; then
    echo "tachyon 2.0.3-beta.18"
    exit 0
fi
exit 0
EOF
chmod +x "$WORKDIR/bin/mock-tachyon"
export TACHYON_VERIFY_BIN="$WORKDIR/bin/mock-tachyon"

cat > "$WORKDIR/bin/apk" <<EOF
#!/bin/sh
if [ "\${1:-}" = "info" ] && [ "\${2:-}" = "-e" ] && [ "\${3:-}" = "tachyon" ]; then
    [ -f "$WORKDIR/apk_installed_tachyon" ] && exit 0
    exit 1
fi
if [ "\${1:-}" = "add" ]; then
    printf '%s\n' "\$*" >> "$WORKDIR/apk_local_calls.log"
    touch "$WORKDIR/apk_installed_tachyon"
    exit 1
fi
exit 0
EOF
chmod +x "$WORKDIR/bin/apk"

if ! install_local_apk_package "$WORKDIR/tachyon-aarch64-v2.0.3-beta.18.apk" "v2.0.3-beta.18"; then
    echo "FAIL: install_local_apk_package should succeed when apk returns 1 but target version is installed" >&2
    exit 1
fi
call_count="$(wc -l < "$WORKDIR/apk_local_calls.log" | tr -d ' ')"
if [ "$call_count" != "1" ]; then
    echo "FAIL: expected 1 apk add call (no duplicate fallback loop), got $call_count" >&2
    exit 1
fi
echo "PASS: test 2 (false apk error tolerated once verified)"

# Test 3: real apk failure (stale version installed) must still return 1
rm -f "$WORKDIR/apk_installed_tachyon" "$WORKDIR/apk_local_calls.log"
cat > "$WORKDIR/bin/mock-tachyon" <<'EOF'
#!/bin/sh
if [ "${1:-}" = "--version" ]; then
    echo "tachyon 2.0.0"
    exit 0
fi
exit 0
EOF
chmod +x "$WORKDIR/bin/mock-tachyon"

if install_local_apk_package "$WORKDIR/tachyon-aarch64-v2.0.3-beta.18.apk" "v2.0.3-beta.18"; then
    echo "FAIL: install_local_apk_package must fail when target version is not installed" >&2
    exit 1
fi
echo "PASS: test 3 (genuine apk version mismatch still fails)"
