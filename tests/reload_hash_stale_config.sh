#!/usr/bin/env bash
. "$(dirname "${BASH_SOURCE[0]}")/lib/harness.sh"
set -eo pipefail

# Regression tests for stale reload.hash / pending reload / core config mtime (#83).

LIFECYCLE_UC="$TACHYON_LIB/service/lifecycle.uc"
RELOAD_UC="$TACHYON_LIB/service/reload.uc"

FAKE_BIN="$WORK_DIR/bin"
FAKE_LIB="$WORK_DIR/fake-lib"
RUN_DIR="$WORK_DIR/run"
TMP_RULESETS="$WORK_DIR/tmp-rulesets"
ETC_RULESETS="$WORK_DIR/etc-rulesets"
mkdir -p "$FAKE_BIN" "$FAKE_LIB" "$RUN_DIR" "$TMP_RULESETS" "$ETC_RULESETS"
cp -r "$TACHYON_LIB"/. "$FAKE_LIB"/

CFG_FILE="$WORK_DIR/tachyon.config"
CORE_CFG="$WORK_DIR/core-config.json"
RELOAD_HASH_FILE="$WORK_DIR/reload.hash"
PENDING_FILE="$WORK_DIR/reload.pending"
RELOAD_LOG="$WORK_DIR/reload.log"

printf "config settings 'settings'\n\toption enabled '1'\n" >"$CFG_FILE"
printf '{"log":{"level":"warn"}}\n' >"$CORE_CFG"
touch -d "2026-01-01 00:00:00" "$CORE_CFG"
touch -d "2026-01-01 00:01:00" "$CFG_FILE"

BEFORE_HASH="$(md5sum "$CFG_FILE" | awk '{print $1}')"
printf '%s\n' "$BEFORE_HASH" >"$RELOAD_HASH_FILE"

cat >"$WORK_DIR/prev.state" <<'EOF'
format=1
service_trigger_signature=sig
dnsmasq_signature=dns
tachyon_core_signature=core
nft_signature=nft
list_signature=list
hosts_list_signature=hosts
cron_signature=cron
dont_touch_dhcp=0
enabled_urltest_sections=Main
EOF
cp "$WORK_DIR/prev.state" "$RUN_DIR/reload-state"

stub_header='#!/usr/bin/env ucode
let fs = require("fs");
function as_string(v) { return v == null ? "" : "" + v; }
function record(line) {
    let p = getenv("FAKE_CALL_LOG") || "";
    if (p != "") {
        let f = fs.open(p, "a");
        if (f) { f.write(as_string(line) + "\n"); f.close(); }
    }
}
'
mkdir -p "$FAKE_LIB/config" "$FAKE_LIB/dns" "$FAKE_LIB/nft" "$FAKE_LIB/service" "$FAKE_LIB/tachyon_core"
cat >"$FAKE_LIB/config/validator.uc" <<'EOF'
#!/usr/bin/env ucode
exit(0);
EOF
cat >"$FAKE_LIB/service/state.uc" <<EOF
$stub_header
let mode = as_string(ARGV[0]);
record("state:" + mode);
if (mode == "capture-reload-state") {
    let f = fs.open(ARGV[1], "w");
    if (f) { f.write("{}"); f.close(); }
    exit(0);
}
if (mode == "write-captured-reload-state") {
    let dst = ARGV[1];
    let f = fs.open(dst, "w");
    if (f) {
        f.write("format=1\nservice_trigger_signature=sig\ndnsmasq_signature=dns\ntachyon_core_signature=core\nnft_signature=nft\nlist_signature=list\nhosts_list_signature=hosts\ncron_signature=cron\ndont_touch_dhcp=0\nenabled_urltest_sections=Main\n");
        f.close();
    }
    exit(0);
}
exit(0);
EOF
cp "$TACHYON_LIB/service/reload.uc" "$FAKE_LIB/service/reload.uc"
cat >"$FAKE_LIB/service/ui.uc" <<EOF
$stub_header
if (ARGV[0] == "service-action-begin-if-idle") { print("\n"); }
exit(0);
EOF
cat >"$FAKE_LIB/service/dns_failover.uc" <<EOF
$stub_header
exit(0);
EOF
cat >"$FAKE_LIB/service/parental_quota.uc" <<EOF
$stub_header
exit(0);
EOF
cat >"$FAKE_LIB/dns/apply.uc" <<EOF
$stub_header
exit(1);
EOF
cat >"$FAKE_LIB/nft/apply.uc" <<EOF
$stub_header
record("nft:" + as_string(ARGV[0]));
exit(0);
EOF
cat >"$FAKE_LIB/tachyon_core/priority.uc" <<EOF
$stub_header
exit(0);
EOF
cat >"$FAKE_LIB/tachyon_core/dns_failover.uc" <<EOF
$stub_header
exit(0);
EOF
cat >"$FAKE_LIB/tachyon_core/runtime.uc" <<EOF
$stub_header
record("core_runtime:" + as_string(ARGV[0]));
exit(0);
EOF
cat >"$FAKE_LIB/service/subscription_cache.uc" <<EOF
$stub_header
if (ARGV[0] == "runtime-cache-needs-rebuild")
    exit(1);
