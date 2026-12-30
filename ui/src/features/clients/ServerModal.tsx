import { useMemo, useRef, useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
import type { JsonRecord } from '../../api/types';
import { FormRow, SwitchRow } from '../../components/FormRow';
import { IconEye, IconRefresh, IconZap } from '../../components/Icons';
import { ModalActions } from '../../components/Modal';
import { SearchableMultiSelect } from '../../components/SearchableMultiSelect';
import { Select } from '../../components/Select';
import { Switch } from '../../components/Switch';
import { tr } from '../../i18n';
import { showToast } from '../../store/toastStore';
import { asBool, asNumber, asString } from '../dashboard/helpers';
import { getFieldDesc } from '../routes/fieldDescs';
import {
  COMMON_COUNTRY_CHOICES,
  TLS_ALPN_CHOICES,
  entityId,
  entityLabel,
  getUtlsFingerprintOptions,
  makeId,
  mapPairs,
  parseStringList,
} from '../routes/types';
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

const NUM_FIELDS = [
  'listen_port', 'public_port', 'vmess_alter_id', 'reality_handshake_server_port',
  'kcp_mtu', 'kcp_tti', 'kcp_uplink_capacity', 'kcp_downlink_capacity',
  'kcp_read_buffer_size', 'kcp_write_buffer_size', 'tewfai_mtu', 'tewfai_max_streams',
  'wdtt_raw_port', 'wdtt_mtu', 'hysteria2_up_mbps', 'hysteria2_down_mbps',
  'shadowtls_handshake_server_port', 'shadowtls_version', 'masque_mtu', 'openconnect_mtu',
  'awg_mtu', 'awg_jc', 'awg_jmin', 'awg_jmax', 'awg_s1', 'awg_s2', 'awg_s3', 'awg_s4',
  'awg_itime', 'awg_keepalive', 'mtproto_concurrency', 'mtproto_domain_fronting_port',
] as const;

export function ServerModal({ initial, sections, onClose, onSaved }: ServerModalProps) {
  const isNew = !initial || !entityId(initial);
  const [saving, setSaving] = useState(false);
  const [busyKeygen, setBusyKeygen] = useState(false);
  const [error, setError] = useState('');
  const [revealed, setRevealed] = useState<Record<string, boolean>>({});
  const redactedOriginals = useRef<Set<string>>(
    new Set(SERVER_SECRET_FIELDS.filter((key) => isRedactedValue(initial?.[key]))),
  );

  const [draft, setDraft] = useState<JsonRecord>(() => {
    const base: JsonRecord = initial ? { ...initial } : {};
    const legacyExitNode = asString(base.tailscale_exit_node);
    delete base.tailscale_exit_node;
    delete base.server_country;
    return {
      ...base,
      id: entityId(base) || makeId('srv'),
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
      open_firewall_port: base.open_firewall_port === undefined ? true : asBool(base.open_firewall_port, true),
      behind_reverse_proxy: asBool(base.behind_reverse_proxy, false),
      routing_mode: asString(base.routing_mode, 'rules'),
      routing_section: asString(base.routing_section, ''),
      security: asString(base.security, 'reality'),
      transport: asString(base.transport, 'tcp'),
      socks_auth_enabled: base.socks_auth_enabled === undefined ? true : asBool(base.socks_auth_enabled, true),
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
  const transport = asString(draft.transport, 'tcp').toLowerCase();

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
          autoComplete="new-password"
          value={redacted ? '' : asString(raw, '')}
          placeholder={redacted ? tr('Сохранён (введите новое значение для замены)', 'Saved (enter new value to replace)') : placeholder}
          onInput={(ev) => {
            const val = (ev.currentTarget as HTMLInputElement).value;
            patch({ [key]: !val && redactedOriginals.current.has(key) ? REDACTED_SENTINEL : val });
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

  const sTxt = (k: string, lbl: string, opts?: { ph?: string; attr?: string; def?: string; mono?: boolean; id?: string }) => (
    <FormRow key={k} label={lbl} desc={getFieldDesc(k)} htmlFor={opts?.id}>
      <input
        id={opts?.id}
        type="text"
        class={`ty-input${opts?.mono === false ? '' : ' mono'}`}
        placeholder={opts?.ph}
        value={asString(draft[k], opts?.def ?? '')}
        {...(opts?.attr ? { [opts.attr]: 'true' } : {})}
        onInput={(ev) => patch({ [k]: (ev.currentTarget as HTMLInputElement).value })}
      />
    </FormRow>
  );

  const sSel = (k: string, lbl: string, options: Array<{ value: string; label: string }>, def = '', attr?: string) => (
    <FormRow key={k} label={lbl} desc={getFieldDesc(k)}>
      <div {...(attr ? { [attr]: 'true' } : {})}>
        <Select value={asString(draft[k], def)} options={options} onChange={(next) => patch({ [k]: next })} />
      </div>
    </FormRow>
  );

  const sNum = (k: string, lbl: string, opts?: { min?: number; max?: number; def?: number; attr?: string; id?: string }) => (
    <FormRow key={k} label={lbl} desc={getFieldDesc(k)} htmlFor={opts?.id}>
      <input
        id={opts?.id}
        type="number"
        min={opts?.min ?? 0}
        max={opts?.max}
        class="ty-input ty-tabnum"
        value={String(asNumber(draft[k], opts?.def ?? 0))}
        {...(opts?.attr ? { [opts.attr]: 'true' } : {})}
        onInput={(ev) => patch({ [k]: Number((ev.currentTarget as HTMLInputElement).value) || 0 })}
      />
    </FormRow>
  );

  const sLst = (k: string, lbl: string, ph?: string, attr?: string) => (
    <FormRow key={k} label={lbl} desc={getFieldDesc(k)}>
      <input
        type="text"
        class="ty-input mono"
        placeholder={ph}
        value={parseStringList(draft[k]).join(', ')}
        {...(attr ? { [attr]: 'true' } : {})}
        onInput={(ev) => patch({ [k]: parseStringList((ev.currentTarget as HTMLInputElement).value) })}
      />
    </FormRow>
  );

  const sKeygenRow = (k: string, lbl: string, kind: string, secret = false, attr?: string) => (
    <FormRow key={k} label={lbl} desc={getFieldDesc(k)}>
      <div class="ty-row" style={{ gap: '6px' }}>
        <div style={{ flex: 1 }}>
          {secret ? (
            renderSecretInput(k)
          ) : (
            <input
              type="text"
              class="ty-input mono"
              value={asString(draft[k])}
              {...(attr ? { [attr]: 'true' } : {})}
              onInput={(ev) => patch({ [k]: (ev.currentTarget as HTMLInputElement).value })}
            />
          )}
        </div>
        <button type="button" class="btn btn-sm" disabled={busyKeygen} onClick={() => void handleKeygen(kind)}>
          <IconRefresh size={13} />
        </button>
      </div>
    </FormRow>
  );

  const sSw = (k: string, lbl: string, def = false, id?: string, attr?: string) => {
    const desc = getFieldDesc(k);
    return (
      <div key={k} class="ty-form-row ty-form-row--switch">
        <div>
          {id ? <label class="ty-form-row__label" for={id}>{lbl}</label> : <div class="ty-form-row__label">{lbl}</div>}
          {desc && <div class="ty-form-row__desc">{desc}</div>}
        </div>
        <div class="ty-form-row__control">
          <Switch
            id={id}
            checked={asBool(draft[k], def)}
            {...(attr ? { [attr]: 'true' } : {})}
            onChange={(next) => patch({ [k]: next })}
          />
        </div>
      </div>
    );
  };

  const handleAutoConfigure = async () => {
    setBusyKeygen(true);
    setError('');
    try {
      const res = await endpoints.servers.autoConfigure({ protocol: proto });
      const next: JsonRecord = { ...res };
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
      for (const secretKey of SERVER_SECRET_FIELDS) {
        if (next[secretKey] !== undefined && !isRedactedValue(next[secretKey])) {
          redactedOriginals.current.delete(secretKey);
        }
      }
      showToast(tr('Параметры сгенерированы', 'Server parameters generated'), 'success');
    } catch (err) {
      setError(err instanceof Error ? err.message : tr('Ошибка авто-настройки', 'Auto-configure failed'));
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
        patch({ awg_private_key: asString(res.private_key), awg_server_public_key: asString(res.public_key) });
      } else if (kind === 'uuid') {
        patch({ server_uuid: asString(res.uuid) });
      } else if (kind === 'password' || kind === 'ss2022') {
        redactedOriginals.current.delete('password');
        patch({ password: asString(kind === 'ss2022' ? res.key : res.password) });
      } else if (kind === 'mtproto') {
        redactedOriginals.current.delete('mtproto_secret');
        patch({ mtproto_secret: asString(res.secret) });
      } else if (kind === 'tls_cert') {
        if (asBool(res.ok, true)) {
          patch({ tls_certificate_path: asString(res.cert_path), tls_key_path: asString(res.key_path) });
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
    if (proto !== 'tailscale' && proto !== 'json_inbound' && (!Number.isInteger(port) || port < 1 || port > 65535)) {
      setError(tr('Порт должен быть от 1 до 65535', 'Port must be between 1 and 65535'));
      return;
    }
    const payload: JsonRecord = { ...draft, label: trimmedLabel };
    for (const numKey of NUM_FIELDS) {
      if (payload[numKey] !== undefined && payload[numKey] !== null && payload[numKey] !== '') {
        payload[numKey] = Math.max(0, Math.floor(Number(payload[numKey]) || 0));
      } else if (numKey === 'listen_port' || numKey === 'public_port') {
        payload[numKey] = 0;
      }
    }
    for (const secretKey of SERVER_SECRET_FIELDS) {
      if (redactedOriginals.current.has(secretKey) && !asString(payload[secretKey]).trim()) {
        payload[secretKey] = REDACTED_SENTINEL;
      }
    }
    setSaving(true);
    setError('');
    try {
      await endpoints.servers.save(payload);
      showToast(isNew ? tr('Сервер добавлен', 'Server added') : tr('Сервер обновлён', 'Server updated'), 'success');
      onSaved();
      onClose();
    } catch (err) {
      setError(err instanceof Error ? err.message : tr('Ошибка сохранения сервера', 'Failed to save server'));
    } finally {
      setSaving(false);
    }
  };

  const renderTlsBlock = () => (
    <div class="ty-device-card" data-server-tls-block="true">
      <div class="ty-row" style={{ justifyContent: 'space-between' }}>
        <strong>TLS</strong>
        <button type="button" class="btn btn-sm" disabled={busyKeygen} onClick={() => void handleKeygen('tls_cert')}>
          {tr('Самоподписанный сертификат', 'Self-signed cert')}
        </button>
      </div>
      {sTxt('tls_server_name', 'SNI', { ph: 'vpn.example.com', attr: 'data-server-tls-sni' })}
      {sTxt('tls_certificate_path', tr('Сертификат (.crt / .pem)', 'Certificate path'), { ph: '/etc/tachyon/server-certs/server.crt' })}
      {sTxt('tls_key_path', tr('Приватный ключ (.key)', 'Key path'), { ph: '/etc/tachyon/server-certs/server.key' })}
      <FormRow label="ALPN" desc={getFieldDesc('tls_alpn')}>
        <SearchableMultiSelect values={parseStringList(draft.tls_alpn)} choices={TLS_ALPN_CHOICES} allowCustom showChips onChange={(next) => patch({ tls_alpn: next })} />
      </FormRow>
    </div>
  );

  return (
    <div class="ty-schema-form">
      <div class="ty-row" style={{ justifyContent: 'space-between', flexWrap: 'wrap', gap: '8px', marginBottom: '6px' }}>
        <span class="ty-muted" style={{ fontSize: '12px' }}>
          ID: <span class="mono">{asString(draft.id)}</span>
        </span>
        <button type="button" class="btn btn-sm btn-primary" disabled={busyKeygen} onClick={() => void handleAutoConfigure()}>
          <IconZap size={13} />
          <span>{tr('Авто-настройка', 'Auto-configure')}</span>
        </button>
      </div>
      {error && <div class="ty-form-row__error" role="alert">{error}</div>}

      {sSw('enabled', tr('Включить сервер', 'Enable server'), true, 'ty-srv-enabled')}
      {sTxt('label', tr('Название', 'Label'), { ph: tr('Например: Внешний VLESS', 'e.g. External VLESS'), attr: 'data-server-label', mono: false, id: 'ty-srv-label' })}
      <FormRow label={tr('Протокол', 'Protocol')} htmlFor="ty-srv-proto">
        <Select
          id="ty-srv-proto"
          value={proto}
          options={[...SERVER_PROTOCOL_OPTIONS]}
          onChange={(next) => {
            const norm = next.toLowerCase();
            patch(!initial && (norm === 'http' || norm === 'mixed' || norm === 'socks') ? { protocol: next, security: 'none' } : { protocol: next });
          }}
        />
      </FormRow>
      <FormRow label={tr('Страна (ISO)', 'Country (ISO)')} desc={getFieldDesc('country')} htmlFor="ty-srv-country">
        <input id="ty-srv-country" type="text" class="ty-input mono" list="ty-srv-countries" placeholder="DE" value={asString(draft.country)} onInput={(ev) => patch({ country: (ev.currentTarget as HTMLInputElement).value })} />
        <datalist id="ty-srv-countries">{COMMON_COUNTRY_CHOICES.map((c) => <option key={c.value} value={c.value}>{c.label}</option>)}</datalist>
      </FormRow>
      {sTxt('listen', tr('Адрес прослушивания', 'Listen address'), { def: '0.0.0.0', id: 'ty-srv-listen' })}
      {sNum('listen_port', tr('Порт', 'Port'), { min: 1, max: 65535, def: 443, id: 'ty-srv-port' })}
      {sTxt('listen_port_range', tr('Диапазон портов', 'Port range'), { ph: '20000:20050', id: 'ty-srv-port-range' })}
      {sTxt('public_host', tr('Публичный хост / домен', 'Public host / domain'), { ph: 'vpn.example.com', id: 'ty-srv-pub-host' })}
      {sNum('public_port', tr('Внешний порт', 'Public port'), { max: 65535, id: 'ty-srv-pub-port' })}
      <FormRow label={tr('Маршрутизация трафика', 'Routing mode')} htmlFor="ty-srv-routing">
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
      </FormRow>
      {asString(draft.routing_mode) === 'section' && (
        <FormRow label={tr('Секция', 'Section')} htmlFor="ty-srv-sec">
          <Select id="ty-srv-sec" value={asString(draft.routing_section)} options={sectionOptions} onChange={(next) => patch({ routing_section: next })} />
        </FormRow>
      )}
      {sSw('open_firewall_port', tr('Открыть порт в межсетевом экране', 'Open firewall port'), true, 'ty-srv-fw')}
      {sSw('behind_reverse_proxy', tr('За обратным прокси (reverse proxy)', 'Behind reverse proxy'), false, 'ty-srv-rproxy', 'data-server-reverse-proxy')}

      <div class="ty-device-card" data-server-isolation-block="true">
        <SwitchRow
          id="ty-srv-isolate-lan"
          label={tr('Изолировать локальную сеть (LAN) для клиентов', 'Isolate LAN for users')}
          checked={asBool(draft.isolate_lan_for_users, false)}
          onChange={(next) => patch({ isolate_lan_for_users: next })}
        />
        {asBool(draft.isolate_lan_for_users, false) && (
          <>
            {sLst('isolated_users', tr('Изолированные пользователи', 'Isolated users'), 'alice, bob', 'data-server-isolated-users')}
            {sLst('isolated_subnets', tr('Изолированные подсети (CIDR)', 'Isolated subnets (CIDR)'), '192.168.1.0/24')}
          </>
        )}
      </div>

      {isVlessFamily && (
        <>
          <FormRow label={tr('Шифрование', 'Security')} htmlFor="ty-srv-sec-mode">
            <Select
              id="ty-srv-sec-mode"
              value={asString(draft.security, 'reality')}
              options={[{ value: 'reality', label: 'Reality' }, { value: 'tls', label: 'TLS' }, { value: 'none', label: 'None' }]}
              onChange={(next) => patch({ security: next })}
            />
          </FormRow>
          <FormRow label={tr('Транспорт', 'Transport')} htmlFor="ty-srv-trans">
            <Select id="ty-srv-trans" value={asString(draft.transport, 'tcp')} options={[...SERVER_TRANSPORT_OPTIONS]} onChange={(next) => patch({ transport: next })} />
          </FormRow>
          {proto !== 'trojan'
            ? sKeygenRow('server_uuid', 'UUID', 'uuid')
            : sKeygenRow('password', tr('Пароль', 'Password'), 'password', true)}
          {proto === 'vmess' && sNum('vmess_alter_id', tr('Идентификатор Alter ID', 'Alter ID'), { attr: 'data-server-vmess-alter-id' })}
          {proto === 'vless' && (
            <>
              {sSel('vless_flow', tr('Управление потоком (Flow)', 'Flow'), [{ value: '', label: tr('Нет', 'None') }, { value: 'xtls-rprx-vision', label: 'xtls-rprx-vision' }], 'xtls-rprx-vision')}
              {sSel('client_fingerprint', tr('Отпечаток TLS (Fingerprint)', 'Fingerprint'), getUtlsFingerprintOptions(), 'chrome')}
            </>
          )}
          {(transport === 'ws' || transport === 'http' || transport === 'httpupgrade' || transport === 'xhttp' || transport === 'grpc') && (
            transport === 'grpc' ? (
              sTxt('transport_service_name', tr('Имя сервиса gRPC', 'gRPC Service Name'))
            ) : (
              <>
                {sTxt('transport_path', tr('Путь транспорта', 'Path'), { ph: '/ws' })}
                {sTxt('transport_host', tr('Заголовок Host', 'Host'))}
                {transport === 'xhttp' && (
                  <>
                    <FormRow label={tr('Режим XHTTP', 'XHTTP Mode')}>
                      <Select
                        value={asString(draft.transport_xhttp_mode, 'auto')}
                        options={[
                          { value: 'auto', label: tr('Авто', 'auto') },
                          { value: 'packet-up', label: 'packet-up' },
                          { value: 'stream-up', label: 'stream-up' },
                          { value: 'stream-one', label: 'stream-one' },
                        ]}
                        onChange={(next) => patch({ transport_xhttp_mode: next })}
                      />
                    </FormRow>
                    {sLst('transport_hosts', tr('Хосты транспорта', 'Transport Hosts'), 'cdn1.example.com, cdn2.example.com')}
                  </>
                )}
              </>
            )
          )}
          {transport === 'kcp' && (
            <div class="ty-device-card">
              <strong>mKCP</strong>
              <FormRow label={tr('Тип заголовка mKCP', 'Header type')}>
                <Select
                  value={asString(draft.kcp_header_type, 'none')}
                  options={[
                    { value: 'none', label: tr('Без маскировки', 'none') },
                    { value: 'srtp', label: 'SRTP' },
                    { value: 'utp', label: 'uTP' },
                    { value: 'wechat-video', label: 'WeChat Video' },
                    { value: 'dtls', label: 'DTLS' },
                    { value: 'wireguard', label: 'WireGuard' },
                  ]}
                  onChange={(next) => patch({ kcp_header_type: next })}
                />
              </FormRow>
              {sTxt('kcp_seed', tr('Ключ генерации (Seed)', 'Seed'))}
              {sNum('kcp_mtu', tr('MTU пакета mKCP', 'mKCP MTU'))}
              {sNum('kcp_tti', tr('Интервал TTI (мс)', 'TTI (ms)'))}
              {sNum('kcp_uplink_capacity', tr('Отправка (МБ/с)', 'Uplink (MB/s)'))}
              {sNum('kcp_downlink_capacity', tr('Приём (МБ/с)', 'Downlink (MB/s)'))}
              {sNum('kcp_read_buffer_size', tr('Буфер чтения (МБ)', 'Read buffer (MB)'))}
              {sNum('kcp_write_buffer_size', tr('Буфер записи (МБ)', 'Write buffer (MB)'))}
              {sSw('kcp_congestion', tr('Контроль перегрузки', 'Congestion control'))}
              {sSw('kcp_raw', tr('Прямой режим (Raw)', 'Raw mode'))}
            </div>
          )}
          {asString(draft.security) === 'reality' && (
            <div class="ty-device-card">
              <div class="ty-row" style={{ justifyContent: 'space-between' }}>
                <strong>Reality</strong>
                <button type="button" class="btn btn-sm" disabled={busyKeygen} onClick={() => void handleKeygen('reality')}>
                  {tr('Сгенерировать пару ключей', 'Generate keypair')}
                </button>
              </div>
              {sTxt('reality_handshake_server', tr('Сервер маскировки (SNI)', 'SNI (handshake server)'), { def: 'www.microsoft.com' })}
              <FormRow label={tr('Приватный ключ', 'Private key')}>{renderSecretInput('reality_private_key')}</FormRow>
              {sTxt('reality_public_key', tr('Публичный ключ', 'Public key'))}
              {sTxt('reality_short_id', tr('Короткий ID Reality', 'Short ID'))}
              {sTxt('reality_max_time_difference', tr('Макс. расхождение времени', 'Max time difference'), { ph: '1m', attr: 'data-server-reality-max-time' })}
            </div>
          )}
          {asString(draft.security) === 'tls' && renderTlsBlock()}
        </>
      )}

      {proto === 'shadowsocks' && (
        <div class="ty-device-card">
          <FormRow label={tr('Метод шифрования', 'Cipher method')}>
            <Select value={asString(draft.method, '2022-blake3-aes-128-gcm')} options={[...SS_METHOD_OPTIONS]} onChange={(next) => patch({ method: next })} />
          </FormRow>
          {sKeygenRow('password', tr('Ключ / пароль', 'Key / password'), 'ss2022', true)}
          {sSel('plugin', tr('Плагин', 'Plugin'), [{ value: '', label: tr('Нет', 'None') }, ...mapPairs('obfs-local;v2ray-plugin')], '', 'data-server-plugin')}
          {sTxt('plugin_opts', tr('Параметры плагина', 'Plugin options'), { ph: 'obfs=http;obfs-host=...' })}
        </div>
      )}

      {(proto === 'hysteria2' || proto === 'tuic') && (
        <div class="ty-stack" style={{ gap: '8px' }}>
          <div class="ty-device-card">
            {proto === 'tuic' && sKeygenRow('server_uuid', 'UUID', 'uuid', false, 'data-server-tuic-uuid')}
            {sKeygenRow('password', tr('Пароль', 'Password'), 'password', true)}
            {proto === 'hysteria2' ? (
              <>
                {sNum('hysteria2_up_mbps', tr('Отдача (Мбит/с)', 'Up (Mbps)'))}
                {sNum('hysteria2_down_mbps', tr('Приём (Мбит/с)', 'Down (Mbps)'))}
                <FormRow label={tr('Обфускация', 'Obfuscation')}>
                  <Select
                    value={asString(draft.hysteria2_obfs_type)}
                    options={[{ value: '', label: tr('Нет', 'None') }, { value: 'salamander', label: 'Salamander' }]}
                    onChange={(next) => patch({ hysteria2_obfs_type: next })}
                  />
                </FormRow>
                {asString(draft.hysteria2_obfs_type) === 'salamander' && (
                  <FormRow label={tr('Пароль обфускации', 'Obfs password')}>{renderSecretInput('hysteria2_obfs_password')}</FormRow>
                )}
              </>
            ) : (
              <FormRow label={tr('Контроль перегрузки', 'Congestion control')}>
                <Select
                  value={asString(draft.tuic_congestion_control, 'bbr')}
                  options={[{ value: 'bbr', label: 'BBR' }, { value: 'cubic', label: 'CUBIC' }, { value: 'new_reno', label: 'NewReno' }]}
                  onChange={(next) => patch({ tuic_congestion_control: next })}
                />
              </FormRow>
            )}
          </div>
          {renderTlsBlock()}
        </div>
      )}

      {proto === 'anytls' && (
        <div class="ty-stack" style={{ gap: '8px' }}>
          <div class="ty-device-card">
            <strong>AnyTLS</strong>
            {sKeygenRow('password', tr('Пароль', 'Password'), 'password', true)}
            <FormRow label={tr('Схема заполнения (Padding)', 'Padding scheme')}>
              <textarea
                data-server-anytls-padding="true"
                class="ty-textarea mono"
                rows={3}
                value={asString(draft.anytls_padding_scheme)}
                onInput={(ev) => patch({ anytls_padding_scheme: (ev.currentTarget as HTMLTextAreaElement).value })}
              />
            </FormRow>
          </div>
          {renderTlsBlock()}
        </div>
      )}

      {proto === 'shadowtls' && (
        <div class="ty-stack" style={{ gap: '8px' }}>
          <div class="ty-device-card">
            <strong>ShadowTLS</strong>
            <FormRow label={tr('Версия', 'Version')}>
              <Select
                value={String(asNumber(draft.shadowtls_version, 3) || 3)}
                options={[{ value: '1', label: 'v1' }, { value: '2', label: 'v2' }, { value: '3', label: 'v3' }]}
                onChange={(next) => patch({ shadowtls_version: Number(next) || 3 })}
              />
            </FormRow>
            {sTxt('shadowtls_handshake_server', tr('Сервер рукопожатия', 'Handshake server'), { ph: 'www.microsoft.com' })}
            {sNum('shadowtls_handshake_server_port', tr('Порт', 'Port'), { def: 443 })}
            {sTxt('shadowtls_detour', tr('Каскадный узел (Detour)', 'Detour'))}
            <FormRow label={tr('Пароль', 'Password')}>{renderSecretInput('password')}</FormRow>
          </div>
          {renderTlsBlock()}
        </div>
      )}

      {(proto === 'naive' || proto === 'trusttunnel' || proto === 'fptn') && (
        <div class="ty-stack" style={{ gap: '8px' }}>
          <div class="ty-device-card">
            <strong>{proto === 'naive' ? 'NaiveProxy' : proto === 'fptn' ? 'FPTN' : 'TrustTunnel'}</strong>
            {proto === 'trusttunnel' && sSw('trusttunnel_quic', 'QUIC')}
            {sTxt('server_username', tr('Логин', 'Username'))}
            <FormRow label={tr('Пароль', 'Password')}>{renderSecretInput('password')}</FormRow>
          </div>
          {renderTlsBlock()}
        </div>
      )}

      {proto === 'mieru' && (
        <div class="ty-device-card">
          <strong>Mieru</strong>
          <FormRow label={tr('Транспорт', 'Transport')}>
            <Select value={asString(draft.mieru_transport, 'TCP')} options={[{ value: 'TCP', label: 'TCP' }, { value: 'UDP', label: 'UDP' }]} onChange={(next) => patch({ mieru_transport: next })} />
          </FormRow>
          {sTxt('server_username', tr('Логин', 'Username'))}
          <FormRow label={tr('Пароль', 'Password')}>{renderSecretInput('password')}</FormRow>
        </div>
      )}

      {proto === 'snell' && (
        <div class="ty-device-card">
          <strong>Snell</strong>
          {sKeygenRow('password', tr('Ключ PSK / пароль', 'PSK / Password'), 'password', true)}
          {sTxt('plugin', tr('Плагин / обфускация', 'Obfs / Plugin'))}
          {sTxt('plugin_opts', tr('Параметры плагина', 'Plugin options'))}
        </div>
      )}

      {proto === 'tewfai' && (
        <div class="ty-device-card">
          <strong>TewFai</strong>
          {sTxt('tewfai_uuid', 'UUID TewFai')}
          <FormRow label={tr('Пароль TewFai', 'TewFai Password')} desc={getFieldDesc('tewfai_password')}>{renderSecretInput('tewfai_password')}</FormRow>
          {sSel('tewfai_inbound_transport', tr('Транспорт', 'Transport'), mapPairs('tcp:TCP;quic:QUIC'), 'tcp')}
          {sSel('tewfai_inner_cipher', tr('Внутренний шифр', 'Inner cipher'), mapPairs('aes-256-gcm;none'), 'aes-256-gcm')}
          {sSel('tewfai_shaper_profile', tr('Профиль шейпера', 'Shaper profile'), mapPairs('adaptive;fixed;off'), 'adaptive')}
          {sSel('tewfai_morph_profile', tr('Профиль маскирования', 'Morph profile'), mapPairs('auto;browsing;video;webrtc;bulk'), 'auto')}
          {sNum('tewfai_mtu', 'MTU')}
          {sNum('tewfai_max_streams', tr('Макс. потоков', 'Max streams'))}
          {sSw('tewfai_pqc_enabled', 'PQC')}
          {sSw('tewfai_handover_enabled', 'Handover')}
          {sSw('tewfai_fec_enabled', 'FEC')}
          {sSw('tewfai_shaper_enabled', tr('Шейпер', 'Shaper'))}
        </div>
      )}

      {proto === 'wdtt' && (
        <div class="ty-device-card" data-server-wdtt-block="true">
          <strong>CSQTT / WDTT v3</strong>
          {sSel('wdtt_mode', tr('Режим', 'Mode'), mapPairs('csqtt;csqtt_v1;wg;raw;all'), 'csqtt', 'data-server-wdtt-mode')}
          {sSel('wdtt_obfs', tr('Обфускация', 'Obfuscation'), mapPairs('audio;video;unified'), 'audio')}
          {sNum('wdtt_raw_port', tr('RAW-порт', 'Raw port'))}
          {sNum('wdtt_mtu', 'MTU', { def: 1350 })}
          {sTxt('wdtt_network', tr('Подсеть туннеля', 'Network'), { def: '10.66.0.1/16' })}
          {sTxt('wdtt_ipv4_pool', tr('Пул IPv4', 'IPv4 pool'))}
          {sTxt('wdtt_raw_ipv4_pool', tr('RAW-пул IPv4', 'Raw IPv4 pool'))}
          {sTxt('wdtt_client_dns', tr('DNS клиента', 'Client DNS'))}
        </div>
      )}

      {proto === 'masque' && (
        <div class="ty-stack" style={{ gap: '8px' }}>
          <div class="ty-device-card">
            <strong>MASQUE</strong>
            {sTxt('masque_ipv4_pool', tr('Пул IPv4', 'IPv4 pool'))}
            {sTxt('masque_ipv6_pool', tr('Пул IPv6', 'IPv6 pool'))}
            {sNum('masque_mtu', 'MTU', { def: 1280 })}
          </div>
          {renderTlsBlock()}
        </div>
      )}

      {proto === 'openconnect' && (
        <div class="ty-stack" style={{ gap: '8px' }}>
          <div class="ty-device-card">
            <strong>OpenConnect</strong>
            {sSel('openconnect_flavor', tr('Тип (Flavor)', 'Flavor'), mapPairs('anyconnect:AnyConnect;gp:GlobalProtect;globalprotect:GlobalProtect (full);nc:Juniper NC;pulse:Pulse Secure;f5:F5;fortinet:Fortinet;array:Array'), 'anyconnect')}
            {sTxt('openconnect_address', tr('Адрес туннеля', 'Address'))}
            {sTxt('openconnect_urlpath', tr('Путь URL', 'URL path'))}
            {sTxt('openconnect_user_agent', 'User-Agent')}
            {sTxt('openconnect_local_hostname', tr('Имя хоста', 'Hostname'))}
            {sNum('openconnect_mtu', 'MTU')}
            {sTxt('server_username', tr('Логин', 'Username'))}
            <FormRow label={tr('Пароль', 'Password')}>{renderSecretInput('password')}</FormRow>
            <FormRow label="Cookie">{renderSecretInput('openconnect_cookie')}</FormRow>
            {sSw('openconnect_ip', 'IP')}
            {sSw('openconnect_esp', 'ESP')}
            {sSw('openconnect_dtls', 'DTLS')}
          </div>
          {renderTlsBlock()}
        </div>
      )}

      {proto === 'socks' && (
        <div class="ty-device-card">
          {sSw('socks_auth_enabled', tr('Аутентификация (логин/пароль)', 'Authentication (user/pass)'), true, 'ty-srv-socks-auth')}
          {asBool(draft.socks_auth_enabled, true) && (
            <>
              {sTxt('server_username', tr('Логин', 'Username'))}
              <FormRow label={tr('Пароль', 'Password')}>{renderSecretInput('password')}</FormRow>
            </>
          )}
        </div>
      )}

      {(proto === 'http' || proto === 'mixed') && (
        <div class="ty-stack" style={{ gap: '8px' }}>
          <div class="ty-device-card" data-server-http-mixed="true">
            <FormRow label={tr('Шифрование', 'Security')}>
              <Select
                value={asString(draft.security, 'none') === 'tls' ? 'tls' : 'none'}
                options={[{ value: 'none', label: 'None' }, { value: 'tls', label: 'TLS' }]}
                onChange={(next) => patch({ security: next })}
              />
            </FormRow>
            {sTxt('server_username', tr('Логин', 'Username'), { attr: 'data-server-username' })}
            <FormRow label={tr('Пароль', 'Password')}>{renderSecretInput('password')}</FormRow>
          </div>
          {asString(draft.security) === 'tls' && renderTlsBlock()}
        </div>
      )}

      {isWg && (
        <div class="ty-device-card">
          <div class="ty-row" style={{ justifyContent: 'space-between' }}>
            <strong>{proto === 'awg' ? 'AmneziaWG' : 'WireGuard'}</strong>
            <button type="button" class="btn btn-sm" disabled={busyKeygen} onClick={() => void handleKeygen('wg')}>
              {tr('Сгенерировать ключи', 'Generate keys')}
            </button>
          </div>
          {sTxt('awg_local_address', tr('Подсеть сервера', 'Server subnet'), { def: '10.8.0.1/24' })}
          {sTxt('awg_client_address', tr('Адрес клиента', 'Default client address'), { def: '10.8.0.2/32', attr: 'data-server-awg-client-addr' })}
          {sTxt('awg_dns', 'DNS', { def: '1.1.1.1' })}
          {sNum('awg_mtu', 'MTU', { def: 1280 })}
          {sNum('awg_keepalive', tr('Интервал Keepalive (сек)', 'Keepalive (s)'), { def: 25 })}
          {proto === 'awg' && (
            <>
              <FormRow label={tr('Версия AWG', 'AWG version')}>
                <Select value={asString(draft.awg_version, '2.0')} options={[{ value: '2.0', label: '2.0' }, { value: '3.0', label: '3.0' }, { value: '3.1', label: '3.1' }]} onChange={(next) => patch({ awg_version: next })} />
              </FormRow>
              {sSw('awg_random_trailers', tr('Случайные трейлеры', 'Random trailers'))}
              {sSw('awg_disable_cookies', tr('Отключить cookies', 'Disable cookies'))}
            </>
          )}
          <FormRow label={tr('Приватный ключ сервера', 'Server private key')}>{renderSecretInput('awg_private_key')}</FormRow>
          {sTxt('awg_server_public_key', tr('Публичный ключ сервера', 'Server public key'))}
          <FormRow label={tr('Приватный ключ клиента (legacy)', 'Client private key (legacy)')}>{renderSecretInput('awg_client_private_key')}</FormRow>
          {sTxt('awg_peer_public_key', tr('Публичный ключ пира (legacy)', 'Peer public key (legacy)'))}
          <FormRow label={tr('Общий ключ (PSK)', 'Preshared Key')}>{renderSecretInput('awg_preshared_key')}</FormRow>
          {proto === 'awg' && (
            <>
              {(['awg_jc', 'awg_jmin', 'awg_jmax', 'awg_s1', 'awg_s2', 'awg_s3', 'awg_s4'] as const).map((k) => sNum(k, `AWG ${k.slice(4).toUpperCase()}`))}
              {(['awg_h1', 'awg_h2', 'awg_h3', 'awg_h4'] as const).map((k) => sTxt(k, `AWG ${k.slice(4).toUpperCase()}`))}
              {(['awg_i1', 'awg_i2', 'awg_i3', 'awg_i4', 'awg_i5'] as const).map((k) => sTxt(k, `AWG ${k.slice(4).toUpperCase()}`, { ph: k === 'awg_i1' ? '<r 32><t>' : '' }))}
            </>
          )}
        </div>
      )}

      {proto === 'mtproto' && (
        <div class="ty-device-card" data-server-mtproto-block="true">
          {sKeygenRow('mtproto_secret', tr('Секретный ключ MTProto', 'MTProto Secret'), 'mtproto', true)}
          {sTxt('mtproto_faketls', tr('Домен маскировки FakeTLS', 'FakeTLS domain'))}
          {sTxt('mtproto_adtag', 'AdTag')}
          {sNum('mtproto_concurrency', tr('Параллельные соединения', 'Concurrency'))}
          <FormRow label={tr('Предпочитаемый стек IP', 'Prefer IP')} desc={getFieldDesc('mtproto_prefer_ip')}>
            <Select value={asString(draft.mtproto_prefer_ip, '')} options={[{ value: '', label: tr('Авто', 'Auto') }, ...mapPairs('prefer-ipv4:Prefer IPv4;prefer-ipv6:Prefer IPv6;only-ipv4:Only IPv4;only-ipv6:Only IPv6')]} onChange={(next) => patch({ mtproto_prefer_ip: next })} />
          </FormRow>
          {sTxt('mtproto_domain_fronting_ip', 'Domain fronting IP')}
          {sNum('mtproto_domain_fronting_port', tr('Порт DF', 'DF Port'), { max: 65535 })}
          {sTxt('mtproto_idle_timeout', tr('Таймаут простоя', 'Idle timeout'), { ph: '30s' })}
          {sTxt('mtproto_handshake_timeout', tr('Таймаут рукопожатия', 'Handshake timeout'), { ph: '15s' })}
          {sSw('mtproto_telegram_ws', 'Telegram WS')}
          {sSw('mtproto_padding', tr('Заполнение (Padding)', 'Padding'))}
          {sSw('mtproto_domain_fronting_proxy_protocol', 'DF Proxy Protocol')}
          {sSw('mtproto_auto_update', tr('Автообновление', 'Auto Update'))}
          {sSw('mtproto_allow_fallback_on_unknown_dc', tr('Резерв DC', 'Unknown DC Fallback'))}
          {sSw('mtproto_tolerate_time_skewness', tr('Допуск сдвига времени', 'Tolerate Time Skew'))}
        </div>
      )}

      {proto === 'tailscale' && (
        <div class="ty-device-card" data-server-tailscale-block="true">
          {sTxt('tailscale_hostname', tr('Имя узла', 'Hostname'))}
          {sTxt('tailscale_control_url', tr('URL управления', 'Control URL'), { ph: 'https://controlplane.tailscale.com', attr: 'data-server-ts-control-url' })}
          <FormRow label={tr('Ключ авторизации', 'Auth key')}>{renderSecretInput('tailscale_auth_key')}</FormRow>
          {sLst('tailscale_advertise_routes', tr('Анонсируемые маршруты', 'Advertise routes'), '192.168.1.0/24')}
          <FormRow label={tr('Выходной узел', 'Exit node')}>
            <input
              type="text"
              class="ty-input mono"
              value={asString(draft.tailscale_use_exit_node || draft.tailscale_exit_node)}
              onInput={(ev) => patch({ tailscale_use_exit_node: (ev.currentTarget as HTMLInputElement).value })}
            />
          </FormRow>
          {sTxt('tailscale_relay_server_port', tr('Порт ретранслятора', 'Relay server port'))}
          {sLst('tailscale_relay_server_static_endpoints', tr('Статические адреса ретранслятора', 'Relay static endpoints'), '203.0.113.10:40000')}
          {sSw('tailscale_advertise_exit_node', tr('Быть выходным узлом', 'Advertise Exit Node'))}
          {sSw('tailscale_accept_routes', tr('Принимать маршруты', 'Accept routes'))}
          {sSw('tailscale_ephemeral', tr('Эфемерный узел', 'Ephemeral node'))}
          {sSw('tailscale_accept_dns', tr('Принимать DNS', 'Accept DNS'), true)}
          {sSw('tailscale_accept_default_resolvers', tr('Системные резолверы', 'Default Resolvers'), true)}
          {sSw('tailscale_exit_node_allow_lan_access', tr('Доступ к LAN с выходным узлом', 'Exit Node LAN Access'))}
          {sSw('tailscale_auto_firewall', tr('Автоправила Firewall', 'Auto Firewall'))}
        </div>
      )}

      {proto === 'json_inbound' && (
        <FormRow label={tr('JSON входящего сервера', 'Inbound JSON')}>
          <textarea
            class="ty-textarea mono"
            rows={8}
            value={asString(draft.inbound_json)}
            onInput={(ev) => patch({ inbound_json: (ev.currentTarget as HTMLTextAreaElement).value })}
          />
        </FormRow>
      )}

      <ModalActions>
        <button type="button" class="btn" onClick={onClose}>{tr('Отмена', 'Cancel')}</button>
        <button type="button" class="btn btn-primary" disabled={saving} onClick={() => void handleSave()}>
          {tr('Сохранить', 'Save')}
        </button>
      </ModalActions>
    </div>
  );
}
