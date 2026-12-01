#!/usr/bin/env bash
. "$(dirname "${BASH_SOURCE[0]}")/lib/harness.sh"
set -eo pipefail

FAILOVER="$TACHYON_LIB/tachyon_core/dns_failover.uc"

ucode -S -L "$TACHYON_LIB" -c -o /dev/null "$FAILOVER"

# Three configured servers, one explicit fallback, then the provider's DNS.
VALUES='["https://q9.example/dns-query","https://cf.example/dns-query","https://gg.example/dns-query","8.8.8.8","192.0.2.1"]'

notice() {
  local kind="$1" index="$2" reason="$3" previous="$4"
  printf '{"kind":"%s","selected":{"index":%s,"reason":"%s"},"previous_index":%s,"values":%s,"configured_len":3,"fallback_len":1}\n' \
    "$kind" "$index" "$reason" "$previous" "$VALUES" >"$WORK_DIR/in.json"
  ucode -L "$TACHYON_LIB" "$FAILOVER" notice-fixture "$WORK_DIR/in.json"
}

# Leaving a dead configured server for the next one used to send nothing, so a
# flapping resolver showed up only as repeated "restored" messages.
out="$(notice main 1 active_dead 0)"
printf '%s' "$out" | grep -Fq 'q9.example' || fail "switch-away notice must name the server that stopped answering: $out"
printf '%s' "$out" | grep -Fq 'cf.example' || fail "switch-away notice must name the new server: $out"
printf '%s' "$out" | grep -Fq '2)' || fail "switch-away notice must give the new priority: $out"
printf '%s' "$out" | grep -Fq 'не отвечает' || fail "switch-away notice must say the server stopped answering: $out"

out="$(notice bootstrap 1 active_dead 0)"
printf '%s' "$out" | grep -Fq 'не отвечает' || fail "bootstrap switch-away must be reported too: $out"

# The notices that already existed keep their wording and conditions.
out="$(notice main 0 recovery 1)"
printf '%s' "$out" | grep -Fq 'восстановлен' || fail "return to a higher-priority server must still be reported: $out"
out="$(notice main 3 active_dead 2)"
printf '%s' "$out" | grep -Fq 'резервный DNS: 8.8.8.8' || fail "explicit fallback notice changed: $out"
out="$(notice main 4 active_dead 3)"
printf '%s' "$out" | grep -Fq 'провайдера (192.0.2.1)' || fail "provider DNS notice changed: $out"

# Nothing to report.
out="$(notice main 0 alive 0)"
printf '%s' "$out" | grep -Fq '"notice": null' || fail "no switch must produce no notice: $out"

# The failure cause has to survive the candidate probes that follow it.
grep -Fq 'let failure_detail = PROBE_DETAIL[kind];' "$FAILOVER" || fail "failure detail must be captured before candidates are probed"

echo "PASS: dns_failover switch notices"
