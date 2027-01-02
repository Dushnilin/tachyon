import { useEffect, useMemo, useRef, useState } from 'preact/hooks';
import { endpoints } from '../../../api/endpoints';
import { createWsStream, type WsStreamState } from '../../../api/ws';
import {
  IconChevronDown,
  IconPlay,
  IconRoute,
  IconSearch,
  IconTrash,
} from '../../../components/Icons';
import { ModalActions } from '../../../components/Modal';
import { tr } from '../../../i18n';
import type { ScreenProps } from '../../../shell/screenRegistry';
import { isFullFeatureAvailable, useAppSelector } from '../../../store/appStore';
import { closeModal, openModal } from '../../../store/modalStore';
import { showToast } from '../../../store/toastStore';
import '../../../styles/analytics.css';
import { openRouteExplainModal } from '../diagnostic/RoutingModals';
import {
  asArray,
  asBool,
  asRecord,
  asString,
  extractErrorMessage,
  formatTimestamp,
  humanizeRouteTag,
  maskIp,
  parseConnectionsPayload,
  parseDnsBlockStats,
  prettyBytes,
  routeToneClass,
  type NormalizedConnection,
} from '../helpers';
import { ConnectionsTable } from './ConnectionsTable';
/* @tachyon-full-only:start */
import { DnsJournalTable } from './DnsJournalTable';
/* @tachyon-full-only:end */

type MonitoringTab = 'connections' | 'closed' | 'blocked';
type DataSourceFilter = 'all' | 'core' | 'conntrack';

interface ClosedConnection extends NormalizedConnection {
  closedAt: number;
}

const CLOSED_PAGE_STEP = 250;
const CLOSED_CONNECTION_LIMIT = 300;

function hasActiveSelectionIn(el: HTMLElement | null): boolean {
  if (!el || typeof window === 'undefined' || typeof window.getSelection !== 'function') return false;
  const sel = window.getSelection();
  if (!sel || sel.isCollapsed) return false;
  return (sel.anchorNode != null && el.contains(sel.anchorNode)) || (sel.focusNode != null && el.contains(sel.focusNode));
}

function PauseIcon({ size = 16 }: { size?: number }) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
      <rect x="6" y="4" width="4" height="16" rx="1" />
      <rect x="14" y="4" width="4" height="16" rx="1" />
    </svg>
  );
}

function MultiSelectDropdown({
  label,
  options,
  selected,
  onToggle,
  onClear,
}: {
  label: string;
  options: Array<{ value: string; text: string; count: number }>;
  selected: string[];
  onToggle: (value: string) => void;
  onClear: () => void;
}) {
  const [open, setOpen] = useState(false);
  const wrapRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    if (!open) return;
    const onDocClick = (e: MouseEvent) => {
      if (wrapRef.current && !wrapRef.current.contains(e.target as Node)) setOpen(false);
    };
    document.addEventListener('mousedown', onDocClick);
    return () => document.removeEventListener('mousedown', onDocClick);
  }, [open]);

  const text =
    selected.length === 0
      ? label
      : selected.length === 1
        ? (options.find((o) => o.value === selected[0])?.text ?? selected[0])
        : `${label} (${selected.length})`;
  const active = selected.length > 0;

  return (
    <div ref={wrapRef} class={`tachyon_monitoring-page__multiselect${open ? ' tachyon_monitoring-page__multiselect--open' : ''}`}>
      <button
        type="button"
        class={`btn tachyon_monitoring-page__multiselect-trigger${active ? ' tachyon_monitoring-page__multiselect-trigger--active' : ''}`}
        onClick={() => setOpen((v) => !v)}
      >
        <span class="tachyon_monitoring-page__multiselect-label">{text}</span>
        <span class="tachyon_monitoring-page__multiselect-caret">
          <IconChevronDown size={12} />
        </span>
      </button>
      {open && (
        <div class="tachyon_monitoring-page__multiselect-menu">
          {active && (
            <div class="tachyon_monitoring-page__menu-header">
              <span class="ty-muted" style={{ fontSize: '11px' }}>{tr(`Выбрано: ${selected.length}`, `Selected: ${selected.length}`)}</span>
              <button type="button" class="tachyon_monitoring-page__menu-reset" onClick={() => { onClear(); setOpen(false); }}>
                {tr('Сбросить', 'Reset')}
              </button>
            </div>
          )}
          <div class="tachyon_monitoring-page__menu-list">
            <label class={`tachyon_monitoring-page__check-item${!active ? ' tachyon_monitoring-page__check-item--checked' : ''}`}>
              <input
                type="checkbox"
                class="tachyon_monitoring-page__checkbox"
                checked={!active}
                onChange={() => { onClear(); setOpen(false); }}
              />
              <span class="tachyon_monitoring-page__check-label">{label}</span>
            </label>
            {options.length === 0 ? (
              <div class="tachyon_monitoring-page__menu-empty">{tr('Нет значений', 'No items')}</div>
            ) : (
              options.map((opt) => {
                const checked = selected.includes(opt.value);
                return (
                  <label key={opt.value} class={`tachyon_monitoring-page__check-item${checked ? ' tachyon_monitoring-page__check-item--checked' : ''}`}>
                    <input type="checkbox" class="tachyon_monitoring-page__checkbox" checked={checked} onChange={() => onToggle(opt.value)} />
                    <span class="tachyon_monitoring-page__check-label">{opt.text}</span>
                    <span class="tachyon_monitoring-page__check-count">{opt.count}</span>
                  </label>
                );
              })
            )}
          </div>
        </div>
      )}
    </div>
  );
}

