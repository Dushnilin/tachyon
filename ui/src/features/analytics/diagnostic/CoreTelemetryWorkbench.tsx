import { useCallback, useEffect, useState } from 'preact/hooks';
import { endpoints } from '../../../api/endpoints';
import type { JsonRecord } from '../../../api/types';
import { IconActivity, IconCpu, IconRefresh, IconServer, IconShield } from '../../../components/Icons';
import { tr } from '../../../i18n';
import { useAppSelector } from '../../../store/appStore';
import { showToast } from '../../../store/toastStore';
import {
  asArray,
  asBool,
  asNumber,
  asRecord,
  asString,
  extractErrorMessage,
  humanizeRouteTag,
  prettyBytes,
} from '../helpers';
import { classifyFlightRecord, openFlightRecorderModal } from '../modals/FlightRecorderModal';

function formatRate(bps: number): string {
  return `${prettyBytes(bps)}/s`;
}

function TrafficSparkline({ history }: { history: Array<[number, number]> }) {
  const width = 420;
  const height = 104;
  const padTop = 8;
  const padBottom = 8;
  const plotH = height - padTop - padBottom;
  const samples = history.length > 0 ? history.slice(-60) : [];
  const padded: Array<[number, number]> = [];
  for (let i = 0; i < Math.max(0, 60 - samples.length); i++) padded.push([0, 0]);
  for (const s of samples) padded.push([asNumber(s[0], 0), asNumber(s[1], 0)]);

  let maxVal = 1024;
  for (const [up, down] of padded) {
    if (up > maxVal) maxVal = up;
    if (down > maxVal) maxVal = down;
  }

  const pts = (idx: 0 | 1) =>
    padded
      .map((pair, i) => {
        const x = (i / Math.max(1, padded.length - 1)) * width;
        const y = padTop + plotH - (Math.max(0, pair[idx]) / maxVal) * plotH;
        return `${x.toFixed(1)},${y.toFixed(1)}`;
      })
      .join(' ');

  const downPts = pts(1);
  const upPts = pts(0);

  return (
    <div class="tachyon_diag-telemetry__sparkline-wrap">
      <svg class="tachyon_diag-telemetry__sparkline" viewBox={`0 0 ${width} ${height}`} preserveAspectRatio="none" aria-label="60s traffic chart">
        <defs>
          <linearGradient id="tachyonDiagDownGrad" x1="0" y1="0" x2="0" y2="1">
            <stop offset="0%" stop-color="#0a84ff" stop-opacity="0.34" />
            <stop offset="100%" stop-color="#0a84ff" stop-opacity="0" />
          </linearGradient>
          <linearGradient id="tachyonDiagUpGrad" x1="0" y1="0" x2="0" y2="1">
            <stop offset="0%" stop-color="#30d158" stop-opacity="0.26" />
            <stop offset="100%" stop-color="#30d158" stop-opacity="0" />
          </linearGradient>
        </defs>
        <line x1="0" y1={padTop} x2={width} y2={padTop} stroke="rgba(255,255,255,0.06)" stroke-dasharray="3 3" stroke-width="1" />
        <line x1="0" y1={Math.round(height / 2)} x2={width} y2={Math.round(height / 2)} stroke="rgba(255,255,255,0.05)" stroke-dasharray="3 3" stroke-width="1" />
        <line x1="0" y1={height - padBottom} x2={width} y2={height - padBottom} stroke="rgba(255,255,255,0.08)" stroke-width="1" />
        <polygon points={`0,${height - padBottom} ${downPts} ${width},${height - padBottom}`} fill="url(#tachyonDiagDownGrad)" />
        <polygon points={`0,${height - padBottom} ${upPts} ${width},${height - padBottom}`} fill="url(#tachyonDiagUpGrad)" />
        <polyline points={downPts} fill="none" stroke="#0a84ff" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" />
        <polyline points={upPts} fill="none" stroke="#30d158" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" />
      </svg>
      <div class="tachyon_diag-telemetry__sparkline-meta">
        <span>{tr('-60с', '-60s')}</span>
        <span>{tr('Пик шкалы', 'Scale peak')}: {formatRate(maxVal)}</span>
        <span>{tr('Сейчас', 'Now')}</span>
      </div>
    </div>
  );
}

function isDirectOutbound(tag: string): boolean {
  const low = tag.trim().toLowerCase();
  return !low || low === 'direct' || low === 'direct-out' || low === 'bypass' || low === 'wan' || low === 'local';
}

function mapThroughputHistory(raw: unknown): Array<[number, number]> {
  return asArray(raw).map((item) => {
    if (Array.isArray(item)) {
      if (item.length >= 3) {
        return [asNumber(item[1], 0), asNumber(item[2], 0)] as [number, number];
      }
      return [asNumber(item[0], 0), asNumber(item[1], 0)] as [number, number];
    }
    const rec = asRecord(item);
    return [
      asNumber(rec.tx_bps ?? rec.upload_bps ?? rec.up, 0),
      asNumber(rec.rx_bps ?? rec.download_bps ?? rec.down, 0),
    ] as [number, number];
  });
}

