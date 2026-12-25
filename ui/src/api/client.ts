import { signal } from '@preact/signals';
import type {
  AmneziaInspectResponse,
  AmneziaSyncResponse,
  BalancerItem,
  CoreActionResponse,
  OutboundSource,
  RoutingSection,
  SourceRefreshResponse,
  StoreData,
  TrafficCondition,
} from './types';

export type AuthStatus = 'loading' | 'authenticated' | 'unauthenticated';
export type AuthMode = 'password' | 'userpass';

export interface AuthStatusResponse {
  auth_enabled?: boolean;
  authenticated?: boolean;
  mode?: string;
  auth_mode?: string;
  username?: string;
}

export interface BootstrapResponse {
  version?: string;
  tachyon_version?: string;
  core_version?: string;
  edition?: string;
  lang?: string;
  uptime_secs?: number;
  core_running?: boolean;
  sections_count?: number;
  sources_count?: number;
  tachyon_update_available?: boolean | number;
  tachyon_latest_version?: string;
  core_update_available?: boolean | number;
  core_latest_version?: string;
  settings?: Record<string, unknown>;
  routing_sections?: unknown[];
  outbound_sources?: unknown[];
  [key: string]: unknown;
}

export class ApiError extends Error {
  readonly status: number;
  readonly body: unknown;

  constructor(message: string, status: number, body: unknown = null) {
    super(message);
    this.name = 'ApiError';
    this.status = status;
    this.body = body;
  }
}

export const authStatus = signal<AuthStatus>('loading');
export const authMode = signal<AuthMode>('password');

export interface ApiFetchOptions {
  method?: 'GET' | 'POST' | 'PUT' | 'DELETE';
  body?: unknown;
  timeoutMs?: number;
  signal?: AbortSignal;
  skipAuthRedirect?: boolean;
}

function extractErrorMessage(body: unknown, status: number): string {
  if (body && typeof body === 'object') {
    const rec = body as Record<string, unknown>;
    const candidate = rec.error ?? rec.message ?? rec.detail;
    if (typeof candidate === 'string' && candidate.trim()) {
      return candidate.trim();
    }
  }
  if (typeof body === 'string' && body.trim()) {
    return body.trim();
  }
  return `HTTP ${status}`;
}

export async function apiFetch<T>(
  path: string,
  options: ApiFetchOptions = {},
): Promise<T> {
  const controller = new AbortController();
  const timeoutMs = options.timeoutMs ?? 15000;
  let timedOut = false;
  const timer = setTimeout(() => {
    timedOut = true;
    controller.abort();
  }, timeoutMs);

  const onExternalAbort = () => controller.abort();
  if (options.signal) {
    if (options.signal.aborted) {
      controller.abort();
    } else {
      options.signal.addEventListener('abort', onExternalAbort, { once: true });
    }
  }

  try {
    const headers: Record<string, string> = {
      Accept: 'application/json',
    };
    let payload: string | undefined;
    if (options.body !== undefined) {
      headers['Content-Type'] = 'application/json';
      payload = JSON.stringify(options.body);
    }
    const res = await fetch(path, {
      method: options.method ?? 'GET',
      credentials: 'same-origin',
      cache: 'no-store',
      headers,
      body: payload,
      signal: controller.signal,
    });

    if (res.status === 401 && !options.skipAuthRedirect) {
      authStatus.value = 'unauthenticated';
    }

    if (res.status === 204) {
      return undefined as T;
    }

    const rawText = await res.text();
    let parsed: unknown = null;
    if (rawText) {
      try {
        parsed = JSON.parse(rawText);
      } catch {
        parsed = rawText;
      }
    }

    if (!res.ok) {
      throw new ApiError(extractErrorMessage(parsed, res.status), res.status, parsed);
    }
    return parsed as T;
  } catch (err) {
    if (timedOut) {
      throw new ApiError(`Request timed out after ${timeoutMs}ms`, 408);
    }
    throw err;
  } finally {
    clearTimeout(timer);
    if (options.signal) {
      options.signal.removeEventListener('abort', onExternalAbort);
    }
  }
}

