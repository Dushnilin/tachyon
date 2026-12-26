// @ts-nocheck
/* eslint-disable */
import { executeShellCommand } from '../../helpers';
import type {
  RoutingProfile,
  RoutingProfilesOverview,
} from '../helpers/routingProfiles';
import { Tachyon } from '../types';

async function fetchPanelJson<T>(
  url: string,
  init?: RequestInit,
): Promise<{ ok: boolean; status: number; data: T | null; rawText?: string }> {
  if (typeof fetch !== 'function') {
    return { ok: false, status: 0, data: null };
  }
  try {
    const res = await fetch(url, {
      credentials: 'same-origin',
      ...init,
    });
    const text = await res.text();
    let parsed: T | null = null;
    if (text.trim().startsWith('{') || text.trim().startsWith('[')) {
      try {
        parsed = JSON.parse(text) as T;
      } catch {
        parsed = null;
      }
    }
    return { ok: res.ok, status: res.status, data: parsed, rawText: text };
  } catch {
    return { ok: false, status: 0, data: null };
  }
}

async function callClashShellAction<T>(
  args: string[],
  timeout = 10000,
): Promise<Tachyon.MethodResponse<T>> {
  const response = await executeShellCommand({
    command: '/usr/bin/tachyon',
    args: [Tachyon.AvailableMethods.CLASH_API, ...args],
    timeout,
  });
  if ((response.code ?? 0) !== 0 && !response.stdout?.trim()) {
    return {
      success: false,
      error: response.stderr || 'Clash API call failed',
    };
  }
  const stdout = String(response.stdout || '').trim();
  if (stdout) {
    try {
      const parsed = JSON.parse(stdout) as T & {
        success?: boolean;
        error?: string;
      };
      if (parsed && typeof parsed === 'object' && parsed.success === false) {
        return {
          success: false,
          error: parsed.error || response.stderr || 'Clash API error',
        };
      }
      return { success: true, data: parsed };
    } catch {
      return { success: true, data: stdout as unknown as T };
    }
  }
  return { success: true, data: undefined as unknown as T };
}

export async function fetchCoreReloadPlan(
  configJson?: string,
): Promise<Tachyon.MethodResponse<Tachyon.CoreReloadPlanResult>> {
  const http = await fetchPanelJson<Tachyon.CoreReloadPlanResult>(
    '/api/core/reload-plan',
    {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: configJson ? JSON.stringify({ config: configJson }) : '{}',
    },
  );
  if (http.ok && http.data) {
    return { success: true, data: http.data };
  }
  return callClashShellAction<Tachyon.CoreReloadPlanResult>(['reload_plan']);
}

export async function fetchClashConfigs(): Promise<
  Tachyon.MethodResponse<Tachyon.ClashConfigsResult>
> {
  const http =
    await fetchPanelJson<Tachyon.ClashConfigsResult>('/api/core/mode');
  if (http.ok && http.data) {
    return { success: true, data: http.data };
  }
  return callClashShellAction<Tachyon.ClashConfigsResult>(['get_configs']);
}

export async function patchClashMode(
  mode: string,
): Promise<Tachyon.MethodResponse<Tachyon.ClashConfigsResult>> {
  const cleanMode = mode.trim();
  if (!cleanMode) {
    return { success: false, error: 'Mode is required' };
  }
  const http = await fetchPanelJson<Tachyon.ClashConfigsResult>(
    '/api/core/mode',
    {
      method: 'PATCH',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ mode: cleanMode }),
    },
  );
  if (http.ok && http.data) {
    return { success: true, data: http.data };
  }
  return callClashShellAction<Tachyon.ClashConfigsResult>([
    'set_mode',
    cleanMode,
  ]);
}

export async function fetchCoreProxyLink(
  name: string,
): Promise<Tachyon.MethodResponse<{ link?: string; uri?: string }>> {
  const clean = name.trim();
  if (!clean) {
    return { success: false, error: 'Proxy name is required' };
  }
  const http = await fetchPanelJson<{ link?: string; uri?: string }>(
    `/api/proxies/link?name=${encodeURIComponent(clean)}`,
  );
  if (http.ok && http.data && (http.data.link || http.data.uri)) {
    return { success: true, data: http.data };
  }
  return callClashShellAction<{ link?: string; uri?: string }>([
    'get_proxy_link',
    clean,
  ]);
}

