import { useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
import type { JsonRecord } from '../../api/types';
import { IconRefresh, IconShield, IconWarning } from '../../components/Icons';
import { Select } from '../../components/Select';
import { tr } from '../../i18n';
import { showToast } from '../../store/toastStore';
import { asBool, asRecord, asString } from '../dashboard/helpers';
import {
  MAX_AMNEZIA_COUNTRIES,
  formatUnixTime,
  parseAmneziaLocations,
  parseAmneziaMeta,
  type AmneziaLocation,
} from './types';

export interface AmneziaPremiumPanelProps {
  sourceId: string;
  isExisting: boolean;
  apiKey: string;
  endpoint: string;
  publicKey: string;
  protocol: string;
  countries: string[];
  metaRaw: unknown;
  onApiKeyChange: (val: string) => void;
  onEndpointChange: (val: string) => void;
  onPublicKeyChange: (val: string) => void;
  onProtocolChange: (val: string) => void;
  onCountriesChange: (next: string[]) => void;
  onMetaUpdate: (meta: JsonRecord) => void;
  onSynced?: () => void;
}

function extractHttpStatusHint(msg: string, resp?: JsonRecord): string {
  if (resp && typeof resp.http_status === 'number' && resp.http_status > 0) {
    return `HTTP ${resp.http_status}`;
  }
  const match = msg.match(/HTTP\s*(\d{3})/i);
  return match ? `HTTP ${match[1]}` : '';
}

export function AmneziaPremiumPanel({
  sourceId,
  isExisting,
  apiKey,
  endpoint,
  publicKey,
  protocol,
  countries,
  metaRaw,
  onApiKeyChange,
  onEndpointChange,
  onPublicKeyChange,
  onProtocolChange,
  onCountriesChange,
  onMetaUpdate,
  onSynced,
}: AmneziaPremiumPanelProps) {
  const [liveAccount, setLiveAccount] = useState(false);
  const [inspecting, setInspecting] = useState(false);
  const [syncing, setSyncing] = useState(false);
  const [errorMsg, setErrorMsg] = useState('');
  const [errorHint, setErrorHint] = useState('');
  const [infoSummary, setInfoSummary] = useState('');
  const [warnings, setWarnings] = useState<string[]>([]);
  const [customCountry, setCustomCountry] = useState('');
  const [discoveredLocations, setDiscoveredLocations] = useState<AmneziaLocation[]>(() => {
    const meta = parseAmneziaMeta(metaRaw);
    return meta?.locations ?? [];
  });

  const meta = parseAmneziaMeta(metaRaw);
  const locations = discoveredLocations.length > 0 ? discoveredLocations : meta?.locations ?? [];
  const selectedUpper = Array.from(
    new Set(countries.map((c) => c.trim().toUpperCase()).filter(Boolean)),
  ).slice(0, MAX_AMNEZIA_COUNTRIES);
  const limitReached = selectedUpper.length >= MAX_AMNEZIA_COUNTRIES;
  const nowUnix = Math.floor(Date.now() / 1000);
  const rateLimitedUntil = meta?.rate_limited_until_unix ?? 0;
  const cooldownSecs = rateLimitedUntil > nowUnix ? rateLimitedUntil - nowUnix : 0;

  const toggleCountry = (codeRaw: string) => {
    const code = codeRaw.trim().toUpperCase();
    if (!code) return;
    if (selectedUpper.includes(code)) {
      onCountriesChange(selectedUpper.filter((c) => c !== code));
      return;
    }
    if (selectedUpper.length >= MAX_AMNEZIA_COUNTRIES) {
      setErrorMsg(
        tr(
          `Можно выбрать не более ${MAX_AMNEZIA_COUNTRIES} стран за одну синхронизацию.`,
          `At most ${MAX_AMNEZIA_COUNTRIES} countries can be selected per sync.`,
        ),
      );
      return;
    }
    setErrorMsg('');
    onCountriesChange([...selectedUpper, code]);
  };

  const addCustomCountry = () => {
    const code = customCountry.trim().toUpperCase();
    if (!/^[A-Z]{2,3}$/.test(code)) return;
    toggleCountry(code);
    setCustomCountry('');
  };

  const isKeyRedacted = apiKey.trim() === '[REDACTED]';
  const isPubKeyRedacted = publicKey.trim() === '[REDACTED]';

  const handleInspect = async () => {
    const trimmedKey = apiKey.trim();
    if (!trimmedKey) {
      setErrorMsg(tr('Введите ключ подписки vpn://', 'Enter a vpn:// subscription key'));
      return;
    }
    if (trimmedKey === '[REDACTED]') {
      setErrorMsg('');
      setErrorHint('');
      setInfoSummary(
        tr(
          'Ключ уже сохранён на сервере. Используйте кнопку «Синхронизировать» ниже или вставьте новый ключ для проверки.',
          'Key is already saved on the server. Use Sync below or paste a new key to inspect it.',
        ),
      );
      return;
    }
    setInspecting(true);
    setErrorMsg('');
    setErrorHint('');
    setInfoSummary('');
    try {
      const trimmedPubKey = publicKey.trim();
      const resp = await endpoints.sources.amneziaInspect({
        key: trimmedKey,
        endpoint: endpoint.trim() || undefined,
        public_key:
          trimmedPubKey && trimmedPubKey !== '[REDACTED]' ? trimmedPubKey : undefined,
        fetch_account: liveAccount,
        source_id: isExisting ? sourceId : undefined,
      });
      if (!asBool(resp.ok, true)) {
        const msg = asString(resp.error, tr('Ошибка проверки ключа', 'Key inspection failed'));
        setErrorMsg(msg);
        setErrorHint(extractHttpStatusHint(msg, resp));
        return;
      }
      const info = asRecord(resp.info);
      const nextLocs = parseAmneziaLocations(info.available_countries);
      const nextMeta = asRecord(resp.meta);
      if (nextLocs.length > 0) {
        setDiscoveredLocations(nextLocs);
      } else {
        const metaLocs = parseAmneziaLocations(nextMeta.locations);
        if (metaLocs.length > 0) setDiscoveredLocations(metaLocs);
      }
      if (Object.keys(nextMeta).length > 0) {
        onMetaUpdate(nextMeta);
      }
      const ep = asString(info.api_endpoint) || endpoint.trim();
      const defProto = asString(info.default_protocol, 'auto');
      setInfoSummary(
        tr(
          `Ключ корректный · шлюз: ${ep || '—'} · протокол по умолчанию: ${defProto} · стран: ${nextLocs.length}`,
          `Key valid · gateway: ${ep || '—'} · default protocol: ${defProto} · countries: ${nextLocs.length}`,
        ),
      );
      showToast(tr('Ключ Amnezia Premium проверен', 'Amnezia Premium key inspected'), 'success');
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      setErrorMsg(msg);
      setErrorHint(extractHttpStatusHint(msg));
    } finally {
      setInspecting(false);
    }
  };

  const handleSync = async () => {
    if (!isExisting) {
      setErrorMsg(
        tr('Сначала сохраните источник, затем выполните синхронизацию.', 'Save the source first, then run sync.'),
      );
      return;
    }
    const safeCountries = selectedUpper.slice(0, MAX_AMNEZIA_COUNTRIES);
    setSyncing(true);
    setErrorMsg('');
    setErrorHint('');
    setWarnings([]);
    try {
      const trimmedKey = apiKey.trim();
      const trimmedPubKey = publicKey.trim();
      const resp = await endpoints.sources.amneziaSync({
        id: sourceId,
        key: trimmedKey && trimmedKey !== '[REDACTED]' ? trimmedKey : undefined,
        protocol: protocol || 'auto',
        countries: safeCountries,
        endpoint: endpoint.trim() || undefined,
        public_key:
          trimmedPubKey && trimmedPubKey !== '[REDACTED]' ? trimmedPubKey : undefined,
      });
      const respMeta = asRecord(resp.meta);
      if (Object.keys(respMeta).length > 0) {
        onMetaUpdate(respMeta);
      }
      if (!asBool(resp.ok, false)) {
        const msg = asString(resp.error, tr('Синхронизация не выполнена', 'Sync failed'));
        setErrorMsg(msg);
        setErrorHint(extractHttpStatusHint(msg, resp));
        return;
      }
      const nextWarnings = Array.isArray(resp.warnings)
        ? resp.warnings.map((w) => String(w))
        : [];
      setWarnings(nextWarnings);
      const count = typeof resp.node_count === 'number' ? resp.node_count : 0;
      showToast(
        tr(`Синхронизировано узлов: ${count}`, `Synced nodes: ${count}`),
        'success',
      );
      onSynced?.();
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      setErrorMsg(msg);
      setErrorHint(extractHttpStatusHint(msg));
    } finally {
      setSyncing(false);
    }
  };

  const displayError = errorMsg || meta?.last_error || '';
  const isCaptcha = /captcha|402/i.test(displayError);
  const isRateLimit = /rate.?limit|too many|429/i.test(displayError) || cooldownSecs > 0;

  return (
    <div class="ty-amnezia-card ty-stack" data-amnezia-panel>
      <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', gap: '8px', flexWrap: 'wrap' }}>
        <div style={{ display: 'flex', alignItems: 'center', gap: '8px' }}>
          <IconShield size={16} />
          <strong style={{ fontSize: '13.5px' }}>Amnezia Premium Gateway</strong>
        </div>
        <span class="tachyon-studio-badge tachyon-studio-badge--warning">
          {tr(
            `Макс. ${MAX_AMNEZIA_COUNTRIES} страны · без массового опроса`,
            `Max ${MAX_AMNEZIA_COUNTRIES} countries · no bulk polling`,
          )}
        </span>
      </div>

      <label class="ty-stack" style={{ gap: '4px' }}>
        <span style={{ fontSize: '12px', fontWeight: 500 }}>
          {tr('Ключ подписки (vpn://)', 'Subscription key (vpn://)')}
        </span>
        <textarea
          class="ty-input"
          data-field="amnezia_premium_key"
          rows={3}
          placeholder="vpn://..."
          value={apiKey}
          onInput={(e) => onApiKeyChange((e.currentTarget as HTMLTextAreaElement).value)}
        />
        {isKeyRedacted && (
          <span class="ty-muted" style={{ fontSize: '11.5px' }}>
            {tr(
              'Ключ сохранён на сервере (скрыт). Для проверки вставьте новый ключ или используйте «Синхронизировать».',
              'Key is saved on the server (redacted). Paste a new key to inspect or use Sync.',
            )}
          </span>
        )}
      </label>

      <label class="ty-stack" style={{ gap: '4px' }}>
        <span style={{ fontSize: '12px', fontWeight: 500 }}>
          {tr('Протокол', 'Protocol')}
        </span>
        <Select
          value={protocol || 'auto'}
          onChange={onProtocolChange}
          options={[
            { value: 'auto', label: tr('Авто (по умолчанию из ключа)', 'Auto (key default)') },
            { value: 'awg', label: 'AmneziaWG (AWG)' },
            { value: 'vless', label: 'VLESS / Xray' },
            { value: 'all', label: tr('Все доступные (только 1 страна)', 'All available (1 country only)') },
          ]}
        />
      </label>

      <details open={Boolean(endpoint.trim() || publicKey.trim())}>
        <summary style={{ cursor: 'pointer', fontSize: '12px', fontWeight: 600, color: 'var(--text2)' }}>
          {tr('Дополнительные настройки шлюза (опционально)', 'Advanced Gateway Overrides (Optional)')}
        </summary>
        <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(200px, 1fr))', gap: '8px', marginTop: '8px' }}>
          <label class="ty-stack" style={{ gap: '4px' }}>
            <span style={{ fontSize: '12px', fontWeight: 500 }}>
              {tr('API Endpoint (необязательно)', 'API Endpoint (optional)')}
            </span>
            <input
              type="text"
              class="ty-input"
              placeholder="https://..."
              value={endpoint}
              onInput={(e) => onEndpointChange((e.currentTarget as HTMLInputElement).value)}
            />
          </label>

          <label class="ty-stack" style={{ gap: '4px' }}>
            <span style={{ fontSize: '12px', fontWeight: 500 }}>
              {tr('Public Key (необязательно)', 'Public Key (optional)')}
            </span>
            <input
              type="text"
              class="ty-input"
              value={publicKey}
              placeholder={isPubKeyRedacted ? '[REDACTED]' : undefined}
              onInput={(e) => onPublicKeyChange((e.currentTarget as HTMLInputElement).value)}
            />
          </label>
        </div>
      </details>

      {protocol === 'all' && selectedUpper.length > 1 && (
        <div
          style={{
            padding: '8px 10px',
            borderRadius: 'var(--r-btn)',
            background: 'var(--warn-soft)',
            border: '1px solid var(--warn-border)',
            color: 'var(--warn)',
            fontSize: '12px',
          }}
        >
          {tr(
            'Режим «Все доступные» при нескольких странах автоматически ограничивается одним протоколом на страну.',
            'Protocol "All available" with multiple countries is restricted to one protocol per country.',
          )}
        </div>
      )}

      <div class="ty-stack" style={{ gap: '6px' }}>
        <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', flexWrap: 'wrap', gap: '6px' }}>
          <span style={{ fontSize: '12px', fontWeight: 500 }}>
            {tr(
              `Выберите страны (${selectedUpper.length}/${MAX_AMNEZIA_COUNTRIES})`,
              `Select countries (${selectedUpper.length}/${MAX_AMNEZIA_COUNTRIES})`,
            )}
          </span>
          <span class="ty-muted" style={{ fontSize: '11.5px' }}>
            {tr(
              'Автообновление отключено для защиты подписки от ограничений шлюза.',
              'Scheduled refresh is disabled to avoid gateway rate limits.',
            )}
          </span>
        </div>

        {locations.length > 0 && (
          <div style={{ display: 'flex', flexWrap: 'wrap', gap: '6px' }}>
            {locations.map((loc) => {
              const active = selectedUpper.includes(loc.country_code);
              const blocked = !active && limitReached;
              return (
                <button
                  key={loc.country_code}
                  type="button"
                  class={`btn btn-sm${active ? ' btn-primary' : ''}`}
                  data-amz-country={loc.country_code}
                  aria-pressed={active ? 'true' : 'false'}
                  disabled={blocked}
                  title={
                    blocked
                      ? tr(`Лимит ${MAX_AMNEZIA_COUNTRIES} страны`, `Limit ${MAX_AMNEZIA_COUNTRIES} countries`)
                      : `${loc.country_name} (${loc.protocols.join(', ') || 'auto'})`
                  }
                  onClick={() => toggleCountry(loc.country_code)}
                >
                  <span>{loc.country_code}</span>
                  <span style={{ opacity: 0.78, fontSize: '11px' }}>{loc.country_name}</span>
                </button>
              );
            })}
          </div>
        )}

        <div style={{ display: 'flex', alignItems: 'center', gap: '6px', flexWrap: 'wrap' }}>
          <input
            type="text"
            class="ty-input"
            style={{ maxWidth: '140px', textTransform: 'uppercase' }}
            placeholder="DE, NL"
            maxLength={3}
            disabled={limitReached}
            value={customCountry}
            onInput={(e) => setCustomCountry((e.currentTarget as HTMLInputElement).value)}
          />
          <button
            type="button"
            class="btn btn-sm"
            disabled={limitReached || !customCountry.trim()}
            onClick={addCustomCountry}
          >
            {tr('Добавить код', 'Add code')}
          </button>
          {selectedUpper.length > 0 && (
            <span class="ty-muted" style={{ fontSize: '12px' }}>
              {tr('Выбрано:', 'Selected:')} {selectedUpper.join(', ')}
            </span>
          )}
        </div>
      </div>

      <div style={{ display: 'flex', alignItems: 'center', flexWrap: 'wrap', gap: '8px' }}>
        <label style={{ display: 'inline-flex', alignItems: 'center', gap: '6px', fontSize: '12px', cursor: 'pointer' }}>
          <input
            type="checkbox"
            checked={liveAccount}
            onChange={(e) => setLiveAccount((e.currentTarget as HTMLInputElement).checked)}
          />
          <span>{tr('Запросить статус аккаунта', 'Query live account status')}</span>
        </label>

        <button
          type="button"
          class="btn btn-sm"
          disabled={inspecting}
          onClick={() => void handleInspect()}
        >
          <IconSearchDot />
          <span>{inspecting ? tr('Проверка…', 'Inspecting…') : tr('Проверить ключ', 'Inspect key')}</span>
        </button>

        <button
          type="button"
          class="btn btn-primary btn-sm"
          data-amz-sync
          disabled={syncing || cooldownSecs > 0 || !isExisting}
          title={
            !isExisting
              ? tr('Сначала сохраните источник', 'Save the source first')
              : undefined
          }
          onClick={() => void handleSync()}
        >
          <IconRefresh size={13} />
          <span>
            {syncing
              ? tr('Синхронизация…', 'Syncing…')
              : cooldownSecs > 0
                ? tr(`Ожидание ${cooldownSecs}с`, `Cooldown ${cooldownSecs}s`)
                : tr('Синхронизировать', 'Sync')}
          </span>
        </button>
      </div>

      {infoSummary && (
        <div
          style={{
            padding: '8px 10px',
            borderRadius: 'var(--r-btn)',
            background: 'var(--accent-soft)',
            border: '1px solid var(--accent-ring)',
            fontSize: '12px',
          }}
        >
          {infoSummary}
        </div>
      )}

      {meta && (meta.subscription_status || meta.end_date || meta.last_sync_unix) && (
        <div style={{ display: 'flex', flexWrap: 'wrap', gap: '10px', fontSize: '12px' }} class="ty-muted">
          {meta.subscription_status && (
            <span>
              {tr('Статус:', 'Status:')} <strong>{meta.subscription_status}</strong>
            </span>
          )}
          {meta.end_date && (
            <span>
              {tr('До:', 'Expires:')} <strong>{meta.end_date}</strong>
            </span>
          )}
          {typeof meta.active_device_count === 'number' && (
            <span>
              {tr('Устройств:', 'Devices:')}{' '}
              <strong>
                {meta.active_device_count}
                {typeof meta.max_device_count === 'number' ? `/${meta.max_device_count}` : ''}
              </strong>
            </span>
          )}
          {meta.last_sync_unix ? (
            <span>
              {tr('Синхр.:', 'Synced:')} {formatUnixTime(meta.last_sync_unix)}
            </span>
          ) : null}
        </div>
      )}

      {warnings.length > 0 && (
        <div
          style={{
            padding: '8px 10px',
            borderRadius: 'var(--r-btn)',
            background: 'var(--warn-soft)',
            border: '1px solid var(--warn-border)',
            color: 'var(--warn)',
            fontSize: '12px',
          }}
        >
          {warnings.join(' · ')}
        </div>
      )}

      {displayError && (
        <div
          role="alert"
          style={{
            display: 'flex',
            alignItems: 'flex-start',
            gap: '8px',
            padding: '8px 10px',
            borderRadius: 'var(--r-btn)',
            background: 'var(--danger-soft)',
            border: '1px solid var(--danger-border)',
            color: 'var(--danger)',
            fontSize: '12px',
          }}
        >
          <IconWarning size={14} />
          <div style={{ display: 'flex', flexDirection: 'column', gap: '2px' }}>
            <strong style={{ fontSize: '12px' }}>
              {isCaptcha
                ? tr('Требуется проверка captcha на шлюзе', 'Gateway captcha verification required')
                : isRateLimit
                  ? tr('Превышен лимит запросов шлюза', 'Gateway rate limit reached')
                  : tr('Ошибка Amnezia Premium', 'Amnezia Premium error')}
              {errorHint ? ` (${errorHint})` : ''}
            </strong>
            <span>{displayError}</span>
          </div>
        </div>
      )}
    </div>
  );
}

function IconSearchDot() {
  return (
    <span
      aria-hidden="true"
      style={{
        display: 'inline-block',
        width: '7px',
        height: '7px',
        borderRadius: '999px',
        background: 'currentColor',
      }}
    />
  );
}
