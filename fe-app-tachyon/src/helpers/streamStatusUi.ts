export interface StreamStatusPayload {
  available?: boolean;
  installed?: boolean;
  binary_path?: string | null;
  init_script?: string | null;
  running?: boolean;
  port?: number;
  version?: string;
  active_torrents?: number;
  active_peers?: number;
  cached_bytes?: number;
  error?: string;
}

export interface StreamSummaryPresentation {
  stateKind: 'running' | 'stopped' | 'missing' | 'unavailable';
  badgeLabel: string;
  detailLine: string;
  port: number;
  webUrl: string;
}

export function normalizeStreamPortInput(raw: unknown): number | null {
  const txt = String(raw ?? '').trim();
  if (!txt) return 8090;
  if (!/^[0-9]+$/.test(txt)) return null;
  const num = Number(txt);
  if (!Number.isInteger(num) || num < 1 || num > 65535) return null;
  return num;
}

export function formatStreamCacheSize(bytes?: number | null): string {
  const n =
    typeof bytes === 'number' && Number.isFinite(bytes) && bytes > 0
      ? bytes
      : 0;
  if (n < 1024) return `${Math.round(n)} B`;
  const kib = n / 1024;
  if (kib < 1024) return `${kib.toFixed(1)} KiB`;
  const mib = kib / 1024;
  if (mib < 1024) return `${mib.toFixed(1)} MiB`;
  return `${(mib / 1024).toFixed(2)} GiB`;
}

export function buildStreamWebUrl(
  hostname?: string,
  port?: number,
  protocol?: string,
): string {
  const cleanHost = String(hostname || '').trim() || '127.0.0.1';
  const bracketedHost =
    cleanHost.includes(':') && !cleanHost.startsWith('[')
      ? `[${cleanHost}]`
      : cleanHost;
  const validPort =
    typeof port === 'number' &&
    Number.isInteger(port) &&
    port >= 1 &&
    port <= 65535
      ? port
      : 8090;
  const proto = protocol === 'https:' ? 'https:' : 'http:';
  return `${proto}//${bracketedHost}:${validPort}/`;
}

export function summarizeStreamStatus(
  payload?: StreamStatusPayload | null,
  ru = false,
  hostname?: string,
): StreamSummaryPresentation {
  const port = normalizeStreamPortInput(payload?.port) || 8090;
  const webUrl = buildStreamWebUrl(hostname, port);

  if (!payload || payload.available === false) {
    return {
      stateKind: 'unavailable',
      badgeLabel: ru ? 'Недоступно (Full)' : 'Unavailable (Full only)',
      detailLine:
        payload?.error ||
        (ru
          ? 'Модуль доступен только в полной редакции Tachyon.'
          : 'This component is available only in the Full edition of Tachyon.'),
      port,
      webUrl,
    };
  }

  if (payload.installed === false && !payload.running) {
    const detailLine =
      payload.binary_path && !payload.init_script
        ? ru
          ? `Бинарный файл найден (${payload.binary_path}), но init-скрипт службы tachyon-stream не установлен (порт по умолчанию ${port}).`
          : `tachyon-stream binary found (${payload.binary_path}), but service init script is missing (default port ${port}).`
        : ru
          ? `Ожидаемый бинарный файл tachyon-stream не найден (порт по умолчанию ${port}).`
          : `tachyon-stream binary not found (default port ${port}).`;
    return {
      stateKind: 'missing',
      badgeLabel: ru ? 'Пакет не установлен' : 'Package not installed',
      detailLine,
      port,
      webUrl,
    };
  }

  if (payload.running) {
    const ver = payload.version ? ` v${payload.version}` : '';
    const torrents = Number(payload.active_torrents || 0);
    const peers = Number(payload.active_peers || 0);
    const cache = formatStreamCacheSize(payload.cached_bytes);
    return {
      stateKind: 'running',
      badgeLabel: ru ? `Работает${ver}` : `Running${ver}`,
      detailLine: ru
        ? `Порт ${port} · Раздач: ${torrents} · Пиров: ${peers} · Кэш в RAM: ${cache}`
        : `Port ${port} · Torrents: ${torrents} · Peers: ${peers} · RAM Cache: ${cache}`,
      port,
      webUrl,
    };
  }

  return {
    stateKind: 'stopped',
    badgeLabel: ru ? 'Остановлен' : 'Stopped',
    detailLine: ru
      ? `Порт ${port} · ${payload.binary_path || '/usr/bin/tachyon-stream'}`
      : `Port ${port} · ${payload.binary_path || '/usr/bin/tachyon-stream'}`,
    port,
    webUrl,
  };
}