export async function fetchCoreMetrics(): Promise<
  Tachyon.MethodResponse<{ metrics: string }>
> {
  const http = await fetchPanelJson<{ metrics?: string } | string>(
    '/api/core/metrics',
  );
  if (http.ok) {
    const metrics =
      typeof http.data === 'object' &&
      http.data &&
      typeof http.data.metrics === 'string'
        ? http.data.metrics
        : http.rawText || '';
    if (metrics) {
      return { success: true, data: { metrics } };
    }
  }
  const shellRes = await callClashShellAction<{ metrics?: string } | string>([
    'get_metrics',
  ]);
  if (!shellRes.success) return shellRes;
  const raw =
    typeof shellRes.data === 'string'
      ? shellRes.data
      : shellRes.data && typeof shellRes.data.metrics === 'string'
        ? shellRes.data.metrics
        : JSON.stringify(shellRes.data ?? '');
  return { success: true, data: { metrics: raw } };
}

export async function pingTailscalePeerHost(params: {
  address: string;
  endpoint?: string;
  timeoutMs?: number;
}): Promise<Tachyon.MethodResponse<Tachyon.TailscalePingResult>> {
  const addr = params.address.trim();
  if (!addr) {
    return { success: false, error: 'Peer address is required' };
  }
  const timeoutMs = params.timeoutMs ?? 3000;
  const qs = new URLSearchParams({
    address: addr,
    timeout: String(timeoutMs),
  });
  if (params.endpoint?.trim()) {
    qs.set('endpoint', params.endpoint.trim());
  }
  const http = await fetchPanelJson<Tachyon.TailscalePingResult>(
    `/api/tailscale/ping?${qs.toString()}`,
  );
  if (http.ok && http.data) {
    return { success: true, data: http.data };
  }
  return callClashShellAction<Tachyon.TailscalePingResult>(
    ['tailscale_ping', addr, params.endpoint?.trim() || '', String(timeoutMs)],
    timeoutMs + 5000,
  );
}

export async function runCoreProbeTls(params: {
  target: string;
  ip?: string;
  sni?: string;
  port?: number;
  fingerprint?: string;
  httpGet?: string;
  routingMark?: string;
  timeoutMs?: number;
}): Promise<Tachyon.MethodResponse<Tachyon.ProbeTlsResult>> {
  const cleanTarget = params.target.trim();
  if (!cleanTarget) {
    return { success: false, error: 'Target host is required' };
  }
  const body = {
    target: cleanTarget,
    ip: params.ip?.trim() || undefined,
    sni: params.sni?.trim() || undefined,
    port: params.port || undefined,
    fingerprint: params.fingerprint?.trim() || undefined,
    http_get: params.httpGet?.trim() || undefined,
    routing_mark: params.routingMark?.trim() || undefined,
    timeout_ms: params.timeoutMs || undefined,
  };
  const http = await fetchPanelJson<Tachyon.ProbeTlsResult>(
    '/api/diagnostics/probe-tls',
    {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(body),
    },
  );
  if (http.ok && http.data) {
    return { success: true, data: http.data };
  }
  if (http.data?.error) {
    return { success: false, error: String(http.data.error) };
  }
  const response = await executeShellCommand({
    command: '/usr/bin/tachyon',
    args: ['probe_tls', JSON.stringify(body)],
    timeout: 30000,
  });
  const stdout = String(response.stdout || '').trim();
  if (stdout) {
    try {
      const parsed = JSON.parse(stdout) as Tachyon.ProbeTlsResult;
      if (parsed && parsed.ok !== false) {
        return { success: true, data: parsed };
      }
      return {
        success: false,
        error: String(parsed?.error || response.stderr || 'probe-tls failed'),
      };
    } catch {
      // fall through
    }
  }
  return {
    success: false,
    error: response.stderr || 'probe-tls failed',
  };
}

