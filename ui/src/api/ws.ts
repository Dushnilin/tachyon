import { authStatus } from './client';

export type WsConnectionState =
  | 'idle'
  | 'connecting'
  | 'open'
  | 'paused'
  | 'closed';

export interface WsChannelOptions<T> {
  onMessage: (data: T) => void;
  onStateChange?: (state: WsConnectionState) => void;
  parseJson?: boolean;
  minBackoffMs?: number;
  maxBackoffMs?: number;
}

export interface WsChannel {
  start: () => void;
  stop: () => void;
}

function buildWsUrl(path: string): string {
  const proto = window.location.protocol === 'https:' ? 'wss:' : 'ws:';
  const normalized = path.startsWith('/') ? path : `/${path}`;
  return `${proto}//${window.location.host}${normalized}`;
}

export function createWsChannel<T>(
  path: string,
  options: WsChannelOptions<T>,
): WsChannel {
  const minBackoff = options.minBackoffMs ?? 1000;
  const maxBackoff = options.maxBackoffMs ?? 30000;
  const parseJson = options.parseJson ?? true;

  let active = false;
  let attempt = 0;
  let socket: WebSocket | null = null;
  let timer: ReturnType<typeof setTimeout> | null = null;

  const setState = (state: WsConnectionState) => {
    options.onStateChange?.(state);
  };

  const clearReconnect = () => {
    if (timer !== null) {
      clearTimeout(timer);
      timer = null;
    }
  };

  const closeSocket = () => {
    if (socket) {
      socket.onopen = null;
      socket.onmessage = null;
      socket.onerror = null;
      socket.onclose = null;
      try {
        socket.close();
      } catch {
        // Ignore close errors.
      }
      socket = null;
    }
  };

  const scheduleReconnect = () => {
    if (!active || authStatus.value === 'unauthenticated') return;
    if (typeof document !== 'undefined' && document.hidden) {
      setState('paused');
      return;
    }
    clearReconnect();
    const delay = Math.min(maxBackoff, minBackoff * 2 ** attempt);
    attempt += 1;
    timer = setTimeout(() => {
      timer = null;
      connect();
    }, delay);
  };

  const connect = () => {
    if (!active) return;
    if (authStatus.value === 'unauthenticated') {
      stop();
      return;
    }
    if (typeof document !== 'undefined' && document.hidden) {
      closeSocket();
      setState('paused');
      return;
    }
    clearReconnect();
    closeSocket();
    setState('connecting');
    const ws = new WebSocket(buildWsUrl(path));
    socket = ws;

    ws.onopen = () => {
      attempt = 0;
      setState('open');
    };
    ws.onmessage = (ev) => {
      if (!parseJson) {
        options.onMessage(ev.data as T);
        return;
      }
      try {
        options.onMessage(JSON.parse(String(ev.data)) as T);
      } catch {
        // Ignore malformed payloads.
      }
    };
    ws.onerror = () => {
      // onclose handles retry scheduling.
    };
    ws.onclose = () => {
      socket = null;
      if (!active) {
        setState('closed');
        return;
      }
      if (authStatus.value === 'unauthenticated') {
        stop();
        return;
      }
      scheduleReconnect();
    };
  };

  const onVisibility = () => {
    if (!active) return;
    if (document.hidden) {
      clearReconnect();
      closeSocket();
      setState('paused');
    } else {
      attempt = 0;
      connect();
    }
  };

  const start = () => {
    if (active) return;
    active = true;
    attempt = 0;
    if (typeof document !== 'undefined') {
      document.addEventListener('visibilitychange', onVisibility);
    }
    connect();
  };

  const stop = () => {
    if (!active && !socket && timer === null) return;
    active = false;
    clearReconnect();
    closeSocket();
    if (typeof document !== 'undefined') {
      document.removeEventListener('visibilitychange', onVisibility);
    }
    setState('closed');
  };

  return { start, stop };
}