export async function getAuthStatus(): Promise<AuthStatusResponse> {
  const data = await apiFetch<AuthStatusResponse>('/api/auth/status', {
    skipAuthRedirect: true,
  });
  const mode = String(data.mode || data.auth_mode || 'password').toLowerCase();
  authMode.value = mode === 'userpass' ? 'userpass' : 'password';
  if (data.auth_enabled && !data.authenticated) {
    authStatus.value = 'unauthenticated';
  } else {
    authStatus.value = 'authenticated';
  }
  return data;
}

export async function login(credentials: {
  username?: string;
  password: string;
}): Promise<{ ok?: boolean; error?: string }> {
  const res = await apiFetch<{ ok?: boolean; error?: string }>('/api/login', {
    method: 'POST',
    body: credentials,
    skipAuthRedirect: true,
  });
  authStatus.value = 'authenticated';
  return res;
}

export async function logout(): Promise<void> {
  try {
    await apiFetch('/api/logout', { method: 'POST', skipAuthRedirect: true });
  } finally {
    authStatus.value = 'unauthenticated';
  }
}

export function getBootstrap(): Promise<BootstrapResponse> {
  return apiFetch<BootstrapResponse>('/api/bootstrap');
}

export function getStatus(): Promise<Record<string, unknown>> {
  return apiFetch<Record<string, unknown>>('/api/status');
}

export function getStore(): Promise<StoreData> {
  return apiFetch<StoreData>('/api/store');
}

export function coreAction(
  action: 'start' | 'stop' | 'restart' | 'reload',
): Promise<CoreActionResponse> {
  return apiFetch<CoreActionResponse>(`/api/core/${action}`, {
    method: 'POST',
    timeoutMs: 30000,
  });
}

export function saveSection(
  section: Partial<RoutingSection>,
): Promise<{ ok?: boolean; error?: string; section?: RoutingSection }> {
  return apiFetch('/api/sections/save', { method: 'POST', body: section });
}

export function deleteSection(
  id: string,
): Promise<{ ok?: boolean; error?: string }> {
  return apiFetch('/api/sections/delete', { method: 'POST', body: { id } });
}

export function reorderSection(payload: {
  id: string;
  dir?: number;
  to_index?: number;
}): Promise<{ ok?: boolean; error?: string }> {
  return apiFetch('/api/sections/reorder', { method: 'POST', body: payload });
}

export function selectSectionNode(
  section_id: string,
  tag: string,
): Promise<{ ok?: boolean; error?: string }> {
  return apiFetch('/api/sections/select-node', {
    method: 'POST',
    body: { section_id, tag },
  });
}

export function saveSource(
  source: Partial<OutboundSource>,
): Promise<{ ok?: boolean; error?: string; source?: OutboundSource }> {
  return apiFetch('/api/sources/save', { method: 'POST', body: source });
}

export function deleteSource(
  id: string,
): Promise<{ ok?: boolean; error?: string }> {
  return apiFetch('/api/sources/delete', { method: 'POST', body: { id } });
}

export function refreshSource(id: string): Promise<SourceRefreshResponse> {
  return apiFetch<SourceRefreshResponse>('/api/sources/refresh', {
    method: 'POST',
    body: { id },
    timeoutMs: 60000,
  });
}

export function inspectAmneziaPremium(payload: {
  key: string;
  source_id?: string;
  endpoint?: string;
  public_key?: string;
  fetch_account?: boolean;
}): Promise<AmneziaInspectResponse> {
  return apiFetch<AmneziaInspectResponse>(
    '/api/outbounds/amnezia-premium/inspect',
    {
      method: 'POST',
      body: payload,
      timeoutMs: 30000,
    },
  );
}

