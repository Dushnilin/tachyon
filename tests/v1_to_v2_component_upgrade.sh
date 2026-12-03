#!/usr/bin/env bash
. "$(dirname "${BASH_SOURCE[0]}")/lib/harness.sh"
set -euo pipefail

ACTION_UC="$TACHYON_LIB/components/action.uc"
UCODE_BIN="${TACHYON_UCODE:-ucode}"

[ -f "$ACTION_UC" ] || fail "action.uc not found at $ACTION_UC"
command -v "$UCODE_BIN" >/dev/null 2>&1 || fail "ucode binary is required"

MOCK_BIN="$WORK_DIR/bin"
MOCK_CURL_LOG="$WORK_DIR/curl.log"
UPGRADE_ARGS_LOG="$WORK_DIR/upgrade_args.log"
STATE_DIR="$WORK_DIR/state"
BACKUPS_DIR="$WORK_DIR/backups"
JOB_DIR="$WORK_DIR/jobs"
LOCK_DIR="$WORK_DIR/lock"

mkdir -p "$MOCK_BIN" "$STATE_DIR" "$BACKUPS_DIR" "$JOB_DIR"
export PATH="$MOCK_BIN:$PATH"
export TACHYON_LIB
export TACHYON_VERSION="1.9.0"
export TACHYON_DISABLE_GH_CACHE=1
export TACHYON_RUNTIME_STATE_DIR="$STATE_DIR"
export TACHYON_COMPONENT_BACKUPS_DIR="$BACKUPS_DIR"
export TACHYON_BUILD_STATE_FILE="$STATE_DIR/build-state"
export TACHYON_SYSTEM_INFO_CACHE_FILE="$STATE_DIR/system-info.json"
export UPDATES_JOB_DIR="$JOB_DIR"
export UPDATES_LOCK_DIR="$LOCK_DIR"
export UPDATES_JOB_LOG="$WORK_DIR/updates.log"
export UPDATES_JOB_STATE_FILE="$WORK_DIR/job.state"
export TACHYON_V2_BIN="$WORK_DIR/no-such-v2-bin"
export FAKE_CURL_LOG="$MOCK_CURL_LOG"
export UPGRADE_ARGS_LOG

cleanup() {
  rm -f "/tmp/tachyon-releases-v3-tachyon.json"
  rm -rf "$WORK_DIR"
}
trap cleanup EXIT

cat >"$MOCK_BIN/curl" <<'SH'
#!/bin/sh
out=""
url=""
while [ "$#" -gt 0 ]; do
  case "$1" in
    -H|-o|-x|-m|-y|-Y|--connect-timeout)
      if [ "$1" = "-o" ]; then
        out="$2"
      fi
      shift 2
      ;;
    http://*|https://*)
      url="$1"
      shift
      ;;
    *)
      shift
      ;;
  esac
done

printf '%s\n' "$url" >>"$FAKE_CURL_LOG"

write_body() {
  if [ -n "$out" ]; then
    printf '%s' "$1" >"$out"
  else
    printf '%s' "$1"
  fi
}

case "$url" in
  *"/repos/Dushnilin/tachyon/releases/latest")
    write_body '{"tag_name":"v2.0.0","html_url":"https://github.com/Dushnilin/tachyon/releases/tag/v2.0.0","assets":[]}'
    exit 0
    ;;
  *"/repos/Dushnilin/tachyon/releases?per_page="*)
    write_body '[{"tag_name":"v2.0.0","name":"v2.0.0","published_at":"2026-12-03T18:00:00Z","prerelease":false,"html_url":"https://github.com/Dushnilin/tachyon/releases/tag/v2.0.0","body":"v2"},{"tag_name":"1.9.0","name":"1.9.0","published_at":"2026-12-03T17:00:00Z","prerelease":false,"html_url":"https://github.com/Dushnilin/tachyon/releases/tag/1.9.0","body":"v1"}]'
    exit 0
    ;;
  *"/releases/download/v2.0.0/install.sh")
    # Return HTML mirror error page to ensure validator rejects it and falls back
    write_body '<!doctype html><html><body>Bad gateway</body></html>'
    exit 0
    ;;
  *"/Dushnilin/tachyon/main/install.sh")
    write_body '#!/bin/sh
# package_asset_name
printf "%s\n" "$*" >> "'"$UPGRADE_ARGS_LOG"'"
exit 0
'
    exit 0
    ;;
  *)
    exit 22
    ;;
esac
SH
chmod +x "$MOCK_BIN/curl"

# Stub package managers so create_component_backup / helpers never touch host system
cat >"$MOCK_BIN/opkg" <<'SH'
#!/bin/sh
exit 1
SH
cat >"$MOCK_BIN/apk" <<'SH'
#!/bin/sh
exit 1
SH
chmod +x "$MOCK_BIN/opkg" "$MOCK_BIN/apk"

rm -f "/tmp/tachyon-releases-v3-tachyon.json"

# 1. list-component-releases must retain stable v2 releases for 1.9.0 -> 2.0 picker
releases_out="$("$UCODE_BIN" -L "$TACHYON_LIB" "$ACTION_UC" list-component-releases tachyon 10 1)"
printf '%s' "$releases_out" | grep -Fq '"tag": "v2.0.0"' ||
  fail "list-component-releases must include v2.0.0 (got: $releases_out)"

# 2. install-component-version with v2.0.0 must validate and run 2.0 installer instead of failing
: >"$MOCK_CURL_LOG"
: >"$UPGRADE_ARGS_LOG"
ver_out="$("$UCODE_BIN" -L "$TACHYON_LIB" "$ACTION_UC" install-component-version tachyon v2.0.0)"
printf '%s' "$ver_out" | grep -Fq '"success": true' ||
  fail "install-component-version v2.0.0 must succeed (got: $ver_out)"
printf '%s' "$ver_out" | grep -Fq '"changed": 1' ||
  fail "install-component-version v2.0.0 must report changed=1 (got: $ver_out)"
grep -Fq '/releases/download/v2.0.0/install.sh' "$MOCK_CURL_LOG" ||
  fail "expected first attempt from v2.0.0 release assets"
grep -Fq '/Dushnilin/tachyon/main/install.sh' "$MOCK_CURL_LOG" ||
  fail "expected fallback to main/install.sh after HTML rejection"
grep -Fq -- '--yes --tag v2.0.0' "$UPGRADE_ARGS_LOG" ||
  fail "installer was not invoked with --yes --tag v2.0.0 (got: $(cat "$UPGRADE_ARGS_LOG"))"

# 3. install action when upstream latest is v2.0.0 must also hand off to 2.0 installer
: >"$MOCK_CURL_LOG"
: >"$UPGRADE_ARGS_LOG"
rm -rf "$LOCK_DIR"
inst_out="$("$UCODE_BIN" -L "$TACHYON_LIB" "$ACTION_UC" component-action tachyon install)"
printf '%s' "$inst_out" | grep -Fq '"success": true' ||
  fail "component-action install -> v2.0.0 must succeed (got: $inst_out)"
printf '%s' "$inst_out" | grep -Fq '"changed": 1' ||
  fail "component-action install -> v2.0.0 must report changed=1 (got: $inst_out)"
grep -Fq -- '--yes --tag v2.0.0' "$UPGRADE_ARGS_LOG" ||
  fail "component-action install did not invoke installer with --yes --tag v2.0.0"

printf 'PASS: v1 to v2 component upgrade handoff\n'
