// @ts-nocheck
/* eslint-disable */
export interface StreamRuntimeSettingsPayload {
  cache_size_mb?: number;
  readahead_pieces?: number;
  connections_limit?: number;
  max_total_peers?: number;
  enable_dht?: boolean;
  enable_dlna?: boolean;
  disk_cache_path?: string;
  disconnect_timeout_secs?: number;
  direct_bypass?: boolean;
  username?: string;
  password?: string;
}

export interface StreamStatusPayload {
  available?: boolean;
  builtin?: boolean;
  installed?: boolean;
  enabled?: boolean;
  running?: boolean;
  port?: number;
  version?: string;
  active_torrents?: number;
  active_peers?: number;
  cached_bytes?: number;
  direct_bypass?: boolean;
  settings?: StreamRuntimeSettingsPayload;
  error?: string;
}

export interface StreamSummaryPresentation {
  stateKind: 'running' | 'stopped' | 'unavailable';
  badgeLabel: string;
  detailLine: string;
  port: number;
  webUrl: string;
  showStart: boolean;
  showRestart: boolean;
  showStop: boolean;
  showOpenWeb: boolean;
  showSettings: boolean;
}

export interface NormalizedStreamSettingsSubmission {
  port: number;
  direct_bypass: boolean;
  cache_size_mb: number;
  readahead_pieces: number;
  connections_limit: number;
  max_total_peers: number;
  disconnect_timeout_secs: number;
  enable_dht: boolean;
  enable_dlna: boolean;
  disk_cache_path: string;
  username: string;
  password: string;
}

export function normalizeStreamPortInput(raw: unknown): number | null {
  const txt = String(raw ?? '').trim();
  if (!txt) return 8090;
  if (!/^[0-9]+$/.test(txt)) return null;
  const num = Number(txt);
  if (!Number.isInteger(num) || num < 1 || num > 65535) return null;
  return num;
}

function clampIntInput(
  raw: unknown,
  fallback: number,
  min: number,
  max: number,
  ru: boolean,
  labelRu: string,
  labelEn: string,
): { ok: true; value: number } | { ok: false; error: string } {
  const txt = String(raw ?? '').trim();
  if (!txt) return { ok: true, value: fallback };
  if (!/^[0-9]+$/.test(txt)) {
    return {
      ok: false,
      error: ru
        ? `Поле «${labelRu}»: введите целое число (${min}..${max}).`
        : `${labelEn}: enter an integer (${min}..${max}).`,
    };
  }
  const num = Number(txt);
  if (!Number.isInteger(num) || num < min || num > max) {
    return {
      ok: false,
      error: ru
        ? `Поле «${labelRu}»: допустимый диапазон ${min}..${max}.`
        : `${labelEn}: must be between ${min} and ${max}.`,
    };
  }
  return { ok: true, value: num };
}

export function normalizeStreamSettingsInput(
  raw: Record<string, unknown>,
  ru = false,
):
  | { ok: true; value: NormalizedStreamSettingsSubmission }
  | { ok: false; error: string } {
  const port = normalizeStreamPortInput(raw.port);
  if (port === null) {
    return {
      ok: false,
      error: ru
        ? 'Укажите корректный порт от 1 до 65535.'
        : 'Specify a valid port between 1 and 65535.',
    };
  }

  const cacheMb = clampIntInput(
    raw.cache_size_mb,
    32,
    4,
    512,
    ru,
    'RAM-кэш (МиБ)',
    'RAM Cache (MiB)',
  );
  if (!cacheMb.ok) return cacheMb;

  const readahead = clampIntInput(
    raw.readahead_pieces,
    8,
    2,
    64,
    ru,
    'Предзагрузка (кусков)',
    'Readahead (pieces)',
  );
  if (!readahead.ok) return readahead;

  const conns = clampIntInput(
    raw.connections_limit,
    24,
    2,
    128,
    ru,
    'Пиров на торрент',
    'Peers per Torrent',
  );
  if (!conns.ok) return conns;

  const totalPeers = clampIntInput(
    raw.max_total_peers,
    64,
    4,
    256,
    ru,
    'Макс. соединений',
    'Max Total Peers',
  );
  if (!totalPeers.ok) return totalPeers;

  const timeoutSecs = clampIntInput(
    raw.disconnect_timeout_secs,
    45,
    5,
    3600,
    ru,
    'Таймаут простоя (сек)',
    'Idle Timeout (s)',
  );
  if (!timeoutSecs.ok) return timeoutSecs;

  return {
    ok: true,
    value: {
      port,
      direct_bypass: Boolean(raw.direct_bypass),
      cache_size_mb: cacheMb.value,
      readahead_pieces: readahead.value,
      connections_limit: conns.value,
      max_total_peers: totalPeers.value,
      disconnect_timeout_secs: timeoutSecs.value,
      enable_dht: raw.enable_dht === undefined ? true : Boolean(raw.enable_dht),
      enable_dlna: Boolean(raw.enable_dlna),
      disk_cache_path: String(raw.disk_cache_path ?? '').trim(),
      username: String(raw.username ?? '').trim(),
      password: String(raw.password ?? ''),
    },
  };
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
          ? 'Модуль встроен только в полную редакцию Tachyon Full.'
          : 'This built-in component is available only in Tachyon Full.'),
      port,
      webUrl,
      showStart: false,
      showRestart: false,
      showStop: false,
      showOpenWeb: false,
      showSettings: false,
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
      showStart: false,
      showRestart: true,
      showStop: true,
      showOpenWeb: true,
      showSettings: true,
    };
  }

  const verTag = payload.version ? `v${payload.version} · ` : '';
  return {
    stateKind: 'stopped',
    badgeLabel: ru ? 'Выключен' : 'Stopped',
    detailLine: ru
      ? `Встроен в Tachyon Full · ${verTag}Порт ${port} · ОЗУ не расходуется`
      : `Built into Tachyon Full · ${verTag}Port ${port} · Zero idle RAM`,
    port,
    webUrl,
    showStart: true,
    showRestart: false,
    showStop: false,
    showOpenWeb: false,
    showSettings: true,
  };
}
