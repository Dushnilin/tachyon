#!/usr/bin/env bash
. "$(dirname "${BASH_SOURCE[0]}")/lib/harness.sh"
set -eo pipefail

ACTION_UC="$TACHYON_LIB/components/action.uc"
UPDATES_UC="$TACHYON_LIB/components/updates.uc"

MOCK_BIN_DIR="$WORK_DIR/bin"
MOCK_BACKUPS_DIR="$WORK_DIR/backups"
MOCK_CONFIG_DIR="$WORK_DIR/config"
MOCK_VAR_DIR="$WORK_DIR/run"
MOCK_CACHE_DIR="$WORK_DIR/cache"
MOCK_JOB_DIR="$WORK_DIR/jobs"
mkdir -p "$MOCK_BIN_DIR" "$MOCK_BACKUPS_DIR" "$MOCK_CONFIG_DIR" "$MOCK_VAR_DIR" "$MOCK_CACHE_DIR" "$MOCK_JOB_DIR"

cat >"$MOCK_BIN_DIR/uname" <<'SH'
#!/bin/sh
echo "x86_64"
SH
chmod 0755 "$MOCK_BIN_DIR/uname"

cat >"$WORK_DIR/release.json" <<'JSON'
{
  "tag_name": "v0.6.9",
  "html_url": "https://github.com/Dushnilin/tachyon-core/releases/tag/v0.6.9",
  "assets": [
    {
      "name": "tachyon-core-x86_64-v0.6.9.ipk",
      "browser_download_url": "https://example.invalid/tachyon-core-x86_64-v0.6.9.ipk"
    },
    {
      "name": "tachyon-core-x86_64-musl-v0.6.9.tar.gz",
      "browser_download_url": "https://example.invalid/tachyon-core-x86_64-musl-v0.6.9.tar.gz"
    }
  ]
}
JSON

DOWNLOAD_MARKER="$WORK_DIR/download_attempted"
cat >"$MOCK_BIN_DIR/curl" <<'SH'
#!/usr/bin/env sh
OUTPUT=""
WRITE_OUT=""
URL=""
while [ $# -gt 0 ]; do
  case "$1" in
    -o|--output)
      shift
      OUTPUT="$1"
      ;;
    -w)
      shift
      WRITE_OUT="$1"
      ;;
    -m|--connect-timeout|-x|-A|-H|-d|--data|-T|-y|-Y)
      shift
      ;;
    http://*|https://*)
      URL="$1"
      ;;
  esac
  shift