export function syncAmneziaPremium(payload: {
  source_id: string;
  protocol?: string;
  countries?: string[];
  rotate_device?: boolean;
}): Promise<AmneziaSyncResponse> {
  return apiFetch<AmneziaSyncResponse>(
    '/api/outbounds/amnezia-premium/sync',
    {
      method: 'POST',
      body: payload,
      timeoutMs: 60000,
    },
  );
}

export function saveUiPrefs(prefs: Record<string, unknown>): Promise<unknown> {
  return apiFetch('/api/ui/prefs', { method: 'POST', body: prefs });
}

export function saveSettings(
  patch: Record<string, unknown>,
): Promise<{ ok?: boolean; error?: string }> {
  return apiFetch('/api/settings/save', { method: 'POST', body: patch });
}

export function resetSettings(): Promise<{ ok?: boolean; error?: string }> {
  return apiFetch('/api/settings/reset', { method: 'POST', body: {} });
}

export function updateAuthCredentials(payload: {
  enabled?: boolean;
  mode?: string;
  username?: string;
  password?: string;
}): Promise<{ ok?: boolean; error?: string }> {
  return apiFetch('/api/auth/credentials', { method: 'POST', body: payload });
}

export function previewWizard(
  input: string,
): Promise<Record<string, unknown>> {
  return apiFetch('/api/wizard/preview', {
    method: 'POST',
    body: { input },
    timeoutMs: 30000,
  });
}

export function checkUpdates(): Promise<Record<string, unknown>> {
  return apiFetch('/api/updates/check', { timeoutMs: 30000 });
}

export function getUpdateStatus(): Promise<Record<string, unknown>> {
  return apiFetch('/api/updates/status');
}

export function runUpdate(
  target: string,
): Promise<Record<string, unknown>> {
  return apiFetch('/api/updates/run', {
    method: 'POST',
    body: { target },
    timeoutMs: 60000,
  });
}

export function updateLists(): Promise<Record<string, unknown>> {
  return apiFetch('/api/updates/lists', { method: 'POST', timeoutMs: 60000 });
}

export function componentAction(payload: {
  component: string;
  action: string;
  version?: string;
}): Promise<Record<string, unknown>> {
  return apiFetch('/api/components/action', {
    method: 'POST',
    body: payload,
    timeoutMs: 60000,
  });
}

export function getSafeUpdateStatus(): Promise<Record<string, unknown>> {
  return apiFetch('/api/updates/safe-update/status');
}

export function confirmSafeUpdate(): Promise<Record<string, unknown>> {
  return apiFetch('/api/updates/safe-update/confirm', { method: 'POST' });
}

export function rollbackSafeUpdate(): Promise<Record<string, unknown>> {
  return apiFetch('/api/updates/safe-update/rollback', { method: 'POST' });
}

export function getJobs(): Promise<{
  ok?: boolean;
  jobs?: Array<Record<string, unknown>>;
}> {
  return apiFetch('/api/jobs');
}

export function saveBalancer(
  balancer: Partial<BalancerItem>,
): Promise<{ ok?: boolean; error?: string }> {
  return apiFetch('/api/balancers/save', { method: 'POST', body: balancer });
}

export function deleteBalancer(
  id: string,
): Promise<{ ok?: boolean; error?: string }> {
  return apiFetch('/api/balancers/delete', { method: 'POST', body: { id } });
}

export function saveCondition(
  condition: Partial<TrafficCondition>,
): Promise<{ ok?: boolean; error?: string }> {
  return apiFetch('/api/conditions/save', { method: 'POST', body: condition });
}

export function deleteCondition(
  id: string,
): Promise<{ ok?: boolean; error?: string }> {
  return apiFetch('/api/conditions/delete', { method: 'POST', body: { id } });
}

export function traceCondition(
  payload: Record<string, unknown>,
): Promise<Record<string, unknown>> {
  return apiFetch('/api/conditions/trace', { method: 'POST', body: payload });
}

