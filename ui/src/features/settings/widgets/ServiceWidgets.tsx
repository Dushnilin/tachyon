/* @tachyon-full-only:start */
import { useCallback, useEffect, useMemo, useRef, useState } from 'preact/hooks';
import { endpoints } from '../../../api/endpoints';
import { Switch } from '../../../components/Switch';
import { tr } from '../../../i18n';
import { appStore } from '../../../store/appStore';
import { draftStore, useDraft } from '../../../store/draftStore';
import { showToast } from '../../../store/toastStore';

interface StreamSettingsState {
  port: string;
  cache_size_mb: string;
  readahead_pieces: string;
  connections_limit: string;
  max_total_peers: string;
  disconnect_timeout_secs: string;
  disk_cache_path: string;
  username: string;
  password: string;
  direct_bypass: boolean;
  enable_dht: boolean;
  enable_dlna: boolean;
}

const DEFAULT_STREAM_SETTINGS: StreamSettingsState = {
  port: '8090',
  cache_size_mb: '64',
  readahead_pieces: '4',
  connections_limit: '25',
  max_total_peers: '100',
  disconnect_timeout_secs: '30',
  disk_cache_path: '',
  username: '',
  password: '',
  direct_bypass: false,
  enable_dht: true,
  enable_dlna: false,
};

function parseStreamSettings(resp: Record<string, unknown>): StreamSettingsState {
  const s =
    resp.settings && typeof resp.settings === 'object'
      ? (resp.settings as Record<string, unknown>)
      : {};
  return {
    port: String(resp.port ?? s.port ?? '8090'),
    cache_size_mb: String(s.cache_size_mb ?? '64'),
    readahead_pieces: String(s.readahead_pieces ?? '4'),
    connections_limit: String(s.connections_limit ?? '25'),
    max_total_peers: String(s.max_total_peers ?? '100'),
    disconnect_timeout_secs: String(s.disconnect_timeout_secs ?? '30'),
    disk_cache_path: String(s.disk_cache_path ?? ''),
    username: String(s.username ?? ''),
    password: String(s.password ?? ''),
    direct_bypass: Boolean(resp.direct_bypass ?? s.direct_bypass),
    enable_dht: s.enable_dht !== false,
    enable_dlna: Boolean(s.enable_dlna),
  };
}

function validateStreamInt(
  raw: string,
  fallback: number,
  min: number,
  max: number,
  labelRu: string,
  labelEn: string,
): { ok: true; value: number } | { ok: false; error: string } {
  const txt = raw.trim();
  if (!txt) return { ok: true, value: fallback };
  if (!/^[0-9]+$/.test(txt)) {
    return {
      ok: false,
      error: tr(
        `Поле «${labelRu}»: введите целое число (${min}..${max}).`,
        `${labelEn}: enter an integer (${min}..${max}).`,
      ),
    };
  }
  const num = Number(txt);
  if (!Number.isInteger(num) || num < min || num > max) {
    return {
      ok: false,
      error: tr(
        `Поле «${labelRu}»: допустимый диапазон ${min}..${max}.`,
        `${labelEn}: must be between ${min} and ${max}.`,
      ),
    };
  }
  return { ok: true, value: num };
}