function aggregateFallbackConnections(conns: JsonRecord[]) {
  let tcp = 0;
  let udp = 0;
  let quic = 0;
  let proxiedUpload = 0;
  let proxiedDownload = 0;
  let directUpload = 0;
  let directDownload = 0;
  const outMap = new Map<string, JsonRecord>();

  for (const conn of conns) {
    const net = asString(conn.network, 'tcp').trim().toLowerCase();
    const dstPort = asNumber(conn.dst_port, 0);
    if (net === 'udp') {
      udp += 1;
      if (dstPort === 443) quic += 1;
    } else if (net === 'tcp') {
      tcp += 1;
    }
    const up = asNumber(conn.upload, 0);
    const down = asNumber(conn.download, 0);
    const tag = asString(conn.outbound, 'direct').trim() || 'direct';
    if (isDirectOutbound(tag)) {
      directUpload += up;
      directDownload += down;
    } else {
      proxiedUpload += up;
      proxiedDownload += down;
    }
    const prev = outMap.get(tag);
    if (prev) {
      prev.active_connections = asNumber(prev.active_connections, 0) + 1;
      prev.upload = asNumber(prev.upload, 0) + up;
      prev.download = asNumber(prev.download, 0) + down;
      prev.recent_hits = asNumber(prev.recent_hits, 0) + 1;
    } else {
      outMap.set(tag, {
        tag,
        display_name: asString(conn.outbound_display_name) || undefined,
        active_connections: 1,
        upload: up,
        download: down,
        recent_hits: 1,
      });
    }
  }

  const outbounds = Array.from(outMap.values()).sort(
    (a, b) =>
      asNumber(b.download, 0) +
      asNumber(b.upload, 0) -
      (asNumber(a.download, 0) + asNumber(a.upload, 0)),
  );
  return { tcp, udp, quic, proxiedUpload, proxiedDownload, directUpload, directDownload, outbounds };
}

function buildFallbackFailoverGroups(live: JsonRecord): JsonRecord[] {
  const byTag = new Map<string, JsonRecord>();
  const health = asArray(live.outbound_health).map(asRecord);
  const groupKinds = new Set(['urltest', 'selector', 'fallback', 'priority']);
  for (const item of health) {
    const tag = asString(item.tag).trim();
    const kindRaw = asString(item.kind ?? item.type).trim();
    if (!tag || !groupKinds.has(kindRaw.toLowerCase())) continue;
    const selected = asString(item.selected ?? item.current).trim();
    const rtt = asNumber(item.ewma_handshake_ms ?? item.rtt_ms, 0);
    byTag.set(tag, {
      tag,
      display_name: asString(item.display_name) || undefined,
      type: kindRaw,
      mode: kindRaw.toLowerCase(),
      current: selected || undefined,
      current_display_name: asString(item.selected_display_name) || undefined,
      current_rtt_ms: rtt > 0 ? Math.round(rtt) : null,
      on_backup: asBool(item.on_backup, false),
    });
  }
  const selHistory = asRecord(live.group_selection_history);
  for (const [tag, raw] of Object.entries(selHistory)) {
    const cleanTag = tag.trim();
    if (!cleanTag) continue;
    const rec = asRecord(raw);
    const target = asString(rec.selected ?? rec.last_selected ?? rec.current).trim();
    const existing = byTag.get(cleanTag);
    if (existing) {
      if (!existing.current && target) existing.current = target;
      continue;
    }
    byTag.set(cleanTag, {
      tag: cleanTag,
      type: 'urltest',
      mode: 'urltest',
      current: target || undefined,
    });
  }
  return Array.from(byTag.values());
}