done
case "$URL" in
  *releases/latest*|*releases\?*|*releases/tags/*|*/expanded_assets/*)
    if [ -n "$OUTPUT" ]; then
      cp "$MOCK_RELEASE_JSON" "$OUTPUT"
    else
      cat "$MOCK_RELEASE_JSON"
    fi
    if [ -n "$WRITE_OUT" ]; then
      printf "200"
    fi
    exit 0
    ;;
  *example.invalid*|*.ipk|*.apk|*.tar.gz)
    : > "$DOWNLOAD_MARKER"
    if [ -n "$WRITE_OUT" ]; then
      printf "500"
    fi
    exit 22
    ;;
esac
if [ -n "$WRITE_OUT" ]; then
  printf "404"
fi
exit 22
SH
chmod 0755 "$MOCK_BIN_DIR/curl"

cat >"$MOCK_BIN_DIR/wget" <<'SH'
#!/usr/bin/env sh
URL=""
for arg in "$@"; do
  case "$arg" in
    http://*|https://*)
      URL="$arg"
      ;;
  esac
done
case "$URL" in
  *example.invalid*|*.ipk|*.apk|*.tar.gz)
    : > "$DOWNLOAD_MARKER"
    ;;
esac
exit 1
SH
chmod 0755 "$MOCK_BIN_DIR/wget"

cat >"$WORK_DIR/uci.state" <<'EOF_UCI'
tachyon.settings=settings
tachyon.settings.component_backup_enabled=1
EOF_UCI
: > "$WORK_DIR/uci.log"

export MOCK_RELEASE_JSON="$WORK_DIR/release.json"
export DOWNLOAD_MARKER
export TACHYON_FORCE_PKG_MANAGER="opkg"
export TACHYON_COMPONENT_BACKUPS_DIR="$MOCK_BACKUPS_DIR"
export TACHYON_CORE_BIN="$MOCK_BIN_DIR/tachyon-core"
export TACHYON_CONFIG_DIR="$MOCK_CONFIG_DIR"
export TACHYON_RUNTIME_STATE_DIR="$MOCK_VAR_DIR"
export TACHYON_COMPONENT_UPDATE_CHECK_CACHE_DIR="$MOCK_CACHE_DIR"
export TACHYON_UCI_STATE_FILE="$WORK_DIR/uci.state"
export TACHYON_UCI_LOG_FILE="$WORK_DIR/uci.log"
export TACHYON_CORE_VERSION_FILE="$WORK_DIR/tachyon-core-version"
export PATH="$MOCK_BIN_DIR:$PATH"

write_core_ver() {
  cat >"$MOCK_BIN_DIR/tachyon-core" <<EOF_CORE
#!/bin/sh
if [ "\$1" = "version" ]; then
    echo "tachyon-core version $1"
    exit 0
fi
exit 0
EOF_CORE
  chmod 0755 "$MOCK_BIN_DIR/tachyon-core"
}

# Case 1: already on latest 0.6.9 -> changed:0, status:latest, no download, no backup written
rm -f "$DOWNLOAD_MARKER"
rm -rf "$MOCK_BACKUPS_DIR/tachyon_core"
write_core_ver "0.6.9"
OUT_LATEST="$(TACHYON_LIB="$TACHYON_LIB" ucode -L "$TACHYON_LIB" "$ACTION_UC" component-action tachyon-core install)"
echo "$OUT_LATEST" | grep -Eq '"success":[[:space:]]*true' || fail "latest install should succeed: $OUT_LATEST"
echo "$OUT_LATEST" | grep -Eq '"changed":[[:space:]]*0' || fail "latest install must report changed:0: $OUT_LATEST"
echo "$OUT_LATEST" | grep -Eq '"status":[[:space:]]*"latest"' || fail "latest install must report status:latest: $OUT_LATEST"
[ ! -e "$DOWNLOAD_MARKER" ] || fail "latest install must not download archive"
[ ! -e "$MOCK_BACKUPS_DIR/tachyon_core/tachyon-core" ] || fail "latest install must not touch backup on flash"

# Case 2: newer dev build 0.7.0 -> changed:0, status:dev, no download, no backup written
rm -f "$DOWNLOAD_MARKER"
write_core_ver "0.7.0"
OUT_DEV="$(TACHYON_LIB="$TACHYON_LIB" ucode -L "$TACHYON_LIB" "$ACTION_UC" component-action tachyon-core install)"
echo "$OUT_DEV" | grep -Eq '"success":[[:space:]]*true' || fail "dev install should succeed: $OUT_DEV"
echo "$OUT_DEV" | grep -Eq '"changed":[[:space:]]*0' || fail "dev install must report changed:0: $OUT_DEV"
echo "$OUT_DEV" | grep -Eq '"status":[[:space:]]*"dev"' || fail "dev install must report status:dev: $OUT_DEV"
[ ! -e "$DOWNLOAD_MARKER" ] || fail "dev install must not download archive"
[ ! -e "$MOCK_BACKUPS_DIR/tachyon_core/tachyon-core" ] || fail "dev install must not touch backup on flash"

# Case 3: updates.uc preserves dev status and current_version on no-op install result
mkdir -p "$WORK_DIR/fake_lib/core" "$WORK_DIR/fake_lib/config" "$WORK_DIR/fake_lib/components" "$WORK_DIR/fake_lib/service"
cat >"$WORK_DIR/fake_lib/core/uci.uc" <<'UCODE'
return {
    get_all: function() { return { component_update_check_enabled: "1", component_update_check_interval: "1d" }; },
    section_objects: function() { return []; }
};
UCODE
cat >"$WORK_DIR/fake_lib/config/connections.uc" <<'UCODE'
return {};
UCODE
cat >"$WORK_DIR/fake_lib/service/state.uc" <<'UCODE'
#!/usr/bin/env ucode
exit(0);
UCODE
cat >"$WORK_DIR/fake_lib/components/action.uc" <<'UCODE'
#!/usr/bin/env ucode
print(sprintf("%J\n", {
    success: true,
    component: "tachyon-core",
    action: "install",
    message: "Installed version is newer than release",
    current_version: "0.7.0",
    latest_version: "0.6.9",
    release_url: "https://example.invalid/release",
    changed: 0,
    status: "dev"
}));
UCODE
TACHYON_LIB="$WORK_DIR/fake_lib" UPDATES_JOB_DIR="$MOCK_JOB_DIR" \
  ucode -L "$WORK_DIR/fake_lib" -L "$TACHYON_LIB" "$UPDATES_UC" \
  component-action-worker "$MOCK_JOB_DIR/dev.json" "$MOCK_JOB_DIR/dev.out" tachyon-core install >/dev/null
[ -s "$MOCK_CACHE_DIR/tachyon-core.json" ] || fail "no-op dev install must update check cache"
grep -Eq '"status":[[:space:]]*"dev"' "$MOCK_CACHE_DIR/tachyon-core.json" || fail "cache must keep status:dev"
grep -Eq '"current_version":[[:space:]]*"0.7.0"' "$MOCK_CACHE_DIR/tachyon-core.json" || fail "cache must preserve current_version 0.7.0"

# Case 4: outdated 0.6.8 -> proceeds to download immediately
rm -f "$DOWNLOAD_MARKER"
write_core_ver "0.6.8"
OUT_OUTDATED="$(TACHYON_LIB="$TACHYON_LIB" ucode -L "$TACHYON_LIB" "$ACTION_UC" component-action tachyon-core install 2>&1 || true)"
[ -e "$DOWNLOAD_MARKER" ] || fail "outdated install must proceed immediately to downloading package: $OUT_OUTDATED"

printf 'PASS: component install precheck\n'
