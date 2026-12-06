import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { getCorePanelWsUrl } from '../../../helpers/getCorePanelWsUrl';
import { TachyonLogWatcher } from '../tachyonLogWatcher.service';
import {
  fetchClashConfigs,
  fetchCoreMetrics,
  fetchCoreProxyLink,
  fetchCoreReloadPlan,
  patchClashMode,
  pingTailscalePeerHost,
  runCoreProbeTls,
  runSubscriptionBenchmark,
} from '../corePanelApi.service';

interface TestGlobals {
  window?: { location?: { protocol?: string; host?: string } };
  WebSocket?: unknown;
  fetch?: unknown;
}

interface MockWsInstance {
  url: string;
  onopen: (() => void) | null;
  onmessage: ((ev: { data: string }) => void) | null;
  onerror: (() => void) | null;
  onclose: (() => void) | null;
  close: ReturnType<typeof vi.fn>;
}

describe('Chapters 1-3 FE WS & Core Panel API', () => {
  const g = globalThis as unknown as TestGlobals;
  const origWindow = g.window;
  const origWebSocket = g.WebSocket;
  const origFetch = g.fetch;

  beforeEach(() => {
    vi.restoreAllMocks();
  });

  afterEach(() => {
    TachyonLogWatcher.getInstance().stop();
    TachyonLogWatcher.getInstance().reset();
    g.window = origWindow;
    g.WebSocket = origWebSocket;
    g.fetch = origFetch;
  });

  it('builds panel WebSocket URLs across http and https hosts', () => {
    g.window = {
      location: { protocol: 'https:', host: 'router.lan:1680' },
    };
    expect(getCorePanelWsUrl('traffic')).toBe(
      'wss://router.lan:1680/api/core/ws/traffic',
    );
    expect(getCorePanelWsUrl('logs', 'level=info')).toBe(
      'wss://router.lan:1680/api/core/ws/logs?level=info',
    );

    g.window = {
      location: { protocol: 'http:', host: '192.168.1.1:1680' },
    };
    expect(getCorePanelWsUrl('connections')).toBe(
      'ws://192.168.1.1:1680/api/core/ws/connections',
    );
  });

  it('streams logs over WebSocket and falls back to polling on socket close', async () => {
    vi.useFakeTimers();
    try {
      const createdSockets: MockWsInstance[] = [];
      class MockWs implements MockWsInstance {
        url: string;
        onopen: (() => void) | null = null;
        onmessage: ((ev: { data: string }) => void) | null = null;
        onerror: (() => void) | null = null;
        onclose: (() => void) | null = null;
        close = vi.fn();
        constructor(url: string) {
          this.url = url;
          createdSockets.push(this);
        }
      }
      g.WebSocket = MockWs;

      const watcher = TachyonLogWatcher.getInstance();
      watcher.stop();
      watcher.reset();
      const lines: string[] = [];
      const fetcher = vi.fn().mockResolvedValue('polled-line');

      watcher.init(fetcher, {
        intervalMs: 1000,
        wsUrl: 'ws://127.0.0.1:1680/api/core/ws/logs?level=info',
        onNewLog: (line) => lines.push(line),
      });
      watcher.start();
      await Promise.resolve();
      expect(fetcher).toHaveBeenCalledTimes(1);

      const lastWs = createdSockets[0];
      expect(lastWs).toBeDefined();
      lastWs.onopen?.();
      expect(watcher.isWebSocketConnected()).toBe(true);

      lastWs.onmessage?.({
        data: JSON.stringify({ type: 'info', payload: 'ws streamed line' }),
      });
      expect(lines).toContain('[INFO] ws streamed line');

      // While WS is active, interval polling must stay inactive.
      await vi.advanceTimersByTimeAsync(3500);
      expect(fetcher).toHaveBeenCalledTimes(1);

      // Closing WS triggers seamless polling fallback.
      lastWs.onclose?.();
      expect(watcher.isWebSocketConnected()).toBe(false);
      await vi.advanceTimersByTimeAsync(1100);
      expect(fetcher).toHaveBeenCalledTimes(2);
    } finally {
      vi.useRealTimers();
    }
  });

  it('calls core panel API endpoints cleanly for mode, reload-plan, link, metrics, ping, probe-tls, and benchmark', async () => {
    const fetchMock = vi.fn(async (url: string, init?: RequestInit) => {
      let body: unknown = { ok: true };
      if (url === '/api/core/reload-plan') {
        body = { status: 'hot_reload', can_hot_reload: true };
      } else if (
        url === '/api/core/mode' &&
        (!init?.method || init.method === 'GET')
      ) {
        body = { mode: 'rule', 'mode-list': ['rule', 'global', 'work'] };
      } else if (url === '/api/core/mode' && init?.method === 'PATCH') {
        body = { ok: true, mode: 'work' };
      } else if (url.startsWith('/api/proxies/link')) {
        body = { link: 'vless://abc@1.2.3.4:443#Node1' };
      } else if (url === '/api/core/metrics') {
        body = {
          metrics: '# HELP tachyon_connections Active\ntachyon_connections 4\n',
        };
      } else if (url.startsWith('/api/tailscale/ping')) {
        body = { ok: true, latency_ms: 14, direct: true };
      } else if (url === '/api/diagnostics/probe-tls') {
        body = { ok: true, alpn: 'h2', tls_version: 'TLS 1.3' };
      } else if (url === '/api/sources/benchmark') {
        body = { ok: true, results: [{ tag: 'n1', delay_ms: 42 }] };
      }
      return {
        ok: true,
        status: 200,
        text: async () => JSON.stringify(body),
      };
    });
    g.fetch = fetchMock;

    const planRes = await fetchCoreReloadPlan();
    expect(planRes.success ? planRes.data?.can_hot_reload : false).toBe(true);
    const cfgRes = await fetchClashConfigs();
    expect(cfgRes.success ? cfgRes.data?.['mode-list'] : []).toContain('work');
    const modeRes = await patchClashMode('work');
    expect(modeRes.success ? modeRes.data?.mode : '').toBe('work');
    const linkRes = await fetchCoreProxyLink('Node1');
    expect(linkRes.success ? linkRes.data?.link : '').toContain('vless://');
    const metricsRes = await fetchCoreMetrics();
    expect(metricsRes.success ? metricsRes.data?.metrics : '').toContain(
      'tachyon_connections 4',
    );
    const pingRes = await pingTailscalePeerHost({
      address: '100.64.0.2',
      endpoint: 'ts-1',
    });
    expect(pingRes.success ? pingRes.data?.direct : false).toBe(true);
    const probeRes = await runCoreProbeTls({
      target: 'www.microsoft.com',
      fingerprint: 'chrome',
    });
    expect(probeRes.success ? probeRes.data?.alpn : '').toBe('h2');
    const benchRes = await runSubscriptionBenchmark({ source: 'sub_1' });
    expect(benchRes.success ? benchRes.data?.results?.length : 0).toBe(1);
  });
});