export function getDiscovery(): Promise<Record<string, unknown>> {
  return apiFetch('/api/discovery');
}

export function saveDeviceMeta(
  payload: Record<string, unknown>,
): Promise<{ ok?: boolean; error?: string }> {
  return apiFetch('/api/devices/meta', { method: 'POST', body: payload });
}

export function assignDevice(
  payload: Record<string, unknown>,
): Promise<{ ok?: boolean; error?: string }> {
  return apiFetch('/api/devices/assign', { method: 'POST', body: payload });
}

export function setDeviceLimit(
  payload: Record<string, unknown>,
): Promise<{ ok?: boolean; error?: string }> {
  return apiFetch('/api/devices/limit', { method: 'POST', body: payload });
}

export function wakeDevice(
  mac: string,
): Promise<{ ok?: boolean; error?: string }> {
  return apiFetch('/api/devices/wol', { method: 'POST', body: { mac } });
}

export function runDnsBenchmark(
  servers?: string[],
): Promise<Record<string, unknown>> {
  return apiFetch('/api/dns/benchmark', {
    method: 'POST',
    body: servers && servers.length > 0 ? { servers } : {},
    timeoutMs: 45000,
  });
}

export function getDnsBlockStats(
  period: '1h' | '24h' | '7d' | 'all',
): Promise<Record<string, unknown>> {
  return apiFetch(`/api/dns/block-stats?period=${encodeURIComponent(period)}`);
}

export function clearDnsBlockStats(): Promise<{ ok?: boolean }> {
  return apiFetch('/api/dns/block-stats/clear', { method: 'POST', body: {} });
}

export function getCoreConnections(): Promise<Record<string, unknown>> {
  return apiFetch('/api/core/connections');
}

export function closeConnection(id?: string): Promise<{ ok?: boolean }> {
  return apiFetch('/api/core/connections/close', {
    method: 'POST',
    body: id ? { id } : {},
  });
}

export function closeFilteredConnections(
  filter: string,
  dry_run: boolean,
): Promise<Record<string, unknown>> {
  return apiFetch('/api/core/connections/close-filtered', {
    method: 'POST',
    body: { filter, dry_run },
  });
}

// --- Full-only: Inbound Servers ---

export function saveServer(
  server: Record<string, unknown>,
): Promise<{ ok?: boolean; error?: string }> {
  return apiFetch('/api/servers/save', { method: 'POST', body: server });
}

export function deleteServer(
  id: string,
): Promise<{ ok?: boolean; error?: string }> {
  return apiFetch('/api/servers/delete', { method: 'POST', body: { id } });
}

export function autoConfigureServer(
  protocol: string,
): Promise<Record<string, unknown>> {
  return apiFetch('/api/servers/auto-configure', {
    method: 'POST',
    body: { protocol },
  });
}

export function getServerShare(
  id: string,
): Promise<{
  ok?: boolean;
  id?: string;
  label?: string;
  protocol?: string;
  uri?: string;
  wg_conf?: string;
  sub_url?: string;
}> {
  return apiFetch(`/api/servers/share?id=${encodeURIComponent(id)}`);
}

export function getServerClients(
  serverId: string,
): Promise<Record<string, unknown>> {
  return apiFetch(
    `/api/servers/clients?server_id=${encodeURIComponent(serverId)}`,
  );
}

export function saveServerClient(
  serverId: string,
  client: Record<string, unknown>,
): Promise<Record<string, unknown>> {
  return apiFetch('/api/servers/clients', {
    method: 'POST',
    body: { server_id: serverId, client },
  });
}

export function deleteServerClient(
  serverId: string,
  clientId: string,
): Promise<{ ok?: boolean; error?: string }> {
  return apiFetch('/api/servers/clients/delete', {
    method: 'POST',
    body: { server_id: serverId, client_id: clientId },
  });
}

