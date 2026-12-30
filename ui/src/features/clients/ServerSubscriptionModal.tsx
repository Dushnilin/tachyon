import { useMemo, useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
import type { JsonRecord } from '../../api/types';
import { IconCopy, IconQrCode, IconRefresh } from '../../components/Icons';
import { ModalActions } from '../../components/Modal';
import { Select } from '../../components/Select';
import { Switch } from '../../components/Switch';
import { qrSvgDataUri } from '../../helpers/qr';
import { tr } from '../../i18n';
import { showToast } from '../../store/toastStore';
import { asBool, asNumber, asString } from '../dashboard/helpers';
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
            const unsupported = UNSUPPORTED_SUB_PROTOS.has(srvProto);
            const active = asBool(srv.enabled, true);
            const checked = selectedIds.includes(srvId);
            return (
              <label key={srvId} class="ty-row" style={{ gap: '8px', cursor: 'pointer' }}>
                <input
                  type="checkbox"
                  checked={checked}
                  disabled={!active}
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
          disabled={!previewUrl}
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
