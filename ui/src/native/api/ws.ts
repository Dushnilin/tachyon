import { apiClient } from './client';

export type WsStreamState = 'connecting' | 'open' | 'polling' | 'closed';

export interface WsStreamOptions<T> {
  onMessage: (data: T) => void;
  onStateChange?: (state: WsStreamState) => void;
  fallbackPoll?: () => Promise<T | null>;
  pollIntervalMs?: number;
  baseBackoffMs?: number;
  maxBackoffMs?: number;
}

export interface WsStreamHandle {
  start(): void;
  stop(): void;
}

function buildWsUrl(path: string): string {
  if (/^wss?:\/\//i.test(path)) return path;
  if (typeof window === 'undefined' || !window.location) {
    return `ws://127.0.0.1${path.startsWith('/') ? path : `/${path}`}`;
  }
  const proto = window.location.protocol === 'https:' ? 'wss:' : 'ws:';
  const rel = path.startsWith('/') ? path : `/${path}`;
  return `${proto}//${window.location.host}${rel}`;
}

export function createWsStream<T>(
  path: string,
  opts: WsStreamOptions<T>,
): WsStreamHandle {
  const pollIntervalMs = opts.pollIntervalMs ?? 2000;
  const baseBackoffMs = opts.baseBackoffMs ?? 1000;
  const maxBackoffMs = opts.maxBackoffMs ?? 15000;

  let socket: WebSocket | null = null;
  let reconnectTimer: ReturnType<typeof setTimeout> | null = null;
  let pollTimer: ReturnType<typeof setInterval> | null = null;
  let unsubUnauthorized: (() => void) | null = null;
  let attempt = 0;
  let stopped = true;
  let state: WsStreamState = 'closed';
  let pollInFlight = false;

  const setState = (next: WsStreamState): void => {
    if (state === next) return;
    state = next;
    opts.onStateChange?.(next);
  };

  const clearReconnectTimer = (): void => {
    if (reconnectTimer !== null) {
      clearTimeout(reconnectTimer);
      reconnectTimer = null;
    }
  };

  const clearPollTimer = (): void => {
    if (pollTimer !== null) {
      clearInterval(pollTimer);
      pollTimer = null;
    }
  };

  const closeSocket = (): void => {
    if (!socket) return;
    const current = socket;
    socket = null;
    current.onopen = null;
    current.onmessage = null;
    current.onerror = null;
    current.onclose = null;
    try {
      current.close();
    } catch {
      // Ignore close errors on already-terminated sockets.
    }
  };

  const runPollOnce = async (): Promise<void> => {
    if (stopped || !opts.fallbackPoll || pollInFlight) return;
    pollInFlight = true;
    try {
      const data = await opts.fallbackPoll();
      if (!stopped && data !== null) {
        opts.onMessage(data);
      }
    } catch {
      // Keep polling loop alive on transient network errors unless stopped by 401.
    } finally {
      pollInFlight = false;
    }
  };

  const startPollingFallback = (): void => {
    if (stopped || !opts.fallbackPoll) return;
    setState('polling');
    if (pollTimer !== null) return;
    void runPollOnce();
    pollTimer = setInterval(() => {
      void runPollOnce();
    }, pollIntervalMs);
  };

  const scheduleReconnect = (): void => {
    if (stopped || reconnectTimer !== null) return;
    attempt += 1;
    const delay = Math.min(maxBackoffMs, baseBackoffMs * 2 ** (attempt - 1));
    reconnectTimer = setTimeout(() => {
      reconnectTimer = null;
      if (!stopped) connect();
    }, delay);
  };

  const connect = (): void => {
    if (stopped) return;
    closeSocket();

    if (typeof WebSocket !== 'function') {
      startPollingFallback();
      return;
    }

    if (state !== 'polling') {
      setState('connecting');
    }

    let ws: WebSocket;
    try {
      ws = new WebSocket(buildWsUrl(path));
    } catch {
      startPollingFallback();
      scheduleReconnect();
      return;
    }

    socket = ws;

    ws.onopen = () => {
      if (stopped || socket !== ws) return;
      attempt = 0;
      clearPollTimer();
      clearReconnectTimer();
      setState('open');
    };

    ws.onmessage = (event) => {
      if (stopped || socket !== ws) return;
      const raw = typeof event.data === 'string' ? event.data : '';
      if (!raw) return;
      try {
        opts.onMessage(JSON.parse(raw) as T);
      } catch {
        // Ignore malformed frame payloads.
      }
    };

    ws.onerror = () => {
      if (stopped || socket !== ws) return;
      startPollingFallback();
    };

    ws.onclose = () => {
      if (stopped || socket !== ws) return;
      socket = null;
      startPollingFallback();
      scheduleReconnect();
    };
  };

  const stop = (): void => {
    if (stopped && state === 'closed') return;
    stopped = true;
    clearReconnectTimer();
    clearPollTimer();
    closeSocket();
    if (unsubUnauthorized) {
      unsubUnauthorized();
      unsubUnauthorized = null;
    }
    setState('closed');
  };

  const start = (): void => {
    if (!stopped) return;
    stopped = false;
    attempt = 0;
    unsubUnauthorized = apiClient.onUnauthorized(() => {
      stop();
    });
    connect();
  };

  return { start, stop };
}