export function toggleServerClient(
  serverId: string,
  clientId: string,
  enabled?: boolean,
): Promise<{ ok?: boolean; enabled?: boolean; error?: string }> {
  return apiFetch('/api/servers/clients/toggle', {
    method: 'POST',
    body:
      typeof enabled === 'boolean'
        ? { server_id: serverId, client_id: clientId, enabled }
        : { server_id: serverId, client_id: clientId },
  });
}

export function resetServerClientTraffic(
  serverId: string,
  clientId: string,
): Promise<{ ok?: boolean; error?: string }> {
  return apiFetch('/api/servers/clients/reset-traffic', {
    method: 'POST',
    body: { server_id: serverId, client_id: clientId },
  });
}

// --- Full-only: Parental, Schedules & Guest Mode ---

export function saveProfile(
  profile: Record<string, unknown>,
): Promise<{ ok?: boolean; error?: string }> {
  return apiFetch('/api/profiles/save', { method: 'POST', body: profile });
}

export function deleteProfile(
  id: string,
): Promise<{ ok?: boolean; error?: string }> {
  return apiFetch('/api/profiles/delete', { method: 'POST', body: { id } });
}

export function profileQuotaAction(
  id: string,
  action: 'add30' | 'pause' | 'resume' | 'reset',
): Promise<{ ok?: boolean; error?: string }> {
  return apiFetch('/api/profiles/quota', {
    method: 'POST',
    body: { id, action },
  });
}

export function saveSchedule(
  schedule: Record<string, unknown>,
): Promise<{ ok?: boolean; error?: string }> {
  return apiFetch('/api/schedules/save', { method: 'POST', body: schedule });
}

export function deleteSchedule(
  id: string,
): Promise<{ ok?: boolean; error?: string }> {
  return apiFetch('/api/schedules/delete', { method: 'POST', body: { id } });
}

export function saveGuestMode(
  guestMode: Record<string, unknown>,
): Promise<{ ok?: boolean; error?: string }> {
  return apiFetch('/api/guest-mode/save', { method: 'POST', body: guestMode });
}

// --- Full-only: Diagnostics & Config History ---

export function runDoctor(): Promise<Record<string, unknown>> {
  return apiFetch('/api/diagnostics/doctor', {
    method: 'POST',
    body: {},
    timeoutMs: 60000,
  });
}

export function applyDoctorFix(payload?: {
  allow_config?: boolean;
  fix_ids?: string[];
}): Promise<Record<string, unknown>> {
  return apiFetch('/api/diagnostics/doctor/fix', {
    method: 'POST',
    body: payload || {},
    timeoutMs: 60000,
  });
}

export function runAiDoctor(
  query?: string,
): Promise<Record<string, unknown>> {
  return apiFetch('/api/diagnostics/ai-doctor', {
    method: 'POST',
    body: query ? { query } : {},
    timeoutMs: 90000,
  });
}

export function runRouteExplain(payload: {
  domain?: string;
  ip?: string;
  source_ip?: string;
}): Promise<Record<string, unknown>> {
  return apiFetch('/api/diagnostics/route-explain', {
    method: 'POST',
    body: {
      target: payload.domain || payload.ip || '',
      source_ip: payload.source_ip || undefined,
    },
  });
}

export function runLeakCheck(): Promise<Record<string, unknown>> {
  return apiFetch('/api/diagnostics/leak-check', {
    method: 'POST',
    body: {},
    timeoutMs: 45000,
  });
}

export function runMtuScan(
  target?: string,
): Promise<Record<string, unknown>> {
  return apiFetch('/api/diagnostics/mtu-scan', {
    method: 'POST',
    body: target ? { target } : {},
    timeoutMs: 60000,
  });
}

export function runDesyncFuzzer(
  target: string,
): Promise<Record<string, unknown>> {
  return apiFetch('/api/diagnostics/fuzzer', {
    method: 'POST',
    body: { target },
    timeoutMs: 90000,
  });
}

