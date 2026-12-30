import { useState } from 'preact/hooks';
import type { JsonRecord } from '../../api/types';
import {
  IconActivity,
  IconCircleSlash,
  IconFileText,
  IconGlobe,
  IconLink,
  IconLock,
  IconRefresh,
  IconRocket,
  IconRoute,
  IconShield,
  IconSparkles,
  IconWifi,
  IconZap,
} from '../../components/Icons';
import { getLang, tr } from '../../i18n';
import { closeModal, openModal } from '../../store/modalStore';
import { getSourceTypeChoices } from './types';

export type QuickIconKey =
  | 'zap'
  | 'shield'
  | 'game'
  | 'arrow'
  | 'ban'
  | 'compass'
  | 'radio'
  | 'link'
  | 'lock'
  | 'cloud'
  | 'rocket'
  | 'globe'
  | 'activity'
  | 'file'
  | 'refresh'
  | 'sparkles';

export interface QuickCreateTemplate {
  id: string;
  ru: string;
  en: string;
  ruDesc: string;
  enDesc: string;
  icon: QuickIconKey;
  draft: JsonRecord;
}

type RawTpl = readonly [string, string, string, string, string, QuickIconKey, JsonRecord];

export const toQuickTemplates = (rows: readonly RawTpl[]): QuickCreateTemplate[] =>
  rows.map(([id, ru, en, ruDesc, enDesc, icon, draft]) => ({
    id,
    ru,
    en: en || ru,
    ruDesc,
    enDesc: enDesc || ruDesc,
    icon,
    draft,
  }));

const pickText = (ru: string, en: string) => (getLang() === 'en' ? en : ru);

function renderQuickIcon(key: QuickIconKey) {
  const s = 18;
  switch (key) {
    case 'shield': return <IconShield size={s} />;
    case 'game':
    case 'rocket': return <IconRocket size={s} />;
    case 'arrow': return <svg width={s} height={s} viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M7 17 17 7M8 7h9v9" /></svg>;
    case 'ban': return <IconCircleSlash size={s} />;
    case 'compass': return <IconRoute size={s} />;
    case 'radio': return <IconWifi size={s} />;
    case 'link': return <IconLink size={s} />;
    case 'lock': return <IconLock size={s} />;
    case 'cloud':
    case 'globe': return <IconGlobe size={s} />;
    case 'activity': return <IconActivity size={s} />;
    case 'file': return <IconFileText size={s} />;
    case 'refresh': return <IconRefresh size={s} />;
    case 'sparkles': return <IconSparkles size={s} />;
    default: return <IconZap size={s} />;
  }
}

const URLTEST_BASE: JsonRecord = { enabled: true, balancer_type: 'urltest', check_interval: 180, tolerance: 50, testing_url: 'https://www.gstatic.com/generate_204' };

export const SECTION_QUICK_TEMPLATES: readonly QuickCreateTemplate[] = toQuickTemplates([
  ['proxy', 'Прокси / VPN секция', 'Proxy / VPN Section', 'Через подписки, VLESS, AWG или балансировщики', 'Via subscriptions, VLESS, AWG or balancers', 'zap', { enabled: true, connection_type: 'proxy', action: 'proxy' }],
  ['dpi', 'Десинхронизация (Desync)', 'Packet Desync', 'Фрагментация рукопожатий без прокси-сервера', 'Handshake desync without a proxy', 'shield', { enabled: true, connection_type: 'desync', action: 'desync', desync_preset: 'auto', desync_auto_tune: true }],
  ['cs2_faceit', 'CS2 / Faceit / Community Servers', '', 'UDP-порты игр через GT1-GT4', 'Game UDP ports via GT1-GT4', 'game', { enabled: true, connection_type: 'desync', action: 'desync', domains: ['faceit.com', 'steampowered.com', 'steamserver.net'], ports: ['27015-27050', '3478', '4379-4380'] }],
  ['discord_desync', 'Discord Desync (TCP + UDP)', '', 'TCP multi_disorder и UDP gt3 для голоса', 'TCP multi_disorder + UDP gt3 voice', 'game', { enabled: true, connection_type: 'desync', action: 'desync', desync_preset: 'multi_disorder', desync_auto_tune: true, community_lists: ['discord', 'discord_voice'] }],
  ['bypass', 'Прямой маршрут (Bypass)', 'Direct Route (Bypass)', 'Локальные сайты и подсети мимо туннелей', 'Local sites and LAN bypassing tunnels', 'arrow', { enabled: true, connection_type: 'direct', action: 'direct' }],
  ['block', 'Блокировка (Block)', 'Blocker (Block)', 'Блокировка доменов рекламы и трекеров', 'Block ad and tracker domains', 'ban', { enabled: true, connection_type: 'block', action: 'block' }],
  ['dns', 'Специальный DNS-маршрут', 'Custom DNS Route', 'Выделенный DoH/DoT/UDP или ISP WAN DNS', 'Dedicated DoH/DoT/UDP or ISP WAN DNS', 'compass', { enabled: true, connection_type: 'dns', action: 'dns', disable_fakeip: true, routed_dns_enabled: true }],
]);

