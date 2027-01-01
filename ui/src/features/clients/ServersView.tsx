import { useEffect, useMemo, useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
import type { JsonRecord, RuntimeSectionStateResponse } from '../../api/types';
import { confirmDialog } from '../../components/ConfirmDialog';
import {
  IconEdit,
  IconQrCode,
  IconRocket,
  IconShield,
  IconSparkles,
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
import { InboundServersStrip } from '../dashboard/InboundServersStrip';
import { StudioDeckHeader } from '../routes/StudioDeckHeader';
import { StudioDisabledTray, StudioOrderControls, openSetupWizard, pluralRu, useSavedOrder } from '../routes/studioHelpers';
import {
  entityId,
  entityLabel,
  persistStudioViewMode,
  readStudioViewMode,
  refreshStoreSnapshot,
  type StudioViewMode,
} from '../routes/types';
import { ServerClientsModal } from './ServerClientsModal';
import { ServerModal } from './ServerModal';
import { ServerShareModal } from './ServerShareModal';
import { ServerSubscriptionModal } from './ServerSubscriptionModal';
import { getProtocolLabel, readClientsEntities } from './types';

const SERVERS_ORDER_KEY = 'tachyon_servers_order_v1';
const MULTI_USER_SERVER_PROTOCOLS = new Set([
  'vless',
  'vmess',
  'trojan',
  'hysteria2',
  'tuic',
  'anytls',
  'shadowsocks',
  'http',
  'socks',
  'mixed',
  'naive',
  'mieru',
  'tewfai',
  'wdtt',
  'awg',
  'wireguard',
]);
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
const SERVER_QUICK_TEMPLATES: readonly SrvTpl[] = [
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

const PROTO_GROUPS = {
  tls: new Set(['vless', 'trojan', 'vmess', 'anytls', 'shadowtls']),
  quic: new Set(['hysteria2', 'tuic', 'naive', 'masque']),
  vpn: new Set(['awg', 'wireguard', 'tailscale', 'openconnect', 'fptn', 'wdtt', 'tewfai']),
  proxy: new Set(['socks', 'http', 'mixed', 'mtproto', 'shadowsocks', 'ss', 'mieru']),
};

export default function ServersView(_props: ScreenProps) {
  const store = useAppSelector((s) => s.store);
  const status = useAppSelector((s) => s.status);
  const uiPrefs = useAppSelector((s) => s.uiPrefs);
  const [search, setSearch] = useState('');
  const [selectedFilters, setSelectedFilters] = useState<string[]>([]);
  const [viewMode, setViewMode] = useState<StudioViewMode>(() =>
    readStudioViewMode(uiPrefs, 'servers'),
  );
  const [dragId, setDragId] = useState<string | null>(null);
  const [dragOverId, setDragOverId] = useState<string | null>(null);

  const [connectionsRaw, setConnectionsRaw] = useState<JsonRecord | null>(null);
  const [runtimeState, setRuntimeState] = useState<RuntimeSectionStateResponse | null>(null);

  const entities = useMemo(() => readClientsEntities(store), [store]);
  const isRunning = asBool(status?.running, true);

  const sectionLabelMap = useMemo(() => {
    const map = new Map<string, string>();
    for (const sec of entities.sections) map.set(entityId(sec), entityLabel(sec));
    return map;
  }, [entities.sections]);

  useEffect(() => {
    let active = true;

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

  const inboundSummary = useMemo(() => {
    const parsed = parseConnectionsSnapshot(connectionsRaw, store, {});
    return buildInboundSummary(store, parsed, asRecord(runtimeState?.errors));
  }, [connectionsRaw, runtimeState?.errors, store]);

  const runtimeStatsById = useMemo(() => {
    const map = new Map<string, { activeConns: number; download: number; upload: number; error: string }>();
    for (const srv of inboundSummary.servers) {
      map.set(srv.id, {
        activeConns: srv.stats.activeConns,
        download: srv.stats.download,
        upload: srv.stats.upload,
        error: srv.error ?? '',
      });
    }
    return map;
  }, [inboundSummary]);

  const { ordered: orderedServers, moveBy, moveTo } = useSavedOrder(
    SERVERS_ORDER_KEY,
    entities.servers,
    entityId,
  );

  const filteredServers = useMemo(() => {
    const q = search.trim().toLowerCase();
    return orderedServers.filter((srv) => {
      const proto = asString(srv.protocol).toLowerCase();
      if (selectedFilters.length > 0) {
        const match = selectedFilters.some((f) => {
          if (f === 'active') return asBool(srv.enabled, true);
          const group = PROTO_GROUPS[f as keyof typeof PROTO_GROUPS];
          return group ? group.has(proto) : proto === f;
        });
        if (!match) return false;
      }
      if (!q) return true;
      return (
        entityLabel(srv).toLowerCase().includes(q) ||
        proto.includes(q) ||
        asString(srv.public_host).toLowerCase().includes(q)
      );
    });
  }, [orderedServers, search, selectedFilters]);

  const activeServers = filteredServers.filter((s) => asBool(s.enabled, true));
  const disabledServers = filteredServers.filter((s) => !asBool(s.enabled, true));
  const enabledCount = entities.servers.filter((s) => asBool(s.enabled, true)).length;

  const handleDropServer = (targetId: string) => {
    setDragOverId(null);
    if (dragId && dragId !== targetId) moveTo(dragId, targetId);
    setDragId(null);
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
      message: tr('Удалить входящий сервер «{name}»?', 'Delete inbound server "{name}"?').replace(
        '{name}',
        entityLabel(srv),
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

  const renderServerCard = (srv: JsonRecord, idx: number, total: number) => {
    const srvId = entityId(srv);
    const enabled = asBool(srv.enabled, true);
    const proto = asString(srv.protocol, 'vless').toLowerCase();
    const isWg = proto === 'awg' || proto === 'wireguard';
    const canShare = proto !== 'tailscale' && proto !== 'json_inbound';
    const canManageClients = MULTI_USER_SERVER_PROTOCOLS.has(proto);
    const clientsCount = Array.isArray(srv.clients) ? srv.clients.length : 0;
    const country = asString(srv.country).toUpperCase();
    const port = asNumber(srv.listen_port, 0);
    const transport = asString(srv.transport || srv.network).toUpperCase();
    const showTransport = Boolean(transport) && STREAM_TRANSPORT_PROTOS.has(proto);
    const secRaw = asString(srv.security).trim();
    const secNorm = secRaw.toLowerCase();
    const awgVer = asString(srv.awg_version, '2.0').trim() || '2.0';
    const secBadge =
      secNorm && secNorm !== 'none'
        ? secRaw.toUpperCase()
        : proto === 'awg'
          ? `AWG ${awgVer}`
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
            <StudioOrderControls id={srvId} index={idx} total={total} onMove={(dir) => moveBy(srvId, dir)} />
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
          {canShare && (
            <button type="button" class="tachyon-studio-action-btn" onClick={() => openShareModal(srv)}>
              <IconQrCode size={12} />
              <span>{tr('QR / Подключение', 'Share / QR')}</span>
            </button>
          )}
          {canManageClients && (
            <button type="button" class="tachyon-studio-action-btn" onClick={() => openClientsModal(srv)}>
              <IconUsers size={12} />
              <span>{isWg ? tr('Пиры', 'Peers') : tr('Клиенты', 'Clients')}</span>
            </button>
          )}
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

  const findSrvById = (id: string) => entities.servers.find((s) => entityId(s) === id);

  return (
    <section class="tachyon-studio-deck" data-screen="servers" data-view-mode={viewMode}>
      <InboundServersStrip
        summary={inboundSummary}
        isRunning={isRunning}
        onOpenSubscription={openSubscriptionModal}
        onShowServerQr={(item) => {
          const found = findSrvById(item.id);
          if (found) openShareModal(found);
        }}
        onOpenServerSettings={(item) => {
          const found = findSrvById(item.id);
          if (found) openServerModal(found);
        }}
        onOpenServerClients={(item) => {
          const found = findSrvById(item.id);
          if (found) openClientsModal(found);
        }}
      />

      <StudioDeckHeader
        kicker={tr('ВХОДЯЩИЕ СЕРВЕРЫ', 'INBOUND SERVER HUB')}
        title={tr('Настройки входящих серверов (Inbound)', 'Inbound servers settings')}
        panelTitle={tr('Серверы (Inbound)', 'Inbound Servers')}
        subtitle={tr('Входящие VPN и прокси-серверы на роутере для внешних устройств', 'Inbound VPN and proxy servers hosted on the router')}
        activeCount={enabledCount}
        totalCount={entities.servers.length}
        viewMode={viewMode}
        onViewModeChange={(mode) => {
          setViewMode(mode);
          persistStudioViewMode('servers', mode);
        }}
        search={search}
        onSearchChange={setSearch}
        searchPlaceholder={tr('Поиск сервера…', 'Search server…')}
        selectedFilters={selectedFilters}
        onSelectedFiltersChange={setSelectedFilters}
        allFilterLabel={tr('Все протоколы', 'All Protocols')}
        filterOptions={[
          { value: 'active', label: tr('Только активные', 'Active only') },
          { value: 'tls', label: 'VLESS / Trojan / TLS' },
          { value: 'quic', label: 'QUIC' },
          { value: 'vpn', label: 'VPN' },
          { value: 'proxy', label: 'SOCKS / HTTP / MTProto' },
        ]}
        addLabel={tr('Добавить сервер', 'Add server')}
        onAdd={openQuickCreateServer}
        extraActions={
          <>
            <button type="button" class="tachyon-studio-btn tachyon-studio-btn--ghost" data-servers-wizard-btn onClick={() => openSetupWizard('inbound', () => void refreshStoreSnapshot().catch(() => null))}>
              <IconSparkles size={13} />
              <span>{tr('Быстрый мастер настройки', 'Setup Wizard')}</span>
            </button>
            <button type="button" class="tachyon-studio-btn tachyon-studio-btn--ghost" onClick={openSubscriptionModal}>
              <IconQrCode size={13} />
              <span>{tr('Настроить подписку', 'Configure subscription')}</span>
            </button>
          </>
        }
      >
        {filteredServers.length === 0 ? (
          <div class="ty-muted" style={{ textAlign: 'center', padding: '20px' }}>
            {tr('Входящие серверы ещё не созданы', 'No inbound servers configured yet')}
          </div>
        ) : (
          <>
            {activeServers.length > 0 && (
              <div class={bodyClass}>
                {activeServers.map((s, i) => renderServerCard(s, i, activeServers.length))}
              </div>
            )}
            <StudioDisabledTray count={disabledServers.length} forcedOpen={activeServers.length === 0}>
              <div class={bodyClass}>
                {disabledServers.map((s, i) => renderServerCard(s, i, disabledServers.length))}
              </div>
            </StudioDisabledTray>
          </>
        )}
      </StudioDeckHeader>
    </section>
  );
}