export function StreamPanelWidget() {
  const [status, setStatus] = useState<Record<string, unknown> | null>(null);
  const [form, setForm] = useState<StreamSettingsState>(DEFAULT_STREAM_SETTINGS);
  const [validationError, setValidationError] = useState('');
  const [busy, setBusy] = useState(false);

  const load = useCallback(async () => {
    try {
      const resp = await endpoints.stream.status();
      setStatus(resp);
      setForm(parseStreamSettings(resp));
    } catch {
      setStatus(null);
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  const runAction = async (action: 'start' | 'stop' | 'restart') => {
    setBusy(true);
    try {
      const resp = await endpoints.stream.action({ action });
      if (resp && typeof resp === 'object') {
        setStatus(resp);
        setForm(parseStreamSettings(resp));
      } else {
        await load();
      }
      showToast(tr(`Действие выполнено: ${action}`, `Action done: ${action}`), 'success');
    } catch (err) {
      showToast(
        err instanceof Error ? err.message : tr('Ошибка Tachyon Stream', 'Tachyon Stream error'),
        'error',
      );
    } finally {
      setBusy(false);
    }
  };

  const saveSettings = async (reset = false) => {
    setValidationError('');
    let payload: Record<string, unknown>;
    if (reset) {
      payload = { reset: true };
    } else {
      const portCheck = validateStreamInt(form.port, 8090, 1, 65535, 'Порт HTTP / API', 'HTTP / API Port');
      const cacheCheck = validateStreamInt(form.cache_size_mb, 32, 4, 512, 'Кэш в ОЗУ (МиБ)', 'RAM Cache (MiB)');
      const readaheadCheck = validateStreamInt(form.readahead_pieces, 8, 2, 64, 'Предзагрузка (кусков)', 'Readahead (pieces)');
      const connCheck = validateStreamInt(form.connections_limit, 24, 2, 128, 'Пиров на раздачу', 'Peers per Torrent');
      const totalPeersCheck = validateStreamInt(form.max_total_peers, 64, 4, 256, 'Макс. соединений', 'Max Total Peers');
      const timeoutCheck = validateStreamInt(form.disconnect_timeout_secs, 45, 5, 3600, 'Таймаут простоя (сек)', 'Idle Timeout (s)');
      const firstErr = [portCheck, cacheCheck, readaheadCheck, connCheck, totalPeersCheck, timeoutCheck].find(
        (r): r is { ok: false; error: string } => !r.ok,
      );
      if (firstErr) {
        setValidationError(firstErr.error);
        showToast(firstErr.error, 'error');
        return;
      }
      payload = {
        port: (portCheck as { ok: true; value: number }).value,
        direct_bypass: form.direct_bypass,
        settings: {
          cache_size_mb: (cacheCheck as { ok: true; value: number }).value,
          readahead_pieces: (readaheadCheck as { ok: true; value: number }).value,
          connections_limit: (connCheck as { ok: true; value: number }).value,
          max_total_peers: (totalPeersCheck as { ok: true; value: number }).value,
          disconnect_timeout_secs: (timeoutCheck as { ok: true; value: number }).value,
          disk_cache_path: form.disk_cache_path.trim(),
          username: form.username.trim(),
          password: form.password,
          direct_bypass: form.direct_bypass,
          enable_dht: form.enable_dht,
          enable_dlna: form.enable_dlna,
        },
      };
    }
    setBusy(true);
    try {
      await endpoints.stream.saveSettings(payload);
      await load();
      showToast(
        reset
          ? tr('Настройки Stream сброшены', 'Stream settings reset')
          : tr('Настройки Stream сохранены', 'Stream settings saved'),
        'success',
      );
    } catch (err) {
      showToast(
        err instanceof Error ? err.message : tr('Ошибка сохранения', 'Save failed'),
        'error',
      );
    } finally {
      setBusy(false);
    }
  };

  const running = Boolean(status?.running);
  const host =
    typeof window !== 'undefined' && window.location?.hostname
      ? window.location.hostname
      : '192.168.1.1';
  const webPanelUrl = `http://${host}:${Number(form.port) || 8090}`;
  const cachedMb = Number(status?.cached_bytes ?? 0) / (1024 * 1024);

  return (
    <div class="tachyon-stream-card" data-stream-panel-widget>
      <div class="ty-stack" style={{ gap: '6px' }}>
        <p class="ty-muted" style={{ margin: 0, fontSize: '12.5px' }}>
          {tr(
            'Встроенный торрент-стример на Pure Rust, совместимый с HTTP/Range API TorrServer. Позволяет смотреть торренты онлайн на Smart TV и в плеерах без сохранения файла на флеш-память.',
            'Built-in Pure-Rust torrent streamer compatible with the TorrServer HTTP/Range API. Stream torrents directly to Smart TVs and players without writing to router flash.',
          )}
        </p>
        <div class="tachyon-stream-tags">
          <span class="tachyon-stream-tag">Pure Rust</span>
          <span class="tachyon-stream-tag">TorrServer API</span>
          <span class="tachyon-stream-tag">Lampa · Num · Kodi · VLC · DLNA</span>
          <span class="tachyon-stream-tag">{tr('Защита NAND-памяти', 'NAND Flash Guard')}</span>
        </div>
      </div>

      <div class="ty-row" style={{ justifyContent: 'space-between', flexWrap: 'wrap', gap: '8px' }}>
        <div class="tachyon-stream-tags">
          <span class="tachyon-stream-tag">
            {running ? tr('Запущен', 'Running') : tr('Остановлен', 'Stopped')}
          </span>
          {status?.version && <span class="tachyon-stream-tag mono">v{String(status.version)}</span>}
          <span class="tachyon-stream-tag ty-tabnum">
            {tr('Пиры', 'Peers')}: {Number(status?.active_peers ?? 0)} · {cachedMb.toFixed(1)} MB
          </span>
        </div>
        <div class="ty-row" style={{ gap: '6px', flexWrap: 'wrap' }}>
          {running && (
            <a
              href={webPanelUrl}
              target="_blank"
              rel="noopener noreferrer"
              class="btn btn-sm btn-primary"
            >
              {tr('Открыть веб-панель', 'Open Web Panel')}
            </a>
          )}
          <button
            type="button"
            class="btn btn-sm"
            disabled={busy}
            onClick={() => void runAction(running ? 'stop' : 'start')}
          >
            {running ? tr('Остановить', 'Stop') : tr('Запустить', 'Start')}
          </button>
          <button
            type="button"
            class="btn btn-sm"
            disabled={busy}
            onClick={() => void runAction('restart')}
          >
            {tr('Перезапустить', 'Restart')}
          </button>
          <button type="button" class="btn btn-sm" disabled={busy} onClick={() => void load()}>
            {tr('Обновить', 'Refresh')}
          </button>
        </div>
      </div>

      {running && (
        <div class="tachyon-stream-endpoint">
          <span style={{ fontSize: '12px' }}>
            {tr('URL плеера (Lampa / TorrServe / Kodi):', 'Player URL (Lampa / TorrServe / Kodi):')}{' '}
            <span class="mono">{webPanelUrl}</span>
          </span>
          <button
            type="button"
            class="btn btn-sm"
            onClick={() => {
              void navigator.clipboard?.writeText(webPanelUrl);
              showToast(tr('Адрес скопирован', 'Endpoint copied'), 'success');
            }}
          >
            {tr('Копировать', 'Copy')}
          </button>
        </div>
      )}

      <div class="tachyon-stream-settings-grid">
        <label class="tachyon-auth-field">
          <span class="tachyon-auth-label">{tr('Порт HTTP (1..65535)', 'HTTP port (1..65535)')}</span>
          <input
            type="number"
            class="ty-input ty-tabnum"
            min={1}
            max={65535}
            value={form.port}
            onInput={(e) => setForm((f) => ({ ...f, port: (e.currentTarget as HTMLInputElement).value }))}
          />
          <span class="ty-hint">
            {tr('Диапазон 1..65535 (по умолчанию 8090).', 'Range 1..65535 (default 8090).')}
          </span>
        </label>
        <label class="tachyon-auth-field">
          <span class="tachyon-auth-label">{tr('Кэш (МБ, 4..512)', 'Cache (MB, 4..512)')}</span>
          <input
            type="number"
            class="ty-input ty-tabnum"
            min={4}
            max={512}
            value={form.cache_size_mb}
            onInput={(e) => setForm((f) => ({ ...f, cache_size_mb: (e.currentTarget as HTMLInputElement).value }))}
          />
          <span class="ty-hint">
            {tr('От 4 до 512 МиБ в ОЗУ.', '4 to 512 MiB in RAM.')}
          </span>
        </label>
        <label class="tachyon-auth-field">
          <span class="tachyon-auth-label">{tr('Предзагрузка (куски, 2..64)', 'Readahead pieces (2..64)')}</span>
          <input
            type="number"
            class="ty-input ty-tabnum"
            min={2}
            max={64}
            value={form.readahead_pieces}
            onInput={(e) => setForm((f) => ({ ...f, readahead_pieces: (e.currentTarget as HTMLInputElement).value }))}
          />
          <span class="ty-hint">
            {tr('От 2 до 64 кусков вперёд.', '2 to 64 pieces ahead.')}
          </span>
        </label>
        <label class="tachyon-auth-field">
          <span class="tachyon-auth-label">{tr('Лимит соединений (2..128)', 'Connection limit (2..128)')}</span>
          <input
            type="number"
            class="ty-input ty-tabnum"
            min={2}
            max={128}
            value={form.connections_limit}
            onInput={(e) => setForm((f) => ({ ...f, connections_limit: (e.currentTarget as HTMLInputElement).value }))}
          />
          <span class="ty-hint">
            {tr('Пиров на раздачу (2..128).', 'Peers per torrent (2..128).')}
          </span>
        </label>
        <label class="tachyon-auth-field">
          <span class="tachyon-auth-label">{tr('Макс. пиров всего (4..256)', 'Max total peers (4..256)')}</span>
          <input
            type="number"
            class="ty-input ty-tabnum"
            min={4}
            max={256}
            value={form.max_total_peers}
            onInput={(e) => setForm((f) => ({ ...f, max_total_peers: (e.currentTarget as HTMLInputElement).value }))}
          />
          <span class="ty-hint">
            {tr('Общий лимит пиров для защиты conntrack (4..256).', 'Global peer cap for conntrack safety (4..256).')}
          </span>
        </label>
        <label class="tachyon-auth-field">
          <span class="tachyon-auth-label">{tr('Таймаут простоя (сек, 5..3600)', 'Idle timeout (s, 5..3600)')}</span>
          <input
            type="number"
            class="ty-input ty-tabnum"
            min={5}
            max={3600}
            value={form.disconnect_timeout_secs}
            onInput={(e) => setForm((f) => ({ ...f, disconnect_timeout_secs: (e.currentTarget as HTMLInputElement).value }))}
          />
          <span class="ty-hint">
            {tr('Отключать рой при простое (5..3600 с).', 'Close idle swarm when player stops (5..3600 s).')}
          </span>
        </label>
        <label class="tachyon-auth-field">
          <span class="tachyon-auth-label">{tr('Путь дискового кэша', 'Disk cache path')}</span>
          <input
            type="text"
            class="ty-input mono"
            placeholder="/mnt/usb/tachyon-stream"
            value={form.disk_cache_path}
            onInput={(e) => setForm((f) => ({ ...f, disk_cache_path: (e.currentTarget as HTMLInputElement).value }))}
          />
          <span class="ty-hint">
            {tr(
              'Только внешний накопитель (ext4/exfat/ntfs). Внутренняя NAND-память запрещена.',
              'External storage only. Internal router flash (NAND) is automatically blocked.',
            )}
          </span>
        </label>
        <label class="tachyon-auth-field">
          <span class="tachyon-auth-label">{tr('Пользователь', 'Username')}</span>
          <input
            type="text"
            class="ty-input"
            autoComplete="off"
            value={form.username}
            onInput={(e) => setForm((f) => ({ ...f, username: (e.currentTarget as HTMLInputElement).value }))}
          />
          <span class="ty-hint">
            {tr('Оставьте пустым для доступа без пароля.', 'Leave blank to disable auth.')}
          </span>
        </label>
        <label class="tachyon-auth-field">
          <span class="tachyon-auth-label">{tr('Пароль', 'Password')}</span>
          <input
            type="password"
            class="ty-input"
            autoComplete="new-password"
            data-lpignore="true"
            value={form.password}
            onInput={(e) => setForm((f) => ({ ...f, password: (e.currentTarget as HTMLInputElement).value }))}
          />
          <span class="ty-hint">
            {tr('Пароль веб-панели / TorrServer API.', 'Password for web UI / TorrServer API.')}
          </span>
        </label>
      </div>
      {validationError && (
        <div role="alert" class="tachyon-auth-error" style={{ fontSize: '12px' }}>
          {validationError}
        </div>
      )}

      <div class="ty-row" style={{ gap: '16px', flexWrap: 'wrap' }}>
        <label class="ty-row" style={{ gap: '8px', fontSize: '12.5px' }}>
          <Switch
            checked={form.direct_bypass}
            onChange={(checked) => setForm((f) => ({ ...f, direct_bypass: checked }))}
          />
          {tr('Прямой маршрут (в обход туннелей)', 'Direct bypass')}
        </label>
        <label class="ty-row" style={{ gap: '8px', fontSize: '12.5px' }}>
          <Switch
            checked={form.enable_dht}
            onChange={(checked) => setForm((f) => ({ ...f, enable_dht: checked }))}
          />
          DHT
        </label>
        <label class="ty-row" style={{ gap: '8px', fontSize: '12.5px' }}>
          <Switch
            checked={form.enable_dlna}
            onChange={(checked) => setForm((f) => ({ ...f, enable_dlna: checked }))}
          />
          DLNA
        </label>
      </div>

      <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
        <button
          type="button"
          class="btn btn-sm btn-primary"
          disabled={busy}
          onClick={() => void saveSettings(false)}
        >
          {tr('Сохранить настройки', 'Save settings')}
        </button>
        <button
          type="button"
          class="btn btn-sm"
          disabled={busy}
          onClick={() => void saveSettings(true)}
        >
          {tr('Сбросить настройки', 'Reset settings')}
        </button>
      </div>
    </div>
  );
}

interface TvDevice {
  id: string;
  name?: string;
  ip?: string;
  screen_id?: string;
  channel_name?: string;
  last_error?: string;
  enabled?: boolean;
  connected?: boolean;
  playback_state?: string;
  skipped_segments?: number;
  skipped_ads?: number;
}

function normalizeTvPairingCode(raw: string): string | null {
  const digits = String(raw || '').replace(/\D+/g, '');
  if (digits.length < 9 || digits.length > 12) return null;
  return digits.replace(/(\d{3})(?=\d)/g, '$1 ');
}

interface DiscoveredTv {
  name?: string;
  ip?: string;
  screen_id?: string;
}

const SPONSOR_CATEGORIES: ReadonlyArray<{ id: string; ru: string; en: string }> = [
  { id: 'sponsor', ru: 'Спонсорство', en: 'Sponsor' },
  { id: 'selfpromo', ru: 'Самореклама', en: 'Self-promo' },
  { id: 'interaction', ru: 'Призывы (подписка)', en: 'Interaction' },
  { id: 'intro', ru: 'Интро', en: 'Intro' },
  { id: 'outro', ru: 'Аутро', en: 'Outro' },
  { id: 'preview', ru: 'Превью', en: 'Preview' },
  { id: 'music_offtopic', ru: 'Не музыка', en: 'Music off-topic' },
  { id: 'filler', ru: 'Филлеры', en: 'Filler' },
];

export function TvSkipPanelWidget() {
  const [status, setStatus] = useState<Record<string, unknown> | null>(null);
  const [devices, setDevices] = useState<TvDevice[]>([]);
  const [discovered, setDiscovered] = useState<DiscoveredTv[]>([]);
  const [pairCode, setPairCode] = useState('');
  const [pairName, setPairName] = useState('');
  const [categories, setCategories] = useState<string[]>(['sponsor', 'selfpromo', 'interaction']);
  const [skipAds, setSkipAds] = useState(true);
  const [muteAds, setMuteAds] = useState(true);
  const [minSegSecs, setMinSegSecs] = useState('3');
  const [skipLeadSecs, setSkipLeadSecs] = useState('0.5');
  const [whitelist, setWhitelist] = useState('');
  const [pairError, setPairError] = useState('');
  const [busy, setBusy] = useState(false);
  const pairCodeRef = useRef<HTMLInputElement>(null);

  const load = useCallback(async () => {
    try {
      const resp = await endpoints.tvSkip.status();
      setStatus(resp);
      setDevices(Array.isArray(resp.devices) ? (resp.devices as TvDevice[]) : []);
      const s =
        resp.settings && typeof resp.settings === 'object'
          ? (resp.settings as Record<string, unknown>)
          : resp;
      if (Array.isArray(s.categories)) {
        setCategories((s.categories as unknown[]).map((c) => String(c)));
      }
      if (typeof s.skip_ads === 'boolean') setSkipAds(s.skip_ads);
      if (typeof s.mute_ads === 'boolean') setMuteAds(s.mute_ads);
      if (s.min_segment_secs !== undefined) setMinSegSecs(String(s.min_segment_secs));
      if (s.skip_lead_secs !== undefined) setSkipLeadSecs(String(s.skip_lead_secs));
      if (Array.isArray(s.channel_whitelist)) {
        setWhitelist((s.channel_whitelist as unknown[]).map((c) => String(c)).join(', '));
      }
    } catch {
      setStatus(null);
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  const runAction = async (action: string) => {
    setBusy(true);
    try {
      await endpoints.tvSkip.action({ action });
      await load();
    } catch (err) {
      showToast(err instanceof Error ? err.message : tr('Ошибка TV Skip', 'TV Skip error'), 'error');
    } finally {
      setBusy(false);
    }
  };

  const discover = async () => {
    setBusy(true);
    try {
      const resp = await endpoints.tvSkip.discover();
      const list = Array.isArray(resp.devices)
        ? (resp.devices as DiscoveredTv[])
        : Array.isArray(resp.tvs)
          ? (resp.tvs as DiscoveredTv[])
          : [];
      setDiscovered(list);
      showToast(
        list.length > 0
          ? tr(`Найдено ТВ: ${list.length}`, `Discovered TVs: ${list.length}`)
          : tr('ТВ в локальной сети не найдены', 'No LAN TVs discovered'),
        'info',
      );
    } catch (err) {
      showToast(err instanceof Error ? err.message : tr('Ошибка поиска ТВ', 'TV discovery failed'), 'error');
    } finally {
      setBusy(false);
    }
  };

  const pair = async (payload?: { tv_code?: string; screen_id?: string; name?: string }) => {
    setPairError('');
    const trimmedName = pairName.trim();
    let req: { tv_code?: string; screen_id?: string; name?: string };
    if (payload) {
      req = payload;
    } else {
      const normalized = normalizeTvPairingCode(pairCode);
      if (!normalized) {
        const msg = tr(
          'Введите корректный ТВ-код из 9–12 цифр из настроек YouTube на телевизоре.',
          'Enter a valid 9–12 digit TV code from YouTube settings on your TV.',
        );
        setPairError(msg);
        showToast(msg, 'error');
        return;
      }
      setPairCode(normalized);
      req = {
        tv_code: normalized.replace(/\D+/g, ''),
        ...(trimmedName ? { name: trimmedName } : {}),
      };
    }
    if (!req.tv_code && !req.screen_id) return;
    setBusy(true);
    try {
      await endpoints.tvSkip.pair(req);
      if (!payload) {
        setPairCode('');
        setPairName('');
      }
      await load();
      showToast(tr('Устройство привязано', 'Device paired'), 'success');
    } catch (err) {
      showToast(err instanceof Error ? err.message : tr('Ошибка привязки', 'Pairing failed'), 'error');
    } finally {
      setBusy(false);
    }
  };

  const saveSettings = async () => {
    setBusy(true);
    try {
      await endpoints.tvSkip.saveSettings({
        categories,
        skip_ads: skipAds,
        mute_ads: muteAds,
        min_segment_secs: Number(minSegSecs) || 0,
        skip_lead_secs: Number(skipLeadSecs) || 0,
        channel_whitelist: whitelist
          .split(/[\n,;]+/)
          .map((c) => c.trim())
          .filter(Boolean),
      });
      await load();
      showToast(tr('Настройки TV Skip сохранены', 'TV Skip settings saved'), 'success');
    } catch (err) {
      showToast(err instanceof Error ? err.message : tr('Ошибка сохранения', 'Save failed'), 'error');
    } finally {
      setBusy(false);
    }
  };

  const toggleCategory = (catId: string) => {
    setCategories((prev) =>
      prev.includes(catId) ? prev.filter((x) => x !== catId) : [...prev, catId],
    );
  };

  const running = Boolean(status?.running);

  return (
    <div class="tachyon-stream-card" data-tv-skip-panel-widget>
      <div class="ty-stack" style={{ gap: '6px' }}>
        <p class="ty-muted" style={{ margin: 0, fontSize: '12.5px' }}>
          {tr(
            'Встроенный сервис роутера (Pure Rust) подключается к YouTube на Smart TV или приставке через YouTube Lounge и перематывает спонсорские интеграции и рекламу без установки приложений на ТВ.',
            'Built-in Pure-Rust service connects to YouTube on your Smart TV or streaming box via YouTube Lounge and skips sponsor segments and ads without installing anything on the TV.',
          )}
        </p>
        <div class="tachyon-stream-tags">
          <span class="tachyon-stream-tag">{tr('Автопоиск Smart TV в LAN', 'LAN Smart TV Discovery')}</span>
          <span class="tachyon-stream-tag">{tr('Привязка по ТВ-коду', 'TV Code Pairing')}</span>
          <span class="tachyon-stream-tag">{tr('Пропуск сегментов и рекламы', 'Sponsor & Ad Skip')}</span>
        </div>
      </div>

      <div class="ty-row" style={{ justifyContent: 'space-between', flexWrap: 'wrap', gap: '8px' }}>
        <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
          <span class="tachyon-stream-tag">
            {running ? tr('Запущен', 'Running') : tr('Остановлен', 'Stopped')}
          </span>
          <span class="ty-muted ty-tabnum" style={{ fontSize: '12px' }}>
            {tr(
              `Пропущено сегментов: ${Number(status?.total_skipped_segments ?? 0)} · реклам: ${Number(status?.total_skipped_ads ?? 0)}`,
              `Skipped segments: ${Number(status?.total_skipped_segments ?? 0)} · ads: ${Number(status?.total_skipped_ads ?? 0)}`,
            )}
          </span>
        </div>
        <div class="ty-row" style={{ gap: '6px', flexWrap: 'wrap' }}>
          <button type="button" class="btn btn-sm" disabled={busy} onClick={() => void runAction(running ? 'stop' : 'start')}>
            {running ? tr('Остановить', 'Stop') : tr('Запустить', 'Start')}
          </button>
          <button type="button" class="btn btn-sm" disabled={busy} onClick={() => void runAction('restart')}>
            {tr('Перезапустить', 'Restart')}
          </button>
          <button type="button" class="btn btn-sm" disabled={busy} onClick={() => void discover()}>
            {tr('Найти ТВ в LAN', 'Discover LAN TVs')}
          </button>
          <button type="button" class="btn btn-sm" disabled={busy} onClick={() => void load()}>
            {tr('Обновить', 'Refresh')}
          </button>
        </div>
      </div>

      {discovered.length > 0 && (
        <div class="ty-stack" style={{ gap: '6px' }}>
          <strong style={{ fontSize: '12px' }}>{tr('Найденные телевизоры', 'Discovered TVs')}</strong>
          {discovered.map((tv, idx) => (
            <div key={tv.screen_id ?? tv.ip ?? idx} class="tachyon-stream-endpoint">
              <span style={{ fontSize: '12.5px' }}>
                {tv.name || tv.ip || tv.screen_id}
                {tv.ip ? <span class="ty-muted mono"> ({tv.ip})</span> : null}
              </span>
              {tv.screen_id ? (
                <button
                  type="button"
                  class="btn btn-sm btn-primary"
                  disabled={busy}
                  onClick={() => void pair({ screen_id: tv.screen_id, name: tv.name })}
                >
                  {tr('Подключить', 'Pair')}
                </button>
              ) : (
                <button
                  type="button"
                  class="btn btn-sm"
                  disabled={busy}
                  onClick={() => {
                    if (tv.name) setPairName(tv.name);
                    pairCodeRef.current?.focus();
                    showToast(
                      tr(
                        'Откройте YouTube на ТВ → Настройки → Связать по ТВ-коду и введите код ниже.',
                        'Open YouTube on TV → Settings → Link with TV code and enter it below.',
                      ),
                      'info',
                    );
                  }}
                >
                  {tr('Использовать ТВ-код', 'Use TV code')}
                </button>
              )}
            </div>
          ))}
        </div>
      )}

      <div class="ty-hint">
        {tr(
          'YouTube на ТВ → Настройки → Связать по ТВ-коду',
          'YouTube on TV → Settings → Link with TV code',
        )}
      </div>

      <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
        <input
          ref={pairCodeRef}
          type="text"
          class="ty-input"
          style={{ flex: '1 1 200px', width: 'auto' }}
          value={pairCode}
          placeholder={tr('ТВ-код (9–12 цифр, напр. 123 456 789)', 'TV code (9–12 digits, e.g. 123 456 789)')}
          onInput={(e) => {
            setPairCode((e.currentTarget as HTMLInputElement).value);
            if (pairError) setPairError('');
          }}
        />
        <input
          type="text"
          class="ty-input"
          style={{ flex: '1 1 160px', width: 'auto' }}
          value={pairName}
          placeholder={tr('Имя устройства (опционально)', 'Device name (optional)')}
          onInput={(e) => setPairName((e.currentTarget as HTMLInputElement).value)}
        />
        <button type="button" class="btn btn-sm btn-primary" disabled={busy || !pairCode.trim()} onClick={() => void pair()}>
          {tr('Привязать ТВ', 'Pair TV')}
        </button>
      </div>
      {pairError && (
        <div role="alert" class="tachyon-auth-error" style={{ fontSize: '12px' }}>
          {pairError}
        </div>
      )}

      {devices.length > 0 && (
        <div class="ty-stack">
          {devices.map((d) => (
            <div key={d.id} class="tachyon-stream-endpoint">
              <div class="ty-row" style={{ gap: '6px', flexWrap: 'wrap', fontSize: '12.5px' }}>
                <span>{d.name || d.ip || d.id}</span>
                <span class="tachyon-stream-tag">
                  {d.connected
                    ? d.playback_state || tr('Подключён', 'Connected')
                    : tr('Ожидание', 'Waiting')}
                </span>
                {d.channel_name && (
                  <span class="ty-muted" style={{ fontSize: '11.5px' }}>
                    · {d.channel_name}
                  </span>
                )}
                {(d.skipped_segments !== undefined || d.skipped_ads !== undefined) && (
                  <span class="ty-muted ty-tabnum" style={{ fontSize: '11.5px' }}>
                    {tr('сегментов', 'segments')}: {Number(d.skipped_segments ?? 0)} · {tr('реклам', 'ads')}: {Number(d.skipped_ads ?? 0)}
                  </span>
                )}
                {d.last_error && (
                  <span style={{ color: 'var(--danger)', fontSize: '11.5px' }}>
                    · {d.last_error}
                  </span>
                )}
              </div>
              <div class="ty-row" style={{ gap: '6px' }}>
                <button
                  type="button"
                  class="btn btn-sm"
                  disabled={busy}
                  onClick={() => void endpoints.tvSkip.toggleDevice({ id: d.id, enabled: !d.enabled }).then(load)}
                >
                  {d.enabled ? tr('Выкл', 'Disable') : tr('Вкл', 'Enable')}
                </button>
                <button
                  type="button"
                  class="btn btn-sm btn-danger"
                  disabled={busy}
                  onClick={() => void endpoints.tvSkip.deleteDevice({ id: d.id }).then(load)}
                >
                  {tr('Удалить', 'Delete')}
                </button>
              </div>
            </div>
          ))}
        </div>
      )}

      <div class="ty-stack" style={{ gap: '6px' }}>
        <strong style={{ fontSize: '12px' }}>{tr('Категории SponsorBlock', 'SponsorBlock categories')}</strong>
        <div class="tachyon-stream-settings-grid">
          {SPONSOR_CATEGORIES.map((cat) => (
            <label key={cat.id} class="ty-row" style={{ gap: '8px', fontSize: '12px' }}>
              <Switch
                checked={categories.includes(cat.id)}
                onChange={() => toggleCategory(cat.id)}
              />
              {tr(cat.ru, cat.en)}
            </label>
          ))}
        </div>
      </div>

      <div class="ty-row" style={{ gap: '16px', flexWrap: 'wrap' }}>
        <label class="ty-row" style={{ gap: '8px', fontSize: '12.5px' }}>
          <Switch checked={skipAds} onChange={setSkipAds} />
          {tr('Автопропуск рекламы', 'Auto-skip ads')}
        </label>
        <label class="ty-row" style={{ gap: '8px', fontSize: '12.5px' }}>
          <Switch checked={muteAds} onChange={setMuteAds} />
          {tr('Выключать звук во время непропускаемой рекламы', 'Mute audio during unskippable ads')}
        </label>
      </div>

      <div class="tachyon-stream-settings-grid">
        <label class="tachyon-auth-field">
          <span class="tachyon-auth-label">{tr('Мин. длина сегмента (сек)', 'Min segment length (s)')}</span>
          <input
            type="number"
            class="ty-input ty-tabnum"
            min={0}
            step={0.5}
            value={minSegSecs}
            onInput={(e) => setMinSegSecs((e.currentTarget as HTMLInputElement).value)}
          />
        </label>
        <label class="tachyon-auth-field">
          <span class="tachyon-auth-label">{tr('Упреждение пропуска (сек)', 'Skip lead time (s)')}</span>
          <input
            type="number"
            class="ty-input ty-tabnum"
            min={0}
            step={0.1}
            value={skipLeadSecs}
            onInput={(e) => setSkipLeadSecs((e.currentTarget as HTMLInputElement).value)}
          />
        </label>
        <label class="tachyon-auth-field">
          <span class="tachyon-auth-label">{tr('Белый список каналов', 'Whitelisted channels')}</span>
          <input
            type="text"
            class="ty-input"
            placeholder="Channel A, Channel B"
            value={whitelist}
            onInput={(e) => setWhitelist((e.currentTarget as HTMLInputElement).value)}
          />
        </label>
      </div>

      <div>
        <button type="button" class="btn btn-sm btn-primary" disabled={busy} onClick={() => void saveSettings()}>
          {tr('Сохранить настройки', 'Save settings')}
        </button>
      </div>
    </div>
  );
}

export function SmartDetectSectionsWidget() {
  useDraft();
  const sections = ((appStore.getState().store?.sections ?? []) as Array<{
    id: string;
    label?: string;
    action?: string;
    section_selection_mode?: string;
  }>).filter((s) => !['block', 'reject', 'bypass', 'direct', 'dns', 'desync', 'hosts'].includes(String(s.action ?? '').toLowerCase()));
  const raw = draftStore.getField('settings', 'smart_detect_sections');
  const selected = Array.isArray(raw) ? (raw as string[]) : [];

  const update = (next: string[]) => {
    draftStore.setField('settings', 'smart_detect_sections', next);
  };

  const toggle = (id: string) => {
    update(selected.includes(id) ? selected.filter((x) => x !== id) : [...selected, id]);
  };

  const move = (id: string, dir: -1 | 1) => {
    const idx = selected.indexOf(id);
    const target = idx + dir;
    if (idx < 0 || target < 0 || target >= selected.length) return;
    const next = [...selected];
    [next[idx], next[target]] = [next[target], next[idx]];
    update(next);
  };

  const ordered = [
    ...selected
      .map((id) => sections.find((s) => s.id === id))
      .filter((s): s is (typeof sections)[number] => Boolean(s)),
    ...sections.filter((s) => !selected.includes(s.id)),
  ];

  return (
    <div class="tachyon-settings-list-card">
      {ordered.length === 0 ? (
        <span class="ty-muted" style={{ fontSize: '12px' }}>
          {tr('Нет подходящих прокси-секций.', 'No eligible proxy sections found.')}
        </span>
      ) : (
        ordered.map((sec) => {
          const selIdx = selected.indexOf(sec.id);
          const isChecked = selIdx >= 0;
          return (
            <div key={sec.id} class="ty-row" style={{ justifyContent: 'space-between', gap: '8px' }}>
              <label class="ty-row" style={{ gap: '8px', fontSize: '12.5px' }}>
                <Switch checked={isChecked} onChange={() => toggle(sec.id)} />
                <span>{sec.label || sec.id}</span>
                {selIdx === 0 && (
                  <span class="badge badge-ok">#1</span>
                )}
                {(sec.section_selection_mode === 'urltest' ||
                  sec.section_selection_mode === 'priority' ||
                  sec.action === 'group') && (
                  <span class="tachyon-stream-tag">{tr('Группа', 'Group')}</span>
                )}
              </label>
              {isChecked && (
                <div class="ty-row" style={{ gap: '4px' }}>
                  <button
                    type="button"
                    class="btn btn-sm"
                    disabled={selIdx === 0}
                    aria-label={tr('Выше', 'Move up')}
                    onClick={() => move(sec.id, -1)}
                  >
                    ↑
                  </button>
                  <button
                    type="button"
                    class="btn btn-sm"
                    disabled={selIdx === selected.length - 1}
                    aria-label={tr('Ниже', 'Move down')}
                    onClick={() => move(sec.id, 1)}
                  >
                    ↓
                  </button>
                </div>
              )}
            </div>
          );
        })
      )}
    </div>
  );
}

interface DetectedDomain {
  domain: string;
  section_id?: string;
  section_label?: string;
  section?: string;
}

interface DetectedSkip {
  target: string;
  port: number;
  reason: string;
  detail?: string;
}

export function SmartDetectDomainsWidget() {
  const [domains, setDomains] = useState<DetectedDomain[]>([]);
  const [skips, setSkips] = useState<DetectedSkip[]>([]);
  const [showSkips, setShowSkips] = useState(false);
  const [probeDomain, setProbeDomain] = useState('');
  const [sectionFilter, setSectionFilter] = useState('all');
  const [search, setSearch] = useState('');
  const [expanded, setExpanded] = useState(true);
  const [expandedInit, setExpandedInit] = useState(false);
  const [showAll, setShowAll] = useState(false);
  const [busy, setBusy] = useState(false);

  const load = useCallback(async () => {
    try {
      const resp = await endpoints.smartDetect.status();
      const list = Array.isArray(resp.detected_domains)
        ? (resp.detected_domains as DetectedDomain[])
        : [];
      setDomains(list);
      setSkips(Array.isArray(resp.recent_skips) ? (resp.recent_skips as DetectedSkip[]) : []);
      if (!expandedInit) {
        setExpanded(list.length <= 12);
        setExpandedInit(true);
      }
    } catch {
      setDomains([]);
      setSkips([]);
    }
  }, [expandedInit]);

  useEffect(() => {
    void load();
  }, [load]);

  const sectionCounts = useMemo(() => {
    const counts = new Map<string, { label: string; count: number }>();
    for (const d of domains) {
      const key = d.section_id || d.section_label || d.section || 'other';
      const label = d.section_label || d.section || d.section_id || tr('Прочие', 'Other');
      const prev = counts.get(key);
      counts.set(key, { label, count: (prev?.count ?? 0) + 1 });
    }
    return Array.from(counts.entries());
  }, [domains]);

  const filtered = useMemo(() => {
    const q = search.trim().toLowerCase();
    return domains.filter((d) => {
      const key = d.section_id || d.section_label || d.section || 'other';
      if (sectionFilter !== 'all' && key !== sectionFilter) return false;
      if (q && !d.domain.toLowerCase().includes(q)) return false;
      return true;
    });
  }, [domains, sectionFilter, search]);

  const visibleList = showAll ? filtered : filtered.slice(0, 12);

  const probe = async () => {
    const dom = probeDomain.trim();
    if (!dom) return;
    setBusy(true);
    try {
      await endpoints.smartDetect.probe({ domain: dom, apply: true });
      setProbeDomain('');
      await load();
      showToast(tr(`Проверка завершена: ${dom}`, `Probe done: ${dom}`), 'success');
    } catch (err) {
      showToast(err instanceof Error ? err.message : tr('Ошибка проверки', 'Probe failed'), 'error');
    } finally {
      setBusy(false);
    }
  };

  const remove = async (d: DetectedDomain) => {
    setBusy(true);
    try {
      await endpoints.smartDetect.remove({
        section_id: d.section_id ?? d.section ?? '',
        domain: d.domain,
        exclude: false,
      });
      await load();
    } catch (err) {
      showToast(err instanceof Error ? err.message : tr('Ошибка удаления', 'Remove failed'), 'error');
    } finally {
      setBusy(false);
    }
  };

  const copyDomains = async () => {
    const text = filtered.map((d) => d.domain).join('\n');
    try {
      await navigator.clipboard?.writeText(text);
      showToast(tr('Список доменов скопирован', 'Domain list copied'), 'success');
    } catch {
      showToast(tr('Не удалось скопировать список', 'Failed to copy list'), 'error');
    }
  };

  return (
    <div class="tachyon-settings-list-card">
      <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
        <input
          type="text"
          class="ty-input"
          style={{ flex: '1 1 200px', width: 'auto' }}
          value={probeDomain}
          placeholder="example.com"
          onInput={(e) => setProbeDomain((e.currentTarget as HTMLInputElement).value)}
        />
        <button type="button" class="btn btn-sm" disabled={busy || !probeDomain.trim()} onClick={() => void probe()}>
          {tr('Проверить домен', 'Probe domain')}
        </button>
        {domains.length > 0 && (
          <>
            <button type="button" class="btn btn-sm" onClick={() => void copyDomains()}>
              {tr('Копировать', 'Copy')}
            </button>
            <button type="button" class="btn btn-sm" onClick={() => setExpanded((v) => !v)}>
              {expanded ? tr('Скрыть', 'Hide') : tr('Показать', 'Show')}
            </button>
          </>
        )}
      </div>

      {expanded && (
        <>
          {sectionCounts.length > 1 && (
            <div class="ty-row" style={{ gap: '6px', flexWrap: 'wrap' }}>
              <button
                type="button"
                class={`btn btn-sm ${sectionFilter === 'all' ? 'btn-primary' : ''}`}
                onClick={() => setSectionFilter('all')}
              >
                {tr('Все', 'All')} ({domains.length})
              </button>
              {sectionCounts.map(([key, meta]) => (
                <button
                  key={key}
                  type="button"
                  class={`btn btn-sm ${sectionFilter === key ? 'btn-primary' : ''}`}
                  onClick={() => setSectionFilter(key)}
                >
                  {meta.label} ({meta.count})
                </button>
              ))}
            </div>
          )}

          {domains.length > 6 && (
            <input
              type="text"
              class="ty-input"
              value={search}
              placeholder={tr('Фильтр доменов…', 'Filter domains…')}
              onInput={(e) => setSearch((e.currentTarget as HTMLInputElement).value)}
            />
          )}

          {filtered.length === 0 ? (
            <span class="ty-muted" style={{ fontSize: '12px' }}>
              {tr('Автоматически обнаруженных доменов пока нет.', 'No auto-detected domains yet.')}
            </span>
          ) : (
            <>
              <div class="ty-stack" style={{ gap: '6px' }}>
                {visibleList.map((d) => (
                  <div key={`${d.section_id ?? ''}-${d.domain}`} class="ty-snapshot-row">
                    <span class="mono" style={{ fontSize: '12.5px' }}>
                      {d.domain}{' '}
                      <span class="ty-muted">→ {d.section_label || d.section || d.section_id || '—'}</span>
                    </span>
                    <button type="button" class="btn btn-sm btn-danger" disabled={busy} onClick={() => void remove(d)}>
                      {tr('Удалить', 'Remove')}
                    </button>
                  </div>
                ))}
              </div>
              {filtered.length > 12 && (
                <button type="button" class="btn btn-sm" onClick={() => setShowAll((v) => !v)}>
                  {showAll
                    ? tr('Свернуть список', 'Show less')
                    : tr(`Показать все (+${filtered.length - 12})`, `Show all (+${filtered.length - 12})`)}
                </button>
              )}
            </>
          )}
          {skips.length > 0 && (
            <div class="ty-stack" style={{ gap: '4px', marginTop: '6px' }}>
              <button type="button" class="btn btn-sm" onClick={() => setShowSkips((v) => !v)}>
                {showSkips
                  ? tr(`Скрыть пропущенные порты (${skips.length})`, `Hide skipped ports (${skips.length})`)
                  : tr(`Пропущенные порты (${skips.length})`, `Skipped ports (${skips.length})`)}
              </button>
              {showSkips &&
                skips.slice(0, 12).map((s) => (
                  <div key={`${s.target}:${s.port}:${s.reason}`} class="ty-snapshot-row">
                    <span class="mono" style={{ fontSize: '12px' }}>
                      {s.target}:{s.port} <span class="ty-muted">· {s.reason}</span>
                    </span>
                  </div>
                ))}
            </div>
          )}
        </>
      )}
    </div>
  );
}
/* @tachyon-full-only:end */
