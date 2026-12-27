import { useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
import type { JsonRecord } from '../../api/types';
import { DynamicList } from '../../components/DynamicList';
import { IconSparkles } from '../../components/Icons';
import { ModalActions } from '../../components/Modal';
import { Select } from '../../components/Select';
import { Switch } from '../../components/Switch';
import { tr } from '../../i18n';
import { showToast } from '../../store/toastStore';
import { asBool, asNumber, asString } from '../dashboard/helpers';
import { AmneziaPremiumPanel } from './AmneziaPremiumPanel';
import {
  entityId,
  getDesyncFoolingOptions,
  getDesyncModes,
  getDesyncPresets,
  getSourceTypeChoices,
  makeId,
  normalizeSourceType,
  parseLineList,
  parseStringList,
} from './types';

export interface OutboundModalProps {
  initial?: JsonRecord | null;
  onClose: () => void;
  onSaved: () => void;
}

const DIRECT_PROTOCOLS = new Set([
  'vless',
  'trojan',
  'vmess',
  'shadowsocks',
  'hysteria2',
  'tuic',
  'anytls',
  'naive',
  'mieru',
  'snell',
  'shadowtls',
  'trusttunnel',
  'tewfai',
]);

export function OutboundModal({ initial, onClose, onSaved }: OutboundModalProps) {
  const isNew = !initial || !entityId(initial);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState('');
  const [warpBusy, setWarpBusy] = useState(false);
  const [fptnBusy, setFptnBusy] = useState(false);
  const [fptnServers, setFptnServers] = useState<Array<{ name: string; host: string; port: number }>>([]);

  const [draft, setDraft] = useState<JsonRecord>(() => {
    const base: JsonRecord = initial ? { ...initial } : {};
    const st = normalizeSourceType(base.source_type);
    return {
      ...base,
      id: entityId(base) || makeId('src'),
      enabled: base.enabled === undefined ? true : asBool(base.enabled, true),
      name: asString(base.name, ''),
      source_type: st,
      subscription_urls: parseStringList(base.subscription_urls),
      subscription_update_interval: asString(base.subscription_update_interval, '24h'),
      subscription_insecure: asBool(base.subscription_insecure, false),
      auto_user_agent:
        base.auto_user_agent === undefined ? true : asBool(base.auto_user_agent, true),
      user_agent: asString(base.user_agent, ''),
      auto_hwid: base.auto_hwid === undefined ? true : asBool(base.auto_hwid, true),
      hwid: asString(base.hwid, ''),
      prefix_nodes: asBool(base.prefix_nodes, false),
      node_prefix: asString(base.node_prefix, ''),
      proxy_links: parseStringList(base.proxy_links),
      amnezia_conf_text: asString(base.amnezia_conf_text, ''),
      amnezia_configs: Array.isArray(base.amnezia_configs)
        ? base.amnezia_configs.map((v) => String(v ?? '').trim()).filter(Boolean)
        : parseLineList(asString(base.amnezia_configs, '')),
      amnezia_premium_key: asString(base.amnezia_premium_key, ''),
      amnezia_premium_endpoint: asString(base.amnezia_premium_endpoint, ''),
      amnezia_premium_public_key: asString(base.amnezia_premium_public_key, ''),
      amnezia_premium_protocol: asString(base.amnezia_premium_protocol, 'auto'),
      amnezia_premium_countries: parseStringList(base.amnezia_premium_countries).slice(0, 3),
      amnezia_premium_meta: base.amnezia_premium_meta ?? null,
      wg_endpoint: asString(base.wg_endpoint, ''),
      wg_private_key: asString(base.wg_private_key, ''),
      wg_peer_public_key: asString(base.wg_peer_public_key, ''),
      wg_preshared_key: asString(base.wg_preshared_key, ''),
      wg_local_address: asString(base.wg_local_address, ''),
      wg_mtu: asNumber(base.wg_mtu, 0),
      awg_jc: asNumber(base.awg_jc, 0),
      awg_jmin: asNumber(base.awg_jmin, 0),
      awg_jmax: asNumber(base.awg_jmax, 0),
      awg_s1: asNumber(base.awg_s1, 0),
      awg_s2: asNumber(base.awg_s2, 0),
      awg_h1: asString(base.awg_h1, ''),
      awg_h2: asString(base.awg_h2, ''),
      awg_h3: asString(base.awg_h3, ''),
      awg_h4: asString(base.awg_h4, ''),
      warp_device_id: asString(base.warp_device_id, ''),
      warp_private_key: asString(base.warp_private_key, ''),
      warp_peer_public_key: asString(base.warp_peer_public_key, ''),
      warp_server: asString(base.warp_server, ''),
      warp_server_port: asNumber(base.warp_server_port, 0),
      warp_local_address: asString(base.warp_local_address, ''),
      /* @tachyon-full-only:start */
      warp_auto_protocol: asString(base.warp_auto_protocol, 'auto'),
      warp_auto_count: asNumber(base.warp_auto_count, 3),
      warp_auto_interval_mins: asNumber(base.warp_auto_interval_mins, 60),
      warp_auto_services: parseStringList(base.warp_auto_services),
      warp_auto_match_mode:
        asString(base.warp_auto_match_mode, 'and').toLowerCase() === 'any' ? 'any' : 'and',
      warp_auto_check_youtube: asBool(base.warp_auto_check_youtube, false),
      warp_auto_check_discord: asBool(base.warp_auto_check_discord, false),
      warp_auto_check_telegram: asBool(base.warp_auto_check_telegram, false),
      warp_auto_replace_degraded: asBool(base.warp_auto_replace_degraded, false),
      warp_auto_check_custom_url: asString(base.warp_auto_check_custom_url, ''),
      /* @tachyon-full-only:end */
      fptn_access_token: asString(base.fptn_access_token, ''),
      fptn_sni: asString(base.fptn_sni, ''),
      fptn_preferred_server: asString(base.fptn_preferred_server, ''),
      server: asString(base.server, ''),
      server_port: asNumber(base.server_port, 443),
      username: asString(base.username, ''),
      password: asString(base.password, ''),
      uuid: asString(base.uuid, ''),
      method: asString(base.method, ''),
      flow: asString(base.flow, ''),
      transport: asString(base.transport, 'tcp'),
      transport_path: asString(base.transport_path, ''),
      transport_host: asString(base.transport_host, ''),
      sni: asString(base.sni, ''),
      reality_public_key: asString(base.reality_public_key, ''),
      reality_short_id: asString(base.reality_short_id, ''),
      insecure: asBool(base.insecure, false),
      openvpn_config: asString(base.openvpn_config, ''),
      openconnect_protocol: asString(base.openconnect_protocol, 'anyconnect'),
      openconnect_authgroup: asString(base.openconnect_authgroup, ''),
      openconnect_servercert: asString(base.openconnect_servercert, ''),
      openconnect_no_dtls: asBool(base.openconnect_no_dtls, false),
      openconnect_hip_report: asBool(base.openconnect_hip_report, false),
      masque_uri: asString(base.masque_uri, ''),
      masque_sni: asString(base.masque_sni, ''),
      masque_mtu: asNumber(base.masque_mtu, 0),
      masque_configs: Array.isArray(base.masque_configs)
        ? base.masque_configs.map((v) => String(v ?? '').trim()).filter(Boolean)
        : parseLineList(asString(base.masque_configs, '')),
      csqtt_server: asString(base.csqtt_server, ''),
      csqtt_server_port: asNumber(base.csqtt_server_port, 0),
      csqtt_password: asString(base.csqtt_password, ''),
      csqtt_mode: asString(base.csqtt_mode, ''),
      csqtt_obfs: asString(base.csqtt_obfs, ''),
      csqtt_workers: asNumber(base.csqtt_workers, 0),
      csqtt_mtu: asNumber(base.csqtt_mtu, 0),
      csqtt_uri: asString(base.csqtt_uri, ''),
      tailscale_auth_key: asString(base.tailscale_auth_key, ''),
      tailscale_control_url: asString(base.tailscale_control_url, ''),
      tailscale_hostname: asString(base.tailscale_hostname, ''),
      tailscale_use_exit_node: asString(base.tailscale_use_exit_node, ''),
      tor_socks_port: asNumber(base.tor_socks_port, 9050),
      tor_bridges: parseStringList(base.tor_bridges),
      mtproto_telegram_ws: asBool(base.mtproto_telegram_ws, false),
      mtproto_ws_path: asString(base.mtproto_ws_path, ''),
      mtproto_ws_fallback: asString(base.mtproto_ws_fallback, ''),
      mtproto_ws_dc_ips: asString(base.mtproto_ws_dc_ips, ''),
      mtproto_transport: asString(base.mtproto_transport, ''),
      desync_preset: asString(base.desync_preset, 'auto'),
      desync_mode: asString(base.desync_mode, 'fake_split'),
      desync_fooling: asString(base.desync_fooling, ''),
      desync_auto_tune:
        base.desync_auto_tune === undefined ? false : asBool(base.desync_auto_tune, false),
      desync_ttl: asNumber(base.desync_ttl, 0),
      desync_split_pos: asString(base.desync_split_pos, 'midsld'),
      desync_fake_sni: asString(base.desync_fake_sni, ''),
      interface_name: asString(base.interface_name, ''),
      custom_json: asString(base.custom_json, ''),
    };
  });

  const patch = (partial: JsonRecord) => setDraft((prev) => ({ ...prev, ...partial }));
  const sourceType = normalizeSourceType(draft.source_type);

  const handleWarpRegister = async () => {
    setWarpBusy(true);
    setError('');
    try {
      const resp = await endpoints.sources.warpRegister();
      if (resp.ok === false) {
        setError(asString(resp.error, tr('Ошибка регистрации WARP', 'WARP registration failed')));
        return;
      }
      patch({
        warp_device_id: asString(resp.device_id || resp.warp_device_id || draft.warp_device_id),
        warp_private_key: asString(resp.private_key || resp.warp_private_key || draft.warp_private_key),
        warp_peer_public_key: asString(
          resp.peer_public_key || resp.warp_peer_public_key || draft.warp_peer_public_key,
        ),
        warp_local_address: asString(
          resp.local_address || resp.warp_local_address || draft.warp_local_address,
        ),
        warp_server: asString(resp.server || resp.warp_server || draft.warp_server),
        warp_server_port: asNumber(resp.server_port || resp.warp_server_port, 2408),
      });
      showToast(tr('Аккаунт WARP зарегистрирован', 'WARP account registered'), 'success');
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setWarpBusy(false);
    }
  };

  const handleDecodeFptn = async () => {
    const token = asString(draft.fptn_access_token).trim();
    if (!token) {
      setError(tr('Введите токен fptn://', 'Enter an fptn:// token'));
      return;
    }
    setFptnBusy(true);
    setError('');
    try {
      const resp = await endpoints.sources.fptnDecode(token);
      if (resp.ok === false) {
        setError(asString(resp.error, tr('Не удалось декодировать токен FPTN', 'Failed to decode FPTN token')));
        return;
      }
      const rawServers = Array.isArray(resp.servers) ? resp.servers : [];
      const parsed = rawServers
        .filter((item): item is JsonRecord => Boolean(item) && typeof item === 'object')
        .map((item, idx) => ({
          name: asString(item.name || item.host, `FPTN #${idx + 1}`),
          host: asString(item.host),
          port: asNumber(item.port, 443),
        }));
      setFptnServers(parsed);
      showToast(
        tr(`Найдено серверов FPTN: ${parsed.length}`, `Decoded FPTN servers: ${parsed.length}`),
        'success',
      );
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setFptnBusy(false);
    }
  };

  const handleSave = async () => {
    const name = asString(draft.name).trim();
    if (!name) {
      setError(tr('Укажите название источника.', 'Source name is required.'));
      return;
    }
    setSaving(true);
    setError('');
    try {
      const payload: JsonRecord = {
        ...draft,
        name,
        source_type: sourceType,
        server_port: Number(draft.server_port) || 0,
        wg_mtu: Number(draft.wg_mtu) || 0,
        warp_server_port: Number(draft.warp_server_port) || 0,
        tor_socks_port: Number(draft.tor_socks_port) || 0,
        masque_mtu: Number(draft.masque_mtu) || 0,
        csqtt_server_port: Number(draft.csqtt_server_port) || 0,
        csqtt_workers: Number(draft.csqtt_workers) || 0,
        csqtt_mtu: Number(draft.csqtt_mtu) || 0,
        desync_ttl: Number(draft.desync_ttl) || 0,
        amnezia_premium_countries: parseStringList(draft.amnezia_premium_countries).slice(0, 3),
      };
      if (payload.amnezia_premium_meta === null) {
        delete payload.amnezia_premium_meta;
      }
      const resp = await endpoints.sources.save(payload);
      if (resp.ok === false) {
        setError(asString(resp.error, tr('Не удалось сохранить источник', 'Failed to save source')));
        return;
      }
      showToast(
        isNew ? tr('Источник создан', 'Source created') : tr('Источник сохранён', 'Source saved'),
        'success',
      );
      onSaved();
      onClose();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setSaving(false);
    }
  };

  return (
    <div class="ty-stack">
      {error && (
        <div
          role="alert"
          style={{
            padding: '8px 10px',
            borderRadius: 'var(--r-btn)',
            background: 'var(--danger-soft)',
            border: '1px solid var(--danger-border)',
            color: 'var(--danger)',
            fontSize: '12px',
          }}
        >
          {error}
        </div>
      )}

      <div style={{ display: 'flex', gap: '16px', flexWrap: 'wrap' }}>
        <Switch
          checked={asBool(draft.enabled, true)}
          label={tr('Включён', 'Enabled')}
          onChange={(next) => patch({ enabled: next })}
        />
        <Switch
          checked={asBool(draft.prefix_nodes, false)}
          label={tr('Добавлять префикс к узлам', 'Prefix node names')}
          onChange={(next) => patch({ prefix_nodes: next })}
        />
      </div>

      <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(220px, 1fr))', gap: '10px' }}>
        <label class="ty-stack" style={{ gap: '4px' }}>
          <span style={{ fontSize: '12px', fontWeight: 500 }}>{tr('Название источника', 'Source name')}</span>
          <input
            type="text"
            class="ty-input"
            data-field="name"
            value={asString(draft.name)}
            placeholder={tr('Например: Основная подписка', 'e.g. Primary subscription')}
            onInput={(e) => patch({ name: (e.currentTarget as HTMLInputElement).value })}
          />
        </label>

        <label class="ty-stack" style={{ gap: '4px' }}>
          <span style={{ fontSize: '12px', fontWeight: 500 }}>{tr('Тип источника', 'Source type')}</span>
          <select
            class="ty-select"
            data-field="source_type"
            value={sourceType}
            onChange={(e) =>
              patch({ source_type: (e.currentTarget as HTMLSelectElement).value })
            }
          >
            {getSourceTypeChoices().map((choice) => (
              <option key={choice.value} value={choice.value}>
                {choice.label}
              </option>
            ))}
          </select>
        </label>

        {asBool(draft.prefix_nodes, false) && (
          <label class="ty-stack" style={{ gap: '4px' }}>
            <span style={{ fontSize: '12px', fontWeight: 500 }}>{tr('Префикс', 'Prefix')}</span>
            <input
              type="text"
              class="ty-input"
              value={asString(draft.node_prefix)}
              placeholder="[EU]"
              onInput={(e) => patch({ node_prefix: (e.currentTarget as HTMLInputElement).value })}
            />
          </label>
        )}
      </div>

      {sourceType === 'subscription' && (
        <div class="ty-stack">
          <div class="ty-stack" style={{ gap: '4px' }}>
            <span style={{ fontSize: '12px', fontWeight: 500 }}>{tr('Ссылки подписок', 'Subscription URLs')}</span>
            <DynamicList
              values={parseStringList(draft.subscription_urls)}
              placeholder="https://example.com/sub"
              onChange={(next) => patch({ subscription_urls: next })}
            />
          </div>
          <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(180px, 1fr))', gap: '10px' }}>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>{tr('Интервал обновления', 'Update interval')}</span>
              <input
                type="text"
                class="ty-input"
                value={asString(draft.subscription_update_interval, '24h')}
                onInput={(e) => patch({ subscription_update_interval: (e.currentTarget as HTMLInputElement).value })}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>User-Agent</span>
              <input
                type="text"
                class="ty-input"
                value={asString(draft.user_agent)}
                placeholder={tr('Авто', 'Auto')}
                onInput={(e) => patch({ user_agent: (e.currentTarget as HTMLInputElement).value })}
              />
            </label>
          </div>
          <div style={{ display: 'flex', gap: '14px', flexWrap: 'wrap' }}>
            <Switch
              checked={asBool(draft.subscription_insecure, false)}
              label={tr('Пропускать проверку TLS', 'Allow insecure TLS')}
              onChange={(next) => patch({ subscription_insecure: next })}
            />
            <Switch
              checked={asBool(draft.auto_hwid, true)}
              label={tr('Авто HWID', 'Auto HWID')}
              onChange={(next) => patch({ auto_hwid: next })}
            />
          </div>
        </div>
      )}

      {sourceType === 'proxy_links' && (
        <label class="ty-stack" style={{ gap: '4px' }}>
          <span style={{ fontSize: '12px', fontWeight: 500 }}>
            {tr('Ссылки прокси (по одной на строку)', 'Proxy links (one per line)')}
          </span>
          <textarea
            class="ty-input"
            rows={5}
            style={{ fontFamily: 'var(--mono)' }}
            value={parseStringList(draft.proxy_links).join('\n')}
            placeholder="vless://...&#10;hysteria2://..."
            onInput={(e) => patch({ proxy_links: parseLineList((e.currentTarget as HTMLTextAreaElement).value) })}
          />
        </label>
      )}

      {sourceType === 'amnezia_premium' && (
        <AmneziaPremiumPanel
          sourceId={entityId(draft)}
          isExisting={!isNew}
          apiKey={asString(draft.amnezia_premium_key)}
          endpoint={asString(draft.amnezia_premium_endpoint)}
          publicKey={asString(draft.amnezia_premium_public_key)}
          protocol={asString(draft.amnezia_premium_protocol, 'auto')}
          countries={parseStringList(draft.amnezia_premium_countries)}
          metaRaw={draft.amnezia_premium_meta}
          onApiKeyChange={(val) => patch({ amnezia_premium_key: val })}
          onEndpointChange={(val) => patch({ amnezia_premium_endpoint: val })}
          onPublicKeyChange={(val) => patch({ amnezia_premium_public_key: val })}
          onProtocolChange={(val) => patch({ amnezia_premium_protocol: val })}
          onCountriesChange={(next) => patch({ amnezia_premium_countries: next.slice(0, 3) })}
          onMetaUpdate={(meta) => patch({ amnezia_premium_meta: meta })}
          onSynced={onSaved}
        />
      )}

      {sourceType === 'amnezia_config' && (
        <div class="ty-stack">
          <label class="ty-stack" style={{ gap: '4px' }}>
            <span style={{ fontSize: '12px', fontWeight: 500 }}>
              {tr('Конфигурация AmneziaWG / WireGuard (.conf или vpn://)', 'AmneziaWG / WireGuard config (.conf or vpn://)')}
            </span>
            <textarea
              class="ty-input"
              rows={6}
              style={{ fontFamily: 'var(--mono)' }}
              value={asString(draft.amnezia_conf_text)}
              onInput={(e) => patch({ amnezia_conf_text: (e.currentTarget as HTMLTextAreaElement).value })}
            />
          </label>
          <div class="ty-stack" style={{ gap: '4px' }}>
            <span style={{ fontSize: '12px', fontWeight: 500 }}>
              {tr('Дополнительные конфиги (amnezia_configs)', 'Additional configs (amnezia_configs)')}
            </span>
            <DynamicList
              values={Array.isArray(draft.amnezia_configs) ? (draft.amnezia_configs as string[]) : []}
              placeholder="vpn://... или текст .conf"
              onChange={(items) => patch({ amnezia_configs: items })}
            />
          </div>
        </div>
      )}

      {(sourceType === 'awg' || sourceType === 'wireguard') && (
        <div class="ty-stack">
          <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(200px, 1fr))', gap: '8px' }}>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>Endpoint</span>
              <input
                type="text"
                class="ty-input"
                value={asString(draft.wg_endpoint)}
                placeholder="host:51820"
                onInput={(e) => patch({ wg_endpoint: (e.currentTarget as HTMLInputElement).value })}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>Local Address</span>
              <input
                type="text"
                class="ty-input"
                value={asString(draft.wg_local_address)}
                placeholder="10.0.0.2/32"
                onInput={(e) => patch({ wg_local_address: (e.currentTarget as HTMLInputElement).value })}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>Private Key</span>
              <input
                type="text"
                class="ty-input"
                value={asString(draft.wg_private_key)}
                onInput={(e) => patch({ wg_private_key: (e.currentTarget as HTMLInputElement).value })}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>Peer Public Key</span>
              <input
                type="text"
                class="ty-input"
                value={asString(draft.wg_peer_public_key)}
                onInput={(e) => patch({ wg_peer_public_key: (e.currentTarget as HTMLInputElement).value })}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>MTU</span>
              <input
                type="number"
                class="ty-input"
                value={asNumber(draft.wg_mtu, 0) || ''}
                onInput={(e) => patch({ wg_mtu: Number((e.currentTarget as HTMLInputElement).value) || 0 })}
              />
            </label>
          </div>
          {sourceType === 'awg' && (
            <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(110px, 1fr))', gap: '8px' }}>
              {(['awg_jc', 'awg_jmin', 'awg_jmax', 'awg_s1', 'awg_s2'] as const).map((field) => (
                <label key={field} class="ty-stack" style={{ gap: '4px' }}>
                  <span style={{ fontSize: '11.5px' }}>{field.replace('awg_', '').toUpperCase()}</span>
                  <input
                    type="number"
                    class="ty-input"
                    value={asNumber(draft[field], 0) || ''}
                    onInput={(e) =>
                      patch({ [field]: Number((e.currentTarget as HTMLInputElement).value) || 0 })
                    }
                  />
                </label>
              ))}
              {(['awg_h1', 'awg_h2', 'awg_h3', 'awg_h4'] as const).map((field) => (
                <label key={field} class="ty-stack" style={{ gap: '4px' }}>
                  <span style={{ fontSize: '11.5px' }}>{field.replace('awg_', '').toUpperCase()}</span>
                  <input
                    type="text"
                    class="ty-input"
                    value={asString(draft[field])}
                    onInput={(e) => patch({ [field]: (e.currentTarget as HTMLInputElement).value })}
                  />
                </label>
              ))}
            </div>
          )}
        </div>
      )}

      {sourceType === 'warp' && (
        <div class="ty-stack">
          <div>
            <button
              type="button"
              class="btn btn-primary btn-sm"
              disabled={warpBusy}
              onClick={() => void handleWarpRegister()}
            >
              <IconSparkles size={13} />
              <span>
                {warpBusy
                  ? tr('Регистрация…', 'Registering…')
                  : tr('Зарегистрировать WARP в 1 клик', '1-click WARP registration')}
              </span>
            </button>
          </div>
          <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(200px, 1fr))', gap: '8px' }}>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>Device ID</span>
              <input
                type="text"
                class="ty-input"
                value={asString(draft.warp_device_id)}
                onInput={(e) => patch({ warp_device_id: (e.currentTarget as HTMLInputElement).value })}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>Server</span>
              <input
                type="text"
                class="ty-input"
                value={asString(draft.warp_server)}
                placeholder="engage.cloudflareclient.com"
                onInput={(e) => patch({ warp_server: (e.currentTarget as HTMLInputElement).value })}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>Port</span>
              <input
                type="number"
                class="ty-input"
                value={asNumber(draft.warp_server_port, 0) || ''}
                placeholder="2408"
                onInput={(e) => patch({ warp_server_port: Number((e.currentTarget as HTMLInputElement).value) || 0 })}
              />
            </label>
          </div>
        </div>
      )}

      {/* @tachyon-full-only:start */}
      {sourceType === 'warp_auto' && (
        <div class="ty-stack">
          <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(min(100%, 160px), 1fr))', gap: '8px' }}>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>{tr('Протокол WARP Auto', 'WARP Auto protocol')}</span>
              <Select
                value={asString(draft.warp_auto_protocol, 'auto')}
                onChange={(val) => patch({ warp_auto_protocol: val })}
                options={[
                  { value: 'auto', label: 'Auto' },
                  { value: 'awg', label: 'AmneziaWG' },
                  { value: 'masque', label: 'MASQUE' },
                ]}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>{tr('Количество слотов', 'Slot count')}</span>
              <input
                type="number"
                min={1}
                max={10}
                class="ty-input"
                value={asNumber(draft.warp_auto_count, 3)}
                onInput={(e) => patch({ warp_auto_count: Number((e.currentTarget as HTMLInputElement).value) || 1 })}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>{tr('Интервал (мин)', 'Interval (min)')}</span>
              <input
                type="number"
                min={0}
                max={10080}
                class="ty-input"
                value={asNumber(draft.warp_auto_interval_mins, 60)}
                onInput={(e) => {
                  const raw = (e.currentTarget as HTMLInputElement).value.trim();
                  if (raw === '') {
                    patch({ warp_auto_interval_mins: 0 });
                    return;
                  }
                  const n = Math.trunc(Number(raw));
                  if (Number.isFinite(n)) {
                    patch({ warp_auto_interval_mins: Math.max(0, Math.min(10080, n)) });
                  }
                }}
              />
              <span class="ty-muted" style={{ fontSize: '11px' }}>
                {tr('0 — вручную, либо 15–10080 мин', '0 = manual, or 15–10080 min')}
              </span>
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>{tr('Режим совпадения', 'Match mode')}</span>
              <Select
                value={asString(draft.warp_auto_match_mode, 'and').toLowerCase() === 'any' ? 'any' : 'and'}
                onChange={(val) => patch({ warp_auto_match_mode: val })}
                options={[
                  { value: 'and', label: tr('Все сервисы', 'All services') },
                  { value: 'any', label: tr('Любой сервис', 'Any service') },
                ]}
              />
            </label>
          </div>
          <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(min(100%, 200px), 1fr))', gap: '8px' }}>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>{tr('Сервисы (через запятую)', 'Services (comma-separated)')}</span>
              <input
                type="text"
                class="ty-input"
                placeholder="youtube, discord, telegram"
                value={Array.isArray(draft.warp_auto_services) ? (draft.warp_auto_services as string[]).join(', ') : ''}
                onInput={(e) =>
                  patch({ warp_auto_services: parseStringList((e.currentTarget as HTMLInputElement).value) })
                }
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>{tr('URL проверки', 'Custom probe URL')}</span>
              <input
                type="text"
                class="ty-input"
                value={asString(draft.warp_auto_check_custom_url)}
                placeholder="https://www.gstatic.com/generate_204"
                onInput={(e) => patch({ warp_auto_check_custom_url: (e.currentTarget as HTMLInputElement).value })}
              />
            </label>
          </div>
          <div class="ty-row" style={{ flexWrap: 'wrap', gap: '12px' }}>
            <Switch
              checked={asBool(draft.warp_auto_check_youtube, false)}
              label="YouTube"
              onChange={(next) => patch({ warp_auto_check_youtube: next })}
            />
            <Switch
              checked={asBool(draft.warp_auto_check_discord, false)}
              label="Discord"
              onChange={(next) => patch({ warp_auto_check_discord: next })}
            />
            <Switch
              checked={asBool(draft.warp_auto_check_telegram, false)}
              label="Telegram"
              onChange={(next) => patch({ warp_auto_check_telegram: next })}
            />
            <Switch
              checked={asBool(draft.warp_auto_replace_degraded, false)}
              label={tr('Заменять деградировавшие слоты', 'Replace degraded slots')}
              onChange={(next) => patch({ warp_auto_replace_degraded: next })}
            />
          </div>
        </div>
      )}
      {/* @tachyon-full-only:end */}

      {sourceType === 'fptn' && (
        <div class="ty-stack">
          <label class="ty-stack" style={{ gap: '4px' }}>
            <span style={{ fontSize: '12px', fontWeight: 500 }}>
              {tr('Токен доступа FPTN (fptn://)', 'FPTN access token (fptn://)')}
            </span>
            <textarea
              class="ty-input"
              data-field="fptn_access_token"
              rows={3}
              style={{ fontFamily: 'var(--mono)' }}
              value={asString(draft.fptn_access_token)}
              placeholder="fptn://..."
              onInput={(e) => patch({ fptn_access_token: (e.currentTarget as HTMLTextAreaElement).value })}
            />
          </label>
          <div style={{ display: 'flex', alignItems: 'center', gap: '8px', flexWrap: 'wrap' }}>
            <button
              type="button"
              class="btn btn-sm"
              disabled={fptnBusy}
              onClick={() => void handleDecodeFptn()}
            >
              {fptnBusy ? tr('Декодирование…', 'Decoding…') : tr('Декодировать токен', 'Decode token')}
            </button>
            <input
              type="text"
              class="ty-input"
              style={{ flex: '1 1 180px' }}
              placeholder={tr('SNI (необязательно)', 'SNI (optional)')}
              value={asString(draft.fptn_sni)}
              onInput={(e) => patch({ fptn_sni: (e.currentTarget as HTMLInputElement).value })}
            />
          </div>
          {fptnServers.length > 0 && (
            <div class="ty-stack" style={{ gap: '4px', padding: '8px 10px', borderRadius: 'var(--r-btn)', border: '1px solid var(--border)', background: 'var(--bg)' }}>
              <strong style={{ fontSize: '12px' }}>
                {tr(`Серверы из токена (${fptnServers.length})`, `Decoded servers (${fptnServers.length})`)}
              </strong>
              {fptnServers.map((srv, idx) => (
                <div key={`${srv.name}-${idx}`} style={{ fontSize: '12px', fontFamily: 'var(--mono)' }}>
                  {srv.name} — {srv.host}:{srv.port}
                </div>
              ))}
            </div>
          )}
        </div>
      )}

      {DIRECT_PROTOCOLS.has(sourceType) && (
        <div class="ty-stack">
          <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(190px, 1fr))', gap: '8px' }}>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>{tr('Сервер', 'Server')}</span>
              <input
                type="text"
                class="ty-input"
                data-field="server"
                value={asString(draft.server)}
                placeholder="example.com"
                onInput={(e) => patch({ server: (e.currentTarget as HTMLInputElement).value })}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>{tr('Порт', 'Port')}</span>
              <input
                type="number"
                class="ty-input"
                data-field="server_port"
                value={asNumber(draft.server_port, 443)}
                onInput={(e) => patch({ server_port: Number((e.currentTarget as HTMLInputElement).value) || 0 })}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>UUID / Password</span>
              <input
                type="text"
                class="ty-input"
                value={asString(draft.uuid || draft.password)}
                onInput={(e) =>
                  patch(
                    sourceType === 'vless' || sourceType === 'vmess' || sourceType === 'tuic'
                      ? { uuid: (e.currentTarget as HTMLInputElement).value }
                      : { password: (e.currentTarget as HTMLInputElement).value },
                  )
                }
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>{tr('Логин (username)', 'Username')}</span>
              <input
                type="text"
                class="ty-input"
                data-field="username"
                value={asString(draft.username)}
                onInput={(e) => patch({ username: (e.currentTarget as HTMLInputElement).value })}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>{tr('Метод / шифр (method)', 'Method / Cipher')}</span>
              <input
                type="text"
                class="ty-input"
                data-field="method"
                value={asString(draft.method)}
                placeholder="2022-blake3-aes-128-gcm"
                onInput={(e) => patch({ method: (e.currentTarget as HTMLInputElement).value })}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>Flow</span>
              <input
                type="text"
                class="ty-input"
                data-field="flow"
                value={asString(draft.flow)}
                placeholder="xtls-rprx-vision"
                onInput={(e) => patch({ flow: (e.currentTarget as HTMLInputElement).value })}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>SNI</span>
              <input
                type="text"
                class="ty-input"
                data-field="sni"
                value={asString(draft.sni)}
                onInput={(e) => patch({ sni: (e.currentTarget as HTMLInputElement).value })}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>{tr('Транспорт', 'Transport')}</span>
              <Select
                value={asString(draft.transport, 'tcp')}
                onChange={(val) => patch({ transport: val })}
                options={[
                  { value: 'tcp', label: 'TCP' },
                  { value: 'ws', label: 'WebSocket' },
                  { value: 'grpc', label: 'gRPC' },
                  { value: 'httpupgrade', label: 'HTTPUpgrade' },
                  { value: 'xhttp', label: 'XHTTP' },
                ]}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>{tr('Путь транспорта (path)', 'Transport path')}</span>
              <input
                type="text"
                class="ty-input"
                data-field="transport_path"
                value={asString(draft.transport_path)}
                onInput={(e) => patch({ transport_path: (e.currentTarget as HTMLInputElement).value })}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>{tr('Заголовок Host (transport_host)', 'Transport host')}</span>
              <input
                type="text"
                class="ty-input"
                data-field="transport_host"
                value={asString(draft.transport_host)}
                onInput={(e) => patch({ transport_host: (e.currentTarget as HTMLInputElement).value })}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>Reality Public Key</span>
              <input
                type="text"
                class="ty-input"
                data-field="reality_public_key"
                value={asString(draft.reality_public_key)}
                onInput={(e) =>
                  patch({ reality_public_key: (e.currentTarget as HTMLInputElement).value })
                }
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>Reality Short ID</span>
              <input
                type="text"
                class="ty-input"
                data-field="reality_short_id"
                value={asString(draft.reality_short_id)}
                onInput={(e) =>
                  patch({ reality_short_id: (e.currentTarget as HTMLInputElement).value })
                }
              />
            </label>
          </div>
          <Switch
            checked={asBool(draft.insecure, false)}
            label={tr('Пропускать проверку TLS (insecure)', 'Allow insecure TLS')}
            onChange={(next) => patch({ insecure: next })}
          />
        </div>
      )}

      {sourceType === 'openconnect' && (
        <div class="ty-stack">
          <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(190px, 1fr))', gap: '8px' }}>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>{tr('Сервер', 'Server')}</span>
              <input
                type="text"
                class="ty-input"
                data-field="server"
                value={asString(draft.server)}
                onInput={(e) => patch({ server: (e.currentTarget as HTMLInputElement).value })}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>{tr('Порт', 'Port')}</span>
              <input
                type="number"
                class="ty-input"
                value={asNumber(draft.server_port, 443)}
                onInput={(e) => patch({ server_port: Number((e.currentTarget as HTMLInputElement).value) || 0 })}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>{tr('Протокол OpenConnect', 'OpenConnect protocol')}</span>
              <Select
                value={asString(draft.openconnect_protocol, 'anyconnect')}
                onChange={(val) => patch({ openconnect_protocol: val })}
                options={[
                  { value: 'anyconnect', label: 'AnyConnect' },
                  { value: 'gp', label: 'GlobalProtect' },
                  { value: 'nc', label: 'Juniper NC' },
                  { value: 'pulse', label: 'Pulse Secure' },
                  { value: 'f5', label: 'F5' },
                  { value: 'fortinet', label: 'Fortinet' },
                ]}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>Authgroup</span>
              <input
                type="text"
                class="ty-input"
                data-field="openconnect_authgroup"
                value={asString(draft.openconnect_authgroup)}
                onInput={(e) => patch({ openconnect_authgroup: (e.currentTarget as HTMLInputElement).value })}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>{tr('Логин', 'Username')}</span>
              <input
                type="text"
                class="ty-input"
                value={asString(draft.username)}
                onInput={(e) => patch({ username: (e.currentTarget as HTMLInputElement).value })}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>{tr('Пароль', 'Password')}</span>
              <input
                type="password"
                class="ty-input"
                value={asString(draft.password)}
                onInput={(e) => patch({ password: (e.currentTarget as HTMLInputElement).value })}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>Servercert (pin-sha256)</span>
              <input
                type="text"
                class="ty-input"
                data-field="openconnect_servercert"
                value={asString(draft.openconnect_servercert)}
                onInput={(e) => patch({ openconnect_servercert: (e.currentTarget as HTMLInputElement).value })}
              />
            </label>
          </div>
          <div style={{ display: 'flex', gap: '14px', flexWrap: 'wrap' }}>
            <Switch
              checked={asBool(draft.openconnect_no_dtls, false)}
              label={tr('Отключить DTLS', 'Disable DTLS')}
              onChange={(next) => patch({ openconnect_no_dtls: next })}
            />
            <Switch
              checked={asBool(draft.openconnect_hip_report, false)}
              label="HIP report"
              onChange={(next) => patch({ openconnect_hip_report: next })}
            />
          </div>
        </div>
      )}

      {(sourceType === 'csqtt' || sourceType === 'wdtt') && (
        <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(190px, 1fr))', gap: '8px' }}>
          <label class="ty-stack" style={{ gap: '4px' }}>
            <span style={{ fontSize: '12px' }}>{tr('Сервер', 'Server')}</span>
            <input
              type="text"
              class="ty-input"
              data-field="csqtt_server"
              value={asString(draft.csqtt_server)}
              onInput={(e) => patch({ csqtt_server: (e.currentTarget as HTMLInputElement).value })}
            />
          </label>
          <label class="ty-stack" style={{ gap: '4px' }}>
            <span style={{ fontSize: '12px' }}>{tr('Порт', 'Port')}</span>
            <input
              type="number"
              class="ty-input"
              value={asNumber(draft.csqtt_server_port, 0) || ''}
              onInput={(e) => patch({ csqtt_server_port: Number((e.currentTarget as HTMLInputElement).value) || 0 })}
            />
          </label>
          <label class="ty-stack" style={{ gap: '4px' }}>
            <span style={{ fontSize: '12px' }}>{tr('Пароль', 'Password')}</span>
            <input
              type="password"
              class="ty-input"
              value={asString(draft.csqtt_password)}
              onInput={(e) => patch({ csqtt_password: (e.currentTarget as HTMLInputElement).value })}
            />
          </label>
          <label class="ty-stack" style={{ gap: '4px' }}>
            <span style={{ fontSize: '12px' }}>{tr('Режим', 'Mode')}</span>
            <input
              type="text"
              class="ty-input"
              value={asString(draft.csqtt_mode)}
              onInput={(e) => patch({ csqtt_mode: (e.currentTarget as HTMLInputElement).value })}
            />
          </label>
          <label class="ty-stack" style={{ gap: '4px' }}>
            <span style={{ fontSize: '12px' }}>Obfs</span>
            <input
              type="text"
              class="ty-input"
              value={asString(draft.csqtt_obfs)}
              onInput={(e) => patch({ csqtt_obfs: (e.currentTarget as HTMLInputElement).value })}
            />
          </label>
          <label class="ty-stack" style={{ gap: '4px' }}>
            <span style={{ fontSize: '12px' }}>URI</span>
            <input
              type="text"
              class="ty-input"
              value={asString(draft.csqtt_uri)}
              onInput={(e) => patch({ csqtt_uri: (e.currentTarget as HTMLInputElement).value })}
            />
          </label>
          <label class="ty-stack" style={{ gap: '4px' }}>
            <span style={{ fontSize: '12px' }}>Workers</span>
            <input
              type="number"
              class="ty-input"
              value={asNumber(draft.csqtt_workers, 0) || ''}
              onInput={(e) => patch({ csqtt_workers: Number((e.currentTarget as HTMLInputElement).value) || 0 })}
            />
          </label>
          <label class="ty-stack" style={{ gap: '4px' }}>
            <span style={{ fontSize: '12px' }}>MTU</span>
            <input
              type="number"
              class="ty-input"
              value={asNumber(draft.csqtt_mtu, 0) || ''}
              onInput={(e) => patch({ csqtt_mtu: Number((e.currentTarget as HTMLInputElement).value) || 0 })}
            />
          </label>
        </div>
      )}

      {sourceType === 'mtproto' && (
        <div class="ty-stack">
          <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(190px, 1fr))', gap: '8px' }}>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>{tr('Сервер', 'Server')}</span>
              <input
                type="text"
                class="ty-input"
                data-field="server"
                value={asString(draft.server)}
                onInput={(e) => patch({ server: (e.currentTarget as HTMLInputElement).value })}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>{tr('Порт', 'Port')}</span>
              <input
                type="number"
                class="ty-input"
                value={asNumber(draft.server_port, 443)}
                onInput={(e) => patch({ server_port: Number((e.currentTarget as HTMLInputElement).value) || 0 })}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>Secret</span>
              <input
                type="text"
                class="ty-input"
                value={asString(draft.password)}
                onInput={(e) => patch({ password: (e.currentTarget as HTMLInputElement).value })}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>{tr('Транспорт MTProto', 'MTProto transport')}</span>
              <input
                type="text"
                class="ty-input"
                value={asString(draft.mtproto_transport)}
                onInput={(e) => patch({ mtproto_transport: (e.currentTarget as HTMLInputElement).value })}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>WS Path</span>
              <input
                type="text"
                class="ty-input"
                data-field="mtproto_ws_path"
                value={asString(draft.mtproto_ws_path)}
                onInput={(e) => patch({ mtproto_ws_path: (e.currentTarget as HTMLInputElement).value })}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>WS Fallback</span>
              <input
                type="text"
                class="ty-input"
                value={asString(draft.mtproto_ws_fallback)}
                onInput={(e) => patch({ mtproto_ws_fallback: (e.currentTarget as HTMLInputElement).value })}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>DC IPs</span>
              <input
                type="text"
                class="ty-input"
                value={asString(draft.mtproto_ws_dc_ips)}
                onInput={(e) => patch({ mtproto_ws_dc_ips: (e.currentTarget as HTMLInputElement).value })}
              />
            </label>
          </div>
          <Switch
            checked={asBool(draft.mtproto_telegram_ws, false)}
            label={tr('Режим Telegram WebSocket Proxy', 'Telegram WebSocket Proxy mode')}
            onChange={(next) => patch({ mtproto_telegram_ws: next })}
          />
        </div>
      )}

      {sourceType === 'openvpn' && (
        <label class="ty-stack" style={{ gap: '4px' }}>
          <span style={{ fontSize: '12px' }}>OpenVPN (.ovpn)</span>
          <textarea
            class="ty-input"
            rows={6}
            style={{ fontFamily: 'var(--mono)' }}
            value={asString(draft.openvpn_config)}
            onInput={(e) => patch({ openvpn_config: (e.currentTarget as HTMLTextAreaElement).value })}
          />
        </label>
      )}

      {sourceType === 'masque' && (
        <div class="ty-stack">
          <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(190px, 1fr))', gap: '8px' }}>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>MASQUE URI</span>
              <input
                type="text"
                class="ty-input"
                value={asString(draft.masque_uri)}
                onInput={(e) => patch({ masque_uri: (e.currentTarget as HTMLInputElement).value })}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>SNI</span>
              <input
                type="text"
                class="ty-input"
                value={asString(draft.masque_sni)}
                onInput={(e) => patch({ masque_sni: (e.currentTarget as HTMLInputElement).value })}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>MTU</span>
              <input
                type="number"
                class="ty-input"
                value={asNumber(draft.masque_mtu, 0) || ''}
                onInput={(e) => patch({ masque_mtu: Number((e.currentTarget as HTMLInputElement).value) || 0 })}
              />
            </label>
          </div>
          <div class="ty-stack" style={{ gap: '4px' }}>
            <span style={{ fontSize: '12px' }}>{tr('Дополнительные конфиги (masque_configs)', 'Additional configs (masque_configs)')}</span>
            <DynamicList
              values={Array.isArray(draft.masque_configs) ? (draft.masque_configs as string[]) : []}
              placeholder="masque://..."
              onChange={(items) => patch({ masque_configs: items })}
            />
          </div>
        </div>
      )}

      {sourceType === 'tailscale' && (
        <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(190px, 1fr))', gap: '8px' }}>
          <label class="ty-stack" style={{ gap: '4px' }}>
            <span style={{ fontSize: '12px' }}>Auth Key</span>
            <input
              type="text"
              class="ty-input"
              value={asString(draft.tailscale_auth_key)}
              onInput={(e) => patch({ tailscale_auth_key: (e.currentTarget as HTMLInputElement).value })}
            />
          </label>
          <label class="ty-stack" style={{ gap: '4px' }}>
            <span style={{ fontSize: '12px' }}>Hostname</span>
            <input
              type="text"
              class="ty-input"
              value={asString(draft.tailscale_hostname)}
              onInput={(e) => patch({ tailscale_hostname: (e.currentTarget as HTMLInputElement).value })}
            />
          </label>
          <label class="ty-stack" style={{ gap: '4px' }}>
            <span style={{ fontSize: '12px' }}>Exit Node</span>
            <input
              type="text"
              class="ty-input"
              value={asString(draft.tailscale_use_exit_node)}
              onInput={(e) => patch({ tailscale_use_exit_node: (e.currentTarget as HTMLInputElement).value })}
            />
          </label>
        </div>
      )}

      {sourceType === 'tor' && (
        <div class="ty-stack">
          <label class="ty-stack" style={{ gap: '4px', maxWidth: '180px' }}>
            <span style={{ fontSize: '12px' }}>SOCKS5 Port</span>
            <input
              type="number"
              class="ty-input"
              value={asNumber(draft.tor_socks_port, 9050)}
              onInput={(e) => patch({ tor_socks_port: Number((e.currentTarget as HTMLInputElement).value) || 9050 })}
            />
          </label>
          <DynamicList
            values={parseStringList(draft.tor_bridges)}
            placeholder="obfs4 ..."
            onChange={(next) => patch({ tor_bridges: next })}
          />
        </div>
      )}

      {sourceType === 'desync' && (
        <div class="ty-stack">
          <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(190px, 1fr))', gap: '8px' }}>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>{tr('Пресет Desync', 'Desync preset')}</span>
              <Select
                value={asString(draft.desync_preset, 'auto')}
                onChange={(val) => patch({ desync_preset: val })}
                options={getDesyncPresets()}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>{tr('Режим Desync', 'Desync mode')}</span>
              <Select
                value={asString(draft.desync_mode, 'fake_split')}
                onChange={(val) => patch({ desync_mode: val })}
                options={getDesyncModes()}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>{tr('Метод fooling', 'Fooling method')}</span>
              <Select
                value={asString(draft.desync_fooling)}
                onChange={(val) => patch({ desync_fooling: val })}
                options={getDesyncFoolingOptions()}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>split_pos</span>
              <input
                type="text"
                class="ty-input"
                value={asString(draft.desync_split_pos, 'midsld')}
                onInput={(e) => patch({ desync_split_pos: (e.currentTarget as HTMLInputElement).value })}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>TTL (desync_ttl)</span>
              <input
                type="number"
                min={0}
                max={64}
                class="ty-input"
                data-field="desync_ttl"
                value={asNumber(draft.desync_ttl, 0) || ''}
                onInput={(e) => patch({ desync_ttl: Number((e.currentTarget as HTMLInputElement).value) || 0 })}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px' }}>Fake SNI</span>
              <input
                type="text"
                class="ty-input"
                value={asString(draft.desync_fake_sni)}
                onInput={(e) => patch({ desync_fake_sni: (e.currentTarget as HTMLInputElement).value })}
              />
            </label>
          </div>
          <Switch
            checked={asBool(draft.desync_auto_tune, false)}
            label={tr('Adaptive автообучение (desync_auto_tune)', 'Adaptive auto-tune')}
            onChange={(next) => patch({ desync_auto_tune: next })}
          />
        </div>
      )}

      {sourceType === 'interface' && (
        <label class="ty-stack" style={{ gap: '4px', maxWidth: '280px' }}>
          <span style={{ fontSize: '12px' }}>{tr('Имя интерфейса', 'Interface name')}</span>
          <input
            type="text"
            class="ty-input"
            value={asString(draft.interface_name)}
            placeholder="wg0 / tun0"
            onInput={(e) => patch({ interface_name: (e.currentTarget as HTMLInputElement).value })}
          />
        </label>
      )}

      {sourceType === 'outbound_json' && (
        <label class="ty-stack" style={{ gap: '4px' }}>
          <span style={{ fontSize: '12px' }}>Outbound JSON</span>
          <textarea
            class="ty-input"
            rows={7}
            style={{ fontFamily: 'var(--mono)' }}
            value={asString(draft.custom_json)}
            placeholder='{ "type": "socks", "server": "127.0.0.1", "server_port": 1080 }'
            onInput={(e) => patch({ custom_json: (e.currentTarget as HTMLTextAreaElement).value })}
          />
        </label>
      )}

      <ModalActions>
        <button type="button" class="btn" onClick={onClose}>
          {tr('Отмена', 'Cancel')}
        </button>
        <button
          type="button"
          class="btn btn-primary"
          disabled={saving}
          onClick={() => void handleSave()}
        >
          {saving ? tr('Сохранение…', 'Saving…') : tr('Сохранить', 'Save')}
        </button>
      </ModalActions>
    </div>
  );
}
