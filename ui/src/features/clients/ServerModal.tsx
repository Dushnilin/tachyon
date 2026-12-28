import { useMemo, useRef, useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
import type { JsonRecord } from '../../api/types';
import { IconEye, IconRefresh, IconZap } from '../../components/Icons';
import { ModalActions } from '../../components/Modal';
import { Select } from '../../components/Select';
import { Switch } from '../../components/Switch';
import { tr } from '../../i18n';
import { showToast } from '../../store/toastStore';
import { asBool, asNumber, asString } from '../dashboard/helpers';
import { entityId, entityLabel, makeId, parseStringList } from '../routes/types';
import {
  REDACTED_SENTINEL,
  SERVER_PROTOCOL_OPTIONS,
  SERVER_SECRET_FIELDS,
  SERVER_TRANSPORT_OPTIONS,
  SS_METHOD_OPTIONS,
  isRedactedValue,
} from './types';

export interface ServerModalProps {
  initial?: JsonRecord | null;
  sections: JsonRecord[];
  onClose: () => void;
  onSaved: () => void;
}

const NUMERIC_U16_U32_U64_FIELDS = [
  'listen_port',
  'public_port',
  'vmess_alter_id',
  'reality_handshake_server_port',
  'kcp_mtu',
  'kcp_tti',
  'kcp_uplink_capacity',
  'kcp_downlink_capacity',
  'kcp_read_buffer_size',
  'kcp_write_buffer_size',
  'tewfai_mtu',
  'tewfai_max_streams',
  'wdtt_raw_port',
  'wdtt_mtu',
  'hysteria2_up_mbps',
  'hysteria2_down_mbps',
  'shadowtls_handshake_server_port',
  'shadowtls_version',
  'masque_mtu',
  'openconnect_mtu',
  'awg_mtu',
  'awg_jc',
  'awg_jmin',
  'awg_jmax',
  'awg_s1',
  'awg_s2',
  'awg_s3',
  'awg_s4',
  'awg_itime',
  'awg_keepalive',
  'mtproto_concurrency',
  'mtproto_domain_fronting_port',
] as const;

export function ServerModal({
  initial,
  sections,
  onClose,
  onSaved,
}: ServerModalProps) {
  const isNew = !initial || !entityId(initial);
  const [saving, setSaving] = useState(false);
  const [busyKeygen, setBusyKeygen] = useState(false);
  const [error, setError] = useState('');
  const [revealed, setRevealed] = useState<Record<string, boolean>>({});

  // Track fields that arrived as [REDACTED] so leaving them blank preserves sentinel
  const redactedOriginals = useRef<Set<string>>(
    new Set(
      SERVER_SECRET_FIELDS.filter((key) => isRedactedValue(initial?.[key])),
    ),
  );

  const [draft, setDraft] = useState<JsonRecord>(() => {
    const base: JsonRecord = initial ? { ...initial } : {};
    const legacyExitNode = asString(base.tailscale_exit_node);
    delete base.tailscale_exit_node;
    delete base.server_country;
    const id = entityId(base) || makeId('srv');
    return {
      ...base,
      id,
      tailscale_use_exit_node: asString(base.tailscale_use_exit_node) || legacyExitNode,
      enabled: base.enabled === undefined ? true : asBool(base.enabled, true),
      label: asString(base.label || base.name, ''),
      country: asString(base.country, ''),
      protocol: asString(base.protocol, 'vless').toLowerCase(),
      listen: asString(base.listen, '0.0.0.0'),
      listen_port: asNumber(base.listen_port, 443),
      listen_port_range: asString(base.listen_port_range, ''),
      public_host: asString(base.public_host, ''),
      public_port: asNumber(base.public_port, 0),
      open_firewall_port:
        base.open_firewall_port === undefined ? true : asBool(base.open_firewall_port, true),
      behind_reverse_proxy: asBool(base.behind_reverse_proxy, false),
      routing_mode: asString(base.routing_mode, 'rules'),
      routing_section: asString(base.routing_section, ''),
      security: asString(base.security, 'reality'),
      transport: asString(base.transport, 'tcp'),
      socks_auth_enabled:
        base.socks_auth_enabled === undefined ? true : asBool(base.socks_auth_enabled, true),
      vless_flow: asString(base.vless_flow, 'xtls-rprx-vision'),
      client_fingerprint: asString(base.client_fingerprint, 'chrome'),
      reality_handshake_server: asString(base.reality_handshake_server, 'www.microsoft.com'),
      reality_handshake_server_port: asNumber(base.reality_handshake_server_port, 443),
      method: asString(base.method, '2022-blake3-aes-128-gcm'),
      awg_version: asString(base.awg_version, '2.0'),
      awg_mtu: asNumber(base.awg_mtu, 1280),
      awg_local_address: asString(base.awg_local_address, '10.8.0.1/24'),
      awg_client_address: asString(base.awg_client_address, '10.8.0.2/32'),
      awg_dns: asString(base.awg_dns, '1.1.1.1'),
      awg_keepalive: asNumber(base.awg_keepalive, 25),
      clients_managed: asBool(base.clients_managed, false),
      clients: Array.isArray(base.clients) ? base.clients : [],
    };
  });

  const patch = (partial: JsonRecord) => setDraft((prev) => ({ ...prev, ...partial }));
  const proto = asString(draft.protocol, 'vless').toLowerCase();
  const isWg = proto === 'awg' || proto === 'wireguard';
  const isVlessFamily = proto === 'vless' || proto === 'vmess' || proto === 'trojan';
  const isSs = proto === 'shadowsocks';
  const isHysteria2 = proto === 'hysteria2';
  const isTuic = proto === 'tuic';
  const isAnytls = proto === 'anytls';
  const isShadowtls = proto === 'shadowtls';
  const isNaive = proto === 'naive';
  const isMieru = proto === 'mieru';
  const isSnell = proto === 'snell';
  const isTewfai = proto === 'tewfai';
  const isWdtt = proto === 'wdtt';
  const isMasque = proto === 'masque';
  const isTrusttunnel = proto === 'trusttunnel';
  const isOpenconnect = proto === 'openconnect';
  const isFptn = proto === 'fptn';
  const isSocks = proto === 'socks';
  const isHttpOrMixed = proto === 'http' || proto === 'mixed';
  const isMtproto = proto === 'mtproto';
  const isTailscale = proto === 'tailscale';
  const isJson = proto === 'json_inbound';
  const transport = asString(draft.transport, 'tcp').toLowerCase();

  const renderTlsBlock = () => (
    <div class="ty-device-card" data-server-tls-block="true">
      <div class="ty-row" style={{ justifyContent: 'space-between' }}>
        <strong>TLS</strong>
        <button
          type="button"
          class="btn btn-sm"
          disabled={busyKeygen}
          onClick={() => void handleKeygen('tls_cert')}
        >
          {tr('Самоподписанный сертификат', 'Self-signed cert')}
        </button>
      </div>
      <div class="ty-form-row">
        <label class="ty-form-row__label">SNI</label>
        <input
          type="text"
          class="ty-input mono"
          data-server-tls-sni="true"
          placeholder="vpn.example.com"
          value={asString(draft.tls_server_name)}
          onInput={(ev) =>
            patch({ tls_server_name: (ev.currentTarget as HTMLInputElement).value })
          }
        />
      </div>
      <div class="ty-form-row">
        <label class="ty-form-row__label">{tr('Сертификат (.crt / .pem)', 'Certificate path')}</label>
        <input
          type="text"
          class="ty-input mono"
          placeholder="/etc/tachyon/server-certs/server.crt"
          value={asString(draft.tls_certificate_path)}
          onInput={(ev) =>
            patch({ tls_certificate_path: (ev.currentTarget as HTMLInputElement).value })
          }
        />
      </div>
      <div class="ty-form-row">
        <label class="ty-form-row__label">{tr('Приватный ключ (.key)', 'Key path')}</label>
        <input
          type="text"
          class="ty-input mono"
          placeholder="/etc/tachyon/server-certs/server.key"
          value={asString(draft.tls_key_path)}
          onInput={(ev) =>
            patch({ tls_key_path: (ev.currentTarget as HTMLInputElement).value })
          }
        />
      </div>
      <div class="ty-form-row">
        <label class="ty-form-row__label">ALPN</label>
        <input
          type="text"
          class="ty-input mono"
          placeholder="h3, h2, http/1.1"
          value={parseStringList(draft.tls_alpn).join(', ')}
          onInput={(ev) =>
            patch({
              tls_alpn: parseStringList((ev.currentTarget as HTMLInputElement).value),
            })
          }
        />
      </div>
    </div>
  );

  const sectionOptions = useMemo(
    () => [
      { value: '', label: tr('Не выбрано', 'None') },
      ...sections.map((s) => ({ value: entityId(s), label: entityLabel(s) })),
    ],
    [sections],
  );

  const renderSecretInput = (key: string, placeholder?: string) => {
    const raw = draft[key];
    const redacted = isRedactedValue(raw);
    const show = Boolean(revealed[key]);
    return (
      <div class="ty-secret-wrap">
        <input
          id={`ty-srv-${key}`}
          type={show ? 'text' : 'password'}
          class="ty-input mono"
          value={redacted ? '' : asString(raw, '')}
          placeholder={
            redacted
              ? tr(
                  'Сохранён (введите новое значение для замены)',
                  'Saved (enter new value to replace)',
                )
              : placeholder
          }
          onInput={(ev) => {
            const val = (ev.currentTarget as HTMLInputElement).value;
            if (!val && redactedOriginals.current.has(key)) {
              patch({ [key]: REDACTED_SENTINEL });
            } else {
              patch({ [key]: val });
            }
          }}
        />
        <button
          type="button"
          class="btn btn-sm ty-secret-toggle"
          aria-label={show ? tr('Скрыть', 'Hide') : tr('Показать', 'Show')}
          onClick={() => setRevealed((prev) => ({ ...prev, [key]: !prev[key] }))}
        >
          <IconEye size={14} />
        </button>
      </div>
    );
  };

  const handleAutoConfigure = async () => {
    setBusyKeygen(true);
    setError('');
    try {
      const res = await endpoints.servers.autoConfigure({ protocol: proto });
      const next: JsonRecord = { ...res };
      // Normalize string/number keys returned by crypto_gen::auto_configure_server
      delete next.shadowsocks_method;
      delete next.server_password;
      setDraft((prev) => ({
        ...prev,
        ...next,
        id: prev.id,
        label: prev.label,
        enabled: prev.enabled,
        country: prev.country,
        public_host: prev.public_host,
        public_port: prev.public_port,
        clients: prev.clients,
        clients_managed: prev.clients_managed,
      }));
      // Newly generated secrets replace redacted sentinels
      for (const secretKey of SERVER_SECRET_FIELDS) {
        if (next[secretKey] !== undefined && !isRedactedValue(next[secretKey])) {
          redactedOriginals.current.delete(secretKey);
        }
      }
      showToast(tr('Параметры сгенерированы', 'Server parameters generated'), 'success');
    } catch (err) {
      setError(
        err instanceof Error ? err.message : tr('Ошибка авто-настройки', 'Auto-configure failed'),
      );
    } finally {
      setBusyKeygen(false);
    }
  };

  const handleKeygen = async (kind: string) => {
    setBusyKeygen(true);
    setError('');
    try {
      const res = await endpoints.servers.cryptoKeygen({
        kind,
        id: asString(draft.id),
        sni: asString(draft.tls_server_name) || asString(draft.public_host) || 'tachyon.internal',
      });
      if (kind === 'reality') {
        redactedOriginals.current.delete('reality_private_key');
        patch({
          reality_private_key: asString(res.private_key),
          reality_public_key: asString(res.public_key),
          reality_short_id: asString(res.short_id),
          server_uuid: asString(res.uuid) || asString(draft.server_uuid),
        });
      } else if (kind === 'wg') {
        redactedOriginals.current.delete('awg_private_key');
        patch({
          awg_private_key: asString(res.private_key),
          awg_server_public_key: asString(res.public_key),
        });
      } else if (kind === 'uuid') {
        patch({ server_uuid: asString(res.uuid) });
      } else if (kind === 'password') {
        redactedOriginals.current.delete('password');
        patch({ password: asString(res.password) });
      } else if (kind === 'ss2022') {
        redactedOriginals.current.delete('password');
        patch({ password: asString(res.key) });
      } else if (kind === 'mtproto') {
        redactedOriginals.current.delete('mtproto_secret');
        patch({ mtproto_secret: asString(res.secret) });
      } else if (kind === 'tls_cert') {
        if (asBool(res.ok, true)) {
          patch({
            tls_certificate_path: asString(res.cert_path),
            tls_key_path: asString(res.key_path),
          });
        } else {
          setError(asString(res.error, tr('Ошибка генерации сертификата', 'Cert generation failed')));
        }
      }
      showToast(tr('Ключи обновлены', 'Keys updated'), 'success');
    } catch (err) {
      setError(err instanceof Error ? err.message : tr('Ошибка генерации', 'Keygen failed'));
    } finally {
      setBusyKeygen(false);
    }
  };

  const handleSave = async () => {
    const trimmedLabel = asString(draft.label).trim();
    const port = Number(draft.listen_port);
    if (!trimmedLabel) {
      setError(tr('Укажите название сервера', 'Enter a server label'));
      return;
    }
    if (!isTailscale && !isJson && (!Number.isInteger(port) || port < 1 || port > 65535)) {
      setError(tr('Порт должен быть от 1 до 65535', 'Port must be between 1 and 65535'));
      return;
    }

    const payload: JsonRecord = { ...draft, label: trimmedLabel };
    for (const numKey of NUMERIC_U16_U32_U64_FIELDS) {
      if (payload[numKey] !== undefined && payload[numKey] !== null && payload[numKey] !== '') {
        payload[numKey] = Math.max(0, Math.floor(Number(payload[numKey]) || 0));
      } else if (numKey === 'listen_port' || numKey === 'public_port') {
        payload[numKey] = 0;
      }
    }
    // Preserve untouched [REDACTED] sentinels so backend never blanks secrets
    for (const secretKey of SERVER_SECRET_FIELDS) {
      if (redactedOriginals.current.has(secretKey) && !asString(payload[secretKey]).trim()) {
        payload[secretKey] = REDACTED_SENTINEL;
      }
    }

    setSaving(true);
    setError('');
    try {
      await endpoints.servers.save(payload);
      showToast(
        isNew
          ? tr('Сервер добавлен', 'Server added')
          : tr('Сервер обновлён', 'Server updated'),
        'success',
      );
      onSaved();
      onClose();
    } catch (err) {
      setError(
        err instanceof Error ? err.message : tr('Ошибка сохранения сервера', 'Failed to save server'),
      );
    } finally {
      setSaving(false);
    }
  };

  return (
    <div class="ty-stack">
      <div class="ty-row" style={{ justifyContent: 'space-between', flexWrap: 'wrap', gap: '8px' }}>
        <span class="ty-muted" style={{ fontSize: '12px' }}>
          {tr('ID', 'ID')}: <span class="mono">{asString(draft.id)}</span>
        </span>
        <button
          type="button"
          class="btn btn-sm btn-primary"
          disabled={busyKeygen}
          onClick={() => void handleAutoConfigure()}
        >
          <IconZap size={13} />
          <span>{tr('Авто-настройка', 'Auto-configure')}</span>
        </button>
      </div>

      {error && (
        <div class="ty-form-row__error" role="alert">
          {error}
        </div>
      )}

      <div class="ty-form-row ty-form-row--switch">
        <label class="ty-form-row__label" for="ty-srv-enabled">
          {tr('Включить сервер', 'Enable server')}
        </label>
        <div class="ty-form-row__control">
          <Switch
            id="ty-srv-enabled"
            checked={asBool(draft.enabled, true)}
            onChange={(next) => patch({ enabled: next })}
          />
        </div>
      </div>

      <div class="ty-form-row">
        <label class="ty-form-row__label" for="ty-srv-label">
          {tr('Название', 'Label')}
        </label>
        <div class="ty-form-row__control">
          <input
            id="ty-srv-label"
            data-server-label="true"
            type="text"
            class="ty-input"
            value={asString(draft.label)}
            placeholder={tr('Например: Внешний VLESS', 'e.g. External VLESS')}
            onInput={(ev) => patch({ label: (ev.currentTarget as HTMLInputElement).value })}
          />
        </div>
      </div>

      <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
        <div class="ty-form-row" style={{ flex: 2, minWidth: '180px' }}>
          <label class="ty-form-row__label" for="ty-srv-proto">
            {tr('Протокол', 'Protocol')}
          </label>
          <Select
            id="ty-srv-proto"
            value={proto}
            options={[...SERVER_PROTOCOL_OPTIONS]}
            onChange={(next) => {
              const norm = next.toLowerCase();
              if (!initial && (norm === 'http' || norm === 'mixed' || norm === 'socks')) {
                patch({ protocol: next, security: 'none' });
              } else {
                patch({ protocol: next });
              }
            }}
          />
        </div>
        <div class="ty-form-row" style={{ flex: 1, minWidth: '100px' }}>
          <label class="ty-form-row__label" for="ty-srv-country">
            {tr('Страна (ISO)', 'Country (ISO)')}
          </label>
          <input
            id="ty-srv-country"
            type="text"
            class="ty-input mono"
            value={asString(draft.country)}
            placeholder="DE"
            onInput={(ev) => patch({ country: (ev.currentTarget as HTMLInputElement).value })}
          />
        </div>
      </div>

      <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
        <div class="ty-form-row" style={{ flex: 2, minWidth: '140px' }}>
          <label class="ty-form-row__label" for="ty-srv-listen">
            {tr('Адрес прослушивания', 'Listen address')}
          </label>
          <input
            id="ty-srv-listen"
            type="text"
            class="ty-input mono"
            value={asString(draft.listen, '0.0.0.0')}
            onInput={(ev) => patch({ listen: (ev.currentTarget as HTMLInputElement).value })}
          />
        </div>
        <div class="ty-form-row" style={{ flex: 1, minWidth: '100px' }}>
          <label class="ty-form-row__label" for="ty-srv-port">
            {tr('Порт', 'Port')}
          </label>
          <input
            id="ty-srv-port"
            type="number"
            min={1}
            max={65535}
            class="ty-input ty-tabnum"
            value={String(asNumber(draft.listen_port, 443))}
            onInput={(ev) =>
              patch({ listen_port: Number((ev.currentTarget as HTMLInputElement).value) || 0 })
            }
          />
        </div>
        <div class="ty-form-row" style={{ flex: 1, minWidth: '120px' }}>
          <label class="ty-form-row__label" for="ty-srv-port-range">
            {tr('Диапазон портов', 'Port range')}
          </label>
          <input
            id="ty-srv-port-range"
            type="text"
            class="ty-input mono"
            placeholder="20000:20050"
            value={asString(draft.listen_port_range)}
            onInput={(ev) =>
              patch({ listen_port_range: (ev.currentTarget as HTMLInputElement).value })
            }
          />
        </div>
      </div>

      <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
        <div class="ty-form-row" style={{ flex: 2, minWidth: '160px' }}>
          <label class="ty-form-row__label" for="ty-srv-pub-host">
            {tr('Публичный хост / домен', 'Public host / domain')}
          </label>
          <input
            id="ty-srv-pub-host"
            type="text"
            class="ty-input mono"
            placeholder="vpn.example.com"
            value={asString(draft.public_host)}
            onInput={(ev) => patch({ public_host: (ev.currentTarget as HTMLInputElement).value })}
          />
        </div>
        <div class="ty-form-row" style={{ flex: 1, minWidth: '100px' }}>
          <label class="ty-form-row__label" for="ty-srv-pub-port">
            {tr('Внешний порт', 'Public port')}
          </label>
          <input
            id="ty-srv-pub-port"
            type="number"
            min={0}
            max={65535}
            class="ty-input ty-tabnum"
            value={String(asNumber(draft.public_port, 0))}
            onInput={(ev) =>
              patch({ public_port: Number((ev.currentTarget as HTMLInputElement).value) || 0 })
            }
          />
        </div>
      </div>

      <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
        <div class="ty-form-row" style={{ flex: 1, minWidth: '140px' }}>
          <label class="ty-form-row__label" for="ty-srv-routing">
            {tr('Маршрутизация трафика', 'Routing mode')}
          </label>
          <Select
            id="ty-srv-routing"
            value={asString(draft.routing_mode, 'rules')}
            options={[
              { value: 'rules', label: tr('По общим правилам', 'By global rules') },
              { value: 'direct', label: tr('Напрямую (WAN)', 'Direct (WAN)') },
              { value: 'section', label: tr('Через секцию', 'Via section') },
            ]}
            onChange={(next) => patch({ routing_mode: next })}
          />
        </div>
        {asString(draft.routing_mode) === 'section' && (
          <div class="ty-form-row" style={{ flex: 1, minWidth: '140px' }}>
            <label class="ty-form-row__label" for="ty-srv-sec">
              {tr('Секция', 'Section')}
            </label>
            <Select
              id="ty-srv-sec"
              value={asString(draft.routing_section)}
              options={sectionOptions}
              onChange={(next) => patch({ routing_section: next })}
            />
          </div>
        )}
      </div>

      <div class="ty-form-row ty-form-row--switch">
        <label class="ty-form-row__label" for="ty-srv-fw">
          {tr('Открыть порт в межсетевом экране', 'Open firewall port')}
        </label>
        <div class="ty-form-row__control">
          <Switch
            id="ty-srv-fw"
            checked={asBool(draft.open_firewall_port, true)}
            onChange={(next) => patch({ open_firewall_port: next })}
          />
        </div>
      </div>

      <div class="ty-form-row ty-form-row--switch">
        <label class="ty-form-row__label" for="ty-srv-rproxy">
          {tr('За обратным прокси (reverse proxy)', 'Behind reverse proxy')}
        </label>
        <div class="ty-form-row__control">
          <Switch
            id="ty-srv-rproxy"
            data-server-reverse-proxy="true"
            checked={asBool(draft.behind_reverse_proxy, false)}
            onChange={(next) => patch({ behind_reverse_proxy: next })}
          />
        </div>
      </div>

      <div class="ty-device-card" data-server-isolation-block="true">
        <div class="ty-form-row ty-form-row--switch">
          <label class="ty-form-row__label" for="ty-srv-isolate-lan">
            {tr('Изолировать локальную сеть (LAN) для клиентов', 'Isolate LAN for users')}
          </label>
          <div class="ty-form-row__control">
            <Switch
              id="ty-srv-isolate-lan"
              checked={asBool(draft.isolate_lan_for_users, false)}
              onChange={(next) => patch({ isolate_lan_for_users: next })}
            />
          </div>
        </div>
        {asBool(draft.isolate_lan_for_users, false) && (
          <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
            <div class="ty-form-row" style={{ flex: 1, minWidth: '160px' }}>
              <label class="ty-form-row__label">
                {tr('Изолированные пользователи (через запятую)', 'Isolated users (comma-separated)')}
              </label>
              <input
                type="text"
                class="ty-input mono"
                data-server-isolated-users="true"
                placeholder="alice, bob"
                value={parseStringList(draft.isolated_users).join(', ')}
                onInput={(ev) =>
                  patch({
                    isolated_users: parseStringList((ev.currentTarget as HTMLInputElement).value),
                  })
                }
              />
            </div>
            <div class="ty-form-row" style={{ flex: 1, minWidth: '160px' }}>
              <label class="ty-form-row__label">
                {tr('Изолированные подсети (CIDR)', 'Isolated subnets (CIDR)')}
              </label>
              <input
                type="text"
                class="ty-input mono"
                placeholder="192.168.1.0/24"
                value={parseStringList(draft.isolated_subnets).join(', ')}
                onInput={(ev) =>
                  patch({
                    isolated_subnets: parseStringList((ev.currentTarget as HTMLInputElement).value),
                  })
                }
              />
            </div>
          </div>
        )}
      </div>

      {isVlessFamily && (
        <>
          <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
            <div class="ty-form-row" style={{ flex: 1, minWidth: '130px' }}>
              <label class="ty-form-row__label" for="ty-srv-sec-mode">
                {tr('Шифрование', 'Security')}
              </label>
              <Select
                id="ty-srv-sec-mode"
                value={asString(draft.security, 'reality')}
                options={[
                  { value: 'reality', label: 'Reality' },
                  { value: 'tls', label: 'TLS' },
                  { value: 'none', label: 'None' },
                ]}
                onChange={(next) => patch({ security: next })}
              />
            </div>
            <div class="ty-form-row" style={{ flex: 1, minWidth: '130px' }}>
              <label class="ty-form-row__label" for="ty-srv-trans">
                {tr('Транспорт', 'Transport')}
              </label>
              <Select
                id="ty-srv-trans"
                value={asString(draft.transport, 'tcp')}
                options={[...SERVER_TRANSPORT_OPTIONS]}
                onChange={(next) => patch({ transport: next })}
              />
            </div>
          </div>

          {proto !== 'trojan' ? (
            <div class="ty-form-row">
              <label class="ty-form-row__label">UUID</label>
              <div class="ty-row" style={{ gap: '6px' }}>
                <input
                  type="text"
                  class="ty-input mono"
                  value={asString(draft.server_uuid)}
                  onInput={(ev) =>
                    patch({ server_uuid: (ev.currentTarget as HTMLInputElement).value })
                  }
                />
                <button
                  type="button"
                  class="btn btn-sm"
                  disabled={busyKeygen}
                  onClick={() => void handleKeygen('uuid')}
                >
                  <IconRefresh size={13} />
                </button>
              </div>
            </div>
          ) : (
            <div class="ty-form-row">
              <label class="ty-form-row__label">{tr('Пароль', 'Password')}</label>
              <div class="ty-row" style={{ gap: '6px' }}>
                <div style={{ flex: 1 }}>{renderSecretInput('password')}</div>
                <button
                  type="button"
                  class="btn btn-sm"
                  disabled={busyKeygen}
                  onClick={() => void handleKeygen('password')}
                >
                  <IconRefresh size={13} />
                </button>
              </div>
            </div>
          )}

          {proto === 'vmess' && (
            <div class="ty-form-row">
              <label class="ty-form-row__label">Alter ID</label>
              <input
                type="number"
                min={0}
                class="ty-input ty-tabnum"
                data-server-vmess-alter-id="true"
                value={String(asNumber(draft.vmess_alter_id, 0))}
                onInput={(ev) =>
                  patch({ vmess_alter_id: Number((ev.currentTarget as HTMLInputElement).value) || 0 })
                }
              />
            </div>
          )}

          {proto === 'vless' && (
            <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
              <div class="ty-form-row" style={{ flex: 1, minWidth: '140px' }}>
                <label class="ty-form-row__label">Flow</label>
                <input
                  type="text"
                  class="ty-input mono"
                  value={asString(draft.vless_flow)}
                  placeholder="xtls-rprx-vision"
                  onInput={(ev) =>
                    patch({ vless_flow: (ev.currentTarget as HTMLInputElement).value })
                  }
                />
              </div>
              <div class="ty-form-row" style={{ flex: 1, minWidth: '140px' }}>
                <label class="ty-form-row__label">Fingerprint</label>
                <input
                  type="text"
                  class="ty-input mono"
                  value={asString(draft.client_fingerprint, 'chrome')}
                  placeholder="chrome"
                  onInput={(ev) =>
                    patch({ client_fingerprint: (ev.currentTarget as HTMLInputElement).value })
                  }
                />
              </div>
            </div>
          )}

          {(transport === 'ws' || transport === 'http' || transport === 'httpupgrade' || transport === 'xhttp' || transport === 'grpc') && (
            <div class="ty-stack" style={{ gap: '8px' }}>
              <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
                {transport === 'grpc' ? (
                  <div class="ty-form-row" style={{ flex: 1 }}>
                    <label class="ty-form-row__label">gRPC Service Name</label>
                    <input
                      type="text"
                      class="ty-input mono"
                      value={asString(draft.transport_service_name)}
                      onInput={(ev) =>
                        patch({
                          transport_service_name: (ev.currentTarget as HTMLInputElement).value,
                        })
                      }
                    />
                  </div>
                ) : (
                  <>
                    <div class="ty-form-row" style={{ flex: 1, minWidth: '140px' }}>
                      <label class="ty-form-row__label">{tr('Путь (path)', 'Path')}</label>
                      <input
                        type="text"
                        class="ty-input mono"
                        placeholder="/ws"
                        value={asString(draft.transport_path)}
                        onInput={(ev) =>
                          patch({ transport_path: (ev.currentTarget as HTMLInputElement).value })
                        }
                      />
                    </div>
                    <div class="ty-form-row" style={{ flex: 1, minWidth: '140px' }}>
                      <label class="ty-form-row__label">Host</label>
                      <input
                        type="text"
                        class="ty-input mono"
                        value={asString(draft.transport_host)}
                        onInput={(ev) =>
                          patch({ transport_host: (ev.currentTarget as HTMLInputElement).value })
                        }
                      />
                    </div>
                  </>
                )}
              </div>
              {transport === 'xhttp' && (
                <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
                  <div class="ty-form-row" style={{ flex: 1, minWidth: '140px' }}>
                    <label class="ty-form-row__label">XHTTP Mode</label>
                    <Select
                      value={asString(draft.transport_xhttp_mode, 'auto')}
                      options={[
                        { value: 'auto', label: 'auto' },
                        { value: 'packet-up', label: 'packet-up' },
                        { value: 'stream-up', label: 'stream-up' },
                        { value: 'stream-one', label: 'stream-one' },
                      ]}
                      onChange={(next) => patch({ transport_xhttp_mode: next })}
                    />
                  </div>
                  <div class="ty-form-row" style={{ flex: 1, minWidth: '160px' }}>
                    <label class="ty-form-row__label">Transport Hosts</label>
                    <input
                      type="text"
                      class="ty-input mono"
                      placeholder="cdn1.example.com, cdn2.example.com"
                      value={parseStringList(draft.transport_hosts).join(', ')}
                      onInput={(ev) =>
                        patch({
                          transport_hosts: parseStringList(
                            (ev.currentTarget as HTMLInputElement).value,
                          ),
                        })
                      }
                    />
                  </div>
                </div>
              )}
            </div>
          )}

          {transport === 'kcp' && (
            <div class="ty-device-card">
              <strong>mKCP</strong>
              <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
                <div class="ty-form-row" style={{ flex: 1, minWidth: '120px' }}>
                  <label class="ty-form-row__label">Header type</label>
                  <Select
                    value={asString(draft.kcp_header_type, 'none')}
                    options={[
                      { value: 'none', label: 'none' },
                      { value: 'srtp', label: 'srtp' },
                      { value: 'utp', label: 'utp' },
                      { value: 'wechat-video', label: 'wechat-video' },
                      { value: 'dtls', label: 'dtls' },
                      { value: 'wireguard', label: 'wireguard' },
                    ]}
                    onChange={(next) => patch({ kcp_header_type: next })}
                  />
                </div>
                <div class="ty-form-row" style={{ flex: 1, minWidth: '140px' }}>
                  <label class="ty-form-row__label">Seed</label>
                  <input
                    type="text"
                    class="ty-input mono"
                    value={asString(draft.kcp_seed)}
                    onInput={(ev) => patch({ kcp_seed: (ev.currentTarget as HTMLInputElement).value })}
                  />
                </div>
              </div>
              <div class="ty-row" style={{ gap: '6px', flexWrap: 'wrap' }}>
                {(['kcp_mtu', 'kcp_tti', 'kcp_uplink_capacity', 'kcp_downlink_capacity', 'kcp_read_buffer_size', 'kcp_write_buffer_size'] as const).map(
                  (k) => (
                    <div key={k} class="ty-form-row" style={{ flex: 1, minWidth: '90px' }}>
                      <label class="ty-form-row__label mono">{k.replace('kcp_', '')}</label>
                      <input
                        type="number"
                        min={0}
                        class="ty-input ty-tabnum"
                        value={String(asNumber(draft[k], 0))}
                        onInput={(ev) =>
                          patch({ [k]: Number((ev.currentTarget as HTMLInputElement).value) || 0 })
                        }
                      />
                    </div>
                  ),
                )}
              </div>
              <div class="ty-row" style={{ gap: '12px', flexWrap: 'wrap' }}>
                <label class="ty-row" style={{ gap: '6px' }}>
                  <Switch
                    checked={asBool(draft.kcp_congestion, false)}
                    onChange={(next) => patch({ kcp_congestion: next })}
                  />
                  <span>Congestion</span>
                </label>
                <label class="ty-row" style={{ gap: '6px' }}>
                  <Switch
                    checked={asBool(draft.kcp_raw, false)}
                    onChange={(next) => patch({ kcp_raw: next })}
                  />
                  <span>Raw</span>
                </label>
              </div>
            </div>
          )}

          {asString(draft.security) === 'reality' && (
            <div class="ty-device-card">
              <div class="ty-row" style={{ justifyContent: 'space-between' }}>
                <strong>Reality</strong>
                <button
                  type="button"
                  class="btn btn-sm"
                  disabled={busyKeygen}
                  onClick={() => void handleKeygen('reality')}
                >
                  {tr('Сгенерировать пару ключей', 'Generate keypair')}
                </button>
              </div>
              <div class="ty-form-row">
                <label class="ty-form-row__label">SNI (handshake server)</label>
                <input
                  type="text"
                  class="ty-input mono"
                  value={asString(draft.reality_handshake_server, 'www.microsoft.com')}
                  onInput={(ev) =>
                    patch({
                      reality_handshake_server: (ev.currentTarget as HTMLInputElement).value,
                    })
                  }
                />
              </div>
              <div class="ty-form-row">
                <label class="ty-form-row__label">{tr('Приватный ключ', 'Private key')}</label>
                {renderSecretInput('reality_private_key')}
              </div>
              <div class="ty-form-row">
                <label class="ty-form-row__label">{tr('Публичный ключ', 'Public key')}</label>
                <input
                  type="text"
                  class="ty-input mono"
                  value={asString(draft.reality_public_key)}
                  onInput={(ev) =>
                    patch({ reality_public_key: (ev.currentTarget as HTMLInputElement).value })
                  }
                />
              </div>
              <div class="ty-form-row">
                <label class="ty-form-row__label">Short ID</label>
                <input
                  type="text"
                  class="ty-input mono"
                  value={asString(draft.reality_short_id)}
                  onInput={(ev) =>
                    patch({ reality_short_id: (ev.currentTarget as HTMLInputElement).value })
                  }
                />
              </div>
              <div class="ty-form-row">
                <label class="ty-form-row__label">
                  {tr('Макс. расхождение времени (max_time_difference)', 'Max time difference')}
                </label>
                <input
                  type="text"
                  class="ty-input mono"
                  data-server-reality-max-time="true"
                  placeholder="1m"
                  value={asString(draft.reality_max_time_difference)}
                  onInput={(ev) =>
                    patch({
                      reality_max_time_difference: (ev.currentTarget as HTMLInputElement).value,
                    })
                  }
                />
              </div>
            </div>
          )}

          {asString(draft.security) === 'tls' && renderTlsBlock()}
        </>
      )}

      {isSs && (
        <div class="ty-device-card">
          <div class="ty-form-row">
            <label class="ty-form-row__label">{tr('Метод шифрования', 'Cipher method')}</label>
            <Select
              value={asString(draft.method, '2022-blake3-aes-128-gcm')}
              options={[...SS_METHOD_OPTIONS]}
              onChange={(next) => patch({ method: next })}
            />
          </div>
          <div class="ty-form-row">
            <label class="ty-form-row__label">{tr('Ключ / пароль', 'Key / password')}</label>
            <div class="ty-row" style={{ gap: '6px' }}>
              <div style={{ flex: 1 }}>{renderSecretInput('password')}</div>
              <button
                type="button"
                class="btn btn-sm"
                disabled={busyKeygen}
                onClick={() => void handleKeygen('ss2022')}
              >
                <IconRefresh size={13} />
              </button>
            </div>
          </div>
          <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
            <div class="ty-form-row" style={{ flex: 1, minWidth: '140px' }}>
              <label class="ty-form-row__label">Plugin</label>
              <input
                type="text"
                class="ty-input mono"
                data-server-plugin="true"
                placeholder="obfs-local / v2ray-plugin"
                value={asString(draft.plugin)}
                onInput={(ev) => patch({ plugin: (ev.currentTarget as HTMLInputElement).value })}
              />
            </div>
            <div class="ty-form-row" style={{ flex: 1, minWidth: '160px' }}>
              <label class="ty-form-row__label">Plugin options</label>
              <input
                type="text"
                class="ty-input mono"
                placeholder="obfs=http;obfs-host=..."
                value={asString(draft.plugin_opts)}
                onInput={(ev) => patch({ plugin_opts: (ev.currentTarget as HTMLInputElement).value })}
              />
            </div>
          </div>
        </div>
      )}

      {(isHysteria2 || isTuic) && (
        <div class="ty-stack" style={{ gap: '8px' }}>
          <div class="ty-device-card">
            {isTuic && (
              <div class="ty-form-row">
                <label class="ty-form-row__label">UUID</label>
                <div class="ty-row" style={{ gap: '6px' }}>
                  <input
                    type="text"
                    class="ty-input mono"
                    data-server-tuic-uuid="true"
                    value={asString(draft.server_uuid)}
                    onInput={(ev) =>
                      patch({ server_uuid: (ev.currentTarget as HTMLInputElement).value })
                    }
                  />
                  <button
                    type="button"
                    class="btn btn-sm"
                    disabled={busyKeygen}
                    onClick={() => void handleKeygen('uuid')}
                  >
                    <IconRefresh size={13} />
                  </button>
                </div>
              </div>
            )}
            <div class="ty-form-row">
              <label class="ty-form-row__label">{tr('Пароль', 'Password')}</label>
              <div class="ty-row" style={{ gap: '6px' }}>
                <div style={{ flex: 1 }}>{renderSecretInput('password')}</div>
                <button
                  type="button"
                  class="btn btn-sm"
                  disabled={busyKeygen}
                  onClick={() => void handleKeygen('password')}
                >
                  <IconRefresh size={13} />
                </button>
              </div>
            </div>
            {isHysteria2 && (
              <>
                <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
                  <div class="ty-form-row" style={{ flex: 1 }}>
                    <label class="ty-form-row__label">Up (Mbps)</label>
                    <input
                      type="number"
                      min={0}
                      class="ty-input ty-tabnum"
                      value={String(asNumber(draft.hysteria2_up_mbps, 0))}
                      onInput={(ev) =>
                        patch({
                          hysteria2_up_mbps: Number((ev.currentTarget as HTMLInputElement).value) || 0,
                        })
                      }
                    />
                  </div>
                  <div class="ty-form-row" style={{ flex: 1 }}>
                    <label class="ty-form-row__label">Down (Mbps)</label>
                    <input
                      type="number"
                      min={0}
                      class="ty-input ty-tabnum"
                      value={String(asNumber(draft.hysteria2_down_mbps, 0))}
                      onInput={(ev) =>
                        patch({
                          hysteria2_down_mbps:
                            Number((ev.currentTarget as HTMLInputElement).value) || 0,
                        })
                      }
                    />
                  </div>
                </div>
                <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
                  <div class="ty-form-row" style={{ flex: 1, minWidth: '130px' }}>
                    <label class="ty-form-row__label">{tr('Обфускация', 'Obfuscation')}</label>
                    <Select
                      value={asString(draft.hysteria2_obfs_type)}
                      options={[
                        { value: '', label: tr('Нет', 'None') },
                        { value: 'salamander', label: 'Salamander' },
                      ]}
                      onChange={(next) => patch({ hysteria2_obfs_type: next })}
                    />
                  </div>
                  {asString(draft.hysteria2_obfs_type) === 'salamander' && (
                    <div class="ty-form-row" style={{ flex: 1, minWidth: '150px' }}>
                      <label class="ty-form-row__label">{tr('Пароль обфускации', 'Obfs password')}</label>
                      {renderSecretInput('hysteria2_obfs_password')}
                    </div>
                  )}
                </div>
              </>
            )}
            {isTuic && (
              <div class="ty-form-row">
                <label class="ty-form-row__label">Congestion control</label>
                <Select
                  value={asString(draft.tuic_congestion_control, 'bbr')}
                  options={[
                    { value: 'bbr', label: 'BBR' },
                    { value: 'cubic', label: 'CUBIC' },
                    { value: 'new_reno', label: 'NewReno' },
                  ]}
                  onChange={(next) => patch({ tuic_congestion_control: next })}
                />
              </div>
            )}
          </div>
          {renderTlsBlock()}
        </div>
      )}

      {isAnytls && (
        <div class="ty-stack" style={{ gap: '8px' }}>
          <div class="ty-device-card">
            <strong>AnyTLS</strong>
            <div class="ty-form-row">
              <label class="ty-form-row__label">{tr('Пароль', 'Password')}</label>
              <div class="ty-row" style={{ gap: '6px' }}>
                <div style={{ flex: 1 }}>{renderSecretInput('password')}</div>
                <button
                  type="button"
                  class="btn btn-sm"
                  disabled={busyKeygen}
                  onClick={() => void handleKeygen('password')}
                >
                  <IconRefresh size={13} />
                </button>
              </div>
            </div>
            <div class="ty-form-row">
              <label class="ty-form-row__label">Padding scheme</label>
              <textarea
                data-server-anytls-padding="true"
                class="ty-textarea mono"
                rows={3}
                value={asString(draft.anytls_padding_scheme)}
                onInput={(ev) =>
                  patch({ anytls_padding_scheme: (ev.currentTarget as HTMLTextAreaElement).value })
                }
              />
            </div>
          </div>
          {renderTlsBlock()}
        </div>
      )}

      {isShadowtls && (
        <div class="ty-stack" style={{ gap: '8px' }}>
          <div class="ty-device-card">
            <strong>ShadowTLS</strong>
            <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
              <div class="ty-form-row" style={{ flex: 1, minWidth: '100px' }}>
                <label class="ty-form-row__label">{tr('Версия', 'Version')}</label>
                <Select
                  value={String(asNumber(draft.shadowtls_version, 3) || 3)}
                  options={[
                    { value: '1', label: 'v1' },
                    { value: '2', label: 'v2' },
                    { value: '3', label: 'v3' },
                  ]}
                  onChange={(next) => patch({ shadowtls_version: Number(next) || 3 })}
                />
              </div>
              <div class="ty-form-row" style={{ flex: 2, minWidth: '160px' }}>
                <label class="ty-form-row__label">Handshake server</label>
                <input
                  type="text"
                  class="ty-input mono"
                  value={asString(draft.shadowtls_handshake_server)}
                  placeholder="www.microsoft.com"
                  onInput={(ev) =>
                    patch({
                      shadowtls_handshake_server: (ev.currentTarget as HTMLInputElement).value,
                    })
                  }
                />
              </div>
              <div class="ty-form-row" style={{ flex: 1, minWidth: '90px' }}>
                <label class="ty-form-row__label">{tr('Порт', 'Port')}</label>
                <input
                  type="number"
                  class="ty-input ty-tabnum"
                  value={String(asNumber(draft.shadowtls_handshake_server_port, 443))}
                  onInput={(ev) =>
                    patch({
                      shadowtls_handshake_server_port:
                        Number((ev.currentTarget as HTMLInputElement).value) || 443,
                    })
                  }
                />
              </div>
            </div>
            <div class="ty-form-row">
              <label class="ty-form-row__label">Detour</label>
              <input
                type="text"
                class="ty-input mono"
                value={asString(draft.shadowtls_detour)}
                onInput={(ev) =>
                  patch({ shadowtls_detour: (ev.currentTarget as HTMLInputElement).value })
                }
              />
            </div>
            <div class="ty-form-row">
              <label class="ty-form-row__label">{tr('Пароль', 'Password')}</label>
              {renderSecretInput('password')}
            </div>
          </div>
          {renderTlsBlock()}
        </div>
      )}

      {isNaive && (
        <div class="ty-stack" style={{ gap: '8px' }}>
          <div class="ty-device-card">
            <strong>NaiveProxy</strong>
            <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
              <div class="ty-form-row" style={{ flex: 1, minWidth: '140px' }}>
                <label class="ty-form-row__label">{tr('Логин', 'Username')}</label>
                <input
                  type="text"
                  class="ty-input mono"
                  value={asString(draft.server_username)}
                  onInput={(ev) =>
                    patch({ server_username: (ev.currentTarget as HTMLInputElement).value })
                  }
                />
              </div>
              <div class="ty-form-row" style={{ flex: 1, minWidth: '140px' }}>
                <label class="ty-form-row__label">{tr('Пароль', 'Password')}</label>
                {renderSecretInput('password')}
              </div>
            </div>
          </div>
          {renderTlsBlock()}
        </div>
      )}

      {isMieru && (
        <div class="ty-device-card">
          <strong>Mieru</strong>
          <div class="ty-form-row">
            <label class="ty-form-row__label">{tr('Транспорт', 'Transport')}</label>
            <Select
              value={asString(draft.mieru_transport, 'TCP')}
              options={[
                { value: 'TCP', label: 'TCP' },
                { value: 'UDP', label: 'UDP' },
              ]}
              onChange={(next) => patch({ mieru_transport: next })}
            />
          </div>
          <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
            <div class="ty-form-row" style={{ flex: 1, minWidth: '140px' }}>
              <label class="ty-form-row__label">{tr('Логин', 'Username')}</label>
              <input
                type="text"
                class="ty-input mono"
                value={asString(draft.server_username)}
                onInput={(ev) =>
                  patch({ server_username: (ev.currentTarget as HTMLInputElement).value })
                }
              />
            </div>
            <div class="ty-form-row" style={{ flex: 1, minWidth: '140px' }}>
              <label class="ty-form-row__label">{tr('Пароль', 'Password')}</label>
              {renderSecretInput('password')}
            </div>
          </div>
        </div>
      )}

      {isSnell && (
        <div class="ty-device-card">
          <strong>Snell</strong>
          <div class="ty-form-row">
            <label class="ty-form-row__label">PSK / Password</label>
            <div class="ty-row" style={{ gap: '6px' }}>
              <div style={{ flex: 1 }}>{renderSecretInput('password')}</div>
              <button
                type="button"
                class="btn btn-sm"
                disabled={busyKeygen}
                onClick={() => void handleKeygen('password')}
              >
                <IconRefresh size={13} />
              </button>
            </div>
          </div>
          <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
            <div class="ty-form-row" style={{ flex: 1, minWidth: '140px' }}>
              <label class="ty-form-row__label">Obfs / Plugin</label>
              <input
                type="text"
                class="ty-input mono"
                value={asString(draft.plugin)}
                onInput={(ev) => patch({ plugin: (ev.currentTarget as HTMLInputElement).value })}
              />
            </div>
            <div class="ty-form-row" style={{ flex: 1, minWidth: '140px' }}>
              <label class="ty-form-row__label">Plugin options</label>
              <input
                type="text"
                class="ty-input mono"
                value={asString(draft.plugin_opts)}
                onInput={(ev) => patch({ plugin_opts: (ev.currentTarget as HTMLInputElement).value })}
              />
            </div>
          </div>
        </div>
      )}

      {isTewfai && (
        <div class="ty-device-card">
          <strong>TewFai</strong>
          <div class="ty-form-row">
            <label class="ty-form-row__label">TewFai UUID</label>
            <input
              type="text"
              class="ty-input mono"
              value={asString(draft.tewfai_uuid)}
              onInput={(ev) => patch({ tewfai_uuid: (ev.currentTarget as HTMLInputElement).value })}
            />
          </div>
          <div class="ty-form-row">
            <label class="ty-form-row__label">TewFai Password</label>
            {renderSecretInput('tewfai_password')}
          </div>
          <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
            <div class="ty-form-row" style={{ flex: 1, minWidth: '120px' }}>
              <label class="ty-form-row__label">Transport</label>
              <input
                type="text"
                class="ty-input mono"
                value={asString(draft.tewfai_inbound_transport)}
                onInput={(ev) =>
                  patch({
                    tewfai_inbound_transport: (ev.currentTarget as HTMLInputElement).value,
                  })
                }
              />
            </div>
            <div class="ty-form-row" style={{ flex: 1, minWidth: '120px' }}>
              <label class="ty-form-row__label">Inner cipher</label>
              <input
                type="text"
                class="ty-input mono"
                value={asString(draft.tewfai_inner_cipher)}
                onInput={(ev) =>
                  patch({ tewfai_inner_cipher: (ev.currentTarget as HTMLInputElement).value })
                }
              />
            </div>
            <div class="ty-form-row" style={{ flex: 1, minWidth: '100px' }}>
              <label class="ty-form-row__label">Shaper profile</label>
              <input
                type="text"
                class="ty-input mono"
                value={asString(draft.tewfai_shaper_profile)}
                onInput={(ev) =>
                  patch({ tewfai_shaper_profile: (ev.currentTarget as HTMLInputElement).value })
                }
              />
            </div>
            <div class="ty-form-row" style={{ flex: 1, minWidth: '100px' }}>
              <label class="ty-form-row__label">Morph profile</label>
              <input
                type="text"
                class="ty-input mono"
                value={asString(draft.tewfai_morph_profile)}
                onInput={(ev) =>
                  patch({ tewfai_morph_profile: (ev.currentTarget as HTMLInputElement).value })
                }
              />
            </div>
          </div>
          <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
            <div class="ty-form-row" style={{ flex: 1, minWidth: '100px' }}>
              <label class="ty-form-row__label">MTU</label>
              <input
                type="number"
                class="ty-input ty-tabnum"
                value={String(asNumber(draft.tewfai_mtu, 0))}
                onInput={(ev) =>
                  patch({ tewfai_mtu: Number((ev.currentTarget as HTMLInputElement).value) || 0 })
                }
              />
            </div>
            <div class="ty-form-row" style={{ flex: 1, minWidth: '100px' }}>
              <label class="ty-form-row__label">Max streams</label>
              <input
                type="number"
                class="ty-input ty-tabnum"
                value={String(asNumber(draft.tewfai_max_streams, 0))}
                onInput={(ev) =>
                  patch({
                    tewfai_max_streams: Number((ev.currentTarget as HTMLInputElement).value) || 0,
                  })
                }
              />
            </div>
          </div>
          <div class="ty-row" style={{ gap: '12px', flexWrap: 'wrap' }}>
            {([
              ['tewfai_pqc_enabled', 'PQC'],
              ['tewfai_handover_enabled', 'Handover'],
              ['tewfai_fec_enabled', 'FEC'],
              ['tewfai_shaper_enabled', 'Shaper'],
            ] as const).map(([key, labelText]) => (
              <label key={key} class="ty-row" style={{ gap: '6px' }}>
                <Switch
                  checked={asBool(draft[key], false)}
                  onChange={(next) => patch({ [key]: next })}
                />
                <span>{labelText}</span>
              </label>
            ))}
          </div>
        </div>
      )}

      {isWdtt && (
        <div class="ty-device-card" data-server-wdtt-block="true">
          <strong>CSQTT / WDTT v3</strong>
          <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
            <div class="ty-form-row" style={{ flex: 1, minWidth: '120px' }}>
              <label class="ty-form-row__label">Mode</label>
              <input
                type="text"
                data-server-wdtt-mode="true"
                class="ty-input mono"
                value={asString(draft.wdtt_mode, 'csqtt')}
                onInput={(ev) => patch({ wdtt_mode: (ev.currentTarget as HTMLInputElement).value })}
              />
            </div>
            <div class="ty-form-row" style={{ flex: 1, minWidth: '120px' }}>
              <label class="ty-form-row__label">Obfs</label>
              <input
                type="text"
                class="ty-input mono"
                value={asString(draft.wdtt_obfs, 'audio')}
                onInput={(ev) => patch({ wdtt_obfs: (ev.currentTarget as HTMLInputElement).value })}
              />
            </div>
            <div class="ty-form-row" style={{ flex: 1, minWidth: '100px' }}>
              <label class="ty-form-row__label">Raw port</label>
              <input
                type="number"
                class="ty-input ty-tabnum"
                value={String(asNumber(draft.wdtt_raw_port, 0))}
                onInput={(ev) =>
                  patch({
                    wdtt_raw_port: Number((ev.currentTarget as HTMLInputElement).value) || 0,
                  })
                }
              />
            </div>
            <div class="ty-form-row" style={{ flex: 1, minWidth: '100px' }}>
              <label class="ty-form-row__label">MTU</label>
              <input
                type="number"
                class="ty-input ty-tabnum"
                value={String(asNumber(draft.wdtt_mtu, 1350))}
                onInput={(ev) =>
                  patch({ wdtt_mtu: Number((ev.currentTarget as HTMLInputElement).value) || 1350 })
                }
              />
            </div>
          </div>
          <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
            <div class="ty-form-row" style={{ flex: 1, minWidth: '140px' }}>
              <label class="ty-form-row__label">Network</label>
              <input
                type="text"
                class="ty-input mono"
                value={asString(draft.wdtt_network, '10.66.0.1/16')}
                onInput={(ev) =>
                  patch({ wdtt_network: (ev.currentTarget as HTMLInputElement).value })
                }
              />
            </div>
            <div class="ty-form-row" style={{ flex: 1, minWidth: '140px' }}>
              <label class="ty-form-row__label">IPv4 pool</label>
              <input
                type="text"
                class="ty-input mono"
                value={asString(draft.wdtt_ipv4_pool)}
                onInput={(ev) =>
                  patch({ wdtt_ipv4_pool: (ev.currentTarget as HTMLInputElement).value })
                }
              />
            </div>
            <div class="ty-form-row" style={{ flex: 1, minWidth: '140px' }}>
              <label class="ty-form-row__label">Raw IPv4 pool</label>
              <input
                type="text"
                class="ty-input mono"
                value={asString(draft.wdtt_raw_ipv4_pool)}
                onInput={(ev) =>
                  patch({ wdtt_raw_ipv4_pool: (ev.currentTarget as HTMLInputElement).value })
                }
              />
            </div>
            <div class="ty-form-row" style={{ flex: 1, minWidth: '120px' }}>
              <label class="ty-form-row__label">Client DNS</label>
              <input
                type="text"
                class="ty-input mono"
                value={asString(draft.wdtt_client_dns)}
                onInput={(ev) =>
                  patch({ wdtt_client_dns: (ev.currentTarget as HTMLInputElement).value })
                }
              />
            </div>
          </div>
        </div>
      )}

      {isMasque && (
        <div class="ty-stack" style={{ gap: '8px' }}>
          <div class="ty-device-card">
            <strong>MASQUE</strong>
            <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
              <div class="ty-form-row" style={{ flex: 1, minWidth: '140px' }}>
                <label class="ty-form-row__label">IPv4 pool</label>
                <input
                  type="text"
                  class="ty-input mono"
                  value={asString(draft.masque_ipv4_pool)}
                  onInput={(ev) =>
                    patch({ masque_ipv4_pool: (ev.currentTarget as HTMLInputElement).value })
                  }
                />
              </div>
              <div class="ty-form-row" style={{ flex: 1, minWidth: '140px' }}>
                <label class="ty-form-row__label">IPv6 pool</label>
                <input
                  type="text"
                  class="ty-input mono"
                  value={asString(draft.masque_ipv6_pool)}
                  onInput={(ev) =>
                    patch({ masque_ipv6_pool: (ev.currentTarget as HTMLInputElement).value })
                  }
                />
              </div>
              <div class="ty-form-row" style={{ flex: 1, minWidth: '90px' }}>
                <label class="ty-form-row__label">MTU</label>
                <input
                  type="number"
                  class="ty-input ty-tabnum"
                  value={String(asNumber(draft.masque_mtu, 1280))}
                  onInput={(ev) =>
                    patch({ masque_mtu: Number((ev.currentTarget as HTMLInputElement).value) || 0 })
                  }
                />
              </div>
            </div>
          </div>
          {renderTlsBlock()}
        </div>
      )}

      {isTrusttunnel && (
        <div class="ty-stack" style={{ gap: '8px' }}>
          <div class="ty-device-card">
            <strong>TrustTunnel</strong>
            <div class="ty-form-row ty-form-row--switch">
              <label class="ty-form-row__label">QUIC</label>
              <Switch
                checked={asBool(draft.trusttunnel_quic, false)}
                onChange={(next) => patch({ trusttunnel_quic: next })}
              />
            </div>
            <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
              <div class="ty-form-row" style={{ flex: 1, minWidth: '140px' }}>
                <label class="ty-form-row__label">{tr('Логин', 'Username')}</label>
                <input
                  type="text"
                  class="ty-input mono"
                  value={asString(draft.server_username)}
                  onInput={(ev) =>
                    patch({ server_username: (ev.currentTarget as HTMLInputElement).value })
                  }
                />
              </div>
              <div class="ty-form-row" style={{ flex: 1, minWidth: '140px' }}>
                <label class="ty-form-row__label">{tr('Пароль', 'Password')}</label>
                {renderSecretInput('password')}
              </div>
            </div>
          </div>
          {renderTlsBlock()}
        </div>
      )}

      {isOpenconnect && (
        <div class="ty-stack" style={{ gap: '8px' }}>
          <div class="ty-device-card">
            <strong>OpenConnect</strong>
            <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
              <div class="ty-form-row" style={{ flex: 1, minWidth: '130px' }}>
                <label class="ty-form-row__label">Flavor</label>
                <input
                  type="text"
                  class="ty-input mono"
                  value={asString(draft.openconnect_flavor)}
                  onInput={(ev) =>
                    patch({ openconnect_flavor: (ev.currentTarget as HTMLInputElement).value })
                  }
                />
              </div>
              <div class="ty-form-row" style={{ flex: 1, minWidth: '130px' }}>
                <label class="ty-form-row__label">Address</label>
                <input
                  type="text"
                  class="ty-input mono"
                  value={asString(draft.openconnect_address)}
                  onInput={(ev) =>
                    patch({ openconnect_address: (ev.currentTarget as HTMLInputElement).value })
                  }
                />
              </div>
              <div class="ty-form-row" style={{ flex: 1, minWidth: '130px' }}>
                <label class="ty-form-row__label">URL path</label>
                <input
                  type="text"
                  class="ty-input mono"
                  value={asString(draft.openconnect_urlpath)}
                  onInput={(ev) =>
                    patch({ openconnect_urlpath: (ev.currentTarget as HTMLInputElement).value })
                  }
                />
              </div>
            </div>
            <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
              <div class="ty-form-row" style={{ flex: 1, minWidth: '140px' }}>
                <label class="ty-form-row__label">User-Agent</label>
                <input
                  type="text"
                  class="ty-input mono"
                  value={asString(draft.openconnect_user_agent)}
                  onInput={(ev) =>
                    patch({ openconnect_user_agent: (ev.currentTarget as HTMLInputElement).value })
                  }
                />
              </div>
              <div class="ty-form-row" style={{ flex: 1, minWidth: '130px' }}>
                <label class="ty-form-row__label">Hostname</label>
                <input
                  type="text"
                  class="ty-input mono"
                  value={asString(draft.openconnect_local_hostname)}
                  onInput={(ev) =>
                    patch({
                      openconnect_local_hostname: (ev.currentTarget as HTMLInputElement).value,
                    })
                  }
                />
              </div>
              <div class="ty-form-row" style={{ flex: 1, minWidth: '90px' }}>
                <label class="ty-form-row__label">MTU</label>
                <input
                  type="number"
                  class="ty-input ty-tabnum"
                  value={String(asNumber(draft.openconnect_mtu, 0))}
                  onInput={(ev) =>
                    patch({
                      openconnect_mtu: Number((ev.currentTarget as HTMLInputElement).value) || 0,
                    })
                  }
                />
              </div>
            </div>
            <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
              <div class="ty-form-row" style={{ flex: 1, minWidth: '140px' }}>
                <label class="ty-form-row__label">{tr('Логин', 'Username')}</label>
                <input
                  type="text"
                  class="ty-input mono"
                  value={asString(draft.server_username)}
                  onInput={(ev) =>
                    patch({ server_username: (ev.currentTarget as HTMLInputElement).value })
                  }
                />
              </div>
              <div class="ty-form-row" style={{ flex: 1, minWidth: '140px' }}>
                <label class="ty-form-row__label">{tr('Пароль', 'Password')}</label>
                {renderSecretInput('password')}
              </div>
            </div>
            <div class="ty-form-row">
              <label class="ty-form-row__label">Cookie</label>
              {renderSecretInput('openconnect_cookie')}
            </div>
            <div class="ty-row" style={{ gap: '12px', flexWrap: 'wrap' }}>
              {([
                ['openconnect_ip', 'IP'],
                ['openconnect_esp', 'ESP'],
                ['openconnect_dtls', 'DTLS'],
              ] as const).map(([key, labelText]) => (
                <label key={key} class="ty-row" style={{ gap: '6px' }}>
                  <Switch
                    checked={asBool(draft[key], false)}
                    onChange={(next) => patch({ [key]: next })}
                  />
                  <span>{labelText}</span>
                </label>
              ))}
            </div>
          </div>
          {renderTlsBlock()}
        </div>
      )}

      {isFptn && (
        <div class="ty-stack" style={{ gap: '8px' }}>
          <div class="ty-device-card">
            <strong>FPTN</strong>
            <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
              <div class="ty-form-row" style={{ flex: 1, minWidth: '140px' }}>
                <label class="ty-form-row__label">{tr('Логин', 'Username')}</label>
                <input
                  type="text"
                  class="ty-input mono"
                  value={asString(draft.server_username)}
                  onInput={(ev) =>
                    patch({ server_username: (ev.currentTarget as HTMLInputElement).value })
                  }
                />
              </div>
              <div class="ty-form-row" style={{ flex: 1, minWidth: '140px' }}>
                <label class="ty-form-row__label">{tr('Пароль', 'Password')}</label>
                {renderSecretInput('password')}
              </div>
            </div>
          </div>
          {renderTlsBlock()}
        </div>
      )}

      {isSocks && (
        <div class="ty-device-card">
          <div class="ty-form-row ty-form-row--switch">
            <label class="ty-form-row__label" for="ty-srv-socks-auth">
              {tr('Аутентификация (логин/пароль)', 'Authentication (user/pass)')}
            </label>
            <div class="ty-form-row__control">
              <Switch
                id="ty-srv-socks-auth"
                checked={asBool(draft.socks_auth_enabled, true)}
                onChange={(next) => patch({ socks_auth_enabled: next })}
              />
            </div>
          </div>
          {asBool(draft.socks_auth_enabled, true) && (
            <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
              <div class="ty-form-row" style={{ flex: 1, minWidth: '130px' }}>
                <label class="ty-form-row__label">{tr('Логин', 'Username')}</label>
                <input
                  type="text"
                  class="ty-input mono"
                  value={asString(draft.server_username)}
                  onInput={(ev) =>
                    patch({ server_username: (ev.currentTarget as HTMLInputElement).value })
                  }
                />
              </div>
              <div class="ty-form-row" style={{ flex: 1, minWidth: '140px' }}>
                <label class="ty-form-row__label">{tr('Пароль', 'Password')}</label>
                {renderSecretInput('password')}
              </div>
            </div>
          )}
        </div>
      )}

      {isHttpOrMixed && (
        <div class="ty-stack" style={{ gap: '8px' }}>
          <div class="ty-device-card" data-server-http-mixed="true">
            <div class="ty-form-row">
              <label class="ty-form-row__label">{tr('Шифрование', 'Security')}</label>
              <Select
                value={asString(draft.security, 'none') === 'tls' ? 'tls' : 'none'}
                options={[
                  { value: 'none', label: 'None' },
                  { value: 'tls', label: 'TLS' },
                ]}
                onChange={(next) => patch({ security: next })}
              />
            </div>
            <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
              <div class="ty-form-row" style={{ flex: 1, minWidth: '130px' }}>
                <label class="ty-form-row__label">{tr('Логин', 'Username')}</label>
                <input
                  type="text"
                  data-server-username="true"
                  class="ty-input mono"
                  value={asString(draft.server_username)}
                  onInput={(ev) =>
                    patch({ server_username: (ev.currentTarget as HTMLInputElement).value })
                  }
                />
              </div>
              <div class="ty-form-row" style={{ flex: 1, minWidth: '140px' }}>
                <label class="ty-form-row__label">{tr('Пароль', 'Password')}</label>
                {renderSecretInput('password')}
              </div>
            </div>
          </div>
          {asString(draft.security) === 'tls' && renderTlsBlock()}
        </div>
      )}

      {isWg && (
        <div class="ty-device-card">
          <div class="ty-row" style={{ justifyContent: 'space-between' }}>
            <strong>{proto === 'awg' ? 'AmneziaWG' : 'WireGuard'}</strong>
            <button
              type="button"
              class="btn btn-sm"
              disabled={busyKeygen}
              onClick={() => void handleKeygen('wg')}
            >
              {tr('Сгенерировать ключи', 'Generate keys')}
            </button>
          </div>
          <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
            <div class="ty-form-row" style={{ flex: 1, minWidth: '140px' }}>
              <label class="ty-form-row__label">{tr('Подсеть сервера', 'Server subnet')}</label>
              <input
                type="text"
                class="ty-input mono"
                value={asString(draft.awg_local_address, '10.8.0.1/24')}
                onInput={(ev) =>
                  patch({ awg_local_address: (ev.currentTarget as HTMLInputElement).value })
                }
              />
            </div>
            <div class="ty-form-row" style={{ flex: 1, minWidth: '140px' }}>
              <label class="ty-form-row__label">{tr('Адрес клиента (по умолч.)', 'Default client address')}</label>
              <input
                type="text"
                class="ty-input mono"
                data-server-awg-client-addr="true"
                value={asString(draft.awg_client_address, '10.8.0.2/32')}
                onInput={(ev) =>
                  patch({ awg_client_address: (ev.currentTarget as HTMLInputElement).value })
                }
              />
            </div>
            <div class="ty-form-row" style={{ flex: 1, minWidth: '120px' }}>
              <label class="ty-form-row__label">DNS</label>
              <input
                type="text"
                class="ty-input mono"
                value={asString(draft.awg_dns, '1.1.1.1')}
                onInput={(ev) => patch({ awg_dns: (ev.currentTarget as HTMLInputElement).value })}
              />
            </div>
            <div class="ty-form-row" style={{ flex: 1, minWidth: '90px' }}>
              <label class="ty-form-row__label">MTU</label>
              <input
                type="number"
                class="ty-input ty-tabnum"
                value={String(asNumber(draft.awg_mtu, 1280))}
                onInput={(ev) =>
                  patch({ awg_mtu: Number((ev.currentTarget as HTMLInputElement).value) || 1280 })
                }
              />
            </div>
            <div class="ty-form-row" style={{ flex: 1, minWidth: '90px' }}>
              <label class="ty-form-row__label">Keepalive</label>
              <input
                type="number"
                class="ty-input ty-tabnum"
                value={String(asNumber(draft.awg_keepalive, 25))}
                onInput={(ev) =>
                  patch({ awg_keepalive: Number((ev.currentTarget as HTMLInputElement).value) || 0 })
                }
              />
            </div>
          </div>
          {proto === 'awg' && (
            <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap', alignItems: 'center' }}>
              <div class="ty-form-row" style={{ flex: '0 1 160px' }}>
                <label class="ty-form-row__label">{tr('Версия AWG', 'AWG version')}</label>
                <Select
                  value={asString(draft.awg_version, '2.0')}
                  options={[
                    { value: '2.0', label: '2.0' },
                    { value: '3.0', label: '3.0' },
                    { value: '3.1', label: '3.1' },
                  ]}
                  onChange={(next) => patch({ awg_version: next })}
                />
              </div>
              <label class="ty-row" style={{ gap: '6px' }}>
                <Switch
                  checked={asBool(draft.awg_random_trailers, false)}
                  onChange={(next) => patch({ awg_random_trailers: next })}
                />
                <span>{tr('Случайные трейлеры', 'Random trailers')}</span>
              </label>
              <label class="ty-row" style={{ gap: '6px' }}>
                <Switch
                  checked={asBool(draft.awg_disable_cookies, false)}
                  onChange={(next) => patch({ awg_disable_cookies: next })}
                />
                <span>{tr('Отключить cookies', 'Disable cookies')}</span>
              </label>
            </div>
          )}
          <div class="ty-form-row">
            <label class="ty-form-row__label">{tr('Приватный ключ сервера', 'Server private key')}</label>
            {renderSecretInput('awg_private_key')}
          </div>
          <div class="ty-form-row">
            <label class="ty-form-row__label">{tr('Публичный ключ сервера', 'Server public key')}</label>
            <input
              type="text"
              class="ty-input mono"
              value={asString(draft.awg_server_public_key)}
              onInput={(ev) =>
                patch({ awg_server_public_key: (ev.currentTarget as HTMLInputElement).value })
              }
            />
          </div>
          <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
            <div class="ty-form-row" style={{ flex: 1, minWidth: '180px' }}>
              <label class="ty-form-row__label">{tr('Приватный ключ клиента (legacy)', 'Client private key (legacy)')}</label>
              {renderSecretInput('awg_client_private_key')}
            </div>
            <div class="ty-form-row" style={{ flex: 1, minWidth: '180px' }}>
              <label class="ty-form-row__label">{tr('Публичный ключ пира (legacy)', 'Peer public key (legacy)')}</label>
              <input
                type="text"
                class="ty-input mono"
                value={asString(draft.awg_peer_public_key)}
                onInput={(ev) =>
                  patch({ awg_peer_public_key: (ev.currentTarget as HTMLInputElement).value })
                }
              />
            </div>
          </div>
          <div class="ty-form-row">
            <label class="ty-form-row__label">Preshared Key</label>
            {renderSecretInput('awg_preshared_key')}
          </div>
          {proto === 'awg' && (
            <>
              <div class="ty-row" style={{ gap: '6px', flexWrap: 'wrap' }}>
                {(['awg_jc', 'awg_jmin', 'awg_jmax', 'awg_s1', 'awg_s2', 'awg_s3', 'awg_s4'] as const).map(
                  (k) => (
                    <div key={k} class="ty-form-row" style={{ flex: 1, minWidth: '72px' }}>
                      <label class="ty-form-row__label mono">{k.replace('awg_', '').toUpperCase()}</label>
                      <input
                        type="number"
                        min={0}
                        class="ty-input ty-tabnum"
                        value={String(asNumber(draft[k], 0))}
                        onInput={(ev) =>
                          patch({ [k]: Number((ev.currentTarget as HTMLInputElement).value) || 0 })
                        }
                      />
                    </div>
                  ),
                )}
              </div>
              <div class="ty-row" style={{ gap: '6px', flexWrap: 'wrap' }}>
                {(['awg_h1', 'awg_h2', 'awg_h3', 'awg_h4'] as const).map((k) => (
                  <div key={k} class="ty-form-row" style={{ flex: 1, minWidth: '100px' }}>
                    <label class="ty-form-row__label mono">{k.replace('awg_', '').toUpperCase()}</label>
                    <input
                      type="text"
                      class="ty-input mono"
                      value={asString(draft[k])}
                      onInput={(ev) =>
                        patch({ [k]: (ev.currentTarget as HTMLInputElement).value })
                      }
                    />
                  </div>
                ))}
              </div>
              <div class="ty-row" style={{ gap: '6px', flexWrap: 'wrap' }}>
                {(['awg_i1', 'awg_i2', 'awg_i3', 'awg_i4', 'awg_i5'] as const).map((k) => (
                  <div key={k} class="ty-form-row" style={{ flex: 1, minWidth: '110px' }}>
                    <label class="ty-form-row__label mono">{k.replace('awg_', '').toUpperCase()}</label>
                    <input
                      type="text"
                      class="ty-input mono"
                      placeholder={k === 'awg_i1' ? '<r 32><t>' : ''}
                      value={asString(draft[k])}
                      onInput={(ev) => patch({ [k]: (ev.currentTarget as HTMLInputElement).value })}
                    />
                  </div>
                ))}
              </div>
            </>
          )}
        </div>
      )}

      {isMtproto && (
        <div class="ty-device-card" data-server-mtproto-block="true">
          <div class="ty-form-row">
            <label class="ty-form-row__label">MTProto Secret</label>
            <div class="ty-row" style={{ gap: '6px' }}>
              <div style={{ flex: 1 }}>{renderSecretInput('mtproto_secret')}</div>
              <button
                type="button"
                class="btn btn-sm"
                disabled={busyKeygen}
                onClick={() => void handleKeygen('mtproto')}
              >
                <IconRefresh size={13} />
              </button>
            </div>
          </div>
          <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
            <div class="ty-form-row" style={{ flex: 1, minWidth: '140px' }}>
              <label class="ty-form-row__label">FakeTLS domain</label>
              <input
                type="text"
                class="ty-input mono"
                value={asString(draft.mtproto_faketls)}
                onInput={(ev) =>
                  patch({ mtproto_faketls: (ev.currentTarget as HTMLInputElement).value })
                }
              />
            </div>
            <div class="ty-form-row" style={{ flex: 1, minWidth: '140px' }}>
              <label class="ty-form-row__label">AdTag</label>
              <input
                type="text"
                class="ty-input mono"
                value={asString(draft.mtproto_adtag)}
                onInput={(ev) =>
                  patch({ mtproto_adtag: (ev.currentTarget as HTMLInputElement).value })
                }
              />
            </div>
          </div>
          <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
            <div class="ty-form-row" style={{ flex: 1, minWidth: '110px' }}>
              <label class="ty-form-row__label">Concurrency</label>
              <input
                type="number"
                min={0}
                class="ty-input ty-tabnum"
                value={String(asNumber(draft.mtproto_concurrency, 0))}
                onInput={(ev) =>
                  patch({
                    mtproto_concurrency: Number((ev.currentTarget as HTMLInputElement).value) || 0,
                  })
                }
              />
            </div>
            <div class="ty-form-row" style={{ flex: 1, minWidth: '110px' }}>
              <label class="ty-form-row__label">Prefer IP</label>
              <Select
                value={asString(draft.mtproto_prefer_ip, '')}
                options={[
                  { value: '', label: tr('Авто', 'Auto') },
                  { value: 'ipv4', label: 'IPv4' },
                  { value: 'ipv6', label: 'IPv6' },
                ]}
                onChange={(next) => patch({ mtproto_prefer_ip: next })}
              />
            </div>
            <div class="ty-form-row" style={{ flex: 1, minWidth: '120px' }}>
              <label class="ty-form-row__label">Domain fronting IP</label>
              <input
                type="text"
                class="ty-input mono"
                value={asString(draft.mtproto_domain_fronting_ip)}
                onInput={(ev) =>
                  patch({
                    mtproto_domain_fronting_ip: (ev.currentTarget as HTMLInputElement).value,
                  })
                }
              />
            </div>
            <div class="ty-form-row" style={{ flex: 1, minWidth: '100px' }}>
              <label class="ty-form-row__label">DF Port</label>
              <input
                type="number"
                min={0}
                max={65535}
                class="ty-input ty-tabnum"
                value={String(asNumber(draft.mtproto_domain_fronting_port, 0))}
                onInput={(ev) =>
                  patch({
                    mtproto_domain_fronting_port:
                      Number((ev.currentTarget as HTMLInputElement).value) || 0,
                  })
                }
              />
            </div>
          </div>
          <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
            <div class="ty-form-row" style={{ flex: 1, minWidth: '130px' }}>
              <label class="ty-form-row__label">Idle timeout</label>
              <input
                type="text"
                class="ty-input mono"
                placeholder="30s"
                value={asString(draft.mtproto_idle_timeout)}
                onInput={(ev) =>
                  patch({ mtproto_idle_timeout: (ev.currentTarget as HTMLInputElement).value })
                }
              />
            </div>
            <div class="ty-form-row" style={{ flex: 1, minWidth: '130px' }}>
              <label class="ty-form-row__label">Handshake timeout</label>
              <input
                type="text"
                class="ty-input mono"
                placeholder="15s"
                value={asString(draft.mtproto_handshake_timeout)}
                onInput={(ev) =>
                  patch({
                    mtproto_handshake_timeout: (ev.currentTarget as HTMLInputElement).value,
                  })
                }
              />
            </div>
          </div>
          <div class="ty-row" style={{ gap: '12px', flexWrap: 'wrap' }}>
            {([
              ['mtproto_telegram_ws', 'Telegram WS'],
              ['mtproto_padding', 'Padding'],
              ['mtproto_domain_fronting_proxy_protocol', 'DF Proxy Protocol'],
              ['mtproto_auto_update', 'Auto Update'],
              ['mtproto_allow_fallback_on_unknown_dc', 'Unknown DC Fallback'],
              ['mtproto_tolerate_time_skewness', 'Tolerate Time Skew'],
            ] as const).map(([key, label]) => (
              <label key={key} class="ty-row" style={{ gap: '6px' }}>
                <Switch
                  checked={asBool(draft[key], false)}
                  onChange={(next) => patch({ [key]: next })}
                />
                <span>{label}</span>
              </label>
            ))}
          </div>
        </div>
      )}

      {isTailscale && (
        <div class="ty-device-card" data-server-tailscale-block="true">
          <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
            <div class="ty-form-row" style={{ flex: 1, minWidth: '150px' }}>
              <label class="ty-form-row__label">Hostname</label>
              <input
                type="text"
                class="ty-input mono"
                value={asString(draft.tailscale_hostname)}
                onInput={(ev) =>
                  patch({ tailscale_hostname: (ev.currentTarget as HTMLInputElement).value })
                }
              />
            </div>
            <div class="ty-form-row" style={{ flex: 1, minWidth: '180px' }}>
              <label class="ty-form-row__label">Control URL</label>
              <input
                type="text"
                class="ty-input mono"
                data-server-ts-control-url="true"
                placeholder="https://controlplane.tailscale.com"
                value={asString(draft.tailscale_control_url)}
                onInput={(ev) =>
                  patch({ tailscale_control_url: (ev.currentTarget as HTMLInputElement).value })
                }
              />
            </div>
          </div>
          <div class="ty-form-row">
            <label class="ty-form-row__label">Auth Key</label>
            {renderSecretInput('tailscale_auth_key')}
          </div>
          <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
            <div class="ty-form-row" style={{ flex: 1, minWidth: '160px' }}>
              <label class="ty-form-row__label">Advertise routes</label>
              <input
                type="text"
                class="ty-input mono"
                placeholder="192.168.1.0/24"
                value={parseStringList(draft.tailscale_advertise_routes).join(', ')}
                onInput={(ev) =>
                  patch({
                    tailscale_advertise_routes: parseStringList(
                      (ev.currentTarget as HTMLInputElement).value,
                    ),
                  })
                }
              />
            </div>
            <div class="ty-form-row" style={{ flex: 1, minWidth: '160px' }}>
              <label class="ty-form-row__label">Use Exit Node</label>
              <input
                type="text"
                class="ty-input mono"
                value={asString(draft.tailscale_use_exit_node || draft.tailscale_exit_node)}
                onInput={(ev) =>
                  patch({
                    tailscale_use_exit_node: (ev.currentTarget as HTMLInputElement).value,
                  })
                }
              />
            </div>
          </div>
          <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
            <div class="ty-form-row" style={{ flex: 1, minWidth: '120px' }}>
              <label class="ty-form-row__label">Relay server port</label>
              <input
                type="text"
                class="ty-input mono"
                value={asString(draft.tailscale_relay_server_port)}
                onInput={(ev) =>
                  patch({
                    tailscale_relay_server_port: (ev.currentTarget as HTMLInputElement).value,
                  })
                }
              />
            </div>
            <div class="ty-form-row" style={{ flex: 2, minWidth: '180px' }}>
              <label class="ty-form-row__label">Relay static endpoints</label>
              <input
                type="text"
                class="ty-input mono"
                placeholder="203.0.113.10:40000"
                value={parseStringList(draft.tailscale_relay_server_static_endpoints).join(', ')}
                onInput={(ev) =>
                  patch({
                    tailscale_relay_server_static_endpoints: parseStringList(
                      (ev.currentTarget as HTMLInputElement).value,
                    ),
                  })
                }
              />
            </div>
          </div>
          <div class="ty-row" style={{ gap: '12px', flexWrap: 'wrap' }}>
            {([
              ['tailscale_advertise_exit_node', 'Advertise Exit Node', false],
              ['tailscale_accept_routes', 'Accept Routes', false],
              ['tailscale_ephemeral', 'Ephemeral', false],
              ['tailscale_accept_dns', 'Accept DNS', true],
              ['tailscale_accept_default_resolvers', 'Default Resolvers', true],
              ['tailscale_exit_node_allow_lan_access', 'Exit Node LAN Access', false],
              ['tailscale_auto_firewall', 'Auto Firewall', false],
            ] as const).map(([key, label, defVal]) => (
              <label key={key} class="ty-row" style={{ gap: '6px' }}>
                <Switch
                  checked={asBool(draft[key], defVal)}
                  onChange={(next) => patch({ [key]: next })}
                />
                <span>{label}</span>
              </label>
            ))}
          </div>
        </div>
      )}

      {isJson && (
        <div class="ty-form-row">
          <label class="ty-form-row__label">Inbound JSON</label>
          <textarea
            class="ty-textarea mono"
            rows={8}
            value={asString(draft.inbound_json)}
            onInput={(ev) =>
              patch({ inbound_json: (ev.currentTarget as HTMLTextAreaElement).value })
            }
          />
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