exit(0);
EOF
cat >"$FAKE_LIB/service/parental_quota.uc" <<EOF
$stub_header
let cfg = getenv("TACHYON_MUTATE_CFG_ON_TICK") || "";
if (ARGV[0] == "tick" && cfg != "") {
    let f = fs.open(cfg, "w");
    if (f) {
        f.write("config settings 'settings'\n\toption enabled '1'\n\toption note 'mutated'\n");
        f.close();
    }
}
exit(0);
EOF

cat >"$WORK_DIR/uci.state" <<EOF
tachyon.settings=settings
tachyon.settings.enabled=1
tachyon.settings.dont_touch_dhcp=1
tachyon.settings.config_path=$CORE_CFG
EOF

run_lifecycle() {
  local reason="$1"
  : > "$RELOAD_LOG"
  env PATH="$FAKE_BIN:$PATH" \
    TACHYON_LIB="$FAKE_LIB" \
    TACHYON_CONFIG_FILE="$CFG_FILE" \
    TACHYON_UCI_STATE_FILE="$WORK_DIR/uci.state" \
    TACHYON_RUNTIME_STATE_DIR="$RUN_DIR" \
    TACHYON_RELOAD_STATE_FILE="$RUN_DIR/reload-state" \
    TACHYON_RELOAD_HASH_FILE="$RELOAD_HASH_FILE" \
    TACHYON_PENDING_RELOAD_FILE="$PENDING_FILE" \
    TACHYON_RELOAD_LOCK_DIR="$WORK_DIR/reload.lock" \
    TACHYON_PERSISTENT_RULESETS_DIR="$ETC_RULESETS" \
    TMP_RULESET_FOLDER="$TMP_RULESETS" \
    FAKE_CALL_LOG="$RELOAD_LOG" \
    ucode -L "$FAKE_LIB" -L "$TACHYON_LIB" "$LIFECYCLE_UC" reload "$reason" >/dev/null 2>&1 || true
}

# 1. Stale core_config.json mtime older than CFG_FILE must prevent skipping reload
run_lifecycle on_config_change
grep -Fq 'state:write-captured-reload-state' "$RELOAD_LOG" ||
  fail "stale core_config_path mtime must NOT skip on_config_change reload"

# 2. Fresh core_config.json mtime + pending reload file must also NOT skip reload
touch -d "2026-01-01 00:02:00" "$CORE_CFG"
printf '%s\n' "$BEFORE_HASH" >"$RELOAD_HASH_FILE"
printf 'pending_reason\n' >"$PENDING_FILE"
run_lifecycle on_config_change
grep -Fq 'state:write-captured-reload-state' "$RELOAD_LOG" ||
  fail "pending reload file must NOT skip on_config_change reload even when hashes match"
rm -f "$PENDING_FILE"

# 3. Hash saved by finish_reload_status must be the initial acted_config_hash, not the mid-reload mutated file hash
printf "config settings 'settings'\n\toption enabled '1'\n" >"$CFG_FILE"
touch -d "2026-01-01 00:01:00" "$CFG_FILE"
BEFORE_HASH="$(md5sum "$CFG_FILE" | awk '{print $1}')"
cat >"$WORK_DIR/prev.state" <<'EOF'
format=1
service_trigger_signature=sig
dnsmasq_signature=dns
tachyon_core_signature=core
nft_signature=old_nft_sig
list_signature=list
hosts_list_signature=hosts
cron_signature=cron
dont_touch_dhcp=0
enabled_urltest_sections=Main
EOF
cp "$WORK_DIR/prev.state" "$RUN_DIR/reload-state"
TACHYON_MUTATE_CFG_ON_TICK="$CFG_FILE" run_lifecycle ""
AFTER_SAVED_HASH="$(tr -d '\r\n' <"$RELOAD_HASH_FILE")"
[ "$AFTER_SAVED_HASH" = "$BEFORE_HASH" ] ||
  fail "reload.hash recorded post-mutation hash '$AFTER_SAVED_HASH' instead of acted_config_hash '$BEFORE_HASH'"

echo "PASS: reload hash and stale config guard"