export default function MonitoringView(_props: ScreenProps) {
  const storeDevices = useAppSelector((s) => s.store?.devices);
  const storeDeviceRegistry = useAppSelector((s) => s.store?.device_registry);
  const liveLanDevices = useAppSelector((s) => asRecord(s.bootstrap?.live).lan_devices);
  const storeSections = useAppSelector((s) => s.store?.sections);
  const storeSettings = useAppSelector((s) => s.store?.settings);
  const showRouterConns = asBool(storeSettings?.show_router_connections, false);
  const sectionLabelMap = useMemo(() => {
    const map = new Map<string, string>();
    for (const s of asArray(storeSections)) {
      const rec = asRecord(s);
      const id = asString(rec.id || rec['.name']);
      const lbl = asString(rec.label || rec.name);
      if (id && lbl) map.set(id, lbl);
    }
    return map;
  }, [storeSections]);
  const status = useAppSelector((s) => s.status);
  const coreRunning = asBool(status?.running ?? status?.core_running, false);
  const edition = useAppSelector((s) => s.edition);
  const capabilities = useAppSelector((s) => s.capabilities);
  const hasAdguardHosts =
    edition !== 'light' &&
    isFullFeatureAvailable('adguard_hosts') &&
    capabilities.adguard_hosts !== false;
  const [activeTab, setActiveTab] = useState<MonitoringTab>('connections');
  const [sourceFilter, setSourceFilter] = useState<DataSourceFilter>('all');
  const [connections, setConnections] = useState<NormalizedConnection[]>([]);
  const [closedConnections, setClosedConnections] = useState<ClosedConnection[]>([]);
  const [closedLimit, setClosedLimit] = useState(CLOSED_PAGE_STEP);
  const [connStreamState, setConnStreamState] = useState<WsStreamState>('connecting');
  const [paused, setPaused] = useState(false);
  const [search, setSearch] = useState('');
  const [srcIpFilter, setSrcIpFilter] = useState('');
  const [dstFilter, setDstFilter] = useState('');
  const [protoFilters, setProtoFilters] = useState<string[]>([]);
  const [routeFilters, setRouteFilters] = useState<string[]>([]);
  const [deviceFilters, setDeviceFilters] = useState<string[]>([]);
  const [closingId, setClosingId] = useState<string | null>(null);
  const [closingFiltered, setClosingFiltered] = useState(false);
  const [closingAll, setClosingAll] = useState(false);
  const [blockedCount, setBlockedCount] = useState(0);
  const [desyncDomains, setDesyncDomains] = useState<Set<string>>(new Set());
  const [fetchedLanDevices, setFetchedLanDevices] = useState<unknown[]>([]);

  const tableHostRef = useRef<HTMLDivElement | null>(null);
  const pausedRef = useRef(paused);
  pausedRef.current = paused;
  const prevConnsRef = useRef<NormalizedConnection[]>([]);
  const coreConnsRef = useRef<NormalizedConnection[]>([]);
  const conntrackConnsRef = useRef<NormalizedConnection[]>([]);

  const deviceNames = useMemo<Record<string, string>>(() => {
    const map: Record<string, string> = {};
    const macToIp: Record<string, string> = {};
    const addEntry = (raw: unknown) => {
      const rec = asRecord(raw);
      const ip = asString(rec.ip).trim();
      const mac = asString(rec.mac).trim().toLowerCase();
      if (ip && mac) macToIp[mac] = ip;
      const name = asString(rec.custom_name || rec.name || rec.hostname).trim();
      if (ip && name) map[ip] = name;
    };
    for (const raw of asArray(fetchedLanDevices)) addEntry(raw);
    for (const raw of asArray(liveLanDevices)) addEntry(raw);
    for (const raw of asArray(storeDevices)) addEntry(raw);
    const registry = asRecord(storeDeviceRegistry);
    for (const [key, raw] of Object.entries(registry)) {
      const rec = asRecord(raw);
      const name = asString(rec.custom_name || rec.name || rec.hostname).trim();
      if (!name) continue;
      const keyNorm = key.trim().toLowerCase();
      const ip =
        asString(rec.ip).trim() ||
        macToIp[asString(rec.mac).trim().toLowerCase()] ||
        macToIp[keyNorm] ||
        (key.includes('.') || key.includes(':') && !key.match(/^([0-9a-f]{2}:){5}[0-9a-f]{2}$/i) ? key.trim() : '');
      if (ip) map[ip] = name;
    }
    return map;
  }, [fetchedLanDevices, liveLanDevices, storeDevices, storeDeviceRegistry]);

  useEffect(() => {
    if (asArray(liveLanDevices).length > 0) return;
    let active = true;
    void endpoints.monitoring
      .telemetry()
      .then((res) => {
        if (!active) return;
        const lan = asArray(asRecord(asRecord(res).live).lan_devices);
        if (lan.length > 0) setFetchedLanDevices(lan);
      })
      .catch(() => {
        // Optional hostname enrichment.
      });
    return () => {
      active = false;
    };
  }, [liveLanDevices]);

  useEffect(() => {
    let active = true;
    void endpoints.diagnostics
      .desyncDomains()
      .then((res) => {
        if (!active) return;
        const set = new Set<string>();
        for (const item of asArray(asRecord(res).domains)) {
          const rec = typeof item === 'string' ? { host: item } : asRecord(item);
          const h = asString(rec.host ?? rec.domain).trim().toLowerCase();
          if (h) set.add(h);
        }
        setDesyncDomains(set);
      })
      .catch(() => {
        // Optional tooltip enrichment.
      });
    return () => {
      active = false;
    };
  }, []);

  useEffect(() => {
    if (!hasAdguardHosts) {
      setBlockedCount(0);
      if (activeTab === 'blocked') setActiveTab('connections');
      return;
    }
    let active = true;
    const loadBlockedCount = () => {
      if (typeof document !== 'undefined' && document.hidden) return;
      void endpoints.dns
        .blockStats('24h')
        .then((raw) => {
          if (!active) return;
          setBlockedCount(parseDnsBlockStats(raw, '24h').totalBlocked);
        })
        .catch(() => {
          // Optional badge count refresh should not interrupt monitoring.
        });
    };
    loadBlockedCount();
    const timer = setInterval(loadBlockedCount, 10_000);
    return () => {
      active = false;
      clearInterval(timer);
    };
  }, [hasAdguardHosts, activeTab]);

  const recordClosed = (removed: NormalizedConnection[]) => {
    if (removed.length === 0) return;
    const now = Date.now();
    setClosedConnections((prev) => {
      const seen = new Set(prev.map((c) => c.id));
      const added: ClosedConnection[] = [];
      for (const item of removed) {
        if (!seen.has(item.id)) {
          seen.add(item.id);
          added.push({ ...item, closedAt: now });
        }
      }
      if (added.length === 0) return prev;
      return [...added, ...prev].slice(0, CLOSED_CONNECTION_LIMIT);
    });
  };

  const applyMergedConnections = () => {
    const seen = new Set<string>();
    const merged: NormalizedConnection[] = [];
    for (const c of coreConnsRef.current) {
      if (c.id && seen.has(c.id)) continue;
      if (c.id) seen.add(c.id);
      merged.push(c);
    }
    for (const c of conntrackConnsRef.current) {
      if (c.id && seen.has(c.id)) continue;
      if (c.id) seen.add(c.id);
      merged.push(c);
    }
    const nextIds = new Set(merged.map((c) => c.id));
    const disappeared = prevConnsRef.current.filter((c) => !nextIds.has(c.id));
    if (disappeared.length > 0) recordClosed(disappeared);
    prevConnsRef.current = merged;
    setConnections(merged);
  };

  useEffect(() => {
    const stream = createWsStream<unknown>('/api/core/ws/connections', {
      onStateChange: (next) => setConnStreamState(next),
      onMessage: (payload) => {
        if (pausedRef.current || hasActiveSelectionIn(tableHostRef.current)) return;
        const parsed = parseConnectionsPayload(payload);
        const rec = asRecord(payload);
        const isMergedRest =
          rec.conntrack != null || parsed.items.some((c) => c.source === 'conntrack');
        if (isMergedRest) {
          coreConnsRef.current = parsed.items.filter((c) => c.source !== 'conntrack');
          conntrackConnsRef.current = parsed.items.filter((c) => c.source === 'conntrack');
        } else {
          coreConnsRef.current = parsed.items;
        }
        applyMergedConnections();
      },
      fallbackPoll: async () => endpoints.core.connections(),
      pollIntervalMs: 2500,
    });
    stream.start();
    return () => stream.stop();
  }, []);

  useEffect(() => {
    if (connStreamState !== 'open') return;
    let active = true;
    const pollConntrack = () => {
      if (
        !active ||
        pausedRef.current ||
        (typeof document !== 'undefined' && document.hidden)
      ) {
        return;
      }
      void endpoints.core
        .connections()
        .then((res) => {
          if (!active || pausedRef.current || hasActiveSelectionIn(tableHostRef.current)) return;
          conntrackConnsRef.current = parseConnectionsPayload(res).items.filter(
            (c) => c.source === 'conntrack',
          );
          applyMergedConnections();
        })
        .catch(() => {
          // Optional conntrack enrichment should not interrupt live WS stream.
        });
    };
    pollConntrack();
    const timer = setInterval(pollConntrack, 3000);
    return () => {
      active = false;
      clearInterval(timer);
    };
  }, [connStreamState]);

  const baseConnections = useMemo(() => {
    return connections.filter((c) => {
      if (!showRouterConns) {
        const ip = (c.srcIp || '').trim().toLowerCase();
        if (!ip || ip === '127.0.0.1' || ip === '::1' || ip === '::' || ip === 'localhost' || ip === '0.0.0.0') {
          return false;
        }
      }
      return true;
    });
  }, [connections, showRouterConns]);

  const sourceCounts = useMemo(() => {
    let core = 0;
    let conntrack = 0;
    for (const c of baseConnections) {
      if (c.source === 'conntrack') conntrack += 1;
      else core += 1;
    }
    return { all: baseConnections.length, core, conntrack };
  }, [baseConnections]);

  const protoCounts = useMemo(() => {
    const out: Record<string, number> = { tcp: 0, udp: 0, quic: 0 };
    for (const c of baseConnections) {
      const k = c.network.toLowerCase();
      if (k in out) out[k] += 1;
    }
    return out;
  }, [baseConnections]);

  const routeOptions = useMemo(() => {
    const counts = new Map<string, number>();
    for (const c of baseConnections) {
      if (c.outbound) counts.set(c.outbound, (counts.get(c.outbound) ?? 0) + 1);
    }
    for (const c of closedConnections) {
      if (c.outbound) counts.set(c.outbound, (counts.get(c.outbound) ?? 0) + 1);
    }
    return Array.from(counts.entries())
      .sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0]))
      .map(([value, count]) => ({
        value,
        text: sectionLabelMap.get(value) || humanizeRouteTag(value),
        count,
      }));
  }, [baseConnections, closedConnections, sectionLabelMap]);

  const deviceOptions = useMemo(() => {
    const counts = new Map<string, number>();
    for (const c of baseConnections) {
      if (c.srcIp) counts.set(c.srcIp, (counts.get(c.srcIp) ?? 0) + 1);
    }
    for (const c of closedConnections) {
      if (c.srcIp) counts.set(c.srcIp, (counts.get(c.srcIp) ?? 0) + 1);
    }
    return Array.from(counts.entries())
      .sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0]))
      .map(([value, count]) => ({
        value,
        text: deviceNames[value] ? `${deviceNames[value]} (${value})` : value,
        count,
      }));
  }, [baseConnections, closedConnections, deviceNames]);

  const matchesFilters = (conn: NormalizedConnection) => {
    if (sourceFilter !== 'all' && conn.source !== sourceFilter) return false;
    if (protoFilters.length > 0 && !protoFilters.includes(conn.network)) return false;
    if (routeFilters.length > 0 && !routeFilters.includes(conn.outbound)) return false;
    if (deviceFilters.length > 0 && !deviceFilters.includes(conn.srcIp)) return false;
    const srcQ = srcIpFilter.trim().toLowerCase();
    const devName = (deviceNames[conn.srcIp] || '').toLowerCase();
    if (srcQ && !conn.srcIp.toLowerCase().includes(srcQ) && !devName.includes(srcQ)) return false;
    const dstQ = dstFilter.trim().toLowerCase();
    if (dstQ) {
      const dstCombo = `${conn.dstIp}:${conn.dstPort}`.toLowerCase();
      if (
        !conn.dstIp.toLowerCase().includes(dstQ) &&
        !dstCombo.includes(dstQ) &&
        !conn.host.toLowerCase().includes(dstQ) &&
        String(conn.dstPort) !== dstQ
      ) {
        return false;
      }
    }
    const q = search.trim().toLowerCase();
    if (!q) return true;
    const routeText = (sectionLabelMap.get(conn.outbound) || humanizeRouteTag(conn.outbound)).toLowerCase();
    return (
      conn.host.toLowerCase().includes(q) ||
      conn.dstIp.toLowerCase().includes(q) ||
      conn.srcIp.toLowerCase().includes(q) ||
      devName.includes(q) ||
      conn.network.toLowerCase().includes(q) ||
      conn.outbound.toLowerCase().includes(q) ||
      routeText.includes(q) ||
      conn.rule.toLowerCase().includes(q)
    );
  };

  const filteredConnections = useMemo(() => baseConnections.filter(matchesFilters), [
    baseConnections,
    sourceFilter,
    protoFilters,
    routeFilters,
    deviceFilters,
    srcIpFilter,
    dstFilter,
    search,
    deviceNames,
    sectionLabelMap,
  ]);

  const filteredClosed = useMemo(() => closedConnections.filter(matchesFilters), [
    closedConnections,
    sourceFilter,
    protoFilters,
    routeFilters,
    deviceFilters,
    srcIpFilter,
    dstFilter,
    search,
    deviceNames,
    sectionLabelMap,
  ]);

  const toggleValue = (arr: string[], val: string, setter: (next: string[]) => void) => {
    setter(arr.includes(val) ? arr.filter((x) => x !== val) : [...arr, val]);
  };

  const handleCloseConnection = async (id: string) => {
    setClosingId(id);
    try {
      await endpoints.core.closeConnection(id);
      recordClosed(connections.filter((c) => c.id === id));
      coreConnsRef.current = coreConnsRef.current.filter((c) => c.id !== id);
      const remaining = connections.filter((c) => c.id !== id);
      prevConnsRef.current = remaining;
      setConnections(remaining);
      showToast(tr('Соединение закрыто', 'Connection closed'), 'success');
    } catch (err) {
      showToast(extractErrorMessage(err, tr('Ошибка', 'Error')), 'error');
    } finally {
      setClosingId(null);
    }
  };

  const handleCloseAll = async () => {
    setClosingAll(true);
    try {
      await endpoints.core.closeConnection('');
      recordClosed(connections.filter((c) => c.source === 'core'));
      coreConnsRef.current = [];
      const remaining = connections.filter((c) => c.source !== 'core');
      prevConnsRef.current = remaining;
      setConnections(remaining);
      showToast(tr('Все соединения ядра закрыты', 'All core connections closed'), 'success');
    } catch (err) {
      showToast(extractErrorMessage(err, tr('Ошибка', 'Error')), 'error');
    } finally {
      setClosingAll(false);
    }
  };

  const hasAnyFilter = Boolean(
    search.trim() || srcIpFilter.trim() || dstFilter.trim() || routeFilters.length > 0 || deviceFilters.length > 0 || protoFilters.length > 0,
  );

  const buildCloseSpec = (): { payload: Record<string, unknown>; canUseBackendBatch: boolean } => {
    const payload: Record<string, unknown> = {};
    const q = search.trim();
    const qLower = q.toLowerCase();
    const dst = dstFilter.trim();
    const src = srcIpFilter.trim();
    const hasCidr = q.includes('/') && /^[\da-fA-F:.]+\/\d{1,3}$/.test(q);
    const dstIsPortOnly = /^\d+$/.test(dst);
    const dstHasPort = dst.includes(':') && !dst.startsWith('[');
    const isExactIp = (val: string) =>
      /^(?:\d{1,3}\.){3}\d{1,3}$/.test(val) ||
      (/^[0-9a-fA-F:]+$/.test(val) && val.includes(':'));

    let canUseBackendBatch =
      routeFilters.length <= 1 &&
      deviceFilters.length <= 1 &&
      protoFilters.length === 0 &&
      !hasCidr &&
      !dstIsPortOnly &&
      !dstHasPort &&
      !(dst && q) &&
      !(deviceFilters.length > 0 && src && deviceFilters[0] !== src) &&
      (!src || isExactIp(src));

    if (routeFilters.length === 1) payload.outbound = routeFilters[0];
    if (deviceFilters.length === 1) payload.client_ip = deviceFilters[0];
    else if (src && isExactIp(src)) payload.client_ip = src;

    if (q) {
      if (qLower.startsWith('rule:') || qLower.startsWith('section:')) {
        payload.section = q.slice(q.indexOf(':') + 1).trim();
      } else {
        const matchesRuleOnly =
          filteredConnections.length > 0 &&
          filteredConnections.every(
            (c) =>
              c.rule.toLowerCase().includes(qLower) &&
              !c.host.toLowerCase().includes(qLower) &&
              !c.dstIp.toLowerCase().includes(qLower) &&
              !c.srcIp.toLowerCase().includes(qLower),
          );
        const matchesSrcIpOnly =
          isExactIp(q) &&
          filteredConnections.length > 0 &&
          filteredConnections.every(
            (c) => c.srcIp.toLowerCase() === qLower && !c.dstIp.toLowerCase().includes(qLower),
          );
        if (matchesRuleOnly) {
          payload.section = q;
        } else if (matchesSrcIpOnly && !payload.client_ip) {
          payload.client_ip = q;
        } else if (matchesSrcIpOnly && payload.client_ip && payload.client_ip !== q) {
          canUseBackendBatch = false;
        } else {
          payload.host = q;
        }
      }
    } else if (dst && !dstIsPortOnly && !dstHasPort) {
      payload.host = dst;
    }

    if (Object.keys(payload).length === 0) {
      canUseBackendBatch = false;
    }
    return { payload, canUseBackendBatch };
  };

  const handleCloseFiltered = async () => {
    if (!hasAnyFilter) {
      showToast(tr('Задайте хотя бы один фильтр перед закрытием', 'Specify at least one filter first'), 'warn');
      return;
    }
    const { payload: basePayload, canUseBackendBatch } = buildCloseSpec();

    setClosingFiltered(true);
    try {
      const preview = canUseBackendBatch
        ? asRecord(await endpoints.core.closeFilteredConnections({ ...basePayload, dry_run: true }))
        : {
            matched: filteredConnections.filter((c) => c.source === 'core').length,
            sample: filteredConnections.filter((c) => c.source === 'core').slice(0, 10).map((c) => ({
              id: c.id,
              source_ip: c.srcIp,
              host: c.host,
              outbound: c.outbound,
            })),
          };
      const matched = Number(preview.matched ?? 0);
      const sample = asArray(preview.sample).map(asRecord);
      setClosingFiltered(false);
      if (matched === 0) {
        showToast(
          tr('Нет активных соединений ядра по текущему фильтру', 'No active core connections matched the filter'),
          'info',
        );
        return;
      }

      const filterParts = [
        asString(basePayload.client_ip) && `IP=${asString(basePayload.client_ip)}`,
        asString(basePayload.host) && `${tr('Хост', 'Host')}=${asString(basePayload.host)}`,
        asString(basePayload.outbound) && `${tr('Выход', 'Outbound')}=${asString(basePayload.outbound)}`,
        asString(basePayload.section) && `${tr('Секция', 'Section')}=${asString(basePayload.section)}`,
      ].filter(Boolean);
      if (filterParts.length === 0) {
        if (deviceFilters.length > 0) filterParts.push(`IP=${deviceFilters.join(',')}`);
        if (srcIpFilter.trim()) filterParts.push(`IP=${srcIpFilter.trim()}`);
        if (dstFilter.trim()) filterParts.push(`${tr('Хост', 'Host')}=${dstFilter.trim()}`);
        if (search.trim()) filterParts.push(`${tr('Хост', 'Host')}=${search.trim()}`);
        if (routeFilters.length > 0) filterParts.push(`${tr('Выход', 'Outbound')}=${routeFilters.join(',')}`);
      }

      const modalId = 'monitoring-close-filtered-preview';
      openModal({
        id: modalId,
        title: tr(`Предпросмотр закрытия (${matched})`, `Close filtered preview (${matched})`),
        size: 'lg',
        content: (
          <div class="ty-stack" style={{ gap: '12px' }}>
            <div style={{ fontSize: '13px' }}>
              {tr(
                `Будет закрыто соединений ядра: ${matched}. Подтвердить действие?`,
                `This will close ${matched} core connection(s). Proceed?`,
              )}
            </div>
            {filterParts.length > 0 && (
              <div class="ty-muted" style={{ fontSize: '12px', fontVariantNumeric: 'tabular-nums' }}>
                {tr('Фильтры', 'Filters')}: {filterParts.join(', ')}
              </div>
            )}
            {sample.length > 0 && (
              <div class="ty-table-scroll" style={{ maxHeight: '240px' }}>
                <table class="ty-table" style={{ fontSize: '12px' }}>
                  <thead><tr><th>{tr('Клиент', 'Source IP')}</th><th>{tr('Хост', 'Host')}</th><th>{tr('Маршрут', 'Outbound')}</th></tr></thead>
                  <tbody>
                    {sample.map((s, idx) => (
                      <tr key={asString(s.id, String(idx))}>
                        <td style={{ fontFamily: 'var(--mono)' }}>{asString(s.source_ip, '—')}</td>
                        <td>{asString(s.host, '—')}</td>
                        <td>{humanizeRouteTag(asString(s.outbound, '—'))}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )}
            <ModalActions>
              <button type="button" class="btn btn-sm" onClick={() => closeModal(modalId)}>{tr('Отмена', 'Cancel')}</button>
              <button
                type="button"
                class="btn btn-danger btn-sm"
                onClick={async () => {
                  closeModal(modalId);
                  setClosingFiltered(true);
                  try {
                    if (canUseBackendBatch) {
                      const res = asRecord(await endpoints.core.closeFilteredConnections({ ...basePayload, dry_run: false }));
                      const matchedIds = new Set(filteredConnections.filter((c) => c.source === 'core').map((c) => c.id));
                      recordClosed(connections.filter((c) => matchedIds.has(c.id)));
                      coreConnsRef.current = coreConnsRef.current.filter((c) => !matchedIds.has(c.id));
                      const remaining = connections.filter((c) => !matchedIds.has(c.id));
                      prevConnsRef.current = remaining;
                      setConnections(remaining);
                      const closedCount = Number(res.closed ?? matchedIds.size);
                      showToast(tr(`Закрыто соединений: ${closedCount}`, `Closed connections: ${closedCount}`), 'success');
                    } else {
                      const targets = filteredConnections.filter((c) => c.source === 'core');
                      const closedIds = new Set<string>();
                      for (const c of targets) {
                        try {
                          await endpoints.core.closeConnection(c.id);
                          closedIds.add(c.id);
                        } catch {
                          // Continue closing remaining targets.
                        }
                      }
                      recordClosed(connections.filter((c) => closedIds.has(c.id)));
                      coreConnsRef.current = coreConnsRef.current.filter((c) => !closedIds.has(c.id));
                      const remaining = connections.filter((c) => !closedIds.has(c.id));
                      prevConnsRef.current = remaining;
                      setConnections(remaining);
                      showToast(tr(`Закрыто соединений: ${closedIds.size}`, `Closed connections: ${closedIds.size}`), 'success');
                    }
                  } catch (err) {
                    showToast(extractErrorMessage(err, tr('Ошибка', 'Error')), 'error');
                  } finally {
                    setClosingFiltered(false);
                  }
                }}
              >
                {tr(`Закрыть (${matched})`, `Confirm close (${matched})`)}
              </button>
            </ModalActions>
          </div>
        ),
      });
    } catch (err) {
      setClosingFiltered(false);
      showToast(extractErrorMessage(err, tr('Ошибка', 'Error')), 'error');
    }
  };

  const visibleClosed = filteredClosed.slice(0, closedLimit);
  const closedRemaining = filteredClosed.length - visibleClosed.length;

  return (
    <div id="monitoring-status" class="tachyon_monitoring-page">
      <div class="tachyon_monitoring-page__panel">
        <div class="tachyon_monitoring-page__controls">
          <div class="tachyon_monitoring-page__tabs" role="tablist">
            <button
              id="monitoring-tab-active"
              type="button"
              role="tab"
              aria-selected={activeTab === 'connections'}
              class={`btn tachyon_monitoring-page__tab${activeTab === 'connections' ? ' tachyon_monitoring-page__tab--active' : ''}`}
              onClick={() => setActiveTab('connections')}
            >
              <span class="tachyon_monitoring-page__tab-label">{tr('Активные', 'Active')}</span>
              <span class="tachyon_monitoring-page__tab-badge">{filteredConnections.length}</span>
            </button>
            <button
              id="monitoring-tab-closed"
              type="button"
              role="tab"
              aria-selected={activeTab === 'closed'}
              class={`btn tachyon_monitoring-page__tab${activeTab === 'closed' ? ' tachyon_monitoring-page__tab--active' : ''}`}
              onClick={() => setActiveTab('closed')}
            >
              <span class="tachyon_monitoring-page__tab-label">{tr('Закрытые', 'Closed')}</span>
              <span class="tachyon_monitoring-page__tab-badge">{filteredClosed.length}</span>
            </button>
            {hasAdguardHosts && (
              <button
                id="monitoring-tab-blocked"
                type="button"
                role="tab"
                aria-selected={activeTab === 'blocked'}
                class={`btn tachyon_monitoring-page__tab${activeTab === 'blocked' ? ' tachyon_monitoring-page__tab--active' : ''}`}
                onClick={() => setActiveTab('blocked')}
              >
                <span class="tachyon_monitoring-page__tab-label">{tr('Заблокированные', 'Blocked')}</span>
                <span class="tachyon_monitoring-page__tab-badge">{blockedCount}</span>
              </button>
            )}
          </div>

          <div class="tachyon_monitoring-page__actions">
            {connStreamState === 'closed' && (
              <span class="badge badge-danger">{tr('Отключено', 'Disconnected')}</span>
            )}
            <button
              id="monitoring-device-trace"
              type="button"
              class="btn tachyon_monitoring-page__toolbar-btn"
              title={tr('Трассировка и QoS устройства', 'Device trace and QoS')}
              onClick={() => openRouteExplainModal({ initialTab: 'device', initialClientIp: deviceFilters[0] || srcIpFilter.trim() || '192.168.1.100' })}
            >
              <IconRoute size={13} />
              {tr('Трассировка / QoS', 'Trace / QoS')}
            </button>
            <button
              id="monitoring-close-filtered"
              type="button"
              class="btn tachyon_monitoring-page__toolbar-btn"
              title={tr('Сбросить соединения по текущему фильтру (с предпросмотром)', 'Close filtered connections (with dry-run preview)')}
              disabled={!coreRunning || closingFiltered || !hasAnyFilter || activeTab !== 'connections'}
              onClick={() => void handleCloseFiltered()}
            >
              {closingFiltered ? tr('Запрос...', 'Loading...') : tr('Сброс фильтра', 'Close filtered')}
            </button>
            <button
              id="monitoring-close-all"
              type="button"
              class="btn tachyon_monitoring-page__icon-button"
              title={tr('Закрыть все соединения', 'Close all connections')}
              aria-label={tr('Закрыть все соединения', 'Close all connections')}
              disabled={!coreRunning || closingAll || connections.length === 0 || activeTab !== 'connections'}
              onClick={() => void handleCloseAll()}
            >
              <IconTrash size={16} />
            </button>
            <button
              id="monitoring-pause-toggle"
              type="button"
              class={`btn tachyon_monitoring-page__icon-button${paused ? ' tachyon_monitoring-page__icon-button--active' : ''}`}
              title={paused ? tr('Возобновить обновления', 'Resume updates') : tr('Пауза обновлений', 'Pause updates')}
              aria-label={paused ? tr('Возобновить обновления', 'Resume updates') : tr('Пауза обновлений', 'Pause updates')}
              onClick={() => setPaused((v) => !v)}
            >
              {paused ? <IconPlay size={16} /> : <PauseIcon size={16} />}
            </button>
          </div>

          <div class="tachyon_monitoring-page__filters">
            {activeTab !== 'blocked' && (
              <>
                <div id="monitoring-datasource-filters" class="tachyon_monitoring-page__tabs" aria-label={tr('Источник данных', 'Data source')}>
                  <button
                    id="monitoring-datasource-all"
                    type="button"
                    class={`btn tachyon_monitoring-page__tab${sourceFilter === 'all' ? ' tachyon_monitoring-page__tab--active' : ''}`}
                    onClick={() => setSourceFilter('all')}
                  >
                    <span class="tachyon_monitoring-page__tab-label">{tr('Все', 'All')}</span>
                    <span class="tachyon_monitoring-page__tab-badge">{sourceCounts.all}</span>
                  </button>
                  <button
                    id="monitoring-datasource-core"
                    type="button"
                    class={`btn tachyon_monitoring-page__tab${sourceFilter === 'core' ? ' tachyon_monitoring-page__tab--active' : ''}`}
                    onClick={() => setSourceFilter('core')}
                  >
                    <span class="tachyon_monitoring-page__tab-label">{tr('Ядро Tachyon', 'Tachyon Core')}</span>
                    <span class="tachyon_monitoring-page__tab-badge">{sourceCounts.core}</span>
                  </button>
                  <button
                    id="monitoring-datasource-conntrack"
                    type="button"
                    class={`btn tachyon_monitoring-page__tab${sourceFilter === 'conntrack' ? ' tachyon_monitoring-page__tab--active' : ''}`}
                    onClick={() => setSourceFilter('conntrack')}
                  >
                    <span class="tachyon_monitoring-page__tab-label">{tr('Conntrack роутера', 'Router Conntrack')}</span>
                    <span class="tachyon_monitoring-page__tab-badge">{sourceCounts.conntrack}</span>
                  </button>
                </div>

                <MultiSelectDropdown
                  label={tr('Все источники', 'All sources')}
                  options={deviceOptions}
                  selected={deviceFilters}
                  onToggle={(val) => toggleValue(deviceFilters, val, setDeviceFilters)}
                  onClear={() => setDeviceFilters([])}
                />
                <MultiSelectDropdown
                  label={tr('Все маршруты', 'All routes')}
                  options={routeOptions}
                  selected={routeFilters}
                  onToggle={(val) => toggleValue(routeFilters, val, setRouteFilters)}
                  onClear={() => setRouteFilters([])}
                />

                <div id="monitoring-network-filters" class="tachyon_monitoring-page__proto-group" role="group" aria-label={tr('Протоколы', 'Protocols')}>
                  {['tcp', 'udp', 'quic'].map((proto) => {
                    const checked = protoFilters.includes(proto);
                    return (
                      <label
                        key={proto}
                        class={`tachyon_monitoring-page__proto-chip tachyon_monitoring-page__proto-chip--${proto}${checked ? ' tachyon_monitoring-page__proto-chip--checked' : ''}`}
                      >
                        <input
                          type="checkbox"
                          value={proto}
                          class="tachyon_monitoring-page__proto-checkbox"
                          checked={checked}
                          onChange={() => toggleValue(protoFilters, proto, setProtoFilters)}
                        />
                        <span class="tachyon_monitoring-page__proto-text">{proto.toUpperCase()}</span>
                        <span class="tachyon_monitoring-page__proto-count tabnum">{protoCounts[proto] ?? 0}</span>
                      </label>
                    );
                  })}
                </div>

                <label class="tachyon_monitoring-page__search tachyon_monitoring-page__search--compact">
                  <span class="tachyon_monitoring-page__search-icon"><IconSearch size={14} /></span>
                  <input
                    id="monitoring-source-ip-filter"
                    type="search"
                    class="tachyon_monitoring-page__search-input"
                    value={srcIpFilter}
                    placeholder="Source IP..."
                    aria-label={tr('Фильтр по Source IP', 'Filter by Source IP')}
                    autoComplete="off"
                    onInput={(e) => setSrcIpFilter((e.currentTarget as HTMLInputElement).value)}
                  />
                </label>

                <label class="tachyon_monitoring-page__search tachyon_monitoring-page__search--compact">
                  <span class="tachyon_monitoring-page__search-icon"><IconSearch size={14} /></span>
                  <input
                    id="monitoring-destination-filter"
                    type="search"
                    class="tachyon_monitoring-page__search-input"
                    value={dstFilter}
                    placeholder={tr('Dest IP / порт...', 'Dest IP / port...')}
                    aria-label={tr('Фильтр по Destination IP / порту', 'Filter by Destination IP / port')}
                    autoComplete="off"
                    onInput={(e) => setDstFilter((e.currentTarget as HTMLInputElement).value)}
                  />
                </label>
              </>
            )}

            <label class="tachyon_monitoring-page__search">
              <span class="tachyon_monitoring-page__search-icon"><IconSearch size={14} /></span>
              <input
                id="monitoring-search"
                type="search"
                class="tachyon_monitoring-page__search-input"
                value={search}
                aria-label={tr('Поиск', 'Search')}
                placeholder={tr('Поиск', 'Search')}
                autoComplete="off"
                onInput={(e) => setSearch((e.currentTarget as HTMLInputElement).value)}
              />
            </label>
          </div>
        </div>

        <div ref={tableHostRef} class="tachyon_monitoring-page__body">
          {activeTab === 'connections' && (
            <ConnectionsTable
              connections={filteredConnections}
              closingId={closingId}
              coreRunning={coreRunning}
              deviceNames={deviceNames}
              desyncDomains={desyncDomains}
              onCloseConnection={(id) => void handleCloseConnection(id)}
            />
          )}

          {activeTab === 'closed' && (
            <div class="ty-stack" style={{ gap: '8px' }}>
              {visibleClosed.length === 0 ? (
                <div class="tachyon_monitoring-page__state">
                  {tr('Нет закрытых подключений', 'No closed connections')}
                </div>
              ) : (
                <div class="tachyon_monitoring-page__table-wrap">
                  <table class="tachyon_monitoring-page__table" style={{ fontVariantNumeric: 'tabular-nums' }}>
                    <thead>
                      <tr>
                        <th>{tr('Хост', 'Host')}</th>
                        <th>{tr('Тип', 'Type')}</th>
                        <th>{tr('Маршрут', 'Route')}</th>
                        <th>{tr('Время', 'Time')}</th>
                        <th>{tr('↓ Загружено', '↓ Downloaded')}</th>
                        <th>{tr('↑ Отдано', '↑ Uploaded')}</th>
                        <th>{tr('Источник', 'Source')}</th>
                        <th>{tr('Закрыть', 'Close')}</th>
                      </tr>
                    </thead>
                    <tbody>
                      {visibleClosed.map((conn) => {
                        const friendlyDevice = deviceNames[conn.srcIp];
                        const netLower = conn.network.toLowerCase();
                        const netClass =
                          netLower === 'tcp'
                            ? 'tachyon_monitoring-page__network tachyon_monitoring-page__network--tcp'
                            : netLower === 'quic'
                              ? 'tachyon_monitoring-page__network tachyon_monitoring-page__network--quic'
                              : netLower === 'udp'
                                ? 'tachyon_monitoring-page__network tachyon_monitoring-page__network--udp'
                                : 'tachyon_monitoring-page__network';
                        const shortRoute = humanizeRouteTag(conn.outbound);
                        const fullChain = conn.chains.length > 0
                          ? conn.chains.map((c) => humanizeRouteTag(c)).join(' → ')
                          : shortRoute;
                        const maskedSrcIp = maskIp(conn.srcIp);
                        return (
                          <tr key={`closed-${conn.id}-${conn.closedAt}`}>
                            <td>
                              <span class="tachyon_monitoring-page__value" title={conn.host || conn.dstIp || '—'}>
                                {conn.host || conn.dstIp || '—'}
                              </span>
                            </td>
                            <td>
                              <span class={netClass}>{conn.network.toUpperCase()}</span>
                            </td>
                            <td>
                              <span class={`tachyon_monitoring-page__route ${routeToneClass(conn.outbound)}`} title={fullChain}>
                                {shortRoute}
                              </span>
                            </td>
                            <td class="ty-muted" style={{ fontSize: '12px' }} title={tr('Время закрытия', 'Closed at')}>
                              {formatTimestamp(conn.closedAt)}
                            </td>
                            <td style={{ fontSize: '12px' }}>{prettyBytes(conn.download)}</td>
                            <td style={{ fontSize: '12px' }}>{prettyBytes(conn.upload)}</td>
                            <td>
                              {friendlyDevice ? (
                                <span class="tachyon_monitoring-page__value tachyon_monitoring-page__source-value">
                                  <span class="tachyon_monitoring-page__source-name">{friendlyDevice}</span>
                                  <span class="tachyon_monitoring-page__source-ip">{maskedSrcIp}</span>
                                </span>
                              ) : (
                                <span class="tachyon_monitoring-page__value tachyon_monitoring-page__source-value tachyon_monitoring-page__source-value--ip-only">
                                  {maskedSrcIp || '—'}
                                </span>
                              )}
                            </td>
                            <td><span class="ty-muted">—</span></td>
                          </tr>
                        );
                      })}
                    </tbody>
                  </table>
                </div>
              )}
              {closedRemaining > 0 && (
                <div style={{ display: 'flex', justifyContent: 'center' }}>
                  <button type="button" class="btn btn-sm" onClick={() => setClosedLimit((c) => c + CLOSED_PAGE_STEP)}>
                    {tr(`Показать ещё (${closedRemaining})`, `Show more (${closedRemaining})`)}
                  </button>
                </div>
              )}
            </div>
          )}

          {/* @tachyon-full-only:start */}
          {hasAdguardHosts && activeTab === 'blocked' && (
            <DnsJournalTable searchQuery={search} onCountChange={setBlockedCount} />
          )}
          {/* @tachyon-full-only:end */}
        </div>
      </div>
    </div>
  );
}
