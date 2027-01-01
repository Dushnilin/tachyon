import { apiClient } from './client';
import type {
  ApiOkResponse,
  ApplyBatchPayload,
  ApplyBatchResponse,
  AuthStatus,
  BootstrapPayload,
  JsonRecord,
  PanelMeta,
  RulesetPreviewRequest,
  RuntimeSectionStateResponse,
  SecretsPayload,
  SecretsResponse,
  StatusPayload,
  StoreSnapshot,
  UiPrefs,
} from './types';

function qs(params?: Record<string, string | number | boolean | undefined>): string {
  if (!params) return '';
  const search = new URLSearchParams();
  for (const [k, v] of Object.entries(params)) {
    if (v !== undefined) search.set(k, String(v));
  }
  const encoded = search.toString();
  return encoded ? `?${encoded}` : '';
}

const TO15 = { timeoutMs: 15_000 };

export const endpoints = {
  auth: {
    status: () => apiClient.get<AuthStatus>('/api/auth/status'),
    login: (username: string, password: string) =>
      apiClient.post<ApiOkResponse & { token?: string }>('/api/login', { username, password }, TO15),
    logout: () => {
      apiClient.setSessionToken('');
      return apiClient.post<ApiOkResponse>('/api/logout');
    },
    updateCredentials: (payload: JsonRecord) =>
      apiClient.post<ApiOkResponse>('/api/auth/credentials', payload),
  },

  meta: {
    get: () => apiClient.get<PanelMeta>('/api/panel/meta'),
    discovery: () => apiClient.get<JsonRecord>('/api/discovery'),
  },

  bootstrap: {
    get: () => apiClient.get<BootstrapPayload>('/api/bootstrap', TO15),
  },

  store: {
    get: () => apiClient.get<StoreSnapshot>('/api/store'),
    put: (payload: JsonRecord) => apiClient.put<ApiOkResponse>('/api/store', payload),
  },

  core: {
    status: () => apiClient.get<StatusPayload>('/api/status', { timeoutMs: 10_000 }),
    start: () => apiClient.post<ApiOkResponse>('/api/core/start'),
    stop: () => apiClient.post<ApiOkResponse>('/api/core/stop'),
    reload: () => apiClient.post<ApiOkResponse>('/api/core/reload'),
    restart: () => apiClient.post<ApiOkResponse>('/api/core/restart'),
    reloadPlan: () => apiClient.get<JsonRecord>('/api/core/reload-plan'),
    mode: () => apiClient.get<JsonRecord>('/api/core/mode'),
    setMode: (mode: string) => apiClient.post<ApiOkResponse>('/api/core/mode', { mode }),
    telemetrySnapshot: () => apiClient.get<JsonRecord>('/api/core/telemetry-snapshot'),
    setAutostart: (enabled: boolean) =>
      apiClient.post<ApiOkResponse>('/api/core/autostart', { enabled }),
    config: (masked = true) =>
      apiClient.get<JsonRecord>(`/api/core/config${qs({ masked: masked ? 1 : 0 })}`),
    // @tachyon-full-only:start
    switchHistory: (params?: { limit?: number; group?: string; reason?: string }) =>
      apiClient.get<JsonRecord>(`/api/core/switch-history${qs(params)}`),
    // @tachyon-full-only:end
    metrics: () => apiClient.getText('/api/core/metrics'),
    memory: () => apiClient.get<JsonRecord>('/api/core/memory'),
    memoryTrim: () => apiClient.post<ApiOkResponse>('/api/core/memory-trim'),
    stats: () => apiClient.get<JsonRecord>('/api/core/stats'),
    kick: (payload?: JsonRecord) => apiClient.post<ApiOkResponse>('/api/core/kick', payload ?? {}),
    routeRecheck: () => apiClient.post<ApiOkResponse>('/api/core/route-recheck'),
    routeDomain: (payload: JsonRecord) =>
      apiClient.post<ApiOkResponse>('/api/core/route-domain', payload),
    connections: () => apiClient.get<JsonRecord>('/api/core/connections'),
    closeConnection: (id: string) =>
      apiClient.post<ApiOkResponse>('/api/core/connections/close', { id }),
    closeFilteredConnections: (payload: JsonRecord) =>
      apiClient.post<ApiOkResponse>('/api/core/connections/close-filtered', payload),
    nodeDelay: (payload: JsonRecord) => apiClient.post<JsonRecord>('/api/nodes/delay', payload),
    nodeExit: (payload: JsonRecord) => apiClient.post<JsonRecord>('/api/nodes/exit', payload),
    exitCountry: (params?: { refresh?: boolean; node?: string }) =>
      apiClient.get<JsonRecord>(`/api/exit-country${qs(params)}`),
    proxiesLink: (params?: Record<string, string>) =>
      apiClient.get<JsonRecord>(`/api/proxies/link${qs(params)}`),
    ebpfStatus: () => apiClient.get<JsonRecord>('/api/ebpf/status'),
    ebpfStats: () => apiClient.get<JsonRecord>('/api/ebpf/stats'),
    clearEbpfStats: () => apiClient.delete<ApiOkResponse>('/api/ebpf/stats'),
    ebpfPolicy: () => apiClient.get<JsonRecord>('/api/ebpf/policy'),
    saveEbpfPolicy: (payload: JsonRecord) =>
      apiClient.put<ApiOkResponse>('/api/ebpf/policy', payload),
    ebpfDscp: () => apiClient.get<JsonRecord>('/api/ebpf/dscp'),
    saveEbpfDscp: (payload: JsonRecord) =>
      apiClient.put<ApiOkResponse>('/api/ebpf/dscp', payload),
  },

  sections: {
    save: (payload: JsonRecord) => apiClient.post<ApiOkResponse>('/api/sections/save', payload),
    delete: (id: string) => apiClient.post<ApiOkResponse>('/api/sections/delete', { id }),
    selectNode: (payload: JsonRecord) =>
      apiClient.post<ApiOkResponse>('/api/sections/select-node', payload),
    reorder: (payload: { id: string; dir?: number; to_index?: number }) =>
      apiClient.post<ApiOkResponse>('/api/sections/reorder', payload),
    rebuildPreview: (payload: { id: string; apply_auto_migrations?: boolean; strip_broken_refs?: boolean }) =>
      apiClient.post<JsonRecord>('/api/sections/rebuild-preview', payload),
    rebuildApply: (payload: {
      id: string;
      disable_old?: boolean;
      rewire_refs?: boolean;
      apply_auto_migrations?: boolean;
      strip_broken_refs?: boolean;
    }) => apiClient.post<JsonRecord>('/api/sections/rebuild-apply', payload),
    tempOverrides: () => apiClient.get<JsonRecord>('/api/routing/temp-overrides'),
    setTempOverride: (payload: JsonRecord) =>
      apiClient.post<ApiOkResponse>('/api/routing/temp-overrides', payload),
    clearTempOverrides: (payload: { section_id: string }) =>
      apiClient.post<ApiOkResponse>('/api/routing/temp-overrides/clear', payload),
  },

  sources: {
    save: (payload: JsonRecord) => apiClient.post<ApiOkResponse>('/api/sources/save', payload),
    delete: (id: string) => apiClient.post<ApiOkResponse>('/api/sources/delete', { id }),
    refresh: (payload?: JsonRecord) =>
      apiClient.post<ApiOkResponse>('/api/sources/refresh', payload ?? {}),
    benchmark: (payload?: JsonRecord) =>
      apiClient.post<JsonRecord>('/api/sources/benchmark', payload ?? {}),
    warpRegister: () => apiClient.post<JsonRecord>('/api/sources/warp-register'),
    probeUrl: (payload: {
      target?: string;
      url?: string;
      group?: string;
      timeout_ms?: number;
    }) => apiClient.post<JsonRecord>('/api/outbounds/probe-url', payload, { timeoutMs: 65_000 }),
    fptnDecode: (token: string) =>
      apiClient.post<JsonRecord>('/api/outbounds/fptn-decode', { token }),
    amneziaInspect: (payload: JsonRecord) =>
      apiClient.post<JsonRecord>('/api/outbounds/amnezia-premium/inspect', payload),
    amneziaSync: (payload: JsonRecord) =>
      apiClient.post<JsonRecord>('/api/outbounds/amnezia-premium/sync', payload),
  },

  groups: {
    save: (payload: JsonRecord) => apiClient.post<ApiOkResponse>('/api/groups/save', payload),
    delete: (id: string) => apiClient.post<ApiOkResponse>('/api/groups/delete', { id }),
  },

  conditions: {
    save: (payload: JsonRecord) => apiClient.post<ApiOkResponse>('/api/conditions/save', payload),
    delete: (id: string) => apiClient.post<ApiOkResponse>('/api/conditions/delete', { id }),
    trace: (payload: JsonRecord) => apiClient.post<JsonRecord>('/api/conditions/trace', payload),
  },

  balancers: {
    save: (payload: JsonRecord) => apiClient.post<ApiOkResponse>('/api/balancers/save', payload),
    delete: (id: string) => apiClient.post<ApiOkResponse>('/api/balancers/delete', { id }),
  },

  /* @tachyon-full-only:start */
  servers: {
    save: (payload: JsonRecord) => apiClient.post<ApiOkResponse>('/api/servers/save', payload),
    delete: (id: string) => apiClient.post<ApiOkResponse>('/api/servers/delete', { id }),
    share: (params?: Record<string, string>) =>
      apiClient.get<JsonRecord>(`/api/servers/share${qs(params)}`),
    autoConfigure: (payload?: JsonRecord) =>
      apiClient.post<JsonRecord>('/api/servers/auto-configure', payload ?? {}),
    clients: (serverId?: string) =>
      apiClient.get<JsonRecord>(
        `/api/servers/clients${qs(serverId ? { server_id: serverId } : undefined)}`,
      ),
    saveClient: (payload: JsonRecord) =>
      apiClient.post<ApiOkResponse>('/api/servers/clients', payload),
    deleteClient: (payload: JsonRecord) =>
      apiClient.post<ApiOkResponse>('/api/servers/clients/delete', payload),
    batchClients: (payload: JsonRecord) =>
      apiClient.post<JsonRecord>('/api/servers/clients/batch', payload),
    batchClientsStatus: (id: string) =>
      apiClient.get<JsonRecord>(`/api/servers/clients/batch/${encodeURIComponent(id)}`),
    toggleClient: (payload: JsonRecord) =>
      apiClient.post<ApiOkResponse>('/api/servers/clients/toggle', payload),
    resetClientTraffic: (payload: JsonRecord) =>
      apiClient.post<ApiOkResponse>('/api/servers/clients/reset-traffic', payload),
    subWanStatus: () => apiClient.get<JsonRecord>('/api/servers/sub-wan/status'),
    subWanApply: (payload: JsonRecord) =>
      apiClient.post<ApiOkResponse>('/api/servers/sub-wan/apply', payload),
    cryptoKeygen: (payload: JsonRecord) =>
      apiClient.post<JsonRecord>('/api/crypto/keygen', payload),
  },
  /* @tachyon-full-only:end */

  devices: {
    networkInterfaces: () => apiClient.get<JsonRecord>('/api/network/interfaces'),
    wol: (payload: JsonRecord) => apiClient.post<ApiOkResponse>('/api/devices/wol', payload),
    limit: (payload: JsonRecord) => apiClient.post<ApiOkResponse>('/api/devices/limit', payload),
    meta: (payload: JsonRecord) => apiClient.post<ApiOkResponse>('/api/devices/meta', payload),
    qos: () => apiClient.get<JsonRecord>('/api/devices/qos'),
    saveQos: (payload: JsonRecord) => apiClient.post<ApiOkResponse>('/api/devices/qos', payload),
    assign: (payload: JsonRecord) => apiClient.post<ApiOkResponse>('/api/devices/assign', payload),
    setBypass: (payload: { ip?: string; mac?: string; bypass: boolean }) =>
      apiClient.post<ApiOkResponse>('/api/devices/bypass', payload),
    enrollStatus: () => apiClient.get<JsonRecord>('/api/device-enroll/status'),
    enrollStart: (payload?: JsonRecord) =>
      apiClient.post<JsonRecord>('/api/device-enroll/start', payload ?? {}),
    enrollPoll: (payload?: JsonRecord) =>
      apiClient.post<JsonRecord>('/api/device-enroll/poll', payload ?? {}),
    enrollSync: () => apiClient.post<JsonRecord>('/api/device-enroll/sync'),
    enrollOfflineRequest: (payload?: JsonRecord) =>
      apiClient.post<JsonRecord>('/api/device-enroll/offline-request', payload ?? {}),
    enrollImportBundle: (payload: JsonRecord) =>
      apiClient.post<JsonRecord>('/api/device-enroll/import-bundle', payload),
    enrollDelete: () => apiClient.delete<ApiOkResponse>('/api/device-enroll'),
  },

  /* @tachyon-full-only:start */
  profiles: {
    save: (payload: JsonRecord) => apiClient.post<ApiOkResponse>('/api/profiles/save', payload),
    delete: (id: string) => apiClient.post<ApiOkResponse>('/api/profiles/delete', { id }),
    quota: (payload: JsonRecord) => apiClient.post<ApiOkResponse>('/api/profiles/quota', payload),
  },

  schedules: {
    save: (payload: JsonRecord) => apiClient.post<ApiOkResponse>('/api/schedules/save', payload),
    delete: (id: string) => apiClient.post<ApiOkResponse>('/api/schedules/delete', { id }),
  },

  guestMode: {
    save: (payload: JsonRecord) => apiClient.post<ApiOkResponse>('/api/guest-mode/save', payload),
  },
  /* @tachyon-full-only:end */

  dns: {
    benchmark: (payload?: JsonRecord) =>
      apiClient.post<JsonRecord>('/api/dns/benchmark', payload ?? {}),
    benchmarkStart: () => apiClient.post<JsonRecord>('/api/dns/benchmark/start', {}),
    benchmarkStatus: () => apiClient.get<JsonRecord>('/api/dns/benchmark/status'),
    benchmarkStop: () => apiClient.post<ApiOkResponse>('/api/dns/benchmark/stop', {}),
    benchmarkApply: (payload?: {
      dns_type?: string;
      dns_server?: string | string[];
      bootstrap_dns_server?: string[];
      dns_fallback_server?: string[];
      recommendation?: JsonRecord;
    }) => apiClient.post<ApiOkResponse>('/api/dns/benchmark/apply', payload ?? {}),
    speedTestStart: (payload: JsonRecord) =>
      apiClient.post<JsonRecord>('/api/dns/speed-test/start', payload),
    speedTestStatus: () => apiClient.get<JsonRecord>('/api/dns/speed-test/status'),
    blockStats: (period?: string) =>
      apiClient.get<JsonRecord>(`/api/dns/block-stats${qs(period ? { period } : undefined)}`),
    clearBlockStats: () => apiClient.post<ApiOkResponse>('/api/dns/block-stats/clear'),
    excludeDomain: (domain: string) =>
      apiClient.post<ApiOkResponse>('/api/dns/block-exclude', { domain }),
    updateHosts: () => apiClient.post<ApiOkResponse>('/api/dns/hosts/update'),
    fakeipCheck: () => apiClient.get<JsonRecord>('/api/diagnostics/fakeip-check'),
    dnsCheck: (payload: JsonRecord) =>
      apiClient.post<JsonRecord>('/api/diagnostics/dns-check', payload),
  },

  diagnostics: {
    doctor: () => apiClient.get<JsonRecord>('/api/diagnostics/doctor'),
    fixesCatalog: () => apiClient.get<JsonRecord>('/api/diagnostics/fixes-catalog'),
    doctorFix: (payload: JsonRecord) =>
      apiClient.post<JsonRecord>('/api/diagnostics/doctor/fix', payload),
    /* @tachyon-full-only:start */
    aiDoctor: (payload: JsonRecord) =>
      apiClient.post<JsonRecord>('/api/diagnostics/ai-doctor', payload),
    aiDoctorLast: () => apiClient.get<JsonRecord>('/api/diagnostics/ai-doctor/last'),
    aiChat: (payload: {
      message: string;
      history?: Array<{ role: 'user' | 'assistant'; content: string }>;
    }) => apiClient.post<JsonRecord>('/api/diagnostics/ai-chat', payload),
    /* @tachyon-full-only:end */
    quickFix: (payload: JsonRecord) =>
      apiClient.post<JsonRecord>('/api/diagnostics/quick-fix', payload),
    globalCheck: (masked = true) =>
      apiClient.get<JsonRecord>(`/api/diagnostics/global-check${qs({ masked: masked ? 1 : 0 })}`),
    nftCheck: () => apiClient.get<JsonRecord>('/api/diagnostics/nft-check'),
    inboundsCheck: () => apiClient.get<JsonRecord>('/api/diagnostics/inbounds-check'),
    dnsAvailable: () => apiClient.get<JsonRecord>('/api/diagnostics/dns-available'),
    coreCheck: () => apiClient.get<JsonRecord>('/api/diagnostics/core-check'),
    proxyCheck: () => apiClient.get<JsonRecord>('/api/diagnostics/proxy-check'),
    stabilityReport: () => apiClient.get<JsonRecord>('/api/diagnostics/stability-report'),
    stabilityStatus: () => apiClient.get<JsonRecord>('/api/diagnostics/stability-status'),
    serverStats: () => apiClient.get<JsonRecord>('/api/diagnostics/server-stats'),
    serverProbe: (payload: { target?: string; server?: string; id?: string; tag?: string }) =>
      apiClient.post<JsonRecord>('/api/diagnostics/server-probe', payload),
    serverProbeAll: () => apiClient.post<JsonRecord>('/api/diagnostics/server-probe-all', {}),
    resetServerStats: () => apiClient.post<ApiOkResponse>('/api/diagnostics/server-stats/reset', {}),
    serviceCheckTargets: (all = false) =>
      apiClient.post<JsonRecord[]>('/api/diagnostics/service-check/targets', { all }),
    serviceCheckDomain: (payload: {
      domain: string;
      section?: string;
      route_type?: string;
      expected_route?: string;
    }) => apiClient.post<JsonRecord[]>('/api/diagnostics/service-check/domain', payload),
    leakCheckStart: (payload?: { plus?: boolean }) =>
      apiClient.post<JsonRecord>('/api/diagnostics/leak-check/start', payload ?? {}),
    leakCheckStatus: (jobId?: string) =>
      apiClient.get<JsonRecord>(
        `/api/diagnostics/leak-check/status${qs(jobId ? { job_id: jobId } : undefined)}`,
      ),
    coreHealth: () => apiClient.get<JsonRecord>('/api/diagnostics/core-health'),
    serviceHealth: () => apiClient.get<JsonRecord>('/api/diagnostics/service-health'),
    anomalies: () => apiClient.get<JsonRecord>('/api/diagnostics/anomalies'),
    addresses: () => apiClient.get<JsonRecord>('/api/diagnostics/addresses'),
    clearAddresses: () => apiClient.post<ApiOkResponse>('/api/diagnostics/addresses/clear'),
    addressCheck: (payload: JsonRecord) =>
      apiClient.post<JsonRecord>('/api/diagnostics/address-check', payload),
    ipCheck: () => apiClient.get<JsonRecord>('/api/diagnostics/ip-check'),
    netTool: (payload: JsonRecord) =>
      apiClient.post<JsonRecord>('/api/diagnostics/net-tool', payload),
    speedtestStart: (payload?: JsonRecord) =>
      apiClient.post<JsonRecord>('/api/diagnostics/speedtest/start', payload ?? {}),
    speedtestStatus: () => apiClient.get<JsonRecord>('/api/diagnostics/speedtest/status'),
    speedtestCancel: () => apiClient.post<ApiOkResponse>('/api/diagnostics/speedtest/cancel'),
    mtuScan: (payload?: JsonRecord) =>
      apiClient.post<JsonRecord>('/api/diagnostics/mtu-scan', payload ?? {}),
    routeExplain: (payload: JsonRecord) =>
      apiClient.post<JsonRecord>('/api/diagnostics/route-explain', payload),
    deviceTrace: (params?: Record<string, string>) =>
      apiClient.get<JsonRecord>(`/api/diagnostics/device-trace${qs(params)}`),
    desyncDomains: () => apiClient.get<JsonRecord>('/api/diagnostics/desync/domains'),
    saveDesyncDomain: (payload: JsonRecord) =>
      apiClient.post<ApiOkResponse>('/api/diagnostics/desync/domains', payload),
    deleteDesyncDomain: (params?: Record<string, string>) =>
      apiClient.delete<ApiOkResponse>(`/api/diagnostics/desync/domains${qs(params)}`),
    desyncDiagnose: (payload: JsonRecord) =>
      apiClient.post<JsonRecord>('/api/diagnostics/desync/diagnose', payload),
    desyncProbe: (payload: JsonRecord) =>
      apiClient.post<JsonRecord>('/api/diagnostics/desync/probe', payload),
    desyncCalibrateTtl: (payload: JsonRecord) =>
      apiClient.post<JsonRecord>('/api/diagnostics/desync/calibrate-ttl', payload),
    desyncScoreboard: () => apiClient.get<JsonRecord>('/api/diagnostics/desync/scoreboard'),
    desyncCheckpointStatus: () => apiClient.get<JsonRecord>('/api/desync/checkpoint/status'),
    desyncCheckpointSave: (payload?: JsonRecord) =>
      apiClient.post<JsonRecord>('/api/desync/checkpoint/save', payload ?? {}),
    flight: () => apiClient.get<JsonRecord>('/api/diagnostics/flight'),
    clearFlight: () => apiClient.post<ApiOkResponse>('/api/diagnostics/flight/clear'),
    flightFailures: () => apiClient.get<JsonRecord>('/api/diagnostics/flight-failures'),
    blackbox: () => apiClient.get<JsonRecord>('/api/diagnostics/blackbox'),
    blackboxCapture: (payload?: JsonRecord) =>
      apiClient.post<JsonRecord>('/api/diagnostics/blackbox/capture', payload ?? {}),
    blackboxItem: (id: string) =>
      apiClient.get<JsonRecord>(`/api/diagnostics/blackbox/${encodeURIComponent(id)}`),
    incidents: () => apiClient.get<JsonRecord>('/api/diagnostics/incidents'),
    selfHealStatus: () => apiClient.get<JsonRecord>('/api/diagnostics/self-heal/status'),
    selfHealResetBackoff: () =>
      apiClient.post<ApiOkResponse>('/api/diagnostics/self-heal/reset-backoff'),
    watchdogAction: (action: 'start' | 'stop' | 'reset_backoff') =>
      apiClient.post<ApiOkResponse>('/api/watchdog/action', { action }),
    remediationExecute: (payload: {
      steps: Array<{ fix_id?: string; patch?: Record<string, unknown> }>;
      dry_run?: boolean;
      confirm_high_risk?: boolean;
    }) => apiClient.post<JsonRecord>('/api/diagnostics/remediation/execute', payload),
    configPlan: () => apiClient.get<JsonRecord>('/api/diagnostics/config-plan'),
    previewSectionReorder: (moves: Array<{ from: string; to: string }>) =>
      apiClient.post<JsonRecord>('/api/diagnostics/preview-section-reorder', { moves }),
    supportBundle: () => apiClient.get<JsonRecord>('/api/diagnostics/support-bundle'),
    bugreport: () => apiClient.getText('/api/diagnostics/bugreport'),
    knownGood: () => apiClient.get<JsonRecord>('/api/diagnostics/known-good'),
    promoteKnownGood: () => apiClient.post<ApiOkResponse>('/api/diagnostics/known-good/promote'),
    rollbackKnownGood: () => apiClient.post<ApiOkResponse>('/api/diagnostics/known-good/rollback'),
    failover: () => apiClient.get<JsonRecord>('/api/diagnostics/failover'),
    failoverRestore: () => apiClient.post<ApiOkResponse>('/api/diagnostics/failover-restore'),
    probeTls: (payload: JsonRecord) =>
      apiClient.post<JsonRecord>('/api/diagnostics/probe-tls', payload),
    /* @tachyon-full-only:start */
    fuzzer: (payload: JsonRecord) =>
      apiClient.post<JsonRecord>('/api/diagnostics/fuzzer', payload),
    /* @tachyon-full-only:end */
    sniScan: (payload: JsonRecord) =>
      apiClient.post<JsonRecord>('/api/diagnostics/sni-scan', payload),
    unlockProbe: (payload: JsonRecord) =>
      apiClient.post<JsonRecord>('/api/diagnostics/unlock-probe', payload),
    leakCheck: () => apiClient.get<JsonRecord>('/api/diagnostics/leak-check'),
    urltest: (payload: JsonRecord) =>
      apiClient.post<JsonRecord>('/api/diagnostics/urltest', payload),
    uplinkCache: () => apiClient.get<JsonRecord>('/api/uplink-cache'),
    reconcileUplinkCache: () => apiClient.post<ApiOkResponse>('/api/uplink-cache/reconcile'),
    recoveryBundle: (includeSecrets = false, categories?: string[]) =>
      apiClient.get<JsonRecord>(
        `/api/recovery/bundle${qs({
          ...(includeSecrets ? { include_secrets: 1 } : {}),
          ...(categories?.length ? { categories: categories.join(',') } : {}),
        })}`,
      ),
    saveRecoveryBundle: (payload: {
      include_secrets?: boolean;
      save_path?: string;
      categories?: string[];
    }) => apiClient.post<JsonRecord>('/api/recovery/bundle', payload),
    verifyRecovery: (payload: JsonRecord) =>
      apiClient.post<JsonRecord>('/api/recovery/verify', payload),
    restoreRecovery: (payload: {
      raw?: string;
      path?: string;
      categories?: string[];
      mode?: 'replace' | 'merge';
    }) => apiClient.post<JsonRecord>('/api/recovery/restore', payload),
    ticketExport: () => apiClient.get<JsonRecord>('/api/ticket/export'),
    ticketImport: (payload: JsonRecord) =>
      apiClient.post<JsonRecord>('/api/ticket/import', payload),
  },

  monitoring: {
    telemetry: () => apiClient.get<JsonRecord>('/api/telemetry'),
    logs: (params?: Record<string, string | number>) =>
      apiClient.get<JsonRecord>(`/api/agent/v1/logs${qs(params)}`),
    health: () => apiClient.get<JsonRecord>('/api/agent/v1/health'),
    snapshot: () => apiClient.get<JsonRecord>('/api/agent/v1/snapshot'),
    jobs: () => apiClient.get<JsonRecord>('/api/jobs'),
  },

  /* @tachyon-full-only:start */
  fuzzer: {
    strategies: (params?: { mode?: string; engine?: string; target?: string }) =>
      apiClient.get<JsonRecord>(`/api/fuzzer/strategies${qs(params)}`),
    start: (payload?: JsonRecord) => apiClient.post<JsonRecord>('/api/fuzzer/start', payload ?? {}),
    status: () => apiClient.get<JsonRecord>('/api/fuzzer/status'),
    stop: () => apiClient.post<ApiOkResponse>('/api/fuzzer/stop', {}),
    deviceProfiles: () => apiClient.get<JsonRecord>('/api/fuzzer/device-profiles'),
    applyDevice: (payload: JsonRecord) =>
      apiClient.post<ApiOkResponse>('/api/fuzzer/apply-device', payload),
    apply: (payload: JsonRecord) => apiClient.post<ApiOkResponse>('/api/fuzzer/apply', payload),
    autoApply: (payload?: JsonRecord) =>
      apiClient.post<ApiOkResponse>('/api/fuzzer/auto-apply', payload ?? {}),
    aiSynthesize: (payload?: JsonRecord) =>
      apiClient.post<JsonRecord>('/api/fuzzer/ai-synthesize', payload ?? {}),
    patterns: () => apiClient.get<JsonRecord>('/api/fuzzer/patterns'),
    savePatterns: (payload: JsonRecord) =>
      apiClient.post<ApiOkResponse>('/api/fuzzer/patterns', payload),
    resetPatterns: () => apiClient.post<ApiOkResponse>('/api/fuzzer/patterns/reset', {}),
    detectDpi: (payload?: { target?: string; custom_url?: string }) =>
      apiClient.post<JsonRecord>('/api/fuzzer/detect-dpi', payload ?? {}),
    history: () => apiClient.get<JsonRecord>('/api/fuzzer/history'),
    clearHistory: () => apiClient.post<ApiOkResponse>('/api/fuzzer/history/clear', {}),
    inspectStart: (payload?: JsonRecord) =>
      apiClient.post<JsonRecord>('/api/fuzzer/inspect/start', payload ?? {}),
    inspectStatus: () => apiClient.get<JsonRecord>('/api/fuzzer/inspect/status'),
    inspectStop: () => apiClient.post<ApiOkResponse>('/api/fuzzer/inspect/stop', {}),
  },
  /* @tachyon-full-only:end */

  updates: {
    check: () => apiClient.get<JsonRecord>('/api/updates/check'),
    status: () => apiClient.get<JsonRecord>('/api/updates/status'),
    safeUpdateStatus: () => apiClient.get<JsonRecord>('/api/updates/safe-update/status'),
    safeUpdateConfirm: () => apiClient.post<ApiOkResponse>('/api/updates/safe-update/confirm'),
    safeUpdateRollback: () => apiClient.post<ApiOkResponse>('/api/updates/safe-update/rollback'),
    editionPreflight: (target: 'full' | 'light', withCore = false) =>
      apiClient.post<JsonRecord>('/api/updates/edition/preflight', {
        target,
        with_core: withCore,
      }),
    switchEdition: (target: 'full' | 'light', withCore = false) =>
      apiClient.post<JsonRecord>('/api/updates/edition/switch', {
        target,
        with_core: withCore,
      }),
    updateLists: (payload?: JsonRecord) =>
      apiClient.post<JsonRecord>('/api/updates/lists', payload ?? {}),
    run: (payload?: JsonRecord) => apiClient.post<JsonRecord>('/api/updates/run', payload ?? {}),
    releases: () => apiClient.get<JsonRecord>('/api/releases'),
  },

  components: {
    status: () => apiClient.get<JsonRecord>('/api/components/status'),
    action: (payload: JsonRecord) =>
      apiClient.post<JsonRecord>('/api/components/action', payload),
    releases: (params?: { component?: string; count?: number; page?: number }) =>
      apiClient.get<JsonRecord[]>(`/api/components/releases${qs(params)}`),
    compare: (params: { component: string; base: string; head: string }) =>
      apiClient.get<JsonRecord>(`/api/components/compare${qs(params)}`),
    installVersion: (payload: { component: string; tag: string }) =>
      apiClient.post<JsonRecord>('/api/components/install-version', payload),
    jobStatus: (jobId: string) =>
      apiClient.get<JsonRecord>(`/api/components/jobs/status${qs({ job_id: jobId })}`),
    jobLog: (jobId: string, offset = 0) =>
      apiClient.get<JsonRecord>(`/api/components/jobs/log${qs({ job_id: jobId, offset })}`),
  },

  /* @tachyon-full-only:start */
  telegram: {
    status: () => apiClient.get<JsonRecord>('/api/telegram/status'),
    save: (payload: JsonRecord) => apiClient.post<ApiOkResponse>('/api/telegram/save', payload),
    test: (payload?: JsonRecord) =>
      apiClient.post<JsonRecord>('/api/telegram/test', payload ?? {}),
    diagnose: () => apiClient.get<JsonRecord>('/api/telegram/diagnose'),
    action: (action: 'start' | 'stop' | 'restart') =>
      apiClient.post<ApiOkResponse>('/api/telegram/action', { action }),
  },

  stream: {
    status: () => apiClient.get<JsonRecord>('/api/stream/status'),
    action: (payload: JsonRecord) => apiClient.post<ApiOkResponse>('/api/stream/action', payload),
    settings: () => apiClient.get<JsonRecord>('/api/stream/settings'),
    saveSettings: (payload: JsonRecord) =>
      apiClient.post<ApiOkResponse>('/api/stream/settings', payload),
  },

  tvSkip: {
    status: () => apiClient.get<JsonRecord>('/api/tv-skip/status'),
    action: (payload: JsonRecord) => apiClient.post<ApiOkResponse>('/api/tv-skip/action', payload),
    saveSettings: (payload: JsonRecord) =>
      apiClient.post<ApiOkResponse>('/api/tv-skip/settings', payload),
    discover: () => apiClient.get<JsonRecord>('/api/tv-skip/discover'),
    pair: (payload: JsonRecord) => apiClient.post<JsonRecord>('/api/tv-skip/pair', payload),
    toggleDevice: (payload: JsonRecord) =>
      apiClient.post<ApiOkResponse>('/api/tv-skip/devices/toggle', payload),
    deleteDevice: (payload: JsonRecord) =>
      apiClient.post<ApiOkResponse>('/api/tv-skip/devices/delete', payload),
  },

  smartDetect: {
    status: () => apiClient.get<JsonRecord>('/api/smart-detect/status'),
    probe: (payload: JsonRecord) =>
      apiClient.post<JsonRecord>('/api/smart-detect/probe', payload),
    remove: (payload: JsonRecord) =>
      apiClient.post<ApiOkResponse>('/api/smart-detect/remove', payload),
  },

  warpAuto: {
    status: (id?: string) =>
      apiClient.get<JsonRecord>(`/api/warp-auto/status${qs(id ? { id } : undefined)}`),
    scan: (payload?: JsonRecord) =>
      apiClient.post<JsonRecord>('/api/warp-auto/scan', payload ?? {}),
    cancel: (id?: string) =>
      apiClient.post<ApiOkResponse>('/api/warp-auto/cancel', id ? { id } : {}),
    reset: (id?: string) =>
      apiClient.post<ApiOkResponse>('/api/warp-auto/reset', id ? { id } : {}),
    pin: (payload: JsonRecord) => apiClient.post<ApiOkResponse>('/api/warp-auto/pin', payload),
    services: (refresh?: boolean) =>
      apiClient.get<JsonRecord>(
        `/api/warp-auto/services${qs(refresh ? { refresh: true } : undefined)}`,
      ),
    deploy: (payload: JsonRecord) =>
      apiClient.post<JsonRecord>('/api/warp-auto/deploy', payload),
    exportConfig: (id?: string) =>
      apiClient.get<JsonRecord>(`/api/warp-auto/export${qs(id ? { id } : undefined)}`),
  },
  /* @tachyon-full-only:end */

  wizard: {
    preview: (payload: JsonRecord) => apiClient.post<JsonRecord>('/api/wizard/preview', payload),
    apply: (payload: JsonRecord) => apiClient.post<ApiOkResponse>('/api/wizard/apply', payload),
    importLegacy: (payload: JsonRecord) =>
      apiClient.post<JsonRecord>('/api/system/import-legacy', payload),
  },

  history: {
    list: () => apiClient.get<JsonRecord>('/api/config/history'),
    rollback: (revisionId: string, mode: 'before' | 'after' = 'before', target?: 'lkg') =>
      apiClient.post<ApiOkResponse>(
        '/api/config/history/rollback',
        target === 'lkg' ? { target: 'lkg' } : { id: revisionId, mode },
      ),
    resetSettings: () => apiClient.post<ApiOkResponse>('/api/settings/reset'),
    backup: () => apiClient.get<JsonRecord>('/api/backup'),
    restore: (payload: JsonRecord) => apiClient.post<ApiOkResponse>('/api/restore', payload),
  },

  snapshots: {
    list: () => apiClient.get<JsonRecord>('/api/snapshots'),
    save: (payload: JsonRecord) => apiClient.post<JsonRecord>('/api/snapshots/save', payload),
    diff: (payload: JsonRecord) => apiClient.post<JsonRecord>('/api/snapshots/diff', payload),
    restore: (payload: JsonRecord) =>
      apiClient.post<ApiOkResponse>('/api/snapshots/restore', payload),
    delete: (payload: JsonRecord) =>
      apiClient.post<ApiOkResponse>('/api/snapshots/delete', payload),
    exportSnapshot: (payload: JsonRecord) =>
      apiClient.post<JsonRecord>('/api/snapshots/export', payload),
    importSnapshot: (payload: JsonRecord) =>
      apiClient.post<JsonRecord>('/api/snapshots/import', payload),
  },

  routingProfiles: {
    list: () => apiClient.get<JsonRecord>('/api/routing-profiles'),
    save: (payload: JsonRecord) =>
      apiClient.post<ApiOkResponse>('/api/routing-profiles/save', payload),
    activate: (payload: JsonRecord) =>
      apiClient.post<ApiOkResponse>('/api/routing-profiles/activate', payload),
    mwan3Hook: (payload?: JsonRecord) =>
      apiClient.post<JsonRecord>('/api/routing-profiles/mwan3-hook', payload ?? {}),
    mwan3Event: (payload: JsonRecord) =>
      apiClient.post<ApiOkResponse>('/api/routing-profiles/mwan3-event', payload),
  },

  webrtc: {
    list: () => apiClient.get<JsonRecord>('/api/webrtc/stun-exceptions'),
    status: () => apiClient.get<JsonRecord>('/api/webrtc/stun-exceptions/status'),
    save: (payload: JsonRecord) =>
      apiClient.post<ApiOkResponse>('/api/webrtc/stun-exceptions', payload),
    refreshDerp: () =>
      apiClient.post<ApiOkResponse>('/api/webrtc/stun-exceptions/refresh-derp'),
  },

  tailscale: {
    status: () => apiClient.get<JsonRecord>('/api/tailscale'),
    ping: (payload: JsonRecord) => apiClient.post<JsonRecord>('/api/tailscale/ping', payload),
  },

  keenetic: {
    policies: () => apiClient.get<JsonRecord>('/api/keenetic/policies'),
    rciTokenStatus: () => apiClient.get<JsonRecord>('/api/keenetic/rci-token'),
    saveRciToken: (payload: { token?: string; remove?: boolean }) =>
      apiClient.post<ApiOkResponse>('/api/keenetic/rci-token', payload),
  },

  prefs: {
    save: (patch: UiPrefs) => apiClient.post<ApiOkResponse>('/api/ui/prefs', patch),
  },

  secrets: {
    save: (payload: SecretsPayload) =>
      apiClient.post<SecretsResponse>('/api/settings/secrets', payload),
  },

  config: {
    applyBatch: (payload: ApplyBatchPayload) =>
      apiClient.post<ApplyBatchResponse>('/api/config/apply-batch', payload),
    saveSettings: (payload: JsonRecord) =>
      apiClient.post<ApiOkResponse>('/api/settings/save', payload),
    getYaml: () =>
      apiClient.get<{ ok?: boolean; path?: string; yaml?: string }>('/api/config/yaml'),
    validateYaml: (yaml: string) =>
      apiClient.post<JsonRecord>('/api/config/yaml/validate', { yaml }),
    putYaml: (yaml: string) => apiClient.put<ApiOkResponse>('/api/config/yaml', { yaml }),
  },

  rulesets: {
    preview: (payload: RulesetPreviewRequest) =>
      apiClient.post<JsonRecord>('/api/rulesets/preview', payload),
  },

  runtime: {
    sectionState: () =>
      apiClient.get<RuntimeSectionStateResponse>('/api/runtime/section-state'),
  },

  extensions: {
    prepareUserscript: (payload?: { rotate_token?: boolean }) =>
      apiClient.post<JsonRecord>('/api/extensions/userscript/prepare', payload ?? {}),
  },
};