export function runSniScan(
  domains?: string[],
): Promise<Record<string, unknown>> {
  return apiFetch('/api/diagnostics/sni-scan', {
    method: 'POST',
    body: domains && domains.length > 0 ? { domains } : {},
    timeoutMs: 60000,
  });
}

export function runUnlockProbe(): Promise<Record<string, unknown>> {
  return apiFetch('/api/diagnostics/unlock-probe', {
    method: 'POST',
    body: {},
    timeoutMs: 60000,
  });
}

export function getServiceHealth(): Promise<Record<string, unknown>> {
  return apiFetch('/api/diagnostics/service-health');
}

export function startSpeedtest(payload?: {
  size_mb?: number;
  section?: string;
  mirror?: string;
}): Promise<Record<string, unknown>> {
  return apiFetch('/api/diagnostics/speedtest/start', {
    method: 'POST',
    body: payload || {},
  });
}

export function getSpeedtestStatus(): Promise<Record<string, unknown>> {
  return apiFetch('/api/diagnostics/speedtest/status');
}

export function cancelSpeedtest(): Promise<Record<string, unknown>> {
  return apiFetch('/api/diagnostics/speedtest/cancel', {
    method: 'POST',
    body: {},
  });
}

export function getSupportBundle(): Promise<Record<string, unknown>> {
  return apiFetch('/api/diagnostics/support-bundle', { timeoutMs: 60000 });
}

export function getConfigHistory(): Promise<Record<string, unknown>> {
  return apiFetch('/api/config/history');
}

export function rollbackConfigHistory(payload: {
  target?: 'lkg';
  id?: string;
  mode?: 'before' | 'after';
}): Promise<Record<string, unknown>> {
  return apiFetch('/api/config/history/rollback', {
    method: 'POST',
    body: payload,
    timeoutMs: 45000,
  });
}

// --- Full-only: Studio services (Stream, TV Skip, WARP Auto) ---

export function getStreamStatus(): Promise<Record<string, unknown>> {
  return apiFetch('/api/stream/status');
}

export function streamAction(
  action: string,
): Promise<Record<string, unknown>> {
  return apiFetch('/api/stream/action', { method: 'POST', body: { action } });
}

export function getStreamSettings(): Promise<Record<string, unknown>> {
  return apiFetch('/api/stream/settings');
}

export function saveStreamSettings(
  payload: Record<string, unknown>,
): Promise<Record<string, unknown>> {
  return apiFetch('/api/stream/settings', { method: 'POST', body: payload });
}

export function getTvSkipStatus(): Promise<Record<string, unknown>> {
  return apiFetch('/api/tv-skip/status');
}

export function tvSkipAction(
  action: string,
): Promise<Record<string, unknown>> {
  return apiFetch('/api/tv-skip/action', { method: 'POST', body: { action } });
}

export function saveTvSkipSettings(
  payload: Record<string, unknown>,
): Promise<Record<string, unknown>> {
  return apiFetch('/api/tv-skip/settings', { method: 'POST', body: payload });
}

export function getWarpAutoStatus(
  id?: string,
): Promise<Record<string, unknown>> {
  const qs = id ? `?id=${encodeURIComponent(id)}` : '';
  return apiFetch(`/api/warp-auto/status${qs}`);
}

export function runWarpAutoScan(payload: {
  id?: string;
  force?: boolean;
  async?: boolean;
}): Promise<Record<string, unknown>> {
  return apiFetch('/api/warp-auto/scan', {
    method: 'POST',
    body: payload,
    timeoutMs: 60000,
  });
}

export function cancelWarpAutoScan(
  id?: string,
): Promise<Record<string, unknown>> {
  return apiFetch('/api/warp-auto/cancel', {
    method: 'POST',
    body: id ? { id } : {},
  });
}

export function resetWarpAuto(
  id?: string,
): Promise<Record<string, unknown>> {
  return apiFetch('/api/warp-auto/reset', {
    method: 'POST',
    body: id ? { id } : {},
  });
}