export async function runSubscriptionBenchmark(params: {
  source?: string;
  url?: string;
  probeUrl?: string;
  rounds?: number;
  timeoutMs?: number;
  concurrency?: number;
  top?: number;
}): Promise<Tachyon.MethodResponse<Tachyon.SubscriptionBenchmarkResult>> {
  const sourceOrUrl = (params.source || params.url || '').trim();
  if (!sourceOrUrl) {
    return { success: false, error: 'Subscription source or URL is required' };
  }
  const payload = {
    source: params.source?.trim() || undefined,
    url: params.url?.trim() || undefined,
    probe_url: params.probeUrl?.trim() || undefined,
    rounds: params.rounds || undefined,
    timeout_ms: params.timeoutMs || undefined,
    concurrency: params.concurrency || undefined,
    top: params.top || undefined,
  };
  const http = await fetchPanelJson<Tachyon.SubscriptionBenchmarkResult>(
    '/api/sources/benchmark',
    {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(payload),
    },
  );
  if (http.ok && http.data) {
    return { success: true, data: http.data };
  }
  if (http.data?.error) {
    return { success: false, error: String(http.data.error) };
  }
  const response = await executeShellCommand({
    command: '/usr/bin/tachyon',
    args: ['subscription_benchmark', JSON.stringify(payload)],
    timeout: 90000,
  });
  const stdout = String(response.stdout || '').trim();
  if (stdout) {
    try {
      const parsed = JSON.parse(stdout) as Tachyon.SubscriptionBenchmarkResult;
      if (parsed && parsed.ok !== false) {
        return { success: true, data: parsed };
      }
      return {
        success: false,
        error: String(
          parsed?.error || response.stderr || 'Subscription benchmark failed',
        ),
      };
    } catch {
      // fall through
    }
  }
  return {
    success: false,
    error: response.stderr || 'Subscription benchmark failed',
  };
}

export async function fetchRoutingProfiles(): Promise<
  Tachyon.MethodResponse<RoutingProfilesOverview>
> {
  const http = await fetchPanelJson<
    RoutingProfilesOverview & { error?: string }
  >('/api/routing-profiles');
  if (http.ok && http.data) {
    return { success: true, data: http.data };
  }
  return {
    success: false,
    error: http.data?.error || 'Failed to load routing profiles',
  };
}

export async function saveRoutingProfiles(
  profiles: RoutingProfile[],
  mode?: 'auto' | 'manual',
): Promise<Tachyon.MethodResponse<RoutingProfilesOverview>> {
  const http = await fetchPanelJson<
    RoutingProfilesOverview & { error?: string }
  >('/api/routing-profiles/save', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({
      profiles,
      ...(mode ? { mode } : {}),
    }),
  });
  if (http.ok && http.data && http.data.ok !== false) {
    return { success: true, data: http.data };
  }
  return {
    success: false,
    error: http.data?.error || 'Failed to save routing profiles',
  };
}

export async function activateRoutingProfile(
  profile: string,
): Promise<Tachyon.MethodResponse<RoutingProfilesOverview>> {
  const http = await fetchPanelJson<
    RoutingProfilesOverview & { error?: string }
  >('/api/routing-profiles/activate', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ profile }),
  });
  if (http.ok && http.data && http.data.ok !== false) {
    return { success: true, data: http.data };
  }
  return {
    success: false,
    error: http.data?.error || 'Failed to activate routing profile',
  };
}

export async function setMwan3ProfileHook(
  enabled: boolean,
): Promise<Tachyon.MethodResponse<RoutingProfilesOverview>> {
  const http = await fetchPanelJson<
    RoutingProfilesOverview & { error?: string }
  >('/api/routing-profiles/mwan3-hook', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ enabled }),
  });
  if (http.ok && http.data && http.data.ok !== false) {
    return { success: true, data: http.data };
  }
  return {
    success: false,
    error: http.data?.error || 'Failed to update mwan3 hook',
  };
}