export const CONDITION_QUICK_TEMPLATES: readonly QuickCreateTemplate[] = toQuickTemplates([
  ['services', 'Списки сервисов', 'Service Lists', 'Готовые списки (.trs)', 'Curated .trs lists', 'compass', { condition_type: 'atomic', community_lists: ['youtube', 'discord'] }],
  ['domains_ips', 'Домены, IP и устройства', 'Domains, IPs & Devices', 'Домены, CIDR или IP/MAC', 'Domains, CIDR or LAN IP/MAC', 'globe', { condition_type: 'atomic', domains: [], user_subnets: [] }],
  ['composite', 'Составное правило (AND/OR/NOT)', 'Composite (AND/OR/NOT)', 'Булева логика над условиями', 'Boolean logic over rules', 'file', { condition_type: 'all', children: [] }],
]);

export const BALANCER_QUICK_TEMPLATES: readonly QuickCreateTemplate[] = toQuickTemplates([
  ['urltest', 'URLTest', '', 'Самый быстрый узел по пингу', 'Lowest-latency alive node', 'zap', { ...URLTEST_BASE, mode: 'least_test', interrupt_exist_connections: true }],
  ['stability', 'Stability', '', 'EWMA RTT, джиттер и потери', 'EWMA RTT, jitter & loss score', 'activity', { ...URLTEST_BASE, mode: 'stability', check_interval: 120, interrupt_exist_connections: false }],
  ['sticky', 'Sticky Flow', '', 'Привязка сессий HRW к IP', 'HRW session-to-IP affinity', 'compass', { ...URLTEST_BASE, mode: 'sticky', sticky_hash: 'source_ip,domain', balancer_pool: [], tolerance: 80, interrupt_exist_connections: false }],
  ['least_load', 'Least Load', '', 'Активные потоки × RTT', 'Active streams × RTT', 'activity', { ...URLTEST_BASE, mode: 'least_load', balancer_pool: [], tolerance: 80, interrupt_exist_connections: false }],
  ['weighted', 'Weighted', '', 'Smooth WRR по 1/RTT²', 'Smooth WRR by 1/RTT²', 'activity', { ...URLTEST_BASE, mode: 'weighted', balancer_pool: [], tolerance: 80, interrupt_exist_connections: false }],
  ['passive', 'Passive Circuit Breaker', '', 'Карантин при ранних обрывах', 'Early-abort quarantine', 'shield', { ...URLTEST_BASE, mode: 'passive', interrupt_exist_connections: true }],
  ['hedged', 'Hedged', '', 'Параллельный резерв', 'Happy Eyeballs backup dial', 'rocket', { ...URLTEST_BASE, mode: 'hedged', balancer_pool: [], tolerance: 60, interrupt_exist_connections: false }],
  ['throughput', 'Throughput', '', 'По пиковой скорости', 'Peak measured bandwidth', 'rocket', { ...URLTEST_BASE, mode: 'throughput', balancer_pool: [], tolerance: 80, interrupt_exist_connections: false }],
  ['quota', 'Quota', '', 'Лимит трафика в МиБ', 'Per-node MiB traffic cap', 'cloud', { ...URLTEST_BASE, mode: 'quota', quota_mib: 10240, balancer_pool: [], tolerance: 80, interrupt_exist_connections: true }],
  ['round_robin', 'Round-Robin', '', 'Циклический перебор пула', 'Cycle healthy pool nodes', 'refresh', { ...URLTEST_BASE, mode: 'round_robin', balancer_pool: [], tolerance: 80, interrupt_exist_connections: false }],
  ['failover', 'Failover', '', 'Удерживает узел до отказа', 'Pin current until failure', 'lock', { ...URLTEST_BASE, mode: 'failover', check_interval: 60, tolerance: 100, interrupt_exist_connections: true }],
  ['priority', 'Priority', '', 'Каскадный резерв по уровням', 'Tiered failover cascade', 'shield', { enabled: true, balancer_type: 'priority', mode: 'priority', check_interval: 30, pick_fastest: true, interrupt_exist_connections: true }],
]);

