import { useEffect, useMemo, useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
import type { JsonRecord } from '../../api/types';
import { FormRow, SwitchRow } from '../../components/FormRow';
import { IconCopy, IconQrCode, IconRefresh } from '../../components/Icons';
import { ModalActions } from '../../components/Modal';
import { Select } from '../../components/Select';
import { Switch } from '../../components/Switch';
import { qrSvgDataUri } from '../../helpers/qr';
import { tr } from '../../i18n';
import { showToast } from '../../store/toastStore';
import { asBool, asNumber, asRecord, asString } from '../dashboard/helpers';
import { entityId, entityLabel, parseStringList } from '../routes/types';
import { copyToClipboard, isRedactedValue } from './types';

export interface ServerSubscriptionModalProps {
  settings: JsonRecord;
  servers: JsonRecord[];
  onClose: () => void;
  onSaved: () => void;
}

function generateSubTokenHex(): string {
  const bytes = new Uint8Array(32);
  if (typeof crypto !== 'undefined' && typeof crypto.getRandomValues === 'function') {
    crypto.getRandomValues(bytes);
  } else {
    for (let i = 0; i < bytes.length; i++) {
      bytes[i] = Math.floor(Math.random() * 256);
    }
  }
  return Array.from(bytes, (b) => b.toString(16).padStart(2, '0')).join('');
}

function buildPreviewUrl(opts: {
  scheme: string;
  host: string;
  port: number;
  format: string;
  token: string;
}): string {
  const cleanHost = opts.host.trim();
  if (!cleanHost || !opts.port || opts.port < 1 || opts.port > 65535) return '';
  const fmtHost =
    cleanHost.includes(':') && !cleanHost.startsWith('[') ? `[${cleanHost}]` : cleanHost;
  const defaultPort = opts.scheme === 'http' ? 80 : 443;
  const portPart = opts.port === defaultPort ? '' : `:${opts.port}`;
  const tokDisplay = !opts.token || isRedactedValue(opts.token) ? '<TOKEN>' : opts.token;
  const query = opts.format === 'plain' ? '?format=plain' : '';
  return `${opts.scheme}://${fmtHost}${portPart}/sub/${tokDisplay}${query}`;
}

export function ServerSubscriptionModal({
  settings,
  servers,
  onClose,
  onSaved,
}: ServerSubscriptionModalProps) {
  const defaultHost = useMemo(() => {
    const saved = asString(settings.server_subscription_host).trim();
    if (saved) return saved;
    const fromServer = servers
      .map((s) => asString(s.public_host).trim())
      .find(Boolean);
    if (fromServer) return fromServer;
    return typeof window !== 'undefined' ? window.location.hostname : '';
  }, [settings.server_subscription_host, servers]);

  const [enabled, setEnabled] = useState(() =>
    settings.server_subscription_enabled === undefined
      ? true
      : asBool(settings.server_subscription_enabled, true),
  );
  const [host, setHost] = useState(defaultHost);
  const [scheme, setScheme] = useState(() =>
    asString(settings.server_subscription_scheme, 'https') === 'http' ? 'http' : 'https',
  );
  const [port, setPort] = useState(() =>
    String(asNumber(settings.server_subscription_port, 443) || 443),
  );
  const [format, setFormat] = useState(() =>
    asString(settings.server_subscription_format, 'base64') === 'plain' ? 'plain' : 'base64',
  );
  const [title, setTitle] = useState(() => asString(settings.server_subscription_title, ''));
  const [includeAll, setIncludeAll] = useState(
    () => asString(settings.server_subscription_mode, 'all') !== 'selected',
  );
  const [selectedIds, setSelectedIds] = useState<string[]>(() =>
    parseStringList(settings.server_subscription_servers),
  );
  const [rotatedToken, setRotatedToken] = useState('');
  const [qrVisible, setQrVisible] = useState(false);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState('');

  const [subWanEnabled, setSubWanEnabled] = useState(() =>
    asBool(settings.server_sub_wan_enabled, false),
  );
  const [subWanDomain, setSubWanDomain] = useState(() =>
    asString(settings.server_sub_wan_domain) || defaultHost,
  );
  const [subWanPort, setSubWanPort] = useState(() =>
    String(asNumber(settings.server_sub_wan_port, 8449) || 8449),
  );
  const [subWanCert, setSubWanCert] = useState(() =>
    asString(settings.server_sub_wan_cert, ''),
  );
  const [subWanKey, setSubWanKey] = useState(() =>
    asString(settings.server_sub_wan_key, ''),
  );
  const [subWanStatusText, setSubWanStatusText] = useState('');
  const [subWanBusy, setSubWanBusy] = useState(false);

  useEffect(() => {
    let active = true;
    endpoints.servers
      .subWanStatus?.()
      ?.then((res) => {
        if (!active || !res) return;
        const sw = asRecord(res.sub_wan);
        setSubWanEnabled(asBool(sw.enabled, false));
        if (asString(sw.domain)) setSubWanDomain(asString(sw.domain));
        if (asNumber(sw.port, 0)) setSubWanPort(String(asNumber(sw.port, 8449)));
        if (asString(sw.cert_path)) setSubWanCert(asString(sw.cert_path));
        if (asString(sw.key_path)) setSubWanKey(asString(sw.key_path));
        const issues = Array.isArray(sw.issues) ? sw.issues.map(String) : [];
        if (issues.length > 0) {
          setSubWanStatusText(
            tr('Проверка: {issues}', 'Preflight: {issues}').replace('{issues}', issues.join('; ')),
          );
        } else if (asBool(sw.enabled, false)) {
          setSubWanStatusText(
            tr('Активно: {url}', 'Active: {url}').replace('{url}', asString(sw.wan_url)),
          );
        } else {
          setSubWanStatusText(tr('Готово (сейчас отключено)', 'Preflight OK (currently disabled)'));
        }
      })
      .catch(() => null);
    return () => {
      active = false;
    };
  }, []);

  const handleApplySubWan = async () => {
    setSubWanBusy(true);
    try {
      const res = await endpoints.servers.subWanApply({
        enabled: subWanEnabled,
        domain: subWanDomain.trim(),
        port: Number(subWanPort) || 8449,
        cert_path: subWanCert.trim(),
        key_path: subWanKey.trim(),
      });
      const sw = asRecord(res.sub_wan);
      setSubWanStatusText(
        subWanEnabled
          ? tr('Публикация применена: {url}', 'Isolated WAN HTTPS listener applied: {url}').replace(
              '{url}',
              asString(sw.wan_url),
            )
          : tr('Публикация подписок отключена', 'WAN HTTPS subscription listener disabled.'),
      );
      showToast(tr('Настройки Sub-WAN сохранены', 'Sub-WAN settings applied'), 'success');
    } catch (err) {
      const msg = err instanceof Error ? err.message : tr('Ошибка Sub-WAN', 'Sub-WAN error');
      setSubWanStatusText(msg);
      showToast(msg, 'error');
    } finally {
      setSubWanBusy(false);
    }
  };

  const UNSUPPORTED_SUB_PROTOS = new Set(['json_inbound', 'tailscale']);

  const availableServers = useMemo(
    () => servers.filter((s) => Boolean(entityId(s))),
    [servers],
  );

  const rawExistingToken = asString(settings.server_subscription_token, '');
  const tokenIsRedacted = isRedactedValue(rawExistingToken);
  const effectiveTokenForPreview = rotatedToken || rawExistingToken;

  const previewUrl = buildPreviewUrl({
    scheme,
    host,
    port: Number(port) || 443,
    format,
    token: effectiveTokenForPreview,
  });

  const canShowQr = Boolean(previewUrl && (!tokenIsRedacted || rotatedToken));
  const qrSrc = qrVisible && canShowQr ? qrSvgDataUri(previewUrl) : '';

  const toggleServerId = (srvId: string) => {
    setSelectedIds((prev) =>
      prev.includes(srvId) ? prev.filter((id) => id !== srvId) : [...prev, srvId],
    );
  };

  const handleRotateToken = () => {
    setRotatedToken(generateSubTokenHex());
    showToast(
      tr(
        'Новый токен сгенерирован. Нажмите «Сохранить» для активации.',
        'New token generated. Click Save to activate.',
      ),
      'info',
    );
  };

  const handleSave = async () => {
    const portNum = Math.floor(Number(port) || 0);
    if (portNum < 1 || portNum > 65535) {
      setError(tr('Порт должен быть от 1 до 65535', 'Port must be between 1 and 65535'));
      return;
    }
    const mode = includeAll ? 'all' : 'selected';
    const chosenServers = includeAll
      ? availableServers
          .filter((s) => asBool(s.enabled, true))
          .map((s) => entityId(s))
      : selectedIds;

    if (enabled && (!host.trim() || chosenServers.length === 0)) {
      setError(
        tr(
          'Укажите публичный хост и выберите хотя бы один активный сервер',
          'Enter a public host and select at least one enabled server',
        ),
      );
      return;
    }

    setSaving(true);
    setError('');
    try {
      // Never send server_subscription_token or "[REDACTED]" to /api/settings/save
      const regularSettings: JsonRecord = {
        server_subscription_enabled: enabled,
        server_subscription_host: host.trim(),
        server_subscription_port: portNum,
        server_subscription_scheme: scheme,
        server_subscription_format: format,
        server_subscription_title: title.trim(),
        server_subscription_mode: mode,
        server_subscription_servers: includeAll ? [] : selectedIds,
      };
      await endpoints.config.saveSettings(regularSettings);

      // Rotate secret token separately via /api/settings/secrets only when explicitly changed
      const cleanToken = rotatedToken.trim();
      if (cleanToken && !isRedactedValue(cleanToken)) {
        await endpoints.secrets.save({
          server_subscription_token: cleanToken,
        });
      }

      showToast(tr('Настройки подписки сохранены', 'Subscription settings saved'), 'success');
      onSaved();
      onClose();
    } catch (err) {
      setError(
        err instanceof Error
          ? err.message
          : tr('Ошибка сохранения подписки', 'Failed to save subscription settings'),
      );
    } finally {
      setSaving(false);
    }
  };

  return (
    <div class="ty-stack">
      <p class="ty-muted" style={{ margin: 0, fontSize: '12.5px' }}>
        {tr(
          'Одна ссылка объединяет активные серверы и обновляет их на клиентах.',
          'One link bundles active servers and updates clients.',
        )}
      </p>

      {error && (
        <div class="ty-form-row__error" role="alert">
          {error}
        </div>
      )}

      <div class="ty-form-row ty-form-row--switch">
        <label class="ty-form-row__label" for="ty-sub-enabled">
          {tr('Включить общую подписку', 'Enable subscription')}
        </label>
        <div class="ty-form-row__control">
          <Switch id="ty-sub-enabled" checked={enabled} onChange={setEnabled} />
        </div>
      </div>

      <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
        <div class="ty-form-row" style={{ flex: 2, minWidth: '170px' }}>
          <label class="ty-form-row__label" for="ty-sub-host">
            {tr('Публичный хост / домен', 'Public host')}
          </label>
          <input
            id="ty-sub-host"
            data-sub-host="true"
            type="text"
            class="ty-input mono"
            value={host}
            placeholder="vpn.example.com"
            onInput={(ev) => setHost((ev.currentTarget as HTMLInputElement).value)}
          />
        </div>
        <div class="ty-form-row" style={{ flex: 1, minWidth: '100px' }}>
          <label class="ty-form-row__label" for="ty-sub-scheme">
            {tr('Схема', 'Scheme')}
          </label>
          <Select
            id="ty-sub-scheme"
            value={scheme}
            options={[
              { value: 'https', label: 'HTTPS' },
              { value: 'http', label: 'HTTP' },
            ]}
            onChange={setScheme}
          />
        </div>
        <div class="ty-form-row" style={{ flex: 1, minWidth: '90px' }}>
          <label class="ty-form-row__label" for="ty-sub-port">
            {tr('Порт', 'Port')}
          </label>
          <input
            id="ty-sub-port"
            data-sub-port="true"
            type="number"
            min={1}
            max={65535}
            class="ty-input ty-tabnum"
            value={port}
            onInput={(ev) => setPort((ev.currentTarget as HTMLInputElement).value)}
          />
        </div>
      </div>

      <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
        <div class="ty-form-row" style={{ flex: 1, minWidth: '140px' }}>
          <label class="ty-form-row__label" for="ty-sub-format">
            {tr('Формат', 'Format')}
          </label>
          <Select
            id="ty-sub-format"
            value={format}
            options={[
              { value: 'base64', label: 'Base64' },
              { value: 'plain', label: tr('Список ссылок (plain)', 'Connection URLs (text)') },
            ]}
            onChange={setFormat}
          />
        </div>
        <div class="ty-form-row" style={{ flex: 1, minWidth: '140px' }}>
          <label class="ty-form-row__label" for="ty-sub-title">
            {tr('Название подписки', 'Subscription title')}
          </label>
          <input
            id="ty-sub-title"
            type="text"
            class="ty-input"
            value={title}
            placeholder="Tachyon Router"
            onInput={(ev) => setTitle((ev.currentTarget as HTMLInputElement).value)}
          />
        </div>
      </div>

      <div class="fkp-server-info-modal__warning" role="status" data-sub-wan-cert-notice="true">
        {tr(
          'Публичный адрес должен указывать на endpoint подписки этого роутера. Для HTTPS требуется действующий сертификат. Эта настройка не открывает порты WAN и не публикует панель.',
          "The public address must reach this router's subscription endpoint. HTTPS needs a valid certificate. This setting does not open WAN ports or publish the panel.",
        )}
      </div>

      <div class="ty-form-row ty-form-row--switch">
        <label class="ty-form-row__label" for="ty-sub-all">
          {tr('Включать все активные серверы', 'Include all enabled servers')}
        </label>
        <div class="ty-form-row__control">
          <Switch id="ty-sub-all" checked={includeAll} onChange={setIncludeAll} />
        </div>
      </div>

      {!includeAll && (
        <div class="ty-device-card" style={{ gap: '6px' }}>
          <strong style={{ fontSize: '12.5px' }}>
            {tr('Выбранные серверы', 'Selected servers')}
          </strong>
          {availableServers.map((srv) => {
            const srvId = entityId(srv);
            const srvProto = asString(srv.protocol).toLowerCase();
            const isMieruJson =
              srvProto === 'json_inbound' &&
              asString((asRecord(srv.json_inbound)).type || srv.raw_json).toLowerCase().includes('mieru');
            const unsupported = UNSUPPORTED_SUB_PROTOS.has(srvProto) && !isMieruJson;
            const active = asBool(srv.enabled, true);
            const checked = selectedIds.includes(srvId);
            return (
              <label key={srvId} class="ty-row" style={{ gap: '8px', cursor: unsupported || !active ? 'not-allowed' : 'pointer', opacity: unsupported ? 0.65 : 1 }}>
                <input
                  type="checkbox"
                  checked={checked}
                  disabled={!active || unsupported}
                  onChange={() => toggleServerId(srvId)}
                />
                <span>
                  {entityLabel(srv)} — {asString(srv.protocol).toUpperCase()}
                  {!active ? ` (${tr('отключён', 'disabled')})` : ''}
                  {unsupported
                    ? ` [${tr('не поддерживается в подписке', 'unsupported in subscription')}]`
                    : ''}
                </span>
              </label>
            );
          })}
        </div>
      )}

      <div class="ty-form-row">
        <label class="ty-form-row__label">
          {tr('URL подписки', 'Subscription URL')}
        </label>
        <input
          type="text"
          class="ty-input mono"
          readOnly
          value={previewUrl}
        />
        {tokenIsRedacted && !rotatedToken && (
          <div class="ty-form-row__desc">
            {tr(
              'Токен скрыт ([REDACTED]) и сохраняется без изменений. Нажмите «Сменить токен» для нового URL.',
              'Token is hidden ([REDACTED]) and preserved on save. Click "Rotate token" for a new URL.',
            )}
          </div>
        )}
      </div>

      <div class="ty-row" style={{ gap: '6px', flexWrap: 'wrap' }}>
        <button
          type="button"
          class="btn btn-sm"
          disabled={!canShowQr}
          title={!canShowQr && previewUrl ? tr('Токен скрыт; нажмите «Сменить токен», чтобы скопировать полный URL', 'Token redacted; rotate token to copy the full URL') : undefined}
          onClick={() =>
            void copyToClipboard(previewUrl).then((ok) =>
              showToast(
                ok ? tr('URL скопирован', 'URL copied') : tr('Не удалось скопировать', 'Copy failed'),
                ok ? 'success' : 'error',
              ),
            )
          }
        >
          <IconCopy size={13} />
          <span>{tr('Копировать', 'Copy')}</span>
        </button>
        <button
          type="button"
          class="btn btn-sm"
          disabled={!canShowQr}
          onClick={() => setQrVisible((v) => !v)}
        >
          <IconQrCode size={13} />
          <span>{tr('QR-код', 'QR code')}</span>
        </button>
        <button
          type="button"
          class="btn btn-sm"
          onClick={handleRotateToken}
        >
          <IconRefresh size={13} />
          <span>{tr('Сменить токен', 'Rotate token')}</span>
        </button>
      </div>

      {qrSrc && (
        <div class="ty-row" style={{ justifyContent: 'center' }}>
          <div class="ty-qr-frame">
            <img src={qrSrc} alt="QR" width={180} height={180} />
          </div>
        </div>
      )}

      <details class="ty-device-card" data-sub-wan-details="true" style={{ gap: '8px' }}>
        <summary style={{ cursor: 'pointer', fontWeight: 600 }}>
          {tr(
            'Публикация подписок по HTTPS из WAN (изолированный uHTTPd + fw4)',
            'OpenWrt WAN HTTPS Publication (isolated uHTTPd + fw4)',
          )}
        </summary>
        <p class="ty-muted" style={{ margin: '6px 0 0', fontSize: '12px' }}>
          {tr(
            'Публикует ТОЛЬКО /sub/<token> по HTTPS на отдельном изолированном слушателе и точечном правиле fw4. Панель, API и ubus остаются закрытыми из WAN.',
            'Publishes ONLY /sub/<token> over HTTPS on a separate isolated listener and targeted fw4 port rule. Panel, API, and ubus remain blocked from WAN.',
          )}
        </p>
        <SwitchRow
          id="ty-sub-wan-enabled"
          label={tr('Включить изолированную публикацию HTTPS', 'Enable isolated WAN HTTPS publication')}
          checked={subWanEnabled}
          onChange={setSubWanEnabled}
        />
        <div class="ty-row ty-g8 ty-fw">
          <FormRow
            htmlFor="ty-sub-wan-domain"
            label={tr('Внешний домен', 'External domain')}
            desc={tr('Доменное имя или DDNS, для которого выпущен TLS-сертификат.', 'Domain name or DDNS matching the TLS certificate.')}
            className="ty-flex-2"
          >
            <input
              id="ty-sub-wan-domain"
              type="text"
              class="ty-input mono"
              style={{ minWidth: '160px' }}
              placeholder="sub.example.com"
              value={subWanDomain}
              onInput={(ev) => setSubWanDomain((ev.currentTarget as HTMLInputElement).value)}
            />
          </FormRow>
          <FormRow
            htmlFor="ty-sub-wan-port"
            label={tr('HTTPS-порт', 'HTTPS port')}
            desc={tr('Порт изолированного HTTPS-слушателя (по умолчанию 8449).', 'Port for the isolated HTTPS subscription listener (default 8449).')}
          >
            <input
              id="ty-sub-wan-port"
              type="number"
              min={443}
              max={65535}
              class="ty-input ty-tabnum"
              style={{ maxWidth: '110px' }}
              value={subWanPort}
              onInput={(ev) => setSubWanPort((ev.currentTarget as HTMLInputElement).value)}
            />
          </FormRow>
        </div>
        <div class="ty-row ty-g8 ty-fw">
          <FormRow
            htmlFor="ty-sub-wan-cert"
            label={tr('TLS-сертификат (PEM)', 'TLS certificate path (PEM)')}
            desc={tr('Путь на роутере к цепочке сертификатов (fullchain.cer / .crt).', 'Path on the router to the certificate chain (fullchain.cer / .crt).')}
            className="ty-flex-1"
          >
            <input
              id="ty-sub-wan-cert"
              type="text"
              class="ty-input mono"
              style={{ minWidth: '180px' }}
              placeholder="/etc/acme/example.com/fullchain.cer"
              value={subWanCert}
              onInput={(ev) => setSubWanCert((ev.currentTarget as HTMLInputElement).value)}
            />
          </FormRow>
          <FormRow
            htmlFor="ty-sub-wan-key"
            label={tr('Приватный ключ TLS (PEM)', 'TLS private key path (PEM)')}
            desc={tr('Путь на роутере к приватному ключу сертификата (.key).', 'Path on the router to the TLS private key (.key).')}
            className="ty-flex-1"
          >
            <input
              id="ty-sub-wan-key"
              type="text"
              class="ty-input mono"
              style={{ minWidth: '180px' }}
              placeholder="/etc/acme/example.com/example.com.key"
              value={subWanKey}
              onInput={(ev) => setSubWanKey((ev.currentTarget as HTMLInputElement).value)}
            />
          </FormRow>
        </div>
        <div class="ty-row" style={{ justifyContent: 'space-between', flexWrap: 'wrap', gap: '8px' }}>
          <span class="ty-muted ty-f12">{subWanStatusText}</span>
          <button
            type="button"
            class="btn btn-sm btn-primary"
            disabled={subWanBusy}
            onClick={() => void handleApplySubWan()}
          >
            {tr('Применить Sub-WAN', 'Apply WAN HTTPS listener')}
          </button>
        </div>
      </details>

      <ModalActions>
        <button type="button" class="btn" onClick={onClose}>
          {tr('Отмена', 'Cancel')}
        </button>
        <button type="button" class="btn btn-primary" disabled={saving} onClick={() => void handleSave()}>
          {tr('Сохранить', 'Save')}
        </button>
      </ModalActions>
    </div>
  );
}
