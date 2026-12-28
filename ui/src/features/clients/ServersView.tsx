import { useEffect, useMemo, useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
import type { JsonRecord, RuntimeSectionStateResponse } from '../../api/types';
import { confirmDialog } from '../../components/ConfirmDialog';
import {
  IconEdit,
  IconLayout,
  IconList,
  IconPlus,
  IconQrCode,
  IconRocket,
  IconShield,
  IconTrash,
  IconUsers,
  IconWarning,
  IconZap,
} from '../../components/Icons';
import { Switch } from '../../components/Switch';
import { tr } from '../../i18n';
import type { ScreenProps } from '../../shell/screenRegistry';
import { useAppSelector } from '../../store/appStore';
import { closeModal, openModal } from '../../store/modalStore';
import { showToast } from '../../store/toastStore';
import '../../styles/routes.css';
import '../../styles/clients.css';
import {
  asBool,
  asNumber,
  asRecord,
  asString,
  buildInboundSummary,
  parseConnectionsSnapshot,
  prettyBytes,
} from '../dashboard/helpers';
import { StudioDisabledTray, pluralRu } from '../routes/studioHelpers';
import { entityId, entityLabel, refreshStoreSnapshot } from '../routes/types';
import { ServerClientsModal } from './ServerClientsModal';
import { ServerModal } from './ServerModal';
import { ServerShareModal } from './ServerShareModal';
import { ServerSubscriptionModal } from './ServerSubscriptionModal';
import { getProtocolLabel, readClientsEntities } from './types';

const SERVERS_ORDER_KEY = 'tachyon_servers_order_v1';
const STREAM_TRANSPORT_PROTOS = new Set([
  'vless',
  'vmess',
  'trojan',
  'shadowsocks',
  'ss',
  'anytls',
  'naive',
  'mieru',
  'http',
  'socks',
  'mixed',
]);
type SrvTpl = readonly [string, string, string, string, 'zap' | 'rocket' | 'lock' | 'shield' | 'sparkles' | 'radio' | 'globe' | 'compass' | 'file', JsonRecord];
export const SERVER_QUICK_TEMPLATES: readonly SrvTpl[] = [
  ['vless_reality', 'VLESS + REALITY (TCP / XHTTP / gRPC)', 'TLS 1.3 REALITY без домена', 'TLS 1.3 REALITY without domain', 'zap', { enabled: true, protocol: 'vless', security: 'reality', transport: 'tcp', listen_port: 443 }],
  ['hysteria2', 'Hysteria2 (QUIC / UDP)', 'QUIC для сетей с потерями', 'QUIC for lossy networks', 'rocket', { enabled: true, protocol: 'hysteria2', security: 'tls', listen_port: 8443 }],
  ['awg_31', 'AmneziaWG 3.1 (VPN)', 'Защита заголовков и паддинг', 'Header protection & padding', 'lock', { enabled: true, protocol: 'awg', listen_port: 51820, awg_version: '3.1', awg_content_padding_addition: '38-104', awg_rekey_after_time: '120', awg_rekey_timeout: '5', awg_reject_after_time: '180', awg_keepalive_timeout: '10', awg_max_handshake_attempts: '10' }],
  ['awg_20', 'AmneziaWG 2.0 (VPN)', 'Совместимость со старыми клиентами', 'Legacy client compatibility', 'lock', { enabled: true, protocol: 'awg', listen_port: 51820, awg_version: '2.0' }],
  ['tuic', 'TUIC v5 (QUIC BBR)', 'QUIC с BBR и 0-RTT', 'QUIC with BBR and 0-RTT', 'zap', { enabled: true, protocol: 'tuic', security: 'tls', listen_port: 8443 }],
  ['anytls', 'AnyTLS (TLS Padding)', 'TLS с выравниванием пакетов', 'TLS with packet padding', 'shield', { enabled: true, protocol: 'anytls', security: 'tls', listen_port: 443 }],
  ['shadowtls', 'ShadowTLS v3', 'TLS 1.3 handshake обёртка', 'TLS 1.3 handshake wrapper', 'shield', { enabled: true, protocol: 'shadowtls', security: 'none', listen_port: 443 }],
  ['mieru', 'Mieru (TCP / UDP Multi-Port)', 'Мультипортовый AEAD (2012-2022)', 'Multi-port AEAD (2012-2022)', 'shield', { enabled: true, protocol: 'mieru', listen_port: '2012-2022', mieru_transport: 'TCP', mieru_multiplexing: 'MULTIPLEXING_HIGH' }],
  ['tewfai', 'TewFai (PQC + Shaper)', 'PQC и сглаживание трафика', 'PQC & traffic shaping', 'sparkles', { enabled: true, protocol: 'tewfai', security: 'tls', listen_port: 8443 }],
  ['wdtt', 'CSQTT / WDTT v3 (UDP / DTLS)', 'Профили audio, rtp, dtls, raw', 'audio, rtp, dtls, raw profiles', 'radio', { enabled: true, protocol: 'wdtt', security: 'none', listen_port: 46000, wdtt_mode: 'csqtt', wdtt_obfs: 'audio', wdtt_network: '10.66.0.1/16', wdtt_mtu: 1350 }],
  ['trusttunnel', 'TrustTunnel (HTTP/2 / H3)', 'Туннель поверх HTTPS / H3', 'HTTPS / H3 edge tunnel', 'globe', { enabled: true, protocol: 'trusttunnel', security: 'tls', listen_port: 443 }],
  ['naive', 'NaiveProxy (HTTP/2 / QUIC)', 'HTTPS forward proxy', '', 'globe', { enabled: true, protocol: 'naive', security: 'tls', listen_port: 443 }],
  ['masque', 'MASQUE (HTTP/3 Connect-IP)', 'RFC 9298/9484 HTTP/3', '', 'rocket', { enabled: true, protocol: 'masque', security: 'tls', listen_port: 8443 }],
  ['openconnect', 'OpenConnect VPN', 'AnyConnect, GP, NC, F5, Fortinet', '', 'lock', { enabled: true, protocol: 'openconnect', security: 'tls', listen_port: 443 }],
  ['fptn', 'FPTN', 'TLS + пиннинг и токен', 'TLS pinning & token access', 'shield', { enabled: true, protocol: 'fptn', security: 'tls', listen_port: 443 }],
  ['trojan', 'Trojan (TLS)', 'Классический TLS-прокси', 'Classic TLS proxy', 'lock', { enabled: true, protocol: 'trojan', security: 'tls', transport: 'tcp', listen_port: 443 }],
  ['vmess', 'VMess (TLS / WS / gRPC)', 'WS, gRPC и XHTTP', 'WS, gRPC and XHTTP', 'zap', { enabled: true, protocol: 'vmess', security: 'tls', transport: 'ws', listen_port: 443 }],
  ['shadowsocks', 'Shadowsocks (2022 / AEAD)', 'Лёгкий AEAD-прокси', 'Fast AEAD proxy', 'zap', { enabled: true, protocol: 'shadowsocks', security: 'none', listen_port: 8388 }],
  ['mtproto', 'MTProto (Telegram Proxy)', 'Telegram FakeTLS прокси', 'Telegram FakeTLS proxy', 'rocket', { enabled: true, protocol: 'mtproto', security: 'none', listen_port: 443 }],
  ['mixed', 'Mixed (SOCKS5 + HTTP Proxy)', 'SOCKS5 и HTTP на одном порту', 'SOCKS5 + HTTP single port', 'radio', { enabled: true, protocol: 'mixed', security: 'none', listen_port: 2080 }],
  ['socks', 'SOCKS5 Proxy', 'TCP/UDP ретрансляция', 'TCP/UDP relay', 'radio', { enabled: true, protocol: 'socks', security: 'none', listen_port: 1080 }],
  ['http', 'HTTP / HTTPS Proxy', 'HTTP CONNECT прокси', 'HTTP CONNECT proxy', 'globe', { enabled: true, protocol: 'http', security: 'none', listen_port: 8080 }],
  ['tailscale', 'Tailscale (Mesh VPN / Exit Node)', 'Вход в tailnet и Exit Node', 'Tailnet & Exit Node endpoint', 'compass', { enabled: true, protocol: 'tailscale', security: 'none' }],
  ['json_inbound', 'JSON Inbound', 'Произвольный JSON inbound', 'Custom raw JSON inbound', 'file', { enabled: true, protocol: 'json_inbound', security: 'none' }],
];

function loadSavedOrder(): string[] {
  try {
    const raw = typeof localStorage !== 'undefined' ? localStorage.getItem(SERVERS_ORDER_KEY) : null;
    if (!raw) return [];
    const parsed = JSON.parse(raw);
    return Array.isArray(parsed) ? parsed.map(String) : [];
  } catch {
    return [];
  }
}

function saveOrder(ids: string[]): void {
  try {
    if (typeof localStorage !== 'undefined') {
      localStorage.setItem(SERVERS_ORDER_KEY, JSON.stringify(ids));
    }
  } catch {
    // ignore storage quota errors
  }
}

export default function ServersView(_props: ScreenProps) {
  const store = useAppSelector((s) => s.store);
  const status = useAppSelector((s) => s.status);
  const [search, setSearch] = useState('');
  const [protoFilter, setProtoFilter] = useState('all');
  const [viewMode, setViewMode] = useState<'cards' | 'pipeline'>('cards');
  const [orderIds, setOrderIds] = useState<string[]>(loadSavedOrder);
  const [dragId, setDragId] = useState<string | null>(null);
  const [dragOverId, setDragOverId] = useState<string | null>(null);

  const [connectionsRaw, setConnectionsRaw] = useState<JsonRecord | null>(null);
  const [runtimeState, setRuntimeState] = useState<RuntimeSectionStateResponse | null>(null);

  const [subWanOpen, setSubWanOpen] = useState(false);
  const [subWanEnabled, setSubWanEnabled] = useState(false);
  const [subWanDomain, setSubWanDomain] = useState('');
  const [subWanPort, setSubWanPort] = useState('8449');
  const [subWanCert, setSubWanCert] = useState('');
  const [subWanKey, setSubWanKey] = useState('');
  const [subWanStatusText, setSubWanStatusText] = useState('');
  const [subWanBusy, setSubWanBusy] = useState(false);

  const entities = useMemo(() => readClientsEntities(store), [store]);
  const isRunning = asBool(status?.running, true);

  const sectionLabelMap = useMemo(() => {
    const map = new Map<string, string>();
    for (const sec of entities.sections) map.set(entityId(sec), entityLabel(sec));
    return map;
  }, [entities.sections]);

  useEffect(() => {
    let active = true;
    endpoints.servers
      .subWanStatus()
      .then((res) => {
        if (!active) return;
        const sw = asRecord(res.sub_wan);
        setSubWanEnabled(asBool(sw.enabled, false));
        if (asString(sw.domain)) setSubWanDomain(asString(sw.domain));
        if (asNumber(sw.port, 0)) setSubWanPort(String(asNumber(sw.port, 8449)));
        if (asString(sw.cert_path)) setSubWanCert(asString(sw.cert_path));
        if (asString(sw.key_path)) setSubWanKey(asString(sw.key_path));
        const issues = Array.isArray(sw.issues) ? sw.issues.map(String) : [];
        if (issues.length > 0) {
          setSubWanStatusText(`${tr('Проверка', 'Preflight')}: ${issues.join('; ')}`);
        } else if (asBool(sw.enabled, false)) {
          setSubWanStatusText(`${tr('Активно', 'Active')}: ${asString(sw.wan_url)}`);
        } else {
          setSubWanStatusText(tr('Готово (сейчас отключено)', 'Preflight OK (disabled)'));
        }
      })
      .catch(() => null);

    const loadRuntime = () => {
      Promise.allSettled([endpoints.core.connections(), endpoints.runtime.sectionState()]).then(
        ([cRes, rRes]) => {
          if (!active) return;
          if (cRes.status === 'fulfilled') setConnectionsRaw(cRes.value);
          if (rRes.status === 'fulfilled') setRuntimeState(rRes.value);
        },
      );
    };
    loadRuntime();
    const timer = window.setInterval(loadRuntime, 5000);
    return () => {
      active = false;
      window.clearInterval(timer);
    };
  }, []);

  const runtimeStatsById = useMemo(() => {
    const parsed = parseConnectionsSnapshot(connectionsRaw, store, {});
    const summary = buildInboundSummary(store, parsed, asRecord(runtimeState?.errors));
    const map = new Map<string, { activeConns: number; download: number; upload: number; error: string }>();
    for (const srv of summary.servers) {
      map.set(srv.id, {
        activeConns: srv.stats.activeConns,
        download: srv.stats.download,
        upload: srv.stats.upload,
        error: srv.error ?? '',
      });
    }
    return map;
  }, [connectionsRaw, runtimeState?.errors, store]);

  const orderedServers = useMemo(() => {
    if (orderIds.length === 0) return entities.servers;
    const rank = (s: JsonRecord) => {
      const idx = orderIds.indexOf(entityId(s));
      return idx >= 0 ? idx : orderIds.length + entities.servers.indexOf(s);
    };
    return [...entities.servers].sort((a, b) => rank(a) - rank(b));
  }, [entities.servers, orderIds]);

  const filteredServers = useMemo(() => {
    const q = search.trim().toLowerCase();
    return orderedServers.filter((srv) => {
      const proto = asString(srv.protocol).toLowerCase();
      if (protoFilter !== 'all' && proto !== protoFilter) return false;
      if (!q) return true;
      return (
        entityLabel(srv).toLowerCase().includes(q) ||
        proto.includes(q) ||
        asString(srv.public_host).toLowerCase().includes(q)
      );
    });
  }, [orderedServers, search, protoFilter]);

  const activeServers = filteredServers.filter((s) => asBool(s.enabled, true));
  const disabledServers = filteredServers.filter((s) => !asBool(s.enabled, true));
  const enabledCount = entities.servers.filter((s) => asBool(s.enabled, true)).length;

  const handleDropServer = (targetId: string) => {
    setDragOverId(null);
    if (!dragId || dragId === targetId) {
      setDragId(null);
      return;
    }
    const ids = orderedServers.map((s) => entityId(s));
    const from = ids.indexOf(dragId);
    const to = ids.indexOf(targetId);
    if (from >= 0 && to >= 0) {
      const [moved] = ids.splice(from, 1);
      ids.splice(to, 0, moved);
      setOrderIds(ids);
      saveOrder(ids);
    }
    setDragId(null);
  };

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
          ? `${tr('Публикация применена', 'WAN listener applied')}: ${asString(sw.wan_url)}`
          : tr('Публикация подписок отключена', 'WAN listener disabled'),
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

  const handleToggle = async (srv: JsonRecord, next: boolean) => {
    try {
      await endpoints.servers.save({ ...srv, id: entityId(srv), enabled: next });
      await refreshStoreSnapshot().catch(() => null);
    } catch (err) {
      showToast(
        err instanceof Error ? err.message : tr('Ошибка переключения сервера', 'Toggle failed'),
        'error',
      );
    }
  };

  const handleDelete = async (srv: JsonRecord) => {
    const srvId = entityId(srv);
    const ok = await confirmDialog({
      title: tr('Удалить сервер', 'Delete server'),
      message: tr(
        `Удалить входящий сервер «${entityLabel(srv)}»?`,
        `Delete inbound server "${entityLabel(srv)}"?`,
      ),
      confirmLabel: tr('Удалить', 'Delete'),
      danger: true,
    });
    if (!ok) return;
    try {
      await endpoints.servers.delete(srvId);
      await refreshStoreSnapshot().catch(() => null);
      showToast(tr('Сервер удалён', 'Server deleted'), 'success');
    } catch (err) {
      showToast(
        err instanceof Error ? err.message : tr('Ошибка удаления', 'Delete failed'),
        'error',
      );
    }
  };

  const openServerModal = (initial?: JsonRecord | null) => {
    const id = openModal({
      title:
        initial && entityId(initial)
          ? tr('Редактирование сервера', 'Edit Server')
          : tr('Новый входящий сервер', 'New Inbound Server'),
      size: 'lg',
      content: (
        <ServerModal
          initial={initial}
          sections={entities.sections}
          onClose={() => closeModal(id)}
          onSaved={() => void refreshStoreSnapshot().catch(() => null)}
        />
      ),
    });
  };

  const openQuickCreateServer = () => {
    void import('../routes/QuickCreateModal').then((m) =>
      m.openQuickCreateModal({
        id: 'quick-create-server',
        title: tr('Быстрое создание сервера', 'Quick Create Server'),
        entity: 'server',
        placeholder: 'VLESS Reality, Hysteria2',
        templates: m.toQuickTemplates(
          SERVER_QUICK_TEMPLATES.map(([id, title, ruDesc, enDesc, icon, draft]) => [
            id, title, '', ruDesc, enDesc, icon, draft,
          ]),
        ),
        onConfirm: (draft) => openServerModal(draft),
      }),
    );
  };

  const openShareModal = (srv: JsonRecord) => {
    const srvId = entityId(srv);
    const id = openModal({
      title: `${tr('Подписка / QR', 'Share / QR')} — ${entityLabel(srv)}`,
      size: 'md',
      content: (
        <ServerShareModal
          serverId={srvId}
          serverLabel={entityLabel(srv)}
          protocol={asString(srv.protocol)}
          onClose={() => closeModal(id)}
        />
      ),
    });
  };

  const openSubscriptionModal = () => {
    const id = openModal({
      title: tr('Настроить подписку', 'Configure subscription'),
      size: 'lg',
      content: (
        <ServerSubscriptionModal
          settings={asRecord(store?.settings)}
          servers={entities.servers}
          onClose={() => closeModal(id)}
          onSaved={() => void refreshStoreSnapshot().catch(() => null)}
        />
      ),
    });
  };

  const openClientsModal = (srv: JsonRecord) => {
    const srvId = entityId(srv);
    const proto = asString(srv.protocol).toLowerCase();
    const isWg = proto === 'awg' || proto === 'wireguard';
    const id = openModal({
      title: `${isWg ? tr('Пиры', 'Peers') : tr('Клиенты', 'Clients')} — ${entityLabel(srv)}`,
      size: 'lg',
      content: (
        <ServerClientsModal
          serverId={srvId}
          serverLabel={entityLabel(srv)}
          protocol={proto}
          onClose={() => closeModal(id)}
          onChanged={() => void refreshStoreSnapshot().catch(() => null)}
        />
      ),
    });
  };

  const renderServerCard = (srv: JsonRecord) => {
    const srvId = entityId(srv);
    const enabled = asBool(srv.enabled, true);
    const proto = asString(srv.protocol, 'vless').toLowerCase();
    const isWg = proto === 'awg' || proto === 'wireguard';
    const clientsCount = Array.isArray(srv.clients) ? srv.clients.length : 0;
    const country = asString(srv.country).toUpperCase();
    const port = asNumber(srv.listen_port, 0);
    const transport = asString(srv.transport || srv.network).toUpperCase();
    const showTransport = Boolean(transport) && STREAM_TRANSPORT_PROTOS.has(proto);
    const secRaw = asString(srv.security).trim();
    const secNorm = secRaw.toLowerCase();
    const secBadge =
      secNorm && secNorm !== 'none'
        ? secRaw.toUpperCase()
        : proto === 'awg'
          ? 'AWG 2.0'
          : '';
    const routeMode = asString(srv.routing_mode, 'rules');
    const routeText =
      routeMode === 'direct'
        ? tr('Напрямую', 'Direct')
        : routeMode === 'section'
          ? sectionLabelMap.get(asString(srv.routing_section)) ?? asString(srv.routing_section, tr('Секция', 'Section'))
          : tr('По правилам', 'Rules');
    const rt = runtimeStatsById.get(srvId) ?? { activeConns: 0, download: 0, upload: 0, error: '' };
    const listening = enabled && isRunning && !rt.error;
    const countLabel = isWg
      ? `${clientsCount} ${pluralRu(clientsCount, tr('пир', 'peer'), tr('пира', 'peers'), tr('пиров', 'peers'))}`
      : `${clientsCount} ${pluralRu(clientsCount, tr('клиент', 'client'), tr('клиента', 'clients'), tr('клиентов', 'clients'))}`;

    return (
      <article
        key={srvId}
        draggable
        class={`tachyon-studio-card tachyon-studio-card--server${enabled ? '' : ' is-disabled'}${dragOverId === srvId ? ' is-drag-over' : ''}`}
        data-server-id={srvId}
        onDragStart={() => setDragId(srvId)}
        onDragOver={(ev) => {
          ev.preventDefault();
          setDragOverId(srvId);
        }}
        onDragLeave={() => {
          if (dragOverId === srvId) setDragOverId(null);
        }}
        onDrop={(ev) => {
          ev.preventDefault();
          handleDropServer(srvId);
        }}
      >
        <div class="tachyon-studio-card__head">
          <div class="tachyon-studio-card__identity">
            <span class="tachyon-studio-card__icon" style={{ position: 'relative' }}>
              {proto === 'awg' ? <IconShield size={16} /> : proto === 'hysteria2' || proto === 'tuic' ? <IconRocket size={16} /> : <IconZap size={16} />}
              <span
                class={`tachyon-status-dot ${rt.error ? 'is-danger' : listening ? 'is-ok' : ''}`}
                data-server-status-dot={rt.error ? 'error' : listening ? 'listening' : 'stopped'}
                title={rt.error || (listening ? tr('Слушает порт', 'Listening') : tr('Остановлен', 'Stopped'))}
                style={{ position: 'absolute', bottom: '-2px', right: '-2px', width: '8px', height: '8px' }}
              />
            </span>
            <div class="tachyon-studio-card__title-wrap">
              <div class="tachyon-studio-card__title-row">
                <span class="tachyon-studio-card__title">{entityLabel(srv)}</span>
                {country && <span class="tachyon-studio-badge tachyon-studio-badge--proto">{country}</span>}
                <span class="tachyon-studio-badge tachyon-studio-badge--proto">{getProtocolLabel(proto)}</span>
                {showTransport && <span class="tachyon-studio-badge tachyon-studio-badge--transport">{transport}</span>}
                {secBadge && <span class="tachyon-studio-badge tachyon-studio-badge--proxy">{secBadge}</span>}
              </div>
              <div class="tachyon-studio-card__sid tabnum" data-server-telemetry={srvId}>
                {`${tr('Порт:', 'Port:')} :${port || '—'} • ${tr('Маршрут:', 'Route:')} ${routeText} • ${listening ? tr('Активен', 'Active') : tr('Остановлен', 'Stopped')} • ${countLabel} • ↓ ${prettyBytes(rt.download)} ↑ ${prettyBytes(rt.upload)}`}
              </div>
            </div>
          </div>
          <div class="tachyon-studio-card__head-right">
            <Switch checked={enabled} onChange={(next) => void handleToggle(srv, next)} />
          </div>
        </div>

        {rt.error && (
          <div role="alert" class="tachyon-studio-card__order-warn is-danger">
            <IconWarning size={13} />
            <span>{rt.error}</span>
          </div>
        )}

        <div class="tachyon-studio-card__footer">
          <button type="button" class="tachyon-studio-action-btn" onClick={() => openShareModal(srv)}>
            <IconQrCode size={12} />
            <span>{tr('QR / Подключение', 'Share / QR')}</span>
          </button>
          <button type="button" class="tachyon-studio-action-btn" onClick={() => openClientsModal(srv)}>
            <IconUsers size={12} />
            <span>{isWg ? tr('Пиры', 'Peers') : tr('Клиенты', 'Clients')}</span>
          </button>
          <button type="button" class="tachyon-studio-action-btn tachyon-studio-action-btn--primary" onClick={() => openServerModal(srv)}>
            <IconEdit size={12} />
            <span>{tr('Изменить', 'Edit')}</span>
          </button>
          <button
            type="button"
            class="tachyon-studio-action-btn tachyon-studio-action-btn--danger"
            aria-label={tr('Удалить', 'Delete')}
            onClick={() => void handleDelete(srv)}
          >
            <IconTrash size={13} />
          </button>
        </div>
      </article>
    );
  };

  const bodyClass =
    viewMode === 'cards' ? 'tachyon-studio-body--cards' : 'tachyon-studio-body--pipeline';

  return (
    <section class="tachyon-studio-deck" data-screen="servers" data-view-mode={viewMode}>
      <div class="tachyon-studio-toolbar">
        <div class="tachyon-studio-toolbar__top">
          <div class="tachyon-studio-toolbar__titles">
            <span class="tachyon-studio-kicker">INBOUND SERVER HUB</span>
            <h3 class="tachyon-studio-toolbar__title">
              {tr('Настройки входящих серверов (Inbound)', 'Inbound servers settings')}
            </h3>
            <p class="tachyon-studio-toolbar__subtitle">
              {tr(
                'Входящие VPN и прокси-серверы на роутере для внешних устройств',
                'Inbound VPN and proxy servers hosted on the router',
              )}
            </p>
          </div>

          <div class="tachyon-studio-toolbar__actions">
            <button type="button" class="tachyon-studio-btn tachyon-studio-btn--ghost" onClick={openSubscriptionModal}>
              <IconQrCode size={13} />
              <span>{tr('Настроить подписку', 'Configure subscription')}</span>
            </button>
            <button type="button" class="tachyon-studio-btn tachyon-studio-btn--ghost" onClick={() => setSubWanOpen((p) => !p)}>
              <IconShield size={13} />
              <span>{tr('Sub-WAN HTTPS', 'Sub-WAN HTTPS')}</span>
            </button>
            <button
              type="button"
              class="tachyon-studio-btn tachyon-studio-btn--ghost"
              data-quick-server-toggle
              onClick={openQuickCreateServer}
            >
              <span>{tr('Шаблоны', 'Templates')}</span>
            </button>
            <button
              type="button"
              class="tachyon-studio-btn tachyon-studio-btn--primary"
              onClick={openQuickCreateServer}
            >
              <IconPlus size={14} />
              <span>{tr('Добавить сервер', 'Add server')}</span>
            </button>
          </div>
        </div>
      </div>

      {subWanOpen && (
        <div class="tachyon-studio-panel" data-sub-wan-panel="true">
          <div class="ty-row" style={{ justifyContent: 'space-between', flexWrap: 'wrap' }}>
            <strong>{tr('Изолированная публикация подписок по HTTPS (Sub-WAN)', 'Isolated WAN HTTPS Subscription Listener')}</strong>
            <Switch checked={subWanEnabled} onChange={setSubWanEnabled} />
          </div>
          <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
            <input type="text" class="ty-input mono" style={{ flex: 2, minWidth: '160px' }} placeholder="sub.example.com" value={subWanDomain} onInput={(ev) => setSubWanDomain((ev.currentTarget as HTMLInputElement).value)} />
            <input type="number" min={443} max={65535} class="ty-input ty-tabnum" style={{ maxWidth: '100px' }} value={subWanPort} onInput={(ev) => setSubWanPort((ev.currentTarget as HTMLInputElement).value)} />
          </div>
          <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
            <input type="text" class="ty-input mono" style={{ flex: 1, minWidth: '180px' }} placeholder="/etc/acme/example.com/fullchain.cer" value={subWanCert} onInput={(ev) => setSubWanCert((ev.currentTarget as HTMLInputElement).value)} />
            <input type="text" class="ty-input mono" style={{ flex: 1, minWidth: '180px' }} placeholder="/etc/acme/example.com/example.com.key" value={subWanKey} onInput={(ev) => setSubWanKey((ev.currentTarget as HTMLInputElement).value)} />
          </div>
          <div class="ty-row" style={{ justifyContent: 'space-between', flexWrap: 'wrap', gap: '8px' }}>
            <span class="ty-muted" style={{ fontSize: '12px' }}>{subWanStatusText}</span>
            <button type="button" class="tachyon-studio-btn tachyon-studio-btn--primary" disabled={subWanBusy} onClick={() => void handleApplySubWan()}>
              {tr('Применить Sub-WAN', 'Apply Sub-WAN')}
            </button>
          </div>
        </div>
      )}

      <div class="tachyon-studio-panel">
        <div class="tachyon-studio-panel__header">
          <div class="tachyon-studio-panel__header-top">
            <div class="tachyon-studio-panel__header-left">
              <h4 class="tachyon-studio-panel__title">{tr('Серверы (Inbound)', 'Inbound Servers')}</h4>
              <span class="tachyon-studio-toolbar__counter">
                {enabledCount} / {entities.servers.length} {tr('активно', 'active')}
              </span>
            </div>
            <div class="tachyon-studio-panel__header-controls">
              <input
                type="search"
                class="ty-input tachyon-studio-search"
                value={search}
                placeholder={tr('Поиск сервера…', 'Search server…')}
                onInput={(ev) => setSearch((ev.currentTarget as HTMLInputElement).value)}
              />
              <select
                class="ty-select ty-device-table-select"
                value={protoFilter}
                onChange={(ev) => setProtoFilter((ev.currentTarget as HTMLSelectElement).value)}
              >
                <option value="all">{tr('Все протоколы', 'All protocols')}</option>
                <option value="vless">VLESS</option>
                <option value="awg">AmneziaWG</option>
                <option value="hysteria2">Hysteria2</option>
                <option value="tuic">TUIC</option>
                <option value="shadowsocks">Shadowsocks</option>
                <option value="trojan">Trojan</option>
                <option value="mixed">Mixed</option>
              </select>
              <div class="tachyon-studio-view-switch" role="group">
                <button
                  type="button"
                  class={`tachyon-studio-view-btn${viewMode === 'pipeline' ? ' is-active' : ''}`}
                  data-servers-view-btn="pipeline"
                  onClick={() => setViewMode('pipeline')}
                >
                  <IconList size={13} />
                  <span>{tr('Конвейер', 'Pipeline')}</span>
                </button>
                <button
                  type="button"
                  class={`tachyon-studio-view-btn${viewMode === 'cards' ? ' is-active' : ''}`}
                  data-servers-view-btn="cards"
                  onClick={() => setViewMode('cards')}
                >
                  <IconLayout size={13} />
                  <span>{tr('Карточки', 'Cards')}</span>
                </button>
              </div>
            </div>
          </div>
        </div>

        {filteredServers.length === 0 ? (
          <div class="ty-muted" style={{ textAlign: 'center', padding: '20px' }}>
            {tr('Входящие серверы ещё не созданы', 'No inbound servers configured yet')}
          </div>
        ) : (
          <>
            {activeServers.length > 0 && <div class={bodyClass}>{activeServers.map(renderServerCard)}</div>}
            <StudioDisabledTray count={disabledServers.length} forcedOpen={activeServers.length === 0}>
              <div class={bodyClass}>{disabledServers.map(renderServerCard)}</div>
            </StudioDisabledTray>
          </>
        )}
      </div>
    </section>
  );
}