export function CoreTelemetryWorkbench({
  onMemoryUpdated,
}: {
  onMemoryUpdated?: (rssBytes: number) => void;
}) {
  const bootstrapLive = useAppSelector((s) => s.bootstrap?.live);
  const bootstrapSystem = useAppSelector((s) => s.bootstrap?.system);
  const [snap, setSnap] = useState<JsonRecord | null>(null);
  const [fallbackMem, setFallbackMem] = useState<JsonRecord | null>(null);
  const [fallbackConns, setFallbackConns] = useState<JsonRecord[]>([]);
  const [fallbackLive, setFallbackLive] = useState<JsonRecord | null>(null);
  const [fallbackSystem, setFallbackSystem] = useState<JsonRecord | null>(null);
  const [trimming, setTrimming] = useState(false);
  const [rechecking, setRechecking] = useState(false);
  const [restoring, setRestoring] = useState(false);

  const loadSnapshot = useCallback(async () => {
    try {
      const res = asRecord(await endpoints.core.telemetrySnapshot());
      setSnap(res);
      const mem = asRecord(res.memory);
      const rss = asNumber(mem.rss_bytes ?? mem.vm_bytes, 0);
      if (rss > 0 && onMemoryUpdated) onMemoryUpdated(rss);
      if (rss === 0) {
        void endpoints.core.memory().then((m) => {
          const rec = asRecord(m);
          if (Object.keys(rec).length > 0) {
            setFallbackMem(rec);
            const fbRss = asNumber(rec.rss_bytes ?? rec.vm_bytes, 0);
            if (fbRss > 0 && onMemoryUpdated) onMemoryUpdated(fbRss);
          }
        }).catch(() => undefined);
      }
    } catch {
      const [memRes, connsRes, telRes] = await Promise.allSettled([
        endpoints.core.memory(),
        endpoints.core.connections(),
        endpoints.monitoring.telemetry(),
      ]);
      if (memRes.status === 'fulfilled') {
        const mem = asRecord(memRes.value);
        setFallbackMem(mem);
        const fbRss = asNumber(mem.rss_bytes ?? mem.vm_bytes, 0);
        if (fbRss > 0 && onMemoryUpdated) onMemoryUpdated(fbRss);
      }
      if (connsRes.status === 'fulfilled') {
        const connsObj = asRecord(connsRes.value);
        setFallbackConns(asArray(connsObj.connections).map(asRecord));
      }
      if (telRes.status === 'fulfilled') {
        const telObj = asRecord(telRes.value);
        const telLive = asRecord(telObj.live);
        const telSys = asRecord(telObj.system);
        if (Object.keys(telLive).length > 0) setFallbackLive(telLive);
        if (Object.keys(telSys).length > 0) setFallbackSystem(telSys);
      }
    }
  }, [onMemoryUpdated]);

  useEffect(() => {
    void loadSnapshot();
    const timer = setInterval(() => {
      if (typeof document !== 'undefined' && document.hidden) return;
      void loadSnapshot();
    }, 3000);
    return () => clearInterval(timer);
  }, [loadSnapshot]);

  const handleTrim = async () => {
    setTrimming(true);
    try {
      await endpoints.core.memoryTrim();
      showToast(tr('Кэши RAM очищены', 'RAM caches trimmed'), 'success');
      await loadSnapshot();
    } catch (err) {
      showToast(extractErrorMessage(err, tr('Ошибка', 'Error')), 'error');
    } finally {
      setTrimming(false);
    }
  };

  const handleRecheckRoutes = async () => {
    setRechecking(true);
    try {
      await endpoints.core.routeRecheck();
      showToast(tr('Маршруты перепроверены', 'Routes re-evaluated'), 'success');
      await loadSnapshot();
    } catch (err) {
      showToast(extractErrorMessage(err, tr('Ошибка', 'Error')), 'error');
    } finally {
      setRechecking(false);
    }
  };

  const handleRestoreFailover = async () => {
    setRestoring(true);
    try {
      await endpoints.diagnostics.failoverRestore();
      showToast(tr('Запрос возврата на основной узел отправлен', 'Primary node restore requested'), 'success');
      await loadSnapshot();
    } catch (err) {
      showToast(extractErrorMessage(err, tr('Ошибка', 'Error')), 'error');
    } finally {
      setRestoring(false);
    }
  };

  const handleClearFlight = async () => {
    try {
      await endpoints.diagnostics.clearFlight();
      showToast(tr('Журнал бортового самописца очищен', 'Flight recorder log cleared'), 'success');
      await loadSnapshot();
    } catch (err) {
      showToast(extractErrorMessage(err, tr('Ошибка', 'Error')), 'error');
    }
  };

  const live = fallbackLive ? { ...asRecord(bootstrapLive), ...fallbackLive } : asRecord(bootstrapLive);
  const storeSelective = useAppSelector((s) => Boolean(asRecord(s.store?.settings).selective_tproxy));
  const system = fallbackSystem ? { ...asRecord(bootstrapSystem), ...fallbackSystem } : asRecord(bootstrapSystem);
  const traffic = asRecord(snap?.traffic);
  const rawMemory = asRecord(snap?.memory);
  const memory = Object.keys(rawMemory).length > 0 ? rawMemory : fallbackMem || {};
  const memConns = asRecord(memory.connections);
  const memDns = asRecord(memory.dns);
  const protocols = asRecord(snap?.protocols);
  const snapOutbounds = asArray(snap?.outbounds).map(asRecord);
  const failoverObj = asRecord(snap?.failover);
  const snapFailoverGroups = asArray(failoverObj.groups).map(asRecord);
  const leak = asRecord(snap?.leak);
  const flightObj = asRecord(snap?.flight);
  const flightEntries = asArray(flightObj.entries ?? flightObj.records).map(asRecord);
  const flightCount = asNumber(flightObj.count ?? flightObj.total, flightEntries.length);

  const fallbackAgg = aggregateFallbackConnections(fallbackConns);
  const useFallbackConns = !snap || (snapOutbounds.length === 0 && Object.keys(protocols).length === 0);
  const outbounds = snapOutbounds.length > 0 ? snapOutbounds : useFallbackConns ? fallbackAgg.outbounds : [];
  const failoverGroups =
    snapFailoverGroups.length > 0 ? snapFailoverGroups : buildFallbackFailoverGroups(live);

  const snapHistory = asArray(traffic.history).map((item) => {
    const arr = asArray(item);
    return [asNumber(arr[0], 0), asNumber(arr[1], 0)] as [number, number];
  });
  const history = snapHistory.length > 0 ? snapHistory : mapThroughputHistory(live.throughput_history);
  const downBps = asNumber(traffic.download_bps ?? live.total_down_bps ?? live.download_bps, 0);
  const upBps = asNumber(traffic.upload_bps ?? live.total_up_bps ?? live.upload_bps, 0);
  const downTotal = asNumber(traffic.download_total ?? live.total_down_bytes ?? live.download_total, 0);
  const upTotal = asNumber(traffic.upload_total ?? live.total_up_bytes ?? live.upload_total, 0);
  const lanDeviceCount = asArray(live.lan_devices).length;
  const totalDevices = asNumber(traffic.total_devices ?? live.total_devices, lanDeviceCount);
  const activeConns = asNumber(traffic.active_connections ?? live.active_connections, fallbackConns.length);
  const snapProxiedBytes = asNumber(traffic.proxied_download, 0) + asNumber(traffic.proxied_upload, 0);
  const snapDirectBytes = asNumber(traffic.direct_download, 0) + asNumber(traffic.direct_upload, 0);
  const hasSnapSplit = snapProxiedBytes > 0 || snapDirectBytes > 0;
  const proxiedBytes = hasSnapSplit
    ? snapProxiedBytes
    : useFallbackConns
      ? fallbackAgg.proxiedDownload + fallbackAgg.proxiedUpload
      : 0;
  const directBytes = hasSnapSplit
    ? snapDirectBytes
    : useFallbackConns
      ? fallbackAgg.directDownload + fallbackAgg.directUpload
      : 0;
  const directBypassed =
    directBytes === 0 &&
    (asBool(traffic.selective_tproxy_direct_bypass, false) || storeSelective);
  const splitSum = proxiedBytes + directBytes;
  const proxiedPct = splitSum > 0 ? Math.round((proxiedBytes / splitSum) * 100) : 50;
  const directPct = splitSum > 0 ? Math.max(0, 100 - proxiedPct) : 50;

  const tcpCount = asNumber(protocols.tcp, useFallbackConns ? fallbackAgg.tcp : 0);
  const udpCount = asNumber(protocols.udp, useFallbackConns ? fallbackAgg.udp : 0);
  const quicCount = asNumber(protocols.quic, useFallbackConns ? fallbackAgg.quic : 0);

  const dnsCacheEntries = asNumber(memDns.cache_entries ?? live.dns_cache_entries, 0);
  const fakeipEntries = asNumber(memDns.fakeip_entries ?? live.fakeip_v4_used, 0);
  const deviceBuckets = asNumber(memConns.device_buckets, lanDeviceCount);

  const rssBytes = asNumber(memory.rss_bytes ?? live.core_rss_bytes, 0);
  const vmBytes = asNumber(memory.vm_bytes, 0);
  const sysAvailFallback = Math.max(0, asNumber(system.mem_total_bytes, 0) - asNumber(system.mem_used_bytes, 0));
  const sysAvailBytes = asNumber(memory.system_available_bytes, sysAvailFallback);
  const hasSysAvail = sysAvailBytes > 0;
  const totalRamBytes = asNumber(memory.total_ram_mb ?? system.memory_total_mb, 0) * 1024 * 1024;
  const usedSysPct = totalRamBytes > 0 && hasSysAvail
    ? Math.min(100, Math.max(0, Math.round(((totalRamBytes - sysAvailBytes) / totalRamBytes) * 100)))
    : 0;
  const pressureRaw = asString(memory.pressure_level, 'normal').toLowerCase();
  const isUnderPressure = asBool(memory.under_pressure, false) || pressureRaw !== 'normal';
  const pressureLabel = isUnderPressure
    ? tr('Нагрузка RAM', 'RAM Pressure')
    : tr('Норма (Normal)', 'Normal');

  const maxObScore = outbounds.reduce((acc, ob) => {
    const s = asNumber(ob.download, 0) + asNumber(ob.upload, 0) + asNumber(ob.recent_hits, 0) * 4096;
    return s > acc ? s : acc;
  }, 1);

  const ipv4 = asRecord(leak.ipv4);
  const ipv6 = asRecord(leak.ipv6);
  const stun = asRecord(leak.webrtc_stun);
  const dnsLeak = asRecord(leak.dns);
  const ipv6LeakRisk = asBool(ipv6.leak_risk, false);
  const stunLeakRisk = asBool(stun.leak_risk, false);
  const stunOutbound = asString(stun.outbound).trim();
  const stunStatusText = stunLeakRisk
    ? tr('Открыт', 'Exposed')
    : !asBool(stun.is_direct, true) && stunOutbound
      ? tr('Через прокси', 'Via proxy')
      : tr('Под контролем', 'Protected');
  const dnsEnabled = dnsLeak.engine_enabled !== false;

  const isSelectorGroup = (g: JsonRecord) => {
    const m = asString(g.mode).toLowerCase();
    const t = asString(g.type).toLowerCase();
    return m === 'selector' || t === 'selector';
  };
  const isExplicitFailover = (g: JsonRecord) => {
    const m = asString(g.mode).toLowerCase();
    const t = asString(g.type).toLowerCase();
    return ['priority', 'failover', 'fallback'].includes(m) || ['priority', 'failover', 'fallback'].includes(t);
  };
  const isBackupWarn = (g: JsonRecord) =>
    !isSelectorGroup(g) && asBool(g.on_backup, false) && isExplicitFailover(g);
  const anyWarnBackup = failoverGroups.some(isBackupWarn);

  return (
    <section class="tachyon_diag-telemetry" aria-label={tr('Телеметрия ядра', 'Core telemetry')}>
      {/* Card 1: Throughput & Traffic Split */}
      <article class="tachyon_diag-telemetry__card">
        <header class="tachyon_diag-telemetry__card-head">
          <div class="tachyon_diag-telemetry__title-group">
            <span class="tachyon_diag-telemetry__title-icon"><IconActivity size={15} /></span>
            <div>
              <h4 class="tachyon_diag-telemetry__title">
                {tr('Пропускная способность и баланс трафика', 'Throughput & Traffic Split')}
              </h4>
              <p class="tachyon_diag-telemetry__subtitle">
                {tr(
                  'Живая телеметрия потока данных за 60 секунд и распределение маршрутов',
                  'Live 60-second traffic telemetry and route distribution',
                )}
              </p>
            </div>
          </div>
          <div class="tachyon_diag-telemetry__rate-pills">
            <span class="tachyon_diag-telemetry__rate-pill is-down">↓ {formatRate(downBps)}</span>
            <span class="tachyon_diag-telemetry__rate-pill is-up">↑ {formatRate(upBps)}</span>
          </div>
        </header>

        <TrafficSparkline history={history} />

        <div class="tachyon_diag-telemetry__kpi-grid">
          <div class="tachyon_diag-telemetry__kpi">
            <span class="tachyon_diag-telemetry__kpi-label">{tr('Принято всего', 'Total Received')}</span>
            <strong class="tachyon_diag-telemetry__kpi-val">{prettyBytes(downTotal)}</strong>
          </div>
          <div class="tachyon_diag-telemetry__kpi">
            <span class="tachyon_diag-telemetry__kpi-label">{tr('Отправлено всего', 'Total Sent')}</span>
            <strong class="tachyon_diag-telemetry__kpi-val">{prettyBytes(upTotal)}</strong>
          </div>
          <div class="tachyon_diag-telemetry__kpi">
            <span class="tachyon_diag-telemetry__kpi-label">{tr('Клиенты в пуле', 'Clients in Pool')}</span>
            <strong class="tachyon_diag-telemetry__kpi-val">{totalDevices}</strong>
          </div>
          <div class="tachyon_diag-telemetry__kpi">
            <span class="tachyon_diag-telemetry__kpi-label">{tr('Активные сессии', 'Active Sessions')}</span>
            <strong class="tachyon_diag-telemetry__kpi-val">{activeConns}</strong>
          </div>
        </div>

        <div class="tachyon_diag-telemetry__split-box">
          <div class="tachyon_diag-telemetry__split-head">
            <span class="tachyon_diag-telemetry__split-tag is-proxied">
              {tr('Через туннели', 'Via Tunnels')}: {prettyBytes(proxiedBytes)}
              {!directBypassed && ` (${splitSum > 0 ? proxiedPct : 0}%)`}
            </span>
            <span
              class="tachyon_diag-telemetry__split-tag is-direct"
              title={
                directBypassed
                  ? tr(
                      'Selective TProxy: прямой WAN идёт мимо ядра и не попадает в счётчики',
                      'Selective TProxy: direct WAN bypasses core and is not counted here',
                    )
                  : undefined
              }
            >
              {directBypassed
                ? tr('Напрямую: мимо ядра (Selective TProxy)', 'Direct: bypassed (Selective TProxy)')
                : `${tr('Напрямую', 'Direct')}: ${prettyBytes(directBytes)} (${splitSum > 0 ? directPct : 0}%)`}
            </span>
          </div>
          <div class="tachyon_diag-telemetry__split-bar">
            <span class="tachyon_diag-telemetry__split-seg is-proxied" style={{ width: `${proxiedPct}%` }} />
            <span class="tachyon_diag-telemetry__split-seg is-direct" style={{ width: `${directPct}%` }} />
          </div>
          <div class="tachyon_diag-telemetry__proto-row">
            <span class="tachyon_diag-telemetry__proto-chip">TCP: {tcpCount}</span>
            <span class="tachyon_diag-telemetry__proto-chip">UDP: {udpCount}</span>
            <span class="tachyon_diag-telemetry__proto-chip">QUIC/443: {quicCount}</span>
          </div>
        </div>
      </article>

      {/* Card 2: Core Memory, DNS Caches & Outbounds */}
      <article class="tachyon_diag-telemetry__card">
        <header class="tachyon_diag-telemetry__card-head">
          <div class="tachyon_diag-telemetry__title-group">
            <span class="tachyon_diag-telemetry__title-icon"><IconCpu size={14} /></span>
            <div>
              <h4 class="tachyon_diag-telemetry__title">
                {tr('Ресурсы ядра, DNS-кэши и узлы', 'Core Resources, DNS Caches & Outbounds')}
              </h4>
              <p class="tachyon_diag-telemetry__subtitle">
                {tr(
                  'Потребление памяти tachyon-core, состояние таблиц DNS и активность выходов',
                  'tachyon-core memory usage, DNS tables state and outbound activity',
                )}
              </p>
            </div>
          </div>
          <span class={`tachyon_diag-telemetry__status-badge ${isUnderPressure ? 'is-warn' : 'is-ok'}`}>
            {pressureLabel}
          </span>
        </header>

        <div class="tachyon_diag-telemetry__mem-strip">
          <div class="tachyon_diag-telemetry__mem-meta">
            <span>Core RSS: {prettyBytes(rssBytes)} · VM: {prettyBytes(vmBytes)}</span>
            <span>{tr('Свободно ОЗУ', 'Free RAM')}: {hasSysAvail ? prettyBytes(sysAvailBytes) : 'N/A'}</span>
          </div>
          <div class="tachyon_diag-telemetry__progress-track">
            <span
              class={`tachyon_diag-telemetry__progress-fill ${usedSysPct > 85 ? 'is-danger' : usedSysPct > 70 ? 'is-warn' : 'is-accent'}`}
              style={{ width: `${usedSysPct}%` }}
            />
          </div>
        </div>

        <div class="tachyon_diag-telemetry__kpi-grid">
          <div class="tachyon_diag-telemetry__kpi">
            <span class="tachyon_diag-telemetry__kpi-label">{tr('Кэш DNS', 'DNS Cache')}</span>
            <strong class="tachyon_diag-telemetry__kpi-val">{dnsCacheEntries}</strong>
          </div>
          <div class="tachyon_diag-telemetry__kpi">
            <span class="tachyon_diag-telemetry__kpi-label">Reverse DNS</span>
            <strong class="tachyon_diag-telemetry__kpi-val">{asNumber(memDns.reverse_entries, 0)}</strong>
          </div>
          <div class="tachyon_diag-telemetry__kpi">
            <span class="tachyon_diag-telemetry__kpi-label">{tr('Таблица FakeIP', 'FakeIP Table')}</span>
            <strong class="tachyon_diag-telemetry__kpi-val">{fakeipEntries}</strong>
          </div>
          <div class="tachyon_diag-telemetry__kpi">
            <span class="tachyon_diag-telemetry__kpi-label">{tr('Пул устройств', 'Device Pool')}</span>
            <strong class="tachyon_diag-telemetry__kpi-val">{deviceBuckets}</strong>
          </div>
        </div>

        <div class="tachyon_diag-telemetry__outbounds">
          <div class="tachyon_diag-telemetry__section-caption">
            {tr('Активные направления маршрутизации (Outbounds)', 'Active Routing Outbounds')}
          </div>
          {outbounds.length > 0 ? (
            <div class="tachyon_diag-telemetry__outbound-list">
              {outbounds.slice(0, 5).map((ob) => {
                const bytes = asNumber(ob.download, 0) + asNumber(ob.upload, 0);
                const hits = asNumber(ob.recent_hits, 0);
                const act = asNumber(ob.active_connections, 0);
                const widthPct = Math.max(6, Math.min(100, Math.round(((bytes + hits * 4096) / maxObScore) * 100)));
                const tag = asString(ob.tag);
                return (
                  <div key={tag} class="tachyon_diag-telemetry__outbound-row">
                    <div class="tachyon_diag-telemetry__outbound-top">
                      <span class="tachyon_diag-telemetry__outbound-tag" title={tag || undefined}>
                        {humanizeRouteTag(tag, asString(ob.display_name))}
                      </span>
                      <span class="tachyon_diag-telemetry__outbound-stats">
                        {`${act > 0 ? `${act} ${tr('сесс.', 'sess.')} · ` : ''}${hits > 0 ? `${hits} ${tr('зап.', 'req.')} · ` : ''}${prettyBytes(bytes)}`}
                      </span>
                    </div>
                    <div class="tachyon_diag-telemetry__outbound-bar">
                      <span class="tachyon_diag-telemetry__outbound-fill" style={{ width: `${widthPct}%` }} />
                    </div>
                  </div>
                );
              })}
            </div>
          ) : (
            <div class="tachyon_diag-telemetry__empty">
              {tr('Нет накопленной статистики по направлениям', 'No outbound statistics collected yet')}
            </div>
          )}
        </div>

        <div class="tachyon_diag-telemetry__card-actions">
          <button type="button" class="tachyon_diag-telemetry__action-btn" disabled={trimming} onClick={() => void handleTrim()}>
            <span class="tachyon_diag-telemetry__btn-icon"><IconServer size={14} /></span>
            <span>{tr('Очистить кэши RAM', 'Trim RAM Caches')}</span>
          </button>
          <button type="button" class="tachyon_diag-telemetry__action-btn" disabled={rechecking} onClick={() => void handleRecheckRoutes()}>
            <span class="tachyon_diag-telemetry__btn-icon"><IconRefresh size={13} /></span>
            <span>{tr('Перепроверить маршруты', 'Re-evaluate Routes')}</span>
          </button>
        </div>
      </article>

      {/* Card 3: Leak Audit, Failover & Flight Recorder */}
      <article class="tachyon_diag-telemetry__card">
        <header class="tachyon_diag-telemetry__card-head">
          <div class="tachyon_diag-telemetry__title-group">
            <span class="tachyon_diag-telemetry__title-icon"><IconShield size={15} /></span>
            <div>
              <h4 class="tachyon_diag-telemetry__title">
                {tr('Защита контура и Бортовой самописец', 'Leak Guard & Flight Recorder')}
              </h4>
              <p class="tachyon_diag-telemetry__subtitle">
                {tr(
                  'Контроль утечек, статус отказоустойчивости и журнал завершённых сессий',
                  'Leak protection, failover status and closed session log',
                )}
              </p>
            </div>
          </div>
          <span class={`tachyon_diag-telemetry__status-badge ${anyWarnBackup || ipv6LeakRisk || stunLeakRisk ? 'is-warn' : 'is-ok'}`}>
            {anyWarnBackup ? tr('На резерве', 'On Backup') : tr('Защищено', 'Protected')}
          </span>
        </header>

        <div class="tachyon_diag-telemetry__leak-grid">
          <div class="tachyon_diag-telemetry__leak-chip is-ok" title={asString(ipv4.outbound) || undefined}>
            <span class="tachyon_diag-telemetry__leak-name">{tr('IPv4 контур', 'IPv4 Route')}</span>
            <strong class="tachyon_diag-telemetry__leak-val">
              {humanizeRouteTag(asString(ipv4.outbound, 'direct-out'), asString(ipv4.outbound_display_name || ipv4.display_name))}
            </strong>
          </div>
          <div class={`tachyon_diag-telemetry__leak-chip ${ipv6LeakRisk ? 'is-warn' : 'is-ok'}`} title={asString(ipv6.outbound) || undefined}>
            <span class="tachyon_diag-telemetry__leak-name">{tr('IPv6 контур', 'IPv6 Route')}</span>
            <strong class="tachyon_diag-telemetry__leak-val">
              {ipv6LeakRisk
                ? tr('Риск утечки', 'Leak Risk')
                : asString(ipv6.outbound)
                  ? humanizeRouteTag(asString(ipv6.outbound), asString(ipv6.outbound_display_name || ipv6.display_name))
                  : tr('Защищено', 'Protected')}
            </strong>
          </div>
          <div class={`tachyon_diag-telemetry__leak-chip ${stunLeakRisk ? 'is-warn' : 'is-ok'}`} title={stunOutbound || undefined}>
            <span class="tachyon_diag-telemetry__leak-name">WebRTC STUN</span>
            <strong class="tachyon_diag-telemetry__leak-val">{stunStatusText}</strong>
          </div>
          <div class={`tachyon_diag-telemetry__leak-chip ${dnsEnabled ? 'is-ok' : 'is-warn'}`}>
            <span class="tachyon_diag-telemetry__leak-name">{tr('Перехват DNS', 'DNS Intercept')}</span>
            <strong class="tachyon_diag-telemetry__leak-val">
              {dnsEnabled ? tr('Активен (Core)', 'Active (Core)') : tr('Отключён', 'Disabled')}
            </strong>
          </div>
        </div>

        <div class="tachyon_diag-telemetry__failover-box">
          <div class="tachyon_diag-telemetry__subhead">
            <span class="tachyon_diag-telemetry__section-caption">
              {`${tr('Группы балансировки и резерва', 'Failover & Balancer Groups')} (${failoverGroups.length})`}
            </span>
            {anyWarnBackup && (
              <button type="button" class="tachyon_diag-telemetry__mini-btn" disabled={restoring} onClick={() => void handleRestoreFailover()}>
                {tr('Восстановить основные', 'Restore Primary')}
              </button>
            )}
          </div>
          {failoverGroups.length > 0 ? (
            <div class="tachyon_diag-telemetry__failover-list">
              {failoverGroups.map((g) => {
                const displayRttMs =
                  asNumber(g.current_rtt_ms, 0) > 0
                    ? asNumber(g.current_rtt_ms, 0)
                    : asNumber(g.primary_rtt_ms, 0) > 0
                      ? asNumber(g.primary_rtt_ms, 0)
                      : null;
                const rtt = displayRttMs != null ? `${displayRttMs} ms` : '—';
                const rawTarget = asString(g.current || g.primary);
                const targetDisplay = rawTarget
                  ? humanizeRouteTag(rawTarget, asString(g.current ? g.current_display_name : g.primary_display_name))
                  : '—';
                const explicitFailover = isExplicitFailover(g);
                const quarantineRemS = explicitFailover ? asNumber(g.primary_quarantine_rem_s, 0) : 0;
                const failuresCount = explicitFailover ? asNumber(g.primary_failures, 0) : 0;
                const backupWarn = isBackupWarn(g);
                const statusText = backupWarn
                  ? tr('Резерв', 'Backup')
                  : isSelectorGroup(g)
                    ? tr('Выбран', 'Selected')
                    : explicitFailover
                      ? tr('Основной', 'Primary')
                      : tr('Автовыбор', 'Auto');
                return (
                  <div key={asString(g.tag)} class="tachyon_diag-telemetry__failover-item">
                    <div class="tachyon_diag-telemetry__failover-main">
                      <strong class="tachyon_diag-telemetry__failover-tag" title={asString(g.tag) || undefined}>
                        {humanizeRouteTag(asString(g.tag), asString(g.display_name))}
                      </strong>
                      <span class="tachyon_diag-telemetry__failover-node" title={rawTarget || undefined}>
                        {`→ ${targetDisplay}`}
                      </span>
                    </div>
                    <div class="tachyon_diag-telemetry__failover-badges">
                      <span class="tachyon_diag-telemetry__rtt-pill">{rtt}</span>
                      {quarantineRemS > 0 && (
                        <span class="tachyon_diag-telemetry__backup-pill is-warn">
                          {tr(`Карантин ${quarantineRemS}с`, `Quarantine ${quarantineRemS}s`)}
                        </span>
                      )}
                      {failuresCount > 0 && (
                        <span class="tachyon_diag-telemetry__rtt-pill">
                          {tr(`Сбои: ${failuresCount}`, `Fails: ${failuresCount}`)}
                        </span>
                      )}
                      <span class={`tachyon_diag-telemetry__backup-pill ${backupWarn ? 'is-warn' : 'is-ok'}`}>
                        {statusText}
                      </span>
                    </div>
                  </div>
                );
              })}
            </div>
          ) : (
            <div class="tachyon_diag-telemetry__empty">
              {tr('Группы балансировки не настроены', 'No balancer groups configured')}
            </div>
          )}
        </div>

        <div class="tachyon_diag-telemetry__flight-box">
          <div class="tachyon_diag-telemetry__subhead">
            <span class="tachyon_diag-telemetry__section-caption">
              {`${tr('Бортовой самописец (Flight Recorder)', 'Flight Recorder')} · ${flightCount}`}
            </span>
            <div class="tachyon_diag-telemetry__flight-btns">
              <button
                type="button"
                class="tachyon_diag-telemetry__mini-btn"
                onClick={() =>
                  openFlightRecorderModal({
                    initialEntries: flightEntries,
                    initialMeta: flightObj,
                    onCleared: () => void loadSnapshot(),
                  })
                }
              >
                {tr('Подробнее', 'Details')}
              </button>
              <button type="button" class="tachyon_diag-telemetry__mini-btn" onClick={() => void handleClearFlight()}>
                {tr('Очистить', 'Clear')}
              </button>
            </div>
          </div>
          {flightEntries.length > 0 ? (
            <div class="tachyon_diag-telemetry__flight-list">
              {flightEntries.slice(0, 8).map((fl, idx) => {
                const badge = classifyFlightRecord(fl);
                const target = asString(fl.host || fl.destination, '—');
                const bytes = asNumber(fl.download, 0) + asNumber(fl.upload, 0);
                const recKey = asString(fl.id) || `${asNumber(fl.timestamp_ms ?? fl.ts, 0)}-${idx}`;
                return (
                  <button
                    key={recKey}
                    type="button"
                    class="tachyon_diag-telemetry__flight-row is-clickable"
                    onClick={() =>
                      openFlightRecorderModal({
                        initialEntries: flightEntries,
                        initialMeta: flightObj,
                        initialSelectedKey: recKey,
                        onCleared: () => void loadSnapshot(),
                      })
                    }
                  >
                    <span class={`tachyon_diag-telemetry__flight-pill ${badge.tone}`}>{badge.text}</span>
                    <span class="tachyon_diag-telemetry__flight-net">{asString(fl.network, 'tcp').toUpperCase()}</span>
                    <span class="tachyon_diag-telemetry__flight-host" title={target}>{target}</span>
                    <span class="tachyon_diag-telemetry__flight-out" title={asString(fl.outbound, 'direct')}>
                      {humanizeRouteTag(asString(fl.outbound, 'direct'), asString(fl.outbound_display_name))}
                    </span>
                    <span class="tachyon_diag-telemetry__flight-dur">
                      {`${asNumber(fl.duration_ms, 0)} ms · ${prettyBytes(bytes)}`}
                    </span>
                  </button>
                );
              })}
            </div>
          ) : (
            <div class="tachyon_diag-telemetry__empty">
              {tr('Журнал бортового самописца пуст', 'Flight recorder log is empty')}
            </div>
          )}
        </div>
      </article>
    </section>
  );
}