export interface QuickCreateModalOptions {
  id: string;
  title: string;
  entity: 'section' | 'outbound_source' | 'condition' | 'balancer' | 'server';
  placeholder: string;
  templates: readonly QuickCreateTemplate[];
  onConfirm: (draft: JsonRecord, tpl: QuickCreateTemplate, name: string) => void;
}

const PROXY_LINK_RE = /^(?:vless|vmess|trojan|ss|ssr|hysteria2|hy2|tuic|anytls|naive\+(?:https|quic|h2|h3)|mieru|snell|trusttunnel|tewfai|socks5?|http):\/\//i;
const SUB_URL_RE = /^https?:\/\/\S+/i;

function extractNameFromLink(raw: string): string {
  const hash = raw.indexOf('#');
  if (hash >= 0) {
    try {
      const frag = decodeURIComponent(raw.slice(hash + 1)).trim();
      if (frag) return frag;
    } catch {
      const frag = raw.slice(hash + 1).trim();
      if (frag) return frag;
    }
  }
  const m = raw.match(/^[a-z0-9+.-]+:\/\/(?:[^@/?#]+@)?([^:/?#]+)/i);
  return m?.[1] || raw;
}

function QuickCreateBody({ opts }: { opts: QuickCreateModalOptions }) {
  const [name, setName] = useState('');
  const [query, setQuery] = useState('');
  const [selectedId, setSelectedId] = useState(opts.templates[0]?.id ?? '');
  const [dnsUseWan, setDnsUseWan] = useState(false);
  const [error, setError] = useState('');
  const [detectedSubUrl, setDetectedSubUrl] = useState('');
  const [detectedProxyLink, setDetectedProxyLink] = useState('');

  const q = query.trim().toLowerCase();
  const visible = q
    ? opts.templates.filter((t) => `${t.id} ${t.ru} ${t.en} ${t.ruDesc} ${t.enDesc} ${String(t.draft.protocol ?? t.draft.source_type ?? '')}`.toLowerCase().includes(q))
    : opts.templates;
  const selected = opts.templates.find((t) => t.id === selectedId) ?? opts.templates[0];
  const isDns = opts.entity === 'section' && selected?.id === 'dns';

  const handleNameInput = (raw: string) => {
    setName(raw);
    if (error) setError('');
    if (opts.entity !== 'outbound_source') return;
    const trimmed = raw.trim();
    if (PROXY_LINK_RE.test(trimmed)) {
      setDetectedProxyLink(trimmed);
      setDetectedSubUrl('');
      if (opts.templates.some((t) => t.id === 'proxy_links')) setSelectedId('proxy_links');
    } else if (SUB_URL_RE.test(trimmed)) {
      setDetectedSubUrl(trimmed);
      setDetectedProxyLink('');
      if (opts.templates.some((t) => t.id === 'subscription')) setSelectedId('subscription');
    } else {
      setDetectedProxyLink('');
      setDetectedSubUrl('');
    }
  };

  const handleConfirm = () => {
    const cleanName = name.trim();
    if (!cleanName) {
      setError(tr('Введите название.', 'Please enter a name.'));
      return;
    }
    if (!selected) return;
    const draft: JsonRecord = { ...selected.draft };
    const finalName =
      opts.entity === 'outbound_source' && detectedProxyLink
        ? extractNameFromLink(detectedProxyLink)
        : opts.entity === 'outbound_source' && detectedSubUrl
          ? (() => {
              try {
                return new URL(detectedSubUrl).hostname || cleanName;
              } catch {
                return cleanName;
              }
            })()
          : cleanName;
    draft[opts.entity === 'section' || opts.entity === 'server' ? 'label' : 'name'] = finalName;
    if (opts.entity === 'outbound_source') {
      if (detectedProxyLink && selected.id === 'proxy_links') draft.proxy_links = [detectedProxyLink];
      if (detectedSubUrl && selected.id === 'subscription') draft.subscription_urls = [detectedSubUrl];
    }
    if (isDns && dnsUseWan) {
      draft.dns_use_wan = true;
      draft.dns_type = 'udp';
    }
    closeModal(opts.id);
    opts.onConfirm(draft, selected, finalName);
  };

  return (
    <div class="tachyon-studio-create" data-quick-create={opts.entity}>
      <div class="tachyon-studio-create__field">
        <label class="tachyon-studio-create__label">{tr('Название', 'Name')}</label>
        <input
          type="text"
          class="ty-input tachyon-studio-create__input"
          data-quick-create-name
          value={name}
          placeholder={opts.placeholder}
          onInput={(ev) => handleNameInput((ev.currentTarget as HTMLInputElement).value)}
          onKeyDown={(ev) => { if (ev.key === 'Enter') { ev.preventDefault(); handleConfirm(); } }}
        />
        {error && <div class="tachyon-studio-create__error" role="alert">{error}</div>}
      </div>

      {opts.templates.length > 8 && (
        <input
          type="search"
          class="ty-input tachyon-studio-create__input"
          data-quick-create-search
          value={query}
          placeholder={tr('Поиск шаблона или протокола…', 'Filter template or protocol…')}
          onInput={(ev) => setQuery((ev.currentTarget as HTMLInputElement).value)}
        />
      )}

      <div class="tachyon-studio-create__templates">
        {visible.length === 0 ? (
          <div class="ty-muted" style={{ fontSize: '12px', padding: '8px 4px' }}>{tr('Ничего не найдено', 'No matching templates')}</div>
        ) : visible.map((tpl) => {
          const isSel = tpl.id === selected?.id;
          return (
            <button
              key={tpl.id}
              type="button"
              aria-pressed={isSel}
              class={`tachyon-studio-create__tpl-card${isSel ? ' is-selected' : ''}`}
              data-quick-template={tpl.id}
              {...(opts.entity === 'outbound_source' ? { 'data-quick-source-type': tpl.id } : {})}
              onClick={() => setSelectedId(tpl.id)}
            >
              <span class="tachyon-studio-create__tpl-icon">{renderQuickIcon(tpl.icon)}</span>
              <span class="tachyon-studio-create__tpl-body">
                <span class="tachyon-studio-create__tpl-title">{pickText(tpl.ru, tpl.en)}</span>
                <span class="tachyon-studio-create__tpl-desc">{pickText(tpl.ruDesc, tpl.enDesc)}</span>
              </span>
            </button>
          );
        })}
      </div>

      {isDns && (
        <label style={{ display: 'flex', alignItems: 'center', gap: '8px', cursor: 'pointer', fontSize: '13px' }}>
          <input type="checkbox" data-quick-dns-wan checked={dnsUseWan} onChange={(ev) => setDnsUseWan((ev.currentTarget as HTMLInputElement).checked)} />
          <span>{tr('Брать DNS провайдера с WAN', 'Use ISP DNS from WAN port')}</span>
        </label>
      )}

      <div class="tachyon-studio-create__footer">
        <button type="button" class="btn" onClick={() => closeModal(opts.id)}>{tr('Отмена', 'Cancel')}</button>
        <button type="button" class="btn btn-primary" data-quick-create-confirm onClick={handleConfirm}>{tr('Создать и настроить', 'Create & Configure')}</button>
      </div>
    </div>
  );
}

export function openQuickCreateModal(opts: QuickCreateModalOptions): void {
  openModal({ id: opts.id, title: opts.title, size: 'lg', content: <QuickCreateBody opts={opts} /> });
}

export const openQuickCreateSectionModal = (onPick: (draft: JsonRecord) => void) =>
  openQuickCreateModal({ id: 'quick-create-section', title: tr('Быстрое создание секции', 'Quick Create Section'), entity: 'section', placeholder: 'YouTube, Games, Work VPN', templates: SECTION_QUICK_TEMPLATES, onConfirm: (d) => onPick(d) });

export const openQuickCreateOutboundModal = (onPick: (draft: JsonRecord) => void) => {
  const descs: Record<string, string> = {
    subscription: tr('HTTP/HTTPS подписка', 'HTTP/HTTPS subscription'),
    proxy_links: tr('Ссылки vless/hy2/tuic/ss', 'Share links'),
    desync: tr('Фрагментация пакетов', 'Packet fragmentation'),
    cs2_udp_desync: tr('UDP STUN-профиль для игр', 'UDP STUN profile'),
    amnezia_config: tr('Туннель AWG/WG (.conf)', 'AWG/WG (.conf)'),
    amnezia_premium: tr('Подписка Amnezia Premium', 'Amnezia Premium'),
    warp: tr('Туннель Cloudflare WARP', 'Cloudflare WARP'),
    warp_auto: tr('Автоподбор WARP', 'WARP Auto'),
    fptn: tr('Токен fptn://', 'fptn:// token'),
    tailscale: tr('Узел Tailscale / Headscale', 'Tailscale node'),
    openvpn: tr('Клиент OpenVPN (.ovpn)', 'OpenVPN (.ovpn)'),
    interface: tr('Интерфейс роутера', 'Router interface'),
    csqtt: tr('Транспорт CSQTT / WDTT', 'CSQTT / WDTT'),
    wdtt: tr('Транспорт WDTT', 'WDTT'),
    anytls: tr('Протокол AnyTLS', 'AnyTLS'),
    naive: tr('HTTPS / HTTP/3 прокси', 'HTTPS / HTTP/3'),
    mieru: tr('TCP / UDP мультиплекс', 'TCP / UDP mux'),
    snell: tr('Протокол Snell', 'Snell'),
    masque: tr('HTTP/3 туннель MASQUE', 'HTTP/3 MASQUE'),
    shadowtls: tr('TLS 1.3 обёртка', 'TLS 1.3 wrapper'),
    trusttunnel: tr('HTTP/2 и HTTP/3', 'HTTP/2 & HTTP/3'),
    tewfai: tr('Транспорт TewFai', 'TewFai'),
    tor: tr('SOCKS5 сети Tor', 'Tor SOCKS5'),
    outbound_json: tr('Свой JSON-аутбаунд', 'Custom JSON'),
    wireguard: tr('Туннель WireGuard', 'WireGuard'),
    openconnect: tr('SSL VPN клиент', 'SSL VPN'),
  };
  const list = [...getSourceTypeChoices(), { value: 'cs2_udp_desync', label: 'CS2 / Faceit UDP Desync' }];
  const templates: QuickCreateTemplate[] = list.map((c) => {
    const d = descs[c.value] ?? c.label;
    return {
      id: c.value,
      ru: c.label,
      en: c.label,
      ruDesc: d,
      enDesc: d,
      icon: c.value === 'desync' || c.value === 'cs2_udp_desync' ? 'shield' : c.value === 'subscription' ? 'radio' : 'zap',
      draft:
        c.value === 'cs2_udp_desync'
          ? { enabled: true, source_type: 'desync', desync_preset: 'gt1' }
          : c.value === 'tailscale'
            ? {
                source_type: 'tailscale',
                tailscale_control_url: 'https://controlplane.tailscale.com',
                tailscale_accept_routes: true,
                tailscale_accept_dns: true,
              }
            : { source_type: c.value },
    };
  });
  openQuickCreateModal({ id: 'quick-create-outbound', title: tr('Выбор типа подключения', 'Select Outbound Type'), entity: 'outbound_source', placeholder: 'Main Sub, EU VLESS', templates, onConfirm: (d) => onPick(d) });
};

export const openQuickCreateConditionModal = (onPick: (draft: JsonRecord) => void) =>
  openQuickCreateModal({ id: 'quick-create-condition', title: tr('Быстрое создание условия', 'Quick Create Condition'), entity: 'condition', placeholder: 'Streaming, Gaming', templates: CONDITION_QUICK_TEMPLATES, onConfirm: (d) => onPick(d) });

export const openQuickCreateBalancerModal = (onPick: (draft: JsonRecord) => void) =>
  openQuickCreateModal({ id: 'quick-create-balancer', title: tr('Быстрое создание балансировщика', 'Quick Create Balancer'), entity: 'balancer', placeholder: 'Fast EU, Failover', templates: BALANCER_QUICK_TEMPLATES, onConfirm: (d) => onPick(d) });
